//! Evaluación de intentos repetidos y agrupación por componente
//! (BEG-013): «tres clics pueden ser un gesto válido, una
//! operación lenta o un problema de feedback» y hace falta una
//! recomendación fundada, no una etiqueta automática.
//!
//! Modelo: este módulo consume **observaciones por intento**
//! ([`AttemptObservation`]) que la persona o el arnés construyen
//! desde el vocabulario de la casa, sin inventar otro:
//! - intención y paso: `journey` y `step_id` del caso UAT de
//!   BEG-008 ([`crate::uat::CaseDef`]/[`crate::uat::CaseStep`]);
//! - petición de ayuda: [`crate::uat::HelpKind`]
//!   (`assisted`/`delegated`), tal como la registra el recorrido;
//! - respuesta de la operación: clase de BEG-015
//!   ([`crate::correlation::DomainKind`]: `accepted` pendiente,
//!   `confirmed`, `rejected`) e identificador de operación cuando
//!   se observó; sin respuesta observada, `None`;
//! - correlación visual del inspector de BEG-012 (regla ganadora,
//!   `data-component`, `data-variant`): [`InspectionRef`].
//!
//! Agrupación (AC#1): los intentos se agrupan por
//! `(intención, paso)` conservando **cada repetición como un hecho
//! separado**, en el orden observado. La clasificación por defecto
//! de todo grupo es `repeticion_observada_causa_por_determinar`:
//! jamás se colapsan clics en «operación duplicada» por defecto ni
//! se emite veredicto alguno sin la comprobación pendiente.
//!
//! Hipótesis (AC#2): cada grupo compara espera (medida por
//! intento), respuesta observada y petición de ayuda, y emite las
//! cuatro hipótesis contrastables —gesto repetido previsto,
//! envío único pendiente, confirmaciones de negocio distintas y
//! feedback ausente— cada una con los hechos que la apoyan o la
//! contradicen, su interpretación y la **comprobación concreta**
//! que falta para decidir. Ninguna hipótesis se presenta como
//! conclusión: toda interpretación queda pendiente de su
//! comprobación, y la ausencia de respuesta nunca se convierte en
//! éxito ni en defecto por sí sola.
//!
//! Hallazgos compartidos (AC#3): la identidad de agrupación de un
//! intento con inspección es `(regla, componente confirmado,
//! variante)`. Dos pantallas con la misma regla y el mismo
//! componente confirmado comparten hallazgo conservando ambas
//! reproducciones; una variante distinta separa. Sin componente
//! confirmado no se fusiona nunca: cada intento queda en su
//! propio hallazgo. La persistencia y exportación de hallazgos
//! sigue siendo la de BEG-025 ([`crate::findings`]); aquí solo se
//! deriva la clave compartida, determinista, que la alimenta.
//!
//! Puntuaciones: este módulo **no emite puntuaciones numéricas de
//! calidad**. Si la persona aporta un criterio externo explícito
//! ([`ExternalCriterion`]), se cita su fuente y su máximo de
//! espera declarado se compara como hecho; sin criterio externo
//! no hay nota (`puntuacion_calidad: null` siempre).
//!
//! Coste en recorridos largos (BEG-067): los intentos se leen de
//! forma incremental ([`read_attempts_streaming`], línea a línea,
//! comunicando la línea errónea con su número), las operaciones
//! confirmadas y las pantallas de hallazgo se deduplican con
//! conjuntos conservando el orden de primera aparición, y la
//! evaluación por valor ([`evaluate_attempts_owned`]) mueve los
//! intentos a sus grupos sin clonarlos. El informe observable no
//! cambia para datos equivalentes.
//!
//! Recuento reconstruible (BEG-089): cada grupo declara sus
//! intentos confirmados sobre el total («2 de 3») en hechos y en
//! texto, una espera ausente (`null`/`sin espera medida`) nunca
//! se lee como cero medido, y los errores semánticos de la vía
//! indexada citan la línea física original, cuenten o no las
//! líneas en blanco.
//!
//! Límites declarados: este módulo no certifica recorridos
//! humanos (como BEG-008) ni decide defectos; ordena hechos y
//! deja la decisión en la comprobación que falta por hipótesis.
//! Las esperas son las medidas que el observador aporta por
//! intento: ningún veredicto nace de un umbral propio, solo de la
//! estructura de hechos y, si existe, del máximo declarado en el
//! criterio externo citado.

#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::io::BufRead;

use crate::correlation::DomainKind;
use crate::evidence::json_string;
use crate::uat::{Attribution, HelpKind, OutcomeKind, UatRecord};

/// Clasificación por defecto de todo grupo: repetición observada
/// con causa por determinar. Nunca se sustituye por una etiqueta
/// de duplicado ni de defecto.
pub const DEFAULT_CLASSIFICATION: &str = "repeticion_observada_causa_por_determinar";

/// Correlación visual de un intento, tal como la produce el
/// inspector de BEG-012: regla ganadora que aplica al elemento y
/// observables `data-component`/`data-variant`/`data-theme`.
/// `component` confirmado es un valor no vacío; `None` significa
/// que el inspector no observó componente en el elemento.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InspectionRef {
    /// Identidad de la regla ganadora (selector y procedencia,
    /// tal como la nombra el inspector).
    pub rule: String,
    /// Componente observado (`data-component`), si lo hay.
    pub component: Option<String>,
    /// Variante observada (`data-variant`), si la hay.
    pub variant: Option<String>,
    /// Tema observado (`data-theme`), conservado como hecho; no
    /// forma parte de la clave de agrupación (AC#3 solo separa
    /// por variante).
    pub theme: Option<String>,
}

impl InspectionRef {
    /// El componente está confirmado si el inspector lo observó
    /// con un valor no vacío. Sin esta confirmación jamás se
    /// fusionan hallazgos.
    pub fn component_confirmed(&self) -> bool {
        matches!(&self.component, Some(c) if !c.trim().is_empty())
    }

    fn to_json(&self) -> String {
        let opt = |v: &Option<String>| match v {
            Some(s) => json_string(s),
            None => "null".to_string(),
        };
        format!(
            "{{\"rule\":{},\"component\":{},\"variant\":{},\"theme\":{},\"componente_confirmado\":{}}}",
            json_string(&self.rule),
            opt(&self.component),
            opt(&self.variant),
            opt(&self.theme),
            self.component_confirmed(),
        )
    }
}

/// Un intento observado: un clic, un envío, una pulsación. Es un
/// hecho separado e irreducible: agrupar jamás lo colapsa con
/// otros intentos.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttemptObservation {
    /// Identificador único del intento dentro de la evaluación;
    /// dos intentos con el mismo id se rechazan (nada se pierde
    /// en silencio fusionando hechos).
    pub id: String,
    /// Intención: `journey` del caso UAT (BEG-008).
    pub intention: String,
    /// Paso del caso (`step_id` de BEG-008).
    pub step_id: String,
    /// Pantalla donde se observó el intento.
    pub screen: String,
    /// Espera medida en ms desde este intento hasta la respuesta
    /// observada, o hasta el siguiente intento/observación si no
    /// hubo respuesta. `None` si no se midió espera.
    pub observed_wait_ms: Option<u64>,
    /// Respuesta de la operación (BEG-015): `accepted` (admisión
    /// pendiente), `confirmed` o `rejected`; `None` si no se
    /// observó respuesta alguna tras el intento.
    pub response: Option<DomainKind>,
    /// Identificador de la operación de negocio, si se observó.
    pub operation: Option<String>,
    /// Petición de ayuda asociada al intento (BEG-008), si la hubo.
    pub help: Option<HelpKind>,
    /// Referencia de reproducción del intento (pasos hasta él en
    /// su pantalla), conservada tal cual en su grupo y hallazgo.
    pub reproduction: String,
    /// Correlación del inspector (BEG-012), si se inspeccionó el
    /// elemento del intento.
    pub inspection: Option<InspectionRef>,
}

impl AttemptObservation {
    /// Construye la observación de un intento desde un registro
    /// UAT ya acreditado (BEG-008): la intención es el `journey`
    /// del caso, el paso y la atribución salen del registro (la
    /// petición de ayuda se deriva de la atribución: paso asistido
    /// o delegado implica ayuda pedida antes de acreditarlo), y el
    /// resultado del paso mapea al vocabulario de BEG-015 (sin
    /// identificador de operación: el registro UAT no lo trae).
    pub fn from_uat_record(
        record: &UatRecord,
        intention: &str,
        screen: &str,
        observed_wait_ms: Option<u64>,
        reproduction: &str,
    ) -> Self {
        let response = match record.outcome {
            OutcomeKind::Success => Some(DomainKind::Confirmed),
            OutcomeKind::Failure => Some(DomainKind::Rejected),
            OutcomeKind::NoEvidence => None,
        };
        let help = match record.attribution {
            Attribution::Autonomous => None,
            Attribution::Assisted => Some(HelpKind::Assisted),
            Attribution::Delegated => Some(HelpKind::Delegated),
            // Origen incierto (BEG-041): no consta ayuda alguna.
            Attribution::Uncertain => None,
        };
        AttemptObservation {
            id: format!("{}:{}", intention, record.step_id),
            intention: intention.to_string(),
            step_id: record.step_id.to_string(),
            screen: screen.to_string(),
            observed_wait_ms,
            response,
            operation: None,
            help,
            reproduction: reproduction.to_string(),
            inspection: None,
        }
    }

    fn to_json(&self) -> String {
        let wait = match self.observed_wait_ms {
            Some(ms) => ms.to_string(),
            None => "null".to_string(),
        };
        let opt_str = |v: &Option<String>| match v {
            Some(s) => json_string(s),
            None => "null".to_string(),
        };
        let response = match self.response {
            Some(kind) => json_string(kind.as_str()),
            None => "null".to_string(),
        };
        let help = match self.help {
            Some(kind) => json_string(kind.as_str()),
            None => "null".to_string(),
        };
        let inspection = match &self.inspection {
            Some(ins) => ins.to_json(),
            None => "null".to_string(),
        };
        format!(
            "{{\"id\":{},\"intencion\":{},\"paso\":{},\"pantalla\":{},\"espera_observada_ms\":{},\"respuesta\":{},\"operacion\":{},\"ayuda\":{},\"reproduccion\":{},\"inspeccion\":{}}}",
            json_string(&self.id),
            json_string(&self.intention),
            json_string(&self.step_id),
            json_string(&self.screen),
            wait,
            response,
            opt_str(&self.operation),
            help,
            json_string(&self.reproduction),
            inspection,
        )
    }
}

/// Criterio externo explícito aportado por la persona: es la
/// única fuente legítima de umbrales o notas. Este módulo lo
/// cita tal cual; sin criterio externo no hay puntuación.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalCriterion {
    /// Fuente citada (documento, guía o norma de la persona que
    /// aporta el criterio). No vacía.
    pub source: String,
    /// Espera máxima declarada en ms, si el criterio la declara.
    /// Se compara como hecho; superarla no es un defecto por sí
    /// sola (sigue haciendo falta su comprobación).
    pub max_wait_ms: Option<u64>,
}

/// Por qué no se pudo evaluar: una observación inválida o
/// duplicada. Nada se descarta en silencio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepetitionError {
    /// La evaluación tiene cero intentos.
    Empty,
    /// Un campo obligatorio vacío o un id repetido.
    InvalidObservation(String),
    /// Criterio externo sin fuente citada.
    InvalidCriterion,
}

impl RepetitionError {
    pub fn as_str(&self) -> &'static str {
        match self {
            RepetitionError::Empty => "sin_intentos",
            RepetitionError::InvalidObservation(_) => "observacion_invalida",
            RepetitionError::InvalidCriterion => "criterio_sin_fuente",
        }
    }
}

/// Error de la lectura incremental de intentos (BEG-067): nombra
/// la línea física (1-based, contando las líneas en blanco) que
/// falló y el motivo, para comunicarlo sin abortar en silencio
/// ni tragarse la línea errónea.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttemptReadError {
    /// Línea física donde falló la lectura o el análisis.
    pub line: usize,
    /// Motivo: causa que devuelve el analizador de la línea o el
    /// error de lectura subyacente.
    pub reason: String,
}

/// Lee intentos de forma incremental, línea a línea, desde un
/// lector con búfer (BEG-067): nunca carga el recorrido completo
/// en memoria como texto; solo retiene los intentos ya analizados
/// (que el informe necesita conservar por separado). Las líneas
/// en blanco se saltan pero cuentan para la numeración. Ante una
/// línea errónea o un error de lectura devuelve
/// [`AttemptReadError`] con su número de línea; nada parcial se
/// presenta como evaluación válida.
pub fn read_attempts_streaming<R, F>(
    reader: R,
    parse_line: F,
) -> Result<Vec<AttemptObservation>, AttemptReadError>
where
    R: BufRead,
    F: FnMut(&str) -> Result<AttemptObservation, String>,
{
    Ok(read_attempts_streaming_with_lines(reader, parse_line)?
        .into_iter()
        .map(|(_, attempt)| attempt)
        .collect())
}

/// Como [`read_attempts_streaming`] pero conservando, junto a
/// cada intento, su línea física original (1-based, contando
/// las líneas en blanco) (BEG-089): permite que un error
/// semántico posterior a la lectura —un id repetido, un campo
/// vacío— cite la línea del fichero de entrada y no solo la
/// posición en la lista ya filtrada.
pub fn read_attempts_streaming_with_lines<R, F>(
    reader: R,
    mut parse_line: F,
) -> Result<Vec<(usize, AttemptObservation)>, AttemptReadError>
where
    R: BufRead,
    F: FnMut(&str) -> Result<AttemptObservation, String>,
{
    let mut attempts = Vec::new();
    for (index, line) in reader.lines().enumerate() {
        let line_number = index + 1;
        let line = line.map_err(|e| AttemptReadError {
            line: line_number,
            reason: format!("error_de_lectura:{e}"),
        })?;
        if line.trim().is_empty() {
            continue;
        }
        match parse_line(&line) {
            Ok(attempt) => attempts.push((line_number, attempt)),
            Err(reason) => {
                return Err(AttemptReadError {
                    line: line_number,
                    reason,
                });
            }
        }
    }
    Ok(attempts)
}

fn validate(attempts: &[AttemptObservation]) -> Result<(), RepetitionError> {
    validate_with_lines(attempts, None)
}

/// Como la validación ordinaria, pero si se conocen las líneas
/// físicas de cada intento (BEG-089) el motivo cita además la
/// línea original del intento erróneo —la segunda aparición en
/// un id repetido—, contando también las líneas en blanco del
/// origen. Sin líneas conocidas el motivo no cambia.
fn validate_with_lines(
    attempts: &[AttemptObservation],
    lines: Option<&[usize]>,
) -> Result<(), RepetitionError> {
    if attempts.is_empty() {
        return Err(RepetitionError::Empty);
    }
    let at_line = |base: String, index: usize| match lines.and_then(|l| l.get(index)) {
        Some(n) => format!("{base} (línea física {n})"),
        None => base,
    };
    let mut seen: HashSet<&str> = HashSet::new();
    for (index, a) in attempts.iter().enumerate() {
        for (field, value) in [
            ("id", a.id.as_str()),
            ("intention", a.intention.as_str()),
            ("step_id", a.step_id.as_str()),
            ("screen", a.screen.as_str()),
            ("reproduction", a.reproduction.as_str()),
        ] {
            if value.trim().is_empty() {
                return Err(RepetitionError::InvalidObservation(at_line(
                    format!("campo_{field}_vacio_en_{}", a.id),
                    index,
                )));
            }
        }
        if !seen.insert(a.id.as_str()) {
            return Err(RepetitionError::InvalidObservation(at_line(
                format!("id_duplicado_{}", a.id),
                index,
            )));
        }
        if let Some(ins) = &a.inspection {
            if ins.rule.trim().is_empty() {
                return Err(RepetitionError::InvalidObservation(at_line(
                    format!("regla_vacia_en_{}", a.id),
                    index,
                )));
            }
        }
    }
    Ok(())
}

/// Hipótesis contrastable sobre la causa de la repetición. Son las
/// cuatro preguntas que AC#2 exige comparar; ninguna se emite
/// como conclusión sin su comprobación pendiente.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HypothesisKind {
    /// La especificación prevé el gesto repetido (p. ej. doble
    /// clic para abrir): las repeticiones son el gesto válido.
    IntendedGesture,
    /// Un único envío quedó pendiente (aceptado sin terminar o
    /// sin respuesta observada): la espera explica el caso.
    SingleSubmitPending,
    /// Cada intento produjo una confirmación de negocio
    /// distinta: no hay duplicados, hay trabajos diferentes.
    DistinctBusinessConfirmations,
    /// No hubo feedback visible entre intento e intento: la
    /// repetición responde a no ver resultado.
    MissingFeedback,
}

impl HypothesisKind {
    pub fn as_str(self) -> &'static str {
        match self {
            HypothesisKind::IntendedGesture => "gesto_repetido_previsto",
            HypothesisKind::SingleSubmitPending => "envio_unico_pendiente",
            HypothesisKind::DistinctBusinessConfirmations => "confirmaciones_de_negocio_distintas",
            HypothesisKind::MissingFeedback => "feedback_ausente",
        }
    }
}

/// Relación de una hipótesis con los hechos observados: apoyada
/// por ellos, contradecida por ellos o indeterminada con los
/// hechos disponibles. Nunca es un veredicto definitivo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HypothesisStance {
    SupportedByFacts,
    ContradictedByFacts,
    UndeterminedByFacts,
}

impl HypothesisStance {
    pub fn as_str(self) -> &'static str {
        match self {
            HypothesisStance::SupportedByFacts => "apoyada_por_los_hechos",
            HypothesisStance::ContradictedByFacts => "contradicha_por_los_hechos",
            HypothesisStance::UndeterminedByFacts => "indeterminada_con_los_hechos",
        }
    }
}

/// Una hipótesis evaluada para un grupo: hechos concretos que la
/// apoyan o contradicen, interpretación y la comprobación
/// ejecutable que falta para decidir.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HypothesisAssessment {
    pub kind: HypothesisKind,
    pub stance: HypothesisStance,
    pub supporting_facts: Vec<String>,
    pub contradicting_facts: Vec<String>,
    pub interpretation: String,
    pub missing_check: String,
}

impl HypothesisAssessment {
    fn to_json(&self) -> String {
        let strings = |values: &[String]| {
            let parts: Vec<String> = values.iter().map(|v| json_string(v)).collect();
            format!("[{}]", parts.join(","))
        };
        format!(
            "{{\"hipotesis\":{},\"relacion_con_los_hechos\":{},\"hechos_que_la_apoyan\":{},\"hechos_que_la_contradicen\":{},\"interpretacion\":{},\"comprobacion_que_falta\":{}}}",
            json_string(self.kind.as_str()),
            json_string(self.stance.as_str()),
            strings(&self.supporting_facts),
            strings(&self.contradicting_facts),
            json_string(&self.interpretation),
            json_string(&self.missing_check),
        )
    }
}

/// Hechos comparados de un grupo (AC#2): esperas, respuestas y
/// peticiones de ayuda, cada intento conservado por separado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupFacts {
    /// Total de intentos del grupo (BEG-089): el denominador del
    /// recuento «confirmados de total».
    pub total_attempts: usize,
    /// Intentos con respuesta `confirmed` (BEG-089): el
    /// numerador del recuento «confirmados de total». Cuenta
    /// intentos, no operaciones distintas: dos confirmaciones
    /// de la misma operación suman dos.
    pub confirmed_attempts: usize,
    /// Secuencia de esperas observadas por intento, en orden.
    pub waits_ms: Vec<Option<u64>>,
    /// Clase de respuesta por intento (`null` = sin respuesta).
    pub responses: Vec<Option<String>>,
    /// Ids de operación confirmados, distintos, en orden visto.
    pub confirmed_operations: Vec<String>,
    /// Intentos con confirmación sin identificador de operación.
    pub confirmations_without_operation: usize,
    /// Intentos sin respuesta observada.
    pub no_response_attempts: Vec<String>,
    /// Intentos aceptados aún pendientes (`accepted` BEG-015).
    pub accepted_attempts: Vec<String>,
    /// Secuencia de peticiones de ayuda por intento.
    pub help_sequence: Vec<Option<String>>,
}

impl GroupFacts {
    pub fn max_wait_ms(&self) -> Option<u64> {
        self.waits_ms.iter().flatten().copied().max()
    }

    fn to_json(&self) -> String {
        let opt_num = |v: &Option<u64>| match v {
            Some(n) => n.to_string(),
            None => "null".to_string(),
        };
        let waits: Vec<String> = self.waits_ms.iter().map(|w| opt_num(w)).collect();
        let opt_str = |v: &Option<String>| match v {
            Some(s) => json_string(s),
            None => "null".to_string(),
        };
        let responses: Vec<String> = self.responses.iter().map(|r| opt_str(r)).collect();
        let helps: Vec<String> = self.help_sequence.iter().map(|h| opt_str(h)).collect();
        let strings = |values: &[String]| {
            let parts: Vec<String> = values.iter().map(|v| json_string(v)).collect();
            format!("[{}]", parts.join(","))
        };
        let max_wait = match self.max_wait_ms() {
            Some(n) => n.to_string(),
            None => "null".to_string(),
        };
        format!(
            "{{\"intentos_total\":{},\"intentos_confirmados\":{},\"esperas_ms\":[{}],\"espera_maxima_ms\":{},\"respuestas\":[{}],\"operaciones_confirmadas_distintas\":{},\"confirmaciones_sin_operacion\":{},\"intentos_sin_respuesta\":{},\"intentos_aceptados_pendientes\":{},\"secuencia_de_ayuda\":[{}]}}",
            self.total_attempts,
            self.confirmed_attempts,
            waits.join(","),
            max_wait,
            responses.join(","),
            strings(&self.confirmed_operations),
            self.confirmations_without_operation,
            strings(&self.no_response_attempts),
            strings(&self.accepted_attempts),
            helps.join(","),
        )
    }
}

/// Un grupo de repeticiones por `(intención, paso)`: conserva
/// cada intento por separado y la evaluación de las cuatro
/// hipótesis. Su clasificación es siempre
/// [`DEFAULT_CLASSIFICATION`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepetitionGroup {
    pub intention: String,
    pub step_id: String,
    pub attempts: Vec<AttemptObservation>,
    pub facts: GroupFacts,
    pub classification: &'static str,
    pub hypotheses: Vec<HypothesisAssessment>,
}

impl RepetitionGroup {
    pub fn hypothesis(&self, kind: HypothesisKind) -> Option<&HypothesisAssessment> {
        self.hypotheses.iter().find(|h| h.kind == kind)
    }

    fn to_json(&self) -> String {
        // BEG-067: se escribe directo en el búfer de salida, sin
        // recoger cada intento/hipótesis como String intermedio
        // para volver a unirlos (otra copia completa del grupo).
        let mut out = format!(
            "{{\"intencion\":{},\"paso\":{},\"clasificacion\":{},\"intentos\":[",
            json_string(&self.intention),
            json_string(&self.step_id),
            json_string(self.classification),
        );
        for (i, attempt) in self.attempts.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&attempt.to_json());
        }
        out.push_str("],\"hechos\":");
        out.push_str(&self.facts.to_json());
        out.push_str(",\"hipotesis\":[");
        for (i, hypothesis) in self.hypotheses.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&hypothesis.to_json());
        }
        out.push_str("]}");
        out
    }
}

/// Clave de agrupación de hallazgo (AC#3): identidad determinista
/// `(regla, componente confirmado, variante)` que alimenta un
/// único hallazgo de BEG-025. Sin componente confirmado la clave
/// es única por intento y jamás fusiona.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FindingKey {
    /// Misma regla + mismo componente confirmado + misma variante:
    /// mismo hallazgo en todas las pantallas que la comparten.
    Shared {
        rule: String,
        component: String,
        variant: Option<String>,
    },
    /// Sin componente confirmado: hallazgo propio por intento.
    Unshared { attempt_id: String },
}

impl FindingKey {
    pub fn as_str(&self) -> String {
        match self {
            FindingKey::Shared {
                rule,
                component,
                variant,
            } => format!(
                "regla:{}|componente:{}|variante:{}",
                rule,
                component,
                variant.as_deref().unwrap_or("")
            ),
            FindingKey::Unshared { attempt_id } => format!("sin_fusionar:{attempt_id}"),
        }
    }

    /// Deriva la clave de un intento desde su inspección.
    pub fn from_attempt(attempt: &AttemptObservation) -> Self {
        match &attempt.inspection {
            Some(ins) if ins.component_confirmed() => FindingKey::Shared {
                rule: ins.rule.clone(),
                component: ins.component.clone().unwrap_or_default(),
                variant: ins.variant.clone(),
            },
            _ => FindingKey::Unshared {
                attempt_id: attempt.id.clone(),
            },
        }
    }
}

/// Un hallazgo compartido (o propio sin fusionar) con las
/// reproducciones de cada intento conservadas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindingCluster {
    pub key: FindingKey,
    pub shared: bool,
    pub attempt_ids: Vec<String>,
    pub reproductions: Vec<String>,
    pub screens: Vec<String>,
}

impl FindingCluster {
    fn to_json(&self) -> String {
        let strings = |values: &[String]| {
            let parts: Vec<String> = values.iter().map(|v| json_string(v)).collect();
            format!("[{}]", parts.join(","))
        };
        format!(
            "{{\"clave\":{},\"compartido\":{},\"intentos\":{},\"reproducciones\":{},\"pantallas\":{}}}",
            json_string(&self.key.as_str()),
            self.shared,
            strings(&self.attempt_ids),
            strings(&self.reproductions),
            strings(&self.screens),
        )
    }
}

/// Informe de evaluación: grupos por `(intención, paso)`,
/// hallazgos agrupados y el criterio externo citado si lo hay.
/// Sin puntuaciones numéricas de calidad en ningún caso.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvaluationReport {
    pub groups: Vec<RepetitionGroup>,
    pub findings: Vec<FindingCluster>,
    /// Criterio externo citado verbatim (fuente), si la persona
    /// aportó uno. Solo entonces se cita un umbral.
    pub external_criterion: Option<ExternalCriterion>,
}

impl EvaluationReport {
    pub fn group(&self, intention: &str, step_id: &str) -> Option<&RepetitionGroup> {
        self.groups
            .iter()
            .find(|g| g.intention == intention && g.step_id == step_id)
    }

    /// Puntuación de calidad: este módulo no la emite jamás. El
    /// campo existe para declarar su ausencia de forma explícita.
    pub fn quality_score(&self) -> Option<f64> {
        None
    }

    pub fn to_json(&self) -> String {
        // BEG-067: escritura directa en el búfer final, sin recoger
        // cada grupo/hallazgo como String para volver a unirlos
        // (esa unión era otra copia completa del informe).
        let criterion = match &self.external_criterion {
            Some(c) => {
                let max_wait = match c.max_wait_ms {
                    Some(n) => n.to_string(),
                    None => "null".to_string(),
                };
                format!(
                    "{{\"fuente\":{},\"espera_maxima_declarada_ms\":{}}}",
                    json_string(&c.source),
                    max_wait
                )
            }
            None => "null".to_string(),
        };
        let mut out = format!(
            "{{\"clasificacion_por_defecto\":{},\"puntuacion_calidad\":null,\"criterio_externo\":{},\"grupos\":[",
            json_string(DEFAULT_CLASSIFICATION),
            criterion,
        );
        for (i, group) in self.groups.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&group.to_json());
        }
        out.push_str("],\"hallazgos\":[");
        for (i, finding) in self.findings.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&finding.to_json());
        }
        out.push_str("]}");
        out
    }
}

fn group_facts(attempts: &[AttemptObservation]) -> GroupFacts {
    // Deduplicación de operaciones confirmadas con conjunto
    // (BEG-067): búsqueda en O(1) por intento, sin barrer la lista
    // en cada confirmación; el vector conserva el orden observable
    // de primera aparición, igual que la búsqueda lineal anterior.
    let mut confirmed_operations: Vec<String> = Vec::new();
    let mut seen_operations: HashSet<&str> = HashSet::new();
    let mut confirmations_without_operation = 0usize;
    // BEG-089: el recuento «confirmados de total» cuenta intentos
    // confirmados (con o sin id), no operaciones distintas.
    let mut confirmed_attempts = 0usize;
    let mut no_response_attempts = Vec::new();
    let mut accepted_attempts = Vec::new();
    for a in attempts {
        match a.response {
            Some(DomainKind::Confirmed) => {
                confirmed_attempts += 1;
                match &a.operation {
                    Some(op) => {
                        if seen_operations.insert(op.as_str()) {
                            confirmed_operations.push(op.clone());
                        }
                    }
                    None => confirmations_without_operation += 1,
                }
            }
            Some(DomainKind::Accepted) => accepted_attempts.push(a.id.clone()),
            Some(DomainKind::Rejected) => {}
            None => no_response_attempts.push(a.id.clone()),
        }
    }
    GroupFacts {
        total_attempts: attempts.len(),
        confirmed_attempts,
        waits_ms: attempts.iter().map(|a| a.observed_wait_ms).collect(),
        responses: attempts
            .iter()
            .map(|a| a.response.map(|k| k.as_str().to_string()))
            .collect(),
        confirmed_operations,
        confirmations_without_operation,
        no_response_attempts,
        accepted_attempts,
        help_sequence: attempts
            .iter()
            .map(|a| a.help.map(|h| h.as_str().to_string()))
            .collect(),
    }
}

fn criterion_note(criterion: Option<&ExternalCriterion>, facts: &GroupFacts) -> Option<String> {
    let criterion = criterion?;
    let max_declared = criterion.max_wait_ms?;
    match facts.max_wait_ms() {
        Some(max_wait) if max_wait > max_declared => Some(format!(
            "La espera máxima observada ({max_wait} ms) supera el máximo declarado en el criterio externo citado «{}» ({max_declared} ms); es un hecho comparado, no un defecto por sí solo.",
            criterion.source
        )),
        Some(max_wait) => Some(format!(
            "La espera máxima observada ({max_wait} ms) no supera el máximo declarado en el criterio externo citado «{}» ({max_declared} ms).",
            criterion.source
        )),
        None => Some(format!(
            "El criterio externo citado «{}» declara un máximo de {max_declared} ms, pero ningún intento trae espera medida que comparar.",
            criterion.source
        )),
    }
}

fn assess_group(
    intention: &str,
    step_id: &str,
    attempts: &[AttemptObservation],
    facts: &GroupFacts,
    criterion: Option<&ExternalCriterion>,
) -> Vec<HypothesisAssessment> {
    let n = attempts.len();
    // BEG-067: cada unión de ids se calcula una sola vez y se
    // reutiliza en todas las hipótesis; antes se concatenaba de
    // nuevo en cada formato (copias intermedias repetidas en
    // recorridos largos con un solo grupo).
    let ids: Vec<&str> = attempts.iter().map(|a| a.id.as_str()).collect();
    let ids_joined = ids.join(", ");
    let with_response: Vec<&str> = attempts
        .iter()
        .filter(|a| a.response.is_some())
        .map(|a| a.id.as_str())
        .collect();
    let with_response_joined = with_response.join(", ");
    let help_ids: Vec<&str> = attempts
        .iter()
        .filter(|a| a.help.is_some())
        .map(|a| a.id.as_str())
        .collect();
    let help_joined = help_ids.join(", ");
    let mut criterion_facts: Vec<String> = Vec::new();
    if let Some(note) = criterion_note(criterion, facts) {
        criterion_facts.push(note);
    }

    // — Gesto repetido previsto —
    let (gesture_stance, mut gesture_support, mut gesture_against) = if n < 2 {
        (
            HypothesisStance::ContradictedByFacts,
            Vec::new(),
            vec![format!(
                "El grupo tiene un único intento ({}): no hay gesto repetido que explicar.",
                ids_joined
            )],
        )
    } else if !with_response.is_empty() {
        (
            HypothesisStance::SupportedByFacts,
            vec![format!(
                "{n} intentos en el paso «{step_id}» y respuesta observada entre intentos ({}): repetir con respuesta visible es compatible con un gesto previsto.",
                with_response_joined
            )],
            Vec::new(),
        )
    } else {
        (
            HypothesisStance::UndeterminedByFacts,
            vec![format!(
                "{n} intentos en el paso «{step_id}» sin ninguna respuesta observada entre ellos."
            )],
            Vec::new(),
        )
    };
    if !help_ids.is_empty() {
        gesture_support.push(format!(
            "Hubo petición de ayuda en los intentos {}: la persona pidió apoyo durante la repetición, hecho que debe leerse junto al gesto.",
            help_joined
        ));
    }
    gesture_support.extend(criterion_facts.clone());
    let gesture = HypothesisAssessment {
        kind: HypothesisKind::IntendedGesture,
        stance: gesture_stance,
        supporting_facts: gesture_support,
        contradicting_facts: gesture_against.drain(..).collect(),
        interpretation: format!(
            "En «{intention}» paso «{step_id}» hay {n} intento(s) conservado(s) por separado; si la especificación prevé el gesto repetido para este paso, las repeticiones no son operaciones duplicadas. Este módulo no lo afirma: falta la comprobación citada."
        ),
        missing_check: format!(
            "Preguntar a la persona responsable del paso «{step_id}» del caso «{intention}» si el gesto repetido está previsto en la especificación y verificar en el registro de operaciones que un gesto produce una sola operación por gesto (intentos: {}).",
            ids_joined
        ),
    };

    // — Envío único pendiente —
    let (pending_stance, mut pending_support, mut pending_against) = if n != 1 {
        (
            HypothesisStance::ContradictedByFacts,
            Vec::new(),
            vec![format!(
                "El grupo tiene {n} intentos ({}): un envío único pendiente no explica por sí solo las repeticiones, aunque puede combinarse con feedback ausente.",
                ids_joined
            )],
        )
    } else if !facts.accepted_attempts.is_empty() {
        (
            HypothesisStance::SupportedByFacts,
            vec![format!(
                "Único intento {} aceptado y aún pendiente (accepted, BEG-015): es el envío único pendiente en estado observable.",
                facts.accepted_attempts.join(", ")
            )],
            Vec::new(),
        )
    } else if !facts.no_response_attempts.is_empty() {
        // BEG-089: una espera ausente no se presenta como medida
        // (y menos como cero): el texto distingue «sin espera
        // medida» de «espera medida de N ms», igual que el JSON
        // distingue `null` de `0`.
        let wait_fact = match attempts[0].observed_wait_ms {
            Some(wait) => format!(
                "Único intento {} con espera medida de {wait} ms y sin respuesta observada: compatible con un envío pendiente o no llegado; la ausencia de respuesta no se convierte ni en éxito ni en defecto.",
                facts.no_response_attempts.join(", ")
            ),
            None => format!(
                "Único intento {} sin espera medida y sin respuesta observada: compatible con un envío pendiente o no llegado; la ausencia de respuesta no se convierte ni en éxito ni en defecto.",
                facts.no_response_attempts.join(", ")
            ),
        };
        (
            HypothesisStance::SupportedByFacts,
            vec![wait_fact],
            Vec::new(),
        )
    } else {
        (
            HypothesisStance::ContradictedByFacts,
            Vec::new(),
            vec![format!(
                "Único intento {} con respuesta terminada observada: no queda pendiente.",
                ids_joined
            )],
        )
    };
    pending_support.extend(criterion_facts.clone());
    let pending_op = attempts
        .iter()
        .find(|a| a.operation.is_some())
        .and_then(|a| a.operation.clone());
    let pending = HypothesisAssessment {
        kind: HypothesisKind::SingleSubmitPending,
        stance: pending_stance,
        supporting_facts: pending_support,
        contradicting_facts: pending_against.drain(..).collect(),
        interpretation: format!(
            "Distinguir este caso del doble clic previsto exige mirar el estado de la operación, no el número de clics: con un solo intento y sin terminación observada, la hipótesis es un envío aún pendiente."
        ),
        missing_check: match &pending_op {
            Some(op) => format!(
                "Consultar el estado de la operación «{op}» del intento {} en el correlador de BEG-015 o en el registro de negocio: si sigue en accepted sin confirmed/rejected, el envío continúa pendiente; registrar estado e instante.",
                ids_joined
            ),
            None => format!(
                "Buscar en el registro de negocio una operación aceptada para el intento {} dentro de la espera observada: si no existe, el envío no llegó o quedó sin respuesta; si existe, anotar su identificador y estado actual.",
                ids_joined
            ),
        },
    };

    // — Confirmaciones de negocio distintas —
    // BEG-089: toda rama abre con el recuento reconstruible
    // «confirmados de total» (p. ej. «2 de 3 intentos
    // confirmados»), para que la conclusión se lea desde el
    // recuento y no desde el número de operaciones distintas.
    let confirmed = facts.confirmed_attempts;
    let total = facts.total_attempts;
    let distinct = facts.confirmed_operations.len();
    let (distinct_stance, mut distinct_support, mut distinct_against) = if distinct >= 2 {
        (
            HypothesisStance::SupportedByFacts,
            vec![format!(
                "{confirmed} de {total} intentos confirmados: dos o más operaciones confirmadas distintas en el mismo paso ({}): cada intento quedó confirmado por separado.",
                facts.confirmed_operations.join(", ")
            )],
            Vec::new(),
        )
    } else if facts.confirmations_without_operation > 0 && distinct < 2 {
        (
            HypothesisStance::UndeterminedByFacts,
            Vec::new(),
            vec![format!(
                "{confirmed} de {total} intentos confirmados, con {} confirmación(es) sin identificador de operación: sin ids no se puede distinguir si son trabajos distintos o avisos de la misma operación.",
                facts.confirmations_without_operation
            )],
        )
    } else {
        (
            HypothesisStance::ContradictedByFacts,
            Vec::new(),
            vec![format!(
                "{confirmed} de {total} intentos confirmados: solo {distinct} operación(es) confirmada(s) distinta(s) en el grupo: no hay dos confirmaciones de negocio diferentes que comparar."
            )],
        )
    };
    distinct_support.extend(criterion_facts.clone());
    let distinct = HypothesisAssessment {
        kind: HypothesisKind::DistinctBusinessConfirmations,
        stance: distinct_stance,
        supporting_facts: distinct_support,
        contradicting_facts: distinct_against.drain(..).collect(),
        interpretation: format!(
            "Aunque los intentos compartan paso «{step_id}», dos confirmaciones con operación distinta no se fusionan como duplicado: son dos trabajos de negocio hasta que la comprobación diga lo contrario."
        ),
        missing_check: if facts.confirmed_operations.len() >= 2 {
            format!(
                "Cruzar en el registro de negocio las operaciones confirmadas ({}) y comprobar que cada una produjo un efecto de negocio distinto, no dos avisos de la misma operación.",
                facts.confirmed_operations.join(", ")
            )
        } else {
            format!(
                "Obtener el identificador de operación de cada confirmación del paso «{step_id}» (hoy: {confirmed} de {total} intentos confirmados, {} intento(s) confirmado(s) sin id) y repetir el cruce en el registro de negocio.",
                facts.confirmations_without_operation
            )
        },
    };

    // — Feedback ausente —
    let silent_before_next: Vec<&str> = attempts
        .iter()
        .enumerate()
        .filter(|(i, a)| {
            *i + 1 < n && (a.response.is_none() || a.response == Some(DomainKind::Accepted))
        })
        .map(|(_, a)| a.id.as_str())
        .collect();
    let silent_before_next_joined = silent_before_next.join(", ");
    let (feedback_stance, mut feedback_support, mut feedback_against) = if n < 2 {
        (
            HypothesisStance::UndeterminedByFacts,
            Vec::new(),
            Vec::new(),
        )
    } else if !silent_before_next.is_empty() {
        (
            HypothesisStance::SupportedByFacts,
            vec![format!(
                "Tras los intentos {} no se observó respuesta terminada antes del siguiente intento: la persona repitió sin ver resultado.",
                silent_before_next_joined
            )],
            Vec::new(),
        )
    } else {
        (
            HypothesisStance::ContradictedByFacts,
            Vec::new(),
            vec![format!(
                "Cada intento excepto quizá el último obtuvo respuesta observada ({}): repetir no se explica por ausencia de feedback.",
                with_response_joined
            )],
        )
    };
    if !help_ids.is_empty() {
        feedback_support.push(format!(
            "La petición de ayuda en los intentos {} acompaña a la repetición sin respuesta visible.",
            help_joined
        ));
    }
    feedback_support.extend(criterion_facts);
    let feedback = HypothesisAssessment {
        kind: HypothesisKind::MissingFeedback,
        stance: feedback_stance,
        supporting_facts: feedback_support,
        contradicting_facts: feedback_against.drain(..).collect(),
        interpretation: format!(
            "Si entre intento e intento no aparece respuesta visible en pantalla, la repetición es compatible con feedback ausente (operación lenta o indicador inexistente); distinguir ambas exige capturar la pantalla tras cada intento."
        ),
        missing_check: format!(
            "Repetir el paso «{step_id}» capturando pantalla y marcas de BEG-005 tras cada intento ({}) y comprobar si aparece un indicador visible de progreso o confirmación antes del siguiente intento; anotar el instante de cada intento y de cada cambio de pantalla.",
            ids_joined
        ),
    };

    vec![gesture, pending, distinct, feedback]
}

fn build_clusters(attempts: &[AttemptObservation]) -> Vec<FindingCluster> {
    // BEG-067: índice por clave en conjunto (sin rebuscar en un
    // mapa ordenado ni barrer las pantallas ya vistas en cada
    // intento) y clusters en el vector en orden de primera
    // aparición de su clave, igual que antes. Las pantallas de
    // cada cluster se deduplican con su propio conjunto y se
    // conservan en orden de primera aparición.
    let mut clusters: Vec<FindingCluster> = Vec::new();
    let mut index_by_key: HashMap<FindingKey, usize> = HashMap::new();
    let mut screens_seen: Vec<HashSet<String>> = Vec::new();
    for attempt in attempts {
        let key = FindingKey::from_attempt(attempt);
        let shared = matches!(key, FindingKey::Shared { .. });
        let index = match index_by_key.get(&key) {
            Some(&index) => index,
            None => {
                let index = clusters.len();
                index_by_key.insert(key.clone(), index);
                clusters.push(FindingCluster {
                    key,
                    shared,
                    attempt_ids: Vec::new(),
                    reproductions: Vec::new(),
                    screens: Vec::new(),
                });
                screens_seen.push(HashSet::new());
                index
            }
        };
        let cluster = &mut clusters[index];
        cluster.attempt_ids.push(attempt.id.clone());
        cluster.reproductions.push(attempt.reproduction.clone());
        if screens_seen[index].insert(attempt.screen.clone()) {
            cluster.screens.push(attempt.screen.clone());
        }
    }
    clusters
}

/// Evalúa los intentos observados: agrupa por `(intención, paso)`
/// sin colapsar ningún intento, compara espera/respuesta/ayuda,
/// emite las cuatro hipótesis por grupo con su comprobación
/// pendiente y agrupa hallazgos por regla+componente confirmado
/// (AC#1, AC#2, AC#3). Sin criterio externo no hay puntuación.
pub fn evaluate_attempts(
    attempts: &[AttemptObservation],
    criterion: Option<&ExternalCriterion>,
) -> Result<EvaluationReport, RepetitionError> {
    validate(attempts)?;
    check_criterion(criterion)?;
    // BEG-067: se agrupa por índices (claves prestadas, sin clonar
    // cada intento al agrupar) y cada intento se clona una sola
    // vez, al construir su grupo. Antes había una copia completa
    // intermedia al agrupar y otra al montar el grupo.
    let mut group_order: Vec<(String, String)> = Vec::new();
    let mut group_index: HashMap<(&str, &str), usize> = HashMap::new();
    let mut members_by_group: Vec<Vec<usize>> = Vec::new();
    for (index, attempt) in attempts.iter().enumerate() {
        let key = (attempt.intention.as_str(), attempt.step_id.as_str());
        let group = match group_index.get(&key) {
            Some(&group) => group,
            None => {
                let group = group_order.len();
                group_index.insert(key, group);
                group_order.push((attempt.intention.clone(), attempt.step_id.clone()));
                members_by_group.push(Vec::new());
                group
            }
        };
        members_by_group[group].push(index);
    }
    let mut groups = Vec::with_capacity(group_order.len());
    for (key, members) in group_order.iter().zip(&members_by_group) {
        let owned: Vec<AttemptObservation> = members.iter().map(|&i| attempts[i].clone()).collect();
        groups.push(build_group(key, owned, criterion));
    }
    Ok(EvaluationReport {
        groups,
        findings: build_clusters(attempts),
        external_criterion: criterion.cloned(),
    })
}

/// Como [`evaluate_attempts`] pero tomando los intentos por
/// valor (BEG-067): los intentos se mueven a sus grupos sin
/// clonarlos, para recorridos largos leídos en flujo. Produce
/// exactamente el mismo informe que la vía prestada.
pub fn evaluate_attempts_owned(
    attempts: Vec<AttemptObservation>,
    criterion: Option<&ExternalCriterion>,
) -> Result<EvaluationReport, RepetitionError> {
    validate(&attempts)?;
    check_criterion(criterion)?;
    evaluate_owned_validated(attempts, criterion)
}

/// Como [`evaluate_attempts_owned`] pero con las líneas físicas
/// de cada intento ([`read_attempts_streaming_with_lines`],
/// BEG-089): un error semántico cita la línea original del
/// intento —contando también las líneas en blanco del origen—
/// en vez de perderse tras el filtrado de líneas vacías. Produce
/// exactamente el mismo informe que la vía ordinaria cuando los
/// datos son válidos.
pub fn evaluate_attempts_owned_with_lines(
    attempts: Vec<AttemptObservation>,
    lines: &[usize],
    criterion: Option<&ExternalCriterion>,
) -> Result<EvaluationReport, RepetitionError> {
    validate_with_lines(&attempts, Some(lines))?;
    check_criterion(criterion)?;
    evaluate_owned_validated(attempts, criterion)
}

fn evaluate_owned_validated(
    attempts: Vec<AttemptObservation>,
    criterion: Option<&ExternalCriterion>,
) -> Result<EvaluationReport, RepetitionError> {
    let findings = build_clusters(&attempts);
    // Primera pasada prestada: asigna cada intento a su grupo
    // (índice de grupo) sin mover nada todavía.
    let mut group_order: Vec<(String, String)> = Vec::new();
    let mut group_index: HashMap<(&str, &str), usize> = HashMap::new();
    let mut assignment: Vec<usize> = Vec::with_capacity(attempts.len());
    for attempt in &attempts {
        let key = (attempt.intention.as_str(), attempt.step_id.as_str());
        let group = match group_index.get(&key) {
            Some(&group) => group,
            None => {
                let group = group_order.len();
                group_index.insert(key, group);
                group_order.push((attempt.intention.clone(), attempt.step_id.clone()));
                group
            }
        };
        assignment.push(group);
    }
    // Segunda pasada por valor: cada intento se mueve a su grupo.
    let mut grouped: Vec<Vec<AttemptObservation>> = vec![Vec::new(); group_order.len()];
    for (attempt, &group) in attempts.into_iter().zip(&assignment) {
        grouped[group].push(attempt);
    }
    let groups = group_order
        .iter()
        .zip(grouped)
        .map(|(key, members)| build_group(key, members, criterion))
        .collect();
    Ok(EvaluationReport {
        groups,
        findings,
        external_criterion: criterion.cloned(),
    })
}

fn check_criterion(criterion: Option<&ExternalCriterion>) -> Result<(), RepetitionError> {
    if let Some(criterion) = criterion {
        if criterion.source.trim().is_empty() {
            return Err(RepetitionError::InvalidCriterion);
        }
    }
    Ok(())
}

fn build_group(
    key: &(String, String),
    members: Vec<AttemptObservation>,
    criterion: Option<&ExternalCriterion>,
) -> RepetitionGroup {
    let facts = group_facts(&members);
    let hypotheses = assess_group(&key.0, &key.1, &members, &facts, criterion);
    RepetitionGroup {
        intention: key.0.clone(),
        step_id: key.1.clone(),
        attempts: members,
        facts,
        classification: DEFAULT_CLASSIFICATION,
        hypotheses,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uat::{Channel, EvidenceKind};

    fn attempt(
        id: &str,
        intention: &str,
        step_id: &str,
        screen: &str,
        wait_ms: Option<u64>,
        response: Option<DomainKind>,
        operation: Option<&str>,
    ) -> AttemptObservation {
        AttemptObservation {
            id: id.to_string(),
            intention: intention.to_string(),
            step_id: step_id.to_string(),
            screen: screen.to_string(),
            observed_wait_ms: wait_ms,
            response,
            operation: operation.map(|o| o.to_string()),
            help: None,
            reproduction: format!("repro-{id}"),
            inspection: None,
        }
    }

    fn with_inspection(
        mut attempt: AttemptObservation,
        rule: &str,
        component: Option<&str>,
        variant: Option<&str>,
    ) -> AttemptObservation {
        attempt.inspection = Some(InspectionRef {
            rule: rule.to_string(),
            component: component.map(|c| c.to_string()),
            variant: variant.map(|v| v.to_string()),
            theme: Some("claro".to_string()),
        });
        attempt
    }

    /// Adverso 1 (DoD): doble clic previsto — tres clics rápidos
    /// con respuesta observada NO se marcan como operación
    /// duplicada; quedan como repetición por determinar con la
    /// hipótesis de gesto apoyada y su comprobación pendiente.
    #[test]
    fn intended_double_click_is_never_marked_duplicate() {
        let attempts = vec![
            attempt(
                "c1",
                "abrir-item",
                "confirmar-apertura",
                "lista",
                Some(120),
                Some(DomainKind::Confirmed),
                Some("op-1"),
            ),
            attempt(
                "c2",
                "abrir-item",
                "confirmar-apertura",
                "lista",
                Some(110),
                Some(DomainKind::Confirmed),
                Some("op-1"),
            ),
            attempt(
                "c3",
                "abrir-item",
                "confirmar-apertura",
                "ficha",
                Some(300),
                Some(DomainKind::Confirmed),
                Some("op-1"),
            ),
        ];
        let report = evaluate_attempts(&attempts, None).unwrap();
        assert_eq!(report.groups.len(), 1);
        let group = report.group("abrir-item", "confirmar-apertura").unwrap();
        assert_eq!(group.attempts.len(), 3, "cada clic es un hecho separado");
        assert_eq!(group.classification, DEFAULT_CLASSIFICATION);
        let json = report.to_json();
        assert!(
            !json.contains("operacion_duplicada"),
            "sin veredicto de duplicado: {json}"
        );
        assert!(!json.contains("\"duplicado\""), "{json}");
        let gesture = group.hypothesis(HypothesisKind::IntendedGesture).unwrap();
        assert_eq!(gesture.stance, HypothesisStance::SupportedByFacts);
        assert!(
            gesture.missing_check.contains("confirmar-apertura"),
            "{}",
            gesture.missing_check
        );
        assert!(
            gesture.missing_check.contains("especificación"),
            "{}",
            gesture.missing_check
        );
        assert_eq!(group.hypotheses.len(), 4, "las cuatro hipótesis de AC#2");
        for h in &group.hypotheses {
            assert!(
                !h.missing_check.trim().is_empty(),
                "toda hipótesis trae su comprobación"
            );
            assert!(!h.interpretation.trim().is_empty());
        }
    }

    /// Adverso 2 (DoD): envío único pendiente — un solo intento
    /// con espera larga y sin respuesta se distingue del doble
    /// clic (grupo de 1) y la ausencia de respuesta no se
    /// convierte en éxito ni en defecto.
    #[test]
    fn single_pending_submit_is_distinguished_from_double_click() {
        let attempts = vec![
            attempt(
                "s1",
                "guardar",
                "confirmar-guardado",
                "editor",
                Some(30_000),
                None,
                None,
            ),
            attempt(
                "d1",
                "abrir-item",
                "confirmar-apertura",
                "lista",
                Some(100),
                Some(DomainKind::Confirmed),
                Some("op-9"),
            ),
            attempt(
                "d2",
                "abrir-item",
                "confirmar-apertura",
                "lista",
                Some(100),
                Some(DomainKind::Confirmed),
                Some("op-9"),
            ),
        ];
        let report = evaluate_attempts(&attempts, None).unwrap();
        assert_eq!(
            report.groups.len(),
            2,
            "intenciones/pasos distintos no se mezclan"
        );
        let single = report.group("guardar", "confirmar-guardado").unwrap();
        assert_eq!(single.attempts.len(), 1);
        assert_eq!(single.facts.no_response_attempts, vec!["s1".to_string()]);
        assert_eq!(single.facts.max_wait_ms(), Some(30_000));
        let pending = single
            .hypothesis(HypothesisKind::SingleSubmitPending)
            .unwrap();
        assert_eq!(pending.stance, HypothesisStance::SupportedByFacts);
        assert!(
            pending.missing_check.contains("s1"),
            "{}",
            pending.missing_check
        );
        assert!(
            pending
                .supporting_facts
                .iter()
                .any(|f| f.contains("no se convierte")),
            "{:?}",
            pending.supporting_facts
        );
        let gesture = single.hypothesis(HypothesisKind::IntendedGesture).unwrap();
        assert_eq!(gesture.stance, HypothesisStance::ContradictedByFacts);
        let defects = single
            .hypotheses
            .iter()
            .chain(report.groups[1].hypotheses.iter())
            .filter(|h| h.interpretation.contains("es un defecto"))
            .count();
        assert_eq!(
            defects, 0,
            "ninguna hipótesis declara defecto sin comprobación"
        );
        assert_eq!(single.classification, DEFAULT_CLASSIFICATION);
    }

    /// Adverso 3 (DoD): dos confirmaciones de negocio diferentes
    /// en el mismo paso NO se fusionan como duplicado; quedan
    /// como dos operaciones distintas con su cruce pendiente.
    #[test]
    fn distinct_business_confirmations_are_not_merged() {
        let mut a = attempt(
            "b1",
            "pagar",
            "confirmar-pago",
            "caja",
            Some(800),
            Some(DomainKind::Confirmed),
            Some("pago-1"),
        );
        a.help = Some(HelpKind::Assisted);
        let mut b = attempt(
            "b2",
            "pagar",
            "confirmar-pago",
            "caja",
            Some(900),
            Some(DomainKind::Confirmed),
            Some("pago-2"),
        );
        b.help = Some(HelpKind::Delegated);
        let report = evaluate_attempts(&[a, b], None).unwrap();
        let group = report.group("pagar", "confirmar-pago").unwrap();
        assert_eq!(group.attempts.len(), 2, "mismo paso, hechos separados");
        assert_eq!(
            group.facts.confirmed_operations,
            vec!["pago-1".to_string(), "pago-2".to_string()]
        );
        assert_eq!(
            group.facts.help_sequence,
            vec![Some("assisted".to_string()), Some("delegated".to_string())],
            "AC#2 compara también la petición de ayuda"
        );
        let distinct = group
            .hypothesis(HypothesisKind::DistinctBusinessConfirmations)
            .unwrap();
        assert_eq!(distinct.stance, HypothesisStance::SupportedByFacts);
        assert!(
            distinct.missing_check.contains("pago-1"),
            "{}",
            distinct.missing_check
        );
        assert!(
            distinct.missing_check.contains("pago-2"),
            "{}",
            distinct.missing_check
        );
        assert_eq!(group.classification, DEFAULT_CLASSIFICATION);
        let json = report.to_json();
        assert!(json.contains("operaciones_confirmadas_distintas"), "{json}");
    }

    /// Adverso 4 (AC#3): misma regla + mismo componente confirmado
    /// en dos pantallas distintas comparten hallazgo y conservan
    /// ambas reproducciones.
    #[test]
    fn same_rule_and_confirmed_component_share_finding_across_screens() {
        let a = with_inspection(
            attempt(
                "p1",
                "guardar",
                "confirmar-guardado",
                "editor",
                Some(500),
                None,
                None,
            ),
            ".boton-primario",
            Some("BotonGuardar"),
            Some("primaria"),
        );
        let b = with_inspection(
            attempt(
                "p2",
                "guardar",
                "confirmar-guardado",
                "panel",
                Some(700),
                None,
                None,
            ),
            ".boton-primario",
            Some("BotonGuardar"),
            Some("primaria"),
        );
        let report = evaluate_attempts(&[a, b], None).unwrap();
        assert_eq!(report.findings.len(), 1, "un solo hallazgo compartido");
        let cluster = &report.findings[0];
        assert!(cluster.shared);
        assert_eq!(
            cluster.attempt_ids,
            vec!["p1".to_string(), "p2".to_string()]
        );
        assert_eq!(
            cluster.reproductions,
            vec!["repro-p1".to_string(), "repro-p2".to_string()],
            "ambas reproducciones se conservan"
        );
        assert_eq!(
            cluster.screens,
            vec!["editor".to_string(), "panel".to_string()]
        );
        assert!(cluster.key.as_str().contains("BotonGuardar"));
        assert!(cluster.key.as_str().contains(".boton-primario"));
    }

    /// Adverso 5 (AC#3): otra variante separa el hallazgo; y sin
    /// componente confirmado nunca se fusiona.
    #[test]
    fn different_variant_separates_and_unconfirmed_never_merges() {
        let base = with_inspection(
            attempt(
                "v1",
                "guardar",
                "confirmar-guardado",
                "editor",
                Some(500),
                None,
                None,
            ),
            ".boton-primario",
            Some("BotonGuardar"),
            Some("primaria"),
        );
        let other_variant = with_inspection(
            attempt(
                "v2",
                "guardar",
                "confirmar-guardado",
                "editor",
                Some(600),
                None,
                None,
            ),
            ".boton-primario",
            Some("BotonGuardar"),
            Some("secundaria"),
        );
        let unconfirmed = with_inspection(
            attempt(
                "v3",
                "guardar",
                "confirmar-guardado",
                "panel",
                Some(600),
                None,
                None,
            ),
            ".boton-primario",
            None,
            Some("primaria"),
        );
        let no_inspection = attempt(
            "v4",
            "guardar",
            "confirmar-guardado",
            "panel",
            Some(600),
            None,
            None,
        );
        let report =
            evaluate_attempts(&[base, other_variant, unconfirmed, no_inspection], None).unwrap();
        assert_eq!(
            report.findings.len(),
            4,
            "variante distinta y sin confirmar separan"
        );
        assert!(report
            .findings
            .iter()
            .all(|c| !c.shared || c.attempt_ids.len() == 1));
        assert!(report
            .findings
            .iter()
            .filter(|c| c.shared)
            .all(|c| c.attempt_ids.len() == 1));
        let unshared = report
            .findings
            .iter()
            .filter(|c| !c.shared)
            .map(|c| c.attempt_ids[0].clone())
            .collect::<Vec<_>>();
        assert!(
            unshared.contains(&"v3".to_string()),
            "sin componente confirmado no fusiona: {unshared:?}"
        );
        assert!(unshared.contains(&"v4".to_string()), "{unshared:?}");
    }

    /// Adverso 6: ausencia de respuesta repetida (feedback
    /// ausente) no se convierte en éxito; la hipótesis queda
    /// apoyada con su comprobación de captura entre intentos.
    #[test]
    fn no_response_repetition_is_feedback_hypothesis_not_success() {
        let attempts = vec![
            attempt(
                "f1",
                "enviar",
                "confirmar-envio",
                "formulario",
                Some(5_000),
                None,
                None,
            ),
            attempt(
                "f2",
                "enviar",
                "confirmar-envio",
                "formulario",
                Some(5_000),
                Some(DomainKind::Accepted),
                Some("op-envio"),
            ),
            attempt(
                "f3",
                "enviar",
                "confirmar-envio",
                "formulario",
                Some(5_000),
                None,
                None,
            ),
        ];
        let report = evaluate_attempts(&attempts, None).unwrap();
        let group = report.group("enviar", "confirmar-envio").unwrap();
        let feedback = group.hypothesis(HypothesisKind::MissingFeedback).unwrap();
        assert_eq!(feedback.stance, HypothesisStance::SupportedByFacts);
        assert!(
            feedback.missing_check.contains("BEG-005"),
            "{}",
            feedback.missing_check
        );
        assert!(
            feedback.missing_check.contains("f1"),
            "{}",
            feedback.missing_check
        );
        assert_eq!(group.facts.accepted_attempts, vec!["f2".to_string()]);
        let json = report.to_json();
        assert!(
            !json.contains("\"respuesta\":\"success\""),
            "sin respuesta nunca es éxito: {json}"
        );
        assert!(!json.contains("es_un_defecto"), "{json}");
        for h in &group.hypotheses {
            assert!(
                !h.interpretation.contains("defecto confirmado"),
                "{}",
                h.interpretation
            );
        }
    }

    /// Sin criterio externo no hay puntuación; con criterio se
    /// cita su fuente y su máximo se compara como hecho, sin
    /// declarar defecto por sí solo.
    #[test]
    fn no_quality_score_without_external_criterion() {
        let attempts = vec![attempt(
            "w1",
            "guardar",
            "confirmar-guardado",
            "editor",
            Some(8_000),
            None,
            None,
        )];
        let sin = evaluate_attempts(&attempts, None).unwrap();
        assert_eq!(sin.quality_score(), None);
        let json = sin.to_json();
        assert!(json.contains("\"puntuacion_calidad\":null"), "{json}");
        assert!(json.contains("\"criterio_externo\":null"), "{json}");

        let criterion = ExternalCriterion {
            source: "Guía interna de guardado, apartado de esperas (2026-11)".to_string(),
            max_wait_ms: Some(2_000),
        };
        let con = evaluate_attempts(&attempts, Some(&criterion)).unwrap();
        assert_eq!(
            con.quality_score(),
            None,
            "tampoco se inventa nota con criterio"
        );
        let json = con.to_json();
        assert!(
            json.contains("Guía interna de guardado"),
            "el criterio se cita: {json}"
        );
        assert!(
            json.contains("\"espera_maxima_declarada_ms\":2000"),
            "{json}"
        );
        let pending = con
            .group("guardar", "confirmar-guardado")
            .unwrap()
            .hypothesis(HypothesisKind::SingleSubmitPending)
            .unwrap();
        assert!(
            pending
                .supporting_facts
                .iter()
                .any(|f| f.contains("supera el máximo")),
            "superar el máximo declarado es un hecho citado, no un veredicto: {:?}",
            pending.supporting_facts
        );
        assert!(
            !pending.interpretation.contains("defecto"),
            "{}",
            pending.interpretation
        );
    }

    /// La observación desde un registro UAT (BEG-008) conserva
    /// intención, paso y ayuda derivada de la atribución.
    #[test]
    fn observation_from_uat_record_keeps_vocabulary() {
        let record = UatRecord {
            step_id: "confirm-folder",
            channel: Channel::Operator,
            attribution: Attribution::Assisted,
            outcome: OutcomeKind::Success,
            evidence_present: vec![EvidenceKind::Screen],
            evidence_satisfied: true,
            hints_emitted_before: 1,
            turn_generation: None,
            turn_seq: None,
        };
        let obs = AttemptObservation::from_uat_record(
            &record,
            "locate-project",
            "terminal",
            Some(250),
            "repro-uat",
        );
        assert_eq!(obs.intention, "locate-project");
        assert_eq!(obs.step_id, "confirm-folder");
        assert_eq!(obs.help, Some(HelpKind::Assisted));
        assert_eq!(obs.response, Some(DomainKind::Confirmed));
        let report = evaluate_attempts(&[obs], None).unwrap();
        assert!(report.group("locate-project", "confirm-folder").is_some());
    }

    /// Validación: ids repetidos o criterio sin fuente se
    /// rechazan en vez de perder hechos en silencio.
    #[test]
    fn duplicate_ids_and_sourceless_criterion_are_rejected() {
        let a = attempt(
            "x",
            "guardar",
            "confirmar-guardado",
            "editor",
            None,
            None,
            None,
        );
        let b = attempt(
            "x",
            "guardar",
            "confirmar-guardado",
            "editor",
            None,
            None,
            None,
        );
        assert_eq!(
            evaluate_attempts(&[a.clone(), b], None)
                .unwrap_err()
                .as_str(),
            "observacion_invalida"
        );
        assert_eq!(
            evaluate_attempts(&[], None).unwrap_err().as_str(),
            "sin_intentos"
        );
        let bad = ExternalCriterion {
            source: "  ".to_string(),
            max_wait_ms: None,
        };
        assert_eq!(
            evaluate_attempts(&[a], Some(&bad)).unwrap_err().as_str(),
            "criterio_sin_fuente"
        );
    }

    /// BEG-067 (AC#1): la lectura incremental comunica la línea
    /// errónea con su número físico (las líneas en blanco cuentan)
    /// y no traga el error ni aborta sin decir cuál era.
    #[test]
    fn lectura_incremental_comunica_la_linea_erronea() {
        use std::io::Cursor;
        let parse = |line: &str| -> Result<AttemptObservation, String> {
            if line == "malo" {
                return Err("json_invalido".to_string());
            }
            Ok(attempt(
                line,
                "pago",
                "confirmar",
                "caja",
                Some(10),
                Some(DomainKind::Confirmed),
                Some("op-1"),
            ))
        };
        let err = read_attempts_streaming(Cursor::new("uno\n\nmalo\ntres\n"), parse).unwrap_err();
        assert_eq!(err.line, 3);
        assert_eq!(err.reason, "json_invalido");
    }

    /// BEG-067 (AC#1): sin líneas erróneas, la lectura incremental
    /// conserva el orden observado y salta las líneas en blanco.
    #[test]
    fn lectura_incremental_conserva_el_orden_y_salta_blancos() {
        use std::io::Cursor;
        let parse = |line: &str| -> Result<AttemptObservation, String> {
            Ok(attempt(
                line,
                "pago",
                "confirmar",
                "caja",
                Some(10),
                None,
                None,
            ))
        };
        let attempts = read_attempts_streaming(Cursor::new("\nuno\n  \ndos\n"), parse).unwrap();
        let ids: Vec<&str> = attempts.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["uno", "dos"]);
    }

    /// BEG-067 (AC#2): las operaciones confirmadas se deduplican
    /// conservando el orden de primera aparición observable.
    #[test]
    fn operaciones_confirmadas_deduplicadas_en_orden_visto() {
        let ops = ["op-b", "op-a", "op-b", "op-c", "op-a"];
        let attempts: Vec<AttemptObservation> = ops
            .iter()
            .enumerate()
            .map(|(i, op)| {
                attempt(
                    &format!("a{i}"),
                    "pago",
                    "confirmar",
                    "caja",
                    Some(10),
                    Some(DomainKind::Confirmed),
                    Some(op),
                )
            })
            .collect();
        let report = evaluate_attempts(&attempts, None).unwrap();
        let group = report.group("pago", "confirmar").unwrap();
        assert_eq!(group.facts.confirmed_operations, ["op-b", "op-a", "op-c"]);
    }

    /// BEG-067 (AC#2/#3): casos repetidos y variantes producen el
    /// mismo informe por la vía por valor (evaluate_attempts_owned)
    /// que por la vía prestada, y los hallazgos conservan el orden
    /// de primera aparición con pantallas deduplicadas en orden.
    #[test]
    fn informe_equivalente_por_via_prestada_y_por_valor() {
        let mut attempts = vec![
            attempt(
                "a1",
                "pago",
                "confirmar",
                "caja",
                Some(10),
                Some(DomainKind::Confirmed),
                Some("op-1"),
            ),
            attempt(
                "a2",
                "pago",
                "confirmar",
                "resumen",
                Some(20),
                Some(DomainKind::Confirmed),
                Some("op-1"),
            ),
            attempt(
                "a3",
                "pago",
                "confirmar",
                "caja",
                Some(30),
                Some(DomainKind::Confirmed),
                Some("op-2"),
            ),
        ];
        attempts[0] = with_inspection(attempts[0].clone(), "r1", Some("btn"), Some("v1"));
        attempts[1] = with_inspection(attempts[1].clone(), "r1", Some("btn"), Some("v1"));
        attempts[2] = with_inspection(attempts[2].clone(), "r1", Some("btn"), Some("v2"));
        let prestado = evaluate_attempts(&attempts, None).unwrap();
        let por_valor = evaluate_attempts_owned(attempts, None).unwrap();
        assert_eq!(prestado.to_json(), por_valor.to_json());
        // Dos hallazgos: variante v1 (a1, a2) antes que v2 (a3).
        assert_eq!(por_valor.findings.len(), 2);
        assert_eq!(por_valor.findings[0].attempt_ids, ["a1", "a2"]);
        assert_eq!(por_valor.findings[0].screens, ["caja", "resumen"]);
        assert_eq!(por_valor.findings[1].attempt_ids, ["a3"]);
        assert_eq!(por_valor.findings[1].screens, ["caja"]);
    }

    /// BEG-089 (AC#1): dos confirmados de tres se expresan como
    /// «2 de 3» en hechos (JSON) y en el texto de la hipótesis,
    /// contando intentos confirmados —no operaciones distintas—:
    /// dos confirmaciones de la misma operación también suman dos.
    #[test]
    fn dos_confirmados_de_tres_se_expresan_como_dos_de_tres() {
        let attempts = vec![
            attempt(
                "m1",
                "pagar",
                "confirmar-pago",
                "caja",
                Some(0),
                Some(DomainKind::Confirmed),
                Some("pago-1"),
            ),
            attempt(
                "m2",
                "pagar",
                "confirmar-pago",
                "caja",
                None,
                Some(DomainKind::Confirmed),
                Some("pago-2"),
            ),
            attempt(
                "m3",
                "pagar",
                "confirmar-pago",
                "caja",
                Some(500),
                Some(DomainKind::Rejected),
                None,
            ),
        ];
        let report = evaluate_attempts(&attempts, None).unwrap();
        let group = report.group("pagar", "confirmar-pago").unwrap();
        assert_eq!(group.facts.total_attempts, 3);
        assert_eq!(group.facts.confirmed_attempts, 2);
        let json = report.to_json();
        assert!(json.contains("\"intentos_total\":3"), "{json}");
        assert!(json.contains("\"intentos_confirmados\":2"), "{json}");
        assert!(json.contains("\"esperas_ms\":[0,null,500]"), "{json}");
        let distinct = group
            .hypothesis(HypothesisKind::DistinctBusinessConfirmations)
            .unwrap();
        assert_eq!(distinct.stance, HypothesisStance::SupportedByFacts);
        assert!(
            distinct
                .supporting_facts
                .iter()
                .any(|f| f.contains("2 de 3 intentos confirmados")),
            "{:?}",
            distinct.supporting_facts
        );

        // Misma operación confirmada dos veces: hay 2 intentos
        // confirmados de 3 aunque solo 1 operación distinta.
        let same_op = vec![
            attempt(
                "s1",
                "pagar",
                "confirmar-pago",
                "caja",
                Some(100),
                Some(DomainKind::Confirmed),
                Some("pago-1"),
            ),
            attempt(
                "s2",
                "pagar",
                "confirmar-pago",
                "caja",
                Some(100),
                Some(DomainKind::Confirmed),
                Some("pago-1"),
            ),
            attempt(
                "s3",
                "pagar",
                "confirmar-pago",
                "caja",
                Some(100),
                Some(DomainKind::Rejected),
                None,
            ),
        ];
        let report = evaluate_attempts(&same_op, None).unwrap();
        let group = report.group("pagar", "confirmar-pago").unwrap();
        assert_eq!(group.facts.confirmed_attempts, 2, "cuenta intentos, no ops");
        assert_eq!(group.facts.confirmed_operations.len(), 1);
        let distinct = group
            .hypothesis(HypothesisKind::DistinctBusinessConfirmations)
            .unwrap();
        assert!(
            distinct
                .contradicting_facts
                .iter()
                .any(|f| f.contains("2 de 3 intentos confirmados")),
            "{:?}",
            distinct.contradicting_facts
        );
        assert!(
            report.to_json().contains("\"intentos_confirmados\":2"),
            "{}",
            report.to_json()
        );
    }

    /// BEG-089 (AC#2): una espera ausente se distingue de un cero
    /// medido en el texto de la hipótesis y en el JSON (null
    /// frente a 0, nunca «con espera medida» sin medida ni 0
    /// por defecto). Con criterio externo, la nota citada también
    /// separa «sin medida que comparar» de «0 ms no supera».
    #[test]
    fn espera_ausente_se_distingue_de_cero_medido() {
        let sin_tiempo = vec![attempt(
            "s1",
            "guardar",
            "confirmar",
            "editor",
            None,
            None,
            None,
        )];
        let con_cero = vec![attempt(
            "s1",
            "guardar",
            "confirmar",
            "editor",
            Some(0),
            None,
            None,
        )];

        let sin = evaluate_attempts(&sin_tiempo, None).unwrap();
        let pending_sin = sin
            .group("guardar", "confirmar")
            .unwrap()
            .hypothesis(HypothesisKind::SingleSubmitPending)
            .unwrap();
        assert!(
            pending_sin
                .supporting_facts
                .iter()
                .any(|f| f.contains("sin espera medida y sin respuesta")),
            "{:?}",
            pending_sin.supporting_facts
        );
        assert!(
            !pending_sin
                .supporting_facts
                .iter()
                .any(|f| f.contains("con espera medida")),
            "ausente jamás se presenta como medida: {:?}",
            pending_sin.supporting_facts
        );
        let json_sin = sin.to_json();
        assert!(
            json_sin.contains("\"espera_observada_ms\":null"),
            "{json_sin}"
        );
        assert!(json_sin.contains("\"esperas_ms\":[null]"), "{json_sin}");
        assert!(json_sin.contains("\"espera_maxima_ms\":null"), "{json_sin}");

        let cero = evaluate_attempts(&con_cero, None).unwrap();
        let pending_cero = cero
            .group("guardar", "confirmar")
            .unwrap()
            .hypothesis(HypothesisKind::SingleSubmitPending)
            .unwrap();
        assert!(
            pending_cero
                .supporting_facts
                .iter()
                .any(|f| f.contains("espera medida de 0 ms")),
            "{:?}",
            pending_cero.supporting_facts
        );
        let json_cero = cero.to_json();
        assert!(
            json_cero.contains("\"espera_observada_ms\":0"),
            "{json_cero}"
        );
        assert!(json_cero.contains("\"esperas_ms\":[0]"), "{json_cero}");
        assert!(json_cero.contains("\"espera_maxima_ms\":0"), "{json_cero}");

        let criterion = ExternalCriterion {
            source: "Guía interna de guardado (2026-11)".to_string(),
            max_wait_ms: Some(2_000),
        };
        let sin_c = evaluate_attempts(&sin_tiempo, Some(&criterion)).unwrap();
        let gesto_sin = sin_c
            .group("guardar", "confirmar")
            .unwrap()
            .hypothesis(HypothesisKind::IntendedGesture)
            .unwrap();
        assert!(
            gesto_sin
                .supporting_facts
                .iter()
                .any(|f| f.contains("ningún intento trae espera medida que comparar")),
            "{:?}",
            gesto_sin.supporting_facts
        );
        let cero_c = evaluate_attempts(&con_cero, Some(&criterion)).unwrap();
        let gesto_cero = cero_c
            .group("guardar", "confirmar")
            .unwrap()
            .hypothesis(HypothesisKind::IntendedGesture)
            .unwrap();
        assert!(
            gesto_cero
                .supporting_facts
                .iter()
                .any(|f| f.contains("espera máxima observada (0 ms) no supera")),
            "{:?}",
            gesto_cero.supporting_facts
        );
    }

    /// BEG-089 (AC#3): un error semántico cita la línea física
    /// original contando también las líneas en blanco, tanto en
    /// la lectura indexada como al evaluar por la vía por valor
    /// con líneas; la vía sin líneas conserva el motivo anterior.
    #[test]
    fn error_semantico_indica_la_linea_fisica_original() {
        use std::io::Cursor;
        let parse = |line: &str| {
            Ok(attempt(
                line,
                "pago",
                "confirmar",
                "caja",
                Some(10),
                Some(DomainKind::Confirmed),
                Some("op-1"),
            ))
        };
        // Línea 1 en blanco, «uno» en la 2, blanco en la 3 y el
        // duplicado en la 4: la posición filtrada sería 2.
        let indexed =
            read_attempts_streaming_with_lines(Cursor::new("\nuno\n\nuno\n"), parse).unwrap();
        assert_eq!(
            indexed.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
            [2, 4],
            "las líneas en blanco cuentan"
        );
        let (lines, attempts): (Vec<usize>, Vec<AttemptObservation>) = indexed.into_iter().unzip();
        let err = evaluate_attempts_owned_with_lines(attempts.clone(), &lines, None).unwrap_err();
        match &err {
            RepetitionError::InvalidObservation(reason) => assert!(
                reason.contains("línea física 4"),
                "el duplicado es la línea física 4: {reason}"
            ),
            other => panic!("motivo inesperado: {other:?}"),
        }
        // Sin líneas conocidas el motivo no inventa ninguna.
        let err = evaluate_attempts_owned(attempts, None).unwrap_err();
        match &err {
            RepetitionError::InvalidObservation(reason) => {
                assert_eq!(reason, "id_duplicado_uno", "{reason}");
            }
            other => panic!("motivo inesperado: {other:?}"),
        }
        // Un campo vacío también cita su línea física.
        let vacio = vec![attempt("v1", "pago", "confirmar", "", Some(10), None, None)];
        let err = evaluate_attempts_owned_with_lines(vacio, &[3], None).unwrap_err();
        match &err {
            RepetitionError::InvalidObservation(reason) => assert!(
                reason.contains("línea física 3"),
                "el campo vacío es la línea física 3: {reason}"
            ),
            other => panic!("motivo inesperado: {other:?}"),
        }
    }
}
