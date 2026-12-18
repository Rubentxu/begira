//! Recorrido de aceptación (UAT) y atribución por actor (BEG-008):
//! «conservar el intento autónomo antes de que el agente ayude».
//!
//! Modelo: un **caso** ([`CaseDef`]) declara objetivo, canal,
//! condición esperada por paso y evidencia mínima. El **recorrido**
//! ([`UatRun`]) compone la guía local de BEG-004 ([`Guide`]: pasos,
//! condiciones sobre pantalla BEG-002 y avisos BEG-003) sin
//! duplicarla: la guía acredita *qué* se cumplió en pantalla; este
//! módulo registra *quién* lo hizo y con qué ayuda, y evalúa el
//! resultado separando éxito, fallo y falta de evidencia por canal.
//!
//! Atribución (es del registro, nunca una certificación: fuera de
//! alcance certificar un recorrido humano por automatización):
//! - `autonomous`: el paso se acreditó antes de cualquier petición
//!   de ayuda. Es el intento original de la persona.
//! - `assisted`: tras pedir ayuda de tipo pista, la persona sigue
//!   ejecutando (canal `operator`).
//! - `delegated`: ejecuta el agente **con recibo**: solo se
//!   acredita si hay un efecto de turno reconciliado aplicado
//!   (BEG-022, notificado con [`UatRun::note_turn_effect_applied`])
//!   ligado al paso; el registro enlaza entonces paso, generación
//!   y secuencia del turno. El enlace se fija al **despachar** el
//!   efecto ([`UatRun::note_turn_effect_dispatched`], BEG-075):
//!   sesión de recorrido, paso vigente, turno y frontera de
//!   evidencia (cursor de avisos) quedan registrados antes de que
//!   el efecto produzca pantalla, y la atribución se lee de ese
//!   registro al acreditar — consultar la guía antes o después
//!   del acuse ya no mueve el recibo de paso. Un acuse tardío
//!   eleva su propio paso si quedó `uncertain` aguardando actor
//!   y se procesa una sola vez; nunca acredita el paso siguiente.
//!   Pedir la delegación no acredita nada por sí solo: sin
//!   ejecución no suma acciones (`actions_emitted` a cero) ni
//!   atribuye el paso al agente, y el efecto observado sin actor
//!   probado queda `uncertain` (canal `uncertain`), nunca asignado
//!   al agente por defecto.
//! Pedir ayuda **congela el tramo autónomo**: [`UatRun::request_help`]
//! captura la lista de pasos autónomos ya acreditados
//! (`autonomous_prefix`/`preserved_through`) y ningún registro
//! posterior la altera, aunque el recorrido se complete con ayuda.
//! En `serve`, la petición incorpora antes los eventos pendientes
//! (evaluación completa) para que el corte no dependa de que
//! alguien haya leído el informe previamente (BEG-041).
//!
//! Gesto observado (BEG-088): cada paso del informe separa
//! actor, medio y gesto ([`ObservedGesture`]) en vez de
//! reducirlos a la única cadena `channel`. La terminal se
//! conserva como medio de la captura; el gesto de la persona
//! que teclea en ella es `teclado`, el delegado con recibo es
//! `agente`, y el efecto sin actor probado no aporta gesto
//! (`gesto: null`): sin gesto observado no hay acción única
//! que repetir después.
//!
//! Silencio: en un caso `silent` no se emite ninguna pista ni
//! ninguna acción. Las vistas ocultan propuesta e pista, pedir
//! ayuda queda bloqueado (contado en `blocked_help_requests`, sin
//! cambiar la atribución) y los contadores `hints_emitted` /
//! `actions_emitted` permanecen a cero: es demostrable por el
//! informe y por las propias respuestas.
//!
//! Evaluación: cada paso del caso queda clasificado en éxito,
//! fallo (la pantalla contradice la condición: veredicto
//! `not_satisfied` de la guía) o falta de evidencia (sin eventos ni
//! líneas que acrediten, o sin la evidencia mínima declarada: un
//! hueco a mitad de recorrido jamás cuenta como éxito). El informe
//! conserva los registros paso a paso, el tramo autónomo inicial y
//! los contadores por canal (`operator`/`agent`/`uncertain`).
//!
//! Límites declarados: autónomo/asistido nacen de lo declarado en
//! las peticiones de ayuda al supervisor (mismo socket `0600` que
//! el resto de rutas), mientras que `delegated` exige además el
//! recibo de turno anotado por `serve` (efecto reconciliado
//! aplicado, BEG-041) y lo acredita solo para el siguiente paso
//! acreditado; este módulo no comprueba quién tecleó fuera del
//! turno —la entrada local nunca entra en Begira, como en
//! BEG-004— y nada de lo que registra certifica por sí solo un
//! recorrido humano.

// Parte de la superficie (getters del informe) la ejercitan los
// tests internos y `serve`; se acota el silencio a este módulo,
// como en `correlation`/`evidence`.
#![allow(dead_code)]

use std::collections::BTreeMap;

use crate::evidence::json_string;
use crate::guide::{Guide, GuideStartError, GuideView};
use crate::notice::{EventKind, NoticeEvent};
use crate::screen::quoted;

/// Canal de ejecución de un paso: quién ejecuta materialmente.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    /// La persona usuaria en su terminal.
    Operator,
    /// El agente (vía el turno revocable de BEG-022).
    Agent,
    /// Efecto observado sin actor probado (BEG-041): no se
    /// asigna ni a la persona ni al agente por defecto.
    Uncertain,
}

impl Channel {
    pub fn as_str(self) -> &'static str {
        match self {
            Channel::Operator => "operator",
            Channel::Agent => "agent",
            Channel::Uncertain => "uncertain",
        }
    }

    /// Vocabulario declarable al crear el caso: el canal
    /// `uncertain` es solo del registro, nunca se declara.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "operator" => Some(Channel::Operator),
            "agent" => Some(Channel::Agent),
            _ => None,
        }
    }

    /// Actor del gesto observado (BEG-088), incluido el registro
    /// `uncertain`: a diferencia de [`Channel::parse`], sí acepta
    /// `uncertain`, porque un gesto observado puede constatar que
    /// el actor no quedó probado sin inventar uno.
    pub fn parse_actor(value: &str) -> Option<Self> {
        match value {
            "operator" => Some(Channel::Operator),
            "agent" => Some(Channel::Agent),
            "uncertain" => Some(Channel::Uncertain),
            _ => None,
        }
    }
}

/// Atribución de un paso acreditado según la ayuda pedida hasta ese
/// momento y, para `Delegated`, el recibo de turno que lo acredita
/// (BEG-041). La transición es de una sola dirección: una vez
/// pedida ayuda, ningún paso posterior vuelve a `Autonomous`.
/// `Uncertain` conserva el origen de un efecto acreditado sin
/// actor probado tras una petición delegada sin recibo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attribution {
    Autonomous,
    Assisted,
    Delegated,
    Uncertain,
}

impl Attribution {
    pub fn as_str(self) -> &'static str {
        match self {
            Attribution::Autonomous => "autonomous",
            Attribution::Assisted => "assisted",
            Attribution::Delegated => "delegated",
            Attribution::Uncertain => "uncertain",
        }
    }

    /// Canal que ejecuta bajo esta atribución.
    pub fn channel(self) -> Channel {
        match self {
            Attribution::Autonomous | Attribution::Assisted => Channel::Operator,
            Attribution::Delegated => Channel::Agent,
            Attribution::Uncertain => Channel::Uncertain,
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "autonomous" => Some(Attribution::Autonomous),
            "assisted" => Some(Attribution::Assisted),
            "delegated" => Some(Attribution::Delegated),
            "uncertain" => Some(Attribution::Uncertain),
            _ => None,
        }
    }
}

/// Medio en el que ocurre la acción observada (BEG-088): la
/// superficie, separada del actor y del gesto. La captura UAT
/// nace en la terminal de Begira, así que `terminal` se conserva
/// como medio —nunca como gesto—; los gestos sobre páginas web
/// observados por el arnés (BEG-011) ocurren en la `web`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Medium {
    /// La terminal (PTY) de la persona o del agente.
    Terminal,
    /// Una página web en el navegador.
    Web,
}

impl Medium {
    pub fn as_str(self) -> &'static str {
        match self {
            Medium::Terminal => "terminal",
            Medium::Web => "web",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "terminal" => Some(Medium::Terminal),
            "web" => Some(Medium::Web),
            _ => None,
        }
    }
}

/// Gesto material con el que el actor ejerció la acción
/// (BEG-088): el vocabulario fino de BEG-011 (`raton`/`teclado`/
/// `agente`/`lector`), separado del actor que lo ejerce y del
/// medio en el que ocurre. Escribir en la terminal es el gesto
/// `teclado` en el medio `terminal`; pulsar Tab+Enter en una
/// página es el mismo gesto `teclado` en el medio `web`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    Keyboard,
    Mouse,
    AgentTool,
    ScreenReader,
}

impl Gesture {
    pub fn as_str(self) -> &'static str {
        match self {
            Gesture::Keyboard => "teclado",
            Gesture::Mouse => "raton",
            Gesture::AgentTool => "agente",
            Gesture::ScreenReader => "lector",
        }
    }

    /// Vocabulario de la casa, en español o inglés.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "teclado" | "keyboard" => Some(Gesture::Keyboard),
            "raton" | "mouse" => Some(Gesture::Mouse),
            "agente" | "agent" => Some(Gesture::AgentTool),
            "lector" | "reader" | "screen_reader" | "screen-reader" => {
                Some(Gesture::ScreenReader)
            }
            _ => None,
        }
    }
}

/// El gesto observado de un paso, separado en sus tres ejes
/// (BEG-088): quién (`actor`: la persona —`operator`—, el agente
/// o `uncertain` sin actor probado), dónde (`medio`: terminal o
/// web) y con qué gesto material (`gesto`). `gesto: None` declara
/// que no hay un gesto único observado que repetir: sin gesto no
/// hay regresión que ejercer, nunca un verde por defecto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObservedGesture {
    pub actor: Channel,
    pub medio: Medium,
    pub gesto: Option<Gesture>,
}

impl ObservedGesture {
    /// Derivación desde el canal de registro UAT: la captura en
    /// terminal ejercida por la persona es gesto de teclado en
    /// la terminal; la delegada con recibo es gesto de agente en
    /// la terminal; el efecto sin actor probado no aporta gesto.
    pub fn from_uat_channel(channel: Channel) -> Self {
        match channel {
            Channel::Operator => ObservedGesture {
                actor: Channel::Operator,
                medio: Medium::Terminal,
                gesto: Some(Gesture::Keyboard),
            },
            Channel::Agent => ObservedGesture {
                actor: Channel::Agent,
                medio: Medium::Terminal,
                gesto: Some(Gesture::AgentTool),
            },
            Channel::Uncertain => ObservedGesture {
                actor: Channel::Uncertain,
                medio: Medium::Terminal,
                gesto: None,
            },
        }
    }

    /// Derivación única desde la cadena histórica de canal de un
    /// hallazgo guardado (`channel` de BEG-025 y su vocabulario
    /// extendido de BEG-026/BEG-059). Regla: `operator`/`agent`/
    /// `uncertain` son actores en la terminal; `teclado`/`raton`/
    /// `agente`/`lector` son gestos en la web ejercidos por la
    /// persona (salvo `agente`, por el agente); `terminal` se
    /// conserva como medio —no como gesto— con actor persona y
    /// gesto de teclado. Un canal desconocido no inventa gesto:
    /// actor `uncertain` y `gesto: None`.
    pub fn from_channel_str(channel: &str) -> Self {
        match channel {
            "operator" | "terminal" => ObservedGesture::from_uat_channel(Channel::Operator),
            "agent" => ObservedGesture::from_uat_channel(Channel::Agent),
            "uncertain" => ObservedGesture::from_uat_channel(Channel::Uncertain),
            "teclado" | "keyboard" => ObservedGesture {
                actor: Channel::Operator,
                medio: Medium::Web,
                gesto: Some(Gesture::Keyboard),
            },
            "raton" | "mouse" => ObservedGesture {
                actor: Channel::Operator,
                medio: Medium::Web,
                gesto: Some(Gesture::Mouse),
            },
            "agente" => ObservedGesture {
                actor: Channel::Agent,
                medio: Medium::Web,
                gesto: Some(Gesture::AgentTool),
            },
            "lector" | "reader" | "screen_reader" | "screen-reader" => ObservedGesture {
                actor: Channel::Operator,
                medio: Medium::Web,
                gesto: Some(Gesture::ScreenReader),
            },
            _ => ObservedGesture {
                actor: Channel::Uncertain,
                medio: Medium::Terminal,
                gesto: None,
            },
        }
    }

    /// Los tres ejes como fragmentos JSON (`actor`, `medio`,
    /// `gesto`; este último `null` si no hubo gesto observado).
    pub(crate) fn fields_json(&self) -> (String, String, String) {
        let gesto = match self.gesto {
            Some(g) => quoted(g.as_str()),
            None => "null".to_string(),
        };
        (
            quoted(self.actor.as_str()),
            quoted(self.medio.as_str()),
            gesto,
        )
    }
}

/// Resultado de evaluar un paso: los tres cajones de AC#3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutcomeKind {
    Success,
    Failure,
    NoEvidence,
}

impl OutcomeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            OutcomeKind::Success => "success",
            OutcomeKind::Failure => "failure",
            OutcomeKind::NoEvidence => "no_evidence",
        }
    }
}

/// Clase de evidencia que un paso puede acreditar y que el caso
/// puede exigir como mínima. Son exactamente las dos entradas que
/// la guía consume (BEG-002/BEG-003): ninguna otra se inventa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvidenceKind {
    /// Líneas de pantalla que acreditan la condición.
    Screen,
    /// Avisos de fin de comando (BEG-003) recibidos en el recorrido.
    Notice,
}

impl EvidenceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            EvidenceKind::Screen => "screen",
            EvidenceKind::Notice => "notice",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "screen" => Some(EvidenceKind::Screen),
            "notice" => Some(EvidenceKind::Notice),
            _ => None,
        }
    }
}

/// Parsea la lista `screen,notice` del parámetro `evidence`
/// (sin espacios; duplicados tolerados y eliminados conservando el
/// orden). `Err(())` ante cualquier clase desconocida o lista vacía.
pub fn parse_evidence_list(value: &str) -> Result<Vec<EvidenceKind>, ()> {
    let mut out: Vec<EvidenceKind> = Vec::new();
    for part in value.split(',') {
        let kind = EvidenceKind::parse(part).ok_or(())?;
        if !out.contains(&kind) {
            out.push(kind);
        }
    }
    if out.is_empty() {
        Err(())
    } else {
        Ok(out)
    }
}

/// Tipo de ayuda que se puede pedir durante el recorrido.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpKind {
    /// Pista para la persona, que sigue ejecutando (asistido).
    Assisted,
    /// Delegar la ejecución en el agente (delegado).
    Delegated,
}

impl HelpKind {
    pub fn as_str(self) -> &'static str {
        match self {
            HelpKind::Assisted => "assisted",
            HelpKind::Delegated => "delegated",
        }
    }

    /// Acepta el vocabulario de la casa: `assisted`/`hint` y
    /// `delegated`/`agent`.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "assisted" | "hint" => Some(HelpKind::Assisted),
            "delegated" | "agent" => Some(HelpKind::Delegated),
            _ => None,
        }
    }
}

/// Un paso del caso: id (el mismo de la guía BEG-004), canal
/// declarado para el caso y condición esperada legible.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaseStep {
    pub id: &'static str,
    pub channel: Channel,
    pub condition: String,
}

impl CaseStep {
    fn to_json(&self) -> String {
        format!(
            "{{\"id\":{},\"channel\":{},\"condition\":{}}}",
            quoted(self.id),
            quoted(self.channel.as_str()),
            quoted(&self.condition),
        )
    }
}

/// Definición del caso UAT (AC#1): objetivo, canal, condición
/// esperada por paso, evidencia mínima y modo silencio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaseDef {
    pub journey: String,
    pub objective: String,
    pub channel: Channel,
    pub steps: Vec<CaseStep>,
    pub min_evidence: Vec<EvidenceKind>,
    pub silent: bool,
}

impl CaseDef {
    fn to_json(&self) -> String {
        let steps = self
            .steps
            .iter()
            .map(|s| s.to_json())
            .collect::<Vec<_>>()
            .join(",");
        let evidence = self
            .min_evidence
            .iter()
            .map(|e| quoted(e.as_str()))
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"journey\":{},\"objective\":{},\"channel\":{},\"silent\":{},\"min_evidence\":[{}],\"steps\":[{}]}}",
            quoted(&self.journey),
            quoted(&self.objective),
            quoted(self.channel.as_str()),
            self.silent,
            evidence,
            steps,
        )
    }
}

/// Opciones del caso al crear el recorrido. Por defecto: canal del
/// operador, evidencia mínima `screen` (la propia condición de la
/// guía la aporta) y modo no silencioso.
#[derive(Clone, Debug)]
pub struct CaseOptions {
    pub channel: Channel,
    pub min_evidence: Vec<EvidenceKind>,
    pub silent: bool,
}

impl Default for CaseOptions {
    fn default() -> Self {
        CaseOptions {
            channel: Channel::Operator,
            min_evidence: vec![EvidenceKind::Screen],
            silent: false,
        }
    }
}

/// Por qué no se pudo crear el recorrido: los mismos motivos que
/// la guía (recorrido desconocido, carpeta ausente/inválida).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UatStartError {
    Guide(GuideStartError),
}

impl UatStartError {
    pub fn as_str(self) -> &'static str {
        match self {
            UatStartError::Guide(e) => e.as_str(),
        }
    }
}

/// Registro de un paso acreditado por la guía durante el recorrido,
/// con su atribución y la evidencia presente al acreditarlo. Si la
/// evidencia mínima no se cumplía, el resultado es `no_evidence`
/// (conservado como tal; nunca se asciende a éxito en silencio).
/// En un paso `delegated`, `turn_generation`/`turn_seq` enlazan el
/// registro con el recibo del turno que lo acreditó (BEG-041);
/// en el resto son `null`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UatRecord {
    pub step_id: &'static str,
    pub channel: Channel,
    pub attribution: Attribution,
    pub outcome: OutcomeKind,
    pub evidence_present: Vec<EvidenceKind>,
    pub evidence_satisfied: bool,
    pub hints_emitted_before: u64,
    pub turn_generation: Option<u64>,
    pub turn_seq: Option<u64>,
}

fn opt_u64(v: &Option<u64>) -> String {
    match v {
        Some(n) => n.to_string(),
        None => "null".to_string(),
    }
}

impl UatRecord {
    fn to_json(&self) -> String {
        let evidence = self
            .evidence_present
            .iter()
            .map(|e| quoted(e.as_str()))
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"step_id\":{},\"channel\":{},\"attribution\":{},\"outcome\":{},\"evidence_present\":[{}],\"evidence_satisfied\":{},\"hints_emitted_before\":{},\"turn_generation\":{},\"turn_seq\":{}}}",
            quoted(self.step_id),
            quoted(self.channel.as_str()),
            quoted(self.attribution.as_str()),
            quoted(self.outcome.as_str()),
            evidence,
            self.evidence_satisfied,
            self.hints_emitted_before,
            opt_u64(&self.turn_generation),
            opt_u64(&self.turn_seq),
        )
    }
}

fn opt_static(v: &Option<&'static str>) -> String {
    match v {
        Some(s) => quoted(s),
        None => "null".to_string(),
    }
}

fn records_json(records: &[UatRecord]) -> String {
    records
        .iter()
        .map(|r| r.to_json())
        .collect::<Vec<_>>()
        .join(",")
}

fn prefix_json(prefix: &[&'static str]) -> String {
    prefix
        .iter()
        .map(|s| quoted(s))
        .collect::<Vec<_>>()
        .join(",")
}

/// Vista del recorrido en un instante: la del paso actual (con la
/// propuesta de la guía, salvo en silencio) más el registro, el
/// tramo autónomo preservado y los contadores de emisión. En
/// silencio `proposal` e `hint` son siempre `null`.
#[derive(Clone, Debug)]
pub struct UatView {
    pub case: CaseDef,
    pub status: String,
    pub verdict: String,
    pub verdict_reason: String,
    pub step_id: Option<&'static str>,
    pub proposal: Option<&'static str>,
    pub hint: Option<String>,
    /// Atribución vigente para los pasos que se acrediten desde ahora.
    pub attribution: Attribution,
    pub records: Vec<UatRecord>,
    pub preserved_through: Option<&'static str>,
    pub autonomous_prefix: Vec<&'static str>,
    pub hints_emitted: u64,
    pub actions_emitted: u64,
    pub blocked_help_requests: u64,
    /// Peticiones de delegación registradas (BEG-041): la petición
    /// sola no acredita; las acciones acreditadas van en
    /// `actions_emitted`.
    pub delegated_requests: u64,
    pub delegated_pending: bool,
}

impl UatView {
    pub fn to_json(&self) -> String {
        let proposal = match &self.proposal {
            Some(p) => quoted(p),
            None => "null".to_string(),
        };
        let hint = match &self.hint {
            Some(h) => quoted(h),
            None => "null".to_string(),
        };
        format!(
            "{{\"case\":{},\"status\":{},\"verdict\":{},\"verdict_reason\":{},\"step_id\":{},\"proposal\":{},\"hint\":{},\"attribution\":{},\"records\":[{}],\"preserved_through\":{},\"autonomous_prefix\":[{}],\"hints_emitted\":{},\"actions_emitted\":{},\"blocked_help_requests\":{},\"delegated_requests\":{},\"delegated_pending\":{}}}",
            self.case.to_json(),
            json_string(&self.status),
            json_string(&self.verdict),
            json_string(&self.verdict_reason),
            opt_static(&self.step_id),
            proposal,
            hint,
            json_string(self.attribution.as_str()),
            records_json(&self.records),
            opt_static(&self.preserved_through),
            prefix_json(&self.autonomous_prefix),
            self.hints_emitted,
            self.actions_emitted,
            self.blocked_help_requests,
            self.delegated_requests,
            self.delegated_pending,
        )
    }
}

/// Resultado de pedir ayuda: qué se emitió (pista asistida) o se
/// registró sin emitir (petición delegada, BEG-041; o bloqueo en
/// silencio) y la vista resultante. `None` en el recorrido cuando
/// ya está en estado terminal.
#[derive(Clone, Debug)]
pub struct HelpOutcome {
    pub kind: HelpKind,
    pub emitted: bool,
    pub hint: Option<String>,
    pub view: UatView,
}

/// Clasificación final de un paso del caso en el informe (AC#3):
/// éxito, fallo o falta de evidencia, con su canal. Los pasos sin
/// registro ni observación quedan `no_evidence` del canal del caso.
/// El gesto observado viaja separado en actor/medio/gesto
/// (`gesto_observado`, BEG-088): el canal histórico se conserva
/// por compatibilidad, pero ya no es el único eje de la acción.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepOutcome {
    pub step_id: &'static str,
    pub channel: Channel,
    pub outcome: OutcomeKind,
    pub attribution: Option<Attribution>,
    pub reason: String,
    pub gesto_observado: ObservedGesture,
}

impl StepOutcome {
    fn to_json(&self) -> String {
        let attribution = match &self.attribution {
            Some(a) => quoted(a.as_str()),
            None => "null".to_string(),
        };
        let (actor, medio, gesto) = self.gesto_observado.fields_json();
        format!(
            "{{\"step_id\":{},\"channel\":{},\"actor\":{},\"medio\":{},\"gesto\":{},\"outcome\":{},\"attribution\":{},\"reason\":{}}}",
            quoted(self.step_id),
            quoted(self.channel.as_str()),
            actor,
            medio,
            gesto,
            quoted(self.outcome.as_str()),
            attribution,
            json_string(&self.reason),
        )
    }
}

/// Contadores de un canal en el informe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelReport {
    pub channel: Channel,
    pub success: usize,
    pub failure: usize,
    pub no_evidence: usize,
    pub steps: Vec<&'static str>,
}

impl ChannelReport {
    fn to_json(&self) -> String {
        format!(
            "{{\"channel\":{},\"success\":{},\"failure\":{},\"no_evidence\":{},\"steps\":[{}]}}",
            quoted(self.channel.as_str()),
            self.success,
            self.failure,
            self.no_evidence,
            prefix_json(&self.steps),
        )
    }
}

/// Informe/evaluación del recorrido: conserva el tramo anterior
/// (registros y prefix autónomo) aunque se complete con ayuda, y
/// separa éxito/fallo/falta de evidencia por canal (AC#3).
#[derive(Clone, Debug)]
pub struct UatReport {
    pub case: CaseDef,
    pub status: String,
    pub steps: Vec<StepOutcome>,
    pub records: Vec<UatRecord>,
    pub preserved_through: Option<&'static str>,
    pub autonomous_prefix: Vec<&'static str>,
    pub by_channel: Vec<ChannelReport>,
    pub hints_emitted: u64,
    pub actions_emitted: u64,
    pub blocked_help_requests: u64,
    /// Peticiones de delegación registradas (BEG-041), separadas
    /// de las acciones acreditadas con recibo.
    pub delegated_requests: u64,
    pub delegated_pending: bool,
    /// Hay al menos un registro y todos acreditaron la evidencia mínima.
    pub minimum_evidence_met: bool,
}

impl UatReport {
    pub fn total(&self, outcome: OutcomeKind) -> usize {
        self.steps.iter().filter(|s| s.outcome == outcome).count()
    }

    pub fn channel_report(&self, channel: Channel) -> Option<&ChannelReport> {
        self.by_channel.iter().find(|c| c.channel == channel)
    }

    pub fn step_outcome(&self, step_id: &str) -> Option<&StepOutcome> {
        self.steps.iter().find(|s| s.step_id == step_id)
    }

    pub fn to_json(&self) -> String {
        let steps = self
            .steps
            .iter()
            .map(|s| s.to_json())
            .collect::<Vec<_>>()
            .join(",");
        let by_channel = self
            .by_channel
            .iter()
            .map(|c| c.to_json())
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"case\":{},\"status\":{},\"steps\":[{}],\"records\":[{}],\"preserved_through\":{},\"autonomous_prefix\":[{}],\"by_channel\":[{}],\"hints_emitted\":{},\"actions_emitted\":{},\"blocked_help_requests\":{},\"delegated_requests\":{},\"delegated_pending\":{},\"minimum_evidence_met\":{}}}",
            self.case.to_json(),
            json_string(&self.status),
            steps,
            records_json(&self.records),
            opt_static(&self.preserved_through),
            prefix_json(&self.autonomous_prefix),
            by_channel,
            self.hints_emitted,
            self.actions_emitted,
            self.blocked_help_requests,
            self.delegated_requests,
            self.delegated_pending,
            self.minimum_evidence_met,
        )
    }
}

/// Última observación de un paso aún no acreditado (fallo declarado
/// o falta de evidencia), con el canal vigente al observarla.
#[derive(Clone, Debug)]
struct Observation {
    outcome: OutcomeKind,
    channel: Channel,
    reason: String,
}

/// Efecto de turno registrado al despacharlo (BEG-075): queda
/// ligado al paso vigente de esta sesión de recorrido, con la
/// frontera de evidencia del momento del despacho (cursor de
/// avisos ya consumido). El acuse (`applied`) lo confirma una
/// sola vez; solo entonces puede acreditar su paso como
/// `delegated`, y solo con evidencia posterior a la frontera.
#[derive(Clone, Debug, PartialEq, Eq)]
struct TurnReceipt {
    generation: u64,
    seq: u64,
    step_id: &'static str,
    frontier: u64,
    confirmed: bool,
    consumed: bool,
}

/// El recorrido: una guía de BEG-004 más el registro de atribución.
/// Vive en el supervisor (`serve`), como la guía; ningún campo
/// depende de un cliente o agente conectado.
#[derive(Debug)]
pub struct UatRun {
    case: CaseDef,
    guide: Guide,
    /// Modo base sin delegación pendiente: `Autonomous` hasta la
    /// primera pista y `Assisted` después. `Delegated` nunca es el
    /// modo base: se acredita paso a paso solo con recibo.
    mode: Attribution,
    records: Vec<UatRecord>,
    observations: BTreeMap<&'static str, Observation>,
    hints_emitted: u64,
    /// Acciones delegadas acreditadas con recibo (BEG-041).
    actions_emitted: u64,
    blocked_help_requests: u64,
    preserved_through: Option<&'static str>,
    autonomous_prefix: Vec<&'static str>,
    help_captured: bool,
    seen_notice: bool,
    /// Hay una petición delegada sin acreditar aún: lo que se
    /// observe sin recibo conserva origen incierto.
    delegated_pending: bool,
    delegated_requests: u64,
    /// Efectos de turno despachados en esta sesión (BEG-075), en
    /// orden: el despacho fija paso y frontera; el acuse confirma.
    receipts: Vec<TurnReceipt>,
}

impl UatRun {
    /// Crea el recorrido de un caso sobre el recorrido `journey` de
    /// la guía (hoy, `locate-project` con su carpeta esperada).
    pub fn new(
        journey: &str,
        expected_dir: Option<String>,
        opts: CaseOptions,
    ) -> Result<UatRun, UatStartError> {
        let guide = Guide::new(journey, expected_dir).map_err(UatStartError::Guide)?;
        let objective = format!(
            "Acreditar el recorrido «{}» hasta {} en el canal {}",
            journey,
            guide.expected_dir(),
            opts.channel.as_str()
        );
        let steps = guide
            .step_summaries()
            .into_iter()
            .map(|(id, condition)| CaseStep {
                id,
                channel: opts.channel,
                condition,
            })
            .collect();
        Ok(UatRun {
            case: CaseDef {
                journey: journey.to_string(),
                objective,
                channel: opts.channel,
                steps,
                min_evidence: opts.min_evidence,
                silent: opts.silent,
            },
            guide,
            mode: Attribution::Autonomous,
            records: Vec::new(),
            observations: BTreeMap::new(),
            hints_emitted: 0,
            actions_emitted: 0,
            blocked_help_requests: 0,
            preserved_through: None,
            autonomous_prefix: Vec::new(),
            help_captured: false,
            seen_notice: false,
            delegated_pending: false,
            delegated_requests: 0,
            receipts: Vec::new(),
        })
    }

    pub fn case(&self) -> &CaseDef {
        &self.case
    }

    pub fn cursor(&self) -> u64 {
        self.guide.cursor()
    }

    /// ¿Puede sustituirse por un recorrido nuevo? Solo en terminal.
    pub fn restartable(&self) -> bool {
        self.guide.restartable()
    }

    pub fn is_silent(&self) -> bool {
        self.case.silent
    }

    fn evidence_present(&self, lines: &[String], had_events: bool) -> Vec<EvidenceKind> {
        let mut present = Vec::new();
        if lines.iter().any(|l| !l.trim().is_empty()) {
            present.push(EvidenceKind::Screen);
        }
        if had_events || self.seen_notice {
            present.push(EvidenceKind::Notice);
        }
        present
    }

    fn evidence_satisfied(&self, present: &[EvidenceKind]) -> bool {
        self.case
            .min_evidence
            .iter()
            .all(|req| present.contains(req))
    }

    /// Paso vigente de la guía (sin evaluar): el paso al que se
    /// ligaría un efecto despachado ahora mismo.
    fn current_step_id(&self) -> Option<&'static str> {
        self.guide.view_now("pending", "pending").step_id
    }

    /// Recibo confirmado y no consumido ligado a un paso (BEG-075):
    /// el único que puede acreditar ese paso como `delegated`.
    fn bound_receipt(&self, step_id: &str) -> Option<usize> {
        self.receipts
            .iter()
            .position(|r| r.confirmed && !r.consumed && r.step_id == step_id)
    }

    /// Eleva un registro `uncertain` a `delegated` con el enlace
    /// del recibo que lo aguardaba (acuse tardío, BEG-075): suma
    /// la acción acreditada y alinea la observación del paso.
    fn apply_receipt_to_record(&mut self, record_pos: usize, generation: u64, seq: u64) {
        let record = &mut self.records[record_pos];
        record.attribution = Attribution::Delegated;
        record.channel = Channel::Agent;
        record.turn_generation = Some(generation);
        record.turn_seq = Some(seq);
        self.actions_emitted += 1;
        let step_id = record.step_id;
        if let Some(obs) = self.observations.get_mut(step_id) {
            obs.channel = Channel::Agent;
        }
    }

    /// Atribución que recibiría un paso acreditado ahora mismo:
    /// `delegated` solo con un recibo confirmado ligado al paso
    /// vigente (BEG-075); con delegación pedida y sin recibo,
    /// `uncertain`; en otro caso, el modo base. En silencio manda
    /// el modo base (la ayuda está bloqueada y ningún recibo se anota).
    fn effective_attribution(&self) -> Attribution {
        if self.case.silent {
            return self.mode;
        }
        if let Some(step_id) = self.current_step_id() {
            if self.bound_receipt(step_id).is_some() {
                return Attribution::Delegated;
            }
        }
        if self.delegated_pending {
            return Attribution::Uncertain;
        }
        self.mode
    }

    fn build_view(&self, gv: &GuideView, hint: Option<String>) -> UatView {
        UatView {
            case: self.case.clone(),
            status: gv.status.to_string(),
            verdict: gv.verdict.to_string(),
            verdict_reason: gv.verdict_reason.to_string(),
            step_id: gv.step_id,
            proposal: if self.case.silent { None } else { gv.proposal },
            hint: if self.case.silent { None } else { hint },
            attribution: self.effective_attribution(),
            records: self.records.clone(),
            preserved_through: self.preserved_through,
            autonomous_prefix: self.autonomous_prefix.clone(),
            hints_emitted: self.hints_emitted,
            actions_emitted: self.actions_emitted,
            blocked_help_requests: self.blocked_help_requests,
            delegated_requests: self.delegated_requests,
            delegated_pending: self.delegated_pending,
        }
    }

    /// Evalúa el paso actual contra pantalla y avisos nuevos y
    /// registra cada acreditación con la atribución ligada a su
    /// paso (BEG-075). Los avisos se juzgan por segmentos que
    /// terminan en cada `CommandFinished`: un aviso del paso
    /// anterior jamás confirma el nuevo, aunque ambos lleguen en
    /// la misma consulta, y la evidencia `notice` de un paso solo
    /// cuenta avisos recibidos desde que el paso es vigente. Sin
    /// eventos ni líneas que acrediten, el paso queda observado
    /// como falta de evidencia: jamás como éxito.
    pub fn evaluate(
        &mut self,
        lines: &[String],
        events: &[NoticeEvent],
        next_cursor: u64,
    ) -> UatView {
        let mut segments: Vec<&[NoticeEvent]> = Vec::new();
        let mut start = 0;
        for (index, event) in events.iter().enumerate() {
            if event.kind == EventKind::CommandFinished {
                segments.push(&events[start..=index]);
                start = index + 1;
            }
        }
        if start < events.len() || segments.is_empty() {
            segments.push(&events[start..]);
        }
        let mut view = self.guide.view_now("pending", "pending");
        for (index, segment) in segments.iter().enumerate() {
            let had_events = !segment.is_empty();
            if had_events {
                self.seen_notice = true;
            }
            let segment_cursor = if index + 1 == segments.len() {
                next_cursor
            } else {
                segment.last().map(|event| event.seq).unwrap_or(next_cursor)
            };
            view = self.guide.evaluate(lines, segment, segment_cursor);
            if let Some(done) = view.advanced_from {
                let present = self.evidence_present(lines, had_events);
                let satisfied = self.evidence_satisfied(&present);
                let outcome = if satisfied {
                    OutcomeKind::Success
                } else {
                    OutcomeKind::NoEvidence
                };
                // BEG-041/BEG-075: `delegated` solo con el recibo
                // confirmado ligado a este paso en el despacho y
                // evidencia posterior a su frontera, que se consume
                // con este paso y suma una acción acreditada. Con
                // delegación pedida y sin ese recibo, el efecto
                // conserva origen incierto. En silencio no hay
                // recibos ni delegación: manda el modo base.
                let (attribution, turn_generation, turn_seq) = if self.case.silent {
                    (self.mode, None, None)
                } else if let Some(pos) = self.bound_receipt(done) {
                    let receipt = &self.receipts[pos];
                    let posterior = segment.is_empty()
                        || segment_cursor > receipt.frontier
                        || segment.iter().any(|event| event.seq > receipt.frontier);
                    let (generation, seq) = (receipt.generation, receipt.seq);
                    self.receipts[pos].consumed = true;
                    if posterior {
                        self.actions_emitted += 1;
                        (Attribution::Delegated, Some(generation), Some(seq))
                    } else if self.delegated_pending {
                        (Attribution::Uncertain, None, None)
                    } else {
                        (self.mode, None, None)
                    }
                } else if self.delegated_pending {
                    (Attribution::Uncertain, None, None)
                } else {
                    (self.mode, None, None)
                };
                let channel = attribution.channel();
                self.records.push(UatRecord {
                    step_id: done,
                    channel,
                    attribution,
                    outcome,
                    evidence_present: present,
                    evidence_satisfied: satisfied,
                    hints_emitted_before: self.hints_emitted,
                    turn_generation,
                    turn_seq,
                });
                self.observations.insert(
                    done,
                    Observation {
                        outcome,
                        channel,
                        reason: if satisfied {
                            "condition_met".to_string()
                        } else {
                            "missing_min_evidence".to_string()
                        },
                    },
                );
                // El aviso del paso que termina no cae en el nuevo.
                self.seen_notice = false;
            }
        }
        if !self.guide.is_terminal() {
            if let Some(current) = view.step_id {
                let observed_channel = self.effective_attribution().channel();
                let observed = match view.verdict {
                    "not_satisfied" => Some(Observation {
                        outcome: OutcomeKind::Failure,
                        channel: observed_channel,
                        reason: view.verdict_reason.to_string(),
                    }),
                    "pending" => Some(Observation {
                        outcome: OutcomeKind::NoEvidence,
                        channel: observed_channel,
                        reason: view.verdict_reason.to_string(),
                    }),
                    _ => None,
                };
                if let Some(obs) = observed {
                    self.observations.insert(current, obs);
                }
            }
        }
        self.build_view(&view, None)
    }

    /// Registra el despacho de un efecto de turno (BEG-075): lo
    /// liga a la sesión de este recorrido, al paso vigente y a
    /// la frontera de evidencia del instante, antes de que el
    /// efecto produzca pantalla. Quien despacha debe incorporar
    /// antes la evidencia pendiente (en `serve`, la evaluación
    /// completa previa a este registro) para que el paso ligado
    /// sea el que el efecto viene a ejecutar. Repetir el mismo
    /// `(generación, secuencia)` no registra nada nuevo. En
    /// silencio o en estado terminal se ignora.
    pub fn note_turn_effect_dispatched(&mut self, generation: u64, seq: u64) {
        if self.case.silent || self.guide.is_terminal() {
            return;
        }
        if self
            .receipts
            .iter()
            .any(|receipt| receipt.generation == generation && receipt.seq == seq)
        {
            return;
        }
        let Some(step_id) = self.current_step_id() else {
            return;
        };
        self.receipts.push(TurnReceipt {
            generation,
            seq,
            step_id,
            frontier: self.cursor(),
            confirmed: false,
            consumed: false,
        });
    }

    /// Anota el acuse de un efecto de turno reconciliado como
    /// aplicado (BEG-041/BEG-075): es la única prueba que puede
    /// acreditar su paso como `delegated`. Confirma el despacho
    /// registrado y permanece en SU paso: si el paso ya se
    /// acreditó `uncertain` aguardando actor, el acuse tardío lo
    /// eleva una sola vez; si aún no se acredita, el recibo
    /// queda ligado a la espera de su evidencia posterior a la
    /// frontera. Un acuse repetido no se procesa de nuevo. Sin
    /// despacho registrado (llamada directa sin paso de despacho),
    /// el acuse se liga al primer paso `uncertain` aún sin actor
    /// o, si no hay ninguno, al paso vigente. En silencio se
    /// ignora (cero emisiones); en estado terminal solo puede
    /// elevar el paso que aguardaba.
    pub fn note_turn_effect_applied(&mut self, generation: u64, seq: u64) {
        if self.case.silent {
            return;
        }
        if self
            .receipts
            .iter()
            .any(|receipt| receipt.generation == generation && receipt.seq == seq && receipt.confirmed)
        {
            return;
        }
        if let Some(pos) = self
            .receipts
            .iter()
            .position(|receipt| receipt.generation == generation && receipt.seq == seq)
        {
            self.receipts[pos].confirmed = true;
            let step_id = self.receipts[pos].step_id;
            let Some(record_pos) = self.records.iter().position(|record| record.step_id == step_id)
            else {
                return;
            };
            self.receipts[pos].consumed = true;
            if self.records[record_pos].attribution == Attribution::Uncertain
                && self.records[record_pos].turn_seq.is_none()
            {
                self.apply_receipt_to_record(record_pos, generation, seq);
            }
            return;
        }
        if let Some(record_pos) = self.records.iter().position(|record| {
            record.attribution == Attribution::Uncertain && record.turn_seq.is_none()
        }) {
            let step_id = self.records[record_pos].step_id;
            self.receipts.push(TurnReceipt {
                generation,
                seq,
                step_id,
                frontier: self.cursor(),
                confirmed: true,
                consumed: true,
            });
            self.apply_receipt_to_record(record_pos, generation, seq);
            return;
        }
        if self.guide.is_terminal() {
            return;
        }
        if let Some(step_id) = self.current_step_id() {
            self.receipts.push(TurnReceipt {
                generation,
                seq,
                step_id,
                frontier: self.cursor(),
                confirmed: true,
                consumed: false,
            });
        }
    }

    /// Pide ayuda del tipo indicado. La primera petición no
    /// bloqueada **congela el tramo autónomo** (prefix y último
    /// paso autónomo). La pista cambia el modo base a asistido.
    /// La delegación solo queda registrada como petición
    /// pendiente (`delegated_requests`): no cambia el modo ni
    /// suma acción alguna hasta que un recibo de turno acredite
    /// un paso (BEG-041); lo observado sin recibo mientras tanto
    /// conserva origen incierto. En silencio no se emite nada
    /// (ni pista ni acción), la atribución no cambia y el
    /// bloqueo queda contado. `None` si el recorrido ya terminó.
    pub fn request_help(&mut self, kind: HelpKind) -> Option<HelpOutcome> {
        if self.guide.is_terminal() {
            return None;
        }
        if self.case.silent {
            self.blocked_help_requests += 1;
            let gv = self.guide.view_now("silent", "silent_blocked");
            let view = self.build_view(&gv, None);
            return Some(HelpOutcome {
                kind,
                emitted: false,
                hint: None,
                view,
            });
        }
        if !self.help_captured {
            self.autonomous_prefix = self
                .records
                .iter()
                .filter(|r| r.attribution == Attribution::Autonomous)
                .map(|r| r.step_id)
                .collect();
            self.preserved_through = self.autonomous_prefix.last().copied();
            self.help_captured = true;
        }
        match kind {
            HelpKind::Assisted => {
                self.mode = Attribution::Assisted;
                self.delegated_pending = false;
                let gv = self.guide.hint()?;
                self.hints_emitted += 1;
                let hint = gv.hint.clone();
                let view = self.build_view(&gv, hint.clone());
                Some(HelpOutcome {
                    kind,
                    emitted: true,
                    hint,
                    view,
                })
            }
            HelpKind::Delegated => {
                // BEG-041: pedir no ejecuta. La petición queda
                // contada y pendiente; ninguna acción se suma ni
                // paso alguno se acredita al agente hasta que un
                // recibo de turno lo pruebe paso a paso.
                self.delegated_requests += 1;
                self.delegated_pending = true;
                let gv = self.guide.view_now("help_requested", "delegated");
                let view = self.build_view(&gv, None);
                Some(HelpOutcome {
                    kind,
                    emitted: false,
                    hint: None,
                    view,
                })
            }
        }
    }

    /// Vista sin evaluar (para respuestas de acciones que no evalúan).
    pub fn view_now(&self, verdict: &'static str, reason: &'static str) -> UatView {
        let gv = self.guide.view_now(verdict, reason);
        self.build_view(&gv, None)
    }

    /// Informe del recorrido en su estado actual. No evalúa: refleja
    /// lo registrado hasta la última evaluación (en `serve`,
    /// `GET /uat/report` evalúa antes de informar, como `GET /uat`).
    pub fn report(&self) -> UatReport {
        let mut steps: Vec<StepOutcome> = Vec::new();
        for case_step in &self.case.steps {
            let outcome = if let Some(record) =
                self.records.iter().find(|r| r.step_id == case_step.id)
            {
                StepOutcome {
                    step_id: case_step.id,
                    channel: record.channel,
                    outcome: record.outcome,
                    attribution: Some(record.attribution),
                    reason: if record.outcome == OutcomeKind::NoEvidence {
                        "missing_min_evidence".to_string()
                    } else {
                        "condition_met".to_string()
                    },
                    gesto_observado: ObservedGesture::from_uat_channel(record.channel),
                }
            } else if let Some(obs) = self.observations.get(case_step.id) {
                StepOutcome {
                    step_id: case_step.id,
                    channel: obs.channel,
                    outcome: obs.outcome,
                    attribution: None,
                    reason: obs.reason.clone(),
                    gesto_observado: ObservedGesture::from_uat_channel(obs.channel),
                }
            } else {
                StepOutcome {
                    step_id: case_step.id,
                    channel: self.case.channel,
                    outcome: OutcomeKind::NoEvidence,
                    attribution: None,
                    reason: "no_evidence".to_string(),
                    gesto_observado: ObservedGesture::from_uat_channel(self.case.channel),
                }
            };
            steps.push(outcome);
        }
        let by_channel = [Channel::Operator, Channel::Agent, Channel::Uncertain]
            .iter()
            .map(|channel| {
                let mine: Vec<&StepOutcome> =
                    steps.iter().filter(|s| s.channel == *channel).collect();
                ChannelReport {
                    channel: *channel,
                    success: mine
                        .iter()
                        .filter(|s| s.outcome == OutcomeKind::Success)
                        .count(),
                    failure: mine
                        .iter()
                        .filter(|s| s.outcome == OutcomeKind::Failure)
                        .count(),
                    no_evidence: mine
                        .iter()
                        .filter(|s| s.outcome == OutcomeKind::NoEvidence)
                        .count(),
                    steps: mine.iter().map(|s| s.step_id).collect(),
                }
            })
            .collect();
        UatReport {
            case: self.case.clone(),
            status: self.guide.view_now("report", "report").status.to_string(),
            steps,
            records: self.records.clone(),
            preserved_through: self.preserved_through,
            autonomous_prefix: self.autonomous_prefix.clone(),
            by_channel,
            hints_emitted: self.hints_emitted,
            actions_emitted: self.actions_emitted,
            blocked_help_requests: self.blocked_help_requests,
            delegated_requests: self.delegated_requests,
            delegated_pending: self.delegated_pending,
            minimum_evidence_met: !self.records.is_empty()
                && self.records.iter().all(|r| r.evidence_satisfied),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guide::JOURNEY_LOCATE_PROJECT;
    use crate::notice::{Certainty, EventKind, Origin};

    const PROJ: &str = "/tmp/begira-uat-test/proyecto";

    fn run(opts: CaseOptions) -> UatRun {
        let mut r = UatRun::new(
            JOURNEY_LOCATE_PROJECT,
            Some(PROJ.to_string()),
            opts,
        )
        .unwrap();
        // Como hace serve al crear la guía (BEG-048): marca del
        // primer paso fijada con la pantalla vacía, sin pasar por
        // la observación del recorrido.
        r.guide.prime(&[], 0);
        r
    }

    fn started(seq: u64, command_id: u64) -> NoticeEvent {
        NoticeEvent {
            seq,
            kind: EventKind::CommandStarted,
            command_id,
            started_seq: None,
            certainty: Certainty::Certain,
            origin: Origin::Osc133C,
            code: None,
            silence_ms: None,
        }
    }

    fn finished(seq: u64, command_id: u64, code: Option<i32>) -> NoticeEvent {
        NoticeEvent {
            seq,
            kind: EventKind::CommandFinished,
            command_id,
            started_seq: Some(seq - 1),
            certainty: Certainty::Certain,
            origin: Origin::Osc133D,
            code,
            silence_ms: None,
        }
    }

    fn cycle(base: u64, command_id: u64) -> Vec<NoticeEvent> {
        vec![started(base, command_id), finished(base + 1, command_id, Some(0))]
    }

    fn lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// El mismo flujo de pantalla/avisos en las tres etapas.
    fn complete_step1(r: &mut UatRun) {
        let v = r.evaluate(&lines(&[PROJ]), &cycle(1, 1), 2);
        assert_eq!(v.records.len(), 1, "paso 1 acreditado: {v:?}");
    }

    fn complete_step2(r: &mut UatRun) {
        let v = r.evaluate(&lines(&[PROJ, "Cargo.toml"]), &cycle(3, 2), 4);
        assert_eq!(v.records.len(), 2, "paso 2 acreditado: {v:?}");
    }

    fn complete_step3(r: &mut UatRun) {
        let v = r.evaluate(
            &lines(&[PROJ, "Cargo.toml", "cargo 1.85.0 (abc123)"]),
            &cycle(5, 3),
            6,
        );
        assert_eq!(v.records.len(), 3, "paso 3 acreditado: {v:?}");
        assert_eq!(v.status, "completed");
    }

    #[test]
    fn case_declares_objective_channel_condition_and_min_evidence() {
        let r = run(CaseOptions {
            channel: Channel::Operator,
            min_evidence: vec![EvidenceKind::Screen, EvidenceKind::Notice],
            silent: true,
        });
        let case = r.case();
        assert_eq!(case.journey, JOURNEY_LOCATE_PROJECT);
        assert!(case.objective.contains(PROJ), "{}", case.objective);
        assert!(case.objective.contains("operator"), "{}", case.objective);
        assert_eq!(case.channel, Channel::Operator);
        assert!(case.silent);
        assert_eq!(
            case.min_evidence,
            vec![EvidenceKind::Screen, EvidenceKind::Notice]
        );
        assert_eq!(case.steps.len(), 3);
        assert_eq!(case.steps[0].id, "confirm-folder");
        assert!(
            case.steps[0].condition.contains(PROJ),
            "{}",
            case.steps[0].condition
        );
        assert_eq!(case.steps[1].id, "confirm-manifest");
        assert_eq!(case.steps[2].id, "confirm-toolchain");
        let json = case.to_json();
        assert!(json.contains("\"objective\":"), "{json}");
        assert!(json.contains("\"min_evidence\":[\"screen\",\"notice\"]"), "{json}");
    }

    #[test]
    fn same_flow_with_and_without_hint() {
        // Sin pista y en silencio: todo autónomo, cero emisiones.
        let mut silent = run(CaseOptions {
            silent: true,
            ..Default::default()
        });
        let v = silent.evaluate(&lines(&[]), &[], 0);
        assert_eq!(v.proposal, None, "silencio: sin propuesta visible");
        assert_eq!(v.hint, None);
        complete_step1(&mut silent);
        complete_step2(&mut silent);
        complete_step3(&mut silent);
        let report = silent.report();
        assert_eq!(report.total(OutcomeKind::Success), 3);
        assert_eq!(report.hints_emitted, 0);
        assert_eq!(report.actions_emitted, 0);
        assert!(report.records.iter().all(|r| r.attribution == Attribution::Autonomous));
        assert_eq!(report.preserved_through, None, "nunca se pidió ayuda");
        let op = report.channel_report(Channel::Operator).unwrap();
        assert_eq!(op.success, 3);

        // El mismo flujo pidiendo una pista tras el primer paso:
        // el tramo autónomo se conserva y el resto es asistido.
        let mut assisted = run(CaseOptions::default());
        complete_step1(&mut assisted);
        let help = assisted
            .request_help(HelpKind::Assisted)
            .expect("recorrido activo");
        assert!(help.emitted);
        assert!(
            help.hint.as_deref().unwrap().contains("Cargo.toml"),
            "pista del paso actual: {:?}",
            help.hint
        );
        assert_eq!(help.view.preserved_through, Some("confirm-folder"));
        assert_eq!(help.view.autonomous_prefix, vec!["confirm-folder"]);
        complete_step2(&mut assisted);
        complete_step3(&mut assisted);
        let report = assisted.report();
        assert_eq!(report.total(OutcomeKind::Success), 3);
        assert_eq!(report.hints_emitted, 1);
        assert_eq!(report.records[0].step_id, "confirm-folder");
        assert_eq!(report.records[0].attribution, Attribution::Autonomous);
        assert_eq!(report.records[1].attribution, Attribution::Assisted);
        assert_eq!(report.records[2].attribution, Attribution::Assisted);
        assert!(
            report.records[1..].iter().all(|r| r.channel == Channel::Operator),
            "asistido sigue siendo canal operador"
        );
        assert_eq!(report.preserved_through, Some("confirm-folder"));
        assert_eq!(report.autonomous_prefix, vec!["confirm-folder"]);
        // El informe conserva el tramo anterior aunque se complete con ayuda.
        let first = report.step_outcome("confirm-folder").unwrap();
        assert_eq!(first.outcome, OutcomeKind::Success);
        assert_eq!(first.attribution, Some(Attribution::Autonomous));
    }

    #[test]
    fn missing_events_mid_run_is_no_evidence_not_success() {
        let mut r = run(CaseOptions::default());
        complete_step1(&mut r);
        // Hueco a mitad: ni líneas nuevas ni avisos. El paso actual
        // no se ha acreditado ni contradicho: falta de evidencia.
        let v = r.evaluate(&lines(&[]), &[], 2);
        assert_eq!(v.verdict, "pending");
        assert_eq!(v.records.len(), 1, "nada nuevo se acreditó");
        let report = r.report();
        assert_eq!(report.total(OutcomeKind::Success), 1);
        assert_eq!(report.total(OutcomeKind::Failure), 0);
        let current = report.step_outcome("confirm-manifest").unwrap();
        assert_eq!(current.outcome, OutcomeKind::NoEvidence);
        assert_eq!(current.reason, "awaiting_command");
        assert_eq!(current.channel, Channel::Operator);
        let op = report.channel_report(Channel::Operator).unwrap();
        assert_eq!(op.success, 1);
        assert_eq!(op.no_evidence, 2, "paso actual y siguiente sin acreditar");
    }

    #[test]
    fn missing_minimum_evidence_downgrades_credited_step() {
        // El caso exige aviso además de pantalla; la guía acredita
        // por pantalla sin eventos, pero el UAT no lo asciende.
        let mut r = run(CaseOptions {
            min_evidence: vec![EvidenceKind::Screen, EvidenceKind::Notice],
            ..Default::default()
        });
        let v = r.evaluate(&lines(&[PROJ]), &[], 0);
        assert_eq!(v.records.len(), 1, "la guía avanzó: {v:?}");
        assert_eq!(v.records[0].outcome, OutcomeKind::NoEvidence);
        assert!(!v.records[0].evidence_satisfied);
        assert_eq!(v.records[0].evidence_present, vec![EvidenceKind::Screen]);
        let report = r.report();
        assert_eq!(report.total(OutcomeKind::Success), 0);
        assert!(!report.minimum_evidence_met);
        let first = report.step_outcome("confirm-folder").unwrap();
        assert_eq!(first.outcome, OutcomeKind::NoEvidence);
        assert_eq!(first.reason, "missing_min_evidence");
    }

    #[test]
    fn agent_only_success_is_delegated_not_autonomous() {
        let mut r = run(CaseOptions::default());
        let help = r
            .request_help(HelpKind::Delegated)
            .expect("recorrido activo");
        // BEG-041: pedir delegación no ejecuta nada. La petición
        // queda registrada y pendiente; sin recibo de turno no
        // hay acción sumada ni atribución delegada vigente.
        assert!(!help.emitted, "la petición sola no emite acción");
        assert_eq!(help.hint, None, "delegar no emite pista");
        assert_eq!(help.view.preserved_through, None, "sin tramo autónomo previo");
        assert!(help.view.autonomous_prefix.is_empty());
        assert_eq!(help.view.actions_emitted, 0);
        assert_eq!(help.view.delegated_requests, 1);
        assert!(help.view.delegated_pending);
        assert_eq!(help.view.attribution, Attribution::Uncertain);
        // El agente ejecuta los tres pasos vía turno: cada efecto
        // reconciliado aplicado es el recibo de su paso.
        r.note_turn_effect_applied(7, 1);
        complete_step1(&mut r);
        r.note_turn_effect_applied(7, 2);
        complete_step2(&mut r);
        r.note_turn_effect_applied(7, 3);
        complete_step3(&mut r);
        let report = r.report();
        assert_eq!(report.total(OutcomeKind::Success), 3);
        assert!(
            report.records.iter().all(|rec| rec.attribution == Attribution::Delegated),
            "{:?}",
            report.records
        );
        assert!(
            report.records.iter().all(|rec| rec.channel == Channel::Agent),
            "{:?}",
            report.records
        );
        // Cada registro delegado enlaza paso, turno y efecto.
        for (i, rec) in report.records.iter().enumerate() {
            assert_eq!(rec.turn_generation, Some(7), "{rec:?}");
            assert_eq!(rec.turn_seq, Some(i as u64 + 1), "{rec:?}");
        }
        let json = report.to_json();
        assert!(json.contains("\"turn_generation\":7"), "{json}");
        assert!(json.contains("\"turn_seq\":3"), "{json}");
        assert!(report.autonomous_prefix.is_empty());
        assert_eq!(report.preserved_through, None);
        let agent = report.channel_report(Channel::Agent).unwrap();
        assert_eq!(agent.success, 3);
        let operator = report.channel_report(Channel::Operator).unwrap();
        assert_eq!(operator.success, 0, "ningún éxito autónomo del operador");
        assert_eq!(report.actions_emitted, 3, "una acción acreditada por recibo");
        assert_eq!(report.delegated_requests, 1);
        assert_eq!(report.hints_emitted, 0);
    }

    #[test]
    fn historial_identico_consulte_antes_o_despues_del_acuse() {
        // BEG-075: el mismo recorrido consultado antes o después del
        // acuse produce el mismo historial completo. El acuse del
        // paso del manifiesto no puede pasar al paso siguiente por
        // haber consultado en otro momento.
        let mut historiales = Vec::new();
        for consulta_antes in [false, true] {
            let mut r = run(CaseOptions {
                min_evidence: vec![EvidenceKind::Screen, EvidenceKind::Notice],
                ..Default::default()
            });
            complete_step1(&mut r);
            r.request_help(HelpKind::Delegated).expect("recorrido activo");
            if consulta_antes {
                complete_step2(&mut r);
            }
            r.note_turn_effect_applied(7, 1);
            if !consulta_antes {
                complete_step2(&mut r);
            }
            complete_step3(&mut r);
            let report = r.report();
            assert_eq!(report.records[1].attribution, Attribution::Delegated, "{consulta_antes}: {:?}", report.records);
            assert_eq!(report.records[1].turn_generation, Some(7));
            assert_eq!(report.records[1].turn_seq, Some(1));
            assert_eq!(report.records[2].attribution, Attribution::Uncertain, "{consulta_antes}: {:?}", report.records);
            assert_eq!(report.actions_emitted, 1);
            assert_eq!(report.autonomous_prefix, vec!["confirm-folder"]);
            historiales.push(report.to_json());
        }
        assert_eq!(historiales[0], historiales[1], "historial completo idéntico en ambas permutaciones");
    }

    #[test]
    fn acuse_tardio_del_despacho_queda_en_su_paso() {
        // BEG-075: el efecto se despacha durante el manifiesto; el
        // paso se acredita incierto antes del acuse y el acuse
        // tardío eleva ese paso —no el siguiente— una sola vez.
        let mut r = run(CaseOptions::default());
        complete_step1(&mut r);
        r.request_help(HelpKind::Delegated).expect("recorrido activo");
        r.note_turn_effect_dispatched(7, 1);
        complete_step2(&mut r);
        let antes = r.report();
        assert_eq!(antes.records[1].attribution, Attribution::Uncertain);
        assert_eq!(antes.actions_emitted, 0);
        r.note_turn_effect_applied(7, 1);
        r.note_turn_effect_applied(7, 1);
        complete_step3(&mut r);
        let report = r.report();
        assert_eq!(report.records[1].attribution, Attribution::Delegated, "{:?}", report.records);
        assert_eq!(report.records[1].channel, Channel::Agent);
        assert_eq!(report.records[1].turn_generation, Some(7));
        assert_eq!(report.records[1].turn_seq, Some(1));
        assert_eq!(report.records[2].attribution, Attribution::Uncertain, "{:?}", report.records);
        assert_eq!(report.actions_emitted, 1);
        let step = report.step_outcome("confirm-manifest").unwrap();
        assert_eq!(step.channel, Channel::Agent);
        assert_eq!(step.attribution, Some(Attribution::Delegated));
    }

    #[test]
    fn recibo_repetido_solo_se_procesa_una_vez() {
        // BEG-075: un acuse repetido (reconsulta) no acredita el paso
        // siguiente: cada efecto procesado acredita como máximo su paso.
        let mut r = run(CaseOptions::default());
        r.request_help(HelpKind::Delegated).expect("recorrido activo");
        r.note_turn_effect_applied(7, 1);
        r.note_turn_effect_applied(7, 1);
        complete_step1(&mut r);
        complete_step2(&mut r);
        complete_step3(&mut r);
        let report = r.report();
        assert_eq!(report.records[0].attribution, Attribution::Delegated);
        assert_eq!(report.records[1].attribution, Attribution::Uncertain, "{:?}", report.records);
        assert_eq!(report.records[2].attribution, Attribution::Uncertain, "{:?}", report.records);
        assert_eq!(report.actions_emitted, 1, "un efecto, una acción acreditada");
        let _ = r.evaluate(&lines(&[]), &[], 6);
        let again = r.report();
        assert_eq!(again.records, report.records, "reconsultar no reatribuye");
        assert_eq!(again.actions_emitted, 1);
    }

    #[test]
    fn aviso_del_paso_anterior_no_confirma_notice_del_nuevo() {
        // BEG-075/BEG-048: el aviso que acreditó el paso anterior no
        // cuenta como evidencia notice del paso nuevo; sin avisos
        // propios en este paso falta la evidencia mínima declarada.
        let mut r = run(CaseOptions {
            min_evidence: vec![EvidenceKind::Screen, EvidenceKind::Notice],
            ..Default::default()
        });
        complete_step1(&mut r);
        let v = r.evaluate(&lines(&[PROJ, "Cargo.toml"]), &[], 2);
        assert_eq!(v.records.len(), 2, "la guía acredita por pantalla: {v:?}");
        assert_eq!(v.records[1].evidence_present, vec![EvidenceKind::Screen]);
        assert_eq!(v.records[1].outcome, OutcomeKind::NoEvidence);
        assert!(!v.records[1].evidence_satisfied);
    }

    #[test]
    fn mismo_prefijo_autonomo_sin_consulta_intermedia() {
        // BEG-075 (AC#2): dos acciones acreditadas en pantalla y
        // avisos conservan el mismo prefijo autónomo se consulte
        // entre ellas o solo al final, antes de pedir ayuda.
        let mut resultados = Vec::new();
        for intermedia in [true, false] {
            let mut r = run(CaseOptions::default());
            let _ = r.evaluate(&lines(&[]), &[], 0);
            if intermedia {
                complete_step1(&mut r);
                complete_step2(&mut r);
            } else {
                let mut events = cycle(1, 1);
                events.extend(cycle(3, 2));
                let _ = r.evaluate(&lines(&[PROJ, "Cargo.toml"]), &events, 4);
                let _ = r.evaluate(&lines(&[PROJ, "Cargo.toml"]), &[], 4);
            }
            r.request_help(HelpKind::Delegated).expect("recorrido activo");
            let report = r.report();
            resultados.push((report.records.clone(), report.autonomous_prefix.clone(), report.preserved_through));
        }
        assert_eq!(resultados[0], resultados[1], "mismo historial y mismo prefijo sin consulta intermedia");
        assert_eq!(resultados[1].1, vec!["confirm-folder", "confirm-manifest"]);
    }

    #[test]
    fn petition_without_execution_credits_no_agent() {
        // BEG-041: pedir delegación sin ejecución no suma
        // acciones ni acredita al agente; el efecto observado
        // sin actor probado conserva origen incierto, y un
        // recibo posterior solo acredita su propio paso.
        let mut r = run(CaseOptions::default());
        complete_step1(&mut r);
        let help = r
            .request_help(HelpKind::Delegated)
            .expect("recorrido activo");
        assert!(!help.emitted);
        assert_eq!(help.view.actions_emitted, 0);
        assert_eq!(help.view.delegated_requests, 1);
        assert_eq!(help.view.preserved_through, Some("confirm-folder"));
        assert_eq!(help.view.autonomous_prefix, vec!["confirm-folder"]);
        // El segundo paso se observa sin turno: incierto.
        complete_step2(&mut r);
        let report = r.report();
        assert_eq!(report.records[1].attribution, Attribution::Uncertain);
        assert_eq!(report.records[1].channel, Channel::Uncertain);
        assert_eq!(report.records[1].turn_generation, None);
        assert_eq!(report.records[1].turn_seq, None);
        assert_eq!(report.actions_emitted, 0, "sin ejecución no hay acciones");
        assert_eq!(
            report.channel_report(Channel::Agent).unwrap().success,
            0,
            "el agente no recibe el paso sin recibo"
        );
        assert_eq!(
            report.channel_report(Channel::Uncertain).unwrap().success,
            1
        );
        assert_eq!(
            report.channel_report(Channel::Operator).unwrap().success,
            1,
            "solo el tramo autónomo previo"
        );
        let step = report.step_outcome("confirm-manifest").unwrap();
        assert_eq!(step.attribution, Some(Attribution::Uncertain));
        assert_eq!(step.channel, Channel::Uncertain);
        // Reevaluar sin novedades no reatribuye lo acreditado.
        let attributed: Vec<(Attribution, Channel)> = report
            .records
            .iter()
            .map(|rec| (rec.attribution, rec.channel))
            .collect();
        let _ = r.evaluate(&lines(&[]), &[], 4);
        let again = r.report();
        let attributed2: Vec<(Attribution, Channel)> = again
            .records
            .iter()
            .map(|rec| (rec.attribution, rec.channel))
            .collect();
        assert_eq!(attributed, attributed2);
        assert_eq!(again.actions_emitted, 0);
        // Con recibo real, el tercer paso sí es delegado y el
        // enlace turno-paso-efecto queda en su registro. El
        // despacho (BEG-075) se registra en el tercer paso, que
        // es el vigente al despachar, antes del acuse.
        r.note_turn_effect_dispatched(9, 1);
        r.note_turn_effect_applied(9, 1);
        complete_step3(&mut r);
        let report = r.report();
        assert_eq!(report.records[2].attribution, Attribution::Delegated);
        assert_eq!(report.records[2].channel, Channel::Agent);
        assert_eq!(report.records[2].turn_generation, Some(9));
        assert_eq!(report.records[2].turn_seq, Some(1));
        assert_eq!(report.actions_emitted, 1);
        assert_eq!(
            report.channel_report(Channel::Agent).unwrap().success,
            1,
            "solo el paso con recibo"
        );
        assert_eq!(
            report.records[1].attribution,
            Attribution::Uncertain,
            "el paso sin recibo no se reatribuye a posteriori"
        );
        assert_eq!(report.preserved_through, Some("confirm-folder"));
    }

    #[test]
    fn silence_emits_no_hints_or_actions() {
        let mut r = run(CaseOptions {
            silent: true,
            ..Default::default()
        });
        // Ni la vista inicial ni las peticiones de ayuda emiten nada.
        let v = r.evaluate(&lines(&[]), &[], 0);
        assert_eq!(v.proposal, None);
        assert_eq!(v.hint, None);
        assert!(!v.to_json().contains("\"proposal\":\"pwd\""), "{}", v.to_json());
        for kind in [HelpKind::Assisted, HelpKind::Delegated] {
            let help = r.request_help(kind).expect("activo");
            assert!(!help.emitted, "silencio bloquea {kind:?}");
            assert_eq!(help.hint, None);
            assert_eq!(help.view.proposal, None);
            assert_eq!(help.view.hint, None);
            assert!(
                !help.view.to_json().contains("realpath"),
                "sin texto de pista en la respuesta: {}",
                help.view.to_json()
            );
        }
        let report = r.report();
        assert_eq!(report.hints_emitted, 0);
        assert_eq!(report.actions_emitted, 0);
        assert_eq!(report.blocked_help_requests, 2);
        assert_eq!(report.delegated_requests, 0, "en silencio ni se registra");
        assert!(!report.delegated_pending);
        assert_eq!(report.preserved_through, None);
        // La atribución no cambió: lo acreditado sigue siendo autónomo.
        complete_step1(&mut r);
        let report = r.report();
        assert_eq!(report.records[0].attribution, Attribution::Autonomous);
        assert_eq!(report.records[0].channel, Channel::Operator);
    }

    #[test]
    fn contradicted_step_is_failure_separate_from_success() {
        let mut r = run(CaseOptions::default());
        complete_step1(&mut r);
        // Salida engañosa: el error menciona Cargo.toml sin acreditarlo.
        let mut events = cycle(3, 2);
        events[1].code = Some(2);
        let v = r.evaluate(
            &lines(&[PROJ, "ls: cannot access 'Cargo.toml': No such file or directory"]),
            &events,
            4,
        );
        assert_eq!(v.verdict, "not_satisfied");
        assert_eq!(v.records.len(), 1, "el paso no se acreditó");
        let report = r.report();
        assert_eq!(report.total(OutcomeKind::Success), 1);
        assert_eq!(report.total(OutcomeKind::Failure), 1);
        let op = report.channel_report(Channel::Operator).unwrap();
        assert_eq!(op.success, 1);
        assert_eq!(op.failure, 1);
        let step = report.step_outcome("confirm-manifest").unwrap();
        assert_eq!(step.outcome, OutcomeKind::Failure);
        assert_eq!(step.reason, "missing_manifest");
    }

    #[test]
    fn help_after_completion_is_none_and_parsing_is_closed() {
        let mut r = run(CaseOptions::default());
        complete_step1(&mut r);
        complete_step2(&mut r);
        complete_step3(&mut r);
        assert!(r.request_help(HelpKind::Assisted).is_none());
        assert!(r.request_help(HelpKind::Delegated).is_none());
        assert_eq!(r.report().hints_emitted, 0);

        assert_eq!(HelpKind::parse("assisted"), Some(HelpKind::Assisted));
        assert_eq!(HelpKind::parse("hint"), Some(HelpKind::Assisted));
        assert_eq!(HelpKind::parse("delegated"), Some(HelpKind::Delegated));
        assert_eq!(HelpKind::parse("agent"), Some(HelpKind::Delegated));
        assert_eq!(HelpKind::parse("otro"), None);
        assert_eq!(
            parse_evidence_list("screen,notice").unwrap(),
            vec![EvidenceKind::Screen, EvidenceKind::Notice]
        );
        assert_eq!(
            parse_evidence_list("notice,screen,notice").unwrap(),
            vec![EvidenceKind::Notice, EvidenceKind::Screen]
        );
        assert!(parse_evidence_list("").is_err());
        assert!(parse_evidence_list("screen,otro").is_err());
        assert_eq!(Channel::parse("operator"), Some(Channel::Operator));
        assert_eq!(Channel::parse("agent"), Some(Channel::Agent));
        assert_eq!(Channel::parse("nadie"), None);
        // Arranque inválido: mismos motivos declarados que la guía.
        assert_eq!(
            UatRun::new("otro", Some(PROJ.into()), CaseOptions::default())
                .unwrap_err()
                .as_str(),
            "unknown_journey"
        );
        assert_eq!(
            UatRun::new(JOURNEY_LOCATE_PROJECT, None, CaseOptions::default())
                .unwrap_err()
                .as_str(),
            "expected_dir_required"
        );
    }

    // BEG-088 (AC#1): actor, medio y gesto viajan separados. La
    // terminal se conserva como medio (nunca como gesto) y un
    // canal sin actor probado no aporta gesto que repetir.
    #[test]
    fn observed_gesture_separates_actor_medium_and_gesture() {
        let casos: &[(&str, Channel, Medium, Option<Gesture>)] = &[
            (
                "operator",
                Channel::Operator,
                Medium::Terminal,
                Some(Gesture::Keyboard),
            ),
            (
                "terminal",
                Channel::Operator,
                Medium::Terminal,
                Some(Gesture::Keyboard),
            ),
            (
                "agent",
                Channel::Agent,
                Medium::Terminal,
                Some(Gesture::AgentTool),
            ),
            (
                "teclado",
                Channel::Operator,
                Medium::Web,
                Some(Gesture::Keyboard),
            ),
            (
                "raton",
                Channel::Operator,
                Medium::Web,
                Some(Gesture::Mouse),
            ),
            (
                "agente",
                Channel::Agent,
                Medium::Web,
                Some(Gesture::AgentTool),
            ),
            ("uncertain", Channel::Uncertain, Medium::Terminal, None),
            ("desconocido", Channel::Uncertain, Medium::Terminal, None),
        ];
        for (canal, actor, medio, gesto) in casos {
            let obs = ObservedGesture::from_channel_str(canal);
            assert_eq!(
                obs,
                ObservedGesture {
                    actor: *actor,
                    medio: *medio,
                    gesto: *gesto
                },
                "canal {canal}"
            );
        }
        assert_eq!(
            ObservedGesture::from_uat_channel(Channel::Operator).gesto,
            Some(Gesture::Keyboard)
        );
        assert_eq!(
            ObservedGesture::from_uat_channel(Channel::Agent).gesto,
            Some(Gesture::AgentTool)
        );
        assert_eq!(
            ObservedGesture::from_uat_channel(Channel::Uncertain).gesto,
            None
        );
        // El informe separa los tres ejes sin perder el canal
        // histórico de compatibilidad.
        let mut r = run(CaseOptions::default());
        complete_step1(&mut r);
        let report = r.report();
        let paso = report.step_outcome("confirm-folder").unwrap();
        assert_eq!(
            paso.gesto_observado,
            ObservedGesture::from_uat_channel(Channel::Operator)
        );
        let json = report.to_json();
        assert!(
            json.contains("\"actor\":\"operator\"")
                && json.contains("\"medio\":\"terminal\"")
                && json.contains("\"gesto\":\"teclado\""),
            "tres ejes en el json del informe: {json}"
        );
    }
}
