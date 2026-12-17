//! Integración BEG-015: distinguir trabajo aceptado de trabajo
//! confirmado, con un productor **externo** al evaluador.
//!
//! El supervisor (`begira serve`) correlaciona; un proceso aparte
//! (`begira ext-producer`, su propio binario en invocación) declara
//! capacidades y emite hechos por el socket Unix. Matriz DoD:
//! - la misma solicitud `op-1` recibe las dos terminaciones
//!   (confirmación y rechazo tras el 202 visible) → conflicto;
//! - otra operación (`op-3`) es rechazada a la vez (entrelazado)
//!   sin contaminar a las demás;
//! - un 202 aislado (`op-4`) queda pendiente sin inferencia por
//!   tiempo; la aceptación tardía de `op-2` (llega tras su
//!   confirmación) se conserva y atribuye por identificadores;
//! - la misma operación en otra instancia es otra operación;
//! - hechos sin identificador (o inválido) se conservan sin
//!   atribuir, y emitir fuera de lo declarado queda como violación.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn test_socket(tag: &str) -> PathBuf {
    let p =
        std::env::temp_dir().join(format!("begira-domain-{tag}-{}.sock", std::process::id()));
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

/// Ejecuta el productor externo como proceso separado con el guion
/// dado por stdin y devuelve su salida completa.
fn run_producer(socket: &Path, script: &str) -> std::process::Output {
    let mut child = Command::new(bin())
        .arg("ext-producer")
        .arg("--socket")
        .arg(socket)
        .arg("--instance")
        .arg("ext-1")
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

#[test]
fn external_producer_matrix_terminal_conflict_and_pending() {
    let socket = test_socket("matrix");
    let mut serve = spawn_serve(&socket);
    wait_socket(&socket);

    // Guion del productor externo (proceso aparte): declara
    // capacidades y emite los hechos entrelazados de las ops.
    let script = "\
capabilities ext-1 1 1 1
accepted op-1 ext-1
rejected op-1 ext-1
confirmed op-1 ext-1
confirmed op-2 ext-1
accepted op-2 ext-1
rejected op-3 ext-1
accepted op-4 ext-1
confirmed op-1 ext-2
capabilities ext-9 1 1 0
rejected op-x ext-9
rejected - ext-1
confirmed op-9 -
";
    let out = run_producer(&socket, script);
    assert!(
        out.status.success(),
        "ext-producer falló: status={} stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    let acks = String::from_utf8_lossy(&out.stdout).to_string();
    // El productor recibió el acuse del correlador por cada emisión.
    assert!(acks.contains("\"declared\":true"), "acks={acks}");
    assert!(
        acks.contains("\"operation\":\"op-4\",\"state\":\"pending\""),
        "acks={acks}"
    );
    assert_eq!(
        acks.matches("\"attributed\":false").count(),
        2,
        "acks={acks}"
    );

    // Instantánea completa del correlador.
    let (status, body) = http(&socket, "GET", "/domain/operations");
    assert_eq!(status, 200);
    // op-1: las dos terminaciones tras el 202 visible → conflicto.
    assert!(
        body.contains("\"operation\":\"op-1\",\"state\":\"conflict\""),
        "body={body}"
    );
    assert!(
        body.contains(
            "\"conflict_reasons\":[\"confirmation_and_rejection\",\"visible_acceptance_and_rejection\"]"
        ),
        "body={body}"
    );
    // op-2: confirmación con aceptación tardía conservada.
    assert!(
        body.contains("\"operation\":\"op-2\",\"state\":\"confirmed\""),
        "body={body}"
    );
    // op-3: rechazo simultáneo de otra operación, sin contaminación.
    assert!(
        body.contains("\"operation\":\"op-3\",\"state\":\"rejected\""),
        "body={body}"
    );
    // op-4: 202 aislado → sigue pendiente (sin inferencia temporal).
    assert!(
        body.contains("\"operation\":\"op-4\",\"state\":\"pending\""),
        "body={body}"
    );
    // Misma operación, otra instancia: operación distinta.
    assert!(
        body.contains("\"instance\":\"ext-2\",\"operation\":\"op-1\",\"state\":\"confirmed\""),
        "body={body}"
    );
    // ext-9 rechazó sin declararlo: atribuido y violación explícita.
    assert!(
        body.contains("\"operation\":\"op-x\",\"state\":\"rejected\""),
        "body={body}"
    );
    assert!(body.contains("\"violation_count\":1"), "body={body}");
    assert!(
        body.contains("\"reason\":\"undeclared_capability\""),
        "body={body}"
    );
    assert!(
        body.contains("\"instance\":\"ext-9\",\"acceptance\":true,\"confirmation\":true,\"rejection\":false"),
        "body={body}"
    );
    // Sin identificador: conservados sin atribuir, con motivo.
    assert!(body.contains("\"unattributed_count\":2"), "body={body}");
    assert!(body.contains("\"reason\":\"missing_operation\""), "body={body}");
    assert!(body.contains("\"reason\":\"missing_instance\""), "body={body}");
    assert!(body.contains("\"operation_count\":6"), "body={body}");

    // Una sola operación: op-1 conserva sus tres hechos en orden.
    let (status, body) = http(
        &socket,
        "GET",
        "/domain/operations?instance=ext-1&operation=op-1",
    );
    assert_eq!(status, 200);
    assert!(body.contains("\"state\":\"conflict\""), "body={body}");
    assert!(
        body.contains(
            "\"facts\":[{\"kind\":\"accepted\",\"arrival\":1},{\"kind\":\"rejected\",\"arrival\":2},{\"kind\":\"confirmed\",\"arrival\":3}]"
        ),
        "body={body}"
    );
    // Clave inexistente: 404 explícito; un solo parámetro: 400.
    let (status, body) = http(
        &socket,
        "GET",
        "/domain/operations?instance=ext-1&operation=nope",
    );
    assert_eq!(status, 404);
    assert!(body.contains("operation_not_found"), "body={body}");
    let (status, _) = http(&socket, "GET", "/domain/operations?instance=ext-1");
    assert_eq!(status, 400);

    // Todo quedó también en la ventana de evidencia (BEG-005):
    // session_started + 2 declaraciones + 11 hechos = 14.
    let (status, body) = http(&socket, "GET", "/evidence");
    assert_eq!(status, 200);
    assert!(body.contains("\"fact_count\":14"), "body={body}");

    // Identificador inválido en crudo: se conserva sin atribuir.
    let (status, body) = http(
        &socket,
        "POST",
        "/domain/facts?instance=ext-1&operation=bad\"op&kind=rejected",
    );
    assert_eq!(status, 200);
    assert!(body.contains("\"attributed\":false"), "body={body}");
    assert!(body.contains("\"reason\":\"invalid_operation\""), "body={body}");
    let (_, body) = http(&socket, "GET", "/domain/operations");
    assert!(body.contains("\"unattributed_count\":3"), "body={body}");

    // Clase desconocida: petición mal formada, sin registro.
    let (status, _) = http(
        &socket,
        "POST",
        "/domain/facts?instance=ext-1&operation=op-1&kind=bogus",
    );
    assert_eq!(status, 400);
    let (_, body) = http(&socket, "GET", "/domain/operations");
    assert!(body.contains("\"unattributed_count\":3"), "body={body}");
    assert!(body.contains("\"operation_count\":6"), "body={body}");

    // Limpiar: revocar expira la referencia y el supervisor sale.
    let (_, body) = http(&socket, "DELETE", "/revoke");
    assert_eq!(body, "{\"state\":\"revoked\"}");
    let _ = serve.wait();
    assert!(!socket.exists());
}

#[test]
fn producer_rejects_bad_script_and_missing_arguments() {
    // Línea mal formada: el productor sale con 2 sin emitir nada
    // (el fallo ocurre al parsear, antes de conectar).
    let dummy = std::env::temp_dir().join(format!(
        "begira-domain-dummy-{}.sock",
        std::process::id()
    ));
    std::fs::write(&dummy, b"").unwrap();
    let out = run_producer(&dummy, "bogus op-1 ext-1\n");
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("inválida"),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_file(&dummy);

    // Sin --socket: error de uso (2), sin tocar la red.
    let out = Command::new(bin())
        .arg("ext-producer")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}
