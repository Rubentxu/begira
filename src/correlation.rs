//! Adaptador de hechos de dominio y correlación (BEG-015):
//! «distinguir trabajo aceptado de trabajo confirmado».
//!
//! Un aviso visible de éxito con HTTP 202 puede preceder a un rechazo
//! asíncrono. Este módulo reconoce esa situación **sin inferir nada
//! por tiempo transcurrido**: ningún veredicto nace de un reloj, solo
//! de hechos recibidos, correlacionados por `(instancia, operación)`.
//!
//! Modelo:
//! - Un **productor externo** (proceso separado; ver
//!   [`run_external_producer`], subcomando `begira ext-producer`)
//!   declara primero sus **capacidades** ([`ProducerCapabilities`]:
//!   qué clases de hechos puede emitir) y después emite hechos
//!   [`DomainKind`]: `accepted` (un 202: trabajo admitido, resultado
//!   pendiente), `confirmed` o `rejected`, cada uno con instancia
//!   ([`InstanceId`] de BEG-005) e identificador de operación
//!   ([`OperationId`]).
//! - El **correlador** ([`Correlator`], el evaluador) consume esos
//!   hechos por el socket Unix del supervisor (rutas aditivas
//!   `/domain/capabilities`, `/domain/facts`, `/domain/operations`;
//!   sin bus distribuido ni SDK impuesto al producto observado) y
//!   deriva el estado de cada operación solo del **conjunto** de
//!   hechos atribuidos a su clave, no del orden en que llegaron ni
//!   de cuándo llegaron:
//!   - solo `accepted` → [`OperationState::Pending`] (un 202 aislado
//!     se queda pendiente para siempre hasta que llegue otro hecho);
//!   - `accepted`/`confirmed` sin `rejected` → `Confirmed` si hay
//!     confirmación;
//!   - `rejected` sin confirmación ni aceptación previa visible →
//!     `Rejected`;
//!   - **en conflicto**: «éxito visible» (hubo `accepted`, un 202 que
//!     el usuario pudo ver como éxito) seguido de `rejected`, o las
//!     dos terminaciones (`confirmed` y `rejected`) de la misma
//!     solicitud. El conflicto es explícito
//!     (`conflict_reasons`): ninguna terminación sobrescribe a la
//!     otra en silencio; todos los hechos se conservan.
//! - Los hechos **sin identificadores** (o con identificadores
//!   inválidos) no se atribuyen a ninguna operación: se conservan
//!   verbatim en la lista de **sin atribuir** con su motivo
//!   ([`UnattributedReason`]), sin inventar una causa ajena. Lo mismo
//!   vale para datos tardíos o simultáneos: se atribuyen solo por
//!   sus propios identificadores; misma operación en otra instancia
//!   es otra operación.
//! - Un hecho fuera de las capacidades declaradas por su instancia
//!   se atribuye igualmente por sus identificadores (no se pierde),
//!   pero queda registrado como **violación** explícita
//!   (`undeclared_capability`) en la instantánea.
//! - Todo hecho recibido se anota además en la ventana de evidencia
//!   de BEG-005 (`Source::Domain`, actor `Unknown`: el productor es
//!   externo y Begira no conoce a la persona tras él), reutilizando
//!   su identidad `(instancia, época, secuencia)` y sus huecos
//!   explícitos en vez de duplicarlos. El correlador conserva su
//!   propio orden de llegada (`arrival`) solo para listar los hechos
//!   de una operación tal como llegaron.
//!
//! Límites declarados: la correlación vive en memoria mientras viva
//! el supervisor (como la ventana de evidencia; nada toca disco) y
//! retiene con cotas (`MAX_*` abajo); los descartes se cuentan en
//! `dropped_*`. El detalle por operación rota al llenar su cota,
//! pero la rotación nunca expulsa el último hecho retenido de una
//! clase ya vista (BEG-040): el conjunto de clases retenido es
//! siempre el conjunto recibido, así que el veredicto y sus
//! razones no dependen de cuántos hechos hayan rotado. Los
//! identificadores viajan en la query sin percent-decoding, como
//! el resto del protocolo: no deben contener `&` (el productor de
//! prueba los restringe a `[A-Za-z0-9._-]`).
//! - **Procedencia MCP (BEG-061)**: un hecho reenviado por el
//!   cliente de BEG-021 puede declarar su emisor completo
//!   (`src_server`/`src_name`/`src_version`), el recurso
//!   (`src_resource`) y el motivo autorizado (`src_motive`/
//!   `src_code`), percent-encoded ([`McpProvenance`]). La
//!   procedencia viaja con cada hecho retenido, así que la
//!   consulta de sesión la conserva tras cerrarse el cliente
//!   efímero y distingue a dos productores con el mismo id
//!   local. Sin emisor inequívoco
//!   (`src_outcome=ambiguous|mismatch`) el hecho queda sin
//!   atribuir, declarado, y jamás conserva el motivo ajeno.
//! - **Identidad completa o rechazo explícito (BEG-083)**: los
//!   campos que identifican al emisor/recurso (`src_server`,
//!   `src_name`, `src_version`, `src_resource`) nunca se truncan:
//!   si exceden su cota (`MAX_SRC_*`) el hecho queda sin atribuir
//!   por emisor ambiguo, sin procedencia abreviada ni motivo. Así
//!   dos productores que solo difieren tras el prefijo retenido
//!   no se confunden jamás. Solo `src_motive`/`src_code` se
//!   truncan al ingerir, porque depuran una referencia y no
//!   identifican a nadie.
//! - **Continuidad tras expulsión (BEG-083)**: al expulsar una
//!   operación por la cota `MAX_OPERATIONS` se conserva una
//!   huella acotada de su clave (u128, anillo FIFO de
//!   `MAX_EVICTED_FINGERPRINTS`). Si la clave reaparece, consume
//!   su huella y su vista nace con `history_incomplete=true`
//!   (persistente en esa encarnación): faltan hechos anteriores
//!   y no se finge una historia nueva completa. Las huellas que
//!   a su vez rotan se cuentan en `dropped_evicted_fingerprints`;
//!   la ventana de detección es esa cota, sin memoria ilimitada.

// La superficie completa (productor y correlador) la ejercitan
// `serve`, el subcomando `ext-producer` y los tests; parte de ella
// solo la consumen los tests. Se acota el silencio a este módulo,
// como en `evidence`.
#![allow(dead_code)]

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::io::BufRead;
use std::path::Path;

use crate::evidence::{json_string, InstanceId};
use crate::protocol::query_value;

/// Longitud máxima de un identificador de operación (bytes).
const MAX_OPERATION_LEN: usize = 64;

/// Clase de hecho de dominio que emite un productor externo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DomainKind {
    /// HTTP 202: trabajo admitido; resultado pendiente. Es el
    /// «éxito visible» que puede contradecir un rechazo posterior.
    Accepted,
    /// Terminación en éxito de la operación.
    Confirmed,
    /// Terminación en rechazo de la operación.
    Rejected,
}

impl DomainKind {
    pub fn as_str(self) -> &'static str {
        match self {
            DomainKind::Accepted => "accepted",
            DomainKind::Confirmed => "confirmed",
            DomainKind::Rejected => "rejected",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "accepted" => Some(DomainKind::Accepted),
            "confirmed" => Some(DomainKind::Confirmed),
            "rejected" => Some(DomainKind::Rejected),
            _ => None,
        }
    }

    /// Campo de capacidades que gobierna esta clase de hecho.
    fn declared_by(self, caps: &ProducerCapabilities) -> bool {
        match self {
            DomainKind::Accepted => caps.acceptance,
            DomainKind::Confirmed => caps.confirmation,
            DomainKind::Rejected => caps.rejection,
        }
    }
}

/// Capacidades que un productor declara antes de emitir: qué clases
/// de hechos puede producir. Declarar de menos y emitir igual no
/// pierde el hecho: queda como violación explícita.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProducerCapabilities {
    pub acceptance: bool,
    pub confirmation: bool,
    pub rejection: bool,
}

impl ProducerCapabilities {
    pub fn allows(self, kind: DomainKind) -> bool {
        kind.declared_by(&self)
    }

    pub fn to_json(self) -> String {
        format!(
            "{{\"acceptance\":{},\"confirmation\":{},\"rejection\":{}}}",
            self.acceptance, self.confirmation, self.rejection
        )
    }
}

/// Identifica una operación dentro de una instancia. Valida igual
/// que [`InstanceId`]: sin controles, comillas ni barras invertidas.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct OperationId(String);

impl OperationId {
    pub fn new(value: &str) -> Result<Self, CorrelationError> {
        if value.is_empty()
            || value.len() > MAX_OPERATION_LEN
            || value
                .chars()
                .any(|c| c < ' ' || c == '\u{7f}' || c == '"' || c == '\\')
        {
            return Err(CorrelationError::InvalidOperation);
        }
        Ok(Self(value.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for OperationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Errores del adaptador. Un hecho rechazado en validación no altera
/// el estado; uno sin identificadores válidos se conserva sin
/// atribuir en vez de rechazarse (ver [`UnattributedReason`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CorrelationError {
    InvalidOperation,
    InvalidInstance,
}

impl fmt::Display for CorrelationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CorrelationError::InvalidOperation => {
                write!(f, "identificador de operación inválido")
            }
            CorrelationError::InvalidInstance => {
                write!(f, "identificador de instancia inválido")
            }
        }
    }
}

impl std::error::Error for CorrelationError {}

/// Estado derivado de una operación. Es función pura del conjunto
/// de clases de hechos atribuidos a `(instancia, operación)`:
/// mover el orden de llegada o esperar más tiempo no lo cambia;
/// solo un hecho nuevo puede moverlo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationState {
    /// Solo aceptación (202): admitido, sin terminación recibida.
    Pending,
    /// Hay confirmación y ningún rechazo.
    Confirmed,
    /// Hay rechazo sin confirmación y sin aceptación visible previa.
    Rejected,
    /// Contradicción explícita entre hechos de la misma operación
    /// (ver `conflict_reasons` en [`OperationView`]).
    Conflict,
}

impl OperationState {
    pub fn as_str(self) -> &'static str {
        match self {
            OperationState::Pending => "pending",
            OperationState::Confirmed => "confirmed",
            OperationState::Rejected => "rejected",
            OperationState::Conflict => "conflict",
        }
    }
}

/// Motivo por el que un hecho no se atribuye a ninguna operación.
/// El hecho se conserva igualmente, con los identificadores tal
/// como llegaron (crudos), y jamás se le asigna una operación ajena.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnattributedReason {
    /// Falta `instance`: sin instancia no hay clave de correlación.
    MissingInstance,
    /// Falta `operation`: la instancia sola no identifica trabajo.
    MissingOperation,
    /// `instance` presente pero inválido.
    InvalidInstance,
    /// `operation` presente pero inválido.
    InvalidOperation,
    /// Sin emisor/recurso inequívoco (BEG-061): respuesta MCP
    /// ambigua o procedencia declarada incompleta. El hecho se
    /// conserva sin asociar a ninguna operación.
    AmbiguousEmitter,
    /// La respuesta MCP discrepa de lo seleccionado (BEG-061):
    /// instancia, objeto, operación o identidad verificada no
    /// coinciden. Sin asociar, con la procedencia depurada.
    ProvenanceMismatch,
}

impl UnattributedReason {
    pub fn as_str(self) -> &'static str {
        match self {
            UnattributedReason::MissingInstance => "missing_instance",
            UnattributedReason::MissingOperation => "missing_operation",
            UnattributedReason::InvalidInstance => "invalid_instance",
            UnattributedReason::InvalidOperation => "invalid_operation",
            UnattributedReason::AmbiguousEmitter => "ambiguous_emitter",
            UnattributedReason::ProvenanceMismatch => "provenance_mismatch",
        }
    }
}

/// Procedencia depurada de un hecho importado por MCP (BEG-061):
/// referencia al emisor completo (id local + identidad
/// verificada `serverInfo`), al recurso leído y al motivo
/// autorizado del payload filtrado. Sin secretos ni cargas
/// ajenas: los campos de identidad llegan completos o no llegan
/// (BEG-083: exceder `MAX_SRC_*` rechaza la procedencia), los de
/// referencia (`motive`/`code`) llegan truncados y solo se
/// conservan en hechos atribuidos. Dos productores con el mismo
/// id local se distinguen por el emisor completo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpProvenance {
    pub server_id: String,
    pub server_name: Option<String>,
    pub server_version: Option<String>,
    pub resource_uri: Option<String>,
    pub motive: Option<String>,
    pub code: Option<String>,
}

impl McpProvenance {
    pub fn to_json(&self) -> String {
        fn opt(v: &Option<String>) -> String {
            v.as_deref()
                .map(json_string)
                .unwrap_or_else(|| "null".to_string())
        }
        format!(
            "{{\"server_id\":{},\"server_name\":{},\"server_version\":{},\"resource_uri\":{},\"motive\":{},\"code\":{}}}",
            json_string(&self.server_id),
            opt(&self.server_name),
            opt(&self.server_version),
            opt(&self.resource_uri),
            opt(&self.motive),
            opt(&self.code),
        )
    }
}

/// Un hecho tal como quedó conservado dentro de una operación:
/// su clase, su número de llegada al correlador y, solo si llegó
/// por MCP con procedencia declarada (BEG-061), su emisor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DomainFactRecord {
    pub kind: DomainKind,
    pub arrival: u64,
    pub provenance: Option<McpProvenance>,
}

/// Vista de una operación con su estado derivado y sus hechos
/// retenidos (acotados por `MAX_FACTS_PER_OPERATION`; ver la nota
/// de rotación en el módulo: el veredicto no rota con el detalle).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationView {
    pub instance: InstanceId,
    pub operation: OperationId,
    pub state: OperationState,
    /// Contradicciones presentes, en orden estable:
    /// `confirmation_and_rejection` (las dos terminaciones de la
    /// misma solicitud) y/o `visible_acceptance_and_rejection`
    /// (el 202 visible contradicho por un rechazo). Vacío fuera de
    /// [`OperationState::Conflict`].
    pub conflict_reasons: Vec<&'static str>,
    /// `true` si esta encarnación reapareció tras ser expulsada
    /// por la cota de operaciones (BEG-083): los hechos retenidos
    /// son solo los posteriores a la expulsión y el estado puede
    /// carecer de clases ya vistas antes. Falso en una clave
    /// nueva o nunca expulsada dentro de la ventana de huellas.
    pub history_incomplete: bool,
    pub facts: Vec<DomainFactRecord>,
}

impl OperationView {
    pub fn has_acceptance(&self) -> bool {
        self.facts.iter().any(|f| f.kind == DomainKind::Accepted)
    }

    pub fn has_confirmation(&self) -> bool {
        self.facts.iter().any(|f| f.kind == DomainKind::Confirmed)
    }

    pub fn has_rejection(&self) -> bool {
        self.facts.iter().any(|f| f.kind == DomainKind::Rejected)
    }

    pub fn to_json(&self) -> String {
        let reasons = self
            .conflict_reasons
            .iter()
            .map(|r| json_string(r))
            .collect::<Vec<_>>()
            .join(",");
        let facts = self
            .facts
            .iter()
            .map(|f| {
                let mut fact = format!(
                    "{{\"kind\":{},\"arrival\":{}",
                    json_string(f.kind.as_str()),
                    f.arrival
                );
                if let Some(p) = &f.provenance {
                    fact.push_str(&format!(",\"provenance\":{}", p.to_json()));
                }
                fact.push('}');
                fact
            })
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"instance\":{},\"operation\":{},\"state\":{},\"conflict_reasons\":[{}],\"has_acceptance\":{},\"has_confirmation\":{},\"has_rejection\":{},\"history_incomplete\":{},\"facts\":[{}]}}",
            json_string(self.instance.as_str()),
            json_string(self.operation.as_str()),
            json_string(self.state.as_str()),
            reasons,
            self.has_acceptance(),
            self.has_confirmation(),
            self.has_rejection(),
            self.history_incomplete,
            facts,
        )
    }
}

/// Deriva (estado, motivos de conflicto) del conjunto de clases.
fn derive_state<'a>(kinds: impl Iterator<Item = &'a DomainKind>) -> (OperationState, Vec<&'static str>) {
    let (mut acc, mut conf, mut rej) = (false, false, false);
    for kind in kinds {
        match kind {
            DomainKind::Accepted => acc = true,
            DomainKind::Confirmed => conf = true,
            DomainKind::Rejected => rej = true,
        }
    }
    let mut reasons = Vec::new();
    if conf && rej {
        reasons.push("confirmation_and_rejection");
    }
    if acc && rej {
        reasons.push("visible_acceptance_and_rejection");
    }
    let state = if !reasons.is_empty() {
        OperationState::Conflict
    } else if conf {
        OperationState::Confirmed
    } else if rej {
        OperationState::Rejected
    } else {
        // Sin terminaciones: solo aceptación (la vista nunca se
        // construye sin hechos). Pendiente por hechos, no por reloj.
        OperationState::Pending
    };
    (state, reasons)
}

/// Hecho conservado sin atribuir: clase (`None` solo en
/// declaraciones MCP sin clase legible, BEG-061), identificadores
/// crudos tal como llegaron (`None` = ausente en la petición),
/// motivo y, si el emisor era inequívoco, su procedencia
/// depurada sin motivo ajeno.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnattributedFact {
    pub kind: Option<DomainKind>,
    pub instance_raw: Option<String>,
    pub operation_raw: Option<String>,
    pub reason: UnattributedReason,
    pub arrival: u64,
    pub provenance: Option<McpProvenance>,
}

impl UnattributedFact {
    pub fn to_json(&self) -> String {
        let kind = self
            .kind
            .map(|k| json_string(k.as_str()))
            .unwrap_or_else(|| "null".to_string());
        let instance = self
            .instance_raw
            .as_deref()
            .map(json_string)
            .unwrap_or_else(|| "null".to_string());
        let operation = self
            .operation_raw
            .as_deref()
            .map(json_string)
            .unwrap_or_else(|| "null".to_string());
        let mut json = format!(
            "{{\"kind\":{},\"instance\":{},\"operation\":{},\"reason\":{},\"arrival\":{}",
            kind,
            instance,
            operation,
            json_string(self.reason.as_str()),
            self.arrival,
        );
        if let Some(p) = &self.provenance {
            json.push_str(&format!(",\"provenance\":{}", p.to_json()));
        }
        json.push('}');
        json
    }
}

/// Hecho emitido fuera de las capacidades declaradas por su
/// instancia. El hecho sigue atribuido por sus identificadores; la
/// violación es el registro explícito del exceso.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapabilityViolation {
    pub instance: InstanceId,
    pub kind: DomainKind,
    pub arrival: u64,
}

impl CapabilityViolation {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"instance\":{},\"kind\":{},\"arrival\":{},\"reason\":\"undeclared_capability\"}}",
            json_string(self.instance.as_str()),
            json_string(self.kind.as_str()),
            self.arrival,
        )
    }
}

/// Capacidades vigentes de una instancia y cuántas declaraciones
/// ha hecho (una re-declaración sustituye a la anterior).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeclaredCapabilities {
    pub instance: InstanceId,
    pub capabilities: ProducerCapabilities,
    pub declarations: u64,
}

impl DeclaredCapabilities {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"instance\":{},\"acceptance\":{},\"confirmation\":{},\"rejection\":{},\"declarations\":{}}}",
            json_string(self.instance.as_str()),
            self.capabilities.acceptance,
            self.capabilities.confirmation,
            self.capabilities.rejection,
            self.declarations,
        )
    }
}

/// Resultado de clasificar una petición de hecho (`parse_fact_query`):
/// atribuible por identificadores válidos o conservable sin atribuir.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FactReception {
    Attributed {
        instance: InstanceId,
        operation: OperationId,
        kind: DomainKind,
        provenance: Option<McpProvenance>,
    },
    Unattributed {
        kind: Option<DomainKind>,
        instance_raw: Option<String>,
        operation_raw: Option<String>,
        reason: UnattributedReason,
        provenance: Option<McpProvenance>,
    },
}

/// Percent-encode para los valores `src_*` de la procedencia
/// (BEG-061): solo `[A-Za-z0-9._~-]` viajan en claro; el resto,
/// como `%XX` mayúsculas sobre los bytes UTF-8. Lo usa el cliente
/// MCP al reenviar; `parse_fact_query` decodifica con la inversa.
pub fn percent_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'~' | b'-' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn truncate_chars(value: &str, max: usize) -> String {
    value.chars().take(max).collect()
}

/// Cotas por campo de procedencia (caracteres). Las de identidad
/// (`ID`/`NAME`/`VERSION`/`RESOURCE`, BEG-083) son duras: excederlas
/// rechaza la procedencia en vez de truncarla. `MOTIVE`/`CODE` se
/// depuran truncando, porque no identifican al emisor. El cliente
/// MCP comparte estas cotas para no reenviar un exceso que la
/// sesión solo podría abreviar.
pub const MAX_SRC_ID: usize = 64;
pub const MAX_SRC_NAME: usize = 64;
pub const MAX_SRC_VERSION: usize = 64;
pub const MAX_SRC_RESOURCE: usize = 256;
pub const MAX_SRC_MOTIVE: usize = 200;
pub const MAX_SRC_CODE: usize = 64;
const SRC_PARAMS: [&str; 6] = [
    "src_server",
    "src_name",
    "src_version",
    "src_resource",
    "src_motive",
    "src_code",
];

enum SrcProvenance {
    Absent,
    Complete(McpProvenance),
    Incomplete,
    /// Un campo de identidad excede su cota (BEG-083): no hay
    /// forma abreviada inequívoca, así que no hay procedencia.
    Overlong,
}

fn src_field(target: &str, name: &str, max: usize) -> Option<String> {
    let decoded = percent_decode(query_value(target, name)?)?;
    let truncated = truncate_chars(&decoded, max);
    if truncated.is_empty() {
        None
    } else {
        Some(truncated)
    }
}

/// ¿El campo de identidad decodificado excede su cota dura?
/// Sin campo o con decodificación imposible no es exceso: manda
/// la clasificación histórica (ausente/incompleto).
fn identity_field_overlong(target: &str, name: &str, max: usize) -> bool {
    query_value(target, name)
        .and_then(percent_decode)
        .map(|decoded| decoded.chars().count() > max)
        .unwrap_or(false)
}

fn parse_src_provenance(target: &str) -> SrcProvenance {
    if !SRC_PARAMS
        .iter()
        .any(|p| query_value(target, p).is_some())
    {
        return SrcProvenance::Absent;
    }
    if identity_field_overlong(target, "src_server", MAX_SRC_ID)
        || identity_field_overlong(target, "src_name", MAX_SRC_NAME)
        || identity_field_overlong(target, "src_version", MAX_SRC_VERSION)
        || identity_field_overlong(target, "src_resource", MAX_SRC_RESOURCE)
    {
        return SrcProvenance::Overlong;
    }
    match src_field(target, "src_server", MAX_SRC_ID) {
        Some(server_id) => SrcProvenance::Complete(McpProvenance {
            server_id,
            server_name: src_field(target, "src_name", MAX_SRC_NAME),
            server_version: src_field(target, "src_version", MAX_SRC_VERSION),
            resource_uri: src_field(target, "src_resource", MAX_SRC_RESOURCE),
            motive: src_field(target, "src_motive", MAX_SRC_MOTIVE),
            code: src_field(target, "src_code", MAX_SRC_CODE),
        }),
        None => SrcProvenance::Incomplete,
    }
}

/// Sin motivo ajeno: la procedencia de un hecho sin atribuir
/// identifica al emisor pero nunca arrastra su motivo.
fn without_motive(provenance: Option<McpProvenance>) -> Option<McpProvenance> {
    provenance.map(|mut p| {
        p.motive = None;
        p.code = None;
        p
    })
}

/// Parsea `?instance=...&operation=...&kind=...` de `/domain/facts`,
/// con la procedencia MCP opcional `src_*` (BEG-061).
/// `Err(())` cuando `kind` falta sin declaración `src_*`, cuando
/// `kind` es desconocido o cuando `src_outcome` es extraño:
/// petición mal formada (400), que no se registra en parte alguna,
/// como el resto de parámetros inválidos del protocolo.
/// Identificadores ausentes o inválidos no son error: el hecho se
/// conserva sin atribuir con su motivo. Una declaración
/// `src_outcome=ambiguous|mismatch` nunca se atribuye: queda sin
/// asociar con la procedencia depurada disponible.
pub fn parse_fact_query(target: &str) -> Result<FactReception, ()> {
    let kind = match query_value(target, "kind") {
        Some(raw) => Some(DomainKind::parse(raw).ok_or(())?),
        None => None,
    };
    let declared_reason = match query_value(target, "src_outcome") {
        None => None,
        Some("ambiguous") => Some(UnattributedReason::AmbiguousEmitter),
        Some("mismatch") => Some(UnattributedReason::ProvenanceMismatch),
        Some(_) => return Err(()),
    };
    let instance_raw = query_value(target, "instance").map(str::to_string);
    let operation_raw = query_value(target, "operation").map(str::to_string);
    let provenance = parse_src_provenance(target);
    if let Some(reason) = declared_reason {
        let kept = match provenance {
            SrcProvenance::Complete(p) => without_motive(Some(p)),
            _ => None,
        };
        return Ok(FactReception::Unattributed {
            kind,
            instance_raw,
            operation_raw,
            reason,
            provenance: kept,
        });
    }
    let Some(kind) = kind else {
        return match provenance {
            SrcProvenance::Absent => Err(()),
            complete => Ok(FactReception::Unattributed {
                kind: None,
                instance_raw,
                operation_raw,
                reason: UnattributedReason::AmbiguousEmitter,
                provenance: match complete {
                    SrcProvenance::Complete(p) => without_motive(Some(p)),
                    _ => None,
                },
            }),
        };
    };
    let instance = instance_raw
        .as_deref()
        .and_then(|s| InstanceId::new(s).ok());
    let operation = operation_raw
        .as_deref()
        .and_then(|s| OperationId::new(s).ok());
    let instance_ok = instance.is_some();
    match (instance, operation) {
        (Some(instance), Some(operation)) => match provenance {
            SrcProvenance::Complete(p) => Ok(FactReception::Attributed {
                instance,
                operation,
                kind,
                provenance: Some(p),
            }),
            // Incompleta o con exceso de identidad (BEG-083):
            // nunca una forma abreviada del emisor.
            SrcProvenance::Incomplete | SrcProvenance::Overlong => {
                Ok(FactReception::Unattributed {
                    kind: Some(kind),
                    instance_raw,
                    operation_raw,
                    reason: UnattributedReason::AmbiguousEmitter,
                    provenance: None,
                })
            }
            SrcProvenance::Absent => Ok(FactReception::Attributed {
                instance,
                operation,
                kind,
                provenance: None,
            }),
        },
        _ => {
            let reason = if instance_raw.is_none() {
                UnattributedReason::MissingInstance
            } else if !instance_ok {
                UnattributedReason::InvalidInstance
            } else if operation_raw.is_none() {
                UnattributedReason::MissingOperation
            } else {
                UnattributedReason::InvalidOperation
            };
            Ok(FactReception::Unattributed {
                kind: Some(kind),
                instance_raw,
                operation_raw,
                reason,
                provenance: match provenance {
                    SrcProvenance::Complete(p) => without_motive(Some(p)),
                    _ => None,
                },
            })
        }
    }
}

/// Parsea `?instance=...&acceptance=...&confirmation=...&rejection=...`
/// de `/domain/capabilities`. Los tres flags son obligatorios
/// (`true`/`false` o `1`/`0`); cualquier ausencia o valor extraño es
/// `Err(())` (400), igual que `cols`/`rows` en `/resize`.
pub fn parse_capabilities_query(
    target: &str,
) -> Result<(InstanceId, ProducerCapabilities), ()> {
    let instance = InstanceId::new(query_value(target, "instance").ok_or(())?)
        .map_err(|_| ())?;
    fn flag(target: &str, name: &str) -> Result<bool, ()> {
        match query_value(target, name) {
            Some("true") | Some("1") => Ok(true),
            Some("false") | Some("0") => Ok(false),
            _ => Err(()),
        }
    }
    Ok((
        instance,
        ProducerCapabilities {
            acceptance: flag(target, "acceptance")?,
            confirmation: flag(target, "confirmation")?,
            rejection: flag(target, "rejection")?,
        },
    ))
}

/// JSON de confirmación de declaración (`POST /domain/capabilities`).
pub fn render_declaration_json(instance: &InstanceId, caps: ProducerCapabilities) -> String {
    format!(
        "{{\"declared\":true,\"instance\":{},\"acceptance\":{},\"confirmation\":{},\"rejection\":{}}}",
        json_string(instance.as_str()),
        caps.acceptance,
        caps.confirmation,
        caps.rejection,
    )
}

/// Correlador de hechos de dominio: el evaluador que consume al
/// productor externo. Sin reloj ni transporte: la llegada se numera
/// (`arrival`, desde 1) solo para conservar el orden de recepción;
/// ningún estado depende de tiempos ni del orden (ver
/// [`derive_state`]). Retención acotada en memoria (ver cotas
/// `MAX_*` abajo); nada toca disco.
/// Cotas de retención del correlador (fuga de memoria): sin ellas,
/// cada operación/instancia/hecho nuevo quedaba retenido para
/// siempre. Los descartes se cuentan y se declaran en la
/// instantánea (`dropped_*`), como en la ventana de evidencia.
pub const MAX_OPERATIONS: usize = 1024;
pub const MAX_FACTS_PER_OPERATION: usize = 64;
pub const MAX_UNATTRIBUTED: usize = 1024;
pub const MAX_VIOLATIONS: usize = 256;
pub const MAX_INSTANCES: usize = 256;
/// Huellas de claves expulsadas conservadas para señalar una
/// historia incompleta al reaparecer (BEG-083). Cada huella es un
/// `u128`: la carga útil retenida nunca supera
/// `MAX_EVICTED_FINGERPRINTS * 16` bytes (más el coste fijo del
/// conjunto/cola acotados), sea cual sea la ingesta. Es una
/// ventana FIFO declarada: una huella rotada ya no puede marcar
/// su reingreso, y esa rotación se cuenta aparte.
pub const MAX_EVICTED_FINGERPRINTS: usize = 4096;

/// Entrada retenida por operación: sus hechos acotados y si esta
/// encarnación reapareció tras una expulsión (BEG-083).
#[derive(Debug, Default)]
struct OperationEntry {
    facts: Vec<DomainFactRecord>,
    history_incomplete: bool,
}

/// Huella u128 de `(instancia, operación)`: dos mitades con
/// sal/orden distintos para que una colisión no declare falsa
/// una continuidad. Solo vive en memoria del correlador.
fn evicted_fingerprint(instance: &InstanceId, operation: &OperationId) -> u128 {
    fn half(salt: &[u8], first: &str, second: &str) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        salt.hash(&mut hasher);
        first.hash(&mut hasher);
        second.hash(&mut hasher);
        hasher.finish()
    }
    let high = half(
        b"begira-evicted-v1/instance-first",
        instance.as_str(),
        operation.as_str(),
    );
    let low = half(
        b"begira-evicted-v1/operation-first",
        operation.as_str(),
        instance.as_str(),
    );
    ((high as u128) << 64) | u128::from(low)
}

#[derive(Debug, Default)]
pub struct Correlator {
    operations: HashMap<(InstanceId, OperationId), OperationEntry>,
    /// Claves de `operations` en orden de primera aparición (para
    /// expulsar la más antigua al llenar la cota).
    op_order: Vec<(InstanceId, OperationId)>,
    /// Huellas de claves expulsadas, en orden FIFO de expulsión,
    /// y su conjunto para consulta en O(1) (BEG-083).
    evicted_fingerprints: VecDeque<u128>,
    evicted_fingerprint_set: HashSet<u128>,
    unattributed: Vec<UnattributedFact>,
    declared: HashMap<InstanceId, DeclaredCapabilities>,
    /// Instancias declaradas en orden de primera declaración.
    declared_order: Vec<InstanceId>,
    violations: Vec<CapabilityViolation>,
    next_arrival: u64,
    dropped_operations: u64,
    dropped_facts: u64,
    dropped_unattributed: u64,
    dropped_violations: u64,
    dropped_instances: u64,
    dropped_evicted_fingerprints: u64,
}

impl Correlator {
    pub fn new() -> Self {
        Self::default()
    }

    fn take_arrival(&mut self) -> u64 {
        self.next_arrival += 1;
        self.next_arrival
    }

    /// Conserva la huella de una clave recién expulsada
    /// (BEG-083), expulsando a su vez la huella más antigua si el
    /// anillo está lleno (contada en `dropped_evicted_fingerprints`).
    fn remember_evicted_fingerprint(&mut self, key: &(InstanceId, OperationId)) {
        let fingerprint = evicted_fingerprint(&key.0, &key.1);
        if self.evicted_fingerprint_set.contains(&fingerprint) {
            // Reexpulsión de la misma huella: refresca su turno.
            self.evicted_fingerprints.retain(|fp| *fp != fingerprint);
        } else {
            if self.evicted_fingerprints.len() >= MAX_EVICTED_FINGERPRINTS {
                if let Some(oldest) = self.evicted_fingerprints.pop_front() {
                    self.evicted_fingerprint_set.remove(&oldest);
                    self.dropped_evicted_fingerprints += 1;
                }
            }
            self.evicted_fingerprint_set.insert(fingerprint);
        }
        self.evicted_fingerprints.push_back(fingerprint);
    }

    /// Consume la huella de `key` si la expulsión la conservó:
    /// su reaparición nace con historia incompleta (BEG-083).
    fn take_evicted_fingerprint(&mut self, key: &(InstanceId, OperationId)) -> bool {
        let fingerprint = evicted_fingerprint(&key.0, &key.1);
        if self.evicted_fingerprint_set.remove(&fingerprint) {
            self.evicted_fingerprints.retain(|fp| *fp != fingerprint);
            true
        } else {
            false
        }
    }

    /// Huellas de claves expulsadas retenidas ahora mismo
    /// (≤ `MAX_EVICTED_FINGERPRINTS`; BEG-083).
    pub fn evicted_fingerprint_count(&self) -> usize {
        self.evicted_fingerprint_set.len()
    }

    /// Huellas rotadas a su vez fuera de la ventana acotada.
    pub fn dropped_evicted_fingerprints(&self) -> u64 {
        self.dropped_evicted_fingerprints
    }

    /// Registra (o sustituye) las capacidades declaradas de una
    /// instancia. Re-declarar no borra hechos ya correlacionados.
    pub fn declare(&mut self, instance: InstanceId, capabilities: ProducerCapabilities) {
        if !self.declared.contains_key(&instance) {
            if self.declared.len() >= MAX_INSTANCES {
                let victim = self.declared_order.remove(0);
                self.declared.remove(&victim);
                self.dropped_instances += 1;
            }
            self.declared_order.push(instance.clone());
        }
        let entry = self
            .declared
            .entry(instance.clone())
            .or_insert(DeclaredCapabilities {
                instance,
                capabilities,
                declarations: 0,
            });
        entry.capabilities = capabilities;
        entry.declarations += 1;
    }

    /// Pérdidas declaradas agregadas (BEG-031: el resumen de
    /// presión las expone junto a las de la cola y los demás
    /// almacenes, sin contenido). Orden: operaciones, hechos,
    /// sin atribuir, violaciones, instancias.
    pub fn dropped_counts(&self) -> (u64, u64, u64, u64, u64) {
        (
            self.dropped_operations,
            self.dropped_facts,
            self.dropped_unattributed,
            self.dropped_violations,
            self.dropped_instances,
        )
    }

    pub fn declared_capabilities(&self, instance: &InstanceId) -> Option<ProducerCapabilities> {
        self.declared.get(instance).map(|d| d.capabilities)
    }

    /// Atribuye un hecho a `(instancia, operación)` y devuelve la
    /// vista resultante. Si la instancia declaró capacidades y esta
    /// clase está fuera de ellas, el hecho se atribuye igualmente y
    /// se anota una violación explícita. Sin declaración previa no
    /// hay violación que anotar: la instantánea la muestra por su
    /// ausencia en `capabilities`.
    pub fn ingest_attributed(
        &mut self,
        instance: InstanceId,
        operation: OperationId,
        kind: DomainKind,
    ) -> OperationView {
        self.ingest_attributed_with_provenance(instance, operation, kind, None)
    }

    /// Como [`Self::ingest_attributed`] conservando la procedencia
    /// MCP depurada del hecho (BEG-061) para la consulta de sesión.
    pub fn ingest_attributed_with_provenance(
        &mut self,
        instance: InstanceId,
        operation: OperationId,
        kind: DomainKind,
        provenance: Option<McpProvenance>,
    ) -> OperationView {
        let arrival = self.take_arrival();
        if let Some(declared) = self.declared.get(&instance) {
            if !declared.capabilities.allows(kind) {
                if self.violations.len() >= MAX_VIOLATIONS {
                    self.violations.remove(0);
                    self.dropped_violations += 1;
                }
                self.violations.push(CapabilityViolation {
                    instance: instance.clone(),
                    kind,
                    arrival,
                });
            }
        }
        let key = (instance.clone(), operation.clone());
        if !self.operations.contains_key(&key) {
            if self.operations.len() >= MAX_OPERATIONS {
                let victim = self.op_order.remove(0);
                self.operations.remove(&victim);
                self.dropped_operations += 1;
                // BEG-083: la clave expulsada deja huella acotada;
                // si reaparece, su historia ya no se finge completa.
                self.remember_evicted_fingerprint(&victim);
            }
            let history_incomplete = self.take_evicted_fingerprint(&key);
            self.op_order.push(key.clone());
            self.operations.insert(
                key.clone(),
                OperationEntry {
                    facts: Vec::new(),
                    history_incomplete,
                },
            );
        }
        let entry = self
            .operations
            .get_mut(&key)
            .expect("la operación acaba de registrarse");
        entry.facts.push(DomainFactRecord {
            kind,
            arrival,
            provenance,
        });
        // Rotación del detalle sin perder el veredicto (BEG-040):
        // al exceder la cota se expulsa el hecho más antiguo que
        // tenga un duplicado de su clase entre los retenidos, y
        // nunca el último representante de una clase ya vista.
        // Así el conjunto de clases retenido (del que deriva el
        // estado) es siempre el recibido: una confirmación antigua
        // no desaparece por acumulación de rechazos ni viceversa.
        // Con tres clases y la cota llena siempre hay duplicado;
        // el `unwrap_or(0)` es solo defensa ante una futura clase.
        while entry.facts.len() > MAX_FACTS_PER_OPERATION {
            let victim = {
                let count_of =
                    |kind: DomainKind| entry.facts.iter().filter(|f| f.kind == kind).count();
                entry
                    .facts
                    .iter()
                    .position(|f| count_of(f.kind) > 1)
                    .unwrap_or(0)
            };
            entry.facts.remove(victim);
            self.dropped_facts += 1;
        }
        self.view_of(&instance, &operation)
            .expect("la operación acaba de registrarse")
    }

    /// Conserva un hecho sin atribuir (sin identificadores válidos
    /// completos). Nunca toca ninguna operación.
    pub fn ingest_unattributed(
        &mut self,
        kind: DomainKind,
        instance_raw: Option<String>,
        operation_raw: Option<String>,
        reason: UnattributedReason,
    ) -> UnattributedFact {
        self.ingest_unattributed_with_provenance(
            Some(kind),
            instance_raw,
            operation_raw,
            reason,
            None,
        )
    }

    /// Como [`Self::ingest_unattributed`] con clase opcional y
    /// procedencia depurada (BEG-061). El motivo ajeno nunca se
    /// conserva en un hecho sin atribuir.
    pub fn ingest_unattributed_with_provenance(
        &mut self,
        kind: Option<DomainKind>,
        instance_raw: Option<String>,
        operation_raw: Option<String>,
        reason: UnattributedReason,
        provenance: Option<McpProvenance>,
    ) -> UnattributedFact {
        let fact = UnattributedFact {
            kind,
            instance_raw,
            operation_raw,
            reason,
            arrival: self.take_arrival(),
            provenance: without_motive(provenance),
        };
        if self.unattributed.len() >= MAX_UNATTRIBUTED {
            self.unattributed.remove(0);
            self.dropped_unattributed += 1;
        }
        self.unattributed.push(fact.clone());
        fact
    }

    /// Ingesta directa desde una clasificación de `parse_fact_query`.
    pub fn ingest(&mut self, reception: FactReception) -> IngestOutcome {
        match reception {
            FactReception::Attributed {
                instance,
                operation,
                kind,
                provenance,
            } => IngestOutcome::Attributed(
                self.ingest_attributed_with_provenance(instance, operation, kind, provenance),
            ),
            FactReception::Unattributed {
                kind,
                instance_raw,
                operation_raw,
                reason,
                provenance,
            } => IngestOutcome::Unattributed(self.ingest_unattributed_with_provenance(
                kind,
                instance_raw,
                operation_raw,
                reason,
                provenance,
            )),
        }
    }

    fn view_of(&self, instance: &InstanceId, operation: &OperationId) -> Option<OperationView> {
        let entry = self.operations.get(&(instance.clone(), operation.clone()))?;
        let (state, conflict_reasons) = derive_state(entry.facts.iter().map(|f| &f.kind));
        Some(OperationView {
            instance: instance.clone(),
            operation: operation.clone(),
            state,
            conflict_reasons,
            history_incomplete: entry.history_incomplete,
            facts: entry.facts.clone(),
        })
    }

    pub fn operation(&self, instance: &InstanceId, operation: &OperationId) -> Option<OperationView> {
        self.view_of(instance, operation)
    }

    /// Todas las operaciones, ordenadas por `(instancia, operación)`
    /// para una instantánea determinista.
    pub fn operations(&self) -> Vec<OperationView> {
        let mut keys: Vec<&(InstanceId, OperationId)> = self.operations.keys().collect();
        keys.sort();
        keys.iter()
            .map(|(i, o)| self.view_of(i, o).expect("clave enumerada de operations"))
            .collect()
    }

    pub fn unattributed(&self) -> &[UnattributedFact] {
        &self.unattributed
    }

    pub fn violations(&self) -> &[CapabilityViolation] {
        &self.violations
    }

    /// Capacidades declaradas, ordenadas por instancia.
    pub fn all_declared(&self) -> Vec<DeclaredCapabilities> {
        let mut declared: Vec<DeclaredCapabilities> = self.declared.values().cloned().collect();
        declared.sort_by(|a, b| a.instance.cmp(&b.instance));
        declared
    }

    /// Instantánea completa para `GET /domain/operations`.
    pub fn render_snapshot_json(&self) -> String {
        let operations = self
            .operations()
            .iter()
            .map(|v| v.to_json())
            .collect::<Vec<_>>()
            .join(",");
        let unattributed = self
            .unattributed
            .iter()
            .map(|f| f.to_json())
            .collect::<Vec<_>>()
            .join(",");
        let capabilities = self
            .all_declared()
            .iter()
            .map(|d| d.to_json())
            .collect::<Vec<_>>()
            .join(",");
        let violations = self
            .violations
            .iter()
            .map(|v| v.to_json())
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"operations\":[{}],\"unattributed\":[{}],\"capabilities\":[{}],\"violations\":[{}],\"operation_count\":{},\"unattributed_count\":{},\"violation_count\":{},\"dropped_operations\":{},\"dropped_facts\":{},\"dropped_unattributed\":{},\"dropped_violations\":{},\"dropped_instances\":{},\"evicted_fingerprints\":{},\"dropped_evicted_fingerprints\":{}}}",
            operations,
            unattributed,
            capabilities,
            violations,
            self.operations.len(),
            self.unattributed.len(),
            self.violations.len(),
            self.dropped_operations,
            self.dropped_facts,
            self.dropped_unattributed,
            self.dropped_violations,
            self.dropped_instances,
            self.evicted_fingerprint_set.len(),
            self.dropped_evicted_fingerprints,
        )
    }
}

/// Resultado de ingerir un hecho: la vista atribuida o el hecho
/// conservado sin atribuir.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IngestOutcome {
    Attributed(OperationView),
    Unattributed(UnattributedFact),
}

impl IngestOutcome {
    /// Sobre de respuesta para `POST /domain/facts`.
    pub fn to_json(&self) -> String {
        match self {
            IngestOutcome::Attributed(view) => {
                format!("{{\"attributed\":true,\"view\":{}}}", view.to_json())
            }
            IngestOutcome::Unattributed(fact) => {
                format!("{{\"attributed\":false,\"fact\":{}}}", fact.to_json())
            }
        }
    }
}

/// Acción que el productor externo emite por una línea de entrada.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProducerAction {
    Declare {
        instance: InstanceId,
        capabilities: ProducerCapabilities,
    },
    Fact {
        instance: Option<InstanceId>,
        operation: Option<OperationId>,
        kind: DomainKind,
    },
}

/// El productor externo es más estricto que el evaluador: sus
/// identificadores solo admiten `[A-Za-z0-9._-]` (viajan en query
/// sin escapar; `&` rompería los parámetros) y 1..=64 caracteres.
fn producer_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_OPERATION_LEN
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
}

/// Parsea una línea del guion del productor externo:
///
/// - `capabilities <instancia> <0|1> <0|1> <0|1>` (aceptación,
///   confirmación, rechazo), o
/// - `<accepted|confirmed|rejected> <operación|-> <instancia|->`;
///   con dos tokens la instancia sale de `--instance` y con uno solo
///   ambos identificadores quedan ausentes (`-` = omitir el
///   parámetro, para ejercitar hechos sin atribuir).
///
/// Líneas vacías y comentarios `#` se ignoran (`Ok(None)`).
pub fn parse_producer_line(
    line: &str,
    default_instance: Option<&InstanceId>,
) -> Result<Option<ProducerAction>, String> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    match tokens.first() {
        None => Ok(None),
        Some(t) if t.starts_with('#') => Ok(None),
        Some(&"capabilities") => {
            if tokens.len() != 5 {
                return Err(
                    "uso: capabilities <instancia> <aceptación 0|1> <confirmación 0|1> <rechazo 0|1>"
                        .to_string(),
                );
            }
            if !producer_id(tokens[1]) {
                return Err(format!("instancia inválida para el productor: {}", tokens[1]));
            }
            let flag = |v: &str| match v {
                "0" => Ok(false),
                "1" => Ok(true),
                other => Err(format!("capacidad inválida (0 o 1): {other}")),
            };
            Ok(Some(ProducerAction::Declare {
                instance: InstanceId::new(tokens[1])
                    .map_err(|_| "instancia inválida".to_string())?,
                capabilities: ProducerCapabilities {
                    acceptance: flag(tokens[2])?,
                    confirmation: flag(tokens[3])?,
                    rejection: flag(tokens[4])?,
                },
            }))
        }
        Some(&first) => {
            let kind = DomainKind::parse(first)
                .ok_or_else(|| format!("clase de hecho desconocida: {first}"))?;
            let (operation_token, instance_token): (Option<&str>, Option<&str>) = match tokens.len() {
                // Un solo token: sin identificadores (el `-` de la
                // instancia omite el parámetro a propósito).
                1 => (None, Some("-")),
                2 => (Some(tokens[1]), None),
                3 => (Some(tokens[1]), Some(tokens[2])),
                _ => {
                    return Err(
                        "uso: <accepted|confirmed|rejected> [<operación|-> [<instancia|->]]"
                            .to_string(),
                    )
                }
            };
            let operation = match operation_token {
                None | Some("-") => None,
                Some(t) if producer_id(t) => Some(
                    OperationId::new(t).map_err(|_| "operación inválida".to_string())?,
                ),
                Some(t) => return Err(format!("operación inválida para el productor: {t}")),
            };
            let instance = match instance_token {
                Some("-") => None,
                Some(t) if producer_id(t) => Some(
                    InstanceId::new(t).map_err(|_| "instancia inválida".to_string())?,
                ),
                Some(t) => return Err(format!("instancia inválida para el productor: {t}")),
                // Dos tokens: la instancia es la de `--instance`;
                // sin ella el hecho va sin atribuir en vez de
                // inventar una identidad.
                None => default_instance.cloned(),
            };
            Ok(Some(ProducerAction::Fact {
                instance,
                operation,
                kind,
            }))
        }
    }
}

/// Productor externo (proceso aparte del evaluador): lee su guion
/// de stdin línea a línea y emite cada acción contra el socket del
/// supervisor, imprimiendo la respuesta del correlador en stdout.
/// Devuelve 0 al agotar la entrada, 2 ante una línea mal formada y
/// 1 ante un fallo de transporte o una respuesta no satisfactoria.
/// Nunca interpreta los hechos: solo los emite y muestra el acuse;
/// correlacionar es trabajo exclusivo del supervisor.
pub fn run_external_producer(socket: &Path, default_instance: Option<InstanceId>) -> i32 {
    use std::io::Write;
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for (index, line) in stdin.lock().lines().enumerate() {
        let line = match line {
            Ok(l) => l,
            Err(e) => {
                eprintln!("begira ext-producer: error leyendo stdin: {e}");
                return 1;
            }
        };
        let action = match parse_producer_line(&line, default_instance.as_ref()) {
            Ok(a) => a,
            Err(e) => {
                eprintln!("begira ext-producer: línea {} inválida: {e}", index + 1);
                return 2;
            }
        };
        let Some(action) = action else { continue };
        let target = match &action {
            ProducerAction::Declare {
                instance,
                capabilities,
            } => format!(
                "/domain/capabilities?instance={}&acceptance={}&confirmation={}&rejection={}",
                instance.as_str(),
                capabilities.acceptance,
                capabilities.confirmation,
                capabilities.rejection,
            ),
            ProducerAction::Fact {
                instance,
                operation,
                kind,
            } => {
                let mut t = format!("/domain/facts?kind={}", kind.as_str());
                if let Some(i) = instance {
                    t.push_str(&format!("&instance={}", i.as_str()));
                }
                if let Some(o) = operation {
                    t.push_str(&format!("&operation={}", o.as_str()));
                }
                t
            }
        };
        match crate::client::request(socket, "POST", &target) {
            Ok(resp) if resp.status == 200 => {
                println!("{}", resp.body.trim());
                let _ = stdout.flush();
            }
            Ok(resp) => {
                eprintln!(
                    "begira ext-producer: HTTP {} en línea {}: {}",
                    resp.status,
                    index + 1,
                    resp.body.trim()
                );
                return 1;
            }
            Err(e) => {
                eprintln!(
                    "begira ext-producer: sin conexión con el supervisor en línea {}: {e}",
                    index + 1
                );
                return 1;
            }
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inst(tag: &str) -> InstanceId {
        InstanceId::new(tag).unwrap()
    }

    fn op(tag: &str) -> OperationId {
        OperationId::new(tag).unwrap()
    }

    fn feed(c: &mut Correlator, i: &str, o: &str, kind: DomainKind) -> OperationView {
        c.ingest_attributed(inst(i), op(o), kind)
    }

    #[test]
    fn isolated_acceptance_stays_pending_without_any_clock() {
        // AC#2: un 202 aislado mantiene resultado pendiente. El
        // correlador no tiene reloj: nada que avanzar puede
        // convertirlo en veredicto; alimentar otras operaciones
        // tampoco lo toca.
        let mut c = Correlator::new();
        let view = feed(&mut c, "ext-1", "op-1", DomainKind::Accepted);
        assert_eq!(view.state, OperationState::Pending);
        assert!(view.conflict_reasons.is_empty());
        feed(&mut c, "ext-1", "op-2", DomainKind::Confirmed);
        feed(&mut c, "ext-1", "op-3", DomainKind::Rejected);
        let again = c.operation(&inst("ext-1"), &op("op-1")).unwrap();
        assert_eq!(again.state, OperationState::Pending);
        assert_eq!(again.facts.len(), 1);
    }

    #[test]
    fn acceptance_then_confirmation_and_rejection_alone() {
        let mut c = Correlator::new();
        feed(&mut c, "ext-1", "op-ok", DomainKind::Accepted);
        let view = feed(&mut c, "ext-1", "op-ok", DomainKind::Confirmed);
        assert_eq!(view.state, OperationState::Confirmed);
        let view = feed(&mut c, "ext-1", "op-bad", DomainKind::Rejected);
        assert_eq!(view.state, OperationState::Rejected);
        let view = feed(&mut c, "ext-1", "op-direct", DomainKind::Confirmed);
        assert_eq!(view.state, OperationState::Confirmed);
    }

    #[test]
    fn visible_success_then_rejection_is_explicit_conflict() {
        // AC#2: el 202 visto como éxito, contradicho después por el
        // rechazo de la misma operación. Ningún hecho se pierde.
        let mut c = Correlator::new();
        feed(&mut c, "ext-1", "op-1", DomainKind::Accepted);
        let view = feed(&mut c, "ext-1", "op-1", DomainKind::Rejected);
        assert_eq!(view.state, OperationState::Conflict);
        assert_eq!(
            view.conflict_reasons,
            vec!["visible_acceptance_and_rejection"]
        );
        assert_eq!(view.facts.len(), 2);
        assert!(view.has_acceptance() && view.has_rejection());
        assert!(!view.has_confirmation());
    }

    #[test]
    fn two_terminations_of_same_request_conflict() {
        // DoD: confirmación y rechazo de la misma solicitud.
        let mut c = Correlator::new();
        feed(&mut c, "ext-1", "op-1", DomainKind::Accepted);
        feed(&mut c, "ext-1", "op-1", DomainKind::Confirmed);
        let view = feed(&mut c, "ext-1", "op-1", DomainKind::Rejected);
        assert_eq!(view.state, OperationState::Conflict);
        assert_eq!(
            view.conflict_reasons,
            vec![
                "confirmation_and_rejection",
                "visible_acceptance_and_rejection"
            ]
        );
        assert_eq!(view.facts.len(), 3);
        // Y sin aceptación previa: las dos terminaciones solas.
        let mut c = Correlator::new();
        feed(&mut c, "ext-1", "op-1", DomainKind::Rejected);
        let view = feed(&mut c, "ext-1", "op-1", DomainKind::Confirmed);
        assert_eq!(view.state, OperationState::Conflict);
        assert_eq!(view.conflict_reasons, vec!["confirmation_and_rejection"]);
    }

    #[test]
    fn simultaneous_operations_stay_independent() {
        // AC#3 + DoD: operaciones entrelazadas no se contaminan.
        let mut c = Correlator::new();
        feed(&mut c, "ext-1", "op-a", DomainKind::Accepted);
        feed(&mut c, "ext-1", "op-b", DomainKind::Accepted);
        feed(&mut c, "ext-1", "op-a", DomainKind::Confirmed);
        let sim = feed(&mut c, "ext-1", "op-b", DomainKind::Rejected);
        assert_eq!(sim.state, OperationState::Conflict);
        let a = c.operation(&inst("ext-1"), &op("op-a")).unwrap();
        assert_eq!(a.state, OperationState::Confirmed);
        assert_eq!(a.facts.len(), 2);
        // Misma operación en otra instancia: otra operación.
        let other = feed(&mut c, "ext-2", "op-a", DomainKind::Confirmed);
        assert_eq!(other.state, OperationState::Confirmed);
        assert_eq!(other.facts.len(), 1);
        let a = c.operation(&inst("ext-1"), &op("op-a")).unwrap();
        assert_eq!(a.facts.len(), 2);
    }

    #[test]
    fn late_and_out_of_order_facts_attribute_by_ids_not_arrival() {
        // AC#3: la aceptación tardía (tras la confirmación) se
        // conserva y atribuye por identificadores; el rechazo
        // tardío contradice explícitamente, no se descarta.
        let mut c = Correlator::new();
        feed(&mut c, "ext-1", "op-1", DomainKind::Confirmed);
        let view = feed(&mut c, "ext-1", "op-1", DomainKind::Accepted);
        assert_eq!(view.state, OperationState::Confirmed);
        let kinds: Vec<DomainKind> = view.facts.iter().map(|f| f.kind).collect();
        assert_eq!(kinds, vec![DomainKind::Confirmed, DomainKind::Accepted]);
        let late = feed(&mut c, "ext-1", "op-1", DomainKind::Rejected);
        assert_eq!(late.state, OperationState::Conflict);
        assert_eq!(late.facts.len(), 3);
        // El estado es del conjunto: otra llegada con otros hechos
        // ajenos no lo mueve.
        feed(&mut c, "ext-1", "op-2", DomainKind::Rejected);
        assert_eq!(
            c.operation(&inst("ext-1"), &op("op-1")).unwrap().state,
            OperationState::Conflict
        );
    }

    #[test]
    fn duplicate_termination_is_idempotent_but_kept() {
        let mut c = Correlator::new();
        feed(&mut c, "ext-1", "op-1", DomainKind::Confirmed);
        let view = feed(&mut c, "ext-1", "op-1", DomainKind::Confirmed);
        assert_eq!(view.state, OperationState::Confirmed);
        assert_eq!(view.facts.len(), 2);
        feed(&mut c, "ext-1", "op-2", DomainKind::Rejected);
        let view = feed(&mut c, "ext-1", "op-2", DomainKind::Rejected);
        assert_eq!(view.state, OperationState::Rejected);
        assert_eq!(view.facts.len(), 2);
    }

    #[test]
    fn missing_identifiers_preserved_without_attribution() {
        // AC#3: sin identificador no hay causa ajena atribuida.
        let mut c = Correlator::new();
        feed(&mut c, "ext-1", "op-1", DomainKind::Accepted);
        let outcome = c.ingest(
            parse_fact_query("/domain/facts?kind=rejected&instance=ext-1").unwrap(),
        );
        match &outcome {
            IngestOutcome::Unattributed(f) => {
                assert_eq!(f.reason, UnattributedReason::MissingOperation);
                assert_eq!(f.instance_raw.as_deref(), Some("ext-1"));
                assert_eq!(f.operation_raw, None);
            }
            other => panic!("esperaba sin atribuir, llegó {other:?}"),
        }
        let outcome =
            c.ingest(parse_fact_query("/domain/facts?kind=confirmed&operation=op-9").unwrap());
        match &outcome {
            IngestOutcome::Unattributed(f) => {
                assert_eq!(f.reason, UnattributedReason::MissingInstance);
                assert_eq!(f.operation_raw.as_deref(), Some("op-9"));
            }
            other => panic!("esperaba sin atribuir, llegó {other:?}"),
        }
        // Ninguna operación tocada; los dos hechos están conservados.
        let view = c.operation(&inst("ext-1"), &op("op-1")).unwrap();
        assert_eq!(view.state, OperationState::Pending);
        assert_eq!(view.facts.len(), 1);
        assert_eq!(c.unattributed().len(), 2);
        assert_eq!(c.operations().len(), 1);
    }

    #[test]
    fn invalid_identifiers_preserved_without_attribution() {
        let mut c = Correlator::new();
        let outcome = c.ingest(
            parse_fact_query("/domain/facts?kind=rejected&instance=ext-1&operation=bad\"op")
                .unwrap(),
        );
        match &outcome {
            IngestOutcome::Unattributed(f) => {
                assert_eq!(f.reason, UnattributedReason::InvalidOperation);
                assert_eq!(f.operation_raw.as_deref(), Some("bad\"op"));
            }
            other => panic!("esperaba sin atribuir, llegó {other:?}"),
        }
        assert!(c.operations().is_empty());
        assert_eq!(c.unattributed().len(), 1);
        // El JSON escapa lo crudo: la instantánea no se rompe.
        let json = c.render_snapshot_json();
        assert!(json.contains("\\\""), "json={json}");
        assert!(json.contains("\"unattributed_count\":1"), "json={json}");
    }

    #[test]
    fn declared_capabilities_and_violations() {
        // AC#1: el productor declara; emitir fuera de lo declarado
        // se conserva y se anota, no se pierde ni se maquilla.
        let mut c = Correlator::new();
        c.declare(
            inst("ext-9"),
            ProducerCapabilities {
                acceptance: true,
                confirmation: true,
                rejection: false,
            },
        );
        assert_eq!(
            c.declared_capabilities(&inst("ext-9")),
            Some(ProducerCapabilities {
                acceptance: true,
                confirmation: true,
                rejection: false,
            })
        );
        let view = feed(&mut c, "ext-9", "op-x", DomainKind::Rejected);
        assert_eq!(view.state, OperationState::Rejected);
        assert_eq!(c.violations().len(), 1);
        assert_eq!(c.violations()[0].kind, DomainKind::Rejected);
        // Dentro de lo declarado: sin violación nueva. Re-declarar
        // sustituye y cuenta.
        feed(&mut c, "ext-9", "op-x", DomainKind::Accepted);
        assert_eq!(c.violations().len(), 1);
        c.declare(
            inst("ext-9"),
            ProducerCapabilities {
                acceptance: true,
                confirmation: true,
                rejection: true,
            },
        );
        let declared = c.all_declared();
        assert_eq!(declared.len(), 1);
        assert_eq!(declared[0].declarations, 2);
        assert!(declared[0].capabilities.rejection);
        // Instancia que nunca declaró: sus hechos se atribuyen sin
        // violación anotada (su ausencia en `capabilities` lo dice).
        feed(&mut c, "ext-5", "op-y", DomainKind::Rejected);
        assert_eq!(c.violations().len(), 1);
    }

    #[test]
    fn fact_query_parsing_contract() {
        assert_eq!(parse_fact_query("/domain/facts?kind=bogus"), Err(()));
        assert_eq!(parse_fact_query("/domain/facts"), Err(()));
        assert_eq!(
            parse_fact_query("/domain/facts?kind=accepted&instance=e&operation=o").unwrap(),
            FactReception::Attributed {
                instance: inst("e"),
                operation: op("o"),
                kind: DomainKind::Accepted,
                provenance: None,
            }
        );
        // Sin kind y sin declaración de procedencia: sigue siendo
        // petición mal formada (BEG-061 no relaja el contrato).
        assert_eq!(
            parse_fact_query("/domain/facts?instance=e&operation=o"),
            Err(())
        );
        assert_eq!(
            parse_fact_query("/domain/facts?kind=bogus&src_outcome=ambiguous"),
            Err(())
        );
        assert_eq!(
            parse_fact_query("/domain/facts?kind=rejected&src_outcome=extraño"),
            Err(())
        );
        // Sin ningún identificador: sin atribuir, motivo el primero.
        match parse_fact_query("/domain/facts?kind=rejected").unwrap() {
            FactReception::Unattributed { reason, .. } => {
                assert_eq!(reason, UnattributedReason::MissingInstance);
            }
            other => panic!("esperaba sin atribuir, llegó {other:?}"),
        }
    }

    #[test]
    fn capabilities_query_parsing_contract() {
        let (instance, caps) = parse_capabilities_query(
            "/domain/capabilities?instance=ext-1&acceptance=1&confirmation=true&rejection=0",
        )
        .unwrap();
        assert_eq!(instance, inst("ext-1"));
        assert_eq!(
            caps,
            ProducerCapabilities {
                acceptance: true,
                confirmation: true,
                rejection: false,
            }
        );
        assert_eq!(
            parse_capabilities_query("/domain/capabilities?instance=ext-1&acceptance=1"),
            Err(())
        );
        assert_eq!(
            parse_capabilities_query(
                "/domain/capabilities?instance=ext-1&acceptance=quiz&confirmation=1&rejection=1"
            ),
            Err(())
        );
        assert_eq!(
            parse_capabilities_query(
                "/domain/capabilities?acceptance=1&confirmation=1&rejection=1"
            ),
            Err(())
        );
    }

    #[test]
    fn producer_line_parsing() {
        let default = inst("ext-1");
        assert_eq!(parse_producer_line("# comentario", None).unwrap(), None);
        assert_eq!(parse_producer_line("   ", None).unwrap(), None);
        assert_eq!(
            parse_producer_line("capabilities ext-9 1 1 0", None).unwrap(),
            Some(ProducerAction::Declare {
                instance: inst("ext-9"),
                capabilities: ProducerCapabilities {
                    acceptance: true,
                    confirmation: true,
                    rejection: false,
                },
            })
        );
        assert_eq!(
            parse_producer_line("confirmed op-1 ext-1", None).unwrap(),
            Some(ProducerAction::Fact {
                instance: Some(inst("ext-1")),
                operation: Some(op("op-1")),
                kind: DomainKind::Confirmed,
            })
        );
        // Dos tokens: instancia por defecto de la invocación.
        assert_eq!(
            parse_producer_line("rejected op-2", Some(&default)).unwrap(),
            Some(ProducerAction::Fact {
                instance: Some(default.clone()),
                operation: Some(op("op-2")),
                kind: DomainKind::Rejected,
            })
        );
        // `-`: parámetro omitido a propósito.
        assert_eq!(
            parse_producer_line("rejected - ext-1", None).unwrap(),
            Some(ProducerAction::Fact {
                instance: Some(inst("ext-1")),
                operation: None,
                kind: DomainKind::Rejected,
            })
        );
        assert_eq!(
            parse_producer_line("rejected - -", None).unwrap(),
            Some(ProducerAction::Fact {
                instance: None,
                operation: None,
                kind: DomainKind::Rejected,
            })
        );
        // Un token: sin identificadores aunque haya `--instance`.
        assert_eq!(
            parse_producer_line("accepted", Some(&default)).unwrap(),
            Some(ProducerAction::Fact {
                instance: None,
                operation: None,
                kind: DomainKind::Accepted,
            })
        );
        assert!(parse_producer_line("bogus op-1 ext-1", None).is_err());
        assert!(parse_producer_line("capabilities ext-1 1 1", None).is_err());
        assert!(parse_producer_line("capabilities ext-1 1 x 1", None).is_err());
        assert!(parse_producer_line("accepted op\"1 ext-1", None).is_err());
        assert!(parse_producer_line("accepted op-1 ext-1 sobra", None).is_err());
    }

    #[test]
    fn snapshot_json_carries_states_reasons_and_counts() {
        let mut c = Correlator::new();
        c.declare(
            inst("ext-1"),
            ProducerCapabilities {
                acceptance: true,
                confirmation: true,
                rejection: true,
            },
        );
        feed(&mut c, "ext-1", "op-1", DomainKind::Accepted);
        feed(&mut c, "ext-1", "op-1", DomainKind::Rejected);
        feed(&mut c, "ext-1", "op-4", DomainKind::Accepted);
        c.ingest_unattributed(
            DomainKind::Rejected,
            Some("ext-1".to_string()),
            None,
            UnattributedReason::MissingOperation,
        );
        let json = c.render_snapshot_json();
        assert!(
            json.contains("\"operation\":\"op-1\",\"state\":\"conflict\""),
            "json={json}"
        );
        assert!(
            json.contains("\"visible_acceptance_and_rejection\""),
            "json={json}"
        );
        assert!(
            json.contains("\"operation\":\"op-4\",\"state\":\"pending\""),
            "json={json}"
        );
        assert!(json.contains("\"reason\":\"missing_operation\""), "json={json}");
        assert!(json.contains("\"operation_count\":2"), "json={json}");
        assert!(json.contains("\"unattributed_count\":1"), "json={json}");
        assert!(json.contains("\"violation_count\":0"), "json={json}");
    }

    #[test]
    fn retention_is_bounded_under_mass_ingest() {
        // Fuga de memoria: la retención del correlador debe ser
        // acotada y los descartes deben quedar declarados.
        let mut c = Correlator::new();
        for i in 0..5000 {
            feed(&mut c, "inst-x", &format!("op-{i}"), DomainKind::Accepted);
        }
        assert!(
            c.operations().len() <= 1024,
            "operations={}",
            c.operations().len()
        );
        for _ in 0..3000 {
            c.ingest_unattributed(
                DomainKind::Accepted,
                None,
                None,
                UnattributedReason::MissingOperation,
            );
        }
        assert!(
            c.unattributed().len() <= 1024,
            "unattributed={}",
            c.unattributed().len()
        );
        let json = c.render_snapshot_json();
        assert!(json.contains("\"dropped_operations\":3976"), "json={json}");
        assert!(json.contains("\"dropped_unattributed\":1976"), "json={json}");
    }

    fn feed_many(c: &mut Correlator, i: &str, o: &str, kind: DomainKind, n: usize) {
        for _ in 0..n {
            feed(c, i, o, kind);
        }
    }

    #[test]
    fn rotation_keeps_old_confirmation_conflicting_at_65() {
        // AC#1 (BEG-040): confirmación antigua + 64 rechazos = 65
        // hechos. La rotación del detalle no puede borrar la
        // contradicción ya establecida.
        let mut c = Correlator::new();
        feed(&mut c, "ext-1", "op-1", DomainKind::Confirmed);
        feed_many(&mut c, "ext-1", "op-1", DomainKind::Rejected, 64);
        let view = c.operation(&inst("ext-1"), &op("op-1")).unwrap();
        assert_eq!(view.state, OperationState::Conflict);
        assert_eq!(view.conflict_reasons, vec!["confirmation_and_rejection"]);
        assert!(view.has_confirmation() && view.has_rejection());
        assert!(view.facts.len() <= MAX_FACTS_PER_OPERATION);
        assert_eq!(c.dropped_counts().1, 1);
        // Muy por encima de la cota el invariante se mantiene: el
        // detalle sigue acotado y el conflicto no rota.
        let mut c = Correlator::new();
        feed(&mut c, "ext-1", "op-1", DomainKind::Confirmed);
        feed_many(&mut c, "ext-1", "op-1", DomainKind::Rejected, 199);
        let view = c.operation(&inst("ext-1"), &op("op-1")).unwrap();
        assert_eq!(view.state, OperationState::Conflict);
        assert_eq!(view.conflict_reasons, vec!["confirmation_and_rejection"]);
        assert_eq!(view.facts.len(), MAX_FACTS_PER_OPERATION);
        assert_eq!(c.dropped_counts().1, 136);
    }

    #[test]
    fn rotation_verdict_is_order_invariant_at_63_64_65() {
        // AC#2 + DoD: permutar 63/64/65 y la posición de la
        // confirmación no cambia el veredicto ni las razones; el
        // contador de descartes refleja la rotación.
        for total in [63usize, 64, 65] {
            let expected_dropped = total.saturating_sub(MAX_FACTS_PER_OPERATION) as u64;
            for conf_at in [0usize, total / 2, total - 1] {
                let mut c = Correlator::new();
                for idx in 0..total {
                    let kind = if idx == conf_at {
                        DomainKind::Confirmed
                    } else {
                        DomainKind::Rejected
                    };
                    feed(&mut c, "ext-1", "op-1", kind);
                }
                let view = c.operation(&inst("ext-1"), &op("op-1")).unwrap();
                assert_eq!(
                    view.state,
                    OperationState::Conflict,
                    "total={total} conf_at={conf_at}"
                );
                assert_eq!(
                    view.conflict_reasons,
                    vec!["confirmation_and_rejection"],
                    "total={total} conf_at={conf_at}"
                );
                assert!(view.has_confirmation() && view.has_rejection());
                assert_eq!(
                    view.facts.len(),
                    total.min(MAX_FACTS_PER_OPERATION),
                    "total={total} conf_at={conf_at}"
                );
                assert_eq!(c.dropped_counts().1, expected_dropped, "total={total}");
            }
        }
    }

    #[test]
    fn rotation_with_acceptance_and_both_reasons_at_65() {
        // DoD caso aceptado: aceptación antigua + 64 rechazos sigue
        // siendo visible_acceptance_and_rejection.
        let mut c = Correlator::new();
        feed(&mut c, "ext-1", "op-acc", DomainKind::Accepted);
        feed_many(&mut c, "ext-1", "op-acc", DomainKind::Rejected, 64);
        let view = c.operation(&inst("ext-1"), &op("op-acc")).unwrap();
        assert_eq!(view.state, OperationState::Conflict);
        assert_eq!(
            view.conflict_reasons,
            vec!["visible_acceptance_and_rejection"]
        );
        assert!(view.has_acceptance() && view.has_rejection());
        assert_eq!(view.facts.len(), MAX_FACTS_PER_OPERATION);
        // Las dos razones juntas sobreviven en cualquier orden.
        for order in [
            vec![DomainKind::Accepted, DomainKind::Confirmed],
            vec![DomainKind::Confirmed, DomainKind::Accepted],
            vec![
                DomainKind::Rejected,
                DomainKind::Confirmed,
                DomainKind::Accepted,
            ],
        ] {
            let mut c = Correlator::new();
            let head = order.len();
            for kind in &order {
                feed(&mut c, "ext-1", "op-both", *kind);
            }
            // Rellena con rechazos hasta 65 hechos en total: sin
            // rechazo no hay contradicción que conservar.
            let filler = DomainKind::Rejected;
            feed_many(&mut c, "ext-1", "op-both", filler, 65 - head);
            let view = c.operation(&inst("ext-1"), &op("op-both")).unwrap();
            assert_eq!(view.state, OperationState::Conflict, "order={order:?}");
            assert_eq!(
                view.conflict_reasons,
                vec![
                    "confirmation_and_rejection",
                    "visible_acceptance_and_rejection"
                ],
                "order={order:?}"
            );
            assert_eq!(view.facts.len(), MAX_FACTS_PER_OPERATION);
            assert_eq!(c.dropped_counts().1, 1);
        }
    }

    #[test]
    fn rotation_without_contradiction_makes_no_false_conflict() {
        // DoD control sin contradicción: 65 hechos de una sola
        // clase conservan su veredicto simple, sin conflicto.
        for (kind, expected) in [
            (DomainKind::Rejected, OperationState::Rejected),
            (DomainKind::Confirmed, OperationState::Confirmed),
            (DomainKind::Accepted, OperationState::Pending),
        ] {
            let mut c = Correlator::new();
            feed_many(&mut c, "ext-1", "op-ctl", kind, 65);
            let view = c.operation(&inst("ext-1"), &op("op-ctl")).unwrap();
            assert_eq!(view.state, expected, "kind={kind:?}");
            assert!(view.conflict_reasons.is_empty(), "kind={kind:?}");
            assert_eq!(view.facts.len(), MAX_FACTS_PER_OPERATION);
            assert_eq!(c.dropped_counts().1, 1);
        }
        // Confirmado sin rechazo tras rotar: sigue confirmado.
        let mut c = Correlator::new();
        feed(&mut c, "ext-1", "op-ok", DomainKind::Accepted);
        feed_many(&mut c, "ext-1", "op-ok", DomainKind::Confirmed, 64);
        let view = c.operation(&inst("ext-1"), &op("op-ok")).unwrap();
        assert_eq!(view.state, OperationState::Confirmed);
        assert!(view.conflict_reasons.is_empty());
    }

    #[test]
    fn rotation_keeps_homonym_other_instance_independent() {
        // AC#3: el detalle conserva su límite y el mismo ID de
        // operación en otra instancia sigue independiente.
        let mut c = Correlator::new();
        feed(&mut c, "ext-1", "op-1", DomainKind::Confirmed);
        feed_many(&mut c, "ext-1", "op-1", DomainKind::Rejected, 64);
        let other = feed(&mut c, "ext-2", "op-1", DomainKind::Rejected);
        assert!(!other.history_incomplete);
        assert_eq!(other.state, OperationState::Rejected);
        assert!(other.conflict_reasons.is_empty());
        assert_eq!(other.facts.len(), 1);
        let view = c.operation(&inst("ext-1"), &op("op-1")).unwrap();
        assert_eq!(view.state, OperationState::Conflict);
        assert_eq!(view.facts.len(), MAX_FACTS_PER_OPERATION);
        let other = c.operation(&inst("ext-2"), &op("op-1")).unwrap();
        assert_eq!(other.state, OperationState::Rejected);
        assert_eq!(c.dropped_counts().1, 1);
        // La instantánea declara el descarte y el conflicto.
        let json = c.render_snapshot_json();
        assert!(json.contains("\"dropped_facts\":1"), "json={json}");
        assert!(json.contains("\"state\":\"conflict\""), "json={json}");
    }

    fn mcp_target(server: &str, name: &str, motive: &str) -> String {
        format!(
            "/domain/facts?instance=inst-1&operation=op-9&kind=rejected&src_server={}&src_name={}&src_version=1.0&src_resource={}&src_motive={}",
            percent_encode(server),
            percent_encode(name),
            percent_encode("app://rejections/op-9"),
            percent_encode(motive),
        )
    }

    #[test]
    fn mcp_provenance_kept_per_fact_with_same_local_id() {
        // AC#1+#3 (BEG-061): dos productores con el mismo id local
        // y distinto emisor completo quedan separados por hecho,
        // con recurso y motivo autorizado, en la consulta de
        // sesión del correlador.
        let mut c = Correlator::new();
        c.ingest(parse_fact_query(&mcp_target("srv", "svc-a", "motivo alpha & más")).unwrap());
        c.ingest(parse_fact_query(&mcp_target("srv", "svc-b", "motivo-beta")).unwrap());
        c.ingest_attributed(inst("inst-1"), op("op-9"), DomainKind::Accepted);
        let view = c.operation(&inst("inst-1"), &op("op-9")).unwrap();
        assert_eq!(view.facts.len(), 3);
        let first = view.facts[0].provenance.as_ref().unwrap();
        assert_eq!(first.server_id, "srv");
        assert_eq!(first.server_name.as_deref(), Some("svc-a"));
        assert_eq!(first.resource_uri.as_deref(), Some("app://rejections/op-9"));
        assert_eq!(first.motive.as_deref(), Some("motivo alpha & más"));
        let second = view.facts[1].provenance.as_ref().unwrap();
        assert_eq!(second.server_id, "srv");
        assert_eq!(second.server_name.as_deref(), Some("svc-b"));
        assert_eq!(second.motive.as_deref(), Some("motivo-beta"));
        assert_eq!(view.facts[2].provenance, None);
        let json = view.to_json();
        assert!(json.contains("\"motive\":\"motivo alpha & más\""), "json={json}");
        // Sin procedencia el hecho conserva su forma histórica.
        assert!(json.contains("{\"kind\":\"accepted\",\"arrival\":3}"), "json={json}");
        let snap = c.render_snapshot_json();
        assert!(snap.contains("\"server_name\":\"svc-a\""), "snap={snap}");
        assert!(snap.contains("\"server_name\":\"svc-b\""), "snap={snap}");
    }

    #[test]
    fn ambiguous_and_mismatch_declarations_stay_unattributed() {
        // AC#3 (BEG-061): sin emisor/recurso inequívoco el hecho
        // queda sin asociar, declarado, y jamás conserva el
        // motivo ajeno ni toca la operación.
        let mut c = Correlator::new();
        let ambiguous = "/domain/facts?instance=inst-1&operation=op-9&src_outcome=ambiguous&src_server=srv&src_name=svc-a&src_resource=app%3A%2F%2Frejections%2Fop-9&src_motive=no-debe-quedar";
        match parse_fact_query(ambiguous).unwrap() {
            FactReception::Unattributed {
                kind,
                reason,
                provenance,
                ..
            } => {
                assert_eq!(kind, None);
                assert_eq!(reason, UnattributedReason::AmbiguousEmitter);
                let p = provenance.unwrap();
                assert_eq!(p.server_id, "srv");
                assert_eq!(p.motive, None);
            }
            other => panic!("esperaba sin atribuir ambigua, llegó {other:?}"),
        }
        c.ingest(parse_fact_query(ambiguous).unwrap());
        assert!(c.operations().is_empty());
        let mismatch = "/domain/facts?instance=inst-1&operation=op-9&kind=rejected&src_outcome=mismatch&src_server=srv&src_name=svc-a&src_motive=tampoco";
        match parse_fact_query(mismatch).unwrap() {
            FactReception::Unattributed { kind, reason, .. } => {
                assert_eq!(kind, Some(DomainKind::Rejected));
                assert_eq!(reason, UnattributedReason::ProvenanceMismatch);
            }
            other => panic!("esperaba sin atribuir por mismatch, llegó {other:?}"),
        }
        c.ingest(parse_fact_query(mismatch).unwrap());
        assert!(c.operations().is_empty());
        assert_eq!(c.unattributed().len(), 2);
        let snap = c.render_snapshot_json();
        assert!(snap.contains("\"reason\":\"ambiguous_emitter\""), "snap={snap}");
        assert!(snap.contains("\"reason\":\"provenance_mismatch\""), "snap={snap}");
        assert!(snap.contains("\"kind\":null"), "snap={snap}");
        assert!(!snap.contains("no-debe-quedar"), "snap={snap}");
        assert!(!snap.contains("tampoco"), "snap={snap}");
        // Procedencia incompleta (sin src_server) tampoco asocia.
        let incomplete =
            "/domain/facts?instance=inst-1&operation=op-9&kind=rejected&src_resource=app%3A%2F%2Fx";
        match parse_fact_query(incomplete).unwrap() {
            FactReception::Unattributed { reason, provenance, .. } => {
                assert_eq!(reason, UnattributedReason::AmbiguousEmitter);
                assert_eq!(provenance, None);
            }
            other => panic!("esperaba ambigua incompleta, llegó {other:?}"),
        }
    }

    #[test]
    fn src_motive_is_truncated_depurated() {
        // AC#1 (BEG-061): la referencia al motivo se conserva
        // acotada, sin cargas completas del servidor remoto.
        let long = "a".repeat(250);
        let mut c = Correlator::new();
        c.ingest(parse_fact_query(&mcp_target("srv", "svc-a", &long)).unwrap());
        let view = c.operation(&inst("inst-1"), &op("op-9")).unwrap();
        let motive = view.facts[0].provenance.as_ref().unwrap().motive.clone().unwrap();
        assert_eq!(motive.chars().count(), MAX_SRC_MOTIVE);
    }

    #[test]
    fn provenance_survives_beg040_rotation() {
        // BEG-061 sobre BEG-040: al rotar el detalle, el último
        // representante de la clase conserva su procedencia real.
        let mut c = Correlator::new();
        for i in 0..70 {
            let target = mcp_target("srv", "svc-a", &format!("motivo-{i}"));
            c.ingest(parse_fact_query(&target).unwrap());
        }
        let view = c.operation(&inst("inst-1"), &op("op-9")).unwrap();
        assert_eq!(view.state, OperationState::Rejected);
        assert_eq!(view.facts.len(), MAX_FACTS_PER_OPERATION);
        let motive_of = |idx: usize| {
            view.facts[idx]
                .provenance
                .as_ref()
                .and_then(|p| p.motive.clone())
        };
        assert_eq!(motive_of(0).as_deref(), Some("motivo-6"));
        assert_eq!(motive_of(63).as_deref(), Some("motivo-69"));
    }

    #[test]
    fn src_identity_64_keeps_full_name_and_65_is_rejected_not_truncated() {
        // AC1/DoD (BEG-083): 64 caracteres es el nombre completo;
        // 65 no se trunca en silencio a los mismos 64, se rechaza
        // de forma explícita como emisor ambiguo.
        let name64 = "a".repeat(64);
        match parse_fact_query(&mcp_target("srv", &name64, "motivo")).unwrap() {
            FactReception::Attributed { provenance, .. } => {
                let p = provenance.expect("procedencia completa a 64");
                assert_eq!(p.server_name.as_deref(), Some(name64.as_str()));
            }
            other => panic!("64 debe atribuir, llegó {other:?}"),
        }
        for suffix in ["b", "c"] {
            let name65 = format!("{name64}{suffix}");
            assert_eq!(name65.chars().count(), 65);
            match parse_fact_query(&mcp_target("srv", &name65, "motivo-ajeno")).unwrap() {
                FactReception::Unattributed {
                    reason,
                    provenance,
                    ..
                } => {
                    assert_eq!(reason, UnattributedReason::AmbiguousEmitter);
                    assert_eq!(provenance, None, "el exceso no conserva forma abreviada");
                }
                other => panic!("65 debe rechazarse explícito, llegó {other:?}"),
            }
        }
        // El exceso en el id local o en la versión también se
        // rechaza; ninguno se abrevia a un homónimo de 64.
        let long_id = "s".repeat(65);
        match parse_fact_query(&mcp_target(&long_id, "svc-a", "m")).unwrap() {
            FactReception::Unattributed { reason, .. } => {
                assert_eq!(reason, UnattributedReason::AmbiguousEmitter);
            }
            other => panic!("id 65 debe rechazarse, llegó {other:?}"),
        }
        let long_version = "v".repeat(65);
        let target = format!(
            "/domain/facts?instance=inst-1&operation=op-9&kind=rejected&src_server=srv&src_name=svc-a&src_version={}&src_resource={}",
            percent_encode(&long_version),
            percent_encode("app://rejections/op-9"),
        );
        match parse_fact_query(&target).unwrap() {
            FactReception::Unattributed { reason, .. } => {
                assert_eq!(reason, UnattributedReason::AmbiguousEmitter);
            }
            other => panic!("versión 65 debe rechazarse, llegó {other:?}"),
        }
        let long_resource = format!("app://{}", "r".repeat(251));
        assert_eq!(long_resource.chars().count(), 257);
        let target = format!(
            "/domain/facts?instance=inst-1&operation=op-9&kind=rejected&src_server=srv&src_name=svc-a&src_version=1.0&src_resource={}",
            percent_encode(&long_resource),
        );
        match parse_fact_query(&target).unwrap() {
            FactReception::Unattributed { reason, .. } => {
                assert_eq!(reason, UnattributedReason::AmbiguousEmitter);
            }
            other => panic!("recurso 257 debe rechazarse, llegó {other:?}"),
        }
    }

    #[test]
    fn homonym_same_prefix_producers_do_not_mix_facts() {
        // AC3 (BEG-083): dos productores cuyo nombre completo solo
        // difiere tras el carácter 64 no comparten operación ni
        // una procedencia abreviada: ambos quedan sin atribuir.
        let prefix = "p".repeat(64);
        let mut c = Correlator::new();
        for suffix in ["x", "y"] {
            let name = format!("{prefix}{suffix}");
            c.ingest(parse_fact_query(&mcp_target("srv", &name, "motivo")).unwrap());
        }
        assert!(c.operations().is_empty(), "ops={:?}", c.operations());
        assert_eq!(c.unattributed().len(), 2);
        let snap = c.render_snapshot_json();
        assert!(!snap.contains(&prefix), "snap={snap}");
    }

    #[test]
    fn evicted_operation_reentry_after_1025_keys_signals_incomplete_history() {
        // AC2/DoD (BEG-083): tras expulsar la operación al llenar
        // las 1024 claves, su reaparición no se trata como nueva:
        // la vista declara historia incompleta.
        let mut c = Correlator::new();
        feed(&mut c, "ext-1", "op-victim", DomainKind::Confirmed);
        for i in 0..1025 {
            feed(&mut c, "ext-1", &format!("op-fill-{i}"), DomainKind::Accepted);
        }
        assert!(c.operation(&inst("ext-1"), &op("op-victim")).is_none());
        assert!(c.dropped_counts().0 >= 1);
        let view = feed(&mut c, "ext-1", "op-victim", DomainKind::Accepted);
        assert!(view.history_incomplete);
        assert_eq!(view.facts.len(), 1);
        let json = view.to_json();
        assert!(
            json.contains("\"history_incomplete\":true"),
            "reingreso debe señalar historia incompleta: {json}"
        );
        let snap = c.render_snapshot_json();
        assert!(snap.contains("\"dropped_evicted_fingerprints\""), "snap={snap}");
        // Una clave realmente nueva no nace incompleta.
        let fresh = feed(&mut c, "ext-1", "op-brand-new", DomainKind::Accepted);
        assert!(!fresh.history_incomplete);
        assert!(
            fresh.to_json().contains("\"history_incomplete\":false"),
            "clave nueva no debe marcarse: {}",
            fresh.to_json()
        );
        // La marca persiste en la encarnación reingresada y la
        // consulta posterior la sigue declarando.
        let again = feed(&mut c, "ext-1", "op-victim", DomainKind::Rejected);
        assert!(again.history_incomplete);
        assert!(c
            .operation(&inst("ext-1"), &op("op-victim"))
            .unwrap()
            .history_incomplete);
        // Si vuelve a expulsarse y a reaparecer, se marca otra vez.
        for i in 0..1025 {
            feed(&mut c, "ext-1", &format!("op-refill-{i}"), DomainKind::Accepted);
        }
        assert!(c.operation(&inst("ext-1"), &op("op-victim")).is_none());
        let third = feed(&mut c, "ext-1", "op-victim", DomainKind::Confirmed);
        assert!(third.history_incomplete);
        assert_eq!(third.facts.len(), 1);
    }

    #[test]
    fn evicted_fingerprint_is_per_instance_not_per_operation_only() {
        // AC2+AC3: la huella es de (instancia, operación); la
        // misma operación en otra instancia homónima no hereda
        // la marca ni mezcla hechos con la expulsada.
        let mut c = Correlator::new();
        feed(&mut c, "ext-1", "op-1", DomainKind::Confirmed);
        for i in 0..1025 {
            feed(&mut c, "ext-1", &format!("op-fill-{i}"), DomainKind::Accepted);
        }
        let other = feed(&mut c, "ext-2", "op-1", DomainKind::Rejected);
        assert!(!other.history_incomplete);
        assert_eq!(other.state, OperationState::Rejected);
        assert_eq!(other.facts.len(), 1);
        assert!(
            other.to_json().contains("\"history_incomplete\":false"),
            "otra instancia no hereda la expulsión: {}",
            other.to_json()
        );
        let again = feed(&mut c, "ext-1", "op-1", DomainKind::Accepted);
        assert!(again.history_incomplete);
        assert!(
            again.to_json().contains("\"history_incomplete\":true"),
            "la expulsada sí la conserva: {}",
            again.to_json()
        );
        // Y la homónima sigue conservando solo lo suyo.
        let other = c.operation(&inst("ext-2"), &op("op-1")).unwrap();
        assert_eq!(other.facts.len(), 1);
        assert_eq!(other.state, OperationState::Rejected);
    }

    #[test]
    fn rotation_27_head_permutations_preserve_verdict_at_65() {
        // DoD (BEG-083): las 27 ternas de clases como hechos
        // iniciales, completadas con rechazos hasta 65, conservan
        // el conflicto que el conjunto completo determina. La
        // rotación intra-operación nunca expulsa el último
        // representante de una clase (BEG-040).
        let kinds = [
            DomainKind::Accepted,
            DomainKind::Confirmed,
            DomainKind::Rejected,
        ];
        let mut cases = 0;
        for a in kinds {
            for b in kinds {
                for d in kinds {
                    cases += 1;
                    let mut c = Correlator::new();
                    for kind in [a, b, d] {
                        feed(&mut c, "ext-1", "op-27", kind);
                    }
                    feed_many(&mut c, "ext-1", "op-27", DomainKind::Rejected, 62);
                    let view = c.operation(&inst("ext-1"), &op("op-27")).unwrap();
                    // Conjunto completo: la terna más el relleno
                    // de rechazos siempre contiene Rejected.
                    let (has_acc, has_conf) = (
                        [a, b, d].contains(&DomainKind::Accepted),
                        [a, b, d].contains(&DomainKind::Confirmed),
                    );
                    let mut expected_reasons: Vec<&'static str> = Vec::new();
                    if has_conf {
                        expected_reasons.push("confirmation_and_rejection");
                    }
                    if has_acc {
                        expected_reasons.push("visible_acceptance_and_rejection");
                    }
                    let expected_state = if expected_reasons.is_empty() {
                        OperationState::Rejected
                    } else {
                        OperationState::Conflict
                    };
                    assert_eq!(view.state, expected_state, "terna={a:?},{b:?},{d:?}");
                    assert_eq!(view.conflict_reasons, expected_reasons, "terna={a:?},{b:?},{d:?}");
                    assert!(view.has_rejection());
                    assert_eq!(view.has_acceptance(), has_acc);
                    assert_eq!(view.has_confirmation(), has_conf);
                    assert_eq!(view.facts.len(), MAX_FACTS_PER_OPERATION);
                    assert_eq!(c.dropped_counts().1, 1);
                }
            }
        }
        assert_eq!(cases, 27);
    }

    #[test]
    fn retained_memory_is_bounded_under_mass_ingest_with_tombstones() {
        // AC2/DoD: la memoria máxima retenida está acotada por
        // las cotas constantes, incluidas las huellas de claves
        // expulsadas; ningún almacén crece con la ingesta.
        let mut c = Correlator::new();
        for i in 0..5000 {
            feed(&mut c, "inst-x", &format!("op-{i}"), DomainKind::Accepted);
        }
        for _ in 0..3000 {
            c.ingest_unattributed(
                DomainKind::Accepted,
                None,
                None,
                UnattributedReason::MissingOperation,
            );
        }
        assert!(c.operations().len() <= MAX_OPERATIONS);
        assert!(c.unattributed().len() <= MAX_UNATTRIBUTED);
        assert!(c.evicted_fingerprint_count() <= MAX_EVICTED_FINGERPRINTS);
        // Carga útil de huellas: 16 bytes por huella (u128),
        // nunca más que la cota multiplicada por ese tamaño.
        let fingerprint_bytes = c.evicted_fingerprint_count() * 16;
        assert!(fingerprint_bytes <= MAX_EVICTED_FINGERPRINTS * 16);
        // 5000 claves - 1024 retenidas = 3976 huellas vivas.
        assert_eq!(fingerprint_bytes, 3976 * 16);
        assert_eq!(c.dropped_evicted_fingerprints(), 0);
        for view in c.operations() {
            assert!(view.facts.len() <= MAX_FACTS_PER_OPERATION);
        }
        let snap = c.render_snapshot_json();
        assert!(snap.contains("\"dropped_evicted_fingerprints\":"), "snap={snap}");
        // Saturación del anillo: 6000 claves expulsan 4976
        // operaciones; solo caben 4096 huellas (65536 bytes de
        // carga útil) y las 880 restantes quedan contadas.
        let mut saturated = Correlator::new();
        for i in 0..6000 {
            feed(&mut saturated, "inst-y", &format!("op-{i}"), DomainKind::Accepted);
        }
        assert_eq!(saturated.evicted_fingerprint_count(), MAX_EVICTED_FINGERPRINTS);
        assert_eq!(
            saturated.evicted_fingerprint_count() * 16,
            MAX_EVICTED_FINGERPRINTS * 16
        );
        assert_eq!(saturated.dropped_evicted_fingerprints(), 880);
        assert_eq!(saturated.operations().len(), MAX_OPERATIONS);
    }
}
