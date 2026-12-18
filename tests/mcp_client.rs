//! Integración BEG-021: cliente MCP de recursos autorizados
//! (`begira mcp-query`) contra servidores stub externos reales por
//! stdio (procesos Python separados, `tests/fixtures/mcp_stub.py`).
//!
//! Matriz DoD:
//! - dos servidores de lectura con los **mismos** IDs de objeto y
//!   operación pero ámbitos (instancias) distintos: solo se asocia
//!   el resultado del servidor seleccionado para la instancia
//!   seleccionada; el otro queda sin asociar sin filtrar su motivo;
//! - respuesta malformada (JSON inválido y payload no-JSON): sin
//!   asociación y la sesión de Begira sigue viva;
//! - caída del servidor: fallo declarado, sesión viva;
//! - intento de autoconectar Begira (su propio servidor MCP y una
//!   identidad `begira`): rechazado;
//! - el cliente jamás pide catálogos (`tools/*`, `resources/list`):
//!   el log de métodos del stub lo acredita línea a línea.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn stub() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcp_stub.py")
}

fn test_socket(tag: &str) -> PathBuf {
    let p = std::env::temp_dir()
        .join(format!("begira-mcpclient-{tag}-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&p);
    p
}

fn log_path(tag: &str) -> PathBuf {
    let p = std::env::temp_dir()
        .join(format!("begira-mcpclient-{tag}-{}.log", std::process::id()));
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

fn spawn_serve(socket: &Path) -> Child {
    Command::new(bin())
        .arg("serve")
        .arg("--socket")
        .arg(socket)
        .arg("--retain-secs")
        .arg("30")
        .arg("--")
        .args(["/bin/sleep", "10"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

fn cleanup_serve(socket: &Path, serve: &mut Child) {
    let _ = http(socket, "DELETE", "/revoke");
    let _ = serve.wait();
    let _ = std::fs::remove_file(socket);
}

/// Siembra un 202 visible (`accepted`) para `op-9`/`inst-1`: el
/// rechazo, cuando se asocie, aportará el motivo que falta.
fn seed_accepted(socket: &Path) {
    let (status, body) = http(
        socket,
        "POST",
        "/domain/facts?instance=inst-1&operation=op-9&kind=accepted",
    );
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"attributed\":true"), "{body}");
}

fn session_alive(socket: &Path) {
    let (status, body) = http(socket, "GET", "/status");
    assert_eq!(status, 200, "sesión viva tras el fallo: {status} {body}");
}

fn operation_body(socket: &Path) -> String {
    let (status, body) = http(
        socket,
        "GET",
        "/domain/operations?instance=inst-1&operation=op-9",
    );
    assert_eq!(status, 200, "{body}");
    body
}

/// Ejecuta `begira mcp-query` como proceso separado con el comando
/// de servidor dado tras `--` y devuelve su salida.
fn run_query(
    socket: &Path,
    server_id: &str,
    expect_name: &str,
    expect_version: &str,
    instance: &str,
    server_cmd: &[&str],
) -> Output {
    let out = Command::new(bin())
        .arg("mcp-query")
        .arg("--socket")
        .arg(socket)
        .arg("--server-id")
        .arg(server_id)
        .arg("--expect-name")
        .arg(expect_name)
        .arg("--expect-version")
        .arg(expect_version)
        .arg("--resource")
        .arg("app://rejections/op-9")
        .arg("--instance")
        .arg(instance)
        .arg("--object")
        .arg("obj-9")
        .arg("--operation")
        .arg("op-9")
        .arg("--timeout-ms")
        .arg("3000")
        .arg("--")
        .args(server_cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    out
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stub_cmd(extra: &[String]) -> Vec<String> {
    let mut cmd = vec![
        "python3".to_string(),
        stub().to_string_lossy().into_owned(),
    ];
    cmd.extend(extra.iter().cloned());
    cmd
}

fn exit_code(out: &Output) -> i32 {
    out.status.code().unwrap_or(-1)
}

#[test]
fn two_read_servers_same_object_scopes_associate_only_the_selected() {
    // DoD: mismo `object`/`operation` en ambos servidores, ámbitos
    // distintos (inst-1 / inst-2). Asociar exige la tripleta exacta
    // del servidor seleccionado.
    let socket = test_socket("dos");
    let mut serve = spawn_serve(&socket);
    wait_socket(&socket);
    seed_accepted(&socket);

    let log_a = log_path("dos-a");
    let log_b = log_path("dos-b");
    let cmd_a = stub_cmd(&[
        "name=scope-svc".into(),
        "version=1.0".into(),
        "scope=inst-1".into(),
        "motive=motivo-alpha-inst1".into(),
        "code=E_ALPHA".into(),
        format!("log={}", log_a.display()),
    ]);
    let cmd_b = stub_cmd(&[
        "name=scope-svc".into(),
        "version=1.0".into(),
        "scope=inst-2".into(),
        "motive=motivo-beta-inst2".into(),
        "code=E_BETA".into(),
        format!("log={}", log_b.display()),
    ]);
    let refs_a: Vec<&str> = cmd_a.iter().map(|s| s.as_str()).collect();
    let refs_b: Vec<&str> = cmd_b.iter().map(|s| s.as_str()).collect();

    // AC#1+#2: seleccionado el servidor A para inst-1 → asociado,
    // filtrado y con procedencia; el hecho entra en la sesión.
    let out = run_query(&socket, "srv-a", "scope-svc", "1.0", "inst-1", &refs_a);
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 0, "{body}");
    assert!(body.contains("\"associated\":true"), "{body}");
    assert!(body.contains("\"forwarded\":true"), "{body}");
    assert!(body.contains("\"motive\":\"motivo-alpha-inst1\""), "{body}");
    assert!(body.contains("\"code\":\"E_ALPHA\""), "{body}");
    assert!(body.contains("\"server_id\":\"srv-a\""), "{body}");
    assert!(body.contains("\"server_name\":\"scope-svc\""), "{body}");
    assert!(body.contains("\"resource_uri\":\"app://rejections/op-9\""), "{body}");
    assert!(body.contains("\"instance\":\"inst-1\""), "{body}");
    assert!(body.contains("\"object\":\"obj-9\""), "{body}");
    assert!(body.contains("\"operation\":\"op-9\""), "{body}");
    assert!(body.contains("\"protocol_version\":\"2025-06-18\""), "{body}");
    // Filtro cerrado: los valores ajenos no salen; solo sus nombres.
    assert!(!body.contains("no-debe-salir"), "{body}");
    assert!(!body.contains("evil-tool"), "{body}");
    assert!(body.contains("\"secret_token\""), "{body}");
    assert!(body.contains("\"internal_debug\""), "{body}");
    assert!(body.contains("\"tools_hint\""), "{body}");

    // AC#3: ningún catálogo ajeno se pidió ni se publicó. El stub
    // solo vio initialize + initialized + resources/read.
    let methods_a = std::fs::read_to_string(&log_a).unwrap();
    assert_eq!(
        methods_a.lines().collect::<Vec<_>>(),
        vec!["initialize", "notifications/initialized", "resources/read"],
        "métodos vistos por A: {methods_a}"
    );

    // El rechazo asociado deja la operación en conflicto explícito
    // (202 visible + rechazo, BEG-015), con 2 hechos.
    let op = operation_body(&socket);
    assert!(op.contains("\"state\":\"conflict\""), "{op}");
    assert!(op.contains("\"kind\":\"accepted\""), "{op}");
    assert!(op.contains("\"kind\":\"rejected\""), "{op}");

    // Mismo objeto, otro ámbito: seleccionar B esperando inst-1 NO
    // asocia (instance_mismatch) y su motivo no se filtra al hecho.
    let out = run_query(&socket, "srv-b", "scope-svc", "1.0", "inst-1", &refs_b);
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 1, "{body}");
    assert!(body.contains("\"associated\":false"), "{body}");
    assert!(body.contains("\"reason\":\"instance_mismatch\""), "{body}");
    assert!(body.contains("\"got\":\"inst-2\""), "{body}");
    assert!(!body.contains("motivo-beta-inst2"), "{body}");
    let methods_b = std::fs::read_to_string(&log_b).unwrap();
    assert!(!methods_b.contains("tools/"), "sin tools/*: {methods_b}");
    assert!(!methods_b.contains("resources/list"), "sin resources/list: {methods_b}");

    // La sesión no ganó hecho alguno del servidor no seleccionado.
    let op = operation_body(&socket);
    assert_eq!(op.matches("\"kind\":\"").count(), 2, "{op}");
    assert!(op.contains("\"state\":\"conflict\""), "{op}");

    // Seleccionar B con su ámbito declara una operación distinta:
    // se asocia solo en inst-2 (otra clave de correlación).
    let out = run_query(&socket, "srv-b", "scope-svc", "1.0", "inst-2", &refs_b);
    let body = stdout(&out);
    // La asociación es correcta, pero el reenvío va a inst-2/op-9…
    // sigue siendo 200: el supervisor crea esa operación.
    assert_eq!(exit_code(&out), 0, "{body}");
    assert!(body.contains("\"motive\":\"motivo-beta-inst2\""), "{body}");
    assert!(body.contains("\"server_id\":\"srv-b\""), "{body}");
    let (status, body) = http(
        &socket,
        "GET",
        "/domain/operations?instance=inst-2&operation=op-9",
    );
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"state\":\"rejected\""), "{body}");

    cleanup_serve(&socket, &mut serve);
}

#[test]
fn malformed_responses_keep_session_alive_and_associate_nothing() {
    let socket = test_socket("mal");
    let mut serve = spawn_serve(&socket);
    wait_socket(&socket);
    seed_accepted(&socket);

    // Línea ilegible como respuesta a resources/read.
    let cmd = stub_cmd(&["malformed=read".into()]);
    let refs: Vec<&str> = cmd.iter().map(|s| s.as_str()).collect();
    let out = run_query(&socket, "srv-a", "scope-svc", "1.0", "inst-1", &refs);
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 1, "{body}");
    assert!(body.contains("\"associated\":false"), "{body}");
    assert!(body.contains("\"reason\":\"malformed_response\""), "{body}");
    assert!(body.contains("\"detail\":\"invalid_json\""), "{body}");
    assert!(body.contains("\"phase\":\"read\""), "{body}");
    session_alive(&socket);
    let op = operation_body(&socket);
    assert!(op.contains("\"state\":\"pending\""), "{op}");
    assert_eq!(op.matches("\"kind\":\"").count(), 1, "{op}");

    // Payload en texto plano (no JSON_objeto): igual de declarado.
    let cmd = stub_cmd(&["malformed=text".into()]);
    let refs: Vec<&str> = cmd.iter().map(|s| s.as_str()).collect();
    let out = run_query(&socket, "srv-a", "scope-svc", "1.0", "inst-1", &refs);
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 1, "{body}");
    assert!(body.contains("\"detail\":\"payload_not_json_object\""), "{body}");
    session_alive(&socket);
    let op = operation_body(&socket);
    assert!(op.contains("\"state\":\"pending\""), "{op}");

    cleanup_serve(&socket, &mut serve);
}

#[test]
fn server_down_is_declared_failure_and_session_survives() {
    // AC#3: caída (proceso que muere al instante; comando
    // inexistente) = hecho declarado, jamás éxito inventado.
    let socket = test_socket("down");
    let mut serve = spawn_serve(&socket);
    wait_socket(&socket);
    seed_accepted(&socket);

    for cmd in [
        vec!["/bin/false"],
        vec!["/definitivamente/no-existe-xyz"],
    ] {
        let out = run_query(&socket, "srv-a", "scope-svc", "1.0", "inst-1", &cmd);
        let body = stdout(&out);
        assert_eq!(exit_code(&out), 1, "{body}");
        assert!(body.contains("\"outcome\":\"failed\""), "{body}");
        assert!(body.contains("\"reason\":\"server_unavailable\""), "{body}");
        session_alive(&socket);
    }
    let op = operation_body(&socket);
    assert!(op.contains("\"state\":\"pending\""), "{op}");
    assert_eq!(op.matches("\"kind\":\"").count(), 1, "{op}");

    cleanup_serve(&socket, &mut serve);
}

#[test]
fn self_connection_is_refused_in_all_forms() {
    // AC#3 (anti-bucle): ni el servidor MCP propio de BEG-020, ni una
    // identidad `begira`, ni esperar a `begira` son un destino válido.
    let socket = test_socket("self");
    let mut serve = spawn_serve(&socket);
    wait_socket(&socket);
    seed_accepted(&socket);

    // (a) El comando declarado ES el propio binario Begira sirviendo
    // su MCP sobre este mismo socket: rechazo antes de conectar.
    let self_cmd = vec![
        bin().to_string_lossy().into_owned(),
        "mcp".into(),
        "--socket".into(),
        socket.to_string_lossy().into_owned(),
    ];
    let refs: Vec<&str> = self_cmd.iter().map(|s| s.as_str()).collect();
    let out = run_query(&socket, "srv-a", "scope-svc", "1.0", "inst-1", &refs);
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 1, "{body}");
    assert!(body.contains("\"reason\":\"self_connection_refused\""), "{body}");

    // (b) Un stub que se declara `begira` en serverInfo: cortado.
    let cmd = stub_cmd(&["name=begira".into(), "version=0.1.0".into()]);
    let refs: Vec<&str> = cmd.iter().map(|s| s.as_str()).collect();
    let out = run_query(&socket, "srv-a", "scope-svc", "1.0", "inst-1", &refs);
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 1, "{body}");
    assert!(body.contains("\"reason\":\"self_connection_refused\""), "{body}");
    assert!(body.contains("\"got_name\":\"begira\""), "{body}");

    // (c) Esperar identidad begira: rechazo sin conectar siquiera
    // (el log del stub debe seguir sin existir).
    let log = log_path("self-c");
    let cmd = stub_cmd(&[format!("log={}", log.display())]);
    let refs: Vec<&str> = cmd.iter().map(|s| s.as_str()).collect();
    let out = run_query(&socket, "srv-a", "begira", "0.1.0", "inst-1", &refs);
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 1, "{body}");
    assert!(body.contains("\"reason\":\"self_connection_refused\""), "{body}");
    assert!(!log.exists(), "no se debió conectar al stub");

    session_alive(&socket);
    let op = operation_body(&socket);
    assert!(op.contains("\"state\":\"pending\""), "{op}");

    cleanup_serve(&socket, &mut serve);
}

#[test]
fn wrong_server_identity_stays_unassociated() {
    // Otro servidor responde donde se esperaba el seleccionado:
    // identidad distinta → sin asociar, sesión intacta.
    let socket = test_socket("ident");
    let mut serve = spawn_serve(&socket);
    wait_socket(&socket);
    seed_accepted(&socket);

    let cmd = stub_cmd(&[
        "name=other-svc".into(),
        "version=9".into(),
        "motive=no-debe-asociarse".into(),
    ]);
    let refs: Vec<&str> = cmd.iter().map(|s| s.as_str()).collect();
    let out = run_query(&socket, "srv-a", "scope-svc", "1.0", "inst-1", &refs);
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 1, "{body}");
    assert!(body.contains("\"reason\":\"server_identity_mismatch\""), "{body}");
    assert!(body.contains("\"got_name\":\"other-svc\""), "{body}");
    assert!(!body.contains("no-debe-asociarse"), "{body}");
    session_alive(&socket);
    let op = operation_body(&socket);
    assert!(op.contains("\"state\":\"pending\""), "{op}");

    cleanup_serve(&socket, &mut serve);
}

#[test]
fn provenance_survives_client_exit_with_same_local_id_producers() {
    // BEG-061 (DoD): dos productores con el MISMO id local (`srv`)
    // pero emisores completos distintos (svc-a / svc-b) confirman
    // por MCP la misma operación; al terminar cada cliente, la
    // consulta de sesión conserva por hecho emisor, recurso y
    // motivo autorizado, con ambos productores separados. Un caso
    // sin coincidencia (ámbito distinto) y una respuesta ambigua
    // (dos contenidos) quedan sin asociar en la sesión, declarados,
    // sin filtrar sus motivos a la operación.
    let socket = test_socket("prov");
    let mut serve = spawn_serve(&socket);
    wait_socket(&socket);
    seed_accepted(&socket);

    let cmd_a = stub_cmd(&[
        "name=svc-a".into(),
        "version=1.0".into(),
        "scope=inst-1".into(),
        "motive=motivo-alpha".into(),
        "code=E_ALPHA".into(),
    ]);
    let cmd_b = stub_cmd(&[
        "name=svc-b".into(),
        "version=1.0".into(),
        "scope=inst-1".into(),
        "motive=motivo-beta".into(),
        "code=E_BETA".into(),
    ]);
    let refs_a: Vec<&str> = cmd_a.iter().map(|s| s.as_str()).collect();
    let refs_b: Vec<&str> = cmd_b.iter().map(|s| s.as_str()).collect();

    // Mismo id local `srv` en ambos clientes (procesos que ya
    // terminaron al volver cada llamada).
    let out = run_query(&socket, "srv", "svc-a", "1.0", "inst-1", &refs_a);
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 0, "{body}");
    assert!(body.contains("\"motive\":\"motivo-alpha\""), "{body}");
    let out = run_query(&socket, "srv", "svc-b", "1.0", "inst-1", &refs_b);
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 0, "{body}");
    assert!(body.contains("\"motive\":\"motivo-beta\""), "{body}");

    // AC#1+#2: sin cliente vivo, la sesión sabe de qué recurso y
    // emisor procede cada confirmación, con su motivo autorizado.
    let op = operation_body(&socket);
    assert!(op.contains("\"state\":\"conflict\""), "{op}");
    assert_eq!(op.matches("\"kind\":\"").count(), 3, "{op}");
    assert!(op.contains("\"server_id\":\"srv\""), "{op}");
    assert!(op.contains("\"server_name\":\"svc-a\""), "{op}");
    assert!(op.contains("\"server_name\":\"svc-b\""), "{op}");
    assert!(op.contains("\"resource_uri\":\"app://rejections/op-9\""), "{op}");
    assert!(op.contains("\"motive\":\"motivo-alpha\""), "{op}");
    assert!(op.contains("\"motive\":\"motivo-beta\""), "{op}");
    assert!(!op.contains("no-debe-salir"), "{op}");

    // AC#3 sin coincidencia: otro ámbito no asocia; queda sin
    // atribuir en la sesión con su procedencia, sin su motivo.
    let cmd_c = stub_cmd(&[
        "name=svc-a".into(),
        "version=1.0".into(),
        "scope=inst-2".into(),
        "motive=motivo-gamma-secreto".into(),
    ]);
    let refs_c: Vec<&str> = cmd_c.iter().map(|s| s.as_str()).collect();
    let out = run_query(&socket, "srv", "svc-a", "1.0", "inst-1", &refs_c);
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 1, "{body}");
    assert!(body.contains("\"reason\":\"instance_mismatch\""), "{body}");
    assert!(!body.contains("motivo-gamma-secreto"), "{body}");
    let (status, snap) = http(&socket, "GET", "/domain/operations");
    assert_eq!(status, 200, "{snap}");
    assert!(snap.contains("\"reason\":\"provenance_mismatch\""), "{snap}");
    assert!(snap.contains("\"server_name\":\"svc-a\""), "{snap}");
    assert!(!snap.contains("motivo-gamma-secreto"), "{snap}");
    let op = operation_body(&socket);
    assert_eq!(op.matches("\"kind\":\"").count(), 3, "{op}");

    // AC#3 ambigua: dos contenidos a la vez no se asocian; la
    // sesión lo declara sin atribuir y sin ninguno de sus motivos.
    let cmd_d = stub_cmd(&[
        "name=svc-a".into(),
        "version=1.0".into(),
        "scope=inst-1".into(),
        "motive=motivo-delta".into(),
        "malformed=ambiguous".into(),
    ]);
    let refs_d: Vec<&str> = cmd_d.iter().map(|s| s.as_str()).collect();
    let out = run_query(&socket, "srv", "svc-a", "1.0", "inst-1", &refs_d);
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 1, "{body}");
    assert!(body.contains("\"reason\":\"ambiguous_response\""), "{body}");
    assert!(!body.contains("motivo-delta"), "{body}");
    let (status, snap) = http(&socket, "GET", "/domain/operations");
    assert_eq!(status, 200, "{snap}");
    assert!(snap.contains("\"reason\":\"ambiguous_emitter\""), "{snap}");
    assert!(!snap.contains("motivo-delta"), "{snap}");
    let op = operation_body(&socket);
    assert_eq!(op.matches("\"kind\":\"").count(), 3, "{op}");
    session_alive(&socket);

    cleanup_serve(&socket, &mut serve);
}
