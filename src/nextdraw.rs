//! BEG-017 — Adaptador de lectura de escena de NextDraw: resolver el
//! texto vinculado a un contenedor por su identificador estable.
//!
//! El puente autorizado es el WebMCP de lectura de la propia página
//! de NextDraw (`docs/webmcp.md` en ese repo): cuatro herramientas
//! registradas en `navigator.modelContext` solo con consentimiento
//! de la persona —`getSceneSummary`, `queryElements`, `getElement`,
//! `getConnections`— sobre la fachada semántica. La escena completa
//! no se entrega jamás: el resumen son recuentos y `queryElements`
//! es una página acotada (máx. 200) con `total`/`offset`/`nextOffset`.
//!
//! Begira **no ejecuta** herramientas WebMCP (BEG-010 prohíbe
//! ejecutar lo descubierto): este adaptador consume lecturas ya
//! ejecutadas por el anfitrión autorizado que consintió el puente y
//! las valida. Cada lectura llega sellada con la identidad de la
//! sesión que la sirvió —instancia, documento, fuente, revisión y
//! vista— y el sello se verifica en **cada** lectura contra la
//! referencia capturada al marcar:
//!
//! - otro documento/instancia/fuente se descarta aunque el
//!   identificador del elemento coincida;
//! - otra revisión marca la referencia como caducada, nunca se
//!   resuelve en silencio;
//! - la vista (zoom) no forma parte de la identidad: se conserva
//!   tal cual en el resultado.
//!
//! Sin puente (sin WebMCP en el navegador o sin las herramientas de
//! lectura registradas) el resultado dice exactamente qué falta y
//! el recorrido humano sigue disponible; no se extrae nada.
//!
//! De cada elemento del contrato v1 solo se conservan los campos
//! cerrados necesarios (`id`, `kind`, `label.{text,source}`,
//! `container`, `bindings.boundText`); el resto (geometrías, metas,
//! grupos…) se descarta y su nombre queda como evidencia. El único
//! texto que sale es el del elemento vinculado autorizado.

use crate::evidence::InstanceId;
use crate::tabhost::{json_string, Json};
use crate::webmcp::Snapshot;

/// Id de elemento tal como lo acepta la fachada de NextDraw
/// (texto de 1 a 200 caracteres).
pub const MAX_ELEMENT_ID_LEN: usize = 200;
/// Página máxima que la fachada acepta en `queryElements`.
pub const MAX_PAGE_LIMIT: usize = 200;
/// Páginas que el escaneo de respaldo puede recorrer como máximo:
/// acotar el recorrido es parte del contrato, no un detalle.
pub const MAX_SCAN_PAGES: usize = 16;
/// Caracteres máximos del texto vinculado que se conserva.
pub const MAX_TEXT_CHARS: usize = 8192;
/// Herramientas de lectura sin las que no hay resolución posible.
#[allow(dead_code)] // lo consume bridge_status_from_catalog (tests del catálogo)
pub const REQUIRED_READ_TOOLS: [&str; 2] = ["getElement", "queryElements"];

fn no_controls(value: &str) -> bool {
    !value.chars().any(|c| c < ' ' || c == '\u{7f}')
}

/// Id de elemento válido: 1..=200 caracteres sin controles.
pub fn valid_element_id(value: &str) -> bool {
    !value.is_empty() && value.len() <= MAX_ELEMENT_ID_LEN && no_controls(value)
}

/// Revisión válida: el contador de documento cruza como texto de
/// dígitos (la precisión de `f64` fundiría revisiones distintas).
pub fn valid_revision(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 20
        && value.bytes().all(|b| b.is_ascii_digit())
}

/// Sello de sesión válido: token corto sin controles ni comillas.
pub fn valid_stamp_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && no_controls(value)
        && !value.contains('"')
        && !value.contains('\\')
}

/// Identidad sellada en cada lectura ejecutada por el anfitrión:
/// qué instancia sirvió, de qué documento y fuente, en qué revisión
/// del documento y desde qué vista (zoom).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub instance: String,
    pub document: String,
    pub source: String,
    pub revision: String,
    pub view: String,
}

impl Stamp {
    pub fn validate(&self) -> bool {
        valid_stamp_token(&self.instance)
            && valid_stamp_token(&self.document)
            && valid_stamp_token(&self.source)
            && valid_revision(&self.revision)
            && valid_stamp_token(&self.view)
    }
}

/// Referencia capturada al marcar un contenedor: su identificador
/// estable y el sello de la sesión en ese instante. Una lectura
/// posterior solo resuelve si su sello coincide en instancia,
/// documento y fuente, y su revisión es la capturada.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectionRef {
    pub container_id: String,
    pub instance: InstanceId,
    pub document: String,
    pub source: String,
    pub revision: String,
    pub view: String,
}

/// Disponibilidad del puente de lectura, en el vocabulario del
/// adaptador de NextDraw: sin soporte del navegador lo que falta es
/// WebMCP; sin registro, las herramientas de lectura.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BridgeStatus {
    Available,
    Unsupported { missing: String },
    Denied { missing: String },
}

impl BridgeStatus {
    pub fn is_available(&self) -> bool {
        matches!(self, BridgeStatus::Available)
    }

    fn missing(&self) -> &str {
        match self {
            BridgeStatus::Available => "",
            BridgeStatus::Unsupported { missing } | BridgeStatus::Denied { missing } => missing,
        }
    }
}

/// El puente que el catálogo WebMCP (BEG-010) declara para un
/// documento: descubierto, jamás ejecutado desde aquí.
#[allow(dead_code)] // composición con BEG-010; el subcomando usa la transcripción
pub fn bridge_status_from_catalog(snap: &Snapshot) -> BridgeStatus {
    if !snap.supported {
        return BridgeStatus::Unsupported {
            missing: "WebMCP ausente en el navegador (sin navigator.modelContext ni \
                      document.modelContext): NextDraw no puede registrar sus herramientas \
                      de lectura"
                .to_string(),
        };
    }
    let absent: Vec<&str> = REQUIRED_READ_TOOLS
        .iter()
        .filter(|name| !snap.tools.iter().any(|t| &t.name == *name))
        .copied()
        .collect();
    if absent.is_empty() {
        BridgeStatus::Available
    } else {
        BridgeStatus::Unsupported {
            missing: format!(
                "herramientas de lectura de NextDraw no registradas en la página \
                 (consentimiento no dado o puente revocado); faltan: {}",
                absent.join(", ")
            ),
        }
    }
}

/// Elemento del contrato v1 reducido a los campos cerrados que el
/// adaptador conserva. Nada más cruza más allá de la lectura.
#[derive(Clone, Debug, PartialEq)]
pub struct ContractElement {
    pub id: String,
    pub kind: String,
    pub label_text: Option<String>,
    pub label_source: Option<String>,
    pub container: Option<String>,
    pub bound_text: Option<String>,
}

fn get<'a>(obj: &'a [(String, Json)], key: &str) -> Option<&'a Json> {
    obj.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn str_field(obj: &[(String, Json)], key: &str) -> Option<Option<String>> {
    match get(obj, key) {
        None => Some(None),
        Some(Json::Str(s)) => Some(Some(s.clone())),
        Some(Json::Null) => Some(None),
        _ => None,
    }
}

fn note_dropped(dropped: &mut Vec<String>, name: &str) {
    if !dropped.iter().any(|d| d == name) {
        dropped.push(name.to_string());
    }
}

/// Extrae un elemento del contrato v1 (`contract_element` en el
/// núcleo de NextDraw) conservando solo los campos cerrados; todo
/// campo presente fuera de la lista se anota en `dropped` y no se
/// conserva. `Err` nombra el defecto estructural.
pub fn parse_contract_element(
    value: &Json,
    dropped: &mut Vec<String>,
) -> Result<ContractElement, &'static str> {
    let obj = value.as_object().ok_or("element_not_object")?;
    for (key, _) in obj {
        if !["id", "kind", "label", "container", "bindings"].contains(&key.as_str()) {
            note_dropped(dropped, key);
        }
    }
    let id = match str_field(obj, "id") {
        Some(Some(s)) if valid_element_id(&s) => s,
        _ => return Err("bad_element_id"),
    };
    let kind = match str_field(obj, "kind") {
        Some(Some(s)) if !s.is_empty() && s.len() <= MAX_ELEMENT_ID_LEN && no_controls(&s) => s,
        _ => return Err("bad_element_kind"),
    };
    let (label_text, label_source) = match get(obj, "label") {
        None | Some(Json::Null) => (None, None),
        Some(Json::Obj(label)) => {
            for (key, _) in label {
                if !["text", "source"].contains(&key.as_str()) {
                    note_dropped(dropped, &format!("label.{key}"));
                }
            }
            let text = str_field(label, "text").ok_or("bad_label_text")?;
            let source = str_field(label, "source").ok_or("bad_label_source")?;
            (text, source)
        }
        _ => return Err("bad_label"),
    };
    let container = str_field(obj, "container").ok_or("bad_container")?;
    if let Some(c) = &container {
        if !valid_element_id(c) {
            return Err("bad_container");
        }
    }
    let bound_text = match get(obj, "bindings") {
        None | Some(Json::Null) => None,
        Some(Json::Obj(bindings)) => {
            for (key, _) in bindings {
                if key != "boundText" {
                    note_dropped(dropped, &format!("bindings.{key}"));
                }
            }
            let bound = str_field(bindings, "boundText").ok_or("bad_bound_text")?;
            if let Some(b) = &bound {
                if !valid_element_id(b) {
                    return Err("bad_bound_text");
                }
            }
            bound
        }
        _ => return Err("bad_bindings"),
    };
    Ok(ContractElement {
        id,
        kind,
        label_text,
        label_source,
        container,
        bound_text,
    })
}

/// Una lectura `getElement` ya ejecutada por el anfitrión autorizado,
/// con su sello. `element: None` es el rechazo tipado `unknown_id`
/// de la fachada.
#[derive(Clone, Debug, PartialEq)]
pub struct ElementRead {
    pub stamp: Stamp,
    pub element: Option<ContractElement>,
    pub dropped_fields: Vec<String>,
}

/// Una página `queryElements` ya ejecutada, con su sello y la
/// ventana declarada (`total`/`offset`/`nextOffset`).
#[derive(Clone, Debug, PartialEq)]
pub struct PageRead {
    pub stamp: Stamp,
    pub elements: Vec<ContractElement>,
    pub total: usize,
    pub offset: usize,
    pub next_offset: usize,
    pub dropped_fields: Vec<String>,
}

/// Fallo del transporte de lecturas (nunca del documento): la
/// lectura no llegó o llegó ininteligible.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadError {
    Transport(&'static str),
}

impl ReadError {
    fn reason(&self) -> String {
        match self {
            ReadError::Transport(r) => format!("transporte: {r}"),
        }
    }
}

/// Fuente de lecturas autorizadas ya ejecutadas. Begira no ejecuta
/// herramientas WebMCP: quien implemente esta fuente es el anfitrión
/// que consintió el puente (o el doble fiel de las pruebas, o la
/// transcripción que entra por stdin).
pub trait SceneSource {
    fn availability(&self) -> BridgeStatus;
    fn get_element(&mut self, id: &str) -> Result<ElementRead, ReadError>;
    fn query_text_page(&mut self, offset: usize, limit: usize) -> Result<PageRead, ReadError>;
}

/// Resultado de resolver un contenedor marcado. Solo `Resolved`
/// afirma un texto; cada otro desenlace dice por qué no y qué
/// identidad se vio, sin inventar un vínculo.
#[derive(Clone, Debug, PartialEq)]
pub enum Resolution {
    Resolved {
        container_id: String,
        text_id: String,
        text: String,
        text_truncated: bool,
        /// `boundText` (lo nombra el contenedor) o
        /// `container-backref` (página de textos que nombra al
        /// contenedor).
        via: &'static str,
        instance: String,
        document: String,
        source: String,
        revision: String,
        view: String,
        reads: usize,
        dropped_fields: Vec<String>,
    },
    /// La lectura llegó de otra instancia, otro documento u otra
    /// fuente: se descarta entera aunque el identificador coincida.
    ForeignDiscarded {
        container_id: String,
        expected_instance: String,
        expected_document: String,
        expected_source: String,
        seen_instance: String,
        seen_document: String,
        seen_source: String,
        reads: usize,
    },
    /// Mismo documento, otra revisión que la capturada al marcar:
    /// la referencia caducó y no se resuelve en silencio.
    StaleReference {
        container_id: String,
        expected_revision: String,
        seen_revision: String,
        reads: usize,
    },
    UnknownContainer {
        container_id: String,
    },
    /// El contenedor existe pero ningún texto lo nombra como
    /// contenedor. Su etiqueta propia (nombre/texto del autor) no
    /// se presenta como texto vinculado: no lo es.
    NoBoundText {
        container_id: String,
        scanned_elements: usize,
        /// El escaneo paginado alcanzó el tope sin agotar el total.
        capped: bool,
        reads: usize,
    },
    /// El vínculo declarado no cuadra en los dos sentidos (el
    /// texto no nombra a este contenedor, no es de texto o hay dos
    /// candidatos): no se elige ninguno en silencio.
    InconsistentLink {
        container_id: String,
        text_id: Option<String>,
        detail: &'static str,
        reads: usize,
    },
    /// Sin puente de lectura: no se lee nada y el recorrido humano
    /// (guía/pestaña compartida) sigue siendo la vía.
    NoBridge {
        missing: String,
    },
    ReadFailed {
        reason: String,
    },
}

enum StampVerdict {
    Current,
    Foreign,
    Stale,
}

/// Identidad y revisión de cada lectura contra la referencia:
/// ajeno manda sobre caducado (sin mismo documento, la revisión no
/// es comparable); la vista nunca decide.
fn stamp_verdict(reference: &SelectionRef, stamp: &Stamp) -> StampVerdict {
    if stamp.instance != reference.instance.as_str()
        || stamp.document != reference.document
        || stamp.source != reference.source
    {
        StampVerdict::Foreign
    } else if stamp.revision != reference.revision {
        StampVerdict::Stale
    } else {
        StampVerdict::Current
    }
}

fn foreign(
    reference: &SelectionRef,
    stamp: &Stamp,
    reads: usize,
) -> Resolution {
    Resolution::ForeignDiscarded {
        container_id: reference.container_id.clone(),
        expected_instance: reference.instance.as_str().to_string(),
        expected_document: reference.document.clone(),
        expected_source: reference.source.clone(),
        seen_instance: stamp.instance.clone(),
        seen_document: stamp.document.clone(),
        seen_source: stamp.source.clone(),
        reads,
    }
}

fn stale(reference: &SelectionRef, stamp: &Stamp, reads: usize) -> Resolution {
    Resolution::StaleReference {
        container_id: reference.container_id.clone(),
        expected_revision: reference.revision.clone(),
        seen_revision: stamp.revision.clone(),
        reads,
    }
}

fn clipped_text(raw: &str) -> (String, bool) {
    if raw.chars().count() <= MAX_TEXT_CHARS {
        (raw.to_string(), false)
    } else {
        (raw.chars().take(MAX_TEXT_CHARS).collect(), true)
    }
}

fn resolved(
    reference: &SelectionRef,
    stamp: &Stamp,
    text_element: &ContractElement,
    via: &'static str,
    reads: usize,
    dropped: &[String],
) -> Resolution {
    let raw = text_element.label_text.clone().unwrap_or_default();
    let (text, truncated) = clipped_text(&raw);
    Resolution::Resolved {
        container_id: reference.container_id.clone(),
        text_id: text_element.id.clone(),
        text,
        text_truncated: truncated,
        via,
        instance: stamp.instance.clone(),
        document: stamp.document.clone(),
        source: stamp.source.clone(),
        revision: stamp.revision.clone(),
        view: stamp.view.clone(),
        reads,
        dropped_fields: dropped.to_vec(),
    }
}

/// Verifica el texto candidato contra el contenedor en los dos
/// sentidos que el núcleo garantiza: el texto nombra al contenedor
/// (`container`) y su etiqueta es texto del autor (`source: text`).
fn check_text_element(
    reference: &SelectionRef,
    candidate: &ContractElement,
    reads: usize,
) -> Option<Resolution> {
    if candidate.kind != "text" {
        return Some(Resolution::InconsistentLink {
            container_id: reference.container_id.clone(),
            text_id: Some(candidate.id.clone()),
            detail: "kind_not_text",
            reads,
        });
    }
    if candidate.container.as_deref() != Some(reference.container_id.as_str()) {
        return Some(Resolution::InconsistentLink {
            container_id: reference.container_id.clone(),
            text_id: Some(candidate.id.clone()),
            detail: "container_mismatch",
            reads,
        });
    }
    if candidate.label_source.as_deref() != Some("text") {
        return Some(Resolution::InconsistentLink {
            container_id: reference.container_id.clone(),
            text_id: Some(candidate.id.clone()),
            detail: "label_source_not_text",
            reads,
        });
    }
    None
}

/// Resuelve el texto vinculado al contenedor de `reference` usando
/// solo lecturas autorizadas de `source`:
///
/// 1. `getElement(container)`: si nombra un `boundText`, ese es el
///    identificador estable del texto; se lee y se verifica en el
///    sentido inverso antes de afirmar nada.
/// 2. Si no lo nombra, escaneo paginado acotado de textos
///    (`queryElements` por páginas) buscando el que nombra al
///    contenedor; jamás la escena completa ni otros tipos.
///
/// Cada lectura se verifica contra el sello de la referencia
/// (instancia/documento/fuente y revisión) antes de usarla.
#[allow(unused_assignments)] // el sello avanza por página; solo manda el último
pub fn resolve(reference: &SelectionRef, source: &mut dyn SceneSource) -> Resolution {
    let status = source.availability();
    if !status.is_available() {
        return Resolution::NoBridge {
            missing: status.missing().to_string(),
        };
    }
    let mut reads = 0usize;
    let mut dropped: Vec<String> = Vec::new();

    let container_read = match source.get_element(&reference.container_id) {
        Ok(r) => r,
        Err(e) => return Resolution::ReadFailed { reason: e.reason() },
    };
    reads += 1;
    if !container_read.stamp.validate() {
        return Resolution::ReadFailed {
            reason: "sello de lectura inválido".to_string(),
        };
    }
    match stamp_verdict(reference, &container_read.stamp) {
        StampVerdict::Foreign => return foreign(reference, &container_read.stamp, reads),
        StampVerdict::Stale => return stale(reference, &container_read.stamp, reads),
        StampVerdict::Current => {}
    }
    for f in &container_read.dropped_fields {
        note_dropped(&mut dropped, f);
    }
    let container_read_stamp = container_read.stamp.clone();
    let container = match container_read.element {
        Some(e) => e,
        None => {
            return Resolution::UnknownContainer {
                container_id: reference.container_id.clone(),
            }
        }
    };

    if let Some(text_id) = &container.bound_text {
        let text_read = match source.get_element(text_id) {
            Ok(r) => r,
            Err(e) => return Resolution::ReadFailed { reason: e.reason() },
        };
        reads += 1;
        if !text_read.stamp.validate() {
            return Resolution::ReadFailed {
                reason: "sello de lectura inválido".to_string(),
            };
        }
        match stamp_verdict(reference, &text_read.stamp) {
            StampVerdict::Foreign => return foreign(reference, &text_read.stamp, reads),
            StampVerdict::Stale => return stale(reference, &text_read.stamp, reads),
            StampVerdict::Current => {}
        }
        for f in &text_read.dropped_fields {
            note_dropped(&mut dropped, f);
        }
        let candidate = match text_read.element {
            Some(e) => e,
            None => {
                return Resolution::InconsistentLink {
                    container_id: reference.container_id.clone(),
                    text_id: Some(text_id.clone()),
                    detail: "bound_text_unknown",
                    reads,
                }
            }
        };
        if let Some(bad) = check_text_element(reference, &candidate, reads) {
            return bad;
        }
        return resolved(
            reference,
            &text_read.stamp,
            &candidate,
            "boundText",
            reads,
            &dropped,
        );
    }

    // Respaldo paginado: solo textos, por páginas, con tope.
    let mut offset = 0usize;
    let mut scanned = 0usize;
    let mut found: Option<ContractElement> = None;
    // Último sello verificado: parte del contenedor y avanza por página.
    let mut last_stamp = container_read_stamp;
    loop {
        if reads >= MAX_SCAN_PAGES + 1 {
            return Resolution::NoBoundText {
                container_id: reference.container_id.clone(),
                scanned_elements: scanned,
                capped: true,
                reads,
            };
        }
        let page = match source.query_text_page(offset, MAX_PAGE_LIMIT) {
            Ok(p) => p,
            Err(e) => return Resolution::ReadFailed { reason: e.reason() },
        };
        reads += 1;
        if !page.stamp.validate() {
            return Resolution::ReadFailed {
                reason: "sello de lectura inválido".to_string(),
            };
        }
        match stamp_verdict(reference, &page.stamp) {
            StampVerdict::Foreign => return foreign(reference, &page.stamp, reads),
            StampVerdict::Stale => return stale(reference, &page.stamp, reads),
            StampVerdict::Current => {}
        }
        let expected_next = offset
            .saturating_add(page.elements.len())
            .min(page.total);
        if page.offset != offset
            || page.elements.len() > MAX_PAGE_LIMIT
            || page.next_offset != expected_next
        {
            return Resolution::ReadFailed {
                reason: "página incoherente (offset/nextOffset/total)".to_string(),
            };
        }
        for f in &page.dropped_fields {
            note_dropped(&mut dropped, f);
        }
        last_stamp = page.stamp.clone();
        for element in &page.elements {
            scanned += 1;
            if element.container.as_deref() == Some(reference.container_id.as_str()) {
                if found.is_some() {
                    return Resolution::InconsistentLink {
                        container_id: reference.container_id.clone(),
                        text_id: Some(element.id.clone()),
                        detail: "ambiguous_backref",
                        reads,
                    };
                }
                found = Some(element.clone());
            }
        }
        if page.next_offset >= page.total {
            break;
        }
        offset = page.next_offset;
    }
    match found {
        Some(candidate) => {
            if let Some(bad) = check_text_element(reference, &candidate, reads) {
                return bad;
            }
            // El sello de la última página es el vigente verificado
            // (su vista puede diferir de la capturada: eso no caduca).
            resolved(reference, &last_stamp, &candidate, "container-backref", reads, &dropped)
        }
        None => Resolution::NoBoundText {
            container_id: reference.container_id.clone(),
            scanned_elements: scanned,
            capped: false,
            reads,
        },
    }
}

impl Resolution {
    /// Línea JSON declarativa para stdout (una sola línea, como el
    /// resto de subcomandos). `resolved:false` nunca trae texto.
    pub fn to_json(&self) -> String {
        match self {
            Resolution::Resolved {
                container_id,
                text_id,
                text,
                text_truncated,
                via,
                instance,
                document,
                source,
                revision,
                view,
                reads,
                dropped_fields,
            } => {
                let dropped: Vec<String> =
                    dropped_fields.iter().map(|f| json_string(f)).collect();
                format!(
                    "{{\"resolved\":true,\"outcome\":\"resolved\",\"container_id\":{},\"text_id\":{},\
                     \"text\":{},\"text_truncated\":{},\"via\":{},\"instance\":{},\"document\":{},\
                     \"source\":{},\"revision\":{},\"view\":{},\"reads\":{},\"dropped_fields\":[{}]}}",
                    json_string(container_id),
                    json_string(text_id),
                    json_string(text),
                    text_truncated,
                    json_string(via),
                    json_string(instance),
                    json_string(document),
                    json_string(source),
                    json_string(revision),
                    json_string(view),
                    reads,
                    dropped.join(",")
                )
            }
            Resolution::ForeignDiscarded {
                container_id,
                expected_instance,
                expected_document,
                expected_source,
                seen_instance,
                seen_document,
                seen_source,
                reads,
            } => format!(
                "{{\"resolved\":false,\"outcome\":\"foreign_discarded\",\"container_id\":{},\
                 \"expected_instance\":{},\"expected_document\":{},\"expected_source\":{},\
                 \"seen_instance\":{},\"seen_document\":{},\"seen_source\":{},\"reads\":{}}}",
                json_string(container_id),
                json_string(expected_instance),
                json_string(expected_document),
                json_string(expected_source),
                json_string(seen_instance),
                json_string(seen_document),
                json_string(seen_source),
                reads
            ),
            Resolution::StaleReference {
                container_id,
                expected_revision,
                seen_revision,
                reads,
            } => format!(
                "{{\"resolved\":false,\"outcome\":\"stale_reference\",\"container_id\":{},\
                 \"expected_revision\":{},\"seen_revision\":{},\"reads\":{}}}",
                json_string(container_id),
                json_string(expected_revision),
                json_string(seen_revision),
                reads
            ),
            Resolution::UnknownContainer { container_id } => format!(
                "{{\"resolved\":false,\"outcome\":\"unknown_container\",\"container_id\":{}}}",
                json_string(container_id)
            ),
            Resolution::NoBoundText {
                container_id,
                scanned_elements,
                capped,
                reads,
            } => format!(
                "{{\"resolved\":false,\"outcome\":\"no_bound_text\",\"container_id\":{},\
                 \"scanned_elements\":{},\"capped\":{},\"reads\":{}}}",
                json_string(container_id),
                scanned_elements,
                capped,
                reads
            ),
            Resolution::InconsistentLink {
                container_id,
                text_id,
                detail,
                reads,
            } => format!(
                "{{\"resolved\":false,\"outcome\":\"inconsistent_link\",\"container_id\":{},\
                 \"text_id\":{},\"detail\":{},\"reads\":{}}}",
                json_string(container_id),
                match text_id {
                    Some(t) => json_string(t),
                    None => "null".to_string(),
                },
                json_string(detail),
                reads
            ),
            Resolution::NoBridge { missing } => format!(
                "{{\"resolved\":false,\"outcome\":\"no_bridge\",\"missing\":{},\
                 \"human_route\":true,\"human_route_note\":{}}}",
                json_string(missing),
                json_string(
                    "sin puente de lectura no se extrae la escena: el recorrido humano \
                     (guía y pestaña compartida) sigue disponible"
                )
            ),
            Resolution::ReadFailed { reason } => format!(
                "{{\"resolved\":false,\"outcome\":\"read_failed\",\"reason\":{}}}",
                json_string(reason)
            ),
        }
    }

    pub fn is_resolved(&self) -> bool {
        matches!(self, Resolution::Resolved { .. })
    }
}

/// Fuente de lecturas desde una transcripción JSONL por stdin: el
/// anfitrión autorizado ejecuta las herramientas del puente y vuelca
/// cada respuesta sellada; Begira solo valida. Nunca ejecuta
/// herramientas WebMCP (BEG-010).
///
/// Formatos por línea:
/// - `{"op":"availability","status":"available"|"unsupported"|"denied","missing":"…"}`
/// - `{"op":"getElement","id":"…","stamp":{…},"element":{…}|null}`
/// - `{"op":"queryTextPage","stamp":{…},"elements":[…],"total":N,"offset":N,"nextOffset":N}`
///
/// Cada lectura consume la siguiente línea de su tipo, en orden: un
/// desfase entre lo pedido y lo transcrito es un fallo de transporte,
/// nunca una resolución inventada.
pub struct TranscriptSource {
    availability: BridgeStatus,
    availability_seen: bool,
    get_reads: std::collections::VecDeque<(String, ElementRead)>,
    pages: std::collections::VecDeque<PageRead>,
    poisoned: Option<&'static str>,
}

fn parse_stamp(obj: &[(String, Json)]) -> Result<Stamp, &'static str> {
    let field = |key: &str| -> Result<String, &'static str> {
        match get(obj, key) {
            Some(Json::Str(s)) => Ok(s.clone()),
            _ => Err("bad_stamp_field"),
        }
    };
    let stamp = Stamp {
        instance: field("instance")?,
        document: field("document")?,
        source: field("source")?,
        revision: field("revision")?,
        view: field("view")?,
    };
    if stamp.validate() {
        Ok(stamp)
    } else {
        Err("bad_stamp")
    }
}

fn parse_usize(obj: &[(String, Json)], key: &str) -> Result<usize, &'static str> {
    match get(obj, key) {
        Some(Json::Num(n)) if *n >= 0.0 && n.fract() == 0.0 && *n <= usize::MAX as f64 => {
            Ok(*n as usize)
        }
        _ => Err("bad_number"),
    }
}

impl TranscriptSource {
    /// Construye la fuente desde las líneas de la transcripción. Una
    /// línea ininteligible envenena la fuente: toda lectura pedida
    /// después fallará como transporte, no se adivinará.
    pub fn from_lines(lines: &[String]) -> TranscriptSource {
        let mut source = TranscriptSource {
            availability: BridgeStatus::Available,
            availability_seen: false,
            get_reads: std::collections::VecDeque::new(),
            pages: std::collections::VecDeque::new(),
            poisoned: None,
        };
        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            if let Err(reason) = source.push_line(line) {
                source.poisoned = Some(reason);
                break;
            }
        }
        source
    }

    fn push_line(&mut self, line: &str) -> Result<(), &'static str> {
        let value = crate::tabhost::parse_json(line).map_err(|_| "bad_json_line")?;
        let obj = value.as_object().ok_or("line_not_object")?;
        let op = match get(obj, "op") {
            Some(Json::Str(s)) => s.clone(),
            _ => return Err("bad_op"),
        };
        match op.as_str() {
            "availability" => {
                let status = match get(obj, "status") {
                    Some(Json::Str(s)) => s.clone(),
                    _ => return Err("bad_availability_status"),
                };
                let missing = match get(obj, "missing") {
                    None | Some(Json::Null) => String::new(),
                    Some(Json::Str(s)) => s.clone(),
                    _ => return Err("bad_availability_missing"),
                };
                self.availability = match status.as_str() {
                    "available" => BridgeStatus::Available,
                    "unsupported" => BridgeStatus::Unsupported { missing },
                    "denied" => BridgeStatus::Denied { missing },
                    _ => return Err("bad_availability_status"),
                };
                self.availability_seen = true;
                Ok(())
            }
            "getElement" => {
                let id = match get(obj, "id") {
                    Some(Json::Str(s)) if valid_element_id(s) => s.clone(),
                    _ => return Err("bad_get_id"),
                };
                let stamp_obj = match get(obj, "stamp") {
                    Some(Json::Obj(o)) => o.clone(),
                    _ => return Err("bad_stamp"),
                };
                let stamp = parse_stamp(&stamp_obj)?;
                let mut dropped = Vec::new();
                let element = match get(obj, "element") {
                    Some(Json::Null) | None => None,
                    Some(v) => Some(parse_contract_element(v, &mut dropped)?),
                };
                self.get_reads.push_back((
                    id,
                    ElementRead {
                        stamp,
                        element,
                        dropped_fields: dropped,
                    },
                ));
                Ok(())
            }
            "queryTextPage" => {
                let stamp_obj = match get(obj, "stamp") {
                    Some(Json::Obj(o)) => o.clone(),
                    _ => return Err("bad_stamp"),
                };
                let stamp = parse_stamp(&stamp_obj)?;
                let items = match get(obj, "elements") {
                    Some(Json::Arr(items)) => items.clone(),
                    _ => return Err("bad_elements"),
                };
                if items.len() > MAX_PAGE_LIMIT {
                    return Err("page_over_limit");
                }
                let mut dropped = Vec::new();
                let mut elements = Vec::with_capacity(items.len());
                for item in &items {
                    elements.push(parse_contract_element(item, &mut dropped)?);
                }
                self.pages.push_back(PageRead {
                    stamp,
                    elements,
                    total: parse_usize(obj, "total")?,
                    offset: parse_usize(obj, "offset")?,
                    next_offset: parse_usize(obj, "nextOffset")?,
                    dropped_fields: dropped,
                });
                Ok(())
            }
            _ => Err("unknown_op"),
        }
    }
}

impl SceneSource for TranscriptSource {
    fn availability(&self) -> BridgeStatus {
        if let Some(reason) = self.poisoned {
            return BridgeStatus::Unsupported {
                missing: format!("transcripción de lecturas inutilizable: {reason}"),
            };
        }
        let _ = self.availability_seen;
        self.availability.clone()
    }

    fn get_element(&mut self, id: &str) -> Result<ElementRead, ReadError> {
        if let Some(reason) = self.poisoned {
            return Err(ReadError::Transport(reason));
        }
        match self.get_reads.pop_front() {
            Some((want, read)) if want == id => Ok(read),
            _ => Err(ReadError::Transport("transcript_mismatch_getElement")),
        }
    }

    fn query_text_page(&mut self, offset: usize, _limit: usize) -> Result<PageRead, ReadError> {
        if let Some(reason) = self.poisoned {
            return Err(ReadError::Transport(reason));
        }
        match self.pages.pop_front() {
            Some(page) if page.offset == offset => Ok(page),
            _ => Err(ReadError::Transport("transcript_mismatch_queryTextPage")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabhost::parse_json;
    use std::collections::VecDeque;

    /// Doble fiel de la página de NextDraw, construido SOLO desde
    /// las superficies públicas reales encontradas: el contrato v1
    /// de `contract_element` (crates/nextdraw-core/src/semantic.rs),
    /// las cuatro herramientas de lectura de `docs/webmcp.md` y las
    /// respuestas de la fachada. No es la app real: la app real en
    /// este entorno no expone WebMCP (sonda guardada en
    /// tests/fixtures/beg-017/sonda-nextdraw.txt).
    struct DobleFiel {
        availability: BridgeStatus,
        gets: VecDeque<ElementRead>,
        pages: VecDeque<PageRead>,
        get_calls: usize,
        page_calls: usize,
    }

    impl DobleFiel {
        fn new(availability: BridgeStatus) -> Self {
            DobleFiel {
                availability,
                gets: VecDeque::new(),
                pages: VecDeque::new(),
                get_calls: 0,
                page_calls: 0,
            }
        }
        fn element(json: &str) -> ContractElement {
            let value = parse_json(json).expect("fixture JSON válido");
            let mut dropped = Vec::new();
            parse_contract_element(&value, &mut dropped).expect("fixture de contrato v1")
        }
        fn stamp(revision: &str, view: &str) -> Stamp {
            Stamp {
                instance: "inst-a".to_string(),
                document: "doc-a".to_string(),
                source: "webmcp-doc-a".to_string(),
                revision: revision.to_string(),
                view: view.to_string(),
            }
        }
        fn get(&mut self, stamp: Stamp, json: &str) {
            let value = parse_json(json).expect("fixture JSON válido");
            let mut dropped = Vec::new();
            let element = parse_contract_element(&value, &mut dropped).expect("contrato v1");
            self.gets.push_back(ElementRead {
                stamp,
                element: Some(element),
                dropped_fields: dropped,
            });
        }
        fn get_unknown(&mut self, stamp: Stamp) {
            self.gets.push_back(ElementRead {
                stamp,
                element: None,
                dropped_fields: Vec::new(),
            });
        }
        fn page(&mut self, stamp: Stamp, jsons: &[&str], total: usize, offset: usize) {
            let elements: Vec<ContractElement> = jsons.iter().map(|j| Self::element(j)).collect();
            let next_offset = offset.saturating_add(elements.len()).min(total);
            self.pages.push_back(PageRead {
                stamp,
                elements,
                total,
                offset,
                next_offset,
                dropped_fields: vec!["bounds".to_string(), "meta".to_string()],
            });
        }
    }

    impl SceneSource for DobleFiel {
        fn availability(&self) -> BridgeStatus {
            self.availability.clone()
        }
        fn get_element(&mut self, _id: &str) -> Result<ElementRead, ReadError> {
            self.get_calls += 1;
            self.gets.pop_front().ok_or(ReadError::Transport("sin lectura guionizada"))
        }
        fn query_text_page(&mut self, _offset: usize, _limit: usize) -> Result<PageRead, ReadError> {
            self.page_calls += 1;
            self.pages.pop_front().ok_or(ReadError::Transport("sin página guionizada"))
        }
    }

    fn reference(container: &str) -> SelectionRef {
        SelectionRef {
            container_id: container.to_string(),
            instance: InstanceId::new("inst-a").expect("instancia válida"),
            document: "doc-a".to_string(),
            source: "webmcp-doc-a".to_string(),
            revision: "7".to_string(),
            view: "100%".to_string(),
        }
    }

    // Forma exacta de contract_element en NextDraw, con geometría y
    // metadatos que el adaptador debe descartar.
    const CONTAINER: &str = r#"{"id":"box-1","kind":"rectangle","order":0,
        "label":{"text":"Etiqueta contenedor","source":"bound-text"},
        "meta":{"name":"Caja","alt":null,"description":null},
        "bounds":{"x":10.0,"y":20.0,"width":120.0,"height":80.0,"angle":0.0},
        "frame":null,"groups":[],"locked":false,"container":null,"directed":false,
        "bindings":{"start":null,"end":null,"boundText":"txt-1","attached":[]},
        "capabilities":{"readable":true,"editable":true}}"#;
    const TEXT: &str = r#"{"id":"txt-1","kind":"text","order":1,
        "label":{"text":"Hola, texto vinculado","source":"text"},
        "meta":{"name":null,"alt":null,"description":null},
        "bounds":{"x":15.0,"y":40.0,"width":100.0,"height":20.0,"angle":0.0},
        "frame":null,"groups":[],"locked":false,"container":"box-1","directed":false,
        "bindings":{"start":null,"end":null,"boundText":null,"attached":[]},
        "capabilities":{"readable":true,"editable":true}}"#;
    const TEXT_2: &str = r#"{"id":"txt-2","kind":"text","order":2,
        "label":{"text":"Otro texto sin contenedor","source":"text"},
        "meta":{"name":null,"alt":null,"description":null},
        "bounds":{"x":0.0,"y":0.0,"width":50.0,"height":10.0,"angle":0.0},
        "frame":null,"groups":[],"locked":false,"container":null,"directed":false,
        "bindings":{"start":null,"end":null,"boundText":null,"attached":[]},
        "capabilities":{"readable":true,"editable":true}}"#;

    #[test]
    fn resuelve_por_bound_text_con_identidad_y_vista() {
        let mut doble = DobleFiel::new(BridgeStatus::Available);
        doble.get(DobleFiel::stamp("7", "100%"), CONTAINER);
        doble.get(DobleFiel::stamp("7", "100%"), TEXT);
        let out = resolve(&reference("box-1"), &mut doble);
        let json = out.to_json();
        assert!(out.is_resolved(), "{json}");
        assert!(json.contains(r#""text_id":"txt-1""#), "{json}");
        assert!(json.contains(r#""text":"Hola, texto vinculado""#), "{json}");
        assert!(json.contains(r#""via":"boundText""#), "{json}");
        assert!(json.contains(r#""document":"doc-a""#), "{json}");
        assert!(json.contains(r#""revision":"7""#), "{json}");
        assert!(json.contains(r#""view":"100%""#), "{json}");
        // Campos cerrados: ni geometrías ni textos ajenos salen; el
        // descarte solo constan como nombres en dropped_fields.
        assert!(!json.contains("\"x\":"), "{json}");
        assert!(!json.contains("Etiqueta contenedor"), "{json}");
        assert!(!json.contains("Otro texto"), "{json}");
        assert!(json.contains("\"bounds\""), "el descarte queda como evidencia: {json}");
        assert_eq!(doble.page_calls, 0, "la vía directa no escanea");
    }

    #[test]
    fn cambio_de_zoom_no_rompe_la_resolucion() {
        // La referencia se capturó al 100%; la lectura llega al 150%.
        // La vista se conserva, no caduca ni descarta.
        let mut doble = DobleFiel::new(BridgeStatus::Available);
        doble.get(DobleFiel::stamp("7", "150%"), CONTAINER);
        doble.get(DobleFiel::stamp("7", "150%"), TEXT);
        let out = resolve(&reference("box-1"), &mut doble);
        let json = out.to_json();
        assert!(out.is_resolved(), "{json}");
        assert!(json.contains(r#""view":"150%""#), "{json}");
    }

    #[test]
    fn servidor_ajeno_con_mismo_id_se_descarta() {
        // Otro documento sirve un elemento con el mismo id estable:
        // coincide el identificador, no la identidad. Se descarta.
        let mut ajena = DobleFiel::stamp("7", "100%");
        ajena.document = "doc-b".to_string();
        ajena.source = "webmcp-doc-b".to_string();
        ajena.instance = "inst-b".to_string();
        let mut doble = DobleFiel::new(BridgeStatus::Available);
        doble.get(ajena, CONTAINER);
        let out = resolve(&reference("box-1"), &mut doble);
        let json = out.to_json();
        assert!(!out.is_resolved(), "{json}");
        assert!(json.contains(r#""outcome":"foreign_discarded""#), "{json}");
        assert!(json.contains(r#""seen_document":"doc-b""#), "{json}");
        assert!(json.contains(r#""expected_document":"doc-a""#), "{json}");
        assert!(!json.contains("Hola"), "ningún texto ajeno sale: {json}");
        assert_eq!(doble.get_calls, 1, "no se sigue leyendo tras descartar");
    }

    #[test]
    fn referencia_caducada_se_marca_no_se_resuelve() {
        // Misma instancia/documento/fuente, revisión posterior a la
        // capturada al marcar (7 → 8): caducada, jamás resuelta.
        let mut doble = DobleFiel::new(BridgeStatus::Available);
        doble.get(DobleFiel::stamp("8", "100%"), CONTAINER);
        let out = resolve(&reference("box-1"), &mut doble);
        let json = out.to_json();
        assert_eq!(out.is_resolved(), false, "{json}");
        assert!(json.contains(r#""outcome":"stale_reference""#), "{json}");
        assert!(json.contains(r#""expected_revision":"7""#), "{json}");
        assert!(json.contains(r#""seen_revision":"8""#), "{json}");
        assert_eq!(doble.get_calls, 1);
    }

    #[test]
    fn segunda_lectura_caducada_tampoco_resuelve() {
        let mut doble = DobleFiel::new(BridgeStatus::Available);
        doble.get(DobleFiel::stamp("7", "100%"), CONTAINER);
        doble.get(DobleFiel::stamp("9", "100%"), TEXT);
        let out = resolve(&reference("box-1"), &mut doble);
        assert!(out.to_json().contains(r#""outcome":"stale_reference""#), "{}", out.to_json());
    }

    #[test]
    fn sin_puente_no_se_lee_nada_y_queda_el_recorrido_humano() {
        let mut doble = DobleFiel::new(BridgeStatus::Unsupported {
            missing: "WebMCP ausente en el navegador".to_string(),
        });
        let out = resolve(&reference("box-1"), &mut doble);
        let json = out.to_json();
        assert!(json.contains(r#""outcome":"no_bridge""#), "{json}");
        assert!(json.contains(r#""human_route":true"#), "{json}");
        assert_eq!(doble.get_calls + doble.page_calls, 0, "sin puente no hay lecturas");
    }

    #[test]
    fn catalogo_sin_webmcp_o_sin_herramientas_explica_que_falta() {
        let snap = Snapshot::default();
        match bridge_status_from_catalog(&snap) {
            BridgeStatus::Unsupported { missing } => {
                assert!(missing.contains("modelContext"), "{missing}");
            }
            other => panic!("se esperaba unsupported, llegó {other:?}"),
        }
        let mut snap = Snapshot {
            supported: true,
            surface: "navigator.modelContext".to_string(),
            enumerable: true,
            tools: Vec::new(),
        };
        match bridge_status_from_catalog(&snap) {
            BridgeStatus::Unsupported { missing } => {
                assert!(missing.contains("getElement"), "{missing}");
                assert!(missing.contains("queryElements"), "{missing}");
            }
            other => panic!("se esperaba unsupported, llegó {other:?}"),
        }
        // Con las dos herramientas de lectura registradas: disponible.
        for name in REQUIRED_READ_TOOLS {
            snap.tools.push(crate::webmcp::ToolEntry {
                name: name.to_string(),
                kind: "tool".to_string(),
                origin: "https://example.invalid".to_string(),
                frame: "principal".to_string(),
                description: String::new(),
                params: Vec::new(),
                effects: vec!["read".to_string()],
                effects_status: "declared".to_string(),
                form_id: String::new(),
                form_name: String::new(),
                form_linked: false,
                identity: String::new(),
                generation: 0,
                invalid_reason: None,
            });
        }
        assert_eq!(bridge_status_from_catalog(&snap), BridgeStatus::Available);
    }

    #[test]
    fn contenedor_sin_bound_text_se_busca_por_paginas() {
        const BOX: &str = r#"{"id":"box-2","kind":"rectangle","order":0,
            "label":{"text":null,"source":"none"},
            "meta":{"name":"Sin vínculo directo","alt":null,"description":null},
            "bounds":{"x":0.0,"y":0.0,"width":90.0,"height":40.0,"angle":0.0},
            "frame":null,"groups":[],"locked":false,"container":null,"directed":false,
            "bindings":{"start":null,"end":null,"boundText":null,"attached":[]},
            "capabilities":{"readable":true,"editable":true}}"#;
        const TEXT_BOX2: &str = r#"{"id":"txt-9","kind":"text","order":5,
            "label":{"text":"Texto de box-2 en página dos","source":"text"},
            "meta":{"name":null,"alt":null,"description":null},
            "bounds":{"x":0.0,"y":0.0,"width":60.0,"height":10.0,"angle":0.0},
            "frame":null,"groups":[],"locked":false,"container":"box-2","directed":false,
            "bindings":{"start":null,"end":null,"boundText":null,"attached":[]},
            "capabilities":{"readable":true,"editable":true}}"#;
        let mut doble = DobleFiel::new(BridgeStatus::Available);
        doble.get(DobleFiel::stamp("7", "100%"), BOX);
        doble.page(DobleFiel::stamp("7", "100%"), &[TEXT_2], 2, 0);
        doble.page(DobleFiel::stamp("7", "100%"), &[TEXT_BOX2], 2, 1);
        let out = resolve(&reference("box-2"), &mut doble);
        let json = out.to_json();
        assert!(out.is_resolved(), "{json}");
        assert!(json.contains(r#""via":"container-backref""#), "{json}");
        assert!(json.contains("Texto de box-2 en página dos"), "{json}");
        assert!(!json.contains("Otro texto sin contenedor"), "{json}");
        assert_eq!(doble.page_calls, 2);
    }

    #[test]
    fn contenedor_sin_texto_no_confunde_su_etiqueta_propia() {
        const BOX: &str = r#"{"id":"box-3","kind":"ellipse","order":0,
            "label":{"text":"Solo nombre propio","source":"name"},
            "meta":{"name":"Solo nombre propio","alt":null,"description":null},
            "bounds":{"x":0.0,"y":0.0,"width":90.0,"height":40.0,"angle":0.0},
            "frame":null,"groups":[],"locked":false,"container":null,"directed":false,
            "bindings":{"start":null,"end":null,"boundText":null,"attached":[]},
            "capabilities":{"readable":true,"editable":true}}"#;
        let mut doble = DobleFiel::new(BridgeStatus::Available);
        doble.get(DobleFiel::stamp("7", "100%"), BOX);
        doble.page(DobleFiel::stamp("7", "100%"), &[TEXT_2], 1, 0);
        let out = resolve(&reference("box-3"), &mut doble);
        let json = out.to_json();
        assert!(!out.is_resolved(), "{json}");
        assert!(json.contains(r#""outcome":"no_bound_text""#), "{json}");
        assert!(!json.contains("Solo nombre propio"), "{json}");
    }

    #[test]
    fn bound_text_que_no_nombra_al_contenedor_es_inconsistente() {
        const TEXT_OTHER: &str = r#"{"id":"txt-1","kind":"text","order":1,
            "label":{"text":"Liga a otra caja","source":"text"},
            "meta":{"name":null,"alt":null,"description":null},
            "bounds":{"x":0.0,"y":0.0,"width":60.0,"height":10.0,"angle":0.0},
            "frame":null,"groups":[],"locked":false,"container":"box-ajena","directed":false,
            "bindings":{"start":null,"end":null,"boundText":null,"attached":[]},
            "capabilities":{"readable":true,"editable":true}}"#;
        let mut doble = DobleFiel::new(BridgeStatus::Available);
        doble.get(DobleFiel::stamp("7", "100%"), CONTAINER);
        doble.get(DobleFiel::stamp("7", "100%"), TEXT_OTHER);
        let out = resolve(&reference("box-1"), &mut doble);
        let json = out.to_json();
        assert!(!out.is_resolved(), "{json}");
        assert!(json.contains(r#""outcome":"inconsistent_link""#), "{json}");
        assert!(json.contains(r#""detail":"container_mismatch""#), "{json}");
        assert!(!json.contains("Liga a otra caja"), "{json}");
    }

    #[test]
    fn contenedor_desconocido_no_inventa_texto() {
        let mut doble = DobleFiel::new(BridgeStatus::Available);
        doble.get_unknown(DobleFiel::stamp("7", "100%"));
        let out = resolve(&reference("nope"), &mut doble);
        assert!(out.to_json().contains(r#""outcome":"unknown_container""#), "{}", out.to_json());
        assert_eq!(doble.page_calls, 0);
    }

    #[test]
    fn pagina_ajena_en_el_escaneo_se_descarta() {
        const BOX: &str = r#"{"id":"box-2","kind":"rectangle","order":0,
            "label":{"text":null,"source":"none"},
            "meta":{"name":null,"alt":null,"description":null},
            "bounds":{"x":0.0,"y":0.0,"width":90.0,"height":40.0,"angle":0.0},
            "frame":null,"groups":[],"locked":false,"container":null,"directed":false,
            "bindings":{"start":null,"end":null,"boundText":null,"attached":[]},
            "capabilities":{"readable":true,"editable":true}}"#;
        const TEXT_BOX2: &str = r#"{"id":"txt-9","kind":"text","order":5,
            "label":{"text":"Texto ajeno","source":"text"},
            "meta":{"name":null,"alt":null,"description":null},
            "bounds":{"x":0.0,"y":0.0,"width":60.0,"height":10.0,"angle":0.0},
            "frame":null,"groups":[],"locked":false,"container":"box-2","directed":false,
            "bindings":{"start":null,"end":null,"boundText":null,"attached":[]},
            "capabilities":{"readable":true,"editable":true}}"#;
        let mut ajena = DobleFiel::stamp("7", "100%");
        ajena.document = "doc-b".to_string();
        let mut doble = DobleFiel::new(BridgeStatus::Available);
        doble.get(DobleFiel::stamp("7", "100%"), BOX);
        doble.page(ajena, &[TEXT_BOX2], 1, 0);
        let out = resolve(&reference("box-2"), &mut doble);
        let json = out.to_json();
        assert!(json.contains(r#""outcome":"foreign_discarded""#), "{json}");
        assert!(!json.contains("Texto ajeno"), "{json}");
    }

    #[test]
    fn tipos_de_id_y_revision_se_validan() {
        assert!(valid_element_id("550e8400-e29b-41d4-a716-446655440000"));
        assert!(!valid_element_id(""));
        assert!(!valid_element_id(&"x".repeat(201)));
        assert!(valid_revision("0"));
        assert!(valid_revision("18446744073709551615"));
        assert!(!valid_revision("7.5"));
        assert!(!valid_revision("rev-7"));
        assert!(!valid_revision(""));
    }
}
