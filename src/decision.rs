//! Contrato agnostico `DecisionProvider` para decisiones
//! probabilisticas tipadas en Reflex (BEG-127).
//!
//! Que es: un sobre tipado para pedir a un proveedor que
//! estime algo que el motor determinista de Reflex (BEG-126)
//! no puede decidir por regla —un booleano probabilistico,
//! una eleccion entre opciones, una puntuacion o una
//! localizacion opcional— agrupando preguntas independientes
//! en un solo lote ([`DecisionBatch`]). La referencia
//! arquitectonica central de este contrato es Jev (TypeSafe
//! System One): decisiones tipadas con distribucion, version,
//! revision, TTL, coste y **abstencion**. El contrato es
//! agnostico al proveedor: un proveedor local determinista o
//! simulado lo ocupa igual que uno externo; comparar Jev con
//! el local es BEG-128, no esta tarea. Aqui no hay ningun
//! proveedor real, ninguna llamada de red y ninguna credencial.
//!
//! Invariante innegociable: una salida probabilistica NUNCA
//! se convierte en hecho verificado ni en permiso de
//! actuacion. Sale como candidato **deducido**
//! ([`DecisionCandidate`]: nivel `deduced`, base
//! `BasisRef::Rule` al proveedor y su version,
//! `decision.<proveedor>@v<version>`, registrada en
//! `ontology::BASIS_REGISTRY` como en BEG-112), con su
//! probabilidad y su calibracion declaradas o desconocidas
//! honestamente ([`Calibration::Unknown`]) —jamas inventadas—
//! y con marcas explicitas `verified:false` y
//! `permission:false` en su JSON.
//!
//! El proveedor solo se consulta donde una regla declarada
//! lo pide: cada pregunta nace de un [`DecisionAsk`] cuya
//! regla ha de resolver como `BasisKind::Rule` en el
//! registro (las de Reflex de BEG-126, por ejemplo), y el
//! contexto que se pregunta viaja como referencia a un item
//! de capsula (BEG-124) con su nivel y su base ya
//! clasificados, nunca como texto libre.
//!
//! Descarte honesto y contado: [`evaluate`] aplica la
//! respuesta solo si el proveedor coincide con el sobre
//! declarado, la respuesta se calculo sobre la revision
//! esperada (una respuesta sobre una revision vieja se
//! descarta: `stale_batches`), llego a tiempo
//! (`answered_at_ms <= deadline_ms`; la frontera inclusiva
//! aplica) y sigue vigente (TTL tipado en ms monotonicos:
//! `now_ms <= expires_at_ms`). La abstencion del proveedor
//! por pregunta no rompe ni bloquea la regla: se cuenta
//! (`abstained`) y las demas preguntas del lote siguen. Sin
//! disco y sin dependencias nuevas; memoria acotada por
//! `MAX_QUESTIONS_PER_BATCH` y `MAX_OPTIONS`.

#![allow(dead_code)]

use std::cell::Cell;
use std::collections::{BTreeMap, HashSet};

use crate::evidence::json_string;
use crate::ontology::{basis_registration, BasisKind, BasisRef, Classified, ObservationLevel};

/// Preguntas maximas en un lote: el lote es la unidad de
/// una llamada al proveedor.
pub const MAX_QUESTIONS_PER_BATCH: usize = 64;
/// Opciones maximas de una eleccion.
pub const MAX_OPTIONS: usize = 16;
/// Longitud maxima de identificadores y referencias.
pub const MAX_ID_LEN: usize = 64;

/// Nombre propio del sobre de candidatos. Sin literal de
/// tarea en el payload (contrato BEG-113).
pub const DECISION_SCHEMA: &str = "begira-decision-candidate";
/// Version del esquema de candidato emitido aqui.
pub const DECISION_SCHEMA_VERSION: u32 = 1;

fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_ID_LEN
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

/// Probabilidad expresada en permilles (0..=1000): el tipo
/// hace imposible representar fuera de rango, asi que una
/// distribucion solo puede fallar por suma u opciones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Permille(u32);

impl Permille {
    pub const ZERO: Self = Permille(0);
    pub const FULL: Self = Permille(1000);

    pub fn new(value: u32) -> Option<Self> {
        if value <= 1000 {
            Some(Permille(value))
        } else {
            None
        }
    }

    pub fn value(self) -> u32 {
        self.0
    }
}

/// Calibracion declarada de la probabilidad: cuanto vale la
/// propia estimacion del proveedor. `Unknown` es honesto:
/// se declara desconocida, nunca se rellena con un numero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Calibration {
    Declared(Permille),
    Unknown,
}

impl Calibration {
    pub fn to_json(&self) -> String {
        match self {
            Calibration::Declared(p) => {
                format!("{{\"state\":\"declared\",\"permille\":{}}}", p.value())
            }
            Calibration::Unknown => "{\"state\":\"unknown\"}".to_string(),
        }
    }
}

/// Motivo cerrado de abstencion de un proveedor ante una
/// pregunta. Abstenerse es un resultado legitimo: no sale
/// candidato y la regla que pregunto queda intacta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AbstainReason {
    /// La pregunta no trae el contexto de capsula necesario.
    InsufficientContext,
    /// La pregunta esta fuera del alcance declarado.
    OutOfScope,
    /// El proveedor simulado no tenia respuesta programada.
    NotProgrammed,
}

impl AbstainReason {
    pub fn as_str(self) -> &'static str {
        match self {
            AbstainReason::InsufficientContext => "insufficient_context",
            AbstainReason::OutOfScope => "out_of_scope",
            AbstainReason::NotProgrammed => "not_programmed",
        }
    }
}

/// Clase de pregunta probabilistica declarada por una regla.
/// La localizacion es opcional por construccion: es una
/// clase mas, y abstenerse ante ella deja el resto del lote
/// intacto.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuestionKind {
    /// Booleano probabilistico: la respuesta es `p_true`.
    Bool,
    /// Eleccion: la respuesta reparte 1000 permilles entre
    /// las opciones declaradas.
    Choice { options: Vec<String> },
    /// Puntuacion dentro de `[min, max]` declarados, con la
    /// confianza del proveedor en el propio valor.
    Score { min: i64, max: i64 },
    /// Localizacion opcional: un punto en permilles del
    /// marco (x, y en 0..=1000).
    Locate,
}

impl QuestionKind {
    pub fn label(&self) -> &'static str {
        match self {
            QuestionKind::Bool => "bool",
            QuestionKind::Choice { .. } => "choice",
            QuestionKind::Score { .. } => "score",
            QuestionKind::Locate => "locate",
        }
    }

    fn validate(&self) -> Result<(), &'static str> {
        match self {
            QuestionKind::Bool | QuestionKind::Locate => Ok(()),
            QuestionKind::Choice { options } => {
                if options.len() < 2 || options.len() > MAX_OPTIONS {
                    return Err("opciones_invalidas");
                }
                let mut seen: HashSet<&str> = HashSet::new();
                for option in options {
                    if !valid_id(option) || !seen.insert(option.as_str()) {
                        return Err("opciones_invalidas");
                    }
                }
                Ok(())
            }
            QuestionKind::Score { min, max } => {
                if min >= max {
                    return Err("rango_invalido");
                }
                Ok(())
            }
        }
    }
}

/// Valor tipado de una respuesta aplicada. El tipo de la
/// variante ha de corresponder a la clase de la pregunta:
/// lo impone `validate_against`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnswerValue {
    Bool {
        p_true: Permille,
    },
    Choice {
        distribution: Vec<(String, Permille)>,
    },
    Score {
        value: i64,
        confidence: Permille,
    },
    Locate {
        x: Permille,
        y: Permille,
    },
}

impl AnswerValue {
    pub fn to_json(&self) -> String {
        match self {
            AnswerValue::Bool { p_true } => {
                format!("{{\"p_true_permille\":{}}}", p_true.value())
            }
            AnswerValue::Choice { distribution } => {
                let rows: Vec<String> = distribution
                    .iter()
                    .map(|(option, p)| {
                        format!(
                            "{{\"option\":{},\"permille\":{}}}",
                            json_string(option),
                            p.value()
                        )
                    })
                    .collect();
                format!("{{\"distribution\":[{}]}}", rows.join(","))
            }
            AnswerValue::Score { value, confidence } => {
                format!(
                    "{{\"value\":{},\"confidence_permille\":{}}}",
                    value,
                    confidence.value()
                )
            }
            AnswerValue::Locate { x, y } => {
                format!(
                    "{{\"x_permille\":{},\"y_permille\":{}}}",
                    x.value(),
                    y.value()
                )
            }
        }
    }

    /// Suma de una distribucion de eleccion; `None` fuera de
    /// esa variante.
    pub fn distribution_sum(&self) -> Option<u32> {
        match self {
            AnswerValue::Choice { distribution } => {
                Some(distribution.iter().map(|(_, p)| p.value()).sum())
            }
            _ => None,
        }
    }

    fn validate_against(&self, kind: &QuestionKind) -> Result<(), &'static str> {
        match (kind, self) {
            (QuestionKind::Bool, AnswerValue::Bool { .. }) => Ok(()),
            (QuestionKind::Locate, AnswerValue::Locate { .. }) => Ok(()),
            (QuestionKind::Choice { options }, AnswerValue::Choice { distribution }) => {
                if distribution.is_empty() {
                    return Err("distribucion_vacia");
                }
                let mut seen: HashSet<&str> = HashSet::new();
                for (option, _) in distribution {
                    if !options.contains(option) {
                        return Err("opcion_no_declarada");
                    }
                    if !seen.insert(option.as_str()) {
                        return Err("distribucion_duplicada");
                    }
                }
                if self.distribution_sum() != Some(1000) {
                    return Err("distribucion_no_suma_1000");
                }
                Ok(())
            }
            (QuestionKind::Score { min, max }, AnswerValue::Score { value, .. }) => {
                if value < min || value > max {
                    return Err("puntaje_fuera_de_rango");
                }
                Ok(())
            }
            _ => Err("tipo_no_corresponde"),
        }
    }
}

/// Referencia al contexto preguntado: un item de capsula
/// (BEG-124) con su nivel y su base. El par nivel/base se
/// contrasta con la frontera de ontology en la validacion
/// del lote; un par cruzado (p. ej. `observed` con base de
/// regla) rechaza el lote antes de llamar al proveedor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapsuleContextRef {
    pub reference: String,
    pub level: ObservationLevel,
    pub basis: BasisRef,
}

impl CapsuleContextRef {
    fn validate(&self) -> Result<(), &'static str> {
        if !valid_id(&self.reference) {
            return Err("contexto_invalido");
        }
        let classified = match self.level {
            ObservationLevel::Observed => Classified::observed((), self.basis.clone()).validate(),
            ObservationLevel::Deduced => Classified::deduced((), self.basis.clone()).validate(),
            ObservationLevel::Verified => Classified::verified((), self.basis.clone()).validate(),
        };
        classified.map_err(|_| "contexto_invalido")
    }
}

/// Declaracion de una regla que pide una decision
/// probabilistica: solo se pregunta donde una regla lo
/// declara, y esa regla ha de estar registrada como
/// `BasisKind::Rule` (las de Reflex, BEG-126).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionAsk {
    pub rule_id: String,
    pub kind: QuestionKind,
}

/// Una pregunta independiente dentro de un lote. Varias
/// preguntas asi declaradas viajan en una sola llamada al
/// proveedor ([`evaluate`] la hace exactamente una vez).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionQuestion {
    pub id: String,
    pub ask: DecisionAsk,
    /// Contexto de capsula preguntado; `None` declara que
    /// se pregunta sin capsula (un proveedor puede
    /// abstenerse por ello, y el local determinista lo hace).
    pub context: Option<CapsuleContextRef>,
}

/// Lote de preguntas independientes contra UNA revision
/// esperada, con plazo de respuesta en ms monotonicos
/// tipados (`issued_at_ms`/`deadline_ms`): nunca fechas
/// como texto libre. La revision es la de la situacion o
/// capsula preguntada («a fecha de»): una respuesta
/// calculada sobre otra revision se descarta.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionBatch {
    pub batch_id: String,
    pub expected_revision: u64,
    pub issued_at_ms: u64,
    pub deadline_ms: u64,
    pub questions: Vec<DecisionQuestion>,
}

impl DecisionBatch {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !valid_id(&self.batch_id) {
            return Err("identificador_invalido");
        }
        if self.questions.is_empty() {
            return Err("batch_vacio");
        }
        if self.questions.len() > MAX_QUESTIONS_PER_BATCH {
            return Err("batch_excedido");
        }
        if self.deadline_ms < self.issued_at_ms {
            return Err("plazo_invalido");
        }
        let mut ids: HashSet<&str> = HashSet::new();
        for question in &self.questions {
            if !valid_id(&question.id) {
                return Err("identificador_invalido");
            }
            if !ids.insert(question.id.as_str()) {
                return Err("pregunta_duplicada");
            }
            if !valid_id(&question.ask.rule_id)
                || basis_registration(BasisKind::Rule, &question.ask.rule_id).is_none()
            {
                return Err("base_no_registrada");
            }
            question.ask.kind.validate()?;
            if let Some(context) = &question.context {
                context.validate()?;
            }
        }
        Ok(())
    }
}

/// Resultado por pregunta dentro del sobre del proveedor:
/// respuesta aplicada o abstencion declarada.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuestionOutcome {
    Answered {
        value: AnswerValue,
        calibration: Calibration,
    },
    Abstained {
        reason: AbstainReason,
    },
}

/// Respuesta a una pregunta del lote, identificada por su id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestionAnswer {
    pub question_id: String,
    pub outcome: QuestionOutcome,
}

/// Sobre completo que devuelve un proveedor en una llamada:
/// identidad y version, revision sobre la que calculo,
/// instante de respuesta y caducidad (TTL) en ms
/// monotonicos, coste del lote en unidades declaradas por
/// el proveedor y una respuesta por pregunta. Es la
/// referencia de Jev hecha contrato: distribucion, version,
/// revision, TTL, coste y abstencion, sin atarse a Jev.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchOutcome {
    pub provider_id: String,
    pub provider_version: u32,
    pub computed_revision: u64,
    pub answered_at_ms: u64,
    pub expires_at_ms: u64,
    pub cost_units: u64,
    pub answers: Vec<QuestionAnswer>,
}

/// Proveedor de decisiones probabilisticas. Agnóstico a
/// proposito: nada en el sobre nombra a un proveedor
/// concreto, asi que un Jev futuro, el local determinista
/// de este modulo y el simulado de pruebas ocupan el mismo
/// contrato ante [`evaluate`].
pub trait DecisionProvider {
    /// Identidad estable del proveedor (sin espacios). Es
    /// parte de la base del candidato:
    /// `decision.<proveedor>@v<version>`.
    fn provider_id(&self) -> &str;
    /// Version del proveedor, entera y monotona por
    /// identidad: cambiar de version cambia la base.
    fn provider_version(&self) -> u32;
    /// Responde un lote entero en una llamada. Abstenerse
    /// por pregunta es un resultado legitimo del sobre.
    fn decide(&self, batch: &DecisionBatch) -> BatchOutcome;
}

/// Base tipada del candidato de un proveedor: referencia
/// `Rule` a `decision.<proveedor>@v<version>`. Como en
/// BEG-112, el registro es cerrado: un proveedor cuya base
/// no este registrada no produce candidatos (se cuenta en
/// `discarded_unregistered_basis`), nunca una base libre.
pub fn provider_basis(provider_id: &str, version: u32) -> BasisRef {
    BasisRef::rule(format!("decision.{provider_id}@v{version}"))
}

/// Candidato deducido de una respuesta aplicada. Nunca es
/// un hecho verificado ni un permiso: su nivel es siempre
/// `deduced`, su base la del proveedor y su version, y su
/// JSON lo declara con `verified:false` y
/// `permission:false`. El coste es el del lote que lo
/// produjo (`cost_units` del sobre), declarado tal cual.
#[derive(Clone, Debug, PartialEq)]
pub struct DecisionCandidate {
    pub question_id: String,
    pub rule_id: String,
    /// Etiqueta de la clase preguntada: `bool`, `choice`,
    /// `score` o `locate`.
    pub kind: String,
    pub level: ObservationLevel,
    pub basis: BasisRef,
    pub provider_id: String,
    pub provider_version: u32,
    /// Revision sobre la que se calculo la respuesta
    /// (validada igual a la esperada del lote).
    pub revision: u64,
    pub value: AnswerValue,
    pub calibration: Calibration,
    /// Instante monotonico de aplicacion.
    pub at_ms: u64,
    /// Caducidad declarada por el proveedor (TTL).
    pub expires_at_ms: u64,
    pub cost_units: u64,
}

impl DecisionCandidate {
    /// Contraste en frontera: nivel deducido, base del
    /// proveedor y su version, referencia registrada y
    /// distribucion integra si la hay.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.level != ObservationLevel::Deduced {
            return Err("nivel_no_deducido");
        }
        if self.basis.kind() != BasisKind::Rule
            || self.basis.id() != provider_basis(&self.provider_id, self.provider_version).id()
        {
            return Err("base_no_corresponde");
        }
        if let Some(sum) = self.value.distribution_sum() {
            if sum != 1000 {
                return Err("distribucion_invalida");
            }
        }
        Classified::deduced((), self.basis.clone()).validate()
    }

    /// Entrada clasificada para la exportacion comun de
    /// ontology: se lee siempre `deduced`, jamas verificado.
    pub fn as_entry(&self, name: &str) -> crate::ontology::ClassifiedEntry {
        Classified::deduced(self.to_json(), self.basis.clone()).to_entry(name)
    }

    pub fn to_json(&self) -> String {
        format!(
            "{{\"schema\":{},\"schema_version\":{},\"question\":{},\"rule\":{},\"kind\":{},\"level\":{},\"basis_kind\":{},\"basis_id\":{},\"basis\":{},\"provider\":{},\"provider_version\":{},\"revision\":{},\"value\":{},\"calibration\":{},\"at_ms\":{},\"expires_at_ms\":{},\"cost_units\":{},\"verified\":false,\"permission\":false}}",
            json_string(DECISION_SCHEMA),
            DECISION_SCHEMA_VERSION,
            json_string(&self.question_id),
            json_string(&self.rule_id),
            json_string(&self.kind),
            json_string(self.level.as_str()),
            json_string(self.basis.kind().as_str()),
            json_string(self.basis.id()),
            json_string(&self.basis.render()),
            json_string(&self.provider_id),
            self.provider_version,
            self.revision,
            self.value.to_json(),
            self.calibration.to_json(),
            self.at_ms,
            self.expires_at_ms,
            self.cost_units,
        )
    }
}

/// Contadores declarados del evaluador: todo descarte
/// cuenta, con su unidad en el nombre (lotes enteros en
/// `*_batches`, respuestas en el resto).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DecisionCounters {
    pub batches: u64,
    pub questions_asked: u64,
    pub answers_applied: u64,
    pub abstained: u64,
    pub discarded_invalid: u64,
    pub discarded_unknown_question: u64,
    pub discarded_unregistered_basis: u64,
    pub timeout_batches: u64,
    pub stale_batches: u64,
    pub expired_batches: u64,
    pub mismatch_batches: u64,
    pub cost_units: u64,
}

impl DecisionCounters {
    pub fn to_json(self) -> String {
        format!(
            "{{\"batches\":{},\"questions_asked\":{},\"answers_applied\":{},\"abstained\":{},\"discarded_invalid\":{},\"discarded_unknown_question\":{},\"discarded_unregistered_basis\":{},\"timeout_batches\":{},\"stale_batches\":{},\"expired_batches\":{},\"mismatch_batches\":{},\"cost_units\":{}}}",
            self.batches,
            self.questions_asked,
            self.answers_applied,
            self.abstained,
            self.discarded_invalid,
            self.discarded_unknown_question,
            self.discarded_unregistered_basis,
            self.timeout_batches,
            self.stale_batches,
            self.expired_batches,
            self.mismatch_batches,
            self.cost_units,
        )
    }
}

/// Informe de una evaluacion: candidatos aplicados,
/// contadores y coste declarado por el proveedor cuando el
/// sobre era suyo (0 si la identidad no coincidia: un sobre
/// ajeno no se cobra ni se aplica).
#[derive(Clone, Debug, PartialEq)]
pub struct EvaluationReport {
    pub candidates: Vec<DecisionCandidate>,
    pub counters: DecisionCounters,
}

/// Evalua un lote contra un proveedor en UNA llamada.
/// Orden de descarte (declarado): identidad del sobre,
/// revision calculada frente a esperada, llegada frente al
/// plazo, vigencia frente a `now_ms`, y por respuesta:
/// pregunta desconocida o duplicada, valor invalido para
/// la clase preguntada y base del proveedor no registrada.
/// La abstencion por pregunta solo se cuenta: nunca
/// invalida el lote ni a las demas preguntas. Fronteras
/// inclusivas: responder exactamente en el plazo aplica y
/// aplicar exactamente en la caducidad aplica.
pub fn evaluate<P: DecisionProvider + ?Sized>(
    provider: &P,
    batch: &DecisionBatch,
    now_ms: u64,
) -> Result<EvaluationReport, &'static str> {
    batch.validate()?;
    if now_ms < batch.issued_at_ms {
        return Err("reloj_no_monotono");
    }
    let outcome = provider.decide(batch);
    let mut counters = DecisionCounters {
        batches: 1,
        questions_asked: batch.questions.len() as u64,
        ..DecisionCounters::default()
    };
    if outcome.provider_id != provider.provider_id()
        || outcome.provider_version != provider.provider_version()
    {
        counters.mismatch_batches += 1;
        return Ok(EvaluationReport {
            candidates: Vec::new(),
            counters,
        });
    }
    counters.cost_units = outcome.cost_units;
    if outcome.computed_revision != batch.expected_revision {
        counters.stale_batches += 1;
        return Ok(EvaluationReport {
            candidates: Vec::new(),
            counters,
        });
    }
    if outcome.answered_at_ms > batch.deadline_ms {
        counters.timeout_batches += 1;
        return Ok(EvaluationReport {
            candidates: Vec::new(),
            counters,
        });
    }
    if now_ms > outcome.expires_at_ms {
        counters.expired_batches += 1;
        return Ok(EvaluationReport {
            candidates: Vec::new(),
            counters,
        });
    }
    let basis = provider_basis(&outcome.provider_id, outcome.provider_version);
    let basis_ok = basis_registration(BasisKind::Rule, basis.id()).is_some();
    let mut candidates: Vec<DecisionCandidate> = Vec::new();
    let mut seen_answers: HashSet<&str> = HashSet::new();
    for answer in &outcome.answers {
        let Some(question) = batch.questions.iter().find(|q| q.id == answer.question_id) else {
            counters.discarded_unknown_question += 1;
            continue;
        };
        if !seen_answers.insert(answer.question_id.as_str()) {
            counters.discarded_invalid += 1;
            continue;
        }
        match &answer.outcome {
            QuestionOutcome::Abstained { .. } => {
                counters.abstained += 1;
            }
            QuestionOutcome::Answered { value, calibration } => {
                if !basis_ok {
                    counters.discarded_unregistered_basis += 1;
                    continue;
                }
                if value.validate_against(&question.ask.kind).is_err() {
                    counters.discarded_invalid += 1;
                    continue;
                }
                candidates.push(DecisionCandidate {
                    question_id: question.id.clone(),
                    rule_id: question.ask.rule_id.clone(),
                    kind: question.ask.kind.label().to_string(),
                    level: ObservationLevel::Deduced,
                    basis: basis.clone(),
                    provider_id: outcome.provider_id.clone(),
                    provider_version: outcome.provider_version,
                    revision: outcome.computed_revision,
                    value: value.clone(),
                    calibration: *calibration,
                    at_ms: now_ms,
                    expires_at_ms: outcome.expires_at_ms,
                    cost_units: outcome.cost_units,
                });
                counters.answers_applied += 1;
            }
        }
    }
    Ok(EvaluationReport {
        candidates,
        counters,
    })
}

/// Respuesta programada del proveedor simulado para una
/// pregunta, con su coste en unidades declaradas.
#[derive(Clone, Debug, PartialEq)]
pub enum ScriptedAnswer {
    Answered {
        value: AnswerValue,
        calibration: Calibration,
        cost_units: u64,
    },
    Abstained {
        reason: AbstainReason,
        cost_units: u64,
    },
}

impl ScriptedAnswer {
    fn cost_units(&self) -> u64 {
        match self {
            ScriptedAnswer::Answered { cost_units, .. } => *cost_units,
            ScriptedAnswer::Abstained { cost_units, .. } => *cost_units,
        }
    }

    fn into_outcome(self) -> QuestionOutcome {
        match self {
            ScriptedAnswer::Answered {
                value, calibration, ..
            } => QuestionOutcome::Answered { value, calibration },
            ScriptedAnswer::Abstained { reason, .. } => QuestionOutcome::Abstained { reason },
        }
    }
}

/// Proveedor simulado y determinista para pruebas y
/// laboratorio: responde segun guion por pregunta, con
/// latencia, revision calculada y TTL configurables, y
/// cuenta llamadas y preguntas vistas para demostrar que
/// el lote viaja en una sola llamada. Sin red ni
/// credenciales: su guion es el unico «proveedor» de esta
/// tarea junto al local determinista.
#[derive(Debug)]
pub struct SimulatedProvider {
    provider_id: String,
    provider_version: u32,
    latency_ms: u64,
    computed_revision: Option<u64>,
    ttl_ms: u64,
    script: BTreeMap<String, ScriptedAnswer>,
    calls: Cell<usize>,
    questions_seen: Cell<usize>,
}

impl SimulatedProvider {
    pub fn new(provider_id: &str, provider_version: u32) -> Self {
        Self {
            provider_id: provider_id.to_string(),
            provider_version,
            latency_ms: 0,
            computed_revision: None,
            ttl_ms: 60_000,
            script: BTreeMap::new(),
            calls: Cell::new(0),
            questions_seen: Cell::new(0),
        }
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
    /// esperada del lote: asi se ejercita el descarte por
    /// revision obsoleta.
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

    pub fn questions_seen(&self) -> usize {
        self.questions_seen.get()
    }
}

impl DecisionProvider for SimulatedProvider {
    fn provider_id(&self) -> &str {
        &self.provider_id
    }

    fn provider_version(&self) -> u32 {
        self.provider_version
    }

    fn decide(&self, batch: &DecisionBatch) -> BatchOutcome {
        self.calls.set(self.calls.get() + 1);
        self.questions_seen
            .set(self.questions_seen.get() + batch.questions.len());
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
            cost_units += scripted.cost_units();
            answers.push(QuestionAnswer {
                question_id: question.id.clone(),
                outcome: scripted.into_outcome(),
            });
        }
        BatchOutcome {
            provider_id: self.provider_id.clone(),
            provider_version: self.provider_version,
            computed_revision: self.computed_revision.unwrap_or(batch.expected_revision),
            answered_at_ms: batch.issued_at_ms.saturating_add(self.latency_ms),
            expires_at_ms: batch.issued_at_ms.saturating_add(self.ttl_ms),
            cost_units,
            answers,
        }
    }
}

/// Proveedor local determinista: el segundo ocupante del
/// contrato, sin guion ni red. Deriva sus valores de una
/// huella estable de la pregunta y su contexto, declara su
/// calibracion desconocida (es una heuristica local, no un
/// modelo calibrado) y su coste cero, y se abstiene sin
/// contexto de capsula. Que el mismo [`evaluate`] lo sirva
/// igual que al simulado es la prueba de agnosticidad que
/// BEG-128 comparara con Jev.
#[derive(Clone, Copy, Debug)]
pub struct LocalDeterministicProvider {
    latency_ms: u64,
    ttl_ms: u64,
}

impl LocalDeterministicProvider {
    pub fn new() -> Self {
        Self {
            latency_ms: 0,
            ttl_ms: 60_000,
        }
    }

    pub fn with_latency_ms(mut self, latency_ms: u64) -> Self {
        self.latency_ms = latency_ms;
        self
    }
}

impl Default for LocalDeterministicProvider {
    fn default() -> Self {
        Self::new()
    }
}

fn permille_of(value: u64) -> Permille {
    Permille::new((value % 1001) as u32).expect("permille en rango por construccion")
}

impl DecisionProvider for LocalDeterministicProvider {
    fn provider_id(&self) -> &str {
        "local-deterministic"
    }

    fn provider_version(&self) -> u32 {
        1
    }

    fn decide(&self, batch: &DecisionBatch) -> BatchOutcome {
        let mut answers: Vec<QuestionAnswer> = Vec::with_capacity(batch.questions.len());
        for question in &batch.questions {
            let outcome = match &question.context {
                None => QuestionOutcome::Abstained {
                    reason: AbstainReason::InsufficientContext,
                },
                Some(context) => {
                    let hash = fnv1a(&format!("{}|{}", question.id, context.reference));
                    let value = match &question.ask.kind {
                        QuestionKind::Bool => AnswerValue::Bool {
                            p_true: permille_of(hash),
                        },
                        QuestionKind::Choice { options } => {
                            let chosen = (hash as usize) % options.len();
                            let rest = 50u32 * (options.len() as u32 - 1);
                            let distribution: Vec<(String, Permille)> = options
                                .iter()
                                .enumerate()
                                .map(|(index, option)| {
                                    let p = if index == chosen {
                                        Permille::new(1000 - rest)
                                            .expect("resto acotado por MAX_OPTIONS")
                                    } else {
                                        Permille::new(50).expect("permille en rango")
                                    };
                                    (option.clone(), p)
                                })
                                .collect();
                            AnswerValue::Choice { distribution }
                        }
                        QuestionKind::Score { min, max } => {
                            let span = (*max as i128) - (*min as i128);
                            let offset = span * (permille_of(hash).value() as i128) / 1000;
                            AnswerValue::Score {
                                value: (*min as i128 + offset) as i64,
                                confidence: permille_of(hash >> 10),
                            }
                        }
                        QuestionKind::Locate => AnswerValue::Locate {
                            x: permille_of(hash),
                            y: permille_of(hash >> 20),
                        },
                    };
                    QuestionOutcome::Answered {
                        value,
                        calibration: Calibration::Unknown,
                    }
                }
            };
            answers.push(QuestionAnswer {
                question_id: question.id.clone(),
                outcome,
            });
        }
        BatchOutcome {
            provider_id: self.provider_id().to_string(),
            provider_version: self.provider_version(),
            computed_revision: batch.expected_revision,
            answered_at_ms: batch.issued_at_ms.saturating_add(self.latency_ms),
            expires_at_ms: batch.issued_at_ms.saturating_add(self.ttl_ms),
            cost_units: 0,
            answers,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: &str = "reflex.operation_timeout";

    fn pm(value: u32) -> Permille {
        Permille::new(value).expect("permille de prueba en rango")
    }

    fn context() -> CapsuleContextRef {
        CapsuleContextRef {
            reference: "e-1".to_string(),
            level: ObservationLevel::Observed,
            basis: BasisRef::source("situation.feed"),
        }
    }

    fn question(id: &str, kind: QuestionKind, with_context: bool) -> DecisionQuestion {
        DecisionQuestion {
            id: id.to_string(),
            ask: DecisionAsk {
                rule_id: RULE.to_string(),
                kind,
            },
            context: if with_context { Some(context()) } else { None },
        }
    }

    fn batch(questions: Vec<DecisionQuestion>) -> DecisionBatch {
        DecisionBatch {
            batch_id: "batch-1".to_string(),
            expected_revision: 7,
            issued_at_ms: 1_000,
            deadline_ms: 6_000,
            questions,
        }
    }

    fn answered(value: AnswerValue, calibration: Calibration, cost_units: u64) -> ScriptedAnswer {
        ScriptedAnswer::Answered {
            value,
            calibration,
            cost_units,
        }
    }

    fn simulated() -> SimulatedProvider {
        SimulatedProvider::new("simulated", 1)
            .script(
                "q-bool",
                answered(
                    AnswerValue::Bool { p_true: pm(750) },
                    Calibration::Declared(pm(900)),
                    3,
                ),
            )
            .script(
                "q-choice",
                answered(
                    AnswerValue::Choice {
                        distribution: vec![("a".to_string(), pm(600)), ("b".to_string(), pm(400))],
                    },
                    Calibration::Declared(pm(800)),
                    5,
                ),
            )
            .script(
                "q-score",
                answered(
                    AnswerValue::Score {
                        value: 42,
                        confidence: pm(500),
                    },
                    Calibration::Unknown,
                    2,
                ),
            )
    }

    fn mixed_batch() -> DecisionBatch {
        batch(vec![
            question("q-bool", QuestionKind::Bool, true),
            question(
                "q-choice",
                QuestionKind::Choice {
                    options: vec!["a".to_string(), "b".to_string()],
                },
                true,
            ),
            question("q-score", QuestionKind::Score { min: 0, max: 100 }, true),
        ])
    }

    #[test]
    fn batch_en_una_sola_llamada_tres_tipos() {
        let provider = simulated();
        let report = evaluate(&provider, &mixed_batch(), 2_000).unwrap();
        assert_eq!(provider.calls(), 1, "tres preguntas, una llamada");
        assert_eq!(provider.questions_seen(), 3);
        assert_eq!(report.candidates.len(), 3, "{report:?}");
        assert_eq!(report.counters.batches, 1);
        assert_eq!(report.counters.questions_asked, 3);
        assert_eq!(report.counters.answers_applied, 3);
        assert_eq!(report.counters.cost_units, 10, "3 + 5 + 2 declarados");
        let kinds: Vec<&str> = report.candidates.iter().map(|c| c.kind.as_str()).collect();
        assert_eq!(kinds, ["bool", "choice", "score"]);
        assert_eq!(
            report.candidates[0].value,
            AnswerValue::Bool { p_true: pm(750) }
        );
        assert_eq!(report.candidates[1].value.distribution_sum(), Some(1000));
        assert_eq!(report.candidates[2].revision, 7);
        for candidate in &report.candidates {
            assert_eq!(candidate.validate(), Ok(()), "{candidate:?}");
            assert_eq!(candidate.provider_id, "simulated");
            assert_eq!(candidate.provider_version, 1);
            assert_eq!(candidate.basis, provider_basis("simulated", 1));
            assert_eq!(candidate.cost_units, 10);
        }
    }

    #[test]
    fn abstencion_no_rompe_al_evaluador() {
        let provider = SimulatedProvider::new("simulated", 1)
            .script(
                "q-bool",
                answered(
                    AnswerValue::Bool { p_true: pm(250) },
                    Calibration::Unknown,
                    1,
                ),
            )
            .script(
                "q-choice",
                ScriptedAnswer::Abstained {
                    reason: AbstainReason::OutOfScope,
                    cost_units: 1,
                },
            )
            .script(
                "q-score",
                answered(
                    AnswerValue::Score {
                        value: 7,
                        confidence: pm(100),
                    },
                    Calibration::Unknown,
                    1,
                ),
            );
        let report = evaluate(&provider, &mixed_batch(), 2_000).unwrap();
        assert_eq!(report.candidates.len(), 2, "{report:?}");
        assert_eq!(report.counters.abstained, 1);
        assert_eq!(report.counters.answers_applied, 2);
        // La regla que pregunto sigue usable: el siguiente lote
        // con el mismo evaluador aplica con normalidad.
        let again = evaluate(&provider, &mixed_batch(), 3_000).unwrap();
        assert_eq!(again.candidates.len(), 2);
        assert_eq!(provider.calls(), 2);
    }

    #[test]
    fn timeout_descarta_y_frontera_aplica() {
        // Latencia 5001 > plazo 5000 desde la emision: tarde.
        let late = SimulatedProvider::new("simulated", 1)
            .with_latency_ms(5_001)
            .script(
                "q-bool",
                answered(
                    AnswerValue::Bool { p_true: pm(990) },
                    Calibration::Unknown,
                    4,
                ),
            );
        let only_bool = batch(vec![question("q-bool", QuestionKind::Bool, true)]);
        let report = evaluate(&late, &only_bool, 6_001).unwrap();
        assert!(report.candidates.is_empty(), "{report:?}");
        assert_eq!(report.counters.timeout_batches, 1);
        assert_eq!(report.counters.answers_applied, 0);
        assert_eq!(report.counters.cost_units, 4, "el coste se declara igual");

        // Exactamente en el plazo (1000 + 5000): aplica.
        let on_time = SimulatedProvider::new("simulated", 1)
            .with_latency_ms(5_000)
            .script(
                "q-bool",
                answered(
                    AnswerValue::Bool { p_true: pm(990) },
                    Calibration::Unknown,
                    4,
                ),
            );
        let report = evaluate(&on_time, &only_bool, 6_000).unwrap();
        assert_eq!(report.candidates.len(), 1);
        assert_eq!(report.counters.timeout_batches, 0);
    }

    #[test]
    fn revision_obsoleta_descarta_y_coincidente_aplica() {
        let stale = SimulatedProvider::new("simulated", 1)
            .with_computed_revision(6)
            .script(
                "q-bool",
                answered(
                    AnswerValue::Bool { p_true: pm(990) },
                    Calibration::Unknown,
                    4,
                ),
            );
        let only_bool = batch(vec![question("q-bool", QuestionKind::Bool, true)]);
        let report = evaluate(&stale, &only_bool, 2_000).unwrap();
        assert!(report.candidates.is_empty(), "{report:?}");
        assert_eq!(report.counters.stale_batches, 1);
        assert_eq!(report.counters.cost_units, 4);

        let fresh = SimulatedProvider::new("simulated", 1)
            .with_computed_revision(7)
            .script(
                "q-bool",
                answered(
                    AnswerValue::Bool { p_true: pm(990) },
                    Calibration::Unknown,
                    4,
                ),
            );
        let report = evaluate(&fresh, &only_bool, 2_000).unwrap();
        assert_eq!(report.candidates.len(), 1);
        assert_eq!(report.candidates[0].revision, 7);
    }

    #[test]
    fn ttl_vencido_descarta_y_frontera_aplica() {
        let provider = SimulatedProvider::new("simulated", 1)
            .with_ttl_ms(1_000)
            .script(
                "q-bool",
                answered(
                    AnswerValue::Bool { p_true: pm(990) },
                    Calibration::Unknown,
                    4,
                ),
            );
        let only_bool = batch(vec![question("q-bool", QuestionKind::Bool, true)]);
        // Caducidad en 2000: aplicar en 2000 aplica, en 2001 no.
        let at_expiry = evaluate(&provider, &only_bool, 2_000).unwrap();
        assert_eq!(at_expiry.candidates.len(), 1);
        let past_expiry = evaluate(&provider, &only_bool, 2_001).unwrap();
        assert!(past_expiry.candidates.is_empty());
        assert_eq!(past_expiry.counters.expired_batches, 1);
    }

    #[test]
    fn salida_nunca_verificada_ni_permiso() {
        let provider = simulated();
        let report = evaluate(&provider, &mixed_batch(), 2_000).unwrap();
        for candidate in &report.candidates {
            assert_eq!(candidate.level, ObservationLevel::Deduced);
            assert_eq!(candidate.basis.kind(), BasisKind::Rule);
            assert!(candidate.basis.resolves(), "{candidate:?}");
            let entry = candidate.as_entry("decision");
            assert_eq!(entry.classification_str(), "deduced");
            assert_eq!(entry.validate(), Ok(()));
            let json = candidate.to_json();
            assert!(json.contains("\"level\":\"deduced\""), "{json}");
            assert!(json.contains("\"verified\":false"), "{json}");
            assert!(json.contains("\"permission\":false"), "{json}");
            assert!(!json.contains("\"verified\":true"), "{json}");
            assert!(!json.contains("\"level\":\"verified\""), "{json}");
        }
        // Ni siquiera forzando el nivel pasa la frontera.
        let mut tampered = report.candidates[0].clone();
        tampered.level = ObservationLevel::Verified;
        assert_eq!(tampered.validate(), Err("nivel_no_deducido"));
        tampered.level = ObservationLevel::Deduced;
        tampered.basis = BasisRef::evidence("decision.simulated@v1");
        assert_eq!(tampered.validate(), Err("base_no_corresponde"));
    }

    #[test]
    fn localizacion_opcional_aplica_o_abstiene() {
        let locate_batch = batch(vec![question("q-locate", QuestionKind::Locate, true)]);
        let provider = SimulatedProvider::new("simulated", 1).script(
            "q-locate",
            answered(
                AnswerValue::Locate {
                    x: pm(250),
                    y: pm(750),
                },
                Calibration::Declared(pm(600)),
                1,
            ),
        );
        let report = evaluate(&provider, &locate_batch, 2_000).unwrap();
        assert_eq!(report.candidates.len(), 1, "{report:?}");
        assert_eq!(report.candidates[0].kind, "locate");
        assert!(
            report.candidates[0]
                .to_json()
                .contains("\"x_permille\":250,\"y_permille\":750"),
            "{}",
            report.candidates[0].to_json()
        );

        // Sin guion para localizar: abstencion, sin candidato,
        // y el lote no se rompe.
        let unscripted = SimulatedProvider::new("simulated", 1);
        let report = evaluate(&unscripted, &locate_batch, 2_000).unwrap();
        assert!(report.candidates.is_empty());
        assert_eq!(report.counters.abstained, 1);
    }

    #[test]
    fn proveedor_local_ocupa_el_mismo_contrato() {
        let provider = LocalDeterministicProvider::new();
        let with_context = evaluate(&provider, &mixed_batch(), 2_000).unwrap();
        assert_eq!(with_context.candidates.len(), 3, "{with_context:?}");
        assert_eq!(
            with_context.counters.cost_units, 0,
            "local: coste cero declarado"
        );
        for candidate in &with_context.candidates {
            assert_eq!(candidate.validate(), Ok(()), "{candidate:?}");
            assert_eq!(candidate.provider_id, "local-deterministic");
            assert_eq!(candidate.basis, provider_basis("local-deterministic", 1));
            assert_eq!(candidate.calibration, Calibration::Unknown);
        }
        assert_eq!(
            with_context.candidates[1].value.distribution_sum(),
            Some(1000)
        );

        // Sin contexto de capsula el local se abstiene (las
        // tres preguntas): abstencion contada, cero candidatos.
        let bare = batch(vec![
            question("q-bool", QuestionKind::Bool, false),
            question("q-locate", QuestionKind::Locate, false),
        ]);
        let report = evaluate(&provider, &bare, 2_000).unwrap();
        assert!(report.candidates.is_empty());
        assert_eq!(report.counters.abstained, 2);
    }

    #[test]
    fn validacion_rechaza_el_lote_sin_llamar() {
        let provider = simulated();

        assert_eq!(
            evaluate(&provider, &batch(vec![]), 2_000).unwrap_err(),
            "batch_vacio"
        );

        let dup = batch(vec![
            question("q-bool", QuestionKind::Bool, true),
            question("q-bool", QuestionKind::Bool, true),
        ]);
        assert_eq!(
            evaluate(&provider, &dup, 2_000).unwrap_err(),
            "pregunta_duplicada"
        );

        let one_option = batch(vec![question(
            "q-choice",
            QuestionKind::Choice {
                options: vec!["a".to_string()],
            },
            true,
        )]);
        assert_eq!(
            evaluate(&provider, &one_option, 2_000).unwrap_err(),
            "opciones_invalidas"
        );

        let bad_range = batch(vec![question(
            "q-score",
            QuestionKind::Score { min: 10, max: 10 },
            true,
        )]);
        assert_eq!(
            evaluate(&provider, &bad_range, 2_000).unwrap_err(),
            "rango_invalido"
        );

        let mut unregistered = question("q-bool", QuestionKind::Bool, true);
        unregistered.ask.rule_id = "reflex.inventada".to_string();
        assert_eq!(
            evaluate(&provider, &batch(vec![unregistered]), 2_000).unwrap_err(),
            "base_no_registrada"
        );

        // Par nivel/base cruzado: observed con base de regla.
        let mut crossed = question("q-bool", QuestionKind::Bool, true);
        crossed.context = Some(CapsuleContextRef {
            reference: "e-1".to_string(),
            level: ObservationLevel::Observed,
            basis: BasisRef::rule(RULE),
        });
        assert_eq!(
            evaluate(&provider, &batch(vec![crossed]), 2_000).unwrap_err(),
            "contexto_invalido"
        );

        assert_eq!(
            provider.calls(),
            0,
            "ningun lote invalido llego al proveedor"
        );
    }

    #[test]
    fn distribucion_invalida_descarta_solo_esa_respuesta() {
        let provider = SimulatedProvider::new("simulated", 1)
            .script(
                "q-bool",
                answered(
                    AnswerValue::Bool { p_true: pm(500) },
                    Calibration::Unknown,
                    1,
                ),
            )
            .script(
                "q-choice",
                answered(
                    AnswerValue::Choice {
                        distribution: vec![("a".to_string(), pm(500)), ("b".to_string(), pm(400))],
                    },
                    Calibration::Unknown,
                    1,
                ),
            )
            .script(
                "q-score",
                answered(
                    AnswerValue::Score {
                        value: 150,
                        confidence: pm(500),
                    },
                    Calibration::Unknown,
                    1,
                ),
            );
        let report = evaluate(&provider, &mixed_batch(), 2_000).unwrap();
        assert_eq!(report.candidates.len(), 1, "{report:?}");
        assert_eq!(report.candidates[0].kind, "bool");
        assert_eq!(
            report.counters.discarded_invalid, 2,
            "suma 900 y fuera de rango"
        );

        // Opcion no declarada en la pregunta: tambien invalida.
        let provider = SimulatedProvider::new("simulated", 1).script(
            "q-choice",
            answered(
                AnswerValue::Choice {
                    distribution: vec![("a".to_string(), pm(600)), ("z".to_string(), pm(400))],
                },
                Calibration::Unknown,
                1,
            ),
        );
        let only_choice = batch(vec![question(
            "q-choice",
            QuestionKind::Choice {
                options: vec!["a".to_string(), "b".to_string()],
            },
            true,
        )]);
        let report = evaluate(&provider, &only_choice, 2_000).unwrap();
        assert!(report.candidates.is_empty());
        assert_eq!(report.counters.discarded_invalid, 1);
    }

    struct WrongEnvelopeProvider;

    impl DecisionProvider for WrongEnvelopeProvider {
        fn provider_id(&self) -> &str {
            "simulated"
        }

        fn provider_version(&self) -> u32 {
            1
        }

        fn decide(&self, batch: &DecisionBatch) -> BatchOutcome {
            BatchOutcome {
                provider_id: "fantasma".to_string(),
                provider_version: 1,
                computed_revision: batch.expected_revision,
                answered_at_ms: batch.issued_at_ms,
                expires_at_ms: batch.issued_at_ms + 60_000,
                cost_units: 9,
                answers: batch
                    .questions
                    .iter()
                    .map(|q| QuestionAnswer {
                        question_id: q.id.clone(),
                        outcome: QuestionOutcome::Answered {
                            value: AnswerValue::Bool { p_true: pm(1) },
                            calibration: Calibration::Unknown,
                        },
                    })
                    .collect(),
            }
        }
    }

    #[test]
    fn base_no_registrada_y_sobre_ajeno_se_descartan() {
        let only_bool = batch(vec![question("q-bool", QuestionKind::Bool, true)]);

        // Proveedor coherente pero sin fila en el registro:
        // ninguna respuesta se aplica, el coste se declara.
        let ghost = SimulatedProvider::new("fantasma", 1).script(
            "q-bool",
            answered(
                AnswerValue::Bool { p_true: pm(500) },
                Calibration::Unknown,
                4,
            ),
        );
        let report = evaluate(&ghost, &only_bool, 2_000).unwrap();
        assert!(report.candidates.is_empty(), "{report:?}");
        assert_eq!(report.counters.discarded_unregistered_basis, 1);
        assert_eq!(report.counters.cost_units, 4);

        // Sobre que no coincide con la identidad declarada:
        // lote entero descartado y coste cero (no es suyo).
        let report = evaluate(&WrongEnvelopeProvider, &only_bool, 2_000).unwrap();
        assert!(report.candidates.is_empty(), "{report:?}");
        assert_eq!(report.counters.mismatch_batches, 1);
        assert_eq!(report.counters.cost_units, 0);
    }

    #[test]
    fn calibracion_desconocida_se_declara_honesta() {
        let provider = simulated();
        let report = evaluate(&provider, &mixed_batch(), 2_000).unwrap();
        let score = &report.candidates[2];
        assert_eq!(score.calibration, Calibration::Unknown);
        assert!(
            score
                .to_json()
                .contains("\"calibration\":{\"state\":\"unknown\"}"),
            "{}",
            score.to_json()
        );
        let boolean = &report.candidates[0];
        assert_eq!(boolean.calibration, Calibration::Declared(pm(900)));
        assert!(
            boolean
                .to_json()
                .contains("\"calibration\":{\"state\":\"declared\",\"permille\":900}"),
            "{}",
            boolean.to_json()
        );
    }
}
