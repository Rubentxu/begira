//! Transporte remoto opcional de solo lectura (BEG-036).
//!
//! La instalación básica no abre nada fuera del socket Unix local:
//! este módulo solo actúa si la persona crea explícitamente una
//! invitación (`POST /remote/invite` sobre el socket `0600`) y lanza
//! explícitamente uno de los dos transportes remotos:
//!
//! - **Directo** (`begira remote listen --socket RUTA --listen IP:P`):
//!   un listener TCP en la interfaz y puerto concretos que la persona
//!   escribió. Nada escucha antes de ese comando.
//! - **Retransmitido** (`begira remote relay --socket RUTA`): el mismo
//!   proxy de solo lectura hablando HTTP por stdin/stdout, pensado
//!   para viajar dentro de una conexión SSH ya existente
//!   (`ssh HOST begira remote relay --socket RUTA`, ver
//!   `begira remote query --ssh`). No abre ningún servidor nuevo: la
//!   conectividad la pone SSH, que ya autentica la máquina remota.
//!
//! La invitación es explícita, de **solo lectura** y está ligada a
//! (instancia de sesión, identidad del destinatario, caducidad): un
//! token opaco de 128 bits que solo se entrega una vez al crearla.
//! Sin invitación válida no hay respuesta del supervisor (401/403),
//! y la lista local (`GET /remote/invites`) muestra siempre quién es
//! el destinatario de cada invitación viva: ese es el indicador
//! visible en el extremo local. Revocar una invitación (o la sesión
//! entera) impiden nuevas consultas al instante porque el proxy
//! revalida la invitación contra el supervisor en **cada** petición,
//! sin caché.
//!
//! El proxy solo reenvía `GET /status`, `GET /wait`, `GET /events`
//! y `GET /process`. Todo lo demás (incluido `DELETE /revoke`, los
//! POST de turno/marcas/guía/dominio y las propias rutas `/remote*`)
//! recibe `403 read_only` sin tocar el socket local: el otro extremo
//! nunca escribe.
//!
//! La reanudación tras una pérdida reutiliza el cursor de eventos
//! de BEG-003 (`GET /events?since=N`): el cliente reanuda desde su
//! cursor y, si la retención ya no lo alcanza (`truncated:true`) o
//! el cursor no pertenece a esta vida de la sesión
//! (`cursor_ahead`), la presentación lo declara como hueco
//! (`gap_declared`) en vez de inventar estado. Para `/wait` la
//! reanudación es re-preguntar: el supervisor conserva el resultado.
//!
//! Una escritura fallida, una salida del transporte con error o
//! una respuesta vacía o inválida se clasifican como interrupción
//! (`Interrupted`): `query` no devuelve un estado HTTP inventado
//! y la presentación declara `connection_lost` ofreciendo el
//! cursor conocido (o re-preguntar), sin afirmar hueco ni
//! no-hueco. Una respuesta HTTP válida, en cambio, es un
//! resultado aunque el comando del transporte termine con código
//! distinto de cero (BEG-050): el fin de comando no es el fallo
//! de conexión.
//!
//! La persona distingue los transportes en la presentación: el
//! proxy etiqueta cada respuesta con `X-Begira-Transport:
//! direct|relayed` y `begira remote query` imprime
//! `"transport"` + `"connection"` (`directa`/`retransmitida`). La
//! etiqueta describe el modo del extremo Begira alcanzado (listener
//! directo o relay por stdio); un `ssh -L` delante de un listener
//! directo sigue anunciando `direct`, así que para anunciar
//! `relayed` hay que usar el modo relay.
//!
//! Seguridad declarada: el transporte directo es HTTP en claro
//! sobre la interfaz que la persona elige; el token viaja en claro
//! si esa interfaz es una LAN. Para eso existe el modo
//! retransmitido sobre SSH. Solo `std`: ni TLS ni dependencias.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::client;
use crate::guide::percent_encode;
use crate::protocol::{
    parse_request_head, render_http_response, Request, Route,
};

/// TTL mínimo aceptado para una invitación (ms).
pub const MIN_TTL_MS: u64 = 50;
/// TTL máximo aceptado para una invitación (ms): 24 h.
pub const MAX_TTL_MS: u64 = 86_400_000;
/// TTL por defecto al crear una invitación (ms): 1 h.
pub const DEFAULT_TTL_MS: u64 = 3_600_000;
/// Cabecera HTTP máxima leída por el proxy (igual que el supervisor).
const MAX_HEAD_BYTES: usize = 8192;
/// Invitaciones activas máximas del almacén de sesión (BEG-109):
/// al llenarse, las muertas se descartan y, si aun así no hay
/// hueco, la creación se rechaza declarada — jamás se expulsa
/// una activa en silencio (eso revocaría accesos en uso).
pub const MAX_INVITES: usize = 256;

/// Modo del transporte remoto alcanzado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    /// Listener TCP explícito (`remote listen`).
    Direct,
    /// Relay por stdin/stdout sobre una conexión existente (SSH).
    Relayed,
}

impl Transport {
    pub fn as_str(self) -> &'static str {
        match self {
            Transport::Direct => "direct",
            Transport::Relayed => "relayed",
        }
    }

    /// Etiqueta para la persona en la presentación.
    pub fn connection_label(self) -> &'static str {
        match self {
            Transport::Direct => "directa",
            Transport::Relayed => "retransmitida",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "direct" => Some(Transport::Direct),
            "relayed" => Some(Transport::Relayed),
            _ => None,
        }
    }
}

/// Identidad de destinatario aceptable: 1..=96 caracteres de
/// `[A-Za-z0-9._@-]`. Sin comillas, controles ni separadores de
/// query: puede citarse en JSON, en la lista local visible y en la
/// evidencia sin escapar. Es una etiqueta declarada por la persona
/// al crear la invitación, no una identidad autenticada por Begira
/// (la autenticación del canal, si la hay, la pone SSH/TLS/rela).
pub fn valid_recipient(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 96
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'@'))
}

/// Formato aceptable de token presentado: 32 hex (128 bits).
pub fn valid_token_format(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn new_token() -> String {
    // 128 bits desde /dev/urandom cuando existe; si no, mezcla de
    // reloj de pared, pid y contador (mismo criterio que el turno
    // BEG-022, declarado como degradación y no como secreto fuerte).
    // OJO: /dev/urandom no tiene EOF; se piden exactamente 16 bytes
    // (un read_to_end sobre ese dispositivo no termina nunca).
    if let Ok(mut file) = std::fs::File::open("/dev/urandom") {
        let mut bytes = [0u8; 16];
        if file.read_exact(&mut bytes).is_ok() {
            let mut out = String::with_capacity(32);
            for b in bytes {
                out.push_str(&format!("{b:02x}"));
            }
            return out;
        }
    }
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mixed = nanos
        ^ ((std::process::id() as u128) << 64)
        ^ ((n as u128).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    format!("{mixed:032x}")
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn json_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Extrae el valor de una clave string `"clave":"valor"` de un JSON
/// producido por esta casa (sin escapes que resolver salvo `\"`).
pub fn json_str_value(body: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\":\"");
    let start = body.find(&needle)? + needle.len();
    let mut out = String::new();
    let mut chars = body[start..].chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => {
                let next = chars.next()?;
                if next == '"' {
                    out.push('"');
                } else {
                    out.push('\\');
                    out.push(next);
                }
            }
            c => out.push(c),
        }
    }
    None
}

/// Extrae el valor de una clave entera `"clave":123`.
pub fn json_u64_value(body: &str, key: &str) -> Option<u64> {
    let needle = format!("\"{key}\":");
    let start = body.find(&needle)? + needle.len();
    let rest = &body[start..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

fn json_bool_value(body: &str, key: &str) -> bool {
    body.contains(&format!("\"{key}\":true"))
}

/// Una invitación de solo lectura. El token solo existe en claro en
/// la respuesta de creación; en la lista local nunca se muestra.
#[derive(Clone, Debug)]
struct Invitation {
    recipient: String,
    token: String,
    expires_at_ms: u64,
    deadline: Instant,
    revoked: bool,
}

impl Invitation {
    fn state_at(&self, now: Instant, session_revoked: bool) -> &'static str {
        if session_revoked || self.revoked {
            "revoked"
        } else if now >= self.deadline {
            "expired"
        } else {
            "active"
        }
    }
}

/// Motivo cerrado de una validación denegada.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DenyReason {
    Invalid,
    Expired,
    Revoked,
    RecipientMismatch,
    SessionRevoked,
}

impl DenyReason {
    pub fn as_str(self) -> &'static str {
        match self {
            DenyReason::Invalid => "invite_invalid",
            DenyReason::Expired => "invite_expired",
            DenyReason::Revoked => "invite_revoked",
            DenyReason::RecipientMismatch => "recipient_mismatch",
            DenyReason::SessionRevoked => "session_revoked",
        }
    }
}

/// Vista validada de una invitación (sin token).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedInvite {
    pub recipient: String,
    pub instance: String,
    pub expires_at_ms: u64,
}

/// Almacén en memoria de invitaciones de una sesión. Ligado a una
/// única instancia: una invitación creada en otra sesión (otro
/// supervisor, otro almacén) no valida aquí porque su token no
/// existe en este almacén.
pub struct InvitationStore {
    instance: String,
    invites: Vec<Invitation>,
    session_revoked: bool,
}

fn token_eq(a: &str, b: &str) -> bool {
    // Comparación sin salida temprana por byte (el token es opaco).
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = (a.len() ^ b.len()) as u8;
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= x ^ y;
    }
    diff == 0
}

impl InvitationStore {
    pub fn new(instance: String) -> Self {
        Self {
            instance,
            invites: Vec::new(),
            session_revoked: false,
        }
    }

    /// Crea una invitación para `recipient` con la caducidad dada.
    /// Devuelve el JSON de creación (único momento con el token)
    /// o, si el almacén está lleno de activas, el JSON de rechazo
    /// declarado `too_many_active_invites` (BEG-109).
    pub fn create_json(&mut self, recipient: &str, ttl_ms: u64) -> String {
        // Acotar el almacén de la sesión: primero se descartan
        // las invitaciones ya muertas (revocadas/caducadas); si
        // aun así no hay hueco, se rechaza sin crear nada.
        if self.invites.len() >= MAX_INVITES {
            let now = Instant::now();
            let revoked = self.session_revoked;
            self.invites
                .retain(|inv| inv.state_at(now, revoked) == "active");
        }
        if self.invites.len() >= MAX_INVITES {
            return format!(
                "{{\"error\":\"too_many_active_invites\",\"state\":\"refused\",\"max_active_invites\":{},\"active_invites\":{}}}",
                MAX_INVITES,
                self.invites.len()
            );
        }
        let token = new_token();
        let expires_at_ms = now_ms() + ttl_ms;
        self.invites.push(Invitation {
            recipient: recipient.to_string(),
            token: token.clone(),
            expires_at_ms,
            deadline: Instant::now() + Duration::from_millis(ttl_ms),
            revoked: false,
        });
        format!(
            "{{\"instance\":\"{}\",\"recipient\":\"{}\",\"token\":\"{}\",\
             \"access\":\"read_only\",\"state\":\"active\",\
             \"expires_at_ms\":{},\"expires_in_ms\":{},\
             \"indicator\":\"lectura-remota para {} (instancia {}, caduca en {} ms)\"}}",
            json_escape(&self.instance),
            json_escape(recipient),
            token,
            expires_at_ms,
            ttl_ms,
            json_escape(recipient),
            json_escape(&self.instance),
            ttl_ms,
        )
    }

    /// Lista visible local: ningún token, siempre el destinatario.
    pub fn list_json(&self) -> String {
        let now = Instant::now();
        let items: Vec<String> = self
            .invites
            .iter()
            .map(|inv| {
                format!(
                    "{{\"recipient\":\"{}\",\"instance\":\"{}\",\"access\":\"read_only\",\
                     \"state\":\"{}\",\"expires_at_ms\":{}}}",
                    json_escape(&inv.recipient),
                    json_escape(&self.instance),
                    inv.state_at(now, self.session_revoked),
                    inv.expires_at_ms,
                )
            })
            .collect();
        format!(
            "{{\"instance\":\"{}\",\"access\":\"read_only\",\"invites\":[{}]}}",
            json_escape(&self.instance),
            items.join(",")
        )
    }

    /// Revalida una invitación presentada: instancia (implícita en
    /// el almacén), destinatario declarado y caducidad/revocación.
    pub fn validate(
        &self,
        recipient: &str,
        token: &str,
    ) -> Result<ValidatedInvite, DenyReason> {
        if self.session_revoked {
            return Err(DenyReason::SessionRevoked);
        }
        let Some(inv) = self.invites.iter().find(|inv| token_eq(&inv.token, token)) else {
            return Err(DenyReason::Invalid);
        };
        if inv.recipient != recipient {
            return Err(DenyReason::RecipientMismatch);
        }
        if inv.revoked {
            return Err(DenyReason::Revoked);
        }
        if Instant::now() >= inv.deadline {
            return Err(DenyReason::Expired);
        }
        Ok(ValidatedInvite {
            recipient: inv.recipient.clone(),
            instance: self.instance.clone(),
            expires_at_ms: inv.expires_at_ms,
        })
    }

    /// JSON de validación para el proxy (nunca incluye el token).
    pub fn validate_json(&self, recipient: &str, token: &str) -> (u16, String) {
        match self.validate(recipient, token) {
            Ok(view) => (
                200,
                format!(
                    "{{\"valid\":true,\"recipient\":\"{}\",\"instance\":\"{}\",\
                     \"access\":\"read_only\",\"expires_at_ms\":{}}}",
                    json_escape(&view.recipient),
                    json_escape(&view.instance),
                    view.expires_at_ms,
                ),
            ),
            Err(reason) => (
                403,
                format!(
                    "{{\"valid\":false,\"error\":\"{}\",\"access\":\"read_only\"}}",
                    reason.as_str()
                ),
            ),
        }
    }

    /// Revoca todas las invitaciones de un destinatario al instante.
    /// Devuelve true si alguna estaba activa.
    pub fn revoke_recipient(&mut self, recipient: &str) -> bool {
        let now = Instant::now();
        let mut any = false;
        for inv in &mut self.invites {
            if inv.recipient == recipient
                && inv.state_at(now, self.session_revoked) == "active"
            {
                inv.revoked = true;
                any = true;
            }
        }
        any
    }

    /// Revoca una invitación por su token (uso del propietario local).
    pub fn revoke_token(&mut self, token: &str) -> bool {
        let now = Instant::now();
        let mut any = false;
        for inv in &mut self.invites {
            if token_eq(&inv.token, token)
                && inv.state_at(now, self.session_revoked) == "active"
            {
                inv.revoked = true;
                any = true;
            }
        }
        any
    }

    /// Revocar la sesión (BEG-001) revoca también lo remoto.
    pub fn revoke_all(&mut self) {
        self.session_revoked = true;
        for inv in &mut self.invites {
            inv.revoked = true;
        }
    }
}

fn reason_for(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        _ => "Unknown",
    }
}

fn render_remote_response(
    status: u16,
    reason: &str,
    body: &str,
    transport: Transport,
    recipient: Option<&str>,
    instance: Option<&str>,
) -> Vec<u8> {
    let mut extra = format!(
        "X-Begira-Transport: {}\r\nX-Begira-Access: read_only\r\n",
        transport.as_str()
    );
    if let Some(r) = recipient {
        if valid_recipient(r) {
            extra.push_str(&format!("X-Begira-Recipient: {r}\r\n"));
        }
    }
    if let Some(i) = instance {
        if !i.is_empty() && !i.contains(['\r', '\n']) {
            extra.push_str(&format!("X-Begira-Instance: {i}\r\n"));
        }
    }
    // render_http_response no admite cabeceras extra: se inserta la
    // línea de cabecera extra antes de la línea en blanco.
    let base = render_http_response(status, reason, body);
    let text = String::from_utf8_lossy(&base);
    match text.find("\r\n\r\n") {
        Some(idx) => {
            // `extra` trae sus líneas terminadas en \r\n: se abre con
            // el \r\n que separa la cabecera previa y se consume el
            // primero de los dos del terminador original, para no
            // pegar la primera línea ni duplicar la línea en blanco.
            let mut out =
                format!("{}\r\n{}", &text[..idx], extra).into_bytes();
            out.extend_from_slice(text[idx + 2..].as_bytes());
            out
        }
        None => base,
    }
}

/// Cabeceras de una petición entrante (solo las dos que importan,
/// leídas en crudo; nunca se conservan tras responder).
fn header_value<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    for line in head.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case(name) {
                return Some(v.trim());
            }
        }
    }
    None
}

fn bearer_token(head: &str) -> Option<String> {
    let value = header_value(head, "authorization")?;
    let token = value.strip_prefix("Bearer ").or_else(|| {
        value
            .strip_prefix("bearer ")
    })?;
    let token = token.trim();
    if valid_token_format(token) {
        Some(token.to_string())
    } else {
        None
    }
}

/// ¿Es una ruta de consulta permitida en remoto? Lista cerrada.
fn remote_allowed(req: &Request) -> bool {
    req.method == "GET"
        && matches!(
            req.route(),
            Some(Route::Status)
                | Some(Route::Wait)
                | Some(Route::Events)
                | Some(Route::Process)
        )
}

/// Maneja una petición remota completa: valida la invitación contra
/// el supervisor local en esta misma petición (sin caché) y solo
/// entonces reenvía la consulta permitida por el socket Unix.
pub fn handle_remote_request(head: &str, socket: &Path, transport: Transport) -> Vec<u8> {
    let Some(req) = parse_request_head(head) else {
        return render_remote_response(
            400,
            "Bad Request",
            "{\"error\":\"bad_request\",\"access\":\"read_only\"}",
            transport,
            None,
            None,
        );
    };
    let recipient_hdr = header_value(head, "x-begira-recipient")
        .filter(|r| valid_recipient(r))
        .map(|r| r.to_string());
    if req.route().is_none() {
        return render_remote_response(
            404,
            "Not Found",
            "{\"error\":\"not_found\",\"access\":\"read_only\"}",
            transport,
            recipient_hdr.as_deref(),
            None,
        );
    }
    if !remote_allowed(&req) {
        // Lista cerrada de solo lectura: ni siquiera se valida la
        // invitación para un verbo de escritura.
        return render_remote_response(
            403,
            "Forbidden",
            "{\"error\":\"read_only\",\"access\":\"read_only\"}",
            transport,
            recipient_hdr.as_deref(),
            None,
        );
    }
    let (Some(token), Some(recipient)) = (bearer_token(head), recipient_hdr.clone()) else {
        return render_remote_response(
            401,
            "Unauthorized",
            "{\"error\":\"invite_required\",\"access\":\"read_only\"}",
            transport,
            recipient_hdr.as_deref(),
            None,
        );
    };
    let validate_target = format!(
        "/remote/validate?recipient={}&token={}",
        percent_encode(&recipient),
        percent_encode(&token)
    );
    let validation = match client::request(socket, "POST", &validate_target) {
        Ok(resp) => resp,
        Err(_) => {
            return render_remote_response(
                502,
                "Bad Gateway",
                "{\"error\":\"local_session_unavailable\",\"access\":\"read_only\"}",
                transport,
                Some(&recipient),
                None,
            )
        }
    };
    if validation.status != 200 {
        let instance = json_str_value(&validation.body, "instance");
        return render_remote_response(
            validation.status,
            reason_for(validation.status),
            &validation.body,
            transport,
            Some(&recipient),
            instance.as_deref(),
        );
    }
    let instance = json_str_value(&validation.body, "instance");
    match client::request(socket, "GET", &req.target) {
        Ok(resp) => render_remote_response(
            resp.status,
            reason_for(resp.status),
            &resp.body,
            transport,
            Some(&recipient),
            instance.as_deref(),
        ),
        Err(_) => render_remote_response(
            502,
            "Bad Gateway",
            "{\"error\":\"local_session_unavailable\",\"access\":\"read_only\"}",
            transport,
            Some(&recipient),
            instance.as_deref(),
        ),
    }
}

/// Lee una cabecera HTTP (hasta el final de bloque) de un lector.
/// `None` solo si no llega nada; un EOF con datos devuelve lo leído.
fn read_head<R: Read>(reader: &mut R) -> Option<String> {
    let mut buf = Vec::with_capacity(1024);
    let mut byte = [0u8; 1];
    loop {
        if buf.len() >= MAX_HEAD_BYTES {
            break;
        }
        match reader.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                buf.push(byte[0]);
                if buf.ends_with(b"\r\n\r\n") || buf.ends_with(b"\n\n") {
                    break;
                }
            }
            Err(_) => return None,
        }
    }
    if buf.is_empty() {
        None
    } else {
        Some(String::from_utf8_lossy(&buf).to_string())
    }
}

/// Transporte directo: listener TCP explícito. `on_ready` recibe la
/// dirección realmente enlazada (útil con puerto 0). Bucle sin fin:
/// lo termina la persona con Ctrl-C / SIGTERM del proceso.
pub fn run_direct<F: FnMut(SocketAddr)>(
    socket: &Path,
    listen: SocketAddr,
    mut on_ready: F,
) -> std::io::Result<()> {
    let listener = TcpListener::bind(listen)?;
    let actual = listener.local_addr()?;
    on_ready(actual);
    let socket_buf = socket.to_path_buf();
    for stream in listener.incoming() {
        match stream {
            Ok(mut stream) => {
                let path = socket_buf.clone();
                std::thread::spawn(move || {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                    if let Some(head) = read_head(&mut stream) {
                        let resp =
                            handle_remote_request(&head, &path, Transport::Direct);
                        let _ = stream.write_all(&resp);
                        let _ = stream.flush();
                    }
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Transporte retransmitido: el mismo proxy por stdin/stdout (una
/// petición cada vez, hasta EOF). Pensado para ser el comando de un
/// `ssh HOST begira remote relay --socket RUTA`: stdout es el canal
/// del protocolo y no se imprime nada más por ahí.
pub fn run_relay<R: Read, W: Write>(
    socket: &Path,
    reader: &mut R,
    writer: &mut W,
) -> std::io::Result<()> {
    while let Some(head) = read_head(reader) {
        let resp = handle_remote_request(&head, socket, Transport::Relayed);
        writer.write_all(&resp)?;
        writer.flush()?;
    }
    Ok(())
}

/// Respuesta remota leída por el cliente (cabeceras conservadas
/// solo para la presentación de transporte/instancia).
#[derive(Clone, Debug)]
pub struct RemoteResponse {
    pub status: u16,
    pub body: String,
    pub transport_label: Option<String>,
    pub instance: Option<String>,
}

/// Destino de una consulta remota del cliente.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Endpoint {
    /// HTTP en claro a `host:puerto` (listener directo, o un
    /// reenvío TCP que la persona haya montado hasta él).
    Url { host: String, port: u16 },
    /// Canal SSH ya existente: se lanza el relay en el otro extremo
    /// y la petición viaja por ese canal, sin servidor nuevo.
    Ssh {
        host: String,
        remote_socket: String,
        options: Vec<String>,
    },
}

impl Endpoint {
    pub fn parse_url(url: &str) -> Result<Self, String> {
        let rest = url
            .strip_prefix("http://")
            .ok_or_else(|| format!("URL no soportada (solo http://): {url}"))?;
        let (authority, _path) = match rest.split_once('/') {
            Some((auth, _)) => (auth, ()),
            None => (rest, ()),
        };
        if let Some(bracketed) = authority.strip_prefix('[') {
            let Some((host, port)) = bracketed.split_once("]:") else {
                return Err(format!("URL sin puerto: {url}"));
            };
            let port: u16 = port
                .parse()
                .map_err(|_| format!("puerto inválido en URL: {url}"))?;
            return Ok(Endpoint::Url {
                host: host.to_string(),
                port,
            });
        }
        let Some((host, port)) = authority.rsplit_once(':') else {
            return Err(format!("URL sin puerto (escribe http://IP:PUERTO): {url}"));
        };
        let port: u16 = port
            .parse()
            .map_err(|_| format!("puerto inválido en URL: {url}"))?;
        if host.is_empty() {
            return Err(format!("URL sin host: {url}"));
        }
        Ok(Endpoint::Url {
            host: host.to_string(),
            port,
        })
    }

    pub fn declared_transport(&self) -> Transport {
        match self {
            Endpoint::Url { .. } => Transport::Direct,
            Endpoint::Ssh { .. } => Transport::Relayed,
        }
    }
}

fn build_remote_request(target: &str, recipient: &str, token: &str, host_for_header: &str) -> Vec<u8> {
    format!(
        "GET {target} HTTP/1.1\r\nHost: {host_for_header}\r\n\
         Authorization: Bearer {token}\r\nX-Begira-Recipient: {recipient}\r\n\
         Connection: close\r\n\r\n"
    )
    .into_bytes()
}

/// Interrupción del transporte: escritura fallida, salida del
/// transporte con error o respuesta vacía/inválida. Nunca es un
/// resultado: quien llama la presenta como pérdida de conexión
/// (`connection_lost`, con el cursor conocido si lo hay) en vez de
/// afirmar un estado HTTP que no llegó (BEG-050).
fn interruption(detail: &str) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::Interrupted,
        format!("conexión interrumpida: {detail}"),
    )
}

/// Parsea una respuesta del proxy solo si es HTTP completa según
/// el protocolo de este transporte (BEG-082): línea de estado
/// `HTTP/...` con código 100..=599, cabeceras cerradas con la
/// línea en blanco y, si se declara `Content-Length`, el cuerpo
/// entero (al menos los bytes declarados; manda la longitud
/// declarada). Sin cierre de cabeceras o con el cuerpo truncado
/// por debajo de lo declarado devuelve `None` (interrupción),
/// nunca un estado inventado como el antiguo `status: 0` ni un
/// 200 vacío fingido: una respuesta vacía legítima llega con
/// `Content-Length: 0` y cabeceras cerradas, y así se distingue
/// del corte. Sin longitud declarada manda el cierre del canal
/// (`Connection: close`). `Transfer-Encoding: chunked` no es el
/// enmarcado de este protocolo (el proxy siempre emite
/// `Content-Length`): inválido.
fn parse_remote_response(raw: &[u8]) -> Option<RemoteResponse> {
    if raw.is_empty() {
        return None;
    }
    // El blanco que cierra las cabeceras tiene que estar: sin él,
    // la respuesta llegó cortada a mitad de cabeceras aunque la
    // línea de estado ya se leyera completa.
    let find_sep = |needle: &[u8]| raw.windows(needle.len()).position(|w| w == needle);
    let (head_end, sep_len) = match find_sep(b"\r\n\r\n") {
        Some(idx) => (idx, 4),
        None => (find_sep(b"\n\n")?, 2),
    };
    let headers_part = String::from_utf8_lossy(&raw[..head_end]).to_string();
    let status_line = headers_part.lines().next()?;
    if !status_line.starts_with("HTTP/") {
        return None;
    }
    let status: u16 = status_line.split_whitespace().nth(1)?.parse().ok()?;
    if !(100..=599).contains(&status) {
        return None;
    }
    let mut declared: Option<usize> = None;
    let mut transport_label: Option<String> = None;
    let mut instance: Option<String> = None;
    for line in headers_part.lines().skip(1) {
        let Some((name, value)) = line.split_once(':') else {
            return None;
        };
        let name = name.trim();
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            let n: usize = value.parse().ok()?;
            match declared {
                Some(prev) if prev != n => return None,
                _ => declared = Some(n),
            }
        } else if name.eq_ignore_ascii_case("transfer-encoding")
            && value.to_ascii_lowercase().contains("chunked")
        {
            return None;
        } else if name.eq_ignore_ascii_case("x-begira-transport") {
            transport_label = Some(value.to_string());
        } else if name.eq_ignore_ascii_case("x-begira-instance") {
            instance = Some(value.to_string());
        }
    }
    let body_bytes = &raw[head_end + sep_len..];
    let body = match declared {
        Some(n) => {
            // Cuerpo incompleto respecto a lo declarado: corte a
            // mitad del cuerpo (o tras las cabeceras, con el 200
            // ya leído). No es una respuesta vacía: es interrupción.
            if body_bytes.len() < n {
                return None;
            }
            String::from_utf8_lossy(&body_bytes[..n]).to_string()
        }
        None => String::from_utf8_lossy(body_bytes).to_string(),
    };
    Some(RemoteResponse {
        status,
        body,
        transport_label,
        instance,
    })
}

/// Clasifica lo leído del transporte: una respuesta HTTP válida es
/// un resultado aunque el comando del transporte haya terminado
/// con error (fin de comando distinto de cero no es fallo de
/// conexión, AC3); sin respuesta válida hay interrupción, salga
/// el transporte bien o mal (AC1/AC2).
fn transport_response(raw: &[u8], transport_succeeded: bool) -> std::io::Result<RemoteResponse> {
    match parse_remote_response(raw) {
        Some(resp) => Ok(resp),
        None if transport_succeeded => Err(interruption("respuesta vacía o inválida")),
        None => Err(interruption(
            "el transporte terminó con error y sin respuesta válida",
        )),
    }
}

/// Ejecuta una consulta remota de solo lectura contra `endpoint`.
pub fn query(
    endpoint: &Endpoint,
    recipient: &str,
    token: &str,
    target: &str,
) -> std::io::Result<RemoteResponse> {
    match endpoint {
        Endpoint::Url { host, port } => {
            let mut addrs = (host.as_str(), *port)
                .to_socket_addrs()
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
            let addr = addrs.next().ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "host sin dirección")
            })?;
            let mut stream = TcpStream::connect(addr)?;
            let host_header = format!("{host}:{port}");
            stream.write_all(&build_remote_request(target, recipient, token, &host_header))?;
            let mut raw = Vec::new();
            stream.read_to_end(&mut raw)?;
            transport_response(&raw, true)
        }
        Endpoint::Ssh {
            host,
            remote_socket,
            options,
        } => {
            let mut cmd = Command::new("ssh");
            cmd.args(options)
                .arg(host)
                .arg("begira")
                .arg("remote")
                .arg("relay")
                .arg("--socket")
                .arg(remote_socket)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit());
            let mut child = cmd.spawn()?;
            // Una escritura fallida es interrupción declarada, no
            // un resultado vacío que el otro extremo confirma tras
            // quedarse sin petición.
            let request = build_remote_request(target, recipient, token, host);
            let mut stdin = child.stdin.take().expect("stdin piped");
            if let Err(e) = stdin.write_all(&request) {
                drop(stdin);
                let _ = child.wait();
                return Err(interruption(&format!("escritura fallida ({e})")));
            }
            drop(stdin);
            let output = child.wait_with_output()?;
            transport_response(&output.stdout, output.status.success())
        }
    }
}

/// Presentación para la persona de una respuesta remota: transporte
/// (`direct`/`relayed` y `directa`/`retransmitida`), destinatario,
/// instancia si el extremo la declaró, acceso y, en eventos, el
/// cursor de reanudación o el hueco declarado. Nunca inventa una
/// instancia: si el extremo no la anunció, va `null`.
pub fn presentation(
    declared: Transport,
    recipient: &str,
    resp: &RemoteResponse,
) -> String {
    let transport = resp
        .transport_label
        .as_deref()
        .and_then(Transport::parse)
        .unwrap_or(declared);
    let instance_json = match resp
        .instance
        .clone()
        .or_else(|| json_str_value(&resp.body, "instance"))
    {
        Some(inst) if !inst.is_empty() => format!("\"{}\"", json_escape(&inst)),
        _ => "null".to_string(),
    };
    let (resume_extra, result_extra) = if resp.status == 200 {
        if let Some(cursor) = json_u64_value(&resp.body, "next_cursor") {
            let truncated = json_bool_value(&resp.body, "truncated");
            let resume = if truncated { "gap_declared" } else { "cursor" };
            (
                format!(
                    ",\"resume\":\"{resume}\",\"cursor\":{cursor},\"gap\":{}",
                    truncated
                ),
                String::new(),
            )
        } else {
            (",\"resume\":\"requery_state\",\"gap\":false".to_string(), String::new())
        }
    } else {
        let error = json_str_value(&resp.body, "error").unwrap_or_else(|| "http_error".to_string());
        let gap = error == "cursor_ahead" || json_bool_value(&resp.body, "truncated");
        let resume = if gap { "gap_declared" } else { "none" };
        (
            format!(",\"resume\":\"{resume}\",\"gap\":{gap}"),
            format!(",\"error\":\"{}\"", json_escape(&error)),
        )
    };
    let result_json = if resp.status == 200 {
        let body = resp.body.trim();
        if body.starts_with('{') && body.ends_with('}') {
            format!(",\"result\":{body}")
        } else {
            format!(",\"result\":\"{}\"", json_escape(body))
        }
    } else {
        String::new()
    };
    format!(
        "{{\"transport\":\"{}\",\"connection\":\"{}\",\"recipient\":\"{}\",\
         \"instance\":{},\"access\":\"read_only\",\"status\":{}{}{}{}}}",
        transport.as_str(),
        transport.connection_label(),
        json_escape(recipient),
        instance_json,
        resp.status,
        result_extra,
        resume_extra,
        result_json,
    )
}

/// Presentación de una pérdida de conexión a mitad de consulta:
/// declara la pérdida, el transporte y cómo reanudar (por cursor
/// en eventos, re-preguntando el estado en el resto). No declara
/// hueco ni no-hueco: eso solo lo sabe la reanudación.
pub fn connection_lost_presentation(
    transport: Transport,
    recipient: &str,
    cursor: Option<u64>,
) -> String {
    match cursor {
        Some(cursor) => format!(
            "{{\"transport\":\"{}\",\"connection\":\"{}\",\"recipient\":\"{}\",\
             \"instance\":null,\"access\":\"read_only\",\"error\":\"connection_lost\",\
             \"resume\":\"cursor\",\"cursor\":{}}}",
            transport.as_str(),
            transport.connection_label(),
            json_escape(recipient),
            cursor,
        ),
        None => format!(
            "{{\"transport\":\"{}\",\"connection\":\"{}\",\"recipient\":\"{}\",\
             \"instance\":null,\"access\":\"read_only\",\"error\":\"connection_lost\",\
             \"resume\":\"requery_state\"}}",
            transport.as_str(),
            transport.connection_label(),
            json_escape(recipient),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> InvitationStore {
        InvitationStore::new("inst-test-1".to_string())
    }

    #[test]
    fn invite_binds_recipient_instance_and_expiry() {
        let mut s = store();
        let body = s.create_json("ana@portatil", 60_000);
        assert!(body.contains("\"recipient\":\"ana@portatil\""), "{body}");
        assert!(body.contains("\"instance\":\"inst-test-1\""), "{body}");
        assert!(body.contains("\"access\":\"read_only\""), "{body}");
        let token = json_str_value(&body, "token").unwrap();
        assert!(valid_token_format(&token), "{token}");
        // La lista local muestra al destinatario pero nunca el token.
        let list = s.list_json();
        assert!(list.contains("ana@portatil"), "{list}");
        assert!(!list.contains(&token), "la lista no debe filtrar el token: {list}");
        // Válida con su destinatario; denegada con otro y sin token real.
        let view = s.validate("ana@portatil", &token).unwrap();
        assert_eq!(view.instance, "inst-test-1");
        assert_eq!(
            s.validate("otro", &token),
            Err(DenyReason::RecipientMismatch)
        );
        assert_eq!(
            s.validate("ana@portatil", &"0".repeat(32)),
            Err(DenyReason::Invalid)
        );
    }

    #[test]
    fn invitaciones_activas_acotadas_y_rechazo_declarado() {
        // BEG-109: MAX_INVITES activas llenan el almacén; la
        // siguiente creación se rechaza declarada sin expulsar
        // ninguna activa, y revocar una libera hueco de nuevo.
        let mut s = store();
        for i in 0..MAX_INVITES {
            let body = s.create_json(&format!("user{i}"), MAX_TTL_MS);
            assert!(body.contains("\"state\":\"active\""), "{body}");
        }
        let refused = s.create_json("extra", MAX_TTL_MS);
        assert!(
            refused.contains("\"error\":\"too_many_active_invites\""),
            "{refused}"
        );
        assert!(refused.contains("\"active_invites\":256"), "{refused}");
        assert_eq!(s.invites.len(), MAX_INVITES);
        assert!(s.revoke_recipient("user0"));
        let freed = s.create_json("extra", MAX_TTL_MS);
        assert!(freed.contains("\"state\":\"active\""), "{freed}");
    }

    #[test]
    fn invite_expires_and_revokes_instantly() {
        let mut s = store();
        let body = s.create_json("bob", MIN_TTL_MS);
        let token = json_str_value(&body, "token").unwrap();
        std::thread::sleep(Duration::from_millis(MIN_TTL_MS + 30));
        assert_eq!(s.validate("bob", &token), Err(DenyReason::Expired));

        let mut s = store();
        let body = s.create_json("bob", 60_000);
        let token = json_str_value(&body, "token").unwrap();
        assert!(s.validate("bob", &token).is_ok());
        assert!(s.revoke_recipient("bob"));
        assert_eq!(s.validate("bob", &token), Err(DenyReason::Revoked));
        assert!(s.list_json().contains("\"state\":\"revoked\""));

        // Revocar la sesión revoca también lo remoto.
        let mut s = store();
        let body = s.create_json("bob", 60_000);
        let token = json_str_value(&body, "token").unwrap();
        s.revoke_all();
        assert_eq!(
            s.validate("bob", &token),
            Err(DenyReason::SessionRevoked)
        );
    }

    #[test]
    fn recipient_charset_is_closed() {
        assert!(valid_recipient("agente-2"));
        assert!(valid_recipient("ana@portatil"));
        assert!(!valid_recipient(""));
        assert!(!valid_recipient("con espacio"));
        assert!(!valid_recipient("con\"comillas"));
        assert!(!valid_recipient(&"x".repeat(97)));
    }

    #[test]
    fn presentation_distinguishes_transport_and_declares_gap() {
        let resp = RemoteResponse {
            status: 200,
            body: "{\"state\":\"running\"}".to_string(),
            transport_label: Some("direct".to_string()),
            instance: Some("inst-1".to_string()),
        };
        let p = presentation(Transport::Relayed, "ana", &resp);
        assert!(p.contains("\"transport\":\"direct\""), "{p}");
        assert!(p.contains("\"connection\":\"directa\""), "{p}");
        assert!(p.contains("\"instance\":\"inst-1\""), "{p}");
        assert!(p.contains("\"result\":{\"state\":\"running\"}"), "{p}");

        let gap = RemoteResponse {
            status: 409,
            body: "{\"error\":\"cursor_ahead\",\"head\":3}".to_string(),
            transport_label: Some("relayed".to_string()),
            instance: None,
        };
        let p = presentation(Transport::Direct, "ana", &gap);
        assert!(p.contains("\"connection\":\"retransmitida\""), "{p}");
        assert!(p.contains("\"error\":\"cursor_ahead\""), "{p}");
        assert!(p.contains("\"resume\":\"gap_declared\""), "{p}");
        assert!(p.contains("\"instance\":null"), "{p}");

        let ev = RemoteResponse {
            status: 200,
            body: "{\"events\":[],\"next_cursor\":7,\"head\":7,\"truncated\":true,\"dropped_events\":2,\"closed\":false}"
                .to_string(),
            transport_label: None,
            instance: None,
        };
        let p = presentation(Transport::Direct, "ana", &ev);
        assert!(p.contains("\"cursor\":7"), "{p}");
        assert!(p.contains("\"resume\":\"gap_declared\""), "{p}");
        assert!(p.contains("\"gap\":true"), "{p}");
    }

    #[test]
    fn connection_lost_declares_resume_without_inventing_gap() {
        let p = connection_lost_presentation(Transport::Relayed, "ana", Some(4));
        assert!(p.contains("\"error\":\"connection_lost\""), "{p}");
        assert!(p.contains("\"resume\":\"cursor\""), "{p}");
        assert!(p.contains("\"cursor\":4"), "{p}");
        assert!(!p.contains("gap"), "{p}");
        let p = connection_lost_presentation(Transport::Direct, "ana", None);
        assert!(p.contains("\"resume\":\"requery_state\""), "{p}");
    }

    /// Doble de transporte directo (loopback real): acepta la
    /// petición, la lee y cierra sin responder nada. Una respuesta
    /// vacía es interrupción, no un resultado: `query` debe dar
    /// error y la presentación de pérdida debe ofrecer el cursor
    /// conocido sin inventar instancia ni resultado.
    #[test]
    fn empty_direct_response_is_interruption_and_keeps_cursor() {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            // Cierra sin escribir respuesta alguna.
        });
        let endpoint = Endpoint::Url {
            host: "127.0.0.1".to_string(),
            port,
        };
        let result = query(&endpoint, "ana", &"0".repeat(32), "/events?since=4");
        server.join().unwrap();
        let err = result.expect_err("respuesta vacía debe ser interrupción, no resultado");
        assert_eq!(err.kind(), std::io::ErrorKind::Interrupted, "{err:?}");
        let p = connection_lost_presentation(Transport::Direct, "ana", Some(4));
        assert!(p.contains("\"error\":\"connection_lost\""), "{p}");
        assert!(p.contains("\"resume\":\"cursor\""), "{p}");
        assert!(p.contains("\"cursor\":4"), "{p}");
        assert!(p.contains("\"instance\":null"), "{p}");
        assert!(!p.contains("\"result\""), "{p}");
    }

    /// BEG-082 (AC1): un corte antes de cerrar las cabeceras, justo
    /// después de ellas (estado 200 sin cuerpo recibido) o a mitad
    /// del cuerpo no es una respuesta válida aunque la línea de
    /// estado se lea completa; una respuesta vacía legítima
    /// (`Content-Length: 0` con cabeceras cerradas) sí lo es y se
    /// distingue del corte.
    #[test]
    fn truncated_headers_or_body_are_not_valid_responses() {
        let body = r#"{"events":[{"seq":5,"kind":"command_finished"}],"next_cursor":9,"head":9,"truncated":false,"closed":false}"#;
        let full = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\nX-Begira-Transport: relayed\r\n\r\n{body}",
            body.len()
        );
        let sep = full.find("\r\n\r\n").unwrap();
        // Completa: válida, cuerpo entero y etiquetas conservadas.
        let resp = parse_remote_response(full.as_bytes()).expect("respuesta completa válida");
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, body);
        assert_eq!(resp.transport_label.as_deref(), Some("relayed"));
        // Corte antes de cerrar las cabeceras (falta el blanco final).
        assert!(parse_remote_response(full[..sep + 2].as_bytes()).is_none());
        // Corte tras las cabeceras: 200 declarado, cero bytes de cuerpo.
        assert!(parse_remote_response(full[..sep + 4].as_bytes()).is_none());
        // Corte a mitad del cuerpo.
        assert!(parse_remote_response(full[..sep + 4 + 20].as_bytes()).is_none());
        // Corte incluso a mitad de la línea de estado.
        assert!(parse_remote_response(b"HTTP/1.1 20".as_slice()).is_none());
        // Longitud declarada no numérica o duplicada en conflicto: inválida.
        assert!(
            parse_remote_response(b"HTTP/1.1 200 OK\r\nContent-Length: abc\r\n\r\n{}").is_none()
        );
        assert!(
            parse_remote_response(
                b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Length: 3\r\n\r\n{}"
            )
            .is_none()
        );
        // Chunked no es el enmarcado de este protocolo (aquí manda Content-Length).
        assert!(
            parse_remote_response(
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"
            )
            .is_none()
        );
        // Vacía legítima: cabeceras cerradas y Content-Length 0.
        let empty = parse_remote_response(
            b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )
        .expect("vacía legítima");
        assert_eq!(empty.status, 200);
        assert_eq!(empty.body, "");
        // Sin longitud declarada manda el cierre (dobles de BEG-050).
        let eof = parse_remote_response(
            b"HTTP/1.1 200 OK\r\nX-Begira-Transport: relayed\r\n\r\n{\"state\":\"running\"}",
        )
        .expect("sin longitud: el cierre enmarca");
        assert_eq!(eof.body, "{\"state\":\"running\"}");
        // Declarada y recibida de más: manda la longitud declarada.
        let extra = parse_remote_response(
            format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}EXTRA", body.len())
                .as_bytes(),
        )
        .expect("sobran bytes tras el cuerpo declarado");
        assert_eq!(extra.body, body);
    }

    /// BEG-082 (AC1–AC3): doble directo loopback con cortes en los
    /// tres puntos (antes de cerrar cabeceras, tras ellas con 200 y
    /// a mitad del cuerpo). Los tres son interrupción: conservan el
    /// cursor conocido (4) sin declarar continuidad ni resultado.
    /// La reconexión completa entrega lo pendiente desde ese cursor
    /// y una vacía legítima (`Content-Length: 0`) se acepta como tal.
    #[test]
    fn direct_double_cuts_keep_cursor_and_reconnect_delivers_pending() {
        use std::net::TcpListener;
        let body = r#"{"events":[{"seq":5,"kind":"command_finished"}],"next_cursor":9,"head":9,"truncated":false,"closed":false}"#;
        let full = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\nX-Begira-Transport: direct\r\nX-Begira-Instance: inst-doble\r\n\r\n{body}",
            body.len()
        );
        let sep = full.find("\r\n\r\n").unwrap();
        let mut scripted: Vec<Vec<u8>> = vec![
            full[..sep + 2].as_bytes().to_vec(),
            full[..sep + 4].as_bytes().to_vec(),
            full[..sep + 4 + 20].as_bytes().to_vec(),
            full.as_bytes().to_vec(),
            b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\nX-Begira-Transport: direct\r\n\r\n".to_vec(),
        ];
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            for resp in scripted.drain(..) {
                let (mut stream, _) = listener.accept().unwrap();
                // Lee la petición hasta el blanco final antes de responder.
                let mut seen = Vec::new();
                let mut chunk = [0u8; 256];
                loop {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            seen.extend_from_slice(&chunk[..n]);
                            if seen.windows(4).any(|w| w == b"\r\n\r\n") || seen.len() > 8192 {
                                break;
                            }
                        }
                    }
                }
                let _ = stream.write_all(&resp);
                let _ = stream.flush();
            }
        });
        let endpoint = Endpoint::Url {
            host: "127.0.0.1".to_string(),
            port,
        };
        // Los tres cortes: interrupción con el cursor 4 intacto.
        for cut in ["antes de cabeceras", "tras cabeceras (200)", "mitad del cuerpo"] {
            let result = query(&endpoint, "ana", &"0".repeat(32), "/events?since=4");
            let err = result.expect_err("un corte debe ser interrupción, no resultado vacío");
            assert_eq!(
                err.kind(),
                std::io::ErrorKind::Interrupted,
                "{cut}: {err:?}"
            );
            let p = connection_lost_presentation(Transport::Direct, "ana", Some(4));
            assert!(p.contains("\"error\":\"connection_lost\""), "{cut}: {p}");
            assert!(p.contains("\"resume\":\"cursor\""), "{cut}: {p}");
            assert!(p.contains("\"cursor\":4"), "{cut}: {p}");
            assert!(!p.contains("\"result\""), "{cut}: {p}");
            assert!(!p.contains("gap"), "{cut}: {p}");
        }
        // Reconexión completa desde el cursor conservado: entrega lo pendiente.
        let resp = query(&endpoint, "ana", &"0".repeat(32), "/events?since=4")
            .expect("la reconexión completa entrega lo pendiente");
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, body);
        let p = presentation(Transport::Direct, "ana", &resp);
        assert!(p.contains("\"cursor\":9"), "{p}");
        assert!(p.contains("\"resume\":\"cursor\""), "{p}");
        assert!(p.contains("\"gap\":false"), "{p}");
        assert!(p.contains("\"instance\":\"inst-doble\""), "{p}");
        // Vacía legítima: aceptada como 200 sin cuerpo, no como corte.
        let empty = query(&endpoint, "ana", &"0".repeat(32), "/status")
            .expect("Content-Length: 0 completo es respuesta vacía legítima");
        assert_eq!(empty.status, 200);
        assert_eq!(empty.body, "");
        server.join().unwrap();
    }

    /// Doble de transporte retransmitido: un falso `ssh` en una
    /// carpeta al principio del PATH con salidas controladas por
    /// entorno. Sin respuesta (salga bien o con error) o con salida
    /// no-HTTP hay interrupción; una respuesta HTTP válida con
    /// salida del comando distinta de cero se sigue diferenciando
    /// del error de transporte (AC3 de BEG-050).
    #[test]
    fn ssh_double_empty_or_failed_is_interruption_valid_nonzero_exit_is_not() {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("begira-ssh-double-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = "#!/bin/sh\n\
            case \"$FAKE_BEGIRA_SSH_MODE\" in\n\
            empty0) exit 0 ;;\n\
            empty255) exit 255 ;;\n\
            garbage) printf 'sin cabecera http'; exit 0 ;;\n\
            valid403) printf 'HTTP/1.1 403 Forbidden\\r\\nX-Begira-Transport: relayed\\r\\n\\r\\n{\"error\":\"invite_revoked\",\"access\":\"read_only\"}'; exit 1 ;;\n\
            valid200) printf 'HTTP/1.1 200 OK\\r\\nX-Begira-Transport: relayed\\r\\nX-Begira-Instance: inst-doble\\r\\n\\r\\n{\"state\":\"running\"}'; exit 0 ;;\n\
            cut_before_headers) printf 'HTTP/1.1 200 OK\\r\\nContent-Length: 80\\r\\nX-Begira-Transport: relayed\\r\\n'; exit 0 ;;\n\
            cut_after_headers) printf 'HTTP/1.1 200 OK\\r\\nContent-Length: 80\\r\\nX-Begira-Transport: relayed\\r\\n\\r\\n'; exit 0 ;;\n\
            cut_mid_body) printf 'HTTP/1.1 200 OK\\r\\nContent-Length: 80\\r\\nX-Begira-Transport: relayed\\r\\n\\r\\n{\"events\":[{\"seq\":5}],\"next_cursor\":9}'; exit 0 ;;\n\
            complete_events) body='{\"events\":[{\"seq\":5,\"kind\":\"command_finished\"}],\"next_cursor\":9,\"head\":9,\"truncated\":false,\"closed\":false}'; printf 'HTTP/1.1 200 OK\\r\\nContent-Length: %s\\r\\nX-Begira-Transport: relayed\\r\\nX-Begira-Instance: inst-doble\\r\\n\\r\\n%s' \"${#body}\" \"$body\"; exit 0 ;;\n\
            esac\n";
        let ssh_path = dir.join("ssh");
        std::fs::write(&ssh_path, script).unwrap();
        std::fs::set_permissions(&ssh_path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let old_path = std::env::var_os("PATH").unwrap_or_default();
        let mut new_path = dir.as_os_str().to_os_string();
        new_path.push(":");
        new_path.push(&old_path);
        std::env::set_var("PATH", &new_path);
        let endpoint = Endpoint::Ssh {
            host: "doble".to_string(),
            remote_socket: "/tmp/doble.sock".to_string(),
            options: Vec::new(),
        };
        let mut outcomes = Vec::new();
        for mode in [
            "empty0",
            "empty255",
            "garbage",
            "valid403",
            "valid200",
            "cut_before_headers",
            "cut_after_headers",
            "cut_mid_body",
            "complete_events",
        ] {
            std::env::set_var("FAKE_BEGIRA_SSH_MODE", mode);
            let r = query(&endpoint, "ana", &"0".repeat(32), "/status");
            outcomes.push((mode, r));
        }
        std::env::set_var("PATH", &old_path);
        std::env::remove_var("FAKE_BEGIRA_SSH_MODE");
        let _ = std::fs::remove_dir_all(&dir);
        let by_mode: std::collections::HashMap<_, _> = outcomes.into_iter().collect();
        for mode in [
            "empty0",
            "empty255",
            "garbage",
            // BEG-082: cortes con estado 200 en los tres puntos no
            // son respuestas vacías válidas: son interrupción.
            "cut_before_headers",
            "cut_after_headers",
            "cut_mid_body",
        ] {
            let err = by_mode[mode]
                .as_ref()
                .expect_err("sin respuesta válida debe ser interrupción");
            assert_eq!(
                err.kind(),
                std::io::ErrorKind::Interrupted,
                "{mode}: {err:?}"
            );
        }
        // AC3: respuesta válida aunque el comando termine != 0.
        let resp = by_mode["valid403"].as_ref().unwrap();
        assert_eq!(resp.status, 403);
        assert!(resp.body.contains("invite_revoked"), "{}", resp.body);
        let p = presentation(Transport::Relayed, "ana", resp);
        assert!(p.contains("\"error\":\"invite_revoked\""), "{p}");
        assert!(p.contains("\"resume\":\"none\""), "{p}");
        let resp = by_mode["valid200"].as_ref().unwrap();
        assert_eq!(resp.status, 200);
        assert!(resp.body.contains("running"), "{}", resp.body);
        // BEG-082 (AC2/AC3): tras los cortes, la reconexión completa
        // por SSH entrega lo pendiente; su cuerpo y cursor coinciden
        // con la ruta directa completa (mismo literal en ambos dobles).
        let resp = by_mode["complete_events"].as_ref().unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(
            resp.body,
            r#"{"events":[{"seq":5,"kind":"command_finished"}],"next_cursor":9,"head":9,"truncated":false,"closed":false}"#
        );
        let p = presentation(Transport::Relayed, "ana", resp);
        assert!(p.contains("\"cursor\":9"), "{p}");
        assert!(p.contains("\"resume\":\"cursor\""), "{p}");
        assert!(p.contains("\"gap\":false"), "{p}");
        assert!(p.contains("\"connection\":\"retransmitida\""), "{p}");
    }

    #[test]
    fn url_parsing_requires_explicit_port() {
        assert_eq!(
            Endpoint::parse_url("http://127.0.0.1:8765"),
            Ok(Endpoint::Url {
                host: "127.0.0.1".to_string(),
                port: 8765
            })
        );
        assert!(Endpoint::parse_url("http://127.0.0.1").is_err());
        assert!(Endpoint::parse_url("https://127.0.0.1:8765").is_err());
    }
}



