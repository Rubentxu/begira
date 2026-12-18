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

#![allow(dead_code)]

use crate::evidence::{json_string, AnomalySummary};
use crate::health::HealthExplanation;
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
        SituationEvent, SourceId,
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
}
