//! BEG-019 — Comparación de representación del mismo texto vinculado
//! entre pantalla, SVG y PNG: acotar en qué etapa se corta un texto
//! sin adivinar la causa.
//!
//! Compone, no duplica:
//! - La identidad de cada muestra es el sello cerrado de BEG-017
//!   (`nextdraw::Stamp`: instancia/documento/fuente/revisión/vista),
//!   reutilizando sus validadores.
//! - La medida y la caja de cada etapa se juzgan con la regla
//!   `begira.clipping/1` (`clipping::evaluate` sobre un lote de una
//!   entrada): hay recorte solo si medida > caja con fuente usable y
//!   misma unidad/escala dentro de la muestra; en caso contrario la
//!   regla conserva su razón tipada y aquí eso invalida la
//!   comparación, nunca se afirma un recorte.
//!
//! La comparación es pura y de consumo: recibe muestras ya
//! disponibles y devuelve un veredicto. No tiene exportador, no
//! ejecuta herramientas WebMCP (BEG-010) y no dispara ninguna
//! exportación nueva —la firma no admite esa capacidad—, así que
//! comparar sobre la sesión viva consume resultados disponibles y
//! `new_exports` es siempre 0. Una muestra exportada solo es
//! admitida si declara provenir de una copia autorizada; una
//! exportación desde el documento vivo invalida la comparación y
//! pide una muestra equivalente sobre la copia (AC#3).
//!
//! Veredictos (exactamente uno por comparación): los que acotan
//! el origen de un recorte o se niegan a acotarlo —
//! `comparacion-invalida`, `estilo-sin-aplicar`,
//! `desviacion-de-pantalla`, `recorte-exclusivo-pantalla`,
//! `recorte-exclusivo-svg`, `recorte-exclusivo-png`,
//! `recorte-compartido`— y, solo cuando no hay origen de recorte
//! que acotar en un destino único o compartido, tres desenlaces:
//! `equivalente-sin-recorte`, `equivalente-con-recorte` (las tres
//! etapas idénticas y recortadas) y `divergencia-sin-recorte`.
//! Precedencia determinista: inválida > estilo > pantalla > matriz.
//! Cada veredicto cita por etapa el estilo declarado y aplicado, la
//! medida y la caja cotejadas y las equivalencias verificadas.
//!
//! BEG-063 — matriz de recorte por destino: junto al veredicto, el
//! informe declara siempre el alcance (`clipping_scope`) y la
//! lista de destinos que recortan y que no
//! (`clipped_destinations`/`clean_destinations`), sobre la misma
//! selección y revisión exigidas en las tres etapas. Con las tres
//! banderas afirmables: ninguno recorta es `sin-recorte`, uno solo
//! es `exclusivo` de ese destino, dos o más es `compartido`.
//! Si la comparación es inválida (p. ej. escala incompatible) o
//! falta alguna bandera, el alcance es `no-afirmable` y ambas
//! listas van vacías: no se afirma recorte en ningún destino.
//! Antes de BEG-063, «solo SVG» y «SVG+PNG» caían en
//! `desviacion-de-pantalla` y «pantalla+SVG» en
//! `divergencia-sin-recorte` en PNG: el alcance no se distinguía.
//!
//! BEG-091 — la copia de origen se valida por artefacto: una
//! muestra `authorized-copy` solo vale si la copia declarada es
//! exactamente el destino exigido (cambiar solo el origen
//! invalida, aunque el campo destino cuadre). Documento,
//! revisión, escala y selección (contenedor/texto) ya se exigían
//! por muestra contra la petición; una mezcla cualquiera de esas
//! dimensiones invalida en vez de atribuir.

use crate::clipping::{self, Measurement, Unit};
use crate::nextdraw::{self, Stamp};
use crate::jsonwire::{json_string, parse_json, Json};

pub const COMPARISON_REVISION: &str = "begira.representacion/1";
pub const MAX_SAMPLES: usize = 3;

const MAX_TOKEN_LEN: usize = 128;
const MAX_FONT_LEN: usize = 80;

pub(crate) fn valid_token(value: &str) -> bool {
    !value.is_empty()
        && value.chars().count() <= MAX_TOKEN_LEN
        && !value.chars().any(|c| c < ' ' || c == '\u{7f}')
        && !value.contains('"')
        && !value.contains('\\')
}

pub(crate) fn valid_font(value: &str) -> bool {
    !value.is_empty()
        && value.chars().count() <= MAX_FONT_LEN
        && !value.chars().any(|c| c < ' ' || c == '\u{7f}')
}

/// Etapa de representación de una muestra.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    Screen,
    Svg,
    Png,
}

impl Stage {
    pub fn as_str(self) -> &'static str {
        match self {
            Stage::Screen => "screen",
            Stage::Svg => "svg",
            Stage::Png => "png",
        }
    }
    fn parse(token: &str) -> Option<Self> {
        match token {
            "screen" => Some(Stage::Screen),
            "svg" => Some(Stage::Svg),
            "png" => Some(Stage::Png),
            _ => None,
        }
    }
    pub const ALL: [Stage; 3] = [Stage::Screen, Stage::Svg, Stage::Png];
}

/// Estilo de texto declarado/aplicado: familia, tamaño (milli-puntos)
/// y peso. Cerrado: sin texto medido, como exige la regla de recorte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextStyle {
    pub font_family: String,
    pub font_size_milli: u32,
    pub font_weight: u32,
}

impl TextStyle {
    pub fn validate(&self) -> bool {
        valid_font(&self.font_family)
            && self.font_size_milli > 0
            && (100..=900).contains(&self.font_weight)
    }
    fn render_json(&self) -> String {
        format!(
            "{{\"font_family\":{},\"font_size_milli\":{},\"font_weight\":{}}}",
            json_string(&self.font_family),
            self.font_size_milli,
            self.font_weight
        )
    }
}

/// Procedencia declarada de una muestra exportada.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SampleOrigin {
    /// Ya disponible en la sesión humana: consumirla no exporta nada.
    AlreadyAvailable,
    /// Exportación ya realizada sobre la copia autorizada nombrada.
    AuthorizedCopy { copy_id: String },
    /// Exportación realizada desde el documento vivo: no autorizada
    /// como muestra nueva; la comparación la invalida.
    LiveDocumentExport,
}

impl SampleOrigin {
    pub fn as_str(&self) -> &str {
        match self {
            SampleOrigin::AlreadyAvailable => "already-available",
            SampleOrigin::AuthorizedCopy { .. } => "authorized-copy",
            SampleOrigin::LiveDocumentExport => "live-document-export",
        }
    }
}

/// Una muestra ya disponible de una etapa, del mismo texto vinculado.
#[derive(Clone, Debug, PartialEq)]
pub struct StageSample {
    pub stage: Stage,
    pub stamp: Stamp,
    pub container_id: String,
    pub text_id: String,
    /// Fuente declarada/cargada en esta etapa (clave de equivalencia).
    pub font_family: String,
    /// Zoom de la vista en permil (1000 = 100%).
    pub zoom_permille: u32,
    /// Escala de representación en permil (1000 = 1,0×).
    pub scale_permille: u32,
    /// Destino: la copia/documento del que procede la muestra.
    pub destination: String,
    pub declared_style: TextStyle,
    pub applied_style: TextStyle,
    pub measured: Option<Measurement>,
    pub available: Option<Measurement>,
    pub origin: SampleOrigin,
}

/// Lo que la comparación exige que sea equivalente en todas las
/// etapas antes de acotar una causa: el texto vinculado (contenedor
/// y texto de BEG-017), el estilo declarado de referencia, el sello
/// (instancia/documento/fuente/revisión) y fuente/zoom/escala/destino.
#[derive(Clone, Debug, PartialEq)]
pub struct ComparisonRequest {
    pub container_id: String,
    pub text_id: String,
    pub declared_style: TextStyle,
    pub stamp: Stamp,
    pub font_family: String,
    pub zoom_permille: u32,
    pub scale_permille: u32,
    pub destination: String,
}

/// Veredicto de la comparación: exactamente uno.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerdictKind {
    ComparacionInvalida,
    EstiloSinAplicar,
    DesviacionDePantalla,
    RecorteExclusivoPantalla,
    RecorteExclusivoSvg,
    RecorteExclusivoPng,
    /// Dos o más destinos recortan sin ser las tres etapas
    /// idénticas recortadas (`equivalente-con-recorte`).
    RecorteCompartido,
    EquivalenteSinRecorte,
    EquivalenteConRecorte,
    DivergenciaSinRecorte,
}

impl VerdictKind {
    pub fn as_str(self) -> &'static str {
        match self {
            VerdictKind::ComparacionInvalida => "comparacion-invalida",
            VerdictKind::EstiloSinAplicar => "estilo-sin-aplicar",
            VerdictKind::DesviacionDePantalla => "desviacion-de-pantalla",
            VerdictKind::RecorteExclusivoPantalla => "recorte-exclusivo-pantalla",
            VerdictKind::RecorteExclusivoSvg => "recorte-exclusivo-svg",
            VerdictKind::RecorteExclusivoPng => "recorte-exclusivo-png",
            VerdictKind::RecorteCompartido => "recorte-compartido",
            VerdictKind::EquivalenteSinRecorte => "equivalente-sin-recorte",
            VerdictKind::EquivalenteConRecorte => "equivalente-con-recorte",
            VerdictKind::DivergenciaSinRecorte => "divergencia-sin-recorte",
        }
    }
}

/// Alcance del recorte entre los tres destinos (BEG-063): qué
/// relación hay entre los destinos que recortan. `NoAfirmable`
/// cuando la comparación es inválida o falta alguna bandera:
/// ausencia de afirmación, nunca «sin recorte» inventado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClippingScope {
    SinRecorte,
    Exclusivo,
    Compartido,
    NoAfirmable,
}

impl ClippingScope {
    pub fn as_str(self) -> &'static str {
        match self {
            ClippingScope::SinRecorte => "sin-recorte",
            ClippingScope::Exclusivo => "exclusivo",
            ClippingScope::Compartido => "compartido",
            ClippingScope::NoAfirmable => "no-afirmable",
        }
    }
}

/// Matriz de recorte por destino de una comparación: alcance y
/// destinos que recortan / no recortan. Solo se afirma con las
/// tres banderas presentes y sin razones de invalidez; en caso
/// contrario es `NoAfirmable` con ambas listas vacías.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClippingMatrix {
    pub scope: ClippingScope,
    pub clipped_destinations: Vec<Stage>,
    pub clean_destinations: Vec<Stage>,
}

impl ClippingMatrix {
    /// `NoAfirmable` por defecto: ningún destino se afirma.
    pub fn not_assertable() -> Self {
        Self {
            scope: ClippingScope::NoAfirmable,
            clipped_destinations: Vec::new(),
            clean_destinations: Vec::new(),
        }
    }
}

fn stage_list_json(stages: &[Stage]) -> String {
    let names: Vec<String> = stages.iter().map(|s| json_string(s.as_str())).collect();
    format!("[{}]", names.join(","))
}

/// Equivalencias verificadas muestra a muestra contra lo exigido.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Equivalence {
    pub font: bool,
    pub zoom: bool,
    pub scale: bool,
    pub revision: bool,
    pub destination: bool,
    pub identity: bool,
    pub link: bool,
    pub units: bool,
}

/// Cotejo citado de una etapa presente.
#[derive(Clone, Debug, PartialEq)]
pub struct StageReport {
    pub stage: Stage,
    pub declared_style: TextStyle,
    pub applied_style: TextStyle,
    pub style_matches_declared: bool,
    pub measured: Option<Measurement>,
    pub available: Option<Measurement>,
    pub clipped: Option<bool>,
    pub origin: SampleOrigin,
}

/// Informe completo: veredicto, por qué, equivalencias y cotejo por
/// etapa. Sin texto del autor: solo ids, estilos, medidas y caja.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub verdict: VerdictKind,
    /// Etapa donde se acota el origen, si la hay.
    pub stage: Option<Stage>,
    /// Razones tipadas de invalidez, en el orden en que se hallaron.
    pub invalid_reasons: Vec<String>,
    /// Qué muestra equivalente se pide cuando no se puede acotar.
    pub requested_sample: Option<String>,
    pub equivalence: Equivalence,
    /// Matriz de recorte por destino (BEG-063): alcance y destinos.
    pub clipping: ClippingMatrix,
    pub stages: Vec<StageReport>,
    /// La comparación nunca exporta: siempre 0 por construcción.
    pub new_exports: usize,
    pub dropped_fields: Vec<String>,
}

fn measurement_json(m: &Measurement) -> String {
    format!(
        "{{\"width_milli\":{},\"units\":{},\"scale_permille\":{}}}",
        m.width_milli,
        json_string(m.units.as_str()),
        m.scale_permille
    )
}

impl Report {
    pub fn is_clean_equivalence(&self) -> bool {
        self.verdict == VerdictKind::EquivalenteSinRecorte
    }
    pub fn render_json(&self) -> String {
        let reasons: Vec<String> = self
            .invalid_reasons
            .iter()
            .map(|r| json_string(r))
            .collect();
        let stages: Vec<String> = self
            .stages
            .iter()
            .map(|s| {
                let measured = s.measured.as_ref().map(measurement_json);
                let bx = s.available.as_ref().map(measurement_json);
                format!(
                    "{{\"stage\":{},\"declared_style\":{},\"applied_style\":{},\"style_matches_declared\":{},\"measured\":{},\"box\":{},\"clipped\":{},\"origin\":{}}}",
                    json_string(s.stage.as_str()),
                    s.declared_style.render_json(),
                    s.applied_style.render_json(),
                    s.style_matches_declared,
                    measured.unwrap_or_else(|| "null".to_string()),
                    bx.unwrap_or_else(|| "null".to_string()),
                    s.clipped
                        .map(|b| b.to_string())
                        .unwrap_or_else(|| "null".to_string()),
                    json_string(s.origin.as_str())
                )
            })
            .collect();
        format!(
            "{{\"state\":\"ok\",\"task\":\"BEG-019\",\"revision\":{},\"verdict\":{},\"stage\":{},\"causa_acotada\":{},\"invalid_reasons\":[{}],\"requested_sample\":{},\"equivalence\":{{\"font\":{},\"zoom\":{},\"scale\":{},\"revision\":{},\"destination\":{},\"identity\":{},\"link\":{},\"units\":{}}},\"clipping_scope\":{},\"clipped_destinations\":{},\"clean_destinations\":{},\"stages\":[{}],\"new_exports\":{},\"dropped_fields\":[{}]}}",
            json_string(COMPARISON_REVISION),
            json_string(self.verdict.as_str()),
            self.stage
                .map(|s| json_string(s.as_str()))
                .unwrap_or_else(|| "null".to_string()),
            self.verdict != VerdictKind::ComparacionInvalida,
            reasons.join(","),
            self.requested_sample
                .as_ref()
                .map(|r| json_string(r))
                .unwrap_or_else(|| "null".to_string()),
            self.equivalence.font,
            self.equivalence.zoom,
            self.equivalence.scale,
            self.equivalence.revision,
            self.equivalence.destination,
            self.equivalence.identity,
            self.equivalence.link,
            self.equivalence.units,
            json_string(self.clipping.scope.as_str()),
            stage_list_json(&self.clipping.clipped_destinations),
            stage_list_json(&self.clipping.clean_destinations),
            stages.join(","),
            self.new_exports,
            self.dropped_fields
                .iter()
                .map(|d| json_string(d))
                .collect::<Vec<_>>()
                .join(",")
        )
    }
}

/// Recorte juzgado por la regla compartida (BEG-034) sobre un lote
/// de una entrada: `Some(true)` recorte confirmado, `Some(false)` sin
/// recorte; `None` cuando la regla no afirma (falta/incompatible) y
/// su razón entra en las de invalidez de la comparación.
fn clipped_by_rule(sample: &StageSample) -> (Option<bool>, Option<clipping::Reason>) {
    let batch = clipping::Batch {
        evidence_id: format!("beg019-{}", sample.stage.as_str()),
        declared_complete: true,
        entries: vec![clipping::Entry {
            seq: 1,
            object_id: sample.text_id.clone(),
            measured: sample.measured,
            available: sample.available,
        }],
    };
    match clipping::evaluate(&batch).verdicts.first() {
        Some(v) if v.kind == clipping::VerdictKind::RecorteConfirmado => (Some(true), None),
        Some(v) if v.kind == clipping::VerdictKind::SinRecorte => (Some(false), None),
        Some(v) => (None, v.reason),
        None => (None, Some(clipping::Reason::FaltaFuente)),
    }
}

fn push_reason(reasons: &mut Vec<String>, reason: String) {
    if !reasons.contains(&reason) {
        reasons.push(reason);
    }
}

/// Compara las muestras ya disponibles del mismo texto vinculado y
/// acota la etapa del recorte. Pura: no exporta, no ejecuta el
/// puente y no muta las muestras; `new_exports` es 0 por
/// construcción (la firma no admite capacidad de exportar).
pub fn compare(request: &ComparisonRequest, samples: &[StageSample]) -> Report {
    let mut reasons: Vec<String> = Vec::new();
    let mut equivalence = Equivalence {
        font: true,
        zoom: true,
        scale: true,
        revision: true,
        destination: true,
        identity: true,
        link: true,
        units: true,
    };

    // Estructura: una muestra por etapa, las tres etapas presentes.
    if samples.len() > MAX_SAMPLES {
        push_reason(&mut reasons, "too_many_samples".to_string());
    }
    for stage in Stage::ALL {
        let n = samples.iter().filter(|s| s.stage == stage).count();
        if n == 0 {
            push_reason(&mut reasons, format!("missing_stage:{}", stage.as_str()));
        } else if n > 1 {
            push_reason(&mut reasons, format!("duplicate_stage:{}", stage.as_str()));
        }
    }

    let mut stage_reports: Vec<StageReport> = Vec::new();
    let mut clipped: Vec<(Stage, Option<bool>)> = Vec::new();
    let mut any_units: Option<Unit> = None;

    for s in samples {
        let name = s.stage.as_str();
        // Sello BEG-017 íntegro y coincidente con lo exigido.
        if !s.stamp.validate() {
            push_reason(&mut reasons, format!("invalid_stamp:{name}"));
            equivalence.identity = false;
        } else {
            if s.stamp.instance != request.stamp.instance
                || s.stamp.document != request.stamp.document
                || s.stamp.source != request.stamp.source
            {
                push_reason(&mut reasons, format!("identity_mismatch:{name}"));
                equivalence.identity = false;
            }
            if s.stamp.revision != request.stamp.revision {
                push_reason(&mut reasons, format!("revision_mismatch:{name}"));
                equivalence.revision = false;
            }
        }
        // Mismo texto vinculado: contenedor y texto de BEG-017.
        if s.container_id != request.container_id || s.text_id != request.text_id {
            push_reason(&mut reasons, format!("link_mismatch:{name}"));
            equivalence.link = false;
        }
        if s.font_family != request.font_family {
            push_reason(&mut reasons, format!("font_mismatch:{name}"));
            equivalence.font = false;
        }
        if s.zoom_permille != request.zoom_permille || s.zoom_permille == 0 {
            push_reason(&mut reasons, format!("zoom_mismatch:{name}"));
            equivalence.zoom = false;
        }
        if s.scale_permille != request.scale_permille || s.scale_permille == 0 {
            push_reason(&mut reasons, format!("scale_incompatible:{name}"));
            equivalence.scale = false;
        }
        if s.destination != request.destination {
            push_reason(&mut reasons, format!("destination_mismatch:{name}"));
            equivalence.destination = false;
        }
        if !valid_token(&s.destination)
            || !s.declared_style.validate()
            || !s.applied_style.validate()
        {
            push_reason(&mut reasons, format!("invalid_sample:{name}"));
        }
        if s.declared_style != request.declared_style {
            push_reason(&mut reasons, format!("declared_style_mismatch:{name}"));
        }
        // La escala/unidad declarada de la etapa debe ser la de su
        // medida y su caja: si no, la muestra se contradice.
        for m in [s.measured, s.available].into_iter().flatten() {
            if m.scale_permille != s.scale_permille || m.scale_permille == 0 {
                push_reason(&mut reasons, format!("scale_incompatible:{name}"));
                equivalence.scale = false;
            }
            match any_units {
                None => any_units = Some(m.units),
                Some(u) if u != m.units => {
                    push_reason(&mut reasons, format!("units_mismatch:{name}"));
                    equivalence.units = false;
                }
                _ => {}
            }
        }
        // Procedencia: en la sesión humana solo se consumen
        // resultados disponibles; la exportación nueva solo vale
        // desde la copia autorizada, jamás desde el documento vivo.
        match &s.origin {
            SampleOrigin::AuthorizedCopy { copy_id }
                if copy_id.is_empty() || !valid_token(copy_id) =>
            {
                push_reason(&mut reasons, format!("invalid_origin:{name}"));
            }
            // BEG-091: la copia de origen declarada debe ser el
            // destino exigido. Cambiar solo el origen (otra copia,
            // aunque el campo destino cuadre) mezcla artefactos de
            // copias distintas y invalida la comparación.
            SampleOrigin::AuthorizedCopy { copy_id } if *copy_id != request.destination => {
                push_reason(&mut reasons, format!("copy_origin_mismatch:{name}"));
                equivalence.destination = false;
            }
            SampleOrigin::LiveDocumentExport => {
                push_reason(&mut reasons, format!("export_from_live_document:{name}"));
            }
            _ => {}
        }
        let (is_clipped, reason) = clipped_by_rule(s);
        if let Some(r) = reason {
            let code = match r {
                clipping::Reason::EscalaDistinta => format!("scale_incompatible:{name}"),
                clipping::Reason::FaltaFuente => format!("missing_measurement_or_box:{name}"),
                clipping::Reason::HuecoRelevante => format!("missing_measurement_or_box:{name}"),
            };
            if r == clipping::Reason::EscalaDistinta {
                equivalence.scale = false;
            }
            push_reason(&mut reasons, code);
        }
        clipped.push((s.stage, is_clipped));
        stage_reports.push(StageReport {
            stage: s.stage,
            declared_style: s.declared_style.clone(),
            applied_style: s.applied_style.clone(),
            style_matches_declared: s.applied_style == s.declared_style,
            measured: s.measured,
            available: s.available,
            clipped: is_clipped,
            origin: s.origin.clone(),
        });
    }
    stage_reports.sort_by_key(|r| r.stage);

    let by_stage = |stage: Stage| stage_reports.iter().find(|r| r.stage == stage);

    let requested_sample = if !reasons.is_empty() {
        Some(format!(
            "muestra equivalente del mismo texto vinculado ({}={}) con fuente {}, zoom {} permil, escala {} permil, revisión {} y destino {}, exportada solo desde una copia autorizada o ya disponible en sesión",
            request.container_id,
            request.text_id,
            request.font_family,
            request.zoom_permille,
            request.scale_permille,
            request.stamp.revision,
            request.destination
        ))
    } else {
        None
    };

    // Matriz BEG-063: solo se afirma con las tres banderas y sin
    // invalidez (p. ej. escala incompatible deja todo sin afirmar,
    // aunque alguna etapa aislada tenga bandera propia).
    let clipping = if reasons.is_empty()
        && Stage::ALL.iter().all(|st| {
            clipped
                .iter()
                .find(|(s, _)| s == st)
                .is_some_and(|(_, c)| c.is_some())
        }) {
        let clipped_destinations: Vec<Stage> = Stage::ALL
            .iter()
            .copied()
            .filter(|st| {
                clipped
                    .iter()
                    .find(|(s, _)| s == st)
                    .is_some_and(|(_, c)| *c == Some(true))
            })
            .collect();
        let clean_destinations: Vec<Stage> = Stage::ALL
            .iter()
            .copied()
            .filter(|st| !clipped_destinations.contains(st))
            .collect();
        let scope = match clipped_destinations.len() {
            0 => ClippingScope::SinRecorte,
            1 => ClippingScope::Exclusivo,
            _ => ClippingScope::Compartido,
        };
        ClippingMatrix {
            scope,
            clipped_destinations,
            clean_destinations,
        }
    } else {
        ClippingMatrix::not_assertable()
    };

    let finish = |verdict: VerdictKind,
                  stage: Option<Stage>,
                  reasons: Vec<String>,
                  requested: Option<String>|
     -> Report {
        Report {
            verdict,
            stage,
            invalid_reasons: reasons,
            requested_sample: requested,
            equivalence: equivalence.clone(),
            clipping: clipping.clone(),
            stages: stage_reports.clone(),
            new_exports: 0,
            dropped_fields: Vec::new(),
        }
    };

    // 1) Comparación inválida: no se acota causa alguna.
    if !reasons.is_empty() {
        return finish(
            VerdictKind::ComparacionInvalida,
            None,
            reasons,
            requested_sample,
        );
    }

    // 2) Estilo declarado que no llega a una etapa: el aplicado
    //    difiere del declarado (en pantalla, en SVG o en PNG).
    for stage in Stage::ALL {
        if let Some(r) = by_stage(stage) {
            if !r.style_matches_declared {
                return finish(VerdictKind::EstiloSinAplicar, Some(stage), Vec::new(), None);
            }
        }
    }

    let screen = by_stage(Stage::Screen);
    let svg = by_stage(Stage::Svg);
    let png = by_stage(Stage::Png);
    let (screen, svg, png) = match (screen, svg, png) {
        (Some(a), Some(b), Some(c)) => (a, b, c),
        _ => {
            return finish(
                VerdictKind::ComparacionInvalida,
                None,
                vec!["missing_stage".to_string()],
                requested_sample,
            )
        }
    };

    // 3) La medida ya difiere en pantalla frente a la referencia
    //    SVG: la etapa es la pantalla. Solo la medida manda aquí;
    //    que la caja (y con ella el recorte) difiera entre destinos
    //    es justo la matriz del paso 4, no una desviación de
    //    pantalla (antes «solo SVG» se culpaba a pantalla).
    if screen.measured != svg.measured {
        return finish(
            VerdictKind::DesviacionDePantalla,
            Some(Stage::Screen),
            Vec::new(),
            None,
        );
    }

    // 4) Matriz de recorte por destino (BEG-063): las ocho
    //    combinaciones se distinguen por destino; el alcance ya
    //    viene calculado en `clipping` para cualquier veredicto.
    let all_equal = screen.measured == svg.measured
        && svg.measured == png.measured
        && screen.available == svg.available
        && svg.available == png.available;
    let clipped_destinations = &clipping.clipped_destinations;
    if clipped_destinations.is_empty() {
        if all_equal {
            return finish(VerdictKind::EquivalenteSinRecorte, None, Vec::new(), None);
        }
        // Sin recorte en ningún destino pero medida/caja distinta:
        // la etapa es el primer destino que difiere de pantalla.
        let divergent = [svg, png]
            .into_iter()
            .find(|r| r.measured != screen.measured || r.available != screen.available)
            .map(|r| r.stage)
            .unwrap_or(Stage::Png);
        return finish(
            VerdictKind::DivergenciaSinRecorte,
            Some(divergent),
            Vec::new(),
            None,
        );
    }
    if clipped_destinations.len() == 1 {
        let only = clipped_destinations[0];
        let verdict = match only {
            Stage::Screen => VerdictKind::RecorteExclusivoPantalla,
            Stage::Svg => VerdictKind::RecorteExclusivoSvg,
            Stage::Png => VerdictKind::RecorteExclusivoPng,
        };
        return finish(verdict, Some(only), Vec::new(), None);
    }
    if all_equal {
        // Las tres etapas idénticas y recortadas a la vez.
        return finish(VerdictKind::EquivalenteConRecorte, None, Vec::new(), None);
    }
    // Dos o más destinos recortan (compartido): sin etapa única.
    finish(VerdictKind::RecorteCompartido, None, Vec::new(), None)
}

// ── Entrada JSON (muestras ya disponibles, nunca una exportación) ──

pub(crate) fn obj_get<'a>(obj: &'a [(String, Json)], key: &str) -> Option<&'a Json> {
    obj.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

pub(crate) fn note_dropped(dropped: &mut Vec<String>, obj: &[(String, Json)], allowed: &[&str], prefix: &str) {
    for (key, _) in obj {
        if !allowed.contains(&key.as_str()) {
            let name = format!("{prefix}{key}");
            if !dropped.contains(&name) {
                dropped.push(name);
            }
        }
    }
}

pub(crate) fn str_field(obj: &[(String, Json)], key: &str) -> Result<String, String> {
    match obj_get(obj, key) {
        Some(Json::Str(s)) => Ok(s.clone()),
        _ => Err(format!("campo {key} ausente o no textual")),
    }
}

fn opt_str_field(obj: &[(String, Json)], key: &str) -> Option<String> {
    match obj_get(obj, key) {
        Some(Json::Str(s)) => Some(s.clone()),
        _ => None,
    }
}

pub(crate) fn uint_field(obj: &[(String, Json)], key: &str) -> Result<u32, String> {
    match obj_get(obj, key) {
        Some(Json::Num(n)) if n.fract() == 0.0 && *n >= 0.0 && *n <= u32::MAX as f64 => {
            Ok(*n as u32)
        }
        _ => Err(format!("campo {key} ausente o no entero no negativo")),
    }
}

pub(crate) fn parse_stamp(value: &Json, dropped: &mut Vec<String>) -> Result<Stamp, String> {
    let obj = value.as_object().ok_or("sello no objeto")?;
    note_dropped(
        dropped,
        obj,
        &["instance", "document", "source", "revision", "view"],
        "stamp.",
    );
    Ok(Stamp {
        instance: str_field(obj, "instance")?,
        document: str_field(obj, "document")?,
        source: str_field(obj, "source")?,
        revision: str_field(obj, "revision")?,
        view: str_field(obj, "view")?,
    })
}

pub(crate) fn parse_style(value: &Json, dropped: &mut Vec<String>, prefix: &str) -> Result<TextStyle, String> {
    let obj = value.as_object().ok_or("estilo no objeto")?;
    note_dropped(
        dropped,
        obj,
        &["font_family", "font_size_milli", "font_weight"],
        prefix,
    );
    Ok(TextStyle {
        font_family: str_field(obj, "font_family")?,
        font_size_milli: uint_field(obj, "font_size_milli")?,
        font_weight: uint_field(obj, "font_weight")?,
    })
}

pub(crate) fn parse_measurement(value: &Json) -> Result<Option<Measurement>, String> {
    if matches!(value, Json::Null) {
        return Ok(None);
    }
    let obj = value.as_object().ok_or("medida no objeto")?;
    let width = match obj_get(obj, "width_milli") {
        Some(Json::Num(n)) if n.fract() == 0.0 && *n >= 0.0 && *n <= u64::MAX as f64 => *n as u64,
        _ => return Err("width_milli ausente o inválido".to_string()),
    };
    let units = match str_field(obj, "units")?.as_str() {
        "px" => Unit::Px,
        "pt" => Unit::Pt,
        "mm" => Unit::Mm,
        "cm" => Unit::Cm,
        "in" => Unit::In,
        other => return Err(format!("unidad fuera del vocabulario: {other:?}")),
    };
    Ok(Some(Measurement {
        width_milli: width,
        units,
        scale_permille: uint_field(obj, "scale_permille")?,
    }))
}

pub(crate) fn opt_measurement(obj: &[(String, Json)], key: &str) -> Result<Option<Measurement>, String> {
    match obj_get(obj, key) {
        None | Some(Json::Null) => Ok(None),
        Some(v) => parse_measurement(v),
    }
}

fn parse_origin(value: &Json) -> Result<SampleOrigin, String> {
    match value {
        Json::Str(s) if s == "already-available" => Ok(SampleOrigin::AlreadyAvailable),
        Json::Str(s) if s == "live-document-export" => Ok(SampleOrigin::LiveDocumentExport),
        Json::Obj(obj) => {
            let copy =
                opt_str_field(obj, "authorized-copy").ok_or("origen objeto sin authorized-copy")?;
            Ok(SampleOrigin::AuthorizedCopy { copy_id: copy })
        }
        _ => Err("origin fuera del vocabulario".to_string()),
    }
}

pub(crate) fn parse_sample(value: &Json, dropped: &mut Vec<String>) -> Result<StageSample, String> {
    let obj = value.as_object().ok_or("muestra no objeto")?;
    note_dropped(
        dropped,
        obj,
        &[
            "stage",
            "stamp",
            "container_id",
            "text_id",
            "font_family",
            "zoom_permille",
            "scale_permille",
            "destination",
            "declared_style",
            "applied_style",
            "measured",
            "box",
            "origin",
        ],
        "sample.",
    );
    let stage = Stage::parse(&str_field(obj, "stage")?).ok_or("stage fuera de screen|svg|png")?;
    let stamp = parse_stamp(obj_get(obj, "stamp").ok_or("muestra sin stamp")?, dropped)?;
    let declared = parse_style(
        obj_get(obj, "declared_style").ok_or("muestra sin declared_style")?,
        dropped,
        "declared_style.",
    )?;
    let applied = parse_style(
        obj_get(obj, "applied_style").ok_or("muestra sin applied_style")?,
        dropped,
        "applied_style.",
    )?;
    Ok(StageSample {
        stage,
        stamp,
        container_id: str_field(obj, "container_id")?,
        text_id: str_field(obj, "text_id")?,
        font_family: str_field(obj, "font_family")?,
        zoom_permille: uint_field(obj, "zoom_permille")?,
        scale_permille: uint_field(obj, "scale_permille")?,
        destination: str_field(obj, "destination")?,
        declared_style: declared,
        applied_style: applied,
        measured: opt_measurement(obj, "measured")?,
        available: opt_measurement(obj, "box")?,
        origin: parse_origin(obj_get(obj, "origin").ok_or("muestra sin origin")?)?,
    })
}

/// Parsea la entrada completa (`request` + `samples`) desde el JSON
/// mínimo del crate. Los campos fuera de la lista cerrada se
/// anotan en `dropped_fields` y no se conservan (como en BEG-017).
/// Err colapsa a un motivo declarado: entrada ininteligible.
pub fn parse_input(
    text: &str,
) -> Result<(ComparisonRequest, Vec<StageSample>, Vec<String>), String> {
    let root = parse_json(text).map_err(|_| "json inválido".to_string())?;
    let obj = root.as_object().ok_or("raíz no objeto")?;
    let mut dropped: Vec<String> = Vec::new();
    note_dropped(&mut dropped, obj, &["request", "samples"], "");
    let req_v = obj_get(obj, "request").ok_or("sin request")?;
    let req = req_v.as_object().ok_or("request no objeto")?;
    note_dropped(
        &mut dropped,
        req,
        &[
            "container_id",
            "text_id",
            "declared_style",
            "stamp",
            "font_family",
            "zoom_permille",
            "scale_permille",
            "destination",
        ],
        "request.",
    );
    let request = ComparisonRequest {
        container_id: str_field(req, "container_id")?,
        text_id: str_field(req, "text_id")?,
        declared_style: parse_style(
            obj_get(req, "declared_style").ok_or("request sin declared_style")?,
            &mut dropped,
            "request.declared_style.",
        )?,
        stamp: parse_stamp(
            obj_get(req, "stamp").ok_or("request sin stamp")?,
            &mut dropped,
        )?,
        font_family: str_field(req, "font_family")?,
        zoom_permille: uint_field(req, "zoom_permille")?,
        scale_permille: uint_field(req, "scale_permille")?,
        destination: str_field(req, "destination")?,
    };
    if !nextdraw::valid_element_id(&request.container_id)
        || !nextdraw::valid_element_id(&request.text_id)
        || !request.stamp.validate()
        || !request.declared_style.validate()
        || !valid_font(&request.font_family)
        || request.zoom_permille == 0
        || request.scale_permille == 0
        || !valid_token(&request.destination)
    {
        return Err("request fuera de formato".to_string());
    }
    let arr = match obj_get(obj, "samples") {
        Some(Json::Arr(a)) => a,
        _ => return Err("samples ausente o no array".to_string()),
    };
    if arr.len() > MAX_SAMPLES {
        return Err("demasiadas muestras".to_string());
    }
    let mut samples = Vec::new();
    for item in arr {
        samples.push(parse_sample(item, &mut dropped)?);
    }
    Ok((request, samples, dropped))
}
