//! Integración BEG-005: marca «aquí me he perdido» sobre el socket
//! Unix. Congelar, listar, descartar y comprobar que la ventana vive
//! solo en memoria (al salir el servidor no queda evidencia en disco)
//! y que ningún cuerpo filtra argv ni entorno del hijo.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn test_socket(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("begira-mk-{}-{tag}.sock", std::process::id()));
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

fn spawn_serve(socket: &Path, cmd: &[&str], envs: &[(&str, &str)]) -> Child {
    let mut c = Command::new(bin());
    c.arg("serve")
        .arg("--socket")
        .arg(socket)
        .arg("--retain-secs")
        .arg("30")
        .arg("--")
        .args(cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for (k, v) in envs {
        c.env(k, v);
    }
    c.spawn().unwrap()
}

fn run_cli(args: &[&str]) -> Output {
    Command::new(bin())
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn mark_freezes_supervisor_facts_and_discard_removes_it() {
    let socket = test_socket("freeze");
    let mut serve = spawn_serve(
        &socket,
        &["/bin/sh", "-c", "sleep 2", "ARGV_SENTINEL_7f3a"],
        &[("ENV_SENTINEL_9b1c", "secreto")],
    );
    wait_socket(&socket);

    let (status, body) = http(&socket, "GET", "/evidence");
    assert_eq!(status, 200);
    assert!(body.contains("\"epoch\":1"), "evidence={body}");
    assert!(body.contains("\"instance\":\"begira-"), "evidence={body}");
    assert!(body.contains("\"fact_count\":1"), "evidence={body}");
    assert!(body.contains("\"dropped_facts\":0"), "evidence={body}");
    assert!(body.contains("\"window_ms\":30000"), "evidence={body}");
    for leak in ["SENTINEL", "secreto", "sleep"] {
        assert!(!body.contains(leak), "fuga {leak}: {body}");
    }

    let (status, body) = http(&socket, "POST", "/mark");
    assert_eq!(status, 200);
    assert!(body.contains("\"mark_id\":1"), "mark={body}");
    assert!(body.contains("\"kind\":\"session_started\""), "mark={body}");
    assert!(body.contains("\"source\":\"supervisor\""), "mark={body}");
    assert!(body.contains("\"actor\":\"supervisor\""), "mark={body}");
    assert!(body.contains("\"epoch\":1"), "mark={body}");
    assert!(body.contains("\"seq\":1"), "mark={body}");
    assert!(body.contains("\"complete\":true"), "mark={body}");
    assert!(body.contains("\"dropped_facts\":0"), "mark={body}");
    for leak in ["SENTINEL", "secreto", "sleep"] {
        assert!(!body.contains(leak), "fuga {leak}: {body}");
    }

    let (status, body) = http(&socket, "GET", "/marks");
    assert_eq!(status, 200);
    assert!(body.contains("\"mark_id\":1"), "marks={body}");
    assert!(body.contains("\"fact_count\":1"), "marks={body}");

    let (status, body) = http(&socket, "DELETE", "/mark?id=1");
    assert_eq!(status, 200);
    assert_eq!(body, "{\"discarded\":true,\"id\":1}");

    let (_, body) = http(&socket, "GET", "/marks");
    assert_eq!(body, "{\"marks\":[]}");

    // Descartar dos veces o sin id no es éxito silencioso.
    let (status, body) = http(&socket, "DELETE", "/mark?id=1");
    assert_eq!(status, 404);
    assert_eq!(body, "{\"error\":\"mark_not_found\"}");
    let (status, _) = http(&socket, "DELETE", "/mark");
    assert_eq!(status, 400);

    let (_, body) = http(&socket, "GET", "/status");
    assert_eq!(body, "{\"state\":\"running\"}");
    let _ = http(&socket, "DELETE", "/revoke");
    let _ = serve.wait();
    let _ = std::fs::remove_file(&socket);
}

#[test]
fn cli_mark_evidence_and_discard_roundtrip() {
    let socket = test_socket("cli");
    let mut serve = spawn_serve(&socket, &["sleep", "2"], &[]);
    wait_socket(&socket);
    let sock = socket.to_str().unwrap();

    let out = run_cli(&["evidence", "--socket", sock]);
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("\"instance\":"), "evidence={text}");

    let out = run_cli(&["mark", "--socket", sock]);
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("\"kind\":\"session_started\""), "mark={text}");
    assert!(text.contains("\"mark_id\":1"), "mark={text}");

    let out = run_cli(&["discard", "--socket", sock, "--id", "1"]);
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("\"discarded\":true"), "discard={text}");

    // Sin --id es error de uso (2), no un descarte fingido.
    let out = run_cli(&["discard", "--socket", sock]);
    assert_eq!(out.status.code(), Some(2));

    let _ = http(&socket, "DELETE", "/revoke");
    let _ = serve.wait();
    let _ = std::fs::remove_file(&socket);
}

#[test]
fn fast_command_mark_orders_started_before_finished() {
    let socket = test_socket("fast-order");
    let mut serve = spawn_serve(&socket, &["/bin/true"], &[]);
    wait_socket(&socket);
    let (_, body) = http(&socket, "GET", "/wait");
    assert!(body.contains("\"outcome\":\"success\""), "wait={body}");
    let (status, body) = http(&socket, "POST", "/mark");
    assert_eq!(status, 200);
    let started = body.find("\"kind\":\"session_started\"").expect(&body);
    let finished = body.find("\"kind\":\"session_finished\"").expect(&body);
    assert!(started < finished, "orden incorrecto: {body}");
    assert!(body.contains("\"seq\":1"), "mark={body}");
    assert!(body.contains("\"seq\":2"), "mark={body}");
    assert!(body.contains("outcome=success"), "mark={body}");
    assert!(body.contains("\"complete\":true"), "mark={body}");
    let _ = http(&socket, "DELETE", "/revoke");
    let _ = serve.wait();
    let _ = std::fs::remove_file(&socket);
}

#[test]
fn evidence_window_does_not_persist_to_disk_on_exit() {
    let dir = std::env::temp_dir().join(format!("begira-mkdisk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let socket = dir.join("s.sock");
    let mut serve = spawn_serve(&socket, &["sleep", "1"], &[]);
    wait_socket(&socket);
    let (status, body) = http(&socket, "POST", "/mark");
    assert_eq!(status, 200);
    assert!(body.contains("\"mark_id\":1"), "mark={body}");
    let _ = http(&socket, "DELETE", "/revoke");
    let _ = serve.wait();
    // Al salir el servidor: ni socket ni archivo de evidencia alguno.
    let entries: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .collect();
    assert!(
        entries.is_empty(),
        "quedan ficheros tras salir: {entries:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
