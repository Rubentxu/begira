//! Escalado de incertidumbre a System 2 con contexto minimo
//! (BEG-129): cuando la via determinista (Reflex BEG-126 mas
//! el `DecisionProvider` local de BEG-127) no resuelve un
//! caso, se escala UNA vez a un agente ACP (System 2) llevando
//! solo la capsula minima referenciada (BEG-124, resumenes con
//! nivel y base), con presupuesto acotado y contado de
//! llamadas y bytes, deduplicacion del caso, cancelacion
//! (`session/cancel` de ACP, sin abrir turno nuevo) y
//! caducidad por revision + TTL como en BEG-127.
//!
//! Que es: un ledger en memoria ([`EscalationLedger`]) por
//! encima de [`crate::decision::evaluate`]. La ruta se decide
//! con el informe local y la clasificacion declarada del
//! caso (BEG-139, [`EscalationCase::classifications`]): cada
//! pregunta es obligatoria ([`QuestionObligation::Mandatory`])
//! o complementaria ([`QuestionObligation::Complementary`]),
//! con cobertura exacta del lote y al menos una obligatoria
//! (`clasificacion_invalida` si no). El caso solo esta
//! resuelto sin LLM ([`Route::LocalResolved`]) si TODAS las
//! obligatorias tienen candidato en el informe local; una
//! respuesta parcial (alguna aplicada y alguna obligatoria
//! sin contestar) NO es un caso resuelto: escala solo las
//! obligatorias pendientes (contada en
//! `partial_local`). Antes de BEG-139 bastaba
//! `answers_applied > 0` y una parcial se declaraba cerrada.
//! Escalar de mas no es
//! posible por construccion: la huella del caso (sesion,
//! revision esperada, preguntas y referencias de capsula con
//! nivel+base) se registra al empezar y cualquier repeticion
//! del mismo caso —resuelto, preservado o cancelado— se
//! deduplica sin nueva llamada. Una revision nueva es un
//! caso nuevo, y el presupuesto total de llamadas/bytes y el
//! tope de casos rastreados (expulsion FIFO de terminales,
//! contada) acotan el conjunto.
//!
//! Lo que se escala es solo la incertidumbre material
//! pendiente (BEG-139): las preguntas obligatorias sin
//! respuesta segun el informe local (o todas las
//! obligatorias en un `begin` directo, que no conoce el
//! informe local); las complementarias nunca se escalan por
//! defecto y una obligatoria ya contestada tampoco vuelve
//! a preguntarse. El lote rastreado, el prompt y los bytes
//! contados son ese subconjunto acotado, declarado en
//! [`PendingEscalation::question_ids`] y en el contador
//! `escalated_questions`. La capsula minima escalada son
//! los resumenes (`summary_json`) de los items referenciados
//! por esas preguntas, contrastados contra la capsula
//! recibida (la referencia ha de resolver con el mismo nivel
//! y la misma base declarados; si no, no se escala nada y la
//! incertidumbre se conserva declarada). El detalle ampliable
//! y los items no referenciados nunca entran en el prompt
//! (renderizado puro en `acp::render_escalation_prompt`,
//! reutilizado por el doble y por un futuro adaptador real).
//! Los bytes contados son esos resumenes; los declarados en
//! cabecera del prompt no se cobran aparte.
//!
//! Modelo de transporte: sincrono y tipado. `begin` prepara
//! el prompt y reserva presupuesto; `complete` envia una
//! unica llamada al agente y aplica la respuesta con
//! `evaluate` (identidad, revision calculada, plazo y TTL:
//! los mismos descartes contados de BEG-127, agregados en
//! `System2Counters::decision`). Una respuesta que llega tras
//! cancelar o tras resolver —[`EscalationLedger::apply_late`]—
//! se pasa por el mismo `evaluate` solo para contar el
//! descarte: nunca muta el estado vigente ni sus candidatos.
//! Cancelar antes de completar libera la reserva y no
//! consume llamada ni bytes (ningun turno nuevo se inicia,
//! como en ACP); la notificacion devuelta por `cancel` es el
//! sobre `session/cancel` compartido con el turno ACP.
//!
//! Contrato cambiado en BEG-139 (consumidores
//! estrictos de este modulo): `route` ya no lee solo el
//! informe, sino `route(case, report)`; `EscalationCase`
//! exige `classifications`; `PendingEscalation` declara
//! `question_ids`; `System2Counters::to_json` gana las
//! claves `partial_local` y `escalated_questions`. La
//! misma regla de cobertura gobierna `complete`: System 2
//! solo resuelve si contesta TODAS las preguntas escaladas;
//! una respuesta parcial de System 2 se cuenta en
//! `decision.answers_applied` pero no se promueve a
//! candidato y el caso queda `Preserved`. El desenlace
//! `Resolved` de `maybe_escalate` lleva solo los candidatos
//! del escalado acotado; los ya aplicados en local viven en
//! el informe local del llamante. La materialidad la
//! declara quien construye el caso: este modulo no la
//! infiere de la regla ni de la clase de pregunta (una
//! `locate`, por ejemplo, puede ser obligatoria o
//! complementaria segun su clasificacion).
//!
//! Sin agente configurado no hay llamada posible: el caso
//! queda `Preserved(AgentAbsent)` con su incertidumbre
//! declarada, candidatos vacios y `answered:false` en su
//! JSON. Jamas se presenta la ausencia de respuesta como
//! respuesta, y la deduplicacion impide reintentar en bucle
//! contra un agente ausente. La abstencion del propio
//! System 2 conserva la incertidumbre igual
//! (`Preserved(System2Abstained)`).
//!
//! La autoridad humana del turno (BEG-022, `turn.rs`) no se
//! toca: este modulo no recibe ni concede turno alguno, no
//! envia teclas y declara `turn_touched:false` en cada
//! desenlace. Un candidato aplicado de System 2 es un
//! candidato `deduced` de BEG-127 (`verified:false`,
//! `permission:false`), nunca un hecho verificado ni un
//! permiso de actuacion.
//!
//! El unico agente de esta tarea es un doble ACP fiel y
//! etiquetado ([`ScriptedSystem2Agent`], proveedor
//! `system2-acp-double`): guion por pregunta, latencia,
//! revision calculada y TTL configurables, con las llamadas
//! y los prompts vistos registrados. Ninguna llamada real a
//! un LLM: un adaptador ACP real ocuparia el mismo trait
//! ([`System2Agent`]) sin cambiar el ledger.

#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet};

use crate::capsule::{Capsule, CapsuleItem};
use crate::decision::{
    evaluate, BatchOutcome, DecisionBatch, DecisionCandidate, DecisionCounters, DecisionProvider,
    DecisionQuestion, EvaluationReport, ScriptedAnswer,
};
use crate::evidence::json_string;

/// Esquema propio de los desenlaces de escalado. Sin literal
/// de tarea en el payload (contrato BEG-113).
pub const SYSTEM2_SCHEMA: &str = "begira-system2-escalation";
/// Version del esquema de desenlace emitido aqui.
pub const SYSTEM2_SCHEMA_VERSION: u32 = 1;
/// Llamadas System 2 totales por defecto (presupuesto).
pub const DEFAULT_MAX_CALLS_TOTAL: u64 = 64;
/// Bytes de contexto por llamada por defecto: el mismo tope
/// que el presupuesto MCP por herramienta (BEG-020).
pub const DEFAULT_MAX_CONTEXT_BYTES_PER_CALL: usize = 65_536;
/// Bytes de contexto totales por defecto.
pub const DEFAULT_MAX_CONTEXT_BYTES_TOTAL: usize = 1_048_576;
/// Casos rastreados por defecto; la expulsion es FIFO de
/// terminales y va contada.
pub const DEFAULT_MAX_TRACKED_CASES: usize = 256;
/// Identidad del doble ACP de pruebas: etiquetado como tal
/// en su base registrada (`decision.system2-acp-double@v1`).
pub const DOUBLE_PROVIDER_ID: &str = "system2-acp-double";
/// Version del doble ACP de pruebas.
pub const DOUBLE_PROVIDER_VERSION: u32 = 1;

fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= crate::decision::MAX_ID_LEN
        && value
            .chars()
            .all(|c| c >= ' ' && c != '\u{7f}' && c != '"' && c != '\\')
}

fn fnv1a(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Presupuesto acotado del escalado. Todo cero es invalido:
/// un presupuesto nulo no es «sin escalado», es un error de
/// configuracion declarado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EscalationPolicy {
    pub max_calls_total: u64,
    pub max_context_bytes_per_call: usize,
    pub max_context_bytes_total: usize,
    pub max_tracked_cases: usize,
}

impl Default for EscalationPolicy {
    fn default() -> Self {
        Self {
            max_calls_total: DEFAULT_MAX_CALLS_TOTAL,
            max_context_bytes_per_call: DEFAULT_MAX_CONTEXT_BYTES_PER_CALL,
            max_context_bytes_total: DEFAULT_MAX_CONTEXT_BYTES_TOTAL,
            max_tracked_cases: DEFAULT_MAX_TRACKED_CASES,
        }
    }
}

impl EscalationPolicy {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.max_calls_total == 0
            || self.max_context_bytes_per_call == 0
            || self.max_context_bytes_total == 0
            || self.max_tracked_cases == 0
        {
            return Err("presupuesto_invalido");
        }
        Ok(())
    }
}

/// Obligatoriedad declarada de una pregunta del lote
/// (BEG-139). La materialidad la declara quien construye
/// el caso en [`EscalationCase::classifications`]; este
/// modulo no la infiere ni de la regla ni de la clase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuestionObligation {
    /// Material: sin su respuesta el caso no esta
    /// resuelto, ni en local ni tras System 2.
    Mandatory,
    /// Contextual: sin respuesta no bloquea la resolucion
    /// y nunca se escala por defecto; su abstencion queda
    /// contada en el informe de BEG-127.
    Complementary,
}

impl QuestionObligation {
    pub fn as_str(self) -> &'static str {
        match self {
            QuestionObligation::Mandatory => "mandatory",
            QuestionObligation::Complementary => "complementary",
        }
    }
}

/// Clasificacion de UNA pregunta del lote: su id y si es
/// obligatoria o complementaria (BEG-139).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestionClassification {
    pub question_id: String,
    pub obligation: QuestionObligation,
}

/// Un caso ambiguo a escalar: identificador propio, sesion
/// fijada, el lote tipado de BEG-127 ya construido por la
/// via local y la clasificacion obligatoria/complementaria
/// de cada pregunta. La revision esperada es la del lote;
/// la capsula viaja aparte en `begin` y ha de ser la de esa
/// revision (sus referencias se contrastan alli).
#[derive(Clone, Debug, PartialEq)]
pub struct EscalationCase {
    pub case_id: String,
    pub session_instance: String,
    pub batch: DecisionBatch,
    /// Una entrada por pregunta del lote, sin duplicados
    /// ni ajenas, con al menos una obligatoria; ver
    /// `validate`.
    pub classifications: Vec<QuestionClassification>,
}

impl EscalationCase {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !valid_id(&self.case_id) || !valid_id(&self.session_instance) {
            return Err("identificador_invalido");
        }
        self.batch.validate()?;
        // BEG-139: clasificacion exacta del lote — una
        // entrada valida, sin duplicados y sin ajenas por
        // pregunta del lote, y al menos una obligatoria
        // (un lote sin material que resolver no es un caso).
        let mut seen: HashSet<&str> = HashSet::new();
        let mut mandatory = 0usize;
        for classification in &self.classifications {
            if !valid_id(&classification.question_id)
                || !seen.insert(classification.question_id.as_str())
            {
                return Err("clasificacion_invalida");
            }
            if classification.obligation == QuestionObligation::Mandatory {
                mandatory += 1;
            }
        }
        if mandatory == 0
            || seen.len() != self.batch.questions.len()
            || self
                .batch
                .questions
                .iter()
                .any(|question| !seen.contains(question.id.as_str()))
        {
            return Err("clasificacion_invalida");
        }
        Ok(())
    }

    /// Obligatoriedad declarada de una pregunta, o `None`
    /// si no esta clasificada (un caso valido siempre la
    /// tiene; la ruta trata lo no clasificado como
    /// obligatorio, cerrado ante el error).
    pub fn obligation_of(&self, question_id: &str) -> Option<QuestionObligation> {
        self.classifications
            .iter()
            .find(|classification| classification.question_id == question_id)
            .map(|classification| classification.obligation)
    }

    /// Huella del caso: sesion, revision esperada y, por
    /// pregunta en orden de id, regla, clase, obligatoriedad
    /// (BEG-139) y referencia de capsula con nivel+base (`-`
    /// sin contexto). Dos casos
    /// con la misma huella son el mismo caso a efectos de
    /// deduplicacion; una revision distinta es otro caso.
    pub fn fingerprint(&self) -> String {
        let mut parts: Vec<String> = vec![
            self.session_instance.clone(),
            self.batch.expected_revision.to_string(),
        ];
        let mut questions: Vec<String> = self
            .batch
            .questions
            .iter()
            .map(|question| {
                let context = match &question.context {
                    Some(context) => format!(
                        "{}|{}|{}",
                        context.reference,
                        context.level.as_str(),
                        context.basis.render()
                    ),
                    None => "-".to_string(),
                };
                let obligation = self
                    .obligation_of(&question.id)
                    .unwrap_or(QuestionObligation::Mandatory);
                format!(
                    "{}|{}|{}|{}|{}",
                    question.id,
                    question.ask.rule_id,
                    question.ask.kind.label(),
                    obligation.as_str(),
                    context
                )
            })
            .collect();
        questions.sort();
        parts.extend(questions);
        format!("{:016x}", fnv1a(&parts.join("\u{1f}")))
    }
}

/// Ruta del caso tras la via local: resuelto sin LLM solo
/// si toda obligatoria esta contestada; en cualquier otro
/// caso quedan incertidumbres materiales y el caso escala
/// acotado a ellas. Una resolucion parcial de las
/// complementarias no bloquea: `LocalResolved`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    LocalResolved,
    Escalate,
}

/// Preguntas obligatorias del lote todavia sin respuesta
/// en el informe (BEG-139), en el orden del lote: lo
/// pendiente material que bloquea la resolucion local y
/// lo unico que se escala. «Contestada» es tener candidato
/// en el informe: una respuesta descartada por `evaluate`
/// (invalida, base no registrada) o un lote descartado
/// entero dejan a la pregunta pendiente. Lo no clasificado
/// cuenta como obligatorio (cerrado ante el error); un
/// caso que pasa por `maybe_escalate` ya viene validado.
pub fn pending_mandatory_questions(
    case: &EscalationCase,
    report: &EvaluationReport,
) -> Vec<DecisionQuestion> {
    let answered: HashSet<&str> = report
        .candidates
        .iter()
        .map(|candidate| candidate.question_id.as_str())
        .collect();
    case.batch
        .questions
        .iter()
        .filter(|question| {
            case.obligation_of(&question.id)
                .unwrap_or(QuestionObligation::Mandatory)
                == QuestionObligation::Mandatory
                && !answered.contains(question.id.as_str())
        })
        .cloned()
        .collect()
}

/// Decide la ruta desde el caso clasificado y el informe
/// del proveedor local (o determinista): sin obligatorias
/// pendientes el caso esta resuelto sin System 2; con
/// alguna pendiente (incluida la abstencion total y el
/// descarte del lote, que no dejan candidato alguno) el
/// caso escala, acotado a esas pendientes. Una parcial
/// con obligatorias pendientes nunca es `LocalResolved`.
pub fn route(case: &EscalationCase, report: &EvaluationReport) -> Route {
    if pending_mandatory_questions(case, report).is_empty() {
        Route::LocalResolved
    } else {
        Route::Escalate
    }
}

/// Motivo cerrado de conservar la incertidumbre sin
/// candidatos: nunca una respuesta disfrazada.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreserveReason {
    /// No hay agente configurado: nada se llamo.
    AgentAbsent,
    /// Alguna pregunta sin referencia de capsula: el
    /// contexto minimo no existe y no se inventa.
    InsufficientContext,
    /// Una referencia no resuelve en la capsula recibida
    /// con el nivel+base declarados.
    ContextRefMissing,
    /// El contexto supera el presupuesto de bytes.
    OverBudgetBytes,
    /// El presupuesto total de llamadas esta agotado.
    OverBudgetCalls,
    /// El agente System 2 se abstuvo en todas.
    System2Abstained,
    /// El lote fue descartado entero en `evaluate`
    /// (identidad, revision, plazo o TTL).
    BatchDiscarded,
}

impl PreserveReason {
    pub fn as_str(self) -> &'static str {
        match self {
            PreserveReason::AgentAbsent => "agent_absent",
            PreserveReason::InsufficientContext => "insufficient_context",
            PreserveReason::ContextRefMissing => "context_ref_missing",
            PreserveReason::OverBudgetBytes => "over_budget_bytes",
            PreserveReason::OverBudgetCalls => "over_budget_calls",
            PreserveReason::System2Abstained => "system2_abstained",
            PreserveReason::BatchDiscarded => "batch_discarded",
        }
    }
}

/// Estado rastreado de un caso en el ledger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaseState {
    Pending,
    Resolved,
    Preserved(PreserveReason),
    Cancelled,
}

impl CaseState {
    pub fn label(self) -> &'static str {
        match self {
            CaseState::Pending => "pending",
            CaseState::Resolved => "resolved",
            CaseState::Preserved(_) => "uncertain_preserved",
            CaseState::Cancelled => "cancelled",
        }
    }

    /// Motivo tardio declarado al descartar una respuesta
    /// sobre un estado terminal.
    fn late_reason(self) -> &'static str {
        match self {
            CaseState::Cancelled => "cancelled",
            CaseState::Resolved => "already_resolved",
            _ => "already_terminal",
        }
    }
}

/// Contadores declarados del escalado. El presupuesto se
/// cuenta en llamadas hechas (`calls_made`) y bytes de
/// contexto enviados (`context_bytes`); las reservas de los
/// pendientes cuentan contra el presupuesto al empezar. Los
/// descartes de respuesta se agregan en `decision`, los
/// contadores existentes de BEG-127, sin segundo vocabulario.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct System2Counters {
    pub local_resolved: u64,
    pub escalations_begun: u64,
    pub calls_made: u64,
    pub resolved: u64,
    pub context_bytes: u64,
    pub deduplicated: u64,
    pub preserved_no_agent: u64,
    pub preserved_insufficient_context: u64,
    pub preserved_context_ref_missing: u64,
    pub rejected_over_budget_calls: u64,
    pub rejected_over_budget_bytes: u64,
    pub preserved_system2_abstained: u64,
    pub preserved_batch_discarded: u64,
    pub cancelled: u64,
    pub late_discarded: u64,
    pub evicted_cases: u64,
    /// Casos en que la via local aplico alguna respuesta
    /// pero quedaba alguna obligatoria pendiente y por eso
    /// se escalo (BEG-139): la parcial que antes se
    /// declaraba resuelta. Se cuenta al empezar el escalado
    /// no deduplicado, no en cada repeticion del caso.
    pub partial_local: u64,
    /// Preguntas efectivamente escaladas (suma de los lotes
    /// acotados empezados): solo obligatorias pendientes.
    pub escalated_questions: u64,
    pub decision: DecisionCounters,
}

impl System2Counters {
    fn add_decision(&mut self, other: DecisionCounters) {
        let d = &mut self.decision;
        d.batches += other.batches;
        d.questions_asked += other.questions_asked;
        d.answers_applied += other.answers_applied;
        d.abstained += other.abstained;
        d.discarded_invalid += other.discarded_invalid;
        d.discarded_unknown_question += other.discarded_unknown_question;
        d.discarded_unregistered_basis += other.discarded_unregistered_basis;
        d.timeout_batches += other.timeout_batches;
        d.stale_batches += other.stale_batches;
        d.expired_batches += other.expired_batches;
        d.mismatch_batches += other.mismatch_batches;
        d.cost_units += other.cost_units;
    }

    pub fn to_json(self) -> String {
        format!(
            "{{\"local_resolved\":{},\"escalations_begun\":{},\"calls_made\":{},\"resolved\":{},\"context_bytes\":{},\"deduplicated\":{},\"preserved_no_agent\":{},\"preserved_insufficient_context\":{},\"preserved_context_ref_missing\":{},\"rejected_over_budget_calls\":{},\"rejected_over_budget_bytes\":{},\"preserved_system2_abstained\":{},\"preserved_batch_discarded\":{},\"cancelled\":{},\"late_discarded\":{},\"evicted_cases\":{},\"partial_local\":{},\"escalated_questions\":{},\"decision\":{}}}",
            self.local_resolved,
            self.escalations_begun,
            self.calls_made,
            self.resolved,
            self.context_bytes,
            self.deduplicated,
            self.preserved_no_agent,
            self.preserved_insufficient_context,
            self.preserved_context_ref_missing,
            self.rejected_over_budget_calls,
            self.rejected_over_budget_bytes,
            self.preserved_system2_abstained,
            self.preserved_batch_discarded,
            self.cancelled,
            self.late_discarded,
            self.evicted_cases,
            self.partial_local,
            self.escalated_questions,
            self.decision.to_json(),
        )
    }
}

/// Escalado preparado y pendiente de envio: todo lo que
/// `complete` necesita para hacer exactamente una llamada.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingEscalation {
    pub case_id: String,
    pub fingerprint: String,
    pub expected_revision: u64,
    pub issued_at_ms: u64,
    pub deadline_ms: u64,
    /// Bytes de resumen contados contra el presupuesto.
    pub context_bytes: usize,
    pub items_included: usize,
    /// Items de la capsula no escalados (contexto minimo).
    pub items_omitted: usize,
    /// Preguntas escaladas, en el orden del lote (BEG-139):
    /// solo las obligatorias pendientes que motivan esta
    /// unica llamada. Es el alcance declarado del escalado.
    pub question_ids: Vec<String>,
    /// Prompt ACP renderizado (solo resumenes referenciados).
    pub prompt_text: String,
}

fn outcome_suffix(answered: bool) -> String {
    format!(
        "\"answered\":{},\"verified\":false,\"permission\":false,\"turn_touched\":false",
        if answered { "true" } else { "false" }
    )
}

/// Desenlace de una operacion del ledger. Solo `Resolved`
/// lleva candidatos (deducidos de BEG-127) y solo el declara
/// `answered:true`; todo lo demas conserva la incertidumbre
/// con su motivo y candidatos vacios.
#[derive(Clone, Debug, PartialEq)]
pub enum EscalationOutcome {
    /// La via local cerro el caso: sin llamada a System 2.
    LocalResolved,
    /// Escalado preparado; falta una unica llamada.
    Pending(PendingEscalation),
    /// El caso ya estaba rastreado: sin nueva llamada.
    AlreadyTracked { state: CaseState },
    /// El agente respondio a revision y plazo: candidatos.
    Resolved { candidates: Vec<DecisionCandidate> },
    /// Incertidumbre conservada, declarada por motivo.
    Preserved { reason: PreserveReason },
    /// Cancelado antes de completar: sin llamada.
    Cancelled,
    /// Respuesta tardia descartada sin mutar el estado.
    LateDiscarded { reason: &'static str },
}

impl EscalationOutcome {
    /// Candidatos del desenlace: vacios salvo en `Resolved`.
    pub fn candidates(&self) -> &[DecisionCandidate] {
        match self {
            EscalationOutcome::Resolved { candidates } => candidates,
            _ => &[],
        }
    }

    /// Si el desenlace afirma una respuesta aplicada.
    pub fn is_answered(&self) -> bool {
        matches!(self, EscalationOutcome::Resolved { .. })
    }

    pub fn to_json(&self) -> String {
        let head = format!(
            "\"schema\":{},\"schema_version\":{}",
            json_string(SYSTEM2_SCHEMA),
            SYSTEM2_SCHEMA_VERSION
        );
        match self {
            EscalationOutcome::LocalResolved => format!(
                "{{{},\"state\":\"local_resolved\",{}}}",
                head,
                outcome_suffix(true)
            ),
            EscalationOutcome::Pending(pending) => {
                let question_ids: Vec<String> = pending
                    .question_ids
                    .iter()
                    .map(|question_id| json_string(question_id))
                    .collect();
                format!(
                    "{{{},\"state\":\"pending\",\"case\":{},\"fingerprint\":{},\"revision\":{},\"context_bytes\":{},\"items_included\":{},\"items_omitted\":{},\"questions\":[{}],{}}}",
                    head,
                    json_string(&pending.case_id),
                    json_string(&pending.fingerprint),
                    pending.expected_revision,
                    pending.context_bytes,
                    pending.items_included,
                    pending.items_omitted,
                    question_ids.join(","),
                    outcome_suffix(false)
                )
            }
            EscalationOutcome::AlreadyTracked { state } => format!(
                "{{{},\"state\":\"already_tracked\",\"tracked_state\":{},{}}}",
                head,
                json_string(state.label()),
                outcome_suffix(*state == CaseState::Resolved)
            ),
            EscalationOutcome::Resolved { candidates } => {
                let rows: Vec<String> = candidates.iter().map(DecisionCandidate::to_json).collect();
                format!(
                    "{{{},\"state\":\"resolved\",\"candidates\":[{}],{}}}",
                    head,
                    rows.join(","),
                    outcome_suffix(true)
                )
            }
            EscalationOutcome::Preserved { reason } => format!(
                "{{{},\"state\":\"uncertain_preserved\",\"reason\":{},\"candidates\":[],{}}}",
                head,
                json_string(reason.as_str()),
                outcome_suffix(false)
            ),
            EscalationOutcome::Cancelled => format!(
                "{{{},\"state\":\"cancelled\",\"candidates\":[],{}}}",
                head,
                outcome_suffix(false)
            ),
            EscalationOutcome::LateDiscarded { reason } => format!(
                "{{{},\"state\":\"late_discarded\",\"reason\":{},\"candidates\":[],{}}}",
                head,
                json_string(reason),
                outcome_suffix(false)
            ),
        }
    }
}

#[derive(Clone, Debug)]
struct TrackedCase {
    case_id: String,
    fingerprint: String,
    state: CaseState,
    batch: DecisionBatch,
    candidates: Vec<DecisionCandidate>,
    context_bytes: usize,
}

/// Ledger de escalado: casos rastreados en orden de llegada
/// (la expulsion FIFO solo expulsa terminales), reservas de
/// presupuesto de los pendientes y contadores agregados.
#[derive(Debug)]
pub struct EscalationLedger {
    policy: EscalationPolicy,
    cases: Vec<TrackedCase>,
    reserved_calls: u64,
    reserved_bytes: u64,
    counters: System2Counters,
}

impl EscalationLedger {
    pub fn new(policy: EscalationPolicy) -> Result<Self, &'static str> {
        policy.validate()?;
        Ok(Self {
            policy,
            cases: Vec::new(),
            reserved_calls: 0,
            reserved_bytes: 0,
            counters: System2Counters::default(),
        })
    }

    pub fn counters(&self) -> System2Counters {
        self.counters
    }

    pub fn policy(&self) -> EscalationPolicy {
        self.policy
    }

    /// Casos actualmente rastreados (<= `max_tracked_cases`
    /// salvo error `sin_espacio_rastreo` declarado).
    pub fn tracked_len(&self) -> usize {
        self.cases.len()
    }

    /// Estado rastreado de un caso por su identificador.
    pub fn state_of(&self, case_id: &str) -> Option<CaseState> {
        self.cases
            .iter()
            .find(|case| case.case_id == case_id)
            .map(|case| case.state)
    }

    /// Candidatos vigentes de un caso resuelto: la vista
    /// publica del estado que una respuesta tardia no muta.
    pub fn candidates_of(&self, case_id: &str) -> Vec<DecisionCandidate> {
        self.cases
            .iter()
            .find(|case| case.case_id == case_id)
            .map(|case| case.candidates.clone())
            .unwrap_or_default()
    }

    fn make_room(&mut self) -> Result<(), &'static str> {
        while self.cases.len() >= self.policy.max_tracked_cases {
            let Some(index) = self
                .cases
                .iter()
                .position(|case| case.state != CaseState::Pending)
            else {
                return Err("sin_espacio_rastreo");
            };
            self.cases.remove(index);
            self.counters.evicted_cases += 1;
        }
        Ok(())
    }

    fn record_preserved(
        &mut self,
        case: &EscalationCase,
        batch: DecisionBatch,
        fingerprint: String,
        reason: PreserveReason,
    ) -> Result<EscalationOutcome, &'static str> {
        self.make_room()?;
        match reason {
            PreserveReason::AgentAbsent => self.counters.preserved_no_agent += 1,
            PreserveReason::InsufficientContext => {
                self.counters.preserved_insufficient_context += 1
            }
            PreserveReason::ContextRefMissing => self.counters.preserved_context_ref_missing += 1,
            PreserveReason::OverBudgetBytes => self.counters.rejected_over_budget_bytes += 1,
            PreserveReason::OverBudgetCalls => self.counters.rejected_over_budget_calls += 1,
            PreserveReason::System2Abstained => self.counters.preserved_system2_abstained += 1,
            PreserveReason::BatchDiscarded => self.counters.preserved_batch_discarded += 1,
        }
        self.cases.push(TrackedCase {
            case_id: case.case_id.clone(),
            fingerprint,
            state: CaseState::Preserved(reason),
            batch,
            candidates: Vec::new(),
            context_bytes: 0,
        });
        Ok(EscalationOutcome::Preserved { reason })
    }

    /// Prepara el escalado de un caso ambiguo (una vez) o
    /// declara su desenlace sin llamada. Sin informe local
    /// a la vista, escala todas las obligatorias del lote
    /// (BEG-139) — nunca las complementarias —; para
    /// escalar solo las pendientes tras una parcial local
    /// esta `maybe_escalate`. Orden declarado: validacion
    /// y reloj, deduplicacion por huella, contexto minimo
    /// (toda pregunta escalada con referencia que resuelva
    /// en la capsula con nivel+base declarados), agente
    /// presente y presupuesto (llamadas reservadas +
    /// hechas; bytes reservados + enviados, por llamada y
    /// totales). Sin agente, sobre presupuesto o sin
    /// contexto suficiente no se llama a nada: la
    /// incertidumbre se conserva y el caso queda rastreado
    /// para no reintentar en bucle.
    pub fn begin(
        &mut self,
        case: &EscalationCase,
        capsule: &Capsule,
        agent_available: bool,
        now_ms: u64,
    ) -> Result<EscalationOutcome, &'static str> {
        let pending: Vec<DecisionQuestion> = case
            .batch
            .questions
            .iter()
            .filter(|question| {
                case.obligation_of(&question.id)
                    .unwrap_or(QuestionObligation::Mandatory)
                    == QuestionObligation::Mandatory
            })
            .cloned()
            .collect();
        self.begin_pending(case, &pending, capsule, agent_available, now_ms)
    }

    /// Prepara el escalado acotado a `pending` (las
    /// obligatorias materiales a resolver en la unica
    /// llamada): el lote rastreado, el prompt y el contexto
    /// son solo ese subconjunto. La huella sigue siendo la
    /// del caso completo, asi que el mismo caso deduplica
    /// aunque un informe posterior acote distinto.
    fn begin_pending(
        &mut self,
        case: &EscalationCase,
        pending: &[DecisionQuestion],
        capsule: &Capsule,
        agent_available: bool,
        now_ms: u64,
    ) -> Result<EscalationOutcome, &'static str> {
        case.validate()?;
        if pending.is_empty() {
            return Err("sin_pendientes");
        }
        if now_ms < case.batch.issued_at_ms {
            return Err("reloj_no_monotono");
        }
        let fingerprint = case.fingerprint();
        if let Some(tracked) = self
            .cases
            .iter()
            .find(|tracked| tracked.fingerprint == fingerprint)
        {
            self.counters.deduplicated += 1;
            return Ok(EscalationOutcome::AlreadyTracked {
                state: tracked.state,
            });
        }
        let escalated_batch = DecisionBatch {
            batch_id: case.batch.batch_id.clone(),
            expected_revision: case.batch.expected_revision,
            issued_at_ms: case.batch.issued_at_ms,
            deadline_ms: case.batch.deadline_ms,
            questions: pending.to_vec(),
        };
        let mut seen_refs: HashSet<&str> = HashSet::new();
        let mut items: Vec<CapsuleItem> = Vec::new();
        for question in pending {
            let Some(context) = &question.context else {
                return self.record_preserved(
                    case,
                    escalated_batch.clone(),
                    fingerprint,
                    PreserveReason::InsufficientContext,
                );
            };
            if !seen_refs.insert(context.reference.as_str()) {
                continue;
            }
            let resolves = capsule.item(&context.reference).is_some_and(|item| {
                item.level == Some(context.level) && item.basis == context.basis
            });
            if !resolves {
                return self.record_preserved(
                    case,
                    escalated_batch.clone(),
                    fingerprint,
                    PreserveReason::ContextRefMissing,
                );
            }
            items.push(
                capsule
                    .item(&context.reference)
                    .expect("comprobado arriba")
                    .clone(),
            );
        }
        if !agent_available {
            return self.record_preserved(
                case,
                escalated_batch.clone(),
                fingerprint,
                PreserveReason::AgentAbsent,
            );
        }
        let context_bytes: usize = items.iter().map(|item| item.summary_json().len()).sum();
        let projected_calls = self.counters.calls_made + self.reserved_calls + 1;
        if projected_calls > self.policy.max_calls_total {
            return self.record_preserved(
                case,
                escalated_batch.clone(),
                fingerprint,
                PreserveReason::OverBudgetCalls,
            );
        }
        let projected_bytes =
            self.counters.context_bytes + self.reserved_bytes + context_bytes as u64;
        if context_bytes > self.policy.max_context_bytes_per_call
            || projected_bytes > self.policy.max_context_bytes_total as u64
        {
            return self.record_preserved(
                case,
                escalated_batch.clone(),
                fingerprint,
                PreserveReason::OverBudgetBytes,
            );
        }
        self.make_room()?;
        let prompt_text = crate::acp::render_escalation_prompt(
            &case.case_id,
            case.batch.expected_revision,
            &items,
            pending,
        );
        let items_included = items.len();
        let items_omitted = capsule.items.len().saturating_sub(items_included);
        let question_ids: Vec<String> =
            pending.iter().map(|question| question.id.clone()).collect();
        self.reserved_calls += 1;
        self.reserved_bytes += context_bytes as u64;
        self.counters.escalations_begun += 1;
        self.counters.escalated_questions += pending.len() as u64;
        self.cases.push(TrackedCase {
            case_id: case.case_id.clone(),
            fingerprint: fingerprint.clone(),
            state: CaseState::Pending,
            batch: escalated_batch,
            candidates: Vec::new(),
            context_bytes,
        });
        Ok(EscalationOutcome::Pending(PendingEscalation {
            case_id: case.case_id.clone(),
            fingerprint,
            expected_revision: case.batch.expected_revision,
            issued_at_ms: case.batch.issued_at_ms,
            deadline_ms: case.batch.deadline_ms,
            context_bytes,
            items_included,
            items_omitted,
            question_ids,
            prompt_text,
        }))
    }

    /// Envia el prompt preparado en exactamente una llamada
    /// al agente y aplica la respuesta con `evaluate`
    /// (BEG-127): identidad, revision calculada, plazo y
    /// TTL deciden, con sus contadores agregados. Solo
    /// resuelve si el agente contesto TODAS las preguntas
    /// escaladas —todas obligatorias pendientes por
    /// construccion del lote acotado—; una respuesta
    /// parcial se cuenta y no se promueve: el caso queda
    /// preservado (BEG-139). Si el
    /// caso ya no esta pendiente (cancelado o terminal), la
    /// respuesta es tardia: se cuenta y se descarta SIN
    /// llamar al agente — ninguna llamada nueva se inicia
    /// tras cancelar, como en ACP.
    pub fn complete(
        &mut self,
        pending: &PendingEscalation,
        agent: &dyn System2Agent,
        now_ms: u64,
    ) -> Result<EscalationOutcome, &'static str> {
        let index = self
            .cases
            .iter()
            .position(|case| case.fingerprint == pending.fingerprint)
            .ok_or("caso_no_rastreado")?;
        let state = self.cases[index].state;
        if state != CaseState::Pending {
            self.counters.late_discarded += 1;
            return Ok(EscalationOutcome::LateDiscarded {
                reason: state.late_reason(),
            });
        }
        let batch = self.cases[index].batch.clone();
        let adapter = AgentAdapter {
            agent,
            prompt: pending.prompt_text.clone(),
        };
        let report = evaluate(&adapter, &batch, now_ms)?;
        self.counters.calls_made += 1;
        self.counters.context_bytes += pending.context_bytes as u64;
        self.reserved_calls = self.reserved_calls.saturating_sub(1);
        self.reserved_bytes = self
            .reserved_bytes
            .saturating_sub(pending.context_bytes as u64);
        self.counters.add_decision(report.counters);
        let answered: HashSet<&str> = report
            .candidates
            .iter()
            .map(|candidate| candidate.question_id.as_str())
            .collect();
        let all_answered = !batch.questions.is_empty()
            && batch
                .questions
                .iter()
                .all(|question| answered.contains(question.id.as_str()));
        if all_answered {
            self.counters.resolved += 1;
            self.cases[index].state = CaseState::Resolved;
            self.cases[index].candidates = report.candidates.clone();
            return Ok(EscalationOutcome::Resolved {
                candidates: report.candidates,
            });
        }
        let reason = if report.counters.abstained > 0 {
            self.counters.preserved_system2_abstained += 1;
            PreserveReason::System2Abstained
        } else {
            self.counters.preserved_batch_discarded += 1;
            PreserveReason::BatchDiscarded
        };
        self.cases[index].state = CaseState::Preserved(reason);
        Ok(EscalationOutcome::Preserved { reason })
    }

    /// Cancela un escalado pendiente: libera su reserva de
    /// presupuesto (sin llamada ni bytes consumidos) y
    /// devuelve la notificacion ACP `session/cancel` para
    /// la sesion del agente, lista para enviar por el
    /// adaptador real. Un caso terminal o desconocido
    /// devuelve `None`: a lo sumo una cancelacion por caso.
    pub fn cancel(&mut self, case_id: &str, session_id: &str) -> Option<String> {
        let index = self.cases.iter().position(|case| case.case_id == case_id)?;
        if self.cases[index].state != CaseState::Pending {
            return None;
        }
        self.reserved_calls = self.reserved_calls.saturating_sub(1);
        self.reserved_bytes = self
            .reserved_bytes
            .saturating_sub(self.cases[index].context_bytes as u64);
        self.cases[index].state = CaseState::Cancelled;
        self.counters.cancelled += 1;
        Some(crate::acp::render_escalation_cancel(session_id))
    }

    /// Aplica una respuesta tardia (llegada tras cancelar,
    /// resolver o preservar, o calculada sobre otra
    /// revision): pasa por `evaluate` solo para contar el
    /// descarte con el vocabulario de BEG-127 y nunca muta
    /// el estado vigente ni sus candidatos. Un caso aun
    /// pendiente no es tardio: es error de uso declarado.
    pub fn apply_late(
        &mut self,
        case_id: &str,
        outcome: BatchOutcome,
        now_ms: u64,
    ) -> Result<EscalationOutcome, &'static str> {
        let index = self
            .cases
            .iter()
            .position(|case| case.case_id == case_id)
            .ok_or("caso_no_rastreado")?;
        let state = self.cases[index].state;
        if state == CaseState::Pending {
            return Err("caso_pendiente");
        }
        let batch = self.cases[index].batch.clone();
        let provider = FixedOutcomeProvider { outcome };
        let report = evaluate(&provider, &batch, now_ms)?;
        self.counters.add_decision(report.counters);
        self.counters.late_discarded += 1;
        Ok(EscalationOutcome::LateDiscarded {
            reason: state.late_reason(),
        })
    }

    /// Entrada consumible completa: aplica la ruta de la via
    /// local y, solo si quedan obligatorias pendientes,
    /// escala una vez solo esas (`begin_pending` +
    /// `complete`) con el agente dado, o conserva la
    /// incertidumbre si no hay agente. Un caso con todas
    /// las obligatorias contestadas en local
    /// (`LocalResolved`) jamas toca al agente, aunque
    /// queden complementarias sin respuesta. Si la via
    /// local aplico alguna respuesta pero dejo obligatorias
    /// pendientes, el caso cuenta en `partial_local` al
    /// empezar el escalado no deduplicado — antes de
    /// BEG-139 ese caso se declaraba resuelto—.
    pub fn maybe_escalate(
        &mut self,
        case: &EscalationCase,
        capsule: &Capsule,
        local: &EvaluationReport,
        agent: Option<&dyn System2Agent>,
        now_ms: u64,
    ) -> Result<EscalationOutcome, &'static str> {
        case.validate()?;
        let pending = pending_mandatory_questions(case, local);
        if pending.is_empty() {
            self.counters.local_resolved += 1;
            return Ok(EscalationOutcome::LocalResolved);
        }
        let partial = local.counters.answers_applied > 0;
        let begun = self.begin_pending(case, &pending, capsule, agent.is_some(), now_ms)?;
        if partial && !matches!(begun, EscalationOutcome::AlreadyTracked { .. }) {
            self.counters.partial_local += 1;
        }
        match begun {
            EscalationOutcome::Pending(pending) => {
                let agent = agent.expect("pending implica agente presente");
                self.complete(&pending, agent, now_ms)
            }
            other => Ok(other),
        }
    }
}

/// Adaptador `DecisionProvider` sobre un agente System 2:
/// delega identidad y version y envia el prompt preparado
/// en la unica llamada de `diagnose`.
struct AgentAdapter<'a> {
    agent: &'a dyn System2Agent,
    prompt: String,
}

impl DecisionProvider for AgentAdapter<'_> {
    fn provider_id(&self) -> &str {
        self.agent.provider_id()
    }

    fn provider_version(&self) -> u32 {
        self.agent.provider_version()
    }

    fn decide(&self, batch: &DecisionBatch) -> BatchOutcome {
        self.agent.diagnose(&self.prompt, batch)
    }
}

/// Proveedor fijo de un sobre ya recibido: permite pasar
/// respuestas tardias por el mismo `evaluate` de BEG-127
/// sin inventar un segundo camino de descarte.
struct FixedOutcomeProvider {
    outcome: BatchOutcome,
}

impl DecisionProvider for FixedOutcomeProvider {
    fn provider_id(&self) -> &str {
        &self.outcome.provider_id
    }

    fn provider_version(&self) -> u32 {
        self.outcome.provider_version
    }

    fn decide(&self, _batch: &DecisionBatch) -> BatchOutcome {
        self.outcome.clone()
    }
}

/// Agente System 2 disponible para escalar. Un adaptador ACP
/// real ocuparia este trait enviando el prompt preparado por
/// `session/prompt` (con el contexto MCP de capsula si ambas
/// partes lo declaran, como en el turno ACP existente) y
/// traduciendo la respuesta a `BatchOutcome`; su sesion ACP
/// alimenta las notificaciones `session/cancel` del ledger.
pub trait System2Agent {
    /// Identidad estable del agente (sin espacios). Es parte
    /// de la base del candidato aplicado por `evaluate`.
    fn provider_id(&self) -> &str;
    /// Version del agente, entera y monotona por identidad.
    fn provider_version(&self) -> u32;
    /// Sesion ACP del agente, para `session/cancel`.
    fn session_id(&self) -> &str;
    /// Diagnostica un lote en una llamada con el prompt ya
    /// preparado y acotado por el ledger. Abstenerse por
    /// pregunta es un resultado legitimo del sobre.
    fn diagnose(&self, prompt: &str, batch: &DecisionBatch) -> BatchOutcome;
}

/// Doble ACP fiel y etiquetado de un agente System 2, para
/// pruebas y laboratorio: responde segun guion por pregunta
/// con latencia, revision calculada y TTL configurables, y
/// registra cada prompt visto y cada llamada para demostrar
/// la politica (una llamada, contexto minimo) sin red ni
/// credenciales. No es un agente real y su identidad lo
/// dice (`system2-acp-double`).
#[derive(Debug)]
pub struct ScriptedSystem2Agent {
    session_id: String,
    latency_ms: u64,
    computed_revision: Option<u64>,
    ttl_ms: u64,
    script: BTreeMap<String, ScriptedAnswer>,
    calls: Cell<usize>,
    prompts: RefCell<Vec<String>>,
}

impl ScriptedSystem2Agent {
    pub fn new() -> Self {
        Self {
            session_id: "system2-double-session".to_string(),
            latency_ms: 0,
            computed_revision: None,
            ttl_ms: 60_000,
            script: BTreeMap::new(),
            calls: Cell::new(0),
            prompts: RefCell::new(Vec::new()),
        }
    }

    pub fn with_session_id(mut self, session_id: &str) -> Self {
        self.session_id = session_id.to_string();
        self
    }

    pub fn with_latency_ms(mut self, latency_ms: u64) -> Self {
        self.latency_ms = latency_ms;
        self
    }

    pub fn with_ttl_ms(mut self, ttl_ms: u64) -> Self {
        self.ttl_ms = ttl_ms;
        self
    }

    /// Calcula siempre sobre la revision dada, no sobre la
    /// esperada del lote: ejercita el descarte obsoleto.
    pub fn with_computed_revision(mut self, revision: u64) -> Self {
        self.computed_revision = Some(revision);
        self
    }

    pub fn script(mut self, question_id: &str, answer: ScriptedAnswer) -> Self {
        self.script.insert(question_id.to_string(), answer);
        self
    }

    pub fn calls(&self) -> usize {
        self.calls.get()
    }

    /// Prompts vistos, en orden de llamada.
    pub fn prompts(&self) -> Vec<String> {
        self.prompts.borrow().clone()
    }
}

impl Default for ScriptedSystem2Agent {
    fn default() -> Self {
        Self::new()
    }
}

impl System2Agent for ScriptedSystem2Agent {
    fn provider_id(&self) -> &str {
        DOUBLE_PROVIDER_ID
    }

    fn provider_version(&self) -> u32 {
        DOUBLE_PROVIDER_VERSION
    }

    fn session_id(&self) -> &str {
        &self.session_id
    }

    fn diagnose(&self, prompt: &str, batch: &DecisionBatch) -> BatchOutcome {
        use crate::decision::{AbstainReason, QuestionAnswer, QuestionOutcome};
        self.calls.set(self.calls.get() + 1);
        self.prompts.borrow_mut().push(prompt.to_string());
        let mut answers: Vec<QuestionAnswer> = Vec::with_capacity(batch.questions.len());
        let mut cost_units: u64 = 0;
        for question in &batch.questions {
            let scripted =
                self.script
                    .get(&question.id)
                    .cloned()
                    .unwrap_or(ScriptedAnswer::Abstained {
                        reason: AbstainReason::NotProgrammed,
                        cost_units: 0,
                    });
            cost_units += match &scripted {
                ScriptedAnswer::Answered { cost_units, .. } => *cost_units,
                ScriptedAnswer::Abstained { cost_units, .. } => *cost_units,
            };
            let outcome = match scripted {
                ScriptedAnswer::Answered {
                    value, calibration, ..
                } => QuestionOutcome::Answered { value, calibration },
                ScriptedAnswer::Abstained { reason, .. } => QuestionOutcome::Abstained { reason },
            };
            answers.push(QuestionAnswer {
                question_id: question.id.clone(),
                outcome,
            });
        }
        BatchOutcome {
            provider_id: DOUBLE_PROVIDER_ID.to_string(),
            provider_version: DOUBLE_PROVIDER_VERSION,
            computed_revision: self.computed_revision.unwrap_or(batch.expected_revision),
            answered_at_ms: batch.issued_at_ms.saturating_add(self.latency_ms),
            expires_at_ms: batch.issued_at_ms.saturating_add(self.ttl_ms),
            cost_units,
            answers,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capsule::CapsuleItem;
    use crate::decision::{
        AbstainReason, AnswerValue, Calibration, CapsuleContextRef, DecisionAsk, DecisionQuestion,
        LocalDeterministicProvider, Permille, QuestionKind, SimulatedProvider,
    };
    use crate::ontology::{BasisRef, ObservationLevel};
    use crate::situation::{SituationCounters, SituationSnapshot};
    use std::collections::BTreeMap;

    const RULE: &str = "reflex.operation_timeout";

    fn pm(value: u32) -> Permille {
        Permille::new(value).expect("permille de prueba en rango")
    }

    fn item(reference: &str, marker: &str) -> CapsuleItem {
        CapsuleItem {
            reference: reference.to_string(),
            kind: "entity",
            level: Some(ObservationLevel::Observed),
            basis: BasisRef::source("situation.feed"),
            absent_reason: None,
            subject: None,
            summary: format!("\"marcador\":\"{marker}\""),
            detail: "\"detalle\":\"DETALLE-NO-ESCALAR\"".to_string(),
        }
    }

    fn capsule(revision: u64) -> Capsule {
        Capsule {
            session_instance: "sess-a".to_string(),
            subject: None,
            identity_unverifiable: Some("window_id"),
            revision,
            items: vec![
                item("e-1", "MARCA-UNO"),
                item("e-2", "MARCA-DOS"),
                item("x-9", "MARCA-NO-REFERENCIADA"),
            ],
            items_truncated: 0,
            raw_context_bytes: 10_000,
            situation: SituationSnapshot {
                revision,
                entities: Vec::new(),
                relations: Vec::new(),
                coverage: Vec::new(),
                counters: SituationCounters::default(),
            },
        }
    }

    fn question(id: &str, reference: Option<&str>) -> DecisionQuestion {
        DecisionQuestion {
            id: id.to_string(),
            ask: DecisionAsk {
                rule_id: RULE.to_string(),
                kind: QuestionKind::Bool,
            },
            context: reference.map(|reference| CapsuleContextRef {
                reference: reference.to_string(),
                level: ObservationLevel::Observed,
                basis: BasisRef::source("situation.feed"),
            }),
        }
    }

    fn batch(revision: u64) -> DecisionBatch {
        DecisionBatch {
            batch_id: "batch-1".to_string(),
            expected_revision: revision,
            issued_at_ms: 1_000,
            deadline_ms: 2_000,
            questions: vec![question("q1", Some("e-1"))],
        }
    }

    fn clasificacion(question_id: &str, obligation: QuestionObligation) -> QuestionClassification {
        QuestionClassification {
            question_id: question_id.to_string(),
            obligation,
        }
    }

    fn caso(revision: u64) -> EscalationCase {
        EscalationCase {
            case_id: "case-1".to_string(),
            session_instance: "sess-a".to_string(),
            batch: batch(revision),
            classifications: vec![clasificacion("q1", QuestionObligation::Mandatory)],
        }
    }

    fn caso_clasificado(
        revision: u64,
        questions: Vec<DecisionQuestion>,
        classifications: Vec<QuestionClassification>,
    ) -> EscalationCase {
        let mut case = caso(revision);
        case.batch.questions = questions;
        case.classifications = classifications;
        case
    }

    /// Ejemplo de la auditoria BEG-139: tres obligatorias
    /// q1/q2/q3 sobre e-1/e-2/x-9 de la capsula de pruebas.
    fn caso_auditoria() -> EscalationCase {
        caso_clasificado(
            7,
            vec![
                question("q1", Some("e-1")),
                question("q2", Some("e-2")),
                question("q3", Some("x-9")),
            ],
            vec![
                clasificacion("q1", QuestionObligation::Mandatory),
                clasificacion("q2", QuestionObligation::Mandatory),
                clasificacion("q3", QuestionObligation::Mandatory),
            ],
        )
    }

    /// Informe local parcial de la auditoria: responde q1
    /// y se abstiene en q2 y q3 (1 de 3, dos desconocidas).
    fn parcial_local_auditoria(case: &EscalationCase) -> EvaluationReport {
        let provider = SimulatedProvider::new("simulated", 1)
            .script(
                "q1",
                ScriptedAnswer::Answered {
                    value: AnswerValue::Bool { p_true: pm(700) },
                    calibration: Calibration::Unknown,
                    cost_units: 1,
                },
            )
            .script(
                "q2",
                ScriptedAnswer::Abstained {
                    reason: AbstainReason::OutOfScope,
                    cost_units: 0,
                },
            )
            .script(
                "q3",
                ScriptedAnswer::Abstained {
                    reason: AbstainReason::OutOfScope,
                    cost_units: 0,
                },
            );
        let report = evaluate(&provider, &case.batch, 1_000).expect("evaluacion local parcial");
        assert_eq!(report.counters.answers_applied, 1);
        assert_eq!(report.counters.abstained, 2);
        assert_eq!(report.candidates.len(), 1);
        assert_eq!(report.candidates[0].question_id, "q1");
        report
    }

    fn doble_responde(question_ids: &[&str], cost_units: u64) -> ScriptedSystem2Agent {
        let mut agent = ScriptedSystem2Agent::new();
        for question_id in question_ids {
            agent = agent.script(
                question_id,
                ScriptedAnswer::Answered {
                    value: AnswerValue::Bool { p_true: pm(800) },
                    calibration: Calibration::Unknown,
                    cost_units,
                },
            );
        }
        agent
    }

    fn ambiguous_local(case: &EscalationCase) -> EvaluationReport {
        let provider = SimulatedProvider::new("local-sim", 1).script(
            "q1",
            ScriptedAnswer::Abstained {
                reason: AbstainReason::OutOfScope,
                cost_units: 0,
            },
        );
        let report = evaluate(&provider, &case.batch, 1_000).expect("evaluacion local");
        assert_eq!(report.counters.answers_applied, 0);
        assert_eq!(report.counters.abstained, 1);
        report
    }

    fn answering_double() -> ScriptedSystem2Agent {
        ScriptedSystem2Agent::new().script(
            "q1",
            ScriptedAnswer::Answered {
                value: AnswerValue::Bool { p_true: pm(700) },
                calibration: Calibration::Unknown,
                cost_units: 3,
            },
        )
    }

    fn nuevo_ledger() -> EscalationLedger {
        EscalationLedger::new(EscalationPolicy::default()).expect("politica por defecto")
    }

    #[test]
    fn conocido_local_resuelto_sin_escalar() {
        // AC1: el proveedor local determinista aplica sin
        // contexto de LLM; System 2 no se toca.
        let case = caso(7);
        let local = evaluate(&LocalDeterministicProvider::new(), &case.batch, 1_000).unwrap();
        assert_eq!(local.counters.answers_applied, 1);
        assert_eq!(route(&case, &local), Route::LocalResolved);
        let double = answering_double();
        let mut ledger = nuevo_ledger();
        let out = ledger
            .maybe_escalate(&case, &capsule(7), &local, Some(&double), 1_000)
            .unwrap();
        assert_eq!(out, EscalationOutcome::LocalResolved);
        assert_eq!(double.calls(), 0);
        let counters = ledger.counters();
        assert_eq!(counters.local_resolved, 1);
        assert_eq!(counters.calls_made, 0);
        assert_eq!(counters.context_bytes, 0);
        assert_eq!(ledger.tracked_len(), 0);
    }

    #[test]
    fn conocido_reflex_cierra_sin_agente() {
        // AC1 (via determinista Reflex): la regla builtin
        // emite su candidato al vencer la ventana, sin
        // agente alguno ni ledger tocado.
        use crate::reflex::{builtin_rules, Engine, ReflexEvent, Value};
        use crate::situation::{SourceId, SubjectKey};
        let mut engine = Engine::new(builtin_rules()).unwrap();
        engine.declare_source(SourceId::new("feed").unwrap());
        let event = ReflexEvent {
            source: SourceId::new("feed").unwrap(),
            seq: 1,
            at_ms: 0,
            kind: "operation.started".to_string(),
            subject: SubjectKey {
                app_name: "app".to_string(),
                window_id: "w1".to_string(),
                pid: 7,
                generation: 1,
            },
            fields: BTreeMap::from([("operation".to_string(), Value::Str("op1".to_string()))]),
        };
        assert!(engine.on_event(event).unwrap().is_empty());
        let out = engine.advance_to(2_000).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].emit_kind, "operation_timeout");
        assert_eq!(out[0].validate(), Ok(()));
        let ledger = nuevo_ledger();
        assert_eq!(ledger.counters().calls_made, 0);
        assert_eq!(ledger.tracked_len(), 0);
    }

    #[test]
    fn ambiguo_escala_una_vez_y_deduplica() {
        // AC2: la abstencion local escala exactamente una
        // vez; repetir el mismo caso no llama de nuevo.
        let case = caso(7);
        let local = ambiguous_local(&case);
        assert_eq!(route(&case, &local), Route::Escalate);
        let double = answering_double();
        let mut ledger = nuevo_ledger();
        let out = ledger
            .maybe_escalate(&case, &capsule(7), &local, Some(&double), 1_000)
            .unwrap();
        assert!(out.is_answered(), "{:?}", out.to_json());
        assert_eq!(out.candidates().len(), 1);
        let candidate = &out.candidates()[0];
        assert_eq!(candidate.level, ObservationLevel::Deduced);
        assert_eq!(candidate.basis.id(), "decision.system2-acp-double@v1");
        let json = out.to_json();
        assert!(json.contains("\"verified\":false"), "{json}");
        assert!(json.contains("\"permission\":false"), "{json}");
        assert!(json.contains("\"turn_touched\":false"), "{json}");
        assert_eq!(double.calls(), 1);
        let counters = ledger.counters();
        assert_eq!(counters.calls_made, 1);
        assert_eq!(counters.resolved, 1);
        assert_eq!(counters.decision.cost_units, 3);
        let expected_bytes = capsule(7).item("e-1").unwrap().summary_json().len() as u64;
        assert_eq!(counters.context_bytes, expected_bytes);
        assert_eq!(ledger.state_of("case-1"), Some(CaseState::Resolved));
        // Sin bucles de escalado: el mismo caso deduplica.
        let again = ledger
            .maybe_escalate(&case, &capsule(7), &local, Some(&double), 1_000)
            .unwrap();
        assert_eq!(
            again,
            EscalationOutcome::AlreadyTracked {
                state: CaseState::Resolved
            }
        );
        assert_eq!(double.calls(), 1);
        assert_eq!(ledger.counters().deduplicated, 1);
        assert_eq!(ledger.counters().calls_made, 1);
    }

    #[test]
    fn sin_agente_conserva_incertidumbre_declarada() {
        // AC4: sin agente no hay respuesta que presentar; la
        // incertidumbre se conserva con su motivo y el caso
        // no se reintenta en bucle ni cuando el agente aparece.
        let case = caso(7);
        let local = ambiguous_local(&case);
        let mut ledger = nuevo_ledger();
        let out = ledger
            .maybe_escalate(&case, &capsule(7), &local, None, 1_000)
            .unwrap();
        assert_eq!(
            out,
            EscalationOutcome::Preserved {
                reason: PreserveReason::AgentAbsent
            }
        );
        assert!(!out.is_answered());
        assert!(out.candidates().is_empty());
        let json = out.to_json();
        assert!(json.contains("\"state\":\"uncertain_preserved\""), "{json}");
        assert!(json.contains("\"reason\":\"agent_absent\""), "{json}");
        assert!(json.contains("\"answered\":false"), "{json}");
        assert!(json.contains("\"candidates\":[]"), "{json}");
        let counters = ledger.counters();
        assert_eq!(counters.preserved_no_agent, 1);
        assert_eq!(counters.calls_made, 0);
        let double = answering_double();
        let again = ledger
            .maybe_escalate(&case, &capsule(7), &local, Some(&double), 1_000)
            .unwrap();
        assert_eq!(
            again,
            EscalationOutcome::AlreadyTracked {
                state: CaseState::Preserved(PreserveReason::AgentAbsent)
            }
        );
        assert_eq!(double.calls(), 0);
        assert_eq!(ledger.counters().deduplicated, 1);
    }

    #[test]
    fn cancelacion_no_inicia_turno_y_descarta_tardia() {
        // AC3 + cancelacion: tras cancelar, completar no
        // llama al agente (ningun turno nuevo), libera la
        // reserva y la notificacion es session/cancel sin id.
        let case = caso(7);
        let double = answering_double();
        let mut ledger = nuevo_ledger();
        let begun = ledger.begin(&case, &capsule(7), true, 1_000).unwrap();
        let EscalationOutcome::Pending(pending) = begun else {
            panic!("pending esperado: {begun:?}");
        };
        let note = ledger
            .cancel("case-1", double.session_id())
            .expect("cancelacion pendiente");
        assert!(note.contains("\"method\":\"session/cancel\""), "{note}");
        assert!(
            note.contains("\"sessionId\":\"system2-double-session\""),
            "{note}"
        );
        assert!(!note.contains("\"id\":"), "{note}");
        assert!(ledger.cancel("case-1", double.session_id()).is_none());
        let out = ledger.complete(&pending, &double, 1_000).unwrap();
        assert_eq!(
            out,
            EscalationOutcome::LateDiscarded {
                reason: "cancelled"
            }
        );
        assert_eq!(double.calls(), 0);
        let counters = ledger.counters();
        assert_eq!(counters.cancelled, 1);
        assert_eq!(counters.late_discarded, 1);
        assert_eq!(counters.calls_made, 0);
        assert_eq!(counters.context_bytes, 0);
        assert_eq!(ledger.state_of("case-1"), Some(CaseState::Cancelled));
    }

    #[test]
    fn tardia_tras_resolver_no_modifica_estado() {
        // AC3: una respuesta sobre otra revision que llega
        // tras resolver se cuenta como obsoleta y los
        // candidatos vigentes quedan intactos.
        let case = caso(7);
        let local = ambiguous_local(&case);
        let double = answering_double();
        let mut ledger = nuevo_ledger();
        let resolved = ledger
            .maybe_escalate(&case, &capsule(7), &local, Some(&double), 1_000)
            .unwrap();
        assert!(resolved.is_answered());
        let vigentes = ledger.candidates_of("case-1");
        assert_eq!(vigentes.len(), 1);
        let late = BatchOutcome {
            provider_id: DOUBLE_PROVIDER_ID.to_string(),
            provider_version: DOUBLE_PROVIDER_VERSION,
            computed_revision: 6,
            answered_at_ms: 1_500,
            expires_at_ms: 61_000,
            cost_units: 9,
            answers: vec![crate::decision::QuestionAnswer {
                question_id: "q1".to_string(),
                outcome: crate::decision::QuestionOutcome::Answered {
                    value: AnswerValue::Bool { p_true: pm(100) },
                    calibration: Calibration::Unknown,
                },
            }],
        };
        let out = ledger.apply_late("case-1", late, 1_500).unwrap();
        assert_eq!(
            out,
            EscalationOutcome::LateDiscarded {
                reason: "already_resolved"
            }
        );
        assert_eq!(ledger.candidates_of("case-1"), vigentes);
        assert_eq!(ledger.state_of("case-1"), Some(CaseState::Resolved));
        let counters = ledger.counters();
        assert_eq!(counters.late_discarded, 1);
        assert_eq!(counters.decision.stale_batches, 1);
        assert_eq!(counters.calls_made, 1);
    }

    #[test]
    fn revision_obsoleta_y_plazo_descartan_el_lote() {
        // AC3 en la llamada vigente: revision calculada
        // distinta o respuesta tras el plazo descartan el
        // lote entero (contadores de BEG-127) y conservan
        // la incertidumbre, con la llamada ya gastada.
        let case = caso(7);
        let local = ambiguous_local(&case);
        let stale_double = answering_double().with_computed_revision(6);
        let mut ledger = nuevo_ledger();
        let out = ledger
            .maybe_escalate(&case, &capsule(7), &local, Some(&stale_double), 1_000)
            .unwrap();
        assert_eq!(
            out,
            EscalationOutcome::Preserved {
                reason: PreserveReason::BatchDiscarded
            }
        );
        assert_eq!(ledger.counters().decision.stale_batches, 1);
        assert_eq!(ledger.counters().calls_made, 1);
        assert!(out.candidates().is_empty());

        let slow_double = answering_double().with_latency_ms(1_500);
        let mut ledger = nuevo_ledger();
        let out = ledger
            .maybe_escalate(&case, &capsule(7), &local, Some(&slow_double), 1_000)
            .unwrap();
        assert_eq!(
            out,
            EscalationOutcome::Preserved {
                reason: PreserveReason::BatchDiscarded
            }
        );
        assert_eq!(ledger.counters().decision.timeout_batches, 1);
        assert_eq!(ledger.counters().preserved_batch_discarded, 1);
    }

    #[test]
    fn abstencion_system2_conserva_incertidumbre() {
        // El agente puede abstenerse (BEG-127): no es una
        // respuesta y la incertidumbre queda declarada.
        let case = caso(7);
        let local = ambiguous_local(&case);
        let double = ScriptedSystem2Agent::new().script(
            "q1",
            ScriptedAnswer::Abstained {
                reason: AbstainReason::OutOfScope,
                cost_units: 1,
            },
        );
        let mut ledger = nuevo_ledger();
        let out = ledger
            .maybe_escalate(&case, &capsule(7), &local, Some(&double), 1_000)
            .unwrap();
        assert_eq!(
            out,
            EscalationOutcome::Preserved {
                reason: PreserveReason::System2Abstained
            }
        );
        assert!(!out.is_answered());
        assert_eq!(ledger.counters().decision.abstained, 1);
        assert_eq!(ledger.counters().preserved_system2_abstained, 1);
        assert_eq!(double.calls(), 1);
    }

    #[test]
    fn presupuesto_de_llamadas_y_bytes() {
        // Presupuesto acotado y contado: bytes por llamada,
        // llamadas totales y politica invalida declarada.
        let case = caso(7);
        let local = ambiguous_local(&case);
        let double = answering_double();
        let tight_bytes = EscalationPolicy {
            max_context_bytes_per_call: 1,
            ..EscalationPolicy::default()
        };
        let mut ledger = EscalationLedger::new(tight_bytes).unwrap();
        let out = ledger
            .maybe_escalate(&case, &capsule(7), &local, Some(&double), 1_000)
            .unwrap();
        assert_eq!(
            out,
            EscalationOutcome::Preserved {
                reason: PreserveReason::OverBudgetBytes
            }
        );
        assert_eq!(ledger.counters().rejected_over_budget_bytes, 1);
        assert_eq!(double.calls(), 0);

        let tight_calls = EscalationPolicy {
            max_calls_total: 1,
            ..EscalationPolicy::default()
        };
        let mut ledger = EscalationLedger::new(tight_calls).unwrap();
        let first = ledger
            .maybe_escalate(&case, &capsule(7), &local, Some(&double), 1_000)
            .unwrap();
        assert!(first.is_answered());
        let mut second_case = caso(8);
        second_case.case_id = "case-2".to_string();
        let second_local = ambiguous_local(&second_case);
        let out = ledger
            .maybe_escalate(
                &second_case,
                &capsule(8),
                &second_local,
                Some(&double),
                1_000,
            )
            .unwrap();
        assert_eq!(
            out,
            EscalationOutcome::Preserved {
                reason: PreserveReason::OverBudgetCalls
            }
        );
        assert_eq!(ledger.counters().rejected_over_budget_calls, 1);
        assert_eq!(ledger.counters().calls_made, 1);
        assert_eq!(double.calls(), 1);

        let invalid = EscalationPolicy {
            max_calls_total: 0,
            ..EscalationPolicy::default()
        };
        assert_eq!(
            EscalationLedger::new(invalid).err(),
            Some("presupuesto_invalido")
        );
    }

    #[test]
    fn contexto_minimo_solo_referenciados() {
        // El prompt lleva el resumen referenciado con nivel+
        // base; lo demas (otros items y todo detalle) no sale.
        let case = caso(7);
        let double = answering_double();
        let mut ledger = nuevo_ledger();
        let begun = ledger.begin(&case, &capsule(7), true, 1_000).unwrap();
        let EscalationOutcome::Pending(pending) = begun else {
            panic!("pending esperado");
        };
        assert_eq!(pending.items_included, 1);
        assert_eq!(pending.items_omitted, 2);
        let expected_bytes = capsule(7).item("e-1").unwrap().summary_json().len();
        assert_eq!(pending.context_bytes, expected_bytes);
        let out = ledger.complete(&pending, &double, 1_000).unwrap();
        assert!(out.is_answered());
        let prompts = double.prompts();
        assert_eq!(prompts.len(), 1);
        let prompt = &prompts[0];
        assert!(prompt.contains("MARCA-UNO"), "{prompt}");
        assert!(prompt.contains("\"level\":\"observed\""), "{prompt}");
        assert!(prompt.contains("situation.feed"), "{prompt}");
        assert!(!prompt.contains("MARCA-DOS"), "{prompt}");
        assert!(!prompt.contains("MARCA-NO-REFERENCIADA"), "{prompt}");
        assert!(!prompt.contains("DETALLE-NO-ESCALAR"), "{prompt}");
        assert!(!prompt.contains("\"detail\""), "{prompt}");
    }

    #[test]
    fn contexto_insuficiente_o_no_resuelto_preserva() {
        // Sin referencia, con referencia ausente o con base
        // distinta a la declarada no se escala nada.
        let double = answering_double();
        let mut sin_contexto = caso(7);
        sin_contexto.batch.questions = vec![question("q1", None)];
        sin_contexto.case_id = "case-sin".to_string();
        let mut ledger = nuevo_ledger();
        let out = ledger
            .begin(&sin_contexto, &capsule(7), true, 1_000)
            .unwrap();
        assert_eq!(
            out,
            EscalationOutcome::Preserved {
                reason: PreserveReason::InsufficientContext
            }
        );

        let mut ausente = caso(7);
        ausente.batch.questions = vec![question("q1", Some("e-999"))];
        ausente.case_id = "case-ausente".to_string();
        let out = ledger.begin(&ausente, &capsule(7), true, 1_000).unwrap();
        assert_eq!(
            out,
            EscalationOutcome::Preserved {
                reason: PreserveReason::ContextRefMissing
            }
        );

        let mut base_cruzada = caso(7);
        base_cruzada.batch.questions = vec![DecisionQuestion {
            id: "q1".to_string(),
            ask: DecisionAsk {
                rule_id: RULE.to_string(),
                kind: QuestionKind::Bool,
            },
            context: Some(CapsuleContextRef {
                reference: "e-1".to_string(),
                level: ObservationLevel::Observed,
                basis: BasisRef::source("health.process_psi"),
            }),
        }];
        base_cruzada.case_id = "case-cruzada".to_string();
        let out = ledger
            .begin(&base_cruzada, &capsule(7), true, 1_000)
            .unwrap();
        assert_eq!(
            out,
            EscalationOutcome::Preserved {
                reason: PreserveReason::ContextRefMissing
            }
        );
        assert_eq!(double.calls(), 0);
        let counters = ledger.counters();
        assert_eq!(counters.preserved_insufficient_context, 1);
        assert_eq!(counters.preserved_context_ref_missing, 2);
        assert_eq!(counters.calls_made, 0);
    }

    #[test]
    fn autoridad_del_turno_intacta() {
        // La autoridad humana del turno (BEG-022) no se toca:
        // ni begin ni complete ni cancel la consultan.
        use crate::turn::TurnManager;
        use std::time::Instant;
        let t0 = Instant::now();
        let mut turns = TurnManager::new("destino".to_string());
        turns
            .grant(t0, "humana", "accion-demo", 7, 7, Some(4242), 30_000)
            .unwrap();
        let before = turns.status(t0, 7).0.to_json();
        assert!(before.contains("\"holder\":\"humana\""), "{before}");

        let case = caso(7);
        let local = ambiguous_local(&case);
        let double = answering_double();
        let mut ledger = nuevo_ledger();
        let out = ledger
            .maybe_escalate(&case, &capsule(7), &local, Some(&double), 1_000)
            .unwrap();
        assert!(out.is_answered());
        let mut otro = caso(8);
        otro.case_id = "case-2".to_string();
        let begun = ledger.begin(&otro, &capsule(8), true, 1_000).unwrap();
        assert!(matches!(begun, EscalationOutcome::Pending(_)));
        assert!(ledger.cancel("case-2", double.session_id()).is_some());

        let after = turns.status(t0, 7).0.to_json();
        assert_eq!(before, after);
    }

    #[test]
    fn registro_acotado_con_expulsion_contada() {
        // Memoria acotada: a lo sumo `max_tracked_cases`, con
        // la expulsion FIFO de terminales contada.
        let policy = EscalationPolicy {
            max_tracked_cases: 2,
            ..EscalationPolicy::default()
        };
        let mut ledger = EscalationLedger::new(policy).unwrap();
        for revision in [7u64, 8, 9] {
            let mut case = caso(revision);
            case.case_id = format!("case-{revision}");
            let out = ledger
                .begin(&case, &capsule(revision), false, 1_000)
                .unwrap();
            assert_eq!(
                out,
                EscalationOutcome::Preserved {
                    reason: PreserveReason::AgentAbsent
                }
            );
        }
        assert_eq!(ledger.tracked_len(), 2);
        assert_eq!(ledger.counters().evicted_cases, 1);
        assert_eq!(ledger.state_of("case-7"), None);
        assert_eq!(
            ledger.state_of("case-9"),
            Some(CaseState::Preserved(PreserveReason::AgentAbsent))
        );
    }

    #[test]
    fn parcial_local_una_de_tres_no_resuelve_y_escala_acotado() {
        // AC3 (auditoria BEG-139): 1 respuesta de 3 con dos
        // obligatorias desconocidas NO es LocalResolved
        // (antes `answers_applied > 0` lo cerraba) y el
        // escalado lleva solo lo pendiente: q2 y q3, sin el
        // contexto ya contestado de q1.
        let case = caso_auditoria();
        let local = parcial_local_auditoria(&case);
        assert_eq!(route(&case, &local), Route::Escalate);
        let pending = pending_mandatory_questions(&case, &local);
        let pending_ids: Vec<&str> = pending.iter().map(|q| q.id.as_str()).collect();
        assert_eq!(pending_ids, vec!["q2", "q3"]);

        let double = doble_responde(&["q2", "q3"], 2);
        let mut ledger = nuevo_ledger();
        let out = ledger
            .maybe_escalate(&case, &capsule(7), &local, Some(&double), 1_000)
            .unwrap();
        assert!(out.is_answered(), "{}", out.to_json());
        let ids: Vec<&str> = out
            .candidates()
            .iter()
            .map(|candidate| candidate.question_id.as_str())
            .collect();
        assert_eq!(ids, vec!["q2", "q3"]);
        assert_eq!(double.calls(), 1);
        let prompts = double.prompts();
        assert_eq!(prompts.len(), 1);
        let prompt = &prompts[0];
        assert!(prompt.contains("id=q2"), "{prompt}");
        assert!(prompt.contains("id=q3"), "{prompt}");
        assert!(!prompt.contains("id=q1"), "{prompt}");
        assert!(prompt.contains("MARCA-DOS"), "{prompt}");
        assert!(!prompt.contains("MARCA-UNO"), "{prompt}");
        let counters = ledger.counters();
        assert_eq!(counters.local_resolved, 0);
        assert_eq!(counters.partial_local, 1);
        assert_eq!(counters.escalated_questions, 2);
        assert_eq!(counters.escalations_begun, 1);
        assert_eq!(counters.calls_made, 1);
        assert_eq!(counters.resolved, 1);
        assert_eq!(counters.decision.cost_units, 4);
        let expected_bytes = capsule(7).item("e-2").unwrap().summary_json().len()
            + capsule(7).item("x-9").unwrap().summary_json().len();
        assert_eq!(counters.context_bytes, expected_bytes as u64);
        assert_eq!(ledger.state_of("case-1"), Some(CaseState::Resolved));
        let counters_json = counters.to_json();
        assert!(
            counters_json.contains("\"partial_local\":1"),
            "{counters_json}"
        );
        assert!(
            counters_json.contains("\"escalated_questions\":2"),
            "{counters_json}"
        );
        // Repetir el mismo caso con el mismo informe parcial
        // deduplica sin volver a contar la parcial ni llamar.
        let again = ledger
            .maybe_escalate(&case, &capsule(7), &local, Some(&double), 1_000)
            .unwrap();
        assert_eq!(
            again,
            EscalationOutcome::AlreadyTracked {
                state: CaseState::Resolved
            }
        );
        assert_eq!(ledger.counters().partial_local, 1);
        assert_eq!(ledger.counters().deduplicated, 1);
        assert_eq!(double.calls(), 1);
    }

    #[test]
    fn complementaria_pendiente_no_bloquea_resolucion_local() {
        // AC1: obligatoria contestada y complementaria
        // abstenida en local resuelve sin escalar nada.
        let case = caso_clasificado(
            7,
            vec![question("q1", Some("e-1")), question("q2", Some("e-2"))],
            vec![
                clasificacion("q1", QuestionObligation::Mandatory),
                clasificacion("q2", QuestionObligation::Complementary),
            ],
        );
        let provider = SimulatedProvider::new("simulated", 1)
            .script(
                "q1",
                ScriptedAnswer::Answered {
                    value: AnswerValue::Bool { p_true: pm(700) },
                    calibration: Calibration::Unknown,
                    cost_units: 1,
                },
            )
            .script(
                "q2",
                ScriptedAnswer::Abstained {
                    reason: AbstainReason::OutOfScope,
                    cost_units: 0,
                },
            );
        let local = evaluate(&provider, &case.batch, 1_000).expect("evaluacion local");
        assert_eq!(local.counters.answers_applied, 1);
        assert_eq!(local.counters.abstained, 1);
        assert_eq!(route(&case, &local), Route::LocalResolved);
        assert!(pending_mandatory_questions(&case, &local).is_empty());
        let double = doble_responde(&["q1", "q2"], 5);
        let mut ledger = nuevo_ledger();
        let out = ledger
            .maybe_escalate(&case, &capsule(7), &local, Some(&double), 1_000)
            .unwrap();
        assert_eq!(out, EscalationOutcome::LocalResolved);
        assert_eq!(double.calls(), 0);
        let counters = ledger.counters();
        assert_eq!(counters.local_resolved, 1);
        assert_eq!(counters.partial_local, 0);
        assert_eq!(counters.escalated_questions, 0);
        assert_eq!(counters.calls_made, 0);
        assert_eq!(ledger.tracked_len(), 0);
    }

    #[test]
    fn escala_solo_obligatorias_pendientes_no_complementarias() {
        // AC2: con q1 obligatoria ya contestada, q2
        // complementaria pendiente y q3 obligatoria
        // pendiente, el escalado lleva solo q3 — ni la
        // contestada ni la complementaria vuelven a
        // preguntarse, aunque el guion del doble las sepa.
        let case = caso_clasificado(
            7,
            vec![
                question("q1", Some("e-1")),
                question("q2", Some("e-2")),
                question("q3", Some("x-9")),
            ],
            vec![
                clasificacion("q1", QuestionObligation::Mandatory),
                clasificacion("q2", QuestionObligation::Complementary),
                clasificacion("q3", QuestionObligation::Mandatory),
            ],
        );
        let provider = SimulatedProvider::new("simulated", 1)
            .script(
                "q1",
                ScriptedAnswer::Answered {
                    value: AnswerValue::Bool { p_true: pm(700) },
                    calibration: Calibration::Unknown,
                    cost_units: 1,
                },
            )
            .script(
                "q2",
                ScriptedAnswer::Abstained {
                    reason: AbstainReason::OutOfScope,
                    cost_units: 0,
                },
            )
            .script(
                "q3",
                ScriptedAnswer::Abstained {
                    reason: AbstainReason::OutOfScope,
                    cost_units: 0,
                },
            );
        let local = evaluate(&provider, &case.batch, 1_000).expect("evaluacion local");
        assert_eq!(route(&case, &local), Route::Escalate);
        let double = doble_responde(&["q1", "q2", "q3"], 4);
        let mut ledger = nuevo_ledger();
        let out = ledger
            .maybe_escalate(&case, &capsule(7), &local, Some(&double), 1_000)
            .unwrap();
        assert!(out.is_answered(), "{}", out.to_json());
        let ids: Vec<&str> = out
            .candidates()
            .iter()
            .map(|candidate| candidate.question_id.as_str())
            .collect();
        assert_eq!(ids, vec!["q3"]);
        let prompt = &double.prompts()[0];
        assert!(prompt.contains("id=q3"), "{prompt}");
        assert!(!prompt.contains("id=q1"), "{prompt}");
        assert!(!prompt.contains("id=q2"), "{prompt}");
        assert!(!prompt.contains("MARCA-UNO"), "{prompt}");
        assert!(!prompt.contains("MARCA-DOS"), "{prompt}");
        let counters = ledger.counters();
        assert_eq!(counters.partial_local, 1);
        assert_eq!(counters.escalated_questions, 1);
        assert_eq!(counters.decision.cost_units, 4);
        let expected_bytes = capsule(7).item("x-9").unwrap().summary_json().len();
        assert_eq!(counters.context_bytes, expected_bytes as u64);
    }

    #[test]
    fn respuesta_parcial_system2_no_resuelve() {
        // La misma cobertura en `complete`: System 2
        // contesta 1 de las 2 obligatorias escaladas y se
        // abstiene en la otra; el caso no es Resolved y el
        // candidato parcial no se promueve.
        let case = caso_clasificado(
            7,
            vec![question("q1", Some("e-1")), question("q2", Some("e-2"))],
            vec![
                clasificacion("q1", QuestionObligation::Mandatory),
                clasificacion("q2", QuestionObligation::Mandatory),
            ],
        );
        let provider = SimulatedProvider::new("simulated", 1)
            .script(
                "q1",
                ScriptedAnswer::Abstained {
                    reason: AbstainReason::OutOfScope,
                    cost_units: 0,
                },
            )
            .script(
                "q2",
                ScriptedAnswer::Abstained {
                    reason: AbstainReason::OutOfScope,
                    cost_units: 0,
                },
            );
        let local = evaluate(&provider, &case.batch, 1_000).expect("evaluacion local");
        assert_eq!(local.counters.answers_applied, 0);
        assert_eq!(local.counters.abstained, 2);
        let double = doble_responde(&["q1"], 3).script(
            "q2",
            ScriptedAnswer::Abstained {
                reason: AbstainReason::OutOfScope,
                cost_units: 1,
            },
        );
        let mut ledger = nuevo_ledger();
        let out = ledger
            .maybe_escalate(&case, &capsule(7), &local, Some(&double), 1_000)
            .unwrap();
        assert_eq!(
            out,
            EscalationOutcome::Preserved {
                reason: PreserveReason::System2Abstained
            }
        );
        assert!(!out.is_answered());
        assert!(out.candidates().is_empty());
        assert!(ledger.candidates_of("case-1").is_empty());
        assert_eq!(
            ledger.state_of("case-1"),
            Some(CaseState::Preserved(PreserveReason::System2Abstained))
        );
        let counters = ledger.counters();
        assert_eq!(counters.resolved, 0);
        assert_eq!(counters.partial_local, 0);
        assert_eq!(counters.escalated_questions, 2);
        assert_eq!(counters.preserved_system2_abstained, 1);
        assert_eq!(counters.decision.answers_applied, 1);
        assert_eq!(counters.decision.abstained, 1);
        assert_eq!(counters.calls_made, 1);
    }

    #[test]
    fn begin_directo_escala_solo_obligatorias() {
        // AC2 en la entrada directa: sin informe local,
        // `begin` escala las obligatorias y declara el
        // alcance en `question_ids` y en su JSON.
        let case = caso_clasificado(
            7,
            vec![question("q1", Some("e-1")), question("q2", Some("e-2"))],
            vec![
                clasificacion("q1", QuestionObligation::Mandatory),
                clasificacion("q2", QuestionObligation::Complementary),
            ],
        );
        let mut ledger = nuevo_ledger();
        let begun = ledger.begin(&case, &capsule(7), true, 1_000).unwrap();
        let EscalationOutcome::Pending(pending) = &begun else {
            panic!("pending esperado: {begun:?}");
        };
        assert_eq!(pending.question_ids, vec!["q1".to_string()]);
        assert_eq!(pending.items_included, 1);
        assert!(
            pending.prompt_text.contains("id=q1"),
            "{}",
            pending.prompt_text
        );
        assert!(
            !pending.prompt_text.contains("id=q2"),
            "{}",
            pending.prompt_text
        );
        assert!(
            !pending.prompt_text.contains("MARCA-DOS"),
            "{}",
            pending.prompt_text
        );
        let json = begun.to_json();
        assert!(json.contains("\"questions\":[\"q1\"]"), "{json}");
        assert_eq!(ledger.counters().escalated_questions, 1);
        assert_eq!(ledger.counters().partial_local, 0);
    }

    #[test]
    fn clasificacion_invalida_declarada() {
        // AC1: sin cobertura exacta o sin obligatorias el
        // caso ni siquiera se valida, y `begin` lo declara
        // con error en vez de escalar o resolver a ciegas.
        let mut sin_clasificar = caso(7);
        sin_clasificar.classifications.clear();
        assert_eq!(sin_clasificar.validate(), Err("clasificacion_invalida"));

        let mut todas_complementarias = caso(7);
        todas_complementarias.classifications =
            vec![clasificacion("q1", QuestionObligation::Complementary)];
        assert_eq!(
            todas_complementarias.validate(),
            Err("clasificacion_invalida")
        );

        let mut duplicada = caso(7);
        duplicada.classifications = vec![
            clasificacion("q1", QuestionObligation::Mandatory),
            clasificacion("q1", QuestionObligation::Mandatory),
        ];
        assert_eq!(duplicada.validate(), Err("clasificacion_invalida"));

        let mut ajena = caso(7);
        ajena.classifications = vec![
            clasificacion("q1", QuestionObligation::Mandatory),
            clasificacion("qx", QuestionObligation::Mandatory),
        ];
        assert_eq!(ajena.validate(), Err("clasificacion_invalida"));

        let mut falta_una = caso_auditoria();
        falta_una.classifications.retain(|c| c.question_id != "q3");
        assert_eq!(falta_una.validate(), Err("clasificacion_invalida"));

        let mut ledger = nuevo_ledger();
        assert_eq!(
            ledger.begin(&sin_clasificar, &capsule(7), true, 1_000),
            Err("clasificacion_invalida")
        );
        assert_eq!(ledger.tracked_len(), 0);
        assert_eq!(ledger.counters().escalated_questions, 0);
    }
}
