//! BEG-031 — Presión de una sesión acompañada contra el binario:
//! resumen que separa causas, pausa de la fuente `pty` que retiene
//! y pone al día sin duplicar, rechazo declarado de fuentes sin
//! consumidor cableado y reposo corto con cero modelo (la corrida
//! real de 300 s vive versionada en `lab/031-presion/reposo.py`).

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn test_socket(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("begira-pt-{tag}-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&p);
    p
}

fn wait_socket(socket: &Path) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !socket.exists() {
        assert!(Instant::now() < deadline, "socket no apareció: {}", socket.display());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn http(socket: &Path, method: &str, target: &str) -> (u16, String) {
    let mut s = UnixStream::connect(socket).expect("conectar al socket");
    s.write_all(
        format!("{method} {target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").as_bytes(),
    )
    .unwrap();
    let mut raw = String::new();
    s.read_to_string(&mut raw).unwrap();
    let status: u16 = raw.split_whitespace().nth(1).and_then(|v| v.parse().ok()).unwrap_or(0);
    let body = raw.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (status, body)
}

fn spawn_serve_pty(socket: &Path, script: &str) -> Child {
    Command::new(bin())
        .arg("serve")
        .arg("--socket")
        .arg(socket)
        .arg("--retain-secs")
        .arg("30")
        .arg("--pty")
        .arg("--")
        .arg("/bin/sh")
        .arg("-c")
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

fn stop(socket: &Path, child: &mut Child) {
    let _ = http(socket, "DELETE", "/revoke");
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(_) => return,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Extrae un entero tras `"clave":` del JSON plano del socket.
fn json_u64(body: &str, clave: &str) -> Option<u64> {
    let patron = format!("\"{clave}\":");
    let pos = body.find(&patron)? + patron.len();
    let resto = &body[pos..];
    let fin = resto.find(|c: char| !c.is_ascii_digit())?;
    resto[..fin].parse().ok()
}

#[test]
fn resumen_separa_causas_y_declara_modelo_cero() {
    let socket = test_socket("resumen");
    let mut serve = spawn_serve_pty(&socket, "echo MARCA-RESUMEN; sleep 20");
    wait_socket(&socket);
    // La pantalla fuerza el vaciamiento de la cola: tras leerla la
    // evaluación ya ocurrió y el resumen debe contarla separada.
    let (status, pantalla) = http(&socket, "GET", "/screen");
    assert_eq!(status, 200);
    assert!(pantalla.contains("MARCA-RESUMEN"), "pantalla={pantalla}");
    let (status, resumen) = http(&socket, "GET", "/pressure");
    assert_eq!(status, 200);
    for fragmento in [
        "\"revision\":\"begira.presion/1\"",
        "\"origin_wait\":{",
        "\"evaluation\":{",
        "\"tool_calls\":{\"count\":0",
        "\"model\":{\"count\":0",
        "\"queue\":{",
        "\"capacity\":256",
        "\"dropped_overflow\":0",
        "\"dropped\":{",
        "\"evidence_facts\":",
        "\"notice_events\":",
        "\"domain_operations\":",
        "\"otlp_attributes\":",
        "\"tickers\":[",
        "\"name\":\"notice-silence\"",
        "\"name\":\"accept-loop\"",
        "\"flush_timeouts\":0",
    ] {
        assert!(resumen.contains(fragmento), "falta {fragmento} en {resumen}");
    }
    // La evaluación ocurrió (muestras > 0) y el modelo quedó a cero:
    // en el proceso local no hay inferencia que atribuir.
    assert!(json_u64(&resumen, "samples").unwrap_or(0) > 0, "resumen={resumen}");
    assert!(json_u64(&resumen, "delivered").unwrap_or(0) >= 1, "resumen={resumen}");
    stop(&socket, &mut serve);
}

#[test]
fn pausa_retrasa_el_consumo_y_reanudar_pone_al_dia_sin_duplicar() {
    let dir = std::env::temp_dir().join(format!("begira-pt-gate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let puerta = dir.join("puerta");
    let script = format!(
        "while [ ! -f {} ]; do sleep 0.02; done; echo MARCA-PAUSADA; sleep 20",
        puerta.display()
    );
    let socket = test_socket("pausa");
    let mut serve = spawn_serve_pty(&socket, &script);
    wait_socket(&socket);

    let (status, body) = http(&socket, "POST", "/pressure/pause?source=pty");
    assert_eq!(status, 200, "body={body}");
    assert!(body.contains("\"paused\":true"), "body={body}");

    std::fs::write(&puerta, b"").unwrap();
    std::thread::sleep(Duration::from_millis(400));

    // Pausada: el origen ya entregó (la marca está en la cola) pero
    // el consumidor no la evaluó: la pantalla no la muestra y el
    // resumen declara lo retenido sin perder la cuenta.
    let (_, pantalla) = http(&socket, "GET", "/screen");
    assert!(
        !pantalla.contains("MARCA-PAUSADA"),
        "pausada no debe evaluar aún: {pantalla}"
    );
    let (_, resumen) = http(&socket, "GET", "/pressure");
    assert!(resumen.contains("\"paused_sources\":[\"pty\"]"), "resumen={resumen}");
    assert!(json_u64(&resumen, "pending").unwrap_or(0) > 0, "resumen={resumen}");
    assert_eq!(json_u64(&resumen, "delivered").unwrap_or(99), 0, "resumen={resumen}");

    let (status, body) = http(&socket, "POST", "/pressure/resume?source=pty");
    assert_eq!(status, 200, "body={body}");

    // Reanudada: se pone al día y la marca aparece una sola vez.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut vista = String::new();
    while Instant::now() < deadline {
        let (_, pantalla) = http(&socket, "GET", "/screen");
        if pantalla.contains("MARCA-PAUSADA") {
            vista = pantalla;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(vista.contains("MARCA-PAUSADA"), "tras reanudar debe verse: {vista}");
    assert_eq!(
        vista.matches("MARCA-PAUSADA").count(),
        1,
        "sin duplicar efectos: {vista}"
    );
    let (_, resumen) = http(&socket, "GET", "/pressure");
    assert_eq!(json_u64(&resumen, "delivered").unwrap_or(0), 1, "resumen={resumen}");
    assert_eq!(json_u64(&resumen, "pending").unwrap_or(99), 0, "resumen={resumen}");

    stop(&socket, &mut serve);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pausa_de_fuente_sin_consumidor_se_rechaza_declarado() {
    let socket = test_socket("noencolada");
    let mut serve = spawn_serve_pty(&socket, "sleep 20");
    wait_socket(&socket);
    let (status, body) = http(&socket, "POST", "/pressure/pause?source=domain");
    assert_eq!(status, 409, "body={body}");
    assert!(body.contains("source_not_queued"), "body={body}");
    assert!(body.contains("\"source\":\"domain\""), "body={body}");
    let (status, body) = http(&socket, "POST", "/pressure/pause?source=inexistente");
    assert_eq!(status, 400, "body={body}");
    assert!(body.contains("unknown_source"), "body={body}");
    let (status, _) = http(&socket, "GET", "/pressure/pause?source=pty");
    assert_eq!(status, 405, "pausa exige POST");
    stop(&socket, &mut serve);
}

#[test]
fn reposo_corto_cero_modelo_cero_entregas_y_tick_en_silencio() {
    // Versión corta del reposo real de 300 s (lab/031-presion):
    // mismos bloqueos sin temporizador en la cola, en el tick de
    // silencio y en la aceptación (BEG-065: bloqueante, sin sondeo).
    let socket = test_socket("reposo");
    let mut serve = spawn_serve_pty(&socket, "sleep 20");
    wait_socket(&socket);
    let (_, antes) = http(&socket, "GET", "/pressure");
    std::thread::sleep(Duration::from_millis(600));
    let (_, despues) = http(&socket, "GET", "/pressure");
    assert_eq!(json_u64(&antes, "count").unwrap_or(99), 0, "antes={antes}");
    assert_eq!(json_u64(&despues, "count").unwrap_or(99), 0, "despues={despues}");
    // delivered no se movió (sin salida no hay entregas que evaluar):
    // se lee tras "delivered_bytes" para no confundir claves.
    let entregadas = |b: &str| -> Option<u64> {
        let pos = b.find("\"delivered\":")? + "\"delivered\":".len();
        let resto = &b[pos..];
        resto[..resto.find(',')?].parse().ok()
    };
    assert_eq!(entregadas(&antes), entregadas(&despues), "antes={antes} despues={despues}");
    assert_eq!(json_u64(&antes, "delivered_bytes").unwrap_or(99), 0);
    // BEG-065: la aceptación ya no sondea; en reposo sus despertares
    // (conexiones aceptadas) no crecen salvo la propia lectura: a lo
    // sumo una más, la de la segunda consulta. Y se declara bloqueante.
    let despertares_aceptacion = |b: &str| -> Option<u64> {
        let pos = b.find("\"accept-loop\"")?;
        let resto = &b[pos..];
        resto.find("\"blocking\":true")?;
        json_u64(resto, "wakes")
    };
    let antes_wakes = despertares_aceptacion(&antes).expect("antes={antes}");
    let despues_wakes = despertares_aceptacion(&despues).expect("despues={despues}");
    assert!(
        despues_wakes <= antes_wakes + 1,
        "la aceptación despertó en reposo: {antes_wakes} -> {despues_wakes}"
    );
    stop(&socket, &mut serve);
}

#[test]
fn lectura_limpia_declara_actualizada_y_sin_vuelo() {
    // BEG-047 (lectura limpia de comparación): sin barrera ni
    // pérdida, la vista servida coincide con la salida y la marca
    // la declara actualizada, sin nada en vuelo ni continuidad rota.
    let socket = test_socket("limpia047");
    let mut serve = spawn_serve_pty(&socket, "echo MARCA-LIMPIA-047; sleep 20");
    wait_socket(&socket);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut vista = String::new();
    while Instant::now() < deadline {
        let (_, pantalla) = http(&socket, "GET", "/screen");
        if pantalla.contains("MARCA-LIMPIA-047") && pantalla.contains("\"up_to_date\":true") {
            vista = pantalla;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(vista.contains("MARCA-LIMPIA-047"), "vista limpia: {vista}");
    assert!(vista.contains("\"up_to_date\":true"), "actualizada: {vista}");
    assert!(vista.contains("\"continuity_broken\":false"), "sin pérdida: {vista}");
    assert!(vista.contains("\"pending_apply\":0"), "nada por aplicar: {vista}");
    let (_, resumen) = http(&socket, "GET", "/pressure");
    assert!(resumen.contains("\"in_flight\":0"), "sin vuelo: {resumen}");
    stop(&socket, &mut serve);
}
