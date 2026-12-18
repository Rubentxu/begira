//! Integración BEG-050: una conexión interrumpida se retoma sin
//! inventar un resultado (seguimiento de BEG-036).
//!
//! - Doble de transporte con salida vacía (listener loopback real
//!   que cierra sin responder): la CLI declara `connection_lost`,
//!   ofrece el cursor conocido y no inventa instancia ni resultado.
//! - Sesión autorizada en dos extremos: dos supervisores reales en
//!   dos sockets Unix con invitaciones y listeners directos en
//!   loopback distintos (no hay dos equipos físicos en esta
//!   máquina: son dos extremos locales separados, declarado). Cada
//!   extremo responde con su propia instancia; tras revocar la
//!   invitación de un extremo, el acceso se deniega con
//!   `invite_revoked` y ya no se ofrece reanudación por cursor.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn test_socket(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "begira-remote050-{tag}-{}.sock",
        std::process::id()
    ));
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

fn json_str(body: &str, key: &str) -> String {
    let needle = format!("\"{key}\":\"");
    let start = body
        .find(&needle)
        .unwrap_or_else(|| panic!("sin {key} en {body}"))
        + needle.len();
    let rest = &body[start..];
    rest[..rest.find('"').unwrap()].to_string()
}

fn spawn_serve(socket: &Path) -> Child {
    Command::new(bin())
        .arg("serve")
        .arg("--socket")
        .arg(socket)
        .arg("--retain-secs")
        .arg("30")
        .arg("--")
        .args(["/bin/sleep", "10"])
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

/// Lanza `remote listen` en loopback con puerto 0 y aprende el
/// puerto real de su primera línea de anuncio.
fn spawn_listen(socket: &Path) -> (Child, u16) {
    let mut child = Command::new(bin())
        .arg("remote")
        .arg("listen")
        .arg("--socket")
        .arg(socket)
        .arg("--listen")
        .arg("127.0.0.1:0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(stdout).read_line(&mut line);
        let _ = tx.send(line);
    });
    let line = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("remote listen no anunció su dirección");
    let after_host = line
        .rsplit(':')
        .next()
        .unwrap_or_else(|| panic!("sin puerto en el anuncio: {line}"));
    let digits: String = after_host
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let port: u16 = digits
        .parse()
        .unwrap_or_else(|_| panic!("sin puerto en el anuncio: {line}"));
    (child, port)
}

fn remote_query(port: u16, token: &str, verb: &str, since: u64) -> Output {
    let mut cmd = Command::new(bin());
    cmd.args(["remote", "query", "--url"])
        .arg(format!("http://127.0.0.1:{port}"))
        .args(["--recipient", "ana", "--token", token, verb]);
    if verb == "events" {
        cmd.args(["--since"]).arg(since.to_string());
    }
    cmd.output().unwrap()
}

#[test]
fn empty_transport_double_is_declared_interruption_with_cursor() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 1024];
        let _ = stream.read(&mut buf);
        // Cierra sin responder: salida vacía del transporte.
    });
    let out = remote_query(port, &"0".repeat(32), "events", 4);
    server.join().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains("\"error\":\"connection_lost\""), "{stdout}");
    assert!(stdout.contains("\"resume\":\"cursor\""), "{stdout}");
    assert!(stdout.contains("\"cursor\":4"), "{stdout}");
    assert!(stdout.contains("\"instance\":null"), "{stdout}");
    assert!(!stdout.contains("\"result\""), "{stdout}");
    assert!(!stdout.contains("\"status\":0"), "{stdout}");
}

#[test]
fn authorized_session_on_two_endpoints_and_revocation_denies_resume() {
    let socket_a = test_socket("a");
    let socket_b = test_socket("b");
    let mut serve_a = spawn_serve(&socket_a);
    wait_socket(&socket_a);
    let mut serve_b = spawn_serve(&socket_b);
    wait_socket(&socket_b);
    let (mut listen_a, port_a) = spawn_listen(&socket_a);
    let (mut listen_b, port_b) = spawn_listen(&socket_b);
    assert_ne!(port_a, port_b);

    let invite = |socket: &Path| {
        let (status, body) = http(socket, "POST", "/remote/invite?recipient=ana&ttl_ms=60000");
        assert_eq!(status, 200, "{body}");
        (json_str(&body, "instance"), json_str(&body, "token"))
    };
    let (instance_a, token_a) = invite(&socket_a);
    let (instance_b, token_b) = invite(&socket_b);
    assert_ne!(instance_a, instance_b);
    assert_ne!(token_a, token_b);

    // Extremo A: sesión autorizada, instancia propia.
    let out = remote_query(port_a, &token_a, "status", 0);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(stdout.contains("\"status\":200"), "{stdout}");
    assert!(
        stdout.contains(&format!("\"instance\":\"{instance_a}\"")),
        "{stdout}"
    );
    assert!(stdout.contains("\"transport\":\"direct\""), "{stdout}");

    // Extremo B: la otra instancia; el token de A no vale allí.
    let out = remote_query(port_b, &token_b, "status", 0);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains(&format!("\"instance\":\"{instance_b}\"")),
        "{stdout}"
    );
    let out = remote_query(port_b, &token_a, "status", 0);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains("\"error\":\"invite_invalid\""), "{stdout}");

    // Revocación en A: acceso denegado como respuesta válida
    // diferenciada (no conexión perdida) y sin reanudación.
    let (status, body) = http(&socket_a, "DELETE", "/remote/invite?recipient=ana");
    assert_eq!(status, 200, "{body}");
    // Ni siquiera para events con cursor conocido se ofrece
    // reanudación tras revocar: la validación deniega antes.
    let out = remote_query(port_a, &token_a, "events", 0);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains("\"error\":\"invite_revoked\""), "{stdout}");
    assert!(stdout.contains("\"resume\":\"none\""), "{stdout}");
    assert!(!stdout.contains("\"resume\":\"cursor\""), "{stdout}");

    // B sigue autorizada tras la revocación de A.
    let out = remote_query(port_b, &token_b, "status", 0);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(out.status.code(), Some(0), "{stdout}");

    // Recorrido real por el relay stdio (sin doble ssh): una
    // petición HTTP escrita en stdin y la respuesta en stdout,
    // etiquetada relayed y con la instancia de B.
    let mut relay = Command::new(bin())
        .args(["remote", "relay", "--socket"])
        .arg(&socket_b)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    {
        let mut stdin = relay.stdin.take().unwrap();
        stdin
            .write_all(
                format!(
                    "GET /status HTTP/1.1\r\nHost: relay\r\nAuthorization: Bearer {token_b}\r\nX-Begira-Recipient: ana\r\nConnection: close\r\n\r\n"
                )
                .as_bytes(),
            )
            .unwrap();
    }
    let relay_out = relay.wait_with_output().unwrap();
    let relay_text = String::from_utf8_lossy(&relay_out.stdout).to_string();
    assert!(relay_out.status.success(), "{relay_text}");
    assert!(relay_text.contains("200"), "{relay_text}");
    assert!(
        relay_text.contains("X-Begira-Transport: relayed"),
        "{relay_text}"
    );
    assert!(relay_text.contains(&instance_b), "{relay_text}");

    let _ = listen_a.kill();
    let _ = listen_a.wait();
    let _ = listen_b.kill();
    let _ = listen_b.wait();
    cleanup_serve(&socket_a, &mut serve_a);
    cleanup_serve(&socket_b, &mut serve_b);
}
