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

// ---------------------------------------------------------------------------
// BEG-051: paginación de consola. Doble local etiquetado que imita al
// productor real (medido con PipelineK 0.103.0): página por defecto
// de 1024 frames, `--frame-limit N`, `--after-ordinal N` exclusivo y
// token `out-frame-ord-v1:<último ordinal>` por stderr al llenarse
// la página. Sin `--frame-limit` explícito sirve la página por
// defecto: un lector de una sola pasada pierde todo lo demás.
// ---------------------------------------------------------------------------

fn fake_paginado_bin() -> PathBuf {
    let path = tmp_path("fake-paginado");
    let script = r#"#!/usr/bin/env python3
import json, os, sys
verb = sys.argv[1]
if verb == "events":
    sys.stdout.write(open(os.environ["BEG051_FAKE_EVENTS_FILE"]).read())
elif verb == "console":
    args = sys.argv[2:]
    limit = 1024
    after = None
    positional = []
    i = 0
    while i < len(args):
        a = args[i]
        if a == "--frame-limit":
            limit = int(args[i + 1]); i += 2
        elif a == "--after-ordinal":
            after = int(args[i + 1]); i += 2
        elif a in ("--control-dir", "--format"):
            i += 2
        elif a.startswith("--"):
            i += 1
        else:
            positional.append(a); i += 1
    op = positional[1] if len(positional) > 1 else ""
    raw = [l.rstrip("\n") for l in open(os.environ["BEG051_FAKE_CONSOLE_FILE"]) if l.strip()]
    def fop(l):
        try: return json.loads(l).get("operation", "")
        except Exception: return ""
    def ford(l):
        try: return int(json.loads(l).get("ordinal", 0))
        except Exception: return 0
    if os.environ.get("BEG051_FAKE_MIXED") != "1":
        raw = [l for l in raw if fop(l) == op]
    if os.environ.get("BEG051_FAKE_STUCK") != "1" and after is not None:
        raw = [l for l in raw if ford(l) > after]
    page = raw[:limit]
    if os.environ.get("BEG051_FAKE_DISCONNECT2") == "1" and after is not None:
        for l in page[:3]:
            print(l)
        print("desconexion simulada en segunda pagina", file=sys.stderr)
        sys.exit(3)
    for l in page:
        print(l)
    if page and len(page) == limit:
        print(f"out-frame-ord-v1:{ford(page[-1])}", file=sys.stderr)
else:
    print(f"fake: verbo no soportado: {verb}", file=sys.stderr)
    sys.exit(9)
"#;
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn run_env_str(args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(bin());
    cmd.args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}

/// Escribe frames de consola JSONL mínimos (textos sin comillas ni
/// barras: solo se escapa el salto de línea final).
fn console_frames_file(tag: &str, frames: &[(&str, u64, &str)]) -> PathBuf {
    let path = tmp_path(tag);
    let mut content = String::new();
    for (op, ordinal, text) in frames {
        content.push_str(&format!(
            "{{\"type\":\"output\",\"channel\":\"stdout\",\"operation\":\"{op}\",\"ordinal\":{ordinal},\"from\":0,\"to\":1,\"text\":\"{text}\\n\"}}\n"
        ));
    }
    std::fs::write(&path, content).unwrap();
    path
}

fn excerpt_args<'a>(state: &'a str, fake: &'a str, op: &'a str, extra: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec![
        "pipelinek",
        "excerpt",
        "--run",
        RUN_FAIL,
        "--db",
        "/tmp/beg016-no-existe.db",
        "--control-dir",
        "/tmp/beg016-control",
        "--pipelinek-bin",
        fake,
        "--state",
        state,
        "--op",
        op,
    ];
    args.extend_from_slice(extra);
    args
}

#[test]
fn extracto_dos_paginas_error_tras_el_millar() {
    // BEG-051 AC#1/2: 1101 frames (0..=1100); el error vive en el
    // ordinal 1025, en la segunda página. Debe leerse una sola vez
    // y el resultado seguir saliendo del RunFinished (failure).
    let op = format!("{RUN_FAIL}-s0-0");
    let frames: Vec<(String, u64, String)> = (0..=1100u64)
        .map(|n| {
            let text = if n == 1025 {
                "BEG051-ERROR-1025".to_string()
            } else {
                format!("linea-{n}")
            };
            (op.clone(), n, text)
        })
        .collect();
    let refs: Vec<(&str, u64, &str)> = frames
        .iter()
        .map(|(o, n, t)| (o.as_str(), *n, t.as_str()))
        .collect();
    let console_path = console_frames_file("console-dos-paginas.jsonl", &refs);
    let fake = fake_paginado_bin();
    let state = tmp_path("state-dos-paginas.json");
    let events = fixture("pipelinek-fail.jsonl");
    let out = run_env_str(
        &excerpt_args(
            state.to_str().unwrap(),
            fake.to_str().unwrap(),
            &op,
            &["--max-lines", "2000", "--max-bytes", "1048576"],
        ),
        &[
            ("BEG051_FAKE_EVENTS_FILE", events.to_str().unwrap()),
            ("BEG051_FAKE_CONSOLE_FILE", console_path.to_str().unwrap()),
        ],
    );
    let json = stdout(&out);
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    assert!(json.contains("\"frames_new\":1101"), "{json}");
    assert_eq!(
        json.matches("BEG051-ERROR-1025").count(),
        1,
        "el registro 1025 llega una sola vez: {json}"
    );
    assert!(json.contains("linea-1100"), "{json}");
    assert!(json.contains("\"outcome\":\"failure\""), "{json}");
    assert!(json.contains("\"console_cursor\":1100"), "{json}");
    assert!(json.contains("\"events_cursor\":9"), "{json}");
    let _ = std::fs::remove_file(&state);
    let _ = std::fs::remove_file(&console_path);
    let _ = std::fs::remove_file(&fake);
}

#[test]
fn extracto_pasos_en_orden_inverso_no_se_confunden() {
    // BEG-051 AC#1 (sin confundir pasos): se pide primero el paso
    // s0-1 y después el s0-0 con el mismo estado. Los ordinales de
    // cada operación son independientes: el segundo extracto no
    // puede quedar vacío por el cursor del primero.
    let op_a = format!("{RUN_FAIL}-s0-0");
    let op_b = format!("{RUN_FAIL}-s0-1");
    let mut owned: Vec<(String, u64, String)> = Vec::new();
    for n in 0..3u64 {
        owned.push((op_b.clone(), n, format!("paso-b-{n}")));
    }
    for n in 0..3u64 {
        owned.push((op_a.clone(), n, format!("paso-a-{n}")));
    }
    let refs: Vec<(&str, u64, &str)> = owned
        .iter()
        .map(|(o, n, t)| (o.as_str(), *n, t.as_str()))
        .collect();
    let console_path = console_frames_file("console-inverso.jsonl", &refs);
    let fake = fake_paginado_bin();
    let state = tmp_path("state-inverso.json");
    let events = fixture("pipelinek-fail.jsonl");
    let envs: &[(&str, &str)] = &[
        ("BEG051_FAKE_EVENTS_FILE", events.to_str().unwrap()),
        ("BEG051_FAKE_CONSOLE_FILE", console_path.to_str().unwrap()),
    ];

    let first = run_env_str(
        &excerpt_args(state.to_str().unwrap(), fake.to_str().unwrap(), &op_b, &[]),
        envs,
    );
    assert_eq!(first.status.code(), Some(0), "stderr: {}", stderr(&first));
    let first_out = stdout(&first);
    assert!(first_out.contains("\"frames_new\":3"), "{first_out}");
    assert!(first_out.contains("paso-b-2"), "{first_out}");
    assert!(!first_out.contains("paso-a-"), "{first_out}");

    let second = run_env_str(
        &excerpt_args(state.to_str().unwrap(), fake.to_str().unwrap(), &op_a, &[]),
        envs,
    );
    assert_eq!(second.status.code(), Some(0), "stderr: {}", stderr(&second));
    let second_out = stdout(&second);
    assert!(second_out.contains("\"frames_new\":3"), "{second_out}");
    assert!(second_out.contains("paso-a-2"), "{second_out}");
    assert!(!second_out.contains("paso-b-"), "{second_out}");
    assert!(second_out.contains("\"console_cursor\":2"), "{second_out}");

    // Repetir el paso A: su cursor ya avanzó, cero frames nuevos.
    let third = run_env_str(
        &excerpt_args(state.to_str().unwrap(), fake.to_str().unwrap(), &op_a, &[]),
        envs,
    );
    assert_eq!(third.status.code(), Some(0), "stderr: {}", stderr(&third));
    let third_out = stdout(&third);
    assert!(third_out.contains("\"frames_new\":0"), "{third_out}");
    let _ = std::fs::remove_file(&state);
    let _ = std::fs::remove_file(&console_path);
    let _ = std::fs::remove_file(&fake);
}

#[test]
fn extracto_mixto_aparta_frames_de_otra_operacion() {
    // BEG-051 AC#1 (identidades separadas aunque lleguen mezcladas
    // y en orden inverso): el doble mezcla frames de B antes que
    // de A. El extracto de A solo trae A; pedir B después no lo ha
    // perdido (sus frames no se aceptaron como de A).
    let op_a = format!("{RUN_FAIL}-s0-0");
    let op_b = format!("{RUN_FAIL}-s0-1");
    let owned: Vec<(String, u64, String)> = vec![
        (op_b.clone(), 0, "paso-b-0".into()),
        (op_b.clone(), 1, "paso-b-1".into()),
        (op_a.clone(), 0, "paso-a-0".into()),
        (op_a.clone(), 1, "paso-a-1".into()),
        (op_a.clone(), 2, "paso-a-2".into()),
    ];
    let refs: Vec<(&str, u64, &str)> = owned
        .iter()
        .map(|(o, n, t)| (o.as_str(), *n, t.as_str()))
        .collect();
    let console_path = console_frames_file("console-mixto.jsonl", &refs);
    let fake = fake_paginado_bin();
    let state = tmp_path("state-mixto.json");
    let events = fixture("pipelinek-fail.jsonl");
    let mixed = |op: &str| {
        run_env_str(
            &excerpt_args(state.to_str().unwrap(), fake.to_str().unwrap(), op, &[]),
            &[
                ("BEG051_FAKE_EVENTS_FILE", events.to_str().unwrap()),
                ("BEG051_FAKE_CONSOLE_FILE", console_path.to_str().unwrap()),
                ("BEG051_FAKE_MIXED", "1"),
            ],
        )
    };

    let a_out = mixed(&op_a);
    assert_eq!(a_out.status.code(), Some(0), "stderr: {}", stderr(&a_out));
    let a_json = stdout(&a_out);
    assert!(a_json.contains("\"frames_new\":3"), "{a_json}");
    assert!(a_json.contains("paso-a-"), "{a_json}");
    assert!(!a_json.contains("paso-b-"), "{a_json}");

    let b_out = mixed(&op_b);
    assert_eq!(b_out.status.code(), Some(0), "stderr: {}", stderr(&b_out));
    let b_json = stdout(&b_out);
    assert!(b_json.contains("\"frames_new\":2"), "{b_json}");
    assert!(b_json.contains("paso-b-1"), "{b_json}");
    assert!(!b_json.contains("paso-a-"), "{b_json}");
    let _ = std::fs::remove_file(&state);
    let _ = std::fs::remove_file(&console_path);
    let _ = std::fs::remove_file(&fake);
}

#[test]
fn extracto_pagina_sin_avance_declara_motivo() {
    // BEG-051 AC#2: un productor que reenvía siempre la primera
    // página (ignora --after-ordinal) no puede dejar al lector en
    // bucle mudo ni cortar en silencio: motivo explícito, código 1
    // y sin extracto fabricado.
    let op = format!("{RUN_FAIL}-s0-0");
    let owned: Vec<(String, u64, String)> = (0..=1100u64)
        .map(|n| (op.clone(), n, format!("linea-{n}")))
        .collect();
    let refs: Vec<(&str, u64, &str)> = owned
        .iter()
        .map(|(o, n, t)| (o.as_str(), *n, t.as_str()))
        .collect();
    let console_path = console_frames_file("console-sin-avance.jsonl", &refs);
    let fake = fake_paginado_bin();
    let state = tmp_path("state-sin-avance.json");
    let events = fixture("pipelinek-fail.jsonl");
    let out = run_env_str(
        &excerpt_args(state.to_str().unwrap(), fake.to_str().unwrap(), &op, &[]),
        &[
            ("BEG051_FAKE_EVENTS_FILE", events.to_str().unwrap()),
            ("BEG051_FAKE_CONSOLE_FILE", console_path.to_str().unwrap()),
            ("BEG051_FAKE_STUCK", "1"),
        ],
    );
    assert_eq!(out.status.code(), Some(1), "stderr: {}", stderr(&out));
    assert!(
        stderr(&out).contains("no avanzó"),
        "motivo explícito: {}",
        stderr(&out)
    );
    assert!(
        !stdout(&out).contains("\"lines\""),
        "sin extracto inventado: {}",
        stdout(&out)
    );
    let _ = std::fs::remove_file(&state);
    let _ = std::fs::remove_file(&console_path);
    let _ = std::fs::remove_file(&fake);
}

#[test]
fn extracto_desconexion_en_segunda_pagina_no_inventa() {
    // BEG-051 DoD (desconexión): la segunda página se corta. Debe
    // declararse la desconexión, sin extracto ni resultado
    // inventado, aunque la primera página llegó entera.
    let op = format!("{RUN_FAIL}-s0-0");
    let owned: Vec<(String, u64, String)> = (0..=1100u64)
        .map(|n| (op.clone(), n, format!("linea-{n}")))
        .collect();
    let refs: Vec<(&str, u64, &str)> = owned
        .iter()
        .map(|(o, n, t)| (o.as_str(), *n, t.as_str()))
        .collect();
    let console_path = console_frames_file("console-desconexion.jsonl", &refs);
    let fake = fake_paginado_bin();
    let state = tmp_path("state-desconexion.json");
    let events = fixture("pipelinek-fail.jsonl");
    let out = run_env_str(
        &excerpt_args(state.to_str().unwrap(), fake.to_str().unwrap(), &op, &[]),
        &[
            ("BEG051_FAKE_EVENTS_FILE", events.to_str().unwrap()),
            ("BEG051_FAKE_CONSOLE_FILE", console_path.to_str().unwrap()),
            ("BEG051_FAKE_DISCONNECT2", "1"),
        ],
    );
    assert_eq!(out.status.code(), Some(1), "stderr: {}", stderr(&out));
    let err = stderr(&out);
    assert!(err.contains("console"), "{err}");
    assert!(err.contains("no se entrega extracto"), "{err}");
    assert!(
        !stdout(&out).contains("\"lines\""),
        "sin extracto inventado: {}",
        stdout(&out)
    );
    let _ = std::fs::remove_file(&state);
    let _ = std::fs::remove_file(&console_path);
    let _ = std::fs::remove_file(&fake);
}

// ---------------------------------------------------------------------------
// BEG-076: reanudar sin perder mensajes. El cursor persistido solo
// cubre ordinales emitidos contiguos: un corte en la segunda
// página, el límite de 50 líneas o un fallo al escribir no pueden
// acreditar lo no entregado; la concatenación de extractos debe
// reproducir los ordinales de origen 0..=1100 sin huecos.
// ---------------------------------------------------------------------------

/// Extrae las cadenas del array `"lines":[...]` de un extracto
/// (los textos de prueba no contienen comillas ni barras).
fn excerpt_lines(json: &str) -> Vec<String> {
    let Some(start) = json.find("\"lines\":[") else {
        return Vec::new();
    };
    let rest = &json[start + "\"lines\":[".len()..];
    let mut out = Vec::new();
    let mut chars = rest.chars().peekable();
    loop {
        match chars.next() {
            Some('"') => {
                let mut s = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => {
                            if let Some(esc) = chars.next() {
                                s.push(esc);
                            }
                        }
                        other => s.push(other),
                    }
                }
                out.push(s);
            }
            Some(']') | None => break,
            _ => {}
        }
    }
    out
}

fn expected_1101() -> Vec<String> {
    (0..=1100u64)
        .map(|n| {
            if n == 1025 {
                "BEG051-ERROR-1025".to_string()
            } else {
                format!("linea-{n}")
            }
        })
        .collect()
}

fn console_1101(tag: &str, op: &str) -> PathBuf {
    let owned: Vec<(String, u64, String)> = (0..=1100u64)
        .map(|n| {
            let text = if n == 1025 {
                "BEG051-ERROR-1025".to_string()
            } else {
                format!("linea-{n}")
            };
            (op.to_string(), n, text)
        })
        .collect();
    let refs: Vec<(&str, u64, &str)> = owned
        .iter()
        .map(|(o, n, t)| (o.as_str(), *n, t.as_str()))
        .collect();
    console_frames_file(tag, &refs)
}

#[test]
fn extracto_truncado_continua_sin_perder_la_cola() {
    // BEG-076 AC#2: con 1.101 líneas y el límite por defecto (50)
    // el primer extracto emite 50 y acredita solo esas (cursor
    // 49); la continuación entrega el resto. La concatenación
    // reproduce los ordinales de origen sin huecos.
    let op = format!("{RUN_FAIL}-s0-0");
    let console_path = console_1101("console-beg076-truncado.jsonl", &op);
    let fake = fake_paginado_bin();
    let state = tmp_path("state-beg076-truncado.json");
    let events = fixture("pipelinek-fail.jsonl");
    let envs: &[(&str, &str)] = &[
        ("BEG051_FAKE_EVENTS_FILE", events.to_str().unwrap()),
        ("BEG051_FAKE_CONSOLE_FILE", console_path.to_str().unwrap()),
    ];
    let expected = expected_1101();

    let first = run_env_str(
        &excerpt_args(state.to_str().unwrap(), fake.to_str().unwrap(), &op, &[]),
        envs,
    );
    assert_eq!(first.status.code(), Some(0), "stderr: {}", stderr(&first));
    let first_json = stdout(&first);
    let first_lines = excerpt_lines(&first_json);
    assert_eq!(first_lines.len(), 50, "{first_json}");
    assert_eq!(&first_lines[..], &expected[..50]);
    assert!(first_json.contains("\"truncated\":true"), "{first_json}");
    assert!(
        first_json.contains("\"console_cursor\":49"),
        "solo lo emitido contiguo queda acreditado: {first_json}"
    );
    assert!(
        first_json.contains("\"console_emitted_from\":0"),
        "{first_json}"
    );
    assert!(
        first_json.contains("\"console_emitted_to\":49"),
        "{first_json}"
    );
    let saved = std::fs::read_to_string(&state).unwrap();
    assert!(saved.contains("\"cc_0_ord\":49"), "estado: {saved}");

    let second = run_env_str(
        &excerpt_args(
            state.to_str().unwrap(),
            fake.to_str().unwrap(),
            &op,
            &["--max-lines", "2000", "--max-bytes", "1048576"],
        ),
        envs,
    );
    assert_eq!(second.status.code(), Some(0), "stderr: {}", stderr(&second));
    let second_json = stdout(&second);
    let second_lines = excerpt_lines(&second_json);
    let mut concat = first_lines;
    concat.extend(second_lines);
    assert_eq!(concat, expected, "0..=1100 sin huecos ni repeticiones");
    assert_eq!(
        concat
            .iter()
            .filter(|l| l.as_str() == "BEG051-ERROR-1025")
            .count(),
        1
    );
    assert!(
        second_json.contains("\"console_cursor\":1100"),
        "{second_json}"
    );
    assert!(
        second_json.contains("\"uncertain_replay_from\":null"),
        "sin repetición incierta que declarar: {second_json}"
    );

    let third = run_env_str(
        &excerpt_args(
            state.to_str().unwrap(),
            fake.to_str().unwrap(),
            &op,
            &["--max-lines", "2000", "--max-bytes", "1048576"],
        ),
        envs,
    );
    assert_eq!(third.status.code(), Some(0), "stderr: {}", stderr(&third));
    assert!(
        stdout(&third).contains("\"lines\":[]"),
        "nada pendiente tras completar: {}",
        stdout(&third)
    );
    let _ = std::fs::remove_file(&state);
    let _ = std::fs::remove_file(&console_path);
    let _ = std::fs::remove_file(&fake);
}

#[test]
fn extracto_corte_en_segunda_pagina_reanuda_sin_huecos() {
    // BEG-076 AC#3: la segunda página se corta tras 3 frames. El
    // cursor persistido no puede acreditar esos ordinales (antes
    // guardaba 1026 sin entregar nada); el reinicio relee desde
    // el principio y la concatenación cubre 0..=1100.
    let op = format!("{RUN_FAIL}-s0-0");
    let console_path = console_1101("console-beg076-corte.jsonl", &op);
    let fake = fake_paginado_bin();
    let state = tmp_path("state-beg076-corte.json");
    let events = fixture("pipelinek-fail.jsonl");
    let ample = ["--max-lines", "2000", "--max-bytes", "1048576"];

    let cut = run_env_str(
        &excerpt_args(state.to_str().unwrap(), fake.to_str().unwrap(), &op, &ample),
        &[
            ("BEG051_FAKE_EVENTS_FILE", events.to_str().unwrap()),
            ("BEG051_FAKE_CONSOLE_FILE", console_path.to_str().unwrap()),
            ("BEG051_FAKE_DISCONNECT2", "1"),
        ],
    );
    assert_eq!(cut.status.code(), Some(1), "stderr: {}", stderr(&cut));
    assert!(
        stderr(&cut).contains("no se entrega extracto"),
        "motivo explícito: {}",
        stderr(&cut)
    );
    assert!(
        !stdout(&cut).contains("\"lines\""),
        "nada emitido en el corte: {}",
        stdout(&cut)
    );
    let saved = std::fs::read_to_string(&state).unwrap();
    assert!(
        !saved.contains("\"cc_0_ord\""),
        "el cursor no acredita lo cortado: {saved}"
    );

    let retry = run_env_str(
        &excerpt_args(state.to_str().unwrap(), fake.to_str().unwrap(), &op, &ample),
        &[
            ("BEG051_FAKE_EVENTS_FILE", events.to_str().unwrap()),
            ("BEG051_FAKE_CONSOLE_FILE", console_path.to_str().unwrap()),
        ],
    );
    assert_eq!(retry.status.code(), Some(0), "stderr: {}", stderr(&retry));
    let retry_json = stdout(&retry);
    let lines = excerpt_lines(&retry_json);
    assert_eq!(lines, expected_1101(), "0..=1100 sin huecos");
    assert!(
        retry_json.contains("\"console_cursor\":1100"),
        "{retry_json}"
    );
    assert!(
        retry_json.contains("\"console_cursor_before\":null"),
        "se reanuda desde el ordinal 0: {retry_json}"
    );
    let _ = std::fs::remove_file(&state);
    let _ = std::fs::remove_file(&console_path);
    let _ = std::fs::remove_file(&fake);
}

#[test]
fn extracto_fallo_al_escribir_no_avanza_e_identifica_la_repeticion() {
    // BEG-076 AC#1/3 + DoD (fallo al escribir): stdout a
    // /dev/full. La emisión falla, el cursor no avanza y el
    // rango queda en `pending`; la siguiente invocación emite
    // desde el mismo sitio y lo declara en
    // `uncertain_replay_*`, sin mezclarlo en silencio.
    let op = format!("{RUN_FAIL}-s0-0");
    let console_path = console_1101("console-beg076-full.jsonl", &op);
    let fake = fake_paginado_bin();
    let state = tmp_path("state-beg076-full.json");
    let events = fixture("pipelinek-fail.jsonl");
    let envs: &[(&str, &str)] = &[
        ("BEG051_FAKE_EVENTS_FILE", events.to_str().unwrap()),
        ("BEG051_FAKE_CONSOLE_FILE", console_path.to_str().unwrap()),
    ];

    let dev_full = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .expect("/dev/full disponible para simular el fallo de escritura");
    let mut cmd = Command::new(bin());
    cmd.args(excerpt_args(
        state.to_str().unwrap(),
        fake.to_str().unwrap(),
        &op,
        &[],
    ))
    .envs(envs.iter().map(|(k, v)| (*k, *v)))
    .stdout(dev_full)
    .stderr(std::process::Stdio::piped());
    let failed = cmd.status().unwrap();
    assert_eq!(failed.code(), Some(1), "la emisión fallida se declara");

    let saved = std::fs::read_to_string(&state).unwrap();
    assert!(
        !saved.contains("\"cc_0_ord\""),
        "el cursor no avanzó sin escritura confirmada: {saved}"
    );
    assert!(saved.contains("\"pending_from\":0"), "pending: {saved}");
    assert!(saved.contains("\"pending_to\":49"), "pending: {saved}");

    let retry = run_env_str(
        &excerpt_args(state.to_str().unwrap(), fake.to_str().unwrap(), &op, &[]),
        envs,
    );
    assert_eq!(retry.status.code(), Some(0), "stderr: {}", stderr(&retry));
    let retry_json = stdout(&retry);
    assert_eq!(excerpt_lines(&retry_json), expected_1101()[..50]);
    assert!(
        retry_json.contains("\"uncertain_replay_from\":0"),
        "la repetición queda identificada: {retry_json}"
    );
    assert!(
        retry_json.contains("\"uncertain_replay_to\":49"),
        "{retry_json}"
    );
    assert!(retry_json.contains("\"console_cursor\":49"), "{retry_json}");

    // Y la continuación cierra el recorrido completo sin huecos:
    // lo entregado por las invocaciones sanas es 0..=1100.
    let rest = run_env_str(
        &excerpt_args(
            state.to_str().unwrap(),
            fake.to_str().unwrap(),
            &op,
            &["--max-lines", "2000", "--max-bytes", "1048576"],
        ),
        envs,
    );
    assert_eq!(rest.status.code(), Some(0), "stderr: {}", stderr(&rest));
    let mut concat = excerpt_lines(&retry_json);
    concat.extend(excerpt_lines(&stdout(&rest)));
    assert_eq!(concat, expected_1101(), "0..=1100 sin huecos");
    let _ = std::fs::remove_file(&state);
    let _ = std::fs::remove_file(&console_path);
    let _ = std::fs::remove_file(&fake);
}
