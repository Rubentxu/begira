//! Contrato común de observación (BEG-107): separar lo observado,
//! lo deducido y lo comprobado en toda salida de adaptador.
//!
//! Todo dato que sale de un adaptador se clasifica en uno de tres
//! niveles, o declara explícitamente su ausencia:
//!
//! - **Observado** (`observed`): el valor procede directamente de
//!   una fuente autorizada tal como fue recibido o almacenado, sin
//!   inferencia. La base (`basis`) nombra la fuente (p. ej. el
//!   contador de entregas aceptadas por el endpoint autorizado).
//! - **Deducido** (`deduced`): el valor resulta de aplicar una
//!   regla de inferencia declarada sobre datos observados (edad
//!   de una muestra, disponibilidad por ventana de recencia,
//!   huella de una definición). La base nombra la regla. Un dato
//!   deducido jamás se presenta como observado: la exportación
//!   emite siempre `"level":"deduced"` para él.
//! - **Comprobado** (`verified`): el valor es el resultado de una
//!   verificación con evidencia dentro de la autoridad del
//!   adaptador (p. ej. el origen quedó verificado al aceptarse
//!   una entrega en ámbito; el valor puede ser `false` cuando la
//!   comprobación se hizo y no encontró evidencia). La base
//!   nombra la evidencia.
//! - **Ausente** (`absent`, nivel `None`): el adaptador aún no
//!   clasifica esa salida. Es una declaración explícita, nunca un
//!   defecto en observado: nadie debe leer un dato sin nivel como
//!   si fuera observado. El inventario [`ADAPTER_INVENTORY`]
//!   declara la cobertura por adaptador.
//!
//! Dos separaciones que este contrato hace obligatorias en la
//! superficie: declarar una capacidad no significa que funcione
//! (el catálogo WebMCP clasifica la existencia declarada como
//! observada en la instantánea y el funcionamiento como ausente),
//! y que un agente termine una operación no significa que haya
//! conseguido el resultado (autorizar una ejecución no es el
//! efecto; el efecto solo consta como comprobado cuando quien
//! verifica lo reporta, y así lo nombra la base).
//!
//! Añadir un adaptador no exige tocar consumidores: basta
//! implementar [`ObservationAdapter`] y emitir entradas con
//! [`Classified::to_entry`]; el motor de hallazgos, la CLI y la
//! exportación genérica ([`export_adapter`]) no cambian. Lo
//! demuestra el adaptador de ensayo de las pruebas de este
//! módulo.
//!
//! BEG-112 — la base deja de ser texto libre: `observed` exige
//! una [`BasisRef::source`], `deduced` una [`BasisRef::rule`] y
//! `verified` una [`BasisRef::evidence`], y cada identificador
//! debe resolver en [`BASIS_REGISTRY`] (la descripción visible
//! sale del registro, no del llamante). La validación vive en
//! la frontera de exportación ([`export_json`] /
//! [`export_adapter`]): una entrada cuya referencia no resuelve
//! —o cuyo tipo no casa con su nivel— se exporta degradada a
//! `absent` con el motivo (`invalidado en la frontera…`),
//! jamás con el nivel declarado, sin que nadie tenga que
//! acordarse de llamar a `validate()`. La ausencia declarada
//! conserva un motivo en texto libre: no afirma nivel alguno.
//!
//! BEG-113 — el sobre deja de nombrar la tarea que lo originó:
//! [`export_json`] e [`inventory_json`] emiten
//! `"schema":"begira-observation"` y `"schema_version":1`
//! propios del protocolo de observación, sin literal del
//! backlog en el payload (la referencia a BEG-107 vive en
//! estos comentarios y en la documentación, no en la salida).
//! Compatibilidad: dentro de una misma `schema_version` solo
//! cambian campos aditivos, que un lector que ignora claves
//! desconocidas sigue consumiendo igual; todo cambio que
//! reinterprete un campo ya emitido exige subir la versión.
//! Un consumidor que recibe un `schema` distinto o una
//! `schema_version` no soportada —o ninguna declaración— lo
//! declara con [`UnsupportedSchema`] (vía
//! [`check_export_schema`]) en vez de interpretarlo en
//! silencio: ante la duda, no se consume.

#![allow(dead_code)]

use std::fmt;

use crate::evidence::json_string;

/// Nivel de observación de un dato de adaptador (BEG-107).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObservationLevel {
    /// Fuente autorizada, sin inferencia (ver cabecera).
    Observed,
    /// Inferencia por regla declarada sobre observados.
    Deduced,
    /// Verificación con evidencia, dentro de la autoridad del
    /// adaptador.
    Verified,
}

impl ObservationLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            ObservationLevel::Observed => "observed",
            ObservationLevel::Deduced => "deduced",
            ObservationLevel::Verified => "verified",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "observed" => Some(ObservationLevel::Observed),
            "deduced" => Some(ObservationLevel::Deduced),
            "verified" => Some(ObservationLevel::Verified),
            _ => None,
        }
    }
}

/// Tipo de base de una observación clasificada (BEG-112):
/// fuente para `observed`, regla para `deduced`, evidencia
/// para `verified`; `absent` solo lleva el motivo libre de la
/// ausencia declarada.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BasisKind {
    Source,
    Rule,
    Evidence,
    Absent,
}

impl BasisKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BasisKind::Source => "source",
            BasisKind::Rule => "rule",
            BasisKind::Evidence => "evidence",
            BasisKind::Absent => "absent",
        }
    }
}

/// Referencia tipada a la base de una observación (BEG-112).
/// Para los tres niveles clasificados transporta solo el
/// identificador registrado; la descripción visible se lee de
/// [`BASIS_REGISTRY`] al renderizar, nunca de texto libre del
/// llamante. `Absent` conserva el motivo como texto porque no
/// afirma nivel alguno.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BasisRef {
    Source(String),
    Rule(String),
    Evidence(String),
    Absent(String),
}

impl BasisRef {
    pub fn source(id: impl Into<String>) -> Self {
        BasisRef::Source(id.into())
    }

    pub fn rule(id: impl Into<String>) -> Self {
        BasisRef::Rule(id.into())
    }

    pub fn evidence(id: impl Into<String>) -> Self {
        BasisRef::Evidence(id.into())
    }

    pub fn absent(motive: impl Into<String>) -> Self {
        BasisRef::Absent(motive.into())
    }

    pub fn kind(&self) -> BasisKind {
        match self {
            BasisRef::Source(_) => BasisKind::Source,
            BasisRef::Rule(_) => BasisKind::Rule,
            BasisRef::Evidence(_) => BasisKind::Evidence,
            BasisRef::Absent(_) => BasisKind::Absent,
        }
    }

    /// Identificador registrado, o el motivo en el caso ausente.
    pub fn id(&self) -> &str {
        match self {
            BasisRef::Source(id)
            | BasisRef::Rule(id)
            | BasisRef::Evidence(id)
            | BasisRef::Absent(id) => id,
        }
    }

    /// Entrada del registro que resuelve esta referencia;
    /// `None` para la ausencia declarada y para todo
    /// identificador no registrado (BEG-112, AC1).
    pub fn registration(&self) -> Option<&'static BasisRegistration> {
        basis_registration(self.kind(), self.id())
    }

    /// ¿Resuelve a algo registrado (o, ausente, lleva motivo)?
    pub fn resolves(&self) -> bool {
        match self {
            BasisRef::Absent(motive) => !motive.trim().is_empty(),
            _ => self.registration().is_some(),
        }
    }

    /// Descripción visible: la del registro si resuelve, el
    /// motivo si es ausente, y una marca explícita de
    /// referencia no registrada en otro caso.
    pub fn render(&self) -> String {
        match self {
            BasisRef::Absent(motive) => motive.clone(),
            _ => match self.registration() {
                Some(reg) => reg.description.to_string(),
                None => format!(
                    "referencia no registrada ({}:{})",
                    self.kind().as_str(),
                    self.id()
                ),
            },
        }
    }
}

/// Fila del registro de bases (BEG-112): tipo, identificador
/// estable del productor y descripción visible. Las
/// descripciones de `obi` y `webmcp` son verbatim las bases
/// que BEG-107 renderizaba como texto libre, para no cambiar
/// ningún veredicto ya clasificado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BasisRegistration {
    pub kind: BasisKind,
    pub id: &'static str,
    pub description: &'static str,
}

const fn reg(kind: BasisKind, id: &'static str, description: &'static str) -> BasisRegistration {
    BasisRegistration { kind, id, description }
}

/// Registro de bases existentes (BEG-112): una referencia de
/// `observed`/`deduced`/`verified` solo exporta con su nivel
/// declarado si su identificador aparece aquí con el tipo que
/// exige el nivel. Agrupado por productor; el adaptador de
/// ensayo de las pruebas registra las suyas para ejercitar el
/// contrato sin tocar a ningún productor real.
pub const BASIS_REGISTRY: &[BasisRegistration] = &[
    // obi: fuentes (contadores y sellos almacenados).
    reg(BasisKind::Source, "obi.accepted_obi_spans", "fuente: contador almacenado de entregas OBI en ámbito aceptadas"),
    reg(BasisKind::Source, "obi.omitted_out_of_scope_spans", "fuente: contador almacenado de entregas OBI omitidas por ámbito"),
    reg(BasisKind::Source, "obi.last_sample_unix_ms", "fuente: sello civil de llegada almacenado (solo contexto, BEG-100)"),
    reg(BasisKind::Source, "obi.last_sample_monotonic_ms", "fuente: sello monotónico de llegada almacenado"),
    // obi: reglas declaradas.
    reg(BasisKind::Rule, "obi.producer_source_of", "regla producer_source_of sobre declaración y evidencia; lo declarado no se presenta observado"),
    reg(BasisKind::Rule, "obi.last_sample_age", "regla: now_mono_ms - último sello monotónico; sin sello, indeterminada (fail-closed)"),
    reg(BasisKind::Rule, "obi.availability_window", "regla: ventana de recencia declarada sobre la edad monotónica; Begira nunca sondea al productor"),
    reg(BasisKind::Rule, "obi.state_of", "regla state_of(configuración, contadores, reloj monotónico)"),
    reg(BasisKind::Rule, "obi.producer_detected", "regla: estado producer_detected = entrega reciente dentro de la ventana, no prueba de vida actual"),
    // obi: evidencia de ingesta en ámbito.
    reg(BasisKind::Evidence, "obi.in_scope_delivery", "evidencia: entrega en ámbito aceptada por el endpoint autorizado"),
    reg(BasisKind::Evidence, "obi.ingest_verification", "verificación en la ingesta: accepted>0 con sello de llegada por el endpoint autorizado"),
    reg(BasisKind::Evidence, "obi.verified_origin_service", "mismo servicio cuya entrega en ámbito verificó el origen"),
    // webmcp: fuentes (instantánea validada y conteos almacenados).
    reg(BasisKind::Source, "webmcp.snapshot_supported", "fuente: instantánea de descubrimiento validada y almacenada (sin instantánea: false)"),
    reg(BasisKind::Source, "webmcp.snapshot_surface", "fuente: superficie de la instantánea validada almacenada (sin instantánea: none)"),
    reg(BasisKind::Source, "webmcp.active_count", "fuente: conteo almacenado del catálogo activo"),
    reg(BasisKind::Source, "webmcp.invalidated_count", "fuente: conteo almacenado de entradas invalidadas"),
    reg(BasisKind::Source, "webmcp.declared_in_snapshot", "fuente: efectos y metadatos tal como la página los declara en la instantánea observada vía la extensión; declarados, no verificados por el anfitrión"),
    // webmcp: reglas declaradas.
    reg(BasisKind::Rule, "webmcp.tool_identity", "regla tool_identity: huella FNV-1a de 64 bits sobre la definición declarada"),
    reg(BasisKind::Rule, "webmcp.tool_generation", "regla de generación: diff por nombre e identidad contra lo activo previo; sustitución o reaparición abren generación nueva"),
    // situation: eventos incrementales de la situación (BEG-121).
    reg(BasisKind::Source, "situation.feed", "fuente: evento incremental de una fuente declarada de la situación"),
    reg(BasisKind::Rule, "situation.monotonic_revision", "regla: revisión monótona por identidad (aplicación/ventana/PID/generación); duplicada, tardía o en conflicto no reemplaza"),
    reg(BasisKind::Rule, "situation.coverage_required", "regla: solo es vigente lo afirmado por una fuente presente; la pérdida de cobertura retira lo afirmado solo por ella"),
    reg(BasisKind::Evidence, "situation.source_present", "evidencia: fuente declarada presente en el momento del evento"),
    // health: proyección explicativa de salud/errores (BEG-122).
    reg(BasisKind::Source, "health.process_psi", "fuente: observación del proceso hijo ya tomada (identidad, vivencia y PSI del grupo, process.rs)"),
    reg(BasisKind::Source, "health.queue_pressure", "fuente: fotografía del libro de presión de cola ya tomada (pressure.rs)"),
    reg(BasisKind::Source, "health.trace_spans", "fuente: tramos saneados ya almacenados (otlp.rs); solo campos de la lista cerrada, sin contenido de red ni secretos"),
    reg(BasisKind::Source, "health.obi_counters", "fuente: configuración y contadores OBI almacenados (obi.rs); disponibilidad monotónica, jamás sondeada"),
    reg(BasisKind::Rule, "health.error_signal", "regla: señal de error deducida del nombre conservado de la operación (segmento «error»); el status OTLP no se conserva (BEG-029) y jamás se presenta como observado"),
    reg(BasisKind::Rule, "health.attribution", "regla: un error se atribuye a la aplicación solo por enlace de dominio explícito o service.name igual a la app de la identidad BEG-120; sin correspondencia queda no atribuido"),
    // capsule: entrega a agentes de la situación proyectada (BEG-124).
    reg(BasisKind::Rule, "capsule.snapshot_diff", "regla: delta de cápsula por identidad de referencia dentro de la sesión fijada y el mismo sujeto; cambio de sesión o de sujeto es mismatch declarado, nunca mezcla"),
    reg(BasisKind::Evidence, "capsule.approved_summary", "evidencia: resumen del flight recorder exportado solo con el fragmento de marcas aprobado (BEG-123)"),
    // reflex: candidatos deducidos del DSL determinista (BEG-126).
    reg(BasisKind::Rule, "reflex.operation_timeout", "regla Reflex: operación iniciada sin completar correlacionado dentro de la ventana declarada, solo con cobertura presente de la fuente"),
    reg(BasisKind::Rule, "reflex.hidden_error", "regla Reflex: error no surgido seguido, correlacionado y dentro de ventana, de un cierre declarado en éxito"),
    reg(BasisKind::Rule, "reflex.repeated_failure", "regla Reflex: repetición correlacionada de fallos que alcanza el umbral dentro de la ventana declarada"),
    // decision: decisiones probabilisticas tipadas (BEG-127); el registro es cerrado por proveedor y version, como en BEG-112: un proveedor sin fila no produce candidatos.
    reg(BasisKind::Rule, "decision.simulated@v1", "regla DecisionProvider: salida probabilistica deducida del proveedor simulado version 1, con distribucion, version, revision, TTL y coste declarados (o calibracion desconocida honestamente declarada); nunca hecho verificado ni permiso de actuacion"),
    reg(BasisKind::Rule, "decision.local-deterministic@v1", "regla DecisionProvider: salida probabilistica deducida del proveedor local determinista version 1, con distribucion, version, revision, TTL declarados, coste cero y calibracion desconocida; nunca hecho verificado ni permiso de actuacion"),
    reg(BasisKind::Rule, "decision.local-classifier@v1", "regla DecisionProvider: salida probabilistica deducida del clasificador local de salida restringida version 1 (logistico/softmax fijo sobre senales declaradas, abstencion sin cobertura o bajo confianza minima, coste cero, calibracion desconocida); nunca hecho verificado ni permiso de actuacion"),
    reg(BasisKind::Rule, "decision.jev@v1", "regla DecisionProvider: salida probabilistica deducida del adaptador Jev (TypeSafe System One) version 1 tras opt-in explicito y credencial del operador, con distribucion, version, revision, TTL y coste declarados por el sobre; sin opt-in/credencial/endpoint el adaptador declara NOT_RUN y se abstiene; nunca hecho verificado ni permiso de actuacion"),
    // system2: doble ACP etiquetado del escalado (BEG-129); un agente ACP real llevara su propia fila por identidad y version.
    reg(BasisKind::Rule, "decision.system2-acp-double@v1", "regla DecisionProvider: salida probabilistica deducida del doble ACP etiquetado de System 2 version 1 (escalado con contexto minimo de capsula, presupuesto, deduplicacion, cancelacion y caducidad); nunca hecho verificado ni permiso de actuacion"),
    // perception: dobles etiquetados de percepcion especializada (BEG-132); un runtime/modelo real llevara su propia fila por identidad y version, y hasta entonces su estado es NOT_RUN declarado.
    reg(BasisKind::Rule, "decision.ocr-double@v1", "regla DecisionProvider: salida probabilistica deducida del doble OCR etiquetado version 1 (eleccion de texto leido repartida entre opciones declaradas, abstencion bajo confianza minima, coste CPU declarado); nunca hecho verificado ni permiso de actuacion"),
    reg(BasisKind::Rule, "decision.omniparser-double@v1", "regla DecisionProvider: salida probabilistica deducida del doble OmniParser etiquetado version 1 (localizacion del centro de la caja candidata de mayor confianza, abstencion sin caja suficiente, coste GPU/CPU declarado); nunca hecho verificado ni permiso de actuacion"),
    reg(BasisKind::Rule, "decision.dexter-double@v1", "regla DecisionProvider: salida probabilistica deducida del doble Dexter etiquetado version 1 (veredicto booleano de resultado visible desde senal declarada, abstencion en zona gris, coste GPU/CPU declarado); nunca hecho verificado ni permiso de actuacion"),
    reg(BasisKind::Rule, "decision.tesseract-ocr@v1", "regla DecisionProvider: salida probabilistica deducida del OCR real con tesseract local version 1 (tokens con la confianza por palabra que el binario publica en TSV, reparto entre opciones declaradas, abstencion bajo confianza minima, coste CPU declarado); nunca hecho verificado ni permiso de actuacion"),
    reg(BasisKind::Rule, "decision.omniparser-real@v1", "regla DecisionProvider: salida probabilistica deducida del grounding real por comando externo declarado version 1 (caja del comando del entorno sobre la imagen de la referencia, abstencion sin caja suficiente, coste GPU/CPU declarado); sin comando ni pesos el proveedor no se construye y el modelo es NOT_RUN; nunca hecho verificado ni permiso de actuacion"),
    reg(BasisKind::Rule, "decision.dexter-real@v1", "regla DecisionProvider: salida probabilistica deducida de la verificacion real por comando externo declarado version 1 (probabilidad del comando del entorno sobre la imagen de la referencia, abstencion en zona gris, coste GPU/CPU declarado); sin comando ni pesos el proveedor no se construye y el modelo es NOT_RUN; nunca hecho verificado ni permiso de actuacion"),
    // perception: reglas que preguntan por percepcion especializada solo cuando la via semantica no cubre (BEG-132).
    reg(BasisKind::Rule, "perception.ocr_read", "regla de pregunta: leer el texto de una referencia de Canvas o UI sin semantica mediante el adaptador OCR, solo bajo demanda"),
    reg(BasisKind::Rule, "perception.ui_grounding", "regla de pregunta: localizar un elemento sin semantica mediante grounding visual, solo bajo demanda"),
    reg(BasisKind::Rule, "perception.outcome_verify", "regla de pregunta: verificar por senal visual si el resultado esperado es el visible, solo bajo demanda"),
    // voice: VAD en proceso y dobles etiquetados de voz local (BEG-133); un motor real presente lleva su propia fila por binario y version, y hasta entonces su estado es NOT_RUN declarado.
    reg(BasisKind::Rule, "voice.vad@v1", "regla DSP determinista: detector de actividad de voz por energia RMS con hangover en proceso, onset de habla incremental; nunca captura por si mismo ni concede permiso de actuacion"),
    reg(BasisKind::Rule, "voice.asr-double@v1", "doble etiquetado de reconocimiento incremental version 1: parciales crecientes de un guion declarado sobre los frames de habla del VAD, siempre con double:true; nunca hecho verificado ni motor real"),
    reg(BasisKind::Rule, "voice.tts-double@v1", "doble etiquetado de sintesis opcional version 1: estimacion declarada de duracion sin audio, siempre con real:false; nunca motor real"),
    reg(BasisKind::Rule, "voice.tts-espeak@v1", "sintesis real transitoria con espeak-ng local ya presente version 1: WAV bajo TMPDIR medido y borrado tras la llamada, retained:false; sin binario la via real falla cerrado declarado"),
    // predict: contrato Predictor y baseline EWMA/CUSUM (BEG-134); un modelo del mundo futuro llevara su propia fila por identidad y version tras el mismo contrato.
    reg(BasisKind::Rule, "predict.ewma-cusum@v1", "regla Predictor: prediccion deducida del baseline EWMA/CUSUM version 1 sobre series de presion/latencia, con horizonte, incertidumbre, revision de entrada y abstencion por deriva declarados; nunca evidencia verificada ni permiso de actuacion"),
    // predict (BEG-135): doble JEPA etiquetado tras el mismo contrato; un modelo del mundo real llevara su propia fila por identidad y version y debera cumplir el criterio de adopcion falsable de predict.rs; hasta entonces su estado es NOT_RUN declarado.
    reg(BasisKind::Rule, "predict.jepa-double@v1", "regla Predictor: prediccion deducida del doble etiquetado de modelo del mundo version 1 (tendencia amortiguada con guardia de salto y abstencion declarada) tras el contrato Predictor de BEG-134, siempre con double:true; nunca JEPA real, nunca evidencia verificada ni permiso de actuacion"),
    // ensayo (solo pruebas de este módulo).
    reg(BasisKind::Source, "ensayo.lecturas_almacenadas", "fuente: lecturas almacenadas del ensayo"),
    reg(BasisKind::Rule, "ensayo.tendencia", "regla: hay tendencia si lecturas > 0 (inferencia del ensayo)"),
    reg(BasisKind::Evidence, "ensayo.verificacion_lecturas", "evidencia: conteo almacenado del ensayo contrastado con el total declarado"),
];

/// Resolución de una referencia en [`BASIS_REGISTRY`]: mismo
/// tipo e identificador; un acierto con otro tipo no resuelve.
pub fn basis_registration(kind: BasisKind, id: &str) -> Option<&'static BasisRegistration> {
    BASIS_REGISTRY
        .iter()
        .find(|row| row.kind == kind && row.id == id)
}

/// Validación estructural común de `Classified` y
/// `ClassifiedEntry` (BEG-112): base no vacía, tipo acorde al
/// nivel y referencia registrada. La ausencia declarada solo
/// exige un motivo no vacío.
fn validate_basis(level: Option<ObservationLevel>, basis: &BasisRef) -> Result<(), &'static str> {
    if basis.id().trim().is_empty() {
        return Err("basis_vacia");
    }
    let expected = match level {
        Some(ObservationLevel::Observed) => BasisKind::Source,
        Some(ObservationLevel::Deduced) => BasisKind::Rule,
        Some(ObservationLevel::Verified) => BasisKind::Evidence,
        None => BasisKind::Absent,
    };
    if basis.kind() != expected {
        return Err("tipo_basis_incorrecto");
    }
    if expected != BasisKind::Absent && basis.registration().is_none() {
        return Err("referencia_no_registrada");
    }
    Ok(())
}

/// Valor tipado renderizable como fragmento JSON para una entrada
/// clasificada. Los adaptadores construyen su valor en su tipo y
/// el contrato lo serializa; ningún consumidor necesita conocer
/// el tipo concreto.
pub trait JsonValue {
    fn json_fragment(&self) -> String;
}

impl JsonValue for String {
    fn json_fragment(&self) -> String {
        json_string(self)
    }
}

impl JsonValue for &str {
    fn json_fragment(&self) -> String {
        json_string(self)
    }
}

impl JsonValue for u64 {
    fn json_fragment(&self) -> String {
        self.to_string()
    }
}

impl JsonValue for usize {
    fn json_fragment(&self) -> String {
        self.to_string()
    }
}

impl JsonValue for i64 {
    fn json_fragment(&self) -> String {
        self.to_string()
    }
}

impl JsonValue for bool {
    fn json_fragment(&self) -> String {
        self.to_string()
    }
}

impl<T: JsonValue> JsonValue for Option<T> {
    fn json_fragment(&self) -> String {
        match self {
            Some(v) => v.json_fragment(),
            None => "null".to_string(),
        }
    }
}

/// Un valor tipado con su nivel de observación y su base.
/// `level: None` es la ausencia declarada (BEG-107): nunca debe
/// presentarse como observado. La base es una [`BasisRef`]
/// tipada (BEG-112): fuente, regla o evidencia registradas
/// según el nivel —o el motivo libre de la ausencia— y la
/// contrasta [`Classified::validate`] y, sobre todo, la
/// frontera de exportación.
#[derive(Clone, Debug, PartialEq)]
pub struct Classified<T> {
    level: Option<ObservationLevel>,
    value: T,
    basis: BasisRef,
}

impl<T> Classified<T> {
    /// Dato de fuente autorizada, sin inferencia. `basis` es la
    /// referencia tipada a la fuente registrada.
    pub fn observed(value: T, basis: BasisRef) -> Self {
        Self {
            level: Some(ObservationLevel::Observed),
            value,
            basis,
        }
    }

    /// Dato inferido por una regla declarada. `basis` es la
    /// referencia tipada a la regla registrada; jamás se
    /// renderiza como observado.
    pub fn deduced(value: T, basis: BasisRef) -> Self {
        Self {
            level: Some(ObservationLevel::Deduced),
            value,
            basis,
        }
    }

    /// Resultado de una verificación con evidencia. `basis` es
    /// la referencia tipada a la evidencia registrada; el
    /// valor puede ser `false`.
    pub fn verified(value: T, basis: BasisRef) -> Self {
        Self {
            level: Some(ObservationLevel::Verified),
            value,
            basis,
        }
    }

    /// Nivel ausente declarado: el adaptador no clasifica esta
    /// salida (aún). `motive` explica por qué no hay nivel.
    pub fn absent(value: T, motive: impl Into<String>) -> Self {
        Self {
            level: None,
            value,
            basis: BasisRef::absent(motive),
        }
    }

    pub fn level(&self) -> Option<ObservationLevel> {
        self.level
    }

    pub fn value(&self) -> &T {
        &self.value
    }

    pub fn basis(&self) -> &BasisRef {
        &self.basis
    }

    pub fn is_observed(&self) -> bool {
        self.level == Some(ObservationLevel::Observed)
    }

    /// Etiqueta de exportación: el nivel, o `absent` cuando el
    /// nivel está ausente declarado.
    pub fn classification_str(&self) -> &'static str {
        match self.level {
            Some(level) => level.as_str(),
            None => "absent",
        }
    }

    /// Contraste estructural (BEG-112): base no vacía, de tipo
    /// acorde al nivel y registrada. Es ayuda para el
    /// productor: la frontera de exportación valida igual sin
    /// que nadie la llame.
    pub fn validate(&self) -> Result<(), &'static str> {
        validate_basis(self.level, &self.basis)
    }
}

impl<T: JsonValue> Classified<T> {
    /// Entrada de exportación con nombre de campo: la superficie
    /// visible siempre muestra el nivel junto al valor.
    pub fn to_entry(&self, name: &str) -> ClassifiedEntry {
        ClassifiedEntry {
            name: name.to_string(),
            level: self.level,
            basis: self.basis.clone(),
            value_json: self.value.json_fragment(),
        }
    }
}

/// Entrada ya renderizada de la exportación común (BEG-107):
/// nombre, nivel (`None` = ausente declarado), base tipada
/// (BEG-112) y valor JSON.
#[derive(Clone, Debug, PartialEq)]
pub struct ClassifiedEntry {
    pub name: String,
    pub level: Option<ObservationLevel>,
    pub basis: BasisRef,
    pub value_json: String,
}

impl ClassifiedEntry {
    pub fn classification_str(&self) -> &'static str {
        match self.level {
            Some(level) => level.as_str(),
            None => "absent",
        }
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if self.name.trim().is_empty() {
            Err("nombre_vacio")
        } else {
            validate_basis(self.level, &self.basis)
        }
    }

    /// Renderiza la entrada tal cual. La frontera de
    /// exportación es [`export_json`]/[`export_adapter`]
    /// (vía [`entries_json`]), que degrada lo inválido antes
    /// de renderizar; este método no valida por sí solo.
    pub fn to_json(&self) -> String {
        format!(
            "{{\"name\":{},\"level\":{},\"basis\":{},\"value\":{}}}",
            json_string(&self.name),
            json_string(self.classification_str()),
            json_string(&self.basis.render()),
            self.value_json,
        )
    }
}

/// Frontera BEG-112: una entrada válida pasa intacta; una
/// inválida (nombre o base vacíos, tipo de base incorrecto o
/// referencia no registrada) se degrada a ausencia declarada
/// con el motivo y la base declarada, conservando nombre y
/// valor para que el rechazo sea visible y localizable.
/// Jamás sale con el nivel declarado si este no se sostiene.
fn frontier_entry(entry: &ClassifiedEntry) -> ClassifiedEntry {
    match entry.validate() {
        Ok(()) => entry.clone(),
        Err(code) => ClassifiedEntry {
            name: entry.name.clone(),
            level: None,
            basis: BasisRef::absent(format!(
                "invalidado en la frontera de exportación (BEG-112): {code}; \
                 el nivel declarado \"{}\" no se exporta como tal; \
                 base declarada: {}",
                entry.classification_str(),
                entry.basis.render()
            )),
            value_json: entry.value_json.clone(),
        },
    }
}

/// Identificador del esquema del protocolo de observación
/// (BEG-113): identidad propia del contrato, independiente de
/// la tarea del backlog que lo originó en BEG-107.
pub const OBSERVATION_SCHEMA: &str = "begira-observation";

/// Versión del esquema de observación emitida por este
/// módulo (BEG-113). Solo sube cuando un cambio deja de ser
/// aditivo; un consumidor declara toda versión distinta con
/// [`UnsupportedSchema`] en vez de interpretarla en silencio.
pub const OBSERVATION_SCHEMA_VERSION: u32 = 1;

/// Declaración explícita de un esquema no soportado
/// (BEG-113, AC3): lo encontrado frente a lo soportado. Un
/// consumidor nunca interpreta en silencio una versión que
/// no conoce; recibe este rechazo nombrando ambas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnsupportedSchema {
    /// `schema` encontrado; `None` si el payload no lo declara.
    pub found_schema: Option<String>,
    /// `schema_version` encontrada; `None` si no se declara
    /// o no es un número.
    pub found_schema_version: Option<u32>,
}

impl UnsupportedSchema {
    /// El esquema y la versión que este consumidor soporta.
    pub fn supported() -> (&'static str, u32) {
        (OBSERVATION_SCHEMA, OBSERVATION_SCHEMA_VERSION)
    }
}

impl fmt::Display for UnsupportedSchema {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (schema, version) = Self::supported();
        let found_schema = self.found_schema.as_deref().unwrap_or("<ausente>");
        let found_version = self
            .found_schema_version
            .map(|v| v.to_string())
            .unwrap_or_else(|| "<ausente>".to_string());
        write!(
            f,
            "esquema de observación no soportado: encontrado \
             schema=\"{found_schema}\" schema_version={found_version}; \
             soportado schema=\"{schema}\" schema_version={version}"
        )
    }
}

impl std::error::Error for UnsupportedSchema {}

/// ¿Soporta este consumidor el esquema declarado? (BEG-113,
/// AC3): solo el par exacto emitido por este módulo pasa; en
/// otro caso devuelve la declaración explícita del rechazo.
pub fn check_observation_schema(
    schema: &str,
    schema_version: u32,
) -> Result<(), UnsupportedSchema> {
    if schema == OBSERVATION_SCHEMA && schema_version == OBSERVATION_SCHEMA_VERSION {
        Ok(())
    } else {
        Err(UnsupportedSchema {
            found_schema: Some(schema.to_string()),
            found_schema_version: Some(schema_version),
        })
    }
}

/// Extrae el primer `"schema":"…"` declarado en el payload.
/// Es un contraste mínimo de sobre para el consumidor de
/// referencia, sin dependencia de un parser JSON: los
/// identificadores de esquema no llevan escapes.
fn declared_schema(payload: &str) -> Option<String> {
    let rest = payload.split("\"schema\":\"").nth(1)?;
    let mut schema = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(schema),
            '\\' => schema.push(chars.next()?),
            _ => schema.push(c),
        }
    }
    None
}

/// Extrae el primer `"schema_version":N` declarado en el
/// payload, o `None` si no se declara o no es un número.
fn declared_schema_version(payload: &str) -> Option<u32> {
    let rest = payload.split("\"schema_version\":").nth(1)?.trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

/// Contraste del sobre de un payload de exportación o de
/// inventario (BEG-113, AC3): declara explícitamente
/// [`UnsupportedSchema`] si el `schema` o la `schema_version`
/// no son los soportados —incluido el caso de un payload
/// anterior a BEG-113, que no declara esquema alguno— en vez
/// de dejar que el consumidor lo interprete mal en silencio.
pub fn check_export_schema(payload: &str) -> Result<(), UnsupportedSchema> {
    match (declared_schema(payload), declared_schema_version(payload)) {
        (Some(schema), Some(version)) => check_observation_schema(&schema, version),
        (found_schema, found_schema_version) => Err(UnsupportedSchema {
            found_schema,
            found_schema_version,
        }),
    }
}

/// Lista `[entrada,…]` de la exportación común. Es la
/// frontera (BEG-112): valida cada entrada y degrada la
/// inválida a ausente con motivo, así que ningún llamante
/// necesita acordarse de `validate()`.
pub fn entries_json(entries: &[ClassifiedEntry]) -> String {
    let parts: Vec<String> = entries
        .iter()
        .map(|entry| frontier_entry(entry).to_json())
        .collect();
    format!("[{}]", parts.join(","))
}

/// Exportación común de un adaptador: sobre con el esquema
/// versionado del protocolo (BEG-113: `schema` y
/// `schema_version` propios, sin literal de tarea del
/// backlog), nombre del adaptador y sus entradas clasificadas,
/// ya pasadas por la frontera BEG-112. Es el único formato que
/// un adaptador nuevo necesita producir (BEG-107, AC3).
pub fn export_json(adapter: &str, entries: &[ClassifiedEntry]) -> String {
    format!(
        "{{\"schema\":{},\"schema_version\":{},\"adapter\":{},\"entries\":{}}}",
        json_string(OBSERVATION_SCHEMA),
        OBSERVATION_SCHEMA_VERSION,
        json_string(adapter),
        entries_json(entries)
    )
}

/// Fuente de observaciones de un adaptador (BEG-107, AC3):
/// implementar esto basta para emitir por el contrato común;
/// ni el motor de hallazgos, ni la CLI, ni esta exportación
/// necesitan conocer al adaptador nuevo.
pub trait ObservationAdapter {
    fn adapter_name(&self) -> &str;
    fn observations(&self) -> Vec<ClassifiedEntry>;
}

/// Exporta cualquier adaptador por el contrato común,
/// pasándolo por la frontera BEG-112 (vía [`export_json`]):
/// lo inválido sale ausente con motivo, nunca con el nivel
/// declarado.
pub fn export_adapter(adapter: &dyn ObservationAdapter) -> String {
    export_json(adapter.adapter_name(), &adapter.observations())
}

/// Cobertura BEG-107 de un adaptador en el inventario.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    /// Su salida real va clasificada por el contrato.
    Classified,
    /// Nivel ausente declarado: no se finge clasificación.
    AbsentDeclared,
}

impl Coverage {
    pub fn as_str(self) -> &'static str {
        match self {
            Coverage::Classified => "classified",
            Coverage::AbsentDeclared => "absent_declared",
        }
    }
}

/// Fila del inventario por módulo de `src/` preexistente a
/// BEG-107 (39 ficheros, mas `situation` en BEG-121,
/// `health` en BEG-122, `capsule` en BEG-124 y `reflex`
/// en BEG-126 = 43; el
/// módulo `ontology` es este contrato).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdapterInventory {
    pub adapter: &'static str,
    pub coverage: Coverage,
    pub note: &'static str,
}

/// Inventario BEG-107 actualizado en BEG-112 (AC4): dos
/// productores clasificados con referencias tipadas
/// registradas (`obi`, `webmcp`) y ausencia declarada
/// justificada, con decisión explícita por productor, en el
/// resto. Ningún módulo se clasifica solo para cumplir el
/// inventario: `AbsentDeclared` significa que su salida no
/// se presenta como observación clasificada (transporte,
/// infraestructura, vocabulario propio ya tipado, o adopción
/// diferida hasta que una superficie la necesite), nunca que
/// afirme un nivel observado.
pub const ADAPTER_INVENTORY: &[AdapterInventory] = &[
    AdapterInventory { adapter: "acp", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — cliente ACP con vocabulario propio de turnos; clasificarlo ahora no aportaría evidencia nueva" },
    AdapterInventory { adapter: "atspi", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — reglas puras de acotación y guía AT-SPI sin superficie de adaptador; adopción diferida a cuando una salida lo necesite" },
    AdapterInventory { adapter: "ax", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — veredictos puros AX; la inspección real vive en el arnés CDP de QA, no en una exportación de este módulo" },
    AdapterInventory { adapter: "capsule", coverage: Coverage::AbsentDeclared, note: "decisión BEG-124: absent_declared — cápsula de situación para agentes sobre la salud (BEG-122) y la situación (BEG-121), con sobre begira-capsule propio y bases registradas capsule.*; no emite observaciones de adaptador" },
    AdapterInventory { adapter: "channel_compare", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — ya distingue anunciada de realizada con tipos propios (AgentToolEvidence); traducirlos no cambiaría ningún veredicto hoy" },
    AdapterInventory { adapter: "client", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — cliente mínimo del socket (status/wait/revoke); transporte, no productor de observaciones" },
    AdapterInventory { adapter: "clipping_engine_check", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — oráculo de equivalencia entre motores solo para tests; no es productor en tiempo de ejecución" },
    AdapterInventory { adapter: "clipping", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — regla pura única de recorte con veredicto tipado propio; no es una observación de adaptador" },
    AdapterInventory { adapter: "correlation", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — adaptador de hechos BEG-015 (aceptado no es confirmado) con vocabulario propio; adopción diferida, BEG-112 no lo obliga" },
    AdapterInventory { adapter: "decision", coverage: Coverage::AbsentDeclared, note: "decisión BEG-127: absent_declared — contrato DecisionProvider agnóstico para decisiones probabilísticas tipadas con candidatos deducidos (bases decision.* registradas por proveedor y versión); no emite observaciones de adaptador, emite candidatos propios ya validados contra el registro" },
    AdapterInventory { adapter: "evidence", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — ventana de evidencia en memoria con Source tipado propio; infraestructura de hechos, no exportación clasificada" },
    AdapterInventory { adapter: "findings", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — informe y persistencia de hallazgos desde fragmentos cerrados; no emite observaciones de adaptador" },
    AdapterInventory { adapter: "guide", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — máquina local de pasos de la guía; estado de sesión, no observación de un adaptador externo" },
    AdapterInventory { adapter: "health", coverage: Coverage::AbsentDeclared, note: "decisión BEG-122: absent_declared — proyección explicativa de salud/errores sobre la situación (BEG-121) y los productores existentes, con sobre begira-health propio y bases registradas health.*; no emite observaciones de adaptador" },
    AdapterInventory { adapter: "internal_measure", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — medida interna de recorte sin capacidad de exportar por construcción (BEG-035); nada que clasificar en la frontera" },
    AdapterInventory { adapter: "jsonwire", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — codificación JSON única de los adaptadores; infraestructura de serialización, no productor" },
    AdapterInventory { adapter: "main", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — binario y subcomandos; composición de módulos, no adaptador de observación" },
    AdapterInventory { adapter: "mcp", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — servidor MCP de solo lectura con contrato JSON-RPC propio sobre la sesión compartida; no usa el de observación" },
    AdapterInventory { adapter: "mcpclient", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — cliente MCP externo; el recurso asociado entra como hecho de dominio (BEG-015), no como observación clasificada" },
    AdapterInventory { adapter: "nextdraw", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — lectura de escena con sello propio verificado en cada lectura; adopción diferida sin doble clasificación forzada" },
    AdapterInventory { adapter: "notice", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — aviso pasivo de fin de comando en la PTY con registro de eventos propio; no es exportación clasificada" },
    AdapterInventory { adapter: "obi", coverage: Coverage::Classified, note: "decisión BEG-112: classified — status y resumen con clave ontology (BEG-107) y referencias tipadas registradas; veredictos sin cambio" },
    AdapterInventory { adapter: "otlp", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — ingesta OTLP con explicación por operación y vocabulario propio de tramos; adopción diferida" },
    AdapterInventory { adapter: "perception", coverage: Coverage::AbsentDeclared, note: "decisión BEG-132: absent_declared — percepcion especializada bajo demanda tras la via semantica (DOM/AX, AT-SPI, WebMCP primero), con dobles etiquetados OCR/OmniParser/Dexter como DecisionProvider (bases decision.*-double y reglas perception.* registradas), presupuesto GPU/CPU compartido contado y sonda con NOT_RUN declarado sin modelo; no emite observaciones de adaptador, emite candidatos deducidos ya validados contra el registro" },
    AdapterInventory { adapter: "voice", coverage: Coverage::AbsentDeclared, note: "decisión BEG-133: absent_declared — voz local e interrupcion como otra superficie de la guia (VAD por energia en proceso, reconocimiento incremental y sintesis opcional locales), con dobles etiquetados ASR/TTS (bases voice.* registradas), microfono opt-in revocable con borrado, sin retencion de audio por defecto y sonda con NOT_RUN declarado por componente sin motor presente; no emite observaciones de adaptador, emite parciales etiquetados y la intervencion reutilizada de la guia" },
    AdapterInventory { adapter: "predict", coverage: Coverage::AbsentDeclared, note: "decisión BEG-134: absent_declared — contrato Predictor agnostico con baseline EWMA/CUSUM real (base predict.ewma-cusum@v1 registrada); predicciones deducidas con horizonte, incertidumbre, revision y abstencion por deriva, error medido contra la observacion posterior archivado; no emite observaciones de adaptador. BEG-135 añade el doble JEPA etiquetado (base predict.jepa-double@v1) como segundo proveedor tras el mismo contrato, con comparativa por sesiones, criterio de adopcion falsable y JEPA real NOT_RUN; el nucleo no lo necesita" },
    AdapterInventory { adapter: "pipelinek", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — adaptador de lectura cuyo veredicto nace del RunFinished filtrado por runId; adopción diferida, BEG-112 no lo obliga" },
    AdapterInventory { adapter: "pressure", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — gobernanza de presión de cola sobre almacenes ya acotados con contadores propios; no son observaciones de adaptador" },
    AdapterInventory { adapter: "process", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — observación del proceso hijo y su presión PSI con identidad propia (pid, generación, ámbito, uid, cwd, exe: BEG-120); adopción diferida" },
    AdapterInventory { adapter: "proposal", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — borradores de propuesta desde hallazgos guardados; no es productor de observaciones" },
    AdapterInventory { adapter: "protocol", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — protocolo sobre el socket Unix y JSON de estado; transporte, no productor" },
    AdapterInventory { adapter: "pty", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — adaptador PTY mínimo de transporte de bytes; no emite observaciones clasificadas" },
    AdapterInventory { adapter: "reflex", coverage: Coverage::AbsentDeclared, note: "decisión BEG-126: absent_declared — DSL determinista de detección sobre eventos con candidatos deducidos (bases reflex.* registradas); no emite observaciones de adaptador, emite candidatos propios ya validados contra el registro" },
    AdapterInventory { adapter: "remote", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — transporte remoto opcional de solo lectura; no es productor de observaciones" },
    AdapterInventory { adapter: "repetition", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — evaluación de intentos sobre AttemptObservation propio; traducción diferida sin veredicto nuevo en BEG-112" },
    AdapterInventory { adapter: "representation", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — comparación de representación por etapas con el sello BEG-017; diagnóstico propio, no exportación clasificada" },
    AdapterInventory { adapter: "save_watch", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — escucha del recibo natural de autoguardado de NextDraw con eventos propios; adopción diferida" },
    AdapterInventory { adapter: "screen", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — proyección VT de la salida de la PTY; modelo interno de bytes, no productor" },
    AdapterInventory { adapter: "situation", coverage: Coverage::AbsentDeclared, note: "decisión BEG-121: absent_declared — situación incremental sobre este contrato (entidades/relaciones con revisión, vigencia y cobertura); no emite observaciones de adaptador, proyecta vistas propias ya validadas contra el registro" },
    AdapterInventory { adapter: "serve", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — servidor de sesión que posee el comando y el socket; infraestructura, no adaptador de observación" },
    AdapterInventory { adapter: "shoulder", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — adaptador de lectura de una sesión de Shoulder ya compartida; adopción diferida, su salida sigue sin nivel afirmado" },
    AdapterInventory { adapter: "system2", coverage: Coverage::AbsentDeclared, note: "decisión BEG-129: absent_declared — ledger de escalado de incertidumbre a System 2 sobre ACP con contexto mínimo de cápsula y candidatos deducidos de BEG-127 (base decision.system2-acp-double registrada); no emite observaciones de adaptador" },
    AdapterInventory { adapter: "tabhost", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — campos propios sin nivel; el catálogo webmcp embebido sí clasifica con referencias registradas" },
    AdapterInventory { adapter: "turn", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — turno único de escritura revocable (BEG-022); régimen de autorización propio, no observación" },
    AdapterInventory { adapter: "uat", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — recorrido UAT con evidencia mínima por caso e informe propio; no es exportación clasificada" },
    AdapterInventory { adapter: "wasmrules", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — anfitrión de analizadores WASM de reglas ajenas acotadas; no produce observaciones propias" },
    AdapterInventory { adapter: "web_delegate", coverage: Coverage::AbsentDeclared, note: "decisión BEG-112: absent_declared — delegación web de un turno que compone BEG-022 y BEG-010; no es fuente de observaciones clasificadas" },
    AdapterInventory { adapter: "webmcp", coverage: Coverage::Classified, note: "decisión BEG-112: classified — catálogo con clave ontology en el status de tabhost (BEG-107) y referencias tipadas registradas; veredictos sin cambio" },
];

/// Inventario renderizado: superficie visible de la cobertura,
/// con el mismo sobre versionado que [`export_json`] (BEG-113).
pub fn inventory_json() -> String {
    let parts: Vec<String> = ADAPTER_INVENTORY
        .iter()
        .map(|row| {
            format!(
                "{{\"adapter\":{},\"coverage\":{},\"note\":{}}}",
                json_string(row.adapter),
                json_string(row.coverage.as_str()),
                json_string(row.note),
            )
        })
        .collect();
    format!(
        "{{\"schema\":{},\"schema_version\":{},\"adapters\":[{}]}}",
        json_string(OBSERVATION_SCHEMA),
        OBSERVATION_SCHEMA_VERSION,
        parts.join(",")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_roundtrip_and_unknown_rejected() {
        for level in [
            ObservationLevel::Observed,
            ObservationLevel::Deduced,
            ObservationLevel::Verified,
        ] {
            assert_eq!(ObservationLevel::parse(level.as_str()), Some(level));
        }
        assert_eq!(ObservationLevel::parse("absent"), None);
        assert_eq!(ObservationLevel::parse(""), None);
    }

    #[test]
    fn deduced_never_rendered_as_observed() {
        // BEG-107 AC2: la superficie visible distingue el nivel.
        let d = Classified::deduced(7u64, BasisRef::rule("ensayo.tendencia"));
        assert!(!d.is_observed());
        let entry = d.to_entry("edad");
        let json = entry.to_json();
        assert!(json.contains("\"level\":\"deduced\""), "{json}");
        assert!(!json.contains("\"level\":\"observed\""), "{json}");
        assert!(json.contains("\"value\":7"), "{json}");

        let o = Classified::observed(7u64, BasisRef::source("ensayo.lecturas_almacenadas"));
        assert!(o.to_entry("conteo").to_json().contains("\"level\":\"observed\""));

        let absent = Classified::absent(7u64, "sin clasificar en BEG-107");
        assert_eq!(absent.classification_str(), "absent");
        assert!(!absent.is_observed());
        assert!(absent.to_entry("x").to_json().contains("\"level\":\"absent\""));
    }

    #[test]
    fn empty_basis_rejected() {
        assert_eq!(
            Classified::observed(1u64, BasisRef::source("")).validate(),
            Err("basis_vacia")
        );
        assert_eq!(
            Classified::deduced(1u64, BasisRef::rule("  ")).validate(),
            Err("basis_vacia")
        );
        assert_eq!(
            Classified::verified(true, BasisRef::evidence("ensayo.verificacion_lecturas"))
                .validate(),
            Ok(())
        );
        let entry =
            Classified::observed(1u64, BasisRef::source("ensayo.lecturas_almacenadas")).to_entry("");
        assert_eq!(entry.validate(), Err("nombre_vacio"));
    }

    #[test]
    fn registry_resolves_only_with_matching_kind() {
        // BEG-112 AC3: toda fila registrada resuelve consigo
        // misma, con descripción no vacía, y sin duplicados;
        // un identificador con otro tipo no resuelve.
        for row in BASIS_REGISTRY {
            assert!(!row.id.trim().is_empty(), "{row:?}");
            assert!(!row.description.trim().is_empty(), "{row:?}");
            assert!(basis_registration(row.kind, row.id).is_some(), "{row:?}");
        }
        let mut ids: Vec<(BasisKind, &str)> =
            BASIS_REGISTRY.iter().map(|r| (r.kind, r.id)).collect();
        let total = ids.len();
        ids.sort_by_key(|(kind, id)| format!("{}:{id}", kind.as_str()));
        ids.dedup();
        assert_eq!(ids.len(), total, "registro con duplicados");
        assert!(BasisRef::evidence("obi.ingest_verification").resolves());
        assert!(!BasisRef::rule("obi.ingest_verification").resolves());
        assert!(!BasisRef::evidence("obi.no_registrada").resolves());
        assert!(!BasisRef::absent("  ").resolves());
        assert!(BasisRef::absent("motivo").resolves());
    }

    #[test]
    fn unregistered_or_mistyped_basis_rejected() {
        // BEG-112 AC1/AC3: H04 — «verified» con texto no
        // registrado ya no pasa; y el tipo debe casar con el
        // nivel aunque la referencia exista para otro nivel.
        assert_eq!(
            Classified::verified(true, BasisRef::evidence("texto libre descriptivo")).validate(),
            Err("referencia_no_registrada")
        );
        assert_eq!(
            Classified::verified(true, BasisRef::rule("obi.state_of")).validate(),
            Err("tipo_basis_incorrecto")
        );
        assert_eq!(
            Classified::deduced(1u64, BasisRef::source("obi.accepted_obi_spans")).validate(),
            Err("tipo_basis_incorrecto")
        );
        assert_eq!(
            Classified::observed(1u64, BasisRef::absent("sin fuente")).validate(),
            Err("tipo_basis_incorrecto")
        );
        assert_eq!(
            Classified::absent(1u64, "").validate(),
            Err("basis_vacia")
        );
    }

    #[test]
    fn frontier_rejects_invalid_without_manual_validate() {
        // BEG-112 AC2: nadie llama a validate(); la exportación
        // es la frontera. Una evidencia inexistente jamás sale
        // como verified: sale ausente con el motivo.
        let libre = Classified::verified(true, BasisRef::evidence("evidencia: texto libre"))
            .to_entry("origen");
        let json = export_json("ensayo", &[libre]);
        assert!(!json.contains("\"level\":\"verified\""), "{json}");
        assert!(json.contains("\"name\":\"origen\",\"level\":\"absent\""), "{json}");
        assert!(json.contains("invalidado en la frontera de exportación (BEG-112)"), "{json}");
        assert!(json.contains("referencia_no_registrada"), "{json}");
        assert!(json.contains("\"value\":true"), "{json}");

        // Tipo incorrecto y base vacía también se degradan.
        let cruzada = Classified::deduced(1u64, BasisRef::source("obi.accepted_obi_spans"))
            .to_entry("conteo");
        let vacia = Classified::verified(true, BasisRef::evidence("")).to_entry("vacio");
        let json = export_json("ensayo", &[cruzada, vacia]);
        assert!(!json.contains("\"level\":\"deduced\""), "{json}");
        assert!(!json.contains("\"level\":\"verified\""), "{json}");
        assert!(json.contains("tipo_basis_incorrecto"), "{json}");
        assert!(json.contains("basis_vacia"), "{json}");
    }

    /// Adaptador inválido (BEG-112 AC2): emite un verified sin
    /// evidencia registrada junto a un observado válido.
    struct InvalidAdapter;

    impl ObservationAdapter for InvalidAdapter {
        fn adapter_name(&self) -> &str {
            "invalido"
        }

        fn observations(&self) -> Vec<ClassifiedEntry> {
            vec![
                Classified::verified(true, BasisRef::evidence("evidencia.inexistente"))
                    .to_entry("origen"),
                Classified::observed(3u64, BasisRef::source("ensayo.lecturas_almacenadas"))
                    .to_entry("lecturas"),
            ]
        }
    }

    #[test]
    fn export_adapter_is_the_frontier() {
        // AC2 por la vía del adaptador: sin validate() manual,
        // lo inválido se degrada y lo válido pasa intacto.
        let json = export_adapter(&InvalidAdapter);
        assert!(!json.contains("\"level\":\"verified\""), "{json}");
        assert!(json.contains("\"name\":\"origen\",\"level\":\"absent\""), "{json}");
        assert!(json.contains("referencia_no_registrada"), "{json}");
        assert!(
            json.contains("\"name\":\"lecturas\",\"level\":\"observed\""),
            "{json}"
        );
        assert!(json.contains("fuente: lecturas almacenadas del ensayo"), "{json}");
    }

    /// Adaptador de ensayo (BEG-107 AC3): emite por el contrato
    /// común sin tocar motor de hallazgos, CLI ni exportación.
    struct EnsayoAdapter {
        lecturas: u64,
    }

    impl ObservationAdapter for EnsayoAdapter {
        fn adapter_name(&self) -> &str {
            "ensayo"
        }

        fn observations(&self) -> Vec<ClassifiedEntry> {
            vec![
                Classified::observed(
                    self.lecturas,
                    BasisRef::source("ensayo.lecturas_almacenadas"),
                )
                .to_entry("lecturas"),
                Classified::verified(
                    self.lecturas > 0,
                    BasisRef::evidence("ensayo.verificacion_lecturas"),
                )
                .to_entry("lecturas_comprobadas"),
                Classified::deduced(
                    self.lecturas > 0,
                    BasisRef::rule("ensayo.tendencia"),
                )
                .to_entry("tendencia"),
                Classified::absent(
                    Option::<u64>::None,
                    "el ensayo no verifica efecto alguno en el mundo",
                )
                .to_entry("efecto_real"),
            ]
        }
    }

    #[test]
    fn trial_adapter_exports_without_touching_consumers() {
        // AC3: el consumidor genérico no conoce al ensayo.
        let ensayo = EnsayoAdapter { lecturas: 3 };
        for entry in ensayo.observations() {
            assert_eq!(entry.validate(), Ok(()), "{entry:?}");
        }
        let json = export_adapter(&ensayo);
        assert!(json.contains("\"adapter\":\"ensayo\""), "{json}");
        assert!(json.contains("\"name\":\"lecturas\",\"level\":\"observed\""), "{json}");
        assert!(
            json.contains("\"name\":\"lecturas_comprobadas\",\"level\":\"verified\""),
            "{json}"
        );
        assert!(json.contains("\"name\":\"tendencia\",\"level\":\"deduced\""), "{json}");
        assert!(json.contains("\"name\":\"efecto_real\",\"level\":\"absent\""), "{json}");
        // BEG-112: las bases visibles salen del registro.
        assert!(
            json.contains("evidencia: conteo almacenado del ensayo contrastado"),
            "{json}"
        );
    }

    #[test]
    fn inventory_declares_coverage_honestly() {
        assert_eq!(ADAPTER_INVENTORY.len(), 48);
        let classified: Vec<&str> = ADAPTER_INVENTORY
            .iter()
            .filter(|r| r.coverage == Coverage::Classified)
            .map(|r| r.adapter)
            .collect();
        // BEG-112 AC4: ningún módulo nuevo entra clasificado
        // solo para cumplir el inventario.
        assert_eq!(classified, ["obi", "webmcp"]);
        // Cada productor lleva su decisión BEG-112 explícita;
        // los clasificados nombran las referencias registradas
        // y los ausentes justifican la ausencia declarada.
        for row in ADAPTER_INVENTORY {
            assert!(
                row.note.contains("decisión BEG-112")
                    || row.note.contains("decisión BEG-121")
                    || row.note.contains("decisión BEG-122")
                    || row.note.contains("decisión BEG-124")
                    || row.note.contains("decisión BEG-126")
                    || row.note.contains("decisión BEG-127")
                    || row.note.contains("decisión BEG-129")
                    || row.note.contains("decisión BEG-132")
                    || row.note.contains("decisión BEG-133")
                    || row.note.contains("decisión BEG-134"),
                "{row:?}"
            );
            match row.coverage {
                Coverage::Classified => assert!(
                    row.note.contains("referencias tipadas registradas"),
                    "{row:?}"
                ),
                Coverage::AbsentDeclared => assert!(
                    row.note.contains("absent_declared"),
                    "{row:?}"
                ),
            }
        }
        let json = inventory_json();
        assert!(json.contains("\"adapter\":\"obi\",\"coverage\":\"classified\""), "{json}");
        assert!(json.contains("\"adapter\":\"tabhost\",\"coverage\":\"absent_declared\""), "{json}");
    }

    #[test]
    fn export_carries_own_schema_without_backlog_task() {
        // BEG-113 AC1: el sobre nombra el esquema del protocolo
        // de observación y su versión, nunca la tarea del
        // backlog que originó el contrato (BEG-107); el
        // adaptador y las entradas se siguen leyendo igual.
        let entry = Classified::observed(7u64, BasisRef::source("ensayo.lecturas_almacenadas"))
            .to_entry("lecturas");
        let json = export_json("ensayo", &[entry]);
        assert!(
            json.contains("\"schema\":\"begira-observation\",\"schema_version\":1"),
            "{json}"
        );
        assert!(!json.contains("\"task\":\"BEG-107\""), "{json}");
        assert!(!json.contains("\"task\""), "{json}");
        assert!(json.contains("\"adapter\":\"ensayo\""), "{json}");
        assert!(
            json.contains("\"name\":\"lecturas\",\"level\":\"observed\""),
            "{json}"
        );

        let inventory = inventory_json();
        assert!(
            inventory.contains("\"schema\":\"begira-observation\",\"schema_version\":1"),
            "{inventory}"
        );
        assert!(!inventory.contains("\"task\":\"BEG-107\""), "{inventory}");
        assert!(!inventory.contains("\"task\""), "{inventory}");
    }

    #[test]
    fn supported_schema_accepted_and_unknown_declared() {
        // BEG-113 AC3: el consumidor acepta el par soportado y
        // declara explícitamente todo lo demás —versión
        // desconocida, esquema ajeno y payload anterior a
        // BEG-113 sin declaración— en vez de interpretarlo.
        assert_eq!(
            check_observation_schema(OBSERVATION_SCHEMA, OBSERVATION_SCHEMA_VERSION),
            Ok(())
        );
        let rechazo = check_observation_schema(OBSERVATION_SCHEMA, 999).unwrap_err();
        assert_eq!(rechazo.found_schema.as_deref(), Some(OBSERVATION_SCHEMA));
        assert_eq!(rechazo.found_schema_version, Some(999));
        let texto = rechazo.to_string();
        assert!(texto.contains("no soportado"), "{texto}");
        assert!(texto.contains("schema_version=999"), "{texto}");
        assert!(
            texto.contains("soportado schema=\"begira-observation\" schema_version=1"),
            "{texto}"
        );

        // Lectura compatible: lo que emite hoy pasa el contraste.
        let ensayo = EnsayoAdapter { lecturas: 3 };
        assert_eq!(check_export_schema(&export_adapter(&ensayo)), Ok(()));
        assert_eq!(check_export_schema(&inventory_json()), Ok(()));

        // Versión desconocida en un payload con la misma forma.
        let futura = "{\"schema\":\"begira-observation\",\"schema_version\":999,\"adapter\":\"ensayo\",\"entries\":[]}";
        let rechazo = check_export_schema(futura).unwrap_err();
        assert_eq!(rechazo.found_schema_version, Some(999));

        // Esquema ajeno, aunque la versión numérica coincida.
        let ajeno = "{\"schema\":\"otro-protocolo\",\"schema_version\":1,\"adapter\":\"ensayo\",\"entries\":[]}";
        let rechazo = check_export_schema(ajeno).unwrap_err();
        assert_eq!(rechazo.found_schema.as_deref(), Some("otro-protocolo"));
        assert_eq!(rechazo.found_schema_version, Some(1));

        // Payload previo a BEG-113: sin declaración de esquema.
        // No se consume en silencio: se declara lo ausente.
        let legado = "{\"adapter\":\"obi\",\"task\":\"BEG-107\",\"entries\":[]}";
        let rechazo = check_export_schema(legado).unwrap_err();
        assert_eq!(rechazo.found_schema, None);
        assert_eq!(rechazo.found_schema_version, None);
        assert!(rechazo.to_string().contains("<ausente>"), "{rechazo}");
    }
}
