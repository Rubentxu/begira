//! BEG-035 — Explicar un recorte de NextDraw con una medida interna
//! autorizada: ¿nace en la medición del texto o en la caja aplicada
//! durante la exportación?
//!
//! Compone, no duplica:
//! - La identidad es el sello cerrado de BEG-017 (`nextdraw::Stamp`)
//!   y el diagnóstico conservado es el de representación de BEG-019
//!   (`representation::compare`, con la regla `begira.clipping/1`
//!   de BEG-034 sobre cada etapa). Este módulo no exporta, no
//!   ejecuta herramientas WebMCP (BEG-010) y no guarda nada: su
//!   firma no admite capacidad de exportar ni de guardar, así que
//!   `new_exports` y `new_saves` son 0 por construcción.
//!
//! Geometría interna real encontrada hoy en el contrato público de
//! NextDraw (solo lectura; sonda en
//! `tests/fixtures/beg-035/sonda-medida-interna.txt`): el elemento
//! del contrato v1 (`contract_element` en el núcleo) expone la caja
//! almacenada (`bounds{x,y,width,height,angle}`, la caja dibujada de
//! `get_bounds`, que para un texto es su caja almacenada, no la
//! extensión medida de los glifos) y el SVG exportado emite
//! `<text data-id x y font-family font-size …>` sin ancho medido ni
//! `textLength`. **No hay medida interna de texto utilizable** (ni
//! ancho medido, ni fuente/tamaño, ni unidades/escala declaradas de
//! la medición) en ninguna lectura autorizada actual. Por eso,
//! sin puente o sin muestra de medida interna, el diagnóstico de
//! BEG-019 se conserva intacto y la salida declara la falta de
//! medida interna junto al requisito concreto contra NextDraw
//! (`REQUIREMENT_NEXTDRAW`), registrado y **no** dado por resuelto:
//! escribir en ese repositorio está fuera de alcance.
//!
//! Cuando sí llega una muestra de medida interna autorizada —del
//! anfitrión que consintió el puente, o del doble fiel etiquetado
//! de las pruebas, construido desde la forma pública del contrato
//! (`bounds` del elemento y `ctx.measureText` del cliente)—, se
//! vincula solo si coincide exactamente en texto (contenedor y
//! texto de BEG-017), sello (instancia, documento, fuente,
//! revisión **y vista**), destino y operación de exportación. Una
//! muestra de otra revisión, otro destino u otra operación se
//! descarta entera aunque el identificador coincida. Vinculada la
//! muestra, el origen se acota cotejándola con la medida de
//! referencia de pantalla (la que BEG-019 ya verificó equivalente)
//! y con la caja que la exportación aplicó:
//!
//! - «medicion»: la medida interna ya viene corta frente a la
//!   referencia (mide menos que el texto de pantalla);
//! - «caja»: la medida interna es correcta y la caja aplicada es
//!   más estrecha que ella (la caja corta lo que la medida acertó);
//! - «sin-recorte»: la caja aplicada no corta la medida interna.
//!
//! Precedencia determinista: descartada > sin medida > no
//! afirmable > medición > caja > sin-recorte. Sin afirmar nunca
//! con unidades o escala distintas: la regla de recorte no
//! convierte entre unidades y aquí tampoco se convierte.
//!
//! BEG-063 — el informe conserva siempre la matriz de recorte por
//! destino de BEG-019 (alcance compartido/exclusivo/sin-recorte/
//! no-afirmable y destinos que recortan o no), haya o no productor
//! interno. Sin productor (`internal_presence` = `ausente`, o
//! `descartada` si la muestra no vincula) el origen queda `null`
//! y la falta se declara con su límite: la ausencia de medida
//! interna no afirma ni niega recorte en destino alguno, solo
//! impide acotar medición frente a caja. Con muestra vinculada
//! (`presente`) se cita su `provenance` tal cual
//! (`autorizada` o el doble fiel etiquetado de las pruebas).
//! PARTE ABIERTA: el productor interno real de NextDraw sigue sin
//! exponerse en el contrato v1 (ver `REQUIREMENT_NEXTDRAW`); en
//! esta máquina no hay medida `autorizada` real que informar, y
//! los tests usan el doble fiel etiquetado, nunca presentado
//! como real.
//!
//! BEG-091 — la muestra vincula además a la caja observada: su
//! `export_box` debe ser exactamente la caja (`available`) de la
//! muestra de la etapa que la operación describe (`export-svg` →
//! SVG, `export-png` → PNG). Sin caja observada o con una caja
//! declarada distinta, el origen queda indeterminado
//! (`not_assertable`: `missing_observed_box` /
//! `export_box_not_observed`), conservando el diagnóstico de
//! representación; nunca se atribuye medición/caja de otra
//! exportación.

use crate::clipping::Measurement;
use crate::nextdraw::{self, BridgeStatus, Stamp};
use crate::representation::{self, ClippingMatrix, Stage, StageSample, VerdictKind};
use crate::jsonwire::{json_string, parse_json, Json};

/// Revisión del informe de medida interna, en cada salida.
pub const MEASURE_REVISION: &str = "begira.medida-interna/1";
/// Operaciones de exportación del vocabulario cerrado: la muestra
/// solo vincula si su operación es exactamente la declarada.
pub const OPERATIONS: [&str; 2] = ["export-svg", "export-png"];
/// Procedencias admitidas de la muestra: la lectura autorizada del
/// anfitrión que consintió el puente, o el doble fiel de las
/// pruebas (etiquetado como tal en código, salida y sondas).
const PROVENANCE_AUTHORIZED: &str = "autorizada";
const PROVENANCE_DOUBLE: &str = "doble-fiel";
/// Lo que falta cuando no hay muestra utilizable, declarado tal
/// cual en la salida (AC#3) sin activar guardado alguno.
pub const MISSING_INTERNAL_MEASURE: &str = "medida interna de texto ausente: el contrato \
    público v1 de NextDraw solo expone la caja almacenada del elemento (bounds), sin \
    el ancho medido por la propia escena, su fuente/tamaño ni unidades/escala de la \
    medición; sin puente o sin esa lectura no se puede acotar si el recorte nace \
    en la medición o en la caja de exportación";
/// Requisito concreto contra NextDraw, registrado y no resuelto:
/// dónde debería vivir la medida y qué forma mínima necesita.
pub const REQUIREMENT_NEXTDRAW: &str = "requisito contra NextDraw (no resuelto): el \
    contrato v1 (contract_element en crates/nextdraw-core/src/semantic.rs) debe exponer, \
    por elemento de texto, la medida que la propia escena calcula para ese texto \
    —p. ej. textMeasure{width,height,fontSize,fontFamily,units,scale} junto a bounds, \
    o una lectura dedicada getTextMeasure(id) en la fachada—; hasta entonces Begira \
    conserva el diagnóstico de representación (BEG-019) y declara la falta de medida \
    interna. Este requisito no se da por resuelto y no se escribe en el repo de NextDraw";

fn valid_operation(value: &str) -> bool {
    OPERATIONS.contains(&value)
}

fn valid_provenance(value: &str) -> bool {
    value == PROVENANCE_AUTHORIZED || value == PROVENANCE_DOUBLE
}

/// Lo pedido al explicar: el texto vinculado y la operación de
/// exportación exactos, sobre el mismo sello de BEG-019.
#[derive(Clone, Debug, PartialEq)]
pub struct OriginRequest {
    pub container_id: String,
    pub text_id: String,
    pub stamp: Stamp,
    pub destination: String,
    pub operation: String,
}

impl OriginRequest {
    pub fn validate(&self) -> bool {
        nextdraw::valid_element_id(&self.container_id)
            && nextdraw::valid_element_id(&self.text_id)
            && self.stamp.validate()
            && representation::valid_token(&self.destination)
            && valid_operation(&self.operation)
    }
}

/// Una muestra de medida interna ya disponible, del mismo texto
/// vinculado: la medida que la propia escena calculó para el texto
/// y la caja que la exportación aplicó, con su sello, destino,
/// operación y procedencia declarados. Sin texto del autor: solo
/// identidad, destino, operación y medidas.
#[derive(Clone, Debug, PartialEq)]
pub struct InternalMeasureSample {
    pub stamp: Stamp,
    pub container_id: String,
    pub text_id: String,
    pub destination: String,
    pub operation: String,
    pub provenance: String,
    /// Medida interna del texto (lo que la escena midió para él).
    pub measured: Measurement,
    /// Caja aplicada durante la exportación declarada.
    pub export_box: Measurement,
}

impl InternalMeasureSample {
    pub fn validate(&self) -> bool {
        self.stamp.validate()
            && nextdraw::valid_element_id(&self.container_id)
            && nextdraw::valid_element_id(&self.text_id)
            && representation::valid_token(&self.destination)
            && valid_operation(&self.operation)
            && valid_provenance(&self.provenance)
    }
}

/// Origen acotado del recorte cuando la muestra vincula.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OriginKind {
    /// La medida interna ya viene corta frente a la referencia.
    Medicion,
    /// Medida interna correcta y caja de exportación estrecha.
    Caja,
    /// La caja aplicada no corta la medida interna.
    SinRecorte,
}

impl OriginKind {
    pub fn as_str(self) -> &'static str {
        match self {
            OriginKind::Medicion => "medicion",
            OriginKind::Caja => "caja",
            OriginKind::SinRecorte => "sin-recorte",
        }
    }
}

/// Estado de la vinculación de la muestra con lo pedido.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OriginStatus {
    /// Muestra vinculada y origen afirmado.
    Bound,
    /// Muestra descartada: no coincide en lo exigido y no se usa.
    Discarded,
    /// Sin puente o sin muestra: falta la medida interna.
    Missing,
    /// Muestra válida pero el origen no es afirmable con ella.
    NotAssertable,
}

impl OriginStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            OriginStatus::Bound => "bound",
            OriginStatus::Discarded => "discarded",
            OriginStatus::Missing => "missing",
            OriginStatus::NotAssertable => "not_assertable",
        }
    }
}

/// Informe de la explicación: el diagnóstico de representación
/// conservado tal cual, el origen acotado si la medida interna
/// vincula, y los contadores en cero por construcción (explicar
/// nunca exporta ni guarda).
#[derive(Clone, Debug, PartialEq)]
pub struct OriginReport {
    pub representation_verdict: String,
    pub representation_stage: Option<String>,
    /// Matriz de recorte por destino conservada de BEG-019
    /// (BEG-063): alcance y destinos, con o sin productor interno.
    pub clipping_scope: String,
    pub clipped_destinations: Vec<String>,
    pub clean_destinations: Vec<String>,
    /// `presente` (muestra vinculada), `ausente` (sin puente o sin
    /// muestra) o `descartada` (no vincula en lo exigido).
    pub internal_presence: String,
    pub origin: Option<OriginKind>,
    pub status: OriginStatus,
    pub discard_reasons: Vec<String>,
    pub not_assertable_reasons: Vec<String>,
    pub missing: Option<String>,
    pub provenance: Option<String>,
    pub measured: Option<Measurement>,
    pub export_box: Option<Measurement>,
    pub reference: Option<Measurement>,
    pub new_exports: usize,
    pub new_saves: usize,
    pub dropped_fields: Vec<String>,
}

/// Medida de referencia de BEG-019: la medida de pantalla ya
/// verificada equivalente por la comparación. Sin ella la muestra
/// interna no tiene contra qué cotejarse y el origen no se afirma.
pub fn reference_from(samples: &[StageSample]) -> Option<Measurement> {
    samples
        .iter()
        .find(|s| s.stage == Stage::Screen)
        .and_then(|s| s.measured)
}

/// Caja observada en el artefacto de la operación declarada
/// (BEG-091): la caja (`available`) de la muestra de etapa que la
/// operación de exportación describe —SVG para `export-svg`, PNG
/// para `export-png`—. Sin esa muestra o sin su caja no hay caja
/// observada contra la que vincular la medida interna.
pub fn observed_export_box(samples: &[StageSample], operation: &str) -> Option<Measurement> {
    let stage = match operation {
        "export-svg" => Stage::Svg,
        "export-png" => Stage::Png,
        _ => return None,
    };
    samples
        .iter()
        .find(|s| s.stage == stage)
        .and_then(|s| s.available)
}

fn push_reason(reasons: &mut Vec<String>, reason: &str) {
    if !reasons.iter().any(|r| r == reason) {
        reasons.push(reason.to_string());
    }
}

/// Veredictos de representación sobre los que la medida de
/// pantalla es referencia utilizable: aquellos en que pantalla y
/// SVG quedaron equivalentes. Con comparacion-invalida, estilo sin
/// aplicar o desviación de pantalla, la referencia no sostiene una
/// afirmación de origen y se declara no afirmable.
fn assertable_verdict(verdict: VerdictKind) -> bool {
    matches!(
        verdict,
        VerdictKind::RecorteExclusivoPantalla
            | VerdictKind::RecorteExclusivoSvg
            | VerdictKind::RecorteExclusivoPng
            | VerdictKind::RecorteCompartido
            | VerdictKind::EquivalenteSinRecorte
            | VerdictKind::EquivalenteConRecorte
            | VerdictKind::DivergenciaSinRecorte
    )
}

fn stage_names(stages: &[Stage]) -> Vec<String> {
    stages.iter().map(|s| s.as_str().to_string()).collect()
}

/// Explica el origen de un recorte consumiendo la muestra de
/// medida interna ya disponible, si la hay. Pura: no exporta, no
/// guarda, no ejecuta el puente (la firma no admite esas
/// capacidades) y no muta la muestra; sin puente o sin muestra el
/// diagnóstico de representación se conserva y se declara la
/// falta de medida interna.
pub fn explain(
    request: &OriginRequest,
    bridge: &BridgeStatus,
    sample: Option<&InternalMeasureSample>,
    reference: Option<Measurement>,
    observed_box: Option<Measurement>,
    verdict: VerdictKind,
    stage: Option<Stage>,
    clipping: &ClippingMatrix,
) -> OriginReport {
    let mut report = OriginReport {
        representation_verdict: verdict.as_str().to_string(),
        representation_stage: stage.map(|s| s.as_str().to_string()),
        clipping_scope: clipping.scope.as_str().to_string(),
        clipped_destinations: stage_names(&clipping.clipped_destinations),
        clean_destinations: stage_names(&clipping.clean_destinations),
        internal_presence: "ausente".to_string(),
        origin: None,
        status: OriginStatus::Missing,
        discard_reasons: Vec::new(),
        not_assertable_reasons: Vec::new(),
        missing: None,
        provenance: None,
        measured: None,
        export_box: None,
        reference,
        new_exports: 0,
        new_saves: 0,
        dropped_fields: Vec::new(),
    };
    if !bridge.is_available() {
        let missing = match bridge {
            BridgeStatus::Unsupported { missing }
            | BridgeStatus::Denied { missing }
            | BridgeStatus::Unknown { missing } => missing.clone(),
            BridgeStatus::Available => MISSING_INTERNAL_MEASURE.to_string(),
        };
        report.missing = Some(format!("{missing}; {MISSING_INTERNAL_MEASURE}"));
        return report;
    }
    let Some(sample) = sample else {
        report.missing = Some(MISSING_INTERNAL_MEASURE.to_string());
        return report;
    };
    if !sample.validate() {
        push_reason(&mut report.discard_reasons, "invalid_sample");
        report.status = OriginStatus::Discarded;
        report.internal_presence = "descartada".to_string();
        return report;
    }
    // Vinculación exacta: texto, sello completo (instancia,
    // documento, fuente, revisión y vista), destino y operación.
    // Cualquier desajuste descarta la muestra entera, aunque el
    // identificador coincida.
    if sample.stamp.instance != request.stamp.instance
        || sample.stamp.document != request.stamp.document
        || sample.stamp.source != request.stamp.source
    {
        push_reason(&mut report.discard_reasons, "identity_mismatch");
    }
    if sample.stamp.revision != request.stamp.revision {
        push_reason(&mut report.discard_reasons, "revision_mismatch");
    }
    if sample.stamp.view != request.stamp.view {
        push_reason(&mut report.discard_reasons, "view_mismatch");
    }
    if sample.container_id != request.container_id || sample.text_id != request.text_id {
        push_reason(&mut report.discard_reasons, "link_mismatch");
    }
    if sample.destination != request.destination {
        push_reason(&mut report.discard_reasons, "destination_mismatch");
    }
    if sample.operation != request.operation {
        push_reason(&mut report.discard_reasons, "operation_mismatch");
    }
    if !report.discard_reasons.is_empty() {
        report.status = OriginStatus::Discarded;
        report.internal_presence = "descartada".to_string();
        return report;
    }
    report.internal_presence = "presente".to_string();
    report.provenance = Some(sample.provenance.clone());
    report.measured = Some(sample.measured);
    report.export_box = Some(sample.export_box);
    if !assertable_verdict(verdict) {
        push_reason(
            &mut report.not_assertable_reasons,
            "representation_not_conclusive",
        );
        report.status = OriginStatus::NotAssertable;
        return report;
    }
    let Some(reference) = reference else {
        push_reason(&mut report.not_assertable_reasons, "missing_reference");
        report.status = OriginStatus::NotAssertable;
        return report;
    };
    // BEG-091: la muestra solo acota el origen si su caja de
    // exportación es exactamente la caja observada en el
    // artefacto de la operación. Una caja declarada distinta de
    // la observada describe otra exportación: la causa queda
    // indeterminada (`not_assertable`), nunca atribuida.
    let Some(observed_box) = observed_box else {
        push_reason(&mut report.not_assertable_reasons, "missing_observed_box");
        report.status = OriginStatus::NotAssertable;
        return report;
    };
    if sample.export_box != observed_box {
        push_reason(
            &mut report.not_assertable_reasons,
            "export_box_not_observed",
        );
        report.status = OriginStatus::NotAssertable;
        return report;
    }
    let compatible = sample.measured.units == reference.units
        && sample.export_box.units == reference.units
        && sample.measured.scale_permille == reference.scale_permille
        && sample.export_box.scale_permille == reference.scale_permille
        && reference.scale_permille > 0;
    if !compatible {
        push_reason(&mut report.not_assertable_reasons, "escala_distinta");
        report.status = OriginStatus::NotAssertable;
        return report;
    }
    report.origin = Some(if sample.measured.width_milli < reference.width_milli {
        OriginKind::Medicion
    } else if sample.export_box.width_milli < sample.measured.width_milli {
        OriginKind::Caja
    } else {
        OriginKind::SinRecorte
    });
    report.status = OriginStatus::Bound;
    report
}

fn measurement_json(m: &Measurement) -> String {
    format!(
        "{{\"width_milli\":{},\"units\":{},\"scale_permille\":{}}}",
        m.width_milli,
        json_string(m.units.as_str()),
        m.scale_permille
    )
}

fn opt_measurement_json(m: &Option<Measurement>) -> String {
    m.as_ref()
        .map(measurement_json)
        .unwrap_or_else(|| "null".to_string())
}

impl OriginReport {
    /// Explicación limpia: muestra vinculada y sin recorte en la
    /// caja aplicada, sobre una representación equivalente sin
    /// recorte. Es el único desenlace con salida 0.
    pub fn is_clean(&self) -> bool {
        self.status == OriginStatus::Bound
            && self.origin == Some(OriginKind::SinRecorte)
            && self.representation_verdict == VerdictKind::EquivalenteSinRecorte.as_str()
    }

    pub fn render_json(&self) -> String {
        let discard: Vec<String> = self
            .discard_reasons
            .iter()
            .map(|r| json_string(r))
            .collect();
        let not_assertable: Vec<String> = self
            .not_assertable_reasons
            .iter()
            .map(|r| json_string(r))
            .collect();
        let dropped: Vec<String> = self
            .dropped_fields
            .iter()
            .map(|d| json_string(d))
            .collect();
        let missing = self.status == OriginStatus::Missing;
        let string_list = |items: &[String]| {
            let quoted: Vec<String> = items.iter().map(|i| json_string(i)).collect();
            format!("[{}]", quoted.join(","))
        };
        format!(
            "{{\"state\":\"ok\",\"task\":\"BEG-035\",\"revision\":{},\"representation_verdict\":{},\"representation_stage\":{},\"clipping_scope\":{},\"clipped_destinations\":{},\"clean_destinations\":{},\"internal_presence\":{},\"origin\":{},\"origin_status\":{},\"bound\":{},\"discard_reasons\":[{}],\"not_assertable_reasons\":[{}],\"missing_declared\":{},\"missing\":{},\"requirement\":{},\"provenance\":{},\"measured\":{},\"export_box\":{},\"reference\":{},\"new_exports\":{},\"new_saves\":{},\"dropped_fields\":[{}]}}",
            json_string(MEASURE_REVISION),
            json_string(&self.representation_verdict),
            self.representation_stage
                .as_ref()
                .map(|s| json_string(s))
                .unwrap_or_else(|| "null".to_string()),
            json_string(&self.clipping_scope),
            string_list(&self.clipped_destinations),
            string_list(&self.clean_destinations),
            json_string(&self.internal_presence),
            self.origin
                .map(|o| json_string(o.as_str()))
                .unwrap_or_else(|| "null".to_string()),
            json_string(self.status.as_str()),
            self.status == OriginStatus::Bound,
            discard.join(","),
            not_assertable.join(","),
            missing,
            self.missing
                .as_ref()
                .map(|m| json_string(m))
                .unwrap_or_else(|| "null".to_string()),
            if missing {
                json_string(REQUIREMENT_NEXTDRAW)
            } else {
                "null".to_string()
            },
            self.provenance
                .as_ref()
                .map(|p| json_string(p))
                .unwrap_or_else(|| "null".to_string()),
            opt_measurement_json(&self.measured),
            opt_measurement_json(&self.export_box),
            opt_measurement_json(&self.reference),
            self.new_exports,
            self.new_saves,
            dropped.join(",")
        )
    }
}

// ── Entrada JSON (muestras ya disponibles, nunca una exportación) ──

/// Entrada completa de `begira nextdraw explain`: la misma
/// petición y muestras de BEG-019, la operación de exportación
/// declarada, el estado del puente y, si existe, la muestra de
/// medida interna ya disponible.
#[derive(Clone, Debug, PartialEq)]
pub struct ExplainInput {
    pub request: representation::ComparisonRequest,
    pub origin: OriginRequest,
    pub samples: Vec<StageSample>,
    pub bridge: BridgeStatus,
    pub internal_measure: Option<InternalMeasureSample>,
    pub dropped: Vec<String>,
}

fn parse_bridge(obj: &[(String, Json)]) -> Result<BridgeStatus, String> {
    match representation::obj_get(obj, "bridge") {
        None | Some(Json::Null) => Ok(BridgeStatus::Available),
        Some(Json::Str(s)) if s == "available" => Ok(BridgeStatus::Available),
        Some(Json::Str(s)) if s == "unavailable" || s == "unsupported" => {
            Ok(BridgeStatus::Unsupported {
                missing: "puente WebMCP de lectura de NextDraw no disponible en este \
                          montaje (sin navigator.modelContext/document.modelContext o \
                          sin consentimiento): no llega ninguna medida interna"
                    .to_string(),
            })
        }
        Some(Json::Str(s)) if s == "denied" => Ok(BridgeStatus::Denied {
            missing: "consentimiento del puente WebMCP denegado o revocado en este \
                      montaje: no llega ninguna medida interna"
                .to_string(),
        }),
        Some(Json::Str(s)) if s == "unknown" => Ok(BridgeStatus::Unknown {
            missing: "disponibilidad del puente WebMCP desconocida en este \
                      montaje: no llega ninguna medida interna"
                .to_string(),
        }),
        Some(_) => Err(
            "bridge fuera del vocabulario available|unavailable|unsupported|denied|unknown"
                .to_string(),
        ),
    }
}

fn parse_internal_measure(
    value: &Json,
    dropped: &mut Vec<String>,
) -> Result<Option<InternalMeasureSample>, String> {
    if matches!(value, Json::Null) {
        return Ok(None);
    }
    let obj = value.as_object().ok_or("internal_measure no objeto")?;
    representation::note_dropped(
        dropped,
        obj,
        &[
            "stamp",
            "container_id",
            "text_id",
            "destination",
            "operation",
            "provenance",
            "measured",
            "export_box",
        ],
        "internal_measure.",
    );
    let operation = representation::str_field(obj, "operation")?;
    if !valid_operation(&operation) {
        return Err("operation de internal_measure fuera del vocabulario".to_string());
    }
    let provenance = representation::str_field(obj, "provenance")?;
    if !valid_provenance(&provenance) {
        return Err(
            "provenance fuera del vocabulario autorizada|doble-fiel".to_string(),
        );
    }
    let measured = representation::opt_measurement(obj, "measured")?
        .ok_or("internal_measure sin measured")?;
    let export_box = representation::opt_measurement(obj, "export_box")?
        .ok_or("internal_measure sin export_box")?;
    Ok(Some(InternalMeasureSample {
        stamp: representation::parse_stamp(
            representation::obj_get(obj, "stamp")
                .ok_or("internal_measure sin stamp")?,
            dropped,
        )?,
        container_id: representation::str_field(obj, "container_id")?,
        text_id: representation::str_field(obj, "text_id")?,
        destination: representation::str_field(obj, "destination")?,
        operation,
        provenance,
        measured,
        export_box,
    }))
}

/// Parsea la entrada completa desde el JSON mínimo del crate. Los
/// campos fuera de las listas cerradas se anotan en
/// `dropped_fields` y no se conservan, como en BEG-017/019.
pub fn parse_input(text: &str) -> Result<ExplainInput, String> {
    let root = parse_json(text).map_err(|_| "json inválido".to_string())?;
    let obj = root.as_object().ok_or("raíz no objeto")?;
    let mut dropped: Vec<String> = Vec::new();
    representation::note_dropped(
        &mut dropped,
        obj,
        &["request", "samples", "internal_measure", "bridge"],
        "",
    );
    let req_v = representation::obj_get(obj, "request").ok_or("sin request")?;
    let req = req_v.as_object().ok_or("request no objeto")?;
    representation::note_dropped(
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
            "operation",
        ],
        "request.",
    );
    let operation = representation::str_field(req, "operation")?;
    if !valid_operation(&operation) {
        return Err("operation fuera del vocabulario export-svg|export-png".to_string());
    }
    let request = representation::ComparisonRequest {
        container_id: representation::str_field(req, "container_id")?,
        text_id: representation::str_field(req, "text_id")?,
        declared_style: representation::parse_style(
            representation::obj_get(req, "declared_style")
                .ok_or("request sin declared_style")?,
            &mut dropped,
            "request.declared_style.",
        )?,
        stamp: representation::parse_stamp(
            representation::obj_get(req, "stamp").ok_or("request sin stamp")?,
            &mut dropped,
        )?,
        font_family: representation::str_field(req, "font_family")?,
        zoom_permille: representation::uint_field(req, "zoom_permille")?,
        scale_permille: representation::uint_field(req, "scale_permille")?,
        destination: representation::str_field(req, "destination")?,
    };
    if !nextdraw::valid_element_id(&request.container_id)
        || !nextdraw::valid_element_id(&request.text_id)
        || !request.stamp.validate()
        || !request.declared_style.validate()
        || !representation::valid_font(&request.font_family)
        || request.zoom_permille == 0
        || request.scale_permille == 0
        || !representation::valid_token(&request.destination)
    {
        return Err("request fuera de formato".to_string());
    }
    let origin = OriginRequest {
        container_id: request.container_id.clone(),
        text_id: request.text_id.clone(),
        stamp: request.stamp.clone(),
        destination: request.destination.clone(),
        operation,
    };
    if !origin.validate() {
        return Err("request fuera de formato".to_string());
    }
    let arr = match representation::obj_get(obj, "samples") {
        Some(Json::Arr(a)) => a,
        _ => return Err("samples ausente o no array".to_string()),
    };
    if arr.len() > representation::MAX_SAMPLES {
        return Err("demasiadas muestras".to_string());
    }
    let mut samples = Vec::new();
    for item in arr {
        samples.push(representation::parse_sample(item, &mut dropped)?);
    }
    let bridge = parse_bridge(obj)?;
    let internal_measure = match representation::obj_get(obj, "internal_measure") {
        None => None,
        Some(v) => parse_internal_measure(v, &mut dropped)?,
    };
    Ok(ExplainInput {
        request,
        origin,
        samples,
        bridge,
        internal_measure,
        dropped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clipping::Unit;

    fn stamp(revision: &str, view: &str) -> Stamp {
        Stamp {
            instance: "inst-a".to_string(),
            document: "doc-a".to_string(),
            source: "webmcp-doc-a".to_string(),
            revision: revision.to_string(),
            view: view.to_string(),
        }
    }

    fn meas(width_milli: u64, units: Unit) -> Measurement {
        Measurement {
            width_milli,
            units,
            scale_permille: 1000,
        }
    }

    fn request() -> OriginRequest {
        OriginRequest {
            container_id: "box-1".to_string(),
            text_id: "txt-1".to_string(),
            stamp: stamp("7", "100%"),
            destination: "copia-beg-035".to_string(),
            operation: "export-png".to_string(),
        }
    }

    fn sample(measured: Measurement, export_box: Measurement) -> InternalMeasureSample {
        InternalMeasureSample {
            stamp: stamp("7", "100%"),
            container_id: "box-1".to_string(),
            text_id: "txt-1".to_string(),
            destination: "copia-beg-035".to_string(),
            operation: "export-png".to_string(),
            provenance: "doble-fiel".to_string(),
            measured,
            export_box,
        }
    }

    fn matrix() -> ClippingMatrix {
        ClippingMatrix {
            scope: representation::ClippingScope::Exclusivo,
            clipped_destinations: vec![Stage::Png],
            clean_destinations: vec![Stage::Screen, Stage::Svg],
        }
    }

    fn explain_with(
        sample: &InternalMeasureSample,
        verdict: VerdictKind,
    ) -> OriginReport {
        // Por defecto la caja observada es la declarada por la
        // muestra (vinculación exacta); los casos BEG-091 de caja
        // no observada llaman a `explain` directamente.
        explain(
            &request(),
            &BridgeStatus::Available,
            Some(sample),
            Some(meas(90000, Unit::Px)),
            Some(sample.export_box),
            verdict,
            Some(Stage::Png),
            &matrix(),
        )
    }

    #[test]
    fn caja_estrecha_con_medida_correcta_es_origen_caja() {
        let s = sample(meas(90000, Unit::Px), meas(60000, Unit::Px));
        let r = explain_with(&s, VerdictKind::RecorteExclusivoPng);
        assert_eq!(r.status, OriginStatus::Bound, "{r:?}");
        assert_eq!(r.origin, Some(OriginKind::Caja), "{r:?}");
        assert_eq!(r.provenance.as_deref(), Some("doble-fiel"), "{r:?}");
        assert_eq!(r.internal_presence, "presente", "{r:?}");
        assert_eq!(r.clipping_scope, "exclusivo", "{r:?}");
        assert_eq!(r.new_exports, 0, "{r:?}");
        assert_eq!(r.new_saves, 0, "{r:?}");
    }

    #[test]
    fn medida_interna_corta_es_origen_medicion_con_precedencia() {
        // Medida ya corta (60000 < 90000) y caja aún más estrecha:
        // manda la medición, que es la etapa anterior.
        let s = sample(meas(60000, Unit::Px), meas(50000, Unit::Px));
        let r = explain_with(&s, VerdictKind::EquivalenteConRecorte);
        assert_eq!(r.origin, Some(OriginKind::Medicion), "{r:?}");
    }

    #[test]
    fn caja_ancha_es_sin_recorte_y_limpio_solo_con_equivalente_sano() {
        let s = sample(meas(90000, Unit::Px), meas(120000, Unit::Px));
        let clean = explain_with(&s, VerdictKind::EquivalenteSinRecorte);
        assert_eq!(clean.origin, Some(OriginKind::SinRecorte), "{clean:?}");
        assert!(clean.is_clean(), "{clean:?}");
        let clipped = explain_with(&s, VerdictKind::RecorteExclusivoPng);
        assert_eq!(clipped.origin, Some(OriginKind::SinRecorte), "{clipped:?}");
        assert!(!clipped.is_clean(), "{clipped:?}");
    }

    #[test]
    fn muestra_de_otra_revision_se_descarta_entera() {
        let mut s = sample(meas(90000, Unit::Px), meas(60000, Unit::Px));
        s.stamp = stamp("8", "100%");
        let r = explain_with(&s, VerdictKind::RecorteExclusivoPng);
        assert_eq!(r.status, OriginStatus::Discarded, "{r:?}");
        assert!(r.discard_reasons.contains(&"revision_mismatch".to_string()), "{r:?}");
        assert_eq!(r.origin, None, "{r:?}");
        assert_eq!(r.measured, None, "{r:?}");
    }

    #[test]
    fn destino_operacion_y_vista_no_exactos_no_vinculan() {
        let mut by_destination = sample(meas(90000, Unit::Px), meas(60000, Unit::Px));
        by_destination.destination = "otro-destino".to_string();
        let r = explain_with(&by_destination, VerdictKind::RecorteExclusivoPng);
        assert_eq!(r.status, OriginStatus::Discarded, "{r:?}");
        assert!(r.discard_reasons.contains(&"destination_mismatch".to_string()), "{r:?}");

        let mut by_operation = sample(meas(90000, Unit::Px), meas(60000, Unit::Px));
        by_operation.operation = "export-svg".to_string();
        let r = explain_with(&by_operation, VerdictKind::RecorteExclusivoPng);
        assert_eq!(r.status, OriginStatus::Discarded, "{r:?}");
        assert!(r.discard_reasons.contains(&"operation_mismatch".to_string()), "{r:?}");

        let mut by_view = sample(meas(90000, Unit::Px), meas(60000, Unit::Px));
        by_view.stamp = stamp("7", "150%");
        let r = explain_with(&by_view, VerdictKind::RecorteExclusivoPng);
        assert_eq!(r.status, OriginStatus::Discarded, "{r:?}");
        assert!(r.discard_reasons.contains(&"view_mismatch".to_string()), "{r:?}");
    }

    #[test]
    fn sin_puente_o_sin_muestra_declara_la_falta_sin_guardar() {
        let s = sample(meas(90000, Unit::Px), meas(60000, Unit::Px));
        let no_bridge = explain(
            &request(),
            &BridgeStatus::Unsupported {
                missing: "sin modelo de contexto".to_string(),
            },
            Some(&s),
            Some(meas(90000, Unit::Px)),
            Some(s.export_box),
            VerdictKind::RecorteExclusivoPng,
            Some(Stage::Png),
            &matrix(),
        );
        assert_eq!(no_bridge.status, OriginStatus::Missing, "{no_bridge:?}");
        assert_eq!(no_bridge.origin, None, "{no_bridge:?}");
        assert_eq!(no_bridge.internal_presence, "ausente", "{no_bridge:?}");
        assert_eq!(no_bridge.clipping_scope, "exclusivo", "{no_bridge:?}");
        assert_eq!(no_bridge.clipped_destinations, vec!["png".to_string()], "{no_bridge:?}");
        assert_eq!(no_bridge.new_exports, 0, "{no_bridge:?}");
        assert_eq!(no_bridge.new_saves, 0, "{no_bridge:?}");
        assert!(
            no_bridge.missing.as_deref().is_some_and(|m| m.contains("medida interna")),
            "{no_bridge:?}"
        );
        let no_sample = explain(
            &request(),
            &BridgeStatus::Available,
            None,
            Some(meas(90000, Unit::Px)),
            None,
            VerdictKind::RecorteExclusivoPng,
            Some(Stage::Png),
            &matrix(),
        );
        assert_eq!(no_sample.status, OriginStatus::Missing, "{no_sample:?}");
        assert_eq!(no_sample.new_saves, 0, "{no_sample:?}");
    }

    #[test]
    fn escala_distinta_y_veredicto_no_concluyente_no_afirman() {
        let s = sample(meas(90000, Unit::Pt), meas(60000, Unit::Pt));
        let r = explain_with(&s, VerdictKind::RecorteExclusivoPng);
        assert_eq!(r.status, OriginStatus::NotAssertable, "{r:?}");
        assert!(r.not_assertable_reasons.contains(&"escala_distinta".to_string()), "{r:?}");

        let s = sample(meas(90000, Unit::Px), meas(60000, Unit::Px));
        let r = explain_with(&s, VerdictKind::ComparacionInvalida);
        assert_eq!(r.status, OriginStatus::NotAssertable, "{r:?}");
        assert!(
            r.not_assertable_reasons
                .contains(&"representation_not_conclusive".to_string()),
            "{r:?}"
        );
        assert_eq!(r.origin, None, "{r:?}");
    }

    #[test]
    fn caja_declarada_distinta_de_la_observada_deja_el_origen_indeterminado() {
        // BEG-091: la muestra declara export_box 50000, pero la
        // caja observada en el artefacto es 60000: describe otra
        // exportación y no acota origen alguno.
        let s = sample(meas(90000, Unit::Px), meas(50000, Unit::Px));
        let r = explain(
            &request(),
            &BridgeStatus::Available,
            Some(&s),
            Some(meas(90000, Unit::Px)),
            Some(meas(60000, Unit::Px)),
            VerdictKind::RecorteExclusivoPng,
            Some(Stage::Png),
            &matrix(),
        );
        assert_eq!(r.status, OriginStatus::NotAssertable, "{r:?}");
        assert_eq!(r.origin, None, "{r:?}");
        assert!(
            r.not_assertable_reasons
                .contains(&"export_box_not_observed".to_string()),
            "{r:?}"
        );
        assert_eq!(r.internal_presence, "presente", "{r:?}");
    }

    #[test]
    fn sin_caja_observada_el_origen_no_se_afirma() {
        let s = sample(meas(90000, Unit::Px), meas(60000, Unit::Px));
        let r = explain(
            &request(),
            &BridgeStatus::Available,
            Some(&s),
            Some(meas(90000, Unit::Px)),
            None,
            VerdictKind::RecorteExclusivoPng,
            Some(Stage::Png),
            &matrix(),
        );
        assert_eq!(r.status, OriginStatus::NotAssertable, "{r:?}");
        assert_eq!(r.origin, None, "{r:?}");
        assert!(
            r.not_assertable_reasons
                .contains(&"missing_observed_box".to_string()),
            "{r:?}"
        );
    }
}
