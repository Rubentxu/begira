//! Integración BEG-028: `GET /process` identifica la instancia del
//! hijo por (pid, arranque, ámbito), declara su salida sin
//! seguir un PID reutilizado y muestra la presión PSI del grupo
//! degradando sin permisos o sin PSI — sin filtrar jamás argv ni
//! entorno. La reutilización simulada determinista vive en los
//! unitarios de `src/process.rs`; aquí se ejerce el cable real
//! contra procesos `serve`/`begira` de verdad.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn test_socket(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("begira-pit-{}-{tag}.sock", std::process::id()));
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

fn cleanup(socket: &Path, serve: &mut Child) {
    let _ = http(socket, "DELETE", "/revoke");
    let _ = serve.wait();
    let _ = std::fs::remove_file(socket);
}

fn extract_u64(body: &str, key: &str) -> Option<u64> {
    let start = body.find(key)? + key.len();
    let rest = &body[start..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse::<u64>().ok()
}

#[test]
fn proceso_vivo_identificado_sin_filtraciones() {
    let socket = test_socket("alive");
    let mut serve = spawn_serve(
        &socket,
        &["/bin/sh", "-c", "sleep 5", "ARGV_SENTINEL_PROC7f3a"],
        &[("ENV_SENTINEL_PROC9b1c", "secreto")],
    );
    wait_socket(&socket);
    let (status, body) = http(&socket, "GET", "/process");
    assert_eq!(status, 200, "body={body}");
    // Estado básico siempre presente (AC#3) + instancia viva.
    assert!(body.contains("\"state\":\"running\""), "body={body}");
    assert!(body.contains("\"instance\":\"alive\""), "body={body}");
    assert!(body.contains("\"detail\":\"same_instance\""), "body={body}");
    assert!(body.contains("\"pid_reused\":false"), "body={body}");
    let pid = extract_u64(&body, "\"pid\":").expect("pid en la salida");
    assert!(pid > 0, "body={body}");
    let start = extract_u64(&body, "\"start_ticks\":").expect("arranque capturado");
    assert!(start > 0, "body={body}");
    // BEG-120: generación (= arranque de la incarnación) y
    // atributos del hijo consentido resueltos en la captura,
    // por el cable real.
    assert_eq!(
        extract_u64(&body, "\"generation\":"),
        Some(start),
        "la generación es el arranque capturado: body={body}"
    );
    assert!(extract_u64(&body, "\"uid\":").is_some(), "uid propio: body={body}");
    assert!(body.contains("\"cwd\":\""), "cwd capturado: body={body}");
    assert!(body.contains("\"exe\":\""), "exe capturado: body={body}");
    // Ámbito propio declarado (cgroup v2) o degradado con motivo:
    // en ambos casos la presión se declara, nunca se inventa.
    assert!(body.contains("\"available\":"), "body={body}");
    assert!(
        body.contains("\"attribution\":\"group_pressure_not_attributed_to_command\""),
        "body={body}"
    );
    if body.contains("\"available\":true") {
        assert!(body.contains("\"origin\":\"cgroup_v2:"), "body={body}");
        assert!(body.contains("\"cpu\""), "body={body}");
        assert!(body.contains("\"memory\""), "body={body}");
        assert!(body.contains("\"io\""), "body={body}");
    } else {
        assert!(body.contains("\"reason\":\""), "body={body}");
    }
    // El hijo es nuestro, pero ni su argv ni su entorno cruzan.
    assert!(
        !body.contains("ARGV_SENTINEL_PROC7f3a"),
        "fuga argv: {body}"
    );
    assert!(!body.contains("ENV_SENTINEL_PROC9b1c"), "fuga env: {body}");
    assert!(!body.contains("secreto"), "fuga valor env: {body}");
    assert!(!body.contains("sleep"), "fuga comando: {body}");
    cleanup(&socket, &mut serve);
}

#[test]
fn proceso_terminado_declarado_sin_seguir_el_pid() {
    let socket = test_socket("finished");
    let mut serve = spawn_serve(&socket, &["/bin/true"], &[]);
    wait_socket(&socket);
    // Esperar a que el supervisor declare el fin (reapado).
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let (_, body) = http(&socket, "GET", "/status");
        if body.contains("\"state\":\"finished\"") {
            break;
        }
        assert!(Instant::now() < deadline, "status no llegó a finished");
        std::thread::sleep(Duration::from_millis(25));
    }
    let (status, body) = http(&socket, "GET", "/process");
    assert_eq!(status, 200, "body={body}");
    assert!(body.contains("\"state\":\"finished\""), "body={body}");
    assert!(body.contains("\"outcome\":\"success\""), "body={body}");
    // La instancia ya no existe en /proc: terminada, jamás
    // «alive» siguiendo a un ocupante nuevo del mismo pid.
    assert!(
        body.contains("\"instance\":\"finished\"") || body.contains("\"instance\":\"replaced\""),
        "body={body}"
    );
    assert!(body.contains("\"available\":"), "body={body}");
    cleanup(&socket, &mut serve);
}

#[test]
fn dos_sesiones_aisladas_no_se_confunden() {
    let sock_a = test_socket("indep-a");
    let sock_b = test_socket("indep-b");
    let mut serve_a = spawn_serve(&sock_a, &["sleep", "5"], &[]);
    let mut serve_b = spawn_serve(&sock_b, &["sleep", "5"], &[]);
    wait_socket(&sock_a);
    wait_socket(&sock_b);
    let (_, body_a) = http(&sock_a, "GET", "/process");
    let (_, body_b) = http(&sock_b, "GET", "/process");
    assert!(body_a.contains("\"instance\":\"alive\""), "a={body_a}");
    assert!(body_b.contains("\"instance\":\"alive\""), "b={body_b}");
    let pid_a = extract_u64(&body_a, "\"pid\":").expect("pid A");
    let pid_b = extract_u64(&body_b, "\"pid\":").expect("pid B");
    assert_ne!(pid_a, pid_b, "a={body_a} b={body_b}");
    let start_a = extract_u64(&body_a, "\"start_ticks\":").expect("arranque A");
    let start_b = extract_u64(&body_b, "\"start_ticks\":").expect("arranque B");
    // Instancias distintas: par (pid, arranque) diferente.
    assert!(
        (pid_a, start_a) != (pid_b, start_b),
        "a={body_a} b={body_b}"
    );
    // Cada socket responde solo de su sesión: repetir A tras B
    // sigue identificando la misma instancia A.
    let (_, body_a2) = http(&sock_a, "GET", "/process");
    assert_eq!(extract_u64(&body_a2, "\"pid\":"), Some(pid_a));
    assert_eq!(extract_u64(&body_a2, "\"start_ticks\":"), Some(start_a));
    cleanup(&sock_a, &mut serve_a);
    cleanup(&sock_b, &mut serve_b);
}

#[test]
fn cli_process_y_metodo_incorrecto() {
    let socket = test_socket("cli");
    let mut serve = spawn_serve(&socket, &["sleep", "5"], &[]);
    wait_socket(&socket);
    let out = Command::new(bin())
        .arg("process")
        .arg("--socket")
        .arg(&socket)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "stderr={:?}", out.stderr);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(text.contains("\"instance\":\"alive\""), "body={text}");
    // Solo lectura: POST no es método permitido en /process.
    let (status, _) = http(&socket, "POST", "/process");
    assert_eq!(status, 405);
    cleanup(&socket, &mut serve);
}

#[test]
fn proceso_en_pty_tambien_observado() {
    let socket = test_socket("pty");
    let mut serve = Command::new(bin())
        .arg("serve")
        .arg("--socket")
        .arg(&socket)
        .arg("--retain-secs")
        .arg("30")
        .arg("--pty")
        .arg("--cols")
        .arg("80")
        .arg("--rows")
        .arg("24")
        .arg("--")
        .args(["/bin/sh", "-c", "sleep 5"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_socket(&socket);
    let (_, body) = http(&socket, "GET", "/process");
    assert!(body.contains("\"instance\":\"alive\""), "body={body}");
    assert!(body.contains("\"state\":\"running\""), "body={body}");
    cleanup(&socket, &mut serve);
}
