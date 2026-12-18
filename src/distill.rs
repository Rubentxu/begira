//! Destilación de razonamiento en reglas candidatas
//! revisables (BEG-137): un borrador de regla Reflex con
//! procedencia completa que **nace inactivo** y jamás se
//! presenta como hecho. Sin aprobación humana o de agente
//! autorizado (permiso explícito + digest aprobado, el
//! mismo cauce de revisión de `proposal.rs` en BEG-079), la
//! regla destilada no puede activarse por construcción: el
//! libro de reglas activas solo cambia vía
//! [`Rulebook::activate`] sobre un borrador aprobado, y el
//! rollback restaura la versión anterior archivada.
//!
//! Qué es: [`distill_from_regression`] toma una regresión
//! mínima ya reducida (BEG-136, [`crate::findings::Minimized`]
//! con el `replay` de producción de BEG-126 como predicado)
//! y una **variante propuesta** de una familia Reflex
//! registrada (mismo `id` de base que la regla plantilla,
//! p. ej. `reflex.operation_timeout`); valída la variante
//! con la misma [`crate::reflex::validate_rules`] obligatoria
//! de BEG-126 —ventana, cooldown y cota declarados y en
//! rango, base registrada, tipos de filtro— y la contrasta
//! en replay: los casos positivos han de emitir con ella y
//! los contraejemplos no han de emitir nada. Si algo falla,
//! no hay borrador: el error es declarado y cerrado.
//! [`distill_from_system2`] hace lo mismo con la evidencia
//! de una respuesta escalada (BEG-129): los candidatos
//! aplicados de System 2 son **evidencia** de la propuesta,
//! nunca la propuesta misma ni su activación.
//!
//! Procedencia completa: de qué regresión mínima (huella de
//! los pasos conservados, intentos, mínimo-1, evidencia) o
//! de qué respuesta System 2 (preguntas, proveedor, base,
//! revisión, caducidad del candidato), con qué evidencia de
//! replay (positivos y contraejemplos con su recuento), y
//! cuándo revisarla y cuándo caduca: `review_at_ms` y
//! `expires_at_ms` son obligatorios y ordenados, sin
//! caducidad declarada no hay destilación.
//!
//! Estados explícitos: `borrador` → `aprobada` → `activa` →
//! `sustituida`/`revertida`. El JSON del borrador declara
//! siempre `verificado:false`, `permiso:false` y
//! `activa:false` salvo en estado activa: una regla
//! destilada es un candidato **deducido**, nunca un hecho
//! verificado ni un permiso de actuación.
//!
//! Búsqueda de casos (AC#4): [`CaseIndex`] guarda guiones de
//! replay por huella determinista exacta (FNV-1a sobre la
//! renderización canónica de pasos) y por clase de evento.
//! No hay base vectorial ni embeddings: la búsqueda es
//! exacta y declarada, sin similitud inventada.
//!
//! Persistencia: [`DistilledStore`] sigue el almacén local
//! de `proposal.rs` (BEG-025/BEG-079): un fichero
//! `distilled-*.json` por borrador, escritura por renombre,
//! `0600`, digest de la selección final contrastado al
//! cargar (un fichero manipulado se lee como corrupto).
//!
//! Límites declarados: la variante la propone quien destila
//! (el razonamiento externalizado de System 2 o del agente);
//! este módulo no infiere parámetros nuevos —los valida,
//! los contrasta en replay y los envuelve con procedencia—.
//! El aprobador es una etiqueta declarada, no autenticada:
//! la autorización real vive fuera (quien aprueba firma el
//! digest en su flujo). Los instantes son ms monotónicos
//! del continuo ya usado en el repo, no fechas civiles.
//! Sin red ni procesos externos.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::decision::DecisionCandidate;
use crate::evidence::json_string;
use crate::findings::Minimized;
use crate::jsonwire::{obj_get, obj_get_bool, obj_get_str, obj_get_str_array, parse_json, Json};
use crate::reflex::{
    replay, validate_rules, EvidenceRef, Filter, FilterOp, Pattern, ReflexEvent, ReplayStep, Rule,
    RuleBody, Value, MAX_ID_LEN,
};

/// Esquema del borrador destilado persistido/exportado.
pub const DISTILL_SCHEMA: &str = "begira-distilled-rule";
/// Versión del esquema del borrador.
pub const DISTILL_SCHEMA_VERSION: u32 = 1;
/// Tope de casos positivos/negativos por destilación.
pub const MAX_CASES_PER_DISTILL: usize = 32;
/// Tope de casos en el índice de búsqueda.
pub const MAX_INDEXED_CASES: usize = 4096;
/// Tope de borradores retenidos por el almacén al listar.
pub const MAX_LISTED_DRAFTS: usize = 4096;

fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_ID_LEN
        && value
            .chars()
            .all(|c| c >= ' ' && c != '\u{7f}' && c != '"' && c != '\\')
}

fn fnv1a_hex(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Error cerrado de la destilación y la activación. Cada
/// variante declara su código estable; ningún fallo de
/// activación deja el libro de reglas a medias.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DistillError {
    /// La variante no pasa [`validate_rules`] (se conserva
    /// el código de BEG-126: `sin_ventana`, `base_no_registrada`…).
    RuleInvalid(&'static str),
    /// Sin caducidad declarada (`expires_at_ms` cero o no
    /// posterior a la destilación): no hay borrador.
    SinCaducidad,
    /// Fechas desordenadas: revisar ha de ser posterior a
    /// destilar y no rebasar la caducidad.
    FechasDesordenadas,
    /// Procedencia incompleta o vacía (sin regresión, sin
    /// candidatos System 2, o candidato caducado/inválido).
    ProcedenciaIncompleta,
    /// Ningún caso positivo declarado.
    SinPositivos,
    /// Un caso positivo no emite con la variante en replay.
    PositivoNoEmite,
    /// Un contraejemplo emite con la variante en replay.
    ContraejemploEmite,
    /// Demasiados casos para una destilación.
    DemasiadosCasos,
    /// Identificador inválido (borrador, caso o aprobador).
    IdentificadorInvalido,
    /// Activación sin aprobación previa: inactiva por
    /// construcción, ni se toca el libro.
    NoAprobada,
    /// Aprobación sin permiso explícito (cauce BEG-079).
    SinPermiso,
    /// El digest aprobado no es el de este borrador.
    DigestNoCoincide,
    /// La caducidad ya pasó: borrador muerto, no activable.
    Caducada,
    /// La fecha de revisión ya pasó: toca re-revisar antes
    /// de activar, nunca se activa en silencio.
    RevisionVencida,
    /// La versión propuesta no es la siguiente de la familia.
    VersionNoSiguiente,
    /// No hay versión anterior que restaurar.
    SinRollback,
    /// Identidad de borrador insegura como nombre de fichero.
    InvalidId,
    /// Borrador no encontrado en el almacén.
    NotFound(String),
    /// Artefacto corrupto (digest o forma no reconocida).
    Corrupt,
    /// Fallo de lectura/escritura del almacén.
    Io(String),
}

impl DistillError {
    pub fn as_str(&self) -> &'static str {
        match self {
            DistillError::RuleInvalid(code) => code,
            DistillError::SinCaducidad => "sin_caducidad",
            DistillError::FechasDesordenadas => "fechas_desordenadas",
            DistillError::ProcedenciaIncompleta => "procedencia_incompleta",
            DistillError::SinPositivos => "sin_positivos",
            DistillError::PositivoNoEmite => "positivo_no_emite",
            DistillError::ContraejemploEmite => "contraejemplo_emite",
            DistillError::DemasiadosCasos => "demasiados_casos",
            DistillError::IdentificadorInvalido => "identificador_invalido",
            DistillError::NoAprobada => "no_aprobada",
            DistillError::SinPermiso => "permiso_explicito_requerido",
            DistillError::DigestNoCoincide => "digest_no_coincide",
            DistillError::Caducada => "caducada",
            DistillError::RevisionVencida => "revision_vencida",
            DistillError::VersionNoSiguiente => "version_no_siguiente",
            DistillError::SinRollback => "sin_rollback",
            DistillError::InvalidId => "identidad_invalida",
            DistillError::NotFound(_) => "no_encontrado",
            DistillError::Corrupt => "corrupto",
            DistillError::Io(_) => "error_lectura_escritura",
        }
    }
}

fn value_render(value: &Value) -> String {
    match value {
        Value::Str(s) => format!("s:{s}"),
        Value::Int(v) => format!("i:{v}"),
        Value::Bool(v) => format!("b:{v}"),
    }
}

fn event_render(event: &ReflexEvent) -> String {
    let mut fields: Vec<String> = Vec::with_capacity(event.fields.len());
    for (name, value) in &event.fields {
        fields.push(format!("{name}={}", value_render(value)));
    }
    format!(
        "ev|{}|{}|{}|{}|{}|{}",
        event.source.as_str(),
        event.seq,
        event.at_ms,
        event.kind,
        event.subject.to_json(),
        fields.join(",")
    )
}

/// Render canónico de un paso de replay para huellas: el
/// mismo guion produce la misma huella, sin depender de
/// haber pasado por un motor (la búsqueda de casos es
/// exacta sobre esta huella, no vectorial).
pub fn step_render(step: &ReplayStep) -> String {
    match step {
        ReplayStep::DeclareSource(source) => format!("declare|{}", source.as_str()),
        ReplayStep::SourcePresent(source) => format!("present|{}", source.as_str()),
        ReplayStep::SourceMissing(source) => format!("missing|{}", source.as_str()),
        ReplayStep::Event(event) => event_render(event),
        ReplayStep::AdvanceTo(now) => format!("advance|{now}"),
    }
}

/// Huella determinista de un guion de replay.
pub fn steps_fingerprint(steps: &[ReplayStep]) -> String {
    let parts: Vec<String> = steps.iter().map(step_render).collect();
    fnv1a_hex(&parts.join("\u{1f}"))
}

/// Un caso de replay nominado: positivos han de emitir con
/// la variante y contraejemplos no han de emitir nada de su
/// clase. El identificador es declarado por quien aporta el
/// caso; la huella se calcula aquí.
#[derive(Clone, Debug, PartialEq)]
pub struct CaseScript {
    pub id: String,
    pub steps: Vec<ReplayStep>,
    /// `true` positivo (debe emitir), `false` contraejemplo.
    pub expect_emit: bool,
}

impl CaseScript {
    pub fn new(id: &str, steps: Vec<ReplayStep>, expect_emit: bool) -> Self {
        Self {
            id: id.to_string(),
            steps,
            expect_emit,
        }
    }

    pub fn validate(&self) -> Result<(), DistillError> {
        if !valid_id(&self.id) || self.steps.is_empty() {
            return Err(DistillError::IdentificadorInvalido);
        }
        Ok(())
    }

    /// Huella exacta del guion (sin base vectorial).
    pub fn fingerprint(&self) -> String {
        steps_fingerprint(&self.steps)
    }

    /// Clases de evento presentes en el guion, en orden de
    /// aparición y sin duplicados: la clave de búsqueda por
    /// clase del índice.
    pub fn event_kinds(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for step in &self.steps {
            if let ReplayStep::Event(event) = step {
                if !out.contains(&event.kind) {
                    out.push(event.kind.clone());
                }
            }
        }
        out
    }
}

/// Resultado registrado de contrastar un caso contra la
/// variante en replay: recuento de candidatos de la clase
/// emitidos y si concuerda con lo esperado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplayCheck {
    pub case_id: String,
    pub fingerprint: String,
    pub emitted: usize,
    pub expect_emit: bool,
}

impl ReplayCheck {
    pub fn ok(&self) -> bool {
        if self.expect_emit {
            self.emitted >= 1
        } else {
            self.emitted == 0
        }
    }

    fn to_json(&self) -> String {
        format!(
            "{{\"caso\":{},\"huella\":{},\"emitidos\":{},\"esperaba_emitir\":{},\"ok\":{}}}",
            json_string(&self.case_id),
            json_string(&self.fingerprint),
            self.emitted,
            self.expect_emit,
            self.ok()
        )
    }
}

/// Procedencia desde una regresión mínima de BEG-136: la
/// secuencia ya reducida (conservada por su huella), su
/// contabilidad de coste y el veredicto conservado. La clase
/// emitida y la correlación son las del candidato que el
/// predicado de reducción exigía.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegressionProvenance {
    /// Identificador declarado de la regresión (p. ej. el
    /// objetivo de `reducir_sesion.py` o el guion de origen).
    pub source_id: String,
    /// Huella de los pasos conservados tras minimizar.
    pub fingerprint: String,
    /// Pasos conservados y originales antes de reducir.
    pub kept_steps: usize,
    pub original_steps: usize,
    /// Intentos del predicado (contabilidad de BEG-136).
    pub attempts: u64,
    pub accepted_removals: u64,
    pub rejected_removals: u64,
    pub discarded_unapproved: Vec<usize>,
    pub budget_exhausted: bool,
    pub one_minimal: bool,
    /// Clase emitida que la regresión conserva.
    pub emit_kind: String,
    /// Correlación del candidato conservado en el replay.
    pub correlation: String,
    /// Evidencia del candidato: los eventos que lo causan.
    pub evidence: Vec<EvidenceRef>,
}

impl RegressionProvenance {
    /// Construye la procedencia desde un [`Minimized`] de
    /// BEG-136 y el candidato conservado (los `evidence` de
    /// ese candidato en el replay de producción). Sin clase
    /// o correlación declaradas no hay procedencia: se
    /// declara incompleta en vez de inventarla aquí.
    pub fn from_minimized(
        minimized: &Minimized<ReplayStep>,
        original_steps: usize,
        source_id: &str,
        emit_kind: &str,
        correlation: &str,
        evidence: Vec<EvidenceRef>,
    ) -> Result<Self, DistillError> {
        if !valid_id(source_id) || !valid_id(emit_kind) || correlation.is_empty() {
            return Err(DistillError::ProcedenciaIncompleta);
        }
        Ok(Self {
            source_id: source_id.to_string(),
            fingerprint: steps_fingerprint(&minimized.kept),
            kept_steps: minimized.kept.len(),
            original_steps,
            attempts: minimized.attempts,
            accepted_removals: minimized.accepted_removals,
            rejected_removals: minimized.rejected_removals,
            discarded_unapproved: minimized.discarded_unapproved.clone(),
            budget_exhausted: minimized.budget_exhausted,
            one_minimal: minimized.one_minimal,
            emit_kind: emit_kind.to_string(),
            correlation: correlation.to_string(),
            evidence,
        })
    }

    fn to_json(&self) -> String {
        let evidence: Vec<String> = self.evidence.iter().map(EvidenceRef::to_json).collect();
        let discarded: Vec<String> = self
            .discarded_unapproved
            .iter()
            .map(|i| i.to_string())
            .collect();
        format!(
            "{{\"tipo\":\"regresion_minima\",\"fuente\":{},\"huella\":{},\"pasos_conservados\":{},\"pasos_originales\":{},\"intentos\":{},\"eliminaciones_aceptadas\":{},\"eliminaciones_descartadas\":{},\"descartados_no_aprobados\":[{}],\"presupuesto_agotado\":{},\"minimo_1\":{},\"emit_kind\":{},\"correlacion\":{},\"evidencia\":[{}]}}",
            json_string(&self.source_id),
            json_string(&self.fingerprint),
            self.kept_steps,
            self.original_steps,
            self.attempts,
            self.accepted_removals,
            self.rejected_removals,
            discarded.join(","),
            self.budget_exhausted,
            self.one_minimal,
            json_string(&self.emit_kind),
            json_string(&self.correlation),
            evidence.join(",")
        )
    }
}

/// Procedencia desde una respuesta escalada de System 2
/// (BEG-129): los candidatos aplicados (`answered`) que
/// motivan la variante propuesta, con su pregunta, regla
/// preguntada, clase, base, revisión y caducidad. Una
/// abstención o un caso preservado no destila: no hay
/// candidatos y la procedencia queda incompleta.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct System2Provenance {
    /// Huella de los candidatos (orden de llegada).
    pub fingerprint: String,
    pub question_ids: Vec<String>,
    pub rule_ids: Vec<String>,
    pub kinds: Vec<String>,
    /// Bases renderizadas (`rule:<id>`), una por candidato.
    pub bases: Vec<String>,
    pub provider_id: String,
    pub provider_version: u32,
    pub revisions: Vec<u64>,
    /// Caducidad más temprana declarada por los candidatos.
    pub earliest_expires_at_ms: u64,
    pub candidate_count: usize,
}

impl System2Provenance {
    /// Construye la procedencia desde los candidatos
    /// aplicados de un desenlace System 2. Cada candidato
    /// ha de validar en la frontera de BEG-127 y estar
    /// vigente a `distilled_at_ms`; si no, incompleta.
    pub fn from_candidates(
        candidates: &[DecisionCandidate],
        distilled_at_ms: u64,
    ) -> Result<Self, DistillError> {
        if candidates.is_empty() {
            return Err(DistillError::ProcedenciaIncompleta);
        }
        let provider_id = candidates[0].provider_id.clone();
        let provider_version = candidates[0].provider_version;
        let mut fingerprint_parts: Vec<String> = Vec::with_capacity(candidates.len());
        let mut question_ids = Vec::with_capacity(candidates.len());
        let mut rule_ids = Vec::with_capacity(candidates.len());
        let mut kinds = Vec::with_capacity(candidates.len());
        let mut bases = Vec::with_capacity(candidates.len());
        let mut revisions = Vec::with_capacity(candidates.len());
        let mut earliest_expires_at_ms = u64::MAX;
        for candidate in candidates {
            if candidate.validate().is_err()
                || candidate.provider_id != provider_id
                || candidate.provider_version != provider_version
                || candidate.expires_at_ms <= distilled_at_ms
            {
                return Err(DistillError::ProcedenciaIncompleta);
            }
            earliest_expires_at_ms = earliest_expires_at_ms.min(candidate.expires_at_ms);
            let basis_label = format!(
                "{}:{}",
                candidate.basis.kind().as_str(),
                candidate.basis.id()
            );
            fingerprint_parts.push(format!(
                "{}|{}|{}|{}|{}|{}",
                candidate.question_id,
                candidate.rule_id,
                candidate.kind,
                basis_label,
                candidate.revision,
                candidate.expires_at_ms
            ));
            question_ids.push(candidate.question_id.clone());
            rule_ids.push(candidate.rule_id.clone());
            kinds.push(candidate.kind.clone());
            bases.push(basis_label);
            revisions.push(candidate.revision);
        }
        Ok(Self {
            fingerprint: fnv1a_hex(&fingerprint_parts.join("\u{1f}")),
            question_ids,
            rule_ids,
            kinds,
            bases,
            provider_id,
            provider_version,
            revisions,
            earliest_expires_at_ms,
            candidate_count: candidates.len(),
        })
    }

    fn to_json(&self) -> String {
        let strings = |values: &[String]| -> String {
            let parts: Vec<String> = values.iter().map(|v| json_string(v)).collect();
            format!("[{}]", parts.join(","))
        };
        let revisions: Vec<String> = self.revisions.iter().map(|r| r.to_string()).collect();
        format!(
            "{{\"tipo\":\"system2\",\"huella\":{},\"preguntas\":{},\"reglas_preguntadas\":{},\"clases\":{},\"bases\":{},\"proveedor\":{},\"proveedor_version\":{},\"revisiones\":[{}],\"caducidad_candidatos_ms\":{},\"candidatos\":{}}}",
            json_string(&self.fingerprint),
            strings(&self.question_ids),
            strings(&self.rule_ids),
            strings(&self.kinds),
            strings(&self.bases),
            json_string(&self.provider_id),
            self.provider_version,
            revisions.join(","),
            self.earliest_expires_at_ms,
            self.candidate_count
        )
    }
}

/// Origen declarado de una destilación: exactamente uno.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DistillSource {
    Regression(RegressionProvenance),
    System2(System2Provenance),
}

impl DistillSource {
    pub fn kind(&self) -> &'static str {
        match self {
            DistillSource::Regression(_) => "regresion_minima",
            DistillSource::System2(_) => "system2",
        }
    }

    pub fn fingerprint(&self) -> &str {
        match self {
            DistillSource::Regression(p) => &p.fingerprint,
            DistillSource::System2(p) => &p.fingerprint,
        }
    }

    fn to_json(&self) -> String {
        match self {
            DistillSource::Regression(p) => p.to_json(),
            DistillSource::System2(p) => p.to_json(),
        }
    }
}

fn filter_op_label(op: FilterOp) -> &'static str {
    match op {
        FilterOp::Eq => "eq",
        FilterOp::Ne => "ne",
        FilterOp::Gt => "gt",
        FilterOp::Lt => "lt",
        FilterOp::Ge => "ge",
        FilterOp::Le => "le",
        FilterOp::Contains => "contains",
    }
}

fn filter_op_parse(label: &str) -> Option<FilterOp> {
    match label {
        "eq" => Some(FilterOp::Eq),
        "ne" => Some(FilterOp::Ne),
        "gt" => Some(FilterOp::Gt),
        "lt" => Some(FilterOp::Lt),
        "ge" => Some(FilterOp::Ge),
        "le" => Some(FilterOp::Le),
        "contains" => Some(FilterOp::Contains),
        _ => None,
    }
}

fn value_to_json(value: &Value) -> String {
    match value {
        Value::Str(s) => {
            format!("{{\"tipo\":\"str\",\"valor\":{}}}", json_string(s))
        }
        Value::Int(v) => format!("{{\"tipo\":\"int\",\"valor\":{v}}}"),
        Value::Bool(v) => format!("{{\"tipo\":\"bool\",\"valor\":{v}}}"),
    }
}

fn pattern_to_json(pattern: &Pattern) -> String {
    let filters: Vec<String> = pattern
        .filters
        .iter()
        .map(|f| {
            format!(
                "{{\"campo\":{},\"op\":{},\"valor\":{}}}",
                json_string(&f.field),
                json_string(filter_op_label(f.op)),
                value_to_json(&f.value)
            )
        })
        .collect();
    format!(
        "{{\"kind\":{},\"filtros\":[{}]}}",
        json_string(&pattern.kind),
        filters.join(",")
    )
}

/// Render JSON de la regla variante (persistencia y digest).
pub fn rule_to_json(rule: &Rule) -> String {
    let body = match &rule.body {
        RuleBody::ExpectAbsent { trigger, absent } => format!(
            "{{\"cuerpo\":\"esperar_ausente\",\"disparador\":{},\"ausente\":{}}}",
            pattern_to_json(trigger),
            pattern_to_json(absent)
        ),
        RuleBody::AfterWithin { first, then } => format!(
            "{{\"cuerpo\":\"despues_dentro\",\"primero\":{},\"despues\":{}}}",
            pattern_to_json(first),
            pattern_to_json(then)
        ),
        RuleBody::CountWithin { pattern, threshold } => format!(
            "{{\"cuerpo\":\"contar_dentro\",\"patron\":{},\"umbral\":{}}}",
            pattern_to_json(pattern),
            threshold
        ),
    };
    let window = rule
        .window_ms
        .map(|v| v.to_string())
        .unwrap_or_else(|| "null".to_string());
    let cooldown = rule
        .cooldown_ms
        .map(|v| v.to_string())
        .unwrap_or_else(|| "null".to_string());
    let max_pending = rule
        .max_pending
        .map(|v| v.to_string())
        .unwrap_or_else(|| "null".to_string());
    let correlate: Vec<String> = rule.correlate_by.iter().map(|v| json_string(v)).collect();
    format!(
        "{{\"id\":{},\"emit_kind\":{},\"ventana_ms\":{},\"cooldown_ms\":{},\"cota_pendientes\":{},\"correlacion\":[{}],{}}}",
        json_string(&rule.id),
        json_string(&rule.emit_kind),
        window,
        cooldown,
        max_pending,
        correlate.join(","),
        &body[1..body.len() - 1]
    )
}

fn json_to_u64(value: &Json) -> Option<u64> {
    match value {
        Json::Num(n) if n.fract() == 0.0 && *n >= 0.0 && *n <= u64::MAX as f64 => Some(*n as u64),
        _ => None,
    }
}

fn json_to_usize(value: &Json) -> Option<usize> {
    json_to_u64(value).map(|v| v as usize)
}

fn parse_pattern(value: &Json) -> Option<Pattern> {
    let obj = value.as_object()?;
    let kind = obj_get_str(obj, "kind")?.to_string();
    let filters_json = obj_get(obj, "filtros")?;
    let Json::Arr(rows) = filters_json else {
        return None;
    };
    let mut filters = Vec::with_capacity(rows.len());
    for row in rows {
        let fobj = row.as_object()?;
        let field = obj_get_str(fobj, "campo")?.to_string();
        let op = filter_op_parse(obj_get_str(fobj, "op")?)?;
        let vobj = obj_get(fobj, "valor")?.as_object()?;
        let tipo = obj_get_str(vobj, "tipo")?;
        let raw = obj_get(vobj, "valor")?;
        let value = match tipo {
            "str" => match raw {
                Json::Str(s) => Value::Str(s.clone()),
                _ => return None,
            },
            "int" => match raw {
                Json::Num(n) if n.fract() == 0.0 => Value::Int(*n as i64),
                _ => return None,
            },
            "bool" => match raw {
                Json::Bool(b) => Value::Bool(*b),
                _ => return None,
            },
            _ => return None,
        };
        filters.push(Filter { field, op, value });
    }
    Some(Pattern { kind, filters })
}

/// Parsea una regla variante desde su JSON ([`rule_to_json`]).
/// `null` en ventana/cooldown/cota se conserva como `None`
/// para que [`validate_rules`] lo rechace con su código.
pub fn rule_from_json(value: &Json) -> Option<Rule> {
    let obj = value.as_object()?;
    let id = obj_get_str(obj, "id")?.to_string();
    let emit_kind = obj_get_str(obj, "emit_kind")?.to_string();
    let opt_u64 = |key: &str| -> Option<Option<u64>> {
        match obj_get(obj, key)? {
            Json::Null => Some(None),
            other => json_to_u64(other).map(Some),
        }
    };
    let opt_usize = |key: &str| -> Option<Option<usize>> {
        match obj_get(obj, key)? {
            Json::Null => Some(None),
            other => json_to_usize(other).map(Some),
        }
    };
    let window_ms = opt_u64("ventana_ms")?;
    let cooldown_ms = opt_u64("cooldown_ms")?;
    let max_pending = opt_usize("cota_pendientes")?;
    let correlate_by = obj_get_str_array(obj, "correlacion")?;
    let body = match obj_get_str(obj, "cuerpo")? {
        "esperar_ausente" => RuleBody::ExpectAbsent {
            trigger: parse_pattern(obj_get(obj, "disparador")?)?,
            absent: parse_pattern(obj_get(obj, "ausente")?)?,
        },
        "despues_dentro" => RuleBody::AfterWithin {
            first: parse_pattern(obj_get(obj, "primero")?)?,
            then: parse_pattern(obj_get(obj, "despues")?)?,
        },
        "contar_dentro" => RuleBody::CountWithin {
            pattern: parse_pattern(obj_get(obj, "patron")?)?,
            threshold: json_to_usize(obj_get(obj, "umbral")?)?,
        },
        _ => return None,
    };
    Some(Rule {
        id,
        body,
        emit_kind,
        window_ms,
        cooldown_ms,
        max_pending,
        correlate_by,
    })
}

/// Estado explícito del borrador destilado. Solo `activa`
/// está en el libro de reglas; todo lo demás es inactivo
/// por construcción y su JSON lo declara.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftState {
    Draft,
    Approved,
    Active,
    Superseded,
    RolledBack,
}

impl DraftState {
    pub fn as_str(self) -> &'static str {
        match self {
            DraftState::Draft => "borrador",
            DraftState::Approved => "aprobada",
            DraftState::Active => "activa",
            DraftState::Superseded => "sustituida",
            DraftState::RolledBack => "revertida",
        }
    }

    fn parse(label: &str) -> Option<Self> {
        match label {
            "borrador" => Some(DraftState::Draft),
            "aprobada" => Some(DraftState::Approved),
            "activa" => Some(DraftState::Active),
            "sustituida" => Some(DraftState::Superseded),
            "revertida" => Some(DraftState::RolledBack),
            _ => None,
        }
    }

    pub fn is_active(self) -> bool {
        self == DraftState::Active
    }
}

/// Un borrador de regla destilada: la variante propuesta,
/// su versión propuesta en la familia, la procedencia
/// completa, los contrastes de replay registrados y las
/// fechas obligatorias de revisión y caducidad. Nace en
/// [`DraftState::Draft`] siempre; ningún constructor lo
/// crea activo.
#[derive(Clone, Debug, PartialEq)]
pub struct DistilledDraft {
    pub id: String,
    pub rule: Rule,
    /// Versión propuesta dentro de la familia (la plantilla
    /// vigente en el libro es la anterior).
    pub version: u32,
    pub state: DraftState,
    pub source: DistillSource,
    pub positives: Vec<ReplayCheck>,
    pub counterexamples: Vec<ReplayCheck>,
    pub distilled_at_ms: u64,
    pub review_at_ms: u64,
    pub expires_at_ms: u64,
    /// Etiqueta de quien aprobó (humano o agente autorizado);
    /// `None` mientras siga sin aprobar.
    pub approved_by: Option<String>,
    /// Digest aprobado en el momento de la aprobación.
    pub approved_digest: Option<String>,
}

fn checks_to_json(checks: &[ReplayCheck]) -> String {
    let rows: Vec<String> = checks.iter().map(ReplayCheck::to_json).collect();
    format!("[{}]", rows.join(","))
}

fn parse_checks(value: &Json) -> Option<Vec<ReplayCheck>> {
    let Json::Arr(rows) = value else {
        return None;
    };
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let obj = row.as_object()?;
        out.push(ReplayCheck {
            case_id: obj_get_str(obj, "caso")?.to_string(),
            fingerprint: obj_get_str(obj, "huella")?.to_string(),
            emitted: json_to_usize(obj_get(obj, "emitidos")?)?,
            expect_emit: obj_get_bool(obj, "esperaba_emitir")?,
        });
    }
    Some(out)
}

fn parse_regression(value: &Json) -> Option<RegressionProvenance> {
    let obj = value.as_object()?;
    let Json::Arr(evidence_rows) = obj_get(obj, "evidencia")? else {
        return None;
    };
    let mut evidence = Vec::with_capacity(evidence_rows.len());
    for row in evidence_rows {
        let eobj = row.as_object()?;
        evidence.push(EvidenceRef {
            seq: json_to_u64(obj_get(eobj, "seq")?)?,
            kind: obj_get_str(eobj, "kind")?.to_string(),
            at_ms: json_to_u64(obj_get(eobj, "at_ms")?)?,
        });
    }
    let Json::Arr(discarded_rows) = obj_get(obj, "descartados_no_aprobados")? else {
        return None;
    };
    let mut discarded_unapproved = Vec::with_capacity(discarded_rows.len());
    for row in discarded_rows {
        discarded_unapproved.push(json_to_usize(row)?);
    }
    Some(RegressionProvenance {
        source_id: obj_get_str(obj, "fuente")?.to_string(),
        fingerprint: obj_get_str(obj, "huella")?.to_string(),
        kept_steps: json_to_usize(obj_get(obj, "pasos_conservados")?)?,
        original_steps: json_to_usize(obj_get(obj, "pasos_originales")?)?,
        attempts: json_to_u64(obj_get(obj, "intentos")?)?,
        accepted_removals: json_to_u64(obj_get(obj, "eliminaciones_aceptadas")?)?,
        rejected_removals: json_to_u64(obj_get(obj, "eliminaciones_descartadas")?)?,
        discarded_unapproved,
        budget_exhausted: obj_get_bool(obj, "presupuesto_agotado")?,
        one_minimal: obj_get_bool(obj, "minimo_1")?,
        emit_kind: obj_get_str(obj, "emit_kind")?.to_string(),
        correlation: obj_get_str(obj, "correlacion")?.to_string(),
        evidence,
    })
}

fn parse_system2(value: &Json) -> Option<System2Provenance> {
    let obj = value.as_object()?;
    Some(System2Provenance {
        fingerprint: obj_get_str(obj, "huella")?.to_string(),
        question_ids: obj_get_str_array(obj, "preguntas")?,
        rule_ids: obj_get_str_array(obj, "reglas_preguntadas")?,
        kinds: obj_get_str_array(obj, "clases")?,
        bases: obj_get_str_array(obj, "bases")?,
        provider_id: obj_get_str(obj, "proveedor")?.to_string(),
        provider_version: json_to_u64(obj_get(obj, "proveedor_version")?).map(|v| v as u32)?,
        revisions: {
            let Json::Arr(rows) = obj_get(obj, "revisiones")? else {
                return None;
            };
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                out.push(json_to_u64(row)?);
            }
            out
        },
        earliest_expires_at_ms: json_to_u64(obj_get(obj, "caducidad_candidatos_ms")?)?,
        candidate_count: json_to_usize(obj_get(obj, "candidatos")?)?,
    })
}

impl DistilledDraft {
    /// Digest de la selección del borrador (mismo criterio
    /// que BEG-079): huella del contenido aprobable —regla,
    /// versión, procedencia, contrastes y fechas—, sin el
    /// estado ni la aprobación misma, para que aprobar no
    /// cambie lo aprobado. Recargar y recalcular da lo
    /// mismo; cualquier cambio de la selección exige
    /// aprobación nueva.
    pub fn digest(&self) -> String {
        fnv1a_hex(&self.render_selection())
    }

    fn render_selection(&self) -> String {
        format!(
            "{{\"schema\":{},\"schema_version\":{},\"id\":{},\"regla\":{},\"version_propuesta\":{},\"procedencia\":{},\"positivos\":{},\"contraejemplos\":{},\"destilada_en_ms\":{},\"revisar_en_ms\":{},\"caduca_en_ms\":{}}}",
            json_string(DISTILL_SCHEMA),
            DISTILL_SCHEMA_VERSION,
            json_string(&self.id),
            rule_to_json(&self.rule),
            self.version,
            self.source.to_json(),
            checks_to_json(&self.positives),
            checks_to_json(&self.counterexamples),
            self.distilled_at_ms,
            self.review_at_ms,
            self.expires_at_ms
        )
    }

    pub fn is_active(&self) -> bool {
        self.state.is_active()
    }

    fn render_json(&self, digest_field: &str) -> String {
        let approved_by = match &self.approved_by {
            Some(who) => json_string(who),
            None => "null".to_string(),
        };
        let approved_digest = match &self.approved_digest {
            Some(d) => json_string(d),
            None => "null".to_string(),
        };
        format!(
            "{{\"schema\":{},\"schema_version\":{},\"id\":{},\"estado\":{},\"activa\":{},\"nivel\":\"deduced\",\"verificado\":false,\"permiso\":false,\"regla\":{},\"version_propuesta\":{},\"procedencia\":{},\"positivos\":{},\"contraejemplos\":{},\"destilada_en_ms\":{},\"revisar_en_ms\":{},\"caduca_en_ms\":{},\"aprobado_por\":{},\"digest_aprobado\":{}{}}}",
            json_string(DISTILL_SCHEMA),
            DISTILL_SCHEMA_VERSION,
            json_string(&self.id),
            json_string(self.state.as_str()),
            self.state.is_active(),
            rule_to_json(&self.rule),
            self.version,
            self.source.to_json(),
            checks_to_json(&self.positives),
            checks_to_json(&self.counterexamples),
            self.distilled_at_ms,
            self.review_at_ms,
            self.expires_at_ms,
            approved_by,
            approved_digest,
            digest_field
        )
    }

    /// JSON único del borrador: es el formato persistido y
    /// la exportación de revisión. Declara el estado, niega
    /// verificación y permiso siempre, y lleva el digest.
    pub fn to_json(&self) -> String {
        let digest = self.digest();
        self.render_json(&format!(",\"digest\":{}", json_string(&digest)))
    }

    /// Markdown de revisión: procedencia, contrastes y
    /// fechas en texto legible; nunca presenta la variante
    /// como hecho ni como activa sin estarlo.
    pub fn to_markdown(&self) -> String {
        let approved_by = self.approved_by.as_deref().unwrap_or("sin aprobar");
        format!(
            "# Regla candidata destilada — {}\n\n- Estado: {} (activa: {})\n- Familia: {} · clase emitida: {}\n- Versión propuesta: {}\n- Procedencia: {} ({})\n- Destilada en (ms): {}\n- Revisar antes de (ms): {}\n- Caduca en (ms): {}\n- Aprobado por: {}\n- Nivel: deducido (verificado: false, permiso: false)\n\n## Positivos en replay\n{}\n\n## Contraejemplos en replay\n{}\n\nLa candidata es deducida: no es un hecho verificado y no se activa sin aprobación coincidente en digest.\n",
            self.id,
            self.state.as_str(),
            self.state.is_active(),
            self.rule.id,
            self.rule.emit_kind,
            self.version,
            self.source.kind(),
            self.source.fingerprint(),
            self.distilled_at_ms,
            self.review_at_ms,
            self.expires_at_ms,
            approved_by,
            checks_to_json(&self.positives),
            checks_to_json(&self.counterexamples)
        )
    }

    /// Carga un borrador persistido contrastando su digest
    /// (un fichero cuyo contenido no coincide con el digest
    /// grabado es corrupto, como en BEG-079).
    pub fn from_json(text: &str) -> Result<Self, DistillError> {
        let parsed = parse_json(text).map_err(|_| DistillError::Corrupt)?;
        let obj = parsed.as_object().ok_or(DistillError::Corrupt)?;
        if obj_get_str(obj, "schema") != Some(DISTILL_SCHEMA) {
            return Err(DistillError::Corrupt);
        }
        let stored_digest = obj_get_str(obj, "digest")
            .ok_or(DistillError::Corrupt)?
            .to_string();
        let source_obj = obj_get(obj, "procedencia").ok_or(DistillError::Corrupt)?;
        let source = match obj_get_str(source_obj.as_object().ok_or(DistillError::Corrupt)?, "tipo")
        {
            Some("regresion_minima") => DistillSource::Regression(
                parse_regression(source_obj).ok_or(DistillError::Corrupt)?,
            ),
            Some("system2") => {
                DistillSource::System2(parse_system2(source_obj).ok_or(DistillError::Corrupt)?)
            }
            _ => return Err(DistillError::Corrupt),
        };
        let draft = Self {
            id: obj_get_str(obj, "id")
                .ok_or(DistillError::Corrupt)?
                .to_string(),
            rule: rule_from_json(obj_get(obj, "regla").ok_or(DistillError::Corrupt)?)
                .ok_or(DistillError::Corrupt)?,
            version: json_to_u64(obj_get(obj, "version_propuesta").ok_or(DistillError::Corrupt)?)
                .ok_or(DistillError::Corrupt)? as u32,
            state: DraftState::parse(obj_get_str(obj, "estado").ok_or(DistillError::Corrupt)?)
                .ok_or(DistillError::Corrupt)?,
            source,
            positives: parse_checks(obj_get(obj, "positivos").ok_or(DistillError::Corrupt)?)
                .ok_or(DistillError::Corrupt)?,
            counterexamples: parse_checks(
                obj_get(obj, "contraejemplos").ok_or(DistillError::Corrupt)?,
            )
            .ok_or(DistillError::Corrupt)?,
            distilled_at_ms: json_to_u64(
                obj_get(obj, "destilada_en_ms").ok_or(DistillError::Corrupt)?,
            )
            .ok_or(DistillError::Corrupt)?,
            review_at_ms: json_to_u64(obj_get(obj, "revisar_en_ms").ok_or(DistillError::Corrupt)?)
                .ok_or(DistillError::Corrupt)?,
            expires_at_ms: json_to_u64(obj_get(obj, "caduca_en_ms").ok_or(DistillError::Corrupt)?)
                .ok_or(DistillError::Corrupt)?,
            approved_by: match obj_get(obj, "aprobado_por") {
                Some(Json::Str(s)) => Some(s.clone()),
                Some(Json::Null) => None,
                _ => return Err(DistillError::Corrupt),
            },
            approved_digest: match obj_get(obj, "digest_aprobado") {
                Some(Json::Str(s)) => Some(s.clone()),
                Some(Json::Null) => None,
                _ => return Err(DistillError::Corrupt),
            },
        };
        if draft.digest() != stored_digest {
            return Err(DistillError::Corrupt);
        }
        validate_rules(&[draft.rule.clone()]).map_err(DistillError::RuleInvalid)?;
        Ok(draft)
    }
}

fn check_cases(
    rule: &Rule,
    cases: &[CaseScript],
    want_emit: bool,
) -> Result<Vec<ReplayCheck>, DistillError> {
    let mut checks = Vec::with_capacity(cases.len());
    for case in cases {
        case.validate()?;
        if case.expect_emit != want_emit {
            return Err(DistillError::IdentificadorInvalido);
        }
        let outcome = replay(vec![rule.clone()], &case.steps).map_err(DistillError::RuleInvalid)?;
        let emitted = outcome
            .candidates
            .iter()
            .filter(|c| c.emit_kind == rule.emit_kind && c.rule_id == rule.id)
            .count();
        let check = ReplayCheck {
            case_id: case.id.clone(),
            fingerprint: case.fingerprint(),
            emitted,
            expect_emit: case.expect_emit,
        };
        if !check.ok() {
            return Err(if want_emit {
                DistillError::PositivoNoEmite
            } else {
                DistillError::ContraejemploEmite
            });
        }
        checks.push(check);
    }
    Ok(checks)
}

fn build_draft(
    rule: Rule,
    version: u32,
    source: DistillSource,
    positives: &[CaseScript],
    counterexamples: &[CaseScript],
    distilled_at_ms: u64,
    review_at_ms: u64,
    expires_at_ms: u64,
) -> Result<DistilledDraft, DistillError> {
    validate_rules(&[rule.clone()]).map_err(DistillError::RuleInvalid)?;
    if version == 0 {
        return Err(DistillError::VersionNoSiguiente);
    }
    if expires_at_ms <= distilled_at_ms {
        return Err(DistillError::SinCaducidad);
    }
    if review_at_ms <= distilled_at_ms || review_at_ms > expires_at_ms {
        return Err(DistillError::FechasDesordenadas);
    }
    if positives.is_empty() {
        return Err(DistillError::SinPositivos);
    }
    if positives.len() > MAX_CASES_PER_DISTILL || counterexamples.len() > MAX_CASES_PER_DISTILL {
        return Err(DistillError::DemasiadosCasos);
    }
    if let DistillSource::Regression(p) = &source {
        if p.emit_kind != rule.emit_kind || p.fingerprint.is_empty() || p.kept_steps == 0 {
            return Err(DistillError::ProcedenciaIncompleta);
        }
    }
    let positive_checks = check_cases(&rule, positives, true)?;
    let counter_checks = check_cases(&rule, counterexamples, false)?;
    let canonical = format!(
        "{}|{}|{}|{}|{}|{}|{}",
        rule.id,
        version,
        rule_to_json(&rule),
        source.fingerprint(),
        distilled_at_ms,
        review_at_ms,
        expires_at_ms
    );
    Ok(DistilledDraft {
        id: format!("distilled-{}", fnv1a_hex(&canonical)),
        rule,
        version,
        state: DraftState::Draft,
        source,
        positives: positive_checks,
        counterexamples: counter_checks,
        distilled_at_ms,
        review_at_ms,
        expires_at_ms,
        approved_by: None,
        approved_digest: None,
    })
}

/// Destila una variante desde una regresión mínima de
/// BEG-136 ya reducida. La regresión es la evidencia de
/// procedencia; los positivos y contraejemplos se acercan
/// a la variante en el `replay` de producción antes de
/// acuñar el borrador (que nace inactivo, siempre).
pub fn distill_from_regression(
    rule: Rule,
    version: u32,
    provenance: RegressionProvenance,
    positives: &[CaseScript],
    counterexamples: &[CaseScript],
    distilled_at_ms: u64,
    review_at_ms: u64,
    expires_at_ms: u64,
) -> Result<DistilledDraft, DistillError> {
    build_draft(
        rule,
        version,
        DistillSource::Regression(provenance),
        positives,
        counterexamples,
        distilled_at_ms,
        review_at_ms,
        expires_at_ms,
    )
}

/// Destila una variante motivada por candidatos aplicados
/// de System 2 (BEG-129). Los candidatos son evidencia con
/// su caducidad declarada; sin positivos y contraejemplos
/// en replay que la confirmen, no hay borrador.
pub fn distill_from_system2(
    rule: Rule,
    version: u32,
    candidates: &[DecisionCandidate],
    positives: &[CaseScript],
    counterexamples: &[CaseScript],
    distilled_at_ms: u64,
    review_at_ms: u64,
    expires_at_ms: u64,
) -> Result<DistilledDraft, DistillError> {
    let provenance = System2Provenance::from_candidates(candidates, distilled_at_ms)?;
    build_draft(
        rule,
        version,
        DistillSource::System2(provenance),
        positives,
        counterexamples,
        distilled_at_ms,
        review_at_ms,
        expires_at_ms,
    )
}

/// Aprueba un borrador con el cauce de `proposal.rs`
/// (BEG-079): permiso explícito y digest coincidente con
/// la selección de este borrador. Sin permiso o con otro
/// digest, error y el borrador sigue inactivo. `approver`
/// es la etiqueta declarada de quien aprueba (humano o
/// agente autorizado), validada como identificador.
pub fn approve(
    draft: &mut DistilledDraft,
    permiso_explicito: bool,
    digest_aprobado: &str,
    approver: &str,
) -> Result<(), DistillError> {
    if draft.state != DraftState::Draft {
        return Err(DistillError::NoAprobada);
    }
    if !valid_id(approver) {
        return Err(DistillError::IdentificadorInvalido);
    }
    if !permiso_explicito {
        return Err(DistillError::SinPermiso);
    }
    let digest = draft.digest();
    if digest_aprobado != digest {
        return Err(DistillError::DigestNoCoincide);
    }
    draft.state = DraftState::Approved;
    draft.approved_by = Some(approver.to_string());
    draft.approved_digest = Some(digest);
    Ok(())
}

/// Registro de una activación o de un rollback en el libro:
/// qué familia cambió, de qué versión a cuál, con qué
/// borrador y aprobación, en qué instante, y los parámetros
/// sustituidos (la versión anterior restaurable).
#[derive(Clone, Debug, PartialEq)]
pub struct ActivationRecord {
    pub family_id: String,
    pub from_version: u32,
    pub to_version: u32,
    pub draft_id: String,
    pub approved_by: String,
    pub digest: String,
    pub at_ms: u64,
    pub previous_rule: Rule,
    /// `false` en una activación, `true` en la entrada que
    /// deja un rollback: una entrada de rollback no se
    /// revierte a sí misma.
    pub is_rollback: bool,
}

/// Libro de reglas vigentes: el conjunto activo inicial son
/// las reglas incorporadas (versión 1 por familia). Solo
/// [`Rulebook::activate`] sobre un borrador aprobado cambia
/// una familia, archivando los parámetros sustituidos para
/// el rollback. Ningún borrador entra aquí por destilarse.
#[derive(Clone, Debug)]
pub struct Rulebook {
    rules: Vec<Rule>,
    versions: BTreeMap<String, u32>,
    history: Vec<ActivationRecord>,
    active_drafts: BTreeMap<String, String>,
}

impl Rulebook {
    pub fn new(rules: Vec<Rule>) -> Result<Self, DistillError> {
        validate_rules(&rules).map_err(DistillError::RuleInvalid)?;
        let mut versions = BTreeMap::new();
        for rule in &rules {
            versions.insert(rule.id.clone(), 1);
        }
        Ok(Self {
            rules,
            versions,
            history: Vec::new(),
            active_drafts: BTreeMap::new(),
        })
    }

    /// Libro con las reglas incorporadas de BEG-126.
    pub fn with_builtins() -> Result<Self, DistillError> {
        Self::new(crate::reflex::builtin_rules())
    }

    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    pub fn version_of(&self, family_id: &str) -> Option<u32> {
        self.versions.get(family_id).copied()
    }

    pub fn rule_of(&self, family_id: &str) -> Option<&Rule> {
        self.rules.iter().find(|r| r.id == family_id)
    }

    pub fn history(&self) -> &[ActivationRecord] {
        &self.history
    }

    /// Borrador activo de una familia, si lo hay.
    pub fn active_draft_of(&self, family_id: &str) -> Option<&str> {
        self.active_drafts.get(family_id).map(|s| s.as_str())
    }

    /// Activa un borrador aprobado sustituyendo su familia.
    /// Exige estado aprobada, digest aprobado coincidente
    /// con el contenido actual (un cambio posterior a la
    /// aprobación invalida la activación), vigencia a
    /// `now_ms` (ni caducada ni con la revisión vencida) y
    /// versión siguiente exacta. Cualquier fallo deja el
    /// libro intacto: sin aprobación no hay activación.
    pub fn activate(
        &mut self,
        draft: &mut DistilledDraft,
        now_ms: u64,
    ) -> Result<ActivationRecord, DistillError> {
        if draft.state != DraftState::Approved {
            return Err(DistillError::NoAprobada);
        }
        let approved_digest = draft
            .approved_digest
            .clone()
            .ok_or(DistillError::NoAprobada)?;
        if approved_digest != draft.digest() {
            return Err(DistillError::DigestNoCoincide);
        }
        if now_ms > draft.expires_at_ms {
            return Err(DistillError::Caducada);
        }
        if now_ms > draft.review_at_ms {
            return Err(DistillError::RevisionVencida);
        }
        validate_rules(&[draft.rule.clone()]).map_err(DistillError::RuleInvalid)?;
        let family = draft.rule.id.clone();
        let current = self
            .versions
            .get(&family)
            .copied()
            .ok_or(DistillError::RuleInvalid("base_no_registrada"))?;
        if draft.version != current + 1 {
            return Err(DistillError::VersionNoSiguiente);
        }
        let index = self
            .rules
            .iter()
            .position(|r| r.id == family)
            .ok_or(DistillError::RuleInvalid("base_no_registrada"))?;
        let previous_rule = self.rules[index].clone();
        let record = ActivationRecord {
            family_id: family.clone(),
            from_version: current,
            to_version: draft.version,
            draft_id: draft.id.clone(),
            approved_by: draft.approved_by.clone().unwrap_or_default(),
            digest: approved_digest,
            at_ms: now_ms,
            previous_rule,
            is_rollback: false,
        };
        self.rules[index] = draft.rule.clone();
        self.versions.insert(family.clone(), draft.version);
        self.active_drafts.insert(family, draft.id.clone());
        self.history.push(record.clone());
        draft.state = DraftState::Active;
        Ok(record)
    }

    /// Revierte la última activación de una familia:
    /// restaura los parámetros archivados y baja la versión.
    /// El borrador revertido no se muta aquí (su objeto vive
    /// fuera del libro); el libro conserva la traza.
    pub fn rollback(&mut self, family_id: &str) -> Result<ActivationRecord, DistillError> {
        let position = self
            .history
            .iter()
            .rposition(|record| record.family_id == family_id && !record.is_rollback)
            .ok_or(DistillError::SinRollback)?;
        let record = self.history.remove(position);
        let index = self
            .rules
            .iter()
            .position(|r| r.id == family_id)
            .ok_or(DistillError::SinRollback)?;
        self.rules[index] = record.previous_rule.clone();
        self.versions
            .insert(family_id.to_string(), record.from_version);
        self.active_drafts.remove(family_id);
        let rolled = ActivationRecord {
            family_id: family_id.to_string(),
            from_version: record.to_version,
            to_version: record.from_version,
            draft_id: record.draft_id.clone(),
            approved_by: record.approved_by.clone(),
            digest: record.digest.clone(),
            at_ms: record.at_ms,
            previous_rule: record.previous_rule.clone(),
            is_rollback: true,
        };
        self.history.push(rolled.clone());
        Ok(rolled)
    }

    /// Marca un borrador activo como sustituido. El objeto
    /// borrador vive fuera del libro, así que su estado lo
    /// gobierna quien lo posee; este helper solo refleja
    /// el cambio de estado cuando una versión nueva lo
    /// reemplaza en el libro.
    pub fn mark_superseded(draft: &mut DistilledDraft) {
        if draft.state == DraftState::Active {
            draft.state = DraftState::Superseded;
        }
    }
}

/// Índice exacto de casos de replay (AC#4): por huella del
/// guion y por clase de evento presente. Determinista y sin
/// base vectorial obligatoria ni similitudes: un caso solo
/// se encuentra si su huella o su clase coinciden tal cual.
#[derive(Clone, Debug, Default)]
pub struct CaseIndex {
    by_fingerprint: BTreeMap<String, Vec<String>>,
    by_event_kind: BTreeMap<String, Vec<String>>,
    fingerprints: BTreeMap<String, String>,
}

impl CaseIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.fingerprints.len()
    }

    pub fn is_empty(&self) -> bool {
        self.fingerprints.is_empty()
    }

    /// Añade un caso. Un identificador repetido con otro
    /// guion es error declarado; repetir el mismo caso es
    /// idempotente. Devuelve la huella indexada.
    pub fn add(&mut self, case: &CaseScript) -> Result<String, DistillError> {
        case.validate()?;
        let fingerprint = case.fingerprint();
        if let Some(existing) = self.fingerprints.get(&case.id) {
            if *existing != fingerprint {
                return Err(DistillError::IdentificadorInvalido);
            }
            return Ok(fingerprint);
        }
        if self.fingerprints.len() >= MAX_INDEXED_CASES {
            return Err(DistillError::DemasiadosCasos);
        }
        self.fingerprints
            .insert(case.id.clone(), fingerprint.clone());
        self.by_fingerprint
            .entry(fingerprint.clone())
            .or_default()
            .push(case.id.clone());
        for kind in case.event_kinds() {
            self.by_event_kind
                .entry(kind)
                .or_default()
                .push(case.id.clone());
        }
        Ok(fingerprint)
    }

    /// Identificadores con esta huella exacta, en orden de
    /// inserción. Vacío si ningún caso indexado coincide.
    pub fn find_by_fingerprint(&self, fingerprint: &str) -> Vec<String> {
        self.by_fingerprint
            .get(fingerprint)
            .cloned()
            .unwrap_or_default()
    }

    /// Identificadores de casos que contienen eventos de
    /// esta clase, en orden de inserción.
    pub fn find_by_event_kind(&self, kind: &str) -> Vec<String> {
        self.by_event_kind.get(kind).cloned().unwrap_or_default()
    }

    /// Huella indexada de un caso por identificador.
    pub fn fingerprint_of(&self, case_id: &str) -> Option<String> {
        self.fingerprints.get(case_id).cloned()
    }
}

/// Identidad de borrador segura como nombre de fichero:
/// prefijo `distilled-` y resto `[A-Za-z0-9-]`.
pub fn valid_draft_id(id: &str) -> bool {
    id.len() >= 11
        && id.len() <= 80
        && id.starts_with("distilled-")
        && id[10..]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Almacén local de borradores destilados: un directorio, un
/// fichero `<identidad>.json` por borrador (`0600`, renombre
/// desde temporal), como el de `proposal.rs`. Guardar el
/// mismo borrador sobrescribe su fichero sin duplicar.
pub struct DistilledStore {
    dir: PathBuf,
}

impl DistilledStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        let _ = std::fs::create_dir_all(&dir);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }
        Self { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path_for(&self, id: &str) -> Result<PathBuf, DistillError> {
        if !valid_draft_id(id) {
            return Err(DistillError::InvalidId);
        }
        Ok(self.dir.join(format!("{id}.json")))
    }

    /// Persiste el borrador en su propio fichero.
    pub fn save(&self, draft: &DistilledDraft) -> Result<(), DistillError> {
        let path = self.path_for(&draft.id)?;
        let tmp = self.dir.join(format!("{}.tmp", draft.id));
        std::fs::write(&tmp, format!("{}\n", draft.to_json()))
            .map_err(|e| DistillError::Io(e.to_string()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(&tmp, &path).map_err(|e| DistillError::Io(e.to_string()))
    }

    /// Recupera un borrador por identidad contrastando el
    /// digest grabado.
    pub fn get(&self, id: &str) -> Result<DistilledDraft, DistillError> {
        let path = self.path_for(id)?;
        let text = std::fs::read_to_string(&path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                DistillError::NotFound(id.to_string())
            } else {
                DistillError::Io(e.to_string())
            }
        })?;
        DistilledDraft::from_json(&text)
    }

    /// Todos los borradores legibles, ordenados por
    /// identidad, más el conteo de ficheros corruptos.
    pub fn load_all(&self) -> Result<(Vec<DistilledDraft>, usize), DistillError> {
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Vec::new(), 0)),
            Err(e) => return Err(DistillError::Io(e.to_string())),
        };
        let mut names: Vec<String> = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| DistillError::Io(e.to_string()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("distilled-") && name.ends_with(".json") {
                names.push(name);
            }
        }
        names.sort();
        let mut drafts = Vec::new();
        let mut corrupt = 0usize;
        for name in names.iter().take(MAX_LISTED_DRAFTS) {
            let id = &name[..name.len() - ".json".len()];
            match self.get(id) {
                Ok(d) => drafts.push(d),
                Err(_) => corrupt += 1,
            }
        }
        drafts.sort_by(|a, b| a.id.cmp(&b.id));
        Ok((drafts, corrupt))
    }

    /// Búsqueda exacta por huella de procedencia entre los
    /// borradores guardados (sin base vectorial): devuelve
    /// las identidades cuya procedencia tiene esa huella.
    pub fn find_by_provenance_fingerprint(&self, fingerprint: &str) -> Vec<String> {
        let mut out = Vec::new();
        if let Ok((drafts, _)) = self.load_all() {
            for draft in drafts {
                if draft.source.fingerprint() == fingerprint {
                    out.push(draft.id);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decision::{provider_basis, AnswerValue, Calibration, Permille};
    use crate::findings::minimize_sequence;
    use crate::ontology::ObservationLevel;
    use crate::reflex::{builtin_rules, replay};
    use crate::situation::{SourceId, SubjectKey};
    use std::collections::BTreeMap;

    const DISTILLED_AT: u64 = 10_000;
    const REVIEW_AT: u64 = 20_000;
    const EXPIRES_AT: u64 = 30_000;

    fn subject() -> SubjectKey {
        SubjectKey {
            app_name: "app".to_string(),
            window_id: "w1".to_string(),
            pid: 7,
            generation: 1,
        }
    }

    fn feed() -> SourceId {
        SourceId::new("feed").expect("fuente")
    }

    fn ev(seq: u64, at_ms: u64, kind: &str, operation: &str) -> ReplayStep {
        ReplayStep::Event(ReflexEvent {
            source: feed(),
            seq,
            at_ms,
            kind: kind.to_string(),
            subject: subject(),
            fields: BTreeMap::from([("operation".to_string(), Value::Str(operation.to_string()))]),
        })
    }

    fn variant_window_5000() -> Rule {
        let mut rule = builtin_rules()[0].clone();
        rule.window_ms = Some(5_000);
        rule
    }

    fn positive_case() -> CaseScript {
        CaseScript::new(
            "positivo-timeout-5s",
            vec![
                ReplayStep::DeclareSource(feed()),
                ev(1, 0, "operation.started", "op1"),
                ReplayStep::AdvanceTo(5_000),
            ],
            true,
        )
    }

    fn counterexample_case() -> CaseScript {
        CaseScript::new(
            "contra-completa-4500",
            vec![
                ReplayStep::DeclareSource(feed()),
                ev(1, 0, "operation.started", "op1"),
                ev(2, 4_500, "operation.completed", "op1"),
                ReplayStep::AdvanceTo(6_000),
            ],
            false,
        )
    }

    fn regression_provenance() -> RegressionProvenance {
        let steps = vec![
            ReplayStep::DeclareSource(feed()),
            ev(1, 0, "operation.started", "op1"),
            ev(2, 100, "operation.completed", "op9"),
            ev(3, 150, "operation.started", "op2"),
            ev(4, 300, "operation.completed", "op2"),
            ReplayStep::AdvanceTo(2_000),
        ];
        let original_steps = steps.len();
        let mut pred = |slice: &[ReplayStep]| -> bool {
            match replay(builtin_rules(), slice) {
                Ok(out) => out
                    .candidates
                    .iter()
                    .any(|c| c.emit_kind == "operation_timeout" && c.correlation.contains("s:op1")),
                Err(_) => false,
            }
        };
        let minimized = minimize_sequence(&steps, &vec![None; steps.len()], &[], 512, &mut pred)
            .expect("la secuencia reproduce y minimiza");
        assert_eq!(minimized.kept.len(), 3, "declaración + disparador + avance");
        let replayed = replay(builtin_rules(), &minimized.kept).expect("replay del mínimo");
        let kept_candidate = replayed
            .candidates
            .iter()
            .find(|c| c.emit_kind == "operation_timeout")
            .expect("el mínimo conserva el candidato");
        RegressionProvenance::from_minimized(
            &minimized,
            original_steps,
            "regresion-timeout-op1",
            "operation_timeout",
            &kept_candidate.correlation,
            kept_candidate.evidence.clone(),
        )
        .expect("procedencia completa")
    }

    fn draft_from_regression() -> DistilledDraft {
        distill_from_regression(
            variant_window_5000(),
            2,
            regression_provenance(),
            &[positive_case()],
            &[counterexample_case()],
            DISTILLED_AT,
            REVIEW_AT,
            EXPIRES_AT,
        )
        .expect("destilación válida")
    }

    fn system2_candidate(expires_at_ms: u64) -> DecisionCandidate {
        DecisionCandidate {
            question_id: "q-timeout".to_string(),
            rule_id: "reflex.operation_timeout".to_string(),
            kind: "bool".to_string(),
            level: ObservationLevel::Deduced,
            basis: provider_basis("system2-acp-double", 1),
            provider_id: "system2-acp-double".to_string(),
            provider_version: 1,
            revision: 7,
            value: AnswerValue::Bool {
                p_true: Permille::new(900).expect("permille"),
            },
            calibration: Calibration::Unknown,
            at_ms: DISTILLED_AT - 1_000,
            expires_at_ms,
            cost_units: 3,
        }
    }

    // BEG-137 (AC paquete): la regla destilada desde la
    // regresión mínima de BEG-136 se valida en replay con la
    // variante (positivo emite, contraejemplo no) y nace
    // borrador inactivo, jamás activa ni hecho verificado.
    #[test]
    fn destila_desde_regresion_minima_y_nace_inactiva() {
        let draft = draft_from_regression();
        assert_eq!(draft.state, DraftState::Draft);
        assert!(!draft.is_active());
        assert!(draft.id.starts_with("distilled-"), "{}", draft.id);
        assert_eq!(draft.version, 2);
        assert_eq!(draft.positives.len(), 1);
        assert!(draft.positives[0].ok());
        assert_eq!(draft.counterexamples.len(), 1);
        assert!(draft.counterexamples[0].ok());
        assert_eq!(
            draft.review_at_ms, REVIEW_AT,
            "fecha de revisión obligatoria"
        );
        assert_eq!(draft.expires_at_ms, EXPIRES_AT, "caducidad declarada");
        match &draft.source {
            DistillSource::Regression(p) => {
                assert_eq!(p.source_id, "regresion-timeout-op1");
                assert_eq!(p.kept_steps, 3);
                assert_eq!(p.original_steps, 6);
                assert!(p.one_minimal && !p.budget_exhausted);
                assert!(!p.fingerprint.is_empty());
                assert_eq!(p.emit_kind, "operation_timeout");
                assert!(p.correlation.contains("s:op1"), "{}", p.correlation);
                assert_eq!(p.evidence.len(), 1);
                assert_eq!(p.evidence[0].kind, "operation.started");
            }
            other => panic!("procedencia inesperada: {other:?}"),
        }
        let json = draft.to_json();
        assert!(json.contains("\"estado\":\"borrador\""), "{json}");
        assert!(json.contains("\"activa\":false"), "{json}");
        assert!(json.contains("\"nivel\":\"deduced\""), "{json}");
        assert!(json.contains("\"verificado\":false"), "{json}");
        assert!(json.contains("\"permiso\":false"), "{json}");
        assert!(json.contains("\"revisar_en_ms\":20000"), "{json}");
        assert!(json.contains("\"caduca_en_ms\":30000"), "{json}");
        let markdown = draft.to_markdown();
        assert!(markdown.contains("Estado: borrador"), "{markdown}");
        assert!(markdown.contains("verificado: false"), "{markdown}");
        // El libro sigue con la plantilla: destilar no activa.
        let book = Rulebook::with_builtins().expect("libro built-in");
        assert_eq!(book.version_of("reflex.operation_timeout"), Some(1));
        assert_eq!(
            book.rule_of("reflex.operation_timeout")
                .expect("familia")
                .window_ms,
            Some(2_000)
        );
        assert_eq!(book.active_draft_of("reflex.operation_timeout"), None);
    }

    // BEG-137 (AC#1): sin aprobación humana o de agente
    // autorizado la candidata no se activa sola. Sin permiso
    // y con digest ajeno la aprobación falla; sin aprobación
    // la activación falla y el libro queda intacto (negativo).
    #[test]
    fn sin_aprobacion_no_hay_activacion() {
        let mut draft = draft_from_regression();
        let digest = draft.digest();
        let mut book = Rulebook::with_builtins().expect("libro built-in");
        assert_eq!(
            book.activate(&mut draft, DISTILLED_AT + 1),
            Err(DistillError::NoAprobada),
            "sin aprobar no activa"
        );
        assert_eq!(
            approve(&mut draft, false, &digest, "operador"),
            Err(DistillError::SinPermiso)
        );
        assert_eq!(draft.state, DraftState::Draft, "sigue inactiva");
        assert_eq!(
            approve(&mut draft, true, "digest-ajeno", "operador"),
            Err(DistillError::DigestNoCoincide)
        );
        assert_eq!(draft.state, DraftState::Draft, "sigue inactiva");
        assert_eq!(
            approve(&mut draft, true, &digest, "mal\"o"),
            Err(DistillError::IdentificadorInvalido)
        );
        assert_eq!(draft.state, DraftState::Draft, "sigue inactiva");
        // El libro no se ha movido en ningún fallo.
        assert_eq!(book.version_of("reflex.operation_timeout"), Some(1));
        assert_eq!(
            book.rule_of("reflex.operation_timeout")
                .expect("familia")
                .window_ms,
            Some(2_000)
        );
        assert!(book.history().is_empty());
        // Con permiso, digest y aprobador válidos: aprobada
        // (aún no activa hasta llamar a activate).
        assert_eq!(approve(&mut draft, true, &digest, "operador-1"), Ok(()));
        assert_eq!(draft.state, DraftState::Approved);
        assert!(!draft.is_active());
        assert_eq!(draft.approved_by.as_deref(), Some("operador-1"));
        assert_eq!(draft.approved_digest.as_deref(), Some(digest.as_str()));
    }

    // BEG-137 (AC#2/#3 del paquete): la activación aprobada
    // sustituye la familia (versión 2, ventana 5000) con
    // traza de la anterior, y el rollback restaura la
    // versión 1 byte a byte en parámetros. Un segundo
    // rollback sin activación intermedia falla.
    #[test]
    fn activacion_aprobada_y_rollback_de_version() {
        let mut draft = draft_from_regression();
        let digest = draft.digest();
        approve(&mut draft, true, &digest, "agente-autorizado").expect("aprobación");
        let mut book = Rulebook::with_builtins().expect("libro built-in");
        let record = book
            .activate(&mut draft, DISTILLED_AT + 1)
            .expect("activación aprobada");
        assert_eq!(record.from_version, 1);
        assert_eq!(record.to_version, 2);
        assert_eq!(record.draft_id, draft.id);
        assert_eq!(record.approved_by, "agente-autorizado");
        assert_eq!(record.previous_rule.window_ms, Some(2_000));
        assert!(!record.is_rollback);
        assert_eq!(draft.state, DraftState::Active);
        assert!(draft.is_active());
        assert_eq!(book.version_of("reflex.operation_timeout"), Some(2));
        assert_eq!(
            book.rule_of("reflex.operation_timeout")
                .expect("familia")
                .window_ms,
            Some(5_000)
        );
        assert_eq!(
            book.active_draft_of("reflex.operation_timeout"),
            Some(draft.id.as_str())
        );
        // Con la variante activa, el replay distingue: el
        // contraejemplo (completa a 4500) ya no emite y el
        // positivo emite a los 5000. El guion discriminante
        // avanza el reloj a 4500 antes de completar: con la
        // plantilla (ventana 2000) ese avance ya emitió el
        // falso positivo; con la variante (5000) no.
        let rules_now = book.rules().to_vec();
        let contra = replay(rules_now.clone(), &counterexample_case().steps).expect("replay");
        assert_eq!(
            contra.candidates.len(),
            0,
            "la variante no emite: {contra:?}"
        );
        let discriminating = vec![
            ReplayStep::DeclareSource(feed()),
            ev(1, 0, "operation.started", "op1"),
            ReplayStep::AdvanceTo(4_500),
            ev(2, 4_500, "operation.completed", "op1"),
            ReplayStep::AdvanceTo(6_000),
        ];
        let plantilla = replay(builtin_rules(), &discriminating).expect("replay");
        assert_eq!(plantilla.candidates.len(), 1, "la plantilla sí emitía");
        assert_eq!(plantilla.candidates[0].at_ms, 2_000);
        let variante = replay(rules_now.clone(), &discriminating).expect("replay");
        assert_eq!(variante.candidates.len(), 0, "la variante no emite");
        let posi = replay(rules_now, &positive_case().steps).expect("replay");
        assert_eq!(posi.candidates.len(), 1);
        assert_eq!(posi.candidates[0].at_ms, 5_000);
        assert_eq!(posi.candidates[0].level, ObservationLevel::Deduced);

        // Rollback: vuelve la ventana 2000 y la versión 1.
        let rolled = book.rollback("reflex.operation_timeout").expect("rollback");
        assert!(rolled.is_rollback);
        assert_eq!(rolled.from_version, 2);
        assert_eq!(rolled.to_version, 1);
        assert_eq!(book.version_of("reflex.operation_timeout"), Some(1));
        assert_eq!(
            book.rule_of("reflex.operation_timeout")
                .expect("familia")
                .window_ms,
            Some(2_000)
        );
        assert_eq!(book.active_draft_of("reflex.operation_timeout"), None);
        // Sin activación nueva no hay segundo rollback.
        assert_eq!(
            book.rollback("reflex.operation_timeout"),
            Err(DistillError::SinRollback)
        );
        // El objeto borrador conserva su estado activa hasta
        // que quien lo posee lo marca sustituido/revertido:
        // el libro no lo muta en el rollback.
        assert_eq!(draft.state, DraftState::Active);
        Rulebook::mark_superseded(&mut draft);
        assert_eq!(draft.state, DraftState::Superseded);
    }

    // BEG-137: caducidad y revisión vencida cierran la
    // activación aunque haya aprobación; un cambio de
    // contenido tras aprobar invalida el digest y también
    // cierra (hay que aprobar de nuevo lo que se ve).
    #[test]
    fn activacion_caducada_revision_vencida_y_digest_cambiado() {
        let mut draft = draft_from_regression();
        let digest = draft.digest();
        approve(&mut draft, true, &digest, "operador-1").expect("aprobación");
        let mut book = Rulebook::with_builtins().expect("libro built-in");
        assert_eq!(
            book.activate(&mut draft, REVIEW_AT + 1),
            Err(DistillError::RevisionVencida),
            "pasada la revisión toca re-revisar"
        );
        assert_eq!(
            book.activate(&mut draft, EXPIRES_AT + 1),
            Err(DistillError::Caducada)
        );
        assert_eq!(book.version_of("reflex.operation_timeout"), Some(1));
        assert_eq!(
            draft.state,
            DraftState::Approved,
            "sigue aprobada, no activa"
        );

        let mut changed = draft_from_regression();
        let d0 = changed.digest();
        approve(&mut changed, true, &d0, "operador-1").expect("aprobación");
        changed.rule.window_ms = Some(6_000);
        assert_eq!(
            book.activate(&mut changed, DISTILLED_AT + 1),
            Err(DistillError::DigestNoCoincide),
            "lo aprobado ya no es esto"
        );
        assert_eq!(changed.state, DraftState::Approved);
    }

    // BEG-137 (AC#2): contraejemplos y regresiones se
    // comprueban antes de acuñar: un contraejemplo que
    // emite, un positivo que no emite, sin caducidad y una
    // variante sin ventana se rechazan con error cerrado.
    #[test]
    fn destilacion_rechaza_contraejemplo_positivo_y_fechas() {
        // Contraejemplo que emite con la variante: el plazo
        // vence (advance a 6000) antes de la completitud
        // tardía, y la variante emite a los 5000. No destila.
        let emits_counter = CaseScript::new(
            "contra-que-emite",
            vec![
                ReplayStep::DeclareSource(feed()),
                ev(1, 0, "operation.started", "op1"),
                ReplayStep::AdvanceTo(6_000),
                ev(2, 6_000, "operation.completed", "op1"),
            ],
            false,
        );
        assert_eq!(
            distill_from_regression(
                variant_window_5000(),
                2,
                regression_provenance(),
                &[positive_case()],
                &[emits_counter],
                DISTILLED_AT,
                REVIEW_AT,
                EXPIRES_AT,
            )
            .unwrap_err(),
            DistillError::ContraejemploEmite
        );
        // Positivo que no emite (avanza solo a 2000 con
        // ventana 5000): no destila.
        let silent_positive = CaseScript::new(
            "positivo-silente",
            vec![
                ReplayStep::DeclareSource(feed()),
                ev(1, 0, "operation.started", "op1"),
                ReplayStep::AdvanceTo(2_000),
            ],
            true,
        );
        assert_eq!(
            distill_from_regression(
                variant_window_5000(),
                2,
                regression_provenance(),
                &[silent_positive],
                &[counterexample_case()],
                DISTILLED_AT,
                REVIEW_AT,
                EXPIRES_AT,
            )
            .unwrap_err(),
            DistillError::PositivoNoEmite
        );
        // Sin caducidad declarada no hay borrador.
        assert_eq!(
            distill_from_regression(
                variant_window_5000(),
                2,
                regression_provenance(),
                &[positive_case()],
                &[counterexample_case()],
                DISTILLED_AT,
                REVIEW_AT,
                DISTILLED_AT,
            )
            .unwrap_err(),
            DistillError::SinCaducidad
        );
        // Revisión tras la caducidad: fechas desordenadas.
        assert_eq!(
            distill_from_regression(
                variant_window_5000(),
                2,
                regression_provenance(),
                &[positive_case()],
                &[counterexample_case()],
                DISTILLED_AT,
                EXPIRES_AT + 1,
                EXPIRES_AT,
            )
            .unwrap_err(),
            DistillError::FechasDesordenadas
        );
        // Variante sin ventana: el código de BEG-126 manda.
        let mut no_window = variant_window_5000();
        no_window.window_ms = None;
        assert_eq!(
            distill_from_regression(
                no_window,
                2,
                regression_provenance(),
                &[positive_case()],
                &[counterexample_case()],
                DISTILLED_AT,
                REVIEW_AT,
                EXPIRES_AT,
            )
            .unwrap_err(),
            DistillError::RuleInvalid("sin_ventana")
        );
        // Sin positivos no hay nada que contrastar.
        assert_eq!(
            distill_from_regression(
                variant_window_5000(),
                2,
                regression_provenance(),
                &[],
                &[counterexample_case()],
                DISTILLED_AT,
                REVIEW_AT,
                EXPIRES_AT,
            )
            .unwrap_err(),
            DistillError::SinPositivos
        );
    }

    // BEG-137 (fuente System 2, BEG-129): los candidatos
    // aplicados son evidencia con procedencia completa; una
    // abstención (sin candidatos) y un candidato caducado
    // no destilan.
    #[test]
    fn destila_desde_system2_con_procedencia_completa() {
        let candidate = system2_candidate(EXPIRES_AT + 10_000);
        let draft = distill_from_system2(
            variant_window_5000(),
            2,
            &[candidate],
            &[positive_case()],
            &[counterexample_case()],
            DISTILLED_AT,
            REVIEW_AT,
            EXPIRES_AT,
        )
        .expect("destilación desde System 2");
        assert_eq!(draft.state, DraftState::Draft);
        match &draft.source {
            DistillSource::System2(p) => {
                assert_eq!(p.question_ids, vec!["q-timeout".to_string()]);
                assert_eq!(p.rule_ids, vec!["reflex.operation_timeout".to_string()]);
                assert_eq!(
                    p.bases,
                    vec!["rule:decision.system2-acp-double@v1".to_string()]
                );
                assert_eq!(p.provider_id, "system2-acp-double");
                assert_eq!(p.provider_version, 1);
                assert_eq!(p.revisions, vec![7]);
                assert_eq!(p.candidate_count, 1);
                assert!(p.earliest_expires_at_ms > DISTILLED_AT);
            }
            other => panic!("procedencia inesperada: {other:?}"),
        }
        let json = draft.to_json();
        assert!(json.contains("\"tipo\":\"system2\""), "{json}");
        assert!(json.contains("\"preguntas\":[\"q-timeout\"]"), "{json}");
        assert!(json.contains("\"estado\":\"borrador\""), "{json}");

        assert_eq!(
            distill_from_system2(
                variant_window_5000(),
                2,
                &[],
                &[positive_case()],
                &[counterexample_case()],
                DISTILLED_AT,
                REVIEW_AT,
                EXPIRES_AT,
            )
            .unwrap_err(),
            DistillError::ProcedenciaIncompleta,
            "sin candidatos aplicados no hay evidencia que destilar"
        );
        let stale = system2_candidate(DISTILLED_AT);
        assert_eq!(
            distill_from_system2(
                variant_window_5000(),
                2,
                &[stale],
                &[positive_case()],
                &[counterexample_case()],
                DISTILLED_AT,
                REVIEW_AT,
                EXPIRES_AT,
            )
            .unwrap_err(),
            DistillError::ProcedenciaIncompleta,
            "candidato caducado a la destilación no vale"
        );
    }

    // BEG-137 (AC#4): la búsqueda de casos es exacta por
    // huella y por clase de evento, sin base vectorial ni
    // similitud: lo no coincidente no se encuentra.
    #[test]
    fn indice_de_casos_exacto_sin_vectorial() {
        let mut index = CaseIndex::new();
        assert!(index.is_empty());
        let positive = positive_case();
        let counter = counterexample_case();
        let other = CaseScript::new(
            "otro-operation-failed",
            vec![
                ReplayStep::DeclareSource(feed()),
                ev(1, 0, "operation.failed", "op7"),
                ev(2, 100, "operation.failed", "op7"),
                ev(3, 200, "operation.failed", "op7"),
            ],
            true,
        );
        let fp_positive = index.add(&positive).expect("indexa positivo");
        assert_eq!(fp_positive, positive.fingerprint());
        index.add(&counter).expect("indexa contraejemplo");
        index.add(&other).expect("indexa otro");
        assert_eq!(index.len(), 3);
        // Repetir el mismo caso es idempotente; repetir el
        // identificador con otro guion es error declarado.
        assert_eq!(index.add(&positive), Ok(fp_positive.clone()));
        assert_eq!(index.len(), 3);
        let clash = CaseScript::new(
            "positivo-timeout-5s",
            vec![ReplayStep::AdvanceTo(9_999)],
            true,
        );
        assert_eq!(index.add(&clash), Err(DistillError::IdentificadorInvalido));
        assert_eq!(
            index.find_by_fingerprint(&fp_positive),
            vec!["positivo-timeout-5s".to_string()]
        );
        assert!(index.find_by_fingerprint("0000000000000000").is_empty());
        assert_eq!(
            index.find_by_event_kind("operation.started"),
            vec![
                "positivo-timeout-5s".to_string(),
                "contra-completa-4500".to_string()
            ]
        );
        assert_eq!(
            index.find_by_event_kind("operation.failed"),
            vec!["otro-operation-failed".to_string()]
        );
        assert!(index.find_by_event_kind("kind.inexistente").is_empty());
        assert_eq!(
            index.fingerprint_of("contra-completa-4500"),
            Some(counter.fingerprint())
        );
    }

    // BEG-137: persistencia con digest contrastado al cargar
    // (ida y vuelta tras reiniciar) y búsqueda exacta por
    // huella de procedencia sin base vectorial.
    #[test]
    fn persistencia_digest_y_busqueda_por_procedencia() {
        let dir = std::env::temp_dir().join(format!("begira-distilled-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = DistilledStore::new(&dir);
        let mut draft = draft_from_regression();
        store.save(&draft).expect("guarda borrador");
        let loaded = store.get(&draft.id).expect("carga tras reiniciar");
        assert_eq!(loaded, draft, "ida y vuelta conserva el borrador");
        assert_eq!(loaded.digest(), draft.digest());
        assert_eq!(loaded.state, DraftState::Draft);
        // Aprobar, guardar y recargar conserva la aprobación.
        let digest = draft.digest();
        approve(&mut draft, true, &digest, "operador-1").expect("aprobación");
        store.save(&draft).expect("reguarda aprobada");
        let loaded = store.get(&draft.id).expect("carga aprobada");
        assert_eq!(loaded.state, DraftState::Approved);
        assert_eq!(loaded.approved_by.as_deref(), Some("operador-1"));
        // Un fichero manipulado (digest que no coincide) se
        // lee como corrupto, contando en el listado.
        let text = std::fs::read_to_string(store.dir().join(format!("{}.json", draft.id)))
            .expect("texto persistido");
        let tampered = text.replace("\"version_propuesta\":2", "\"version_propuesta\":3");
        assert_ne!(tampered, text);
        std::fs::write(
            store.dir().join("distilled-manipulado0.json"),
            tampered.replace("distilled-", "distilled-"),
        )
        .expect("escribe manipulado");
        let (all, corrupt) = store.load_all().expect("lista con corrupción contada");
        assert_eq!(all.len(), 1, "solo el íntegro: {all:?}");
        assert_eq!(corrupt, 1);
        // Búsqueda exacta por huella de procedencia.
        let fingerprint = draft.source.fingerprint().to_string();
        assert_eq!(
            store.find_by_provenance_fingerprint(&fingerprint),
            vec![draft.id.clone()]
        );
        assert!(store
            .find_by_provenance_fingerprint("0000000000000000")
            .is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn module_surface_has_no_network_or_external_processes() {
        // Demostrable por diseño: el fuente no contiene
        // invocaciones de red ni de procesos externos (los
        // fragmentos de aguja se parten para no casar
        // consigo mismos).
        let src = include_str!("distill.rs");
        for needle in [
            ["std::process::", "Command"].concat(),
            ["Tcp", "Stream"].concat(),
            ["Udp", "Socket"].concat(),
        ] {
            assert!(
                !src.contains(&needle),
                "superficie inesperada en distill: {needle}"
            );
        }
    }
}
