//! Integración BEG-018: `begira nextdraw watch` frente a recibos
//! ya escuchados del canal natural de NextDraw (JSON por stdin o
//! `--file`).
//!
//! En esta versión de NextDraw no existen `onDelta` ni `whenSaved`
//! (sonda en `tests/fixtures/beg-018/sonda-recibo-natural.txt`):
//! el recibo natural es `options.onChange`, disparado solo tras
//! escribir, y `whenIdle()` sí solicita escritura. Por eso el
//! observador nunca espera a la app: decide sobre recibos ya
//! escuchados y sus contadores de llamadas quedan en cero. Los
//! recibos de esta suite se construyen desde esa forma pública
//! real: son un doble etiquetado, nunca la app (la comparación
//! normal/interrumpida contra la página real vive en el montaje
//! CDP de `tests/fixtures/beg-018/montaje-cdp.mjs`).
//!
//! Matriz: autoguardado normal acreditado solo al llegar el
//! recibo esperado, interrumpido sin confirmar, tardía de otra
//! revisión y de otro documento descartadas, pintado/exportación
//! sin confundir con guardado, y contadores a cero en todo caso.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn watch(stdin: &str) -> Output {
    let mut child = Command::new(bin())
        .args(["nextdraw", "watch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("lanzar begira nextdraw watch");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(stdin.as_bytes())
        .expect("escribir entrada");
    child.wait_with_output().expect("esperar salida")
}

const EXPECTED: &str = r#"{"instance":"inst-a","document":"doc-a","source":"onChange-embed","revision":"9","view":"100%"}"#;

fn input(receipts: &str) -> String {
    format!(r#"{{"expected":{EXPECTED},"receipts":[{receipts}]}}"#)
}

fn receipt(stamp: &str, kind: &str) -> String {
    format!(r#"{{"kind":"{kind}","provenance":"autorizada","stamp":{stamp}}}"#)
}

fn stamp(revision: &str) -> String {
    format!(
        r#"{{"instance":"inst-a","document":"doc-a","source":"onChange-embed","revision":"{revision}","view":"100%"}}"#
    )
}

fn assert_zero_counters(stdout: &str) {
    assert!(stdout.contains(r#""write_calls":0"#), "{stdout}");
    assert!(stdout.contains(r#""when_idle_calls":0"#), "{stdout}");
}

#[test]
fn autoguardado_normal_acredita_solo_con_el_recibo_esperado() {
    let body = input(&format!(
        "{},{}",
        receipt(&stamp("9"), "painted"),
        receipt(&stamp("9"), "saved")
    ));
    let out = watch(&body);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert!(stdout.contains(r#""confirmed":true"#), "{stdout}");
    assert!(stdout.contains(r#""reason":"confirmado""#), "{stdout}");
    assert!(stdout.contains(r#""receipt_channel":"onChange""#), "{stdout}");
    assert!(stdout.contains(r#""saved_receipts":1"#), "{stdout}");
    assert!(stdout.contains(r#""painted_receipts":1"#), "{stdout}");
    assert_zero_counters(&stdout);
}

#[test]
fn autoguardado_interrumpido_sin_recibo_queda_sin_confirmar() {
    let out = watch(&input(""));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains(r#""confirmed":false"#), "{stdout}");
    assert!(stdout.contains(r#""reason":"sin_recibo""#), "{stdout}");
    assert_zero_counters(&stdout);
}

#[test]
fn confirmacion_tardia_no_acredita_la_ultima_edicion() {
    let out = watch(&input(&receipt(&stamp("7"), "saved")));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains(r#""confirmed":false"#), "{stdout}");
    assert!(stdout.contains(r#""discard_reasons":["stale_revision"]"#), "{stdout}");
    assert_zero_counters(&stdout);
}

#[test]
fn confirmacion_de_otro_documento_se_descarta() {
    let foreign = r#"{"instance":"inst-a","document":"doc-b","source":"onChange-embed","revision":"9","view":"100%"}"#;
    let out = watch(&input(&receipt(foreign, "saved")));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains(r#""discard_reasons":["foreign_discarded"]"#), "{stdout}");
    assert_zero_counters(&stdout);
}

#[test]
fn pintado_exportacion_y_desconocido_no_se_confunden_con_guardado() {
    // Clase desconocida y clase ausente: sin-clasificar declarado.
    let sin_clase = format!(
        r#"{{"provenance":"autorizada","stamp":{}}}"#,
        stamp("9")
    );
    let body = input(&format!(
        "{},{},{},{}",
        receipt(&stamp("9"), "painted"),
        receipt(&stamp("9"), "export"),
        receipt(&stamp("9"), "otra-cosa"),
        sin_clase
    ));
    let out = watch(&body);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains(r#""confirmed":false"#), "{stdout}");
    assert!(stdout.contains(r#""reason":"sin_recibo_guardado""#), "{stdout}");
    assert!(stdout.contains(r#""painted_receipts":1"#), "{stdout}");
    assert!(stdout.contains(r#""export_receipts":1"#), "{stdout}");
    assert!(stdout.contains(r#""unclassified_receipts":2"#), "{stdout}");
    assert!(stdout.contains(r#""saved_receipts":0"#), "{stdout}");
    assert_zero_counters(&stdout);
}

#[test]
fn recibo_con_sello_invalido_se_descarta_y_no_acredita() {
    let bad = r#"{"instance":"inst-a","document":"doc-a","source":"onChange-embed","revision":"nueve","view":"100%"}"#;
    let out = watch(&input(&receipt(bad, "saved")));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains(r#""confirmed":false"#), "{stdout}");
    assert!(stdout.contains(r#""discard_reasons":["invalid_stamp"]"#), "{stdout}");
    assert_zero_counters(&stdout);
}

#[test]
fn entrada_sin_esperado_es_error_declarado() {
    let out = watch(r#"{"receipts":[]}"#);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains(r#""kind":"invalid_input""#), "{stdout}");
}

#[test]
fn watch_acepta_fichero_y_exige_que_exista() {
    let body = input(&receipt(&stamp("9"), "saved"));
    let path = std::env::temp_dir().join("begira-beg018-watch.json");
    std::fs::write(&path, &body).expect("escribir fixture temporal");
    let out = Command::new(bin())
        .args(["nextdraw", "watch", "--file", path.to_str().expect("ruta")])
        .output()
        .expect("lanzar begira nextdraw watch --file");
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(stdout.contains(r#""confirmed":true"#), "{stdout}");

    let missing = Command::new(bin())
        .args(["nextdraw", "watch", "--file", "/tmp/begira-beg018-no-existe.json"])
        .output()
        .expect("lanzar begira nextdraw watch --file inexistente");
    assert_eq!(missing.status.code(), Some(2));
}
