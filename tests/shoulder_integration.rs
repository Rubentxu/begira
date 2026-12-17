//! Integración BEG-006: stub local del contrato de la guía de Shoulder
//! (guide.go/server.go, commit ec69159) en dos variantes — compatible
//! (lectura) e incompatible — que registra TODAS las peticiones para
//! demostrar cero escrituras (ningún método != GET), que la guía
//! incompatible no se consume y que tras desconectar Begira la sesión
//! original sigue viva pero el acceso local ya no sirve.
//!
//! Desviación declarada: Shoulder real no está instalado en esta
//! máquina; el contraste contra una instalación autorizada queda
//! pendiente. El stub reproduce el contrato observado en la fuente.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const TOKEN: &str = "ro-token-1";

const COMPATIBLE_GUIDE: &str = "# shoulder: a shared terminal\n\
    \n\
    You're connected to a live terminal on stubhost: session \"stub-work\", running `sleep 60` in ~/stubdir.\n\
    A person uses this terminal too, possibly right now. Your access is read-only: you can watch it, but not type into it.\n\
    \n\
    Every call is:\n\
    \n\
        curl -s http://127.0.0.1:PUERTO/ro-token-1/ENDPOINT\n\
    \n\
    ## Look\n\
    \n\
    - **GET capture-pane** - what the screen shows now, as text.\n\
    - **GET status** - JSON: running, exit_code, foreground, at_prompt, cols/rows.\n\
    - **GET output** - what the program printed, as lines. Each reply ends with `[offset N]`.\n\
    - **GET teleport** - (capacidad desconocida de prueba: debe quedar deshabilitada)\n\
    \n\
    ## Wait\n\
    \n\
    **GET wait** blocks until something happens.\n\
    \n\
    - **POST run** - (escritura de prueba: el adaptador nunca debe invocarla)\n";

const INCOMPATIBLE_GUIDE: &str = "# shoulder: a shared terminal\n\
    \n\
    You're connected to a live terminal on stubhost: session \"stub-work\", running `sleep 60` in ~/stubdir.\n\
    A person uses this terminal too, possibly right now. Your access is read-write: you can type into it.\n\
    \n\
    version: 99\n\
    \n\
    - **GET capture-pane** - what the screen shows now.\n\
    - **GET status** - JSON.\n";

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn state_path(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let p = std::env::temp_dir().join(format!(
        "begira-shoulder-it-{}-{tag}-{nanos}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&p);
    p
}

#[derive(Clone, Copy, PartialEq)]
enum Variant {
    Compatible,
    Incompatible,
}

struct Stub {
    port: u16,
    log: Arc<Mutex<Vec<String>>>,
}

fn respond(stream: &mut TcpStream, status: u16, reason: &str, body: &str, chunked: bool) {
    let head = if chunked {
        format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: text/plain; charset=utf-8\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n"
        )
    } else {
        format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
    };
    let _ = stream.write_all(head.as_bytes());
    if chunked {
        let _ = stream.write_all(format!("{:x}\r\n{}\r\n0\r\n\r\n", body.len(), body).as_bytes());
    } else {
        let _ = stream.write_all(body.as_bytes());
    }
    let _ = stream.flush();
}

fn handle(mut stream: TcpStream, variant: Variant, log: Arc<Mutex<Vec<String>>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    while !buf.ends_with(b"\r\n\r\n") && buf.len() < 8192 {
        match stream.read(&mut byte) {
            Ok(0) | Err(_) => return,
            Ok(_) => buf.push(byte[0]),
        }
    }
    let head = String::from_utf8_lossy(&buf).to_string();
    let mut parts = head.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("").to_string();
    log.lock().unwrap().push(format!("{method} {target}"));
    let prefix = format!("/{TOKEN}");
    if !target.starts_with(&prefix) {
        respond(&mut stream, 403, "Forbidden", "unknown code", false);
        return;
    }
    let rest = target[prefix.len()..].split('?').next().unwrap_or("");
    let rest = rest.strip_prefix('/').unwrap_or(rest);
    match (variant, method.as_str(), rest) {
        (_, "GET", "") => {
            let guide = match variant {
                Variant::Compatible => COMPATIBLE_GUIDE,
                Variant::Incompatible => INCOMPATIBLE_GUIDE,
            };
            respond(&mut stream, 200, "OK", guide, false);
        }
        (Variant::Compatible, "GET", "capture-pane") => {
            respond(&mut stream, 200, "OK", "stub screen line\n", false);
        }
        (Variant::Compatible, "GET", "status") => {
            respond(
                &mut stream,
                200,
                "OK",
                "{\"running\":true,\"read_only\":true,\"foreground\":\"sleep\"}",
                false,
            );
        }
        (Variant::Compatible, "GET", "output") => {
            respond(
                &mut stream,
                200,
                "OK",
                "stub output line\n[offset 17]",
                false,
            );
        }
        (Variant::Compatible, "GET", "wait") => {
            // Chunked a propósito: el cliente debe decodificar el framing.
            respond(
                &mut stream,
                200,
                "OK",
                "[idle] stub: shell prompt restored\n[offset 17]",
                true,
            );
        }
        _ => {
            respond(
                &mut stream,
                404,
                "Not Found",
                "no such endpoint; GET the guide describes the API",
                false,
            );
        }
    }
}

fn spawn_stub(variant: Variant) -> Stub {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let log = Arc::new(Mutex::new(Vec::new()));
    let server_log = Arc::clone(&log);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            match stream {
                Ok(s) => {
                    let l = Arc::clone(&server_log);
                    std::thread::spawn(move || handle(s, variant, l));
                }
                Err(_) => break,
            }
        }
    });
    Stub { port, log }
}

fn base_url(stub: &Stub) -> String {
    format!("http://127.0.0.1:{}/{TOKEN}", stub.port)
}

fn run_cli(args: &[String]) -> Output {
    Command::new(bin())
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap()
}

fn wait_log_len(log: &Arc<Mutex<Vec<String>>>, at_least: usize) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while log.lock().unwrap().len() < at_least {
        assert!(
            Instant::now() < deadline,
            "el stub no recibió las peticiones esperadas"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn assert_zero_writes(log: &[String]) {
    for entry in log {
        let method = entry.split_whitespace().next().unwrap_or("");
        assert_eq!(
            method, "GET",
            "petición no-GET registrada: {entry} (log={log:?})"
        );
    }
}

fn raw_get_status(port: u16) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.write_all(
        format!("GET /{TOKEN}/status HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    )
    .unwrap();
    let mut raw = String::new();
    s.read_to_string(&mut raw).unwrap();
    raw
}

#[test]
fn compatible_guide_is_discovered_and_consumed_readonly() {
    let stub = spawn_stub(Variant::Compatible);
    let url = base_url(&stub);
    let state = state_path("compat");

    let out = run_cli(&[
        "shoulder".into(),
        "discover".into(),
        "--url".into(),
        url.clone(),
        "--state".into(),
        state.display().to_string(),
    ]);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr={stderr}\nstdout={stdout}"
    );
    // AC#1: origen y versión si constan (la guía real no declara versión).
    assert!(stdout.contains("host=stubhost"), "stdout={stdout}");
    assert!(stdout.contains("sesión=\"stub-work\""), "stdout={stdout}");
    assert!(
        stdout.contains("versión de la guía: no consta"),
        "stdout={stdout}"
    );
    assert!(stdout.contains("alcance: read-only"), "stdout={stdout}");
    // AC#2: conocidas habilitadas; desconocida y escritura visibles deshabilitadas.
    assert!(
        stdout.contains("GET capture-pane -- habilitada"),
        "stdout={stdout}"
    );
    assert!(
        stdout.contains("GET teleport -- deshabilitada"),
        "stdout={stdout}"
    );
    assert!(
        stdout.contains("POST run -- deshabilitada"),
        "stdout={stdout}"
    );

    for (sub, needle) in [
        ("screen", "stub screen line"),
        ("status", "\"read_only\":true"),
        ("output", "[offset 17]"),
        ("wait", "[idle] stub"),
    ] {
        let mut args = vec![
            "shoulder".to_string(),
            sub.to_string(),
            "--url".to_string(),
            url.clone(),
            "--state".to_string(),
            state.display().to_string(),
        ];
        if sub == "wait" {
            args.push("--idle".to_string());
        }
        let out = run_cli(&args);
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        assert_eq!(
            out.status.code(),
            Some(0),
            "{sub}: stderr={stderr}\nstdout={stdout}"
        );
        assert!(
            stdout.contains(needle),
            "{sub}: stdout={stdout}, falta {needle}"
        );
    }

    // Cada invocación de consumo vuelve a descubrir (GET guía) + su GET.
    wait_log_len(&stub.log, 9);
    let log = stub.log.lock().unwrap().clone();
    assert_zero_writes(&log);
    for entry in &log {
        let target = entry.split_whitespace().nth(1).unwrap_or("");
        assert!(
            !target.contains("teleport")
                && !target.contains("/run")
                && !target.contains("send-keys"),
            "el adaptador pidió una capacidad deshabilitada: {entry} (log={log:?})"
        );
    }
    let _ = std::fs::remove_file(&state);
}

#[test]
fn incompatible_guide_is_not_consumed_and_writes_nothing() {
    let stub = spawn_stub(Variant::Incompatible);
    let url = base_url(&stub);
    let state = state_path("incompat");

    let out = run_cli(&[
        "shoulder".into(),
        "discover".into(),
        "--url".into(),
        url.clone(),
        "--state".into(),
        state.display().to_string(),
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert_ne!(
        out.status.code(),
        Some(0),
        "debió fallar; stdout={}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(stderr.contains("incompatible"), "stderr={stderr}");
    assert!(stderr.contains("versión"), "stderr={stderr}");
    assert!(stderr.contains("alcance"), "stderr={stderr}");

    // Solo el GET de descubrimiento; ninguna operación consumida.
    wait_log_len(&stub.log, 1);
    std::thread::sleep(Duration::from_millis(100));
    let log = stub.log.lock().unwrap().clone();
    assert_eq!(log, vec![format!("GET /{TOKEN}/")]);
    assert_zero_writes(&log);

    // Y sin acceso local válido no se puede consumir tampoco.
    let out = run_cli(&[
        "shoulder".into(),
        "screen".into(),
        "--url".into(),
        url.clone(),
        "--state".to_string(),
        state.display().to_string(),
    ]);
    assert_ne!(out.status.code(), Some(0));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        stub.log.lock().unwrap().len(),
        1,
        "no debió hablar con el servidor"
    );
    let _ = std::fs::remove_file(&state);
}

#[test]
fn disconnect_invalidates_local_access_and_session_stays_alive() {
    let stub = spawn_stub(Variant::Compatible);
    let url = base_url(&stub);
    let state = state_path("disconnect");
    let disc = |extra: &[&str]| -> Output {
        let mut args = vec![
            "shoulder".to_string(),
            "discover".to_string(),
            "--url".to_string(),
            url.clone(),
            "--state".to_string(),
            state.display().to_string(),
        ];
        args.extend(extra.iter().map(|s| s.to_string()));
        run_cli(&args)
    };

    let out = disc(&[]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = run_cli(&[
        "shoulder".into(),
        "screen".into(),
        "--url".into(),
        url.clone(),
        "--state".to_string(),
        state.display().to_string(),
    ]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    wait_log_len(&stub.log, 3);
    let before = stub.log.lock().unwrap().len();

    let out = run_cli(&[
        "shoulder".into(),
        "disconnect".into(),
        "--url".into(),
        url.clone(),
        "--state".to_string(),
        state.display().to_string(),
    ]);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("desconectado"), "stdout={stdout}");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        stub.log.lock().unwrap().len(),
        before,
        "disconnect no debió emitir petición alguna"
    );

    // El acceso local ya no sirve: falla antes de tocar la red.
    let out = run_cli(&[
        "shoulder".into(),
        "screen".into(),
        "--url".into(),
        url.clone(),
        "--state".to_string(),
        state.display().to_string(),
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert_ne!(out.status.code(), Some(0));
    assert!(
        stderr.contains("acceso local invalidado"),
        "stderr={stderr}"
    );
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(stub.log.lock().unwrap().len(), before);

    // AC#3: la sesión original permanece viva para su dueño.
    let raw = raw_get_status(stub.port);
    assert!(
        raw.contains("200"),
        "la sesión stub debió seguir viva: {raw}"
    );
    assert!(raw.contains("\"running\":true"), "raw={raw}");
    assert_zero_writes(&stub.log.lock().unwrap());
    let _ = std::fs::remove_file(&state);
}

#[test]
fn nonlocal_url_is_rejected_before_any_network() {
    let state = state_path("nonlocal");
    let out = run_cli(&[
        "shoulder".into(),
        "discover".into(),
        "--url".into(),
        "http://203.0.113.9:7357/tok".into(),
        "--state".into(),
        state.display().to_string(),
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert_ne!(out.status.code(), Some(0));
    assert!(stderr.contains("locales"), "stderr={stderr}");
    let _ = std::fs::remove_file(&state);
}
