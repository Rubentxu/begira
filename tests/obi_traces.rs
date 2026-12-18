//! Integración BEG-030: evidencia OBI de un servicio Linux sin
//! SDK mediante un productor OBI **separado y autorizado**.
//!
//! Begira no instala sondas de kernel ni eleva privilegios: el
//! productor stub (proceso `begira otlp-producer` aparte) entrega
//! mediciones OTLP/JSON con `begira.source=obi` por
//! `POST /v1/traces`, y el supervisor solo las admite si su
//! `service.name` es el objetivo declarado con `--obi-service`.
//! Matriz DoD (con productor *stub*: no hay un productor OBI real
//! en esta máquina y no se instalan sondas; el procedimiento real
//! queda documentado en `src/obi.rs`):
//! - servicio HTTP propio sin SDK sobre loopback + medición OBI
//!   suya: detectado, procedencia `obi`, explicación completa;
//! - la misma operación con tramo SDK solapado: unión medida sin
//!   doble conteo y solapamiento OBI∩SDK declarado;
//! - segundo servicio fuera de ámbito: omitido, contado, sin
//!   traza creada;
//! - sin declaración `--obi-service`: nada OBI admitido, límite
//!   explicado en `GET /v1/obi/status` y resto de la sesión
//!   intacto (rutas y cargas heredadas sin marcador siguen);
//! - BEG-073: el estado distingue última muestra fechada,
//!   origen verificado y disponibilidad (reciente solo dentro
//!   de la ventana declarada; el envejecimiento con productor
//!   desconectado se prueba en los unitarios con reloj falso),
//!   y un segundo servicio (SDK) en la misma operación no se
//!   mezcla en la reconciliación OBI∩SDK del objetivo.
//! - BEG-100: la caducidad se mide con reloj monotónico (la
//!   hora civil es solo contexto: los saltos civiles se
//!   inyectan en los unitarios con relojes separados) y el
//!   resumen distingue productor declarado, observado e
//!   indeterminado. La prueba de laboratorio usa el doble
//!   fiel etiquetado (`otlp-producer` stub), no un productor
//!   OBI real — límite declarado en el propio test — y
//!   declara versión del binario, procedencia y vigencia.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn test_socket(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("begira-obi-{tag}-{}.sock", std::process::id()));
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

fn spawn_serve(socket: &Path, extra: &[&str]) -> Child {
    let mut cmd = Command::new(bin());
    cmd.arg("serve")
        .arg("--socket")
        .arg(socket)
        .arg("--retain-secs")
        .arg("30")
        .args(extra.iter().copied())
        .arg("--")
        .args(["/bin/sleep", "10"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.spawn().unwrap()
}

/// Productor separado (stub fiel al contrato OTLP/JSON de
/// BEG-029): proceso aparte que entrega cargas por línea.
fn run_producer(socket: &Path, script: &str) -> std::process::Output {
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

fn span_json(
    trace: &str,
    span: &str,
    parent: Option<&str>,
    name: &str,
    start: u64,
    end: u64,
    extra: &str,
) -> String {
    let parent_json = match parent {
        Some(p) => format!("\"parentSpanId\":\"{p}\","),
        None => String::new(),
    };
    format!(
        "{{\"traceId\":\"{trace}\",\"spanId\":\"{span}\",{parent_json}\"name\":\"{name}\",\"kind\":2,\"startTimeUnixNano\":\"{start}\",\"endTimeUnixNano\":\"{end}\"{extra}}}"
    )
}

fn payload(spans: &[String], service: &str) -> String {
    format!(
        "{{\"resourceSpans\":[{{\"resource\":{{\"attributes\":[{{\"key\":\"service.name\",\"value\":{{\"stringValue\":\"{service}\"}}}}]}},\"scopeSpans\":[{{\"scope\":{{\"name\":\"test\"}},\"spans\":[{}]}}]}}]}}",
        spans.join(",")
    )
}

fn source_extra(source: &str) -> String {
    format!(
        ",\"attributes\":[{{\"key\":\"begira.source\",\"value\":{{\"stringValue\":\"{source}\"}}}}]"
    )
}

/// Servicio HTTP propio **sin SDK** sobre loopback: responde una
/// petición y cierra. Representa la aplicación UAT sin
/// instrumentar; ver «qué parte respondió» debe venir del
/// productor OBI separado, no de este proceso.
fn spawn_uninstrumented_http() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
            let _ = stream.flush();
        }
    });
    port
}

fn request_uninstrumented_http(port: u16) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("conectar al servicio HTTP");
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut raw = String::new();
    s.read_to_string(&mut raw).unwrap();
    raw
}

const TRACE_OBI_ONLY: &str = "11111111111111111111111111111111";
const TRACE_OVERLAP: &str = "22222222222222222222222222222222";
const TRACE_OTHER: &str = "33333333333333333333333333333333";
const TRACE_MIXED: &str = "44444444444444444444444444444444";

#[test]
fn obi_detected_scoped_reconciled_and_other_service_excluded() {
    let socket = test_socket("detected");
    let mut serve = spawn_serve(
        &socket,
        &["--obi-service", "svc-http", "--obi-producer", "stub-obi"],
    );
    wait_socket(&socket);

    // Antes de ninguna entrega: declarado pero sin productor
    // detectado; el límite se explica y la sesión responde.
    let (status, body) = http(&socket, "GET", "/v1/obi/status");
    assert_eq!(status, 200, "body={body}");
    assert!(
        body.contains("\"state\":\"configured_no_producer_detected\""),
        "body={body}"
    );
    assert!(
        body.contains("\"target_service\":\"svc-http\""),
        "body={body}"
    );
    assert!(
        body.contains("\"producer_label\":\"stub-obi\""),
        "body={body}"
    );
    // BEG-100: antes de entrega, la identidad es solo
    // declarada; jamás presentada como observada.
    assert!(
        body.contains("\"producer_source\":\"declared\""),
        "body={body}"
    );
    assert!(body.contains("\"producer_observed\":false"), "body={body}");
    assert!(body.contains("\"privileges\":\"ordinary\""), "body={body}");
    assert!(body.contains("\"installs_probes\":false"), "body={body}");
    assert!(body.contains("socket 0600"), "body={body}");
    let (status, _) = http(&socket, "GET", "/status");
    assert_eq!(status, 200);

    // Servicio HTTP propio sin SDK: responde en este mismo
    // entorno autorizado (loopback, privilegios ordinarios).
    let port = spawn_uninstrumented_http();
    let response = request_uninstrumented_http(port);
    assert!(response.contains("200 OK"), "response={response}");
    assert!(response.ends_with("ok"), "response={response}");

    // Productor stub separado: medición OBI de ese servicio,
    // sin tocar el servicio (él no sabe nada de Begira).
    let obi_only = payload(
        &[span_json(
            TRACE_OBI_ONLY,
            "0000000000000101",
            None,
            "GET /health",
            0,
            100,
            &source_extra("obi"),
        )],
        "svc-http",
    );
    let out = run_producer(&socket, &format!("{obi_only}\n"));
    assert!(
        out.status.success(),
        "stub falló: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let acks = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(acks.contains("\"obi_accepted\":1"), "acks={acks}");
    assert!(acks.contains("\"obi_out_of_scope\":0"), "acks={acks}");

    // Detección por evidencia: el estado pasa a producer_detected.
    let (status, body) = http(&socket, "GET", "/v1/obi/status");
    assert_eq!(status, 200);
    assert!(
        body.contains("\"state\":\"producer_detected\""),
        "body={body}"
    );
    assert!(body.contains("\"producer_detected\":true"), "body={body}");
    assert!(body.contains("\"accepted_obi_spans\":1"), "body={body}");
    // BEG-073: muestra fechada, origen verificado y
    // disponibilidad reciente declaradas por separado.
    assert!(
        body.contains("\"availability\":\"recently_observed\""),
        "body={body}"
    );
    assert!(body.contains("\"origin_verified\":true"), "body={body}");
    assert!(
        body.contains("\"verified_origin_service\":\"svc-http\""),
        "body={body}"
    );
    assert!(
        body.contains("\"producer_ever_detected\":true"),
        "body={body}"
    );
    assert!(
        body.contains("\"last_sample_at_unix_ms\":")
            && !body.contains("\"last_sample_at_unix_ms\":null"),
        "body={body}"
    );
    assert!(body.contains("\"freshness_window_ms\":30000"), "body={body}");
    // BEG-100: tras la entrega la base es observada y la
    // vigencia se mide en monotónico (civil solo contexto).
    assert!(
        body.contains("\"producer_source\":\"observed\""),
        "body={body}"
    );
    assert!(body.contains("\"producer_observed\":true"), "body={body}");
    assert!(
        body.contains("\"freshness_clock\":\"monotonic\""),
        "body={body}"
    );
    assert!(
        body.contains("\"civil_time_role\":\"context_only\""),
        "body={body}"
    );
    assert!(
        body.contains("\"last_sample_at_monotonic_ms\":")
            && !body.contains("\"last_sample_at_monotonic_ms\":null"),
        "body={body}"
    );

    // Explicación OBI-only: procedencia distinguible, duración
    // medida completa, sin parcialidad.
    let (status, body) = http(
        &socket,
        "GET",
        &format!("/v1/traces/explain?trace_id={TRACE_OBI_ONLY}"),
    );
    assert_eq!(status, 200, "body={body}");
    assert!(body.contains("\"partial\":false"), "body={body}");
    assert!(
        body.contains("\"provenance_counts\":{\"obi\":1,\"sdk\":0,\"unknown\":0}"),
        "body={body}"
    );
    assert!(body.contains("\"kind\":\"span\",\"span_id\":\"0000000000000101\",\"name\":\"GET /health\",\"start_ns\":0,\"end_ns\":100,\"duration_ns\":100,\"provenance\":\"obi\""), "body={body}");
    assert!(
        body.contains("\"cross_provenance_overlap_ns\":0"),
        "body={body}"
    );
    assert!(body.contains("\"measured_union_ns\":100"), "body={body}");
    assert!(
        body.contains("\"obi_coverage\":{\"target_service\":\"svc-http\",\"producer_source\":\"observed\",\"availability\":\"recently_observed\",\"origin_verified\":true"),
        "body={body}"
    );

    // Misma operación con SDK solapado: OBI [0,100] + SDK [10,60]
    // sin relación padre/hijo. Unión 100 (sin doble conteo),
    // suma ingenua 150 declarada solo como contraste y
    // solapamiento OBI∩SDK 50.
    let obi_span = span_json(
        TRACE_OVERLAP,
        "0000000000000201",
        None,
        "obi-server",
        0,
        100,
        &source_extra("obi"),
    );
    let sdk_span = span_json(
        TRACE_OVERLAP,
        "0000000000000202",
        None,
        "sdk-internal",
        10,
        60,
        &source_extra("sdk"),
    );
    let out = run_producer(
        &socket,
        &format!(
            "{}\n{}\n",
            payload(&[obi_span], "svc-http"),
            payload(&[sdk_span], "svc-http")
        ),
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let (status, body) = http(
        &socket,
        "GET",
        &format!("/v1/traces/explain?trace_id={TRACE_OVERLAP}"),
    );
    assert_eq!(status, 200, "body={body}");
    assert!(body.contains("\"envelope_ns\":100"), "body={body}");
    assert!(body.contains("\"measured_union_ns\":100"), "body={body}");
    assert!(
        body.contains("\"sum_span_durations_ns\":150"),
        "body={body}"
    );
    assert!(
        body.contains("\"cross_provenance_overlap_ns\":50"),
        "body={body}"
    );
    assert!(
        body.contains("\"provenance_counts\":{\"obi\":1,\"sdk\":1,\"unknown\":0}"),
        "body={body}"
    );
    assert!(body.contains("\"overlap_total_ns\":50"), "body={body}");

    // Segundo servicio fuera de ámbito: su medición OBI se omite
    // antes de almacenar; no existe traza para ella.
    let other = payload(
        &[span_json(
            TRACE_OTHER,
            "0000000000000301",
            None,
            "GET /other",
            0,
            80,
            &source_extra("obi"),
        )],
        "svc-other",
    );
    let out = run_producer(&socket, &format!("{other}\n"));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let acks = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(acks.contains("\"accepted_spans\":0"), "acks={acks}");
    assert!(acks.contains("\"obi_out_of_scope\":1"), "acks={acks}");
    let (status, _) = http(
        &socket,
        "GET",
        &format!("/v1/traces/explain?trace_id={TRACE_OTHER}"),
    );
    assert_eq!(status, 404);
    let (status, body) = http(&socket, "GET", "/v1/obi/status");
    assert_eq!(status, 200);
    assert!(
        body.contains("\"omitted_out_of_scope_spans\":1"),
        "body={body}"
    );
    assert!(body.contains("\"accepted_obi_spans\":2"), "body={body}");

    // Traza mixta conservada: lo omitido de otro servicio con el
    // mismo traceId queda declarado por traza.
    let sdk_kept = span_json(
        TRACE_MIXED,
        "0000000000000401",
        None,
        "sdk-kept",
        0,
        50,
        &source_extra("sdk"),
    );
    let obi_dropped = span_json(
        TRACE_MIXED,
        "0000000000000402",
        None,
        "obi-other",
        0,
        50,
        &source_extra("obi"),
    );
    let out = run_producer(
        &socket,
        &format!(
            "{}\n{}\n",
            payload(&[sdk_kept], "svc-http"),
            payload(&[obi_dropped], "svc-other")
        ),
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let (status, body) = http(
        &socket,
        "GET",
        &format!("/v1/traces/explain?trace_id={TRACE_MIXED}"),
    );
    assert_eq!(status, 200, "body={body}");
    assert!(body.contains("\"span_count\":1"), "body={body}");
    assert!(
        body.contains("\"obi_out_of_scope_omitted\":1"),
        "body={body}"
    );
    assert!(
        body.contains("\"provenance_counts\":{\"obi\":0,\"sdk\":1,\"unknown\":0}"),
        "body={body}"
    );

    // El listado declara también el resumen OBI y no crea la
    // traza del servicio excluido.
    let (status, list) = http(&socket, "GET", "/v1/traces");
    assert_eq!(status, 200);
    assert!(!list.contains(TRACE_OTHER), "list={list}");
    assert!(list.contains("\"obi\":{"), "list={list}");
    assert!(
        list.contains("\"state\":\"producer_detected\""),
        "list={list}"
    );

    // BEG-073: un segundo servicio (SDK de svc-other) solapado
    // con el OBI de svc-http en la misma operación no se mezcla
    // en la reconciliación del objetivo: cruce 0, declarado
    // aparte en el desglose por servicio.
    let sdk_other = span_json(
        TRACE_OBI_ONLY,
        "0000000000000501",
        None,
        "sdk-other-svc",
        10,
        60,
        &source_extra("sdk"),
    );
    let out = run_producer(
        &socket,
        &format!("{}\n", payload(&[sdk_other], "svc-other")),
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let (status, body) = http(
        &socket,
        "GET",
        &format!("/v1/traces/explain?trace_id={TRACE_OBI_ONLY}"),
    );
    assert_eq!(status, 200, "body={body}");
    assert!(
        body.contains("\"cross_provenance_overlap_ns\":0"),
        "body={body}"
    );
    assert!(
        body.contains("\"other_service_span_count\":1"),
        "body={body}"
    );
    assert!(body.contains("\"mixed_services\":true"), "body={body}");
    assert!(
        body.contains("\"services\":[{\"service\":\"svc-http\",\"obi\":1,\"sdk\":0,\"unknown\":0},{\"service\":\"svc-other\",\"obi\":0,\"sdk\":1,\"unknown\":0}]"),
        "body={body}"
    );

    let (_, body) = http(&socket, "DELETE", "/revoke");
    assert_eq!(body, "{\"state\":\"revoked\"}");
    let _ = serve.wait();
    assert!(!socket.exists());
}

#[test]
fn obi_absent_without_declaration_explained_without_blocking() {
    let socket = test_socket("absent");
    let mut serve = spawn_serve(&socket, &[]);
    wait_socket(&socket);

    // Sin --obi-service: límite explicado en el estado…
    let (status, body) = http(&socket, "GET", "/v1/obi/status");
    assert_eq!(status, 200, "body={body}");
    assert!(body.contains("\"state\":\"not_configured\""), "body={body}");
    assert!(body.contains("\"configured\":false"), "body={body}");
    assert!(body.contains("\"target_service\":null"), "body={body}");
    // BEG-100: sin declaración ni productor, la base es
    // indeterminada y la degradación queda visible.
    assert!(
        body.contains("\"producer_source\":\"indeterminate\""),
        "body={body}"
    );
    assert!(body.contains("\"producer_observed\":false"), "body={body}");
    assert!(body.contains("no escanea ni instala sondas"), "body={body}");
    assert!(body.contains("sigue intacto"), "body={body}");

    // …y ninguna medición OBI está permitida sin declaración.
    let obi = payload(
        &[span_json(
            TRACE_OBI_ONLY,
            "0000000000000101",
            None,
            "GET /health",
            0,
            100,
            &source_extra("obi"),
        )],
        "svc-http",
    );
    let out = run_producer(&socket, &format!("{obi}\n"));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let acks = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(acks.contains("\"accepted_spans\":0"), "acks={acks}");
    assert!(acks.contains("\"obi_out_of_scope\":1"), "acks={acks}");

    // El resto de la sesión no se bloquea: estado, marcas,
    // listado de trazas y cargas heredadas sin marcador.
    let (status, _) = http(&socket, "GET", "/status");
    assert_eq!(status, 200);
    let (status, _) = http(&socket, "GET", "/v1/traces");
    assert_eq!(status, 200);
    let (status, body) = http(&socket, "POST", "/mark");
    assert_eq!(status, 200, "body={body}");
    let (status, body) = http(&socket, "GET", "/v1/obi/status");
    assert_eq!(status, 200);
    assert!(
        body.contains("\"omitted_out_of_scope_spans\":1"),
        "body={body}"
    );

    let legacy = payload(
        &[span_json(
            TRACE_OBI_ONLY,
            "0000000000000101",
            None,
            "legacy",
            0,
            10,
            "",
        )],
        "svc-http",
    );
    let out = run_producer(&socket, &format!("{legacy}\n"));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let acks = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(acks.contains("\"accepted_spans\":1"), "acks={acks}");
    let (status, body) = http(
        &socket,
        "GET",
        &format!("/v1/traces/explain?trace_id={TRACE_OBI_ONLY}"),
    );
    assert_eq!(status, 200, "body={body}");
    assert!(
        body.contains("\"provenance_counts\":{\"obi\":0,\"sdk\":0,\"unknown\":1}"),
        "body={body}"
    );

    let (_, body) = http(&socket, "DELETE", "/revoke");
    assert_eq!(body, "{\"state\":\"revoked\"}");
    let _ = serve.wait();
    assert!(!socket.exists());
}

#[test]
fn obi_declaration_errors_are_usage_errors() {
    // Etiqueta de productor sin servicio objetivo: error de uso
    // (2), nunca un supervisor a medias.
    let socket = test_socket("baddecl");
    let out = Command::new(bin())
        .arg("serve")
        .arg("--socket")
        .arg(&socket)
        .arg("--obi-producer")
        .arg("sin-servicio")
        .arg("--")
        .args(["/bin/sleep", "1"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(2),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!socket.exists());
}

/// Laboratorio BEG-100 (DoD): prueba equipada declarando
/// versión, procedencia y vigencia sobre el **doble fiel
/// etiquetado** (`begira otlp-producer` stub, fiel al
/// contrato OTLP/JSON de BEG-029).
///
/// LÍMITE declarado: no hay un laboratorio con un productor
/// OBI real en esta máquina y no se instalan sondas; la
/// prueba con productor real sigue el procedimiento de
/// `src/obi.rs` en el entorno que lo tenga. Aquí se contrasta
/// el mismo flujo con productor autorizado (doble) y sin él,
/// y los saltos del reloj civil se inyectan en los unitarios
/// de `obi.rs`/`otlp.rs` con relojes separados.
#[test]
fn obi_lab_doble_fiel_declara_version_procedencia_y_vigencia() {
    // Versión declarada: la del binario bajo prueba.
    let out = Command::new(bin())
        .arg("version")
        .output()
        .unwrap();
    assert!(out.status.success(), "begira version falló");
    let version = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert_eq!(version, format!("begira {}", env!("CARGO_PKG_VERSION")));

    let socket = test_socket("lab100");
    let mut serve = spawn_serve(
        &socket,
        &["--obi-service", "svc-http", "--obi-producer", "doble-fiel-beg100"],
    );
    wait_socket(&socket);

    // Procedencia antes de entregar: solo declarada.
    let (status, body) = http(&socket, "GET", "/v1/obi/status");
    assert_eq!(status, 200, "body={body}");
    assert!(
        body.contains("\"producer_source\":\"declared\""),
        "version={version} body={body}"
    );
    assert!(body.contains("\"producer_observed\":false"), "body={body}");
    assert!(body.contains("\"producer_detected\":false"), "body={body}");

    // El doble fiel entrega una medición en ámbito.
    let obi_only = payload(
        &[span_json(
            TRACE_OBI_ONLY,
            "0000000000000101",
            None,
            "GET /health",
            0,
            100,
            &source_extra("obi"),
        )],
        "svc-http",
    );
    let out = run_producer(&socket, &format!("{obi_only}\n"));
    assert!(
        out.status.success(),
        "doble fiel falló: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // Procedencia observada + vigencia monotónica declaradas.
    let (status, body) = http(&socket, "GET", "/v1/obi/status");
    assert_eq!(status, 200, "body={body}");
    assert!(
        body.contains("\"producer_source\":\"observed\""),
        "version={version} body={body}"
    );
    assert!(body.contains("\"producer_observed\":true"), "body={body}");
    assert!(body.contains("\"producer_detected\":true"), "body={body}");
    assert!(
        body.contains("\"availability\":\"recently_observed\""),
        "body={body}"
    );
    assert!(
        body.contains("\"freshness_clock\":\"monotonic\""),
        "body={body}"
    );
    assert!(
        body.contains("\"civil_time_role\":\"context_only\""),
        "body={body}"
    );
    assert!(body.contains("\"freshness_window_ms\":30000"), "body={body}");
    assert!(
        body.contains("\"last_sample_age_ms\":")
            && !body.contains("\"last_sample_age_ms\":null"),
        "body={body}"
    );
    assert!(
        body.contains("\"last_sample_at_unix_ms\":")
            && !body.contains("\"last_sample_at_unix_ms\":null"),
        "body={body}"
    );
    assert!(
        body.contains("\"last_sample_at_monotonic_ms\":")
            && !body.contains("\"last_sample_at_monotonic_ms\":null"),
        "body={body}"
    );

    // La explicación de la operación declara la misma base.
    let (status, body) = http(
        &socket,
        "GET",
        &format!("/v1/traces/explain?trace_id={TRACE_OBI_ONLY}"),
    );
    assert_eq!(status, 200, "body={body}");
    assert!(
        body.contains("\"producer_source\":\"observed\""),
        "body={body}"
    );
    assert!(
        body.contains("\"freshness_clock\":\"monotonic\""),
        "body={body}"
    );

    let (_, body) = http(&socket, "DELETE", "/revoke");
    assert_eq!(body, "{\"state\":\"revoked\"}");
    let _ = serve.wait();
    assert!(!socket.exists());
}
