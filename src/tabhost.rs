//! BEG-007 — Anfitrión local de lectura para la pestaña elegida.
//!
//! Habla el protocolo Native Messaging de Chromium por stdio: cada
//! mensaje es un prefijo de longitud little-endian de 4 bytes seguido
//! de JSON UTF-8. Es la segunda capa del límite de permisos (la
//! primera es la extensión): aunque la extensión se equivocara, este
//! anfitrión solo acepta
//!
//! - una única concesión activa, nacida de un gesto explícito
//!   (`gesture:true`) y ligada a `(tabId, origin, documentId)`;
//! - cambios de una lista cerrada — ruta, foco de documento y foco de
//!   control — con claves cerradas por tipo. Cualquier clave extra
//!   (`value`, `body`, `text`, `frameId`, …), otro `tabId`, otro
//!   origen u otro documento se rechaza y se cuenta;
//! - revocación inmediata. Tras revocar, ningún cambio se acepta.
//!
//! El anfitrión es de lectura estricta: nunca pide inyectar acciones;
//! solo responde `granted` / `accepted` / `revoked` / `status` /
//! `rejected`. Sin dependencias externas: el JSON mínimo compartido
//! de `jsonwire` (BEG-066) y framed I/O con `std`.
//!
//! BEG-010: el mismo anfitrión conserva el catálogo WebMCP por
//! capacidades del documento concedido (ver `src/webmcp.rs`). Solo
//! ingiere instantáneas de metadatos (`kind:"webmcp"`): jamás
//! ejecuta herramientas ni concede permisos por descubrirlas, y
//! la respuesta `status` expone el catálogo activo e invalidado.
//!
//! BEG-024: el mismo anfitrión guarda además el turno delegado
//! único y efímero de `src/web_delegate.rs`. Descubrir sigue sin
//! ejecutar nada: ejecutar exige presentación (intención, origen
//! y efecto de una herramienta y un documento concretos), sí
//! explícito y autorización única revalidada contra el catálogo;
//! el despacho mismo ocurre en la página (extensión), jamás aquí.
//! Navegar, sustituir la herramienta, revocar o vencer invalida
//! lo pendiente; un resultado incierto no se reenvía. En silencio
//! no hay concesión posible y las ejecuciones quedan a cero.
//!
//! Mensajes de la extensión:
//! - `{"type":"grant","tabId":N,"origin":"https://…","documentId":"…",
//!    "pathname":"/…","capabilities":["route","focus","control"],
//!    "gesture":true}`
//! - `{"type":"change","tabId":N,"origin":"…","documentId":"…",
//!    "event":{"kind":"route","pathname":"/…","queryKeys":["id"]}}`
//! - `{"type":"change",…,"event":{"kind":"webmcp","supported":true,
//!    "surface":"document.modelContext","enumerable":true,"tools":[…]}}`
//! - `{"type":"revoke","tabId":N,"reason":"user"}`
//! - `{"type":"status"}`
//! - `{"type":"delegate-silent","silent":true}` (BEG-024)
//! - `{"type":"delegate-present","toolName":"…","intention":"…"}`
//! - `{"type":"delegate-grant","toolName":"…","identity":"…",…,
//!    "generation":N,"intention":"…","confirm":true}`
//! - `{"type":"delegate-authorize","token":"wd-…"}`
//! - `{"type":"delegate-complete","token":"wd-…","verified":true}`
//! - `{"type":"delegate-uncertain","token":"wd-…","reason":"…"}`
//! - `{"type":"delegate-reconcile","token":"wd-…","verified":true}`
//! - `{"type":"delegate-revoke","token":"wd-…"}` (token opcional)
//! - `{"type":"delegate-document","documentId":"…"}` (navegación)
//! - `{"type":"delegate-status"}`

use std::io::{Read, Write};

use crate::jsonwire::{
    json_string, keys_subset, obj_get, obj_get_bool, obj_get_int, obj_get_str, obj_get_str_array,
    parse_json, Json,
};

/// Tamaño máximo de un mensaje Native Messaging aceptado (1 MiB es el
/// límite del protocolo; aquí acotamos mucho antes).
pub const MAX_MESSAGE_BYTES: u32 = 1_048_576;
/// Binary version exposed in `status` replies (BEG-158).
pub const HOST_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Native Messaging contract version exposed in `status` replies (BEG-158).
pub const HOST_CONTRACT_VERSION: u32 = 1;
/// Capacidades observables cerradas de esta entrega.
// BEG-117:DECLARATIONS-BEGIN — Declaraciones explícitas de contrato
// anfitrión↔extensión (fuente de verdad consumida por este módulo y
// leída por lab/042-puertas/generar-contratos.mjs para
// docs/contratos.md). El despacho y las claves cerradas salen de
// INCOMING_MESSAGES; validate_event sale de EVENT_KINDS; los tipos
// de respuesta salen de las constantes RESP_* usadas en los
// format!. Renombrar un manejador exige actualizar solo el puntero
// `handler` de su fila: la etiqueta declarada no cambia y el
// documento generado queda invariante. Un mensaje nuevo sin fila
// aquí no se despacha; una fila nueva sin regenerar el documento
// hace fallar la puerta pura.
pub const ALLOWED_CAPABILITIES: [&str; 3] = ["route", "focus", "control"];
pub const RESP_DELEGATE_STATUS: &str = "delegate-status";
pub const RESP_GRANTED: &str = "granted";
pub const RESP_ACCEPTED: &str = "accepted";
pub const RESP_REVOKED: &str = "revoked";
pub const RESP_STATUS: &str = "status";
pub const RESP_DELEGATE_SILENT_SET: &str = "delegate-silent-set";
pub const RESP_DELEGATE_PRESENTED: &str = "delegate-presented";
pub const RESP_DELEGATE_GRANTED: &str = "delegate-granted";
pub const RESP_DELEGATE_AUTHORIZED: &str = "delegate-authorized";
pub const RESP_DELEGATE_COMPLETED: &str = "delegate-completed";
pub const RESP_DELEGATE_UNCERTAIN: &str = "delegate-uncertain";
pub const RESP_DELEGATE_RECONCILED: &str = "delegate-reconciled";
pub const RESP_DELEGATE_REVOKED: &str = "delegate-revoked";
pub const RESP_DELEGATE_DOCUMENT_CHANGED: &str = "delegate-document-changed";
pub const RESP_REJECTED: &str = "rejected";
/// Mensaje entrante: tipo wire, etiqueta declarada del manejador,
/// claves cerradas permitidas y manejador que lo consume.
pub struct IncomingMessage {
    pub tipo: &'static str,
    pub manejador: &'static str,
    pub claves: &'static [&'static str],
    pub handler: fn(&mut TabHostState, &[(String, Json)]) -> String,
}
pub const INCOMING_MESSAGES: &[IncomingMessage] = &[
    IncomingMessage { tipo: "grant", manejador: "handle_grant", claves: &["type", "tabId", "origin", "documentId", "pathname", "capabilities", "gesture"], handler: TabHostState::handle_grant },
    IncomingMessage { tipo: "change", manejador: "handle_change", claves: &["type", "tabId", "origin", "documentId", "event"], handler: TabHostState::handle_change },
    IncomingMessage { tipo: "revoke", manejador: "handle_revoke", claves: &["type", "tabId", "reason"], handler: TabHostState::handle_revoke },
    IncomingMessage { tipo: "delegate-silent", manejador: "handle_delegate_silent", claves: &["type", "silent"], handler: TabHostState::handle_delegate_silent },
    IncomingMessage { tipo: "delegate-present", manejador: "handle_delegate_present", claves: &["type", "toolName", "intention"], handler: TabHostState::handle_delegate_present },
    IncomingMessage { tipo: "delegate-grant", manejador: "handle_delegate_grant", claves: &["type", "toolName", "identity", "generation", "intention", "confirm", "ttlMs"], handler: TabHostState::handle_delegate_grant },
    IncomingMessage { tipo: "delegate-authorize", manejador: "handle_delegate_authorize", claves: &["type", "token"], handler: TabHostState::handle_delegate_authorize },
    IncomingMessage { tipo: "delegate-complete", manejador: "handle_delegate_complete", claves: &["type", "token", "verified"], handler: TabHostState::handle_delegate_complete },
    IncomingMessage { tipo: "delegate-uncertain", manejador: "handle_delegate_uncertain", claves: &["type", "token", "reason"], handler: TabHostState::handle_delegate_uncertain },
    IncomingMessage { tipo: "delegate-reconcile", manejador: "handle_delegate_reconcile", claves: &["type", "token", "verified"], handler: TabHostState::handle_delegate_reconcile },
    IncomingMessage { tipo: "delegate-revoke", manejador: "handle_delegate_revoke", claves: &["type", "token"], handler: TabHostState::handle_delegate_revoke },
    IncomingMessage { tipo: "delegate-document", manejador: "handle_delegate_document", claves: &["type", "documentId"], handler: TabHostState::handle_delegate_document },
    IncomingMessage { tipo: "delegate-status", manejador: "handle_delegate_status", claves: &["type"], handler: TabHostState::handle_delegate_status },
    IncomingMessage { tipo: "status", manejador: "handle_status", claves: &["type"], handler: TabHostState::handle_status },
];
/// Respuestas del anfitrión: tipo wire y etiqueta declarada de su
/// constructor. `rejected` tiene dos constructores declarados.
pub const HOST_RESPONSES: &[(&str, &str)] = &[
    (RESP_DELEGATE_STATUS, "handle_delegate_status"),
    (RESP_GRANTED, "handle_grant"),
    (RESP_ACCEPTED, "handle_change"),
    (RESP_REVOKED, "handle_revoke"),
    (RESP_STATUS, "status_reply"),
    (RESP_DELEGATE_SILENT_SET, "handle_delegate_silent"),
    (RESP_DELEGATE_PRESENTED, "handle_delegate_present"),
    (RESP_DELEGATE_GRANTED, "handle_delegate_grant"),
    (RESP_DELEGATE_AUTHORIZED, "handle_delegate_authorize"),
    (RESP_DELEGATE_COMPLETED, "handle_delegate_complete"),
    (RESP_DELEGATE_UNCERTAIN, "handle_delegate_uncertain"),
    (RESP_DELEGATE_RECONCILED, "handle_delegate_reconcile"),
    (RESP_DELEGATE_REVOKED, "handle_delegate_revoke"),
    (RESP_DELEGATE_DOCUMENT_CHANGED, "handle_delegate_document"),
    (RESP_REJECTED, "reject"),
    (RESP_REJECTED, "run_stdio"),
];
/// Lista cerrada de `kind` de evento y sus claves. `webmcp` declara
/// sin claves: las suyas las hace cumplir webmcp::parse_snapshot.
pub struct EventKindKeys {
    pub kind: &'static str,
    pub claves: &'static [&'static str],
}
pub const EVENT_KINDS: &[EventKindKeys] = &[
    EventKindKeys { kind: "route", claves: &["kind", "pathname", "queryKeys", "hashRoute"] },
    EventKindKeys { kind: "focus", claves: &["kind", "focused", "visibility"] },
    EventKindKeys { kind: "control", claves: &["kind", "phase", "tag", "role"] },
    EventKindKeys { kind: "webmcp", claves: &[] },
];
// BEG-117:DECLARATIONS-END
const MAX_PATHNAME_LEN: usize = 512;
const MAX_QUERY_KEYS: usize = 32;
const MAX_KEY_LEN: usize = 64;
const MAX_HASH_ROUTE_LEN: usize = 256;
const MAX_TAG_LEN: usize = 16;
const MAX_ROLE_LEN: usize = 32;
const MAX_DOCUMENT_ID_LEN: usize = 128;
const MAX_REASON_LEN: usize = 128;

/// Concesión activa: exactamente una pestaña, un origen y un documento.
#[derive(Debug, Clone, PartialEq)]
pub struct Grant {
    pub tab_id: i64,
    pub origin: String,
    pub document_id: String,
    pub pathname: String,
    pub capabilities: Vec<String>,
}

/// Estado del anfitrión en memoria (una concesión como máximo).
#[derive(Debug, Default)]
pub struct TabHostState {
    grant: Option<Grant>,
    seq: u64,
    accepted: u64,
    rejected: u64,
    /// Catálogo WebMCP del documento concedido (BEG-010).
    catalog: crate::webmcp::WebMcpCatalog,
    /// Turno delegado único y efímero (BEG-024).
    delegate: crate::web_delegate::WebDelegateManager,
}

impl TabHostState {
    // Accesores para los tests unitarios del módulo; el bucle stdio
    // no los necesita (responde por JSON).
    #[allow(dead_code)]
    pub fn grant(&self) -> Option<&Grant> {
        self.grant.as_ref()
    }
    #[allow(dead_code)]
    pub fn accepted(&self) -> u64 {
        self.accepted
    }
    #[allow(dead_code)]
    pub fn rejected(&self) -> u64 {
        self.rejected
    }

    /// Procesa un mensaje JSON y devuelve el JSON de respuesta.
    pub fn handle_message(&mut self, text: &str) -> String {
        let parsed = match parse_json(text) {
            Ok(v) => v,
            Err(_) => return self.reject("invalid-json"),
        };
        let obj = match parsed.as_object() {
            Some(o) => o,
            None => return self.reject("not-an-object"),
        };
        let msg_type = match obj_get_str(obj, "type") {
            Some(t) => t.to_string(),
            None => return self.reject("missing-type"),
        };
        // BEG-117: el despacho y las claves cerradas salen de la
        // tabla declarada INCOMING_MESSAGES (sin fila no hay mensaje).
        match INCOMING_MESSAGES.iter().find(|e| e.tipo == msg_type.as_str()) {
            Some(entrada) => {
                if !keys_subset(obj, entrada.claves) {
                    return self.reject("unexpected-keys");
                }
                (entrada.handler)(self, obj)
            }
            None => self.reject("unknown-type"),
        }
    }

    fn handle_grant(&mut self, obj: &[(String, Json)]) -> String {
        // Sin gesto explícito no hay concesión: es la raíz del permiso.
        if obj_get_bool(obj, "gesture") != Some(true) {
            return self.reject("gesture-required");
        }
        let tab_id = match obj_get_int(obj, "tabId") {
            Some(n) if n >= 0 => n,
            _ => return self.reject("invalid-tab-id"),
        };
        let origin = match obj_get_str(obj, "origin") {
            Some(s) if origin_valid(s) => s.to_string(),
            _ => return self.reject("invalid-origin"),
        };
        let document_id = match obj_get_str(obj, "documentId") {
            Some(s) if valid_token(s, MAX_DOCUMENT_ID_LEN) => s.to_string(),
            _ => return self.reject("invalid-document"),
        };
        let pathname = match obj_get_str(obj, "pathname") {
            Some(s) if valid_pathname(s) => s.to_string(),
            _ => return self.reject("invalid-pathname"),
        };
        let capabilities = match obj_get_str_array(obj, "capabilities") {
            Some(caps) if valid_capabilities(&caps) => caps,
            _ => return self.reject("invalid-capabilities"),
        };
        // Exclusividad: un segundo marco no hereda ni sustituye en
        // silencio; hay que revocar antes con un gesto nuevo.
        if self.grant.is_some() {
            return self.reject("already-sharing");
        }
        self.grant = Some(Grant {
            tab_id,
            origin: origin.clone(),
            document_id: document_id.clone(),
            pathname,
            capabilities,
        });
        // Documento nuevo: el catálogo anterior no se hereda y
        // ninguna delegación pendiente lo sobrevive (BEG-024).
        self.catalog.clear("documento-nuevo");
        self.delegate.on_document_changed();
        format!(
            "{{\"type\":\"{}\",\"tabId\":{},\"origin\":{},\"documentId\":{}}}",
            RESP_GRANTED,
            tab_id,
            json_string(&origin),
            json_string(&document_id)
        )
    }

    fn handle_change(&mut self, obj: &[(String, Json)]) -> String {
        // Claves cerradas: ya comprobadas en el despacho (BEG-117).
        let grant = match self.grant.as_ref() {
            Some(g) => g.clone(),
            None => return self.reject("no-active-grant"),
        };
        // La identidad completa debe coincidir: otra pestaña, otro
        // origen u otro documento no heredan el permiso.
        let tab_id = obj_get_int(obj, "tabId");
        let origin = obj_get_str(obj, "origin");
        let document_id = obj_get_str(obj, "documentId");
        if tab_id != Some(grant.tab_id)
            || origin != Some(grant.origin.as_str())
            || document_id != Some(grant.document_id.as_str())
        {
            return self.reject("binding-mismatch");
        }
        let event = match obj_get(obj, "event") {
            Some(e) => e,
            None => return self.reject("missing-event"),
        };
        if let Err(reason) = validate_event(event) {
            return self.reject(reason);
        }
        // BEG-010: una instantánea WebMCP entra en el catálogo solo
        // con la misma ligadura completa y orígenes coincidentes;
        // descubrirla nunca ejecuta nada ni concede nada nuevo.
        if obj_get_str(event.as_object().unwrap_or(&[]), "kind") == Some("webmcp") {
            match crate::webmcp::parse_snapshot(event) {
                Ok(snap) => {
                    if snap.tools.iter().any(|t| t.origin != grant.origin) {
                        return self.reject("webmcp-origin-mismatch");
                    }
                    self.catalog.apply(&snap);
                    // BEG-024: la instantánea revalida la delegación
                    // en curso; sustituir o retirar la herramienta
                    // invalida lo pendiente sin ejecutar nada nuevo.
                    if let Some(name) = self.delegate.pending_tool_name() {
                        let current = self
                            .catalog
                            .active()
                            .iter()
                            .find(|e| e.name == name)
                            .cloned();
                        self.delegate.on_catalog_current(current.as_ref());
                    }
                }
                Err(reason) => return self.reject(reason),
            }
        }
        self.seq += 1;
        self.accepted += 1;
        format!("{{\"type\":\"{}\",\"seq\":{}}}", RESP_ACCEPTED, self.seq)
    }

    fn handle_revoke(&mut self, obj: &[(String, Json)]) -> String {
        let tab_id = match obj_get_int(obj, "tabId") {
            Some(n) if n >= 0 => n,
            _ => return self.reject("invalid-tab-id"),
        };
        if let Some(reason) = obj_get_str(obj, "reason") {
            if reason.chars().count() > MAX_REASON_LEN || !printable(reason) {
                return self.reject("invalid-reason");
            }
        }
        match self.grant.as_ref() {
            Some(g) if g.tab_id == tab_id => {
                self.grant = None;
                self.catalog.clear("revocado");
                let _ = self.delegate.revoke(None);
                format!("{{\"type\":\"{}\"}}", RESP_REVOKED)
            }
            // Revocar sin concesión (o de otra pestaña) es idempotente
            // y no toca la concesión activa.
            _ => format!("{{\"type\":\"{}\"}}", RESP_REVOKED),
        }
    }

    fn handle_delegate_status(&mut self, _obj: &[(String, Json)]) -> String {
        format!(
            "{{\"type\":\"{}\",\"delegate\":{}}}",
            RESP_DELEGATE_STATUS,
            self.delegate.status_json(std::time::Instant::now())
        )
    }

    fn handle_status(&mut self, _obj: &[(String, Json)]) -> String {
        self.status_reply()
    }

    fn status_reply(&mut self) -> String {
        let delegate_json = self.delegate.status_json(std::time::Instant::now());
        match self.grant.as_ref() {
            Some(g) => format!(
                "{{\"type\":\"{}\",\"hostVersion\":{},\"contractVersion\":{},\
                 \"sharing\":true,\"tabId\":{},\"origin\":{},\
                 \"documentId\":{},\"pathname\":{},\"capabilities\":{},\
                 \"seq\":{},\"accepted\":{},\"rejected\":{},\"webmcp\":{},\"delegate\":{}}}",
                RESP_STATUS,
                json_string(HOST_VERSION),
                HOST_CONTRACT_VERSION,
                g.tab_id,
                json_string(&g.origin),
                json_string(&g.document_id),
                json_string(&g.pathname),
                json_string_array(&g.capabilities),
                self.seq,
                self.accepted,
                self.rejected,
                self.catalog.to_json(),
                delegate_json
            ),
            None => format!(
                "{{\"type\":\"{}\",\"hostVersion\":{},\"contractVersion\":{},\
                 \"sharing\":false,\"tabId\":null,\"origin\":null,\
                 \"documentId\":null,\"pathname\":null,\"capabilities\":[],\
                 \"seq\":{},\"accepted\":{},\"rejected\":{},\"webmcp\":{},\"delegate\":{}}}",
                RESP_STATUS,
                json_string(HOST_VERSION),
                HOST_CONTRACT_VERSION,
                self.seq,
                self.accepted,
                self.rejected,
                self.catalog.to_json(),
                delegate_json
            ),
        }
    }

    // ── BEG-024: mensajes del turno delegado ──

    fn delegate_reject(&mut self, err: &crate::web_delegate::DelegateError) -> String {
        self.reject(err.reason())
    }

    fn handle_delegate_silent(&mut self, obj: &[(String, Json)]) -> String {
        match obj_get_bool(obj, "silent") {
            Some(v) => {
                self.delegate.set_silent(v);
                format!("{{\"type\":\"{}\",\"silent\":{v}}}", RESP_DELEGATE_SILENT_SET)
            }
            None => self.reject("invalid-silent"),
        }
    }

    fn handle_delegate_present(&mut self, obj: &[(String, Json)]) -> String {
        let grant = match self.grant.as_ref() {
            Some(g) => g.clone(),
            None => return self.reject("no-active-grant"),
        };
        let tool_name = match obj_get_str(obj, "toolName") {
            Some(s) if !s.is_empty() => s.to_string(),
            _ => return self.reject("invalid-tool-name"),
        };
        let intention = match obj_get_str(obj, "intention") {
            Some(s) => s.to_string(),
            None => return self.reject("invalid-intention"),
        };
        let entry = match self
            .catalog
            .active()
            .iter()
            .find(|e| e.name == tool_name)
            .cloned()
        {
            Some(e) => e,
            None => return self.reject("tool-not-active"),
        };
        match self
            .delegate
            .present(&entry, &grant.document_id, &intention)
        {
            Ok(pres) => format!(
                "{{\"type\":\"{}\",\"presentation\":{}}}",
                RESP_DELEGATE_PRESENTED,
                pres.to_json()
            ),
            Err(err) => self.delegate_reject(&err),
        }
    }

    fn handle_delegate_grant(&mut self, obj: &[(String, Json)]) -> String {
        if self.grant.is_none() {
            return self.reject("no-active-grant");
        }
        // Solo se concede la presentación que el propio anfitrión
        // guardó: el cliente afirma identidad/generación/intención
        // y cualquier diferencia es rechazo, nunca una concesión
        // fabricada desde fuera.
        let stored = match self.delegate.presented() {
            Some(p) => p,
            None => return self.reject("no_presentation"),
        };
        let generation = obj_get_int(obj, "generation");
        let matches = obj_get_str(obj, "toolName") == Some(stored.tool_name.as_str())
            && obj_get_str(obj, "identity") == Some(stored.identity.as_str())
            && generation == Some(stored.generation as i64)
            && obj_get_str(obj, "intention") == Some(stored.intention.as_str());
        if !matches {
            return self.reject("presentation_mismatch");
        }
        let confirmed = obj_get_bool(obj, "confirm") == Some(true);
        let ttl_ms = obj_get_int(obj, "ttlMs")
            .filter(|n| *n > 0)
            .map(|n| n as u64)
            .unwrap_or(0);
        match self.delegate.grant(
            &stored,
            confirmed,
            ttl_ms,
            std::time::Instant::now(),
        ) {
            Ok(token) => format!(
                "{{\"type\":\"{}\",\"token\":{},\"toolName\":{},\
                 \"identity\":{},\"generation\":{},\"documentId\":{},\"intention\":{}}}",
                RESP_DELEGATE_GRANTED,
                json_string(&token),
                json_string(&stored.tool_name),
                json_string(&stored.identity),
                stored.generation,
                json_string(&stored.document_id),
                json_string(&stored.intention)
            ),
            Err(err) => self.delegate_reject(&err),
        }
    }

    fn delegate_token<'a>(obj: &'a [(String, Json)]) -> Option<&'a str> {
        obj_get_str(obj, "token").filter(|s| !s.is_empty())
    }

    fn handle_delegate_authorize(&mut self, obj: &[(String, Json)]) -> String {
        let grant = match self.grant.as_ref() {
            Some(g) => g.clone(),
            None => return self.reject("no-active-grant"),
        };
        let token = match Self::delegate_token(obj) {
            Some(t) => t.to_string(),
            None => return self.reject("invalid-token"),
        };
        let pending_name = self.delegate.pending_tool_name();
        let current = pending_name.and_then(|name| {
            self.catalog
                .active()
                .iter()
                .find(|e| e.name == name)
                .cloned()
        });
        match self.delegate.authorize(
            &token,
            current.as_ref(),
            &grant.document_id,
            std::time::Instant::now(),
        ) {
            Ok(auth) => format!(
                "{{\"type\":\"{}\",\"authorization\":{}}}",
                RESP_DELEGATE_AUTHORIZED,
                auth.to_json()
            ),
            Err(err) => self.delegate_reject(&err),
        }
    }

    fn handle_delegate_complete(&mut self, obj: &[(String, Json)]) -> String {
        let token = match Self::delegate_token(obj) {
            Some(t) => t.to_string(),
            None => return self.reject("invalid-token"),
        };
        let verified = match obj_get_bool(obj, "verified") {
            Some(v) => v,
            None => return self.reject("invalid-verified"),
        };
        match self.delegate.complete(&token, verified) {
            Ok(rec) => format!(
                "{{\"type\":\"{}\",\"record\":{}}}",
                RESP_DELEGATE_COMPLETED,
                rec.to_json()
            ),
            Err(err) => self.delegate_reject(&err),
        }
    }

    fn handle_delegate_uncertain(&mut self, obj: &[(String, Json)]) -> String {
        let token = match Self::delegate_token(obj) {
            Some(t) => t.to_string(),
            None => return self.reject("invalid-token"),
        };
        let reason = obj_get_str(obj, "reason").unwrap_or("timeout");
        match self.delegate.mark_uncertain(&token, reason) {
            Ok(()) => format!(
                "{{\"type\":\"{}\",\"record\":{}}}",
                RESP_DELEGATE_UNCERTAIN,
                self.delegate.record_json()
            ),
            Err(err) => self.delegate_reject(&err),
        }
    }

    fn handle_delegate_reconcile(&mut self, obj: &[(String, Json)]) -> String {
        let token = match Self::delegate_token(obj) {
            Some(t) => t.to_string(),
            None => return self.reject("invalid-token"),
        };
        let verified = match obj_get_bool(obj, "verified") {
            Some(v) => v,
            None => return self.reject("invalid-verified"),
        };
        match self.delegate.reconcile(&token, verified) {
            Ok(rec) => format!(
                "{{\"type\":\"{}\",\"record\":{}}}",
                RESP_DELEGATE_RECONCILED,
                rec.to_json()
            ),
            Err(err) => self.delegate_reject(&err),
        }
    }

    fn handle_delegate_revoke(&mut self, obj: &[(String, Json)]) -> String {
        let token = obj_get_str(obj, "token").filter(|s| !s.is_empty());
        match self.delegate.revoke(token) {
            Ok(()) => format!(
                "{{\"type\":\"{}\",\"record\":{}}}",
                RESP_DELEGATE_REVOKED,
                self.delegate.record_json()
            ),
            Err(err) => self.delegate_reject(&err),
        }
    }

    fn handle_delegate_document(&mut self, obj: &[(String, Json)]) -> String {
        let document_id = match obj_get_str(obj, "documentId") {
            Some(s) if valid_token(s, MAX_DOCUMENT_ID_LEN) => s.to_string(),
            _ => return self.reject("invalid-document"),
        };
        // Navegación observada por la extensión: lo pendiente muere
        // con el documento anterior; lo ya despachado queda incierto.
        self.delegate.on_document_changed();
        format!(
            "{{\"type\":\"{}\",\"documentId\":{}}}",
            RESP_DELEGATE_DOCUMENT_CHANGED,
            json_string(&document_id)
        )
    }

    fn reject(&mut self, reason: &str) -> String {
        self.rejected += 1;
        format!(
            "{{\"type\":\"{}\",\"reason\":{}}}",
            RESP_REJECTED,
            json_string(reason)
        )
    }
}

/// Valida un evento de la lista cerrada. Devuelve el motivo de rechazo.
fn validate_event(event: &Json) -> Result<(), &'static str> {
    let obj = event.as_object().ok_or("event-not-object")?;
    let kind = obj_get_str(obj, "kind").ok_or("missing-kind")?;
    // BEG-117: la lista cerrada y las claves salen de EVENT_KINDS;
    // `webmcp` declara sin claves (las hace cumplir parse_snapshot).
    let declarada = EVENT_KINDS.iter().find(|e| e.kind == kind);
    match declarada {
        None => return Err("unknown-event-kind"),
        Some(e) if !e.claves.is_empty() && !keys_subset(obj, e.claves) => {
            return Err("unexpected-event-keys");
        }
        Some(_) => {}
    }
    match kind {
        "route" => {
            let pathname = obj_get_str(obj, "pathname").ok_or("invalid-pathname")?;
            if !valid_pathname(pathname) {
                return Err("invalid-pathname");
            }
            let keys = obj_get_str_array(obj, "queryKeys").ok_or("invalid-query-keys")?;
            if keys.len() > MAX_QUERY_KEYS || keys.iter().any(|k| !valid_query_key(k)) {
                return Err("invalid-query-keys");
            }
            if let Some(hash) = obj_get_str(obj, "hashRoute") {
                if hash.chars().count() > MAX_HASH_ROUTE_LEN || !printable(hash) {
                    return Err("invalid-hash-route");
                }
            }
            Ok(())
        }
        "focus" => {
            if obj_get_bool(obj, "focused").is_none() {
                return Err("invalid-focused");
            }
            match obj_get_str(obj, "visibility") {
                Some("visible") | Some("hidden") => Ok(()),
                _ => Err("invalid-visibility"),
            }
        }
        "control" => {
            match obj_get_str(obj, "phase") {
                Some("focus") | Some("blur") => {}
                _ => return Err("invalid-phase"),
            }
            let tag = obj_get_str(obj, "tag").ok_or("invalid-tag")?;
            if tag.is_empty()
                || tag.chars().count() > MAX_TAG_LEN
                || !tag
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            {
                return Err("invalid-tag");
            }
            let role = obj_get_str(obj, "role").ok_or("invalid-role")?;
            if role.chars().count() > MAX_ROLE_LEN
                || !role.chars().all(|c| c.is_ascii_lowercase() || c == '-')
            {
                return Err("invalid-role");
            }
            Ok(())
        }
        "webmcp" => crate::webmcp::parse_snapshot(event).map(|_| ()),
        _ => Err("unknown-event-kind"),
    }
}

/// Origen estricto `http(s)://host[:puerto]`: sin ruta, sin query, sin
/// fragmento, sin userinfo, sin espacios.
fn origin_valid(origin: &str) -> bool {
    let rest = match origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"))
    {
        Some(r) => r,
        None => return false,
    };
    !rest.is_empty()
        && !rest.contains('/')
        && !rest.contains('?')
        && !rest.contains('#')
        && !rest.contains('@')
        && printable(rest)
}

fn valid_pathname(path: &str) -> bool {
    path.starts_with('/')
        && path.chars().count() <= MAX_PATHNAME_LEN
        && printable(path)
        && !path.contains('#')
}

fn valid_token(s: &str, max_len: usize) -> bool {
    !s.is_empty() && s.chars().count() <= max_len && printable(s) && !s.contains(' ')
}

/// Nombre de parámetro de query: nunca `nombre=valor`.
fn valid_query_key(s: &str) -> bool {
    !s.is_empty()
        && s.chars().count() <= MAX_KEY_LEN
        && printable(s)
        && !s.contains([' ', '=', '&', '#', '?'])
}

fn valid_capabilities(caps: &[String]) -> bool {
    !caps.is_empty()
        && caps.len() <= ALLOWED_CAPABILITIES.len()
        && caps
            .iter()
            .all(|c| ALLOWED_CAPABILITIES.contains(&c.as_str()))
        && {
            let mut seen = std::collections::HashSet::new();
            caps.iter().all(|c| seen.insert(c.clone()))
        }
}

fn printable(s: &str) -> bool {
    s.chars().all(|c| !c.is_control())
}

/// Bucle Native Messaging: lee frames de stdin y escribe un frame de
/// respuesta por mensaje en stdout. EOF limpio en un borde de frame
/// termina con 0; un frame imposible termina con 2 (Chromium reinicia
/// el anfitrión en la próxima conexión, y la extensión reenvía la
/// concesión solo si el gesto sigue vigente).
pub fn run_stdio() -> i32 {
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let stdout = std::io::stdout();
    let mut output = stdout.lock();
    let mut state = TabHostState::default();
    loop {
        let mut header = [0u8; 4];
        match input.read_exact(&mut header) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return 0,
            Err(_) => return 1,
        }
        let len = u32::from_le_bytes(header);
        if len == 0 || len > MAX_MESSAGE_BYTES {
            let reply = format!("{{\"type\":\"{}\",\"reason\":\"invalid-length\"}}", RESP_REJECTED);
            if write_frame(&mut output, reply.as_bytes()).is_err() {
                return 1;
            }
            return 2;
        }
        let mut buf = vec![0u8; len as usize];
        if input.read_exact(&mut buf).is_err() {
            return 1;
        }
        let text = match std::str::from_utf8(&buf) {
            Ok(t) => t,
            Err(_) => {
                let reply = state.handle_message("\u{fffd}");
                if write_frame(&mut output, reply.as_bytes()).is_err() {
                    return 1;
                }
                continue;
            }
        };
        let reply = state.handle_message(text);
        if write_frame(&mut output, reply.as_bytes()).is_err() {
            return 1;
        }
        if output.flush().is_err() {
            return 1;
        }
    }
}

fn write_frame<W: Write>(out: &mut W, payload: &[u8]) -> std::io::Result<()> {
    out.write_all(&(payload.len() as u32).to_le_bytes())?;
    out.write_all(payload)
}

/// Lee un frame completo (utilidad simétrica de `write_frame`).
#[allow(dead_code)]
pub fn read_frame<R: Read>(input: &mut R) -> std::io::Result<Option<String>> {
    let mut header = [0u8; 4];
    match input.read_exact(&mut header) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(header) as usize;
    let mut buf = vec![0u8; len];
    input.read_exact(&mut buf)?;
    Ok(Some(String::from_utf8_lossy(&buf).into_owned()))
}

// ── JSON mínimo compartido (BEG-066) ─────────────────────────────
// El tipo `Json`, el parser y el escapado viven en `crate::jsonwire`,
// compartidos con los adaptadores JSON-RPC; aquí solo quedan los
// usos propios del anfitrión. Nada de este módulo es ya la fuente
// del renderizador para nadie.

fn json_string_array(items: &[String]) -> String {
    let parts: Vec<String> = items.iter().map(|s| json_string(s)).collect();
    format!("[{}]", parts.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRANT_OK: &str = "{\"type\":\"grant\",\"tabId\":7,\"origin\":\"https://app.example\",\"documentId\":\"doc-1\",\"pathname\":\"/work\",\"capabilities\":[\"route\",\"focus\",\"control\"],\"gesture\":true}";

    fn granted() -> TabHostState {
        let mut s = TabHostState::default();
        let reply = s.handle_message(GRANT_OK);
        assert!(reply.contains("\"granted\""), "reply={reply}");
        s
    }

    #[test]
    fn grant_requires_gesture() {
        let mut s = TabHostState::default();
        let no_gesture = GRANT_OK.replace("\"gesture\":true", "\"gesture\":false");
        let reply = s.handle_message(&no_gesture);
        assert!(reply.contains("gesture-required"), "reply={reply}");
        assert!(s.grant().is_none());
        let missing = GRANT_OK.replace(",\"gesture\":true", "");
        let reply = s.handle_message(&missing);
        assert!(reply.contains("gesture-required"), "reply={reply}");
    }

    #[test]
    fn grant_rejects_path_in_origin_and_bad_caps() {
        let mut s = TabHostState::default();
        let with_path = GRANT_OK.replace("https://app.example", "https://app.example/work");
        assert!(s.handle_message(&with_path).contains("invalid-origin"));
        let bad_caps = GRANT_OK.replace(
            "[\"route\",\"focus\",\"control\"]",
            "[\"route\",\"network\"]",
        );
        assert!(s.handle_message(&bad_caps).contains("invalid-capabilities"));
        let dup_caps =
            GRANT_OK.replace("[\"route\",\"focus\",\"control\"]", "[\"route\",\"route\"]");
        assert!(s.handle_message(&dup_caps).contains("invalid-capabilities"));
        assert!(s.grant().is_none());
    }

    #[test]
    fn second_grant_rejected_while_sharing() {
        let mut s = granted();
        let reply = s.handle_message(&GRANT_OK.replace("\"tabId\":7", "\"tabId\":8"));
        assert!(reply.contains("already-sharing"), "reply={reply}");
        assert_eq!(s.grant().unwrap().tab_id, 7);
    }

    #[test]
    fn change_requires_exact_binding() {
        let mut s = granted();
        let ok = "{\"type\":\"change\",\"tabId\":7,\"origin\":\"https://app.example\",\"documentId\":\"doc-1\",\"event\":{\"kind\":\"route\",\"pathname\":\"/next\",\"queryKeys\":[\"id\"]}}";
        assert!(s.handle_message(ok).contains("\"accepted\""));
        let other_tab = ok.replace("\"tabId\":7", "\"tabId\":9");
        assert!(s.handle_message(&other_tab).contains("binding-mismatch"));
        let other_origin = ok.replace("app.example", "evil.example");
        assert!(s.handle_message(&other_origin).contains("binding-mismatch"));
        let other_doc = ok.replace("doc-1", "doc-2");
        assert!(s.handle_message(&other_doc).contains("binding-mismatch"));
        assert_eq!(s.accepted(), 1);
        assert_eq!(s.rejected(), 3);
    }

    #[test]
    fn change_rejects_forbidden_keys_and_iframe_frame_id() {
        let mut s = granted();
        let with_value = "{\"type\":\"change\",\"tabId\":7,\"origin\":\"https://app.example\",\"documentId\":\"doc-1\",\"event\":{\"kind\":\"control\",\"phase\":\"focus\",\"tag\":\"INPUT\",\"role\":\"\",\"value\":\"SECRET\"}}";
        assert!(s
            .handle_message(with_value)
            .contains("unexpected-event-keys"));
        let with_body = "{\"type\":\"change\",\"tabId\":7,\"origin\":\"https://app.example\",\"documentId\":\"doc-1\",\"event\":{\"kind\":\"route\",\"pathname\":\"/x\",\"queryKeys\":[],\"body\":\"SECRET\"}}";
        assert!(s
            .handle_message(with_body)
            .contains("unexpected-event-keys"));
        let iframe = "{\"type\":\"change\",\"tabId\":7,\"origin\":\"https://app.example\",\"documentId\":\"doc-1\",\"frameId\":2,\"event\":{\"kind\":\"focus\",\"focused\":true,\"visibility\":\"visible\"}}";
        assert!(s.handle_message(iframe).contains("unexpected-keys"));
        assert_eq!(s.accepted(), 0);
    }

    #[test]
    fn query_values_never_accepted_only_keys() {
        let mut s = granted();
        let ok = "{\"type\":\"change\",\"tabId\":7,\"origin\":\"https://app.example\",\"documentId\":\"doc-1\",\"event\":{\"kind\":\"route\",\"pathname\":\"/x\",\"queryKeys\":[\"token\"]}}";
        assert!(s.handle_message(ok).contains("\"accepted\""));
        // Un supuesto "nombre" con `=valor` no es un nombre: fuera.
        let with_value = "{\"type\":\"change\",\"tabId\":7,\"origin\":\"https://app.example\",\"documentId\":\"doc-1\",\"event\":{\"kind\":\"route\",\"pathname\":\"/x\",\"queryKeys\":[\"token=SECRET\"]}}";
        assert!(s.handle_message(with_value).contains("invalid-query-keys"));
        assert_eq!(s.accepted(), 1);
    }

    #[test]
    fn revoke_stops_accepting_changes() {
        let mut s = granted();
        let revoke = "{\"type\":\"revoke\",\"tabId\":7,\"reason\":\"user\"}";
        assert!(s.handle_message(revoke).contains("\"revoked\""));
        assert!(s.grant().is_none());
        let change = "{\"type\":\"change\",\"tabId\":7,\"origin\":\"https://app.example\",\"documentId\":\"doc-1\",\"event\":{\"kind\":\"focus\",\"focused\":true,\"visibility\":\"visible\"}}";
        assert!(s.handle_message(change).contains("no-active-grant"));
    }

    #[test]
    fn revoke_from_other_tab_does_not_drop_grant() {
        let mut s = granted();
        let revoke = "{\"type\":\"revoke\",\"tabId\":99,\"reason\":\"user\"}";
        assert!(s.handle_message(revoke).contains("\"revoked\""));
        assert!(s.grant().is_some());
    }

    #[test]
    fn status_without_grant_is_not_sharing() {
        let mut s = TabHostState::default();
        let reply = s.handle_message("{\"type\":\"status\"}");
        assert!(reply.contains("\"sharing\":false"), "reply={reply}");
        let expected_version = format!("\"hostVersion\":\"{}\"", env!("CARGO_PKG_VERSION"));
        assert!(reply.contains(&expected_version), "reply={reply}");
        let expected_contract = format!("\"contractVersion\":{HOST_CONTRACT_VERSION}");
        assert!(reply.contains(&expected_contract), "reply={reply}");
    }

    #[test]
    fn status_with_grant_exposes_version_and_contract() {
        let mut s = granted();
        let reply = s.handle_message("{\"type\":\"status\"}");
        assert!(reply.contains("\"sharing\":true"), "reply={reply}");
        let expected_version = format!("\"hostVersion\":\"{}\"", env!("CARGO_PKG_VERSION"));
        assert!(reply.contains(&expected_version), "reply={reply}");
        let expected_contract = format!("\"contractVersion\":{HOST_CONTRACT_VERSION}");
        assert!(reply.contains(&expected_contract), "reply={reply}");
    }

    #[test]
    fn unknown_and_malformed_rejected() {
        let mut s = TabHostState::default();
        assert!(s
            .handle_message("{\"type\":\"explode\"}")
            .contains("unknown-type"));
        assert!(s.handle_message("no-json").contains("invalid-json"));
        assert!(s.handle_message("[1,2]").contains("not-an-object"));
        assert_eq!(s.rejected(), 3);
    }

    // ── BEG-024: delegación sobre el anfitrión ──

    fn webmcp_change(snap_tools: &str) -> String {
        format!(
            "{{\"type\":\"change\",\"tabId\":7,\"origin\":\"https://app.example\",\
             \"documentId\":\"doc-1\",\"event\":{{\"kind\":\"webmcp\",\"supported\":true,\
             \"surface\":\"document.modelContext\",\"enumerable\":true,\"tools\":[{snap_tools}]}}}}"
        )
    }

    const TOOL_V1: &str = "{\"name\":\"exportar_png\",\"kind\":\"imperative\",\
        \"origin\":\"https://app.example\",\"frame\":\"principal\",\
        \"description\":\"Exporta v1\",\"params\":[],\"effects\":[\"consequential\"],\
        \"effectsStatus\":\"declared\",\"formId\":\"\",\"formName\":\"\",\"formLinked\":false}";
    const TOOL_V2: &str = "{\"name\":\"exportar_png\",\"kind\":\"imperative\",\
        \"origin\":\"https://app.example\",\"frame\":\"principal\",\
        \"description\":\"Exporta v2 SUSTITUIDA\",\"params\":[],\"effects\":[\"consequential\"],\
        \"effectsStatus\":\"declared\",\"formId\":\"\",\"formName\":\"\",\"formLinked\":false}";

    fn delegate_grant_msg(identity_marker: &str) -> String {
        // La identidad real la fija el catálogo; el mensaje afirma
        // la que devolvió la presentación (se extrae en el test).
        format!(
            "{{\"type\":\"delegate-grant\",\"toolName\":\"exportar_png\",\
             \"identity\":\"{identity_marker}\",\"generation\":1,\
             \"intention\":\"exportar el formulario\",\"confirm\":true}}"
        )
    }

    fn extract_identity(reply: &str) -> String {
        let key = "\"identity\":\"";
        let start = reply.find(key).expect("identity en la respuesta") + key.len();
        let end = reply[start..].find('"').expect("cierre de identidad") + start;
        reply[start..end].to_string()
    }

    fn extract_token(reply: &str) -> String {
        let key = "\"token\":\"";
        let start = reply.find(key).expect("token en la respuesta") + key.len();
        let end = reply[start..].find('"').expect("cierre de token") + start;
        reply[start..end].to_string()
    }

    #[test]
    fn delegate_flow_present_grant_authorize_complete_and_substitution() {
        let mut s = granted();
        assert!(s.handle_message(&webmcp_change(TOOL_V1)).contains("accepted"));
        // Sin presentación, la concesión no existe.
        assert!(s
            .handle_message(&delegate_grant_msg("cualquiera"))
            .contains("no_presentation"));
        let pres = s.handle_message(
            "{\"type\":\"delegate-present\",\"toolName\":\"exportar_png\",\
             \"intention\":\"exportar el formulario\"}",
        );
        assert!(pres.contains("delegate-presented"), "pres={pres}");
        assert!(pres.contains("\"effectLabel\":\"declarados:consequential\""), "pres={pres}");
        assert!(pres.contains("\"origin\":\"https://app.example\""), "pres={pres}");
        let identity = extract_identity(&pres);
        // Sin sí explícito: rechazo.
        let no_confirm = delegate_grant_msg(&identity).replace("\"confirm\":true", "\"confirm\":false");
        assert!(s.handle_message(&no_confirm).contains("not_confirmed"));
        let granted_reply = s.handle_message(&delegate_grant_msg(&identity));
        assert!(granted_reply.contains("delegate-granted"), "{granted_reply}");
        let token = extract_token(&granted_reply);
        // Sustituir por el mismo nombre invalida lo concedido.
        assert!(s.handle_message(&webmcp_change(TOOL_V2)).contains("accepted"));
        let auth = s.handle_message(&format!(
            "{{\"type\":\"delegate-authorize\",\"token\":\"{token}\"}}"
        ));
        assert!(auth.contains("tool_substituted"), "auth={auth}");
        let status = s.handle_message("{\"type\":\"delegate-status\"}");
        assert!(status.contains("\"executionsAuthorized\":0"), "status={status}");
        assert!(status.contains("\"outcome\":\"invalidated_substituted\""), "status={status}");
        assert!(status.contains("\"attribution\":\"delegated\""), "status={status}");
    }

    #[test]
    fn delegate_happy_path_and_silence_over_host() {
        let mut s = granted();
        assert!(s.handle_message(&webmcp_change(TOOL_V1)).contains("accepted"));
        let pres = s.handle_message(
            "{\"type\":\"delegate-present\",\"toolName\":\"exportar_png\",\
             \"intention\":\"exportar el formulario\"}",
        );
        let identity = extract_identity(&pres);
        let token = extract_token(&s.handle_message(&delegate_grant_msg(&identity)));
        let auth = s.handle_message(&format!(
            "{{\"type\":\"delegate-authorize\",\"token\":\"{token}\"}}"
        ));
        assert!(auth.contains("delegate-authorized"), "auth={auth}");
        let done = s.handle_message(&format!(
            "{{\"type\":\"delegate-complete\",\"token\":\"{token}\",\"verified\":true}}"
        ));
        assert!(done.contains("\"outcome\":\"verified\""), "done={done}");
        assert!(done.contains("\"executionsAuthorized\":1"), "done={done}");
        // En silencio no hay presentación posible: cero escrituras.
        let mut s2 = granted();
        assert!(s2.handle_message(&webmcp_change(TOOL_V1)).contains("accepted"));
        assert!(s2
            .handle_message("{\"type\":\"delegate-silent\",\"silent\":true}")
            .contains("delegate-silent-set"));
        let blocked = s2.handle_message(
            "{\"type\":\"delegate-present\",\"toolName\":\"exportar_png\",\
             \"intention\":\"exportar el formulario\"}",
        );
        assert!(blocked.contains("silent_blocked"), "blocked={blocked}");
        let status = s2.handle_message("{\"type\":\"status\"}");
        assert!(status.contains("\"delegate\":{"), "status={status}");
        assert!(status.contains("\"executionsAuthorized\":0"), "status={status}");
    }

    #[test]
    fn origin_validation_closed() {
        assert!(origin_valid("http://127.0.0.1:8080"));
        assert!(origin_valid("https://app.example"));
        assert!(!origin_valid("https://app.example/x"));
        assert!(!origin_valid("https://user@app.example"));
        assert!(!origin_valid("chrome://extensions"));
        assert!(!origin_valid("file:///tmp/x"));
        assert!(!origin_valid("https://"));
    }
}
