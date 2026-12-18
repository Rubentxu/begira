//! Integración BEG-013 (cableado CLI): `begira repetition evaluate`
//! lee intentos observados JSONL por stdin y emite los grupos
//! evaluados por stdout —cada repetición conservada como hecho,
//! hipótesis con hechos y comprobación faltante, clave de hallazgo
//! regla+componente confirmado+variante— sin veredicto de duplicado
//! ni puntuación de calidad (siempre `null`).

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn evaluate(stdin: &str) -> Output {
    let mut child = Command::new(bin())
        .args(["repetition", "evaluate"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("lanzar begira repetition evaluate");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(stdin.as_bytes())
        .expect("escribir intentos");
    child.wait_with_output().expect("esperar salida")
}

#[test]
fn doble_clic_previsto_queda_sin_veredicto_de_duplicado() {
    // Tres clics rápidos con respuesta observada en el mismo paso:
    // cada clic se conserva, la clasificación sigue siendo la de
    // causa por determinar y la hipótesis de gesto queda apoyada
    // con su comprobación pendiente — nunca «operación duplicada».
    let stdin = concat!(
        "{\"id\":\"c1\",\"intencion\":\"abrir-item\",\"paso\":\"confirmar-apertura\",\"pantalla\":\"lista\",\"espera_observada_ms\":120,\"respuesta\":\"confirmed\",\"operacion\":\"op-1\",\"ayuda\":null,\"reproduccion\":\"repro-c1\",\"inspeccion\":null}\n",
        "{\"id\":\"c2\",\"intencion\":\"abrir-item\",\"paso\":\"confirmar-apertura\",\"pantalla\":\"lista\",\"espera_observada_ms\":110,\"respuesta\":\"confirmed\",\"operacion\":\"op-1\",\"ayuda\":null,\"reproduccion\":\"repro-c2\",\"inspeccion\":null}\n",
        "{\"id\":\"c3\",\"intencion\":\"abrir-item\",\"paso\":\"confirmar-apertura\",\"pantalla\":\"ficha\",\"espera_observada_ms\":300,\"respuesta\":\"confirmed\",\"operacion\":\"op-1\",\"ayuda\":null,\"reproduccion\":\"repro-c3\",\"inspeccion\":null}\n",
    );
    let out = evaluate(stdin);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains(r#""puntuacion_calidad":null"#), "{stdout}");
    assert!(
        stdout.contains("repeticion_observada_causa_por_determinar"),
        "{stdout}"
    );
    assert!(stdout.contains("gesto_repetido_previsto"), "{stdout}");
    assert!(stdout.contains("comprobacion_que_falta"), "{stdout}");
    assert!(
        stdout.contains(r#""relacion_con_los_hechos":"apoyada_por_los_hechos""#),
        "{stdout}"
    );
    assert!(!stdout.contains("operacion_duplicada"), "{stdout}");
    for id in ["c1", "c2", "c3"] {
        assert!(stdout.contains(&format!(r#""id":"{id}""#)), "{stdout}");
    }
}

#[test]
fn confirmaciones_de_negocio_distintas_no_se_fusionan() {
    // Dos confirmaciones con operación distinta en el mismo paso:
    // no se fusionan como duplicado; quedan dos operaciones
    // confirmadas distintas y la hipótesis con su cruce pendiente.
    // Misma regla+componente confirmado+variante: un hallazgo
    // compartido conserva ambas reproducciones.
    let inspeccion = r#"{"rule":".boton-pagar","component":"BotonPagar","variant":"primaria","theme":"claro"}"#;
    let stdin = format!(
        "{{\"id\":\"b1\",\"intencion\":\"pagar\",\"paso\":\"confirmar-pago\",\"pantalla\":\"caja\",\"espera_observada_ms\":800,\"respuesta\":\"confirmed\",\"operacion\":\"pago-1\",\"ayuda\":\"assisted\",\"reproduccion\":\"repro-b1\",\"inspeccion\":{inspeccion}}}\n\
         {{\"id\":\"b2\",\"intencion\":\"pagar\",\"paso\":\"confirmar-pago\",\"pantalla\":\"caja\",\"espera_observada_ms\":900,\"respuesta\":\"confirmed\",\"operacion\":\"pago-2\",\"ayuda\":\"delegated\",\"reproduccion\":\"repro-b2\",\"inspeccion\":{inspeccion}}}\n"
    );
    let out = evaluate(&stdin);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.contains("confirmaciones_de_negocio_distintas"),
        "{stdout}"
    );
    assert!(
        stdout.contains("operaciones_confirmadas_distintas"),
        "{stdout}"
    );
    assert!(stdout.contains("pago-1"), "{stdout}");
    assert!(stdout.contains("pago-2"), "{stdout}");
    assert!(!stdout.contains("operacion_duplicada"), "{stdout}");
    assert!(
        stdout.contains("regla:.boton-pagar|componente:BotonPagar|variante:primaria"),
        "{stdout}"
    );
    assert!(stdout.contains(r#""compartido":true"#), "{stdout}");
    assert!(stdout.contains("repro-b1"), "{stdout}");
    assert!(stdout.contains("repro-b2"), "{stdout}");
}

#[test]
fn secuencia_de_ayuda_siempre_es_una_lista_json_valida() {
    // Regresión BEG-013: sin peticiones de ayuda la secuencia se
    // emitía sin corchetes (`"secuencia_de_ayuda":null,null,null}`)
    // y el informe dejaba de ser JSON parseable. Debe salir siempre
    // como lista por intento, igual que `esperas_ms` y `respuestas`:
    // `null` por intento sin ayuda.
    let sin_ayuda = concat!(
        "{\"id\":\"a1\",\"intencion\":\"abrir-item\",\"paso\":\"confirmar-apertura\",\"pantalla\":\"lista\",\"espera_observada_ms\":120,\"respuesta\":\"confirmed\",\"operacion\":\"op-1\",\"ayuda\":null,\"reproduccion\":\"repro-a1\",\"inspeccion\":null}\n",
        "{\"id\":\"a2\",\"intencion\":\"abrir-item\",\"paso\":\"confirmar-apertura\",\"pantalla\":\"lista\",\"espera_observada_ms\":110,\"respuesta\":\"confirmed\",\"operacion\":\"op-1\",\"ayuda\":null,\"reproduccion\":\"repro-a2\",\"inspeccion\":null}\n",
        "{\"id\":\"a3\",\"intencion\":\"abrir-item\",\"paso\":\"confirmar-apertura\",\"pantalla\":\"ficha\",\"espera_observada_ms\":300,\"respuesta\":\"confirmed\",\"operacion\":\"op-1\",\"ayuda\":null,\"reproduccion\":\"repro-a3\",\"inspeccion\":null}\n",
    );
    let out = evaluate(sin_ayuda);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.contains(r#""secuencia_de_ayuda":[null,null,null]"#),
        "{stdout}"
    );
    assert!(
        !stdout.contains(r#""secuencia_de_ayuda":null"#),
        "la secuencia nunca es un escalar suelto: {stdout}"
    );

    // Con ayuda en algún intento: la secuencia conserva el orden
    // por intento, con `null` solo donde no la hubo.
    let mixta = concat!(
        "{\"id\":\"m1\",\"intencion\":\"pagar\",\"paso\":\"confirmar-pago\",\"pantalla\":\"caja\",\"espera_observada_ms\":800,\"respuesta\":\"confirmed\",\"operacion\":\"pago-1\",\"ayuda\":\"assisted\",\"reproduccion\":\"repro-m1\",\"inspeccion\":null}\n",
        "{\"id\":\"m2\",\"intencion\":\"pagar\",\"paso\":\"confirmar-pago\",\"pantalla\":\"caja\",\"espera_observada_ms\":850,\"respuesta\":\"confirmed\",\"operacion\":\"pago-1\",\"ayuda\":null,\"reproduccion\":\"repro-m2\",\"inspeccion\":null}\n",
        "{\"id\":\"m3\",\"intencion\":\"pagar\",\"paso\":\"confirmar-pago\",\"pantalla\":\"caja\",\"espera_observada_ms\":900,\"respuesta\":\"confirmed\",\"operacion\":\"pago-2\",\"ayuda\":\"delegated\",\"reproduccion\":\"repro-m3\",\"inspeccion\":null}\n",
    );
    let out = evaluate(mixta);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.contains(r#""secuencia_de_ayuda":["assisted",null,"delegated"]"#),
        "{stdout}"
    );
}

#[test]
fn entrada_vacia_o_json_invalido_falla_honesta() {
    // Sin intentos o con una línea ilegible: error claro por
    // stderr y salida distinta de cero, sin agrupar en silencio.
    let out = evaluate("");
    assert_ne!(out.status.code(), Some(0), "{out:?}");
    assert!(!String::from_utf8_lossy(&out.stderr).is_empty());

    let out = evaluate("esto no es json\n");
    assert_ne!(out.status.code(), Some(0), "{out:?}");
    assert!(!String::from_utf8_lossy(&out.stderr).is_empty());
    assert!(String::from_utf8_lossy(&out.stdout).is_empty());
}

#[test]
fn linea_erronea_se_comunica_con_su_numero() {
    // BEG-067 (AC#1): lectura incremental; la línea errónea se
    // comunica con su número físico (las líneas en blanco cuentan)
    // y no se evalúa nada.
    let buena = "{\"id\":\"c1\",\"intencion\":\"pagar\",\"paso\":\"confirmar\",\"pantalla\":\"caja\",\"espera_observada_ms\":10,\"respuesta\":\"confirmed\",\"operacion\":\"op-1\",\"ayuda\":null,\"reproduccion\":\"repro-c1\",\"inspeccion\":null}\n";
    let stdin = format!("{buena}\nesto-no-es-json\n");
    let out = evaluate(&stdin);
    assert_ne!(out.status.code(), Some(0), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("línea 3"), "stderr: {stderr}");
    assert!(stderr.contains("json_invalido"), "stderr: {stderr}");
    assert!(String::from_utf8_lossy(&out.stdout).is_empty());
}

/// BEG-089 (DoD, caso mixto): dos confirmados de tres se leen
/// como «2 de 3» en la salida de consola, y la espera cero
/// medida, la ausente y la de 500 ms salen sin confundirse.
#[test]
fn dos_confirmados_de_tres_y_esperas_sin_confundir() {
    let stdin = concat!(
        "{\"id\":\"m1\",\"intencion\":\"pagar\",\"paso\":\"confirmar-pago\",\"pantalla\":\"caja\",\"espera_observada_ms\":0,\"respuesta\":\"confirmed\",\"operacion\":\"pago-1\",\"ayuda\":null,\"reproduccion\":\"repro-m1\",\"inspeccion\":null}\n",
        "{\"id\":\"m2\",\"intencion\":\"pagar\",\"paso\":\"confirmar-pago\",\"pantalla\":\"caja\",\"espera_observada_ms\":null,\"respuesta\":\"confirmed\",\"operacion\":\"pago-2\",\"ayuda\":null,\"reproduccion\":\"repro-m2\",\"inspeccion\":null}\n",
        "{\"id\":\"m3\",\"intencion\":\"pagar\",\"paso\":\"confirmar-pago\",\"pantalla\":\"caja\",\"espera_observada_ms\":500,\"respuesta\":\"rejected\",\"operacion\":null,\"ayuda\":null,\"reproduccion\":\"repro-m3\",\"inspeccion\":null}\n",
    );
    let out = evaluate(stdin);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stderr).is_empty());
    assert!(stdout.contains(r#""intentos_total":3"#), "{stdout}");
    assert!(stdout.contains(r#""intentos_confirmados":2"#), "{stdout}");
    assert!(
        stdout.contains("2 de 3 intentos confirmados"),
        "el recuento se reconstruye desde el texto: {stdout}"
    );
    assert!(stdout.contains(r#""esperas_ms":[0,null,500]"#), "{stdout}");
    assert!(
        stdout.contains(r#""espera_observada_ms":0"#),
        "cero medido: {stdout}"
    );
    assert!(
        stdout.contains(r#""espera_observada_ms":null"#),
        "ausente, no cero: {stdout}"
    );
}

/// BEG-089 (DoD): un intento sin tiempo y otro con cero medido
/// se distinguen en texto y en JSON al comparar la salida de
/// consola (stdout) de ambos casos.
#[test]
fn sin_espera_y_cero_medido_se_distinguen_en_consola() {
    let sin_tiempo = "{\"id\":\"s1\",\"intencion\":\"guardar\",\"paso\":\"confirmar\",\"pantalla\":\"editor\",\"espera_observada_ms\":null,\"respuesta\":null,\"operacion\":null,\"ayuda\":null,\"reproduccion\":\"repro-s1\",\"inspeccion\":null}\n";
    let out_sin = evaluate(sin_tiempo);
    let stdout_sin = String::from_utf8_lossy(&out_sin.stdout);
    assert_eq!(out_sin.status.code(), Some(0), "{stdout_sin}");
    assert!(
        stdout_sin.contains("sin espera medida y sin respuesta"),
        "{stdout_sin}"
    );
    assert!(
        !stdout_sin.contains("con espera medida"),
        "ausente jamás como medida: {stdout_sin}"
    );
    assert!(
        stdout_sin.contains(r#""espera_maxima_ms":null"#),
        "{stdout_sin}"
    );

    let con_cero = "{\"id\":\"s1\",\"intencion\":\"guardar\",\"paso\":\"confirmar\",\"pantalla\":\"editor\",\"espera_observada_ms\":0,\"respuesta\":null,\"operacion\":null,\"ayuda\":null,\"reproduccion\":\"repro-s1\",\"inspeccion\":null}\n";
    let out_cero = evaluate(con_cero);
    let stdout_cero = String::from_utf8_lossy(&out_cero.stdout);
    assert_eq!(out_cero.status.code(), Some(0), "{stdout_cero}");
    assert!(
        stdout_cero.contains("espera medida de 0 ms y sin respuesta"),
        "{stdout_cero}"
    );
    assert!(
        stdout_cero.contains(r#""espera_maxima_ms":0"#),
        "{stdout_cero}"
    );
    assert_ne!(
        stdout_sin, stdout_cero,
        "ausente y cero no producen la misma salida"
    );
}

/// BEG-089 (DoD): un error semántico (id repetido) con líneas
/// vacías intercaladas cita la línea física original en el
/// registro (stderr) y no evalúa nada (stdout vacío).
#[test]
fn error_semantico_con_lineas_vacias_cita_la_linea_fisica() {
    let buena = "{\"id\":\"x\",\"intencion\":\"pagar\",\"paso\":\"confirmar\",\"pantalla\":\"caja\",\"espera_observada_ms\":10,\"respuesta\":\"confirmed\",\"operacion\":\"op-1\",\"ayuda\":null,\"reproduccion\":\"repro-x\",\"inspeccion\":null}\n";
    let duplicada = "{\"id\":\"x\",\"intencion\":\"pagar\",\"paso\":\"confirmar\",\"pantalla\":\"caja\",\"espera_observada_ms\":20,\"respuesta\":\"confirmed\",\"operacion\":\"op-2\",\"ayuda\":null,\"reproduccion\":\"repro-x2\",\"inspeccion\":null}\n";
    // Línea 1 en blanco, buena en la 2, blanco en la 3, duplicada en la 4.
    let stdin = format!("\n{buena}\n{duplicada}");
    let out = evaluate(&stdin);
    assert_ne!(out.status.code(), Some(0), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("línea física 4"),
        "el duplicado es la línea física 4: {stderr}"
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).is_empty(),
        "nada evaluado: {}",
        String::from_utf8_lossy(&out.stdout)
    );
}
