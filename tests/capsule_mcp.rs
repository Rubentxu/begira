//! Integración BEG-124: cápsulas de situación a agentes por la
//! superficie MCP existente (`begira mcp --socket RUTA`) contra
//! `serve` reales, con el mismo arnés cliente JSON-RPC por
//! líneas de `tests/mcp_stdio.rs`.
//!
//! Recorrido: descubrimiento de las tres herramientas de
//! cápsula, delta sin base declarada, resumen paginado con
//! cada elemento etiquetado por nivel y base, ampliación de
//! una referencia de la misma cápsula, referencia inexistente
//! declarada, delta vacío tras reobtener sin cambios, y dos
//! sesiones cuyo MCP jamás mezcla la cápsula ajena (cada
//! servidor queda fijado a su instancia).

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn test_socket(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("begira-capsule-{tag}-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&p);
    p
}

fn wait_socket(socket: &Path) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !socket.exists() {
        assert!(
            Instant::now() < deadline,
            "socket no apareció: {}",
            socket.display()
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn http(socket: &Path, method: &str, target: &str) -> (u16, String) {
    let mut s = UnixStream::connect(socket).expect("conectar al socket");
    s.write_all(
        format!("{method} {target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    )
    .unwrap();
    let mut raw = String::new();
    s.read_to_string(&mut raw).unwrap();
    let status: u16 = raw
        .split_whitespace()
        .nth(1)
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let body = raw.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (status, body)
}

fn wait_capsule_ok(socket: &Path) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let (status, body) = http(socket, "GET", "/v1/capsule");
        if status == 200 && body.contains("\"schema\":\"begira-capsule\"") {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timeout esperando la cápsula; último estado {status}: {body}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn spawn_serve(socket: &Path) -> Child {
    Command::new(bin())
        .arg("serve")
        .arg("--socket")
        .arg(socket)
        .arg("--retain-secs")
        .arg("30")
        .arg("--")
        .arg("/bin/sh")
        .arg("-c")
        .arg("printf 'capsula-ok\\n'; sleep 15")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

fn cleanup_serve(socket: &Path, serve: &mut Child) {
    let _ = http(socket, "DELETE", "/revoke");
    let _ = serve.wait();
    let _ = std::fs::remove_file(socket);
}

fn instance_of(socket: &Path) -> String {
    let (status, body) = http(socket, "GET", "/evidence");
    assert_eq!(status, 200, "GET /evidence -> {status}: {body}");
    let marker = "\"instance\":\"";
    let start = body
        .find(marker)
        .unwrap_or_else(|| panic!("sin instance: {body}"))
        + marker.len();
    let end = body[start..]
        .find('"')
        .unwrap_or_else(|| panic!("instance sin cerrar: {body}"))
        + start;
    body[start..end].to_string()
}

/// Arnés cliente MCP por stdio (el mismo de `mcp_stdio.rs`).
struct Mcp {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<String>,
    next_id: i64,
}

impl Mcp {
    fn spawn(socket: &Path) -> Mcp {
        let mut child = Command::new(bin())
            .arg("mcp")
            .arg("--socket")
            .arg(socket)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut buf: Vec<u8> = Vec::new();
            let mut byte = [0u8; 1];
            loop {
                match stdout.read(&mut byte) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if byte[0] == b'\n' {
                            let line = String::from_utf8_lossy(&buf).into_owned();
                            buf.clear();
                            if tx.send(line).is_err() {
                                break;
                            }
                        } else {
                            buf.push(byte[0]);
                        }
                    }
                }
            }
        });
        let mut mcp = Mcp {
            child,
            stdin,
            rx,
            next_id: 1,
        };
        let reply = mcp.request(
            "initialize",
            "{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{},\"clientInfo\":{\"name\":\"begira-test\",\"version\":\"0\"}}",
        );
        assert!(
            reply.contains("\"protocolVersion\":\"2025-06-18\""),
            "initialize: {reply}"
        );
        mcp.notify("notifications/initialized", "{}");
        mcp
    }

    fn request(&mut self, method: &str, params: &str) -> String {
        let id = self.next_id;
        self.next_id += 1;
        let line = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"method\":\"{method}\",\"params\":{params}}}"
        );
        self.stdin.write_all(line.as_bytes()).unwrap();
        self.stdin.write_all(b"\n").unwrap();
        self.stdin.flush().unwrap();
        let reply = self
            .rx
            .recv_timeout(Duration::from_secs(15))
            .unwrap_or_else(|e| panic!("sin respuesta a {method}: {e}"));
        assert!(
            reply.contains(&format!("\"id\":{id}")),
            "respuesta ajena a {method}: {reply}"
        );
        reply
    }

    fn notify(&mut self, method: &str, params: &str) {
        let line = format!("{{\"jsonrpc\":\"2.0\",\"method\":\"{method}\",\"params\":{params}}}");
        self.stdin.write_all(line.as_bytes()).unwrap();
        self.stdin.write_all(b"\n").unwrap();
        self.stdin.flush().unwrap();
    }

    /// Llama a una herramienta y devuelve (texto, isError).
    fn call(&mut self, name: &str, arguments: &str) -> (String, bool) {
        let params = format!("{{\"name\":\"{name}\",\"arguments\":{arguments}}}");
        let reply = self.request("tools/call", &params);
        tool_text(&reply).unwrap_or_else(|| panic!("{name} sin texto de herramienta: {reply}"))
    }

    fn close(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Extrae el texto de `content[0]` desescapando el JSON recibido.
fn tool_text(reply: &str) -> Option<(String, bool)> {
    let is_error = reply.contains("\"isError\":true");
    let marker = "\"type\":\"text\",\"text\":\"";
    let start = reply.find(marker)? + marker.len();
    let mut out = String::new();
    let mut chars = reply[start..].chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some((out, is_error)),
            '\\' => match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    let code = u32::from_str_radix(&hex, 16).ok()?;
                    out.push(char::from_u32(code)?);
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

fn first_ref(text: &str) -> String {
    let marker = "\"ref\":\"";
    let start = text
        .find(marker)
        .unwrap_or_else(|| panic!("sin ref en : {text}"))
        + marker.len();
    let end = text[start..]
        .find('"')
        .unwrap_or_else(|| panic!("ref sin cerrar: {text}"))
        + start;
    text[start..end].to_string()
}

#[test]
fn capsula_resumen_ampliacion_delta_y_dos_sesiones() {
    let socket_a = test_socket("a");
    let socket_b = test_socket("b");
    let mut serve_a = spawn_serve(&socket_a);
    let mut serve_b = spawn_serve(&socket_b);
    wait_socket(&socket_a);
    wait_socket(&socket_b);
    wait_capsule_ok(&socket_a);
    wait_capsule_ok(&socket_b);
    let instance_a = instance_of(&socket_a);
    let instance_b = instance_of(&socket_b);
    assert_ne!(instance_a, instance_b);

    let mut mcp_a = Mcp::spawn(&socket_a);
    let mut mcp_b = Mcp::spawn(&socket_b);

    // Descubrimiento: las tres herramientas de cápsula.
    let reply = mcp_a.request("tools/list", "{}");
    for expected in [
        "begira_get_capsule",
        "begira_get_capsule_delta",
        "begira_get_capsule_ref",
    ] {
        assert!(
            reply.contains(&format!("\"name\":\"{expected}\"")),
            "{expected}: {reply}"
        );
    }

    // Delta sin base previa: declarado, nunca vacío en silencio.
    let (text, is_error) = mcp_a.call("begira_get_capsule_delta", "{}");
    assert!(is_error, "delta sin base: {text}");
    assert!(text.contains("capsule_baseline_missing"), "{text}");

    // Resumen: ligado a la sesión A, con conteos y cada
    // elemento etiquetado (refs == niveles en la página).
    let (page, is_error) = mcp_a.call("begira_get_capsule", "{\"max_bytes\":2048}");
    assert!(!is_error, "resumen: {page}");
    assert!(page.len() <= 2048, "página de {} bytes", page.len());
    assert!(
        page.contains(&format!("\"session_instance\":\"{instance_a}\"")),
        "cabecera de A: {page}"
    );
    assert!(page.contains("\"counts\":{"), "conteos: {page}");
    assert!(
        page.contains("\"raw_context_bytes\":"),
        "bruto declarado: {page}"
    );
    assert!(
        page.contains("\"identity_unverifiable\":\"window_id\""),
        "{page}"
    );
    assert!(
        page.contains("\"level\":\"absent\""),
        "desconocidos: {page}"
    );
    let refs = page.matches("\"ref\":\"").count();
    let levels = page.matches("\"level\":\"").count();
    assert!(
        refs > 0 && refs == levels,
        "refs={refs} niveles={levels}: {page}"
    );
    assert!(
        !page.contains("\"detail\":"),
        "sin detalle en resumen: {page}"
    );

    // Ampliación de una referencia de esta misma cápsula.
    let reference = first_ref(&page);
    let (detail, is_error) = mcp_a.call(
        "begira_get_capsule_ref",
        &format!("{{\"ref\":\"{reference}\"}}"),
    );
    assert!(!is_error, "ampliación: {detail}");
    assert!(
        detail.contains(&format!("\"ref\":\"{reference}\"")),
        "{detail}"
    );
    assert!(
        detail.contains("\"detail\":{"),
        "detalle ampliado: {detail}"
    );
    assert!(
        detail.contains(&format!("\"session_instance\":\"{instance_a}\"")),
        "ámbito A en la ampliación: {detail}"
    );

    // Referencia inexistente: declarado, sin datos ajenos.
    let (text, is_error) = mcp_a.call("begira_get_capsule_ref", "{\"ref\":\"e-no-existe\"}");
    assert!(is_error, "ref inexistente: {text}");
    assert!(text.contains("capsule_ref_not_found"), "{text}");

    // Reobtener sin cambios y pedir el delta: cero cambios
    // declarados contra la base fijada.
    let (page2, is_error) = mcp_a.call("begira_get_capsule", "{}");
    assert!(!is_error, "resumen 2: {page2}");
    let (delta, is_error) = mcp_a.call("begira_get_capsule_delta", "{}");
    assert!(!is_error, "delta: {delta}");
    assert!(
        delta.contains("\"changes_total\":0"),
        "delta vacío: {delta}"
    );
    assert!(delta.contains("\"from_revision\":"), "{delta}");
    assert!(delta.contains("\"to_revision\":"), "{delta}");

    // La sesión B declara su propia instancia y jamás la de A;
    // cada MCP responde solo con su sesión fijada.
    let (page_b, is_error) = mcp_b.call("begira_get_capsule", "{}");
    assert!(!is_error, "resumen B: {page_b}");
    assert!(
        page_b.contains(&format!("\"session_instance\":\"{instance_b}\"")),
        "cabecera de B: {page_b}"
    );
    assert!(
        !page_b.contains(&format!("\"session_instance\":\"{instance_a}\"")),
        "fuga de A en B: {page_b}"
    );

    mcp_a.close();
    mcp_b.close();
    cleanup_serve(&socket_a, &mut serve_a);
    cleanup_serve(&socket_b, &mut serve_b);
}
