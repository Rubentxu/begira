//! Recorrido cognitivo completo (BEG-152, capstone): componer
//! los módulos ya entregados —situación incremental (BEG-121),
//! sesión continua Reflex (BEG-126/BEG-145), proyección
//! semántica de cápsula (BEG-141), decisión acotada en el
//! tiempo (BEG-140), escalado parcial de incertidumbres
//! (BEG-139), recorrido diferencial (BEG-138), aprendizaje de
//! desacuerdos (BEG-151) y regresiones mínimas (BEG-136)— en
//! el recorrido vertical de la propuesta 8.6: la persona
//! inicia una exportación en NextDraw, Begira observa la
//! interacción, el proceso y las trazas (en este arnés, como
//! observaciones vivas ya alimentadas por el llamante),
//! Reflex detecta la espera anómala, System One clasifica la
//! situación, System 2 recibe **solo** las incertidumbres
//! obligatorias pendientes, se presenta una explicación
//! respaldada únicamente por la evidencia recogida y el
//! hallazgo se transforma en una regresión reproducible por
//! replay (BEG-114). Este módulo no es un motor nuevo: cada
//! etapa delega en el productor existente y no cambia su
//! semántica; aquí solo se encadenan, se atribuye la evidencia
//! por paso y vía y se declara lo no ejercitado.
//!
//! Contrato público (única entrada: [`run_capstone`]):
//! - Entrada ([`CapstoneInput`]): el recorrido y la operación,
//!   las observaciones vivas ya construidas (par situación +
//!   Reflex coherente, BEG-145), el instante de avance que
//!   vence la ventana, la cápsula ya construida (BEG-124) en
//!   la misma revisión que el lote, el caso clasificado
//!   (BEG-139) con su lote, el proveedor System One para la
//!   vía acotada ([`crate::decision::evaluate_bounded`], con
//!   su presupuesto), el agente System 2 opcional, la
//!   autorización de ampliación de la sesión para proyectar
//!   (BEG-141) y la fuente declarada de cada doble
//!   (`real`/`doble_etiquetado`: quien alimenta declara y este
//!   módulo propaga, nunca asciende un doble a real).
//! - Qué ejecuta, en orden: sesión continua con las reglas
//!   incorporadas (situación primero, motor después, solo lo
//!   aplicado); si ningún candidato `operation_timeout`
//!   correlacionado con la operación sale al vencer la
//!   ventana, el recorrido **falla cerrado** (`sin_deteccion`)
//!   en vez de fabricar una explicación. El replay derivado
//!   de las mismas observaciones se pliega con el mismo motor
//!   (BEG-114) y ha de reproducir el candidato: sin esa
//!   reproducción no hay regresión que conservar. System One
//!   se evalúa una vez por la vía acotada; la ruta y las
//!   pendientes son las de BEG-139 (`route` +
//!   `pending_mandatory_questions`); el escalado usa el ledger
//!   (`maybe_escalate`), que recibe por construcción solo el
//!   subconjunto pendiente. La proyección se pide al
//!   productor (BEG-141) por pregunta pendiente: con la
//!   autorización de la sesión amplía, sin ella viaja solo la
//!   referencia con su motivo cerrado, y ambas cosas quedan
//!   declaradas en la explicación.
//! - Explicación ([`Explanation`]): sus afirmaciones se
//!   construyen como plantillas **solo** desde artefactos ya
//!   producidos (candidato Reflex con sus referencias y su
//!   revisión de situación, candidatos aplicados de System
//!   One/System 2 con proveedor y valor, subconjunto escalado
//!   y bytes de contexto, banderas de proyección, huella de
//!   la regresión, veredicto diferencial); jamás afirma el
//!   puente, Jev, el agente, el frame o el lector reales. Lo
//!   no ejercitado de verdad no se afirma ni se omite: va en
//!   `no_afirmado` desde las capacidades NOT_RUN y el JSON
//!   declara `not_run_es_pass:false`, `verified:false` y
//!   `permission:false` (todo candidato sigue siendo
//!   `deduced`, BEG-127/BEG-151).
//! - Regresión (AC3): el desacuerdo Reflex/System One queda
//!   registrado sin verificar con una hipótesis deducida
//!   (BEG-151) y solo se verifica al reproducir el hallazgo:
//!   `verify_with_regression` minimiza los pasos de replay
//!   (BEG-136) bajo el predicado de producción y conserva la
//!   secuencia mínima en el informe. Que el fallo y la
//!   corrección son reales lo demuestra el replay plegado de
//!   nuevo —la secuencia mínima emite con la regla incorporada
//!   y deja de emitir si la regla muta su ventana o si la
//!   operación completa dentro de la ventana—; no hay
//!   veredicto guardado en ninguna parte.
//! - Capacidades ([`Capability`]): cada capacidad real no
//!   ejercida en este entorno queda `NOT_RUN` por vía con su
//!   motivo cerrado y su comprobación declarada, nunca
//!   fingida: puente NextDraw/WebMCP real (Chrome no lo
//!   expone), Jev real (sin endpoint ni credenciales,
//!   BEG-142), frame Wayland real (sin gesto humano,
//!   BEG-146) y lector de pantalla real (sin pasada humana;
//!   es BEG-062, intransferible). Los dobles ejercitados
//!   (transcripción de la interacción, proveedor System One
//!   declarado doble, agente `system2-acp-double`) viajan
//!   etiquetados `doble_etiquetado`, también en las fuentes
//!   del diferencial (BEG-138).
//!
//! Límites declarados: este módulo no captura nada (las
//! observaciones y la cápsula las construye el llamante con
//! los productores existentes), no abre red ni procesos, no
//! concede turno alguno y no resuelve desacuerdos por
//! mayoría: registra el contraste Reflex/System One y lo
//! verifica contra la evidencia del propio recorrido. El
//! recorrido exige un candidato aplicado de System One o de
//! System 2 para formar el contraste; sin ninguno, falla
//! declarado (`sin_contraste`) en vez de inventarlo. La
//! latencia del replay en el diferencial es la pared medida
//! en este proceso por el arnés (ms, truncada); el coste fino
//! por seam de la sesión (ns) viaja aparte en el informe.

#![allow(dead_code)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::capsule::{Capsule, SessionExpansionAuthorization};
use crate::decision::{evaluate_bounded, DecisionProvider, EvaluationReport};
use crate::differential::{
    run as differential_run, DeclaredVia, DifferentialReport, FuenteKind, JourneyStep,
    RouteAttempt, ViaKind,
};
use crate::disagreement::{
    Conclusion, DisagreementError, DisagreementRecord, DisagreementRegister, LessonKind,
    VerifiedOutcome,
};
use crate::evidence::json_string;
use crate::ontology::BasisRef;
use crate::reflex::{
    builtin_rules, replay, ContinuousSession, LiveObservation, ReflexCounters, ReplayStep,
    SessionCost, SessionCounters, Value,
};
use crate::system2::{
    pending_mandatory_questions, route, EscalationCase, EscalationLedger, EscalationOutcome, Route,
    System2Agent, DOUBLE_PROVIDER_ID,
};
use crate::uat::OutcomeKind;

/// Esquema propio del informe del recorrido. Sin literal de
/// tarea en el payload, como el sobre de observación (BEG-113).
pub const JOURNEY_SCHEMA: &str = "begira-cognitive-journey";
/// Versión del esquema emitido aquí.
pub const JOURNEY_SCHEMA_VERSION: u32 = 1;
/// Motivo cerrado: el puente real no se ejercitó en este entorno.
pub const PUENTE_REAL_NOT_RUN: &str = "puente NextDraw/WebMCP real no ejercitado: Chrome no lo expone en este entorno; solo transcripcion doble etiquetada";
/// Motivo cerrado: Jev real sin endpoint ni credenciales.
pub const JEV_REAL_NOT_RUN: &str = "Jev real no ejercitado: sin endpoint ni credenciales en este entorno (BEG-142); System One ejercido es el proveedor declarado por el llamante";
/// Motivo cerrado: el frame real exige gesto humano.
pub const FRAME_WAYLAND_NOT_RUN: &str =
    "frame Wayland real no ejercitado: sin gesto humano en este entorno (BEG-146)";
/// Motivo cerrado: el lector real exige pasada humana.
pub const LECTOR_REAL_NOT_RUN: &str = "lector de pantalla real no ejercitado: sin pasada humana en este entorno (BEG-062 intransferible)";

/// Por qué el recorrido no pudo completarse: cada fallo nombra
/// su etapa; nada se degrada en silencio a una explicación.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JourneyError {
    /// Entrada inválida declarada por un productor (lote, caso,
    /// cápsula en otra revisión, sesión, ledger).
    Invalida(&'static str),
    /// Una observación viva fue rechazada por la sesión.
    Ingesta(&'static str),
    /// Ningún `operation_timeout` correlacionado al vencer.
    SinDeteccion,
    /// El replay derivado no reproduce el candidato en vivo.
    ReplayNoReproduce,
    /// Sin candidato de System One/System 2 para el contraste.
    SinContraste,
    /// El diferencial rechazó la composición.
    Diferencial(&'static str),
    /// El registro de desacuerdos rechazó el contraste o la
    /// regresión no reprodujo.
    Desacuerdo(DisagreementError),
}

impl JourneyError {
    pub fn as_str(self) -> &'static str {
        match self {
            JourneyError::Invalida(code) => code,
            JourneyError::Ingesta(code) => code,
            JourneyError::SinDeteccion => "sin_deteccion",
            JourneyError::ReplayNoReproduce => "replay_no_reproduce",
            JourneyError::SinContraste => "sin_contraste",
            JourneyError::Diferencial(code) => code,
            JourneyError::Desacuerdo(error) => error.as_str(),
        }
    }
}

/// Estado acreditado de una capacidad en este recorrido:
/// ejercitada de verdad, ejercitada por un doble etiquetado
/// o no ejercitada (`NOT_RUN` declarado, jamás un PASS).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapabilityEstado {
    /// El productor real corrió en este proceso.
    Medido,
    /// Corrió un doble y así se declara (nunca como real).
    DobleEtiquetado,
    /// No se ejercitó de verdad en este entorno.
    NotRun,
}

impl CapabilityEstado {
    pub fn as_str(self) -> &'static str {
        match self {
            CapabilityEstado::Medido => "medido",
            CapabilityEstado::DobleEtiquetado => "doble_etiquetado",
            CapabilityEstado::NotRun => "not_run",
        }
    }

    fn from_fuente(fuente: FuenteKind) -> Self {
        match fuente {
            FuenteKind::Real => CapabilityEstado::Medido,
            FuenteKind::DobleEtiquetado => CapabilityEstado::DobleEtiquetado,
        }
    }
}

/// Una capacidad del recorrido con su vía, su estado y su
/// comprobación: lo medido cita la evidencia que lo acredita
/// y lo `NOT_RUN` cita el motivo cerrado y qué se comprobó
/// (o qué falta comprobar) para no ejercerlo de verdad.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capability {
    pub capacidad: &'static str,
    pub via: &'static str,
    pub estado: CapabilityEstado,
    pub motivo_not_run: Option<&'static str>,
    pub comprobacion: String,
}

impl Capability {
    fn to_json(&self) -> String {
        let motivo = match self.motivo_not_run {
            Some(motivo) => json_string(motivo),
            None => "null".to_string(),
        };
        format!(
            "{{\"capacidad\":{},\"via\":{},\"estado\":{},\"motivo_not_run\":{},\"comprobacion\":{}}}",
            json_string(self.capacidad),
            json_string(self.via),
            json_string(self.estado.as_str()),
            motivo,
            json_string(&self.comprobacion),
        )
    }
}

/// Proyección semántica pedida para una pregunta pendiente
/// (BEG-141): si amplió o la referencia viajó opaca y por qué.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectionDecl {
    pub question_id: String,
    pub reference: String,
    pub expanded: bool,
    pub expand_denied_reason: Option<&'static str>,
}

impl ProjectionDecl {
    fn to_json(&self) -> String {
        let reason = match self.expand_denied_reason {
            Some(reason) => json_string(reason),
            None => "null".to_string(),
        };
        format!(
            "{{\"pregunta\":{},\"referencia\":{},\"expanded\":{},\"expand_denied_reason\":{}}}",
            json_string(&self.question_id),
            json_string(&self.reference),
            self.expanded,
            reason,
        )
    }
}

/// Explicación final del recorrido: solo afirmaciones
/// construidas desde la evidencia recogida, más el inventario
/// explícito de lo no afirmado. Sin verificación ni permiso:
/// todo lo afirmado es observado del feed o deducido.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Explanation {
    pub afirmaciones: Vec<String>,
    pub no_afirmado: Vec<String>,
    /// Preguntas obligatorias pendientes escaladas (el alcance
    /// exacto que System 2 recibió; vacío si no hubo escalado).
    pub escaladas: Vec<String>,
}

impl Explanation {
    pub fn to_json(&self) -> String {
        let afirmaciones: Vec<String> = self.afirmaciones.iter().map(|a| json_string(a)).collect();
        let no_afirmado: Vec<String> = self.no_afirmado.iter().map(|a| json_string(a)).collect();
        let escaladas: Vec<String> = self.escaladas.iter().map(|q| json_string(q)).collect();
        format!(
            "{{\"afirmaciones\":[{}],\"no_afirmado\":[{}],\"escaladas\":[{}],\"verified\":false,\"permission\":false,\"turn_touched\":false}}",
            afirmaciones.join(","),
            no_afirmado.join(","),
            escaladas.join(","),
        )
    }
}

/// Entrada del recorrido: artefactos ya construidos por el
/// llamante con los productores existentes (este módulo no
/// captura nada) más los proveedores de esta ejecución. El
/// tipo `P` es el proveedor System One de la vía acotada
/// (BEG-140); su fuente se declara en `system_one_fuente`.
pub struct CapstoneInput<'a, P> {
    /// Identificador del recorrido (tema del desacuerdo y del
    /// diferencial).
    pub recorrido: String,
    /// Operación observada cuya espera se examina.
    pub operation: String,
    /// Observaciones vivas coherentes (sesión BEG-145).
    pub observations: Vec<LiveObservation>,
    /// Instante monotónico que vence las ventanas.
    pub advance_to_ms: u64,
    /// Cápsula de situación (BEG-124) en la revisión del lote.
    pub capsule: Capsule,
    /// Caso clasificado (BEG-139) con su lote de preguntas.
    pub case: EscalationCase,
    /// Proveedor System One para `evaluate_bounded`.
    pub local_provider: Arc<P>,
    /// Presupuesto de tiempo real de la vía acotada.
    pub local_budget: Duration,
    /// Agente System 2, si lo hay; `None` conserva la
    /// incertidumbre como en BEG-129.
    pub system2_agent: Option<&'a dyn System2Agent>,
    /// Autorización de ampliación de ESTA sesión (BEG-141);
    /// sin ella la proyección viaja opaca y se declara.
    pub authorization: Option<&'a SessionExpansionAuthorization>,
    /// Fuente declarada de la interacción alimentada (quien
    /// construyó el feed declara doble o real; aquí se
    /// propaga, nunca se asciende).
    pub interaction_fuente: FuenteKind,
    /// Fuente declarada del proveedor System One.
    pub system_one_fuente: FuenteKind,
    /// Identificador del caso de regresión conservado.
    pub regression_case_id: String,
    /// Presupuesto de intentos de la minimización (BEG-136).
    pub max_regression_attempts: usize,
    /// Base de evidencia registrada del resultado verificado
    /// que cierra el desacuerdo (BEG-151/BEG-112).
    pub verified_basis: BasisRef,
}

/// Informe completo del recorrido: evidencia atribuida por
/// paso y vía (el diferencial de BEG-138 anidado), el
/// desenlace de cada etapa, la regresión conservada, las
/// capacidades por estado y la explicación respaldada.
pub struct CapstoneReport {
    pub recorrido: String,
    pub operation: String,
    /// Revisión de la situación a la emisión del candidato.
    pub situation_revision: u64,
    /// Candidato Reflex atribuido (sigue siendo `deduced`).
    pub reflex_candidate: crate::reflex::Candidate,
    pub session_counters: SessionCounters,
    pub reflex_counters: ReflexCounters,
    pub session_cost: SessionCost,
    /// Informe del proveedor System One (vía acotada).
    pub local: EvaluationReport,
    pub route: Route,
    /// Obligatorias pendientes tras la vía local: el alcance
    /// exacto escalado a System 2 (vacío si no hubo escalado).
    pub pending_mandatory: Vec<String>,
    pub escalation: EscalationOutcome,
    /// Proyección pedida por cada pregunta pendiente.
    pub projections: Vec<ProjectionDecl>,
    /// Diferencial por paso y vía, con `NOT_RUN` declarado.
    pub differential: DifferentialReport,
    /// Huella del desacuerdo registrado (BEG-151).
    pub disagreement_id: String,
    /// Efecto de regresión conservado y reproducible.
    pub regression: crate::disagreement::RegressionEffect,
    pub capabilities: Vec<Capability>,
    pub explanation: Explanation,
}

fn route_label(route: Route) -> &'static str {
    match route {
        Route::LocalResolved => "local_resolved",
        Route::Escalate => "escalate",
    }
}

impl CapstoneReport {
    pub fn to_json(&self) -> String {
        let pendientes: Vec<String> = self
            .pending_mandatory
            .iter()
            .map(|q| json_string(q))
            .collect();
        let proyecciones: Vec<String> = self
            .projections
            .iter()
            .map(ProjectionDecl::to_json)
            .collect();
        let capacidades: Vec<String> = self.capabilities.iter().map(Capability::to_json).collect();
        let locales: Vec<String> = self.local.candidates.iter().map(|c| c.to_json()).collect();
        let regresion = &self.regression;
        format!(
            "{{\"schema\":{},\"schema_version\":{},\"recorrido\":{},\"operacion\":{},\"not_run_es_pass\":false,\"situacion\":{{\"revision\":{},\"sesion\":{},\"reflex\":{},\"coste\":{}}},\"reflex\":{},\"system_one\":{{\"contadores\":{},\"candidatos\":[{}]}},\"ruta\":{},\"pendientes\":[{}],\"escalado\":{},\"proyecciones\":[{}],\"diferencial\":{},\"desacuerdo\":{},\"regresion\":{{\"caso\":{},\"huella\":{},\"emit_kind\":{},\"pasos_conservados\":{},\"pasos_originales\":{},\"intentos\":{},\"minimo_1\":{}}},\"capacidades\":[{}],\"explicacion\":{}}}",
            json_string(JOURNEY_SCHEMA),
            JOURNEY_SCHEMA_VERSION,
            json_string(&self.recorrido),
            json_string(&self.operation),
            self.situation_revision,
            self.session_counters.to_json(),
            self.reflex_counters.to_json(),
            self.session_cost.to_json(),
            self.reflex_candidate.to_json(),
            self.local.counters.to_json(),
            locales.join(","),
            json_string(route_label(self.route)),
            pendientes.join(","),
            self.escalation.to_json(),
            proyecciones.join(","),
            self.differential.to_json(),
            json_string(&self.disagreement_id),
            json_string(&regresion.case_id),
            json_string(&regresion.fingerprint),
            json_string(&regresion.emit_kind),
            regresion.kept_steps(),
            regresion.original_steps,
            regresion.attempts,
            regresion.one_minimal,
            capacidades.join(","),
            self.explanation.to_json(),
        )
    }
}

fn refs_render(candidate: &crate::reflex::Candidate) -> String {
    candidate
        .evidence
        .iter()
        .map(|e| format!("seq{}:{}@{}", e.seq, e.kind, e.at_ms))
        .collect::<Vec<_>>()
        .join(",")
}

fn fuente_label(fuente: FuenteKind) -> &'static str {
    match fuente {
        FuenteKind::Real => "real",
        FuenteKind::DobleEtiquetado => "doble_etiquetado",
    }
}

/// Ejecuta el recorrido completo de punta a punta (contrato
/// en la cabecera del módulo). Cada etapa consume a su
/// productor sin tocar su semántica; todo fallo es declarado
/// y ningún desenlace parcial se presenta como explicación.
pub fn run_capstone<P>(input: CapstoneInput<'_, P>) -> Result<CapstoneReport, JourneyError>
where
    P: DecisionProvider + Send + Sync + 'static,
{
    if input.recorrido.trim().is_empty() {
        return Err(JourneyError::Invalida("recorrido_vacio"));
    }
    if input.operation.trim().is_empty() {
        return Err(JourneyError::Invalida("operacion_vacia"));
    }
    input.case.validate().map_err(JourneyError::Invalida)?;
    if input.capsule.revision != input.case.batch.expected_revision {
        return Err(JourneyError::Invalida("capsule_revision_no_coincide"));
    }
    let needle = format!("s:{}", input.operation);

    // 1. Situación + Reflex en sesión continua (BEG-121/126/145):
    // situación primero; solo lo aplicado alimenta el motor.
    let mut session = ContinuousSession::new(builtin_rules()).map_err(JourneyError::Invalida)?;
    let mut sources: Vec<crate::situation::SourceId> = Vec::new();
    for observation in &input.observations {
        if !sources.contains(&observation.reflex.source) {
            sources.push(observation.reflex.source.clone());
        }
    }
    for source in &sources {
        match session.declare_source(source.clone()) {
            crate::situation::ApplyOutcome::Applied { .. } => {}
            crate::situation::ApplyOutcome::Rejected(code) => {
                return Err(JourneyError::Invalida(code));
            }
            _ => {}
        }
    }
    let mut applied_any = false;
    for observation in &input.observations {
        let outcome = session
            .ingest(observation.clone())
            .map_err(JourneyError::Ingesta)?;
        if matches!(
            outcome.situation,
            crate::situation::ApplyOutcome::Applied { .. }
        ) {
            applied_any = true;
        }
    }
    let attributed = session
        .advance_to(input.advance_to_ms)
        .map_err(JourneyError::Invalida)?;
    let timeout = attributed
        .iter()
        .find(|a| {
            a.candidate.emit_kind == "operation_timeout"
                && a.candidate.correlation.contains(&needle)
        })
        .cloned()
        .ok_or(JourneyError::SinDeteccion)?;
    let (reflex_candidate, situation_revision) =
        (timeout.candidate.clone(), timeout.situation_revision);
    let session_counters = session.session_counters();
    let reflex_counters = session.reflex_counters();
    let session_cost = session.cost();

    // 2. Replay derivado de las mismas observaciones (BEG-114):
    // el mismo motor pliega el guion; sin reproducción del
    // candidato no hay hallazgo que conservar como regresión.
    let mut replay_steps: Vec<ReplayStep> = sources
        .iter()
        .map(|s| ReplayStep::DeclareSource(s.clone()))
        .collect();
    for observation in &input.observations {
        replay_steps.push(ReplayStep::Event(observation.reflex.clone()));
    }
    replay_steps.push(ReplayStep::AdvanceTo(input.advance_to_ms));
    let replay_started = Instant::now();
    let replay_outcome = replay(builtin_rules(), &replay_steps).map_err(JourneyError::Invalida)?;
    let replay_latencia_ms = replay_started.elapsed().as_millis() as u64;
    let reproduced = replay_outcome
        .candidates
        .iter()
        .any(|c| c.emit_kind == "operation_timeout" && c.correlation.contains(&needle));
    if !reproduced {
        return Err(JourneyError::ReplayNoReproduce);
    }

    // 3. System One por la vía acotada (BEG-140) y ruta con el
    // subconjunto pendiente exacto (BEG-139).
    let local = evaluate_bounded(
        Arc::clone(&input.local_provider),
        &input.case.batch,
        input.local_budget,
    )
    .map_err(JourneyError::Invalida)?;
    let pending_questions = pending_mandatory_questions(&input.case, &local);
    let pending_mandatory: Vec<String> = pending_questions.iter().map(|q| q.id.clone()).collect();
    let route_value = route(&input.case, &local);

    // 4. Proyección semántica por pregunta pendiente (BEG-141):
    // con autorización amplía; sin ella, solo la referencia.
    let mut projections: Vec<ProjectionDecl> = Vec::with_capacity(pending_questions.len());
    for question in &pending_questions {
        match &question.context {
            Some(context) => {
                let projection = input.capsule.project_semantics(
                    &context.reference,
                    Some(context.level),
                    &context.basis,
                    input.authorization,
                );
                projections.push(ProjectionDecl {
                    question_id: question.id.clone(),
                    reference: context.reference.clone(),
                    expanded: projection.expanded,
                    expand_denied_reason: projection.expand_denied_reason,
                });
            }
            None => projections.push(ProjectionDecl {
                question_id: question.id.clone(),
                reference: String::new(),
                expanded: false,
                expand_denied_reason: Some("sin_contexto"),
            }),
        }
    }

    // 5. Escalado parcial (BEG-139): el ledger recibe el caso y
    // el informe local y escala una sola vez, solo las
    // obligatorias pendientes, con el contexto mínimo.
    let mut ledger = EscalationLedger::new(crate::system2::EscalationPolicy::default())
        .map_err(JourneyError::Invalida)?;
    let escalation = ledger
        .maybe_escalate(
            &input.case,
            &input.capsule,
            &local,
            input.system2_agent,
            input.case.batch.issued_at_ms,
        )
        .map_err(JourneyError::Invalida)?;
    let system2_calls = ledger.counters().calls_made;
    let system2_context_bytes = ledger.counters().context_bytes;
    let system2_fuente = match input.system2_agent {
        Some(agent) if agent.provider_id() == DOUBLE_PROVIDER_ID => FuenteKind::DobleEtiquetado,
        Some(_) => FuenteKind::Real,
        None => FuenteKind::DobleEtiquetado,
    };
    let escalated_ids: Vec<String> = if matches!(route_value, Route::Escalate) {
        pending_mandatory.clone()
    } else {
        Vec::new()
    };

    // 6. Desacuerdo Reflex/System One (BEG-151): nace sin
    // verificar con hipótesis deducida y solo se verifica al
    // conservar la regresión mínima reproducible (BEG-136).
    let reflex_conclusion =
        Conclusion::from_reflex_candidate(&reflex_candidate).map_err(JourneyError::Desacuerdo)?;
    let contrast = escalation
        .candidates()
        .first()
        .or_else(|| local.candidates.first());
    let Some(contrast) = contrast else {
        return Err(JourneyError::SinContraste);
    };
    let decision_conclusion =
        Conclusion::from_decision_candidate(contrast).map_err(JourneyError::Desacuerdo)?;
    let topic = format!("{}:operation_timeout", input.recorrido);
    let record = DisagreementRecord::new(
        &topic,
        vec![reflex_conclusion, decision_conclusion],
        input.advance_to_ms,
    )
    .map_err(JourneyError::Desacuerdo)?;
    let mut register = DisagreementRegister::new();
    let disagreement_id = register
        .register(record)
        .map_err(JourneyError::Desacuerdo)?;
    register
        .learn_unverified(
            &disagreement_id,
            LessonKind::Hypothesis,
            &format!(
                "la ventana de Reflex deja {} sin completed correlacionado; hipotesis pendiente del resultado real",
                input.operation
            ),
            input.advance_to_ms,
        )
        .map_err(JourneyError::Desacuerdo)?;
    let verified = VerifiedOutcome::new(
        &format!(
            "sin completed correlacionado para {} al vencer la ventana incorporada",
            input.operation
        ),
        &format!(
            "candidato {} evidencia {} revision_situacion={}",
            reflex_candidate.correlation,
            refs_render(&reflex_candidate),
            situation_revision
        ),
        &situation_revision.to_string(),
        input.verified_basis.clone(),
    )
    .map_err(JourneyError::Desacuerdo)?;
    let regression = register
        .verify_with_regression(
            &disagreement_id,
            verified,
            &input.regression_case_id,
            &replay_steps,
            builtin_rules(),
            "operation_timeout",
            Some(&needle),
            input.max_regression_attempts,
            input.advance_to_ms,
        )
        .map_err(JourneyError::Desacuerdo)?;

    // 7. Capacidades por vía: lo ejercitado cita su evidencia;
    // lo no ejercitado de verdad queda NOT_RUN con su motivo.
    let first_observation = input.observations.first();
    let first_evidence = match first_observation {
        Some(observation) => format!(
            "primera observacion seq{} {}@{}ms de {} alimentadas (fuente {})",
            observation.reflex.seq,
            observation.reflex.kind,
            observation.reflex.at_ms,
            input.observations.len(),
            fuente_label(input.interaction_fuente),
        ),
        None => "sin observaciones alimentadas".to_string(),
    };
    let expanded_count = projections.iter().filter(|p| p.expanded).count();
    let agent_capability = match input.system2_agent {
        None => Capability {
            capacidad: "system2_agente_real",
            via: "modelo",
            estado: CapabilityEstado::NotRun,
            motivo_not_run: Some("sin agente System 2 configurado en este entorno; la incertidumbre se conserva declarada (BEG-129)"),
            comprobacion: "ningun agente pasado al recorrido: cero llamadas posibles".to_string(),
        },
        Some(agent) if agent.provider_id() == DOUBLE_PROVIDER_ID => Capability {
            capacidad: "system2_agente",
            via: "modelo",
            estado: CapabilityEstado::DobleEtiquetado,
            motivo_not_run: Some("doble ACP etiquetado system2-acp-double: ningun agente real configurado en este entorno"),
            comprobacion: format!(
                "una llamada del doble a las pendientes [{}] con {} bytes de contexto contados",
                escalated_ids.join(","),
                system2_context_bytes
            ),
        },
        Some(agent) => Capability {
            capacidad: "system2_agente",
            via: "modelo",
            estado: CapabilityEstado::Medido,
            motivo_not_run: None,
            comprobacion: format!(
                "agente {} respondio a las pendientes [{}] en {} llamada(s)",
                agent.provider_id(),
                escalated_ids.join(","),
                system2_calls
            ),
        },
    };
    let system_one_estado = CapabilityEstado::from_fuente(input.system_one_fuente);
    let capabilities = vec![
        Capability {
            capacidad: "puente_nextdraw_webmcp_real",
            via: "observacion",
            estado: CapabilityEstado::NotRun,
            motivo_not_run: Some(PUENTE_REAL_NOT_RUN),
            comprobacion: format!(
                "sin lectura WebMCP ejecutada contra un navegador real en este arnes; {first_evidence}"
            ),
        },
        Capability {
            capacidad: "transcripcion_interaccion",
            via: "observacion",
            estado: CapabilityEstado::from_fuente(input.interaction_fuente),
            motivo_not_run: if input.interaction_fuente == FuenteKind::DobleEtiquetado {
                Some("transcripcion doble etiquetada de la interaccion; no es el puente real ni una captura real")
            } else {
                None
            },
            comprobacion: first_evidence.clone(),
        },
        Capability {
            capacidad: "situacion_incremental",
            via: "observacion",
            estado: CapabilityEstado::Medido,
            motivo_not_run: None,
            comprobacion: format!(
                "{} observaciones, revision de situacion {} a la emision",
                session_counters.observations, situation_revision
            ),
        },
        Capability {
            capacidad: "reflex_en_vivo",
            via: "reglas",
            estado: CapabilityEstado::Medido,
            motivo_not_run: None,
            comprobacion: format!(
                "{} emitio {} para {} con evidencia {}",
                reflex_candidate.rule_id,
                reflex_candidate.emit_kind,
                reflex_candidate.correlation,
                refs_render(&reflex_candidate)
            ),
        },
        Capability {
            capacidad: "replay_reflex",
            via: "reglas",
            estado: CapabilityEstado::Medido,
            motivo_not_run: None,
            comprobacion: format!(
                "replay de {} pasos reproduce el candidato en {} ms de pared medidos en este proceso",
                replay_steps.len(),
                replay_latencia_ms
            ),
        },
        Capability {
            capacidad: "capsula_y_proyeccion",
            via: "agente_capsula",
            estado: CapabilityEstado::Medido,
            motivo_not_run: None,
            comprobacion: format!(
                "capsula rev{} con {} items; proyecciones de pendientes: {} ampliadas, {} opacas",
                input.capsule.revision,
                input.capsule.items.len(),
                expanded_count,
                projections.len() - expanded_count
            ),
        },
        Capability {
            capacidad: "system_one_local_acotado",
            via: "modelo",
            estado: system_one_estado,
            motivo_not_run: if system_one_estado == CapabilityEstado::DobleEtiquetado {
                Some("proveedor System One declarado doble por el llamante; el Jev real es la capacidad jev_real NOT_RUN aparte")
            } else {
                None
            },
            comprobacion: format!(
                "evaluate_bounded {}@v{}: {} aplicadas, {} abstenciones, coste declarado {}",
                input.local_provider.provider_id(),
                input.local_provider.provider_version(),
                local.counters.answers_applied,
                local.counters.abstained,
                local.counters.cost_units
            ),
        },
        Capability {
            capacidad: "jev_real",
            via: "modelo",
            estado: CapabilityEstado::NotRun,
            motivo_not_run: Some(JEV_REAL_NOT_RUN),
            comprobacion: "sin endpoint ni credenciales en este entorno: ningun sobre Jev recibido ni coste Jev medido".to_string(),
        },
        agent_capability,
        Capability {
            capacidad: "frame_wayland_real",
            via: "percepcion",
            estado: CapabilityEstado::NotRun,
            motivo_not_run: Some(FRAME_WAYLAND_NOT_RUN),
            comprobacion: "sin gesto humano sobre el portal Wayland en este arnes: ningun frame real capturado".to_string(),
        },
        Capability {
            capacidad: "lector_pantalla_real",
            via: "lector_pantalla",
            estado: CapabilityEstado::NotRun,
            motivo_not_run: Some(LECTOR_REAL_NOT_RUN),
            comprobacion: "sin pasada humana con lector real en este arnes: ningun intento de la via lector_pantalla".to_string(),
        },
    ];

    // 8. Explicación: solo plantillas desde los artefactos de
    // arriba. Nada sobre capacidades NOT_RUN se afirma aquí.
    let mut afirmaciones: Vec<String> = vec![format!(
        "Reflex {} emitio {} para {} con evidencia {} a revision de situacion {}",
        reflex_candidate.rule_id,
        reflex_candidate.emit_kind,
        reflex_candidate.correlation,
        refs_render(&reflex_candidate),
        situation_revision
    )];
    if local.candidates.is_empty() {
        afirmaciones.push(format!(
            "System One no aplico candidato alguno (aplicadas={}, abstenciones={}, coste declarado={})",
            local.counters.answers_applied, local.counters.abstained, local.counters.cost_units
        ));
    } else {
        for candidate in &local.candidates {
            afirmaciones.push(format!(
                "System One aplico candidato deducido para {}: {} (proveedor {}@v{}, calibracion {}, coste {})",
                candidate.question_id,
                candidate.value.to_json(),
                candidate.provider_id,
                candidate.provider_version,
                candidate.calibration.to_json(),
                candidate.cost_units
            ));
        }
    }
    match &escalation {
        EscalationOutcome::Resolved { candidates } => {
            let rendered: Vec<String> = candidates
                .iter()
                .map(|c| format!("{}={}", c.question_id, c.value.to_json()))
                .collect();
            afirmaciones.push(format!(
                "System 2 ({}) respondio solo a las pendientes [{}]: {}",
                fuente_label(system2_fuente),
                pending_mandatory.join(","),
                rendered.join(", ")
            ));
        }
        EscalationOutcome::Preserved { reason } => {
            afirmaciones.push(format!(
                "la incertidumbre quedo preservada ({}): System 2 no resolvio las pendientes [{}]",
                reason.as_str(),
                pending_mandatory.join(",")
            ));
        }
        EscalationOutcome::LocalResolved => {
            afirmaciones.push(
                "las obligatorias quedaron resueltas en local: System 2 no fue llamado".to_string(),
            );
        }
        EscalationOutcome::Pending(_) => {
            afirmaciones.push("el escalado quedo pendiente sin respuesta aplicada".to_string());
        }
        EscalationOutcome::AlreadyTracked { state } => {
            afirmaciones.push(format!(
                "el caso ya estaba rastreado en estado {}",
                state.label()
            ));
        }
        EscalationOutcome::Cancelled => {
            afirmaciones.push("el escalado fue cancelado sin llamada".to_string());
        }
        EscalationOutcome::LateDiscarded { reason } => {
            afirmaciones.push(format!("respuesta tardia descartada ({reason})"));
        }
    }
    for declaration in &projections {
        match declaration.expand_denied_reason {
            Some(reason) => afirmaciones.push(format!(
                "proyeccion BEG-141 para {}: solo referencia {} (motivo {})",
                declaration.question_id, declaration.reference, reason
            )),
            None => afirmaciones.push(format!(
                "proyeccion BEG-141 para {}: ampliada {}",
                declaration.question_id, declaration.reference
            )),
        }
    }
    afirmaciones.push(format!(
        "regresion {} conserva {} de {} pasos (huella {}, minimo_1={}), reproducible por replay con el motor incorporado",
        regression.case_id,
        regression.kept_steps(),
        regression.original_steps,
        regression.fingerprint,
        regression.one_minimal
    ));
    let no_afirmado: Vec<String> = capabilities
        .iter()
        .filter(|c| c.estado == CapabilityEstado::NotRun)
        .map(|c| {
            format!(
                "{}: {}",
                c.capacidad,
                c.motivo_not_run.unwrap_or("sin motivo declarado")
            )
        })
        .collect();

    // 9. Diferencial por paso y vía (BEG-138) sobre lo ya
    // producido: lector_pantalla NOT_RUN, dobles etiquetados.
    let completed_present = input.observations.iter().any(|observation| {
        observation.reflex.kind == "operation.completed"
            && observation.reflex.fields.get("operation")
                == Some(&Value::Str(input.operation.clone()))
    });
    let capsule_ref = local
        .candidates
        .first()
        .and_then(|candidate| {
            input
                .case
                .batch
                .questions
                .iter()
                .find(|q| q.id == candidate.question_id)
        })
        .or_else(|| pending_questions.first())
        .and_then(|q| q.context.as_ref().map(|c| c.reference.clone()));
    let capsule_attempt = match capsule_ref.as_deref().and_then(|r| input.capsule.item(r)) {
        Some(item) => RouteAttempt::new(
            ViaKind::AgenteCapsula,
            "clasifica-system-one",
            crate::differential::from_capsule_item(Some(item)),
            &format!(
                "capsula rev{} item {} nivel {} base {}",
                input.capsule.revision,
                item.reference,
                item.level.map(|l| l.as_str()).unwrap_or("absent"),
                item.basis.render()
            ),
            FuenteKind::Real,
        )
        .with_tokens(item.summary_json().len() as u64),
        None => RouteAttempt::new(
            ViaKind::AgenteCapsula,
            "clasifica-system-one",
            OutcomeKind::NoEvidence,
            "sin item de capsula referenciado que acreditar",
            FuenteKind::Real,
        ),
    };
    let (modelo_resultado, modelo_evidencia) = match &escalation {
        EscalationOutcome::Resolved { candidates } => (
            OutcomeKind::Success,
            format!(
                "System 2 resolvio [{}] con {} candidato(s) del proveedor {}",
                pending_mandatory.join(","),
                candidates.len(),
                candidates
                    .first()
                    .map(|c| c.provider_id.as_str())
                    .unwrap_or("sin proveedor")
            ),
        ),
        EscalationOutcome::Preserved { reason } => (
            OutcomeKind::NoEvidence,
            format!(
                "incertidumbre preservada ({}) sobre [{}]",
                reason.as_str(),
                pending_mandatory.join(",")
            ),
        ),
        EscalationOutcome::LocalResolved => (
            OutcomeKind::NoEvidence,
            "sin pendientes: System 2 no fue llamado".to_string(),
        ),
        _ => (
            OutcomeKind::NoEvidence,
            "sin respuesta aplicada de System 2 a las pendientes".to_string(),
        ),
    };
    let first_reflex = input.observations.first().map(|o| o.reflex.clone());
    let attempts = vec![
        RouteAttempt::new(
            ViaKind::Observacion,
            "inicia-exportacion",
            if applied_any { OutcomeKind::Success } else { OutcomeKind::NoEvidence },
            &format!(
                "seq{} {}@{}ms (fuente {})",
                first_reflex.as_ref().map(|e| e.seq).unwrap_or(0),
                first_reflex.as_ref().map(|e| e.kind.as_str()).unwrap_or("sin_evento"),
                first_reflex.as_ref().map(|e| e.at_ms).unwrap_or(0),
                fuente_label(input.interaction_fuente)
            ),
            input.interaction_fuente,
        )
        .with_revision(&situation_revision.to_string())
        .with_consumo(input.observations.len() as u64),
        RouteAttempt::new(
            ViaKind::Observacion,
            "espera-anomala",
            if completed_present { OutcomeKind::NoEvidence } else { OutcomeKind::Success },
            if completed_present {
                "completed correlacionado presente en el feed: la ausencia no se atribuye"
            } else {
                "sin completed correlacionado para la operacion en el feed alimentado"
            },
            input.interaction_fuente,
        )
        .with_revision(&situation_revision.to_string())
        .with_consumo(input.observations.len() as u64),
        RouteAttempt::new(
            ViaKind::Reglas,
            "espera-anomala",
            crate::differential::from_reflex_emitted(true),
            &format!(
                "{} {} evidencia {} rev_situacion={}",
                reflex_candidate.rule_id,
                reflex_candidate.correlation,
                refs_render(&reflex_candidate),
                situation_revision
            ),
            FuenteKind::Real,
        )
        .with_revision(&situation_revision.to_string())
        .with_latencia_ms(replay_latencia_ms)
        .with_consumo(replay_steps.len() as u64),
        RouteAttempt::new(
            ViaKind::Reglas,
            "regresion",
            OutcomeKind::Success,
            &format!(
                "huella {} conserva {} de {} pasos en {} intentos",
                regression.fingerprint,
                regression.kept_steps(),
                regression.original_steps,
                regression.attempts
            ),
            FuenteKind::Real,
        )
        .with_revision(&situation_revision.to_string())
        .with_consumo(regression.attempts),
        capsule_attempt,
        RouteAttempt::new(
            ViaKind::AgenteCapsula,
            "explicacion",
            OutcomeKind::Success,
            &format!(
                "explicacion construida desde {} afirmaciones respaldadas y {} no_afirmado declarados",
                afirmaciones.len(),
                no_afirmado.len()
            ),
            FuenteKind::Real,
        )
        .with_revision(&input.capsule.revision.to_string()),
        RouteAttempt::new(
            ViaKind::Modelo,
            "escala-system2",
            modelo_resultado,
            &modelo_evidencia,
            system2_fuente,
        )
        .with_revision(&input.case.batch.expected_revision.to_string())
        .with_inferencias(system2_calls)
        .with_tokens(system2_context_bytes),
    ];
    let journey_steps = vec![
        JourneyStep::new(
            "inicia-exportacion",
            "operation.started observado en situacion",
        ),
        JourneyStep::new("espera-anomala", "reflex emite operation_timeout"),
        JourneyStep::new("clasifica-system-one", "system one clasifica la espera"),
        JourneyStep::new("escala-system2", "system 2 recibe solo las pendientes"),
        JourneyStep::new("explicacion", "explicacion respaldada por evidencia"),
        JourneyStep::new("regresion", "regresion reproducible por replay"),
    ];
    let declared = vec![
        DeclaredVia::measured(ViaKind::Observacion),
        DeclaredVia::measured(ViaKind::Reglas),
        DeclaredVia::measured(ViaKind::AgenteCapsula),
        DeclaredVia::measured(ViaKind::Modelo),
        DeclaredVia::not_run(ViaKind::LectorPantalla, LECTOR_REAL_NOT_RUN),
    ];
    let differential = differential_run(&input.recorrido, &journey_steps, &declared, &attempts)
        .map_err(|e| JourneyError::Diferencial(e.as_str()))?;
    afirmaciones.push(format!(
        "diferencial: veredicto={} primer_divergente={}",
        differential.veredicto.as_str(),
        differential
            .primer_divergente
            .as_deref()
            .unwrap_or("ninguno")
    ));
    let _ = applied_any;

    Ok(CapstoneReport {
        recorrido: input.recorrido.clone(),
        operation: input.operation.clone(),
        situation_revision,
        reflex_candidate,
        session_counters,
        reflex_counters,
        session_cost,
        local,
        route: route_value,
        pending_mandatory,
        escalation,
        projections,
        differential,
        disagreement_id,
        regression,
        capabilities,
        explanation: Explanation {
            afirmaciones,
            no_afirmado,
            escaladas: escalated_ids,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capsule::{build as capsule_build, CapsuleInputs};
    use crate::decision::{
        AbstainReason, AnswerValue, Calibration, CapsuleContextRef, DecisionAsk, DecisionBatch,
        DecisionQuestion, LocalDeterministicProvider, Permille, QuestionKind, ScriptedAnswer,
        SimulatedProvider,
    };
    use crate::health::{HealthExplanation, HealthInputs};
    use crate::ontology::ObservationLevel;
    use crate::otlp::TraceStore;
    use crate::process::{ObservedIdentity, ProcessIdentity};
    use crate::reflex::{builtin_rules, replay, ReflexEvent};
    use crate::situation::{
        EntityEvent, EntityId, EntityKind, SituationEvent, SourceId, SubjectKey,
    };
    use crate::system2::{
        EscalationCase, QuestionClassification, QuestionObligation, ScriptedSystem2Agent,
    };

    const SESSION: &str = "sess-beg152";
    const OPERATION: &str = "export-animation";

    fn pm(value: u32) -> Permille {
        Permille::new(value).expect("permille de prueba en rango")
    }

    fn identity() -> ObservedIdentity {
        ObservedIdentity::new(
            Some("nextdraw".to_string()),
            Some("w-export".to_string()),
            ProcessIdentity {
                pid: 4242,
                start_ticks: Some(777),
                scope: Some("/user.slice/app.scope".to_string()),
                uid: Some(1000),
                cwd: None,
                exe: None,
            },
        )
    }

    fn feed() -> SourceId {
        SourceId::new("feed").expect("fuente")
    }

    fn live(
        seq: u64,
        at_ms: u64,
        revision: u64,
        entity_id: &str,
        kind: &str,
        fields: Vec<(&str, Value)>,
    ) -> LiveObservation {
        LiveObservation {
            situation: SituationEvent::Entity(EntityEvent {
                source: feed(),
                seq,
                subject: identity(),
                kind: EntityKind::new("operation").unwrap(),
                id: EntityId::new(entity_id).unwrap(),
                revision,
                level: ObservationLevel::Observed,
                basis: BasisRef::source("situation.feed"),
            }),
            reflex: ReflexEvent {
                source: feed(),
                seq,
                at_ms,
                kind: kind.to_string(),
                subject: SubjectKey::from_identity(&identity()).unwrap(),
                fields: fields
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), v))
                    .collect(),
            },
        }
    }

    fn observations(completed_in_time: bool) -> Vec<LiveObservation> {
        let op = |name: &str| vec![("operation", Value::Str(name.to_string()))];
        let mut feed_obs = vec![
            live(1, 0, 1, OPERATION, "operation.started", op(OPERATION)),
            live(
                2,
                100,
                2,
                "otra-operacion",
                "operation.completed",
                op("otra-operacion"),
            ),
            live(3, 150, 3, "ruido-op", "operation.started", op("ruido-op")),
            live(4, 300, 4, "ruido-op", "operation.completed", op("ruido-op")),
        ];
        if completed_in_time {
            feed_obs.push(live(
                5,
                1_000,
                5,
                OPERATION,
                "operation.completed",
                op(OPERATION),
            ));
        }
        feed_obs
    }

    type CtxRef = (String, ObservationLevel, BasisRef);

    /// Cápsula construida por los productores reales (salud
    /// BEG-122 sobre trazas ingeridas + cápsula BEG-124) y sus
    /// referencias clasificadas utilizables como contexto.
    fn capsule_and_refs() -> (Capsule, Vec<CtxRef>) {
        let trace_id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let span = format!(
            "{{\"traceId\":\"{trace_id}\",\"spanId\":\"00000000000000e1\",\"name\":\"export.animation\",\"kind\":2,\"startTimeUnixNano\":\"1000\",\"endTimeUnixNano\":\"3000\"}}"
        );
        let body = format!(
            "{{\"resourceSpans\":[{{\"resource\":{{\"attributes\":[{{\"key\":\"service.name\",\"value\":{{\"stringValue\":\"nextdraw\"}}}}]}},\"scopeSpans\":[{{\"scope\":{{\"name\":\"test\"}},\"spans\":[{span}]}}]}}]}}"
        );
        let mut store = TraceStore::new();
        store
            .ingest_json(body.as_bytes())
            .unwrap_or_else(|_| panic!("ingesta de traza rechazada: {body}"));
        let snap = store.snapshot(trace_id).expect("traza ingerida");
        let id = identity();
        let traces = [snap];
        let health = HealthExplanation::build(HealthInputs {
            identity: &id,
            observation: None,
            queue: None,
            traces: Some(&traces),
            obi: None,
            attention: None,
        });
        let capsule = capsule_build(CapsuleInputs {
            health: &health,
            session_instance: SESSION,
            raw_context_bytes: 20_000,
            approved_evidence: None,
        });
        let refs: Vec<CtxRef> = capsule
            .items
            .iter()
            .filter_map(|item| {
                item.level
                    .map(|level| (item.reference.clone(), level, item.basis.clone()))
            })
            .collect();
        assert!(
            refs.len() >= 2,
            "se esperaban referencias clasificadas: {:?}",
            capsule
                .items
                .iter()
                .map(|i| i.reference.clone())
                .collect::<Vec<_>>()
        );
        (capsule, refs)
    }

    fn question(id: &str, context: &CtxRef) -> DecisionQuestion {
        DecisionQuestion {
            id: id.to_string(),
            ask: DecisionAsk {
                rule_id: "reflex.operation_timeout".to_string(),
                kind: QuestionKind::Bool,
            },
            context: Some(CapsuleContextRef {
                reference: context.0.clone(),
                level: context.1,
                basis: context.2.clone(),
            }),
        }
    }

    fn clasificacion(id: &str, obligation: QuestionObligation) -> QuestionClassification {
        QuestionClassification {
            question_id: id.to_string(),
            obligation,
        }
    }

    /// Caso del recorrido: una obligatoria que el local
    /// resuelve, una obligatoria que se abstiene (escalable)
    /// y una complementaria que no debe escalar jamás.
    fn caso(capsule_revision: u64, refs: &[CtxRef]) -> EscalationCase {
        EscalationCase {
            case_id: "caso-export-152".to_string(),
            session_instance: SESSION.to_string(),
            batch: DecisionBatch {
                batch_id: "batch-152".to_string(),
                expected_revision: capsule_revision,
                issued_at_ms: 2_000,
                deadline_ms: 12_000,
                questions: vec![
                    question("q-resuelta", &refs[0]),
                    question("q-pendiente", &refs[1]),
                    question("q-complementaria", &refs[1]),
                ],
            },
            classifications: vec![
                clasificacion("q-resuelta", QuestionObligation::Mandatory),
                clasificacion("q-pendiente", QuestionObligation::Mandatory),
                clasificacion("q-complementaria", QuestionObligation::Complementary),
            ],
        }
    }

    fn simulated_partial() -> SimulatedProvider {
        SimulatedProvider::new("simulated", 1)
            .script(
                "q-resuelta",
                ScriptedAnswer::Answered {
                    value: AnswerValue::Bool { p_true: pm(900) },
                    calibration: Calibration::Unknown,
                    cost_units: 1,
                },
            )
            .script(
                "q-pendiente",
                ScriptedAnswer::Abstained {
                    reason: AbstainReason::OutOfScope,
                    cost_units: 0,
                },
            )
            .script(
                "q-complementaria",
                ScriptedAnswer::Abstained {
                    reason: AbstainReason::OutOfScope,
                    cost_units: 0,
                },
            )
    }

    fn double_responde() -> ScriptedSystem2Agent {
        ScriptedSystem2Agent::new().script(
            "q-pendiente",
            ScriptedAnswer::Answered {
                value: AnswerValue::Bool { p_true: pm(800) },
                calibration: Calibration::Unknown,
                cost_units: 3,
            },
        )
    }

    fn input_con<'a, P>(
        observations: Vec<LiveObservation>,
        capsule: Capsule,
        case: EscalationCase,
        provider: Arc<P>,
        system_one_fuente: FuenteKind,
        agent: Option<&'a dyn System2Agent>,
        authorization: Option<&'a SessionExpansionAuthorization>,
    ) -> CapstoneInput<'a, P>
    where
        P: DecisionProvider + Send + Sync + 'static,
    {
        CapstoneInput {
            recorrido: "export-animation-timeout".to_string(),
            operation: OPERATION.to_string(),
            observations,
            advance_to_ms: 2_000,
            capsule,
            case,
            local_provider: provider,
            local_budget: Duration::from_secs(5),
            system2_agent: agent,
            authorization,
            interaction_fuente: FuenteKind::DobleEtiquetado,
            system_one_fuente,
            regression_case_id: "reg-export-152".to_string(),
            max_regression_attempts: 512,
            verified_basis: BasisRef::evidence("situation.source_present"),
        }
    }

    // AC1+AC2+AC3: el recorrido completo —situación/Reflex en
    // vivo, replay, System One acotado parcial, escalado solo
    // de la pendiente obligatoria, proyección autorizada,
    // diferencial con NOT_RUN por vía, desacuerdo verificado
    // con regresión mínima reproducible— y la comprobación
    // ejecutada del fallo (emite) y la corrección (completar
    // en ventana / mutar la regla deja de emitir).
    #[test]
    fn recorrido_completo_punta_a_punta() {
        let (capsule, refs) = capsule_and_refs();
        let case = caso(capsule.revision, &refs);
        let double = double_responde();
        let authorization =
            SessionExpansionAuthorization::for_session(SESSION).expect("sesion valida");
        let input = input_con(
            observations(false),
            capsule.clone(),
            case.clone(),
            Arc::new(simulated_partial()),
            FuenteKind::DobleEtiquetado,
            Some(&double),
            Some(&authorization),
        );
        let report = run_capstone(input).expect("recorrido completo");

        // Reflex atribuido: candidato deducido con evidencia.
        let candidate = &report.reflex_candidate;
        assert_eq!(candidate.emit_kind, "operation_timeout");
        assert_eq!(candidate.level, ObservationLevel::Deduced);
        assert_eq!(candidate.validate(), Ok(()));
        assert_eq!(candidate.evidence.len(), 1);
        assert_eq!(candidate.evidence[0].seq, 1);
        assert!(
            candidate.correlation.contains("s:export-animation"),
            "{}",
            candidate.correlation
        );
        assert!(report.situation_revision > 0);
        assert_eq!(report.session_counters.emitted, 1);
        assert_eq!(report.session_counters.inconsistent, 0);

        // System One acotado parcial y ruta de escalado.
        assert_eq!(report.local.counters.answers_applied, 1);
        assert_eq!(report.local.counters.abstained, 2);
        assert_eq!(report.local.counters.cost_units, 1);
        assert_eq!(report.local.candidates.len(), 1);
        assert_eq!(report.local.candidates[0].question_id, "q-resuelta");
        assert_eq!(report.route, Route::Escalate);
        assert_eq!(report.pending_mandatory, vec!["q-pendiente".to_string()]);
        assert_eq!(
            report.explanation.escaladas,
            vec!["q-pendiente".to_string()]
        );

        // System 2 recibió solo la pendiente obligatoria: una
        // llamada, su referencia en el prompt y ni la resuelta
        // en local ni la complementaria ni detalle ampliable.
        assert_eq!(double.calls(), 1);
        let prompts = double.prompts();
        assert_eq!(prompts.len(), 1);
        assert!(
            prompts[0].contains(&refs[1].0),
            "prompt sin la referencia escalada: {}",
            prompts[0]
        );
        assert!(
            !prompts[0].contains("q-resuelta"),
            "la resuelta no escala: {}",
            prompts[0]
        );
        assert!(
            !prompts[0].contains("q-complementaria"),
            "la complementaria no escala: {}",
            prompts[0]
        );
        assert!(
            !prompts[0].contains(&refs[0].0),
            "contexto no referenciado por la pendiente fuera: {}",
            prompts[0]
        );
        assert!(
            report.escalation.is_answered(),
            "{}",
            report.escalation.to_json()
        );
        assert_eq!(report.escalation.candidates().len(), 1);
        assert_eq!(report.escalation.candidates()[0].question_id, "q-pendiente");
        assert_eq!(
            report.escalation.candidates()[0].provider_id,
            "system2-acp-double"
        );
        assert!(report.escalation.to_json().contains("\"verified\":false"));

        // Proyección autorizada de la pendiente (BEG-141).
        assert_eq!(report.projections.len(), 1);
        assert_eq!(report.projections[0].question_id, "q-pendiente");
        assert!(report.projections[0].expanded, "{:?}", report.projections);
        assert_eq!(report.projections[0].expand_denied_reason, None);

        // Diferencial: veredicto con NOT_RUN declarado, lector
        // NOT_RUN por vía y modelo con fuente doble etiquetada.
        assert_eq!(
            report.differential.veredicto,
            crate::differential::Verdict::CoincidenConNotRun
        );
        let lector = report
            .differential
            .via(ViaKind::LectorPantalla)
            .expect("via lector declarada");
        assert_eq!(lector.estado, crate::differential::ViaState::NotRun);
        assert_eq!(lector.motivo_not_run, Some(LECTOR_REAL_NOT_RUN));
        assert_eq!(lector.pasos_intentados, 0);
        let modelo = report
            .differential
            .via(ViaKind::Modelo)
            .expect("via modelo medida");
        assert_eq!(modelo.estado, crate::differential::ViaState::Medida);
        assert!(
            modelo.fuentes.contains(&FuenteKind::DobleEtiquetado),
            "{modelo:?}"
        );
        assert_eq!(modelo.inferencias_total, Some(1));
        assert!(modelo.tokens_total.unwrap_or(0) > 0, "{modelo:?}");
        let espera = report
            .differential
            .step("espera-anomala")
            .expect("paso espera");
        assert!(!espera.divergente, "{espera:?}");
        assert_eq!(espera.resultados.len(), 2);

        // Capacidades: NOT_RUN exacto por vía y dobles etiquetados.
        let not_run: Vec<&str> = report
            .capabilities
            .iter()
            .filter(|c| c.estado == CapabilityEstado::NotRun)
            .map(|c| c.capacidad)
            .collect();
        assert_eq!(
            not_run,
            vec![
                "puente_nextdraw_webmcp_real",
                "jev_real",
                "frame_wayland_real",
                "lector_pantalla_real"
            ]
        );
        let find = |name: &str| {
            report
                .capabilities
                .iter()
                .find(|c| c.capacidad == name)
                .expect(name)
        };
        assert_eq!(
            find("system2_agente").estado,
            CapabilityEstado::DobleEtiquetado
        );
        assert_eq!(
            find("system_one_local_acotado").estado,
            CapabilityEstado::DobleEtiquetado
        );
        assert_eq!(
            find("transcripcion_interaccion").estado,
            CapabilityEstado::DobleEtiquetado
        );
        assert_eq!(find("replay_reflex").estado, CapabilityEstado::Medido);
        assert_eq!(
            find("puente_nextdraw_webmcp_real").motivo_not_run,
            Some(PUENTE_REAL_NOT_RUN)
        );
        assert_eq!(find("jev_real").motivo_not_run, Some(JEV_REAL_NOT_RUN));
        assert_eq!(
            find("frame_wayland_real").motivo_not_run,
            Some(FRAME_WAYLAND_NOT_RUN)
        );

        // Explicación: afirma solo lo producido y declara lo
        // no afirmado; ninguna afirmación atribuye el puente,
        // Jev, el frame o el lector reales.
        let afirmaciones = report.explanation.afirmaciones.join("\n");
        assert!(
            afirmaciones.contains("Reflex reflex.operation_timeout emitio operation_timeout"),
            "{afirmaciones}"
        );
        assert!(afirmaciones.contains("q-pendiente"), "{afirmaciones}");
        for forbidden in [
            "puente real consultado",
            "Jev real respondio",
            "frame Wayland capturado",
            "lector de pantalla real leyo",
        ] {
            assert!(
                !afirmaciones.contains(forbidden),
                "afirmacion no respaldada ({forbidden}): {afirmaciones}"
            );
        }
        assert!(
            report.explanation.no_afirmado.len() >= 4,
            "{:?}",
            report.explanation.no_afirmado
        );
        let explanation_json = report.explanation.to_json();
        assert!(
            explanation_json.contains("\"verified\":false"),
            "{explanation_json}"
        );
        assert!(
            explanation_json.contains("\"permission\":false"),
            "{explanation_json}"
        );

        // Regresión conservada (BEG-136/151): mínima y reproducible.
        let effect = &report.regression;
        assert_eq!(effect.kept_steps(), 3, "{effect:?}");
        assert_eq!(effect.original_steps, 6);
        assert!(effect.one_minimal);
        eprintln!(
            "MEDICION recorrido_beg152 replay_pasos={} conservados={} originales={} intentos={} coste_sesion_ns={} coste_local={} contexto_system2_bytes={}",
            6,
            effect.kept_steps(),
            effect.original_steps,
            effect.attempts,
            report.session_cost.total_ns(),
            report.local.counters.cost_units,
            report
                .differential
                .via(ViaKind::Modelo)
                .and_then(|v| v.tokens_total)
                .unwrap_or(0),
        );

        // AC3 ejecutado — fallo: la secuencia mínima emite con
        // la regla incorporada (el mismo motor, sin veredicto
        // guardado). Corrección: mutar la ventana o completar
        // dentro de la ventana deja de emitir.
        let replayed = replay(builtin_rules(), &effect.steps).expect("replay de la regresion");
        assert!(
            replayed.candidates.iter().any(|c| {
                c.emit_kind == "operation_timeout" && c.correlation.contains("s:export-animation")
            }),
            "la regresion conservada reproduce el fallo: {:?}",
            replayed.candidates
        );
        let mut mutated = builtin_rules();
        mutated[0].window_ms = Some(5_000);
        let mutated_replay = replay(mutated, &effect.steps).expect("replay con regla mutada");
        assert!(
            mutated_replay.candidates.is_empty(),
            "con la ventana mutada a 5000ms el avance de 2000ms no emite: {:?}",
            mutated_replay.candidates
        );
        let mut corrected = effect.steps.clone();
        let insert_at = corrected
            .iter()
            .position(|s| matches!(s, ReplayStep::AdvanceTo(_)))
            .expect("la minima conserva el avance");
        corrected.insert(
            insert_at,
            ReplayStep::Event(ReflexEvent {
                source: feed(),
                seq: 50,
                at_ms: 1_000,
                kind: "operation.completed".to_string(),
                subject: SubjectKey::from_identity(&identity()).unwrap(),
                fields: std::collections::BTreeMap::from([(
                    "operation".to_string(),
                    Value::Str(OPERATION.to_string()),
                )]),
            }),
        );
        let corrected_replay = replay(builtin_rules(), &corrected).expect("replay corregido");
        assert!(
            corrected_replay.candidates.is_empty(),
            "completar en ventana corrige la espera: {:?}",
            corrected_replay.candidates
        );

        // Informe JSON: esquema propio y NOT_RUN nunca PASS.
        let json = report.to_json();
        assert!(
            json.contains("\"schema\":\"begira-cognitive-journey\""),
            "{json}"
        );
        assert!(json.contains("\"not_run_es_pass\":false"), "{json}");
        assert!(json.contains("\"estado\":\"not_run\""), "{json}");
        assert!(json.contains("\"huella\":"), "{json}");
        let _ = case;
    }

    // AC2 (proyección): sin la autorización de la sesión, la
    // pendiente escala igual pero la proyección viaja opaca
    // con su motivo cerrado, y la explicación lo afirma así.
    #[test]
    fn sin_autorizacion_proyeccion_opaca() {
        let (capsule, refs) = capsule_and_refs();
        let case = caso(capsule.revision, &refs);
        let double = double_responde();
        let input = input_con(
            observations(false),
            capsule,
            case,
            Arc::new(simulated_partial()),
            FuenteKind::DobleEtiquetado,
            Some(&double),
            None,
        );
        let report = run_capstone(input).expect("recorrido sin autorizacion");
        assert_eq!(report.projections.len(), 1);
        assert!(!report.projections[0].expanded);
        assert_eq!(
            report.projections[0].expand_denied_reason,
            Some("sin_autorizacion")
        );
        assert!(report.escalation.is_answered());
        assert_eq!(double.calls(), 1);
        let afirmaciones = report.explanation.afirmaciones.join("\n");
        assert!(afirmaciones.contains("solo referencia"), "{afirmaciones}");
        assert!(afirmaciones.contains("sin_autorizacion"), "{afirmaciones}");
    }

    // System One local determinista por la vía acotada
    // (BEG-140) resuelve la obligatoria con contexto: ruta
    // local, System 2 jamás llamado y contraste formado con
    // el candidato local.
    #[test]
    fn system_one_local_acotado_sin_escalado() {
        let (capsule, refs) = capsule_and_refs();
        let case = EscalationCase {
            case_id: "caso-local-152".to_string(),
            session_instance: SESSION.to_string(),
            batch: DecisionBatch {
                batch_id: "batch-local-152".to_string(),
                expected_revision: capsule.revision,
                issued_at_ms: 2_000,
                deadline_ms: 12_000,
                questions: vec![question("q-resuelta", &refs[0])],
            },
            classifications: vec![clasificacion("q-resuelta", QuestionObligation::Mandatory)],
        };
        let double = double_responde();
        let input = input_con(
            observations(false),
            capsule,
            case,
            Arc::new(LocalDeterministicProvider::new()),
            FuenteKind::Real,
            Some(&double),
            None,
        );
        let report = run_capstone(input).expect("recorrido local acotado");
        assert_eq!(report.route, Route::LocalResolved);
        assert!(report.pending_mandatory.is_empty());
        assert_eq!(report.escalation, EscalationOutcome::LocalResolved);
        assert_eq!(double.calls(), 0, "sin pendientes System 2 no se toca");
        assert_eq!(report.local.counters.answers_applied, 1);
        assert_eq!(report.local.counters.timeout_batches, 0);
        assert_eq!(
            report.local.candidates[0].provider_id,
            "local-deterministic"
        );
        let capacidad = report
            .capabilities
            .iter()
            .find(|c| c.capacidad == "system_one_local_acotado")
            .expect("capacidad system one");
        assert_eq!(capacidad.estado, CapabilityEstado::Medido);
        let afirmaciones = report.explanation.afirmaciones.join("\n");
        assert!(
            afirmaciones.contains("System 2 no fue llamado"),
            "{afirmaciones}"
        );
    }

    // Sin espera anómala el recorrido falla cerrado: completar
    // dentro de la ventana no produce candidato ni explicación.
    #[test]
    fn sin_timeout_falla_cerrado() {
        let (capsule, refs) = capsule_and_refs();
        let case = caso(capsule.revision, &refs);
        let double = double_responde();
        let input = input_con(
            observations(true),
            capsule,
            case,
            Arc::new(simulated_partial()),
            FuenteKind::DobleEtiquetado,
            Some(&double),
            None,
        );
        assert_eq!(run_capstone(input).err(), Some(JourneyError::SinDeteccion));
        assert_eq!(double.calls(), 0);
    }
}
