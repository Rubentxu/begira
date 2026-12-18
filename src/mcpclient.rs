//! BEG-021 — Cliente MCP de solo lectura frente a un servidor
//! **externo** elegido explícitamente por la persona.
//!
//! «Un servicio autorizado puede aportar el motivo de un rechazo que
//! no aparece en pantalla»: el servidor externo (proceso separado,
//! lanzado con el comando que la persona declara) sirve por stdio un
//! **recurso** MCP (`resources/read`). Begira lo lee, lo filtra y lo
//! asocia a la operación de dominio únicamente si la instancia, la
//! identidad del objeto y la operación de la respuesta coinciden con
//! lo seleccionado; el resultado asociado entra en la sesión como un
//! hecho de dominio más (misma ingesta `/domain/facts` de BEG-015,
//! `Source::Domain` en la ventana) conservando su procedencia
//! completa en la salida del cliente. Nunca entra como herramienta
//! propia ni se publica catálogo alguno de forma transitiva: este
//! cliente jamás envía `tools/list`, `tools/call` ni `resources/list`
//! (solo `initialize`, `notifications/initialized` y
//! `resources/read` del recurso seleccionado).
//!
//! Guardas, en el orden en que se aplican:
//! 1. **Selección explícita y no ambigua**: la persona declara los
//!    servidores autorizados (id + comando + identidad esperada) y
//!    selecciona uno por id. Si dos declaraciones reclaman el mismo
//!    id, el servidor es ambiguo y no se conecta ni se asocia nada
//!    (la evidencia conserva el conflicto). Sin descubrimiento: no
//!    se escanea nada, solo se ejecuta el comando declarado.
//! 2. **Anti-bucle**: Begira jamás se conecta a sí misma. Se rechaza
//!    antes de lanzar si la identidad esperada es `begira` o si el
//!    programa declarado es el propio binario Begira (canónico o por
//!    nombre de fichero); y tras el `initialize`, si el `serverInfo`
//!    recibido es `begira`, la conexión se corta sin asociar. Así el
//!    cliente nunca habla con el servidor MCP propio de BEG-020 ni
//!    con ninguna instancia Begira. Límite declarado: la comprobación
//!    por proceso es por ruta/nombre e identidad declarada, no
//!    criptográfica.
//! 3. **Identidad del servidor**: `serverInfo.name/version` de la
//!    respuesta deben ser exactamente los esperados; si otro
//!    servidor responde en su lugar (identidad distinta), no hay
//!    asociación. La versión de protocolo negociada se declara
//!    `2025-06-18` (la misma que BEG-020) y solo se aceptan las
//!    versiones que aquel acepta.
//! 4. **Identidad del recurso y del objeto**: el `uri` devuelto debe
//!    ser el solicitado, y el payload (JSON en `contents[0].text`)
//!    debe declarar `instance`, `object` y `operation` iguales a los
//!    seleccionados y un `kind` de dominio válido. Cualquier
//!    discrepancia deja el resultado **sin asociar**, conservando
//!    como evidencia el campo discrepante (esperado/obtenido) pero
//!    nunca filtrando el resto del payload ajeno.
//! 5. **Filtro por campos autorizados**: lista cerrada
//!    [`AUTHORIZED_FIELDS`] (`instance`, `object`, `operation`,
//!    `kind`, `motive`, `code`). Todo lo demás se descarta (solo se
//!    conservan los *nombres* descartados en `dropped_fields`, para
//!    evidenciar el filtrado sin conservar valores ajenos).
//!
//! Caída o respuesta malformada del servidor = hecho declarado
//! (`associated:false` con su motivo) y la sesión de Begira sigue
//! intacta: jamás se inventa un éxito. Cada respuesta tiene timeout
//! y el proceso servidor se termina al cerrar la consulta.
//!
//! **Procedencia en la sesión (BEG-061)**: el reenvío a
//! `/domain/facts` conserva la referencia depurada al emisor
//! completo y al recurso, más el motivo autorizado, para que
//! otro lector sepa de qué procedió la confirmación tras
//! cerrarse este cliente efímero (ver [`QueryOutcome::forward_target`]).
//! Un resultado sin asociar por discrepancia o ambigüedad se
//! reenvía igualmente como hecho sin atribuir declarado en la
//! sesión, sin arrastrar jamás el motivo ajeno; un fallo de
//! transporte no deja rastro en la sesión, como hasta ahora.
//! Una identidad de emisor/recurso que excede las cotas del
//! correlador se declara ambigua al reenviar (BEG-083), nunca
//! abreviada: otro productor con el mismo prefijo no hereda
//! este hecho ni su motivo.
//!
//! Sin dependencias externas: la codificación JSON única de
//! `jsonwire` (BEG-066) y el vocabulario de correlación de BEG-015
//! (`InstanceId`, `OperationId`, `DomainKind`) en vez de duplicarlos.

// Superficie ejercitada por `main` y por los tests del módulo.
#![allow(dead_code)]

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

use crate::correlation::{
    percent_encode, DomainKind, OperationId, MAX_SRC_ID, MAX_SRC_NAME, MAX_SRC_RESOURCE,
    MAX_SRC_VERSION,
};
use crate::evidence::InstanceId;
use crate::jsonwire::{
    obj_get, obj_get_str, parse_json, render, render_notification, render_request, Json,
};

/// Versión del protocolo MCP que este cliente declara (la misma que
/// declara el servidor de BEG-020).
pub const PROTOCOL_VERSION: &str = "2025-06-18";
const SUPPORTED_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
/// Nombre bajo el que Begira se reconoce a sí misma: nunca es un
/// servidor externo válido para este cliente.
const SELF_SERVER_NAME: &str = "begira";
/// Bytes máximos aceptados por línea de respuesta del servidor.
pub const MAX_RESPONSE_BYTES: usize = 262_144;
/// Timeout por defecto esperando cada respuesta del servidor.
pub const DEFAULT_TIMEOUT_MS: u64 = 5_000;
/// Lista cerrada de campos del payload autorizados a asociarse.
pub const AUTHORIZED_FIELDS: [&str; 6] =
    ["instance", "object", "operation", "kind", "motive", "code"];
const MAX_ID_LEN: usize = 64;

/// Id seguro para viajar en query sin escapar (`[A-Za-z0-9._-]`,
/// 1..=64), la misma restricción que el productor de BEG-015: los
/// identificadores de instancia/operación/objeto que selecciona la
/// persona y que se reenvían a `/domain/facts` deben cumplirla.
pub fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_ID_LEN
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
}

/// Declaración que la persona hace de un servidor autorizado: su id
/// local, el comando exacto a lanzar y la identidad (`serverInfo`)
/// que debe responder. Nada se descubre: sin declaración no hay
/// conexión.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerDecl {
    pub id: String,
    pub command: Vec<String>,
    pub expected_name: String,
    pub expected_version: String,
}

/// Lo que la persona selecciona para una consulta: servidor,
/// recurso y la tripleta `(instancia, objeto, operación)` contra la
/// que se verificará la respuesta antes de asociarla.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub server_id: String,
    pub resource_uri: String,
    pub instance: InstanceId,
    pub object: String,
    pub operation: OperationId,
}

/// Referencia de procedencia completa de un resultado asociado: se
/// conserva con el hecho para poder reconstruir de qué servidor,
/// qué recurso y qué identidad vino.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Provenance {
    pub server_id: String,
    pub server_name: String,
    pub server_version: String,
    pub resource_uri: String,
    pub instance: InstanceId,
    pub object: String,
    pub operation: OperationId,
    pub protocol_version: String,
}

impl Provenance {
    fn fields(&self) -> Vec<(String, Json)> {
        vec![
            ("server_id".into(), Json::Str(self.server_id.clone())),
            ("server_name".into(), Json::Str(self.server_name.clone())),
            (
                "server_version".into(),
                Json::Str(self.server_version.clone()),
            ),
            (
                "resource_uri".into(),
                Json::Str(self.resource_uri.clone()),
            ),
            ("instance".into(), Json::Str(self.instance.as_str().into())),
            ("object".into(), Json::Str(self.object.clone())),
            (
                "operation".into(),
                Json::Str(self.operation.as_str().into()),
            ),
            (
                "protocol_version".into(),
                Json::Str(self.protocol_version.clone()),
            ),
        ]
    }
}

/// Payload ya filtrado por [`AUTHORIZED_FIELDS`]: solo esos campos,
/// en ese orden, y los nombres descartados como evidencia del filtro.
#[derive(Clone, Debug, PartialEq)]
pub struct FilteredFact {
    pub instance: String,
    pub object: String,
    pub operation: String,
    pub kind: DomainKind,
    pub motive: Option<String>,
    pub code: Option<Json>,
    pub dropped_fields: Vec<String>,
}

impl FilteredFact {
    fn to_json(&self) -> Json {
        let mut fields = vec![
            ("instance".into(), Json::Str(self.instance.clone())),
            ("object".into(), Json::Str(self.object.clone())),
            ("operation".into(), Json::Str(self.operation.clone())),
            ("kind".into(), Json::Str(self.kind.as_str().into())),
        ];
        if let Some(motive) = &self.motive {
            fields.push(("motive".into(), Json::Str(motive.clone())));
        }
        if let Some(code) = &self.code {
            fields.push(("code".into(), code.clone()));
        }
        Json::Obj(fields)
    }
}

/// Resultado de una consulta. `Associated` solo si servidor,
/// recurso, instancia, objeto y operación quedaron verificados y el
/// payload pasó el filtro; en cualquier otro caso el resultado
/// queda sin asociar (conservando la evidencia) o fallido (hecho
/// declarado: el servidor cayó o respondió mal), jamás un éxito
/// inventado.
#[derive(Clone, Debug, PartialEq)]
pub enum QueryOutcome {
    Associated {
        fact: FilteredFact,
        provenance: Provenance,
    },
    Unassociated {
        reason: &'static str,
        evidence: Vec<(String, Json)>,
        /// Clase legible del payload cuando se llegó a leerlo
        /// (BEG-061); `None` si la lectura no fue concluyente.
        kind: Option<DomainKind>,
        /// Procedencia conocida del emisor cuando el servidor ya
        /// se había identificado; `None` si ni se llegó a conectar.
        provenance: Option<Provenance>,
    },
    Failed {
        reason: &'static str,
        evidence: Vec<(String, Json)>,
    },
}

impl QueryOutcome {
    pub fn is_associated(&self) -> bool {
        matches!(self, QueryOutcome::Associated { .. })
    }

    pub fn kind(&self) -> Option<DomainKind> {
        match self {
            QueryOutcome::Associated { fact, .. } => Some(fact.kind),
            _ => None,
        }
    }

    /// Destino de reenvío a `POST /domain/facts` (BEG-061): el
    /// hecho asociado viaja con su procedencia depurada (emisor
    /// completo, recurso y motivo autorizado, percent-encoded)
    /// para que la consulta de sesión la conserve tras cerrarse
    /// este cliente. Los campos de identidad que exceden las
    /// cotas del correlador nunca viajan abreviados (BEG-083):
    /// el hecho se declara ambiguo, sin motivo, en vez de
    /// confundirse con otro productor de igual prefijo. El
    /// resultado sin asociar se declara en la sesión como hecho
    /// sin atribuir (`src_outcome`), sin motivo ajeno jamás. Un
    /// fallo (`Failed`) no se reenvía: la sesión queda intacta.
    pub fn forward_target(&self, selection: &Selection) -> Option<String> {
        fn push_src(target: &mut String, key: &str, value: &str) {
            if !value.is_empty() {
                target.push_str(&format!("&{key}={}", percent_encode(value)));
            }
        }
        fn overlong(value: &str, max: usize) -> bool {
            value.chars().count() > max
        }
        fn push_src_identity(target: &mut String, key: &str, value: &str, max: usize) {
            if !value.is_empty() && !overlong(value, max) {
                target.push_str(&format!("&{key}={}", percent_encode(value)));
            }
        }
        match self {
            QueryOutcome::Associated { fact, provenance } => {
                let identity_overlong = overlong(&provenance.server_id, MAX_SRC_ID)
                    || overlong(&provenance.server_name, MAX_SRC_NAME)
                    || overlong(&provenance.server_version, MAX_SRC_VERSION)
                    || overlong(&provenance.resource_uri, MAX_SRC_RESOURCE);
                if identity_overlong {
                    // BEG-083: sin forma abreviada inequívoca, el
                    // reenvío declara ambigüedad y no arrastra el
                    // motivo de un emisor que no puede nombrarse.
                    let mut target = format!(
                        "/domain/facts?instance={}&operation={}&kind={}&src_outcome=ambiguous",
                        provenance.instance.as_str(),
                        provenance.operation.as_str(),
                        fact.kind.as_str()
                    );
                    push_src_identity(
                        &mut target,
                        "src_server",
                        &provenance.server_id,
                        MAX_SRC_ID,
                    );
                    push_src_identity(
                        &mut target,
                        "src_name",
                        &provenance.server_name,
                        MAX_SRC_NAME,
                    );
                    push_src_identity(
                        &mut target,
                        "src_version",
                        &provenance.server_version,
                        MAX_SRC_VERSION,
                    );
                    push_src_identity(
                        &mut target,
                        "src_resource",
                        &provenance.resource_uri,
                        MAX_SRC_RESOURCE,
                    );
                    return Some(target);
                }
                let mut target = format!(
                    "/domain/facts?instance={}&operation={}&kind={}",
                    provenance.instance.as_str(),
                    provenance.operation.as_str(),
                    fact.kind.as_str()
                );
                push_src_identity(&mut target, "src_server", &provenance.server_id, MAX_SRC_ID);
                push_src_identity(&mut target, "src_name", &provenance.server_name, MAX_SRC_NAME);
                push_src_identity(
                    &mut target,
                    "src_version",
                    &provenance.server_version,
                    MAX_SRC_VERSION,
                );
                push_src_identity(
                    &mut target,
                    "src_resource",
                    &provenance.resource_uri,
                    MAX_SRC_RESOURCE,
                );
                if let Some(motive) = &fact.motive {
                    push_src(&mut target, "src_motive", motive);
                }
                if let Some(code) = &fact.code {
                    let depurado = match code {
                        Json::Str(s) => s.clone(),
                        other => render(other),
                    };
                    push_src(&mut target, "src_code", &depurado);
                }
                Some(target)
            }
            QueryOutcome::Unassociated {
                reason, kind, provenance, ..
            } => {
                let outcome = if *reason == "ambiguous_server"
                    || *reason == "ambiguous_response"
                {
                    "ambiguous"
                } else {
                    "mismatch"
                };
                let mut target = format!(
                    "/domain/facts?instance={}&operation={}&src_outcome={}",
                    selection.instance.as_str(),
                    selection.operation.as_str(),
                    outcome
                );
                if let Some(kind) = kind {
                    target.push_str(&format!("&kind={}", kind.as_str()));
                }
                let (server_id, server_name, server_version, resource_uri) =
                    match provenance {
                        Some(p) => (
                            p.server_id.clone(),
                            p.server_name.clone(),
                            p.server_version.clone(),
                            p.resource_uri.clone(),
                        ),
                        None => (
                            selection.server_id.clone(),
                            String::new(),
                            String::new(),
                            selection.resource_uri.clone(),
                        ),
                    };
                push_src_identity(&mut target, "src_server", &server_id, MAX_SRC_ID);
                push_src_identity(&mut target, "src_name", &server_name, MAX_SRC_NAME);
                push_src_identity(&mut target, "src_version", &server_version, MAX_SRC_VERSION);
                push_src_identity(&mut target, "src_resource", &resource_uri, MAX_SRC_RESOURCE);
                Some(target)
            }
            QueryOutcome::Failed { .. } => None,
        }
    }

    /// Línea JSON declarativa para stdout. `forwarded` (solo cuando
    /// hay socket de sesión) dice si el hecho asociado entró en
    /// `/domain/facts` de la sesión.
    pub fn to_json(&self, forwarded: Option<bool>) -> String {
        let mut fields: Vec<(String, Json)> = Vec::new();
        match self {
            QueryOutcome::Associated { fact, provenance } => {
                fields.push(("associated".into(), Json::Bool(true)));
                fields.push(("fact".into(), fact.to_json()));
                fields.push((
                    "dropped_fields".into(),
                    Json::Arr(
                        fact.dropped_fields
                            .iter()
                            .map(|f| Json::Str(f.clone()))
                            .collect(),
                    ),
                ));
                fields.push(("provenance".into(), Json::Obj(provenance.fields())));
            }
            QueryOutcome::Unassociated { reason, evidence, .. } => {
                fields.push(("associated".into(), Json::Bool(false)));
                fields.push(("outcome".into(), Json::Str("unassociated".into())));
                fields.push(("reason".into(), Json::Str((*reason).into())));
                fields.push(("evidence".into(), Json::Obj(evidence.clone())));
            }
            QueryOutcome::Failed { reason, evidence } => {
                fields.push(("associated".into(), Json::Bool(false)));
                fields.push(("outcome".into(), Json::Str("failed".into())));
                fields.push(("reason".into(), Json::Str((*reason).into())));
                fields.push(("evidence".into(), Json::Obj(evidence.clone())));
            }
        }
        if let Some(f) = forwarded {
            fields.push(("forwarded".into(), Json::Bool(f)));
        }
        render(&Json::Obj(fields))
    }
}

fn unassociated(
    reason: &'static str,
    evidence: Vec<(String, Json)>,
    kind: Option<DomainKind>,
    provenance: Option<Provenance>,
) -> QueryOutcome {
    QueryOutcome::Unassociated {
        reason,
        evidence,
        kind,
        provenance,
    }
}

fn failed(reason: &'static str, evidence: Vec<(String, Json)>) -> QueryOutcome {
    QueryOutcome::Failed { reason, evidence }
}

fn ev_str(key: &str, value: &str) -> (String, Json) {
    (key.to_string(), Json::Str(value.to_string()))
}

/// ¿El programa declarado es el propio binario Begira? Comparación
/// canónica contra el ejecutable en curso y, en defensa en profundidad,
/// nombre de fichero `begira` (un binario así es Begira por definición
/// aquí; la identidad `serverInfo` se comprueba además al conectar).
fn command_is_self(command: &[String]) -> bool {
    let Some(prog) = command.first() else {
        return false;
    };
    if Path::new(prog)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s == SELF_SERVER_NAME)
        .unwrap_or(false)
    {
        return true;
    }
    if let Ok(exe) = std::env::current_exe() {
        if Path::new(prog) == exe.as_path() {
            return true;
        }
        if let (Ok(a), Ok(b)) = (std::fs::canonicalize(prog), std::fs::canonicalize(&exe)) {
            if a == b {
                return true;
            }
        }
    }
    false
}

/// Filtra el payload por [`AUTHORIZED_FIELDS`] y verifica la
/// tripleta seleccionada. Función pura (sin transporte) para poder
/// ejercitarla sin procesos: el orden de comprobación es contrato
/// presente-y-válido (`malformed_response`) antes que discrepancia
/// (`*_mismatch`, sin asociar con evidencia del campo).
fn evaluate_payload(
    payload: &[(String, Json)],
    selection: &Selection,
    provenance: Provenance,
) -> QueryOutcome {
    let required = |name: &'static str| -> Result<String, QueryOutcome> {
        match obj_get_str(payload, name) {
            Some(v) => Ok(v.to_string()),
            None => Err(failed(
                "malformed_response",
                vec![ev_str("detail", "missing_or_non_string_field"), ev_str("field", name)],
            )),
        }
    };
    let instance = match required("instance") {
        Ok(v) => v,
        Err(o) => return o,
    };
    let object = match required("object") {
        Ok(v) => v,
        Err(o) => return o,
    };
    let operation = match required("operation") {
        Ok(v) => v,
        Err(o) => return o,
    };
    let kind_raw = match required("kind") {
        Ok(v) => v,
        Err(o) => return o,
    };
    let Some(kind) = DomainKind::parse(&kind_raw) else {
        return failed(
            "malformed_response",
            vec![ev_str("detail", "invalid_kind"), ev_str("field", "kind"), ev_str("got", &kind_raw)],
        );
    };
    let motive = match obj_get(payload, "motive") {
        None | Some(Json::Null) => None,
        Some(Json::Str(s)) => Some(s.clone()),
        Some(_) => {
            return failed(
                "malformed_response",
                vec![ev_str("detail", "non_string_motive"), ev_str("field", "motive")],
            )
        }
    };
    let code = obj_get(payload, "code").cloned();
    if instance != selection.instance.as_str() {
        return unassociated(
            "instance_mismatch",
            vec![
                ev_str("field", "instance"),
                ev_str("expected", selection.instance.as_str()),
                ev_str("got", &instance),
            ],
            Some(kind),
            Some(provenance),
        );
    }
    if object != selection.object {
        return unassociated(
            "object_mismatch",
            vec![
                ev_str("field", "object"),
                ev_str("expected", &selection.object),
                ev_str("got", &object),
            ],
            Some(kind),
            Some(provenance),
        );
    }
    if operation != selection.operation.as_str() {
        return unassociated(
            "operation_mismatch",
            vec![
                ev_str("field", "operation"),
                ev_str("expected", selection.operation.as_str()),
                ev_str("got", &operation),
            ],
            Some(kind),
            Some(provenance),
        );
    }
    let dropped_fields = payload
        .iter()
        .filter(|(k, _)| !AUTHORIZED_FIELDS.contains(&k.as_str()))
        .map(|(k, _)| k.clone())
        .collect();
    QueryOutcome::Associated {
        fact: FilteredFact {
            instance,
            object,
            operation,
            kind,
            motive,
            code,
            dropped_fields,
        },
        provenance,
    }
}

// ── Transporte stdio ─────────────────────────────────────────────

enum ServerMsg {
    Line(String),
    TooLong,
}

/// Mata al servidor al soltar el guardián: la consulta es de una
/// sola lectura y no deja procesos huérfanos.
struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn spawn_reader(stdout: ChildStdout) -> Receiver<ServerMsg> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        loop {
            let mut buf: Vec<u8> = Vec::new();
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if buf.len() > MAX_RESPONSE_BYTES {
                        let _ = tx.send(ServerMsg::TooLong);
                        break;
                    }
                    let line = String::from_utf8_lossy(&buf).trim().to_string();
                    if tx.send(ServerMsg::Line(line)).is_err() {
                        break;
                    }
                }
            }
        }
    });
    rx
}

enum RecvFail {
    Timeout,
    Closed,
    TooLong,
}

fn recv_line(rx: &Receiver<ServerMsg>, timeout: Duration) -> Result<String, RecvFail> {
    match rx.recv_timeout(timeout) {
        Ok(ServerMsg::Line(line)) => Ok(line),
        Ok(ServerMsg::TooLong) => Err(RecvFail::TooLong),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(RecvFail::Timeout),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(RecvFail::Closed),
    }
}

/// Procedencia desde la selección y la identidad ya verificada
/// del servidor (BEG-061): la misma referencia viaja asociada al
/// hecho o declarada sin asociar en la sesión.
fn selection_provenance(
    decl: &ServerDecl,
    selection: &Selection,
    server_name: String,
    server_version: String,
    protocol_version: String,
) -> Provenance {
    Provenance {
        server_id: decl.id.clone(),
        server_name,
        server_version,
        resource_uri: selection.resource_uri.clone(),
        instance: selection.instance.clone(),
        object: selection.object.clone(),
        operation: selection.operation.clone(),
        protocol_version,
    }
}

fn unavailable(detail: &str) -> QueryOutcome {
    failed("server_unavailable", vec![ev_str("detail", detail)])
}

/// Extrae `result` de una respuesta JSON-RPC con el `id` esperado.
fn rpc_result(
    line: &str,
    expected_id: i64,
    phase: &'static str,
) -> Result<Vec<(String, Json)>, QueryOutcome> {
    let parsed = parse_json(line).map_err(|_| {
        failed(
            "malformed_response",
            vec![ev_str("detail", "invalid_json"), ev_str("phase", phase)],
        )
    })?;
    let Some(obj) = parsed.as_object() else {
        return Err(failed(
            "malformed_response",
            vec![ev_str("detail", "not_an_object"), ev_str("phase", phase)],
        ));
    };
    match obj_get(obj, "id") {
        Some(Json::Num(n)) if *n == expected_id as f64 => {}
        _ => {
            return Err(failed(
                "malformed_response",
                vec![ev_str("detail", "unexpected_id"), ev_str("phase", phase)],
            ))
        }
    }
    if let Some(err) = obj_get(obj, "error") {
        let (code, message) = match err.as_object() {
            Some(e) => (
                obj_get(e, "code").cloned().unwrap_or(Json::Null),
                obj_get_str(e, "message")
                    .map(|m| m.chars().take(200).collect::<String>())
                    .unwrap_or_default(),
            ),
            None => (Json::Null, String::new()),
        };
        return Err(failed(
            "read_failed",
            vec![
                ev_str("phase", phase),
                ("code".into(), code),
                ev_str("message", &message),
            ],
        ));
    }
    match obj_get(obj, "result").and_then(|r| r.as_object()) {
        Some(result) => Ok(result.to_vec()),
        None => Err(failed(
            "malformed_response",
            vec![ev_str("detail", "missing_result"), ev_str("phase", phase)],
        )),
    }
}

fn send_line(stdin: &mut ChildStdin, line: &str) -> bool {
    stdin.write_all(line.as_bytes()).is_ok()
        && stdin.write_all(b"\n").is_ok()
        && stdin.flush().is_ok()
}

/// Consulta con timeout por respuesta. Ver el módulo para el orden
/// de guardas. Nunca lanza `tools/*` ni `resources/list`: solo
/// `initialize`, `notifications/initialized` y `resources/read` del
/// recurso seleccionado.
pub fn query_with_timeout(
    decls: &[ServerDecl],
    selection: &Selection,
    timeout: Duration,
) -> QueryOutcome {
    let matching: Vec<&ServerDecl> = decls
        .iter()
        .filter(|d| d.id == selection.server_id)
        .collect();
    if matching.is_empty() {
        return failed(
            "unknown_server",
            vec![ev_str("server_id", &selection.server_id)],
        );
    }
    if matching.len() > 1 {
        return unassociated(
            "ambiguous_server",
            vec![
                ev_str("server_id", &selection.server_id),
                ("declarations".into(), Json::Num(matching.len() as f64)),
            ],
            None,
            None,
        );
    }
    let decl = matching[0];
    if decl.expected_name == SELF_SERVER_NAME || command_is_self(&decl.command) {
        return unassociated(
            "self_connection_refused",
            vec![ev_str("server_id", &decl.id)],
            None,
            None,
        );
    }
    let command = match decl.command.split_first() {
        Some((prog, rest)) => (prog.clone(), rest.to_vec()),
        None => return failed("server_unavailable", vec![ev_str("detail", "empty_command")]),
    };
    let mut child = match Command::new(&command.0)
        .args(&command.1)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return unavailable("spawn_failed"),
    };
    let mut stdin = match child.stdin.take() {
        Some(s) => s,
        None => return unavailable("no_stdin"),
    };
    let stdout = match child.stdout.take() {
        Some(s) => s,
        None => return unavailable("no_stdout"),
    };
    let _guard = ChildGuard(child);
    let rx = spawn_reader(stdout);

    // initialize (id 1)
    let init_req = render_request(
        1,
        "initialize",
        Json::Obj(vec![
            ("protocolVersion".into(), Json::Str(PROTOCOL_VERSION.into())),
            ("capabilities".into(), Json::Obj(vec![])),
            (
                "clientInfo".into(),
                Json::Obj(vec![
                    ("name".into(), Json::Str("begira-mcp-client".into())),
                    (
                        "version".into(),
                        Json::Str(env!("CARGO_PKG_VERSION").into()),
                    ),
                ]),
            ),
        ]),
    );
    if !send_line(&mut stdin, &init_req) {
        return unavailable("write_failed");
    }
    let init_line = match recv_line(&rx, timeout) {
        Ok(l) => l,
        Err(RecvFail::TooLong) => {
            return failed(
                "malformed_response",
                vec![ev_str("detail", "response_too_large"), ev_str("phase", "initialize")],
            )
        }
        Err(RecvFail::Timeout) => return unavailable("timeout"),
        Err(RecvFail::Closed) => return unavailable("eof"),
    };
    let init = match rpc_result(&init_line, 1, "initialize") {
        Ok(r) => r,
        Err(o) => return o,
    };
    let protocol_version = obj_get_str(&init, "protocolVersion").unwrap_or("").to_string();
    if !SUPPORTED_VERSIONS.contains(&protocol_version.as_str()) {
        return failed(
            "malformed_response",
            vec![
                ev_str("detail", "unsupported_protocol_version"),
                ev_str("got", &protocol_version),
            ],
        );
    }
    let server_info = obj_get(&init, "serverInfo").and_then(|s| s.as_object());
    let got_name = server_info
        .and_then(|s| obj_get_str(s, "name"))
        .unwrap_or("")
        .to_string();
    let got_version = server_info
        .and_then(|s| obj_get_str(s, "version"))
        .unwrap_or("")
        .to_string();
    if got_name == SELF_SERVER_NAME {
        return unassociated(
            "self_connection_refused",
            vec![ev_str("server_id", &decl.id), ev_str("got_name", &got_name)],
            None,
            Some(selection_provenance(
                decl,
                selection,
                got_name,
                got_version,
                protocol_version,
            )),
        );
    }
    if got_name != decl.expected_name || got_version != decl.expected_version {
        return unassociated(
            "server_identity_mismatch",
            vec![
                ev_str("server_id", &decl.id),
                ev_str("expected_name", &decl.expected_name),
                ev_str("expected_version", &decl.expected_version),
                ev_str("got_name", &got_name),
                ev_str("got_version", &got_version),
            ],
            None,
            Some(selection_provenance(
                decl,
                selection,
                got_name,
                got_version,
                protocol_version,
            )),
        );
    }
    let initialized = render_notification("notifications/initialized", Json::Obj(vec![]));
    if !send_line(&mut stdin, &initialized) {
        return unavailable("write_failed");
    }

    // resources/read (id 2) — la única lectura externa: ningún
    // catálogo (ni tools, ni resources/list) viaja ni se publica.
    let read_req = render_request(
        2,
        "resources/read",
        Json::Obj(vec![(
            "uri".into(),
            Json::Str(selection.resource_uri.clone()),
        )]),
    );
    if !send_line(&mut stdin, &read_req) {
        return unavailable("write_failed");
    }
    let read_line = match recv_line(&rx, timeout) {
        Ok(l) => l,
        Err(RecvFail::TooLong) => {
            return failed(
                "malformed_response",
                vec![ev_str("detail", "response_too_large"), ev_str("phase", "read")],
            )
        }
        Err(RecvFail::Timeout) => return unavailable("timeout"),
        Err(RecvFail::Closed) => return unavailable("eof"),
    };
    let result = match rpc_result(&read_line, 2, "read") {
        Ok(r) => r,
        Err(o) => return o,
    };
    let contents = match obj_get(&result, "contents") {
        Some(Json::Arr(items)) => items.clone(),
        _ => {
            return failed(
                "malformed_response",
                vec![ev_str("detail", "missing_contents"), ev_str("phase", "read")],
            )
        }
    };
    if contents.len() > 1 {
        return unassociated(
            "ambiguous_response",
            vec![("contents".into(), Json::Num(contents.len() as f64))],
            None,
            Some(selection_provenance(
                decl,
                selection,
                got_name.clone(),
                got_version.clone(),
                protocol_version.clone(),
            )),
        );
    }
    let Some(content) = contents.first().and_then(|c| c.as_object()) else {
        return failed(
            "malformed_response",
            vec![ev_str("detail", "empty_contents"), ev_str("phase", "read")],
        );
    };
    let got_uri = obj_get_str(content, "uri").unwrap_or("").to_string();
    if got_uri != selection.resource_uri {
        let mut mismatch = selection_provenance(
            decl,
            selection,
            got_name.clone(),
            got_version.clone(),
            protocol_version.clone(),
        );
        mismatch.resource_uri = got_uri.clone();
        return unassociated(
            "resource_uri_mismatch",
            vec![
                ev_str("expected", &selection.resource_uri),
                ev_str("got", &got_uri),
            ],
            None,
            Some(mismatch),
        );
    }
    let Some(text) = obj_get_str(content, "text") else {
        return failed(
            "malformed_response",
            vec![ev_str("detail", "missing_text"), ev_str("phase", "read")],
        );
    };
    let payload_text = text.to_string();
    let payload = match parse_json(&payload_text) {
        Ok(Json::Obj(o)) => o,
        _ => {
            return failed(
                "malformed_response",
                vec![ev_str("detail", "payload_not_json_object"), ev_str("phase", "read")],
            )
        }
    };
    let provenance =
        selection_provenance(decl, selection, got_name, got_version, protocol_version);
    evaluate_payload(&payload, selection, provenance)
}

/// Consulta con el timeout por defecto ([`DEFAULT_TIMEOUT_MS`]).
pub fn query(decls: &[ServerDecl], selection: &Selection) -> QueryOutcome {
    query_with_timeout(decls, selection, Duration::from_millis(DEFAULT_TIMEOUT_MS))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selection() -> Selection {
        Selection {
            server_id: "srv-a".into(),
            resource_uri: "app://rejections/op-9".into(),
            instance: InstanceId::new("inst-1").unwrap(),
            object: "obj-9".into(),
            operation: OperationId::new("op-9").unwrap(),
        }
    }

    fn provenance() -> Provenance {
        Provenance {
            server_id: "srv-a".into(),
            server_name: "scope-svc".into(),
            server_version: "1.0".into(),
            resource_uri: "app://rejections/op-9".into(),
            instance: InstanceId::new("inst-1").unwrap(),
            object: "obj-9".into(),
            operation: OperationId::new("op-9").unwrap(),
            protocol_version: PROTOCOL_VERSION.into(),
        }
    }

    fn payload(fields: Vec<(&str, Json)>) -> Vec<(String, Json)> {
        fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
    }

    fn good_payload() -> Vec<(String, Json)> {
        payload(vec![
            ("instance", Json::Str("inst-1".into())),
            ("object", Json::Str("obj-9".into())),
            ("operation", Json::Str("op-9".into())),
            ("kind", Json::Str("rejected".into())),
            ("motive", Json::Str("fuera de ámbito".into())),
            ("code", Json::Str("E_OUT".into())),
            ("secret_token", Json::Str("no-debe-salir".into())),
            ("internal_debug", Json::Str("oculto".into())),
        ])
    }

    #[test]
    fn payload_filters_to_closed_list_and_keeps_provenance() {
        let out = evaluate_payload(&good_payload(), &selection(), provenance());
        assert!(out.is_associated());
        assert_eq!(out.kind(), Some(DomainKind::Rejected));
        let json = out.to_json(Some(true));
        assert!(json.contains("\"motive\":\"fuera de ámbito\""), "{json}");
        assert!(json.contains("\"code\":\"E_OUT\""), "{json}");
        assert!(json.contains("\"server_id\":\"srv-a\""), "{json}");
        assert!(json.contains("\"resource_uri\":\"app://rejections/op-9\""), "{json}");
        assert!(json.contains("\"protocol_version\":\"2025-06-18\""), "{json}");
        // Filtrado: ni el valor ni el campo secreto viajan; solo su nombre.
        assert!(!json.contains("no-debe-salir"), "{json}");
        assert!(!json.contains("oculto"), "{json}");
        assert!(json.contains("\"secret_token\""), "{json}");
        assert!(json.contains("\"internal_debug\""), "{json}");
        assert!(json.contains("\"forwarded\":true"), "{json}");
    }

    #[test]
    fn mismatched_instance_object_operation_stay_unassociated() {
        for (field, value, reason) in [
            ("instance", "inst-2", "instance_mismatch"),
            ("object", "obj-otro", "object_mismatch"),
            ("operation", "op-otra", "operation_mismatch"),
        ] {
            let mut p = good_payload();
            for (k, v) in p.iter_mut() {
                if k == field {
                    *v = Json::Str(value.into());
                }
            }
            let out = evaluate_payload(&p, &selection(), provenance());
            assert!(!out.is_associated(), "{field}: {out:?}");
            let json = out.to_json(None);
            assert!(json.contains(&format!("\"reason\":\"{reason}\"")), "{json}");
            assert!(json.contains(&format!("\"got\":\"{value}\"")), "{json}");
            // La evidencia no arrastra el motivo ajeno.
            assert!(!json.contains("fuera de ámbito"), "{json}");
        }
    }

    #[test]
    fn broken_payload_contract_is_malformed_not_associated() {
        // kind desconocido
        let mut p = good_payload();
        for (k, v) in p.iter_mut() {
            if k == "kind" {
                *v = Json::Str("exploto".into());
            }
        }
        let json = evaluate_payload(&p, &selection(), provenance()).to_json(None);
        assert!(json.contains("\"reason\":\"malformed_response\""), "{json}");
        assert!(json.contains("\"detail\":\"invalid_kind\""), "{json}");
        // sin instance
        let p: Vec<(String, Json)> = good_payload()
            .into_iter()
            .filter(|(k, _)| k != "instance")
            .collect();
        let json = evaluate_payload(&p, &selection(), provenance()).to_json(None);
        assert!(json.contains("\"field\":\"instance\""), "{json}");
        assert!(!json.contains("\"associated\":true"), "{json}");
    }

    fn decl(id: &str) -> ServerDecl {
        ServerDecl {
            id: id.into(),
            command: vec!["/definitivamente/no-existe-xyz".into()],
            expected_name: "scope-svc".into(),
            expected_version: "1.0".into(),
        }
    }

    #[test]
    fn ambiguous_server_id_never_connects_or_associates() {
        // AC#2: dos declaraciones reclaman el mismo servidor. Con
        // comandos inexistentes, cualquier intento de conexión se
        // vería como `server_unavailable`; el motivo declarado debe
        // ser la ambigüedad, sin lanzar proceso alguno.
        let out = query(&[decl("srv-a"), decl("srv-a")], &selection());
        assert!(!out.is_associated());
        let json = out.to_json(None);
        assert!(json.contains("\"reason\":\"ambiguous_server\""), "{json}");
        assert!(json.contains("\"declarations\":2"), "{json}");
    }

    #[test]
    fn unknown_server_is_declared_failure() {
        let json = query(&[decl("srv-b")], &selection()).to_json(None);
        assert!(json.contains("\"reason\":\"unknown_server\""), "{json}");
        assert!(!json.contains("\"associated\":true"), "{json}");
    }

    #[test]
    fn self_connection_refused_before_spawn() {
        // Identidad esperada begira: rechazo sin lanzar nada.
        let mut self_decl = decl("srv-a");
        self_decl.expected_name = "begira".into();
        let json = query(&[self_decl], &selection()).to_json(None);
        assert!(json.contains("\"reason\":\"self_connection_refused\""), "{json}");
        // Comando = el propio binario en curso.
        let exe = std::env::current_exe().unwrap();
        let mut self_cmd = decl("srv-a");
        self_cmd.command = vec![
            exe.to_string_lossy().into_owned(),
            "mcp".into(),
            "--socket".into(),
            "/tmp/x.sock".into(),
        ];
        let json = query(&[self_cmd], &selection()).to_json(None);
        assert!(json.contains("\"reason\":\"self_connection_refused\""), "{json}");
    }

    #[test]
    fn unreachable_server_is_declared_unavailable() {
        let json = query(&[decl("srv-a")], &selection()).to_json(None);
        assert!(json.contains("\"outcome\":\"failed\""), "{json}");
        assert!(json.contains("\"reason\":\"server_unavailable\""), "{json}");
    }

    #[test]
    fn valid_id_accepts_only_query_safe_ids() {
        assert!(valid_id("inst-1"));
        assert!(valid_id("op_9.x"));
        assert!(!valid_id(""));
        assert!(!valid_id("con&escape"));
        assert!(!valid_id("con espacio"));
        assert!(!valid_id("con=signo"));
    }

    #[test]
    fn forward_target_associated_carries_provenance_and_motive() {
        // AC#1 (BEG-061): el reenvío a la sesión conserva emisor
        // completo, recurso y motivo autorizado (percent-encoded),
        // sin ningún valor ajeno filtrado.
        let out = evaluate_payload(&good_payload(), &selection(), provenance());
        let target = out.forward_target(&selection()).expect("asociado reenvía");
        assert!(target.starts_with("/domain/facts?instance=inst-1&operation=op-9&kind=rejected"), "{target}");
        assert!(target.contains("&src_server=srv-a"), "{target}");
        assert!(target.contains("&src_name=scope-svc"), "{target}");
        assert!(target.contains("&src_version=1.0"), "{target}");
        assert!(target.contains("&src_resource=app%3A%2F%2Frejections%2Fop-9"), "{target}");
        assert!(target.contains("&src_motive=fuera%20de%20%C3%A1mbito"), "{target}");
        assert!(target.contains("&src_code=E_OUT"), "{target}");
        assert!(!target.contains("no-debe-salir"), "{target}");
        assert!(!target.contains("secret_token"), "{target}");
        assert!(!target.contains("src_outcome"), "{target}");
    }

    #[test]
    fn forward_target_mismatch_declares_without_motive() {
        // AC#3 (BEG-061): sin coincidencia se declara en la sesión
        // con clase legible y procedencia, jamás con el motivo.
        let mut p = good_payload();
        for (k, v) in p.iter_mut() {
            if k == "instance" {
                *v = Json::Str("inst-2".into());
            }
        }
        let out = evaluate_payload(&p, &selection(), provenance());
        let target = out.forward_target(&selection()).expect("sin asociar también se declara");
        assert!(target.contains("&src_outcome=mismatch"), "{target}");
        assert!(target.contains("&kind=rejected"), "{target}");
        assert!(target.contains("&src_server=srv-a"), "{target}");
        assert!(target.contains("&src_name=scope-svc"), "{target}");
        assert!(!target.contains("src_motive"), "{target}");
        assert!(!target.contains("fuera"), "{target}");
    }

    #[test]
    fn forward_target_ambiguous_server_has_no_kind() {
        // AC#3 (BEG-061): mismo id local con distinta identidad
        // declarada sigue siendo ambiguo; su declaración en la
        // sesión no inventa clase alguna.
        let mut other = decl("srv-a");
        other.expected_name = "otro-svc".into();
        let out = query(&[decl("srv-a"), other], &selection());
        assert!(out.to_json(None).contains("\"reason\":\"ambiguous_server\""));
        let target = out.forward_target(&selection()).expect("ambigüedad declarable");
        assert!(target.contains("&src_outcome=ambiguous"), "{target}");
        assert!(target.contains("&src_server=srv-a"), "{target}");
        assert!(!target.contains("kind="), "{target}");
        assert!(!target.contains("src_motive"), "{target}");
    }

    #[test]
    fn forward_target_failed_is_none() {
        // Fallo de transporte: nada que declarar en la sesión.
        let out = query(&[decl("srv-a")], &selection());
        assert!(!out.is_associated());
        assert_eq!(out.forward_target(&selection()), None);
    }

    #[test]
    fn forward_target_name_64_full_and_65_rejected_explicitly() {
        // AC1/DoD (BEG-083): el nombre de 64 viaja completo; el de
        // 65 no viaja abreviado ni con su motivo: se declara
        // ambiguo en la sesión, sin confundirse con su prefijo.
        let name64 = "n".repeat(64);
        let mut p64 = provenance();
        p64.server_name = name64.clone();
        let out = evaluate_payload(&good_payload(), &selection(), p64);
        let target = out.forward_target(&selection()).expect("64 reenvía");
        assert!(target.contains(&format!("&src_name={name64}")), "{target}");
        assert!(target.contains("&src_motive="), "{target}");
        assert!(!target.contains("src_outcome"), "{target}");
        for suffix in ["b", "c"] {
            let name65 = format!("{name64}{suffix}");
            let mut p65 = provenance();
            p65.server_name = name65.clone();
            let out = evaluate_payload(&good_payload(), &selection(), p65);
            assert!(out.is_associated(), "la asociación local es completa");
            let target = out.forward_target(&selection()).expect("65 se declara");
            assert!(target.contains("&src_outcome=ambiguous"), "{target}");
            assert!(target.contains("&kind=rejected"), "{target}");
            assert!(!target.contains("&src_name="), "{target}");
            assert!(!target.contains("src_motive"), "{target}");
            assert!(!target.contains("fuera"), "{target}");
        }
    }
}
