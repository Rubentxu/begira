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

#[test]
fn resuelve_texto_vinculado_con_cambio_de_zoom() {
    // Referencia capturada al 100%; las lecturas llegan al 150%.
    let stdin = format!(
        "{}\n{}\n",
        get_line("box-1", STAMP_A, CONTAINER),
        get_line("txt-1", STAMP_A, TEXT)
    );
    let out = resolve(&stdin);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert!(stdout.contains(r#""resolved":true"#), "{stdout}");
    assert!(stdout.contains(r#""text_id":"txt-1""#), "{stdout}");
    assert!(stdout.contains("Hola, texto vinculado"), "{stdout}");
    assert!(stdout.contains(r#""view":"150%""#), "{stdout}");
    assert!(stdout.contains(r#""document":"doc-a""#), "{stdout}");
    assert!(!stdout.contains("Etiqueta del contenedor"), "{stdout}");
}

#[test]
fn documento_ajeno_con_mismo_id_se_descarta() {
    let stdin = format!("{}\n", get_line("box-1", STAMP_B, CONTAINER));
    let out = resolve(&stdin);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains(r#""outcome":"foreign_discarded""#), "{stdout}");
    assert!(stdout.contains(r#""seen_document":"doc-b""#), "{stdout}");
    assert!(!stdout.contains("Hola"), "{stdout}");
}

#[test]
fn revision_caducada_queda_marcada() {
    let stdin = format!("{}\n", get_line("box-1", STAMP_STALE, CONTAINER));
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
