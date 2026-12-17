//! Integración BEG-001: segundo cliente por socket Unix (el mismo
//! protocolo HTTP que usa `curl --unix-socket`), salida rápida consultada
//! tarde, desconexión a mitad de espera, revocación y concurrencia.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn test_socket(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("begira-it-{}-{tag}.sock", std::process::id()));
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

fn spawn_run(socket: &Path, cmd: &[&str]) -> Child {
    Command::new(bin())
        .arg("run")
        .arg("--socket")
        .arg(socket)
        .arg("--retain-secs")
        .arg("30")
        .arg("--")
        .args(cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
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

fn exit_code(child: &mut Child) -> i32 {
    child.wait().unwrap().code().unwrap_or(-1)
}

#[test]
fn fast_exit_consulted_after_finish_success() {
    let socket = test_socket("fast-ok");
    let mut run = spawn_run(&socket, &["/bin/true"]);
    assert_eq!(exit_code(&mut run), 0);
    // El comando ya terminó antes de consultar: el resultado se conserva.
    let (status, body) = http(&socket, "GET", "/status");
    assert_eq!(status, 200);
    assert_eq!(
        body,
        "{\"state\":\"finished\",\"outcome\":\"success\",\"code\":0}"
    );
    let (status, body) = http(&socket, "GET", "/wait");
    assert_eq!(status, 200);
    assert_eq!(
        body,
        "{\"state\":\"finished\",\"outcome\":\"success\",\"code\":0}"
    );
    // Limpiar: revocar expira la referencia.
    let (_, body) = http(&socket, "DELETE", "/revoke");
    assert_eq!(body, "{\"state\":\"revoked\"}");
    assert!(!socket.exists());
}

#[test]
fn nonzero_exit_code_is_distinct() {
    let socket = test_socket("exit3");
    let mut run = spawn_run(&socket, &["/bin/sh", "-c", "exit 3"]);
    assert_eq!(exit_code(&mut run), 3);
    let (_, body) = http(&socket, "GET", "/status");
    assert_eq!(
        body,
        "{\"state\":\"finished\",\"outcome\":\"exit_code\",\"code\":3}"
    );
    let _ = http(&socket, "DELETE", "/revoke");
}

#[test]
fn signal_termination_is_distinct() {
    let socket = test_socket("sigterm");
    let mut run = spawn_run(&socket, &["/bin/sh", "-c", "kill -TERM $$"]);
    // Primer plano: 128 + 15.
    assert_eq!(exit_code(&mut run), 143);
    let (_, body) = http(&socket, "GET", "/status");
    assert_eq!(
        body,
        "{\"state\":\"finished\",\"outcome\":\"signal\",\"signal\":15}"
    );
    let _ = http(&socket, "DELETE", "/revoke");
}

#[test]
fn client_disconnect_does_not_stop_command() {
    let socket = test_socket("disconnect");
    let mut run = spawn_run(&socket, &["sleep", "2"]);
    wait_socket(&socket);
    let (_, body) = http(&socket, "GET", "/status");
    assert_eq!(body, "{\"state\":\"running\"}");
    // Cliente que pide la espera y desaparece a mitad.
    {
        let mut s = UnixStream::connect(&socket).unwrap();
        s.write_all(b"GET /wait HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .unwrap();
        drop(s);
    }
    // El comando continúa y el primer plano recibe su resultado.
    assert_eq!(exit_code(&mut run), 0);
    let (_, body) = http(&socket, "GET", "/status");
    assert_eq!(
        body,
        "{\"state\":\"finished\",\"outcome\":\"success\",\"code\":0}"
    );
    let _ = http(&socket, "DELETE", "/revoke");
}

#[test]
fn revoke_expires_reference_command_continues() {
    let socket = test_socket("revoke");
    let mut run = spawn_run(&socket, &["sleep", "2"]);
    wait_socket(&socket);
    let (status, body) = http(&socket, "DELETE", "/revoke");
    assert_eq!(status, 200);
    assert_eq!(body, "{\"state\":\"revoked\"}");
    // La referencia caduca: ni ruta en disco ni clientes nuevos.
    assert!(!socket.exists(), "el socket debió desenlazarse al revocar");
    assert!(UnixStream::connect(&socket).is_err());
    // Pero el comando continúa: el primer plano (espera en curso) recibe 0.
    assert_eq!(exit_code(&mut run), 0);
}

#[test]
fn client_never_receives_argv_env_or_stdin() {
    let socket = test_socket("noleak");
    // El centinela viaja como argv ($0 de sh) y el otro en el entorno del hijo.
    let mut serve = spawn_serve(
        &socket,
        &["/bin/sh", "-c", "sleep 2", "ARGV_SENTINEL_7f3a"],
        &[("ENV_SENTINEL_9b1c", "secreto")],
    );
    wait_socket(&socket);
    let (_, status_body) = http(&socket, "GET", "/status");
    assert_eq!(status_body, "{\"state\":\"running\"}");
    for body in [&status_body] {
        assert!(!body.contains("ARGV_SENTINEL_7f3a"), "fuga argv: {body}");
        assert!(!body.contains("ENV_SENTINEL_9b1c"), "fuga env: {body}");
        assert!(!body.contains("secreto"), "fuga valor env: {body}");
        assert!(!body.contains("sleep"), "fuga comando: {body}");
    }
    // También con /wait con timeout (sigue en curso tras 100 ms).
    let (_, wait_body) = http(&socket, "GET", "/wait?timeout_ms=100");
    assert_eq!(wait_body, "{\"state\":\"running\"}");
    assert!(!wait_body.contains("SENTINEL"));
    let _ = http(&socket, "DELETE", "/revoke");
    let _ = serve.wait();
    let _ = std::fs::remove_file(&socket);
}

#[test]
fn two_concurrent_waiters_same_outcome() {
    let socket = test_socket("concurrent");
    let mut serve = spawn_serve(&socket, &["sleep", "1"], &[]);
    wait_socket(&socket);
    let mut handles = Vec::new();
    for _ in 0..2 {
        let s = socket.clone();
        handles.push(std::thread::spawn(move || http(&s, "GET", "/wait")));
    }
    for h in handles {
        let (status, body) = h.join().unwrap();
        assert_eq!(status, 200);
        assert_eq!(
            body,
            "{\"state\":\"finished\",\"outcome\":\"success\",\"code\":0}"
        );
    }
    let _ = http(&socket, "DELETE", "/revoke");
    let _ = serve.wait();
}

#[test]
fn two_independent_sessions_do_not_interfere() {
    let sock_a = test_socket("indep-a");
    let sock_b = test_socket("indep-b");
    let mut run_a = spawn_run(&sock_a, &["/bin/sh", "-c", "exit 5"]);
    let mut run_b = spawn_run(&sock_b, &["/bin/true"]);
    assert_eq!(exit_code(&mut run_a), 5);
    assert_eq!(exit_code(&mut run_b), 0);
    let (_, a) = http(&sock_a, "GET", "/status");
    let (_, b) = http(&sock_b, "GET", "/status");
    assert_eq!(
        a,
        "{\"state\":\"finished\",\"outcome\":\"exit_code\",\"code\":5}"
    );
    assert_eq!(
        b,
        "{\"state\":\"finished\",\"outcome\":\"success\",\"code\":0}"
    );
    let _ = http(&sock_a, "DELETE", "/revoke");
    let _ = http(&sock_b, "DELETE", "/revoke");
}
