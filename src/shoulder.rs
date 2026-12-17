//! Adaptador de solo lectura para una sesión de Shoulder ya compartida
//! (BEG-006). Quien ya comparte una sesión en lectura puede probarla
//! desde Begira sin arrancar una segunda terminal.
//!
//! Contrato real contrastado (guide.go y server.go de
//! `github.com/boldsoftware/shoulder`, commit
//! `ec6915970d263c9e799ea31b1e70c3774ff4b780`):
//! - `GET <base>/<token>/` sirve la guía en texto. Es DATOS: se parsea
//!   para descubrir operaciones, nunca se ejecuta nada de lo que sugiera.
//! - En lectura, la guía ofrece `GET capture-pane`, `GET status`,
//!   `GET output` y `GET wait` (con `?since=`, `?idle=`, `?pattern=`,
//!   `?quiet=` y `?timeout=`).
//! - `POST run` y `POST send-keys` escriben en la terminal ajena: este
//!   adaptador no los emite jamás (el único método construido aquí es GET).
//! - La guía real no declara versión: se muestra «no consta». Si una guía
//!   futura declara `version: <major>...`, se exige major 1.
//! - El alcance se declara en el texto (`read-only:`/`read-write:`) y en
//!   el JSON de `status` (`read_only`); la sesión compartida en lectura
//!   es el alcance de esta tarea.
//!
//! Transporte local: TCP sobre loopback (`127.0.0.1`/`localhost`/`::1`)
//! o socket Unix (`http://shoulder`, como el `curl --unix-socket` que
//! genera Shoulder). Otro destino se rechaza antes de conectar.
//!
//! Desconectar no toca el servidor: invalida el acceso local (un fichero
//! de estado `0600` junto al consumidor) y la sesión original permanece.

use std::fmt;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Major de formato de guía que este adaptador sabe consumir.
pub const SUPPORTED_GUIDE_MAJOR: u32 = 1;

/// Operaciones de lectura conocidas de la guía de Shoulder. Solo estas
/// rutas se consultan, siempre con GET.
pub const KNOWN_READ_OPS: [&str; 4] = ["capture-pane", "status", "output", "wait"];

/// Capacidades conocidas de escritura: se muestran deshabilitadas y
/// nunca se invocan.
pub const KNOWN_WRITE_OPS: [&str; 2] = ["run", "send-keys"];

const MAX_RESPONSE_BYTES: u64 = 16 * 1024 * 1024;
const DEFAULT_GUIDE_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug)]
pub enum ShoulderError {
    Io(std::io::Error),
    InvalidUrl(String),
    /// La guía no supera la comprobación de versión/alcance/identidad:
    /// no se consume (no se pide ninguna operación).
    Incompatible(String),
    /// Sin acceso local válido (nunca se descubrió o es para otra base).
    NoLocalAccess(String),
    /// El consumidor desconectó: acceso local invalidado.
    LocalAccessRevoked,
    /// Operación desconocida, de escritura o no ofrecida por la guía.
    DisabledOp(String),
    Http {
        status: u16,
        body: String,
    },
    BadResponse(String),
}

impl fmt::Display for ShoulderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ShoulderError::Io(e) => write!(f, "error de red local: {e}"),
            ShoulderError::InvalidUrl(m) => write!(f, "URL no válida para Shoulder local: {m}"),
            ShoulderError::Incompatible(m) => {
                write!(f, "guía incompatible, no se consume: {m}")
            }
            ShoulderError::NoLocalAccess(m) => write!(f, "{m}"),
            ShoulderError::LocalAccessRevoked => write!(
                f,
                "acceso local invalidado (desconectado); vuelve a descubrir con `begira shoulder discover`"
            ),
            ShoulderError::DisabledOp(op) => {
                write!(f, "operación no disponible en lectura para este adaptador: {op}")
            }
            ShoulderError::Http { status, body } => {
                let excerpt: String = body.chars().take(300).collect();
                write!(f, "HTTP {status} del servidor Shoulder: {}", excerpt.trim())
            }
            ShoulderError::BadResponse(m) => write!(f, "respuesta no válida del servidor: {m}"),
        }
    }
}

impl std::error::Error for ShoulderError {}

impl From<std::io::Error> for ShoulderError {
    fn from(e: std::io::Error) -> Self {
        ShoulderError::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, ShoulderError>;

/// Transporte local hacia el servidor de Shoulder.
#[derive(Clone, Debug)]
enum Transport {
    Tcp { host: String, port: u16 },
    Unix(PathBuf),
}

/// Base de una sesión compartida: transporte + token (el código que
/// Shoulder entrega a la persona/agente, segmento único de la URL).
#[derive(Clone, Debug)]
pub struct ShoulderBase {
    transport: Transport,
    token: String,
    host_header: String,
}

fn validate_token(token: &str) -> Result<()> {
    if token.is_empty() {
        return Err(ShoulderError::InvalidUrl(
            "falta el token de la sesión en la URL (…/<token>)".to_string(),
        ));
    }
    if token == "." || token == ".." || token.starts_with('.') {
        return Err(ShoulderError::InvalidUrl(format!(
            "token no válido como segmento de ruta: {token:?}"
        )));
    }
    if !token
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(ShoulderError::InvalidUrl(format!(
            "token con caracteres no admitidos: {token:?}"
        )));
    }
    Ok(())
}

impl ShoulderBase {
    /// Parsea `http://127.0.0.1:<puerto>/<token>` (también `localhost`
    /// y `[::1]`). Se rechazan https (sin TLS en std), hosts no locales,
    /// userinfo, query/fragment y más de un segmento tras la autoridad.
    pub fn parse_url(url: &str) -> Result<Self> {
        let rest = url.strip_prefix("http://").ok_or_else(|| {
            ShoulderError::InvalidUrl(
                "solo se admite http:// local (127.0.0.1, localhost o ::1)".to_string(),
            )
        })?;
        if rest.contains('@') || rest.contains('?') || rest.contains('#') {
            return Err(ShoulderError::InvalidUrl(
                "la URL no debe llevar usuario, query ni fragmento".to_string(),
            ));
        }
        let (authority, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, ""),
        };
        let (host, port) = parse_authority(authority)?;
        if host == "shoulder" {
            return Err(ShoulderError::InvalidUrl(
                "http://shoulder es el transporte por socket Unix: usa --unix-socket".to_string(),
            ));
        }
        if !is_loopback_host(&host) {
            return Err(ShoulderError::InvalidUrl(format!(
                "solo destinos locales (loopback): {host:?}"
            )));
        }
        let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        if segments.len() > 1 {
            return Err(ShoulderError::InvalidUrl(format!(
                "la URL debe terminar en un único token, no en una ruta: {url:?}"
            )));
        }
        let token = segments.first().copied().unwrap_or("");
        validate_token(token)?;
        let host_header = format!("{host}:{port}");
        Ok(ShoulderBase {
            transport: Transport::Tcp { host, port },
            token: token.to_string(),
            host_header,
        })
    }

    /// Base por socket Unix de control de Shoulder
    /// (`curl --unix-socket <sock> http://shoulder/<token>/...`).
    pub fn unix_socket(path: impl Into<PathBuf>, token: &str) -> Result<Self> {
        validate_token(token)?;
        Ok(ShoulderBase {
            transport: Transport::Unix(path.into()),
            token: token.to_string(),
            host_header: "shoulder".to_string(),
        })
    }

    /// Token de una URL `http://shoulder/<token>` (para --unix-socket).
    pub fn token_of_shoulder_url(url: &str) -> Result<&str> {
        let rest = url.strip_prefix("http://shoulder").ok_or_else(|| {
            ShoulderError::InvalidUrl("se esperaba http://shoulder/<token>".into())
        })?;
        if rest.contains('@') || rest.contains('?') || rest.contains('#') {
            return Err(ShoulderError::InvalidUrl(
                "la URL no debe llevar usuario, query ni fragmento".to_string(),
            ));
        }
        let segments: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
        if segments.len() != 1 {
            return Err(ShoulderError::InvalidUrl(
                "se esperaba exactamente un token tras http://shoulder".to_string(),
            ));
        }
        validate_token(segments[0])?;
        Ok(segments[0])
    }

    /// Forma normalizada que guarda el acceso local para comparar bases
    /// entre invocaciones (con token: es el fichero privado del consumidor).
    pub fn normalized(&self) -> String {
        match &self.transport {
            Transport::Tcp { host, port } => {
                let h = if host.contains(':') {
                    format!("[{host}]")
                } else {
                    host.clone()
                };
                format!("http://{h}:{port}/{}", self.token)
            }
            Transport::Unix(p) => format!("unix:{}#{}", p.display(), self.token),
        }
    }

    fn target(&self, suffix: &str) -> String {
        if suffix.is_empty() {
            format!("/{}/", self.token)
        } else {
            format!("/{}/{}", self.token, suffix)
        }
    }
}

fn parse_authority(authority: &str) -> Result<(String, u16)> {
    if let Some(rest) = authority.strip_prefix('[') {
        let end = rest.find(']').ok_or_else(|| {
            ShoulderError::InvalidUrl(format!("autoridad IPv6 mal formada: {authority:?}"))
        })?;
        let host = &rest[..end];
        let tail = &rest[end + 1..];
        let port = if tail.is_empty() {
            80
        } else if let Some(p) = tail.strip_prefix(':') {
            parse_port(p, authority)?
        } else {
            return Err(ShoulderError::InvalidUrl(format!(
                "autoridad no válida: {authority:?}"
            )));
        };
        return Ok((host.to_string(), port));
    }
    match authority.rsplit_once(':') {
        Some((host, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => {
            Ok((host.to_string(), parse_port(p, authority)?))
        }
        _ => Ok((authority.to_string(), 80)),
    }
}

fn parse_port(p: &str, authority: &str) -> Result<u16> {
    p.parse::<u16>()
        .map_err(|_| ShoulderError::InvalidUrl(format!("puerto no válido en {authority:?}")))
}

fn is_loopback_host(host: &str) -> bool {
    host == "127.0.0.1" || host == "localhost" || host == "::1"
}

/// Alcance declarado por la guía.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    ReadOnly,
    ReadWrite,
    Unknown,
}

impl Access {
    pub fn label(self) -> &'static str {
        match self {
            Access::ReadOnly => "read-only (lectura)",
            Access::ReadWrite => "read-write (escritura)",
            Access::Unknown => "no consta en la guía",
        }
    }
}

/// Procedencia de la sesión tal como la declara la guía (todo opcional:
/// se muestra solo lo que conste).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Origin {
    pub host: Option<String>,
    pub session: Option<String>,
    pub command: Option<String>,
    pub cwd: Option<String>,
}

/// Una operación mencionada por la guía, ya clasificada. Lo desconocido
/// y lo de escritura quedan visibles pero deshabilitados.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredOp {
    pub method: String,
    pub name: String,
    pub enabled: bool,
    /// Motivo de deshabilitación (None si está habilitada).
    pub disabled_reason: Option<String>,
}

/// Guía parseada. Es el resultado de leer texto ajeno: ningún campo se
/// ejecuta ni se interpreta como instrucción.
#[derive(Clone, Debug)]
pub struct Guide {
    pub is_shoulder_guide: bool,
    pub origin: Origin,
    pub version: Option<String>,
    pub access: Access,
    pub operations: Vec<DiscoveredOp>,
}

const HTTP_METHODS: [&str; 5] = ["GET", "POST", "PUT", "DELETE", "PATCH"];

/// Parsea el texto de la guía: identidad, procedencia, versión si consta,
/// alcance y operaciones mencionadas como `MÉTODO nombre`.
pub fn parse_guide(text: &str) -> Guide {
    Guide {
        is_shoulder_guide: text.contains("# shoulder:"),
        origin: parse_origin(text),
        version: parse_guide_version(text),
        access: if text.contains("read-only:") {
            Access::ReadOnly
        } else if text.contains("read-write:") {
            Access::ReadWrite
        } else {
            Access::Unknown
        },
        operations: discover_operations(text),
    }
}

fn parse_origin(text: &str) -> Origin {
    let mut origin = Origin::default();
    let Some(line) = text.lines().find(|l| l.contains("live terminal on ")) else {
        return origin;
    };
    let after_on = match line.split("live terminal on ").nth(1) {
        Some(s) => s,
        None => return origin,
    };
    let mut parts = after_on.splitn(2, ": session ");
    match (parts.next(), parts.next()) {
        (Some(host), Some(rest)) => {
            let host = host.trim();
            if !host.is_empty() {
                origin.host = Some(host.to_string());
            }
            if let Some(q) = rest.find('"') {
                if let Some(end) = rest[q + 1..].find('"') {
                    origin.session = Some(rest[q + 1..q + 1 + end].to_string());
                }
            }
            if let Some(start) = rest.find("running `") {
                let after = &rest[start + "running `".len()..];
                if let Some(end) = after.find('`') {
                    origin.command = Some(after[..end].to_string());
                    let tail = after[end + 1..].trim();
                    if let Some(cwd) = tail.strip_prefix("in ") {
                        // La frase de la guía termina en punto tras el cwd.
                        let cwd = cwd.trim().strip_suffix('.').unwrap_or(cwd.trim());
                        if !cwd.is_empty() {
                            origin.cwd = Some(cwd.to_string());
                        }
                    }
                }
            }
        }
        _ => {}
    }
    origin
}

fn parse_guide_version(text: &str) -> Option<String> {
    const PREFIXES: [&str; 7] = [
        "guide version:",
        "guide-version:",
        "shoulder version:",
        "version de la guia:",
        "versión de la guía:",
        "versión:",
        "version:",
    ];
    for line in text.lines() {
        let lower = line.trim().to_lowercase();
        for prefix in PREFIXES {
            if let Some(rest) = lower.strip_prefix(prefix) {
                let value = rest
                    .trim()
                    .trim_matches(|c| c == '`' || c == '"' || c == '\'')
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .trim_end_matches(|c| matches!(c, '.' | ',' | ';' | ':'));
                if !value.is_empty() {
                    // El valor se toma del texto original en minúsculas:
                    // basta el token (major[.minor]); no se conserva caso.
                    return Some(value.to_string());
                }
            }
        }
    }
    None
}

fn clean_token(token: &str) -> &str {
    token.trim_matches(|c: char| {
        matches!(
            c,
            '*' | '`' | '"' | '\'' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | ':'
        )
    })
}

fn discover_operations(text: &str) -> Vec<DiscoveredOp> {
    let mut ops: Vec<DiscoveredOp> = Vec::new();
    let tokens: Vec<&str> = text.split_whitespace().collect();
    for w in tokens.windows(2) {
        let method = clean_token(w[0]);
        if !HTTP_METHODS.contains(&method) {
            continue;
        }
        let raw_name = clean_token(w[1]);
        let name = raw_name.split('?').next().unwrap_or("");
        let name = name.trim_end_matches(|c| matches!(c, '.' | ','));
        let valid = !name.is_empty()
            && name
                .chars()
                .next()
                .map(|c| c.is_ascii_lowercase())
                .unwrap_or(false)
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !valid {
            continue;
        }
        if ops.iter().any(|o| o.method == method && o.name == name) {
            continue;
        }
        let (enabled, disabled_reason) = classify(method, name);
        ops.push(DiscoveredOp {
            method: method.to_string(),
            name: name.to_string(),
            enabled,
            disabled_reason,
        });
    }
    ops
}

fn classify(method: &str, name: &str) -> (bool, Option<String>) {
    if KNOWN_WRITE_OPS.contains(&name) {
        return (
            false,
            Some("escritura en la terminal ajena; adaptador de solo lectura".to_string()),
        );
    }
    if KNOWN_READ_OPS.contains(&name) {
        if method == "GET" {
            (true, None)
        } else {
            (
                false,
                Some(format!("declarada con {method}; solo se emite GET")),
            )
        }
    } else {
        (
            false,
            Some("capacidad desconocida: no está en la allowlist local".to_string()),
        )
    }
}

impl Guide {
    pub fn enabled_operations(&self) -> Vec<&DiscoveredOp> {
        self.operations.iter().filter(|o| o.enabled).collect()
    }

    /// Resumen legible para la persona: origen y versión si constan,
    /// alcance y cada operación con su estado (AC#1 y AC#2).
    pub fn summary(&self) -> String {
        let mut out = String::new();
        out.push_str("shoulder: sesión compartida (guía local)\n");
        match (
            &self.origin.host,
            &self.origin.session,
            &self.origin.command,
            &self.origin.cwd,
        ) {
            (Some(h), Some(s), Some(c), Some(w)) => {
                out.push_str(&format!(
                    "origen: host={h} sesión=\"{s}\" comando=`{c}` cwd={w}\n"
                ));
            }
            _ => {
                let mut parts: Vec<String> = Vec::new();
                if let Some(h) = &self.origin.host {
                    parts.push(format!("host={h}"));
                }
                if let Some(s) = &self.origin.session {
                    parts.push(format!("sesión=\"{s}\""));
                }
                if let Some(c) = &self.origin.command {
                    parts.push(format!("comando=`{c}`"));
                }
                if let Some(w) = &self.origin.cwd {
                    parts.push(format!("cwd={w}"));
                }
                if parts.is_empty() {
                    out.push_str("origen: no consta en la guía\n");
                } else {
                    out.push_str(&format!("origen: {}\n", parts.join(" ")));
                }
            }
        }
        match &self.version {
            Some(v) => out.push_str(&format!("versión de la guía: {v}\n")),
            None => out.push_str("versión de la guía: no consta en la guía\n"),
        }
        out.push_str(&format!("alcance: {}\n", self.access.label()));
        out.push_str("operaciones descubiertas en la guía:\n");
        if self.operations.is_empty() {
            out.push_str("  (ninguna)\n");
        } else {
            for op in &self.operations {
                if op.enabled {
                    out.push_str(&format!("  {} {} -- habilitada\n", op.method, op.name));
                } else {
                    let reason = op.disabled_reason.as_deref().unwrap_or("deshabilitada");
                    out.push_str(&format!(
                        "  {} {} -- deshabilitada ({reason})\n",
                        op.method, op.name
                    ));
                }
            }
        }
        out
    }
}

/// Comprobación previa a consumir: identidad de guía, alcance de solo
/// lectura, versión (major soportado si consta) y al menos una operación
/// de lectura habilitada. Si falla, la guía no se consume.
pub fn check_compatible(guide: &Guide) -> Result<()> {
    let mut reasons: Vec<String> = Vec::new();
    if !guide.is_shoulder_guide {
        reasons.push("no es una guía de Shoulder (falta «# shoulder:»)".to_string());
    }
    if guide.access != Access::ReadOnly {
        reasons.push(format!(
            "alcance distinto de la sesión de lectura compartida (consta: {})",
            guide.access.label()
        ));
    }
    if let Some(version) = &guide.version {
        match version_major(version) {
            Some(major) if major == SUPPORTED_GUIDE_MAJOR => {}
            Some(major) => reasons.push(format!(
                "versión de guía no soportada: {version} (major {major}; soportado major {SUPPORTED_GUIDE_MAJOR})"
            )),
            None => reasons.push(format!(
                "versión de guía no reconocida: {version:?} (se esperaba major {SUPPORTED_GUIDE_MAJOR})"
            )),
        }
    }
    if guide.enabled_operations().is_empty() {
        reasons.push("la guía no ofrece ninguna operación de lectura conocida".to_string());
    }
    if reasons.is_empty() {
        Ok(())
    } else {
        Err(ShoulderError::Incompatible(reasons.join("; ")))
    }
}

fn version_major(version: &str) -> Option<u32> {
    let digits: String = version
        .trim()
        .trim_start_matches('v')
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse().ok()
    }
}

/// Respuesta HTTP recibida.
#[derive(Clone, Debug)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

/// Construye el destino de una operación de la allowlist. Rechaza todo
/// lo demás (escritura, rutas ajenas, queries con controles o espacios)
/// antes de tocar la red: la allowlist manda, no la guía.
pub fn op_target(token: &str, name: &str, query: &str) -> Result<String> {
    if !KNOWN_READ_OPS.contains(&name) {
        return Err(ShoulderError::DisabledOp(name.to_string()));
    }
    if !query.is_empty()
        && (!query.starts_with('?')
            || query
                .chars()
                .any(|c| c.is_control() || c == ' ' || c == '#'))
    {
        return Err(ShoulderError::BadResponse(format!(
            "query no válida para {name}: {query:?}"
        )));
    }
    // El nombre sale de la allowlist cerrada: sin segmentos ni ../.
    Ok(format!("/{token}/{name}{query}"))
}

/// Percent-encoding mínimo para valores de query aportados por la
/// persona usuaria (p. ej. el patrón de `wait`).
pub fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Único punto de emisión HTTP del adaptador: construye siempre GET,
/// sin cuerpo, y lee hasta el cierre (el servidor responde
/// `Connection: close` o `Transfer-Encoding: chunked`).
fn http_get(base: &ShoulderBase, target: &str, read_timeout: Duration) -> Result<HttpResponse> {
    let request = format!(
        "GET {target} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
        base.host_header
    );
    let mut raw: Vec<u8> = Vec::new();
    match &base.transport {
        Transport::Tcp { host, port } => {
            let addr = (host.as_str(), *port)
                .to_socket_addrs()
                .ok()
                .and_then(|mut it| it.next())
                .ok_or_else(|| {
                    ShoulderError::Io(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        format!("no se pudo resolver {host}:{port}"),
                    ))
                })?;
            let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(5))?;
            stream.set_read_timeout(Some(read_timeout))?;
            stream.set_write_timeout(Some(Duration::from_secs(10)))?;
            stream.write_all(request.as_bytes())?;
            stream.take(MAX_RESPONSE_BYTES + 1).read_to_end(&mut raw)?;
        }
        Transport::Unix(path) => {
            let mut stream = UnixStream::connect(path)?;
            stream.set_read_timeout(Some(read_timeout))?;
            stream.set_write_timeout(Some(Duration::from_secs(10)))?;
            stream.write_all(request.as_bytes())?;
            stream.take(MAX_RESPONSE_BYTES + 1).read_to_end(&mut raw)?;
        }
    }
    if raw.len() as u64 > MAX_RESPONSE_BYTES {
        return Err(ShoulderError::BadResponse(
            "respuesta por encima del límite local".to_string(),
        ));
    }
    parse_http_response(&raw)
}

fn parse_http_response(raw: &[u8]) -> Result<HttpResponse> {
    let split = find_subsequence(raw, b"\r\n\r\n")
        .map(|i| (i, 4))
        .or_else(|| find_subsequence(raw, b"\n\n").map(|i| (i, 2)));
    let (head_end, sep_len) = split.ok_or_else(|| {
        ShoulderError::BadResponse("respuesta sin cabecera HTTP completa".to_string())
    })?;
    let head = String::from_utf8_lossy(&raw[..head_end]).to_string();
    let status_line = head.lines().next().unwrap_or("");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| {
            ShoulderError::BadResponse(format!("línea de estado no válida: {status_line:?}"))
        })?;
    let mut body_bytes: &[u8] = &raw[head_end + sep_len..];
    let mut chunked = false;
    let mut content_length: Option<usize> = None;
    for line in head.lines().skip(1) {
        if let Some((name, value)) = line.split_once(':') {
            let name = name.trim().to_lowercase();
            let value = value.trim().to_lowercase();
            if name == "transfer-encoding" && value.contains("chunked") {
                chunked = true;
            } else if name == "content-length" {
                content_length = value.parse().ok();
            }
        }
    }
    let decoded: Vec<u8>;
    if chunked {
        decoded = decode_chunked(body_bytes)?;
        body_bytes = &decoded;
    } else if let Some(n) = content_length {
        if body_bytes.len() < n {
            return Err(ShoulderError::BadResponse(
                "respuesta truncada (content-length mayor que el cuerpo recibido)".to_string(),
            ));
        }
        body_bytes = &body_bytes[..n];
    }
    Ok(HttpResponse {
        status,
        body: String::from_utf8_lossy(body_bytes).to_string(),
    })
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn decode_chunked(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut out: Vec<u8> = Vec::new();
    let mut rest = bytes;
    loop {
        let line_end = find_subsequence(rest, b"\r\n").ok_or_else(|| {
            ShoulderError::BadResponse("chunked sin fin de línea de tamaño".to_string())
        })?;
        let size_line = String::from_utf8_lossy(&rest[..line_end]).to_string();
        let size_str = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_str, 16).map_err(|_| {
            ShoulderError::BadResponse(format!("tamaño de chunk no válido: {size_str:?}"))
        })?;
        rest = &rest[line_end + 2..];
        if size == 0 {
            break;
        }
        if rest.len() < size {
            return Err(ShoulderError::BadResponse(
                "chunked truncado (faltan bytes del chunk)".to_string(),
            ));
        }
        out.extend_from_slice(&rest[..size]);
        rest = &rest[size..];
        if rest.starts_with(b"\r\n") {
            rest = &rest[2..];
        } else if rest.starts_with(b"\n") {
            rest = &rest[1..];
        } else {
            return Err(ShoulderError::BadResponse(
                "chunked sin CRLF tras el chunk".to_string(),
            ));
        }
    }
    Ok(out)
}

/// Ruta por defecto del fichero de acceso local del consumidor.
pub fn default_state_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    dir.join("begira-shoulder-acceso.json")
}

fn write_local_access(path: &Path, base_normalized: &str, revoked: bool) -> Result<()> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let content = format!(
        "{{\"version\":1,\"base\":\"{base_normalized}\",\"revoked\":{},\"at\":{nanos}}}\n",
        if revoked { "true" } else { "false" }
    );
    std::fs::write(path, content)?;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    Ok(())
}

fn read_local_access(path: &Path) -> Option<(String, bool)> {
    let content = std::fs::read_to_string(path).ok()?;
    let base = content
        .split("\"base\":\"")
        .nth(1)?
        .split('"')
        .next()?
        .to_string();
    let revoked = content.contains("\"revoked\":true");
    Some((base, revoked))
}

/// Comprueba el acceso local ANTES de cualquier petición: sin fichero,
/// revocado o para otra base no se toca la red (AC#3).
pub fn check_local_access(path: &Path, base: &ShoulderBase) -> Result<()> {
    match read_local_access(path) {
        None => Err(ShoulderError::NoLocalAccess(
            "sin acceso local válido (ejecuta `begira shoulder discover` primero)".to_string(),
        )),
        Some((_, true)) => Err(ShoulderError::LocalAccessRevoked),
        Some((stored, false)) => {
            if stored == base.normalized() {
                Ok(())
            } else {
                Err(ShoulderError::NoLocalAccess(format!(
                    "el acceso local es para otra sesión ({stored}); descubre la actual con `begira shoulder discover`"
                )))
            }
        }
    }
}

/// Invalida el acceso local del consumidor. No emite ninguna petición:
/// la sesión original de Shoulder queda intacta (AC#3).
pub fn disconnect_local(path: &Path, base: &ShoulderBase) -> Result<()> {
    write_local_access(path, &base.normalized(), true)
}

/// Parámetros de la espera (espejo de los de la guía real).
#[derive(Clone, Debug, Default)]
pub struct WaitParams {
    pub idle: bool,
    pub pattern: Option<String>,
    pub quiet_secs: Option<u64>,
    pub timeout_secs: Option<u64>,
    pub since: Option<u64>,
}

/// Consumidor de una sesión ya compartida en lectura. Cada lectura
/// revalida el acceso local: si se desconecta, deja de consumir al
/// instante y sin hablar con el servidor.
pub struct ShoulderClient {
    base: ShoulderBase,
    state_path: PathBuf,
    guide: Guide,
}

impl ShoulderClient {
    /// Descubre la guía (`GET <base>/<token>/`), comprueba versión y
    /// alcance, y solo si es compatible crea el acceso local y permite
    /// consumir. Una guía incompatible no se consume (AC#1).
    pub fn discover(base: ShoulderBase, state_path: PathBuf) -> Result<Self> {
        let target = base.target("");
        let resp = http_get(&base, &target, DEFAULT_GUIDE_TIMEOUT)?;
        if resp.status != 200 {
            return Err(ShoulderError::Http {
                status: resp.status,
                body: resp.body,
            });
        }
        let guide = parse_guide(&resp.body);
        if let Err(e) = check_compatible(&guide) {
            // Sin consumo y sin acceso: se deja constancia revocada.
            let _ = disconnect_local(&state_path, &base);
            return Err(e);
        }
        write_local_access(&state_path, &base.normalized(), false)?;
        Ok(ShoulderClient {
            base,
            state_path,
            guide,
        })
    }

    pub fn guide(&self) -> &Guide {
        &self.guide
    }

    /// Lee una operación de la allowlist ofrecida por la guía. Nunca
    /// construye otro método ni otra ruta que las conocidas.
    pub fn get_operation(&self, name: &str, query: &str) -> Result<String> {
        check_local_access(&self.state_path, &self.base)?;
        if !KNOWN_READ_OPS.contains(&name) {
            return Err(ShoulderError::DisabledOp(name.to_string()));
        }
        if !self
            .guide
            .operations
            .iter()
            .any(|o| o.enabled && o.name == name)
        {
            return Err(ShoulderError::DisabledOp(format!(
                "{name} (no habilitada en la guía descubierta)"
            )));
        }
        let target = op_target(&self.base.token, name, query)?;
        // `wait` puede bloquear en el servidor hasta su timeout (60 s
        // por defecto, máx. 1800): la lectura local espera más.
        let read_timeout = if name == "wait" {
            Duration::from_secs(1830)
        } else {
            DEFAULT_GUIDE_TIMEOUT
        };
        let resp = http_get(&self.base, &target, read_timeout)?;
        if resp.status != 200 {
            return Err(ShoulderError::Http {
                status: resp.status,
                body: resp.body,
            });
        }
        Ok(resp.body)
    }

    pub fn screen(&self) -> Result<String> {
        self.get_operation("capture-pane", "")
    }

    pub fn status(&self) -> Result<String> {
        self.get_operation("status", "")
    }

    pub fn output(&self, since: Option<u64>) -> Result<String> {
        let query = match since {
            Some(n) => format!("?since={n}"),
            None => String::new(),
        };
        self.get_operation("output", &query)
    }

    pub fn wait(&self, params: &WaitParams) -> Result<String> {
        if let Some(t) = params.timeout_secs {
            if t > 1800 {
                return Err(ShoulderError::DisabledOp(format!(
                    "timeout={t} (la guía admite hasta 1800 s)"
                )));
            }
        }
        let mut parts: Vec<String> = Vec::new();
        if params.idle {
            parts.push("idle=1".to_string());
        }
        if let Some(p) = &params.pattern {
            parts.push(format!("pattern={}", percent_encode(p)));
        }
        if let Some(q) = params.quiet_secs {
            parts.push(format!("quiet={q}"));
        }
        if let Some(s) = params.since {
            parts.push(format!("since={s}"));
        }
        if let Some(t) = params.timeout_secs {
            parts.push(format!("timeout={t}"));
        }
        let query = if parts.is_empty() {
            String::new()
        } else {
            format!("?{}", parts.join("&"))
        };
        self.get_operation("wait", &query)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Guía de solo lectura con la forma exacta de guide.go (readOnly),
    /// sin versión declarada (como la real) y con dos capacidades extra
    /// para fijar la clasificación: una desconocida y una de escritura.
    const REALISTIC_RO_GUIDE: &str = "# shoulder: a shared terminal\n\
        \n\
        You're connected to a live terminal on myhost: session \"work\", running `make test` in ~/proyecto.\n\
        A person uses this terminal too, possibly right now. Your access is read-only: you can watch it, but not type into it.\n\
        \n\
        Every call is:\n\
        \n\
            curl -s http://127.0.0.1:7357/TOKEN/ENDPOINT\n\
        \n\
        ## Look\n\
        \n\
        - **GET capture-pane** - what the screen shows now, as text.\n\
        - **GET status** - JSON: running, exit_code, foreground, at_prompt.\n\
        - **GET output** - what the program printed. Each reply ends with `[offset N]`.\n\
        - **GET teleport** - (capacidad inventada para la prueba).\n\
        \n\
        ## Wait\n\
        \n\
        **GET wait** blocks until something happens.\n\
        \n\
        - **POST run** - (escritura; el adaptador nunca debe invocarla).\n";

    #[test]
    fn parses_realistic_readonly_guide_origin_and_ops() {
        let guide = parse_guide(REALISTIC_RO_GUIDE);
        assert!(guide.is_shoulder_guide);
        assert_eq!(guide.access, Access::ReadOnly);
        assert_eq!(guide.version, None, "la guía real no declara versión");
        assert_eq!(guide.origin.host.as_deref(), Some("myhost"));
        assert_eq!(guide.origin.session.as_deref(), Some("work"));
        assert_eq!(guide.origin.command.as_deref(), Some("make test"));
        assert_eq!(guide.origin.cwd.as_deref(), Some("~/proyecto"));
        let enabled: Vec<&str> = guide
            .enabled_operations()
            .iter()
            .map(|o| o.name.as_str())
            .collect();
        assert_eq!(enabled, vec!["capture-pane", "status", "output", "wait"]);
        check_compatible(&guide).unwrap();
        let summary = guide.summary();
        assert!(summary.contains("host=myhost"), "summary={summary}");
        assert!(summary.contains("sesión=\"work\""), "summary={summary}");
        assert!(summary.contains("no consta"), "summary={summary}");
        assert!(
            summary.contains("GET capture-pane -- habilitada"),
            "summary={summary}"
        );
    }

    #[test]
    fn unknown_and_write_capabilities_are_disabled_but_visible() {
        let guide = parse_guide(REALISTIC_RO_GUIDE);
        let teleport = guide
            .operations
            .iter()
            .find(|o| o.name == "teleport")
            .expect("teleport debe aparecer");
        assert!(!teleport.enabled);
        assert!(
            teleport
                .disabled_reason
                .as_deref()
                .unwrap_or("")
                .contains("desconocida"),
            "{teleport:?}"
        );
        let run = guide
            .operations
            .iter()
            .find(|o| o.name == "run")
            .expect("run debe aparecer");
        assert!(!run.enabled);
        assert!(
            run.disabled_reason
                .as_deref()
                .unwrap_or("")
                .contains("escritura"),
            "{run:?}"
        );
        let summary = guide.summary();
        assert!(
            summary.contains("teleport -- deshabilitada"),
            "summary={summary}"
        );
        assert!(
            summary.contains("POST run -- deshabilitada"),
            "summary={summary}"
        );
    }

    #[test]
    fn readwrite_guide_is_incompatible() {
        let text = REALISTIC_RO_GUIDE.replace(
            "read-only: you can watch it, but not type into it",
            "read-write: you can type into it",
        );
        let guide = parse_guide(&text);
        assert_eq!(guide.access, Access::ReadWrite);
        let err = check_compatible(&guide).unwrap_err().to_string();
        assert!(err.contains("alcance"), "err={err}");
    }

    #[test]
    fn declared_version_major_must_be_supported() {
        let ok = parse_guide(&format!("{REALISTIC_RO_GUIDE}\nversion: 1\n"));
        assert_eq!(ok.version.as_deref(), Some("1"));
        check_compatible(&ok).unwrap();
        assert!(ok.summary().contains("versión de la guía: 1"));

        let future = parse_guide(&format!("{REALISTIC_RO_GUIDE}\nversion: 99\n"));
        assert_eq!(future.version.as_deref(), Some("99"));
        let err = check_compatible(&future).unwrap_err().to_string();
        assert!(err.contains("versión de guía no soportada"), "err={err}");
        assert!(err.contains("99"), "err={err}");
    }

    #[test]
    fn non_shoulder_text_is_incompatible() {
        let guide = parse_guide("hello world\nGET status\n");
        let err = check_compatible(&guide).unwrap_err().to_string();
        assert!(err.contains("no es una guía de Shoulder"), "err={err}");
    }

    #[test]
    fn url_parse_accepts_loopback_and_rejects_nonlocal() {
        let base = ShoulderBase::parse_url("http://127.0.0.1:7357/abc123XYZ_-").unwrap();
        assert_eq!(base.normalized(), "http://127.0.0.1:7357/abc123XYZ_-");
        assert_eq!(base.target("status"), "/abc123XYZ_-/status");
        assert_eq!(base.target(""), "/abc123XYZ_-/");
        assert!(ShoulderBase::parse_url("http://localhost:7357/tok/").is_ok());
        assert!(ShoulderBase::parse_url("http://[::1]:7357/tok").is_ok());

        for bad in [
            "http://203.0.113.9:7357/tok",     // no local
            "http://192.168.1.20:7357/tok",    // LAN, no loopback
            "https://127.0.0.1:7357/tok",      // sin TLS en std
            "http://127.0.0.1:7357/",          // sin token
            "http://127.0.0.1:7357/tok/extra", // ruta, no token
            "http://127.0.0.1:7357/tok?x=1",   // query
            "http://user@127.0.0.1:7357/tok",  // userinfo
            "http://shoulder/tok",             // requiere --unix-socket
            "http://127.0.0.1:7357/..",        // token inválido
        ] {
            assert!(
                ShoulderBase::parse_url(bad).is_err(),
                "debió rechazar: {bad}"
            );
        }
        assert_eq!(
            ShoulderBase::token_of_shoulder_url("http://shoulder/tok9").unwrap(),
            "tok9"
        );
    }

    #[test]
    fn op_target_allowlist_rejects_write_and_injection() {
        assert_eq!(
            op_target("tok", "output", "?since=42").unwrap(),
            "/tok/output?since=42"
        );
        for bad_name in [
            "run",
            "send-keys",
            "teleport",
            "../ctl/quit",
            "status/extra",
            "",
        ] {
            assert!(
                op_target("tok", bad_name, "").is_err(),
                "debió rechazar op: {bad_name:?}"
            );
        }
        assert!(op_target("tok", "wait", "?pattern=a b").is_err());
        assert!(op_target("tok", "wait", "pattern=x").is_err());
    }

    #[test]
    fn percent_encoding_covers_reserved_chars() {
        assert_eq!(percent_encode("a b&c=d/e"), "a%20b%26c%3Dd%2Fe");
        assert_eq!(percent_encode("plain-1_2.3~"), "plain-1_2.3~");
    }

    #[test]
    fn chunked_body_is_decoded_and_length_respected() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
        let resp = parse_http_response(raw).unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, "hello world");

        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhelloEXTRA";
        let resp = parse_http_response(raw).unwrap();
        assert_eq!(resp.body, "hello");
    }

    #[test]
    fn local_access_lifecycle_and_permissions() {
        let path = std::env::temp_dir().join(format!(
            "begira-shoulder-test-{}-{}.json",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_file(&path);
        let base = ShoulderBase::parse_url("http://127.0.0.1:7357/tok").unwrap();
        // Sin acceso: error local, sin red.
        assert!(matches!(
            check_local_access(&path, &base),
            Err(ShoulderError::NoLocalAccess(_))
        ));
        write_local_access(&path, &base.normalized(), false).unwrap();
        check_local_access(&path, &base).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "modo={mode:o}");
        }
        disconnect_local(&path, &base).unwrap();
        assert!(matches!(
            check_local_access(&path, &base),
            Err(ShoulderError::LocalAccessRevoked)
        ));
        let _ = std::fs::remove_file(&path);
    }
}
