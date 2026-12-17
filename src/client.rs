//! Cliente mínimo del protocolo: habla HTTP/1.1 sobre el socket Unix.
//! Lo usan los subcomandos `status`/`wait`/`revoke` y, en segundo plano,
//! el `run` en primer plano (que espera como un cliente más).

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::protocol::{parse_client_state, ClientState};

/// Ruta por defecto del socket si el usuario no pasa `--socket`:
/// `$XDG_RUNTIME_DIR/begira-<pid>-<nanos>.sock` o `/tmp/...` si no hay
/// XDG_RUNTIME_DIR o la ruta haría peligrar el límite de `sun_path`.
pub fn default_socket_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let name = format!("begira-{}-{}.sock", std::process::id(), nanos);
    let candidate = dir.join(&name);
    if candidate.as_os_str().len() > 100 {
        PathBuf::from(format!("/tmp/{name}"))
    } else {
        candidate
    }
}

/// Respuesta HTTP recibida: código de estado y cuerpo.
#[derive(Clone, Debug)]
pub struct Response {
    pub status: u16,
    pub body: String,
}

/// Ejecuta una petición y devuelve código + cuerpo. La petición no lleva
/// cuerpo; se lee hasta EOF (el servidor responde con `Connection: close`).
pub fn request(socket: &Path, method: &str, target: &str) -> std::io::Result<Response> {
    let mut stream = UnixStream::connect(socket)?;
    let req = format!("{method} {target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes())?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw)?;
    let text = String::from_utf8_lossy(&raw).to_string();
    let status_line = text.lines().next().unwrap_or("");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let body = match text.find("\r\n\r\n") {
        Some(idx) => text[idx + 4..].to_string(),
        None => String::new(),
    };
    Ok(Response { status, body })
}

/// Como [`request`] pero con cuerpo (BEG-029: cargas OTLP/JSON a
/// `POST /v1/traces`). Devuelve código + cuerpo de la respuesta.
pub fn request_with_body(
    socket: &Path,
    method: &str,
    target: &str,
    body: &[u8],
    content_type: &str,
) -> std::io::Result<Response> {
    let mut stream = UnixStream::connect(socket)?;
    let head = format!(
        "{method} {target} HTTP/1.1\r\nHost: localhost\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw)?;
    let text = String::from_utf8_lossy(&raw).to_string();
    let status_line = text.lines().next().unwrap_or("");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let body = match text.find("\r\n\r\n") {
        Some(idx) => text[idx + 4..].to_string(),
        None => String::new(),
    };
    Ok(Response { status, body })
}

/// Espera el resultado consultando `/wait`. Con `timeout_ms = None`
/// bloquea hasta que el comando termina; el servidor conserva el
/// resultado, así que si el comando ya terminó responde al instante.
pub fn wait_for_outcome(
    socket: &Path,
    timeout_ms: Option<u64>,
) -> std::io::Result<Option<ClientState>> {
    let target = match timeout_ms {
        Some(ms) => format!("/wait?timeout_ms={ms}"),
        None => "/wait".to_string(),
    };
    // Reintentos de conexión incluidos: `serve` puede tardar unos ms en enlazar.
    let mut last_err = None;
    for _ in 0..80 {
        match request(socket, "GET", &target) {
            Ok(resp) if resp.status == 200 => return Ok(parse_client_state(&resp.body)),
            Ok(resp) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    format!("HTTP {}: {}", resp.status, resp.body.trim()),
                ))
            }
            Err(e) => {
                last_err = Some(e);
                std::thread::sleep(Duration::from_millis(25));
            }
        }
    }
    Err(last_err.unwrap_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::NotFound, "servidor inalcanzable")
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_path_is_absolute_sock_and_short() {
        let p = default_socket_path();
        assert!(p.is_absolute());
        assert!(p.to_string_lossy().ends_with(".sock"));
        assert!(p.as_os_str().len() <= 100);
        assert!(p.to_string_lossy().contains("begira-"));
    }
}
