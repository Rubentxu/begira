//! Percepcion especializada bajo demanda (BEG-132):
//! adaptadores opcionales OCR, OmniParser y Dexter que solo
//! se consultan cuando la via semantica no llega.
//!
//! Primera linea de percepcion: lo semantico manda. DOM/AX
//! (`ax.rs`), AT-SPI (`atspi.rs`) y el catalogo WebMCP
//! (`webmcp.rs`, que nunca ejecuta) describen la UI con
//! nombre calculado y rol exactos; donde esa cobertura
//! cubre el objetivo, ningun adaptador especializado se
//! consulta (contado en `semantic_first_skips`, coste cero).
//! Solo el Canvas y la UI sin semantica —donde no hay nodos
//! que resolver— hacen elegible la percepcion especializada,
//! y solo bajo demanda explicita de una pregunta tipada.
//!
//! Cada adaptador es un proveedor mas del contrato
//! `DecisionProvider` (BEG-127): responde un lote tipado
//! (eleccion de texto leido, localizacion de un elemento,
//! booleano de resultado visible) con distribucion,
//! version, revision, TTL, coste y abstencion, y su salida
//! es un candidato **deducido** con base registrada
//! (`decision.<proveedor>@v<version>`), `verified:false` y
//! `permission:false`. Ninguna percepcion concede permiso
//! de actuacion: ni siquiera el turno delegado (BEG-022)
//! se toca desde aqui.
//!
//! Sin modelo el nucleo no falla (degradacion declarada,
//! patron BEG-119): sin adaptador configurado, la ruta es
//! `absent_declared` con su motivo y la via semantica sigue
//! operando; sin presupuesto compartido queda, igual. El
//! presupuesto GPU/CPU es uno solo para los tres adaptadores
//! y se cobra aunque el adaptador sea un doble.
//!
//! Ningun modelo real se descarga ni se requiere en esta
//! tarea: los adaptadores son dobles fieles y etiquetados
//! como tales en su base registrada (`ocr-double`,
//! `omniparser-double`, `dexter-double`), alimentados por
//! entradas declaradas por referencia de capsula. La via
//! real de OCR solo se mide donde un runtime ya presente en
//! la maquina lo permite ([`recognize_with_tesseract`],
//! transitorio: la imagen no se retiene, al contrario que
//! la regla de la superficie visual de BEG-130 —deltas y
//! hashes consentidos, sin pixeles retenidos por defecto—).
//! OmniParser y Dexter reales quedan `NOT_RUN` declarados
//! por adaptador en la sonda: jamas un PASS sin modelo.
//!
//! Superficie publica: el motor puro ([`PerceptionGate`],
//! proveedores doble, presupuesto compartido, busqueda
//! semantica exacta) y la sonda `begira perception`
//! (presencia de runtime OCR y estados declarados). Sin
//! dependencias nuevas; sin red; sin texto libre en las
//! preguntas (solo referencias de capsula con nivel+base).

#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crate::atspi::NodeObservation;
use crate::ax::ControlInspection;
use crate::decision::{
    evaluate, AbstainReason, AnswerValue, BatchOutcome, Calibration, DecisionBatch,
    DecisionProvider, EvaluationReport, Permille, QuestionAnswer, QuestionKind, QuestionOutcome,
};
use crate::evidence::json_string;

/// Esquema propio de los informes de percepcion. Sin literal
/// de tarea en el payload (contrato BEG-113).
pub const PERCEPTION_SCHEMA: &str = "begira-perception";
/// Version del esquema de informe emitido aqui.
pub const PERCEPTION_SCHEMA_VERSION: u32 = 1;

/// Confianza minima (permilles) para aplicar una respuesta
/// especializada: por debajo, el adaptador se abstiene y la
/// incertidumbre queda intacta, nunca rellenada.
pub const MIN_CONFIDENCE_PERMILLE: u32 = 600;

/// Presupuesto GPU por defecto del conjunto (unidades
/// declaradas por llamada, compartidas por los tres
/// adaptadores).
pub const DEFAULT_MAX_GPU_UNITS: u64 = 64;
/// Presupuesto CPU por defecto del conjunto.
pub const DEFAULT_MAX_CPU_UNITS: u64 = 64;

// ---------------------------------------------------------------------------
// Via semantica: primera linea. Busqueda exacta por rol+nombre sobre las
// observaciones ya tipadas de AX y AT-SPI; el Canvas no tiene nodos, asi
// que aqui su precision es cero por construccion (ausencia declarada,
// nunca un nombre inventado: contrato de `ax.rs`).
// ---------------------------------------------------------------------------

/// Fuente semantica declarada de una observacion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SemanticSource {
    DomAx,
    AtSpi,
    WebMcp,
    Canvas,
    None,
}

impl SemanticSource {
    pub fn label(self) -> &'static str {
        match self {
            SemanticSource::DomAx => "dom_ax",
            SemanticSource::AtSpi => "atspi",
            SemanticSource::WebMcp => "webmcp",
            SemanticSource::Canvas => "canvas",
            SemanticSource::None => "none",
        }
    }

    /// Fuentes con vocabulario semantico (nodos con rol y
    /// nombre) frente a superficie pintada sin nodos.
    pub fn is_semantic(self) -> bool {
        matches!(
            self,
            SemanticSource::DomAx | SemanticSource::AtSpi | SemanticSource::WebMcp
        )
    }
}

/// Cobertura semantica declarada para el objetivo preguntado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SemanticObservation {
    pub source: SemanticSource,
    pub covers_target: bool,
}

impl SemanticObservation {
    /// Solo una fuente semantica que declara cubrir el
    /// objetivo exime de la percepcion especializada: un
    /// Canvas que afirmara cubrir no cubre (sin nodos no hay
    /// a quien resolver), y se trata como no cubierto.
    pub fn is_covering(&self) -> bool {
        self.source.is_semantic() && self.covers_target
    }
}

/// Busqueda semantica exacta en AX: rol y nombre calculados
/// iguales al objetivo. Un control sin nombre declarado
/// (`ax.rs`: `name: None`) nunca resuelve un objetivo con
/// nombre; un objetivo sin nombre solo resuelve por rol
/// entre controles tambien sin nombre declarado.
pub fn semantic_find<'a>(
    nodes: &'a [ControlInspection],
    role: &str,
    name: Option<&str>,
) -> Option<&'a ControlInspection> {
    nodes
        .iter()
        .find(|n| n.role == role && n.name.as_deref() == name)
}

/// Busqueda semantica exacta en AT-SPI: mismo criterio sobre
/// la observacion tipada de `atspi.rs`.
pub fn semantic_find_atspi<'a>(
    nodes: &'a [NodeObservation],
    role: &str,
    name: Option<&str>,
) -> Option<&'a NodeObservation> {
    nodes
        .iter()
        .find(|n| n.role == role && n.name.as_deref() == name)
}

// ---------------------------------------------------------------------------
// Presupuesto compartido GPU/CPU: un solo libro para los tres adaptadores.
// Se cobra por llamada declarada ANTES de consultar al proveedor, y se
// cobra igual aunque sea un doble: sin hueco, la ruta degrada a ausente
// declarado en vez de llamar. El `cost_units` del sobre de BEG-127 lleva
// las mismas unidades (gpu+cpu de la llamada), declaradas una sola vez.
// ---------------------------------------------------------------------------

/// Libro de presupuesto compartido (GPU y CPU) de la
/// percepcion especializada. Interior mutable acotado a los
/// contadores: sin retencion de payloads.
#[derive(Debug)]
pub struct SharedBudget {
    max_gpu_units: u64,
    max_cpu_units: u64,
    gpu_used: Cell<u64>,
    cpu_used: Cell<u64>,
    rejected_calls: Cell<u64>,
}

/// Fotografia del presupuesto para informes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BudgetSnapshot {
    pub gpu_used: u64,
    pub gpu_max: u64,
    pub cpu_used: u64,
    pub cpu_max: u64,
    pub rejected_calls: u64,
}

impl SharedBudget {
    pub fn new(max_gpu_units: u64, max_cpu_units: u64) -> Self {
        Self {
            max_gpu_units,
            max_cpu_units,
            gpu_used: Cell::new(0),
            cpu_used: Cell::new(0),
            rejected_calls: Cell::new(0),
        }
    }

    pub fn with_defaults() -> Self {
        Self::new(DEFAULT_MAX_GPU_UNITS, DEFAULT_MAX_CPU_UNITS)
    }

    /// Cobra una llamada si cabe en ambos ejes; si no cabe,
    /// no cobra nada y cuenta el rechazo.
    pub fn try_charge(&self, gpu_units: u64, cpu_units: u64) -> bool {
        let gpu_ok = self.gpu_used.get().saturating_add(gpu_units) <= self.max_gpu_units;
        let cpu_ok = self.cpu_used.get().saturating_add(cpu_units) <= self.max_cpu_units;
        if gpu_ok && cpu_ok {
            self.gpu_used.set(self.gpu_used.get() + gpu_units);
            self.cpu_used.set(self.cpu_used.get() + cpu_units);
            true
        } else {
            self.rejected_calls.set(self.rejected_calls.get() + 1);
            false
        }
    }

    pub fn snapshot(&self) -> BudgetSnapshot {
        BudgetSnapshot {
            gpu_used: self.gpu_used.get(),
            gpu_max: self.max_gpu_units,
            cpu_used: self.cpu_used.get(),
            cpu_max: self.max_cpu_units,
            rejected_calls: self.rejected_calls.get(),
        }
    }

    pub fn to_json(&self) -> String {
        let s = self.snapshot();
        format!(
            "{{\"gpu_used\":{},\"gpu_max\":{},\"cpu_used\":{},\"cpu_max\":{},\"rejected_calls\":{}}}",
            s.gpu_used, s.gpu_max, s.cpu_used, s.cpu_max, s.rejected_calls
        )
    }
}

// ---------------------------------------------------------------------------
// Adaptadores: tres dobles fieles y etiquetados tras el mismo contrato.
// Ninguno descarga ni requiere un modelo real en esta tarea. Sus entradas
// declaradas viajan por referencia de capsula (BEG-124/127), nunca como
// pixeles retenidos: lo que entra aqui son tokens, cajas y senales ya
// reducidos, como los hashes por tile de BEG-130.
// ---------------------------------------------------------------------------

/// Identidad del doble OCR (etiquetado como tal en su base).
pub const OCR_DOUBLE_PROVIDER_ID: &str = "ocr-double";
/// Version del doble OCR.
pub const OCR_DOUBLE_PROVIDER_VERSION: u32 = 1;
/// Identidad del doble OmniParser (grounding visual).
pub const OMNIPARSER_DOUBLE_PROVIDER_ID: &str = "omniparser-double";
/// Version del doble OmniParser.
pub const OMNIPARSER_DOUBLE_PROVIDER_VERSION: u32 = 1;
/// Identidad del doble Dexter (verificacion de resultado).
pub const DEXTER_DOUBLE_PROVIDER_ID: &str = "dexter-double";
/// Version del doble Dexter.
pub const DEXTER_DOUBLE_PROVIDER_VERSION: u32 = 1;

/// Coste OCR por llamada: sin GPU (reconocimiento por CPU,
/// como el tesseract local medido) y 1 unidad CPU declarada.
pub const OCR_GPU_UNITS: u64 = 0;
pub const OCR_CPU_UNITS: u64 = 1;
/// Coste OmniParser por llamada: modelo visual, GPU.
pub const OMNIPARSER_GPU_UNITS: u64 = 8;
pub const OMNIPARSER_CPU_UNITS: u64 = 1;
/// Coste Dexter por llamada: modelo visual, GPU.
pub const DEXTER_GPU_UNITS: u64 = 6;
pub const DEXTER_CPU_UNITS: u64 = 1;

/// Clase de adaptador especializado y su coste declarado por
/// llamada (unidades GPU/CPU estimadas de su clase de modelo;
/// el doble cobra las mismas: el presupuesto no distingue).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdapterKind {
    Ocr,
    OmniParser,
    Dexter,
}

impl AdapterKind {
    pub fn label(self) -> &'static str {
        match self {
            AdapterKind::Ocr => "ocr",
            AdapterKind::OmniParser => "omniparser",
            AdapterKind::Dexter => "dexter",
        }
    }

    /// Identidad del proveedor doble de esta clase (la misma
    /// que su base registrada `decision.<id>@v1`).
    pub fn double_provider_id(self) -> &'static str {
        match self {
            AdapterKind::Ocr => OCR_DOUBLE_PROVIDER_ID,
            AdapterKind::OmniParser => OMNIPARSER_DOUBLE_PROVIDER_ID,
            AdapterKind::Dexter => DEXTER_DOUBLE_PROVIDER_ID,
        }
    }

    pub fn gpu_units(self) -> u64 {
        match self {
            AdapterKind::Ocr => OCR_GPU_UNITS,
            AdapterKind::OmniParser => OMNIPARSER_GPU_UNITS,
            AdapterKind::Dexter => DEXTER_GPU_UNITS,
        }
    }

    pub fn cpu_units(self) -> u64 {
        match self {
            AdapterKind::Ocr => OCR_CPU_UNITS,
            AdapterKind::OmniParser => OMNIPARSER_CPU_UNITS,
            AdapterKind::Dexter => DEXTER_CPU_UNITS,
        }
    }

    /// Coste total en unidades del sobre de BEG-127.
    pub fn cost_units(self) -> u64 {
        self.gpu_units() + self.cpu_units()
    }
}

/// Token reconocido declarado para una referencia: texto y
/// confianza en permilles (la confianza del reconocimiento,
/// no una calibracion del proveedor: por eso los dobles
/// declaran `Calibration::Unknown`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OcrToken {
    pub text: String,
    pub confidence: Permille,
}

fn abstain(reason: AbstainReason) -> QuestionOutcome {
    QuestionOutcome::Abstained { reason }
}

fn answered(value: AnswerValue) -> QuestionOutcome {
    QuestionOutcome::Answered {
        value,
        calibration: Calibration::Unknown,
    }
}

/// Doble OCR etiquetado: reparte 1000 permilles entre las
/// opciones declaradas segun los tokens reconocidos para la
/// referencia preguntada. Sin contexto, sin tokens o con la
/// mejor coincidencia bajo [`MIN_CONFIDENCE_PERMILLE`], se
/// abstiene. Cuenta llamadas y preguntas (Cell, sin estado
/// entre evaluaciones salvo sus entradas declaradas).
#[derive(Debug)]
pub struct OcrDoubleProvider {
    inputs: RefCell<BTreeMap<String, Vec<OcrToken>>>,
    latency_ms: u64,
    ttl_ms: u64,
    calls: Cell<usize>,
    questions_seen: Cell<usize>,
}

impl OcrDoubleProvider {
    pub fn new() -> Self {
        Self {
            inputs: RefCell::new(BTreeMap::new()),
            latency_ms: 0,
            ttl_ms: 60_000,
            calls: Cell::new(0),
            questions_seen: Cell::new(0),
        }
    }

    pub fn with_latency_ms(mut self, latency_ms: u64) -> Self {
        self.latency_ms = latency_ms;
        self
    }

    /// Entrada declarada: tokens reconocidos de la imagen de
    /// la referencia dada (en el doble, guion de prueba; en
    /// una via real, la salida transitoria del reconocimiento).
    pub fn declare(self, reference: &str, tokens: Vec<OcrToken>) -> Self {
        self.inputs
            .borrow_mut()
            .insert(reference.to_string(), tokens);
        self
    }

    pub fn declare_ref(&self, reference: &str, tokens: Vec<OcrToken>) {
        self.inputs
            .borrow_mut()
            .insert(reference.to_string(), tokens);
    }

    pub fn calls(&self) -> usize {
        self.calls.get()
    }

    pub fn questions_seen(&self) -> usize {
        self.questions_seen.get()
    }
}

impl Default for OcrDoubleProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl DecisionProvider for OcrDoubleProvider {
    fn provider_id(&self) -> &str {
        OCR_DOUBLE_PROVIDER_ID
    }

    fn provider_version(&self) -> u32 {
        OCR_DOUBLE_PROVIDER_VERSION
    }

    fn decide(&self, batch: &DecisionBatch) -> BatchOutcome {
        self.calls.set(self.calls.get() + 1);
        self.questions_seen
            .set(self.questions_seen.get() + batch.questions.len());
        let inputs = self.inputs.borrow();
        let mut answers: Vec<QuestionAnswer> = Vec::with_capacity(batch.questions.len());
        for question in &batch.questions {
            let outcome = match (&question.ask.kind, &question.context) {
                (QuestionKind::Choice { options }, Some(context)) => match inputs
                    .get(&context.reference)
                {
                    None => abstain(AbstainReason::InsufficientContext),
                    Some(tokens) => {
                        // Confianza de cada opcion declarada (0 si no reconocida).
                        let scores: Vec<u32> = options
                            .iter()
                            .map(|option| {
                                tokens
                                    .iter()
                                    .filter(|t| &t.text == option)
                                    .map(|t| t.confidence.value())
                                    .max()
                                    .unwrap_or(0)
                            })
                            .collect();
                        let best = scores.iter().copied().max().unwrap_or(0);
                        if best < MIN_CONFIDENCE_PERMILLE {
                            abstain(AbstainReason::InsufficientContext)
                        } else {
                            let total: u32 = scores.iter().sum();
                            let mut remainders: Vec<u32> = scores
                                .iter()
                                .map(|s| if total > 0 { s * 1000 / total } else { 0 })
                                .collect();
                            let assigned: u32 = remainders.iter().sum();
                            if assigned < 1000 {
                                if let Some(pos) = scores.iter().position(|s| *s == best) {
                                    remainders[pos] += 1000 - assigned;
                                }
                            }
                            answered(AnswerValue::Choice {
                                distribution: options
                                    .iter()
                                    .cloned()
                                    .zip(remainders)
                                    .map(|(option, p)| {
                                        (
                                            option,
                                            Permille::new(p)
                                                .expect("reparto acotado a 1000 por construccion"),
                                        )
                                    })
                                    .collect(),
                            })
                        }
                    }
                },
                _ => abstain(AbstainReason::OutOfScope),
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
            cost_units: AdapterKind::Ocr.cost_units(),
            answers,
        }
    }
}

/// Caja candidata declarada (grounding): centro en
/// permilles del marco y confianza de la caja.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroundingBox {
    pub x: Permille,
    pub y: Permille,
    pub confidence: Permille,
}

/// Doble OmniParser etiquetado: elige la caja candidata de
/// mayor confianza para la referencia preguntada y responde
/// su centro como `Locate`. Sin contexto, sin cajas o con la
/// mejor bajo [`MIN_CONFIDENCE_PERMILLE`], se abstiene: una
/// localizacion inventada seria peor que ninguna.
#[derive(Debug)]
pub struct OmniParserDoubleProvider {
    inputs: RefCell<BTreeMap<String, Vec<GroundingBox>>>,
    latency_ms: u64,
    ttl_ms: u64,
    calls: Cell<usize>,
    questions_seen: Cell<usize>,
}

impl OmniParserDoubleProvider {
    pub fn new() -> Self {
        Self {
            inputs: RefCell::new(BTreeMap::new()),
            latency_ms: 0,
            ttl_ms: 60_000,
            calls: Cell::new(0),
            questions_seen: Cell::new(0),
        }
    }

    pub fn with_latency_ms(mut self, latency_ms: u64) -> Self {
        self.latency_ms = latency_ms;
        self
    }

    pub fn declare(self, reference: &str, boxes: Vec<GroundingBox>) -> Self {
        self.inputs
            .borrow_mut()
            .insert(reference.to_string(), boxes);
        self
    }

    pub fn declare_ref(&self, reference: &str, boxes: Vec<GroundingBox>) {
        self.inputs
            .borrow_mut()
            .insert(reference.to_string(), boxes);
    }

    pub fn calls(&self) -> usize {
        self.calls.get()
    }

    pub fn questions_seen(&self) -> usize {
        self.questions_seen.get()
    }
}

impl Default for OmniParserDoubleProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl DecisionProvider for OmniParserDoubleProvider {
    fn provider_id(&self) -> &str {
        OMNIPARSER_DOUBLE_PROVIDER_ID
    }

    fn provider_version(&self) -> u32 {
        OMNIPARSER_DOUBLE_PROVIDER_VERSION
    }

    fn decide(&self, batch: &DecisionBatch) -> BatchOutcome {
        self.calls.set(self.calls.get() + 1);
        self.questions_seen
            .set(self.questions_seen.get() + batch.questions.len());
        let inputs = self.inputs.borrow();
        let mut answers: Vec<QuestionAnswer> = Vec::with_capacity(batch.questions.len());
        for question in &batch.questions {
            let outcome = match (&question.ask.kind, &question.context) {
                (QuestionKind::Locate, Some(context)) => {
                    let best = inputs.get(&context.reference).and_then(|boxes| {
                        boxes.iter().max_by_key(|b| b.confidence.value()).copied()
                    });
                    match best {
                        Some(box_) if box_.confidence.value() >= MIN_CONFIDENCE_PERMILLE => {
                            answered(AnswerValue::Locate {
                                x: box_.x,
                                y: box_.y,
                            })
                        }
                        _ => abstain(AbstainReason::InsufficientContext),
                    }
                }
                _ => abstain(AbstainReason::OutOfScope),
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
            cost_units: AdapterKind::OmniParser.cost_units(),
            answers,
        }
    }
}

/// Doble Dexter etiquetado: veredicto booleano probabilistico
/// («el resultado esperado es visible») desde la senal
/// declarada por referencia, en permilles. Sin contexto o
/// sin senal declarada, se abstiene; con senal en la zona
/// gris central ([`MIN_CONFIDENCE_PERMILLE`]..=1000-
/// `MIN_CONFIDENCE_PERMILLE` en cualquier extremo) tambien:
/// un verificador que duda no debe fingir certeza.
#[derive(Debug)]
pub struct DexterDoubleProvider {
    inputs: RefCell<BTreeMap<String, Permille>>,
    latency_ms: u64,
    ttl_ms: u64,
    calls: Cell<usize>,
    questions_seen: Cell<usize>,
}

impl DexterDoubleProvider {
    pub fn new() -> Self {
        Self {
            inputs: RefCell::new(BTreeMap::new()),
            latency_ms: 0,
            ttl_ms: 60_000,
            calls: Cell::new(0),
            questions_seen: Cell::new(0),
        }
    }

    pub fn with_latency_ms(mut self, latency_ms: u64) -> Self {
        self.latency_ms = latency_ms;
        self
    }

    /// Senal declarada: probabilidad (permilles) de que el
    /// resultado esperado sea el visible en la referencia.
    pub fn declare(self, reference: &str, p_visible: Permille) -> Self {
        self.inputs
            .borrow_mut()
            .insert(reference.to_string(), p_visible);
        self
    }

    pub fn declare_ref(&self, reference: &str, p_visible: Permille) {
        self.inputs
            .borrow_mut()
            .insert(reference.to_string(), p_visible);
    }

    pub fn calls(&self) -> usize {
        self.calls.get()
    }

    pub fn questions_seen(&self) -> usize {
        self.questions_seen.get()
    }
}

impl Default for DexterDoubleProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl DecisionProvider for DexterDoubleProvider {
    fn provider_id(&self) -> &str {
        DEXTER_DOUBLE_PROVIDER_ID
    }

    fn provider_version(&self) -> u32 {
        DEXTER_DOUBLE_PROVIDER_VERSION
    }

    fn decide(&self, batch: &DecisionBatch) -> BatchOutcome {
        self.calls.set(self.calls.get() + 1);
        self.questions_seen
            .set(self.questions_seen.get() + batch.questions.len());
        let inputs = self.inputs.borrow();
        let mut answers: Vec<QuestionAnswer> = Vec::with_capacity(batch.questions.len());
        for question in &batch.questions {
            let outcome = match (&question.ask.kind, &question.context) {
                (QuestionKind::Bool, Some(context)) => match inputs.get(&context.reference) {
                    Some(&p) => {
                        let v = p.value();
                        let decisive =
                            v >= MIN_CONFIDENCE_PERMILLE || v <= 1000 - MIN_CONFIDENCE_PERMILLE;
                        if decisive {
                            answered(AnswerValue::Bool { p_true: p })
                        } else {
                            abstain(AbstainReason::InsufficientContext)
                        }
                    }
                    None => abstain(AbstainReason::InsufficientContext),
                },
                _ => abstain(AbstainReason::OutOfScope),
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
            cost_units: AdapterKind::Dexter.cost_units(),
            answers,
        }
    }
}

// ---------------------------------------------------------------------------
// Puerta de percepcion: semantica primero, especializada solo bajo demanda
// y con presupuesto. Sin adaptador o sin presupuesto, ausente declarado:
// el nucleo semantico nunca depende de esta ruta (BEG-119).
// ---------------------------------------------------------------------------

/// Ruta declarada de una evaluacion de percepcion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PerceptionRoute {
    /// La via semantica cubria el objetivo: el adaptador no
    /// se consulto (coste cero, contado).
    SemanticFirst,
    /// Se consulto el adaptador especializado de la clase.
    Specialized { adapter: AdapterKind },
    /// Sin adaptador, sin presupuesto o lote invalido:
    /// ausencia declarada con motivo cerrado.
    AbsentDeclared { reason: &'static str },
}

impl PerceptionRoute {
    pub fn label(self) -> &'static str {
        match self {
            PerceptionRoute::SemanticFirst => "semantic_first",
            PerceptionRoute::Specialized { .. } => "specialized",
            PerceptionRoute::AbsentDeclared { .. } => "absent_declared",
        }
    }

    pub fn absent_reason(self) -> Option<&'static str> {
        match self {
            PerceptionRoute::AbsentDeclared { reason } => Some(reason),
            _ => None,
        }
    }
}

/// Contadores de la puerta: todo desvio cuenta, con su
/// unidad en el nombre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GateCounters {
    pub semantic_first_skips: u64,
    pub specialized_calls: u64,
    pub absent_declared: u64,
    pub rejected_over_budget: u64,
    pub adapter_mismatch: u64,
    pub invalid_batches: u64,
}

impl GateCounters {
    pub fn to_json(self) -> String {
        format!(
            "{{\"semantic_first_skips\":{},\"specialized_calls\":{},\"absent_declared\":{},\"rejected_over_budget\":{},\"adapter_mismatch\":{},\"invalid_batches\":{}}}",
            self.semantic_first_skips,
            self.specialized_calls,
            self.absent_declared,
            self.rejected_over_budget,
            self.adapter_mismatch,
            self.invalid_batches,
        )
    }
}

/// Informe de una evaluacion de percepcion. Los candidatos,
/// si los hay, son los de BEG-127 tal cual (`deduced`,
/// `verified:false`, `permission:false`); este sobre anade
/// la ruta y el presupuesto, y declara tambien ambas marcas.
#[derive(Clone, Debug, PartialEq)]
pub struct PerceptionReport {
    pub route: PerceptionRoute,
    pub evaluation: Option<EvaluationReport>,
    pub error: Option<&'static str>,
    pub budget: BudgetSnapshot,
    pub counters: GateCounters,
}

impl PerceptionReport {
    pub fn candidates(&self) -> &[crate::decision::DecisionCandidate] {
        match &self.evaluation {
            Some(report) => &report.candidates,
            None => &[],
        }
    }

    pub fn to_json(&self) -> String {
        format!(
            "{{\"schema\":{},\"schema_version\":{},\"route\":{},\"absent_reason\":{},\"candidates\":{},\"error\":{},\"budget\":{},\"counters\":{},\"verified\":false,\"permission\":false}}",
            json_string(PERCEPTION_SCHEMA),
            PERCEPTION_SCHEMA_VERSION,
            json_string(self.route.label()),
            match self.route.absent_reason() {
                Some(reason) => json_string(reason),
                None => "null".to_string(),
            },
            self.candidates().len(),
            match self.error {
                Some(error) => json_string(error),
                None => "null".to_string(),
            },
            format!(
                "{{\"gpu_used\":{},\"gpu_max\":{},\"cpu_used\":{},\"cpu_max\":{},\"rejected_calls\":{}}}",
                self.budget.gpu_used,
                self.budget.gpu_max,
                self.budget.cpu_used,
                self.budget.cpu_max,
                self.budget.rejected_calls
            ),
            self.counters.to_json(),
        )
    }
}

/// Puerta de percepcion: decide la ruta, cobra el
/// presupuesto compartido y delega en `decision::evaluate`.
/// El proveedor comparado ha de ser el doble de la clase
/// declarada; un id distinto degrada a ausente declarado
/// (`adapter_mismatch`) sin llamar a nadie.
#[derive(Debug)]
pub struct PerceptionGate {
    budget: SharedBudget,
    semantic_first_skips: Cell<u64>,
    specialized_calls: Cell<u64>,
    absent_declared: Cell<u64>,
    adapter_mismatch: Cell<u64>,
    invalid_batches: Cell<u64>,
}

impl PerceptionGate {
    pub fn new(budget: SharedBudget) -> Self {
        Self {
            budget,
            semantic_first_skips: Cell::new(0),
            specialized_calls: Cell::new(0),
            absent_declared: Cell::new(0),
            adapter_mismatch: Cell::new(0),
            invalid_batches: Cell::new(0),
        }
    }

    pub fn with_default_budget() -> Self {
        Self::new(SharedBudget::with_defaults())
    }

    pub fn budget_snapshot(&self) -> BudgetSnapshot {
        self.budget.snapshot()
    }

    pub fn counters(&self) -> GateCounters {
        GateCounters {
            semantic_first_skips: self.semantic_first_skips.get(),
            specialized_calls: self.specialized_calls.get(),
            absent_declared: self.absent_declared.get(),
            rejected_over_budget: self.budget.snapshot().rejected_calls,
            adapter_mismatch: self.adapter_mismatch.get(),
            invalid_batches: self.invalid_batches.get(),
        }
    }

    fn report(
        &self,
        route: PerceptionRoute,
        evaluation: Option<EvaluationReport>,
        error: Option<&'static str>,
    ) -> PerceptionReport {
        PerceptionReport {
            route,
            evaluation,
            error,
            budget: self.budget.snapshot(),
            counters: self.counters(),
        }
    }

    fn absent(&self, reason: &'static str) -> PerceptionReport {
        self.absent_declared.set(self.absent_declared.get() + 1);
        self.report(
            PerceptionRoute::AbsentDeclared { reason },
            None,
            Some(reason),
        )
    }

    /// Evalua un lote de percepcion segun la cobertura
    /// semantica declarada. Orden declarado: semantica que
    /// cubre (sin llamar a nadie) → lote valido → adaptador
    /// de la clase presente → presupuesto compartido →
    /// `evaluate` de BEG-127. Sin adaptador o sin presupuesto
    /// no hay error: hay ausencia declarada y el nucleo
    /// semantico sigue intacto.
    pub fn evaluate_perception(
        &self,
        semantic: &SemanticObservation,
        adapter: AdapterKind,
        provider: Option<&dyn DecisionProvider>,
        batch: &DecisionBatch,
        now_ms: u64,
    ) -> PerceptionReport {
        if semantic.is_covering() {
            self.semantic_first_skips
                .set(self.semantic_first_skips.get() + 1);
            return self.report(PerceptionRoute::SemanticFirst, None, None);
        }
        if let Err(error) = batch.validate() {
            self.invalid_batches.set(self.invalid_batches.get() + 1);
            return self.absent(error);
        }
        let Some(provider) = provider else {
            return self.absent("modelo_ausente");
        };
        if provider.provider_id() != adapter.double_provider_id() {
            self.adapter_mismatch.set(self.adapter_mismatch.get() + 1);
            return self.absent("adapter_mismatch");
        }
        if !self
            .budget
            .try_charge(adapter.gpu_units(), adapter.cpu_units())
        {
            return self.absent("presupuesto_agotado");
        }
        self.specialized_calls.set(self.specialized_calls.get() + 1);
        match evaluate(provider, batch, now_ms) {
            Ok(report) => self.report(PerceptionRoute::Specialized { adapter }, Some(report), None),
            Err(error) => self.absent(error),
        }
    }
}

// ---------------------------------------------------------------------------
// Runtime real presente (OCR): sonda y reconocimiento transitorio. La
// imagen solo vive durante la llamada al proceso hijo; sus tokens son la
// unica salida retenible, como entrada declarada de un proveedor. Sin
// binario, ausencia declarada: el doble OCR y el nucleo siguen operando.
// ---------------------------------------------------------------------------

/// Resultado acotado de un proceso hijo con deadline: mata
/// al hijo si no sale a tiempo (mismo patron que la sonda
/// del portal en `wayland.rs`, con su propio plazo).
fn run_with_deadline(
    mut child: std::process::Child,
    timeout: Duration,
) -> Result<std::process::Output, &'static str> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return child.wait_with_output().map_err(|_| "proceso_hijo_error"),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("proceso_hijo_timeout");
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return Err("proceso_hijo_error"),
        }
    }
}

/// Sonda del runtime OCR local: presencia del binario y su
/// version (`tesseract --version`, primera linea). Presencia
/// no es reconocimiento: el reconocimiento real se mide con
/// [`recognize_with_tesseract`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TesseractProbe {
    pub present: bool,
    pub version: Option<String>,
}

pub fn probe_tesseract() -> TesseractProbe {
    let spawned = std::process::Command::new("tesseract")
        .arg("--version")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn();
    let Ok(child) = spawned else {
        return TesseractProbe {
            present: false,
            version: None,
        };
    };
    match run_with_deadline(child, Duration::from_secs(5)) {
        Ok(output) if output.status.success() => {
            let text = String::from_utf8_lossy(&output.stdout);
            let version = text.lines().next().map(str::trim).map(str::to_string);
            TesseractProbe {
                present: true,
                version,
            }
        }
        _ => TesseractProbe {
            present: false,
            version: None,
        },
    }
}

/// Reconocimiento OCR real y transitorio: escribe la imagen
/// en un temporal bajo `TMPDIR`, corre `tesseract <img>
/// stdout --psm 6` con plazo duro, borra el temporal y
/// devuelve las lineas no vacias. La imagen no queda
/// retenida en el proceso begira mas alla de la llamada.
/// Errores cerrados: binario ausente, temporal no escribible,
/// plazo excedido o salida no exitosa.
pub fn recognize_with_tesseract(image_bytes: &[u8]) -> Result<Vec<String>, &'static str> {
    if !probe_tesseract().present {
        return Err("tesseract_ausente");
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path =
        std::env::temp_dir().join(format!("begira-ocr-{}-{}.img", std::process::id(), stamp));
    std::fs::write(&path, image_bytes).map_err(|_| "temporal_no_escribible")?;
    let spawned = std::process::Command::new("tesseract")
        .arg(&path)
        .arg("stdout")
        .arg("--psm")
        .arg("6")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn();
    let result = match spawned {
        Ok(child) => run_with_deadline(child, Duration::from_secs(30)),
        Err(_) => Err("tesseract_ausente"),
    };
    let _ = std::fs::remove_file(&path);
    let output = result?;
    if !output.status.success() {
        return Err("tesseract_error");
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect())
}

// ---------------------------------------------------------------------------
// Sonda de adaptadores: estado honesto por clase. El doble OCR convive con
// el runtime real medible; OmniParser y Dexter reales son NOT_RUN declarado
// (sin modelo descargado no hay medida, y jamas un PASS en su lugar).
// ---------------------------------------------------------------------------

/// Modo declarado de un adaptador en la sonda.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdapterMode {
    /// Doble etiquetado en el crate + runtime real presente
    /// y medible localmente (solo OCR).
    DoublePlusRealRuntime,
    /// Solo el doble etiquetado: el modelo real es NOT_RUN.
    DoubleOnlyNotRun,
}

impl AdapterMode {
    pub fn label(self) -> &'static str {
        match self {
            AdapterMode::DoublePlusRealRuntime => "double+real_runtime",
            AdapterMode::DoubleOnlyNotRun => "double_only_not_run",
        }
    }
}

/// Estado declarado de un adaptador especializado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterProbe {
    pub adapter: AdapterKind,
    pub mode: AdapterMode,
    pub detail: String,
    pub gpu_units_per_call: u64,
    pub cpu_units_per_call: u64,
}

/// Sonda de los tres adaptadores con el runtime OCR real si
/// esta presente. Nunca descarga nada ni finge medida: lo
/// no corrido se declara `NOT_RUN` con su motivo.
pub fn probe_adapters() -> Vec<AdapterProbe> {
    let tesseract = probe_tesseract();
    let ocr_detail = match &tesseract.version {
        Some(version) => format!("doble etiquetado en el crate; runtime real presente: {version}"),
        None => {
            "doble etiquetado en el crate; runtime OCR real ausente en esta maquina".to_string()
        }
    };
    vec![
        AdapterProbe {
            adapter: AdapterKind::Ocr,
            mode: if tesseract.present {
                AdapterMode::DoublePlusRealRuntime
            } else {
                AdapterMode::DoubleOnlyNotRun
            },
            detail: ocr_detail,
            gpu_units_per_call: OCR_GPU_UNITS,
            cpu_units_per_call: OCR_CPU_UNITS,
        },
        AdapterProbe {
            adapter: AdapterKind::OmniParser,
            mode: AdapterMode::DoubleOnlyNotRun,
            detail: "modelo real NOT_RUN: sin descarga ni pesos en esta tarea; grounding medido solo sobre el doble etiquetado".to_string(),
            gpu_units_per_call: OMNIPARSER_GPU_UNITS,
            cpu_units_per_call: OMNIPARSER_CPU_UNITS,
        },
        AdapterProbe {
            adapter: AdapterKind::Dexter,
            mode: AdapterMode::DoubleOnlyNotRun,
            detail: "modelo real NOT_RUN: sin descarga ni pesos en esta tarea; verificacion medida solo sobre el doble etiquetado".to_string(),
            gpu_units_per_call: DEXTER_GPU_UNITS,
            cpu_units_per_call: DEXTER_CPU_UNITS,
        },
    ]
}

/// JSON de la sonda `begira perception`: semantica primero
/// declarado, estados por adaptador y presupuesto por
/// defecto. Sondear nunca llama a ningun modelo.
pub fn render_probe_json(probes: &[AdapterProbe]) -> String {
    let rows: Vec<String> = probes
        .iter()
        .map(|p| {
            format!(
                "{{\"adapter\":{},\"mode\":{},\"detail\":{},\"provider\":{},\"gpu_units_per_call\":{},\"cpu_units_per_call\":{}}}",
                json_string(p.adapter.label()),
                json_string(p.mode.label()),
                json_string(&p.detail),
                json_string(p.adapter.double_provider_id()),
                p.gpu_units_per_call,
                p.cpu_units_per_call,
            )
        })
        .collect();
    format!(
        "{{\"schema\":{},\"schema_version\":{},\"semantic_first\":true,\"adapters\":[{}],\"budget\":{},\"note\":\"sondear no llama a ningun modelo: NOT_RUN es la medida honesta sin pesos descargados\"}}",
        json_string(PERCEPTION_SCHEMA),
        PERCEPTION_SCHEMA_VERSION,
        rows.join(","),
        SharedBudget::with_defaults().to_json(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decision::{CapsuleContextRef, DecisionAsk, DecisionQuestion};
    use crate::ontology::{BasisRef, ObservationLevel};

    fn ctx(reference: &str, provider_id: &str) -> CapsuleContextRef {
        CapsuleContextRef {
            reference: reference.to_string(),
            level: ObservationLevel::Deduced,
            basis: BasisRef::rule(format!("decision.{provider_id}@v1")),
        }
    }

    fn question(
        id: &str,
        rule: &str,
        kind: QuestionKind,
        context: Option<CapsuleContextRef>,
    ) -> DecisionQuestion {
        DecisionQuestion {
            id: id.to_string(),
            ask: DecisionAsk {
                rule_id: rule.to_string(),
                kind,
            },
            context,
        }
    }

    fn batch(questions: Vec<DecisionQuestion>) -> DecisionBatch {
        DecisionBatch {
            batch_id: "lote-percepcion".to_string(),
            expected_revision: 7,
            issued_at_ms: 1_000,
            deadline_ms: 2_000,
            questions,
        }
    }

    fn ocr_batch(reference: &str, options: &[&str]) -> DecisionBatch {
        batch(vec![question(
            "leer-texto",
            "perception.ocr_read",
            QuestionKind::Choice {
                options: options.iter().map(|o| o.to_string()).collect(),
            },
            Some(ctx(reference, OCR_DOUBLE_PROVIDER_ID)),
        )])
    }

    fn ocr_provider() -> OcrDoubleProvider {
        OcrDoubleProvider::new()
            .declare(
                "canvas-aceptar",
                vec![OcrToken {
                    text: "ACEPTAR".to_string(),
                    confidence: Permille::new(920).unwrap(),
                }],
            )
            .declare(
                "canvas-guardar-mal",
                // Lectura erronea del doble con confianza alta:
                // lee CANCELAR donde el objetivo es GUARDAR.
                vec![OcrToken {
                    text: "CANCELAR".to_string(),
                    confidence: Permille::new(850).unwrap(),
                }],
            )
            .declare(
                "canvas-dudoso",
                vec![OcrToken {
                    text: "ACEPTAR".to_string(),
                    confidence: Permille::new(300).unwrap(),
                }],
            )
    }

    fn canvas() -> SemanticObservation {
        SemanticObservation {
            source: SemanticSource::Canvas,
            covers_target: false,
        }
    }

    fn ax_node(role: &str, name: Option<&str>) -> ControlInspection {
        ControlInspection {
            id: format!("nodo-{role}"),
            tag: "BUTTON".to_string(),
            role: role.to_string(),
            name: name.map(str::to_string),
            name_source: if name.is_some() { "contents" } else { "none" }.to_string(),
            focused: false,
            disabled: None,
            checked: None,
            form_id: String::new(),
        }
    }

    // -- AC1/AC4: semantica primero; la salida especializada nunca es
    //    verificada ni permiso (hereda el sobre de BEG-127). --

    #[test]
    fn semantica_que_cubre_no_consulta_adaptador() {
        let gate = PerceptionGate::with_default_budget();
        let provider = ocr_provider();
        let semantic = SemanticObservation {
            source: SemanticSource::DomAx,
            covers_target: true,
        };
        let report = gate.evaluate_perception(
            &semantic,
            AdapterKind::Ocr,
            Some(&provider),
            &ocr_batch("canvas-aceptar", &["ACEPTAR", "CANCELAR"]),
            1_500,
        );
        assert_eq!(report.route, PerceptionRoute::SemanticFirst);
        assert_eq!(provider.calls(), 0, "con cobertura semantica no se llama");
        assert_eq!(report.counters.semantic_first_skips, 1);
        assert_eq!(report.budget.gpu_used + report.budget.cpu_used, 0);
        assert!(!report.to_json().contains("\"verified\":true"));
    }

    #[test]
    fn canvas_si_consulta_y_sale_deduced_sin_permiso() {
        let gate = PerceptionGate::with_default_budget();
        let provider = ocr_provider();
        let report = gate.evaluate_perception(
            &canvas(),
            AdapterKind::Ocr,
            Some(&provider),
            &ocr_batch("canvas-aceptar", &["ACEPTAR", "CANCELAR"]),
            1_500,
        );
        assert_eq!(
            report.route,
            PerceptionRoute::Specialized {
                adapter: AdapterKind::Ocr
            }
        );
        assert_eq!(provider.calls(), 1);
        let candidates = report.candidates();
        assert_eq!(candidates.len(), 1);
        let c = &candidates[0];
        assert_eq!(c.level, ObservationLevel::Deduced);
        assert_eq!(c.basis.id(), "decision.ocr-double@v1");
        assert!(c.validate().is_ok());
        let json = c.to_json();
        assert!(json.contains("\"level\":\"deduced\""), "{json}");
        assert!(json.contains("\"verified\":false"), "{json}");
        assert!(json.contains("\"permission\":false"), "{json}");
        assert!(!json.contains("\"level\":\"verified\""), "{json}");
        // Forzar verificado o permiso no valida: la frontera lo rechaza.
        let mut forged = c.clone();
        forged.level = ObservationLevel::Verified;
        assert_eq!(forged.validate(), Err("nivel_no_deducido"));
        // Presupuesto: cobrado una vez (0 GPU + 1 CPU del OCR).
        assert_eq!(report.budget.cpu_used, OCR_CPU_UNITS);
        assert_eq!(
            report.evaluation.as_ref().unwrap().counters.cost_units,
            AdapterKind::Ocr.cost_units()
        );
    }

    #[test]
    fn canvas_que_afirma_cubrir_no_cubre() {
        // Una observacion Canvas que afirmara cubrir no es
        // semantica que cubre: sin nodos no hay resolucion.
        let lying = SemanticObservation {
            source: SemanticSource::Canvas,
            covers_target: true,
        };
        assert!(!lying.is_covering());
        let none = SemanticObservation {
            source: SemanticSource::None,
            covers_target: true,
        };
        assert!(!none.is_covering());
    }

    // -- AC3: sin modelo no falla el nucleo (BEG-119). --

    #[test]
    fn sin_modelo_degrada_ausente_y_nucleo_sigue() {
        let gate = PerceptionGate::with_default_budget();
        let report = gate.evaluate_perception(
            &canvas(),
            AdapterKind::OmniParser,
            None,
            &batch(vec![question(
                "localizar",
                "perception.ui_grounding",
                QuestionKind::Locate,
                Some(ctx("canvas-boton", OMNIPARSER_DOUBLE_PROVIDER_ID)),
            )]),
            1_500,
        );
        assert_eq!(report.route.label(), "absent_declared");
        assert_eq!(report.route.absent_reason(), Some("modelo_ausente"));
        assert!(report.candidates().is_empty());
        assert_eq!(report.counters.absent_declared, 1);
        assert_eq!(report.budget.gpu_used, 0, "sin modelo no se cobra");
        let json = report.to_json();
        assert!(json.contains("\"route\":\"absent_declared\""), "{json}");
        assert!(json.contains("\"verified\":false"), "{json}");
        assert!(json.contains("\"permission\":false"), "{json}");
        // El nucleo semantico sigue operando en la misma corrida.
        let nodes = [ax_node("button", Some("Guardar"))];
        assert!(semantic_find(&nodes, "button", Some("Guardar")).is_some());
    }

    #[test]
    fn presupuesto_compartido_cobra_dobles_y_rechaza() {
        // Un solo libro GPU/CPU para los tres adaptadores: con
        // hueco para una llamada OmniParser (8 GPU + 1 CPU), la
        // segunda degrada a ausente sin llamar al doble.
        let gate = PerceptionGate::new(SharedBudget::new(8, 1));
        let provider = OmniParserDoubleProvider::new().declare(
            "canvas-boton",
            vec![GroundingBox {
                x: Permille::new(500).unwrap(),
                y: Permille::new(250).unwrap(),
                confidence: Permille::new(910).unwrap(),
            }],
        );
        let locate = || {
            batch(vec![question(
                "localizar",
                "perception.ui_grounding",
                QuestionKind::Locate,
                Some(ctx("canvas-boton", OMNIPARSER_DOUBLE_PROVIDER_ID)),
            )])
        };
        let first = gate.evaluate_perception(
            &canvas(),
            AdapterKind::OmniParser,
            Some(&provider),
            &locate(),
            1_500,
        );
        assert_eq!(first.candidates().len(), 1);
        assert_eq!(first.budget.gpu_used, 8);
        assert_eq!(first.budget.cpu_used, 1);
        let second = gate.evaluate_perception(
            &canvas(),
            AdapterKind::OmniParser,
            Some(&provider),
            &locate(),
            1_500,
        );
        assert_eq!(second.route.absent_reason(), Some("presupuesto_agotado"));
        assert_eq!(provider.calls(), 1, "la rechazada no llama al doble");
        assert_eq!(second.counters.rejected_over_budget, 1);
        assert_eq!(second.budget.gpu_used, 8, "el rechazo no cobra");
    }

    #[test]
    fn mismatch_de_adaptador_degrada_sin_llamar() {
        let gate = PerceptionGate::with_default_budget();
        let dexter = DexterDoubleProvider::new();
        let report = gate.evaluate_perception(
            &canvas(),
            AdapterKind::Ocr,
            Some(&dexter),
            &ocr_batch("canvas-aceptar", &["ACEPTAR", "CANCELAR"]),
            1_500,
        );
        assert_eq!(report.route.absent_reason(), Some("adapter_mismatch"));
        assert_eq!(dexter.calls(), 0);
        assert_eq!(report.counters.adapter_mismatch, 1);
        assert_eq!(report.budget.cpu_used, 0);
    }

    // -- Abstenciones honestas de cada doble. --

    #[test]
    fn ocr_abstiene_bajo_confianza_y_sin_contexto() {
        let gate = PerceptionGate::with_default_budget();
        let provider = ocr_provider();
        let dudoso = gate.evaluate_perception(
            &canvas(),
            AdapterKind::Ocr,
            Some(&provider),
            &ocr_batch("canvas-dudoso", &["ACEPTAR", "CANCELAR"]),
            1_500,
        );
        assert!(dudoso.candidates().is_empty());
        assert_eq!(dudoso.evaluation.as_ref().unwrap().counters.abstained, 1);
        let sin_ctx = gate.evaluate_perception(
            &canvas(),
            AdapterKind::Ocr,
            Some(&provider),
            &batch(vec![question(
                "leer",
                "perception.ocr_read",
                QuestionKind::Choice {
                    options: vec!["ACEPTAR".to_string(), "CANCELAR".to_string()],
                },
                None,
            )]),
            1_500,
        );
        assert!(sin_ctx.candidates().is_empty());
        // Y la siguiente llamada con confianza sigue aplicando.
        let ok = gate.evaluate_perception(
            &canvas(),
            AdapterKind::Ocr,
            Some(&provider),
            &ocr_batch("canvas-aceptar", &["ACEPTAR", "CANCELAR"]),
            1_500,
        );
        assert_eq!(ok.candidates().len(), 1);
    }

    #[test]
    fn omniparser_y_dexter_abstienen_en_zona_gris() {
        let gate = PerceptionGate::with_default_budget();
        let omni = OmniParserDoubleProvider::new().declare(
            "canvas-dudoso",
            vec![GroundingBox {
                x: Permille::new(100).unwrap(),
                y: Permille::new(100).unwrap(),
                confidence: Permille::new(400).unwrap(),
            }],
        );
        let r = gate.evaluate_perception(
            &canvas(),
            AdapterKind::OmniParser,
            Some(&omni),
            &batch(vec![question(
                "localizar",
                "perception.ui_grounding",
                QuestionKind::Locate,
                Some(ctx("canvas-dudoso", OMNIPARSER_DOUBLE_PROVIDER_ID)),
            )]),
            1_500,
        );
        assert!(r.candidates().is_empty(), "caja dudosa: abstencion");

        let dexter = DexterDoubleProvider::new()
            .declare("canvas-gris", Permille::new(500).unwrap())
            .declare("canvas-ok", Permille::new(880).unwrap());
        let gris = gate.evaluate_perception(
            &canvas(),
            AdapterKind::Dexter,
            Some(&dexter),
            &batch(vec![question(
                "verifica",
                "perception.outcome_verify",
                QuestionKind::Bool,
                Some(ctx("canvas-gris", DEXTER_DOUBLE_PROVIDER_ID)),
            )]),
            1_500,
        );
        assert!(gris.candidates().is_empty(), "senal gris: abstencion");
        let ok = gate.evaluate_perception(
            &canvas(),
            AdapterKind::Dexter,
            Some(&dexter),
            &batch(vec![question(
                "verifica",
                "perception.outcome_verify",
                QuestionKind::Bool,
                Some(ctx("canvas-ok", DEXTER_DOUBLE_PROVIDER_ID)),
            )]),
            1_500,
        );
        assert_eq!(ok.candidates().len(), 1);
        assert_eq!(ok.candidates()[0].basis.id(), "decision.dexter-double@v1");
    }

    // -- AC1/AC2: comparativa honesta Canvas vs UI semantica, medida en
    //    este proceso. La via semantica acierta exacta donde hay nodos y
    //    falla por construccion donde no los hay; la especializada solo
    //    entra ahi, cobra presupuesto y puede fallar (guion del doble). --

    #[test]
    fn comparativa_canvas_vs_semantica_mide() {
        // Superficie semantica: DOM/AX con nombre calculado.
        let ax_nodes = [
            ax_node("button", Some("Guardar")),
            ax_node("link", Some("Exportar")),
            ax_node("textbox", Some("Buscar")),
            // Boton pintado en Canvas dentro de la pagina: nodo
            // sin nombre calculado (ax.rs lo declara, no lo inventa).
            ax_node("button", None),
        ];
        let sem_targets: [(&str, Option<&str>); 4] = [
            ("button", Some("Guardar")),
            ("link", Some("Exportar")),
            ("textbox", Some("Buscar")),
            ("button", Some("Aceptar")), // el de Canvas: sin nombre
        ];
        let sem_hits = sem_targets
            .iter()
            .filter(|(role, name)| semantic_find(&ax_nodes, role, *name).is_some())
            .count();
        assert_eq!(
            sem_hits, 3,
            "3/4 en superficie semantica; el 4o no tiene nombre"
        );

        // Superficie Canvas pura: sin nodos, la via semantica no
        // resuelve nada (0 por construccion, no por error).
        let canvas_nodes: [ControlInspection; 0] = [];
        let canvas_targets: [(&str, Option<&str>); 3] = [
            ("button", Some("Aceptar")),
            ("button", Some("Guardar")),
            ("img", Some("Grafico")),
        ];
        let canvas_sem_hits = canvas_targets
            .iter()
            .filter(|(role, name)| semantic_find(&canvas_nodes, role, *name).is_some())
            .count();
        assert_eq!(canvas_sem_hits, 0);

        // Via especializada (dobles) sobre esos mismos objetivos
        // sin semantica: 5 evaluados; 4 resueltos con 1 fallo honesto
        // del guion (token mal leido con confianza alta) y 1 abstencion.
        let gate = PerceptionGate::with_default_budget();
        let ocr = ocr_provider();
        let mut specialized_evaluated = 0u32;
        let mut specialized_hits = 0u32;

        // Caso Aceptar (sin nombre en AX): OCR lee el texto.
        let r = gate.evaluate_perception(
            &canvas(),
            AdapterKind::Ocr,
            Some(&ocr),
            &ocr_batch("canvas-aceptar", &["ACEPTAR", "CANCELAR"]),
            1_500,
        );
        specialized_evaluated += 1;
        if let Some(c) = r.candidates().first() {
            if let AnswerValue::Choice { distribution } = &c.value {
                let best = distribution
                    .iter()
                    .max_by_key(|(_, p)| p.value())
                    .map(|(o, _)| o.as_str());
                if best == Some("ACEPTAR") {
                    specialized_hits += 1;
                }
            }
        }

        // Caso Guardar en Canvas: el doble lee mal y la eleccion
        // aplicada NO es la esperada: fallo contado, no ocultado.
        let r = gate.evaluate_perception(
            &canvas(),
            AdapterKind::Ocr,
            Some(&ocr),
            &ocr_batch("canvas-guardar-mal", &["GUARDAR", "CANCELAR"]),
            1_500,
        );
        specialized_evaluated += 1;
        if let Some(c) = r.candidates().first() {
            if let AnswerValue::Choice { distribution } = &c.value {
                let best = distribution
                    .iter()
                    .max_by_key(|(_, p)| p.value())
                    .map(|(o, _)| o.as_str());
                if best == Some("GUARDAR") {
                    specialized_hits += 1;
                }
            }
        }

        // Caso Grafico (Canvas): OmniParser situa la caja.
        let omni = OmniParserDoubleProvider::new().declare(
            "canvas-grafico",
            vec![GroundingBox {
                x: Permille::new(500).unwrap(),
                y: Permille::new(250).unwrap(),
                confidence: Permille::new(910).unwrap(),
            }],
        );
        let r = gate.evaluate_perception(
            &canvas(),
            AdapterKind::OmniParser,
            Some(&omni),
            &batch(vec![question(
                "localizar",
                "perception.ui_grounding",
                QuestionKind::Locate,
                Some(ctx("canvas-grafico", OMNIPARSER_DOUBLE_PROVIDER_ID)),
            )]),
            1_500,
        );
        specialized_evaluated += 1;
        if let Some(c) = r.candidates().first() {
            if let AnswerValue::Locate { x, y } = &c.value {
                // Tolerancia declarada: ±60 permilles del centro esperado.
                let dx = (x.value() as i32 - 500).abs();
                let dy = (y.value() as i32 - 250).abs();
                if dx <= 60 && dy <= 60 {
                    specialized_hits += 1;
                }
            }
        }

        // Caso resultado visible (Canvas): Dexter confirma.
        let dexter = DexterDoubleProvider::new().declare("canvas-ok", Permille::new(880).unwrap());
        let r = gate.evaluate_perception(
            &canvas(),
            AdapterKind::Dexter,
            Some(&dexter),
            &batch(vec![question(
                "verifica",
                "perception.outcome_verify",
                QuestionKind::Bool,
                Some(ctx("canvas-ok", DEXTER_DOUBLE_PROVIDER_ID)),
            )]),
            1_500,
        );
        specialized_evaluated += 1;
        if let Some(c) = r.candidates().first() {
            if let AnswerValue::Bool { p_true } = &c.value {
                if p_true.value() > 500 {
                    specialized_hits += 1;
                }
            }
        }

        // Caso dudoso: el OCR se abstiene (no resuelve, no acierta).
        let r = gate.evaluate_perception(
            &canvas(),
            AdapterKind::Ocr,
            Some(&ocr),
            &ocr_batch("canvas-dudoso", &["ACEPTAR", "CANCELAR"]),
            1_500,
        );
        specialized_evaluated += 1;
        assert!(
            r.candidates().is_empty(),
            "abstencion declarada, no inventada"
        );

        // Precision entre resueltos: 4 resueltos (Aceptar, Guardar-mal,
        // Grafico, Dexter), 3 aciertos — el token mal leido es el fallo.
        assert_eq!(specialized_evaluated, 5);
        assert_eq!(specialized_hits, 3);
        assert_eq!(gate.counters().specialized_calls, 5);

        // Latencia medida en este proceso (Instant real):
        // busqueda semantica exacta frente a evaluacion
        // especializada completa (puerta + evaluate + doble).
        let mut sink = 0usize;
        for _ in 0..200 {
            if semantic_find(&ax_nodes, "button", Some("Guardar")).is_some() {
                sink += 1;
            }
        }
        let t0 = Instant::now();
        let sem_iters = 20_000u128;
        for _ in 0..sem_iters {
            if semantic_find(&ax_nodes, "button", Some("Guardar")).is_some() {
                sink += 1;
            }
        }
        let sem_ns = t0.elapsed().as_nanos() / sem_iters;

        let gate_big = PerceptionGate::new(SharedBudget::new(1_000_000, 1_000_000));
        let warm = ocr_batch("canvas-aceptar", &["ACEPTAR", "CANCELAR"]);
        for _ in 0..20 {
            sink += gate_big
                .evaluate_perception(&canvas(), AdapterKind::Ocr, Some(&ocr), &warm, 1_500)
                .candidates()
                .len();
        }
        let t1 = Instant::now();
        let spec_iters = 2_000u128;
        for _ in 0..spec_iters {
            sink += gate_big
                .evaluate_perception(&canvas(), AdapterKind::Ocr, Some(&ocr), &warm, 1_500)
                .candidates()
                .len();
        }
        let spec_ns = t1.elapsed().as_nanos() / spec_iters;
        assert!(sink > 0);
        assert!(
            sem_ns < spec_ns,
            "la via semantica es mas barata: {sem_ns}ns < {spec_ns}ns"
        );
        println!(
            "BEG132-MEDICION semantic_hits={sem_hits}/4 canvas_semantic_hits={canvas_sem_hits}/3 specialized_hits={specialized_hits}/4_resolved specialized_evaluated={specialized_evaluated} semantic_ns_per_op={sem_ns} specialized_ns_per_op={spec_ns}"
        );
    }

    #[test]
    fn probe_declara_not_run_por_adaptador() {
        let probes = probe_adapters();
        assert_eq!(probes.len(), 3);
        let omni = probes
            .iter()
            .find(|p| p.adapter == AdapterKind::OmniParser)
            .unwrap();
        let dexter = probes
            .iter()
            .find(|p| p.adapter == AdapterKind::Dexter)
            .unwrap();
        assert_eq!(omni.mode, AdapterMode::DoubleOnlyNotRun);
        assert_eq!(dexter.mode, AdapterMode::DoubleOnlyNotRun);
        assert!(omni.detail.contains("NOT_RUN"), "{}", omni.detail);
        assert!(dexter.detail.contains("NOT_RUN"), "{}", dexter.detail);
        let json = render_probe_json(&probes);
        assert!(json.contains("\"semantic_first\":true"), "{json}");
        assert!(json.contains("\"adapter\":\"omniparser\""), "{json}");
        assert!(json.contains("\"adapter\":\"dexter\""), "{json}");
        assert!(json.contains("NOT_RUN"), "{json}");
        assert!(!json.contains("\"verified\":true"), "{json}");
    }

    // Fuente bitmap 5x7 minima para el reconocimiento real:
    // glifos de las palabras del fixture, escalados x6 en PGM.
    const GLYPHS: [(&str, [&str; 7]); 13] = [
        (
            "A",
            [
                "01110", "10001", "10001", "11111", "10001", "10001", "10001",
            ],
        ),
        (
            "C",
            [
                "01110", "10001", "10000", "10000", "10000", "10001", "01110",
            ],
        ),
        (
            "D",
            [
                "11100", "10010", "10001", "10001", "10001", "10010", "11100",
            ],
        ),
        (
            "E",
            [
                "11111", "10000", "10000", "11110", "10000", "10000", "11111",
            ],
        ),
        (
            "G",
            [
                "01110", "10001", "10000", "10111", "10001", "10001", "01111",
            ],
        ),
        (
            "I",
            [
                "01110", "00100", "00100", "00100", "00100", "00100", "01110",
            ],
        ),
        (
            "L",
            [
                "10000", "10000", "10000", "10000", "10000", "10000", "11111",
            ],
        ),
        (
            "N",
            [
                "10001", "11001", "10101", "10011", "10001", "10001", "10001",
            ],
        ),
        (
            "O",
            [
                "01110", "10001", "10001", "10001", "10001", "10001", "01110",
            ],
        ),
        (
            "P",
            [
                "11110", "10001", "10001", "11110", "10000", "10000", "10000",
            ],
        ),
        (
            "R",
            [
                "11110", "10001", "10001", "11110", "10100", "10010", "10001",
            ],
        ),
        (
            "T",
            [
                "11111", "00100", "00100", "00100", "00100", "00100", "00100",
            ],
        ),
        (
            "U",
            [
                "10001", "10001", "10001", "10001", "10001", "10001", "01110",
            ],
        ),
    ];

    fn bitmap_pgm(words: &[&str]) -> Vec<u8> {
        const S: usize = 6;
        let cols = words.iter().map(|w| w.len()).max().unwrap_or(0);
        let width = cols * 6 * S + 2 * S;
        let height = words.len() * 9 * S + 2 * S;
        let mut px = vec![255u8; width * height];
        for (wi, word) in words.iter().enumerate() {
            let y0 = S + wi * 9 * S;
            for (ci, ch) in word.chars().enumerate() {
                let glyph = GLYPHS
                    .iter()
                    .find(|(c, _)| *c == ch.to_string().as_str())
                    .expect("glifo del fixture")
                    .1;
                let x0 = S + ci * 6 * S;
                for (r, row) in glyph.iter().enumerate() {
                    for (c, v) in row.chars().enumerate() {
                        if v == '1' {
                            for dy in 0..S {
                                for dx in 0..S {
                                    px[(y0 + r * S + dy) * width + x0 + c * S + dx] = 0;
                                }
                            }
                        }
                    }
                }
            }
        }
        let mut out = format!("P5\n{width} {height}\n255\n").into_bytes();
        out.extend_from_slice(&px);
        out
    }

    #[test]
    fn ocr_real_tesseract_si_presente() {
        if !probe_tesseract().present {
            // Ausencia declarada, no fallo: el doble y el nucleo
            // siguen; la medida real queda NOT_RUN en esta maquina.
            println!("BEG132-OCR-REAL tesseract=absent (declarado, sin instalar nada)");
            return;
        }
        let words = ["ACEPTAR", "GUARDAR", "CANCELAR"];
        let pgm = bitmap_pgm(&words);
        let t0 = Instant::now();
        let lines = recognize_with_tesseract(&pgm).expect("reconocimiento real");
        let elapsed_ms = t0.elapsed().as_millis();
        for word in words {
            assert!(
                lines.iter().any(|l| l.contains(word)),
                "OCR real debe leer {word}: {lines:?}"
            );
        }
        println!(
            "BEG132-OCR-REAL words={}/{} elapsed_ms={elapsed_ms} lines={lines:?}",
            words.len(),
            words.len(),
        );
    }
}
