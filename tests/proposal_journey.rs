//! Integración BEG-027: propuesta para el equipo desde hallazgos
//! guardados (BEG-025) generada por el binario real, sin socket
//! ni red (`begira finding draft|deliver` solo toca disco local).
//!
//! Contraejemplos ejecutados (AC/DoD): dos variantes de la misma
//! causa confirmada en dos vistas => una propuesta con ambas
//! procedencias; caso repetido (mismo hallazgo dos veces y
//! regeneración) => no duplica; otra versión => separada y pide
//! revisión; causa incierta => pide revisión sin fusionar;
//! referencia de código con revisión distinta => descartada con
//! recuento y motivo, sin ruta ni revisión en ningún formato,
//! jamás válida; centinela no autorizado ausente en todos los
//! formatos; sin permiso explícito o con digest aprobado
//! distinto del de la selección final persistida => cero
//! entrega. BEG-079: tras A, A+B y B el stdout (JSON y Markdown)
//! es exactamente el objeto persistido, y el paquete entregado
//! es ese mismo objeto, cotejable por su digest.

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

/// Ejes actor/medio/gesto coherentes con el `channel` dado,
/// con la regla única de BEG-088 (`ObservedGesture::
/// from_channel_str`): desde BEG-108 un artefacto sin estos
/// ejes se declara de procedencia invalida al reproducir (AC2)
/// en vez de completarse por deducción en el borrador.
fn ejes_para_canal(channel: &str) -> (&'static str, &'static str, &'static str) {
    match channel {
        "teclado" | "keyboard" => ("operator", "web", "\"teclado\""),
        "raton" | "mouse" => ("operator", "web", "\"raton\""),
        "agente" => ("agent", "web", "\"agente\""),
        "lector" | "reader" | "screen_reader" | "screen-reader" => {
            ("operator", "web", "\"lector\"")
        }
        "agent" => ("agent", "terminal", "\"agente\""),
        "uncertain" => ("uncertain", "terminal", "null"),
        _ => ("operator", "terminal", "\"teclado\""),
    }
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
    let (actor, medio, gesto) = ejes_para_canal(channel);
    format!(
        "{{\"schema\":\"begira.finding/1\",\"id\":\"{id}\",\"build\":\"{build}\",\"created_at_ms\":{created_at_ms},\"instance\":\"inst-test\",\"journey\":\"locate-project\",\"step_id\":\"{step_id}\",\"channel\":\"{channel}\",\"actor\":\"{actor}\",\"medio\":\"{medio}\",\"gesto\":{gesto},\"silent\":false,\"mark_ids\":[7],\"authorized_fragments\":[{authorized}],\"omitted_fragments\":[\"pantalla\"],\"pantalla_lineas_no_guardadas\":{no_guardadas},\"criterio\":\"la pantalla muestra la carpeta del proyecto\",\"hechos\":{{\"channel\":\"{channel}\",\"outcome\":\"failure\",\"attribution\":\"autonomous\",\"reason\":\"screen_contradicts_condition\",\"evidence_present\":[\"screen\"],\"evidence_satisfied\":false,\"hints_emitted_before\":0,\"hints_emitted\":0,\"actions_emitted\":0,\"blocked_help_requests\":0,\"minimum_evidence_met\":false}},\"hipotesis\":[\"condition_contradicted_unconfirmed\"],\"reproduccion\":[\"Iniciar el caso\",\"Recorrer los pasos hasta el paso\"],\"marcas\":[{{\"mark_id\":7,\"frozen_at_ms\":123456,\"fact_count\":3,\"dropped_facts\":0,\"complete\":true}}],\"pantalla\":{pantalla_json},\"informe_local\":true,\"publicado\":false,\"tareas_abiertas\":false}}"
    )
}

fn extract_proposal_id(body: &str) -> String {
    let marker = "\"id\":\"proposal-";
    let start = body.find(marker).expect("respuesta con id de propuesta") + marker.len();
    let rest = &body[start..];
    let end = rest.find('"').expect("cierre de id");
    format!("proposal-{}", &rest[..end])
}

fn extract_digest(body: &str) -> String {
    let marker = "\"digest\":\"";
    let start = body.find(marker).expect("respuesta con digest") + marker.len();
    let rest = &body[start..];
    let end = rest.find('"').expect("cierre de digest");
    rest[..end].to_string()
}

fn read_proposal(dir: &Path, id: &str) -> String {
    std::fs::read_to_string(dir.join(format!("{id}.json"))).unwrap()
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
    // BEG-079 (AC#1): el stdout es exactamente el persistido.
    assert_eq!(
        text.trim(),
        read_proposal(&proposals_dir, &proposal_id).trim(),
        "stdout json = objeto persistido"
    );
    let digest_inicial = extract_digest(&text);
    assert!(!digest_inicial.is_empty(), "el borrador trae digest de la selección final");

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
    // BEG-079 (AC#3): la distinta revive solo como recuento y
    // motivo; ni su ruta ni su revisión aparecen en el stdout,
    // que es el objeto persistido.
    assert!(!text5.contains("src/otra.rs"), "ruta descartada fuera de json: {text5}");
    assert!(!text5.contains("vieja99"), "revisión descartada fuera de json: {text5}");
    assert!(
        text5.contains("\"referencias_codigo_omitidas_total\":1"),
        "recuento de descartada: {text5}"
    );
    assert!(
        text5.contains("\"motivo\":\"revision_no_coincide\""),
        "motivo de descartada: {text5}"
    );
    assert!(text5.contains("\"mostrada_como_valida\":false"), "{text5}");
    assert_eq!(
        text5.trim(),
        read_proposal(&proposals_dir, &proposal_id).trim(),
        "stdout con descartada = objeto persistido, sin ruta ni revisión"
    );

    // Pantalla autorizada en su hallazgo: entra marcada; la no
    // autorizada de los demás casos jamás aparece.
    let (ok, text6) = cli(&[
        "finding", "draft", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        "finding-444-4-0", "--cause-key", cause,
    ]);
    assert!(ok, "draft autorizado: {text6}");
    assert!(text6.contains(AUTHORIZED_MARKER), "{text6}");
    assert!(text6.contains("\"autorizado_por_la_persona\":true"), "{text6}");

    // BEG-079 (AC#1/#2): el stdout de text6 es el persistido
    // (incluye el hallazgo 444 que esa invocación sí traía y los
    // anteriores que fusionó), y su digest es el vigente. El
    // digest inicial quedó atrás en cuanto hubo más fusiones:
    // ya no es el aprobado para este contenido.
    assert_eq!(
        text6.trim(),
        read_proposal(&proposals_dir, &proposal_id).trim(),
        "stdout final = objeto persistido"
    );
    let persisted_final = read_proposal(&proposals_dir, &proposal_id);
    let digest_final = extract_digest(&persisted_final);
    assert_ne!(
        digest_final, digest_inicial,
        "la selección cambió desde el primer borrador: digest nuevo"
    );

    // Entrega sin permiso explícito (aun con digest): falla,
    // declara el motivo y no cambia el almacén. Con permiso
    // pero sin digest, o con el digest inicial ya superado:
    // revisión nueva, cero entrega. Solo permiso + digest
    // vigente: paquete ux-research por stdout —exactamente el
    // objeto persistido— sin publicar ni abrir tareas.
    let before = count_proposals(&proposals_dir);
    let (ok, denied) = cli(&[
        "finding", "deliver", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        &proposal_id, "--destino", "ux-research", "--digest", &digest_final,
    ]);
    assert!(!ok, "sin permiso no entrega: {denied}");
    assert!(denied.contains("permiso_explicito_requerido"), "{denied}");
    let (ok, sin_digest) = cli(&[
        "finding", "deliver", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        &proposal_id, "--destino", "ux-research", "--permiso-explicito",
    ]);
    assert!(!ok, "sin digest aprobado no entrega: {sin_digest}");
    assert!(sin_digest.contains("falta --digest"), "{sin_digest}");
    let (ok, stale) = cli(&[
        "finding", "deliver", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        &proposal_id, "--destino", "ux-research", "--permiso-explicito", "--digest",
        &digest_inicial,
    ]);
    assert!(!ok, "con digest superado no entrega: {stale}");
    assert!(
        stale.contains("digest_no_coincide_requiere_revision_nueva"),
        "digest superado pide revisión nueva: {stale}"
    );
    assert_eq!(count_proposals(&proposals_dir), before, "sin entrega no escribe");
    assert_eq!(
        read_proposal(&proposals_dir, &proposal_id).trim(),
        persisted_final.trim(),
        "los intentos sin entrega no alteran lo persistido"
    );
    let (ok, handed) = cli(&[
        "finding", "deliver", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        &proposal_id, "--destino", "ux-research", "--permiso-explicito", "--digest",
        &digest_final,
    ]);
    assert!(ok, "con permiso y digest vigente entrega: {handed}");
    assert!(handed.contains("\"destino\":\"ux-research\""), "{handed}");
    assert!(handed.contains("\"publicado\":false"), "{handed}");
    assert!(handed.contains("\"tareas_abiertas\":false"), "{handed}");
    assert!(handed.contains(&format!("\"propuesta_id\":\"{proposal_id}\"")), "{handed}");
    assert!(
        handed.contains(&format!("\"borrador_digest\":\"{digest_final}\"")),
        "el paquete declara el digest aprobado: {handed}"
    );
    assert!(
        handed.contains(&format!("\"digest\":\"{digest_final}\"")),
        "el borrador del paquete trae el mismo digest: {handed}"
    );
    assert!(
        handed.contains(persisted_final.trim()),
        "el paquete embebe exactamente el objeto persistido: {handed}"
    );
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
    let (actor, medio, gesto) = ejes_para_canal(channel);
    format!(
        "{{\"schema\":\"begira.finding/1\",\"id\":\"{id}\",\"build\":\"{build}\",\"app_version\":\"app-ensayo-1.0\",\"created_at_ms\":{created_at_ms},\"instance\":\"inst-test\",\"journey\":\"locate-project\",\"step_id\":\"{step_id}\",\"channel\":\"{channel}\",\"actor\":\"{actor}\",\"medio\":\"{medio}\",\"gesto\":{gesto},\"silent\":false,\"mark_ids\":[7],\"authorized_fragments\":[\"criterio\",\"hechos\",\"hipotesis\",\"reproduccion\",\"marcas\"],\"omitted_fragments\":[\"pantalla\"],\"pantalla_lineas_no_guardadas\":3,\"criterio\":\"la pantalla muestra la carpeta del proyecto\",\"hechos\":{{\"channel\":\"{channel}\",\"outcome\":\"failure\",\"attribution\":\"autonomous\",\"reason\":\"screen_contradicts_condition\",\"evidence_present\":[\"screen\"],\"evidence_satisfied\":false,\"hints_emitted_before\":0,\"hints_emitted\":0,\"actions_emitted\":0,\"blocked_help_requests\":0,\"minimum_evidence_met\":false}},\"hipotesis\":[\"condition_contradicted_unconfirmed\"],\"reproduccion\":[\"{repro_first}\",\"Recorrer los pasos hasta el paso\"],\"marcas\":[{{\"mark_id\":7,\"frozen_at_ms\":123456,\"fact_count\":3,\"dropped_facts\":0,\"complete\":true}}],\"pantalla\":null,\"informe_local\":true,\"publicado\":false,\"tareas_abiertas\":false}}"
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

// BEG-059 + BEG-079: invocaciones sucesivas del binario real
// —A (teclado), A+B (teclado+terminal), B (terminal)— sobre la
// misma causa y versión confirmadas conservan UN solo borrador
// con ambas reproducciones y la prueba de cada canal, sin
// publicar. Cada stdout (JSON y Markdown) es exactamente ese
// objeto persistido —tras B no vuelve a «solo B»—, su digest
// condiciona la entrega, y una referencia descartada en la
// última invocación queda fuera del contenido válido aportando
// solo recuento y motivo. Un cambio de versión posterior va
// aparte y pide revisión en ambos borradores persistidos.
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
    assert_eq!(
        t1.trim(),
        read_single_proposal(&proposals_dir).trim(),
        "tras A: stdout json = persistido"
    );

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
    assert_eq!(
        t2.trim(),
        read_single_proposal(&proposals_dir).trim(),
        "tras A+B: stdout json = persistido"
    );

    let (ok, t3) = cli(&[
        "finding", "draft", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        "finding-222-2-0", "--cause-key", cause,
    ]);
    assert!(ok, "invocación B: {t3}");
    assert_eq!(count_proposals(&proposals_dir), 1, "tras B: un solo borrador");

    let persisted = read_single_proposal(&proposals_dir);
    // BEG-079 (AC#1): tras B, el stdout json final representa el
    // objeto persistido A+B —no el entrante «solo B»— byte a byte.
    assert_eq!(
        t3.trim(),
        persisted.trim(),
        "tras B: stdout json final = persistido A+B, no solo B"
    );
    assert!(
        t3.contains("finding-111-1-0") && t3.contains("pasos-A-teclado"),
        "tras B: el stdout conserva A que esta invocación no traía: {t3}"
    );
    let digest_tras_b = extract_digest(&t3);
    let propuesta_id = extract_proposal_id(&t3);
    // Y en Markdown: la misma invocación B en md imprime el
    // persistido completo, con el mismo digest.
    let (ok, md_b) = cli(&[
        "finding", "draft", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        "finding-222-2-0", "--cause-key", cause, "--format", "md",
    ]);
    assert!(ok, "invocación B en md: {md_b}");
    assert_eq!(
        read_single_proposal(&proposals_dir).trim(),
        persisted.trim(),
        "la invocación md idempotente no altera lo persistido"
    );
    for needle in [
        "finding-111-1-0",
        "finding-222-2-0",
        "pasos-A-teclado",
        "pasos-B-terminal",
    ] {
        assert!(md_b.contains(needle), "falta {needle} en markdown tras B: {md_b}");
    }
    assert!(
        md_b.contains(&format!("Digest (selección final): {digest_tras_b}")),
        "mismo digest en markdown tras B: {md_b}"
    );
    // El paquete local definitivo, cotejado sin emitir fuera:
    // con el digest de esta selección, embebe exactamente el
    // persistido y su Markdown es el impreso arriba.
    let (ok, handed_b) = cli(&[
        "finding", "deliver", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        &propuesta_id, "--destino", "ux-research", "--permiso-explicito", "--digest",
        &digest_tras_b,
    ]);
    assert!(ok, "paquete tras B con su digest: {handed_b}");
    assert!(
        handed_b.contains(persisted.trim()),
        "el paquete tras B embebe el persistido A+B: {handed_b}"
    );
    assert!(
        handed_b.contains(&format!("Digest (selección final): {digest_tras_b}")),
        "el markdown del paquete es el impreso, con el mismo digest: {handed_b}"
    );
    assert!(
        handed_b.contains(&format!("\"borrador_digest\":\"{digest_tras_b}\"")),
        "el paquete declara el digest aprobado: {handed_b}"
    );
    for needle in [
        "finding-111-1-0",
        "finding-222-2-0",
        "pasos-A-teclado",
        "pasos-B-terminal",
        "\"canal\":\"teclado\"",
        "\"medio\":\"terminal\"",
        "\"gesto\":\"teclado\"",
        "\"publicado\":false",
        "\"tareas_abiertas\":false",
    ] {
        assert!(persisted.contains(needle), "falta {needle}: {persisted}");
    }

    // Referencia descartada en la última invocación: queda
    // fuera del contenido válido y consta solo por recuento y
    // motivo —sin ruta ni revisión en stdout, persistido ni
    // paquete (BEG-079, AC#3)—. La selección cambió (ahora hay
    // una descartada): el digest anterior ya no entrega.
    let (ok, t4) = cli(&[
        "finding", "draft", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        "finding-111-1-0", "--id", "finding-222-2-0", "--cause-key", cause,
        "--code-ref", "src/exportar.rs@vieja99", "--revision", "abc123",
    ]);
    assert!(ok, "invocación con referencia omitida: {t4}");
    assert_eq!(count_proposals(&proposals_dir), 1);
    let persisted = read_single_proposal(&proposals_dir);
    assert_eq!(t4.trim(), persisted.trim(), "tras descartar: stdout = persistido");
    assert!(
        !persisted.contains("\"revision_coincidente\":true"),
        "ninguna referencia válida arrastrada: {persisted}"
    );
    assert!(
        persisted.contains("\"referencias_codigo_omitidas_total\":1"),
        "recuento de la descartada: {persisted}"
    );
    assert!(
        persisted.contains("\"motivo\":\"revision_no_coincide\""),
        "motivo de la descartada: {persisted}"
    );
    assert!(
        !persisted.contains("src/exportar.rs"),
        "ruta descartada fuera del persistido: {persisted}"
    );
    assert!(
        !persisted.contains("vieja99"),
        "revisión descartada fuera del persistido: {persisted}"
    );
    assert!(!t4.contains("src/exportar.rs"), "ruta descartada fuera del stdout: {t4}");
    assert!(!t4.contains("vieja99"), "revisión descartada fuera del stdout: {t4}");
    let digest_con_descarte = extract_digest(&t4);
    assert_ne!(
        digest_con_descarte, digest_tras_b,
        "descartar una referencia cambia la selección y su digest"
    );
    let (ok, stale) = cli(&[
        "finding", "deliver", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        &propuesta_id, "--destino", "ux-research", "--permiso-explicito", "--digest",
        &digest_tras_b,
    ]);
    assert!(!ok, "con el digest anterior a la descartada no entrega: {stale}");
    assert!(
        stale.contains("digest_no_coincide_requiere_revision_nueva"),
        "pide revisión nueva: {stale}"
    );
    let (ok, handed4) = cli(&[
        "finding", "deliver", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        &propuesta_id, "--destino", "ux-research", "--permiso-explicito", "--digest",
        &digest_con_descarte,
    ]);
    assert!(ok, "con el digest nuevo sí entrega: {handed4}");
    assert!(
        handed4.contains(persisted.trim()),
        "el paquete embebe el persistido con la descartada: {handed4}"
    );
    assert!(
        !handed4.contains("src/exportar.rs"),
        "ruta descartada fuera del paquete: {handed4}"
    );
    assert!(
        !handed4.contains("vieja99"),
        "revisión descartada fuera del paquete: {handed4}"
    );
    assert!(
        handed4.contains("\"referencias_codigo_omitidas_total\":1"),
        "recuento en el paquete: {handed4}"
    );

    // BEG-079 (AC#2): si cambia un recorte —aquí entra un
    // hallazgo nuevo de la misma causa y versión con su
    // pantalla autorizada—, el digest cambia otra vez: el
    // anterior exige revisión nueva y el nuevo entrega el
    // paquete con el recorte, igual al persistido.
    let recorte_555 = finding_json_repro(
        "finding-555-5-0",
        "0.1.0",
        "teclado",
        "exportar",
        500,
        "pasos-E-recorte",
    )
    .replace("\"reproduccion\",\"marcas\"]", "\"reproduccion\",\"marcas\",\"pantalla\"]")
    .replace("\"omitted_fragments\":[\"pantalla\"]", "\"omitted_fragments\":[]")
    .replace("\"pantalla_lineas_no_guardadas\":3", "\"pantalla_lineas_no_guardadas\":0")
    .replace(
        "\"pantalla\":null",
        "\"pantalla\":{\"autorizado_por_la_persona\":true,\"lineas\":[\"RECORTE-E-555\"],\"truncada\":false}",
    );
    std::fs::write(findings_dir.join("finding-555-5-0.json"), &recorte_555).unwrap();
    let (ok, t_rec) = cli(&[
        "finding", "draft", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        "finding-555-5-0", "--cause-key", cause,
    ]);
    assert!(ok, "invocación con recorte nuevo: {t_rec}");
    assert_eq!(count_proposals(&proposals_dir), 1, "misma causa y versión: un borrador");
    let persisted = read_single_proposal(&proposals_dir);
    assert_eq!(t_rec.trim(), persisted.trim(), "con recorte: stdout = persistido");
    assert!(
        persisted.contains("RECORTE-E-555"),
        "el recorte autorizado entró en lo persistido: {persisted}"
    );
    let digest_con_recorte = extract_digest(&t_rec);
    assert_ne!(
        digest_con_recorte, digest_con_descarte,
        "cambiar el recorte cambia el digest"
    );
    let (ok, stale) = cli(&[
        "finding", "deliver", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        &propuesta_id, "--destino", "ux-research", "--permiso-explicito", "--digest",
        &digest_con_descarte,
    ]);
    assert!(!ok, "con el digest anterior al recorte no entrega: {stale}");
    assert!(
        stale.contains("digest_no_coincide_requiere_revision_nueva"),
        "recorte cambiado pide revisión nueva: {stale}"
    );
    let (ok, handed_rec) = cli(&[
        "finding", "deliver", "--findings-dir", &fd, "--proposals-dir", &pd, "--id",
        &propuesta_id, "--destino", "ux-research", "--permiso-explicito", "--digest",
        &digest_con_recorte,
    ]);
    assert!(ok, "con el digest revisado sí entrega: {handed_rec}");
    assert!(
        handed_rec.contains(persisted.trim()),
        "el paquete con recorte embebe el persistido: {handed_rec}"
    );
    assert!(
        handed_rec.contains("RECORTE-E-555"),
        "el recorte va en el paquete entregado: {handed_rec}"
    );
    assert!(
        handed_rec.contains(&format!("\"borrador_digest\":\"{digest_con_recorte}\"")),
        "el paquete declara el digest revisado: {handed_rec}"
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
