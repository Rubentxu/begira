//! Integración BEG-025: informe y persistencia local de hallazgos
//! contra un `serve --pty` real y, tras reiniciar el supervisor sin
//! PTY, contra el almacén local solo. El guion hijo imprime en
//! pantalla un valor centinela que Begira solo puede guardar si la
//! persona autoriza expresamente el fragmento `pantalla`.
//!
//! Contraejemplos ejecutados (DoD): guardado sin elección explícita
//! = 0 hallazgos; exclusión de fragmentos respetada tras reinicio;
//! el centinela no autorizado no aparece en preview, listados,
//! exportaciones ni en el fichero persistido; borrar un hallazgo no
//! altera a otro ya guardado.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const SENTINEL: &str = "BEG025-SENTINEL-7c31-buscame-en-todas-las-salidas";

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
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

fn wait_screen_contains(socket: &Path, needle: &str) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let (status, body) = http(socket, "GET", "/screen");
        assert_eq!(status, 200, "GET /screen -> {status}: {body}");
        if body.contains(needle) {
            return;
        }
        assert!(Instant::now() < deadline, "timeout esperando {needle:?} en pantalla; último: {body}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn extract_id(body: &str) -> String {
    let marker = "\"id\":\"finding-";
    let start = body.find(marker).expect("respuesta con id") + marker.len();
    let rest = &body[start..];
    let end = rest.find('"').expect("cierre de id");
    format!("finding-{}", &rest[..end])
}

fn spawn_serve1(fx_tag: &str, proj: &Path, data: &Path) -> (PathBuf, Child) {
    let socket = std::env::temp_dir()
        .join(format!("begira-findings-{fx_tag}-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&socket);
    let script =
        format!("printf 'salida normal\\n'; printf '{SENTINEL}\\n'; sleep 25\n");
    let serve = Command::new(bin())
        .arg("serve")
        .arg("--socket")
        .arg(&socket)
        .arg("--retain-secs")
        .arg("30")
        .arg("--pty")
        .arg("--cols")
        .arg("100")
        .arg("--rows")
        .arg("24")
        .arg("--silence-ms")
        .arg("60000")
        .arg("--findings-dir")
        .arg(data)
        .arg("--")
        .arg("/bin/sh")
        .arg("-c")
        .arg(script)
        .current_dir(proj)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_socket(&socket);
    (socket, serve)
}

fn spawn_serve2(fx_tag: &str, data: &Path) -> (PathBuf, Child) {
    // Reinicio sin PTY: el almacén local debe bastar para listar,
    // recuperar, exportar y borrar (la preview seguirá siendo 409).
    let socket = std::env::temp_dir()
        .join(format!("begira-findings-r-{fx_tag}-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&socket);
    let serve = Command::new(bin())
        .arg("serve")
        .arg("--socket")
        .arg(&socket)
        .arg("--retain-secs")
        .arg("30")
        .arg("--findings-dir")
        .arg(data)
        .arg("--")
        .arg("sleep")
        .arg("25")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_socket(&socket);
    (socket, serve)
}

fn kill_child(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn cli(args: &[&str]) -> (bool, String) {
    let out = Command::new(bin()).args(args).output().unwrap();
    (
        out.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

#[test]
fn preview_save_restart_delete_and_sentinel_boundaries() {
    let tag = "journey";
    let base = std::env::temp_dir().join(format!("begira-findings-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let proj = base.join("proyecto");
    let data = base.join("datos");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(proj.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
    let proj = std::fs::canonicalize(&proj).unwrap();
    let proj_s = proj.to_string_lossy().into_owned();
    let (socket, mut serve1) = spawn_serve1(tag, &proj, &data);
    let build = env!("CARGO_PKG_VERSION");

    // El centinela ya está en pantalla antes de empezar.
    wait_screen_contains(&socket, SENTINEL);

    // Sin recorrido UAT: preview 409 declarado, nada que guardar.
    let (status, body) = http(&socket, "GET", "/findings/preview?step=confirm-folder");
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("uat_not_started"), "{body}");

    let (status, body) = http(
        &socket,
        "POST",
        &format!("/uat/start?journey=locate-project&expected_dir={proj_s}&channel=operator&evidence=screen,notice"),
    );
    assert_eq!(status, 200, "{body}");

    // AC#1: preview con paso, canal, build, criterio, hechos,
    // hipótesis pendientes y reproducción; sin el centinela.
    let (status, body) = http(&socket, "GET", "/findings/preview?step=confirm-folder");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"step_id\":\"confirm-folder\""), "{body}");
    assert!(body.contains("\"channel\":\"operator\""), "{body}");
    assert!(body.contains(&format!("\"build\":\"{build}\"")), "{body}");
    assert!(body.contains(&proj_s), "criterio nombra la carpeta: {body}");
    assert!(body.contains("\"hechos\":{"), "{body}");
    assert!(body.contains("\"hipotesis_pendientes\":["), "{body}");
    assert!(body.contains("Recorrer los pasos en orden"), "reproducción: {body}");
    assert!(!body.contains(SENTINEL), "la preview no filtra pantalla: {body}");
    // BEG-053: la preview emite la revisión efímera y distingue
    // la versión de Begira de la de la aplicación (sin declarar).
    let revision = extract_revision(&body);
    assert!(revision.starts_with("rev-") && revision.len() == 20, "{revision}");
    assert!(body.contains(&format!("\"begira_version\":\"{build}\"")), "{body}");
    assert!(body.contains("\"app_version\":null"), "{body}");
    // Paso desconocido: 400 declarado.
    let (status, body) = http(&socket, "GET", "/findings/preview?step=no-existe");
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("unknown_step"), "{body}");

    // Guardar sin elección explícita: 400 y cero hallazgos.
    let (status, body) = http(&socket, "POST", "/findings/save?step=confirm-folder");
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("explicit_fragment_choice_required"), "{body}");
    let (status, body) = http(&socket, "POST", "/findings/save?step=confirm-folder&fragments=otra");
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("invalid_fragments"), "{body}");
    // BEG-053: guardar sin la revisión aprobada (o con una forma
    // inválida) tampoco persiste nada.
    let (status, body) = http(
        &socket,
        "POST",
        "/findings/save?step=confirm-folder&fragments=hechos",
    );
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("preview_revision_required"), "{body}");
    let (status, body) = http(
        &socket,
        "POST",
        "/findings/save?step=confirm-folder&fragments=hechos&revision=basura",
    );
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("invalid_preview_revision"), "{body}");
    let (status, body) = http(&socket, "GET", "/findings");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"count\":0"), "{body}");
    assert!(!body.contains(SENTINEL), "{body}");

    // Guardado sin `criterio` ni `pantalla`: el recorte excluido no
    // entra ni en disco.
    let (status, body) = http(
        &socket,
        "POST",
        &format!(
            "/findings/save?step=confirm-folder&fragments=hechos,hipotesis,reproduccion,marcas&revision={revision}"
        ),
    );
    assert_eq!(status, 200, "{body}");
    assert!(!body.contains(SENTINEL), "la respuesta no vuelca contenido: {body}");
    let id1 = extract_id(&body);
    let file1 = std::fs::read_to_string(data.join(format!("{id1}.json"))).unwrap();
    assert!(!file1.contains(SENTINEL), "centinela en disco: {file1}");
    assert!(!file1.contains(&proj_s), "criterio excluido en disco: {file1}");
    assert!(file1.contains("\"criterio\":null"), "{file1}");

    // Guardado autorizando `pantalla`: el centinela entra marcado
    // como contenido autorizado, nunca en el resumen de listado.
    let (status, body) = http(
        &socket,
        "POST",
        &format!(
            "/findings/save?step=confirm-folder&fragments=hechos,pantalla&revision={revision}"
        ),
    );
    assert_eq!(status, 200, "{body}");
    let id2 = extract_id(&body);
    assert_ne!(id1, id2);
    let file2 = std::fs::read_to_string(data.join(format!("{id2}.json"))).unwrap();
    assert!(file2.contains(SENTINEL), "autorizado sí persiste: {file2}");
    assert!(file2.contains("\"autorizado_por_la_persona\":true"), "{file2}");

    let (status, body) = http(&socket, "GET", "/findings");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains(&format!("\"id\":\"{id1}\"")), "{body}");
    assert!(body.contains(&format!("\"id\":\"{id2}\"")), "{body}");
    assert!(!body.contains(SENTINEL), "el listado nunca filtra: {body}");

    // Exportaciones del hallazgo autorizado: JSON y Markdown con
    // identidad/procedencia y marca de contenido autorizado.
    let (status, body) = http(
        &socket,
        "GET",
        &format!("/findings/export?id={id2}&format=json"),
    );
    assert_eq!(status, 200, "{body}");
    assert!(body.contains(SENTINEL), "{body}");
    assert!(body.contains("\"autorizado_por_la_persona\":true"), "{body}");
    assert!(body.contains("\"publicado\":false"), "{body}");
    assert!(body.contains(&format!("\"build\":\"{build}\"")), "{body}");
    let (status, md) = http(
        &socket,
        "GET",
        &format!("/findings/export?id={id2}&format=md"),
    );
    assert_eq!(status, 200, "{md}");
    assert!(md.contains(SENTINEL), "{md}");
    assert!(md.contains("contenido autorizado por la persona"), "{md}");
    assert!(md.contains("No se ha publicado ni se ha abierto ninguna tarea"), "{md}");

    // Exportaciones del hallazgo sin pantalla: sin centinela y con
    // la omisión declarada, en JSON y en Markdown.
    let (status, body) = http(
        &socket,
        "GET",
        &format!("/findings/export?id={id1}&format=json"),
    );
    assert_eq!(status, 200, "{body}");
    assert!(!body.contains(SENTINEL), "{body}");
    assert!(body.contains("\"pantalla\":null"), "{body}");
    let (status, md) = http(
        &socket,
        "GET",
        &format!("/findings/export?id={id1}&format=md"),
    );
    assert_eq!(status, 200, "{md}");
    assert!(!md.contains(SENTINEL), "{md}");
    assert!(md.contains("omitido"), "{md}");

    // CLI: save sin --fragments no envía nada (salida de uso 2);
    // list/show reflejan lo mismo que las rutas.
    let sock_s = socket.to_string_lossy().into_owned();
    let (ok, text) = cli(&["finding", "--socket", &sock_s, "save", "--step", "confirm-folder"]);
    assert!(!ok, "save sin elección debe fallar: {text}");
    assert!(text.contains("--fragments"), "{text}");
    let (ok, text) = cli(&["finding", "--socket", &sock_s, "list"]);
    assert!(ok, "{text}");
    assert!(text.contains(&id1) && text.contains(&id2), "{text}");
    assert!(!text.contains(SENTINEL), "{text}");
    let (ok, text) = cli(&[
        "finding", "--socket", &sock_s, "show", "--id", &id1, "--format", "md",
    ]);
    assert!(ok, "{text}");
    assert!(!text.contains(SENTINEL), "{text}");
    assert!(text.contains("omitido"), "{text}");

    let _ = http(&socket, "DELETE", "/revoke");
    kill_child(&mut serve1);
    let _ = std::fs::remove_file(&socket);

    // Reinicio sin PTY sobre el mismo directorio de datos: todo lo
    // guardado sigue recuperable y borrable; la preview no (409).
    let (socket2, mut serve2) = spawn_serve2(tag, &data);
    let (status, body) = http(&socket2, "GET", "/findings/preview?step=confirm-folder");
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("pty_not_enabled"), "{body}");

    let (status, body) = http(&socket2, "GET", "/findings");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains(&format!("\"id\":\"{id1}\"")), "recuperado tras reinicio: {body}");
    assert!(body.contains(&format!("\"id\":\"{id2}\"")), "{body}");
    assert!(!body.contains(SENTINEL), "{body}");

    let (status, body) = http(
        &socket2,
        "GET",
        &format!("/findings/item?id={id1}"),
    );
    assert_eq!(status, 200, "{body}");
    assert!(!body.contains(SENTINEL), "exclusión respetada tras reinicio: {body}");
    assert!(!body.contains(&proj_s), "criterio excluido tras reinicio: {body}");
    assert!(body.contains("\"created_at_ms\":"), "procedencia: {body}");
    assert!(body.contains("\"mark_ids\":"), "{body}");
    assert!(body.contains("\"instance\":"), "{body}");
    // BEG-053 AC#3: tras reiniciar, el informe conserva la
    // selección y distingue versión de Begira y de la aplicación.
    assert!(body.contains(&format!("\"begira_version\":\"{build}\"")), "{body}");
    assert!(body.contains("\"app_version\":null"), "{body}");

    // Borrado selectivo: el otro hallazgo queda intacto.
    let (status, body) = http(&socket2, "DELETE", &format!("/findings/item?id={id1}"));
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"deleted\":true"), "{body}");
    let (status, body) = http(&socket2, "GET", &format!("/findings/item?id={id1}"));
    assert_eq!(status, 404, "{body}");
    assert!(body.contains("finding_not_found"), "{body}");
    assert!(!data.join(format!("{id1}.json")).exists(), "su fichero desaparece");
    let (status, body) = http(&socket2, "GET", &format!("/findings/item?id={id2}"));
    assert_eq!(status, 200, "{body}");
    assert!(body.contains(SENTINEL), "el otro, intacto con su autorizado: {body}");
    assert!(data.join(format!("{id2}.json")).exists());

    let sock2_s = socket2.to_string_lossy().into_owned();
    let (ok, text) = cli(&["finding", "--socket", &sock2_s, "list"]);
    assert!(ok, "{text}");
    assert!(text.contains(&id2) && !text.contains(&id1), "{text}");

    kill_child(&mut serve2);
    let _ = std::fs::remove_file(&socket2);
    let _ = std::fs::remove_dir_all(&base);
}

const TOCTOU_A: &str = "BEG053-TOCTOU-A-aprobado";
const TOCTOU_B: &str = "BEG053-TOCTOU-B-tras-preview";

fn extract_revision(body: &str) -> String {
    let marker = "\"revision\":\"";
    let start = body
        .find(marker)
        .map(|i| i + marker.len())
        .expect("la preview debe emitir revision");
    let rest = &body[start..];
    let end = rest.find('"').expect("cierre de revision");
    rest[..end].to_string()
}

/// BEG-053 (reproducción TOCTOU): la persona aprueba una preview
/// sobre la pantalla A; la pantalla cambia a B; el guardado con la
/// revisión de A no debe guardar en silencio el contenido B: debe
/// rechazar (409 preview_stale) y no persistir nada. Con una
/// preview nueva sobre B, guardar sí funciona y el fichero
/// contiene B aprobado.
#[test]
fn toctou_screen_change_between_preview_and_save_is_rejected() {
    let tag = "toctou053";
    let base = std::env::temp_dir().join(format!("begira-findings-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let proj = base.join("proyecto");
    let data = base.join("datos");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(proj.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
    let proj = std::fs::canonicalize(&proj).unwrap();
    let proj_s = proj.to_string_lossy().into_owned();

    let socket = std::env::temp_dir()
        .join(format!("begira-findings-{tag}-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&socket);
    let script = format!("printf '{TOCTOU_A}\\n'; sleep 2; printf '{TOCTOU_B}\\n'; sleep 25\n");
    let mut serve = Command::new(bin())
        .arg("serve")
        .arg("--socket")
        .arg(&socket)
        .arg("--retain-secs")
        .arg("30")
        .arg("--pty")
        .arg("--cols")
        .arg("100")
        .arg("--rows")
        .arg("24")
        .arg("--silence-ms")
        .arg("60000")
        .arg("--findings-dir")
        .arg(&data)
        .arg("--")
        .arg("/bin/sh")
        .arg("-c")
        .arg(script)
        .current_dir(&proj)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_socket(&socket);

    let (status, body) = http(
        &socket,
        "POST",
        &format!("/uat/start?journey=locate-project&expected_dir={proj_s}&channel=operator&evidence=screen,notice"),
    );
    assert_eq!(status, 200, "{body}");

    // Preview aprobada sobre A (B aún no está en pantalla).
    wait_screen_contains(&socket, TOCTOU_A);
    let (status, body) = http(
        &socket,
        "GET",
        "/findings/preview?step=confirm-folder&app_version=demo-app-2.3.4",
    );
    assert_eq!(status, 200, "{body}");
    assert!(!body.contains(TOCTOU_A), "preview sin texto libre: {body}");
    assert!(body.contains("\"begira_version\":\"0.1.0\""), "versión Begira: {body}");
    assert!(body.contains("\"app_version\":\"demo-app-2.3.4\""), "versión app: {body}");
    let revision_a = extract_revision(&body);

    // La pantalla cambia entre preview y guardado.
    wait_screen_contains(&socket, TOCTOU_B);

    // Guardar con la revisión de A: rechazado, nada persistido.
    let (status, body) = http(
        &socket,
        "POST",
        &format!(
            "/findings/save?step=confirm-folder&fragments=hechos,pantalla&app_version=demo-app-2.3.4&revision={revision_a}"
        ),
    );
    assert_eq!(status, 409, "guardado obsoleto debe rechazarse: {body}");
    assert!(body.contains("preview_stale"), "{body}");
    let (status, body) = http(&socket, "GET", "/findings");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"count\":0"), "nada guardado tras rechazo: {body}");

    // Nueva aprobación sobre B: guardar funciona y conserva B.
    let (status, body) = http(
        &socket,
        "GET",
        "/findings/preview?step=confirm-folder&app_version=demo-app-2.3.4",
    );
    assert_eq!(status, 200, "{body}");
    let revision_b = extract_revision(&body);
    assert_ne!(revision_a, revision_b, "la pantalla cambió: revisión distinta");
    let (status, body) = http(
        &socket,
        "POST",
        &format!(
            "/findings/save?step=confirm-folder&fragments=hechos,pantalla&app_version=demo-app-2.3.4&revision={revision_b}"
        ),
    );
    assert_eq!(status, 200, "{body}");
    let id = extract_id(&body);
    let file = std::fs::read_to_string(data.join(format!("{id}.json"))).unwrap();
    assert!(file.contains(TOCTOU_B), "contenido aprobado B guardado: {file}");
    assert!(file.contains("\"begira_version\":\"0.1.0\""), "{file}");
    assert!(file.contains("\"app_version\":\"demo-app-2.3.4\""), "{file}");

    let _ = http(&socket, "DELETE", "/revoke");
    kill_child(&mut serve);
    let _ = std::fs::remove_file(&socket);
    let _ = std::fs::remove_dir_all(&base);
}

/// BEG-108: la exportación declara la procedencia completa por
/// separado (`format=procedencia`) sin tocar el artefacto; la
/// contradictoria invalida el hecho al reproducir (`draft`) y
/// se declara con motivo, sin completarla por deducción.
#[test]
fn provenance_verdict_export_draft_gate_and_artefact_intact() {
    fn artefact(id: &str, actor: &str) -> String {
        format!(
            "{{\"schema\":\"begira.finding/1\",\"id\":\"{id}\",\"build\":\"0.1.0\",\"begira_version\":\"0.1.0\",\"app_version\":\"demo-1.0\",\"created_at_ms\":1700000000000,\"instance\":\"begira-1-2-0\",\"journey\":\"locate-project\",\"step_id\":\"confirm-folder\",\"channel\":\"operator\",\"actor\":\"{actor}\",\"medio\":\"terminal\",\"gesto\":\"teclado\",\"silent\":false,\"mark_ids\":[],\"authorized_fragments\":[\"hechos\",\"hipotesis\",\"reproduccion\",\"marcas\"],\"omitted_fragments\":[\"criterio\",\"pantalla\"],\"pantalla_lineas_no_guardadas\":0,\"criterio\":null,\"hechos\":{{\"channel\":\"operator\",\"outcome\":\"failure\",\"attribution\":null,\"reason\":\"awaiting_command\",\"evidence_present\":[],\"evidence_satisfied\":null,\"hints_emitted_before\":null,\"hints_emitted\":0,\"actions_emitted\":0,\"blocked_help_requests\":0,\"minimum_evidence_met\":false}},\"hipotesis\":[],\"reproduccion\":[\"Iniciar el caso\"],\"marcas\":[],\"pantalla\":null,\"informe_local\":true,\"publicado\":false,\"tareas_abiertas\":false}}"
        )
    }
    let data = std::env::temp_dir().join(format!("begira-beg108-data-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    let bueno = "finding-111111-1-0";
    let roto = "finding-222222-1-0";
    std::fs::write(data.join(format!("{bueno}.json")), artefact(bueno, "operator")).unwrap();
    std::fs::write(data.join(format!("{roto}.json")), artefact(roto, "agent")).unwrap();
    let roto_before = std::fs::read(data.join(format!("{roto}.json"))).unwrap();

    let (socket, mut serve) = spawn_serve2("beg108", &data);
    let sock_s = socket.to_string_lossy().into_owned();
    let (status, body) = http(
        &socket,
        "GET",
        &format!("/findings/export?id={bueno}&format=procedencia"),
    );
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"veredicto\":\"completa\""), "caso completo: {body}");
    assert!(body.contains("\"artefacto_intacto\":true"), "{body}");
    let (status, body) = http(
        &socket,
        "GET",
        &format!("/findings/export?id={roto}&format=procedencia"),
    );
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"veredicto\":\"invalida\""), "procedencia rota: {body}");
    assert!(
        body.contains("canal_no_coincide_con_actor_medio_gesto"),
        "motivo declarado: {body}"
    );
    // La CLI reenvía el formato tal cual al mismo export.
    let (ok, out) = cli(&[
        "finding", "--socket", &sock_s, "show", "--id", roto, "--format", "procedencia",
    ]);
    assert!(ok && out.contains("\"veredicto\":\"invalida\""), "show procedencia: {out}");
    kill_child(&mut serve);
    let _ = std::fs::remove_file(&socket);

    // AC3: ni exportar el veredicto ni el resto toca el fichero.
    let roto_after = std::fs::read(data.join(format!("{roto}.json"))).unwrap();
    assert_eq!(roto_before, roto_after, "el artefacto roto queda intacto");

    let proposals = std::env::temp_dir().join(format!("begira-beg108-prop-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&proposals);
    let data_s = data.to_string_lossy().into_owned();
    let prop_s = proposals.to_string_lossy().into_owned();
    // AC2: reproducir el hecho roto se rechaza declarado; sin
    // borrador y con el artefacto intacto.
    let (ok, out) = cli(&[
        "finding", "draft", "--id", roto, "--findings-dir", &data_s, "--proposals-dir", &prop_s,
    ]);
    assert!(!ok, "draft del roto debe fallar: {out}");
    assert!(out.contains("procedencia_invalida"), "declarado: {out}");
    assert!(out.contains("canal_no_coincide_con_actor_medio_gesto"), "{out}");
    let drafts = std::fs::read_dir(&proposals)
        .map(|rd| rd.filter_map(|e| e.ok()).count())
        .unwrap_or(0);
    assert_eq!(drafts, 0, "sin borrador desde procedencia rota");
    assert_eq!(roto_before, std::fs::read(data.join(format!("{roto}.json"))).unwrap());
    // El caso completo sí reproduce.
    let (ok, out) = cli(&[
        "finding", "draft", "--id", bueno, "--findings-dir", &data_s, "--proposals-dir", &prop_s,
    ]);
    assert!(ok, "draft del completo: {out}");
    let drafts = std::fs::read_dir(&proposals)
        .map(|rd| rd.filter_map(|e| e.ok()).count())
        .unwrap_or(0);
    assert_eq!(drafts, 1, "un borrador desde el caso completo");
    let _ = std::fs::remove_dir_all(&proposals);
    let _ = std::fs::remove_dir_all(&data);
}
