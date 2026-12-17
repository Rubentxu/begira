//! Integración BEG-002: `/screen` (instantánea y diff por filas),
//! `/resize` y los subcomandos `screen`/`resize` del binario, contra
//! un `serve --pty` real. La sesión sin PTY responde 409.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn test_socket(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("begira-pty-{tag}-{}.sock", std::process::id()));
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

fn json_u64(body: &str, key: &str) -> u64 {
    let needle = format!("\"{key}\":");
    let start = body
        .find(&needle)
        .unwrap_or_else(|| panic!("sin {key} en {body}"))
        + needle.len();
    let rest = &body[start..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().unwrap()
}

fn wait_body_contains(socket: &Path, target: &str, needle: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let (status, body) = http(socket, "GET", target);
        assert_eq!(status, 200, "GET {target} -> {status}: {body}");
        if body.contains(needle) {
            return body;
        }
        assert!(
            Instant::now() < deadline,
            "timeout esperando {needle:?} en {target}; ultimo: {body}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn spawn_serve_pty(
    socket: &Path,
    cols: u16,
    rows: u16,
    script: &str,
    envs: &[(&str, &str)],
) -> Child {
    let mut c = Command::new(bin());
    c.arg("serve")
        .arg("--socket")
        .arg(socket)
        .arg("--retain-secs")
        .arg("30")
        .arg("--pty")
        .arg("--cols")
        .arg(cols.to_string())
        .arg("--rows")
        .arg(rows.to_string())
        .arg("--")
        .arg("/bin/sh")
        .arg("-c")
        .arg(script)
        .arg("ARGV_SENTINEL_7f3a")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for (k, v) in envs {
        c.env(k, v);
    }
    c.spawn().unwrap()
}

fn spawn_serve_plain(socket: &Path, cmd: &[&str]) -> Child {
    Command::new(bin())
        .arg("serve")
        .arg("--socket")
        .arg(socket)
        .arg("--retain-secs")
        .arg("30")
        .arg("--")
        .args(cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

#[test]
fn pty_screen_snapshot_diff_and_resize() {
    let socket = test_socket("snap-diff");
    let script = "printf 'uno\\r\\ndos\\r\\n'; sleep 0.5; printf 'tres\\r\\n'; sleep 0.8; printf 'cuatro\\r\\n'; sleep 3";
    let mut serve = spawn_serve_pty(&socket, 40, 8, script, &[("ENV_SENTINEL_9b1c", "secreto")]);
    wait_socket(&socket);
    let _body = wait_body_contains(&socket, "/screen", "dos");
    let (status, body) = http(&socket, "GET", "/screen");
    assert_eq!(status, 200);
    assert!(body.contains("\"cols\":40"), "{body}");
    assert!(body.contains("\"lines\":[\"uno\",\"dos\""), "{body}");
    assert!(
        !body.contains("SENTINEL"),
        "sin argv/env en la vista: {body}"
    );
    assert!(!body.contains('\u{1B}'), "sin ESC crudo: {body}");
    // Sin base (since=0) se exige instantánea nueva.
    let (status, body) = http(&socket, "GET", "/screen?since=0");
    assert_eq!(status, 200);
    assert!(body.contains("\"snapshot_required\":true"), "{body}");
    // Esperar la fila 2 ("tres") y fijar la generación como base.
    let body = wait_body_contains(&socket, "/screen", "tres");
    let base = json_u64(&body, "gen");
    // Resize invalida cualquier base anterior.
    let (status, body) = http(&socket, "POST", "/resize?cols=30&rows=6");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"cols\":30"), "{body}");
    let (_, body) = http(&socket, "GET", "/screen?since=0");
    assert!(body.contains("\"cols\":30"), "tras resize: {body}");
    let (status, body) = http(&socket, "GET", &format!("/screen?since={base}"));
    assert_eq!(status, 200);
    assert!(
        body.contains("\"snapshot_required\":true"),
        "la base previa al resize ya no sirve: {body}"
    );
    // Diff desde una base vigente: solo la fila nueva.
    let body = wait_body_contains(&socket, "/screen", "cuatro");
    let base = json_u64(&body, "gen");
    let (_, body) = http(&socket, "GET", &format!("/screen?since={base}"));
    assert!(body.contains("\"snapshot_required\":false"), "{body}");
    assert!(
        body.contains("\"changed\":[]"),
        "sin cambios nuevos: {body}"
    );
    // (`cuatro` ya estaba en la instantánea base; el diff por filas
    // se ejercita en la prueba siguiente con salida posterior.)
    // Subcomandos del binario.
    let out = Command::new(bin())
        .arg("screen")
        .arg("--socket")
        .arg(&socket)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "screen CLI: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(text.contains("\"lines\""), "{text}");
    let out = Command::new(bin())
        .arg("resize")
        .arg("--socket")
        .arg(&socket)
        .arg("--cols")
        .arg("25")
        .arg("--rows")
        .arg("5")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "resize CLI: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("\"cols\":25"));
    // Limpiar.
    let _ = http(&socket, "DELETE", "/revoke");
    let _ = serve.wait();
}

#[test]
fn pty_diff_solo_fila_nueva() {
    let socket = test_socket("diff-row");
    let script =
        "printf 'alpha\\r\\nbeta\\r\\n'; sleep 0.6; printf '\u{1B}[2;1HGAMMA\\r\\n'; sleep 2";
    let mut serve = spawn_serve_pty(&socket, 30, 5, script, &[]);
    wait_socket(&socket);
    let body = wait_body_contains(&socket, "/screen", "beta");
    let base = json_u64(&body, "gen");
    let deadline = Instant::now() + Duration::from_secs(8);
    let diff_body: String;
    loop {
        let (status, body) = http(&socket, "GET", &format!("/screen?since={base}"));
        assert_eq!(status, 200, "{body}");
        if body.contains("GAMMA") {
            diff_body = body;
            break;
        }
        assert!(Instant::now() < deadline, "timeout esperando GAMMA: {body}");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        diff_body.contains("\"snapshot_required\":false"),
        "{diff_body}"
    );
    assert!(
        diff_body.contains("\"row\":1"),
        "solo la fila 1: {diff_body}"
    );
    assert!(diff_body.contains("GAMMA"), "{diff_body}");
    assert!(
        !diff_body.contains("\"row\":0"),
        "la fila 0 no cambio: {diff_body}"
    );
    let _ = http(&socket, "DELETE", "/revoke");
    let _ = serve.wait();
}

#[test]
fn pty_unicode_y_alt_restaurada_por_http() {
    let socket = test_socket("uni-alt");
    let script = "printf '\u{00F1}and\u{00FA} \u{1F30D}\\r\\n'; printf '\u{1B}[?1049hALTHTTP\u{1B}[?1049l'; printf 'main-ok\\r\\n'; sleep 2";
    let mut serve = spawn_serve_pty(&socket, 30, 5, script, &[]);
    wait_socket(&socket);
    let body = wait_body_contains(&socket, "/screen", "main-ok");
    assert!(
        body.contains("\u{00F1}and\u{00FA} \u{1F30D}"),
        "unicode: {body}"
    );
    assert!(!body.contains("ALTHTTP"), "alt abandonada: {body}");
    assert!(body.contains("\"alt\":false"), "{body}");
    let _ = http(&socket, "DELETE", "/revoke");
    let _ = serve.wait();
}

#[test]
fn screen_without_pty_is_409() {
    let socket = test_socket("no-pty");
    let mut serve = spawn_serve_plain(&socket, &["sleep", "2"]);
    wait_socket(&socket);
    let (status, body) = http(&socket, "GET", "/screen");
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("pty_not_enabled"), "{body}");
    let (status, body) = http(&socket, "POST", "/resize?cols=30&rows=6");
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("pty_not_enabled"), "{body}");
    let _ = http(&socket, "DELETE", "/revoke");
    let _ = serve.wait();
}

#[test]
fn run_pty_foreground_exit_code_and_screen() {
    let socket = test_socket("run-pty");
    let mut run = Command::new(bin())
        .arg("run")
        .arg("--socket")
        .arg(&socket)
        .arg("--retain-secs")
        .arg("30")
        .arg("--pty")
        .arg("--cols")
        .arg("30")
        .arg("--rows")
        .arg("5")
        .arg("--")
        .arg("/bin/sh")
        .arg("-c")
        .arg("printf 'desde-run\\r\\n'; exit 3")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_socket(&socket);
    let body = wait_body_contains(&socket, "/screen", "desde-run");
    assert!(body.contains("\"cols\":30"), "{body}");
    // El primer plano sale con el codigo del comando.
    assert_eq!(run.wait().unwrap().code(), Some(3));
    let (status, body) = http(&socket, "GET", "/status");
    assert_eq!(status, 200);
    assert!(
        body.contains("\"outcome\":\"exit_code\",\"code\":3"),
        "{body}"
    );
    let _ = http(&socket, "DELETE", "/revoke");
}
