//! Matriz BEG-039 (verificación del veredicto a través de la CLI):
//! las 27 ternas éxito/fallo/sin-evidencia por ratón/teclado/agente,
//! una omisión de canal y una mezcla de versiones. Invariante:
//! `paridad_completa` solo con los tres canales `probado_ok` en la
//! misma versión; sin éxitos el veredicto conserva el fallo o la
//! incertidumbre; sin evidencia (intento presente, `sin_evidencia`)
//! se distingue del fallo demostrado (`probado_fallo`) y del canal
//! omitido (`pendiente` sin intento). BEG-096: la mezcla de
//! versiones emite un grupo por versión, ninguno con paridad.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn compare(stdin: &str) -> Output {
    let mut child = Command::new(bin())
        .args(["parity", "compare"])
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

fn stdout_of(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Resultado JSONL y estado esperado según la letra de la terna:
/// O = éxito acreditado, F = fallo demostrado, S = sin evidencia.
fn libro(letra: char) -> (&'static str, &'static str) {
    match letra {
        'O' => ("success", "probado_ok"),
        'F' => ("failure", "probado_fallo"),
        _ => ("no_evidence", "sin_evidencia"),
    }
}

fn linea(canal: &str, letra: char, version: &str) -> String {
    let (resultado, _) = libro(letra);
    let extra = if canal == "agente" {
        let ejecuciones = if letra == 'O' { 1 } else { 0 };
        format!(",\"herramienta_anunciada\":true,\"ejecuciones_herramienta\":{ejecuciones}")
    } else {
        String::new()
    };
    format!(
        "{{\"operacion\":\"exportar-png\",\"canal\":\"{canal}\",\"intento\":\"{canal}-1\",\"actor\":\"actor-{canal}\",\"version\":\"{version}\",\"resultado\":\"{resultado}\",\"evidencia\":\"evidencia-{canal}\"{extra}}}\n"
    )
}

fn terna(r: char, t: char, a: char) -> String {
    format!(
        "{}{}{}",
        linea("raton", r, "v1"),
        linea("teclado", t, "v1"),
        linea("agente", a, "v1")
    )
}

/// Veredicto esperado por terna (ratón, teclado, agente), misma
/// versión. Solo OOO admite paridad completa; sin ningún éxito,
/// `fallo_sin_exitos` si hay fallo demostrado y
/// `sin_evidencia_sin_exitos` si todo es incertidumbre; con algún
/// éxito, el fallo demostrado nombra su canal
/// (`discrepancia_*`, prioridad teclado > ratón > agente como en
/// BEG-011) y la sola incertidumbre u omisión queda
/// `incompleta_pendiente`.
const MATRIZ: [(char, char, char, &str); 27] = [
    ('O', 'O', 'O', "paridad_completa"),
    ('O', 'O', 'F', "discrepancia_agente"),
    ('O', 'O', 'S', "incompleta_pendiente"),
    ('O', 'F', 'O', "discrepancia_teclado"),
    ('O', 'F', 'F', "discrepancia_teclado"),
    ('O', 'F', 'S', "discrepancia_teclado"),
    ('O', 'S', 'O', "incompleta_pendiente"),
    ('O', 'S', 'F', "discrepancia_agente"),
    ('O', 'S', 'S', "incompleta_pendiente"),
    ('F', 'O', 'O', "discrepancia_raton"),
    ('F', 'O', 'F', "discrepancia_raton"),
    ('F', 'O', 'S', "discrepancia_raton"),
    ('F', 'F', 'O', "discrepancia_teclado"),
    ('F', 'F', 'F', "fallo_sin_exitos"),
    ('F', 'F', 'S', "fallo_sin_exitos"),
    ('F', 'S', 'O', "discrepancia_raton"),
    ('F', 'S', 'F', "fallo_sin_exitos"),
    ('F', 'S', 'S', "fallo_sin_exitos"),
    ('S', 'O', 'O', "incompleta_pendiente"),
    ('S', 'O', 'F', "discrepancia_agente"),
    ('S', 'O', 'S', "incompleta_pendiente"),
    ('S', 'F', 'O', "discrepancia_teclado"),
    ('S', 'F', 'F', "fallo_sin_exitos"),
    ('S', 'F', 'S', "fallo_sin_exitos"),
    ('S', 'S', 'O', "incompleta_pendiente"),
    ('S', 'S', 'F', "fallo_sin_exitos"),
    ('S', 'S', 'S', "sin_evidencia_sin_exitos"),
];

#[test]
fn matriz_27_ternas_verifican_veredicto_y_estado_por_canal() {
    let mut fallos: Vec<String> = Vec::new();
    for (r, t, a, esperado) in MATRIZ {
        let out = compare(&terna(r, t, a));
        if out.status.code() != Some(0) {
            fallos.push(format!(
                "{r}{t}{a}: salida {} stderr={}",
                out.status.code().map_or("?".into(), |c| c.to_string()),
                String::from_utf8_lossy(&out.stderr)
            ));
            continue;
        }
        let s = stdout_of(&out);
        let marca = format!("\"veredicto\":\"{esperado}\"");
        if !s.contains(&marca) {
            fallos.push(format!("{r}{t}{a}: falta {marca} en {s}"));
        }
        if esperado != "paridad_completa" && s.contains("paridad_completa") {
            fallos.push(format!("{r}{t}{a}: afirma paridad sin derecho en {s}"));
        }
        for (canal, letra) in [("raton", r), ("teclado", t), ("agente", a)] {
            let estado = libro(letra).1;
            let needle = format!("\"canal\":\"{canal}\",\"estado\":\"{estado}\"");
            if !s.contains(&needle) {
                fallos.push(format!("{r}{t}{a}: falta {needle} en {s}"));
            }
        }
    }
    assert!(
        fallos.is_empty(),
        "{} de 27 ternas incumplen el veredicto esperado:\n{}",
        fallos.len(),
        fallos.join("\n")
    );
}

#[test]
fn sin_evidencia_fallo_y_omision_son_tres_estados_distintos() {
    // Todo sin evidencia: incertidumbre declarada, ni fallo ni omisión.
    let out = compare(&terna('S', 'S', 'S'));
    assert_eq!(out.status.code(), Some(0));
    let s = stdout_of(&out);
    assert!(s.contains(r#""tipo":"canal_sin_evidencia""#), "{s}");
    assert!(!s.contains("inalcanzable"), "{s}");
    assert!(!s.contains("canal_pendiente"), "{s}");
    assert!(
        s.contains(r#""veredicto":"sin_evidencia_sin_exitos""#),
        "{s}"
    );

    // Todo fallo demostrado: discrepancias de canal, sin paridad.
    let out = compare(&terna('F', 'F', 'F'));
    assert_eq!(out.status.code(), Some(0));
    let s = stdout_of(&out);
    assert!(s.contains(r#""tipo":"raton_inalcanzable""#), "{s}");
    assert!(s.contains(r#""tipo":"teclado_inalcanzable""#), "{s}");
    assert!(s.contains(r#""tipo":"agente_no_alcanza_operacion""#), "{s}");
    assert!(s.contains(r#""veredicto":"fallo_sin_exitos""#), "{s}");

    // Canal omitido: pendiente sin intento, distinto de sin evidencia.
    let stdin = format!(
        "{}{}",
        linea("raton", 'O', "v1"),
        linea("agente", 'O', "v1")
    );
    let out = compare(&stdin);
    assert_eq!(out.status.code(), Some(0));
    let s = stdout_of(&out);
    assert!(
        s.contains(r#""canal":"teclado","estado":"pendiente","intento":null"#),
        "{s}"
    );
    assert!(s.contains(r#""tipo":"canal_pendiente""#), "{s}");
    assert!(!s.contains("canal_sin_evidencia"), "{s}");
    assert!(s.contains(r#""veredicto":"incompleta_pendiente""#), "{s}");
}

#[test]
fn mezcla_versiones_no_comparte_paridad() {
    // Los tres canales acreditados, pero teclado en otra versión:
    // no hay paridad satisfactoria porque no es la misma versión.
    // BEG-096: la mezcla se emite como dos grupos por versión
    // (v1 sin teclado, v2 solo teclado), ambos incompletos; se
    // conserva el invariante «sin paridad» con la nueva
    // representación separada, sin un conjunto homogéneo.
    let stdin = format!(
        "{}{}{}",
        linea("raton", 'O', "v1"),
        linea("teclado", 'O', "v2"),
        linea("agente", 'O', "v1")
    );
    let out = compare(&stdin);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let s = stdout_of(&out);
    assert_eq!(
        s.matches(r#""veredicto":"incompleta_pendiente""#).count(),
        2,
        "{s}"
    );
    assert!(
        s.contains(r#""operacion":"exportar-png","version":"v1""#),
        "{s}"
    );
    assert!(
        s.contains(r#""operacion":"exportar-png","version":"v2""#),
        "{s}"
    );
    assert!(!s.contains("paridad_completa"), "{s}");
    assert!(
        s.contains(r#""canal":"teclado","estado":"probado_ok""#),
        "{s}"
    );
    assert!(s.contains(r#""version":"v2""#), "{s}");
    // En el grupo v1 el teclado queda pendiente, no acreditado.
    assert!(
        s.contains(r#""canal":"teclado","estado":"pendiente","intento":null"#),
        "{s}"
    );
}
