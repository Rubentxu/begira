//! Integración BEG-122: salud y errores de la aplicación
//! activa (`GET /v1/health`).
//!
//! Demostración (AC#1): una aplicación propia bajo el
//! supervisor imprime en su pantalla `pantalla-ok` y **no**
//! muestra ningún error; su telemetría (productor OTLP
//! separado, como en BEG-029/BEG-030) emite un tramo de error
//! (`error-oculto`, con `status` ERROR y atributos secretos que
//! la ingesta descarta contados) enlazado al dominio por
//! `begira.instance`+`begira.operation`. La pantalla jamás
//! contiene el error ni los secretos; `/v1/health` lo atribuye
//! por identidad de dominio y trace ID (AC#2).
//! - AC#3: sin `--obi-service`, el contexto OBI se declara
//!   ausente (`not_configured`), nunca inventado; la identidad
//!   de la sesión en `serve` no conoce ventana consentida y la
//!   situación lo declara `identity_unverifiable:window_id`.
//! - AC#4: ni la pantalla ni la salud contienen los secretos
//!   del payload ni contenido de red crudo; solo conteos de
//!   descarte de la ingesta saneada.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn test_socket(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("begira-health-{tag}-{}.sock", std::process::id()));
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

/// Aplicación propia bajo el supervisor: su UI (PTy/pantalla)
/// solo muestra el éxito; el error viaja por telemetría.
fn spawn_app_serve(socket: &Path) -> Child {
    Command::new(bin())
        .arg("serve")
        .arg("--socket")
        .arg(socket)
        .arg("--retain-secs")
        .arg("30")
        .arg("--pty")
        .arg("--cols")
        .arg("40")
        .arg("--rows")
        .arg("8")
        .arg("--")
        .arg("/bin/sh")
        .arg("-c")
        .arg("printf 'pantalla-ok\\n'; sleep 10")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

fn run_otlp_producer(socket: &Path, script: &str) -> std::process::Output {
    let mut child = Command::new(bin())
        .arg("otlp-producer")
        .arg("--socket")
        .arg(socket)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(script.as_bytes())
        .unwrap();
    drop(child.stdin.take());
    child.wait_with_output().unwrap()
}

const TRACE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const SPAN: &str = "00000000000000f1";

#[test]
fn error_no_visible_atribuido_por_v1_health() {
    let socket = test_socket("demo");
    let mut serve = spawn_app_serve(&socket);
    wait_socket(&socket);

    // La UI de la aplicación muestra solo el éxito.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut screen = String::new();
    while Instant::now() < deadline {
        let (status, body) = http(&socket, "GET", "/screen");
        screen = body;
        if status == 200 && screen.contains("pantalla-ok") {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        screen.contains("pantalla-ok"),
        "la pantalla propia no llegó: {screen}"
    );
    assert!(
        !screen.contains("error-oculto"),
        "el error no debe verse en la UI: {screen}"
    );

    // La aplicación emite por telemetría el error que su UI no
    // muestra, con status ERROR y secretos que la ingesta
    // descarta antes de almacenar (contados, jamás expuestos).
    let payload = format!(
        "{{\"resourceSpans\":[{{\"resource\":{{\"attributes\":[{{\"key\":\"service.name\",\"value\":{{\"stringValue\":\"svc-propio\"}}}}]}},\"scopeSpans\":[{{\"scope\":{{\"name\":\"test\"}},\"spans\":[{{\"traceId\":\"{TRACE}\",\"spanId\":\"{SPAN}\",\"name\":\"error-oculto\",\"kind\":2,\"startTimeUnixNano\":\"1000\",\"endTimeUnixNano\":\"3000\",\"attributes\":[{{\"key\":\"begira.instance\",\"value\":{{\"stringValue\":\"ext-1\"}}}},{{\"key\":\"begira.operation\",\"value\":{{\"stringValue\":\"op-1\"}}}},{{\"key\":\"http.authorization\",\"value\":{{\"stringValue\":\"Bearer SECRETO-HEALTH\"}}}},{{\"key\":\"db.statement\",\"value\":{{\"stringValue\":\"SELECT secreto\"}}}}],\"status\":{{\"code\":2,\"message\":\"fallo secreto\"}}}}]}}]}}]}}\n"
    );
    let out = run_otlp_producer(&socket, &payload);
    assert!(out.status.success(), "productor OTLP: {:?}", out.status);
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("\"accepted_spans\":1"),
        "stdout={}",
        String::from_utf8_lossy(&out.stdout)
    );

    // La pantalla sigue sin mostrar el error ni los secretos.
    let (status, screen) = http(&socket, "GET", "/screen");
    assert_eq!(status, 200, "body={screen}");
    assert!(!screen.contains("error-oculto"), "screen={screen}");
    assert!(!screen.contains("SECRETO"), "screen={screen}");

    // GET /v1/health atribuye el error por dominio y trace ID;
    // OBI ausente declarado; situación con ventana no verificable
    // declarada (serve no conoce ventana consentida).
    let (status, body) = http(&socket, "GET", "/v1/health");
    assert_eq!(status, 200, "body={body}");
    assert!(body.contains("\"schema\":\"begira-health\""), "body={body}");
    assert!(
        body.contains(&format!("\"trace_id\":\"{TRACE}\"")),
        "body={body}"
    );
    assert!(
        body.contains(&format!("\"span_id\":\"{SPAN}\"")),
        "body={body}"
    );
    assert!(
        body.contains("\"attribution\":\"domain_link\""),
        "body={body}"
    );
    assert!(
        body.contains("\"domain_instance\":\"ext-1\""),
        "body={body}"
    );
    assert!(
        body.contains("\"producer\":\"process\",\"state\":\"present\""),
        "body={body}"
    );
    assert!(
        body.contains("\"producer\":\"pressure\",\"state\":\"present\""),
        "body={body}"
    );
    assert!(
        body.contains("\"producer\":\"traces\",\"state\":\"present\""),
        "body={body}"
    );
    assert!(
        body.contains("\"producer\":\"obi\",\"state\":\"absent\",\"reason\":\"not_configured\""),
        "body={body}"
    );
    assert!(
        body.contains("\"identity_unverifiable\":\"window_id\""),
        "body={body}"
    );
    // AC#4: ningún secreto del payload cruza a la explicación.
    for forbidden in ["SECRETO", "Bearer", "SELECT secreto", "fallo secreto"] {
        assert!(!body.contains(forbidden), "salud con secreto: {body}");
    }
    assert!(
        body.contains("\"network_content_captured\":false"),
        "body={body}"
    );
    assert!(body.contains("\"dropped_attributes\":"), "body={body}");

    let (_, body) = http(&socket, "DELETE", "/revoke");
    assert_eq!(body, "{\"state\":\"revoked\"}");
    let _ = serve.wait();
    assert!(!socket.exists());
}
