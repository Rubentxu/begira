//! BEG-119 — Batería de garantías previas a incorporar modelos.
//!
//! Una comprobación ejecutable por garantía de la tabla de la
//! auditoría (sección 6), ejercitando los mecanismos REALES ya
//! construidos —sin dobles complacientes— y con su caso negativo
//! declarado (fallo cerrado). Reutiliza los constructores públicos
//! de cada módulo; la cobertura fina de cada mecanismo sigue
//! viviendo en los tests de su módulo (ver BEG-119-VERIFICACION.md).
//!
//! - Consentimiento (BEG-007/057): observar no concede permiso
//!   para actuar — sin gesto no hay concesión, y la observación
//!   aceptada no habilita por sí sola la delegación ni el turno.
//! - Alcance: solo la pestaña/origen/documento concedidos (y solo
//!   el destinatario de la invitación) tienen canal abierto.
//! - Procedencia (BEG-108): la exportación declara completa,
//!   parcial o inválida con motivos; importar no deriva ejes.
//! - Retención (BEG-109): memoria acotada con descarte contado.
//! - Exportación: solo fragmentos expresamente aprobados salen;
//!   sin elección no se crea ni se publica nada.
//! - Inferencia externa: los valores privados y los tokens no
//!   cruzan las superficies por defecto.
//! - Revocación: parar revoca — tras revocar, actuar falla cerrado.
//! - Modelos opcionales: la ausencia del huésped opcional degrada
//!   a `engine_unavailable`/`no disponible` declarado sin romper
//!   el núcleo. GAP declarado: el producto aún no integra ningún
//!   modelo (Dexter, OmniParser u oráculos); la garantía se
//!   ejercita sobre el único huésped opcional real (analizador
//!   WASM, BEG-033/068) y sobre la puerta pura sin binario.

use std::time::Instant;

use crate::evidence::{Actor, EvidenceError, EvidenceWindow, InstanceId, ManualClock, Source, WindowConfig};
use crate::findings::{
    assemble_finding, build_preview, parse_fragment_list, validate_provenance,
    validate_provenance_json, Fragment, MarkSummary, BUILD,
};
use crate::remote::{json_str_value, InvitationStore};
use crate::tabhost::TabHostState;
use crate::turn::TurnManager;
use crate::uat::{
    Attribution, CaseDef, CaseStep, Channel, ChannelReport, EvidenceKind, ObservedGesture,
    OutcomeKind, StepOutcome, UatRecord, UatReport,
};
#[cfg(feature = "wasm-analyzer")]
use crate::wasmrules::{FilteredBatch, ResourceLimits};
use crate::wasmrules::RuleHost;

const SENTINEL: &str = "BEG119-SENTINEL-no-sale";
const GRANT_OK: &str = "{\"type\":\"grant\",\"tabId\":7,\"origin\":\"https://app.example\",\"documentId\":\"doc-1\",\"pathname\":\"/work\",\"capabilities\":[\"route\",\"focus\",\"control\"],\"gesture\":true}";
const CHANGE_OK: &str = "{\"type\":\"change\",\"tabId\":7,\"origin\":\"https://app.example\",\"documentId\":\"doc-1\",\"event\":{\"kind\":\"route\",\"pathname\":\"/next\",\"queryKeys\":[\"id\"]}}";
const TOOL_V1: &str = "{\"name\":\"exportar_png\",\"kind\":\"imperative\",\"origin\":\"https://app.example\",\"frame\":\"principal\",\"description\":\"Exporta v1\",\"params\":[],\"effects\":[\"consequential\"],\"effectsStatus\":\"declared\",\"formId\":\"\",\"formName\":\"\",\"formLinked\":false}";

fn granted_tab() -> TabHostState {
    let mut s = TabHostState::default();
    let reply = s.handle_message(GRANT_OK);
    assert!(reply.contains("\"granted\""), "concesión con gesto: {reply}");
    s
}

fn webmcp_change() -> String {
    format!(
        "{{\"type\":\"change\",\"tabId\":7,\"origin\":\"https://app.example\",\"documentId\":\"doc-1\",\"event\":{{\"kind\":\"webmcp\",\"supported\":true,\"surface\":\"document.modelContext\",\"enumerable\":true,\"tools\":[{TOOL_V1}]}}}}"
    )
}

fn turn_grant(m: &mut TurnManager, now: Instant) -> crate::turn::GrantView {
    m.grant(now, "agente-a", "demo", 7, 7, Some(4242), 30_000)
        .unwrap_or_else(|f| panic!("concesión de turno: {}", f.error.to_json()))
        .0
}

fn report() -> UatReport {
    // Recorrido mínimo real (forma de BEG-008) para ejercitar la
    // previsualización y el ensamblado de hallazgos sin inventar
    // una vía paralela.
    let gesto = ObservedGesture::from_uat_channel(Channel::Operator);
    UatReport {
        case: CaseDef {
            journey: "locate-project".to_string(),
            objective: "acreditar el recorrido".to_string(),
            channel: Channel::Operator,
            steps: vec![CaseStep {
                id: "confirm-folder",
                channel: Channel::Operator,
                condition: "la pantalla muestra /proyecto".to_string(),
            }],
            min_evidence: vec![EvidenceKind::Screen],
            silent: false,
        },
        status: "active".to_string(),
        steps: vec![StepOutcome {
            step_id: "confirm-folder",
            channel: Channel::Operator,
            outcome: OutcomeKind::Failure,
            attribution: Some(Attribution::Autonomous),
            reason: "screen_contradicts_condition".to_string(),
            gesto_observado: gesto,
        }],
        records: vec![UatRecord {
            step_id: "confirm-folder",
            channel: Channel::Operator,
            attribution: Attribution::Autonomous,
            outcome: OutcomeKind::Failure,
            evidence_present: vec![EvidenceKind::Screen],
            evidence_satisfied: false,
            hints_emitted_before: 0,
            turn_generation: None,
            turn_seq: None,
        }],
        preserved_through: None,
        autonomous_prefix: Vec::new(),
        by_channel: vec![ChannelReport {
            channel: Channel::Operator,
            success: 0,
            failure: 1,
            no_evidence: 1,
            steps: vec!["confirm-folder"],
        }],
        hints_emitted: 0,
        actions_emitted: 0,
        blocked_help_requests: 0,
        delegated_requests: 0,
        delegated_pending: false,
        minimum_evidence_met: false,
    }
}

fn screen_lines() -> Vec<String> {
    vec![
        "salida normal".to_string(),
        format!("pantalla {SENTINEL}"),
        String::new(),
    ]
}

fn marks() -> Vec<MarkSummary> {
    vec![MarkSummary {
        mark_id: 7,
        frozen_at_ms: 123_456,
        fact_count: 3,
        dropped_facts: 0,
        complete: true,
    }]
}

fn finding(solo_hechos: bool) -> crate::findings::SavedFinding {
    let preview = build_preview(
        &report(),
        Some("confirm-folder"),
        BUILD,
        Some("demo-app-2.3.4"),
        &marks(),
        &screen_lines(),
    )
    .expect("previsualización");
    let auth: &[Fragment] = if solo_hechos {
        &[Fragment::Hechos]
    } else {
        &[Fragment::Hechos, Fragment::Pantalla]
    };
    assemble_finding(&preview, auth, "inst-1", &marks(), &screen_lines(), 1_700_000_000_000)
        .expect("ensamblado")
}

#[test]
fn consentimiento_observar_no_autoriza_actuar() {
    // Sin gesto no hay observación: el cambio se rechaza cerrado.
    let mut s = TabHostState::default();
    let reply = s.handle_message(CHANGE_OK);
    assert!(reply.contains("no-active-grant"), "sin concesión: {reply}");
    assert_eq!(s.accepted(), 0);
    // Gesto ausente o falso: gesto-required, nunca concesión.
    for msg in [
        GRANT_OK.replace("\"gesture\":true", "\"gesture\":false"),
        GRANT_OK.replace(",\"gesture\":true", ""),
    ] {
        let reply = s.handle_message(&msg);
        assert!(reply.contains("gesture-required"), "sin gesto: {reply}");
        assert!(s.grant().is_none());
    }
    // Con gesto se observa; pero observar ≠ actuar: la delegación
    // exige presentación y confirmación propias.
    let mut s = granted_tab();
    assert!(s.handle_message(&webmcp_change()).contains("\"accepted\""));
    let grant_msg = "{\"type\":\"delegate-grant\",\"toolName\":\"exportar_png\",\"identity\":\"cualquiera\",\"generation\":1,\"intention\":\"exportar el formulario\",\"confirm\":true}";
    let reply = s.handle_message(grant_msg);
    assert!(reply.contains("no_presentation"), "observar no habilita delegar: {reply}");
    let status = s.handle_message("{\"type\":\"delegate-status\"}");
    assert!(status.contains("\"executionsAuthorized\":0"), "{status}");
    // El turno de terminal tampoco actúa sin concesión vigente.
    let now = Instant::now();
    let mut m = TurnManager::new("dest-1".to_string());
    let err = m
        .begin_effect(now, "ffffffffffffffffffffffffffffffff", 1, "dest-1", "demo", 7, 1, 3, 7, Some(4242))
        .err()
        .expect("sin turno no hay efecto");
    assert_eq!(err.error.reason(), "no_turn");
    let g = turn_grant(&mut m, now);
    let err = m
        .begin_effect(now, "ffffffffffffffffffffffffffffffff", g.generation, "dest-1", "demo", 7, 1, 3, 7, Some(4242))
        .err()
        .expect("token ajeno no actúa");
    assert_eq!(err.error.reason(), "turn_denied");
}

#[test]
fn alcance_solo_binding_autorizado() {
    let mut s = granted_tab();
    assert!(s.handle_message(CHANGE_OK).contains("\"accepted\""));
    for ajeno in [
        CHANGE_OK.replace("\"tabId\":7", "\"tabId\":9"),
        CHANGE_OK.replace("app.example", "evil.example"),
        CHANGE_OK.replace("doc-1", "doc-2"),
    ] {
        let reply = s.handle_message(&ajeno);
        assert!(reply.contains("binding-mismatch"), "fuera de alcance: {reply}");
    }
    assert_eq!(s.accepted(), 1, "solo lo autorizado entró");
    assert_eq!(s.rejected(), 3);
    // La invitación remota solo vale para su destinatario.
    let mut store = InvitationStore::new("inst-test-1".to_string());
    let created = store.create_json("dest-a", 60_000);
    let token = json_str_value(&created, "token").expect("token de creación");
    assert_eq!(store.validate("dest-a", &token).map(|v| v.recipient), Ok("dest-a".to_string()));
    let err = store.validate("dest-b", &token).err().expect("otro destinatario no valida");
    assert_eq!(err.as_str(), "recipient_mismatch");
}

#[test]
fn procedencia_completa_parcial_o_invalida_sin_derivar() {
    let f = finding(false);
    let verdict = validate_provenance(&f);
    assert_eq!(verdict.veredicto(), "completa", "{verdict:?}");
    assert!(f.to_markdown().contains("- Procedencia de la exportación: completa"));
    // Canal contradictorio con los ejes: inválida declarada.
    let mut roto = f.clone();
    roto.channel = "agent".to_string();
    let verdict = validate_provenance(&roto);
    assert_eq!(verdict.veredicto(), "invalida", "{verdict:?}");
    assert!(verdict.motivos.contains(&"canal_no_coincide_con_actor_medio_gesto"));
    // Sobre el artefacto tal cual: veredicto aparte, texto intacto.
    let json = f.to_json();
    let before = json.clone();
    let verdict = validate_provenance_json(&json);
    assert_eq!(json, before, "validar jamás reescribe el artefacto");
    assert_eq!(verdict.veredicto(), "completa");
    assert!(verdict.to_json().contains("\"artefacto_intacto\":true"));
    // Sin ejes embebidos: en importación invalidan (no se derivan).
    let sin_ejes = json
        .replace("\"actor\":\"operator\",", "")
        .replace("\"medio\":\"terminal\",", "")
        .replace("\"gesto\":\"teclado\",", "");
    let verdict = validate_provenance_json(&sin_ejes);
    assert_eq!(verdict.veredicto(), "invalida", "{verdict:?}");
    assert!(verdict.motivos.contains(&"actor_ausente"));
    assert!(verdict.motivos.contains(&"medio_ausente"));
    assert!(verdict.motivos.contains(&"gesto_ausente"));
}

#[test]
fn retencion_acotada_con_descarte_declarado() {
    // Ventana de 120 bytes: cada hecho «k»/«d» cuesta 50 bytes.
    let clock = ManualClock::new(0);
    let instance = InstanceId::new("inst-a").expect("instancia válida");
    let mut w = EvidenceWindow::new(WindowConfig::new(30_000, 120), instance, clock);
    for _ in 0..4 {
        w.record(Source::Session, Actor::Unknown, "k", "d").expect("hecho que cabe");
    }
    let status = w.status();
    assert_eq!(status.fact_count, 2, "la ventana no supera su cota: {status:?}");
    assert_eq!(status.bytes, 100);
    assert_eq!(status.dropped_facts, 2, "el descarte queda contado");
    assert_eq!(status.dropped_bytes, 100);
    assert!(status.to_json().contains("\"dropped_facts\":2"));
    let mark = w.mark();
    assert!(mark.truncated && !mark.is_complete(), "la pérdida se declara en la marca");
    // Hecho mayor que la ventana entera: rechazo sin tocar estado.
    let big = "d".repeat(200);
    let before = w.status();
    let err = w.record(Source::Session, Actor::Unknown, "k", &big).err().expect("sobredimensionado");
    assert!(matches!(err, EvidenceError::OversizedFact { .. }), "{err}");
    assert_eq!(w.status().fact_count, before.fact_count);
    assert_eq!(w.status().dropped_facts, before.dropped_facts);
}

#[test]
fn exportacion_solo_contenido_aprobado() {
    // Sin elección explícita (o con fragmento desconocido) no hay lista.
    assert!(parse_fragment_list("").is_err(), "vacío no selecciona nada");
    assert!(parse_fragment_list("hechos,otra-cosa").is_err(), "vocabulario cerrado");
    // Ensamblar sin fragmentos falla cerrado: no se crea hallazgo.
    let preview = build_preview(&report(), Some("confirm-folder"), BUILD, None, &marks(), &screen_lines()).unwrap();
    assert_eq!(
        assemble_finding(&preview, &[], "inst-1", &marks(), &screen_lines(), 1).unwrap_err().as_str(),
        "empty_fragment_selection"
    );
    // Solo «hechos» aprobado: pantalla y criterio quedan omitidos.
    let f = finding(true);
    assert!(f.pantalla.is_none() && f.criterio.is_none());
    assert!(f.omitted_fragments.contains(&Fragment::Pantalla));
    assert!(f.omitted_fragments.contains(&Fragment::Criterio));
    for (label, text) in [("json", f.to_json()), ("markdown", f.to_markdown()), ("resumen", f.summary_json())] {
        assert!(!text.contains(SENTINEL), "centinela no autorizado en {label}: {text}");
    }
    let json = f.to_json();
    assert!(json.contains("\"pantalla\":null"), "{json}");
    assert!(json.contains("\"criterio\":null"), "{json}");
    assert!(json.contains("\"publicado\":false"), "nada se publica por defecto: {json}");
    assert!(json.contains("\"tareas_abiertas\":false"), "{json}");
}

#[test]
fn inferencia_externa_nada_privado_sale_por_defecto() {
    // Un valor de formulario en un cambio de observación se rechaza
    // entero y no se acepta ni se refleja en la respuesta.
    let mut s = granted_tab();
    let with_value = "{\"type\":\"change\",\"tabId\":7,\"origin\":\"https://app.example\",\"documentId\":\"doc-1\",\"event\":{\"kind\":\"control\",\"phase\":\"focus\",\"tag\":\"INPUT\",\"role\":\"\",\"value\":\"SECRETO-119\"}}";
    let reply = s.handle_message(with_value);
    assert!(reply.contains("unexpected-event-keys"), "{reply}");
    assert!(!reply.contains("SECRETO-119"), "el valor jamás se refleja: {reply}");
    assert_eq!(s.accepted(), 0);
    let status = s.handle_message("{\"type\":\"status\"}");
    assert!(!status.contains("SECRETO-119"), "{status}");
    // El token de invitación solo existe en el JSON de creación:
    // validar y listar jamás lo incluyen, y validar mal deniega.
    let mut store = InvitationStore::new("inst-test-1".to_string());
    let created = store.create_json("dest-a", 60_000);
    let token = json_str_value(&created, "token").expect("token de creación");
    let (code, body) = store.validate_json("dest-a", &token);
    assert_eq!(code, 200);
    assert!(!body.contains(&token), "validar no devuelve el token: {body}");
    assert!(!store.list_json().contains(&token), "listar no devuelve tokens");
    let (code, body) = store.validate_json("dest-a", "00000000000000000000000000000000");
    assert_eq!(code, 403);
    assert!(body.contains("invite_invalid"), "{body}");
    assert!(!body.contains(&token));
}

#[test]
fn revocacion_parar_revoca_nuevas_operaciones() {
    // Anfitrión de pestaña: revocar corta la observación y la delegación.
    let mut s = granted_tab();
    assert!(s.handle_message(CHANGE_OK).contains("\"accepted\""));
    let reply = s.handle_message("{\"type\":\"revoke\",\"tabId\":7,\"reason\":\"user\"}");
    assert!(reply.contains("\"revoked\""), "{reply}");
    assert!(s.grant().is_none());
    let reply = s.handle_message(CHANGE_OK);
    assert!(reply.contains("no-active-grant"), "tras revocar no se acepta: {reply}");
    let reply = s.handle_message("{\"type\":\"delegate-present\",\"toolName\":\"exportar_png\",\"intention\":\"exportar\"}");
    assert!(reply.contains("no-active-grant"), "tras revocar no se delega: {reply}");
    assert_eq!(s.accepted(), 1, "nada nuevo entró tras revocar");
    // Turno de terminal: revocar mata el efecto siguiente.
    let now = Instant::now();
    let mut m = TurnManager::new("dest-1".to_string());
    let g = turn_grant(&mut m, now);
    let (view, _) = m.revoke(now, g.generation, None).expect("revocación");
    assert_eq!(view.state, "revoked");
    let err = m
        .begin_effect(now, &g.token, g.generation, "dest-1", "demo", 7, 1, 3, 7, Some(4242))
        .err()
        .expect("tras revocar no hay efecto");
    assert_eq!(err.error.reason(), "turn_revoked");
    // Invitaciones remotas: revocar la sesión invalida la validación.
    let mut store = InvitationStore::new("inst-test-1".to_string());
    let created = store.create_json("dest-a", 60_000);
    let token = json_str_value(&created, "token").expect("token de creación");
    assert!(store.validate("dest-a", &token).is_ok());
    store.revoke_all();
    let err = store.validate("dest-a", &token).err().expect("revocada no valida");
    assert_eq!(err.as_str(), "session_revoked");
}

#[test]
fn modelo_opcional_ausente_degrada_sin_romper_el_nucleo() {
    #[cfg(not(feature = "wasm-analyzer"))]
    {
        // PERFIL LIGERO: no hay motor y la ausencia es un error
        // tipado declarado, nunca un éxito fingido (BEG-068).
        let err = RuleHost::new().err().expect("sin feature no hay huésped");
        assert_eq!(err.kind(), "engine_unavailable", "{err}");
    }
    #[cfg(feature = "wasm-analyzer")]
    {
        // PERFIL COMPLETO: el huésped existe, pero un complemento
        // inválido se rechaza con error declarado, sin pánico ni
        // éxito falso; el error no es la ausencia del motor.
        let host = RuleHost::new().expect("huésped en perfil completo");
        let batch = FilteredBatch::for_session("sesion-119", vec![]).expect("lote vacío válido");
        let err = host
            .run(b"esto-no-es-wasm", &batch, &ResourceLimits::default())
            .err()
            .expect("complemento inválido rechazado");
        assert_ne!(err.kind(), "engine_unavailable", "{err}");
    }
    // El núcleo sigue intacto tras la degradación: la ventana de
    // evidencia registra y el anfitrión observa en la misma corrida.
    let clock = ManualClock::new(0);
    let instance = InstanceId::new("inst-a").expect("instancia válida");
    let mut w = EvidenceWindow::new(WindowConfig::default(), instance, clock);
    w.record(Source::Session, Actor::Unknown, "k", "d").expect("el núcleo registra");
    assert_eq!(w.status().fact_count, 1);
    let mut s = granted_tab();
    assert!(s.handle_message(CHANGE_OK).contains("\"accepted\""), "el núcleo observa");
}


