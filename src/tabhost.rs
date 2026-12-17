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
//! `rejected`. Sin dependencias externas: JSON mínimo propio y framed
//! I/O con `std`.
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

/// Tamaño máximo de un mensaje Native Messaging aceptado (1 MiB es el
/// límite del protocolo; aquí acotamos mucho antes).
pub const MAX_MESSAGE_BYTES: u32 = 1_048_576;
/// Capacidades observables cerradas de esta entrega.
pub const ALLOWED_CAPABILITIES: [&str; 3] = ["route", "focus", "control"];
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
        match msg_type.as_str() {
            "grant" => self.handle_grant(obj),
            "change" => self.handle_change(obj),
            "revoke" => self.handle_revoke(obj),
            "delegate-silent" => self.handle_delegate_silent(obj),
            "delegate-present" => self.handle_delegate_present(obj),
            "delegate-grant" => self.handle_delegate_grant(obj),
            "delegate-authorize" => self.handle_delegate_authorize(obj),
            "delegate-complete" => self.handle_delegate_complete(obj),
            "delegate-uncertain" => self.handle_delegate_uncertain(obj),
            "delegate-reconcile" => self.handle_delegate_reconcile(obj),
            "delegate-revoke" => self.handle_delegate_revoke(obj),
            "delegate-document" => self.handle_delegate_document(obj),
            "delegate-status" => {
                if !keys_subset(obj, &["type"]) {
                    return self.reject("unexpected-keys");
                }
                format!(
                    "{{\"type\":\"delegate-status\",\"delegate\":{}}}",
                    self.delegate.status_json(std::time::Instant::now())
                )
            }
            "status" => {
                if !keys_subset(obj, &["type"]) {
                    return self.reject("unexpected-keys");
                }
                self.status_reply()
            }
            _ => self.reject("unknown-type"),
        }
    }

    fn handle_grant(&mut self, obj: &[(String, Json)]) -> String {
        if !keys_subset(
            obj,
            &[
                "type",
                "tabId",
                "origin",
                "documentId",
                "pathname",
                "capabilities",
                "gesture",
            ],
        ) {
            return self.reject("unexpected-keys");
        }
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
            "{{\"type\":\"granted\",\"tabId\":{},\"origin\":{},\"documentId\":{}}}",
            tab_id,
            json_string(&origin),
            json_string(&document_id)
        )
    }

    fn handle_change(&mut self, obj: &[(String, Json)]) -> String {
        if !keys_subset(obj, &["type", "tabId", "origin", "documentId", "event"]) {
            // p. ej. un `frameId` de un iframe no autorizado: fuera.
            return self.reject("unexpected-keys");
        }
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
        format!("{{\"type\":\"accepted\",\"seq\":{}}}", self.seq)
    }

    fn handle_revoke(&mut self, obj: &[(String, Json)]) -> String {
        if !keys_subset(obj, &["type", "tabId", "reason"]) {
            return self.reject("unexpected-keys");
        }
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
                "{\"type\":\"revoked\"}".to_string()
            }
            // Revocar sin concesión (o de otra pestaña) es idempotente
            // y no toca la concesión activa.
            _ => "{\"type\":\"revoked\"}".to_string(),
        }
    }

    fn status_reply(&mut self) -> String {
        let delegate_json = self.delegate.status_json(std::time::Instant::now());
        match self.grant.as_ref() {
            Some(g) => format!(
                "{{\"type\":\"status\",\"sharing\":true,\"tabId\":{},\"origin\":{},\
                 \"documentId\":{},\"pathname\":{},\"capabilities\":{},\
                 \"seq\":{},\"accepted\":{},\"rejected\":{},\"webmcp\":{},\"delegate\":{}}}",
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
                "{{\"type\":\"status\",\"sharing\":false,\"tabId\":null,\"origin\":null,\
                 \"documentId\":null,\"pathname\":null,\"capabilities\":[],\
                 \"seq\":{},\"accepted\":{},\"rejected\":{},\"webmcp\":{},\"delegate\":{}}}",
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
        if !keys_subset(obj, &["type", "silent"]) {
            return self.reject("unexpected-keys");
        }
        match obj_get_bool(obj, "silent") {
            Some(v) => {
                self.delegate.set_silent(v);
                format!("{{\"type\":\"delegate-silent-set\",\"silent\":{v}}}")
            }
            None => self.reject("invalid-silent"),
        }
    }

    fn handle_delegate_present(&mut self, obj: &[(String, Json)]) -> String {
        if !keys_subset(obj, &["type", "toolName", "intention"]) {
            return self.reject("unexpected-keys");
        }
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
                "{{\"type\":\"delegate-presented\",\"presentation\":{}}}",
                pres.to_json()
            ),
            Err(err) => self.delegate_reject(&err),
        }
    }

    fn handle_delegate_grant(&mut self, obj: &[(String, Json)]) -> String {
        if !keys_subset(
            obj,
            &[
                "type",
                "toolName",
                "identity",
                "generation",
                "intention",
                "confirm",
                "ttlMs",
            ],
        ) {
            return self.reject("unexpected-keys");
        }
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
                "{{\"type\":\"delegate-granted\",\"token\":{},\"toolName\":{},\
                 \"identity\":{},\"generation\":{},\"documentId\":{},\"intention\":{}}}",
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
        if !keys_subset(obj, &["type", "token"]) {
            return self.reject("unexpected-keys");
        }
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
                "{{\"type\":\"delegate-authorized\",\"authorization\":{}}}",
                auth.to_json()
            ),
            Err(err) => self.delegate_reject(&err),
        }
    }

    fn handle_delegate_complete(&mut self, obj: &[(String, Json)]) -> String {
        if !keys_subset(obj, &["type", "token", "verified"]) {
            return self.reject("unexpected-keys");
        }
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
                "{{\"type\":\"delegate-completed\",\"record\":{}}}",
                rec.to_json()
            ),
            Err(err) => self.delegate_reject(&err),
        }
    }

    fn handle_delegate_uncertain(&mut self, obj: &[(String, Json)]) -> String {
        if !keys_subset(obj, &["type", "token", "reason"]) {
            return self.reject("unexpected-keys");
        }
        let token = match Self::delegate_token(obj) {
            Some(t) => t.to_string(),
            None => return self.reject("invalid-token"),
        };
        let reason = obj_get_str(obj, "reason").unwrap_or("timeout");
        match self.delegate.mark_uncertain(&token, reason) {
            Ok(()) => format!(
                "{{\"type\":\"delegate-uncertain\",\"record\":{}}}",
                self.delegate.record_json()
            ),
            Err(err) => self.delegate_reject(&err),
        }
    }

    fn handle_delegate_reconcile(&mut self, obj: &[(String, Json)]) -> String {
        if !keys_subset(obj, &["type", "token", "verified"]) {
            return self.reject("unexpected-keys");
        }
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
                "{{\"type\":\"delegate-reconciled\",\"record\":{}}}",
                rec.to_json()
            ),
            Err(err) => self.delegate_reject(&err),
        }
    }

    fn handle_delegate_revoke(&mut self, obj: &[(String, Json)]) -> String {
        if !keys_subset(obj, &["type", "token"]) {
            return self.reject("unexpected-keys");
        }
        let token = obj_get_str(obj, "token").filter(|s| !s.is_empty());
        match self.delegate.revoke(token) {
            Ok(()) => format!(
                "{{\"type\":\"delegate-revoked\",\"record\":{}}}",
                self.delegate.record_json()
            ),
            Err(err) => self.delegate_reject(&err),
        }
    }

    fn handle_delegate_document(&mut self, obj: &[(String, Json)]) -> String {
        if !keys_subset(obj, &["type", "documentId"]) {
            return self.reject("unexpected-keys");
        }
        let document_id = match obj_get_str(obj, "documentId") {
            Some(s) if valid_token(s, MAX_DOCUMENT_ID_LEN) => s.to_string(),
            _ => return self.reject("invalid-document"),
        };
        // Navegación observada por la extensión: lo pendiente muere
        // con el documento anterior; lo ya despachado queda incierto.
        self.delegate.on_document_changed();
        format!(
            "{{\"type\":\"delegate-document-changed\",\"documentId\":{}}}",
            json_string(&document_id)
        )
    }

    fn reject(&mut self, reason: &str) -> String {
        self.rejected += 1;
        format!(
            "{{\"type\":\"rejected\",\"reason\":{}}}",
            json_string(reason)
        )
    }
}

/// Valida un evento de la lista cerrada. Devuelve el motivo de rechazo.
fn validate_event(event: &Json) -> Result<(), &'static str> {
    let obj = event.as_object().ok_or("event-not-object")?;
    let kind = obj_get_str(obj, "kind").ok_or("missing-kind")?;
    match kind {
        "route" => {
            if !keys_subset(obj, &["kind", "pathname", "queryKeys", "hashRoute"]) {
                return Err("unexpected-event-keys");
            }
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
            if !keys_subset(obj, &["kind", "focused", "visibility"]) {
                return Err("unexpected-event-keys");
            }
            if obj_get_bool(obj, "focused").is_none() {
                return Err("invalid-focused");
            }
            match obj_get_str(obj, "visibility") {
                Some("visible") | Some("hidden") => Ok(()),
                _ => Err("invalid-visibility"),
            }
        }
        "control" => {
            if !keys_subset(obj, &["kind", "phase", "tag", "role"]) {
                return Err("unexpected-event-keys");
            }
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
            let reply = "{\"type\":\"rejected\",\"reason\":\"invalid-length\"}";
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

// ── JSON mínimo (objetos, arrays, strings, números, bool, null) ──

#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn as_object(&self) -> Option<&[(String, Json)]> {
        match self {
            Json::Obj(o) => Some(o),
            _ => None,
        }
    }
}

fn obj_get<'a>(obj: &'a [(String, Json)], key: &str) -> Option<&'a Json> {
    obj.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn obj_get_str<'a>(obj: &'a [(String, Json)], key: &str) -> Option<&'a str> {
    match obj_get(obj, key) {
        Some(Json::Str(s)) => Some(s.as_str()),
        _ => None,
    }
}

fn obj_get_bool(obj: &[(String, Json)], key: &str) -> Option<bool> {
    match obj_get(obj, key) {
        Some(Json::Bool(b)) => Some(*b),
        _ => None,
    }
}

fn obj_get_int(obj: &[(String, Json)], key: &str) -> Option<i64> {
    match obj_get(obj, key) {
        Some(Json::Num(n))
            if n.fract() == 0.0 && *n >= i64::MIN as f64 && *n <= i64::MAX as f64 =>
        {
            Some(*n as i64)
        }
        _ => None,
    }
}

fn obj_get_str_array(obj: &[(String, Json)], key: &str) -> Option<Vec<String>> {
    match obj_get(obj, key) {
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

fn keys_subset(obj: &[(String, Json)], allowed: &[&str]) -> bool {
    obj.iter().all(|(k, _)| allowed.contains(&k.as_str()))
}

pub fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_string_array(items: &[String]) -> String {
    let parts: Vec<String> = items.iter().map(|s| json_string(s)).collect();
    format!("[{}]", parts.join(","))
}

pub fn parse_json(text: &str) -> Result<Json, ()> {
    let bytes = text.as_bytes();
    let mut pos = 0usize;
    let value = parse_value(bytes, &mut pos, 0)?;
    skip_ws(bytes, &mut pos);
    if pos != bytes.len() {
        return Err(());
    }
    Ok(value)
}

fn skip_ws(b: &[u8], pos: &mut usize) {
    while *pos < b.len() && matches!(b[*pos], b' ' | b'\t' | b'\n' | b'\r') {
        *pos += 1;
    }
}

fn parse_value(b: &[u8], pos: &mut usize, depth: usize) -> Result<Json, ()> {
    if depth > 32 {
        return Err(());
    }
    skip_ws(b, pos);
    match b.get(*pos) {
        Some(b'{') => {
            *pos += 1;
            let mut obj = Vec::new();
            skip_ws(b, pos);
            if b.get(*pos) == Some(&b'}') {
                *pos += 1;
                return Ok(Json::Obj(obj));
            }
            loop {
                skip_ws(b, pos);
                let key = parse_string(b, pos)?;
                skip_ws(b, pos);
                if b.get(*pos) != Some(&b':') {
                    return Err(());
                }
                *pos += 1;
                let value = parse_value(b, pos, depth + 1)?;
                obj.push((key, value));
                skip_ws(b, pos);
                match b.get(*pos) {
                    Some(b',') => *pos += 1,
                    Some(b'}') => {
                        *pos += 1;
                        break;
                    }
                    _ => return Err(()),
                }
            }
            Ok(Json::Obj(obj))
        }
        Some(b'[') => {
            *pos += 1;
            let mut arr = Vec::new();
            skip_ws(b, pos);
            if b.get(*pos) == Some(&b']') {
                *pos += 1;
                return Ok(Json::Arr(arr));
            }
            loop {
                arr.push(parse_value(b, pos, depth + 1)?);
                skip_ws(b, pos);
                match b.get(*pos) {
                    Some(b',') => *pos += 1,
                    Some(b']') => {
                        *pos += 1;
                        break;
                    }
                    _ => return Err(()),
                }
            }
            Ok(Json::Arr(arr))
        }
        Some(b'"') => Ok(Json::Str(parse_string(b, pos)?)),
        Some(b't') => parse_lit(b, pos, "true", Json::Bool(true)),
        Some(b'f') => parse_lit(b, pos, "false", Json::Bool(false)),
        Some(b'n') => parse_lit(b, pos, "null", Json::Null),
        Some(c) if *c == b'-' || c.is_ascii_digit() => parse_number(b, pos),
        _ => Err(()),
    }
}

fn parse_lit(b: &[u8], pos: &mut usize, lit: &str, value: Json) -> Result<Json, ()> {
    if b[*pos..].starts_with(lit.as_bytes()) {
        *pos += lit.len();
        Ok(value)
    } else {
        Err(())
    }
}

fn parse_number(b: &[u8], pos: &mut usize) -> Result<Json, ()> {
    let start = *pos;
    if b.get(*pos) == Some(&b'-') {
        *pos += 1;
    }
    while *pos < b.len() && b[*pos].is_ascii_digit() {
        *pos += 1;
    }
    if b.get(*pos) == Some(&b'.') {
        *pos += 1;
        while *pos < b.len() && b[*pos].is_ascii_digit() {
            *pos += 1;
        }
    }
    if matches!(b.get(*pos), Some(b'e') | Some(b'E')) {
        *pos += 1;
        if matches!(b.get(*pos), Some(b'+') | Some(b'-')) {
            *pos += 1;
        }
        while *pos < b.len() && b[*pos].is_ascii_digit() {
            *pos += 1;
        }
    }
    let text = std::str::from_utf8(&b[start..*pos]).map_err(|_| ())?;
    text.parse::<f64>().map(Json::Num).map_err(|_| ())
}

fn parse_string(b: &[u8], pos: &mut usize) -> Result<String, ()> {
    if b.get(*pos) != Some(&b'"') {
        return Err(());
    }
    *pos += 1;
    let mut out = String::new();
    loop {
        let c = *b.get(*pos).ok_or(())?;
        match c {
            b'"' => {
                *pos += 1;
                return Ok(out);
            }
            b'\\' => {
                *pos += 1;
                let esc = *b.get(*pos).ok_or(())?;
                *pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let mut code = 0u32;
                        for _ in 0..4 {
                            let h = *b.get(*pos).ok_or(())?;
                            *pos += 1;
                            let digit = (h as char).to_digit(16).ok_or(())?;
                            code = code * 16 + digit;
                        }
                        // Los surrogates aislados no se aceptan: el
                        // protocolo solo necesita ASCII y rutas.
                        if (0xd800..0xe000).contains(&code) {
                            return Err(());
                        }
                        out.push(char::from_u32(code).ok_or(())?);
                    }
                    _ => return Err(()),
                }
            }
            0x00..=0x1f => return Err(()),
            _ => {
                // Copia un carácter UTF-8 completo.
                let rest = std::str::from_utf8(&b[*pos..]).map_err(|_| ())?;
                let ch = rest.chars().next().ok_or(())?;
                out.push(ch);
                *pos += ch.len_utf8();
            }
        }
    }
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
