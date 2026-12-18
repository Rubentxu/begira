//! Guía local de un paso cada vez (BEG-004): «aprender qué comprobar
//! antes de ejecutar la siguiente orden, incluso si el proveedor de
//! IA deja de responder».
//!
//! La guía es una máquina de pasos **local**: el estado vive en el
//! supervisor (`serve`), como el resto de la sesión, no en el cliente
//! ni en ningún agente. Si el agente/proveedor desaparece (o cambia
//! la persona que mira), otro cliente puede seguir consultando la
//! guía por el mismo socket y encontrará el mismo paso, el mismo
//! historial y el mismo veredicto: nada de lo que la guía sabe
//! depende de una conexión viva.
//!
//! **Una propuesta por paso (AC#1).** En cada paso la guía muestra
//! exactamente una propuesta (el texto que la persona *puede*
//! teclear ella misma), su efecto esperado y la condición observable
//! que hay que acreditar para avanzar. Begira **nunca escribe en la
//! terminal ni ejecuta la propuesta** (fuera de alcance explícito):
//! no existe ningún camino de escritura hacia la PTY; la guía solo
//! *observa* lo que ya pasó, por las dos vías ya entregadas —la
//! pantalla (BEG-002, [`crate::screen`]) y los avisos de fin de
//! comando con origen/certeza (BEG-003, [`crate::notice`])— y decide
//! el avance a partir de esa observación.
//!
//! **El avance exige la condición, no la apariencia.** La condición
//! se comprueba sobre líneas completas de la pantalla, nunca sobre
//! subcadenas: que un error mencione `Cargo.toml` («ls: cannot access
//! 'Cargo.toml': …») **no** acredita el manifiesto, porque ninguna
//! línea es exactamente `Cargo.toml`. Una salida engañosa que
//! «parece» funcionar pero no cumple la condición observable no hace
//! avanzar; se declara como veredicto `not_satisfied` con su motivo.
//!
//! **Acción equivalente (AC#3).** La condición es un hecho sobre la
//! pantalla, no una orden literal: cualquier acción de la persona
//! que deje ese hecho acreditado (p. ej. `ls` a secas, que lista
//! `Cargo.toml` en su propia línea, en vez de la propuesta
//! `ls Cargo.toml`) hace avanzar igual, siempre que esa evidencia
//! se produzca *después* de empezar el paso (abajo). La máquina ni
//! siquiera puede distinguir qué tecleó la persona —la entrada
//! nunca entra en Begira—, así que el registro guarda
//! `via:"condition_met"`: la condición se acreditó, vengan de
//! donde vengan las líneas nuevas.
//!
//! **Pista, pausa y abandono sin repetir órdenes (AC#3).** Pedir una
//! pista no avanza ni reinicia el paso (solo suma al contador de
//! pistas del paso actual); pausar congela la evaluación (la
//! condición puede cumplirse *durante* la pausa sin avanzar) y
//! reanudar reevalúa el mismo paso; abandonar es terminal. Ninguna
//! de las tres reemite la propuesta como orden nueva: el historial
//! registra cada paso una sola vez, cuando se acredita.
//!
//! **Recorrido de referencia (AC#2): «localizar el proyecto»**
//! ([`Guide::new`] con `journey=locate-project` y la carpeta esperada):
//!
//! 1. `confirm-folder` — propuesta `pwd`; avanzar exige una línea
//!    que sea exactamente la carpeta del proyecto. Una sola ruta
//!    distinta en pantalla es `path_mismatch` (carpeta incorrecta),
//!    no un «aún no».
//! 2. `confirm-manifest` — propuesta `ls Cargo.toml`; avanzar exige
//!    una línea exactamente `Cargo.toml`. El error de acceso que lo
//!    menciona es `missing_manifest` (manifiesto ausente).
//! 3. `confirm-toolchain` — propuesta `cargo --version`; avanzar
//!    exige una línea que empiece por `cargo `.
//!
//! En los tres pasos, «el comando aún no terminó» se distingue de
//! «terminó sin acreditar la condición»: con un ciclo abierto según
//! los avisos de BEG-003 (`command_started` sin su `command_finished`)
//! el veredicto es `pending`/`command_running`; sin evidencia el
//! veredicto es `pending`/`awaiting_command`; si un fin ya se
//! consumió en este paso y la condición no se cumple ni hay marcador
//! de contradicción, es `not_satisfied`/`finished_without_condition`.
//! Un indicio de BEG-003 (certeza `indication`) cuenta como fin a
//! estos efectos, pero el veredicto conserva la observación en
//! `last_notice` (origen, certeza y código o `null`): la guía nunca
//! presenta un indicio como éxito cierto.
//!
//! **Evidencia posterior a la orden (BEG-048).** Al empezar cada
//! paso la guía guarda una marca: cuántas líneas acreditaban la
//! condición (y cuántas declaraban su contradicción) en ese
//! instante, y desde qué cursor de avisos se consume. Solo una
//! aparición *nueva* tras la marca resuelve el paso: una línea
//! `Cargo.toml` que ya estaba en pantalla no resuelve la orden
//! actual, y repetir `GET /guide` sin eventos conserva veredicto,
//! paso y cursor. La marca del paso siguiente se toma sobre la
//! pantalla hasta la aparición que acreditó el anterior
//! (BEG-075): lo que apareció después de esa línea pertenece al
//! paso nuevo aunque se consulte cuando ambos pasos ya figuran
//! en pantalla, así que consultar entre pasos o solo al final
//! acredita lo mismo. Un comando aún abierto, un cierre con error en
//! este paso o una vista aún no aplicada (BEG-047:
//! `pending_apply`/`up_to_date`) impiden avanzar; una acción
//! equivalente posterior que acredita la condición y cierra sin
//! error sí resuelve. Cada evaluación avanza **como máximo un
//! paso**, y el avance queda registrado en el historial en orden.
//!
//! **Generación, último comando válido y restauración (BEG-087).**
//! La marca del paso liga también la generación de la pantalla
//! ([`ScreenStamp`]: generación, cambios de pantalla alternativa,
//! resincronizaciones y pantalla activa). Si entre la marca y la
//! evaluación hubo un cambio de época —entrar en una TUI o volver
//! de ella restaurando la principal—, las líneas restauradas se
//! toman como marca nueva, nunca como evidencia del paso: solo
//! acredita lo producido en la época vigente tras la marca.
//! Además, un marcador de contradicción posterior a la línea que
//! acredita, sin un cierre cierto de éxito posterior que lo
//! resuelva (p. ej. el error de un segundo comando sin marca OSC
//! `133;D`), bloquea el avance aunque la condición tenga una
//! aparición fresca anterior: «`Cargo.toml` y luego un error» no
//! resuelve el paso; solo una resolución acreditada —evidencia
//! nueva tras el error o un cierre `133;D` con código 0 posterior—
//! lo hace. Releer sin eventos conserva veredicto, paso y cursor.
//!
//! **Colaboración sin perder prioridad humana (BEG-131).** Encima
//! de la guía se compone, sin régimen nuevo: (a) una **anotación
//! overlay** ([`Guide::overlay_annotation`]) que pinta la propuesta
//! vigente sin mover el foco observado ni tocar el estado de la
//! guía, declarando la cobertura visual Wayland (BEG-130) o su
//! ausencia; (b) una **intervención humana**
//! ([`human_intervention`]) que pausa la guía y revoca lo pendiente
//! del turno (BEG-022) y de la delegación WebMCP (BEG-024),
//! conservando declarado lo ya enviado/despachado como incierto,
//! jamás como cancelado; y (c) una **selección de canal**
//! ([`select_channel`]) semántica (MCP) o física (ratón/teclado
//! real) según el objetivo UAT: usar MCP cuando se exige canal
//! físico solo cabe como sustitución declarada que no cuenta como
//! física, o se niega — nunca se finge.
//!
//! **Reutilización de turnos revocables.** La colaboración no
//! inventa otro arriendo: lo pendiente muere por las revocaciones
//! ya entregadas de `turn.rs` y `web_delegate.rs`, y el gesto de
//! la persona (pausa `p`, consulta `?`, revocación) siempre gana
//! sobre cualquier acción aún no ejecutada, quedando registrado
//! en el propio resultado de la intervención.

use std::time::Instant;

use crate::notice::{Certainty, EventKind, NoticeEvent, Origin};
use crate::screen::{quoted, Snapshot as ScreenSnapshot};

/// Recorrido de referencia de esta entrega.
pub const JOURNEY_LOCATE_PROJECT: &str = "locate-project";

/// Resumen de la última observación de BEG-003 consumida por la guía.
/// Se expone tal cual (origen/certeza/código) para que un indicio
/// nunca se disfrace de certeza.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoticeSummary {
    pub seq: u64,
    pub kind: EventKind,
    pub command_id: u64,
    pub certainty: Certainty,
    pub origin: Origin,
    pub code: Option<i32>,
}

impl NoticeSummary {
    fn from_event(ev: &NoticeEvent) -> NoticeSummary {
        NoticeSummary {
            seq: ev.seq,
            kind: ev.kind,
            command_id: ev.command_id,
            certainty: ev.certainty,
            origin: ev.origin,
            code: ev.code,
        }
    }

    fn to_json(self) -> String {
        let code = match self.code {
            Some(c) => c.to_string(),
            None => "null".to_string(),
        };
        format!(
            "{{\"seq\":{},\"kind\":{},\"command_id\":{},\"certainty\":{},\"origin\":{},\"code\":{}}}",
            self.seq,
            quoted(self.kind.as_str()),
            self.command_id,
            quoted(self.certainty.as_str()),
            quoted(self.origin.as_str()),
            code,
        )
    }
}

/// Condición observable de avance de un paso. Se evalúa sobre las
/// líneas de pantalla ya recortadas (sin blancos extremos); la
/// igualdad es de línea completa, nunca de subcadena.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Condition {
    /// Alguna línea es exactamente este texto.
    ScreenLineEquals(String),
    /// Alguna línea empieza por este prefijo.
    ScreenLineStartsWith(String),
}

impl Condition {
    /// Descripción legible para la persona usuaria.
    pub fn describe(&self) -> String {
        match self {
            Condition::ScreenLineEquals(text) => {
                format!("una línea de la pantalla que sea exactamente «{text}»")
            }
            Condition::ScreenLineStartsWith(prefix) => {
                format!("una línea de la pantalla que empiece por «{prefix}»")
            }
        }
    }
}

/// Definición de un paso: una propuesta, su efecto esperado, la
/// condición que acredita el avance y la pista para quien se pierda.
#[derive(Clone, Debug)]
pub struct StepDef {
    pub id: &'static str,
    /// Texto que la persona puede teclear ella misma. Begira nunca
    /// lo escribe en la terminal ni lo ejecuta.
    pub proposal: &'static str,
    pub expected_effect: String,
    pub condition: Condition,
    /// Subcadenas que, presentes en pantalla sin acreditar la
    /// condición, declaran el paso contradicho (p. ej. el error de
    /// `ls` cuando el manifiesto no existe).
    pub contradiction_markers: Vec<String>,
    /// Motivo (`verdict_reason`) cuando aparece un marcador.
    pub contradiction_reason: &'static str,
    pub hint: String,
}

/// Avance registrado de un paso, una sola vez por paso (AC#3: ni la
/// pista, ni la pausa, ni el abandono repiten órdenes ya dadas).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepRecord {
    pub step_id: &'static str,
    pub proposal: &'static str,
    /// Siempre `advanced_condition_met`: el paso se cerró porque la
    /// condición observable se acreditó en pantalla.
    pub result: &'static str,
    /// Siempre `condition_met`: la máquina no ve lo tecleado (la
    /// entrada nunca entra en Begira), solo el resultado; una acción
    /// equivalente que acredita la condición vale igual que ejecutar
    /// la propuesta literal.
    pub via: &'static str,
}

impl StepRecord {
    fn to_json(&self) -> String {
        format!(
            "{{\"step_id\":{},\"proposal\":{},\"result\":{},\"via\":{}}}",
            quoted(self.step_id),
            quoted(self.proposal),
            quoted(self.result),
            quoted(self.via),
        )
    }
}

/// Estado de la guía en el supervisor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuideStatus {
    /// Evaluando el paso actual contra pantalla y avisos.
    Active,
    /// Congelada por la persona: no evalúa ni avanza.
    Paused,
    /// Abandonada por la persona: terminal, sin propuesta.
    Abandoned,
    /// Todos los pasos acreditados: terminal, sin propuesta.
    Completed,
}

impl GuideStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            GuideStatus::Active => "active",
            GuideStatus::Paused => "paused",
            GuideStatus::Abandoned => "abandoned",
            GuideStatus::Completed => "completed",
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, GuideStatus::Abandoned | GuideStatus::Completed)
    }
}

/// Vista de la guía en un instante: lo que un cliente muestra. Con
/// `status` terminal, los campos del paso son `null` (sin propuesta).
#[derive(Clone, Debug)]
pub struct GuideView {
    pub journey: String,
    pub expected_dir: String,
    pub status: &'static str,
    pub verdict: &'static str,
    pub verdict_reason: &'static str,
    pub step_index: Option<usize>,
    pub step_count: usize,
    pub step_id: Option<&'static str>,
    pub proposal: Option<&'static str>,
    pub expected_effect: Option<String>,
    pub condition: Option<String>,
    /// Solo en la respuesta a pedir pista.
    pub hint: Option<String>,
    pub hints_on_current: u64,
    /// Paso cerrado por esta misma evaluación, si lo hubo.
    pub advanced_from: Option<&'static str>,
    pub history: Vec<StepRecord>,
    pub last_notice: Option<NoticeSummary>,
}

impl GuideView {
    pub fn to_json(&self) -> String {
        fn opt_str(v: &Option<String>) -> String {
            match v {
                Some(s) => quoted(s),
                None => "null".to_string(),
            }
        }
        fn opt_static(v: &Option<&'static str>) -> String {
            match v {
                Some(s) => quoted(s),
                None => "null".to_string(),
            }
        }
        let history = self
            .history
            .iter()
            .map(|r| r.to_json())
            .collect::<Vec<_>>()
            .join(",");
        let last_notice = match &self.last_notice {
            Some(n) => n.to_json(),
            None => "null".to_string(),
        };
        let step_index = match self.step_index {
            Some(i) => i.to_string(),
            None => "null".to_string(),
        };
        format!(
            "{{\"journey\":{},\"expected_dir\":{},\"status\":{},\"verdict\":{},\
             \"verdict_reason\":{},\"step_index\":{},\"step_count\":{},\"step_id\":{},\
             \"proposal\":{},\"expected_effect\":{},\"condition\":{},\"hint\":{},\
             \"hints_on_current\":{},\"advanced_from\":{},\"history\":[{}],\"last_notice\":{}}}",
            quoted(&self.journey),
            quoted(&self.expected_dir),
            quoted(self.status),
            quoted(self.verdict),
            quoted(self.verdict_reason),
            step_index,
            self.step_count,
            opt_static(&self.step_id),
            opt_static(&self.proposal),
            opt_str(&self.expected_effect),
            opt_str(&self.condition),
            opt_str(&self.hint),
            self.hints_on_current,
            opt_static(&self.advanced_from),
            history,
            last_notice,
        )
    }
}

/// Por qué no se pudo crear la guía (error declarado, nunca mudo).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuideStartError {
    UnknownJourney,
    ExpectedDirRequired,
    InvalidExpectedDir,
}

impl GuideStartError {
    pub fn as_str(self) -> &'static str {
        match self {
            GuideStartError::UnknownJourney => "unknown_journey",
            GuideStartError::ExpectedDirRequired => "expected_dir_required",
            GuideStartError::InvalidExpectedDir => "invalid_expected_dir",
        }
    }
}

/// Frescura de la vista que se evalúa, con el vocabulario de
/// BEG-047 (`/screen`): si la última entrega aún no se aplicó
/// (`pending_apply > 0`) o hay bytes perdidos sin reflejar, la
/// vista no está actualizada (`up_to_date:false`) y la guía no
/// avanza sobre ella. La guía siempre lee la pantalla completa
/// (instantánea), nunca un diferencial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenFreshness {
    pub up_to_date: bool,
    pub pending_apply: u64,
}

impl ScreenFreshness {
    /// Vista fiable: quien llama sin cola de presión (pruebas
    /// directas, recorrido UAT) declara la pantalla al día.
    pub const TRUSTED: ScreenFreshness = ScreenFreshness {
        up_to_date: true,
        pending_apply: 0,
    };
}

/// Generación de la pantalla en un instante (BEG-087): la
/// generación visible, los cambios de pantalla alternativa y las
/// resincronizaciones acumulados, y si la alternativa está
/// activa. La época de pantalla es `(switches, resyncs, alt)`:
/// si cambia entre la marca del paso y una evaluación, las
/// líneas visibles son de otra época (p. ej. la principal
/// restaurada al salir de una TUI) y no cuentan como evidencia
/// producida tras la orden del paso.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenStamp {
    pub gen: u64,
    pub switches: u64,
    pub resyncs: u64,
    pub alt: bool,
}

impl ScreenStamp {
    /// Sello sin pantalla conocida (sin PTY): época por defecto.
    pub const ZERO: ScreenStamp = ScreenStamp {
        gen: 0,
        switches: 0,
        resyncs: 0,
        alt: false,
    };

    /// Sello tomado de una instantánea de pantalla (BEG-002).
    pub fn from_snapshot(snap: &ScreenSnapshot) -> ScreenStamp {
        ScreenStamp {
            gen: snap.gen,
            switches: snap.switches,
            resyncs: snap.resyncs,
            alt: snap.alt,
        }
    }

    fn same_epoch(&self, other: &ScreenStamp) -> bool {
        self.switches == other.switches && self.resyncs == other.resyncs && self.alt == other.alt
    }
}

/// Marca de inicio de un paso (BEG-048): cuántas líneas acreditaban
/// la condición y cuántas declaraban su contradicción al empezar.
/// Solo un recuento mayor en una evaluación posterior cuenta como
/// evidencia producida tras la orden del paso. Desde BEG-087 la
/// marca liga además el sello de generación de ese instante
/// (`None` en las llamadas históricas sin pantalla sellada).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StepBaseline {
    condition: usize,
    contradiction: usize,
    stamp: Option<ScreenStamp>,
}

/// La máquina de pasos local. Vive en el supervisor (lo guarda
/// `serve`); ningún campo depende de un agente o de una conexión.
#[derive(Debug)]
pub struct Guide {
    journey: String,
    expected_dir: String,
    steps: Vec<StepDef>,
    current: usize,
    status: GuideStatus,
    history: Vec<StepRecord>,
    hints_on_current: u64,
    /// Cursor de avisos (BEG-003) ya consumido por esta guía.
    cursor: u64,
    /// `command_id` del ciclo cierto abierto (empezó y no acabó).
    open_command: Option<u64>,
    /// Un `command_finished` (cierto o indicio) consumido en el paso actual.
    finished_on_current: bool,
    /// El último cierre consumido en el paso actual tuvo código de
    /// error (`Some(!=0)`). Un cierre posterior con código 0 lo
    /// limpia; un indicio sin código no lo toca.
    last_finish_failed: bool,
    /// Un error del paso quedó sin resolución acreditada (BEG-087):
    /// un cierre cierto con código 0 posterior lo resuelve
    /// (`resolved_after_error`); un indicio o un nuevo fallo, no.
    unresolved_error: bool,
    resolved_after_error: bool,
    /// Marca de inicio del paso actual (BEG-048). `None` solo hasta
    /// fijarla [`Guide::prime`] o la primera evaluación activa.
    step_baseline: Option<StepBaseline>,
    /// Recién reanudada una pausa (BEG-075): al acreditarse el paso
    /// que estaba en pausa, la marca del siguiente se toma sobre
    /// la pantalla completa —la evidencia producida durante la
    /// pausa es anterior a su orden y no lo resuelve (BEG-048).
    full_baseline_after_resume: bool,
    last_notice: Option<NoticeSummary>,
}

fn valid_expected_dir(dir: &str) -> bool {
    // `pwd` imprime rutas absolutas: la carpeta esperada debe ser una,
    // sin controles ni sorpresas de longitud. Se recorta la barra final.
    !dir.is_empty()
        && dir.len() <= 512
        && dir.starts_with('/')
        && !dir.chars().any(|c| (c as u32) < 0x20 || c as u32 == 0x7F)
}

fn normalize_dir(dir: &str) -> String {
    let trimmed = dir.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

impl Guide {
    /// Crea la guía de un recorrido. Hoy solo existe
    /// `locate-project` (AC#2); un recorrido desconocido o una
    /// carpeta esperada ausente/inválida es un error declarado.
    pub fn new(journey: &str, expected_dir: Option<String>) -> Result<Guide, GuideStartError> {
        if journey != JOURNEY_LOCATE_PROJECT {
            return Err(GuideStartError::UnknownJourney);
        }
        let raw = expected_dir.ok_or(GuideStartError::ExpectedDirRequired)?;
        if !valid_expected_dir(&raw) {
            return Err(GuideStartError::InvalidExpectedDir);
        }
        let expected = normalize_dir(&raw);
        let steps = vec![
            StepDef {
                id: "confirm-folder",
                proposal: "pwd",
                expected_effect: format!(
                    "La terminal imprime la ruta del directorio actual en su propia línea; debe ser exactamente {expected}, la carpeta del proyecto."
                ),
                condition: Condition::ScreenLineEquals(expected.clone()),
                contradiction_markers: Vec::new(),
                contradiction_reason: "path_mismatch",
                hint: "Compara línea a línea: si la ruta es otra carpeta, esta guía no avanza. Navega hasta la carpeta del proyecto y vuelve a comprobar con la misma propuesta o con cualquier acción que muestre la ruta (p. ej. `realpath .`)."
                    .to_string(),
            },
            StepDef {
                id: "confirm-manifest",
                proposal: "ls Cargo.toml",
                expected_effect:
                    "Si el manifiesto existe, la terminal lista `Cargo.toml` en su propia línea; si falta, muestra un error de acceso que lo menciona."
                        .to_string(),
                condition: Condition::ScreenLineEquals("Cargo.toml".to_string()),
                // El error de `ls` se declara en el idioma del
                // entorno (C y es_ES al menos): la condición exacta
                // no depende del idioma, estos marcadores solo
                // nombran la contradicción.
                contradiction_markers: vec![
                    "cannot access 'Cargo.toml'".to_string(),
                    "no se puede acceder a 'Cargo.toml'".to_string(),
                    "No such file or directory".to_string(),
                    "No existe el fichero o el directorio".to_string(),
                ],
                contradiction_reason: "missing_manifest",
                hint: "Busca una línea que sea solo `Cargo.toml`. Un error que lo menciona no cuenta: el manifiesto no está en esta carpeta. `ls` a secas también vale si deja esa línea en pantalla."
                    .to_string(),
            },
            StepDef {
                id: "confirm-toolchain",
                proposal: "cargo --version",
                expected_effect:
                    "La terminal imprime la versión del toolchain en su propia línea (p. ej. `cargo 1.85.0 …`)."
                        .to_string(),
                condition: Condition::ScreenLineStartsWith("cargo ".to_string()),
                contradiction_markers: vec!["command not found".to_string()],
                contradiction_reason: "tool_not_found",
                hint: "Si la pantalla dice `cargo: command not found`, el toolchain no está en el PATH: hace falta acreditar una línea de versión, no la ausencia del error."
                    .to_string(),
            },
        ];
        Ok(Guide {
            journey: journey.to_string(),
            expected_dir: expected,
            steps,
            current: 0,
            status: GuideStatus::Active,
            history: Vec::new(),
            hints_on_current: 0,
            cursor: 0,
            open_command: None,
            finished_on_current: false,
            last_finish_failed: false,
            unresolved_error: false,
            resolved_after_error: false,
            step_baseline: None,
            full_baseline_after_resume: false,
            last_notice: None,
        })
    }

    /// ¿Puede sustituirse por una guía nueva? Solo en estado terminal:
    /// una guía viva no se reinicia por accidente (409 en `serve`).
    pub fn restartable(&self) -> bool {
        self.status.is_terminal()
    }

    pub fn cursor(&self) -> u64 {
        self.cursor
    }

    /// Estado terminal (completada o abandonada): sin paso actual.
    pub fn is_terminal(&self) -> bool {
        self.status.is_terminal()
    }

    /// Carpeta esperada normalizada de esta guía.
    pub fn expected_dir(&self) -> &str {
        &self.expected_dir
    }

    /// Resumen de los pasos del recorrido: id y descripción legible
    /// de la condición observable de cada uno. Lo consume el
    /// recorrido UAT (BEG-008) para declarar su caso sin duplicar la
    /// definición de pasos de la guía.
    pub fn step_summaries(&self) -> Vec<(&'static str, String)> {
        self.steps
            .iter()
            .map(|s| (s.id, s.condition.describe()))
            .collect()
    }

    fn current_step(&self) -> Option<&StepDef> {
        if self.status.is_terminal() {
            None
        } else {
            self.steps.get(self.current)
        }
    }

    /// Consume avisos nuevos: mantiene el ciclo abierto y el último
    /// aviso visto. Consumir no es avanzar: el avance solo se decide
    /// en [`Guide::evaluate`] con la pantalla delante.
    fn consume(&mut self, events: &[NoticeEvent], next_cursor: u64) {
        for ev in events {
            self.last_notice = Some(NoticeSummary::from_event(ev));
            match ev.kind {
                EventKind::CommandStarted => {
                    self.open_command = Some(ev.command_id);
                }
                EventKind::CommandFinished => {
                    if self.open_command == Some(ev.command_id) {
                        self.open_command = None;
                    }
                    self.finished_on_current = true;
                    match ev.code {
                        Some(c) if c != 0 => {
                            self.last_finish_failed = true;
                            self.resolved_after_error = false;
                        }
                        Some(_) => {
                            // BEG-087: un cierre cierto con éxito
                            // tras un fallo acreditado (o tras un
                            // error bloqueado en pantalla) es la
                            // resolución acreditada del error.
                            if self.last_finish_failed || self.unresolved_error {
                                self.resolved_after_error = true;
                            }
                            self.last_finish_failed = false;
                        }
                        // Sin código (indicio o `133;D` sin código)
                        // no hay resolución acreditada nueva.
                        None => self.resolved_after_error = false,
                    }
                }
                // Indicio sin cierre (BEG-086): el ciclo cierto
                // sigue abierto; no desbloquea ni cuenta como fin
                // (solo queda en last_notice, arriba).
                EventKind::CommandWaiting => {}
            }
        }
        self.cursor = next_cursor;
    }

    /// Fija la marca del paso actual (BEG-048) antes de la primera
    /// evaluación: debe llamarse justo después de crear la guía,
    /// con la pantalla y la cabeza de avisos de ese instante
    /// (`serve` lo hace en `POST /guide/start`). Desde ahí solo
    /// cuenta evidencia nueva: lo que ya estaba en pantalla y los
    /// avisos anteriores a la guía quedan fuera por construcción.
    pub fn prime(&mut self, lines: &[String], cursor: u64) {
        self.prime_inner(lines, cursor, None);
    }

    /// Como [`Guide::prime`], ligando la marca a la generación de
    /// la pantalla de ese instante (BEG-087; lo usa `serve`).
    pub fn prime_at(&mut self, lines: &[String], cursor: u64, stamp: ScreenStamp) {
        self.prime_inner(lines, cursor, Some(stamp));
    }

    fn prime_inner(&mut self, lines: &[String], cursor: u64, stamp: Option<ScreenStamp>) {
        if let Some(step) = self.current_step().cloned() {
            let trimmed: Vec<&str> = lines.iter().map(|l| l.trim()).collect();
            self.step_baseline = Some(baseline_for(&step, &trimmed, stamp));
        }
        self.cursor = cursor;
        self.finished_on_current = false;
        self.last_finish_failed = false;
        self.unresolved_error = false;
        self.resolved_after_error = false;
        self.full_baseline_after_resume = false;
    }

    /// Evalúa el paso actual contra las líneas de pantalla y los
    /// avisos nuevos desde el cursor de la guía, y devuelve la vista.
    /// Si la condición se acredita con evidencia posterior a la
    /// marca del paso, registra el avance (una sola vez por paso) y
    /// la vista ya muestra el paso siguiente, con su propia marca
    /// tomada de esta misma pantalla. En pausa, abandono o
    /// completada no avanza nunca. Repetir sin eventos nuevos
    /// conserva veredicto, paso y cursor (BEG-048 AC#3).
    pub fn evaluate(
        &mut self,
        lines: &[String],
        events: &[NoticeEvent],
        next_cursor: u64,
    ) -> GuideView {
        self.evaluate_fresh(lines, events, next_cursor, ScreenFreshness::TRUSTED)
    }

    /// Como [`Guide::evaluate`], declarando si la vista está al día
    /// (BEG-047). Mientras no lo esté, la guía no avanza: el
    /// veredicto es `pending`/`pending_apply`.
    pub fn evaluate_fresh(
        &mut self,
        lines: &[String],
        events: &[NoticeEvent],
        next_cursor: u64,
        freshness: ScreenFreshness,
    ) -> GuideView {
        self.evaluate_inner(lines, events, next_cursor, freshness, None)
    }

    /// Como [`Guide::evaluate_fresh`], ligando la evidencia a la
    /// generación de la pantalla evaluada (BEG-087; lo usa
    /// `serve`): si la época de pantalla cambió desde la marca
    /// del paso, lo restaurado no cuenta como prueba nueva.
    pub fn evaluate_at(
        &mut self,
        lines: &[String],
        events: &[NoticeEvent],
        next_cursor: u64,
        freshness: ScreenFreshness,
        stamp: ScreenStamp,
    ) -> GuideView {
        self.evaluate_inner(lines, events, next_cursor, freshness, Some(stamp))
    }

    fn evaluate_inner(
        &mut self,
        lines: &[String],
        events: &[NoticeEvent],
        next_cursor: u64,
        freshness: ScreenFreshness,
        stamp: Option<ScreenStamp>,
    ) -> GuideView {
        self.consume(events, next_cursor);
        let mut advanced_from: Option<&'static str> = None;
        let (verdict, reason) = match self.status {
            GuideStatus::Paused => ("paused", "paused"),
            GuideStatus::Abandoned => ("abandoned", "abandoned"),
            GuideStatus::Completed => ("completed", "all_steps_accredited"),
            GuideStatus::Active => {
                let step = self
                    .current_step()
                    .expect("activa sin paso actual: invariante rota")
                    .clone();
                let trimmed: Vec<&str> = lines.iter().map(|l| l.trim()).collect();
                // Sin prime previo (llamadas directas), la primera
                // vista activa fija la marca: lo que ya estaba en
                // pantalla no cuenta como evidencia del paso.
                if self.step_baseline.is_none() {
                    self.step_baseline = Some(baseline_for(&step, &trimmed, stamp));
                }
                // BEG-087: si la época de pantalla cambió desde la
                // marca (una TUI entró/salió, un RIS), las líneas
                // visibles son restauradas o de otra época: se
                // toman como marca nueva y nunca como evidencia
                // del paso. Los fines consumidos en esta lectura
                // no se atribuyen a la época vigente.
                if let (Some(base_stamp), Some(now)) = (
                    self.step_baseline.expect("marca fijada arriba").stamp,
                    stamp,
                ) {
                    if now.gen < base_stamp.gen || !now.same_epoch(&base_stamp) {
                        self.step_baseline = Some(baseline_for(&step, &trimmed, stamp));
                        self.finished_on_current = false;
                        self.last_finish_failed = false;
                        self.unresolved_error = false;
                        self.resolved_after_error = false;
                    }
                }
                let base = self.step_baseline.expect("marca del paso fijada arriba");
                let fresh_condition = condition_count(&step.condition, &trimmed) > base.condition;
                let fresh_marker = contradiction_count(&step, &trimmed) > base.contradiction;
                let marker_reason = contradiction(&step, &trimmed);
                // BEG-087: el marcador posterior a la aparición que
                // acredita es un error posterior a la evidencia; sin
                // resolución acreditada bloquea el avance (AC2).
                let marker_after_condition = fresh_condition
                    && fresh_marker
                    && matches!(
                        (
                            last_line_index(&step.condition, &trimmed),
                            last_contradicting_index(&step, &trimmed)
                        ),
                        (Some(c), Some(m)) if m > c
                    );
                if self.open_command.is_some() {
                    // Un ciclo cierto sigue abierto: el comando aún
                    // no terminó. Ni éxito ni fracaso todavía; un
                    // comando abierto nunca deja avanzar (BEG-048).
                    ("pending", "command_running")
                } else if !freshness.up_to_date {
                    // BEG-047: la vista aún no incorpora la última
                    // entrega; juzgarla ahora acreditaría texto a
                    // medias o ajeno al paso.
                    (
                        "pending",
                        if freshness.pending_apply > 0 {
                            "pending_apply"
                        } else {
                            "snapshot_required"
                        },
                    )
                } else if fresh_condition
                    && !self.last_finish_failed
                    && !(marker_after_condition && !self.resolved_after_error)
                {
                    // Evidencia nueva tras la orden (propuesta literal
                    // o acción equivalente: la máquina no distingue
                    // lo tecleado, solo el resultado en pantalla) y
                    // sin un error nuevo que la contradiga.
                    self.history.push(StepRecord {
                        step_id: step.id,
                        proposal: step.proposal,
                        result: "advanced_condition_met",
                        via: "condition_met",
                    });
                    advanced_from = Some(step.id);
                    self.current += 1;
                    self.finished_on_current = false;
                    self.last_finish_failed = false;
                    self.unresolved_error = false;
                    self.resolved_after_error = false;
                    self.hints_on_current = 0;
                    // BEG-075: la marca del paso siguiente cubre la
                    // pantalla hasta la aparición que acreditó este
                    // paso; las líneas posteriores ya son del paso
                    // nuevo, se consulten ahora o tras acreditarse
                    // este paso en otra lectura. Tras una pausa
                    // reanudada, la evidencia de la pausa es
                    // anterior a la orden del paso nuevo y la marca
                    // vuelve a la pantalla completa (BEG-048).
                    if self.full_baseline_after_resume {
                        self.full_baseline_after_resume = false;
                        self.step_baseline = self
                            .current_step()
                            .map(|next| baseline_for(next, &trimmed, stamp));
                    } else {
                        let prefix =
                            accrediting_prefix_len(&step.condition, &trimmed, base.condition);
                        self.step_baseline = self
                            .current_step()
                            .map(|next| baseline_for(next, &trimmed[..prefix], stamp));
                    }
                    if self.current >= self.steps.len() {
                        self.status = GuideStatus::Completed;
                        ("completed", "condition_met")
                    } else {
                        ("satisfied", "condition_met")
                    }
                } else if fresh_condition && marker_after_condition && !self.resolved_after_error {
                    // BEG-087 AC2: la condición tiene aparición
                    // fresca, pero un error posterior la contradice
                    // sin resolución acreditada; el paso no avanza
                    // hasta acreditar la resolución.
                    self.unresolved_error = true;
                    ("not_satisfied", marker_reason.unwrap_or("command_failed"))
                } else if fresh_condition && self.last_finish_failed {
                    // Hay línea nueva, pero el último cierre del paso
                    // fue un error: lo nuevo manda el no-avance.
                    self.unresolved_error = true;
                    let reason = if fresh_marker {
                        marker_reason.unwrap_or("command_failed")
                    } else {
                        "command_failed"
                    };
                    ("not_satisfied", reason)
                } else if fresh_marker {
                    (
                        "not_satisfied",
                        marker_reason.expect("marcador fresco: motivo"),
                    )
                } else if self.finished_on_current {
                    // Terminó (certeza o indicio) sin acreditar la
                    // condición y sin marcador: no es «aún no», es
                    // «eso no era». El aviso queda en `last_notice`.
                    ("not_satisfied", "finished_without_condition")
                } else {
                    ("pending", "awaiting_command")
                }
            }
        };
        self.view(verdict, reason, advanced_from, None)
    }

    /// Pide una pista del paso actual: no evalúa, no avanza y no
    /// repite la orden; solo suma al contador de pistas del paso.
    /// Devuelve `None` si la guía está en estado terminal.
    pub fn hint(&mut self) -> Option<GuideView> {
        let step = self.current_step()?.clone();
        self.hints_on_current += 1;
        Some(self.view("hint", "hint_given", None, Some(step.hint.clone())))
    }

    /// Pausa la guía: la evaluación queda congelada aunque la
    /// condición se cumpla mientras tanto. Pausar dos veces es
    /// idempotente. Devuelve `false` en estado terminal.
    pub fn pause(&mut self) -> bool {
        if self.status.is_terminal() {
            return false;
        }
        self.status = GuideStatus::Paused;
        true
    }

    /// Reanuda la guía en el MISMO paso (la propuesta no se reemite:
    /// el historial no cambia) y olvida los fines consumidos durante
    /// la pausa, para no juzgar el paso con avisos de otro momento.
    /// Reanudar sin estar en pausa es idempotente y no toca el paso.
    pub fn resume(&mut self) -> bool {
        if self.status.is_terminal() {
            return false;
        }
        if self.status == GuideStatus::Paused {
            self.status = GuideStatus::Active;
            self.finished_on_current = false;
            self.last_finish_failed = false;
            self.unresolved_error = false;
            self.resolved_after_error = false;
            self.full_baseline_after_resume = true;
        }
        true
    }

    /// Abandona la guía: terminal, sin propuesta, sin repetir nada.
    /// Abandonar dos veces es idempotente; sobre una guía completada
    /// devuelve `false` (ya llegó al final, no hay nada que abandonar).
    pub fn abandon(&mut self) -> bool {
        match self.status {
            GuideStatus::Completed => false,
            GuideStatus::Abandoned => true,
            _ => {
                self.status = GuideStatus::Abandoned;
                true
            }
        }
    }

    /// Vista sin evaluar (para respuestas de acciones que no evalúan).
    pub fn view_now(&self, verdict: &'static str, reason: &'static str) -> GuideView {
        self.view(verdict, reason, None, None)
    }

    fn view(
        &self,
        verdict: &'static str,
        reason: &'static str,
        advanced_from: Option<&'static str>,
        hint: Option<String>,
    ) -> GuideView {
        let step = self.current_step();
        GuideView {
            journey: self.journey.clone(),
            expected_dir: self.expected_dir.clone(),
            status: self.status.as_str(),
            verdict,
            verdict_reason: reason,
            step_index: step.map(|_| self.current),
            step_count: self.steps.len(),
            step_id: step.map(|s| s.id),
            proposal: step.map(|s| s.proposal),
            expected_effect: step.map(|s| s.expected_effect.clone()),
            condition: step.map(|s| s.condition.describe()),
            hint,
            hints_on_current: self.hints_on_current,
            advanced_from,
            history: self.history.clone(),
            last_notice: self.last_notice,
        }
    }
}

// -----------------------------------------------------------------
// BEG-131 — colaboración sin perder prioridad humana: overlay no
// intrusivo, intervención humana que cancela lo pendiente y
// selección de canal semántico/físico según el objetivo UAT.
// Compone `turn.rs` (BEG-022), `web_delegate.rs` (BEG-024) y la
// cobertura Wayland de BEG-130 sin reimplementar ninguno.
// -----------------------------------------------------------------

/// Canal material para ejercer un objetivo UAT: físico (ratón o
/// teclado real de la persona) o semántico vía MCP (`executeTool`
/// de WebMCP, gesto de agente). Son canales distintos: acreditar
/// un objetivo por uno no acredita el otro en silencio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelKind {
    /// Ratón/teclado real ejercido por la persona.
    Physical,
    /// Herramienta MCP despachada semánticamente por el agente.
    SemanticMcp,
}

impl ChannelKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ChannelKind::Physical => "physical",
            ChannelKind::SemanticMcp => "semantic_mcp",
        }
    }
}

/// Decisión de canal declarada (BEG-131, AC#3): qué se exigía, qué
/// se usará y si lo usado cuenta como lo exigido. Nunca hay un
/// `Selected` físico sin canal físico disponible: sin él solo
/// cabe sustitución declarada (que no cuenta como exigida) o
/// denegación explícita.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelDecision {
    /// El canal exigido (o cualquiera, si no se exigía ninguno)
    /// está disponible y se usará tal cual.
    Selected {
        required: Option<ChannelKind>,
        actual: ChannelKind,
    },
    /// El canal exigido no está disponible; se usará otro, y la
    /// sustitución queda declarada y **no** cuenta como el canal
    /// exigido (p. ej. MCP jamás acredita un objetivo físico).
    DeclaredSubstitution {
        required: ChannelKind,
        actual: ChannelKind,
    },
    /// Sin canal usable bajo las reglas declaradas: no se ejecuta
    /// nada por esta vía y el motivo queda explícito.
    Denied {
        required: Option<ChannelKind>,
        reason: &'static str,
    },
}

impl ChannelDecision {
    pub fn required(self) -> Option<ChannelKind> {
        match self {
            ChannelDecision::Selected { required, .. } => required,
            ChannelDecision::DeclaredSubstitution { required, .. } => Some(required),
            ChannelDecision::Denied { required, .. } => required,
        }
    }

    pub fn actual(self) -> Option<ChannelKind> {
        match self {
            ChannelDecision::Selected { actual, .. } => Some(actual),
            ChannelDecision::DeclaredSubstitution { actual, .. } => Some(actual),
            ChannelDecision::Denied { .. } => None,
        }
    }

    /// ¿Hay sustitución de canal? Siempre declarada en el JSON.
    pub fn substituted(self) -> bool {
        matches!(self, ChannelDecision::DeclaredSubstitution { .. })
    }

    /// ¿Lo que se ejecutará cuenta como el canal exigido? Solo en
    /// `Selected` con exigencia cumplida (o sin exigencia).
    pub fn counts_as_required(self) -> bool {
        matches!(self, ChannelDecision::Selected { .. })
    }

    pub fn to_json(self) -> String {
        fn opt(v: Option<ChannelKind>) -> String {
            match v {
                Some(c) => quoted(c.as_str()),
                None => "null".to_string(),
            }
        }
        match self {
            ChannelDecision::Selected { required, actual } => format!(
                "{{\"decision\":\"selected\",\"required\":{},\"actual\":{},\"substituted\":false,\"countsAsRequired\":true}}",
                opt(required),
                quoted(actual.as_str())
            ),
            ChannelDecision::DeclaredSubstitution { required, actual } => format!(
                "{{\"decision\":\"declared_substitution\",\"required\":{},\"actual\":{},\"substituted\":true,\"countsAsRequired\":false}}",
                quoted(required.as_str()),
                quoted(actual.as_str())
            ),
            ChannelDecision::Denied { required, reason } => format!(
                "{{\"decision\":\"denied\",\"required\":{},\"actual\":null,\"substituted\":false,\"countsAsRequired\":false,\"denialReason\":{}}}",
                opt(required),
                quoted(reason)
            ),
        }
    }
}

/// Elige el canal para un objetivo UAT (BEG-131, AC#3).
/// `required: None` significa que el objetivo no exige canal
/// concreto: se prefiere el físico si existe y se declara cuál
/// se usa. Con exigencia, si el canal exigido no está disponible
/// y el otro sí, solo se sustituye cuando
/// `allow_declared_substitution` lo pide expresamente —y aun así
/// la decisión declara la sustitución y no cuenta como el canal
/// exigido—; en cualquier otro caso se deniega con motivo. Jamás
/// se devuelve el canal exigido como disponible sin estarlo.
pub fn select_channel(
    required: Option<ChannelKind>,
    physical_available: bool,
    mcp_available: bool,
    allow_declared_substitution: bool,
) -> ChannelDecision {
    let available = |kind: ChannelKind| match kind {
        ChannelKind::Physical => physical_available,
        ChannelKind::SemanticMcp => mcp_available,
    };
    match required {
        Some(req) => {
            if available(req) {
                return ChannelDecision::Selected {
                    required: Some(req),
                    actual: req,
                };
            }
            let other = match req {
                ChannelKind::Physical => ChannelKind::SemanticMcp,
                ChannelKind::SemanticMcp => ChannelKind::Physical,
            };
            if available(other) && allow_declared_substitution {
                return ChannelDecision::DeclaredSubstitution {
                    required: req,
                    actual: other,
                };
            }
            let reason = if !physical_available && !mcp_available {
                "no_channel_available"
            } else if req == ChannelKind::Physical {
                "physical_required_mcp_only"
            } else {
                "semantic_mcp_required_physical_only"
            };
            ChannelDecision::Denied {
                required: Some(req),
                reason,
            }
        }
        None => {
            if physical_available {
                ChannelDecision::Selected {
                    required: None,
                    actual: ChannelKind::Physical,
                }
            } else if mcp_available {
                ChannelDecision::Selected {
                    required: None,
                    actual: ChannelKind::SemanticMcp,
                }
            } else {
                ChannelDecision::Denied {
                    required: None,
                    reason: "no_channel_available",
                }
            }
        }
    }
}

/// Anotación overlay de la guía (BEG-131, AC#1): el texto de la
/// propuesta vigente para pintar sobre la superficie observada,
/// sin tocar el foco ni el estado. `observed_focus_owner` es el
/// dueño del foco observado por quien llama antes de pintar;
/// `focus_owner_after` es el mismo valor por construcción: esta
/// anotación no tiene camino para mover el foco de nadie (como el
/// panel de BEG-056, que se mueve sin llamar jamás a `focus()`).
/// La cobertura visual se declara siempre: `present` solo con
/// consentimiento Wayland vigente (BEG-130); sin vigilante o sin
/// grant, `absent:<motivo>` — nunca una cobertura fingida.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlayAnnotation {
    /// Texto de la propuesta vigente (vacío en estado terminal:
    /// no hay propuesta que anotar y no se inventa ninguna).
    pub text: String,
    pub step_id: Option<&'static str>,
    pub observed_focus_owner: String,
    pub focus_owner_after: String,
    /// Siempre `false` por construcción.
    pub steals_focus: bool,
    /// `present` o `absent:<motivo>` según `wayland.rs` (BEG-130).
    pub wayland_coverage: String,
}

impl OverlayAnnotation {
    pub fn to_json(&self) -> String {
        let step_id = match self.step_id {
            Some(s) => quoted(s),
            None => "null".to_string(),
        };
        format!(
            "{{\"text\":{},\"stepId\":{},\"observedFocusOwner\":{},\"focusOwnerAfter\":{},\"stealsFocus\":{},\"waylandCoverage\":{}}}",
            quoted(&self.text),
            step_id,
            quoted(&self.observed_focus_owner),
            quoted(&self.focus_owner_after),
            self.steals_focus,
            quoted(&self.wayland_coverage),
        )
    }
}

impl Guide {
    /// Pinta la anotación overlay del paso vigente sin evaluar,
    /// avanzar ni mover el foco (BEG-131, AC#1). Es `&self`: ni
    /// siquiera puede tocar el estado de la guía. La propuesta
    /// anotada es la misma que ya mostraría `hint`/la vista: no
    /// se emite ninguna orden nueva. Sin vigilante Wayland (o sin
    /// su consentimiento) la cobertura visual se declara ausente.
    pub fn overlay_annotation(
        &self,
        observed_focus_owner: &str,
        watch: Option<&crate::wayland::WaylandWatch>,
    ) -> OverlayAnnotation {
        let (step_id, text) = match self.current_step() {
            Some(step) => (
                Some(step.id),
                format!(
                    "{} — efecto esperado: {} — condición: {}",
                    step.proposal,
                    step.expected_effect,
                    step.condition.describe()
                ),
            ),
            None => (None, String::new()),
        };
        let wayland_coverage = match watch {
            Some(w) if w.coverage_active() => "present".to_string(),
            Some(w) => format!(
                "absent:{}",
                w.coverage_absent_reason()
                    .unwrap_or_else(|| "no_consent".to_string())
            ),
            None => "absent:wayland_not_checked".to_string(),
        };
        OverlayAnnotation {
            text,
            step_id,
            observed_focus_owner: observed_focus_owner.to_string(),
            focus_owner_after: observed_focus_owner.to_string(),
            steals_focus: false,
            wayland_coverage,
        }
    }
}

/// Gesto humano que dispara la colaboración (BEG-131, AC#2): la
/// pausa local de la guía, su consulta, o la revocación expresa.
/// Cualquiera de los tres gana sobre lo pendiente; el registro
/// declara cuál fue, jamás un genérico mudo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HumanGesture {
    /// Pausa de la guía (`p` en el cliente local).
    PauseKey,
    /// Consulta de la guía (`?` en el cliente local).
    QueryKey,
    /// Revocación/intervención expresa sobre turno o delegación.
    RevokeGesture,
}

impl HumanGesture {
    pub fn as_str(self) -> &'static str {
        match self {
            HumanGesture::PauseKey => "pause_key",
            HumanGesture::QueryKey => "query_key",
            HumanGesture::RevokeGesture => "revoke",
        }
    }
}

/// Resultado declarado de una intervención humana (BEG-131,
/// AC#2): el gesto de la persona siempre gana sobre lo pendiente
/// y queda registrado aquí, con lo ya enviado/despachado
/// conservado como incierto — nunca presentado como cancelado,
/// porque nadie lo deshace (vocabulario de BEG-022/BEG-024).
#[derive(Clone, Debug)]
pub struct HumanIntervention {
    pub gesture: HumanGesture,
    /// Siempre `true`: esta estructura solo se emite ante un
    /// gesto humano ya ocurrido; lo pendiente no sobrevive.
    pub human_wins: bool,
    pub guide_paused: bool,
    /// Había turno vivo y quedó revocado (sin efectos nuevos).
    pub turn_cancelled: bool,
    /// Ya había un efecto enviado sin reconciliar: sigue
    /// declarado incierto en el hecho de devolución.
    pub turn_uncertain_preserved: bool,
    /// Hechos del turno para volcar en la evidencia, como hace
    /// `serve` con el resto de operaciones de turno.
    pub turn_events: Vec<crate::turn::TurnEvent>,
    /// Había delegación pendiente sin despachar y murió.
    pub delegate_cancelled: bool,
    /// Ya despachada: el resultado quedó incierto declarado.
    pub delegate_uncertain_preserved: bool,
}

impl HumanIntervention {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"gesture\":{},\"humanWins\":{},\"guidePaused\":{},\"turnCancelled\":{},\"turnUncertainPreserved\":{},\"delegateCancelled\":{},\"delegateUncertainPreserved\":{},\"cancelledBy\":\"human\"}}",
            quoted(self.gesture.as_str()),
            self.human_wins,
            self.guide_paused,
            self.turn_cancelled,
            self.turn_uncertain_preserved,
            self.delegate_cancelled,
            self.delegate_uncertain_preserved,
        )
    }
}

/// Aplica un gesto humano sobre guía, turno y delegación
/// (BEG-131, AC#2): pausa la guía y revoca lo pendiente de ambos
/// arriendos reutilizando sus revocaciones ya entregadas.
/// Lo no enviado/despachado se cancela; lo ya enviado (turno) o
/// despachado (delegación) no se finge cancelado: queda incierto
/// declarado en el registro y en los hechos devueltos.
/// Idempotente en lo esencial: repetirla no resucita nada.
pub fn human_intervention(
    gesture: HumanGesture,
    guide: &mut Guide,
    turn: &mut crate::turn::TurnManager,
    delegate: &mut crate::web_delegate::WebDelegateManager,
    now: Instant,
) -> HumanIntervention {
    use crate::turn::StatusView;

    // Turno (BEG-022): primero se lee si había arriendo vivo y si
    // ya tenía un efecto incierto; luego se revoca por la vía
    // humana ya existente (sin token: autoridad del propietario).
    let (view, mut turn_events) = turn.status(now, 0);
    let (turn_generation, turn_uncertain_preserved) = match &view {
        StatusView::Active { generation, .. } => (Some(*generation), false),
        StatusView::Uncertain { generation, .. } => (Some(*generation), true),
        _ => (None, false),
    };
    let mut turn_cancelled = false;
    if let Some(generation) = turn_generation {
        if let Ok((_, events)) = turn.revoke(now, generation, None) {
            turn_cancelled = true;
            turn_events.extend(events);
        }
    }

    // Delegación WebMCP (BEG-024): presente o concedida sin
    // despachar muere revocada; ya despachada queda incierta
    // declarada en su registro, sin reenvío posible.
    let delegate_pending = delegate.pending_tool_name().is_some();
    let _ = delegate.revoke(None);
    let delegate_uncertain_preserved = delegate
        .record()
        .and_then(|rec| rec.outcome)
        .map(|outcome| outcome == "uncertain")
        .unwrap_or(false);
    let delegate_cancelled = delegate_pending && !delegate_uncertain_preserved;

    // Guía: la pausa congela la colaboración en el mismo paso
    // (sin repetir órdenes); en estado terminal no hay nada que
    // pausar y se declara `false` sin fingir lo contrario.
    let guide_paused = guide.pause();

    HumanIntervention {
        gesture,
        human_wins: true,
        guide_paused,
        turn_cancelled,
        turn_uncertain_preserved,
        turn_events,
        delegate_cancelled,
        delegate_uncertain_preserved,
    }
}

/// Cuántas líneas acreditan la condición. Línea completa: una
/// mención dentro de un error no cuenta.
fn condition_count(condition: &Condition, lines: &[&str]) -> usize {
    match condition {
        Condition::ScreenLineEquals(text) => lines.iter().filter(|l| **l == text.as_str()).count(),
        Condition::ScreenLineStartsWith(prefix) => lines
            .iter()
            .filter(|l| l.starts_with(prefix.as_str()))
            .count(),
    }
}

/// ¿Declara esta línea la contradicción del paso? Un marcador
/// literal del paso, o —solo para condiciones de igualdad— otra
/// ruta absoluta (la salida de un `pwd` en la carpeta equivocada).
fn line_contradicts(step: &StepDef, line: &str) -> bool {
    if step
        .contradiction_markers
        .iter()
        .any(|m| line.contains(m.as_str()))
    {
        return true;
    }
    if let Condition::ScreenLineEquals(expected) = &step.condition {
        return line.starts_with('/')
            && !line.contains(' ')
            && !line.contains('\t')
            && line != expected.as_str();
    }
    false
}

fn contradiction_count(step: &StepDef, lines: &[&str]) -> usize {
    lines.iter().filter(|l| line_contradicts(step, l)).count()
}

/// Longitud del prefijo de pantalla hasta la primera aparición de
/// la condición que supera la marca (BEG-075): la línea que
/// acredita el paso y todo lo anterior quedan del lado del paso
/// que termina; lo posterior pertenece al siguiente.
fn accrediting_prefix_len(condition: &Condition, lines: &[&str], baseline: usize) -> usize {
    let mut count = 0;
    for (index, line) in lines.iter().enumerate() {
        let matches = match condition {
            Condition::ScreenLineEquals(text) => *line == text.as_str(),
            Condition::ScreenLineStartsWith(prefix) => line.starts_with(prefix.as_str()),
        };
        if matches {
            count += 1;
            if count > baseline {
                return index + 1;
            }
        }
    }
    lines.len()
}

fn baseline_for(step: &StepDef, lines: &[&str], stamp: Option<ScreenStamp>) -> StepBaseline {
    StepBaseline {
        condition: condition_count(&step.condition, lines),
        contradiction: contradiction_count(step, lines),
        stamp,
    }
}

/// ¿Acredita esta línea la condición del paso?
fn line_matches(condition: &Condition, line: &str) -> bool {
    match condition {
        Condition::ScreenLineEquals(text) => line == text.as_str(),
        Condition::ScreenLineStartsWith(prefix) => line.starts_with(prefix.as_str()),
    }
}

/// Índice de la última línea que acredita la condición.
fn last_line_index(condition: &Condition, lines: &[&str]) -> Option<usize> {
    lines.iter().rposition(|l| line_matches(condition, l))
}

/// Índice de la última línea que declara la contradicción.
fn last_contradicting_index(step: &StepDef, lines: &[&str]) -> Option<usize> {
    lines.iter().rposition(|l| line_contradicts(step, l))
}

/// Motivo de contradicción si la pantalla la declara, o `None`.
/// Primero los marcadores literales del paso; después, solo para
/// condiciones de igualdad, una línea que es otra ruta absoluta
/// (la salida de un `pwd` en la carpeta equivocada).
fn contradiction(step: &StepDef, lines: &[&str]) -> Option<&'static str> {
    for marker in &step.contradiction_markers {
        if lines.iter().any(|l| l.contains(marker.as_str())) {
            return Some(step.contradiction_reason);
        }
    }
    if let Condition::ScreenLineEquals(expected) = &step.condition {
        let other_path = lines.iter().any(|l| {
            l.starts_with('/') && !l.contains(' ') && !l.contains('\t') && *l != expected.as_str()
        });
        if other_path {
            return Some("path_mismatch");
        }
    }
    None
}

/// Decodifica `%XX` de un valor de query (solo lo que el cliente
/// percent-codifica: la carpeta esperada viaja en la URL de
/// `POST /guide/start`). Un `%` sin dos hex esperan se copia tal cual.
pub fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(n) = u8::from_str_radix(hex, 16) {
                out.push(n);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Percent-codifica para query todo byte fuera de `[A-Za-z0-9/._-]`.
pub fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        let safe = b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'_' | b'-');
        if safe {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notice::{Certainty, EventKind, NoticeEvent, Origin};
    use crate::turn::{BeginEffect, DeadReason, TurnEvent, TurnManager};
    use crate::wayland::{Seal, WaylandWatch};
    use crate::web_delegate::{DelegateError, WebDelegateManager};
    use crate::webmcp::ToolEntry;

    const PROJ: &str = "/tmp/begira-guide-test/proyecto";

    fn guide() -> Guide {
        // Como hace serve al crearla: marca del paso fijada con la
        // pantalla vacía antes de la primera evaluación (BEG-048).
        let mut g = Guide::new(JOURNEY_LOCATE_PROJECT, Some(PROJ.to_string())).unwrap();
        g.prime(&[], 0);
        g
    }

    fn started(seq: u64, command_id: u64) -> NoticeEvent {
        NoticeEvent {
            seq,
            kind: EventKind::CommandStarted,
            command_id,
            started_seq: None,
            certainty: Certainty::Certain,
            origin: Origin::Osc133C,
            code: None,
            silence_ms: None,
        }
    }

    fn finished(seq: u64, command_id: u64, code: Option<i32>) -> NoticeEvent {
        NoticeEvent {
            seq,
            kind: EventKind::CommandFinished,
            command_id,
            started_seq: Some(seq - 1),
            certainty: Certainty::Certain,
            origin: Origin::Osc133D,
            code,
            silence_ms: None,
        }
    }

    fn indication(seq: u64, command_id: u64) -> NoticeEvent {
        NoticeEvent {
            seq,
            kind: EventKind::CommandFinished,
            command_id,
            started_seq: None,
            certainty: Certainty::Indication,
            origin: Origin::Silence,
            code: None,
            silence_ms: Some(5_000),
        }
    }

    fn waiting(seq: u64, command_id: u64) -> NoticeEvent {
        NoticeEvent {
            seq,
            kind: EventKind::CommandWaiting,
            command_id,
            started_seq: Some(seq - 1),
            certainty: Certainty::Indication,
            origin: Origin::Silence,
            code: None,
            silence_ms: Some(5_000),
        }
    }

    fn lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn fresh_guide_shows_one_proposal_with_effect_and_condition() {
        let mut g = guide();
        let v = g.evaluate(&lines(&[]), &[], 0);
        assert_eq!(v.status, "active");
        assert_eq!(v.verdict, "pending");
        assert_eq!(v.verdict_reason, "awaiting_command");
        assert_eq!(v.step_id, Some("confirm-folder"));
        assert_eq!(v.proposal, Some("pwd"), "una sola propuesta");
        assert_eq!(v.step_count, 3);
        assert!(
            v.expected_effect.as_deref().unwrap().contains(PROJ),
            "el efecto nombra la carpeta esperada: {:?}",
            v.expected_effect
        );
        assert!(
            v.condition.as_deref().unwrap().contains(PROJ),
            "la condición observable es explícita: {:?}",
            v.condition
        );
        assert!(v.history.is_empty());
        let json = v.to_json();
        assert!(json.contains("\"proposal\":\"pwd\""), "{json}");
        assert!(json.contains("\"verdict\":\"pending\""), "{json}");
    }

    #[test]
    fn wrong_folder_is_path_mismatch_not_pending() {
        let mut g = guide();
        let v = g.evaluate(
            &lines(&["$", "/tmp/otro-sitio", "$"]),
            &[started(1, 1), finished(2, 1, Some(0))],
            2,
        );
        assert_eq!(v.verdict, "not_satisfied");
        assert_eq!(v.verdict_reason, "path_mismatch");
        assert_eq!(v.step_id, Some("confirm-folder"), "no avanzó");
        assert!(v.history.is_empty());
        // La certeza/origen del fin queda declarada, no inventada.
        let n = v.last_notice.expect("aviso consumido");
        assert_eq!(n.origin, Origin::Osc133D);
        assert_eq!(n.certainty, Certainty::Certain);
        assert_eq!(n.code, Some(0));
    }

    #[test]
    fn command_still_running_is_pending_command_running() {
        let mut g = guide();
        // pwd en la carpeta equivocada dejó su línea, pero el ciclo
        // cierto sigue abierto: todavía no se puede juzgar el paso.
        let v = g.evaluate(&lines(&["/tmp/otro-sitio"]), &[started(1, 1)], 1);
        assert_eq!(v.verdict, "pending");
        assert_eq!(v.verdict_reason, "command_running");
        assert_eq!(v.step_id, Some("confirm-folder"));
    }

    #[test]
    fn finished_without_accrediting_is_not_satisfied() {
        let mut g = guide();
        // El comando terminó (indicio de silencio) sin dejar la ruta.
        let v = g.evaluate(&lines(&["$"]), &[indication(1, 1)], 1);
        assert_eq!(v.verdict, "not_satisfied");
        assert_eq!(v.verdict_reason, "finished_without_condition");
        // Un indicio no se presenta como éxito cierto.
        let n = v.last_notice.expect("indicio consumido");
        assert_eq!(n.certainty, Certainty::Indication);
        assert_eq!(n.code, None);
        let json = v.to_json();
        assert!(json.contains("\"certainty\":\"indication\""), "{json}");
        assert!(json.contains("\"code\":null"), "{json}");
    }

    #[test]
    fn misleading_manifest_error_does_not_advance() {
        let mut g = guide();
        // Paso 1 acreditado con la ruta correcta.
        let v = g.evaluate(
            &lines(&[PROJ]),
            &[started(1, 1), finished(2, 1, Some(0))],
            2,
        );
        assert_eq!(v.step_id, Some("confirm-manifest"));
        // Salida engañosa: el error menciona Cargo.toml, pero ninguna
        // línea ES Cargo.toml. La apariencia no hace avanzar.
        let v = g.evaluate(
            &lines(&[
                PROJ,
                "ls: cannot access 'Cargo.toml': No such file or directory",
            ]),
            &[started(3, 2), finished(4, 2, Some(2))],
            4,
        );
        assert_eq!(v.verdict, "not_satisfied");
        assert_eq!(v.verdict_reason, "missing_manifest", "{v:?}");
        assert_eq!(
            v.step_id,
            Some("confirm-manifest"),
            "sigue en el manifiesto"
        );
        assert_eq!(v.history.len(), 1, "solo el paso 1 quedó registrado");
    }

    #[test]
    fn equivalent_action_accredits_the_condition() {
        let mut g = guide();
        let v = g.evaluate(&lines(&[PROJ]), &[], 0);
        assert_eq!(v.advanced_from, Some("confirm-folder"));
        // La persona no ejecutó `ls Cargo.toml` literal: hizo `ls` a
        // secas y la pantalla acredita la condición. Avanza igual.
        let v = g.evaluate(
            &lines(&[PROJ, "Cargo.toml"]),
            &[started(1, 1), finished(2, 1, Some(0))],
            2,
        );
        assert_eq!(v.verdict, "satisfied");
        assert_eq!(v.verdict_reason, "condition_met");
        assert_eq!(v.advanced_from, Some("confirm-manifest"));
        assert_eq!(v.step_id, Some("confirm-toolchain"));
        assert_eq!(v.history.len(), 2);
        assert!(v.history.iter().all(|r| r.via == "condition_met"));
    }

    #[test]
    fn full_journey_completes_at_toolchain() {
        let mut g = guide();
        let _ = g.evaluate(&lines(&[PROJ]), &[], 0);
        let _ = g.evaluate(&lines(&[PROJ, "Cargo.toml"]), &[], 0);
        let v = g.evaluate(
            &lines(&[PROJ, "Cargo.toml", "cargo 1.85.0 (abc123)"]),
            &[started(1, 1), finished(2, 1, Some(0))],
            2,
        );
        assert_eq!(v.status, "completed");
        assert_eq!(v.verdict, "completed");
        assert_eq!(v.step_id, None, "completada: sin propuesta");
        assert_eq!(v.proposal, None);
        assert_eq!(v.history.len(), 3);
        assert_eq!(v.history[2].step_id, "confirm-toolchain");
        // Evaluar otra vez no repite ni registra nada nuevo.
        let v = g.evaluate(&lines(&[]), &[], 2);
        assert_eq!(v.status, "completed");
        assert_eq!(v.history.len(), 3);
    }

    #[test]
    fn missing_toolchain_is_tool_not_found() {
        let mut g = guide();
        let _ = g.evaluate(&lines(&[PROJ]), &[], 0);
        let _ = g.evaluate(&lines(&[PROJ, "Cargo.toml"]), &[], 0);
        let v = g.evaluate(
            &lines(&["bash: cargo: command not found"]),
            &[indication(5, 3)],
            5,
        );
        assert_eq!(v.verdict, "not_satisfied");
        assert_eq!(v.verdict_reason, "tool_not_found");
        assert_eq!(v.step_id, Some("confirm-toolchain"));
    }

    #[test]
    fn hint_does_not_advance_or_repeat_orders() {
        let mut g = guide();
        // Ni con la condición ya cumplida en pantalla avanza la pista.
        let v = g.hint().expect("guía activa");
        assert_eq!(v.verdict, "hint");
        assert!(v.hint.as_deref().unwrap().contains("realpath"), "{v:?}");
        assert_eq!(v.hints_on_current, 1);
        assert!(v.history.is_empty(), "la pista no registra avance");
        let v = g.hint().expect("guía activa");
        assert_eq!(v.hints_on_current, 2);
        assert!(v.history.is_empty());
        // La siguiente evaluación acredita el paso, una sola vez.
        let v = g.evaluate(&lines(&[PROJ]), &[], 0);
        assert_eq!(v.advanced_from, Some("confirm-folder"));
        assert_eq!(v.history.len(), 1);
        assert_eq!(v.hints_on_current, 0, "el contador es del paso actual");
    }

    #[test]
    fn pause_freezes_and_resume_reevaluates_same_step() {
        let mut g = guide();
        assert!(g.pause());
        assert!(g.pause(), "pausar dos veces: idempotente");
        // La condición se cumple DURANTE la pausa: no avanza.
        let v = g.evaluate(
            &lines(&[PROJ]),
            &[started(1, 1), finished(2, 1, Some(0))],
            2,
        );
        assert_eq!(v.status, "paused");
        assert_eq!(v.verdict, "paused");
        assert_eq!(v.step_id, Some("confirm-folder"));
        assert!(v.history.is_empty());
        // Reanudar: mismo paso, sin repetir la orden en el historial.
        assert!(g.resume());
        let v = g.evaluate(&lines(&[PROJ]), &[], 2);
        assert_eq!(v.advanced_from, Some("confirm-folder"));
        assert_eq!(v.history.len(), 1);
    }

    #[test]
    fn abandon_is_terminal_and_hintless() {
        let mut g = guide();
        let _ = g.evaluate(&lines(&[PROJ]), &[], 0);
        assert_eq!(g.view_now("pending", "awaiting_command").history.len(), 1);
        assert!(g.abandon());
        let v = g.evaluate(&lines(&[PROJ, "Cargo.toml"]), &[], 0);
        assert_eq!(v.status, "abandoned");
        assert_eq!(v.proposal, None, "abandonada: sin propuesta");
        assert_eq!(v.history.len(), 1, "abandonar no repite órdenes");
        assert!(g.hint().is_none(), "sin pista tras abandonar");
        assert!(!g.pause(), "pausar una abandonada: no");
        assert!(!g.resume(), "reanudar una abandonada: no");
        assert!(g.restartable());
    }

    #[test]
    fn completed_guide_cannot_be_abandoned_or_hinted() {
        let mut g = guide();
        let _ = g.evaluate(&lines(&[PROJ]), &[], 0);
        let _ = g.evaluate(&lines(&[PROJ, "Cargo.toml"]), &[], 0);
        let _ = g.evaluate(&lines(&["cargo 1.85.0"]), &[], 0);
        assert_eq!(
            g.view_now("completed", "condition_met").status,
            GuideStatus::Completed.as_str()
        );
        assert!(!g.abandon());
        assert!(!g.pause());
        assert!(g.hint().is_none());
        assert!(g.restartable());
    }

    #[test]
    fn start_validation_is_declared() {
        assert_eq!(
            Guide::new("otro-recorrido", Some(PROJ.into())).unwrap_err(),
            GuideStartError::UnknownJourney
        );
        assert_eq!(
            Guide::new(JOURNEY_LOCATE_PROJECT, None).unwrap_err(),
            GuideStartError::ExpectedDirRequired
        );
        assert_eq!(
            Guide::new(JOURNEY_LOCATE_PROJECT, Some("relativa".into())).unwrap_err(),
            GuideStartError::InvalidExpectedDir
        );
        assert_eq!(
            Guide::new(JOURNEY_LOCATE_PROJECT, Some(String::new())).unwrap_err(),
            GuideStartError::InvalidExpectedDir
        );
        // La barra final no cambia la carpeta; la raíz se conserva.
        let g = Guide::new(JOURNEY_LOCATE_PROJECT, Some(format!("{PROJ}/"))).unwrap();
        assert_eq!(g.expected_dir, PROJ);
        let g = Guide::new(JOURNEY_LOCATE_PROJECT, Some("/".into())).unwrap();
        assert_eq!(g.expected_dir, "/");
    }

    #[test]
    fn line_already_on_screen_at_guide_start_does_not_resolve_first_step() {
        // BEG-048: la ruta del proyecto ya estaba en pantalla cuando
        // la guía nació (nadie tecleó la propuesta en este paso). Sin
        // evidencia posterior a la orden, el paso no se resuelve.
        let mut g = Guide::new(JOURNEY_LOCATE_PROJECT, Some(PROJ.to_string())).unwrap();
        let v = g.evaluate(&lines(&[PROJ]), &[], 0);
        assert_eq!(v.step_id, Some("confirm-folder"), "{v:?}");
        assert!(v.history.is_empty());
        let v = g.evaluate(&lines(&[PROJ]), &[], 0);
        assert_eq!(
            v.step_id,
            Some("confirm-folder"),
            "repetir no avanza: {v:?}"
        );
        assert!(v.history.is_empty());
        assert_eq!(g.cursor(), 0, "repetir sin eventos conserva el cursor");
        // Control: la línea producida después de la orden (segunda
        // aparición, tras un ciclo que empezó en este paso) sí resuelve.
        let v = g.evaluate(
            &lines(&[PROJ, PROJ]),
            &[started(1, 1), finished(2, 1, Some(0))],
            2,
        );
        assert_eq!(v.advanced_from, Some("confirm-folder"), "{v:?}");
    }

    #[test]
    fn preexisting_manifest_line_does_not_resolve_manifest_step() {
        // BEG-048 AC#1: la línea Cargo.toml ya estaba en pantalla
        // cuando empezó el paso del manifiesto (venía en la pantalla
        // que acreditó el paso anterior). No resuelve la orden actual.
        let mut g = Guide::new(JOURNEY_LOCATE_PROJECT, Some(PROJ.to_string())).unwrap();
        // La pantalla ya trae la ruta y el manifiesto; la primera
        // vista solo fija la marca del paso de carpeta.
        let _ = g.evaluate(&lines(&[PROJ, "Cargo.toml"]), &[], 0);
        let v = g.evaluate(
            &lines(&[PROJ, "Cargo.toml", PROJ]),
            &[started(1, 1), finished(2, 1, Some(0))],
            2,
        );
        assert_eq!(v.advanced_from, Some("confirm-folder"), "{v:?}");
        assert_eq!(v.step_id, Some("confirm-manifest"));
        let cursor = g.cursor();
        for _ in 0..2 {
            let v = g.evaluate(&lines(&[PROJ, "Cargo.toml", PROJ]), &[], cursor);
            assert_eq!(v.step_id, Some("confirm-manifest"), "{v:?}");
            assert_eq!(v.history.len(), 1, "sin evidencia nueva no hay avance");
            assert_eq!(g.cursor(), cursor, "el cursor del paso se conserva");
        }
        // Control: una aparición nueva posterior a la orden sí acredita.
        let v = g.evaluate(
            &lines(&[PROJ, "Cargo.toml", PROJ, "Cargo.toml"]),
            &[started(3, 2), finished(4, 2, Some(0))],
            4,
        );
        assert_eq!(v.advanced_from, Some("confirm-manifest"), "{v:?}");
        assert_eq!(v.step_id, Some("confirm-toolchain"));
    }

    #[test]
    fn lines_after_accrediting_line_belong_to_next_step() {
        // BEG-075: con ambos pasos ya en pantalla, la marca del
        // manifiesto se toma hasta la aparición que acreditó la
        // carpeta; la línea del manifiesto, posterior, acredita
        // en la siguiente evaluación sin consulta intermedia.
        let mut g = guide();
        let v = g.evaluate(
            &lines(&[PROJ, "Cargo.toml"]),
            &[
                started(1, 1),
                finished(2, 1, Some(0)),
                started(3, 2),
                finished(4, 2, Some(0)),
            ],
            4,
        );
        assert_eq!(v.advanced_from, Some("confirm-folder"), "{v:?}");
        let v = g.evaluate(&lines(&[PROJ, "Cargo.toml"]), &[], 4);
        assert_eq!(v.advanced_from, Some("confirm-manifest"), "{v:?}");
        assert_eq!(v.step_id, Some("confirm-toolchain"));
    }

    #[test]
    fn open_command_blocks_advance_even_with_condition_on_screen() {
        // BEG-048 AC#2: un comando abierto impide avanzar aunque la
        // condición ya se lea en pantalla; al cerrar con éxito,
        // la evidencia producida en el paso acredita.
        let mut g = guide();
        let _ = g.evaluate(
            &lines(&[PROJ]),
            &[started(1, 1), finished(2, 1, Some(0))],
            2,
        );
        let v = g.evaluate(&lines(&[PROJ, "Cargo.toml"]), &[started(3, 2)], 3);
        assert_eq!(v.verdict, "pending", "{v:?}");
        assert_eq!(v.verdict_reason, "command_running");
        assert_eq!(v.step_id, Some("confirm-manifest"));
        assert_eq!(v.history.len(), 1);
        let v = g.evaluate(&lines(&[PROJ, "Cargo.toml"]), &[finished(4, 2, Some(0))], 4);
        assert_eq!(v.advanced_from, Some("confirm-manifest"), "{v:?}");
    }

    #[test]
    fn new_error_blocks_advance_and_equivalent_action_resolves() {
        // BEG-048 AC#2: un error nuevo del paso (ls que falla con su
        // marcador) bloquea aunque la línea antigua de Cargo.toml
        // siga en pantalla; la acción equivalente posterior que deja
        // una línea nueva y cierra con éxito sí resuelve.
        let mut g = guide();
        let _ = g.evaluate(
            &lines(&[PROJ, "Cargo.toml"]),
            &[started(1, 1), finished(2, 1, Some(0))],
            2,
        );
        let err_line = "ls: cannot access 'Cargo.toml': No such file or directory";
        let screen = lines(&[PROJ, "Cargo.toml", err_line]);
        let v = g.evaluate(&screen, &[started(3, 2), finished(4, 2, Some(2))], 4);
        assert_eq!(v.verdict, "not_satisfied", "{v:?}");
        assert_eq!(v.verdict_reason, "missing_manifest");
        assert_eq!(v.step_id, Some("confirm-manifest"));
        assert_eq!(v.history.len(), 1, "el error nuevo no acreditó nada");
        // Repetir la lectura sin eventos conserva veredicto y cursor.
        let v = g.evaluate(&screen, &[], 4);
        assert_eq!(v.verdict_reason, "missing_manifest", "{v:?}");
        assert_eq!(v.step_id, Some("confirm-manifest"));
        assert_eq!(g.cursor(), 4);
        // Acción equivalente comprobada: ls en el proyecto deja una
        // línea nueva de Cargo.toml y cierra con código 0.
        let screen = lines(&[PROJ, "Cargo.toml", err_line, "Cargo.toml"]);
        let v = g.evaluate(&screen, &[started(5, 3), finished(6, 3, Some(0))], 6);
        assert_eq!(v.advanced_from, Some("confirm-manifest"), "{v:?}");
        assert_eq!(v.step_id, Some("confirm-toolchain"));
    }

    #[test]
    fn failed_finish_blocks_even_a_fresh_condition_line() {
        // BEG-048 AC#2: un cierre con error en este paso impide dar
        // el paso por resuelto; un cierre posterior con éxito y la
        // misma evidencia fresca sí lo acredita.
        let mut g = guide();
        let _ = g.evaluate(
            &lines(&[PROJ]),
            &[started(1, 1), finished(2, 1, Some(0))],
            2,
        );
        let v = g.evaluate(
            &lines(&[PROJ, "Cargo.toml"]),
            &[started(3, 2), finished(4, 2, Some(2))],
            4,
        );
        assert_eq!(v.verdict, "not_satisfied", "{v:?}");
        assert_eq!(v.step_id, Some("confirm-manifest"));
        assert_eq!(v.history.len(), 1);
        let v = g.evaluate(
            &lines(&[PROJ, "Cargo.toml"]),
            &[started(5, 3), finished(6, 3, Some(0))],
            6,
        );
        assert_eq!(v.advanced_from, Some("confirm-manifest"), "{v:?}");
    }

    #[test]
    fn screen_not_yet_applied_blocks_advance() {
        // BEG-047/048: con la entrega aún en vuelo la vista no está
        // al día y la guía no avanza sobre ella; al aplicarse, la
        // misma evidencia fresca acredita el paso.
        let mut g = guide();
        let stale = ScreenFreshness {
            up_to_date: false,
            pending_apply: 1,
        };
        let v = g.evaluate_fresh(&lines(&[PROJ]), &[], 0, stale);
        assert_eq!(v.verdict, "pending", "{v:?}");
        assert_eq!(v.verdict_reason, "pending_apply");
        assert!(v.history.is_empty());
        let v = g.evaluate(&lines(&[PROJ]), &[], 0);
        assert_eq!(v.advanced_from, Some("confirm-folder"), "{v:?}");
    }

    #[test]
    fn success_line_followed_by_error_without_osc_does_not_advance() {
        // BEG-087 AC2: `Cargo.toml` acreditado por un comando y un
        // error posterior sin cierre OSC (`133;D`) acreditado dejan
        // el paso sin avanzar; una resolución posterior acreditada
        // (línea nueva tras el error y cierre con éxito) sí avanza.
        let mut g = guide();
        let _ = g.evaluate(&lines(&[PROJ]), &[], 0);
        let err_line = "ls: cannot access 'Cargo.toml': No such file or directory";
        let screen = lines(&[PROJ, "Cargo.toml", err_line]);
        let v = g.evaluate(
            &screen,
            &[
                started(1, 1),
                finished(2, 1, Some(0)),
                started(3, 2),
                indication(4, 2),
            ],
            4,
        );
        assert_eq!(v.step_id, Some("confirm-manifest"), "{v:?}");
        assert_eq!(v.advanced_from, None, "{v:?}");
        assert_eq!(
            v.history.len(),
            1,
            "el error posterior no se acreditó: {v:?}"
        );
        // Resolución acreditada: línea nueva posterior al error y
        // cierre cierto con código 0.
        let screen = lines(&[PROJ, "Cargo.toml", err_line, "Cargo.toml"]);
        let v = g.evaluate(&screen, &[started(5, 3), finished(6, 3, Some(0))], 6);
        assert_eq!(v.advanced_from, Some("confirm-manifest"), "{v:?}");
        assert_eq!(v.step_id, Some("confirm-toolchain"));
    }

    #[test]
    fn error_then_success_order_advances() {
        // BEG-087 (orden invertido): el error precede a la línea que
        // acredita y el último cierre cierto es de éxito; el paso
        // avanza una sola vez.
        let mut g = guide();
        let _ = g.evaluate(&lines(&[PROJ]), &[], 0);
        let err_line = "ls: cannot access 'Cargo.toml': No such file or directory";
        let v = g.evaluate(
            &lines(&[PROJ, err_line, "Cargo.toml"]),
            &[
                started(1, 1),
                finished(2, 1, Some(2)),
                started(3, 2),
                finished(4, 2, Some(0)),
            ],
            4,
        );
        assert_eq!(v.advanced_from, Some("confirm-manifest"), "{v:?}");
        assert_eq!(v.history.len(), 2);
    }

    #[test]
    fn reread_without_events_preserves_result() {
        // BEG-087 AC3: dos lecturas seguidas sin eventos conservan
        // paso, veredicto, historial y cursor de avisos.
        let mut g = guide();
        let v = g.evaluate(&lines(&[PROJ]), &[], 0);
        assert_eq!(v.advanced_from, Some("confirm-folder"), "{v:?}");
        for _ in 0..2 {
            let v = g.evaluate(&lines(&[PROJ]), &[], 0);
            assert_eq!(v.step_id, Some("confirm-manifest"), "{v:?}");
            assert_eq!(v.verdict, "pending", "{v:?}");
            assert_eq!(v.verdict_reason, "awaiting_command", "{v:?}");
            assert_eq!(v.history.len(), 1);
            assert_eq!(g.cursor(), 0);
        }
    }

    #[test]
    fn waiting_without_osc_keeps_step_pending() {
        // BEG-087 AC2 (variante BEG-086): el error llega con un
        // `command_waiting` sin cierre OSC; el ciclo cierto sigue
        // abierto y el paso queda pendiente, sin avanzar.
        let mut g = guide();
        let _ = g.evaluate(&lines(&[PROJ]), &[], 0);
        let err_line = "ls: cannot access 'Cargo.toml': No such file or directory";
        let v = g.evaluate(
            &lines(&[PROJ, "Cargo.toml", err_line]),
            &[
                started(1, 1),
                finished(2, 1, Some(0)),
                started(3, 2),
                waiting(4, 2),
            ],
            4,
        );
        assert_eq!(v.verdict, "pending", "{v:?}");
        assert_eq!(v.verdict_reason, "command_running", "{v:?}");
        assert_eq!(v.step_id, Some("confirm-manifest"));
        assert_eq!(v.history.len(), 1);
    }

    #[test]
    fn accredited_success_finish_resolves_unosc_error_same_screen() {
        // BEG-087 AC2: tras el bloqueo por error posterior sin OSC,
        // un cierre cierto con código 0 posterior resuelve el paso
        // con la misma pantalla (como el fallo OSC de BEG-048).
        let mut g = guide();
        let _ = g.evaluate(&lines(&[PROJ]), &[], 0);
        let err_line = "ls: cannot access 'Cargo.toml': No such file or directory";
        let screen = lines(&[PROJ, "Cargo.toml", err_line]);
        let v = g.evaluate(
            &screen,
            &[started(1, 1), finished(2, 1, Some(0)), indication(3, 2)],
            3,
        );
        assert_eq!(v.step_id, Some("confirm-manifest"), "{v:?}");
        assert_eq!(v.history.len(), 1);
        let v = g.evaluate(&screen, &[started(4, 3), finished(5, 3, Some(0))], 5);
        assert_eq!(v.advanced_from, Some("confirm-manifest"), "{v:?}");
        assert_eq!(v.step_id, Some("confirm-toolchain"));
    }

    #[test]
    fn restored_main_screen_does_not_accredit_current_step() {
        // BEG-087 AC1/AC3: la marca del paso queda ligada a la
        // generación de la pantalla. Volver de una TUI restaura la
        // principal anterior, pero eso no es prueba nueva; solo la
        // evidencia producida en la época vigente tras la marca
        // acredita el paso.
        use crate::screen::Screen;
        let mut screen = Screen::new(40, 6);
        screen.feed_str(&format!("{PROJ}\r\n"));
        let mut g = Guide::new(JOURNEY_LOCATE_PROJECT, Some(PROJ.to_string())).unwrap();
        let snap = screen.snapshot();
        g.prime_at(&snap.lines, 0, ScreenStamp::from_snapshot(&snap));
        // `pwd` fresco acredita la carpeta en la época inicial.
        screen.feed_str(&format!("{PROJ}\r\n"));
        let snap = screen.snapshot();
        let v = g.evaluate_at(
            &snap.lines,
            &[],
            0,
            ScreenFreshness::TRUSTED,
            ScreenStamp::from_snapshot(&snap),
        );
        assert_eq!(v.advanced_from, Some("confirm-folder"), "{v:?}");
        // `ls` en la principal deja `Cargo.toml`, pero nadie lo
        // consulta antes de abrir la TUI.
        screen.feed_str("Cargo.toml\r\n");
        screen.feed_str("\u{1B}[?1049h");
        let snap = screen.snapshot();
        assert!(snap.alt, "la TUI ocupa la alternativa");
        let v = g.evaluate_at(
            &snap.lines,
            &[],
            0,
            ScreenFreshness::TRUSTED,
            ScreenStamp::from_snapshot(&snap),
        );
        assert_eq!(v.step_id, Some("confirm-manifest"), "{v:?}");
        assert_eq!(v.history.len(), 1);
        // Al salir, la principal restaurada trae la línea anterior:
        // no cuenta como prueba nueva del paso.
        screen.feed_str("\u{1B}[?1049l");
        let snap = screen.snapshot();
        assert!(!snap.alt, "vuelta a la principal");
        assert!(
            snap.lines.iter().any(|l| l == "Cargo.toml"),
            "la restaurada conserva la línea: {:?}",
            snap.lines
        );
        let v = g.evaluate_at(
            &snap.lines,
            &[],
            0,
            ScreenFreshness::TRUSTED,
            ScreenStamp::from_snapshot(&snap),
        );
        assert_eq!(v.advanced_from, None, "{v:?}");
        assert_eq!(v.step_id, Some("confirm-manifest"), "{v:?}");
        assert_eq!(v.history.len(), 1);
        // Evidencia nueva en la época vigente sí acredita.
        screen.feed_str("Cargo.toml\r\n");
        let snap = screen.snapshot();
        let v = g.evaluate_at(
            &snap.lines,
            &[],
            0,
            ScreenFreshness::TRUSTED,
            ScreenStamp::from_snapshot(&snap),
        );
        assert_eq!(v.advanced_from, Some("confirm-manifest"), "{v:?}");
        assert_eq!(v.step_id, Some("confirm-toolchain"));
    }

    #[test]
    fn percent_roundtrip_for_expected_dir() {
        for raw in ["/tmp/con espacio/proy", "/tmp/ñandú-%-x", "/tmp/a+b"] {
            assert_eq!(percent_decode(&percent_encode(raw)), raw);
        }
        assert_eq!(percent_decode("/tmp/%41"), "/tmp/A");
        assert_eq!(percent_decode("/tmp/%zz"), "/tmp/%zz");
        assert_eq!(percent_decode("/tmp/%"), "/tmp/%");
    }

    // ---- BEG-131: colaboración sin perder prioridad humana ----

    fn delegate_entry() -> ToolEntry {
        ToolEntry {
            name: "exportar_png".to_string(),
            kind: "imperative".to_string(),
            origin: "https://app.example".to_string(),
            frame: "principal".to_string(),
            description: "Exporta v1".to_string(),
            params: Vec::new(),
            effects: vec!["consequential".to_string()],
            effects_status: "declared".to_string(),
            form_id: String::new(),
            form_name: String::new(),
            form_linked: false,
            identity: "id-131".to_string(),
            generation: 1,
            invalid_reason: None,
        }
    }

    #[test]
    fn beg131_overlay_no_roba_el_foco_ni_toca_la_guia() {
        let g = guide();
        let before = g.view_now("pending", "awaiting_command");
        let snapshot = (
            g.cursor(),
            before.step_index,
            before.status,
            before.hints_on_current,
            before.history.len(),
        );
        // Patrón BEG-056: se anota con el foco observado y el foco
        // observado es el mismo después; la guía ni se entera.
        let ann = g.overlay_annotation("operador-terminal-1", None);
        assert_eq!(ann.step_id, Some("confirm-folder"));
        assert!(ann.text.contains("pwd"), "propuesta anotada: {}", ann.text);
        assert_eq!(ann.observed_focus_owner, "operador-terminal-1");
        assert_eq!(ann.focus_owner_after, "operador-terminal-1");
        assert!(!ann.steals_focus);
        let json = ann.to_json();
        assert!(json.contains("\"stealsFocus\":false"), "{json}");
        assert!(
            json.contains("\"focusOwnerAfter\":\"operador-terminal-1\""),
            "{json}"
        );
        let after = g.view_now("pending", "awaiting_command");
        assert_eq!(
            (
                g.cursor(),
                after.step_index,
                after.status,
                after.hints_on_current,
                after.history.len()
            ),
            snapshot,
            "anotar no evalúa, no avanza y no deja pista"
        );
        // Terminal: sin propuesta que anotar, tampoco roba foco.
        let mut done = guide();
        done.abandon();
        let ann = done.overlay_annotation("otro-dueno", None);
        assert_eq!(ann.step_id, None);
        assert!(ann.text.is_empty());
        assert_eq!(ann.focus_owner_after, "otro-dueno");
        assert!(!ann.steals_focus);
    }

    #[test]
    fn beg131_overlay_declara_cobertura_wayland_sin_fingirla() {
        let g = guide();
        // Sin vigilante: ausencia declarada, nunca «presente».
        let ann = g.overlay_annotation("foco-x", None);
        assert_eq!(ann.wayland_coverage, "absent:wayland_not_checked");
        // Vigilante sin consentimiento (BEG-130): ausencia con motivo.
        let watch = WaylandWatch::new();
        let ann = g.overlay_annotation("foco-x", Some(&watch));
        assert_eq!(ann.wayland_coverage, "absent:no_consent");
        // Solo con grant vigente hay cobertura presente.
        let mut watch = WaylandWatch::new();
        assert!(watch.grant(Seal::new("sesion-1", "ventana-1")));
        let ann = g.overlay_annotation("foco-x", Some(&watch));
        assert_eq!(ann.wayland_coverage, "present");
        watch.revoke("la persona retiro el permiso");
        let ann = g.overlay_annotation("foco-x", Some(&watch));
        assert_eq!(
            ann.wayland_coverage,
            "absent:revoked:la persona retiro el permiso"
        );
    }

    #[test]
    fn beg131_intervencion_humana_cancela_turno_y_delegacion_pendientes() {
        let now = Instant::now();
        let mut g = guide();
        let mut turn = TurnManager::new("dest-1".to_string());
        let granted = turn
            .grant(now, "agente-a", "demo", 7, 7, Some(4242), 30_000)
            .expect("concesión de turno")
            .0;
        let entry = delegate_entry();
        let mut delegate = WebDelegateManager::new();
        let pres = delegate
            .present(&entry, "doc-1", "exportar el formulario")
            .expect("presentación");
        let dtok = delegate
            .grant(&pres, true, 0, now)
            .expect("concesión de delegación");

        let rec = human_intervention(
            HumanGesture::PauseKey,
            &mut g,
            &mut turn,
            &mut delegate,
            now,
        );
        assert!(rec.human_wins);
        assert!(rec.guide_paused, "la guía quedó pausada: {rec:?}");
        assert!(rec.turn_cancelled, "turno pendiente cancelado");
        assert!(!rec.turn_uncertain_preserved);
        assert!(rec.delegate_cancelled, "delegación pendiente cancelada");
        assert!(!rec.delegate_uncertain_preserved);
        let json = rec.to_json();
        assert!(json.contains("\"humanWins\":true"), "{json}");
        assert!(json.contains("\"cancelledBy\":\"human\""), "{json}");
        assert!(json.contains("\"gesture\":\"pause_key\""), "{json}");
        // La guía quedó congelada de verdad.
        assert_eq!(g.view_now("x", "y").status, "paused");
        // El turno revocado no admite efectos nuevos.
        let refused = turn.begin_effect(
            now,
            &granted.token,
            granted.generation,
            "dest-1",
            "demo",
            7,
            1,
            3,
            7,
            Some(4242),
        );
        match refused {
            Err(failure) => assert_eq!(failure.error.reason(), "turn_revoked"),
            Ok(_) => panic!("sin turno revocado no hay efecto"),
        }
        // La delegación revocada no autoriza ningún despacho.
        assert_eq!(
            delegate.authorize(&dtok, Some(&entry), "doc-1", now),
            Err(DelegateError::Revoked)
        );
        assert_eq!(
            delegate.record().and_then(|r| r.outcome),
            Some("revoked"),
            "la cancelación queda en el registro, no en el aire"
        );
        assert_eq!(delegate.record().map(|r| r.executions_authorized), Some(0));
    }

    #[test]
    fn beg131_intervencion_conserva_lo_ya_enviado_como_incierto_declarado() {
        let now = Instant::now();
        let mut g = guide();
        let mut turn = TurnManager::new("dest-1".to_string());
        let granted = turn
            .grant(now, "agente-a", "demo", 7, 7, Some(4242), 30_000)
            .expect("concesión de turno")
            .0;
        let (begun, _) = turn
            .begin_effect(
                now,
                &granted.token,
                granted.generation,
                "dest-1",
                "demo",
                7,
                1,
                3,
                7,
                Some(4242),
            )
            .expect("efecto dentro del turno");
        assert!(matches!(begun, BeginEffect::Proceed { seq: 1 }));
        turn.complete_write(1, true);
        let entry = delegate_entry();
        let mut delegate = WebDelegateManager::new();
        let pres = delegate
            .present(&entry, "doc-1", "exportar el formulario")
            .expect("presentación");
        let dtok = delegate.grant(&pres, true, 0, now).expect("concesión");
        delegate
            .authorize(&dtok, Some(&entry), "doc-1", now)
            .expect("despacho único ya ejecutado");

        let rec = human_intervention(
            HumanGesture::RevokeGesture,
            &mut g,
            &mut turn,
            &mut delegate,
            now,
        );
        assert!(rec.human_wins);
        // Nada nuevo puede salir, pero lo ya enviado/despachado no
        // se presenta como cancelado: queda incierto declarado.
        assert!(rec.turn_cancelled);
        assert!(
            rec.turn_uncertain_preserved,
            "efecto enviado sin reconciliar"
        );
        assert!(!rec.delegate_cancelled, "lo despachado no se deshace");
        assert!(rec.delegate_uncertain_preserved);
        assert_eq!(delegate.record().and_then(|r| r.outcome), Some("uncertain"));
        assert!(
            rec.turn_events.iter().any(|ev| matches!(
                ev,
                TurnEvent::Returned {
                    reason: DeadReason::Revoked,
                    uncertain_seq: Some(1),
                    ..
                }
            )),
            "hechos del turno: {:?}",
            rec.turn_events
        );
        // Y un segundo despacho sigue bloqueado (no hay reenvío).
        assert_eq!(
            delegate.authorize(&dtok, Some(&entry), "doc-1", now),
            Err(DelegateError::UncertainPending)
        );
    }

    #[test]
    fn beg131_canal_fisico_no_se_sustituye_en_silencio_por_mcp() {
        use ChannelDecision::*;
        use ChannelKind::*;
        // Exigido físico y disponible: seleccionado tal cual.
        let d = select_channel(Some(Physical), true, true, false);
        assert_eq!(
            d,
            Selected {
                required: Some(Physical),
                actual: Physical
            }
        );
        assert!(d.counts_as_required() && !d.substituted());
        // Exigido físico, solo MCP, sin permiso de sustitución:
        // denegado con motivo; jamás un «physical» fingido.
        let d = select_channel(Some(Physical), false, true, false);
        assert_eq!(
            d,
            Denied {
                required: Some(Physical),
                reason: "physical_required_mcp_only"
            }
        );
        assert_eq!(d.actual(), None);
        assert!(d
            .to_json()
            .contains("\"denialReason\":\"physical_required_mcp_only\""));
        // Con permiso expreso: sustitución declarada que NO
        // cuenta como canal físico.
        let d = select_channel(Some(Physical), false, true, true);
        assert_eq!(
            d,
            DeclaredSubstitution {
                required: Physical,
                actual: SemanticMcp
            }
        );
        assert!(d.substituted() && !d.counts_as_required());
        let json = d.to_json();
        assert!(json.contains("\"required\":\"physical\""), "{json}");
        assert!(json.contains("\"actual\":\"semantic_mcp\""), "{json}");
        assert!(json.contains("\"countsAsRequired\":false"), "{json}");
        // Sin ningún canal: denegación, tampoco silencio.
        let d = select_channel(Some(Physical), false, false, true);
        assert_eq!(
            d,
            Denied {
                required: Some(Physical),
                reason: "no_channel_available"
            }
        );
        // Exigido semántico MCP y disponible: directo.
        let d = select_channel(Some(SemanticMcp), false, true, false);
        assert_eq!(
            d,
            Selected {
                required: Some(SemanticMcp),
                actual: SemanticMcp
            }
        );
        // Sin exigencia: se declara el canal que se usará.
        let d = select_channel(None, false, true, false);
        assert_eq!(d.required(), None);
        assert_eq!(d.actual(), Some(SemanticMcp));
        assert!(d.counts_as_required());
        assert!(d.to_json().contains("\"required\":null"), "{}", d.to_json());
    }

    #[test]
    fn view_json_escapes_user_supplied_dir() {
        let mut g = Guide::new(
            JOURNEY_LOCATE_PROJECT,
            Some("/tmp/con \"comillas\"".to_string()),
        )
        .unwrap();
        let v = g.evaluate(&lines(&[]), &[], 0);
        let json = v.to_json();
        assert!(json.contains("con \\\"comillas\\\""), "{json}");
        assert!(!json.contains("con \"comillas\""), "{json}");
    }
}
