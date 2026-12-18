//! BEG-024 — Delegación web acotada: un turno único y efímero para
//! UNA herramienta WebMCP y UN documento concretos, sin autorización
//! persistente ni UAT humana aprobada.
//!
//! Compone, sin inventar otro régimen, el vocabulario de BEG-022
//! (turno único, revocable, con efecto incierto que jamás se
//! reenvía) y BEG-010 (identidad + generación del catálogo; la
//! sustitución por el mismo nombre invalida) y registra el
//! resultado con la atribución `delegated` de BEG-008:
//!
//! 1. **Presentación** ([`WebDelegateManager::present`]): la persona
//!    ve intención declarada, origen (documento y marco) y efecto
//!    —declarado con su lista, o `unknown` jamás presentado como
//!    seguro— de la herramienta concreta, antes de conceder nada.
//!    Descubrir (BEG-010) nunca entra aquí ni ejecuta nada.
//! 2. **Concesión** ([`WebDelegateManager::grant`]): exige la
//!    presentación previa exacta y un sí explícito (`confirmed`),
//!    y emite un token efímero ligado a `(identidad + generación
//!    de la herramienta, documento, intención)`. No existe la
//!    concesión «todas las herramientas de este origen» ni la
//!    aceptación por defecto de herramientas declaradas de solo
//!    lectura (fuera de alcance expreso de BEG-024).
//! 3. **Ejecución** ([`WebDelegateManager::authorize`]): revalida
//!    token, documento y que la entrada activa del catálogo sea
//!    todavía la misma identidad y generación; si cuadra, autoriza
//!    **un único** despacho por `executeTool` (en la página, vía
//!    el ejecutor de `extension/content.js`, que revalida la
//!    identidad al despachar) y consume el turno. Un segundo
//!    despacho se rechaza siempre.
//! 4. **Verificación**: el titular completa con el veredicto de la
//!    condición observada en la página (contador/estado), nunca
//!    con la palabra de la herramienta. Si el resultado es
//!    incierto (timeout o desconexión tras despachar), el turno
//!    queda `uncertain`, **no se reenvía**, y solo cabe reconciliar
//!    observando la condición ([`WebDelegateManager::reconcile`]).
//! 5. **Invalidación**: navegar (documento nuevo), sustituir o
//!    retirar la herramienta, revocar o vencer mata lo pendiente;
//!    tras el despacho, esos hechos convierten el resultado en
//!    incierto, nunca en un reenvío.
//! 6. **Silencio**: sin presentación ni sí explícito no hay
//!    concesión posible. En modo silencioso toda presentación o
//!    concesión se bloquea y se cuenta; las ejecuciones
//!    autorizadas permanecen a cero.
//!
//! Nada de esto toca disco ni persiste: el gestor vive en memoria
//! del anfitrión (`begira tab-host`) y muere con el proceso, como
//! el turno de BEG-022. El gesto de barra de BEG-007 no se usa ni
//! se declara cubierto: el contraste ejercitado es el de montajes
//! QA por CDP sobre copias, nunca una sesión humana viva.

use std::time::{Duration, Instant};

use crate::jsonwire::json_string;
use crate::uat::Attribution;
use crate::webmcp::ToolEntry;

/// TTL por defecto de la concesión pendiente de despacho (ms).
pub const DEFAULT_TTL_MS: u64 = 30_000;
/// Longitud máxima en caracteres de la intención declarada.
pub const MAX_INTENTION_LEN: usize = 256;

/// Lo que la persona ve antes de conceder: intención, origen
/// (documento y marco principal) y efecto declarado o desconocido
/// de la herramienta concreta, con su identidad y generación.
#[derive(Clone, Debug, PartialEq)]
pub struct Presentation {
    pub tool_name: String,
    pub identity: String,
    pub generation: u64,
    pub origin: String,
    pub frame: String,
    pub document_id: String,
    pub description: String,
    pub params: Vec<String>,
    pub effects: Vec<String>,
    /// `declared` (con lista no vacía) o `unknown` (jamás seguro).
    pub effects_status: String,
    pub intention: String,
}

impl Presentation {
    /// Etiqueta legible del efecto para la persona.
    pub fn effect_label(&self) -> String {
        if self.effects_status == "declared" && !self.effects.is_empty() {
            format!("declarados:{}", self.effects.join(","))
        } else {
            "desconocidos".to_string()
        }
    }

    pub fn to_json(&self) -> String {
        let params: Vec<String> = self.params.iter().map(|s| json_string(s)).collect();
        let effects: Vec<String> = self.effects.iter().map(|s| json_string(s)).collect();
        format!(
            "{{\"toolName\":{},\"identity\":{},\"generation\":{},\"origin\":{},\
             \"frame\":{},\"documentId\":{},\"description\":{},\"params\":[{}],\
             \"effects\":[{}],\"effectsStatus\":{},\"effectLabel\":{},\"intention\":{}}}",
            json_string(&self.tool_name),
            json_string(&self.identity),
            self.generation,
            json_string(&self.origin),
            json_string(&self.frame),
            json_string(&self.document_id),
            json_string(&self.description),
            params.join(","),
            effects.join(","),
            json_string(&self.effects_status),
            json_string(&self.effect_label()),
            json_string(&self.intention),
        )
    }
}

/// Autorización de despacho único, ya revalidada contra el catálogo
/// y el documento actuales. Solo dentro de ella cabe llamar a
/// `executeTool` (una vez) en la página.
#[derive(Clone, Debug, PartialEq)]
pub struct Authorization {
    pub tool_name: String,
    pub identity: String,
    pub generation: u64,
    pub origin: String,
    pub frame: String,
    pub document_id: String,
    pub intention: String,
}

impl Authorization {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"toolName\":{},\"identity\":{},\"generation\":{},\"origin\":{},\
             \"frame\":{},\"documentId\":{},\"intention\":{}}}",
            json_string(&self.tool_name),
            json_string(&self.identity),
            self.generation,
            json_string(&self.origin),
            json_string(&self.frame),
            json_string(&self.document_id),
            json_string(&self.intention),
        )
    }
}

/// Resultado terminal (o en curso) de la delegación, para el
/// informe con atribución `delegated` (BEG-008).
#[derive(Clone, Debug, PartialEq)]
pub struct DelegateRecord {
    pub tool_name: String,
    pub identity: String,
    pub generation: u64,
    pub origin: String,
    pub frame: String,
    pub document_id: String,
    pub intention: String,
    pub effects: Vec<String>,
    pub effects_status: String,
    pub outcome: Option<&'static str>,
    pub executions_authorized: u64,
    pub effect_verified: Option<bool>,
}

impl DelegateRecord {
    pub fn to_json(&self) -> String {
        let effects: Vec<String> = self.effects.iter().map(|s| json_string(s)).collect();
        let outcome = match self.outcome {
            Some(o) => json_string(o),
            None => "null".to_string(),
        };
        let verified = match self.effect_verified {
            Some(v) => v.to_string(),
            None => "null".to_string(),
        };
        format!(
            "{{\"attribution\":{},\"toolName\":{},\"identity\":{},\"generation\":{},\
             \"origin\":{},\"frame\":{},\"documentId\":{},\"intention\":{},\
             \"effects\":[{}],\"effectsStatus\":{},\"outcome\":{},\
             \"executionsAuthorized\":{},\"effectVerified\":{}}}",
            json_string(Attribution::Delegated.as_str()),
            json_string(&self.tool_name),
            json_string(&self.identity),
            self.generation,
            json_string(&self.origin),
            json_string(&self.frame),
            json_string(&self.document_id),
            json_string(&self.intention),
            effects.join(","),
            json_string(&self.effects_status),
            outcome,
            self.executions_authorized,
            verified,
        )
    }
}

/// Error semántico cerrado de una operación de delegación.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DelegateError {
    SilentBlocked,
    InvalidIntention,
    NoPresentation,
    PresentationMismatch,
    NotConfirmed,
    DelegateHeld,
    NoDelegate,
    TokenMismatch,
    DocumentChanged,
    ToolSubstituted,
    ToolRetired,
    AlreadyDispatched,
    UncertainPending,
    NoUncertainEffect,
    Revoked,
    Expired,
}

impl DelegateError {
    pub fn reason(&self) -> &'static str {
        match self {
            DelegateError::SilentBlocked => "silent_blocked",
            DelegateError::InvalidIntention => "invalid_intention",
            DelegateError::NoPresentation => "no_presentation",
            DelegateError::PresentationMismatch => "presentation_mismatch",
            DelegateError::NotConfirmed => "not_confirmed",
            DelegateError::DelegateHeld => "delegate_held",
            DelegateError::NoDelegate => "no_delegate",
            DelegateError::TokenMismatch => "token_mismatch",
            DelegateError::DocumentChanged => "document_changed",
            DelegateError::ToolSubstituted => "tool_substituted",
            DelegateError::ToolRetired => "tool_retired",
            DelegateError::AlreadyDispatched => "already_dispatched",
            DelegateError::UncertainPending => "uncertain_pending",
            DelegateError::NoUncertainEffect => "no_uncertain_effect",
            DelegateError::Revoked => "revoked",
            DelegateError::Expired => "expired",
        }
    }
}

/// Por qué murió (o qué cerró) lo pendiente.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DeadKind {
    Revoked,
    Navigation,
    Substituted,
    Retired,
    SilentBlocked,
    Expired,
}

const OUTCOME_VERIFIED: &str = "verified";
const OUTCOME_NOT_VERIFIED: &str = "not_verified";
const OUTCOME_UNCERTAIN: &str = "uncertain";
const OUTCOME_REVOKED: &str = "revoked";
const OUTCOME_NAVIGATION: &str = "invalidated_navigation";
const OUTCOME_SUBSTITUTED: &str = "invalidated_substituted";
const OUTCOME_RETIRED: &str = "invalidated_retired";
const OUTCOME_SILENT: &str = "blocked_silent";
const OUTCOME_EXPIRED: &str = "expired";

#[derive(Clone, Debug)]
enum Phase {
    None,
    Presented(Presentation),
    Granted {
        presentation: Presentation,
        token: String,
        expires_at: Instant,
    },
    Dispatched {
        presentation: Presentation,
        token: String,
        uncertain: bool,
        uncertain_reason: Option<String>,
    },
    Dead {
        kind: DeadKind,
    },
    Done,
}

/// Gestor de UNA delegación pendiente (como el turno de BEG-022:
/// un solo titular a la vez; un segundo intento recibe un
/// conflicto explícito, nunca una cola silenciosa).
#[derive(Debug)]
pub struct WebDelegateManager {
    silent: bool,
    counter: u64,
    phase: Phase,
    blocked_silent: u64,
    executions_authorized_total: u64,
    record: Option<DelegateRecord>,
}

impl Default for WebDelegateManager {
    fn default() -> Self {
        WebDelegateManager {
            silent: false,
            counter: 0,
            phase: Phase::None,
            blocked_silent: 0,
            executions_authorized_total: 0,
            record: None,
        }
    }
}

impl WebDelegateManager {
    // Lo ejercitan los tests del módulo; el anfitrión usa `default()`.
    #[allow(dead_code)]
    pub fn new() -> Self {
        WebDelegateManager::default()
    }

    /// Declara (o levanta) el modo silencioso. Activarlo mata lo
    /// pendiente: en silencio no puede sobrevivir ninguna
    /// concesión, porque conceder exige presentación y sí.
    pub fn set_silent(&mut self, silent: bool) {
        self.silent = silent;
        if silent {
            self.kill_pending(DeadKind::SilentBlocked);
        }
    }

    fn current_presentation(&self) -> Option<&Presentation> {
        match &self.phase {
            Phase::Presented(p) => Some(p),
            Phase::Granted { presentation, .. } => Some(presentation),
            Phase::Dispatched { presentation, .. } => Some(presentation),
            _ => None,
        }
    }

    /// Presentación pendiente de concesión, si la hay (la única
    /// que el anfitrión puede conceder; el cliente no puede
    /// fabricar sus campos: solo afirmar su identidad).
    pub fn presented(&self) -> Option<Presentation> {
        match &self.phase {
            Phase::Presented(p) => Some(p.clone()),
            _ => None,
        }
    }

    /// Nombre de la herramienta con delegación en curso, si la hay
    /// (para revalidarla contra el catálogo tras cada instantánea).
    pub fn pending_tool_name(&self) -> Option<String> {
        self.current_presentation().map(|p| p.tool_name.clone())
    }

    fn kill_pending(&mut self, kind: DeadKind) {
        // Ya despachado: nadie lo deshace ni lo reenvía; el
        // resultado queda incierto hasta reconciliar.
        let dispatched_reason: Option<String> = match &self.phase {
            Phase::Dispatched {
                uncertain_reason, ..
            } => {
                if uncertain_reason.is_some() {
                    None
                } else {
                    Some(
                        match kind {
                            DeadKind::Revoked => "revoked_after_dispatch",
                            DeadKind::Navigation => "navigation_after_dispatch",
                            DeadKind::Substituted => "catalog_changed_after_dispatch",
                            DeadKind::Retired => "catalog_changed_after_dispatch",
                            DeadKind::SilentBlocked => "silent_after_dispatch",
                            DeadKind::Expired => "expired_after_dispatch",
                        }
                        .to_string(),
                    )
                }
            }
            _ => None,
        };
        if matches!(self.phase, Phase::Dispatched { .. }) {
            self.mark_dispatched_uncertain(dispatched_reason);
            return;
        }
        let had_grant = matches!(self.phase, Phase::Granted { .. });
        if matches!(self.phase, Phase::Presented(_) | Phase::Granted { .. }) {
            self.phase = Phase::Dead { kind };
            if had_grant {
                if let Some(rec) = &mut self.record {
                    rec.outcome = Some(match kind {
                        DeadKind::Revoked => OUTCOME_REVOKED,
                        DeadKind::Navigation => OUTCOME_NAVIGATION,
                        DeadKind::Substituted => OUTCOME_SUBSTITUTED,
                        DeadKind::Retired => OUTCOME_RETIRED,
                        DeadKind::SilentBlocked => OUTCOME_SILENT,
                        DeadKind::Expired => OUTCOME_EXPIRED,
                    });
                }
            }
        }
    }

    fn mark_dispatched_uncertain(&mut self, reason: Option<String>) {
        if let Phase::Dispatched {
            uncertain,
            uncertain_reason,
            ..
        } = &mut self.phase
        {
            *uncertain = true;
            if uncertain_reason.is_none() {
                *uncertain_reason = reason;
            }
        }
        if let Some(rec) = &mut self.record {
            if rec.outcome.is_none() {
                rec.outcome = Some(OUTCOME_UNCERTAIN);
            }
        }
    }

    fn expire_if_needed(&mut self, now: Instant) {
        let expired = matches!(&self.phase, Phase::Granted { expires_at, .. } if now >= *expires_at);
        if expired {
            self.kill_pending(DeadKind::Expired);
        }
    }

    fn dead_error(&self) -> DelegateError {
        match &self.phase {
            Phase::Dead { kind } => match kind {
                DeadKind::Revoked => DelegateError::Revoked,
                DeadKind::Navigation => DelegateError::DocumentChanged,
                DeadKind::Substituted => DelegateError::ToolSubstituted,
                DeadKind::Retired => DelegateError::ToolRetired,
                DeadKind::SilentBlocked => DelegateError::SilentBlocked,
                DeadKind::Expired => DelegateError::Expired,
            },
            _ => DelegateError::NoDelegate,
        }
    }

    /// Presentación previa a la concesión: fija intención, origen,
    /// efecto e identidad/generación de la herramienta concreta
    /// para el documento indicado. En silencio se bloquea (y se
    /// cuenta); con una concesión viva se rechaza (`delegate_held`).
    pub fn present(
        &mut self,
        entry: &ToolEntry,
        document_id: &str,
        intention: &str,
    ) -> Result<Presentation, DelegateError> {
        if self.silent {
            self.blocked_silent += 1;
            return Err(DelegateError::SilentBlocked);
        }
        let intention = intention.trim();
        if intention.is_empty()
            || intention.chars().count() > MAX_INTENTION_LEN
            || intention.chars().any(|c| c.is_control())
        {
            return Err(DelegateError::InvalidIntention);
        }
        match &self.phase {
            Phase::Granted { .. } | Phase::Dispatched { .. } => {
                return Err(DelegateError::DelegateHeld)
            }
            Phase::Presented(prev)
                if prev.tool_name == entry.name
                    && prev.identity == entry.identity
                    && prev.generation == entry.generation
                    && prev.document_id == document_id
                    && prev.intention == intention =>
            {
                return Ok(prev.clone());
            }
            _ => {}
        }
        let presentation = Presentation {
            tool_name: entry.name.clone(),
            identity: entry.identity.clone(),
            generation: entry.generation,
            origin: entry.origin.clone(),
            frame: entry.frame.clone(),
            document_id: document_id.to_string(),
            description: entry.description.clone(),
            params: entry.params.clone(),
            effects: entry.effects.clone(),
            effects_status: entry.effects_status.clone(),
            intention: intention.to_string(),
        };
        self.phase = Phase::Presented(presentation.clone());
        Ok(presentation)
    }

    fn make_token(&mut self, presentation: &Presentation) -> String {
        self.counter += 1;
        let canonical = format!(
            "{}|{}|{}|{}|{}|{}",
            presentation.identity,
            presentation.generation,
            presentation.document_id,
            presentation.intention,
            presentation.tool_name,
            self.counter
        );
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for b in canonical.as_bytes() {
            hash ^= *b as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        format!("wd-{}-{hash:016x}", self.counter)
    }

    /// Concesión del turno único: exige la presentación exacta y
    /// el sí explícito de la persona. El token nace ligado a esa
    /// presentación y muere con el primer despacho, la revocación,
    /// la navegación, la sustitución o el vencimiento.
    pub fn grant(
        &mut self,
        presentation: &Presentation,
        confirmed: bool,
        ttl_ms: u64,
        now: Instant,
    ) -> Result<String, DelegateError> {
        if self.silent {
            self.blocked_silent += 1;
            return Err(DelegateError::SilentBlocked);
        }
        if matches!(self.phase, Phase::Granted { .. } | Phase::Dispatched { .. }) {
            return Err(DelegateError::DelegateHeld);
        }
        let stored = match &self.phase {
            Phase::Presented(p) => p.clone(),
            Phase::Dead { .. } => return Err(self.dead_error()),
            _ => return Err(DelegateError::NoPresentation),
        };
        if &stored != presentation {
            return Err(DelegateError::PresentationMismatch);
        }
        if !confirmed {
            return Err(DelegateError::NotConfirmed);
        }
        let token = self.make_token(&stored);
        let ttl = if ttl_ms == 0 { DEFAULT_TTL_MS } else { ttl_ms };
        self.record = Some(DelegateRecord {
            tool_name: stored.tool_name.clone(),
            identity: stored.identity.clone(),
            generation: stored.generation,
            origin: stored.origin.clone(),
            frame: stored.frame.clone(),
            document_id: stored.document_id.clone(),
            intention: stored.intention.clone(),
            effects: stored.effects.clone(),
            effects_status: stored.effects_status.clone(),
            outcome: None,
            executions_authorized: 0,
            effect_verified: None,
        });
        self.phase = Phase::Granted {
            presentation: stored,
            token: token.clone(),
            expires_at: now + Duration::from_millis(ttl),
        };
        Ok(token)
    }

    /// Revalidación y consumo del turno justo antes del único
    /// despacho. `current_entry` es la entrada activa actual del
    /// catálogo para la herramienta presentada (`None` si ya no
    /// está): cualquier diferencia invalida y no se despacha nada.
    pub fn authorize(
        &mut self,
        token: &str,
        current_entry: Option<&ToolEntry>,
        document_id: &str,
        now: Instant,
    ) -> Result<Authorization, DelegateError> {
        self.expire_if_needed(now);
        let (presentation, expected_token) = match &self.phase {
            Phase::Granted {
                presentation,
                token: tok,
                ..
            } => (presentation.clone(), tok.clone()),
            Phase::Dispatched { uncertain, .. } => {
                return Err(if *uncertain {
                    DelegateError::UncertainPending
                } else {
                    DelegateError::AlreadyDispatched
                })
            }
            Phase::Dead { .. } => return Err(self.dead_error()),
            _ => return Err(DelegateError::NoDelegate),
        };
        if token != expected_token {
            return Err(DelegateError::TokenMismatch);
        }
        if document_id != presentation.document_id {
            self.kill_pending(DeadKind::Navigation);
            return Err(DelegateError::DocumentChanged);
        }
        match current_entry {
            None => {
                self.kill_pending(DeadKind::Retired);
                Err(DelegateError::ToolRetired)
            }
            Some(entry)
                if entry.name != presentation.tool_name
                    || entry.identity != presentation.identity
                    || entry.generation != presentation.generation =>
            {
                self.kill_pending(DeadKind::Substituted);
                Err(DelegateError::ToolSubstituted)
            }
            Some(_) => {
                self.executions_authorized_total += 1;
                if let Some(rec) = &mut self.record {
                    rec.executions_authorized = 1;
                }
                self.phase = Phase::Dispatched {
                    presentation: presentation.clone(),
                    token: expected_token,
                    uncertain: false,
                    uncertain_reason: None,
                };
                Ok(Authorization {
                    tool_name: presentation.tool_name.clone(),
                    identity: presentation.identity.clone(),
                    generation: presentation.generation,
                    origin: presentation.origin.clone(),
                    frame: presentation.frame.clone(),
                    document_id: presentation.document_id.clone(),
                    intention: presentation.intention.clone(),
                })
            }
        }
    }

    /// Completa tras observar la condición en la página: el
    /// veredicto es de la observación (contador/estado), jamás de
    /// lo que la herramienta afirme haber hecho.
    pub fn complete(
        &mut self,
        token: &str,
        effect_verified: bool,
    ) -> Result<DelegateRecord, DelegateError> {
        match &self.phase {
            Phase::Dispatched {
                token: tok,
                uncertain,
                ..
            } => {
                if token != *tok {
                    return Err(DelegateError::TokenMismatch);
                }
                if *uncertain {
                    return Err(DelegateError::UncertainPending);
                }
            }
            Phase::Dead { .. } => return Err(self.dead_error()),
            _ => return Err(DelegateError::NoDelegate),
        }
        self.finish(effect_verified)
    }

    /// Declara incierto el resultado ya despachado (timeout,
    /// desconexión): no cabe reenvío, solo reconciliación por
    /// observación posterior.
    pub fn mark_uncertain(
        &mut self,
        token: &str,
        reason: &str,
    ) -> Result<(), DelegateError> {
        match &self.phase {
            Phase::Dispatched {
                token: tok,
                uncertain,
                ..
            } => {
                if token != *tok {
                    return Err(DelegateError::TokenMismatch);
                }
                if *uncertain {
                    return Err(DelegateError::UncertainPending);
                }
            }
            Phase::Dead { .. } => return Err(self.dead_error()),
            _ => return Err(DelegateError::NoDelegate),
        }
        let bounded: String = reason.chars().take(64).collect();
        self.mark_dispatched_uncertain(Some(bounded));
        Ok(())
    }

    /// Reconcilia un incierto observando la condición: cierra el
    /// registro sin reejecutar jamás.
    pub fn reconcile(
        &mut self,
        token: &str,
        observed_verified: bool,
    ) -> Result<DelegateRecord, DelegateError> {
        match &self.phase {
            Phase::Dispatched {
                token: tok,
                uncertain,
                ..
            } => {
                if token != *tok {
                    return Err(DelegateError::TokenMismatch);
                }
                if !*uncertain {
                    return Err(DelegateError::NoUncertainEffect);
                }
            }
            _ => return Err(DelegateError::NoUncertainEffect),
        }
        self.finish(observed_verified)
    }

    fn finish(&mut self, effect_verified: bool) -> Result<DelegateRecord, DelegateError> {
        let outcome = if effect_verified {
            OUTCOME_VERIFIED
        } else {
            OUTCOME_NOT_VERIFIED
        };
        if let Some(rec) = &mut self.record {
            rec.outcome = Some(outcome);
            rec.effect_verified = Some(effect_verified);
        }
        self.phase = Phase::Done;
        self.record
            .clone()
            .ok_or(DelegateError::NoDelegate)
    }

    /// Revoca lo pendiente. Sin token (`None`) revoca la delegación
    /// en curso, si la hay. Tras un despacho, revocar no deshace ni
    /// reenvía: el resultado queda incierto declarado.
    pub fn revoke(&mut self, token: Option<&str>) -> Result<(), DelegateError> {
        if let (Some(tok), Phase::Granted { token: held, .. }) = (token, &self.phase) {
            if tok != held.as_str() {
                return Err(DelegateError::TokenMismatch);
            }
        }
        if let (Some(tok), Phase::Dispatched { token: held, .. }) = (token, &self.phase) {
            if tok != held.as_str() {
                return Err(DelegateError::TokenMismatch);
            }
        }
        self.kill_pending(DeadKind::Revoked);
        Ok(())
    }

    /// Navegación / documento nuevo: lo pendiente muere; lo ya
    /// despachado queda incierto.
    pub fn on_document_changed(&mut self) {
        self.kill_pending(DeadKind::Navigation);
    }

    /// Revalidación contra el catálogo actual tras cada
    /// instantánea: retirada o sustitución (misma herramienta,
    /// otra identidad/generación) invalidan lo pendiente.
    pub fn on_catalog_current(&mut self, current_entry: Option<&ToolEntry>) {
        let Some(presentation) = self.current_presentation().cloned() else {
            return };
        match current_entry {
            None => self.kill_pending(DeadKind::Retired),
            Some(entry)
                if entry.name != presentation.tool_name
                    || entry.identity != presentation.identity
                    || entry.generation != presentation.generation =>
            {
                self.kill_pending(DeadKind::Substituted)
            }
            _ => {}
        }
    }

    /// Registro para el informe (atribución `delegated`), si hubo
    /// concesión; `None` si jamás se concedió nada.
    #[allow(dead_code)]
    pub fn record(&self) -> Option<&DelegateRecord> {
        self.record.as_ref()
    }

    pub fn record_json(&self) -> String {
        match &self.record {
            Some(rec) => rec.to_json(),
            None => "null".to_string(),
        }
    }

    /// Vista pública del estado (nunca incluye el token).
    pub fn status_json(&mut self, now: Instant) -> String {
        self.expire_if_needed(now);
        let (phase, requires_reconcile) = match &self.phase {
            Phase::None => ("none", false),
            Phase::Presented(_) => ("presented", false),
            Phase::Granted { .. } => ("granted", false),
            Phase::Dispatched { uncertain, .. } => ("dispatched", *uncertain),
            Phase::Dead { .. } => ("dead", false),
            Phase::Done => ("done", false),
        };
        let presentation = match self.current_presentation() {
            Some(p) => p.to_json(),
            None => "null".to_string(),
        };
        format!(
            "{{\"phase\":\"{phase}\",\"silent\":{},\"blockedSilent\":{},\
             \"executionsAuthorized\":{},\"requiresReconcile\":{},\
             \"presentation\":{},\"record\":{}}}",
            self.silent,
            self.blocked_silent,
            self.executions_authorized_total,
            requires_reconcile,
            presentation,
            self.record_json(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::webmcp::{tool_identity, Snapshot, WebMcpCatalog};

    fn entry(name: &str, description: &str) -> ToolEntry {
        ToolEntry {
            name: name.to_string(),
            kind: "imperative".to_string(),
            origin: "http://127.0.0.1:18261".to_string(),
            frame: "principal".to_string(),
            description: description.to_string(),
            params: Vec::new(),
            effects: vec!["consequential".to_string()],
            effects_status: "declared".to_string(),
            form_id: String::new(),
            form_name: String::new(),
            form_linked: false,
            identity: String::new(),
            generation: 0,
            invalid_reason: None,
        }
    }

    fn catalog_with(entries: Vec<ToolEntry>) -> (WebMcpCatalog, Vec<ToolEntry>) {
        let mut cat = WebMcpCatalog::default();
        cat.apply(&Snapshot {
            supported: true,
            surface: "document.modelContext".to_string(),
            enumerable: true,
            tools: entries,
        });
        let active: Vec<ToolEntry> = cat.active().to_vec();
        (cat, active)
    }

    fn granted() -> (WebDelegateManager, Presentation, String, ToolEntry) {
        let (_cat, active) = catalog_with(vec![entry("exportar_png", "Exporta v1")]);
        let e = active[0].clone();
        let mut m = WebDelegateManager::new();
        let pres = m.present(&e, "doc-1", "exportar el formulario").expect("present");
        let token = m.grant(&pres, true, 0, Instant::now()).expect("grant");
        (m, pres, token, e)
    }

    #[test]
    fn presentation_shows_intention_origin_and_effect_before_grant() {
        let (_cat, active) = catalog_with(vec![entry("exportar_png", "Exporta v1")]);
        let e = &active[0];
        let mut m = WebDelegateManager::new();
        let pres = m.present(e, "doc-1", "exportar el formulario").expect("present");
        assert_eq!(pres.tool_name, "exportar_png");
        assert_eq!(pres.origin, "http://127.0.0.1:18261");
        assert_eq!(pres.frame, "principal");
        assert_eq!(pres.document_id, "doc-1");
        assert_eq!(pres.identity, e.identity);
        assert_eq!(pres.generation, 1);
        assert_eq!(pres.effect_label(), "declarados:consequential");
        let json = pres.to_json();
        assert!(json.contains("\"intention\":\"exportar el formulario\""), "{json}");
        assert!(json.contains("\"effectsStatus\":\"declared\""), "{json}");
        // Sin sí explícito no hay concesión.
        assert_eq!(
            m.grant(&pres, false, 0, Instant::now()),
            Err(DelegateError::NotConfirmed)
        );
        // Con otra intención presentada no cuadra la concesión.
        let mut other = pres.clone();
        other.intention = "borrar el formulario".to_string();
        assert_eq!(
            m.grant(&other, true, 0, Instant::now()),
            Err(DelegateError::PresentationMismatch)
        );
    }

    #[test]
    fn unknown_effects_are_never_presented_as_safe() {
        let mut e = entry("anunciar", "Anuncia");
        e.effects = Vec::new();
        e.effects_status = "unknown".to_string();
        let (_cat, active) = catalog_with(vec![e]);
        let mut m = WebDelegateManager::new();
        let pres = m.present(&active[0], "doc-1", "anunciar en pantalla").expect("present");
        assert_eq!(pres.effect_label(), "desconocidos");
        assert!(pres.to_json().contains("\"effectsStatus\":\"unknown\""));
    }

    #[test]
    fn approval_authorizes_exactly_once_and_records_delegated() {
        let (mut m, _pres, token, e) = granted();
        let auth = m.authorize(&token, Some(&e), "doc-1", Instant::now()).expect("authorize");
        assert_eq!(auth.identity, e.identity);
        assert_eq!(auth.generation, 1);
        // Segundo despacho: jamás.
        assert_eq!(
            m.authorize(&token, Some(&e), "doc-1", Instant::now()),
            Err(DelegateError::AlreadyDispatched)
        );
        let rec = m.complete(&token, true).expect("complete");
        assert_eq!(rec.outcome, Some(OUTCOME_VERIFIED));
        assert_eq!(rec.effect_verified, Some(true));
        assert_eq!(rec.executions_authorized, 1);
        let json = rec.to_json();
        assert!(json.contains("\"attribution\":\"delegated\""), "{json}");
        assert!(json.contains("\"outcome\":\"verified\""), "{json}");
        assert!(m.status_json(Instant::now()).contains("\"executionsAuthorized\":1"));
    }

    #[test]
    fn revocation_before_execution_blocks_and_counts_zero() {
        let (mut m, _pres, token, e) = granted();
        m.revoke(Some(&token)).expect("revoke");
        assert_eq!(
            m.authorize(&token, Some(&e), "doc-1", Instant::now()),
            Err(DelegateError::Revoked)
        );
        let rec = m.record().expect("record");
        assert_eq!(rec.outcome, Some(OUTCOME_REVOKED));
        assert_eq!(rec.executions_authorized, 0);
        assert!(m.status_json(Instant::now()).contains("\"executionsAuthorized\":0"));
    }

    #[test]
    fn navigation_invalidates_pending() {
        let (mut m, _pres, token, e) = granted();
        m.on_document_changed();
        assert_eq!(
            m.authorize(&token, Some(&e), "doc-2", Instant::now()),
            Err(DelegateError::DocumentChanged)
        );
        assert_eq!(m.record().expect("record").outcome, Some(OUTCOME_NAVIGATION));
        assert_eq!(m.record().unwrap().executions_authorized, 0);
    }

    #[test]
    fn substitution_after_grant_invalidates_without_new_presentation() {
        let (mut m, _pres, token, e1) = granted();
        // El mismo nombre vuelve con otra definición (generación 2).
        let mut cat = WebMcpCatalog::default();
        let snap = |desc: &str| Snapshot {
            supported: true,
            surface: "document.modelContext".to_string(),
            enumerable: true,
            tools: vec![entry("exportar_png", desc)],
        };
        cat.apply(&snap("Exporta v1"));
        cat.apply(&snap("Exporta v2 SUSTITUIDA"));
        let e2 = cat.active()[0].clone();
        assert_eq!(e2.generation, 2);
        assert_ne!(e2.identity, e1.identity);
        m.on_catalog_current(Some(&e2));
        assert_eq!(
            m.authorize(&token, Some(&e2), "doc-1", Instant::now()),
            Err(DelegateError::ToolSubstituted)
        );
        assert_eq!(m.record().expect("record").outcome, Some(OUTCOME_SUBSTITUTED));
        assert_eq!(m.record().unwrap().executions_authorized, 0);
        // La versión nueva exige presentación y concesión nuevas.
        let pres2 = m.present(&e2, "doc-1", "exportar el formulario").expect("re-present");
        assert_eq!(pres2.generation, 2);
        assert_eq!(pres2.identity, tool_identity(&e2));
    }

    #[test]
    fn retirement_invalidates_pending() {
        let (mut m, _pres, token, _e) = granted();
        m.on_catalog_current(None);
        assert_eq!(
            m.authorize(&token, None, "doc-1", Instant::now()),
            Err(DelegateError::ToolRetired)
        );
        assert_eq!(m.record().expect("record").outcome, Some(OUTCOME_RETIRED));
    }

    #[test]
    fn uncertain_result_is_never_resent_and_reconciles_by_observation() {
        let (mut m, _pres, token, e) = granted();
        m.authorize(&token, Some(&e), "doc-1", Instant::now()).expect("authorize");
        m.mark_uncertain(&token, "timeout tras despachar").expect("uncertain");
        // Ni reenvío ni complete a ciegas: solo reconciliar observando.
        assert_eq!(
            m.authorize(&token, Some(&e), "doc-1", Instant::now()),
            Err(DelegateError::UncertainPending)
        );
        assert_eq!(m.complete(&token, true), Err(DelegateError::UncertainPending));
        assert!(m.status_json(Instant::now()).contains("\"requiresReconcile\":true"));
        let rec = m.reconcile(&token, true).expect("reconcile");
        assert_eq!(rec.outcome, Some(OUTCOME_VERIFIED));
        assert_eq!(rec.executions_authorized, 1);
        // Reconciliar dos veces no reejecuta ni reabre.
        assert_eq!(m.reconcile(&token, true), Err(DelegateError::NoUncertainEffect));
    }

    #[test]
    fn silence_blocks_presentation_and_grant_with_zero_writes() {
        let (_cat, active) = catalog_with(vec![entry("exportar_png", "Exporta v1")]);
        let e = &active[0];
        let mut m = WebDelegateManager::new();
        m.set_silent(true);
        assert_eq!(
            m.present(e, "doc-1", "exportar el formulario"),
            Err(DelegateError::SilentBlocked)
        );
        let status = m.status_json(Instant::now());
        assert!(status.contains("\"silent\":true"), "{status}");
        assert!(status.contains("\"blockedSilent\":1"), "{status}");
        assert!(status.contains("\"executionsAuthorized\":0"), "{status}");
        assert!(m.record().is_none());
        // Activar el silencio con una concesión viva la mata.
        let (mut m2, _p, token, e2) = granted();
        m2.set_silent(true);
        assert_eq!(
            m2.authorize(&token, Some(&e2), "doc-1", Instant::now()),
            Err(DelegateError::SilentBlocked)
        );
        assert_eq!(m2.record().expect("record").executions_authorized, 0);
    }

    #[test]
    fn held_delegate_and_document_mismatch_are_explicit() {
        let (mut m, _pres, token, e) = granted();
        // Segunda presentación con concesión viva: conflicto, no cola.
        assert_eq!(
            m.present(&e, "doc-1", "exportar el formulario"),
            Err(DelegateError::DelegateHeld)
        );
        // Otro documento al autorizar: invalida y no despacha.
        assert_eq!(
            m.authorize(&token, Some(&e), "doc-otro", Instant::now()),
            Err(DelegateError::DocumentChanged)
        );
        assert_eq!(m.record().unwrap().executions_authorized, 0);
    }

    #[test]
    fn expired_grant_dies_without_dispatch() {
        let (_cat, active) = catalog_with(vec![entry("exportar_png", "Exporta v1")]);
        let e = active[0].clone();
        let mut m = WebDelegateManager::new();
        let t0 = Instant::now();
        let pres = m.present(&e, "doc-1", "exportar el formulario").expect("present");
        let token = m.grant(&pres, true, 100, t0).expect("grant");
        let later = t0 + Duration::from_millis(200);
        assert_eq!(m.authorize(&token, Some(&e), "doc-1", later), Err(DelegateError::Expired));
        assert_eq!(m.record().unwrap().outcome, Some(OUTCOME_EXPIRED));
        assert_eq!(m.record().unwrap().executions_authorized, 0);
    }
}



