//! Integración BEG-035: `begira nextdraw explain` acota si un
//! recorte nace en la medición del texto o en la caja aplicada
//! durante la exportación, consumiendo una medida interna
//! autorizada vinculada por texto, revisión, vista, destino y
//! operación exactos (sello de BEG-017), y conservando el
//! diagnóstico de representación de BEG-019.
//!
//! La medida interna real NO es obtenible hoy en este entorno:
//! el contrato público v1 de NextDraw solo expone la caja
//! almacenada del elemento (`bounds`), sin ancho medido, fuente ni
//! unidades/escala de la medición (sonda en
//! `tests/fixtures/beg-035/sonda-medida-interna.txt`, con el
//! requisito registrado contra NextDraw y no resuelto). Por eso
//! la muestra de estos tests es un doble fiel construido desde la
//! forma pública del contrato —`bounds.width` del elemento y
//! `ctx.measureText(text).width` del cliente—, etiquetado
//! `"provenance":"doble-fiel"` en la entrada y en la salida.
//! Nunca se presenta como medida autorizada real.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

const STAMP: &str = r#"{"instance":"inst-a","document":"doc-a","source":"webmcp-doc-a","revision":"7","view":"100%"}"#;
const STAMP_REV8: &str = r#"{"instance":"inst-a","document":"doc-a","source":"webmcp-doc-a","revision":"8","view":"100%"}"#;
const STYLE: &str = r#"{"font_family":"Excalifont","font_size_milli":20000,"font_weight":400}"#;
const AVAILABLE: &str = r#""already-available""#;
const COPY: &str = r#"{"authorized-copy":"copia-beg-035"}"#;

fn sample(stage: &str, origin: &str, measured_w: u64, box_w: u64) -> String {
    format!(
        "{{\"stage\":\"{stage}\",\"stamp\":{STAMP},\"container_id\":\"box-1\",\"text_id\":\"txt-1\",\"font_family\":\"Excalifont\",\"zoom_permille\":1000,\"scale_permille\":1000,\"destination\":\"copia-beg-035\",\"declared_style\":{STYLE},\"applied_style\":{STYLE},\"measured\":{{\"width_milli\":{measured_w},\"units\":\"px\",\"scale_permille\":1000}},\"box\":{{\"width_milli\":{box_w},\"units\":\"px\",\"scale_permille\":1000}},\"origin\":{origin}}}"
    )
}

/// Escena con recorte exclusivo en PNG (caja 60000 < medida 90000).
fn clipped_samples() -> Vec<String> {
    vec![
        sample("screen", AVAILABLE, 90000, 120000),
        sample("svg", COPY, 90000, 120000),
        sample("png", COPY, 90000, 60000),
    ]
}

/// Escena sana equivalente sin recorte.
fn clean_samples() -> Vec<String> {
    vec![
        sample("screen", AVAILABLE, 90000, 120000),
        sample("svg", COPY, 90000, 120000),
        sample("png", COPY, 90000, 120000),
    ]
}

#[allow(clippy::too_many_arguments)]
fn internal(
    measured_w: u64,
    box_w: u64,
    stamp: &str,
    destination: &str,
    operation: &str,
) -> String {
    format!(
        "{{\"stamp\":{stamp},\"container_id\":\"box-1\",\"text_id\":\"txt-1\",\"destination\":\"{destination}\",\"operation\":\"{operation}\",\"provenance\":\"doble-fiel\",\"measured\":{{\"width_milli\":{measured_w},\"units\":\"px\",\"scale_permille\":1000}},\"export_box\":{{\"width_milli\":{box_w},\"units\":\"px\",\"scale_permille\":1000}}}}"
    )
}

fn doc(samples: &[String], internal_measure: Option<&str>, bridge: Option<&str>) -> String {
    let internal_part = match internal_measure {
        Some(m) => format!(",\"internal_measure\":{m}"),
        None => String::new(),
    };
    let bridge_part = match bridge {
        Some(b) => format!(",\"bridge\":\"{b}\""),
        None => String::new(),
    };
    format!(
        "{{\"request\":{{\"container_id\":\"box-1\",\"text_id\":\"txt-1\",\"declared_style\":{STYLE},\"stamp\":{STAMP},\"font_family\":\"Excalifont\",\"zoom_permille\":1000,\"scale_permille\":1000,\"destination\":\"copia-beg-035\",\"operation\":\"export-png\"}},\"samples\":[{}]{internal_part}{bridge_part}}}",
        samples.join(",")
    )
}

fn explain(input: &str) -> Output {
    let mut child = Command::new(bin())
        .args(["nextdraw", "explain"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("lanzar begira nextdraw explain");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(input.as_bytes())
        .expect("escribir entrada");
    child.wait_with_output().expect("esperar salida")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn caja_estrecha_demostrada_es_reproducible_y_se_etiqueta_doble() {
    // Medida interna correcta (90000 = referencia de pantalla) y
    // caja aplicada estrecha (60000): el origen es la caja, y la
    // misma entrada produce exactamente la misma salida.
    let input = doc(
        &clipped_samples(),
        Some(&internal(90000, 60000, STAMP, "copia-beg-035", "export-png")),
        None,
    );
    let first = explain(&input);
    let second = explain(&input);
    let text = stdout(&first);
    assert_eq!(stdout(&second), text, "la explicación no es reproducible");
    assert_eq!(first.status.code(), Some(1), "{text}");
    assert!(text.contains(r#""task":"BEG-035""#), "{text}");
    assert!(text.contains(r#""origin":"caja""#), "{text}");
    assert!(text.contains(r#""bound":true"#), "{text}");
    assert!(text.contains(r#""provenance":"doble-fiel""#), "{text}");
    // El diagnóstico de representación se conserva tal cual.
    assert!(
        text.contains(r#""representation_verdict":"recorte-exclusivo-png""#),
        "{text}"
    );
    assert!(text.contains(r#""new_exports":0"#), "{text}");
    assert!(text.contains(r#""new_saves":0"#), "{text}");
    assert!(text.contains(r#""requirement":null"#), "{text}");
}

#[test]
fn medida_interna_ya_corta_es_origen_medicion() {
    // Todas las etapas equivalentes con recorte (90000 > 60000);
    // la medida interna ya viene corta (60000 < 90000 de pantalla).
    let samples = vec![
        sample("screen", AVAILABLE, 90000, 60000),
        sample("svg", COPY, 90000, 60000),
        sample("png", COPY, 90000, 60000),
    ];
    // La caja de exportación interna es la observada en PNG
    // (60000, BEG-091): la medida ya corta manda sobre la caja.
    let input = doc(
        &samples,
        Some(&internal(60000, 60000, STAMP, "copia-beg-035", "export-png")),
        None,
    );
    let out = explain(&input);
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains(r#""origin":"medicion""#), "{text}");
    assert!(text.contains(r#""bound":true"#), "{text}");
    assert!(
        text.contains(r#""representation_verdict":"equivalente-con-recorte""#),
        "{text}"
    );
}

#[test]
fn muestra_de_otra_revision_se_descarta_y_conserva_el_diagnostico() {
    let input = doc(
        &clipped_samples(),
        Some(&internal(90000, 60000, STAMP_REV8, "copia-beg-035", "export-png")),
        None,
    );
    let out = explain(&input);
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains(r#""origin":null"#), "{text}");
    assert!(text.contains(r#""origin_status":"discarded""#), "{text}");
    assert!(text.contains(r#""bound":false"#), "{text}");
    assert!(text.contains("revision_mismatch"), "{text}");
    assert!(text.contains(r#""measured":null"#), "{text}");
    assert!(
        text.contains(r#""representation_verdict":"recorte-exclusivo-png""#),
        "{text}"
    );
    assert!(text.contains(r#""new_saves":0"#), "{text}");
}

#[test]
fn destino_y_operacion_no_exactos_no_vinculan() {
    let by_destination = doc(
        &clipped_samples(),
        Some(&internal(90000, 60000, STAMP, "otro-destino", "export-png")),
        None,
    );
    let out = explain(&by_destination);
    let text = stdout(&out);
    assert!(text.contains("destination_mismatch"), "{text}");
    assert!(text.contains(r#""bound":false"#), "{text}");

    let by_operation = doc(
        &clipped_samples(),
        Some(&internal(90000, 60000, STAMP, "copia-beg-035", "export-svg")),
        None,
    );
    let out = explain(&by_operation);
    let text = stdout(&out);
    assert!(text.contains("operation_mismatch"), "{text}");
    assert!(text.contains(r#""bound":false"#), "{text}");
    assert!(text.contains(r#""origin":null"#), "{text}");
}

#[test]
fn sin_puente_conserva_el_diagnostico_y_declara_la_falta_sin_guardar() {
    let input = doc(&clipped_samples(), None, Some("unavailable"));
    let out = explain(&input);
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(
        text.contains(r#""representation_verdict":"recorte-exclusivo-png""#),
        "{text}"
    );
    assert!(text.contains(r#""origin_status":"missing""#), "{text}");
    assert!(text.contains(r#""missing_declared":true"#), "{text}");
    assert!(text.contains("medida interna de texto ausente"), "{text}");
    assert!(text.contains("textMeasure"), "{text}");
    assert!(text.contains(r#""new_exports":0"#), "{text}");
    assert!(text.contains(r#""new_saves":0"#), "{text}");
}

#[test]
fn caja_ancha_con_medida_correcta_es_sin_recorte() {
    let input = doc(
        &clean_samples(),
        Some(&internal(90000, 120000, STAMP, "copia-beg-035", "export-png")),
        None,
    );
    let out = explain(&input);
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(0), "{text}");
    assert!(text.contains(r#""origin":"sin-recorte""#), "{text}");
    assert!(
        text.contains(r#""representation_verdict":"equivalente-sin-recorte""#),
        "{text}"
    );
}

#[test]
fn entrada_ilegible_es_error_declarado() {
    let out = explain("{not json");
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains(r#""kind":"invalid_input""#), "{text}");
}

#[test]
fn la_fixture_versionada_es_consumible_con_file() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let path = root.join("tests/fixtures/beg-035/medida-caja.json");
    let out = Command::new(bin())
        .args(["nextdraw", "explain", "--file"])
        .arg(&path)
        .output()
        .expect("lanzar explain --file");
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains(r#""origin":"caja""#), "{text}");
    assert!(text.contains(r#""provenance":"doble-fiel""#), "{text}");
}

// ── BEG-063: alcance de recorte conservado con y sin medida interna ──
// La ausencia de productor interno no inventa un origen ni borra
// el diagnóstico de representación: veredicto, alcance
// (compartido/exclusivo) y destinos se conservan, y la falta se
// declara. Con muestra presente se cita su procedencia.

fn shared_samples() -> Vec<String> {
    // Recorte compartido pantalla+SVG, PNG limpio (110).
    vec![
        sample("screen", AVAILABLE, 90000, 60000),
        sample("svg", COPY, 90000, 60000),
        sample("png", COPY, 90000, 120000),
    ]
}

#[test]
fn sin_productor_interno_conserva_recorte_compartido_y_declara_la_ausencia() {
    let input = doc(&shared_samples(), None, Some("unavailable"));
    let out = explain(&input);
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains(r#""representation_verdict":"recorte-compartido""#), "{text}");
    assert!(text.contains(r#""clipping_scope":"compartido""#), "{text}");
    assert!(text.contains(r#""clipped_destinations":["screen","svg"]"#), "{text}");
    assert!(text.contains(r#""clean_destinations":["png"]"#), "{text}");
    assert!(text.contains(r#""internal_presence":"ausente""#), "{text}");
    assert!(text.contains(r#""provenance":null"#), "{text}");
    assert!(text.contains(r#""origin":null"#), "{text}");
    assert!(text.contains(r#""missing_declared":true"#), "{text}");
    assert!(text.contains("medida interna de texto ausente"), "{text}");
    assert!(text.contains(r#""new_exports":0"#), "{text}");
    assert!(text.contains(r#""new_saves":0"#), "{text}");
}

#[test]
fn sin_productor_interno_conserva_recorte_exclusivo_svg() {
    let samples = vec![
        sample("screen", AVAILABLE, 90000, 120000),
        sample("svg", COPY, 90000, 60000),
        sample("png", COPY, 90000, 120000),
    ];
    let input = doc(&samples, None, None);
    let out = explain(&input);
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains(r#""representation_verdict":"recorte-exclusivo-svg""#), "{text}");
    assert!(text.contains(r#""clipping_scope":"exclusivo""#), "{text}");
    assert!(text.contains(r#""clipped_destinations":["svg"]"#), "{text}");
    assert!(text.contains(r#""clean_destinations":["screen","png"]"#), "{text}");
    assert!(text.contains(r#""internal_presence":"ausente""#), "{text}");
    assert!(text.contains(r#""origin":null"#), "{text}");
}

#[test]
fn caja_interna_no_observada_en_png_deja_el_origen_indeterminado() {
    // BEG-091: en la escena compartida el PNG observado está limpio
    // (caja 120000) y la operación es export-png; una caja interna
    // de 60000 describe otra exportación. El diagnóstico y el
    // alcance se conservan, la procedencia se cita y el origen
    // queda indeterminado en vez de atribuirse a la caja.
    let input = doc(
        &shared_samples(),
        Some(&internal(90000, 60000, STAMP, "copia-beg-035", "export-png")),
        None,
    );
    let out = explain(&input);
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains(r#""representation_verdict":"recorte-compartido""#), "{text}");
    assert!(text.contains(r#""clipping_scope":"compartido""#), "{text}");
    assert!(text.contains(r#""clipped_destinations":["screen","svg"]"#), "{text}");
    assert!(text.contains(r#""clean_destinations":["png"]"#), "{text}");
    assert!(text.contains(r#""internal_presence":"presente""#), "{text}");
    assert!(text.contains(r#""provenance":"doble-fiel""#), "{text}");
    assert!(text.contains(r#""origin":null"#), "{text}");
    assert!(text.contains(r#""origin_status":"not_assertable""#), "{text}");
    assert!(text.contains("export_box_not_observed"), "{text}");
    assert!(text.contains(r#""bound":false"#), "{text}");
}

#[test]
fn caja_interna_distinta_de_la_observada_no_atribuye_caja() {
    // PNG observado con caja 60000; la muestra interna declara
    // 50000: no atribuye «caja» de una exportación no observada.
    let input = doc(
        &clipped_samples(),
        Some(&internal(90000, 50000, STAMP, "copia-beg-035", "export-png")),
        None,
    );
    let out = explain(&input);
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains(r#""origin":null"#), "{text}");
    assert!(text.contains(r#""origin_status":"not_assertable""#), "{text}");
    assert!(text.contains("export_box_not_observed"), "{text}");
    assert!(text.contains(r#""bound":false"#), "{text}");
    assert!(
        text.contains(r#""representation_verdict":"recorte-exclusivo-png""#),
        "{text}"
    );
}

#[test]
fn caja_interna_ancha_con_png_recortado_no_atribuye_sin_recorte() {
    // PNG observado recortado (60000) y caja interna ancha
    // (120000): atribuir «sin-recorte» contradiría lo observado.
    let input = doc(
        &clipped_samples(),
        Some(&internal(90000, 120000, STAMP, "copia-beg-035", "export-png")),
        None,
    );
    let out = explain(&input);
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains(r#""origin":null"#), "{text}");
    assert!(text.contains("export_box_not_observed"), "{text}");
    assert!(text.contains(r#""bound":false"#), "{text}");
}

#[test]
fn con_medida_interna_unida_a_la_caja_observada_se_atribuye() {
    // Misma escena compartida, pero la operación es export-svg y
    // la caja interna es la observada en SVG (60000): vincula y
    // acota la caja, conservando alcance y procedencia.
    // doc() fija la petición a export-png; la primera aparición
    // de la operación es la de la petición.
    let input = doc(
        &shared_samples(),
        Some(&internal(90000, 60000, STAMP, "copia-beg-035", "export-svg")),
        None,
    )
    .replacen(
        r#""operation":"export-png""#,
        r#""operation":"export-svg""#,
        1,
    );
    let out = explain(&input);
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains(r#""representation_verdict":"recorte-compartido""#), "{text}");
    assert!(text.contains(r#""internal_presence":"presente""#), "{text}");
    assert!(text.contains(r#""provenance":"doble-fiel""#), "{text}");
    assert!(text.contains(r#""origin":"caja""#), "{text}");
    assert!(text.contains(r#""bound":true"#), "{text}");
}
