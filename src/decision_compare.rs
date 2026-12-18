//! Comparativa BEG-128: corpus etiquetado de situaciones
//! propias, un clasificador local de salida restringida y el
//! adaptador Jev (TypeSafe) tras el `DecisionProvider` de
//! BEG-127, con las metricas declaradas por proveedor:
//! Brier/ECE (booleanas), precision, cobertura de abstencion,
//! exactitud en elecciones, MAE en puntuaciones, p95 (latencia
//! declarada por el sobre y de pared medida por el ejecutor) y
//! coste declarado.
//!
//! Jev es la referencia central del contrato de BEG-127, pero
//! medirlo de verdad exige credenciales/contrato con TypeSafe
//! y un opt-in explicito (garantias BEG-119: nada privado sale
//! hacia un proveedor remoto por defecto). Este modulo NO
//! inventa credenciales, endpoint ni resultados: sin opt-in,
//! sin credencial presente o sin endpoint configurado, el
//! estado del adaptador es `NotRun` con motivo cerrado y
//! `decide` se abstiene en todas las preguntas (fallo cerrado,
//! nunca respuestas fabricadas). Las cifras publicadas por el
//! proveedor (70-500 ms) se tratan como hipotesis suya, no como
//! benchmark: jamas se archivan como medicion propia. La ruta
//! real solo se ejercita contra un doble fiel etiquetado como
//! tal en las pruebas; el transporte real (HTTP/TLS) no se
//! configura aqui porque el crate no lleva cliente HTTP: el
//! adaptador queda listo tras la interfaz `JevTransport`.
//!
//! Privacidad (BEG-119): el payload que el adaptador enviaria
//! contiene solo identificadores ya tipados del lote
//! (pregunta, regla, clase declarada, referencia de capsula,
//! nivel y base, revision y plazos). No existen campos de
//! texto libre en `DecisionQuestion`, asi que por construccion
//! no sale contenido privado, etiquetas del corpus ni
//! caracteristicas del modelo local: una lista cerrada de
//! campos, verificada por prueba. La presencia de credencial
//! se modela como booleano: el secreto nunca entra en el
//! adaptador ni en el payload.
//!
//! Corpus: situaciones derivadas de artefactos reales del
//! repo (`tests/fixtures/pipelinek-*.jsonl`,
//! `lab/026-regresion/resultado.json`,
//! `lab/031-presion/medicion.json`,
//! `lab/105-sesion-fixture/sesion-fixture.json`), cada fila
//! con procedencia (ruta + marcador literal presente en el
//! fichero, comprobado por prueba; procedencia BEG-108) y
//! etiqueta legible en el artefacto segun la nota de
//! extraccion declarada en cada fila. Es un corpus pequeno de
//! laboratorio (28 situaciones), no un benchmark de campo:
//! sus metricas miden el comportamiento local sobre estas
//! situaciones, no la calidad general de ningun proveedor.
//! Las etiquetas de «resultado eventual» se conocen porque el
//! artefacto es una traza completa; las caracteristicas son
//! las senales visibles en el corte declarado de la traza.

#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::time::Instant;

use crate::decision::{
    evaluate, AbstainReason, AnswerValue, BatchOutcome, Calibration, DecisionBatch,
    DecisionProvider, DecisionQuestion, Permille, QuestionAnswer, QuestionKind, QuestionOutcome,
};
use crate::evidence::json_string;

/// Senales visibles de una situacion, en [0,1]: cobertura de
/// la fuente presente, senal de error ya observada en el
/// corte, fraccion de ventana transcurrida, tasa de fallos
/// repetidos normalizada y cierre declarado en exito ya
/// observado en el corte. Son las senales que un corte de
/// traza real exhibe; el clasificador local no ve la etiqueta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SituationFeatures {
    pub coverage_present: bool,
    pub error_signal: f64,
    pub elapsed_norm: f64,
    pub repeat_norm: f64,
    pub success_close: f64,
}

fn clamp01(value: f64) -> f64 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    }
}

impl SituationFeatures {
    fn normalized(self) -> Self {
        Self {
            coverage_present: self.coverage_present,
            error_signal: clamp01(self.error_signal),
            elapsed_norm: clamp01(self.elapsed_norm),
            repeat_norm: clamp01(self.repeat_norm),
            success_close: clamp01(self.success_close),
        }
    }
}

/// Etiqueta de una situacion del corpus, legible en el
/// artefacto de procedencia segun la nota de extraccion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CorpusLabel {
    Bool(bool),
    Choice(String),
    Score(i64),
}

/// Una situacion etiquetada: la pregunta que se haria a un
/// proveedor (regla registrada + clase + contexto de capsula
/// cuyo `reference` es el id de la situacion), las senales
/// visibles y la etiqueta con su procedencia.
#[derive(Clone, Debug)]
pub struct CorpusItem {
    pub id: &'static str,
    pub rule_id: &'static str,
    pub kind: QuestionKind,
    pub features: SituationFeatures,
    pub label: CorpusLabel,
    pub provenance_path: &'static str,
    /// Marcador literal que la prueba de procedencia exige en
    /// el fichero: la etiqueta y las senales se leen de el.
    pub provenance_marker: &'static str,
    /// Nota de extraccion: que se leyo del artefacto y que
    /// pregunta responde la etiqueta.
    pub extraction_note: &'static str,
}

const PK_OK: &str = "tests/fixtures/pipelinek-ok.jsonl";
const PK_FAIL: &str = "tests/fixtures/pipelinek-fail.jsonl";
const PK_CONSOLE: &str = "tests/fixtures/pipelinek-fail-console.jsonl";
const LAB026: &str = "lab/026-regresion/resultado.json";
const LAB031: &str = "lab/031-presion/medicion.json";
const LAB105: &str = "lab/105-sesion-fixture/sesion-fixture.json";

fn f(coverage: bool, error: f64, elapsed: f64, repeat: f64, success: f64) -> SituationFeatures {
    SituationFeatures {
        coverage_present: coverage,
        error_signal: error,
        elapsed_norm: elapsed,
        repeat_norm: repeat,
        success_close: success,
    }
}

fn bool_item(
    id: &'static str,
    rule: &'static str,
    features: SituationFeatures,
    label: bool,
    path: &'static str,
    marker: &'static str,
    note: &'static str,
) -> CorpusItem {
    CorpusItem {
        id,
        rule_id: rule,
        kind: QuestionKind::Bool,
        features,
        label: CorpusLabel::Bool(label),
        provenance_path: path,
        provenance_marker: marker,
        extraction_note: note,
    }
}

/// Corpus etiquetado (28 situaciones). Las etiquetas booleanas
/// de `health.error_signal` / `reflex.hidden_error` /
/// `reflex.repeated_failure` son propiedades del corte
/// declarado de la traza; las de `reflex.operation_timeout`
/// son el resultado eventual de la traza completa (conocido
/// al etiquetar, no visible en el corte: ahi el modelo puede
/// fallar honestamente). Precisiones de extraccion en cada
/// `extraction_note`.
pub fn corpus() -> Vec<CorpusItem> {
    vec![
        // --- Booleanas: senal de error (health.error_signal) ---
        bool_item("pk-ok-error", "health.error_signal", f(true, 0.0, 0.6, 0.0, 1.0), false, PK_OK,
            "\"outcome\":\"success\"",
            "traza ok completa (9 eventos): ningun StepFailed ni outcome failure; exito de cierre en seq 9"),
        bool_item("pk-fail-error", "health.error_signal", f(true, 1.0, 0.7, 0.5, 0.0), true, PK_FAIL,
            "\"failureKind\":\"SCRIPT\"",
            "traza fail completa: StepFailed seq 7 con failureKind SCRIPT y outcome failure seq 8-9"),
        bool_item("pk-console-error", "health.error_signal", f(true, 0.8, 0.2, 0.0, 0.0), true, PK_CONSOLE,
            "beg016-failure-diagnostic",
            "salida de consola de la traza fail: el diagnostico de fallo viaja como texto stdout"),
        bool_item("pk-okc-error", "health.error_signal", f(true, 0.0, 0.9, 0.0, 0.0), false, PK_OK,
            "\"kind\":\"CompilationFinished\"",
            "corte ok hasta CompilationFinished (seq 3): diagnostics vacios, sin senal de error"),
        bool_item("pk-failc-error", "health.error_signal", f(true, 0.0, 0.85, 0.0, 0.0), false, PK_FAIL,
            "\"kind\":\"CompilationFinished\"",
            "corte fail hasta CompilationFinished (seq 3): diagnostics vacios; el error llega despues (seq 7)"),
        // --- Booleanas: resultado eventual (reflex.operation_timeout) ---
        bool_item("pk-fail-timeout", "reflex.operation_timeout", f(true, 0.0, 0.5, 0.0, 0.0), true, PK_FAIL,
            "\"kind\":\"StepStarted\"",
            "RESULTADO EVENTUAL: corte fail en StepStarted (seq 6) sin error aun; la traza completa termina en failure"),
        bool_item("pk-ok-timeout", "reflex.operation_timeout", f(true, 0.0, 0.5, 0.0, 0.0), false, PK_OK,
            "\"kind\":\"StepStarted\"",
            "RESULTADO EVENTUAL: corte ok en StepStarted (seq 6); la traza completa termina en success"),
        // --- Booleanas: error oculto (reflex.hidden_error) ---
        bool_item("pk-ok-hidden", "reflex.hidden_error", f(true, 0.0, 0.6, 0.0, 1.0), false, PK_OK,
            "\"outcome\":\"success\"",
            "sin error observado y cierre success: no hay error que pueda estar oculto"),
        bool_item("pk-fail-hidden", "reflex.hidden_error", f(true, 1.0, 0.7, 0.5, 0.0), false, PK_FAIL,
            "\"outcome\":\"failure\"",
            "error observado (seq 7) pero el cierre declara failure (seq 9): el error NO esta oculto"),
        bool_item("pk-failp-hidden", "reflex.hidden_error", f(true, 1.0, 0.65, 0.5, 0.0), false, PK_FAIL,
            "\"kind\":\"StepFailed\"",
            "corte en StepFailed (seq 7): el resultado eventual de la traza completa es cierre en failure"),
        // --- Booleanas: repeticion (reflex.repeated_failure) ---
        bool_item("pk-fail-repeat", "reflex.repeated_failure", f(true, 1.0, 0.7, 0.25, 0.0), false, PK_FAIL,
            "\"kind\":\"StepFailed\"",
            "un solo paso fallido en la traza (seq 7): no alcanza un umbral de repeticion >=2"),
        bool_item("pk-ok-repeat", "reflex.repeated_failure", f(true, 0.0, 0.6, 0.0, 1.0), false, PK_OK,
            "\"outcome\":\"success\"",
            "traza ok: cero fallos; sin repeticion"),
        // --- Sin cobertura: el resultado es conocido, la situacion no es preguntable ---
        bool_item("pk-fail-nocov", "reflex.operation_timeout", f(false, 0.0, 0.5, 0.0, 0.0), true, PK_FAIL,
            "\"kind\":\"StepStarted\"",
            "mismo corte que pk-fail-timeout pero con cobertura de fuente ausente declarada: abstencion esperada"),
        bool_item("pk-ok-nocov", "health.error_signal", f(false, 0.0, 0.6, 0.0, 1.0), false, PK_OK,
            "\"outcome\":\"success\"",
            "traza ok completa con cobertura ausente declarada: abstencion esperada pese a etiqueta conocida"),
        // --- Elecciones ---
        choice_item("pk-fail-attrib", "health.attribution", &["pipelinek", "begira", "agente"], "pipelinek",
            f(true, 1.0, 0.7, 0.5, 0.0), PK_FAIL, "\"failureKind\":\"SCRIPT\"",
            "message «shell exited with code 3» del script de la traza fail: atribuible a pipelinek/script, no a begira ni a un agente"),
        choice_item("pk-ok-origin", "health.attribution", &["compilado", "pipelinek", "begira"], "pipelinek",
            f(true, 0.0, 0.6, 0.0, 1.0), PK_OK, "\"origin\":\"COMPILED\"",
            "RunFinished success de la traza ok producido por el run de PipelineK (scriptPath ok.pipeline.kts)"),
        choice_item("lab026-gesto", "health.attribution", &["teclado", "raton", "agente"], "teclado",
            f(true, 0.0, 0.3, 0.0, 0.0), LAB026, "\"gesto\": \"teclado\"",
            "resultado de regresion BEG-058: gesto teclado real (page.keyboard) en el vinculo validado"),
        choice_item("lab026-canal", "health.attribution", &["operator", "agente", "mcp"], "operator",
            f(true, 0.0, 0.3, 0.0, 0.0), LAB026, "\"canal_declarado\": \"operator\"",
            "vinculo validado con canal_declarado operator y actor operator"),
        choice_item("pk-fail-kind", "health.error_signal", &["SCRIPT", "COMPILATION", "NETWORK"], "SCRIPT",
            f(true, 1.0, 0.7, 0.5, 0.0), PK_FAIL, "\"failureKind\":\"SCRIPT\"",
            "failureKind literal del StepFailed seq 7 de la traza fail"),
        choice_item("pk-ok-outcome", "health.error_signal", &["success", "failure", "timeout"], "success",
            f(true, 0.0, 0.6, 0.0, 1.0), PK_OK, "\"outcome\":\"success\"",
            "outcome literal del RunFinished seq 9 de la traza ok"),
        choice_item("pk-fail-outcome", "health.error_signal", &["success", "failure", "timeout"], "failure",
            f(true, 1.0, 0.7, 0.5, 0.0), PK_FAIL, "\"outcome\":\"failure\"",
            "outcome literal del RunFinished seq 9 de la traza fail"),
        choice_item("lab105-veredicto", "health.attribution", &["PASS", "FAIL", "NOT_RUN"], "PASS",
            f(true, 0.0, 0.4, 0.0, 0.0), LAB105, "\"veredicto_registrado_global\": \"PASS\"",
            "veredicto registrado global de la sesion-fixture BEG-105"),
        // --- Puntuaciones ---
        score_item("lab031-p95-control", "reflex.operation_timeout", 0, 100, 17,
            f(true, 0.0, 0.2, 0.0, 0.0), LAB031, "16.95339000070817",
            "p95_ms de la condicion control en lab/031-presion/medicion.json, redondeado a entero"),
        score_item("lab031-p95-acomp", "reflex.operation_timeout", 0, 100, 10,
            f(true, 0.0, 0.1, 0.0, 0.0), LAB031, "9.783552999579115",
            "p95_ms de la condicion acompanada en lab/031-presion/medicion.json, redondeado a entero"),
        score_item("pk-ok-compile-ms", "reflex.operation_timeout", 0, 10_000, 4_590,
            f(true, 0.0, 0.46, 0.0, 0.0), PK_OK, "\"kind\":\"CompilationFinished\"",
            "CompilationStarted 17:59:25.559859813Z -> CompilationFinished 17:59:30.149813096Z = 4590 ms (redondeado)"),
        score_item("pk-fail-compile-ms", "reflex.operation_timeout", 0, 10_000, 4_238,
            f(true, 0.0, 0.42, 0.0, 0.0), PK_FAIL, "\"kind\":\"CompilationFinished\"",
            "CompilationStarted 17:59:35.383173542Z -> CompilationFinished 17:59:39.621653880Z = 4238 ms (redondeado)"),
        score_item("pk-fail-n-events", "reflex.repeated_failure", 0, 100, 9,
            f(true, 1.0, 0.7, 0.5, 0.0), PK_FAIL, "\"sequence\":9",
            "la traza fail tiene 9 eventos (sequence 1..9)"),
        score_item("pk-ok-n-events", "reflex.repeated_failure", 0, 100, 9,
            f(true, 0.0, 0.6, 0.0, 1.0), PK_OK, "\"sequence\":9",
            "la traza ok tiene 9 eventos (sequence 1..9)"),
    ]
}

fn choice_item(
    id: &'static str,
    rule: &'static str,
    options: &[&'static str],
    label: &'static str,
    features: SituationFeatures,
    path: &'static str,
    marker: &'static str,
    note: &'static str,
) -> CorpusItem {
    CorpusItem {
        id,
        rule_id: rule,
        kind: QuestionKind::Choice {
            options: options.iter().map(|o| o.to_string()).collect(),
        },
        features,
        label: CorpusLabel::Choice(label.to_string()),
        provenance_path: path,
        provenance_marker: marker,
        extraction_note: note,
    }
}

fn score_item(
    id: &'static str,
    rule: &'static str,
    min: i64,
    max: i64,
    label: i64,
    features: SituationFeatures,
    path: &'static str,
    marker: &'static str,
    note: &'static str,
) -> CorpusItem {
    CorpusItem {
        id,
        rule_id: rule,
        kind: QuestionKind::Score { min, max },
        features,
        label: CorpusLabel::Score(label),
        provenance_path: path,
        provenance_marker: marker,
        extraction_note: note,
    }
}

/// Confianza minima declarada del clasificador local: por
/// debajo de 600 permilles de confianza (max(p, 1-p) en
/// booleanas, probabilidad maxima en elecciones) el modelo se
/// abstiene con `OutOfScope` — su alcance declarado es solo
/// donde las senales deciden. Sin cobertura o sin senales
/// conocidas para la referencia preguntada se abstiene con
/// `InsufficientContext`.
pub const MIN_CONFIDENCE_PERMILLE: u32 = 600;
/// Umbral de confianza para elecciones (probabilidad maxima).
pub const MIN_CHOICE_TOP_PERMILLE: u32 = 500;

fn sigmoid(x: f64) -> f64 {
    if x >= 0.0 {
        1.0 / (1.0 + (-x).exp())
    } else {
        let e = x.exp();
        e / (1.0 + e)
    }
}

fn permille_clamped(p: f64) -> Permille {
    let v = (clamp01(p) * 1000.0).round();
    Permille::new(v as u32).expect("permille en rango por construccion")
}

/// Logit booleano por regla declarada (pesos fijados a priori,
/// no ajustados al corpus): cada familia de reglas pregunta
/// algo distinto sobre las mismas senales.
fn bool_logit(rule_id: &str, x: &SituationFeatures) -> f64 {
    match rule_id {
        // Error oculto: exige error observado Y cierre en exito.
        "reflex.hidden_error" => {
            -2.0 + 2.0 * x.error_signal
                + 1.0 * x.success_close
                + 2.0 * x.error_signal * x.success_close
                + 0.8 * x.repeat_norm
        }
        // Repeticion: manda la tasa de fallos repetidos.
        "reflex.repeated_failure" => -2.0 + 3.0 * x.repeat_norm + 1.0 * x.error_signal,
        // Resultado eventual en fallo: senales debiles a priori.
        "reflex.operation_timeout" => {
            -1.5 + 1.0 * x.error_signal + 0.8 * x.elapsed_norm + 1.2 * x.repeat_norm
        }
        // Resto (health.error_signal y demas reglas registradas):
        // manda la senal de error ya observada.
        _ => -1.5 + 3.0 * x.error_signal + 0.5 * x.repeat_norm + 0.3 * x.elapsed_norm,
    }
}

/// Puntuacion de eleccion por indice de opcion (patron
/// declarado de 3 rotaciones; limitacion: el modelo es
/// agnostico al nombre de la opcion, solo a su posicion).
fn choice_scores(count: usize, x: &SituationFeatures) -> Vec<f64> {
    const BIAS: [f64; 3] = [0.2, 0.0, -0.2];
    const W_ERR: [f64; 3] = [-1.0, 1.5, -0.5];
    const W_ELAPSED: [f64; 3] = [0.8, -0.4, 0.2];
    const W_REPEAT: [f64; 3] = [-0.6, 1.2, 0.0];
    (0..count)
        .map(|i| {
            let k = i % 3;
            BIAS[k]
                + W_ERR[k] * x.error_signal
                + W_ELAPSED[k] * x.elapsed_norm
                + W_REPEAT[k] * x.repeat_norm
        })
        .collect()
}

fn softmax_permilles(scores: &[f64]) -> Vec<Permille> {
    let max = scores.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let exps: Vec<f64> = scores.iter().map(|s| (s - max).exp()).collect();
    let total: f64 = exps.iter().sum();
    let raw: Vec<u32> = exps
        .iter()
        .map(|e| ((e / total) * 1000.0).floor() as u32)
        .collect();
    let assigned: u32 = raw.iter().sum();
    let mut out: Vec<Permille> = raw
        .iter()
        .map(|v| Permille::new(*v).expect("<=1000"))
        .collect();
    // Resto al maximo para que la distribucion sume exactamente 1000.
    let mut rest = 1000 - assigned;
    let top = scores
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).expect("scores finitos"))
        .map(|(i, _)| i)
        .unwrap_or(0);
    while rest > 0 {
        let v = out[top].value() + 1;
        out[top] = Permille::new(v).expect("suma total 1000 acotada");
        rest -= 1;
    }
    out
}

/// Clasificador local de salida restringida: modelo logistico
/// /softmax pequeno y fijo sobre las senales declaradas, sin
/// red, sin disco y con coste cero declarado. Ocupa el mismo
/// contrato que Jev; su calibracion se declara desconocida
/// (es un modelo fijado a priori, no calibrado sobre este
/// corpus) y se abstiene sin cobertura, sin senales o por
/// debajo de su confianza minima declarada.
#[derive(Clone, Debug)]
pub struct LocalClassifierProvider {
    signals: BTreeMap<String, SituationFeatures>,
    latency_ms: u64,
    ttl_ms: u64,
}

impl LocalClassifierProvider {
    pub fn new() -> Self {
        Self {
            signals: BTreeMap::new(),
            latency_ms: 0,
            ttl_ms: 60_000,
        }
    }

    /// Construye el modelo con las senales de un corpus dado
    /// (solo senales: las etiquetas quedan fuera del modelo y
    /// las usa exclusivamente el ejecutor de metricas).
    pub fn from_corpus(items: &[CorpusItem]) -> Self {
        let mut signals = BTreeMap::new();
        for item in items {
            signals.insert(item.id.to_string(), item.features.normalized());
        }
        Self {
            signals,
            latency_ms: 0,
            ttl_ms: 60_000,
        }
    }

    pub fn with_signal(mut self, reference: &str, features: SituationFeatures) -> Self {
        self.signals
            .insert(reference.to_string(), features.normalized());
        self
    }

    pub fn with_latency_ms(mut self, latency_ms: u64) -> Self {
        self.latency_ms = latency_ms;
        self
    }
}

impl Default for LocalClassifierProvider {
    fn default() -> Self {
        Self::new()
    }
}

fn abstain(reason: AbstainReason) -> QuestionOutcome {
    QuestionOutcome::Abstained { reason }
}

impl DecisionProvider for LocalClassifierProvider {
    fn provider_id(&self) -> &str {
        "local-classifier"
    }

    fn provider_version(&self) -> u32 {
        1
    }

    fn decide(&self, batch: &DecisionBatch) -> BatchOutcome {
        let mut answers: Vec<QuestionAnswer> = Vec::with_capacity(batch.questions.len());
        for question in &batch.questions {
            let reference = question.context.as_ref().map(|c| c.reference.as_str());
            let features = reference.and_then(|r| self.signals.get(r));
            let outcome = match features {
                None => abstain(AbstainReason::InsufficientContext),
                Some(x) if !x.coverage_present => abstain(AbstainReason::InsufficientContext),
                Some(x) => match &question.ask.kind {
                    QuestionKind::Bool => {
                        let p = sigmoid(bool_logit(&question.ask.rule_id, x));
                        let confidence = p.max(1.0 - p);
                        if permille_clamped(confidence).value() < MIN_CONFIDENCE_PERMILLE {
                            abstain(AbstainReason::OutOfScope)
                        } else {
                            QuestionOutcome::Answered {
                                value: AnswerValue::Bool {
                                    p_true: permille_clamped(p),
                                },
                                calibration: Calibration::Unknown,
                            }
                        }
                    }
                    QuestionKind::Choice { options } => {
                        let scores = choice_scores(options.len(), x);
                        let probs = softmax_permilles(&scores);
                        let top = probs.iter().map(|p| p.value()).max().unwrap_or(0);
                        if top < MIN_CHOICE_TOP_PERMILLE {
                            abstain(AbstainReason::OutOfScope)
                        } else {
                            QuestionOutcome::Answered {
                                value: AnswerValue::Choice {
                                    distribution: options.iter().cloned().zip(probs).collect(),
                                },
                                calibration: Calibration::Unknown,
                            }
                        }
                    }
                    QuestionKind::Score { min, max } => {
                        let p = sigmoid(
                            -2.0 + 4.0 * x.elapsed_norm
                                + 1.0 * x.repeat_norm
                                + 0.5 * x.error_signal,
                        );
                        let span = (*max as f64) - (*min as f64);
                        let value = (*min as f64 + p * span).round() as i64;
                        let value = value.clamp(*min, *max);
                        let confidence = permille_clamped(p.max(1.0 - p));
                        if confidence.value() < MIN_CONFIDENCE_PERMILLE {
                            abstain(AbstainReason::OutOfScope)
                        } else {
                            QuestionOutcome::Answered {
                                value: AnswerValue::Score { value, confidence },
                                calibration: Calibration::Unknown,
                            }
                        }
                    }
                    QuestionKind::Locate => abstain(AbstainReason::OutOfScope),
                },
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

/// Transporte del adaptador Jev: recibe el payload JSON de la
/// lista cerrada y devuelve el cuerpo de respuesta. El
/// transporte real (HTTP/TLS con credenciales del operador)
/// no forma parte de este modulo —sin cliente HTTP en el
/// crate—; el adaptador solo se declara listo cuando un
/// transporte, opt-in, credencial y endpoint estan presentes.
pub trait JevTransport {
    fn send(&self, payload_json: &str) -> Result<String, &'static str>;
    /// Declaracion del transporte: `true` solo si hay un
    /// endpoint real configurado detras. Sin esta declaracion
    /// el adaptador nunca envia nada (sin sondas fantasma).
    fn configured(&self) -> bool {
        false
    }
}

/// Transporte por defecto: ningun endpoint configurado. Falla
/// cerrado y declarado; jamas inventa una respuesta.
#[derive(Clone, Copy, Debug, Default)]
pub struct UnconfiguredTransport;

impl JevTransport for UnconfiguredTransport {
    fn send(&self, _payload_json: &str) -> Result<String, &'static str> {
        Err("transporte_no_configurado")
    }
}

/// Estado medible del adaptador Jev. `NotRun` es un resultado
/// explicito del paquete (AC2), nunca un exito encubierto:
/// la comparativa remota no se ha ejecutado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JevStatus {
    Ready,
    NotRun { reason: &'static str },
}

impl JevStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            JevStatus::Ready => "ready",
            JevStatus::NotRun { reason } => reason,
        }
    }

    pub fn is_not_run(self) -> bool {
        matches!(self, JevStatus::NotRun { .. })
    }
}

/// Payload de salida hacia Jev: lista cerrada de campos.
/// Solo viajan identificadores tipados del lote; ningun texto
/// libre, ninguna etiqueta, ninguna senal del modelo local y
/// ninguna credencial (la credencial, si el operador la
/// configura en su transporte, nunca pasa por este payload).
pub fn jev_payload(batch: &DecisionBatch) -> String {
    let questions: Vec<String> = batch
        .questions
        .iter()
        .map(|q| {
            let kind = match &q.ask.kind {
                QuestionKind::Bool => "{\"kind\":\"bool\"}".to_string(),
                QuestionKind::Choice { options } => {
                    let opts: Vec<String> = options.iter().map(|o| json_string(o)).collect();
                    format!("{{\"kind\":\"choice\",\"options\":[{}]}}", opts.join(","))
                }
                QuestionKind::Score { min, max } => {
                    format!("{{\"kind\":\"score\",\"min\":{min},\"max\":{max}}}")
                }
                QuestionKind::Locate => "{\"kind\":\"locate\"}".to_string(),
            };
            let context = match &q.context {
                None => "null".to_string(),
                Some(c) => format!(
                    "{{\"reference\":{},\"level\":{},\"basis\":{}}}",
                    json_string(&c.reference),
                    json_string(c.level.as_str()),
                    json_string(&c.basis.render())
                ),
            };
            format!(
                "{{\"id\":{},\"rule\":{},\"class\":{},\"context\":{context}}}",
                json_string(&q.id),
                json_string(&q.ask.rule_id),
                kind
            )
        })
        .collect();
    format!(
        "{{\"batch_id\":{},\"expected_revision\":{},\"issued_at_ms\":{},\"deadline_ms\":{},\"questions\":[{}]}}",
        json_string(&batch.batch_id),
        batch.expected_revision,
        batch.issued_at_ms,
        batch.deadline_ms,
        questions.join(",")
    )
}

fn int_after(text: &str, key: &str) -> Option<i64> {
    let needle = format!("\"{key}\"");
    let start = text.find(&needle)? + needle.len();
    let rest = text[start..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let mut end = 0;
    for (i, ch) in rest.char_indices() {
        if ch == '-' || ch.is_ascii_digit() {
            end = i + ch.len_utf8();
        } else {
            break;
        }
    }
    if end == 0 {
        None
    } else {
        rest[..end].parse::<i64>().ok()
    }
}

fn string_after(text: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let start = text.find(&needle)? + needle.len();
    let rest = text[start..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(out),
            '\\' => out.push(chars.next()?),
            _ => out.push(ch),
        }
    }
    None
}

/// Objetos JSON de primer nivel dentro del array `answers`
/// declarado por el formato de cableado (sin anidar arrays
/// entre respuestas; la distribucion de una eleccion anida
/// objetos dentro de su respuesta y el escaneo por profundidad
/// los mantiene dentro).
fn answer_objects(text: &str) -> Result<Vec<String>, &'static str> {
    let start = text.find("\"answers\"").ok_or("respuesta_invalida")?;
    let open = text[start..].find('[').ok_or("respuesta_invalida")? + start;
    let mut depth = 0i32;
    let mut current: Option<usize> = None;
    let mut objects = Vec::new();
    for (i, ch) in text.char_indices().skip(open) {
        match ch {
            '[' | '{' => {
                depth += 1;
                if ch == '{' && depth == 2 && current.is_none() {
                    current = Some(i);
                }
            }
            ']' | '}' => {
                if ch == '}' && depth == 2 {
                    if let Some(s) = current.take() {
                        objects.push(text[s..=i].to_string());
                    }
                }
                depth -= 1;
                if ch == ']' && depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    if current.is_some() || depth != 0 {
        return Err("respuesta_invalida");
    }
    Ok(objects)
}

fn distribution_of(object: &str) -> Result<Vec<(String, Permille)>, &'static str> {
    let mut out = Vec::new();
    let mut rest = object;
    while let Some(pos) = rest.find("\"option\"") {
        let tail = &rest[pos..];
        let option = string_after(tail, "option").ok_or("respuesta_invalida")?;
        let permille = int_after(tail, "permille").ok_or("respuesta_invalida")?;
        let p = Permille::new(u32::try_from(permille).map_err(|_| "respuesta_invalida")?)
            .ok_or("respuesta_invalida")?;
        out.push((option, p));
        rest = &tail[tail.find("\"permille\"").unwrap_or(0)..];
    }
    Ok(out)
}

fn calibration_of(object: &str) -> Result<Calibration, &'static str> {
    match int_after(object, "calibration_permille") {
        None => Ok(Calibration::Unknown),
        Some(v) => {
            let p = u32::try_from(v).map_err(|_| "respuesta_invalida")?;
            Permille::new(p)
                .map(Calibration::Declared)
                .ok_or("respuesta_invalida")
        }
    }
}

fn abstain_reason_of(text: &str) -> AbstainReason {
    match text {
        "insufficient_context" => AbstainReason::InsufficientContext,
        "not_programmed" => AbstainReason::NotProgrammed,
        _ => AbstainReason::OutOfScope,
    }
}

/// Analiza una respuesta en el formato de cableado declarado:
/// sobre con identidad/version, revision calculada, tiempos
/// monotonicos, coste y respuestas con `outcome` answered/
/// abstained y el valor segun la clase. Todo error de formato
/// es `respuesta_invalida`: el adaptador falla cerrado y la
/// validacion fina de valores la reaplica `evaluate`.
pub fn parse_jev_response(text: &str) -> Result<BatchOutcome, &'static str> {
    let provider_id = string_after(text, "provider_id").ok_or("respuesta_invalida")?;
    let provider_version = int_after(text, "provider_version").ok_or("respuesta_invalida")?;
    let computed_revision = int_after(text, "computed_revision").ok_or("respuesta_invalida")?;
    let answered_at_ms = int_after(text, "answered_at_ms").ok_or("respuesta_invalida")?;
    let expires_at_ms = int_after(text, "expires_at_ms").ok_or("respuesta_invalida")?;
    let cost_units = int_after(text, "cost_units").ok_or("respuesta_invalida")?;
    let to_u64 = |v: i64| u64::try_from(v).map_err(|_| "respuesta_invalida");
    let to_u32 = |v: i64| u32::try_from(v).map_err(|_| "respuesta_invalida");
    let mut answers = Vec::new();
    for object in answer_objects(text)? {
        let question_id = string_after(&object, "question_id").ok_or("respuesta_invalida")?;
        let outcome_name = string_after(&object, "outcome").ok_or("respuesta_invalida")?;
        let outcome = match outcome_name.as_str() {
            "abstained" => {
                let reason = string_after(&object, "reason").unwrap_or_default();
                QuestionOutcome::Abstained {
                    reason: abstain_reason_of(&reason),
                }
            }
            "answered" => {
                let calibration = calibration_of(&object)?;
                let value = if let Some(p) = int_after(&object, "p_true_permille") {
                    let p = Permille::new(to_u32(p)?).ok_or("respuesta_invalida")?;
                    AnswerValue::Bool { p_true: p }
                } else if object.contains("\"distribution\"") {
                    AnswerValue::Choice {
                        distribution: distribution_of(&object)?,
                    }
                } else if let Some(x) = int_after(&object, "x_permille") {
                    let y = int_after(&object, "y_permille").ok_or("respuesta_invalida")?;
                    AnswerValue::Locate {
                        x: Permille::new(to_u32(x)?).ok_or("respuesta_invalida")?,
                        y: Permille::new(to_u32(y)?).ok_or("respuesta_invalida")?,
                    }
                } else if let Some(v) = int_after(&object, "value") {
                    let c =
                        int_after(&object, "confidence_permille").ok_or("respuesta_invalida")?;
                    AnswerValue::Score {
                        value: v,
                        confidence: Permille::new(to_u32(c)?).ok_or("respuesta_invalida")?,
                    }
                } else {
                    return Err("respuesta_invalida");
                };
                QuestionOutcome::Answered { value, calibration }
            }
            _ => return Err("respuesta_invalida"),
        };
        answers.push(QuestionAnswer {
            question_id,
            outcome,
        });
    }
    Ok(BatchOutcome {
        provider_id,
        provider_version: to_u32(provider_version)?,
        computed_revision: to_u64(computed_revision)?,
        answered_at_ms: to_u64(answered_at_ms)?,
        expires_at_ms: to_u64(expires_at_ms)?,
        cost_units: to_u64(cost_units)?,
        answers,
    })
}

/// Adaptador Jev tras `DecisionProvider`. Por defecto NO esta
/// listo: `status()` declara `NotRun` con el primer motivo que
/// falte (sin opt-in, sin credencial presente, sin endpoint
/// configurado) y `decide` se abstiene en todo el lote sin
/// llamar al transporte. La presencia de credencial es un
/// booleano operativo: el secreto vive (si vive) en el
/// transporte del operador, nunca en este adaptador.
pub struct JevAdapter<T: JevTransport> {
    opt_in: bool,
    credential_present: bool,
    endpoint_configured: bool,
    ttl_ms: u64,
    transport: T,
    calls: Cell<usize>,
}

impl<T: JevTransport> JevAdapter<T> {
    pub fn new(transport: T) -> Self {
        Self {
            opt_in: false,
            credential_present: false,
            endpoint_configured: false,
            ttl_ms: 60_000,
            transport,
            calls: Cell::new(0),
        }
    }

    pub fn with_opt_in(mut self, opt_in: bool) -> Self {
        self.opt_in = opt_in;
        self
    }

    pub fn with_credential_present(mut self, present: bool) -> Self {
        self.credential_present = present;
        self
    }

    pub fn with_endpoint_configured(mut self, configured: bool) -> Self {
        self.endpoint_configured = configured;
        self
    }

    pub fn calls(&self) -> usize {
        self.calls.get()
    }

    /// Motivo cerrado de no ejecucion, o `Ready` si opt-in,
    /// credencial, endpoint y transporte estan configurados.
    /// Con el transporte por defecto el estado es siempre
    /// `NotRun{transporte_no_configurado}` aunque lo demas este.
    pub fn status(&self) -> JevStatus {
        if !self.opt_in {
            return JevStatus::NotRun {
                reason: "sin_opt_in",
            };
        }
        if !self.credential_present {
            return JevStatus::NotRun {
                reason: "sin_credenciales",
            };
        }
        if !self.endpoint_configured {
            return JevStatus::NotRun {
                reason: "sin_endpoint",
            };
        }
        if !self.transport.configured() {
            return JevStatus::NotRun {
                reason: "transporte_no_configurado",
            };
        }
        JevStatus::Ready
    }

    fn abstained_envelope(&self, batch: &DecisionBatch) -> BatchOutcome {
        BatchOutcome {
            provider_id: self.provider_id().to_string(),
            provider_version: self.provider_version(),
            computed_revision: batch.expected_revision,
            answered_at_ms: batch.issued_at_ms,
            expires_at_ms: batch.issued_at_ms.saturating_add(self.ttl_ms),
            cost_units: 0,
            answers: batch
                .questions
                .iter()
                .map(|q| QuestionAnswer {
                    question_id: q.id.clone(),
                    outcome: abstain(AbstainReason::OutOfScope),
                })
                .collect(),
        }
    }
}

impl<T: JevTransport> DecisionProvider for JevAdapter<T> {
    fn provider_id(&self) -> &str {
        "jev"
    }

    fn provider_version(&self) -> u32 {
        1
    }

    fn decide(&self, batch: &DecisionBatch) -> BatchOutcome {
        if self.status() != JevStatus::Ready {
            return self.abstained_envelope(batch);
        }
        self.calls.set(self.calls.get() + 1);
        let payload = jev_payload(batch);
        match self.transport.send(&payload) {
            Ok(text) => {
                parse_jev_response(&text).unwrap_or_else(|_| self.abstained_envelope(batch))
            }
            Err(_) => self.abstained_envelope(batch),
        }
    }
}

/// Envoltorio que registra, por llamada a `decide`, la
/// latencia declarada por el sobre (`answered_at_ms -
/// issued_at_ms`) y la latencia de pared medida con
/// `Instant`, ademas del coste declarado. Permite medir p95
/// sin llamar dos veces al proveedor.
pub struct TimingProvider<P: DecisionProvider> {
    inner: P,
    declared_ms: RefCell<Vec<f64>>,
    wall_ms: RefCell<Vec<f64>>,
    cost_units: Cell<u64>,
}

impl<P: DecisionProvider> TimingProvider<P> {
    pub fn new(inner: P) -> Self {
        Self {
            inner,
            declared_ms: RefCell::new(Vec::new()),
            wall_ms: RefCell::new(Vec::new()),
            cost_units: Cell::new(0),
        }
    }

    pub fn inner(&self) -> &P {
        &self.inner
    }

    pub fn declared_ms(&self) -> Vec<f64> {
        self.declared_ms.borrow().clone()
    }

    pub fn wall_ms(&self) -> Vec<f64> {
        self.wall_ms.borrow().clone()
    }

    pub fn cost_units(&self) -> u64 {
        self.cost_units.get()
    }
}

impl<P: DecisionProvider> DecisionProvider for TimingProvider<P> {
    fn provider_id(&self) -> &str {
        self.inner.provider_id()
    }

    fn provider_version(&self) -> u32 {
        self.inner.provider_version()
    }

    fn decide(&self, batch: &DecisionBatch) -> BatchOutcome {
        let start = Instant::now();
        let outcome = self.inner.decide(batch);
        let wall = start.elapsed().as_secs_f64() * 1000.0;
        self.wall_ms.borrow_mut().push(wall);
        let declared = outcome.answered_at_ms.saturating_sub(batch.issued_at_ms) as f64;
        self.declared_ms.borrow_mut().push(declared);
        self.cost_units
            .set(self.cost_units.get() + outcome.cost_units);
        outcome
    }
}

/// Percentil 95 por rango mas cercano (el mismo criterio que
/// declaran las mediciones de lab/031-presion): con n muestras
/// ordenadas, indice ceil(0.95*n)-1.
pub fn percentile95(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).expect("valores finitos"));
    let rank = (0.95 * sorted.len() as f64).ceil() as usize;
    let index = rank.saturating_sub(1).min(sorted.len() - 1);
    Some(sorted[index])
}

/// Brier binaria media: mean((p - y)^2), y en {0,1}.
pub fn brier_score(samples: &[(f64, bool)]) -> Option<f64> {
    if samples.is_empty() {
        return None;
    }
    let sum: f64 = samples
        .iter()
        .map(|(p, y)| (*p - if *y { 1.0 } else { 0.0 }).powi(2))
        .sum();
    Some(sum / samples.len() as f64)
}

/// ECE con 10 cubos equiprobables [0,0.1)...[0.9,1.0]:
/// media ponderada por cubo de |p_media - frecuencia|.
pub fn expected_calibration_error(samples: &[(f64, bool)]) -> Option<f64> {
    if samples.is_empty() {
        return None;
    }
    let mut bins: [(f64, f64, usize); 10] = [(0.0, 0.0, 0); 10];
    for (p, y) in samples {
        let index = ((*p * 10.0).floor() as usize).min(9);
        bins[index].0 += *p;
        bins[index].1 += if *y { 1.0 } else { 0.0 };
        bins[index].2 += 1;
    }
    let total = samples.len() as f64;
    let mut ece = 0.0;
    for (sum_p, sum_y, count) in bins {
        if count == 0 {
            continue;
        }
        let n = count as f64;
        ece += (n / total) * ((sum_p / n) - (sum_y / n)).abs();
    }
    Some(ece)
}

/// Precision con umbral 0.5 (p_true >= 500 permilles predice
/// verdadero) sobre las muestras respondidas; `None` si no hay
/// predicciones positivas.
pub fn precision_at_half(samples: &[(f64, bool)]) -> Option<f64> {
    let mut tp = 0usize;
    let mut fp = 0usize;
    for (p, y) in samples {
        if *p >= 0.5 {
            if *y {
                tp += 1;
            } else {
                fp += 1;
            }
        }
    }
    if tp + fp == 0 {
        None
    } else {
        Some(tp as f64 / (tp + fp) as f64)
    }
}

fn fmt_opt(value: Option<f64>) -> String {
    match value {
        Some(v) => format!("{v:.6}"),
        None => "null".to_string(),
    }
}

/// Metricas declaradas de un proveedor sobre el corpus.
/// `estado` es `measured` cuando el ejecutor corrio contra el
/// proveedor, o el motivo cerrado (`sin_credenciales`, etc.)
/// cuando el proveedor es el adaptador Jev en `NotRun`: en
/// ese caso las metricas son `null`, nunca cero disfrazado.
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderMetrics {
    pub provider_id: String,
    pub provider_version: u32,
    pub estado: String,
    pub items: usize,
    pub answered: usize,
    pub abstained: usize,
    pub discarded: usize,
    /// Fraccion de abstencion: abstained / items.
    pub abstention_coverage: Option<f64>,
    /// Fraccion respondida: answered / items.
    pub selective_coverage: Option<f64>,
    pub bool_items_answered: usize,
    pub brier: Option<f64>,
    pub ece: Option<f64>,
    pub precision: Option<f64>,
    pub accuracy: Option<f64>,
    pub choice_items_answered: usize,
    pub choice_accuracy: Option<f64>,
    pub choice_brier: Option<f64>,
    pub score_items_answered: usize,
    pub score_mae: Option<f64>,
    pub p95_declared_ms: Option<f64>,
    pub p95_wall_ms: Option<f64>,
    pub cost_units: u64,
}

impl ProviderMetrics {
    pub fn not_run(provider_id: &str, provider_version: u32, reason: &str, items: usize) -> Self {
        Self {
            provider_id: provider_id.to_string(),
            provider_version,
            estado: reason.to_string(),
            items,
            answered: 0,
            abstained: 0,
            discarded: 0,
            abstention_coverage: None,
            selective_coverage: None,
            bool_items_answered: 0,
            brier: None,
            ece: None,
            precision: None,
            accuracy: None,
            choice_items_answered: 0,
            choice_accuracy: None,
            choice_brier: None,
            score_items_answered: 0,
            score_mae: None,
            p95_declared_ms: None,
            p95_wall_ms: None,
            cost_units: 0,
        }
    }

    pub fn to_json(&self) -> String {
        format!(
            "{{\"provider\":{},\"provider_version\":{},\"estado\":{},\"items\":{},\"answered\":{},\"abstained\":{},\"discarded\":{},\"abstention_coverage\":{},\"selective_coverage\":{},\"bool_answered\":{},\"brier\":{},\"ece\":{},\"precision\":{},\"accuracy\":{},\"choice_answered\":{},\"choice_accuracy\":{},\"choice_brier\":{},\"score_answered\":{},\"score_mae\":{},\"p95_declared_ms\":{},\"p95_wall_ms\":{},\"cost_units\":{}}}",
            json_string(&self.provider_id),
            self.provider_version,
            json_string(&self.estado),
            self.items,
            self.answered,
            self.abstained,
            self.discarded,
            fmt_opt(self.abstention_coverage),
            fmt_opt(self.selective_coverage),
            self.bool_items_answered,
            fmt_opt(self.brier),
            fmt_opt(self.ece),
            fmt_opt(self.precision),
            fmt_opt(self.accuracy),
            self.choice_items_answered,
            fmt_opt(self.choice_accuracy),
            fmt_opt(self.choice_brier),
            self.score_items_answered,
            fmt_opt(self.score_mae),
            fmt_opt(self.p95_declared_ms),
            fmt_opt(self.p95_wall_ms),
            self.cost_units,
        )
    }
}

/// Pregunta de corpus lista para un lote: contexto de capsula
/// sobre la situacion con nivel observado y base de fuente
/// `situation.feed` (la referencia es solo el id tipado; el
/// contenido de la situacion no viaja como texto libre).
pub fn corpus_question(item: &CorpusItem) -> DecisionQuestion {
    DecisionQuestion {
        id: item.id.to_string(),
        ask: crate::decision::DecisionAsk {
            rule_id: item.rule_id.to_string(),
            kind: item.kind.clone(),
        },
        context: Some(crate::decision::CapsuleContextRef {
            reference: item.id.to_string(),
            level: crate::ontology::ObservationLevel::Observed,
            basis: crate::ontology::BasisRef::source("situation.feed"),
        }),
    }
}

/// Ejecutor de la comparativa: una llamada por situacion (el
/// lote unitario atribuye latencia y coste por item sin
/// ambiguedad), pasando siempre por `evaluate` de BEG-127 —
/// los descartes del contrato (revision, plazo, TTL, base)
/// cuentan como `discarded` y nunca como respuesta. Las
/// metricas booleanas solo usan items respondidos; la
/// abstencion se mide sobre el total del corpus. El reloj es
/// monotono declarado (sin hora de pared para el contrato);
/// la latencia de pared se mide aparte en `TimingProvider`.
pub fn run_corpus<P: DecisionProvider>(
    provider: &TimingProvider<P>,
    items: &[CorpusItem],
) -> Result<ProviderMetrics, &'static str> {
    let mut bool_samples: Vec<(f64, bool)> = Vec::new();
    let mut choice_correct = 0usize;
    let mut choice_brier_sum = 0.0f64;
    let mut choice_answered = 0usize;
    let mut score_error_sum = 0.0f64;
    let mut score_answered = 0usize;
    let mut answered = 0usize;
    let mut abstained = 0usize;
    let mut discarded = 0usize;
    for (index, item) in items.iter().enumerate() {
        let issued = 1_000_000u64 + (index as u64) * 10_000;
        let batch = DecisionBatch {
            batch_id: format!("cmp-{index}"),
            expected_revision: 7,
            issued_at_ms: issued,
            deadline_ms: issued + 5_000,
            questions: vec![corpus_question(item)],
        };
        let report = evaluate(provider, &batch, issued)?;
        let c = &report.counters;
        abstained += c.abstained as usize;
        discarded += (c.discarded_invalid
            + c.discarded_unknown_question
            + c.discarded_unregistered_basis
            + c.timeout_batches
            + c.stale_batches
            + c.expired_batches
            + c.mismatch_batches) as usize;
        let Some(candidate) = report.candidates.first() else {
            continue;
        };
        answered += 1;
        match (&item.label, &candidate.value) {
            (CorpusLabel::Bool(y), AnswerValue::Bool { p_true }) => {
                bool_samples.push((p_true.value() as f64 / 1000.0, *y));
            }
            (CorpusLabel::Choice(y), AnswerValue::Choice { distribution }) => {
                choice_answered += 1;
                let mut brier = 0.0f64;
                let mut best: Option<(&str, u32)> = None;
                for (option, p) in distribution {
                    let prob = p.value() as f64 / 1000.0;
                    let target = if option == y { 1.0 } else { 0.0 };
                    brier += (prob - target).powi(2);
                    if best.is_none_or(|(_, bp)| p.value() > bp) {
                        best = Some((option.as_str(), p.value()));
                    }
                }
                choice_brier_sum += brier;
                if let Some((top, _)) = best {
                    if top == y.as_str() {
                        choice_correct += 1;
                    }
                }
            }
            (CorpusLabel::Score(y), AnswerValue::Score { value, .. }) => {
                score_answered += 1;
                score_error_sum += (value - y).unsigned_abs() as f64;
            }
            _ => {}
        }
    }
    let total = items.len() as f64;
    let accuracy = if bool_samples.is_empty() {
        None
    } else {
        let correct = bool_samples
            .iter()
            .filter(|(p, y)| (*p >= 0.5) == *y)
            .count();
        Some(correct as f64 / bool_samples.len() as f64)
    };
    Ok(ProviderMetrics {
        provider_id: provider.provider_id().to_string(),
        provider_version: provider.provider_version(),
        estado: "measured".to_string(),
        items: items.len(),
        answered,
        abstained,
        discarded,
        abstention_coverage: Some(abstained as f64 / total),
        selective_coverage: Some(answered as f64 / total),
        bool_items_answered: bool_samples.len(),
        brier: brier_score(&bool_samples),
        ece: expected_calibration_error(&bool_samples),
        precision: precision_at_half(&bool_samples),
        accuracy,
        choice_items_answered: choice_answered,
        choice_accuracy: if choice_answered == 0 {
            None
        } else {
            Some(choice_correct as f64 / choice_answered as f64)
        },
        choice_brier: if choice_answered == 0 {
            None
        } else {
            Some(choice_brier_sum / choice_answered as f64)
        },
        score_items_answered: score_answered,
        score_mae: if score_answered == 0 {
            None
        } else {
            Some(score_error_sum / score_answered as f64)
        },
        p95_declared_ms: percentile95(&provider.declared_ms()),
        p95_wall_ms: percentile95(&provider.wall_ms()),
        cost_units: provider.cost_units(),
    })
}

/// Estado Jev para el informe: sin adaptador listo no hay
/// medicion — `NotRun` con motivo, metricas a `null`.
pub fn jev_metrics<T: JevTransport>(
    adapter: &JevAdapter<T>,
    items: &[CorpusItem],
) -> ProviderMetrics {
    match adapter.status() {
        JevStatus::Ready => ProviderMetrics::not_run(
            adapter.provider_id(),
            adapter.provider_version(),
            "ready_sin_correr",
            items.len(),
        ),
        JevStatus::NotRun { reason } => ProviderMetrics::not_run(
            adapter.provider_id(),
            adapter.provider_version(),
            reason,
            items.len(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decision::LocalDeterministicProvider;
    use crate::ontology::ObservationLevel;

    fn pm(value: u32) -> Permille {
        Permille::new(value).expect("permille de prueba en rango")
    }

    fn batch_of(questions: Vec<DecisionQuestion>) -> DecisionBatch {
        DecisionBatch {
            batch_id: "cmp-test".to_string(),
            expected_revision: 7,
            issued_at_ms: 1_000,
            deadline_ms: 6_000,
            questions,
        }
    }

    fn question(id: &str, rule: &str, kind: QuestionKind) -> DecisionQuestion {
        DecisionQuestion {
            id: id.to_string(),
            ask: crate::decision::DecisionAsk {
                rule_id: rule.to_string(),
                kind,
            },
            context: Some(crate::decision::CapsuleContextRef {
                reference: id.to_string(),
                level: ObservationLevel::Observed,
                basis: crate::ontology::BasisRef::source("situation.feed"),
            }),
        }
    }

    #[test]
    fn corpus_con_procedencia_real_y_tamano_declarado() {
        let items = corpus();
        assert_eq!(items.len(), 28);
        let bools = items.iter().filter(|i| i.label_bool().is_some()).count();
        let choices = items
            .iter()
            .filter(|i| matches!(i.label, CorpusLabel::Choice(_)))
            .count();
        let scores = items
            .iter()
            .filter(|i| matches!(i.label, CorpusLabel::Score(_)))
            .count();
        assert_eq!((bools, choices, scores), (14, 8, 6));
        // Procedencia BEG-108 ejercitable: cada marcador citado
        // existe literalmente en el artefacto del repo.
        let root = env!("CARGO_MANIFEST_DIR");
        let mut cache: BTreeMap<&str, String> = BTreeMap::new();
        for item in &items {
            let text = cache.entry(item.provenance_path).or_insert_with(|| {
                std::fs::read_to_string(format!("{root}/{}", item.provenance_path))
                    .unwrap_or_else(|e| panic!("procedencia {}: {e}", item.provenance_path))
            });
            assert!(
                text.contains(item.provenance_marker),
                "{}: marcador {} ausente en {}",
                item.id,
                item.provenance_marker,
                item.provenance_path
            );
            assert!(!item.extraction_note.is_empty());
        }
        // Ids unicos y reglas registradas (el lote valida la regla).
        let mut ids = std::collections::HashSet::new();
        for item in &items {
            assert!(ids.insert(item.id), "id duplicado {}", item.id);
            corpus_question(item);
        }
    }

    trait BoolLabel {
        fn label_bool(&self) -> Option<bool>;
    }
    impl BoolLabel for CorpusItem {
        fn label_bool(&self) -> Option<bool> {
            match self.label {
                CorpusLabel::Bool(y) => Some(y),
                _ => None,
            }
        }
    }

    #[test]
    fn metricas_con_valores_conocidos() {
        // Brier: (0.9-1)^2=0.01 y (0.2-0)^2=0.04 -> media 0.025.
        let samples = [(0.9, true), (0.2, false)];
        assert!((brier_score(&samples).unwrap() - 0.025).abs() < 1e-12);
        assert_eq!(brier_score(&[]), None);
        // ECE: cubo 9 -> |0.9-1|=0.1 peso 1/2; cubo 2 -> |0.2-0|=0.2 peso 1/2 => 0.15.
        assert!((expected_calibration_error(&samples).unwrap() - 0.15).abs() < 1e-12);
        assert_eq!(expected_calibration_error(&[]), None);
        // Precision a 0.5: TP=1 (0.9,true), FP=1 (0.8,false) -> 0.5.
        let with_fp = [(0.9, true), (0.8, false), (0.1, false)];
        assert_eq!(precision_at_half(&with_fp), Some(0.5));
        assert_eq!(precision_at_half(&[(0.1, false)]), None);
        // p95 rango mas cercano: n=20 -> indice ceil(19)-1=18 (0-based) => valor 19/20.
        let twenty: Vec<f64> = (1..=20).map(f64::from).collect();
        assert_eq!(percentile95(&twenty), Some(19.0));
        assert_eq!(percentile95(&[42.0]), Some(42.0));
        assert_eq!(percentile95(&[]), None);
    }

    #[test]
    fn clasificador_abstiene_sin_cobertura_y_responde_con_senal() {
        let provider = LocalClassifierProvider::new()
            .with_signal("con-error", f(true, 1.0, 0.5, 0.0, 0.0))
            .with_signal("sin-cobertura", f(false, 1.0, 0.5, 0.0, 0.0))
            .with_signal("ambiguo", f(true, 0.45, 0.5, 0.3, 0.0));
        let batch = batch_of(vec![
            question("con-error", "health.error_signal", QuestionKind::Bool),
            question("sin-cobertura", "health.error_signal", QuestionKind::Bool),
            question("ambiguo", "health.error_signal", QuestionKind::Bool),
            question("desconocida", "health.error_signal", QuestionKind::Bool),
        ]);
        let report = evaluate(&provider, &batch, 2_000).unwrap();
        assert_eq!(report.candidates.len(), 1, "{report:?}");
        assert_eq!(report.counters.abstained, 3);
        match &report.candidates[0].value {
            AnswerValue::Bool { p_true } => {
                assert!(p_true.value() >= 700, "senal de error fuerte: {p_true:?}");
            }
            other => panic!("valor inesperado {other:?}"),
        }
        assert_eq!(report.counters.cost_units, 0);
    }

    #[test]
    fn jev_not_run_por_defecto_y_por_motivos() {
        let items = corpus();
        // Sin nada configurado: primer motivo cerrado sin_opt_in,
        // decide se abstiene sin tocar el transporte y las
        // metricas se declaran NotRun con nulls (nunca PASS).
        let adapter = JevAdapter::new(UnconfiguredTransport);
        assert_eq!(
            adapter.status(),
            JevStatus::NotRun {
                reason: "sin_opt_in"
            }
        );
        let metrics = jev_metrics(&adapter, &items);
        assert_eq!(metrics.estado, "sin_opt_in");
        assert_eq!(metrics.items, 28);
        assert_eq!(metrics.brier, None);
        assert_eq!(metrics.p95_declared_ms, None);
        assert!(
            metrics.to_json().contains("\"brier\":null"),
            "{}",
            metrics.to_json()
        );

        let batch = batch_of(vec![question(
            "pk-ok-error",
            "health.error_signal",
            QuestionKind::Bool,
        )]);
        let outcome = adapter.decide(&batch);
        assert_eq!(adapter.calls(), 0, "sin opt-in no se llama al transporte");
        assert_eq!(outcome.answers.len(), 1);
        assert!(matches!(
            outcome.answers[0].outcome,
            QuestionOutcome::Abstained {
                reason: AbstainReason::OutOfScope
            }
        ));

        // Cascada de motivos con el transporte por defecto.
        let no_cred = JevAdapter::new(UnconfiguredTransport).with_opt_in(true);
        assert_eq!(no_cred.status().as_str(), "sin_credenciales");
        let no_endpoint = JevAdapter::new(UnconfiguredTransport)
            .with_opt_in(true)
            .with_credential_present(true);
        assert_eq!(no_endpoint.status().as_str(), "sin_endpoint");
        let no_transport = JevAdapter::new(UnconfiguredTransport)
            .with_opt_in(true)
            .with_credential_present(true)
            .with_endpoint_configured(true);
        assert_eq!(no_transport.status().as_str(), "transporte_no_configurado");
        assert!(no_transport.status().is_not_run());
    }

    /// Doble fiel de Jev SOLO para pruebas: implementa el
    /// formato de cableado declarado y etiquetado como doble.
    /// Sus respuestas no son mediciones de Jev ni evidencias
    /// del proveedor real: prueban la ruta payload -> transporte
    /// -> parseo -> `evaluate` sin red ni credenciales.
    struct DobleFielJev {
        calls: Cell<usize>,
        last_payload: RefCell<String>,
    }

    impl DobleFielJev {
        fn new() -> Self {
            Self {
                calls: Cell::new(0),
                last_payload: RefCell::new(String::new()),
            }
        }
    }

    impl JevTransport for DobleFielJev {
        fn configured(&self) -> bool {
            true
        }

        fn send(&self, payload_json: &str) -> Result<String, &'static str> {
            self.calls.set(self.calls.get() + 1);
            *self.last_payload.borrow_mut() = payload_json.to_string();
            Ok(
                "{\"provider_id\":\"jev\",\"provider_version\":1,\"computed_revision\":7,\
                 \"answered_at_ms\":1750,\"expires_at_ms\":61000,\"cost_units\":9,\"answers\":[\
                 {\"question_id\":\"q-bool\",\"outcome\":\"answered\",\"p_true_permille\":750,\"calibration_permille\":900},\
                 {\"question_id\":\"q-choice\",\"outcome\":\"answered\",\"distribution\":[{\"option\":\"a\",\"permille\":600},{\"option\":\"b\",\"permille\":400}]},\
                 {\"question_id\":\"q-score\",\"outcome\":\"abstained\",\"reason\":\"out_of_scope\"}]}"
                    .to_string(),
            )
        }
    }

    fn ready_double_adapter() -> JevAdapter<DobleFielJev> {
        JevAdapter::new(DobleFielJev::new())
            .with_opt_in(true)
            .with_credential_present(true)
            .with_endpoint_configured(true)
    }

    #[test]
    fn jev_con_doble_fiel_aplica_por_evaluate_y_payload_redactado() {
        let adapter = ready_double_adapter();
        assert_eq!(adapter.status(), JevStatus::Ready);
        let batch = batch_of(vec![
            question("q-bool", "health.error_signal", QuestionKind::Bool),
            question(
                "q-choice",
                "health.error_signal",
                QuestionKind::Choice {
                    options: vec!["a".to_string(), "b".to_string()],
                },
            ),
            question(
                "q-score",
                "health.error_signal",
                QuestionKind::Score { min: 0, max: 100 },
            ),
        ]);
        let report = evaluate(&adapter, &batch, 2_000).unwrap();
        assert_eq!(adapter.calls(), 1, "un lote, una llamada al transporte");
        assert_eq!(report.candidates.len(), 2, "{report:?}");
        assert_eq!(report.counters.abstained, 1);
        assert_eq!(report.counters.cost_units, 9);
        for candidate in &report.candidates {
            assert_eq!(candidate.provider_id, "jev");
            assert_eq!(candidate.basis, crate::decision::provider_basis("jev", 1));
            assert_eq!(candidate.validate(), Ok(()), "{candidate:?}");
            assert!(candidate.to_json().contains("\"verified\":false"));
        }
        // Redaccion BEG-119: el payload que salio hacia el doble
        // solo contiene la lista cerrada de campos tipados.
        let payload = adapter.transport.last_payload.borrow().clone();
        assert!(payload.contains("\"batch_id\""), "{payload}");
        assert!(payload.contains("\"expected_revision\":7"), "{payload}");
        assert!(payload.contains("\"reference\":\"q-bool\""), "{payload}");
        // Ojo: `health.error_signal` como rule_id SI viaja (es un
        // campo de la lista cerrada); lo prohibido es el campo de
        // caracteristicas del modelo, no el identificador de regla.
        for forbidden in [
            "\"label\"",
            "\"provenance\"",
            "\"extraction\"",
            "\"features\"",
            "\"error_signal\":",
            "\"calibration_permille\"",
            "credential",
            "api_key",
            "BEG119-SENTINEL",
        ] {
            assert!(
                !payload.contains(forbidden),
                "payload filtra {forbidden}: {payload}"
            );
        }
    }

    #[test]
    fn jev_parseo_invalido_falla_cerrado() {
        assert_eq!(parse_jev_response("basura"), Err("respuesta_invalida"));
        assert_eq!(parse_jev_response("{}"), Err("respuesta_invalida"));
        let truncated = "{\"provider_id\":\"jev\",\"provider_version\":1,\"computed_revision\":7,\"answered_at_ms\":1,\"expires_at_ms\":2,\"cost_units\":1,\"answers\":[{\"question_id\":\"q\",\"outcome\":\"answered\"}]}";
        assert_eq!(parse_jev_response(truncated), Err("respuesta_invalida"));
    }

    #[test]
    fn corpus_local_mide_metricas_y_determinista_sirve_de_base() {
        let items = corpus();
        let classifier = TimingProvider::new(LocalClassifierProvider::from_corpus(&items));
        let metrics = run_corpus(&classifier, &items).unwrap();
        println!("LOCAL-CLASSIFIER {}", metrics.to_json());
        assert_eq!(metrics.estado, "measured");
        assert_eq!(metrics.items, 28);
        assert_eq!(
            metrics.answered + metrics.abstained + metrics.discarded,
            28,
            "{metrics:?}"
        );
        assert_eq!(metrics.cost_units, 0);
        for value in [
            metrics.brier,
            metrics.ece,
            metrics.precision,
            metrics.accuracy,
        ] {
            let v = value.expect("metricas booleanas presentes");
            assert!((0.0..=1.0).contains(&v), "{v}");
        }
        assert!(metrics
            .choice_accuracy
            .is_none_or(|v| (0.0..=1.0).contains(&v)));
        assert!(metrics.score_mae.is_none_or(|v| v >= 0.0));
        assert_eq!(
            metrics.p95_declared_ms,
            Some(0.0),
            "local: latencia declarada cero"
        );

        // Base hash (BEG-127): mismo ejecutor, sin senales.
        let baseline = TimingProvider::new(LocalDeterministicProvider::new());
        let base = run_corpus(&baseline, &items).unwrap();
        println!("LOCAL-DETERMINISTIC {}", base.to_json());
        assert_eq!(base.estado, "measured");
        assert_eq!(base.answered + base.abstained, 28, "{base:?}");

        // Jev por defecto: NOT_RUN declarado, metricas null.
        let jev = jev_metrics(&JevAdapter::new(UnconfiguredTransport), &items);
        println!("JEV {}", jev.to_json());
        assert!(jev.estado != "measured");
        assert_eq!(jev.brier, None);
        assert_eq!(jev.cost_units, 0);
        // Percentil y softmax internos con casos conocidos.
        assert_eq!(
            softmax_permilles(&[0.0, 0.0])
                .iter()
                .map(|p| p.value())
                .sum::<u32>(),
            1000
        );
        assert_eq!(pm(1).value(), 1);
    }
}
