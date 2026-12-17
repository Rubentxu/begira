//! Integración BEG-008: recorrido UAT con atribución contra un
//! `serve --pty` real. El guion hijo simula a la persona en su
//! terminal (marcas OSC 133 y comandos de verdad entre banderas);
//! Begira nunca le escribe nada: el UAT solo observa pantalla
//! (BEG-002) y avisos (BEG-003), como la guía de BEG-004.
//!
//! Escenarios adversos cubiertos por HTTP:
//! - silencio: cero pistas/acciones emitidas aunque se pida ayuda,
//!   y el recorrido se completa autónomo;
//! - éxito solo del agente: declarada la delegación antes de
//!   ejecutar, todo queda atribuido al canal `agent` y ningún éxito
//!   se presenta como autónomo.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn test_socket(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("begira-uat-{tag}-{}.sock", std::process::id()));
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

/// Consulta `path` hasta que el cuerpo contiene `needle`; devuelve
/// todos los cuerpos observados por el camino (para auditar que el
/// silencio nunca emitió propuesta alguna).
fn wait_contains(socket: &Path, path: &str, needle: &str) -> (String, Vec<String>) {
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut seen = Vec::new();
    loop {
        let (status, body) = http(socket, "GET", path);
        assert_eq!(status, 200, "GET {path} -> {status}: {body}");
        seen.push(body.clone());
        if body.contains(needle) {
            return (body, seen);
        }
        assert!(
            Instant::now() < deadline,
            "timeout esperando {needle:?} en {path}; último: {body}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn touch_flag(flags: &Path, n: u32) {
    std::fs::write(flags.join(n.to_string()), b"").unwrap();
}

struct Fixture {
    socket: PathBuf,
    serve: Child,
    base: PathBuf,
    proj: PathBuf,
    flags: PathBuf,
}

fn spawn(tag: &str) -> Fixture {
    let socket = test_socket(tag);
    let base = std::env::temp_dir().join(format!("begira-uat-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let proj = base.join("proyecto");
    let flags = base.join("banderas");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&flags).unwrap();
    std::fs::write(proj.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
    let proj = std::fs::canonicalize(&proj).unwrap();
    let proj_s = proj.to_string_lossy().into_owned();
    let script = r#"
F=$UAT_FLAGS
waitf(){ n=0; while [ ! -f "$F/$1" ] && [ $n -lt 600 ]; do sleep 0.05; n=$((n+1)); done; }
cmark(){ printf '\033]133;C\007'; }
dmark(){ printf '\033]133;D;%s\007' "$1"; }
waitf 1; cd "$PROJ_DIR"; cmark; pwd; dmark 0
waitf 2; cmark; ls Cargo.toml; dmark 0
waitf 3; cmark; cargo --version; dmark 0
sleep 3
"#;
    let serve = Command::new(bin())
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
        .current_dir(&proj)
        .env("UAT_FLAGS", &flags)
        .env("PROJ_DIR", &proj_s)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_socket(&socket);
    Fixture {
        socket,
        serve,
        base,
        proj,
        flags,
    }
}

impl Fixture {
    fn release_all(&self) {
        for n in 1..=3 {
            touch_flag(&self.flags, n);
        }
    }

    fn cleanup(mut self) {
        self.release_all();
        let _ = http(&self.socket, "DELETE", "/revoke");
        for _ in 0..60 {
            match self.serve.try_wait() {
                Ok(Some(_)) => break,
                _ => std::thread::sleep(Duration::from_millis(50)),
            }
        }
        let _ = self.serve.kill();
        let _ = self.serve.wait();
        let _ = std::fs::remove_file(&self.socket);
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

#[test]
fn silent_case_emits_nothing_and_completes_autonomously() {
    let fx = spawn("silent");
    let proj_s = fx.proj.to_string_lossy().into_owned();

    // Sin recorrido: error declarado, no un JSON vacío.
    let (status, body) = http(&fx.socket, "GET", "/uat");
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("uat_not_started"), "{body}");
    // Arranque inválido: canal y evidencia declarados.
    let (status, body) = http(
        &fx.socket,
        "POST",
        &format!("/uat/start?journey=locate-project&expected_dir={proj_s}&channel=nadie"),
    );
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("invalid_channel"), "{body}");
    let (status, body) = http(
        &fx.socket,
        "POST",
        &format!("/uat/start?journey=locate-project&expected_dir={proj_s}&evidence=otro"),
    );
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("invalid_evidence"), "{body}");

    // El caso declara objetivo, canal, condición y evidencia mínima.
    let (status, body) = http(
        &fx.socket,
        "POST",
        &format!(
            "/uat/start?journey=locate-project&expected_dir={proj_s}&channel=operator&evidence=screen,notice&silent=true"
        ),
    );
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"silent\":true"), "{body}");
    assert!(body.contains("\"channel\":\"operator\""), "{body}");
    assert!(body.contains(&format!("\"objective\":\"Acreditar el recorrido")), "{body}");
    assert!(body.contains("\"min_evidence\":[\"screen\",\"notice\"]"), "{body}");
    assert!(body.contains("\"step_id\":\"confirm-folder\""), "{body}");
    assert!(body.contains(&proj_s), "la condición nombra la carpeta: {body}");
    // Silencio desde la primera vista: sin propuesta ni pista.
    assert!(body.contains("\"proposal\":null"), "{body}");
    assert!(body.contains("\"hint\":null"), "{body}");
    assert!(body.contains("\"hints_emitted\":0"), "{body}");
    assert!(body.contains("\"actions_emitted\":0"), "{body}");
    // Reiniciar un recorrido vivo: conflicto declarado.
    let (status, body) = http(
        &fx.socket,
        "POST",
        &format!("/uat/start?journey=locate-project&expected_dir={proj_s}&silent=true"),
    );
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("uat_already_active"), "{body}");

    // Pedir ayuda en silencio (ambos tipos): no se emite nada.
    for (kind, blocked) in [("assisted", 1), ("delegated", 2)] {
        let (status, body) = http(&fx.socket, "POST", &format!("/uat/help?kind={kind}"));
        assert_eq!(status, 200, "{body}");
        assert!(body.contains(&format!("\"blocked_help_requests\":{blocked}")), "{body}");
        assert!(body.contains("\"hints_emitted\":0"), "{body}");
        assert!(body.contains("\"actions_emitted\":0"), "{body}");
        assert!(body.contains("\"proposal\":null"), "{body}");
        assert!(body.contains("\"hint\":null"), "{body}");
        assert!(
            !body.contains("realpath"),
            "sin texto de pista en la respuesta: {body}"
        );
        assert_eq!(
            body.matches("\"attribution\":\"autonomous\"").count(),
            1,
            "solo la atribución vigente, ninguna pista: {body}"
        );
    }

    // El mismo flujo se ejecuta solo: ninguna vista emitió propuesta.
    fx.release_all();
    let (_done, seen) = wait_contains(&fx.socket, "/uat", "\"status\":\"completed\"");
    for body in &seen {
        assert!(
            !body.contains("\"proposal\":\""),
            "el silencio nunca emitió propuesta: {body}"
        );
        assert!(body.contains("\"hints_emitted\":0"), "{body}");
        assert!(body.contains("\"actions_emitted\":0"), "{body}");
    }

    // El CLI ve el mismo recorrido (informe por el subcomando uat).
    let out = Command::new(bin())
        .arg("uat")
        .arg("--socket")
        .arg(&fx.socket)
        .arg("--report")
        .output()
        .unwrap();
    assert!(out.status.success(), "uat CLI --report: {out:?}");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(text.contains("\"channel\":\"operator\",\"success\":3"), "{text}");
    assert!(text.contains("\"channel\":\"agent\",\"success\":0"), "{text}");
    assert!(text.contains("\"hints_emitted\":0"), "{text}");
    assert!(text.contains("\"actions_emitted\":0"), "{text}");
    assert!(text.contains("\"blocked_help_requests\":2"), "{text}");
    assert!(text.contains("\"preserved_through\":null"), "{text}");
    assert!(text.contains("\"minimum_evidence_met\":true"), "{text}");
    assert_eq!(
        text.matches("\"attribution\":\"autonomous\"").count(),
        6,
        "3 registros + 3 pasos del informe, todo autónomo: {text}"
    );
    // Completado: pedir ayuda es un conflicto declarado.
    let (status, body) = http(&fx.socket, "POST", "/uat/help?kind=assisted");
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("uat_finished"), "{body}");

    fx.cleanup();
}

#[test]
fn agent_only_success_is_delegated_over_http() {
    let fx = spawn("delegated");
    let proj_s = fx.proj.to_string_lossy().into_owned();

    // Caso no silencioso: la propuesta de la guía sí se muestra.
    let (status, body) = http(
        &fx.socket,
        "POST",
        &format!(
            "/uat/start?journey=locate-project&expected_dir={proj_s}&evidence=screen,notice"
        ),
    );
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"proposal\":\"pwd\""), "{body}");
    assert!(body.contains("\"silent\":false"), "{body}");

    // Delegar antes de ejecutar: se emite una acción y ningún paso
    // posterior podrá nacer autónomo.
    let (status, body) = http(&fx.socket, "POST", "/uat/help?kind=delegated");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"actions_emitted\":1"), "{body}");
    assert!(body.contains("\"attribution\":\"delegated\""), "{body}");
    assert!(body.contains("\"preserved_through\":null"), "{body}");
    assert!(body.contains("\"autonomous_prefix\":[]"), "{body}");

    fx.release_all();
    let (report, _seen) =
        wait_contains(&fx.socket, "/uat/report", "\"channel\":\"agent\",\"success\":3");
    assert!(
        report.contains("\"channel\":\"operator\",\"success\":0"),
        "el operador no acreditó nada: {report}"
    );
    assert!(
        report.contains("\"actions_emitted\":1"),
        "una sola delegación emitida: {report}"
    );
    assert!(report.contains("\"hints_emitted\":0"), "{report}");
    assert!(report.contains("\"autonomous_prefix\":[]"), "{report}");
    assert!(report.contains("\"preserved_through\":null"), "{report}");
    assert!(report.contains("\"minimum_evidence_met\":true"), "{report}");
    assert!(
        !report.contains("\"attribution\":\"autonomous\""),
        "ningún éxito se presenta como autónomo: {report}"
    );
    assert_eq!(
        report.matches("\"attribution\":\"delegated\"").count(),
        6,
        "3 registros + 3 pasos delegados: {report}"
    );

    fx.cleanup();
}

#[test]
fn uat_without_pty_is_409() {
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
    let (status, body) = http(&socket, "GET", "/uat");
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("pty_not_enabled"), "{body}");
    let (status, body) = http(
        &socket,
        "POST",
        "/uat/start?journey=locate-project&expected_dir=/tmp&silent=true",
    );
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("pty_not_enabled"), "{body}");
    let _ = http(&socket, "DELETE", "/revoke");
    let _ = serve.wait();
    let _ = std::fs::remove_file(&socket);
}
