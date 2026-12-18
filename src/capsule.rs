//! Cápsula de situación para agentes (BEG-124): resumen,
//! delta y referencias ampliables sobre la superficie MCP
//! existente, sin un segundo transporte.
//!
//! Una cápsula es una proyección acotada y etiquetada de la
//! explicación de salud (BEG-122) y de la situación incremental
//! que esta ya proyecta (BEG-121): cada elemento lleva siempre
//! su nivel y su base — `observed` (hecho, base `source`),
//! `deduced` (hipótesis, base `rule`), `verified` (base
//! `evidence`) o `absent` (desconocido declarado, con motivo) —
//! reusando el contrato `begira-observation` v1 (BEG-113) y el
//! registro de bases de BEG-108/BEG-112, sin segundo vocabulario
//! de niveles. Ningún elemento viaja sin nivel ni con la base
//! de otro nivel: el agente puede siempre distinguir hechos,
//! hipótesis y desconocidos.
//!
//! La cápsula nace ligada a UNA instancia de sesión y a UN
//! sujeto (los ejes discriminantes de BEG-120: aplicación,
//! ventana, PID y generación): la cabecera declara ambos, toda
//! referencia ampliable incorpora el sujeto en su huella, y
//! comparar dos cápsulas de sesiones o sujetos distintos es un
//! error declarado (`subject_mismatch` en la superficie MCP),
//! nunca una mezcla. Sin ventana u otro eje verificable no se
//! inventa identidad: la cápsula declara
//! `identity_unverifiable:<campo>` y ningún elemento de
//! situación afirma sujeto.
//!
//! Presupuesto: la cápsula completa es el documento que `serve`
//! entrega por `GET /v1/capsule` (acotado por las cotas de sus
//! productores: situación BEG-121 y errores BEG-122); el agente
//! consume páginas de resumen con `cursor` y `max_bytes`
//! declarados y amplía referencias una a una. La cabecera
//! declara `raw_context_bytes` (los bytes del contexto bruto
//! del que la cápsula se proyecta) para comparar el ahorro.
//! El resumen del flight recorder (BEG-123) solo entra como
//! elemento `verified` cuando quien llama aporta resúmenes ya
//! exportados con el fragmento `marcas` aprobado; sin esa
//! aprobación la cápsula declara el elemento `absent`
//! (`fragment_not_approved`), nunca un resumen sin aprobar.
//!
//! Proyección semántica para inferencia (BEG-141): una
//! pregunta de `crate::decision` referencia hoy un item por
//! su referencia opaca, y un modelo no puede comprender un
//! error desde esa referencia. `Capsule::project_semantics`
//! construye, por pregunta y solo para el item referenciado,
//! la proyección mínima relevante —categoría cerrada, estado
//! cerrado de la operación y, para errores, descripción
//! redactada con tokens de un vocabulario cerrado y la
//! duración medida— sin enviar el detalle completo ni el
//! resto de la cápsula. Ampliar la referencia exige la
//! autorización específica de ESTA sesión
//! (`SessionExpansionAuthorization`): sin ella, con otra
//! sesión, con otro nivel/base que el declarado, desde otra
//! revisión (lo impone el constructor del payload) o para
//! un item de otro sujeto, solo viajan la referencia y su
//! etiqueta nivel/base ya declaradas (`expanded:false` con
//! motivo cerrado), como hasta ahora. Ningún texto libre
//! del origen (nombre de la operación, servicio, enlaces de
//! dominio, ids de entidad, campos de factor ni el detalle)
//! entra en la proyección: lo que no casa con el vocabulario
//! o las etiquetas seguras cerradas se degrada a genérico
//! declarado (`error.generic`, `entity.other`, …), nunca se
//! copia. El nivel y la base se conservan tal cual del item
//! (BEG-107/BEG-112): proyectar jamás promociona a
//! `verified` —solo lo es lo que ya lo era por evidencia
//! aprobada (BEG-123)— y, con la identidad no verificable,
//! la afirmación de atribución de un error se suprime
//! (`unknown`). Contrato público nuevo y aditivo:
//! `SessionExpansionAuthorization`, `SemanticProjection`,
//! `Capsule::project_semantics` y `MAX_PROJECTION_BYTES`;
//! `build`/`page`/`item`/`to_json` no cambian. El consumo
//! en el transporte real es BEG-142.
//!
//! Novedades por revisión (BEG-150): complementa lo
//! anterior sobre el mismo protocolo, sin segundo sistema
//! de entrega ni protocolo nuevo. `Capsule::delta_since`
//! compara esta cápsula con la última revisión entregada
//! (`previous`, que conserva el llamante; este módulo no
//! retiene base alguna) y entrega SOLO las novedades que
//! modifican una hipótesis activa, cada una con su
//! revisión (`revision` = revisión de esta cápsula que la
//! presenta, y `subject_revision` = revisión del sujeto
//! afirmante en entidades/relaciones o `anchor_revision`
//! en evidencia, si aplica) y su origen (`origin` =
//! fuente de situación o de cobertura, productor del
//! factor o, en su defecto, `basis_id`). «Modificar una
//! hipótesis» es comprobable con los tipos existentes,
//! sin heurística añadida: un item es hipótesis si su
//! nivel es `deduced` en alguno de los dos lados
//! (`ObservationLevel::Deduced`, BEG-107/BEG-112), o si es
//! un error cuya atribución declarada es `deduced`; el
//! cambio es material si el item aparece o desaparece o
//! cambia nivel, base o atribución. Lo material sin
//! hipótesis y las reafirmaciones sin cambio material
//! (solo revisión del sujeto, fuente o detalle) no se
//! entregan: quedan contados en
//! `suppressed_without_hypothesis` y
//! `reaffirmed_without_material_change`, y la revisión
//! entregada avanza igualmente (`from_revision` →
//! `to_revision`). Otra sesión, otro sujeto o una base
//! futura son error declarado (`CapsuleDeltaError`),
//! nunca una mezcla. Ampliar una referencia entregada a
//! su contenido (resumen + detalle) exige la autorización
//! de ESTA sesión (`CapsuleDelta::expand`, la misma
//! `SessionExpansionAuthorization` de BEG-141) y la
//! cápsula en la revisión del delta: sin ella solo viajan
//! referencia y etiqueta con motivo cerrado, como en la
//! proyección semántica. Contrato nuevo y aditivo:
//! `DeltaChange`, `CapsuleDeltaEntry`, `CapsuleDelta`,
//! `CapsuleDeltaError`, `ExpandedReference` y
//! `Capsule::delta_since`; esquema `begira-capsule` v1
//! con `projection:"delta"` (como snapshot/delta de la
//! situación) y `build`/`page`/`item`/
//! `project_semantics`/`to_json` intactos para los
//! consumidores actuales (incluido el delta JSON de MCP,
//! que no cambia). El término de comparación de la
//! reducción es `raw_context_bytes`.

#![allow(dead_code)]

use crate::evidence::{json_string, AnomalySummary};
use crate::health::HealthExplanation;
use crate::jsonwire::{obj_get_int, obj_get_str, parse_json, Json};
use crate::ontology::{BasisRef, ObservationLevel};
use crate::situation::{SituationSnapshot, SourceStatus, SubjectKey};

/// Esquema propio de la cápsula. Sin literal de tarea en el
/// payload, como el sobre de observación (BEG-113).
pub const CAPSULE_SCHEMA: &str = "begira-capsule";
/// Versión del esquema de cápsula emitido aquí.
pub const CAPSULE_SCHEMA_VERSION: u32 = 1;
/// Elementos retenidos en una cápsula; el exceso se cuenta en
/// `items_truncated`, nunca se omite en silencio. Las cotas de
/// la situación (1024 entidades + 1024 relaciones) y de errores
/// (64 por clase) quedan muy por debajo.
pub const MAX_CAPSULE_ITEMS: usize = 4096;
/// Bytes máximos del documento de cápsula que la superficie
/// MCP acepta cachear; por encima se declara `capsule_too_large`.
pub const MAX_CAPSULE_BYTES: usize = 2_000_000;
/// Bytes máximos de la proyección semántica de UN item
/// (BEG-141); por encima la proyección se degrada a solo
/// referencia opaca (`proyeccion_excedida`).
pub const MAX_PROJECTION_BYTES: usize = 1024;

fn fnv1a(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn digest(parts: &[&str]) -> String {
    format!("{:016x}", fnv1a(&parts.join("\u{1f}")))
}

fn basis_triple(basis: &BasisRef) -> String {
    format!(
        "\"basis_kind\":{},\"basis_id\":{},\"basis\":{}",
        json_string(basis.kind().as_str()),
        json_string(basis.id()),
        json_string(&basis.render())
    )
}

fn level_label(level: Option<ObservationLevel>) -> &'static str {
    match level {
        Some(level) => level.as_str(),
        None => "absent",
    }
}

/// Un elemento de la cápsula, siempre etiquetado. `summary` y
/// `detail` son fragmentos JSON (objetos sin llaves) ya
/// renderizados por el productor del que se proyecta.
#[derive(Clone, Debug, PartialEq)]
pub struct CapsuleItem {
    /// Referencia ampliable estable dentro de esta cápsula:
    /// incorpora sesión indirectamente vía sujeto (las
    /// referencias de situación llevan la huella del sujeto).
    pub reference: String,
    /// `entity` | `relation` | `facet` | `error` | `coverage`
    /// | `evidence` | `identity`.
    pub kind: &'static str,
    /// `None` = desconocido declarado (`absent` en el payload).
    pub level: Option<ObservationLevel>,
    pub basis: BasisRef,
    /// Motivo cerrado cuando `level` es `None`.
    pub absent_reason: Option<&'static str>,
    pub subject: Option<SubjectKey>,
    pub summary: String,
    pub detail: String,
}

impl CapsuleItem {
    fn label_fields(&self) -> String {
        let reason = match (&self.level, self.absent_reason) {
            (None, Some(reason)) => format!(",\"absent_reason\":{}", json_string(reason)),
            _ => String::new(),
        };
        format!(
            "\"ref\":{},\"kind\":{},\"level\":{},\"basis_kind\":{},\"basis_id\":{},\"basis\":{}{}",
            json_string(&self.reference),
            json_string(self.kind),
            json_string(level_label(self.level)),
            json_string(self.basis.kind().as_str()),
            json_string(self.basis.id()),
            json_string(&self.basis.render()),
            reason
        )
    }

    /// Render de resumen: etiqueta completa + campos de resumen.
    pub fn summary_json(&self) -> String {
        format!("{{{},{}}}", self.label_fields(), self.summary)
    }

    /// Render completo: etiqueta + resumen + detalle ampliable.
    pub fn to_json(&self) -> String {
        format!(
            "{{{},\"summary\":{{{}}},\"detail\":{{{}}}}}",
            self.label_fields(),
            self.summary,
            self.detail
        )
    }
}

/// Entradas ya tomadas: la explicación de salud proyectada
/// (BEG-122, con su situación BEG-121 dentro), la instancia de
/// la sesión fijada, el tamaño del contexto bruto del que se
/// proyecta y, solo si el fragmento `marcas` ya fue aprobado,
/// los resúmenes exportables del flight recorder (BEG-123).
/// `approved_evidence: None` = sin aprobación: ausencia
/// declarada, jamás un resumen.
pub struct CapsuleInputs<'a> {
    pub health: &'a HealthExplanation,
    pub session_instance: &'a str,
    pub raw_context_bytes: usize,
    pub approved_evidence: Option<&'a [AnomalySummary]>,
}

/// Cápsula completa ligada a una sesión y un sujeto.
#[derive(Clone, Debug, PartialEq)]
pub struct Capsule {
    pub session_instance: String,
    pub subject: Option<SubjectKey>,
    pub identity_unverifiable: Option<&'static str>,
    /// Revisión de la situación proyectada («a fecha de»).
    pub revision: u64,
    pub items: Vec<CapsuleItem>,
    pub items_truncated: usize,
    /// Bytes del contexto bruto (salud completa) del que esta
    /// cápsula se proyecta: el término de comparación.
    pub raw_context_bytes: usize,
    pub situation: SituationSnapshot,
}

fn push_item(items: &mut Vec<CapsuleItem>, truncated: &mut usize, item: CapsuleItem) {
    if items.len() >= MAX_CAPSULE_ITEMS {
        *truncated += 1;
    } else {
        items.push(item);
    }
}

fn facet_item(facet: &crate::health::Facet, subject: &Option<SubjectKey>) -> CapsuleItem {
    let (level, absent_reason) = match facet.absent_reason {
        Some(reason) => (None, Some(reason)),
        None => (Some(ObservationLevel::Observed), None),
    };
    let state = if level.is_some() { "present" } else { "absent" };
    let summary = match facet.absent_reason {
        Some(reason) => format!(
            "\"producer\":{},\"state\":\"absent\",\"reason\":{}",
            json_string(facet.producer),
            json_string(reason)
        ),
        None => format!(
            "\"producer\":{},\"state\":\"present\"",
            json_string(facet.producer)
        ),
    };
    CapsuleItem {
        reference: format!("f-{}", facet.producer),
        kind: "facet",
        level,
        basis: facet.basis.clone(),
        absent_reason,
        subject: subject.clone(),
        summary,
        detail: format!(
            "\"producer\":{},\"state\":{},\"fields\":{{{}}}",
            json_string(facet.producer),
            json_string(state),
            facet.fields
        ),
    }
}

fn error_item(
    error: &crate::health::AttributedError,
    attributed: bool,
    subject: &Option<SubjectKey>,
) -> CapsuleItem {
    // La existencia del error es observada en ambos casos; lo
    // ausente sin correspondencia es la atribución, declarada
    // dentro del resumen, no el nivel del elemento.
    let (attribution_level, attribution_basis) = if attributed {
        ("deduced", "health.attribution")
    } else {
        ("absent", "sin_correspondencia")
    };
    let summary = format!(
        "\"trace_id\":{},\"span_id\":{},\"name\":{},\"attribution\":{},\"attribution_level\":{},\"attribution_basis_id\":{}",
        json_string(&error.trace_id),
        json_string(&error.span_id),
        json_string(&error.span_name),
        json_string(error.attribution),
        json_string(attribution_level),
        json_string(attribution_basis)
    );
    let detail = format!(
        "{},\"service\":{},\"duration_ns\":{},\"domain_instance\":{},\"domain_operation\":{},\"attribution_level\":{},\"attribution_basis_id\":{}",
        summary,
        error
            .service
            .as_deref()
            .map(json_string)
            .unwrap_or_else(|| "null".to_string()),
        error.duration_ns,
        error
            .domain_instance
            .as_deref()
            .map(json_string)
            .unwrap_or_else(|| "null".to_string()),
        error
            .domain_operation
            .as_deref()
            .map(json_string)
            .unwrap_or_else(|| "null".to_string()),
        json_string(attribution_level),
        json_string(attribution_basis)
    );
    CapsuleItem {
        reference: format!("x-{}-{}", error.trace_id, error.span_id),
        kind: "error",
        level: Some(ObservationLevel::Observed),
        basis: BasisRef::source("health.trace_spans"),
        absent_reason: None,
        subject: subject.clone(),
        summary,
        detail,
    }
}

/// Construye la cápsula desde instantáneas ya tomadas, sin
/// lecturas nuevas. Orden determinista de elementos:
/// identidad (si falta), factores, entidades, relaciones,
/// errores, cobertura ausente y evidencia.
pub fn build(inputs: CapsuleInputs<'_>) -> Capsule {
    let health = inputs.health;
    let snapshot = &health.situation;
    let subject = SubjectKey::from_identity(&health.identity).ok();
    let mut items: Vec<CapsuleItem> = Vec::new();
    let mut truncated: usize = 0;

    if let Some(field) = health.identity_unverifiable {
        push_item(
            &mut items,
            &mut truncated,
            CapsuleItem {
                reference: "i-subject".to_string(),
                kind: "identity",
                level: None,
                basis: BasisRef::absent(field),
                absent_reason: Some(field),
                subject: None,
                summary: format!("\"unverifiable_field\":{}", json_string(field)),
                detail: format!(
                    "\"unverifiable_field\":{},\"identity\":{}",
                    json_string(field),
                    health.identity.to_json()
                ),
            },
        );
    }

    for facet in [
        &health.facet_process,
        &health.facet_queue,
        &health.facet_traces,
        &health.facet_obi,
    ] {
        push_item(&mut items, &mut truncated, facet_item(facet, &subject));
    }

    for view in &snapshot.entities {
        let subject_key = &view.entity.subject;
        let reference = format!(
            "e-{}",
            digest(&[
                subject_key.app_name.as_str(),
                subject_key.window_id.as_str(),
                &subject_key.pid.to_string(),
                &subject_key.generation.to_string(),
                view.entity.kind.as_str(),
                view.entity.id.as_str(),
            ])
        );
        push_item(
            &mut items,
            &mut truncated,
            CapsuleItem {
                reference,
                kind: "entity",
                level: Some(view.level),
                basis: view.basis.clone(),
                absent_reason: None,
                subject: Some(subject_key.clone()),
                summary: format!(
                    "\"entity_kind\":{},\"entity_id\":{},\"subject_revision\":{},\"source\":{}",
                    json_string(view.entity.kind.as_str()),
                    json_string(view.entity.id.as_str()),
                    view.revision,
                    json_string(view.source.as_str())
                ),
                detail: format!("\"view\":{}", view.to_json()),
            },
        );
    }

    for view in &snapshot.relations {
        let reference = format!(
            "r-{}",
            digest(&[
                view.from.subject.app_name.as_str(),
                view.from.subject.window_id.as_str(),
                &view.from.subject.pid.to_string(),
                &view.from.subject.generation.to_string(),
                view.from.kind.as_str(),
                view.from.id.as_str(),
                view.kind.as_str(),
                view.to.kind.as_str(),
                view.to.id.as_str(),
            ])
        );
        push_item(
            &mut items,
            &mut truncated,
            CapsuleItem {
                reference,
                kind: "relation",
                level: Some(view.level),
                basis: view.basis.clone(),
                absent_reason: None,
                subject: Some(view.from.subject.clone()),
                summary: format!(
                    "\"from_kind\":{},\"from_id\":{},\"relation_kind\":{},\"to_kind\":{},\"to_id\":{},\"subject_revision\":{},\"source\":{}",
                    json_string(view.from.kind.as_str()),
                    json_string(view.from.id.as_str()),
                    json_string(view.kind.as_str()),
                    json_string(view.to.kind.as_str()),
                    json_string(view.to.id.as_str()),
                    view.revision,
                    json_string(view.source.as_str())
                ),
                detail: format!("\"view\":{}", view.to_json()),
            },
        );
    }

    for error in &health.attributed_errors {
        push_item(
            &mut items,
            &mut truncated,
            error_item(error, true, &subject),
        );
    }
    for error in &health.unattributed_errors {
        push_item(
            &mut items,
            &mut truncated,
            error_item(error, false, &subject),
        );
    }

    for coverage in &snapshot.coverage {
        if coverage.status == SourceStatus::Missing {
            push_item(
                &mut items,
                &mut truncated,
                CapsuleItem {
                    reference: format!("c-{}", coverage.source.as_str()),
                    kind: "coverage",
                    level: None,
                    basis: BasisRef::absent("fuente_ausente"),
                    absent_reason: Some("fuente_ausente"),
                    subject: subject.clone(),
                    summary: format!(
                        "\"source\":{},\"status\":\"missing\",\"last_seq\":{}",
                        json_string(coverage.source.as_str()),
                        coverage
                            .last_seq
                            .map(|seq| seq.to_string())
                            .unwrap_or_else(|| "null".to_string())
                    ),
                    detail: format!("\"coverage\":{}", coverage.to_json()),
                },
            );
        }
    }

    match inputs.approved_evidence {
        None => push_item(
            &mut items,
            &mut truncated,
            CapsuleItem {
                reference: "v-absent".to_string(),
                kind: "evidence",
                level: None,
                basis: BasisRef::absent("fragment_not_approved"),
                absent_reason: Some("fragment_not_approved"),
                subject: subject.clone(),
                summary: "\"state\":\"absent\"".to_string(),
                detail: "\"state\":\"absent\",\"required_fragment\":\"marcas\"".to_string(),
            },
        ),
        Some(summaries) if summaries.is_empty() => push_item(
            &mut items,
            &mut truncated,
            CapsuleItem {
                reference: "v-absent".to_string(),
                kind: "evidence",
                level: None,
                basis: BasisRef::absent("sin_anomalias_aprobadas"),
                absent_reason: Some("sin_anomalias_aprobadas"),
                subject: subject.clone(),
                summary: "\"state\":\"absent\"".to_string(),
                detail: "\"state\":\"absent\",\"required_fragment\":\"marcas\"".to_string(),
            },
        ),
        Some(summaries) => {
            for summary in summaries {
                push_item(
                    &mut items,
                    &mut truncated,
                    CapsuleItem {
                        reference: format!("v-{}", summary.id),
                        kind: "evidence",
                        level: Some(ObservationLevel::Verified),
                        basis: BasisRef::evidence("capsule.approved_summary"),
                        absent_reason: None,
                        subject: subject.clone(),
                        summary: format!(
                            "\"anomaly_id\":{},\"scope\":{},\"anchor_revision\":{},\"anomaly_kind\":{}",
                            summary.id,
                            json_string(summary.scope.as_str()),
                            summary.anchor_revision,
                            json_string(&summary.anomaly_kind)
                        ),
                        detail: format!("\"summary\":{}", summary.to_json()),
                    },
                );
            }
        }
    }

    Capsule {
        session_instance: inputs.session_instance.to_string(),
        subject,
        identity_unverifiable: health.identity_unverifiable,
        revision: snapshot.revision,
        items,
        items_truncated: truncated,
        raw_context_bytes: inputs.raw_context_bytes,
        situation: snapshot.clone(),
    }
}

/// Rechazo declarado de una página de resumen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageError {
    /// `cursor` por encima del total de elementos.
    CursorOutOfRange { items_total: usize },
    /// Ni el primer elemento cabe en `max_bytes`: se declara el
    /// mínimo necesario en vez de entregar un elemento partido.
    PageTooSmall { min_bytes: usize },
}

impl PageError {
    pub fn code(&self) -> &'static str {
        match self {
            PageError::CursorOutOfRange { .. } => "cursor_out_of_range",
            PageError::PageTooSmall { .. } => "capsule_page_too_small",
        }
    }
}

/// Vocabulario cerrado de tokens de error reconocibles en
/// el nombre conservado de la operación (BEG-141): solo estos
/// segmentos exactos (en minúsculas, separados por no
/// alfanuméricos) pueden viajar como tokens; cualquier otro
/// segmento —incluido cualquier secreto— se descarta.
const ERROR_TOKEN_VOCABULARY: &[&str] = &[
    "timeout",
    "refused",
    "unavailable",
    "cancelled",
    "canceled",
    "invalid",
    "unauthorized",
    "forbidden",
    "conflict",
    "overloaded",
    "throttled",
    "reset",
    "unreachable",
    "denied",
    "permission",
    "decode",
    "overflow",
    "shutdown",
];

fn error_tokens(span_name: &str) -> Vec<&'static str> {
    let segments: Vec<String> = span_name
        .to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|segment| !segment.is_empty())
        .map(|segment| segment.to_string())
        .collect();
    let mut tokens: Vec<&'static str> = Vec::new();
    for token in ERROR_TOKEN_VOCABULARY {
        if segments.iter().any(|segment| segment == token) && !tokens.contains(token) {
            tokens.push(token);
        }
    }
    tokens.truncate(4);
    tokens
}

/// Etiqueta segura para viajar en una categoría: 1..=64
/// bytes, inicial alfanumérico y solo `[a-z0-9._-]` en
/// minúsculas. Todo lo demás degrada al genérico; ningún
/// valor con espacios, mayúsculas o símbolos viaja jamás.
fn safe_tag(value: &str) -> Option<&str> {
    if value.is_empty() || value.len() > 64 {
        return None;
    }
    if !value
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric())
    {
        return None;
    }
    if value
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '_' || c == '-')
    {
        Some(value)
    } else {
        None
    }
}

fn tag_category(prefix: &str, value: Option<&str>, fallback: &str) -> String {
    match value.and_then(safe_tag) {
        Some(tag) => format!("{prefix}.{tag}"),
        None => fallback.to_string(),
    }
}

fn fragment_object(fragment: &str) -> Option<Vec<(String, Json)>> {
    parse_json(&format!("{{{fragment}}}"))
        .ok()?
        .as_object()
        .map(|obj| obj.to_vec())
}

fn fragment_str<'a>(fragment: &'a Option<Vec<(String, Json)>>, key: &str) -> Option<&'a str> {
    fragment.as_ref().and_then(|obj| obj_get_str(obj, key))
}

/// Autorización específica de sesión para ampliar una
/// referencia opaca a su proyección semántica (BEG-141;
/// garantía de exportación solo aprobada de BEG-119): solo
/// vale para la instancia de sesión declarada al construirla;
/// cualquier otra sesión se trata como sin autorización.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionExpansionAuthorization {
    session_instance: String,
}

impl SessionExpansionAuthorization {
    /// Autorización para `session_instance`; `None` si el
    /// identificador es vacío, excede 128 bytes o lleva
    /// controles, comillas o barras invertidas.
    pub fn for_session(session_instance: &str) -> Option<Self> {
        if session_instance.is_empty()
            || session_instance.len() > 128
            || session_instance
                .chars()
                .any(|c| c < ' ' || c == '\u{7f}' || c == '"' || c == '\\')
        {
            None
        } else {
            Some(Self {
                session_instance: session_instance.to_string(),
            })
        }
    }

    pub fn session_instance(&self) -> &str {
        &self.session_instance
    }
}

/// Proyección semántica mínima de UN item para una pregunta
/// (BEG-141). Sin ampliar (`expanded:false`) solo viajan la
/// referencia y la etiqueta nivel/base declaradas, con el
/// motivo cerrado en `expand_denied_reason`. Ampliada,
/// `kind`/`category`/`state` son vocabulario cerrado y, en
/// errores, `error_description` es una plantilla fija con
/// tokens del vocabulario cerrado: ningún texto libre del
/// origen viaja en la proyección. `level`/`basis` se
/// conservan del item tal cual (proyectar no verifica).
#[derive(Clone, Debug, PartialEq)]
pub struct SemanticProjection {
    pub reference: String,
    pub level: Option<ObservationLevel>,
    pub basis: BasisRef,
    pub expanded: bool,
    pub expand_denied_reason: Option<&'static str>,
    pub kind: Option<&'static str>,
    pub category: Option<String>,
    pub state: Option<&'static str>,
    /// Tokens cerrados del nombre de la operación (errores).
    pub error_tokens: Vec<&'static str>,
    /// Descripción redactada del error (plantilla fija).
    pub error_description: Option<String>,
    /// Duración medida conservada del tramo, si la hay.
    pub duration_ns: Option<u64>,
}

impl SemanticProjection {
    /// Proyección sin ampliar: solo la referencia y su
    /// etiqueta declarada viajan, con el motivo cerrado.
    pub fn opaque_only(
        reference: String,
        level: Option<ObservationLevel>,
        basis: BasisRef,
        expand_denied_reason: &'static str,
    ) -> Self {
        Self {
            reference,
            level,
            basis,
            expanded: false,
            expand_denied_reason: Some(expand_denied_reason),
            kind: None,
            category: None,
            state: None,
            error_tokens: Vec::new(),
            error_description: None,
            duration_ns: None,
        }
    }

    pub fn to_json(&self) -> String {
        let mut parts: Vec<String> = vec![format!(
            "\"reference\":{},\"level\":{},\"basis_kind\":{},\"basis_id\":{},\"basis\":{},\"expanded\":{}",
            json_string(&self.reference),
            json_string(level_label(self.level)),
            json_string(self.basis.kind().as_str()),
            json_string(self.basis.id()),
            json_string(&self.basis.render()),
            self.expanded
        )];
        if self.expanded {
            if let Some(kind) = self.kind {
                parts.push(format!("\"kind\":{}", json_string(kind)));
            }
            if let Some(category) = &self.category {
                parts.push(format!("\"category\":{}", json_string(category)));
            }
            if let Some(state) = self.state {
                parts.push(format!("\"state\":{}", json_string(state)));
            }
            if let Some(description) = &self.error_description {
                let tokens: Vec<String> =
                    self.error_tokens.iter().map(|t| json_string(t)).collect();
                let duration = self
                    .duration_ns
                    .map(|d| d.to_string())
                    .unwrap_or_else(|| "null".to_string());
                parts.push(format!(
                    "\"error\":{{\"description\":{},\"tokens\":[{}],\"duration_ns\":{}}}",
                    json_string(description),
                    tokens.join(","),
                    duration
                ));
            }
        } else {
            let reason = self.expand_denied_reason.unwrap_or("sin_autorizacion");
            parts.push(format!("\"expand_denied_reason\":{}", json_string(reason)));
        }
        format!("{{{}}}", parts.join(","))
    }
}

/// Atribución declarada de un item de error, en vocabulario
/// cerrado (`deduced`/`absent`); `None` fuera de errores o
/// sin el campo. Es el subcampo deducido que la etiqueta
/// del item (`observed`) no expresa (BEG-122/BEG-141).
fn error_attribution_level(item: &CapsuleItem) -> Option<&'static str> {
    if item.kind != "error" {
        return None;
    }
    let summary = fragment_object(&item.summary);
    match fragment_str(&summary, "attribution_level") {
        Some("deduced") => Some("deduced"),
        Some("absent") => Some("absent"),
        _ => None,
    }
}

/// ¿El item afirma una hipótesis (BEG-150)? Comprobable con
/// los tipos existentes: nivel `deduced` (BEG-107/BEG-112)
/// o, en errores, atribución deducida declarada.
fn is_hypothesis(item: &CapsuleItem) -> bool {
    item.level == Some(ObservationLevel::Deduced)
        || error_attribution_level(item) == Some("deduced")
}

/// ¿El cambio entre dos versiones del mismo item es
/// material (BEG-150)? Solo nivel, base, tipo o atribución:
/// una revisión del sujeto mayor, otra fuente o un detalle
/// distinto sin tocarlos es una reafirmación.
fn material_change(previous: &CapsuleItem, current: &CapsuleItem) -> bool {
    previous.kind != current.kind
        || previous.level != current.level
        || previous.basis != current.basis
        || error_attribution_level(previous) != error_attribution_level(current)
}

/// Origen declarado de un item para su delta (BEG-150):
/// fuente de situación o de cobertura, productor del
/// factor, o en su defecto el `basis_id` registrado.
fn entry_origin(item: &CapsuleItem) -> String {
    let summary = fragment_object(&item.summary);
    if let Some(source) = fragment_str(&summary, "source") {
        return source.to_string();
    }
    if let Some(producer) = fragment_str(&summary, "producer") {
        return producer.to_string();
    }
    item.basis.id().to_string()
}

/// Revisión afirmante de un item para su delta (BEG-150):
/// `subject_revision` en entidades/relaciones,
/// `anchor_revision` en evidencia aprobada.
fn entry_subject_revision(item: &CapsuleItem) -> Option<u64> {
    let summary = fragment_object(&item.summary);
    let key = if item.kind == "evidence" {
        "anchor_revision"
    } else {
        "subject_revision"
    };
    summary
        .as_ref()
        .and_then(|obj| obj_get_int(obj, key))
        .and_then(|value| u64::try_from(value).ok())
}

/// Tipo de novedad de un delta de cápsula (BEG-150), con el
/// mismo vocabulario que el delta MCP existente
/// (`added`/`changed`/`removed` en `mcp.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeltaChange {
    Added,
    Changed,
    Removed,
}

impl DeltaChange {
    pub fn as_str(self) -> &'static str {
        match self {
            DeltaChange::Added => "added",
            DeltaChange::Changed => "changed",
            DeltaChange::Removed => "removed",
        }
    }
}

/// Una novedad entregada por [`Capsule::delta_since`]
/// (BEG-150): referencia, tipo y etiqueta nivel/base (la
/// actual; en `removed`, la última entregada), la revisión
/// de la cápsula que la presenta y su origen declarado.
/// Sin contenido: el detalle solo viaja ampliando la
/// referencia con autorización (`CapsuleDelta::expand`).
/// `previous_level`/`previous_basis` solo existen en
/// `changed`: el externo `None` dice «no había item» y el
/// interno `None` dice «había un ausente declarado».
#[derive(Clone, Debug, PartialEq)]
pub struct CapsuleDeltaEntry {
    pub change: DeltaChange,
    pub reference: String,
    pub kind: &'static str,
    pub level: Option<ObservationLevel>,
    pub basis: BasisRef,
    pub previous_level: Option<Option<ObservationLevel>>,
    pub previous_basis: Option<BasisRef>,
    /// Revisión de la cápsula que presenta la novedad
    /// (`to_revision` del delta; en `removed`, la primera
    /// revisión entregada donde el item ya no está).
    pub revision: u64,
    /// Revisión del sujeto afirmante (`subject_revision`)
    /// o `anchor_revision` en evidencia, si aplica.
    pub subject_revision: Option<u64>,
    /// Origen declarado (ver cabecera del módulo).
    pub origin: String,
}

impl CapsuleDeltaEntry {
    pub fn to_json(&self) -> String {
        let mut parts: Vec<String> = vec![format!(
            "\"change\":{},\"ref\":{},\"kind\":{},\"level\":{},\"basis_kind\":{},\"basis_id\":{},\"basis\":{},\"revision\":{},\"origin\":{}",
            json_string(self.change.as_str()),
            json_string(&self.reference),
            json_string(self.kind),
            json_string(level_label(self.level)),
            json_string(self.basis.kind().as_str()),
            json_string(self.basis.id()),
            json_string(&self.basis.render()),
            self.revision,
            json_string(&self.origin)
        )];
        if let Some(subject_revision) = self.subject_revision {
            parts.push(format!("\"subject_revision\":{subject_revision}"));
        }
        if let Some(previous_level) = self.previous_level {
            parts.push(format!(
                "\"previous_level\":{}",
                json_string(level_label(previous_level))
            ));
        }
        if let Some(previous_basis) = &self.previous_basis {
            parts.push(format!(
                "\"previous_basis_kind\":{},\"previous_basis_id\":{}",
                json_string(previous_basis.kind().as_str()),
                json_string(previous_basis.id())
            ));
        }
        format!("{{{}}}", parts.join(","))
    }
}

fn delta_entry(
    change: DeltaChange,
    current: Option<&CapsuleItem>,
    previous: Option<&CapsuleItem>,
    to_revision: u64,
) -> CapsuleDeltaEntry {
    let item = current.or(previous).expect("delta con algún lado");
    let (previous_level, previous_basis) = if change == DeltaChange::Changed {
        (
            previous.map(|item| item.level),
            previous.map(|item| item.basis.clone()),
        )
    } else {
        (None, None)
    };
    CapsuleDeltaEntry {
        change,
        reference: item.reference.clone(),
        kind: item.kind,
        level: item.level,
        basis: item.basis.clone(),
        previous_level,
        previous_basis,
        revision: to_revision,
        subject_revision: entry_subject_revision(item),
        origin: entry_origin(item),
    }
}

/// Rechazo declarado de [`Capsule::delta_since`] (BEG-150):
/// otro ámbito o una base por delante de la cápsula
/// actual. Nunca un delta mezclado ni parcial en silencio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CapsuleDeltaError {
    SessionMismatch {
        previous_session: String,
        current_session: String,
    },
    SubjectMismatch,
    BaselineAhead {
        previous_revision: u64,
        current_revision: u64,
    },
}

impl CapsuleDeltaError {
    pub fn code(&self) -> &'static str {
        match self {
            CapsuleDeltaError::SessionMismatch { .. } => "capsule_session_mismatch",
            CapsuleDeltaError::SubjectMismatch => "capsule_subject_mismatch",
            CapsuleDeltaError::BaselineAhead { .. } => "capsule_baseline_ahead",
        }
    }
}

/// Delta de cápsula entre la última revisión entregada y
/// la actual (BEG-150; contrato en la cabecera del
/// módulo). `entries` contiene solo las novedades con
/// cambio material que modifican una hipótesis activa, en
/// el orden de la cápsula actual y, al final, las
/// retiradas en el orden de la anterior (como el delta
/// MCP existente). Lo demás queda contado, nunca omitido
/// en silencio: `suppressed_without_hypothesis` (material
/// sin hipótesis en ningún lado) y
/// `reaffirmed_without_material_change` (el item cambió
/// sin tocar nivel, base, tipo ni atribución).
#[derive(Clone, Debug, PartialEq)]
pub struct CapsuleDelta {
    pub session_instance: String,
    pub subject: Option<SubjectKey>,
    pub from_revision: u64,
    pub to_revision: u64,
    pub entries: Vec<CapsuleDeltaEntry>,
    pub suppressed_without_hypothesis: usize,
    pub reaffirmed_without_material_change: usize,
    /// `raw_context_bytes` de la cápsula actual: el término
    /// bruto frente al que se mide la reducción.
    pub raw_context_bytes: usize,
}

/// Resultado de ampliar una referencia entregada a su
/// contenido (BEG-150). Sin ampliar (`expanded:false`)
/// solo viajan referencia, etiqueta nivel/base y la
/// revisión del delta, con el motivo cerrado en
/// `expand_denied_reason` (mismo patrón que la proyección
/// semántica de BEG-141); ampliada, `summary`/`detail`
/// son los fragmentos del item en la cápsula.
#[derive(Clone, Debug, PartialEq)]
pub struct ExpandedReference {
    pub reference: String,
    pub level: Option<ObservationLevel>,
    pub basis: BasisRef,
    pub expanded: bool,
    pub expand_denied_reason: Option<&'static str>,
    pub kind: Option<&'static str>,
    pub revision: u64,
    pub summary: Option<String>,
    pub detail: Option<String>,
}

impl ExpandedReference {
    fn denied(
        reference: String,
        level: Option<ObservationLevel>,
        basis: BasisRef,
        revision: u64,
        expand_denied_reason: &'static str,
    ) -> Self {
        Self {
            reference,
            level,
            basis,
            expanded: false,
            expand_denied_reason: Some(expand_denied_reason),
            kind: None,
            revision,
            summary: None,
            detail: None,
        }
    }

    pub fn to_json(&self) -> String {
        let mut parts: Vec<String> = vec![format!(
            "\"reference\":{},\"level\":{},\"basis_kind\":{},\"basis_id\":{},\"basis\":{},\"expanded\":{},\"revision\":{}",
            json_string(&self.reference),
            json_string(level_label(self.level)),
            json_string(self.basis.kind().as_str()),
            json_string(self.basis.id()),
            json_string(&self.basis.render()),
            self.expanded,
            self.revision
        )];
        if self.expanded {
            if let Some(kind) = self.kind {
                parts.push(format!("\"kind\":{}", json_string(kind)));
            }
            if let Some(summary) = &self.summary {
                parts.push(format!("\"summary\":{{{summary}}}"));
            }
            if let Some(detail) = &self.detail {
                parts.push(format!("\"detail\":{{{detail}}}"));
            }
        } else {
            let reason = self.expand_denied_reason.unwrap_or("sin_autorizacion");
            parts.push(format!("\"expand_denied_reason\":{}", json_string(reason)));
        }
        format!("{{{}}}", parts.join(","))
    }
}

impl CapsuleDelta {
    /// Documento del delta: mismo esquema `begira-capsule`
    /// v1 con `projection:"delta"`, ámbito, revisiones,
    /// contadores de supresión y entradas sin contenido.
    pub fn to_json(&self) -> String {
        let subject = match &self.subject {
            Some(key) => key.to_json(),
            None => "null".to_string(),
        };
        let entries: Vec<String> = self
            .entries
            .iter()
            .map(CapsuleDeltaEntry::to_json)
            .collect();
        format!(
            "{{\"schema\":{},\"schema_version\":{},\"projection\":\"delta\",\"session_instance\":{},\"subject\":{},\"from_revision\":{},\"to_revision\":{},\"changes_total\":{},\"suppressed_without_hypothesis\":{},\"reaffirmed_without_material_change\":{},\"raw_context_bytes\":{},\"entries\":[{}]}}",
            json_string(CAPSULE_SCHEMA),
            CAPSULE_SCHEMA_VERSION,
            json_string(&self.session_instance),
            subject,
            self.from_revision,
            self.to_revision,
            self.entries.len(),
            self.suppressed_without_hypothesis,
            self.reaffirmed_without_material_change,
            self.raw_context_bytes,
            entries.join(",")
        )
    }

    /// Amplía la referencia entregada `reference` a su
    /// contenido en `capsule` (BEG-150). Exige la
    /// autorización de ESTA sesión y que `capsule` sea la
    /// del delta (`revision` = `to_revision`, misma sesión
    /// y sujeto) con la etiqueta nivel/base que la entrada
    /// entregó: todo lo demás falla cerrado a solo
    /// referencia con motivo cerrado (`sin_autorizacion`,
    /// `sesion_no_coincide`, `referencia_no_entregada`,
    /// `revision_no_coincide`, `sujeto_no_coincide`,
    /// `referencia_retirada`, `referencia_no_encontrada`,
    /// `nivel_base_no_coincide`). Una referencia retirada
    /// no se amplía: su contenido ya no está en la cápsula
    /// actual. Los consumidores previos conservan
    /// `Capsule::item`/`page`/`project_semantics` intactos.
    pub fn expand(
        &self,
        capsule: &Capsule,
        reference: &str,
        authorization: Option<&SessionExpansionAuthorization>,
    ) -> ExpandedReference {
        let entry = self.entries.iter().find(|e| e.reference == reference);
        let (label_level, label_basis) = match entry {
            Some(entry) => (entry.level, entry.basis.clone()),
            None => (None, BasisRef::absent("referencia_no_entregada")),
        };
        let denied = |reason: &'static str| {
            ExpandedReference::denied(
                reference.to_string(),
                label_level,
                label_basis.clone(),
                self.to_revision,
                reason,
            )
        };
        let Some(authorization) = authorization else {
            return denied("sin_autorizacion");
        };
        if authorization.session_instance() != self.session_instance.as_str()
            || capsule.session_instance != self.session_instance
        {
            return denied("sesion_no_coincide");
        }
        let Some(entry) = entry else {
            return denied("referencia_no_entregada");
        };
        if capsule.revision != self.to_revision {
            return denied("revision_no_coincide");
        }
        if capsule.subject != self.subject {
            return denied("sujeto_no_coincide");
        }
        if entry.change == DeltaChange::Removed {
            return denied("referencia_retirada");
        }
        let Some(item) = capsule.item(reference) else {
            return denied("referencia_no_encontrada");
        };
        if item.level != entry.level || item.basis != entry.basis {
            return denied("nivel_base_no_coincide");
        }
        if item.subject != capsule.subject {
            return denied("sujeto_no_coincide");
        }
        ExpandedReference {
            reference: item.reference.clone(),
            level: item.level,
            basis: item.basis.clone(),
            expanded: true,
            expand_denied_reason: None,
            kind: Some(item.kind),
            revision: self.to_revision,
            summary: Some(item.summary.clone()),
            detail: Some(item.detail.clone()),
        }
    }
}

impl Capsule {
    /// Conteos por nivel: (observed, deduced, verified, absent).
    pub fn counts(&self) -> (usize, usize, usize, usize) {
        let mut counts = (0usize, 0usize, 0usize, 0usize);
        for item in &self.items {
            match item.level {
                Some(ObservationLevel::Observed) => counts.0 += 1,
                Some(ObservationLevel::Deduced) => counts.1 += 1,
                Some(ObservationLevel::Verified) => counts.2 += 1,
                None => counts.3 += 1,
            }
        }
        counts
    }

    /// Busca un elemento por su referencia dentro de ESTA
    /// cápsula: una referencia de otra sesión o sujeto no
    /// resuelve aquí (sin fuga entre identidades).
    pub fn item(&self, reference: &str) -> Option<&CapsuleItem> {
        self.items.iter().find(|item| item.reference == reference)
    }

    /// Proyección semántica mínima del item `reference` para
    /// una pregunta (BEG-141; contrato en la cabecera del
    /// módulo). Falla cerrado a solo referencia —motivo
    /// cerrado en `expand_denied_reason`— cuando falta la
    /// autorización de ESTA sesión (`sin_autorizacion`,
    /// `sesion_no_coincide`), la referencia no resuelve en
    /// esta cápsula (`referencia_no_encontrada`), el
    /// nivel/base declarados no son los del item
    /// (`nivel_base_no_coincide`), el item es de otro sujeto
    /// (`sujeto_no_coincide`) o la proyección excedería
    /// `MAX_PROJECTION_BYTES` (`proyeccion_excedida`). Con
    /// autorización emite solo categoría, estado y —en
    /// errores— descripción redactada cerrados, conservando
    /// el nivel/base del item sin promocionarlos jamás.
    /// Con la identidad no verificable (sin sujeto) la
    /// atribución de un error se suprime (`unknown`).
    pub fn project_semantics(
        &self,
        reference: &str,
        level: Option<ObservationLevel>,
        basis: &BasisRef,
        authorization: Option<&SessionExpansionAuthorization>,
    ) -> SemanticProjection {
        let opaque = |reason: &'static str| {
            SemanticProjection::opaque_only(reference.to_string(), level, basis.clone(), reason)
        };
        let Some(authorization) = authorization else {
            return opaque("sin_autorizacion");
        };
        if authorization.session_instance() != self.session_instance.as_str() {
            return opaque("sesion_no_coincide");
        }
        let Some(item) = self.item(reference) else {
            return opaque("referencia_no_encontrada");
        };
        if item.level != level || item.basis != *basis {
            return opaque("nivel_base_no_coincide");
        }
        if item.subject != self.subject {
            return opaque("sujeto_no_coincide");
        }
        let suppress_attribution = self.subject.is_none();
        let summary = fragment_object(&item.summary);
        let detail = fragment_object(&item.detail);
        let (category, state, tokens, description, duration_ns) = match item.kind {
            "error" => {
                let tokens = error_tokens(fragment_str(&summary, "name").unwrap_or(""));
                let category = if tokens.is_empty() {
                    "error.generic".to_string()
                } else {
                    format!("error.{}", tokens.join("."))
                };
                let state = if suppress_attribution {
                    "unknown"
                } else {
                    match fragment_str(&summary, "attribution_level") {
                        Some("deduced") => "attributed",
                        Some("absent") => "unattributed",
                        _ => "unknown",
                    }
                };
                let description = if tokens.is_empty() {
                    "error observado; detalle redactado (nombre de operación no incluido)"
                        .to_string()
                } else {
                    format!(
                        "error observado ({}); detalle redactado (nombre de operación no incluido)",
                        tokens.join(", ")
                    )
                };
                let duration_ns = detail
                    .as_ref()
                    .and_then(|obj| obj_get_int(obj, "duration_ns"))
                    .and_then(|value| u64::try_from(value).ok());
                (category, state, tokens, Some(description), duration_ns)
            }
            "facet" => {
                let category = match fragment_str(&summary, "producer") {
                    Some(producer @ ("process" | "pressure" | "traces" | "obi")) => {
                        format!("facet.{producer}")
                    }
                    _ => "facet.other".to_string(),
                };
                let state = if item.level.is_some() {
                    "present"
                } else {
                    "absent"
                };
                (category, state, Vec::new(), None, None)
            }
            "entity" => (
                tag_category(
                    "entity",
                    fragment_str(&summary, "entity_kind"),
                    "entity.other",
                ),
                "present",
                Vec::new(),
                None,
                None,
            ),
            "relation" => (
                tag_category(
                    "relation",
                    fragment_str(&summary, "relation_kind"),
                    "relation.other",
                ),
                "present",
                Vec::new(),
                None,
                None,
            ),
            "coverage" => (
                tag_category(
                    "coverage",
                    fragment_str(&summary, "source"),
                    "coverage.other",
                ),
                "missing",
                Vec::new(),
                None,
                None,
            ),
            "evidence" => {
                if item.level == Some(ObservationLevel::Verified) {
                    (
                        "evidence.approved_summary".to_string(),
                        "present",
                        Vec::new(),
                        None,
                        None,
                    )
                } else {
                    (
                        "evidence.absent".to_string(),
                        "absent",
                        Vec::new(),
                        None,
                        None,
                    )
                }
            }
            "identity" => (
                "identity.unverifiable".to_string(),
                "absent",
                Vec::new(),
                None,
                None,
            ),
            _ => ("other".to_string(), "unknown", Vec::new(), None, None),
        };
        let projection = SemanticProjection {
            reference: item.reference.clone(),
            level: item.level,
            basis: item.basis.clone(),
            expanded: true,
            expand_denied_reason: None,
            kind: Some(item.kind),
            category: Some(category),
            state: Some(state),
            error_tokens: tokens,
            error_description: description,
            duration_ns,
        };
        if projection.to_json().len() > MAX_PROJECTION_BYTES {
            return opaque("proyeccion_excedida");
        }
        projection
    }

    /// Novedades de ESTA cápsula respecto a la última
    /// revisión entregada (`previous`; BEG-150, contrato en
    /// la cabecera del módulo): solo los cambios materiales
    /// que modifican una hipótesis activa (nivel `deduced`
    /// en algún lado o atribución deducida de un error),
    /// cada uno con su revisión y su origen. Lo demás se
    /// cuenta en el delta y no se entrega. Otra sesión,
    /// otro sujeto o una `previous` de revisión futura son
    /// error declarado, nunca una mezcla; con la misma
    /// revisión el delta sale vacío y contado a cero.
    /// Comparación por identidad de referencia, como el
    /// delta MCP existente; este módulo no retiene la base.
    pub fn delta_since(&self, previous: &Capsule) -> Result<CapsuleDelta, CapsuleDeltaError> {
        if previous.session_instance != self.session_instance {
            return Err(CapsuleDeltaError::SessionMismatch {
                previous_session: previous.session_instance.clone(),
                current_session: self.session_instance.clone(),
            });
        }
        if previous.subject != self.subject {
            return Err(CapsuleDeltaError::SubjectMismatch);
        }
        if previous.revision > self.revision {
            return Err(CapsuleDeltaError::BaselineAhead {
                previous_revision: previous.revision,
                current_revision: self.revision,
            });
        }
        let mut previous_by_ref: std::collections::HashMap<&str, &CapsuleItem> =
            std::collections::HashMap::new();
        for item in &previous.items {
            previous_by_ref.insert(item.reference.as_str(), item);
        }
        let current_refs: std::collections::HashSet<&str> = self
            .items
            .iter()
            .map(|item| item.reference.as_str())
            .collect();
        let mut entries: Vec<CapsuleDeltaEntry> = Vec::new();
        let mut suppressed_without_hypothesis = 0usize;
        let mut reaffirmed_without_material_change = 0usize;
        for item in &self.items {
            match previous_by_ref.get(item.reference.as_str()) {
                None => {
                    if is_hypothesis(item) {
                        entries.push(delta_entry(
                            DeltaChange::Added,
                            Some(item),
                            None,
                            self.revision,
                        ));
                    } else {
                        suppressed_without_hypothesis += 1;
                    }
                }
                Some(previous_item) => {
                    if *previous_item == item {
                        continue;
                    }
                    if !material_change(previous_item, item) {
                        reaffirmed_without_material_change += 1;
                    } else if !is_hypothesis(previous_item) && !is_hypothesis(item) {
                        suppressed_without_hypothesis += 1;
                    } else {
                        entries.push(delta_entry(
                            DeltaChange::Changed,
                            Some(item),
                            Some(previous_item),
                            self.revision,
                        ));
                    }
                }
            }
        }
        for item in &previous.items {
            if current_refs.contains(item.reference.as_str()) {
                continue;
            }
            if is_hypothesis(item) {
                entries.push(delta_entry(
                    DeltaChange::Removed,
                    None,
                    Some(item),
                    self.revision,
                ));
            } else {
                suppressed_without_hypothesis += 1;
            }
        }
        Ok(CapsuleDelta {
            session_instance: self.session_instance.clone(),
            subject: self.subject.clone(),
            from_revision: previous.revision,
            to_revision: self.revision,
            entries,
            suppressed_without_hypothesis,
            reaffirmed_without_material_change,
            raw_context_bytes: self.raw_context_bytes,
        })
    }

    fn header_fields(&self) -> String {
        let (observed, deduced, verified, absent) = self.counts();
        let subject = match &self.subject {
            Some(key) => key.to_json(),
            None => "null".to_string(),
        };
        let unverifiable = match self.identity_unverifiable {
            Some(field) => format!(",\"identity_unverifiable\":{}", json_string(field)),
            None => String::new(),
        };
        let coverage: Vec<String> = self
            .situation
            .coverage
            .iter()
            .map(|row| row.to_json())
            .collect();
        format!(
            "\"schema\":{},\"schema_version\":{},\"session_instance\":{},\"subject\":{},\"revision\":{},\"counts\":{{\"observed\":{},\"deduced\":{},\"verified\":{},\"absent\":{}}},\"items_total\":{},\"items_truncated\":{},\"raw_context_bytes\":{},\"coverage\":[{}],\"counters\":{}{}",
            json_string(CAPSULE_SCHEMA),
            CAPSULE_SCHEMA_VERSION,
            json_string(&self.session_instance),
            subject,
            self.revision,
            observed,
            deduced,
            verified,
            absent,
            self.items.len() + self.items_truncated,
            self.items_truncated,
            self.raw_context_bytes,
            coverage.join(","),
            self.situation.counters.to_json(),
            unverifiable
        )
    }

    /// Documento completo: cabecera + elementos con detalle.
    /// Es lo que sirve `GET /v1/capsule`; el agente no lo
    /// consume entero: pagina el resumen y amplía por referencia.
    pub fn to_json(&self) -> String {
        let items: Vec<String> = self.items.iter().map(CapsuleItem::to_json).collect();
        format!(
            "{{{},\"items\":[{}]}}",
            self.header_fields(),
            items.join(",")
        )
    }

    fn render_page(&self, cursor: usize, kept: usize, next_cursor: Option<usize>) -> String {
        let items: Vec<String> = self.items[cursor..cursor + kept]
            .iter()
            .map(CapsuleItem::summary_json)
            .collect();
        let next = match next_cursor {
            Some(next) => next.to_string(),
            None => "null".to_string(),
        };
        format!(
            "{{{},\"cursor\":{},\"next_cursor\":{},\"items\":[{}]}}",
            self.header_fields(),
            cursor,
            next,
            items.join(",")
        )
    }

    /// Página de resúmenes desde `cursor` que no supera
    /// `max_bytes` (búsqueda binaria del mayor prefijo que
    /// cabe, como el presupuesto MCP). Nunca parte un elemento
    /// ni salta huecos: `next_cursor` apunta al siguiente no
    /// entregado y `null` declara el fin.
    pub fn page(&self, cursor: usize, max_bytes: usize) -> Result<String, PageError> {
        if cursor > self.items.len() {
            return Err(PageError::CursorOutOfRange {
                items_total: self.items.len() + self.items_truncated,
            });
        }
        if cursor == self.items.len() {
            return Ok(self.render_page(cursor, 0, None));
        }
        let remaining = self.items.len() - cursor;
        let mut lo = 0usize;
        let mut hi = remaining;
        while lo < hi {
            let mid = (lo + hi + 1) / 2;
            let next = if cursor + mid < self.items.len() {
                Some(cursor + mid)
            } else {
                None
            };
            if self.render_page(cursor, mid, next).len() <= max_bytes {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        if lo == 0 {
            let min_bytes = self.render_page(cursor, 1, None).len();
            return Err(PageError::PageTooSmall { min_bytes });
        }
        let next = if cursor + lo < self.items.len() {
            Some(cursor + lo)
        } else {
            None
        };
        Ok(self.render_page(cursor, lo, next))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::health::{AttributedError, Facet};
    use crate::jsonwire::{obj_get, obj_get_str, parse_json};
    use crate::ontology::BasisKind;
    use crate::process::{ObservedIdentity, ProcessIdentity};
    use crate::situation::{
        ApplyOutcome, EntityEvent, EntityId, EntityKind, RelationEvent, RelationKind, Situation,
        SituationEvent, SituationSnapshot, SourceId,
    };

    fn identity(app: &str, window: &str, pid: u32, generation: u64) -> ObservedIdentity {
        ObservedIdentity::new(
            Some(app.to_string()),
            Some(window.to_string()),
            ProcessIdentity {
                pid,
                start_ticks: Some(generation),
                scope: Some("/user.slice".to_string()),
                uid: Some(1000),
                cwd: None,
                exe: None,
            },
        )
    }

    fn src(name: &str) -> SourceId {
        SourceId::new(name).unwrap()
    }

    fn entity_event(
        source: &str,
        seq: u64,
        subject: ObservedIdentity,
        kind: &str,
        id: &str,
        revision: u64,
        level: ObservationLevel,
        basis: BasisRef,
    ) -> SituationEvent {
        SituationEvent::Entity(EntityEvent {
            source: src(source),
            seq,
            subject,
            kind: EntityKind::new(kind).unwrap(),
            id: EntityId::new(id).unwrap(),
            revision,
            level,
            basis,
        })
    }

    fn present_facet(producer: &'static str, basis_id: &'static str) -> Facet {
        Facet {
            producer,
            absent_reason: None,
            basis: BasisRef::source(basis_id),
            fields: "\"pid\":4242".to_string(),
        }
    }

    fn absent_facet(producer: &'static str, reason: &'static str) -> Facet {
        Facet {
            producer,
            absent_reason: Some(reason),
            basis: BasisRef::absent(reason),
            fields: String::new(),
        }
    }

    fn error(trace: &str, span: &str, attribution: &'static str) -> AttributedError {
        AttributedError {
            trace_id: trace.to_string(),
            span_id: span.to_string(),
            span_name: "error-oculto".to_string(),
            service: Some("app-a".to_string()),
            duration_ns: 12,
            attribution,
            domain_instance: None,
            domain_operation: None,
        }
    }

    /// Situación con una entidad observada, una verificada, una
    /// relación deducida y una segunda fuente declarada ausente.
    fn rich_health() -> HealthExplanation {
        let subject = identity("app-a", "win-1", 4242, 777);
        let mut situation = Situation::new();
        assert!(matches!(
            situation.declare_source(src("feed")),
            ApplyOutcome::Applied { .. }
        ));
        assert!(matches!(
            situation.declare_source(src("extra")),
            ApplyOutcome::Applied { .. }
        ));
        assert!(matches!(
            situation.apply(entity_event(
                "feed",
                1,
                subject.clone(),
                "health.application",
                "app",
                1,
                ObservationLevel::Observed,
                BasisRef::source("situation.feed")
            )),
            ApplyOutcome::Applied { .. }
        ));
        assert!(matches!(
            situation.apply(entity_event(
                "feed",
                2,
                subject.clone(),
                "health.facet",
                "process",
                2,
                ObservationLevel::Verified,
                BasisRef::evidence("situation.source_present")
            )),
            ApplyOutcome::Applied { .. }
        ));
        assert!(matches!(
            situation.apply(SituationEvent::Relation(RelationEvent {
                source: src("feed"),
                seq: 3,
                from_subject: subject.clone(),
                from_kind: EntityKind::new("health.facet").unwrap(),
                from_id: EntityId::new("process").unwrap(),
                kind: RelationKind::new("health.attributed_to").unwrap(),
                to_subject: subject.clone(),
                to_kind: EntityKind::new("health.application").unwrap(),
                to_id: EntityId::new("app").unwrap(),
                revision: 3,
                level: ObservationLevel::Deduced,
                basis: BasisRef::rule("situation.monotonic_revision"),
            })),
            ApplyOutcome::Applied { .. }
        ));
        assert!(matches!(
            situation.report_source_missing(&src("extra")),
            ApplyOutcome::Applied { .. }
        ));
        HealthExplanation {
            identity: subject,
            facet_process: present_facet("process", "health.process_psi"),
            facet_queue: absent_facet("pressure", "sin_productor"),
            facet_traces: present_facet("traces", "health.trace_spans"),
            facet_obi: absent_facet("obi", "not_configured"),
            attributed_errors: vec![error(
                "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "00000000000000e1",
                "service_identity",
            )],
            unattributed_errors: vec![error(
                "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                "00000000000000e2",
                "unattributed",
            )],
            errors_truncated: 0,
            identity_unverifiable: None,
            situation: situation.snapshot(),
            attention: None,
        }
    }

    fn capsule_of(health: &HealthExplanation) -> Capsule {
        build(CapsuleInputs {
            health,
            session_instance: "sess-a",
            raw_context_bytes: health.to_json().len(),
            approved_evidence: None,
        })
    }

    #[test]
    fn todo_elemento_lleva_nivel_y_base_acorde() {
        // AC1: hechos (observed), hipótesis (deduced),
        // comprobados (verified) y desconocidos (absent)
        // siempre etiquetados, con la base de su nivel.
        let health = rich_health();
        let capsule = capsule_of(&health);
        for item in &capsule.items {
            let expected_kind = match item.level {
                Some(ObservationLevel::Observed) => BasisKind::Source,
                Some(ObservationLevel::Deduced) => BasisKind::Rule,
                Some(ObservationLevel::Verified) => BasisKind::Evidence,
                None => BasisKind::Absent,
            };
            assert_eq!(
                item.basis.kind(),
                expected_kind,
                "ref {} nivel {:?}",
                item.reference,
                item.level
            );
            assert!(
                item.basis.resolves(),
                "ref {} base sin resolver",
                item.reference
            );
            let rendered = item.summary_json();
            assert!(
                rendered.contains(&format!("\"level\":\"{}\"", level_label(item.level))),
                "ref {} sin nivel en payload: {rendered}",
                item.reference
            );
            assert!(
                rendered.contains("\"basis_kind\":"),
                "ref {} sin basis_kind: {rendered}",
                item.reference
            );
        }
        // observed: factores process y traces + entidad
        // observada + 2 errores = 5; deduced: la relación = 1;
        // verified: la entidad comprobada = 1; absent: pressure,
        // obi, cobertura extra y evidencia sin aprobar = 4.
        assert_eq!(
            capsule.counts(),
            (5, 1, 1, 4),
            "items={}",
            capsule.items.len()
        );
        assert_eq!(capsule.items.len(), 11);
        // La hipótesis es la relación; el desconocido, la
        // cobertura: ninguno se presenta como hecho.
        let relation = capsule
            .items
            .iter()
            .find(|item| item.kind == "relation")
            .expect("relación presente");
        assert_eq!(relation.level, Some(ObservationLevel::Deduced));
        let coverage = capsule
            .items
            .iter()
            .find(|item| item.kind == "coverage")
            .expect("cobertura ausente presente");
        assert_eq!(coverage.level, None);
        assert_eq!(coverage.absent_reason, Some("fuente_ausente"));
        // La cabecera declara conteos, sesión, sujeto y revisión.
        let doc = capsule.to_json();
        assert!(doc.contains("\"session_instance\":\"sess-a\""), "{doc}");
        assert!(doc.contains("\"app_name\":\"app-a\""), "{doc}");
        assert!(doc.contains("\"observed\":5"), "{doc}");
        assert!(doc.contains("\"absent\":4"), "{doc}");
        assert_eq!(capsule.raw_context_bytes, health.to_json().len());
    }

    #[test]
    fn identidad_no_verificable_es_desconocido_declarado() {
        // Sin ventana (el caso de `serve`): ningún elemento de
        // situación afirma sujeto y la identidad es `absent`
        // con el campo que falta, nunca rellenada.
        let mut health = rich_health();
        health.identity = ObservedIdentity::new(
            Some("app-a".to_string()),
            None,
            ProcessIdentity {
                pid: 4242,
                start_ticks: Some(777),
                scope: None,
                uid: Some(1000),
                cwd: None,
                exe: None,
            },
        );
        health.identity_unverifiable = Some("window_id");
        health.situation.entities.clear();
        health.situation.relations.clear();
        let capsule = capsule_of(&health);
        assert_eq!(capsule.subject, None);
        let identity_item = capsule
            .item("i-subject")
            .expect("elemento de identidad presente");
        assert_eq!(identity_item.level, None);
        assert_eq!(identity_item.absent_reason, Some("window_id"));
        assert!(identity_item
            .detail
            .contains("\"unverifiable_field\":\"window_id\""));
        assert!(capsule.to_json().contains("\"subject\":null"));
    }

    #[test]
    fn paginacion_acotada_sin_huecos_ni_repetidos() {
        // AC2: cada página cabe en su presupuesto declarado,
        // el cursor avanza sin saltar elementos y el fin se
        // declara con next_cursor null.
        let subject = identity("app-a", "win-1", 4242, 777);
        let mut situation = Situation::new();
        assert!(matches!(
            situation.declare_source(src("feed")),
            ApplyOutcome::Applied { .. }
        ));
        for seq in 1..=120u64 {
            assert!(matches!(
                situation.apply(entity_event(
                    "feed",
                    seq,
                    subject.clone(),
                    "tool",
                    &format!("tool-{seq}"),
                    seq,
                    ObservationLevel::Observed,
                    BasisRef::source("situation.feed")
                )),
                ApplyOutcome::Applied { .. }
            ));
        }
        let mut health = rich_health();
        health.situation = situation.snapshot();
        let capsule = capsule_of(&health);
        let total = capsule.items.len();
        assert!(total > 100, "total={total}");

        let mut seen: Vec<String> = Vec::new();
        let mut cursor = 0usize;
        let mut pages = 0usize;
        loop {
            let page = capsule.page(cursor, 1024).expect("página válida");
            assert!(page.len() <= 1024, "página de {} bytes", page.len());
            let parsed = parse_json(&page).unwrap();
            let obj = parsed.as_object().unwrap();
            match obj_get(obj, "items") {
                Some(crate::jsonwire::Json::Arr(items)) => {
                    for item in items {
                        let iobj = item.as_object().unwrap();
                        let reference = obj_get_str(iobj, "ref").unwrap().to_string();
                        assert!(!seen.contains(&reference), "repetida {reference}");
                        seen.push(reference);
                    }
                }
                other => panic!("items: {other:?}"),
            }
            pages += 1;
            assert!(pages <= total, "la paginación no termina");
            match obj_get(obj, "next_cursor") {
                Some(crate::jsonwire::Json::Num(next)) => {
                    cursor = *next as usize;
                }
                Some(crate::jsonwire::Json::Null) => break,
                other => panic!("next_cursor: {other:?}"),
            }
        }
        let expected: Vec<String> = capsule
            .items
            .iter()
            .map(|item| item.reference.clone())
            .collect();
        assert_eq!(seen, expected);

        // Cursor en el total: página vacía declarada. Más allá:
        // rechazo declarado. Presupuesto mínimo: rechazo con
        // el mínimo necesario, nunca un elemento partido.
        let end = capsule.page(total, 1024).unwrap();
        assert!(end.contains("\"next_cursor\":null"), "{end}");
        assert_eq!(
            capsule.page(total + 1, 1024),
            Err(PageError::CursorOutOfRange { items_total: total })
        );
        match capsule.page(0, 32) {
            Err(PageError::PageTooSmall { min_bytes }) => {
                assert!(min_bytes > 32, "min_bytes={min_bytes}");
            }
            other => panic!("página diminuta: {other:?}"),
        }
    }

    #[test]
    fn referencias_de_otro_sujeto_no_resuelven_en_esta_capsula() {
        // AC3: la cápsula nunca mezcla identidades. Las
        // referencias de situación incorporan el sujeto; una
        // referencia de la otra identidad no resuelve aquí y
        // ningún elemento afirma el sujeto ajeno.
        let mut other_health = rich_health();
        other_health.identity = identity("app-b", "win-9", 9999, 111);
        let subject_b = identity("app-b", "win-9", 9999, 111);
        let mut situation_b = Situation::new();
        assert!(matches!(
            situation_b.declare_source(src("feed")),
            ApplyOutcome::Applied { .. }
        ));
        assert!(matches!(
            situation_b.apply(entity_event(
                "feed",
                1,
                subject_b,
                "health.application",
                "app",
                1,
                ObservationLevel::Observed,
                BasisRef::source("situation.feed")
            )),
            ApplyOutcome::Applied { .. }
        ));
        other_health.situation = situation_b.snapshot();
        let capsule_a = capsule_of(&rich_health());
        let capsule_b = build(CapsuleInputs {
            health: &other_health,
            session_instance: "sess-b",
            raw_context_bytes: 0,
            approved_evidence: None,
        });
        let entity_ref_b = capsule_b
            .items
            .iter()
            .find(|item| item.kind == "entity")
            .expect("entidad B presente")
            .reference
            .clone();
        assert!(
            capsule_a.item(&entity_ref_b).is_none(),
            "la referencia de B no debe resolver en A"
        );
        assert!(capsule_b.item(&entity_ref_b).is_some());
        let doc_a = capsule_a.to_json();
        assert!(doc_a.contains("\"session_instance\":\"sess-a\""));
        assert!(doc_a.contains("\"app-a\""));
        assert!(!doc_a.contains("app-b"), "fuga de B en A: {doc_a}");
        assert!(!doc_a.contains("sess-b"), "fuga de sesión en A: {doc_a}");
    }

    #[test]
    fn comparacion_bytes_y_llamadas_frene_al_contexto_bruto() {
        // AC4: la primera página cuesta una fracción del
        // contexto bruto y las llamadas quedan contadas. El
        // contexto bruto completo ni siquiera cabe en una
        // sola llamada MCP (presupuesto de 64 KiB): la cápsula
        // lo parte en páginas declaradas y amplía solo lo que
        // el agente pide.
        let subject = identity("app-a", "win-1", 4242, 777);
        let mut situation = Situation::new();
        assert!(matches!(
            situation.declare_source(src("feed")),
            ApplyOutcome::Applied { .. }
        ));
        for seq in 1..=300u64 {
            assert!(matches!(
                situation.apply(entity_event(
                    "feed",
                    seq,
                    subject.clone(),
                    "tool",
                    &format!("tool-{seq}"),
                    seq,
                    ObservationLevel::Observed,
                    BasisRef::source("situation.feed")
                )),
                ApplyOutcome::Applied { .. }
            ));
        }
        let raw_snapshot_bytes = situation.snapshot().to_json().len();
        let mut health = rich_health();
        health.situation = situation.snapshot();
        let raw_context_bytes = health.to_json().len();
        let capsule = build(CapsuleInputs {
            health: &health,
            session_instance: "sess-a",
            raw_context_bytes,
            approved_evidence: None,
        });
        assert_eq!(capsule.raw_context_bytes, raw_context_bytes);

        let first_page = capsule.page(0, 2048).expect("primera página");
        assert!(first_page.len() <= 2048);
        assert!(
            first_page.len() * 8 < raw_context_bytes,
            "página {} vs bruto {}",
            first_page.len(),
            raw_context_bytes
        );
        let mut pages = 0usize;
        let mut summary_bytes = 0usize;
        let mut cursor = 0usize;
        loop {
            let page = capsule.page(cursor, 2048).expect("página");
            summary_bytes += page.len();
            pages += 1;
            let parsed = parse_json(&page).unwrap();
            let obj = parsed.as_object().unwrap();
            match obj_get(obj, "next_cursor") {
                Some(crate::jsonwire::Json::Num(next)) => cursor = *next as usize,
                _ => break,
            }
            assert!(pages <= capsule.items.len());
        }
        // Llamadas para reconstruir todo el detalle: páginas de
        // resumen + una ampliación por elemento. Se declara el
        // coste completo frente a las 1‑2 llamadas del bruto
        // truncado por presupuesto.
        let calls_full = pages + capsule.items.len();
        eprintln!(
            "MEDICION capsula bruto_bytes={} bruto_snapshot_bytes={} pagina1_bytes={} paginas={} resumen_total_bytes={} elementos={} llamadas_reconstruccion={}",
            raw_context_bytes,
            raw_snapshot_bytes,
            first_page.len(),
            pages,
            summary_bytes,
            capsule.items.len(),
            calls_full
        );
        assert!(pages > 1, "paginación real: paginas={pages}");
        assert_eq!(calls_full, pages + capsule.items.len());
    }

    #[test]
    fn evidencia_solo_entra_con_aprobacion_y_etiqueta_verified() {
        // BEG-123 fusionada: sin fragmento aprobado la
        // evidencia es un desconocido declarado; con resumen
        // aprobado entra `verified` con su ancla de revisión.
        let health = rich_health();
        let unapproved = capsule_of(&health);
        let absent = unapproved
            .item("v-absent")
            .expect("evidencia ausente declarada");
        assert_eq!(absent.level, None);
        assert_eq!(absent.absent_reason, Some("fragment_not_approved"));

        let summary = AnomalySummary {
            id: 7,
            scope: crate::evidence::ScopeId::from_subject_parts("app-a", "win-1", 4242, 777)
                .unwrap(),
            anchor_revision: 42,
            anomaly_at_ms: 1000,
            anomaly_kind: "error-oculto".to_string(),
            pre_count: 3,
            post_count: 2,
            post_complete: true,
            post_closed: true,
            dropped_facts_at_anomaly: 0,
        };
        let approved = build(CapsuleInputs {
            health: &health,
            session_instance: "sess-a",
            raw_context_bytes: 0,
            approved_evidence: Some(&[summary]),
        });
        let item = approved.item("v-7").expect("evidencia aprobada presente");
        assert_eq!(item.level, Some(ObservationLevel::Verified));
        assert_eq!(item.basis.kind(), BasisKind::Evidence);
        assert!(item.basis.resolves(), "base de evidencia registrada");
        assert!(
            item.detail.contains("\"anchor_revision\":42"),
            "{}",
            item.detail
        );
        assert!(approved.item("v-absent").is_none());
        let (_, _, verified, _) = approved.counts();
        assert_eq!(verified, 2, "entidad comprobada + evidencia aprobada");
    }

    fn auth_sess_a() -> SessionExpansionAuthorization {
        SessionExpansionAuthorization::for_session("sess-a").expect("sesión válida")
    }

    fn attributed_error_item(capsule: &Capsule) -> CapsuleItem {
        capsule
            .items
            .iter()
            .find(|item| item.kind == "error" && item.summary.contains("service_identity"))
            .expect("error atribuido presente")
            .clone()
    }

    #[test]
    fn proyeccion_autorizada_error_minima_y_redactada() {
        // AC1: con la autorización de la sesión, el error
        // referenciado viaja como categoría/estado cerrados
        // y descripción redactada; el nombre, el servicio y
        // los enlaces del origen no viajan.
        let capsule = capsule_of(&rich_health());
        let item = attributed_error_item(&capsule);
        let projection = capsule.project_semantics(
            &item.reference,
            item.level,
            &item.basis,
            Some(&auth_sess_a()),
        );
        assert!(projection.expanded, "{projection:?}");
        assert_eq!(projection.kind, Some("error"));
        assert_eq!(projection.category.as_deref(), Some("error.generic"));
        assert_eq!(projection.state, Some("attributed"));
        assert_eq!(projection.level, Some(ObservationLevel::Observed));
        assert_eq!(projection.basis, BasisRef::source("health.trace_spans"));
        assert_eq!(projection.duration_ns, Some(12));
        let json = projection.to_json();
        assert!(json.contains("\"expanded\":true"), "{json}");
        assert!(!json.contains("error-oculto"), "nombre crudo: {json}");
        assert!(!json.contains("app-a"), "servicio: {json}");
        assert!(
            !json.contains("service_identity"),
            "atribución cruda: {json}"
        );
    }

    #[test]
    fn proyeccion_token_cerrado_y_secreto_del_origen_excluido() {
        // AC2 (secreto en el texto de origen): solo el token
        // del vocabulario cerrado viaja; el resto del nombre
        // y servicio/enlaces con centinela no aparecen jamás.
        let mut health = rich_health();
        health.attributed_errors[0].span_name = "pago.error.timeout-SKSECRET99".to_string();
        health.attributed_errors[0].service = Some("svc-SKSECRET99".to_string());
        health.attributed_errors[0].domain_instance = Some("inst-SKSECRET99".to_string());
        health.attributed_errors[0].domain_operation = Some("op-SKSECRET99".to_string());
        health.facet_traces.fields = "\"detail\":\"SKSECRET99\"".to_string();
        let capsule = capsule_of(&health);
        let item = attributed_error_item(&capsule);
        let projection = capsule.project_semantics(
            &item.reference,
            item.level,
            &item.basis,
            Some(&auth_sess_a()),
        );
        assert!(projection.expanded, "{projection:?}");
        assert_eq!(projection.category.as_deref(), Some("error.timeout"));
        assert_eq!(projection.error_tokens, vec!["timeout"]);
        let json = projection.to_json();
        assert!(!json.contains("SKSECRET99"), "secreto fuera: {json}");
        assert!(!json.contains("pago"), "segmento no cerrado: {json}");
        // El factor referenciado tampoco arrastra sus campos.
        let facet = capsule.item("f-traces").expect("factor traces");
        let facet_projection = capsule.project_semantics(
            &facet.reference.clone(),
            facet.level,
            &facet.basis.clone(),
            Some(&auth_sess_a()),
        );
        assert!(facet_projection.expanded, "{facet_projection:?}");
        assert_eq!(facet_projection.category.as_deref(), Some("facet.traces"));
        assert_eq!(facet_projection.state, Some("present"));
        assert!(!facet_projection.to_json().contains("SKSECRET99"));
    }

    #[test]
    fn sin_autorizacion_solo_viaja_la_referencia() {
        // AC3: sin autorización —o con la de otra sesión—
        // solo viajan referencia y etiqueta; ninguna
        // semántica se amplía.
        let capsule = capsule_of(&rich_health());
        let item = attributed_error_item(&capsule);
        for (auth, reason) in [
            (None, "sin_autorizacion"),
            (
                SessionExpansionAuthorization::for_session("sess-b"),
                "sesion_no_coincide",
            ),
        ] {
            let projection =
                capsule.project_semantics(&item.reference, item.level, &item.basis, auth.as_ref());
            assert!(!projection.expanded, "{projection:?}");
            assert_eq!(projection.expand_denied_reason, Some(reason));
            assert_eq!(projection.kind, None);
            assert_eq!(projection.category, None);
            assert_eq!(projection.state, None);
            assert!(projection.error_description.is_none());
            let json = projection.to_json();
            assert!(
                json.contains(&format!("\"reference\":\"{}\"", item.reference)),
                "{json}"
            );
            assert!(!json.contains("\"category\""), "{json}");
            assert!(!json.contains("error-oculto"), "{json}");
        }
        assert!(SessionExpansionAuthorization::for_session("").is_none());
        assert!(SessionExpansionAuthorization::for_session("con\"comillas").is_none());
    }

    #[test]
    fn proyeccion_de_otro_sujeto_no_recibe_semantica() {
        // AC2 (otro sujeto/proyecto): un item con sujeto
        // ajeno nunca se amplía en esta cápsula, ni siquiera
        // con la autorización de la sesión propia.
        let mut capsule = capsule_of(&rich_health());
        capsule.items.push(CapsuleItem {
            reference: "x-other".to_string(),
            kind: "error",
            level: Some(ObservationLevel::Observed),
            basis: BasisRef::source("health.trace_spans"),
            absent_reason: None,
            subject: Some(SubjectKey {
                app_name: "app-b".to_string(),
                window_id: "win-9".to_string(),
                pid: 9999,
                generation: 111,
            }),
            summary: "\"name\":\"error.refused\",\"attribution_level\":\"deduced\"".to_string(),
            detail: "\"duration_ns\":5,\"service\":\"SENTINEL-OTHER\"".to_string(),
        });
        let projection = capsule.project_semantics(
            "x-other",
            Some(ObservationLevel::Observed),
            &BasisRef::source("health.trace_spans"),
            Some(&auth_sess_a()),
        );
        assert!(!projection.expanded, "{projection:?}");
        assert_eq!(projection.expand_denied_reason, Some("sujeto_no_coincide"));
        let json = projection.to_json();
        assert!(!json.contains("SENTINEL-OTHER"), "{json}");
        assert!(!json.contains("refused"), "{json}");
        assert!(!json.contains("app-b"), "{json}");
    }

    #[test]
    fn proyectar_no_promociona_nivel_ni_base() {
        // AC1+ontología: lo deducido sigue deducido y lo
        // verificado solo lo es con evidencia aprobada; una
        // etiqueta cruzada degrada a solo referencia.
        let capsule = capsule_of(&rich_health());
        let relation = capsule
            .items
            .iter()
            .find(|item| item.kind == "relation")
            .expect("relación presente")
            .clone();
        let projection = capsule.project_semantics(
            &relation.reference,
            relation.level,
            &relation.basis,
            Some(&auth_sess_a()),
        );
        assert!(projection.expanded, "{projection:?}");
        assert_eq!(projection.level, Some(ObservationLevel::Deduced));
        assert_eq!(
            projection.category.as_deref(),
            Some("relation.health.attributed_to")
        );
        let crossed = capsule.project_semantics(
            &relation.reference,
            Some(ObservationLevel::Observed),
            &BasisRef::source("situation.feed"),
            Some(&auth_sess_a()),
        );
        assert!(!crossed.expanded);
        assert_eq!(crossed.expand_denied_reason, Some("nivel_base_no_coincide"));
        // Evidencia aprobada: `verified` se conserva y su
        // detalle (clase de anomalía, ancla) no viaja.
        let health = rich_health();
        let summary = AnomalySummary {
            id: 7,
            scope: crate::evidence::ScopeId::from_subject_parts("app-a", "win-1", 4242, 777)
                .unwrap(),
            anchor_revision: 42,
            anomaly_at_ms: 1000,
            anomaly_kind: "error-oculto".to_string(),
            pre_count: 3,
            post_count: 2,
            post_complete: true,
            post_closed: true,
            dropped_facts_at_anomaly: 0,
        };
        let approved = build(CapsuleInputs {
            health: &health,
            session_instance: "sess-a",
            raw_context_bytes: 0,
            approved_evidence: Some(&[summary]),
        });
        let evidence = approved.item("v-7").expect("evidencia aprobada").clone();
        let projection = approved.project_semantics(
            &evidence.reference,
            evidence.level,
            &evidence.basis,
            Some(&auth_sess_a()),
        );
        assert!(projection.expanded, "{projection:?}");
        assert_eq!(projection.level, Some(ObservationLevel::Verified));
        assert_eq!(
            projection.category.as_deref(),
            Some("evidence.approved_summary")
        );
        let json = projection.to_json();
        assert!(!json.contains("error-oculto"), "{json}");
        assert!(!json.contains("\"anchor_revision\":42"), "{json}");
        // La ausencia declarada sin aprobar se proyecta ausente.
        let absent = capsule.item("v-absent").expect("evidencia ausente");
        let projection = capsule.project_semantics(
            &absent.reference.clone(),
            absent.level,
            &absent.basis.clone(),
            Some(&auth_sess_a()),
        );
        assert!(projection.expanded, "{projection:?}");
        assert_eq!(projection.level, None);
        assert_eq!(projection.category.as_deref(), Some("evidence.absent"));
        assert_eq!(projection.state, Some("absent"));
    }

    #[test]
    fn cobertura_ausente_proyecta_ausente() {
        let capsule = capsule_of(&rich_health());
        let projection = capsule.project_semantics(
            "c-extra",
            None,
            &BasisRef::absent("fuente_ausente"),
            Some(&auth_sess_a()),
        );
        assert!(projection.expanded, "{projection:?}");
        assert_eq!(projection.level, None);
        assert_eq!(projection.category.as_deref(), Some("coverage.extra"));
        assert_eq!(projection.state, Some("missing"));
    }

    #[test]
    fn identidad_no_verificable_suprime_la_atribucion() {
        // Sin sujeto verificable ningún error afirma
        // atribución al proyectar; el resto de la semántica
        // cerrada sin sujeto (factor presente) sí viaja.
        let mut health = rich_health();
        health.identity = ObservedIdentity::new(
            Some("app-a".to_string()),
            None,
            ProcessIdentity {
                pid: 4242,
                start_ticks: Some(777),
                scope: None,
                uid: Some(1000),
                cwd: None,
                exe: None,
            },
        );
        health.identity_unverifiable = Some("window_id");
        health.situation.entities.clear();
        health.situation.relations.clear();
        let capsule = capsule_of(&health);
        assert_eq!(capsule.subject, None);
        let item = attributed_error_item(&capsule);
        let projection = capsule.project_semantics(
            &item.reference,
            item.level,
            &item.basis,
            Some(&auth_sess_a()),
        );
        assert!(projection.expanded, "{projection:?}");
        assert_eq!(projection.state, Some("unknown"));
        let facet = capsule.item("f-traces").expect("factor traces");
        let projection = capsule.project_semantics(
            &facet.reference.clone(),
            facet.level,
            &facet.basis.clone(),
            Some(&auth_sess_a()),
        );
        assert!(projection.expanded, "{projection:?}");
        assert_eq!(projection.category.as_deref(), Some("facet.traces"));
        assert_eq!(projection.state, Some("present"));
    }

    #[test]
    fn referencia_desconocida_y_cota_de_proyeccion() {
        let capsule = capsule_of(&rich_health());
        let projection = capsule.project_semantics(
            "x-no-existe",
            Some(ObservationLevel::Observed),
            &BasisRef::source("health.trace_spans"),
            Some(&auth_sess_a()),
        );
        assert!(!projection.expanded);
        assert_eq!(
            projection.expand_denied_reason,
            Some("referencia_no_encontrada")
        );
        assert_eq!(projection.reference, "x-no-existe");
        // Coste acotado: la proyección de un item cabe en su
        // cota y pesa menos que el item completo con detalle.
        let item = attributed_error_item(&capsule);
        let projection = capsule.project_semantics(
            &item.reference,
            item.level,
            &item.basis,
            Some(&auth_sess_a()),
        );
        assert!(projection.expanded);
        let projected_bytes = projection.to_json().len();
        let detail_bytes = item.to_json().len();
        eprintln!(
            "MEDICION proyeccion bytes={} detalle_item_bytes={} resumen_bytes={}",
            projected_bytes,
            detail_bytes,
            item.summary_json().len()
        );
        assert!(projected_bytes <= MAX_PROJECTION_BYTES);
        assert!(
            projected_bytes < detail_bytes,
            "proyección {projected_bytes} vs detalle {detail_bytes}"
        );
    }

    fn health_with_situation(
        snapshot: SituationSnapshot,
        attributed_errors: Vec<AttributedError>,
        unattributed_errors: Vec<AttributedError>,
    ) -> HealthExplanation {
        HealthExplanation {
            identity: identity("app-a", "win-1", 4242, 777),
            facet_process: present_facet("process", "health.process_psi"),
            facet_queue: absent_facet("pressure", "sin_productor"),
            facet_traces: present_facet("traces", "health.trace_spans"),
            facet_obi: absent_facet("obi", "not_configured"),
            attributed_errors,
            unattributed_errors,
            errors_truncated: 0,
            identity_unverifiable: None,
            situation: snapshot,
            attention: None,
        }
    }

    fn relation_event(
        source: &str,
        seq: u64,
        subject: ObservedIdentity,
        from_kind: &str,
        from_id: &str,
        kind: &str,
        to_kind: &str,
        to_id: &str,
        revision: u64,
        level: ObservationLevel,
        basis: BasisRef,
    ) -> SituationEvent {
        SituationEvent::Relation(RelationEvent {
            source: src(source),
            seq,
            from_subject: subject.clone(),
            from_kind: EntityKind::new(from_kind).unwrap(),
            from_id: EntityId::new(from_id).unwrap(),
            kind: RelationKind::new(kind).unwrap(),
            to_subject: subject,
            to_kind: EntityKind::new(to_kind).unwrap(),
            to_id: EntityId::new(to_id).unwrap(),
            revision,
            level,
            basis,
        })
    }

    struct DeltaFixture {
        base: Capsule,
        next: Capsule,
        delta: CapsuleDelta,
        raw_next_bytes: usize,
        relation_ref: String,
        added_ref: String,
        tool_ref: String,
    }

    /// Base con una relación deducida; a continuación 40
    /// entidades observadas sin hipótesis, la misma relación
    /// reafirmada y luego cambiada a verificada, una entidad
    /// deducida nueva y dos eventos rechazados (duplicado y
    /// tardío) que no mueven la revisión del almacén.
    fn delta_fixture() -> DeltaFixture {
        let subject = identity("app-a", "win-1", 4242, 777);
        let applied = |outcome: ApplyOutcome| matches!(outcome, ApplyOutcome::Applied { .. });
        let mut situation = Situation::new();
        assert!(applied(situation.declare_source(src("feed"))));
        assert!(applied(situation.apply(entity_event(
            "feed",
            1,
            subject.clone(),
            "health.application",
            "app",
            1,
            ObservationLevel::Observed,
            BasisRef::source("situation.feed")
        ))));
        assert!(applied(situation.apply(entity_event(
            "feed",
            2,
            subject.clone(),
            "health.facet",
            "process",
            2,
            ObservationLevel::Verified,
            BasisRef::evidence("situation.source_present")
        ))));
        assert!(applied(situation.apply(relation_event(
            "feed",
            3,
            subject.clone(),
            "health.facet",
            "process",
            "health.attributed_to",
            "health.application",
            "app",
            3,
            ObservationLevel::Deduced,
            BasisRef::rule("situation.monotonic_revision")
        ))));
        let base_health = health_with_situation(situation.snapshot(), vec![], vec![]);
        let base = capsule_of(&base_health);
        for i in 1..=40u64 {
            assert!(applied(situation.apply(entity_event(
                "feed",
                3 + i,
                subject.clone(),
                "tool",
                &format!("tool-{i}"),
                3 + i,
                ObservationLevel::Observed,
                BasisRef::source("situation.feed")
            ))));
        }
        assert!(applied(situation.apply(relation_event(
            "feed",
            44,
            subject.clone(),
            "health.facet",
            "process",
            "health.attributed_to",
            "health.application",
            "app",
            44,
            ObservationLevel::Deduced,
            BasisRef::rule("situation.monotonic_revision")
        ))));
        assert!(applied(situation.apply(relation_event(
            "feed",
            45,
            subject.clone(),
            "health.facet",
            "process",
            "health.attributed_to",
            "health.application",
            "app",
            45,
            ObservationLevel::Verified,
            BasisRef::evidence("situation.source_present")
        ))));
        assert!(applied(situation.apply(entity_event(
            "feed",
            46,
            subject.clone(),
            "health.facet",
            "queue",
            46,
            ObservationLevel::Deduced,
            BasisRef::rule("situation.monotonic_revision")
        ))));
        let revision_before_rejects = situation.revision();
        assert_eq!(
            situation.apply(entity_event(
                "feed",
                43,
                subject.clone(),
                "tool",
                "tool-40",
                43,
                ObservationLevel::Observed,
                BasisRef::source("situation.feed")
            )),
            ApplyOutcome::Duplicate
        );
        assert_eq!(
            situation.apply(entity_event(
                "feed",
                47,
                subject.clone(),
                "tool",
                "tool-stale",
                1,
                ObservationLevel::Observed,
                BasisRef::source("situation.feed")
            )),
            ApplyOutcome::StaleRevision
        );
        assert_eq!(situation.revision(), revision_before_rejects);
        let next_health = health_with_situation(situation.snapshot(), vec![], vec![]);
        let raw_next_bytes = next_health.to_json().len();
        let next = build(CapsuleInputs {
            health: &next_health,
            session_instance: "sess-a",
            raw_context_bytes: raw_next_bytes,
            approved_evidence: None,
        });
        let delta = next.delta_since(&base).expect("delta del mismo ámbito");
        let relation_ref = next
            .items
            .iter()
            .find(|item| item.kind == "relation")
            .expect("relación presente")
            .reference
            .clone();
        let added_ref = next
            .items
            .iter()
            .find(|item| item.kind == "entity" && item.summary.contains("\"entity_id\":\"queue\""))
            .expect("entidad deducida nueva presente")
            .reference
            .clone();
        let tool_ref = next
            .items
            .iter()
            .find(|item| item.summary.contains("\"entity_id\":\"tool-1\""))
            .expect("entidad observada presente")
            .reference
            .clone();
        DeltaFixture {
            base,
            next,
            delta,
            raw_next_bytes,
            relation_ref,
            added_ref,
            tool_ref,
        }
    }

    #[test]
    fn delta_solo_entrega_novedades_que_modifican_una_hipotesis() {
        // AC1+AC2: solo la relación deducida→verificada y la
        // entidad deducida nueva se entregan, con revisión y
        // origen; las 40 observadas quedan suprimidas y la
        // reducción frente al bruto se mide sobre este fixture.
        let fixture = delta_fixture();
        let delta = &fixture.delta;
        assert_eq!(delta.from_revision, fixture.base.revision);
        assert_eq!(delta.to_revision, fixture.next.revision);
        assert!(delta.to_revision > delta.from_revision);
        assert_eq!(delta.session_instance, "sess-a");
        assert_eq!(delta.entries.len(), 2, "{delta:?}");
        let entry = |reference: &str| {
            delta
                .entries
                .iter()
                .find(|entry| entry.reference == reference)
                .expect("entrada entregada")
        };
        let relation = entry(&fixture.relation_ref);
        assert_eq!(relation.change, DeltaChange::Changed);
        assert_eq!(relation.kind, "relation");
        assert_eq!(relation.level, Some(ObservationLevel::Verified));
        assert_eq!(
            relation.basis,
            BasisRef::evidence("situation.source_present")
        );
        assert_eq!(
            relation.previous_level,
            Some(Some(ObservationLevel::Deduced))
        );
        assert_eq!(
            relation.previous_basis,
            Some(BasisRef::rule("situation.monotonic_revision"))
        );
        assert_eq!(relation.revision, delta.to_revision);
        assert_eq!(relation.subject_revision, Some(45));
        assert_eq!(relation.origin, "feed");
        let added = entry(&fixture.added_ref);
        assert_eq!(added.change, DeltaChange::Added);
        assert_eq!(added.level, Some(ObservationLevel::Deduced));
        assert_eq!(added.previous_level, None);
        assert_eq!(added.previous_basis, None);
        assert_eq!(added.subject_revision, Some(46));
        assert_eq!(added.origin, "feed");
        assert!(delta
            .entries
            .iter()
            .all(|e| e.reference != fixture.tool_ref));
        assert_eq!(delta.suppressed_without_hypothesis, 40);
        assert_eq!(delta.reaffirmed_without_material_change, 0);
        let delta_bytes = delta.to_json().len();
        let full_bytes = fixture.next.to_json().len();
        eprintln!(
            "MEDICION delta_beg150 bruto_bytes={} delta_bytes={} capsula_completa_bytes={} entradas={} suprimidas_sin_hipotesis={} reafirmadas={} elementos={}",
            fixture.raw_next_bytes,
            delta_bytes,
            full_bytes,
            delta.entries.len(),
            delta.suppressed_without_hypothesis,
            delta.reaffirmed_without_material_change,
            fixture.next.items.len()
        );
        assert!(
            delta_bytes * 4 < fixture.raw_next_bytes,
            "delta {delta_bytes} vs bruto {}",
            fixture.raw_next_bytes
        );
        let json = delta.to_json();
        assert!(json.contains("\"projection\":\"delta\""), "{json}");
        assert!(json.contains("\"changes_total\":2"), "{json}");
        assert!(!json.contains("tool-"), "sin hipótesis fuera: {json}");
    }

    #[test]
    fn delta_reafirmacion_sin_cambio_material_no_se_entrega() {
        // AC2: la misma relación deducida reafirmada y la
        // misma entidad observada desde otra fuente no
        // modifican ninguna hipótesis: delta vacío contado,
        // con la revisión entregada avanzada.
        let subject = identity("app-a", "win-1", 4242, 777);
        let applied = |outcome: ApplyOutcome| matches!(outcome, ApplyOutcome::Applied { .. });
        let mut situation = Situation::new();
        assert!(applied(situation.declare_source(src("feed"))));
        assert!(applied(situation.apply(entity_event(
            "feed",
            1,
            subject.clone(),
            "health.application",
            "app",
            1,
            ObservationLevel::Observed,
            BasisRef::source("situation.feed")
        ))));
        assert!(applied(situation.apply(entity_event(
            "feed",
            2,
            subject.clone(),
            "health.facet",
            "process",
            2,
            ObservationLevel::Verified,
            BasisRef::evidence("situation.source_present")
        ))));
        assert!(applied(situation.apply(relation_event(
            "feed",
            3,
            subject.clone(),
            "health.facet",
            "process",
            "health.attributed_to",
            "health.application",
            "app",
            3,
            ObservationLevel::Deduced,
            BasisRef::rule("situation.monotonic_revision")
        ))));
        let base = capsule_of(&health_with_situation(situation.snapshot(), vec![], vec![]));
        assert!(applied(situation.apply(relation_event(
            "feed",
            4,
            subject.clone(),
            "health.facet",
            "process",
            "health.attributed_to",
            "health.application",
            "app",
            4,
            ObservationLevel::Deduced,
            BasisRef::rule("situation.monotonic_revision")
        ))));
        assert!(applied(situation.declare_source(src("feed2"))));
        assert!(applied(situation.apply(entity_event(
            "feed2",
            1,
            subject.clone(),
            "health.application",
            "app",
            5,
            ObservationLevel::Observed,
            BasisRef::source("situation.feed")
        ))));
        let next_health = health_with_situation(situation.snapshot(), vec![], vec![]);
        let next = capsule_of(&next_health);
        let delta = next.delta_since(&base).expect("delta mismo ámbito");
        assert!(delta.entries.is_empty(), "{delta:?}");
        assert_eq!(delta.reaffirmed_without_material_change, 2);
        assert_eq!(delta.suppressed_without_hypothesis, 0);
        assert_eq!(delta.from_revision, base.revision);
        assert!(delta.to_revision > delta.from_revision);
        assert!(
            delta.to_json().contains("\"entries\":[]"),
            "{}",
            delta.to_json()
        );
    }

    #[test]
    fn delta_entrega_hipotesis_retirada_y_atribucion_deducida() {
        // AC1+AC2: perder la fuente de una entidad deducida
        // retira la hipótesis (se entrega `removed` con su
        // origen), y perder la atribución deducida de un
        // error también (material por atribución, aunque el
        // item siga `observed`). La cobertura ausente nueva
        // no es hipótesis: queda suprimida y contada.
        let subject = identity("app-a", "win-1", 4242, 777);
        let applied = |outcome: ApplyOutcome| matches!(outcome, ApplyOutcome::Applied { .. });
        let mut situation = Situation::new();
        assert!(applied(situation.declare_source(src("feed"))));
        assert!(applied(situation.declare_source(src("feed2"))));
        assert!(applied(situation.apply(entity_event(
            "feed",
            1,
            subject.clone(),
            "health.application",
            "app",
            1,
            ObservationLevel::Observed,
            BasisRef::source("situation.feed")
        ))));
        assert!(applied(situation.apply(entity_event(
            "feed",
            2,
            subject.clone(),
            "health.facet",
            "process",
            2,
            ObservationLevel::Verified,
            BasisRef::evidence("situation.source_present")
        ))));
        assert!(applied(situation.apply(relation_event(
            "feed",
            3,
            subject.clone(),
            "health.facet",
            "process",
            "health.attributed_to",
            "health.application",
            "app",
            3,
            ObservationLevel::Deduced,
            BasisRef::rule("situation.monotonic_revision")
        ))));
        assert!(applied(situation.apply(entity_event(
            "feed2",
            1,
            subject.clone(),
            "health.facet",
            "queue",
            4,
            ObservationLevel::Deduced,
            BasisRef::rule("situation.monotonic_revision")
        ))));
        let trace_a = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let trace_b = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let base_health = health_with_situation(
            situation.snapshot(),
            vec![error(trace_a, "00000000000000e1", "service_identity")],
            vec![error(trace_b, "00000000000000e2", "unattributed")],
        );
        let base = capsule_of(&base_health);
        let removed_ref = base
            .items
            .iter()
            .find(|item| item.kind == "entity" && item.summary.contains("\"entity_id\":\"queue\""))
            .expect("entidad deducida de feed2 presente")
            .reference
            .clone();
        assert!(applied(situation.report_source_missing(&src("feed2"))));
        let next_health = health_with_situation(
            situation.snapshot(),
            vec![],
            vec![
                error(trace_a, "00000000000000e1", "unattributed"),
                error(trace_b, "00000000000000e2", "unattributed"),
            ],
        );
        let next = capsule_of(&next_health);
        let delta = next.delta_since(&base).expect("delta mismo ámbito");
        assert_eq!(delta.entries.len(), 2, "{delta:?}");
        assert_eq!(delta.suppressed_without_hypothesis, 1);
        assert_eq!(delta.reaffirmed_without_material_change, 0);
        let removed = delta
            .entries
            .iter()
            .find(|entry| entry.reference == removed_ref)
            .expect("retirada entregada");
        assert_eq!(removed.change, DeltaChange::Removed);
        assert_eq!(removed.level, Some(ObservationLevel::Deduced));
        assert_eq!(
            removed.basis,
            BasisRef::rule("situation.monotonic_revision")
        );
        assert_eq!(removed.previous_level, None);
        assert_eq!(removed.subject_revision, Some(4));
        assert_eq!(removed.origin, "feed2");
        assert_eq!(removed.revision, delta.to_revision);
        let attribution = delta
            .entries
            .iter()
            .find(|entry| entry.kind == "error")
            .expect("cambio de atribución entregado");
        assert_eq!(attribution.change, DeltaChange::Changed);
        assert_eq!(
            attribution.reference,
            format!("x-{trace_a}-00000000000000e1")
        );
        assert_eq!(attribution.level, Some(ObservationLevel::Observed));
        assert_eq!(
            attribution.previous_level,
            Some(Some(ObservationLevel::Observed))
        );
        assert_eq!(attribution.subject_revision, None);
        assert_eq!(attribution.origin, "health.trace_spans");
        // La retirada no se amplía (ya no está en la cápsula
        // actual); el error atribuido sí, con autorización.
        let removed_expand = delta.expand(&next, &removed_ref, Some(&auth_sess_a()));
        assert!(!removed_expand.expanded, "{removed_expand:?}");
        assert_eq!(
            removed_expand.expand_denied_reason,
            Some("referencia_retirada")
        );
        let error_expand =
            delta.expand(&next, &attribution.reference.clone(), Some(&auth_sess_a()));
        assert!(error_expand.expanded, "{error_expand:?}");
        let detail = error_expand.detail.expect("detalle ampliado");
        assert!(detail.contains(trace_a), "{detail}");
        assert!(
            detail.contains("\"attribution_level\":\"absent\""),
            "{detail}"
        );
    }

    #[test]
    fn delta_entre_ambitos_distintos_es_error_declarado() {
        // AC1: otra sesión, otro sujeto o una base futura no
        // se mezclan; la misma revisión entrega delta vacío.
        let health = rich_health();
        let base = capsule_of(&health);
        let same = base.delta_since(&base).expect("misma revisión");
        assert!(same.entries.is_empty());
        assert_eq!(same.from_revision, same.to_revision);
        assert_eq!(same.suppressed_without_hypothesis, 0);
        assert_eq!(same.reaffirmed_without_material_change, 0);
        let other_session = build(CapsuleInputs {
            health: &health,
            session_instance: "sess-b",
            raw_context_bytes: 0,
            approved_evidence: None,
        });
        let session_error = base.delta_since(&other_session).unwrap_err();
        assert_eq!(
            session_error,
            CapsuleDeltaError::SessionMismatch {
                previous_session: "sess-b".to_string(),
                current_session: "sess-a".to_string(),
            }
        );
        assert_eq!(session_error.code(), "capsule_session_mismatch");
        let mut foreign = rich_health();
        foreign.identity = identity("app-b", "win-9", 9999, 111);
        let foreign_capsule = capsule_of(&foreign);
        let subject_error = base.delta_since(&foreign_capsule).unwrap_err();
        assert_eq!(subject_error, CapsuleDeltaError::SubjectMismatch);
        assert_eq!(subject_error.code(), "capsule_subject_mismatch");
        let mut future = base.clone();
        future.revision += 10;
        assert_eq!(
            base.delta_since(&future),
            Err(CapsuleDeltaError::BaselineAhead {
                previous_revision: future.revision,
                current_revision: base.revision,
            })
        );
    }

    #[test]
    fn referencia_solo_se_amplia_con_autorizacion_de_la_sesion() {
        // AC3: el contenido de una referencia entregada solo
        // viaja con la autorización de esta sesión y en la
        // revisión del delta; los consumidores actuales
        // (`item`/`page`/`project_semantics`/`to_json`) no
        // cambian.
        let fixture = delta_fixture();
        let delta = &fixture.delta;
        let expanded = delta.expand(&fixture.next, &fixture.relation_ref, Some(&auth_sess_a()));
        assert!(expanded.expanded, "{expanded:?}");
        assert_eq!(expanded.kind, Some("relation"));
        assert_eq!(expanded.level, Some(ObservationLevel::Verified));
        assert_eq!(expanded.revision, delta.to_revision);
        assert!(
            expanded
                .summary
                .as_deref()
                .is_some_and(|s| s.contains("\"relation_kind\":\"health.attributed_to\"")),
            "{expanded:?}"
        );
        assert!(
            expanded
                .detail
                .as_deref()
                .is_some_and(|d| d.contains("\"view\"")),
            "{expanded:?}"
        );
        let denied_cases = [
            (
                delta.expand(&fixture.next, &fixture.relation_ref, None),
                "sin_autorizacion",
            ),
            (
                delta.expand(
                    &fixture.next,
                    &fixture.relation_ref,
                    SessionExpansionAuthorization::for_session("sess-b").as_ref(),
                ),
                "sesion_no_coincide",
            ),
            (
                delta.expand(&fixture.base, &fixture.relation_ref, Some(&auth_sess_a())),
                "revision_no_coincide",
            ),
            (
                delta.expand(&fixture.next, &fixture.tool_ref, Some(&auth_sess_a())),
                "referencia_no_entregada",
            ),
        ];
        for (denied, reason) in denied_cases {
            assert!(!denied.expanded, "{denied:?}");
            assert_eq!(denied.expand_denied_reason, Some(reason));
            assert_eq!(denied.revision, delta.to_revision);
            let json = denied.to_json();
            assert!(!json.contains("\"detail\""), "{json}");
            assert!(!json.contains("health.attributed_to"), "{json}");
            assert!(
                json.contains(&format!("\"expand_denied_reason\":\"{reason}\"")),
                "{json}"
            );
        }
        // Etiqueta cruzada tras la entrega: no se amplía.
        let mut stale = fixture.next.clone();
        for item in stale
            .items
            .iter_mut()
            .filter(|item| item.reference == fixture.relation_ref)
        {
            item.basis = BasisRef::rule("situation.monotonic_revision");
        }
        let crossed = delta.expand(&stale, &fixture.relation_ref, Some(&auth_sess_a()));
        assert!(!crossed.expanded, "{crossed:?}");
        assert_eq!(crossed.expand_denied_reason, Some("nivel_base_no_coincide"));
        // Consumidores actuales intactos sobre la misma cápsula.
        let item = fixture
            .next
            .item(&fixture.relation_ref)
            .expect("item actual resuelve como antes")
            .clone();
        let page = fixture.next.page(0, 2048).expect("página actual");
        assert!(page.contains("\"schema\":\"begira-capsule\""), "{page}");
        assert!(page.contains("\"schema_version\":1"), "{page}");
        let projection = fixture.next.project_semantics(
            &fixture.relation_ref,
            item.level,
            &item.basis,
            Some(&auth_sess_a()),
        );
        assert!(projection.expanded, "{projection:?}");
        assert_eq!(
            projection.category.as_deref(),
            Some("relation.health.attributed_to")
        );
        assert!(fixture.next.to_json().contains("\"schema_version\":1"));
    }
}
