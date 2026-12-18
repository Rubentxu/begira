//! Integración BEG-011 (cableado CLI): `begira parity compare`
//! lee intentos por canal JSONL por stdin y emite por operación
//! el resultado de cada canal con su intento, actor y versión
//! propios, distinguiendo herramienta anunciada de ejecutada.
//! Adversos: teclado bloqueado como discrepancia específica de
//! teclado (sin enmascarar por el éxito de ratón/agente), canal
//! omitido como pendiente, anunciada sin ejecutar no es éxito,
//! y silencio sin acreditar al agente.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn compare(extra_args: &[&str], stdin: &str) -> Output {
    let mut args = vec!["parity", "compare"];
    args.extend(extra_args.iter().copied());
    let mut child = Command::new(bin())
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("lanzar begira parity compare");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(stdin.as_bytes())
        .expect("escribir intentos");
    child.wait_with_output().expect("esperar salida")
}

const RATON_OK: &str = "{\"operacion\":\"exportar-png\",\"canal\":\"raton\",\"intento\":\"raton-1\",\"actor\":\"cdp-raton\",\"version\":\"formulario-bloqueo-v1\",\"resultado\":\"success\",\"evidencia\":\"clic CDP; exportaciones_raton=1\"}\n";
const TECLADO_FALLO: &str = "{\"operacion\":\"exportar-png\",\"canal\":\"teclado\",\"intento\":\"teclado-1\",\"actor\":\"cdp-teclado\",\"version\":\"formulario-bloqueo-v1\",\"resultado\":\"failure\",\"evidencia\":\"tabulacion sin foco en exportar-png; exportaciones_teclado=0\"}\n";
const TECLADO_OK: &str = "{\"operacion\":\"exportar-png\",\"canal\":\"teclado\",\"intento\":\"teclado-1\",\"actor\":\"cdp-teclado\",\"version\":\"formulario-corregido-v1\",\"resultado\":\"success\",\"evidencia\":\"Tab hasta exportar-png y Enter; exportaciones_teclado=1\"}\n";
const AGENTE_OK: &str = "{\"operacion\":\"exportar-png\",\"canal\":\"agente\",\"intento\":\"agente-1\",\"actor\":\"agente-webmcp\",\"version\":\"formulario-bloqueo-v1\",\"resultado\":\"success\",\"evidencia\":\"exportar_png ejecutada; exportaciones_agente=1\",\"herramienta_anunciada\":true,\"ejecuciones_herramienta\":1}\n";
const AGENTE_ANUNCIADA: &str = "{\"operacion\":\"exportar-png\",\"canal\":\"agente\",\"intento\":\"agente-1\",\"actor\":\"agente-webmcp\",\"version\":\"formulario-bloqueo-v1\",\"resultado\":\"success\",\"evidencia\":\"solo descubrimiento; ejecuciones=0\",\"herramienta_anunciada\":true,\"ejecuciones_herramienta\":0}\n";

fn stdout_of(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn teclado_bloqueado_produce_discrepancia_especifica_de_teclado() {
    let stdin = format!("{RATON_OK}{TECLADO_FALLO}{AGENTE_OK}");
    let out = compare(&[], &stdin);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let s = stdout_of(&out);
    assert!(s.contains(r#""veredicto":"discrepancia_teclado""#), "{s}");
    assert!(s.contains(r#""tipo":"teclado_inalcanzable""#), "{s}");
    assert!(
        s.contains(r#""canal":"teclado","estado":"probado_fallo""#),
        "{s}"
    );
    assert!(
        s.contains(r#""canal":"raton","estado":"probado_ok""#),
        "{s}"
    );
    assert!(
        s.contains(r#""canal":"agente","estado":"probado_ok""#),
        "{s}"
    );
    assert!(s.contains(r#""intento":"raton-1""#), "{s}");
    assert!(s.contains(r#""intento":"teclado-1""#), "{s}");
    assert!(s.contains(r#""actor":"cdp-teclado""#), "{s}");
    assert!(s.contains(r#""version":"formulario-bloqueo-v1""#), "{s}");
    assert!(s.contains(r#""herramienta_anunciada":true"#), "{s}");
    assert!(s.contains(r#""ejecuciones_herramienta":1"#), "{s}");
    assert!(!s.contains("paridad_completa"), "{s}");
}

#[test]
fn canal_omitido_queda_pendiente_aunque_otros_funcionen() {
    let stdin = format!("{RATON_OK}{AGENTE_OK}");
    let out = compare(&[], &stdin);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let s = stdout_of(&out);
    assert!(s.contains(r#""veredicto":"incompleta_pendiente""#), "{s}");
    assert!(s.contains(r#""tipo":"canal_pendiente""#), "{s}");
    assert!(
        s.contains(r#""canal":"teclado","estado":"pendiente","intento":null"#),
        "{s}"
    );
}

#[test]
fn tras_corregir_el_foco_hay_paridad_completa() {
    // Tras corregir el foco se repiten los tres canales en la
    // misma versión corregida: solo ahí cabe paridad (BEG-039).
    let raton_corregido = "{\"operacion\":\"exportar-png\",\"canal\":\"raton\",\"intento\":\"raton-1\",\"actor\":\"cdp-raton\",\"version\":\"formulario-corregido-v1\",\"resultado\":\"success\",\"evidencia\":\"clic CDP; exportaciones_raton=1\"}\n";
    let agente_corregido = "{\"operacion\":\"exportar-png\",\"canal\":\"agente\",\"intento\":\"agente-1\",\"actor\":\"agente-webmcp\",\"version\":\"formulario-corregido-v1\",\"resultado\":\"success\",\"evidencia\":\"exportar_png ejecutada; exportaciones_agente=1\",\"herramienta_anunciada\":true,\"ejecuciones_herramienta\":1}\n";
    let stdin = format!("{raton_corregido}{TECLADO_OK}{agente_corregido}");
    let out = compare(&[], &stdin);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let s = stdout_of(&out);
    assert!(s.contains(r#""veredicto":"paridad_completa""#), "{s}");
    assert!(
        s.contains(r#""canal":"teclado","estado":"probado_ok""#),
        "{s}"
    );
    assert!(s.contains(r#""discrepancias":[]"#), "{s}");
}

#[test]
fn dos_versiones_completas_emiten_dos_grupos() {
    // BEG-096: v1 completa con paridad y v2 completa con el
    // teclado en fallo se comparan sin mezclarse ni duplicarse.
    let v2_raton = "{\"operacion\":\"exportar-png\",\"canal\":\"raton\",\"intento\":\"raton-2\",\"actor\":\"cdp-raton\",\"version\":\"v2\",\"resultado\":\"success\",\"evidencia\":\"clic CDP v2\"}\n";
    let v2_teclado_fallo = "{\"operacion\":\"exportar-png\",\"canal\":\"teclado\",\"intento\":\"teclado-2\",\"actor\":\"cdp-teclado\",\"version\":\"v2\",\"resultado\":\"failure\",\"evidencia\":\"sin foco en v2\"}\n";
    let v2_agente = "{\"operacion\":\"exportar-png\",\"canal\":\"agente\",\"intento\":\"agente-2\",\"actor\":\"agente-webmcp\",\"version\":\"v2\",\"resultado\":\"success\",\"evidencia\":\"ejecutada en v2\",\"herramienta_anunciada\":true,\"ejecuciones_herramienta\":1}\n";
    let v1_teclado_ok = "{\"operacion\":\"exportar-png\",\"canal\":\"teclado\",\"intento\":\"teclado-1\",\"actor\":\"cdp-teclado\",\"version\":\"formulario-bloqueo-v1\",\"resultado\":\"success\",\"evidencia\":\"Tab y Enter\"}\n";
    // Primera versión completa en bloque (todos formulario-bloqueo-v1).
    let stdin =
        format!("{RATON_OK}{v1_teclado_ok}{AGENTE_OK}{v2_raton}{v2_teclado_fallo}{v2_agente}");
    let out = compare(&[], &stdin);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let s = stdout_of(&out);
    assert_eq!(
        s.matches(r#""veredicto":"paridad_completa""#).count(),
        1,
        "{s}"
    );
    assert_eq!(
        s.matches(r#""veredicto":"discrepancia_teclado""#).count(),
        1,
        "{s}"
    );
    assert!(
        s.contains(r#""operacion":"exportar-png","version":"formulario-bloqueo-v1""#),
        "{s}"
    );
    assert!(
        s.contains(r#""operacion":"exportar-png","version":"v2""#),
        "{s}"
    );
    assert!(s.contains(r#""intento":"teclado-2""#), "{s}");
}

#[test]
fn fallo_en_v2_no_se_mezcla_con_exitos_de_v1_por_cli() {
    // BEG-096: ratón/agente acreditados en v1 y teclado fallido en
    // v2 no forman un conjunto homogéneo: en v1 el teclado queda
    // pendiente y el fallo `teclado_inalcanzable` es solo de v2.
    let v2_teclado_fallo = "{\"operacion\":\"exportar-png\",\"canal\":\"teclado\",\"intento\":\"teclado-9\",\"actor\":\"cdp-teclado\",\"version\":\"v2\",\"resultado\":\"failure\",\"evidencia\":\"sin foco en v2\"}\n";
    let stdin = format!("{RATON_OK}{AGENTE_OK}{v2_teclado_fallo}");
    let out = compare(&[], &stdin);
    assert_eq!(out.status.code(), Some(0));
    let s = stdout_of(&out);
    assert!(!s.contains("paridad_completa"), "{s}");
    assert_eq!(s.matches("teclado_inalcanzable").count(), 1, "{s}");
    assert!(
        s.contains(r#""canal":"teclado","estado":"pendiente","intento":null"#),
        "{s}"
    );
    assert!(
        s.contains(r#""canal":"teclado","estado":"probado_fallo""#),
        "{s}"
    );
}

#[test]
fn anunciada_no_ejecutada_no_cuenta_como_exito_del_agente() {
    let stdin = format!("{RATON_OK}{TECLADO_OK}{AGENTE_ANUNCIADA}");
    let out = compare(&[], &stdin);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let s = stdout_of(&out);
    assert!(
        s.contains(r#""canal":"agente","estado":"anunciado_no_ejecutado""#),
        "{s}"
    );
    assert!(
        s.contains(r#""tipo":"agente_anunciado_no_ejecutado""#),
        "{s}"
    );
    assert!(!s.contains("paridad_completa"), "{s}");
}

#[test]
fn en_silencio_el_agente_no_se_acredita() {
    let stdin = format!("{RATON_OK}{TECLADO_OK}{AGENTE_OK}");
    let out = compare(&["--silent"], &stdin);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let s = stdout_of(&out);
    assert!(s.contains(r#""silencio":true"#), "{s}");
    assert!(
        s.contains(r#""canal":"agente","estado":"pendiente_silencio""#),
        "{s}"
    );
    assert!(
        s.contains(r#""tipo":"agente_pendiente_por_silencio""#),
        "{s}"
    );
    assert!(!s.contains("paridad_completa"), "{s}");
}

#[test]
fn lector_declarado_sin_prueba_queda_pendiente() {
    let stdin = format!("{RATON_OK}{TECLADO_OK}{AGENTE_OK}");
    let out = compare(&["--channels", "raton,teclado,agente,lector"], &stdin);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let s = stdout_of(&out);
    assert!(
        s.contains(r#""canal":"lector","estado":"pendiente""#),
        "{s}"
    );
    assert!(s.contains(r#""tipo":"canal_pendiente""#), "{s}");
}

#[test]
fn entrada_invalida_falla_honesta_sin_informe() {
    // Agente sin las claves de herramienta: error por stderr y sin stdout.
    let sin_herramienta = "{\"operacion\":\"exportar-png\",\"canal\":\"agente\",\"intento\":\"agente-1\",\"actor\":\"a\",\"version\":\"v1\",\"resultado\":\"success\",\"evidencia\":\"e\"}\n";
    let out = compare(&[], sin_herramienta);
    assert_ne!(out.status.code(), Some(0), "{out:?}");
    assert!(!String::from_utf8_lossy(&out.stderr).is_empty());
    assert!(String::from_utf8_lossy(&out.stdout).is_empty());

    let out = compare(&[], "");
    assert_ne!(out.status.code(), Some(0), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).is_empty());

    let out = compare(&["--channels", "raton,ovni"], RATON_OK);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
}
