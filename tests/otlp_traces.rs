//! Integración BEG-029: explicar qué tramo de una operación
//! observada tardó más, con ingesta OTLP/JSON autorizada.
//!
//! El supervisor (`begira serve`) ingiere en `POST /v1/traces` y
//! explica en `GET /v1/traces/explain`; los emisores son procesos
//! separados (`begira otlp-producer`, y peticiones crudas por el
//! socket para cabeceras). Matriz DoD:
//! - cola: la espera entre tramos hijos se atribuye al tiempo
//!   propio del padre y es lo más largo;
//! - concurrencia: dos operaciones simultáneas entrelazadas no se
//!   vinculan por reloj (grupos solo por `traceId`);
//! - IDs perdidos: tramo huérfano declarado parcial, sin rellenar;
//! - medidas duplicadas: mismo tramo dos veces, deduplicado y
//!   declarado;
//! - saneamiento: cabeceras, eventos y atributos no permitidos
//!   no aparecen en ninguna evidencia expuesta (solo conteos);
//! - enlace explícito: `links` a trabajo asíncrono presente y
//!   enlace a la operación de BEG-015 resuelto por IDs.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn test_socket(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("begira-otlp-{tag}-{}.sock", std::process::id()));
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

/// POST crudo con cabeceras extra y cuerpo (para ejercitar que
/// las cabeceras nunca se exponen, AC#3).
fn http_post_raw(socket: &Path, target: &str, extra_headers: &str, body: &str) -> (u16, String) {
    let mut s = UnixStream::connect(socket).expect("conectar al socket");
    s.write_all(
        format!(
            "POST {target} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra_headers}Connection: close\r\n\r\n{body}",
            body.len()
        )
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

/// Emisor externo como proceso separado: una carga OTLP/JSON por
/// línea de stdin; devuelve stdout completo (informes).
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

const TRACE_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const TRACE_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const TRACE_C: &str = "cccccccccccccccccccccccccccccccc";
const TRACE_D: &str = "dddddddddddddddddddddddddddddddd";
const TRACE_E: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
const TRACE_F: &str = "ffffffffffffffffffffffffffffffff";

#[test]
fn otlp_matrix_queue_concurrency_orphan_duplicate_and_sanitization() {
    let socket = test_socket("matrix");
    let mut serve = spawn_serve(&socket);
    wait_socket(&socket);

    // Hecho de dominio BEG-015 previo: el enlace begira.* de la
    // traza A debe resolver contra esta operación por IDs.
    let (status, _) = http(
        &socket,
        "POST",
        "/domain/capabilities?instance=ext-1&acceptance=true&confirmation=true&rejection=true",
    );
    assert_eq!(status, 200);
    let (status, _) = http(
        &socket,
        "POST",
        "/domain/facts?instance=ext-1&operation=op-1&kind=accepted",
    );
    assert_eq!(status, 200);

    // Cola (A): raíz 0..100, hijos 0..10 y 90..100. La espera de
    // 80 ns entre hijos es tiempo propio de la raíz: lo más largo.
    let root_extra = ",\"attributes\":[{\"key\":\"begira.instance\",\"value\":{\"stringValue\":\"ext-1\"}},{\"key\":\"begira.operation\",\"value\":{\"stringValue\":\"op-1\"}}]";
    let body_a = payload(
        &[
            span_json(
                TRACE_A,
                "00000000000000a0",
                None,
                "root",
                0,
                100,
                root_extra,
            ),
            span_json(
                TRACE_A,
                "00000000000000a1",
                Some("00000000000000a0"),
                "first",
                0,
                10,
                "",
            ),
            span_json(
                TRACE_A,
                "00000000000000a2",
                Some("00000000000000a0"),
                "second",
                90,
                100,
                "",
            ),
        ],
        "svc-a",
    );
    let out = run_otlp_producer(&socket, &format!("{body_a}\n"));
    assert!(
        out.status.success(),
        "otlp-producer falló: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let acks = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(acks.contains("\"accepted_spans\":3"), "acks={acks}");

    // Concurrencia (B): operación simultánea y entrelazada en el
    // tiempo con A; jamás debe fusionarse por proximidad horaria.
    let body_b = payload(
        &[span_json(
            TRACE_B,
            "00000000000000b1",
            None,
            "op-b",
            10,
            50,
            "",
        )],
        "svc-b",
    );
    let out = run_otlp_producer(&socket, &format!("{body_b}\n"));
    assert!(
        out.status.success(),
        "acks B={}",
        String::from_utf8_lossy(&out.stdout)
    );

    // Asíncrono (E): enlace explícito al tramo de B por links.
    let link_extra = ",\"links\":[{\"traceId\":\"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\",\"spanId\":\"00000000000000b1\"}]";
    let body_e = payload(
        &[span_json(
            TRACE_E,
            "00000000000000e1",
            None,
            "producer",
            0,
            10,
            link_extra,
        )],
        "svc-e",
    );
    let out = run_otlp_producer(&socket, &format!("{body_e}\n"));
    assert!(
        out.status.success(),
        "acks E={}",
        String::from_utf8_lossy(&out.stdout)
    );

    // IDs perdidos (C): huérfano con padre ausente → parcial.
    let body_c = payload(
        &[span_json(
            TRACE_C,
            "00000000000000c1",
            Some("0000000000000999"),
            "orphan",
            0,
            10,
            "",
        )],
        "svc-c",
    );
    let out = run_otlp_producer(&socket, &format!("{body_c}\n"));
    assert!(out.status.success());

    // Duplicada (D): el mismo tramo dos veces en una carga.
    let dup = span_json(TRACE_D, "00000000000000d1", None, "op-d", 0, 10, "");
    let body_d = payload(&[dup.clone(), dup], "svc-d");
    let out = run_otlp_producer(&socket, &format!("{body_d}\n"));
    assert!(out.status.success());
    let acks_d = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(
        acks_d.contains("\"duplicates\":1") && acks_d.contains("\"accepted_spans\":1"),
        "acks_d={acks_d}"
    );

    // Saneamiento (F): cabecera con secreto + atributos ajenos,
    // eventos y status con mensaje; nada debe exponerse.
    let secret_extra = ",\"attributes\":[{\"key\":\"http.authorization\",\"value\":{\"stringValue\":\"Bearer SECRET_TOKEN\"}},{\"key\":\"db.statement\",\"value\":{\"stringValue\":\"SELECT secreto\"}}],\"events\":[{\"name\":\"ev\",\"attributes\":[{\"key\":\"csv\",\"value\":{\"stringValue\":\"SECRETO\"}}]}],\"status\":{\"code\":2,\"message\":\"fallo secreto\"}";
    let body_f = payload(
        &[span_json(
            TRACE_F,
            "00000000000000f1",
            None,
            "op-f",
            0,
            10,
            secret_extra,
        )],
        "svc-f",
    );
    let (status, body) = http_post_raw(
        &socket,
        "/v1/traces",
        "Authorization: Bearer SECRET_TOKEN\r\nX-Api-Key: SECRET_KEY\r\n",
        &body_f,
    );
    assert_eq!(status, 200, "body={body}");
    assert!(
        !body.contains("SECRET_TOKEN"),
        "el acuse expone el secreto: {body}"
    );
    assert!(
        body.contains("\"attributes\":3"),
        "conteo de descarte: {body}"
    );

    // --- Explicación de A: cola atribuida a la raíz + enlace BEG-015.
    let (status, body) = http(
        &socket,
        "GET",
        &format!("/v1/traces/explain?trace_id={TRACE_A}"),
    );
    assert_eq!(status, 200, "body={body}");
    assert!(body.contains("\"partial\":false"), "body={body}");
    assert!(
        body.contains("\"longest\":{\"kind\":\"span\",\"span_id\":\"00000000000000a0\",\"name\":\"root\",\"duration_ns\":80}"),
        "body={body}"
    );
    assert!(
        body.contains("\"domain_link\":{\"instance\":\"ext-1\",\"operation\":\"op-1\",\"resolved\":true,\"state\":\"pending\"}"),
        "body={body}"
    );
    assert!(body.contains("\"envelope_ns\":100"), "body={body}");
    assert!(!body.contains(TRACE_B), "A no debe mencionar a B: {body}");

    // --- Concurrencia: B es su propia operación, sin mezcla por reloj.
    let (status, body_b_explain) = http(
        &socket,
        "GET",
        &format!("/v1/traces/explain?trace_id={TRACE_B}"),
    );
    assert_eq!(status, 200);
    assert!(
        body_b_explain.contains("\"span_count\":1"),
        "body={body_b_explain}"
    );
    assert!(
        body_b_explain.contains("\"envelope_ns\":40"),
        "body={body_b_explain}"
    );
    assert!(
        !body_b_explain.contains(TRACE_A),
        "B no debe mencionar a A: {body_b_explain}"
    );

    // --- Asíncrono: E enlaza a B solo por el link explícito.
    let (status, body) = http(
        &socket,
        "GET",
        &format!("/v1/traces/explain?trace_id={TRACE_E}"),
    );
    assert_eq!(status, 200);
    assert!(
        body.contains("\"to_trace_id\":\"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\",\"to_span_id\":\"00000000000000b1\",\"target_present\":true"),
        "body={body}"
    );
    assert!(body.contains("\"partial\":false"), "body={body}");

    // --- Huérfano parcial: padre ausente y raíz ausente, sin rellenar.
    let (status, body) = http(
        &socket,
        "GET",
        &format!("/v1/traces/explain?trace_id={TRACE_C}"),
    );
    assert_eq!(status, 200);
    assert!(body.contains("\"partial\":true"), "body={body}");
    assert!(body.contains("\"missing_parent\""), "body={body}");
    assert!(body.contains("\"root_missing\""), "body={body}");

    // --- Duplicado: deduplicado, declarado, sin parcialidad por ello.
    let (status, body) = http(
        &socket,
        "GET",
        &format!("/v1/traces/explain?trace_id={TRACE_D}"),
    );
    assert_eq!(status, 200);
    assert!(body.contains("\"span_count\":1"), "body={body}");
    assert!(
        body.contains("\"duplicates\":[{\"span_id\":\"00000000000000d1\",\"count\":1}]"),
        "body={body}"
    );
    assert!(body.contains("\"partial\":false"), "body={body}");

    // --- Saneamiento AC#3: ningún secreto en evidencia expuesta.
    let (status, body_f_explain) = http(
        &socket,
        "GET",
        &format!("/v1/traces/explain?trace_id={TRACE_F}"),
    );
    assert_eq!(status, 200);
    for secret in ["SECRET_TOKEN", "SECRET_KEY", "SECRETO", "secreto"] {
        assert!(
            !body_f_explain.contains(secret),
            "{secret} en explicación F: {body_f_explain}"
        );
    }
    assert!(
        body_f_explain.contains("\"attributes\":3"),
        "body={body_f_explain}"
    );
    assert!(
        body_f_explain.contains("\"events\":1"),
        "body={body_f_explain}"
    );

    // Listado y marca: tampoco exponen secretos.
    let (status, list) = http(&socket, "GET", "/v1/traces");
    assert_eq!(status, 200);
    assert!(list.contains("\"trace_count\":6"), "list={list}");
    assert!(list.contains("\"format\":\"otlp_json\""), "list={list}");
    assert!(!list.contains("SECRET_TOKEN"), "list={list}");

    let (status, mark) = http(&socket, "POST", "/mark");
    assert_eq!(status, 200);
    assert!(mark.contains("otlp_ingested"), "mark={mark}");
    assert!(!mark.contains("SECRET"), "mark={mark}");
    let (status, evidence) = http(&socket, "GET", "/evidence");
    assert_eq!(status, 200);
    assert!(!evidence.contains("SECRET"), "evidence={evidence}");

    // --- Errores declarados: carga mal formada, traza ausente, id malo.
    let (status, body) = http_post_raw(&socket, "/v1/traces", "", "not json");
    assert_eq!(status, 400);
    assert!(body.contains("invalid_otlp"), "body={body}");
    let (status, _) = http(
        &socket,
        "GET",
        "/v1/traces/explain?trace_id=99999999999999999999999999999999",
    );
    assert_eq!(status, 404);
    let (status, _) = http(&socket, "GET", "/v1/traces/explain?trace_id=nope");
    assert_eq!(status, 400);

    let (_, body) = http(&socket, "DELETE", "/revoke");
    assert_eq!(body, "{\"state\":\"revoked\"}");
    let _ = serve.wait();
    assert!(!socket.exists());
}

#[test]
fn otlp_invalid_parent_reference_is_partial_coverage() {
    // BEG-064 AC#3 por HTTP: una referencia de padre presente
    // pero mal formada es cobertura incompleta declarada
    // (`invalid_parent_reference`), distinta del padre válido
    // ausente (`missing_parent`), y no cuenta como raíz.
    let socket = test_socket("invalid-parent");
    let mut serve = spawn_serve(&socket);
    wait_socket(&socket);
    let trace = "55555555555555555555555555555555";
    let body = payload(
        &[span_json(trace, "00000000000000a1", Some("no-es-hex!!"), "raro", 0, 10, "")],
        "svc-invalida",
    );
    let (status, body) = http_post_raw(&socket, "/v1/traces", "", &body);
    assert_eq!(status, 200, "body={body}");
    assert!(!body.contains("no-es-hex"), "body={body}");

    let (status, explain) = http(
        &socket,
        "GET",
        &format!("/v1/traces/explain?trace_id={trace}"),
    );
    assert_eq!(status, 200, "body={explain}");
    assert!(explain.contains("\"partial\":true"), "body={explain}");
    assert!(
        explain.contains("\"invalid_parent_reference\""),
        "body={explain}"
    );
    assert!(
        explain.contains("\"root_missing\""),
        "body={explain}"
    );
    assert!(
        !explain.contains("\"missing_parent\""),
        "body={explain}"
    );
    assert!(
        explain.contains("\"parent_span_id\":null"),
        "body={explain}"
    );
    assert!(!explain.contains("no-es-hex"), "body={explain}");

    let (status, list) = http(&socket, "GET", "/v1/traces");
    assert_eq!(status, 200, "body={list}");
    assert!(
        list.contains("\"invalid_parent_reference\""),
        "body={list}"
    );
    assert!(!list.contains("no-es-hex"), "body={list}");

    let (_, body) = http(&socket, "DELETE", "/revoke");
    assert_eq!(body, "{\"state\":\"revoked\"}");
    let _ = serve.wait();
    assert!(!socket.exists());
}

/// BEG-097 por socket: enlace inválido, padre propio y ciclo
/// se declaran en el listado y en el detalle; dos lectores
/// concurrentes por socket obtienen el mismo detalle; y una
/// traza de 4096 tramos disjuntos se abre por socket con el
/// listado y el detalle cronometrados por separado (p95 solo
/// impreso, sin aserción de tiempos).
#[test]
fn otlp_beg097_marks_two_socket_readers_and_4096_disjoint() {
    let socket = test_socket("beg097");
    let mut serve = spawn_serve(&socket);
    wait_socket(&socket);

    let t_link = "11111111111111111111111111111111";
    let t_self = "22222222222222222222222222222222";
    let t_cycle = "33333333333333333333333333333333";
    let bad_link = ",\"links\":[{\"traceId\":\"noeshexlink\",\"spanId\":\"00000000000000b1\"}]";
    let bodies = [
        payload(
            &[span_json(t_link, "00000000000000a0", None, "root", 0, 10, bad_link)],
            "svc",
        ),
        payload(
            &[span_json(
                t_self,
                "00000000000000a0",
                Some("00000000000000a0"),
                "self",
                0,
                10,
                "",
            )],
            "svc",
        ),
        payload(
            &[
                span_json(t_cycle, "00000000000000a0", Some("00000000000000b0"), "x", 0, 10, ""),
                span_json(t_cycle, "00000000000000b0", Some("00000000000000a0"), "y", 0, 10, ""),
            ],
            "svc",
        ),
    ];
    for body in &bodies {
        let (status, ack) = http_post_raw(&socket, "/v1/traces", "", body);
        assert_eq!(status, 200, "ack={ack}");
    }

    let mark_near = |body: &str, trace: &str, mark: &str| {
        let at = body
            .find(&format!("\"trace_id\":\"{trace}\""))
            .unwrap_or_else(|| panic!("{trace} no está en el cuerpo: {body}"));
        let slice = &body[at..(at + 320).min(body.len())];
        assert!(slice.contains(mark), "{trace} sin {mark} cerca: {slice}");
    };

    let (status, list) = http(&socket, "GET", "/v1/traces");
    assert_eq!(status, 200, "list={list}");
    mark_near(&list, t_link, "\"invalid_link_reference\"");
    mark_near(&list, t_self, "\"self_parent_reference\"");
    mark_near(&list, t_cycle, "\"parent_cycle\"");
    assert!(!list.contains("noeshexlink"), "list={list}");

    for (trace, mark) in [
        (t_link, "\"invalid_link_reference\""),
        (t_self, "\"self_parent_reference\""),
        (t_cycle, "\"parent_cycle\""),
    ] {
        let (status, detail) = http(
            &socket,
            "GET",
            &format!("/v1/traces/explain?trace_id={trace}"),
        );
        assert_eq!(status, 200, "detail={detail}");
        assert!(detail.contains("\"partial\":true"), "detail={detail}");
        assert!(detail.contains(mark), "detail={detail}");
        assert!(!detail.contains("noeshexlink"), "detail={detail}");
    }

    // Dos lectores concurrentes por socket sobre el ciclo.
    let mut readers = Vec::new();
    for _ in 0..2 {
        let path = socket.clone();
        readers.push(std::thread::spawn(move || {
            http(
                &path,
                "GET",
                &format!("/v1/traces/explain?trace_id={t_cycle}"),
            )
            .1
        }));
    }
    let first = readers.remove(0).join().unwrap();
    let second = readers.remove(0).join().unwrap();
    assert_eq!(first, second);
    assert!(first.contains("\"parent_cycle\""), "detail={first}");

    // 4096 disjuntos por socket: acuse, listado y detalle.
    let t_big = "44444444444444444444444444444444";
    let mut spans = Vec::new();
    for k in 0..4096u64 {
        spans.push(span_json(
            t_big,
            &format!("{:016x}", 0x1000 + k),
            None,
            "s",
            k * 10,
            k * 10 + 5,
            "",
        ));
    }
    let (status, ack) = http_post_raw(&socket, "/v1/traces", "", &payload(&spans, "svc"));
    assert_eq!(status, 200, "ack={ack}");
    assert!(
        ack.contains("\"accepted_spans\":4096"),
        "ack={ack}"
    );

    // Dos lectores concurrentes sobre el detalle grande.
    let mut readers = Vec::new();
    for _ in 0..2 {
        let path = socket.clone();
        readers.push(std::thread::spawn(move || {
            http(
                &path,
                "GET",
                &format!("/v1/traces/explain?trace_id={t_big}"),
            )
            .1
        }));
    }
    let first = readers.remove(0).join().unwrap();
    let second = readers.remove(0).join().unwrap();
    assert_eq!(first, second);
    assert!(first.contains("\"span_count\":4096"), "bytes={}", first.len());
    assert!(first.contains("\"overlaps\":[]"), "bytes={}", first.len());

    // p95 por socket, listado y detalle por separado (solo impreso).
    let p95 = |mut samples_us: Vec<u128>| {
        samples_us.sort();
        let idx = (samples_us.len() * 95 / 100).min(samples_us.len() - 1);
        samples_us[idx]
    };
    let mut list_us = Vec::new();
    for _ in 0..5 {
        let started = Instant::now();
        let (status, _) = http(&socket, "GET", "/v1/traces");
        assert_eq!(status, 200);
        list_us.push(started.elapsed().as_micros());
    }
    let mut detail_us = Vec::new();
    for _ in 0..5 {
        let started = Instant::now();
        let (status, _) = http(
            &socket,
            "GET",
            &format!("/v1/traces/explain?trace_id={t_big}"),
        );
        assert_eq!(status, 200);
        detail_us.push(started.elapsed().as_micros());
    }
    eprintln!(
        "BEG097 socket n=4096_disjuntos list_p95_us={} detail_p95_us={} detail_bytes={}",
        p95(list_us),
        p95(detail_us),
        first.len()
    );

    let (_, body) = http(&socket, "DELETE", "/revoke");
    assert_eq!(body, "{\"state\":\"revoked\"}");
    let _ = serve.wait();
    assert!(!socket.exists());
}

#[test]
fn otlp_producer_rejects_missing_socket() {
    let out = Command::new(bin())
        .arg("otlp-producer")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}
