//! Integración BEG-017: `begira nextdraw resolve` frente a
//! transcripciones de lecturas del puente WebMCP de NextDraw ya
//! ejecutadas por el anfitrión autorizado (JSONL por stdin).
//!
//! La app real de NextDraw no expone WebMCP en este entorno
//! (`navigator.modelContext`/`document.modelContext` undefined en
//! Chromium headless; sonda en
//! `tests/fixtures/beg-017/sonda-nextdraw.txt`, y los tests propios
//! del adaptador de NextDraw en verde en
//! `tests/fixtures/beg-017/node-nextdraw-webmcp.txt`). Por eso el
//! camino feliz se verifica con transcripciones construidas desde
//! la forma pública real del contrato v1 (`contract_element` en el
//! núcleo de NextDraw): son un doble etiquetado, nunca la app.
//!
//! Matriz: texto vinculado por boundText con zoom distinto, dos
//! documentos con el mismo id (el ajeno se descarta), referencia
//! caducada marcada, sin puente con recorrido humano, y uso.
//!
//! BEG-045: el elemento devuelto debe ser el solicitado (otro
//! texto del mismo contenedor no se atribuye a la marca) y el
//! diagnóstico distingue `bridge_state` ausente/desconocido/
//! consultado. Toda transcripción de lecturas declara ahora su
//! disponibilidad con una línea `availability` (sin ella el
//! puente queda `unknown` y no se lee nada). El montaje sigue
//! siendo doble fiel etiquetado: el puente WebMCP real no se
//! expone en el Chrome 159 de esta máquina (sonda BEG-017), así
//! que el montaje CDP real de BEG-018/BEG-044 —que ejercita el
//! recibo de autoguardado, no este puente— no sustituye esta vía.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn resolve(stdin: &str) -> Output {
    let mut child = Command::new(bin())
        .args([
            "nextdraw",
            "resolve",
            "--container",
            "box-1",
            "--instance",
            "inst-a",
            "--document",
            "doc-a",
            "--source",
            "webmcp-doc-a",
            "--revision",
            "7",
            "--view",
            "100%",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("lanzar begira nextdraw");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(stdin.as_bytes())
        .expect("escribir transcripción");
    child.wait_with_output().expect("esperar salida")
}

const STAMP_A: &str = r#"{"instance":"inst-a","document":"doc-a","source":"webmcp-doc-a","revision":"7","view":"150%"}"#;
const STAMP_B: &str = r#"{"instance":"inst-b","document":"doc-b","source":"webmcp-doc-b","revision":"7","view":"100%"}"#;
const STAMP_STALE: &str = r#"{"instance":"inst-a","document":"doc-a","source":"webmcp-doc-a","revision":"8","view":"100%"}"#;

const CONTAINER: &str = r#"{"id":"box-1","kind":"rectangle","order":0,
    "label":{"text":"Etiqueta del contenedor","source":"bound-text"},
    "meta":{"name":"Caja","alt":null,"description":null},
    "bounds":{"x":10.0,"y":20.0,"width":120.0,"height":80.0,"angle":0.0},
    "frame":null,"groups":[],"locked":false,"container":null,"directed":false,
    "bindings":{"start":null,"end":null,"boundText":"txt-1","attached":[]},
    "capabilities":{"readable":true,"editable":true}}"#;
const TEXT: &str = r#"{"id":"txt-1","kind":"text","order":1,
    "label":{"text":"Hola, texto vinculado","source":"text"},
    "meta":{"name":null,"alt":null,"description":null},
    "bounds":{"x":15.0,"y":40.0,"width":100.0,"height":20.0,"angle":0.0},
    "frame":null,"groups":[],"locked":false,"container":"box-1","directed":false,
    "bindings":{"start":null,"end":null,"boundText":null,"attached":[]},
    "capabilities":{"readable":true,"editable":true}}"#;

fn get_line(id: &str, stamp: &str, element: &str) -> String {
    // Una línea JSONL por lectura: el fixture va en una sola línea.
    let element = element.split_whitespace().collect::<Vec<_>>().join(" ");
    format!(r#"{{"op":"getElement","id":"{id}","stamp":{stamp},"element":{element}}}"#)
}

const AVAILABLE: &str = "{\"op\":\"availability\",\"status\":\"available\"}";

fn with_availability(lines: &[String]) -> String {
    let mut out = String::from(AVAILABLE);
    out.push('\n');
    for line in lines {
        out.push_str(line);
        out.push('\n');
    }
    out
}

#[test]
fn resuelve_texto_vinculado_con_cambio_de_zoom() {
    // Referencia capturada al 100%; las lecturas llegan al 150%.
    let stdin = with_availability(&[
        get_line("box-1", STAMP_A, CONTAINER),
        get_line("txt-1", STAMP_A, TEXT),
    ]);
    let out = resolve(&stdin);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert!(stdout.contains(r#""bridge_state":"consulted""#), "{stdout}");
    assert!(stdout.contains(r#""resolved":true"#), "{stdout}");
    assert!(stdout.contains(r#""text_id":"txt-1""#), "{stdout}");
    assert!(stdout.contains("Hola, texto vinculado"), "{stdout}");
    assert!(stdout.contains(r#""view":"150%""#), "{stdout}");
    assert!(stdout.contains(r#""document":"doc-a""#), "{stdout}");
    assert!(!stdout.contains("Etiqueta del contenedor"), "{stdout}");
}

#[test]
fn documento_ajeno_con_mismo_id_se_descarta() {
    let stdin = with_availability(&[get_line("box-1", STAMP_B, CONTAINER)]);
    let out = resolve(&stdin);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains(r#""outcome":"foreign_discarded""#), "{stdout}");
    assert!(stdout.contains(r#""seen_document":"doc-b""#), "{stdout}");
    assert!(!stdout.contains("Hola"), "{stdout}");
}

#[test]
fn revision_caducada_queda_marcada() {
    let stdin = with_availability(&[get_line("box-1", STAMP_STALE, CONTAINER)]);
    let out = resolve(&stdin);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains(r#""outcome":"stale_reference""#), "{stdout}");
    assert!(stdout.contains(r#""expected_revision":"7""#), "{stdout}");
    assert!(stdout.contains(r#""seen_revision":"8""#), "{stdout}");
}

#[test]
fn sin_puente_se_explica_y_no_se_lee() {
    let stdin = "{\"op\":\"availability\",\"status\":\"unsupported\",\"missing\":\"WebMCP ausente en el navegador\"}\n";
    let out = resolve(stdin);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains(r#""outcome":"no_bridge""#), "{stdout}");
    assert!(stdout.contains(r#""bridge_state":"absent""#), "{stdout}");
    assert!(stdout.contains(r#""human_route":true"#), "{stdout}");
    assert!(stdout.contains("WebMCP ausente"), "{stdout}");
}

#[test]
fn diagnose_declara_el_puente_que_falta() {
    let out = Command::new(bin())
        .args(["nextdraw", "diagnose"])
        .output()
        .expect("lanzar diagnose");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains(r#""outcome":"no_bridge""#), "{stdout}");
    assert!(stdout.contains(r#""bridge_state":"absent""#), "{stdout}");
    assert!(stdout.contains("modelContext"), "{stdout}");
    assert!(stdout.contains("getElement"), "{stdout}");
    assert!(stdout.contains(r#""human_route":true"#), "{stdout}");
}

#[test]
fn uso_incorrecto_sale_2_sin_resolver() {
    let out = Command::new(bin())
        .args(["nextdraw", "resolve", "--container", "box-1"])
        .output()
        .expect("lanzar begira nextdraw");
    assert_eq!(out.status.code(), Some(2));
}

// ── BEG-045 ──

const TEXT_SEGUNDO: &str = r#"{"id":"txt-2","kind":"text","order":2,
    "label":{"text":"Segundo texto del mismo contenedor","source":"text"},
    "meta":{"name":null,"alt":null,"description":null},
    "bounds":{"x":15.0,"y":40.0,"width":100.0,"height":20.0,"angle":0.0},
    "frame":null,"groups":[],"locked":false,"container":"box-1","directed":false,
    "bindings":{"start":null,"end":null,"boundText":null,"attached":[]},
    "capabilities":{"readable":true,"editable":true}}"#;

#[test]
fn otro_texto_del_mismo_contenedor_no_se_atribuye() {
    // El contenedor nombra a txt-1; la línea pide txt-1 pero el
    // elemento devuelto es txt-2, también texto de box-1 en regla.
    // Recibido ≠ solicitado: se detiene sin atribuir su texto.
    let stdin = with_availability(&[
        get_line("box-1", STAMP_A, CONTAINER),
        get_line("txt-1", STAMP_A, TEXT_SEGUNDO),
    ]);
    let out = resolve(&stdin);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains(r#""outcome":"inconsistent_link""#), "{stdout}");
    assert!(stdout.contains(r#""detail":"text_id_mismatch""#), "{stdout}");
    assert!(stdout.contains(r#""bridge_state":"consulted""#), "{stdout}");
    assert!(!stdout.contains("Segundo texto"), "{stdout}");
    assert!(!stdout.contains(r#""resolved":true"#), "{stdout}");
}

#[test]
fn sin_declaracion_de_disponibilidad_no_resuelve_y_lo_dice() {
    // Lecturas completas y correctas, pero nadie declaró el
    // puente: el diagnóstico dice `unknown`, no finge consulta
    // ni afirma ausencia, y no resuelve.
    let stdin = format!(
        "{}\n{}\n",
        get_line("box-1", STAMP_A, CONTAINER),
        get_line("txt-1", STAMP_A, TEXT)
    );
    let out = resolve(&stdin);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains(r#""outcome":"no_bridge""#), "{stdout}");
    assert!(stdout.contains(r#""bridge_state":"unknown""#), "{stdout}");
    assert!(!stdout.contains("Hola"), "{stdout}");
}

// ── BEG-091: página con avance y límites válidos ──

const BOX_SIN_VINCULO: &str = r#"{"id":"box-1","kind":"rectangle","label":{"text":null,"source":"none"},"container":null,"bindings":{"boundText":null}}"#;
const TEXT_EN_PAGINA: &str = r#"{"id":"txt-9","kind":"text","label":{"text":"Texto en página","source":"text"},"container":"box-1","bindings":{"boundText":null}}"#;
const TEXT_OTRO: &str = r#"{"id":"txt-2","kind":"text","label":{"text":"Otro texto","source":"text"},"container":null,"bindings":{"boundText":null}}"#;
const STAMP_7: &str = r#"{"instance":"inst-a","document":"doc-a","source":"webmcp-doc-a","revision":"7","view":"100%"}"#;

fn page_line(elements: &[&str], total: usize, offset: usize, next_offset: usize) -> String {
    format!(
        r#"{{"op":"queryTextPage","stamp":{STAMP_7},"elements":[{}],"total":{total},"offset":{offset},"nextOffset":{next_offset}}}"#,
        elements.join(",")
    )
}

#[test]
fn pagina_sin_avance_no_resuelve_por_el_respaldo() {
    // Primera página vacía sin avance (nextOffset == offset < total)
    // y segunda página offset 0 con el texto: la primera página ya
    // invalida el escaneo; el texto no se atribuye.
    let stdin = with_availability(&[
        get_line("box-1", STAMP_7, BOX_SIN_VINCULO),
        page_line(&[], 2, 0, 0),
        page_line(&[TEXT_EN_PAGINA, TEXT_OTRO], 2, 0, 2),
    ]);
    let out = resolve(&stdin);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains(r#""outcome":"read_failed""#), "{stdout}");
    assert!(!stdout.contains("Texto en página"), "{stdout}");
    assert!(!stdout.contains(r#""resolved":true"#), "{stdout}");
}

#[test]
fn pagina_mas_ancha_que_el_total_no_resuelve() {
    // total=1 pero la ventana trae 2 elementos: la página excede
    // el total declarado aunque nextOffset quede en el mínimo.
    let stdin = with_availability(&[
        get_line("box-1", STAMP_7, BOX_SIN_VINCULO),
        page_line(&[TEXT_OTRO, TEXT_EN_PAGINA], 1, 0, 1),
    ]);
    let out = resolve(&stdin);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains(r#""outcome":"read_failed""#), "{stdout}");
    assert!(!stdout.contains("Texto en página"), "{stdout}");
}

#[test]
fn zoom_distinto_entre_contenedor_y_texto_detiene() {
    const STAMP_A_100: &str =
        r#"{"instance":"inst-a","document":"doc-a","source":"webmcp-doc-a","revision":"7","view":"100%"}"#;
    // El contenedor llega al 150% (STAMP_A) y el texto al 100%:
    // la vista cambió durante la resolución.
    let stdin = with_availability(&[
        get_line("box-1", STAMP_A, CONTAINER),
        get_line("txt-1", STAMP_A_100, TEXT),
    ]);
    let out = resolve(&stdin);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains(r#""outcome":"read_failed""#), "{stdout}");
    assert!(stdout.contains("vista"), "{stdout}");
    assert!(!stdout.contains("Hola"), "{stdout}");
}
