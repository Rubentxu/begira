//! BEG-023 — Cliente del Agent Client Protocol (ACP) v1 frente a un
//! agente **configurado explícitamente** por la persona, con
//! presentación de turnos en tres clases distinguibles y cancelación
//! que no inicia ningún turno nuevo.
//!
//! Esquema aplicado (fuente pública, contrastada el 2026-12-17 en
//! <https://agentclientprotocol.com/protocol/v1/>):
//! - Transporte JSON-RPC 2.0 delimitado por líneas sobre el stdio del
//!   agente lanzado con el comando declarado tras `--` (sin
//!   descubrimiento: nada se escanea, solo se ejecuta ese comando).
//! - `initialize` con `protocolVersion: 1` (entero, versión mayor del
//!   protocolo) y `clientCapabilities`; la respuesta trae
//!   `protocolVersion`, `agentCapabilities`, `agentInfo` y
//!   `authMethods`. Si la versión respondida no es `1`, el cliente
//!   **no** abre sesión («sin modo ACP a medias»): degrada limpio,
//!   declara el motivo y la sesión HTTP de Begira sigue disponible
//!   (este cliente jamás la escribe; ni la toca si no hay `--socket`).
//! - `session/new` con `cwd` y `mcpServers`; responde `sessionId`.
//! - `session/prompt` con bloques de contenido `{type:"text"}`; el
//!   turno se sigue por notificaciones `session/update` y termina con
//!   la respuesta al prompt (`stopReason`: `end_turn`, `cancelled`,
//!   `max_tokens`, `max_turn_requests`, `refused`, …).
//! - `session/cancel` es una **notificación** del cliente
//!   (`{sessionId}`, sin `id`): interrumpe el turno en curso y el
//!   agente responde al prompt pendiente con `stopReason:
//!   "cancelled"`. Tras enviarla, este cliente solo espera esa
//!   respuesta: el único `session/prompt` de la ejecución ya se envió
//!   antes de cancelar, así que **ningún turno nuevo se inicia
//!   automáticamente** (estructural, no por cortesía).
//! - El agente puede llamar al cliente con
//!   `session/request_permission` (petición de permiso sobre una
//!   `toolCall`, con `options` de tipo `allow_once`, `allow_always`,
//!   `reject_once`, `reject_always`) y con `fs/*` / `terminal/*` si el
//!   cliente los anuncia en sus capacidades. Begira **no anuncia
//!   ninguno**: declara `fs.readTextFile/writeTextFile: false` y
//!   `terminal: false`, y responde a cualquier llamada de ese tipo
//!   con el error JSON-RPC `-32601` sin ejecutar nada.
//!
//! Presentación (`begira acp` imprime JSONL, una entrada por línea):
//! - `proposal` — lo que el agente propone: `agent_message_chunk`,
//!   `agent_thought_chunk`, `plan` y `tool_call` en curso/pendiente.
//! - `permission_request` — `session/request_permission`: se presenta
//!   con la herramienta propuesta y sus opciones, y exige decisión
//!   humana. Por defecto la política es **denegar** (`reject_once` si
//!   se ofrece; si no, outcome `cancelled`): nunca se auto-aprueba
//!   (`allow_always` jamás se selecciona) ni Begira ejecuta acción
//!   alguna en nombre del agente. Solo si la persona pasa
//!   explícitamente `--permission allow-once` se responde
//!   `allow_once` (decisión tomada por la persona antes de lanzar;
//!   Begira sigue sin ejecutar nada, el agente actuará o no).
//! - `result` — `tool_call_update` (resultado de una herramienta) y
//!   el desenlace del turno (`stopReason`).
//! - `system` (negociación y resumen final) y `notice` (el resto de
//!   `session/update`: modos, uso, avisos…) no se mezclan con las
//!   tres clases anteriores.
//!
//! Contexto MCP acotado (AC#1): solo si **ambas** partes lo declaran.
//! Begira lo declara solo cuando la persona pasa `--with-mcp-context`
//! con `--socket` (la sesión cuya superficie de lectura BEG-020 se
//! ofrece, como único servidor stdio `begira mcp --socket RUTA` en
//! `mcpServers` de `session/new`). El agente lo declara con la
//! extensión documentada `_meta."begira.mcpContext": true` en sus
//! `agentCapabilities` (`_meta` es el punto de extensión previsto por
//! ACP). Sin declaración mutua no hay contexto MCP y la sesión ACP
//! continúa sin él. Jamás se depende del transporte experimental
//! MCP-sobre-ACP: nunca se envían entradas `http`/`sse` en
//! `mcpServers` aunque el agente las anuncie en `mcpCapabilities`.
//!
//! Alcance y observador estricto (BEG-054, seguimiento de
//! BEG-023): del lado de Begira nadie ofrece filesystem ni
//! terminal al agente. Pero las capacidades externas **del
//! agente** (herramientas/FS/sistema fuera de la conversación)
//! no se pueden verificar desde fuera: solo se conoce lo
//! declarado, y la ausencia de declaración no es una garantía.
//! Fuentes de declaración que este cliente sí honra: la
//! extensión `_meta."begira.externalCapabilities"` (lista) y los
//! transportes `mcpCapabilities.http/sse` anunciados. Estados
//! distinguibles en la negociación, el resumen final y cada
//! `permission_request` (`external_declaration`, `observer_scope`,
//! `observer_limit`, `observer_basis`, `reading_alternative`):
//! - `absent`: sin declaración; alcance `unknown`, límite
//!   `agent_external_capabilities_unknown:declaration_absent` y
//!   jamás la etiqueta estricta (AC#1).
//! - `empty` sin garantía: el agente declaró explícitamente
//!   ninguna capacidad externa, pero sin garantía verificada el
//!   alcance sigue `unknown` (`…:no_verified_guarantee`).
//! - `invalid` (BEG-085): la clave vino presente pero malformada
//!   (no-lista o entradas no textuales/en blanco); prima sobre
//!   los demás estados, bloquea la etiqueta estricta y su límite
//!   es `…:declaration_invalid`.
//! - `declared`: capacidades explícitas; el límite las identifica
//!   una a una (`agent_external_capability_not_isolated:<cap>`) y
//!   la alternativa de lectura de Begira (presentación de
//!   propuesta/resultado con compuerta de permisos) se conserva
//!   y se ofrece: el turno ocurre, sin degradar en silencio (AC#2).
//! - Garantía verificada (AC#3): solo con declaración explícita
//!   vacía **y** `_meta."begira.strictObserverGuarantee": true`
//!   **y** ningún transporte/capacidad declarada **y** protocolo
//!   compatible. Entonces, y solo entonces, `strict_observer:true`
//!   con su fundamento visible en `observer_basis`. Límite
//!   declarado: la garantía es la declaración del agente,
//!   contrastada en su forma por Begira; Begira no inspecciona
//!   el interior del agente ni crea aislamiento de sistema
//!   operativo (fuera de alcance).
//!
//! Capacidad declarada frente a comprobada (BEG-085, seguimiento
//! de la auditoría 2026-12-18): la declaración externa se
//! distingue en cuatro estados —`absent` (sin clave), `empty`
//! (lista vacía válida), `invalid` (clave presente pero no es una
//! lista de textos no vacíos: otro tipo JSON o entradas no
//! textuales/en blanco; prima sobre el resto, bloquea la garantía
//! estricta y jamás se confunde con ausencia ni con vacía válida)
//! y `declared` (con capacidades)—. Una capacidad solo declarada
//! no se presenta como comprobada: lleva la etiqueta
//! `declared_external_capability:<cap>` en `observer_basis` y
//! `capability_verification:"declared_unverified"` en la
//! negociación, cada `permission_request` y el resumen final; los
//! demás estados son `absent_unverified`,
//! `declared_empty_unverified`, `invalid_unverified` y, solo con
//! garantía contrastada en su forma, `declared_empty_form_checked`
//! (declaración revisada en forma, no aislamiento comprobado).
//! El sobre JSONL separa sin repetir claves (compatibilidad de la
//! presentación): `class` es la clase de presentación, `kind` el
//! tipo de evento y `tool_kind` la clase de la herramienta
//! propuesta —antes la clase de la herramienta repetía `kind` y
//! el JSON emitido llevaba la clave duplicada—; las claves del
//! sobre (`seq`/`class`/`kind`) están además reservadas en el
//! presentador. Los campos preexistentes no cambian de nombre ni
//! de significado; `capability_verification` es aditivo.
//!
//! Códigos de salida de `begira acp`: 0 turno completado; 3 turno
//! cancelado a petición (`stopReason:"cancelled"`, confirmado) o
//! cancelación solicitada no confirmada —el agente cerró el turno
//! pese a la petición, o no respondió y el desenlace queda marcado
//! `outcome_uncertain:true` (BEG-080)—; 1 degradado o no disponible
//! (sin sesión ACP o turno fallido sin cancelación pedida; la
//! sesión HTTP sigue intacta); 2 uso incorrecto (lo gestiona `main`).
//!
//! Reacción antes del fin del turno (BEG-060): cada línea se emite
//! por el sumidero en vivo (`run_turn` recibe `live`) en el momento
//! en que llega, en orden de llegada — la persona ve propuestas,
//! permisos y resultados a medida que ocurren, no un volcado al
//! final. La cancelación explícita de la persona puede llegar por
//! dos vías, ambas con la misma notificación `session/cancel` real
//! del protocolo: el plazo declarado `--cancel-after-ms` y la señal
//! del proceso (SIGINT/SIGTERM, p. ej. Ctrl-C) mientras el turno
//! está abierto; ninguna inicia otro `session/prompt` por sí misma.
//! Lo que el agente emita tras la petición (respuesta tardía) no se
//! presenta como propuesta/resultado/permiso vigente: se registra
//! como aviso `late_update_after_cancel` /
//! `late_permission_after_cancel` (con su texto marcado `late_*`),
//! se cuenta y el permiso tardío se responde `cancelled`. La
//! cancelación se distingue en la presentación: `cancel_requested`
//! (solicitada, con `cancel_source`), `cancellation:"confirmed"`
//! (el agente respondió `cancelled`), `"requested_unconfirmed"`
//! (respondió otra cosa o no respondió: el resumen no lo disfraza
//! de completado) y `"none"`. La alternativa HTTP se conserva y se
//! declara en cada resumen (`http_alternative_available` cuando hay
//! `--socket`): sigue disponible tras cancelar y ante un agente
//! incompatible, sin afirmar capacidades ACP inexistentes.
//!
//! Grupo de proceso del hijo y conservación de la intención
//! (BEG-080, seguimiento de la auditoría 2026-12-18): el agente se
//! lanza en **su propio grupo de proceso** (`setpgid` pre-exec), así
//! el Ctrl-C de la pseudoterminal —que el núcleo entrega al grupo en
//! primer plano— alcanza solo a este cliente y no mata al agente
//! antes de poder enviarle `session/cancel`. La intención de
//! cancelar pedida por la persona se **engancha** (`cancel_requested`
//! con su `cancel_source`, primera causa que llega) y persiste
//! aunque el siguiente hecho sea un EOF, un fallo de escritura o un
//! timeout: jamás se degrada a «abandono espontáneo» (`none`). Un
//! turno produce **como máximo una** notificación `session/cancel`
//! (un único intento), y solo se declara `confirmed` si el agente
//! acusa con `stopReason:"cancelled"`; sin acuse el desenlace es
//! `requested_unconfirmed` con `outcome_uncertain:true` explícito.
//! Al terminar, el guardián señaliza a **todo el grupo** del hijo
//! (no solo al líder) y lo espera, acotado por el timeout del turno:
//! el agente que no responde muere dentro de plazo y no quedan
//! procesos hijos o nietos pendientes.
//!
//! Sin dependencias externas: la codificación JSON única de
//! `jsonwire` (BEG-066), como BEG-020/BEG-021.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use crate::capsule::CapsuleItem;
use crate::decision::DecisionQuestion;
use crate::jsonwire::{
    obj_get, obj_get_bool, obj_get_str, parse_json, render, render_error, render_notification,
    render_request, render_result, Json,
};

/// Versión mayor del protocolo ACP que este cliente declara y exige.
pub const PROTOCOL_VERSION: i64 = 1;
/// Bytes máximos aceptados por línea del agente.
pub const MAX_LINE_BYTES: usize = 262_144;
/// Timeout por defecto de inactividad esperando al agente.
pub const DEFAULT_TIMEOUT_MS: u64 = 10_000;
/// Tope de caracteres de texto conservados por entrada presentada.
const MAX_ENTRY_TEXT: usize = 4_000;
/// Alternativa de lectura de Begira ofrecida sin garantía (BEG-054 AC#2).
pub const READING_ALTERNATIVE: &str = "acp_proposal_result_presentation_with_permission_gating";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionPolicy {
    /// Por defecto: denegar siempre (`reject_once` o `cancelled`).
    Deny,
    /// Solo si la persona lo declara: permitir una sola vez.
    AllowOnce,
}

impl PermissionPolicy {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "deny" => Some(Self::Deny),
            "allow-once" => Some(Self::AllowOnce),
            _ => None,
        }
    }
    fn label(&self) -> &'static str {
        match self {
            Self::Deny => "person_default_deny_policy",
            Self::AllowOnce => "person_explicit_allow_once_flag",
        }
    }
}

#[derive(Clone, Debug)]
pub struct AcpConfig {
    pub command: Vec<String>,
    pub cwd: PathBuf,
    pub prompt_text: String,
    /// Socket de la sesión Begira: solo se usa para ofrecer el
    /// contexto MCP acotado (BEG-020) y para declarar en el resumen
    /// que la sesión HTTP no fue tocada. Sin `--with-mcp-context` el
    /// cliente no lo contacta en absoluto.
    pub socket: Option<PathBuf>,
    pub with_mcp_context: bool,
    pub permission: PermissionPolicy,
    pub cancel_after: Option<Duration>,
    pub timeout: Duration,
}

/// Informe de una ejecución: líneas JSONL ya presentables y código.
#[derive(Clone, Debug)]
pub struct AcpReport {
    pub lines: Vec<String>,
    pub exit_code: i32,
}

// ── Negociación (puro, sin transporte) ───────────────────────────

/// Capacidades del agente tal como se negocian en `initialize`.
/// Todo lo omitido es «no soportado» (regla ACP): defectos en falso.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Negotiation {
    pub protocol_got: Option<i64>,
    pub agent_name: Option<String>,
    pub agent_version: Option<String>,
    pub load_session: bool,
    pub prompt_image: bool,
    pub prompt_audio: bool,
    pub prompt_embedded_context: bool,
    pub mcp_http: bool,
    pub mcp_sse: bool,
    pub session_capability_keys: Vec<String>,
    /// Capacidades externas declaradas por el agente (fuente
    /// `_meta` y transportes MCP anunciados), sin duplicados.
    pub declared_external: Vec<String>,
    /// La clave `_meta."begira.externalCapabilities"` vino
    /// presente (lista u otro tipo): distingue ausencia de
    /// declaración explícita (BEG-054).
    pub external_declaration_present: bool,
    /// La declaración presente es inválida (BEG-085): no es una
    /// lista, o contiene entradas no textuales o en blanco. Jamás
    /// se confunde con ausencia ni con lista vacía válida, y
    /// bloquea la garantía estricta.
    pub external_declaration_invalid: bool,
    /// Garantía `_meta."begira.strictObserverGuarantee": true`
    /// del agente. Solo cuenta con declaración explícita vacía.
    pub strict_guarantee_declared: bool,
    /// Declaración `_meta."begira.mcpContext"` del agente.
    pub agent_mcp_context_compatible: bool,
}

impl Negotiation {
    pub fn protocol_compatible(&self) -> bool {
        self.protocol_got == Some(PROTOCOL_VERSION)
    }

    /// Estado de la declaración de capacidades externas, en
    /// cuatro clases separadas (BEG-085 AC1): `absent` (sin
    /// declaración), `empty` (lista vacía válida: explícitamente
    /// ninguna), `invalid` (declaración presente pero malformada:
    /// no-lista o entradas no textuales/en blanco; prima sobre el
    /// resto porque la declaración no es legible como lista) y
    /// `declared` (con capacidades, incluidos los transportes MCP
    /// anunciados).
    pub fn external_declaration_state(&self) -> &'static str {
        if self.external_declaration_invalid {
            "invalid"
        } else if !self.declared_external.is_empty() {
            "declared"
        } else if self.external_declaration_present {
            "empty"
        } else {
            "absent"
        }
    }

    /// Garantía verificada en su forma: declaración explícita
    /// vacía y válida + garantía declarada + ninguna capacidad
    /// anunciada (los transportes MCP alimentan
    /// `declared_external`); una declaración inválida jamás basta.
    pub fn verified_strict_guarantee(&self) -> bool {
        self.external_declaration_present
            && !self.external_declaration_invalid
            && self.declared_external.is_empty()
            && self.strict_guarantee_declared
    }

    /// Observador estricto **solo** con garantía verificada y
    /// protocolo compatible (BEG-054 AC#3): la ausencia de
    /// declaración nunca basta.
    pub fn strict_observer(&self) -> bool {
        self.protocol_compatible() && self.verified_strict_guarantee()
    }

    /// Alcance anunciado: `verified_strict_observer`,
    /// `declared_external_capabilities` o `unknown`.
    pub fn observer_scope(&self) -> &'static str {
        if self.strict_observer() {
            "verified_strict_observer"
        } else if !self.declared_external.is_empty() {
            "declared_external_capabilities"
        } else {
            "unknown"
        }
    }

    pub fn observer_limit(&self) -> Vec<String> {
        if self.strict_observer() {
            return Vec::new();
        }
        let mut limit: Vec<String> = self
            .declared_external
            .iter()
            .map(|e| format!("agent_external_capability_not_isolated:{e}"))
            .collect();
        if self.external_declaration_invalid {
            // Declaración presente pero ilegible como lista: el
            // límite lo dice aparte (BEG-085), sin confundirla con
            // ausencia ni con lista vacía válida.
            limit.push("agent_external_capabilities_unknown:declaration_invalid".into());
        } else if limit.is_empty() {
            limit.push(
                if self.external_declaration_present {
                    "agent_external_capabilities_unknown:no_verified_guarantee"
                } else {
                    "agent_external_capabilities_unknown:declaration_absent"
                }
                .into(),
            );
        }
        limit
    }

    /// Fundamento visible de la etiqueta (y de lo efectivamente
    /// declarado): qué se verificó y cómo. Cada capacidad solo
    /// declarada lleva su etiqueta `declared_external_capability:`
    /// (BEG-085 AC2): declarada, no comprobada. Vacío si la
    /// declaración está ausente.
    pub fn observer_basis(&self) -> Vec<String> {
        let mut basis = Vec::new();
        if self.external_declaration_present
            && !self.external_declaration_invalid
            && self.declared_external.is_empty()
        {
            basis.push("agent_declared_no_external_capabilities".into());
        }
        if self.external_declaration_invalid {
            basis.push("agent_declared_external_capabilities_invalid".into());
        }
        for capability in &self.declared_external {
            basis.push(format!("declared_external_capability:{capability}"));
        }
        if self.strict_observer() {
            basis.push("agent_declared_strict_observer_guarantee".into());
            basis.push("begira_offers_no_filesystem_or_terminal_to_agent".into());
        }
        basis
    }

    /// Procedencia de lo declarado, en una etiqueta uniforme para
    /// negociación, permiso y resumen (BEG-085 AC2): una
    /// declaración por sí sola es `declared_unverified`; solo la
    /// declaración vacía con garantía, contrastada en su forma,
    /// es `declared_empty_form_checked` (declarado y revisado en
    /// forma, nunca aislamiento comprobado). La invalidez y la
    /// ausencia van igualmente sin verificar.
    pub fn capability_verification(&self) -> &'static str {
        if self.strict_observer() {
            "declared_empty_form_checked"
        } else if self.external_declaration_invalid {
            "invalid_unverified"
        } else if !self.declared_external.is_empty() {
            "declared_unverified"
        } else if self.external_declaration_present {
            "declared_empty_unverified"
        } else {
            "absent_unverified"
        }
    }

    /// Alternativa de lectura que Begira conserva y ofrece aun
    /// sin garantía: su propia presentación del turno con
    /// compuerta de permisos (el turno ocurre; nada se degrada
    /// en silencio).
    pub fn reading_alternative(&self) -> &'static str {
        READING_ALTERNATIVE
    }

    fn to_json(&self, mcp: &McpOffer) -> Json {
        let mut agent_info = Vec::new();
        if let Some(n) = &self.agent_name {
            agent_info.push(("name".into(), Json::Str(n.clone())));
        }
        if let Some(v) = &self.agent_version {
            agent_info.push(("version".into(), Json::Str(v.clone())));
        }
        Json::Obj(vec![
            (
                "protocol".into(),
                Json::Obj(vec![
                    ("declared".into(), Json::Num(PROTOCOL_VERSION as f64)),
                    (
                        "got".into(),
                        self.protocol_got
                            .map(|n| Json::Num(n as f64))
                            .unwrap_or(Json::Null),
                    ),
                    ("compatible".into(), Json::Bool(self.protocol_compatible())),
                ]),
            ),
            ("agent_info".into(), Json::Obj(agent_info)),
            (
                "agent_capabilities".into(),
                Json::Obj(vec![
                    ("load_session".into(), Json::Bool(self.load_session)),
                    (
                        "prompt".into(),
                        Json::Obj(vec![
                            ("image".into(), Json::Bool(self.prompt_image)),
                            ("audio".into(), Json::Bool(self.prompt_audio)),
                            (
                                "embedded_context".into(),
                                Json::Bool(self.prompt_embedded_context),
                            ),
                        ]),
                    ),
                    (
                        "mcp_transports".into(),
                        Json::Obj(vec![
                            ("http".into(), Json::Bool(self.mcp_http)),
                            ("sse".into(), Json::Bool(self.mcp_sse)),
                        ]),
                    ),
                    (
                        "session_capabilities".into(),
                        Json::Arr(
                            self.session_capability_keys
                                .iter()
                                .map(|k| Json::Str(k.clone()))
                                .collect(),
                        ),
                    ),
                    (
                        "declared_external_capabilities".into(),
                        Json::Arr(
                            self.declared_external
                                .iter()
                                .map(|e| Json::Str(e.clone()))
                                .collect(),
                        ),
                    ),
                ]),
            ),
            (
                "client_capabilities".into(),
                Json::Obj(vec![
                    ("fs_read_text_file".into(), Json::Bool(false)),
                    ("fs_write_text_file".into(), Json::Bool(false)),
                    ("terminal".into(), Json::Bool(false)),
                ]),
            ),
            ("strict_observer".into(), Json::Bool(self.strict_observer())),
            (
                "external_declaration".into(),
                Json::Str(self.external_declaration_state().into()),
            ),
            (
                "capability_verification".into(),
                Json::Str(self.capability_verification().into()),
            ),
            (
                "observer_scope".into(),
                Json::Str(self.observer_scope().into()),
            ),
            (
                "observer_limit".into(),
                Json::Arr(
                    self.observer_limit()
                        .iter()
                        .map(|e| Json::Str(e.clone()))
                        .collect(),
                ),
            ),
            (
                "observer_basis".into(),
                Json::Arr(
                    self.observer_basis()
                        .iter()
                        .map(|e| Json::Str(e.clone()))
                        .collect(),
                ),
            ),
            (
                "reading_alternative".into(),
                Json::Str(self.reading_alternative().into()),
            ),
            ("mcp_context".into(), mcp.to_json()),
        ])
    }
}

/// Decisión de oferta de contexto MCP acotado: solo con declaración
/// mutua (persona + socket por Begira; `_meta` por el agente).
#[derive(Clone, Debug, PartialEq)]
pub struct McpOffer {
    pub requested: bool,
    pub offered: bool,
    pub reason: &'static str,
}

impl McpOffer {
    fn to_json(&self) -> Json {
        Json::Obj(vec![
            ("requested".into(), Json::Bool(self.requested)),
            ("offered".into(), Json::Bool(self.offered)),
            ("reason".into(), Json::Str(self.reason.into())),
            (
                "server_name".into(),
                if self.offered {
                    Json::Str("begira".into())
                } else {
                    Json::Null
                },
            ),
        ])
    }
}

pub fn decide_mcp_offer(requested: bool, has_socket: bool, agent_compatible: bool) -> McpOffer {
    let (offered, reason) = if !requested {
        (false, "not_requested_by_person")
    } else if !has_socket {
        (false, "missing_socket")
    } else if !agent_compatible {
        (false, "agent_did_not_declare_mcp_context_compatibility")
    } else {
        (true, "mutually_declared")
    };
    McpOffer {
        requested,
        offered,
        reason,
    }
}

fn push_unique(list: &mut Vec<String>, value: &str) {
    if !value.is_empty() && !list.iter().any(|v| v == value) {
        list.push(value.to_string());
    }
}

/// Lee la extensión Begira de un `_meta` (clave plana
/// `"begira.mcpContext"` / `"begira.externalCapabilities"`, o el
/// anidado `"begira": {"mcpContext": …}` por tolerancia).
fn meta_value<'a>(meta: &'a [(String, Json)], flat: &str, nested: &str) -> Option<&'a Json> {
    if let Some(v) = obj_get(meta, flat) {
        return Some(v);
    }
    let inner = obj_get(meta, "begira").and_then(|v| v.as_object())?;
    obj_get(inner, nested)
}

fn meta_strict_guarantee_declared(meta: &[(String, Json)]) -> bool {
    matches!(
        meta_value(
            meta,
            "begira.strictObserverGuarantee",
            "strictObserverGuarantee"
        ),
        Some(Json::Bool(true))
    )
}

fn meta_mcp_context_compatible(meta: &[(String, Json)]) -> bool {
    match meta_value(meta, "begira.mcpContext", "mcpContext") {
        Some(Json::Bool(true)) => true,
        Some(v) => v
            .as_object()
            .and_then(|o| obj_get(o, "compatible"))
            .map(|c| *c == Json::Bool(true))
            .unwrap_or(false),
        None => false,
    }
}

/// Parsea (puro) el `result` de `initialize` a la negociación.
/// No decide compatibilidad: eso es `protocol_compatible()`.
pub fn parse_negotiation(result: &[(String, Json)]) -> Negotiation {
    let mut n = Negotiation {
        protocol_got: match obj_get(result, "protocolVersion") {
            Some(Json::Num(v)) if v.fract() == 0.0 => Some(*v as i64),
            _ => None,
        },
        ..Negotiation::default()
    };
    if let Some(info) = obj_get(result, "agentInfo").and_then(|v| v.as_object()) {
        n.agent_name = obj_get_str(info, "name").map(|s| s.to_string());
        n.agent_version = obj_get_str(info, "version").map(|s| s.to_string());
    }
    let Some(caps) = obj_get(result, "agentCapabilities").and_then(|v| v.as_object()) else {
        return n;
    };
    n.load_session = obj_get_bool(caps, "loadSession").unwrap_or(false);
    if let Some(p) = obj_get(caps, "promptCapabilities").and_then(|v| v.as_object()) {
        n.prompt_image = obj_get_bool(p, "image").unwrap_or(false);
        n.prompt_audio = obj_get_bool(p, "audio").unwrap_or(false);
        n.prompt_embedded_context = obj_get_bool(p, "embeddedContext").unwrap_or(false);
    }
    if let Some(m) = obj_get(caps, "mcpCapabilities").and_then(|v| v.as_object()) {
        n.mcp_http = obj_get_bool(m, "http").unwrap_or(false);
        n.mcp_sse = obj_get_bool(m, "sse").unwrap_or(false);
    }
    if let Some(s) = obj_get(caps, "sessionCapabilities").and_then(|v| v.as_object()) {
        n.session_capability_keys = s.iter().map(|(k, _)| k.clone()).collect();
    }
    if n.mcp_http {
        push_unique(&mut n.declared_external, "mcp-transport-http");
    }
    if n.mcp_sse {
        push_unique(&mut n.declared_external, "mcp-transport-sse");
    }
    if let Some(meta) = obj_get(caps, "_meta").and_then(|v| v.as_object()) {
        n.agent_mcp_context_compatible = meta_mcp_context_compatible(meta);
        n.strict_guarantee_declared = meta_strict_guarantee_declared(meta);
        if let Some(value) = meta_value(meta, "begira.externalCapabilities", "externalCapabilities")
        {
            // Clave presente: declaración explícita, distinguible
            // de la ausencia (BEG-054). Si no es una lista de
            // textos no vacíos, queda inválida (BEG-085): jamás se
            // lee como ausencia ni como lista vacía válida, aunque
            // las entradas legibles se conserven como declaradas.
            n.external_declaration_present = true;
            match value {
                Json::Arr(items) => {
                    for item in items {
                        match item {
                            Json::Str(s) if !s.trim().is_empty() => {
                                push_unique(&mut n.declared_external, s.trim())
                            }
                            _ => n.external_declaration_invalid = true,
                        }
                    }
                }
                _ => n.external_declaration_invalid = true,
            }
        }
    }
    // El mismo `_meta` puede venir junto a `agentInfo` (tolerancia).
    if !n.agent_mcp_context_compatible || !n.strict_guarantee_declared {
        if let Some(info) = obj_get(result, "agentInfo").and_then(|v| v.as_object()) {
            if let Some(meta) = obj_get(info, "_meta").and_then(|v| v.as_object()) {
                if !n.agent_mcp_context_compatible {
                    n.agent_mcp_context_compatible = meta_mcp_context_compatible(meta);
                }
                if !n.strict_guarantee_declared {
                    n.strict_guarantee_declared = meta_strict_guarantee_declared(meta);
                }
            }
        }
    }
    n
}

// ── Permisos y presentación (puro, sin transporte) ───────────────

/// Una opción de `session/request_permission` tal como la presenta
/// el agente (`optionId`, `kind`, `name`).
#[derive(Clone, Debug, PartialEq)]
pub struct PermissionOption {
    pub option_id: String,
    pub kind: String,
    pub name: String,
}

/// Decisión aplicada a una petición de permiso. `selected` es
/// `Some((option_id, kind))` o `None` (outcome `cancelled`).
#[derive(Clone, Debug, PartialEq)]
pub struct PermissionDecision {
    pub selected: Option<(String, String)>,
    /// Etiqueta de la decisión para la presentación.
    pub decision: &'static str,
    pub decision_source: &'static str,
}

/// Decide una petición de permiso. Contrato de seguridad, en orden:
/// `allow_always`/`reject_always` **jamás**; con la política por
/// defecto (`Deny`) se deniega (`reject_once`, o `cancelled` si no
/// se ofrece); solo `AllowOnce` (decisión explícita de la persona)
/// selecciona `allow_once`. Función pura para poder probarla sin
/// procesos.
pub fn decide_permission(
    options: &[PermissionOption],
    policy: PermissionPolicy,
) -> PermissionDecision {
    let pick = |kind: &str| -> Option<PermissionOption> {
        options.iter().find(|o| o.kind == kind).cloned()
    };
    if policy == PermissionPolicy::AllowOnce {
        if let Some(o) = pick("allow_once") {
            return PermissionDecision {
                selected: Some((o.option_id, o.kind)),
                decision: "allowed_once",
                decision_source: policy.label(),
            };
        }
    }
    if let Some(o) = pick("reject_once") {
        return PermissionDecision {
            selected: Some((o.option_id, o.kind)),
            decision: "rejected_once",
            decision_source: policy.label(),
        };
    }
    PermissionDecision {
        selected: None,
        decision: "cancelled_no_reject_option",
        decision_source: policy.label(),
    }
}

/// Opciones de un `session/request_permission` (puro).
pub fn parse_permission_options(params: &[(String, Json)]) -> Vec<PermissionOption> {
    let mut out = Vec::new();
    if let Some(Json::Arr(items)) = obj_get(params, "options") {
        for item in items {
            let Some(o) = item.as_object() else { continue };
            let (Some(option_id), Some(kind)) =
                (obj_get_str(o, "optionId"), obj_get_str(o, "kind"))
            else {
                continue;
            };
            out.push(PermissionOption {
                option_id: option_id.to_string(),
                kind: kind.to_string(),
                name: obj_get_str(o, "name").unwrap_or("").to_string(),
            });
        }
    }
    out
}

fn truncate_text(text: &str) -> (String, bool) {
    let count = text.chars().count();
    if count <= MAX_ENTRY_TEXT {
        (text.to_string(), false)
    } else {
        (text.chars().take(MAX_ENTRY_TEXT).collect(), true)
    }
}

fn content_text(content: Option<&Json>) -> Option<String> {
    match content {
        Some(Json::Str(s)) => Some(s.clone()),
        Some(v) => v
            .as_object()
            .and_then(|o| obj_get_str(o, "text"))
            .map(|s| s.to_string()),
        None => None,
    }
}

fn content_array_text(items: &[Json]) -> String {
    let mut parts: Vec<String> = Vec::new();
    for item in items {
        if let Some(t) = content_text(Some(item)) {
            parts.push(t);
        }
    }
    parts.join("")
}

/// Clasifica un `session/update` (puro): devuelve
/// `(class, kind, campos)` donde `class` es `proposal`, `result` o
/// `notice` — nunca una petición de permiso, que llega por otro
/// método y se presenta aparte.
pub fn classify_update(update: &[(String, Json)]) -> (&'static str, String, Vec<(String, Json)>) {
    let variant = obj_get_str(update, "sessionUpdate")
        .unwrap_or("")
        .to_string();
    let mut fields: Vec<(String, Json)> = Vec::new();
    if let Some(id) = obj_get_str(update, "messageId") {
        fields.push(("message_id".into(), Json::Str(id.to_string())));
    }
    if let Some(id) = obj_get_str(update, "toolCallId") {
        fields.push(("tool_call_id".into(), Json::Str(id.to_string())));
    }
    match variant.as_str() {
        "agent_message_chunk" | "agent_thought_chunk" => {
            let text = content_text(obj_get(update, "content")).unwrap_or_default();
            let (text, truncated) = truncate_text(&text);
            fields.push(("text".into(), Json::Str(text)));
            if truncated {
                fields.push(("text_truncated".into(), Json::Bool(true)));
            }
            ("proposal", variant, fields)
        }
        "plan" => {
            let mut parts: Vec<String> = Vec::new();
            if let Some(Json::Arr(entries)) = obj_get(update, "entries") {
                for e in entries {
                    if let Some(o) = e.as_object() {
                        if let Some(c) = obj_get_str(o, "content") {
                            parts.push(c.to_string());
                        }
                    }
                }
            }
            let (text, truncated) = truncate_text(&parts.join(" | "));
            fields.push(("text".into(), Json::Str(text)));
            if truncated {
                fields.push(("text_truncated".into(), Json::Bool(true)));
            }
            ("proposal", variant, fields)
        }
        "tool_call" => {
            for key in ["title", "status"] {
                if let Some(v) = obj_get_str(update, key) {
                    fields.push((key.into(), Json::Str(v.to_string())));
                }
            }
            // La clase de la herramienta sale como `tool_kind`:
            // repetir `kind` duplicaría la clave del sobre, que
            // lleva el tipo de evento (BEG-085 AC3).
            if let Some(v) = obj_get_str(update, "kind") {
                fields.push(("tool_kind".into(), Json::Str(v.to_string())));
            }
            ("proposal", variant, fields)
        }
        "tool_call_update" => {
            for key in ["title", "status"] {
                if let Some(v) = obj_get_str(update, key) {
                    fields.push((key.into(), Json::Str(v.to_string())));
                }
            }
            if let Some(v) = obj_get_str(update, "kind") {
                fields.push(("tool_kind".into(), Json::Str(v.to_string())));
            }
            // `content` como array de bloques (resultado) o bloque.
            let text = match obj_get(update, "content") {
                Some(Json::Arr(items)) => content_array_text(items),
                other => content_text(other).unwrap_or_default(),
            };
            if !text.is_empty() {
                let (text, truncated) = truncate_text(&text);
                fields.push(("text".into(), Json::Str(text)));
                if truncated {
                    fields.push(("text_truncated".into(), Json::Bool(true)));
                }
            }
            ("result", variant, fields)
        }
        "user_message_chunk" => {
            let text = content_text(obj_get(update, "content")).unwrap_or_default();
            let (text, _) = truncate_text(&text);
            fields.push(("text".into(), Json::Str(text)));
            ("notice", variant, fields)
        }
        "notice" => {
            for key in ["severity", "title", "description"] {
                if let Some(v) = obj_get_str(update, key) {
                    fields.push((key.into(), Json::Str(v.to_string())));
                }
            }
            ("notice", variant, fields)
        }
        other => {
            if !other.is_empty() {
                fields.push(("session_update".into(), Json::Str(other.to_string())));
            }
            ("notice", "session_update".into(), fields)
        }
    }
}

// ── Transporte stdio ─────────────────────────────────────────────

enum ServerMsg {
    Line(String),
    TooLong,
}

/// SIGKILL numérico para `killpg` (el `Child::kill` de std usa el mismo).
const SIGKILL: i32 = 9;

/// Pone al hijo en su propio grupo de proceso (`setpgid(0,0)` antes
/// del exec): el Ctrl-C de una pseudoterminal llega al grupo en
/// primer plano —este cliente— y ya no mata directamente al agente,
/// que puede así recibir y acusar el `session/cancel` (BEG-080 AC1).
/// En plataformas sin Unix no hace nada.
#[cfg(unix)]
fn put_child_in_own_group(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    extern "C" {
        fn setpgid(pid: i32, pgid: i32) -> i32;
    }
    // SAFETY: la clausura solo invoca setpgid(2), segura en contexto
    // pre-exec; si falla, el spawn falla con el error del sistema y
    // jamás se opera con un grupo equivocado.
    unsafe {
        cmd.pre_exec(|| {
            if setpgid(0, 0) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

#[cfg(not(unix))]
fn put_child_in_own_group(_cmd: &mut Command) {}

/// Termina al grupo completo del hijo y espera al líder: un turno,
/// un grupo de procesos, sin nietos pendientes (BEG-080 AC3).
struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        terminate_child_group(&mut self.0);
    }
}

#[cfg(unix)]
fn terminate_child_group(child: &mut Child) {
    extern "C" {
        fn killpg(pgid: i32, sig: i32) -> i32;
    }
    let pid = child.id() as i32;
    if pid > 1 {
        // SAFETY: `put_child_in_own_group` hizo del pid el pgid del
        // grupo antes del exec, y el hijo aún no ha sido cosechado
        // (este guardián es quien espera), así que ni el pid ni el
        // pgid pueden haberse reutilizado. Si el grupo ya no existe
        // (líder y nietos muertos), `killpg` falla sin efecto y el
        // `kill` directo siguiente cubre al líder rezagado que aún
        // no hubiera ejecutado su `setpgid` en una salida inmediata.
        // Ojo: `killpg` recibe el pgid positivo (a diferencia de
        // `kill(-pgid, …)`); aquí pgid == pid por el `setpgid` previo.
        let _ = unsafe { killpg(pid, SIGKILL) };
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(not(unix))]
fn terminate_child_group(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn spawn_reader(stdout: ChildStdout) -> Receiver<ServerMsg> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        loop {
            let mut buf: Vec<u8> = Vec::new();
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if buf.len() > MAX_LINE_BYTES {
                        let _ = tx.send(ServerMsg::TooLong);
                        break;
                    }
                    let line = String::from_utf8_lossy(&buf).trim().to_string();
                    if tx.send(ServerMsg::Line(line)).is_err() {
                        break;
                    }
                }
            }
        }
    });
    rx
}

fn send_line(stdin: &mut ChildStdin, line: &str) -> bool {
    stdin.write_all(line.as_bytes()).is_ok()
        && stdin.write_all(b"\n").is_ok()
        && stdin.flush().is_ok()
}

/// Notificación ACP `session/cancel` (sin `id`): la única señal de
/// cancelación del protocolo en uso. Enviarla jamás abre un turno.
fn send_cancel_notification(stdin: &mut ChildStdin, session_id: &str) -> bool {
    let cancel = render_escalation_cancel(session_id);
    send_line(stdin, &cancel)
}

// ── Señal de la persona durante el turno (BEG-060) ───────────────

/// SIGINT/SIGTERM observados mientras el turno está abierto: la
/// persona reacciona (Ctrl-C) y la reacción se traduce a la
/// notificación `session/cancel`, no a morir de golpe.
static PERSON_CANCEL: AtomicBool = AtomicBool::new(false);

const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;
/// Polling del bucle del turno mientras no hay cancelación: acota la
/// latencia con la que una señal de la persona se traduce a
/// `session/cancel` (50 ms; sin coste apreciable frente al timeout).
const SIGNAL_POLL: Duration = Duration::from_millis(50);

extern "C" {
    fn signal(signum: i32, handler: usize) -> usize;
}

extern "C" fn on_person_signal(_signum: i32) {
    PERSON_CANCEL.store(true, Ordering::SeqCst);
}

/// Instala el observador de señales de la persona y devuelve los
/// manejadores anteriores (SIGINT, SIGTERM) para restaurarlos.
fn install_person_signal_watch() -> (usize, usize) {
    PERSON_CANCEL.store(false, Ordering::SeqCst);
    let handler = on_person_signal as *const () as usize;
    // SAFETY: el manejador solo escribe un AtomicBool (async-signal
    // safe en la práctica: store atómico sin bloqueo ni asignación).
    let prev_int = unsafe { signal(SIGINT, handler) };
    let prev_term = unsafe { signal(SIGTERM, handler) };
    (prev_int, prev_term)
}

fn restore_person_signal_watch(prev: (usize, usize)) {
    // SAFETY: restaura los manejadores previos tal cual los devolvió
    // `signal` al instalar (0 = SIG_DFL si no había ninguno).
    unsafe {
        signal(SIGINT, prev.0);
        signal(SIGTERM, prev.1);
    }
}

/// Engancha la intención de cancelar (BEG-080 AC1): la primera
/// causa que llega queda como `source` y el flag jamás vuelve a
/// `false` en el turno, aunque el siguiente hecho sea un EOF, un
/// fallo de escritura o un timeout. Devuelve `true` solo en el
/// enganche nuevo. Sin este latch, un EOF que ganaba la carrera al
/// sondeo de la señal borraba la petición de la persona y el turno
/// se presentaba como abandono espontáneo del agente.
fn latch_cancel(
    requested: &mut bool,
    source: &mut Option<&'static str>,
    new_source: &'static str,
) -> bool {
    let newly = !*requested;
    *requested = true;
    if source.is_none() {
        *source = Some(new_source);
    }
    newly
}

/// Engancha la señal de la persona si ya llegó; devuelve si fue un
/// enganche nuevo. Se invoca en las salidas del bucle del turno por
/// EOF o línea demasiado larga, y una última vez —en salidas con
/// error— antes de restaurar el manejador previo.
fn latch_person_cancel(requested: &mut bool, source: &mut Option<&'static str>) -> bool {
    if PERSON_CANCEL.load(Ordering::SeqCst) {
        latch_cancel(requested, source, "person_signal")
    } else {
        false
    }
}

/// Estado de la cancelación pedida por la persona (puro): `none`
/// (no se pidió), `confirmed` (el agente acusa `cancelled`) o
/// `requested_unconfirmed` (respondió otra cosa, o nada: el turno
/// terminó en error tras pedirla). Confirmar exige el acuse del
/// agente (`stopReason:"cancelled"`) además de la petición
/// enganchada (BEG-080 AC2); nunca se confunde lo solicitado con lo
/// confirmado (BEG-060 AC#3).
pub fn cancellation_state(cancel_requested: bool, stop_reason: Option<&str>) -> &'static str {
    if !cancel_requested {
        "none"
    } else if stop_reason == Some("cancelled") {
        "confirmed"
    } else {
        "requested_unconfirmed"
    }
}

/// Prompt de diagnostico System 2 (BEG-129, puro): el texto
/// que un agente ACP recibiria en un `session/prompt` para un
/// caso ambiguo. Lleva solo los resumenes de capsula ya
/// resueltos por el ledger (con su nivel y su base, via
/// `summary_json`) y las preguntas del lote; nunca el detalle
/// ampliable ni elementos no referenciados. La autoridad del
/// turno humano no se menciona como permiso: el prompt solo
/// pide el lote tipado, y abstenerse es valido.
pub fn render_escalation_prompt(
    case_id: &str,
    revision: u64,
    items: &[CapsuleItem],
    questions: &[DecisionQuestion],
) -> String {
    let mut out = format!("begira-system2-diagnosis case={case_id} revision={revision}\n");
    out.push_str("contexto capsula (resumenes con nivel y base):\n");
    for item in items {
        out.push_str(&format!("- {}\n", item.summary_json()));
    }
    out.push_str("preguntas:\n");
    for question in questions {
        out.push_str(&format!(
            "- id={} rule={} kind={}\n",
            question.id,
            question.ask.rule_id,
            question.ask.kind.label()
        ));
    }
    out.push_str(
        "responde el lote tipado; abstenerse por pregunta es valido; \
         la autoridad del turno humano no se toca\n",
    );
    out
}

/// Notificacion ACP `session/cancel` de un escalado (BEG-129):
/// mismo sobre que `send_cancel_notification` (sin `id`), para
/// que el ledger de escalado y el turno interactivo compartan
/// exactamente una forma de cancelacion, que jamas abre turno.
pub fn render_escalation_cancel(session_id: &str) -> String {
    render_notification(
        "session/cancel",
        Json::Obj(vec![("sessionId".into(), Json::Str(session_id.into()))]),
    )
}

/// Mensaje entrante ya clasificado por su forma JSON-RPC.
enum Incoming {
    /// Respuesta a una petición nuestra (`id` numérico esperado).
    Response {
        id: i64,
        result: Option<Vec<(String, Json)>>,
        error: Option<(Json, String)>,
    },
    /// Petición del agente al cliente (conserva su `id` tal cual).
    Request {
        id: Json,
        method: String,
        params: Vec<(String, Json)>,
    },
    /// Notificación del agente (sin `id`).
    Notification {
        method: String,
        params: Vec<(String, Json)>,
    },
    /// Línea no clasificable: se cuenta y se descarta.
    Malformed,
}

fn parse_incoming(line: &str) -> Incoming {
    let Ok(parsed) = parse_json(line) else {
        return Incoming::Malformed;
    };
    let Some(obj) = parsed.as_object() else {
        return Incoming::Malformed;
    };
    let params = obj_get(obj, "params")
        .and_then(|p| p.as_object())
        .map(|o| o.to_vec())
        .unwrap_or_default();
    match (obj_get_str(obj, "method"), obj_get(obj, "id")) {
        (Some(method), Some(id)) => Incoming::Request {
            id: id.clone(),
            method: method.to_string(),
            params,
        },
        (Some(method), None) => Incoming::Notification {
            method: method.to_string(),
            params,
        },
        (None, Some(Json::Num(n))) if n.fract() == 0.0 => {
            let error = obj_get(obj, "error").map(|e| {
                let (code, message) = match e.as_object() {
                    Some(eo) => (
                        obj_get(eo, "code").cloned().unwrap_or(Json::Null),
                        obj_get_str(eo, "message").unwrap_or("").to_string(),
                    ),
                    None => (Json::Null, String::new()),
                };
                (code, message.chars().take(300).collect())
            });
            Incoming::Response {
                id: *n as i64,
                result: obj_get(obj, "result")
                    .and_then(|r| r.as_object())
                    .map(|o| o.to_vec()),
                error,
            }
        }
        _ => Incoming::Malformed,
    }
}

/// Error `-32601`: Begira no ofrece FS ni terminal al agente.
fn rpc_refusal_reply(id: &Json, method: &str) -> String {
    render_error(
        id.clone(),
        -32601,
        &format!("client capability not offered by Begira ACP client: {method}"),
    )
}

// ── Presentador ──────────────────────────────────────────────────

struct Presenter<'a> {
    seq: u64,
    lines: Vec<String>,
    /// Sumidero en vivo (BEG-060 AC#1): recibe cada línea en el
    /// momento de presentarla, en orden de llegada, para que la
    /// persona pueda reaccionar antes de que termine el turno. Las
    /// líneas también se acumulan en `lines` (mismo orden) para el
    /// informe de la ejecución.
    live: &'a mut dyn FnMut(&str),
}

impl<'a> Presenter<'a> {
    fn new(live: &'a mut dyn FnMut(&str)) -> Self {
        Self {
            seq: 0,
            lines: Vec::new(),
            live,
        }
    }

    fn push(&mut self, class: &str, kind: &str, fields: Vec<(String, Json)>) {
        self.seq += 1;
        let mut all = vec![
            ("seq".into(), Json::Num(self.seq as f64)),
            ("class".into(), Json::Str(class.into())),
            ("kind".into(), Json::Str(kind.into())),
        ];
        // Las claves del sobre son suyas y están reservadas
        // (BEG-085 AC3): un campo con el mismo nombre repetiría
        // la clave en el JSON emitido. La clase de la herramienta
        // se nombra aparte (`tool_kind`), el tipo de evento va en
        // `kind` y la clase de presentación en `class`.
        all.extend(
            fields
                .into_iter()
                .filter(|(k, _)| k != "seq" && k != "class" && k != "kind"),
        );
        let line = render(&Json::Obj(all));
        self.lines.push(line.clone());
        (self.live)(&line);
    }
}

/// Fases previas al turno: negociación o sesión no obtenidas.
enum Abort {
    Degraded {
        reason: &'static str,
        evidence: Vec<(String, Json)>,
    },
    Unavailable {
        reason: &'static str,
        evidence: Vec<(String, Json)>,
    },
}

fn ev_str(key: &str, value: &str) -> (String, Json) {
    (key.to_string(), Json::Str(value.to_string()))
}

struct Counters {
    permission_requests: u64,
    permissions_rejected: u64,
    permissions_allowed_once: u64,
    permissions_cancelled: u64,
    refused_client_capabilities: u64,
    malformed_lines: u64,
    /// Actualizaciones del agente llegadas tras pedir la
    /// cancelación: registradas como tardías, nunca vigentes.
    late_updates_after_cancel: u64,
}

impl Default for Counters {
    fn default() -> Self {
        Self {
            permission_requests: 0,
            permissions_rejected: 0,
            permissions_allowed_once: 0,
            permissions_cancelled: 0,
            refused_client_capabilities: 0,
            malformed_lines: 0,
            late_updates_after_cancel: 0,
        }
    }
}

/// Resumen final común a todos los desenlaces. `turns_sent` es el
/// número de `session/prompt` enviados (0 si se abortó antes,
/// 1 en un turno): tras cancelar nunca crece.
#[allow(clippy::too_many_arguments)]
fn final_entry(
    present: &mut Presenter,
    state: &str,
    reason: Option<&str>,
    evidence: Vec<(String, Json)>,
    negotiation: Option<&Negotiation>,
    mcp: &McpOffer,
    session_id: Option<&str>,
    stop_reason: Option<&str>,
    cancelled_requested: bool,
    cancellation: &str,
    cancel_source: Option<&str>,
    outcome_uncertain: bool,
    turns_sent: u64,
    counters: &Counters,
    has_socket: bool,
) {
    // Alcance anunciado (BEG-054): sin negociación, desconocido;
    // con ella, el estado derivado de su declaración. La etiqueta
    // estricta exige garantía verificada y protocolo compatible.
    let (strict, decl_state, verification, scope, limit, basis): (
        bool,
        &str,
        &str,
        &str,
        Vec<String>,
        Vec<String>,
    ) = match negotiation {
        Some(n) => (
            n.strict_observer(),
            n.external_declaration_state(),
            n.capability_verification(),
            n.observer_scope(),
            n.observer_limit(),
            n.observer_basis(),
        ),
        None => (
            false,
            "absent",
            "absent_unverified",
            "unknown",
            vec!["agent_external_capabilities_unknown:declaration_absent".into()],
            Vec::new(),
        ),
    };
    let arr = |items: &[String]| Json::Arr(items.iter().map(|e| Json::Str(e.clone())).collect());
    let mut fields: Vec<(String, Json)> = vec![
        ("state".into(), Json::Str(state.into())),
        (
            "protocol_version".into(),
            Json::Num(PROTOCOL_VERSION as f64),
        ),
        ("strict_observer".into(), Json::Bool(strict)),
        ("external_declaration".into(), Json::Str(decl_state.into())),
        (
            "capability_verification".into(),
            Json::Str(verification.into()),
        ),
        ("observer_scope".into(), Json::Str(scope.into())),
        ("observer_limit".into(), arr(&limit)),
        ("observer_basis".into(), arr(&basis)),
        (
            "reading_alternative".into(),
            Json::Str(READING_ALTERNATIVE.into()),
        ),
        ("mcp_context".into(), mcp.to_json()),
        ("turns_sent".into(), Json::Num(turns_sent as f64)),
        ("new_turn_started".into(), Json::Bool(false)),
        (
            "cancelled_requested".into(),
            Json::Bool(cancelled_requested),
        ),
        ("cancellation".into(), Json::Str(cancellation.into())),
        (
            "cancel_source".into(),
            cancel_source
                .map(|s| Json::Str(s.to_string()))
                .unwrap_or(Json::Null),
        ),
        // Sin acuse del agente tras pedir la cancelación, el
        // desenlace real queda incierto y se dice explícito
        // (BEG-080 AC3), nunca disfrazado de completado ni de
        // abandono espontáneo.
        ("outcome_uncertain".into(), Json::Bool(outcome_uncertain)),
        (
            "late_updates_after_cancel".into(),
            Json::Num(counters.late_updates_after_cancel as f64),
        ),
        (
            "permission_requests".into(),
            Json::Num(counters.permission_requests as f64),
        ),
        (
            "permissions_rejected".into(),
            Json::Num(counters.permissions_rejected as f64),
        ),
        (
            "permissions_allowed_once".into(),
            Json::Num(counters.permissions_allowed_once as f64),
        ),
        (
            "permissions_cancelled".into(),
            Json::Num(counters.permissions_cancelled as f64),
        ),
        (
            "refused_client_capabilities".into(),
            Json::Num(counters.refused_client_capabilities as f64),
        ),
        (
            "malformed_lines".into(),
            Json::Num(counters.malformed_lines as f64),
        ),
        (
            "http_session".into(),
            Json::Str(
                (if has_socket {
                    "unaffected_by_this_client"
                } else {
                    "not_contacted"
                })
                .into(),
            ),
        ),
        // Alternativa HTTP conservada (BEG-060 AC#3): disponible
        // cuando la persona declaró una sesión Begira (`--socket`);
        // este cliente jamás la escribe, ni tras cancelar ni ante
        // un agente incompatible (alcance desconocido, no estricto).
        ("http_alternative_available".into(), Json::Bool(has_socket)),
    ];
    if let Some(r) = reason {
        fields.push(("reason".into(), Json::Str(r.into())));
    }
    if !evidence.is_empty() {
        fields.push(("evidence".into(), Json::Obj(evidence)));
    }
    if let Some(s) = session_id {
        fields.push(("session_id".into(), Json::Str(s.into())));
    }
    if let Some(s) = stop_reason {
        fields.push(("stop_reason".into(), Json::Str(s.into())));
    }
    if let Some(n) = negotiation {
        fields.push((
            "agent_name".into(),
            n.agent_name.clone().map(Json::Str).unwrap_or(Json::Null),
        ));
    }
    present.push("system", "final", fields);
}

fn finish_abort(
    mut present: Presenter,
    abort: Abort,
    negotiation: Option<&Negotiation>,
    mcp: &McpOffer,
    counters: &Counters,
    has_socket: bool,
) -> AcpReport {
    // Sin turno no hubo cancelación que distinguir.
    let (state, reason, evidence) = match abort {
        Abort::Degraded { reason, evidence } => ("degraded", reason, evidence),
        Abort::Unavailable { reason, evidence } => ("unavailable", reason, evidence),
    };
    final_entry(
        &mut present,
        state,
        Some(reason),
        evidence,
        negotiation,
        mcp,
        None,
        None,
        false,
        "none",
        None,
        false,
        0,
        counters,
        has_socket,
    );
    AcpReport {
        lines: present.lines,
        exit_code: 1,
    }
}

/// Espera una respuesta con `id` esperado durante las fases previas
/// (initialize / session-new). Las peticiones del agente se rechazan
/// (-32601) y las notificaciones se conservan como entradas previas;
/// nada de eso abre sesión por sí solo. El plazo es de inactividad
/// total acotado por `timeout` desde el último mensaje útil.
fn await_response(
    rx: &Receiver<ServerMsg>,
    stdin: &mut ChildStdin,
    expected_id: i64,
    timeout: Duration,
    phase: &'static str,
    early: &mut Vec<(String, String, Vec<(String, Json)>)>,
    counters: &mut Counters,
) -> Result<Vec<(String, Json)>, Abort> {
    let deadline = Instant::now() + timeout;
    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err(Abort::Unavailable {
                reason: "agent_unavailable",
                evidence: vec![ev_str("detail", "timeout"), ev_str("phase", phase)],
            });
        }
        let line = match rx.recv_timeout(deadline - now) {
            Ok(ServerMsg::Line(l)) => l,
            Ok(ServerMsg::TooLong) => {
                return Err(Abort::Unavailable {
                    reason: "malformed_response",
                    evidence: vec![ev_str("detail", "line_too_large"), ev_str("phase", phase)],
                })
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                return Err(Abort::Unavailable {
                    reason: "agent_unavailable",
                    evidence: vec![ev_str("detail", "timeout"), ev_str("phase", phase)],
                })
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return Err(Abort::Unavailable {
                    reason: "agent_unavailable",
                    evidence: vec![ev_str("detail", "eof"), ev_str("phase", phase)],
                })
            }
        };
        match parse_incoming(&line) {
            Incoming::Malformed => counters.malformed_lines += 1,
            Incoming::Response { id, result, error } if id == expected_id => {
                if let Some((code, message)) = error {
                    return Err(Abort::Degraded {
                        reason: if phase == "initialize" {
                            "initialize_failed"
                        } else {
                            "session_new_failed"
                        },
                        evidence: vec![
                            ev_str("phase", phase),
                            ("code".into(), code),
                            ev_str("message", &message),
                        ],
                    });
                }
                return result.ok_or(Abort::Unavailable {
                    reason: "malformed_response",
                    evidence: vec![ev_str("detail", "missing_result"), ev_str("phase", phase)],
                });
            }
            Incoming::Response { .. } => {
                early.push(("notice".into(), "unmatched_response".into(), Vec::new()));
            }
            Incoming::Request { id, method, .. } => {
                counters.refused_client_capabilities += 1;
                let _ = send_line(stdin, &rpc_refusal_reply(&id, &method));
                early.push((
                    "notice".into(),
                    "refused_client_capability".into(),
                    vec![ev_str("method", &method)],
                ));
            }
            Incoming::Notification { method, params } => {
                early.push(("notice".into(), method, params));
            }
        }
    }
}

fn flush_early(present: &mut Presenter, early: &mut Vec<(String, String, Vec<(String, Json)>)>) {
    for (class, kind, fields) in early.drain(..) {
        present.push(&class, &kind, fields);
    }
}

/// Ejecuta un turno ACP completo contra el agente declarado:
/// negociación → sesión → un único prompt → fin (o cancelación).
/// Ver el módulo para el contrato de presentación, permisos,
/// contexto MCP y observador estricto.
pub fn run_turn(cfg: &AcpConfig, live: &mut dyn FnMut(&str)) -> AcpReport {
    let mut present = Presenter::new(live);
    let mut counters = Counters::default();
    let mut early: Vec<(String, String, Vec<(String, Json)>)> = Vec::new();
    let has_socket = cfg.socket.is_some();
    // Sin negociación todavía no hay compatibilidad que declarar.
    let pending_mcp = McpOffer {
        requested: cfg.with_mcp_context,
        offered: false,
        reason: if cfg.with_mcp_context {
            "agent_did_not_declare_mcp_context_compatibility"
        } else {
            "not_requested_by_person"
        },
    };

    let Some((prog, rest)) = cfg.command.split_first() else {
        let abort = Abort::Unavailable {
            reason: "agent_unavailable",
            evidence: vec![ev_str("detail", "empty_command")],
        };
        return finish_abort(present, abort, None, &pending_mcp, &counters, has_socket);
    };
    let mut command = Command::new(prog);
    command
        .args(rest)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // BEG-080 AC1: grupo propio para el hijo (ver `ChildGuard` al
    // terminar). Sin esto, el Ctrl-C de la PTY mataba al agente en
    // el mismo grupo en primer plano antes del `session/cancel`.
    put_child_in_own_group(&mut command);
    let mut child = match command.spawn() {
        Ok(c) => c,
        Err(_) => {
            let abort = Abort::Unavailable {
                reason: "agent_unavailable",
                evidence: vec![ev_str("detail", "spawn_failed")],
            };
            return finish_abort(present, abort, None, &pending_mcp, &counters, has_socket);
        }
    };
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let abort = Abort::Unavailable {
            reason: "agent_unavailable",
            evidence: vec![ev_str("detail", "no_stdio")],
        };
        return finish_abort(present, abort, None, &pending_mcp, &counters, has_socket);
    };
    let _guard = ChildGuard(child);
    let rx = spawn_reader(stdout);

    // ── 1. initialize (id 1): Begira no ofrece FS ni terminal. ──
    let init_params = Json::Obj(vec![
        ("protocolVersion".into(), Json::Num(PROTOCOL_VERSION as f64)),
        (
            "clientCapabilities".into(),
            Json::Obj(vec![
                (
                    "fs".into(),
                    Json::Obj(vec![
                        ("readTextFile".into(), Json::Bool(false)),
                        ("writeTextFile".into(), Json::Bool(false)),
                    ]),
                ),
                ("terminal".into(), Json::Bool(false)),
            ]),
        ),
        (
            "clientInfo".into(),
            Json::Obj(vec![
                ("name".into(), Json::Str("begira".into())),
                ("title".into(), Json::Str("Begira".into())),
                (
                    "version".into(),
                    Json::Str(env!("CARGO_PKG_VERSION").into()),
                ),
            ]),
        ),
    ]);
    if !send_line(&mut stdin, &render_request(1, "initialize", init_params)) {
        let abort = Abort::Unavailable {
            reason: "agent_unavailable",
            evidence: vec![
                ev_str("detail", "write_failed"),
                ev_str("phase", "initialize"),
            ],
        };
        return finish_abort(present, abort, None, &pending_mcp, &counters, has_socket);
    }
    let init_result = match await_response(
        &rx,
        &mut stdin,
        1,
        cfg.timeout,
        "initialize",
        &mut early,
        &mut counters,
    ) {
        Ok(r) => r,
        Err(abort) => {
            return finish_abort(present, abort, None, &pending_mcp, &counters, has_socket)
        }
    };
    let negotiation = parse_negotiation(&init_result);
    let mcp = decide_mcp_offer(
        cfg.with_mcp_context,
        has_socket,
        negotiation.agent_mcp_context_compatible,
    );
    present.push(
        "system",
        "negotiation",
        vec![("negotiation".into(), negotiation.to_json(&mcp))],
    );
    flush_early(&mut present, &mut early);
    if !negotiation.protocol_compatible() {
        // Degradación limpia: sin `session/new`, sin turno a medias.
        let abort = Abort::Degraded {
            reason: "incompatible_protocol_version",
            evidence: vec![
                ("expected".into(), Json::Num(PROTOCOL_VERSION as f64)),
                (
                    "got".into(),
                    negotiation
                        .protocol_got
                        .map(|n| Json::Num(n as f64))
                        .unwrap_or(Json::Null),
                ),
            ],
        };
        return finish_abort(
            present,
            abort,
            Some(&negotiation),
            &mcp,
            &counters,
            has_socket,
        );
    }

    // ── 2. session/new (id 2): contexto MCP solo si mutuo. ──
    let mut mcp_servers: Vec<Json> = Vec::new();
    if mcp.offered {
        let exe = std::env::current_exe()
            .unwrap_or_else(|_| PathBuf::from("begira"))
            .to_string_lossy()
            .into_owned();
        let socket = cfg
            .socket
            .as_ref()
            .expect("offered implies socket")
            .to_string_lossy()
            .into_owned();
        mcp_servers.push(Json::Obj(vec![
            ("name".into(), Json::Str("begira".into())),
            ("command".into(), Json::Str(exe)),
            (
                "args".into(),
                Json::Arr(vec![
                    Json::Str("mcp".into()),
                    Json::Str("--socket".into()),
                    Json::Str(socket),
                ]),
            ),
            ("env".into(), Json::Arr(Vec::new())),
        ]));
    }
    let new_params = Json::Obj(vec![
        (
            "cwd".into(),
            Json::Str(cfg.cwd.to_string_lossy().into_owned()),
        ),
        ("mcpServers".into(), Json::Arr(mcp_servers)),
    ]);
    if !send_line(&mut stdin, &render_request(2, "session/new", new_params)) {
        let abort = Abort::Unavailable {
            reason: "agent_unavailable",
            evidence: vec![
                ev_str("detail", "write_failed"),
                ev_str("phase", "session_new"),
            ],
        };
        return finish_abort(
            present,
            abort,
            Some(&negotiation),
            &mcp,
            &counters,
            has_socket,
        );
    }
    let session_result = match await_response(
        &rx,
        &mut stdin,
        2,
        cfg.timeout,
        "session_new",
        &mut early,
        &mut counters,
    ) {
        Ok(r) => r,
        Err(abort) => {
            return finish_abort(
                present,
                abort,
                Some(&negotiation),
                &mcp,
                &counters,
                has_socket,
            )
        }
    };
    flush_early(&mut present, &mut early);
    let Some(session_id) = obj_get_str(&session_result, "sessionId").map(|s| s.to_string()) else {
        let abort = Abort::Unavailable {
            reason: "malformed_response",
            evidence: vec![
                ev_str("detail", "missing_session_id"),
                ev_str("phase", "session_new"),
            ],
        };
        return finish_abort(
            present,
            abort,
            Some(&negotiation),
            &mcp,
            &counters,
            has_socket,
        );
    };

    // ── 3. session/prompt (id 3): el único turno de esta ejecución.
    let prompt_params = Json::Obj(vec![
        ("sessionId".into(), Json::Str(session_id.clone())),
        (
            "prompt".into(),
            Json::Arr(vec![Json::Obj(vec![
                ("type".into(), Json::Str("text".into())),
                ("text".into(), Json::Str(cfg.prompt_text.clone())),
            ])]),
        ),
    ]);
    if !send_line(
        &mut stdin,
        &render_request(3, "session/prompt", prompt_params),
    ) {
        let abort = Abort::Unavailable {
            reason: "agent_unavailable",
            evidence: vec![ev_str("detail", "write_failed"), ev_str("phase", "prompt")],
        };
        return finish_abort(
            present,
            abort,
            Some(&negotiation),
            &mcp,
            &counters,
            has_socket,
        );
    }
    let turns_sent: u64 = 1;

    // Bucle del turno: actualizaciones, permisos y la respuesta al
    // prompt, presentados a medida que llegan. La cancelación se
    // dispara por plazo declarado o por señal explícita de la
    // persona (SIGINT/SIGTERM) con el turno abierto: se envía UNA
    // notificación `session/cancel` y después solo se espera la
    // respuesta pendiente — jamás otro `session/prompt`. Lo que el
    // agente emita tras la petición es tardío: se registra como tal
    // y no reanuda el turno ni se presenta como vigente (BEG-060).
    let prev_signals = install_person_signal_watch();
    let cancel_at = cfg.cancel_after.map(|d| Instant::now() + d);
    // BEG-080: la intención se engancha una sola vez y persiste
    // (incluso con EOF); el envío se intenta como máximo una vez.
    // `cancel_sent` solo dice que la escritura llegó al agente: la
    // confirmación exige además su acuse `cancelled` (ver abajo).
    let mut cancel_requested = false;
    let mut cancel_attempted = false;
    let mut cancel_sent = false;
    let mut cancel_source: Option<&'static str> = None;
    let mut last_rx = Instant::now();
    let mut stop_reason: Option<String> = None;
    let mut turn_error: Option<(Json, String)> = None;
    'turn: loop {
        let now = Instant::now();
        if !cancel_attempted && !cancel_requested {
            // La señal de la persona manda sobre el plazo si coinciden.
            if PERSON_CANCEL.load(Ordering::SeqCst) {
                latch_cancel(&mut cancel_requested, &mut cancel_source, "person_signal");
            } else if cancel_at.map(|at| now >= at).unwrap_or(false) {
                latch_cancel(&mut cancel_requested, &mut cancel_source, "deadline");
            }
        }
        if cancel_requested && !cancel_attempted {
            // Como máximo una notificación `session/cancel` por turno:
            // el intento se consume aquí haya o no escritura posible.
            cancel_attempted = true;
            let source = cancel_source.unwrap_or("person_signal");
            present.push(
                "notice",
                "cancel_requested",
                vec![
                    ev_str("method", "session/cancel"),
                    ev_str("cancel_source", source),
                    ev_str("cancellation", "requested"),
                ],
            );
            if !send_cancel_notification(&mut stdin, &session_id) {
                // La intención queda enganchada: el desenlace la
                // presentará como solicitada no confirmada e
                // incierta, jamás como abandono espontáneo.
                turn_error = Some((Json::Null, "cancel_write_failed".into()));
                break 'turn;
            }
            cancel_sent = true;
            last_rx = Instant::now();
            continue 'turn;
        }
        if now.duration_since(last_rx) >= cfg.timeout {
            turn_error = Some((Json::Null, "timeout_mid_turn".into()));
            break 'turn;
        }
        let mut wait = cfg.timeout - now.duration_since(last_rx);
        if !cancel_attempted {
            if let Some(at) = cancel_at {
                if at > now {
                    wait = wait.min(at - now);
                }
            }
            // Acotar la espera para reaccionar a la señal de la persona.
            wait = wait.min(SIGNAL_POLL);
        }
        let line = match rx.recv_timeout(wait) {
            Ok(ServerMsg::Line(l)) => l,
            Ok(ServerMsg::TooLong) => {
                latch_person_cancel(&mut cancel_requested, &mut cancel_source);
                counters.malformed_lines += 1;
                turn_error = Some((Json::Null, "line_too_large".into()));
                break 'turn;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue 'turn,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                // EOF no borra la señal ya recibida (BEG-080 AC1): se
                // engancha lo que haya llegado antes de declarar el
                // fin, y el desenlace distingue esta cancelación de
                // consola del abandono espontáneo del agente.
                latch_person_cancel(&mut cancel_requested, &mut cancel_source);
                turn_error = Some((Json::Null, "eof_mid_turn".into()));
                break 'turn;
            }
        };
        last_rx = Instant::now();
        match parse_incoming(&line) {
            Incoming::Malformed => counters.malformed_lines += 1,
            Incoming::Response { id, result, error } if id == 3 => {
                if let Some(err) = error {
                    turn_error = Some(err);
                } else if let Some(res) = result {
                    stop_reason = obj_get_str(&res, "stopReason").map(|s| s.to_string());
                    if stop_reason.is_none() {
                        turn_error = Some((Json::Null, "missing_stop_reason".into()));
                    }
                } else {
                    turn_error = Some((Json::Null, "missing_result".into()));
                }
                break 'turn;
            }
            Incoming::Response { .. } => {
                present.push("notice", "unmatched_response", Vec::new());
            }
            Incoming::Request { id, method, params }
                if method == "session/request_permission" && cancel_sent =>
            {
                // Permiso tardío (BEG-060): la persona ya canceló; no
                // se presenta como petición accionable ni se decide
                // por política: se responde `cancelled` y se registra.
                counters.permission_requests += 1;
                counters.permissions_cancelled += 1;
                let mut fields: Vec<(String, Json)> = vec![
                    ev_str("after_cancel_requested", "true"),
                    ev_str("decision", "cancelled_after_cancel_request"),
                ];
                if let Some(tc) = obj_get(&params, "toolCall").and_then(|v| v.as_object()) {
                    for key in ["toolCallId", "title", "kind"] {
                        if let Some(v) = obj_get_str(tc, key) {
                            // `tool_kind`: `kind` es el tipo de
                            // evento del sobre (BEG-085 AC3).
                            let out_key = if key == "kind" { "tool_kind" } else { key };
                            fields.push((out_key.to_string(), Json::Str(v.to_string())));
                        }
                    }
                }
                present.push("notice", "late_permission_after_cancel", fields);
                let reply = render_result(
                    id.clone(),
                    Json::Obj(vec![(
                        "outcome".into(),
                        Json::Obj(vec![("outcome".into(), Json::Str("cancelled".into()))]),
                    )]),
                );
                if !send_line(&mut stdin, &reply) {
                    turn_error = Some((Json::Null, "permission_write_failed".into()));
                    break 'turn;
                }
            }
            Incoming::Request { id, method, params } if method == "session/request_permission" => {
                counters.permission_requests += 1;
                let options = parse_permission_options(&params);
                let decision = decide_permission(&options, cfg.permission);
                match decision.decision {
                    "allowed_once" => counters.permissions_allowed_once += 1,
                    "rejected_once" => counters.permissions_rejected += 1,
                    _ => counters.permissions_cancelled += 1,
                }
                let outcome: Json = match &decision.selected {
                    Some((option_id, _kind)) => Json::Obj(vec![
                        ("outcome".into(), Json::Str("selected".into())),
                        ("optionId".into(), Json::Str(option_id.clone())),
                    ]),
                    None => Json::Obj(vec![("outcome".into(), Json::Str("cancelled".into()))]),
                };
                let mut fields: Vec<(String, Json)> = Vec::new();
                if let Some(tc) = obj_get(&params, "toolCall").and_then(|v| v.as_object()) {
                    for key in ["toolCallId", "title", "kind", "status"] {
                        if let Some(v) = obj_get_str(tc, key) {
                            // `tool_kind`: `kind` es el tipo de
                            // evento del sobre (BEG-085 AC3).
                            let out_key = if key == "kind" { "tool_kind" } else { key };
                            fields.push((out_key.to_string(), Json::Str(v.to_string())));
                        }
                    }
                }
                fields.push((
                    "options".into(),
                    Json::Arr(
                        options
                            .iter()
                            .map(|o| {
                                Json::Obj(vec![
                                    ("option_id".into(), Json::Str(o.option_id.clone())),
                                    ("kind".into(), Json::Str(o.kind.clone())),
                                    ("name".into(), Json::Str(o.name.clone())),
                                ])
                            })
                            .collect(),
                    ),
                ));
                fields.push(("auto_approved".into(), Json::Bool(false)));
                fields.push(("decision".into(), Json::Str(decision.decision.into())));
                fields.push((
                    "decision_source".into(),
                    Json::Str(decision.decision_source.into()),
                ));
                match &decision.selected {
                    Some((option_id, kind)) => {
                        fields.push(("selected_option_id".into(), Json::Str(option_id.clone())));
                        fields.push(("selected_kind".into(), Json::Str(kind.clone())));
                    }
                    None => {
                        fields.push(("selected_option_id".into(), Json::Null));
                        fields.push(("selected_kind".into(), Json::Null));
                    }
                }
                fields.push(("executed_by_begira".into(), Json::Bool(false)));
                // Alcance visible al decidir (BEG-054): la persona
                // no aprueba a ciegas la etiqueta del agente.
                fields.push((
                    "observer_scope".into(),
                    Json::Str(negotiation.observer_scope().into()),
                ));
                fields.push((
                    "strict_observer".into(),
                    Json::Bool(negotiation.strict_observer()),
                ));
                fields.push((
                    "external_declaration".into(),
                    Json::Str(negotiation.external_declaration_state().into()),
                ));
                fields.push((
                    "capability_verification".into(),
                    Json::Str(negotiation.capability_verification().into()),
                ));
                fields.push((
                    "observer_limit".into(),
                    Json::Arr(
                        negotiation
                            .observer_limit()
                            .iter()
                            .map(|e| Json::Str(e.clone()))
                            .collect(),
                    ),
                ));
                fields.push((
                    "observer_basis".into(),
                    Json::Arr(
                        negotiation
                            .observer_basis()
                            .iter()
                            .map(|e| Json::Str(e.clone()))
                            .collect(),
                    ),
                ));
                fields.push((
                    "reading_alternative".into(),
                    Json::Str(negotiation.reading_alternative().into()),
                ));
                present.push("permission_request", "session/request_permission", fields);
                let reply = render_result(id.clone(), Json::Obj(vec![("outcome".into(), outcome)]));
                if !send_line(&mut stdin, &reply) {
                    turn_error = Some((Json::Null, "permission_write_failed".into()));
                    break 'turn;
                }
            }
            Incoming::Request { id, method, .. } => {
                // fs/*, terminal/* o cualquier otra llamada del agente
                // al cliente: Begira no las ofrece y no ejecuta nada.
                counters.refused_client_capabilities += 1;
                present.push(
                    "notice",
                    "refused_client_capability",
                    vec![ev_str("method", &method)],
                );
                if !send_line(&mut stdin, &rpc_refusal_reply(&id, &method)) {
                    turn_error = Some((Json::Null, "refusal_write_failed".into()));
                    break 'turn;
                }
            }
            Incoming::Notification { method, params } if method == "session/update" => {
                let foreign = obj_get_str(&params, "sessionId")
                    .map(|s| s != session_id.as_str())
                    .unwrap_or(false);
                let update = obj_get(&params, "update")
                    .and_then(|u| u.as_object())
                    .map(|o| o.to_vec())
                    .unwrap_or_default();
                if foreign {
                    present.push("notice", "foreign_session_update", Vec::new());
                } else if cancel_sent {
                    // Respuesta tardía (BEG-060): llegó tras pedir la
                    // cancelación; no reanuda el turno ni se presenta
                    // como propuesta/resultado vigente. Se registra
                    // marcada como tardía (con su clase/origen) y se cuenta.
                    counters.late_updates_after_cancel += 1;
                    let (class, kind, fields) = classify_update(&update);
                    let mut late_fields: Vec<(String, Json)> = vec![
                        ev_str("late_class", class),
                        ev_str("late_kind", &kind),
                        ("session_id".into(), Json::Str(session_id.clone())),
                    ];
                    if let Some((_, text)) = fields.iter().find(|(k, _)| k == "text") {
                        late_fields.push(("late_text".into(), text.clone()));
                    }
                    present.push("notice", "late_update_after_cancel", late_fields);
                } else {
                    let (class, kind, mut fields) = classify_update(&update);
                    fields.push(("session_id".into(), Json::Str(session_id.clone())));
                    present.push(class, &kind, fields);
                }
            }
            Incoming::Notification { method, .. } => {
                present.push("notice", &method, Vec::new());
            }
        }
    }

    // ── 4. Desenlace del turno (sin iniciar ninguno nuevo). ──
    // Última oportunidad de enganchar la señal en una salida con
    // error (EOF, timeout o error de escritura): el manejador sigue
    // instalado hasta aquí (BEG-080 AC1). En la vía de respuesta el
    // turno ya terminó observado y no se reescribe a posteriori.
    if turn_error.is_some() {
        latch_person_cancel(&mut cancel_requested, &mut cancel_source);
    }
    restore_person_signal_watch(prev_signals);
    if let Some((code, message)) = turn_error {
        // Sin acuse del agente en esta vía, una cancelación pedida
        // queda solicitada no confirmada y con el desenlace
        // marcado incierto de forma explícita (BEG-080 AC2/AC3);
        // sin petición, es el abandono/fallo espontáneo de siempre.
        let cancellation = cancellation_state(cancel_requested, None);
        let outcome_uncertain = cancel_requested;
        let (state, exit_code) = if cancel_requested {
            ("cancelled_unconfirmed", 3)
        } else {
            ("unavailable", 1)
        };
        let evidence = vec![
            ("code".into(), code),
            ev_str("message", &message),
            ev_str(
                "cancelled_requested",
                if cancel_requested { "true" } else { "false" },
            ),
            ev_str("cancellation", cancellation),
            ("outcome_uncertain".into(), Json::Bool(outcome_uncertain)),
        ];
        // El resumen conserva turns_sent=1: ya hubo prompt. El
        // guardián del hijo (al soltar al retornar) señaliza a todo
        // su grupo dentro del plazo ya vencido: sin pendientes.
        final_entry(
            &mut present,
            state,
            Some("turn_failed"),
            evidence,
            Some(&negotiation),
            &mcp,
            Some(&session_id),
            None,
            cancel_requested,
            cancellation,
            cancel_source,
            outcome_uncertain,
            turns_sent,
            &counters,
            has_socket,
        );
        return AcpReport {
            lines: present.lines,
            exit_code,
        };
    }
    let stop = stop_reason.unwrap_or_default();
    let cancellation = cancellation_state(cancel_requested, Some(&stop));
    // Solicitada ≠ confirmada (BEG-060 AC#3): confirmada solo si el
    // agente respondió `cancelled`; si cerró el turno pese a la
    // petición, el desenlace lo declara (`cancelled_unconfirmed`)
    // en vez de disfrazarlo de completado mudo.
    let (state, exit_code) = match cancellation {
        "confirmed" => ("cancelled", 3),
        "requested_unconfirmed" => ("cancelled_unconfirmed", 3),
        _ => ("completed", 0),
    };
    // Resultado del turno, distinguible de propuestas y permisos.
    present.push(
        "result",
        "turn_outcome",
        vec![
            ("stop_reason".into(), Json::Str(stop.clone())),
            ("cancelled_requested".into(), Json::Bool(cancel_requested)),
            ("cancellation".into(), Json::Str(cancellation.into())),
            (
                "cancel_source".into(),
                cancel_source
                    .map(|s| Json::Str(s.to_string()))
                    .unwrap_or(Json::Null),
            ),
            (
                "late_updates_after_cancel".into(),
                Json::Num(counters.late_updates_after_cancel as f64),
            ),
            ("new_turn_started".into(), Json::Bool(false)),
        ],
    );
    final_entry(
        &mut present,
        state,
        None,
        Vec::new(),
        Some(&negotiation),
        &mcp,
        Some(&session_id),
        Some(&stop),
        cancel_requested,
        cancellation,
        cancel_source,
        // El agente acusó el fin del turno (stopReason observado):
        // el desenlace es conocido, aunque la cancelación quede
        // solicitada sin confirmar. Incierto es solo sin acuse.
        false,
        turns_sent,
        &counters,
        has_socket,
    );
    AcpReport {
        lines: present.lines,
        exit_code,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(text: &str) -> Vec<(String, Json)> {
        parse_json(text).unwrap().as_object().unwrap().to_vec()
    }

    fn result_with(caps_extra: &str) -> Vec<(String, Json)> {
        obj(&format!(
            "{{\"protocolVersion\":1,\"agentCapabilities\":{{\"loadSession\":false,\
             \"promptCapabilities\":{{\"image\":false,\"audio\":false,\"embeddedContext\":true}},\
             \"mcpCapabilities\":{{\"http\":false,\"sse\":false}}{caps_extra}}},\
             \"agentInfo\":{{\"name\":\"stub\",\"version\":\"1.0\"}},\"authMethods\":[]}}"
        ))
    }

    #[test]
    fn negotiation_parses_caps_and_extension_declarations() {
        let n = parse_negotiation(&result_with(
            ",\"_meta\":{\"begira.mcpContext\":true,\
             \"begira.externalCapabilities\":[\"terminal\",\"filesystem\"]}",
        ));
        assert!(n.protocol_compatible());
        assert_eq!(n.protocol_got, Some(1));
        assert_eq!(n.agent_name.as_deref(), Some("stub"));
        assert!(n.prompt_embedded_context);
        assert!(!n.mcp_http && !n.mcp_sse);
        assert!(n.agent_mcp_context_compatible);
        assert_eq!(n.declared_external, vec!["terminal", "filesystem"]);
        assert!(!n.strict_observer());
        assert_eq!(
            n.observer_limit(),
            vec![
                "agent_external_capability_not_isolated:terminal",
                "agent_external_capability_not_isolated:filesystem",
            ]
        );
    }

    #[test]
    fn negotiation_without_declarations_is_unknown_and_mcp_not_declared() {
        // BEG-054 AC#1: declaración ausente = alcance desconocido,
        // jamás observador estricto por lista vacía.
        let n = parse_negotiation(&result_with(""));
        assert!(n.protocol_compatible());
        assert!(!n.strict_observer());
        assert_eq!(
            n.observer_limit(),
            vec!["agent_external_capabilities_unknown:declaration_absent"]
        );
        assert!(!n.agent_mcp_context_compatible);
        // Sin campos: todo omitido es no soportado, versión ausente
        // no es la 1 → incompatible (degradación), nunca a medias.
        let bare = parse_negotiation(&obj("{}"));
        assert_eq!(bare.protocol_got, None);
        assert!(!bare.protocol_compatible());
        let v2 = parse_negotiation(&obj("{\"protocolVersion\":2}"));
        assert!(!v2.protocol_compatible());
    }

    #[test]
    fn mcp_transports_announced_count_as_external_capability() {
        let text = "{\"protocolVersion\":1,\"agentCapabilities\":\
                    {\"mcpCapabilities\":{\"http\":true,\"sse\":false}}}";
        let n = parse_negotiation(&obj(text));
        assert_eq!(n.declared_external, vec!["mcp-transport-http"]);
        assert!(!n.strict_observer());
    }

    #[test]
    fn explicit_empty_without_guarantee_stays_unknown() {
        // BEG-054: vacía explícita ≠ garantía verificada.
        let n = parse_negotiation(&result_with(
            ",\"_meta\":{\"begira.externalCapabilities\":[]}",
        ));
        assert_eq!(n.external_declaration_state(), "empty");
        assert!(n.external_declaration_present);
        assert!(!n.strict_guarantee_declared);
        assert!(!n.strict_observer());
        assert_eq!(n.observer_scope(), "unknown");
        assert_eq!(
            n.observer_limit(),
            vec!["agent_external_capabilities_unknown:no_verified_guarantee"]
        );
        assert_eq!(
            n.observer_basis(),
            vec!["agent_declared_no_external_capabilities"]
        );
        let absent = parse_negotiation(&result_with(""));
        assert_eq!(absent.external_declaration_state(), "absent");
        assert!(absent.observer_basis().is_empty());
    }

    #[test]
    fn verified_guarantee_allows_strict_label_with_visible_basis() {
        // BEG-054 AC#3: solo declaración vacía explícita + garantía
        // declarada + sin capacidades anunciadas permite lo estricto.
        let n = parse_negotiation(&result_with(
            ",\"_meta\":{\"begira.externalCapabilities\":[],\
             \"begira.strictObserverGuarantee\":true}",
        ));
        assert!(n.verified_strict_guarantee());
        assert!(n.strict_observer());
        assert_eq!(n.observer_scope(), "verified_strict_observer");
        assert!(n.observer_limit().is_empty());
        assert_eq!(
            n.observer_basis(),
            vec![
                "agent_declared_no_external_capabilities",
                "agent_declared_strict_observer_guarantee",
                "begira_offers_no_filesystem_or_terminal_to_agent",
            ]
        );
        // Garantía sin declaración vacía explícita: no basta.
        let solo = parse_negotiation(&result_with(
            ",\"_meta\":{\"begira.strictObserverGuarantee\":true}",
        ));
        assert!(solo.strict_guarantee_declared);
        assert!(!solo.strict_observer());
        assert_eq!(solo.observer_scope(), "unknown");
        // Garantía contradicha por capacidades declaradas: no estricto.
        let contra = parse_negotiation(&result_with(
            ",\"_meta\":{\"begira.externalCapabilities\":[\"terminal\"],\
             \"begira.strictObserverGuarantee\":true}",
        ));
        assert!(!contra.strict_observer());
        assert_eq!(contra.observer_scope(), "declared_external_capabilities");
        assert_eq!(
            contra.observer_limit(),
            vec!["agent_external_capability_not_isolated:terminal"]
        );
        assert_eq!(
            contra.reading_alternative(),
            "acp_proposal_result_presentation_with_permission_gating"
        );
    }

    #[test]
    fn invalid_external_declaration_is_neither_absent_nor_empty() {
        // BEG-085 AC1: cuatro estados separados (ausente, vacía
        // válida, inválida, presente). Una declaración presente
        // pero no-lista, o con entradas no textuales/en blanco,
        // hoy se confunde con ausente o con vacía válida.
        let non_list = parse_negotiation(&result_with(
            ",\"_meta\":{\"begira.externalCapabilities\":\"terminal\"}",
        ));
        assert_eq!(non_list.external_declaration_state(), "invalid");
        assert_eq!(non_list.observer_scope(), "unknown");
        assert!(!non_list.strict_observer());
        assert!(
            non_list
                .observer_limit()
                .iter()
                .any(|l| l.contains("declaration_invalid")),
            "{:?}",
            non_list.observer_limit()
        );

        let bad_entries = parse_negotiation(&result_with(
            ",\"_meta\":{\"begira.externalCapabilities\":[123,null,\"\",\"  \"]}",
        ));
        assert_eq!(bad_entries.external_declaration_state(), "invalid");
        assert!(bad_entries.declared_external.is_empty());
        assert!(!bad_entries.strict_observer());

        let mixed = parse_negotiation(&result_with(
            ",\"_meta\":{\"begira.externalCapabilities\":[\"terminal\",123],\
             \"begira.strictObserverGuarantee\":true}",
        ));
        assert_eq!(mixed.external_declaration_state(), "invalid");
        assert_eq!(mixed.declared_external, vec!["terminal"]);
        assert!(!mixed.strict_observer(), "inválida bloquea la garantía");
        assert_eq!(mixed.observer_scope(), "declared_external_capabilities");
        assert!(mixed
            .observer_limit()
            .iter()
            .any(|l| l == "agent_external_capability_not_isolated:terminal"));
        assert!(mixed
            .observer_limit()
            .iter()
            .any(|l| l.contains("declaration_invalid")));

        // Garantía con solo entradas inválidas: jamás estricto.
        let contra = parse_negotiation(&result_with(
            ",\"_meta\":{\"begira.externalCapabilities\":[123],\
             \"begira.strictObserverGuarantee\":true}",
        ));
        assert!(!contra.strict_observer());
        assert_eq!(contra.external_declaration_state(), "invalid");
    }

    #[test]
    fn declared_capabilities_carry_declared_label_in_basis() {
        // BEG-085 AC2: una capacidad solo declarada se identifica
        // como declarada (no comprobada) en el fundamento visible,
        // que negociación, permiso y resumen comparten.
        let n = parse_negotiation(&result_with(
            ",\"_meta\":{\"begira.externalCapabilities\":[\"terminal\",\"filesystem\"]}",
        ));
        assert_eq!(n.external_declaration_state(), "declared");
        assert!(
            n.observer_basis()
                .iter()
                .any(|b| b == "declared_external_capability:terminal"),
            "{:?}",
            n.observer_basis()
        );
        assert!(n
            .observer_basis()
            .iter()
            .any(|b| b == "declared_external_capability:filesystem"));
        // BEG-085 AC2: procedimiento uniforme y honesto por estado.
        assert_eq!(n.capability_verification(), "declared_unverified");
        let absent = parse_negotiation(&result_with(""));
        assert_eq!(absent.capability_verification(), "absent_unverified");
        let empty = parse_negotiation(&result_with(
            ",\"_meta\":{\"begira.externalCapabilities\":[]}",
        ));
        assert_eq!(empty.capability_verification(), "declared_empty_unverified");
        let invalid = parse_negotiation(&result_with(
            ",\"_meta\":{\"begira.externalCapabilities\":[123]}",
        ));
        assert_eq!(invalid.capability_verification(), "invalid_unverified");
        let strict = parse_negotiation(&result_with(
            ",\"_meta\":{\"begira.externalCapabilities\":[],\
             \"begira.strictObserverGuarantee\":true}",
        ));
        assert_eq!(
            strict.capability_verification(),
            "declared_empty_form_checked"
        );
    }

    #[test]
    fn classify_tool_call_separates_event_kind_from_tool_kind() {
        // BEG-085 AC3: la clase de la herramienta no repite la
        // clave `kind` del sobre (tipo de evento).
        let (_, _, fields) = classify_update(&obj(
            "{\"sessionUpdate\":\"tool_call\",\"toolCallId\":\"c1\",\
             \"title\":\"Probar\",\"kind\":\"execute\",\"status\":\"pending\"}",
        ));
        assert!(
            fields
                .iter()
                .any(|(k, v)| k == "tool_kind" && v == &Json::Str("execute".into())),
            "{fields:?}"
        );
        assert!(
            !fields.iter().any(|(k, _)| k == "kind"),
            "sin campo kind duplicado: {fields:?}"
        );
        let (_, _, fields) = classify_update(&obj(
            "{\"sessionUpdate\":\"tool_call_update\",\"toolCallId\":\"c1\",\
             \"kind\":\"read\",\"status\":\"completed\"}",
        ));
        assert!(
            fields
                .iter()
                .any(|(k, v)| k == "tool_kind" && v == &Json::Str("read".into())),
            "{fields:?}"
        );
        assert!(!fields.iter().any(|(k, _)| k == "kind"));
    }

    #[test]
    fn mcp_offer_requires_mutual_declaration() {
        assert_eq!(
            decide_mcp_offer(false, true, true).reason,
            "not_requested_by_person"
        );
        assert!(!decide_mcp_offer(true, false, true).offered);
        let no_agent = decide_mcp_offer(true, true, false);
        assert!(!no_agent.offered);
        assert_eq!(
            no_agent.reason,
            "agent_did_not_declare_mcp_context_compatibility"
        );
        let yes = decide_mcp_offer(true, true, true);
        assert!(yes.offered);
        assert_eq!(yes.reason, "mutually_declared");
    }

    fn options() -> Vec<PermissionOption> {
        vec![
            PermissionOption {
                option_id: "allow-1".into(),
                kind: "allow_once".into(),
                name: "Permitir una vez".into(),
            },
            PermissionOption {
                option_id: "always-1".into(),
                kind: "allow_always".into(),
                name: "Permitir siempre".into(),
            },
            PermissionOption {
                option_id: "reject-1".into(),
                kind: "reject_once".into(),
                name: "Rechazar una vez".into(),
            },
        ]
    }

    #[test]
    fn permission_default_denies_and_never_selects_allow_always() {
        let d = decide_permission(&options(), PermissionPolicy::Deny);
        assert_eq!(d.selected, Some(("reject-1".into(), "reject_once".into())));
        assert_eq!(d.decision, "rejected_once");
        // AllowOnce solo selecciona allow_once, jamás allow_always.
        let d = decide_permission(&options(), PermissionPolicy::AllowOnce);
        assert_eq!(d.selected, Some(("allow-1".into(), "allow_once".into())));
        assert_eq!(d.decision, "allowed_once");
        // Sin reject_once ofrecida: cancelled, no un permiso inventado.
        let only_allow = vec![options()[0].clone(), options()[1].clone()];
        let d = decide_permission(&only_allow, PermissionPolicy::Deny);
        assert_eq!(d.selected, None);
        assert_eq!(d.decision, "cancelled_no_reject_option");
        // AllowOnce sin allow_once ofrecida tampoco inventa una:
        // cae a reject_once si se ofrece.
        let d = decide_permission(&options()[1..], PermissionPolicy::AllowOnce);
        assert_eq!(d.selected, Some(("reject-1".into(), "reject_once".into())));
    }

    #[test]
    fn classify_update_separates_proposal_result_and_notice() {
        let (class, kind, fields) =
            classify_update(&obj("{\"sessionUpdate\":\"agent_message_chunk\",\
             \"content\":{\"type\":\"text\",\"text\":\"te propongo mirar X\"}}"));
        assert_eq!((class, kind.as_str()), ("proposal", "agent_message_chunk"));
        let text = fields
            .iter()
            .find(|(k, _)| k == "text")
            .map(|(_, v)| v.clone());
        assert_eq!(text, Some(Json::Str("te propongo mirar X".into())));

        let (class, kind, _) = classify_update(&obj(
            "{\"sessionUpdate\":\"tool_call\",\"toolCallId\":\"c1\",\
             \"title\":\"Probar\",\"kind\":\"execute\",\"status\":\"pending\"}",
        ));
        assert_eq!((class, kind.as_str()), ("proposal", "tool_call"));

        let (class, kind, fields) = classify_update(&obj(
            "{\"sessionUpdate\":\"tool_call_update\",\"toolCallId\":\"c1\",\
             \"status\":\"completed\",\"content\":[{\"type\":\"text\",\"text\":\"salida\"}]}",
        ));
        assert_eq!((class, kind.as_str()), ("result", "tool_call_update"));
        assert!(fields
            .iter()
            .any(|(k, v)| k == "text" && v == &Json::Str("salida".into())));

        let (class, kind, _) = classify_update(&obj(
            "{\"sessionUpdate\":\"usage_update\",\"used\":10,\"size\":100}",
        ));
        assert_eq!(class, "notice");
        assert_eq!(kind, "session_update");
    }

    #[test]
    fn incoming_classifies_rpc_shapes() {
        match parse_incoming(
            "{\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{\"stopReason\":\"cancelled\"}}",
        ) {
            Incoming::Response { id, result, .. } => {
                assert_eq!(id, 3);
                let r = result.unwrap();
                assert_eq!(obj_get_str(&r, "stopReason"), Some("cancelled"));
            }
            _ => panic!("respuesta no clasificada"),
        }
        match parse_incoming(
            "{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"session/request_permission\",\"params\":{}}",
        ) {
            Incoming::Request { id, method, .. } => {
                assert_eq!(id, Json::Num(9.0));
                assert_eq!(method, "session/request_permission");
            }
            _ => panic!("petición no clasificada"),
        }
        match parse_incoming("{\"jsonrpc\":\"2.0\",\"method\":\"session/cancel\",\"params\":{}}") {
            Incoming::Notification { method, .. } => assert_eq!(method, "session/cancel"),
            _ => panic!("notificación no clasificada"),
        }
        assert!(matches!(parse_incoming("{esto no}"), Incoming::Malformed));
        // La respuesta de permiso lleva el outcome anidado ACP.
        let reply = render_result(
            Json::Num(9.0),
            Json::Obj(vec![(
                "outcome".into(),
                Json::Obj(vec![
                    ("outcome".into(), Json::Str("selected".into())),
                    ("optionId".into(), Json::Str("reject-1".into())),
                ]),
            )]),
        );
        assert!(
            reply.contains("\"outcome\":{\"outcome\":\"selected\",\"optionId\":\"reject-1\"}"),
            "{reply}"
        );
        let refusal = rpc_refusal_reply(&Json::Num(5.0), "fs/read_text_file");
        assert!(refusal.contains("\"code\":-32601"), "{refusal}");
    }

    #[test]
    fn cancellation_states_distinguish_requested_from_confirmed() {
        // BEG-060 AC#3: solicitada ≠ confirmada, nunca «completed» mudo.
        assert_eq!(cancellation_state(false, None), "none");
        assert_eq!(cancellation_state(false, Some("end_turn")), "none");
        assert_eq!(cancellation_state(false, Some("cancelled")), "none");
        assert_eq!(cancellation_state(true, Some("cancelled")), "confirmed");
        assert_eq!(
            cancellation_state(true, Some("end_turn")),
            "requested_unconfirmed"
        );
        assert_eq!(
            cancellation_state(true, Some("max_turn_requests")),
            "requested_unconfirmed"
        );
        // Sin respuesta del agente (error/timeout tras pedirla):
        // sigue solicitada, jamás confirmada.
        assert_eq!(cancellation_state(true, None), "requested_unconfirmed");
    }

    #[test]
    fn cancel_latch_persists_and_first_source_wins() {
        // BEG-080 AC1/AC2: la intención enganchada no se borra (ni
        // con un EOF posterior, que no toca este estado) y un turno
        // conoce una sola causa: la primera que llegó.
        let mut requested = false;
        let mut source: Option<&'static str> = None;
        assert!(latch_cancel(&mut requested, &mut source, "person_signal"));
        assert!(requested);
        assert_eq!(source, Some("person_signal"));
        // Reenganchar (otra señal, o el plazo) no crea una segunda
        // cancelación ni reescribe la causa ya registrada.
        assert!(!latch_cancel(&mut requested, &mut source, "deadline"));
        assert!(!latch_cancel(&mut requested, &mut source, "person_signal"));
        assert!(requested);
        assert_eq!(source, Some("person_signal"));
        assert_eq!(cancellation_state(requested, None), "requested_unconfirmed");
        assert_eq!(
            cancellation_state(requested, Some("cancelled")),
            "confirmed"
        );
    }

    #[test]
    fn presenter_reserves_envelope_keys_against_duplicate_json_keys() {
        // BEG-085 AC3: ni un campo `kind`/`class`/`seq` repetido
        // puede duplicar la clave del sobre en el JSON emitido.
        let mut sink = |_: &str| {};
        let mut presenter = Presenter::new(&mut sink);
        presenter.push(
            "proposal",
            "tool_call",
            vec![
                ev_str("kind", "execute"),
                ev_str("class", "otra"),
                ev_str("seq", "99"),
                ev_str("tool_kind", "execute"),
            ],
        );
        let line = &presenter.lines[0];
        assert_eq!(line.matches("\"kind\":").count(), 1, "{line}");
        assert_eq!(line.matches("\"class\":").count(), 1, "{line}");
        assert_eq!(line.matches("\"seq\":").count(), 1, "{line}");
        assert!(
            line.contains("\"kind\":\"tool_call\"") && line.contains("\"tool_kind\":\"execute\""),
            "{line}"
        );
    }

    #[test]
    fn presenter_emits_live_in_arrival_order() {
        // BEG-060 AC#1: el sumidero recibe cada línea al presentarla,
        // en el mismo orden que el informe acumulado (seq creciente).
        use std::cell::RefCell;
        use std::rc::Rc;
        let seen: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let sink_seen = seen.clone();
        let mut sink = move |line: &str| {
            sink_seen.borrow_mut().push(line.to_string());
        };
        let mut presenter = Presenter::new(&mut sink);
        presenter.push(
            "proposal",
            "agent_message_chunk",
            vec![ev_str("text", "uno")],
        );
        assert_eq!(seen.borrow().len(), 1, "la primera línea ya salió en vivo");
        presenter.push("permission_request", "session/request_permission", vec![]);
        presenter.push("result", "tool_call_update", vec![ev_str("text", "tres")]);
        assert_eq!(*seen.borrow(), presenter.lines);
        for (i, line) in presenter.lines.iter().enumerate() {
            assert!(
                line.contains(&format!("\"seq\":{}", i + 1)),
                "orden de llegada (seq {}): {line}",
                i + 1
            );
        }
    }

    #[test]
    fn escalation_prompt_carries_only_summaries_with_level_and_basis() {
        // BEG-129: el prompt System 2 lleva el resumen con
        // nivel+base del item referenciado y la pregunta; el
        // detalle ampliable jamas viaja en el prompt.
        use crate::capsule::CapsuleItem;
        use crate::decision::{DecisionAsk, DecisionQuestion, QuestionKind};
        use crate::ontology::{BasisRef, ObservationLevel};
        let item = CapsuleItem {
            reference: "e-1".to_string(),
            kind: "entity",
            level: Some(ObservationLevel::Observed),
            basis: BasisRef::source("situation.feed"),
            absent_reason: None,
            subject: None,
            summary: "\"entity_id\":\"app\"".to_string(),
            detail: "\"detalle\":\"SECRETO-DETALLE\"".to_string(),
        };
        let question = DecisionQuestion {
            id: "q1".to_string(),
            ask: DecisionAsk {
                rule_id: "reflex.operation_timeout".to_string(),
                kind: QuestionKind::Bool,
            },
            context: None,
        };
        let prompt = render_escalation_prompt("case-1", 7, &[item], &[question]);
        assert!(prompt.contains("\"ref\":\"e-1\""), "{prompt}");
        assert!(prompt.contains("\"level\":\"observed\""), "{prompt}");
        assert!(prompt.contains("situation.feed"), "{prompt}");
        assert!(prompt.contains("id=q1"), "{prompt}");
        assert!(prompt.contains("revision=7"), "{prompt}");
        assert!(!prompt.contains("SECRETO-DETALLE"), "{prompt}");
        assert!(!prompt.contains("\"detail\""), "{prompt}");
    }

    #[test]
    fn escalation_cancel_is_notification_without_id() {
        // BEG-129: la cancelacion de un escalado es la misma
        // notificacion session/cancel sin id del turno ACP.
        let line = render_escalation_cancel("sess-9");
        assert!(line.contains("\"method\":\"session/cancel\""), "{line}");
        assert!(line.contains("\"sessionId\":\"sess-9\""), "{line}");
        assert!(!line.contains("\"id\":"), "{line}");
    }
}
