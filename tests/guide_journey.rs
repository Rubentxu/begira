//! Integración BEG-004: guía local de un paso cada vez contra un
//! `serve --pty` real. Recorrido DoD «localizar el proyecto»:
//! carpeta correcta, `Cargo.toml` ausente (salida engañosa que no
//! hace avanzar), comando aún pendiente, acción equivalente que sí
//! acredita, y continuidad con el cliente/agente desconectado (el
//! estado vive en el supervisor, no en quien conecta).
//!
//! El guion hijo simula a la persona en su terminal: emite marcas
//! OSC 133 como una shell configurada y ejecuta de verdad `pwd`,
//! `ls` y `cargo --version` en directorios temporales, esperando
//! banderas entre etapas para que la prueba pueda observar cada
//! veredicto en su momento. Begira nunca le escribe nada: la guía
//! solo observa pantalla (BEG-002) y avisos (BEG-003).

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn test_socket(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("begira-guide-{tag}-{}.sock", std::process::id()));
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

/// Consulta la guía hasta que la vista contiene `needle`. Cada
/// consulta evalúa como máximo un paso (contrato de la máquina).
fn wait_guide_contains(socket: &Path, needle: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        let (status, body) = http(socket, "GET", "/guide");
        assert_eq!(status, 200, "GET /guide -> {status}: {body}");
        if body.contains(needle) {
            return body;
        }
        assert!(
            Instant::now() < deadline,
            "timeout esperando {needle:?} en /guide; último: {body}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn advances(body: &str) -> usize {
    body.matches("advanced_condition_met").count()
}

/// Secuencia del último aviso consumido por la guía, para comprobar
/// que repetir GET sin eventos no mueve el cursor (AC#3).
fn last_notice_seq(body: &str) -> u64 {
    let needle = "\"seq\":";
    let start = body
        .rfind(needle)
        .unwrap_or_else(|| panic!("sin seq en {body}"))
        + needle.len();
    let rest = &body[start..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().unwrap()
}

fn touch_flag(flags: &Path, n: u32) {
    std::fs::write(flags.join(n.to_string()), b"").unwrap();
}

/// Directorio temporal propio del test: raíz, proyecto (con
/// `Cargo.toml`) y carpeta vacía, más el buzón de banderas.
fn make_dirs(tag: &str) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("begira-guide-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let proj = base.join("proyecto");
    let empty = base.join("vacia");
    let flags = base.join("banderas");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&empty).unwrap();
    std::fs::create_dir_all(&flags).unwrap();
    std::fs::write(proj.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
    let proj = std::fs::canonicalize(&proj).unwrap();
    let empty = std::fs::canonicalize(&empty).unwrap();
    (base, proj, empty, flags)
}

fn cleanup(socket: &Path, serve: &mut Child, flags: &Path, base: &Path) {
    for n in 1..=9 {
        let _ = std::fs::write(flags.join(n.to_string()), b"");
    }
    let _ = http(socket, "DELETE", "/revoke");
    for _ in 0..60 {
        match serve.try_wait() {
            Ok(Some(_)) => break,
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    let _ = serve.kill();
    let _ = serve.wait();
    let _ = std::fs::remove_file(socket);
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn locate_project_journey_with_disconnected_agent() {
    let socket = test_socket("journey");
    let (base, proj, empty, flags) = make_dirs("journey");
    let proj_s = proj.to_string_lossy().into_owned();
    let empty_s = empty.to_string_lossy().into_owned();
    // Etapas del «usuario» tras cada bandera. 1: pwd en la vacía.
    // 2: ciclo cierto abierto sin salida (pendiente). 3: pwd en el
    // proyecto. 4: ls del manifiesto en la vacía (error engañoso).
    // 5: `ls` a secas en el proyecto (acción equivalente). 6: cargo.
    // 7: pwd/ls/cargo de nuevo durante la pausa de la segunda guía.
    // 8 y 9: ls y cargo tras reanudar (evidencia posterior a cada
    // orden de la segunda guía, BEG-048).
    let script = r#"
F=$GUIDE_FLAGS
waitf(){ n=0; while [ ! -f "$F/$1" ] && [ $n -lt 600 ]; do sleep 0.05; n=$((n+1)); done; }
cmark(){ printf '\033]133;C\007'; }
dmark(){ printf '\033]133;D;%s\007' "$1"; }
waitf 1; cd "$EMPTY_DIR"; cmark; pwd; dmark 0
waitf 2; cmark; sleep 3; dmark 0
waitf 3; cd "$PROJ_DIR"; cmark; pwd; dmark 0
waitf 4; cd "$EMPTY_DIR"; cmark; ls Cargo.toml; dmark 2
waitf 5; cd "$PROJ_DIR"; cmark; ls; dmark 0
waitf 6; cmark; cargo --version; dmark 0
waitf 7; cd "$PROJ_DIR"; cmark; pwd; dmark 0; cmark; ls; dmark 0; cmark; cargo --version; dmark 0
waitf 8; cmark; ls; dmark 0
waitf 9; cmark; cargo --version; dmark 0
"#;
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
        .arg("--silence-ms")
        .arg("60000")
        .arg("--")
        .arg("/bin/sh")
        .arg("-c")
        .arg(script)
        .current_dir(&empty)
        .env("GUIDE_FLAGS", &flags)
        .env("PROJ_DIR", &proj_s)
        .env("EMPTY_DIR", &empty_s)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_socket(&socket);

    // Sin guía: error declarado, no un JSON vacío.
    let (status, body) = http(&socket, "GET", "/guide");
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("guide_not_started"), "{body}");
    // Arranque inválido: recorrido desconocido / sin carpeta esperada.
    let (status, body) = http(
        &socket,
        "POST",
        &format!("/guide/start?journey=otro&expected_dir={}", proj_s),
    );
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("unknown_journey"), "{body}");
    let (status, body) = http(&socket, "POST", "/guide/start?journey=locate-project");
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("expected_dir_required"), "{body}");

    // AC#1: una sola propuesta, con efecto y condición, sin ejecutar
    // nada (la generación de pantalla no se mueve por la guía).
    let (status, body) = http(
        &socket,
        "POST",
        &format!(
            "/guide/start?journey=locate-project&expected_dir={}",
            proj_s
        ),
    );
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"status\":\"active\""), "{body}");
    assert!(body.contains("\"proposal\":\"pwd\""), "{body}");
    assert!(body.contains("ruta del directorio actual"), "{body}");
    assert!(
        body.contains(&proj_s),
        "la condición nombra la carpeta: {body}"
    );
    assert!(body.contains("\"verdict\":\"pending\""), "{body}");
    assert!(
        body.contains("\"verdict_reason\":\"awaiting_command\""),
        "{body}"
    );
    // Reiniciar una guía viva: 409, el paso no se repite ni se pierde.
    let (status, body) = http(
        &socket,
        "POST",
        &format!(
            "/guide/start?journey=locate-project&expected_dir={}",
            proj_s
        ),
    );
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("guide_already_active"), "{body}");

    // Pista (HTTP y CLI): no avanza, no escribe en la terminal.
    let (_, screen) = http(&socket, "GET", "/screen");
    let gen_before = json_u64(&screen, "gen");
    let (status, body) = http(&socket, "POST", "/guide/hint");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"verdict\":\"hint\""), "{body}");
    assert!(body.contains("realpath"), "la pista del paso 1: {body}");
    assert_eq!(advances(&body), 0);
    let out = Command::new(bin())
        .arg("guide")
        .arg("--socket")
        .arg(&socket)
        .arg("--hint")
        .output()
        .unwrap();
    assert!(out.status.success(), "guide CLI --hint: {out:?}");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(text.contains("\"hints_on_current\":2"), "{text}");
    let (_, screen) = http(&socket, "GET", "/screen");
    assert_eq!(
        json_u64(&screen, "gen"),
        gen_before,
        "pista/pausa de la guía nunca escriben en la terminal"
    );

    // Etapa 1: pwd en la carpeta equivocada → carpeta incorrecta,
    // explícita y distinta de «aún no». El «agente» se desconecta:
    // el veredicto lo conserva el supervisor.
    touch_flag(&flags, 1);
    let body = wait_guide_contains(&socket, "\"verdict_reason\":\"path_mismatch\"");
    assert!(body.contains("\"step_id\":\"confirm-folder\""), "{body}");
    assert!(
        body.contains("\"origin\":\"osc133_d\""),
        "aviso BEG-003: {body}"
    );
    {
        let mut s = UnixStream::connect(&socket).unwrap();
        s.write_all(b"GET /guide HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .unwrap();
        drop(s);
    }
    std::thread::sleep(Duration::from_millis(400));
    let (status, body) = http(&socket, "GET", "/guide");
    assert_eq!(status, 200, "{body}");
    assert!(
        body.contains("\"verdict_reason\":\"path_mismatch\""),
        "sin cliente conectado la guía sigue donde estaba: {body}"
    );

    // Etapa 2: comando aún pendiente (ciclo cierto abierto).
    touch_flag(&flags, 2);
    let body = wait_guide_contains(&socket, "\"verdict_reason\":\"command_running\"");
    assert!(body.contains("\"step_id\":\"confirm-folder\""), "{body}");

    // Etapa 3: carpeta correcta → avanza al manifiesto.
    touch_flag(&flags, 3);
    let body = wait_guide_contains(&socket, "\"step_id\":\"confirm-manifest\"");
    assert!(
        body.contains("\"advanced_from\":\"confirm-folder\""),
        "la respuesta que avanza lo declara: {body}"
    );
    assert!(body.contains("\"proposal\":\"ls Cargo.toml\""), "{body}");
    assert_eq!(advances(&body), 1);

    // Etapa 4 (DoD, salida engañosa): el error menciona Cargo.toml
    // pero el manifiesto no está → no avanza, veredicto explícito.
    touch_flag(&flags, 4);
    let body = wait_guide_contains(&socket, "\"verdict_reason\":\"missing_manifest\"");
    assert!(body.contains("\"step_id\":\"confirm-manifest\""), "{body}");
    assert_eq!(advances(&body), 1, "la apariencia no acreditó nada: {body}");

    // Etapa 5 (AC#3): acción equivalente — `ls` a secas — acredita.
    touch_flag(&flags, 5);
    let body = wait_guide_contains(&socket, "\"step_id\":\"confirm-toolchain\"");
    assert!(
        body.contains("\"advanced_from\":\"confirm-manifest\""),
        "{body}"
    );
    assert_eq!(advances(&body), 2);

    // Etapa 6: toolchain acreditado → recorrido completado.
    touch_flag(&flags, 6);
    let body = wait_guide_contains(&socket, "\"status\":\"completed\"");
    assert!(body.contains("\"proposal\":null"), "{body}");
    assert_eq!(advances(&body), 3);
    // Completada: las acciones de paso dan 409 declarado.
    let (status, body) = http(&socket, "POST", "/guide/hint");
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("guide_finished"), "{body}");

    // Segunda guía tras completar: la pantalla ya trae las tres
    // líneas acreditadas, pero el texto anterior a cada orden no
    // resuelve (BEG-048). La pausa congela aunque la evidencia
    // llegue durante ella; reanudar reevalúa el mismo paso sin
    // repetir órdenes en el historial y acredita solo lo posterior.
    let (status, body) = http(
        &socket,
        "POST",
        &format!(
            "/guide/start?journey=locate-project&expected_dir={}",
            proj_s
        ),
    );
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"status\":\"active\""), "{body}");
    let (status, body) = http(&socket, "POST", "/guide/pause");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"status\":\"paused\""), "{body}");
    let advances_at_pause = advances(&body);
    touch_flag(&flags, 7);
    std::thread::sleep(Duration::from_millis(600));
    let (status, body) = http(&socket, "GET", "/guide");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"status\":\"paused\""), "congelada: {body}");
    assert!(body.contains("\"advanced_from\":null"), "{body}");
    assert_eq!(advances(&body), advances_at_pause, "sin repetir órdenes");
    let out = Command::new(bin())
        .arg("guide")
        .arg("--socket")
        .arg(&socket)
        .arg("--resume")
        .output()
        .unwrap();
    assert!(out.status.success(), "guide CLI --resume: {out:?}");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        text.contains("\"advanced_from\":\"confirm-folder\""),
        "reanudó en su paso y acreditó solo la evidencia posterior: {text}"
    );
    // Lo ejecutado durante la pausa para los pasos siguientes es
    // anterior a sus órdenes: cada uno exige su evidencia después
    // de que la guía lo proponga (BEG-048).
    let (status, body) = http(&socket, "GET", "/guide");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"step_id\":\"confirm-manifest\""), "{body}");
    assert_eq!(advances(&body), 1, "{body}");
    touch_flag(&flags, 8);
    let body = wait_guide_contains(&socket, "\"advanced_from\":\"confirm-manifest\"");
    assert!(body.contains("\"step_id\":\"confirm-toolchain\""), "{body}");
    touch_flag(&flags, 9);
    let body = wait_guide_contains(&socket, "\"status\":\"completed\"");
    assert_eq!(advances(&body), 3, "{body}");

    cleanup(&socket, &mut serve, &flags, &base);
}

#[test]
fn guide_abandon_is_terminal_and_restartable() {
    let socket = test_socket("abandon");
    let (base, proj, empty, flags) = make_dirs("abandon");
    let proj_s = proj.to_string_lossy().into_owned();
    let script = format!("printf '{}\\r\\n'; sleep 3", proj_s.replace('\\', "\\\\"));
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
        .arg("/bin/sh")
        .arg("-c")
        .arg(&script)
        .current_dir(&empty)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_socket(&socket);
    let (status, body) = http(
        &socket,
        "POST",
        &format!(
            "/guide/start?journey=locate-project&expected_dir={}",
            proj_s
        ),
    );
    assert_eq!(status, 200, "{body}");
    let (status, body) = http(&socket, "POST", "/guide/abandon");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"status\":\"abandoned\""), "{body}");
    assert!(body.contains("\"proposal\":null"), "{body}");
    let (status, body) = http(&socket, "GET", "/guide");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"status\":\"abandoned\""), "{body}");
    for target in ["/guide/hint", "/guide/resume", "/guide/pause"] {
        let (status, body) = http(&socket, "POST", target);
        assert_eq!(status, 409, "{target}: {body}");
        assert!(body.contains("guide_finished"), "{target}: {body}");
    }
    // Abandonada sí puede sustituirse por una guía nueva.
    let (status, body) = http(
        &socket,
        "POST",
        &format!(
            "/guide/start?journey=locate-project&expected_dir={}",
            proj_s
        ),
    );
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"status\":\"active\""), "{body}");
    cleanup(&socket, &mut serve, &flags, &base);
}

/// BEG-048 (DoD): en una misma sesión, texto preexistente que no
/// resuelve, error nuevo que bloquea y resolución posterior que
/// avanza, con dos lecturas por fase que conservan resultado y
/// cursor. Etapas del guion hijo: 1 = `ls` en el proyecto ANTES de
/// crear la guía (deja la línea Cargo.toml en pantalla); 2 = `pwd`
/// en el proyecto (resuelve el paso de carpeta); 3 = `ls Cargo.toml`
/// en la carpeta vacía (error nuevo); 4 = `ls` a secas en el
/// proyecto (acción equivalente posterior).
#[test]
fn guide_requires_evidence_after_the_step_order() {
    let socket = test_socket("posterior");
    let (base, proj, empty, flags) = make_dirs("posterior");
    let proj_s = proj.to_string_lossy().into_owned();
    let empty_s = empty.to_string_lossy().into_owned();
    let script = r#"
F=$GUIDE_FLAGS
waitf(){ n=0; while [ ! -f "$F/$1" ] && [ $n -lt 600 ]; do sleep 0.05; n=$((n+1)); done; }
cmark(){ printf '\033]133;C\007'; }
dmark(){ printf '\033]133;D;%s\007' "$1"; }
waitf 1; cd "$PROJ_DIR"; cmark; ls; dmark 0
waitf 2; cmark; pwd; dmark 0
waitf 3; cd "$EMPTY_DIR"; cmark; ls Cargo.toml; dmark 2
waitf 4; cd "$PROJ_DIR"; cmark; ls; dmark 0
"#;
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
        .arg("--silence-ms")
        .arg("60000")
        .arg("--")
        .arg("/bin/sh")
        .arg("-c")
        .arg(script)
        .current_dir(&empty)
        .env("GUIDE_FLAGS", &flags)
        .env("PROJ_DIR", &proj_s)
        .env("EMPTY_DIR", &empty_s)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_socket(&socket);

    // La línea Cargo.toml queda en pantalla ANTES de la guía.
    touch_flag(&flags, 1);
    {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let (_, screen) = http(&socket, "GET", "/screen");
            if screen.contains("Cargo.toml") {
                break;
            }
            assert!(Instant::now() < deadline, "ls previo no llegó: {screen}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let (status, body) = http(
        &socket,
        "POST",
        &format!(
            "/guide/start?journey=locate-project&expected_dir={}",
            proj_s
        ),
    );
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"step_id\":\"confirm-folder\""), "{body}");

    // Resolución legítima del paso de carpeta (control).
    touch_flag(&flags, 2);
    let body = wait_guide_contains(&socket, "\"step_id\":\"confirm-manifest\"");
    assert_eq!(advances(&body), 1, "{body}");

    // Fase coincidencia antigua: la línea Cargo.toml preexistente no
    // resuelve el paso del manifiesto. Dos lecturas idénticas.
    let (status, first) = http(&socket, "GET", "/guide");
    assert_eq!(status, 200, "{first}");
    let (status, second) = http(&socket, "GET", "/guide");
    assert_eq!(status, 200, "{second}");
    for body in [&first, &second] {
        assert!(
            body.contains("\"step_id\":\"confirm-manifest\""),
            "la coincidencia antigua no resuelve: {body}"
        );
        assert_eq!(advances(body), 1, "{body}");
    }
    assert_eq!(
        first, second,
        "sin eventos, repetir GET conserva el resultado"
    );
    assert_eq!(
        last_notice_seq(&first),
        last_notice_seq(&second),
        "sin eventos, el cursor no se mueve"
    );

    // Fase error nuevo: ls en la carpeta vacía falla y bloquea.
    touch_flag(&flags, 3);
    let body = wait_guide_contains(&socket, "\"verdict_reason\":\"missing_manifest\"");
    assert!(body.contains("\"step_id\":\"confirm-manifest\""), "{body}");
    let seq_at_error = last_notice_seq(&body);
    let (status, first) = http(&socket, "GET", "/guide");
    assert_eq!(status, 200, "{first}");
    let (status, second) = http(&socket, "GET", "/guide");
    assert_eq!(status, 200, "{second}");
    for body in [&first, &second] {
        assert!(
            body.contains("\"verdict_reason\":\"missing_manifest\""),
            "{body}"
        );
        assert!(body.contains("\"step_id\":\"confirm-manifest\""), "{body}");
        assert_eq!(advances(body), 1, "{body}");
        assert_eq!(last_notice_seq(body), seq_at_error, "{body}");
    }
    assert_eq!(first, second, "repetir GET en error conserva el resultado");

    // Fase resolución: ls a secas en el proyecto, posterior a la
    // orden, acredita el paso (acción equivalente comprobada).
    touch_flag(&flags, 4);
    let body = wait_guide_contains(&socket, "\"advanced_from\":\"confirm-manifest\"");
    assert!(body.contains("\"step_id\":\"confirm-toolchain\""), "{body}");
    assert_eq!(advances(&body), 2, "{body}");
    let seq_at_resolution = last_notice_seq(&body);
    let (status, second) = http(&socket, "GET", "/guide");
    assert_eq!(status, 200, "{second}");
    assert!(
        second.contains("\"step_id\":\"confirm-toolchain\""),
        "{second}"
    );
    assert!(second.contains("\"advanced_from\":null"), "{second}");
    assert_eq!(advances(&second), 2, "sin duplicar el avance: {second}");
    assert_eq!(
        last_notice_seq(&second),
        seq_at_resolution,
        "sin eventos nuevos el cursor se conserva"
    );

    cleanup(&socket, &mut serve, &flags, &base);
}

#[test]
fn guide_without_pty_is_409() {
    let socket = test_socket("no-pty");
    let mut serve = Command::new(bin())
        .arg("serve")
        .arg("--socket")
        .arg(&socket)
        .arg("--retain-secs")
        .arg("30")
        .arg("--")
        .arg("sleep")
        .arg("3")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_socket(&socket);
    let (status, body) = http(&socket, "GET", "/guide");
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("pty_not_enabled"), "{body}");
    let (status, body) = http(
        &socket,
        "POST",
        "/guide/start?journey=locate-project&expected_dir=/tmp",
    );
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("pty_not_enabled"), "{body}");
    let _ = http(&socket, "DELETE", "/revoke");
    let _ = serve.wait();
    let _ = std::fs::remove_file(&socket);
}
