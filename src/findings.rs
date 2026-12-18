//! Informe y persistencia local de hallazgos (BEG-025):
//! «guardar y compartir únicamente la evidencia revisada».
//!
//! Modelo: un hallazgo nace de una **previsualización**
//! ([`FindingPreview`]) construida desde el informe UAT de BEG-008
//! ([`UatReport`]): paso, canal, build, criterio (condición esperada
//! del caso), hechos registrados, hipótesis pendientes y forma de
//! reproducirlo. La previsualización nunca incluye texto libre de
//! pantalla: solo conteos. Guardar es una **elección explícita** de
//! fragmentos de la lista cerrada [`Fragment`]; por defecto no se
//! guarda nada, y los fragmentos no elegidos quedan registrados como
//! omitidos, nunca como contenido.
//!
//! Persistencia: un archivo JSON por hallazgo en el directorio local
//! de datos (uno por identidad, sin listados cruzados de contenido),
//! con procedencia completa (caso, paso, canal, marcas de evidencia,
//! instancia y marcas de tiempo). Borrar un hallazgo elimina solo su
//! archivo. Listar solo resume identidades y fragmentos autorizados:
//! jamás vuelca contenido.
//!
//! Exportación: el informe JSON y el Markdown se renderizan desde el
//! hallazgo ya guardado. Mantienen identidad y procedencia, omiten
//! lo no autorizado y declaran en el propio informe que son locales
//! (`publicado:false`, `tareas_abiertas:false`). Este módulo no usa
//! la red ni lanza procesos externos: el informe nunca se publica ni
//! abre tareas por sí mismo; compartirlo es un acto posterior de la
//! persona con el fichero ya revisado.
//!
//! Único fragmento con texto libre: `pantalla` (líneas de pantalla
//! BEG-002). Solo entra si la persona lo autoriza expresamente al
//! guardar, y el informe lo marca entonces como contenido autorizado
//! (`autorizado_por_la_persona`), nunca como fuga accidental. El
//! resto de fragmentos es vocabulario cerrado derivado del informe
//! UAT y de resúmenes de marcas de evidencia (BEG-005), sin valores
//! de formulario, cuerpos ni textos libres.
//!
//! Límites declarados: la persistencia es local y por identidad; no
//! hay gestor de trabajo paralelo ni sincronización. La identidad
//! es estable dentro del directorio configurado (`--findings-dir`);
//! mover el directorio mueve los hallazgos, y dos directorios son
//! perfiles distintos sin mezcla.
//!
//! BEG-053: la confirmación queda ligada al contenido aprobado por
//! una **revisión efímera** (huella del conjunto exacto
//! previsualizado: paso, hechos, criterio, hipótesis, reproducción,
//! marcas, líneas de pantalla retenidas y versiones declaradas).
//! La previsualización emite la revisión y el guardado la exige:
//! si cualquier parte cambia entre ambas operaciones, el guardado
//! se rechaza y se exige una nueva aprobación — nunca se guarda en
//! silencio un conjunto distinto del revisado. La revisión no se
//! persiste (es efímera, por diseño): persiste el hallazgo ya
//! guardado, con su selección y con la versión de Begira y la de
//! la aplicación distinguidas.
//!
//! BEG-088: la procedencia exportada separa actor, medio y gesto
//! del paso ([`ObservedGesture`]) junto al `channel` histórico,
//! para que la regresión repita el mismo gesto observado en
//! lugar de re-derivarlo de una sola cadena. Los ficheros
//! anteriores sin los tres ejes cargan derivándolos de `channel`.
//!
//! BEG-136: regresiones mínimas desde hallazgos. [`minimize_sequence`]
//! reduce una secuencia de forma voraz y determinista (eliminar de
//! uno en uno, pasadas hasta una sin eliminaciones, presupuesto de
//! intentos acotado y contado) verificando cada candidato con el
//! predicado que dé quien llama —en producción, el replay semántico
//! de BEG-114 reutilizado, nunca una copia de sus reglas—. Un
//! elemento cuyo fragmento no está aprobado se descarta **antes**
//! de la primera evaluación y jamás llega al predicado
//! ([`fragmentos_no_aprobados`]): el mismo catálogo cerrado de
//! fragmentos de BEG-119 que exige el recorder de BEG-123
//! (`Fragment::Marcas` antes que la existencia), sin canal nuevo.
//! El adaptador de fixture vive en `lab/105-sesion-fixture/`
//! (`reducir_sesion.py`), que reutiliza `reproducir_sesion.py`.
//!
//! BEG-108: validación unificada de la procedencia completa
//! (actor, canal, versión del sujeto e instante) en la
//! exportación e importación de evidencias. El veredicto
//! ([`ProvenanceVerdict`]) viaja **por separado** del artefacto:
//! validar nunca reescribe el JSON original (AC3). Sin
//! procedencia completa la exportación se declara parcial con
//! motivo (p. ej. versión del sujeto no declarada: jamás se
//! inventa); al importar o reproducir, una procedencia
//! contradictoria o ausente en el núcleo (actor, canal,
//! instante) invalida el hecho y se declara, sin completarla
//! por deducción —en contraste con la carga legada de
//! BEG-088, que deriva los ejes solo para mostrar el hallazgo
//! guardado, nunca para dar por válido su artefacto—.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::evidence::{json_string, Mark};
use crate::jsonwire::{parse_json, Json};
use crate::uat::{Channel, Gesture, Medium, ObservedGesture, OutcomeKind, UatReport};

/// Versión (build) del binario que acuña los hallazgos: la misma
/// que imprime `begira version`. En los informes se emite como
/// `begira_version` (conservando también la clave histórica
/// `build`); la versión de la aplicación observada viaja aparte
/// como `app_version` (BEG-053, AC#3) y nunca se confunde con esta.
pub const BUILD: &str = env!("CARGO_PKG_VERSION");
/// Esquema del informe persistido/exportado.
pub const SCHEMA: &str = "begira.finding/1";

/// Máximo de líneas de pantalla retenidas en el fragmento
/// `pantalla` autorizado (recorte acotado, como la ventana BEG-005).
pub const MAX_PANTALLA_LINEAS: usize = 200;
/// Máximo de caracteres por línea de pantalla retenida.
pub const MAX_PANTALLA_CHARS: usize = 512;

/// Fragmento autorizable de un hallazgo: la lista es cerrada y el
/// guardado exige elegir explícitamente cuáles entran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fragment {
    /// Condición esperada del paso en el caso (criterio).
    Criterio,
    /// Hechos registrados del paso (resultado, atribución, evidencia).
    Hechos,
    /// Hipótesis pendientes derivadas del registro.
    Hipotesis,
    /// Forma de reproducir el paso (pasos del caso hasta él).
    Reproduccion,
    /// Resumen de marcas de evidencia (solo conteos, sin hechos).
    Marcas,
    /// Líneas de pantalla en el instante de guardar (texto libre:
    /// solo con autorización expresa).
    Pantalla,
}

impl Fragment {
    pub fn as_str(self) -> &'static str {
        match self {
            Fragment::Criterio => "criterio",
            Fragment::Hechos => "hechos",
            Fragment::Hipotesis => "hipotesis",
            Fragment::Reproduccion => "reproduccion",
            Fragment::Marcas => "marcas",
            Fragment::Pantalla => "pantalla",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "criterio" => Some(Fragment::Criterio),
            "hechos" => Some(Fragment::Hechos),
            "hipotesis" => Some(Fragment::Hipotesis),
            "reproduccion" => Some(Fragment::Reproduccion),
            "marcas" => Some(Fragment::Marcas),
            "pantalla" => Some(Fragment::Pantalla),
            _ => None,
        }
    }

    /// Descripción legible para la previsualización.
    pub fn descripcion(self) -> &'static str {
        match self {
            Fragment::Criterio => "condición esperada del paso según el caso",
            Fragment::Hechos => "resultado, canal, atribución y evidencia registrada del paso",
            Fragment::Hipotesis => "hipótesis pendientes derivadas del registro del paso",
            Fragment::Reproduccion => "pasos del caso hasta el paso, en orden",
            Fragment::Marcas => "resumen de marcas de evidencia (identificadores y conteos, sin contenido)",
            Fragment::Pantalla => "líneas de pantalla en el instante de guardar (texto libre)",
        }
    }

    /// Solo `pantalla` contiene texto libre; el resto es vocabulario
    /// cerrado construido desde enums y códigos del registro.
    pub fn contiene_texto_libre(self) -> bool {
        matches!(self, Fragment::Pantalla)
    }
}

/// Todos los fragmentos, en el orden del catálogo de la
/// previsualización.
pub const ALL_FRAGMENTS: [Fragment; 6] = [
    Fragment::Criterio,
    Fragment::Hechos,
    Fragment::Hipotesis,
    Fragment::Reproduccion,
    Fragment::Marcas,
    Fragment::Pantalla,
];

/// Parsea la lista `criterio,hechos` del parámetro `fragments`
/// (sin espacios; duplicados tolerados y eliminados conservando el
/// orden). `Err(())` ante cualquier fragmento desconocido o lista
/// vacía: guardar sin elección explícita no guarda nada.
pub fn parse_fragment_list(value: &str) -> Result<Vec<Fragment>, ()> {
    let mut out: Vec<Fragment> = Vec::new();
    for part in value.split(',') {
        let fragment = Fragment::parse(part).ok_or(())?;
        if !out.contains(&fragment) {
            out.push(fragment);
        }
    }
    if out.is_empty() {
        Err(())
    } else {
        Ok(out)
    }
}

pub fn fragments_json(fragments: &[Fragment]) -> String {
    let parts: Vec<String> = fragments.iter().map(|f| json_string(f.as_str())).collect();
    format!("[{}]", parts.join(","))
}

fn strings_json(values: &[String]) -> String {
    let parts: Vec<String> = values.iter().map(|v| json_string(v)).collect();
    format!("[{}]", parts.join(","))
}

/// Resumen de una marca de evidencia (BEG-005) sin su contenido:
/// identificador, instante y conteos. Es lo único de las marcas que
/// puede entrar en un hallazgo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkSummary {
    pub mark_id: u64,
    pub frozen_at_ms: u64,
    pub fact_count: usize,
    pub dropped_facts: u64,
    pub complete: bool,
}

impl MarkSummary {
    fn to_json(&self) -> String {
        format!(
            "{{\"mark_id\":{},\"frozen_at_ms\":{},\"fact_count\":{},\"dropped_facts\":{},\"complete\":{}}}",
            self.mark_id, self.frozen_at_ms, self.fact_count, self.dropped_facts, self.complete
        )
    }
}

/// Resume las marcas congeladas como metadatos (nunca vuelca hechos).
pub fn summarize_marks<'a>(marks: impl Iterator<Item = &'a Mark>) -> Vec<MarkSummary> {
    marks
        .map(|m| MarkSummary {
            mark_id: m.id,
            frozen_at_ms: m.frozen_at_ms,
            fact_count: m.facts.len(),
            dropped_facts: m.dropped_facts,
            complete: m.is_complete(),
        })
        .collect()
}

/// Hechos registrados de un paso: vocabulario cerrado del informe
/// UAT (BEG-008), sin líneas de pantalla ni textos libres.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindingFacts {
    pub channel: String,
    pub outcome: String,
    pub attribution: Option<String>,
    pub reason: String,
    pub evidence_present: Vec<String>,
    pub evidence_satisfied: Option<bool>,
    pub hints_emitted_before: Option<u64>,
    pub hints_emitted: u64,
    pub actions_emitted: u64,
    pub blocked_help_requests: u64,
    pub minimum_evidence_met: bool,
}

impl FindingFacts {
    fn to_json(&self) -> String {
        let attribution = match &self.attribution {
            Some(a) => json_string(a),
            None => "null".to_string(),
        };
        let satisfied = match self.evidence_satisfied {
            Some(b) => b.to_string(),
            None => "null".to_string(),
        };
        let hints_before = match self.hints_emitted_before {
            Some(n) => n.to_string(),
            None => "null".to_string(),
        };
        format!(
            "{{\"channel\":{},\"outcome\":{},\"attribution\":{},\"reason\":{},\"evidence_present\":{},\"evidence_satisfied\":{},\"hints_emitted_before\":{},\"hints_emitted\":{},\"actions_emitted\":{},\"blocked_help_requests\":{},\"minimum_evidence_met\":{}}}",
            json_string(&self.channel),
            json_string(&self.outcome),
            attribution,
            json_string(&self.reason),
            strings_json(&self.evidence_present),
            satisfied,
            hints_before,
            self.hints_emitted,
            self.actions_emitted,
            self.blocked_help_requests,
            self.minimum_evidence_met,
        )
    }
}

/// Por qué no se pudo previsualizar: el paso pedido no existe en el caso.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewError {
    UnknownStep,
}

impl PreviewError {
    pub fn as_str(self) -> &'static str {
        match self {
            PreviewError::UnknownStep => "unknown_step",
        }
    }
}

/// Previsualización de un hallazgo (AC#1): lo que la persona revisa
/// antes de elegir fragmentos. No incluye líneas de pantalla (solo
/// su conteo) ni resúmenes de marcas (solo cuántas hay): el
/// contenido candidato solo entra al guardar, y solo el elegido.
///
/// BEG-053: toda previsualización emite una **revisión efímera**
/// ([`FindingPreview::revision`]): huella del conjunto exacto
/// revisado (incluidas las líneas de pantalla retenidas y las
/// marcas, que la huella sí cubre aunque la salida no las muestre).
/// El guardado exige esa revisión y la contrasta con el contenido
/// del instante de guardar; si difiere, se pide nueva aprobación.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindingPreview {
    pub step_id: String,
    pub channel: String,
    /// Gesto observado separado en actor/medio/gesto (BEG-088),
    /// tomado del paso del informe UAT al construir la vista.
    pub gesto_observado: ObservedGesture,
    pub build: String,
    /// Versión de Begira que acuña la previsualización (== `build`).
    pub begira_version: String,
    /// Versión de la aplicación observada, declarada por quien
    /// previsualiza (`None` si no se declaró). Distinta de la
    /// versión de Begira (BEG-053, AC#3).
    pub app_version: Option<String>,
    /// Revisión efímera del conjunto revisado (formato
    /// `rev-<16 hex>`): identifica el contenido aprobado ante el
    /// guardado sin persistir la pantalla ni la terminal.
    pub revision: String,
    pub criterio: String,
    pub hechos: FindingFacts,
    pub hipotesis_pendientes: Vec<String>,
    pub reproduccion: Vec<String>,
    pub journey: String,
    pub silent: bool,
    pub mark_count: usize,
    pub pantalla_lineas: usize,
}

impl FindingPreview {
    fn fragments_catalog_json(&self) -> String {
        let parts: Vec<String> = ALL_FRAGMENTS
            .iter()
            .map(|f| {
                format!(
                    "{{\"id\":{},\"descripcion\":{},\"contiene_texto_libre\":{}}}",
                    json_string(f.as_str()),
                    json_string(f.descripcion()),
                    f.contiene_texto_libre(),
                )
            })
            .collect();
        format!("[{}]", parts.join(","))
    }

    pub fn to_json(&self) -> String {
        let app_version = match &self.app_version {
            Some(v) => json_string(v),
            None => "null".to_string(),
        };
        let (actor, medio, gesto) = self.gesto_observado.fields_json();
        format!(
            "{{\"step_id\":{},\"channel\":{},\"actor\":{},\"medio\":{},\"gesto\":{},\"build\":{},\"begira_version\":{},\"app_version\":{},\"revision\":{},\"criterio\":{},\"hechos\":{},\"hipotesis_pendientes\":{},\"reproduccion\":{},\"journey\":{},\"silent\":{},\"marcas_disponibles\":{},\"lineas_pantalla_disponibles\":{},\"fragmentos_disponibles\":{},\"guardado\":\"requiere_eleccion_explicita\"}}",
            json_string(&self.step_id),
            json_string(&self.channel),
            actor,
            medio,
            gesto,
            json_string(&self.build),
            json_string(&self.begira_version),
            app_version,
            json_string(&self.revision),
            json_string(&self.criterio),
            self.hechos.to_json(),
            strings_json(&self.hipotesis_pendientes),
            strings_json(&self.reproduccion),
            json_string(&self.journey),
            self.silent,
            self.mark_count,
            self.pantalla_lineas,
            self.fragments_catalog_json(),
        )
    }
}

/// Hipótesis pendientes: preguntas abiertas que el propio registro
/// deja sin confirmar. Son códigos cerrados derivados del resultado
/// y el motivo del paso, nunca causas afirmadas ni texto libre.
fn pending_hypotheses(outcome: OutcomeKind, reason: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    match outcome {
        OutcomeKind::Failure => out.push("condition_contradicted_unconfirmed".to_string()),
        OutcomeKind::NoEvidence => out.push("no_evidence_unconfirmed".to_string()),
        OutcomeKind::Success => {}
    }
    if reason.contains("missing") {
        out.push("missing_minimum_evidence_unconfirmed".to_string());
    }
    out
}

/// Forma de reproducción construida solo desde ids de paso del caso
/// (sin condiciones ni pantalla): iniciar el caso y recorrer los
/// pasos en orden hasta el paso del hallazgo.
fn reproduction_steps(report: &UatReport, step_id: &str) -> Vec<String> {
    let chain: Vec<&str> = report
        .case
        .steps
        .iter()
        .take_while(|s| s.id != step_id)
        .map(|s| s.id)
        .chain(std::iter::once(step_id))
        .collect();
    vec![
        format!(
            "Iniciar el caso «{}» en el canal {} (begira uat --start)",
            report.case.journey,
            report.case.channel.as_str()
        ),
        format!("Recorrer los pasos en orden hasta «{step_id}»: {}", chain.join(" → ")),
        format!("Comprobar en pantalla la condición del paso «{step_id}»"),
        "Contrastar el resultado con los hechos registrados de este hallazgo".to_string(),
    ]
}

/// Huella FNV-1a de 64 bits del conjunto revisado (BEG-053): sin
/// dependencias y determinista en todo proceso (la misma entrada
/// produce la misma revisión tras reiniciar). No es un secreto ni
/// sustituye a la autorización local del socket: solo liga la
/// confirmación al contenido aprobado.
fn revision_fingerprint(parts: &[String]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for part in parts {
        // Prefijo de longitud: ningún desplazamiento ambiguo entre
        // campos puede producir la misma secuencia canónica.
        mix(format!("{}:", part.len()).as_bytes());
        mix(part.as_bytes());
        mix(&[0x1f]);
    }
    format!("rev-{hash:016x}")
}

/// ¿Tiene forma de revisión emitida por [`build_preview`]
/// (`rev-` + 16 hexadecimales minúsculas)?.
pub fn valid_revision_format(revision: &str) -> bool {
    revision.len() == 20
        && revision.starts_with("rev-")
        && revision[4..]
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

/// Construye la previsualización de un paso del informe. Sin `step`
/// explícito: el primer paso que no es éxito (fallo o sin evidencia),
/// o el primero del caso si todos acreditan. `marks` y
/// `pantalla_lines` son el conjunto del instante: solo sus conteos
/// salen en la previsualización, pero la revisión efímera (BEG-053)
/// huella su contenido completo (pantalla ya recortada como al
/// guardar) para que el guardado identifique el mismo conjunto.
pub fn build_preview(
    report: &UatReport,
    step: Option<&str>,
    build: &str,
    app_version: Option<&str>,
    marks: &[MarkSummary],
    pantalla_lines: &[String],
) -> Result<FindingPreview, PreviewError> {
    let case_step = match step {
        Some(id) => report
            .case
            .steps
            .iter()
            .find(|s| s.id == id)
            .ok_or(PreviewError::UnknownStep)?,
        None => report
            .case
            .steps
            .iter()
            .find(|s| {
                report
                    .step_outcome(s.id)
                    .map(|o| o.outcome != OutcomeKind::Success)
                    .unwrap_or(false)
            })
            .or_else(|| report.case.steps.first())
            .ok_or(PreviewError::UnknownStep)?,
    };
    let step_id = case_step.id;
    let outcome = report.step_outcome(step_id).ok_or(PreviewError::UnknownStep)?;
    let record = report.records.iter().find(|r| r.step_id == step_id);
    let hechos = FindingFacts {
        channel: outcome.channel.as_str().to_string(),
        outcome: outcome.outcome.as_str().to_string(),
        attribution: outcome.attribution.map(|a| a.as_str().to_string()),
        reason: outcome.reason.clone(),
        evidence_present: record
            .map(|r| {
                r.evidence_present
                    .iter()
                    .map(|e| e.as_str().to_string())
                    .collect()
            })
            .unwrap_or_default(),
        evidence_satisfied: record.map(|r| r.evidence_satisfied),
        hints_emitted_before: record.map(|r| r.hints_emitted_before),
        hints_emitted: report.hints_emitted,
        actions_emitted: report.actions_emitted,
        blocked_help_requests: report.blocked_help_requests,
        minimum_evidence_met: report.minimum_evidence_met,
    };
    let hipotesis_pendientes = pending_hypotheses(outcome.outcome, &outcome.reason);
    let reproduccion = reproduction_steps(report, step_id);
    let (kept_pantalla, _) = capture_pantalla(pantalla_lines);
    let mut canonical: Vec<String> = vec![
        step_id.to_string(),
        hechos.channel.clone(),
        // BEG-088: la revisión efímera también liga los tres ejes
        // del gesto observado (actor/medio/gesto) aprobados.
        outcome.gesto_observado.actor.as_str().to_string(),
        outcome.gesto_observado.medio.as_str().to_string(),
        outcome
            .gesto_observado
            .gesto
            .map(|g| g.as_str())
            .unwrap_or("")
            .to_string(),
        build.to_string(),
        app_version.unwrap_or("").to_string(),
        case_step.condition.clone(),
        hechos.to_json(),
        hipotesis_pendientes.join("\u{1e}"),
        reproduccion.join("\u{1e}"),
        report.case.journey.clone(),
        report.case.silent.to_string(),
    ];
    canonical.push(
        marks
            .iter()
            .map(|m| m.to_json())
            .collect::<Vec<_>>()
            .join("\u{1e}"),
    );
    canonical.push(kept_pantalla.len().to_string());
    canonical.extend(kept_pantalla.iter().cloned());
    Ok(FindingPreview {
        step_id: step_id.to_string(),
        channel: hechos.channel.clone(),
        gesto_observado: outcome.gesto_observado,
        build: build.to_string(),
        begira_version: build.to_string(),
        app_version: app_version.map(str::to_string),
        revision: revision_fingerprint(&canonical),
        criterio: case_step.condition.clone(),
        hechos,
        hipotesis_pendientes,
        reproduccion,
        journey: report.case.journey.clone(),
        silent: report.case.silent,
        mark_count: marks.len(),
        pantalla_lineas: pantalla_lines.len(),
    })
}

/// Error del almacén local de hallazgos.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FindingError {
    /// Guardar sin elegir ningún fragmento: no se persiste nada.
    EmptySelection,
    /// Identidad mal formada (nunca se resuelve como ruta).
    InvalidId,
    /// No hay hallazgo con esa identidad en este directorio.
    NotFound(String),
    /// El fichero persistido no se reconoce como hallazgo.
    Corrupt,
    /// Fallo de lectura/escritura en el directorio local.
    Io(String),
}

impl FindingError {
    pub fn as_str(&self) -> &'static str {
        match self {
            FindingError::EmptySelection => "empty_fragment_selection",
            FindingError::InvalidId => "invalid_finding_id",
            FindingError::NotFound(_) => "finding_not_found",
            FindingError::Corrupt => "finding_corrupt",
            FindingError::Io(_) => "findings_store_io",
        }
    }
}

/// Una identidad de hallazgo es segura como nombre de fichero:
/// prefijo `finding-` y resto `[A-Za-z0-9-]`, sin rutas ni puntos.
pub fn valid_finding_id(id: &str) -> bool {
    id.len() >= 10
        && id.len() <= 80
        && id.starts_with("finding-")
        && id[8..]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Genera una identidad única en esta máquina: pid + instante de
/// pared + contador de proceso (sin dependencias externas), con el
/// mismo criterio que `InstanceId::generate` de BEG-005.
pub fn generate_finding_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("finding-{}-{nanos}-{n}", std::process::id())
}

/// Recorte acotado de pantalla: descarta las líneas vacías finales,
/// retiene como mucho [`MAX_PANTALLA_LINEAS`] líneas y
/// [`MAX_PANTALLA_CHARS`] caracteres por línea. Devuelve las líneas
/// retenidas y si hubo recorte (líneas o caracteres perdidos).
fn capture_pantalla(lines: &[String]) -> (Vec<String>, bool) {
    let mut end = lines.len();
    while end > 0 && lines[end - 1].trim().is_empty() {
        end -= 1;
    }
    let mut truncated = end > MAX_PANTALLA_LINEAS;
    let kept: Vec<String> = lines[..end.min(MAX_PANTALLA_LINEAS)]
        .iter()
        .map(|l| {
            if l.chars().count() > MAX_PANTALLA_CHARS {
                truncated = true;
                l.chars().take(MAX_PANTALLA_CHARS).collect()
            } else {
                l.clone()
            }
        })
        .collect();
    (kept, truncated)
}

/// Un hallazgo ya guardado: sobre de procedencia siempre presente
/// (identidad, build, caso, paso, canal, instancia, marcas e
/// instante) más solo los fragmentos autorizados. Los no autorizados
/// son `None` y constan en `omitted_fragments`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedFinding {
    pub id: String,
    pub build: String,
    /// Versión de la aplicación observada declarada al aprobar
    /// (`None` si no se declaró); distinta de `build`, que es la
    /// versión de Begira (BEG-053, AC#3).
    pub app_version: Option<String>,
    pub created_at_ms: u64,
    pub instance: String,
    pub journey: String,
    pub step_id: String,
    pub channel: String,
    /// Actor, medio y gesto observados, separados (BEG-088):
    /// viajan siempre en la procedencia exportada —no son un
    /// fragmento autorizable—, para que la regresión pueda
    /// repetir el mismo gesto sin re-derivar de `channel`.
    pub gesto_observado: ObservedGesture,
    pub silent: bool,
    /// Ids de marcas de evidencia presentes al guardar (procedencia;
    /// solo números, nunca su contenido).
    pub mark_ids: Vec<u64>,
    pub authorized_fragments: Vec<Fragment>,
    pub omitted_fragments: Vec<Fragment>,
    /// Líneas de pantalla candidatas que no entraron (0 si
    /// `pantalla` entró sin recorte; las perdidas por recorte si entró).
    pub pantalla_lineas_no_guardadas: usize,
    pub criterio: Option<String>,
    pub hechos: Option<FindingFacts>,
    pub hipotesis: Option<Vec<String>>,
    pub reproduccion: Option<Vec<String>>,
    pub marcas: Option<Vec<MarkSummary>>,
    /// Líneas de pantalla solo si `pantalla` fue autorizada.
    pub pantalla: Option<Vec<String>>,
    pub pantalla_truncada: bool,
}

/// Asamblea del hallazgo desde la previsualización: único camino de
/// creación. Exige una selección no vacía; cada fragmento no elegido
/// queda `None` y anotado como omitido. `screen_lines` solo se lee
/// si `pantalla` está autorizado.
pub fn assemble_finding(
    preview: &FindingPreview,
    authorized: &[Fragment],
    instance: &str,
    marks: &[MarkSummary],
    screen_lines: &[String],
    created_at_ms: u64,
) -> Result<SavedFinding, FindingError> {
    if authorized.is_empty() {
        return Err(FindingError::EmptySelection);
    }
    let omitted: Vec<Fragment> = ALL_FRAGMENTS
        .iter()
        .copied()
        .filter(|f| !authorized.contains(f))
        .collect();
    let has = |f: Fragment| authorized.contains(&f);
    let (pantalla, pantalla_truncada, pantalla_lineas_no_guardadas) = if has(Fragment::Pantalla) {
        let (kept, truncated) = capture_pantalla(screen_lines);
        // Líneas no retenidas (tope o vacías finales descartadas); el
        // recorte por caracteres dentro de una línea retenida lo
        // declara `pantalla_truncada`, no este conteo.
        let no_guardadas = screen_lines.len().saturating_sub(kept.len());
        (Some(kept), truncated, no_guardadas)
    } else {
        (None, false, screen_lines.len())
    };
    Ok(SavedFinding {
        id: generate_finding_id(),
        build: preview.build.clone(),
        app_version: preview.app_version.clone(),
        created_at_ms,
        instance: instance.to_string(),
        journey: preview.journey.clone(),
        step_id: preview.step_id.clone(),
        channel: preview.channel.clone(),
        gesto_observado: preview.gesto_observado,
        silent: preview.silent,
        mark_ids: marks.iter().map(|m| m.mark_id).collect(),
        authorized_fragments: authorized.to_vec(),
        omitted_fragments: omitted,
        pantalla_lineas_no_guardadas,
        criterio: has(Fragment::Criterio).then(|| preview.criterio.clone()),
        hechos: has(Fragment::Hechos).then(|| preview.hechos.clone()),
        hipotesis: has(Fragment::Hipotesis).then(|| preview.hipotesis_pendientes.clone()),
        reproduccion: has(Fragment::Reproduccion).then(|| preview.reproduccion.clone()),
        marcas: has(Fragment::Marcas).then(|| marks.to_vec()),
        pantalla,
        pantalla_truncada,
    })
}

fn opt_string_json(value: &Option<String>) -> String {
    match value {
        Some(v) => json_string(v),
        None => "null".to_string(),
    }
}

fn u64s_json(values: &[u64]) -> String {
    let parts: Vec<String> = values.iter().map(|v| v.to_string()).collect();
    format!("[{}]", parts.join(","))
}

impl SavedFinding {
    pub fn con_pantalla_autorizada(&self) -> bool {
        self.pantalla.is_some()
    }

    /// JSON único del hallazgo: es a la vez el formato persistido y
    /// la exportación JSON. Mantiene identidad y procedencia, omite
    /// lo no autorizado (`null` por fragmento) y declara que el
    /// informe es local y no se ha publicado nada. La pantalla, si
    /// entró, va marcada como contenido autorizado por la persona.
    pub fn to_json(&self) -> String {
        let criterio = opt_string_json(&self.criterio);
        let hechos = match &self.hechos {
            Some(h) => h.to_json(),
            None => "null".to_string(),
        };
        let hipotesis = match &self.hipotesis {
            Some(v) => strings_json(v),
            None => "null".to_string(),
        };
        let reproduccion = match &self.reproduccion {
            Some(v) => strings_json(v),
            None => "null".to_string(),
        };
        let marcas = match &self.marcas {
            Some(v) => {
                let parts: Vec<String> = v.iter().map(|m| m.to_json()).collect();
                format!("[{}]", parts.join(","))
            }
            None => "null".to_string(),
        };
        let pantalla = match &self.pantalla {
            Some(lines) => format!(
                "{{\"autorizado_por_la_persona\":true,\"lineas\":{},\"truncada\":{}}}",
                strings_json(lines),
                self.pantalla_truncada
            ),
            None => "null".to_string(),
        };
        let app_version = match &self.app_version {
            Some(v) => json_string(v),
            None => "null".to_string(),
        };
        let (actor, medio, gesto) = self.gesto_observado.fields_json();
        format!(
            "{{\"schema\":{},\"id\":{},\"build\":{},\"begira_version\":{},\"app_version\":{},\"created_at_ms\":{},\"instance\":{},\"journey\":{},\"step_id\":{},\"channel\":{},\"actor\":{},\"medio\":{},\"gesto\":{},\"silent\":{},\"mark_ids\":{},\"authorized_fragments\":{},\"omitted_fragments\":{},\"pantalla_lineas_no_guardadas\":{},\"criterio\":{},\"hechos\":{},\"hipotesis\":{},\"reproduccion\":{},\"marcas\":{},\"pantalla\":{},\"informe_local\":true,\"publicado\":false,\"tareas_abiertas\":false}}",
            json_string(SCHEMA),
            json_string(&self.id),
            json_string(&self.build),
            json_string(&self.build),
            app_version,
            self.created_at_ms,
            json_string(&self.instance),
            json_string(&self.journey),
            json_string(&self.step_id),
            json_string(&self.channel),
            actor,
            medio,
            gesto,
            self.silent,
            u64s_json(&self.mark_ids),
            fragments_json(&self.authorized_fragments),
            fragments_json(&self.omitted_fragments),
            self.pantalla_lineas_no_guardadas,
            criterio,
            hechos,
            hipotesis,
            reproduccion,
            marcas,
            pantalla,
        )
    }

    /// Resumen para listados: identidad y metadatos de fragmentos,
    /// nunca contenido (ni siquiera el autorizado).
    pub fn summary_json(&self) -> String {
        let app_version = match &self.app_version {
            Some(v) => json_string(v),
            None => "null".to_string(),
        };
        let (actor, medio, gesto) = self.gesto_observado.fields_json();
        format!(
            "{{\"id\":{},\"build\":{},\"begira_version\":{},\"app_version\":{},\"created_at_ms\":{},\"journey\":{},\"step_id\":{},\"channel\":{},\"actor\":{},\"medio\":{},\"gesto\":{},\"authorized_fragments\":{},\"con_pantalla_autorizada\":{}}}",
            json_string(&self.id),
            json_string(&self.build),
            json_string(&self.build),
            app_version,
            self.created_at_ms,
            json_string(&self.journey),
            json_string(&self.step_id),
            json_string(&self.channel),
            actor,
            medio,
            gesto,
            fragments_json(&self.authorized_fragments),
            self.con_pantalla_autorizada(),
        )
    }

    /// Informe Markdown del hallazgo guardado: misma identidad y
    /// procedencia que el JSON, con los fragmentos no autorizados
    /// declarados como omitidos y la pantalla, solo si fue
    /// autorizada, bajo un encabezado de contenido autorizado.
    pub fn to_markdown(&self) -> String {
        let names = |fs: &[Fragment]| {
            fs.iter()
                .map(|f| f.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut out = String::new();
        out.push_str(&format!("# Hallazgo {}\n\n", self.id));
        out.push_str(&format!("- Versión de Begira: {}\n", self.build));
        match &self.app_version {
            Some(v) => out.push_str(&format!("- Versión de la aplicación: {v}\n")),
            None => out.push_str("- Versión de la aplicación: sin declarar\n"),
        }
        out.push_str(&format!("- Caso: {}\n", self.journey));
        out.push_str(&format!("- Paso: {}\n", self.step_id));
        out.push_str(&format!("- Canal: {}\n", self.channel));
        out.push_str(&format!(
            "- Actor del gesto observado: {}\n",
            self.gesto_observado.actor.as_str()
        ));
        out.push_str(&format!(
            "- Medio del gesto observado: {}\n",
            self.gesto_observado.medio.as_str()
        ));
        out.push_str(&format!(
            "- Gesto observado: {}\n",
            self.gesto_observado
                .gesto
                .map(|g| g.as_str())
                .unwrap_or("sin_gesto_observado")
        ));
        out.push_str(&format!("- Creado (ms unix): {}\n", self.created_at_ms));
        out.push_str(&format!("- Instancia: {}\n", self.instance));
        // BEG-108 (AC1): la exportación declara su procedencia;
        // sin versión del sujeto declarada se publica parcial
        // con motivo, nunca inventada.
        let verdict = validate_provenance(self);
        if verdict.completa() {
            out.push_str("- Procedencia de la exportación: completa\n");
        } else if verdict.invalida() {
            out.push_str(&format!(
                "- Procedencia de la exportación: invalida (motivos: {})\n",
                verdict.motivos.join(", ")
            ));
        } else {
            out.push_str(&format!(
                "- Procedencia de la exportación: parcial (motivos: {})\n",
                verdict.avisos.join(", ")
            ));
        }
        if self.mark_ids.is_empty() {
            out.push_str("- Marcas de evidencia al guardar: ninguna\n");
        } else {
            let ids: Vec<String> = self.mark_ids.iter().map(|n| n.to_string()).collect();
            out.push_str(&format!("- Marcas de evidencia al guardar: {}\n", ids.join(", ")));
        }
        out.push_str(&format!("- Fragmentos autorizados: {}\n", names(&self.authorized_fragments)));
        if self.omitted_fragments.is_empty() {
            out.push_str("- Fragmentos omitidos: ninguno\n");
        } else {
            out.push_str(&format!("- Fragmentos omitidos: {}\n", names(&self.omitted_fragments)));
        }
        out.push_str("\n## Criterio\n\n");
        match &self.criterio {
            Some(c) => out.push_str(&format!("{c}\n")),
            None => out.push_str("No autorizado: omitido.\n"),
        }
        out.push_str("\n## Hechos registrados\n\n");
        match &self.hechos {
            Some(h) => {
                out.push_str(&format!("- Resultado: {}\n", h.outcome));
                out.push_str(&format!("- Canal: {}\n", h.channel));
                match &h.attribution {
                    Some(a) => out.push_str(&format!("- Atribución: {a}\n")),
                    None => out.push_str("- Atribución: sin acreditar\n"),
                }
                out.push_str(&format!("- Motivo: {}\n", h.reason));
                out.push_str(&format!("- Evidencia presente: {}\n", h.evidence_present.join(", ")));
                out.push_str(&format!("- Pistas emitidas: {}\n", h.hints_emitted));
                out.push_str(&format!("- Acciones emitidas: {}\n", h.actions_emitted));
                out.push_str(&format!("- Ayuda bloqueada (silencio): {}\n", h.blocked_help_requests));
            }
            None => out.push_str("No autorizado: omitido.\n"),
        }
        out.push_str("\n## Hipótesis pendientes\n\n");
        match &self.hipotesis {
            Some(v) if !v.is_empty() => {
                for h in v {
                    out.push_str(&format!("- {h}\n"));
                }
            }
            Some(_) => out.push_str("- Ninguna abierta: el paso acreditó su condición.\n"),
            None => out.push_str("No autorizado: omitido.\n"),
        }
        out.push_str("\n## Reproducción\n\n");
        match &self.reproduccion {
            Some(v) => {
                for (i, s) in v.iter().enumerate() {
                    out.push_str(&format!("{}. {}\n", i + 1, s));
                }
            }
            None => out.push_str("No autorizado: omitido.\n"),
        }
        out.push_str("\n## Marcas de evidencia\n\n");
        match &self.marcas {
            Some(v) if !v.is_empty() => {
                for m in v {
                    out.push_str(&format!(
                        "- marca {} (congelada en {} ms): {} hechos, {} descartados, completa: {}\n",
                        m.mark_id, m.frozen_at_ms, m.fact_count, m.dropped_facts, m.complete
                    ));
                }
            }
            Some(_) => out.push_str("Sin marcas congeladas al guardar.\n"),
            None => out.push_str("No autorizado: omitido.\n"),
        }
        match &self.pantalla {
            Some(lines) => {
                out.push_str("\n## Pantalla (contenido autorizado por la persona)\n\n");
                out.push_str("La persona autorizó expresamente guardar estas líneas al crear el hallazgo.\n\n```text\n");
                for line in lines {
                    out.push_str(&line.replace("```", "'''"));
                    out.push('\n');
                }
                out.push_str("```\n");
            }
            None => {
                out.push_str("\n## Pantalla\n\n");
                out.push_str(&format!(
                    "No autorizada: omitida ({} líneas no guardadas).\n",
                    self.pantalla_lineas_no_guardadas
                ));
            }
        }
        out.push_str("\n---\nInforme local generado por Begira. No se ha publicado ni se ha abierto ninguna tarea.\n");
        out
    }

    /// Reconstruye el hallazgo desde su JSON persistido. Solo se
    /// acepta el esquema propio ([`SCHEMA`]) con identidad válida;
    /// cualquier otra cosa es un fichero corrupto, nunca un hallazgo
    /// parcial en silencio.
    pub fn from_json(text: &str) -> Result<SavedFinding, FindingError> {
        let value = parse_json(text).map_err(|_| FindingError::Corrupt)?;
        let obj = value.as_object().ok_or(FindingError::Corrupt)?;
        if jstr(obj, "schema").as_deref() != Some(SCHEMA) {
            return Err(FindingError::Corrupt);
        }
        let id = jstr(obj, "id").ok_or(FindingError::Corrupt)?;
        if !valid_finding_id(&id) {
            return Err(FindingError::Corrupt);
        }
        let authorized = jfragments(obj, "authorized_fragments").ok_or(FindingError::Corrupt)?;
        let omitted = jfragments(obj, "omitted_fragments").ok_or(FindingError::Corrupt)?;
        let pantalla_obj = match jget(obj, "pantalla") {
            Some(Json::Null) | None => None,
            Some(Json::Obj(p)) => Some((
                jstrs(p, "lineas").ok_or(FindingError::Corrupt)?,
                jbool(p, "truncada").unwrap_or(false),
            )),
            Some(_) => return Err(FindingError::Corrupt),
        };
        let (pantalla, pantalla_truncada) = match pantalla_obj {
            Some((lines, truncada)) => (Some(lines), truncada),
            None => (None, false),
        };
        let channel = jstr(obj, "channel").ok_or(FindingError::Corrupt)?;
        // BEG-088: los tres ejes del gesto observado viajan
        // explícitos en los ficheros nuevos. Los anteriores a
        // BEG-088 no los traen y se derivan de `channel` con la
        // regla única de [`ObservedGesture::from_channel_str`];
        // un eje presente pero fuera del vocabulario es corrupto.
        let gesto_observado = match (jget(obj, "actor"), jget(obj, "medio"), jget(obj, "gesto")) {
            (None, None, None) => ObservedGesture::from_channel_str(&channel),
            (Some(Json::Str(a)), Some(Json::Str(m)), g) => {
                let actor =
                    Channel::parse_actor(a).ok_or(FindingError::Corrupt)?;
                let medio =
                    Medium::parse(m).ok_or(FindingError::Corrupt)?;
                let gesto = match g {
                    Some(Json::Null) => None,
                    Some(Json::Str(s)) => {
                        Some(Gesture::parse(s).ok_or(FindingError::Corrupt)?)
                    }
                    _ => return Err(FindingError::Corrupt),
                };
                ObservedGesture {
                    actor,
                    medio,
                    gesto,
                }
            }
            _ => return Err(FindingError::Corrupt),
        };
        Ok(SavedFinding {
            id,
            build: jstr(obj, "build").ok_or(FindingError::Corrupt)?,
            // BEG-053: los ficheros anteriores a la distinción de
            // versiones no traen `app_version` y cargan como «sin
            // declarar», nunca como corruptos.
            app_version: jopt_str(obj, "app_version")?,
            created_at_ms: ju64(obj, "created_at_ms").ok_or(FindingError::Corrupt)?,
            instance: jstr(obj, "instance").ok_or(FindingError::Corrupt)?,
            journey: jstr(obj, "journey").ok_or(FindingError::Corrupt)?,
            step_id: jstr(obj, "step_id").ok_or(FindingError::Corrupt)?,
            channel,
            gesto_observado,
            silent: jbool(obj, "silent").ok_or(FindingError::Corrupt)?,
            mark_ids: ju64s(obj, "mark_ids").ok_or(FindingError::Corrupt)?,
            authorized_fragments: authorized,
            omitted_fragments: omitted,
            pantalla_lineas_no_guardadas: ju64(obj, "pantalla_lineas_no_guardadas")
                .ok_or(FindingError::Corrupt)? as usize,
            criterio: jopt_str(obj, "criterio")?,
            hechos: jhechos(obj)?,
            hipotesis: jopt_strs(obj, "hipotesis")?,
            reproduccion: jopt_strs(obj, "reproduccion")?,
            marcas: jmarcas(obj)?,
            pantalla,
            pantalla_truncada,
        })
    }
}

/// Veredicto de procedencia completa de una evidencia exportada
/// (BEG-108): objeto **separado** del artefacto —validar jamás
/// reescribe el JSON original (AC3)—.
///
/// - `veredicto() == "completa"`: actor, canal, versión del
///   sujeto e instante presentes, válidos y coherentes (AC1).
/// - `"parcial"`: falta un dato declarable que no se inventa
///   (la versión del sujeto no declarada o la `begira_version`
///   ausente); la exportación lo declara con motivo (AC1).
/// - `"invalida"`: procedencia contradictoria o ausente en el
///   núcleo (actor, canal o instante); al importar o
///   reproducir el hecho queda invalidado y declarado, nunca
///   completado por deducción (AC2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProvenanceVerdict {
    pub id: Option<String>,
    /// Motivos invalidantes (vocabulario cerrado de códigos).
    pub motivos: Vec<&'static str>,
    /// Motivos de parcialidad (vocabulario cerrado de códigos).
    pub avisos: Vec<&'static str>,
}

impl ProvenanceVerdict {
    pub fn veredicto(&self) -> &'static str {
        if !self.motivos.is_empty() {
            "invalida"
        } else if !self.avisos.is_empty() {
            "parcial"
        } else {
            "completa"
        }
    }

    pub fn completa(&self) -> bool {
        self.motivos.is_empty() && self.avisos.is_empty()
    }

    pub fn invalida(&self) -> bool {
        !self.motivos.is_empty()
    }

    /// JSON del veredicto, por separado del artefacto validado:
    /// incluye siempre `"artefacto_intacto":true` porque esta
    /// validación no escribe nada (AC3).
    pub fn to_json(&self) -> String {
        let id = match &self.id {
            Some(v) => json_string(v),
            None => "null".to_string(),
        };
        format!(
            "{{\"schema\":\"begira.procedencia/1\",\"id\":{},\"veredicto\":{},\"completa\":{},\"motivos\":{},\"avisos\":{},\"artefacto_intacto\":true}}",
            id,
            json_string(self.veredicto()),
            self.completa(),
            strings_json_ref(self.motivos.iter().copied()),
            strings_json_ref(self.avisos.iter().copied()),
        )
    }
}

fn strings_json_ref<'a>(values: impl Iterator<Item = &'a str>) -> String {
    let parts: Vec<String> = values.map(json_string).collect();
    format!("[{}]", parts.join(","))
}

/// ¿Está `channel` en el vocabulario histórico del que
/// [`ObservedGesture::from_channel_str`] deriva los ejes? Un
/// canal fuera de este conjunto no aporta gesto alguno: se
/// declara no reconocido, nunca derivado a `uncertain` en
/// silencio a efectos de veredicto (BEG-108).
fn channel_recognized(channel: &str) -> bool {
    matches!(
        channel,
        "operator"
            | "terminal"
            | "agent"
            | "uncertain"
            | "teclado"
            | "keyboard"
            | "raton"
            | "mouse"
            | "agente"
            | "lector"
            | "reader"
            | "screen_reader"
            | "screen-reader"
    )
}

/// Valida la procedencia de un hallazgo ya construido (lado de
/// exportación): ejes tipados válidos por construcción, así que
/// aquí mandan la coherencia canal↔ejes, el canal de los hechos,
/// el instante y que la versión del sujeto esté declarada.
pub fn validate_provenance(finding: &SavedFinding) -> ProvenanceVerdict {
    let mut motivos: Vec<&'static str> = Vec::new();
    let mut avisos: Vec<&'static str> = Vec::new();
    if finding.build.trim().is_empty() {
        motivos.push("build_ausente");
    }
    if !channel_recognized(&finding.channel) {
        motivos.push("canal_no_reconocido");
    } else if ObservedGesture::from_channel_str(&finding.channel) != finding.gesto_observado {
        motivos.push("canal_no_coincide_con_actor_medio_gesto");
    }
    if finding.created_at_ms == 0 {
        motivos.push("instante_ausente");
    }
    match &finding.app_version {
        Some(v) if !v.trim().is_empty() => {}
        _ => avisos.push("version_del_sujeto_no_declarada"),
    }
    if let Some(hechos) = &finding.hechos {
        if hechos.channel != finding.channel {
            motivos.push("hechos_canal_no_coincide");
        }
    }
    ProvenanceVerdict {
        id: Some(finding.id.clone()),
        motivos,
        avisos,
    }
}

/// Valida la procedencia de un artefacto JSON tal cual está
/// escrito (lado de importación/reproducción): lee los campos
/// sin derivar nada —un eje ausente no se completa desde
/// `channel`, a diferencia de la carga legada de
/// [`SavedFinding::from_json`]— y nunca modifica el texto
/// recibido (AC3). Un artefacto irreconocible produce el
/// veredicto `invalida` con el motivo
/// `artefacto_no_reconocido`, nunca un error silencioso.
pub fn validate_provenance_json(text: &str) -> ProvenanceVerdict {
    let mut motivos: Vec<&'static str> = Vec::new();
    let mut avisos: Vec<&'static str> = Vec::new();
    let unrecognized = |id: Option<String>| ProvenanceVerdict {
        id,
        motivos: vec!["artefacto_no_reconocido"],
        avisos: Vec::new(),
    };
    let Ok(value) = parse_json(text) else {
        return unrecognized(None);
    };
    let Some(obj) = value.as_object() else {
        return unrecognized(None);
    };
    if jstr(obj, "schema").as_deref() != Some(SCHEMA) {
        return unrecognized(jstr(obj, "id"));
    }
    let id = jstr(obj, "id");
    match &id {
        Some(v) if valid_finding_id(v) => {}
        Some(_) => motivos.push("identidad_no_reconocida"),
        None => motivos.push("identidad_ausente"),
    }
    let build = jstr(obj, "build");
    match &build {
        Some(v) if !v.trim().is_empty() => {}
        _ => motivos.push("build_ausente"),
    }
    match jget(obj, "begira_version") {
        None | Some(Json::Null) => avisos.push("begira_version_ausente"),
        Some(Json::Str(v)) => {
            if let Some(b) = &build {
                if v != b {
                    motivos.push("begira_version_no_coincide");
                }
            }
        }
        Some(_) => motivos.push("begira_version_no_reconocida"),
    }
    match jget(obj, "app_version") {
        None | Some(Json::Null) => avisos.push("version_del_sujeto_no_declarada"),
        Some(Json::Str(v)) if !v.trim().is_empty() => {}
        Some(Json::Str(_)) => avisos.push("version_del_sujeto_no_declarada"),
        Some(_) => motivos.push("version_del_sujeto_no_reconocida"),
    }
    match ju64(obj, "created_at_ms") {
        Some(n) if n > 0 => {}
        _ => motivos.push("instante_ausente"),
    }
    let channel = jstr(obj, "channel");
    let channel_ok = match &channel {
        Some(c) if channel_recognized(c) => true,
        Some(_) => {
            motivos.push("canal_no_reconocido");
            false
        }
        None => {
            motivos.push("canal_ausente");
            false
        }
    };
    let actor = match jget(obj, "actor") {
        None | Some(Json::Null) => {
            motivos.push("actor_ausente");
            None
        }
        Some(Json::Str(a)) => match Channel::parse_actor(a) {
            Some(v) => Some(v),
            None => {
                motivos.push("actor_fuera_de_vocabulario");
                None
            }
        },
        Some(_) => {
            motivos.push("actor_fuera_de_vocabulario");
            None
        }
    };
    let medio = match jget(obj, "medio") {
        None | Some(Json::Null) => {
            motivos.push("medio_ausente");
            None
        }
        Some(Json::Str(m)) => match Medium::parse(m) {
            Some(v) => Some(v),
            None => {
                motivos.push("medio_fuera_de_vocabulario");
                None
            }
        },
        Some(_) => {
            motivos.push("medio_fuera_de_vocabulario");
            None
        }
    };
    // `gesto: null` explícito es «sin gesto observado», declarado
    // y válido; la clave ausente no se deduce de `channel`.
    let gesto = match jget(obj, "gesto") {
        None => {
            motivos.push("gesto_ausente");
            None
        }
        Some(Json::Null) => Some(None),
        Some(Json::Str(g)) => match Gesture::parse(g) {
            Some(v) => Some(Some(v)),
            None => {
                motivos.push("gesto_fuera_de_vocabulario");
                None
            }
        },
        Some(_) => {
            motivos.push("gesto_fuera_de_vocabulario");
            None
        }
    };
    if channel_ok {
        if let (Some(c), Some(a), Some(m), Some(g)) = (&channel, actor, medio, gesto) {
            let explicit = ObservedGesture {
                actor: a,
                medio: m,
                gesto: g,
            };
            if ObservedGesture::from_channel_str(c) != explicit {
                motivos.push("canal_no_coincide_con_actor_medio_gesto");
            }
        }
    }
    match jget(obj, "hechos") {
        Some(Json::Obj(h)) => match jstr(h, "channel") {
            Some(hc) => {
                if let Some(c) = &channel {
                    if hc != *c {
                        motivos.push("hechos_canal_no_coincide");
                    }
                }
            }
            None => motivos.push("hechos_sin_canal"),
        },
        Some(Json::Null) | None => {}
        Some(_) => motivos.push("hechos_no_reconocido"),
    }
    ProvenanceVerdict {
        id,
        motivos,
        avisos,
    }
}

// ── Acceso tipado al JSON propio (sin dependencias) ──

fn jget<'a>(obj: &'a [(String, Json)], key: &str) -> Option<&'a Json> {
    obj.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn jstr(obj: &[(String, Json)], key: &str) -> Option<String> {
    match jget(obj, key) {
        Some(Json::Str(s)) => Some(s.clone()),
        _ => None,
    }
}

fn jbool(obj: &[(String, Json)], key: &str) -> Option<bool> {
    match jget(obj, key) {
        Some(Json::Bool(b)) => Some(*b),
        _ => None,
    }
}

fn jnum_u64(value: &Json) -> Option<u64> {
    match value {
        Json::Num(n) if n.fract() == 0.0 && *n >= 0.0 && *n <= u64::MAX as f64 => Some(*n as u64),
        _ => None,
    }
}

fn ju64(obj: &[(String, Json)], key: &str) -> Option<u64> {
    jget(obj, key).and_then(jnum_u64)
}

fn ju64s(obj: &[(String, Json)], key: &str) -> Option<Vec<u64>> {
    match jget(obj, key) {
        Some(Json::Arr(items)) => items.iter().map(jnum_u64).collect(),
        _ => None,
    }
}

fn jstrs(obj: &[(String, Json)], key: &str) -> Option<Vec<String>> {
    match jget(obj, key) {
        Some(Json::Arr(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Json::Str(s) => out.push(s.clone()),
                    _ => return None,
                }
            }
            Some(out)
        }
        _ => None,
    }
}

fn jfragments(obj: &[(String, Json)], key: &str) -> Option<Vec<Fragment>> {
    jstrs(obj, key).and_then(|names| {
        let mut out = Vec::with_capacity(names.len());
        for name in &names {
            out.push(Fragment::parse(name)?);
        }
        Some(out)
    })
}

fn jopt_str(obj: &[(String, Json)], key: &str) -> Result<Option<String>, FindingError> {
    match jget(obj, key) {
        Some(Json::Null) | None => Ok(None),
        Some(Json::Str(s)) => Ok(Some(s.clone())),
        Some(_) => Err(FindingError::Corrupt),
    }
}

fn jopt_strs(obj: &[(String, Json)], key: &str) -> Result<Option<Vec<String>>, FindingError> {
    match jget(obj, key) {
        Some(Json::Null) | None => Ok(None),
        Some(Json::Arr(_)) => jstrs(obj, key).map(Some).ok_or(FindingError::Corrupt),
        Some(_) => Err(FindingError::Corrupt),
    }
}

fn jhechos(obj: &[(String, Json)]) -> Result<Option<FindingFacts>, FindingError> {
    let corrupt = || FindingError::Corrupt;
    match jget(obj, "hechos") {
        Some(Json::Null) | None => Ok(None),
        Some(Json::Obj(h)) => Ok(Some(FindingFacts {
            channel: jstr(h, "channel").ok_or_else(corrupt)?,
            outcome: jstr(h, "outcome").ok_or_else(corrupt)?,
            attribution: jopt_str(h, "attribution")?,
            reason: jstr(h, "reason").ok_or_else(corrupt)?,
            evidence_present: jstrs(h, "evidence_present").ok_or_else(corrupt)?,
            evidence_satisfied: match jget(h, "evidence_satisfied") {
                Some(Json::Null) | None => None,
                Some(Json::Bool(b)) => Some(*b),
                Some(_) => return Err(FindingError::Corrupt),
            },
            hints_emitted_before: match jget(h, "hints_emitted_before") {
                Some(Json::Null) | None => None,
                Some(v) => Some(jnum_u64(v).ok_or_else(corrupt)?),
            },
            hints_emitted: ju64(h, "hints_emitted").ok_or_else(corrupt)?,
            actions_emitted: ju64(h, "actions_emitted").ok_or_else(corrupt)?,
            blocked_help_requests: ju64(h, "blocked_help_requests").ok_or_else(corrupt)?,
            minimum_evidence_met: jbool(h, "minimum_evidence_met").ok_or_else(corrupt)?,
        })),
        Some(_) => Err(FindingError::Corrupt),
    }
}

fn jmarcas(obj: &[(String, Json)]) -> Result<Option<Vec<MarkSummary>>, FindingError> {
    let corrupt = || FindingError::Corrupt;
    match jget(obj, "marcas") {
        Some(Json::Null) | None => Ok(None),
        Some(Json::Arr(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let m = item.as_object().ok_or_else(corrupt)?;
                out.push(MarkSummary {
                    mark_id: ju64(m, "mark_id").ok_or_else(corrupt)?,
                    frozen_at_ms: ju64(m, "frozen_at_ms").ok_or_else(corrupt)?,
                    fact_count: ju64(m, "fact_count").ok_or_else(corrupt)? as usize,
                    dropped_facts: ju64(m, "dropped_facts").ok_or_else(corrupt)?,
                    complete: jbool(m, "complete").ok_or_else(corrupt)?,
                });
            }
            Ok(Some(out))
        }
        Some(_) => Err(FindingError::Corrupt),
    }
}

/// Presupuesto por defecto de intentos de reducción (BEG-136):
/// evaluaciones del predicado, incluida la verificación inicial de
/// que la secuencia original reproduce.
pub const MINIMIZE_DEFAULT_ATTEMPTS: usize = 512;
/// Techo declarado del presupuesto: por encima se rechaza en vez de
/// reducir sin cota.
pub const MINIMIZE_MAX_ATTEMPTS: usize = 10_000;

/// Error de la reducción a regresión mínima (BEG-136), cerrado y
/// declarado: nunca se reduce en silencio una secuencia que no
/// reproduce ni se supera el presupuesto sin decirlo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MinimizeError {
    /// Presupuesto cero: ni la verificación inicial cabe.
    EmptyBudget,
    /// Presupuesto por encima de [`MINIMIZE_MAX_ATTEMPTS`].
    BudgetTooLarge,
    /// `fragments` no tiene un elemento por ítem de la secuencia.
    LengthMismatch,
    /// La secuencia elegible original no reproduce el veredicto:
    /// no hay nada que minimizar (p. ej. una regla mutada ya la
    /// hace fallar, que es justo lo que una regresión debe notar).
    OriginalDoesNotReproduce,
}

impl MinimizeError {
    pub fn as_str(self) -> &'static str {
        match self {
            MinimizeError::EmptyBudget => "presupuesto_vacio",
            MinimizeError::BudgetTooLarge => "presupuesto_excesivo",
            MinimizeError::LengthMismatch => "longitudes_no_coinciden",
            MinimizeError::OriginalDoesNotReproduce => "original_no_reproduce",
        }
    }
}

/// Resultado de [`minimize_sequence`]: la secuencia reducida y la
/// contabilidad completa de su coste. `attempts` cuenta **toda**
/// evaluación del predicado, incluida la inicial, y siempre
/// `attempts == 1 + accepted_removals + rejected_removals`.
/// `one_minimal` solo es verdadero si una pasada entera terminó
/// sin aceptar ninguna eliminación dentro del presupuesto: es el
/// mínimo-1 alcanzado, no una promesa de mínimo global.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Minimized<T> {
    pub kept: Vec<T>,
    pub attempts: u64,
    pub accepted_removals: u64,
    pub rejected_removals: u64,
    /// Posiciones de la secuencia original descartadas antes de la
    /// primera evaluación por llevar un fragmento no aprobado:
    /// jamás llegaron al predicado ni al resultado.
    pub discarded_unapproved: Vec<usize>,
    pub budget_exhausted: bool,
    pub one_minimal: bool,
}

/// Fragmentos con contenido presente en un hallazgo, en el orden
/// del catálogo cerrado. `assemble_finding` garantiza que ninguno
/// falta a la autorización, pero un artefacto cargado puede traer
/// contenido sin autorizar: esta lectura lo declara.
pub fn fragmentos_con_contenido(finding: &SavedFinding) -> Vec<Fragment> {
    let has = |f: Fragment| match f {
        Fragment::Criterio => finding.criterio.is_some(),
        Fragment::Hechos => finding.hechos.is_some(),
        Fragment::Hipotesis => finding.hipotesis.is_some(),
        Fragment::Reproduccion => finding.reproduccion.is_some(),
        Fragment::Marcas => finding.marcas.is_some(),
        Fragment::Pantalla => finding.pantalla.is_some(),
    };
    ALL_FRAGMENTS.iter().copied().filter(|f| has(*f)).collect()
}

/// Fragmentos con contenido presente pero **no** en
/// `authorized_fragments` (BEG-136): el conjunto que jamás puede
/// entrar en una regresión reducida. Vacío en todo hallazgo
/// construido por [`assemble_finding`]; no vacío delata un
/// artefacto manipulado o cargado de otra procedencia.
pub fn fragmentos_no_aprobados(finding: &SavedFinding) -> Vec<Fragment> {
    fragmentos_con_contenido(finding)
        .into_iter()
        .filter(|f| !finding.authorized_fragments.contains(f))
        .collect()
}

/// Minimización voraz y determinista de una secuencia que
/// reproduce (BEG-136): elimina elementos de uno en uno en el
/// orden original, verificando **cada** candidato con
/// `reproduces`, y repite pasadas hasta que una pasada completa no
/// acepta ninguna eliminación (`one_minimal`) o se agota el
/// presupuesto de intentos (`budget_exhausted`, declarado en el
/// resultado, nunca silencioso). El predicado es de quien llama:
/// aquí no se reimplementa regla de producción alguna — en el
/// fixture BEG-105 es el replay semántico importado de
/// `reproducir_sesion.py` (BEG-114), en `reflex` el mismo
/// `replay`/`Engine` de producción (BEG-126)—.
///
/// `fragments[i]` declara el fragmento del elemento `i` (`None` =
/// elemento sin fragmento, siempre elegible, p. ej. un evento de
/// puerta o de regresión ya registrada). Los elementos con
/// `Some(f)` y `f` fuera de `approved` se descartan antes de la
/// primera evaluación — comprobado antes que la reproducción,
/// como el recorder de BEG-123 comprueba `Fragment::Marcas`
/// antes que la existencia — y sus posiciones vuelven en
/// `discarded_unapproved`. Reutiliza el catálogo cerrado
/// [`Fragment`] y su conjunto autorizado existente: no abre canal
/// de aprobación nuevo. Si la secuencia elegible no reproduce,
/// `Err(OriginalDoesNotReproduce)` y no se devuelve mínimo alguno.
pub fn minimize_sequence<T: Clone>(
    items: &[T],
    fragments: &[Option<Fragment>],
    approved: &[Fragment],
    max_attempts: usize,
    reproduces: &mut dyn FnMut(&[T]) -> bool,
) -> Result<Minimized<T>, MinimizeError> {
    if max_attempts == 0 {
        return Err(MinimizeError::EmptyBudget);
    }
    if max_attempts > MINIMIZE_MAX_ATTEMPTS {
        return Err(MinimizeError::BudgetTooLarge);
    }
    if fragments.len() != items.len() {
        return Err(MinimizeError::LengthMismatch);
    }
    let mut discarded_unapproved: Vec<usize> = Vec::new();
    let mut kept: Vec<T> = Vec::new();
    for (idx, (item, fragment)) in items.iter().zip(fragments.iter()).enumerate() {
        match fragment {
            Some(f) if !approved.contains(f) => discarded_unapproved.push(idx),
            _ => kept.push(item.clone()),
        }
    }
    let mut attempts: u64 = 1;
    if !reproduces(&kept) {
        return Err(MinimizeError::OriginalDoesNotReproduce);
    }
    let mut accepted_removals: u64 = 0;
    let mut rejected_removals: u64 = 0;
    let mut budget_exhausted = false;
    let mut one_minimal = false;
    'passes: loop {
        let mut accepted_this_pass: u64 = 0;
        let mut i: usize = 0;
        while i < kept.len() {
            if attempts >= max_attempts as u64 {
                budget_exhausted = true;
                break 'passes;
            }
            let mut trial: Vec<T> = kept.clone();
            trial.remove(i);
            attempts += 1;
            if reproduces(&trial) {
                kept = trial;
                accepted_removals += 1;
                accepted_this_pass += 1;
            } else {
                rejected_removals += 1;
                i += 1;
            }
        }
        if accepted_this_pass == 0 {
            one_minimal = true;
            break;
        }
    }
    Ok(Minimized {
        kept,
        attempts,
        accepted_removals,
        rejected_removals,
        discarded_unapproved,
        budget_exhausted,
        one_minimal,
    })
}

/// Almacén local de hallazgos: un directorio, un fichero
/// `<identidad>.json` por hallazgo (`0600`, escritura por renombre
/// desde un temporal del mismo directorio). Sin índice compartido:
/// borrar un hallazgo toca solo su fichero y no puede alterar a los
/// demás; listar lee cada fichero por separado y cuenta los que no
/// se reconocen como corruptos en vez de romper el listado.
pub struct FindingStore {
    dir: PathBuf,
}

impl FindingStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        let _ = std::fs::create_dir_all(&dir);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(
                &dir,
                std::fs::Permissions::from_mode(0o700),
            );
        }
        Self { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path_for(&self, id: &str) -> Result<PathBuf, FindingError> {
        if !valid_finding_id(id) {
            return Err(FindingError::InvalidId);
        }
        Ok(self.dir.join(format!("{id}.json")))
    }

    /// Persiste el hallazgo en su propio fichero. La escritura va a
    /// un temporal del mismo directorio y se renombra: un corte a
    /// mitad nunca deja un `.json` a medias legible como hallazgo.
    pub fn save(&self, finding: &SavedFinding) -> Result<(), FindingError> {
        let path = self.path_for(&finding.id)?;
        let tmp = self.dir.join(format!("{}.tmp", finding.id));
        std::fs::write(&tmp, format!("{}\n", finding.to_json()))
            .map_err(|e| FindingError::Io(e.to_string()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(&tmp, &path).map_err(|e| FindingError::Io(e.to_string()))
    }

    /// Recupera un hallazgo por identidad (tras reiniciar el
    /// proceso, leyendo su fichero intacto).
    pub fn get(&self, id: &str) -> Result<SavedFinding, FindingError> {
        let path = self.path_for(id)?;
        let text = std::fs::read_to_string(&path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                FindingError::NotFound(id.to_string())
            } else {
                FindingError::Io(e.to_string())
            }
        })?;
        SavedFinding::from_json(&text)
    }

    /// Texto crudo del artefacto persistido, sin parsear
    /// (BEG-108): la validación de procedencia de importación
    /// lo juzga tal cual está escrito; leerlo jamás lo altera.
    pub fn read_artefact(&self, id: &str) -> Result<String, FindingError> {
        let path = self.path_for(id)?;
        std::fs::read_to_string(&path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                FindingError::NotFound(id.to_string())
            } else {
                FindingError::Io(e.to_string())
            }
        })
    }

    /// Borra solo el hallazgo indicado. `Ok(false)` si no existía:
    /// borrar dos veces no es un éxito silencioso.
    pub fn delete(&self, id: &str) -> Result<bool, FindingError> {
        let path = self.path_for(id)?;
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(FindingError::Io(e.to_string())),
        }
    }

    /// Todos los hallazgos del directorio, ordenados por creación e
    /// identidad, más el conteo de ficheros no reconocidos. Cada
    /// fichero va por separado: uno corrupto no oculta a los demás.
    pub fn load_all(&self) -> Result<(Vec<SavedFinding>, usize), FindingError> {
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Vec::new(), 0)),
            Err(e) => return Err(FindingError::Io(e.to_string())),
        };
        let mut names: Vec<String> = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| FindingError::Io(e.to_string()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("finding-") && name.ends_with(".json") {
                names.push(name);
            }
        }
        names.sort();
        let mut findings = Vec::new();
        let mut corrupt = 0usize;
        for name in names {
            let id = &name[..name.len() - ".json".len()];
            match self.get(id) {
                Ok(f) => findings.push(f),
                Err(_) => corrupt += 1,
            }
        }
        findings.sort_by(|a, b| {
            a.created_at_ms
                .cmp(&b.created_at_ms)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok((findings, corrupt))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uat::{
        Attribution, CaseDef, CaseStep, Channel, ChannelReport, EvidenceKind, StepOutcome,
        UatRecord,
    };

    const SENTINEL: &str = "BEG025-SENTINEL-9f27c1-no-autorizado";
    const PROJ_MARKER: &str = "PROJ-CRITERIO-MARKER-41";
    const PROJ: &str = "/tmp/begira-findings-test/proyecto";

    fn report() -> UatReport {
        let case = CaseDef {
            journey: "locate-project".to_string(),
            objective: format!("Acreditar el recorrido en {PROJ_MARKER}"),
            channel: Channel::Operator,
            steps: vec![
                CaseStep {
                    id: "confirm-folder",
                    channel: Channel::Operator,
                    condition: format!("la pantalla muestra {PROJ}"),
                },
                CaseStep {
                    id: "confirm-manifest",
                    channel: Channel::Operator,
                    condition: "la pantalla muestra Cargo.toml".to_string(),
                },
            ],
            min_evidence: vec![EvidenceKind::Screen],
            silent: false,
        };
        UatReport {
            case,
            status: "active".to_string(),
            steps: vec![
                StepOutcome {
                    step_id: "confirm-folder",
                    channel: Channel::Operator,
                    outcome: OutcomeKind::Failure,
                    attribution: Some(Attribution::Autonomous),
                    reason: "screen_contradicts_condition".to_string(),
                    gesto_observado: ObservedGesture::from_uat_channel(Channel::Operator),
                },
                StepOutcome {
                    step_id: "confirm-manifest",
                    channel: Channel::Operator,
                    outcome: OutcomeKind::NoEvidence,
                    attribution: None,
                    reason: "no_evidence".to_string(),
                    gesto_observado: ObservedGesture::from_uat_channel(Channel::Operator),
                },
            ],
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
                steps: vec!["confirm-folder", "confirm-manifest"],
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
            "salida normal del comando".to_string(),
            format!("valor de pantalla {SENTINEL}"),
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

    fn select(fragments: &[Fragment]) -> Vec<Fragment> {
        fragments.to_vec()
    }

    #[test]
    fn preview_shows_step_channel_build_criterion_facts_hypotheses_reproduction() {
        let p = build_preview(&report(), Some("confirm-folder"), BUILD, None, &marks(), &screen_lines()).unwrap();
        let json = p.to_json();
        assert!(json.contains("\"step_id\":\"confirm-folder\""), "{json}");
        assert!(json.contains("\"channel\":\"operator\""), "{json}");
        assert!(json.contains(&format!("\"build\":\"{BUILD}\"")), "{json}");
        assert!(json.contains("la pantalla muestra"), "criterio: {json}");
        assert!(json.contains("\"outcome\":\"failure\""), "hechos: {json}");
        assert!(json.contains("\"attribution\":\"autonomous\""), "{json}");
        assert!(
            json.contains("\"hipotesis_pendientes\":[\"condition_contradicted_unconfirmed\"]"),
            "{json}"
        );
        assert!(json.contains("Recorrer los pasos en orden"), "reproducción: {json}");
        assert!(json.contains("\"fragmentos_disponibles\""), "{json}");
        assert!(json.contains("\"contiene_texto_libre\":true"), "solo pantalla: {json}");
        assert_eq!(p.mark_count, 1);
        assert_eq!(p.pantalla_lineas, 3);
        // La previsualización jamás incluye el texto de pantalla.
        assert!(!json.contains(SENTINEL), "la preview no filtra pantalla: {json}");
        // Paso desconocido: error declarado.
        assert_eq!(
            build_preview(&report(), Some("no-existe"), BUILD, None, &[], &[]).unwrap_err(),
            PreviewError::UnknownStep
        );
        // Sin paso: el primero que no es éxito.
        let auto = build_preview(&report(), None, BUILD, None, &[], &[]).unwrap();
        assert_eq!(auto.step_id, "confirm-folder");
    }

    #[test]
    fn fragment_list_is_closed_and_empty_selects_nothing() {
        assert_eq!(
            parse_fragment_list("hechos,pantalla").unwrap(),
            vec![Fragment::Hechos, Fragment::Pantalla]
        );
        assert_eq!(
            parse_fragment_list("hechos,hechos").unwrap(),
            vec![Fragment::Hechos]
        );
        assert!(parse_fragment_list("").is_err(), "sin elección = error");
        assert!(parse_fragment_list("hechos,otra-cosa").is_err());
        assert!(parse_fragment_list("pantalla ").is_err(), "sin espacios tolerados");
        let p = build_preview(&report(), None, BUILD, None, &[], &[]).unwrap();
        assert_eq!(
            assemble_finding(&p, &[], "inst-1", &marks(), &screen_lines(), 1).unwrap_err(),
            FindingError::EmptySelection,
            "guardar sin elección explícita no crea hallazgo"
        );
    }

    #[test]
    fn unauthorized_sentinel_never_reaches_exports_list_or_disk() {
        let p = build_preview(&report(), Some("confirm-folder"), BUILD, None, &marks(), &screen_lines()).unwrap();
        let auth = select(&[Fragment::Hechos, Fragment::Hipotesis, Fragment::Reproduccion, Fragment::Marcas]);
        let f = assemble_finding(&p, &auth, "inst-1", &marks(), &screen_lines(), 1_700_000_000_000).unwrap();
        let json = f.to_json();
        let md = f.to_markdown();
        let summary = f.summary_json();
        for (label, text) in [("json", &json), ("markdown", &md), ("resumen", &summary)] {
            assert!(!text.contains(SENTINEL), "centinela en {label}: {text}");
            assert!(!text.contains(PROJ_MARKER), "criterio no autorizado en {label}: {text}");
        }
        assert!(json.contains("\"pantalla\":null"), "{json}");
        assert!(json.contains("\"criterio\":null"), "recorte excluido: {json}");
        assert!(json.contains("\"publicado\":false"), "{json}");
        assert!(json.contains("\"tareas_abiertas\":false"), "{json}");
        assert!(json.contains("\"omitted_fragments\":[\"criterio\",\"pantalla\"]"), "{json}");
        assert!(json.contains("\"mark_ids\":[7]"), "procedencia: {json}");
        assert!(md.contains("No autorizado: omitido"), "{md}");
        assert!(md.contains("No se ha publicado ni se ha abierto ninguna tarea"), "{md}");
        // El fichero persistido tampoco lo contiene; al recargar
        // (reinicio del almacén) el recorte sigue excluido.
        let dir = std::env::temp_dir().join(format!("begira-findings-unit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let reopened = FindingStore::new(&dir);
        reopened.save(&f).unwrap();
        let on_disk = std::fs::read_to_string(dir.join(format!("{}.json", f.id))).unwrap();
        assert!(!on_disk.contains(SENTINEL), "centinela en disco: {on_disk}");
        assert!(!on_disk.contains(PROJ_MARKER), "criterio excluido en disco");
        let loaded = reopened.get(&f.id).unwrap();
        assert_eq!(loaded, f, "ida y vuelta tras reinicio");
        assert_eq!(loaded.criterio, None);
        assert_eq!(loaded.pantalla, None);
        assert!(loaded.pantalla_lineas_no_guardadas >= 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn authorized_pantalla_is_stored_and_marked_as_authorized_content() {
        let p = build_preview(&report(), Some("confirm-folder"), BUILD, None, &marks(), &screen_lines()).unwrap();
        let auth = select(&[Fragment::Hechos, Fragment::Pantalla, Fragment::Criterio]);
        let f = assemble_finding(&p, &auth, "inst-1", &marks(), &screen_lines(), 42).unwrap();
        let json = f.to_json();
        let md = f.to_markdown();
        assert!(json.contains(SENTINEL), "autorizado sí entra: {json}");
        assert!(
            json.contains("\"autorizado_por_la_persona\":true"),
            "marcado como autorizado, nunca fuga: {json}"
        );
        assert!(md.contains(SENTINEL), "{md}");
        assert!(md.contains("contenido autorizado por la persona"), "{md}");
        // Ni aun autorizado aparece en el resumen de listado.
        assert!(!f.summary_json().contains(SENTINEL));
        // Recorte acotado: la línea vacía final no se guarda.
        assert_eq!(f.pantalla.as_ref().unwrap().len(), 2);
        let loaded = SavedFinding::from_json(&json).unwrap();
        assert_eq!(loaded, f);
    }

    #[test]
    fn delete_one_finding_leaves_the_other_intact() {
        let dir = std::env::temp_dir().join(format!("begira-findings-del-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = FindingStore::new(&dir);
        let p = build_preview(&report(), Some("confirm-folder"), BUILD, None, &[], &screen_lines()).unwrap();
        let a = assemble_finding(&p, &[Fragment::Hechos], "inst-1", &[], &screen_lines(), 100).unwrap();
        let b = assemble_finding(&p, &[Fragment::Pantalla], "inst-1", &[], &screen_lines(), 200).unwrap();
        store.save(&a).unwrap();
        store.save(&b).unwrap();
        // Almacén nuevo sobre el mismo directorio = reinicio.
        let reopened = FindingStore::new(&dir);
        let (all, corrupt) = reopened.load_all().unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(corrupt, 0);
        assert!(reopened.delete(&a.id).unwrap());
        assert!(!reopened.delete(&a.id).unwrap(), "segundo borrado no es éxito");
        assert_eq!(reopened.get(&a.id).unwrap_err().as_str(), "finding_not_found");
        let intact = reopened.get(&b.id).unwrap();
        assert_eq!(intact, b, "el otro hallazgo queda intacto");
        assert!(intact.to_json().contains(SENTINEL), "conserva su pantalla autorizada");
        // Identidades ajenas al directorio nunca se resuelven como ruta.
        assert_eq!(reopened.get("../fuera").unwrap_err(), FindingError::InvalidId);
        assert_eq!(reopened.delete("finding-../x").unwrap_err(), FindingError::InvalidId);
        // Un fichero corrupto se cuenta y no oculta a los demás.
        std::fs::write(dir.join("finding-999-1-0.json"), "basura").unwrap();
        let (all, corrupt) = reopened.load_all().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(corrupt, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn revision_binds_screen_marks_and_declared_versions() {
        // BEG-053 AC#1/#2: la misma entrada produce la misma
        // revisión (determinista entre procesos); cualquier cambio
        // del conjunto revisado —pantalla, marcas o versión
        // declarada— produce otra, y el guardado la contrasta.
        let p1 = build_preview(
            &report(),
            Some("confirm-folder"),
            BUILD,
            Some("demo-app-2.3.4"),
            &marks(),
            &screen_lines(),
        )
        .unwrap();
        assert!(valid_revision_format(&p1.revision), "{}", p1.revision);
        assert!(!valid_revision_format("rev-XYZ"));
        assert!(!valid_revision_format(""));
        let again = build_preview(
            &report(),
            Some("confirm-folder"),
            BUILD,
            Some("demo-app-2.3.4"),
            &marks(),
            &screen_lines(),
        )
        .unwrap();
        assert_eq!(again.revision, p1.revision, "misma entrada, misma revisión");
        // La pantalla cambia entre preview y guardado (TOCTOU).
        let changed_screen = vec![
            "salida normal del comando".to_string(),
            "otra pantalla posterior".to_string(),
        ];
        let p_screen = build_preview(
            &report(),
            Some("confirm-folder"),
            BUILD,
            Some("demo-app-2.3.4"),
            &marks(),
            &changed_screen,
        )
        .unwrap();
        assert_ne!(p_screen.revision, p1.revision, "pantalla distinta, revisión distinta");
        // Una marca nueva también cambia el conjunto.
        let mut more_marks = marks();
        more_marks.push(MarkSummary {
            mark_id: 8,
            frozen_at_ms: 999,
            fact_count: 1,
            dropped_facts: 0,
            complete: true,
        });
        let p_marks = build_preview(
            &report(),
            Some("confirm-folder"),
            BUILD,
            Some("demo-app-2.3.4"),
            &more_marks,
            &screen_lines(),
        )
        .unwrap();
        assert_ne!(p_marks.revision, p1.revision, "marcas distintas, revisión distinta");
        // Y la versión declarada de la aplicación forma parte de lo aprobado.
        let p_noapp = build_preview(
            &report(),
            Some("confirm-folder"),
            BUILD,
            None,
            &marks(),
            &screen_lines(),
        )
        .unwrap();
        assert_ne!(p_noapp.revision, p1.revision);
        let json = p1.to_json();
        assert!(json.contains(&format!("\"revision\":\"{}\"", p1.revision)), "{json}");
        assert!(json.contains(&format!("\"begira_version\":\"{BUILD}\"")), "{json}");
        assert!(json.contains("\"app_version\":\"demo-app-2.3.4\""), "{json}");
        assert!(!json.contains(SENTINEL), "la revisión no filtra pantalla: {json}");
    }

    #[test]
    fn report_distinguishes_versions_and_roundtrips_selection() {
        // BEG-053 AC#3: JSON y Markdown distinguen la versión de
        // Begira de la de la aplicación, y la selección autorizada
        // se conserva intacta tras persistir y recargar (reinicio).
        let p = build_preview(
            &report(),
            Some("confirm-folder"),
            BUILD,
            Some("demo-app-2.3.4"),
            &marks(),
            &screen_lines(),
        )
        .unwrap();
        let auth = select(&[Fragment::Hechos, Fragment::Pantalla]);
        let f = assemble_finding(&p, &auth, "inst-1", &marks(), &screen_lines(), 42).unwrap();
        let json = f.to_json();
        assert!(json.contains(&format!("\"begira_version\":\"{BUILD}\"")), "{json}");
        assert!(json.contains("\"app_version\":\"demo-app-2.3.4\""), "{json}");
        let md = f.to_markdown();
        assert!(md.contains(&format!("Versión de Begira: {BUILD}")), "{md}");
        assert!(md.contains("Versión de la aplicación: demo-app-2.3.4"), "{md}");
        let loaded = SavedFinding::from_json(&json).unwrap();
        assert_eq!(loaded, f, "ida y vuelta tras reinicio conserva la selección");
        assert_eq!(loaded.app_version.as_deref(), Some("demo-app-2.3.4"));
        assert_eq!(loaded.authorized_fragments, auth);
        // Un fichero anterior a BEG-053 (sin `app_version`) carga
        // como «sin declarar», nunca como corrupto.
        let legacy = json.replace("\"app_version\":\"demo-app-2.3.4\",", "");
        let old = SavedFinding::from_json(&legacy).unwrap();
        assert_eq!(old.app_version, None);
        assert!(old.to_markdown().contains("Versión de la aplicación: sin declarar"));
    }

    // BEG-088 (AC#1/AC#3): la exportación lleva actor, medio y
    // gesto separados; un fichero anterior sin los tres ejes se
    // deriva de `channel` y uno con un eje fuera del vocabulario
    // es corrupto, nunca un gesto inventado.
    #[test]
    fn export_carries_actor_medium_and_gesture_separately() {
        let p = build_preview(&report(), Some("confirm-folder"), BUILD, None, &marks(), &screen_lines()).unwrap();
        assert_eq!(
            p.gesto_observado,
            ObservedGesture::from_uat_channel(Channel::Operator)
        );
        let auth = select(&[Fragment::Hechos, Fragment::Reproduccion]);
        let f = assemble_finding(&p, &auth, "inst-1", &marks(), &screen_lines(), 1_700_000_000_000).unwrap();
        let json = f.to_json();
        assert!(
            json.contains("\"actor\":\"operator\"")
                && json.contains("\"medio\":\"terminal\"")
                && json.contains("\"gesto\":\"teclado\""),
            "tres ejes en la exportación: {json}"
        );
        assert_eq!(
            SavedFinding::from_json(&json).unwrap().gesto_observado,
            f.gesto_observado
        );
        // Anterior a BEG-088: sin los tres ejes, se derivan.
        let legacy = json
            .replace("\"actor\":\"operator\",", "")
            .replace("\"medio\":\"terminal\",", "")
            .replace("\"gesto\":\"teclado\",", "");
        assert_eq!(
            SavedFinding::from_json(&legacy).unwrap().gesto_observado,
            f.gesto_observado,
            "legado derivado de channel: {legacy}"
        );
        // Eje presente pero fuera del vocabulario: corrupto.
        let roto = json.replace("\"medio\":\"terminal\"", "\"medio\":\"canal-secreto\"");
        assert_eq!(
            SavedFinding::from_json(&roto).unwrap_err(),
            FindingError::Corrupt
        );
    }

    // BEG-108 (AC1/AC2): la exportación exige actor, canal,
    // versión del sujeto e instante coherentes; sin la versión
    // declarada se publica parcial (nunca inventada) y una
    // contradicción invalida el hecho declarado.
    #[test]
    fn provenance_verdict_complete_partial_and_broken() {
        let auth = select(&[Fragment::Hechos]);
        let completa_p = build_preview(
            &report(),
            Some("confirm-folder"),
            BUILD,
            Some("demo-app-2.3.4"),
            &marks(),
            &screen_lines(),
        )
        .unwrap();
        let completa = assemble_finding(
            &completa_p,
            &auth,
            "inst-1",
            &marks(),
            &screen_lines(),
            1_700_000_000_000,
        )
        .unwrap();
        let verdict = validate_provenance(&completa);
        assert_eq!(verdict.veredicto(), "completa", "{verdict:?}");
        assert!(verdict.completa());
        assert!(
            completa
                .to_markdown()
                .contains("- Procedencia de la exportación: completa")
        );
        // Sin versión del sujeto declarada: parcial con motivo.
        let sin_version_p = build_preview(
            &report(),
            Some("confirm-folder"),
            BUILD,
            None,
            &marks(),
            &screen_lines(),
        )
        .unwrap();
        let parcial = assemble_finding(
            &sin_version_p,
            &auth,
            "inst-1",
            &marks(),
            &screen_lines(),
            1_700_000_000_000,
        )
        .unwrap();
        let verdict = validate_provenance(&parcial);
        assert_eq!(verdict.veredicto(), "parcial", "{verdict:?}");
        assert_eq!(verdict.avisos, vec!["version_del_sujeto_no_declarada"]);
        assert!(
            parcial
                .to_markdown()
                .contains("- Procedencia de la exportación: parcial (motivos: version_del_sujeto_no_declarada)"),
            "{}",
            parcial.to_markdown()
        );
        // Canal contradictorio con los ejes: invalida declarado.
        let mut roto = completa.clone();
        roto.channel = "agent".to_string();
        let verdict = validate_provenance(&roto);
        assert_eq!(verdict.veredicto(), "invalida", "{verdict:?}");
        assert!(verdict
            .motivos
            .contains(&"canal_no_coincide_con_actor_medio_gesto"));
        assert!(verdict.motivos.contains(&"hechos_canal_no_coincide"));
    }

    // BEG-108 (AC2/AC3): al importar, el artefacto se juzga tal
    // cual está escrito —sin derivar ejes desde `channel`— y la
    // validación no altera ni una coma del texto original; el
    // veredicto viaja en un objeto JSON separado.
    #[test]
    fn provenance_verdict_over_artefact_never_derives_or_rewrites() {
        let p = build_preview(
            &report(),
            Some("confirm-folder"),
            BUILD,
            Some("demo-app-2.3.4"),
            &marks(),
            &screen_lines(),
        )
        .unwrap();
        let f = assemble_finding(
            &p,
            &[Fragment::Hechos],
            "inst-1",
            &marks(),
            &screen_lines(),
            1_700_000_000_000,
        )
        .unwrap();
        let json = f.to_json();
        let before = json.clone();
        let verdict = validate_provenance_json(&json);
        assert_eq!(json, before, "el artefacto queda intacto (AC3)");
        assert_eq!(verdict.veredicto(), "completa", "{verdict:?}");
        assert_eq!(verdict.id.as_deref(), Some(f.id.as_str()));
        let vjson = verdict.to_json();
        assert!(vjson.contains("\"schema\":\"begira.procedencia/1\""), "{vjson}");
        assert!(vjson.contains("\"artefacto_intacto\":true"), "{vjson}");
        // Ejes ausentes: en importación invalidan (no se derivan
        // de `channel`), aunque la carga legada de BEG-088 sí
        // derive para mostrar el hallazgo guardado.
        let sin_ejes = json
            .replace("\"actor\":\"operator\",", "")
            .replace("\"medio\":\"terminal\",", "")
            .replace("\"gesto\":\"teclado\",", "");
        let verdict = validate_provenance_json(&sin_ejes);
        assert_eq!(verdict.veredicto(), "invalida", "{verdict:?}");
        assert!(verdict.motivos.contains(&"actor_ausente"));
        assert!(verdict.motivos.contains(&"medio_ausente"));
        assert!(verdict.motivos.contains(&"gesto_ausente"));
        assert!(SavedFinding::from_json(&sin_ejes).is_ok(), "legado BEG-088 carga");
        // Actor contradictorio con el canal declarado.
        let contradictorio = json.replace("\"actor\":\"operator\"", "\"actor\":\"agent\"");
        let verdict = validate_provenance_json(&contradictorio);
        assert_eq!(verdict.veredicto(), "invalida", "{verdict:?}");
        assert!(verdict
            .motivos
            .contains(&"canal_no_coincide_con_actor_medio_gesto"));
        // `begira_version` contradictoria con `build` (la carga
        // la ignora en silencio; el veredicto la declara).
        let versiones = json.replace(
            &format!("\"begira_version\":\"{BUILD}\""),
            "\"begira_version\":\"9.9.9\"",
        );
        let verdict = validate_provenance_json(&versiones);
        assert!(verdict.motivos.contains(&"begira_version_no_coincide"), "{verdict:?}");
        // Eje fuera del vocabulario y basura: invalida declarado.
        let roto = json.replace("\"medio\":\"terminal\"", "\"medio\":\"canal-secreto\"");
        let verdict = validate_provenance_json(&roto);
        assert_eq!(verdict.veredicto(), "invalida", "{verdict:?}");
        assert!(verdict.motivos.contains(&"medio_fuera_de_vocabulario"));
        let verdict = validate_provenance_json("basura");
        assert_eq!(verdict.veredicto(), "invalida");
        assert_eq!(verdict.motivos, vec!["artefacto_no_reconocido"]);
    }

    // BEG-136: un elemento con fragmento no aprobado se descarta
    // antes de la primera evaluación (el predicado jamás lo ve),
    // el presupuesto se cuenta entero y lo inválido falla cerrado.
    #[test]
    fn minimize_excludes_unapproved_before_predicate_and_counts() {
        let items: Vec<String> = vec![
            "con-pantalla-no-aprobada".to_string(),
            "disparador".to_string(),
            "cierre".to_string(),
        ];
        let fragments = vec![Some(Fragment::Pantalla), None, None];
        let mut pred = |slice: &[String]| -> bool {
            assert!(
                !slice.iter().any(|s| s == "con-pantalla-no-aprobada"),
                "el predicado vio contenido no aprobado: {slice:?}"
            );
            slice.iter().any(|s| s == "disparador") && slice.iter().any(|s| s == "cierre")
        };
        let out = minimize_sequence(&items, &fragments, &[], 512, &mut pred).unwrap();
        assert_eq!(
            out.kept,
            vec!["disparador".to_string(), "cierre".to_string()]
        );
        assert_eq!(out.discarded_unapproved, vec![0]);
        assert_eq!(out.attempts, 3, "inicial + 2 rechazos de la pasada final");
        assert_eq!(out.accepted_removals, 0);
        assert_eq!(out.rejected_removals, 2);
        assert_eq!(
            out.attempts,
            1 + out.accepted_removals + out.rejected_removals
        );
        assert!(out.one_minimal && !out.budget_exhausted);
        // Presupuesto de un solo intento: solo cabe la verificación
        // inicial; agotado declarado, sin mínimo-1.
        let out = minimize_sequence(&items, &fragments, &[], 1, &mut pred).unwrap();
        assert_eq!(out.kept.len(), 2, "los elegibles intactos: {out:?}");
        assert_eq!(out.attempts, 1);
        assert!(out.budget_exhausted && !out.one_minimal);
        // Errores cerrados de presupuesto y forma.
        assert_eq!(
            minimize_sequence(&items, &fragments, &[], 0, &mut pred).unwrap_err(),
            MinimizeError::EmptyBudget
        );
        assert_eq!(
            minimize_sequence(
                &items,
                &fragments,
                &[],
                MINIMIZE_MAX_ATTEMPTS + 1,
                &mut pred
            )
            .unwrap_err(),
            MinimizeError::BudgetTooLarge
        );
        assert_eq!(
            minimize_sequence(&items, &fragments[..2], &[], 8, &mut pred).unwrap_err(),
            MinimizeError::LengthMismatch
        );
        let mut nunca = |_: &[String]| false;
        assert_eq!(
            minimize_sequence(&items, &fragments, &[], 8, &mut nunca).unwrap_err(),
            MinimizeError::OriginalDoesNotReproduce
        );
        assert_eq!(MinimizeError::EmptyBudget.as_str(), "presupuesto_vacio");
        assert_eq!(
            MinimizeError::OriginalDoesNotReproduce.as_str(),
            "original_no_reproduce"
        );
    }

    // BEG-136: la puerta de fragmentos reutiliza el catálogo y la
    // autorización ya guardada; el contenido presente sin
    // autorizar (artefacto cargado/manipulado) se declara.
    #[test]
    fn fragment_gate_declares_content_without_authorization() {
        let p = build_preview(
            &report(),
            Some("confirm-folder"),
            BUILD,
            Some("demo-app-2.3.4"),
            &marks(),
            &screen_lines(),
        )
        .unwrap();
        let auth = select(&[Fragment::Hechos]);
        let limpia = assemble_finding(&p, &auth, "inst-1", &marks(), &screen_lines(), 1).unwrap();
        assert_eq!(fragmentos_con_contenido(&limpia), vec![Fragment::Hechos]);
        assert!(fragmentos_no_aprobados(&limpia).is_empty());
        let mut sucia = limpia.clone();
        sucia.criterio = Some("criterio no autorizado".to_string());
        sucia.pantalla = Some(vec![format!("linea {SENTINEL}")]);
        assert_eq!(
            fragmentos_no_aprobados(&sucia),
            vec![Fragment::Criterio, Fragment::Pantalla],
            "orden del catálogo cerrado, contenido jamás admisible"
        );
    }

    // BEG-136 con BEG-126: el predicado es el `replay`/`Engine` de
    // producción (sin segunda evaluación); la reducción conserva
    // solo declaración de cobertura, disparador y avance que vence.
    #[test]
    fn minimize_with_reflex_replay_keeps_only_trigger_steps() {
        use crate::reflex::{builtin_rules, replay, ReflexEvent, ReplayStep, Value};
        use crate::situation::{SourceId, SubjectKey};
        use std::collections::BTreeMap;
        let subject = SubjectKey {
            app_name: "app".to_string(),
            window_id: "w1".to_string(),
            pid: 7,
            generation: 1,
        };
        let feed = SourceId::new("feed").unwrap();
        let ev = |seq: u64, at_ms: u64, kind: &str, op: &str| {
            ReplayStep::Event(ReflexEvent {
                source: feed.clone(),
                seq,
                at_ms,
                kind: kind.to_string(),
                subject: subject.clone(),
                fields: BTreeMap::from([("operation".to_string(), Value::Str(op.to_string()))]),
            })
        };
        let steps = vec![
            ReplayStep::DeclareSource(feed.clone()),
            ev(1, 0, "operation.started", "op1"),
            ev(2, 100, "operation.completed", "op9"),
            ev(3, 150, "operation.started", "op2"),
            ev(4, 300, "operation.completed", "op2"),
            ReplayStep::AdvanceTo(2_000),
        ];
        let mut pred = |slice: &[ReplayStep]| -> bool {
            match replay(builtin_rules(), slice) {
                Ok(out) => out
                    .candidates
                    .iter()
                    .any(|c| c.emit_kind == "operation_timeout" && c.correlation.contains("s:op1")),
                Err(_) => false,
            }
        };
        assert!(pred(&steps), "la secuencia original reproduce el candidato");
        let fragments = vec![None; steps.len()];
        let out = minimize_sequence(&steps, &fragments, &[], 512, &mut pred).unwrap();
        assert_eq!(
            out.kept.len(),
            3,
            "declaración + disparador + avance: {out:?}"
        );
        assert!(matches!(out.kept[0], ReplayStep::DeclareSource(_)));
        assert!(matches!(out.kept[1], ReplayStep::Event(_)));
        assert_eq!(out.kept[2], ReplayStep::AdvanceTo(2_000));
        assert!(out.one_minimal && !out.budget_exhausted);
        assert_eq!(out.accepted_removals, 3, "los tres eventos de ruido");
        assert_eq!(
            out.attempts,
            1 + out.accepted_removals + out.rejected_removals
        );
        assert!(out.attempts <= 512);
        // La regresión reducida, replayada tal cual, emite lo mismo.
        let replayed = replay(builtin_rules(), &out.kept).unwrap();
        assert_eq!(replayed.candidates.len(), 1);
        assert_eq!(replayed.candidates[0].emit_kind, "operation_timeout");
    }

    // BEG-136 AC1: mutar la regla (ventana 2000 → 2001) hace fallar
    // el replay tal cual; la reducción lo declara
    // `original_no_reproduce` en vez de minimizar un fantasma.
    #[test]
    fn mutated_reflex_rule_fails_replay_and_minimization() {
        use crate::reflex::{builtin_rules, replay, ReflexEvent, ReplayStep, Value};
        use crate::situation::{SourceId, SubjectKey};
        use std::collections::BTreeMap;
        let feed = SourceId::new("feed").unwrap();
        let steps = vec![
            ReplayStep::DeclareSource(feed.clone()),
            ReplayStep::Event(ReflexEvent {
                source: feed,
                seq: 1,
                at_ms: 0,
                kind: "operation.started".to_string(),
                subject: SubjectKey {
                    app_name: "app".to_string(),
                    window_id: "w1".to_string(),
                    pid: 7,
                    generation: 1,
                },
                fields: BTreeMap::from([("operation".to_string(), Value::Str("op1".to_string()))]),
            }),
            ReplayStep::AdvanceTo(2_000),
        ];
        let mut mutadas = builtin_rules();
        for r in mutadas.iter_mut() {
            if r.id == "reflex.operation_timeout" {
                r.window_ms = Some(2_001);
            }
        }
        let mut pred = |slice: &[ReplayStep]| -> bool {
            match replay(mutadas.clone(), slice) {
                Ok(out) => !out.candidates.is_empty(),
                Err(_) => false,
            }
        };
        assert!(
            !pred(&steps),
            "con la regla mutada ya no hay candidato a los 2000 ms"
        );
        let fragments = vec![None; steps.len()];
        assert_eq!(
            minimize_sequence(&steps, &fragments, &[], 512, &mut pred).unwrap_err(),
            MinimizeError::OriginalDoesNotReproduce
        );
        // Y la regla sin mutar sí emite sobre el mismo guion.
        assert_eq!(replay(builtin_rules(), &steps).unwrap().candidates.len(), 1);
    }

    // BEG-136 con BEG-108: el predicado es la validación de
    // procedencia de producción; el hallazgo de ruido (procedencia
    // completa pero no necesario) sale y el veredicto se conserva.
    #[test]
    fn minimize_with_provenance_predicate_removes_noise_finding() {
        let p = build_preview(
            &report(),
            Some("confirm-folder"),
            BUILD,
            Some("demo-app-2.3.4"),
            &marks(),
            &screen_lines(),
        )
        .unwrap();
        let auth = select(&[Fragment::Hechos]);
        let objetivo = assemble_finding(&p, &auth, "inst-1", &marks(), &screen_lines(), 1).unwrap();
        let ruido = assemble_finding(&p, &auth, "inst-2", &marks(), &screen_lines(), 2).unwrap();
        let items = vec![ruido, objetivo.clone()];
        let fragments = vec![Some(Fragment::Hechos); items.len()];
        let mut pred = |slice: &[SavedFinding]| -> bool {
            !slice.is_empty()
                && slice.iter().all(|f| validate_provenance(f).completa())
                && slice.iter().any(|f| f.id == objetivo.id)
        };
        let out = minimize_sequence(&items, &fragments, &auth, 512, &mut pred).unwrap();
        assert_eq!(out.kept, vec![objetivo]);
        assert!(out.one_minimal);
        assert!(validate_provenance(&out.kept[0]).completa());
    }

    #[test]
    fn module_surface_has_no_network_or_external_processes() {
        // Demostrable por diseño: el fuente no contiene invocaciones
        // de red ni de procesos externos (los fragmentos de aguja se
        // parten para no casar consigo mismos).
        let src = include_str!("findings.rs");
        for needle in [
            ["std::process::", "Command"].concat(),
            ["Tcp", "Stream"].concat(),
            ["Udp", "Socket"].concat(),
            ["back", "log"].concat(),
        ] {
            assert!(!src.contains(&needle), "superficie inesperada en findings: {needle}");
        }
    }
}
