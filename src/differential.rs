//! Recorrido diferencial (BEG-138, capstone del paquete Cognitive
//! Runtime): el mismo recorrido ejecutado por vías distintas —
//! observación directa, reglas en replay, agente vía cápsula,
//! modelo y lector de pantalla— con las diferencias medidas y
//! atribuidas, no solo comparadas superficialmente. Consolida
//! sin reimplementar: la cápsula de BEG-124 es la situación que
//! viaja entre vías, el replay semántico es el de BEG-114/BEG-126
//! (el mismo `Engine` de producción), la regresión mínima de
//! BEG-136 y la comparativa de BEG-128 fijan el patrón de
//! honestidad (doble etiquetado declarado, `NOT_RUN` ≠ PASS).
//!
//! Modelo: un **recorrido** es una lista ordenada de pasos
//! ([`JourneyStep`]: id, operación y revisión esperada opcional).
//! Cada vía declarada ([`DeclaredVia`]) ejecuta el recorrido y
//! deja un intento por paso ([`RouteAttempt`]) con su resultado
//! (vocabulario de BEG-008, [`OutcomeKind`]), su evidencia, su
//! revisión declarada, la fuente del intento (`real` o
//! `doble_etiquetado`: un doble nunca se presenta como servicio
//! real) y sus dimensiones declaradas —latencia, consumo,
//! inferencias y tokens, todas opcionales—.
//!
//! Honestidad por construcción:
//! - Una vía puede declararse `not_run` con motivo cerrado; los
//!   intentos sobre una vía `not_run` son error
//!   (`intento_en_via_not_run`), nunca un PASS fingido. Una vía
//!   declarada sin intentos y sin motivo es también error
//!   (`via_declarada_sin_ejecucion`): lo no ejercitado se declara
//!   `NOT_RUN`, no se omite en silencio.
//! - El veredicto jamás es un PASS global con huecos: sin dos
//!   vías medidas no hay diferencial (`sin_suficiencia`); si las
//!   medidas coinciden pero alguna declarada es `NOT_RUN`, el
//!   veredicto es `coinciden_con_not_run`; solo sin divergencias
//!   ni `NOT_RUN` es `coinciden`.
//! - Cada diferencia se atribuye con el tipo cerrado
//!   ([`AttributionKind`]): `canal` (las vías discrepan en el
//!   resultado del paso), `revision` (la revisión declarada por
//!   la vía no es la esperada del paso), `cobertura` (la vía no
//!   intentó el paso) y `latencia` (la dimensión de latencia está
//!   declarada en unas vías y no en otras). El primer paso
//!   divergente se identifica en orden del recorrido, estilo
//!   BEG-114 (`primer_divergente`).
//! - Los totales por vía solo se suman si **todos** los intentos
//!   declaran la dimensión; si falta alguna, el total es `null`
//!   en el JSON (dimensión `NOT_RUN` parcial declarada con su
//!   recuento `*_declarado_en`), nunca un cero disfrazado. Las
//!   unidades las declara quien mide (p. ej. en la vía agente
//!   los «tokens» son los bytes del resumen de cápsula entregado,
//!   no tokens de un modelo): el módulo suma lo declarado, no
//!   estima nada.
//! - El informe declara `sin_comparacion_equivalente:["skydive"]`:
//!   sin una comparación equivalente ejecutada no se afirma
//!   superioridad sobre Skydive ni sobre ningún sistema externo
//!   (AC#3 de la tarea).
//!
//! Adaptadores desde productores reales (este módulo no ejecuta
//! nada: consume lo ya producido y lo mapea al vocabulario del
//! recorrido): [`from_pipelinek_tracker`] (BEG-016),
//! [`from_capsule_item`] (BEG-124), [`from_reflex_emitted`]
//! (BEG-126, mismo motor en vivo y en replay) y
//! [`from_nextdraw_resolution`] (BEG-017). Los límites de cada
//! productor siguen siendo los suyos: p. ej. una transcripción
//! de NextDraw es un doble etiquetado del puente, no el puente.
//!
//! Este módulo no tiene red ni procesos externos: es núcleo puro
//! sobre intentos ya observados, como `channel_compare` (BEG-011),
//! del que difiere en que el recorrido es una secuencia con orden
//! (primer divergente) y con dimensiones medidas por vía, no una
//! paridad por canal sin orden.

#![allow(dead_code)]

use std::collections::{HashMap, HashSet};

use crate::capsule::CapsuleItem;
use crate::evidence::json_string;
use crate::nextdraw::Resolution;
use crate::ontology::ObservationLevel;
use crate::pipelinek::Tracker;
use crate::uat::OutcomeKind;

/// Esquema propio del informe diferencial, sin literal de tarea
/// en el payload, como el sobre de observación (BEG-113).
pub const DIFFERENTIAL_SCHEMA: &str = "begira-differential";
/// Versión del esquema emitido aquí.
pub const DIFFERENTIAL_SCHEMA_VERSION: u32 = 1;
/// Sistemas externos sin comparación equivalente ejecutada: el
/// informe lo declara siempre (AC#3); nunca se afirma
/// superioridad sobre ellos.
pub const SIN_COMPARACION_EQUIVALENTE: [&str; 1] = ["skydive"];

/// Vía de ejecución del recorrido. `lector_pantalla` existe en el
/// vocabulario para declararse `NOT_RUN` donde no haya un lector
/// real ejercitable: jamás se finge probado (como en BEG-011).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViaKind {
    /// Observación directa del productor (p. ej. el `Tracker` de
    /// PipelineK o la resolución de NextDraw ya ejecutada).
    Observacion,
    /// Reglas en replay semántico (el `Engine` de BEG-126 plegado
    /// sobre el guion grabado, BEG-114).
    Reglas,
    /// El agente leyendo la cápsula de situación (BEG-124) por la
    /// superficie MCP existente.
    AgenteCapsula,
    /// Un modelo (System 2, BEG-129; percepción, BEG-132) cuando
    /// hay proveedor real: sin él se declara `NOT_RUN` y un doble
    /// de pruebas viaja etiquetado `doble_etiquetado`, nunca como
    /// modelo medido.
    Modelo,
    /// Lector de pantalla real: sin él en esta máquina, `NOT_RUN`.
    LectorPantalla,
}

impl ViaKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ViaKind::Observacion => "observacion",
            ViaKind::Reglas => "reglas",
            ViaKind::AgenteCapsula => "agente_capsula",
            ViaKind::Modelo => "modelo",
            ViaKind::LectorPantalla => "lector_pantalla",
        }
    }
}

/// Fuente de un intento: producción real ejecutada o doble
/// etiquetado como tal (transcripción, guion de dobles). La
/// etiqueta viaja en el informe por intento y por vía.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FuenteKind {
    Real,
    DobleEtiquetado,
}

impl FuenteKind {
    pub fn as_str(self) -> &'static str {
        match self {
            FuenteKind::Real => "real",
            FuenteKind::DobleEtiquetado => "doble_etiquetado",
        }
    }
}

/// Un paso del recorrido: el mismo para todas las vías. La
/// revisión esperada, cuando se declara, es el ancla de la
/// atribución `revision` (p. ej. el sello de NextDraw de BEG-017).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JourneyStep {
    pub id: String,
    pub operacion: String,
    pub revision_esperada: Option<String>,
}

impl JourneyStep {
    pub fn new(id: &str, operacion: &str) -> Self {
        JourneyStep {
            id: id.to_string(),
            operacion: operacion.to_string(),
            revision_esperada: None,
        }
    }

    pub fn with_revision(id: &str, operacion: &str, revision_esperada: &str) -> Self {
        JourneyStep {
            id: id.to_string(),
            operacion: operacion.to_string(),
            revision_esperada: Some(revision_esperada.to_string()),
        }
    }
}

/// Vía declarada del recorrido. Con `not_run_reason: Some` la vía
/// no se ejercita en este entorno y así se declara (motivo
/// cerrado no vacío); con `None` ha de haber intentos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeclaredVia {
    pub via: ViaKind,
    pub not_run_reason: Option<&'static str>,
}

impl DeclaredVia {
    pub fn measured(via: ViaKind) -> Self {
        DeclaredVia {
            via,
            not_run_reason: None,
        }
    }

    pub fn not_run(via: ViaKind, reason: &'static str) -> Self {
        DeclaredVia {
            via,
            not_run_reason: Some(reason),
        }
    }

    pub fn is_not_run(&self) -> bool {
        self.not_run_reason.is_some()
    }
}

/// Un intento de una vía sobre un paso: hecho separado con
/// resultado, evidencia, revisión y dimensiones declaradas
/// propias. Ninguna dimensión se estima: lo no medido es `None`
/// y el informe lo declara `NOT_RUN` parcial.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteAttempt {
    pub via: ViaKind,
    pub paso_id: String,
    pub resultado: OutcomeKind,
    pub evidencia: String,
    pub revision: Option<String>,
    pub fuente: FuenteKind,
    /// Latencia declarada de este intento, en ms (de pared medida
    /// o declarada por el productor; la evidencia lo dice).
    pub latencia_ms: Option<u64>,
    /// Consumo declarado por este intento, en las unidades de la
    /// evidencia (eventos leídos, pasos plegados, ítems…).
    pub consumo: Option<u64>,
    /// Inferencias declaradas (llamadas a un modelo/doble).
    pub inferencias: Option<u64>,
    /// Tokens declarados por la vía (p. ej. bytes del resumen de
    /// cápsula entregado en la vía agente; nunca estimados).
    pub tokens: Option<u64>,
}

impl RouteAttempt {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        via: ViaKind,
        paso_id: &str,
        resultado: OutcomeKind,
        evidencia: &str,
        fuente: FuenteKind,
    ) -> Self {
        RouteAttempt {
            via,
            paso_id: paso_id.to_string(),
            resultado,
            evidencia: evidencia.to_string(),
            revision: None,
            fuente,
            latencia_ms: None,
            consumo: None,
            inferencias: None,
            tokens: None,
        }
    }

    pub fn with_revision(mut self, revision: &str) -> Self {
        self.revision = Some(revision.to_string());
        self
    }

    pub fn with_latencia_ms(mut self, latencia_ms: u64) -> Self {
        self.latencia_ms = Some(latencia_ms);
        self
    }

    pub fn with_consumo(mut self, consumo: u64) -> Self {
        self.consumo = Some(consumo);
        self
    }

    pub fn with_inferencias(mut self, inferencias: u64) -> Self {
        self.inferencias = Some(inferencias);
        self
    }

    pub fn with_tokens(mut self, tokens: u64) -> Self {
        self.tokens = Some(tokens);
        self
    }
}

/// Por qué no se pudo ejecutar el diferencial: cada defecto
/// nombra su estructura; nada se descarta en silencio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffError {
    EmptySteps,
    StepDuplicado,
    EmptyDeclared,
    ViaDuplicada,
    PasoDesconocido,
    ViaNoDeclarada,
    /// Intento sobre una vía declarada `NOT_RUN`: fingir su
    /// ejecución está cerrado por construcción.
    IntentoEnViaNotRun,
    IntentoDuplicado,
    /// Vía declarada sin ejecutar y sin motivo `NOT_RUN`: lo no
    /// ejercitado se declara, no se omite.
    ViaDeclaradaSinEjecucion,
    EmptyField(&'static str),
}

impl DiffError {
    pub fn as_str(self) -> &'static str {
        match self {
            DiffError::EmptySteps => "sin_pasos",
            DiffError::StepDuplicado => "paso_duplicado",
            DiffError::EmptyDeclared => "sin_vias_declaradas",
            DiffError::ViaDuplicada => "via_duplicada",
            DiffError::PasoDesconocido => "paso_desconocido",
            DiffError::ViaNoDeclarada => "via_no_declarada",
            DiffError::IntentoEnViaNotRun => "intento_en_via_not_run",
            DiffError::IntentoDuplicado => "intento_duplicado",
            DiffError::ViaDeclaradaSinEjecucion => "via_declarada_sin_ejecucion",
            DiffError::EmptyField(f) => f,
        }
    }
}

/// Estado acreditado de una vía en el informe: medida de verdad
/// o `NOT_RUN` declarado con motivo. Jamás hay un tercer estado
/// que mezcle ambos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViaState {
    Medida,
    NotRun,
}

impl ViaState {
    pub fn as_str(self) -> &'static str {
        match self {
            ViaState::Medida => "medida",
            ViaState::NotRun => "not_run",
        }
    }
}

/// Tipo cerrado de atribución de una diferencia entre vías.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttributionKind {
    /// Las vías medidas discrepan en el resultado del paso.
    Canal,
    /// La revisión declarada por la vía no es la esperada.
    Revision,
    /// La vía no intentó el paso (cobertura parcial declarada).
    Cobertura,
    /// La latencia está declarada en unas vías y no en otras.
    Latencia,
}

impl AttributionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            AttributionKind::Canal => "canal",
            AttributionKind::Revision => "revision",
            AttributionKind::Cobertura => "cobertura",
            AttributionKind::Latencia => "latencia",
        }
    }
}

/// Una diferencia atribuida: tipo cerrado, paso, vía (si aplica)
/// y detalle factual con los valores observados.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attribution {
    pub tipo: AttributionKind,
    pub paso_id: String,
    pub via: Option<ViaKind>,
    pub detalle: String,
}

impl Attribution {
    fn to_json(&self) -> String {
        let via = match self.via {
            Some(v) => json_string(v.as_str()),
            None => "null".to_string(),
        };
        format!(
            "{{\"tipo\":{},\"paso\":{},\"via\":{},\"detalle\":{}}}",
            json_string(self.tipo.as_str()),
            json_string(&self.paso_id),
            via,
            json_string(&self.detalle),
        )
    }
}

/// Resultado de una vía sobre un paso, tal como entra en el
/// informe (sin las dimensiones, que viven en el resumen de vía).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepResult {
    pub via: ViaKind,
    pub resultado: OutcomeKind,
    pub evidencia: String,
    pub revision: Option<String>,
    pub fuente: FuenteKind,
}

impl StepResult {
    fn to_json(&self) -> String {
        let revision = match &self.revision {
            Some(r) => json_string(r),
            None => "null".to_string(),
        };
        format!(
            "{{\"via\":{},\"resultado\":{},\"evidencia\":{},\"revision\":{},\"fuente\":{}}}",
            json_string(self.via.as_str()),
            json_string(self.resultado.as_str()),
            json_string(&self.evidencia),
            revision,
            json_string(self.fuente.as_str()),
        )
    }
}

/// Comparación de un paso entre las vías que lo intentaron.
/// `divergente` es verdadero si las vías medidas discrepan en
/// resultado o alguna revisión no es la esperada; la falta de
/// intento de una vía no diverge: se atribuye como cobertura.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepComparison {
    pub paso_id: String,
    pub operacion: String,
    pub divergente: bool,
    pub resultados: Vec<StepResult>,
}

impl StepComparison {
    pub fn result_for(&self, via: ViaKind) -> Option<&StepResult> {
        self.resultados.iter().find(|r| r.via == via)
    }

    fn to_json(&self) -> String {
        let resultados = self
            .resultados
            .iter()
            .map(|r| r.to_json())
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"paso\":{},\"operacion\":{},\"divergente\":{},\"resultados\":[{}]}}",
            json_string(&self.paso_id),
            json_string(&self.operacion),
            self.divergente,
            resultados,
        )
    }
}

/// Suma de una dimensión por vía: presente solo si todos los
/// intentos la declararon; si no, `total: None` (JSON `null`)
/// con el recuento de declarados a la vista.
fn dimension_total(values: &[Option<u64>]) -> (Option<u64>, usize) {
    let declared = values.iter().filter(|v| v.is_some()).count();
    if !values.is_empty() && declared == values.len() {
        (Some(values.iter().filter_map(|v| *v).sum()), declared)
    } else {
        (None, declared)
    }
}

fn opt_num(value: Option<u64>) -> String {
    match value {
        Some(n) => n.to_string(),
        None => "null".to_string(),
    }
}

/// Resumen por vía: estado, cobertura, éxitos y las cuatro
/// dimensiones del informe (latencia, consumo, inferencias,
/// tokens) con su total solo si está completo por construcción.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViaSummary {
    pub via: ViaKind,
    pub estado: ViaState,
    pub motivo_not_run: Option<&'static str>,
    pub pasos_intentados: usize,
    pub pasos_totales: usize,
    /// Permilles intentados sobre el recorrido; `None` si la vía
    /// es `not_run` (no hay denominador ejercitado que fingir).
    pub cobertura_permille: Option<u32>,
    pub exitosos: usize,
    pub latencia_ms_total: Option<u64>,
    pub latencia_declarada_en: usize,
    pub consumo_total: Option<u64>,
    pub consumo_declarado_en: usize,
    pub inferencias_total: Option<u64>,
    pub inferencias_declarado_en: usize,
    pub tokens_total: Option<u64>,
    pub tokens_declarado_en: usize,
    /// Fuentes presentes en los intentos, en orden real, doble.
    pub fuentes: Vec<FuenteKind>,
}

impl ViaSummary {
    fn to_json(&self) -> String {
        let cobertura = match self.cobertura_permille {
            Some(n) => n.to_string(),
            None => "null".to_string(),
        };
        let motivo = match self.motivo_not_run {
            Some(m) => json_string(m),
            None => "null".to_string(),
        };
        let fuentes = self
            .fuentes
            .iter()
            .map(|f| json_string(f.as_str()))
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"via\":{},\"estado\":{},\"motivo_not_run\":{},\"pasos_intentados\":{},\"pasos_totales\":{},\"cobertura_permille\":{},\"exitosos\":{},\"latencia_ms_total\":{},\"latencia_declarada_en\":{},\"consumo_total\":{},\"consumo_declarado_en\":{},\"inferencias_total\":{},\"inferencias_declarado_en\":{},\"tokens_total\":{},\"tokens_declarado_en\":{},\"fuentes\":[{}]}}",
            json_string(self.via.as_str()),
            json_string(self.estado.as_str()),
            motivo,
            self.pasos_intentados,
            self.pasos_totales,
            cobertura,
            self.exitosos,
            opt_num(self.latencia_ms_total),
            self.latencia_declarada_en,
            opt_num(self.consumo_total),
            self.consumo_declarado_en,
            opt_num(self.inferencias_total),
            self.inferencias_declarado_en,
            opt_num(self.tokens_total),
            self.tokens_declarado_en,
            fuentes,
        )
    }
}

/// Veredicto del diferencial. Ningún valor vale PASS con huecos:
/// `coinciden` exige ≥2 vías medidas sin divergencias ni
/// `NOT_RUN`; `coinciden_con_not_run` deja el hueco declarado;
/// `sin_suficiencia` jamás afirma nada sobre coincidencia.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Coinciden,
    CoincidenConNotRun,
    Divergente,
    SinSuficiencia,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Coinciden => "coinciden",
            Verdict::CoincidenConNotRun => "coinciden_con_not_run",
            Verdict::Divergente => "divergente",
            Verdict::SinSuficiencia => "sin_suficiencia_diferencial",
        }
    }
}

/// Informe completo del recorrido diferencial.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DifferentialReport {
    pub recorrido: String,
    pub veredicto: Verdict,
    /// Primer paso divergente en orden del recorrido (BEG-114).
    pub primer_divergente: Option<String>,
    pub pasos: Vec<StepComparison>,
    pub vias: Vec<ViaSummary>,
    pub atribuciones: Vec<Attribution>,
}

impl DifferentialReport {
    pub fn via(&self, via: ViaKind) -> Option<&ViaSummary> {
        self.vias.iter().find(|v| v.via == via)
    }

    pub fn step(&self, paso_id: &str) -> Option<&StepComparison> {
        self.pasos.iter().find(|p| p.paso_id == paso_id)
    }

    pub fn to_json(&self) -> String {
        let primer = match &self.primer_divergente {
            Some(p) => json_string(p),
            None => "null".to_string(),
        };
        let sin_comparacion = SIN_COMPARACION_EQUIVALENTE
            .iter()
            .map(|s| json_string(s))
            .collect::<Vec<_>>()
            .join(",");
        let pasos = self
            .pasos
            .iter()
            .map(|p| p.to_json())
            .collect::<Vec<_>>()
            .join(",");
        let vias = self
            .vias
            .iter()
            .map(|v| v.to_json())
            .collect::<Vec<_>>()
            .join(",");
        let atribuciones = self
            .atribuciones
            .iter()
            .map(|a| a.to_json())
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"schema\":{},\"schema_version\":{},\"recorrido\":{},\"veredicto\":{},\"primer_divergente\":{},\"not_run_es_pass\":false,\"sin_comparacion_equivalente\":[{}],\"pasos\":[{}],\"vias\":[{}],\"atribuciones\":[{}]}}",
            json_string(DIFFERENTIAL_SCHEMA),
            DIFFERENTIAL_SCHEMA_VERSION,
            json_string(&self.recorrido),
            json_string(self.veredicto.as_str()),
            primer,
            sin_comparacion,
            pasos,
            vias,
            atribuciones,
        )
    }
}

/// Ejecuta el diferencial: valida el recorrido, las vías
/// declaradas y los intentos (sin descartar nada en silencio),
/// compara paso a paso en orden, atribuye cada diferencia y
/// resume las dimensiones por vía.
pub fn run(
    recorrido: &str,
    steps: &[JourneyStep],
    declared: &[DeclaredVia],
    attempts: &[RouteAttempt],
) -> Result<DifferentialReport, DiffError> {
    if recorrido.trim().is_empty() {
        return Err(DiffError::EmptyField("recorrido_vacio"));
    }
    if steps.is_empty() {
        return Err(DiffError::EmptySteps);
    }
    let mut paso_ids: HashSet<&str> = HashSet::with_capacity(steps.len());
    for step in steps {
        if step.id.trim().is_empty() {
            return Err(DiffError::EmptyField("paso_vacio"));
        }
        if step.operacion.trim().is_empty() {
            return Err(DiffError::EmptyField("operacion_vacia"));
        }
        if !paso_ids.insert(step.id.as_str()) {
            return Err(DiffError::StepDuplicado);
        }
    }
    if declared.is_empty() {
        return Err(DiffError::EmptyDeclared);
    }
    let mut declared_map: HashMap<ViaKind, &DeclaredVia> = HashMap::with_capacity(declared.len());
    for d in declared {
        if let Some(reason) = d.not_run_reason {
            if reason.trim().is_empty() {
                return Err(DiffError::EmptyField("motivo_not_run_vacio"));
            }
        }
        if declared_map.insert(d.via, d).is_some() {
            return Err(DiffError::ViaDuplicada);
        }
    }
    let mut indice: HashMap<(ViaKind, &str), &RouteAttempt> =
        HashMap::with_capacity(attempts.len());
    let mut intentos_por_via: HashMap<ViaKind, usize> = HashMap::new();
    for a in attempts {
        if a.evidencia.trim().is_empty() {
            return Err(DiffError::EmptyField("evidencia_vacia"));
        }
        if !paso_ids.contains(a.paso_id.as_str()) {
            return Err(DiffError::PasoDesconocido);
        }
        let decl = declared_map.get(&a.via).ok_or(DiffError::ViaNoDeclarada)?;
        if decl.is_not_run() {
            return Err(DiffError::IntentoEnViaNotRun);
        }
        if indice.insert((a.via, a.paso_id.as_str()), a).is_some() {
            return Err(DiffError::IntentoDuplicado);
        }
        *intentos_por_via.entry(a.via).or_insert(0) += 1;
    }
    for d in declared {
        if !d.is_not_run() && intentos_por_via.get(&d.via).copied().unwrap_or(0) == 0 {
            return Err(DiffError::ViaDeclaradaSinEjecucion);
        }
    }
    let measured: Vec<ViaKind> = declared
        .iter()
        .filter(|d| !d.is_not_run())
        .map(|d| d.via)
        .collect();
    let mut pasos: Vec<StepComparison> = Vec::with_capacity(steps.len());
    let mut atribuciones: Vec<Attribution> = Vec::new();
    let mut primer_divergente: Option<String> = None;
    for step in steps {
        let mut resultados: Vec<StepResult> = Vec::new();
        let mut presentes: Vec<&RouteAttempt> = Vec::new();
        for via in &measured {
            match indice.get(&(*via, step.id.as_str())) {
                Some(a) => {
                    presentes.push(a);
                    resultados.push(StepResult {
                        via: a.via,
                        resultado: a.resultado,
                        evidencia: a.evidencia.clone(),
                        revision: a.revision.clone(),
                        fuente: a.fuente,
                    });
                    if let (Some(esperada), Some(visto)) = (&step.revision_esperada, &a.revision) {
                        if visto != esperada {
                            atribuciones.push(Attribution {
                                tipo: AttributionKind::Revision,
                                paso_id: step.id.clone(),
                                via: Some(a.via),
                                detalle: format!(
                                    "paso={} via={} revision={} esperada={}",
                                    step.id,
                                    a.via.as_str(),
                                    visto,
                                    esperada
                                ),
                            });
                        }
                    }
                }
                None => atribuciones.push(Attribution {
                    tipo: AttributionKind::Cobertura,
                    paso_id: step.id.clone(),
                    via: Some(*via),
                    detalle: format!(
                        "paso={} via={} sin intento en este paso; cobertura parcial declarada",
                        step.id,
                        via.as_str()
                    ),
                }),
            }
        }
        let mut distintos: Vec<OutcomeKind> = Vec::new();
        for r in &resultados {
            if !distintos.contains(&r.resultado) {
                distintos.push(r.resultado);
            }
        }
        let revision_distinta = atribuciones
            .iter()
            .any(|at| at.tipo == AttributionKind::Revision && at.paso_id == step.id);
        let divergente = distintos.len() > 1 || revision_distinta;
        if distintos.len() > 1 {
            let detalle = resultados
                .iter()
                .map(|r| format!("{}={}", r.via.as_str(), r.resultado.as_str()))
                .collect::<Vec<_>>()
                .join(" ");
            atribuciones.push(Attribution {
                tipo: AttributionKind::Canal,
                paso_id: step.id.clone(),
                via: None,
                detalle: format!("paso={} {}", step.id, detalle),
            });
        }
        if !presentes.is_empty() {
            let con_latencia: Vec<&str> = presentes
                .iter()
                .filter(|a| a.latencia_ms.is_some())
                .map(|a| a.via.as_str())
                .collect();
            if !con_latencia.is_empty() && con_latencia.len() < presentes.len() {
                atribuciones.push(Attribution {
                    tipo: AttributionKind::Latencia,
                    paso_id: step.id.clone(),
                    via: None,
                    detalle: format!(
                        "paso={} latencia declarada en [{}] y no medida en el resto de vias presentes",
                        step.id,
                        con_latencia.join(",")
                    ),
                });
            }
        }
        if divergente && primer_divergente.is_none() {
            primer_divergente = Some(step.id.clone());
        }
        pasos.push(StepComparison {
            paso_id: step.id.clone(),
            operacion: step.operacion.clone(),
            divergente,
            resultados,
        });
    }
    let mut vias: Vec<ViaSummary> = Vec::with_capacity(declared.len());
    for d in declared {
        let mine: Vec<&RouteAttempt> = attempts.iter().filter(|a| a.via == d.via).collect();
        let (lat_total, lat_decl) =
            dimension_total(&mine.iter().map(|a| a.latencia_ms).collect::<Vec<_>>());
        let (cons_total, cons_decl) =
            dimension_total(&mine.iter().map(|a| a.consumo).collect::<Vec<_>>());
        let (inf_total, inf_decl) =
            dimension_total(&mine.iter().map(|a| a.inferencias).collect::<Vec<_>>());
        let (tok_total, tok_decl) =
            dimension_total(&mine.iter().map(|a| a.tokens).collect::<Vec<_>>());
        let mut fuentes: Vec<FuenteKind> = Vec::new();
        for f in [FuenteKind::Real, FuenteKind::DobleEtiquetado] {
            if mine.iter().any(|a| a.fuente == f) {
                fuentes.push(f);
            }
        }
        let cobertura = if d.is_not_run() {
            None
        } else {
            Some((mine.len() as u64 * 1000 / steps.len() as u64) as u32)
        };
        vias.push(ViaSummary {
            via: d.via,
            estado: if d.is_not_run() {
                ViaState::NotRun
            } else {
                ViaState::Medida
            },
            motivo_not_run: d.not_run_reason,
            pasos_intentados: mine.len(),
            pasos_totales: steps.len(),
            cobertura_permille: cobertura,
            exitosos: mine
                .iter()
                .filter(|a| a.resultado == OutcomeKind::Success)
                .count(),
            latencia_ms_total: lat_total,
            latencia_declarada_en: lat_decl,
            consumo_total: cons_total,
            consumo_declarado_en: cons_decl,
            inferencias_total: inf_total,
            inferencias_declarado_en: inf_decl,
            tokens_total: tok_total,
            tokens_declarado_en: tok_decl,
            fuentes,
        });
    }
    let hay_not_run = declared.iter().any(|d| d.is_not_run());
    let veredicto = if measured.len() < 2 {
        Verdict::SinSuficiencia
    } else if primer_divergente.is_some() {
        Verdict::Divergente
    } else if hay_not_run {
        Verdict::CoincidenConNotRun
    } else {
        Verdict::Coinciden
    };
    Ok(DifferentialReport {
        recorrido: recorrido.to_string(),
        veredicto,
        primer_divergente,
        pasos,
        vias,
        atribuciones,
    })
}

/// Adaptador de la vía observación sobre el `Tracker` de
/// PipelineK (BEG-016): el resultado sale del `RunFinished`
/// propio (nunca del código del lector); sin terminal propio
/// —lector caído o interrumpido— no hay evidencia acreditada.
/// La revisión declarada es la `sequence` terminal.
pub fn from_pipelinek_tracker(tracker: &Tracker) -> (OutcomeKind, Option<String>) {
    match tracker.terminal() {
        Some(t) => {
            let outcome = if t.outcome.is_success() {
                OutcomeKind::Success
            } else {
                OutcomeKind::Failure
            };
            (outcome, Some(t.sequence.to_string()))
        }
        None => (OutcomeKind::NoEvidence, None),
    }
}

/// Adaptador de la vía agente sobre un elemento de cápsula
/// (BEG-124): observado o verificado acredita el paso; una
/// hipótesis deducida o un desconocido declarado (`absent`) no
/// acreditan nada — quedan `sin evidencia`, nunca éxito por la
/// etiqueta de otro nivel.
pub fn from_capsule_item(item: Option<&CapsuleItem>) -> OutcomeKind {
    match item {
        Some(item) => match item.level {
            Some(ObservationLevel::Observed) | Some(ObservationLevel::Verified) => {
                OutcomeKind::Success
            }
            _ => OutcomeKind::NoEvidence,
        },
        None => OutcomeKind::NoEvidence,
    }
}

/// Adaptador de las vías con motor Reflex (BEG-126): el paso
/// «emite» se acredita solo si el candidato se emitió, en vivo
/// o en replay (el mismo `Engine` en ambos casos, BEG-114).
pub fn from_reflex_emitted(emitted: bool) -> OutcomeKind {
    if emitted {
        OutcomeKind::Success
    } else {
        OutcomeKind::NoEvidence
    }
}

/// Adaptador de la vía observación sobre una resolución de
/// NextDraw (BEG-017): `Resolved` acredita con su revisión;
/// una referencia caducada o ajena es fallo demostrado (la
/// revisión vista viaja cuando existe); sin puente o sin
/// contenedor no hay evidencia que acreditar. Este adaptador
/// no afirma que el puente real estuviera presente: la fuente
/// del intento (`real`/`doble_etiquetado`) lo declara quien
/// ejecutó la lectura.
pub fn from_nextdraw_resolution(resolution: &Resolution) -> (OutcomeKind, Option<String>) {
    match resolution {
        Resolution::Resolved { revision, .. } => (OutcomeKind::Success, Some(revision.clone())),
        Resolution::StaleReference { seen_revision, .. } => {
            (OutcomeKind::Failure, Some(seen_revision.clone()))
        }
        Resolution::ForeignDiscarded { .. }
        | Resolution::InconsistentLink { .. }
        | Resolution::ReadFailed { .. } => (OutcomeKind::Failure, None),
        Resolution::UnknownContainer { .. }
        | Resolution::NoBoundText { .. }
        | Resolution::NoBridge { .. } => (OutcomeKind::NoEvidence, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capsule::{build as capsule_build, CapsuleInputs};
    use crate::health::{Facet, HealthExplanation};
    use crate::ontology::BasisRef;
    use crate::pipelinek::{parse_event_line, Tracker};
    use crate::process::{ObservedIdentity, ProcessIdentity};
    use crate::reflex::{builtin_rules, replay, Engine, ReflexEvent, ReplayStep, Rule, Value};
    use crate::situation::{
        ApplyOutcome, EntityEvent, EntityId, EntityKind, Situation, SituationEvent, SourceId,
        SubjectKey,
    };
    use std::collections::BTreeMap;
    use std::time::Instant;

    fn identity(app: &str, window: &str, pid: u32, generation: u64) -> ObservedIdentity {
        ObservedIdentity::new(
            Some(app.to_string()),
            Some(window.to_string()),
            ProcessIdentity {
                pid,
                start_ticks: Some(generation),
                scope: Some("/user.slice".to_string()),
                uid: Some(1000),
                cwd: None,
                exe: None,
            },
        )
    }

    fn present_facet(producer: &'static str, basis_id: &'static str) -> Facet {
        Facet {
            producer,
            absent_reason: None,
            basis: BasisRef::source(basis_id),
            fields: "\"pid\":4242".to_string(),
        }
    }

    fn absent_facet(producer: &'static str, reason: &'static str) -> Facet {
        Facet {
            producer,
            absent_reason: Some(reason),
            basis: BasisRef::absent(reason),
            fields: String::new(),
        }
    }

    /// Recorrido de diagnóstico sobre el fixture real de un run
    /// PipelineK fallido: observación directa (Tracker, BEG-016)
    /// frente a agente vía cápsula (BEG-124), con modelo y lector
    /// declarados NOT_RUN. Las dos vías reales coinciden en que
    /// hay terminal propio y en que el resultado no es success;
    /// divergen en `resultado_success` (la cápsula no lleva el
    /// outcome: desconocido declarado) y la cápsula no intenta
    /// el paso fallido (sin consola en la situación).
    #[test]
    fn pipelinek_diagnostico_dos_vias_reales_con_divergencia_y_cobertura() {
        let fixture = include_str!("../tests/fixtures/pipelinek-fail.jsonl");
        let lines: Vec<&str> = fixture.lines().collect();
        let run_id = parse_event_line(lines[0])
            .and_then(|e| e.run_id)
            .expect("runId en el fixture");
        let mut tracker = Tracker::new(run_id.clone());
        for line in &lines {
            let _ = tracker.feed_line(line);
        }
        tracker.finish_reader(Some(0));
        let terminal = tracker.terminal().expect("RunFinished propio");
        assert!(!terminal.outcome.is_success());
        let (outcome_p2, revision_p2) = from_pipelinek_tracker(&tracker);
        let failed = tracker.failed_step().expect("paso fallido");
        let failed_op = failed.operation_id(&run_id).expect("opId del paso fallido");
        // La cápsula del agente se alimenta de los mismos hechos
        // que el Tracker acredita: terminal propio observado; el
        // outcome success no viaja en la situación de la cápsula.
        let subject = identity("pipelinek-host", "win-1", 4242, 777);
        let mut situation = Situation::new();
        let feed = SourceId::new("pipelinek-feed").unwrap();
        assert!(matches!(
            situation.declare_source(feed.clone()),
            ApplyOutcome::Applied { .. }
        ));
        assert!(matches!(
            situation.apply(SituationEvent::Entity(EntityEvent {
                source: feed,
                seq: 1,
                subject: subject.clone(),
                kind: EntityKind::new("pipelinek.run").unwrap(),
                id: EntityId::new("terminal").unwrap(),
                revision: terminal.sequence,
                level: ObservationLevel::Observed,
                basis: BasisRef::source("situation.feed"),
            })),
            ApplyOutcome::Applied { .. }
        ));
        let health = HealthExplanation {
            identity: subject,
            facet_process: present_facet("process", "health.process_psi"),
            facet_queue: absent_facet("pressure", "sin_productor"),
            facet_traces: present_facet("traces", "health.trace_spans"),
            facet_obi: absent_facet("obi", "not_configured"),
            attributed_errors: vec![],
            unattributed_errors: vec![],
            errors_truncated: 0,
            identity_unverifiable: None,
            situation: situation.snapshot(),
            attention: None,
        };
        let capsule = capsule_build(CapsuleInputs {
            health: &health,
            session_instance: "sess-beg138",
            raw_context_bytes: health.to_json().len(),
            approved_evidence: None,
        });
        let item_terminal = capsule
            .items
            .iter()
            .find(|i| i.kind == "entity" && i.summary.contains("\"entity_id\":\"terminal\""))
            .expect("elemento terminal en la cápsula");
        let steps = vec![
            JourneyStep::new("terminal_propio", "pipelinek.run.finished"),
            JourneyStep::new("resultado_success", "pipelinek.run.outcome"),
            JourneyStep::new("paso_fallido", "pipelinek.step.failed"),
        ];
        let cursor = tracker.events_cursor();
        let mut attempts: Vec<RouteAttempt> = vec![
            RouteAttempt::new(
                ViaKind::Observacion,
                "terminal_propio",
                OutcomeKind::Success,
                &format!(
                    "tracker RunFinished seq={} outcome_raw={} reader_exit=0",
                    terminal.sequence, terminal.outcome_raw
                ),
                FuenteKind::Real,
            )
            .with_revision(&terminal.sequence.to_string())
            .with_consumo(cursor),
            RouteAttempt::new(
                ViaKind::Observacion,
                "resultado_success",
                outcome_p2,
                "tracker outcome terminal != success (el lector salio 0 y no decide)",
                FuenteKind::Real,
            )
            .with_revision(revision_p2.as_deref().unwrap_or("?")),
            RouteAttempt::new(
                ViaKind::Observacion,
                "paso_fallido",
                OutcomeKind::Success,
                &format!("tracker StepFailed opId={failed_op}"),
                FuenteKind::Real,
            ),
            RouteAttempt::new(
                ViaKind::AgenteCapsula,
                "terminal_propio",
                from_capsule_item(Some(item_terminal)),
                &format!(
                    "capsule ref={} level=observed summary_bytes={}",
                    item_terminal.reference,
                    item_terminal.summary.len()
                ),
                FuenteKind::Real,
            )
            .with_revision(&terminal.sequence.to_string())
            .with_tokens(item_terminal.summary.len() as u64),
            RouteAttempt::new(
                ViaKind::AgenteCapsula,
                "resultado_success",
                from_capsule_item(None),
                "capsule sin elemento outcome_success: desconocido declarado, no exito",
                FuenteKind::Real,
            ),
        ];
        let declared = vec![
            DeclaredVia::measured(ViaKind::Observacion),
            DeclaredVia::measured(ViaKind::AgenteCapsula),
            DeclaredVia::not_run(ViaKind::Modelo, "sin_proveedor_de_modelo_real_configurado"),
            DeclaredVia::not_run(
                ViaKind::LectorPantalla,
                "sin_lector_de_pantalla_real_en_esta_maquina",
            ),
        ];
        let report = run("pipelinek-diagnostico-fail", &steps, &declared, &attempts)
            .expect("diferencial válido");
        eprintln!("RUN1 {}", report.to_json());
        assert_eq!(report.veredicto, Verdict::Divergente);
        assert_eq!(
            report.primer_divergente.as_deref(),
            Some("resultado_success")
        );
        assert!(!report.step("terminal_propio").unwrap().divergente);
        let paso2 = report.step("resultado_success").unwrap();
        assert!(paso2.divergente);
        assert_eq!(
            paso2.result_for(ViaKind::Observacion).unwrap().resultado,
            OutcomeKind::Failure
        );
        assert_eq!(
            paso2.result_for(ViaKind::AgenteCapsula).unwrap().resultado,
            OutcomeKind::NoEvidence
        );
        assert!(report
            .step("paso_fallido")
            .unwrap()
            .result_for(ViaKind::AgenteCapsula)
            .is_none());
        let obs = report.via(ViaKind::Observacion).unwrap();
        assert_eq!(obs.estado, ViaState::Medida);
        assert_eq!(obs.exitosos, 2);
        assert_eq!(obs.consumo_total, None);
        assert_eq!(obs.consumo_declarado_en, 1);
        assert_eq!(obs.latencia_ms_total, None);
        let agente = report.via(ViaKind::AgenteCapsula).unwrap();
        assert_eq!(agente.cobertura_permille, Some(666));
        assert_eq!(agente.tokens_total, None);
        assert_eq!(agente.tokens_declarado_en, 1);
        let modelo = report.via(ViaKind::Modelo).unwrap();
        assert_eq!(modelo.estado, ViaState::NotRun);
        assert_eq!(modelo.cobertura_permille, None);
        assert_eq!(
            modelo.motivo_not_run,
            Some("sin_proveedor_de_modelo_real_configurado")
        );
        assert!(report
            .atribuciones
            .iter()
            .any(|a| a.tipo == AttributionKind::Canal && a.paso_id == "resultado_success"));
        assert!(report
            .atribuciones
            .iter()
            .any(|a| a.tipo == AttributionKind::Cobertura
                && a.paso_id == "paso_fallido"
                && a.via == Some(ViaKind::AgenteCapsula)));
        let json = report.to_json();
        assert!(
            json.contains("\"sin_comparacion_equivalente\":[\"skydive\"]"),
            "{json}"
        );
        assert!(json.contains("\"not_run_es_pass\":false"), "{json}");
        assert!(json.contains("\"estado\":\"not_run\""), "{json}");
        let _ = &mut attempts;
    }

    fn reflex_subject() -> SubjectKey {
        SubjectKey {
            app_name: "app".to_string(),
            window_id: "w1".to_string(),
            pid: 7,
            generation: 1,
        }
    }

    fn reflex_feed() -> SourceId {
        SourceId::new("feed").expect("fuente")
    }

    fn reflex_ev(seq: u64, at_ms: u64, kind: &str, operation: &str) -> ReflexEvent {
        ReflexEvent {
            source: reflex_feed(),
            seq,
            at_ms,
            kind: kind.to_string(),
            subject: reflex_subject(),
            fields: BTreeMap::from([("operation".to_string(), Value::Str(operation.to_string()))]),
        }
    }

    fn variant_window_5000() -> Rule {
        let mut rule = builtin_rules()[0].clone();
        rule.window_ms = Some(5_000);
        rule
    }

    fn script_to(advance_ms: u64) -> Vec<ReplayStep> {
        vec![
            ReplayStep::DeclareSource(reflex_feed()),
            ReplayStep::Event(reflex_ev(1, 0, "operation.started", "op1")),
            ReplayStep::AdvanceTo(advance_ms),
        ]
    }

    /// Discriminante de BEG-137 como diferencial: el mismo
    /// recorrido (disparo de op1 y avance sin completar) por la
    /// vía observación en vivo con la variante de ventana 5000
    /// y por la vía reglas en replay con la plantilla de 2000.
    /// Divergen desde el primer paso; la diferencia es de
    /// revisión de regla (ventana declarada en la evidencia de
    /// cada intento), no de canal de transporte.
    #[test]
    fn reflex_discriminante_diverge_desde_el_primer_paso() {
        // Control del discriminante: con la variante, el replay
        // a 4500 no emite (con la plantilla emite un falso positivo).
        let control =
            replay(vec![variant_window_5000()], &script_to(4_500)).expect("replay variante");
        assert!(control.candidates.is_empty());
        let template = replay(builtin_rules(), &script_to(4_500)).expect("replay plantilla");
        assert!(template
            .candidates
            .iter()
            .any(|c| c.emit_kind == "operation_timeout"));
        // Vía observación: Engine en vivo con la variante.
        let inicio_obs = Instant::now();
        let mut engine = Engine::new(vec![variant_window_5000()]).expect("engine variante");
        engine.declare_source(reflex_feed());
        let _ = engine
            .on_event(reflex_ev(1, 0, "operation.started", "op1"))
            .expect("disparo en vivo");
        let emite_2000 = !engine.advance_to(2_000).expect("avance 2000").is_empty();
        let emite_4500 = !engine.advance_to(4_500).expect("avance 4500").is_empty();
        let lat_obs = inicio_obs.elapsed().as_millis() as u64;
        // Vía reglas: replay de producción con la plantilla.
        let inicio_reg = Instant::now();
        let out_2000 = replay(builtin_rules(), &script_to(2_000)).expect("replay 2000");
        let out_4500 = replay(builtin_rules(), &script_to(4_500)).expect("replay 4500");
        let lat_reg = inicio_reg.elapsed().as_millis() as u64;
        let reg_emite_2000 = out_2000
            .candidates
            .iter()
            .any(|c| c.emit_kind == "operation_timeout");
        let reg_emite_4500 = out_4500
            .candidates
            .iter()
            .any(|c| c.emit_kind == "operation_timeout");
        assert!(!emite_2000 && !emite_4500 && reg_emite_2000 && reg_emite_4500);
        let steps = vec![
            JourneyStep::new("emite_a_2000", "reflex.operation_timeout"),
            JourneyStep::new("emite_a_4500", "reflex.operation_timeout"),
        ];
        let declared = vec![
            DeclaredVia::measured(ViaKind::Observacion),
            DeclaredVia::measured(ViaKind::Reglas),
        ];
        let attempts = vec![
            RouteAttempt::new(
                ViaKind::Observacion,
                "emite_a_2000",
                from_reflex_emitted(emite_2000),
                "engine en vivo variante ventana=5000ms avance=2000 sin emision (latencia pared)",
                FuenteKind::Real,
            )
            .with_latencia_ms(lat_obs)
            .with_consumo(1),
            RouteAttempt::new(
                ViaKind::Observacion,
                "emite_a_4500",
                from_reflex_emitted(emite_4500),
                "engine en vivo variante ventana=5000ms avance=4500 sin emision (latencia pared)",
                FuenteKind::Real,
            )
            .with_latencia_ms(lat_obs)
            .with_consumo(1),
            RouteAttempt::new(
                ViaKind::Reglas,
                "emite_a_2000",
                from_reflex_emitted(reg_emite_2000),
                "replay plantilla ventana=2000ms emite a los 2000 (latencia pared)",
                FuenteKind::Real,
            )
            .with_latencia_ms(lat_reg)
            .with_consumo(3),
            RouteAttempt::new(
                ViaKind::Reglas,
                "emite_a_4500",
                from_reflex_emitted(reg_emite_4500),
                "replay plantilla ventana=2000ms emite antes de completar a 4500 (latencia pared)",
                FuenteKind::Real,
            )
            .with_latencia_ms(lat_reg)
            .with_consumo(3),
        ];
        let report = run("reflex-timeout-discriminante", &steps, &declared, &attempts)
            .expect("diferencial válido");
        eprintln!("RUN2 {}", report.to_json());
        assert_eq!(report.veredicto, Verdict::Divergente);
        assert_eq!(report.primer_divergente.as_deref(), Some("emite_a_2000"));
        assert!(report.step("emite_a_4500").unwrap().divergente);
        assert!(report
            .atribuciones
            .iter()
            .any(|a| a.tipo == AttributionKind::Canal && a.paso_id == "emite_a_2000"));
        let obs = report.via(ViaKind::Observacion).unwrap();
        assert_eq!(obs.consumo_total, Some(2));
        assert!(obs.latencia_ms_total.is_some());
        let reglas = report.via(ViaKind::Reglas).unwrap();
        assert_eq!(reglas.consumo_total, Some(6));
        assert_eq!(reglas.exitosos, 2);
        assert_eq!(obs.inferencias_total, None);
        assert_eq!(obs.tokens_total, None);
    }

    #[test]
    fn adaptadores_nextdraw_mapean_resolucion_y_revision() {
        let resolved = Resolution::Resolved {
            container_id: "c1".to_string(),
            text_id: "t1".to_string(),
            text: "hola".to_string(),
            text_truncated: false,
            via: "boundText",
            instance: "i1".to_string(),
            document: "d1".to_string(),
            source: "s1".to_string(),
            revision: "7".to_string(),
            view: "100".to_string(),
            reads: 2,
            dropped_fields: vec![],
        };
        assert_eq!(
            from_nextdraw_resolution(&resolved),
            (OutcomeKind::Success, Some("7".to_string()))
        );
        let stale = Resolution::StaleReference {
            container_id: "c1".to_string(),
            expected_revision: "7".to_string(),
            seen_revision: "9".to_string(),
            reads: 1,
        };
        assert_eq!(
            from_nextdraw_resolution(&stale),
            (OutcomeKind::Failure, Some("9".to_string()))
        );
        let no_bridge = Resolution::NoBridge {
            missing: "getElement".to_string(),
            bridge_state: "absent",
        };
        assert_eq!(
            from_nextdraw_resolution(&no_bridge),
            (OutcomeKind::NoEvidence, None)
        );
        let foreign = Resolution::ForeignDiscarded {
            container_id: "c1".to_string(),
            expected_instance: "i1".to_string(),
            expected_document: "d1".to_string(),
            expected_source: "s1".to_string(),
            seen_instance: "i2".to_string(),
            seen_document: "d1".to_string(),
            seen_source: "s1".to_string(),
            reads: 1,
        };
        assert_eq!(
            from_nextdraw_resolution(&foreign),
            (OutcomeKind::Failure, None)
        );
    }

    #[test]
    fn suficiencia_not_run_y_doble_etiquetado() {
        let steps = vec![JourneyStep::new("s1", "op")];
        // Una sola vía medida: sin suficiencia, jamás coincidencia.
        let declared1 = vec![
            DeclaredVia::measured(ViaKind::Observacion),
            DeclaredVia::not_run(ViaKind::LectorPantalla, "sin_lector_real"),
        ];
        let attempts1 = vec![RouteAttempt::new(
            ViaKind::Observacion,
            "s1",
            OutcomeKind::Success,
            "evidencia directa",
            FuenteKind::Real,
        )];
        let report1 = run("mini", &steps, &declared1, &attempts1).expect("válido");
        assert_eq!(report1.veredicto, Verdict::SinSuficiencia);
        // Un intento sobre la vía NOT_RUN es error, no PASS.
        let mut attempts_fake = attempts1.clone();
        attempts_fake.push(RouteAttempt::new(
            ViaKind::LectorPantalla,
            "s1",
            OutcomeKind::Success,
            "lector fingido",
            FuenteKind::DobleEtiquetado,
        ));
        assert_eq!(
            run("mini", &steps, &declared1, &attempts_fake),
            Err(DiffError::IntentoEnViaNotRun)
        );
        // Dos vías que coinciden con una NOT_RUN declarada:
        // coinciden_con_not_run, y el doble viaja etiquetado.
        let declared2 = vec![
            DeclaredVia::measured(ViaKind::Observacion),
            DeclaredVia::measured(ViaKind::Modelo),
            DeclaredVia::not_run(ViaKind::LectorPantalla, "sin_lector_real"),
        ];
        let attempts2 = vec![
            RouteAttempt::new(
                ViaKind::Observacion,
                "s1",
                OutcomeKind::Success,
                "obs real",
                FuenteKind::Real,
            ),
            RouteAttempt::new(
                ViaKind::Modelo,
                "s1",
                OutcomeKind::Success,
                "doble de modelo etiquetado, no modelo medido",
                FuenteKind::DobleEtiquetado,
            )
            .with_inferencias(1),
        ];
        let report2 = run("mini", &steps, &declared2, &attempts2).expect("válido");
        assert_eq!(report2.veredicto, Verdict::CoincidenConNotRun);
        let modelo = report2.via(ViaKind::Modelo).unwrap();
        assert_eq!(modelo.fuentes, vec![FuenteKind::DobleEtiquetado]);
        assert_eq!(modelo.inferencias_total, Some(1));
        assert!(report2
            .to_json()
            .contains("\"fuente\":\"doble_etiquetado\""));
    }

    #[test]
    fn revision_distinta_diverge_y_se_atribuye() {
        let steps = vec![JourneyStep::with_revision("s1", "nextdraw.resolve", "7")];
        let declared = vec![
            DeclaredVia::measured(ViaKind::Observacion),
            DeclaredVia::measured(ViaKind::Reglas),
        ];
        let attempts = vec![
            RouteAttempt::new(
                ViaKind::Observacion,
                "s1",
                OutcomeKind::Success,
                "resolved revision 7",
                FuenteKind::DobleEtiquetado,
            )
            .with_revision("7"),
            RouteAttempt::new(
                ViaKind::Reglas,
                "s1",
                OutcomeKind::Success,
                "stale revision 9",
                FuenteKind::Real,
            )
            .with_revision("9"),
        ];
        let report = run("nextdraw-revision", &steps, &declared, &attempts).expect("válido");
        assert_eq!(report.veredicto, Verdict::Divergente);
        assert_eq!(report.primer_divergente.as_deref(), Some("s1"));
        assert!(report
            .atribuciones
            .iter()
            .any(|a| a.tipo == AttributionKind::Revision && a.via == Some(ViaKind::Reglas)));
    }

    #[test]
    fn contrato_cierra_errores_sin_descarte_silencioso() {
        let steps = vec![JourneyStep::new("s1", "op")];
        let declared = vec![DeclaredVia::measured(ViaKind::Observacion)];
        let good = vec![RouteAttempt::new(
            ViaKind::Observacion,
            "s1",
            OutcomeKind::Success,
            "ev",
            FuenteKind::Real,
        )];
        assert_eq!(run("x", &[], &declared, &good), Err(DiffError::EmptySteps));
        let dup_steps = vec![JourneyStep::new("s1", "op"), JourneyStep::new("s1", "op")];
        assert_eq!(
            run("x", &dup_steps, &declared, &good),
            Err(DiffError::StepDuplicado)
        );
        let unknown = vec![RouteAttempt::new(
            ViaKind::Observacion,
            "nope",
            OutcomeKind::Success,
            "ev",
            FuenteKind::Real,
        )];
        assert_eq!(
            run("x", &steps, &declared, &unknown),
            Err(DiffError::PasoDesconocido)
        );
        let undeclared = vec![RouteAttempt::new(
            ViaKind::Modelo,
            "s1",
            OutcomeKind::Success,
            "ev",
            FuenteKind::Real,
        )];
        assert_eq!(
            run("x", &steps, &declared, &undeclared),
            Err(DiffError::ViaNoDeclarada)
        );
        assert_eq!(
            run("x", &steps, &declared, &[]),
            Err(DiffError::ViaDeclaradaSinEjecucion)
        );
        let mut dup = good.clone();
        dup.push(good[0].clone());
        assert_eq!(
            run("x", &steps, &declared, &dup),
            Err(DiffError::IntentoDuplicado)
        );
    }

    #[test]
    fn module_surface_has_no_network_or_external_processes() {
        // Demostrable por diseño: el fuente no contiene
        // invocaciones de red ni de procesos externos (los
        // fragmentos de aguja se parten para no casar consigo
        // mismos).
        let src = include_str!("differential.rs");
        for needle in [
            ["std::process::", "Command"].concat(),
            ["Tcp", "Stream"].concat(),
            ["Udp", "Socket"].concat(),
        ] {
            assert!(
                !src.contains(&needle),
                "superficie inesperada en differential: {needle}"
            );
        }
    }
}
