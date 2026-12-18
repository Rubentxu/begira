//! Reflex DSL determinista: detectar situaciones con reglas
//! pequeñas de AST tipado sobre eventos, sin comandos
//! arbitrarios (BEG-126).
//!
//! Qué es: un motor incremental de reglas declarativas. Cada
//! regla tiene un cuerpo tipado —esperar algo ausente dentro de
//! una ventana ([`RuleBody::ExpectAbsent`]), correlacionar dos
//! hechos ordenados ([`RuleBody::AfterWithin`]) o contar
//! repeticiones en una ventana ([`RuleBody::CountWithin`])—,
//! filtros tipados sobre campos del evento, correlación por
//! sujeto (la misma [`SubjectKey`] de BEG-121) más campos
//! declarados, ventana, cota de pendientes y cooldown
//! obligatorios. No hay aritmética libre, ni llamadas, ni
//! efectos: una regla solo puede *detectar* y emitir un
//! [`Candidate`].
//!
//! La salida es siempre un candidato **deducido**: nivel
//! `deduced` con [`BasisRef::Rule`] al identificador de la
//! regla (registrado en `ontology::BASIS_REGISTRY`, frontera
//! BEG-112), nunca un hecho verificado ni un permiso. El
//! candidato no concede nada y no se presenta como observado.
//!
//! Ausencia con cobertura: `ExpectAbsent` solo emite si la
//! fuente del hecho disparador sigue alimentando al vencer el
//! plazo (cobertura declarada como en BEG-121, sincronizable
//! desde un [`crate::situation::SituationSnapshot`] con
//! [`Engine::sync_coverage`]). Sin cobertura al expirar, no
//! hay candidato: se cuenta `expired_without_coverage`. La
//! ausencia de evidencia no se disfraza de evidencia.
//!
//! Límites obligatorios: [`validate_rules`] rechaza toda regla
//! sin ventana, sin cooldown o sin cota declarados, fuera de
//! rango o con tipos incompatibles en los filtros (p. ej.
//! ordenar un booleano). El motor indexa las reglas por
//! `kind` de evento: un evento solo se evalúa contra las
//! reglas que indexan su clase. El reloj es monotónico
//! inyectable: los eventos llevan `at_ms` y [`Engine::advance_to`]
//! avanza el reloj para disparar plazos sin eventos; un retroceso
//! se rechaza contado.
//!
//! Replay (dependencia BEG-114): [`replay`] pliega los mismos
//! [`Engine::on_event`] / [`Engine::advance_to`] de producción
//! sobre un [`ReplayStep`] grabado. No existe una segunda
//! evaluación para replay: es el mismo motor, así que una
//! regla mutada cambia el resultado del replay igual que el
//! del directo, como exige el replay semántico de BEG-114.
//!
//! Sesión continua (BEG-145): [`ContinuousSession`] es el
//! arnés de sesión viva que integra este motor con la
//! situación incremental de BEG-121, reutilizando los
//! productores ya acreditados ([`crate::situation::SituationEvent`]
//! con identidad BEG-120 y [`ReflexEvent`]) sin captura
//! nueva (la captura continua real es BEG-146, fuera de
//! alcance). Cada observación viva llega como un par
//! [`LiveObservation`] que nombra la misma fuente, el mismo
//! `seq` y el mismo sujeto en ambas representaciones; el par
//! incoherente (fuente/`seq`/sujeto distintos, identidad no
//! verificable o reloj regresado) se rechaza **antes** de
//! tocar almacén alguno, contado en
//! [`SessionCounters::inconsistent`]. La sesión aplica
//! primero la situación y solo alimenta el motor cuando la
//! aplicación devuelve `Applied`: un duplicado, una revisión
//! tardía, un conflicto o un rechazo de situación nunca llega
//! a Reflex (contado en
//! [`SessionCounters::situation_not_applied`]), así que toda
//! detección sale de hechos vigentes en la situación. Las
//! transiciones de cobertura se declaran solo a través de la
//! sesión (`declare_source` / `report_source_present` /
//! `report_source_missing`), que las aplica a ambos almacenes
//! y sincroniza la cobertura del motor desde el snapshot de
//! situación ([`Engine::sync_coverage`]): no pueden divergir.
//! Cada candidato emitido se devuelve atribuido en un
//! [`AttributedCandidate`]: la evidencia del propio candidato
//! (los `seq` de origen) más la `situation_revision` del
//! almacén en el momento de la emisión. Detectar sigue siendo
//! deducir: la atribución no verifica nada ni concede nada.
//!
//! Retenciones en sesión prolongada: la sesión no retiene
//! historial de candidatos (se devuelven por ingesta o por
//! avance); las cotas vigentes son las de ambos almacenes —
//! situación (`MAX_*` de `situation.rs`, con `dropped_changes`
//! y el horizonte `historia_incompleta` del delta) y motor
//! (`pending_dropped`, `keys_evicted`, descarte contado)— y
//! la sesión solo cuenta lo que cada almacén descartó o no
//! aplicó. El coste de la monitorización se mide por seam:
//! [`NanoClock`] inyectable ([`SystemNanoClock`] en
//! producción, [`ManualNanoClock`] determinista en pruebas)
//! acumula por etapa en [`ContinuousSession::cost`] —tiempo
//! de aplicación en situación y de evaluación en el motor,
//! con sus recuentos de ingestas alimentadas y avances—.
//!
//! Distinto de `wasmrules.rs`: aquello aloja analizadores
//! WASM ajenos por el mundo WIT; esto es un DSL propio,
//! determinista y sin ejecución de código ajeno. Sin disco y
//! sin dependencias nuevas; memoria acotada por las cotas de
//! cada regla y por `MAX_*` del motor.

#![allow(dead_code)]

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::time::Instant;

use crate::evidence::json_string;
use crate::ontology::{
    basis_registration, BasisKind, BasisRef, Classified, ClassifiedEntry, ObservationLevel,
};
use crate::situation::{
    ApplyOutcome, DeltaError, Situation, SituationCounters, SituationDelta, SituationEvent,
    SituationSnapshot, SourceId, SourceStatus, SubjectKey,
};

/// Ventana máxima declarable por regla (1 h en ms monotónicos).
pub const MAX_WINDOW_MS: u64 = 3_600_000;
/// Cooldown máximo declarable por regla.
pub const MAX_COOLDOWN_MS: u64 = 3_600_000;
/// Pendientes retenidos por regla como máximo.
pub const MAX_PENDING_PER_RULE: usize = 1024;
/// Pendientes totales del motor.
pub const MAX_PENDING_TOTAL: usize = 4096;
/// Umbral máximo de repetición declarable.
pub const MAX_THRESHOLD: usize = 64;
/// Claves de conteo retenidas a la vez.
pub const MAX_COUNT_KEYS: usize = 4096;
/// Últimas emisiones retenidas para cooldown (expulsión FIFO).
pub const MAX_LAST_EMIT: usize = 4096;
/// Longitud máxima de identificadores y literales.
/// Reexportada de `crate::decision` (BEG-153): fuente única;
/// la ruta pública `reflex::MAX_ID_LEN` se conserva (la
/// consume `distill`, fuera de esta oleada).
pub use crate::decision::MAX_ID_LEN;

/// Nombre propio del sobre de candidatos. Sin literal de tarea
/// en el payload (contrato BEG-113).
pub const REFLEX_SCHEMA: &str = "begira-reflex-candidate";
/// Versión del esquema de candidato emitido aquí.
pub const REFLEX_SCHEMA_VERSION: u32 = 1;

// `valid_id` vive en `crate::decision` (BEG-153, fuente única).
use crate::decision::valid_id;

/// Valor tipado de un campo de evento y de un literal de filtro:
/// el tipo lo decide su variante y la comparación lo respeta.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Value {
    Str(String),
    Int(i64),
    Bool(bool),
}

impl Value {
    /// Render con tipo para componer la clave de correlación:
    /// `s:x`, `i:3`, `b:true` nunca colisionan entre tipos.
    fn key_part(&self) -> String {
        match self {
            Value::Str(s) => format!("s:{s}"),
            Value::Int(v) => format!("i:{v}"),
            Value::Bool(v) => format!("b:{v}"),
        }
    }
}

/// Operador de filtro. Los de orden solo admiten enteros y
/// `Contains` solo cadenas: lo impone la validación de tipos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterOp {
    Eq,
    Ne,
    Gt,
    Lt,
    Ge,
    Le,
    Contains,
}

/// Filtro tipado `campo op literal` sobre un evento.
#[derive(Clone, Debug, PartialEq)]
pub struct Filter {
    pub field: String,
    pub op: FilterOp,
    pub value: Value,
}

/// Patrón de evento: clase (`kind`) más filtros conjuntivos.
/// Un campo ausente en el evento no casa nunca.
#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    pub kind: String,
    pub filters: Vec<Filter>,
}

/// Cuerpo tipado de una regla. La ventana vive en el sobre
/// ([`Rule::window_ms`]) y vale para el cuerpo entero.
#[derive(Clone, Debug, PartialEq)]
pub enum RuleBody {
    /// Al casar `trigger`, si `absent` no casa correlacionado
    /// antes de la ventana, emitir (solo con cobertura).
    ExpectAbsent { trigger: Pattern, absent: Pattern },
    /// Si `then` casa correlacionado dentro de la ventana
    /// tras `first`, emitir consumiendo `first`.
    AfterWithin { first: Pattern, then: Pattern },
    /// Al alcanzar `threshold` casos correlacionados dentro
    /// de la ventana, emitir y vaciar el conteo.
    CountWithin { pattern: Pattern, threshold: usize },
}

/// Regla declarada. Los límites son `Option` a propósito: su
/// ausencia es representable y [`validate_rules`] la rechaza
/// (`sin_ventana`, `sin_cooldown`, `sin_cota_pendientes`),
/// para que «regla sin límites» sea un error declarado y no
/// un descuido silencioso. Tras validar, el motor lee los
/// `unwrap` como invariante.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    /// Identificador: ha de resolver como `BasisKind::Rule`
    /// en el registro de ontology (es la base del candidato).
    pub id: String,
    pub body: RuleBody,
    /// Clase del candidato emitido (identificador válido).
    pub emit_kind: String,
    /// Ventana del cuerpo, en ms monotónicos (obligatoria).
    pub window_ms: Option<u64>,
    /// Cooldown por (regla, correlación) tras emitir.
    pub cooldown_ms: Option<u64>,
    /// Cota de pendientes de esta regla (obligatoria).
    pub max_pending: Option<usize>,
    /// Campos de correlación además del sujeto. Vacío =
    /// solo sujeto. Campo ausente en un evento: no correlaciona.
    pub correlate_by: Vec<String>,
}

fn patterns_of(body: &RuleBody) -> Vec<&Pattern> {
    match body {
        RuleBody::ExpectAbsent { trigger, absent } => vec![trigger, absent],
        RuleBody::AfterWithin { first, then } => vec![first, then],
        RuleBody::CountWithin { pattern, .. } => vec![pattern],
    }
}

fn validate_pattern(pattern: &Pattern) -> Result<(), &'static str> {
    if !valid_id(&pattern.kind) {
        return Err("patron_invalido");
    }
    if pattern.filters.len() > 8 {
        return Err("filtro_duplicado");
    }
    let mut seen: HashSet<&str> = HashSet::new();
    for filter in &pattern.filters {
        if !valid_id(&filter.field) {
            return Err("patron_invalido");
        }
        if !seen.insert(filter.field.as_str()) {
            return Err("filtro_duplicado");
        }
        match &filter.value {
            Value::Str(s) => {
                if s.len() > MAX_ID_LEN || s.chars().any(|c| c < ' ' || c == '\u{7f}') {
                    return Err("literal_excedido");
                }
            }
            Value::Int(v) => {
                if *v < -9_000_000_000_000_000 || *v > 9_000_000_000_000_000 {
                    return Err("literal_excedido");
                }
            }
            Value::Bool(_) => {}
        }
        // Tipos: ordenar solo enteros; contener solo cadenas.
        let type_ok = match filter.op {
            FilterOp::Eq | FilterOp::Ne => true,
            FilterOp::Gt | FilterOp::Lt | FilterOp::Ge | FilterOp::Le => {
                matches!(filter.value, Value::Int(_))
            }
            FilterOp::Contains => matches!(filter.value, Value::Str(_)),
        };
        if !type_ok {
            return Err("tipo_filtro_incompatible");
        }
    }
    Ok(())
}

/// Valida un conjunto de reglas declarado: identificadores,
/// base registrada, límites obligatorios en rango, patrones
/// y tipos de filtro. Devuelve el primer código de rechazo;
/// ningún motor se construye sobre un conjunto inválido.
pub fn validate_rules(rules: &[Rule]) -> Result<(), &'static str> {
    if rules.is_empty() {
        return Err("sin_reglas");
    }
    let mut ids: HashSet<&str> = HashSet::new();
    for rule in rules {
        if !valid_id(&rule.id) || !valid_id(&rule.emit_kind) {
            return Err("identificador_invalido");
        }
        if !ids.insert(rule.id.as_str()) {
            return Err("regla_duplicada");
        }
        if basis_registration(BasisKind::Rule, &rule.id).is_none() {
            return Err("base_no_registrada");
        }
        let window = rule.window_ms.ok_or("sin_ventana")?;
        if window == 0 || window > MAX_WINDOW_MS {
            return Err("ventana_fuera_de_rango");
        }
        let cooldown = rule.cooldown_ms.ok_or("sin_cooldown")?;
        if cooldown == 0 || cooldown > MAX_COOLDOWN_MS {
            return Err("cooldown_fuera_de_rango");
        }
        let max_pending = rule.max_pending.ok_or("sin_cota_pendientes")?;
        if max_pending == 0 || max_pending > MAX_PENDING_PER_RULE {
            return Err("cota_fuera_de_rango");
        }
        if rule.correlate_by.len() > 4 {
            return Err("correlacion_invalida");
        }
        let mut corr_seen: HashSet<&str> = HashSet::new();
        for field in &rule.correlate_by {
            if !valid_id(field) || !corr_seen.insert(field.as_str()) {
                return Err("correlacion_invalida");
            }
        }
        if let RuleBody::CountWithin { threshold, .. } = &rule.body {
            if *threshold < 2 || *threshold > MAX_THRESHOLD {
                return Err("umbral_invalido");
            }
        }
        for pattern in patterns_of(&rule.body) {
            validate_pattern(pattern)?;
        }
    }
    Ok(())
}

/// Las tres reglas útiles del paquete, listas para validar:
/// espera sin completar (`operation_timeout`), error oculto
/// tras un cierre en éxito (`hidden_error`) y repetición de
/// fallos (`repeated_failure`). Ejemplo conceptual:
/// `operation.started` sin `operation.completed` en 2 s
/// emite candidato si hay cobertura de la fuente.
pub fn builtin_rules() -> Vec<Rule> {
    let correlate = || vec!["operation".to_string()];
    vec![
        Rule {
            id: "reflex.operation_timeout".to_string(),
            body: RuleBody::ExpectAbsent {
                trigger: Pattern {
                    kind: "operation.started".to_string(),
                    filters: vec![],
                },
                absent: Pattern {
                    kind: "operation.completed".to_string(),
                    filters: vec![],
                },
            },
            emit_kind: "operation_timeout".to_string(),
            window_ms: Some(2_000),
            cooldown_ms: Some(30_000),
            max_pending: Some(128),
            correlate_by: correlate(),
        },
        Rule {
            id: "reflex.hidden_error".to_string(),
            body: RuleBody::AfterWithin {
                first: Pattern {
                    kind: "operation.error".to_string(),
                    filters: vec![Filter {
                        field: "surfaced".to_string(),
                        op: FilterOp::Eq,
                        value: Value::Bool(false),
                    }],
                },
                then: Pattern {
                    kind: "operation.completed".to_string(),
                    filters: vec![Filter {
                        field: "outcome".to_string(),
                        op: FilterOp::Eq,
                        value: Value::Str("ok".to_string()),
                    }],
                },
            },
            emit_kind: "hidden_error".to_string(),
            window_ms: Some(5_000),
            cooldown_ms: Some(30_000),
            max_pending: Some(128),
            correlate_by: correlate(),
        },
        Rule {
            id: "reflex.repeated_failure".to_string(),
            body: RuleBody::CountWithin {
                pattern: Pattern {
                    kind: "operation.failed".to_string(),
                    filters: vec![],
                },
                threshold: 3,
            },
            emit_kind: "repeated_failure".to_string(),
            window_ms: Some(60_000),
            cooldown_ms: Some(60_000),
            max_pending: Some(128),
            correlate_by: correlate(),
        },
    ]
}

/// Reloj monotónico inyectable para pruebas y replay: el
/// motor no lee el reloj de pared; quien alimenta decide el
/// tiempo vía `at_ms` de los eventos y [`Engine::advance_to`].
#[derive(Debug, Default)]
pub struct ManualClock {
    now: Cell<u64>,
}

impl ManualClock {
    pub fn new(now_ms: u64) -> Self {
        Self {
            now: Cell::new(now_ms),
        }
    }

    pub fn set(&self, now_ms: u64) {
        self.now.set(now_ms);
    }

    pub fn advance(&self, delta_ms: u64) {
        self.now.set(self.now.get() + delta_ms);
    }
}

/// Fuente de tiempo monotónico intercambiable.
pub trait Clock {
    fn now_ms(&self) -> u64;
}

impl Clock for ManualClock {
    fn now_ms(&self) -> u64 {
        self.now.get()
    }
}

/// Evento de entrada del motor: un hecho ya clasificado por su
/// productor (no un artefacto crudo). `seq` crece por fuente;
/// `at_ms` es tiempo monotónico del productor.
#[derive(Clone, Debug, PartialEq)]
pub struct ReflexEvent {
    pub source: SourceId,
    pub seq: u64,
    pub at_ms: u64,
    pub kind: String,
    pub subject: SubjectKey,
    pub fields: BTreeMap<String, Value>,
}

/// Referencia a un evento que contribuyó a un candidato.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvidenceRef {
    pub seq: u64,
    pub kind: String,
    pub at_ms: u64,
}

impl EvidenceRef {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"seq\":{},\"kind\":{},\"at_ms\":{}}}",
            self.seq,
            json_string(&self.kind),
            self.at_ms
        )
    }
}

/// Clave de correlación: sujeto completo más los valores
/// tipados de los campos declarados por la regla.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CorrKey {
    pub subject: SubjectKey,
    pub parts: Vec<(String, Value)>,
}

impl CorrKey {
    /// Render estable para el candidato: sujeto JSON y partes
    /// `campo=tipo:valor` unidas por `|`.
    pub fn render(&self) -> String {
        let mut out = self.subject.to_json();
        for (field, value) in &self.parts {
            out.push('|');
            out.push_str(field);
            out.push('=');
            out.push_str(&value.key_part());
        }
        out
    }
}

/// Candidato deducido emitido por una regla. Nunca es un
/// hecho verificado ni un permiso: no lleva campo de
/// autorización alguno y su nivel es siempre `deduced` con
/// base `rule:<id de la regla>` (validable en la frontera de
/// ontology, BEG-112).
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub rule_id: String,
    pub emit_kind: String,
    pub level: ObservationLevel,
    pub basis: BasisRef,
    pub subject: SubjectKey,
    pub correlation: String,
    /// Tiempo monotónico de emisión (del hecho o del plazo).
    pub at_ms: u64,
    pub evidence: Vec<EvidenceRef>,
}

impl Candidate {
    /// Contraste en frontera: nivel deducido, base de regla
    /// con el id de esta regla y referencia registrada.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.level != ObservationLevel::Deduced {
            return Err("nivel_no_deducido");
        }
        if self.basis.kind() != BasisKind::Rule || self.basis.id() != self.rule_id {
            return Err("base_no_corresponde");
        }
        Classified::deduced((), self.basis.clone()).validate()
    }

    /// Entrada clasificada para la exportación común de
    /// ontology: se lee siempre `deduced`, jamás observado.
    pub fn as_entry(&self, name: &str) -> ClassifiedEntry {
        Classified::deduced(self.to_json(), self.basis.clone()).to_entry(name)
    }

    pub fn to_json(&self) -> String {
        let evidence: Vec<String> = self.evidence.iter().map(EvidenceRef::to_json).collect();
        format!(
            "{{\"schema\":{},\"schema_version\":{},\"rule\":{},\"emit_kind\":{},\"level\":{},\"basis_kind\":{},\"basis_id\":{},\"basis\":{},\"subject\":{},\"correlation\":{},\"at_ms\":{},\"evidence\":[{}]}}",
            json_string(REFLEX_SCHEMA),
            REFLEX_SCHEMA_VERSION,
            json_string(&self.rule_id),
            json_string(&self.emit_kind),
            json_string(self.level.as_str()),
            json_string(self.basis.kind().as_str()),
            json_string(self.basis.id()),
            json_string(&self.basis.render()),
            self.subject.to_json(),
            json_string(&self.correlation),
            self.at_ms,
            evidence.join(",")
        )
    }
}

/// Contadores declarados del motor: todo descarte cuenta.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReflexCounters {
    pub events_seen: u64,
    pub events_applied: u64,
    pub duplicate_seq: u64,
    pub rejected_clock: u64,
    pub matches: u64,
    pub candidates_emitted: u64,
    pub cooldown_suppressed: u64,
    pub expired_without_coverage: u64,
    pub trigger_duplicate: u64,
    pub pending_dropped: u64,
    pub keys_evicted: u64,
}

impl ReflexCounters {
    pub fn to_json(self) -> String {
        format!(
            "{{\"events_seen\":{},\"events_applied\":{},\"duplicate_seq\":{},\"rejected_clock\":{},\"matches\":{},\"candidates_emitted\":{},\"cooldown_suppressed\":{},\"expired_without_coverage\":{},\"trigger_duplicate\":{},\"pending_dropped\":{},\"keys_evicted\":{}}}",
            self.events_seen,
            self.events_applied,
            self.duplicate_seq,
            self.rejected_clock,
            self.matches,
            self.candidates_emitted,
            self.cooldown_suppressed,
            self.expired_without_coverage,
            self.trigger_duplicate,
            self.pending_dropped,
            self.keys_evicted
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PatternRole {
    Trigger,
    Absent,
    First,
    Then,
    Count,
}

fn role_pattern<'a>(body: &'a RuleBody, role: PatternRole) -> &'a Pattern {
    match body {
        RuleBody::ExpectAbsent { trigger, absent } => match role {
            PatternRole::Trigger => trigger,
            _ => absent,
        },
        RuleBody::AfterWithin { first, then } => match role {
            PatternRole::First => first,
            _ => then,
        },
        RuleBody::CountWithin { pattern, .. } => pattern,
    }
}

#[derive(Clone, Debug)]
enum PendingKind {
    Expect {
        deadline: u64,
        trigger_seq: u64,
        trigger_at: u64,
        source: SourceId,
    },
    After {
        first_at: u64,
        first_seq: u64,
        first_kind: String,
    },
}

fn filter_matches(filter: &Filter, event: &ReflexEvent) -> bool {
    let Some(field_value) = event.fields.get(&filter.field) else {
        return false;
    };
    match filter.op {
        FilterOp::Eq => field_value == &filter.value,
        FilterOp::Ne => field_value != &filter.value,
        FilterOp::Contains => match (field_value, &filter.value) {
            (Value::Str(hay), Value::Str(needle)) => hay.contains(needle.as_str()),
            _ => false,
        },
        FilterOp::Gt | FilterOp::Lt | FilterOp::Ge | FilterOp::Le => {
            let (Value::Int(actual), Value::Int(expected)) = (field_value, &filter.value) else {
                return false;
            };
            match filter.op {
                FilterOp::Gt => actual > expected,
                FilterOp::Lt => actual < expected,
                FilterOp::Ge => actual >= expected,
                _ => actual <= expected,
            }
        }
    }
}

fn pattern_matches(pattern: &Pattern, event: &ReflexEvent) -> bool {
    event.kind == pattern.kind && pattern.filters.iter().all(|f| filter_matches(f, event))
}

fn correlation_key(rule: &Rule, event: &ReflexEvent) -> Option<CorrKey> {
    let mut parts: Vec<(String, Value)> = Vec::with_capacity(rule.correlate_by.len());
    for field in &rule.correlate_by {
        parts.push((field.clone(), event.fields.get(field)?.clone()));
    }
    Some(CorrKey {
        subject: event.subject.clone(),
        parts,
    })
}

/// Motor incremental de reglas. Se construye solo sobre
/// reglas validadas ([`validate_rules`]); evalúa cada evento
/// únicamente contra las reglas indexadas por su `kind`.
#[derive(Debug)]
pub struct Engine {
    rules: Vec<Rule>,
    by_kind: HashMap<String, Vec<(usize, PatternRole)>>,
    pendings: HashMap<(usize, CorrKey), PendingKind>,
    counts: HashMap<(usize, CorrKey), VecDeque<(u64, u64)>>,
    last_emit: HashMap<(usize, CorrKey), u64>,
    last_emit_order: VecDeque<(usize, CorrKey)>,
    last_seq: HashMap<SourceId, u64>,
    coverage: HashMap<SourceId, SourceStatus>,
    now_ms: u64,
    counters: ReflexCounters,
}

impl Engine {
    pub fn new(rules: Vec<Rule>) -> Result<Self, &'static str> {
        validate_rules(&rules)?;
        let mut by_kind: HashMap<String, Vec<(usize, PatternRole)>> = HashMap::new();
        for (index, rule) in rules.iter().enumerate() {
            let roles: &[(PatternRole, &Pattern)] = match &rule.body {
                RuleBody::ExpectAbsent { trigger, absent } => &[
                    (PatternRole::Trigger, trigger),
                    (PatternRole::Absent, absent),
                ],
                RuleBody::AfterWithin { first, then } => {
                    &[(PatternRole::First, first), (PatternRole::Then, then)]
                }
                RuleBody::CountWithin { pattern, .. } => &[(PatternRole::Count, pattern)],
            };
            for (role, pattern) in roles {
                by_kind
                    .entry(pattern.kind.clone())
                    .or_default()
                    .push((index, *role));
            }
        }
        Ok(Self {
            rules,
            by_kind,
            pendings: HashMap::new(),
            counts: HashMap::new(),
            last_emit: HashMap::new(),
            last_emit_order: VecDeque::new(),
            last_seq: HashMap::new(),
            coverage: HashMap::new(),
            now_ms: 0,
            counters: ReflexCounters::default(),
        })
    }

    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    pub fn counters(&self) -> ReflexCounters {
        self.counters
    }

    pub fn now_ms(&self) -> u64 {
        self.now_ms
    }

    pub fn pending_count(&self) -> usize {
        self.pendings.len()
    }

    /// Reglas indexadas para una clase de evento, en orden de
    /// declaración y sin duplicados: la superficie del índice.
    pub fn indexed_rules_for(&self, kind: &str) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        if let Some(rows) = self.by_kind.get(kind) {
            for (index, _) in rows {
                if !out.contains(index) {
                    out.push(*index);
                }
            }
        }
        out
    }

    /// Declara una fuente esperada (nace alimentando). Si ya
    /// estaba declarada no cambia nada: redeclarar no resucita
    /// una cobertura perdida en silencio.
    pub fn declare_source(&mut self, source: SourceId) {
        self.coverage.entry(source).or_insert(SourceStatus::Feeding);
    }

    pub fn report_source_present(&mut self, source: &SourceId) -> Result<(), &'static str> {
        match self.coverage.get_mut(source) {
            Some(status) => {
                *status = SourceStatus::Feeding;
                Ok(())
            }
            None => Err("fuente_no_declarada"),
        }
    }

    pub fn report_source_missing(&mut self, source: &SourceId) -> Result<(), &'static str> {
        match self.coverage.get_mut(source) {
            Some(status) => {
                *status = SourceStatus::Missing;
                Ok(())
            }
            None => Err("fuente_no_declarada"),
        }
    }

    /// Sincroniza la cobertura desde un snapshot de situación
    /// (BEG-121): la misma declaración manda aquí.
    pub fn sync_coverage(&mut self, snapshot: &SituationSnapshot) {
        for row in &snapshot.coverage {
            self.coverage.insert(row.source.clone(), row.status);
        }
    }

    pub fn feeding(&self, source: &SourceId) -> bool {
        self.coverage.get(source) == Some(&SourceStatus::Feeding)
    }

    fn window_of(&self, rule_index: usize) -> u64 {
        self.rules[rule_index].window_ms.expect("regla validada")
    }

    fn try_emit(
        &mut self,
        rule_index: usize,
        key: &CorrKey,
        at_ms: u64,
        evidence: Vec<EvidenceRef>,
        out: &mut Vec<Candidate>,
    ) {
        let rule = self.rules[rule_index].clone();
        let cooldown = rule.cooldown_ms.expect("regla validada");
        let map_key = (rule_index, key.clone());
        if let Some(last) = self.last_emit.get(&map_key) {
            if at_ms < last.saturating_add(cooldown) {
                self.counters.cooldown_suppressed += 1;
                return;
            }
        }
        out.push(Candidate {
            rule_id: rule.id.clone(),
            emit_kind: rule.emit_kind.clone(),
            level: ObservationLevel::Deduced,
            basis: BasisRef::rule(rule.id.clone()),
            subject: key.subject.clone(),
            correlation: key.render(),
            at_ms,
            evidence,
        });
        self.counters.candidates_emitted += 1;
        if !self.last_emit.contains_key(&map_key) {
            if self.last_emit.len() >= MAX_LAST_EMIT {
                if let Some(oldest) = self.last_emit_order.pop_front() {
                    self.last_emit.remove(&oldest);
                    self.counters.keys_evicted += 1;
                }
            }
            self.last_emit_order.push_back(map_key.clone());
        }
        self.last_emit.insert(map_key, at_ms);
    }

    fn insert_pending(&mut self, rule_index: usize, key: CorrKey, pending: PendingKind) -> bool {
        let map_key = (rule_index, key);
        if self.pendings.contains_key(&map_key) {
            self.counters.trigger_duplicate += 1;
            return false;
        }
        let per_rule = self
            .pendings
            .keys()
            .filter(|(index, _)| *index == rule_index)
            .count();
        let max_pending = self.rules[rule_index].max_pending.expect("regla validada");
        if per_rule >= max_pending || self.pendings.len() >= MAX_PENDING_TOTAL {
            self.counters.pending_dropped += 1;
            return false;
        }
        self.pendings.insert(map_key, pending);
        true
    }

    /// Vence plazos a `now`: `ExpectAbsent` emite en su
    /// deadline con cobertura; `AfterWithin` caduca en
    /// silencio (sin candidato, era solo una ventana abierta).
    /// Orden determinista por (deadline, regla, clave).
    fn expire(&mut self, now: u64, out: &mut Vec<Candidate>) {
        let mut rows: Vec<(u64, usize, CorrKey, PendingKind)> = Vec::new();
        for ((rule_index, key), pending) in self.pendings.clone() {
            let window = self.window_of(rule_index);
            let (deadline, hit) = match &pending {
                PendingKind::Expect { deadline, .. } => (*deadline, *deadline <= now),
                PendingKind::After { first_at, .. } => (first_at + window, first_at + window < now),
            };
            if hit {
                rows.push((deadline, rule_index, key, pending));
            }
        }
        rows.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
        for (deadline, rule_index, key, pending) in rows {
            self.pendings.remove(&(rule_index, key.clone()));
            if let PendingKind::Expect {
                trigger_seq,
                trigger_at,
                source,
                ..
            } = pending
            {
                if self.feeding(&source) {
                    let trigger_kind =
                        role_pattern(&self.rules[rule_index].body, PatternRole::Trigger)
                            .kind
                            .clone();
                    self.try_emit(
                        rule_index,
                        &key,
                        deadline,
                        vec![EvidenceRef {
                            seq: trigger_seq,
                            kind: trigger_kind,
                            at_ms: trigger_at,
                        }],
                        out,
                    );
                } else {
                    self.counters.expired_without_coverage += 1;
                }
            }
        }
        self.prune_counts(now);
    }

    fn prune_counts(&mut self, now: u64) {
        let keys: Vec<(usize, CorrKey)> = self.counts.keys().cloned().collect();
        for map_key in keys {
            let window = self.window_of(map_key.0);
            let empty = {
                let deque = self.counts.get_mut(&map_key).expect("clave de conteo");
                while let Some((ts, _)) = deque.front() {
                    if ts + window < now {
                        deque.pop_front();
                    } else {
                        break;
                    }
                }
                deque.is_empty()
            };
            if empty {
                self.counts.remove(&map_key);
            }
        }
    }

    /// Aplica un evento: rechaza reloj regresado y `seq`
    /// repetido por fuente (contados, sin tocar estado), evalúa
    /// solo las reglas indexadas por su `kind` y después vence
    /// los plazos a su tiempo. Frontera inclusiva: lo esperado
    /// que llega exactamente en el deadline cuenta como a
    /// tiempo, porque se procesa antes de vencer.
    pub fn on_event(&mut self, event: ReflexEvent) -> Result<Vec<Candidate>, &'static str> {
        self.counters.events_seen += 1;
        if event.at_ms < self.now_ms {
            self.counters.rejected_clock += 1;
            return Err("reloj_no_monotono");
        }
        if let Some(last) = self.last_seq.get(&event.source) {
            if event.seq <= *last {
                self.counters.duplicate_seq += 1;
                return Err("seq_duplicado");
            }
        }
        self.last_seq.insert(event.source.clone(), event.seq);
        self.now_ms = event.at_ms;
        self.counters.events_applied += 1;
        let roles = self.by_kind.get(&event.kind).cloned().unwrap_or_default();
        let mut out: Vec<Candidate> = Vec::new();
        for (rule_index, role) in roles {
            let rule = self.rules[rule_index].clone();
            let window = rule.window_ms.expect("regla validada");
            if !pattern_matches(role_pattern(&rule.body, role), &event) {
                continue;
            }
            let Some(key) = correlation_key(&rule, &event) else {
                continue;
            };
            self.counters.matches += 1;
            match role {
                PatternRole::Trigger => {
                    self.insert_pending(
                        rule_index,
                        key,
                        PendingKind::Expect {
                            deadline: event.at_ms.saturating_add(window),
                            trigger_seq: event.seq,
                            trigger_at: event.at_ms,
                            source: event.source.clone(),
                        },
                    );
                }
                PatternRole::Absent => {
                    self.pendings.remove(&(rule_index, key));
                }
                PatternRole::First => {
                    self.insert_pending(
                        rule_index,
                        key,
                        PendingKind::After {
                            first_at: event.at_ms,
                            first_seq: event.seq,
                            first_kind: event.kind.clone(),
                        },
                    );
                }
                PatternRole::Then => {
                    if let Some(pending) = self.pendings.remove(&(rule_index, key.clone())) {
                        if let PendingKind::After {
                            first_at,
                            first_seq,
                            first_kind,
                        } = pending
                        {
                            if event.at_ms.saturating_sub(first_at) <= window {
                                self.try_emit(
                                    rule_index,
                                    &key,
                                    event.at_ms,
                                    vec![
                                        EvidenceRef {
                                            seq: first_seq,
                                            kind: first_kind,
                                            at_ms: first_at,
                                        },
                                        EvidenceRef {
                                            seq: event.seq,
                                            kind: event.kind.clone(),
                                            at_ms: event.at_ms,
                                        },
                                    ],
                                    &mut out,
                                );
                            }
                        }
                    }
                }
                PatternRole::Count => {
                    let map_key = (rule_index, key.clone());
                    let is_new = !self.counts.contains_key(&map_key);
                    if is_new && self.counts.len() >= MAX_COUNT_KEYS {
                        self.counters.pending_dropped += 1;
                        continue;
                    }
                    let threshold = match &rule.body {
                        RuleBody::CountWithin { threshold, .. } => *threshold,
                        _ => unreachable!("rol Count solo en CountWithin"),
                    };
                    let mut fired: Vec<EvidenceRef> = Vec::new();
                    {
                        let deque = self.counts.entry(map_key.clone()).or_default();
                        deque.push_back((event.at_ms, event.seq));
                        while let Some((ts, _)) = deque.front() {
                            if ts + window < event.at_ms {
                                deque.pop_front();
                            } else {
                                break;
                            }
                        }
                        if deque.len() >= threshold {
                            fired = deque
                                .iter()
                                .map(|(at, seq)| EvidenceRef {
                                    seq: *seq,
                                    kind: event.kind.clone(),
                                    at_ms: *at,
                                })
                                .collect();
                            deque.clear();
                        }
                    }
                    if !fired.is_empty() {
                        self.counts.remove(&map_key);
                        self.try_emit(rule_index, &key, event.at_ms, fired, &mut out);
                    }
                }
            }
        }
        self.expire(event.at_ms, &mut out);
        Ok(out)
    }

    /// Avanza el reloj sin evento (plazos que vencen en
    /// silencio, p. ej. la espera). Retroceder es error
    /// contado, nunca un rebobinado encubierto.
    pub fn advance_to(&mut self, now_ms: u64) -> Result<Vec<Candidate>, &'static str> {
        if now_ms < self.now_ms {
            self.counters.rejected_clock += 1;
            return Err("reloj_no_monotono");
        }
        self.now_ms = now_ms;
        let mut out: Vec<Candidate> = Vec::new();
        self.expire(now_ms, &mut out);
        Ok(out)
    }

    /// Avanza hasta el reloj inyectado ([`ManualClock`] en
    /// pruebas y replay).
    pub fn advance_to_clock(&mut self, clock: &dyn Clock) -> Result<Vec<Candidate>, &'static str> {
        self.advance_to(clock.now_ms())
    }
}

/// Paso de un guion grabado para [`replay`]: declaraciones de
/// cobertura, eventos y avances de reloj en el orden en que
/// ocurrieron.
#[derive(Clone, Debug, PartialEq)]
pub enum ReplayStep {
    DeclareSource(SourceId),
    SourcePresent(SourceId),
    SourceMissing(SourceId),
    Event(ReflexEvent),
    AdvanceTo(u64),
}

/// Resultado de un [`replay`]: candidatos y contadores del
/// motor que los produjo.
#[derive(Clone, Debug, PartialEq)]
pub struct ReplayOutcome {
    pub candidates: Vec<Candidate>,
    pub counters: ReflexCounters,
}

/// Replay semántico (BEG-114): pliega el guion grabado por el
/// **mismo** [`Engine`] de producción —mismos `on_event` y
/// `advance_to`, sin segunda evaluación—. Cambiar una regla
/// cambia este resultado igual que el directo.
pub fn replay(rules: Vec<Rule>, steps: &[ReplayStep]) -> Result<ReplayOutcome, &'static str> {
    let mut engine = Engine::new(rules)?;
    let mut candidates: Vec<Candidate> = Vec::new();
    for step in steps {
        match step {
            ReplayStep::DeclareSource(source) => engine.declare_source(source.clone()),
            ReplayStep::SourcePresent(source) => engine.report_source_present(source)?,
            ReplayStep::SourceMissing(source) => engine.report_source_missing(source)?,
            ReplayStep::Event(event) => {
                candidates.extend(engine.on_event(event.clone())?);
            }
            ReplayStep::AdvanceTo(now) => {
                candidates.extend(engine.advance_to(*now)?);
            }
        }
    }
    Ok(ReplayOutcome {
        candidates,
        counters: engine.counters(),
    })
}

/// Fuente de tiempo monotónico en nanosegundos para medir el
/// coste de la sesión continua por seam (BEG-145): producción
/// usa [`SystemNanoClock`]; las pruebas usan
/// [`ManualNanoClock`], cuyo paso por lectura hace la medida
/// por etapa exactamente predecible.
pub trait NanoClock {
    fn now_ns(&self) -> u64;
}

/// Reloj de nanosegundos determinista para pruebas: cada
/// lectura devuelve el valor actual y avanza `step_ns`. Con
/// paso 0 es un reloj manual puro ([`ManualNanoClock::advance`]).
#[derive(Debug)]
pub struct ManualNanoClock {
    now: Cell<u64>,
    step_ns: u64,
}

impl ManualNanoClock {
    pub fn new(start_ns: u64) -> Self {
        Self {
            now: Cell::new(start_ns),
            step_ns: 0,
        }
    }

    pub fn with_step(start_ns: u64, step_ns: u64) -> Self {
        Self {
            now: Cell::new(start_ns),
            step_ns,
        }
    }

    pub fn advance(&self, delta_ns: u64) {
        self.now.set(self.now.get() + delta_ns);
    }
}

impl NanoClock for ManualNanoClock {
    fn now_ns(&self) -> u64 {
        let value = self.now.get();
        self.now.set(value + self.step_ns);
        value
    }
}

/// Reloj de nanosegundos de pared monotónica para producción:
/// mide el coste real por etapa de la sesión.
#[derive(Debug)]
pub struct SystemNanoClock {
    start: Instant,
}

impl SystemNanoClock {
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
        }
    }
}

impl Default for SystemNanoClock {
    fn default() -> Self {
        Self::new()
    }
}

impl NanoClock for SystemNanoClock {
    fn now_ns(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_nanos()).unwrap_or(u64::MAX)
    }
}

/// Observación viva de la sesión continua (BEG-145): el mismo
/// hecho acreditado en las dos representaciones que consume
/// la sesión —[`SituationEvent`] para la situación incremental
/// y [`ReflexEvent`] para el motor—. Ambas han de nombrar la
/// misma fuente, el mismo `seq` y el mismo sujeto (la clave
/// del primero ha de ser el sujeto del segundo); si no, la
/// sesión rechaza el par antes de aplicar nada.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveObservation {
    pub situation: SituationEvent,
    pub reflex: ReflexEvent,
}

/// Candidato de Reflex atribuido a la situación vigente en el
/// momento de su emisión (BEG-145): la evidencia propia del
/// candidato (los `seq` de los eventos que lo sostienen) más
/// la revisión del almacén de situación a fecha de emisión.
/// La atribución no cambia el nivel: sigue siendo un candidato
/// deducido, nunca un hecho verificado.
#[derive(Clone, Debug, PartialEq)]
pub struct AttributedCandidate {
    pub candidate: Candidate,
    pub situation_revision: u64,
}

impl AttributedCandidate {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"candidate\":{},\"situation_revision\":{}}}",
            self.candidate.to_json(),
            self.situation_revision
        )
    }
}

/// Resultado declarado de una ingesta en sesión continua.
#[derive(Clone, Debug, PartialEq)]
pub struct IngestOutcome {
    pub situation: ApplyOutcome,
    pub candidates: Vec<AttributedCandidate>,
}

/// Contadores declarados de la sesión continua: todo par
/// rechazado o no aplicado cuenta, además de los contadores
/// propios de cada almacén ([`ReflexCounters`] y
/// `SituationCounters`, accesibles por la sesión).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionCounters {
    /// Ingestas intentadas.
    pub observations: u64,
    /// Pares incoherentes rechazados antes de aplicar nada
    /// (fuente/`seq`/sujeto distintos, identidad no verificable
    /// o reloj regresado).
    pub inconsistent: u64,
    /// Observaciones que la situación no aplicó (duplicado,
    /// tardía, conflicto o rechazo) y por tanto nunca llegaron
    /// al motor.
    pub situation_not_applied: u64,
    /// Errores del motor tras una aplicación ya hecha;
    /// inalcanzables por construcción (los prechequeos los
    /// descartan antes), contados si ocurrieran.
    pub reflex_errors: u64,
    /// Candidatos atribuidos devueltos (ingestas y avances).
    pub emitted: u64,
}

impl SessionCounters {
    pub fn to_json(self) -> String {
        format!(
            "{{\"observations\":{},\"inconsistent\":{},\"situation_not_applied\":{},\"reflex_errors\":{},\"emitted\":{}}}",
            self.observations,
            self.inconsistent,
            self.situation_not_applied,
            self.reflex_errors,
            self.emitted
        )
    }
}

/// Coste acumulado de la monitorización continua, medido por
/// el seam [`NanoClock`] y desglosado por etapa (BEG-145).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionCost {
    /// Nanosegundos de aplicación en la situación.
    pub situation_ns: u64,
    /// Nanosegundos de evaluación en el motor (ingestas
    /// alimentadas y avances de reloj).
    pub reflex_ns: u64,
    /// Ingestas que llegaron al motor (aplicadas en situación).
    pub reflex_fed: u64,
    /// Avances de reloj de sesión completados.
    pub advances: u64,
}

impl SessionCost {
    pub fn total_ns(&self) -> u64 {
        self.situation_ns + self.reflex_ns
    }

    pub fn to_json(self) -> String {
        format!(
            "{{\"situation_ns\":{},\"reflex_ns\":{},\"total_ns\":{},\"reflex_fed\":{},\"advances\":{}}}",
            self.situation_ns,
            self.reflex_ns,
            self.total_ns(),
            self.reflex_fed,
            self.advances
        )
    }
}

/// Sesión continua viva (BEG-145): posee un almacén de
/// situación incremental y un motor de Reflex y los alimenta
/// en orden —situación primero, motor después, solo con lo
/// aplicado—. Ver la cabecera del módulo para el contrato
/// completo (par coherente, cobertura única, atribución,
/// retenciones y coste por seam).
pub struct ContinuousSession {
    situation: Situation,
    engine: Engine,
    clock: Box<dyn NanoClock>,
    counters: SessionCounters,
    cost: SessionCost,
}

impl ContinuousSession {
    /// Sesión con el reloj de coste de producción
    /// ([`SystemNanoClock`]).
    pub fn new(rules: Vec<Rule>) -> Result<Self, &'static str> {
        Self::with_clock(rules, Box::new(SystemNanoClock::new()))
    }

    /// Sesión con un seam de coste inyectable.
    pub fn with_clock(rules: Vec<Rule>, clock: Box<dyn NanoClock>) -> Result<Self, &'static str> {
        Ok(Self {
            situation: Situation::new(),
            engine: Engine::new(rules)?,
            clock,
            counters: SessionCounters::default(),
            cost: SessionCost::default(),
        })
    }

    /// Declara una fuente en ambos almacenes. Si la situación
    /// la declara (`Applied`), la cobertura del motor se
    /// sincroniza desde su snapshot; declarar una ya declarada
    /// o por encima de la cota no toca el motor.
    pub fn declare_source(&mut self, source: SourceId) -> ApplyOutcome {
        let outcome = self.situation.declare_source(source);
        if matches!(outcome, ApplyOutcome::Applied { .. }) {
            self.engine.sync_coverage(&self.situation.snapshot());
        }
        outcome
    }

    /// Declara la vuelta de una fuente ausente en ambos
    /// almacenes (la cobertura del motor se sincroniza desde
    /// el snapshot de la situación). Una fuente no declarada
    /// es error declarado, sin tocar almacén alguno.
    pub fn report_source_present(
        &mut self,
        source: &SourceId,
    ) -> Result<ApplyOutcome, &'static str> {
        match self.situation.report_source_present(source) {
            ApplyOutcome::Rejected(code) => Err(code),
            outcome => {
                if matches!(outcome, ApplyOutcome::Applied { .. }) {
                    self.engine.sync_coverage(&self.situation.snapshot());
                }
                Ok(outcome)
            }
        }
    }

    /// Declara la pérdida de una fuente en ambos almacenes:
    /// la situación retira lo afirmado solo por ella y la
    /// cobertura del motor pasa a ausente desde el mismo
    /// snapshot, así que lo que venza sin cobertura no emite.
    pub fn report_source_missing(
        &mut self,
        source: &SourceId,
    ) -> Result<ApplyOutcome, &'static str> {
        match self.situation.report_source_missing(source) {
            ApplyOutcome::Rejected(code) => Err(code),
            outcome => {
                if matches!(outcome, ApplyOutcome::Applied { .. }) {
                    self.engine.sync_coverage(&self.situation.snapshot());
                }
                Ok(outcome)
            }
        }
    }

    fn attribute(&mut self, candidates: Vec<Candidate>) -> Vec<AttributedCandidate> {
        let revision = self.situation.revision();
        let attributed: Vec<AttributedCandidate> = candidates
            .into_iter()
            .map(|candidate| AttributedCandidate {
                candidate,
                situation_revision: revision,
            })
            .collect();
        self.counters.emitted += attributed.len() as u64;
        attributed
    }

    /// Ingiere una observación viva. Orden cerrado:
    /// prechequeo del par (misma fuente, mismo `seq`, sujeto =
    /// clave de la identidad de situación, reloj no regresado;
    /// el fallo no aplica nada), aplicación en la situación y,
    /// solo si aplicó, evaluación en el motor con la revisión
    /// resultante atribuida a cada candidato.
    pub fn ingest(&mut self, observation: LiveObservation) -> Result<IngestOutcome, &'static str> {
        self.counters.observations += 1;
        let (sit_source, sit_seq, identity) = match &observation.situation {
            SituationEvent::Entity(e) => (&e.source, e.seq, &e.subject),
            SituationEvent::Relation(e) => (&e.source, e.seq, &e.from_subject),
        };
        if observation.reflex.source != *sit_source {
            self.counters.inconsistent += 1;
            return Err("fuente_no_coincide");
        }
        if observation.reflex.seq != sit_seq {
            self.counters.inconsistent += 1;
            return Err("seq_no_coincide");
        }
        match SubjectKey::from_identity(identity) {
            Err(field) => {
                self.counters.inconsistent += 1;
                return Err(match field {
                    "app_name" => "identidad_no_verificable:app_name",
                    "window_id" => "identidad_no_verificable:window_id",
                    _ => "identidad_no_verificable:generation",
                });
            }
            Ok(key) if key != observation.reflex.subject => {
                self.counters.inconsistent += 1;
                return Err("sujeto_no_coincide");
            }
            Ok(_) => {}
        }
        if observation.reflex.at_ms < self.engine.now_ms() {
            self.counters.inconsistent += 1;
            return Err("reloj_no_monotono");
        }
        let t0 = self.clock.now_ns();
        let outcome = self.situation.apply(observation.situation);
        let t1 = self.clock.now_ns();
        self.cost.situation_ns += t1.saturating_sub(t0);
        if !matches!(outcome, ApplyOutcome::Applied { .. }) {
            self.counters.situation_not_applied += 1;
            return Ok(IngestOutcome {
                situation: outcome,
                candidates: Vec::new(),
            });
        }
        match self.engine.on_event(observation.reflex) {
            Err(code) => {
                self.counters.reflex_errors += 1;
                Err(code)
            }
            Ok(candidates) => {
                let t2 = self.clock.now_ns();
                self.cost.reflex_ns += t2.saturating_sub(t1);
                self.cost.reflex_fed += 1;
                let attributed = self.attribute(candidates);
                Ok(IngestOutcome {
                    situation: outcome,
                    candidates: attributed,
                })
            }
        }
    }

    /// Avanza el reloj del motor sin observación nueva (plazos
    /// que vencen en silencio): los candidatos salen atribuidos
    /// a la revisión vigente de la situación.
    pub fn advance_to(&mut self, now_ms: u64) -> Result<Vec<AttributedCandidate>, &'static str> {
        let t0 = self.clock.now_ns();
        let candidates = self.engine.advance_to(now_ms)?;
        let t1 = self.clock.now_ns();
        self.cost.reflex_ns += t1.saturating_sub(t0);
        self.cost.advances += 1;
        Ok(self.attribute(candidates))
    }

    pub fn situation_revision(&self) -> u64 {
        self.situation.revision()
    }

    pub fn situation_snapshot(&self) -> SituationSnapshot {
        self.situation.snapshot()
    }

    /// Delta de situación retenido en la ventana acotada:
    /// fuera de ella, `historia_incompleta` declarado.
    pub fn situation_delta(&self, desde: u64) -> Result<SituationDelta, DeltaError> {
        self.situation.delta(desde)
    }

    pub fn situation_counters(&self) -> SituationCounters {
        self.situation.counters()
    }

    pub fn reflex_counters(&self) -> ReflexCounters {
        self.engine.counters()
    }

    pub fn session_counters(&self) -> SessionCounters {
        self.counters
    }

    /// Coste acumulado medido por el seam de reloj.
    pub fn cost(&self) -> SessionCost {
        self.cost
    }

    pub fn now_ms(&self) -> u64 {
        self.engine.now_ms()
    }

    pub fn pending_count(&self) -> usize {
        self.engine.pending_count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::{ObservedIdentity, ProcessIdentity};
    use crate::situation::{EntityEvent, EntityId, EntityKind, Situation};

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

    fn ev(seq: u64, at_ms: u64, kind: &str, operation: &str) -> ReflexEvent {
        evf(
            seq,
            at_ms,
            kind,
            vec![("operation", Value::Str(operation.to_string()))],
        )
    }

    fn evf(seq: u64, at_ms: u64, kind: &str, fields: Vec<(&str, Value)>) -> ReflexEvent {
        ReflexEvent {
            source: feed(),
            seq,
            at_ms,
            kind: kind.to_string(),
            subject: subject(),
            fields: fields
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        }
    }

    fn new_engine() -> Engine {
        Engine::new(builtin_rules()).expect("reglas built-in válidas")
    }

    fn with_feed(mut engine: Engine) -> Engine {
        engine.declare_source(feed());
        engine
    }

    #[test]
    fn espera_emite_candidato_deducido_al_vencer() {
        let mut engine = with_feed(new_engine());
        assert!(engine
            .on_event(ev(1, 0, "operation.started", "op1"))
            .unwrap()
            .is_empty());
        assert!(engine.advance_to(1_999).unwrap().is_empty());
        let out = engine.advance_to(2_000).unwrap();
        assert_eq!(out.len(), 1, "{out:?}");
        let cand = &out[0];
        assert_eq!(cand.emit_kind, "operation_timeout");
        assert_eq!(cand.rule_id, "reflex.operation_timeout");
        assert_eq!(cand.level, ObservationLevel::Deduced);
        assert_eq!(cand.basis, BasisRef::rule("reflex.operation_timeout"));
        assert_eq!(cand.validate(), Ok(()));
        assert_eq!(cand.evidence.len(), 1);
        assert_eq!(cand.evidence[0].seq, 1);
        assert_eq!(cand.evidence[0].kind, "operation.started");
        assert!(cand.correlation.contains("s:op1"), "{}", cand.correlation);
        let entry = cand.as_entry("operation_timeout");
        assert_eq!(entry.classification_str(), "deduced");
        assert_eq!(entry.validate(), Ok(()));
        let json = cand.to_json();
        assert!(json.contains("\"level\":\"deduced\""), "{json}");
        assert!(!json.contains("\"level\":\"verified\""), "{json}");
        assert!(
            json.contains("\"schema\":\"begira-reflex-candidate\""),
            "{json}"
        );
        assert_eq!(engine.counters().candidates_emitted, 1);
    }

    #[test]
    fn cumplido_en_ventana_o_en_deadline_no_emite() {
        let mut engine = with_feed(new_engine());
        engine
            .on_event(ev(1, 0, "operation.started", "op1"))
            .unwrap();
        engine
            .on_event(ev(2, 2_000, "operation.completed", "op1"))
            .unwrap();
        engine
            .on_event(ev(3, 2_100, "operation.started", "op2"))
            .unwrap();
        engine
            .on_event(ev(4, 3_000, "operation.completed", "op2"))
            .unwrap();
        assert!(engine.advance_to(10_000).unwrap().is_empty());
        assert_eq!(engine.counters().candidates_emitted, 0);
    }

    #[test]
    fn sin_cobertura_al_expirar_no_emite() {
        let mut engine = with_feed(new_engine());
        engine
            .on_event(ev(1, 0, "operation.started", "op1"))
            .unwrap();
        engine.report_source_missing(&feed()).unwrap();
        assert!(engine.advance_to(3_000).unwrap().is_empty());
        assert_eq!(engine.counters().expired_without_coverage, 1);
        assert_eq!(engine.counters().candidates_emitted, 0);
    }

    #[test]
    fn correlacion_no_mezcla_operaciones() {
        let mut engine = with_feed(new_engine());
        engine
            .on_event(ev(1, 0, "operation.started", "op1"))
            .unwrap();
        engine
            .on_event(ev(2, 100, "operation.completed", "op2"))
            .unwrap();
        let out = engine.advance_to(2_000).unwrap();
        assert_eq!(out.len(), 1);
        assert!(
            out[0].correlation.contains("s:op1"),
            "{}",
            out[0].correlation
        );
    }

    #[test]
    fn error_oculto_solo_si_no_surgido_y_cierre_ok() {
        let mut engine = with_feed(new_engine());
        engine
            .on_event(evf(
                1,
                0,
                "operation.error",
                vec![
                    ("operation", Value::Str("op1".into())),
                    ("surfaced", Value::Bool(false)),
                ],
            ))
            .unwrap();
        let out = engine
            .on_event(evf(
                2,
                1_000,
                "operation.completed",
                vec![
                    ("operation", Value::Str("op1".into())),
                    ("outcome", Value::Str("ok".into())),
                ],
            ))
            .unwrap();
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].emit_kind, "hidden_error");
        assert_eq!(out[0].evidence.len(), 2);
        assert_eq!(out[0].evidence[0].kind, "operation.error");

        // Si el error surgió (surfaced=true), el filtro no casa.
        let mut engine = with_feed(new_engine());
        engine
            .on_event(evf(
                1,
                0,
                "operation.error",
                vec![
                    ("operation", Value::Str("op1".into())),
                    ("surfaced", Value::Bool(true)),
                ],
            ))
            .unwrap();
        let out = engine
            .on_event(evf(
                2,
                1_000,
                "operation.completed",
                vec![
                    ("operation", Value::Str("op1".into())),
                    ("outcome", Value::Str("ok".into())),
                ],
            ))
            .unwrap();
        assert!(out.is_empty());

        // Cierre que no es ok tampoco casa la segunda pata.
        let mut engine = with_feed(new_engine());
        engine
            .on_event(evf(
                1,
                0,
                "operation.error",
                vec![
                    ("operation", Value::Str("op1".into())),
                    ("surfaced", Value::Bool(false)),
                ],
            ))
            .unwrap();
        let out = engine
            .on_event(evf(
                2,
                1_000,
                "operation.completed",
                vec![
                    ("operation", Value::Str("op1".into())),
                    ("outcome", Value::Str("error".into())),
                ],
            ))
            .unwrap();
        assert!(out.is_empty());
        assert_eq!(engine.counters().candidates_emitted, 0);
    }

    #[test]
    fn repeticion_emite_al_umbral_dentro_de_ventana() {
        let mut engine = with_feed(new_engine());
        engine
            .on_event(ev(1, 0, "operation.failed", "op1"))
            .unwrap();
        assert!(engine
            .on_event(ev(2, 1_000, "operation.failed", "op1"))
            .unwrap()
            .is_empty());
        let out = engine
            .on_event(ev(3, 2_000, "operation.failed", "op1"))
            .unwrap();
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].emit_kind, "repeated_failure");
        assert_eq!(out[0].evidence.len(), 3);

        // Espaciados más allá de la ventana nunca alcanzan el umbral.
        let mut engine = with_feed(new_engine());
        engine
            .on_event(ev(1, 0, "operation.failed", "op1"))
            .unwrap();
        engine
            .on_event(ev(2, 40_000, "operation.failed", "op1"))
            .unwrap();
        assert!(engine
            .on_event(ev(3, 80_000, "operation.failed", "op1"))
            .unwrap()
            .is_empty());
        assert_eq!(engine.counters().candidates_emitted, 0);
    }

    #[test]
    fn cooldown_suprime_y_permite_tras_vencer() {
        let mut rules = builtin_rules();
        rules[0].window_ms = Some(1_000);
        rules[0].cooldown_ms = Some(10_000);
        let mut engine = with_feed(Engine::new(rules).unwrap());
        engine
            .on_event(ev(1, 0, "operation.started", "op1"))
            .unwrap();
        assert_eq!(engine.advance_to(1_000).unwrap().len(), 1);
        engine
            .on_event(ev(2, 1_500, "operation.started", "op1"))
            .unwrap();
        assert!(engine.advance_to(2_500).unwrap().is_empty());
        assert_eq!(engine.counters().cooldown_suppressed, 1);
        engine
            .on_event(ev(3, 12_000, "operation.started", "op1"))
            .unwrap();
        assert_eq!(engine.advance_to(13_000).unwrap().len(), 1);
        assert_eq!(engine.counters().candidates_emitted, 2);
    }

    #[test]
    fn validacion_rechaza_sin_limites_y_tipos() {
        assert_eq!(validate_rules(&builtin_rules()), Ok(()));
        let base = builtin_rules()[0].clone();

        let mut rule = base.clone();
        rule.window_ms = None;
        assert_eq!(validate_rules(&[rule]), Err("sin_ventana"));

        let mut rule = base.clone();
        rule.cooldown_ms = None;
        assert_eq!(validate_rules(&[rule]), Err("sin_cooldown"));

        let mut rule = base.clone();
        rule.max_pending = None;
        assert_eq!(validate_rules(&[rule]), Err("sin_cota_pendientes"));

        let mut rule = base.clone();
        rule.window_ms = Some(0);
        assert_eq!(validate_rules(&[rule]), Err("ventana_fuera_de_rango"));

        let mut rule = base.clone();
        rule.id = "reflex.inventada".to_string();
        assert_eq!(validate_rules(&[rule]), Err("base_no_registrada"));

        assert_eq!(
            validate_rules(&[base.clone(), base.clone()]),
            Err("regla_duplicada")
        );

        let mut rule = builtin_rules()[2].clone();
        if let RuleBody::CountWithin { threshold, .. } = &mut rule.body {
            *threshold = 1;
        }
        assert_eq!(validate_rules(&[rule]), Err("umbral_invalido"));

        // Ordenar un booleano y contener un entero son tipos incompatibles.
        let mut rule = builtin_rules()[1].clone();
        if let RuleBody::AfterWithin { first, .. } = &mut rule.body {
            first.filters[0].op = FilterOp::Gt;
        }
        assert_eq!(validate_rules(&[rule]), Err("tipo_filtro_incompatible"));

        let mut rule = builtin_rules()[1].clone();
        if let RuleBody::AfterWithin { first, .. } = &mut rule.body {
            first.filters[0].op = FilterOp::Contains;
            first.filters[0].value = Value::Int(3);
        }
        assert_eq!(validate_rules(&[rule]), Err("tipo_filtro_incompatible"));

        let mut rule = base;
        rule.window_ms = None;
        assert_eq!(Engine::new(vec![rule]).unwrap_err(), "sin_ventana");
    }

    #[test]
    fn reloj_regresado_y_seq_duplicado_se_rechazan() {
        let mut engine = with_feed(new_engine());
        engine
            .on_event(ev(1, 100, "operation.started", "op1"))
            .unwrap();
        assert_eq!(
            engine.on_event(ev(2, 50, "operation.started", "op2")),
            Err("reloj_no_monotono")
        );
        assert_eq!(
            engine.on_event(ev(1, 100, "operation.started", "op2")),
            Err("seq_duplicado")
        );
        assert_eq!(engine.counters().rejected_clock, 1);
        assert_eq!(engine.counters().duplicate_seq, 1);
        // El pendiente original sigue ahí: el rechazo no lo tocó.
        assert_eq!(engine.pending_count(), 1);
    }

    #[test]
    fn indice_por_kind_y_cota_de_pendientes() {
        let engine = with_feed(new_engine());
        assert_eq!(engine.indexed_rules_for("operation.started"), vec![0]);
        assert_eq!(engine.indexed_rules_for("operation.failed"), vec![2]);
        assert!(engine.indexed_rules_for("kind.que.no.existe").is_empty());

        let mut engine = with_feed(new_engine());
        engine
            .on_event(ev(1, 0, "kind.que.no.existe", "op1"))
            .unwrap();
        assert_eq!(engine.pending_count(), 0);
        assert_eq!(engine.counters().matches, 0);
        assert_eq!(engine.counters().events_applied, 1);

        let mut rules = builtin_rules();
        rules[0].max_pending = Some(1);
        let mut engine = with_feed(Engine::new(rules).unwrap());
        engine
            .on_event(ev(1, 0, "operation.started", "op1"))
            .unwrap();
        engine
            .on_event(ev(2, 10, "operation.started", "op2"))
            .unwrap();
        assert_eq!(engine.counters().pending_dropped, 1);
        assert_eq!(engine.pending_count(), 1);
        let out = engine.advance_to(2_000).unwrap();
        assert_eq!(out.len(), 1);
        assert!(out[0].correlation.contains("s:op1"));
    }

    #[test]
    fn reloj_inyectable_dispara_el_plazo() {
        let clock = ManualClock::new(0);
        let mut engine = with_feed(new_engine());
        engine
            .on_event(ev(1, 0, "operation.started", "op1"))
            .unwrap();
        clock.advance(2_500);
        let out = engine.advance_to_clock(&clock).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].at_ms, 2_000);
    }

    #[test]
    fn cobertura_sincronizada_desde_situacion() {
        let mut situation = Situation::new();
        situation.declare_source(feed());
        let mut engine = new_engine();
        engine.sync_coverage(&situation.snapshot());
        assert!(engine.feeding(&feed()));
        situation.report_source_missing(&feed());
        engine.sync_coverage(&situation.snapshot());
        assert!(!engine.feeding(&feed()));
        engine
            .on_event(ev(1, 0, "operation.started", "op1"))
            .unwrap();
        assert!(engine.advance_to(3_000).unwrap().is_empty());
        assert_eq!(engine.counters().expired_without_coverage, 1);
    }

    #[test]
    fn replay_usa_la_misma_evaluacion_de_produccion() {
        let steps = vec![
            ReplayStep::DeclareSource(feed()),
            ReplayStep::Event(ev(1, 0, "operation.started", "op1")),
            ReplayStep::Event(evf(
                2,
                100,
                "operation.error",
                vec![
                    ("operation", Value::Str("op1".into())),
                    ("surfaced", Value::Bool(false)),
                ],
            )),
            ReplayStep::Event(evf(
                3,
                200,
                "operation.completed",
                vec![
                    ("operation", Value::Str("op1".into())),
                    ("outcome", Value::Str("ok".into())),
                ],
            )),
            ReplayStep::Event(ev(4, 300, "operation.started", "op2")),
            ReplayStep::AdvanceTo(3_000),
            ReplayStep::Event(ev(5, 3_100, "operation.failed", "op3")),
            ReplayStep::Event(ev(6, 3_200, "operation.failed", "op3")),
            ReplayStep::Event(ev(7, 3_300, "operation.failed", "op3")),
        ];
        let replayed = replay(builtin_rules(), &steps).expect("replay");

        // Directo: el mismo Engine, el mismo orden, sin copia.
        let mut live = new_engine();
        let mut direct: Vec<Candidate> = Vec::new();
        for step in &steps {
            match step {
                ReplayStep::DeclareSource(s) => live.declare_source(s.clone()),
                ReplayStep::SourcePresent(s) => live.report_source_present(s).unwrap(),
                ReplayStep::SourceMissing(s) => live.report_source_missing(s).unwrap(),
                ReplayStep::Event(e) => direct.extend(live.on_event(e.clone()).unwrap()),
                ReplayStep::AdvanceTo(t) => direct.extend(live.advance_to(*t).unwrap()),
            }
        }
        assert_eq!(replayed.candidates, direct);
        assert_eq!(replayed.counters, live.counters());
        let kinds: Vec<&str> = replayed
            .candidates
            .iter()
            .map(|c| c.emit_kind.as_str())
            .collect();
        assert_eq!(
            kinds,
            ["hidden_error", "operation_timeout", "repeated_failure"]
        );

        // Mutar la regla muta el replay: no hay veredicto guardado.
        let mut mutated = builtin_rules();
        mutated[0].window_ms = Some(1_000);
        let traced = vec![
            ReplayStep::DeclareSource(feed()),
            ReplayStep::Event(ev(1, 0, "operation.started", "op1")),
            ReplayStep::AdvanceTo(1_500),
        ];
        assert!(replay(builtin_rules(), &traced)
            .unwrap()
            .candidates
            .is_empty());
        assert_eq!(replay(mutated, &traced).unwrap().candidates.len(), 1);
    }

    // --- Sesión continua (BEG-145) ---

    fn live_identity() -> ObservedIdentity {
        ObservedIdentity::new(
            Some("app".to_string()),
            Some("w1".to_string()),
            ProcessIdentity {
                pid: 7,
                start_ticks: Some(1),
                scope: Some("/user.slice".to_string()),
                uid: Some(1000),
                cwd: Some(std::path::PathBuf::from("/work/app")),
                exe: Some(std::path::PathBuf::from("/usr/bin/app")),
            },
        )
    }

    fn live(
        seq: u64,
        at_ms: u64,
        revision: u64,
        entity_id: &str,
        kind: &str,
        fields: Vec<(&str, Value)>,
    ) -> LiveObservation {
        LiveObservation {
            situation: SituationEvent::Entity(EntityEvent {
                source: feed(),
                seq,
                subject: live_identity(),
                kind: EntityKind::new("operation").unwrap(),
                id: EntityId::new(entity_id).unwrap(),
                revision,
                level: ObservationLevel::Observed,
                basis: BasisRef::source("situation.feed"),
            }),
            reflex: evf(seq, at_ms, kind, fields),
        }
    }

    fn new_session() -> ContinuousSession {
        let mut session =
            ContinuousSession::with_clock(builtin_rules(), Box::new(ManualNanoClock::new(0)))
                .expect("sesión continua");
        assert!(matches!(
            session.declare_source(feed()),
            ApplyOutcome::Applied { .. }
        ));
        session
    }

    #[test]
    fn sesion_continua_detecta_con_evidencia_y_revision() {
        // AC1: en una sesión viva, las tres reglas built-in
        // detectan sobre la situación incremental y cada
        // candidato sale atribuido a su evidencia y a la
        // revisión de la situación en su emisión.
        let mut session = new_session();
        let mut all: Vec<AttributedCandidate> = Vec::new();
        let op = |name: &str| vec![("operation", Value::Str(name.to_string()))];

        // op1 termina a tiempo: sin detección.
        let out = session
            .ingest(live(1, 0, 1, "op1", "operation.started", op("op1")))
            .unwrap();
        assert!(matches!(out.situation, ApplyOutcome::Applied { .. }));
        assert!(out.candidates.is_empty());
        let out = session
            .ingest(live(2, 100, 2, "op1", "operation.completed", op("op1")))
            .unwrap();
        assert!(out.candidates.is_empty());

        // op2 no termina: al vencer el plazo emite, atribuido a
        // la revisión vigente (declarar + 3 aplicaciones = 4).
        let out = session
            .ingest(live(3, 200, 3, "op2", "operation.started", op("op2")))
            .unwrap();
        assert!(out.candidates.is_empty());
        let out = session.advance_to(2_200).unwrap();
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].candidate.emit_kind, "operation_timeout");
        assert_eq!(out[0].candidate.evidence.len(), 1);
        assert_eq!(out[0].candidate.evidence[0].seq, 3);
        assert_eq!(out[0].candidate.evidence[0].kind, "operation.started");
        assert_eq!(out[0].situation_revision, 4);
        assert_eq!(out[0].situation_revision, session.situation_revision());
        all.extend(out);

        // op3: error no surgido y cierre ok en la misma ingesta.
        session
            .ingest(live(
                4,
                2_300,
                4,
                "op3",
                "operation.error",
                vec![
                    ("operation", Value::Str("op3".to_string())),
                    ("surfaced", Value::Bool(false)),
                ],
            ))
            .unwrap();
        let out = session
            .ingest(live(
                5,
                2_400,
                5,
                "op3",
                "operation.completed",
                vec![
                    ("operation", Value::Str("op3".to_string())),
                    ("outcome", Value::Str("ok".to_string())),
                ],
            ))
            .unwrap();
        assert_eq!(out.situation, ApplyOutcome::Applied { revision: 6 });
        assert_eq!(out.candidates.len(), 1, "{out:?}");
        assert_eq!(out.candidates[0].candidate.emit_kind, "hidden_error");
        assert_eq!(out.candidates[0].situation_revision, 6);
        let seqs: Vec<u64> = out.candidates[0]
            .candidate
            .evidence
            .iter()
            .map(|e| e.seq)
            .collect();
        assert_eq!(seqs, vec![4, 5]);
        all.extend(out.candidates);

        // op4: tres fallos correlacionados emiten al umbral.
        for (seq, at, rev) in [(6u64, 2_500u64, 6u64), (7, 2_600, 7), (8, 2_700, 8)] {
            let out = session
                .ingest(live(seq, at, rev, "op4", "operation.failed", op("op4")))
                .unwrap();
            if seq < 8 {
                assert!(out.candidates.is_empty());
            } else {
                assert_eq!(out.candidates.len(), 1, "{out:?}");
                assert_eq!(out.candidates[0].candidate.emit_kind, "repeated_failure");
                let seqs: Vec<u64> = out.candidates[0]
                    .candidate
                    .evidence
                    .iter()
                    .map(|e| e.seq)
                    .collect();
                assert_eq!(seqs, vec![6, 7, 8]);
                all.extend(out.candidates);
            }
        }

        // op5: la fuente se pierde antes del plazo. La situación
        // retira lo afirmado por ella y, sin cobertura, el plazo
        // vence sin candidato (contado, jamás fabricado).
        session
            .ingest(live(9, 2_800, 9, "op5", "operation.started", op("op5")))
            .unwrap();
        assert!(matches!(
            session.report_source_missing(&feed()),
            Ok(ApplyOutcome::Applied { .. })
        ));
        let snap = session.situation_snapshot();
        assert!(snap.entities.is_empty(), "{snap:?}");
        assert_eq!(snap.source(&feed()).unwrap().status, SourceStatus::Missing);
        assert!(session.advance_to(4_800).unwrap().is_empty());
        assert_eq!(session.reflex_counters().expired_without_coverage, 1);

        // La fuente vuelve y la misma espera, re-afirmada con
        // revisión mayor, sí emite al vencer (con cobertura).
        assert!(matches!(
            session.report_source_present(&feed()),
            Ok(ApplyOutcome::Applied { .. })
        ));
        session
            .ingest(live(10, 4_900, 10, "op5", "operation.started", op("op5")))
            .unwrap();
        let out = session.advance_to(6_900).unwrap();
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].candidate.emit_kind, "operation_timeout");
        assert_eq!(out[0].candidate.evidence[0].seq, 10);
        all.extend(out);

        // Toda detección: deducida con base de regla, evidencia
        // presente y revisiones de atribución monótonas.
        assert_eq!(all.len(), 4);
        let mut last_revision = 0;
        for attributed in &all {
            let cand = &attributed.candidate;
            assert_eq!(cand.validate(), Ok(()));
            assert_eq!(cand.level, ObservationLevel::Deduced);
            assert!(!cand.evidence.is_empty());
            assert!(attributed.situation_revision >= last_revision);
            last_revision = attributed.situation_revision;
            assert!(attributed.to_json().contains("\"situation_revision\""));
        }
        let counters = session.session_counters();
        assert_eq!(counters.observations, 10);
        assert_eq!(counters.inconsistent, 0);
        assert_eq!(counters.situation_not_applied, 0);
        assert_eq!(counters.reflex_errors, 0);
        assert_eq!(counters.emitted, 4);
        assert_eq!(session.reflex_counters().candidates_emitted, 4);
    }

    #[test]
    fn sesion_rechaza_pares_incoherentes_y_no_aplicados() {
        // El par incoherente se rechaza antes de aplicar nada;
        // lo que la situación no aplica nunca llega al motor.
        let mut session = new_session();
        let base_revision = session.situation_revision();
        assert_eq!(base_revision, 1);

        let mut bad = live(
            1,
            0,
            1,
            "op1",
            "operation.started",
            vec![("operation", Value::Str("op1".into()))],
        );
        bad.reflex.seq = 99;
        assert_eq!(session.ingest(bad), Err("seq_no_coincide"));

        let mut bad = live(
            1,
            0,
            1,
            "op1",
            "operation.started",
            vec![("operation", Value::Str("op1".into()))],
        );
        bad.reflex.subject.pid = 8;
        assert_eq!(session.ingest(bad), Err("sujeto_no_coincide"));

        let mut bad = live(
            1,
            0,
            1,
            "op1",
            "operation.started",
            vec![("operation", Value::Str("op1".into()))],
        );
        bad.reflex.source = SourceId::new("otra").unwrap();
        assert_eq!(session.ingest(bad), Err("fuente_no_coincide"));

        // Nada se aplicó en ningún almacén.
        assert_eq!(session.situation_revision(), base_revision);
        assert_eq!(session.reflex_counters().events_seen, 0);
        assert_eq!(session.session_counters().inconsistent, 3);

        let started = live(
            1,
            0,
            1,
            "op1",
            "operation.started",
            vec![("operation", Value::Str("op1".into()))],
        );
        let out = session.ingest(started.clone()).unwrap();
        assert!(matches!(out.situation, ApplyOutcome::Applied { .. }));
        assert_eq!(session.reflex_counters().events_applied, 1);

        // Reentrega exacta: duplicado en situación, el motor ni
        // la ve (sin doble conteo de `seq` en Reflex).
        let out = session.ingest(started).unwrap();
        assert_eq!(out.situation, ApplyOutcome::Duplicate);
        assert!(out.candidates.is_empty());
        assert_eq!(session.reflex_counters().events_applied, 1);

        session
            .ingest(live(
                2,
                100,
                2,
                "op1",
                "operation.completed",
                vec![("operation", Value::Str("op1".into()))],
            ))
            .unwrap();
        // Revisión tardía del sujeto con `seq` fresco: tampoco
        // llega al motor.
        let out = session
            .ingest(live(
                3,
                200,
                1,
                "op1",
                "operation.failed",
                vec![("operation", Value::Str("op1".into()))],
            ))
            .unwrap();
        assert_eq!(out.situation, ApplyOutcome::StaleRevision);
        assert_eq!(session.reflex_counters().events_applied, 2);

        // Reloj regresado tras un avance: el prechequeo lo
        // rechaza antes de aplicar en situación.
        session.advance_to(10_000).unwrap();
        let revision_before = session.situation_revision();
        assert_eq!(
            session.ingest(live(
                4,
                5,
                3,
                "op1",
                "operation.started",
                vec![("operation", Value::Str("op1".into()))],
            )),
            Err("reloj_no_monotono")
        );
        assert_eq!(session.situation_revision(), revision_before);

        let counters = session.session_counters();
        assert_eq!(counters.observations, 8);
        assert_eq!(counters.inconsistent, 4);
        assert_eq!(counters.situation_not_applied, 2);
        assert_eq!(counters.reflex_errors, 0);
        assert_eq!(counters.emitted, 0);
    }

    #[test]
    fn sesion_prolongada_respeta_retenciones_y_declara_desartes() {
        // AC2: 800 observaciones seguidas ejercitan las cotas
        // vigentes de ambos almacenes; cada descarte queda
        // contado y el delta fuera de ventana se declara.
        let mut session = new_session();

        // Fase 1: 200 esperas en el mismo instante; la cota por
        // regla de la espera es 128 pendientes.
        for i in 1..=200u64 {
            let name = format!("op-{i:03}");
            let out = session
                .ingest(live(
                    i,
                    0,
                    i,
                    &name,
                    "operation.started",
                    vec![("operation", Value::Str(name.clone()))],
                ))
                .unwrap();
            assert!(matches!(out.situation, ApplyOutcome::Applied { .. }));
        }
        assert_eq!(session.pending_count(), 128);
        assert_eq!(session.reflex_counters().pending_dropped, 72);

        // Al vencer con cobertura emiten los 128 retenidos; los
        // 72 descartados no emiten jamás y su descarte ya contó.
        let out = session.advance_to(2_000).unwrap();
        assert_eq!(out.len(), 128);
        assert!(out
            .iter()
            .all(|a| a.candidate.emit_kind == "operation_timeout"));
        assert!(out
            .iter()
            .all(|a| a.situation_revision == session.situation_revision()));
        assert_eq!(session.pending_count(), 0);

        // Fase 2: 600 fallos correlacionados. La regla emite al
        // primer umbral y el cooldown suprime el resto (199).
        for j in 0..600u64 {
            let seq = 201 + j;
            let out = session
                .ingest(live(
                    seq,
                    2_000 + j,
                    seq,
                    "current",
                    "operation.failed",
                    vec![("operation", Value::Str("bulk".into()))],
                ))
                .unwrap();
            assert!(
                matches!(out.situation, ApplyOutcome::Applied { .. }),
                "{out:?}"
            );
        }
        assert_eq!(session.reflex_counters().cooldown_suppressed, 199);
        assert_eq!(session.reflex_counters().candidates_emitted, 129);

        // Situación: 1 cambio de declaración + 2 por aplicación
        // (800) = 1601 cambios; la ventana retiene 1024 y
        // `dropped_changes` declara los 577 rotados. El cambio
        // 577 de la cronología lleva la revisión 289.
        assert_eq!(session.situation_counters().dropped_changes, 577);
        assert_eq!(
            session.situation_delta(0),
            Err(DeltaError::HistoryIncomplete {
                earliest_available: 289
            })
        );
        assert!(session.situation_delta(289).is_ok());
        let snap = session.situation_snapshot();
        assert_eq!(snap.entities.len(), 201);
        assert_eq!(snap.revision, session.situation_revision());

        let counters = session.session_counters();
        assert_eq!(counters.observations, 800);
        assert_eq!(counters.inconsistent, 0);
        assert_eq!(counters.situation_not_applied, 0);
        assert_eq!(counters.emitted, 129);
        assert_eq!(session.pending_count(), 0);
    }

    #[test]
    fn coste_de_sesion_medido_por_seam() {
        // AC3: el seam determinista atribuye el coste por etapa
        // de forma exacta; el reloj de producción mide de verdad.
        let mut session = ContinuousSession::with_clock(
            builtin_rules(),
            Box::new(ManualNanoClock::with_step(0, 100)),
        )
        .expect("sesión con seam");
        session.declare_source(feed());
        let op = |name: &str| vec![("operation", Value::Str(name.to_string()))];
        session
            .ingest(live(1, 0, 1, "op1", "operation.started", op("op1")))
            .unwrap();
        session
            .ingest(live(2, 100, 2, "op1", "operation.completed", op("op1")))
            .unwrap();
        for (seq, at, rev) in [(3u64, 200u64, 3u64), (4, 300, 4), (5, 400, 5)] {
            session
                .ingest(live(seq, at, rev, "op2", "operation.failed", op("op2")))
                .unwrap();
        }
        // 5 ingestas alimentadas: 100 ns por etapa y lectura.
        let cost = session.cost();
        assert_eq!(cost.situation_ns, 500);
        assert_eq!(cost.reflex_ns, 500);
        assert_eq!(cost.total_ns(), 1_000);
        assert_eq!(cost.reflex_fed, 5);
        assert_eq!(cost.advances, 0);
        assert!(cost.to_json().contains("\"total_ns\":1000"));

        session.advance_to(10_000).unwrap();
        let cost = session.cost();
        assert_eq!(cost.reflex_ns, 600);
        assert_eq!(cost.advances, 1);

        // El reloj de producción es monotónico y la sesión por
        // defecto acumula coste real > 0 al alimentarse.
        let clock = SystemNanoClock::new();
        let first = clock.now_ns();
        assert!(clock.now_ns() >= first);
        let mut session = ContinuousSession::new(builtin_rules()).expect("sesión");
        session.declare_source(feed());
        for i in 1..=20u64 {
            let name = format!("op-{i:02}");
            session
                .ingest(live(
                    i,
                    0,
                    i,
                    &name,
                    "operation.started",
                    vec![("operation", Value::Str(name.clone()))],
                ))
                .unwrap();
        }
        let cost = session.cost();
        assert_eq!(cost.reflex_fed, 20);
        assert!(cost.total_ns() > 0, "{cost:?}");
        assert_eq!(cost.total_ns(), cost.situation_ns + cost.reflex_ns);
    }
}
