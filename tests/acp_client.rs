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

/// Relee la salida JSONL con un parser independiente (Python `json`,
/// `tests/fixtures/acp_jsonl_check.py`): detecta claves repetidas y
/// resume las etiquetas de capacidad por línea (DoD BEG-085).
fn check_jsonl(body: &str) -> String {
    let script =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/acp_jsonl_check.py");
    let mut cmd = Command::new("python3")
        .arg(&script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    cmd.stdin
        .as_mut()
        .unwrap()
        .write_all(body.as_bytes())
        .unwrap();
    let out = cmd.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "lector independiente: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Ejecuta un escenario de la matriz y lo relee con el parser
/// independiente exigiendo cero claves repetidas en toda la salida.
fn run_matrix(tag: &str, extra: &[String]) -> (String, String) {
    let mut args: Vec<String> = extra.to_vec();
    args.push(format!("log={}", log_path(tag).display()));
    let out = run_acp(&[], &stub_cmd(&args));
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 0, "{body}");
    let summary = check_jsonl(&body);
    assert!(
        summary.contains("\"duplicates\": []"),
        "sin claves JSON repetidas (releído con Python json): {summary}\n---\n{body}"
    );
    (body, summary)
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
    // BEG-060 AC#3: ante un incompatible la alternativa HTTP queda
    // disponible y declarada, sin afirmar capacidades ACP inexistentes
    // (alcance desconocido, nunca la etiqueta estricta).
    assert!(
        fin.contains("\"http_alternative_available\":true"),
        "alternativa HTTP declarada: {fin}"
    );
    assert!(
        fin.contains("\"observer_scope\":\"unknown\""),
        "sin declaración verificable: alcance desconocido: {fin}"
    );
    assert!(
        fin.contains("\"cancellation\":\"none\""),
        "sin turno no hay cancelación que distinguir: {fin}"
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
fn capability_matrix_distinguishes_absent_empty_invalid_and_declared() {
    // BEG-085 (DoD): matriz de mensajes sintéticos releída con un
    // parser independiente (Python json): cuatro estados separados
    // (AC1), lo solo declarado etiquetado como declarado en
    // negociación, permiso y resumen (AC2) y ninguna clave JSON
    // repetida (AC3: `kind` es el tipo de evento; la clase de la
    // herramienta va en `tool_kind`).

    // (a) Ausente: sin declaración, sin verificar.
    let (_body, summary) = run_matrix("b85-ausente", &[]);
    assert!(
        summary.contains("\"external_declaration\": \"absent\""),
        "{summary}"
    );
    assert!(
        summary.contains("\"capability_verification\": \"absent_unverified\""),
        "{summary}"
    );

    // (b) Lista vacía válida: declarada, pero sin garantía.
    let (_body, summary) = run_matrix("b85-vacia", &["external_empty=1".into()]);
    assert!(
        summary.contains("\"external_declaration\": \"empty\""),
        "{summary}"
    );
    assert!(
        summary.contains("\"capability_verification\": \"declared_empty_unverified\""),
        "{summary}"
    );
    assert!(summary.contains("\"strict_observer\": false"), "{summary}");

    // (c) Declarada: «declared_unverified» y etiqueta por capacidad
    // en negociación, permiso y resumen (3 apariciones de cada una).
    let (body, summary) = run_matrix("b85-declarada", &["external=terminal,filesystem".into()]);
    assert!(
        summary.contains("\"external_declaration\": \"declared\""),
        "{summary}"
    );
    assert_eq!(
        summary
            .matches("\"capability_verification\": \"declared_unverified\"")
            .count(),
        3,
        "negociación + permiso + resumen: {summary}"
    );
    assert_eq!(
        summary
            .matches("declared_external_capability:terminal")
            .count(),
        3,
        "{summary}"
    );
    assert!(
        summary.contains("\"tool_kind\": \"execute\""),
        "la clase de la herramienta no repite `kind`: {summary}"
    );
    let perm = body
        .lines()
        .find(|l| l.contains("\"class\":\"permission_request\""))
        .expect("permiso presentado");
    assert!(
        perm.contains("\"capability_verification\":\"declared_unverified\"")
            && perm.contains("declared_external_capability:terminal"),
        "{perm}"
    );
    assert!(
        perm.contains("\"tool_kind\":\"execute\"") && !perm.contains("\"kind\":\"execute\""),
        "sin clave kind duplicada en el permiso: {perm}"
    );
    let fin = line_with(&body, "final");
    assert!(
        fin.contains("\"capability_verification\":\"declared_unverified\""),
        "{fin}"
    );

    // (d) Entradas inválidas: ni ausente ni vacía válida; bloquea lo estricto.
    let (body, summary) = run_matrix("b85-invalidas", &["external_raw=[123,null,\"\"]".into()]);
    assert!(
        summary.contains("\"external_declaration\": \"invalid\""),
        "{summary}"
    );
    assert!(
        summary.contains("\"capability_verification\": \"invalid_unverified\""),
        "{summary}"
    );
    assert!(summary.contains("declaration_invalid"), "{summary}");
    assert!(
        summary.contains("\"observer_scope\": \"unknown\""),
        "{summary}"
    );
    assert!(summary.contains("\"strict_observer\": false"), "{summary}");
    assert!(
        !summary.contains("\"external_declaration\": \"empty\"")
            && !summary.contains("\"external_declaration\": \"absent\""),
        "inválida no se confunde con vacía ni ausente: {summary}"
    );
    let fin = line_with(&body, "final");
    assert!(
        fin.contains("\"external_declaration\":\"invalid\""),
        "{fin}"
    );

    // (e) No-lista: presente pero malformado, tampoco ausente.
    let (_body, summary) = run_matrix("b85-nolista", &["external_raw=\"terminal\"".into()]);
    assert!(
        summary.contains("\"external_declaration\": \"invalid\""),
        "{summary}"
    );

    // (f) Mixta: legibles declaradas + inválidas a la vista.
    let (body, _summary) = run_matrix("b85-mixta", &["external_raw=[\"terminal\",123]".into()]);
    let negotiation = line_with(&body, "negotiation");
    assert!(
        negotiation.contains("\"external_declaration\":\"invalid\"")
            && negotiation.contains("\"declared_external_capabilities\":[\"terminal\"]")
            && negotiation.contains("\"observer_scope\":\"declared_external_capabilities\"")
            && negotiation.contains("agent_external_capability_not_isolated:terminal")
            && negotiation.contains("declaration_invalid"),
        "{negotiation}"
    );

    // (g) Garantía contrastada en forma: sigue siendo declaración.
    let (_body, summary) = run_matrix(
        "b85-forma",
        &["external_empty=1".into(), "strict_guarantee=1".into()],
    );
    assert!(
        summary.contains("\"capability_verification\": \"declared_empty_form_checked\""),
        "{summary}"
    );
    assert!(summary.contains("\"strict_observer\": true"), "{summary}");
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

// ── BEG-060: reacción antes del fin del turno ────────────────────

/// Spawna `begira acp` con stdout por tubería y un lector que envía
/// cada línea JSONL por un canal en cuanto llega: el orden de llegada
/// al canal ES la señal de presentación en vivo (registro de llegadas).
fn spawn_acp_live(
    flags: &[&str],
    agent_cmd: &[String],
) -> (Child, std::sync::mpsc::Receiver<String>) {
    let mut cmd = Command::new(bin());
    cmd.arg("acp")
        .args(flags)
        .arg("--prompt")
        .arg("explica el fallo")
        .arg("--timeout-ms")
        .arg("8000")
        .arg("--");
    cmd.args(agent_cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().unwrap();
    let mut out = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::BufRead;
        let mut reader = std::io::BufReader::new(&mut out);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if tx.send(line.trim_end().to_string()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    (child, rx)
}

/// Extrae el `seq` de una línea presentada (orden de presentación).
fn seq_of(line: &str) -> u64 {
    let at = line.find("\"seq\":").expect("línea con seq");
    let rest = &line[at + "\"seq\":".len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().expect("seq numérico")
}

#[test]
fn events_presented_live_and_person_signal_cancels_mid_turn() {
    // BEG-060 AC#1+#2 (agente compatible): la propuesta se presenta
    // EN VIVO, con el turno aún abierto, antes de que la persona
    // reaccione; la señal explícita de la persona (SIGINT) alcanza
    // al agente como notificación session/cancel y no abre turno nuevo.
    let log = log_path("b60-vivo");
    let (mut child, rx) = spawn_acp_live(
        &[],
        &stub_cmd(&["mode=cancel".into(), format!("log={}", log.display())]),
    );
    let pid = child.id();

    // Registro de llegadas: leer hasta ver la propuesta, con el
    // proceso todavía vivo (turno abierto, nada ha terminado).
    let mut arrived: Vec<String> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut proposal_live = false;
    while Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(line) => {
                let is_proposal = line.contains("\"class\":\"proposal\"")
                    && line.contains("Trabajando en la explicación");
                arrived.push(line);
                if is_proposal {
                    proposal_live = child.try_wait().unwrap().is_none();
                    break;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    assert!(
        proposal_live,
        "la propuesta debió presentarse en vivo con el turno abierto; llegado: {arrived:?}"
    );

    // La persona reacciona AHORA (señal real al proceso cliente).
    let st = Command::new("kill")
        .arg("-INT")
        .arg(pid.to_string())
        .status()
        .unwrap();
    assert!(st.success(), "kill -INT {pid} falló");

    // Drenar hasta el fin del proceso.
    let drain_deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(line) => arrived.push(line),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if child.try_wait().unwrap().is_some() || Instant::now() >= drain_deadline {
                    break;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let status = child.wait().unwrap();
    let body = arrived.join("\n");
    assert_eq!(status.code(), Some(3), "{body}");
    assert!(body.contains("\"kind\":\"cancel_requested\""), "{body}");
    assert!(
        body.contains("\"cancel_source\":\"person_signal\""),
        "la cancelación por señal queda atribuida: {body}"
    );
    assert!(body.contains("\"stop_reason\":\"cancelled\""), "{body}");
    let fin = line_with(&body, "final");
    assert!(fin.contains("\"state\":\"cancelled\""), "{fin}");
    assert!(
        fin.contains("\"cancellation\":\"confirmed\""),
        "solicitada y confirmada se distinguen: {fin}"
    );
    assert!(fin.contains("\"cancelled_requested\":true"), "{fin}");
    assert!(fin.contains("\"turns_sent\":1"), "{fin}");
    assert!(fin.contains("\"new_turn_started\":false"), "{fin}");

    // Orden por señales: el registro de llegadas respeta seq creciente
    // y la propuesta precede a la cancelación y al resumen final.
    let seqs: Vec<u64> = arrived.iter().map(|l| seq_of(l)).collect();
    let mut sorted = seqs.clone();
    sorted.sort_unstable();
    assert_eq!(seqs, sorted, "llegadas fuera de orden: {seqs:?}");
    let pos = |needle: &str| {
        arrived
            .iter()
            .position(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("sin {needle} en {body}"))
    };
    assert!(pos("Trabajando en la explicación") < pos("cancel_requested"));
    assert!(pos("cancel_requested") < pos("\"kind\":\"final\""));

    // En el alambre: la notificación session/cancel alcanzó al agente
    // y no se envió ningún segundo session/prompt.
    let log_body = read_log(&log);
    assert_eq!(
        log_body.lines().filter(|l| *l == "session/cancel").count(),
        1,
        "{log_body}"
    );
    assert_eq!(
        log_body.lines().filter(|l| *l == "session/prompt").count(),
        1,
        "{log_body}"
    );
}

#[test]
fn late_response_after_cancel_neither_resumes_nor_presents_as_current() {
    // BEG-060 (respuesta que llega tarde): tras session/cancel el
    // agente emite propuesta, resultado y permiso tardíos; nada de
    // eso se presenta como vigente ni reanuda el turno.
    let log = log_path("b60-tarde");
    let out = run_acp(
        &["--cancel-after-ms", "400"],
        &stub_cmd(&["mode=late_cancel".into(), format!("log={}", log.display())]),
    );
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 3, "{body}");
    // La propuesta previa a cancelar sí fue vigente y visible.
    assert!(body.contains("Trabajando antes de cancelar"), "{body}");

    let sin_clase_vigente = |marca: &str| {
        !body.lines().any(|l| {
            (l.contains("\"class\":\"proposal\"")
                || l.contains("\"class\":\"result\"")
                || l.contains("\"class\":\"permission_request\""))
                && l.contains(marca)
        })
    };
    assert!(
        sin_clase_vigente("PROPUESTA TARDÍA"),
        "tardía no vigente: {body}"
    );
    assert!(
        sin_clase_vigente("RESULTADO TARDÍO"),
        "tardía no vigente: {body}"
    );
    assert!(
        sin_clase_vigente("call_late"),
        "permiso tardío no presentado como petición: {body}"
    );
    assert!(
        body.contains("\"kind\":\"late_update_after_cancel\""),
        "lo tardío se registra como tal: {body}"
    );
    assert!(
        body.contains("\"kind\":\"late_permission_after_cancel\""),
        "{body}"
    );
    assert!(!body.contains("\"class\":\"permission_request\""), "{body}");

    let fin = line_with(&body, "final");
    assert!(fin.contains("\"state\":\"cancelled\""), "{fin}");
    assert!(fin.contains("\"cancellation\":\"confirmed\""), "{fin}");
    assert!(
        fin.contains("\"late_updates_after_cancel\":2"),
        "propuesta y resultado tardíos contados: {fin}"
    );
    assert!(fin.contains("\"turns_sent\":1"), "{fin}");
    assert!(fin.contains("\"new_turn_started\":false"), "{fin}");

    let log_body = read_log(&log);
    assert!(log_body.contains("cancel_seen"), "{log_body}");
    assert!(
        log_body.contains("late_permission_outcome=cancelled"),
        "al permiso tardío se responde cancelled, nunca se concede: {log_body}"
    );
    assert_eq!(
        log_body.lines().filter(|l| *l == "session/prompt").count(),
        1,
        "{log_body}"
    );
    assert_eq!(
        log_body.lines().filter(|l| *l == "session/cancel").count(),
        1,
        "{log_body}"
    );
}

#[test]
fn ignored_cancel_is_requested_unconfirmed_and_http_alternative_remains() {
    // BEG-060 AC#3: el agente ignora la cancelación y cierra con
    // end_turn; la presentación distingue solicitada de confirmada
    // (no es un «completed» mudo) y la alternativa HTTP sigue viva.
    let socket = test_socket("b60-ignora");
    let mut serve = spawn_serve(&socket);
    wait_socket(&socket);
    session_alive(&socket);

    let log = log_path("b60-ignora");
    let out = run_acp(
        &[
            "--socket",
            socket.to_string_lossy().as_ref(),
            "--cancel-after-ms",
            "400",
        ],
        &stub_cmd(&[
            "mode=ignore_cancel".into(),
            format!("log={}", log.display()),
        ]),
    );
    let body = stdout(&out);
    assert_eq!(exit_code(&out), 3, "{body}");
    let outcome = line_with(&body, "turn_outcome");
    assert!(
        outcome.contains("\"stop_reason\":\"end_turn\""),
        "{outcome}"
    );
    assert!(
        outcome.contains("\"cancelled_requested\":true"),
        "{outcome}"
    );
    assert!(
        outcome.contains("\"cancellation\":\"requested_unconfirmed\""),
        "{outcome}"
    );
    let fin = line_with(&body, "final");
    assert!(fin.contains("\"state\":\"cancelled_unconfirmed\""), "{fin}");
    assert!(
        fin.contains("\"cancellation\":\"requested_unconfirmed\""),
        "{fin}"
    );
    assert!(fin.contains("\"cancelled_requested\":true"), "{fin}");
    assert!(fin.contains("\"stop_reason\":\"end_turn\""), "{fin}");
    assert!(
        fin.contains("\"http_alternative_available\":true"),
        "la alternativa HTTP se conserva declarada: {fin}"
    );
    assert!(
        fin.contains("\"http_session\":\"unaffected_by_this_client\""),
        "{fin}"
    );
    assert!(fin.contains("\"turns_sent\":1"), "{fin}");
    assert!(fin.contains("\"new_turn_started\":false"), "{fin}");

    let log_body = read_log(&log);
    assert!(
        log_body.contains("cancel_seen"),
        "la cancelación alcanzó al agente: {log_body}"
    );
    assert_eq!(
        log_body.lines().filter(|l| *l == "session/prompt").count(),
        1,
        "{log_body}"
    );
    session_alive(&socket);
    cleanup_serve(&socket, &mut serve);
}

// ── BEG-080: Ctrl-C de consola frente a abandono espontáneo ─────

fn pty_driver() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/acp_pty_driver.py")
}

/// Una corrida por PID: espera la propuesta en vivo, envía SIGINT
/// solo al proceso cliente (`begira acp`) y drena hasta que salga.
/// Devuelve (salida presentada, código de salida).
fn run_acp_pid_signal_once(log: &Path, mode: &str) -> (String, i32) {
    let (mut child, rx) = spawn_acp_live(
        &[],
        &stub_cmd(&[format!("mode={mode}"), format!("log={}", log.display())]),
    );
    let pid = child.id();
    let mut arrived: Vec<String> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(6);
    let mut sent = false;
    loop {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(line) => {
                let proposal = line.contains("Trabajando en la explicación");
                arrived.push(line);
                if proposal && !sent {
                    let st = Command::new("kill")
                        .arg("-INT")
                        .arg(pid.to_string())
                        .status()
                        .unwrap();
                    assert!(st.success(), "kill -INT {pid} falló");
                    sent = true;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                assert!(
                    Instant::now() < deadline,
                    "sin fin del proceso tras la señal; llegado: {arrived:?}"
                );
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let status = child.wait().unwrap();
    (arrived.join("\n"), status.code().unwrap_or(-1))
}

#[test]
fn pty_ctrl_c_cancels_confirmed_three_times_beg080() {
    // BEG-080 AC1/AC2 (DoD por pseudoterminal, tres veces): Ctrl-C
    // en la PTY de control alcanza al cliente en primer plano, la
    // intención se traduce a UN session/cancel y el agente acusa
    // `cancelled`. Antes del fix el agente compartía el grupo en
    // primer plano, moría por el mismo SIGINT y el EOF borraba la
    // petición (salida 1, `cancellation:"none"`, cero cancelaciones
    // en el log del doble): 0 de 3 en la auditoría.
    for i in 1..=3 {
        let log = log_path(&format!("b80-pty-{i}"));
        let _ = std::fs::remove_file(&log);
        let out = Command::new("python3")
            .arg(pty_driver())
            .arg(bin())
            .arg(stub())
            .arg(&log)
            .arg("cancel")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .unwrap();
        let text = stdout(&out);
        assert!(out.status.success(), "driver PTY: {text}");
        let marker = "__EXIT__=";
        let at = text
            .rfind(marker)
            .unwrap_or_else(|| panic!("sin marcador de salida en:\n{text}"));
        let code: i32 = text[at + marker.len()..]
            .trim()
            .parse()
            .unwrap_or_else(|_| panic!("código no numérico en:\n{text}"));
        let body = &text[..at];
        assert_eq!(code, 3, "PTY#{i}: {body}");
        assert!(
            body.contains("\"kind\":\"cancel_requested\""),
            "PTY#{i}: {body}"
        );
        assert!(
            body.contains("\"cancel_source\":\"person_signal\""),
            "PTY#{i}: {body}"
        );
        assert!(
            body.contains("\"stop_reason\":\"cancelled\""),
            "PTY#{i}: {body}"
        );
        let fin = line_with(body, "final");
        assert!(fin.contains("\"state\":\"cancelled\""), "PTY#{i}: {fin}");
        assert!(
            fin.contains("\"cancellation\":\"confirmed\""),
            "PTY#{i}: {fin}"
        );
        assert!(
            fin.contains("\"cancelled_requested\":true"),
            "PTY#{i}: {fin}"
        );
        assert!(
            fin.contains("\"outcome_uncertain\":false"),
            "PTY#{i}: {fin}"
        );
        assert!(fin.contains("\"turns_sent\":1"), "PTY#{i}: {fin}");
        let log_body = read_log(&log);
        assert_eq!(
            log_body.lines().filter(|l| *l == "session/cancel").count(),
            1,
            "PTY#{i} una sola cancelación en el doble: {log_body}"
        );
        assert_eq!(
            log_body.lines().filter(|l| *l == "session/prompt").count(),
            1,
            "PTY#{i} sin turno nuevo: {log_body}"
        );
    }
}

#[test]
fn pid_signal_cancels_confirmed_three_times_beg080() {
    // BEG-080 AC1/AC2 (DoD por PID, tres veces): la señal dirigida
    // solo al cliente produce exactamente una session/cancel,
    // acusada `cancelled` por el doble, sin turno nuevo.
    for i in 1..=3 {
        let log = log_path(&format!("b80-pid-{i}"));
        let _ = std::fs::remove_file(&log);
        let (body, code) = run_acp_pid_signal_once(&log, "cancel");
        assert_eq!(code, 3, "PID#{i}: {body}");
        assert!(
            body.contains("\"kind\":\"cancel_requested\""),
            "PID#{i}: {body}"
        );
        assert!(
            body.contains("\"cancel_source\":\"person_signal\""),
            "PID#{i}: {body}"
        );
        assert!(
            body.contains("\"stop_reason\":\"cancelled\""),
            "PID#{i}: {body}"
        );
        let fin = line_with(&body, "final");
        assert!(fin.contains("\"state\":\"cancelled\""), "PID#{i}: {fin}");
        assert!(
            fin.contains("\"cancellation\":\"confirmed\""),
            "PID#{i}: {fin}"
        );
        assert!(
            fin.contains("\"cancelled_requested\":true"),
            "PID#{i}: {fin}"
        );
        assert!(
            fin.contains("\"outcome_uncertain\":false"),
            "PID#{i}: {fin}"
        );
        let log_body = read_log(&log);
        assert_eq!(
            log_body.lines().filter(|l| *l == "session/cancel").count(),
            1,
            "PID#{i} una sola cancelación en el doble: {log_body}"
        );
        assert_eq!(
            log_body.lines().filter(|l| *l == "session/prompt").count(),
            1,
            "PID#{i} sin turno nuevo: {log_body}"
        );
    }
}

#[test]
fn eof_after_signal_preserves_cancel_intent_beg080() {
    // BEG-080 AC1: el agente muere (EOF) tras recibir la
    // cancelación, sin acusar. La señal de la persona sigue
    // enganchada en el resumen: solicitada no confirmada e
    // incierta, jamás `none` de abandono espontáneo.
    let log = log_path("b80-eof-tras-senal");
    let _ = std::fs::remove_file(&log);
    let (body, code) = run_acp_pid_signal_once(&log, "die_on_cancel");
    assert_eq!(code, 3, "{body}");
    assert!(body.contains("\"kind\":\"cancel_requested\""), "{body}");
    assert!(
        body.contains("\"cancel_source\":\"person_signal\""),
        "{body}"
    );
    let fin = line_with(&body, "final");
    assert!(fin.contains("\"state\":\"cancelled_unconfirmed\""), "{fin}");
    assert!(
        fin.contains("\"cancellation\":\"requested_unconfirmed\""),
        "{fin}"
    );
    assert!(fin.contains("\"cancelled_requested\":true"), "{fin}");
    assert!(fin.contains("\"outcome_uncertain\":true"), "{fin}");
    assert!(fin.contains("\"cancel_source\":\"person_signal\""), "{fin}");
    assert!(fin.contains("\"message\":\"eof_mid_turn\""), "{fin}");
    assert!(fin.contains("\"turns_sent\":1"), "{fin}");
    let log_body = read_log(&log);
    assert!(log_body.contains("cancel_seen"), "{log_body}");
    assert_eq!(
        log_body.lines().filter(|l| *l == "session/cancel").count(),
        1,
        "una sola cancelación ni con EOF: {log_body}"
    );
}

#[test]
fn unresponsive_agent_ends_within_deadline_without_pending_grandchild_beg080() {
    // BEG-080 AC3: el agente ignora el prompt tras cancelarle y
    // deja un nieto (`sleep`) vivo en su grupo. El cliente termina
    // dentro de plazo (timeout de inactividad ya vencido), sin
    // nietos pendientes, y declara el resultado incierto.
    let log = log_path("b80-cuelgue");
    let gpid_log = log_path("b80-cuelgue-pid");
    let _ = std::fs::remove_file(&log);
    let _ = std::fs::remove_file(&gpid_log);
    let started = Instant::now();
    let out = Command::new(bin())
        .args([
            "acp",
            "--prompt",
            "explica el fallo",
            "--cancel-after-ms",
            "300",
            "--timeout-ms",
            "1200",
            "--",
        ])
        .args(stub_cmd(&[
            "mode=hang".into(),
            format!("log={}", log.display()),
            format!("gpid_log={}", gpid_log.display()),
        ]))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    let elapsed = started.elapsed();
    let body = stdout(&out);

    // Nieto pendiente: se observa hasta 2 s tras la salida de
    // Begira y, solo si quedó vivo, se barre antes de fallar.
    let gpid: Option<i32> = std::fs::read_to_string(&gpid_log)
        .ok()
        .and_then(|s| s.trim().parse().ok());
    let mut grandchild_alive = false;
    if let Some(pid) = gpid {
        let proc = PathBuf::from(format!("/proc/{pid}"));
        let deadline = Instant::now() + Duration::from_secs(2);
        while proc.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(25));
        }
        grandchild_alive = proc.exists();
        if grandchild_alive {
            let _ = Command::new("kill").arg("-9").arg(pid.to_string()).status();
        }
    }

    assert!(
        elapsed < Duration::from_secs(6),
        "plazo total (cancel 300 ms + timeout 1200 ms): {elapsed:?}; {body}"
    );
    assert_eq!(exit_code(&out), 3, "{body}");
    let fin = line_with(&body, "final");
    assert!(fin.contains("\"state\":\"cancelled_unconfirmed\""), "{fin}");
    assert!(
        fin.contains("\"cancellation\":\"requested_unconfirmed\""),
        "{fin}"
    );
    assert!(fin.contains("\"cancelled_requested\":true"), "{fin}");
    assert!(fin.contains("\"cancel_source\":\"deadline\""), "{fin}");
    assert!(
        fin.contains("\"outcome_uncertain\":true"),
        "sin acuse, incierto explícito: {fin}"
    );
    assert!(fin.contains("\"message\":\"timeout_mid_turn\""), "{fin}");
    assert!(fin.contains("\"turns_sent\":1"), "{fin}");
    assert!(fin.contains("\"new_turn_started\":false"), "{fin}");

    let log_body = read_log(&log);
    assert!(log_body.contains("cancel_seen"), "{log_body}");
    assert_eq!(
        log_body.lines().filter(|l| *l == "session/cancel").count(),
        1,
        "una sola cancelación pese al silencio: {log_body}"
    );
    assert_eq!(
        log_body.lines().filter(|l| *l == "session/prompt").count(),
        1,
        "{log_body}"
    );
    assert!(gpid.is_some(), "el doble anotó a su nieto: {log_body}");
    assert!(
        !grandchild_alive,
        "sin nietos pendientes tras el plazo (pid {gpid:?}): {log_body}"
    );
}
