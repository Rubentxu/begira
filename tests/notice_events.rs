//! Integración BEG-003: aviso de fin de comando en sesión
//! interactiva (`/events` desde un cursor), contra un `serve --pty`
//! real. Matriz DoD: {silencioso, fallido, señal entre consulta y
//! suscripción} × {con marcas OSC 133, sin marcas}, más la entrega
//! exactamente-una-vez tras vencer/cancelar una espera.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn test_socket(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("begira-notice-{tag}-{}.sock", std::process::id()));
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

fn wait_events_contains(socket: &Path, needle: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let (status, body) = http(socket, "GET", "/events");
        assert_eq!(status, 200, "GET /events -> {status}: {body}");
        if body.contains(needle) {
            return body;
        }
        assert!(
            Instant::now() < deadline,
            "timeout esperando {needle:?} en /events; último: {body}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn spawn_serve_pty(socket: &Path, script: &str, extra: &[&str]) -> Child {
    let mut c = Command::new(bin());
    c.arg("serve")
        .arg("--socket")
        .arg(socket)
        .arg("--retain-secs")
        .arg("30")
        .arg("--pty")
        .arg("--cols")
        .arg("30")
        .arg("--rows")
        .arg("5")
        .args(extra)
        .arg("--")
        .arg("/bin/sh")
        .arg("-c")
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    c.spawn().unwrap()
}

fn cleanup(socket: &Path, serve: &mut Child) {
    let _ = http(socket, "DELETE", "/revoke");
    let _ = serve.wait();
}

/// Marca OSC 133 (FinalTerm) con terminador BEL, como la emitiría
/// una shell configurada; aquí la emite el guion, que es lo que el
/// producto observa pasivamente.
fn osc(payload: &str) -> String {
    format!("\u{1B}]133;{payload}\u{7}")
}

#[test]
fn marks_silent_and_failed_paired_certain() {
    let socket = test_socket("marks-pair");
    // Ciclo 1 silencioso con marcas: C…D;0 sin salida entre medias.
    // Ciclo 2 fallido con marcas: C, salida, D;3, y prompt (A).
    let script = format!(
        "printf '{}'; printf '{}'; printf '{}salida\\r\\n{}{}'; sleep 3",
        osc("C"),
        osc("D;0"),
        osc("C"),
        osc("D;3"),
        osc("A")
    );
    let mut serve = spawn_serve_pty(&socket, &script, &[]);
    wait_socket(&socket);
    let body = wait_events_contains(&socket, "\"code\":3");
    assert_eq!(
        body.matches("command_finished").count(),
        2,
        "dos ciclos, dos fines: {body}"
    );
    assert!(
        body.contains("\"seq\":1,\"kind\":\"command_started\""),
        "{body}"
    );
    assert!(
        body.contains(
            "\"seq\":2,\"kind\":\"command_finished\",\"command_id\":1,\"started_seq\":1,\
             \"certainty\":\"certain\",\"origin\":\"osc133_d\",\"code\":0"
        ),
        "silencioso con marcas: certeza y código de la marca: {body}"
    );
    assert!(
        body.contains(
            "\"seq\":4,\"kind\":\"command_finished\",\"command_id\":2,\"started_seq\":3,\
             \"certainty\":\"certain\",\"origin\":\"osc133_d\",\"code\":3"
        ),
        "fallido con marcas: comienzo y código enlazados: {body}"
    );
    assert!(
        !body.contains("\"indication\""),
        "con marcas OSC 133 no hay indicios: {body}"
    );
    assert_eq!(json_u64(&body, "next_cursor"), 4);
    // Subcomando cliente desde un cursor intermedio.
    let out = Command::new(bin())
        .arg("events")
        .arg("--socket")
        .arg(&socket)
        .arg("--since")
        .arg("2")
        .output()
        .unwrap();
    assert!(out.status.success(), "events CLI: {out:?}");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(text.contains("\"code\":3"), "{text}");
    assert!(!text.contains("\"code\":0"), "desde el cursor 2: {text}");
    cleanup(&socket, &mut serve);
}

#[test]
fn marks_slow_command_late_d_links_after_silence_window() {
    // BEG-046+BEG-086: C, salida inmediata, silencio más largo que
    // el umbral (300 ms) y D;7 tardío. El silencio anota un indicio
    // sin cierre del mismo comando y no roba el cierre: un solo fin
    // cierto, enlazado con el comienzo, sin duplicar al releer.
    let socket = test_socket("marks-slow");
    let script = format!(
        "printf '{}{}salida\\r\\n'; sleep 1.2; printf '{}'; sleep 3",
        osc("C"),
        "",
        osc("D;7")
    );
    let mut serve = spawn_serve_pty(&socket, &script, &["--silence-ms", "300"]);
    wait_socket(&socket);
    let body = wait_events_contains(&socket, "\"code\":7");
    assert_eq!(
        body.matches("command_finished").count(),
        1,
        "exactamente un cierre: {body}"
    );
    assert!(
        body.contains(
            "\"seq\":3,\"kind\":\"command_finished\",\"command_id\":1,\"started_seq\":1,\
             \"certainty\":\"certain\",\"origin\":\"osc133_d\",\"code\":7"
        ),
        "el D tardío enlaza con su C: {body}"
    );
    assert!(
        body.contains(
            "\"seq\":2,\"kind\":\"command_waiting\",\"command_id\":1,\"started_seq\":1,\
             \"certainty\":\"indication\",\"origin\":\"silence\",\"code\":null,\"silence_ms\":300"
        ),
        "el silencio anotó sin cerrar, mismo comando: {body}"
    );
    let cursor = json_u64(&body, "next_cursor");
    assert_eq!(cursor, 3, "{body}");
    let (status, again) = http(
        &socket,
        "GET",
        &format!("/events?since={cursor}&timeout_ms=150"),
    );
    assert_eq!(status, 200, "{again}");
    assert!(again.contains("\"events\":[]"), "sin duplicado: {again}");
    cleanup(&socket, &mut serve);
}

#[test]
fn beg086_prompt_and_silence_keep_d_attribution_pty() {
    // BEG-086 (DoD PTY, salida 7): prompt visible «$ » entre
    // comandos A y B, comando iniciado en C con espera prolongada
    // (300 ms) y cierre D;7 tardío. Ni el prompt ni el silencio
    // cambian qué comando terminó: el D conserva código 7 y el
    // started_seq del C correcto, con un solo fin cierto por
    // comando y sin duplicar al releer desde el cursor.
    let socket = test_socket("beg086-pty");
    let script = format!(
        "printf '$ '; printf '{}'; printf 'A\\r\\n'; printf '{}'; printf '{}'; \
         printf '$ '; printf '{}'; printf 'B\\r\\n'; sleep 0.9; printf '{}'; printf '{}'; sleep 3",
        osc("C"),
        osc("D;0"),
        osc("A"),
        osc("C"),
        osc("D;7"),
        osc("A")
    );
    let mut serve = spawn_serve_pty(&socket, &script, &["--silence-ms", "300"]);
    wait_socket(&socket);
    let body = wait_events_contains(&socket, "\"code\":7");
    assert_eq!(
        body.matches("command_finished").count(),
        2,
        "un fin cierto por comando: {body}"
    );
    assert!(
        body.contains(
            "\"seq\":5,\"kind\":\"command_finished\",\"command_id\":2,\"started_seq\":3,\
             \"certainty\":\"certain\",\"origin\":\"osc133_d\",\"code\":7"
        ),
        "el D tardío conserva código y secuencia del C correcto: {body}"
    );
    assert!(
        body.contains(
            "\"seq\":4,\"kind\":\"command_waiting\",\"command_id\":2,\"started_seq\":3,\
             \"certainty\":\"indication\",\"origin\":\"silence\",\"code\":null,\"silence_ms\":300"
        ),
        "la espera anotó sin cerrar, mismo comando: {body}"
    );
    assert!(
        body.contains(
            "\"seq\":2,\"kind\":\"command_finished\",\"command_id\":1,\"started_seq\":1,\
             \"certainty\":\"certain\",\"origin\":\"osc133_d\",\"code\":0"
        ),
        "el primer comando conserva su cierre pese al prompt intercalado: {body}"
    );
    assert_eq!(json_u64(&body, "next_cursor"), 5, "{body}");
    let (status, again) = http(&socket, "GET", "/events?since=5&timeout_ms=150");
    assert_eq!(status, 200, "{again}");
    assert!(
        again.contains("\"events\":[]"),
        "sin duplicado al releer: {again}"
    );
    cleanup(&socket, &mut serve);
}

#[test]
fn no_marks_failed_command_prompt_indicia_never_success() {
    let socket = test_socket("nomarks-failed");
    let script = "printf '$ '; printf 'fallo\\r\\n'; printf '$ '; sleep 3";
    let mut serve = spawn_serve_pty(&socket, script, &["--prompt-pattern", "$ "]);
    wait_socket(&socket);
    let body = wait_events_contains(&socket, "\"origin\":\"prompt_pattern\"");
    assert_eq!(body.matches("command_finished").count(), 1, "{body}");
    assert!(
        body.contains("\"certainty\":\"indication\""),
        "sin marcas es indicio: {body}"
    );
    assert!(
        body.contains("\"code\":null"),
        "el código del fallo no se conoce: {body}"
    );
    assert!(
        !body.contains("\"code\":0"),
        "el silencio no se presenta como éxito: {body}"
    );
    cleanup(&socket, &mut serve);
}

#[test]
fn no_marks_silent_command_prompt_again_indicia() {
    let socket = test_socket("nomarks-silent");
    let script = "printf '$ '; sleep 0.7; printf '$ '; sleep 3";
    let mut serve = spawn_serve_pty(&socket, script, &["--prompt-pattern", "$ "]);
    wait_socket(&socket);
    let body = wait_events_contains(&socket, "\"origin\":\"prompt_pattern\"");
    assert_eq!(body.matches("command_finished").count(), 1, "{body}");
    assert!(body.contains("\"code\":null"), "{body}");
    cleanup(&socket, &mut serve);
}

#[test]
fn no_marks_end_pattern_indicia() {
    let socket = test_socket("nomarks-pattern");
    let script = "printf '$ '; printf 'trabajo FIN\\r\\n'; sleep 3";
    let mut serve = spawn_serve_pty(&socket, script, &["--end-pattern", "FIN"]);
    wait_socket(&socket);
    let body = wait_events_contains(&socket, "\"origin\":\"pattern\"");
    assert!(body.contains("\"certainty\":\"indication\""), "{body}");
    assert!(body.contains("\"code\":null"), "{body}");
    cleanup(&socket, &mut serve);
}

#[test]
fn no_marks_silence_indicia_after_quiet() {
    let socket = test_socket("nomarks-silence");
    let script = "printf 'salida\\r\\n'; sleep 4";
    let mut serve = spawn_serve_pty(&socket, script, &["--silence-ms", "400"]);
    wait_socket(&socket);
    // Espera bloqueante: el indicio de silencio llega sin más salida.
    let (status, body) = http(&socket, "GET", "/events?since=0&timeout_ms=6000");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"origin\":\"silence\""), "{body}");
    assert!(body.contains("\"silence_ms\":400"), "{body}");
    assert!(body.contains("\"code\":null"), "{body}");
    cleanup(&socket, &mut serve);
}

#[test]
fn fast_signal_between_query_and_subscription_marks() {
    let socket = test_socket("between-marks");
    let script = format!(
        "printf '{}x\\r\\n'; sleep 0.9; printf '{}'; sleep 3",
        osc("C"),
        osc("D;7")
    );
    let mut serve = spawn_serve_pty(&socket, &script, &[]);
    wait_socket(&socket);
    // Consulta: fijar el cursor con el comienzo ya registrado.
    let body = wait_events_contains(&socket, "command_started");
    let cursor = json_u64(&body, "next_cursor");
    // La señal de fin llega sin suscriptor; el registro la retiene.
    std::thread::sleep(Duration::from_millis(1600));
    let (status, body) = http(
        &socket,
        "GET",
        &format!("/events?since={cursor}&timeout_ms=3000"),
    );
    assert_eq!(status, 200, "{body}");
    assert!(
        body.contains("\"certainty\":\"certain\",\"origin\":\"osc133_d\",\"code\":7"),
        "el evento rápido no se perdió: {body}"
    );
    cleanup(&socket, &mut serve);
}

#[test]
fn fast_signal_between_query_and_subscription_no_marks() {
    let socket = test_socket("between-nomarks");
    let script = "printf '$ '; printf 'x\\r\\n'; sleep 0.9; printf '$ '; sleep 3";
    let mut serve = spawn_serve_pty(&socket, script, &["--prompt-pattern", "$ "]);
    wait_socket(&socket);
    // Consulta en vacío: cursor 0, sin eventos todavía.
    let (status, body) = http(&socket, "GET", "/events?since=0");
    assert_eq!(status, 200, "{body}");
    assert_eq!(json_u64(&body, "next_cursor"), 0, "{body}");
    std::thread::sleep(Duration::from_millis(1600));
    let (status, body) = http(&socket, "GET", "/events?since=0&timeout_ms=3000");
    assert_eq!(status, 200, "{body}");
    assert!(
        body.contains("\"origin\":\"prompt_pattern\""),
        "el indicio entre consulta y suscripción se conserva: {body}"
    );
    cleanup(&socket, &mut serve);
}

#[test]
fn expired_wait_repeated_from_cursor_exactly_once() {
    let socket = test_socket("expired-once");
    let script = format!(
        "sleep 1; printf '{}'; printf '{}'; sleep 3",
        osc("C"),
        osc("D;5")
    );
    let mut serve = spawn_serve_pty(&socket, &script, &[]);
    wait_socket(&socket);
    // Primera espera: vence sin eventos y no consume nada.
    let (status, body) = http(&socket, "GET", "/events?since=0&timeout_ms=150");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"events\":[]"), "{body}");
    assert_eq!(json_u64(&body, "next_cursor"), 0, "{body}");
    // Repetida desde el mismo cursor: entrega el ciclo una vez,
    // por lotes (la espera devuelve lo disponible al despertar).
    let mut cursor = 0u64;
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        let (status, body) = http(
            &socket,
            "GET",
            &format!("/events?since={cursor}&timeout_ms=1000"),
        );
        assert_eq!(status, 200, "{body}");
        cursor = json_u64(&body, "next_cursor");
        if body.contains("\"code\":5") {
            break;
        }
        assert!(Instant::now() < deadline, "sin fin code 5; cursor={cursor}");
    }
    assert_eq!(cursor, 2, "comienzo y fin, ni uno más");
    // Avanzando el cursor: el aviso no se repite.
    let (status, body) = http(
        &socket,
        "GET",
        &format!("/events?since={cursor}&timeout_ms=150"),
    );
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"events\":[]"), "sin duplicado: {body}");
    assert_eq!(json_u64(&body, "next_cursor"), cursor, "{body}");
    // Cursor por delante de la cabeza: error declarado, no vacío mudo.
    let (status, body) = http(&socket, "GET", "/events?since=99");
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("\"error\":\"cursor_ahead\""), "{body}");
    assert!(body.contains("\"head\":2"), "{body}");
    cleanup(&socket, &mut serve);
}

#[test]
fn cancelled_wait_does_not_lose_event() {
    let socket = test_socket("cancelled-wait");
    let script = "printf '$ '; sleep 0.6; printf 'tarde\\r\\n$ '; sleep 3";
    let mut serve = spawn_serve_pty(&socket, script, &["--prompt-pattern", "$ "]);
    wait_socket(&socket);
    // Espera larga cancelada a mitad (el cliente desaparece).
    {
        let mut s = UnixStream::connect(&socket).unwrap();
        s.write_all(
            b"GET /events?since=0&timeout_ms=10000 HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
        .unwrap();
        drop(s);
    }
    // El indicio llega tras la cancelación y se entrega una vez.
    let (status, body) = http(&socket, "GET", "/events?since=0&timeout_ms=4000");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"origin\":\"prompt_pattern\""), "{body}");
    let cursor = json_u64(&body, "next_cursor");
    let (status, body) = http(
        &socket,
        "GET",
        &format!("/events?since={cursor}&timeout_ms=150"),
    );
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"events\":[]"), "sin duplicado: {body}");
    cleanup(&socket, &mut serve);
}

#[test]
fn events_without_pty_is_409() {
    let socket = test_socket("no-pty-events");
    let mut serve = Command::new(bin())
        .arg("serve")
        .arg("--socket")
        .arg(&socket)
        .arg("--retain-secs")
        .arg("30")
        .arg("--")
        .arg("sleep")
        .arg("2")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_socket(&socket);
    let (status, body) = http(&socket, "GET", "/events");
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("pty_not_enabled"), "{body}");
    cleanup(&socket, &mut serve);
}

#[test]
fn run_pty_passes_flags_and_retains_events_after_exit() {
    let socket = test_socket("run-flags");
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
        .arg("--prompt-pattern")
        .arg("$ ")
        .arg("--")
        .arg("/bin/sh")
        .arg("-c")
        .arg("printf '$ '; printf 'hola\\r\\n$ '; exit 0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // El primer plano sale con el código del proceso…
    assert_eq!(run.wait().unwrap().code(), Some(0));
    let (_, body) = http(&socket, "GET", "/status");
    assert!(
        body.contains("\"outcome\":\"success\",\"code\":0"),
        "salida del proceso (BEG-001): {body}"
    );
    // …y el aviso del comando queda retenido para consulta tardía.
    let body = wait_events_contains(&socket, "\"origin\":\"prompt_pattern\"");
    assert!(
        body.contains("\"certainty\":\"indication\""),
        "indicio ≠ salida del proceso: {body}"
    );
    let _ = http(&socket, "DELETE", "/revoke");
}
