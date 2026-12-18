//! Integración BEG-023: cliente ACP v1 (`begira acp`) contra un
//! agente stub real por stdio (proceso Python separado,
//! `tests/fixtures/acp_stub.py`), con una sesión Begira viva por
//! socket Unix para acreditar que el HTTP sigue disponible.
//!
//! Matriz DoD:
//! - agente compatible: negociación v1, propuesta visible, petición
//!   de permiso presentada y **no** auto-aprobada (por defecto se
//!   deniega; solo el flag explícito de la persona permite una vez),
//!   resultado distinguible;
//! - cancelación: `session/cancel` detiene al agente y ningún turno
//!   nuevo se inicia automáticamente (un solo `session/prompt` en el
//!   log del stub);
//! - agente incompatible (`protocolVersion` ≠ 1): degradación
//!   declarada sin sesión a medias y sesión HTTP intacta;
//! - contexto MCP acotado solo con declaración mutua;
//! - capacidades externas declaradas: límite visible y ningún
//!   observador estricto; `fs/*` del agente rechazado sin leer nada.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn stub() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/acp_stub.py")
}

fn test_socket(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("begira-acp-{tag}-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&p);
    p
}

fn log_path(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("begira-acp-{tag}-{}.log", std::process::id()));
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

fn session_alive(socket: &Path) {
    let (status, body) = http(socket, "GET", "/status");
    assert_eq!(status, 200, "sesión HTTP viva: {status} {body}");
    assert!(body.contains("\"state\":\"running\""), "{body}");
}

fn stub_cmd(extra: &[String]) -> Vec<String> {
    let mut cmd = vec!["python3".to_string(), stub().to_string_lossy().into_owned()];
    cmd.extend(extra.iter().cloned());
    cmd
}

/// Ejecuta `begira acp` como proceso separado. `flags` son las
/// opciones del cliente (sin `--`); el comando del agente va tras él.
fn run_acp(flags: &[&str], agent_cmd: &[String]) -> Output {
    let mut cmd = Command::new(bin());
    cmd.arg("acp")
        .args(flags)
        .arg("--prompt")
        .arg("explica el fallo")
        .arg("--timeout-ms")
        .arg("5000")
        .arg("--");
    cmd.args(agent_cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd.output().unwrap()
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn exit_code(out: &Output) -> i32 {
    out.status.code().unwrap_or(-1)
}

/// La línea JSONL con el `kind` dado (p. ej. `final` o `negotiation`).
fn line_with(out_text: &str, kind: &str) -> String {
    out_text
        .lines()
        .find(|l| l.contains(&format!("\"kind\":\"{kind}\"")))
        .unwrap_or_else(|| panic!("sin línea kind={kind} en:\n{out_text}"))
        .to_string()
}

fn read_log(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

#[test]
fn compatible_turn_presents_three_classes_and_denies_permission_by_default() {
    // AC#1+#2: negociación v1, propuesta visible, permiso presentado
    // y denegado por defecto, resultado distinguible.
    let socket = test_socket("turno");
    let mut serve = spawn_serve(&socket);
    wait_socket(&socket);
    session_alive(&socket);

    let log = log_path("turno");
    let out = run_acp(
        &["--socket", socket.to_string_lossy().as_ref()],
        &stub_cmd(&[format!("log={}", log.display())]),
    );
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 0, "{body}");

    let negotiation = line_with(&body, "negotiation");
    assert!(negotiation.contains("\"compatible\":true"), "{negotiation}");
    // BEG-054: sin declaración el alcance es desconocido, nunca estricto.
    assert!(
        negotiation.contains("\"strict_observer\":false"),
        "{negotiation}"
    );
    assert!(
        negotiation.contains("\"observer_scope\":\"unknown\""),
        "{negotiation}"
    );
    assert!(
        negotiation.contains("\"external_declaration\":\"absent\""),
        "{negotiation}"
    );
    assert!(
        negotiation.contains("\"fs_read_text_file\":false"),
        "{negotiation}"
    );
    assert!(
        negotiation.contains("\"reason\":\"not_requested_by_person\""),
        "{negotiation}"
    );

    // Clase propuesta: el texto del agente, como propuesta.
    assert!(
        body.contains("\"class\":\"proposal\"")
            && body.contains("Explico: el fallo viene de la sonda."),
        "{body}"
    );
    assert!(body.contains("\"kind\":\"tool_call\""), "{body}");

    // Clase permiso: presentada, jamás auto-aprobada ni ejecutada
    // por Begira; por defecto se responde reject_once.
    assert!(body.contains("\"class\":\"permission_request\""), "{body}");
    assert!(body.contains("\"auto_approved\":false"), "{body}");
    assert!(body.contains("\"decision\":\"rejected_once\""), "{body}");
    assert!(
        body.contains("\"decision_source\":\"person_default_deny_policy\""),
        "{body}"
    );
    assert!(
        body.contains("\"selected_option_id\":\"reject-1\""),
        "{body}"
    );
    assert!(body.contains("\"selected_kind\":\"reject_once\""), "{body}");
    assert!(body.contains("\"executed_by_begira\":false"), "{body}");
    assert!(
        !body.contains("\"selected_option_id\":\"always-1\""),
        "{body}"
    );
    assert!(!body.contains("\"decision\":\"allowed_once\""), "{body}");

    // Clase resultado: desenlace del turno, y sin turno nuevo.
    assert!(body.contains("\"class\":\"result\""), "{body}");
    assert!(body.contains("\"kind\":\"turn_outcome\""), "{body}");
    assert!(body.contains("\"stop_reason\":\"end_turn\""), "{body}");
    let fin = line_with(&body, "final");
    assert!(fin.contains("\"state\":\"completed\""), "{fin}");
    assert!(fin.contains("\"turns_sent\":1"), "{fin}");
    assert!(fin.contains("\"new_turn_started\":false"), "{fin}");
    assert!(
        fin.contains("\"http_session\":\"unaffected_by_this_client\""),
        "{fin}"
    );

    // En el alambre: solo initialize/session-new/session-prompt y la
    // respuesta de permiso denegando; mcpServers vacío sin petición.
    let log_body = read_log(&log);
    assert_eq!(
        log_body
            .lines()
            .filter(|l| !l.starts_with("session_new_") && !l.starts_with("permission_"))
            .collect::<Vec<_>>(),
        vec!["initialize", "session/new", "session/prompt"],
        "log: {log_body}"
    );
    assert!(log_body.contains("session_new_mcpServers=[]"), "{log_body}");
    assert!(
        log_body.contains("permission_outcome=selected option=reject-1"),
        "{log_body}"
    );
    assert!(!log_body.contains("fs/"), "sin fs del cliente: {log_body}");
    assert!(!log_body.contains("terminal/"), "sin terminal: {log_body}");

    session_alive(&socket);
    cleanup_serve(&socket, &mut serve);
}

#[test]
fn explicit_allow_once_flag_selects_allow_once_and_result_is_presented() {
    // Decisión humana explícita (flag de la persona): se selecciona
    // allow_once — jamás allow_always — y el resultado de la
    // herramienta llega como clase result.
    let log = log_path("allow");
    let out = run_acp(
        &["--permission", "allow-once"],
        &stub_cmd(&[format!("log={}", log.display())]),
    );
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 0, "{body}");
    assert!(body.contains("\"decision\":\"allowed_once\""), "{body}");
    assert!(
        body.contains("\"decision_source\":\"person_explicit_allow_once_flag\""),
        "{body}"
    );
    assert!(
        body.contains("\"selected_option_id\":\"allow-1\""),
        "{body}"
    );
    assert!(
        body.contains("\"class\":\"result\",\"kind\":\"tool_call_update\""),
        "{body}"
    );
    assert!(body.contains("salida de la prueba"), "{body}");
    assert!(
        !body.contains("\"selected_option_id\":\"always-1\""),
        "{body}"
    );
    let log_body = read_log(&log);
    assert!(
        log_body.contains("permission_outcome=selected option=allow-1"),
        "{log_body}"
    );
}

#[test]
fn cancel_stops_the_agent_and_starts_no_new_turn() {
    // AC#2: cancelar detiene el turno y ningún turno nuevo se
    // inicia automáticamente: un solo session/prompt en el log.
    let log = log_path("cancel");
    let out = run_acp(
        &["--cancel-after-ms", "400"],
        &stub_cmd(&["mode=cancel".into(), format!("log={}", log.display())]),
    );
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 3, "{body}");
    assert!(
        body.contains("\"class\":\"proposal\"") && body.contains("Trabajando en la explicación"),
        "{body}"
    );
    assert!(body.contains("\"kind\":\"cancel_requested\""), "{body}");
    assert!(body.contains("\"stop_reason\":\"cancelled\""), "{body}");
    let fin = line_with(&body, "final");
    assert!(fin.contains("\"state\":\"cancelled\""), "{fin}");
    assert!(fin.contains("\"cancelled_requested\":true"), "{fin}");
    assert!(fin.contains("\"turns_sent\":1"), "{fin}");
    assert!(fin.contains("\"new_turn_started\":false"), "{fin}");

    let log_body = read_log(&log);
    assert_eq!(
        log_body.lines().filter(|l| *l == "session/prompt").count(),
        1,
        "un solo prompt, sin turno automático nuevo: {log_body}"
    );
    assert_eq!(
        log_body.lines().filter(|l| *l == "session/cancel").count(),
        1,
        "{log_body}"
    );
}

#[test]
fn incompatible_agent_degrades_cleanly_and_http_session_survives() {
    // AC#3 + DoD: protocolVersion distinta de 1 → degradación
    // declarada, sin session/new a medias, HTTP de Begira viva.
    let socket = test_socket("incompat");
    let mut serve = spawn_serve(&socket);
    wait_socket(&socket);
    session_alive(&socket);

    let log = log_path("incompat");
    let out = run_acp(
        &["--socket", socket.to_string_lossy().as_ref()],
        &stub_cmd(&["protocol=2".into(), format!("log={}", log.display())]),
    );
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 1, "{body}");
    let negotiation = line_with(&body, "negotiation");
    assert!(negotiation.contains("\"got\":2"), "{negotiation}");
    assert!(
        negotiation.contains("\"compatible\":false"),
        "{negotiation}"
    );
    let fin = line_with(&body, "final");
    assert!(fin.contains("\"state\":\"degraded\""), "{fin}");
    assert!(
        fin.contains("\"reason\":\"incompatible_protocol_version\""),
        "{fin}"
    );
    assert!(fin.contains("\"expected\":1"), "{fin}");
    assert!(fin.contains("\"got\":2"), "{fin}");
    assert!(fin.contains("\"turns_sent\":0"), "{fin}");
    assert!(
        fin.contains("\"strict_observer\":false"),
        "un incompatible no se ofrece como observador estricto: {fin}"
    );
    assert!(
        fin.contains("\"http_session\":\"unaffected_by_this_client\""),
        "{fin}"
    );
    let log_body = read_log(&log);
    assert_eq!(
        log_body.lines().collect::<Vec<_>>(),
        vec!["initialize"],
        "sin modo ACP a medias (ni session/new): {log_body}"
    );
    session_alive(&socket);

    // Agente caído/inexistente: no disponible declarado, HTTP viva.
    for cmd in [
        vec!["/bin/false".to_string()],
        vec!["/definitivamente/no-existe-xyz".to_string()],
    ] {
        let out = run_acp(&["--socket", socket.to_string_lossy().as_ref()], &cmd);
        let body = stdout(&out);
        assert_eq!(exit_code(&out), 1, "{body}");
        let fin = line_with(&body, "final");
        assert!(fin.contains("\"state\":\"unavailable\""), "{fin}");
        assert!(fin.contains("\"reason\":\"agent_unavailable\""), "{fin}");
        session_alive(&socket);
    }

    cleanup_serve(&socket, &mut serve);
}

#[test]
fn mcp_context_only_when_mutually_declared() {
    // AC#1: contexto MCP acotado (superficie BEG-020 por stdio) solo
    // si la persona lo pide con --socket Y el agente lo declara
    // compatible; en cualquier otro caso, ACP sin contexto MCP.
    let socket = test_socket("mcpctx");
    let mut serve = spawn_serve(&socket);
    wait_socket(&socket);
    let sock = socket.to_string_lossy().into_owned();

    // (a) Mutuo: se ofrece exactamente un servidor stdio `begira`.
    let log = log_path("mcpctx-si");
    let out = run_acp(
        &[
            "--socket",
            socket.to_string_lossy().as_ref(),
            "--with-mcp-context",
        ],
        &stub_cmd(&["mcp_context=1".into(), format!("log={}", log.display())]),
    );
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 0, "{body}");
    let negotiation = line_with(&body, "negotiation");
    assert!(negotiation.contains("\"offered\":true"), "{negotiation}");
    assert!(
        negotiation.contains("\"reason\":\"mutually_declared\""),
        "{negotiation}"
    );
    assert!(
        negotiation.contains("\"server_name\":\"begira\""),
        "{negotiation}"
    );
    let log_body = read_log(&log);
    let servers_line = log_body
        .lines()
        .find(|l| l.starts_with("session_new_mcpServers="))
        .unwrap_or_else(|| panic!("sin mcpServers en log: {log_body}"));
    assert!(
        servers_line.contains("\"name\": \"begira\""),
        "{servers_line}"
    );
    assert!(servers_line.contains("\"mcp\""), "{servers_line}");
    assert!(servers_line.contains("--socket"), "{servers_line}");
    assert!(servers_line.contains(&sock), "{servers_line}");
    // Jamás transporte experimental MCP-sobre-ACP (http/sse).
    assert!(!servers_line.contains("\"http\""), "{servers_line}");
    assert!(!servers_line.contains("\"sse\""), "{servers_line}");
    assert!(!servers_line.contains("\"url\""), "{servers_line}");

    // (b) La persona pide, el agente no declara: ACP sin contexto.
    let log = log_path("mcpctx-noagente");
    let out = run_acp(
        &[
            "--socket",
            socket.to_string_lossy().as_ref(),
            "--with-mcp-context",
        ],
        &stub_cmd(&[format!("log={}", log.display())]),
    );
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 0, "{body}");
    let negotiation = line_with(&body, "negotiation");
    assert!(negotiation.contains("\"offered\":false"), "{negotiation}");
    assert!(
        negotiation.contains("\"reason\":\"agent_did_not_declare_mcp_context_compatibility\""),
        "{negotiation}"
    );
    let log_body = read_log(&log);
    assert!(log_body.contains("session_new_mcpServers=[]"), "{log_body}");

    // (c) El agente declara, la persona no pide: sin contexto.
    let log = log_path("mcpctx-nopersona");
    let out = run_acp(
        &["--socket", socket.to_string_lossy().as_ref()],
        &stub_cmd(&["mcp_context=1".into(), format!("log={}", log.display())]),
    );
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 0, "{body}");
    let negotiation = line_with(&body, "negotiation");
    assert!(
        negotiation.contains("\"reason\":\"not_requested_by_person\""),
        "{negotiation}"
    );
    let log_body = read_log(&log);
    assert!(log_body.contains("session_new_mcpServers=[]"), "{log_body}");

    session_alive(&socket);
    cleanup_serve(&socket, &mut serve);
}

#[test]
fn external_capabilities_are_not_offered_as_strict_observer() {
    // AC#3: el agente declara capacidades externas no aisladas →
    // límite visible y strict_observer=false (el turno aún ocurre).
    let log = log_path("externo");
    let out = run_acp(
        &[],
        &stub_cmd(&[
            "external=terminal,filesystem".into(),
            format!("log={}", log.display()),
        ]),
    );
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 0, "{body}");
    let negotiation = line_with(&body, "negotiation");
    assert!(
        negotiation.contains("\"strict_observer\":false"),
        "{negotiation}"
    );
    assert!(
        negotiation.contains("\"declared_external_capabilities\":[\"terminal\",\"filesystem\"]"),
        "{negotiation}"
    );
    assert!(
        negotiation.contains("agent_external_capability_not_isolated:terminal"),
        "{negotiation}"
    );
    assert!(
        negotiation.contains("agent_external_capability_not_isolated:filesystem"),
        "{negotiation}"
    );
    // BEG-054 AC#2: límite identificado y lectura Begira ofrecida.
    assert!(
        negotiation.contains("\"observer_scope\":\"declared_external_capabilities\""),
        "{negotiation}"
    );
    assert!(
        negotiation.contains(
            "\"reading_alternative\":\"acp_proposal_result_presentation_with_permission_gating\""
        ),
        "{negotiation}"
    );
    let fin = line_with(&body, "final");
    assert!(fin.contains("\"strict_observer\":false"), "{fin}");
    assert!(fin.contains("\"state\":\"completed\""), "{fin}");
}

#[test]
fn absent_empty_and_verified_declarations_are_distinguished() {
    // BEG-054: ausencia ≠ vacío explícito ≠ garantía verificada.
    // (a) Ausente: desconocido, nunca estricto, también en permisos.
    let out = run_acp(
        &[],
        &stub_cmd(&[format!("log={}", log_path("b54-ausente").display())]),
    );
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 0, "{body}");
    let negotiation = line_with(&body, "negotiation");
    assert!(
        negotiation.contains("\"strict_observer\":false"),
        "{negotiation}"
    );
    assert!(
        negotiation.contains("\"observer_scope\":\"unknown\""),
        "{negotiation}"
    );
    assert!(
        negotiation.contains("\"external_declaration\":\"absent\""),
        "{negotiation}"
    );
    assert!(
        negotiation.contains("agent_external_capabilities_unknown:declaration_absent"),
        "{negotiation}"
    );
    let fin = line_with(&body, "final");
    assert!(fin.contains("\"strict_observer\":false"), "{fin}");
    assert!(fin.contains("\"observer_scope\":\"unknown\""), "{fin}");
    let perm = body
        .lines()
        .find(|l| l.contains("\"class\":\"permission_request\""))
        .expect("permiso presentado");
    assert!(perm.contains("\"observer_scope\":\"unknown\""), "{perm}");
    assert!(perm.contains("\"strict_observer\":false"), "{perm}");

    // (b) Vacía explícita sin garantía: declarada, pero desconocida.
    let out = run_acp(
        &[],
        &stub_cmd(&[
            "external_empty=1".into(),
            format!("log={}", log_path("b54-vacia").display()),
        ]),
    );
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 0, "{body}");
    let negotiation = line_with(&body, "negotiation");
    assert!(
        negotiation.contains("\"strict_observer\":false"),
        "{negotiation}"
    );
    assert!(
        negotiation.contains("\"external_declaration\":\"empty\""),
        "{negotiation}"
    );
    assert!(
        negotiation.contains("\"observer_scope\":\"unknown\""),
        "{negotiation}"
    );
    assert!(
        negotiation.contains("agent_external_capabilities_unknown:no_verified_guarantee"),
        "{negotiation}"
    );
    let fin = line_with(&body, "final");
    assert!(fin.contains("\"external_declaration\":\"empty\""), "{fin}");
    assert!(fin.contains("\"strict_observer\":false"), "{fin}");

    // (c) Vacía explícita + garantía declarada: estricto con fundamento visible.
    let out = run_acp(
        &[],
        &stub_cmd(&[
            "external_empty=1".into(),
            "strict_guarantee=1".into(),
            format!("log={}", log_path("b54-verificada").display()),
        ]),
    );
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 0, "{body}");
    let negotiation = line_with(&body, "negotiation");
    assert!(
        negotiation.contains("\"strict_observer\":true"),
        "{negotiation}"
    );
    assert!(
        negotiation.contains("\"observer_scope\":\"verified_strict_observer\""),
        "{negotiation}"
    );
    assert!(
        negotiation.contains("agent_declared_strict_observer_guarantee"),
        "fundamento visible: {negotiation}"
    );
    assert!(
        negotiation.contains("begira_offers_no_filesystem_or_terminal_to_agent"),
        "{negotiation}"
    );
    let fin = line_with(&body, "final");
    assert!(fin.contains("\"strict_observer\":true"), "{fin}");
    assert!(
        fin.contains("agent_declared_strict_observer_guarantee"),
        "{fin}"
    );
    let perm = body
        .lines()
        .find(|l| l.contains("\"class\":\"permission_request\""))
        .expect("permiso presentado");
    assert!(
        perm.contains("\"observer_scope\":\"verified_strict_observer\""),
        "{perm}"
    );

    // (d) Garantía con capacidades declaradas: contradicción, no estricto.
    let out = run_acp(
        &[],
        &stub_cmd(&[
            "external=terminal".into(),
            "strict_guarantee=1".into(),
            format!("log={}", log_path("b54-contra").display()),
        ]),
    );
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 0, "{body}");
    let negotiation = line_with(&body, "negotiation");
    assert!(
        negotiation.contains("\"strict_observer\":false"),
        "{negotiation}"
    );
    assert!(
        negotiation.contains("\"observer_scope\":\"declared_external_capabilities\""),
        "{negotiation}"
    );
    assert!(
        negotiation.contains("agent_external_capability_not_isolated:terminal"),
        "{negotiation}"
    );
    assert!(
        negotiation.contains("reading_alternative"),
        "alternativa de lectura ofrecida: {negotiation}"
    );
    // La alternativa se conserva: propuesta y permiso siguen presentándose.
    assert!(body.contains("\"class\":\"proposal\""), "{body}");
    assert!(body.contains("\"class\":\"permission_request\""), "{body}");
}

#[test]
fn fs_probe_from_agent_is_refused_without_reading() {
    // Begira no anunció fs: la petición del agente se rechaza con
    // -32601 y Begira no lee el fichero (el stub recibe el error).
    let log = log_path("fsprobe");
    let out = run_acp(
        &[],
        &stub_cmd(&["mode=fs_probe".into(), format!("log={}", log.display())]),
    );
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 0, "{body}");
    assert!(
        body.contains("\"kind\":\"refused_client_capability\"")
            && body.contains("\"method\":\"fs/read_text_file\""),
        "{body}"
    );
    assert!(body.contains("Sigo sin el fichero."), "{body}");
    let fin = line_with(&body, "final");
    assert!(fin.contains("\"refused_client_capabilities\":1"), "{fin}");
    let log_body = read_log(&log);
    assert!(
        log_body.contains("fs_response_error=-32601"),
        "el stub recibió la negativa, no contenido: {log_body}"
    );
}

#[test]
fn usage_errors_are_exit_2_without_touching_the_agent() {
    // --with-mcp-context sin socket / sin prompt: uso incorrecto.
    let out = Command::new(bin())
        .args([
            "acp",
            "--prompt",
            "x",
            "--with-mcp-context",
            "--",
            "/bin/true",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert_eq!(exit_code(&out), 2, "{}", stdout(&out));

    let out = Command::new(bin())
        .args(["acp", "--", "/bin/true"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert_eq!(exit_code(&out), 2, "{}", stdout(&out));

    let out = Command::new(bin())
        .args([
            "acp",
            "--prompt",
            "x",
            "--permission",
            "siempre",
            "--",
            "/bin/true",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert_eq!(exit_code(&out), 2, "{}", stdout(&out));
}
