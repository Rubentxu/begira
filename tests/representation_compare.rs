//! Integración BEG-019: `begira nextdraw compare` acota en qué
//! etapa (pantalla, SVG, PNG) se corta el texto vinculado sin
//! adivinar la causa, cotejando estilo, medida y caja con fuente,
//! zoom, escala, revisión y destino equivalentes.
//!
//! La exportación real de NextDraw no es obtenible en este entorno
//! (sin binario de Chrome disponible para conducir la app; sonda en
//! `tests/fixtures/beg-019/sonda-exportacion.txt`): las muestras
//! SVG/PNG de estos tests son un doble fiel construido desde la
//! forma pública del contrato de exportación (`svgTextFor` pide
//! `session.exportSvg(penJson, ids, background, asks)` y el PNG
//! rasteriza ese SVG a un tamaño derivado de `svgSizeOf`/resolución
//! en `client/export.mjs`), etiquetado como doble en la sonda y en
//! la corrida del exportador. Nunca se presenta como exportación
//! real. La comparación, además, no exporta: consume muestras ya
//! disponibles y las exportadas solo valen desde una copia
//! autorizada (AC#3).

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

const STAMP: &str = r#"{"instance":"inst-a","document":"doc-a","source":"webmcp-doc-a","revision":"7","view":"100%"}"#;
const STAMP_REV8: &str = r#"{"instance":"inst-a","document":"doc-a","source":"webmcp-doc-a","revision":"8","view":"100%"}"#;
const STYLE: &str = r#"{"font_family":"Excalifont","font_size_milli":20000,"font_weight":400}"#;
const STYLE_SMALL: &str =
    r#"{"font_family":"Excalifont","font_size_milli":16000,"font_weight":400}"#;

#[allow(clippy::too_many_arguments)]
fn sample(
    stage: &str,
    origin: &str,
    font: &str,
    scale: u32,
    measured_w: u64,
    box_w: u64,
    applied_size_small: bool,
    stamp: &str,
) -> String {
    let applied = if applied_size_small {
        STYLE_SMALL
    } else {
        STYLE
    };
    format!(
        "{{\"stage\":\"{stage}\",\"stamp\":{stamp},\"container_id\":\"box-1\",\"text_id\":\"txt-1\",\"font_family\":\"{font}\",\"zoom_permille\":1000,\"scale_permille\":{scale},\"destination\":\"copia-beg-019\",\"declared_style\":{STYLE},\"applied_style\":{applied},\"measured\":{{\"width_milli\":{measured_w},\"units\":\"px\",\"scale_permille\":{scale}}},\"box\":{{\"width_milli\":{box_w},\"units\":\"px\",\"scale_permille\":{scale}}},\"origin\":{origin}}}"
    )
}

fn doc(samples: &[String]) -> String {
    format!(
        "{{\"request\":{{\"container_id\":\"box-1\",\"text_id\":\"txt-1\",\"declared_style\":{STYLE},\"stamp\":{STAMP},\"font_family\":\"Excalifont\",\"zoom_permille\":1000,\"scale_permille\":1000,\"destination\":\"copia-beg-019\"}},\"samples\":[{}]}}",
        samples.join(",")
    )
}

const AVAILABLE: &str = r#""already-available""#;
const COPY: &str = r#"{"authorized-copy":"copia-beg-019"}"#;
const LIVE: &str = r#""live-document-export""#;

/// Escena base sana: medida 90000 < caja 120000 en las tres etapas.
fn base() -> Vec<String> {
    vec![
        sample(
            "screen",
            AVAILABLE,
            "Excalifont",
            1000,
            90000,
            120000,
            false,
            STAMP,
        ),
        sample("svg", COPY, "Excalifont", 1000, 90000, 120000, false, STAMP),
        sample("png", COPY, "Excalifont", 1000, 90000, 120000, false, STAMP),
    ]
}

fn compare(input: &str) -> Output {
    let mut child = Command::new(bin())
        .args(["nextdraw", "compare"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("lanzar begira nextdraw compare");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(input.as_bytes())
        .expect("escribir muestras");
    child.wait_with_output().expect("esperar salida")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn equivalentes_en_las_tres_etapas_sin_recorte() {
    let out = compare(&doc(&base()));
    let text = stdout(&out);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        text.contains(r#""verdict":"equivalente-sin-recorte""#),
        "{text}"
    );
    assert!(text.contains(r#""new_exports":0"#), "{text}");
    assert!(text.contains(r#""font":true"#), "{text}");
    assert!(text.contains(r#""revision":true"#), "{text}");
    // Medidas cotejadas citadas por etapa (estilo, medida y caja).
    assert!(text.contains(r#""stage":"svg""#), "{text}");
    assert!(text.contains(r#""width_milli":90000"#), "{text}");
    assert!(text.contains(r#""width_milli":120000"#), "{text}");
    assert!(text.contains(r#""clipped":false"#), "{text}");
}

#[test]
fn escala_incompatible_invalida_sin_acotar_causa() {
    let mut s = base();
    s[2] = sample("png", COPY, "Excalifont", 2000, 90000, 120000, false, STAMP);
    let out = compare(&doc(&s));
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(
        text.contains(r#""verdict":"comparacion-invalida""#),
        "{text}"
    );
    assert!(text.contains(r#""causa_acotada":false"#), "{text}");
    assert!(text.contains(r#""stage":null"#), "{text}");
    assert!(text.contains("scale_incompatible:png"), "{text}");
    assert!(text.contains(r#""scale":false"#), "{text}");
    assert!(text.contains("muestra equivalente"), "{text}");
}

#[test]
fn fuente_distinta_invalida_sin_acotar_causa() {
    let mut s = base();
    s[1] = sample("svg", COPY, "Virgil", 1000, 90000, 120000, false, STAMP);
    let out = compare(&doc(&s));
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(
        text.contains(r#""verdict":"comparacion-invalida""#),
        "{text}"
    );
    assert!(text.contains(r#""causa_acotada":false"#), "{text}");
    assert!(text.contains("font_mismatch:svg"), "{text}");
    assert!(text.contains(r#""font":false"#), "{text}");
}

#[test]
fn revision_distinta_invalida_la_comparacion() {
    let mut s = base();
    s[2] = sample(
        "png",
        COPY,
        "Excalifont",
        1000,
        90000,
        120000,
        false,
        STAMP_REV8,
    );
    let out = compare(&doc(&s));
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(
        text.contains(r#""verdict":"comparacion-invalida""#),
        "{text}"
    );
    assert!(text.contains("revision_mismatch:png"), "{text}");
    assert!(text.contains(r#""revision":false"#), "{text}");
}

#[test]
fn zoom_distinto_invalida_la_comparacion() {
    let full = doc(&base());
    let at = full.find(r#""stage":"png""#).expect("etapa png");
    let input = format!(
        "{}{}",
        &full[..at],
        full[at..].replacen(r#""zoom_permille":1000"#, r#""zoom_permille":1500"#, 1)
    );
    let out = compare(&input);
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains(r#""verdict":"comparacion-invalida""#), "{text}");
    assert!(text.contains("zoom_mismatch:png"), "{text}");
    assert!(text.contains(r#""zoom":false"#), "{text}");
}

#[test]
fn bien_en_svg_y_cortado_solo_en_png_es_recorte_exclusivo_png() {
    // Control de recorte de la escena mínima: caja PNG de 60000
    // frente a medida 90000, con pantalla y SVG sanos e iguales.
    let mut s = base();
    s[2] = sample("png", COPY, "Excalifont", 1000, 90000, 60000, false, STAMP);
    let out = compare(&doc(&s));
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(
        text.contains(r#""verdict":"recorte-exclusivo-png""#),
        "{text}"
    );
    assert!(text.contains(r#""stage":"png""#), "{text}");
    assert!(text.contains(r#""width_milli":60000"#), "{text}");
    assert!(text.contains(r#""clipped":true"#), "{text}");
    assert!(text.contains(r#""clipped":false"#), "{text}");
}

#[test]
fn estilo_declarado_no_aplicado_en_pantalla_es_estilo_sin_aplicar() {
    let mut s = base();
    s[0] = sample(
        "screen",
        AVAILABLE,
        "Excalifont",
        1000,
        90000,
        120000,
        true,
        STAMP,
    );
    let out = compare(&doc(&s));
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains(r#""verdict":"estilo-sin-aplicar""#), "{text}");
    assert!(text.contains(r#""stage":"screen""#), "{text}");
    assert!(text.contains(r#""style_matches_declared":false"#), "{text}");
    assert!(text.contains(r#""font_size_milli":16000"#), "{text}");
}

#[test]
fn desviacion_solo_en_pantalla_es_desviacion_de_pantalla() {
    // Estilos correctos en las tres etapas; la medida en pantalla
    // ya difiere de la de referencia (SVG) antes de exportar.
    let mut s = base();
    s[0] = sample(
        "screen",
        AVAILABLE,
        "Excalifont",
        1000,
        60000,
        120000,
        false,
        STAMP,
    );
    let out = compare(&doc(&s));
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(
        text.contains(r#""verdict":"desviacion-de-pantalla""#),
        "{text}"
    );
    assert!(text.contains(r#""stage":"screen""#), "{text}");
    assert!(text.contains(r#""width_milli":60000"#), "{text}");
}

#[test]
fn comparar_sobre_la_sesion_viva_no_dispara_exportaciones() {
    // Todas las muestras ya disponibles en sesión: la comparación
    // las consume y declara new_exports=0 en cada corrida.
    let live = vec![
        sample(
            "screen",
            AVAILABLE,
            "Excalifont",
            1000,
            90000,
            120000,
            false,
            STAMP,
        ),
        sample(
            "svg",
            AVAILABLE,
            "Excalifont",
            1000,
            90000,
            120000,
            false,
            STAMP,
        ),
        sample(
            "png",
            AVAILABLE,
            "Excalifont",
            1000,
            90000,
            120000,
            false,
            STAMP,
        ),
    ];
    for _ in 0..2 {
        let out = compare(&doc(&live));
        let text = stdout(&out);
        assert_eq!(out.status.code(), Some(0), "{text}");
        assert!(
            text.contains(r#""verdict":"equivalente-sin-recorte""#),
            "{text}"
        );
        assert!(text.contains(r#""new_exports":0"#), "{text}");
    }
    // Una muestra exportada desde el documento vivo no vale: se
    // invalida y se pide la equivalente desde la copia autorizada.
    let mut s = base();
    s[2] = sample("png", LIVE, "Excalifont", 1000, 90000, 120000, false, STAMP);
    let out = compare(&doc(&s));
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(
        text.contains(r#""verdict":"comparacion-invalida""#),
        "{text}"
    );
    assert!(text.contains("export_from_live_document:png"), "{text}");
    assert!(text.contains("copia autorizada"), "{text}");
}

#[test]
fn falta_una_etapa_pide_muestra_equivalente() {
    let mut s = base();
    s.pop();
    let out = compare(&doc(&s));
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(
        text.contains(r#""verdict":"comparacion-invalida""#),
        "{text}"
    );
    assert!(text.contains("missing_stage:png"), "{text}");
    assert!(text.contains("muestra equivalente"), "{text}");
}

#[test]
fn entrada_ilegible_es_error_declarado() {
    let out = compare("{not json");
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains(r#""kind":"invalid_input""#), "{text}");
}

#[test]
fn la_escena_minima_y_las_muestras_equivalentes_son_consumibles() {
    // La escena versionada nombra contenedor, texto vinculado y
    // controles; el fichero de muestras se consume con --file.
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let scene = std::fs::read_to_string(root.join("tests/fixtures/beg-019/escena-minima.json"))
        .expect("leer escena mínima");
    assert!(scene.contains("\"boundText\": \"txt-1\""), "{scene}");
    assert!(scene.contains("\"centrado\""), "{scene}");
    assert!(scene.contains("\"recorte\""), "{scene}");
    let samples_path = root.join("tests/fixtures/beg-019/muestras-equivalentes.json");
    let out = Command::new(bin())
        .args(["nextdraw", "compare", "--file"])
        .arg(&samples_path)
        .output()
        .expect("lanzar compare --file");
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(0), "{text}");
    assert!(
        text.contains(r#""verdict":"equivalente-sin-recorte""#),
        "{text}"
    );
}

// ── BEG-063: matriz completa de recorte por destino ──
// Las ocho combinaciones (pantalla, SVG, PNG) variando solo la caja
// (medida idéntica 90000 en las tres etapas, misma selección y
// revisión 7 en la copia autorizada copia-beg-019), más la escala
// incompatible. Cada destino debe distinguirse: qué destinos
// recortan, cuáles no, y si el recorte es compartido o exclusivo.
// Antes del arreglo, 010/011/100/101 caían en
// desviacion-de-pantalla y 110 en divergencia-sin-recorte (PNG).

fn matrix_sample(stage: &str, clipped: bool) -> String {
    let origin = if stage == "screen" { AVAILABLE } else { COPY };
    let box_w = if clipped { 60000 } else { 120000 };
    sample(stage, origin, "Excalifont", 1000, 90000, box_w, false, STAMP)
}

#[test]
fn matriz_recorte_ocho_combinaciones_cada_destino_distinguido() {
    // (screen, svg, png, verdict, stage_json, scope, clipped, clean, exit)
    let cases: [(bool, bool, bool, &str, &str, &str, &str, &str, i32); 8] = [
        (false, false, false, "equivalente-sin-recorte", "null", "sin-recorte", "[]", r#"["screen","svg","png"]"#, 0),
        (false, false, true, "recorte-exclusivo-png", r#""png""#, "exclusivo", r#"["png"]"#, r#"["screen","svg"]"#, 1),
        (false, true, false, "recorte-exclusivo-svg", r#""svg""#, "exclusivo", r#"["svg"]"#, r#"["screen","png"]"#, 1),
        (false, true, true, "recorte-compartido", "null", "compartido", r#"["svg","png"]"#, r#"["screen"]"#, 1),
        (true, false, false, "recorte-exclusivo-pantalla", r#""screen""#, "exclusivo", r#"["screen"]"#, r#"["svg","png"]"#, 1),
        (true, false, true, "recorte-compartido", "null", "compartido", r#"["screen","png"]"#, r#"["svg"]"#, 1),
        (true, true, false, "recorte-compartido", "null", "compartido", r#"["screen","svg"]"#, r#"["png"]"#, 1),
        (true, true, true, "equivalente-con-recorte", "null", "compartido", r#"["screen","svg","png"]"#, "[]", 1),
    ];
    for (cs, cv, cp, verdict, stage, scope, clipped, clean, exit) in cases {
        let samples = vec![
            matrix_sample("screen", cs),
            matrix_sample("svg", cv),
            matrix_sample("png", cp),
        ];
        let out = compare(&doc(&samples));
        let text = stdout(&out);
        let ctx = format!("combo=({cs},{cv},{cp})");
        assert_eq!(out.status.code(), Some(exit), "{ctx} {text}");
        assert!(text.contains(&format!(r#""verdict":"{verdict}""#)), "{ctx} {text}");
        assert!(text.contains(&format!(r#""stage":{stage}"#)), "{ctx} {text}");
        assert!(text.contains(&format!(r#""clipping_scope":"{scope}""#)), "{ctx} {text}");
        assert!(text.contains(&format!(r#""clipped_destinations":{clipped}"#)), "{ctx} {text}");
        assert!(text.contains(&format!(r#""clean_destinations":{clean}"#)), "{ctx} {text}");
        assert!(text.contains(r#""new_exports":0"#), "{ctx} {text}");
    }
}

// ── BEG-091: cada artefacto validado en su copia de origen ──
// Cambiar solo un campo de control sobre la escena recortada en
// PNG (que sin el cambio atribuye recorte-exclusivo-png) debe
// invalidar la comparación en vez de atribuir: origen (copia),
// documento, revisión (arriba), escala (arriba) y selección.

#[test]
fn origen_copia_distinta_invalida_aunque_el_destino_cuadre() {
    let mut s = base();
    s[2] = sample(
        "png",
        r#"{"authorized-copy":"copia-ajena"}"#,
        "Excalifont",
        1000,
        90000,
        60000,
        false,
        STAMP,
    );
    let out = compare(&doc(&s));
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains(r#""verdict":"comparacion-invalida""#), "{text}");
    assert!(text.contains(r#""causa_acotada":false"#), "{text}");
    assert!(text.contains(r#""stage":null"#), "{text}");
    assert!(text.contains("copy_origin_mismatch:png"), "{text}");
    assert!(text.contains(r#""destination":false"#), "{text}");
    assert!(text.contains(r#""clipping_scope":"no-afirmable""#), "{text}");
}

#[test]
fn copias_de_origen_distintas_entre_artefactos_invalidan() {
    let mut s = base();
    s[1] = sample("svg", r#"{"authorized-copy":"copia-a"}"#, "Excalifont", 1000, 90000, 120000, false, STAMP);
    s[2] = sample("png", r#"{"authorized-copy":"copia-b"}"#, "Excalifont", 1000, 90000, 60000, false, STAMP);
    let out = compare(&doc(&s));
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains(r#""verdict":"comparacion-invalida""#), "{text}");
    assert!(text.contains("copy_origin_mismatch:svg"), "{text}");
    assert!(text.contains("copy_origin_mismatch:png"), "{text}");
}

#[test]
fn documento_distinto_en_un_artefacto_invalida() {
    const STAMP_DOC_B: &str = r#"{"instance":"inst-a","document":"doc-b","source":"webmcp-doc-a","revision":"7","view":"100%"}"#;
    let mut s = base();
    s[2] = sample("png", COPY, "Excalifont", 1000, 90000, 60000, false, STAMP_DOC_B);
    let out = compare(&doc(&s));
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains(r#""verdict":"comparacion-invalida""#), "{text}");
    assert!(text.contains("identity_mismatch:png"), "{text}");
    assert!(text.contains(r#""identity":false"#), "{text}");
}

#[test]
fn seleccion_distinta_en_un_artefacto_invalida() {
    let mut s = base();
    s[2] = sample("png", COPY, "Excalifont", 1000, 90000, 60000, false, STAMP)
        .replacen(r#""text_id":"txt-1""#, r#""text_id":"txt-2""#, 1);
    let out = compare(&doc(&s));
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains(r#""verdict":"comparacion-invalida""#), "{text}");
    assert!(text.contains("link_mismatch:png"), "{text}");
    assert!(text.contains(r#""link":false"#), "{text}");
}

#[test]
fn destino_distinto_en_un_artefacto_invalida() {
    let mut s = base();
    s[2] = sample("png", COPY, "Excalifont", 1000, 90000, 60000, false, STAMP)
        .replacen(
            r#""destination":"copia-beg-019""#,
            r#""destination":"copia-ajena""#,
            1,
        );
    let out = compare(&doc(&s));
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains(r#""verdict":"comparacion-invalida""#), "{text}");
    assert!(text.contains("destination_mismatch:png"), "{text}");
    assert!(text.contains(r#""destination":false"#), "{text}");
}

#[test]
fn escala_incompatible_declara_recorte_no_afirmable() {
    // Escala 2000 en PNG frente a 1000 en el pedido: sin afirmar
    // recorte en ningún destino (ausencia de afirmación, no
    // «sin recorte» inventado).
    let mut s = base();
    s[2] = sample("png", COPY, "Excalifont", 2000, 90000, 60000, false, STAMP);
    let out = compare(&doc(&s));
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains(r#""verdict":"comparacion-invalida""#), "{text}");
    assert!(text.contains("scale_incompatible:png"), "{text}");
    assert!(text.contains(r#""clipping_scope":"no-afirmable""#), "{text}");
    assert!(text.contains(r#""clipped_destinations":[]"#), "{text}");
    assert!(text.contains(r#""clean_destinations":[]"#), "{text}");
}
