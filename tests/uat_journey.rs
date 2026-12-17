//! Integración BEG-008: recorrido UAT con atribución contra un
//! `serve --pty` real. El guion hijo simula a la persona en su
//! terminal (marcas OSC 133 y comandos de verdad entre banderas);
//! Begira nunca le escribe nada: el UAT solo observa pantalla
//! (BEG-002) y avisos (BEG-003), como la guía de BEG-004.
//!
//! Escenarios adversos cubiertos por HTTP:
//! - silencio: cero pistas/acciones emitidas aunque se pida ayuda,
//!   y el recorrido se completa autónomo;
//! - delegación sin ejecución (BEG-041): pedirla antes de
//!   ejecutar no acredita al agente; con recibo real de turno
//!   (concesión, efecto y reconciliación aplicada) el paso sí
//!   queda delegado y enlazado al turno, y sin recibo el efecto
//!   conserva origen incierto.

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

const SCRIPT_POR_BANDERAS: &str = r#"
F=$UAT_FLAGS
waitf(){ n=0; while [ ! -f "$F/$1" ] && [ $n -lt 600 ]; do sleep 0.05; n=$((n+1)); done; }
cmark(){ printf '\033]133;C\007'; }
dmark(){ printf '\033]133;D;%s\007' "$1"; }
waitf 1; cd "$PROJ_DIR"; cmark; pwd; dmark 0
waitf 2; cmark; ls Cargo.toml; dmark 0
waitf 3; cmark; cargo --version; dmark 0
sleep 3
"#;

/// Guion mixto BEG-041: los dos primeros pasos los ejecuta el hijo
/// por banderas (acción local, sin pasar por Begira) y el tercero
/// solo puede llegar tecleado en la PTY (camino del turno): así se
/// intercalan acción local, petición y recibo real de turno.
const SCRIPT_MIXTO: &str = r#"
F=$UAT_FLAGS
waitf(){ n=0; while [ ! -f "$F/$1" ] && [ $n -lt 600 ]; do sleep 0.05; n=$((n+1)); done; }
cmark(){ printf '\033]133;C\007'; }
dmark(){ printf '\033]133;D;%s\007' "$1"; }
waitf 1; cd "$PROJ_DIR"; cmark; pwd; dmark 0
waitf 2; cmark; ls Cargo.toml; dmark 0
while IFS= read -r line; do cmark; eval "$line"; dmark 0; done
"#;

fn spawn(tag: &str) -> Fixture {
    spawn_with_script(tag, SCRIPT_POR_BANDERAS)
}

fn spawn_mixed(tag: &str) -> Fixture {
    spawn_with_script(tag, SCRIPT_MIXTO)
}

fn spawn_with_script(tag: &str, script: &str) -> Fixture {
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

    // El mismo flujo se ejecuta solo, paso a paso tras cada orden
    // (la evidencia anterior a un paso no lo acredita, BEG-048):
    // ninguna vista emitió propuesta.
    let mut seen = Vec::new();
    touch_flag(&fx.flags, 1);
    seen.extend(wait_contains(&fx.socket, "/uat", "\"step_id\":\"confirm-manifest\"").1);
    touch_flag(&fx.flags, 2);
    seen.extend(wait_contains(&fx.socket, "/uat", "\"step_id\":\"confirm-toolchain\"").1);
    touch_flag(&fx.flags, 3);
    seen.extend(wait_contains(&fx.socket, "/uat", "\"status\":\"completed\"").1);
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
fn peticion_delegada_sin_ejecucion_no_acredita_al_agente_over_http() {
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

    // BEG-041: delegar antes de ejecutar solo registra la
    // petición. Sin recibo de turno no hay acción sumada ni
    // atribución delegada, aunque la pantalla luego se cumpla.
    let (status, body) = http(&fx.socket, "POST", "/uat/help?kind=delegated");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"actions_emitted\":0"), "{body}");
    assert!(body.contains("\"delegated_requests\":1"), "{body}");
    assert!(body.contains("\"attribution\":\"uncertain\""), "{body}");
    assert!(
        !body.contains("\"attribution\":\"delegated\""),
        "pedir no acredita al agente: {body}"
    );
    assert!(body.contains("\"preserved_through\":null"), "{body}");
    assert!(body.contains("\"autonomous_prefix\":[]"), "{body}");

    // El hijo ejecuta los tres pasos sin pasar por el turno,
    // cada uno tras su orden (BEG-048): efectos observados sin
    // actor probado, origen incierto.
    touch_flag(&fx.flags, 1);
    let _ = wait_contains(&fx.socket, "/uat", "\"step_id\":\"confirm-manifest\"");
    touch_flag(&fx.flags, 2);
    let _ = wait_contains(&fx.socket, "/uat", "\"step_id\":\"confirm-toolchain\"");
    touch_flag(&fx.flags, 3);
    let (report, _seen) =
        wait_contains(&fx.socket, "/uat/report", "\"channel\":\"uncertain\",\"success\":3");
    assert!(
        report.contains("\"channel\":\"agent\",\"success\":0"),
        "el agente no acreditó nada sin recibo: {report}"
    );
    assert!(
        report.contains("\"channel\":\"operator\",\"success\":0"),
        "ningún éxito nace autónomo tras la petición: {report}"
    );
    assert!(
        report.contains("\"actions_emitted\":0"),
        "sin ejecución no se suman acciones: {report}"
    );
    assert!(report.contains("\"delegated_requests\":1"), "{report}");
    assert!(report.contains("\"hints_emitted\":0"), "{report}");
    assert!(report.contains("\"autonomous_prefix\":[]"), "{report}");
    assert!(report.contains("\"preserved_through\":null"), "{report}");
    assert!(report.contains("\"minimum_evidence_met\":true"), "{report}");
    assert!(
        !report.contains("\"attribution\":\"autonomous\""),
        "ningún éxito se presenta como autónomo: {report}"
    );
    assert!(
        !report.contains("\"attribution\":\"delegated\""),
        "ningún paso acreditado sin recibo: {report}"
    );
    assert_eq!(
        report.matches("\"attribution\":\"uncertain\"").count(),
        6,
        "3 registros + 3 pasos inciertos: {report}"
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

fn screen_body(socket: &Path) -> String {
    let (status, body) = http(socket, "GET", "/screen");
    assert_eq!(status, 200, "GET /screen -> {status}: {body}");
    body
}

fn screen_gen(socket: &Path) -> u64 {
    json_u64(&screen_body(socket), "gen")
}

/// Espera un efecto en pantalla sin tocar el recorrido UAT: a
/// diferencia de sondear `/uat`, esto no incorpora eventos al
/// recorrido (clave para BEG-041 AC#1).
fn wait_screen_contains(socket: &Path, needle: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let body = screen_body(socket);
        if body.contains(needle) {
            return body;
        }
        assert!(
            Instant::now() < deadline,
            "timeout esperando {needle:?} en pantalla; ultima: {body}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn start_uat(socket: &Path, proj_s: &str) {
    let (status, body) = http(
        socket,
        "POST",
        &format!(
            "/uat/start?journey=locate-project&expected_dir={proj_s}&evidence=screen,notice"
        ),
    );
    assert_eq!(status, 200, "{body}");
}

#[test]
fn peticion_sin_lectura_previa_fija_corte_sin_acreditar_agente() {
    let fx = spawn_mixed("corte");
    let proj_s = fx.proj.to_string_lossy().into_owned();
    start_uat(&fx.socket, &proj_s);

    // Acción local del primer paso sin leer /uat ni /uat/report:
    // solo se observa la pantalla, como un humano en su terminal.
    touch_flag(&fx.flags, 1);
    wait_screen_contains(&fx.socket, &proj_s);
    std::thread::sleep(Duration::from_millis(200));

    // La petición misma debe incorporar lo anterior: el corte
    // nombra al primer paso y no suma acción alguna al agente.
    let (status, body) = http(&fx.socket, "POST", "/uat/help?kind=delegated");
    assert_eq!(status, 200, "{body}");
    assert!(
        body.contains("\"preserved_through\":\"confirm-folder\""),
        "el corte incorpora el paso previo sin lectura previa: {body}"
    );
    assert!(
        body.contains("\"autonomous_prefix\":[\"confirm-folder\"]"),
        "{body}"
    );
    assert!(
        body.contains("\"actions_emitted\":0"),
        "pedir sin ejecutar no suma acciones: {body}"
    );
    assert!(
        body.contains("\"delegated_requests\":1"),
        "la petición queda registrada como petición: {body}"
    );
    assert!(
        body.contains("\"attribution\":\"uncertain\""),
        "sin recibo, lo siguiente no nace delegado: {body}"
    );
    assert!(
        !body.contains("\"attribution\":\"delegated\""),
        "ningún paso se acredita al agente solo por pedirlo: {body}"
    );

    // Segundo paso local tras la petición, sin turno ni recibo:
    // efecto observado sin actor probado, origen incierto.
    touch_flag(&fx.flags, 2);
    wait_screen_contains(&fx.socket, "Cargo.toml");
    std::thread::sleep(Duration::from_millis(200));
    let (status, report1) = http(&fx.socket, "GET", "/uat/report");
    assert_eq!(status, 200, "{report1}");
    assert!(
        report1.contains("\"channel\":\"uncertain\",\"success\":1"),
        "el efecto sin actor no va al agente: {report1}"
    );
    assert!(
        report1.contains("\"channel\":\"agent\",\"success\":0"),
        "{report1}"
    );
    assert!(
        report1.contains("\"channel\":\"operator\",\"success\":1"),
        "solo el primer paso, autónomo: {report1}"
    );
    assert!(report1.contains("\"actions_emitted\":0"), "{report1}");
    assert!(
        report1.contains("\"preserved_through\":\"confirm-folder\""),
        "{report1}"
    );
    assert_eq!(
        report1.matches("\"attribution\":\"uncertain\"").count(),
        2,
        "vista del paso y registro del segundo paso: {report1}"
    );

    // Repetir la consulta no cambia la atribución ya fijada.
    let (status, report2) = http(&fx.socket, "GET", "/uat/report");
    assert_eq!(status, 200, "{report2}");
    assert_eq!(report1, report2, "lectura repetida estable");

    fx.cleanup();
}

#[test]
fn recibo_de_turno_acredita_delegado_vinculado_al_paso() {
    let fx = spawn_mixed("recibo");
    let proj_s = fx.proj.to_string_lossy().into_owned();
    start_uat(&fx.socket, &proj_s);

    touch_flag(&fx.flags, 1);
    wait_screen_contains(&fx.socket, &proj_s);
    std::thread::sleep(Duration::from_millis(200));
    let (status, body) = http(&fx.socket, "POST", "/uat/help?kind=delegated");
    assert_eq!(status, 200, "{body}");
    assert!(
        body.contains("\"preserved_through\":\"confirm-folder\""),
        "{body}"
    );
    assert!(body.contains("\"actions_emitted\":0"), "{body}");

    touch_flag(&fx.flags, 2);
    wait_screen_contains(&fx.socket, "Cargo.toml");
    std::thread::sleep(Duration::from_millis(200));
    let (status, before) = http(&fx.socket, "GET", "/uat/report");
    assert_eq!(status, 200, "{before}");
    assert!(
        before.contains("\"channel\":\"agent\",\"success\":0"),
        "antes del recibo el agente no tiene éxitos: {before}"
    );
    let (status, before2) = http(&fx.socket, "GET", "/uat/report");
    assert_eq!(status, 200, "{before2}");
    assert_eq!(before, before2, "sin recibo nuevo, repetir no cambia nada");

    // Recibo real: concesión, efecto tecleado en la PTY y
    // reconciliación aplicada observando la pantalla.
    std::thread::sleep(Duration::from_millis(200));
    let rev = screen_gen(&fx.socket);
    let (status, granted) = http(
        &fx.socket,
        "POST",
        &format!("/turn/grant?holder=agente-uat&action=uat-step&rev={rev}"),
    );
    assert_eq!(status, 200, "{granted}");
    let generation = json_u64(&granted, "generation");
    let token = json_string(&granted, "token");
    let destination = json_string(&granted, "destination");
    let rev = screen_gen(&fx.socket);
    let (status, effect) = http(
        &fx.socket,
        "POST",
        &format!(
            "/turn/effect?token={token}&generation={generation}&destination={}&action=uat-step&rev={rev}&seq=1&data={}",
            percent_encode(&destination),
            percent_encode("cargo --version\n")
        ),
    );
    assert_eq!(status, 200, "{effect}");
    assert!(effect.contains("\"effect\":\"written\""), "{effect}");
    wait_screen_contains(&fx.socket, "cargo 1.");
    let (status, reconciled) = http(
        &fx.socket,
        "POST",
        &format!("/turn/reconcile?token={token}&generation={generation}&seq=1&verdict=applied"),
    );
    assert_eq!(status, 200, "{reconciled}");

    let (status, report) = http(&fx.socket, "GET", "/uat/report");
    assert_eq!(status, 200, "{report}");
    assert!(
        report.contains("\"preserved_through\":\"confirm-folder\""),
        "{report}"
    );
    assert!(
        report.contains("\"channel\":\"agent\",\"success\":1"),
        "solo el paso con recibo va al agente: {report}"
    );
    assert!(
        report.contains("\"channel\":\"uncertain\",\"success\":1"),
        "{report}"
    );
    assert!(
        report.contains("\"channel\":\"operator\",\"success\":1"),
        "{report}"
    );
    assert!(
        report.contains("\"actions_emitted\":1"),
        "una acción delegada acreditada: {report}"
    );
    assert!(report.contains("\"delegated_requests\":1"), "{report}");
    assert!(
        report.contains(&format!("\"step_id\":\"confirm-toolchain\"")),
        "{report}"
    );
    assert!(
        report.contains(&format!("\"turn_generation\":{generation}")),
        "el registro enlaza turno y paso: {report}"
    );
    assert!(
        report.contains("\"turn_seq\":1"),
        "el registro enlaza el efecto del turno: {report}"
    );
    assert_eq!(
        report.matches("\"attribution\":\"delegated\"").count(),
        2,
        "registro y paso delegados, ni uno más: {report}"
    );

    // Tras el recibo, repetir la consulta tampoco reatribuye.
    let (status, again) = http(&fx.socket, "GET", "/uat/report");
    assert_eq!(status, 200, "{again}");
    assert_eq!(report, again, "lectura repetida estable tras el recibo");

    let (status, returned) = http(
        &fx.socket,
        "POST",
        &format!("/turn/return?token={token}&generation={generation}"),
    );
    assert_eq!(status, 200, "{returned}");

    fx.cleanup();
}
