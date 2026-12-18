//! BEG-034 — Una única regla Rust de recorte (¿hay clipping?) compartida
//! entre el navegador (Worker web) y el escritorio (componente local).
//!
//! DECISIÓN DE MOTORES (documentada, no implícita):
//! - La regla es este módulo puro, std-only, sin wasmtime ni SO:
//!   `src/clipping.rs` es la ÚNICA fuente de la lógica.
//! - Motor de escritorio: librería nativa del propio crate `begira`
//!   (`evaluate_wire` en proceso + subcomando `begira clipping`).
//!   Justificación: es código propio (no necesita el aislamiento de
//!   terceros de BEG-033) y su contrato OP/F de operaciones lentas/
//!   fallidas no puede expresar veredicto de recorte con unidades,
//!   revisión y razones tipadas sin romper su vocabulario cerrado.
//! - Motor web: el invitado `rules/clipping-guest` incluye ESTE
//!   fichero por `#[path]` y lo compila a `wasm32-unknown-unknown`
//!   para instanciarlo en un Worker del navegador (como la demo
//!   BEG-032), con un host JS mínimo (sin imports) y oráculo wasmtime
//!   local solo para la comparación exhaustiva en tests.
//! - NINGÚN artefacto binario cruza targets por suposición: cada
//!   motor compila la misma fuente para su target y la equivalencia
//!   se demuestra ejecutando ambos (nativo vs WASM instanciado),
//!   nunca asumiendo compatibilidad navegador↔WASI (fuera de alcance).
//!
//! La regla: por objeto, compara la medida declarada con la caja
//! disponible. Afirma recorte solo si hay fuente usable en ambos
//! lados, mismas unidades y misma escala, y evidencia sin huecos
//! relevantes. En caso contrario NO afirma y conserva la razón
//! tipada (precedencia determinista: hueco > falta > escala):
//! - `hueco_relevante`: lote declarado incompleto, secuencia con
//!   duplicados o no contigua desde 1 (pérdida inicial o interior).
//!   El orden de llegada NO importa: el hueco se calcula sobre el
//!   conjunto de `seq`, así que desorden ≠ pérdida.
//! - `falta_fuente`: medida o caja ausentes/incompletas (sin ancho,
//!   sin unidades o sin escala declarados) en la entrada vigente
//!   (la de mayor `seq`) del objeto.
//! - `escala_distinta`: unidades o factor de escala distintos entre
//!   medida y caja. No se convierte entre unidades: se declara.
//!
//! Salida al agente (AC#3): resumen acotado — revisión de la regla,
//! identidad de la evidencia, veredicto por objeto, unidades cuando
//! se afirma y razón cuando no. Nunca eventos por glifo, nunca el
//! texto medido (esta API ni siquiera tiene campo de texto) y nunca
//! los anchos: solo ids y veredictos.
//!
//! Formato de entrada (el mismo texto para ambos motores), TSV:
//!   `H\t<evidence_id>\t<complete|incomplete>`
//!   `E\t<seq>\t<object_id>\t<med>\t<med_unidad>\t<med_escala>\t<caja>\t<caja_unidad>\t<caja_escala>`
//! Anchos en milli-unidades enteras (u64); escala en permil (1000 =
//! 1,0×); `-` = campo ausente. Un trío (ancho, unidad, escala) con
//! algún `-` se trata como fuente ausente → `falta_fuente`.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fmt;

/// Revisión de la regla, identificada en cada veredicto (AC#1).
pub const RULE_REVISION: &str = "begira.clipping/1";
/// Versión del contrato de entrada/salida (handshake del invitado).
pub const CONTRACT_VERSION: i32 = 1;
/// Tope de entradas por lote (recurso acotado en ambos motores).
pub const MAX_ENTRIES: usize = 4096;
const MAX_ID_LEN: usize = 64;

/// Unidades admitidas (vocabulario cerrado; otra cosa = lote inválido).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Px,
    Pt,
    Mm,
    Cm,
    In,
}

impl Unit {
    pub fn as_str(self) -> &'static str {
        match self {
            Unit::Px => "px",
            Unit::Pt => "pt",
            Unit::Mm => "mm",
            Unit::Cm => "cm",
            Unit::In => "in",
        }
    }

    fn parse(token: &str) -> Option<Self> {
        match token {
            "px" => Some(Unit::Px),
            "pt" => Some(Unit::Pt),
            "mm" => Some(Unit::Mm),
            "cm" => Some(Unit::Cm),
            "in" => Some(Unit::In),
            _ => None,
        }
    }
}

/// Razón concreta de no-afirmación (vocabulario cerrado, AC#2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    FaltaFuente,
    EscalaDistinta,
    HuecoRelevante,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Reason::FaltaFuente => "falta_fuente",
            Reason::EscalaDistinta => "escala_distinta",
            Reason::HuecoRelevante => "hueco_relevante",
        }
    }
}

/// Veredicto por objeto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerdictKind {
    RecorteConfirmado,
    SinRecorte,
    NoAfirmable,
}

impl VerdictKind {
    pub fn as_str(self) -> &'static str {
        match self {
            VerdictKind::RecorteConfirmado => "recorte_confirmado",
            VerdictKind::SinRecorte => "sin_recorte",
            VerdictKind::NoAfirmable => "no_afirmable",
        }
    }
}

/// Una medida declarada: ancho en milli-unidades, unidad y escala.
/// Sin campo de texto por construcción: la regla no puede filtrarlo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Measurement {
    pub width_milli: u64,
    pub units: Unit,
    pub scale_permille: u32,
}

/// Una entrada de evidencia (un evento ya guardado, no por glifo:
/// solo identidad, posición en la secuencia y medida/caja).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub seq: u64,
    pub object_id: String,
    pub measured: Option<Measurement>,
    pub available: Option<Measurement>,
}

/// Lote de evidencia de UN objeto de revisión (una evidencia guardada
/// o el lote junto a la aplicación). Mezclar evidencias es imposible
/// por construcción: la API recibe un lote y no conserva estado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Batch {
    pub evidence_id: String,
    pub declared_complete: bool,
    pub entries: Vec<Entry>,
}

/// Veredicto de un objeto: unidades solo cuando se afirma; razón
/// solo cuando no se afirma. Sin anchos (referencia acotada, AC#3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectVerdict {
    pub object_id: String,
    pub kind: VerdictKind,
    pub units: Option<Unit>,
    pub reason: Option<Reason>,
}

/// Resumen acotado que recibe el agente.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    pub rule_revision: &'static str,
    pub contract_version: i32,
    pub evidence_id: String,
    /// Ordenados por `object_id`: el resumen no depende del orden
    /// de llegada de las entradas (desorden ≠ distinto veredicto).
    pub verdicts: Vec<ObjectVerdict>,
    pub confirmed: usize,
    pub sin_recorte: usize,
    pub no_afirmable: usize,
}

/// Error de lote inválido: se declara, nunca se afirma un veredicto.
///
/// Es la única vía de error de las fronteras [`parse_wire`],
/// [`evaluate_wire`] y [`parse_collection_cases`] de este módulo:
/// cualquier entrada fuera del contrato (cabecera ausente o
/// duplicada, campos de más o de menos, id no admitido, unidad
/// fuera del vocabulario cerrado, escala cero o no numérica,
/// `seq` cero o no numérica, más de [`MAX_ENTRIES`] entradas o
/// línea de tipo desconocido) llega aquí con la razón concreta en
/// `reason`, nunca como un veredicto parcial.
#[derive(Clone, Debug)]
pub enum ClipError {
    /// Lote fuera del contrato de entrada; `reason` nombra la
    /// línea o el campo y el valor rechazado.
    InvalidBatch { reason: String },
}

impl ClipError {
    /// Tipo estable del error en la salida (`invalid_batch` en la
    /// línea `X` del invitado WASM y en `begira clipping`).
    pub fn kind(&self) -> &'static str {
        "invalid_batch"
    }
}

impl fmt::Display for ClipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClipError::InvalidBatch { reason } => write!(f, "lote inválido: {reason}"),
        }
    }
}

impl std::error::Error for ClipError {}

fn invalid(reason: impl Into<String>) -> ClipError {
    ClipError::InvalidBatch {
        reason: reason.into(),
    }
}

fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.chars().count() <= MAX_ID_LEN
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
}

/// Un trío (ancho, unidad, escala) del cable: todo `-` o todo presente
/// es fuente usable/ausente; mezcla = fuente incompleta (None →
/// `falta_fuente`), nunca un número inventado. Unidad desconocida o
/// escala 0 con el resto presente = lote inválido declarado.
fn parse_trio(
    width: &str,
    unit: &str,
    scale: &str,
    ctx: &str,
) -> Result<Option<Measurement>, ClipError> {
    if width == "-" && unit == "-" && scale == "-" {
        return Ok(None);
    }
    if width == "-" || unit == "-" || scale == "-" {
        return Ok(None);
    }
    let width_milli: u64 = width
        .parse()
        .map_err(|_| invalid(format!("ancho no numérico en {ctx}: {width:?}")))?;
    let units = Unit::parse(unit)
        .ok_or_else(|| invalid(format!("unidad fuera del vocabulario en {ctx}: {unit:?}")))?;
    let scale_permille: u32 = scale
        .parse()
        .map_err(|_| invalid(format!("escala no numérica en {ctx}: {scale:?}")))?;
    if scale_permille == 0 {
        return Err(invalid(format!("escala cero en {ctx}")));
    }
    Ok(Some(Measurement {
        width_milli,
        units,
        scale_permille,
    }))
}

/// Parsea el cable TSV compartido por ambos motores. Es el mismo
/// código en nativo y en WASM: un lote inválido se rechaza igual
/// en los dos (sin veredicto, con la razón declarada).
///
/// # Errores
///
/// Devuelve [`ClipError::InvalidBatch`] con la razón concreta
/// (línea y campo) ante: sin cabecera de evidencia, cabecera
/// duplicada, cabecera sin 3 campos, `evidence_id` u `object_id`
/// no admitidos (vacío, más de 64 caracteres o caracteres fuera de
/// `[A-Za-z0-9._-/]`), completitud fuera de
/// `complete|incomplete`, entrada antes de la cabecera, entrada
/// sin 9 campos, `seq` no numérica o cero, ancho o escala no
/// numéricos, unidad fuera del vocabulario cerrado
/// (`px|pt|mm|cm|in`), escala cero, más de [`MAX_ENTRIES`]
/// entradas o tipo de línea desconocido.
///
/// # Efectos
///
/// Función pura: no guarda estado entre llamadas y no conserva el
/// texto crudo más allá del [`Batch`] devuelto. Un trío
/// (ancho, unidad, escala) con algún `-` no es error: se trata
/// como fuente ausente (`measured`/`available` en `None`) y la
/// regla lo declara después como `falta_fuente`.
///
/// # Ejemplo
///
/// ```text
/// H\tev-1\tcomplete
/// E\t1\tobj-1\t12000\tpx\t1000\t10000\tpx\t1000
/// ```
///
/// produce un [`Batch`] de una entrada con medida de 12000
/// milli-px y caja de 10000 milli-px para `obj-1` (ver
/// [`evaluate_wire`] para el veredicto).
pub fn parse_wire(text: &str) -> Result<Batch, ClipError> {
    let mut evidence_id: Option<String> = None;
    let mut declared_complete = false;
    let mut entries: Vec<Entry> = Vec::new();
    for (lineno, line) in text.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('\t').collect();
        match parts[0] {
            "H" => {
                if evidence_id.is_some() {
                    return Err(invalid(format!(
                        "cabecera duplicada en línea {}",
                        lineno + 1
                    )));
                }
                if parts.len() != 3 {
                    return Err(invalid(format!(
                        "cabecera sin 3 campos en línea {}",
                        lineno + 1
                    )));
                }
                if !valid_id(parts[1]) {
                    return Err(invalid(format!("evidence_id no permitido: {:?}", parts[1])));
                }
                declared_complete = match parts[2] {
                    "complete" => true,
                    "incomplete" => false,
                    other => {
                        return Err(invalid(format!(
                            "completitud fuera del vocabulario: {other:?}"
                        )))
                    }
                };
                evidence_id = Some(parts[1].to_string());
            }
            "E" => {
                if evidence_id.is_none() {
                    return Err(invalid("entrada antes de la cabecera"));
                }
                if parts.len() != 9 {
                    return Err(invalid(format!(
                        "entrada sin 9 campos en línea {}",
                        lineno + 1
                    )));
                }
                let seq: u64 = parts[1]
                    .parse()
                    .map_err(|_| invalid(format!("seq no numérica: {:?}", parts[1])))?;
                if seq == 0 {
                    return Err(invalid("seq cero: la secuencia empieza en 1"));
                }
                if !valid_id(parts[2]) {
                    return Err(invalid(format!("object_id no permitido: {:?}", parts[2])));
                }
                let ctx = format!("seq {seq}");
                let measured = parse_trio(parts[3], parts[4], parts[5], &ctx)?;
                let available = parse_trio(parts[6], parts[7], parts[8], &ctx)?;
                entries.push(Entry {
                    seq,
                    object_id: parts[2].to_string(),
                    measured,
                    available,
                });
                if entries.len() > MAX_ENTRIES {
                    return Err(invalid(format!(
                        "demasiadas entradas: más de {MAX_ENTRIES}"
                    )));
                }
            }
            other => {
                return Err(invalid(format!(
                    "tipo de línea desconocido en línea {}: {other:?}",
                    lineno + 1
                )))
            }
        }
    }
    match evidence_id {
        Some(id) => Ok(Batch {
            evidence_id: id,
            declared_complete,
            entries,
        }),
        None => Err(invalid("sin cabecera de evidencia")),
    }
}

/// Hueco relevante: declarado incompleto, o conjunto de `seq` con
/// duplicados, o no contiguo desde 1 (pérdida inicial o interior).
/// Se calcula sobre el conjunto, no sobre el orden de llegada.
fn has_relevant_gap(batch: &Batch) -> bool {
    if !batch.declared_complete {
        return true;
    }
    let mut seqs: Vec<u64> = batch.entries.iter().map(|e| e.seq).collect();
    seqs.sort_unstable();
    seqs.windows(2).any(|w| w[0] == w[1])
        || seqs.iter().enumerate().any(|(i, s)| *s != (i as u64) + 1)
}

/// Evalúa la regla sobre UN lote (función pura: sin estado entre
/// lotes, imposible contaminar una evidencia con otra).
///
/// # Efectos
///
/// No muta `batch` ni conserva estado entre llamadas. Por objeto
/// manda la entrada vigente (la de mayor `seq`); el orden de
/// llegada no afecta al resultado. Los veredictos salen ordenados
/// por `object_id`. Precedencia determinista al no afirmar:
/// `hueco_relevante` (lote incompleto, `seq` duplicados o no
/// contiguos desde 1) > `falta_fuente` (medida o caja ausentes en
/// la entrada vigente) > `escala_distinta` (unidades o escala
/// distintas; nunca se convierte). Solo afirma
/// `recorte_confirmado` o `sin_recorte` con ambas fuentes
/// presentes, mismas unidades y misma escala, y lleva las
/// unidades solo en ese caso.
///
/// # Ejemplo
///
/// Con el [`Batch`] del ejemplo de [`parse_wire`], el veredicto
/// único es `recorte_confirmado` en `px` (12000 > 10000 a igual
/// unidad y escala); véase [`evaluate_wire`].
pub fn evaluate(batch: &Batch) -> Summary {
    let gap = has_relevant_gap(batch);
    let mut by_object: BTreeMap<&str, &Entry> = BTreeMap::new();
    for entry in &batch.entries {
        let slot = by_object.entry(entry.object_id.as_str()).or_insert(entry);
        if entry.seq > slot.seq {
            *slot = entry;
        }
    }
    let mut verdicts = Vec::new();
    let (mut confirmed, mut sin_recorte, mut no_afirmable) = (0, 0, 0);
    for (object_id, entry) in &by_object {
        let verdict = VerdictKind::NoAfirmable;
        let (kind, units, reason) = if gap {
            (verdict, None, Some(Reason::HuecoRelevante))
        } else {
            match (entry.measured, entry.available) {
                (None, _) | (_, None) => (verdict, None, Some(Reason::FaltaFuente)),
                (Some(m), Some(a))
                    if m.units != a.units || m.scale_permille != a.scale_permille =>
                {
                    (verdict, None, Some(Reason::EscalaDistinta))
                }
                (Some(m), Some(a)) if m.width_milli > a.width_milli => {
                    (VerdictKind::RecorteConfirmado, Some(m.units), None)
                }
                (Some(m), _) => (VerdictKind::SinRecorte, Some(m.units), None),
            }
        };
        match kind {
            VerdictKind::RecorteConfirmado => confirmed += 1,
            VerdictKind::SinRecorte => sin_recorte += 1,
            VerdictKind::NoAfirmable => no_afirmable += 1,
        }
        verdicts.push(ObjectVerdict {
            object_id: object_id.to_string(),
            kind,
            units,
            reason,
        });
    }
    Summary {
        rule_revision: RULE_REVISION,
        contract_version: CONTRACT_VERSION,
        evidence_id: batch.evidence_id.clone(),
        verdicts,
        confirmed,
        sin_recorte,
        no_afirmable,
    }
}

/// Atajo del cable compartido: parsea y evalúa en un paso.
///
/// # Errores
///
/// Los de [`parse_wire`]: un lote inválido no produce veredicto
/// parcial, solo [`ClipError::InvalidBatch`] con su razón.
///
/// # Efectos
///
/// El mismo efecto puro que [`parse_wire`] + [`evaluate`]: sin
/// estado entre llamadas; es la frontera que ejecutan el
/// subcomando `begira clipping`, el motor nativo del laboratorio
/// y (compilada a WASM) el invitado del navegador.
///
/// # Ejemplo
///
/// ```text
/// H\tev-1\tcomplete
/// E\t1\tobj-1\t12000\tpx\t1000\t10000\tpx\t1000
/// ```
///
/// se evalúa a un [`Summary`] con `confirmed == 1` y un veredicto
/// `recorte_confirmado` en `px` para `obj-1`; si la medida fuera
/// `-` (ausente), el veredicto sería `no_afirmable` con razón
/// `falta_fuente` y sin unidades.
pub fn evaluate_wire(text: &str) -> Result<Summary, ClipError> {
    Ok(evaluate(&parse_wire(text)?))
}

/// Resumen TSV canónico: la MISMA cadena en ambos motores (la
/// comparación byte a byte de la matriz DoD usa este formato).
/// Línea `S` con revisión e identidad; una línea `V` por objeto.
/// Sin anchos, sin seqs, sin eventos por glifo, sin texto (AC#3).
///
/// # Efectos
///
/// Función pura sobre el [`Summary`] recibido: no muta nada y
/// produce siempre la misma cadena para el mismo resumen
/// (veredictos ya ordenados por `object_id`). Unidades y razón
/// viajan como `-` cuando no aplican: unidades solo al afirmar,
/// razón solo al no afirmar.
///
/// # Ejemplo
///
/// Para el [`Summary`] de [`evaluate_wire`] sobre el lote de su
/// ejemplo, la salida es:
///
/// ```text
/// S\tbegira.clipping/1\tev-1\t1\t1\t0\t0
/// V\tobj-1\trecorte_confirmado\tpx\t-
/// ```
pub fn render_tsv(summary: &Summary) -> String {
    let mut out = format!(
        "S\t{}\t{}\t{}\t{}\t{}\t{}\n",
        summary.rule_revision,
        summary.evidence_id,
        summary.verdicts.len(),
        summary.confirmed,
        summary.sin_recorte,
        summary.no_afirmable
    );
    for v in &summary.verdicts {
        out.push_str(&format!(
            "V\t{}\t{}\t{}\t{}\n",
            v.object_id,
            v.kind.as_str(),
            v.units.map(|u| u.as_str()).unwrap_or("-"),
            v.reason.map(|r| r.as_str()).unwrap_or("-")
        ));
    }
    out
}

fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Resumen JSON para el agente (escritorio/`begira clipping`):
/// mismos campos acotados que el TSV, ninguna entrada cruda.
///
/// # Efectos
///
/// Función pura sobre el [`Summary`] recibido, con la misma
/// disciplina que [`render_tsv`]: sin anchos, sin `seq`, sin
/// texto medido —solo revisión, identidad de la evidencia,
/// contadores y veredicto por objeto, con `units`/`reason` en
/// `null` cuando no aplican. Idéntico resumen, idéntica cadena.
///
/// # Ejemplo
///
/// Para el [`Summary`] de [`evaluate_wire`] sobre el lote de su
/// ejemplo, la salida es:
///
/// ```text
/// {"state":"ok","rule_revision":"begira.clipping/1","contract_version":1,"evidence_id":"ev-1","objects":1,"confirmed":1,"sin_recorte":0,"no_afirmable":0,"verdicts":[{"object_id":"obj-1","verdict":"recorte_confirmado","units":"px","reason":null}]}
/// ```
pub fn render_json(summary: &Summary) -> String {
    let verdicts: Vec<String> = summary
        .verdicts
        .iter()
        .map(|v| {
            let units = v
                .units
                .map(|u| json_string(u.as_str()))
                .unwrap_or_else(|| "null".to_string());
            let reason = v
                .reason
                .map(|r| json_string(r.as_str()))
                .unwrap_or_else(|| "null".to_string());
            format!(
                "{{\"object_id\":{},\"verdict\":{},\"units\":{},\"reason\":{}}}",
                json_string(&v.object_id),
                json_string(v.kind.as_str()),
                units,
                reason
            )
        })
        .collect();
    format!(
        "{{\"state\":\"ok\",\"rule_revision\":{},\"contract_version\":{},\"evidence_id\":{},\"objects\":{},\"confirmed\":{},\"sin_recorte\":{},\"no_afirmable\":{},\"verdicts\":[{}]}}",
        json_string(summary.rule_revision),
        summary.contract_version,
        json_string(&summary.evidence_id),
        summary.verdicts.len(),
        summary.confirmed,
        summary.sin_recorte,
        summary.no_afirmable,
        verdicts.join(",")
    )
}

/// Presupuesto documentado del búfer de entrada del ABI WASM
/// (BEG-102): cualquier lote válido de esta regla (≤ [`MAX_ENTRIES`]
/// entradas) cabe con holgura; la colección v1 pide como máximo
/// 178 368 bytes (`escala_sobre_max`). El invitado conserva la
/// capacidad del máximo pedido (marca de agua) y la reutiliza: pedir
/// más solo sube la marca una vez, nunca filtra por llamada.
pub const ABI_MAX_INPUT_BYTES: usize = 1024 * 1024;
/// Presupuesto documentado del búfer de salida del ABI WASM
/// (BEG-102): 4096 veredictos como mucho ocupan < 512 KiB; la
/// colección v1 produce como máximo 1 684 bytes. Misma propiedad de
/// marca de agua que la entrada.
pub const ABI_MAX_OUTPUT_BYTES: usize = 1024 * 1024;
/// Límite documentado de páginas reservadas (memoria lineal wasm,
/// 64 KiB/página) en UNA instancia tras calentar con el caso máximo
/// (`escala_max_exacta`, 178 322 bytes de entrada): la serie de 32
/// repeticiones no supera este tope y no crece respecto al
/// calentamiento (BEG-102, AC2). Medido en el artefacto reconstruido.
pub const ABI_PAGE_LIMIT_AFTER_WARMUP: u64 = 40;

/// Búferes del ABI del invitado WASM (BEG-102): propiedad y duración
/// definidas por búfer, sin fugas por llamada.
///
/// | Búfer  | Reserva | Escribe | Lee | Libera/reutiliza |
/// |--------|---------|---------|-----|------------------|
/// | entrada | el invitado, en `clip_alloc(size)` | el anfitrión (exactamente `size` bytes en el puntero devuelto) | el invitado, en `clip_analyze(ptr, len)` | el invitado: un único búfer reutilizable por instancia; su capacidad es la marca de agua del mayor `size` pedido y nunca decrece |
/// | salida | el invitado, al evaluar en `clip_analyze` | el invitado (TSV o línea `X`) | el anfitrión, desde el `ptr|len<<32` devuelto, antes de la siguiente llamada | el invitado: un único búfer reutilizable por instancia; la siguiente evaluación lo sobrescribe (el anfitrión debe copiar la salida antes) |
///
/// Duración: ambos búferes viven lo que la instancia WASM. Al
/// destruirse la instancia (caída del `Store`/recogida del Worker),
/// el anfitrión libera toda la memoria lineal de golpe: no hay
/// `free` por llamada porque no hay nada que liberar por llamada.
/// Solo puede haber UN búfer de entrada y uno de salida pendientes:
/// llamar dos veces a `clip_alloc` sin `clip_analyze` invalida el
/// primer puntero (los anfitriones del repo nunca lo hacen: siempre
/// `alloc → escribir → analyze → copiar salida` en secuencia).
/// Antes de BEG-102 el invitado olvidaba (`mem::forget`) ambos
/// `Vec` en cada llamada y las páginas crecían sin estabilizar en
/// una instancia reutilizada (27 → 117 páginas en 32 repeticiones
/// del caso máximo, medido en Node).
pub struct AbiBuffers {
    input: Vec<u8>,
    output: Vec<u8>,
}

impl AbiBuffers {
    pub fn new() -> Self {
        Self {
            input: Vec::new(),
            output: Vec::new(),
        }
    }

    /// Reserva (o reutiliza) el búfer de entrada para `size` bytes y
    /// devuelve su puntero para que el anfitrión escriba el lote. La
    /// capacidad retenida es el máximo `size` visto hasta ahora; el
    /// contenido anterior se descarta (longitud = `size`, a ceros).
    pub fn alloc_input(&mut self, size: usize) -> *mut u8 {
        self.input.resize(size, 0);
        self.input.as_mut_ptr()
    }

    /// Capacidad retenida del búfer de entrada (marca de agua del
    /// mayor `size` pedido hasta ahora): nunca decrece en la
    /// instancia; crece solo al pedir más que lo retenido.
    pub fn input_capacity(&self) -> usize {
        self.input.capacity()
    }

    /// Deja `bytes` en el búfer de salida reutilizable, sin rastro
    /// del contenido anterior (longitud exacta, capacidad retenida).
    pub fn set_output(&mut self, bytes: &[u8]) {
        self.output.clear();
        self.output.extend_from_slice(bytes);
    }

    /// Contenido vigente del búfer de salida: lo dejado por la
    /// última llamada a [`AbiBuffers::set_output`] (o el TSV de la
    /// última evaluación en el invitado). La siguiente
    /// evaluación lo sobrescribe: quien lo lea debe copiarlo
    /// antes de la siguiente llamada.
    pub fn output(&self) -> &[u8] {
        &self.output
    }

    /// Capacidad retenida del búfer de salida (marca de agua de
    /// la mayor salida producida hasta ahora): nunca decrece en
    /// la instancia.
    pub fn output_capacity(&self) -> usize {
        self.output.capacity()
    }
}

impl Default for AbiBuffers {
    fn default() -> Self {
        Self::new()
    }
}

/// Un caso de la colección versionada única (BEG-070):
/// `demo/clipping/casos-v1.txt` alimenta la prueba nativa, el
/// oráculo wasmtime, el Worker web, Node y el laboratorio. Ninguna
/// superficie mantiene una copia literal de los casos.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollectionCase {
    pub name: String,
    pub wire: String,
    pub expected: String,
    /// `valido`: `expected` es el TSV exacto de `render_tsv`.
    /// `invalido`: `expected` es la línea X exacta del invitado.
    pub valid: bool,
}

/// Parsea la colección v1: cabecera `# beg070-casos version=1` y,
/// por caso, `CASO\t<nombre>\t<valido|invalido>` con secciones
/// `WIRE` y `ESPERADO` cerradas por `FIN`. Los errores nombran la
/// línea y, si se conoce, el caso.
///
/// # Errores
///
/// `Err` con la línea (y el caso, si se conoce) ante: falta la
/// cabecera de versión, línea que no es `CASO` con 3 campos,
/// tipo de caso fuera de `valido|invalido`, nombre duplicado,
/// sección `WIRE`/`ESPERADO` ausente o fuera de orden, `WIRE` o
/// `ESPERADO` vacíos, colección truncada sin `FIN`, o colección
/// sin casos.
///
/// # Efectos
///
/// Función pura: solo lee `text` y devuelve los casos en orden
/// de aparición, con `wire`/`expected` literales (incluido el
/// salto de línea final de cada sección).
pub fn parse_collection_cases(text: &str) -> Result<Vec<CollectionCase>, String> {
    let mut cases: Vec<CollectionCase> = Vec::new();
    let mut saw_header = false;
    // (nombre, valid, wire, expected, etapa) etapa: 0=WIRE, 1=en wire, 2=en esperado
    let mut current: Option<(String, bool, String, String, u8)> = None;
    for (lineno, line) in text.lines().enumerate() {
        let n = lineno + 1;
        if current.is_none() {
            if line.starts_with('#') {
                if line == "# beg070-casos version=1" {
                    saw_header = true;
                }
                continue;
            }
            if line.is_empty() {
                continue;
            }
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() != 3 || parts[0] != "CASO" {
                return Err(format!("línea {n}: se esperaba CASO\\t<nombre>\\t<tipo>"));
            }
            let valid = match parts[2] {
                "valido" => true,
                "invalido" => false,
                other => return Err(format!("línea {n}: tipo de caso desconocido: {other:?}")),
            };
            if cases.iter().any(|c| c.name == parts[1]) {
                return Err(format!("línea {n}: caso duplicado {}", parts[1]));
            }
            current = Some((parts[1].to_string(), valid, String::new(), String::new(), 0));
            continue;
        }
        let (name, valid, wire, expected, stage) = current.as_mut().expect("caso en curso");
        match *stage {
            0 => {
                if line != "WIRE" {
                    return Err(format!("caso {name} línea {n}: se esperaba WIRE"));
                }
                *stage = 1;
            }
            1 => {
                if line == "ESPERADO" {
                    *stage = 2;
                } else {
                    wire.push_str(line);
                    wire.push('\n');
                }
            }
            _ => {
                if line == "FIN" {
                    if wire.is_empty() || expected.is_empty() {
                        return Err(format!("caso {name}: WIRE o ESPERADO vacío"));
                    }
                    cases.push(CollectionCase {
                        name: name.clone(),
                        wire: std::mem::take(wire),
                        expected: std::mem::take(expected),
                        valid: *valid,
                    });
                    current = None;
                } else {
                    expected.push_str(line);
                    expected.push('\n');
                }
            }
        }
    }
    if !saw_header {
        return Err("falta la cabecera # beg070-casos version=1".to_string());
    }
    if let Some((name, ..)) = &current {
        return Err(format!("caso {name}: colección truncada sin FIN"));
    }
    if cases.is_empty() {
        return Err("colección sin casos".to_string());
    }
    Ok(cases)
}

/// Carga la colección versionada única desde el árbol del repo.
#[cfg(test)]
pub(crate) fn collection_cases() -> Vec<CollectionCase> {
    parse_collection_cases(include_str!("../demo/clipping/casos-v1.txt"))
        .expect("colección casos-v1 válida")
}

/// Busca un caso por nombre; el mensaje nombra el caso si falta.
#[cfg(test)]
pub(crate) fn find_case<'a>(cases: &'a [CollectionCase], name: &str) -> &'a CollectionCase {
    cases
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("caso {name} ausente en la colección"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tsv(wire: &str) -> String {
        render_tsv(&evaluate_wire(wire).expect("caso válido"))
    }

    #[test]
    fn matrix_matches_golden_on_native_engine() {
        let cases = collection_cases();
        assert_eq!(cases.len(), 23, "colección v1: 18 base + A/B + inválido + 2 de escala");
        // Límites de escala explícitos en la colección (BEG-070):
        // 4096 entradas exactas valen; 4097 es lote inválido.
        let max_ok = find_case(&cases, "escala_max_exacta");
        assert_eq!(max_ok.wire.lines().count(), 1 + MAX_ENTRIES);
        let over = find_case(&cases, "escala_sobre_max");
        assert_eq!(over.wire.lines().count(), 1 + MAX_ENTRIES + 1);
        for case in &cases {
            if case.valid {
                assert_eq!(tsv(&case.wire), case.expected, "caso {}", case.name);
            } else {
                let err = evaluate_wire(&case.wire)
                    .expect_err(&format!("caso {} debe ser inválido", case.name));
                assert_eq!(err.kind(), "invalid_batch", "caso {}", case.name);
                let reason: String = err
                    .to_string()
                    .chars()
                    .filter(|c| *c != '\t' && *c != '\n')
                    .collect();
                assert_eq!(
                    format!("X\t{}\t{reason}\n", err.kind()),
                    case.expected,
                    "caso {}",
                    case.name
                );
            }
        }
    }

    #[test]
    fn disorder_yields_same_verdict_as_ordered() {
        let ordered = "H\tev-orden\tcomplete\nE\t1\tobj-a\t10000\tpx\t1000\t20000\tpx\t1000\nE\t2\tobj-b\t30000\tpx\t1000\t20000\tpx\t1000\nE\t3\tobj-c\t-\t-\t-\t50000\tpx\t1000\n";
        let cases = collection_cases();
        let shuffled = &find_case(&cases, "desorden").wire;
        assert_eq!(tsv(ordered), tsv(shuffled));
    }

    #[test]
    fn summary_excludes_widths_events_and_text() {
        // AC#3: el resumen solo lleva ids, veredicto, unidades,
        // revisión y razones. Ni anchos, ni seqs, ni texto alguno.
        for case in collection_cases().iter().filter(|c| c.valid) {
            let wire = &case.wire;
            let text = tsv(wire);
            for line in text.lines() {
                assert!(
                    line.starts_with("S\t") || line.starts_with("V\t"),
                    "{line:?}"
                );
                assert_eq!(
                    line.split('\t').count(),
                    if line.starts_with('S') { 7 } else { 5 }
                );
            }
            assert!(!text.contains("100000"), "sin anchos: {text}");
            let json = render_json(&evaluate_wire(wire).expect("válido"));
            assert!(!json.contains("100000"), "json sin anchos: {json}");
            assert!(json.contains(RULE_REVISION), "{json}");
        }
    }

    #[test]
    fn two_similar_batches_never_merge_on_native() {
        // Prueba NEGATIVA de falsa correlación (lado nativo): mismo
        // objeto y seq parecidos, veredictos opuestos y separados.
        let a = "H\tev-A\tcomplete\nE\t1\tobj-x\t200000\tpx\t1000\t100000\tpx\t1000\n";
        let b = "H\tev-B\tcomplete\nE\t1\tobj-x\t50000\tpx\t1000\t100000\tpx\t1000\n";
        let ta1 = tsv(a);
        let tb = tsv(b);
        let ta2 = tsv(a);
        assert_eq!(ta1, ta2);
        assert_ne!(ta1, tb);
        assert!(ta1.contains("recorte_confirmado"), "{ta1}");
        assert!(tb.contains("sin_recorte"), "{tb}");
        assert!(ta1.contains("ev-A") && tb.contains("ev-B"));
    }

    #[test]
    fn invalid_batches_are_declared_not_affirmed() {
        for wire in [
            "E\t1\tobj-x\t100\tpx\t1000\t100\tpx\t1000\n",
            "H\tev\tcomplete\nH\tev\tcomplete\n",
            "H\tev\tcomplete\nE\t0\tobj-x\t100\tpx\t1000\t100\tpx\t1000\n",
            "H\tev\tcomplete\nE\t1\tobj-x\t100\tzz\t1000\t100\tpx\t1000\n",
            "H\tev\tcomplete\nE\t1\tobj-x\t100\tpx\t0\t100\tpx\t1000\n",
            "H\tev\tmaybe\n",
            "H\tev mal\tcomplete\n",
            "X\tfoo\n",
            "",
        ] {
            let err = evaluate_wire(wire).expect_err("debe declararse inválido");
            assert_eq!(err.kind(), "invalid_batch", "{wire:?}: {err}");
        }
    }

    #[test]
    fn json_carries_revision_units_and_reason() {
        let cases = collection_cases();
        let s = evaluate_wire(&find_case(&cases, "desorden").wire).expect("válido");
        let j = render_json(&s);
        assert!(j.contains("\"rule_revision\":\"begira.clipping/1\""), "{j}");
        assert!(j.contains("\"evidence_id\":\"ev-orden\""), "{j}");
        assert!(j.contains("\"units\":\"px\""), "{j}");
        assert!(j.contains("\"reason\":\"falta_fuente\""), "{j}");
        assert!(j.contains("\"reason\":null"), "{j}");
    }

    #[test]
    fn abi_buffers_reuse_high_water_without_growing() {
        // BEG-102 AC1: propiedad/duración por búfer — la entrada se
        // reutiliza conservando la capacidad del máximo pedido.
        let mut bufs = AbiBuffers::new();
        let big = bufs.alloc_input(178_322);
        assert!(!big.is_null());
        assert!(bufs.input_capacity() >= 178_322);
        let cap_big = bufs.input_capacity();
        // Pedir menos reutiliza el mismo búfer (mismo puntero) y no
        // encoge la capacidad retenida.
        let small = bufs.alloc_input(128);
        assert_eq!(small, big, "pedir menos debe reutilizar el búfer");
        assert_eq!(bufs.input_capacity(), cap_big, "la marca de agua no decrece");
        // Pedir más que la marca sube la capacidad una sola vez.
        let bigger = bufs.alloc_input(cap_big + 1024);
        assert!(!bigger.is_null());
        assert!(bufs.input_capacity() >= cap_big + 1024);
        // La colección v1 cabe en el presupuesto documentado.
        let cases = collection_cases();
        let max_wire = cases.iter().map(|c| c.wire.len()).max().expect("casos");
        let max_out = cases.iter().map(|c| c.expected.len()).max().expect("casos");
        assert!(
            max_wire <= ABI_MAX_INPUT_BYTES,
            "máximo de colección {max_wire} sobre el presupuesto {ABI_MAX_INPUT_BYTES}"
        );
        assert!(
            max_out <= ABI_MAX_OUTPUT_BYTES,
            "salida máxima {max_out} sobre el presupuesto {ABI_MAX_OUTPUT_BYTES}"
        );
    }

    #[test]
    fn abi_output_reuse_leaves_no_stale_tail() {
        // BEG-102: sobrescribir la salida con algo más corto no deja
        // rastro del contenido anterior (sin residuos entre llamadas).
        let mut bufs = AbiBuffers::new();
        bufs.set_output(b"recorte_confirmado-largo");
        assert_eq!(bufs.output(), b"recorte_confirmado-largo");
        let cap = bufs.output_capacity();
        bufs.set_output(b"sin_recorte");
        assert_eq!(bufs.output(), b"sin_recorte");
        assert_eq!(bufs.output_capacity(), cap, "capacidad retenida, longitud exacta");
    }
}
