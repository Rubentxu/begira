//! Ventana de evidencia en memoria (BEG-005): «aquí me he perdido».
//!
//! Cuando alguien pide ayuda, el instante relevante suele haber pasado.
//! Esta ventana conserva, solo en memoria y nunca en disco, hasta
//! [`MAX_WINDOW_MS`] de metadatos depurados de la sesión para poder
//! congelarlos con una marca. No graba la sesión entera ni promete
//! historia anterior al inicio de la sesión.
//!
//! Modelo de hechos e identidad:
//! - Cada [`Fact`] conserva fuente ([`Source`]), instancia
//!   ([`InstanceId`]), época, secuencia y actor conocido o explícito
//!   [`Actor::Unknown`]. Nunca se inventa un actor.
//! - La identidad de un hecho es `(instancia, época, secuencia)`: dos
//!   sesiones con el mismo contador de secuencia no se confunden.
//! - La época numera las generaciones de la ventana dentro de una
//!   instancia: se incrementa en cada reinicio o cambio de instancia y
//!   la secuencia vuelve a 1.
//! - Los huecos son explícitos: un cambio de época/instancia deja un
//!   hecho [`GAP_KIND`] como marcador, y [`check_contiguity`] (usado al
//!   congelar y al reconstruir) denuncia saltos de secuencia, épocas sin
//!   marcador y truncamiento por rotación. Jamás se reconstruye en
//!   silencio una historia con piezas que no encajan.
//! - Solo viajan metadatos: `kind`/`detail` son vocabulario cerrado y
//!   acotado que aporta el productor (p. ej. transiciones del
//!   supervisor). Este módulo no recibe ni almacena argv, stdin ni
//!   entorno, y rechaza textos con comillas, barras invertidas o
//!   controles, además de aplicar límites de longitud.
//!
//! Rotación: al registrar o al congelar se expulsan los hechos con una
//! edad >= `window_ms` y, si hace falta, los más antiguos hasta respetar
//! `max_bytes`. Toda expulsión incrementa el contador de pérdidas
//! (`dropped_facts`/`dropped_bytes`) y la marca congela una copia
//! inmutable de lo retenido en ese instante.
//!
//! El reloj es inyectable ([`Clock`]) para mantener tests deterministas
//! con [`ManualClock`]; en producción se usa [`SystemClock`]. La ventana
//! no es segura por sí misma entre hilos: quien la comparte la protege
//! con un `Mutex` (como hace `serve` con el resto del estado).
//!
//! BEG-081: una marca puede congelar además la frontera de bytes
//! de terminal ([`crate::pressure::Fence`]) en el mismo instante:
//! pendientes, en vuelo, aplicados y descartados. Con descarte
//! en la época vigente —o algo aún sin aplicar— la marca es
//! parcial (`complete:false`) aunque la cola ya se vacíe; una
//! resincronización acreditada después abre marcas futuras
//! plenas sin alterar la ya congelada.

// Parte de la API (fuente `Session`, `record_gap`, `ManualClock`, getters)
// la consumirá la integración con BEG-002; el binario actual aún no la
// ejercita toda y marcaría código muerto. Se acota el silencio a este
// módulo, no al crate.
#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// Horizonte máximo (ms) que una marca puede abarcar: 30 segundos.
pub const MAX_WINDOW_MS: u64 = 30_000;
/// Horizonte por defecto de la ventana: el máximo permitido.
pub const DEFAULT_WINDOW_MS: u64 = MAX_WINDOW_MS;
/// Límite de bytes retenidos por defecto (64 KiB de coste contable).
pub const DEFAULT_MAX_BYTES: usize = 65_536;
/// `kind` de los hechos que marcan explícitamente un hueco (reinicio,
/// cambio de instancia o pérdida detectada).
pub const GAP_KIND: &str = "evidence_gap";

const MAX_KIND_LEN: usize = 64;
const MAX_DETAIL_LEN: usize = 256;
const MAX_INSTANCE_LEN: usize = 64;
/// Coste fijo contable por hecho (metadatos serializados aproximados).
const FACT_OVERHEAD_BYTES: usize = 48;

/// Reloj inyectable: milisegundos desde un origen arbitrario pero
/// monótono para una misma ventana (solo importan las diferencias).
pub trait Clock {
    fn now_ms(&self) -> u64;
}

/// Reloj de pared del sistema.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
}

/// Reloj manual para tests: el tiempo solo avanza cuando se le dice.
/// Clonar el handle comparte el mismo instante (útil si la ventana se
/// mueve a otro hilo o queda tras un `Mutex`).
#[derive(Clone, Debug)]
pub struct ManualClock {
    now: Arc<AtomicU64>,
}

impl ManualClock {
    pub fn new(start_ms: u64) -> Self {
        Self {
            now: Arc::new(AtomicU64::new(start_ms)),
        }
    }

    /// Fija el instante actual y devuelve el valor anterior.
    pub fn set(&self, ms: u64) -> u64 {
        self.now.swap(ms, Ordering::SeqCst)
    }

    /// Avanza el instante y devuelve el nuevo valor.
    pub fn advance(&self, delta_ms: u64) -> u64 {
        self.now.fetch_add(delta_ms, Ordering::SeqCst) + delta_ms
    }
}

impl Clock for ManualClock {
    fn now_ms(&self) -> u64 {
        self.now.load(Ordering::SeqCst)
    }
}

/// Identifica una ejecución concreta (un proceso supervisor / sesión).
/// Dos sesiones pueden compartir contador de secuencia y seguir siendo
/// distinguibles por la instancia.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InstanceId(String);

impl InstanceId {
    /// Crea un identificador validado (recortado y sin caracteres de
    /// control, comillas ni barras invertidas).
    pub fn new(value: &str) -> Result<Self, EvidenceError> {
        if value.is_empty()
            || value.len() > MAX_INSTANCE_LEN
            || value
                .chars()
                .any(|c| c < ' ' || c == '\u{7f}' || c == '"' || c == '\\')
        {
            return Err(EvidenceError::InvalidInstance);
        }
        Ok(Self(value.to_string()))
    }

    /// Genera un identificador único en esta máquina: pid + instante de
    /// pared + contador de proceso (sin dependencias externas).
    pub fn generate() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        Self(format!("begira-{}-{nanos}-{n}", std::process::id()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for InstanceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Subsistema que produjo un hecho. Delimitado a propósito: la
/// alimentación desde PTY llegará con BEG-002 integrada usando
/// [`Source::Session`], no se anticipa aquí.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Transiciones del supervisor de sesión (BEG-001).
    Supervisor,
    /// Fuente de eventos de la sesión, claramente delimitada.
    Session,
    /// Hechos de dominio de un productor externo (BEG-015): aceptación,
    /// confirmación o rechazo de una operación, con su instancia.
    Domain,
    /// Ingesta OTLP saneada (BEG-029): solo metadatos de conteo,
    /// nunca contenido de las trazas.
    Otlp,
    /// La propia ventana (marcadores de hueco).
    Evidence,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Supervisor => "supervisor",
            Source::Session => "session",
            Source::Domain => "domain",
            Source::Otlp => "otlp",
            Source::Evidence => "evidence",
        }
    }
}

/// Quién originó un hecho. [`Actor::Unknown`] es explícito: significa
/// «sin actor conocido», nunca un actor inventado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Actor {
    Unknown,
    Supervisor,
    Operator,
    System,
}

impl Actor {
    pub fn as_str(self) -> &'static str {
        match self {
            Actor::Unknown => "unknown",
            Actor::Supervisor => "supervisor",
            Actor::Operator => "operator",
            Actor::System => "system",
        }
    }

    pub fn is_known(self) -> bool {
        self != Actor::Unknown
    }
}

/// Límites de la ventana. `window_ms` se recorta a [`MAX_WINDOW_MS`]:
/// ninguna configuración puede prometer más de 30 s de historia.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowConfig {
    pub window_ms: u64,
    pub max_bytes: usize,
}

impl WindowConfig {
    pub fn new(window_ms: u64, max_bytes: usize) -> Self {
        Self {
            window_ms: window_ms.clamp(1, MAX_WINDOW_MS),
            max_bytes,
        }
    }
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self::new(DEFAULT_WINDOW_MS, DEFAULT_MAX_BYTES)
    }
}

/// Errores de la ventana. Un hecho rechazado no altera el estado:
/// mejor perder el registro explícitamente que guardarlo a medias.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EvidenceError {
    InvalidInstance,
    InvalidKind,
    InvalidDetail,
    /// El hecho, por sí solo, supera `max_bytes` y no cabe ni vacío.
    OversizedFact {
        cost: usize,
        max_bytes: usize,
    },
}

impl fmt::Display for EvidenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EvidenceError::InvalidInstance => write!(f, "identificador de instancia inválido"),
            EvidenceError::InvalidKind => write!(f, "kind de hecho inválido"),
            EvidenceError::InvalidDetail => write!(f, "detail de hecho inválido"),
            EvidenceError::OversizedFact { cost, max_bytes } => write!(
                f,
                "el hecho ({cost} bytes) supera el límite de la ventana ({max_bytes} bytes)"
            ),
        }
    }
}

impl std::error::Error for EvidenceError {}

fn validate_text(value: &str, max_len: usize, allow_empty: bool) -> bool {
    (allow_empty || !value.is_empty())
        && value.len() <= max_len
        && value
            .chars()
            .all(|c| c >= ' ' && c != '\u{7f}' && c != '"' && c != '\\')
}

fn fact_cost(kind: &str, detail: &str) -> usize {
    FACT_OVERHEAD_BYTES + kind.len() + detail.len()
}

/// Escapa una cadena para JSON compacto. Los textos validados ya no
/// contienen comillas ni controles; el escape es defensa adicional.
/// `pub(crate)`: lo reutiliza `correlation` (BEG-015) para los hechos
/// de dominio sin duplicar el escapado.
pub(crate) fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Un hecho de la ventana: metadatos depurados con su identidad
/// completa `(instance, epoch, seq)`. `kind`/`detail` nunca contienen
/// argv, stdin ni entorno: los construye el productor desde enums y
/// códigos, no desde cadenas de usuario.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fact {
    pub source: Source,
    pub instance: InstanceId,
    pub epoch: u64,
    pub seq: u64,
    pub actor: Actor,
    pub at_ms: u64,
    pub kind: String,
    pub detail: String,
}

impl Fact {
    /// Coste contable usado por la rotación por bytes.
    pub fn byte_cost(&self) -> usize {
        fact_cost(&self.kind, &self.detail)
    }

    pub fn is_gap(&self) -> bool {
        self.kind == GAP_KIND
    }

    pub fn to_json(&self) -> String {
        format!(
            "{{\"source\":{},\"instance\":{},\"epoch\":{},\"seq\":{},\"actor\":{},\"at_ms\":{},\"kind\":{},\"detail\":{}}}",
            json_string(self.source.as_str()),
            json_string(self.instance.as_str()),
            self.epoch,
            self.seq,
            json_string(self.actor.as_str()),
            self.at_ms,
            json_string(&self.kind),
            json_string(&self.detail),
        )
    }
}

/// Clase de discontinuidad detectada al reconstruir.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GapKind {
    /// La rotación expulsó hechos anteriores a lo retenido (o a todo).
    EvictedBefore,
    /// Secuencia no consecutiva dentro de un segmento.
    SequenceJump,
    /// Cambio de época sin marcador de hueco previo.
    EpochWithoutMarker,
    /// Cambio de instancia sin marcador de hueco previo.
    InstanceWithoutMarker,
}

impl GapKind {
    pub fn as_str(self) -> &'static str {
        match self {
            GapKind::EvictedBefore => "evicted_before",
            GapKind::SequenceJump => "sequence_jump",
            GapKind::EpochWithoutMarker => "epoch_without_marker",
            GapKind::InstanceWithoutMarker => "instance_without_marker",
        }
    }
}

/// Discontinuidad explícita: dónde se cortó la historia y qué se
/// esperaba encontrar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gap {
    pub kind: GapKind,
    pub instance: InstanceId,
    pub epoch: u64,
    pub expected_seq: Option<u64>,
    pub found_seq: Option<u64>,
}

impl Gap {
    pub fn to_json(&self) -> String {
        let expected = self
            .expected_seq
            .map(|n| n.to_string())
            .unwrap_or_else(|| "null".to_string());
        let found = self
            .found_seq
            .map(|n| n.to_string())
            .unwrap_or_else(|| "null".to_string());
        format!(
            "{{\"kind\":{},\"instance\":{},\"epoch\":{},\"expected_seq\":{},\"found_seq\":{}}}",
            json_string(self.kind.as_str()),
            json_string(self.instance.as_str()),
            self.epoch,
            expected,
            found,
        )
    }
}

/// Verifica la contigüidad de una secuencia de hechos y devuelve los
/// huecos encontrados (vacío = reconstrucción fiel). Un cambio de
/// época/instancia solo es válido si el primer hecho del segmento
/// nuevo es un marcador [`GAP_KIND`] con secuencia 1; en caso contrario
/// se denuncia en vez de unir los segmentos en silencio. Esta función
/// no rechaza el truncamiento inicial por sí misma salvo como salto
/// desde la secuencia 1: [`Mark`] añade el hueco `evicted_before`.
pub fn check_contiguity(facts: &[Fact]) -> Vec<Gap> {
    let mut gaps = Vec::new();
    let mut prev: Option<&Fact> = None;
    for fact in facts {
        match prev {
            None => {
                if fact.seq != 1 {
                    gaps.push(Gap {
                        kind: GapKind::SequenceJump,
                        instance: fact.instance.clone(),
                        epoch: fact.epoch,
                        expected_seq: Some(1),
                        found_seq: Some(fact.seq),
                    });
                }
            }
            Some(p) if p.instance == fact.instance && p.epoch == fact.epoch => {
                let expected = p.seq + 1;
                if fact.seq != expected {
                    gaps.push(Gap {
                        kind: GapKind::SequenceJump,
                        instance: fact.instance.clone(),
                        epoch: fact.epoch,
                        expected_seq: Some(expected),
                        found_seq: Some(fact.seq),
                    });
                }
            }
            Some(p) => {
                let kind = if p.instance != fact.instance {
                    GapKind::InstanceWithoutMarker
                } else {
                    GapKind::EpochWithoutMarker
                };
                if !fact.is_gap() {
                    gaps.push(Gap {
                        kind,
                        instance: fact.instance.clone(),
                        epoch: fact.epoch,
                        expected_seq: Some(1),
                        found_seq: Some(fact.seq),
                    });
                } else if fact.seq != 1 {
                    gaps.push(Gap {
                        kind: GapKind::SequenceJump,
                        instance: fact.instance.clone(),
                        epoch: fact.epoch,
                        expected_seq: Some(1),
                        found_seq: Some(fact.seq),
                    });
                }
            }
        }
        prev = Some(fact);
    }
    gaps
}

/// Una marca congelada: copia inmutable de la ventana en el instante
/// de la petición, con su contador de pérdidas y sus huecos ya
/// calculados. Descartarla ([`EvidenceWindow::discard_mark`]) libera la
/// copia; el proceso volcará el resto al salir porque nada toca disco.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub id: u64,
    /// Instancia vigente en el instante de congelar.
    pub instance: InstanceId,
    pub frozen_at_ms: u64,
    /// Inicio de la sesión/instancia de la ventana: ninguna marca
    /// reclama historia anterior a este instante.
    pub session_started_at_ms: u64,
    pub facts: Vec<Fact>,
    pub dropped_facts: u64,
    pub dropped_bytes: u64,
    /// Frontera de terminal al congelar (BEG-081): bytes aún en
    /// cola. Ceros en una marca sin frontera asociada.
    pub terminal_pending_bytes: u64,
    /// Bytes retirados aún sin aplicar al congelar.
    pub terminal_in_flight_bytes: u64,
    /// Bytes ya aplicados (`ack`) al congelar.
    pub terminal_applied_bytes: u64,
    /// Bytes de terminal descartados acumulados al congelar.
    pub terminal_discarded_bytes: u64,
    /// Descartados desde la resincronización acreditada vigente.
    pub terminal_discarded_since_resync: u64,
    /// Época de resincronización acreditada al congelar.
    pub terminal_resync_epoch: u64,
    /// `true` si la frontera era parcial (algo sin aplicar o un
    /// descarte en la época): la marca no es completa aunque la
    /// evidencia esté íntegra y la cola ya se haya vaciado.
    pub terminal_partial: bool,
    /// `true` si la rotación expulsó hechos anteriores a lo retenido.
    pub truncated: bool,
    pub gaps: Vec<Gap>,
}

impl Mark {
    /// Reconstrucción fiel desde el inicio de la sesión: sin huecos,
    /// sin truncamiento y con la frontera de terminal plena
    /// (BEG-081). Una marca vacía recién creada es completa
    /// (no se ha perdido nada), pero no contiene captura alguna.
    pub fn is_complete(&self) -> bool {
        self.gaps.is_empty() && !self.truncated && !self.terminal_partial
    }

    pub fn to_json(&self) -> String {
        let facts_json = self
            .facts
            .iter()
            .map(|f| f.to_json())
            .collect::<Vec<_>>()
            .join(",");
        let gaps_json = self
            .gaps
            .iter()
            .map(|g| g.to_json())
            .collect::<Vec<_>>()
            .join(",");
        let mut epochs: Vec<u64> = Vec::new();
        for fact in &self.facts {
            if !epochs.contains(&fact.epoch) {
                epochs.push(fact.epoch);
            }
        }
        let epochs_json = epochs
            .iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let mut out = format!(
            "{{\"mark_id\":{},\"instance\":{},\"epochs\":[{}],\"frozen_at_ms\":{},\"session_started_at_ms\":{},\"complete\":{},\"truncated\":{},\"dropped_facts\":{},\"dropped_bytes\":{},\"terminal\":{{\"pending_bytes\":{},\"in_flight_bytes\":{},\"applied_bytes\":{},\"discarded_bytes\":{},\"discarded_since_resync\":{},\"resync_epoch\":{},\"partial\":{}}},\"facts\":[{}],\"gaps\":[{}]",
            self.id,
            json_string(self.instance.as_str()),
            epochs_json,
            self.frozen_at_ms,
            self.session_started_at_ms,
            self.is_complete(),
            self.truncated,
            self.dropped_facts,
            self.dropped_bytes,
            self.terminal_pending_bytes,
            self.terminal_in_flight_bytes,
            self.terminal_applied_bytes,
            self.terminal_discarded_bytes,
            self.terminal_discarded_since_resync,
            self.terminal_resync_epoch,
            self.terminal_partial,
            facts_json,
            gaps_json,
        );
        // Una marca sobre una ventana aún sin hechos no fabrica una
        // captura pasada: lo dice explícitamente.
        if self.facts.is_empty() && self.dropped_facts == 0 {
            out.push_str(",\"note\":\"no_facts_since_session_start\"");
        }
        out.push('}');
        out
    }
}

/// Resumen de la ventana y de sus marcas, sin congelar nada.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowStatus {
    pub instance: InstanceId,
    pub epoch: u64,
    pub fact_count: usize,
    pub bytes: usize,
    pub dropped_facts: u64,
    pub dropped_bytes: u64,
    pub mark_count: usize,
    pub dropped_marks: u64,
    pub session_started_at_ms: u64,
    pub window_ms: u64,
    pub max_bytes: usize,
}

impl WindowStatus {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"instance\":{},\"epoch\":{},\"fact_count\":{},\"bytes\":{},\"dropped_facts\":{},\"dropped_bytes\":{},\"mark_count\":{},\"dropped_marks\":{},\"session_started_at_ms\":{},\"window_ms\":{},\"max_bytes\":{}}}",
            json_string(self.instance.as_str()),
            self.epoch,
            self.fact_count,
            self.bytes,
            self.dropped_facts,
            self.dropped_bytes,
            self.mark_count,
            self.dropped_marks,
            self.session_started_at_ms,
            self.window_ms,
            self.max_bytes,
        )
    }
}

/// JSON de la lista de marcas (resúmenes, sin volcar los hechos).
pub fn render_marks_json(marks: &[&Mark]) -> String {
    let items = marks
        .iter()
        .map(|m| {
            format!(
                "{{\"mark_id\":{},\"frozen_at_ms\":{},\"fact_count\":{},\"dropped_facts\":{},\"complete\":{},\"terminal_partial\":{},\"terminal_discarded_since_resync\":{}}}",
                m.id,
                m.frozen_at_ms,
                m.facts.len(),
                m.dropped_facts,
                m.is_complete(),
                m.terminal_partial,
                m.terminal_discarded_since_resync,
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!("{{\"marks\":[{items}]}}")
}

/// Ventana circular en memoria de hechos depurados.
///
/// Invariantes:
/// - Retiene como mucho `config.max_bytes` de coste contable y solo
///   hechos con edad < `config.window_ms` en el instante de registrar
///   o congelar; lo expulsado se contabiliza en `dropped_*` y deja de
///   poder reconstruirse desde el inicio (la marca lo denuncia).
/// - `next_seq` es monótono dentro de `(instancia, época)`; al cambiar
///   de época vuelve a 1 tras insertar el marcador de hueco.
/// - Ningún método toca disco: al caer la ventana (salir el proceso)
///   la evidencia desaparece con ella.
/// Cota de marcas congeladas retenidas (fuga de memoria): cada
/// marca es una copia de hasta `max_bytes`; sin cota, congelar
/// marcas sin descartarlas crecía sin límite. Al llenar la cota,
/// la marca más antigua se expulsa y se cuenta en `dropped_marks`
/// (su id pasa a `mark_not_found`, nunca a éxito silencioso).
pub const MAX_MARKS: usize = 32;

pub struct EvidenceWindow<C: Clock> {
    config: WindowConfig,
    clock: C,
    instance: InstanceId,
    genesis_instance: InstanceId,
    epoch: u64,
    next_seq: u64,
    facts: VecDeque<Fact>,
    bytes: usize,
    dropped_facts: u64,
    dropped_bytes: u64,
    session_started_at_ms: u64,
    marks: HashMap<u64, Mark>,
    next_mark_id: u64,
    dropped_marks: u64,
}

impl<C: Clock> EvidenceWindow<C> {
    pub fn new(config: WindowConfig, instance: InstanceId, clock: C) -> Self {
        let session_started_at_ms = clock.now_ms();
        Self {
            config,
            clock,
            instance: instance.clone(),
            genesis_instance: instance,
            epoch: 1,
            next_seq: 1,
            facts: VecDeque::new(),
            bytes: 0,
            dropped_facts: 0,
            dropped_bytes: 0,
            session_started_at_ms,
            marks: HashMap::new(),
            next_mark_id: 1,
            dropped_marks: 0,
        }
    }

    pub fn config(&self) -> WindowConfig {
        self.config
    }

    pub fn instance(&self) -> &InstanceId {
        &self.instance
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Registra un hecho depurado. `kind`/`detail` deben ser metadatos
    /// cerrados del productor; cualquier texto con comillas, barras
    /// invertidas, controles o exceso de longitud se rechaza sin tocar
    /// el estado, igual que un hecho que no cabe ni con la ventana
    /// vacía.
    pub fn record(
        &mut self,
        source: Source,
        actor: Actor,
        kind: &str,
        detail: &str,
    ) -> Result<Fact, EvidenceError> {
        self.push_fact(source, actor, kind, detail)
    }

    /// Inserta un marcador de hueco en la época vigente sin cambiar de
    /// época: declara «aquí falta algo» cuando el productor detecta una
    /// pérdida aguas arriba que la rotación no ha causado.
    pub fn record_gap(&mut self, reason: &str) -> Result<Fact, EvidenceError> {
        let detail = format!("reason={reason}");
        self.push_fact(Source::Evidence, Actor::System, GAP_KIND, &detail)
    }

    /// Reinicia la ventana (misma instancia, época nueva): inserta el
    /// marcador de hueco como primer hecho de la época nueva.
    pub fn restart(&mut self, reason: &str) -> Result<Fact, EvidenceError> {
        let detail = format!("reason={reason} prev_epoch={}", self.epoch);
        if !validate_text(&detail, MAX_DETAIL_LEN, true) {
            return Err(EvidenceError::InvalidDetail);
        }
        let prev_epoch = self.epoch;
        let prev_seq = self.next_seq;
        self.epoch += 1;
        self.next_seq = 1;
        let fact = self.push_fact(Source::Evidence, Actor::System, GAP_KIND, &detail);
        if fact.is_err() {
            self.epoch = prev_epoch;
            self.next_seq = prev_seq;
        }
        fact
    }

    /// Cambia de instancia (nueva ejecución/sesión): época nueva,
    /// secuencia reiniciada y marcador explícito que nombra la
    /// instancia anterior. Los hechos viejos retenidos quedan
    /// separados por el marcador: reconstruirlos exige reconocer el
    /// corte.
    pub fn rotate_instance(&mut self, new_instance: InstanceId) -> Result<Fact, EvidenceError> {
        let detail = format!(
            "reason=instance_restart prev_instance={} prev_epoch={}",
            self.instance, self.epoch
        );
        if !validate_text(&detail, MAX_DETAIL_LEN, true) {
            return Err(EvidenceError::InvalidDetail);
        }
        let prev_instance = self.instance.clone();
        let prev_epoch = self.epoch;
        let prev_seq = self.next_seq;
        self.instance = new_instance;
        self.epoch += 1;
        self.next_seq = 1;
        match self.push_fact(Source::Evidence, Actor::System, GAP_KIND, &detail) {
            Ok(fact) => Ok(fact),
            Err(e) => {
                self.instance = prev_instance;
                self.epoch = prev_epoch;
                self.next_seq = prev_seq;
                Err(e)
            }
        }
    }

    /// Congela («aquí me he perdido») hasta `window_ms` de historia
    /// retenida en este instante: aplica la rotación por tiempo,
    /// copia los hechos y calcula pérdidas y huecos. La copia queda
    /// guardada hasta descartarla; rotaciones posteriores de la
    /// ventana no la alteran. Sobre una ventana sin hechos devuelve
    /// una marca vacía que no reclama captura alguna.
    pub fn mark(&mut self) -> Mark {
        self.mark_inner(None)
    }

    /// Como [`EvidenceWindow::mark`], pero congela además la
    /// frontera de terminal dada (BEG-081): pendientes, en vuelo,
    /// aplicados y descartados de ese instante. Si la frontera
    /// era parcial, la marca lo declara para siempre
    /// (`terminal_partial`, `complete:false`) aunque la cola se
    /// vacíe o se resincronice después.
    pub fn mark_with_fence(&mut self, fence: &crate::pressure::Fence) -> Mark {
        self.mark_inner(Some(fence))
    }

    fn mark_inner(&mut self, fence: Option<&crate::pressure::Fence>) -> Mark {
        let now = self.clock.now_ms();
        self.evict_expired(now);
        let facts: Vec<Fact> = self.facts.iter().cloned().collect();
        let mut gaps = check_contiguity(&facts);
        let truncated = self.dropped_facts > 0
            && match facts.first() {
                None => true,
                Some(f) => f.instance != self.genesis_instance || f.epoch != 1 || f.seq != 1,
            };
        if truncated {
            gaps.insert(
                0,
                Gap {
                    kind: GapKind::EvictedBefore,
                    instance: self.genesis_instance.clone(),
                    epoch: 1,
                    expected_seq: Some(1),
                    found_seq: facts.first().map(|f| f.seq),
                },
            );
        }
        let mark = Mark {
            id: self.next_mark_id,
            instance: self.instance.clone(),
            frozen_at_ms: now,
            session_started_at_ms: self.session_started_at_ms,
            facts,
            dropped_facts: self.dropped_facts,
            dropped_bytes: self.dropped_bytes,
            terminal_pending_bytes: fence.map(|f| f.pending_bytes).unwrap_or(0),
            terminal_in_flight_bytes: fence.map(|f| f.in_flight_bytes).unwrap_or(0),
            terminal_applied_bytes: fence.map(|f| f.applied_bytes).unwrap_or(0),
            terminal_discarded_bytes: fence.map(|f| f.discarded_bytes).unwrap_or(0),
            terminal_discarded_since_resync: fence
                .map(|f| f.discarded_since_resync)
                .unwrap_or(0),
            terminal_resync_epoch: fence.map(|f| f.resync_epoch).unwrap_or(0),
            terminal_partial: fence.map(|f| f.is_partial()).unwrap_or(false),
            truncated,
            gaps,
        };
        self.next_mark_id += 1;
        if self.marks.len() >= MAX_MARKS {
            let oldest = *self.marks.keys().min().expect("hay marcas");
            self.marks.remove(&oldest);
            self.dropped_marks += 1;
        }
        self.marks.insert(mark.id, mark.clone());
        mark
    }

    pub fn get_mark(&self, id: u64) -> Option<&Mark> {
        self.marks.get(&id)
    }

    /// Marcas en orden de creación.
    pub fn marks(&self) -> Vec<&Mark> {
        let mut marks: Vec<&Mark> = self.marks.values().collect();
        marks.sort_by_key(|m| m.id);
        marks
    }

    /// Descarta una marca congelada y libera su copia. `false` si no
    /// existe: descartar dos veces no es un éxito silencioso.
    pub fn discard_mark(&mut self, id: u64) -> bool {
        self.marks.remove(&id).is_some()
    }

    pub fn status(&self) -> WindowStatus {
        WindowStatus {
            instance: self.instance.clone(),
            epoch: self.epoch,
            fact_count: self.facts.len(),
            bytes: self.bytes,
            dropped_facts: self.dropped_facts,
            dropped_bytes: self.dropped_bytes,
            mark_count: self.marks.len(),
            dropped_marks: self.dropped_marks,
            session_started_at_ms: self.session_started_at_ms,
            window_ms: self.config.window_ms,
            max_bytes: self.config.max_bytes,
        }
    }

    fn push_fact(
        &mut self,
        source: Source,
        actor: Actor,
        kind: &str,
        detail: &str,
    ) -> Result<Fact, EvidenceError> {
        if !validate_text(kind, MAX_KIND_LEN, false) {
            return Err(EvidenceError::InvalidKind);
        }
        if !validate_text(detail, MAX_DETAIL_LEN, true) {
            return Err(EvidenceError::InvalidDetail);
        }
        let cost = fact_cost(kind, detail);
        if cost > self.config.max_bytes {
            return Err(EvidenceError::OversizedFact {
                cost,
                max_bytes: self.config.max_bytes,
            });
        }
        let now = self.clock.now_ms();
        self.evict_expired(now);
        while self.bytes + cost > self.config.max_bytes && !self.facts.is_empty() {
            self.pop_oldest();
        }
        let fact = Fact {
            source,
            instance: self.instance.clone(),
            epoch: self.epoch,
            seq: self.next_seq,
            actor,
            at_ms: now,
            kind: kind.to_string(),
            detail: detail.to_string(),
        };
        self.next_seq += 1;
        self.bytes += cost;
        self.facts.push_back(fact.clone());
        Ok(fact)
    }

    /// Expulsa desde el frente los hechos con edad >= `window_ms`.
    /// Asume relojes no decrecientes dentro de una ventana (el de
    /// pared puede retroceder por NTP: entonces nada expira hasta que
    /// el tiempo lo supera, que es el lado conservador).
    fn evict_expired(&mut self, now_ms: u64) {
        while let Some(front) = self.facts.front() {
            if now_ms.saturating_sub(front.at_ms) >= self.config.window_ms {
                self.pop_oldest();
            } else {
                break;
            }
        }
    }

    fn pop_oldest(&mut self) {
        if let Some(fact) = self.facts.pop_front() {
            let cost = fact.byte_cost();
            self.bytes -= cost;
            self.dropped_facts += 1;
            self.dropped_bytes += cost as u64;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instance(tag: &str) -> InstanceId {
        InstanceId::new(tag).unwrap()
    }

    fn rec(w: &mut EvidenceWindow<ManualClock>, kind: &str) -> Fact {
        w.record(Source::Session, Actor::Operator, kind, "detail=x")
            .unwrap()
    }

    fn kinds(facts: &[Fact]) -> Vec<&str> {
        facts.iter().map(|f| f.kind.as_str()).collect()
    }

    fn manual_fact(inst: &str, epoch: u64, seq: u64, kind: &str) -> Fact {
        Fact {
            source: Source::Session,
            instance: instance(inst),
            epoch,
            seq,
            actor: Actor::Unknown,
            at_ms: 0,
            kind: kind.to_string(),
            detail: "detail=x".to_string(),
        }
    }

    #[test]
    fn default_horizon_is_30s_and_config_cannot_exceed_it() {
        assert_eq!(DEFAULT_WINDOW_MS, 30_000);
        assert_eq!(MAX_WINDOW_MS, 30_000);
        let cfg = WindowConfig::new(10 * 60_000, DEFAULT_MAX_BYTES);
        assert_eq!(cfg.window_ms, MAX_WINDOW_MS);
        assert_eq!(WindowConfig::default().window_ms, 30_000);
    }

    #[test]
    fn rotation_by_time_with_simulated_clock() {
        let clock = ManualClock::new(0);
        let mut w = EvidenceWindow::new(
            WindowConfig::new(5_000, 1_000_000),
            instance("inst-a"),
            clock.clone(),
        );
        rec(&mut w, "a");
        rec(&mut w, "b");
        clock.advance(4_999);
        rec(&mut w, "c");
        // A y b cumplen 5 s de edad al registrar d: rotan fuera.
        clock.advance(1);
        rec(&mut w, "d");
        let status = w.status();
        assert_eq!(status.fact_count, 2);
        assert_eq!(status.dropped_facts, 2);
        assert!(status.dropped_bytes > 0);
        let mark = w.mark();
        assert_eq!(kinds(&mark.facts), vec!["c", "d"]);
        assert!(mark.truncated);
        assert!(!mark.is_complete());
        assert!(mark.gaps.iter().any(|g| g.kind == GapKind::EvictedBefore));
        let json = mark.to_json();
        assert!(json.contains("\"dropped_facts\":2"), "json={json}");
        assert!(json.contains("\"truncated\":true"), "json={json}");
    }

    #[test]
    fn rotation_by_bytes_counts_losses() {
        // kind "k" + detail "d": coste 48 + 1 + 1 = 50 por hecho.
        let clock = ManualClock::new(0);
        let mut w = EvidenceWindow::new(
            WindowConfig::new(30_000, 120),
            instance("inst-a"),
            clock.clone(),
        );
        for _ in 0..4 {
            w.record(Source::Session, Actor::Unknown, "k", "d").unwrap();
        }
        let status = w.status();
        assert_eq!(status.fact_count, 2);
        assert_eq!(status.bytes, 100);
        assert_eq!(status.dropped_facts, 2);
        assert_eq!(status.dropped_bytes, 100);
        let mark = w.mark();
        let seqs: Vec<u64> = mark.facts.iter().map(|f| f.seq).collect();
        assert_eq!(seqs, vec![3, 4]);
        assert!(mark.truncated);
        assert!(!mark.is_complete());
    }

    #[test]
    fn oversized_fact_is_rejected_without_touching_state() {
        let clock = ManualClock::new(0);
        let mut w = EvidenceWindow::new(WindowConfig::new(30_000, 120), instance("inst-a"), clock);
        let big = "d".repeat(200);
        let err = w.record(Source::Session, Actor::Unknown, "k", &big);
        assert_eq!(
            err,
            Err(EvidenceError::OversizedFact {
                cost: 48 + 1 + 200,
                max_bytes: 120
            })
        );
        assert_eq!(w.status().fact_count, 0);
        assert_eq!(w.status().dropped_facts, 0);
    }

    #[test]
    fn invalid_texts_are_rejected_without_touching_state() {
        let clock = ManualClock::new(0);
        let mut w = EvidenceWindow::new(WindowConfig::default(), instance("inst-a"), clock);
        for kind in ["", "con\"comillas", "con\\barra", "con\nsalto"] {
            assert_eq!(
                w.record(Source::Session, Actor::Unknown, kind, "d"),
                Err(EvidenceError::InvalidKind),
                "kind={kind:?}"
            );
        }
        for detail in ["con\"comillas", "con\nsalto", "con\\barra"] {
            assert_eq!(
                w.record(Source::Session, Actor::Unknown, "k", detail),
                Err(EvidenceError::InvalidDetail),
                "detail={detail:?}"
            );
        }
        let long = "d".repeat(MAX_DETAIL_LEN + 1);
        assert_eq!(
            w.record(Source::Session, Actor::Unknown, "k", &long),
            Err(EvidenceError::InvalidDetail)
        );
        assert_eq!(w.status().fact_count, 0);
    }

    #[test]
    fn instance_change_inserts_gap_marker_and_resets_sequence() {
        let clock = ManualClock::new(1_000);
        let mut w = EvidenceWindow::new(WindowConfig::default(), instance("inst-a"), clock.clone());
        let a1 = rec(&mut w, "a");
        rec(&mut w, "b");
        let gap = w.rotate_instance(instance("inst-b")).unwrap();
        assert!(gap.is_gap());
        assert_eq!(gap.instance, instance("inst-b"));
        assert_eq!((gap.epoch, gap.seq), (2, 1));
        assert!(
            gap.detail.contains("instance_restart"),
            "detail={}",
            gap.detail
        );
        assert!(gap.detail.contains("inst-a"), "detail={}", gap.detail);
        assert_eq!(gap.actor, Actor::System);
        assert!(gap.actor.is_known());
        let c = rec(&mut w, "c");
        assert_eq!((c.epoch, c.seq), (2, 2));
        // La identidad completa distingue sesiones: inst-a/1/1 != inst-b/2/1.
        assert_ne!(
            (a1.instance.clone(), a1.epoch, a1.seq),
            (gap.instance.clone(), gap.epoch, gap.seq)
        );
        let mark = w.mark();
        assert_eq!(kinds(&mark.facts), vec!["a", "b", GAP_KIND, "c"]);
        assert!(mark.gaps.is_empty(), "gaps={:?}", mark.gaps);
        assert!(mark.is_complete());
        assert_eq!(mark.instance, instance("inst-b"));
    }

    #[test]
    fn restart_same_instance_bumps_epoch_with_gap_marker() {
        let clock = ManualClock::new(0);
        let mut w = EvidenceWindow::new(WindowConfig::default(), instance("inst-a"), clock);
        rec(&mut w, "a");
        let gap = w.restart("reinicio").unwrap();
        assert_eq!((gap.epoch, gap.seq), (2, 1));
        assert_eq!(gap.instance, instance("inst-a"));
        assert!(gap.detail.contains("prev_epoch=1"), "detail={}", gap.detail);
        let mark = w.mark();
        assert!(mark.is_complete(), "gaps={:?}", mark.gaps);
        assert_eq!(mark.facts.len(), 2);
    }

    #[test]
    fn two_sessions_with_same_counter_are_not_joined_silently() {
        let clock_a = ManualClock::new(0);
        let mut wa = EvidenceWindow::new(WindowConfig::default(), instance("sesion-a"), clock_a);
        let a1 = rec(&mut wa, "a");
        let a2 = rec(&mut wa, "b");
        let clock_b = ManualClock::new(0);
        let mut wb = EvidenceWindow::new(WindowConfig::default(), instance("sesion-b"), clock_b);
        let b1 = rec(&mut wb, "a");
        let b2 = rec(&mut wb, "b");
        // Mismo contador de secuencia, distinta instancia: no se confunden.
        assert_eq!(a1.seq, b1.seq);
        assert_eq!(a2.seq, b2.seq);
        assert_ne!(a1.instance, b1.instance);
        // Unir ambas historias sin marcador es un hueco denunciable.
        let joined = vec![a1, a2, b1, b2];
        let gaps = check_contiguity(&joined);
        assert!(
            gaps.iter()
                .any(|g| g.kind == GapKind::InstanceWithoutMarker),
            "gaps={gaps:?}"
        );
        // Cambio de época en la misma instancia, tampoco sin marcador.
        let joined = vec![
            manual_fact("inst-a", 1, 1, "a"),
            manual_fact("inst-a", 2, 1, "b"),
        ];
        let gaps = check_contiguity(&joined);
        assert!(
            gaps.iter().any(|g| g.kind == GapKind::EpochWithoutMarker),
            "gaps={gaps:?}"
        );
    }

    #[test]
    fn sequence_jump_is_reported_not_smoothed_over() {
        let joined = vec![
            manual_fact("inst-a", 1, 1, "a"),
            manual_fact("inst-a", 1, 3, "c"),
        ];
        let gaps = check_contiguity(&joined);
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].kind, GapKind::SequenceJump);
        assert_eq!(gaps[0].expected_seq, Some(2));
        assert_eq!(gaps[0].found_seq, Some(3));
        // Con marcador de hueco entre épocas sí encaja.
        let ok = vec![
            manual_fact("inst-a", 1, 1, "a"),
            manual_fact("inst-b", 2, 1, GAP_KIND),
            manual_fact("inst-b", 2, 2, "b"),
        ];
        assert!(check_contiguity(&ok).is_empty());
    }

    #[test]
    fn evicted_gap_marker_leaves_detectable_hole() {
        // Coste 57 por hecho (detail "detail=x"): caben 3 en 200 bytes
        // (171). La rotación acabará expulsando el marcador.
        let clock = ManualClock::new(0);
        let mut w = EvidenceWindow::new(
            WindowConfig::new(30_000, 200),
            instance("inst-a"),
            clock.clone(),
        );
        rec(&mut w, "a");
        w.rotate_instance(instance("inst-b")).unwrap();
        rec(&mut w, "x");
        rec(&mut w, "y");
        rec(&mut w, "z");
        rec(&mut w, "w");
        let mark = w.mark();
        assert!(mark.truncated, "mark={mark:?}");
        assert!(!mark.is_complete());
        assert!(mark.gaps.iter().any(|g| g.kind == GapKind::EvictedBefore));
        assert!(mark.gaps.iter().any(|g| g.kind == GapKind::SequenceJump));
        // Nada de lo retenido afirma ser la época 1 completa.
        assert!(mark.facts.iter().all(|f| f.epoch == 2));
    }

    #[test]
    fn mark_freezes_a_snapshot_that_rotation_cannot_alter() {
        let clock = ManualClock::new(0);
        let mut w = EvidenceWindow::new(
            WindowConfig::new(5_000, 1_000_000),
            instance("inst-a"),
            clock.clone(),
        );
        rec(&mut w, "a");
        rec(&mut w, "b");
        let mark = w.mark();
        assert_eq!(kinds(&mark.facts), vec!["a", "b"]);
        // La ventana rota después: la copia congelada no se inmuta.
        clock.advance(10_000);
        rec(&mut w, "c");
        let stored = w.get_mark(mark.id).expect("la marca sigue guardada");
        assert_eq!(kinds(&stored.facts), vec!["a", "b"]);
        assert!(stored.is_complete());
        assert_eq!(w.status().dropped_facts, 2);
    }

    #[test]
    fn discard_mark_removes_the_frozen_copy_once() {
        let clock = ManualClock::new(0);
        let mut w = EvidenceWindow::new(WindowConfig::default(), instance("inst-a"), clock);
        rec(&mut w, "a");
        let mark = w.mark();
        assert_eq!(w.status().mark_count, 1);
        assert!(w.discard_mark(mark.id));
        assert!(w.get_mark(mark.id).is_none());
        assert_eq!(w.status().mark_count, 0);
        // Descartar de nuevo no finge éxito.
        assert!(!w.discard_mark(mark.id));
        // La ventana viva conserva sus hechos: descartar solo libera
        // la copia congelada.
        assert_eq!(w.status().fact_count, 1);
    }

    #[test]
    fn mark_before_any_fact_fabricates_no_capture() {
        let clock = ManualClock::new(42_000);
        let mut w = EvidenceWindow::new(WindowConfig::default(), instance("inst-a"), clock.clone());
        let mark = w.mark();
        assert!(mark.facts.is_empty());
        assert_eq!(mark.dropped_facts, 0);
        assert!(!mark.truncated);
        assert!(mark.is_complete());
        assert_eq!(mark.session_started_at_ms, 42_000);
        let json = mark.to_json();
        assert!(
            json.contains("\"note\":\"no_facts_since_session_start\""),
            "json={json}"
        );
        assert!(json.contains("\"facts\":[]"), "json={json}");
        // Ni siquiera fingiendo que pasó tiempo aparece historia previa.
        clock.advance(120_000);
        let later = w.mark();
        assert!(later.facts.is_empty());
        assert_eq!(later.session_started_at_ms, 42_000);
    }

    #[test]
    fn mark_after_horizon_expires_reports_the_loss() {
        let clock = ManualClock::new(0);
        let mut w = EvidenceWindow::new(
            WindowConfig::new(30_000, DEFAULT_MAX_BYTES),
            instance("inst-a"),
            clock.clone(),
        );
        rec(&mut w, "viejo");
        clock.advance(30_001);
        // Sin hechos nuevos: congelar aplica la rotación por tiempo.
        let mark = w.mark();
        assert!(mark.facts.is_empty());
        assert_eq!(mark.dropped_facts, 1);
        assert!(mark.truncated);
        assert!(!mark.is_complete());
        assert!(mark.gaps.iter().any(|g| g.kind == GapKind::EvictedBefore));
        assert!(!mark.to_json().contains("no_facts_since_session_start"));
    }

    #[test]
    fn facts_carry_source_instance_epoch_seq_and_actor() {
        let clock = ManualClock::new(7);
        let mut w = EvidenceWindow::new(WindowConfig::default(), instance("inst-x"), clock);
        let known = w
            .record(
                Source::Supervisor,
                Actor::Supervisor,
                "session_started",
                "state=running",
            )
            .unwrap();
        assert_eq!(known.source, Source::Supervisor);
        assert!(known.actor.is_known());
        assert_eq!((known.epoch, known.seq, known.at_ms), (1, 1, 7));
        let json = known.to_json();
        assert!(json.contains("\"instance\":\"inst-x\""), "json={json}");
        assert!(json.contains("\"actor\":\"supervisor\""), "json={json}");
        let anonymous = w
            .record(Source::Session, Actor::Unknown, "algo", "")
            .unwrap();
        assert_eq!(anonymous.actor, Actor::Unknown);
        assert!(!anonymous.actor.is_known());
        assert!(anonymous.to_json().contains("\"actor\":\"unknown\""));
    }

    #[test]
    fn window_does_not_survive_its_owner() {
        // Nada de este módulo toca disco: una ventana nueva con la
        // MISMA instancia nace vacía, sin marcas ni pérdidas.
        {
            let clock = ManualClock::new(0);
            let mut w =
                EvidenceWindow::new(WindowConfig::default(), instance("misma-instancia"), clock);
            rec(&mut w, "a");
            w.mark();
        }
        let clock = ManualClock::new(0);
        let w = EvidenceWindow::new(WindowConfig::default(), instance("misma-instancia"), clock);
        let status = w.status();
        assert_eq!(status.fact_count, 0);
        assert_eq!(status.mark_count, 0);
        assert_eq!(status.dropped_facts, 0);
        assert!(w.get_mark(1).is_none());
    }

    #[test]
    fn status_and_marks_render_loss_counters() {
        let clock = ManualClock::new(0);
        let mut w = EvidenceWindow::new(WindowConfig::new(30_000, 120), instance("inst-a"), clock);
        for _ in 0..3 {
            w.record(Source::Session, Actor::Unknown, "k", "d").unwrap();
        }
        let mark = w.mark();
        let status_json = w.status().to_json();
        assert!(status_json.contains("\"dropped_facts\":1"), "{status_json}");
        assert!(status_json.contains("\"mark_count\":1"), "{status_json}");
        let list = render_marks_json(&w.marks());
        assert!(list.contains(&format!("\"mark_id\":{}", mark.id)), "{list}");
        assert!(list.contains("\"dropped_facts\":1"), "{list}");
        assert!(list.contains("\"complete\":false"), "{list}");
    }

    #[test]
    fn marca_con_frontera_terminal_parcial_y_resync_sin_reescribir() {
        // BEG-081 AC1+AC2+AC3 en la marca: la frontera congela
        // pendientes/aplicados/descartados; con descarte la marca
        // es parcial aunque la cola ya esté vacía; tras acreditar
        // la resincronización, la marca nueva es plena y la
        // anterior almacenada sigue parcial. Control sin pérdidas:
        // frontera plena y marca completa.
        use crate::pressure::{Coalesce, SourceKind};
        let clock = ManualClock::new(0);
        let mut w = EvidenceWindow::new(WindowConfig::default(), instance("inst-a"), clock);
        rec(&mut w, "a");
        let q = crate::pressure::PressureQueue::new();
        let full = q.fence();
        assert!(full.is_complete());
        let control = w.mark_with_fence(&full);
        assert!(control.is_complete(), "control sin pérdidas: {control:?}");
        assert_eq!(control.terminal_applied_bytes, 0);
        // Saturación con descarte y drenado completo.
        for i in 0..crate::pressure::MAX_PENDING {
            q.offer(SourceKind::Domain, &format!("op-{i}"), b"d".to_vec(), Coalesce::Replace);
        }
        assert_eq!(
            q.offer(SourceKind::Domain, "op-extra", b"xy".to_vec(), Coalesce::Replace),
            crate::pressure::OfferOutcome::DroppedOverflow
        );
        while let Some(d) = q.take_next(Some(std::time::Duration::from_secs(2))) {
            assert!(q.ack(d.seq));
        }
        let drained_partial = q.fence();
        assert_eq!(drained_partial.pending, 0);
        assert!(drained_partial.is_partial(), "drenada pero con descarte");
        let partial = w.mark_with_fence(&drained_partial);
        assert!(!partial.is_complete(), "la marca no finge integridad: {partial:?}");
        assert!(partial.terminal_partial);
        assert_eq!(partial.terminal_discarded_bytes, 2);
        assert_eq!(partial.terminal_discarded_since_resync, 2);
        assert_eq!(partial.terminal_applied_bytes, crate::pressure::MAX_PENDING as u64);
        let json = partial.to_json();
        assert!(json.contains("\"complete\":false"), "{json}");
        assert!(json.contains("\"discarded_since_resync\":2"), "{json}");
        assert!(json.contains("\"partial\":true"), "{json}");
        // Resincronización acreditada: marca futura plena, la
        // almacenada no se reescribe.
        q.offer(SourceKind::Pty, "pty-stream", b"\x1bc".to_vec(), Coalesce::Append);
        let ris = q.take_next(Some(std::time::Duration::from_secs(2))).unwrap();
        assert!(q.ack(ris.seq));
        q.accredit_resync(ris.seq);
        let recovered = w.mark_with_fence(&q.fence());
        assert!(recovered.is_complete(), "época íntegra: {recovered:?}");
        assert_eq!(recovered.terminal_resync_epoch, 1);
        assert_eq!(recovered.terminal_discarded_bytes, 2, "el acumulado se conserva");
        let stored = w.get_mark(partial.id).expect("la marca parcial sigue");
        assert!(!stored.is_complete());
        assert!(stored.terminal_partial);
        let list = render_marks_json(&w.marks());
        assert!(list.contains("\"terminal_partial\":true"), "{list}");
        assert!(list.contains("\"terminal_partial\":false"), "{list}");
    }

    #[test]
    fn mark_retention_is_bounded_under_mass_freeze() {
        // Fuga de memoria: las marcas congeladas deben ser acotadas
        // y las expulsiones deben quedar declaradas en el estado.
        let clock = ManualClock::new(0);
        let mut w = EvidenceWindow::new(WindowConfig::default(), instance("inst-a"), clock);
        rec(&mut w, "a");
        for _ in 0..100 {
            w.mark();
        }
        assert!(w.marks().len() <= 32, "marks={}", w.marks().len());
        let json = w.status().to_json();
        assert!(json.contains("\"dropped_marks\":68"), "json={json}");
    }
}
