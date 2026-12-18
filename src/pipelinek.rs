//! Adaptador de lectura de PipelineK (BEG-016): «explicar el resultado
//! de una ejecución real de PipelineK».
//!
//! **La fuente de verdad del resultado es el evento terminal
//! `RunFinished` de la ejecución seguida, filtrado por `runId`** —
//! jamás el código de salida del proceso lector/observador. El
//! contraejemplo que motiva la tarea es real y medido (PipelineK
//! 0.103.0): `pipelinek events <runId> --db <db> --typed --follow`
//! termina con código 0 cuando alcanza el `RunFinished` **aunque el
//! job haya fallado** (`MainEventsCli.runFollow`: «0 if RunFinished
//! was reached»), y lo mismo ocurre con la lectura de una pasada
//! (`events --typed` y `observe --view events` salieron 0 sobre un
//! run con `outcome:"failure"`). Un lector que «terminó bien» solo
//! dice que el lector llegó al final; si el job falló lo dice el
//! evento, no el lector.
//!
//! Formato real contrastado (generado con jobs propios en `/tmp` con
//! el CLI instalado, PipelineK 0.103.0; el repo de PipelineK no se
//! tocó — ver `tests/fixtures/` para las capturas JSONL reales):
//! - Eventos tipados, una línea JSON por evento
//!   (`pipelinek events <runId> --db <db> --typed [--follow]`):
//!   `{"eventId":…,"runId":…,"sequence":N,"kind":…,"occurredAt":…,…}`
//!   con los campos de cada especie en la misma línea. `RunFinished`
//!   lleva `"outcome":"success"|"failure"` (y `diagnostics`);
//!   `StepFailed` lleva `stageIndex`, `stepIndex`, `stepName`,
//!   `stepType`, `failureKind` (cadena, p. ej. `"SCRIPT"`) y
//!   `message`; `StepFinished` lleva su veredicto en `outcome`.
//!   El cursor del verb viaja por stderr como
//!   `evt-cursor-v1:<runId>:<sequence>`.
//! - La proyección **envelope** (sin `--typed`) no lleva `outcome`:
//!   es identidad (`version`, `eventRef…`, `kind`, `sequence`,
//!   `subject`…), así que **no** sirve para explicar el resultado;
//!   este adaptador consume siempre la tipada.
//! - Consola de un paso (`pipelinek console --control-dir <dir>
//!   <runId> <opId> --frames --format jsonl`), una línea JSON por
//!   frame: `{"type":"output","channel":"stdout"|"stderr",
//!   "operation":<opId>,"ordinal":N,"from":F,"to":T,"text":…}`.
//!   `<opId>` es `"<runId>-s<stageIndex>-<stepIndex>"` fuera de ramas
//!   paralelas; en una rama paralela el `opId` publicado viaja en el
//!   propio evento (`StepFailed.opId`), y ese manda.
//!
//! Semántica (AC#1–3):
//! - **AC#1.** El seguimiento filtra por `runId`: los eventos de otro
//!   run se cuentan como ajenos y nunca cierran ni explican este
//!   (un `RunFinished` ajeno no es el terminal de este run). El
//!   resultado se toma del `RunFinished` propio aunque el lector
//!   haya salido con 0 (o aunque el lector muera **después** de
//!   entregar el terminal: el hecho ya leído manda).
//! - **AC#2.** Cursores **independientes** para eventos y consola,
//!   con la semántica de cursor del producto (`since`/`next_cursor`
//!   de BEG-003): el cursor de eventos es la última `sequence`
//!   entregada de este run; el de consola, el último `ordinal`
//!   entregado. Avanzar uno no mueve el otro. El extracto depurado
//!   (sin secuencias de escape ni controles, acotado en líneas y
//!   bytes) del paso fallido **solo** se pide bajo demanda (el
//!   subcomando `excerpt`): ni `explain` ni `follow` leen la consola.
//! - **AC#3.** Si el lector cae (EOF, señal o salida sin terminal)
//!   antes del `RunFinished` propio, el seguimiento queda
//!   **interrumpido** de forma explícita (`state:"interrupted"`,
//!   `outcome:null`), aunque el lector salga con 0. Al reanudar
//!   desde el estado persistido, un evento ya avisado (misma
//!   identidad: `sequence` ≤ cursor de eventos) no dispara un
//!   segundo aviso: la deduplicación es por cursor, no por tiempo.
//!
//! **BEG-051 (paginación de consola).** El verbo `console --frames`
//! sirve una página de frames por llamada: sin `--frame-limit`
//! explícito el productor entrega su primera página (1024 frames,
//! medido con PipelineK 0.103.0: token `out-frame-ord-v1:<ordinal>`
//! por stderr al llenarla) y el error que vive tras ese millar
//! nunca se lee si el lector se queda en la primera pasada. El
//! extracto pide páginas siguientes con `--after-ordinal` desde el
//! último ordinal aceptado **de esa operación** (exclusivo en el
//! productor): el registro 1025 llega una sola vez (un reenvío del
//! límite es `Duplicate` por cursor, no un segundo aviso) y una
//! página completa sin avance declara su motivo en vez de girar
//! en vacío. Los cursores de consola son **por operación**: los
//! frames de otro paso no mueven ni consumen el cursor de este,
//! lleguen en el orden que lleguen.
//!
//! **BEG-076 (reanudación sin perder mensajes).** El cursor de
//! consola persistido solo cubre ordinales **emitidos y contiguos**:
//! recibir un frame ya no lo acredita —el extracto confirma el
//! avance tras escribir su salida (BEG-051 paginaba bien, pero
//! guardaba el cursor de lo leído aunque la página siguiente se
//! cortara o el límite descartara la cola)—. Un hueco en la
//! secuencia detiene el avance en el último contiguo; lo emitido
//! más allá de ese punto queda como repetición incierta declarada
//! (`pending` persistido antes de emitir y campos
//! `uncertain_replay_*` al reanudar), nunca mezclada en silencio.
//! La lectura de líneas acota los bytes **antes** de reservar la
//! línea: lo que supera `MAX_LINE_BYTES` se descarta sin crecer la
//! memoria y se declara malformed.
//!
//! Este módulo es el núcleo puro (parseo mínimo acotado a los campos
//! necesarios, solo std) más el estado persistido y los lanzadores
//! de los verbos de lectura. No relanza jobs del usuario ni escribe
//! en su repo: solo invoca verbos de lectura (`events`, `console`)
//! del binario `pipelinek` indicado, o lee un fichero JSONL dado.
//! La fuente de eventos es `--db` (journal) o `--events-file`;
//! la consola, `--control-dir`. Nada de esto se integra con el
//! correlador de hechos de dominio (BEG-015) vía socket: este
//! adaptador es autónomo como el de Shoulder (BEG-006) y la
//! correspondencia aceptado/confirmado no aplica sin un supervisor
//! de por medio (declarado en su lugar: el código del lector es el
//! «éxito visible» y el `RunFinished` es la confirmación).

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::evidence::json_string;

/// Línea JSONL más larga admitida (un evento o un frame de consola).
/// Por encima se declara malformed sin seguir creciendo la lectura.
pub const MAX_LINE_BYTES: usize = 1024 * 1024;
/// Eventos retenidos como máximo en una lectura de una pasada.
pub const DEFAULT_EVENT_LIMIT: u64 = 10_000;
/// Extracto por defecto bajo demanda: líneas y bytes totales.
pub const DEFAULT_EXCERPT_LINES: usize = 50;
pub const DEFAULT_EXCERPT_BYTES: usize = 8 * 1024;
/// Frames por página al leer la consola de un paso (BEG-051): el
/// tamaño de la primera página del productor, pedido explícito con
/// `--frame-limit` y continuado con `--after-ordinal`.
pub const CONSOLE_PAGE_FRAMES: usize = 1024;

#[derive(Debug)]
pub enum PipelinekError {
    Io(std::io::Error),
    InvalidRunId(String),
    /// El estado persistido es de otro run: su cursor no se aplica aquí.
    StateMismatch {
        stored: String,
        expected: String,
    },
    CorruptState(String),
    /// No se pudo lanzar el lector `pipelinek`.
    Spawn(String),
}

impl fmt::Display for PipelinekError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PipelinekError::Io(e) => write!(f, "error de lectura: {e}"),
            PipelinekError::InvalidRunId(m) => write!(f, "runId no válido: {m}"),
            PipelinekError::StateMismatch { stored, expected } => write!(
                f,
                "el estado guardado es del run {stored}, no de {expected}; \
                 el cursor de un run no se aplica a otro (usa otro --state)"
            ),
            PipelinekError::CorruptState(m) => write!(f, "estado persistido corrupto: {m}"),
            PipelinekError::Spawn(m) => write!(f, "no se pudo lanzar el lector pipelinek: {m}"),
        }
    }
}

impl std::error::Error for PipelinekError {}

impl From<std::io::Error> for PipelinekError {
    fn from(e: std::io::Error) -> Self {
        PipelinekError::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, PipelinekError>;

/// Valida un `runId`: no vacío, sin controles/comillas/barras y con
/// los caracteres que PipelineK usa (`[A-Za-z0-9._-]`).
pub fn validate_run_id(value: &str) -> Result<()> {
    if value.is_empty() || value.len() > 128 {
        return Err(PipelinekError::InvalidRunId(
            "vacío o mayor que 128 caracteres".to_string(),
        ));
    }
    if !value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(PipelinekError::InvalidRunId(format!(
            "caracteres no admitidos: {value:?}"
        )));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Parseo JSON mínimo, acotado a los campos necesarios (solo std).
//
// No es un parser JSON general: recorre el objeto de nivel superior de
// una línea JSONL, captura los campos escalares `clave: valor`
// (cadena con escapes, número, `null` o booleano) y salta cualquier
// estructura anidada (objetos y arrays) sin interpretarla. Es justo
// lo que necesitan estos eventos: `kind`, `runId`, `eventId`,
// `sequence`, `outcome`, índices y textos cortos viven arriba; lo
// demás (`diagnostics`, `cacheKey`, sujetos del envelope) se ignora
// sin perder la línea. Una línea que no sea un objeto JSON legible
// devuelve `None` y el seguimiento la declara malformed.
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum JsonValue {
    Str(String),
    Num(String),
    Null,
    Bool,
    Other,
}

/// Lee una cadena JSON empezando en `bytes[i] == '"'`. Devuelve el
/// texto ya desescapado y la posición tras la comilla de cierre.
/// `\uXXXX` con par subrogado se combina; un subrogado solitario se
/// sustituye por `�` en vez de invalidar la línea entera.
fn read_json_string(bytes: &[u8], mut i: usize) -> Option<(String, usize)> {
    debug_assert_eq!(bytes.get(i), Some(&b'"'));
    i += 1;
    let mut out = String::new();
    while i < bytes.len() {
        match bytes[i] {
            b'"' => return Some((out, i + 1)),
            b'\\' => {
                i += 1;
                match *bytes.get(i)? {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{8}'),
                    b'f' => out.push('\u{c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hi = read_hex4(bytes, i + 1)?;
                        i += 4;
                        if (0xD800..0xDC00).contains(&hi) {
                            // Posible par subrogado: `\uDC00`..`\uDFFF` a continuación.
                            if bytes.get(i + 1) == Some(&b'\\') && bytes.get(i + 2) == Some(&b'u') {
                                if let Some(lo) = read_hex4(bytes, i + 3) {
                                    if (0xDC00..0xE000).contains(&lo) {
                                        let c = 0x10000
                                            + (((hi - 0xD800) as u32) << 10)
                                            + ((lo - 0xDC00) as u32);
                                        out.push(char::from_u32(c).unwrap_or('\u{FFFD}'));
                                        i += 6;
                                    } else {
                                        out.push('\u{FFFD}');
                                    }
                                } else {
                                    out.push('\u{FFFD}');
                                }
                            } else {
                                out.push('\u{FFFD}');
                            }
                        } else if (0xDC00..0xE000).contains(&hi) {
                            out.push('\u{FFFD}');
                        } else {
                            out.push(char::from_u32(hi as u32).unwrap_or('\u{FFFD}'));
                        }
                    }
                    _ => return None,
                }
                i += 1;
            }
            b => {
                // Copia el carácter UTF-8 completo empezando aquí.
                let start = i;
                let width = if b < 0x80 {
                    1
                } else if b >= 0xF0 {
                    4
                } else if b >= 0xE0 {
                    3
                } else {
                    2
                };
                let end = (start + width).min(bytes.len());
                out.push_str(std::str::from_utf8(&bytes[start..end]).ok()?);
                i = end;
            }
        }
    }
    None
}

fn read_hex4(bytes: &[u8], at: usize) -> Option<u16> {
    let slice = bytes.get(at..at + 4)?;
    let text = std::str::from_utf8(slice).ok()?;
    u16::from_str_radix(text, 16).ok()
}

/// Salta un valor JSON compuesto (objeto o array) empezando en
/// `bytes[i]` (`{` o `[`), respetando cadenas. Devuelve la posición
/// tras su cierre.
fn skip_composite(bytes: &[u8], mut i: usize) -> Option<usize> {
    let mut depth: i32 = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i = read_json_string(bytes, i)?.1;
            }
            b'{' | b'[' => {
                depth += 1;
                i += 1;
            }
            b'}' | b']' => {
                depth -= 1;
                i += 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => i += 1,
        }
    }
    None
}

/// Campos escalares del objeto JSON de nivel superior de `line`.
/// `None` si la línea no es un objeto JSON cerrado y legible.
fn top_level_fields(line: &str) -> Option<Vec<(String, JsonValue)>> {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if bytes.get(i) != Some(&b'{') {
        return None;
    }
    i += 1;
    let mut fields = Vec::new();
    loop {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
            i += 1;
        }
        match bytes.get(i) {
            Some(b'}') => return Some(fields),
            Some(b'"') => {}
            _ => return None,
        }
        let (key, next) = read_json_string(bytes, i)?;
        i = next;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if bytes.get(i) != Some(&b':') {
            return None;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let value = match bytes.get(i) {
            Some(b'"') => {
                let (s, next) = read_json_string(bytes, i)?;
                i = next;
                JsonValue::Str(s)
            }
            Some(b'{') | Some(b'[') => {
                i = skip_composite(bytes, i)?;
                JsonValue::Other
            }
            Some(b'n') if line[i..].starts_with("null") => {
                i += 4;
                JsonValue::Null
            }
            Some(b't') if line[i..].starts_with("true") => {
                i += 4;
                JsonValue::Bool
            }
            Some(b'f') if line[i..].starts_with("false") => {
                i += 5;
                JsonValue::Bool
            }
            Some(_) => {
                let start = i;
                while i < bytes.len()
                    && matches!(bytes[i], b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')
                {
                    i += 1;
                }
                if start == i {
                    return None;
                }
                JsonValue::Num(line[start..i].to_string())
            }
            None => return None,
        };
        fields.push((key, value));
    }
}

fn field_str<'a>(fields: &'a [(String, JsonValue)], name: &str) -> Option<&'a str> {
    fields
        .iter()
        .find(|(k, _)| k == name)
        .and_then(|(_, v)| match v {
            JsonValue::Str(s) => Some(s.as_str()),
            _ => None,
        })
}

fn field_u64(fields: &[(String, JsonValue)], name: &str) -> Option<u64> {
    fields
        .iter()
        .find(|(k, _)| k == name)
        .and_then(|(_, v)| match v {
            JsonValue::Num(n) => n.parse().ok(),
            JsonValue::Str(s) => s.parse().ok(),
            _ => None,
        })
}

fn field_i64(fields: &[(String, JsonValue)], name: &str) -> Option<i64> {
    fields
        .iter()
        .find(|(k, _)| k == name)
        .and_then(|(_, v)| match v {
            JsonValue::Num(n) => n.parse().ok(),
            JsonValue::Str(s) => s.parse().ok(),
            _ => None,
        })
}

/// Un evento tipado ya reducido a los campos que este adaptador lee.
/// `None` en el parseo = línea malformed (no un objeto JSON legible).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedEvent {
    pub event_id: Option<String>,
    pub run_id: Option<String>,
    pub sequence: Option<u64>,
    pub kind: Option<String>,
    pub outcome: Option<String>,
    pub stage_index: Option<i64>,
    pub step_index: Option<i64>,
    pub step_name: Option<String>,
    pub step_type: Option<String>,
    pub failure_kind: Option<String>,
    pub message: Option<String>,
    pub op_id: Option<String>,
}

pub fn parse_event_line(line: &str) -> Option<ParsedEvent> {
    if line.len() > MAX_LINE_BYTES {
        return None;
    }
    let fields = top_level_fields(line)?;
    Some(ParsedEvent {
        event_id: field_str(&fields, "eventId").map(str::to_string),
        run_id: field_str(&fields, "runId").map(str::to_string),
        sequence: field_u64(&fields, "sequence"),
        kind: field_str(&fields, "kind").map(str::to_string),
        outcome: field_str(&fields, "outcome").map(str::to_string),
        stage_index: field_i64(&fields, "stageIndex"),
        step_index: field_i64(&fields, "stepIndex"),
        step_name: field_str(&fields, "stepName").map(str::to_string),
        step_type: field_str(&fields, "stepType").map(str::to_string),
        failure_kind: field_str(&fields, "failureKind").map(str::to_string),
        message: field_str(&fields, "message").map(str::to_string),
        op_id: field_str(&fields, "opId").map(str::to_string),
    })
}

/// Resultado de un `RunFinished`, ya normalizado. El token crudo se
/// conserva siempre (`outcome_raw`) para no perder evidencia: un
/// spelling que esta build no nombra es `Other`, nunca éxito.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunOutcome {
    Success,
    Failure,
    Unstable,
    Skipped,
    Aborted,
    Other(String),
}

impl RunOutcome {
    pub fn normalize(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "success" | "succeeded" => RunOutcome::Success,
            "failure" | "failed" => RunOutcome::Failure,
            "unstable" => RunOutcome::Unstable,
            "skipped" => RunOutcome::Skipped,
            "aborted" => RunOutcome::Aborted,
            other => RunOutcome::Other(other.to_string()),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            RunOutcome::Success => "success",
            RunOutcome::Failure => "failure",
            RunOutcome::Unstable => "unstable",
            RunOutcome::Skipped => "skipped",
            RunOutcome::Aborted => "aborted",
            RunOutcome::Other(_) => "other",
        }
    }

    pub fn is_success(&self) -> bool {
        matches!(self, RunOutcome::Success)
    }
}

/// El paso fallido tal como lo declara su `StepFailed`. Identifica el
/// paso para pedir su consola bajo demanda; no decide por sí solo el
/// resultado del run (eso es el `RunFinished`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FailedStep {
    pub stage_index: Option<i64>,
    pub step_index: i64,
    pub step_name: String,
    pub step_type: String,
    pub failure_kind: String,
    pub message: String,
    pub op_id: Option<String>,
}

impl FailedStep {
    /// Identidad de operación que lee la consola: el `opId` publicado
    /// por el evento si lo hay (ramas paralelas); si no, la forma
    /// canónica `"<runId>-s<stage>-<step>"` — que exige conocer la
    /// etapa. Sin etapa ni `opId` devuelve `None`: componer una
    /// etapa inventada leería la consola de otro paso.
    pub fn operation_id(&self, run_id: &str) -> Option<String> {
        if let Some(op) = &self.op_id {
            if !op.is_empty() {
                return Some(op.clone());
            }
        }
        self.stage_index
            .map(|stage| format!("{run_id}-s{stage}-{}", self.step_index))
    }

    fn to_json(&self) -> String {
        let stage = match self.stage_index {
            Some(n) => n.to_string(),
            None => "null".to_string(),
        };
        let op = match &self.op_id {
            Some(op) => json_string(op),
            None => "null".to_string(),
        };
        format!(
            "{{\"stage_index\":{stage},\"step_index\":{},\"step_name\":{},\"step_type\":{},\"failure_kind\":{},\"message\":{},\"op_id\":{op}}}",
            self.step_index,
            json_string(&self.step_name),
            json_string(&self.step_type),
            json_string(&self.failure_kind),
            json_string(&self.message),
        )
    }
}

/// El hecho terminal propio del run seguido.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Terminal {
    pub outcome_raw: String,
    pub outcome: RunOutcome,
    pub sequence: u64,
    pub event_id: Option<String>,
}

/// Qué hizo el seguimiento con una línea de eventos.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Feed {
    /// Evento nuevo de este run: aviso emitido y cursor avanzado.
    New(Box<ParsedEvent>),
    /// Ya estaba tras el cursor (relectura al reanudar): sin aviso.
    Duplicate,
    /// De otro run: contado y apartado, nunca explica este run.
    Foreign,
    /// No legible como evento con cursor (sin JSON, sin `runId` o
    /// sin `sequence`): contado y declarado, nunca un éxito mudo.
    Malformed,
}

/// Foto reversible de los cursores de consola persistidos
/// (BEG-076): el extracto la restaura cuando la lectura se corta
/// o la emisión no se confirma, para no acreditar lo no entregado.
#[derive(Clone, Debug)]
pub struct ConsoleCursorSnapshot {
    cursors: BTreeMap<String, u64>,
    legacy: Option<u64>,
}

/// Seguimiento de **un** run: filtra por `runId`, conserva los dos
/// cursores independientes (eventos por `sequence`, consola por
/// `ordinal`) y solo conoce el resultado del run por su
/// `RunFinished` propio. El código de salida del lector se guarda
/// como dato (`reader_exit`) pero **nunca** decide el resultado:
/// `finish_reader` sin terminal propio es siempre interrupción,
/// salga el lector con 0 o no.
#[derive(Clone, Debug)]
pub struct Tracker {
    run_id: String,
    events_cursor: u64,
    last_event_id: Option<String>,
    /// Cursor de consola **por operación** (BEG-051): los ordinales
    /// de cada paso son independientes; la clave vacía es para
    /// frames sin `operation`. Solo crece con las operaciones del
    /// run seguido (una entrada por paso leído).
    console_cursors: BTreeMap<String, u64>,
    /// Marca de agua de **lectura** por operación de este proceso
    /// (BEG-076): último ordinal aceptado como nuevo, haya hueco o
    /// no. Sirve para deduplicar dentro de la invocación y para
    /// pedir la página siguiente con `--after-ordinal`, pero **no**
    /// se persiste: persistirla acreditaba lo solo leído (corte o
    /// límite de por medio) como si se hubiera emitido.
    console_read_cursors: BTreeMap<String, u64>,
    /// Emisión en curso sin confirmar (BEG-076): rango de ordinales
    /// de una operación ya emitidos (o a punto de emitirse) cuyo
    /// cursor aún no se ha persistido. Se guarda **antes** de
    /// emitir; si el proceso muere o la escritura falla, la
    /// siguiente invocación declara esos ordinales como
    /// repeticiones inciertas en vez de repetirlos en silencio.
    pending_console: Option<(String, u64, u64)>,
    /// Cursor de consola de un estado persistido por la versión
    /// anterior (una sola clave global): se aplica como cursor
    /// inicial de cualquier operación hasta el primer frame
    /// aceptado, que ya guarda su cursor por operación.
    legacy_console_cursor: Option<u64>,
    terminal: Option<Terminal>,
    interrupted: bool,
    reader_exit: Option<i32>,
    notices: u64,
    foreign_events: u64,
    foreign_console_frames: u64,
    malformed_lines: u64,
    extra_terminals: u64,
    failed_step_events: u64,
    failed_step: Option<FailedStep>,
}

impl Tracker {
    pub fn new(run_id: impl Into<String>) -> Self {
        Tracker {
            run_id: run_id.into(),
            events_cursor: 0,
            last_event_id: None,
            console_cursors: BTreeMap::new(),
            console_read_cursors: BTreeMap::new(),
            pending_console: None,
            legacy_console_cursor: None,
            terminal: None,
            interrupted: false,
            reader_exit: None,
            notices: 0,
            foreign_events: 0,
            foreign_console_frames: 0,
            malformed_lines: 0,
            extra_terminals: 0,
            failed_step_events: 0,
            failed_step: None,
        }
    }

    // Superficie para consumidores futuros (p. ej. el servidor MCP de
    // BEG-020): el CLI actual no lo necesita.
    #[allow(dead_code)]
    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    /// Cursor de eventos (AC#2): última `sequence` avisada de este run.
    pub fn events_cursor(&self) -> u64 {
        self.events_cursor
    }

    /// Cursor de consola (AC#2): último `ordinal` entregado. Es
    /// independiente del de eventos y este no lo toca jamás.
    /// Vista heredada de un solo cursor: el de los frames sin
    /// operación, o el único que haya si solo se leyó una
    /// operación; con varias operaciones no hay un solo cursor
    /// honesto y esto devuelve `None` (usar `console_cursor_for`).
    pub fn console_cursor(&self) -> Option<u64> {
        if let Some(v) = self.console_cursors.get("") {
            return Some(*v);
        }
        if self.console_cursors.len() == 1 {
            return self.console_cursors.values().next().copied();
        }
        self.legacy_console_cursor
    }

    /// Cursor de consola de una operación (BEG-051): último
    /// `ordinal` aceptado de ese paso, desde el que la siguiente
    /// página se pide con `--after-ordinal`. Sin cursor propio
    /// aplica el heredado de un estado antiguo, si lo hay.
    pub fn console_cursor_for(&self, operation: &str) -> Option<u64> {
        self.console_cursors
            .get(operation)
            .copied()
            .or(self.legacy_console_cursor)
    }

    /// Marca de agua de lectura de este proceso (BEG-076): el
    /// último ordinal aceptado como nuevo, con hueco si lo hubo.
    /// Es el `--after-ordinal` de la página siguiente dentro de la
    /// misma invocación; nunca la fuente del cursor persistido.
    pub fn console_read_cursor_for(&self, operation: &str) -> Option<u64> {
        self.console_read_cursors
            .get(operation)
            .copied()
            .or_else(|| self.console_cursor_for(operation))
    }

    /// Fija el cursor persistido de una operación (BEG-076): lo
    /// llama el extracto **tras** escribir su salida, con el último
    /// ordinal emitido de forma contigua. Sustituye al heredado.
    pub fn set_console_cursor_for(&mut self, operation: &str, ordinal: u64) {
        self.console_cursors.insert(operation.to_string(), ordinal);
        self.legacy_console_cursor = None;
    }

    /// Foto de los cursores de consola persistidos (BEG-076) para
    /// revertirlos si la lectura se corta o lo emitido no se
    /// confirma: lo no entregado no queda acreditado por lo leído.
    pub fn console_snapshot(&self) -> ConsoleCursorSnapshot {
        ConsoleCursorSnapshot {
            cursors: self.console_cursors.clone(),
            legacy: self.legacy_console_cursor,
        }
    }

    pub fn restore_console_snapshot(&mut self, snapshot: &ConsoleCursorSnapshot) {
        self.console_cursors = snapshot.cursors.clone();
        self.legacy_console_cursor = snapshot.legacy;
    }

    /// Rango de emisión sin confirmar (operación, desde, hasta),
    /// persistido antes de emitir (BEG-076).
    pub fn pending_console(&self) -> Option<(&str, u64, u64)> {
        self.pending_console
            .as_ref()
            .map(|(op, from, to)| (op.as_str(), *from, *to))
    }

    pub fn set_pending_console(&mut self, pending: Option<(String, u64, u64)>) {
        self.pending_console = pending;
    }

    pub fn terminal(&self) -> Option<&Terminal> {
        self.terminal.as_ref()
    }

    #[allow(dead_code)]
    pub fn is_interrupted(&self) -> bool {
        self.interrupted
    }

    pub fn failed_step(&self) -> Option<&FailedStep> {
        self.failed_step.as_ref()
    }

    /// Alimenta una línea JSONL de eventos tipados.
    pub fn feed_line(&mut self, line: &str) -> Feed {
        let event = match parse_event_line(line) {
            Some(e) => e,
            None => {
                self.malformed_lines += 1;
                return Feed::Malformed;
            }
        };
        let Some(run_id) = event.run_id.as_deref() else {
            self.malformed_lines += 1;
            return Feed::Malformed;
        };
        if run_id != self.run_id {
            self.foreign_events += 1;
            return Feed::Foreign;
        }
        let Some(sequence) = event.sequence else {
            self.malformed_lines += 1;
            return Feed::Malformed;
        };
        if sequence <= self.events_cursor {
            // Ya avisado (relectura tras reanudar): sin segundo aviso.
            return Feed::Duplicate;
        }
        self.events_cursor = sequence;
        self.last_event_id = event.event_id.clone();
        self.notices += 1;
        match event.kind.as_deref() {
            Some("RunFinished") => {
                if self.terminal.is_some() {
                    // Un segundo terminal no sobrescribe al primero:
                    // el resultado queda declarado, no reinterpretado.
                    self.extra_terminals += 1;
                } else {
                    let raw = event.outcome.clone().unwrap_or_default();
                    self.terminal = Some(Terminal {
                        outcome: RunOutcome::normalize(&raw),
                        outcome_raw: raw,
                        sequence,
                        event_id: event.event_id.clone(),
                    });
                    self.interrupted = false;
                }
            }
            Some("StepFailed") => {
                self.failed_step_events += 1;
                if self.failed_step.is_none() {
                    self.failed_step = Some(FailedStep {
                        stage_index: event.stage_index,
                        step_index: event.step_index.unwrap_or(-1),
                        step_name: event.step_name.clone().unwrap_or_default(),
                        step_type: event.step_type.clone().unwrap_or_default(),
                        failure_kind: event.failure_kind.clone().unwrap_or_default(),
                        message: event.message.clone().unwrap_or_default(),
                        op_id: event.op_id.clone(),
                    });
                }
            }
            _ => {}
        }
        Feed::New(Box::new(event))
    }

    /// Cierra una lectura: guarda el código del lector como dato y,
    /// si no llegó el `RunFinished` propio, declara la interrupción
    /// (AC#3) — aunque el lector haya salido con 0.
    pub fn finish_reader(&mut self, reader_exit: Option<i32>) {
        self.reader_exit = reader_exit;
        if self.terminal.is_none() {
            self.interrupted = true;
        }
    }

    /// Alimenta un frame de consola. Devuelve el frame solo si es
    /// nuevo respecto al cursor de consola **de su operación**;
    /// jamás toca el de eventos. Los frames de pasos distintos
    /// (en cualquier orden de llegada) no se confunden entre sí.
    #[allow(dead_code)]
    pub fn feed_console_line(&mut self, line: &str) -> ConsoleFeed {
        self.feed_console_line_inner(line, None)
    }

    /// Alimenta un frame de consola de la operación pedida en un
    /// extracto (BEG-051): un frame con `operation` declarada y
    /// distinta es `Foreign` — contado y apartado, sin aceptar,
    /// para que pedir ese otro paso después no lo haya perdido.
    /// Un frame sin `operation` se entiende de la pedida.
    pub fn feed_console_line_for(&mut self, line: &str, operation: &str) -> ConsoleFeed {
        self.feed_console_line_inner(line, Some(operation))
    }

    fn feed_console_line_inner(&mut self, line: &str, expected: Option<&str>) -> ConsoleFeed {
        let Some(frame) = parse_console_line(line) else {
            self.malformed_lines += 1;
            return ConsoleFeed::Malformed;
        };
        if let (Some(want), Some(got)) = (expected, frame.operation.as_deref()) {
            if got != want {
                self.foreign_console_frames += 1;
                return ConsoleFeed::Foreign;
            }
        }
        let key = frame
            .operation
            .clone()
            .or_else(|| expected.map(str::to_string))
            .unwrap_or_default();
        // Deduplicar contra lo ya leído en este proceso y contra
        // lo persistido: un reenvío no se emite dos veces dentro
        // de la misma invocación (BEG-051, BEG-076).
        if let Some(read) = self.console_read_cursor_for(&key) {
            if frame.ordinal <= read {
                return ConsoleFeed::Duplicate;
            }
        }
        // El cursor persistido solo avanza de forma contigua
        // (BEG-076): el primer frame de la secuencia fija la base
        // (origen del flujo o sucesor del cursor cargado); un
        // ordinal más allá del esperado es un hueco — el frame se
        // entrega como nuevo, pero el cursor se detiene en el
        // último contiguo y lo posterior no queda acreditado.
        let expected_next = self.console_read_cursor_for(&key).map(|c| c + 1);
        let contiguous = expected_next.map_or(true, |next| frame.ordinal == next);
        if contiguous {
            self.console_cursors.insert(key.clone(), frame.ordinal);
            // El cursor heredado ya quedó sustituido por el propio
            // de esta operación: no debe aplicarse a las demás.
            self.legacy_console_cursor = None;
        }
        self.console_read_cursors.insert(key, frame.ordinal);
        ConsoleFeed::New(frame)
    }

    /// Explicación del resultado como JSON de una línea. `outcome`
    /// solo sale del `RunFinished` propio (`outcome_source`); sin
    /// terminal es `null` aunque el lector haya salido con 0.
    pub fn explanation(&self, source: &str) -> String {
        let (state, outcome_json, raw_json, term_source) = match &self.terminal {
            Some(t) => (
                "finished",
                format!("\"{}\"", t.outcome.as_str()),
                json_string(&t.outcome_raw),
                "\"RunFinished\"".to_string(),
            ),
            None if self.interrupted => {
                ("interrupted", "null".into(), "null".into(), "null".into())
            }
            None => ("running", "null".into(), "null".into(), "null".into()),
        };
        let reader_exit = match self.reader_exit {
            Some(code) => code.to_string(),
            None => "null".to_string(),
        };
        let console_cursor = match self.console_cursor() {
            Some(n) => n.to_string(),
            None => "null".to_string(),
        };
        let last_event_id = match &self.last_event_id {
            Some(id) => json_string(id),
            None => "null".to_string(),
        };
        let failed_step = match &self.failed_step {
            Some(step) => step.to_json(),
            None => "null".to_string(),
        };
        format!(
            "{{\"run_id\":{},\"state\":\"{state}\",\"outcome\":{outcome_json},\"outcome_raw\":{raw_json},\"outcome_source\":{term_source},\"reader_exit\":{reader_exit},\"source\":{},\"events_cursor\":{},\"console_cursor\":{console_cursor},\"last_event_id\":{last_event_id},\"notices\":{},\"foreign_events\":{},\"foreign_console_frames\":{},\"malformed_lines\":{},\"extra_terminals\":{},\"failed_step_events\":{},\"failed_step\":{failed_step},\"interrupted\":{}}}",
            json_string(&self.run_id),
            json_string(source),
            self.events_cursor,
            self.notices,
            self.foreign_events,
            self.foreign_console_frames,
            self.malformed_lines,
            self.extra_terminals,
            self.failed_step_events,
            self.interrupted,
        )
    }
}

/// Un frame de consola de un paso: texto por canal con su ordinal
/// y su `operation` declarada (la identidad del paso, BEG-051),
/// si el productor la trae.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleFrame {
    pub channel: String,
    pub operation: Option<String>,
    pub ordinal: u64,
    pub text: String,
}

/// Qué hizo el seguimiento con una línea de consola.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConsoleFeed {
    New(ConsoleFrame),
    Duplicate,
    /// De otra operación que la pedida en un extracto: contado y
    /// apartado, sin aceptar (no consume su cursor ni este).
    Foreign,
    Malformed,
}

pub fn parse_console_line(line: &str) -> Option<ConsoleFrame> {
    if line.len() > MAX_LINE_BYTES {
        return None;
    }
    let fields = top_level_fields(line)?;
    Some(ConsoleFrame {
        channel: field_str(&fields, "channel")?.to_string(),
        operation: field_str(&fields, "operation").map(str::to_string),
        ordinal: field_u64(&fields, "ordinal")?,
        text: field_str(&fields, "text")?.to_string(),
    })
}

/// Depura un texto de consola para enseñar un extracto: elimina las
/// secuencias de escape (CSI/OSC y cualquier separador `ESC …`) y
/// los caracteres de control salvo `\n` y `\t`; `\r` desaparece.
/// Es depuración de presentación — no es un escáner de secretos: el
/// extracto puede seguir conteniendo lo que el paso imprimió.
pub fn depurar_texto(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.peek() {
                Some('[') => {
                    chars.next();
                    // Secuencia CSI: hasta la primera letra final (@..~).
                    for c2 in chars.by_ref() {
                        if ('@'..='~').contains(&c2) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    // Secuencia OSC: hasta BEL o ST (ESC \).
                    let mut prev_esc = false;
                    for c2 in chars.by_ref() {
                        if c2 == '\u{7}' || (prev_esc && c2 == '\\') {
                            break;
                        }
                        prev_esc = c2 == '\u{1b}';
                    }
                }
                _ => {
                    // Otro escape de dos caracteres (p. ej. ESC \ o ESC c): fuera.
                    chars.next();
                }
            },
            '\n' | '\t' => out.push(c),
            c if c < ' ' || c == '\u{7f}' => {}
            c => out.push(c),
        }
    }
    out
}

/// Extracto depurado y acotado de unos frames ya nuevos: líneas
/// desde el texto depurado de cada frame, cortado a `max_lines`
/// líneas y `max_bytes` bytes en total. `truncated` declara el corte.
///
/// BEG-076: `first_emitted`/`last_emitted` acotan los ordinales
/// cuyos frames entraron **enteros** en las líneas;
/// `contiguous_until` es el último ordinal de la cadena contigua
/// desde el cursor anterior (el único que el cursor persistido
/// puede acreditar tras emitir). Un frame que no cabe entero no
/// aporta ninguna línea y detiene la inclusión: su ordinal —y los
/// siguientes— quedan para la continuación, no consumidos.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Excerpt {
    pub lines: Vec<String>,
    pub truncated: bool,
    pub frames_seen: u64,
    pub first_emitted: Option<u64>,
    pub last_emitted: Option<u64>,
    pub contiguous_until: Option<u64>,
}

#[allow(dead_code)]
pub fn depurar_extracto(frames: &[ConsoleFrame], max_lines: usize, max_bytes: usize) -> Excerpt {
    let mut builder = ExcerptBuilder::new(max_lines, max_bytes);
    for frame in frames {
        builder.push_frame(frame);
    }
    builder.finish()
}

/// Constructor incremental del extracto (BEG-051, AC#3): aplica los
/// límites de líneas y bytes **durante** la lectura, frame a
/// frame, sin retener los frames entrantes. Lo que no cabe se
/// cuenta como `truncated` y se descarta; `frames_seen` sigue
/// contando todo frame nuevo empujado.
///
/// BEG-076: el frame es la unidad de emisión —si no cabe entero,
/// ninguna de sus líneas entra y la inclusión se detiene ahí—, así
/// que el cursor solo puede acreditar ordinales emitidos enteros y
/// contiguos (`contiguous_until`), nunca la cola descartada por el
/// límite. Con 1.101 líneas y límite 50 el primer extracto emite
/// las 50 primeras y el cursor queda en la 50ª: la siguiente
/// petición continúa donde esta cortó.
pub struct ExcerptBuilder {
    max_lines: usize,
    max_bytes: usize,
    lines: Vec<String>,
    bytes: usize,
    truncated: bool,
    frames_seen: u64,
    stopped: bool,
    first_emitted: Option<u64>,
    last_emitted: Option<u64>,
    contiguous_until: Option<u64>,
    next_expected: Option<u64>,
    chain_open: bool,
}

impl ExcerptBuilder {
    pub fn new(max_lines: usize, max_bytes: usize) -> Self {
        Self::with_expected_first(max_lines, max_bytes, None)
    }

    /// `expected_first`: primer ordinal que mantiene la cadena
    /// contigua (cursor persistido anterior + 1); `None` si aún no
    /// hay cursor — el primer frame emitido fija la base.
    pub fn with_expected_first(
        max_lines: usize,
        max_bytes: usize,
        expected_first: Option<u64>,
    ) -> Self {
        ExcerptBuilder {
            max_lines,
            max_bytes,
            lines: Vec::new(),
            bytes: 0,
            truncated: false,
            frames_seen: 0,
            stopped: false,
            first_emitted: None,
            last_emitted: None,
            contiguous_until: None,
            next_expected: expected_first,
            chain_open: true,
        }
    }

    pub fn push_frame(&mut self, frame: &ConsoleFrame) {
        self.frames_seen += 1;
        if self.stopped {
            return;
        }
        let text = depurar_texto(&frame.text);
        let mut parts: Vec<&str> = text.split('\n').collect();
        // Un texto que acaba en `\n` deja un segmento vacío espurio
        // al partir; no es una línea del paso.
        if text.ends_with('\n') {
            parts.pop();
        }
        let frame_lines: Vec<String> = parts
            .iter()
            .map(|raw| raw.trim_end_matches('\r').to_string())
            .collect();
        let frame_bytes: usize = frame_lines.iter().map(|l| l.len()).sum();
        if self.lines.len() + frame_lines.len() > self.max_lines
            || self.bytes + frame_bytes > self.max_bytes
        {
            // No cabe entero: no aporta líneas y nada posterior se
            // incluye — el cursor no lo acreditará y la
            // continuación lo releerá completo.
            self.truncated = true;
            self.stopped = true;
            return;
        }
        if self.first_emitted.is_none() {
            self.first_emitted = Some(frame.ordinal);
        }
        self.last_emitted = Some(frame.ordinal);
        if self.chain_open
            && self
                .next_expected
                .map_or(true, |next| frame.ordinal == next)
        {
            self.contiguous_until = Some(frame.ordinal);
            self.next_expected = Some(frame.ordinal + 1);
        } else {
            // Hueco respecto al cursor anterior o a lo ya emitido:
            // las líneas salen, pero la cadena acreditada se detiene.
            self.chain_open = false;
        }
        self.bytes += frame_bytes;
        self.lines.extend(frame_lines);
    }

    pub fn finish(self) -> Excerpt {
        Excerpt {
            lines: self.lines,
            truncated: self.truncated,
            frames_seen: self.frames_seen,
            first_emitted: self.first_emitted,
            last_emitted: self.last_emitted,
            contiguous_until: self.contiguous_until,
        }
    }
}

/// Aviso de un evento nuevo (una línea JSON por aviso). Solo se
/// emite para `Feed::New`: un evento reencontrado al reanudar es
/// `Duplicate` y no llega aquí — sin segundo aviso (AC#3).
pub fn notice_json(run_id: &str, event: &ParsedEvent) -> String {
    let outcome = match &event.outcome {
        Some(o) => json_string(o),
        None => "null".to_string(),
    };
    let event_id = match &event.event_id {
        Some(id) => json_string(id),
        None => "null".to_string(),
    };
    format!(
        "{{\"notice\":\"pipelinek_event\",\"run_id\":{},\"sequence\":{},\"event_id\":{event_id},\"kind\":{},\"outcome\":{outcome}}}",
        json_string(run_id),
        event.sequence.unwrap_or(0),
        json_string(event.kind.as_deref().unwrap_or("")),
    )
}

// ---------------------------------------------------------------------------
// Estado persistido (reanudación sin segundo aviso).
//
// Un JSON plano de una línea (`0600`, como el acceso local de
// Shoulder) con los dos cursores y lo ya conocido del run. Al
// reanudar, el tracker arranca con esos cursores: lo que ya está
// tras ellos es `Duplicate`. Un estado de otro run se rechaza
// (su cursor no se aplica aquí) y uno corrupto se declara: nunca
// se «reanuda desde cero en silencio» perdiendo avisos ya dados.
// ---------------------------------------------------------------------------

/// Guarda el estado del tracker en `path` (crea/sobrescribe, `0600`).
pub fn save_state(path: &Path, tracker: &Tracker) -> Result<()> {
    // Vista heredada de un solo cursor (compat con estados de la
    // versión anterior) más un cursor por operación `cc_<i>_*`
    // (BEG-051): al cargar, los `cc_*` mandan si están.
    let console_cursor = match tracker.console_cursor() {
        Some(n) => n.to_string(),
        None => "-1".to_string(),
    };
    let mut cc_fields = String::new();
    for (i, (op, ordinal)) in tracker.console_cursors.iter().enumerate() {
        cc_fields.push_str(&format!(
            ",\"cc_{i}_op\":{},\"cc_{i}_ord\":{ordinal}",
            json_string(op)
        ));
    }
    let outcome_raw = match &tracker.terminal {
        Some(t) => json_string(&t.outcome_raw),
        None => "null".to_string(),
    };
    let (fs_stage, fs_step, fs_name, fs_type, fs_kind, fs_message, fs_op) =
        match &tracker.failed_step {
            Some(s) => (
                s.stage_index
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "null".into()),
                s.step_index.to_string(),
                json_string(&s.step_name),
                json_string(&s.step_type),
                json_string(&s.failure_kind),
                json_string(&s.message),
                match &s.op_id {
                    Some(op) => json_string(op),
                    None => "null".to_string(),
                },
            ),
            None => (
                "null".into(),
                "-1".into(),
                "null".into(),
                "null".into(),
                "null".into(),
                "null".into(),
                "null".into(),
            ),
        };
    let last_event_id = match &tracker.last_event_id {
        Some(id) => json_string(id),
        None => "null".to_string(),
    };
    let (pending_op, pending_from, pending_to) = match &tracker.pending_console {
        Some((op, from, to)) => (json_string(op), from.to_string(), to.to_string()),
        None => ("null".to_string(), "null".to_string(), "null".to_string()),
    };
    let content = format!(
        "{{\"version\":1,\"run_id\":{},\"events_cursor\":{},\"console_cursor\":{console_cursor},\"last_event_id\":{last_event_id},\"outcome_raw\":{outcome_raw},\"fs_stage\":{fs_stage},\"fs_step\":{fs_step},\"fs_name\":{fs_name},\"fs_type\":{fs_type},\"fs_kind\":{fs_kind},\"fs_message\":{fs_message},\"fs_op\":{fs_op},\"pending_op\":{pending_op},\"pending_from\":{pending_from},\"pending_to\":{pending_to}{cc_fields}}}\n",
        json_string(&tracker.run_id),
        tracker.events_cursor,
    );
    fs::write(path, content)?;
    #[cfg(unix)]
    {
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// Carga el tracker desde `path` para `run_id`. Sin fichero:
/// tracker nuevo. De otro run o corrupto: error declarado.
pub fn load_state(path: &Path, run_id: &str) -> Result<Tracker> {
    let content = match fs::read_to_string(path) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Tracker::new(run_id.to_string()))
        }
        Err(e) => return Err(PipelinekError::Io(e)),
    };
    let fields = top_level_fields(content.trim())
        .ok_or_else(|| PipelinekError::CorruptState("no es un objeto JSON".into()))?;
    let stored_run = field_str(&fields, "run_id")
        .ok_or_else(|| PipelinekError::CorruptState("falta run_id".into()))?
        .to_string();
    if stored_run != run_id {
        return Err(PipelinekError::StateMismatch {
            stored: stored_run,
            expected: run_id.to_string(),
        });
    }
    let mut tracker = Tracker::new(run_id.to_string());
    tracker.events_cursor = field_u64(&fields, "events_cursor").unwrap_or(0);
    // Cursores por operación (BEG-051) si el estado los trae; si
    // solo trae el cursor global heredado, queda como respaldo
    // inicial de cualquier operación (ver `legacy_console_cursor`).
    let mut cc_index = 0usize;
    loop {
        let op_key = format!("cc_{cc_index}_op");
        let Some(op) = field_str(&fields, &op_key) else {
            break;
        };
        if let Some(ordinal) = field_u64(&fields, &format!("cc_{cc_index}_ord")) {
            tracker.console_cursors.insert(op.to_string(), ordinal);
        }
        cc_index += 1;
    }
    if tracker.console_cursors.is_empty() {
        tracker.legacy_console_cursor = match field_i64(&fields, "console_cursor") {
            Some(n) if n >= 0 => Some(n as u64),
            _ => None,
        };
    }
    // Emisión sin confirmar de una invocación anterior
    // (BEG-076): sin estos campos (estado antiguo) no hay pending.
    if let (Some(op), Some(from), Some(to)) = (
        field_str(&fields, "pending_op"),
        field_u64(&fields, "pending_from"),
        field_u64(&fields, "pending_to"),
    ) {
        tracker.pending_console = Some((op.to_string(), from, to));
    }
    tracker.last_event_id = field_str(&fields, "last_event_id").map(str::to_string);
    if let Some(raw) = field_str(&fields, "outcome_raw") {
        tracker.terminal = Some(Terminal {
            outcome: RunOutcome::normalize(raw),
            outcome_raw: raw.to_string(),
            sequence: tracker.events_cursor,
            event_id: tracker.last_event_id.clone(),
        });
    }
    let fs_step = field_i64(&fields, "fs_step").unwrap_or(-1);
    if fs_step >= 0 {
        tracker.failed_step = Some(FailedStep {
            stage_index: field_i64(&fields, "fs_stage"),
            step_index: fs_step,
            step_name: field_str(&fields, "fs_name")
                .unwrap_or_default()
                .to_string(),
            step_type: field_str(&fields, "fs_type")
                .unwrap_or_default()
                .to_string(),
            failure_kind: field_str(&fields, "fs_kind")
                .unwrap_or_default()
                .to_string(),
            message: field_str(&fields, "fs_message")
                .unwrap_or_default()
                .to_string(),
            op_id: field_str(&fields, "fs_op").map(str::to_string),
        });
        tracker.failed_step_events = 1;
    }
    Ok(tracker)
}

// ---------------------------------------------------------------------------
// Lanzadores de lectura: verbos de solo lectura del binario pipelinek
// y lectura de fichero JSONL. El código de salida del lector se
// devuelve como dato; quien lo consume decide con el tracker, nunca
// con ese código (ver `Tracker::finish_reader`).
// ---------------------------------------------------------------------------

/// Una línea leída con cota (BEG-076): `oversize` si superaba
/// `MAX_LINE_BYTES` bytes de contenido — en ese caso el texto va
/// vacío y lo demás de la línea se descartó sin reservarla.
#[allow(dead_code)]
struct CappedLine {
    text: String,
    oversize: bool,
}

/// Lee una línea JSONL aplicando la cota **antes** de reservarla:
/// los fragmentos se consumen del búfer por trozos y solo se
/// acumulan hasta `cap` bytes; el resto de una línea excesiva se
/// descarta sin crecer la memoria ni retener la línea entera.
/// Devuelve `None` en EOF sin contenido. El terminador (`\n` y un
/// `\r` previo) no entra en el texto, como `BufRead::lines`.
fn read_line_capped(
    reader: &mut impl std::io::BufRead,
    cap: usize,
) -> std::io::Result<Option<CappedLine>> {
    let mut stored: Vec<u8> = Vec::new();
    let mut oversize = false;
    let mut saw_any = false;
    loop {
        let (consumed, had_newline, eof) = {
            let avail = reader.fill_buf()?;
            if avail.is_empty() {
                if !saw_any {
                    return Ok(None);
                }
                (0, false, true)
            } else {
                saw_any = true;
                let seg_end = avail
                    .iter()
                    .position(|&b| b == b'\n')
                    .unwrap_or(avail.len());
                let nl = seg_end < avail.len();
                if !oversize {
                    if stored.len() + seg_end > cap {
                        oversize = true;
                        stored.clear();
                        stored.shrink_to_fit();
                    } else {
                        stored.extend_from_slice(&avail[..seg_end]);
                    }
                }
                (seg_end + usize::from(nl), nl, false)
            }
        };
        if eof {
            break;
        }
        reader.consume(consumed);
        if had_newline {
            break;
        }
    }
    if oversize {
        return Ok(Some(CappedLine {
            text: String::new(),
            oversize: true,
        }));
    }
    if stored.last() == Some(&b'\r') {
        stored.pop();
    }
    let text = String::from_utf8(stored)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    Ok(Some(CappedLine {
        text,
        oversize: false,
    }))
}

/// Lee todas las líneas de un fichero JSONL (fuente `--events-file`).
/// Cada línea se acota al leerla (BEG-076); una excesiva entra
/// vacía y el tracker la declara malformed, como una no legible.
pub fn read_lines_file(path: &Path) -> Result<Vec<String>> {
    let file = fs::File::open(path)?;
    let mut reader = std::io::BufReader::new(file);
    let mut lines = Vec::new();
    while let Some(line) = read_line_capped(&mut reader, MAX_LINE_BYTES)? {
        lines.push(line.text);
    }
    Ok(lines)
}

/// Ejecuta un verbo de lectura hasta el final y devuelve sus líneas
/// de stdout con su código de salida (`None` si murió por señal).
/// stderr se hereda: las negativas del lector (`evt-refusal-v1:…`,
/// `evt-cursor-v1:…`) quedan visibles y no se disfrazan de datos.
pub fn run_reader(bin: &str, args: &[&str]) -> Result<(Vec<String>, Option<i32>)> {
    let mut child = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| PipelinekError::Spawn(format!("{bin}: {e}")))?;
    let mut lines = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        let mut reader = std::io::BufReader::new(stdout);
        while let Some(line) = read_line_capped(&mut reader, MAX_LINE_BYTES)? {
            lines.push(line.text);
        }
    }
    let status = child.wait()?;
    Ok((lines, status.code()))
}

/// Ejecuta un lector en streaming (`--follow`): entrega cada línea
/// a `on_line` según llega y devuelve el código de salida del lector
/// (`None` si murió por señal). Si el lector muere antes del
/// terminal, `on_line` simplemente deja de recibir: el llamante
/// declara la interrupción con `finish_reader`.
pub fn stream_reader(
    bin: &str,
    args: &[&str],
    mut on_line: impl FnMut(&str),
) -> Result<Option<i32>> {
    let mut child = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| PipelinekError::Spawn(format!("{bin}: {e}")))?;
    if let Some(stdout) = child.stdout.take() {
        let mut reader = std::io::BufReader::new(stdout);
        // Cota antes de reservar (BEG-076): una línea excesiva
        // llega vacía y el tracker la declara malformed.
        while let Some(line) = read_line_capped(&mut reader, MAX_LINE_BYTES)? {
            on_line(&line.text);
        }
    }
    let status = child.wait()?;
    Ok(status.code())
}

/// Ruta por defecto del estado de seguimiento de un run:
/// `$XDG_STATE_HOME/begira/pipelinek-<runId>.json` o
/// `~/.local/state/begira/…` si falta la primera.
pub fn default_state_path(run_id: &str) -> std::path::PathBuf {
    let base = std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/state"))
        })
        .unwrap_or_else(|| std::path::PathBuf::from("/tmp"));
    base.join("begira").join(format!("pipelinek-{run_id}.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Líneas reales capturadas con el CLI instalado (PipelineK
    // 0.103.0) de dos jobs propios en /tmp: uno correcto y otro
    // fallido (ver tests/fixtures/, capturas completas).
    const FINISHED_OK: &str = "{\"eventId\":\"771b155a-7114-48b6-a165-520962d3ce06\",\"runId\":\"468bb9c9-9cac-476d-b065-1ed6c09ecd60\",\"sequence\":9,\"kind\":\"RunFinished\",\"occurredAt\":\"2026-12-17T17:59:30.720528867Z\",\"outcome\":\"success\",\"diagnostics\":[]}";
    const FINISHED_FAILURE: &str = "{\"eventId\":\"426cbe98-7baf-4b4f-8da8-121f0309c8d7\",\"runId\":\"7c3d526b-a8ce-4e23-9032-eff96062fd00\",\"sequence\":9,\"kind\":\"RunFinished\",\"occurredAt\":\"2026-12-17T17:59:40.056441004Z\",\"outcome\":\"failure\",\"diagnostics\":[]}";
    const STEP_FAILED: &str = "{\"eventId\":\"4798516a-a3ca-4d49-afdc-46ef4cb7efb8\",\"runId\":\"7c3d526b-a8ce-4e23-9032-eff96062fd00\",\"sequence\":7,\"kind\":\"StepFailed\",\"occurredAt\":\"2026-12-17T17:59:40.046147094Z\",\"stageIndex\":0,\"stepIndex\":0,\"stepName\":\"work/sh-0\",\"stepType\":\"sh\",\"failureKind\":\"SCRIPT\",\"message\":\"shell exited with code 3\"}";
    const RUN_FAIL: &str = "7c3d526b-a8ce-4e23-9032-eff96062fd00";

    #[test]
    fn terminal_failure_manda_aunque_el_lector_salga_con_cero() {
        let mut t = Tracker::new(RUN_FAIL);
        assert!(matches!(t.feed_line(STEP_FAILED), Feed::New(_)));
        assert!(matches!(t.feed_line(FINISHED_FAILURE), Feed::New(_)));
        // El lector observador terminó con 0 (medido: `events --typed`
        // y `--follow` salen 0 en un run fallido): el resultado no.
        t.finish_reader(Some(0));
        let terminal = t.terminal().expect("hay terminal propio");
        assert_eq!(terminal.outcome, RunOutcome::Failure);
        assert_eq!(terminal.outcome_raw, "failure");
        assert!(!t.is_interrupted());
        let explanation = t.explanation("pipelinek-events-typed");
        assert!(
            explanation.contains("\"state\":\"finished\""),
            "{explanation}"
        );
        assert!(
            explanation.contains("\"outcome\":\"failure\""),
            "{explanation}"
        );
        assert!(explanation.contains("\"reader_exit\":0"), "{explanation}");
        assert!(
            explanation.contains("\"outcome_source\":\"RunFinished\""),
            "{explanation}"
        );
        let step = t.failed_step().expect("paso fallido identificado");
        assert_eq!(step.step_name, "work/sh-0");
        assert_eq!(step.failure_kind, "SCRIPT");
        assert_eq!(
            step.operation_id(RUN_FAIL).as_deref(),
            Some("7c3d526b-a8ce-4e23-9032-eff96062fd00-s0-0")
        );
    }

    #[test]
    fn sin_terminal_lector_en_cero_es_interrumpido() {
        let mut t = Tracker::new(RUN_FAIL);
        assert!(matches!(t.feed_line(STEP_FAILED), Feed::New(_)));
        // EOF sin terminal, con el lector en 0: interrumpido, no éxito.
        t.finish_reader(Some(0));
        assert!(t.is_interrupted());
        assert!(t.terminal().is_none());
        let explanation = t.explanation("pipelinek-events-typed");
        assert!(
            explanation.contains("\"state\":\"interrupted\""),
            "{explanation}"
        );
        assert!(explanation.contains("\"outcome\":null"), "{explanation}");
    }

    #[test]
    fn terminal_ajeno_no_cierra_ni_explica_este_run() {
        let mut t = Tracker::new(RUN_FAIL);
        // El RunFinished del run correcto (success, otro runId) es ajeno.
        assert!(matches!(t.feed_line(FINISHED_OK), Feed::Foreign));
        assert!(t.terminal().is_none());
        t.finish_reader(Some(0));
        assert!(t.is_interrupted(), "sin terminal propio sigue interrumpido");
        let explanation = t.explanation("pipelinek-events-typed");
        assert!(
            explanation.contains("\"foreign_events\":1"),
            "{explanation}"
        );
    }

    #[test]
    fn reanudar_no_repite_avisos() {
        let mut t = Tracker::new(RUN_FAIL);
        assert!(matches!(t.feed_line(STEP_FAILED), Feed::New(_)));
        let cursor = t.events_cursor();
        assert_eq!(cursor, 7);
        // Relectura desde el principio (cursor persistido): el mismo
        // evento es Duplicate, sin segundo aviso.
        assert!(matches!(t.feed_line(STEP_FAILED), Feed::Duplicate));
        assert!(matches!(t.feed_line(FINISHED_FAILURE), Feed::New(_)));
        assert_eq!(t.events_cursor(), 9);
    }

    #[test]
    fn cursores_de_eventos_y_consola_son_independientes() {
        let frame = "{\"type\":\"output\",\"channel\":\"stdout\",\"operation\":\"op\",\"ordinal\":3,\"from\":0,\"to\":5,\"text\":\"hola\\n\"}";
        let mut t = Tracker::new(RUN_FAIL);
        assert!(matches!(t.feed_line(STEP_FAILED), Feed::New(_)));
        assert_eq!(t.events_cursor(), 7);
        assert!(matches!(t.feed_console_line(frame), ConsoleFeed::New(_)));
        assert_eq!(t.console_cursor(), Some(3));
        assert_eq!(
            t.events_cursor(),
            7,
            "la consola no mueve el cursor de eventos"
        );
        assert!(matches!(t.feed_console_line(frame), ConsoleFeed::Duplicate));
        // Y un evento nuevo tampoco mueve el cursor de consola.
        assert!(matches!(t.feed_line(FINISHED_FAILURE), Feed::New(_)));
        assert_eq!(t.console_cursor(), Some(3));
    }

    #[test]
    fn extracto_depurado_y_acotado() {
        let dirty =
            "\u{1b}[31mrojo\u{1b}[0m y \u{1b}]8;;http://x\u{7}enlace\u{1b}]8;;\u{1b}\\ fin\u{1}!";
        assert_eq!(depurar_texto(dirty), "rojo y enlace fin!");
        let frames = vec![
            ConsoleFrame {
                channel: "stdout".into(),
                operation: None,
                ordinal: 0,
                text: "línea uno\nlínea dos\n".into(),
            },
            ConsoleFrame {
                channel: "stderr".into(),
                operation: None,
                ordinal: 1,
                text: "error aquí\n".into(),
            },
        ];
        let excerpt = depurar_extracto(&frames, 50, 8192);
        assert_eq!(excerpt.lines, ["línea uno", "línea dos", "error aquí"]);
        assert!(!excerpt.truncated);
        let cut = depurar_extracto(&frames, 2, 8192);
        assert_eq!(cut.lines.len(), 2);
        assert!(cut.truncated);
    }

    #[test]
    fn estado_persistido_reanuda_cursores_y_rechaza_otro_run() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "begira-pipelinek-test-{}-{nanos}.json",
            std::process::id()
        ));
        let mut t = Tracker::new(RUN_FAIL);
        assert!(matches!(t.feed_line(STEP_FAILED), Feed::New(_)));
        assert!(matches!(
            t.feed_console_line("{\"channel\":\"stdout\",\"ordinal\":4,\"text\":\"x\\n\"}"),
            ConsoleFeed::New(_)
        ));
        t.finish_reader(Some(0));
        save_state(&path, &t).unwrap();
        let resumed = load_state(&path, RUN_FAIL).unwrap();
        assert_eq!(resumed.events_cursor(), 7);
        assert_eq!(resumed.console_cursor(), Some(4));
        assert_eq!(
            resumed.failed_step().map(|s| s.step_name.as_str()),
            Some("work/sh-0")
        );
        assert!(matches!(
            resumed.clone().feed_line(STEP_FAILED),
            Feed::Duplicate
        ));
        match load_state(&path, "otro-run") {
            Err(PipelinekError::StateMismatch { .. }) => {}
            other => panic!("debía rechazar el estado de otro run: {other:?}"),
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn parseo_real_y_malformed_declarado() {
        let parsed = parse_event_line(STEP_FAILED).expect("línea real legible");
        assert_eq!(parsed.kind.as_deref(), Some("StepFailed"));
        assert_eq!(parsed.sequence, Some(7));
        assert_eq!(parsed.failure_kind.as_deref(), Some("SCRIPT"));
        assert!(parse_event_line("no json").is_none());
        let mut t = Tracker::new(RUN_FAIL);
        assert!(matches!(t.feed_line("no json"), Feed::Malformed));
        // Sin sequence no hay cursor: malformed, jamás un aviso.
        let no_seq = "{\"runId\":\"7c3d526b-a8ce-4e23-9032-eff96062fd00\",\"kind\":\"RunFinished\",\"outcome\":\"success\"}";
        assert!(matches!(t.feed_line(no_seq), Feed::Malformed));
        assert!(t.terminal().is_none());
    }

    fn frame_line(operation: &str, ordinal: u64, text: &str) -> String {
        format!(
            "{{\"type\":\"output\",\"channel\":\"stdout\",\"operation\":\"{operation}\",\"ordinal\":{ordinal},\"text\":\"{text}\\n\"}}"
        )
    }

    #[test]
    fn cursores_de_consola_por_operacion_en_orden_inverso() {
        // BEG-051: los pasos llegan en orden inverso (s0-1 antes
        // que s0-0) y cada uno trae sus ordinales desde 0: ningún
        // cursor consume el del otro paso.
        let mut t = Tracker::new(RUN_FAIL);
        for n in 0..=1u64 {
            assert!(matches!(
                t.feed_console_line(&frame_line("op-b", n, "b")),
                ConsoleFeed::New(_)
            ));
        }
        for n in 0..=2u64 {
            assert!(matches!(
                t.feed_console_line(&frame_line("op-a", n, "a")),
                ConsoleFeed::New(_)
            ));
        }
        assert_eq!(t.console_cursor_for("op-b"), Some(1));
        assert_eq!(t.console_cursor_for("op-a"), Some(2));
        // Reenvío del límite de una operación: duplicado solo ahí.
        assert!(matches!(
            t.feed_console_line(&frame_line("op-a", 2, "a")),
            ConsoleFeed::Duplicate
        ));
        assert!(matches!(
            t.feed_console_line(&frame_line("op-b", 2, "b")),
            ConsoleFeed::New(_)
        ));
        assert_eq!(t.console_cursor_for("op-a"), Some(2));
        assert_eq!(t.console_cursor_for("op-b"), Some(2));
    }

    #[test]
    fn extracto_aparta_frames_de_otra_operacion_sin_aceptarlos() {
        // BEG-051: en un extracto, el frame de otro paso es
        // Foreign (no aceptado): pedir ese paso después lo lee
        // entero, porque su cursor no avanzó.
        let mut t = Tracker::new(RUN_FAIL);
        assert!(matches!(
            t.feed_console_line_for(&frame_line("op-b", 0, "b"), "op-a"),
            ConsoleFeed::Foreign
        ));
        assert_eq!(t.console_cursor_for("op-b"), None);
        assert!(matches!(
            t.feed_console_line_for(&frame_line("op-a", 0, "a"), "op-a"),
            ConsoleFeed::New(_)
        ));
        assert!(matches!(
            t.feed_console_line_for(&frame_line("op-b", 0, "b"), "op-b"),
            ConsoleFeed::New(_)
        ));
        let explanation = t.explanation("pipelinek-events-typed");
        assert!(
            explanation.contains("\"foreign_console_frames\":1"),
            "{explanation}"
        );
    }

    #[test]
    fn constructor_de_extracto_respeta_cotas_durante_la_lectura() {
        // BEG-051 AC#3: el constructor aplica límites al construir,
        // sin retener frames: líneas y bytes nunca sobrepasan la
        // cota, el corte se declara y los frames se cuentan todos.
        let mut builder = ExcerptBuilder::new(3, 10);
        for n in 0..20u64 {
            builder.push_frame(&ConsoleFrame {
                channel: "stdout".into(),
                operation: None,
                ordinal: n,
                text: format!("línea-{n}-con-texto\n"),
            });
        }
        let excerpt = builder.finish();
        assert_eq!(excerpt.frames_seen, 20);
        assert!(excerpt.lines.len() <= 3, "{:?}", excerpt.lines);
        let total_bytes: usize = excerpt.lines.iter().map(|l| l.len()).sum();
        assert!(total_bytes <= 10, "{total_bytes}");
        assert!(excerpt.truncated);
    }

    #[test]
    fn estado_persistido_conserva_cursores_por_operacion() {
        // BEG-051: al reanudar, cada paso conserva su propio
        // cursor; uno repasado no repite frames y el otro sigue
        // donde iba.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "begira-pipelinek-ops-{}-{nanos}.json",
            std::process::id()
        ));
        let mut t = Tracker::new(RUN_FAIL);
        assert!(matches!(
            t.feed_console_line(&frame_line("op-b", 5, "b")),
            ConsoleFeed::New(_)
        ));
        assert!(matches!(
            t.feed_console_line(&frame_line("op-a", 9, "a")),
            ConsoleFeed::New(_)
        ));
        save_state(&path, &t).unwrap();
        let resumed = load_state(&path, RUN_FAIL).unwrap();
        assert_eq!(resumed.console_cursor_for("op-b"), Some(5));
        assert_eq!(resumed.console_cursor_for("op-a"), Some(9));
        let mut resumed = resumed;
        assert!(matches!(
            resumed.feed_console_line(&frame_line("op-a", 9, "a")),
            ConsoleFeed::Duplicate
        ));
        assert!(matches!(
            resumed.feed_console_line(&frame_line("op-b", 6, "b")),
            ConsoleFeed::New(_)
        ));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn estado_antiguo_solo_global_sigue_siendo_cursor_inicial() {
        // BEG-051: un estado de la versión anterior trae un único
        // `console_cursor`: se honra como cursor inicial y el
        // primer frame aceptado ya guarda el suyo por operación.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "begira-pipelinek-legacy-{}-{nanos}.json",
            std::process::id()
        ));
        std::fs::write(
            &path,
            format!(
                "{{\"version\":1,\"run_id\":\"{RUN_FAIL}\",\"events_cursor\":0,\"console_cursor\":4,\"last_event_id\":null,\"outcome_raw\":null,\"fs_stage\":null,\"fs_step\":-1,\"fs_name\":null,\"fs_type\":null,\"fs_kind\":null,\"fs_message\":null,\"fs_op\":null}}\n"
            ),
        )
        .unwrap();
        let mut t = load_state(&path, RUN_FAIL).unwrap();
        assert_eq!(t.console_cursor_for("op-a"), Some(4));
        assert!(matches!(
            t.feed_console_line(&frame_line("op-a", 4, "a")),
            ConsoleFeed::Duplicate
        ));
        assert!(matches!(
            t.feed_console_line(&frame_line("op-a", 5, "a")),
            ConsoleFeed::New(_)
        ));
        assert_eq!(t.console_cursor_for("op-a"), Some(5));
        assert_eq!(
            t.console_cursor_for("op-b"),
            None,
            "el cursor heredado no se aplica a otros pasos tras aceptar"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn cursor_con_hueco_no_avanza_sobre_el_hueco() {
        // BEG-076 AC#1: ordinales 0, 1, 3 — el 2 falta. El frame 3
        // se entrega como nuevo, pero el cursor persistido se
        // detiene en el último contiguo (1), nunca salta el hueco.
        let mut t = Tracker::new(RUN_FAIL);
        for n in [0u64, 1, 3] {
            assert!(matches!(
                t.feed_console_line(&frame_line("op-a", n, "a")),
                ConsoleFeed::New(_)
            ));
        }
        assert_eq!(t.console_cursor_for("op-a"), Some(1));
        // La marca de lectura sí recuerda el 3 en este proceso:
        // la paginación no lo pide de nuevo en esta invocación.
        assert_eq!(t.console_read_cursor_for("op-a"), Some(3));
    }

    #[test]
    fn constructor_frame_que_no_cabe_no_aporta_ni_acredita() {
        // BEG-076 AC#2: el frame es la unidad de emisión. Con
        // límite de 2 líneas, el frame de 2 líneas entra entero y
        // el siguiente no aporta ninguna; el acreditado es el
        // último contiguo emitido (0), no lo leído.
        let mut builder = ExcerptBuilder::with_expected_first(2, 8192, Some(0));
        builder.push_frame(&ConsoleFrame {
            channel: "stdout".into(),
            operation: None,
            ordinal: 0,
            text: "línea uno\nlínea dos\n".into(),
        });
        builder.push_frame(&ConsoleFrame {
            channel: "stdout".into(),
            operation: None,
            ordinal: 1,
            text: "error aquí\n".into(),
        });
        let excerpt = builder.finish();
        assert_eq!(excerpt.lines, ["línea uno", "línea dos"]);
        assert!(excerpt.truncated);
        assert_eq!(excerpt.first_emitted, Some(0));
        assert_eq!(excerpt.last_emitted, Some(0));
        assert_eq!(
            excerpt.contiguous_until,
            Some(0),
            "solo se acredita el contiguo emitido entero"
        );
    }

    #[test]
    fn constructor_hueco_desde_el_cursor_no_acredita_nada() {
        // BEG-076 AC#1/3: con cursor persistido en 4, el productor
        // salta al 7. Las líneas salen, pero nada contiguo se
        // acredita: la reanudación pedirá desde el 4 y esos
        // ordinales quedarán como pending/repetición incierta.
        let mut builder = ExcerptBuilder::with_expected_first(50, 8192, Some(5));
        for n in [7u64, 8] {
            builder.push_frame(&ConsoleFrame {
                channel: "stdout".into(),
                operation: None,
                ordinal: n,
                text: format!("línea-{n}\n"),
            });
        }
        let excerpt = builder.finish();
        assert_eq!(excerpt.lines.len(), 2);
        assert_eq!(excerpt.first_emitted, Some(7));
        assert_eq!(excerpt.last_emitted, Some(8));
        assert_eq!(excerpt.contiguous_until, None);
    }

    #[test]
    fn lectura_acotada_descarta_la_excesiva_sin_reservarla() {
        // BEG-076 AC#2: la cota se aplica antes de reservar la
        // línea. Una línea de 5_000 bytes con cap 64 se declara
        // oversize sin acumularla, y la siguiente se lee bien.
        use std::io::BufRead;
        let mut data = Vec::new();
        data.extend_from_slice(b"ok\n");
        data.extend(std::iter::repeat(b'x').take(5_000));
        data.extend_from_slice(b"\nbuena");
        let mut reader = std::io::BufReader::new(std::io::Cursor::new(data));
        let first = read_line_capped(&mut reader, 64).unwrap().unwrap();
        assert_eq!(first.text, "ok");
        assert!(!first.oversize);
        let huge = read_line_capped(&mut reader, 64).unwrap().unwrap();
        assert!(huge.oversize);
        assert_eq!(huge.text, "", "lo excesivo no se retiene");
        let last = read_line_capped(&mut reader, 64).unwrap().unwrap();
        assert_eq!(last.text, "buena");
        assert!(read_line_capped(&mut reader, 64).unwrap().is_none());
    }

    #[test]
    fn pending_persistido_se_reanuda_y_el_antiguo_no_lo_trae() {
        // BEG-076 AC#3: el rango emitido sin confirmar sobrevive
        // al reinicio para declararse repetición incierta; un
        // estado de la versión anterior carga sin pending.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "begira-pipelinek-pending-{}-{nanos}.json",
            std::process::id()
        ));
        let mut t = Tracker::new(RUN_FAIL);
        t.set_console_cursor_for("op-a", 49);
        t.set_pending_console(Some(("op-a".to_string(), 0, 49)));
        save_state(&path, &t).unwrap();
        let resumed = load_state(&path, RUN_FAIL).unwrap();
        assert_eq!(resumed.pending_console(), Some(("op-a", 0, 49)));
        assert_eq!(resumed.console_cursor_for("op-a"), Some(49));

        std::fs::write(
            &path,
            format!(
                "{{\"version\":1,\"run_id\":\"{RUN_FAIL}\",\"events_cursor\":0,\"console_cursor\":-1,\"last_event_id\":null,\"outcome_raw\":null,\"fs_stage\":null,\"fs_step\":-1,\"fs_name\":null,\"fs_type\":null,\"fs_kind\":null,\"fs_message\":null,\"fs_op\":null}}\n"
            ),
        )
        .unwrap();
        let antiguo = load_state(&path, RUN_FAIL).unwrap();
        assert_eq!(antiguo.pending_console(), None);
        let _ = std::fs::remove_file(&path);
    }
}
