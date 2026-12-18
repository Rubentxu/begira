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
//! Presupuesto de atención común (BEG-144): una puerta
//! construida con [`PerceptionGate::with_attention`] cobra
//! además la clase `percepcion_neuronal` del libro común
//! (`attention.rs`) con el coste declarado de la clase, en
//! este orden: semántica que cubre (coste cero, sin cobrar
//! nada) → lote válido → adaptador presente → atención
//! neuronal → presupuesto compartido GPU/CPU → `evaluate`.
//! Sin hueco neuronal degrada a ausente declarado
//! `presupuesto_atencion_agotado` sin llamar a nadie; sin
//! libro cableado rige solo el presupuesto compartido, finito
//! por defecto — nunca consumo ilimitado por omisión.
//!
//! Dobles y modelos reales (BEG-147): cada clase tiene un
//! proveedor doble etiquetado (`ocr-double`,
//! `omniparser-double`, `dexter-double`) y un proveedor real
//! (`tesseract-ocr`, `omniparser-real`, `dexter-real`), con
//! identidad, version y coste declarados por separado
//! ([`ProviderIdentity`]). Un doble jamas cuenta como modelo
//! real: su base registrada lo dice y la seleccion
//! ([`select_provider`]) declara la perdida de cobertura
//! cuando solo hay doble. La puerta acepta ambas identidades
//! ([`AdapterKind::accepts_provider_id`]) y cobra el coste de
//! la clase igual en los dos casos; la via tipada real
//! ([`PerceptionGate::evaluate_real_typed`]) degrada a
//! `absent_declared` con motivo `proveedor_real_fallo` cuando
//! el proveedor real falla (contador `provider_failures`), sin
//! tocar la via semantica.
//!
//! Descubrimiento del entorno real, sin descargas ni
//! instalaciones: OCR real es el binario `tesseract` ya
//! presente ([`recognize_with_tesseract`], transitorio: la
//! imagen no se retiene, al contrario que la regla de la
//! superficie visual de BEG-130 —deltas y hashes consentidos,
//! sin pixeles retenidos por defecto—). OmniParser y Dexter
//! reales requieren comando y pesos declarados por el entorno:
//! variables `BEGIRA_OMNIPARSER_CMD` /
//! `BEGIRA_DEXTER_CMD` (ruta o nombre en `PATH`) y
//! `BEGIRA_OMNIPARSER_WEIGHTS` / `BEGIRA_DEXTER_WEIGHTS`
//! (ruta existente), o por defecto el directorio
//! `$XDG_DATA_HOME/begira/models/<clase>` (o
//! `~/.local/share/begira/models/<clase>`). Sin ambos, el
//! modelo real es `NOT_RUN` con la comprobacion exacta en
//! [`RealModelProbe::checks`]. Con ambos, el comando se invoca
//! como `<cmd> <imagen> --weights <pesos> --prompt <ref>`
//! (OmniParser) o `<cmd> <imagen> --weights <pesos>`
//! (Dexter) y debe responder una linea JSON plana
//! `{"x":..,"y":..,"confidence":..}` o
//! `{"p_visible":..}` en permilles; cualquier otra salida es
//! fallo del proveedor, nunca un valor inventado.
//!
//! Superficie publica: el motor puro ([`PerceptionGate`],
//! proveedores doble y reales, seleccion bajo demanda,
//! presupuesto compartido, busqueda semantica exacta) y la
//! sonda `begira perception` (identidad real o `NOT_RUN` por
//! adaptador, con sus comprobaciones). Sin dependencias
//! nuevas; sin red; sin texto libre en las preguntas (solo
//! referencias de capsula con nivel+base).

#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::attention::{AttentionBudget, AttentionClass, AttentionSnapshot};

use crate::atspi::NodeObservation;
use crate::ax::ControlInspection;
use crate::decision::{
    evaluate, AbstainReason, AnswerValue, BatchOutcome, Calibration, DecisionBatch,
    DecisionProvider, EvaluationReport, Permille, QuestionAnswer, QuestionKind, QuestionOutcome,
};
use crate::evidence::json_string;
use crate::voice::find_binary;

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

/// Identidad del proveedor OCR real (binario tesseract del
/// entorno; su version de binario viaja en la sonda y en
/// [`TesseractOcrProvider::binary_version`], nunca en la base).
pub const OCR_REAL_PROVIDER_ID: &str = "tesseract-ocr";
/// Version del contrato del proveedor OCR real.
pub const OCR_REAL_PROVIDER_VERSION: u32 = 1;
/// Identidad del proveedor OmniParser real (comando externo
/// declarado por el entorno, ver [`probe_real_model`]).
pub const OMNIPARSER_REAL_PROVIDER_ID: &str = "omniparser-real";
/// Version del contrato del proveedor OmniParser real.
pub const OMNIPARSER_REAL_PROVIDER_VERSION: u32 = 1;
/// Identidad del proveedor Dexter real (comando externo
/// declarado por el entorno, ver [`probe_real_model`]).
pub const DEXTER_REAL_PROVIDER_ID: &str = "dexter-real";
/// Version del contrato del proveedor Dexter real.
pub const DEXTER_REAL_PROVIDER_VERSION: u32 = 1;

/// Variable de entorno del comando OmniParser real (ruta o
/// nombre en `PATH`); sin ella se busca `omniparser` en `PATH`.
pub const OMNIPARSER_CMD_ENV: &str = "BEGIRA_OMNIPARSER_CMD";
/// Variable de entorno de los pesos OmniParser reales (ruta
/// existente); sin ella se usa [`default_model_dir`].
pub const OMNIPARSER_WEIGHTS_ENV: &str = "BEGIRA_OMNIPARSER_WEIGHTS";
/// Variable de entorno del comando Dexter real (ruta o nombre
/// en `PATH`); sin ella se busca `dexter` en `PATH`.
pub const DEXTER_CMD_ENV: &str = "BEGIRA_DEXTER_CMD";
/// Variable de entorno de los pesos Dexter reales (ruta
/// existente); sin ella se usa [`default_model_dir`].
pub const DEXTER_WEIGHTS_ENV: &str = "BEGIRA_DEXTER_WEIGHTS";

/// Clase de proveedor: doble etiquetado o modelo real del
/// entorno. La clase viaja en la identidad y en la seleccion;
/// un doble nunca se presenta como real.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderClass {
    Double,
    RealModel,
}

impl ProviderClass {
    pub fn label(self) -> &'static str {
        match self {
            ProviderClass::Double => "double",
            ProviderClass::RealModel => "real_model",
        }
    }

    pub fn is_real_model(self) -> bool {
        matches!(self, ProviderClass::RealModel)
    }
}

/// Identidad declarada de un proveedor de percepcion: clase
/// de adaptador, identidad estable (la de su base registrada
/// `decision.<id>@v<version>`), version del contrato y coste
/// por llamada de su clase. El coste es el mismo para el
/// doble y para el real de una clase (unidades GPU/CPU
/// declaradas, patron BEG-143); la pared real la mide el
/// proveedor real en su propio contador.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProviderIdentity {
    pub adapter: AdapterKind,
    pub class: ProviderClass,
    pub provider_id: &'static str,
    pub provider_version: u32,
    pub gpu_units_per_call: u64,
    pub cpu_units_per_call: u64,
}

impl ProviderIdentity {
    pub fn cost_units(self) -> u64 {
        self.gpu_units_per_call + self.cpu_units_per_call
    }

    pub fn is_real_model(self) -> bool {
        self.class.is_real_model()
    }
}

/// Directorio de pesos por defecto de una clase:
/// `$XDG_DATA_HOME/begira/models/<clase>` o
/// `~/.local/share/begira/models/<clase>`. `None` solo si el
/// entorno no declara base alguna (sin HOME ni XDG).
pub fn default_model_dir(adapter: AdapterKind) -> Option<PathBuf> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
    Some(base.join("begira").join("models").join(adapter.label()))
}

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

    /// Identidad del proveedor real de esta clase (la que su
    /// base registrada lleva si el modelo corre de verdad).
    pub fn real_provider_id(self) -> &'static str {
        match self {
            AdapterKind::Ocr => OCR_REAL_PROVIDER_ID,
            AdapterKind::OmniParser => OMNIPARSER_REAL_PROVIDER_ID,
            AdapterKind::Dexter => DEXTER_REAL_PROVIDER_ID,
        }
    }

    /// Version del contrato del proveedor real de esta clase.
    pub fn real_provider_version(self) -> u32 {
        match self {
            AdapterKind::Ocr => OCR_REAL_PROVIDER_VERSION,
            AdapterKind::OmniParser => OMNIPARSER_REAL_PROVIDER_VERSION,
            AdapterKind::Dexter => DEXTER_REAL_PROVIDER_VERSION,
        }
    }

    /// Version del contrato del proveedor doble de esta clase.
    pub fn double_provider_version(self) -> u32 {
        match self {
            AdapterKind::Ocr => OCR_DOUBLE_PROVIDER_VERSION,
            AdapterKind::OmniParser => OMNIPARSER_DOUBLE_PROVIDER_VERSION,
            AdapterKind::Dexter => DEXTER_DOUBLE_PROVIDER_VERSION,
        }
    }

    /// Identidad declarada del doble de esta clase.
    pub fn double_identity(self) -> ProviderIdentity {
        ProviderIdentity {
            adapter: self,
            class: ProviderClass::Double,
            provider_id: self.double_provider_id(),
            provider_version: self.double_provider_version(),
            gpu_units_per_call: self.gpu_units(),
            cpu_units_per_call: self.cpu_units(),
        }
    }

    /// Identidad declarada del proveedor real de esta clase.
    pub fn real_identity(self) -> ProviderIdentity {
        ProviderIdentity {
            adapter: self,
            class: ProviderClass::RealModel,
            provider_id: self.real_provider_id(),
            provider_version: self.real_provider_version(),
            gpu_units_per_call: self.gpu_units(),
            cpu_units_per_call: self.cpu_units(),
        }
    }

    /// La puerta acepta el doble etiquetado y el real de la
    /// clase declarada; cualquier otro id es mismatch y
    /// degrada sin llamar a nadie.
    pub fn accepts_provider_id(self, provider_id: &str) -> bool {
        provider_id == self.double_provider_id() || provider_id == self.real_provider_id()
    }

    /// Clase de proveedor que un id aceptado representa:
    /// `Some(Double)` / `Some(RealModel)`; `None` si el id no
    /// pertenece a esta clase.
    pub fn class_of_provider_id(self, provider_id: &str) -> Option<ProviderClass> {
        if provider_id == self.real_provider_id() {
            Some(ProviderClass::RealModel)
        } else if provider_id == self.double_provider_id() {
            Some(ProviderClass::Double)
        } else {
            None
        }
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

/// Reparto de eleccion compartido por el doble OCR y por el
/// proveedor real con tesseract: la confianza declarada de
/// cada opcion es la mayor confianza de un token que la nombra
/// (0 si no aparece); la distribucion reparte 1000 permilles
/// en proporcion y, si la mejor opcion no alcanza
/// [`MIN_CONFIDENCE_PERMILLE`], hay abstencion. Mismo algoritmo
/// en ambos caminos: lo que cambia es el origen de los tokens.
fn choice_outcome(options: &[String], tokens: &[OcrToken]) -> QuestionOutcome {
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
        return abstain(AbstainReason::InsufficientContext);
    }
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
                    Permille::new(p).expect("reparto acotado a 1000 por construccion"),
                )
            })
            .collect(),
    })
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
                (QuestionKind::Choice { options }, Some(context)) => {
                    match inputs.get(&context.reference) {
                        None => abstain(AbstainReason::InsufficientContext),
                        Some(tokens) => choice_outcome(options, tokens),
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
    /// Llamadas a proveedor real que fallaron (error del
    /// runtime o del comando externo): degradan a ausente
    /// declarado en la via tipada real.
    pub provider_failures: u64,
}

impl GateCounters {
    pub fn to_json(self) -> String {
        format!(
            "{{\"semantic_first_skips\":{},\"specialized_calls\":{},\"absent_declared\":{},\"rejected_over_budget\":{},\"adapter_mismatch\":{},\"invalid_batches\":{},\"provider_failures\":{}}}",
            self.semantic_first_skips,
            self.specialized_calls,
            self.absent_declared,
            self.rejected_over_budget,
            self.adapter_mismatch,
            self.invalid_batches,
            self.provider_failures,
        )
    }
}

/// Fallo declarado de un proveedor real, consultable tras la
/// llamada por la via tipada de la puerta. Los dobles no lo
/// implementan: no tienen runtime que pueda fallar. El motivo
/// es cerrado (`&'static str`) por pregunta; el conteo vive
/// en el proveedor (`failures()`).
pub trait FailureReporting {
    fn last_error(&self) -> Option<&'static str>;
    fn failures(&self) -> u64;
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
    attention: Option<Arc<AttentionBudget>>,
    semantic_first_skips: Cell<u64>,
    specialized_calls: Cell<u64>,
    absent_declared: Cell<u64>,
    adapter_mismatch: Cell<u64>,
    invalid_batches: Cell<u64>,
    provider_failures: Cell<u64>,
}

impl PerceptionGate {
    pub fn new(budget: SharedBudget) -> Self {
        Self {
            budget,
            attention: None,
            semantic_first_skips: Cell::new(0),
            specialized_calls: Cell::new(0),
            absent_declared: Cell::new(0),
            adapter_mismatch: Cell::new(0),
            invalid_batches: Cell::new(0),
            provider_failures: Cell::new(0),
        }
    }

    pub fn with_default_budget() -> Self {
        Self::new(SharedBudget::with_defaults())
    }

    /// Puerta con presupuesto de atención común cableado
    /// (BEG-144): además del presupuesto compartido GPU/CPU,
    /// cada llamada especializada cobra la clase
    /// `percepcion_neuronal` del libro dado (compartible en
    /// `Arc` con otros seams de la sesión) antes de llamar.
    pub fn with_attention(budget: SharedBudget, attention: Arc<AttentionBudget>) -> Self {
        let mut gate = Self::new(budget);
        gate.attention = Some(attention);
        gate
    }

    /// Foto del libro de atención cableado, si lo hay.
    pub fn attention_snapshot(&self) -> Option<AttentionSnapshot> {
        self.attention.as_ref().map(|book| book.snapshot())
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
            provider_failures: self.provider_failures.get(),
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
    /// de la clase presente → presupuesto de atención común
    /// si está cableado (BEG-144) → presupuesto compartido →
    /// `evaluate` de BEG-127. Sin adaptador o sin presupuesto
    /// no hay error: hay ausencia declarada y el nucleo
    /// semantico sigue intacto. Acepta el doble etiquetado y
    /// el proveedor real de la clase; para degradar un fallo
    /// del real a ausente declarado, usar
    /// [`Self::evaluate_real_typed`].
    pub fn evaluate_perception(
        &self,
        semantic: &SemanticObservation,
        adapter: AdapterKind,
        provider: Option<&dyn DecisionProvider>,
        batch: &DecisionBatch,
        now_ms: u64,
    ) -> PerceptionReport {
        self.evaluate_core(semantic, adapter, provider, None, batch, now_ms)
    }

    /// Via tipada para proveedores reales ([`FailureReporting`]):
    /// misma ruta que [`Self::evaluate_perception`] exigiendo la
    /// identidad real de la clase, y si el proveedor fallo
    /// durante la llamada, la evaluacion degrada a
    /// `absent_declared` con motivo `proveedor_real_fallo`
    /// (contador `provider_failures`): el presupuesto cobrado
    /// queda en el libro, ningun candidato se publica y la via
    /// semantica sigue operando —perdida de cobertura declarada,
    /// no candidata fingida—.
    pub fn evaluate_real_typed<P>(
        &self,
        semantic: &SemanticObservation,
        adapter: AdapterKind,
        provider: &P,
        batch: &DecisionBatch,
        now_ms: u64,
    ) -> PerceptionReport
    where
        P: DecisionProvider + FailureReporting,
    {
        let failures_before = provider.failures();
        let report = self.evaluate_core(
            semantic,
            adapter,
            Some(provider as &dyn DecisionProvider),
            Some(ProviderClass::RealModel),
            batch,
            now_ms,
        );
        if provider.failures() > failures_before
            && matches!(report.route, PerceptionRoute::Specialized { .. })
        {
            self.provider_failures.set(self.provider_failures.get() + 1);
            return self.absent("proveedor_real_fallo");
        }
        report
    }

    fn evaluate_core(
        &self,
        semantic: &SemanticObservation,
        adapter: AdapterKind,
        provider: Option<&dyn DecisionProvider>,
        require_class: Option<ProviderClass>,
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
        let accepted = match require_class {
            Some(class) => adapter.class_of_provider_id(provider.provider_id()) == Some(class),
            None => adapter.accepts_provider_id(provider.provider_id()),
        };
        if !accepted {
            self.adapter_mismatch.set(self.adapter_mismatch.get() + 1);
            return self.absent("adapter_mismatch");
        }
        // Presupuesto común de atención (BEG-144): se cobra
        // antes que el compartido GPU/CPU; sin hueco neuronal
        // no se llama a nadie y la ausencia queda declarada.
        // La vía semántica que cubre ya salió arriba sin
        // cobrar nada: lo básico nunca paga lo neuronal.
        if let Some(book) = &self.attention {
            if book
                .try_charge(AttentionClass::PercepcionNeuronal, adapter.cost_units())
                .is_err()
            {
                return self.absent("presupuesto_atencion_agotado");
            }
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
// Seleccion bajo demanda: real si el entorno lo provee, doble
// etiquetado con perdida declarada si no, y via basica si no hay
// ninguno. La seleccion nunca convierte un doble en real ni
// esconde la ausencia: el llamante pasa el resultado a la puerta,
// que degrada a `absent_declared` sin proveedor.
// ---------------------------------------------------------------------------

/// Modo de la seleccion de proveedor para una clase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionMode {
    /// Modelo real del entorno (identidad real).
    RealModel,
    /// Solo el doble etiquetado: cobertura degradada declarada.
    DoubleOnly,
    /// Sin proveedor: la percepcion degrada a la via basica.
    DegradedBasic,
}

/// Resultado de [`select_provider`]: el proveedor elegido (si
/// lo hay), su modo y, cuando no es el modelo real, la perdida
/// de cobertura declarada en un motivo cerrado.
pub struct ProviderSelection<'a> {
    pub provider: Option<&'a dyn DecisionProvider>,
    pub mode: SelectionMode,
    pub coverage_loss: Option<&'static str>,
    pub identity: ProviderIdentity,
}

impl<'a> ProviderSelection<'a> {
    pub fn is_real_model(&self) -> bool {
        matches!(self.mode, SelectionMode::RealModel)
    }
}

/// Selecciona el proveedor de una clase bajo demanda: el real
/// si el llamante lo obtuvo del entorno (sonda presente), el
/// doble etiquetado si no —con `coverage_loss:
/// sin_modelo_real:doble_etiquetado`— y ninguno si tampoco hay
/// doble —con `coverage_loss: sin_proveedor:via_basica`—. La
/// identidad devuelta es la del modo elegido (para `RealModel`
/// la real; en los demas casos, la del doble: es lo mas que el
/// entorno acredita sin modelo).
pub fn select_provider<'a>(
    adapter: AdapterKind,
    real: Option<&'a dyn DecisionProvider>,
    double: Option<&'a dyn DecisionProvider>,
) -> ProviderSelection<'a> {
    if let Some(provider) = real {
        ProviderSelection {
            provider: Some(provider),
            mode: SelectionMode::RealModel,
            coverage_loss: None,
            identity: adapter.real_identity(),
        }
    } else if let Some(provider) = double {
        ProviderSelection {
            provider: Some(provider),
            mode: SelectionMode::DoubleOnly,
            coverage_loss: Some("sin_modelo_real:doble_etiquetado"),
            identity: adapter.double_identity(),
        }
    } else {
        ProviderSelection {
            provider: None,
            mode: SelectionMode::DegradedBasic,
            coverage_loss: Some("sin_proveedor:via_basica"),
            identity: adapter.double_identity(),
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

/// Sonda del runtime OCR local: presencia del binario, su
/// version (`tesseract --version`, primera linea) y los
/// idiomas instalados (`tesseract --list-langs`). Presencia
/// no es reconocimiento: el reconocimiento real se mide con
/// [`recognize_with_tesseract`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TesseractProbe {
    pub present: bool,
    pub version: Option<String>,
    /// Idiomas con datos instalados en esta maquina (p. ej.
    /// `eng`, `spa`); vacio si el binario no responde.
    pub languages: Vec<String>,
}

/// Idioma OCR por defecto cuando el llamante no declara uno:
/// el proveedor real lo pasa explicito (`-l eng`) para que la
/// medida no dependa de la configuracion del entorno.
pub const DEFAULT_OCR_LANG: &str = "eng";

fn run_tesseract_probe_arg(arg: &str) -> Option<String> {
    let spawned = std::process::Command::new("tesseract")
        .arg(arg)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    match run_with_deadline(spawned, Duration::from_secs(5)) {
        Ok(output) if output.status.success() => {
            Some(String::from_utf8_lossy(&output.stdout).into_owned())
        }
        _ => None,
    }
}

pub fn probe_tesseract() -> TesseractProbe {
    let Some(text) = run_tesseract_probe_arg("--version") else {
        return TesseractProbe {
            present: false,
            version: None,
            languages: Vec::new(),
        };
    };
    let version = text.lines().next().map(str::trim).map(str::to_string);
    // `--list-langs`: primera linea de cabecera, una por idioma.
    let languages = run_tesseract_probe_arg("--list-langs")
        .map(|out| {
            out.lines()
                .skip(1)
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    TesseractProbe {
        present: true,
        version,
        languages,
    }
}

fn temp_image_path() -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("begira-ocr-{}-{}.img", std::process::id(), stamp))
}

/// Ejecuta tesseract sobre la imagen transitoria y devuelve
/// su salida tal cual. Errores cerrados: binario ausente,
/// idioma sin datos instalados, temporal no escribible,
/// plazo excedido o salida no exitosa.
fn run_tesseract(image_bytes: &[u8], lang: &str, tsv: bool) -> Result<String, &'static str> {
    let probe = probe_tesseract();
    if !probe.present {
        return Err("tesseract_ausente");
    }
    if !probe.languages.iter().any(|l| l == lang) {
        return Err("idioma_ausente");
    }
    let path = temp_image_path();
    std::fs::write(&path, image_bytes).map_err(|_| "temporal_no_escribible")?;
    let mut command = std::process::Command::new("tesseract");
    command
        .arg(&path)
        .arg("stdout")
        .arg("-l")
        .arg(lang)
        .arg("--psm")
        .arg("6");
    if tsv {
        command.arg("tsv");
    }
    let spawned = command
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
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Reconocimiento OCR real y transitorio: escribe la imagen
/// en un temporal bajo `TMPDIR`, corre `tesseract <img>
/// stdout -l eng --psm 6` con plazo duro, borra el temporal y
/// devuelve las lineas no vacias. La imagen no queda
/// retenida en el proceso begira mas alla de la llamada.
pub fn recognize_with_tesseract(image_bytes: &[u8]) -> Result<Vec<String>, &'static str> {
    recognize_with_tesseract_lang(image_bytes, DEFAULT_OCR_LANG)
}

/// Como [`recognize_with_tesseract`] declarando el idioma:
/// si los datos de ese idioma no estan instalados en la
/// maquina, error cerrado `idioma_ausente` (limite declarado,
/// nunca una lectura fingida en otro idioma).
pub fn recognize_with_tesseract_lang(
    image_bytes: &[u8],
    lang: &str,
) -> Result<Vec<String>, &'static str> {
    let out = run_tesseract(image_bytes, lang, false)?;
    Ok(out
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect())
}

/// Tokens OCR reales con la confianza que tesseract publica
/// por palabra (salida `tsv`, `conf` 0–100 → permilles):
/// es la entrada declarada que el proveedor real reparte con
/// el mismo algoritmo que el doble. Sin palabras legibles,
/// lista vacia (limite observado, no error): imagen pequena
/// o ruidosa puede no dar ningun token.
pub fn recognize_tokens_with_tesseract_lang(
    image_bytes: &[u8],
    lang: &str,
) -> Result<Vec<OcrToken>, &'static str> {
    let out = run_tesseract(image_bytes, lang, true)?;
    let mut tokens = Vec::new();
    for line in out.lines().skip(1) {
        let cols: Vec<&str> = line.split('\t').collect();
        // level,page,block,par,line,word,left,top,width,height,conf,text
        if cols.len() < 12 || cols[0] != "5" {
            continue;
        }
        let text = cols[11].trim();
        let Ok(conf) = cols[10].trim().parse::<f32>() else {
            continue;
        };
        if text.is_empty() || conf < 0.0 {
            continue;
        }
        let permille = (conf * 10.0).round().clamp(0.0, 1000.0) as u32;
        tokens.push(OcrToken {
            text: text.to_string(),
            confidence: Permille::new(permille).expect("confianza acotada a 1000"),
        });
    }
    Ok(tokens)
}

/// Proveedor OCR real (`tesseract-ocr`): alimenta el mismo
/// reparto de eleccion que el doble, pero los tokens salen del
/// binario tesseract del entorno sobre la imagen declarada por
/// referencia (transitoria: vive solo durante la llamada). La
/// version de binario se captura al construir y se declara con
/// [`Self::binary_version`]; si el binario o el idioma faltan al
/// decidir, se abstiene y registra el fallo
/// ([`FailureReporting`]) en vez de inventar una lectura.
#[derive(Debug)]
pub struct TesseractOcrProvider {
    inputs: RefCell<BTreeMap<String, Vec<u8>>>,
    lang: String,
    binary_version: Option<String>,
    ttl_ms: u64,
    calls: Cell<usize>,
    questions_seen: Cell<usize>,
    failures: Cell<u64>,
    last_error: Cell<Option<&'static str>>,
    last_elapsed_ms: Cell<u64>,
}

impl TesseractOcrProvider {
    pub fn new() -> Self {
        Self::with_lang(DEFAULT_OCR_LANG)
    }

    pub fn with_lang(lang: &str) -> Self {
        Self {
            inputs: RefCell::new(BTreeMap::new()),
            lang: lang.to_string(),
            binary_version: probe_tesseract().version,
            ttl_ms: 60_000,
            calls: Cell::new(0),
            questions_seen: Cell::new(0),
            failures: Cell::new(0),
            last_error: Cell::new(None),
            last_elapsed_ms: Cell::new(0),
        }
    }

    /// Version del binario tesseract detectada al construir
    /// (`None` si no habia binario: el proveedor fallara
    /// declarado al decidir).
    pub fn binary_version(&self) -> Option<&str> {
        self.binary_version.as_deref()
    }

    pub fn lang(&self) -> &str {
        &self.lang
    }

    /// Imagen declarada para la referencia: bytes que solo se
    /// usan dentro de la llamada al runtime.
    pub fn declare(self, reference: &str, image_bytes: Vec<u8>) -> Self {
        self.inputs
            .borrow_mut()
            .insert(reference.to_string(), image_bytes);
        self
    }

    pub fn declare_ref(&self, reference: &str, image_bytes: Vec<u8>) {
        self.inputs
            .borrow_mut()
            .insert(reference.to_string(), image_bytes);
    }

    pub fn calls(&self) -> usize {
        self.calls.get()
    }

    pub fn questions_seen(&self) -> usize {
        self.questions_seen.get()
    }

    /// Pared de la ultima llamada real al runtime, en ms.
    pub fn last_elapsed_ms(&self) -> u64 {
        self.last_elapsed_ms.get()
    }
}

impl Default for TesseractOcrProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl DecisionProvider for TesseractOcrProvider {
    fn provider_id(&self) -> &str {
        OCR_REAL_PROVIDER_ID
    }

    fn provider_version(&self) -> u32 {
        OCR_REAL_PROVIDER_VERSION
    }

    fn decide(&self, batch: &DecisionBatch) -> BatchOutcome {
        self.calls.set(self.calls.get() + 1);
        self.questions_seen
            .set(self.questions_seen.get() + batch.questions.len());
        let inputs = self.inputs.borrow();
        let mut answers: Vec<QuestionAnswer> = Vec::with_capacity(batch.questions.len());
        for question in &batch.questions {
            let outcome = match (&question.ask.kind, &question.context) {
                (QuestionKind::Choice { options }, Some(context)) => {
                    match inputs.get(&context.reference) {
                        None => abstain(AbstainReason::InsufficientContext),
                        Some(image) => {
                            let started = Instant::now();
                            let recognized =
                                recognize_tokens_with_tesseract_lang(image, &self.lang);
                            self.last_elapsed_ms
                                .set(started.elapsed().as_millis() as u64);
                            match recognized {
                                Ok(tokens) => choice_outcome(options, &tokens),
                                Err(error) => {
                                    self.failures.set(self.failures.get() + 1);
                                    self.last_error.set(Some(error));
                                    abstain(AbstainReason::InsufficientContext)
                                }
                            }
                        }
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
            answered_at_ms: batch.issued_at_ms,
            expires_at_ms: batch.issued_at_ms.saturating_add(self.ttl_ms),
            cost_units: AdapterKind::Ocr.cost_units(),
            answers,
        }
    }
}

impl FailureReporting for TesseractOcrProvider {
    fn last_error(&self) -> Option<&'static str> {
        self.last_error.get()
    }

    fn failures(&self) -> u64 {
        self.failures.get()
    }
}

// ---------------------------------------------------------------------------
// Sonda de adaptadores: estado honesto por clase. El doble OCR convive con
// el runtime real medible; OmniParser y Dexter reales son NOT_RUN declarado
// (sin modelo descargado no hay medida, y jamas un PASS en su lugar).
// ---------------------------------------------------------------------------

/// Descubrimiento del modelo real de una clase en el entorno.
/// `present` exige comando y pesos resueltos (OCR: binario e
/// idiomas). `checks` guarda la comprobacion exacta de cada
/// ruta consultada —variable de entorno, `PATH`, directorio por
/// defecto— con su resultado, para que un `NOT_RUN` sea
/// reproducible y no una afirmacion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RealModelProbe {
    pub adapter: AdapterKind,
    pub present: bool,
    pub command: Option<PathBuf>,
    pub weights: Option<PathBuf>,
    /// Primera linea de `<comando> --version` si responde.
    pub version: Option<String>,
    pub checks: Vec<String>,
    pub detail: String,
}

fn probe_command_version(command: &Path) -> Option<String> {
    let spawned = std::process::Command::new(command)
        .arg("--version")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    match run_with_deadline(spawned, Duration::from_secs(5)) {
        Ok(output) if output.status.success() => String::from_utf8_lossy(&output.stdout)
            .lines()
            .next()
            .map(str::trim)
            .map(str::to_string),
        _ => None,
    }
}

/// Sondea el modelo real de una clase sin descargar ni
/// instalar nada: variables de entorno declaradas, nombre en
/// `PATH` y directorio de pesos por defecto, en ese orden.
/// Para OCR delega en [`probe_tesseract`] (binario + version +
/// idiomas instalados).
pub fn probe_real_model(adapter: AdapterKind) -> RealModelProbe {
    if adapter == AdapterKind::Ocr {
        let probe = probe_tesseract();
        let command = find_binary("tesseract");
        let mut checks = vec![match &command {
            Some(path) => format!("PATH:tesseract->{}", path.display()),
            None => "PATH:tesseract->ausente".to_string(),
        }];
        checks.push(match &probe.version {
            Some(version) => format!("tesseract --version->{version}"),
            None => "tesseract --version->sin_respuesta".to_string(),
        });
        checks.push(format!(
            "tesseract --list-langs->{} idiomas: {}",
            probe.languages.len(),
            probe.languages.join(",")
        ));
        let present = probe.present && command.is_some();
        let detail = if present {
            format!(
                "modelo real presente: {} ({} idiomas instalados); medible sin descarga",
                probe.version.as_deref().unwrap_or("tesseract sin-version"),
                probe.languages.len()
            )
        } else {
            format!("modelo real NOT_RUN; comprobaciones: {}", checks.join("; "))
        };
        return RealModelProbe {
            adapter,
            present,
            command,
            weights: None,
            version: probe.version,
            checks,
            detail,
        };
    }

    let (cmd_env, weights_env, binary_name) = match adapter {
        AdapterKind::OmniParser => (OMNIPARSER_CMD_ENV, OMNIPARSER_WEIGHTS_ENV, "omniparser"),
        AdapterKind::Dexter => (DEXTER_CMD_ENV, DEXTER_WEIGHTS_ENV, "dexter"),
        AdapterKind::Ocr => unreachable!("OCR sondeado arriba"),
    };
    let mut checks: Vec<String> = Vec::new();

    // Comando: variable de entorno (ruta o nombre) o PATH.
    let env_cmd = std::env::var(cmd_env).ok().filter(|v| !v.is_empty());
    let command: Option<PathBuf> = match &env_cmd {
        Some(value) => {
            let path = PathBuf::from(value);
            let resolved = if path.components().count() > 1 || path.exists() {
                path.exists().then_some(path.clone())
            } else {
                find_binary(value)
            };
            checks.push(format!(
                "env:{cmd_env}={value}->{}",
                match &resolved {
                    Some(p) => p.display().to_string(),
                    None => "no_resuelto".to_string(),
                }
            ));
            resolved
        }
        None => {
            checks.push(format!("env:{cmd_env}->sin_definir"));
            let found = find_binary(binary_name);
            checks.push(format!(
                "PATH:{binary_name}->{}",
                match &found {
                    Some(p) => p.display().to_string(),
                    None => "ausente".to_string(),
                }
            ));
            found
        }
    };

    // Pesos: variable de entorno (ruta existente) o directorio
    // por defecto declarado.
    let env_weights = std::env::var(weights_env).ok().filter(|v| !v.is_empty());
    let weights: Option<PathBuf> = match &env_weights {
        Some(value) => {
            let path = PathBuf::from(value);
            let ok = path.exists();
            checks.push(format!(
                "env:{weights_env}={value}->{}",
                if ok { "presente" } else { "ausente" }
            ));
            ok.then_some(path)
        }
        None => {
            checks.push(format!("env:{weights_env}->sin_definir"));
            match default_model_dir(adapter) {
                Some(dir) => {
                    let ok = dir.exists();
                    checks.push(format!(
                        "pesos_por_defecto:{}->{}",
                        dir.display(),
                        if ok { "presente" } else { "ausente" }
                    ));
                    ok.then_some(dir)
                }
                None => {
                    checks.push("pesos_por_defecto->sin_base_declarada".to_string());
                    None
                }
            }
        }
    };

    let version = command.as_deref().and_then(probe_command_version);
    checks.push(match &version {
        Some(v) => format!("--version->{v}"),
        None => "--version->sin_respuesta_o_sin_comando".to_string(),
    });

    let present = command.is_some() && weights.is_some();
    let detail = if present {
        format!(
            "modelo real presente: comando {}; pesos {}; identificable sin descarga",
            command.as_ref().unwrap().display(),
            weights.as_ref().unwrap().display()
        )
    } else {
        let missing = match (command.is_some(), weights.is_some()) {
            (false, false) => "sin comando ni pesos declarados",
            (false, true) => "sin comando declarado",
            (true, false) => "sin pesos declarados",
            (true, true) => unreachable!("presente"),
        };
        format!(
            "modelo real NOT_RUN ({missing}); comprobaciones: {}",
            checks.join("; ")
        )
    };
    RealModelProbe {
        adapter,
        present,
        command,
        weights,
        version,
        checks,
        detail,
    }
}

/// Extrae un entero (permilles) de un JSON plano declarado:
/// busca `"clave"` y lee el primer entero tras `:`. Parser
/// minimo del contrato de salida de los comandos reales; lo
/// no parseable es fallo del proveedor, nunca un 0 fingido.
fn json_permille(text: &str, key: &str) -> Option<u32> {
    let needle = format!("\"{key}\"");
    let at = text.find(&needle)?;
    let rest = &text[at + needle.len()..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    let value: u64 = digits.parse().ok()?;
    Some(value.min(1000) as u32)
}

/// Ejecuta un comando real declarado con plazo duro y
/// devuelve su stdout. Errores cerrados del runtime.
fn run_external_command(command: &Path, args: &[String]) -> Result<String, &'static str> {
    let spawned = std::process::Command::new(command)
        .args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn();
    let child = spawned.map_err(|_| "comando_ausente")?;
    let output = run_with_deadline(child, Duration::from_secs(30))?;
    if !output.status.success() {
        return Err("comando_error");
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Proveedor OmniParser real (`omniparser-real`): grounding
/// por comando externo declarado sobre la imagen de la
/// referencia. Contrato de salida en la cabecera del modulo.
/// Falla declarado ([`FailureReporting`]) si el comando no
/// responde el JSON pactado; una caja bajo el umbral es
/// abstencion, no fallo.
#[derive(Debug)]
pub struct OmniParserRealProvider {
    command: PathBuf,
    weights: PathBuf,
    inputs: RefCell<BTreeMap<String, Vec<u8>>>,
    ttl_ms: u64,
    calls: Cell<usize>,
    questions_seen: Cell<usize>,
    failures: Cell<u64>,
    last_error: Cell<Option<&'static str>>,
    last_elapsed_ms: Cell<u64>,
}

impl OmniParserRealProvider {
    pub fn new(command: PathBuf, weights: PathBuf) -> Self {
        Self {
            command,
            weights,
            inputs: RefCell::new(BTreeMap::new()),
            ttl_ms: 60_000,
            calls: Cell::new(0),
            questions_seen: Cell::new(0),
            failures: Cell::new(0),
            last_error: Cell::new(None),
            last_elapsed_ms: Cell::new(0),
        }
    }

    /// Construye desde la sonda del entorno; sin modelo real
    /// presente, error cerrado `modelo_real_not_run` (la sonda
    /// conserva las comprobaciones exactas).
    pub fn from_probe(probe: &RealModelProbe) -> Result<Self, &'static str> {
        match (&probe.command, &probe.weights) {
            (Some(command), Some(weights)) if probe.present => {
                Ok(Self::new(command.clone(), weights.clone()))
            }
            _ => Err("modelo_real_not_run"),
        }
    }

    pub fn declare(self, reference: &str, image_bytes: Vec<u8>) -> Self {
        self.inputs
            .borrow_mut()
            .insert(reference.to_string(), image_bytes);
        self
    }

    pub fn declare_ref(&self, reference: &str, image_bytes: Vec<u8>) {
        self.inputs
            .borrow_mut()
            .insert(reference.to_string(), image_bytes);
    }

    pub fn calls(&self) -> usize {
        self.calls.get()
    }

    pub fn last_elapsed_ms(&self) -> u64 {
        self.last_elapsed_ms.get()
    }

    fn record_failure(&self, error: &'static str) {
        self.failures.set(self.failures.get() + 1);
        self.last_error.set(Some(error));
    }
}

impl DecisionProvider for OmniParserRealProvider {
    fn provider_id(&self) -> &str {
        OMNIPARSER_REAL_PROVIDER_ID
    }

    fn provider_version(&self) -> u32 {
        OMNIPARSER_REAL_PROVIDER_VERSION
    }

    fn decide(&self, batch: &DecisionBatch) -> BatchOutcome {
        self.calls.set(self.calls.get() + 1);
        self.questions_seen
            .set(self.questions_seen.get() + batch.questions.len());
        let inputs = self.inputs.borrow();
        let mut answers: Vec<QuestionAnswer> = Vec::with_capacity(batch.questions.len());
        for question in &batch.questions {
            let outcome = match (&question.ask.kind, &question.context) {
                (QuestionKind::Locate, Some(context)) => match inputs.get(&context.reference) {
                    None => abstain(AbstainReason::InsufficientContext),
                    Some(image) => {
                        let outcome = self.ground(image, &context.reference);
                        match outcome {
                            Ok(Some((x, y))) => answered(AnswerValue::Locate { x, y }),
                            Ok(None) => abstain(AbstainReason::InsufficientContext),
                            Err(error) => {
                                self.record_failure(error);
                                abstain(AbstainReason::InsufficientContext)
                            }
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
            answered_at_ms: batch.issued_at_ms,
            expires_at_ms: batch.issued_at_ms.saturating_add(self.ttl_ms),
            cost_units: AdapterKind::OmniParser.cost_units(),
            answers,
        }
    }
}

impl OmniParserRealProvider {
    /// `Ok(Some((x, y)))` caja sobre el umbral; `Ok(None)`
    /// bajo el umbral (abstencion); `Err` fallo del comando.
    fn ground(
        &self,
        image: &[u8],
        reference: &str,
    ) -> Result<Option<(Permille, Permille)>, &'static str> {
        let path = temp_image_path();
        std::fs::write(&path, image).map_err(|_| "temporal_no_escribible")?;
        let args = vec![
            path.display().to_string(),
            "--weights".to_string(),
            self.weights.display().to_string(),
            "--prompt".to_string(),
            reference.to_string(),
        ];
        let started = Instant::now();
        let result = run_external_command(&self.command, &args);
        self.last_elapsed_ms
            .set(started.elapsed().as_millis() as u64);
        let _ = std::fs::remove_file(&path);
        let text = result?;
        let (Some(x), Some(y), Some(confidence)) = (
            json_permille(&text, "x"),
            json_permille(&text, "y"),
            json_permille(&text, "confidence"),
        ) else {
            return Err("salida_no_parseable");
        };
        if confidence < MIN_CONFIDENCE_PERMILLE {
            return Ok(None);
        }
        Ok(Some((
            Permille::new(x).expect("x acotado a 1000 en el parseo"),
            Permille::new(y).expect("y acotado a 1000 en el parseo"),
        )))
    }
}

impl FailureReporting for OmniParserRealProvider {
    fn last_error(&self) -> Option<&'static str> {
        self.last_error.get()
    }

    fn failures(&self) -> u64 {
        self.failures.get()
    }
}

/// Proveedor Dexter real (`dexter-real`): verificacion de
/// resultado por comando externo declarado sobre la imagen de
/// la referencia. Misma disciplina de fallos que OmniParser;
/// la zona gris es abstencion, no fallo.
#[derive(Debug)]
pub struct DexterRealProvider {
    command: PathBuf,
    weights: PathBuf,
    inputs: RefCell<BTreeMap<String, Vec<u8>>>,
    ttl_ms: u64,
    calls: Cell<usize>,
    questions_seen: Cell<usize>,
    failures: Cell<u64>,
    last_error: Cell<Option<&'static str>>,
    last_elapsed_ms: Cell<u64>,
}

impl DexterRealProvider {
    pub fn new(command: PathBuf, weights: PathBuf) -> Self {
        Self {
            command,
            weights,
            inputs: RefCell::new(BTreeMap::new()),
            ttl_ms: 60_000,
            calls: Cell::new(0),
            questions_seen: Cell::new(0),
            failures: Cell::new(0),
            last_error: Cell::new(None),
            last_elapsed_ms: Cell::new(0),
        }
    }

    /// Como [`OmniParserRealProvider::from_probe`].
    pub fn from_probe(probe: &RealModelProbe) -> Result<Self, &'static str> {
        match (&probe.command, &probe.weights) {
            (Some(command), Some(weights)) if probe.present => {
                Ok(Self::new(command.clone(), weights.clone()))
            }
            _ => Err("modelo_real_not_run"),
        }
    }

    pub fn declare(self, reference: &str, image_bytes: Vec<u8>) -> Self {
        self.inputs
            .borrow_mut()
            .insert(reference.to_string(), image_bytes);
        self
    }

    pub fn declare_ref(&self, reference: &str, image_bytes: Vec<u8>) {
        self.inputs
            .borrow_mut()
            .insert(reference.to_string(), image_bytes);
    }

    pub fn calls(&self) -> usize {
        self.calls.get()
    }

    pub fn last_elapsed_ms(&self) -> u64 {
        self.last_elapsed_ms.get()
    }

    fn record_failure(&self, error: &'static str) {
        self.failures.set(self.failures.get() + 1);
        self.last_error.set(Some(error));
    }

    /// `Ok(Some(p))` veredicto decisivo; `Ok(None)` zona gris
    /// (abstencion); `Err` fallo del comando.
    fn verify(&self, image: &[u8]) -> Result<Option<Permille>, &'static str> {
        let path = temp_image_path();
        std::fs::write(&path, image).map_err(|_| "temporal_no_escribible")?;
        let args = vec![
            path.display().to_string(),
            "--weights".to_string(),
            self.weights.display().to_string(),
        ];
        let started = Instant::now();
        let result = run_external_command(&self.command, &args);
        self.last_elapsed_ms
            .set(started.elapsed().as_millis() as u64);
        let _ = std::fs::remove_file(&path);
        let text = result?;
        let Some(p) = json_permille(&text, "p_visible") else {
            return Err("salida_no_parseable");
        };
        let decisive = p >= MIN_CONFIDENCE_PERMILLE || p <= 1000 - MIN_CONFIDENCE_PERMILLE;
        Ok(decisive.then(|| Permille::new(p).expect("p_visible acotado a 1000 en el parseo")))
    }
}

impl DecisionProvider for DexterRealProvider {
    fn provider_id(&self) -> &str {
        DEXTER_REAL_PROVIDER_ID
    }

    fn provider_version(&self) -> u32 {
        DEXTER_REAL_PROVIDER_VERSION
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
                    None => abstain(AbstainReason::InsufficientContext),
                    Some(image) => match self.verify(image) {
                        Ok(Some(p)) => answered(AnswerValue::Bool { p_true: p }),
                        Ok(None) => abstain(AbstainReason::InsufficientContext),
                        Err(error) => {
                            self.record_failure(error);
                            abstain(AbstainReason::InsufficientContext)
                        }
                    },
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
            answered_at_ms: batch.issued_at_ms,
            expires_at_ms: batch.issued_at_ms.saturating_add(self.ttl_ms),
            cost_units: AdapterKind::Dexter.cost_units(),
            answers,
        }
    }
}

impl FailureReporting for DexterRealProvider {
    fn last_error(&self) -> Option<&'static str> {
        self.last_error.get()
    }

    fn failures(&self) -> u64 {
        self.failures.get()
    }
}

/// Modo declarado de un adaptador en la sonda.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdapterMode {
    /// Doble etiquetado en el crate + runtime real presente
    /// y medible localmente (solo OCR).
    DoublePlusRealRuntime,
    /// Modelo real presente en el entorno (comando + pesos).
    RealAvailable,
    /// Solo el doble etiquetado: el modelo real es NOT_RUN.
    DoubleOnlyNotRun,
}

impl AdapterMode {
    pub fn label(self) -> &'static str {
        match self {
            AdapterMode::DoublePlusRealRuntime => "double+real_runtime",
            AdapterMode::RealAvailable => "real_available",
            AdapterMode::DoubleOnlyNotRun => "double_only_not_run",
        }
    }
}

/// Estado declarado de un adaptador especializado, con la
/// identidad real sondeada y las comprobaciones exactas que
/// la sostienen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterProbe {
    pub adapter: AdapterKind,
    pub mode: AdapterMode,
    pub detail: String,
    pub gpu_units_per_call: u64,
    pub cpu_units_per_call: u64,
    pub real_present: bool,
    pub real_version: Option<String>,
    pub checks: Vec<String>,
}

/// Sonda de los tres adaptadores con el modelo real de cada
/// clase sondeado en el entorno ([`probe_real_model`]). Nunca
/// descarga nada ni finge medida: lo no presente se declara
/// `NOT_RUN` con sus comprobaciones.
pub fn probe_adapters() -> Vec<AdapterProbe> {
    [
        AdapterKind::Ocr,
        AdapterKind::OmniParser,
        AdapterKind::Dexter,
    ]
    .into_iter()
    .map(|adapter| {
        let real = probe_real_model(adapter);
        let mode = if real.present {
            if adapter == AdapterKind::Ocr {
                AdapterMode::DoublePlusRealRuntime
            } else {
                AdapterMode::RealAvailable
            }
        } else {
            AdapterMode::DoubleOnlyNotRun
        };
        let article = match adapter {
            AdapterKind::Ocr => "reconocimiento",
            AdapterKind::OmniParser => "grounding",
            AdapterKind::Dexter => "verificacion",
        };
        let detail = if real.present {
            format!("doble etiquetado en el crate; {}", real.detail)
        } else {
            format!(
                "{} solo sobre el doble etiquetado; {}",
                article, real.detail
            )
        };
        AdapterProbe {
            adapter,
            mode,
            detail,
            gpu_units_per_call: adapter.gpu_units(),
            cpu_units_per_call: adapter.cpu_units(),
            real_present: real.present,
            real_version: real.version,
            checks: real.checks,
        }
    })
    .collect()
}

/// JSON de la sonda `begira perception`: semantica primero
/// declarado, estados por adaptador y presupuesto por
/// defecto. Cada fila declara el proveedor doble y el real de
/// su clase, si el real esta presente en el entorno, su
/// version detectada y las comprobaciones exactas. Sondear
/// nunca llama a ningun modelo de inferencia.
pub fn render_probe_json(probes: &[AdapterProbe]) -> String {
    let rows: Vec<String> = probes
        .iter()
        .map(|p| {
            let checks: Vec<String> = p.checks.iter().map(|c| json_string(c)).collect();
            format!(
                "{{\"adapter\":{},\"mode\":{},\"detail\":{},\"provider\":{},\"real_provider\":{},\"real_present\":{},\"real_version\":{},\"checks\":[{}],\"gpu_units_per_call\":{},\"cpu_units_per_call\":{}}}",
                json_string(p.adapter.label()),
                json_string(p.mode.label()),
                json_string(&p.detail),
                json_string(p.adapter.double_provider_id()),
                json_string(p.adapter.real_provider_id()),
                p.real_present,
                match &p.real_version {
                    Some(version) => json_string(version),
                    None => "null".to_string(),
                },
                checks.join(","),
                p.gpu_units_per_call,
                p.cpu_units_per_call,
            )
        })
        .collect();
    format!(
        "{{\"schema\":{},\"schema_version\":{},\"semantic_first\":true,\"adapters\":[{}],\"budget\":{},\"note\":\"sondear no llama a ningun modelo de inferencia: lo ausente se declara NOT_RUN con sus comprobaciones\"}}",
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

    /// BEG-144 AC1+AC2: con la clase neuronal a cero, la vía
    /// especializada degrada declarado sin llamar al doble ni
    /// cobrar el compartido; la vía semántica que cubre sigue
    /// resolviendo sin tocar el libro neuronal.
    #[test]
    fn atencion_neuronal_a_cero_deniega_y_semantica_sigue() {
        use crate::attention::{AttentionBudget, AttentionLimits};
        let book = Arc::new(AttentionBudget::new(AttentionLimits::zero_costly()));
        let gate = PerceptionGate::with_attention(
            SharedBudget::with_defaults(),
            Arc::clone(&book),
        );
        let provider = ocr_provider();
        let denied = gate.evaluate_perception(
            &canvas(),
            AdapterKind::Ocr,
            Some(&provider),
            &ocr_batch("canvas-aceptar", &["ACEPTAR", "CANCELAR"]),
            1_500,
        );
        assert_eq!(
            denied.route.absent_reason(),
            Some("presupuesto_atencion_agotado")
        );
        assert_eq!(provider.calls(), 0, "denegado: el doble no fue llamado");
        assert_eq!(denied.budget.cpu_used, 0, "tampoco se cobro el compartido");
        assert!(denied.candidates().is_empty());
        let snap = gate.attention_snapshot().expect("libro cableado");
        assert_eq!(snap.neuronal.used_units, 0);
        assert_eq!(snap.neuronal.denied, 1);

        // La básica/semántica no paga lo neuronal: cubrir es
        // resolver sin adaptador, con el libro a cero intacto.
        let covering = SemanticObservation {
            source: SemanticSource::DomAx,
            covers_target: true,
        };
        let free = gate.evaluate_perception(
            &covering,
            AdapterKind::Ocr,
            Some(&provider),
            &ocr_batch("canvas-aceptar", &["ACEPTAR", "CANCELAR"]),
            1_500,
        );
        assert_eq!(free.route, PerceptionRoute::SemanticFirst);
        let snap = gate.attention_snapshot().expect("libro cableado");
        assert_eq!(snap.neuronal.denied, 1, "cubrir no vuelve a denegar");
        assert_eq!(snap.neuronal.used_units, 0);
    }

    /// BEG-144: con hueco, la puerta cobra la clase neuronal
    /// con el coste declarado del adaptador, además del
    /// compartido (doble igual que real: aquí el doble OCR).
    #[test]
    fn atencion_neuronal_cobra_el_coste_de_la_clase() {
        use crate::attention::{AttentionBudget, AttentionLimits};
        let book = Arc::new(AttentionBudget::new(AttentionLimits::new(64, 64, 4)));
        let gate = PerceptionGate::with_attention(
            SharedBudget::with_defaults(),
            Arc::clone(&book),
        );
        let provider = ocr_provider();
        let report = gate.evaluate_perception(
            &canvas(),
            AdapterKind::Ocr,
            Some(&provider),
            &ocr_batch("canvas-aceptar", &["ACEPTAR", "CANCELAR"]),
            1_500,
        );
        assert_eq!(report.candidates().len(), 1);
        assert_eq!(provider.calls(), 1);
        let snap = gate.attention_snapshot().expect("libro cableado");
        assert_eq!(snap.neuronal.used_units, AdapterKind::Ocr.cost_units());
        assert_eq!(snap.neuronal.admitted, 1);
        assert_eq!(snap.neuronal.denied, 0);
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
        bitmap_pgm_variant(words, 6, 0)
    }

    /// Como [`bitmap_pgm`] con escala por glifo y ruido
    /// determinista (LCG): `noise_permille` de cada pixel se
    /// invierte, para medir los limites de tamano y ruido del
    /// OCR real con entradas reproducibles.
    fn bitmap_pgm_variant(words: &[&str], scale: usize, noise_permille: u32) -> Vec<u8> {
        let S = scale;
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
        if noise_permille > 0 {
            let mut state: u32 = 0x2545_F491;
            for pixel in px.iter_mut() {
                state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                if (state >> 16) % 1000 < noise_permille {
                    *pixel = 255 - *pixel;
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

    // -- BEG-147: identidad doble/real, seleccion bajo demanda y
    //    degradacion declarada. Los comandos de guion de estas
    //    pruebas ejercitan la mecanica de los proveedores reales
    //    (proceso externo + parseo + puerta), nunca miden el
    //    modelo OmniParser/Dexter: eso sigue NOT_RUN declarado
    //    en la sonda cuando el entorno no lo provee. --

    const OCR_FIXTURE_PNG: &[u8] = include_bytes!("../tests/fixtures/beg-143/ocr-texto.png");

    fn locate_batch(reference: &str, provider_id: &str) -> DecisionBatch {
        batch(vec![question(
            "localizar",
            "perception.ui_grounding",
            QuestionKind::Locate,
            Some(ctx(reference, provider_id)),
        )])
    }

    fn bool_batch(reference: &str, provider_id: &str) -> DecisionBatch {
        batch(vec![question(
            "verifica",
            "perception.outcome_verify",
            QuestionKind::Bool,
            Some(ctx(reference, provider_id)),
        )])
    }

    #[test]
    fn identidades_doble_y_real_separadas_con_costo() {
        for adapter in [
            AdapterKind::Ocr,
            AdapterKind::OmniParser,
            AdapterKind::Dexter,
        ] {
            let doble = adapter.double_identity();
            let real = adapter.real_identity();
            assert_eq!(doble.class, ProviderClass::Double);
            assert!(!doble.is_real_model());
            assert_eq!(doble.provider_id, adapter.double_provider_id());
            assert_eq!(real.class, ProviderClass::RealModel);
            assert!(real.is_real_model());
            assert_eq!(real.provider_id, adapter.real_provider_id());
            assert_ne!(doble.provider_id, real.provider_id);
            // Mismo coste de clase en ambos caminos; la pared
            // real la declara el proveedor, no la identidad.
            assert_eq!(doble.cost_units(), real.cost_units());
            assert_eq!(real.cost_units(), adapter.cost_units());
            assert!(adapter.accepts_provider_id(doble.provider_id));
            assert!(adapter.accepts_provider_id(real.provider_id));
            assert_eq!(
                adapter.class_of_provider_id(real.provider_id),
                Some(ProviderClass::RealModel)
            );
            assert_eq!(
                adapter.class_of_provider_id(doble.provider_id),
                Some(ProviderClass::Double)
            );
        }
        // El real de otra clase no es aceptado aqui.
        assert!(!AdapterKind::Ocr.accepts_provider_id(AdapterKind::Dexter.real_provider_id()));
    }

    #[test]
    fn seleccion_degrada_con_perdida_declarada() {
        let doble = ocr_provider();
        let real = TesseractOcrProvider::new();

        let only_double = select_provider(AdapterKind::Ocr, None, Some(&doble));
        assert_eq!(only_double.mode, SelectionMode::DoubleOnly);
        assert!(!only_double.is_real_model());
        assert_eq!(
            only_double.coverage_loss,
            Some("sin_modelo_real:doble_etiquetado")
        );
        assert_eq!(only_double.identity.class, ProviderClass::Double);

        let with_real = select_provider(AdapterKind::Ocr, Some(&real), Some(&doble));
        assert_eq!(with_real.mode, SelectionMode::RealModel);
        assert!(with_real.is_real_model());
        assert_eq!(with_real.coverage_loss, None);
        assert_eq!(with_real.identity.provider_id, OCR_REAL_PROVIDER_ID);

        let none = select_provider(
            AdapterKind::Ocr,
            None::<&dyn DecisionProvider>,
            None::<&dyn DecisionProvider>,
        );
        assert_eq!(none.mode, SelectionMode::DegradedBasic);
        assert_eq!(none.coverage_loss, Some("sin_proveedor:via_basica"));
        assert!(none.provider.is_none());

        // Degradada a la via basica: la puerta declara la
        // ausencia y la busqueda semantica sigue resolviendo.
        let gate = PerceptionGate::with_default_budget();
        let report = gate.evaluate_perception(
            &canvas(),
            AdapterKind::Ocr,
            none.provider,
            &ocr_batch("canvas-aceptar", &["ACEPTAR", "CANCELAR"]),
            1_500,
        );
        assert_eq!(report.route.absent_reason(), Some("modelo_ausente"));
        let nodes = [ax_node("button", Some("Guardar"))];
        assert!(semantic_find(&nodes, "button", Some("Guardar")).is_some());
    }

    #[test]
    fn probe_real_not_run_con_comprobaciones_exactas() {
        // Sin variables declaradas por el llamante: la sonda ha
        // de mostrar cada ruta consultada y su resultado.
        let keys = [
            OMNIPARSER_CMD_ENV,
            OMNIPARSER_WEIGHTS_ENV,
            DEXTER_CMD_ENV,
            DEXTER_WEIGHTS_ENV,
        ];
        let saved: Vec<(&str, Option<std::ffi::OsString>)> =
            keys.iter().map(|k| (*k, std::env::var_os(k))).collect();
        for key in keys {
            std::env::remove_var(key);
        }
        let omni = probe_real_model(AdapterKind::OmniParser);
        let dexter = probe_real_model(AdapterKind::Dexter);
        for key in saved {
            match key.1 {
                Some(value) => std::env::set_var(key.0, value),
                None => std::env::remove_var(key.0),
            }
        }
        for (probe, cmd_env, weights_env) in [
            (&omni, OMNIPARSER_CMD_ENV, OMNIPARSER_WEIGHTS_ENV),
            (&dexter, DEXTER_CMD_ENV, DEXTER_WEIGHTS_ENV),
        ] {
            assert!(
                probe
                    .checks
                    .iter()
                    .any(|c| c.contains(&format!("env:{cmd_env}"))),
                "{}: {checks:?}",
                probe.adapter.label(),
                checks = probe.checks
            );
            assert!(
                probe
                    .checks
                    .iter()
                    .any(|c| c.contains(&format!("env:{weights_env}"))),
                "{checks:?}",
                checks = probe.checks
            );
            assert!(
                probe
                    .checks
                    .iter()
                    .any(|c| c.contains("pesos_por_defecto:") && c.contains("models")),
                "{checks:?}",
                checks = probe.checks
            );
            if !probe.present {
                assert!(
                    probe.detail.contains("NOT_RUN"),
                    "{}: {}",
                    probe.adapter.label(),
                    probe.detail
                );
                assert_eq!(probe.version, None, "sin comando no hay version declarada");
            }
        }
        let dir = default_model_dir(AdapterKind::OmniParser).expect("HOME en el entorno");
        assert!(dir.ends_with("models/omniparser"), "{}", dir.display());

        // Sin sonda presente no hay proveedor real construible.
        let absent = RealModelProbe {
            adapter: AdapterKind::OmniParser,
            present: false,
            command: None,
            weights: None,
            version: None,
            checks: omni.checks.clone(),
            detail: omni.detail.clone(),
        };
        assert_eq!(
            OmniParserRealProvider::from_probe(&absent).err(),
            Some("modelo_real_not_run")
        );
        assert_eq!(
            DexterRealProvider::from_probe(&absent).err(),
            Some("modelo_real_not_run")
        );

        // La sonda `begira perception` publica presencia real y
        // comprobaciones por adaptador.
        let json = render_probe_json(&probe_adapters());
        assert!(
            json.contains("\"real_provider\":\"tesseract-ocr\""),
            "{json}"
        );
        assert!(json.contains("\"adapter\":\"omniparser\""), "{json}");
        assert!(json.contains("\"checks\":["), "{json}");
        assert!(json.contains("NOT_RUN"), "{json}");
    }

    #[test]
    fn json_permille_parsea_el_contrato_declarado() {
        let out = "{\"x\":500,\"y\":250,\"confidence\":910}";
        assert_eq!(json_permille(out, "x"), Some(500));
        assert_eq!(json_permille(out, "y"), Some(250));
        assert_eq!(json_permille(out, "confidence"), Some(910));
        assert_eq!(
            json_permille("{\"x\":1500}", "x"),
            Some(1000),
            "acotado a 1000"
        );
        assert_eq!(json_permille(out, "p_visible"), None);
        assert_eq!(json_permille("{\"x\":\"nada\"}", "x"), None);
        assert_eq!(json_permille("sin json", "x"), None);
    }

    #[cfg(unix)]
    fn scripted_command(name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!(
            "begira147-{name}-{}-{}.sh",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("guion de prueba");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("guion ejecutable");
        path
    }

    #[cfg(unix)]
    fn dummy_weights() -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "begira147-pesos-{}-{}.bin",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::write(&path, b"pesos-de-prueba-no-es-un-modelo").expect("pesos de prueba");
        path
    }

    #[cfg(unix)]
    #[test]
    fn omniparser_real_ejercita_comando_y_degrada_si_falla() {
        let weights = dummy_weights();
        let script = scripted_command(
            "omni-ok",
            "printf '%s\\n' '{\"x\":500,\"y\":250,\"confidence\":910}'",
        );
        let provider = OmniParserRealProvider::new(script.clone(), weights.clone())
            .declare("canvas-boton", OCR_FIXTURE_PNG.to_vec());
        let gate = PerceptionGate::with_default_budget();
        let report = gate.evaluate_real_typed(
            &canvas(),
            AdapterKind::OmniParser,
            &provider,
            &locate_batch("canvas-boton", OMNIPARSER_REAL_PROVIDER_ID),
            1_500,
        );
        assert_eq!(
            report.route,
            PerceptionRoute::Specialized {
                adapter: AdapterKind::OmniParser
            }
        );
        let candidates = report.candidates();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].basis.id(), "decision.omniparser-real@v1");
        assert_eq!(
            candidates[0].value,
            AnswerValue::Locate {
                x: Permille::new(500).unwrap(),
                y: Permille::new(250).unwrap(),
            }
        );
        assert_eq!(provider.failures(), 0);
        assert_eq!(report.budget.gpu_used, OMNIPARSER_GPU_UNITS);
        println!(
            "BEG147-OMNI-REAL-CMD elapsed_ms={} (mecanica de comando externo; modelo NOT_RUN en este entorno)",
            provider.last_elapsed_ms()
        );

        // Fallo del comando: degrada a ausente declarado con el
        // contador de fallos, sin candidato y con la via
        // semantica intacta.
        let failing = OmniParserRealProvider::new(PathBuf::from("/bin/false"), weights.clone())
            .declare("canvas-boton", OCR_FIXTURE_PNG.to_vec());
        let gate2 = PerceptionGate::with_default_budget();
        let degraded = gate2.evaluate_real_typed(
            &canvas(),
            AdapterKind::OmniParser,
            &failing,
            &locate_batch("canvas-boton", OMNIPARSER_REAL_PROVIDER_ID),
            1_500,
        );
        assert_eq!(degraded.route.absent_reason(), Some("proveedor_real_fallo"));
        assert!(degraded.candidates().is_empty());
        assert_eq!(degraded.counters.provider_failures, 1);
        assert_eq!(failing.failures(), 1);
        assert_eq!(failing.last_error(), Some("comando_error"));
        assert_eq!(degraded.budget.gpu_used, OMNIPARSER_GPU_UNITS);
        let nodes = [ax_node("button", Some("Guardar"))];
        assert!(semantic_find(&nodes, "button", Some("Guardar")).is_some());

        let _ = std::fs::remove_file(&script);
        let _ = std::fs::remove_file(&weights);
    }

    #[cfg(unix)]
    #[test]
    fn dexter_real_ejercita_comando_y_zona_gris_abstiene() {
        let weights = dummy_weights();
        let script = scripted_command("dexter-ok", "printf '%s\\n' '{\"p_visible\":880}'");
        let provider = DexterRealProvider::new(script.clone(), weights.clone())
            .declare("canvas-ok", OCR_FIXTURE_PNG.to_vec());
        let gate = PerceptionGate::with_default_budget();
        let report = gate.evaluate_real_typed(
            &canvas(),
            AdapterKind::Dexter,
            &provider,
            &bool_batch("canvas-ok", DEXTER_REAL_PROVIDER_ID),
            1_500,
        );
        assert_eq!(report.candidates().len(), 1);
        assert_eq!(report.candidates()[0].basis.id(), "decision.dexter-real@v1");
        assert_eq!(
            report.candidates()[0].value,
            AnswerValue::Bool {
                p_true: Permille::new(880).unwrap(),
            }
        );
        assert_eq!(provider.failures(), 0);

        // Zona gris del comando: abstencion sin fallo declarado.
        let gris_script = scripted_command("dexter-gris", "printf '%s\\n' '{\"p_visible\":500}'");
        let gris = DexterRealProvider::new(gris_script.clone(), weights.clone())
            .declare("canvas-gris", OCR_FIXTURE_PNG.to_vec());
        let gate2 = PerceptionGate::with_default_budget();
        let abstained = gate2.evaluate_real_typed(
            &canvas(),
            AdapterKind::Dexter,
            &gris,
            &bool_batch("canvas-gris", DEXTER_REAL_PROVIDER_ID),
            1_500,
        );
        assert!(abstained.candidates().is_empty());
        assert_eq!(abstained.counters.provider_failures, 0);
        assert_eq!(gris.failures(), 0, "la zona gris no es fallo del proveedor");
        println!(
            "BEG147-DEXTER-REAL-CMD elapsed_ms={} (mecanica de comando externo; modelo NOT_RUN en este entorno)",
            provider.last_elapsed_ms()
        );

        let _ = std::fs::remove_file(&script);
        let _ = std::fs::remove_file(&gris_script);
        let _ = std::fs::remove_file(&weights);
    }

    // -- BEG-147 AC2: limites observados del OCR real. Cada
    //    prueba se salta declarada solo si tesseract no esta en
    //    esta maquina; aqui esta presente y corre de verdad. --

    #[test]
    fn ocr_real_fixture_beg143_y_tokens_con_confianza() {
        let probe = probe_tesseract();
        if !probe.present {
            println!("BEG147-OCR-FIXTURE tesseract=absent (declarado, sin instalar nada)");
            return;
        }
        let started = Instant::now();
        let lines = recognize_with_tesseract(OCR_FIXTURE_PNG).expect("lectura del fixture");
        let elapsed_ms = started.elapsed().as_millis();
        let joined = lines.join(" ").to_lowercase();
        assert!(joined.contains("hola"), "fixture: {lines:?}");
        assert!(joined.contains("begira"), "fixture: {lines:?}");

        let tokens = recognize_tokens_with_tesseract_lang(OCR_FIXTURE_PNG, DEFAULT_OCR_LANG)
            .expect("tokens tsv del fixture");
        assert!(
            tokens
                .iter()
                .any(|t| t.text == "hola" && t.confidence.value() > 0),
            "tokens: {tokens:?}"
        );
        assert!(
            tokens.iter().any(|t| t.text == "begira"),
            "tokens: {tokens:?}"
        );

        // El mismo fixture leido en espanol (datos instalados).
        if probe.languages.iter().any(|l| l == "spa") {
            let spa = recognize_with_tesseract_lang(OCR_FIXTURE_PNG, "spa")
                .expect("lectura spa del fixture");
            let spa_joined = spa.join(" ").to_lowercase();
            assert!(spa_joined.contains("hola"), "spa: {spa:?}");
        }
        println!(
            "BEG147-OCR-FIXTURE lines={lines:?} tokens={} elapsed_ms={elapsed_ms} lang={} version={}",
            tokens.len(),
            probe.languages.join(","),
            probe.version.as_deref().unwrap_or("sin-version"),
        );
    }

    #[test]
    fn ocr_real_limite_idioma_ausente_declara_error() {
        if !probe_tesseract().present {
            println!("BEG147-OCR-IDIOMA tesseract=absent (declarado, sin instalar nada)");
            return;
        }
        assert_eq!(
            recognize_with_tesseract_lang(OCR_FIXTURE_PNG, "xyz"),
            Err("idioma_ausente"),
            "idioma sin datos instalados: error declarado, no lectura fingida"
        );
        assert_eq!(
            recognize_tokens_with_tesseract_lang(OCR_FIXTURE_PNG, "xyz"),
            Err("idioma_ausente")
        );
    }

    #[test]
    fn ocr_real_limite_tamano_y_ruido() {
        if !probe_tesseract().present {
            println!("BEG147-OCR-LIMITES tesseract=absent (declarado, sin instalar nada)");
            return;
        }
        let words = ["ACEPTAR", "GUARDAR", "CANCELAR"];
        let hits = |image: &[u8]| -> usize {
            let lines = recognize_with_tesseract(image).unwrap_or_default();
            let joined = lines.join(" ");
            words.iter().filter(|w| joined.contains(**w)).count()
        };
        let clean = hits(&bitmap_pgm_variant(&words, 6, 0));
        let small = hits(&bitmap_pgm_variant(&words, 1, 0));
        let noisy = hits(&bitmap_pgm_variant(&words, 6, 300));
        println!(
            "BEG147-OCR-LIMITES clean_escala6={clean}/3 pequena_escala1={small}/3 ruido300={noisy}/3"
        );
        assert_eq!(clean, 3, "la entrada legible de referencia se lee entera");
        assert!(
            small < clean,
            "limite de tamano observado en esta maquina: escala1={small} < escala6={clean}"
        );
        assert!(
            noisy < clean,
            "limite de ruido observado en esta maquina: ruido={noisy} < limpio={clean}"
        );
    }

    #[test]
    fn ocr_real_proveedor_via_puerta() {
        if !probe_tesseract().present {
            println!("BEG147-OCR-GATE tesseract=absent (declarado, sin instalar nada)");
            return;
        }
        let provider = TesseractOcrProvider::new().declare("fixture", OCR_FIXTURE_PNG.to_vec());
        assert!(
            provider.binary_version().is_some(),
            "la version del binario real se declara al construir"
        );
        let gate = PerceptionGate::with_default_budget();
        let report = gate.evaluate_real_typed(
            &canvas(),
            AdapterKind::Ocr,
            &provider,
            &batch(vec![question(
                "leer-texto",
                "perception.ocr_read",
                QuestionKind::Choice {
                    options: vec![
                        "hola".to_string(),
                        "begira".to_string(),
                        "adios".to_string(),
                    ],
                },
                Some(ctx("fixture", OCR_REAL_PROVIDER_ID)),
            )]),
            1_500,
        );
        assert_eq!(report.candidates().len(), 1);
        let candidate = &report.candidates()[0];
        assert_eq!(candidate.basis.id(), "decision.tesseract-ocr@v1");
        if let AnswerValue::Choice { distribution } = &candidate.value {
            let best = distribution
                .iter()
                .max_by_key(|(_, p)| p.value())
                .map(|(o, _)| o.as_str());
            assert_eq!(best, Some("hola"), "distribucion: {distribution:?}");
        } else {
            panic!("eleccion esperada, no {:?}", candidate.value);
        }
        assert_eq!(provider.failures(), 0);
        assert_eq!(report.budget.cpu_used, OCR_CPU_UNITS);
        println!(
            "BEG147-OCR-GATE binario={} elapsed_ms={} calls={}",
            provider.binary_version().unwrap_or("sin-version"),
            provider.last_elapsed_ms(),
            provider.calls(),
        );
    }
}
