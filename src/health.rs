//! Salud y errores de la aplicación activa (BEG-122): proyección
//! explicativa que unifica lo que los productores existentes ya
//! miden, sin colectores nuevos.
//!
//! Qué unifica, por productor (todos ya acotados y saneados):
//! - `process.rs` (BEG-028/BEG-120): identidad observada de la
//!   aplicación activa, vivencia de la instancia y presión PSI
//!   del grupo (cpu/memoria/io por recurso, con incrementos).
//!   La presión es **del grupo**, jamás atribuida automáticamente
//!   a la aplicación: se presenta como contexto de salud.
//! - `pressure.rs` (BEG-031): libro de presión de la cola entre
//!   el origen y su evaluación (pendiente, en vuelo, descartes
//!   y época de resincronización). Coste de mantener la ayuda
//!   activa, separado por causa en su propio resumen; aquí viaja
//!   como factor de salud sin contenido de usuario.
//! - `otlp.rs` (BEG-029): tramos **saneados** ya almacenados.
//!   Solo se leen los campos de su lista cerrada (ids, nombre,
//!   servicio, tiempos, procedencia `obi`/`sdk`/`unknown` y el
//!   enlace de dominio `begira.instance`/`begira.operation` ya
//!   resuelto a ids). Nada de cuerpos, cabeceras ni atributos
//!   ajenos llega a este módulo: el saneamiento es previo.
//! - `obi.rs` (BEG-030/BEG-073/BEG-100): contexto **opcional**
//!   de productor eBPF separado. Su ausencia es ausencia
//!   declarada con motivo cerrado (`not_configured`,
//!   `unknown_no_sample`, `unknown_stale_sample`), nunca un
//!   dato inventado ni una presencia fingida: la disponibilidad
//!   jamás se sondea y la caducidad es monotónica.
//!
//! Proyección sobre la situación (BEG-121): cada explicación
//! construye una [`Situation`] efímera —sin estado propio entre
//! consultas— declarando las cuatro fuentes por su nombre y
//! aplicando, solo cuando la identidad BEG-120 es verificable
//! (aplicación, ventana, PID y generación conocidos), la
//! entidad de la aplicación, una entidad por factor presente y
//! una por error atribuido, con relaciones `health.attributed_to`
//! error→aplicación. Los factores ausentes se declaran perdidos
//! en la cobertura (`report_source_missing`): el snapshot de la
//! respuesta declara revisión, cobertura y contadores. Con
//! identidad incompleta la proyección se declara
//! `identity_unverifiable:<campo>` en vez de rellenar ejes: los
//! factores siguen explicados y la atribución por servicio o
//! dominio se declara aparte, sin entrar en la situación.
//!
//! Errores y atribución (AC#1/#2): un tramo conservado es señal
//! de error cuando su nombre —campo conservado por BEG-029—
//! contiene el segmento `error` (regla deducida
//! `health.error_signal`): el `status` OTLP **no** se conserva
//! en la ingesta (se descarta contado), así que jamás se
//! presenta un estado OTLP como observado. Un error solo se
//! atribuye a la aplicación por identidad explícita: enlace de
//! dominio de la traza (`begira.instance`/`begira.operation`)
//! o `service.name` del tramo igual a la aplicación de la
//! identidad observada (regla `health.attribution`). Todo
//! error sin correspondencia queda en `unattributed_errors`
//! con su trace ID, declarado y sin fusionar: la proximidad
//! temporal nunca crea atribución.
//!
//! Sin contenido de red ni secretos (AC#4): la salida solo
//! lleva números, enums cerrados, ids de correlación y el
//! nombre ya saneado de la operación —lo mismo que la
//! explicación de BEG-029 expone—. Atributos ajenos, eventos,
//! `status` y cuerpos se descartaron antes de almacenar y sus
//! valores nunca llegan aquí; solo viajan los conteos
//! `dropped_*` por traza. Este módulo no captura tráfico, no
//! abre red y no lee nada: consume instantáneas ya tomadas.
//!
//! Presupuesto de atención (BEG-144): la explicación lleva
//! además `attention`, la foto por clase del libro común
//! (`attention.rs`) que quien llama aporta ya tomada; sin
//! libro aportado se declara ausente (`sin_productor`). No es
//! un quinto factor de la situación: es el consumo de la
//! propia Begira junto a la salud que explica, visible sin
//! mezclarlo con la presión del grupo ni con errores ajenos.

#![allow(dead_code)]

use crate::attention::AttentionSnapshot;
use crate::evidence::json_string;
use crate::obi::{availability_of, last_sample_age_ms, producer_source_of, ObiConfig, ObiCounters};
use crate::ontology::{BasisRef, ObservationLevel};
use crate::otlp::TraceSnapshot;
use crate::pressure::PressureSnapshot as QueuePressureSnapshot;
use crate::process::{Observation, PressureOutcome};
use crate::situation::{
    EntityEvent, EntityId, EntityKind, RelationEvent, RelationKind, Situation, SituationEvent,
    SituationSnapshot, SourceId, SubjectKey,
};

/// Esquema propio de la explicación de salud. Sin literal de
/// tarea en el payload, como el sobre de observación (BEG-113).
pub const HEALTH_SCHEMA: &str = "begira-health";
/// Versión del esquema de salud emitido aquí.
pub const HEALTH_SCHEMA_VERSION: u32 = 1;

/// Máximo de errores listados por clase (atribuidos y no
/// atribuidos) en una explicación; el exceso se cuenta en
/// `errors_truncated`, nunca se omite en silencio.
pub const MAX_ERRORS_LISTED: usize = 64;

const SRC_PROCESS: &str = "process";
const SRC_QUEUE: &str = "pressure";
const SRC_TRACES: &str = "traces";
const SRC_OBI: &str = "obi";

fn source_ref(id: &str) -> BasisRef {
    BasisRef::source(id)
}
fn rule_ref(id: &str) -> BasisRef {
    BasisRef::rule(id)
}
fn basis_triple(basis: &BasisRef) -> String {
    format!(
        "\"basis_kind\":{},\"basis_id\":{},\"basis\":{}",
        json_string(basis.kind().as_str()),
        json_string(basis.id()),
        json_string(&basis.render())
    )
}
fn opt_str_json(value: Option<&str>) -> String {
    value.map(json_string).unwrap_or_else(|| "null".to_string())
}

/// Entradas ya tomadas de los productores existentes. Ninguna
/// se lee aquí: quien llama pasa instantáneas vigentes (en
/// `serve`, la observación bajo demanda, la foto de la cola y
/// las copias acotadas de las trazas). `None` = productor sin
/// dato en esta consulta: ausencia declarada, nunca inventada.
pub struct HealthInputs<'a> {
    /// Identidad unificada BEG-120 de la aplicación activa.
    pub identity: &'a crate::process::ObservedIdentity,
    /// Observación de proceso/PSI (BEG-028), si se tomó.
    pub observation: Option<&'a Observation>,
    /// Foto del libro de presión de cola (BEG-031), si se tomó.
    pub queue: Option<&'a QueuePressureSnapshot>,
    /// Copias saneadas de las trazas almacenadas (BEG-029);
    /// `None` = productor de trazas ausente en esta consulta.
    pub traces: Option<&'a [TraceSnapshot]>,
    /// Configuración, contadores y ahora monotónico de OBI
    /// (BEG-030/BEG-100); `None` = contexto OBI no aportado.
    pub obi: Option<(&'a ObiConfig, &'a ObiCounters, u64)>,
    /// Foto del presupuesto de atención común (BEG-144) de la
    /// sesión, si el llamante la aporta; `None` = libro no
    /// aportado y la explicación lo declara ausente.
    pub attention: Option<&'a AttentionSnapshot>,
}

/// Un error atribuido a la aplicación activa: identidad y
/// trace ID cuando existen, duración medida y la vía de
/// atribución declarada. Sin contenido de red ni secretos.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttributedError {
    pub trace_id: String,
    pub span_id: String,
    pub span_name: String,
    pub service: Option<String>,
    pub duration_ns: u64,
    /// `domain_link` (enlace explícito BEG-015) o
    /// `service_identity` (`service.name` igual a la aplicación
    /// de la identidad BEG-120).
    pub attribution: &'static str,
    pub domain_instance: Option<String>,
    pub domain_operation: Option<String>,
}

impl AttributedError {
    fn to_json(&self) -> String {
        format!(
            "{{\"trace_id\":{},\"span_id\":{},\"name\":{},\"service\":{},\"duration_ns\":{},\"attribution\":{},\"domain_instance\":{},\"domain_operation\":{}}}",
            json_string(&self.trace_id),
            json_string(&self.span_id),
            json_string(&self.span_name),
            opt_str_json(self.service.as_deref()),
            self.duration_ns,
            json_string(self.attribution),
            opt_str_json(self.domain_instance.as_deref()),
            opt_str_json(self.domain_operation.as_deref()),
        )
    }
}

/// Señal de error deducida (regla `health.error_signal`): el
/// nombre conservado de la operación contiene el segmento
/// `error` separado por no alfanuméricos (`error-oculto`,
/// `error_oculto`, `pago.error`). `terror` o `errores` no
/// cuentan: el segmento debe ser exactamente `error`.
fn is_error_span(name: &str) -> bool {
    name.to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|segment| segment == "error")
}

/// Estado de un factor de salud: presente (observado, con su
/// base) o ausente declarado con motivo cerrado.
pub struct Facet {
    pub producer: &'static str,
    /// `Some(motivo)` = ausente declarado; `None` = presente.
    pub absent_reason: Option<&'static str>,
    pub basis: BasisRef,
    /// Campos propios del factor ya renderizados (sin llaves).
    pub fields: String,
}

impl Facet {
    fn to_json(&self) -> String {
        match self.absent_reason {
            Some(reason) => format!(
                "{{\"producer\":{},\"state\":\"absent\",\"reason\":{},\"level\":\"absent\",{},\"fields\":{{{}}}}}",
                json_string(self.producer),
                json_string(reason),
                basis_triple(&self.basis),
                self.fields,
            ),
            None => format!(
                "{{\"producer\":{},\"state\":\"present\",\"level\":\"observed\",{},\"fields\":{{{}}}}}",
                json_string(self.producer),
                basis_triple(&self.basis),
                self.fields,
            ),
        }
    }

    fn present(&self) -> bool {
        self.absent_reason.is_none()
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

/// Explicación de salud completa: factores unificados, errores
/// atribuidos y no atribuidos, y la situación proyectada.
pub struct HealthExplanation {
    pub identity: crate::process::ObservedIdentity,
    pub facet_process: Facet,
    pub facet_queue: Facet,
    pub facet_traces: Facet,
    pub facet_obi: Facet,
    pub attributed_errors: Vec<AttributedError>,
    pub unattributed_errors: Vec<AttributedError>,
    pub errors_truncated: usize,
    /// Campo de identidad que impidió proyectar sobre la
    /// situación (`app_name`/`window_id`/`generation`), si lo
    /// hubo. Declarado, jamás rellenado.
    pub identity_unverifiable: Option<&'static str>,
    pub situation: SituationSnapshot,
    /// Foto del presupuesto común (BEG-144) aportada por quien
    /// llama; `None` se renderiza ausente declarado.
    pub attention: Option<AttentionSnapshot>,
}

fn psi_resource_json(outcome: &Result<crate::process::ResourcePressure, &'static str>) -> String {
    match outcome {
        Ok(r) => format!(
            "{{\"state\":\"present\",\"some_avg10\":{},\"some_avg60\":{},\"some_avg300\":{},\"some_total_us\":{},\"full_avg10\":{},\"full_avg60\":{},\"full_avg300\":{},\"full_total_us\":{}}}",
            r.some.avg10, r.some.avg60, r.some.avg300, r.some.total_us,
            r.full.avg10, r.full.avg60, r.full.avg300, r.full.total_us,
        ),
        Err(reason) => format!(
            "{{\"state\":\"absent\",\"reason\":{}}}",
            json_string(reason)
        ),
    }
}

fn process_facet(observation: Option<&Observation>) -> Facet {
    let Some(obs) = observation else {
        return absent_facet(SRC_PROCESS, "sin_observacion");
    };
    let (psi, deltas) = match &obs.pressure {
        PressureOutcome::Available(snap) => {
            let d = obs.deltas.unwrap_or_default();
            (
                format!(
                    "{{\"state\":\"present\",\"scope\":{},\"attribution\":\"cgroup_v2_group\",\"cpu\":{},\"memory\":{},\"io\":{}}}",
                    json_string(&snap.scope),
                    psi_resource_json(&snap.cpu),
                    psi_resource_json(&snap.memory),
                    psi_resource_json(&snap.io),
                ),
                format!(
                    "{{\"cpu_some_us\":{},\"cpu_full_us\":{},\"memory_some_us\":{},\"memory_full_us\":{},\"io_some_us\":{},\"io_full_us\":{}}}",
                    d.cpu_some_us, d.cpu_full_us, d.memory_some_us, d.memory_full_us,
                    d.io_some_us, d.io_full_us,
                ),
            )
        }
        PressureOutcome::Unavailable { reason, scope } => (
            format!(
                "{{\"state\":\"absent\",\"reason\":{},\"scope\":{}}}",
                json_string(reason),
                opt_str_json(scope.as_deref()),
            ),
            "null".to_string(),
        ),
    };
    Facet {
        producer: SRC_PROCESS,
        absent_reason: None,
        basis: source_ref("health.process_psi"),
        fields: format!(
            "\"liveness\":{},\"detail\":{},\"pid_reused\":{},\"scope_changed\":{},\"current_scope\":{},\"psi\":{},\"deltas\":{}",
            json_string(obs.liveness.as_str()),
            json_string(obs.detail),
            obs.pid_reused,
            obs.scope_changed,
            opt_str_json(obs.current_scope.as_deref()),
            psi,
            deltas,
        ),
    }
}

fn queue_facet(queue: Option<&QueuePressureSnapshot>) -> Facet {
    let Some(q) = queue else {
        return absent_facet(SRC_QUEUE, "sin_productor");
    };
    let paused = q
        .paused
        .iter()
        .map(|s| json_string(s.as_str()))
        .collect::<Vec<_>>()
        .join(",");
    Facet {
        producer: SRC_QUEUE,
        absent_reason: None,
        basis: source_ref("health.queue_pressure"),
        fields: format!(
            "\"pending\":{},\"in_flight\":{},\"buffered_bytes\":{},\"dropped_overflow\":{},\"dropped_bytes\":{},\"dropped_since_resync\":{},\"resync_epoch\":{},\"applied_bytes\":{},\"paused_sources\":[{}]",
            q.pending, q.in_flight, q.buffered_bytes, q.dropped_overflow,
            q.dropped_bytes, q.dropped_since_resync, q.resync_epoch,
            q.applied_bytes, paused,
        ),
    }
}

/// Recoge los errores de las copias saneadas y los atribuye
/// solo por identidad explícita. Orden determinista por
/// `(trace_id, span_id)`. Devuelve (atribuidos, no atribuidos,
/// truncados por la cota de listado).
fn collect_errors(
    identity: &crate::process::ObservedIdentity,
    traces: Option<&[TraceSnapshot]>,
) -> (Vec<AttributedError>, Vec<AttributedError>, usize) {
    let Some(traces) = traces else {
        return (Vec::new(), Vec::new(), 0);
    };
    let mut attributed: Vec<AttributedError> = Vec::new();
    let mut unattributed: Vec<AttributedError> = Vec::new();
    let mut ordered: Vec<&TraceSnapshot> = traces.iter().collect();
    ordered.sort_by(|a, b| a.trace_id.cmp(&b.trace_id));
    for snap in ordered {
        let mut spans: Vec<&crate::otlp::SanitizedSpan> = snap.spans.iter().collect();
        spans.sort_by(|a, b| a.span_id.cmp(&b.span_id));
        for span in spans {
            if !is_error_span(&span.name) {
                continue;
            }
            let (attribution, domain_instance, domain_operation) =
                if let Some((instance, operation)) = &snap.domain_link {
                    (
                        "domain_link",
                        Some(instance.as_str().to_string()),
                        Some(operation.as_str().to_string()),
                    )
                } else if let (Some(app), Some(service)) =
                    (identity.app_name.as_deref(), span.service.as_deref())
                {
                    if app == service {
                        ("service_identity", None, None)
                    } else {
                        ("", None, None)
                    }
                } else {
                    ("", None, None)
                };
            let error = AttributedError {
                trace_id: snap.trace_id.clone(),
                span_id: span.span_id.clone(),
                span_name: span.name.clone(),
                service: span.service.clone(),
                duration_ns: span.duration_ns(),
                attribution: if attribution.is_empty() {
                    "unattributed"
                } else {
                    attribution
                },
                domain_instance,
                domain_operation,
            };
            if attribution.is_empty() {
                unattributed.push(error);
            } else {
                attributed.push(error);
            }
        }
    }
    let mut truncated = 0usize;
    for list in [&mut attributed, &mut unattributed] {
        if list.len() > MAX_ERRORS_LISTED {
            truncated += list.len() - MAX_ERRORS_LISTED;
            list.truncate(MAX_ERRORS_LISTED);
        }
    }
    (attributed, unattributed, truncated)
}

fn traces_facet(
    traces: Option<&[TraceSnapshot]>,
    attributed_count: usize,
    unattributed_count: usize,
) -> Facet {
    let Some(traces) = traces else {
        return absent_facet(SRC_TRACES, "sin_productor");
    };
    if traces.is_empty() {
        return absent_facet(SRC_TRACES, "sin_trazas");
    }
    let span_count: usize = traces.iter().map(|t| t.spans.len()).sum();
    let (mut d_attr, mut d_events, mut d_fields) = (0u64, 0u64, 0u64);
    for t in traces {
        d_attr += t.dropped.attributes;
        d_events += t.dropped.events;
        d_fields += t.dropped.fields;
    }
    Facet {
        producer: SRC_TRACES,
        absent_reason: None,
        basis: source_ref("health.trace_spans"),
        fields: format!(
            "\"trace_count\":{},\"span_count\":{},\"errors_attributed\":{},\"errors_unattributed\":{},\"dropped_attributes\":{},\"dropped_events\":{},\"dropped_fields\":{}",
            traces.len(), span_count, attributed_count, unattributed_count,
            d_attr, d_events, d_fields,
        ),
    }
}

fn obi_facet(obi: Option<(&ObiConfig, &ObiCounters, u64)>) -> Facet {
    let Some((config, counters, now_mono_ms)) = obi else {
        return absent_facet(SRC_OBI, "sin_productor");
    };
    let availability = availability_of(config, counters, now_mono_ms);
    let producer_source = producer_source_of(config, counters);
    let age = last_sample_age_ms(counters, now_mono_ms);
    let age_json = age
        .map(|v| v.to_string())
        .unwrap_or_else(|| "null".to_string());
    let fields = format!(
        "\"target_service\":{},\"producer_label\":{},\"producer_source\":{},\"availability\":{},\"origin_verified\":{},\"accepted\":{},\"out_of_scope\":{},\"last_sample_age_ms\":{},\"freshness_clock\":\"monotonic\"",
        opt_str_json(config.target_service()),
        opt_str_json(config.producer_label()),
        json_string(producer_source.as_str()),
        json_string(availability.as_str()),
        counters.accepted > 0
            && (counters.last_accepted_monotonic_ms.is_some()
                || counters.last_accepted_unix_ms.is_some()),
        counters.accepted,
        counters.out_of_scope,
        age_json,
    );
    if availability.as_str() == "recently_observed" {
        Facet {
            producer: SRC_OBI,
            absent_reason: None,
            basis: source_ref("health.obi_counters"),
            fields,
        }
    } else {
        // Contexto OBI ausente declarado: la facet conserva los
        // contadores observados (0 muestras) en `fields` vía el
        // estado ausente; jamás se inventa una muestra.
        let mut facet = absent_facet(
            SRC_OBI,
            match availability.as_str() {
                "not_configured" => "not_configured",
                "unknown_stale_sample" => "unknown_stale_sample",
                _ => "unknown_no_sample",
            },
        );
        facet.fields = fields;
        facet
    }
}

/// Id de entidad de error: trace+span acotado a 64 (con los ids
/// OTLP validados mide 49); si aun así excediera, solo el span.
fn error_entity_id(error: &AttributedError) -> String {
    let both = format!("{}-{}", error.trace_id, error.span_id);
    if both.len() <= 64 {
        both
    } else {
        error.span_id.clone()
    }
}

/// Proyecta los factores presentes y los errores atribuidos
/// sobre una [`Situation`] efímera (BEG-121). Las fuentes se
/// declaran siempre; las ausentes se declaran perdidas en el
/// mismo lote (cobertura explícita). Sin identidad verificable
/// no entra evento alguno y se devuelve el campo que falta.
fn project_situation(
    identity: &crate::process::ObservedIdentity,
    facets: [&Facet; 4],
    attributed_errors: &[AttributedError],
) -> (SituationSnapshot, Option<&'static str>) {
    let mut situation = Situation::new();
    let sources = [SRC_PROCESS, SRC_QUEUE, SRC_TRACES, SRC_OBI];
    for (idx, name) in sources.iter().enumerate() {
        let _ = situation.declare_source(SourceId::new(name).expect("nombre fijo valido"));
        if !facets[idx].present() {
            let _ =
                situation.report_source_missing(&SourceId::new(name).expect("nombre fijo valido"));
        }
    }
    let unverifiable = match SubjectKey::from_identity(identity) {
        Ok(_) => None,
        Err(field) => Some(field),
    };
    if unverifiable.is_some() {
        return (situation.snapshot(), unverifiable);
    }
    let mut seqs: std::collections::BTreeMap<&'static str, u64> = std::collections::BTreeMap::new();
    let next_seq =
        |seqs: &mut std::collections::BTreeMap<&'static str, u64>, source: &'static str| -> u64 {
            let entry = seqs.entry(source).or_insert(0);
            *entry += 1;
            *entry
        };
    let mut revision: u64 = 0;
    let next_revision = |revision: &mut u64| -> u64 {
        *revision += 1;
        *revision
    };
    let app_kind = EntityKind::new("health.application").expect("literal fijo valido");
    let app_id = EntityId::new("app").expect("literal fijo valido");
    // La aplicación la afirma el primer productor presente.
    let app_source = sources
        .iter()
        .zip(facets.iter())
        .find(|(_, f)| f.present())
        .map(|(name, _)| *name);
    if let Some(source_name) = app_source {
        let basis = match source_name {
            SRC_PROCESS => source_ref("health.process_psi"),
            SRC_QUEUE => source_ref("health.queue_pressure"),
            SRC_TRACES => source_ref("health.trace_spans"),
            _ => source_ref("health.obi_counters"),
        };
        let _ = situation.apply(SituationEvent::Entity(EntityEvent {
            source: SourceId::new(source_name).expect("nombre fijo valido"),
            seq: next_seq(&mut seqs, source_name),
            subject: identity.clone(),
            kind: app_kind.clone(),
            id: app_id.clone(),
            revision: next_revision(&mut revision),
            level: ObservationLevel::Observed,
            basis,
        }));
    }
    // Un factor presente por productor presente.
    let facet_basis = [
        "health.process_psi",
        "health.queue_pressure",
        "health.trace_spans",
        "health.obi_counters",
    ];
    for (idx, facet) in facets.iter().enumerate() {
        if !facet.present() {
            continue;
        }
        let _ = situation.apply(SituationEvent::Entity(EntityEvent {
            source: SourceId::new(sources[idx]).expect("nombre fijo valido"),
            seq: next_seq(&mut seqs, sources[idx]),
            subject: identity.clone(),
            kind: EntityKind::new("health.facet").expect("literal fijo valido"),
            id: EntityId::new(sources[idx]).expect("nombre fijo valido"),
            revision: next_revision(&mut revision),
            level: ObservationLevel::Observed,
            basis: source_ref(facet_basis[idx]),
        }));
    }
    // Errores atribuidos: entidad + relación a la aplicación.
    if app_source.is_some() {
        let error_kind = EntityKind::new("health.error").expect("literal fijo valido");
        let relation_kind = RelationKind::new("health.attributed_to").expect("literal fijo valido");
        for error in attributed_errors {
            let Ok(entity_id) = EntityId::new(&error_entity_id(error)) else {
                continue;
            };
            let _ = situation.apply(SituationEvent::Entity(EntityEvent {
                source: SourceId::new(SRC_TRACES).expect("nombre fijo valido"),
                seq: next_seq(&mut seqs, SRC_TRACES),
                subject: identity.clone(),
                kind: error_kind.clone(),
                id: entity_id.clone(),
                revision: next_revision(&mut revision),
                level: ObservationLevel::Observed,
                basis: source_ref("health.trace_spans"),
            }));
            let _ = situation.apply(SituationEvent::Relation(RelationEvent {
                source: SourceId::new(SRC_TRACES).expect("nombre fijo valido"),
                seq: next_seq(&mut seqs, SRC_TRACES),
                from_subject: identity.clone(),
                from_kind: error_kind.clone(),
                from_id: entity_id,
                kind: relation_kind.clone(),
                to_subject: identity.clone(),
                to_kind: app_kind.clone(),
                to_id: app_id.clone(),
                revision: next_revision(&mut revision),
                level: ObservationLevel::Deduced,
                basis: rule_ref("health.attribution"),
            }));
        }
    }
    (situation.snapshot(), None)
}

impl HealthExplanation {
    /// Construye la explicación desde instantáneas ya tomadas
    /// de los productores existentes (sin lecturas nuevas).
    pub fn build(inputs: HealthInputs<'_>) -> Self {
        let (attributed_errors, unattributed_errors, errors_truncated) =
            collect_errors(inputs.identity, inputs.traces);
        let facet_process = process_facet(inputs.observation);
        let facet_queue = queue_facet(inputs.queue);
        let facet_traces = traces_facet(
            inputs.traces,
            attributed_errors.len(),
            unattributed_errors.len(),
        );
        let facet_obi = obi_facet(inputs.obi);
        let (situation, identity_unverifiable) = project_situation(
            inputs.identity,
            [&facet_process, &facet_queue, &facet_traces, &facet_obi],
            &attributed_errors,
        );
        Self {
            identity: inputs.identity.clone(),
            facet_process,
            facet_queue,
            facet_traces,
            facet_obi,
            attributed_errors,
            unattributed_errors,
            errors_truncated,
            identity_unverifiable,
            situation,
            attention: inputs.attention.copied(),
        }
    }

    /// Sobre `begira-health/1`: identidad declarada, cada factor
    /// con su estado y base, errores por clase y la situación
    /// proyectada (o su `identity_unverifiable` declarado).
    pub fn to_json(&self) -> String {
        let errors = |list: &[AttributedError]| {
            list.iter()
                .map(AttributedError::to_json)
                .collect::<Vec<_>>()
                .join(",")
        };
        let situation = match self.identity_unverifiable {
            Some(field) => format!(
                "{{\"identity_unverifiable\":{},\"snapshot\":{}}}",
                json_string(field),
                self.situation.to_json(),
            ),
            None => self.situation.to_json(),
        };
        let attention = match &self.attention {
            Some(snapshot) => snapshot.to_json(),
            None => "{\"state\":\"absent\",\"reason\":\"sin_productor\"}".to_string(),
        };
        format!(
            "{{\"schema\":{},\"schema_version\":{},\"identity\":{},\"facets\":{{\"process\":{},\"pressure\":{},\"traces\":{},\"obi\":{}}},\"attention\":{},\"attributed_errors\":[{}],\"unattributed_errors\":[{}],\"errors_truncated\":{},\"limits\":{{\"error_signal\":\"nombre_de_operacion_deducido\",\"otlp_status_retained\":false,\"network_content_captured\":false,\"secrets_captured\":false,\"obi_probed\":false}},\"situation\":{}}}",
            json_string(HEALTH_SCHEMA),
            HEALTH_SCHEMA_VERSION,
            self.identity.to_json(),
            self.facet_process.to_json(),
            self.facet_queue.to_json(),
            self.facet_traces.to_json(),
            self.facet_obi.to_json(),
            attention,
            errors(&self.attributed_errors),
            errors(&self.unattributed_errors),
            self.errors_truncated,
            situation,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::otlp::TraceStore;
    use crate::pressure::PressureQueue;
    use crate::process::{
        InstanceLiveness, ObservedIdentity, PressureDeltas, PressureSnapshot as PsiSnapshot,
        ProcessIdentity, PsiLine, ResourcePressure,
    };

    const TRACE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const SPAN: &str = "00000000000000e1";

    fn identity(app: Option<&str>, window: Option<&str>) -> ObservedIdentity {
        ObservedIdentity::new(
            app.map(str::to_string),
            window.map(str::to_string),
            ProcessIdentity {
                pid: 4242,
                start_ticks: Some(777),
                scope: Some("/user.slice/app.scope".to_string()),
                uid: Some(1000),
                cwd: None,
                exe: None,
            },
        )
    }

    fn line(total_us: u64) -> PsiLine {
        PsiLine {
            avg10: 1.5,
            avg60: 2.5,
            avg300: 3.5,
            total_us,
        }
    }

    fn observation(memory_absent: bool) -> Observation {
        let resource = |t: u64| ResourcePressure {
            some: line(t),
            full: line(t / 2),
        };
        Observation {
            identity: ProcessIdentity {
                pid: 4242,
                start_ticks: Some(777),
                scope: Some("/user.slice/app.scope".to_string()),
                uid: Some(1000),
                cwd: None,
                exe: None,
            },
            current_scope: Some("/user.slice/app.scope".to_string()),
            scope_changed: false,
            liveness: InstanceLiveness::Alive,
            detail: "same_instance",
            pid_reused: false,
            pressure: PressureOutcome::Available(PsiSnapshot {
                scope: "/user.slice/app.scope".to_string(),
                cpu: Ok(resource(300)),
                memory: if memory_absent {
                    Err("psi_missing")
                } else {
                    Ok(resource(200))
                },
                io: Ok(resource(100)),
            }),
            deltas: Some(PressureDeltas {
                cpu_some_us: 300,
                ..Default::default()
            }),
        }
    }

    fn span_json(name: &str, extra: &str) -> String {
        format!(
            "{{\"traceId\":\"{TRACE}\",\"spanId\":\"{SPAN}\",\"name\":\"{name}\",\"kind\":2,\"startTimeUnixNano\":\"1000\",\"endTimeUnixNano\":\"3000\"{extra}}}"
        )
    }

    fn payload(span: &str, service: &str) -> String {
        format!(
            "{{\"resourceSpans\":[{{\"resource\":{{\"attributes\":[{{\"key\":\"service.name\",\"value\":{{\"stringValue\":\"{service}\"}}}}]}},\"scopeSpans\":[{{\"scope\":{{\"name\":\"test\"}},\"spans\":[{span}]}}]}}]}}"
        )
    }

    fn store_with(span: &str, service: &str) -> TraceStore {
        let mut store = TraceStore::new();
        let body = payload(span, service);
        store
            .ingest_json(body.as_bytes())
            .unwrap_or_else(|_| panic!("ingesta rechazada: {body}"));
        store
    }

    /// AC1+AC2+AC4 (unitario): la aplicación emite un error que
    /// su pantalla no muestra (el tramo llega por telemetría, con
    /// `status` ERROR y atributos secretos que la ingesta
    /// descarta); la explicación lo atribuye por identidad y
    /// trace ID, y ningún secreto ni contenido cruza a la salida.
    #[test]
    fn error_oculto_atribuido_por_identidad_y_trace_sin_secretos() {
        let secret_extra = ",\"attributes\":[{\"key\":\"http.authorization\",\"value\":{\"stringValue\":\"Bearer SECRETO-UNIT\"}},{\"key\":\"db.statement\",\"value\":{\"stringValue\":\"SELECT secreto\"}}],\"events\":[{\"name\":\"ev\",\"attributes\":[{\"key\":\"csv\",\"value\":{\"stringValue\":\"SECRETO\"}}]}],\"status\":{\"code\":2,\"message\":\"fallo secreto\"}";
        let store = store_with(&span_json("error-oculto", secret_extra), "mi-app");
        let snap = store.snapshot(TRACE).expect("traza ingerida");
        let obs = observation(false);
        let queue = PressureQueue::new();
        let q = queue.snapshot();
        let id = identity(Some("mi-app"), Some("ventana-1"));
        let out = HealthExplanation::build(HealthInputs {
            identity: &id,
            observation: Some(&obs),
            queue: Some(&q),
            traces: Some(std::slice::from_ref(&snap)),
            obi: None,
            attention: None,
        });
        assert_eq!(out.attributed_errors.len(), 1);
        let err = &out.attributed_errors[0];
        assert_eq!(err.trace_id, TRACE);
        assert_eq!(err.span_id, SPAN);
        assert_eq!(err.attribution, "service_identity");
        assert_eq!(err.duration_ns, 2000);
        assert!(out.unattributed_errors.is_empty());
        // Proyectado sobre la situación: entidad de error y
        // relación atribuida vigentes, sin rechazos.
        assert_eq!(out.situation.entities.len(), 5); // app + 3 factores + error
        assert_eq!(out.situation.relations.len(), 1);
        assert_eq!(out.situation.counters.rejected, 0);
        assert!(out.identity_unverifiable.is_none());
        let json = out.to_json();
        for forbidden in ["SECRETO", "Bearer", "SELECT secreto", "fallo secreto"] {
            assert!(!json.contains(forbidden), "salida con secreto: {json}");
        }
        assert!(json.contains("\"trace_id\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\""));
        assert!(json.contains("\"network_content_captured\":false"));
        assert!(json.contains("\"otlp_status_retained\":false"));
        // OBI sin productor aportado: ausencia declarada.
        assert!(json.contains("\"producer\":\"obi\",\"state\":\"absent\""));
        assert!(json.contains("\"reason\":\"sin_productor\""));
    }

    /// AC2 (negativo): un error de otro servicio sin enlace de
    /// dominio no se atribuye jamás a la aplicación activa.
    #[test]
    fn error_de_otro_servicio_queda_no_atribuido() {
        let store = store_with(&span_json("error-ajeno", ""), "otro-svc");
        let snap = store.snapshot(TRACE).unwrap();
        let id = identity(Some("mi-app"), Some("ventana-1"));
        let out = HealthExplanation::build(HealthInputs {
            identity: &id,
            observation: None,
            queue: None,
            traces: Some(std::slice::from_ref(&snap)),
            obi: None,
            attention: None,
        });
        assert!(out.attributed_errors.is_empty());
        assert_eq!(out.unattributed_errors.len(), 1);
        assert_eq!(out.unattributed_errors[0].trace_id, TRACE);
        assert!(out
            .situation
            .relations
            .iter()
            .all(|r| r.kind.as_str() != "health.attributed_to"));
    }

    /// AC2: el enlace de dominio explícito (BEG-015) atribuye
    /// aunque el `service.name` difiera de la aplicación.
    #[test]
    fn enlace_dominio_atribuye_aunque_servicio_difiera() {
        let domain_extra = ",\"attributes\":[{\"key\":\"begira.instance\",\"value\":{\"stringValue\":\"ext-1\"}},{\"key\":\"begira.operation\",\"value\":{\"stringValue\":\"op-1\"}}]";
        let store = store_with(&span_json("error-pago", domain_extra), "otro-svc");
        let snap = store.snapshot(TRACE).unwrap();
        assert!(snap.domain_link.is_some());
        let id = identity(Some("mi-app"), Some("ventana-1"));
        let out = HealthExplanation::build(HealthInputs {
            identity: &id,
            observation: None,
            queue: None,
            traces: Some(std::slice::from_ref(&snap)),
            obi: None,
            attention: None,
        });
        assert_eq!(out.attributed_errors.len(), 1);
        let err = &out.attributed_errors[0];
        assert_eq!(err.attribution, "domain_link");
        assert_eq!(err.domain_instance.as_deref(), Some("ext-1"));
        assert_eq!(err.domain_operation.as_deref(), Some("op-1"));
        assert_eq!(err.trace_id, TRACE);
    }

    /// AC3: sin ningún productor aportado, cada factor se
    /// declara ausente con su motivo y la cobertura de la
    /// situación los muestra perdidos; nada se inventa.
    #[test]
    fn ausencia_de_productores_es_explicita() {
        let id = identity(Some("mi-app"), Some("ventana-1"));
        let out = HealthExplanation::build(HealthInputs {
            identity: &id,
            observation: None,
            queue: None,
            traces: None,
            obi: None,
            attention: None,
        });
        assert_eq!(out.facet_process.absent_reason, Some("sin_observacion"));
        assert_eq!(out.facet_queue.absent_reason, Some("sin_productor"));
        assert_eq!(out.facet_traces.absent_reason, Some("sin_productor"));
        assert_eq!(out.facet_obi.absent_reason, Some("sin_productor"));
        assert!(out.attributed_errors.is_empty());
        assert!(out.situation.entities.is_empty());
        assert_eq!(out.situation.coverage.len(), 4);
        assert!(out
            .situation
            .coverage
            .iter()
            .all(|c| c.status.as_str() == "missing"));
        let json = out.to_json();
        assert!(json.contains("\"state\":\"absent\""));
        assert!(!json.contains("\"state\":\"present\""));
        // BEG-144: sin libro aportado, la atención se declara
        // ausente junto a los factores, nunca inventada.
        assert!(json.contains("\"attention\":{\"state\":\"absent\",\"reason\":\"sin_productor\"}"));
    }

    /// AC3 (OBI): configurado sin muestra = ausente declarado
    /// `unknown_no_sample`; con muestra reciente verificada =
    /// presente con disponibilidad monotónica, jamás sondeada.
    #[test]
    fn obi_ausente_declarado_y_presente_verificado() {
        let config =
            ObiConfig::new(Some("svc-http".to_string()), Some("stub-obi".to_string())).unwrap();
        let id = identity(Some("mi-app"), Some("ventana-1"));
        let empty = ObiCounters::default();
        let out = HealthExplanation::build(HealthInputs {
            identity: &id,
            observation: None,
            queue: None,
            traces: None,
            obi: Some((&config, &empty, 10_000)),
            attention: None,
        });
        assert_eq!(out.facet_obi.absent_reason, Some("unknown_no_sample"));
        assert!(out.facet_obi.fields.contains("\"accepted\":0"));

        let recent = ObiCounters {
            accepted: 3,
            out_of_scope: 1,
            last_accepted_unix_ms: Some(123),
            last_accepted_monotonic_ms: Some(9_500),
        };
        let out = HealthExplanation::build(HealthInputs {
            identity: &id,
            observation: None,
            queue: None,
            traces: None,
            obi: Some((&config, &recent, 10_000)),
            attention: None,
        });
        assert!(out.facet_obi.present());
        assert!(out
            .facet_obi
            .fields
            .contains("\"availability\":\"recently_observed\""));
        assert!(out
            .facet_obi
            .fields
            .contains("\"producer_source\":\"observed\""));
        assert!(out.facet_obi.fields.contains("\"last_sample_age_ms\":500"));
    }

    /// Identidad sin ventana (el caso de `serve` hoy): la
    /// situación se declara `identity_unverifiable:window_id`
    /// sin rellenar ejes, pero los factores se explican y el
    /// error se sigue atribuyendo por servicio.
    #[test]
    fn identidad_sin_ventana_no_proyecta_pero_explica() {
        let store = store_with(&span_json("error-oculto", ""), "mi-app");
        let snap = store.snapshot(TRACE).unwrap();
        let id = identity(Some("mi-app"), None);
        let out = HealthExplanation::build(HealthInputs {
            identity: &id,
            observation: None,
            queue: None,
            traces: Some(std::slice::from_ref(&snap)),
            obi: None,
            attention: None,
        });
        assert_eq!(out.identity_unverifiable, Some("window_id"));
        assert!(out.situation.entities.is_empty());
        assert_eq!(out.attributed_errors.len(), 1);
        let json = out.to_json();
        assert!(json.contains("\"identity_unverifiable\":\"window_id\""));
    }

    /// PSI por recurso independiente (BEG-099): sin memoria, el
    /// factor proceso sigue presente con cpu/io y declara el
    /// recurso ausente con su motivo, sin descartar el resto.
    #[test]
    fn psi_parcial_declara_recurso_ausente() {
        let obs = observation(true);
        let id = identity(Some("mi-app"), Some("ventana-1"));
        let out = HealthExplanation::build(HealthInputs {
            identity: &id,
            observation: Some(&obs),
            queue: None,
            traces: None,
            obi: None,
            attention: None,
        });
        assert!(out.facet_process.present());
        assert!(out.facet_process.fields.contains("\"liveness\":\"alive\""));
        assert!(out
            .facet_process
            .fields
            .contains("\"memory\":{\"state\":\"absent\",\"reason\":\"psi_missing\"}"));
        assert!(out
            .facet_process
            .fields
            .contains("\"cpu\":{\"state\":\"present\""));
    }

    /// La señal de error es por segmento exacto: `terror` y
    /// nombres sin el segmento no se declaran errores.
    #[test]
    fn senal_error_por_segmento_exacto() {
        assert!(is_error_span("error-oculto"));
        assert!(is_error_span("error_oculto"));
        assert!(is_error_span("pago.ERROR"));
        assert!(!is_error_span("terror-nocturno"));
        assert!(!is_error_span("sin-errores"));
        assert!(!is_error_span("operacion-normal"));
    }

    /// BEG-144 AC3: la foto del presupuesto común aportada por
    /// quien llama viaja en la explicación junto a los
    /// factores, con consumo y denegaciones por clase; la
    /// proyección de la situación no cambia (sigue 4 fuentes).
    #[test]
    fn atencion_aportada_viaja_junto_a_la_salud() {
        use crate::attention::{AttentionBudget, AttentionClass, AttentionLimits};
        let budget = AttentionBudget::new(AttentionLimits::new(64, 64, 4));
        budget
            .try_charge(AttentionClass::PercepcionNeuronal, 9)
            .expect("hueco neuronal");
        budget
            .try_charge(AttentionClass::DecisionSemantica, 3)
            .expect("hueco semantico");
        // Denegación registrada: el profundo (techo 4) no
        // admite un coste de 5 ni en fresco.
        assert!(budget
            .try_charge(AttentionClass::RazonamientoProfundo, 5)
            .is_err());
        let snap = budget.snapshot();
        let id = identity(Some("mi-app"), Some("ventana-1"));
        let out = HealthExplanation::build(HealthInputs {
            identity: &id,
            observation: None,
            queue: None,
            traces: None,
            obi: None,
            attention: Some(&snap),
        });
        assert_eq!(out.attention, Some(snap));
        assert_eq!(out.situation.coverage.len(), 4, "la proyección no gana un factor");
        let json = out.to_json();
        assert!(json.contains("\"attention\":{\"schema\":\"begira-attention-budget\""), "{json}");
        assert!(json.contains("\"clase\":\"percepcion_neuronal\""), "{json}");
        assert!(json.contains("\"usado\":9"), "{json}");
        assert!(json.contains("\"clase\":\"decision_semantica\""), "{json}");
        assert!(json.contains("\"clase\":\"razonamiento_profundo\""), "{json}");
        assert!(json.contains("\"denegadas\":1"), "{json}");
        assert!(json.contains("\"productor\"") || json.contains("\"producer\""), "{json}");
    }
}
