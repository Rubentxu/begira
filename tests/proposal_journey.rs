//! Integración BEG-027: propuesta para el equipo desde hallazgos
//! guardados (BEG-025) generada por el binario real, sin socket
//! ni red (`begira finding draft|deliver` solo toca disco local).
//!
//! Contraejemplos ejecutados (AC/DoD): dos variantes de la misma
//! causa confirmada en dos vistas => una propuesta con ambas
//! procedencias; caso repetido (mismo hallazgo dos veces y
//! regeneración) => no duplica; otra versión => separada y pide
//! revisión; causa incierta => pide revisión sin fusionar;
//! referencia de código con revisión distinta => omitida y
//! declarada, jamás válida; centinela no autorizado ausente en
//! todos los formatos; sin permiso explícito => cero entrega.

use std::path::{Path, PathBuf};
use std::process::Command;

const SENTINEL: &str = "BEG027-SENTINEL-51aa-no-autorizado";
const AUTHORIZED_MARKER: &str = "BEG027-AUTORIZADO-77b2-si-entra";

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

fn cli(args: &[&str]) -> (bool, String) {
    let out = Command::new(bin()).args(args).output().unwrap();
    (
        out.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

/// Hallazgo persistido (forma `begira.finding/1` de BEG-025) con
/// criterio, hechos, hipótesis, reproducción y marcas
/// autorizados; la pantalla solo entra si se pasa `pantalla`.
fn finding_json(
    id: &str,
    build: &str,
    channel: &str,
    step_id: &str,
    created_at_ms: u64,
    pantalla: Option<&str>,
) -> String {
    let (authorized, pantalla_json, no_guardadas) = match pantalla {
        Some(text) => (
            "\"criterio\",\"hechos\",\"hipotesis\",\"reproduccion\",\"marcas\",\"pantalla\"",
            format!(
                "{{\"autorizado_por_la_persona\":true,\"lineas\":[\"{text}\"],\"truncada\":false}}"
            ),
            0,
        ),
        None => (
            "\"criterio\",\"hechos\",\"hipotesis\",\"reproduccion\",\"marcas\"",
            "null".to_string(),
            3,
        ),
    };
    format!(
        "{{\"schema\":\"begira.finding/1\",\"id\":\"{id}\",\"build\":\"{build}\",\"created_at_ms\":{created_at_ms},\"instance\":\"inst-test\",\"journey\":\"locate-project\",\"step_id\":\"{step_id}\",\"channel\":\"{channel}\",\"silent\":false,\"mark_ids\":[7],\"authorized_fragments\":[{authorized}],\"omitted_fragments\":[\"pantalla\"],\"pantalla_lineas_no_guardadas\":{no_guardadas},\"criterio\":\"la pantalla muestra la carpeta del proyecto\",\"hechos\":{{\"channel\":\"{channel}\",\"outcome\":\"failure\",\"attribution\":\"autonomous\",\"reason\":\"screen_contradicts_condition\",\"evidence_present\":[\"screen\"],\"evidence_satisfied\":false,\"hints_emitted_before\":0,\"hints_emitted\":0,\"actions_emitted\":0,\"blocked_help_requests\":0,\"minimum_evidence_met\":false}},\"hipotesis\":[\"condition_contradicted_unconfirmed\"],\"reproduccion\":[\"Iniciar el caso\",\"Recorrer los pasos hasta el paso\"],\"marcas\":[{{\"mark_id\":7,\"frozen_at_ms\":123456,\"fact_count\":3,\"dropped_facts\":0,\"complete\":true}}],\"pantalla\":{pantalla_json},\"informe_local\":true,\"publicado\":false,\"tareas_abiertas\":false}}"
    )
}

fn extract_proposal_id(body: &str) -> String {
    let marker = "\"id\":\"proposal-";
    let start = body.find(marker).expect("respuesta con id de propuesta") + marker.len();
    let rest = &body[start..];
    let end = rest.find('"').expect("cierre de id");
    format!("proposal-{}", &rest[..end])
}

fn count_proposals(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.starts_with("proposal-") && name.ends_with(".json")
        })
        .count()
}

#[test]
fn draft_merges_two_views_repeat_is_idempotent_and_delivery_needs_permission() {
    let base = std::env::temp_dir().join(format!("begira-proposal-probe-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let findings_dir = base.join("hallazgos");
    let proposals_dir = base.join("borradores");
    std::fs::create_dir_all(&findings_dir).unwrap();
    std::fs::write(
        findings_dir.join("finding-111-1-0.json"),
        finding_json("finding-111-1-0", "0.1.0", "teclado", "exportar", 100, None),
    )
    .unwrap();
    std::fs::write(
        findings_dir.join("finding-222-2-0.json"),
        finding_json("finding-222-2-0", "0.1.0", "raton", "exportar", 200, None),
    )
    .unwrap();
    std::fs::write(
        findings_dir.join("finding-333-3-0.json"),
        finding_json("finding-333-3-0", "0.2.0", "teclado", "exportar", 300, None),
    )
    .unwrap();
    std::fs::write(
        findings_dir.join("finding-444-4-0.json"),
        finding_json(
            "finding-444-4-0",
            "0.1.0",
            "teclado",
            "exportar",
            400,
            Some(AUTHORIZED_MARKER),
        ),
    )
    .unwrap();
    let fd = findings_dir.to_string_lossy().into_owned();
    let pd = proposals_dir.to_string_lossy().into_owned();
    let cause = "regla:inspector:btn|componente:exportar-png|variante:";

    // Dos variantes, misma causa confirmada, misma build => una
    // propuesta con ambas procedencias y ambos canales.
    let (ok, text) = cli(&[
        "finding", "draft", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        "finding-111-1-0", "--id", "finding-222-2-0", "--cause-key", cause,
    ]);
    assert!(ok, "draft dos vistas: {text}");
    assert!(text.contains("\"requiere_revision\":false"), "{text}");
    assert!(text.contains("\"canales\":[\"teclado\",\"raton\"]"), "{text}");
    assert!(text.contains("finding-111-1-0") && text.contains("finding-222-2-0"), "{text}");
    assert!(text.contains("\"comportamiento_esperado\":\"la pantalla muestra"), "{text}");
    assert!(text.contains("\"prueba_regresion\":{"), "{text}");
    assert!(text.contains("lab/026-regresion/run_regression.py"), "{text}");
    assert!(text.contains("\"publicado\":false"), "{text}");
    assert!(!text.contains(SENTINEL), "centinela ausente: {text}");
    assert!(!text.contains(AUTHORIZED_MARKER), "la pantalla ajena no entra: {text}");
    let proposal_id = extract_proposal_id(&text);
    assert_eq!(count_proposals(&proposals_dir), 1, "un borrador persistido");

    // Caso repetido: mismo hallazgo dos veces en la invocación y
    // regeneración completa => misma identidad, sin duplicar.
    let (ok, text2) = cli(&[
        "finding", "draft", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        "finding-111-1-0", "--id", "finding-111-1-0", "--id", "finding-222-2-0",
        "--cause-key", cause,
    ]);
    assert!(ok, "draft repetido: {text2}");
    assert_eq!(extract_proposal_id(&text2), proposal_id, "misma identidad al regenerar");
    assert_eq!(count_proposals(&proposals_dir), 1, "sin duplicar en el almacén");

    // Otra versión de la misma causa => separadas, pide revisión.
    let (ok, text3) = cli(&[
        "finding", "draft", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        "finding-111-1-0", "--id", "finding-333-3-0", "--cause-key", cause,
    ]);
    assert!(ok, "draft otra versión: {text3}");
    assert!(text3.starts_with('['), "array de borradores: {text3}");
    assert_eq!(
        text3.matches("otra_version_de_la_misma_causa_sin_fusionar").count(),
        2,
        "ambas separadas piden revisión: {text3}"
    );
    assert!(text3.contains("\"requiere_revision\":true"), "{text3}");

    // Causa incierta (sin --cause-key): no fusiona, pide revisión,
    // en JSON y en Markdown, sin el centinela en ningún formato.
    let (ok, text4) = cli(&[
        "finding", "draft", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        "finding-111-1-0", "--id", "finding-222-2-0",
    ]);
    assert!(ok, "draft incierta: {text4}");
    assert_eq!(
        text4.matches("causa_incierta_sin_confirmar").count(),
        2,
        "dos borradores inciertos separados: {text4}"
    );
    assert!(!text4.contains(SENTINEL), "{text4}");
    let (ok, md) = cli(&[
        "finding", "draft", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        "finding-111-1-0", "--format", "md",
    ]);
    assert!(ok, "draft md: {md}");
    assert!(md.contains("## Prueba de regresión propuesta"), "{md}");
    assert!(md.contains("Pide revisión"), "{md}");
    assert!(!md.contains(SENTINEL), "centinela ausente en markdown: {md}");

    // Referencia de código: solo la de revisión coincidente se
    // muestra; la otra queda omitida y declarada.
    let (ok, text5) = cli(&[
        "finding", "draft", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        "finding-111-1-0", "--cause-key", cause, "--code-ref", "src/exportar.rs@abc123",
        "--code-ref", "src/otra.rs@vieja99", "--revision", "abc123",
    ]);
    assert!(ok, "draft refs: {text5}");
    assert!(
        text5.contains("\"ruta\":\"src/exportar.rs\",\"revision\":\"abc123\",\"revision_coincidente\":true"),
        "coincidente mostrada: {text5}"
    );
    assert!(
        text5.contains("\"ruta\":\"src/otra.rs\",\"revision_observada\":\"vieja99\""),
        "distinta solo como omitida: {text5}"
    );
    assert!(text5.contains("\"mostrada_como_valida\":false"), "{text5}");

    // Pantalla autorizada en su hallazgo: entra marcada; la no
    // autorizada de los demás casos jamás aparece.
    let (ok, text6) = cli(&[
        "finding", "draft", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        "finding-444-4-0", "--cause-key", cause,
    ]);
    assert!(ok, "draft autorizado: {text6}");
    assert!(text6.contains(AUTHORIZED_MARKER), "{text6}");
    assert!(text6.contains("\"autorizado_por_la_persona\":true"), "{text6}");

    // Entrega sin permiso explícito: falla, declara el motivo y
    // no cambia el almacén. Con permiso: paquete ux-research por
    // stdout, sin publicar ni abrir tareas.
    let before = count_proposals(&proposals_dir);
    let (ok, denied) = cli(&[
        "finding", "deliver", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        &proposal_id, "--destino", "ux-research",
    ]);
    assert!(!ok, "sin permiso no entrega: {denied}");
    assert!(denied.contains("permiso_explicito_requerido"), "{denied}");
    assert_eq!(count_proposals(&proposals_dir), before, "sin permiso no escribe");
    let (ok, handed) = cli(&[
        "finding", "deliver", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        &proposal_id, "--destino", "ux-research", "--permiso-explicito",
    ]);
    assert!(ok, "con permiso entrega: {handed}");
    assert!(handed.contains("\"destino\":\"ux-research\""), "{handed}");
    assert!(handed.contains("\"publicado\":false"), "{handed}");
    assert!(handed.contains("\"tareas_abiertas\":false"), "{handed}");
    assert!(handed.contains(&format!("\"propuesta_id\":\"{proposal_id}\"")), "{handed}");
    assert!(!handed.contains(SENTINEL), "{handed}");

    let _ = std::fs::remove_dir_all(&base);
}

/// Hallazgo BEG-059: como [`finding_json`] pero con reproducción
/// propia por hallazgo y `app_version` declarada (BEG-053), para
/// distinguir en el borrador persistido qué reproducción aportó
/// cada invocación.
fn finding_json_repro(
    id: &str,
    build: &str,
    channel: &str,
    step_id: &str,
    created_at_ms: u64,
    repro_first: &str,
) -> String {
    format!(
        "{{\"schema\":\"begira.finding/1\",\"id\":\"{id}\",\"build\":\"{build}\",\"app_version\":\"app-ensayo-1.0\",\"created_at_ms\":{created_at_ms},\"instance\":\"inst-test\",\"journey\":\"locate-project\",\"step_id\":\"{step_id}\",\"channel\":\"{channel}\",\"silent\":false,\"mark_ids\":[7],\"authorized_fragments\":[\"criterio\",\"hechos\",\"hipotesis\",\"reproduccion\",\"marcas\"],\"omitted_fragments\":[\"pantalla\"],\"pantalla_lineas_no_guardadas\":3,\"criterio\":\"la pantalla muestra la carpeta del proyecto\",\"hechos\":{{\"channel\":\"{channel}\",\"outcome\":\"failure\",\"attribution\":\"autonomous\",\"reason\":\"screen_contradicts_condition\",\"evidence_present\":[\"screen\"],\"evidence_satisfied\":false,\"hints_emitted_before\":0,\"hints_emitted\":0,\"actions_emitted\":0,\"blocked_help_requests\":0,\"minimum_evidence_met\":false}},\"hipotesis\":[\"condition_contradicted_unconfirmed\"],\"reproduccion\":[\"{repro_first}\",\"Recorrer los pasos hasta el paso\"],\"marcas\":[{{\"mark_id\":7,\"frozen_at_ms\":123456,\"fact_count\":3,\"dropped_facts\":0,\"complete\":true}}],\"pantalla\":null,\"informe_local\":true,\"publicado\":false,\"tareas_abiertas\":false}}"
    )
}

fn read_single_proposal(dir: &Path) -> String {
    let mut path: Option<PathBuf> = None;
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("proposal-") && name.ends_with(".json") {
            assert!(path.is_none(), "se esperaba un único borrador en {dir:?}");
            path = Some(entry.path());
        }
    }
    let path = path.expect("un borrador persistido");
    std::fs::read_to_string(path).unwrap()
}

// BEG-059: invocaciones sucesivas del binario real —A (teclado),
// A+B (teclado+terminal), B (terminal)— sobre la misma causa y
// versión confirmadas conservan UN solo borrador con ambas
// reproducciones y la prueba de cada canal, sin publicar. Un
// cambio de versión posterior va aparte y pide revisión en ambos
// borradores persistidos; una referencia omitida en la última
// invocación queda fuera del contenido válido.
#[test]
fn successive_cli_drafts_keep_one_proposal_with_per_channel_tests() {
    let base = std::env::temp_dir().join(format!("begira-proposal-beg059-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let findings_dir = base.join("hallazgos");
    let proposals_dir = base.join("borradores");
    std::fs::create_dir_all(&findings_dir).unwrap();
    std::fs::write(
        findings_dir.join("finding-111-1-0.json"),
        finding_json_repro(
            "finding-111-1-0",
            "0.1.0",
            "teclado",
            "exportar",
            100,
            "pasos-A-teclado",
        ),
    )
    .unwrap();
    std::fs::write(
        findings_dir.join("finding-222-2-0.json"),
        finding_json_repro(
            "finding-222-2-0",
            "0.1.0",
            "terminal",
            "exportar",
            200,
            "pasos-B-terminal",
        ),
    )
    .unwrap();
    std::fs::write(
        findings_dir.join("finding-333-3-0.json"),
        finding_json_repro(
            "finding-333-3-0",
            "0.2.0",
            "teclado",
            "exportar",
            300,
            "pasos-C-otra-version",
        ),
    )
    .unwrap();
    let fd = findings_dir.to_string_lossy().into_owned();
    let pd = proposals_dir.to_string_lossy().into_owned();
    let cause = "regla:inspector:btn|componente:exportar-png|variante:";

    let (ok, t1) = cli(&[
        "finding", "draft", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        "finding-111-1-0", "--cause-key", cause,
    ]);
    assert!(ok, "invocación A: {t1}");
    assert_eq!(count_proposals(&proposals_dir), 1, "tras A: un borrador");

    let (ok, t2) = cli(&[
        "finding", "draft", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        "finding-111-1-0", "--id", "finding-222-2-0", "--cause-key", cause,
    ]);
    assert!(ok, "invocación A+B: {t2}");
    assert_eq!(
        count_proposals(&proposals_dir),
        1,
        "tras A+B: sigue un solo borrador, sin fragmentar"
    );

    let (ok, t3) = cli(&[
        "finding", "draft", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        "finding-222-2-0", "--cause-key", cause,
    ]);
    assert!(ok, "invocación B: {t3}");
    assert_eq!(count_proposals(&proposals_dir), 1, "tras B: un solo borrador");

    let persisted = read_single_proposal(&proposals_dir);
    for needle in [
        "finding-111-1-0",
        "finding-222-2-0",
        "pasos-A-teclado",
        "pasos-B-terminal",
        "\"canal\":\"teclado\"",
        "\"canal\":\"terminal\"",
        "\"publicado\":false",
        "\"tareas_abiertas\":false",
    ] {
        assert!(persisted.contains(needle), "falta {needle}: {persisted}");
    }

    // Referencia omitida en la última invocación: queda fuera del
    // contenido válido y consta solo como omitida.
    let (ok, t4) = cli(&[
        "finding", "draft", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        "finding-111-1-0", "--id", "finding-222-2-0", "--cause-key", cause,
        "--code-ref", "src/exportar.rs@vieja99", "--revision", "abc123",
    ]);
    assert!(ok, "invocación con referencia omitida: {t4}");
    assert_eq!(count_proposals(&proposals_dir), 1);
    let persisted = read_single_proposal(&proposals_dir);
    assert!(
        !persisted.contains("\"revision_coincidente\":true"),
        "ninguna referencia válida arrastrada: {persisted}"
    );
    assert!(
        persisted.contains("\"ruta\":\"src/exportar.rs\",\"revision_observada\":\"vieja99\""),
        "omitida declarada: {persisted}"
    );

    // Cambio de versión: borrador aparte; ambos persistidos piden
    // revisión por otra versión de la misma causa.
    let (ok, t5) = cli(&[
        "finding", "draft", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        "finding-333-3-0", "--cause-key", cause,
    ]);
    assert!(ok, "invocación otra versión: {t5}");
    assert_eq!(count_proposals(&proposals_dir), 2, "otra versión: segundo borrador");
    let mut saw_new_version = false;
    let mut saw_old_version = false;
    for entry in std::fs::read_dir(&proposals_dir).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        if !(name.starts_with("proposal-") && name.ends_with(".json")) {
            continue;
        }
        let text = std::fs::read_to_string(entry.path()).unwrap();
        assert!(
            text.contains("otra_version_de_la_misma_causa_sin_fusionar"),
            "ambos piden revisión: {text}"
        );
        assert!(text.contains("\"requiere_revision\":true"), "{text}");
        if text.contains("finding-333-3-0") {
            saw_new_version = true;
        }
        if text.contains("finding-111-1-0") {
            saw_old_version = true;
        }
    }
    assert!(saw_new_version && saw_old_version, "ambas versiones persistidas");

    let _ = std::fs::remove_dir_all(&base);
}
