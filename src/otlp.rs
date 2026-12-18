//! Ingesta OpenTelemetry y explicación por operación (BEG-029):
//! «explicar qué tramo de una operación observada tardó más».
//!
//! Decisiones (documentadas, no implícitas):
//! - **Formato y endpoint**: OTLP/JSON (`application/json`) sobre el
//!   mismo socket Unix `0600` del supervisor, `POST /v1/traces` (la
//!   ruta estándar OTLP). Sin Collector propio ni puerto TCP nuevo:
//!   la autorización sigue siendo la del socket (propietario). El
//!   formato binario protobuf queda fuera (exigiría un decodificador
//!   protobuf en std o una dependencia; se declara el límite).
//!   El emisor externo de prueba es `begira otlp-producer` (proceso
//!   aparte que lee una carga OTLP/JSON por línea de stdin y la
//!   envía), simétrico al `ext-producer` de BEG-015.
//! - **Correlación solo por identidad explícita** (AC#1/#2): los
//!   tramos se agrupan únicamente por `traceId`; la jerarquía solo
//!   por `parentSpanId`; el trabajo asíncrono solo por `links`
//!   explícitos (`traceId`/`spanId` del propio OTLP); y el enlace a
//!   una operación de BEG-015 solo por los atributos permitidos
//!   `begira.instance` + `begira.operation`. Dos peticiones
//!   simultáneas jamás se fusionan por proximidad horaria: el
//!   reloj solo mide duraciones dentro de una traza ya agrupada
//!   por identidad, nunca crea grupos.
//! - **Explicación** (`GET /v1/traces/explain?trace_id=...`):
//!   distingue (a) **duración medida**: el tiempo propio de cada
//!   tramo (su intervalo menos el de sus hijos directos), que
//!   atribuye la espera entre hijos al tramo padre correcto
//!   (la cola), más la duración completa de cada tramo;
//!   (b) **solapamiento**: intersecciones entre tramos que no son
//!   ancestro/descendiente (la relación padre-hijo se expone por
//!   tramo, no como solapamiento anómalo); y (c) **tiempo sin
//!   señal**: huecos de la envolvente no cubiertos por ningún
//!   tramo. El tramo (propio o hueco) más largo se declara en
//!   `longest`. Lo incompleto se marca `partial` con motivos
//!   explícitos (padre ausente, raíz ausente o múltiple, enlace a
//!   destino ausente, operación de dominio declarada sin hechos,
//!   contadores `dropped*` del propio productor, tramos inválidos
//!   descartados) sin rellenar nada.
//! - **Saneamiento previo a toda exposición** (AC#3): lista cerrada
//!   de campos conservados — `service.name` (recurso),
//!   `scope.name`, y por tramo `traceId`, `spanId`,
//!   `parentSpanId`, `name`, `kind`, `startTimeUnixNano`,
//!   `endTimeUnixNano`, `links` (solo `traceId`/`spanId`) y los
//!   atributos `begira.instance`/`begira.operation`. Todo lo demás
//!   (cabeceras HTTP, cuerpos, eventos, `status`, `traceState`,
//!   atributos ajenos con sus valores, claves desconocidas) se
//!   descarta **antes** de almacenar y por tanto antes de exponer;
//!   solo se conserva cuántos se descartaron (`attributes`,
//!   `events`, `fields`), por traza y en total, nunca su contenido.
//!   Sin propagación de metadatos de usuario más allá de los IDs
//!   de correlación de BEG-015.
//! - **Duplicados**: mismo `(traceId, spanId)` dos veces = medida
//!   duplicada (retransmisión). Decisión documentada: se conserva
//!   la primera medida, se cuentan las extra por tramo
//!   (`duplicates`) y la traza no se marca parcial por ello solo.
//!   Límite: si la retransmisión trajera tiempos distintos, manda
//!   la primera recibida y el contador lo declara.
//! - **Procedencia y ámbito OBI** (BEG-030, `obi.rs`): el
//!   atributo cerrado `begira.source` (`obi`/`sdk`) se conserva
//!   solo como enum saneado por tramo. Las mediciones OBI solo se
//!   almacenan si su `service.name` es el servicio objetivo
//!   declarado explícitamente (`--obi-service`); las demás se
//!   omiten antes de almacenar (contadas en el acuse, en el
//!   estado `GET /v1/obi/status` y por traza si esta se conserva).
//!   La explicación expone conteos por procedencia y el
//!   solapamiento OBI∩SDK fusionado; la duración explicada sigue
//!   siendo la unión medida, sin doble conteo.
//! - **Recencia, identidad por servicio y ausencia explícita**
//!   (BEG-073): cada muestra OBI almacenada fecha su llegada al
//!   endpoint autorizado; el estado distingue última muestra,
//!   origen verificado y disponibilidad (nunca sondeada: sin
//!   entrega dentro de la ventana declarada es desconocida, y
//!   una muestra antigua no acredita presencia). La
//!   reconciliación OBI∩SDK solo fusiona tramos del **mismo**
//!   servicio: un segundo servicio en la misma traza se declara
//!   aparte (`services`, `other_service_span_count`,
//!   `mixed_services`) y jamás aporta al solapamiento del
//!   objetivo ni refresca su última muestra; la deduplicación
//!   del mismo servicio se conserva (unión medida). Si al
//!   consultar una operación del servicio objetivo la
//!   disponibilidad es desconocida, la explicación —que sigue
//!   devolviendo lo ya ingerido— añade a sus motivos de
//!   parcialidad de BEG-064 el `obi_producer_availability_unknown`
//!   y el bloque `obi_coverage`, sin inventar vocabulario nuevo.
//!   La edad de la última muestra se mide con reloj
//!   monotónico de recepción y la hora civil de llegada queda
//!   solo como contexto (BEG-100, `obi.rs`): un salto del
//!   reloj civil no rejuvenece ni caduca muestras, y la
//!   cobertura declara la base del productor
//!   (`producer_source`: declarado/observado/indeterminado).
//! - **Listado barato e instantáneas** (BEG-064): el listado
//!   ordinario (`GET /v1/traces`) no construye la explicación
//!   completa ni examina pares de tramos: usa totales mantenidos
//!   en la ingesta (envolvente, conteo de raíces, padres
//!   colgantes e inválidos) y un pase ligero solo para el tramo
//!   más largo. El detalle trabaja sobre una instantánea acotada
//!   copiada fuera del bloqueo del almacén y explica sin
//!   retenerlo. Una referencia de padre presente pero mal
//!   formada no se confunde con una ausencia: se declara
//!   `invalid_parent_reference`, distinta de `missing_parent`
//!   (padre válido aún no presente) y de `spans_overflow_dropped`
//!   (traza truncada por la cota por traza).
//! - **Calidad antes que camino crítico** (BEG-097): un enlace
//!   presente pero mal formado (`invalid_link_reference`,
//!   contada en la ingesta solo para tramos conservados), un
//!   padre que es el propio tramo (`self_parent_reference`) y
//!   un ciclo de padres de longitud ≥2 (`parent_cycle`) se
//!   declaran en el resumen ligero y en el detalle con el mismo
//!   vocabulario, antes de interpretar segmentos; la arista de
//!   un nodo en ciclo (o con padre propio) no cuenta como
//!   hijo para el tiempo propio, para que su tramo no se reste
//!   a sí mismo ni a su pareja de ciclo. Abrir el
//!   detalle descarta los intervalos disjuntos antes de comparar
//!   ancestros (barrido por inicio con conjunto activo: solo se
//!   visitan pares candidatos solapados en el tiempo, y la
//!   comparación de ancestros es O(1) sobre un índice por
//!   intervalos de recorrido, sin motor de grafos); el listado
//!   sigue sin examinar pares. Límites declarados del detalle:
//!   a lo sumo `MAX_DETAIL_OVERLAPS` solapamientos listados y
//!   `MAX_DETAIL_PAIR_EXAMINATIONS` pares candidatos
//!   examinados; al excederlos se detiene el barrido y se
//!   declara `detail_overlaps_truncated` (el total de
//!   solapamiento cubre entonces solo lo visitado). Los demás
//!   bloques del detalle son lineales en la instantánea acotada
//!   (`MAX_SPANS_PER_TRACE`): segmentos, filas por tramo y
//!   huecos (con mapas por extremo, sin barrer la traza por
//!   hueco).
//!
//! Todo vive en memoria mientras viva el supervisor (como la
//! ventana de evidencia y el correlador). Sin dependencias: el
//! JSON se parsea con un lector mínimo propio (abajo).
//!
//! Parte de la superficie solo la ejercitan `serve`, el
//! subcomando `otlp-producer` y los tests; se acota el silencio a
//! este módulo, como en `evidence`/`correlation`.
#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crate::correlation::OperationId;
use crate::evidence::{json_string, InstanceId};
use crate::obi::{ObiConfig, ObiCounters, Provenance};

/// Tope de bytes de una carga OTLP/JSON aceptada.
pub const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;

/// Cotas de retención del almacén (fuga de memoria): sin ellas,
/// cada traza nueva quedaba retenida para siempre. Las expulsiones
/// se cuentan (`evicted_traces`) y los tramos sobrantes por traza
/// se cuentan en el acuse (`dropped_spans`).
pub const MAX_TRACES: usize = 256;
pub const MAX_SPANS_PER_TRACE: usize = 4096;
/// Límites declarados del detalle (BEG-097): solapamientos
/// listados en la explicación y pares candidatos (solapados en
/// el tiempo tras el barrido) examinados al abrirla. Al
/// excederlos el barrido se detiene y se declara
/// `detail_overlaps_truncated`; el corpus pequeño, muy por
/// debajo de ambos, conserva sus resultados intactos.
pub const MAX_DETAIL_OVERLAPS: usize = 4096;
pub const MAX_DETAIL_PAIR_EXAMINATIONS: u64 = 1_048_576;
/// Tope de tramos por carga.
const MAX_SPANS: usize = 10_000;
/// Longitud máxima conservada de nombres (servicio, ámbito, tramo).
const MAX_NAME_LEN: usize = 128;

/// Contadores de descarte del saneamiento (solo cantidades).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DropCounters {
    pub attributes: u64,
    pub events: u64,
    pub fields: u64,
}

impl DropCounters {
    fn add(&mut self, other: &DropCounters) {
        self.attributes += other.attributes;
        self.events += other.events;
        self.fields += other.fields;
    }

    pub fn total(&self) -> u64 {
        self.attributes + self.events + self.fields
    }

    pub fn to_json(&self) -> String {
        format!(
            "{{\"attributes\":{},\"events\":{},\"fields\":{}}}",
            self.attributes, self.events, self.fields
        )
    }
}

// ---------------------------------------------------------------------
// Lector JSON mínimo (std-only): valores genéricos, escapes `\u`
// con pares surroge, profundidad acotada. Solo para cargas OTLP.

#[derive(Clone, Debug, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(members) => members.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }

    fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(items) => Some(items),
            _ => None,
        }
    }

    /// Entero no negativo: cadena de dígitos (forma int64 de OTLP/JSON)
    /// o número JSON entero.
    fn as_u64(&self) -> Option<u64> {
        match self {
            Json::Str(s) => {
                if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
                    s.parse().ok()
                } else {
                    None
                }
            }
            Json::Num(raw) => {
                if !raw.is_empty() && raw.bytes().all(|b| b.is_ascii_digit()) {
                    raw.parse().ok()
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
    depth: usize,
}

const MAX_DEPTH: usize = 100;

impl<'a> Parser<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            pos: 0,
            depth: 0,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(
            self.peek(),
            Some(b' ') | Some(b'\t') | Some(b'\n') | Some(b'\r')
        ) {
            self.pos += 1;
        }
    }

    fn parse_value(&mut self) -> Result<Json, ()> {
        self.skip_ws();
        match self.peek().ok_or(())? {
            b'{' => {
                if self.depth >= MAX_DEPTH {
                    return Err(());
                }
                self.depth += 1;
                let v = self.parse_object();
                self.depth -= 1;
                v
            }
            b'[' => {
                if self.depth >= MAX_DEPTH {
                    return Err(());
                }
                self.depth += 1;
                let v = self.parse_array();
                self.depth -= 1;
                v
            }
            b'"' => Ok(Json::Str(self.parse_string()?)),
            b't' => self.parse_literal("true", Json::Bool(true)),
            b'f' => self.parse_literal("false", Json::Bool(false)),
            b'n' => self.parse_literal("null", Json::Null),
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err(()),
        }
    }

    fn parse_literal(&mut self, word: &str, value: Json) -> Result<Json, ()> {
        if self.bytes[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(value)
        } else {
            Err(())
        }
    }

    fn parse_number(&mut self) -> Result<Json, ()> {
        let start = self.pos;
        while matches!(
            self.peek(),
            Some(b'-') | Some(b'0'..=b'9') | Some(b'.') | Some(b'e') | Some(b'E') | Some(b'+')
        ) {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(());
        }
        let raw = std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|_| ())?;
        Ok(Json::Num(raw.to_string()))
    }

    fn parse_hex4(&mut self) -> Result<u32, ()> {
        let mut value: u32 = 0;
        for _ in 0..4 {
            let b = self.peek().ok_or(())?;
            self.pos += 1;
            let digit = match b {
                b'0'..=b'9' => (b - b'0') as u32,
                b'a'..=b'f' => (b - b'a' + 10) as u32,
                b'A'..=b'F' => (b - b'A' + 10) as u32,
                _ => return Err(()),
            };
            value = value * 16 + digit;
        }
        Ok(value)
    }

    fn parse_string(&mut self) -> Result<String, ()> {
        // `self.peek() == '"'` al entrar.
        self.pos += 1;
        let mut out = String::new();
        loop {
            let b = self.peek().ok_or(())?;
            self.pos += 1;
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let esc = self.peek().ok_or(())?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let first = self.parse_hex4()?;
                            if (0xD800..0xDC00).contains(&first) {
                                // Par surroge: debe seguir `\uDC00..DFFF`.
                                if self.peek() != Some(b'\\') {
                                    return Err(());
                                }
                                self.pos += 1;
                                if self.peek() != Some(b'u') {
                                    return Err(());
                                }
                                self.pos += 1;
                                let second = self.parse_hex4()?;
                                if !(0xDC00..0xE000).contains(&second) {
                                    return Err(());
                                }
                                let cp = 0x1_0000 + ((first - 0xD800) << 10) + (second - 0xDC00);
                                out.push(char::from_u32(cp).ok_or(())?);
                            } else if (0xDC00..0xE000).contains(&first) {
                                return Err(());
                            } else {
                                out.push(char::from_u32(first).ok_or(())?);
                            }
                        }
                        _ => return Err(()),
                    }
                }
                0x00..=0x1F => return Err(()),
                _ => {
                    // Copia el carácter UTF-8 completo que empieza aquí.
                    let start = self.pos - 1;
                    let len = if b < 0x80 {
                        1
                    } else if b >= 0xF0 {
                        4
                    } else if b >= 0xE0 {
                        3
                    } else {
                        2
                    };
                    let end = start + len;
                    if end > self.bytes.len() {
                        return Err(());
                    }
                    let s = std::str::from_utf8(&self.bytes[start..end]).map_err(|_| ())?;
                    out.push_str(s);
                    self.pos = end;
                }
            }
        }
    }

    fn parse_object(&mut self) -> Result<Json, ()> {
        self.pos += 1; // '{'
        let mut members = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Json::Obj(members));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(());
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(());
            }
            self.pos += 1;
            let value = self.parse_value()?;
            members.push((key, value));
            self.skip_ws();
            match self.peek().ok_or(())? {
                b',' => {
                    self.pos += 1;
                }
                b'}' => {
                    self.pos += 1;
                    return Ok(Json::Obj(members));
                }
                _ => return Err(()),
            }
        }
    }

    fn parse_array(&mut self) -> Result<Json, ()> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Json::Arr(items));
        }
        loop {
            let value = self.parse_value()?;
            items.push(value);
            self.skip_ws();
            match self.peek().ok_or(())? {
                b',' => {
                    self.pos += 1;
                }
                b']' => {
                    self.pos += 1;
                    return Ok(Json::Arr(items));
                }
                _ => return Err(()),
            }
        }
    }
}

fn parse_json(bytes: &[u8]) -> Result<Json, ()> {
    let mut parser = Parser::new(bytes);
    let value = parser.parse_value()?;
    parser.skip_ws();
    if parser.pos != bytes.len() {
        return Err(());
    }
    Ok(value)
}

// ---------------------------------------------------------------------
// Tramo saneado: lo único que se almacena y se expone (AC#3).

/// Enlace explícito del propio OTLP (trabajo asíncrono).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SanitizedLink {
    pub trace_id: String,
    pub span_id: String,
}

/// Un tramo tras el saneamiento: solo campos de la lista cerrada.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SanitizedSpan {
    pub trace_id: String,
    pub span_id: String,
    pub parent_span_id: Option<String>,
    /// Referencia de padre presente pero mal formada (BEG-064):
    /// no es una raíz ni un padre ausente; su valor en crudo
    /// jamás se almacena ni se expone.
    pub parent_invalid: bool,
    pub name: String,
    pub service: Option<String>,
    pub scope_name: Option<String>,
    pub kind: String,
    pub start_ns: u64,
    pub end_ns: u64,
    pub links: Vec<SanitizedLink>,
    /// Procedencia saneada (BEG-030): enum cerrado derivado de
    /// `begira.source`; `Unknown` conserva las cargas BEG-029.
    pub provenance: Provenance,
}

impl SanitizedSpan {
    pub fn duration_ns(&self) -> u64 {
        self.end_ns.saturating_sub(self.start_ns)
    }
}

/// Informe de una ingesta (`POST /v1/traces`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IngestReport {
    pub accepted: u64,
    pub duplicates: u64,
    pub invalid_dropped: u64,
    pub dropped_spans: u64,
    pub dropped: DropCounters,
    pub trace_ids: Vec<String>,
    /// Mediciones OBI en ámbito efectivamente almacenadas
    /// (subconjunto de `accepted`; BEG-030).
    pub obi_accepted: u64,
    /// Mediciones OBI omitidas por ámbito, antes de almacenar
    /// (BEG-030): otro servicio o sin declaración `--obi-service`.
    pub obi_out_of_scope: u64,
}

impl IngestReport {
    pub fn to_json(&self) -> String {
        let traces = self
            .trace_ids
            .iter()
            .map(|t| json_string(t))
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"accepted\":true,\"accepted_spans\":{},\"duplicates\":{},\"invalid_dropped\":{},\"dropped_spans\":{},\"dropped\":{},\"traces\":[{}],\"obi_accepted\":{},\"obi_out_of_scope\":{}}}",
            self.accepted,
            self.duplicates,
            self.invalid_dropped,
            self.dropped_spans,
            self.dropped.to_json(),
            traces,
            self.obi_accepted,
            self.obi_out_of_scope,
        )
    }
}

/// Valida un ID hexadecimal OTLP (trace: 32, span: 16) y lo
/// normaliza a minúsculas. Todo ceros es inválido (ausencia W3C).
fn valid_hex_id(value: &str, len: usize) -> Option<String> {
    if value.len() != len
        || !value.bytes().all(|b| b.is_ascii_hexdigit())
        || value.bytes().all(|b| b == b'0')
    {
        return None;
    }
    Some(value.to_ascii_lowercase())
}

/// Nombre conservable: sin controles ni DEL y dentro del tope.
/// `None` = sustituir por "unnamed" y contar el campo descartado.
fn valid_name(value: &str) -> Option<String> {
    if value.is_empty() {
        return Some("unnamed".to_string());
    }
    if value.len() > MAX_NAME_LEN || value.chars().any(|c| c < ' ' || c == '\u{7f}') {
        return None;
    }
    Some(value.to_string())
}

fn kind_name(value: Option<&Json>) -> String {
    match value.and_then(|v| v.as_u64()) {
        Some(1) => "internal",
        Some(2) => "server",
        Some(3) => "client",
        Some(4) => "producer",
        Some(5) => "consumer",
        _ => "unspecified",
    }
    .to_string()
}

/// Primer `stringValue` de una lista de atributos OTLP con la
/// clave dada; cualquier otra forma no cuenta como presente.
fn attr_string<'a>(attrs: Option<&'a [Json]>, key: &str) -> Option<&'a str> {
    let attrs = attrs?;
    for attr in attrs {
        if attr.get("key").and_then(Json::as_str) == Some(key) {
            return attr
                .get("value")
                .and_then(|v| v.get("stringValue"))
                .and_then(Json::as_str);
        }
    }
    None
}

/// Cuenta atributos descartados de una lista (todos los que no se
/// retienen por nombre permitido ya consumido fuera).
fn count_attrs(attrs: Option<&Json>, counters: &mut DropCounters) -> usize {
    match attrs.and_then(Json::as_arr) {
        Some(list) => {
            counters.attributes += list.len() as u64;
            list.len()
        }
        None => 0,
    }
}

/// Claves conocidas de un tramo OTLP; cualquier otra se cuenta
/// como campo descartado (sin conservar clave ni valor).
const KNOWN_SPAN_KEYS: &[&str] = &[
    "traceId",
    "spanId",
    "traceState",
    "parentSpanId",
    "name",
    "kind",
    "startTimeUnixNano",
    "endTimeUnixNano",
    "attributes",
    "droppedAttributesCount",
    "links",
    "droppedLinksCount",
    "events",
    "droppedEventsCount",
    "status",
    "flags",
];

struct TraceData {
    spans: Vec<SanitizedSpan>,
    span_index: HashMap<String, usize>,
    duplicates: HashMap<String, u64>,
    dropped: DropCounters,
    /// Motivos declarados en la ingesta, en orden de aparición.
    hints: Vec<&'static str>,
    domain_link: Option<(InstanceId, OperationId)>,
    /// Mediciones OBI omitidas por ámbito con este `traceId`
    /// (BEG-030). Solo se aplica si la traza llega a existir por
    /// tramos conservados; las trazas solo omitidas nunca se
    /// crean y quedan declaradas en el contador global.
    obi_omitted: u64,
    /// Totales ligeros del listado (BEG-064), mantenidos en la
    /// ingesta solo para tramos efectivamente conservados:
    /// envolvente, raíces sin referencia de padre, referencias
    /// de padre inválidas y padres válidos aún ausentes.
    min_start_ns: Option<u64>,
    max_end_ns: Option<u64>,
    root_count: usize,
    invalid_parent_count: usize,
    /// Enlaces presentes pero mal formados en tramos conservados
    /// (BEG-097): contada en la ingesta, como el padre inválido,
    /// para que el resumen ligero la declare sin reexplicar.
    invalid_link_count: usize,
    dangling_parents: HashSet<String>,
}

impl TraceData {
    fn new() -> Self {
        Self {
            spans: Vec::new(),
            span_index: HashMap::new(),
            duplicates: HashMap::new(),
            dropped: DropCounters::default(),
            hints: Vec::new(),
            domain_link: None,
            obi_omitted: 0,
            min_start_ns: None,
            max_end_ns: None,
            root_count: 0,
            invalid_parent_count: 0,
            invalid_link_count: 0,
            dangling_parents: HashSet::new(),
        }
    }

    fn add_hint(&mut self, hint: &'static str) {
        if !self.hints.contains(&hint) {
            self.hints.push(hint);
        }
    }
}

/// Contadores de coste del explicador (BEG-064), compartidos con
/// las instantáneas: cuántas veces se construye la explicación
/// completa y cuántos pares de tramos se examinan al hacerlo.
/// Solo cantidades; nunca contenido.
#[derive(Debug, Default)]
pub struct StoreCounters {
    explain_calls: AtomicU64,
    pair_examinations: AtomicU64,
}

/// Reloj del almacén en ms: los de producción son la hora
/// civil (`SystemTime`, solo contexto de llegada) y el reloj
/// monotónico del proceso (edad y caducidad, BEG-100); los
/// tests inyectan relojes controlables para aging y saltos
/// civiles deterministas sin esperas reales.
pub type StoreClock = Arc<dyn Fn() -> u64 + Send + Sync>;

/// Almacén de trazas saneadas, en memoria. Agrupa solo por
/// `traceId` explícito; nunca por tiempo.
pub struct TraceStore {
    traces: HashMap<String, TraceData>,
    /// IDs en orden de primera aparición (para expulsar la traza
    /// más antigua al llenar `MAX_TRACES`).
    order: Vec<String>,
    evicted_traces: u64,
    dropped_total: DropCounters,
    /// Ámbito OBI declarado al arrancar (BEG-030). Por defecto,
    /// sin ámbito: ninguna medición OBI está permitida.
    obi_config: ObiConfig,
    obi_counters: ObiCounters,
    counters: Arc<StoreCounters>,
    /// Hora civil (ms Unix): solo contexto de llegada de la
    /// última muestra (BEG-100); jamás decide su edad.
    clock: StoreClock,
    /// Reloj monotónico (ms del proceso): único que decide
    /// edad, disponibilidad y caducidad (BEG-100).
    mono_clock: StoreClock,
}

impl Default for TraceStore {
    fn default() -> Self {
        Self {
            traces: HashMap::new(),
            order: Vec::new(),
            evicted_traces: 0,
            dropped_total: DropCounters::default(),
            obi_config: ObiConfig::default(),
            obi_counters: ObiCounters::default(),
            counters: Arc::new(StoreCounters::default()),
            clock: Arc::new(crate::obi::now_unix_ms),
            mono_clock: Arc::new(crate::obi::monotonic_now_ms),
        }
    }
}

/// Vista del enlace a una operación de BEG-015 ya resuelta por el
/// supervisor contra el correlador (estado si hay hechos).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DomainLinkView {
    pub instance: InstanceId,
    pub operation: OperationId,
    pub resolved: bool,
    pub state: Option<String>,
}

impl DomainLinkView {
    pub fn to_json(&self) -> String {
        let state = self
            .state
            .as_deref()
            .map(json_string)
            .unwrap_or_else(|| "null".to_string());
        format!(
            "{{\"instance\":{},\"operation\":{},\"resolved\":{},\"state\":{}}}",
            json_string(self.instance.as_str()),
            json_string(self.operation.as_str()),
            self.resolved,
            state,
        )
    }
}

impl TraceStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Almacén con el ámbito OBI declarado explícitamente
    /// (BEG-030): solo ese servicio objetivo admite mediciones
    /// OBI; sin declaración la ingesta OBI se omite entera.
    pub fn new_with_obi(config: ObiConfig) -> Self {
        Self {
            obi_config: config,
            ..Self::default()
        }
    }

    /// Almacén con ámbito OBI y un reloj inyectado (BEG-073,
    /// compatibilidad): el mismo reloj alimenta la hora civil
    /// de contexto y el monotónico de caducidad, como en los
    /// tests históricos de envejecimiento. Producción no lo
    /// usa: separa ambos relojes (BEG-100).
    pub fn new_with_obi_and_clock(config: ObiConfig, clock: StoreClock) -> Self {
        Self {
            obi_config: config,
            mono_clock: Arc::clone(&clock),
            clock,
            ..Self::default()
        }
    }

    /// Almacén con ámbito OBI y relojes separados inyectados
    /// (BEG-100): `civil_clock` solo fecha la llegada como
    /// contexto; `mono_clock` decide edad y caducidad. Los
    /// tests mueven uno sin el otro para inyectar saltos del
    /// reloj civil sin tocar la vigencia monotónica.
    pub fn new_with_obi_and_clocks(
        config: ObiConfig,
        civil_clock: StoreClock,
        mono_clock: StoreClock,
    ) -> Self {
        Self {
            obi_config: config,
            clock: civil_clock,
            mono_clock,
            ..Self::default()
        }
    }

    fn now_ms(&self) -> u64 {
        (self.clock)()
    }

    fn mono_now_ms(&self) -> u64 {
        (self.mono_clock)()
    }

    /// Estado del adaptador OBI (BEG-030/BEG-073): configurado
    /// o no, última muestra fechada, origen verificado,
    /// disponibilidad derivada de la entrega reciente,
    /// contadores de aceptadas y omitidas.
    pub fn obi_status_json(&self) -> String {
        crate::obi::status_json_at(&self.obi_config, &self.obi_counters, self.mono_now_ms())
    }

    /// Configuración OBI declarada al arrancar (BEG-122): la
    /// lee la proyección de salud para declarar la ausencia
    /// del productor sin sondear nada.
    pub fn obi_config(&self) -> &ObiConfig {
        &self.obi_config
    }

    /// Contadores OBI almacenados (BEG-122): solo cantidades,
    /// sin contenido; la disponibilidad la deriva quien lee
    /// con su reloj monotónico, como `obi_status_json`.
    pub fn obi_counters(&self) -> ObiCounters {
        self.obi_counters
    }

    fn obi_summary_json(&self) -> String {
        crate::obi::summary_json_at(&self.obi_config, &self.obi_counters, self.mono_now_ms())
    }

    /// Cobertura OBI para una instantánea en el instante
    /// actual (BEG-073): disponibilidad y última muestra del
    /// objetivo, para que detalle y listado coincidan.
    fn obi_coverage_now(
        &self,
        spans: &[SanitizedSpan],
    ) -> (
        Option<String>,
        &'static str,
        bool,
        Option<u64>,
        Option<u64>,
        bool,
        &'static str,
        Option<u64>,
    ) {
        let now_mono_ms = self.mono_now_ms();
        let availability =
            crate::obi::availability_of(&self.obi_config, &self.obi_counters, now_mono_ms);
        let target = self.obi_config.target_service().map(str::to_string);
        let has_target_span = match &target {
            Some(t) => spans.iter().any(|s| s.service.as_deref() == Some(t.as_str())),
            None => false,
        };
        let availability_unknown = self.obi_config.is_configured()
            && has_target_span
            && availability != crate::obi::ObiAvailability::RecentlyObserved;
        (
            target,
            availability.as_str(),
            crate::obi::origin_verified_of(&self.obi_counters),
            self.obi_counters.last_accepted_unix_ms,
            crate::obi::last_sample_age_ms(&self.obi_counters, now_mono_ms),
            availability_unknown,
            crate::obi::producer_source_of(&self.obi_config, &self.obi_counters).as_str(),
            self.obi_counters.last_accepted_monotonic_ms,
        )
    }

    pub fn dropped_total(&self) -> DropCounters {
        self.dropped_total
    }

    /// Veces que se construyó la explicación completa (BEG-064).
    pub fn explain_call_count(&self) -> u64 {
        self.counters.explain_calls.load(Ordering::Relaxed)
    }

    /// Pares candidatos realmente visitados por el explicador
    /// completo (BEG-097): solo pares solapados en el tiempo
    /// tras descartar los disjuntos en el barrido, hasta el
    /// límite declarado del detalle. El cruce OBI×SDK ya no
    /// visita pares (uniones fusionadas por servicio).
    pub fn pair_examination_count(&self) -> u64 {
        self.counters.pair_examinations.load(Ordering::Relaxed)
    }

    /// IDs de traza conocidos, ordenados.
    pub fn trace_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.traces.keys().cloned().collect();
        ids.sort();
        ids
    }

    /// Enlace de dominio declarado de una traza, si alguno válido.
    pub fn domain_link(&self, trace_id: &str) -> Option<(InstanceId, OperationId)> {
        self.traces
            .get(trace_id)
            .and_then(|t| t.domain_link.clone())
    }

    fn trace_mut(&mut self, trace_id: &str) -> &mut TraceData {
        if !self.traces.contains_key(trace_id) {
            if self.traces.len() >= MAX_TRACES {
                let victim = self.order.remove(0);
                self.traces.remove(&victim);
                self.evicted_traces += 1;
            }
            self.order.push(trace_id.to_string());
        }
        self.traces
            .entry(trace_id.to_string())
            .or_insert_with(TraceData::new)
    }
}

impl TraceStore {
    /// Ingiere una carga OTLP/JSON: parsea, **sanea** y almacena.
    /// `Err(())` = carga mal formada (400, sin registrar nada).
    /// Tramos individuales inválidos no tumban la carga: se
    /// descartan, se cuentan y, si su `traceId` era válido, la
    /// traza queda marcada parcial con prevalencia explícita.
    pub fn ingest_json(&mut self, body: &[u8]) -> Result<IngestReport, ()> {
        if body.is_empty() || body.len() > MAX_BODY_BYTES {
            return Err(());
        }
        let root = parse_json(body)?;
        let resource_spans = root.get("resourceSpans").and_then(Json::as_arr).ok_or(())?;
        let mut report = IngestReport {
            accepted: 0,
            duplicates: 0,
            invalid_dropped: 0,
            dropped_spans: 0,
            dropped: DropCounters::default(),
            trace_ids: Vec::new(),
            obi_accepted: 0,
            obi_out_of_scope: 0,
        };
        // Omitidas OBI por traza en esta carga (BEG-030): se
        // aplican a las trazas conservadas al terminar; una
        // traza solo omitida nunca se crea (solo contador global).
        let mut obi_omitted_by_trace: HashMap<String, u64> = HashMap::new();
        let mut span_total = 0usize;
        for resource_span in resource_spans {
            // Recurso: solo `service.name` puede retenerse.
            let resource = resource_span.get("resource");
            let resource_attrs = resource.and_then(|r| r.get("attributes"));
            let mut service: Option<String> = None;
            if let Some(attrs) = resource_attrs.and_then(Json::as_arr) {
                for attr in attrs {
                    if attr.get("key").and_then(Json::as_str) == Some("service.name") {
                        if service.is_none() {
                            if let Some(raw) = attr_string(Some(attrs), "service.name") {
                                match valid_name(raw) {
                                    Some(name) if name != "unnamed" || raw.is_empty() => {
                                        service = Some(name)
                                    }
                                    _ => report.dropped.fields += 1,
                                }
                                continue;
                            }
                        }
                    }
                    report.dropped.attributes += 1;
                }
            }
            let scope_spans = match resource_span.get("scopeSpans").and_then(Json::as_arr) {
                Some(list) => list,
                None => continue,
            };
            for scope_span in scope_spans {
                let scope = scope_span.get("scope");
                let mut scope_name: Option<String> = None;
                if let Some(scope) = scope {
                    if let Some(raw) = scope.get("name").and_then(Json::as_str) {
                        match valid_name(raw) {
                            Some(name) => scope_name = Some(name),
                            None => report.dropped.fields += 1,
                        }
                    }
                    // Los atributos de ámbito se descartan enteros.
                    count_attrs(scope.get("attributes"), &mut report.dropped);
                    if let Json::Obj(members) = scope {
                        for (key, _) in members {
                            if !matches!(
                                key.as_str(),
                                "name" | "version" | "attributes" | "droppedAttributesCount"
                            ) {
                                report.dropped.fields += 1;
                            }
                        }
                    }
                }
                let spans = match scope_span.get("spans").and_then(Json::as_arr) {
                    Some(list) => list,
                    None => continue,
                };
                for span in spans {
                    span_total += 1;
                    if span_total > MAX_SPANS {
                        return Err(());
                    }
                    self.ingest_span(
                        span,
                        service.as_deref(),
                        scope_name.as_deref(),
                        &mut report,
                        &mut obi_omitted_by_trace,
                    );
                }
            }
        }
        for (trace_id, omitted) in &obi_omitted_by_trace {
            if let Some(trace) = self.traces.get_mut(trace_id) {
                trace.obi_omitted += omitted;
            }
        }
        report.trace_ids.sort();
        report.trace_ids.dedup();
        self.dropped_total.add(&report.dropped);
        Ok(report)
    }

    fn ingest_span(
        &mut self,
        span: &Json,
        service: Option<&str>,
        scope_name: Option<&str>,
        report: &mut IngestReport,
        obi_omitted_by_trace: &mut HashMap<String, u64>,
    ) {
        // Llegada de este tramo al endpoint autorizado
        // (BEG-073/BEG-100): fecha la última muestra OBI si se
        // almacena, en hora civil (contexto) y en monotónico
        // (caducidad). Los saltos civiles no mueven la edad.
        let arrival_ms = self.now_ms();
        let arrival_mono_ms = self.mono_now_ms();
        let mut counters = DropCounters::default();
        // Campos desconocidos y metadatos fuera de la lista cerrada.
        if let Json::Obj(members) = span {
            for (key, _) in members {
                if !KNOWN_SPAN_KEYS.contains(&key.as_str()) {
                    counters.fields += 1;
                }
            }
        }
        if let Some(state) = span.get("traceState").and_then(Json::as_str) {
            if !state.is_empty() {
                counters.fields += 1;
            }
        }
        // status: código y mensaje no se exponen; el mensaje cuenta.
        if let Some(status) = span.get("status") {
            if status
                .get("message")
                .and_then(Json::as_str)
                .is_some_and(|m| !m.is_empty())
            {
                counters.fields += 1;
            }
        }
        // Eventos: contenido; se descartan con sus atributos.
        if let Some(events) = span.get("events").and_then(Json::as_arr) {
            counters.events += events.len() as u64;
            for event in events {
                count_attrs(event.get("attributes"), &mut counters);
            }
        }

        let trace_raw = span.get("traceId").and_then(Json::as_str).unwrap_or("");
        let trace_id = match valid_hex_id(trace_raw, 32) {
            Some(id) => id,
            None => {
                report.invalid_dropped += 1;
                report.dropped.add(&counters);
                return;
            }
        };
        // A partir de aquí la traza existe aunque el tramo caiga:
        // su descarte queda como prevalencia en la explicación.
        let span_id = match span
            .get("spanId")
            .and_then(Json::as_str)
            .and_then(|s| valid_hex_id(s, 16))
        {
            Some(id) => id,
            None => {
                report.invalid_dropped += 1;
                let trace = self.trace_mut(&trace_id);
                trace.add_hint("missing_span_id_dropped");
                trace.dropped.add(&counters);
                report.dropped.add(&counters);
                return;
            }
        };
        let start_ns = span.get("startTimeUnixNano").and_then(Json::as_u64);
        let end_ns = span.get("endTimeUnixNano").and_then(Json::as_u64);
        let (start_ns, end_ns) = match (start_ns, end_ns) {
            (Some(a), Some(b)) if b >= a => (a, b),
            _ => {
                report.invalid_dropped += 1;
                let trace = self.trace_mut(&trace_id);
                trace.add_hint("invalid_time_range_dropped");
                trace.dropped.add(&counters);
                report.dropped.add(&counters);
                return;
            }
        };
        // Referencia de padre (BEG-064): ausente, nula o vacía =
        // sin padre (raíz); hexadecimal válido = referencia;
        // cualquier otro valor presente = referencia inválida,
        // que jamás se confunde con una raíz ni se expone.
        let (parent_span_id, parent_invalid) = match span.get("parentSpanId") {
            None | Some(Json::Null) => (None, false),
            Some(value) => match value.as_str() {
                Some("") => (None, false),
                Some(raw) => match valid_hex_id(raw, 16) {
                    Some(id) => (Some(id), false),
                    None => (None, true),
                },
                None => (None, true),
            },
        };
        let name = match span.get("name").and_then(Json::as_str) {
            Some(raw) => match valid_name(raw) {
                Some(n) => n,
                None => {
                    counters.fields += 1;
                    "unnamed".to_string()
                }
            },
            None => "unnamed".to_string(),
        };
        // Atributos del tramo: solo el enlace de dominio BEG-015
        // y la procedencia cerrada BEG-030.
        let attrs = span.get("attributes").and_then(Json::as_arr);
        // Procedencia (BEG-030): primer `begira.source` válido
        // manda; valor ajeno o ausente = `unknown` (compatible
        // con BEG-029) y la ocurrencia cuenta como descartada.
        let provenance = attr_string(attrs, "begira.source")
            .and_then(Provenance::from_attr_value)
            .unwrap_or(Provenance::Unknown);
        let mut source_seen = false;
        let mut domain_instance: Option<InstanceId> = None;
        let mut domain_operation: Option<OperationId> = None;
        if let Some(list) = attrs {
            for attr in list {
                match attr.get("key").and_then(Json::as_str) {
                    Some("begira.source") => {
                        if !source_seen && provenance != Provenance::Unknown {
                            source_seen = true;
                        } else {
                            source_seen = true;
                            counters.attributes += 1;
                        }
                    }
                    Some("begira.instance") => {
                        match attr_string(Some(list), "begira.instance")
                            .and_then(|s| InstanceId::new(s).ok())
                        {
                            Some(id) if domain_instance.is_none() => domain_instance = Some(id),
                            _ => counters.attributes += 1,
                        }
                    }
                    Some("begira.operation") => {
                        match attr_string(Some(list), "begira.operation")
                            .and_then(|s| OperationId::new(s).ok())
                        {
                            Some(id) if domain_operation.is_none() => domain_operation = Some(id),
                            _ => counters.attributes += 1,
                        }
                    }
                    _ => counters.attributes += 1,
                }
            }
        }
        // Enlaces: solo traceId/spanId; sus atributos caen enteros.
        // Un enlace presente pero mal formado se cuenta además
        // para la marca de calidad de la traza (BEG-097), igual
        // que la referencia de padre inválida.
        let mut links = Vec::new();
        let mut invalid_links = 0usize;
        // `links` presente pero no-lista (salvo nulo, que cuenta
        // como ausente) es también un enlace inválido.
        match span.get("links") {
            Some(Json::Arr(_)) | None | Some(Json::Null) => {}
            Some(_) => {
                counters.fields += 1;
                invalid_links += 1;
            }
        }
        if let Some(list) = span.get("links").and_then(Json::as_arr) {
            for link in list {
                count_attrs(link.get("attributes"), &mut counters);
                let lt = link
                    .get("traceId")
                    .and_then(Json::as_str)
                    .and_then(|s| valid_hex_id(s, 32));
                let ls = link
                    .get("spanId")
                    .and_then(Json::as_str)
                    .and_then(|s| valid_hex_id(s, 16));
                match (lt, ls) {
                    (Some(t), Some(s)) => links.push(SanitizedLink {
                        trace_id: t,
                        span_id: s,
                    }),
                    _ => {
                        counters.fields += 1;
                        invalid_links += 1;
                    }
                }
            }
        }
        // Dropped*Count del productor: no se inventa contenido,
        // pero la pérdida declarada marca la traza como parcial.
        let producer_dropped = [
            ("droppedAttributesCount", "producer_dropped_attributes"),
            ("droppedEventsCount", "producer_dropped_events"),
            ("droppedLinksCount", "producer_dropped_links"),
        ];
        let mut producer_hints: Vec<&'static str> = Vec::new();
        for (key, hint) in producer_dropped {
            if span.get(key).and_then(Json::as_u64).unwrap_or(0) > 0 {
                producer_hints.push(hint);
            }
        }

        // Ámbito OBI (BEG-030): solo está permitida la medición
        // OBI del servicio objetivo declarado. La omitida no se
        // almacena ni crea su traza; se cuenta en el acuse, en
        // el contador global y por traza si esta se conserva.
        // Su saneamiento ya calculado solo suma al total del
        // acuse (nunca al de una traza que no la conserva).
        if provenance == Provenance::Obi && !self.obi_config.admits(service) {
            report.obi_out_of_scope += 1;
            self.obi_counters.out_of_scope += 1;
            *obi_omitted_by_trace.entry(trace_id.clone()).or_insert(0) += 1;
            report.dropped.add(&counters);
            return;
        }

        let sanitized = SanitizedSpan {
            trace_id: trace_id.clone(),
            span_id: span_id.clone(),
            parent_span_id,
            parent_invalid,
            name,
            service: service.map(str::to_string),
            scope_name: scope_name.map(str::to_string),
            kind: kind_name(span.get("kind")),
            start_ns,
            end_ns,
            links,
            provenance,
        };
        let trace = self.trace_mut(&trace_id);
        trace.dropped.add(&counters);
        report.dropped.add(&counters);
        for hint in producer_hints {
            trace.add_hint(hint);
        }
        if let (Some(instance), Some(operation)) = (domain_instance, domain_operation) {
            match &trace.domain_link {
                None => trace.domain_link = Some((instance, operation)),
                Some(existing) if *existing != (instance, operation) => {
                    trace.add_hint("conflicting_domain_links");
                }
                _ => {}
            }
        }
        if trace.span_index.contains_key(&span_id) {
            // Medida duplicada: manda la primera (decisión arriba).
            *trace.duplicates.entry(span_id).or_insert(0) += 1;
            report.duplicates += 1;
            return;
        }
        if trace.spans.len() >= MAX_SPANS_PER_TRACE {
            // Cota por traza: el tramo sobrante se cuenta y se
            // descarta; la traza queda marcada parcial por la
            // pérdida (memoria acotada, nunca crece sin límite).
            trace.add_hint("spans_overflow_dropped");
            report.dropped_spans += 1;
            return;
        }
        trace.span_index.insert(span_id.clone(), trace.spans.len());
        // Totales del listado (BEG-064): se mantienen aquí, en la
        // ingesta y solo para el tramo conservado, para que
        // listar no tenga que reexplicar la traza. El propio
        // tramo ya está en el índice: un padre que es él mismo
        // no queda colgante, y quien esperaba a este tramo deja
        // de estarlo.
        trace.dangling_parents.remove(&span_id);
        trace.min_start_ns = Some(match trace.min_start_ns {
            Some(current) => current.min(start_ns),
            None => start_ns,
        });
        trace.max_end_ns = Some(match trace.max_end_ns {
            Some(current) => current.max(end_ns),
            None => end_ns,
        });
        if invalid_links > 0 {
            trace.invalid_link_count += invalid_links;
        }
        if sanitized.parent_invalid {
            trace.invalid_parent_count += 1;
        } else {
            match &sanitized.parent_span_id {
                None => trace.root_count += 1,
                Some(parent) => {
                    if !trace.span_index.contains_key(parent) {
                        trace.dangling_parents.insert(parent.clone());
                    }
                }
            }
        }
        trace.spans.push(sanitized);
        report.accepted += 1;
        if provenance == Provenance::Obi {
            // Evidencia del productor separado (BEG-030/BEG-073):
            // solo cuenta lo efectivamente almacenado, y fecha la
            // última muestra con su llegada al endpoint autorizado.
            // Las omitidas de otro servicio jamás mueven la fecha.
            report.obi_accepted += 1;
            self.obi_counters.accepted += 1;
            self.obi_counters.last_accepted_unix_ms = Some(arrival_ms);
            self.obi_counters.last_accepted_monotonic_ms = Some(arrival_mono_ms);
        }
        if !report.trace_ids.contains(&trace_id) {
            report.trace_ids.push(trace_id);
        }
    }
}

// ---------------------------------------------------------------------
// Explicación por traza: medido / solapamiento / sin señal / parcial.

/// Intervalo [start, end) en nanosegundos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Interval {
    start: u64,
    end: u64,
}

fn merge_intervals(mut intervals: Vec<Interval>) -> Vec<Interval> {
    intervals.sort_by_key(|i| (i.start, i.end));
    let mut merged: Vec<Interval> = Vec::new();
    for iv in intervals {
        if iv.end <= iv.start {
            continue;
        }
        match merged.last_mut() {
            Some(last) if iv.start <= last.end => {
                if iv.end > last.end {
                    last.end = iv.end;
                }
            }
            _ => merged.push(iv),
        }
    }
    merged
}

/// Resta los intervalos `cuts` (fusionados) de `base`.
fn subtract(base: Interval, cuts: &[Interval]) -> Vec<Interval> {
    let mut out = Vec::new();
    let mut cursor = base.start;
    for cut in cuts {
        let s = cut.start.max(base.start);
        let e = cut.end.min(base.end);
        if e <= s {
            continue;
        }
        if s > cursor {
            out.push(Interval {
                start: cursor,
                end: s,
            });
        }
        if e > cursor {
            cursor = e;
        }
    }
    if cursor < base.end {
        out.push(Interval {
            start: cursor,
            end: base.end,
        });
    }
    out
}

fn intersect(a: Interval, b: Interval) -> u64 {
    let s = a.start.max(b.start);
    let e = a.end.min(b.end);
    if e > s {
        e - s
    } else {
        0
    }
}

/// Segmento de la explicación: tiempo propio de un tramo o hueco.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment {
    SpanSelf {
        span_id: String,
        name: String,
        start: u64,
        end: u64,
        provenance: Provenance,
    },
    Gap {
        start: u64,
        end: u64,
        after: Vec<String>,
        before: Vec<String>,
    },
}

impl Segment {
    fn start(&self) -> u64 {
        match self {
            Segment::SpanSelf { start, .. } => *start,
            Segment::Gap { start, .. } => *start,
        }
    }

    fn duration(&self) -> u64 {
        match self {
            Segment::SpanSelf { start, end, .. } => end - start,
            Segment::Gap { start, end, .. } => end - start,
        }
    }

    fn sort_key(&self) -> (u64, u8, String) {
        match self {
            Segment::SpanSelf { span_id, start, .. } => (*start, 0, span_id.clone()),
            Segment::Gap { start, .. } => (*start, 1, String::new()),
        }
    }

    fn to_json(&self) -> String {
        match self {
            Segment::SpanSelf {
                span_id,
                name,
                start,
                end,
                provenance,
            } => format!(
                "{{\"kind\":\"span\",\"span_id\":{},\"name\":{},\"start_ns\":{},\"end_ns\":{},\"duration_ns\":{},\"provenance\":{}}}",
                json_string(span_id),
                json_string(name),
                start,
                end,
                end - start,
                json_string(provenance.as_str()),
            ),
            Segment::Gap { start, end, after, before } => {
                let list = |ids: &[String]| {
                    ids.iter().map(|i| json_string(i)).collect::<Vec<_>>().join(",")
                };
                format!(
                    "{{\"kind\":\"gap\",\"span_id\":null,\"name\":null,\"start_ns\":{},\"end_ns\":{},\"duration_ns\":{},\"after\":[{}],\"before\":[{}]}}",
                    start,
                    end,
                    end - start,
                    list(after),
                    list(before),
                )
            }
        }
    }
}

/// Ancestro estricto de `maybe_ancestor`, caminando padres ya
/// conocidos (protegido contra ciclos).
fn is_ancestor(
    spans_by_id: &HashMap<String, usize>,
    spans: &[SanitizedSpan],
    maybe_ancestor: &str,
    span_idx: usize,
) -> bool {
    let mut seen: HashSet<String> = HashSet::new();
    let mut current = spans[span_idx].parent_span_id.clone();
    while let Some(parent) = current {
        if parent == maybe_ancestor {
            return true;
        }
        if !seen.insert(parent.clone()) {
            return false;
        }
        current = spans_by_id
            .get(&parent)
            .map(|&i| spans[i].parent_span_id.clone())
            .flatten();
    }
    false
}

/// Índice de ancestros en O(1) por consulta (BEG-097): un
/// recorrido DFS del bosque de padres efectivos asigna a cada
/// tramo un intervalo `[tin, tout)` y su árbol, de modo que
/// `maybe` es ancestro estricto de `span` si su intervalo lo
/// contiene en el mismo árbol. Los tramos cuyo camino de padres
/// entra en un ciclo (incluido el padre propio, un anillo de
/// longitud 1) conservan exactamente la semántica del paseo
/// protegido `is_ancestor`: sus ancestros son los del camino
/// hasta la entrada del anillo más todos los nodos del anillo
/// alcanzado. Sin esto, un par candidato ya solapado en el
/// tiempo podía costar un paseo por la cadena de padres (y una
/// asignación por llamada); con esto, la comparación es un par
/// de lecturas de vectores ya construidos en O(n). No es un
/// motor de grafos: dos pases lineales sobre el índice por ID
/// ya existente. El test de equivalencia contra `is_ancestor`
/// en grafos pequeños con ciclos, padres propios y padres
/// ausentes fija la equivalencia.
struct AncestorIndex {
    tin: Vec<u32>,
    tout: Vec<u32>,
    tree: Vec<usize>,
    /// Anillo alcanzado siguiendo padres, si el camino entra en
    /// un ciclo; `ring_of` es el anillo propio de cada nodo que
    /// forma parte de uno.
    comp_ring: Vec<Option<usize>>,
    ring_of: Vec<Option<usize>>,
    self_parent: bool,
    has_parent_cycle: bool,
}

impl AncestorIndex {
    fn build(spans: &[SanitizedSpan], by_id: &HashMap<String, usize>) -> Self {
        let n = spans.len();
        let orig_parent: Vec<Option<usize>> = spans
            .iter()
            .map(|s| {
                s.parent_span_id
                    .as_ref()
                    .and_then(|p| by_id.get(p).copied())
            })
            .collect();
        let self_parent = (0..n).any(|i| orig_parent[i] == Some(i));
        // Anillos del grafo funcional de padres (sellos por paseo).
        let mut comp_ring: Vec<Option<usize>> = vec![None; n];
        let mut ring_of: Vec<Option<usize>> = vec![None; n];
        let mut rings: Vec<Vec<usize>> = Vec::new();
        let mut finished = vec![false; n];
        let mut stamp = vec![0u32; n];
        let mut pos = vec![-1i32; n];
        let mut mark = 0u32;
        for start in 0..n {
            if finished[start] {
                continue;
            }
            mark += 1;
            let mut path: Vec<usize> = Vec::new();
            let mut found_ring: Option<usize> = None;
            let mut inherit_ring: Option<usize> = None;
            let mut current = Some(start);
            while let Some(idx) = current {
                if finished[idx] {
                    inherit_ring = comp_ring[idx];
                    break;
                }
                if stamp[idx] == mark {
                    let ring = path[pos[idx] as usize..].to_vec();
                    let rid = rings.len();
                    for &rn in &ring {
                        ring_of[rn] = Some(rid);
                    }
                    rings.push(ring);
                    found_ring = Some(rid);
                    break;
                }
                stamp[idx] = mark;
                pos[idx] = path.len() as i32;
                path.push(idx);
                current = orig_parent[idx];
            }
            if let Some(r) = found_ring.or(inherit_ring) {
                for &p in &path {
                    comp_ring[p] = Some(r);
                }
            }
            for &p in &path {
                finished[p] = true;
                pos[p] = -1;
            }
        }
        let has_parent_cycle = rings.iter().any(|r| r.len() >= 2);
        // Bosque efectivo: sin la arista de cada nodo de anillo
        // hacia su sucesor (y sin el padre propio); los demás
        // alimentan el árbol de su nodo de anillo de entrada.
        let mut ep_children: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut is_root = vec![true; n];
        for (i, parent) in orig_parent.iter().enumerate() {
            if ring_of[i].is_none() {
                if let Some(p) = parent {
                    if *p != i {
                        is_root[i] = false;
                        ep_children[*p].push(i);
                    }
                }
            }
        }
        // DFS iterativo: el subárbol de `node` ocupa `[tin, tout)`.
        let mut tin = vec![0u32; n];
        let mut tout = vec![0u32; n];
        let mut tree = vec![usize::MAX; n];
        let mut timer = 0u32;
        let mut stack: Vec<(usize, usize, bool)> = Vec::new();
        for root in (0..n).rev() {
            if is_root[root] {
                stack.push((root, root, false));
            }
        }
        while let Some((node, root, entered)) = stack.pop() {
            if entered {
                tout[node] = timer;
                continue;
            }
            tin[node] = timer;
            timer += 1;
            tree[node] = root;
            stack.push((node, root, true));
            for &child in ep_children[node].iter().rev() {
                stack.push((child, root, false));
            }
        }
        Self {
            tin,
            tout,
            tree,
            comp_ring,
            ring_of,
            self_parent,
            has_parent_cycle,
        }
    }

    /// Ancestro estricto, con la misma semántica que el paseo
    /// `is_ancestor` sobre los padres ya conocidos.
    fn is_ancestor(&self, maybe_ancestor: usize, span: usize) -> bool {
        if let Some(r) = self.comp_ring[span] {
            if self.ring_of[maybe_ancestor] == Some(r) {
                return true;
            }
        }
        if maybe_ancestor == span {
            return false;
        }
        self.tree[maybe_ancestor] == self.tree[span]
            && self.tin[maybe_ancestor] <= self.tin[span]
            && self.tin[span] < self.tout[maybe_ancestor]
    }
}

/// Añade un motivo de parcialidad sin duplicar.
fn push_reason(reasons: &mut Vec<&'static str>, reason: &'static str) {
    if !reasons.contains(&reason) {
        reasons.push(reason);
    }
}

/// Motivos de parcialidad comunes al detalle y al listado
/// (BEG-064), en un único orden para que ambos coincidan: los
/// declarados en la ingesta primero; después, distinguidos, el
/// padre válido ausente (`missing_parent`), la referencia de
/// padre inválida (`invalid_parent_reference`), el enlace
/// inválido (`invalid_link_reference`, BEG-097), el padre
/// propio (`self_parent_reference`) y el ciclo de padres
/// (`parent_cycle`), la raíz ausente o múltiple y el destino de
/// enlace ausente. La traza truncada por cota ya llega declarada
/// en la ingesta como `spans_overflow_dropped`.
fn base_partial_reasons(
    hints: &[&'static str],
    missing_parent: bool,
    invalid_parent: bool,
    invalid_link: bool,
    self_parent: bool,
    parent_cycle: bool,
    root_count: usize,
    no_spans: bool,
    link_target_missing: bool,
    obi_availability_unknown: bool,
) -> Vec<&'static str> {
    let mut reasons: Vec<&'static str> = hints.to_vec();
    if missing_parent {
        push_reason(&mut reasons, "missing_parent");
    }
    if invalid_parent {
        push_reason(&mut reasons, "invalid_parent_reference");
    }
    if invalid_link {
        push_reason(&mut reasons, "invalid_link_reference");
    }
    if self_parent {
        push_reason(&mut reasons, "self_parent_reference");
    }
    if parent_cycle {
        push_reason(&mut reasons, "parent_cycle");
    }
    if no_spans || root_count == 0 {
        push_reason(&mut reasons, "root_missing");
    }
    if root_count > 1 {
        push_reason(&mut reasons, "multiple_roots");
    }
    if link_target_missing {
        push_reason(&mut reasons, "link_target_missing");
    }
    if obi_availability_unknown {
        // BEG-073: la operación del servicio objetivo sigue
        // consultable, pero sin entrega OBI reciente su
        // disponibilidad es desconocida; se declara con el
        // mismo mecanismo de motivos, no con un canal aparte.
        push_reason(&mut reasons, "obi_producer_availability_unknown");
    }
    reasons
}

/// Tramo (propio o hueco) más largo sin construir el detalle
/// (BEG-064): piezas de tiempo propio de cada tramo —su intervalo
/// menos el de sus hijos directos presentes— y huecos de la unión
/// medida, con el mismo desempate que la explicación completa
/// (orden por inicio, tramo antes que hueco, primer máximo). No
/// examina pares de tramos, no cuenta solapamientos y no
/// serializa ningún tramo; de los huecos solo conserva el
/// intervalo, porque el resumen declara únicamente su duración.
fn longest_segment_light(spans: &[SanitizedSpan], shape: &AncestorIndex) -> Option<Segment> {
    let mut children: HashMap<String, Vec<usize>> = HashMap::new();
    for (idx, span) in spans.iter().enumerate() {
        // La arista de un nodo de anillo hacia su sucesor (ciclo
        // o padre propio) no es una relación padre-hijo para el
        // tiempo propio: sin excluirla, el tramo se restaría a
        // sí mismo o a su pareja de ciclo y desaparecería del
        // más largo (BEG-097). La marca va aparte.
        if shape.ring_of[idx].is_none() {
            if let Some(parent) = &span.parent_span_id {
                children.entry(parent.clone()).or_default().push(idx);
            }
        }
    }
    let mut candidates: Vec<Segment> = Vec::new();
    for span in spans {
        let base = Interval {
            start: span.start_ns,
            end: span.end_ns,
        };
        let cuts: Vec<Interval> = children
            .get(&span.span_id)
            .map(|kids| {
                merge_intervals(
                    kids.iter()
                        .map(|&k| Interval {
                            start: spans[k].start_ns,
                            end: spans[k].end_ns,
                        })
                        .collect(),
                )
            })
            .unwrap_or_default();
        for piece in subtract(base, &cuts) {
            candidates.push(Segment::SpanSelf {
                span_id: span.span_id.clone(),
                name: span.name.clone(),
                start: piece.start,
                end: piece.end,
                provenance: span.provenance,
            });
        }
    }
    let union = merge_intervals(
        spans
            .iter()
            .map(|s| Interval {
                start: s.start_ns,
                end: s.end_ns,
            })
            .collect(),
    );
    for pair in union.windows(2) {
        let (prev, next) = (pair[0], pair[1]);
        if next.start > prev.end {
            candidates.push(Segment::Gap {
                start: prev.end,
                end: next.start,
                after: Vec::new(),
                before: Vec::new(),
            });
        }
    }
    candidates.sort_by_key(|s| s.sort_key());
    let mut longest: Option<Segment> = None;
    for segment in &candidates {
        let better = match &longest {
            None => true,
            Some(current) => segment.duration() > current.duration(),
        };
        if better {
            longest = Some(segment.clone());
        }
    }
    longest
}

/// JSON del tramo más largo declarado en un resumen. Sin
/// `provenance`: el formato de `longest` es contrato BEG-029
/// intacto; la procedencia se declara en el segmento y en la
/// fila del tramo (BEG-030).
fn segment_longest_json(longest: &Option<Segment>) -> String {
    match longest {
        None => "null".to_string(),
        Some(Segment::SpanSelf { span_id, name, .. }) => format!(
            "{{\"kind\":\"span\",\"span_id\":{},\"name\":{},\"duration_ns\":{}}}",
            json_string(span_id),
            json_string(name),
            longest.as_ref().unwrap().duration(),
        ),
        Some(Segment::Gap { .. }) => format!(
            "{{\"kind\":\"gap\",\"span_id\":null,\"name\":null,\"duration_ns\":{}}}",
            longest.as_ref().unwrap().duration(),
        ),
    }
}

/// Enlace explícito visto desde la explicación.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkView {
    from_span_id: String,
    to_trace_id: String,
    to_span_id: String,
    target_present: bool,
}

/// Conteo por procedencia de un solo servicio (BEG-073): la
/// identidad que separa servicios en la misma consulta.
/// `service: None` = tramos sin `service.name` conservado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceProvenanceSummary {
    pub service: Option<String>,
    pub obi: usize,
    pub sdk: usize,
    pub unknown: usize,
}

impl ServiceProvenanceSummary {
    fn to_json(&self) -> String {
        let service = self
            .service
            .as_deref()
            .map(json_string)
            .unwrap_or_else(|| "null".to_string());
        format!(
            "{{\"service\":{},\"obi\":{},\"sdk\":{},\"unknown\":{}}}",
            service, self.obi, self.sdk, self.unknown
        )
    }
}

/// Explicación completa de una traza, lista para serializar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Explanation {
    pub trace_id: String,
    pub partial_reasons: Vec<&'static str>,
    pub envelope_ns: u64,
    pub measured_union_ns: u64,
    pub gap_total_ns: u64,
    pub overlap_total_ns: u64,
    pub longest: Option<Segment>,
    pub segments: Vec<Segment>,
    pub spans_json: Vec<String>,
    pub overlaps: Vec<(String, String, u64)>,
    pub links: Vec<LinkView>,
    pub duplicates: Vec<(String, u64)>,
    pub dropped: DropCounters,
    pub domain_link: Option<DomainLinkView>,
    pub span_count: usize,
    /// Tramos conservados por procedencia (BEG-030).
    pub obi_count: usize,
    pub sdk_count: usize,
    pub unknown_count: usize,
    /// Solapamiento OBI∩SDK fusionado (BEG-030): unión de las
    /// intersecciones entre tramos OBI y SDK de cualquier
    /// relación. Es el tiempo que la suma ingenua contaría dos
    /// veces; `measured_union_ns` ya lo cuenta una sola.
    pub cross_provenance_overlap_ns: u64,
    /// Suma ingenua de duraciones de tramos conservados, solo
    /// como contraste declarado (BEG-030): nunca es la duración
    /// explicada, que es la unión medida.
    pub sum_span_durations_ns: u64,
    /// Mediciones OBI omitidas por ámbito de esta traza
    /// (BEG-030). Declaradas aquí; no marcan parcialidad porque
    /// la omisión es la política de ámbito, no una pérdida del
    /// productor dentro del ámbito permitido.
    pub obi_out_of_scope_omitted: u64,
    /// Desglose por servicio (BEG-073): un segundo servicio en
    /// la misma traza no se mezcla en los conteos del objetivo;
    /// ordenado por servicio (`None` primero).
    pub services: Vec<ServiceProvenanceSummary>,
    /// Tramos conservados cuyo servicio no es el objetivo
    /// declarado (BEG-073); 0 sin declaración OBI. Declarados,
    /// jamás fusionados en el solapamiento del objetivo.
    pub other_service_span_count: usize,
    /// ¿La traza mezcla más de un servicio (BEG-073)?
    pub mixed_services: bool,
    /// Disponibilidad del productor OBI al consultar
    /// (BEG-073): nunca sondeada; sin entrega reciente es
    /// desconocida aunque la muestra histórica exista.
    pub obi_availability: &'static str,
    /// ¿Hubo origen verificado alguna vez (BEG-073)?
    pub obi_origin_verified: bool,
    /// Servicio objetivo OBI declarado, si lo hay (BEG-073).
    pub obi_target_service: Option<String>,
    /// Llegada de la última muestra OBI en ámbito (BEG-073).
    /// Hora civil: solo contexto mostrado (BEG-100).
    pub obi_last_sample_at_unix_ms: Option<u64>,
    /// Edad monotónica de esa muestra al consultar
    /// (BEG-100): la única que decide la vigencia.
    pub obi_last_sample_age_ms: Option<u64>,
    /// Base del productor al consultar (BEG-100):
    /// `declared`/`observed`/`indeterminate`.
    pub obi_producer_source: &'static str,
    /// Sello monotónico de la última muestra (BEG-100).
    pub obi_last_sample_at_monotonic_ms: Option<u64>,
}

fn opt_u64_json(value: Option<u64>) -> String {
    value
        .map(|v| v.to_string())
        .unwrap_or_else(|| "null".to_string())
}

impl Explanation {
    pub fn is_partial(&self) -> bool {
        !self.partial_reasons.is_empty()
    }

    fn longest_json(&self) -> String {
        segment_longest_json(&self.longest)
    }

    /// Cobertura OBI al consultar (BEG-073): la ausencia del
    /// productor queda explícita junto a la operación, que
    /// sigue devolviendo todo lo ya ingerido.
    fn obi_coverage_json(&self) -> String {
        let target = self
            .obi_target_service
            .as_deref()
            .map(json_string)
            .unwrap_or_else(|| "null".to_string());
        format!(
            "{{\"target_service\":{},\"producer_source\":{},\"availability\":{},\"origin_verified\":{},\"last_sample_at_unix_ms\":{},\"last_sample_at_monotonic_ms\":{},\"last_sample_age_ms\":{},\"freshness_window_ms\":{},\"freshness_clock\":\"monotonic\",\"civil_time_role\":\"context_only\"}}",
            target,
            json_string(self.obi_producer_source),
            json_string(self.obi_availability),
            self.obi_origin_verified,
            opt_u64_json(self.obi_last_sample_at_unix_ms),
            opt_u64_json(self.obi_last_sample_at_monotonic_ms),
            opt_u64_json(self.obi_last_sample_age_ms),
            crate::obi::PRODUCER_FRESHNESS_WINDOW_MS,
        )
    }

    pub fn to_json(&self) -> String {
        let reasons = self
            .partial_reasons
            .iter()
            .map(|r| json_string(r))
            .collect::<Vec<_>>()
            .join(",");
        let segments = self
            .segments
            .iter()
            .map(|s| s.to_json())
            .collect::<Vec<_>>()
            .join(",");
        let spans = self.spans_json.join(",");
        let overlaps = self
            .overlaps
            .iter()
            .map(|(a, b, ns)| {
                format!(
                    "{{\"a\":{},\"b\":{},\"overlap_ns\":{}}}",
                    json_string(a),
                    json_string(b),
                    ns
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let links = self
            .links
            .iter()
            .map(|l| {
                format!(
                    "{{\"from_span_id\":{},\"to_trace_id\":{},\"to_span_id\":{},\"target_present\":{}}}",
                    json_string(&l.from_span_id),
                    json_string(&l.to_trace_id),
                    json_string(&l.to_span_id),
                    l.target_present,
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let duplicates = self
            .duplicates
            .iter()
            .map(|(id, n)| format!("{{\"span_id\":{},\"count\":{}}}", json_string(id), n))
            .collect::<Vec<_>>()
            .join(",");
        let domain = self
            .domain_link
            .as_ref()
            .map(|d| d.to_json())
            .unwrap_or_else(|| "null".to_string());
        let services = self
            .services
            .iter()
            .map(|s| s.to_json())
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"trace_id\":{},\"partial\":{},\"partial_reasons\":[{}],\"envelope_ns\":{},\"measured_union_ns\":{},\"gap_total_ns\":{},\"overlap_total_ns\":{},\"longest\":{},\"segments\":[{}],\"spans\":[{}],\"overlaps\":[{}],\"links\":[{}],\"duplicates\":[{}],\"dropped\":{},\"domain_link\":{},\"span_count\":{},\"provenance_counts\":{{\"obi\":{},\"sdk\":{},\"unknown\":{}}},\"cross_provenance_overlap_ns\":{},\"sum_span_durations_ns\":{},\"obi_out_of_scope_omitted\":{},\"services\":[{}],\"other_service_span_count\":{},\"mixed_services\":{},\"obi_coverage\":{}}}",
            json_string(&self.trace_id),
            self.is_partial(),
            reasons,
            self.envelope_ns,
            self.measured_union_ns,
            self.gap_total_ns,
            self.overlap_total_ns,
            self.longest_json(),
            segments,
            spans,
            overlaps,
            links,
            duplicates,
            self.dropped.to_json(),
            domain,
            self.span_count,
            self.obi_count,
            self.sdk_count,
            self.unknown_count,
            self.cross_provenance_overlap_ns,
            self.sum_span_durations_ns,
            self.obi_out_of_scope_omitted,
            services,
            self.other_service_span_count,
            self.mixed_services,
            self.obi_coverage_json(),
        )
    }

    /// Resumen para el listado de trazas.
    pub fn summary_json(&self) -> String {
        let reasons = self
            .partial_reasons
            .iter()
            .map(|r| json_string(r))
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"trace_id\":{},\"span_count\":{},\"partial\":{},\"partial_reasons\":[{}],\"envelope_ns\":{},\"longest\":{}}}",
            json_string(&self.trace_id),
            self.span_count,
            self.is_partial(),
            reasons,
            self.envelope_ns,
            self.longest_json(),
        )
    }
}

/// Copia acotada de una traza para explicarla fuera del bloqueo
/// del almacén (BEG-064). `spans` respeta la misma cota que el
/// almacén (`MAX_SPANS_PER_TRACE`, aplicada en la ingesta):
/// copiarla nunca retiene más que lo ya retenido. La presencia
/// del destino de cada enlace se resuelve al copiarla, bajo el
/// bloqueo, porque apunta a otras trazas; el resto de la
/// explicación no toca el almacén y produce el mismo resultado
/// que explicar bajo el bloqueo sobre los mismos datos.
#[derive(Clone, Debug)]
pub struct TraceSnapshot {
    pub trace_id: String,
    pub spans: Vec<SanitizedSpan>,
    /// Duplicados por tramo, ya ordenados por ID.
    pub duplicates: Vec<(String, u64)>,
    pub dropped: DropCounters,
    pub hints: Vec<&'static str>,
    /// Enlaces mal formados en tramos conservados (BEG-097),
    /// copiado del total mantenido en la ingesta.
    pub invalid_link_count: usize,
    pub domain_link: Option<(InstanceId, OperationId)>,
    pub obi_omitted: u64,
    /// Cobertura OBI al copiar la instantánea (BEG-073):
    /// objetivo, disponibilidad derivada en ese instante,
    /// origen verificado, última muestra con su edad y el
    /// motivo de disponibilidad desconocida ya resuelto.
    pub obi_target_service: Option<String>,
    pub obi_availability: &'static str,
    pub obi_origin_verified: bool,
    pub obi_last_sample_at_unix_ms: Option<u64>,
    pub obi_last_sample_age_ms: Option<u64>,
    /// Base del productor en la instantánea (BEG-100).
    pub obi_producer_source: &'static str,
    /// Sello monotónico de la última muestra (BEG-100).
    pub obi_last_sample_at_monotonic_ms: Option<u64>,
    pub obi_availability_unknown: bool,
    /// Presencia del destino de cada enlace, en el orden de
    /// `spans` y de los enlaces de cada tramo.
    pub link_targets_present: Vec<bool>,
    counters: Arc<StoreCounters>,
}

impl TraceStore {
    /// Explicación de una traza. `domain` es la vista ya resuelta
    /// por el supervisor contra el correlador de BEG-015 (si la
    /// traza declara enlace y el llamante no lo pasa, se expone
    /// declarado y sin resolver, nunca inventado).
    pub fn explain(&self, trace_id: &str, domain: Option<&DomainLinkView>) -> Option<Explanation> {
        let snapshot = self.snapshot(trace_id)?;
        Some(explain_snapshot(&snapshot, domain))
    }

    /// Copia acotada de una traza (BEG-064), para explicarla
    /// fuera del bloqueo: quien llama toma la instantánea bajo
    /// el bloqueo compartido y después suelta el almacén.
    pub fn snapshot(&self, trace_id: &str) -> Option<TraceSnapshot> {
        let trace = self.traces.get(trace_id)?;
        let mut duplicates: Vec<(String, u64)> = trace
            .duplicates
            .iter()
            .map(|(k, &v)| (k.clone(), v))
            .collect();
        duplicates.sort();
        let mut link_targets_present: Vec<bool> = Vec::new();
        for span in &trace.spans {
            for link in &span.links {
                link_targets_present.push(
                    self.traces
                        .get(&link.trace_id)
                        .map(|t| t.span_index.contains_key(&link.span_id))
                        .unwrap_or(false),
                );
            }
        }
        let (
            obi_target_service,
            obi_availability,
            obi_origin_verified,
            obi_last_sample_at_unix_ms,
            obi_last_sample_age_ms,
            obi_availability_unknown,
            obi_producer_source,
            obi_last_sample_at_monotonic_ms,
        ) = self.obi_coverage_now(&trace.spans);
        Some(TraceSnapshot {
            trace_id: trace_id.to_string(),
            spans: trace.spans.clone(),
            duplicates,
            dropped: trace.dropped,
            hints: trace.hints.clone(),
            invalid_link_count: trace.invalid_link_count,
            domain_link: trace.domain_link.clone(),
            obi_omitted: trace.obi_omitted,
            obi_target_service,
            obi_availability,
            obi_origin_verified,
            obi_last_sample_at_unix_ms,
            obi_last_sample_age_ms,
            obi_producer_source,
            obi_last_sample_at_monotonic_ms,
            obi_availability_unknown,
            link_targets_present,
            counters: Arc::clone(&self.counters),
        })
    }
}

/// Explicación completa de una instantánea (BEG-064), sin tocar
/// el almacén: el resultado es idéntico al de `TraceStore::explain`
/// sobre los mismos datos. Cuenta su llamada y los pares
/// examinados en los contadores compartidos de la instantánea.
pub fn explain_snapshot(
    snap: &TraceSnapshot,
    domain: Option<&DomainLinkView>,
) -> Explanation {
    snap.counters.explain_calls.fetch_add(1, Ordering::Relaxed);
    let mut pairs_examined: u64 = 0;
    let spans = &snap.spans;
    // El índice por ID se reconstruye sobre la copia: la ingesta
    // ya deduplicó por tramo, así que no hay colisión posible.
    let by_id: HashMap<String, usize> = spans
        .iter()
        .enumerate()
        .map(|(idx, s)| (s.span_id.clone(), idx))
        .collect();
    let by_id = &by_id;
    // Índice de ancestros O(1) y marcas de forma (padre propio,
    // ciclo) compartidos por el barrido de solapamientos y los
    // motivos de parcialidad (BEG-097).
    let ancestors = AncestorIndex::build(spans, by_id);

        // Hijos directos por span e intervalos de la envolvente.
        // Como en el pase ligero, la arista de anillo (ciclo o
        // padre propio) no cuenta como hijo.
        let mut children: HashMap<String, Vec<usize>> = HashMap::new();
        for (idx, span) in spans.iter().enumerate() {
            if ancestors.ring_of[idx].is_none() {
                if let Some(parent) = &span.parent_span_id {
                    children.entry(parent.clone()).or_default().push(idx);
                }
            }
        }
        let envelope_ns = spans
            .iter()
            .map(|s| s.end_ns)
            .max()
            .zip(spans.iter().map(|s| s.start_ns).min())
            .map(|(end, start)| end.saturating_sub(start))
            .unwrap_or(0);
        let union = merge_intervals(
            spans
                .iter()
                .map(|s| Interval {
                    start: s.start_ns,
                    end: s.end_ns,
                })
                .collect(),
        );
        let measured_union_ns: u64 = union.iter().map(|i| i.end - i.start).sum();

        // Segmentos: tiempo propio de cada tramo (_intervalo menos
        // hijos directos_) + huecos sin señal entre intervalos.
        let mut segments: Vec<Segment> = Vec::new();
        for (idx, span) in spans.iter().enumerate() {
            let _ = idx;
            let base = Interval {
                start: span.start_ns,
                end: span.end_ns,
            };
            let cuts: Vec<Interval> = children
                .get(&span.span_id)
                .map(|kids| {
                    merge_intervals(
                        kids.iter()
                            .map(|&k| Interval {
                                start: spans[k].start_ns,
                                end: spans[k].end_ns,
                            })
                            .collect(),
                    )
                })
                .unwrap_or_default();
            for piece in subtract(base, &cuts) {
                segments.push(Segment::SpanSelf {
                    span_id: span.span_id.clone(),
                    name: span.name.clone(),
                    start: piece.start,
                    end: piece.end,
                    provenance: span.provenance,
                });
            }
        }
        // Extremos por instante, ordenados una sola vez: antes
        // cada hueco barría la traza entera buscando quién
        // termina o empieza en su borde (O(huecos × tramos));
        // ahora el coste es lineal más el tamaño de la salida.
        let mut ends_at: HashMap<u64, Vec<String>> = HashMap::new();
        let mut starts_at: HashMap<u64, Vec<String>> = HashMap::new();
        for span in spans.iter() {
            ends_at
                .entry(span.end_ns)
                .or_default()
                .push(span.span_id.clone());
            starts_at
                .entry(span.start_ns)
                .or_default()
                .push(span.span_id.clone());
        }
        for ids in ends_at.values_mut().chain(starts_at.values_mut()) {
            ids.sort();
        }
        let mut gap_total_ns: u64 = 0;
        for pair in union.windows(2) {
            let (prev, next) = (pair[0], pair[1]);
            if next.start > prev.end {
                gap_total_ns += next.start - prev.end;
                let after: Vec<String> = ends_at.get(&prev.end).cloned().unwrap_or_default();
                let before: Vec<String> = starts_at.get(&next.start).cloned().unwrap_or_default();
                segments.push(Segment::Gap {
                    start: prev.end,
                    end: next.start,
                    after,
                    before,
                });
            }
        }
        segments.sort_by_key(|s| s.sort_key());
        let mut longest: Option<Segment> = None;
        for segment in &segments {
            let better = match &longest {
                None => true,
                Some(current) => segment.duration() > current.duration(),
            };
            if better {
                longest = Some(segment.clone());
            }
        }

        // Solapamientos entre tramos sin relación ancestro/descendiente.
        // Barrido por inicio con conjunto activo (BEG-097): un
        // tramo expirado (`end <= inicio actual`) es disjunto de
        // este y de todos los siguientes, así que se descarta
        // antes de contar el par y antes de comparar ancestros.
        // Solo se visitan los pares candidatos solapados en el
        // tiempo; `pairs_examined` cuenta esos pares realmente
        // visitados. La comparación de ancestros es el índice
        // O(1) de arriba sobre un par que ya se sabe solapado.
        // Límites declarados: `MAX_DETAIL_OVERLAPS` listados y
        // `MAX_DETAIL_PAIR_EXAMINATIONS` candidatos; al
        // excederlos se detiene el barrido y se declara
        // `detail_overlaps_truncated`.
        let mut overlaps: Vec<(String, String, u64)> = Vec::new();
        let mut overlap_intervals: Vec<Interval> = Vec::new();
        let mut overlaps_truncated = false;
        let mut by_start: Vec<usize> = (0..spans.len()).collect();
        by_start.sort_by(|&x, &y| {
            (spans[x].start_ns, spans[x].end_ns, &spans[x].span_id)
                .cmp(&(spans[y].start_ns, spans[y].end_ns, &spans[y].span_id))
        });
        let mut active: Vec<usize> = Vec::new();
        'sweep: for &cur in &by_start {
            let cur_start = spans[cur].start_ns;
            active.retain(|&a| spans[a].end_ns > cur_start);
            for pos in 0..active.len() {
                let a = active[pos];
                if pairs_examined >= MAX_DETAIL_PAIR_EXAMINATIONS {
                    overlaps_truncated = true;
                    break 'sweep;
                }
                pairs_examined += 1;
                let ia = Interval {
                    start: spans[a].start_ns,
                    end: spans[a].end_ns,
                };
                let ib = Interval {
                    start: spans[cur].start_ns,
                    end: spans[cur].end_ns,
                };
                let ns = intersect(ia, ib);
                if ns == 0 {
                    continue;
                }
                if ancestors.is_ancestor(a, cur) || ancestors.is_ancestor(cur, a) {
                    continue;
                }
                if overlaps.len() >= MAX_DETAIL_OVERLAPS {
                    overlaps_truncated = true;
                    break 'sweep;
                }
                // Tupla en orden de ingesta, como el doble bucle
                // histórico, para que el orden tras `sort` no cambie.
                let (first, second) = if a < cur { (a, cur) } else { (cur, a) };
                overlaps.push((
                    spans[first].span_id.clone(),
                    spans[second].span_id.clone(),
                    ns,
                ));
                overlap_intervals.push(Interval {
                    start: ia.start.max(ib.start),
                    end: ia.end.min(ib.end),
                });
            }
            active.push(cur);
        }
        overlaps.sort();
        let overlap_total_ns: u64 = merge_intervals(overlap_intervals)
            .iter()
            .map(|i| i.end - i.start)
            .sum();

        // Vista por tramo, ordenada por inicio e ID.
        let mut order: Vec<usize> = (0..spans.len()).collect();
        order.sort_by(|&x, &y| {
            (spans[x].start_ns, &spans[x].span_id).cmp(&(spans[y].start_ns, &spans[y].span_id))
        });
        let mut spans_json: Vec<String> = Vec::new();
        for &idx in &order {
            let span = &spans[idx];
            let parent = span
                .parent_span_id
                .as_deref()
                .map(json_string)
                .unwrap_or_else(|| "null".to_string());
            let service = span
                .service
                .as_deref()
                .map(json_string)
                .unwrap_or_else(|| "null".to_string());
            let scope = span
                .scope_name
                .as_deref()
                .map(json_string)
                .unwrap_or_else(|| "null".to_string());
            let overlap_parent = match &span.parent_span_id {
                Some(parent_id) => match by_id.get(parent_id) {
                    Some(&p) => intersect(
                        Interval {
                            start: span.start_ns,
                            end: span.end_ns,
                        },
                        Interval {
                            start: spans[p].start_ns,
                            end: spans[p].end_ns,
                        },
                    ),
                    None => 0,
                },
                None => 0,
            };
            let mut kids: Vec<String> = children
                .get(&span.span_id)
                .map(|list| list.iter().map(|&k| spans[k].span_id.clone()).collect())
                .unwrap_or_default();
            kids.sort();
            let kids_json = kids
                .iter()
                .map(|k| json_string(k))
                .collect::<Vec<_>>()
                .join(",");
            spans_json.push(format!(
                "{{\"span_id\":{},\"parent_span_id\":{},\"name\":{},\"service\":{},\"scope_name\":{},\"kind\":{},\"provenance\":{},\"start_ns\":{},\"end_ns\":{},\"duration_ns\":{},\"overlap_with_parent_ns\":{},\"children\":[{}]}}",
                json_string(&span.span_id),
                parent,
                json_string(&span.name),
                service,
                scope,
                json_string(&span.kind),
                json_string(span.provenance.as_str()),
                span.start_ns,
                span.end_ns,
                span.duration_ns(),
                overlap_parent,
                kids_json,
            ));
        }

        // Enlaces explícitos y su presencia real (solo por IDs),
        // ya resuelta en la instantánea (BEG-064).
        let mut links: Vec<LinkView> = Vec::new();
        let mut link_iter = snap.link_targets_present.iter();
        for span in spans {
            for link in &span.links {
                let present = link_iter.next().copied().unwrap_or(false);
                links.push(LinkView {
                    from_span_id: span.span_id.clone(),
                    to_trace_id: link.trace_id.clone(),
                    to_span_id: link.span_id.clone(),
                    target_present: present,
                });
            }
        }
        links.sort_by(|a, b| {
            (&a.from_span_id, &a.to_trace_id, &a.to_span_id).cmp(&(
                &b.from_span_id,
                &b.to_trace_id,
                &b.to_span_id,
            ))
        });

        let duplicates = snap.duplicates.clone();

        // Motivos de parcialidad: solo hechos declarados/ausencias
        // comprobables por identidad, con el vocabulario común
        // al listado (BEG-064). Nada se rellena. Una referencia
        // de padre inválida no cuenta como raíz.
        let missing_parent = spans.iter().any(|s| {
            s.parent_span_id
                .as_ref()
                .map(|p| !by_id.contains_key(p))
                .unwrap_or(false)
        });
        let invalid_parent = spans.iter().any(|s| s.parent_invalid);
        let roots = spans
            .iter()
            .filter(|s| s.parent_span_id.is_none() && !s.parent_invalid)
            .count();
        let mut reasons = base_partial_reasons(
            &snap.hints,
            missing_parent,
            invalid_parent,
            snap.invalid_link_count > 0,
            ancestors.self_parent,
            ancestors.has_parent_cycle,
            roots,
            spans.is_empty(),
            links.iter().any(|l| !l.target_present),
            snap.obi_availability_unknown,
        );
        if overlaps_truncated {
            push_reason(&mut reasons, "detail_overlaps_truncated");
        }
        let domain_link: Option<DomainLinkView> = match domain {
            Some(view) => Some(view.clone()),
            None => snap
                .domain_link
                .as_ref()
                .map(|(instance, operation)| DomainLinkView {
                    instance: instance.clone(),
                    operation: operation.clone(),
                    resolved: false,
                    state: None,
                }),
        };
        if let Some(view) = &domain_link {
            if !view.resolved {
                push_reason(&mut reasons, "domain_operation_unknown");
            }
        }

        // Reconciliación por procedencia (BEG-030) e identidad
        // por servicio (BEG-073): conteos globales, desglose por
        // servicio y suma ingenua solo como contraste. El
        // solapamiento OBI∩SDK fusionado —la deduplicación entre
        // procedencias— solo fusiona pares del mismo servicio:
        // el SDK de un segundo servicio jamás se descuenta del
        // OBI del objetivo. La duración explicada sigue siendo
        // `measured_union_ns`: el tiempo común del mismo servicio
        // se declara aquí, no se suma dos veces.
        let mut obi_count = 0usize;
        let mut sdk_count = 0usize;
        let mut unknown_count = 0usize;
        let mut sum_span_durations_ns: u64 = 0;
        let mut services: Vec<ServiceProvenanceSummary> = Vec::new();
        for span in spans {
            match span.provenance {
                Provenance::Obi => obi_count += 1,
                Provenance::Sdk => sdk_count += 1,
                Provenance::Unknown => unknown_count += 1,
            }
            sum_span_durations_ns = sum_span_durations_ns.saturating_add(span.duration_ns());
            let entry = match services.iter_mut().find(|e| e.service == span.service) {
                Some(entry) => entry,
                None => {
                    services.push(ServiceProvenanceSummary {
                        service: span.service.clone(),
                        obi: 0,
                        sdk: 0,
                        unknown: 0,
                    });
                    services.last_mut().expect("recién insertado")
                }
            };
            match span.provenance {
                Provenance::Obi => entry.obi += 1,
                Provenance::Sdk => entry.sdk += 1,
                Provenance::Unknown => entry.unknown += 1,
            }
        }
        services.sort_by(|a, b| {
            (a.service.is_some(), a.service.as_deref()).cmp(&(b.service.is_some(), b.service.as_deref()))
        });
        let mixed_services = services.len() > 1;
        let other_service_span_count = match &snap.obi_target_service {
            Some(target) => spans
                .iter()
                .filter(|s| s.service.as_deref() != Some(target.as_str()))
                .count(),
            None => 0,
        };
        // Solapamiento OBI∩SDK por servicio (BEG-097): la unión
        // de las intersecciones por pares es exactamente la
        // intersección de las uniones por procedencia y mismo
        // servicio —otro servicio es identidad distinta y jamás
        // se mezcla en la deduplicación del objetivo—, así que
        // se calcula fusionando intervalos (O(n log n)) en vez
        // de visitar el producto OBI×SDK y contar pares que
        // ningún intervalo comparte. Mismo resultado, sin pares.
        let mut obi_by_service: HashMap<Option<&str>, Vec<Interval>> = HashMap::new();
        let mut sdk_by_service: HashMap<Option<&str>, Vec<Interval>> = HashMap::new();
        for span in spans.iter() {
            let iv = Interval {
                start: span.start_ns,
                end: span.end_ns,
            };
            match span.provenance {
                Provenance::Obi => obi_by_service
                    .entry(span.service.as_deref())
                    .or_default()
                    .push(iv),
                Provenance::Sdk => sdk_by_service
                    .entry(span.service.as_deref())
                    .or_default()
                    .push(iv),
                Provenance::Unknown => {}
            }
        }
        let mut cross_intervals: Vec<Interval> = Vec::new();
        for (service, obi_ivs) in &obi_by_service {
            if let Some(sdk_ivs) = sdk_by_service.get(service) {
                let obi_union = merge_intervals(obi_ivs.clone());
                let sdk_union = merge_intervals(sdk_ivs.clone());
                let (mut i, mut j) = (0usize, 0usize);
                while i < obi_union.len() && j < sdk_union.len() {
                    let start = obi_union[i].start.max(sdk_union[j].start);
                    let end = obi_union[i].end.min(sdk_union[j].end);
                    if end > start {
                        cross_intervals.push(Interval { start, end });
                    }
                    if obi_union[i].end <= sdk_union[j].end {
                        i += 1;
                    } else {
                        j += 1;
                    }
                }
            }
        }
        let cross_provenance_overlap_ns: u64 = merge_intervals(cross_intervals)
            .iter()
            .map(|i| i.end - i.start)
            .sum();

        let explanation = Explanation {
            trace_id: snap.trace_id.clone(),
            partial_reasons: reasons,
            envelope_ns,
            measured_union_ns,
            gap_total_ns,
            overlap_total_ns,
            longest,
            segments,
            spans_json,
            overlaps,
            links,
            duplicates,
            dropped: snap.dropped,
            domain_link,
            span_count: spans.len(),
            obi_count,
            sdk_count,
            unknown_count,
            cross_provenance_overlap_ns,
            sum_span_durations_ns,
            obi_out_of_scope_omitted: snap.obi_omitted,
            services,
            other_service_span_count,
            mixed_services,
            obi_availability: snap.obi_availability,
            obi_origin_verified: snap.obi_origin_verified,
            obi_target_service: snap.obi_target_service.clone(),
            obi_last_sample_at_unix_ms: snap.obi_last_sample_at_unix_ms,
            obi_last_sample_age_ms: snap.obi_last_sample_age_ms,
            obi_producer_source: snap.obi_producer_source,
            obi_last_sample_at_monotonic_ms: snap.obi_last_sample_at_monotonic_ms,
        };
        snap.counters
            .pair_examinations
            .fetch_add(pairs_examined, Ordering::Relaxed);
        explanation
    }

/// Totales de una traza para el listado ordinario (BEG-064):
/// todo precomputado en la ingesta salvo el tramo más largo, que
/// se recalcula en el pase ligero de `longest_segment_light`
/// (sin pares ni detalle completo). Sin el motivo de dominio:
/// ese se aplica al renderizar, cuando el resolvedor ya respondió.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceSummary {
    pub trace_id: String,
    pub span_count: usize,
    pub partial_reasons: Vec<&'static str>,
    pub envelope_ns: u64,
    /// Tramo más largo del pase ligero; si es un hueco, sus
    /// listas `after`/`before` quedan vacías porque el resumen
    /// solo declara su duración (como en `longest` histórico).
    pub longest: Option<Segment>,
    pub domain_link: Option<(InstanceId, OperationId)>,
}

impl TraceSummary {
    /// Mismo formato que el resumen histórico del listado, con
    /// el motivo de dominio aplicado sobre la vista ya resuelta.
    pub fn to_json(&self, domain: Option<&DomainLinkView>) -> String {
        let mut reasons = self.partial_reasons.clone();
        if let Some(view) = domain {
            if !view.resolved {
                push_reason(&mut reasons, "domain_operation_unknown");
            }
        }
        let reasons_json = reasons
            .iter()
            .map(|r| json_string(r))
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"trace_id\":{},\"span_count\":{},\"partial\":{},\"partial_reasons\":[{}],\"envelope_ns\":{},\"longest\":{}}}",
            json_string(&self.trace_id),
            self.span_count,
            !reasons.is_empty(),
            reasons_json,
            self.envelope_ns,
            segment_longest_json(&self.longest),
        )
    }
}

/// Instantánea ligera del listado completo (BEG-064): los
/// totales por traza copiados bajo el bloqueo; el JSON se
/// renderiza fuera de él, resolviendo el dominio contra el
/// correlador sin retener el almacén de trazas.
#[derive(Clone, Debug)]
pub struct ListSnapshot {
    pub traces: Vec<TraceSummary>,
    pub evicted_traces: u64,
    pub dropped_total: DropCounters,
    pub obi_summary: String,
}

impl ListSnapshot {
    /// `GET /v1/traces` sobre la instantánea: cero llamadas al
    /// explicador completo y cero pares examinados (BEG-064).
    pub fn to_json(
        &self,
        resolve: &dyn Fn(&InstanceId, &OperationId) -> Option<String>,
    ) -> String {
        let mut parts: Vec<String> = Vec::new();
        for summary in &self.traces {
            let view = summary.domain_link.as_ref().map(|(instance, operation)| {
                let state = resolve(instance, operation);
                DomainLinkView {
                    resolved: state.is_some(),
                    state,
                    instance: instance.clone(),
                    operation: operation.clone(),
                }
            });
            parts.push(summary.to_json(view.as_ref()));
        }
        format!(
            "{{\"traces\":[{}],\"trace_count\":{},\"evicted_traces\":{},\"dropped_total\":{},\"format\":\"otlp_json\",\"endpoint\":\"POST /v1/traces\",\"obi\":{}}}",
            parts.join(","),
            self.traces.len(),
            self.evicted_traces,
            self.dropped_total.to_json(),
            self.obi_summary,
        )
    }
}

impl TraceStore {
    /// Instantánea ligera del listado (BEG-064): totales
    /// precomputados por traza, en el orden de `trace_ids`. Bajo
    /// el bloqueo solo se leen agregados ya mantenidos y el
    /// intervalo más largo; nada de explicaciones completas.
    pub fn list_snapshot(&self) -> ListSnapshot {
        let traces: Vec<TraceSummary> = self
            .trace_ids()
            .iter()
            .filter_map(|trace_id| {
                self.traces
                    .get(trace_id)
                    .map(|trace| self.light_summary(trace_id, trace))
            })
            .collect();
        ListSnapshot {
            traces,
            evicted_traces: self.evicted_traces,
            dropped_total: self.dropped_total,
            obi_summary: self.obi_summary_json(),
        }
    }

    /// Resumen ligero de una traza (BEG-064) desde los totales
    /// de la ingesta: envolvente y conteos ya mantenidos, los
    /// motivos comunes con el detalle y el pase ligero del más
    /// largo. La presencia de enlaces se comprueba por identidad
    /// (una búsqueda por enlace), sin construir pares.
    fn light_summary(&self, trace_id: &str, trace: &TraceData) -> TraceSummary {
        let envelope_ns = match (trace.min_start_ns, trace.max_end_ns) {
            (Some(start), Some(end)) => end.saturating_sub(start),
            _ => 0,
        };
        let link_target_missing = trace.spans.iter().flat_map(|s| s.links.iter()).any(|link| {
            !self
                .traces
                .get(&link.trace_id)
                .map(|t| t.span_index.contains_key(&link.span_id))
                .unwrap_or(false)
        });
        // Marcas de forma del resumen (BEG-097) desde el mismo
        // índice lineal sobre los tramos conservados: un pase
        // O(n) sin pares, sin explicador y sin contar
        // `pairs_examined`; el enlace inválido llega del total
        // mantenido en la ingesta.
        let shape_by_id: HashMap<String, usize> = trace
            .spans
            .iter()
            .enumerate()
            .map(|(idx, s)| (s.span_id.clone(), idx))
            .collect();
        let shape = AncestorIndex::build(&trace.spans, &shape_by_id);
        TraceSummary {
            trace_id: trace_id.to_string(),
            span_count: trace.spans.len(),
            partial_reasons: base_partial_reasons(
                &trace.hints,
                !trace.dangling_parents.is_empty(),
                trace.invalid_parent_count > 0,
                trace.invalid_link_count > 0,
                shape.self_parent,
                shape.has_parent_cycle,
                trace.root_count,
                trace.spans.is_empty(),
                link_target_missing,
                self.obi_coverage_now(&trace.spans).5,
            ),
            envelope_ns,
            longest: longest_segment_light(&trace.spans, &shape),
            domain_link: trace.domain_link.clone(),
        }
    }

    /// Listado de trazas con el resolvedor de dominio de BEG-015.
    pub fn render_list_json(
        &self,
        resolve: &dyn Fn(&InstanceId, &OperationId) -> Option<String>,
    ) -> String {
        self.list_snapshot().to_json(resolve)
    }
}

/// Emisor externo de prueba (proceso aparte): lee una carga
/// OTLP/JSON por línea de stdin (`#` comenta) y la envía a
/// `POST /v1/traces`, imprimiendo cada informe. Devuelve 0 al
/// agotar la entrada y 1 ante fallo de transporte o respuesta
/// no satisfactoria. Nunca interpreta las trazas: correlacionar
/// y explicar es trabajo exclusivo del supervisor.
pub fn run_external_sender(socket: &Path) -> i32 {
    use std::io::{BufRead, Write};
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for (index, line) in stdin.lock().lines().enumerate() {
        let line = match line {
            Ok(l) => l,
            Err(e) => {
                eprintln!("begira otlp-producer: error leyendo stdin: {e}");
                return 1;
            }
        };
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match crate::client::request_with_body(
            socket,
            "POST",
            "/v1/traces",
            line.as_bytes(),
            "application/json",
        ) {
            Ok(resp) if resp.status == 200 => {
                println!("{}", resp.body.trim());
                let _ = stdout.flush();
            }
            Ok(resp) => {
                eprintln!(
                    "begira otlp-producer: HTTP {} en línea {}: {}",
                    resp.status,
                    index + 1,
                    resp.body.trim()
                );
                return 1;
            }
            Err(e) => {
                eprintln!(
                    "begira otlp-producer: sin conexión con el supervisor en línea {}: {e}",
                    index + 1
                );
                return 1;
            }
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span_json(
        trace: &str,
        span: &str,
        parent: Option<&str>,
        name: &str,
        start: u64,
        end: u64,
        extra: &str,
    ) -> String {
        let parent_json = match parent {
            Some(p) => format!("\"parentSpanId\":\"{p}\","),
            None => String::new(),
        };
        format!(
            "{{\"traceId\":\"{trace}\",\"spanId\":\"{span}\",{parent_json}\"name\":\"{name}\",\"kind\":2,\"startTimeUnixNano\":\"{start}\",\"endTimeUnixNano\":\"{end}\"{extra}}}",
        )
    }

    fn payload(spans: &[String], service: &str) -> String {
        format!(
            "{{\"resourceSpans\":[{{\"resource\":{{\"attributes\":[{{\"key\":\"service.name\",\"value\":{{\"stringValue\":\"{service}\"}}}}]}},\"scopeSpans\":[{{\"scope\":{{\"name\":\"test\"}},\"spans\":[{}]}}]}}]}}",
            spans.join(",")
        )
    }

    const TRACE_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const TRACE_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    #[test]
    fn queue_wait_attributed_to_parent_self_time() {
        // Cola: el hueco entre hijos dentro del padre es tiempo
        // propio del padre y el más largo (AC#2 medido).
        let mut store = TraceStore::new();
        let body = payload(
            &[
                span_json(TRACE_A, "00000000000000a0", None, "root", 0, 100, ""),
                span_json(
                    TRACE_A,
                    "00000000000000a1",
                    Some("00000000000000a0"),
                    "first",
                    0,
                    10,
                    "",
                ),
                span_json(
                    TRACE_A,
                    "00000000000000a2",
                    Some("00000000000000a0"),
                    "second",
                    90,
                    100,
                    "",
                ),
            ],
            "svc-a",
        );
        let report = store.ingest_json(body.as_bytes()).unwrap();
        assert_eq!(report.accepted, 3);
        let explanation = store.explain(TRACE_A, None).unwrap();
        assert!(
            !explanation.is_partial(),
            "reasons={:?}",
            explanation.partial_reasons
        );
        assert_eq!(explanation.envelope_ns, 100);
        assert_eq!(explanation.gap_total_ns, 0);
        assert_eq!(explanation.measured_union_ns, 100);
        let longest = explanation.longest.clone().unwrap();
        assert_eq!(longest.duration(), 80);
        let json = explanation.to_json();
        assert!(
            json.contains("\"kind\":\"span\",\"span_id\":\"00000000000000a0\",\"name\":\"root\""),
            "json={json}"
        );
        assert!(json.contains("\"duration_ns\":80"), "json={json}");
    }

    #[test]
    fn concurrent_traces_never_merge_by_clock() {
        // Dos operaciones simultáneas y entrelazadas en el tiempo:
        // grupos separados por traceId, sin vínculo por reloj.
        let mut store = TraceStore::new();
        let body_a = payload(
            &[span_json(
                TRACE_A,
                "00000000000000a1",
                None,
                "op-a",
                0,
                100,
                "",
            )],
            "svc-a",
        );
        let body_b = payload(
            &[span_json(
                TRACE_B,
                "00000000000000b1",
                None,
                "op-b",
                10,
                50,
                "",
            )],
            "svc-b",
        );
        store.ingest_json(body_a.as_bytes()).unwrap();
        store.ingest_json(body_b.as_bytes()).unwrap();
        assert_eq!(
            store.trace_ids(),
            vec![TRACE_A.to_string(), TRACE_B.to_string()]
        );
        let a = store.explain(TRACE_A, None).unwrap();
        let b = store.explain(TRACE_B, None).unwrap();
        assert_eq!(a.span_count, 1);
        assert_eq!(b.span_count, 1);
        assert_eq!(a.envelope_ns, 100);
        assert_eq!(b.envelope_ns, 40);
        assert!(a.overlaps.is_empty() && b.overlaps.is_empty());
        assert!(!a.to_json().contains(TRACE_B), "a={}", a.to_json());
        assert!(!b.to_json().contains(TRACE_A), "b={}", b.to_json());
    }

    #[test]
    fn orphan_span_is_partial_without_invented_parent() {
        let mut store = TraceStore::new();
        let body = payload(
            &[span_json(
                TRACE_A,
                "00000000000000a1",
                Some("0000000000000999"),
                "orphan",
                0,
                10,
                "",
            )],
            "svc-a",
        );
        store.ingest_json(body.as_bytes()).unwrap();
        let explanation = store.explain(TRACE_A, None).unwrap();
        assert!(explanation.is_partial());
        assert!(explanation.partial_reasons.contains(&"missing_parent"));
        assert!(explanation.partial_reasons.contains(&"root_missing"));
        // La duración medida se conserva; el hueco hasta el padre
        // ausente nunca se rellena como tiempo de un tramo.
        assert_eq!(explanation.measured_union_ns, 10);
    }

    #[test]
    fn sibiling_overlap_distinguished_from_measured() {
        let mut store = TraceStore::new();
        let body = payload(
            &[
                span_json(TRACE_A, "00000000000000a0", None, "root", 0, 100, ""),
                span_json(
                    TRACE_A,
                    "00000000000000a1",
                    Some("00000000000000a0"),
                    "left",
                    0,
                    50,
                    "",
                ),
                span_json(
                    TRACE_A,
                    "00000000000000a2",
                    Some("00000000000000a0"),
                    "right",
                    40,
                    100,
                    "",
                ),
            ],
            "svc-a",
        );
        store.ingest_json(body.as_bytes()).unwrap();
        let explanation = store.explain(TRACE_A, None).unwrap();
        assert_eq!(
            explanation.overlaps,
            vec![(
                "00000000000000a1".to_string(),
                "00000000000000a2".to_string(),
                10
            )]
        );
        assert_eq!(explanation.overlap_total_ns, 10);
        assert!(!explanation.is_partial());
    }

    #[test]
    fn duplicate_span_deduplicated_and_declared() {
        let mut store = TraceStore::new();
        let one = span_json(TRACE_A, "00000000000000a1", None, "op", 0, 10, "");
        let body = payload(&[one.clone(), one], "svc-a");
        let report = store.ingest_json(body.as_bytes()).unwrap();
        assert_eq!(report.accepted, 1);
        assert_eq!(report.duplicates, 1);
        let explanation = store.explain(TRACE_A, None).unwrap();
        assert_eq!(explanation.span_count, 1);
        assert_eq!(
            explanation.duplicates,
            vec![("00000000000000a1".to_string(), 1)]
        );
        assert!(
            !explanation.is_partial(),
            "reasons={:?}",
            explanation.partial_reasons
        );
    }

    #[test]
    fn sanitization_drops_secrets_and_counts() {
        // AC#3: atributos ajenos, eventos y status.message no se
        // conservan ni se exponen; solo cuentan los descartes.
        let mut store = TraceStore::new();
        let extra = ",\"attributes\":[{\"key\":\"http.authorization\",\"value\":{\"stringValue\":\"Bearer SECRET_TOKEN\"}},{\"key\":\"db.statement\",\"value\":{\"stringValue\":\"SELECT secreto\"}}],\"events\":[{\"name\":\"ev\",\"attributes\":[{\"key\":\"csv\",\"value\":{\"stringValue\":\"SECRETO\"}}]}],\"status\":{\"code\":2,\"message\":\"fallo secreto\"},\"traceState\":\"vendor=SECRETO\"";
        let body = payload(
            &[span_json(
                TRACE_A,
                "00000000000000a1",
                None,
                "op",
                0,
                10,
                extra,
            )],
            "svc-a",
        );
        store.ingest_json(body.as_bytes()).unwrap();
        let explanation = store.explain(TRACE_A, None).unwrap();
        let json = explanation.to_json();
        for secret in [
            "SECRET_TOKEN",
            "SECRETO",
            "secreto",
            "http.authorization",
            "db.statement",
            "fallo secreto",
        ] {
            assert!(!json.contains(secret), "{secret} visible en {json}");
        }
        assert_eq!(explanation.dropped.attributes, 3);
        assert_eq!(explanation.dropped.events, 1);
        assert!(
            explanation.dropped.fields >= 2,
            "dropped={:?}",
            explanation.dropped
        );
        let list = store.render_list_json(&|_, _| None);
        assert!(!list.contains("SECRET_TOKEN"), "list={list}");
        assert_eq!(store.dropped_total().attributes, 3);
    }

    #[test]
    fn explicit_link_to_async_work_only() {
        // El trabajo asíncrono se enlaza por `links` explícito;
        // destino presente => sin parcialidad por enlace.
        let mut store = TraceStore::new();
        let extra = ",\"links\":[{\"traceId\":\"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\",\"spanId\":\"00000000000000b1\"}]";
        let body_a = payload(
            &[span_json(
                TRACE_A,
                "00000000000000a1",
                None,
                "producer",
                0,
                10,
                extra,
            )],
            "svc-a",
        );
        let body_b = payload(
            &[span_json(
                TRACE_B,
                "00000000000000b1",
                None,
                "consumer",
                20,
                30,
                "",
            )],
            "svc-b",
        );
        store.ingest_json(body_a.as_bytes()).unwrap();
        store.ingest_json(body_b.as_bytes()).unwrap();
        let explanation = store.explain(TRACE_A, None).unwrap();
        assert_eq!(explanation.links.len(), 1);
        assert!(explanation.links[0].target_present);
        assert!(
            !explanation.is_partial(),
            "reasons={:?}",
            explanation.partial_reasons
        );
        assert!(explanation.to_json().contains("\"target_present\":true"));
    }

    #[test]
    fn gap_without_signal_when_root_missing() {
        // Sin raíz: el hueco entre tramos es tiempo sin señal y
        // compite como candidato a más largo, marcado parcial.
        let mut store = TraceStore::new();
        let body = payload(
            &[
                span_json(
                    TRACE_A,
                    "00000000000000a1",
                    Some("0000000000000999"),
                    "first",
                    0,
                    10,
                    "",
                ),
                span_json(
                    TRACE_A,
                    "00000000000000a2",
                    Some("0000000000000999"),
                    "second",
                    90,
                    100,
                    "",
                ),
            ],
            "svc-a",
        );
        store.ingest_json(body.as_bytes()).unwrap();
        let explanation = store.explain(TRACE_A, None).unwrap();
        assert!(explanation.is_partial());
        assert_eq!(explanation.gap_total_ns, 80);
        assert_eq!(explanation.measured_union_ns, 20);
        match explanation.longest.unwrap() {
            Segment::Gap { start, end, .. } => assert_eq!((start, end), (10, 90)),
            other => panic!("longest debería ser el hueco: {other:?}"),
        }
    }

    #[test]
    fn json_parser_rejects_garbage_and_handles_escapes() {
        assert!(store_ingest_err(b"not json"));
        assert!(store_ingest_err(b"{\"resourceSpans\":[]} extra"));
        let mut store = TraceStore::new();
        let body = payload(
            &[span_json(
                TRACE_A,
                "00000000000000a1",
                None,
                "con\\u00e9",
                0,
                10,
                "",
            )],
            "svc-a",
        );
        store.ingest_json(body.as_bytes()).unwrap();
        let json = store.explain(TRACE_A, None).unwrap().to_json();
        assert!(json.contains("coné"), "json={json}");
    }

    fn store_ingest_err(body: &[u8]) -> bool {
        TraceStore::new().ingest_json(body).is_err()
    }

    #[test]
    fn trace_retention_is_bounded_under_mass_ingest() {
        // Fuga de memoria: el almacén de trazas debe ser acotado y
        // las expulsiones deben quedar declaradas.
        let mut store = TraceStore::new();
        for i in 1..=300u32 {
            let trace = format!("{i:032x}");
            let body = payload(
                &[span_json(&trace, "00000000000000a0", None, "root", 0, 10, "")],
                "svc",
            );
            store.ingest_json(body.as_bytes()).unwrap();
        }
        assert!(
            store.trace_ids().len() <= 256,
            "traces={}",
            store.trace_ids().len()
        );
        let list = store.render_list_json(&|_, _| None);
        assert!(list.contains("\"evicted_traces\":44"), "list={list}");
    }

    fn source_extra(source: &str) -> String {
        format!(
            ",\"attributes\":[{{\"key\":\"begira.source\",\"value\":{{\"stringValue\":\"{source}\"}}}}]"
        )
    }

    fn obi_store() -> TraceStore {
        TraceStore::new_with_obi(
            ObiConfig::new(Some("svc-obi".to_string()), Some("stub".to_string())).unwrap(),
        )
    }

    #[test]
    fn obi_scope_admits_only_declared_service() {
        let mut store = obi_store();
        // En ámbito: OBI del servicio declarado se almacena.
        let body = payload(
            &[span_json(
                TRACE_A,
                "00000000000000a1",
                None,
                "GET /ok",
                0,
                100,
                &source_extra("obi"),
            )],
            "svc-obi",
        );
        let report = store.ingest_json(body.as_bytes()).unwrap();
        assert_eq!(report.accepted, 1);
        assert_eq!(report.obi_accepted, 1);
        assert_eq!(report.obi_out_of_scope, 0);
        let explanation = store.explain(TRACE_A, None).unwrap();
        assert_eq!(explanation.obi_count, 1);
        assert_eq!(explanation.sdk_count, 0);
        assert!(!explanation.is_partial(), "{:?}", explanation.partial_reasons);
        assert!(
            explanation
                .to_json()
                .contains("\"provenance\":\"obi\""),
            "{}",
            explanation.to_json()
        );
        assert!(store.obi_status_json().contains("\"producer_detected\":true"));

        // Fuera de ámbito: OBI de otro servicio se omite antes
        // de almacenar; su traza ni siquiera se crea.
        let body = payload(
            &[span_json(
                TRACE_B,
                "00000000000000b1",
                None,
                "GET /other",
                0,
                100,
                &source_extra("obi"),
            )],
            "svc-other",
        );
        let report = store.ingest_json(body.as_bytes()).unwrap();
        assert_eq!(report.accepted, 0);
        assert_eq!(report.obi_out_of_scope, 1);
        assert!(store.explain(TRACE_B, None).is_none());
        let status = store.obi_status_json();
        assert!(status.contains("\"omitted_out_of_scope_spans\":1"), "{status}");

        // Mezcla en una traza conservada: lo omitido queda
        // declarado por traza sin marcar parcialidad.
        let sdk = span_json(
            TRACE_A,
            "00000000000000a2",
            None,
            "sdk-child",
            10,
            20,
            &source_extra("sdk"),
        );
        store.ingest_json(payload(&[sdk], "svc-obi").as_bytes()).unwrap();
        let late_other = span_json(
            TRACE_A,
            "00000000000000a3",
            None,
            "other",
            30,
            40,
            &source_extra("obi"),
        );
        let report = store
            .ingest_json(payload(&[late_other], "svc-other").as_bytes())
            .unwrap();
        assert_eq!(report.obi_out_of_scope, 1);
        let explanation = store.explain(TRACE_A, None).unwrap();
        assert_eq!(explanation.obi_out_of_scope_omitted, 1);
        assert_eq!(explanation.sdk_count, 1);
    }

    #[test]
    fn obi_without_declaration_is_omitted_and_sdk_untouched() {
        // Sin --obi-service nada OBI está permitido, pero las
        // cargas heredadas sin marcador siguen entrando.
        let mut store = TraceStore::new();
        let body = payload(
            &[span_json(
                TRACE_A,
                "00000000000000a1",
                None,
                "obi-sin-declarar",
                0,
                10,
                &source_extra("obi"),
            )],
            "svc-obi",
        );
        let report = store.ingest_json(body.as_bytes()).unwrap();
        assert_eq!(report.accepted, 0);
        assert_eq!(report.obi_out_of_scope, 1);
        assert!(store.explain(TRACE_A, None).is_none());
        assert!(store
            .obi_status_json()
            .contains("\"state\":\"not_configured\""));

        let legacy = payload(
            &[span_json(TRACE_A, "00000000000000a1", None, "legacy", 0, 10, "")],
            "svc-obi",
        );
        let report = store.ingest_json(legacy.as_bytes()).unwrap();
        assert_eq!(report.accepted, 1);
        let explanation = store.explain(TRACE_A, None).unwrap();
        assert_eq!(explanation.unknown_count, 1);
        assert_eq!(explanation.dropped.attributes, 0);
    }

    #[test]
    fn obi_sdk_overlap_reconciled_without_double_counting() {
        // OBI [0,100] y SDK [10,60] sin relación padre/hijo: la
        // unión medida es 100, la suma ingenua 150 y el
        // solapamiento OBI∩SDK 50, declarado una sola vez.
        let mut store = obi_store();
        let obi = span_json(
            TRACE_A,
            "00000000000000a1",
            None,
            "obi-server",
            0,
            100,
            &source_extra("obi"),
        );
        let sdk = span_json(
            TRACE_A,
            "00000000000000a2",
            None,
            "sdk-internal",
            10,
            60,
            &source_extra("sdk"),
        );
        let body_a = payload(&[obi], "svc-obi");
        let body_b = payload(&[sdk], "svc-obi");
        store.ingest_json(body_a.as_bytes()).unwrap();
        store.ingest_json(body_b.as_bytes()).unwrap();
        let explanation = store.explain(TRACE_A, None).unwrap();
        assert_eq!(explanation.envelope_ns, 100);
        assert_eq!(explanation.measured_union_ns, 100);
        assert_eq!(explanation.sum_span_durations_ns, 150);
        assert_eq!(explanation.cross_provenance_overlap_ns, 50);
        assert_eq!(explanation.obi_count, 1);
        assert_eq!(explanation.sdk_count, 1);
        // El solapamiento entre procedencias también aparece en
        // el solapamiento general entre tramos no emparentados.
        assert_eq!(explanation.overlap_total_ns, 50);
        let json = explanation.to_json();
        assert!(
            json.contains("\"cross_provenance_overlap_ns\":50"),
            "json={json}"
        );
        assert!(json.contains("\"measured_union_ns\":100"), "json={json}");
    }

    /// Reloj falso compartido (BEG-073): el test avanza el
    /// instante sin esperas, envejeciendo la última muestra.
    fn fake_clock(start_ms: u64) -> (Arc<AtomicU64>, StoreClock) {
        let now = Arc::new(AtomicU64::new(start_ms));
        let shared = Arc::clone(&now);
        (now, Arc::new(move || shared.load(Ordering::Relaxed)))
    }

    #[test]
    fn stale_sample_availability_unknown_but_operation_consultable() {
        // BEG-073 (productor desconectado): tras entregar una
        // muestra en ámbito, al vencer la ventana el estado deja
        // de declarar presencia, la explicación conserva lo
        // ingerido y declara la ausencia; una entrega omitida
        // de otro servicio no refresca la última muestra.
        let (now, clock) = fake_clock(1_000_000);
        let mut store = TraceStore::new_with_obi_and_clock(
            ObiConfig::new(Some("svc-obi".to_string()), Some("stub".to_string())).unwrap(),
            clock,
        );
        let obi = span_json(
            TRACE_A,
            "00000000000000a1",
            None,
            "obi-server",
            0,
            100,
            &source_extra("obi"),
        );
        store
            .ingest_json(payload(&[obi], "svc-obi").as_bytes())
            .unwrap();
        let status = store.obi_status_json();
        assert!(status.contains("\"producer_detected\":true"), "{status}");
        assert!(
            status.contains("\"availability\":\"recently_observed\""),
            "{status}"
        );
        assert!(
            status.contains("\"last_sample_at_unix_ms\":1000000"),
            "{status}"
        );

        // El productor deja de entregar: vence la ventana.
        now.store(
            1_000_000 + crate::obi::PRODUCER_FRESHNESS_WINDOW_MS + 5_000,
            Ordering::Relaxed,
        );
        // Un intento de otro servicio (omitido) no refresca.
        let other = span_json(
            TRACE_B,
            "00000000000000b1",
            None,
            "other",
            0,
            10,
            &source_extra("obi"),
        );
        let report = store
            .ingest_json(payload(&[other], "svc-other").as_bytes())
            .unwrap();
        assert_eq!(report.obi_out_of_scope, 1);

        let status = store.obi_status_json();
        assert!(
            status.contains("\"state\":\"producer_historical_availability_unknown\""),
            "{status}"
        );
        assert!(status.contains("\"producer_detected\":false"), "{status}");
        assert!(status.contains("\"producer_ever_detected\":true"), "{status}");
        assert!(status.contains("\"origin_verified\":true"), "{status}");
        assert!(
            status.contains("\"availability\":\"unknown_stale_sample\""),
            "{status}"
        );
        assert!(
            status.contains("\"last_sample_at_unix_ms\":1000000"),
            "{status}"
        );
        assert!(
            status.contains(&format!(
                "\"last_sample_age_ms\":{}",
                crate::obi::PRODUCER_FRESHNESS_WINDOW_MS + 5_000
            )),
            "{status}"
        );

        // La operación ya ingerida sigue consultable, con la
        // ausencia explícita en cobertura y en los motivos.
        let explanation = store.explain(TRACE_A, None).unwrap();
        assert_eq!(explanation.measured_union_ns, 100);
        assert_eq!(explanation.obi_count, 1);
        assert_eq!(explanation.obi_availability, "unknown_stale_sample");
        assert!(explanation.obi_origin_verified);
        assert_eq!(explanation.obi_last_sample_at_unix_ms, Some(1_000_000));
        assert!(explanation
            .partial_reasons
            .contains(&"obi_producer_availability_unknown"), "{:?}", explanation.partial_reasons);
        let json = explanation.to_json();
        assert!(
            json.contains("\"obi_coverage\":{\"target_service\":\"svc-obi\",\"producer_source\":\"observed\",\"availability\":\"unknown_stale_sample\""),
            "json={json}"
        );
        assert!(json.contains("\"freshness_clock\":\"monotonic\""), "json={json}");
        // El listado coincide (vocabulario BEG-064 compartido).
        let list = store.render_list_json(&|_, _| None);
        assert!(
            list.contains("obi_producer_availability_unknown"),
            "list={list}"
        );
        assert!(
            list.contains("\"availability\":\"unknown_stale_sample\""),
            "list={list}"
        );
    }

    #[test]
    fn target_trace_without_any_sample_declares_unknown_availability() {
        // BEG-073: servicio objetivo con solo SDK y ninguna
        // muestra OBI nunca: disponibilidad desconocida
        // explícita, operación consultable, sin origen fingido.
        let (_now, clock) = fake_clock(2_000_000);
        let mut store = TraceStore::new_with_obi_and_clock(
            ObiConfig::new(Some("svc-obi".to_string()), None).unwrap(),
            clock,
        );
        let sdk = span_json(
            TRACE_A,
            "00000000000000a1",
            None,
            "sdk-only",
            0,
            40,
            &source_extra("sdk"),
        );
        store
            .ingest_json(payload(&[sdk], "svc-obi").as_bytes())
            .unwrap();
        let explanation = store.explain(TRACE_A, None).unwrap();
        assert_eq!(explanation.measured_union_ns, 40);
        assert_eq!(explanation.sdk_count, 1);
        assert_eq!(explanation.obi_availability, "unknown_no_sample");
        assert!(!explanation.obi_origin_verified);
        assert_eq!(explanation.obi_last_sample_at_unix_ms, None);
        // BEG-100: servicio sin etiqueta y sin muestra →
        // base indeterminada, nunca observada fingida.
        assert_eq!(explanation.obi_producer_source, "indeterminate");
        assert_eq!(explanation.obi_last_sample_at_monotonic_ms, None);
        assert!(explanation
            .partial_reasons
            .contains(&"obi_producer_availability_unknown"), "{:?}", explanation.partial_reasons);
    }

    #[test]
    fn civil_clock_jumps_do_not_change_mono_freshness() {
        // BEG-100 (AC1/AC3, con productor autorizado): mismo
        // flujo y misma muestra; mover solo la hora civil
        // (atrás y adelante) no altera edad ni vigencia, y
        // vencer la ventana monotónica caduca aunque la
        // hora civil parezca reciente.
        let (civil, civil_clock) = fake_clock(1_700_000_000_000);
        let (mono, mono_clock) = fake_clock(1_000_000);
        let mut store = TraceStore::new_with_obi_and_clocks(
            ObiConfig::new(Some("svc-obi".to_string()), Some("stub".to_string())).unwrap(),
            civil_clock,
            mono_clock,
        );
        let obi = span_json(
            TRACE_A,
            "00000000000000a1",
            None,
            "obi-server",
            0,
            100,
            &source_extra("obi"),
        );
        store
            .ingest_json(payload(&[obi], "svc-obi").as_bytes())
            .unwrap();
        let status = store.obi_status_json();
        assert!(status.contains("\"producer_detected\":true"), "{status}");
        assert!(status.contains("\"producer_source\":\"observed\""), "{status}");
        assert!(
            status.contains("\"last_sample_at_unix_ms\":1700000000000"),
            "{status}"
        );
        assert!(
            status.contains("\"last_sample_at_monotonic_ms\":1000000"),
            "{status}"
        );
        assert!(status.contains("\"last_sample_age_ms\":0"), "{status}");

        // Salto civil atrás de 2 h: la edad monotónica manda
        // (5000 ms tras avanzar solo el monotónico).
        civil.store(1_700_000_000_000 - 7_200_000, Ordering::Relaxed);
        mono.store(1_005_000, Ordering::Relaxed);
        let status = store.obi_status_json();
        assert!(status.contains("\"producer_detected\":true"), "{status}");
        assert!(status.contains("\"last_sample_age_ms\":5000"), "{status}");

        // Vence la ventana monotónica con la civil «atrás»:
        // la muestra antigua no parece vigente (era el
        // defecto: edad saturada a 0 y recently_observed).
        mono.store(
            1_000_000 + crate::obi::PRODUCER_FRESHNESS_WINDOW_MS + 5_000,
            Ordering::Relaxed,
        );
        let status = store.obi_status_json();
        assert!(
            status.contains("\"state\":\"producer_historical_availability_unknown\""),
            "{status}"
        );
        assert!(status.contains("\"producer_detected\":false"), "{status}");
        assert!(
            status.contains("\"availability\":\"unknown_stale_sample\""),
            "{status}"
        );
        assert!(status.contains("\"producer_source\":\"observed\""), "{status}");
        assert!(
            status.contains(&format!(
                "\"last_sample_age_ms\":{}",
                crate::obi::PRODUCER_FRESHNESS_WINDOW_MS + 5_000
            )),
            "{status}"
        );
        let explanation = store.explain(TRACE_A, None).unwrap();
        assert_eq!(explanation.obi_availability, "unknown_stale_sample");
        assert_eq!(explanation.obi_producer_source, "observed");
        assert_eq!(explanation.obi_last_sample_at_monotonic_ms, Some(1_000_000));
        assert_eq!(
            explanation.obi_last_sample_age_ms,
            Some(crate::obi::PRODUCER_FRESHNESS_WINDOW_MS + 5_000)
        );
        assert!(explanation
            .partial_reasons
            .contains(&"obi_producer_availability_unknown"), "{:?}", explanation.partial_reasons);
        let json = explanation.to_json();
        assert!(json.contains("\"freshness_clock\":\"monotonic\""), "{json}");
        assert!(json.contains("\"civil_time_role\":\"context_only\""), "{json}");

        // Salto civil adelante de 1 h y nueva entrega: lo
        // reciente no caduca por el salto; la edad vuelve a 0
        // solo por la nueva llegada monotónica.
        civil.store(1_700_000_000_000 + 3_600_000, Ordering::Relaxed);
        let obi2 = span_json(
            TRACE_B,
            "00000000000000b1",
            None,
            "obi-2",
            0,
            10,
            &source_extra("obi"),
        );
        store
            .ingest_json(payload(&[obi2], "svc-obi").as_bytes())
            .unwrap();
        let status = store.obi_status_json();
        assert!(status.contains("\"producer_detected\":true"), "{status}");
        assert!(status.contains("\"last_sample_age_ms\":0"), "{status}");
        assert!(
            status.contains(&format!(
                "\"last_sample_at_unix_ms\":{}",
                1_700_000_000_000u64 + 3_600_000
            )),
            "{status}"
        );
    }

    #[test]
    fn same_flow_without_authorized_producer_degrades_visibly() {
        // BEG-100 (AC2/AC3, sin productor autorizado): el
        // mismo flujo degrada conservando la degradación
        // visible; lo declarado jamás se presenta observado.
        let (_now, clock) = fake_clock(2_000_000);
        let mut declared_only = TraceStore::new_with_obi_and_clock(
            ObiConfig::new(Some("svc-obi".to_string()), Some("stub".to_string())).unwrap(),
            clock,
        );
        let sdk = span_json(
            TRACE_A,
            "00000000000000a1",
            None,
            "sdk-only",
            0,
            40,
            &source_extra("sdk"),
        );
        declared_only
            .ingest_json(payload(&[sdk], "svc-obi").as_bytes())
            .unwrap();
        let status = declared_only.obi_status_json();
        assert!(status.contains("\"producer_source\":\"declared\""), "{status}");
        assert!(status.contains("\"producer_observed\":false"), "{status}");
        assert!(status.contains("\"producer_detected\":false"), "{status}");
        assert!(status.contains("\"origin_verified\":false"), "{status}");
        assert!(
            status.contains("\"availability\":\"unknown_no_sample\""),
            "{status}"
        );
        let explanation = declared_only.explain(TRACE_A, None).unwrap();
        assert_eq!(explanation.obi_producer_source, "declared");
        assert!(!explanation.obi_origin_verified);
        assert!(explanation
            .partial_reasons
            .contains(&"obi_producer_availability_unknown"), "{:?}", explanation.partial_reasons);

        // Sin declaración alguna: la medición OBI se omite y
        // la base es indeterminada, sin fingir observación.
        let (_now2, clock2) = fake_clock(2_000_000);
        let mut bare = TraceStore::new_with_obi_and_clock(ObiConfig::default(), clock2);
        let obi = span_json(
            TRACE_A,
            "00000000000000a1",
            None,
            "obi-server",
            0,
            100,
            &source_extra("obi"),
        );
        let report = bare
            .ingest_json(payload(&[obi], "svc-obi").as_bytes())
            .unwrap();
        assert_eq!(report.obi_out_of_scope, 1);
        assert_eq!(report.obi_accepted, 0);
        let status = bare.obi_status_json();
        assert!(status.contains("\"state\":\"not_configured\""), "{status}");
        assert!(
            status.contains("\"producer_source\":\"indeterminate\""),
            "{status}"
        );
        assert!(status.contains("\"producer_observed\":false"), "{status}");
        assert!(status.contains("\"producer_detected\":false"), "{status}");
    }

    #[test]
    fn second_service_never_mixed_into_target_reconciliation() {
        // BEG-073: el SDK de un segundo servicio solapado con el
        // OBI del objetivo no aporta al solapamiento cruzado; el
        // SDK del mismo servicio sí conserva la deduplicación.
        let mut store = obi_store();
        let obi = span_json(
            TRACE_A,
            "00000000000000a1",
            None,
            "obi-a",
            0,
            100,
            &source_extra("obi"),
        );
        store
            .ingest_json(payload(&[obi], "svc-obi").as_bytes())
            .unwrap();
        let sdk_other = span_json(
            TRACE_A,
            "00000000000000a2",
            None,
            "sdk-other",
            10,
            60,
            &source_extra("sdk"),
        );
        store
            .ingest_json(payload(&[sdk_other], "svc-other").as_bytes())
            .unwrap();
        let explanation = store.explain(TRACE_A, None).unwrap();
        assert_eq!(explanation.cross_provenance_overlap_ns, 0);
        assert_eq!(explanation.obi_count, 1);
        assert_eq!(explanation.sdk_count, 1);
        assert_eq!(explanation.other_service_span_count, 1);
        assert!(explanation.mixed_services);
        assert_eq!(explanation.services.len(), 2);
        assert_eq!(explanation.services[0].service.as_deref(), Some("svc-obi"));
        assert_eq!(explanation.services[0].obi, 1);
        assert_eq!(explanation.services[0].sdk, 0);
        assert_eq!(explanation.services[1].service.as_deref(), Some("svc-other"));
        assert_eq!(explanation.services[1].sdk, 1);
        let json = explanation.to_json();
        assert!(
            json.contains("\"services\":[{\"service\":\"svc-obi\",\"obi\":1,\"sdk\":0,\"unknown\":0},{\"service\":\"svc-other\",\"obi\":0,\"sdk\":1,\"unknown\":0}]"),
            "json={json}"
        );
        assert!(json.contains("\"other_service_span_count\":1"), "json={json}");
        assert!(json.contains("\"mixed_services\":true"), "json={json}");

        // Mismo servicio: la deduplicación OBI∩SDK se conserva
        // (unión 100, cruce 50) sin contar dos veces.
        let sdk_same = span_json(
            TRACE_A,
            "00000000000000a3",
            None,
            "sdk-same",
            10,
            60,
            &source_extra("sdk"),
        );
        store
            .ingest_json(payload(&[sdk_same], "svc-obi").as_bytes())
            .unwrap();
        let explanation = store.explain(TRACE_A, None).unwrap();
        assert_eq!(explanation.cross_provenance_overlap_ns, 50);
        assert_eq!(explanation.measured_union_ns, 100);
        assert_eq!(explanation.sum_span_durations_ns, 200);
        assert_eq!(explanation.services[0].sdk, 1);
        assert_eq!(explanation.other_service_span_count, 1);
    }

    #[test]
    fn invalid_source_value_is_unknown_and_counted() {
        let mut store = obi_store();
        let body = payload(
            &[span_json(
                TRACE_A,
                "00000000000000a1",
                None,
                "raro",
                0,
                10,
                &source_extra("ebpf-obi"),
            )],
            "svc-obi",
        );
        let report = store.ingest_json(body.as_bytes()).unwrap();
        assert_eq!(report.accepted, 1);
        assert_eq!(report.obi_accepted, 0);
        assert_eq!(report.dropped.attributes, 1);
        let explanation = store.explain(TRACE_A, None).unwrap();
        assert_eq!(explanation.unknown_count, 1);
        assert!(!explanation.to_json().contains("ebpf-obi"));
    }

    // --- BEG-064: coste del listado con trazas largas ---

    /// Traza de `n` tramos en total: raíz `0..n*10+10` y `n-1`
    /// hijos disjuntos `k*10..k*10+5` (huecos entre hermanos; el
    /// coste cuadrático de pares no depende de que haya solape
    /// efectivo). `n` nunca pasa la cota por traza de 4096.
    fn beg064_store(n: usize) -> TraceStore {
        let root = "00000000000000a0";
        let end = n as u64 * 10 + 10;
        let mut spans = vec![span_json(TRACE_A, root, None, "root", 0, end, "")];
        for k in 1..n {
            // Desplazados para no colisionar con la raíz `...a0`.
            let id = format!("{:016x}", 0x1000 + k);
            spans.push(span_json(
                TRACE_A,
                &id,
                Some(root),
                "child",
                k as u64 * 10,
                k as u64 * 10 + 5,
                "",
            ));
        }
        let mut store = TraceStore::new();
        store.ingest_json(payload(&spans, "svc").as_bytes()).unwrap();
        store
    }

    /// Bytes de texto retenidos en el almacén (ids, nombres y
    /// enlaces de los tramos conservados): estimación declarada
    /// de la memoria retenida, sin contar la sobrecarga de cada
    /// `String`/`Vec` (constante por tramo en ambas versiones).
    fn beg064_retained_text_bytes(store: &TraceStore) -> usize {
        store
            .traces
            .values()
            .flat_map(|t| t.spans.iter())
            .map(|s| {
                s.trace_id.len()
                    + s.span_id.len()
                    + s.parent_span_id.as_deref().map_or(0, str::len)
                    + s.name.len()
                    + s.service.as_deref().map_or(0, str::len)
                    + s.scope_name.as_deref().map_or(0, str::len)
                    + s.kind.len()
                    + s.links
                        .iter()
                        .map(|l| l.trace_id.len() + l.span_id.len())
                        .sum::<usize>()
            })
            .sum()
    }

    fn beg064_percentiles(mut samples_us: Vec<u128>) -> (u128, u128) {
        samples_us.sort();
        let at = |pct: usize| -> u128 {
            let idx = (samples_us.len() * pct / 100).min(samples_us.len() - 1);
            samples_us[idx]
        };
        (at(50), at(95))
    }

    /// Sonda BEG-064 (DoD): para 16, 256 y 4096 tramos mide el
    /// listado (p50/p95 en microsegundos, este equipo), cuenta
    /// llamadas al explicador completo y pares examinados durante
    /// el listado, y registra bytes del detalle completo (lo que
    /// el listado construía por elemento) y texto retenido.
    /// Imprime con `eprintln!`: se lee con `--nocapture`; el
    /// informe queda en `lab/064-costes-listado/informe.md`.
    #[test]
    fn beg064_sonda_coste_listado() {
        for n in [16usize, 256, 4096] {
            let store = beg064_store(n);
            let retained = beg064_retained_text_bytes(&store);
            // Calentamiento y control: bytes del detalle completo.
            let detail_bytes = store.explain(TRACE_A, None).unwrap().to_json().len();
            let explain0 = store.explain_call_count();
            let pairs0 = store.pair_examination_count();
            let list = store.render_list_json(&|_, _| None);
            let explain_delta = store.explain_call_count() - explain0;
            let pairs_delta = store.pair_examination_count() - pairs0;
            let mut samples_us: Vec<u128> = Vec::new();
            for _ in 0..7 {
                let started = std::time::Instant::now();
                let _ = store.render_list_json(&|_, _| None);
                samples_us.push(started.elapsed().as_micros());
            }
            let (p50, p95) = beg064_percentiles(samples_us);
            eprintln!(
                "BEG064 sonda n={n} p50_us={p50} p95_us={p95} explain_calls_list={explain_delta} pairs_list={pairs_delta} detail_bytes={detail_bytes} list_bytes={} retained_text_bytes={retained} counters_now_explain={} counters_now_pairs={}",
                list.len(),
                store.explain_call_count(),
                store.pair_examination_count()
            );
            assert_eq!(
                store.explain_call_count() - explain0,
                explain_delta * 8,
                "cada listado repetido debe contar igual (n={n})"
            );
        }
    }

    /// AC#1 (BEG-064): el listado ordinario no construye la
    /// explicación completa ni examina pares de tramos, ni con
    /// una traza de 4096 tramos.
    #[test]
    fn beg064_listado_sin_explicador_ni_pares() {
        let store = beg064_store(4096);
        let explain0 = store.explain_call_count();
        let pairs0 = store.pair_examination_count();
        let list = store.render_list_json(&|_, _| None);
        assert_eq!(
            store.explain_call_count() - explain0,
            0,
            "el listado no debe llamar al explicador completo"
        );
        assert_eq!(
            store.pair_examination_count() - pairs0,
            0,
            "el listado no debe examinar pares de tramos"
        );
        assert!(list.contains("\"span_count\":4096"), "list={list}");
        assert!(
            list.contains("\"envelope_ns\":40970"),
            "list={list}"
        );
        assert!(list.contains("\"partial\":false"), "list={list}");
    }

    /// AC#2 (BEG-064): el detalle desde la instantánea acotada
    /// es idéntico al directo sobre los mismos datos, y la
    /// instantánea queda aislada de ingestas posteriores.
    #[test]
    fn beg064_detalle_desde_instantanea_identico_y_aislada() {
        let mut store = beg064_store(16);
        // Un enlace explícito colgante y un duplicado para
        // ejercitar también esas rutas en la copia.
        let link_extra = ",\"links\":[{\"traceId\":\"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\",\"spanId\":\"00000000000000b1\"}]";
        let body = payload(
            &[span_json(TRACE_A, "00000000000000a9", Some("00000000000000a0"), "linked", 200, 210, link_extra)],
            "svc",
        );
        store.ingest_json(body.as_bytes()).unwrap();
        let body_dup = payload(
            &[span_json(TRACE_A, "00000000000000a9", Some("00000000000000a0"), "linked", 200, 210, link_extra)],
            "svc",
        );
        store.ingest_json(body_dup.as_bytes()).unwrap();

        let direct = store.explain(TRACE_A, None).unwrap().to_json();
        let snapshot = store.snapshot(TRACE_A).unwrap();
        assert!(
            snapshot.spans.len() <= MAX_SPANS_PER_TRACE,
            "la instantánea respeta la cota por traza"
        );
        let from_snapshot = explain_snapshot(&snapshot, None).to_json();
        assert_eq!(from_snapshot, direct, "instantánea y directo deben coincidir");

        // Ingesta posterior: la instantánea no se mueve; el
        // almacén sí (span_count distinto en el detalle fresco).
        let body_more = payload(
            &[span_json(TRACE_A, "00000000000000a8", Some("00000000000000a0"), "later", 300, 310, "")],
            "svc",
        );
        store.ingest_json(body_more.as_bytes()).unwrap();
        assert_eq!(explain_snapshot(&snapshot, None).to_json(), direct);
        let fresh = store.explain(TRACE_A, None).unwrap();
        assert_eq!(fresh.span_count, snapshot.spans.len() + 1);
    }

    /// AC#3 (BEG-064): los huecos se distinguen — padre válido
    /// ausente, referencia de padre inválida y traza truncada por
    /// cota tienen motivos distintos, y la referencia inválida
    /// no cuenta como raíz ni expone su valor en crudo.
    #[test]
    fn beg064_padre_invalido_distinto_de_ausente_y_de_truncada() {
        let mut store = TraceStore::new();
        // Padre válido pero ausente.
        let body_absent = payload(
            &[span_json(TRACE_A, "00000000000000a1", Some("0000000000000bad"), "huerfano", 0, 10, "")],
            "svc",
        );
        store.ingest_json(body_absent.as_bytes()).unwrap();
        // Referencias inválidas: todo ceros, texto no hexadecimal
        // y valor no cadena. Tres trazas distintas.
        let trace_zero = "11111111111111111111111111111111";
        let trace_text = "22222222222222222222222222222222";
        let trace_num = "33333333333333333333333333333333";
        let body_zero = payload(
            &[span_json(trace_zero, "00000000000000a1", Some("0000000000000000"), "cero", 0, 10, "")],
            "svc",
        );
        store.ingest_json(body_zero.as_bytes()).unwrap();
        let body_text = payload(
            &[span_json(trace_text, "00000000000000a1", Some("no-es-hex!!"), "texto", 0, 10, "")],
            "svc",
        );
        store.ingest_json(body_text.as_bytes()).unwrap();
        let raw_num = format!(
            "{{\"traceId\":\"{trace_num}\",\"spanId\":\"00000000000000a1\",\"parentSpanId\":123,\"name\":\"num\",\"kind\":2,\"startTimeUnixNano\":\"0\",\"endTimeUnixNano\":\"10\"}}"
        );
        store
            .ingest_json(payload(&[raw_num], "svc").as_bytes())
            .unwrap();
        // Padre vacío: sin padre, como hasta ahora (raíz limpia).
        let trace_empty = "44444444444444444444444444444444";
        let body_empty = payload(
            &[span_json(trace_empty, "00000000000000a1", Some(""), "vacio", 0, 10, "")],
            "svc",
        );
        store.ingest_json(body_empty.as_bytes()).unwrap();

        let absent = store.explain(TRACE_A, None).unwrap();
        assert!(absent.partial_reasons.contains(&"missing_parent"), "{absent:?}");
        assert!(
            !absent.partial_reasons.contains(&"invalid_parent_reference"),
            "{absent:?}"
        );

        for trace in [trace_zero, trace_text, trace_num] {
            let explanation = store.explain(trace, None).unwrap();
            assert!(
                explanation
                    .partial_reasons
                    .contains(&"invalid_parent_reference"),
                "{trace}: {explanation:?}"
            );
            assert!(
                !explanation.partial_reasons.contains(&"missing_parent"),
                "{trace}: {explanation:?}"
            );
            // Sin ninguna raíz válida: la inválida no se disfraza.
            assert!(
                explanation.partial_reasons.contains(&"root_missing"),
                "{trace}: {explanation:?}"
            );
            assert!(
                !explanation
                    .partial_reasons
                    .contains(&"multiple_roots"),
                "{trace}: {explanation:?}"
            );
            let json = explanation.to_json();
            assert!(json.contains("\"parent_span_id\":null"), "json={json}");
            assert!(!json.contains("no-es-hex"), "json={json}");
        }

        let empty = store.explain(trace_empty, None).unwrap();
        assert!(!empty.is_partial(), "{empty:?}");

        // El listado ligero declara lo mismo, sin explicador.
        let explain0 = store.explain_call_count();
        let list = store.render_list_json(&|_, _| None);
        assert_eq!(store.explain_call_count(), explain0);
        assert!(
            list.contains("\"invalid_parent_reference\""),
            "list={list}"
        );
        assert!(list.contains("\"missing_parent\""), "list={list}");

        // Truncada por cota: motivo propio, distinto de ambos.
        let mut full = beg064_store(4096);
        let overflow = payload(
            &[span_json(TRACE_A, "0000000000000fff", Some("00000000000000a0"), "extra", 50000, 50010, "")],
            "svc",
        );
        let report = full.ingest_json(overflow.as_bytes()).unwrap();
        assert_eq!(report.dropped_spans, 1);
        let explanation = full.explain(TRACE_A, None).unwrap();
        assert_eq!(
            explanation.partial_reasons,
            vec!["spans_overflow_dropped"],
            "{explanation:?}"
        );
    }

    /// El resumen ligero del listado coincide con el resumen del
    /// detalle (mismo formato histórico) en trazas de control:
    /// hueco más largo, padre ausente, enlace colgante y enlace
    /// de dominio resuelto o sin resolver.
    #[test]
    fn beg064_resumen_ligero_iguala_al_del_detalle() {
        let mut store = TraceStore::new();
        // Hueco más largo entre dos raíces (como BEG-029).
        let body_gap = payload(
            &[
                span_json(TRACE_A, "00000000000000a1", None, "uno", 0, 10, ""),
                span_json(TRACE_A, "00000000000000a2", None, "dos", 90, 100, ""),
            ],
            "svc",
        );
        store.ingest_json(body_gap.as_bytes()).unwrap();
        // Padre ausente + enlace colgante en otra traza.
        let link_extra = ",\"links\":[{\"traceId\":\"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\",\"spanId\":\"00000000000000b1\"}]";
        let body_orphan = payload(
            &[span_json(TRACE_B, "00000000000000b2", Some("0000000000000bad"), "huerfano", 0, 10, link_extra)],
            "svc",
        );
        store.ingest_json(body_orphan.as_bytes()).unwrap();
        // Enlace de dominio declarado (BEG-015) en una tercera.
        let trace_c = "cccccccccccccccccccccccccccccccc";
        let domain_extra = ",\"attributes\":[{\"key\":\"begira.instance\",\"value\":{\"stringValue\":\"ext-1\"}},{\"key\":\"begira.operation\",\"value\":{\"stringValue\":\"op-1\"}}]";
        let body_domain = payload(
            &[span_json(trace_c, "00000000000000c1", None, "con-dominio", 0, 10, domain_extra)],
            "svc",
        );
        store.ingest_json(body_domain.as_bytes()).unwrap();

        for (trace, view) in [
            (TRACE_A, None),
            (TRACE_B, None),
            (
                trace_c,
                Some(DomainLinkView {
                    instance: InstanceId::new("ext-1").unwrap(),
                    operation: OperationId::new("op-1").unwrap(),
                    resolved: true,
                    state: Some("pending".to_string()),
                }),
            ),
        ] {
            let summary = store.explain(trace, view.as_ref()).unwrap().summary_json();
            let list = store.render_list_json(&|instance, operation| {
                if instance.as_str() == "ext-1" && operation.as_str() == "op-1" {
                    Some("pending".to_string())
                } else {
                    None
                }
            });
            assert!(list.contains(&summary), "list={list} summary={summary}");
        }
        // Sin resolver: el motivo de dominio aparece en ambos.
        let unresolved = DomainLinkView {
            instance: InstanceId::new("ext-1").unwrap(),
            operation: OperationId::new("op-1").unwrap(),
            resolved: false,
            state: None,
        };
        let summary = store.explain(trace_c, Some(&unresolved)).unwrap().summary_json();
        let list = store.render_list_json(&|_, _| None);
        assert!(list.contains(&summary), "list={list} summary={summary}");
        assert!(
            summary.contains("\"domain_operation_unknown\""),
            "summary={summary}"
        );
    }

    // --- BEG-097: calidad de la traza antes que camino crítico ---

    /// Traza de 4096 tramos de una forma (BEG-097):
    /// `disjuntos` (raíces secuenciales sin solape), `anidados`
    /// (la forma de BEG-064: raíz con hijos disjuntos dentro),
    /// `cadena` (anidamiento profundo: cada tramo contiene al
    /// siguiente y es hijo del anterior), `solapados` (cada
    /// tramo solapa solo con el siguiente) y `todos_solapados`
    /// (4096 raíces en el mismo intervalo: el detalle sin
    /// límite enumeraría 8.388.608 pares).
    fn beg097_store(shape: &str) -> TraceStore {
        if shape == "anidados" {
            return beg064_store(4096);
        }
        let mut spans = Vec::new();
        for k in 0..4096u64 {
            let id = format!("{:016x}", 0x1000 + k);
            let (start, end) = match shape {
                "disjuntos" => (k * 10, k * 10 + 5),
                "solapados" => (k * 5, k * 5 + 10),
                "todos_solapados" => (0, 1000),
                "cadena" => (0, (4096 - k) * 10),
                other => panic!("forma desconocida: {other}"),
            };
            let parent_id = if shape == "cadena" && k > 0 {
                Some(format!("{:016x}", 0x1000 + k - 1))
            } else {
                None
            };
            spans.push(span_json(
                TRACE_A,
                &id,
                parent_id.as_deref(),
                "s",
                start,
                end,
                "",
            ));
        }
        let mut store = TraceStore::new();
        store.ingest_json(payload(&spans, "svc").as_bytes()).unwrap();
        store
    }

    /// AC1 (BEG-097): enlace inválido, padre propio y ciclo de
    /// padres se declaran en el detalle y en el resumen ligero
    /// del listado con el mismo vocabulario (el resumen del
    /// detalle aparece tal cual en el listado), sin confundirse
    /// entre sí ni con un destino válido ausente. Un enlace
    /// válido a un destino presente no marca nada.
    #[test]
    fn beg097_marcas_calidad_en_resumen_y_detalle() {
        let t_link = "11111111111111111111111111111111";
        let t_self = "22222222222222222222222222222222";
        let t_cycle = "33333333333333333333333333333333";
        let t_target = "55555555555555555555555555555555";
        let t_valid = "77777777777777777777777777777777";
        let t_links_bad_type = "88888888888888888888888888888888";
        let mut store = TraceStore::new();
        // Enlace inválido: traceId no hexadecimal y spanId malo,
        // en el mismo tramo raíz por lo demás limpio.
        let bad_links = ",\"links\":[{\"traceId\":\"noeshexlink\",\"spanId\":\"00000000000000b1\"},{\"traceId\":\"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\",\"spanId\":\"xyz\"}]";
        store
            .ingest_json(
                payload(
                    &[span_json(t_link, "00000000000000a0", None, "root", 0, 10, bad_links)],
                    "svc",
                )
                .as_bytes(),
            )
            .unwrap();
        // Padre propio: el tramo es su propio padre.
        store
            .ingest_json(
                payload(
                    &[span_json(
                        t_self,
                        "00000000000000a0",
                        Some("00000000000000a0"),
                        "self",
                        0,
                        10,
                        "",
                    )],
                    "svc",
                )
                .as_bytes(),
            )
            .unwrap();
        // Ciclo de dos padres mutuos.
        store
            .ingest_json(
                payload(
                    &[
                        span_json(t_cycle, "00000000000000a0", Some("00000000000000b0"), "x", 0, 10, ""),
                        span_json(t_cycle, "00000000000000b0", Some("00000000000000a0"), "y", 0, 10, ""),
                    ],
                    "svc",
                )
                .as_bytes(),
            )
            .unwrap();
        // Destino válido presente y enlace válido a él.
        store
            .ingest_json(
                payload(
                    &[span_json(t_target, "00000000000000b1", None, "target", 0, 10, "")],
                    "svc",
                )
                .as_bytes(),
            )
            .unwrap();
        let good_link = ",\"links\":[{\"traceId\":\"55555555555555555555555555555555\",\"spanId\":\"00000000000000b1\"}]";
        store
            .ingest_json(
                payload(
                    &[span_json(t_valid, "00000000000000a0", None, "root", 0, 10, good_link)],
                    "svc",
                )
                .as_bytes(),
            )
            .unwrap();

        // `links` presente pero no-lista: también inválido.
        store
            .ingest_json(
                payload(
                    &[span_json(
                        t_links_bad_type,
                        "00000000000000a0",
                        None,
                        "root",
                        0,
                        10,
                        ",\"links\":\"basura\"",
                    )],
                    "svc",
                )
                .as_bytes(),
            )
            .unwrap();

        let list = store.render_list_json(&|_, _| None);
        let cases: [(&str, &str); 4] = [
            (t_link, "invalid_link_reference"),
            (t_links_bad_type, "invalid_link_reference"),
            (t_self, "self_parent_reference"),
            (t_cycle, "parent_cycle"),
        ];
        for (trace, mark) in cases {
            let detail = store.explain(trace, None).unwrap();
            assert!(detail.is_partial(), "{trace}: {detail:?}");
            assert!(
                detail.partial_reasons.contains(&mark),
                "{trace}: {detail:?}"
            );
            // El mismo resumen en detalle y en listado.
            let summary = detail.summary_json();
            assert!(summary.contains(mark), "summary={summary}");
            assert!(list.contains(&summary), "list={list} summary={summary}");
            assert!(!detail.to_json().contains("noeshexlink"), "{trace}");
            assert!(!list.contains("noeshexlink"), "list={list}");
        }
        // Distinguidos: cada defecto con su marca, no con la de otro.
        let link_detail = store.explain(t_link, None).unwrap();
        assert!(
            !link_detail.partial_reasons.contains(&"link_target_missing"),
            "{link_detail:?}"
        );
        assert_eq!(store.snapshot(t_link).unwrap().invalid_link_count, 2);
        let self_detail = store.explain(t_self, None).unwrap();
        assert!(
            !self_detail.partial_reasons.contains(&"parent_cycle"),
            "{self_detail:?}"
        );
        assert!(
            !self_detail.partial_reasons.contains(&"missing_parent"),
            "{self_detail:?}"
        );
        // El padre propio ya no borra su propio tramo del más largo.
        assert_eq!(
            self_detail.longest.as_ref().unwrap().duration(),
            10,
            "{self_detail:?}"
        );
        let cycle_detail = store.explain(t_cycle, None).unwrap();
        assert!(
            !cycle_detail
                .partial_reasons
                .contains(&"self_parent_reference"),
            "{cycle_detail:?}"
        );
        assert_eq!(
            cycle_detail.longest.as_ref().unwrap().duration(),
            10,
            "{cycle_detail:?}"
        );
        // Control: enlace válido presente, traza limpia.
        let valid_detail = store.explain(t_valid, None).unwrap();
        assert!(!valid_detail.is_partial(), "{valid_detail:?}");
        assert!(
            valid_detail.to_json().contains("\"target_present\":true"),
            "{}",
            valid_detail.to_json()
        );
    }

    /// AC2 (BEG-097): el índice O(1) de ancestros equivale al
    /// paseo protegido histórico en grafos pequeños generados
    /// con ciclos, padres propios, padres ausentes e inválidos.
    #[test]
    fn beg097_indice_ancestros_equivale_al_paseo() {
        let n = 11usize;
        for seed in 1..=40u64 {
            let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15).wrapping_add(1);
            let mut next = move || {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                (state >> 33) as usize
            };
            let mut spans: Vec<SanitizedSpan> = Vec::new();
            for i in 0..n {
                let id = format!("{:016x}", 0x1000 + i);
                let (parent, parent_invalid) = match next() % (n + 3) {
                    0 => (None, false),
                    1 => (None, true),
                    2 => (Some("0000000000000fff".to_string()), false),
                    choice => (
                        Some(format!("{:016x}", 0x1000 + (choice - 3) % n)),
                        false,
                    ),
                };
                spans.push(SanitizedSpan {
                    trace_id: TRACE_A.to_string(),
                    span_id: id,
                    parent_span_id: parent,
                    parent_invalid,
                    name: "s".to_string(),
                    service: None,
                    scope_name: None,
                    kind: "internal".to_string(),
                    start_ns: (i * 10) as u64,
                    end_ns: (i * 10 + 5) as u64,
                    links: Vec::new(),
                    provenance: Provenance::Unknown,
                });
            }
            let by_id: HashMap<String, usize> = spans
                .iter()
                .enumerate()
                .map(|(idx, s)| (s.span_id.clone(), idx))
                .collect();
            let index = AncestorIndex::build(&spans, &by_id);
            for a in 0..n {
                for b in 0..n {
                    let walked = is_ancestor(&by_id, &spans, &spans[a].span_id, b);
                    assert_eq!(
                        index.is_ancestor(a, b),
                        walked,
                        "seed={seed} a={a} b={b} spans={spans:?}"
                    );
                }
            }
            // Marcas de forma contra fuerza bruta independiente.
            let brute_self = spans
                .iter()
                .any(|s| s.parent_span_id.as_deref() == Some(s.span_id.as_str()));
            assert_eq!(index.self_parent, brute_self, "seed={seed}");
            let mut brute_cycle = false;
            for start in 0..n {
                let mut seen: HashMap<usize, usize> = HashMap::new();
                let mut path: Vec<usize> = Vec::new();
                let mut current = Some(start);
                while let Some(idx) = current {
                    if let Some(&at) = seen.get(&idx) {
                        if path.len() - at >= 2 {
                            brute_cycle = true;
                        }
                        break;
                    }
                    seen.insert(idx, path.len());
                    path.push(idx);
                    current = spans[idx]
                        .parent_span_id
                        .as_ref()
                        .and_then(|p| by_id.get(p).copied());
                }
            }
            assert_eq!(index.has_parent_cycle, brute_cycle, "seed={seed}");
        }
    }

    /// AC2+AC3 (BEG-097): con 4096 tramos disjuntos, anidados y
    /// solapados, dos lectores concurrentes sobre la misma
    /// instantánea obtienen el mismo detalle, con los pares
    /// realmente visitados tras descartar disjuntos (0, 4095 y
    /// 4095 por lector) y el listado sin pares ni explicador.
    /// Con los 4096 solapados entre sí, el detalle se detiene
    /// en el límite declarado en vez de enumerar 8.388.608
    /// pares, y lo declara; y con la cadena anidada profunda
    /// se detiene en el presupuesto de pares candidatos
    /// (`MAX_DETAIL_PAIR_EXAMINATIONS`) con el mismo motivo,
    /// en vez de visitar los 8.386.560 pares de la cadena.
    #[test]
    fn beg097_formas_4096_con_dos_lectores_y_limites() {
        use std::sync::Arc as StdArc;
        // (forma, pares por lector, solapamientos, truncado)
        let shapes: [(&str, u64, usize, bool); 5] = [
            ("disjuntos", 0, 0, false),
            ("anidados", 4095, 0, false),
            ("solapados", 4095, 4095, false),
            ("todos_solapados", 0, MAX_DETAIL_OVERLAPS, true),
            ("cadena", MAX_DETAIL_PAIR_EXAMINATIONS, 0, true),
        ];
        for (shape, pairs_per_reader, expected_overlaps, truncated) in shapes {
            let store = beg097_store(shape);
            // Listado: cero explicaciones y cero pares (BEG-064).
            let explain0 = store.explain_call_count();
            let pairs0 = store.pair_examination_count();
            let list = store.render_list_json(&|_, _| None);
            assert_eq!(store.explain_call_count(), explain0, "{shape}");
            assert_eq!(store.pair_examination_count(), pairs0, "{shape}");
            assert!(list.contains("\"span_count\":4096"), "{shape}: {list}");
            // Referencia directa y dos lectores concurrentes.
            let direct = store.explain(TRACE_A, None).unwrap();
            let direct_json = direct.to_json();
            assert_eq!(direct.span_count, 4096, "{shape}");
            assert_eq!(direct.overlaps.len(), expected_overlaps, "{shape}");
            assert_eq!(
                direct.partial_reasons.contains(&"detail_overlaps_truncated"),
                truncated,
                "{shape}: {:?}",
                direct.partial_reasons
            );
            if shape == "todos_solapados" {
                assert!(
                    direct_json.len() < 2_000_000,
                    "{shape}: detalle de {} bytes",
                    direct_json.len()
                );
            }
            let snap = StdArc::new(store.snapshot(TRACE_A).unwrap());
            let pairs_before = store.pair_examination_count();
            let mut handles = Vec::new();
            for _ in 0..2 {
                let reader = StdArc::clone(&snap);
                handles.push(std::thread::spawn(move || {
                    explain_snapshot(&reader, None).to_json()
                }));
            }
            for handle in handles {
                assert_eq!(handle.join().unwrap(), direct_json, "{shape}");
            }
            let visited = store.pair_examination_count() - pairs_before;
            if truncated {
                // Por limitación de solapamientos listados o por
                // presupuesto de pares candidatos: nunca más
                // allá de los límites declarados por lector.
                assert!(
                    visited > 0
                        && visited
                            <= 2 * (MAX_DETAIL_PAIR_EXAMINATIONS.max(MAX_DETAIL_OVERLAPS as u64 + 1)),
                    "{shape}: pares visitados={visited}"
                );
            } else {
                assert_eq!(visited, 2 * pairs_per_reader, "{shape}");
            }
        }
    }

    /// DoD (BEG-097, contraste BEG-064): por forma de 4096,
    /// p50/p95 del listado y del detalle por separado (este
    /// equipo, build de pruebas; el detalle cronometrado incluye
    /// su JSON como al abrirlo por socket, sin el transporte),
    /// con los pares realmente visitados en cada camino. La
    /// forma `anidados` es la misma de la sonda BEG-064: su
    /// p95 de listado es el contraste directo, y sus pares de
    /// detalle pasan de 8.386.560 a 4095 por lector.
    /// Se lee con `--nocapture`.
    #[test]
    fn beg097_sonda_p95_listado_y_detalle() {
        for shape in ["disjuntos", "anidados", "solapados", "todos_solapados"] {
            let store = beg097_store(shape);
            // Calentamiento (fuera de las muestras).
            let _ = store.render_list_json(&|_, _| None);
            let detail_bytes = store.explain(TRACE_A, None).unwrap().to_json().len();
            let explain0 = store.explain_call_count();
            let pairs0 = store.pair_examination_count();
            let mut list_us: Vec<u128> = Vec::new();
            for _ in 0..7 {
                let started = std::time::Instant::now();
                let _ = store.render_list_json(&|_, _| None);
                list_us.push(started.elapsed().as_micros());
            }
            let explain_list = store.explain_call_count() - explain0;
            let pairs_list = store.pair_examination_count() - pairs0;
            let pairs_before_detail = store.pair_examination_count();
            let mut detail_us: Vec<u128> = Vec::new();
            for _ in 0..5 {
                let started = std::time::Instant::now();
                let _ = store.explain(TRACE_A, None).unwrap().to_json();
                detail_us.push(started.elapsed().as_micros());
            }
            let pairs_detail_total = store.pair_examination_count() - pairs_before_detail;
            let pairs_detail = pairs_detail_total / 5;
            let (list_p50, list_p95) = beg064_percentiles(list_us);
            let (detail_p50, detail_p95) = beg064_percentiles(detail_us);
            eprintln!(
                "BEG097 sonda forma={shape} n=4096 list_p50_us={list_p50} list_p95_us={list_p95} detail_p50_us={detail_p50} detail_p95_us={detail_p95} pairs_list={pairs_list} pairs_detail={pairs_detail} explain_calls_list={explain_list} detail_bytes={detail_bytes}"
            );
            assert_eq!(explain_list, 0, "{shape}");
            assert_eq!(pairs_list, 0, "{shape}");
        }
    }

    /// DoD con lectura concurrente (BEG-064): listar mientras
    /// otro hilo ingiere no bloquea al escritor más allá de la
    /// instantánea y nunca invoca el explicador completo.
    #[test]
    fn beg064_listado_concurrente_con_ingesta() {
        use std::sync::{Arc, Mutex};
        let store = Arc::new(Mutex::new(beg064_store(256)));
        let writer = Arc::clone(&store);
        let handle = std::thread::spawn(move || {
            for i in 0..50u32 {
                let trace = format!("{:032x}", 0xeee0u32 + i);
                let body = payload(
                    &[span_json(&trace, "00000000000000a0", None, "root", 0, 10, "")],
                    "svc",
                );
                writer.lock().unwrap().ingest_json(body.as_bytes()).unwrap();
            }
        });
        for _ in 0..20 {
            let guard = store.lock().unwrap();
            let explain0 = guard.explain_call_count();
            let pairs0 = guard.pair_examination_count();
            let list = guard.render_list_json(&|_, _| None);
            assert_eq!(guard.explain_call_count(), explain0);
            assert_eq!(guard.pair_examination_count(), pairs0);
            assert!(list.contains("\"trace_count\":"), "list={list}");
        }
        handle.join().unwrap();
    }
}
