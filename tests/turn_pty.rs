//! Integración BEG-022: turno de escritura único y revocable contra
//! un `serve --pty` real cuya shell lee líneas de la PTY, anuncia
//! cada una con `ORDEN:` y la ejecuta con `eval` (así la pantalla es
//! la verificación independiente de lo enviado: el eco está
//! desactivado al nacer la esclava).
//!
//! Escenarios DoD: dos agentes en conflicto, vencimiento, respuesta
//! perdida reconciliada sin reenvío, revocación entre dos acciones,
//! y programa en primer plano cambiado sin envío de teclas.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn test_socket(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("begira-turn-{tag}-{}.sock", std::process::id()));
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

fn json_string(body: &str, key: &str) -> String {
    let needle = format!("\"{key}\":\"");
    let start = body
        .find(&needle)
        .unwrap_or_else(|| panic!("sin {key} en {body}"))
        + needle.len();
    let rest = &body[start..];
    let end = rest.find('"').unwrap_or_else(|| panic!("sin cierre en {body}"));
    rest[..end].to_string()
}

fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        let safe = b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'_' | b'-');
        if safe {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

const SCRIPT: &str =
    "while IFS= read -r line; do printf 'ORDEN:%s\\n' \"$line\"; eval \"$line\"; done";

fn spawn_serve_pty(socket: &Path) -> Child {
    Command::new(bin())
        .arg("serve")
        .arg("--socket")
        .arg(socket)
        .arg("--retain-secs")
        .arg("30")
        .arg("--pty")
        .arg("--cols")
        .arg("100")
        .arg("--rows")
        .arg("20")
        .arg("--")
        .arg("/bin/sh")
        .arg("-c")
        .arg(SCRIPT)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

fn spawn_serve_plain(socket: &Path) -> Child {
    Command::new(bin())
        .arg("serve")
        .arg("--socket")
        .arg(socket)
        .arg("--retain-secs")
        .arg("30")
        .arg("--")
        .arg("sleep")
        .arg("3")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

fn screen_body(socket: &Path) -> String {
    let (status, body) = http(socket, "GET", "/screen");
    assert_eq!(status, 200, "GET /screen -> {status}: {body}");
    body
}

fn screen_gen(socket: &Path) -> u64 {
    json_u64(&screen_body(socket), "gen")
}

fn wait_screen_contains(socket: &Path, needle: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let body = screen_body(socket);
        if body.contains(needle) {
            return body;
        }
        assert!(
            Instant::now() < deadline,
            "timeout esperando {needle:?}; ultima pantalla: {body}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn grant(socket: &Path, holder: &str, ttl_ms: Option<u64>) -> (u16, String) {
    let rev = screen_gen(socket);
    let ttl = ttl_ms
        .map(|t| format!("&ttl_ms={t}"))
        .unwrap_or_default();
    http(
        socket,
        "POST",
        &format!("/turn/grant?holder={holder}&action=demo&rev={rev}{ttl}"),
    )
}

fn grant_ok(socket: &Path, holder: &str) -> (u64, String, String) {
    let (status, body) = grant(socket, holder, None);
    assert_eq!(status, 200, "grant -> {status}: {body}");
    assert_eq!(json_string(&body, "state"), "granted", "{body}");
    (
        json_u64(&body, "generation"),
        json_string(&body, "token"),
        json_string(&body, "destination"),
    )
}

#[allow(clippy::too_many_arguments)]
fn effect(
    socket: &Path,
    token: &str,
    generation: u64,
    destination: &str,
    action: &str,
    rev: u64,
    seq: u64,
    data: &str,
) -> (u16, String) {
    http(
        socket,
        "POST",
        &format!(
            "/turn/effect?token={token}&generation={generation}&destination={}&action={action}&rev={rev}&seq={seq}&data={}",
            percent_encode(destination),
            percent_encode(data)
        ),
    )
}

fn reconcile(socket: &Path, token: &str, generation: u64, seq: u64, verdict: &str) -> (u16, String) {
    http(
        socket,
        "POST",
        &format!("/turn/reconcile?token={token}&generation={generation}&seq={seq}&verdict={verdict}"),
    )
}

fn cleanup(socket: &Path, serve: &mut Child) {
    let _ = http(socket, "DELETE", "/revoke");
    let _ = serve.wait();
}

#[test]
fn dos_agentes_conflicto_y_devolucion() {
    let socket = test_socket("dos-agentes");
    let mut serve = spawn_serve_pty(&socket);
    wait_socket(&socket);
    // La shell sale sin salida: la generación inicial es estable.
    std::thread::sleep(Duration::from_millis(200));
    let (gen, token, dest) = grant_ok(&socket, "agente-a");

    // Segundo escritor: conflicto explícito, sin cola silenciosa.
    let (status, body) = grant(&socket, "agente-b", None);
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("\"error\":\"turn_held\""), "{body}");
    assert!(body.contains("agente-a"), "conflicto nombra al titular: {body}");

    // Acción distinta de la prevista y revisión falsa: nada se envía.
    let rev = screen_gen(&socket);
    let (status, body) = effect(&socket, &token, gen, &dest, "otra-accion", rev, 1, "echo MALO\n");
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("action_mismatch"), "{body}");
    let (status, body) = effect(&socket, &token, gen, &dest, "demo", rev + 7, 1, "echo MALO\n");
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("stale_revision"), "{body}");
    // Token ajeno: denegado.
    let (status, body) = effect(
        &socket,
        "ffffffffffffffffffffffffffffffff",
        gen,
        &dest,
        "demo",
        rev,
        1,
        "echo MALO\n",
    );
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("turn_denied"), "{body}");
    std::thread::sleep(Duration::from_millis(250));
    let body = screen_body(&socket);
    assert!(!body.contains("MALO"), "nada indebido llego a la PTY: {body}");

    // Efecto correcto: queda incierto hasta reconciliar observando.
    let rev = screen_gen(&socket);
    let (status, body) = effect(&socket, &token, gen, &dest, "demo", rev, 1, "echo UNO\n");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"effect\":\"written\""), "{body}");
    assert!(body.contains("\"state\":\"uncertain\""), "{body}");
    let body = wait_screen_contains(&socket, "ORDEN:echo UNO");
    assert!(body.contains("\"UNO\""), "la shell ejecuto la orden: {body}");
    let (status, body) = reconcile(&socket, &token, gen, 1, "applied");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"state\":\"active\""), "{body}");
    assert_eq!(json_u64(&body, "next_seq"), 2, "{body}");

    // Repetir la secuencia ya reconciliada sería reenvío a ciegas.
    let rev = screen_gen(&socket);
    let (status, body) = effect(&socket, &token, gen, &dest, "demo", rev, 1, "echo UNO\n");
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("stale_seq"), "{body}");

    // CLI: status del turno muestra destino sin token.
    let out = Command::new(bin())
        .arg("turn")
        .arg("--socket")
        .arg(&socket)
        .arg("status")
        .output()
        .unwrap();
    assert!(out.status.success(), "turn status CLI: {}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(text.contains("\"state\":\"active\""), "{text}");
    assert!(text.contains(&dest), "status nombra el destino: {text}");
    assert!(!text.contains(&token), "status nunca expone el token: {text}");

    // Devolver el turno: lo ya enviado quedo; el resto muere.
    let (status, body) = http(
        &socket,
        "POST",
        &format!("/turn/return?token={token}&generation={gen}"),
    );
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"state\":\"returned\""), "{body}");
    let rev = screen_gen(&socket);
    let (status, body) = effect(&socket, &token, gen, &dest, "demo", rev, 2, "echo DOS\n");
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("turn_returned"), "{body}");
    std::thread::sleep(Duration::from_millis(250));
    let body = screen_body(&socket);
    assert_eq!(body.matches("ORDEN:echo UNO").count(), 1, "UNO una sola vez: {body}");
    assert!(!body.contains("ORDEN:echo DOS"), "DOS nunca llego: {body}");
    cleanup(&socket, &mut serve);
}

#[test]
fn vencimiento_devuelve_el_turno() {
    let socket = test_socket("vencimiento");
    let mut serve = spawn_serve_pty(&socket);
    wait_socket(&socket);
    std::thread::sleep(Duration::from_millis(200));
    let (status, body) = grant(&socket, "agente-a", Some(400));
    assert_eq!(status, 200, "{body}");
    let gen = json_u64(&body, "generation");
    let token = json_string(&body, "token");
    let dest = json_string(&body, "destination");

    std::thread::sleep(Duration::from_millis(700));
    let (status, body) = http(&socket, "GET", "/turn");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"state\":\"none\""), "{body}");
    assert!(body.contains("expired"), "la tumba dice expired: {body}");

    let rev = screen_gen(&socket);
    let (status, body) = effect(&socket, &token, gen, &dest, "demo", rev, 1, "echo TARDE\n");
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("turn_expired"), "{body}");
    std::thread::sleep(Duration::from_millis(250));
    let body = screen_body(&socket);
    assert!(!body.contains("TARDE"), "el efecto vencido no se envio: {body}");

    // Vencido el anterior, otro agente puede tomar un turno nuevo.
    let (gen2, token2, dest2) = grant_ok(&socket, "agente-b");
    assert!(gen2 > gen, "generacion nueva tras vencimiento");
    assert_ne!(token2, token);
    assert_eq!(dest2, dest, "el destino es la sesion");
    let (status, body) = http(
        &socket,
        "POST",
        &format!("/turn/return?token={token2}&generation={gen2}"),
    );
    assert_eq!(status, 200, "{body}");
    cleanup(&socket, &mut serve);
}

#[test]
fn respuesta_perdida_se_reconcilia_sin_reenvio() {
    let socket = test_socket("perdida");
    let mut serve = spawn_serve_pty(&socket);
    wait_socket(&socket);
    std::thread::sleep(Duration::from_millis(200));
    let (gen, token, dest) = grant_ok(&socket, "agente-a");

    // Efecto cuya respuesta se pierde: se escribe la peticion y se
    // cierra sin leer nada (el supervisor escribe las teclas y la
    // respuesta muere en el socket).
    let rev = screen_gen(&socket);
    let target = format!(
        "/turn/effect?token={token}&generation={gen}&destination={}&action=demo&rev={rev}&seq=1&data={}",
        percent_encode(&dest),
        percent_encode("echo PERDIDA\n")
    );
    {
        let mut s = UnixStream::connect(&socket).unwrap();
        s.write_all(
            format!("POST {target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
        // Sin leer: la respuesta se pierde deliberadamente.
    }
    let body = wait_screen_contains(&socket, "ORDEN:echo PERDIDA");
    assert_eq!(body.matches("ORDEN:echo PERDIDA").count(), 1, "{body}");

    // Repetir la misma peticion es una consulta del incierto, no un
    // reenvio: la pantalla no debe duplicar la orden.
    let (status, body) = effect(&socket, &token, gen, &dest, "demo", rev, 1, "echo PERDIDA\n");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"effect\":\"uncertain\""), "consulta sin reenvio: {body}");
    std::thread::sleep(Duration::from_millis(250));
    let body = screen_body(&socket);
    assert_eq!(body.matches("ORDEN:echo PERDIDA").count(), 1, "sin reenvio: {body}");

    // Un efecto nuevo con el incierto pendiente se rechaza hasta
    // reconciliar observando la pantalla.
    let rev2 = screen_gen(&socket);
    let (status, body) = effect(&socket, &token, gen, &dest, "demo", rev2, 2, "echo COLADA\n");
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("uncertain_pending"), "{body}");

    // Reconciliado (observado en pantalla), el turno sigue.
    let (status, body) = reconcile(&socket, &token, gen, 1, "applied");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"state\":\"active\""), "{body}");
    let rev3 = screen_gen(&socket);
    let (status, body) = effect(&socket, &token, gen, &dest, "demo", rev3, 2, "echo SEGUNDA\n");
    assert_eq!(status, 200, "{body}");
    let _ = wait_screen_contains(&socket, "ORDEN:echo SEGUNDA");
    let (status, body) = reconcile(&socket, &token, gen, 2, "applied");
    assert_eq!(status, 200, "{body}");
    let body = screen_body(&socket);
    assert_eq!(body.matches("ORDEN:echo PERDIDA").count(), 1, "{body}");
    assert_eq!(body.matches("ORDEN:echo SEGUNDA").count(), 1, "{body}");
    assert!(!body.contains("COLADA"), "nunca se envio: {body}");

    // Evidencia (BEG-005): los hechos de control del turno estan,
    // pero ni las teclas ni el token aparecen jamas.
    let (status, mark) = http(&socket, "POST", "/mark");
    assert_eq!(status, 200, "{mark}");
    assert!(mark.contains("turn_granted"), "{mark}");
    assert!(mark.contains("turn_effect_uncertain"), "{mark}");
    assert!(mark.contains("turn_effect_reconciled"), "{mark}");
    assert!(!mark.contains("PERDIDA"), "las teclas no son evidencia: {mark}");
    assert!(!mark.contains("SEGUNDA"), "{mark}");
    assert!(!mark.contains(&token), "el token no es evidencia: {mark}");
    cleanup(&socket, &mut serve);
}

#[test]
fn revocacion_entre_dos_acciones() {
    let socket = test_socket("revocacion");
    let mut serve = spawn_serve_pty(&socket);
    wait_socket(&socket);
    std::thread::sleep(Duration::from_millis(200));
    let (gen, token, dest) = grant_ok(&socket, "agente-a");

    // Primera accion: enviada y reconciliada, termina tal cual.
    let rev = screen_gen(&socket);
    let (status, body) = effect(&socket, &token, gen, &dest, "demo", rev, 1, "echo PRIMERA\n");
    assert_eq!(status, 200, "{body}");
    let _ = wait_screen_contains(&socket, "ORDEN:echo PRIMERA");
    let (status, body) = reconcile(&socket, &token, gen, 1, "applied");
    assert_eq!(status, 200, "{body}");

    // La persona interviene y revoca: lo no enviado muere con el turno.
    let (status, body) = http(&socket, "POST", &format!("/turn/revoke?generation={gen}"));
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"state\":\"revoked\""), "{body}");

    let rev = screen_gen(&socket);
    let (status, body) = effect(&socket, &token, gen, &dest, "demo", rev, 2, "echo SEGUNDA-NO\n");
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("turn_revoked"), "{body}");
    std::thread::sleep(Duration::from_millis(300));
    let body = screen_body(&socket);
    assert_eq!(body.matches("ORDEN:echo PRIMERA").count(), 1, "lo enviado termino: {body}");
    assert!(!body.contains("SEGUNDA-NO"), "lo pendiente no se envio: {body}");

    // Revocar de nuevo es idempotente; un turno nuevo ya puede nacer.
    let (status, body) = http(&socket, "POST", &format!("/turn/revoke?generation={gen}"));
    assert_eq!(status, 200, "{body}");
    let (gen2, token2, _) = grant_ok(&socket, "agente-b");
    assert!(gen2 > gen);
    let (status, body) = http(
        &socket,
        "POST",
        &format!("/turn/return?token={token2}&generation={gen2}"),
    );
    assert_eq!(status, 200, "{body}");
    cleanup(&socket, &mut serve);
}

#[test]
fn primer_plano_cambiado_sin_envio() {
    if Command::new("python3").arg("--version").output().is_err() {
        eprintln!("sin python3: escenario de primer plano omitido");
        return;
    }
    let socket = test_socket("fg-cambiado");
    let mut serve = spawn_serve_pty(&socket);
    wait_socket(&socket);
    std::thread::sleep(Duration::from_millis(200));
    let (gen, token, dest) = grant_ok(&socket, "agente-a");

    // Un programa auxiliar real toma el primer plano de la PTY
    // (tcsetpgrp sobre /dev/tty, ignorando SIGTTOU) y anuncia
    // HELPER-FG ya como grupo en primer plano.
    let helper_line = "python3 -c \"import os,time,signal; \
        signal.signal(signal.SIGTTOU, signal.SIG_IGN); \
        os.setpgid(0,0); fd=os.open('/dev/tty', os.O_RDWR); \
        os.tcsetpgrp(fd, os.getpgrp()); \
        print('HELPER-FG', flush=True); time.sleep(3)\" &\n";
    let rev = screen_gen(&socket);
    let (status, body) = effect(&socket, &token, gen, &dest, "demo", rev, 1, helper_line);
    assert_eq!(status, 200, "{body}");
    // BEG-065: se espera la línea exacta que el ayudante imprime ya
    // como primer plano (tras `tcsetpgrp`), no cualquier aparición
    // de «HELPER-FG»: el eco de la propia línea de entrada también
    // lo contiene, y sin el retraso del antiguo sondeo de
    // aceptación esa coincidencia ganaba la carrera al ayudante.
    let body = {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let body = screen_body(&socket);
            if body.contains("\"HELPER-FG\",") || body.contains("\"HELPER-FG\"]") {
                break body;
            }
            assert!(
                Instant::now() < deadline,
                "timeout esperando la línea HELPER-FG; ultima pantalla: {body}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    assert!(body.contains("ORDEN:python3"), "{body}");

    // Reconciliar el primer efecto es posible (no es un efecto).
    let (status, body) = reconcile(&socket, &token, gen, 1, "applied");
    assert_eq!(status, 200, "{body}");

    // Con todo lo demás en regla (token, generación, destino,
    // acción, revisión fresca, secuencia), solo el primer plano ya
    // no es el previsto al conceder: no se envia nada y el turno muere.
    let rev = screen_gen(&socket);
    let (status, body) = effect(&socket, &token, gen, &dest, "demo", rev, 2, "echo NOENVIADO\n");
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("\"error\":\"foreground_changed\""), "{body}");
    assert!(body.contains("expected_fg_pgrp"), "{body}");
    std::thread::sleep(Duration::from_millis(300));
    let body = screen_body(&socket);
    assert!(!body.contains("NOENVIADO"), "sin envio tras cambiar el primer plano: {body}");

    let (status, body) = http(&socket, "GET", "/turn");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"state\":\"none\""), "{body}");
    assert!(body.contains("foreground_changed"), "{body}");

    // Sobre el nuevo primer plano si cabe conceder un turno nuevo.
    let (gen2, token2, _) = grant_ok(&socket, "agente-b");
    assert!(gen2 > gen);
    let (status, body) = http(
        &socket,
        "POST",
        &format!("/turn/return?token={token2}&generation={gen2}"),
    );
    assert_eq!(status, 200, "{body}");
    cleanup(&socket, &mut serve);
}

#[test]
fn turn_sin_pty_es_409() {
    let socket = test_socket("sin-pty");
    let mut serve = spawn_serve_plain(&socket);
    wait_socket(&socket);
    let (status, body) = http(&socket, "GET", "/turn");
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("pty_not_enabled"), "{body}");
    let (status, body) = http(
        &socket,
        "POST",
        "/turn/grant?holder=agente-a&action=demo&rev=0",
    );
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("pty_not_enabled"), "{body}");
    // El CLI refleja el conflicto con salida 1 y el error declarado.
    let out = Command::new(bin())
        .arg("turn")
        .arg("--socket")
        .arg(&socket)
        .arg("grant")
        .arg("--holder")
        .arg("agente-a")
        .arg("--action")
        .arg("demo")
        .arg("--rev")
        .arg("0")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(text.contains("pty_not_enabled"), "{text}");
    cleanup(&socket, &mut serve);
}
