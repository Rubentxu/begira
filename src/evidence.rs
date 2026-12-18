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
//!
//! BEG-123 (flight recorder): [`FlightRecorder`] compone varias
//! ventanas —una por ámbito ([`ScopeId`])— sin crear un almacén
//! paralelo de situación: cada ámbito es una `EvidenceWindow`
//! normal (mismas cotas de bytes/edad y mismos contadores de
//! rotación) y las anomalías congelan una copia del contexto
//! previo retenido más los hechos posteriores que lleguen dentro
//! de la ventana posterior. El ámbito y la revisión de anclaje
//! los aporta el productor desde la situación incremental
//! (BEG-120/BEG-121: clave de sujeto por identidad observada y
//! `Situation::revision()`); el recorder solo valida la cadena
//! del ámbito y nunca avanza la revisión por su cuenta. Bajo
//! carga sostenida, el muestreo rutinario se adapta a la
//! ocupación del ámbito y la contrapresión rechaza lo rutinario
//! declarado en vez de desalojar historia: toda pérdida queda
//! contada (`sampled_out`, `backpressured`, `dropped_*`).
//! Revocar detiene toda captura nueva (fallo cerrado contado);
//! exportar un contexto exige el fragmento `marcas` ya aprobado
//! del catálogo de hallazgos (BEG-119) y solo entrega el resumen
//! sin hechos, como `summarize_marks`: no se abre ningún canal
//! de exportación nuevo. `screen.rs` no forma parte: su rejilla
//! ya es intrínsecamente acotada (BEG-109) y volcar texto libre
//! de pantalla en la evidencia rompería la regla «solo
//! metadatos» de este módulo (la pantalla viaja por su propio
//! fragmento aprobado, `pantalla`).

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
#[derive(Clone, Copy, Debug, Default)]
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

// ---------------------------------------------------------------------
// Flight recorder por ámbito (BEG-123): composición selectiva sobre
// EvidenceWindow, no un almacén paralelo. Cada ámbito declarado es
// una ventana normal (bytes+edad, contadores `dropped_*`); encima,
// muestreo adaptativo y contrapresión para lo rutinario, y una
// copia congelada de contexto previo/posterior por anomalía.

/// Longitud máxima del nombre de ámbito (p. ej. la clave de sujeto
/// de BEG-121 renderizada: aplicación/ventana/pid/generación).
pub const MAX_SCOPE_LEN: usize = 128;
/// Ámbitos declarados retenidos a la vez.
pub const MAX_SCOPES: usize = 16;
/// Contextos de anomalía retenidos a la vez; al llenar, el más
/// antiguo se expulsa contando en `dropped_anomalies`.
pub const MAX_ANOMALIES: usize = 32;
/// Tope de hechos de contexto previo o posterior por anomalía.
pub const MAX_CONTEXT_FACTS: usize = 64;
pub const DEFAULT_PRE_CONTEXT: usize = 16;
pub const DEFAULT_POST_CONTEXT: usize = 16;
pub const DEFAULT_POST_WINDOW_MS: u64 = 5_000;
/// Muestreo rutinario máximo: 1 de cada 1024 incluso bajo presión.
pub const MAX_SAMPLE_EVERY: u32 = 1024;
/// Ocupación (por mil) desde la que el muestreo se cuadruplica.
const SAMPLE_TIER2_PERMILLE: usize = 500;
/// Ocupación (por mil) desde la que el muestreo se multiplica por 16.
const SAMPLE_TIER3_PERMILLE: usize = 750;

/// Ámbito (scope) de captura: cadena corta validada que aporta el
/// productor —el nombre de un subsistema o la clave de sujeto de la
/// situación incremental (BEG-121)—. Dos ámbitos nunca comparten
/// ventana: la carga de uno no desaloja la historia del otro.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ScopeId(String);

impl ScopeId {
    pub fn new(value: &str) -> Result<Self, RecorderError> {
        if !validate_text(value, MAX_SCOPE_LEN, false) {
            return Err(RecorderError::InvalidScope);
        }
        Ok(Self(value.to_string()))
    }

    /// Ámbito desde los ejes discriminantes de un sujeto observado
    /// (BEG-120: aplicación, ventana, pid, generación), en el orden
    /// de `crate::situation::SubjectKey` sin depender de ese módulo:
    /// `aplicacion/ventana/pid/generacion`. Un eje con caracteres
    /// inválidos o un resultado demasiado largo se rechaza entero.
    pub fn from_subject_parts(
        app_name: &str,
        window_id: &str,
        pid: u32,
        generation: u64,
    ) -> Result<Self, RecorderError> {
        Self::new(&format!("{app_name}/{window_id}/{pid}/{generation}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ScopeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Configuración del recorder. Los valores se acotan en
/// [`RecorderConfig::new`]: ningún ámbito ni contexto puede pedir
/// más que los topes del módulo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecorderConfig {
    /// Ventana de cada ámbito (la misma para todos).
    pub window: WindowConfig,
    pub max_scopes: usize,
    /// Hechos retenidos previos a cada anomalía.
    pub pre_context: usize,
    /// Hechos posteriores a capturar por anomalía.
    pub post_context: usize,
    /// Edad máxima (ms) a la que un hecho aún entra en el contexto
    /// posterior de una anomalía; al vencer, el contexto se cierra
    /// declarado incompleto si no reunió `post_context`.
    pub post_window_ms: u64,
    /// Muestreo base de lo rutinario: se conserva 1 de cada N a
    /// ocupación baja (1 = todo). Bajo presión se multiplica
    /// (×4 desde el 50 % de bytes, ×16 desde el 75 %, con tope
    /// [`MAX_SAMPLE_EVERY`]): adaptar la observación sin perder
    /// anomalías, que nunca se muestrean.
    pub sample_every: u32,
    /// Ocupación por mil desde la que lo rutinario se rechaza por
    /// contrapresión (contado) en vez de desalojar historia ya
    /// retenida. Anomalías y contexto posterior la ignoran.
    pub backpressure_permille: u32,
}

impl RecorderConfig {
    pub fn new(window: WindowConfig) -> Self {
        Self {
            window,
            max_scopes: MAX_SCOPES,
            pre_context: DEFAULT_PRE_CONTEXT,
            post_context: DEFAULT_POST_CONTEXT,
            post_window_ms: DEFAULT_POST_WINDOW_MS,
            sample_every: 1,
            backpressure_permille: 900,
        }
    }

    fn clamped(mut self) -> Self {
        self.max_scopes = self.max_scopes.clamp(1, MAX_SCOPES);
        self.pre_context = self.pre_context.min(MAX_CONTEXT_FACTS);
        self.post_context = self.post_context.min(MAX_CONTEXT_FACTS);
        self.post_window_ms = self.post_window_ms.clamp(1, MAX_WINDOW_MS);
        self.sample_every = self.sample_every.clamp(1, MAX_SAMPLE_EVERY);
        self.backpressure_permille = self.backpressure_permille.clamp(1, 1000);
        self
    }
}

impl Default for RecorderConfig {
    fn default() -> Self {
        Self::new(WindowConfig::default()).clamped()
    }
}

/// Errores del recorder. Una oferta rechazada no altera la historia
/// retenida; solo mueve, en su caso, el contador declarado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecorderError {
    InvalidScope,
    /// Revocación vigente: no se captura nada más.
    CaptureRevoked,
    /// La exportación exige el fragmento `marcas` aprobado
    /// (catálogo de hallazgos, BEG-119); sin él no sale ni el
    /// resumen, y la comprobación va antes que la existencia.
    ExportNotApproved,
    AnomalyNotFound {
        id: u64,
    },
    TooManyScopes {
        max: usize,
    },
    Evidence(EvidenceError),
}

impl fmt::Display for RecorderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RecorderError::InvalidScope => write!(f, "ámbito de captura inválido"),
            RecorderError::CaptureRevoked => write!(f, "captura revocada: no se registra nada"),
            RecorderError::ExportNotApproved => {
                write!(f, "exportación sin el fragmento marcas aprobado")
            }
            RecorderError::AnomalyNotFound { id } => write!(f, "anomalía {id} no retenida"),
            RecorderError::TooManyScopes { max } => {
                write!(f, "demasiados ámbitos declarados (máx. {max})")
            }
            RecorderError::Evidence(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for RecorderError {}

impl From<EvidenceError> for RecorderError {
    fn from(e: EvidenceError) -> Self {
        RecorderError::Evidence(e)
    }
}

/// Resultado declarado de una oferta rutinaria o de contexto. No
/// hay oferta válida silenciosa: o el hecho entró, o salió de
/// muestreo, o fue rechazado por contrapresión — y cada salida
/// tiene su contador.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OfferOutcome {
    Recorded(Fact),
    SampledOut,
    Backpressured,
}

/// Contexto congelado de una anomalía: copia de los últimos hechos
/// retenidos del ámbito antes de ella, el hecho anómalo y los
/// posteriores capturados dentro de la ventana posterior. Es una
/// copia como [`Mark`]: la rotación posterior de la ventana no la
/// altera; descartarla ([`FlightRecorder::discard_anomaly`]) o
/// expulsarla al llenar el tope la libera contando el descarte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnomalyContext {
    pub id: u64,
    pub scope: ScopeId,
    /// Revisión de la situación incremental declarada por el
    /// productor al ofrecer la anomalía (BEG-121): el anclaje que
    /// liga este contexto a la situación vigente en ese instante.
    /// El recorder no la interpreta ni la avanza.
    pub anchor_revision: u64,
    pub anomaly_at_ms: u64,
    pub pre: Vec<Fact>,
    pub anomaly: Fact,
    pub post: Vec<Fact>,
    /// `true` solo si se reunieron los `post_context` hechos.
    pub post_complete: bool,
    /// Ya no entra ningún hecho posterior (completo, vencida la
    /// ventana posterior o captura revocada).
    pub post_closed: bool,
    /// Contadores de rotación de la ventana del ámbito al ocurrir
    /// la anomalía: la copia declara qué historia faltaba ya.
    pub dropped_facts_at_anomaly: u64,
    pub dropped_bytes_at_anomaly: u64,
}

impl AnomalyContext {
    pub fn to_json(&self) -> String {
        let facts = |facts: &[Fact]| {
            facts
                .iter()
                .map(|f| f.to_json())
                .collect::<Vec<_>>()
                .join(",")
        };
        format!(
            "{{\"anomaly_id\":{},\"scope\":{},\"anchor_revision\":{},\"anomaly_at_ms\":{},\"pre_count\":{},\"post_count\":{},\"post_complete\":{},\"post_closed\":{},\"dropped_facts_at_anomaly\":{},\"dropped_bytes_at_anomaly\":{},\"pre\":[{}],\"anomaly\":{},\"post\":[{}]}}",
            self.id,
            json_string(self.scope.as_str()),
            self.anchor_revision,
            self.anomaly_at_ms,
            self.pre.len(),
            self.post.len(),
            self.post_complete,
            self.post_closed,
            self.dropped_facts_at_anomaly,
            self.dropped_bytes_at_anomaly,
            facts(&self.pre),
            self.anomaly.to_json(),
            facts(&self.post),
        )
    }
}

/// Resumen exportable de un contexto: solo conteos y anclas, sin
/// ningún hecho — el mismo perímetro que el resumen de marcas de
/// los hallazgos. Solo sale con el fragmento `marcas` aprobado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnomalySummary {
    pub id: u64,
    pub scope: ScopeId,
    pub anchor_revision: u64,
    pub anomaly_at_ms: u64,
    pub anomaly_kind: String,
    pub pre_count: usize,
    pub post_count: usize,
    pub post_complete: bool,
    pub post_closed: bool,
    pub dropped_facts_at_anomaly: u64,
}

impl AnomalySummary {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"anomaly_id\":{},\"scope\":{},\"anchor_revision\":{},\"anomaly_at_ms\":{},\"anomaly_kind\":{},\"pre_count\":{},\"post_count\":{},\"post_complete\":{},\"post_closed\":{},\"dropped_facts_at_anomaly\":{}}}",
            self.id,
            json_string(self.scope.as_str()),
            self.anchor_revision,
            self.anomaly_at_ms,
            json_string(&self.anomaly_kind),
            self.pre_count,
            self.post_count,
            self.post_complete,
            self.post_closed,
            self.dropped_facts_at_anomaly,
        )
    }
}

/// Estado de un ámbito: su ventana y los contadores propios del
/// recorder (muestreo y contrapresión no son rotación: no se
/// mezclan con `dropped_*` de la ventana).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScopeStatus {
    pub scope: ScopeId,
    pub window: WindowStatus,
    pub offered: u64,
    pub recorded: u64,
    pub sampled_out: u64,
    pub backpressured: u64,
    pub open_anomalies: usize,
}

impl ScopeStatus {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"scope\":{},\"window\":{},\"offered\":{},\"recorded\":{},\"sampled_out\":{},\"backpressured\":{},\"open_anomalies\":{}}}",
            json_string(self.scope.as_str()),
            self.window.to_json(),
            self.offered,
            self.recorded,
            self.sampled_out,
            self.backpressured,
            self.open_anomalies,
        )
    }
}

/// Estado agregado del recorder, con el detalle por ámbito.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecorderStatus {
    pub revoked: bool,
    pub revoked_offers: u64,
    pub rejected_scopes: u64,
    pub invalid_offers: u64,
    pub dropped_anomalies: u64,
    pub anomaly_count: usize,
    pub scopes: Vec<ScopeStatus>,
}

impl RecorderStatus {
    pub fn to_json(&self) -> String {
        let scopes = self
            .scopes
            .iter()
            .map(|s| s.to_json())
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"revoked\":{},\"revoked_offers\":{},\"rejected_scopes\":{},\"invalid_offers\":{},\"dropped_anomalies\":{},\"anomaly_count\":{},\"scopes\":[{}]}}",
            self.revoked,
            self.revoked_offers,
            self.rejected_scopes,
            self.invalid_offers,
            self.dropped_anomalies,
            self.anomaly_count,
            scopes,
        )
    }
}

struct ScopeState<C: Clock> {
    window: EvidenceWindow<C>,
    offered: u64,
    recorded: u64,
    sampled_out: u64,
    backpressured: u64,
    routine_seen: u64,
    open_anomalies: Vec<u64>,
}

/// Flight recorder selectivo (BEG-123). Invariantes:
///
/// - Por ámbito: cada [`ScopeId`] declarado tiene su propia
///   ventana circular (bytes y edad de [`WindowConfig`]); la
///   identidad de hecho `(instancia, época, secuencia)` se
///   completa con el ámbito del contexto que la retiene.
/// - Contabilidad cerrada por ámbito:
///   `offered == recorded + sampled_out + backpressured` para las
///   ofertas válidas que llegaron al ámbito; las rechazadas por
///   revocación, exceso de ámbitos o texto inválido van a su
///   contador agregado y nunca cuentan como pérdida silenciosa.
/// - Anomalía y contexto posterior nunca se muestrean ni sufren
///   contrapresión: pueden desalojar hechos rutinarios retenidos
///   solo por la rotación normal de la ventana (contada en sus
///   `dropped_*`), jamás sin declarar.
/// - Revocado, ningún `offer` registra nada (BEG-119: parar
///   revoca); los contextos ya congelados se conservan, con su
///   captura posterior cerrada.
pub struct FlightRecorder<C: Clock + Clone> {
    config: RecorderConfig,
    clock: C,
    instance: InstanceId,
    scopes: HashMap<ScopeId, ScopeState<C>>,
    scope_order: Vec<ScopeId>,
    anomalies: HashMap<u64, AnomalyContext>,
    next_anomaly_id: u64,
    revoked: bool,
    revoked_offers: u64,
    rejected_scopes: u64,
    invalid_offers: u64,
    dropped_anomalies: u64,
}

impl<C: Clock + Clone> FlightRecorder<C> {
    pub fn new(config: RecorderConfig, instance: InstanceId, clock: C) -> Self {
        Self {
            config: config.clamped(),
            clock,
            instance,
            scopes: HashMap::new(),
            scope_order: Vec::new(),
            anomalies: HashMap::new(),
            next_anomaly_id: 1,
            revoked: false,
            revoked_offers: 0,
            rejected_scopes: 0,
            invalid_offers: 0,
            dropped_anomalies: 0,
        }
    }

    pub fn config(&self) -> RecorderConfig {
        self.config
    }

    pub fn is_revoked(&self) -> bool {
        self.revoked
    }

    /// Revoca la captura: ningún `offer` posterior registra nada
    /// y la captura posterior abierta se cierra (declarada en cada
    /// contexto). Devuelve `true` solo en la transición;
    /// revocar dos veces no finge una segunda revocación.
    pub fn revoke(&mut self) -> bool {
        if self.revoked {
            return false;
        }
        self.revoked = true;
        for ctx in self.anomalies.values_mut() {
            ctx.post_closed = true;
        }
        for state in self.scopes.values_mut() {
            state.open_anomalies.clear();
        }
        true
    }

    /// Ofrece un hecho al ámbito indicado.
    ///
    /// `anomaly=true` registra siempre el hecho y abre su contexto
    /// (previo retenido + posteriores hasta agotar la cuota o la
    /// ventana posterior); `anchor_revision` es la revisión de la
    /// situación que el productor declara en ese instante (en
    /// ofertas no anómalas se ignora: solo se ancla lo anómalo).
    /// Lo demás es rutinario: pasa el muestreo adaptativo y la
    /// contrapresión del ámbito, salvo que una anomalía abierta en
    /// el ámbito aún capture su contexto posterior —esos hechos
    /// entran siempre y se copian a cada contexto abierto—.
    pub fn offer(
        &mut self,
        scope: &ScopeId,
        source: Source,
        actor: Actor,
        kind: &str,
        detail: &str,
        anomaly: bool,
        anchor_revision: u64,
    ) -> Result<OfferOutcome, RecorderError> {
        if self.revoked {
            self.revoked_offers += 1;
            return Err(RecorderError::CaptureRevoked);
        }
        if !validate_text(kind, MAX_KIND_LEN, false) {
            self.invalid_offers += 1;
            return Err(RecorderError::Evidence(EvidenceError::InvalidKind));
        }
        if !validate_text(detail, MAX_DETAIL_LEN, true) {
            self.invalid_offers += 1;
            return Err(RecorderError::Evidence(EvidenceError::InvalidDetail));
        }
        let cost = fact_cost(kind, detail);
        if cost > self.config.window.max_bytes {
            self.invalid_offers += 1;
            return Err(RecorderError::Evidence(EvidenceError::OversizedFact {
                cost,
                max_bytes: self.config.window.max_bytes,
            }));
        }
        if !self.scopes.contains_key(scope) {
            if self.scopes.len() >= self.config.max_scopes {
                self.rejected_scopes += 1;
                return Err(RecorderError::TooManyScopes {
                    max: self.config.max_scopes,
                });
            }
            let window = EvidenceWindow::new(
                self.config.window,
                self.instance.clone(),
                self.clock.clone(),
            );
            self.scopes.insert(
                scope.clone(),
                ScopeState {
                    window,
                    offered: 0,
                    recorded: 0,
                    sampled_out: 0,
                    backpressured: 0,
                    routine_seen: 0,
                    open_anomalies: Vec::new(),
                },
            );
            self.scope_order.push(scope.clone());
        }
        let now = self.clock.now_ms();
        self.expire_open_posts(scope, now);
        // Copia de ids abiertos: la lista se mantiene tras grabar.
        let open_ids = self
            .scopes
            .get(scope)
            .map(|s| s.open_anomalies.clone())
            .unwrap_or_default();
        let post_active = open_ids.iter().any(|id| {
            self.anomalies
                .get(id)
                .map(|c| c.post.len() < self.config.post_context)
                .unwrap_or(false)
        });
        let state = self.scopes.get_mut(scope).expect("ámbito declarado");
        state.offered += 1;
        state.window.evict_expired(now);
        if anomaly {
            let pre: Vec<Fact> = state
                .window
                .facts
                .iter()
                .rev()
                .take(self.config.pre_context)
                .rev()
                .cloned()
                .collect();
            let fact = state.window.record(source, actor, kind, detail)?;
            state.recorded += 1;
            let status = state.window.status();
            let id = self.next_anomaly_id;
            self.next_anomaly_id += 1;
            let post_closed = self.config.post_context == 0;
            self.anomalies.insert(
                id,
                AnomalyContext {
                    id,
                    scope: scope.clone(),
                    anchor_revision,
                    anomaly_at_ms: fact.at_ms,
                    pre,
                    anomaly: fact.clone(),
                    post: Vec::new(),
                    post_complete: post_closed,
                    post_closed,
                    dropped_facts_at_anomaly: status.dropped_facts,
                    dropped_bytes_at_anomaly: status.dropped_bytes,
                },
            );
            let mut evicted_other: Option<(ScopeId, u64)> = None;
            if self.anomalies.len() > MAX_ANOMALIES {
                let oldest = *self.anomalies.keys().min().expect("hay anomalías");
                if let Some(old) = self.anomalies.remove(&oldest) {
                    self.dropped_anomalies += 1;
                    if old.scope == *scope {
                        state.open_anomalies.retain(|&open| open != oldest);
                    } else {
                        evicted_other = Some((old.scope.clone(), oldest));
                    }
                }
            }
            if !post_closed {
                state.open_anomalies.push(id);
            }
            // El préstamo del ámbito actual ya no se usa tras este
            // punto si `evicted_other` está presente: se limpia el
            // ámbito ajeno antes de devolver (fuera del préstamo).
            if let Some((other_scope, oldest)) = evicted_other {
                // `state` sigue vivo solo hasta aquí en la práctica
                // (NLL): la limpieza toca otro ámbito.
                let fact_to_return = fact.clone();
                if let Some(other) = self.scopes.get_mut(&other_scope) {
                    other.open_anomalies.retain(|&open| open != oldest);
                }
                return Ok(OfferOutcome::Recorded(fact_to_return));
            }
            return Ok(OfferOutcome::Recorded(fact));
        }
        if post_active {
            let fact = state.window.record(source, actor, kind, detail)?;
            state.recorded += 1;
            self.append_post(scope, &open_ids, &fact);
            return Ok(OfferOutcome::Recorded(fact));
        }
        let permille = occupancy_permille(&state.window);
        if permille >= self.config.backpressure_permille as usize {
            state.backpressured += 1;
            return Ok(OfferOutcome::Backpressured);
        }
        let rate = effective_rate_for(self.config.sample_every, permille);
        state.routine_seen += 1;
        if rate > 1 && (state.routine_seen - 1) % u64::from(rate) != 0 {
            state.sampled_out += 1;
            return Ok(OfferOutcome::SampledOut);
        }
        let fact = state.window.record(source, actor, kind, detail)?;
        state.recorded += 1;
        Ok(OfferOutcome::Recorded(fact))
    }

    /// Copia un hecho posterior a cada contexto abierto del ámbito
    /// que aún no reunió su cuota; al reunirla, el contexto se
    /// declara completo y cerrado y sale de la lista de abiertos.
    fn append_post(&mut self, scope: &ScopeId, open_ids: &[u64], fact: &Fact) {
        let mut finished: Vec<u64> = Vec::new();
        for id in open_ids {
            if let Some(ctx) = self.anomalies.get_mut(id) {
                if ctx.scope == *scope && ctx.post.len() < self.config.post_context {
                    ctx.post.push(fact.clone());
                    if ctx.post.len() >= self.config.post_context {
                        ctx.post_complete = true;
                        ctx.post_closed = true;
                        finished.push(*id);
                    }
                }
            }
        }
        if let Some(state) = self.scopes.get_mut(scope) {
            state.open_anomalies.retain(|id| !finished.contains(id));
        }
    }

    /// Cierra los contextos abiertos del ámbito cuya ventana
    /// posterior venció: quedan incompletos declarados salvo que
    /// ya hubieran reunido su cuota.
    fn expire_open_posts(&mut self, scope: &ScopeId, now: u64) {
        let open_ids = match self.scopes.get(scope) {
            Some(state) => state.open_anomalies.clone(),
            None => return,
        };
        let mut expired: Vec<u64> = Vec::new();
        for id in &open_ids {
            if let Some(ctx) = self.anomalies.get_mut(id) {
                if now.saturating_sub(ctx.anomaly_at_ms) >= self.config.post_window_ms {
                    ctx.post_closed = true;
                    expired.push(*id);
                }
            }
        }
        if !expired.is_empty() {
            if let Some(state) = self.scopes.get_mut(scope) {
                state.open_anomalies.retain(|id| !expired.contains(id));
            }
        }
    }

    pub fn get_anomaly(&self, id: u64) -> Option<&AnomalyContext> {
        self.anomalies.get(&id)
    }

    /// Contextos en orden de creación.
    pub fn anomalies(&self) -> Vec<&AnomalyContext> {
        let mut all: Vec<&AnomalyContext> = self.anomalies.values().collect();
        all.sort_by_key(|c| c.id);
        all
    }

    /// Descarta un contexto congelado. `false` si no existe:
    /// descartar dos veces no es un éxito silencioso.
    pub fn discard_anomaly(&mut self, id: u64) -> bool {
        match self.anomalies.remove(&id) {
            Some(ctx) => {
                if let Some(state) = self.scopes.get_mut(&ctx.scope) {
                    state.open_anomalies.retain(|&open| open != id);
                }
                true
            }
            None => false,
        }
    }

    /// Estado de un ámbito declarado (`None` si nunca llegó una
    /// oferta válida: no se fabrica un ámbito vacío al consultar).
    pub fn scope_status(&self, scope: &ScopeId) -> Option<ScopeStatus> {
        self.scopes.get(scope).map(|state| ScopeStatus {
            scope: scope.clone(),
            window: state.window.status(),
            offered: state.offered,
            recorded: state.recorded,
            sampled_out: state.sampled_out,
            backpressured: state.backpressured,
            open_anomalies: state.open_anomalies.len(),
        })
    }

    pub fn status(&self) -> RecorderStatus {
        RecorderStatus {
            revoked: self.revoked,
            revoked_offers: self.revoked_offers,
            rejected_scopes: self.rejected_scopes,
            invalid_offers: self.invalid_offers,
            dropped_anomalies: self.dropped_anomalies,
            anomaly_count: self.anomalies.len(),
            scopes: self
                .scope_order
                .iter()
                .filter_map(|scope| self.scope_status(scope))
                .collect(),
        }
    }

    /// Único camino de exportación de un contexto: exige el
    /// fragmento `marcas` expresamente aprobado en el catálogo de
    /// hallazgos (BEG-119, `crate::findings::Fragment::Marcas`) y
    /// entrega solo el resumen sin hechos. Sin aprobación falla
    /// cerrado antes de comprobar la existencia —quien no tiene
    /// aprobación no aprende ni si el contexto existe—; no hay
    /// ningún canal nuevo de salida.
    pub fn export_anomaly_summary(
        &self,
        id: u64,
        authorized: &[crate::findings::Fragment],
    ) -> Result<AnomalySummary, RecorderError> {
        if !authorized.contains(&crate::findings::Fragment::Marcas) {
            return Err(RecorderError::ExportNotApproved);
        }
        let ctx = self
            .anomalies
            .get(&id)
            .ok_or(RecorderError::AnomalyNotFound { id })?;
        Ok(AnomalySummary {
            id: ctx.id,
            scope: ctx.scope.clone(),
            anchor_revision: ctx.anchor_revision,
            anomaly_at_ms: ctx.anomaly_at_ms,
            anomaly_kind: ctx.anomaly.kind.clone(),
            pre_count: ctx.pre.len(),
            post_count: ctx.post.len(),
            post_complete: ctx.post_complete,
            post_closed: ctx.post_closed,
            dropped_facts_at_anomaly: ctx.dropped_facts_at_anomaly,
        })
    }
}

fn effective_rate_for(sample_every: u32, permille: usize) -> u32 {
    let multiplier = if permille >= SAMPLE_TIER3_PERMILLE {
        16
    } else if permille >= SAMPLE_TIER2_PERMILLE {
        4
    } else {
        1
    };
    sample_every
        .saturating_mul(multiplier)
        .min(MAX_SAMPLE_EVERY)
}

fn occupancy_permille<C: Clock>(window: &EvidenceWindow<C>) -> usize {
    if window.config.max_bytes == 0 {
        return 1000;
    }
    window.bytes * 1000 / window.config.max_bytes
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

    // -- Flight recorder (BEG-123) ------------------------------------

    fn scope(tag: &str) -> ScopeId {
        ScopeId::new(tag).unwrap()
    }

    fn offer(
        r: &mut FlightRecorder<ManualClock>,
        sc: &ScopeId,
        kind: &str,
        detail: &str,
        anomaly: bool,
    ) -> Result<OfferOutcome, RecorderError> {
        r.offer(
            sc,
            Source::Session,
            Actor::Operator,
            kind,
            detail,
            anomaly,
            0,
        )
    }

    fn accounting(r: &FlightRecorder<ManualClock>, sc: &ScopeId) -> ScopeStatus {
        let st = r.scope_status(sc).expect("ámbito declarado");
        assert_eq!(
            st.offered,
            st.recorded + st.sampled_out + st.backpressured,
            "contabilidad cerrada en {sc}: {st:?}"
        );
        st
    }

    #[test]
    fn carga_sostenida_mantiene_bytes_y_edad_por_ambito() {
        // AC1: 100 ofertas rutinarias con el reloj avanzando
        // mantienen la cota de bytes y la edad de lo retenido, y
        // la carga de un ámbito no desaloja la historia de otro.
        let clock = ManualClock::new(0);
        let mut cfg = RecorderConfig::new(WindowConfig::new(5_000, 310));
        cfg.sample_every = 1;
        cfg.backpressure_permille = 1000;
        let mut r = FlightRecorder::new(cfg, instance("inst-a"), clock.clone());
        let a = scope("ambito-a");
        let b = scope("ambito-b");
        offer(&mut r, &b, "k", "d", false).unwrap();
        for _ in 0..100 {
            clock.advance(60);
            offer(&mut r, &a, "k", "d", false).unwrap();
            let st = r.scope_status(&a).expect("ámbito a");
            assert!(st.window.bytes <= 310, "bytes={} {:?}", st.window.bytes, st);
        }
        let now = clock.now_ms();
        let retained_a = &r.scopes.get(&a).expect("ámbito a").window.facts;
        assert!(!retained_a.is_empty());
        for fact in retained_a.iter() {
            assert!(
                now.saturating_sub(fact.at_ms) < 5_000,
                "edad={} hecho={fact:?}",
                now.saturating_sub(fact.at_ms)
            );
        }
        let st_a = accounting(&r, &a);
        assert_eq!(st_a.offered, 100);
        assert!(
            st_a.window.dropped_facts > 0,
            "rotación declarada: {st_a:?}"
        );
        assert!(
            st_a.sampled_out > 0,
            "muestreo adaptativo bajo presión: {st_a:?}"
        );
        // El ámbito B conserva su hecho hasta que su propia
        // ventana lo expira por edad, declarado en su contador.
        let st_b_before = r.scope_status(&b).expect("ámbito b");
        assert_eq!(st_b_before.window.fact_count, 1);
        assert_eq!(st_b_before.window.dropped_facts, 0);
        offer(&mut r, &b, "k", "d", false).unwrap();
        let st_b = accounting(&r, &b);
        assert_eq!(st_b.window.fact_count, 1);
        assert_eq!(st_b.window.dropped_facts, 1, "expirado por edad: {st_b:?}");
    }

    #[test]
    fn muestreo_adaptativo_conserva_anomalias_y_cuenta_la_perdida() {
        // AC1+AC2: muestreo base exacto a ocupación baja, pérdida
        // contada al adaptarse a la ocupación, y la anomalía
        // nunca sale muestreada.
        let clock = ManualClock::new(0);
        let mut cfg = RecorderConfig::new(WindowConfig::new(30_000, 1_000_000));
        cfg.sample_every = 4;
        let mut r = FlightRecorder::new(cfg, instance("inst-a"), clock.clone());
        let sc = scope("s");
        for _ in 0..40 {
            offer(&mut r, &sc, "k", "d", false).unwrap();
        }
        let st = accounting(&r, &sc);
        assert_eq!(st.recorded, 10, "1 de cada 4: {st:?}");
        assert_eq!(st.sampled_out, 30);
        let outcome = offer(&mut r, &sc, "boom", "d", true).unwrap();
        assert!(matches!(outcome, OfferOutcome::Recorded(_)), "{outcome:?}");
        let st = accounting(&r, &sc);
        assert_eq!(st.recorded, 11);
        assert_eq!(st.sampled_out, 30, "la anomalía no se muestrea");

        // Con muestreo base 1, la adaptación a la ocupación es la
        // única fuente de descartes: sin ella sampled_out sería 0.
        let clock2 = ManualClock::new(0);
        let mut cfg2 = RecorderConfig::new(WindowConfig::new(30_000, 1000));
        cfg2.sample_every = 1;
        cfg2.backpressure_permille = 1000;
        let mut r2 = FlightRecorder::new(cfg2, instance("inst-a"), clock2);
        let sc2 = scope("s2");
        for _ in 0..80 {
            offer(&mut r2, &sc2, "k", "d", false).unwrap();
        }
        let st2 = accounting(&r2, &sc2);
        assert!(st2.sampled_out > 0, "adaptativo contó la pérdida: {st2:?}");
        assert!(st2.window.bytes <= 1000, "bytes={}", st2.window.bytes);
    }

    #[test]
    fn contexto_previo_y_posterior_a_la_anomalia() {
        // El contexto previo es lo retenido antes de la anomalía
        // (lo muestreado fuera no aparece ni se inventa) y el
        // posterior entra siempre, aunque el muestreo lo habría
        // descartado; al completar la cuota se cierra completo.
        let clock = ManualClock::new(0);
        let mut cfg = RecorderConfig::new(WindowConfig::new(30_000, 1_000_000));
        cfg.pre_context = 3;
        cfg.post_context = 2;
        cfg.post_window_ms = 5_000;
        cfg.sample_every = 2;
        let mut r = FlightRecorder::new(cfg, instance("inst-a"), clock);
        let sc = scope("s");
        for kind in ["a", "b", "c", "d"] {
            offer(&mut r, &sc, kind, "detail=x", false).unwrap();
        }
        let outcome = r
            .offer(
                &sc,
                Source::Session,
                Actor::Operator,
                "boom",
                "detail=x",
                true,
                7,
            )
            .unwrap();
        assert!(matches!(outcome, OfferOutcome::Recorded(_)));
        let ctx = r.get_anomaly(1).expect("contexto abierto");
        assert_eq!(
            kinds(&ctx.pre),
            vec!["a", "c"],
            "solo lo retenido: {:?}",
            ctx.pre
        );
        assert_eq!(ctx.anchor_revision, 7);
        assert!(ctx.post.is_empty());
        assert!(!ctx.post_closed);
        for kind in ["e", "f", "g"] {
            let outcome = offer(&mut r, &sc, kind, "detail=x", false).unwrap();
            assert!(
                matches!(outcome, OfferOutcome::Recorded(_)),
                "{kind}: {outcome:?}"
            );
        }
        let ctx = r.get_anomaly(1).expect("contexto conservado");
        assert_eq!(
            kinds(&ctx.post),
            vec!["e", "f"],
            "g ya no entra en el contexto"
        );
        assert!(ctx.post_complete);
        assert!(ctx.post_closed);
        let st = accounting(&r, &sc);
        assert_eq!(
            st.sampled_out, 2,
            "solo b y d, previos a la anomalía: {st:?}"
        );
        assert!(r.discard_anomaly(1));
        assert!(!r.discard_anomaly(1), "descartar dos veces no finge éxito");
        assert!(r.get_anomaly(1).is_none());
    }

    #[test]
    fn perdida_declarada_contrapresion_expiracion_y_expulsion() {
        // AC2: contrapresión sin desalojar ni silenciar, contexto
        // posterior vencido declarado incompleto, y expulsión de
        // contextos antiguos contada al llenar el tope.
        let clock = ManualClock::new(0);
        let mut cfg = RecorderConfig::new(WindowConfig::new(30_000, 200));
        cfg.pre_context = 0;
        cfg.post_context = 0;
        cfg.sample_every = 1;
        cfg.backpressure_permille = 750;
        let mut r = FlightRecorder::new(cfg, instance("inst-a"), clock);
        let sc = scope("s");
        // 2 hechos (100/200 bytes = 500‰): desde ahí el muestreo
        // adaptativo ×4 descarta hasta el quinto, que entra y
        // deja la ventana en 150/200 = 750‰.
        offer(&mut r, &sc, "k", "d", false).unwrap();
        offer(&mut r, &sc, "k", "d", false).unwrap();
        assert_eq!(
            offer(&mut r, &sc, "k", "d", false).unwrap(),
            OfferOutcome::SampledOut
        );
        assert_eq!(
            offer(&mut r, &sc, "k", "d", false).unwrap(),
            OfferOutcome::SampledOut
        );
        offer(&mut r, &sc, "k", "d", false).unwrap();
        // 750‰: contrapresión antes de desalojar.
        assert_eq!(
            offer(&mut r, &sc, "k", "d", false).unwrap(),
            OfferOutcome::Backpressured
        );
        assert_eq!(
            offer(&mut r, &sc, "k", "d", false).unwrap(),
            OfferOutcome::Backpressured
        );
        let st = accounting(&r, &sc);
        assert_eq!(st.backpressured, 2);
        assert_eq!(st.sampled_out, 2);
        assert_eq!(st.window.fact_count, 3);
        assert_eq!(st.window.dropped_facts, 0, "nada desalojado en silencio");
        // La anomalía sí entra pese a la contrapresión; «boom»
        // cuesta 53 bytes, así que cada una desaloja el hecho más
        // antiguo por rotación normal, contado en ventana y contexto.
        offer(&mut r, &sc, "boom", "d", true).unwrap();
        offer(&mut r, &sc, "boom", "d", true).unwrap();
        let st = accounting(&r, &sc);
        assert_eq!(st.offered, 9);
        assert_eq!(st.recorded, 5);
        assert_eq!(st.window.dropped_facts, 2);
        let ctx2 = r.get_anomaly(2).expect("segundo contexto");
        assert_eq!(ctx2.dropped_facts_at_anomaly, 2);

        // Ventana posterior vencida con cuota sin reunir.
        let clock2 = ManualClock::new(0);
        let mut cfg2 = RecorderConfig::new(WindowConfig::new(30_000, 1_000_000));
        cfg2.pre_context = 1;
        cfg2.post_context = 4;
        cfg2.post_window_ms = 1000;
        let mut r2 = FlightRecorder::new(cfg2, instance("inst-a"), clock2.clone());
        let sc2 = scope("s2");
        offer(&mut r2, &sc2, "a", "detail=x", false).unwrap();
        offer(&mut r2, &sc2, "boom", "detail=x", true).unwrap();
        offer(&mut r2, &sc2, "e", "detail=x", false).unwrap();
        clock2.advance(1000);
        offer(&mut r2, &sc2, "f", "detail=x", false).unwrap();
        let ctx = r2.get_anomaly(1).expect("contexto vencido");
        assert_eq!(
            kinds(&ctx.post),
            vec!["e"],
            "f llegó tras vencer: {:?}",
            ctx.post
        );
        assert!(!ctx.post_complete);
        assert!(ctx.post_closed);

        // Expulsión de contextos al superar MAX_ANOMALIES.
        let clock3 = ManualClock::new(0);
        let mut cfg3 = RecorderConfig::new(WindowConfig::new(30_000, 1_000_000));
        cfg3.pre_context = 0;
        cfg3.post_context = 0;
        let mut r3 = FlightRecorder::new(cfg3, instance("inst-a"), clock3);
        let sc3 = scope("s3");
        for _ in 0..40 {
            offer(&mut r3, &sc3, "boom", "d", true).unwrap();
        }
        accounting(&r3, &sc3);
        assert_eq!(r3.anomalies().len(), MAX_ANOMALIES);
        assert_eq!(r3.status().dropped_anomalies, 8);
        assert!(r3.get_anomaly(1).is_none(), "el más antiguo salió");
        assert!(r3.get_anomaly(40).is_some(), "el último sigue");
    }

    #[test]
    fn revocacion_detiene_la_captura() {
        // AC3 (BEG-119): tras revocar, ni lo rutinario ni una
        // anomalía entran; lo ya congelado se conserva con la
        // captura posterior cerrada, y cada intento queda contado.
        let clock = ManualClock::new(0);
        let mut cfg = RecorderConfig::new(WindowConfig::new(30_000, 1_000_000));
        cfg.pre_context = 2;
        cfg.post_context = 2;
        let mut r = FlightRecorder::new(cfg, instance("inst-a"), clock);
        let sc = scope("s");
        offer(&mut r, &sc, "a", "detail=x", false).unwrap();
        offer(&mut r, &sc, "boom", "detail=x", true).unwrap();
        assert!(r.revoke(), "primera revocación");
        assert!(!r.revoke(), "revocar dos veces no finge una segunda");
        assert!(r.is_revoked());
        assert_eq!(
            offer(&mut r, &sc, "b", "detail=x", false),
            Err(RecorderError::CaptureRevoked)
        );
        assert_eq!(
            offer(&mut r, &sc, "boom2", "detail=x", true),
            Err(RecorderError::CaptureRevoked)
        );
        let st = accounting(&r, &sc);
        assert_eq!(
            st.offered, 2,
            "los intentos revocados no cuentan como oferta"
        );
        assert_eq!(st.window.fact_count, 2, "nada nuevo entró");
        let ctx = r.get_anomaly(1).expect("el contexto previo se conserva");
        assert!(ctx.post_closed);
        assert!(!ctx.post_complete);
        assert!(ctx.post.is_empty());
        let json = r.status().to_json();
        assert!(json.contains("\"revoked\":true"), "{json}");
        assert!(json.contains("\"revoked_offers\":2"), "{json}");
    }

    #[test]
    fn ambitos_acotados_y_ofertas_invalidas_declaradas() {
        let clock = ManualClock::new(0);
        let mut cfg = RecorderConfig::new(WindowConfig::new(30_000, 1_000_000));
        cfg.max_scopes = 2;
        let mut r = FlightRecorder::new(cfg, instance("inst-a"), clock);
        assert_eq!(
            ScopeId::new("con\"comillas"),
            Err(RecorderError::InvalidScope)
        );
        assert_eq!(
            ScopeId::from_subject_parts("a\"b", "w", 1, 1),
            Err(RecorderError::InvalidScope)
        );
        let s1 = scope("s1");
        let s2 = scope("s2");
        let s3 = scope("s3");
        // Texto inválido: rechazado sin declarar el ámbito.
        assert_eq!(
            offer(&mut r, &s1, "con\"comillas", "d", false),
            Err(RecorderError::Evidence(EvidenceError::InvalidKind))
        );
        assert!(r.scope_status(&s1).is_none());
        assert_eq!(r.status().invalid_offers, 1);
        offer(&mut r, &s1, "k", "d", false).unwrap();
        offer(&mut r, &s2, "k", "d", false).unwrap();
        assert_eq!(
            offer(&mut r, &s3, "k", "d", false),
            Err(RecorderError::TooManyScopes { max: 2 })
        );
        assert!(r.scope_status(&s3).is_none(), "el tercer ámbito no se creó");
        assert_eq!(r.status().rejected_scopes, 1);
    }

    #[test]
    fn exportacion_requiere_marcas_aprobado_y_ancla_a_revision() {
        // AC4 + anclaje BEG-121: el ámbito sale de la clave de
        // sujeto por identidad observada y la revisión es la del
        // almacén de situación al ocurrir la anomalía. Sin el
        // fragmento `marcas` aprobado no sale ni el resumen, y la
        // aprobación se comprueba antes que la existencia.
        use crate::findings::parse_fragment_list;
        use crate::ontology::{BasisRef, ObservationLevel};
        use crate::process::{ObservedIdentity, ProcessIdentity};
        use crate::situation::{
            ApplyOutcome, EntityEvent, EntityId, EntityKind, Situation, SituationEvent, SourceId,
            SubjectKey,
        };
        let subject = ObservedIdentity::new(
            Some("app-a".to_string()),
            Some("win-1".to_string()),
            ProcessIdentity {
                pid: 4242,
                start_ticks: Some(777),
                scope: Some("/user.slice".to_string()),
                uid: Some(1000),
                cwd: Some(std::path::PathBuf::from("/work/app")),
                exe: Some(std::path::PathBuf::from("/usr/bin/app")),
            },
        );
        let mut sit = Situation::new();
        assert!(matches!(
            sit.declare_source(SourceId::new("feed").unwrap()),
            ApplyOutcome::Applied { .. }
        ));
        let applied = sit.apply(SituationEvent::Entity(EntityEvent {
            source: SourceId::new("feed").unwrap(),
            seq: 1,
            subject: subject.clone(),
            kind: EntityKind::new("window").unwrap(),
            id: EntityId::new("main").unwrap(),
            revision: 1,
            level: ObservationLevel::Observed,
            basis: BasisRef::source("situation.feed"),
        }));
        assert!(
            matches!(applied, ApplyOutcome::Applied { .. }),
            "{applied:?}"
        );
        let anchor = sit.revision();
        assert!(anchor >= 1);
        let key = SubjectKey::from_identity(&subject).unwrap();
        let sc =
            ScopeId::from_subject_parts(&key.app_name, &key.window_id, key.pid, key.generation)
                .unwrap();
        assert_eq!(sc.as_str(), "app-a/win-1/4242/777");

        let clock = ManualClock::new(0);
        let mut cfg = RecorderConfig::new(WindowConfig::new(30_000, 1_000_000));
        cfg.pre_context = 2;
        cfg.post_context = 1;
        let mut r = FlightRecorder::new(cfg, instance("inst-a"), clock);
        let secreto = "secreto-no-exportar";
        r.offer(
            &sc,
            Source::Session,
            Actor::Operator,
            "previo",
            secreto,
            false,
            0,
        )
        .unwrap();
        r.offer(
            &sc,
            Source::Session,
            Actor::Operator,
            "anomalia-x",
            secreto,
            true,
            anchor,
        )
        .unwrap();
        r.offer(
            &sc,
            Source::Session,
            Actor::Operator,
            "post",
            secreto,
            false,
            0,
        )
        .unwrap();

        assert_eq!(
            r.export_anomaly_summary(1, &[]),
            Err(RecorderError::ExportNotApproved)
        );
        assert_eq!(
            r.export_anomaly_summary(1, &parse_fragment_list("hechos").unwrap()),
            Err(RecorderError::ExportNotApproved),
            "otro fragmento aprobado no autoriza marcas"
        );
        assert_eq!(
            r.export_anomaly_summary(9999, &[]),
            Err(RecorderError::ExportNotApproved),
            "sin aprobación ni se aprende si existe"
        );
        let summary = r
            .export_anomaly_summary(1, &parse_fragment_list("marcas").unwrap())
            .unwrap();
        assert_eq!(summary.anchor_revision, anchor);
        assert_eq!(summary.scope, sc);
        assert_eq!(summary.anomaly_kind, "anomalia-x");
        assert_eq!(summary.pre_count, 1);
        assert_eq!(summary.post_count, 1);
        assert!(summary.post_complete);
        let json = summary.to_json();
        assert!(
            json.contains(&format!("\"anchor_revision\":{anchor}")),
            "{json}"
        );
        assert!(
            !json.contains(secreto),
            "el resumen no vuelca hechos: {json}"
        );
        assert_eq!(
            r.export_anomaly_summary(9999, &parse_fragment_list("marcas").unwrap()),
            Err(RecorderError::AnomalyNotFound { id: 9999 })
        );
    }
}
