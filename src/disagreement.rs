//! Registro tipado de desacuerdos entre canales
//! (BEG-151): cuando una regla determinista (Reflex,
//! BEG-126), System One (evaluador de decisiones,
//! BEG-127/128/142) y un predictor (BEG-134/135/149)
//! producen conclusiones diferentes sobre el mismo tema,
//! el desacuerdo queda registrado como situación
//! verificable —conclusiones en conflicto, su evidencia,
//! su canal y su revisión— y, tras verificar el resultado
//! real, produce al menos un efecto de aprendizaje:
//! calibración registrada, regla candidata revisable o
//! regresión reproducible. Sin verificación, lo aprendido
//! entra solo como hipótesis o deducción, jamás como
//! hecho verificado.
//!
//! Modelo: una [`Conclusion`] es la salida de un canal
//! ([`ChannelKind`]: `reflex`, `system_one`, `predictor`
//! u `observacion_directa` para la vía de observación del
//! diferencial) sobre un tema, con su valor tipado
//! ([`ConclusionValue`]), su evidencia declarada, su
//! revisión (opaca y declarada por el productor: numérica
//! en decisiones/predictores, correlación e instante en
//! Reflex, sello de vía en el diferencial), su nivel de
//! `ontology` (`observed`/`deduced`; una conclusión en
//! conflicto nunca nace `verified`) y su base renderizada.
//! Los adaptadores tipados
//! [`Conclusion::from_reflex_candidate`],
//! [`Conclusion::from_decision_candidate`] y
//! [`Conclusion::from_prediction`] consumen los tipos de
//! producción **validándolos en su frontera** —un
//! candidato forzado a `verified` o con base que no
//! corresponde se rechaza con el motivo del productor,
//! nunca se registra como conclusión— y no modifican la
//! semántica de ningún productor.
//! [`disagreements_from_differential`] convierte cada
//! paso divergente del recorrido de BEG-138 (primer
//! divergente incluido en el tema) en un registro,
//! mapeando vías a canales: `Reglas→reflex`,
//! `Modelo`/`AgenteCapsula→system_one`,
//! `Observacion`/`LectorPantalla→observacion_directa`;
//! el predictor no tiene vía diferencial y llega por su
//! adaptador propio. Solo los pasos divergentes con al
//! menos dos resultados distintos generan registro.
//!
//! Efectos (AC#2): la transición a verificado es atómica
//! y exige construir primero el efecto; si el efecto
//! falla, el registro permanece sin verificar. Hay tres
//! caminos, uno por efecto:
//! - `verify_with_calibration`: calibra el canal
//!   probabilístico declarado (`system_one` o
//!   `predictor`) contra el valor real observado
//!   ([`ObservedValue`]): Brier y probabilidad en
//!   booleanas, acierto del argmax en elecciones, error
//!   absoluto en puntuaciones y numéricas, dentro/
//!   fuera del intervalo declarado en predictores. Un
//!   tipo incompatible se rechaza, nunca se fuerza.
//! - `verify_with_rule_candidate`: consume un borrador
//!   de [`crate::distill::DistilledDraft`] ya destilado
//!   por BEG-137 (variante propuesta y validada en
//!   replay por quien destila; este módulo no infiere
//!   parámetros). El borrador ha de estar en estado
//!   `borrador`: nace inactivo y su JSON sigue
//!   declarando `verificado:false` anidado.
//! - `verify_with_regression`: minimiza los pasos de
//!   replay aportados con `minimize_sequence` de BEG-136
//!   usando el `replay` de producción de BEG-114/126
//!   como predicado (emite la clase declarada, con la
//!   correlación declarada si se pide) y conserva los
//!   pasos mínimos en el efecto, que se reproduce
//!   plegándolos de nuevo con el mismo motor.
//!
//! Aprendizaje sin verificación (AC#3):
//! `learn_unverified` registra una [`UnverifiedLesson`]
//! de tipo `hipotesis` o `deduccion` con nivel siempre
//! `deduced` y `verificado:false` en su JSON; solo es
//! admisible mientras el registro no esté verificado, y
//! las lecciones nunca cuentan como efecto. La
//! verificación ([`VerifiedOutcome`]) exige evidencia,
//! revisión y base de evidencia registrada validada con
//! `Classified::verified` de `ontology` (BEG-112): una
//! base no registrada se rechaza y el registro queda sin
//! verificar. Todo informe declara
//! `not_run_es_pass:false`: lo no verificado no es un
//! PASS, y un registro verificado sin efecto es
//! inrepresentable por construcción (invariante
//! comprobada en cada registro).
//!
//! Límites declarados: este módulo no resuelve
//! desacuerdos por mayoría ni por autoridad de ningún
//! canal —registra el conflicto y conserva quién afirmó
//! qué—; no modifica la semántica de Reflex, del
//! evaluador de decisiones ni de los predictores; el
//! registro vive en memoria ([`DisagreementRegister`]) y
//! su JSON es el artefacto exportable persistible por el
//! consumidor (sin almacén propio en disco); la revisión
//! de Reflex y del diferencial es una etiqueta declarada
//! del productor, no un contador común entre canales; el
//! argmax de una elección declara el primero máximo en
//! orden de opciones ante empates.
//! Sin red ni procesos externos: núcleo puro sobre
//! valores ya producidos, como `differential`.

#![allow(dead_code)]

use crate::decision::{AnswerValue, DecisionCandidate};
use crate::differential::{DifferentialReport, StepResult, ViaKind};
use crate::distill::{step_render, steps_fingerprint, DistilledDraft, DraftState};
use crate::evidence::json_string;
use crate::findings::{minimize_sequence, MinimizeError};
use crate::ontology::{BasisRef, Classified, ObservationLevel};
use crate::predict::Prediction;
use crate::reflex::{replay, Candidate as ReflexCandidate, ReplayStep, Rule};

/// Esquema propio del informe de desacuerdos, sin literal
/// de tarea en el payload, como el sobre de observación.
pub const DISAGREEMENT_SCHEMA: &str = "begira-disagreement";
/// Versión del esquema emitido aquí.
pub const DISAGREEMENT_SCHEMA_VERSION: u32 = 1;
/// Tope de registros retenidos en el registro en memoria.
pub const MAX_DISAGREEMENTS: usize = 4096;
/// Tope de conclusiones en conflicto por registro.
pub const MAX_CONCLUSIONS: usize = 64;

fn fnv1a_hex(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c >= ' ' && c != '\u{7f}' && c != '"' && c != '\\')
}

fn fmt3(value: f64) -> String {
    format!("{value:.3}")
}

fn opt_f64_json(value: Option<f64>) -> String {
    match value {
        Some(v) => fmt3(v),
        None => "null".to_string(),
    }
}

fn opt_bool_json(value: Option<bool>) -> String {
    match value {
        Some(true) => "true".to_string(),
        Some(false) => "false".to_string(),
        None => "null".to_string(),
    }
}

fn opt_u32_json(value: Option<u32>) -> String {
    match value {
        Some(v) => v.to_string(),
        None => "null".to_string(),
    }
}

/// Error cerrado del registro de desacuerdos. Cada
/// variante declara su código estable; ningún fallo de
/// verificación o de efecto deja el registro a medias.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DisagreementError {
    /// Campo obligatorio vacío o inválido (se conserva el
    /// nombre del campo).
    EmptyField(&'static str),
    /// Una conclusión no pasa la frontera de su productor
    /// (se conserva su motivo: `nivel_no_deducido`,
    /// `base_no_corresponde`…).
    ConclusionInvalida(&'static str),
    /// El resultado verificado no valida en `ontology`
    /// (se conserva el motivo de BEG-112).
    VerificacionInvalida(&'static str),
    /// Invariante del registro rota al construirlo.
    EstadoInconsistente(&'static str),
    /// Menos de dos conclusiones en conflicto.
    ConclusionesInsuficientes,
    /// Todas las conclusiones coinciden en canal y valor:
    /// no hay desacuerdo que registrar.
    SinConflicto,
    /// Ya existe un registro con la misma huella.
    Duplicado,
    /// Ningún registro con esa huella.
    NoExiste,
    /// El registro ya está verificado: ni se reverifica
    /// ni se le añaden lecciones sin verificar.
    YaVerificado,
    /// El registro en memoria alcanzó su tope.
    RegistroLleno,
    /// El canal declarado no es calibrable o no tiene
    /// conclusión en el registro.
    SinCanalCalibrable,
    /// El valor observado no casa con el tipo de la
    /// conclusión a calibrar.
    TipoIncompatible,
    /// El borrador aportado no está en estado `borrador`.
    BorradorNoElegible,
    /// La secuencia aportada no reproduce el veredicto
    /// en replay: no hay regresión que conservar.
    RegresionNoReproduce,
    /// La minimización falló por otro motivo (se conserva
    /// el código de BEG-136).
    RegresionInvalida(&'static str),
}

impl DisagreementError {
    pub fn as_str(&self) -> &'static str {
        match self {
            DisagreementError::EmptyField(f) => f,
            DisagreementError::ConclusionInvalida(m) => m,
            DisagreementError::VerificacionInvalida(m) => m,
            DisagreementError::EstadoInconsistente(m) => m,
            DisagreementError::ConclusionesInsuficientes => "conclusiones_insuficientes",
            DisagreementError::SinConflicto => "sin_conflicto",
            DisagreementError::Duplicado => "desacuerdo_duplicado",
            DisagreementError::NoExiste => "desacuerdo_no_existe",
            DisagreementError::YaVerificado => "ya_verificado",
            DisagreementError::RegistroLleno => "registro_lleno",
            DisagreementError::SinCanalCalibrable => "sin_canal_calibrable",
            DisagreementError::TipoIncompatible => "tipo_incompatible",
            DisagreementError::BorradorNoElegible => "borrador_no_elegible",
            DisagreementError::RegresionNoReproduce => "regresion_no_reproduce",
            DisagreementError::RegresionInvalida(m) => m,
        }
    }
}

/// Canal productor de una conclusión en conflicto.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChannelKind {
    /// Regla determinista Reflex (BEG-126).
    Reflex,
    /// System One: evaluador de decisiones (BEG-127).
    SystemOne,
    /// Predictor de series (BEG-134).
    Predictor,
    /// Observación directa: vía del diferencial de
    /// BEG-138 sin inferencia de productor.
    ObservacionDirecta,
}

impl ChannelKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ChannelKind::Reflex => "reflex",
            ChannelKind::SystemOne => "system_one",
            ChannelKind::Predictor => "predictor",
            ChannelKind::ObservacionDirecta => "observacion_directa",
        }
    }

    /// Solo los canales probabilísticos calibran contra
    /// el resultado real; reflex/observación no llevan
    /// probabilidad que contrastar.
    pub fn is_calibrable(self) -> bool {
        matches!(self, ChannelKind::SystemOne | ChannelKind::Predictor)
    }
}

/// Valor tipado de una conclusión, en la forma que su
/// productor la entrega. Es lo que la calibración
/// contrasta contra el resultado real.
#[derive(Clone, Debug, PartialEq)]
pub enum ConclusionValue {
    /// Probabilidad de verdadero, en permilles.
    BoolPermille(u32),
    /// Ganadora de una elección: argmax de la
    /// distribución (primero máximo ante empate).
    ChoiceWinner(String),
    /// Puntuación dentro del rango preguntado.
    Score(i64),
    /// Valor numérico con intervalo declarado.
    Numeric {
        value: f64,
        lower: f64,
        upper: f64,
    },
    /// Etiqueta canónica de un veredicto no numérico
    /// (emisión Reflex, resultado diferencial,
    /// localización renderizada).
    Label(String),
}

/// Valor real observado con el que se verifica un
/// desacuerdo y se calibra un canal. El tipo ha de
/// casar con el de la conclusión calibrada.
#[derive(Clone, Debug, PartialEq)]
pub enum ObservedValue {
    Bool(bool),
    ChoiceWinner(String),
    Score(i64),
    Numeric(f64),
    Label(String),
}

impl ObservedValue {
    fn validate(&self) -> Result<(), DisagreementError> {
        if let ObservedValue::Numeric(v) = self {
            if !v.is_finite() {
                return Err(DisagreementError::ConclusionInvalida(
                    "valor_observado_no_finito",
                ));
            }
        }
        Ok(())
    }
}

/// Una conclusión en conflicto: qué canal la afirmó, con
/// qué valor, evidencia, revisión, nivel y base. Hecho
/// separado por canal: el registro nunca fusiona las
/// conclusiones entre sí ni resuelve entre ellas.
#[derive(Clone, Debug, PartialEq)]
pub struct Conclusion {
    pub channel: ChannelKind,
    /// Identificador de la afirmación: regla (Reflex),
    /// pregunta (System One), serie (predictor) o
    /// vía:paso (diferencial).
    pub identifier: String,
    /// Fuente que la produjo (proveedor/predictor/regla
    /// o vía), parte de la calibración registrada.
    pub source_id: String,
    /// Versión de la fuente cuando el productor la
    /// declara (decisiones y predictores).
    pub source_version: Option<u32>,
    /// Render canónico de la conclusión.
    pub summary: String,
    /// Valor tipado contrastable.
    pub value: ConclusionValue,
    /// Evidencia declarada por el productor, renderizada
    /// sin inventar: referencias, base, revisión,
    /// instantes, coste y calibración según el canal.
    pub evidence: String,
    /// Revisión declarada sobre la que se concluyó
    /// (etiqueta opaca del productor; ver cabecera).
    pub revision: String,
    /// Nivel de `ontology`: `observed` o `deduced`,
    /// jamás `verified` (eso es el resultado real).
    pub level: ObservationLevel,
    /// Base renderizada del productor (`rule:<id>`,
    /// `via:<vía>`…).
    pub basis_render: String,
}

impl Conclusion {
    fn validate(&self) -> Result<(), DisagreementError> {
        if self.identifier.trim().is_empty() {
            return Err(DisagreementError::EmptyField("identificador_vacio"));
        }
        if self.source_id.trim().is_empty() {
            return Err(DisagreementError::EmptyField("fuente_vacia"));
        }
        if self.summary.trim().is_empty() {
            return Err(DisagreementError::EmptyField("resumen_vacio"));
        }
        if self.evidence.trim().is_empty() {
            return Err(DisagreementError::EmptyField("evidencia_vacia"));
        }
        if self.revision.trim().is_empty() {
            return Err(DisagreementError::EmptyField("revision_vacia"));
        }
        if self.basis_render.trim().is_empty() {
            return Err(DisagreementError::EmptyField("base_vacia"));
        }
        if self.level == ObservationLevel::Verified {
            return Err(DisagreementError::ConclusionInvalida(
                "conclusion_verificada_no_permitida",
            ));
        }
        match &self.value {
            ConclusionValue::BoolPermille(p) if *p > 1000 => {
                return Err(DisagreementError::ConclusionInvalida("permille_invalido"));
            }
            ConclusionValue::Numeric { value, lower, upper } => {
                if !value.is_finite() || !lower.is_finite() || !upper.is_finite() {
                    return Err(DisagreementError::ConclusionInvalida("numerico_no_finito"));
                }
                if lower > value || value > upper {
                    return Err(DisagreementError::ConclusionInvalida("intervalo_invalido"));
                }
            }
            ConclusionValue::ChoiceWinner(w) if w.trim().is_empty() => {
                return Err(DisagreementError::EmptyField("ganadora_vacia"));
            }
            ConclusionValue::Label(l) if l.trim().is_empty() => {
                return Err(DisagreementError::EmptyField("etiqueta_vacia"));
            }
            _ => {}
        }
        Ok(())
    }

    fn conflict_key(&self) -> String {
        format!("{}|{}", self.channel.as_str(), self.summary)
    }

    fn render(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}",
            self.channel.as_str(),
            self.identifier,
            self.summary,
            self.revision,
            self.basis_render
        )
    }

    fn to_json(&self) -> String {
        format!(
            "{{\"canal\":{},\"identificador\":{},\"fuente\":{},\"fuente_version\":{},\"resumen\":{},\"evidencia\":{},\"revision\":{},\"nivel\":{},\"base\":{}}}",
            json_string(self.channel.as_str()),
            json_string(&self.identifier),
            json_string(&self.source_id),
            opt_u32_json(self.source_version),
            json_string(&self.summary),
            json_string(&self.evidence),
            json_string(&self.revision),
            json_string(self.level.as_str()),
            json_string(&self.basis_render),
        )
    }

    /// Adaptador desde un candidato Reflex (BEG-126): la
    /// conclusión es la emisión (`emit_kind:correlación`),
    /// la evidencia son las referencias del candidato y
    /// la revisión declarada es su correlación e instante
    /// de emisión. El candidato se valida en su frontera
    /// antes de registrar nada.
    pub fn from_reflex_candidate(c: &ReflexCandidate) -> Result<Self, DisagreementError> {
        c.validate().map_err(DisagreementError::ConclusionInvalida)?;
        let refs: Vec<String> = c
            .evidence
            .iter()
            .map(|e| format!("seq{}:{}@{}", e.seq, e.kind, e.at_ms))
            .collect();
        let evidence = if refs.is_empty() {
            format!("candidato {} sin referencias de evidencia", c.rule_id)
        } else {
            refs.join(",")
        };
        let summary = format!("{}:{}", c.emit_kind, c.correlation);
        let conclusion = Conclusion {
            channel: ChannelKind::Reflex,
            identifier: c.rule_id.clone(),
            source_id: c.rule_id.clone(),
            source_version: None,
            summary: summary.clone(),
            value: ConclusionValue::Label(summary),
            evidence,
            revision: format!("corr={} at_ms={}", c.correlation, c.at_ms),
            level: c.level,
            basis_render: c.basis.render(),
        };
        conclusion.validate()?;
        Ok(conclusion)
    }

    /// Adaptador desde un candidato de System One
    /// (BEG-127): el valor tipado sale de `AnswerValue`
    /// (argmax primero-máximo en elecciones), la revisión
    /// es la del sobre y la evidencia renderiza base,
    /// regla, revisiones, instantes, coste y calibración
    /// declarados. Validado en su frontera primero.
    pub fn from_decision_candidate(c: &DecisionCandidate) -> Result<Self, DisagreementError> {
        c.validate().map_err(DisagreementError::ConclusionInvalida)?;
        let value = match &c.value {
            AnswerValue::Bool { p_true } => ConclusionValue::BoolPermille(p_true.value()),
            AnswerValue::Choice { distribution } => {
                let mut winner: Option<(&String, u32)> = None;
                for (option, permille) in distribution {
                    let v = permille.value();
                    match winner {
                        Some((_, best)) if best >= v => {}
                        _ => winner = Some((option, v)),
                    }
                }
                match winner {
                    Some((option, _)) => ConclusionValue::ChoiceWinner(option.clone()),
                    None => {
                        return Err(DisagreementError::ConclusionInvalida(
                            "distribucion_vacia",
                        ))
                    }
                }
            }
            AnswerValue::Score { value, .. } => ConclusionValue::Score(*value),
            AnswerValue::Locate { x, y } => {
                ConclusionValue::Label(format!("x={} y={}", x.value(), y.value()))
            }
        };
        let conclusion = Conclusion {
            channel: ChannelKind::SystemOne,
            identifier: c.question_id.clone(),
            source_id: c.provider_id.clone(),
            source_version: Some(c.provider_version),
            summary: c.value.to_json(),
            value,
            evidence: format!(
                "{} regla={} rev={} at_ms={} caduca={} coste={} calibracion={}",
                c.basis.render(),
                c.rule_id,
                c.revision,
                c.at_ms,
                c.expires_at_ms,
                c.cost_units,
                c.calibration.to_json()
            ),
            revision: c.revision.to_string(),
            level: c.level,
            basis_render: c.basis.render(),
        };
        conclusion.validate()?;
        Ok(conclusion)
    }

    /// Adaptador desde una predicción de BEG-134: el
    /// valor es el puntual con su intervalo declarado,
    /// la revisión es la de los datos de entrada y la
    /// evidencia renderiza base, objetivo, emisión y
    /// muestras usadas. Validada en su frontera primero.
    pub fn from_prediction(p: &Prediction) -> Result<Self, DisagreementError> {
        p.validate().map_err(DisagreementError::ConclusionInvalida)?;
        let conclusion = Conclusion {
            channel: ChannelKind::Predictor,
            identifier: p.series_id.clone(),
            source_id: p.predictor_id.clone(),
            source_version: Some(p.predictor_version),
            summary: format!(
                "valor={} intervalo=[{},{}] objetivo={} horizonte={}",
                fmt3(p.value),
                fmt3(p.lower),
                fmt3(p.upper),
                p.target_step,
                p.horizon_steps
            ),
            value: ConclusionValue::Numeric {
                value: p.value,
                lower: p.lower,
                upper: p.upper,
            },
            evidence: format!(
                "{} rev={} objetivo={} emitido_en_ms={} muestras={}",
                p.basis.render(),
                p.revision,
                p.target_step,
                p.issued_at_ms,
                p.samples_used
            ),
            revision: p.revision.to_string(),
            level: p.level,
            basis_render: p.basis.render(),
        };
        conclusion.validate()?;
        Ok(conclusion)
    }

    fn from_step_result(paso_id: &str, r: &StepResult) -> Self {
        let channel = match r.via {
            ViaKind::Reglas => ChannelKind::Reflex,
            ViaKind::Modelo | ViaKind::AgenteCapsula => ChannelKind::SystemOne,
            ViaKind::Observacion | ViaKind::LectorPantalla => {
                ChannelKind::ObservacionDirecta
            }
        };
        let level = if channel == ChannelKind::ObservacionDirecta {
            ObservationLevel::Observed
        } else {
            ObservationLevel::Deduced
        };
        Conclusion {
            channel,
            identifier: format!("{}:{}", r.via.as_str(), paso_id),
            source_id: r.via.as_str().to_string(),
            source_version: None,
            summary: r.resultado.as_str().to_string(),
            value: ConclusionValue::Label(r.resultado.as_str().to_string()),
            evidence: format!(
                "via={} fuente={} evidencia={}",
                r.via.as_str(),
                r.fuente.as_str(),
                r.evidencia
            ),
            revision: r
                .revision
                .clone()
                .unwrap_or_else(|| format!("sin_revision_declarada:{}", r.via.as_str())),
            level,
            basis_render: format!("via:{}", r.via.as_str()),
        }
    }
}

/// Resultado real verificado de un desacuerdo: qué se
/// observó al final, con qué evidencia y revisión, y
/// sobre qué base de evidencia registrada. Solo esto
/// puede presentarse como `verified` (BEG-112); las
/// conclusiones en conflicto jamás llegan a este nivel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedOutcome {
    pub summary: String,
    pub evidence: String,
    pub revision: String,
    pub basis: BasisRef,
}

impl VerifiedOutcome {
    pub fn new(
        summary: &str,
        evidence: &str,
        revision: &str,
        basis: BasisRef,
    ) -> Result<Self, DisagreementError> {
        let outcome = VerifiedOutcome {
            summary: summary.to_string(),
            evidence: evidence.to_string(),
            revision: revision.to_string(),
            basis,
        };
        outcome.validate()?;
        Ok(outcome)
    }

    pub fn validate(&self) -> Result<(), DisagreementError> {
        if self.summary.trim().is_empty() {
            return Err(DisagreementError::EmptyField("resumen_verificado_vacio"));
        }
        if self.evidence.trim().is_empty() {
            return Err(DisagreementError::EmptyField("evidencia_verificada_vacia"));
        }
        if self.revision.trim().is_empty() {
            return Err(DisagreementError::EmptyField("revision_verificada_vacia"));
        }
        Classified::verified((), self.basis.clone())
            .validate()
            .map_err(DisagreementError::VerificacionInvalida)
    }

    fn to_json(&self) -> String {
        format!(
            "{{\"resumen\":{},\"evidencia\":{},\"revision\":{},\"nivel\":\"verified\",\"base\":{}}}",
            json_string(&self.summary),
            json_string(&self.evidence),
            json_string(&self.revision),
            json_string(&self.basis.render()),
        )
    }
}

/// Verificación aplicada a un registro: el resultado
/// real y el instante monotónico en que se verificó.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verification {
    pub outcome: VerifiedOutcome,
    pub at_ms: u64,
}

impl Verification {
    fn to_json(&self) -> String {
        format!(
            "{{\"resultado\":{},\"at_ms\":{},\"nivel\":\"verified\"}}",
            self.outcome.to_json(),
            self.at_ms,
        )
    }
}

/// Clase del aprendizaje sin verificación: hipótesis
/// propuesta o deducción derivada del conflicto. Nunca
/// hecho verificado (AC#3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LessonKind {
    Hypothesis,
    Deduction,
}

impl LessonKind {
    pub fn as_str(self) -> &'static str {
        match self {
            LessonKind::Hypothesis => "hipotesis",
            LessonKind::Deduction => "deduccion",
        }
    }
}

/// Lección aprendida de un desacuerdo **sin verificar**:
/// texto con su clase, su nivel `deduced` y
/// `verificado:false`/`permiso:false` siempre en JSON.
/// Una lección no es un efecto ni mueve el registro a
/// verificado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnverifiedLesson {
    pub disagreement_id: String,
    pub topic: String,
    pub kind: LessonKind,
    pub text: String,
    pub at_ms: u64,
}

impl UnverifiedLesson {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"desacuerdo\":{},\"tema\":{},\"tipo\":{},\"texto\":{},\"at_ms\":{},\"nivel\":\"deduced\",\"verificado\":false,\"permiso\":false}}",
            json_string(&self.disagreement_id),
            json_string(&self.topic),
            json_string(self.kind.as_str()),
            json_string(&self.text),
            self.at_ms,
        )
    }
}

/// Calibración registrada de una conclusión probabilística
/// contra el resultado real: qué fuente afirmó qué, qué
/// se observó, si coincidió y con qué error. Es la
/// materia prima de Brier/ECE de BEG-128, por muestra.
#[derive(Clone, Debug, PartialEq)]
pub struct CalibrationRecord {
    pub channel: ChannelKind,
    /// Proveedor o predictor calibrado.
    pub source_id: String,
    pub source_version: Option<u32>,
    /// Identificador de la conclusión calibrada.
    pub identifier: String,
    pub topic: String,
    /// Resumen de lo predicho (conclusión).
    pub predicted: String,
    /// Resumen de lo observado (resultado verificado).
    pub observed: String,
    /// Si lo predicho coincide con lo observado en el
    /// criterio propio del tipo (≥500‰ en booleanas,
    /// dentro del intervalo en numéricas, igualdad en
    /// el resto).
    pub matched: bool,
    pub abs_error: Option<f64>,
    /// Solo en booleanas: `(p − observado)²`.
    pub brier: Option<f64>,
    /// Solo en numéricas: si el observado cayó en el
    /// intervalo declarado.
    pub inside_interval: Option<bool>,
    /// Solo en booleanas: probabilidad predicha (0..=1).
    pub probability: Option<f64>,
    /// Revisión de la conclusión calibrada.
    pub revision: String,
    /// Evidencia de la verificación aplicada.
    pub evidence: String,
    pub at_ms: u64,
}

impl CalibrationRecord {
    fn to_json(&self) -> String {
        format!(
            "{{\"tipo\":\"calibracion\",\"canal\":{},\"fuente\":{},\"fuente_version\":{},\"identificador\":{},\"tema\":{},\"predicho\":{},\"observado\":{},\"coincide\":{},\"error_absoluto\":{},\"brier\":{},\"dentro_intervalo\":{},\"probabilidad\":{},\"revision\":{},\"evidencia\":{},\"at_ms\":{}}}",
            json_string(self.channel.as_str()),
            json_string(&self.source_id),
            opt_u32_json(self.source_version),
            json_string(&self.identifier),
            json_string(&self.topic),
            json_string(&self.predicted),
            json_string(&self.observed),
            self.matched,
            opt_f64_json(self.abs_error),
            opt_f64_json(self.brier),
            opt_bool_json(self.inside_interval),
            opt_f64_json(self.probability),
            json_string(&self.revision),
            json_string(&self.evidence),
            self.at_ms,
        )
    }
}

/// Regresión reproducible conservada como efecto: los
/// pasos mínimos (BEG-136) que siguen reproduciendo el
/// veredicto al plegarlos con el `replay` de producción,
/// con su huella exacta y la contabilidad completa del
/// coste de minimización.
#[derive(Clone, Debug, PartialEq)]
pub struct RegressionEffect {
    pub case_id: String,
    /// Huella exacta de los pasos conservados.
    pub fingerprint: String,
    /// Clase emitida que la regresión conserva.
    pub emit_kind: String,
    /// Pasos conservados tras minimizar: la regresión
    /// misma, reproducible plegando esta secuencia.
    pub steps: Vec<ReplayStep>,
    pub original_steps: usize,
    pub attempts: u64,
    pub accepted_removals: u64,
    pub rejected_removals: u64,
    pub discarded_unapproved: Vec<usize>,
    pub budget_exhausted: bool,
    pub one_minimal: bool,
}

impl RegressionEffect {
    pub fn kept_steps(&self) -> usize {
        self.steps.len()
    }

    fn to_json(&self) -> String {
        let pasos: Vec<String> = self.steps.iter().map(|s| json_string(&step_render(s))).collect();
        let discarded: Vec<String> = self
            .discarded_unapproved
            .iter()
            .map(|i| i.to_string())
            .collect();
        format!(
            "{{\"tipo\":\"regresion\",\"caso\":{},\"huella\":{},\"emit_kind\":{},\"pasos_conservados\":{},\"pasos_originales\":{},\"intentos\":{},\"eliminaciones_aceptadas\":{},\"eliminaciones_descartadas\":{},\"descartados_no_aprobados\":[{}],\"presupuesto_agotado\":{},\"minimo_1\":{},\"pasos\":[{}]}}",
            json_string(&self.case_id),
            json_string(&self.fingerprint),
            json_string(&self.emit_kind),
            self.steps.len(),
            self.original_steps,
            self.attempts,
            self.accepted_removals,
            self.rejected_removals,
            discarded.join(","),
            self.budget_exhausted,
            self.one_minimal,
            pasos.join(","),
        )
    }
}

/// Efecto de aprendizaje de un desacuerdo verificado:
/// exactamente los tres caminos de AC#2, sin un cuarto
/// efecto inventado. Un registro verificado siempre
/// lleva al menos uno; uno sin verificar, ninguno.
#[derive(Clone, Debug, PartialEq)]
pub enum DisagreementEffect {
    Calibration(CalibrationRecord),
    /// Borrador BEG-137 revisable, inactivo por
    /// construcción (su JSON lo declara anidado).
    RuleCandidate(Box<DistilledDraft>),
    Regression(Box<RegressionEffect>),
}

impl DisagreementEffect {
    pub fn kind_str(&self) -> &'static str {
        match self {
            DisagreementEffect::Calibration(_) => "calibracion",
            DisagreementEffect::RuleCandidate(_) => "regla_candidata",
            DisagreementEffect::Regression(_) => "regresion",
        }
    }

    fn to_json(&self) -> String {
        match self {
            DisagreementEffect::Calibration(r) => r.to_json(),
            DisagreementEffect::RuleCandidate(draft) => format!(
                "{{\"tipo\":\"regla_candidata\",\"borrador\":{}}}",
                draft.to_json()
            ),
            DisagreementEffect::Regression(effect) => effect.to_json(),
        }
    }
}

/// Un desacuerdo registrado: tema, conclusiones en
/// conflicto (cada una con canal, evidencia y revisión),
/// lecciones sin verificar si las hay, verificación si
/// el resultado real ya se contrastó y efectos producidos
/// (vacía hasta verificar). La huella `id` es
/// determinista sobre tema y conclusiones.
#[derive(Clone, Debug, PartialEq)]
pub struct DisagreementRecord {
    pub id: String,
    pub topic: String,
    pub conclusions: Vec<Conclusion>,
    pub created_at_ms: u64,
    pub verification: Option<Verification>,
    pub effects: Vec<DisagreementEffect>,
    pub lessons: Vec<UnverifiedLesson>,
}

impl DisagreementRecord {
    /// Construye un registro **sin verificar** y sin
    /// efectos: nace como situación pendiente del
    /// resultado real, nunca como hecho.
    pub fn new(
        topic: &str,
        conclusions: Vec<Conclusion>,
        created_at_ms: u64,
    ) -> Result<Self, DisagreementError> {
        if topic.trim().is_empty() {
            return Err(DisagreementError::EmptyField("tema_vacio"));
        }
        if conclusions.len() < 2 {
            return Err(DisagreementError::ConclusionesInsuficientes);
        }
        if conclusions.len() > MAX_CONCLUSIONS {
            return Err(DisagreementError::ConclusionInvalida(
                "demasiadas_conclusiones",
            ));
        }
        for conclusion in &conclusions {
            conclusion.validate()?;
        }
        let mut distinct: Vec<String> = Vec::new();
        for conclusion in &conclusions {
            let key = conclusion.conflict_key();
            if !distinct.contains(&key) {
                distinct.push(key);
            }
        }
        if distinct.len() < 2 {
            return Err(DisagreementError::SinConflicto);
        }
        let renders: Vec<String> = conclusions.iter().map(|c| c.render()).collect();
        let id = fnv1a_hex(&format!("{}\u{1f}{}", topic, renders.join("\u{1f}")));
        Ok(DisagreementRecord {
            id,
            topic: topic.to_string(),
            conclusions,
            created_at_ms,
            verification: None,
            effects: Vec::new(),
            lessons: Vec::new(),
        })
    }

    /// Invariante de estado: verificado ⇒ resultado
    /// válido y al menos un efecto; sin verificar ⇒ ni
    /// resultado ni efectos. Las lecciones pueden existir
    /// en ambos estados como historia declarada.
    pub fn validate(&self) -> Result<(), DisagreementError> {
        match &self.verification {
            Some(verification) => {
                verification.outcome.validate()?;
                if self.effects.is_empty() {
                    return Err(DisagreementError::EstadoInconsistente(
                        "verificado_sin_efecto",
                    ));
                }
            }
            None => {
                if !self.effects.is_empty() {
                    return Err(DisagreementError::EstadoInconsistente(
                        "efecto_sin_verificar",
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn is_verified(&self) -> bool {
        self.verification.is_some()
    }

    pub fn to_json(&self) -> String {
        let conclusiones: Vec<String> = self.conclusions.iter().map(|c| c.to_json()).collect();
        let verificacion = match &self.verification {
            Some(v) => v.to_json(),
            None => "null".to_string(),
        };
        let lecciones: Vec<String> = self.lessons.iter().map(|l| l.to_json()).collect();
        let efectos: Vec<String> = self.effects.iter().map(|e| e.to_json()).collect();
        format!(
            "{{\"schema\":{},\"schema_version\":{},\"id\":{},\"tema\":{},\"creado_en_ms\":{},\"verificado\":{},\"not_run_es_pass\":false,\"conclusiones\":[{}],\"verificacion\":{},\"lecciones\":[{}],\"efectos\":[{}]}}",
            json_string(DISAGREEMENT_SCHEMA),
            DISAGREEMENT_SCHEMA_VERSION,
            json_string(&self.id),
            json_string(&self.topic),
            self.created_at_ms,
            self.is_verified(),
            conclusiones.join(","),
            verificacion,
            lecciones.join(","),
            efectos.join(","),
        )
    }
}

fn calibrate(
    conclusion: &Conclusion,
    topic: &str,
    outcome: &VerifiedOutcome,
    observed: &ObservedValue,
    at_ms: u64,
) -> Result<CalibrationRecord, DisagreementError> {
    let (matched, abs_error, brier, inside_interval, probability) = match (&conclusion.value, observed)
    {
        (ConclusionValue::BoolPermille(p), ObservedValue::Bool(b)) => {
            let prob = f64::from(*p) / 1000.0;
            let actual = if *b { 1.0 } else { 0.0 };
            (
                (*p >= 500) == *b,
                Some((prob - actual).abs()),
                Some((prob - actual).powi(2)),
                None,
                Some(prob),
            )
        }
        (ConclusionValue::ChoiceWinner(w), ObservedValue::ChoiceWinner(o)) => {
            (w == o, None, None, None, None)
        }
        (ConclusionValue::Score(v), ObservedValue::Score(o)) => {
            (*v == *o, Some((*v as f64 - *o as f64).abs()), None, None, None)
        }
        (
            ConclusionValue::Numeric {
                value,
                lower,
                upper,
            },
            ObservedValue::Numeric(o),
        ) => {
            let inside = o >= lower && o <= upper;
            (inside, Some((value - o).abs()), None, Some(inside), None)
        }
        (ConclusionValue::Label(l), ObservedValue::Label(o)) => (l == o, None, None, None, None),
        _ => return Err(DisagreementError::TipoIncompatible),
    };
    Ok(CalibrationRecord {
        channel: conclusion.channel,
        source_id: conclusion.source_id.clone(),
        source_version: conclusion.source_version,
        identifier: conclusion.identifier.clone(),
        topic: topic.to_string(),
        predicted: conclusion.summary.clone(),
        observed: outcome.summary.clone(),
        matched,
        abs_error,
        brier,
        inside_interval,
        probability,
        revision: conclusion.revision.clone(),
        evidence: outcome.evidence.clone(),
        at_ms,
    })
}

/// Registros de desacuerdo derivados de un informe
/// diferencial (BEG-138): un registro por paso
/// divergente con al menos dos resultados distintos,
/// con el tema `recorrido:paso` (el primer divergente
/// del informe es así localizable en su tema). Los
/// pasos que coinciden o carecen de comparación no
/// generan registro: no hay conflicto que conservar.
pub fn disagreements_from_differential(
    report: &DifferentialReport,
    created_at_ms: u64,
) -> Vec<DisagreementRecord> {
    let mut out = Vec::new();
    for step in &report.pasos {
        if !step.divergente || step.resultados.len() < 2 {
            continue;
        }
        let mut distinct: Vec<String> = Vec::new();
        for result in &step.resultados {
            let label = result.resultado.as_str().to_string();
            if !distinct.contains(&label) {
                distinct.push(label);
            }
        }
        if distinct.len() < 2 {
            continue;
        }
        let conclusions: Vec<Conclusion> = step
            .resultados
            .iter()
            .map(|r| Conclusion::from_step_result(&step.paso_id, r))
            .collect();
        let topic = format!("{}:{}", report.recorrido, step.paso_id);
        if let Ok(record) = DisagreementRecord::new(&topic, conclusions, created_at_ms) {
            out.push(record);
        }
    }
    out
}

/// Registro en memoria de desacuerdos: conserva las
/// conclusiones en conflicto por huella y gobierna las
/// dos transiciones honestas —aprender sin verificar
/// (solo hipótesis/deducción) y verificar con efecto
/// (calibración, regla candidata o regresión)—. Ninguna
/// transición fuerza un resultado: todo fallo declarado
/// deja el registro exactamente como estaba.
#[derive(Clone, Debug, Default)]
pub struct DisagreementRegister {
    records: Vec<DisagreementRecord>,
}

impl DisagreementRegister {
    pub fn new() -> Self {
        DisagreementRegister { records: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn records(&self) -> &[DisagreementRecord] {
        &self.records
    }

    pub fn get(&self, id: &str) -> Option<&DisagreementRecord> {
        self.records.iter().find(|r| r.id == id)
    }

    pub fn verified_count(&self) -> usize {
        self.records.iter().filter(|r| r.is_verified()).count()
    }

    /// Registra un desacuerdo sin verificar. Devuelve su
    /// huella; un duplicado exacto (mismo tema y mismas
    /// conclusiones) se rechaza en vez de duplicar.
    pub fn register(&mut self, record: DisagreementRecord) -> Result<String, DisagreementError> {
        record.validate()?;
        if self.records.len() >= MAX_DISAGREEMENTS {
            return Err(DisagreementError::RegistroLleno);
        }
        if self.records.iter().any(|r| r.id == record.id) {
            return Err(DisagreementError::Duplicado);
        }
        let id = record.id.clone();
        self.records.push(record);
        Ok(id)
    }

    fn record_mut(&mut self, id: &str) -> Result<&mut DisagreementRecord, DisagreementError> {
        self.records
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or(DisagreementError::NoExiste)
    }

    /// Aprende de un desacuerdo **sin verificar** (AC#3):
    /// la lección entra como hipótesis o deducción con
    /// nivel `deduced`, jamás como hecho verificado ni
    /// como efecto. Sobre un registro ya verificado se
    /// rechaza: lo aprendido tras verificar es el efecto.
    pub fn learn_unverified(
        &mut self,
        id: &str,
        kind: LessonKind,
        text: &str,
        at_ms: u64,
    ) -> Result<UnverifiedLesson, DisagreementError> {
        if text.trim().is_empty() {
            return Err(DisagreementError::EmptyField("leccion_vacia"));
        }
        let record = self.record_mut(id)?;
        if record.is_verified() {
            return Err(DisagreementError::YaVerificado);
        }
        let lesson = UnverifiedLesson {
            disagreement_id: record.id.clone(),
            topic: record.topic.clone(),
            kind,
            text: text.to_string(),
            at_ms,
        };
        record.lessons.push(lesson.clone());
        Ok(lesson)
    }

    /// Verifica el resultado real y calibra el canal
    /// probabilístico declarado contra él (AC#2). Produce
    /// una [`CalibrationRecord`] por conclusión de ese
    /// canal (habitualmente una). Si el tipo observado no
    /// casa, si el canal no es calibrable o no está, o si
    /// el resultado no valida en `ontology`, el registro
    /// permanece sin verificar y sin efectos.
    pub fn verify_with_calibration(
        &mut self,
        id: &str,
        outcome: VerifiedOutcome,
        channel: ChannelKind,
        observed: &ObservedValue,
        at_ms: u64,
    ) -> Result<Vec<CalibrationRecord>, DisagreementError> {
        outcome.validate()?;
        observed.validate()?;
        if !channel.is_calibrable() {
            return Err(DisagreementError::SinCanalCalibrable);
        }
        let record = self.record_mut(id)?;
        if record.is_verified() {
            return Err(DisagreementError::YaVerificado);
        }
        let targets: Vec<Conclusion> = record
            .conclusions
            .iter()
            .filter(|c| c.channel == channel)
            .cloned()
            .collect();
        if targets.is_empty() {
            return Err(DisagreementError::SinCanalCalibrable);
        }
        let mut calibrations = Vec::with_capacity(targets.len());
        for conclusion in &targets {
            calibrations.push(calibrate(conclusion, &record.topic, &outcome, observed, at_ms)?);
        }
        record.verification = Some(Verification { outcome, at_ms });
        for calibration in &calibrations {
            record
                .effects
                .push(DisagreementEffect::Calibration(calibration.clone()));
        }
        Ok(calibrations)
    }

    /// Verifica el resultado real y conserva como efecto
    /// un borrador de regla candidata de BEG-137
    /// (AC#2). El borrador ha de estar en estado
    /// `borrador`: una regla ya activa o sustituida no se
    /// presenta como candidata revisable de este
    /// desacuerdo. Este módulo no destila ni activa: la
    /// variante y su contraste en replay son de quien
    /// destila; aquí solo se enlaza con la verificación.
    pub fn verify_with_rule_candidate(
        &mut self,
        id: &str,
        outcome: VerifiedOutcome,
        draft: DistilledDraft,
        at_ms: u64,
    ) -> Result<String, DisagreementError> {
        outcome.validate()?;
        if draft.state != DraftState::Draft {
            return Err(DisagreementError::BorradorNoElegible);
        }
        let draft_id = draft.id.clone();
        let record = self.record_mut(id)?;
        if record.is_verified() {
            return Err(DisagreementError::YaVerificado);
        }
        record.verification = Some(Verification { outcome, at_ms });
        record
            .effects
            .push(DisagreementEffect::RuleCandidate(Box::new(draft)));
        Ok(draft_id)
    }

    /// Verifica el resultado real y conserva como efecto
    /// una regresión reproducible (AC#2): minimiza los
    /// pasos aportados con BEG-136 bajo el predicado de
    /// producción (el `replay` de BEG-114/126 emite
    /// `emit_kind`, con `correlation_contains` si se
    /// declara) y guarda la secuencia mínima. Si la
    /// secuencia original no reproduce, no hay efecto y
    /// el registro permanece sin verificar.
    #[allow(clippy::too_many_arguments)]
    pub fn verify_with_regression(
        &mut self,
        id: &str,
        outcome: VerifiedOutcome,
        case_id: &str,
        steps: &[ReplayStep],
        rules: Vec<Rule>,
        emit_kind: &str,
        correlation_contains: Option<&str>,
        max_attempts: usize,
        at_ms: u64,
    ) -> Result<RegressionEffect, DisagreementError> {
        outcome.validate()?;
        if !valid_id(case_id) {
            return Err(DisagreementError::EmptyField("identificador_caso_invalido"));
        }
        if steps.is_empty() {
            return Err(DisagreementError::EmptyField("pasos_vacios"));
        }
        if emit_kind.trim().is_empty() {
            return Err(DisagreementError::EmptyField("emit_kind_vacio"));
        }
        let record = self.record_mut(id)?;
        if record.is_verified() {
            return Err(DisagreementError::YaVerificado);
        }
        let mut reproduces = |trial: &[ReplayStep]| -> bool {
            match replay(rules.clone(), trial) {
                Ok(out) => out.candidates.iter().any(|c| {
                    c.emit_kind == emit_kind
                        && correlation_contains
                            .map(|needle| c.correlation.contains(needle))
                            .unwrap_or(true)
                }),
                Err(_) => false,
            }
        };
        let fragments = vec![None; steps.len()];
        let minimized = minimize_sequence(steps, &fragments, &[], max_attempts, &mut reproduces)
            .map_err(|e| match e {
                MinimizeError::OriginalDoesNotReproduce => DisagreementError::RegresionNoReproduce,
                other => DisagreementError::RegresionInvalida(other.as_str()),
            })?;
        let effect = RegressionEffect {
            case_id: case_id.to_string(),
            fingerprint: steps_fingerprint(&minimized.kept),
            emit_kind: emit_kind.to_string(),
            steps: minimized.kept.clone(),
            original_steps: steps.len(),
            attempts: minimized.attempts,
            accepted_removals: minimized.accepted_removals,
            rejected_removals: minimized.rejected_removals,
            discarded_unapproved: minimized.discarded_unapproved.clone(),
            budget_exhausted: minimized.budget_exhausted,
            one_minimal: minimized.one_minimal,
        };
        record.verification = Some(Verification { outcome, at_ms });
        record
            .effects
            .push(DisagreementEffect::Regression(Box::new(effect.clone())));
        Ok(effect)
    }

    /// Informe único del registro: recuentos declarados
    /// y cada desacuerdo con sus conclusiones, su
    /// verificación (o `null`), sus lecciones sin
    /// verificar y sus efectos. `not_run_es_pass:false`
    /// siempre: lo sin verificar no cuenta como PASS.
    pub fn to_json(&self) -> String {
        let rows: Vec<String> = self.records.iter().map(|r| r.to_json()).collect();
        format!(
            "{{\"schema\":{},\"schema_version\":{},\"total\":{},\"verificados\":{},\"sin_verificar\":{},\"not_run_es_pass\":false,\"desacuerdos\":[{}]}}",
            json_string(DISAGREEMENT_SCHEMA),
            DISAGREEMENT_SCHEMA_VERSION,
            self.records.len(),
            self.verified_count(),
            self.records.len() - self.verified_count(),
            rows.join(","),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decision::{provider_basis, AnswerValue, Calibration, Permille};
    use crate::differential::{
        run as differential_run, DeclaredVia, FuenteKind, JourneyStep, RouteAttempt,
    };
    use crate::distill::{distill_from_regression, CaseScript, RegressionProvenance};
    use crate::ontology::BasisRef;
    use crate::predict::{predict_basis, SeriesKind};
    use crate::reflex::{builtin_rules, replay, ReflexEvent, Value};
    use crate::situation::{SourceId, SubjectKey};
    use crate::uat::OutcomeKind;
    use std::collections::BTreeMap;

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

    fn reflex_timeout_candidate() -> ReflexCandidate {
        let steps = vec![
            ReplayStep::DeclareSource(feed()),
            ev(1, 0, "operation.started", "op1"),
            ReplayStep::AdvanceTo(2_000),
        ];
        let out = replay(builtin_rules(), &steps).expect("replay válido");
        out.candidates
            .into_iter()
            .find(|c| c.emit_kind == "operation_timeout")
            .expect("la regla incorporada emite timeout")
    }

    fn decision_bool_candidate(p_true: u32) -> DecisionCandidate {
        DecisionCandidate {
            question_id: "q-timeout".to_string(),
            rule_id: "reflex.operation_timeout".to_string(),
            kind: "bool".to_string(),
            level: ObservationLevel::Deduced,
            basis: provider_basis("local-deterministic", 1),
            provider_id: "local-deterministic".to_string(),
            provider_version: 1,
            revision: 7,
            value: AnswerValue::Bool {
                p_true: Permille::new(p_true).expect("permille"),
            },
            calibration: Calibration::Unknown,
            at_ms: 9_000,
            expires_at_ms: 19_000,
            cost_units: 0,
        }
    }

    fn prediction_numeric() -> Prediction {
        Prediction {
            series_id: "serie-op1".to_string(),
            kind: SeriesKind::EndToEndMs,
            entity_id: "app".to_string(),
            level: ObservationLevel::Deduced,
            basis: predict_basis("ewma-cusum", 1),
            predictor_id: "ewma-cusum".to_string(),
            predictor_version: 1,
            revision: 7,
            horizon_steps: 3,
            target_step: 42,
            issued_at_ms: 9_000,
            value: 1200.0,
            lower: 800.0,
            upper: 1600.0,
            sigma: 200.0,
            samples_used: 24,
            ewma_level: 1150.0,
            cusum_max: 0.5,
        }
    }

    fn verified_outcome(summary: &str) -> VerifiedOutcome {
        VerifiedOutcome::new(
            summary,
            "verificación de campo: outcome terminal contrastado en la traza",
            "rev=9",
            BasisRef::evidence("situation.source_present"),
        )
        .expect("resultado verificado válido")
    }

    fn base_record() -> DisagreementRecord {
        let conclusions = vec![
            Conclusion::from_reflex_candidate(&reflex_timeout_candidate()).expect("reflex"),
            Conclusion::from_decision_candidate(&decision_bool_candidate(900)).expect("system one"),
            Conclusion::from_prediction(&prediction_numeric()).expect("predictor"),
        ];
        DisagreementRecord::new("timeout-op1", conclusions, 10_000).expect("registro válido")
    }

    fn regression_steps() -> Vec<ReplayStep> {
        vec![
            ReplayStep::DeclareSource(feed()),
            ev(1, 0, "operation.started", "op1"),
            ev(2, 100, "operation.completed", "op9"),
            ev(3, 150, "operation.started", "op2"),
            ev(4, 300, "operation.completed", "op2"),
            ReplayStep::AdvanceTo(2_000),
        ]
    }

    // BEG-151 (AC#1+#3+#2): el ciclo completo con los tres
    // canales —registro con conclusiones/evidencia/canal/
    // revisión, hipótesis mientras no hay verificación y,
    // tras verificar el resultado real, calibración
    // registrada como efecto.
    #[test]
    fn ciclo_completo_hasta_calibracion() {
        let mut register = DisagreementRegister::new();
        let record = base_record();
        assert_eq!(record.conclusions.len(), 3);
        for conclusion in &record.conclusions {
            assert!(!conclusion.evidence.trim().is_empty());
            assert!(!conclusion.revision.trim().is_empty());
            assert_ne!(conclusion.level, ObservationLevel::Verified);
        }
        let json = record.to_json();
        assert!(json.contains("\"verificado\":false"), "{json}");
        assert!(json.contains("\"not_run_es_pass\":false"), "{json}");
        assert!(json.contains("\"efectos\":[]"), "{json}");
        assert!(json.contains("\"canal\":\"reflex\""), "{json}");
        assert!(json.contains("\"canal\":\"system_one\""), "{json}");
        assert!(json.contains("\"canal\":\"predictor\""), "{json}");
        let id = register.register(record).expect("registro válido");

        let lesson = register
            .learn_unverified(
                &id,
                LessonKind::Hypothesis,
                "la ventana incorporada queda corta para op1",
                11_000,
            )
            .expect("hipótesis admisible sin verificar");
        let lesson_json = lesson.to_json();
        assert!(lesson_json.contains("\"tipo\":\"hipotesis\""), "{lesson_json}");
        assert!(lesson_json.contains("\"nivel\":\"deduced\""), "{lesson_json}");
        assert!(lesson_json.contains("\"verificado\":false"), "{lesson_json}");
        let pending = register.get(&id).unwrap();
        assert!(!pending.is_verified());
        assert!(pending.effects.is_empty(), "sin verificar no hay efectos");

        let calibrations = register
            .verify_with_calibration(
                &id,
                verified_outcome("timeout confirmado: sin completed correlacionado"),
                ChannelKind::SystemOne,
                &ObservedValue::Bool(true),
                12_000,
            )
            .expect("calibración registrada");
        assert_eq!(calibrations.len(), 1);
        let calibration = &calibrations[0];
        assert!(calibration.matched);
        assert_eq!(calibration.probability, Some(0.9));
        assert!((calibration.brier.unwrap() - 0.01).abs() < 1e-9);
        assert_eq!(calibration.source_id, "local-deterministic");
        assert_eq!(calibration.source_version, Some(1));
        assert_eq!(calibration.revision, "7");

        let verified = register.get(&id).unwrap();
        assert!(verified.is_verified());
        assert_eq!(verified.effects.len(), 1);
        assert_eq!(verified.effects[0].kind_str(), "calibracion");
        assert_eq!(verified.lessons.len(), 1, "la hipótesis queda como historia");
        let json = verified.to_json();
        assert!(json.contains("\"verificado\":true"), "{json}");
        assert!(json.contains("\"tipo\":\"calibracion\""), "{json}");
        assert!(json.contains("\"nivel\":\"verified\""), "{json}");

        assert_eq!(
            register
                .verify_with_calibration(
                    &id,
                    verified_outcome("otra vez"),
                    ChannelKind::SystemOne,
                    &ObservedValue::Bool(true),
                    13_000,
                ),
            Err(DisagreementError::YaVerificado)
        );
        assert_eq!(
            register.learn_unverified(&id, LessonKind::Deduction, "tarde", 13_000),
            Err(DisagreementError::YaVerificado)
        );
        assert_eq!(register.verified_count(), 1);
        let report = register.to_json();
        assert!(report.contains("\"total\":1"), "{report}");
        assert!(report.contains("\"verificados\":1"), "{report}");
        assert!(report.contains("\"sin_verificar\":0"), "{report}");
    }

    // BEG-151 (AC#2, predictor): la numérica calibra con
    // error absoluto y dentro/fuera del intervalo; un tipo
    // incompatible se rechaza sin verificar el registro.
    #[test]
    fn ciclo_hasta_calibracion_de_predictor() {
        let mut register = DisagreementRegister::new();
        let record = base_record();
        let id = register.register(record).expect("registro válido");
        assert_eq!(
            register.verify_with_calibration(
                &id,
                verified_outcome("valor medido 1500"),
                ChannelKind::Predictor,
                &ObservedValue::Bool(true),
                12_000,
            ),
            Err(DisagreementError::TipoIncompatible)
        );
        assert!(!register.get(&id).unwrap().is_verified());
        assert!(register.get(&id).unwrap().effects.is_empty());

        let calibrations = register
            .verify_with_calibration(
                &id,
                verified_outcome("valor medido 1500"),
                ChannelKind::Predictor,
                &ObservedValue::Numeric(1500.0),
                12_000,
            )
            .expect("calibración numérica");
        assert_eq!(calibrations.len(), 1);
        let calibration = &calibrations[0];
        assert!(calibration.matched);
        assert_eq!(calibration.inside_interval, Some(true));
        assert_eq!(calibration.abs_error, Some(300.0));
        assert_eq!(calibration.brier, None);
        assert_eq!(calibration.source_id, "ewma-cusum");
    }

    fn variant_window_5000() -> crate::reflex::Rule {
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
        let steps = regression_steps();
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
            10_000,
            20_000,
            30_000,
        )
        .expect("destilación válida")
    }

    // BEG-151 (AC#2, regla): verificado el desacuerdo, el
    // borrador BEG-137 queda enlazado como efecto revisable
    // e inactivo; un borrador ya activo no es elegible.
    #[test]
    fn ciclo_hasta_regla_candidata() {
        let mut register = DisagreementRegister::new();
        let id = register.register(base_record()).expect("registro válido");
        let mut active = draft_from_regression();
        active.state = DraftState::Active;
        assert_eq!(
            register.verify_with_rule_candidate(
                &id,
                verified_outcome("timeout confirmado"),
                active,
                12_000,
            ),
            Err(DisagreementError::BorradorNoElegible)
        );
        assert!(!register.get(&id).unwrap().is_verified());

        let draft_id = register
            .verify_with_rule_candidate(
                &id,
                verified_outcome("timeout confirmado"),
                draft_from_regression(),
                12_000,
            )
            .expect("candidata enlazada");
        let verified = register.get(&id).unwrap();
        assert!(verified.is_verified());
        assert_eq!(verified.effects.len(), 1);
        match &verified.effects[0] {
            DisagreementEffect::RuleCandidate(draft) => {
                assert_eq!(draft.id, draft_id);
                assert_eq!(draft.state, DraftState::Draft);
                assert!(!draft.is_active());
            }
            other => panic!("efecto inesperado: {}", other.kind_str()),
        }
        let json = verified.to_json();
        assert!(json.contains("\"tipo\":\"regla_candidata\""), "{json}");
        assert!(
            json.contains("\"verificado\":false"),
            "el borrador anidado sigue sin verificar: {json}"
        );
    }

    // BEG-151 (AC#2, regresión): los pasos mínimos quedan
    // en el efecto y reproducen al plegarlos con el motor
    // de producción; una secuencia que no reproduce no
    // verifica nada.
    #[test]
    fn ciclo_hasta_regresion_reproducible() {
        let mut register = DisagreementRegister::new();
        let id = register.register(base_record()).expect("registro válido");
        let silent = vec![
            ReplayStep::DeclareSource(feed()),
            ev(1, 0, "operation.completed", "op1"),
            ReplayStep::AdvanceTo(2_000),
        ];
        assert_eq!(
            register.verify_with_regression(
                &id,
                verified_outcome("timeout confirmado"),
                "reg-timeout-op1",
                &silent,
                builtin_rules(),
                "operation_timeout",
                Some("s:op1"),
                512,
                12_000,
            ),
            Err(DisagreementError::RegresionNoReproduce)
        );
        assert!(!register.get(&id).unwrap().is_verified());

        let effect = register
            .verify_with_regression(
                &id,
                verified_outcome("timeout confirmado"),
                "reg-timeout-op1",
                &regression_steps(),
                builtin_rules(),
                "operation_timeout",
                Some("s:op1"),
                512,
                12_000,
            )
            .expect("regresión conservada");
        assert_eq!(effect.kept_steps(), 3);
        assert_eq!(effect.original_steps, 6);
        assert!(effect.one_minimal);
        assert_eq!(effect.fingerprint, steps_fingerprint(&effect.steps));
        let replayed = replay(builtin_rules(), &effect.steps).expect("replay de la regresión");
        assert!(
            replayed
                .candidates
                .iter()
                .any(|c| c.emit_kind == "operation_timeout" && c.correlation.contains("s:op1")),
            "la regresión conservada reproduce el veredicto"
        );
        let verified = register.get(&id).unwrap();
        assert_eq!(verified.effects[0].kind_str(), "regresion");
        let json = verified.to_json();
        assert!(json.contains("\"tipo\":\"regresion\""), "{json}");
        assert!(json.contains("\"minimo_1\":true"), "{json}");
        eprintln!(
            "MEDICION regresion_beg151 intentos={} conservados={} originales={}",
            effect.attempts,
            effect.kept_steps(),
            effect.original_steps
        );
    }

    // BEG-151 (AC#1, diferencial): cada paso divergente de
    // BEG-138 se conserva como registro con sus vías como
    // canales; un recorrido sin divergencia no genera nada.
    #[test]
    fn diferencial_genera_desacuerdos() {
        let steps = vec![
            JourneyStep::new("acuerdo", "ambas vias coinciden"),
            JourneyStep::new("emite", "emitir timeout"),
        ];
        let declared = vec![
            DeclaredVia::measured(ViaKind::Reglas),
            DeclaredVia::measured(ViaKind::Modelo),
        ];
        let attempts = vec![
            RouteAttempt::new(
                ViaKind::Reglas,
                "acuerdo",
                OutcomeKind::Success,
                "replay emite en acuerdo",
                FuenteKind::Real,
            )
            .with_revision("seq9"),
            RouteAttempt::new(
                ViaKind::Modelo,
                "acuerdo",
                OutcomeKind::Success,
                "modelo coincide en acuerdo",
                FuenteKind::Real,
            )
            .with_revision("seq9"),
            RouteAttempt::new(
                ViaKind::Reglas,
                "emite",
                OutcomeKind::Success,
                "replay emite timeout",
                FuenteKind::Real,
            )
            .with_revision("seq9"),
            RouteAttempt::new(
                ViaKind::Modelo,
                "emite",
                OutcomeKind::Failure,
                "modelo no emite timeout",
                FuenteKind::DobleEtiquetado,
            )
            .with_revision("seq9"),
        ];
        let report = differential_run("recorrido-timeout", &steps, &declared, &attempts)
            .expect("diferencial válido");
        assert_eq!(report.primer_divergente.as_deref(), Some("emite"));
        let records = disagreements_from_differential(&report, 10_000);
        assert_eq!(records.len(), 1);
        let record = &records[0];
        assert_eq!(record.topic, "recorrido-timeout:emite");
        assert_eq!(record.conclusions.len(), 2);
        assert_eq!(record.conclusions[0].channel, ChannelKind::Reflex);
        assert_eq!(record.conclusions[0].summary, "success");
        assert_eq!(record.conclusions[0].revision, "seq9");
        assert_eq!(record.conclusions[1].channel, ChannelKind::SystemOne);
        assert_eq!(record.conclusions[1].summary, "failure");
        assert!(record.conclusions[1].evidence.contains("doble_etiquetado"));

        let mut register = DisagreementRegister::new();
        for record in records {
            register.register(record).expect("desacuerdo registrable");
        }
        assert_eq!(register.len(), 1);
        assert_eq!(register.verified_count(), 0);
        assert!(register.to_json().contains("\"sin_verificar\":1"));

        let coincidente = differential_run(
            "recorrido-ok",
            &steps[..1],
            &declared,
            &attempts[..2],
        )
        .expect("diferencial coincidente válido");
        assert!(disagreements_from_differential(&coincidente, 10_000).is_empty());
    }

    // BEG-151 (fronteras): nada entra como hecho verificado
    // por la puerta de atrás —candidatos forzados, bases no
    // registradas, duplicados y conflictos inventados—.
    #[test]
    fn rechazos_de_frontera() {
        let mut forced = decision_bool_candidate(900);
        forced.level = ObservationLevel::Observed;
        assert!(matches!(
            Conclusion::from_decision_candidate(&forced),
            Err(DisagreementError::ConclusionInvalida("nivel_no_deducido"))
        ));

        let reflex = Conclusion::from_reflex_candidate(&reflex_timeout_candidate()).unwrap();
        assert_eq!(
            DisagreementRecord::new("tema", vec![reflex.clone()], 1_000),
            Err(DisagreementError::ConclusionesInsuficientes)
        );
        assert_eq!(
            DisagreementRecord::new("tema", vec![reflex.clone(), reflex], 1_000),
            Err(DisagreementError::SinConflicto)
        );

        assert!(matches!(
            VerifiedOutcome::new("x", "evidencia", "rev=1", BasisRef::evidence("no_registrada")),
            Err(DisagreementError::VerificacionInvalida(_))
        ));

        let mut register = DisagreementRegister::new();
        let id = register.register(base_record()).expect("registro válido");
        assert_eq!(
            register.register(base_record()),
            Err(DisagreementError::Duplicado)
        );
        assert_eq!(
            register.verify_with_calibration(
                "no_existe",
                verified_outcome("x"),
                ChannelKind::SystemOne,
                &ObservedValue::Bool(true),
                12_000,
            ),
            Err(DisagreementError::NoExiste)
        );
        assert_eq!(
            register.verify_with_calibration(
                &id,
                verified_outcome("x"),
                ChannelKind::Reflex,
                &ObservedValue::Label("operation_timeout:x".to_string()),
                12_000,
            ),
            Err(DisagreementError::SinCanalCalibrable)
        );
        let pending = register.get(&id).unwrap();
        assert!(!pending.is_verified());
        assert!(pending.effects.is_empty());
    }

    // BEG-151 (AC#3): hipótesis y deducción conviven como
    // lecciones deducidas sin tocar el estado verificado.
    #[test]
    fn lecciones_solo_como_deduced() {
        let mut register = DisagreementRegister::new();
        let id = register.register(base_record()).expect("registro válido");
        let hypothesis = register
            .learn_unverified(&id, LessonKind::Hypothesis, "posible ventana corta", 11_000)
            .unwrap();
        let deduction = register
            .learn_unverified(
                &id,
                LessonKind::Deduction,
                "si hubo timeout, completed no llegó correlacionado",
                11_500,
            )
            .unwrap();
        assert!(hypothesis.to_json().contains("\"tipo\":\"hipotesis\""));
        assert!(deduction.to_json().contains("\"tipo\":\"deduccion\""));
        for lesson in [&hypothesis, &deduction] {
            let json = lesson.to_json();
            assert!(json.contains("\"nivel\":\"deduced\""), "{json}");
            assert!(json.contains("\"verificado\":false"), "{json}");
            assert!(json.contains("\"permiso\":false"), "{json}");
        }
        let record = register.get(&id).unwrap();
        assert_eq!(record.lessons.len(), 2);
        assert!(!record.is_verified());
        assert!(record.effects.is_empty());
        assert_eq!(
            register.learn_unverified(&id, LessonKind::Hypothesis, "  ", 12_000),
            Err(DisagreementError::EmptyField("leccion_vacia"))
        );
    }
}
