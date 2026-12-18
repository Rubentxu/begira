//! Anfitrión de analizadores WASM con datos y recursos acotados
//! (BEG-033): «una regla de dominio sin distribuir un nuevo ejecutable».
//!
//! Decisiones (documentadas, no implícitas):
//! - **Dónde corre**: en el proceso Begira, con wasmtime real, pero
//!   NUNCA en el hilo principal de la sesión. Cada ejecución crea un
//!   `Store` e instancia nuevos; el código de terceros no comparte
//!   memoria con la aplicación, así que interrumpirlo no tumba la
//!   sesión y las demás reglas continúan (AC#2).
//! - **Identificación explícita del complemento (BEG-103)**: todo
//!   binario entrante se clasifica ANTES de compilar con
//!   `identify_complement` por su cabecera (`\0asm` + versión/capa):
//!   módulo core (`01 00 00 00`) o componente WIT (`0d 00 01 00`).
//!   El resultado viaja en `RunOutcome`/`CompilationRecord`
//!   (tipo, huella FNV-1a, bytes, coste de compilación medido
//!   aparte y firmas de exportación), así que el llamador puede
//!   saber qué tipo de complemento ha aceptado el anfitrión. Un
//!   componente WIT en el producto NO se compila como módulo core
//!   ni se disfraza de error genérico: recibe
//!   `unsupported_complement_kind` declarado antes de `Module::new`.
//! - **Contrato versionado y firmado (AC#1, BEG-069)**: forma
//!   normativa en `wit/analyzer.wit` (paquete
//!   `begira:analyzer@0.1.0` = versión 1). Un número de versión solo
//!   NUNCA basta para declarar compatible un módulo: la ruta core
//!   exacta (`RuleHost::run`) valida ANTES de instanciar el conjunto
//!   exacto de exportaciones y firmas core que el WIT baja a esta
//!   ABI (`memory`, `begira_contract_version: () -> i32`,
//!   `begira_alloc: (i32) -> i32`, `begira_analyze: (i32, i32) -> i64`).
//!   Cualquier desviación —falta, firma distinta o exportación
//!   fuera del conjunto— se rechaza con `signature_mismatch`
//!   declarado sin ejecutar código del invitado. Solo con la firma
//!   aceptada se llama `begira_contract_version`; si declara otra
//!   versión, rechazo `incompatible_contract` sin entregar el lote.
//!   Ojo (BEG-103): esta validación es de la ABI core, NO un enlace
//!   ni una validación del modelo de componentes WIT; el conjunto
//!   exacto no convierte un módulo core en componente compatible.
//! - **Ruta legacy explícita (AC#2)**: `RuleHost::run_legacy` conserva
//!   el camino del módulo anterior (BEG-033): instancia, handshake
//!   de versión y recuperación de funciones tipadas core, sin
//!   validación de conjunto exacto. Sigue exigiendo las firmas core
//!   al recuperarlas, pero tampoco es validación WIT: para una
//!   exportación extra, por ejemplo, la ruta core exacta rechaza y
//!   la legacy ejecuta —en ambos casos es un módulo core.
//! - **SUSTITUCIÓN DECLARADA**: las reglas circulan como módulos
//!   core `wasm32-unknown-unknown` con ABI equivalente (handshake de
//!   versión + lote en memoria + respuesta empaquetada
//!   `ptr|len<<32`), no como componentes wasmtime: en este entorno
//!   no están disponibles la macro `component-model` de wasmtime 46
//!   (crate ausente sin red) ni el target `wasm32-wasip2`, así que el
//!   enlace WIT real de componentes no es ejecutable aquí. La tabla
//!   de firmas anterior es el equivalente ejecutable y exigible de
//!   `wit/analyzer.wit`; su límite es que los tipos WIT de registro
//!   bajan a `ptr|len` y no se contrastan campo a campo como haría
//!   el modelo de componentes. Se compensa inspeccionando además
//!   los imports del módulo y validando cada hallazgo contra el
//!   vocabulario cerrado. Los límites de recursos son wasmtime
//!   reales en ambos casos (fuel, epoch, limiter, tamaño) y, desde
//!   BEG-069, abarcan el ciclo completo (instanciar, versión,
//!   alloc y analyze) con un único presupuesto que no se renueva
//!   por fase.
//! - **Importaciones denegadas (AC#3)**: superficie vacía. No enlazamos
//!   WASI ni ningún import: el host rechaza TODO módulo que declare
//!   imports (red, archivos, actuación) antes de instanciar, con la
//!   lista declarada en el error. Sin imports, instanciar = `&[]`.
//! - **Entrada filtrada por sesión (AC#3)**: `FilteredBatch` se
//!   construye por sesión con nombres de operación saneados (lista
//!   cerrada de caracteres) y tamaño acotado; la API de ejecución
//!   recibe UN lote y una instancia fresca por ejecución: no existe
//!   registro compartido del que mezclar datos de otra sesión.
//! - **Salida solo tipada (AC#1)**: la respuesta es texto
//!   `F\t<código>\t<operación>\t<dur_ms>` por línea; el anfitrión
//!   valida código contra {slow-operation, failed-operation},
//!   operación saneada, duración numérica, nº de hallazgos y bytes
//!   totales. Cualquier desvío = error declarado, sin hallazgos.
//! - **Límites duros (AC#2)**: fuel (CPU), deadline de epoch con
//!   ticker en hilo aparte (tiempo), `ResourceLimiter` por store
//!   (memoria) y tope de respuesta. Al agotarse, la regla muere con
//!   error tipado y el anfitrión (mismo `RuleHost`) sigue sirviendo.
#![allow(dead_code)]

use std::fmt;
#[cfg(feature = "wasm-analyzer")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(feature = "wasm-analyzer")]
use std::sync::Arc;
use std::time::Duration;

#[cfg(feature = "wasm-analyzer")]
use wasmtime::{
    Config, Engine, ExternType, Instance, Module, ResourceLimiter, Store, TypedFunc, ValType,
};

/// Versión de contrato soportada (= `@0.1.0` del WIT).
pub const CONTRACT_VERSION: i32 = 1;
/// Vocabulario cerrado de códigos de hallazgo (AC#1).
pub const FINDING_CODES: [&str; 2] = ["slow-operation", "failed-operation"];

/// Tipo de complemento entrante, identificado por la cabecera del
/// binario ANTES de compilar nada (BEG-103). Es la respuesta a
/// «qué tipo de complemento ha aceptado el anfitrión»: un módulo
/// core heredado NO es un componente WIT validado, y viceversa.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ComplementKind {
    /// Módulo core `wasm32` (versión `01 00 00 00`): la ABI de las
    /// reglas actuales (`begira_*`), rutas core exacta y legacy.
    CoreModule,
    /// Componente del modelo de componentes WIT (versión
    /// `0d 00 01 00`): en el producto no se enlaza (sin feature
    /// `component-model` de wasmtime); se ejercita en el
    /// laboratorio `lab/103-componentes` y aquí se diagnostica.
    WitComponent,
}

impl ComplementKind {
    /// Nombre estable del tipo (JSON y diagnósticos).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::CoreModule => "core_module",
            Self::WitComponent => "wit_component",
        }
    }
}

impl fmt::Display for ComplementKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Identifica el tipo de complemento por su cabecera, sin motor ni
/// ejecución (solo std: válido también en el perfil ligero).
/// Binario demasiado corto, magia `\0asm` ausente o
/// versión/capa desconocida = `InvalidComponent` declarado.
pub fn identify_complement(bytes: &[u8]) -> Result<ComplementKind, RuleError> {
    const MAGIC: [u8; 4] = [0x00, 0x61, 0x73, 0x6d];
    if bytes.len() < 8 {
        return Err(RuleError::InvalidComponent {
            reason: format!(
                "binario demasiado corto para identificar (${} bytes; hacen falta 8 de cabecera)",
                bytes.len()
            ),
        });
    }
    if bytes[0..4] != MAGIC {
        return Err(RuleError::InvalidComponent {
            reason: format!(
                "sin cabecera wasm (magia {:?}); no se identifica como módulo core ni como componente WIT",
                &bytes[0..4]
            ),
        });
    }
    match &bytes[4..8] {
        [0x01, 0x00, 0x00, 0x00] => Ok(ComplementKind::CoreModule),
        [0x0d, 0x00, 0x01, 0x00] => Ok(ComplementKind::WitComponent),
        other => Err(RuleError::InvalidComponent {
            reason: format!(
                "versión/capa wasm desconocida {:02x?}; esperada core 01000000 o componente 0d000100",
                other
            ),
        }),
    }
}

/// Huella determinista del binario (FNV-1a de 64 bits, hex de 16):
/// reproducible entre ejecuciones y perfiles —a diferencia del
/// `DefaultHasher` con claves aleatorias— pero NO criptográfica;
/// sirve para reconocer «el mismo complemento», nunca para
/// autenticar su procedencia.
pub fn complement_fingerprint(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Registro de compilación, medido APARTE de la ejecución
/// (BEG-103): qué se compiló (tipo y huella), cuánto ocupaba,
/// cuánto costó compilarlo y qué firmas de exportación declara.
/// Se obtiene con `RuleHost::inspect` o viaja en `RunOutcome`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompilationRecord {
    pub kind: ComplementKind,
    pub fingerprint: String,
    pub byte_len: usize,
    /// Coste de `Module::new` (o `Component::new` en el laboratorio),
    /// en milisegundos de reloj de pared de esta máquina. No incluye
    /// instanciar ni ejecutar la regla.
    pub compile_ms: u64,
    /// Firmas de exportación tal como las declara el binario
    /// compilado (p. ej. `begira_analyze: (i32, i32) -> i64`).
    pub types: Vec<String>,
}

/// Resultado de una ejecución aceptada: hallazgos más la
/// identificación del complemento que los produjo (BEG-103).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunOutcome {
    pub findings: Vec<Finding>,
    /// Tipo de complemento aceptado por el anfitrión (en el producto
    /// siempre `core_module`: la ruta WIT no se enlaza aquí).
    pub kind: ComplementKind,
    /// Compilación registrada aparte de la ejecución.
    pub compilation: CompilationRecord,
}

const MAX_OPERATION_LEN: usize = 64;
const MAX_ENTRIES: usize = 4096;
const MAX_SESSION_LEN: usize = 64;

/// Límites por ejecución de una regla.
#[derive(Clone, Debug)]
pub struct ResourceLimits {
    /// Presupuesto de fuel para el ciclo completo de ejecución
    /// (instanciar + versión + alloc + analyze), sin renovación
    /// por fase (BEG-069).
    pub fuel: u64,
    /// Ticks de epoch hasta el deadline del ciclo completo.
    pub epoch_ticks: u64,
    /// Intervalo entre incrementos de epoch del hilo ticker
    /// (1 tick ≈ este intervalo de reloj de pared).
    pub tick_interval: Duration,
    /// Tope de memoria lineal del store (bytes).
    pub max_memory_bytes: usize,
    /// Tope de bytes de la respuesta del componente.
    pub max_response_bytes: usize,
    /// Tope de hallazgos devueltos.
    pub max_findings: usize,
    /// Tope de bytes del lote entregado.
    pub max_batch_bytes: usize,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        Self {
            fuel: 50_000_000,
            epoch_ticks: 1000,
            tick_interval: Duration::from_millis(1),
            max_memory_bytes: 16 * 1024 * 1024,
            max_response_bytes: 64 * 1024,
            max_findings: 256,
            max_batch_bytes: 256 * 1024,
        }
    }
}

/// Una operación observada ya filtrada (solo campos permitidos).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchEntry {
    pub operation: String,
    pub duration_ms: u64,
    pub failed: bool,
}

/// Hallazgo tipado validado por el anfitrión.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub code: String,
    pub operation: String,
    pub duration_ms: u64,
}

/// Error declarado de una regla: nunca tumba al anfitrión ni a la sesión.
#[derive(Clone, Debug)]
pub enum RuleError {
    IncompatibleContract { declared: i32, supported: i32 },
    ImportDenied { imports: Vec<String> },
    FuelExhausted,
    Timeout,
    MemoryLimit,
    OversizedResponse { declared: usize, limit: usize },
    TooManyFindings { declared: usize, limit: usize },
    InvalidResponse { reason: String },
    InvalidBatch { reason: String },
    InvalidComponent { reason: String },
    /// El binario es un componente WIT y esta ruta del producto solo
    /// enlaza módulos core (BEG-103): identificado por cabecera
    /// antes de compilar, nunca confundido con un módulo inválido.
    UnsupportedComplementKind {
        kind: ComplementKind,
        route: &'static str,
    },
    SignatureMismatch { reason: String },
    Trap { message: String },
    /// El motor no está incluido en este perfil de compilación
    /// (BEG-068): error declarado, nunca éxito fingido ni pánico.
    EngineUnavailable,
}

impl RuleError {
    /// Nombre estable del tipo de error (para JSON y tests).
    pub fn kind(&self) -> &'static str {
        match self {
            Self::IncompatibleContract { .. } => "incompatible_contract",
            Self::ImportDenied { .. } => "import_denied",
            Self::FuelExhausted => "fuel_exhausted",
            Self::Timeout => "timeout",
            Self::MemoryLimit => "memory_limit",
            Self::OversizedResponse { .. } => "oversized_response",
            Self::TooManyFindings { .. } => "too_many_findings",
            Self::InvalidResponse { .. } => "invalid_response",
            Self::InvalidBatch { .. } => "invalid_batch",
            Self::InvalidComponent { .. } => "invalid_component",
            Self::UnsupportedComplementKind { .. } => "unsupported_complement_kind",
            Self::SignatureMismatch { .. } => "signature_mismatch",
            Self::Trap { .. } => "trap",
            Self::EngineUnavailable => "engine_unavailable",
        }
    }
}

impl fmt::Display for RuleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IncompatibleContract { declared, supported } => write!(
                f,
                "contrato incompatible: declara versión {declared}, el anfitrión soporta {supported}"
            ),
            Self::ImportDenied { imports } => {
                write!(f, "importaciones denegadas (superficie vacía): {}", imports.join(", "))
            }
            Self::FuelExhausted => write!(f, "presupuesto de CPU (fuel) agotado"),
            Self::Timeout => write!(f, "plazo de epoch agotado"),
            Self::MemoryLimit => write!(f, "límite de memoria del store alcanzado"),
            Self::OversizedResponse { declared, limit } => {
                write!(f, "respuesta de {declared} bytes sobre el límite de {limit}")
            }
            Self::TooManyFindings { declared, limit } => {
                write!(f, "demasiados hallazgos: {declared} sobre el límite de {limit}")
            }
            Self::InvalidResponse { reason } => write!(f, "respuesta inválida: {reason}"),
            Self::InvalidBatch { reason } => write!(f, "lote inválido: {reason}"),
            Self::InvalidComponent { reason } => write!(f, "componente inválido: {reason}"),
            Self::UnsupportedComplementKind { kind, route } => write!(
                f,
                "tipo de complemento no soportado en esta ruta: {kind} en la ruta {route}; \
                 el producto solo enlaza módulos core (sin validación WIT) y los componentes \
                 WIT se ejercitan en el laboratorio lab/103-componentes"
            ),
            Self::SignatureMismatch { reason } => {
                write!(f, "firma incompatible con el contrato aceptado: {reason}")
            }
            Self::Trap { message } => write!(f, "trampa del componente: {message}"),
            Self::EngineUnavailable => write!(
                f,
                "motor WASM no incluido en este perfil: recompila con la feature wasm-analyzer (perfil por defecto) para usar el analizador"
            ),
        }
    }
}

impl std::error::Error for RuleError {}

fn valid_name(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.chars().count() <= max
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
}

/// Lote filtrado de UNA sesión, listo para entregar (AC#3).
#[derive(Clone, Debug)]
pub struct FilteredBatch {
    session_id: String,
    wire: Vec<u8>,
}

impl FilteredBatch {
    /// Construye el lote de una sola sesión validando nombres y tamaño.
    /// Es el único camino de entrada: no hay API que mezcle sesiones.
    pub fn for_session(session_id: &str, entries: Vec<BatchEntry>) -> Result<Self, RuleError> {
        if !valid_name(session_id, MAX_SESSION_LEN) {
            return Err(RuleError::InvalidBatch {
                reason: format!("identificador de sesión no permitido: {session_id:?}"),
            });
        }
        if entries.len() > MAX_ENTRIES {
            return Err(RuleError::InvalidBatch {
                reason: format!("demasiadas entradas: {} > {MAX_ENTRIES}", entries.len()),
            });
        }
        let mut wire = String::new();
        for entry in &entries {
            if !valid_name(&entry.operation, MAX_OPERATION_LEN) {
                return Err(RuleError::InvalidBatch {
                    reason: format!("operación no permitida: {:?}", entry.operation),
                });
            }
            wire.push_str(&format!(
                "OP\t{}\t{}\t{}\n",
                entry.operation,
                entry.duration_ms,
                if entry.failed { "error" } else { "ok" }
            ));
        }
        if wire.len() > 1024 * 1024 {
            return Err(RuleError::InvalidBatch {
                reason: format!("lote de {} bytes sobre el máximo de 1 MiB", wire.len()),
            });
        }
        Ok(Self {
            session_id: session_id.to_string(),
            wire: wire.into_bytes(),
        })
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    fn wire(&self) -> &[u8] {
        &self.wire
    }
}

/// Estado por store: tope de memoria + marca de exceso del limiter
/// (permite clasificar el error real aunque la trampa sea genérica).
#[cfg(feature = "wasm-analyzer")]
struct StoreState {
    max_memory_bytes: usize,
    exceeded: Arc<AtomicBool>,
}

#[cfg(feature = "wasm-analyzer")]
impl ResourceLimiter for StoreState {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if desired > self.max_memory_bytes {
            self.exceeded.store(true, Ordering::SeqCst);
            Ok(false)
        } else {
            Ok(true)
        }
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(desired <= 1024)
    }

    fn instances(&self) -> usize {
        1
    }

    fn memories(&self) -> usize {
        1
    }

    fn tables(&self) -> usize {
        1
    }
}

/// Hilo que avanza el epoch del engine durante una llamada; al pararlo
/// se une y no queda ningún ticker vivo entre ejecuciones.
#[cfg(feature = "wasm-analyzer")]
struct EpochTicker {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

#[cfg(feature = "wasm-analyzer")]
impl EpochTicker {
    fn start(engine: Engine, interval: Duration) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            while !flag.load(Ordering::SeqCst) {
                engine.increment_epoch();
                std::thread::sleep(interval);
            }
        });
        Self {
            stop,
            handle: Some(handle),
        }
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(feature = "wasm-analyzer")]
impl Drop for EpochTicker {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Anfitrión wasmtime reutilizable: un `Engine` (fuel + epoch) y,
/// por ejecución, store e instancia frescos acotados. Sin la feature
/// `wasm-analyzer` (perfil ligero, BEG-068) no hay motor: construir o
/// ejecutar el anfitrión devuelve `EngineUnavailable` declarado.
#[cfg(feature = "wasm-analyzer")]
pub struct RuleHost {
    engine: Engine,
}

#[cfg(not(feature = "wasm-analyzer"))]
pub struct RuleHost {}

#[cfg(not(feature = "wasm-analyzer"))]
impl RuleHost {
    pub fn new() -> Result<Self, RuleError> {
        Err(RuleError::EngineUnavailable)
    }

    pub fn run(
        &self,
        _wasm_bytes: &[u8],
        _batch: &FilteredBatch,
        _limits: &ResourceLimits,
    ) -> Result<Vec<Finding>, RuleError> {
        Err(RuleError::EngineUnavailable)
    }

    pub fn run_legacy(
        &self,
        _wasm_bytes: &[u8],
        _batch: &FilteredBatch,
        _limits: &ResourceLimits,
    ) -> Result<Vec<Finding>, RuleError> {
        Err(RuleError::EngineUnavailable)
    }

    pub fn run_identified(
        &self,
        _wasm_bytes: &[u8],
        _batch: &FilteredBatch,
        _limits: &ResourceLimits,
    ) -> Result<RunOutcome, RuleError> {
        Err(RuleError::EngineUnavailable)
    }

    pub fn run_legacy_identified(
        &self,
        _wasm_bytes: &[u8],
        _batch: &FilteredBatch,
        _limits: &ResourceLimits,
    ) -> Result<RunOutcome, RuleError> {
        Err(RuleError::EngineUnavailable)
    }

    pub fn inspect(&self, _wasm_bytes: &[u8]) -> Result<CompilationRecord, RuleError> {
        Err(RuleError::EngineUnavailable)
    }
}

/// Firma core aceptada por el anfitrión: la bajada ejecutable del
/// contrato `wit/analyzer.wit` (BEG-069). La ruta core exacta la
/// exige exacta ANTES de instanciar; la versión numérica sola
/// nunca basta. Esto valida la ABI core, no enlaza el WIT.
#[cfg(feature = "wasm-analyzer")]
fn fmt_val_types(types: &[ValType]) -> String {
    let names: Vec<String> = types.iter().map(|t| t.to_string()).collect();
    format!("({})", names.join(", "))
}

#[cfg(feature = "wasm-analyzer")]
fn validate_contract_signature(module: &Module) -> Result<(), RuleError> {
    let mismatch = |reason: String| RuleError::SignatureMismatch { reason };
    let expected_funcs: [(&str, &[ValType], &[ValType]); 3] = [
        ("begira_contract_version", &[], &[ValType::I32]),
        ("begira_alloc", &[ValType::I32], &[ValType::I32]),
        (
            "begira_analyze",
            &[ValType::I32, ValType::I32],
            &[ValType::I64],
        ),
    ];
    let exports: Vec<(String, ExternType)> = module
        .exports()
        .map(|e| (e.name().to_string(), e.ty().clone()))
        .collect();
    let find = |name: &str| exports.iter().find(|(n, _)| n == name).map(|(_, ty)| ty);
    for (name, params, results) in expected_funcs {
        let expected = format!("{} -> {}", fmt_val_types(params), fmt_val_types(results));
        match find(name) {
            None => {
                return Err(mismatch(format!(
                    "falta la exportación {name} exigida por el contrato aceptado"
                )))
            }
            Some(ExternType::Func(func_ty)) => {
                let found_params: Vec<ValType> = func_ty.params().collect();
                let found_results: Vec<ValType> = func_ty.results().collect();
                if fmt_val_types(&found_params) != fmt_val_types(params)
                    || fmt_val_types(&found_results) != fmt_val_types(results)
                {
                    return Err(mismatch(format!(
                        "{name}: firma esperada {expected}; encontrada {} -> {}",
                        fmt_val_types(&found_params),
                        fmt_val_types(&found_results)
                    )));
                }
            }
            Some(_) => {
                return Err(mismatch(format!(
                    "{name}: se esperaba una función con firma {expected}"
                )))
            }
        }
    }
    match find("memory") {
        None => {
            return Err(mismatch(
                "falta la exportación memory exigida por el contrato aceptado".to_string(),
            ))
        }
        Some(ExternType::Memory(memory_ty)) if !memory_ty.is_64() => {}
        Some(ExternType::Memory(_)) => {
            return Err(mismatch(
                "memory: se esperaba memoria de 32 bits; encontrada memoria de 64 bits".to_string(),
            ))
        }
        Some(_) => {
            return Err(mismatch(
                "memory: se esperaba una memoria de 32 bits".to_string(),
            ))
        }
    }
    for (name, _) in &exports {
        let known = name == "memory"
            || expected_funcs
                .iter()
                .any(|(expected, _, _)| expected == name);
        if !known {
            return Err(mismatch(format!(
                "exportación fuera del contrato aceptado: {name}"
            )));
        }
    }
    Ok(())
}

#[cfg(feature = "wasm-analyzer")]
impl RuleHost {
    pub fn new() -> Result<Self, RuleError> {
        let mut config = Config::new();
        config.consume_fuel(true);
        config.epoch_interruption(true);
        config.max_wasm_stack(512 * 1024);
        let engine = Engine::new(&config).map_err(|e| RuleError::InvalidComponent {
            reason: format!("engine: {e}"),
        })?;
        Ok(Self { engine })
    }

    fn classify(error: &wasmtime::Error, exceeded: &AtomicBool) -> RuleError {
        if exceeded.load(Ordering::SeqCst) {
            return RuleError::MemoryLimit;
        }
        // La cadena de causas nombra el motivo real (fuel, epoch…);
        // el mensaje superior solo dice «error while executing…».
        let text = error
            .chain()
            .map(|cause| cause.to_string().to_lowercase())
            .collect::<Vec<_>>()
            .join("\n");
        if text.contains("fuel") {
            RuleError::FuelExhausted
        } else if text.contains("epoch") || text.contains("interrupt") || text.contains("deadline")
        {
            // Wasmtime 46 nombra la trampa de epoch «Interrupt» en la
            // causa raíz (comprobado); este anfitrión nunca interrumpe
            // un store por otro motivo, así que equivale a timeout.
            RuleError::Timeout
        } else {
            RuleError::Trap {
                message: format!("{error}"),
            }
        }
    }

    fn arm(store: &mut Store<StoreState>, limits: &ResourceLimits) {
        let _ = store.set_fuel(limits.fuel);
        store.set_epoch_deadline(limits.epoch_ticks);
    }

    /// Firmas de exportación de un módulo core ya compilado, para
    /// el registro de compilación (BEG-103). No instancia ni ejecuta.
    fn export_types_of(module: &Module) -> Vec<String> {
        module
            .exports()
            .map(|e| match e.ty() {
                ExternType::Func(func_ty) => {
                    let params: Vec<ValType> = func_ty.params().collect();
                    let results: Vec<ValType> = func_ty.results().collect();
                    format!(
                        "{}: {} -> {}",
                        e.name(),
                        fmt_val_types(&params),
                        fmt_val_types(&results)
                    )
                }
                ExternType::Memory(memory_ty) => format!(
                    "{}: memory{}",
                    e.name(),
                    if memory_ty.is_64() { "64" } else { "32" }
                ),
                _ => format!("{}: otro", e.name()),
            })
            .collect()
    }

    /// Identifica el complemento y, si es un módulo core, lo compila
    /// registrando el coste APARTE de cualquier ejecución (BEG-103).
    /// Un componente WIT se diagnostica aquí, antes de `Module::new`,
    /// con el nombre de la ruta que lo rechaza.
    fn compile_core(
        &self,
        wasm_bytes: &[u8],
        route: &'static str,
    ) -> Result<(Module, CompilationRecord), RuleError> {
        let kind = identify_complement(wasm_bytes)?;
        if kind != ComplementKind::CoreModule {
            return Err(RuleError::UnsupportedComplementKind { kind, route });
        }
        let started = std::time::Instant::now();
        let module =
            Module::new(&self.engine, wasm_bytes).map_err(|e| RuleError::InvalidComponent {
                reason: format!("{e}"),
            })?;
        let record = CompilationRecord {
            kind,
            fingerprint: complement_fingerprint(wasm_bytes),
            byte_len: wasm_bytes.len(),
            compile_ms: started.elapsed().as_millis() as u64,
            types: Self::export_types_of(&module),
        };
        Ok((module, record))
    }

    /// Inspecciona sin ejecutar (BEG-103): identifica el tipo de
    /// complemento y compila el módulo core registrando huella,
    /// tipos y coste de compilación, sin instanciar ni entregar
    /// lote alguno. Es el camino para saber qué aceptaría el
    /// anfitrión antes de ejecutar regla alguna.
    pub fn inspect(&self, wasm_bytes: &[u8]) -> Result<CompilationRecord, RuleError> {
        self.compile_core(wasm_bytes, "inspect (solo módulos core)")
            .map(|(_, record)| record)
    }

    /// Ruta core exacta (BEG-069): valida la firma exacta contra el
    /// conjunto aceptado antes de instanciar y ejecuta la regla con
    /// un único presupuesto para todo el ciclo. Devuelve solo
    /// hallazgos validados, o el error declarado de la regla (el
    /// anfitrión y la sesión continúan tras el error). Esto NO es
    /// validación WIT de componentes (BEG-103): el complemento
    /// aceptado es siempre un módulo core, y así se declara en
    /// `run_identified`.
    pub fn run(
        &self,
        wasm_bytes: &[u8],
        batch: &FilteredBatch,
        limits: &ResourceLimits,
    ) -> Result<Vec<Finding>, RuleError> {
        self.run_identified(wasm_bytes, batch, limits)
            .map(|outcome| outcome.findings)
    }

    /// Como `run`, pero el resultado identifica el complemento:
    /// tipo aceptado y compilación registrada aparte (BEG-103).
    pub fn run_identified(
        &self,
        wasm_bytes: &[u8],
        batch: &FilteredBatch,
        limits: &ResourceLimits,
    ) -> Result<RunOutcome, RuleError> {
        self.run_inner(wasm_bytes, batch, limits, true, "run (core exacta)")
    }

    /// Ruta legacy explícita para el módulo anterior (BEG-033): el
    /// mismo ciclo y presupuestos que `run`, pero sin la validación
    /// previa del conjunto exacto de exportaciones y firmas; la
    /// compatibilidad se decide al instanciar, con el handshake de
    /// versión y la recuperación de funciones tipadas core. Esta
    /// ruta tampoco declara validación WIT: acepta módulos core.
    pub fn run_legacy(
        &self,
        wasm_bytes: &[u8],
        batch: &FilteredBatch,
        limits: &ResourceLimits,
    ) -> Result<Vec<Finding>, RuleError> {
        self.run_legacy_identified(wasm_bytes, batch, limits)
            .map(|outcome| outcome.findings)
    }

    /// Como `run_legacy`, pero identificando el complemento.
    pub fn run_legacy_identified(
        &self,
        wasm_bytes: &[u8],
        batch: &FilteredBatch,
        limits: &ResourceLimits,
    ) -> Result<RunOutcome, RuleError> {
        self.run_inner(
            wasm_bytes,
            batch,
            limits,
            false,
            "run_legacy (core heredada)",
        )
    }

    fn run_inner(
        &self,
        wasm_bytes: &[u8],
        batch: &FilteredBatch,
        limits: &ResourceLimits,
        core_exact: bool,
        route: &'static str,
    ) -> Result<RunOutcome, RuleError> {
        // BEG-103: primero se sabe qué tipo de complemento es; un
        // componente WIT se diagnostica aquí y jamás llega a
        // `Module::new` disfrazado de módulo core inválido.
        let kind = identify_complement(wasm_bytes)?;
        if kind != ComplementKind::CoreModule {
            return Err(RuleError::UnsupportedComplementKind { kind, route });
        }
        if batch.wire().len() > limits.max_batch_bytes {
            return Err(RuleError::InvalidBatch {
                reason: format!(
                    "lote de {} bytes sobre el límite de {}",
                    batch.wire().len(),
                    limits.max_batch_bytes
                ),
            });
        }
        let (module, compilation) = self.compile_core(wasm_bytes, route)?;
        // AC#3: superficie vacía. Cualquier import declarado (red,
        // archivos o actuación) se deniega ANTES de
        // instanciar; nunca enlazamos WASI ni host functions.
        let imports: Vec<String> = module
            .imports()
            .map(|i| format!("{}.{}", i.module(), i.name()))
            .collect();
        if !imports.is_empty() {
            return Err(RuleError::ImportDenied { imports });
        }
        // BEG-069, ruta core exacta: la firma exacta se exige ANTES
        // de instanciar; ningún código del invitado corre si difiere.
        // La ruta legacy conserva el orden anterior a propósito.
        // Ninguna de las dos es validación WIT de componentes.
        if core_exact {
            validate_contract_signature(&module)?;
        }

        let exceeded = Arc::new(AtomicBool::new(false));
        let mut store = Store::new(
            &self.engine,
            StoreState {
                max_memory_bytes: limits.max_memory_bytes,
                exceeded: Arc::clone(&exceeded),
            },
        );
        store.limiter(|state| state as &mut dyn ResourceLimiter);

        // BEG-069: UN presupuesto para todo el ciclo (instanciar,
        // versión, alloc y analyze). No se renueva por fase y el
        // ticker corre desde antes de instanciar; su Drop lo para
        // en cualquier salida temprana.
        Self::arm(&mut store, limits);
        let mut ticker = EpochTicker::start(self.engine.clone(), limits.tick_interval);
        let instance =
            Instance::new(&mut store, &module, &[]).map_err(|e| Self::classify(&e, &exceeded))?;
        let memory = instance.get_memory(&mut store, "memory").ok_or_else(|| {
            RuleError::InvalidComponent {
                reason: "sin exportación `memory`".to_string(),
            }
        })?;

        // AC#1: handshake de versión ANTES de entregar el lote.
        let version_fn: TypedFunc<(), i32> = instance
            .get_typed_func(&mut store, "begira_contract_version")
            .map_err(|e| RuleError::InvalidComponent {
                reason: format!("sin begira_contract_version: {e}"),
            })?;
        let declared = version_fn
            .call(&mut store, ())
            .map_err(|e| Self::classify(&e, &exceeded))?;
        if declared != CONTRACT_VERSION {
            return Err(RuleError::IncompatibleContract {
                declared,
                supported: CONTRACT_VERSION,
            });
        }

        let alloc_fn: TypedFunc<i32, i32> = instance
            .get_typed_func(&mut store, "begira_alloc")
            .map_err(|e| RuleError::InvalidComponent {
                reason: format!("sin begira_alloc: {e}"),
            })?;
        let analyze_fn: TypedFunc<(i32, i32), i64> = instance
            .get_typed_func(&mut store, "begira_analyze")
            .map_err(|e| RuleError::InvalidComponent {
                reason: format!("sin begira_analyze: {e}"),
            })?;

        let wire = batch.wire();
        let ptr = alloc_fn
            .call(&mut store, wire.len() as i32)
            .map_err(|e| Self::classify(&e, &exceeded))?;
        memory
            .write(&mut store, ptr as usize, wire)
            .map_err(|e| RuleError::Trap {
                message: format!("escribir el lote en la memoria: {e}"),
            })?;

        let packed = analyze_fn.call(&mut store, (ptr, wire.len() as i32));
        ticker.stop();
        let packed = packed.map_err(|e| Self::classify(&e, &exceeded))?;

        let out_ptr = (packed & 0xFFFF_FFFF) as usize;
        let out_len = (packed >> 32) as usize;
        if out_len > limits.max_response_bytes {
            return Err(RuleError::OversizedResponse {
                declared: out_len,
                limit: limits.max_response_bytes,
            });
        }
        let mut buf = vec![0u8; out_len];
        memory
            .read(&store, out_ptr, &mut buf)
            .map_err(|_| RuleError::InvalidResponse {
                reason: "puntero de respuesta fuera de la memoria".to_string(),
            })?;
        let findings = parse_findings(&buf, limits)?;
        Ok(RunOutcome {
            findings,
            kind,
            compilation,
        })
    }
}

fn parse_findings(bytes: &[u8], limits: &ResourceLimits) -> Result<Vec<Finding>, RuleError> {
    let text = std::str::from_utf8(bytes).map_err(|_| RuleError::InvalidResponse {
        reason: "respuesta no UTF-8".to_string(),
    })?;
    let mut findings = Vec::new();
    for line in text.lines() {
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() != 4 || parts[0] != "F" {
            return Err(RuleError::InvalidResponse {
                reason: format!("línea no es un hallazgo: {line:?}"),
            });
        }
        let code = parts[1];
        if !FINDING_CODES.contains(&code) {
            return Err(RuleError::InvalidResponse {
                reason: format!("código fuera del vocabulario del contrato: {code:?}"),
            });
        }
        if !valid_name(parts[2], MAX_OPERATION_LEN) {
            return Err(RuleError::InvalidResponse {
                reason: format!("operación no permitida en hallazgo: {:?}", parts[2]),
            });
        }
        let duration_ms: u64 = parts[3].parse().map_err(|_| RuleError::InvalidResponse {
            reason: format!("duración no numérica: {:?}", parts[3]),
        })?;
        findings.push(Finding {
            code: code.to_string(),
            operation: parts[2].to_string(),
            duration_ms,
        });
        if findings.len() > limits.max_findings {
            return Err(RuleError::TooManyFindings {
                declared: findings.len(),
                limit: limits.max_findings,
            });
        }
    }
    Ok(findings)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "wasm-analyzer")]
    use std::time::Instant;

    const VALID: &[u8] = include_bytes!("../tests/fixtures/wasm/valid.wasm");
    const INCOMPATIBLE: &[u8] = include_bytes!("../tests/fixtures/wasm/incompatible.wasm");
    const CPU_LOOP: &[u8] = include_bytes!("../tests/fixtures/wasm/cpu-loop.wasm");
    const MEM_BOMB: &[u8] = include_bytes!("../tests/fixtures/wasm/mem-bomb.wasm");
    const IMPORTER: &[u8] = include_bytes!("../tests/fixtures/wasm/importer.wasm");
    const OVERSIZE: &[u8] = include_bytes!("../tests/fixtures/wasm/oversize.wasm");
    const BAD_CODE: &[u8] = include_bytes!("../tests/fixtures/wasm/bad-code.wasm");
    const WRONG_ANALYZE: &[u8] = include_bytes!("../tests/fixtures/wasm/wrong-analyze.wasm");
    const WRONG_ALLOC: &[u8] = include_bytes!("../tests/fixtures/wasm/wrong-alloc.wasm");
    const EXTRA_EXPORT: &[u8] = include_bytes!("../tests/fixtures/wasm/extra-export.wasm");
    const SLOW_VERSION: &[u8] = include_bytes!("../tests/fixtures/wasm/slow-version.wasm");
    const SPLIT_BURN: &[u8] = include_bytes!("../tests/fixtures/wasm/split-burn.wasm");
    /// Componentes WIT reales del laboratorio 103 (mundo
    /// `begira:analyzer`, misma versión declarada, registros
    /// `operation-sample` distintos); ver `lab/103-componentes`.
    const COMPONENT_COMPATIBLE: &[u8] =
        include_bytes!("../tests/fixtures/wasm/component-compatible.wasm");
    const COMPONENT_INCOMPATIBLE: &[u8] =
        include_bytes!("../tests/fixtures/wasm/component-incompatible.wasm");

    fn entry(operation: &str, duration_ms: u64, failed: bool) -> BatchEntry {
        BatchEntry {
            operation: operation.to_string(),
            duration_ms,
            failed,
        }
    }

    fn batch_a() -> FilteredBatch {
        FilteredBatch::for_session(
            "session-a",
            vec![
                entry("alpha-slow", 2500, false),
                entry("alpha-fast", 10, false),
                entry("alpha-broken", 30, true),
            ],
        )
        .expect("lote A válido")
    }

    fn batch_b() -> FilteredBatch {
        FilteredBatch::for_session("session-b", vec![entry("beta-slow", 4000, false)])
            .expect("lote B válido")
    }

    #[cfg(feature = "wasm-analyzer")]
    #[test]
    fn valid_rule_returns_typed_findings_on_filtered_batch() {
        let host = RuleHost::new().expect("anfitrión");
        let findings = host
            .run(VALID, &batch_a(), &ResourceLimits::default())
            .expect("regla válida ejecuta");
        assert_eq!(
            findings,
            vec![
                Finding {
                    code: "slow-operation".to_string(),
                    operation: "alpha-slow".to_string(),
                    duration_ms: 2500,
                },
                Finding {
                    code: "failed-operation".to_string(),
                    operation: "alpha-broken".to_string(),
                    duration_ms: 30,
                },
            ]
        );
    }

    #[cfg(feature = "wasm-analyzer")]
    #[test]
    fn incompatible_contract_rejected_without_delivering_batch() {
        // La regla incompatible declara versión 2: el anfitrión la
        // rechaza en el handshake, antes de llamar a analyze (AC#1).
        let host = RuleHost::new().expect("anfitrión");
        let err = host
            .run(INCOMPATIBLE, &batch_a(), &ResourceLimits::default())
            .expect_err("versión 2 debe ser rechazada");
        assert_eq!(err.kind(), "incompatible_contract", "{err}");
        match err {
            RuleError::IncompatibleContract {
                declared,
                supported,
            } => {
                assert_eq!(declared, 2);
                assert_eq!(supported, CONTRACT_VERSION);
            }
            other => panic!("error inesperado: {other}"),
        }
    }

    /// BEG-069: la versión numérica 1 no basta. Un módulo que declara
    /// versión 1 pero cuya firma de `begira_analyze` difiere del
    /// contrato aceptado debe rechazarse con motivo declarado de
    /// firma, sin entregar el lote (y el anfitrión sigue usable).
    #[cfg(feature = "wasm-analyzer")]
    #[test]
    fn same_version_wrong_analyze_signature_is_rejected() {
        let host = RuleHost::new().expect("anfitrión");
        let err = host
            .run(WRONG_ANALYZE, &batch_a(), &ResourceLimits::default())
            .expect_err("misma versión, firma distinta: debe rechazarse");
        assert_eq!(err.kind(), "signature_mismatch", "{err}");
        match err {
            RuleError::SignatureMismatch { reason } => {
                assert!(reason.contains("begira_analyze"), "{reason}");
            }
            other => panic!("error inesperado: {other}"),
        }
        let findings = host
            .run(VALID, &batch_a(), &ResourceLimits::default())
            .expect("la regla válida sigue funcionando tras el rechazo");
        assert_eq!(findings.len(), 2);
    }

    #[cfg(feature = "wasm-analyzer")]
    #[test]
    fn same_version_wrong_alloc_signature_is_rejected() {
        let host = RuleHost::new().expect("anfitrión");
        let err = host
            .run(WRONG_ALLOC, &batch_a(), &ResourceLimits::default())
            .expect_err("misma versión, firma distinta: debe rechazarse");
        assert_eq!(err.kind(), "signature_mismatch", "{err}");
        match err {
            RuleError::SignatureMismatch { reason } => {
                assert!(reason.contains("begira_alloc"), "{reason}");
            }
            other => panic!("error inesperado: {other}"),
        }
    }

    /// BEG-069: una exportación fuera del conjunto del contrato
    /// aceptado tampoco enlaza por la ruta tipada.
    #[cfg(feature = "wasm-analyzer")]
    #[test]
    fn extra_export_outside_contract_is_rejected() {
        let host = RuleHost::new().expect("anfitrión");
        let err = host
            .run(EXTRA_EXPORT, &batch_a(), &ResourceLimits::default())
            .expect_err("exportación fuera del contrato: debe rechazarse");
        assert_eq!(err.kind(), "signature_mismatch", "{err}");
        match err {
            RuleError::SignatureMismatch { reason } => {
                assert!(reason.contains("begira_extra_probe"), "{reason}");
            }
            other => panic!("error inesperado: {other}"),
        }
    }

    /// BEG-069: la ruta legacy explícita conserva el módulo anterior
    /// (ejecuta la exportación extra que la tipada rechaza) y sigue
    /// exigiendo las firmas core al recuperarlas; no es un sí a todo.
    #[cfg(feature = "wasm-analyzer")]
    #[test]
    fn legacy_route_runs_extra_export_but_still_checks_core_signatures() {
        let host = RuleHost::new().expect("anfitrión");
        let findings = host
            .run_legacy(EXTRA_EXPORT, &batch_a(), &ResourceLimits::default())
            .expect("la ruta legacy ejecuta el módulo anterior");
        assert_eq!(
            findings,
            vec![
                Finding {
                    code: "slow-operation".to_string(),
                    operation: "alpha-slow".to_string(),
                    duration_ms: 2500,
                },
                Finding {
                    code: "failed-operation".to_string(),
                    operation: "alpha-broken".to_string(),
                    duration_ms: 30,
                },
            ]
        );
        let err = host
            .run_legacy(WRONG_ANALYZE, &batch_a(), &ResourceLimits::default())
            .expect_err("la legacy también exige la firma core de analyze");
        assert_eq!(err.kind(), "invalid_component", "{err}");
    }

    /// BEG-069: el presupuesto de fuel abarca el ciclo completo
    /// (instanciar + versión + alloc + analyze), no se renueva por
    /// fase. Cada fase de SPLIT_BURN quema ~19 M y el ciclo ~38 M;
    /// el límite de 26 M solo rechazaba si el presupuesto se renovaba.
    #[cfg(feature = "wasm-analyzer")]
    #[test]
    fn fuel_budget_covers_whole_cycle_not_each_phase() {
        let host = RuleHost::new().expect("anfitrión");
        let mut limits = ResourceLimits::default();
        limits.fuel = 26_000_000;
        let err = host
            .run(SPLIT_BURN, &batch_a(), &limits)
            .expect_err("el ciclo completo supera el presupuesto único");
        assert_eq!(err.kind(), "fuel_exhausted", "{err}");
        let findings = host
            .run(VALID, &batch_a(), &ResourceLimits::default())
            .expect("la regla válida sigue funcionando tras el fuel");
        assert_eq!(findings.len(), 2);
    }

    /// BEG-069: el deadline de epoch también abarca el ciclo completo,
    /// incluida la fase de versión (antes el ticker solo corría
    /// durante `analyze` y una versión lenta escapaba al plazo).
    #[cfg(feature = "wasm-analyzer")]
    #[test]
    fn epoch_budget_covers_version_phase() {
        let host = RuleHost::new().expect("anfitrión");
        let mut limits = ResourceLimits::default();
        limits.fuel = 5_000_000_000;
        limits.epoch_ticks = 5;
        limits.tick_interval = Duration::from_millis(1);
        let started = Instant::now();
        let err = host
            .run(SLOW_VERSION, &batch_a(), &limits)
            .expect_err("la versión lenta debe morir por el plazo único");
        assert_eq!(err.kind(), "timeout", "{err}");
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "el deadline debe interrumpir pronto: {:?}",
            started.elapsed()
        );
        let findings = host
            .run(VALID, &batch_a(), &ResourceLimits::default())
            .expect("la regla válida sigue funcionando tras el timeout");
        assert_eq!(findings.len(), 2);
    }

    #[cfg(feature = "wasm-analyzer")]
    #[test]
    fn fuel_exhaustion_kills_looping_rule_and_host_continues() {
        let host = RuleHost::new().expect("anfitrión");
        let mut limits = ResourceLimits::default();
        limits.fuel = 100_000;
        let started = Instant::now();
        let err = host
            .run(CPU_LOOP, &batch_a(), &limits)
            .expect_err("bucle infinito debe morir por fuel");
        assert_eq!(err.kind(), "fuel_exhausted", "{err}");
        assert!(started.elapsed() < Duration::from_secs(10));
        // La sesión y el anfitrión continúan con la regla válida.
        let findings = host
            .run(VALID, &batch_a(), &ResourceLimits::default())
            .expect("la regla válida sigue funcionando tras el fuel");
        assert_eq!(findings.len(), 2);
    }

    #[cfg(feature = "wasm-analyzer")]
    #[test]
    fn epoch_timeout_kills_looping_rule_and_host_continues() {
        let host = RuleHost::new().expect("anfitrión");
        let mut limits = ResourceLimits::default();
        limits.fuel = 5_000_000_000;
        limits.epoch_ticks = 5;
        limits.tick_interval = Duration::from_millis(1);
        let started = Instant::now();
        let err = host
            .run(CPU_LOOP, &batch_a(), &limits)
            .expect_err("bucle infinito debe morir por plazo");
        assert_eq!(err.kind(), "timeout", "{err}");
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "el deadline debe interrumpir pronto: {:?}",
            started.elapsed()
        );
        let findings = host
            .run(VALID, &batch_a(), &ResourceLimits::default())
            .expect("la regla válida sigue funcionando tras el timeout");
        assert_eq!(findings.len(), 2);
    }

    #[cfg(feature = "wasm-analyzer")]
    #[test]
    fn memory_limit_kills_allocating_rule_and_host_continues() {
        let host = RuleHost::new().expect("anfitrión");
        let mut limits = ResourceLimits::default();
        limits.max_memory_bytes = 2 * 1024 * 1024;
        let err = host
            .run(MEM_BOMB, &batch_a(), &limits)
            .expect_err("memoria creciente debe morir por límite");
        assert_eq!(err.kind(), "memory_limit", "{err}");
        let findings = host
            .run(VALID, &batch_a(), &ResourceLimits::default())
            .expect("la regla válida sigue funcionando tras el límite");
        assert_eq!(findings.len(), 2);
    }

    #[cfg(feature = "wasm-analyzer")]
    #[test]
    fn imports_are_denied_before_instantiation() {
        let host = RuleHost::new().expect("anfitrión");
        let err = host
            .run(IMPORTER, &batch_a(), &ResourceLimits::default())
            .expect_err("importar red debe ser denegado");
        assert_eq!(err.kind(), "import_denied", "{err}");
        match err {
            RuleError::ImportDenied { imports } => {
                assert_eq!(imports, vec!["begira.net.fetch".to_string()]);
            }
            other => panic!("error inesperado: {other}"),
        }
    }

    #[cfg(feature = "wasm-analyzer")]
    #[test]
    fn oversized_response_is_rejected_by_size_limit() {
        let host = RuleHost::new().expect("anfitrión");
        let mut limits = ResourceLimits::default();
        limits.max_response_bytes = 4096;
        let err = host
            .run(OVERSIZE, &batch_a(), &limits)
            .expect_err("respuesta de 1 MiB sobre límite de 4 KiB");
        assert_eq!(err.kind(), "oversized_response", "{err}");
    }

    #[cfg(feature = "wasm-analyzer")]
    #[test]
    fn finding_code_outside_vocabulary_is_rejected() {
        let host = RuleHost::new().expect("anfitrión");
        let err = host
            .run(BAD_CODE, &batch_a(), &ResourceLimits::default())
            .expect_err("texto libre fuera del vocabulario");
        assert_eq!(err.kind(), "invalid_response", "{err}");
    }

    #[cfg(feature = "wasm-analyzer")]
    #[test]
    fn session_batches_never_mix_data() {
        let host = RuleHost::new().expect("anfitrión");
        let limits = ResourceLimits::default();
        let findings_a = host.run(VALID, &batch_a(), &limits).expect("lote A");
        let rendered_a = format!("{findings_a:?}");
        assert!(rendered_a.contains("alpha-slow"));
        assert!(
            !rendered_a.contains("beta"),
            "A no debe contener datos de B"
        );
        let findings_b = host.run(VALID, &batch_b(), &limits).expect("lote B");
        let rendered_b = format!("{findings_b:?}");
        assert!(rendered_b.contains("beta-slow"));
        assert!(
            !rendered_b.contains("alpha"),
            "B no debe contener datos de A"
        );
        assert!(
            findings_b.iter().all(|f| f.operation == "beta-slow"),
            "todos los hallazgos de B son de B: {findings_b:?}"
        );
    }

    #[test]
    fn filtered_batch_rejects_unsafe_operation_names() {
        for bad in ["", "con\t tabulador", "con/salto\n", "con espacio", "ño"] {
            let err = FilteredBatch::for_session("s1", vec![entry(bad, 1, false)])
                .expect_err(&format!("{bad:?} debe rechazarse"));
            assert_eq!(err.kind(), "invalid_batch", "{err}");
        }
    }

    #[cfg(feature = "wasm-analyzer")]
    #[test]
    fn empty_batch_returns_no_findings() {
        let host = RuleHost::new().expect("anfitrión");
        let empty = FilteredBatch::for_session("session-a", vec![]).expect("lote vacío");
        let findings = host
            .run(VALID, &empty, &ResourceLimits::default())
            .expect("lote vacío ejecuta");
        assert!(findings.is_empty());
    }

    /// BEG-103: la identificación por cabecera distingue el módulo
    /// core heredado del componente WIT sin motor (también vale en
    /// el perfil ligero) y la huella es la acordada (FNV-1a).
    #[test]
    fn identify_distinguishes_core_module_from_wit_component() {
        assert_eq!(
            identify_complement(VALID).expect("fixture core"),
            ComplementKind::CoreModule
        );
        assert_eq!(
            identify_complement(COMPONENT_COMPATIBLE).expect("fixture componente"),
            ComplementKind::WitComponent
        );
        assert_eq!(
            identify_complement(COMPONENT_INCOMPATIBLE).expect("fixture componente"),
            ComplementKind::WitComponent
        );
        assert_eq!(complement_fingerprint(VALID), "d161a23b4012d612");
        assert_eq!(
            complement_fingerprint(COMPONENT_COMPATIBLE),
            "45f4d3f774c58e6a"
        );
        for bad in [&b""[..], b"\0asm", b"no wasm here at all"] {
            let err = identify_complement(bad).expect_err("cabecera inválida");
            assert_eq!(err.kind(), "invalid_component", "{err}");
        }
        let mut unknown = VALID[..8].to_vec();
        unknown[4] = 0x02;
        let err = identify_complement(&unknown).expect_err("versión desconocida");
        assert_eq!(err.kind(), "invalid_component", "{err}");
    }

    /// BEG-103: un componente WIT no se disfraza de módulo core
    /// inválido en ninguna ruta del producto: se identifica y se
    /// diagnostica como tal antes de compilar o ejecutar nada.
    #[cfg(feature = "wasm-analyzer")]
    #[test]
    fn wit_component_is_diagnosed_by_kind_not_run_as_core() {
        let host = RuleHost::new().expect("anfitrión");
        for bytes in [COMPONENT_COMPATIBLE, COMPONENT_INCOMPATIBLE] {
            let err = host
                .inspect(bytes)
                .expect_err("inspect no enlaza componentes en el producto");
            assert_eq!(err.kind(), "unsupported_complement_kind", "{err}");
            match err {
                RuleError::UnsupportedComplementKind { kind, route } => {
                    assert_eq!(kind, ComplementKind::WitComponent);
                    assert!(route.contains("core"), "{route}");
                }
                other => panic!("error inesperado: {other}"),
            }
            let err = host
                .run(bytes, &batch_a(), &ResourceLimits::default())
                .expect_err("run no ejecuta componentes como módulos core");
            assert_eq!(err.kind(), "unsupported_complement_kind", "{err}");
            let err = host
                .run_legacy(bytes, &batch_a(), &ResourceLimits::default())
                .expect_err("run_legacy tampoco ejecuta componentes");
            assert_eq!(err.kind(), "unsupported_complement_kind", "{err}");
        }
        // El anfitrión sigue sirviendo módulos core tras el diagnóstico.
        let findings = host
            .run(VALID, &batch_a(), &ResourceLimits::default())
            .expect("la regla core sigue funcionando");
        assert_eq!(findings.len(), 2);
    }

    /// BEG-103: lo aceptado se declara —tipo, huella y compilación
    /// registrada aparte— en la ruta exacta y en la legacy (ambas
    /// core, ninguna validación WIT), y `inspect` compila sin
    /// ejecutar ninguna regla.
    #[cfg(feature = "wasm-analyzer")]
    #[test]
    fn accepted_core_complement_reports_kind_fingerprint_and_compilation() {
        let host = RuleHost::new().expect("anfitrión");
        let limits = ResourceLimits::default();
        let outcome = host
            .run_identified(VALID, &batch_a(), &limits)
            .expect("regla core válida ejecuta");
        assert_eq!(outcome.kind, ComplementKind::CoreModule);
        assert_eq!(outcome.kind.as_str(), "core_module");
        assert_eq!(outcome.findings.len(), 2);
        assert_eq!(outcome.compilation.kind, ComplementKind::CoreModule);
        assert_eq!(
            outcome.compilation.fingerprint,
            complement_fingerprint(VALID)
        );
        assert_eq!(outcome.compilation.byte_len, VALID.len());
        assert!(
            outcome
                .compilation
                .types
                .iter()
                .any(|t| t == "begira_analyze: (i32, i32) -> (i64)"),
            "tipos registrados: {:?}",
            outcome.compilation.types
        );
        assert!(
            outcome
                .compilation
                .types
                .iter()
                .any(|t| t == "memory: memory32"),
            "tipos registrados: {:?}",
            outcome.compilation.types
        );

        let legacy = host
            .run_legacy_identified(EXTRA_EXPORT, &batch_a(), &limits)
            .expect("la legacy ejecuta el módulo anterior");
        assert_eq!(legacy.kind, ComplementKind::CoreModule);
        assert_eq!(legacy.compilation.fingerprint, "2d8779f02c1f2676");

        let inspected = host.inspect(VALID).expect("inspección core");
        assert_eq!(inspected.kind, ComplementKind::CoreModule);
        assert_eq!(inspected.fingerprint, outcome.compilation.fingerprint);
        assert_eq!(inspected.types, outcome.compilation.types);
    }

    /// Perfil ligero (BEG-068): sin la feature no hay motor y la
    /// omisión queda EXPUESTA como error declarado al construir el
    /// anfitrión, nunca como éxito fingido. Las pruebas de motor de
    /// arriba se omiten expresamente en este perfil vía cfg.
    #[cfg(not(feature = "wasm-analyzer"))]
    #[test]
    fn engine_unavailable_is_declared_without_feature() {
        let err = match RuleHost::new() {
            Ok(_) => panic!("sin feature no debe construirse el motor"),
            Err(e) => e,
        };
        assert_eq!(err.kind(), "engine_unavailable", "{err}");
    }
}