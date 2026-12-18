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
//! benchmark: jamas se archivan como medicion propia.
//!
//! Transporte real y contrato publico (BEG-142):
//! `HttpJevTransport` habla HTTP/TLS de verdad (cliente
//! sincronico `ureq` con rustls) SOLO con la feature
//! `jev-real` activada por el operador en compilacion; sin
//! esa feature el tipo existe pero nunca se declara
//! configurado ni envia nada. La configuracion la aporta el
//! operador, nunca este modulo: `JevRealConfig::from_env`
//! lee `BEGIRA_JEV_ENDPOINT` (URL del proveedor),
//! `BEGIRA_JEV_API_KEY` (credencial) y opcionalmente
//! `BEGIRA_JEV_TIMEOUT_MS` (plazo por llamada, 100..=60000;
//! defecto 10000). No hay endpoint por defecto: sin esas
//! variables la configuracion falla con motivo cerrado
//! (`sin_endpoint`, `endpoint_invalido`, `sin_credenciales`,
//! `credencial_invalida`, `timeout_invalido`) y el adaptador
//! queda en `NotRun`. La presencia en el entorno NO es el
//! opt-in: el adaptador sigue exigiendo `with_opt_in(true)`
//! explicito. HTTPS es obligatorio salvo `http` a loopback
//! (`localhost`, `127.0.0.0/8`, `[::1]`, para un doble de
//! laboratorio local); la URL no admite userinfo, query ni
//! fragmento. La credencial vive solo en el transporte (su
//! `Debug` la redacta, no hay getter) y viaja en la cabecera
//! `Authorization: Bearer`, jamas en el payload. La respuesta
//! se lee acotada a `MAX_JEV_RESPONSE_BYTES` y las
//! redirecciones estan desactivadas; los errores del cliente
//! se mapean al vocabulario cerrado de `JevTransport::send`
//! (`transporte_no_configurado`, `http_error`,
//! `plazo_agotado`, `respuesta_excedida`, `conexion_error`).
//! Un fallo de transporte en `decide` degrada a abstencion
//! total del lote, nunca a respuestas fabricadas. Sin
//! endpoint/credenciales reales en el entorno, la
//! comparativa de BEG-142 declara `NotRun` con su motivo: el
//! bloqueo exacto es la ausencia de contrato Jev configurado
//! por el operador, no un defecto del cableado (probado en
//! local contra un servidor loopback real y, en las demas
//! pruebas, contra dobles etiquetados).
//!
//! Privacidad (BEG-119) y proyeccion (BEG-141): el payload
//! que el adaptador envia contiene solo identificadores ya
//! tipados del lote (pregunta, regla, clase declarada,
//! referencia de capsula, nivel y base, revision y plazos) o,
//! si el operador instala una fuente semantica en el
//! adaptador (`with_semantic_projection`), la proyeccion
//! minima autorizada de BEG-141 via `projected_payload` de
//! `crate::decision` (categoria/estado cerrados y descripcion
//! redactada solo con la autorizacion de la sesion de la
//! capsula; sin ella, solo la referencia opaca). No existen
//! campos de texto libre en `DecisionQuestion`, asi que por
//! construccion no sale contenido privado, etiquetas del
//! corpus ni caracteristicas del modelo local: una lista
//! cerrada de campos, verificada por prueba. La presencia de
//! credencial se modela como booleano en el adaptador: el
//! secreto nunca entra en el adaptador ni en el payload; vive
//! solo en el transporte del operador.
//!
//! Comparativa ejecutable (BEG-142): `comparativa_jev`
//! corre el corpus de 28 contra el adaptador por la via
//! acotada de BEG-140 (`evaluate_bounded`, presupuesto real
//! por lote) en dos agrupamientos —unitario (28 lotes de 1,
//! replica la atribucion por item de `run_corpus`) y
//! agrupado (lotes de hasta `MAX_QUESTIONS_PER_BATCH`)— y lo
//! contrasta con las decisiones locales de BEG-128
//! (`run_corpus` sobre `LocalClassifierProvider`):
//! latencia declarada y de pared (p95), coste declarado,
//! llamadas al transporte y acierto (Brier/ECE/precision/
//! exactitud/MAE). El estado de cada metrica Jev es
//! `measured_real` solo si el transporte declara
//! `es_real()` (el `HttpJevTransport` con feature y
//! configuracion); un doble de prueba declara
//! `measured_double` y jamas cuenta como evaluacion real
//! (`evaluacion_es_real`). Sin adaptador listo, ambas
//! metricas Jev son `NotRun` con motivo cerrado y nulls.
//! Limite declarado del arnes: el reloj del corpus es el
//! logico monotono de BEG-128; un proveedor real debe
//! responder sobre esa linea (`answered_at_ms` entre
//! `issued_at_ms` y `deadline_ms`) o sus lotes cuentan como
//! descartados por plazo, visibles en `discarded`.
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

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::capsule::{Capsule, SessionExpansionAuthorization};
use crate::decision::{
    evaluate, evaluate_bounded, projected_payload, AbstainReason, AnswerValue, BatchOutcome,
    Calibration, DecisionBatch, DecisionProvider, DecisionQuestion, Permille, QuestionAnswer,
    QuestionKind, QuestionOutcome, MAX_QUESTIONS_PER_BATCH,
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
/// es `HttpJevTransport` (BEG-142); el adaptador solo se
/// declara listo cuando un transporte configurado, opt-in,
/// credencial y endpoint estan presentes. Los errores de
/// `send` son vocabulario cerrado: `transporte_no_configurado`,
/// `http_error`, `plazo_agotado`, `respuesta_excedida`,
/// `conexion_error`.
pub trait JevTransport {
    fn send(&self, payload_json: &str) -> Result<String, &'static str>;
    /// Declaracion del transporte: `true` solo si hay un
    /// endpoint real configurado detras. Sin esta declaracion
    /// el adaptador nunca envia nada (sin sondas fantasma).
    fn configured(&self) -> bool {
        false
    }
    /// `true` solo para un transporte real contra el
    /// proveedor (nunca para un doble de prueba): gobierna si
    /// una medicion puede declararse `measured_real`
    /// (BEG-142). Los dobles conservan el defecto `false`.
    fn es_real(&self) -> bool {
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

/// Bytes maximos del cuerpo de respuesta Jev que el
/// transporte acepta leer (BEG-142); por encima la llamada
/// falla con `respuesta_excedida` sin archivar nada.
pub const MAX_JEV_RESPONSE_BYTES: u64 = 256 * 1024;
/// Plazo por defecto de una llamada Jev si el operador no
/// declara `BEGIRA_JEV_TIMEOUT_MS`.
pub const DEFAULT_JEV_TIMEOUT_MS: u64 = 10_000;
/// Cota inferior del plazo por llamada configurable.
pub const MIN_JEV_TIMEOUT_MS: u64 = 100;
/// Cota superior del plazo por llamada configurable.
pub const MAX_JEV_TIMEOUT_MS: u64 = 60_000;

fn es_loopback(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") || host == "[::1]" {
        return true;
    }
    // 127.0.0.0/8: cuatro octetos decimos y el primero 127.
    let octets: Vec<&str> = host.split('.').collect();
    octets.len() == 4
        && octets.first().copied() == Some("127")
        && octets
            .iter()
            .all(|o| !o.is_empty() && o.bytes().all(|b| b.is_ascii_digit()))
}

/// Valida la URL de endpoint del operador (BEG-142): esquema
/// `https`, o `http` solo a loopback; sin userinfo, query ni
/// fragmento; host DNS/IPv4/IPv6 entre corchetes con puerto
/// opcional valido. Ningun endpoint se inventa: esto solo
/// contrasta el que el operador configuro.
fn endpoint_valido(endpoint: &str) -> bool {
    if endpoint.is_empty()
        || endpoint.len() > 512
        || endpoint.chars().any(|c| c <= ' ' || c == '\u{7f}')
    {
        return false;
    }
    let (scheme, rest) = match endpoint.split_once("://") {
        Some(pair) => pair,
        None => return false,
    };
    let https = match scheme {
        "https" => true,
        "http" => false,
        _ => return false,
    };
    if rest.is_empty() || rest.contains(['@', '?', '#']) {
        return false;
    }
    let authority = match rest.split_once('/') {
        Some((authority, _path)) => authority,
        None => rest,
    };
    if authority.is_empty() {
        return false;
    }
    let host = if let Some(stripped) = authority.strip_prefix('[') {
        match stripped.split_once(']') {
            Some((inside, tail)) => {
                if inside.is_empty()
                    || !inside.chars().all(|c| c.is_ascii_hexdigit() || c == ':')
                {
                    return false;
                }
                if let Some(port) = tail.strip_prefix(':') {
                    if port.parse::<u16>().is_err() || port.starts_with('0') && port.len() > 1 {
                        return false;
                    }
                } else if !tail.is_empty() {
                    return false;
                }
                format!("[{inside}]")
            }
            None => return false,
        }
    } else {
        let host = match authority.split_once(':') {
            Some((host, port)) => {
                if port.parse::<u16>().is_err() {
                    return false;
                }
                host
            }
            None => authority,
        };
        if host.is_empty()
            || !host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
            || host.starts_with('-')
            || host.ends_with('-')
        {
            return false;
        }
        host.to_string()
    };
    https || es_loopback(&host)
}

fn credencial_valida(credential: &str) -> bool {
    !credential.is_empty()
        && credential.len() <= 512
        && credential.chars().all(|c| c > ' ' && c != '\u{7f}')
}

/// Configuracion real de Jev aportada por el operador
/// (BEG-142). La credencial se conserva solo para construir
/// el transporte: no tiene getter y su `Debug` la redacta.
/// Construir una configuracion valida NO es opt-in: el
/// adaptador sigue exigiendo `with_opt_in(true)`.
pub struct JevRealConfig {
    endpoint: String,
    credential: String,
    timeout_ms: u64,
}

impl std::fmt::Debug for JevRealConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JevRealConfig")
            .field("endpoint", &self.endpoint)
            .field("credential", &"<redactada>")
            .field("timeout_ms", &self.timeout_ms)
            .finish()
    }
}

impl JevRealConfig {
    /// Configuracion desde las variables del operador
    /// `BEGIRA_JEV_ENDPOINT`, `BEGIRA_JEV_API_KEY` y
    /// `BEGIRA_JEV_TIMEOUT_MS` (opcional). Motivos cerrados
    /// en orden: `sin_endpoint`, `endpoint_invalido`,
    /// `sin_credenciales`, `credencial_invalida`,
    /// `timeout_invalido`.
    pub fn from_env() -> Result<Self, &'static str> {
        Self::from_parts(
            std::env::var("BEGIRA_JEV_ENDPOINT").ok().as_deref(),
            std::env::var("BEGIRA_JEV_API_KEY").ok().as_deref(),
            std::env::var("BEGIRA_JEV_TIMEOUT_MS").ok().as_deref(),
        )
    }

    /// Nucleo puro de `from_env` (probable sin tocar el
    /// entorno del proceso): mismas validaciones y motivos.
    pub fn from_parts(
        endpoint: Option<&str>,
        credential: Option<&str>,
        timeout_ms: Option<&str>,
    ) -> Result<Self, &'static str> {
        let endpoint = endpoint.filter(|e| !e.is_empty()).ok_or("sin_endpoint")?;
        if !endpoint_valido(endpoint) {
            return Err("endpoint_invalido");
        }
        let credential = credential
            .filter(|c| !c.is_empty())
            .ok_or("sin_credenciales")?;
        if !credencial_valida(credential) {
            return Err("credencial_invalida");
        }
        let timeout_ms = match timeout_ms {
            None => DEFAULT_JEV_TIMEOUT_MS,
            Some(raw) => {
                let parsed: u64 = raw.parse().map_err(|_| "timeout_invalido")?;
                if !(MIN_JEV_TIMEOUT_MS..=MAX_JEV_TIMEOUT_MS).contains(&parsed) {
                    return Err("timeout_invalido");
                }
                parsed
            }
        };
        Ok(Self {
            endpoint: endpoint.to_string(),
            credential: credential.to_string(),
            timeout_ms,
        })
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub fn timeout_ms(&self) -> u64 {
        self.timeout_ms
    }

    /// Solo presencia: el secreto no sale de la configuracion.
    pub fn credential_present(&self) -> bool {
        true
    }
}

/// Transporte HTTP/TLS real hacia Jev (BEG-142). Solo habla
/// de verdad con la feature `jev-real` (cliente `ureq` con
/// rustls, sin cookies ni gzip): sin ella,
/// `configured()`/`es_real()` son `false` y `send` falla
/// cerrado con `transporte_no_configurado`, asi que el
/// adaptador permanece en `NotRun` aunque el operador haya
/// configurado endpoint y credencial. La credencial viaja
/// en la cabecera `Authorization: Bearer`, nunca en el
/// payload; las redirecciones estan desactivadas y la
/// respuesta se lee acotada a `MAX_JEV_RESPONSE_BYTES`.
pub struct HttpJevTransport {
    endpoint: String,
    credential: String,
    timeout_ms: u64,
    #[cfg(feature = "jev-real")]
    agent: ureq::Agent,
}

impl std::fmt::Debug for HttpJevTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpJevTransport")
            .field("endpoint", &self.endpoint)
            .field("credential", &"<redactada>")
            .field("timeout_ms", &self.timeout_ms)
            .field("configured", &self.configured())
            .finish()
    }
}

impl HttpJevTransport {
    /// Construye el transporte desde una configuracion ya
    /// validada por el operador (`JevRealConfig`): no existe
    /// constructor desde cadenas sueltas.
    pub fn new(config: JevRealConfig) -> Self {
        #[allow(unused_variables)]
        let timeout = Duration::from_millis(config.timeout_ms);
        Self {
            endpoint: config.endpoint,
            credential: config.credential,
            timeout_ms: config.timeout_ms,
            #[cfg(feature = "jev-real")]
            agent: ureq::Agent::new_with_config(
                ureq::Agent::config_builder()
                    .timeout_per_call(Some(timeout))
                    .timeout_connect(Some(timeout))
                    .max_redirects(0)
                    .max_redirects_will_error(true)
                    .build(),
            ),
        }
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub fn timeout_ms(&self) -> u64 {
        self.timeout_ms
    }

    /// Solo presencia: el secreto no sale del transporte.
    pub fn credential_present(&self) -> bool {
        true
    }
}

#[cfg(feature = "jev-real")]
fn mapear_error_ureq(error: &ureq::Error) -> &'static str {
    match error {
        ureq::Error::StatusCode(_) => "http_error",
        ureq::Error::Timeout(_) => "plazo_agotado",
        ureq::Error::BodyExceedsLimit(_) => "respuesta_excedida",
        _ => "conexion_error",
    }
}

impl JevTransport for HttpJevTransport {
    fn configured(&self) -> bool {
        cfg!(feature = "jev-real")
    }

    fn es_real(&self) -> bool {
        cfg!(feature = "jev-real")
    }

    fn send(&self, payload_json: &str) -> Result<String, &'static str> {
        #[cfg(feature = "jev-real")]
        {
            let authorization = format!("Bearer {}", self.credential);
            let mut response = self
                .agent
                .post(&self.endpoint)
                .header("Authorization", authorization.as_str())
                .header("Content-Type", "application/json")
                .send(payload_json)
                .map_err(|e| mapear_error_ureq(&e))?;
            response
                .body_mut()
                .with_config()
                .limit(MAX_JEV_RESPONSE_BYTES)
                .read_to_string()
                .map_err(|e| mapear_error_ureq(&e))
        }
        #[cfg(not(feature = "jev-real"))]
        {
            let _ = payload_json;
            Err("transporte_no_configurado")
        }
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

/// Fuente semantica opcional del adaptador (BEG-142): con
/// ella el payload sale por `projected_payload` (BEG-141);
/// sin ella, por `jev_payload` opaco de BEG-128. Vive tras
/// un `Mutex` para que el adaptador sea `Sync` cuando el
/// transporte lo es (la via acotada de BEG-140 exige
/// `Send + Sync`); la capsula solo se lee para construir el
/// payload de cada lote.
enum FuenteProyeccion {
    Ninguna,
    Proyectada {
        capsule: Capsule,
        authorization: Option<SessionExpansionAuthorization>,
    },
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
    calls: AtomicUsize,
    fuente: Mutex<FuenteProyeccion>,
}

impl<T: JevTransport> JevAdapter<T> {
    pub fn new(transport: T) -> Self {
        Self {
            opt_in: false,
            credential_present: false,
            endpoint_configured: false,
            ttl_ms: 60_000,
            transport,
            calls: AtomicUsize::new(0),
            fuente: Mutex::new(FuenteProyeccion::Ninguna),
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

    /// Instala la fuente de proyeccion semantica de BEG-141:
    /// desde entonces `decide` envia `projected_payload`
    /// con `capsule` y `authorization` (ninguna credencial
    /// viaja en el payload). Sin autorizacion de la sesion
    /// de la capsula la proyeccion degrada a solo referencia
    /// (`expanded:false`), como contrato de BEG-141.
    pub fn with_semantic_projection(
        self,
        capsule: Capsule,
        authorization: Option<SessionExpansionAuthorization>,
    ) -> Self {
        *self.fuente.lock().unwrap_or_else(|e| e.into_inner()) =
            FuenteProyeccion::Proyectada {
                capsule,
                authorization,
            };
        self
    }

    /// `true` solo si el transporte es el real de BEG-142:
    /// gobierna el estado `measured_real` de la comparativa.
    pub fn es_real(&self) -> bool {
        self.transport.es_real()
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::Relaxed)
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
        self.calls.fetch_add(1, Ordering::Relaxed);
        let payload = {
            let fuente = self.fuente.lock().unwrap_or_else(|e| e.into_inner());
            match &*fuente {
                FuenteProyeccion::Ninguna => jev_payload(batch),
                FuenteProyeccion::Proyectada {
                    capsule,
                    authorization,
                } => projected_payload(batch, capsule, authorization.as_ref()),
            }
        };
        match self.transport.send(&payload) {
            Ok(text) => {
                parse_jev_response(&text).unwrap_or_else(|_| self.abstained_envelope(batch))
            }
            Err(_) => self.abstained_envelope(batch),
        }
    }
}

impl JevAdapter<HttpJevTransport> {
    /// Adaptador real desde la configuracion del operador
    /// (BEG-142): credencial y endpoint nacen presentes de
    /// la configuracion validada, pero el opt-in queda
    /// `false` —exige `with_opt_in(true)` explicito— y sin
    /// la feature `jev-real` el transporte nunca se declara
    /// configurado (`NotRun{transporte_no_configurado}`).
    pub fn desde_config_real(config: JevRealConfig) -> Self {
        Self::new(HttpJevTransport::new(config))
            .with_credential_present(true)
            .with_endpoint_configured(true)
    }
}

/// Delegacion del contrato `DecisionProvider` a traves de
/// `Arc` (BEG-142): permite envolver el adaptador en un
/// `TimingProvider` y lanzarlo por la via acotada de
/// BEG-140 sin clonar el transporte ni su credencial.
impl<P: DecisionProvider> DecisionProvider for Arc<P> {
    fn provider_id(&self) -> &str {
        (**self).provider_id()
    }

    fn provider_version(&self) -> u32 {
        (**self).provider_version()
    }

    fn decide(&self, batch: &DecisionBatch) -> BatchOutcome {
        (**self).decide(batch)
    }
}

/// Envoltorio que registra, por llamada a `decide`, la
/// latencia declarada por el sobre (`answered_at_ms -
/// issued_at_ms`) y la latencia de pared medida con
/// `Instant`, ademas del coste declarado. Permite medir p95
/// sin llamar dos veces al proveedor. Las muestras viven en
/// `Mutex` y el coste en un atomico (BEG-142): asi el
/// envoltorio es `Send + Sync` cuando `P` lo es y puede
/// correr en el trabajador de `evaluate_bounded` (BEG-140),
/// no solo en el hilo llamante de `evaluate`.
pub struct TimingProvider<P: DecisionProvider> {
    inner: P,
    declared_ms: Mutex<Vec<f64>>,
    wall_ms: Mutex<Vec<f64>>,
    cost_units: AtomicU64,
}

fn lock_samples(samples: &Mutex<Vec<f64>>) -> std::sync::MutexGuard<'_, Vec<f64>> {
    samples.lock().unwrap_or_else(|e| e.into_inner())
}

impl<P: DecisionProvider> TimingProvider<P> {
    pub fn new(inner: P) -> Self {
        Self {
            inner,
            declared_ms: Mutex::new(Vec::new()),
            wall_ms: Mutex::new(Vec::new()),
            cost_units: AtomicU64::new(0),
        }
    }

    pub fn inner(&self) -> &P {
        &self.inner
    }

    pub fn declared_ms(&self) -> Vec<f64> {
        lock_samples(&self.declared_ms).clone()
    }

    pub fn wall_ms(&self) -> Vec<f64> {
        lock_samples(&self.wall_ms).clone()
    }

    pub fn cost_units(&self) -> u64 {
        self.cost_units.load(Ordering::Relaxed)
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
        lock_samples(&self.wall_ms).push(wall);
        let declared = outcome.answered_at_ms.saturating_sub(batch.issued_at_ms) as f64;
        lock_samples(&self.declared_ms).push(declared);
        self.cost_units
            .fetch_add(outcome.cost_units, Ordering::Relaxed);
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

/// Ejecutor acotado del corpus (BEG-142): la misma
/// contabilidad que `run_corpus` pero por la via con
/// presupuesto real de BEG-140 (`evaluate_bounded`) y con
/// lotes de `batch_size` preguntas (acotado a
/// `MAX_QUESTIONS_PER_BATCH`; `1` replica el agrupamiento
/// unitario de `run_corpus`). Los descartes se derivan por
/// lote —preguntas del lote menos candidatas menos
/// abstenciones aplicadas— de modo que un lote entero
/// descartado por plazo, revision o identidad cuenta todas
/// sus preguntas como `discarded` y la suma
/// `answered + abstained + discarded` es siempre el total
/// de items. Un proveedor que excede `budget` produce
/// timeouts declarados por lote, no bloqueos. El `estado`
/// devuelto es el generico `measured`; quien conozca la
/// naturaleza del transporte lo especializa (`measured_real`
/// o `measured_double`, ver `comparativa_jev`).
pub fn run_corpus_bounded<P>(
    provider: &Arc<TimingProvider<P>>,
    items: &[CorpusItem],
    batch_size: usize,
    budget: Duration,
) -> Result<ProviderMetrics, &'static str>
where
    P: DecisionProvider + Send + Sync + 'static,
{
    let size = batch_size.clamp(1, MAX_QUESTIONS_PER_BATCH);
    let by_id: BTreeMap<&str, &CorpusItem> =
        items.iter().map(|item| (item.id, item)).collect();
    let mut bool_samples: Vec<(f64, bool)> = Vec::new();
    let mut choice_correct = 0usize;
    let mut choice_brier_sum = 0.0f64;
    let mut choice_answered = 0usize;
    let mut score_error_sum = 0.0f64;
    let mut score_answered = 0usize;
    let mut answered = 0usize;
    let mut abstained = 0usize;
    let mut discarded = 0usize;
    for (batch_index, chunk) in items.chunks(size).enumerate() {
        let issued = 1_000_000u64 + (batch_index as u64) * 10_000;
        let batch = DecisionBatch {
            batch_id: format!("cmp-b{batch_index}"),
            expected_revision: 7,
            issued_at_ms: issued,
            deadline_ms: issued + 5_000,
            questions: chunk.iter().map(corpus_question).collect(),
        };
        let report = evaluate_bounded(Arc::clone(provider), &batch, budget)?;
        let answered_b = report.candidates.len();
        let abstained_b = report.counters.abstained as usize;
        discarded += chunk.len().saturating_sub(answered_b + abstained_b);
        answered += answered_b;
        abstained += abstained_b;
        for candidate in &report.candidates {
            let Some(item) = by_id.get(candidate.question_id.as_str()) else {
                continue;
            };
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

/// Un estado de metricas solo cuenta como evaluacion del
/// proveedor real con `measured_real` (BEG-142): un doble de
/// prueba (`measured_double`), un `measured` generico de
/// `run_corpus_bounded` y todo `NotRun` quedan fuera.
pub fn evaluacion_es_real(estado: &str) -> bool {
    estado == "measured_real"
}

/// Comparativa completa de BEG-142: metricas locales de
/// BEG-128 y metricas Jev en agrupamiento unitario y
/// agrupado, con las llamadas al transporte de cada modo.
#[derive(Clone, Debug, PartialEq)]
pub struct ComparativaJev {
    pub local: ProviderMetrics,
    pub jev_unitario: ProviderMetrics,
    pub jev_agrupado: ProviderMetrics,
    pub llamadas_unitario: usize,
    pub llamadas_agrupado: usize,
}

impl ComparativaJev {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"local\":{},\"jev_unitario\":{},\"jev_agrupado\":{},\"llamadas_unitario\":{},\"llamadas_agrupado\":{}}}",
            self.local.to_json(),
            self.jev_unitario.to_json(),
            self.jev_agrupado.to_json(),
            self.llamadas_unitario,
            self.llamadas_agrupado,
        )
    }
}

/// Ejecuta la comparativa del corpus contra el adaptador:
/// primero las decisiones locales equivalentes de BEG-128
/// (`run_corpus` inmediato), despues —solo si
/// `adapter.status()` es `Ready`— el corpus por la via
/// acotada en modo unitario (lotes de 1) y agrupado (un lote
/// por cada `MAX_QUESTIONS_PER_BATCH` preguntas), cada uno
/// con su envoltorio de medicion para no mezclar p95 ni
/// coste entre modos. Sin `Ready`, ambas metricas Jev son
/// `NotRun` con el motivo del adaptador y cero llamadas: la
/// comparativa nunca inventa una medicion remota. Con
/// `Ready`, el estado es `measured_real` si el transporte
/// declara `es_real()` y `measured_double` en caso
/// contrario; un error duro de la via acotada
/// (`proveedor_sin_respuesta`, `hilo_no_disponible`) degrada
/// ese modo a `NotRun` con ese motivo, no a metricas.
pub fn comparativa_jev<T>(
    adapter: Arc<JevAdapter<T>>,
    items: &[CorpusItem],
    budget: Duration,
) -> ComparativaJev
where
    T: JevTransport + Send + Sync + 'static,
{
    let local_provider = TimingProvider::new(LocalClassifierProvider::from_corpus(items));
    let local = run_corpus(&local_provider, items)
        .unwrap_or_else(|_| ProviderMetrics::not_run("local-classifier", 1, "error_local", items.len()));
    let status = adapter.status();
    if status != JevStatus::Ready {
        let reason = status.as_str();
        return ComparativaJev {
            local,
            jev_unitario: ProviderMetrics::not_run("jev", 1, reason, items.len()),
            jev_agrupado: ProviderMetrics::not_run("jev", 1, reason, items.len()),
            llamadas_unitario: 0,
            llamadas_agrupado: 0,
        };
    }
    let estado_medido = if adapter.es_real() {
        "measured_real"
    } else {
        "measured_double"
    };
    let correr = |batch_size: usize| {
        let timed = Arc::new(TimingProvider::new(Arc::clone(&adapter)));
        let antes = adapter.calls();
        let resultado = run_corpus_bounded(&timed, items, batch_size, budget);
        let llamadas = adapter.calls() - antes;
        let metricas = match resultado {
            Ok(mut metricas) => {
                metricas.estado = estado_medido.to_string();
                metricas
            }
            Err(motivo) => ProviderMetrics::not_run("jev", 1, motivo, items.len()),
        };
        (metricas, llamadas)
    };
    let (jev_unitario, llamadas_unitario) = correr(1);
    let (jev_agrupado, llamadas_agrupado) = correr(items.len());
    ComparativaJev {
        local,
        jev_unitario,
        jev_agrupado,
        llamadas_unitario,
        llamadas_agrupado,
    }
}

/// Estado Jev para el informe: sin adaptador listo no hay
/// medicion — `NotRun` con motivo, metricas a `null`. Con el
/// adaptador listo tampoco ejecuta el corpus (para eso esta
/// `comparativa_jev`, que necesita presupuesto y propiedad
/// compartida): declara `ready_sin_correr`, nunca un PASS.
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
        calls: AtomicUsize,
        last_payload: Mutex<String>,
    }

    impl DobleFielJev {
        fn new() -> Self {
            Self {
                calls: AtomicUsize::new(0),
                last_payload: Mutex::new(String::new()),
            }
        }

        fn last_payload(&self) -> String {
            self.last_payload.lock().expect("payload del doble").clone()
        }
    }

    impl JevTransport for DobleFielJev {
        fn configured(&self) -> bool {
            true
        }

        fn send(&self, payload_json: &str) -> Result<String, &'static str> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            *self.last_payload.lock().expect("payload del doble") =
                payload_json.to_string();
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
        let payload = adapter.transport.last_payload();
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

    // -- BEG-142: configuracion del operador, transporte real,
    // proyeccion BEG-141 por el adaptador y comparativa
    // acotada. Sin endpoint ni credenciales en este entorno,
    // todo lo real se prueba contra loopback o se declara
    // NOT_RUN; ningun doble cuenta como evaluacion real.

    fn config_partes(
        endpoint: Option<&str>,
        credential: Option<&str>,
        timeout: Option<&str>,
    ) -> Result<JevRealConfig, &'static str> {
        JevRealConfig::from_parts(endpoint, credential, timeout)
    }

    fn config_valida() -> JevRealConfig {
        config_partes(
            Some("https://jev.example.invalid/v1/decide"),
            Some("SEKRET-142-NO-MOSTRAR"),
            None,
        )
        .expect("configuracion de prueba valida")
    }

    #[test]
    fn config_real_valida_motivos_cerrados_y_redacta() {
        assert_eq!(config_partes(None, None, None).err(), Some("sin_endpoint"));
        assert_eq!(
            config_partes(Some(""), Some("k"), None).err(),
            Some("sin_endpoint")
        );
        for malo in [
            "jev.example.com",
            "http://jev.example.com/v1",
            "https://user@jev.example.com/v1",
            "https://jev.example.com/v1?key=x",
            "https://jev.example.com/v1#frag",
            "https://jev.example.com:99999/v1",
            "https://-bad.example.com/v1",
            "ftp://jev.example.com/v1",
            "https://jev.example.com/v1 con espacio",
        ] {
            assert_eq!(
                config_partes(Some(malo), Some("k"), None).err(),
                Some("endpoint_invalido"),
                "{malo}"
            );
        }
        for bueno in [
            "https://jev.example.com/v1/decide",
            "https://jev.example.com:8443",
            "http://127.0.0.1:8080/x",
            "http://localhost:9/x",
            "http://[::1]:9/x",
            "https://[2001:db8::1]/x",
        ] {
            assert!(
                config_partes(Some(bueno), Some("k"), None).is_ok(),
                "{bueno}"
            );
        }
        // El endpoint se contrasta antes que la credencial.
        assert_eq!(
            config_partes(Some("sin-esquema"), None, None).err(),
            Some("endpoint_invalido")
        );
        let ep = Some("https://jev.example.com/v1");
        assert_eq!(config_partes(ep, None, None).err(), Some("sin_credenciales"));
        assert_eq!(config_partes(ep, Some(""), None).err(), Some("sin_credenciales"));
        for mala in ["con espacio", "con\tsalto", "con\nsalto"] {
            assert_eq!(
                config_partes(ep, Some(mala), None).err(),
                Some("credencial_invalida"),
                "{mala:?}"
            );
        }
        for malo in ["abc", "99", "60001", "-5"] {
            assert_eq!(
                config_partes(ep, Some("k"), Some(malo)).err(),
                Some("timeout_invalido"),
                "{malo}"
            );
        }
        let ok = config_partes(ep, Some("SEKRET-142-NO-MOSTRAR"), Some("250"))
            .expect("config valida");
        assert_eq!(ok.endpoint(), "https://jev.example.com/v1");
        assert_eq!(ok.timeout_ms(), 250);
        assert!(ok.credential_present());
        let debug = format!("{ok:?}");
        assert!(debug.contains("jev.example.com"), "{debug}");
        assert!(!debug.contains("SEKRET-142"), "{debug}");
        let por_defecto = config_valida();
        assert_eq!(por_defecto.timeout_ms(), DEFAULT_JEV_TIMEOUT_MS);
    }

    #[cfg(not(feature = "jev-real"))]
    #[test]
    fn transporte_http_sin_feature_nunca_configurado() {
        // Sin compilar jev-real no hay cliente HTTP/TLS: el
        // transporte existe pero jamas se declara listo.
        let transport = HttpJevTransport::new(config_valida());
        assert!(!transport.configured());
        assert!(!transport.es_real());
        assert!(transport.credential_present());
        assert_eq!(transport.send("{}"), Err("transporte_no_configurado"));
        assert!(!format!("{transport:?}").contains("SEKRET-142"));
        let adapter = JevAdapter::desde_config_real(config_valida()).with_opt_in(true);
        assert_eq!(adapter.status().as_str(), "transporte_no_configurado");
        assert!(adapter.status().is_not_run());
        assert!(!adapter.es_real());
    }

    #[cfg(feature = "jev-real")]
    #[test]
    fn transporte_http_con_feature_configurado_sin_red() {
        let transport = HttpJevTransport::new(config_valida());
        assert!(transport.configured());
        assert!(transport.es_real());
        assert_eq!(transport.endpoint(), "https://jev.example.invalid/v1/decide");
        assert!(!format!("{transport:?}").contains("SEKRET-142"));
        // La configuracion real no es opt-in.
        let adapter = JevAdapter::desde_config_real(config_valida());
        assert_eq!(adapter.status().as_str(), "sin_opt_in");
        let listo = JevAdapter::desde_config_real(config_valida()).with_opt_in(true);
        assert_eq!(listo.status(), JevStatus::Ready);
        assert!(listo.es_real());
    }

    fn ids_de_payload(payload: &str) -> Vec<String> {
        let mut ids = Vec::new();
        let mut rest = payload;
        while let Some(pos) = rest.find("\"id\":\"") {
            let tail = &rest[pos..];
            if let Some(id) = string_after(tail, "id") {
                ids.push(id);
            }
            rest = &tail[1..];
        }
        ids
    }

    /// Servidor HTTP/1.1 de un solo uso sobre loopback real:
    /// lee la peticion completa (cabeceras + cuerpo segun
    /// Content-Length), la entrega por el canal y responde
    /// con el cuerpo que `cuerpo` construye desde la peticion.
    #[cfg(feature = "jev-real")]
    fn servidor_loopback_una_vez(
        estado: &'static str,
        cuerpo: impl FnOnce(&str) -> String + Send + 'static,
    ) -> (String, std::sync::mpsc::Receiver<String>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let puerto = listener.local_addr().expect("direccion").port();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .expect("timeout de lectura");
            let mut buf: Vec<u8> = Vec::new();
            let mut trozo = [0u8; 4096];
            loop {
                let n = stream.read(&mut trozo).expect("leer peticion");
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&trozo[..n]);
                let texto = String::from_utf8_lossy(&buf).to_lowercase();
                if let Some(cabecera_fin) = texto.find("\r\n\r\n") {
                    let content_length: usize = texto
                        .lines()
                        .find_map(|l| {
                            l.strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if buf.len() >= cabecera_fin + 4 + content_length {
                        break;
                    }
                }
            }
            let peticion = String::from_utf8_lossy(&buf).to_string();
            let _ = tx.send(peticion.clone());
            let cuerpo_http = cuerpo(&peticion);
            let respuesta = format!(
                "HTTP/1.1 {estado}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{cuerpo_http}",
                cuerpo_http.len()
            );
            stream.write_all(respuesta.as_bytes()).expect("escribir");
        });
        (format!("http://127.0.0.1:{puerto}/v1/decide"), rx)
    }

    #[cfg(feature = "jev-real")]
    fn cuerpo_jev_para(peticion: &str) -> String {
        let issued = int_after(peticion, "issued_at_ms").unwrap_or(0);
        let revision = int_after(peticion, "expected_revision").unwrap_or(7);
        let ids = ids_de_payload(peticion);
        let qid = ids.first().cloned().unwrap_or_else(|| "q".to_string());
        format!(
            "{{\"provider_id\":\"jev\",\"provider_version\":1,\"computed_revision\":{revision},\"answered_at_ms\":{},\"expires_at_ms\":{},\"cost_units\":3,\"answers\":[{{\"question_id\":\"{qid}\",\"outcome\":\"answered\",\"p_true_permille\":750,\"calibration_permille\":900}}]}}",
            issued + 120,
            issued + 60_000
        )
    }

    #[cfg(feature = "jev-real")]
    #[test]
    fn transporte_real_loopback_envia_payload_y_recibe_sobre() {
        // Cableado real de sockets: POST con
        // Authorization Bearer (la credencial NO va en el
        // cuerpo) y sobre Jev aplicado por `evaluate`.
        let (endpoint, rx) = servidor_loopback_una_vez("200 OK", |p| cuerpo_jev_para(p));
        let config = config_partes(
            Some(endpoint.as_str()),
            Some("SEKRET-142-NO-MOSTRAR"),
            Some("2000"),
        )
        .expect("config loopback");
        let transport = HttpJevTransport::new(config);
        assert!(transport.configured() && transport.es_real());
        let lote = batch_of(vec![question(
            "q-bool",
            "health.error_signal",
            QuestionKind::Bool,
        )]);
        let texto = transport.send(&jev_payload(&lote)).expect("envio real");
        assert!(texto.contains("\"provider_id\":\"jev\""), "{texto}");
        let peticion = rx.recv_timeout(Duration::from_secs(5)).expect("peticion");
        assert!(peticion.starts_with("POST "), "{peticion}");
        let baja = peticion.to_lowercase();
        assert!(
            baja.contains("authorization: bearer sekret-142-no-mostrar"),
            "{peticion}"
        );
        let (cabeceras, cuerpo) = peticion.split_once("\r\n\r\n").expect("separador");
        assert!(cabeceras.to_lowercase().contains("content-type: application/json"));
        assert!(cuerpo.contains("\"batch_id\":\"cmp-test\""), "{cuerpo}");
        assert!(!cuerpo.contains("SEKRET-142"), "la credencial no va en el cuerpo");

        // El adaptador completo sobre el transporte real.
        let (endpoint2, _rx2) =
            servidor_loopback_una_vez("200 OK", |p| cuerpo_jev_para(p));
        let config2 = config_partes(Some(endpoint2.as_str()), Some("otra-clave"), None)
            .expect("config loopback 2");
        let adapter = JevAdapter::desde_config_real(config2).with_opt_in(true);
        assert_eq!(adapter.status(), JevStatus::Ready);
        let informe = evaluate(&adapter, &lote, 2_000).unwrap();
        assert_eq!(informe.candidates.len(), 1, "{informe:?}");
        assert_eq!(informe.counters.cost_units, 3);
        assert_eq!(adapter.calls(), 1);
    }

    #[cfg(feature = "jev-real")]
    #[test]
    fn transporte_real_loopback_500_y_puerto_cerrado_fallan_cerrado() {
        let (endpoint, _rx) = servidor_loopback_una_vez("500 Error", |_| "boom".to_string());
        let config = config_partes(Some(endpoint.as_str()), Some("k"), Some("2000"))
            .expect("config loopback");
        let transport = HttpJevTransport::new(config);
        assert_eq!(transport.send("{}"), Err("http_error"));

        // HTTPS a un puerto cerrado: error de conexion o
        // plazo, nunca un sobre inventado ni un panic.
        let puerto = {
            let oyente = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
            oyente.local_addr().expect("dir").port()
        };
        let cerrado = format!("https://127.0.0.1:{puerto}/v1/decide");
        let config = config_partes(Some(cerrado.as_str()), Some("k"), Some("300"))
            .expect("config https cerrado");
        let adapter =
            JevAdapter::desde_config_real(config).with_opt_in(true);
        let lote = batch_of(vec![question(
            "q-bool",
            "health.error_signal",
            QuestionKind::Bool,
        )]);
        let sobre = adapter.decide(&lote);
        assert!(matches!(
            sobre.answers[0].outcome,
            QuestionOutcome::Abstained { .. }
        ));
        assert_eq!(adapter.calls(), 1);
    }

    fn capsula_beg142() -> Capsule {
        use crate::capsule::CapsuleItem;
        use crate::situation::{Situation, SubjectKey};
        let propio = SubjectKey {
            app_name: "app-a".to_string(),
            window_id: "win-1".to_string(),
            pid: 4242,
            generation: 777,
        };
        Capsule {
            session_instance: "sess-a".to_string(),
            subject: Some(propio.clone()),
            identity_unverifiable: None,
            revision: 7,
            items: vec![CapsuleItem {
                reference: "x-own".to_string(),
                kind: "error",
                level: Some(ObservationLevel::Observed),
                basis: crate::ontology::BasisRef::source("health.trace_spans"),
                absent_reason: None,
                subject: Some(propio),
                summary: format!(
                    "\"name\":{},\"attribution_level\":\"deduced\"",
                    crate::evidence::json_string("pago.error.timeout")
                ),
                detail: format!(
                    "\"service\":{},\"duration_ns\":999",
                    crate::evidence::json_string("SENTINEL-SVC-142")
                ),
            }],
            items_truncated: 0,
            raw_context_bytes: 10_000,
            situation: Situation::new().snapshot(),
        }
    }

    fn lote_proyectado() -> DecisionBatch {
        batch_of(vec![DecisionQuestion {
            id: "q-bool".to_string(),
            ask: crate::decision::DecisionAsk {
                rule_id: "health.error_signal".to_string(),
                kind: QuestionKind::Bool,
            },
            context: Some(crate::decision::CapsuleContextRef {
                reference: "x-own".to_string(),
                level: ObservationLevel::Observed,
                basis: crate::ontology::BasisRef::source("health.trace_spans"),
            }),
        }])
    }

    #[test]
    fn proyeccion_beg141_via_adaptador_solo_minima_autorizada() {
        let auth =
            SessionExpansionAuthorization::for_session("sess-a").expect("sesion valida");
        let adapter = ready_double_adapter()
            .with_semantic_projection(capsula_beg142(), Some(auth));
        let _ = adapter.decide(&lote_proyectado());
        let payload = adapter.transport.last_payload();
        assert!(payload.contains("\"projection\""), "{payload}");
        assert!(payload.contains("\"expanded\":true"), "{payload}");
        assert!(payload.contains("\"error.timeout\""), "{payload}");
        assert!(payload.contains("\"attributed\""), "{payload}");
        assert!(payload.contains("\"duration_ns\":999"), "{payload}");
        for prohibido in ["SENTINEL-SVC-142", "pago", "SEKRET", "\"label\"", "\"features\""] {
            assert!(!payload.contains(prohibido), "filtra {prohibido}: {payload}");
        }

        // Sin autorizacion de la sesion: solo la referencia
        // opaca (expanded:false), como contrato de BEG-141.
        let sin_auth = ready_double_adapter()
            .with_semantic_projection(capsula_beg142(), None);
        let _ = sin_auth.decide(&lote_proyectado());
        let payload = sin_auth.transport.last_payload();
        assert!(payload.contains("\"expanded\":false"), "{payload}");
        assert!(payload.contains("sin_autorizacion"), "{payload}");
        assert!(!payload.contains("\"category\""), "{payload}");
        assert!(!payload.contains("SENTINEL-SVC-142"), "{payload}");
    }

    /// Doble contador para la comparativa: responde a cada
    /// id del payload en el formato de cableado (bool 750),
    /// con coste 1 por pregunta. Etiquetado doble: su
    /// `es_real()` es el defecto `false`.
    struct DobleContador {
        llamadas: AtomicUsize,
    }

    impl JevTransport for DobleContador {
        fn configured(&self) -> bool {
            true
        }

        fn send(&self, payload_json: &str) -> Result<String, &'static str> {
            self.llamadas.fetch_add(1, Ordering::Relaxed);
            let issued = int_after(payload_json, "issued_at_ms").unwrap_or(0);
            let revision = int_after(payload_json, "expected_revision").unwrap_or(7);
            let ids = ids_de_payload(payload_json);
            let answers: Vec<String> = ids
                .iter()
                .map(|id| {
                    format!(
                        "{{\"question_id\":{},\"outcome\":\"answered\",\"p_true_permille\":750}}",
                        crate::evidence::json_string(id)
                    )
                })
                .collect();
            Ok(format!(
                "{{\"provider_id\":\"jev\",\"provider_version\":1,\"computed_revision\":{revision},\"answered_at_ms\":{},\"expires_at_ms\":{},\"cost_units\":{},\"answers\":[{}]}}",
                issued + 40,
                issued + 60_000,
                ids.len(),
                answers.join(",")
            ))
        }
    }

    #[test]
    fn comparativa_not_run_sin_opt_in_no_llama_al_transporte() {
        let items = corpus();
        let adapter = Arc::new(JevAdapter::new(UnconfiguredTransport));
        let comp = comparativa_jev(adapter.clone(), &items, Duration::from_secs(5));
        println!("COMP142-NOTRUN {}", comp.to_json());
        assert_eq!(comp.local.estado, "measured");
        assert_eq!(comp.local.items, 28);
        assert_eq!(comp.jev_unitario.estado, "sin_opt_in");
        assert_eq!(comp.jev_agrupado.estado, "sin_opt_in");
        assert_eq!(comp.jev_unitario.brier, None);
        assert_eq!(comp.jev_agrupado.p95_wall_ms, None);
        assert_eq!(comp.llamadas_unitario, 0);
        assert_eq!(comp.llamadas_agrupado, 0);
        assert_eq!(adapter.calls(), 0);
        assert!(!evaluacion_es_real(&comp.jev_unitario.estado));
    }

    #[test]
    fn comparativa_con_doble_mide_agrupamiento_y_no_es_real() {
        let items = corpus();
        let adapter = Arc::new(
            JevAdapter::new(DobleContador {
                llamadas: AtomicUsize::new(0),
            })
            .with_opt_in(true)
            .with_credential_present(true)
            .with_endpoint_configured(true),
        );
        assert!(!adapter.es_real());
        let comp = comparativa_jev(
            Arc::clone(&adapter),
            &items,
            Duration::from_secs(5),
        );
        println!("COMP142-DOBLE {}", comp.to_json());
        assert_eq!(comp.local.estado, "measured");
        assert_eq!(comp.local.cost_units, 0);
        for medico in [&comp.jev_unitario, &comp.jev_agrupado] {
            assert_eq!(medico.estado, "measured_double", "{medico:?}");
            assert!(!evaluacion_es_real(&medico.estado));
            assert_eq!(medico.items, 28);
            assert_eq!(
                medico.answered + medico.abstained + medico.discarded,
                28,
                "{medico:?}"
            );
            assert_eq!(medico.bool_items_answered, 14, "{medico:?}");
            assert_eq!(medico.cost_units, 28, "{medico:?}");
            assert_eq!(medico.p95_declared_ms, Some(40.0), "{medico:?}");
            assert!(medico.p95_wall_ms.is_some(), "{medico:?}");
        }
        assert_eq!(comp.llamadas_unitario, 28);
        assert_eq!(comp.llamadas_agrupado, 1);
        assert_eq!(adapter.calls(), 29);
    }

    /// Doble lento: duerme en `send` para probar el timeout
    /// declarado de la via acotada sin bloquear al consumidor.
    struct DobleLento {
        retardo: Duration,
    }

    impl JevTransport for DobleLento {
        fn configured(&self) -> bool {
            true
        }

        fn send(&self, payload_json: &str) -> Result<String, &'static str> {
            std::thread::sleep(self.retardo);
            let issued = int_after(payload_json, "issued_at_ms").unwrap_or(0);
            let ids = ids_de_payload(payload_json);
            let answers: Vec<String> = ids
                .iter()
                .map(|id| {
                    format!(
                        "{{\"question_id\":{},\"outcome\":\"answered\",\"p_true_permille\":750}}",
                        crate::evidence::json_string(id)
                    )
                })
                .collect();
            Ok(format!(
                "{{\"provider_id\":\"jev\",\"provider_version\":1,\"computed_revision\":7,\"answered_at_ms\":{},\"expires_at_ms\":{},\"cost_units\":{},\"answers\":[{}]}}",
                issued + 40,
                issued + 60_000,
                ids.len(),
                answers.join(",")
            ))
        }
    }

    #[test]
    fn corpus_bounded_timeout_declarado_no_bloquea() {
        let items = corpus();
        let adapter = JevAdapter::new(DobleLento {
            retardo: Duration::from_millis(300),
        })
        .with_opt_in(true)
        .with_credential_present(true)
        .with_endpoint_configured(true);
        let timed = Arc::new(TimingProvider::new(adapter));
        let inicio = Instant::now();
        let metricas = run_corpus_bounded(
            &timed,
            &items[..1],
            1,
            Duration::from_millis(30),
        )
        .expect("timeout declarado, no error duro");
        assert!(
            inicio.elapsed() < Duration::from_millis(250),
            "el consumidor no espera al proveedor lento"
        );
        assert_eq!(metricas.estado, "measured");
        assert_eq!(metricas.answered, 0);
        assert_eq!(metricas.discarded, 1);
        assert_eq!(
            metricas.answered + metricas.abstained + metricas.discarded,
            1
        );
    }
}
