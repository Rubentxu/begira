//! Integración BEG-016: el resultado de una ejecución real de
//! PipelineK se explica desde su `RunFinished` (filtrado por
//! `runId`), nunca desde el código de salida del lector.
//!
//! Las capturas de `tests/fixtures/` son JSONL **reales** generadas
//! con el CLI instalado (PipelineK 0.103.0) ejecutando dos jobs
//! propios mínimos en `/tmp` — uno correcto y otro fallido — y
//! leyendo sus eventos con `pipelinek events --typed` (sin tocar el
//! repositorio de PipelineK). El «lector» de estas pruebas es un
//! guion falso que emite esa captura y sale con 0, exactamente como
//! el lector real (`events --typed`/`--follow` salieron 0 sobre el
//! run fallido): si Begira creyera al lector, diría éxito donde el
//! job falló.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

const RUN_OK: &str = "468bb9c9-9cac-476d-b065-1ed6c09ecd60";
const RUN_FAIL: &str = "7c3d526b-a8ce-4e23-9032-eff96062fd00";

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn tmp_path(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let p = std::env::temp_dir().join(format!(
        "begira-pipelinek-it-{}-{tag}-{nanos}",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&p);
    p
}

/// Guion falso de `pipelinek`: emite por `events`/`console` el
/// fichero que digan las variables `BEG016_FAKE_*` y sale con 0.
/// Reproduce al lector real en lo decisivo: termina con éxito
/// aunque el run haya fallado.
fn fake_pipelinek_bin() -> PathBuf {
    let path = tmp_path("fake-pipelinek");
    let script = "#!/bin/sh\n\
        case \"$1\" in\n\
        events) cat \"$BEG016_FAKE_EVENTS_FILE\" ;;\n\
        console) cat \"$BEG016_FAKE_CONSOLE_FILE\" ;;\n\
        *) echo \"fake: verbo no soportado: $1\" >&2; exit 9 ;;\n\
        esac\n";
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn run(args: &[&str]) -> Output {
    Command::new(bin()).args(args).output().unwrap()
}

fn run_with_env(args: &[&str], envs: &[(&str, &Path)]) -> Output {
    let mut cmd = Command::new(bin());
    cmd.args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).to_string()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).to_string()
}

fn last_line(text: &str) -> &str {
    text.lines().last().unwrap_or("")
}

#[test]
fn explain_ok_desde_fixture_real() {
    let state = tmp_path("state-ok.json");
    let out = run(&[
        "pipelinek",
        "explain",
        "--run",
        RUN_OK,
        "--events-file",
        fixture("pipelinek-ok.jsonl").to_str().unwrap(),
        "--state",
        state.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    let json = stdout(&out);
    assert!(json.contains("\"state\":\"finished\""), "{json}");
    assert!(json.contains("\"outcome\":\"success\""), "{json}");
    assert!(
        json.contains("\"outcome_source\":\"RunFinished\""),
        "{json}"
    );
    assert!(json.contains("\"events_cursor\":9"), "{json}");
    let _ = std::fs::remove_file(&state);
}

#[test]
fn explain_fallo_aunque_el_lector_salga_con_cero() {
    // AC#1: el lector (guion falso que copia al real) termina en 0
    // sobre un run fallido; el resultado sale del RunFinished.
    let fake = fake_pipelinek_bin();
    let state = tmp_path("state-fail.json");
    let out = run_with_env(
        &[
            "pipelinek",
            "explain",
            "--run",
            RUN_FAIL,
            "--db",
            "/tmp/beg016-no-existe.db",
            "--pipelinek-bin",
            fake.to_str().unwrap(),
            "--state",
            state.to_str().unwrap(),
        ],
        &[("BEG016_FAKE_EVENTS_FILE", &fixture("pipelinek-fail.jsonl"))],
    );
    // Nuestro código 1 = fallo confirmado (no el 0 del lector).
    assert_eq!(out.status.code(), Some(1), "stderr: {}", stderr(&out));
    let json = stdout(&out);
    assert!(json.contains("\"state\":\"finished\""), "{json}");
    assert!(json.contains("\"outcome\":\"failure\""), "{json}");
    assert!(json.contains("\"reader_exit\":0"), "{json}");
    assert!(
        json.contains("\"outcome_source\":\"RunFinished\""),
        "{json}"
    );
    assert!(json.contains("\"step_name\":\"work/sh-0\""), "{json}");
    assert!(json.contains("\"failure_kind\":\"SCRIPT\""), "{json}");
    let _ = std::fs::remove_file(&state);
    let _ = std::fs::remove_file(&fake);
}

#[test]
fn terminal_de_otro_run_no_explica_este() {
    // AC#1 (filtro por runId): el JSONL es del run correcto
    // (success) pero se sigue el run fallido: todo es ajeno y, sin
    // terminal propio, el seguimiento queda interrumpido.
    let state = tmp_path("state-foreign.json");
    let out = run(&[
        "pipelinek",
        "explain",
        "--run",
        RUN_FAIL,
        "--events-file",
        fixture("pipelinek-ok.jsonl").to_str().unwrap(),
        "--state",
        state.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(3), "stderr: {}", stderr(&out));
    let json = stdout(&out);
    assert!(json.contains("\"state\":\"interrupted\""), "{json}");
    assert!(json.contains("\"outcome\":null"), "{json}");
    assert!(json.contains("\"foreign_events\":9"), "{json}");
    let _ = std::fs::remove_file(&state);
}

#[test]
fn caida_del_lector_interrumpe_y_reanudar_no_repiten_avisos() {
    // AC#3: primera pasada del lector falso emite solo hasta
    // StepFailed (seq 7) y sale con 0 — como si hubiera muerto a
    // mitad sin error propio. Debe dar interrupted (código 3), no
    // éxito. La reanudación relee todo el JSONL: los eventos ya
    // avisados no disparan un segundo aviso; solo llegan seq 8 y 9.
    let fake = fake_pipelinek_bin();
    let state = tmp_path("state-resume.json");
    let full = std::fs::read_to_string(fixture("pipelinek-fail.jsonl")).unwrap();
    let partial_path = tmp_path("partial.jsonl");
    let partial: String = full.lines().take(7).collect::<Vec<_>>().join("\n") + "\n";
    std::fs::write(&partial_path, &partial).unwrap();

    let args = [
        "pipelinek",
        "follow",
        "--run",
        RUN_FAIL,
        "--db",
        "/tmp/beg016-no-existe.db",
        "--pipelinek-bin",
        fake.to_str().unwrap(),
        "--state",
        state.to_str().unwrap(),
    ];
    let first = run_with_env(&args, &[("BEG016_FAKE_EVENTS_FILE", &partial_path)]);
    assert_eq!(first.status.code(), Some(3), "stderr: {}", stderr(&first));
    let first_out = stdout(&first);
    let first_notices: Vec<&str> = first_out
        .lines()
        .filter(|l| l.contains("\"notice\":\"pipelinek_event\""))
        .collect();
    assert_eq!(first_notices.len(), 7, "{first_out}");
    let first_expl = last_line(&first_out);
    assert!(
        first_expl.contains("\"state\":\"interrupted\""),
        "{first_expl}"
    );
    assert!(first_expl.contains("\"outcome\":null"), "{first_expl}");
    assert!(first_expl.contains("\"events_cursor\":7"), "{first_expl}");

    let second = run_with_env(
        &args,
        &[("BEG016_FAKE_EVENTS_FILE", &fixture("pipelinek-fail.jsonl"))],
    );
    assert_eq!(second.status.code(), Some(1), "stderr: {}", stderr(&second));
    let second_out = stdout(&second);
    let second_notices: Vec<&str> = second_out
        .lines()
        .filter(|l| l.contains("\"notice\":\"pipelinek_event\""))
        .collect();
    // Sin segundo aviso: solo los eventos posteriores al cursor.
    assert_eq!(second_notices.len(), 2, "{second_out}");
    assert!(
        second_notices.iter().all(|l| !l.contains("\"sequence\":7")),
        "seq 7 ya avisado no se repite: {second_out}"
    );
    assert!(
        second_notices
            .iter()
            .any(|l| l.contains("\"kind\":\"RunFinished\"")),
        "{second_out}"
    );
    let second_expl = last_line(&second_out);
    assert!(
        second_expl.contains("\"state\":\"finished\""),
        "{second_expl}"
    );
    assert!(
        second_expl.contains("\"outcome\":\"failure\""),
        "{second_expl}"
    );
    assert!(second_expl.contains("\"events_cursor\":9"), "{second_expl}");
    let _ = std::fs::remove_file(&state);
    let _ = std::fs::remove_file(&partial_path);
    let _ = std::fs::remove_file(&fake);
}

#[test]
fn extracto_bajo_demanda_con_cursores_independientes() {
    // AC#2: el extracto del paso fallido solo se entrega al pedirlo
    // (excerpt), depurado y acotado; su cursor (consola) avanza sin
    // tocar el de eventos, y una segunda petición no repite frames.
    let fake = fake_pipelinek_bin();
    let state = tmp_path("state-excerpt.json");
    let console_path = tmp_path("console.jsonl");
    // Frame real en forma, con ANSI dentro del texto para probar la
    // depuración («rojo» va envuelto en escape CSI).
    let console_line = concat!(
        "{\"type\":\"output\",\"channel\":\"stderr\",\"operation\":\"",
        "7c3d526b-a8ce-4e23-9032-eff96062fd00-s0-0\",\"ordinal\":0,",
        "\"from\":0,\"to\":26,\"text\":\"\\u001b[31mbeg016-failure-diagnostic\\u001b[0m\\n\"}\n"
    );
    std::fs::write(&console_path, console_line).unwrap();

    let args = [
        "pipelinek",
        "excerpt",
        "--run",
        RUN_FAIL,
        "--db",
        "/tmp/beg016-no-existe.db",
        "--control-dir",
        "/tmp/beg016-control",
        "--pipelinek-bin",
        fake.to_str().unwrap(),
        "--state",
        state.to_str().unwrap(),
    ];
    let envs: &[(&str, &Path)] = &[
        ("BEG016_FAKE_EVENTS_FILE", &fixture("pipelinek-fail.jsonl")),
        ("BEG016_FAKE_CONSOLE_FILE", &console_path),
    ];
    let first = run_with_env(&args, envs);
    assert_eq!(first.status.code(), Some(0), "stderr: {}", stderr(&first));
    let first_out = stdout(&first);
    assert!(
        first_out.contains("\"operation\":\"7c3d526b-a8ce-4e23-9032-eff96062fd00-s0-0\""),
        "{first_out}"
    );
    assert!(
        first_out.contains("beg016-failure-diagnostic"),
        "{first_out}"
    );
    assert!(!first_out.contains('\u{1b}'), "sin escapes: {first_out:?}");
    assert!(first_out.contains("\"outcome\":\"failure\""), "{first_out}");
    assert!(first_out.contains("\"frames_new\":1"), "{first_out}");
    assert!(
        first_out.contains("\"events_cursor_before\":9"),
        "{first_out}"
    );
    assert!(first_out.contains("\"events_cursor\":9"), "{first_out}");
    assert!(first_out.contains("\"console_cursor\":0"), "{first_out}");

    // Segunda petición con el mismo estado: cursor de consola ya
    // avanzado — cero frames nuevos, y el de eventos intacto.
    let second = run_with_env(&args, envs);
    assert_eq!(second.status.code(), Some(0), "stderr: {}", stderr(&second));
    let second_out = stdout(&second);
    assert!(second_out.contains("\"frames_new\":0"), "{second_out}");
    assert!(second_out.contains("\"lines\":[]"), "{second_out}");
    assert!(second_out.contains("\"console_cursor\":0"), "{second_out}");
    assert!(second_out.contains("\"events_cursor\":9"), "{second_out}");
    let _ = std::fs::remove_file(&state);
    let _ = std::fs::remove_file(&console_path);
    let _ = std::fs::remove_file(&fake);
}

#[test]
fn usos_invalidos_dan_codigo_2() {
    assert_eq!(run(&["pipelinek"]).status.code(), Some(2));
    assert_eq!(run(&["pipelinek", "explain"]).status.code(), Some(2));
    // Sin fuente de eventos.
    assert_eq!(
        run(&["pipelinek", "explain", "--run", RUN_OK])
            .status
            .code(),
        Some(2)
    );
    // Dos fuentes a la vez.
    assert_eq!(
        run(&[
            "pipelinek",
            "explain",
            "--run",
            RUN_OK,
            "--db",
            "/tmp/x.db",
            "--events-file",
            fixture("pipelinek-ok.jsonl").to_str().unwrap(),
        ])
        .status
        .code(),
        Some(2)
    );
    // excerpt sin --control-dir.
    assert_eq!(
        run(&[
            "pipelinek",
            "excerpt",
            "--run",
            RUN_FAIL,
            "--events-file",
            fixture("pipelinek-fail.jsonl").to_str().unwrap(),
        ])
        .status
        .code(),
        Some(2)
    );
    // runId con caracteres no admitidos.
    assert_eq!(
        run(&[
            "pipelinek",
            "explain",
            "--run",
            "../fuera",
            "--events-file",
            fixture("pipelinek-ok.jsonl").to_str().unwrap(),
        ])
        .status
        .code(),
        Some(2)
    );
}
