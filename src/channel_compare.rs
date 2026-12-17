//! Comparación de recorridos UAT por canal (BEG-011): la misma
//! operación probada por caminos independientes —ratón, teclado y
//! agente— sin que el éxito de un canal oculte el bloqueo de otro.
//!
//! Modelo: un intento por canal ([`ChannelAttempt`]) conserva su
//! `intento`, `actor`, `versión` y `resultado` propios, como los
//! hechos separados de BEG-013 y con el vocabulario de resultado
//! de BEG-008 ([`crate::uat::OutcomeKind`]). Para el canal agente
//! la evidencia de herramienta es estructural, no un texto libre:
//! [`AgentToolEvidence`] distingue la herramienta **anunciada**
//! (registrada en el catálogo WebMCP de BEG-010) de la ejecución
//! **realizada** (contador de ejecuciones observado); anunciada
//! sin ejecutar jamás cuenta como éxito del canal.
//!
//! Comparación ([`compare`]): por operación produce el resultado
//! de cada canal esperado —incluidos los canales sin prueba, que
//! quedan `pendiente` aunque los demás funcionen— y discrepancias
//! tipadas: un teclado que no alcanza la operación mientras
//! ratón/agente sí es `teclado_inalcanzable`, no un fallo global
//! ni un éxito enmascarado. El `veredicto` es solo un resumen; la
//! autoridad es el estado por canal. La paridad completa (BEG-039)
//! exige todos los canales esperados acreditados en una misma
//! versión: un conjunto sin éxitos conserva el fallo o la
//! incertidumbre y la mezcla de versiones se declara, sin afirmar
//! paridad. Un intento sin evidencia queda pendiente
//! (`sin_evidencia`), distinto del fallo demostrado y del canal
//! omitido sin intento.
//!
//! Silencio (BEG-008): con `silent=true` el canal agente nunca se
//! acredita —aunque un intento declare ejecuciones, en sesión
//! silenciosa no se invocó ninguna herramienta y el canal queda
//! `pendiente_silencio`, declarado—; este módulo no invoca nada.
//!
//! El canal `lector` existe en el vocabulario para el futuro: sin
//! intento real queda `pendiente` y jamás se finge probado (la
//! locución sigue sin afirmarse, como declara BEG-009).
//!
//! Límites: este módulo compara intentos ya observados; no ejecuta
//! herramientas, no certifica recorridos humanos y no afirma
//! locución de lector.

#![allow(dead_code)]

use std::collections::{HashMap, HashSet};

use crate::evidence::json_string;
use crate::uat::{Channel as UatChannel, OutcomeKind, UatRecord};
use crate::webmcp::ToolEntry;

/// Canal de un recorrido comparados. `lector` está reservado en el
/// vocabulario: sin intento su estado es `pendiente`, no probado.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChannelKind {
    Mouse,
    Keyboard,
    Agent,
    ScreenReader,
}

impl ChannelKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ChannelKind::Mouse => "raton",
            ChannelKind::Keyboard => "teclado",
            ChannelKind::Agent => "agente",
            ChannelKind::ScreenReader => "lector",
        }
    }

    /// Vocabulario de la casa, en español o inglés.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "raton" | "mouse" => Some(ChannelKind::Mouse),
            "teclado" | "keyboard" => Some(ChannelKind::Keyboard),
            "agente" | "agent" => Some(ChannelKind::Agent),
            "lector" | "reader" | "screen_reader" | "screen-reader" => {
                Some(ChannelKind::ScreenReader)
            }
            _ => None,
        }
    }
}

/// Parsea el resultado con el vocabulario de BEG-008.
pub fn parse_outcome(value: &str) -> Option<OutcomeKind> {
    match value {
        "success" => Some(OutcomeKind::Success),
        "failure" => Some(OutcomeKind::Failure),
        "no_evidence" => Some(OutcomeKind::NoEvidence),
        _ => None,
    }
}

/// Evidencia de herramienta del canal agente: anunciada (está en el
/// catálogo) frente a ejecutada (contador observado). Solo el
/// canal agente la lleva; en los demás canales no existe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgentToolEvidence {
    pub anunciada: bool,
    pub ejecuciones: u64,
}

impl AgentToolEvidence {
    /// Desde una entrada activa del catálogo WebMCP (BEG-010): la
    /// herramienta consta anunciada; `ejecuciones` es el contador
    /// observado por el arnés, nunca el mero registro.
    pub fn from_webmcp_tool(_entry: &ToolEntry, ejecuciones: u64) -> Self {
        AgentToolEvidence {
            anunciada: true,
            ejecuciones,
        }
    }

    /// Versión estable de una herramienta del catálogo: identidad
    /// de su definición y generación (BEG-010).
    pub fn version_of(entry: &ToolEntry) -> String {
        format!("{}:{}", entry.identity, entry.generation)
    }
}

/// Un intento observado en un canal: hecho separado con identidad,
/// actor y versión propios. Nada se fusiona con otro canal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelAttempt {
    pub operacion: String,
    pub canal: ChannelKind,
    pub intento: String,
    pub actor: String,
    pub version: String,
    pub resultado: OutcomeKind,
    pub evidencia: String,
    /// Solo el canal agente; `None` en ratón/teclado/lector.
    pub herramienta: Option<AgentToolEvidence>,
}

impl ChannelAttempt {
    /// Construye un intento desde un registro UAT (BEG-008): el
    /// resultado sale del registro; el canal fino (ratón o teclado)
    /// lo declara el observador, coherente con el canal del registro
    /// (`operator` → ratón/teclado, `agent` → agente).
    pub fn from_uat_record(
        record: &UatRecord,
        canal: ChannelKind,
        operacion: &str,
        intento: &str,
        actor: &str,
        version: &str,
        evidencia: &str,
        herramienta: Option<AgentToolEvidence>,
    ) -> Result<Self, CompareError> {
        let coherent = match record.channel {
            UatChannel::Agent => canal == ChannelKind::Agent,
            UatChannel::Operator => canal == ChannelKind::Mouse || canal == ChannelKind::Keyboard,
            // Origen incierto (BEG-041): ningún canal es coherente.
            UatChannel::Uncertain => false,
        };
        if !coherent {
            return Err(CompareError::ChannelMismatch);
        }
        Ok(ChannelAttempt {
            operacion: operacion.to_string(),
            canal,
            intento: intento.to_string(),
            actor: actor.to_string(),
            version: version.to_string(),
            resultado: record.outcome,
            evidencia: evidencia.to_string(),
            herramienta,
        })
    }
}

/// Por qué no se pudo comparar: nada se descarta ni se fusiona en
/// silencio; cada defecto nombra su estructura.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompareError {
    EmptyAttempts,
    EmptyExpected,
    DuplicateExpectedChannel,
    EmptyField(&'static str),
    DuplicateAttempt,
    DuplicateChannelForOperation,
    AgentWithoutToolEvidence,
    ToolEvidenceOnNonAgent,
    ChannelMismatch,
}

impl CompareError {
    pub fn as_str(self) -> &'static str {
        match self {
            CompareError::EmptyAttempts => "sin_intentos",
            CompareError::EmptyExpected => "sin_canales_esperados",
            CompareError::DuplicateExpectedChannel => "canal_esperado_duplicado",
            CompareError::EmptyField(f) => f,
            CompareError::DuplicateAttempt => "intento_duplicado",
            CompareError::DuplicateChannelForOperation => "canal_duplicado_para_operacion",
            CompareError::AgentWithoutToolEvidence => "agente_sin_evidencia_herramienta",
            CompareError::ToolEvidenceOnNonAgent => "evidencia_herramienta_en_canal_no_agente",
            CompareError::ChannelMismatch => "canal_incoherente_con_registro_uat",
        }
    }
}

/// Estado acreditado de un canal en la comparación.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelState {
    ProbadoOk,
    ProbadoFallo,
    SinEvidencia,
    Pendiente,
    PendienteSilencio,
    AnunciadoNoEjecutado,
}

impl ChannelState {
    pub fn as_str(self) -> &'static str {
        match self {
            ChannelState::ProbadoOk => "probado_ok",
            ChannelState::ProbadoFallo => "probado_fallo",
            ChannelState::SinEvidencia => "sin_evidencia",
            ChannelState::Pendiente => "pendiente",
            ChannelState::PendienteSilencio => "pendiente_silencio",
            ChannelState::AnunciadoNoEjecutado => "anunciado_no_ejecutado",
        }
    }
}

/// Discrepancia tipada entre canales de la misma operación.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscrepancyKind {
    TecladoInalcanzable,
    RatonInalcanzable,
    AgenteNoAlcanza,
    AgenteAnunciadoNoEjecutado,
    CanalPendiente,
    AgentePendientePorSilencio,
    CanalFallido,
    CanalSinEvidencia,
    VersionesDistintas,
}

impl DiscrepancyKind {
    pub fn as_str(self) -> &'static str {
        match self {
            DiscrepancyKind::TecladoInalcanzable => "teclado_inalcanzable",
            DiscrepancyKind::RatonInalcanzable => "raton_inalcanzable",
            DiscrepancyKind::AgenteNoAlcanza => "agente_no_alcanza_operacion",
            DiscrepancyKind::AgenteAnunciadoNoEjecutado => "agente_anunciado_no_ejecutado",
            DiscrepancyKind::CanalPendiente => "canal_pendiente",
            DiscrepancyKind::AgentePendientePorSilencio => "agente_pendiente_por_silencio",
            DiscrepancyKind::CanalFallido => "canal_fallido",
            DiscrepancyKind::CanalSinEvidencia => "canal_sin_evidencia",
            DiscrepancyKind::VersionesDistintas => "versiones_distintas",
        }
    }
}

/// Una discrepancia concreta, con su canal y su detalle factual.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discrepancy {
    pub tipo: DiscrepancyKind,
    pub canal: ChannelKind,
    pub operacion: String,
    pub detalle: String,
}

impl Discrepancy {
    fn to_json(&self) -> String {
        format!(
            "{{\"tipo\":{},\"canal\":{},\"operacion\":{},\"detalle\":{}}}",
            json_string(self.tipo.as_str()),
            json_string(self.canal.as_str()),
            json_string(&self.operacion),
            json_string(&self.detalle),
        )
    }
}

/// Resultado por canal de una operación: conserva intento, actor,
/// versión, resultado y evidencia propios del intento observado;
/// sin intento, esos campos son `None` y el estado es pendiente.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelResult {
    pub canal: ChannelKind,
    pub estado: ChannelState,
    pub intento: Option<String>,
    pub actor: Option<String>,
    pub version: Option<String>,
    pub resultado: Option<OutcomeKind>,
    pub evidencia: Option<String>,
    pub herramienta_anunciada: Option<bool>,
    pub ejecuciones_herramienta: Option<u64>,
}

impl ChannelResult {
    fn pending(canal: ChannelKind, estado: ChannelState) -> Self {
        ChannelResult {
            canal,
            estado,
            intento: None,
            actor: None,
            version: None,
            resultado: None,
            evidencia: None,
            herramienta_anunciada: None,
            ejecuciones_herramienta: None,
        }
    }

    fn to_json(&self) -> String {
        let opt_str = |v: &Option<String>| match v {
            Some(s) => json_string(s),
            None => "null".to_string(),
        };
        let resultado = match &self.resultado {
            Some(r) => json_string(r.as_str()),
            None => "null".to_string(),
        };
        let anunciada = match &self.herramienta_anunciada {
            Some(b) => b.to_string(),
            None => "null".to_string(),
        };
        let ejecuciones = match &self.ejecuciones_herramienta {
            Some(n) => n.to_string(),
            None => "null".to_string(),
        };
        format!(
            "{{\"canal\":{},\"estado\":{},\"intento\":{},\"actor\":{},\"version\":{},\"resultado\":{},\"evidencia\":{},\"herramienta_anunciada\":{},\"ejecuciones_herramienta\":{}}}",
            json_string(self.canal.as_str()),
            json_string(self.estado.as_str()),
            opt_str(&self.intento),
            opt_str(&self.actor),
            opt_str(&self.version),
            resultado,
            opt_str(&self.evidencia),
            anunciada,
            ejecuciones,
        )
    }
}

/// Comparación de una operación: todos los canales esperados, en
/// el orden declarado, más sus discrepancias tipadas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationComparison {
    pub operacion: String,
    pub canales: Vec<ChannelResult>,
    pub discrepancias: Vec<Discrepancy>,
    /// Resumen: `paridad_completa` (solo todos acreditados en una
    /// misma versión), `discrepancia_teclado`, `discrepancia_raton`,
    /// `discrepancia_agente`, `versiones_distintas`,
    /// `fallo_sin_exitos`, `sin_evidencia_sin_exitos`,
    /// `con_discrepancias` o `incompleta_pendiente`.
    pub veredicto: String,
}

impl OperationComparison {
    pub fn channel(&self, canal: ChannelKind) -> Option<&ChannelResult> {
        self.canales.iter().find(|c| c.canal == canal)
    }

    fn to_json(&self) -> String {
        let canales = self
            .canales
            .iter()
            .map(|c| c.to_json())
            .collect::<Vec<_>>()
            .join(",");
        let discrepancias = self
            .discrepancias
            .iter()
            .map(|d| d.to_json())
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"operacion\":{},\"veredicto\":{},\"canales\":[{}],\"discrepancias\":[{}]}}",
            json_string(&self.operacion),
            json_string(&self.veredicto),
            canales,
            discrepancias,
        )
    }
}

/// Informe completo de la comparación.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComparisonReport {
    pub silencio: bool,
    pub canales_esperados: Vec<ChannelKind>,
    pub operaciones: Vec<OperationComparison>,
}

impl ComparisonReport {
    pub fn operation(&self, operacion: &str) -> Option<&OperationComparison> {
        self.operaciones.iter().find(|o| o.operacion == operacion)
    }

    pub fn to_json(&self) -> String {
        let canales = self
            .canales_esperados
            .iter()
            .map(|c| json_string(c.as_str()))
            .collect::<Vec<_>>()
            .join(",");
        let operaciones = self
            .operaciones
            .iter()
            .map(|o| o.to_json())
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"silencio\":{},\"canales_esperados\":[{}],\"operaciones\":[{}]}}",
            self.silencio, canales, operaciones,
        )
    }
}

/// Canales por defecto de una comparación: los tres caminos de
/// AC#1. El lector no se incluye por defecto: solo aparece como
/// esperado si la persona lo declara, y sin intento queda pendiente.
pub fn default_channels() -> Vec<ChannelKind> {
    vec![
        ChannelKind::Mouse,
        ChannelKind::Keyboard,
        ChannelKind::Agent,
    ]
}

fn validate(attempts: &[ChannelAttempt], expected: &[ChannelKind]) -> Result<(), CompareError> {
    if attempts.is_empty() {
        return Err(CompareError::EmptyAttempts);
    }
    if expected.is_empty() {
        return Err(CompareError::EmptyExpected);
    }
    let mut seen_expected = HashSet::new();
    for canal in expected {
        if !seen_expected.insert(*canal) {
            return Err(CompareError::DuplicateExpectedChannel);
        }
    }
    let mut intentos = HashSet::new();
    let mut por_operacion: HashSet<(String, ChannelKind)> = HashSet::new();
    for a in attempts {
        if a.operacion.trim().is_empty() {
            return Err(CompareError::EmptyField("operacion_vacia"));
        }
        if a.intento.trim().is_empty() {
            return Err(CompareError::EmptyField("intento_vacio"));
        }
        if a.actor.trim().is_empty() {
            return Err(CompareError::EmptyField("actor_vacio"));
        }
        if a.version.trim().is_empty() {
            return Err(CompareError::EmptyField("version_vacia"));
        }
        if a.evidencia.trim().is_empty() {
            return Err(CompareError::EmptyField("evidencia_vacia"));
        }
        match (a.canal, a.herramienta) {
            (ChannelKind::Agent, None) => return Err(CompareError::AgentWithoutToolEvidence),
            (ChannelKind::Agent, Some(_)) => {}
            (_, Some(_)) => return Err(CompareError::ToolEvidenceOnNonAgent),
            (_, None) => {}
        }
        if !intentos.insert(a.intento.clone()) {
            return Err(CompareError::DuplicateAttempt);
        }
        if !por_operacion.insert((a.operacion.clone(), a.canal)) {
            return Err(CompareError::DuplicateChannelForOperation);
        }
    }
    Ok(())
}

fn channel_result(
    canal: ChannelKind,
    attempt: Option<&ChannelAttempt>,
    silent: bool,
) -> ChannelResult {
    let Some(a) = attempt else {
        return ChannelResult::pending(canal, ChannelState::Pendiente);
    };
    let (anunciada, ejecuciones) = match a.herramienta {
        Some(h) => (Some(h.anunciada), Some(h.ejecuciones)),
        None => (None, None),
    };
    let estado = if silent && a.canal == ChannelKind::Agent {
        // En silencio no se invoca herramienta alguna (BEG-008):
        // lo declarado no se acredita como ejecutado en esta sesión.
        ChannelState::PendienteSilencio
    } else if a.canal == ChannelKind::Agent
        && a.resultado == OutcomeKind::Success
        && !matches!(a.herramienta, Some(h) if h.anunciada && h.ejecuciones > 0)
    {
        ChannelState::AnunciadoNoEjecutado
    } else {
        match a.resultado {
            OutcomeKind::Success => ChannelState::ProbadoOk,
            OutcomeKind::Failure => ChannelState::ProbadoFallo,
            OutcomeKind::NoEvidence => ChannelState::SinEvidencia,
        }
    };
    ChannelResult {
        canal: a.canal,
        estado,
        intento: Some(a.intento.clone()),
        actor: Some(a.actor.clone()),
        version: Some(a.version.clone()),
        resultado: Some(a.resultado),
        evidencia: Some(a.evidencia.clone()),
        herramienta_anunciada: anunciada,
        ejecuciones_herramienta: ejecuciones,
    }
}

fn verdict(canales: &[ChannelResult], discrepancias: &[Discrepancy]) -> String {
    // Paridad satisfactoria (BEG-039): todos los canales esperados
    // acreditados en una misma versión. Sin esa acreditación nunca
    // se afirma paridad completa.
    let todas_ok =
        !canales.is_empty() && canales.iter().all(|c| c.estado == ChannelState::ProbadoOk);
    let misma_version = canales.iter().all(|c| c.version.is_some())
        && canales.windows(2).all(|w| w[0].version == w[1].version);
    if todas_ok && misma_version {
        return "paridad_completa".to_string();
    }
    if todas_ok {
        return "versiones_distintas".to_string();
    }
    let hay_ok = canales.iter().any(|c| c.estado == ChannelState::ProbadoOk);
    if !hay_ok
        && canales
            .iter()
            .any(|c| c.estado == ChannelState::ProbadoFallo)
    {
        return "fallo_sin_exitos".to_string();
    }
    if !hay_ok
        && canales
            .iter()
            .any(|c| c.estado == ChannelState::SinEvidencia)
    {
        return "sin_evidencia_sin_exitos".to_string();
    }
    let has = |tipo: DiscrepancyKind| discrepancias.iter().any(|d| d.tipo == tipo);
    if has(DiscrepancyKind::TecladoInalcanzable) {
        "discrepancia_teclado".to_string()
    } else if has(DiscrepancyKind::RatonInalcanzable) {
        "discrepancia_raton".to_string()
    } else if has(DiscrepancyKind::AgenteAnunciadoNoEjecutado)
        || has(DiscrepancyKind::AgenteNoAlcanza)
    {
        "discrepancia_agente".to_string()
    } else if !discrepancias.is_empty()
        && discrepancias.iter().all(|d| {
            matches!(
                d.tipo,
                DiscrepancyKind::CanalPendiente
                    | DiscrepancyKind::AgentePendientePorSilencio
                    | DiscrepancyKind::CanalSinEvidencia
            )
        })
    {
        "incompleta_pendiente".to_string()
    } else {
        "con_discrepancias".to_string()
    }
}

/// Compara los intentos por operación y canal esperado. Un
/// intento en un canal no esperado es un defecto de la petición:
/// se declara (`intento_en_canal_no_esperado`), no se ignora.
pub fn compare(
    attempts: &[ChannelAttempt],
    expected: &[ChannelKind],
    silent: bool,
) -> Result<ComparisonReport, CompareError> {
    validate(attempts, expected)?;
    // Operaciones en orden de primera aparición; intentos de un
    // canal no esperado abortan (nada se pierde en silencio).
    let mut orden: Vec<String> = Vec::new();
    let mut indice: HashMap<String, usize> = HashMap::new();
    for a in attempts {
        if !expected.contains(&a.canal) {
            return Err(CompareError::EmptyField("intento_en_canal_no_esperado"));
        }
        if !indice.contains_key(&a.operacion) {
            indice.insert(a.operacion.clone(), orden.len());
            orden.push(a.operacion.clone());
        }
    }
    let mut operaciones = Vec::with_capacity(orden.len());
    for operacion in &orden {
        let mut canales: Vec<ChannelResult> = Vec::with_capacity(expected.len());
        for canal in expected {
            let intento = attempts
                .iter()
                .find(|a| a.operacion == *operacion && a.canal == *canal);
            canales.push(channel_result(*canal, intento, silent));
        }
        let mut discrepancias: Vec<Discrepancy> = Vec::new();
        for c in &canales {
            let detalle = |extra: &str| {
                format!(
                    "operacion={} canal={} estado={} {}",
                    operacion,
                    c.canal.as_str(),
                    c.estado.as_str(),
                    extra
                )
            };
            match c.estado {
                ChannelState::Pendiente => discrepancias.push(Discrepancy {
                    tipo: DiscrepancyKind::CanalPendiente,
                    canal: c.canal,
                    operacion: operacion.clone(),
                    detalle: detalle(
                        "sin intento en este canal; pendiente aunque otros canales funcionen",
                    ),
                }),
                ChannelState::PendienteSilencio => {
                    discrepancias.push(Discrepancy {
                        tipo: DiscrepancyKind::AgentePendientePorSilencio,
                        canal: c.canal,
                        operacion: operacion.clone(),
                        detalle: detalle(
                            "sesion silenciosa: herramienta no invocada ni acreditada",
                        ),
                    })
                }
                ChannelState::AnunciadoNoEjecutado => {
                    discrepancias.push(Discrepancy {
                        tipo: DiscrepancyKind::AgenteAnunciadoNoEjecutado,
                        canal: c.canal,
                        operacion: operacion.clone(),
                        detalle: detalle(
                            "herramienta anunciada sin ejecucion realizada acreditada; no cuenta como exito",
                        ),
                    })
                }
                ChannelState::ProbadoFallo => {
                    let tipo = match c.canal {
                        ChannelKind::Keyboard => DiscrepancyKind::TecladoInalcanzable,
                        ChannelKind::Mouse => DiscrepancyKind::RatonInalcanzable,
                        ChannelKind::Agent => DiscrepancyKind::AgenteNoAlcanza,
                        ChannelKind::ScreenReader => DiscrepancyKind::CanalFallido,
                    };
                    discrepancias.push(Discrepancy {
                        tipo,
                        canal: c.canal,
                        operacion: operacion.clone(),
                        detalle: detalle(
                            "fallo demostrado en este canal; la operacion no se acredita aqui",
                        ),
                    })
                }
                ChannelState::SinEvidencia => discrepancias.push(Discrepancy {
                    tipo: DiscrepancyKind::CanalSinEvidencia,
                    canal: c.canal,
                    operacion: operacion.clone(),
                    detalle: detalle(
                        "intento presente sin evidencia acreditada; pendiente, no fallo demostrado ni canal omitido",
                    ),
                }),
                _ => {}
            }
        }
        // Mezcla de versiones (BEG-039): con todos los canales
        // acreditados, la paridad exige una misma versión; si las
        // versiones difieren, la mezcla es la discrepancia. En
        // cualquier caso cada canal conserva su versión propia en
        // su resultado.
        if canales.iter().all(|c| c.estado == ChannelState::ProbadoOk) {
            if let Some(referencia) = canales.iter().find_map(|c| c.version.as_ref()) {
                let mut distintas: Vec<String> =
                    canales.iter().filter_map(|c| c.version.clone()).collect();
                distintas.sort();
                distintas.dedup();
                if distintas.len() > 1 {
                    for c in &canales {
                        if c.version.as_ref() != Some(referencia) {
                            discrepancias.push(Discrepancy {
                                tipo: DiscrepancyKind::VersionesDistintas,
                                canal: c.canal,
                                operacion: operacion.clone(),
                                detalle: format!(
                                    "operacion={} canal={} estado={} version={} mezcla de versiones en la operacion: {}",
                                    operacion,
                                    c.canal.as_str(),
                                    c.estado.as_str(),
                                    c.version.as_deref().unwrap_or("?"),
                                    distintas.join(", "),
                                ),
                            });
                        }
                    }
                }
            }
        }
        let veredicto = verdict(&canales, &discrepancias);
        operaciones.push(OperationComparison {
            operacion: operacion.clone(),
            canales,
            discrepancias,
            veredicto,
        });
    }
    Ok(ComparisonReport {
        silencio: silent,
        canales_esperados: expected.to_vec(),
        operaciones,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uat::{Attribution, EvidenceKind};

    fn intento(
        canal: ChannelKind,
        id: &str,
        resultado: OutcomeKind,
        herramienta: Option<AgentToolEvidence>,
    ) -> ChannelAttempt {
        ChannelAttempt {
            operacion: "exportar-png".to_string(),
            canal,
            intento: id.to_string(),
            actor: format!("actor-{id}"),
            version: format!("version-{id}"),
            resultado,
            evidencia: format!("evidencia-{id}"),
            herramienta,
        }
    }

    fn agente_ok() -> ChannelAttempt {
        intento(
            ChannelKind::Agent,
            "agente-1",
            OutcomeKind::Success,
            Some(AgentToolEvidence {
                anunciada: true,
                ejecuciones: 1,
            }),
        )
    }

    #[test]
    fn teclado_bloqueado_es_discrepancia_especifica_no_fallo_global() {
        let attempts = vec![
            intento(ChannelKind::Mouse, "raton-1", OutcomeKind::Success, None),
            intento(
                ChannelKind::Keyboard,
                "teclado-1",
                OutcomeKind::Failure,
                None,
            ),
            agente_ok(),
        ];
        let report = compare(&attempts, &default_channels(), false).unwrap();
        let op = report.operation("exportar-png").unwrap();
        assert_eq!(op.veredicto, "discrepancia_teclado");
        assert_eq!(
            op.channel(ChannelKind::Keyboard).unwrap().estado,
            ChannelState::ProbadoFallo
        );
        assert_eq!(
            op.channel(ChannelKind::Mouse).unwrap().estado,
            ChannelState::ProbadoOk
        );
        assert_eq!(
            op.channel(ChannelKind::Agent).unwrap().estado,
            ChannelState::ProbadoOk
        );
        assert!(op.discrepancias.iter().any(|d| {
            d.tipo == DiscrepancyKind::TecladoInalcanzable && d.canal == ChannelKind::Keyboard
        }));
        // Cada canal conserva intento, actor y versión propios.
        let json = report.to_json();
        for needle in [
            "\"intento\":\"raton-1\"",
            "teclado-1",
            "agente-1",
            "version-raton-1",
            "version-teclado-1",
            "version-agente-1",
            "actor-raton-1",
            "\"herramienta_anunciada\":true",
            "\"ejecuciones_herramienta\":1",
            "\"herramienta_anunciada\":null",
        ] {
            assert!(json.contains(needle), "falta {needle} en {json}");
        }
    }

    #[test]
    fn canal_sin_prueba_queda_pendiente_aunque_otros_funcionen() {
        let attempts = vec![
            intento(ChannelKind::Mouse, "raton-1", OutcomeKind::Success, None),
            agente_ok(),
        ];
        let report = compare(&attempts, &default_channels(), false).unwrap();
        let op = report.operation("exportar-png").unwrap();
        let teclado = op.channel(ChannelKind::Keyboard).unwrap();
        assert_eq!(teclado.estado, ChannelState::Pendiente);
        assert_eq!(teclado.intento, None);
        assert_eq!(teclado.actor, None);
        assert!(op.discrepancias.iter().any(|d| {
            d.tipo == DiscrepancyKind::CanalPendiente && d.canal == ChannelKind::Keyboard
        }));
        assert_eq!(op.veredicto, "incompleta_pendiente");
    }

    #[test]
    fn anunciada_no_ejecutada_no_cuenta_como_exito_del_agente() {
        for herramienta in [
            AgentToolEvidence {
                anunciada: true,
                ejecuciones: 0,
            },
            AgentToolEvidence {
                anunciada: false,
                ejecuciones: 0,
            },
        ] {
            let attempts = vec![
                intento(ChannelKind::Mouse, "raton-1", OutcomeKind::Success, None),
                intento(
                    ChannelKind::Keyboard,
                    "teclado-1",
                    OutcomeKind::Success,
                    None,
                ),
                intento(
                    ChannelKind::Agent,
                    "agente-1",
                    OutcomeKind::Success,
                    Some(herramienta),
                ),
            ];
            let report = compare(&attempts, &default_channels(), false).unwrap();
            let op = report.operation("exportar-png").unwrap();
            assert_eq!(
                op.channel(ChannelKind::Agent).unwrap().estado,
                ChannelState::AnunciadoNoEjecutado
            );
            assert!(op
                .discrepancias
                .iter()
                .any(|d| { d.tipo == DiscrepancyKind::AgenteAnunciadoNoEjecutado }));
            assert_ne!(op.veredicto, "paridad_completa");
        }
    }

    #[test]
    fn tras_corregir_el_foco_los_tres_canales_quedan_probados() {
        let mut attempts = vec![
            intento(ChannelKind::Mouse, "raton-1", OutcomeKind::Success, None),
            intento(
                ChannelKind::Keyboard,
                "teclado-1",
                OutcomeKind::Success,
                None,
            ),
            agente_ok(),
        ];
        // Tras corregir se repiten los tres en la misma versión
        // corregida: solo ahí cabe paridad completa (BEG-039).
        for attempt in &mut attempts {
            attempt.version = "formulario-corregido-v1".to_string();
        }
        let report = compare(&attempts, &default_channels(), false).unwrap();
        let op = report.operation("exportar-png").unwrap();
        assert_eq!(op.veredicto, "paridad_completa");
        assert!(op.discrepancias.is_empty(), "{:?}", op.discrepancias);
        assert!(op
            .canales
            .iter()
            .all(|c| c.estado == ChannelState::ProbadoOk));
    }

    #[test]
    fn en_silencio_el_agente_queda_pendiente_y_no_probado() {
        let attempts = vec![
            intento(ChannelKind::Mouse, "raton-1", OutcomeKind::Success, None),
            intento(
                ChannelKind::Keyboard,
                "teclado-1",
                OutcomeKind::Success,
                None,
            ),
            agente_ok(),
        ];
        let report = compare(&attempts, &default_channels(), true).unwrap();
        let op = report.operation("exportar-png").unwrap();
        assert_eq!(
            op.channel(ChannelKind::Agent).unwrap().estado,
            ChannelState::PendienteSilencio
        );
        assert!(op.discrepancias.iter().any(|d| {
            d.tipo == DiscrepancyKind::AgentePendientePorSilencio && d.canal == ChannelKind::Agent
        }));
        assert_ne!(op.veredicto, "paridad_completa");
        assert!(report.to_json().contains(r#""silencio":true"#));
    }

    #[test]
    fn lector_sin_intento_queda_pendiente_no_fingido() {
        let mut expected = default_channels();
        expected.push(ChannelKind::ScreenReader);
        let attempts = vec![
            intento(ChannelKind::Mouse, "raton-1", OutcomeKind::Success, None),
            intento(
                ChannelKind::Keyboard,
                "teclado-1",
                OutcomeKind::Success,
                None,
            ),
            agente_ok(),
        ];
        let report = compare(&attempts, &expected, false).unwrap();
        let lector = report
            .operation("exportar-png")
            .unwrap()
            .channel(ChannelKind::ScreenReader)
            .unwrap();
        assert_eq!(lector.estado, ChannelState::Pendiente);
        assert_eq!(lector.intento, None);
    }

    #[test]
    fn validaciones_no_fusionan_en_silencio() {
        // Agente sin evidencia de herramienta.
        let sin_herramienta = vec![intento(
            ChannelKind::Agent,
            "agente-1",
            OutcomeKind::Success,
            None,
        )];
        assert_eq!(
            compare(&sin_herramienta, &default_channels(), false),
            Err(CompareError::AgentWithoutToolEvidence)
        );
        // Herramienta en un canal que no es agente.
        let con_herramienta = vec![intento(
            ChannelKind::Keyboard,
            "teclado-1",
            OutcomeKind::Success,
            Some(AgentToolEvidence {
                anunciada: true,
                ejecuciones: 1,
            }),
        )];
        assert_eq!(
            compare(&con_herramienta, &default_channels(), false),
            Err(CompareError::ToolEvidenceOnNonAgent)
        );
        // Dos intentos del mismo canal para la misma operación.
        let duplicado_canal = vec![
            intento(ChannelKind::Mouse, "raton-1", OutcomeKind::Success, None),
            intento(ChannelKind::Mouse, "raton-2", OutcomeKind::Failure, None),
        ];
        assert_eq!(
            compare(&duplicado_canal, &default_channels(), false),
            Err(CompareError::DuplicateChannelForOperation)
        );
        // Mismo intento en dos canales.
        let duplicado_intento = vec![
            intento(ChannelKind::Mouse, "mismo-1", OutcomeKind::Success, None),
            intento(ChannelKind::Keyboard, "mismo-1", OutcomeKind::Success, None),
        ];
        assert_eq!(
            compare(&duplicado_intento, &default_channels(), false),
            Err(CompareError::DuplicateAttempt)
        );
        // Actor vacío.
        let mut sin_actor = intento(ChannelKind::Mouse, "raton-1", OutcomeKind::Success, None);
        sin_actor.actor = "  ".to_string();
        assert_eq!(
            compare(&[sin_actor], &default_channels(), false),
            Err(CompareError::EmptyField("actor_vacio"))
        );
        assert_eq!(
            compare(&[], &default_channels(), false),
            Err(CompareError::EmptyAttempts)
        );
    }

    #[test]
    fn compone_registro_uat_y_herramienta_webmcp() {
        let record = UatRecord {
            step_id: "exportar",
            channel: UatChannel::Operator,
            attribution: Attribution::Autonomous,
            outcome: OutcomeKind::Success,
            evidence_present: vec![EvidenceKind::Screen],
            evidence_satisfied: true,
            hints_emitted_before: 0,
            turn_generation: None,
            turn_seq: None,
        };
        let teclado = ChannelAttempt::from_uat_record(
            &record,
            ChannelKind::Keyboard,
            "exportar-png",
            "teclado-1",
            "persona-1",
            "formulario-corregido-v1",
            "foco y Enter acreditan la exportación",
            None,
        )
        .unwrap();
        assert_eq!(teclado.resultado, OutcomeKind::Success);
        // Un registro operator no puede presentarse como agente.
        assert_eq!(
            ChannelAttempt::from_uat_record(
                &record,
                ChannelKind::Agent,
                "exportar-png",
                "agente-1",
                "agente-1",
                "v1",
                "evidencia",
                None,
            ),
            Err(CompareError::ChannelMismatch)
        );

        let tool = ToolEntry {
            name: "exportar_png".to_string(),
            kind: "imperative".to_string(),
            origin: "http://127.0.0.1:18021".to_string(),
            frame: "principal".to_string(),
            description: "Exporta PNG (ensayo)".to_string(),
            params: Vec::new(),
            effects: Vec::new(),
            effects_status: "unknown".to_string(),
            form_id: String::new(),
            form_name: String::new(),
            form_linked: false,
            identity: "0123456789abcdef".to_string(),
            generation: 3,
            invalid_reason: None,
        };
        let evidencia = AgentToolEvidence::from_webmcp_tool(&tool, 2);
        assert!(evidencia.anunciada && evidencia.ejecuciones == 2);
        assert_eq!(AgentToolEvidence::version_of(&tool), "0123456789abcdef:3");
    }

    #[test]
    fn sin_exitos_nunca_afirma_paridad() {
        // Todos en fallo demostrado: se conserva el fallo (BEG-039).
        let attempts = vec![
            intento(ChannelKind::Mouse, "raton-1", OutcomeKind::Failure, None),
            intento(
                ChannelKind::Keyboard,
                "teclado-1",
                OutcomeKind::Failure,
                None,
            ),
            intento(
                ChannelKind::Agent,
                "agente-1",
                OutcomeKind::Failure,
                Some(AgentToolEvidence {
                    anunciada: true,
                    ejecuciones: 0,
                }),
            ),
        ];
        let report = compare(&attempts, &default_channels(), false).unwrap();
        let op = report.operation("exportar-png").unwrap();
        assert_eq!(op.veredicto, "fallo_sin_exitos");
        assert_eq!(op.discrepancias.len(), 3);

        // Todos sin evidencia: incertidumbre pendiente, no fallo.
        let attempts = vec![
            intento(ChannelKind::Mouse, "raton-1", OutcomeKind::NoEvidence, None),
            intento(
                ChannelKind::Keyboard,
                "teclado-1",
                OutcomeKind::NoEvidence,
                None,
            ),
            intento(
                ChannelKind::Agent,
                "agente-1",
                OutcomeKind::NoEvidence,
                Some(AgentToolEvidence {
                    anunciada: true,
                    ejecuciones: 0,
                }),
            ),
        ];
        let report = compare(&attempts, &default_channels(), false).unwrap();
        let op = report.operation("exportar-png").unwrap();
        assert_eq!(op.veredicto, "sin_evidencia_sin_exitos");
        assert!(op
            .discrepancias
            .iter()
            .all(|d| d.tipo == DiscrepancyKind::CanalSinEvidencia));
    }

    #[test]
    fn mezcla_versiones_no_es_paridad_aunque_todo_ok() {
        // intento() da a cada canal una versión propia distinta:
        // acreditados pero en versiones distintas no hay paridad.
        let attempts = vec![
            intento(ChannelKind::Mouse, "raton-1", OutcomeKind::Success, None),
            intento(
                ChannelKind::Keyboard,
                "teclado-1",
                OutcomeKind::Success,
                None,
            ),
            agente_ok(),
        ];
        let report = compare(&attempts, &default_channels(), false).unwrap();
        let op = report.operation("exportar-png").unwrap();
        assert_eq!(op.veredicto, "versiones_distintas");
        assert!(op
            .discrepancias
            .iter()
            .any(|d| d.tipo == DiscrepancyKind::VersionesDistintas));
        assert!(op
            .canales
            .iter()
            .all(|c| c.estado == ChannelState::ProbadoOk));
    }
}
