//! BEG-018 — Recepción de confirmaciones de NextDraw sin provocar
//! guardado: saber si la revisión de una persona se conservó
//! espontáneamente escuchando solo el recibo natural.
//!
//! Superficies reales de **esta** versión de NextDraw (solo lectura;
//! sonda en `tests/fixtures/beg-018/sonda-recibo-natural.txt`):
//!
//! - **No existe `onDelta`.** Ningún símbolo con ese nombre en el
//!   cliente, el núcleo ni la documentación (solo variables locales
//!   ajenas: `selectionDelta`, `rotationDeltaAt`).
//! - **No existe `whenSaved`.** Ninguna función con ese nombre ni
//!   variante en el cliente.
//! - El recibo natural de persistencia es `options.onChange` de
//!   `createNextDrawApp` (`client/create-app.mjs`): el anfitrión que
//!   monta el editor registra un oyente y NextDraw lo dispara
//!   **solo tras escribir** — en `client/autosave.mjs`, la rama
//!   `outcome.written` de `commit`, junto a `tabWatch.announce`—
//!   con el documento ya guardado. La página de demostración no
//!   registra oyente (`client/index.js` pasa `{}`); la página
//!   embebible sí (`client/embed-page.mjs` acumula en
//!   `window.__events`): ese es el patrón de anfitrión de prueba.
//! - **`whenIdle()` sí solicita escritura**: el asa pública
//!   `window.__app.whenIdle` (`client/idle.mjs`) llama a
//!   `save()`, que hace `persistScheduler.request` + `flush` —
//!   escribe el documento en el momento de la espera. Llamarla
//!   falsea la prueba: la espera provocaría el guardado que dice
//!   observar. Igual: `destroy()` vacía lo debido al salir. El
//!   observador de Begira **jamás** llama a `whenIdle` ni a ningún
//!   equivalente que solicite escritura; su firma no admite esa
//!   capacidad (no recibe sesión, asa ni funciones: solo la
//!   identidad esperada y los recibos ya escuchados), así que
//!   `write_calls` y `when_idle_calls` son 0 por construcción.
//!
//! Clasificación de cada evento escuchado:
//!
//! - `saved`: el canal natural anterior (en esta versión, solo
//!   acredita si además coincide en identidad exacta).
//! - `painted` / `export`: el contrato actual no emite eventos de
//!   pintado ni de exportación en la página; si un anfitrión los
//!   declara, se clasifican como tales y **nunca** acreditan un
//!   guardado, aunque traigan la revisión esperada.
//! - `unclassified`: clase ausente o desconocida; se declara y
//!   tampoco acredita jamás.
//!
//! Identidad: el sello cerrado de BEG-017 (`nextdraw::Stamp`).
//! Como allí, instancia/documento/fuente y revisión deben coincidir
//! exactamente para acreditar; la vista (zoom) no forma parte de la
//! identidad de la revisión —el contador del kernel
//! (`documentRevision()`, texto de dígitos) cuenta solo el
//! documento— y se conserva tal cual en el recibo que confirma.
//! Un recibo guardado de otro documento se descarta entero y uno
//! de una revisión anterior (confirmación tardía) no acredita la
//! última edición. Sin recibo coincidente el resultado queda
//! **sin confirmar**: no hay concepto de éxito por espera agotada.
//!
//! Revisión del productor (BEG-044): la que acredita un recibo
//! guardado es la conservada al confirmarse —en `onDelta` o en el
//! momento del argumento confirmado de `onChange`—, jamás la que
//! la pantalla muestra al empaquetar el recibo después. Un recibo
//! del productor en la revisión 1 con la pantalla ya en la 2 solo
//! confirma la 1 y declara la 2 pendiente (`confirmada_parcial`);
//! sin ese sello de revisión el veredicto es falta de evidencia
//! (`sin_sello`), nunca guardado, aunque el sello empaquetado
//! coincida con la esperada. El informe conserva siempre la
//! revisión del productor confirmada y la pendiente.
//!
//! Procedencia de cada recibo, como en BEG-035: la escucha
//! autorizada del anfitrión que consintió el canal, o el doble
//! fiel de las pruebas construido desde la forma pública real
//! (`onChange` tras escribir), etiquetado como tal.

use crate::nextdraw::{valid_revision, Stamp};
use crate::representation;
use crate::jsonwire::{json_string, parse_json, Json};

/// Revisión del informe de escucha, en cada salida.
pub const WATCH_REVISION: &str = "begira.vigia-guardado/1";
/// Canal natural de persistencia en esta versión.
pub const RECEIPT_CHANNEL: &str = "onChange";
/// Hechos de versión declarados en cada salida: qué no existe y
/// qué sí escribe, para que la espera nunca se lea como neutra.
pub const VERSION_NOTE: &str = "en esta versión de NextDraw no existen onDelta ni whenSaved: \
    el recibo natural de persistencia es options.onChange (disparado solo tras escribir), \
    y whenIdle() sí solicita escritura (request+flush), por eso nunca se llama";
/// Procedencias admitidas del recibo (BEG-035).
const PROVENANCE_AUTHORIZED: &str = "autorizada";
const PROVENANCE_DOUBLE: &str = "doble-fiel";
/// Máximo de recibos que una entrada puede declarar.
pub const MAX_RECEIPTS: usize = 1024;

fn valid_provenance(value: &str) -> bool {
    value == PROVENANCE_AUTHORIZED || value == PROVENANCE_DOUBLE
}

/// Clase declarada de un evento escuchado. Solo `Saved` puede
/// acreditar una conservación, y solo con identidad exacta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceiptKind {
    Saved,
    Painted,
    Export,
    Unclassified,
}

impl ReceiptKind {
    #[allow(dead_code)] // vocabulario cerrado de la clase; lo consume el montaje QA
    pub fn as_str(self) -> &'static str {
        match self {
            ReceiptKind::Saved => "saved",
            ReceiptKind::Painted => "painted",
            ReceiptKind::Export => "export",
            ReceiptKind::Unclassified => "unclassified",
        }
    }
}

/// Vocabulario cerrado de clases; cualquier otra cosa (incluida la
/// ausencia) es `Unclassified`: se declara y nunca acredita.
fn classify(raw: Option<&str>) -> ReceiptKind {
    match raw {
        Some("saved") => ReceiptKind::Saved,
        Some("painted") => ReceiptKind::Painted,
        Some("export") => ReceiptKind::Export,
        _ => ReceiptKind::Unclassified,
    }
}

/// Un recibo ya escuchado por el anfitrión, sellado con la
/// identidad de la sesión que lo sirvió. Sin texto del autor: solo
/// identidad, clase y procedencia. `producer_revision` es la
/// revisión del productor conservada al confirmarse el guardado
/// (en `onDelta` o en el argumento confirmado de `onChange`); es
/// la única que puede acreditar, y su ausencia en un guardado es
/// falta de evidencia (`sin_sello`), nunca un guardado.
#[derive(Clone, Debug, PartialEq)]
pub struct Receipt {
    pub stamp: Stamp,
    pub kind: ReceiptKind,
    pub provenance: String,
    pub producer_revision: Option<String>,
}

impl Receipt {
    pub fn validate(&self) -> bool {
        self.stamp.validate()
            && valid_provenance(&self.provenance)
            && self
                .producer_revision
                .as_deref()
                .map(valid_revision)
                .unwrap_or(true)
    }
}

/// Orden numérico entre revisiones (dígitos ya validados, máx. 20:
/// caben en `u128`). `None` si alguna no parsea.
fn revision_ord(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    Some(a.parse::<u128>().ok()?.cmp(&b.parse::<u128>().ok()?))
}

/// Un recibo tal como llegó a la escucha: válido y clasificable, o
/// descartado en la entrada con su motivo. Un descartado nunca
/// acredita, pero queda contado: que un recibo llegara roto es un
/// hecho, no silencio.
#[derive(Clone, Debug, PartialEq)]
pub enum ParsedReceipt {
    Valid(Receipt),
    Discarded(&'static str),
}

/// Informe de la escucha: si la revisión esperada quedó conservada
/// espontáneamente, qué clases se vieron, qué se descartó y por
/// qué, y los contadores del observador en cero por construcción.
#[derive(Clone, Debug, PartialEq)]
pub struct WatchReport {
    pub confirmed: bool,
    /// `confirmado`, `confirmada_parcial`, `sin_sello`, `sin_recibo`,
    /// `sin_recibo_guardado` o `recibos_no_coincidentes`.
    pub reason: &'static str,
    pub saved_receipts: usize,
    pub painted_receipts: usize,
    pub export_receipts: usize,
    pub unclassified_receipts: usize,
    pub discarded_receipts: usize,
    pub discard_reasons: Vec<String>,
    pub confirming_stamp: Option<Stamp>,
    /// Última revisión del productor confirmada por un recibo
    /// guardado del mismo documento (BEG-044); acompaña siempre al
    /// veredicto, también en la confirmación parcial.
    pub producer_revision: Option<String>,
    /// Revisión esperada/en pantalla aún sin confirmar; `None` solo
    /// cuando la esperada quedó confirmada.
    pub pending_revision: Option<String>,
    pub write_calls: usize,
    pub when_idle_calls: usize,
    pub dropped_fields: Vec<String>,
}

fn push_reason(reasons: &mut Vec<String>, reason: &str) {
    if !reasons.iter().any(|r| r == reason) {
        reasons.push(reason.to_string());
    }
}

/// Escucha pasiva: decide si entre los recibos ya escuchados hay
/// uno de guardado que acredite exactamente la revisión esperada.
/// Pura y sin capacidad de escritura: la firma no admite sesión,
/// asa pública ni función alguna que guardar — solo la identidad
/// esperada y los recibos. Sin recibo coincidente el resultado es
/// sin confirmar; ninguna espera convierte la ausencia en éxito.
pub fn watch(expected: &Stamp, receipts: &[ParsedReceipt]) -> WatchReport {
    let mut report = WatchReport {
        confirmed: false,
        reason: "sin_recibo",
        saved_receipts: 0,
        painted_receipts: 0,
        export_receipts: 0,
        unclassified_receipts: 0,
        discarded_receipts: 0,
        discard_reasons: Vec::new(),
        confirming_stamp: None,
        producer_revision: None,
        pending_revision: None,
        write_calls: 0,
        when_idle_calls: 0,
        dropped_fields: Vec::new(),
    };
    let mut saw_saved_mismatch = false;
    let mut saw_partial = false;
    let mut saw_sin_sello = false;
    for parsed in receipts {
        let receipt = match parsed {
            ParsedReceipt::Discarded(reason) => {
                report.discarded_receipts += 1;
                push_reason(&mut report.discard_reasons, reason);
                continue;
            }
            ParsedReceipt::Valid(r) => r,
        };
        if !receipt.validate() {
            report.discarded_receipts += 1;
            push_reason(&mut report.discard_reasons, "invalid_receipt");
            continue;
        }
        match receipt.kind {
            ReceiptKind::Painted => report.painted_receipts += 1,
            ReceiptKind::Export => report.export_receipts += 1,
            ReceiptKind::Unclassified => report.unclassified_receipts += 1,
            ReceiptKind::Saved => {
                report.saved_receipts += 1;
                // Identidad BEG-017: ajeno manda sobre caducado (sin
                // mismo documento, la revisión no es comparable); la
                // vista nunca decide. La revisión que compara es la
                // del productor al confirmarse (BEG-044), no la del
                // sello empaquetado: sin sello del productor no hay
                // evidencia y jamás se acredita.
                if receipt.stamp.instance != expected.instance
                    || receipt.stamp.document != expected.document
                    || receipt.stamp.source != expected.source
                {
                    report.discarded_receipts += 1;
                    push_reason(&mut report.discard_reasons, "foreign_discarded");
                    saw_saved_mismatch = true;
                } else {
                    match receipt.producer_revision.as_deref() {
                        None => {
                            report.discarded_receipts += 1;
                            push_reason(&mut report.discard_reasons, "sin_sello");
                            saw_sin_sello = true;
                        }
                        Some(producer) => {
                            let is_latest = match &report.producer_revision {
                                None => true,
                                Some(current) => {
                                    revision_ord(producer, current)
                                        == Some(std::cmp::Ordering::Greater)
                                }
                            };
                            if is_latest {
                                report.producer_revision = Some(producer.to_string());
                            }
                            if producer == expected.revision {
                                if !report.confirmed {
                                    report.confirmed = true;
                                    let mut confirming = receipt.stamp.clone();
                                    confirming.revision = producer.to_string();
                                    report.confirming_stamp = Some(confirming);
                                }
                            } else if revision_ord(producer, &expected.revision)
                                == Some(std::cmp::Ordering::Less)
                            {
                                // Confirma su revisión, no la esperada:
                                // parcial, no descarte (BEG-044).
                                saw_partial = true;
                            } else {
                                report.discarded_receipts += 1;
                                push_reason(&mut report.discard_reasons, "stale_revision");
                                saw_saved_mismatch = true;
                            }
                        }
                    }
                }
            }
        }
    }
    report.pending_revision = if report.confirmed {
        None
    } else {
        Some(expected.revision.clone())
    };
    report.reason = if report.confirmed {
        "confirmado"
    } else if receipts.is_empty() {
        "sin_recibo"
    } else if saw_partial {
        "confirmada_parcial"
    } else if saw_sin_sello
        || report
            .discard_reasons
            .iter()
            .any(|r| r == "sin_sello" || r == "invalid_stamp")
    {
        "sin_sello"
    } else if saw_saved_mismatch {
        "recibos_no_coincidentes"
    } else {
        "sin_recibo_guardado"
    };
    report
}

fn stamp_json(stamp: &Stamp) -> String {
    format!(
        "{{\"instance\":{},\"document\":{},\"source\":{},\"revision\":{},\"view\":{}}}",
        json_string(&stamp.instance),
        json_string(&stamp.document),
        json_string(&stamp.source),
        json_string(&stamp.revision),
        json_string(&stamp.view)
    )
}

impl WatchReport {
    /// Línea JSON declarativa para stdout (una sola línea, como el
    /// resto de subcomandos). `confirmed:false` nunca se presenta
    /// como conservación acreditada.
    pub fn render_json(&self, expected: &Stamp) -> String {
        let reasons: Vec<String> = self
            .discard_reasons
            .iter()
            .map(|r| json_string(r))
            .collect();
        let dropped: Vec<String> = self.dropped_fields.iter().map(|f| json_string(f)).collect();
        format!(
            "{{\"state\":\"ok\",\"task\":\"BEG-018\",\"revision\":{},\"receipt_channel\":{},\
             \"version_note\":{},\"confirmed\":{},\"reason\":{},\"saved_receipts\":{},\
             \"painted_receipts\":{},\"export_receipts\":{},\"unclassified_receipts\":{},\
             \"discarded_receipts\":{},\"discard_reasons\":[{}],\"confirming_stamp\":{},\
             \"expected_stamp\":{},\"producer_revision\":{},\"pending_revision\":{},\
             \"write_calls\":{},\"when_idle_calls\":{},\"dropped_fields\":[{}]}}",
            json_string(WATCH_REVISION),
            json_string(RECEIPT_CHANNEL),
            json_string(VERSION_NOTE),
            self.confirmed,
            json_string(self.reason),
            self.saved_receipts,
            self.painted_receipts,
            self.export_receipts,
            self.unclassified_receipts,
            self.discarded_receipts,
            reasons.join(","),
            self.confirming_stamp
                .as_ref()
                .map(stamp_json)
                .unwrap_or_else(|| "null".to_string()),
            stamp_json(expected),
            self.producer_revision
                .as_deref()
                .map(json_string)
                .unwrap_or_else(|| "null".to_string()),
            self.pending_revision
                .as_deref()
                .map(json_string)
                .unwrap_or_else(|| "null".to_string()),
            self.write_calls,
            self.when_idle_calls,
            dropped.join(",")
        )
    }
}

// ── Entrada JSON (recibos ya escuchados, nunca una espera) ──

/// Entrada completa de `begira nextdraw watch`: la identidad
/// esperada y los recibos que el anfitrión de prueba escuchó del
/// canal natural, ya disponibles. Begira no espera a NextDraw ni
/// le pide nada: decide sobre lo recibido.
#[derive(Clone, Debug, PartialEq)]
pub struct WatchInput {
    pub expected: Stamp,
    pub receipts: Vec<ParsedReceipt>,
    pub dropped: Vec<String>,
}

fn parse_receipt(value: &Json, dropped: &mut Vec<String>) -> ParsedReceipt {
    let Some(obj) = value.as_object() else {
        return ParsedReceipt::Discarded("invalid_receipt");
    };
    representation::note_dropped(
        dropped,
        obj,
        &["kind", "provenance", "stamp", "producer_revision"],
        "receipts.",
    );
    // Precedencia de descarte: primero el sello, después la
    // procedencia y el sello del productor; la clase nunca descarta
    // (lo desconocido se clasifica sin-clasificar y no acredita).
    // Sin sello en absoluto: falta de evidencia (`sin_sello`); con
    // sello presente pero inválido: `invalid_stamp`.
    let stamp = match representation::obj_get(obj, "stamp") {
        Some(v) => match representation::parse_stamp(v, dropped) {
            Ok(s) if s.validate() => s,
            _ => return ParsedReceipt::Discarded("invalid_stamp"),
        },
        None => return ParsedReceipt::Discarded("sin_sello"),
    };
    let provenance = match representation::str_field(obj, "provenance") {
        Ok(p) if valid_provenance(&p) => p,
        _ => return ParsedReceipt::Discarded("invalid_provenance"),
    };
    // BEG-044: la revisión del productor conservada al confirmarse.
    // Presente pero no es un sello de revisión válido: sin evidencia.
    let producer_revision = match representation::obj_get(obj, "producer_revision") {
        None | Some(Json::Null) => None,
        Some(Json::Str(s)) if valid_revision(s) => Some(s.clone()),
        _ => return ParsedReceipt::Discarded("sin_sello"),
    };
    let kind = match representation::obj_get(obj, "kind") {
        Some(Json::Str(s)) => classify(Some(s.as_str())),
        _ => ReceiptKind::Unclassified,
    };
    ParsedReceipt::Valid(Receipt {
        stamp,
        kind,
        provenance,
        producer_revision,
    })
}

/// Parsea la entrada completa desde el JSON mínimo del crate. Los
/// campos fuera de las listas cerradas se anotan en
/// `dropped_fields` y no se conservan, como en BEG-017/019/035.
/// Los defectos de un recibo no invalidan la entrada: ese recibo
/// queda descartado con su motivo y nunca acredita.
pub fn parse_input(text: &str) -> Result<WatchInput, String> {
    let root = parse_json(text).map_err(|_| "json inválido".to_string())?;
    let obj = root.as_object().ok_or("raíz no objeto")?;
    let mut dropped: Vec<String> = Vec::new();
    representation::note_dropped(&mut dropped, obj, &["expected", "receipts"], "");
    let expected_v = representation::obj_get(obj, "expected").ok_or("sin expected")?;
    let expected = representation::parse_stamp(expected_v, &mut dropped)?;
    if !expected.validate() {
        return Err("expected fuera de formato".to_string());
    }
    let arr = match representation::obj_get(obj, "receipts") {
        Some(Json::Arr(a)) => a,
        _ => return Err("receipts ausente o no array".to_string()),
    };
    if arr.len() > MAX_RECEIPTS {
        return Err("demasiados recibos".to_string());
    }
    let receipts: Vec<ParsedReceipt> = arr
        .iter()
        .map(|item| parse_receipt(item, &mut dropped))
        .collect();
    Ok(WatchInput {
        expected,
        receipts,
        dropped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp(revision: &str, view: &str) -> Stamp {
        Stamp {
            instance: "inst-a".to_string(),
            document: "doc-a".to_string(),
            source: "onChange-embed".to_string(),
            revision: revision.to_string(),
            view: view.to_string(),
        }
    }

    fn expected() -> Stamp {
        stamp("9", "100%")
    }

    fn receipt(stamp: Stamp, kind: ReceiptKind) -> ParsedReceipt {
        let producer_revision = Some(stamp.revision.clone());
        ParsedReceipt::Valid(Receipt {
            stamp,
            kind,
            provenance: "autorizada".to_string(),
            producer_revision,
        })
    }

    fn receipt_producer(stamp: Stamp, producer_revision: Option<&str>) -> ParsedReceipt {
        ParsedReceipt::Valid(Receipt {
            stamp,
            kind: ReceiptKind::Saved,
            provenance: "autorizada".to_string(),
            producer_revision: producer_revision.map(str::to_string),
        })
    }

    fn assert_zero_counters(r: &WatchReport) {
        assert_eq!(r.write_calls, 0, "{r:?}");
        assert_eq!(r.when_idle_calls, 0, "{r:?}");
    }

    #[test]
    fn autoguardado_normal_acredita_solo_al_llegar_el_recibo_esperado() {
        // Pintado primero (no acredita), guardado después: acredita.
        let r = watch(
            &expected(),
            &[
                receipt(stamp("9", "100%"), ReceiptKind::Painted),
                receipt(stamp("9", "100%"), ReceiptKind::Saved),
            ],
        );
        assert!(r.confirmed, "{r:?}");
        assert_eq!(r.reason, "confirmado", "{r:?}");
        assert_eq!(r.saved_receipts, 1, "{r:?}");
        assert_eq!(r.painted_receipts, 1, "{r:?}");
        assert_eq!(r.confirming_stamp, Some(stamp("9", "100%")), "{r:?}");
        assert_zero_counters(&r);
    }

    #[test]
    fn autoguardado_interrumpido_sin_recibo_queda_sin_confirmar() {
        let r = watch(&expected(), &[]);
        assert!(!r.confirmed, "{r:?}");
        assert_eq!(r.reason, "sin_recibo", "{r:?}");
        assert_zero_counters(&r);
    }

    #[test]
    fn confirmacion_de_revision_anterior_solo_confirma_esa_revision() {
        // BEG-044: confirma la 7 del productor; la 9 en pantalla
        // queda pendiente y no se acredita.
        let r = watch(
            &expected(),
            &[receipt(stamp("7", "100%"), ReceiptKind::Saved)],
        );
        assert!(!r.confirmed, "{r:?}");
        assert_eq!(r.reason, "confirmada_parcial", "{r:?}");
        assert_eq!(r.producer_revision, Some("7".to_string()), "{r:?}");
        assert_eq!(r.pending_revision, Some("9".to_string()), "{r:?}");
        assert_eq!(r.discarded_receipts, 0, "{r:?}");
        assert_zero_counters(&r);
        // La anterior no basta, pero si después llega la esperada, acredita.
        let r = watch(
            &expected(),
            &[
                receipt(stamp("7", "100%"), ReceiptKind::Saved),
                receipt(stamp("9", "100%"), ReceiptKind::Saved),
            ],
        );
        assert!(r.confirmed, "{r:?}");
        assert_eq!(r.producer_revision, Some("9".to_string()), "{r:?}");
        assert_eq!(r.pending_revision, None, "{r:?}");
        assert_zero_counters(&r);
    }

    #[test]
    fn productor_1_con_pantalla_2_solo_confirma_la_1() {
        // El sello empaquetado trae la revisión de pantalla (2); la
        // del productor al confirmarse fue la 1. Solo confirma la 1.
        let r = watch(
            &stamp("2", "100%"),
            &[receipt_producer(stamp("2", "100%"), Some("1"))],
        );
        assert!(!r.confirmed, "{r:?}");
        assert_eq!(r.reason, "confirmada_parcial", "{r:?}");
        assert_eq!(r.producer_revision, Some("1".to_string()), "{r:?}");
        assert_eq!(r.pending_revision, Some("2".to_string()), "{r:?}");
        assert_eq!(r.confirming_stamp, None, "{r:?}");
        assert_eq!(r.discarded_receipts, 0, "{r:?}");
        assert_zero_counters(&r);
    }

    #[test]
    fn guardado_sin_sello_del_productor_es_falta_de_evidencia() {
        let r = watch(&expected(), &[receipt_producer(stamp("9", "100%"), None)]);
        assert!(!r.confirmed, "{r:?}");
        assert_eq!(r.reason, "sin_sello", "{r:?}");
        assert_eq!(r.producer_revision, None, "{r:?}");
        assert_eq!(r.pending_revision, Some("9".to_string()), "{r:?}");
        assert!(
            r.discard_reasons.contains(&"sin_sello".to_string()),
            "{r:?}"
        );
        assert_zero_counters(&r);
    }

    #[test]
    fn dos_documentos_no_mezclan_sus_recibos() {
        let mut foreign = stamp("2", "100%");
        foreign.document = "doc-b".to_string();
        let r = watch(
            &stamp("2", "100%"),
            &[
                receipt_producer(stamp("1", "100%"), Some("1")),
                receipt_producer(foreign, Some("2")),
            ],
        );
        assert!(!r.confirmed, "{r:?}");
        assert_eq!(r.reason, "confirmada_parcial", "{r:?}");
        assert_eq!(r.producer_revision, Some("1".to_string()), "{r:?}");
        assert_eq!(r.pending_revision, Some("2".to_string()), "{r:?}");
        assert!(
            r.discard_reasons.contains(&"foreign_discarded".to_string()),
            "{r:?}"
        );
        assert_zero_counters(&r);
    }

    #[test]
    fn confirmacion_de_otro_documento_se_descarta_entera() {
        let mut foreign = stamp("9", "100%");
        foreign.document = "doc-b".to_string();
        let r = watch(&expected(), &[receipt(foreign, ReceiptKind::Saved)]);
        assert!(!r.confirmed, "{r:?}");
        assert_eq!(r.reason, "recibos_no_coincidentes", "{r:?}");
        assert!(
            r.discard_reasons.contains(&"foreign_discarded".to_string()),
            "{r:?}"
        );
        assert_zero_counters(&r);
    }

    #[test]
    fn pintado_exportacion_y_sin_clasificar_no_se_confunden_con_guardado() {
        let r = watch(
            &expected(),
            &[
                receipt(stamp("9", "100%"), ReceiptKind::Painted),
                receipt(stamp("9", "100%"), ReceiptKind::Export),
                receipt(stamp("9", "100%"), ReceiptKind::Unclassified),
            ],
        );
        assert!(!r.confirmed, "{r:?}");
        assert_eq!(r.reason, "sin_recibo_guardado", "{r:?}");
        assert_eq!(r.painted_receipts, 1, "{r:?}");
        assert_eq!(r.export_receipts, 1, "{r:?}");
        assert_eq!(r.unclassified_receipts, 1, "{r:?}");
        assert_eq!(r.saved_receipts, 0, "{r:?}");
        assert_zero_counters(&r);
    }

    #[test]
    fn la_vista_no_decide_y_lo_invalido_nunca_acredita() {
        // Zoom distinto, misma revisión: acredita (BEG-017).
        let r = watch(
            &expected(),
            &[receipt(stamp("9", "150%"), ReceiptKind::Saved)],
        );
        assert!(r.confirmed, "{r:?}");
        assert_zero_counters(&r);
        // Recibo descartado en entrada: no acredita aunque «fuera» el esperado.
        let r = watch(&expected(), &[ParsedReceipt::Discarded("invalid_stamp")]);
        assert!(!r.confirmed, "{r:?}");
        assert_eq!(r.discarded_receipts, 1, "{r:?}");
        assert!(
            r.discard_reasons.contains(&"invalid_stamp".to_string()),
            "{r:?}"
        );
        assert_zero_counters(&r);
    }
}
