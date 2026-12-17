//! Turno de escritura único y revocable (BEG-022): el **único** camino
//! para enviar teclas a la PTY de una sesión.
//!
//! Modelo: un arriendo (*lease*) único y caducable ligado a
//! `(destino, acción prevista, revisión de pantalla, vencimiento,
//! generación)`. Antes de **cada** efecto el supervisor revalida los
//! cinco (más el token del titular y la ausencia de un efecto incierto
//! sin reconciliar); si algo no cuadra no se envía nada. Un segundo
//! escritor recibe un conflicto explícito (`turn_held`), nunca una
//! cola silenciosa.
//!
//! - **Concesión** (`POST /turn/grant`): exige la revisión observada
//!   por el solicitante (debe ser la actual) y captura el grupo de
//!   procesos en primer plano de la PTY (`tcgetpgrp`, ver `pty.rs`).
//!   El token solo lo conoce el titular y solo viaja en la respuesta
//!   de concesión. La acción prevista es un identificador declarado
//!   de antemano: todo efecto posterior debe presentarlo; el
//!   supervisor no juzga si las teclas «convienen» a la etiqueta (la
//!   revisión humana es la etiqueta + la pantalla).
//! - **Efecto** (`POST /turn/effect`): revalida generación, token,
//!   destino, acción, secuencia, revisión (igualdad exacta con la
//!   generación actual de pantalla: el titular relee `/screen`
//!   inmediatamente antes de enviar) y primer plano (igualdad con el
//!   capturado al conceder; si cambió, no se envía y el turno muere).
//!   Una escritura correcta deja el efecto en estado **incierto**
//!   hasta que el titular lo reconcilia observando la pantalla:
//!   repetir la misma petición (respuesta perdida) es una consulta
//!   idempotente que **no** reenvía teclas, y un efecto nuevo con un
//!   incierto pendiente se rechaza.
//! - **Reconciliación** (`POST /turn/reconcile`): `applied` (lo
//!   observé en pantalla) desbloquea el siguiente efecto;
//!   `not_applied` devuelve el turno: repetir exige un arriendo
//!   nuevo, nunca un reenvío a ciegas del anterior.
//! - **Devolución/revocación**: volver o revocar (intervención
//!   humana, o revocación de la sesión) cancela lo no enviado y
//!   sube la generación; una orden ya enviada termina (nadie la
//!   interrumpe ni la deshace) y el resto del turno muere con ella.
//! - **Vencimiento**: perezoso (al conceder, consultar, actuar o
//!   reconciliar); al vencer, el turno se devuelve solo.
//!
//! Nada de esto toca disco: el contenido de las teclas nunca entra
//! en la evidencia (BEG-005 guarda solo metadatos: generación,
//! secuencia, longitud y veredictos) y la vista sigue sin exponer
//! entradas, como hasta ahora.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Longitud máxima en bytes de un efecto (teclas de una acción).
pub const MAX_PAYLOAD_LEN: usize = 512;
/// TTL mínimo y máximo de un arriendo (ms).
pub const MIN_TTL_MS: u64 = 100;
pub const MAX_TTL_MS: u64 = 600_000;
/// TTL por defecto (ms).
pub const DEFAULT_TTL_MS: u64 = 30_000;

/// Vista pública del estado del turno (nunca incluye el token ni el
/// contenido de efecto alguno).
pub enum StatusView {
    None {
        destination: String,
        generation: u64,
    },
    Dead {
        destination: String,
        generation: u64,
        reason: DeadReason,
    },
    Active {
        destination: String,
        generation: u64,
        holder: String,
        action: String,
        granted_rev: u64,
        screen_rev: u64,
        fg_pgrp: i32,
        expires_in_ms: u64,
        next_seq: u64,
        effects_sent: u64,
    },
    Uncertain {
        destination: String,
        generation: u64,
        holder: String,
        action: String,
        granted_rev: u64,
        screen_rev: u64,
        fg_pgrp: i32,
        expires_in_ms: u64,
        uncertain_seq: u64,
        uncertain_len: usize,
        uncertain_written: bool,
        effects_sent: u64,
    },
}

impl StatusView {
    pub fn to_json(&self) -> String {
        match self {
            StatusView::None {
                destination,
                generation,
            } => format!(
                "{{\"state\":\"none\",\"destination\":\"{destination}\",\"generation\":{generation}}}"
            ),
            StatusView::Dead {
                destination,
                generation,
                reason,
            } => format!(
                "{{\"state\":\"none\",\"destination\":\"{destination}\",\"generation\":{generation},\"dead_reason\":\"{}\"}}",
                reason.as_str()
            ),
            StatusView::Active { .. } => {
                let (destination, generation, holder, action, granted_rev, screen_rev, fg, exp, next_seq, sent) = match self {
                    StatusView::Active { destination, generation, holder, action, granted_rev, screen_rev, fg_pgrp, expires_in_ms, next_seq, effects_sent } => (destination, generation, holder, action, granted_rev, screen_rev, fg_pgrp, expires_in_ms, next_seq, effects_sent),
                    _ => unreachable!(),
                };
                format!(
                    "{{\"state\":\"active\",\"destination\":\"{destination}\",\"generation\":{generation},\"holder\":\"{holder}\",\"action\":\"{action}\",\"rev\":{granted_rev},\"screen_gen\":{screen_rev},\"fg_pgrp\":{fg},\"expires_in_ms\":{exp},\"next_seq\":{next_seq},\"effects_sent\":{sent}}}"
                )
            }
            StatusView::Uncertain { .. } => {
                let (destination, generation, holder, action, granted_rev, screen_rev, fg, exp, useq, ulen, written, sent) = match self {
                    StatusView::Uncertain { destination, generation, holder, action, granted_rev, screen_rev, fg_pgrp, expires_in_ms, uncertain_seq, uncertain_len, uncertain_written, effects_sent } => (destination, generation, holder, action, granted_rev, screen_rev, fg_pgrp, expires_in_ms, uncertain_seq, uncertain_len, uncertain_written, effects_sent),
                    _ => unreachable!(),
                };
                format!(
                    "{{\"state\":\"uncertain\",\"destination\":\"{destination}\",\"generation\":{generation},\"holder\":\"{holder}\",\"action\":\"{action}\",\"rev\":{granted_rev},\"screen_gen\":{screen_rev},\"fg_pgrp\":{fg},\"expires_in_ms\":{exp},\"uncertain_seq\":{useq},\"uncertain_len\":{ulen},\"uncertain_written\":{written},\"effects_sent\":{sent},\"reconcile\":\"required\"}}"
                )
            }
        }
    }
}

/// Por qué murió el último arriendo (tumba consultable hasta la
/// siguiente concesión).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeadReason {
    Returned,
    Revoked,
    Expired,
    ForegroundChanged,
    SessionRevoked,
    SessionFinished,
    NotApplied,
}

impl DeadReason {
    pub fn as_str(self) -> &'static str {
        match self {
            DeadReason::Returned => "returned",
            DeadReason::Revoked => "revoked",
            DeadReason::Expired => "expired",
            DeadReason::ForegroundChanged => "foreground_changed",
            DeadReason::SessionRevoked => "session_revoked",
            DeadReason::SessionFinished => "session_finished",
            DeadReason::NotApplied => "not_applied",
        }
    }
}

/// Hecho de control que el supervisor vuelca en la evidencia
/// (BEG-005) sin filtrar contenido: solo vocabulario cerrado y
/// enteros (generación/secuencia/longitud/revisiones).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnEvent {
    Granted {
        generation: u64,
        holder: String,
        action: String,
        rev: u64,
        fg_pgrp: i32,
        ttl_ms: u64,
    },
    EffectUncertain {
        generation: u64,
        seq: u64,
        len: usize,
        rev: u64,
        written: bool,
    },
    Reconciled {
        generation: u64,
        seq: u64,
        verdict_applied: bool,
    },
    Returned {
        generation: u64,
        reason: DeadReason,
        effects_sent: u64,
        uncertain_seq: Option<u64>,
    },
    Conflict {
        held_generation: u64,
    },
    Rejected {
        generation: u64,
        reason: &'static str,
    },
}

impl TurnEvent {
    /// `(kind, detail)` listos para la ventana de evidencia.
    pub fn to_fact(&self) -> (&'static str, String) {
        match self {
            TurnEvent::Granted {
                generation,
                holder,
                action,
                rev,
                fg_pgrp,
                ttl_ms,
            } => (
                "turn_granted",
                format!(
                    "generation={generation} holder={holder} action={action} rev={rev} fg={fg_pgrp} ttl_ms={ttl_ms}"
                ),
            ),
            TurnEvent::EffectUncertain {
                generation,
                seq,
                len,
                rev,
                written,
            } => (
                "turn_effect_uncertain",
                format!(
                    "generation={generation} seq={seq} len={len} rev={rev} written={written}"
                ),
            ),
            TurnEvent::Reconciled {
                generation,
                seq,
                verdict_applied,
            } => (
                "turn_effect_reconciled",
                format!(
                    "generation={generation} seq={seq} verdict={}",
                    if *verdict_applied { "applied" } else { "not_applied" }
                ),
            ),
            TurnEvent::Returned {
                generation,
                reason,
                effects_sent,
                uncertain_seq,
            } => {
                let uncertain = uncertain_seq
                    .map(|s| format!(" uncertain_seq={s}"))
                    .unwrap_or_default();
                (
                    "turn_returned",
                    format!(
                        "generation={generation} reason={} effects={effects_sent}{uncertain}",
                        reason.as_str()
                    ),
                )
            }
            TurnEvent::Conflict { held_generation } => (
                "turn_conflict",
                format!("held_generation={held_generation}"),
            ),
            TurnEvent::Rejected { generation, reason } => (
                "turn_effect_rejected",
                format!("generation={generation} reason={reason}"),
            ),
        }
    }
}

/// Error semántico de una operación de turno: HTTP + cuerpo JSON.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnError {
    TurnHeld { generation: u64, holder: String },
    NoTurn,
    StaleGeneration,
    TurnDenied,
    DestinationMismatch,
    ActionMismatch,
    StaleRevision { current_rev: u64 },
    ForegroundChanged { current_fg: i32, expected_fg: i32 },
    ForegroundUnknown,
    StaleSeq { next_seq: u64 },
    UncertainPending { uncertain_seq: u64 },
    NoUncertainEffect,
    TurnRevoked,
    TurnReturned,
    TurnExpired,
    TurnNotApplied,
    SessionFinished,
}

impl TurnError {
    pub fn http_status(&self) -> (u16, &'static str) {
        match self {
            TurnError::ForegroundUnknown => (500, "Internal Server Error"),
            _ => (409, "Conflict"),
        }
    }

    pub fn reason(&self) -> &'static str {
        match self {
            TurnError::TurnHeld { .. } => "turn_held",
            TurnError::NoTurn => "no_turn",
            TurnError::StaleGeneration => "stale_generation",
            TurnError::TurnDenied => "turn_denied",
            TurnError::DestinationMismatch => "destination_mismatch",
            TurnError::ActionMismatch => "action_mismatch",
            TurnError::StaleRevision { .. } => "stale_revision",
            TurnError::ForegroundChanged { .. } => "foreground_changed",
            TurnError::ForegroundUnknown => "foreground_unknown",
            TurnError::StaleSeq { .. } => "stale_seq",
            TurnError::UncertainPending { .. } => "uncertain_pending",
            TurnError::NoUncertainEffect => "no_uncertain_effect",
            TurnError::TurnRevoked => "turn_revoked",
            TurnError::TurnReturned => "turn_returned",
            TurnError::TurnExpired => "turn_expired",
            TurnError::TurnNotApplied => "turn_not_applied",
            TurnError::SessionFinished => "session_finished",
        }
    }

    pub fn to_json(&self) -> String {
        match self {
            TurnError::TurnHeld { generation, holder } => format!(
                "{{\"error\":\"turn_held\",\"generation\":{generation},\"holder\":\"{holder}\"}}"
            ),
            TurnError::StaleRevision { current_rev } => {
                format!("{{\"error\":\"stale_revision\",\"rev\":{current_rev}}}")
            }
            TurnError::ForegroundChanged {
                current_fg,
                expected_fg,
            } => format!(
                "{{\"error\":\"foreground_changed\",\"fg_pgrp\":{current_fg},\"expected_fg_pgrp\":{expected_fg}}}"
            ),
            TurnError::StaleSeq { next_seq } => {
                format!("{{\"error\":\"stale_seq\",\"next_seq\":{next_seq}}}")
            }
            TurnError::UncertainPending { uncertain_seq } => format!(
                "{{\"error\":\"uncertain_pending\",\"uncertain_seq\":{uncertain_seq},\"reconcile\":\"required\"}}"
            ),
            other => format!("{{\"error\":\"{}\"}}", other.reason()),
        }
    }
}

/// Fallo con sus hechos de evidencia asociados (p. ej. la devolución
/// por vencimiento que la propia comprobación ha provocado).
#[derive(Debug)]
pub struct TurnFailure {
    pub error: TurnError,
    pub events: Vec<TurnEvent>,
}

fn fail(error: TurnError, events: Vec<TurnEvent>) -> TurnFailure {
    TurnFailure { error, events }
}

/// Frontera de un efecto ya validado: el supervisor debe escribir
/// las teclas y después llamar a [`TurnManager::complete_write`]; o
/// es una consulta idempotente de un efecto incierto (respuesta
/// perdida) que no reenvía nada.
pub enum BeginEffect {
    Proceed { seq: u64 },
    InquireUncertain { seq: u64, len: usize },
}

#[derive(Clone, Debug)]
struct Uncertain {
    seq: u64,
    rev: u64,
    len: usize,
    written: bool,
}

#[derive(Clone, Debug)]
struct Lease {
    token: String,
    generation: u64,
    holder: String,
    action: String,
    granted_rev: u64,
    fg_pgrp: i32,
    expires_at: Instant,
    next_seq: u64,
    effects_sent: u64,
    uncertain: Option<Uncertain>,
}

/// Gestor del turno de UNA sesión (un supervisor = un destino). No
/// conoce la PTY ni la pantalla: el supervisor le pasa la revisión
/// y el primer plano actuales en cada operación, y escribe las
/// teclas entre `begin_effect` y `complete_write`.
pub struct TurnManager {
    destination: String,
    counter: u64,
    slot: Option<Lease>,
    dead: Option<(u64, DeadReason)>,
}

impl TurnManager {
    pub fn new(destination: String) -> TurnManager {
        TurnManager {
            destination,
            counter: 0,
            slot: None,
            dead: None,
        }
    }

    fn terminate(&mut self, reason: DeadReason) -> Option<TurnEvent> {
        let lease = self.slot.take()?;
        self.counter = lease.generation + 1;
        self.dead = Some((lease.generation, reason));
        Some(TurnEvent::Returned {
            generation: lease.generation,
            reason,
            effects_sent: lease.effects_sent,
            uncertain_seq: lease.uncertain.as_ref().map(|u| u.seq),
        })
    }

    /// Vencimiento perezoso: si el arriendo vivo expiró, muere con
    /// razón `expired` y el hecho queda registrado.
    fn expire_if_needed(&mut self, now: Instant) -> Vec<TurnEvent> {
        let expired = matches!(&self.slot, Some(l) if now >= l.expires_at);
        if expired {
            self.terminate(DeadReason::Expired)
                .into_iter()
                .collect()
        } else {
            Vec::new()
        }
    }

    /// Error para quien actúa sin arriendo vivo: si su generación es
    /// la de la última tumba, el motivo concreto de la muerte; si no,
    /// genérica de generación obsoleta (o `no_turn` si nunca hubo
    /// turno). Nunca se cuela un efecto por aquí.
    fn no_slot_error(&self, generation: u64) -> TurnError {
        match self.dead {
            Some((g, reason)) if g == generation => match reason {
                DeadReason::Revoked | DeadReason::SessionRevoked => TurnError::TurnRevoked,
                DeadReason::Returned => TurnError::TurnReturned,
                DeadReason::Expired => TurnError::TurnExpired,
                DeadReason::ForegroundChanged => TurnError::ForegroundChanged {
                    current_fg: 0,
                    expected_fg: 0,
                },
                DeadReason::NotApplied => TurnError::TurnNotApplied,
                DeadReason::SessionFinished => TurnError::SessionFinished,
            },
            Some(_) => TurnError::StaleGeneration,
            None => TurnError::NoTurn,
        }
    }

    fn rejected(e: TurnError, generation: u64, events: &mut Vec<TurnEvent>) -> TurnFailure {
        events.push(TurnEvent::Rejected {
            generation,
            reason: e.reason(),
        });
        fail(e, std::mem::take(events))
    }

    /// Estado actual (con vencimiento perezoso aplicado).
    pub fn status(&mut self, now: Instant, screen_rev: u64) -> (StatusView, Vec<TurnEvent>) {
        let mut events = self.expire_if_needed(now);
        let view = match &self.slot {
            None => match self.dead {
                Some((g, reason)) => StatusView::Dead {
                    destination: self.destination.clone(),
                    generation: g,
                    reason,
                },
                None => StatusView::None {
                    destination: self.destination.clone(),
                    generation: self.counter,
                },
            },
            Some(lease) => {
                let expires_in_ms = lease
                    .expires_at
                    .saturating_duration_since(now)
                    .as_millis() as u64;
                match &lease.uncertain {
                    None => StatusView::Active {
                        destination: self.destination.clone(),
                        generation: lease.generation,
                        holder: lease.holder.clone(),
                        action: lease.action.clone(),
                        granted_rev: lease.granted_rev,
                        screen_rev,
                        fg_pgrp: lease.fg_pgrp,
                        expires_in_ms,
                        next_seq: lease.next_seq,
                        effects_sent: lease.effects_sent,
                    },
                    Some(u) => StatusView::Uncertain {
                        destination: self.destination.clone(),
                        generation: lease.generation,
                        holder: lease.holder.clone(),
                        action: lease.action.clone(),
                        granted_rev: lease.granted_rev,
                        screen_rev,
                        fg_pgrp: lease.fg_pgrp,
                        expires_in_ms,
                        uncertain_seq: u.seq,
                        uncertain_len: u.len,
                        uncertain_written: u.written,
                        effects_sent: lease.effects_sent,
                    },
                }
            }
        };
        let _ = &mut events;
        (view, events)
    }

    /// Concede el turno. Conflicto explícito si otro arriendo vive.
    #[allow(clippy::too_many_arguments)]
    pub fn grant(
        &mut self,
        now: Instant,
        holder: &str,
        action: &str,
        rev: u64,
        current_rev: u64,
        fg_pgrp: Option<i32>,
        ttl_ms: u64,
    ) -> Result<(GrantView, Vec<TurnEvent>), TurnFailure> {
        let mut events = self.expire_if_needed(now);
        if let Some(lease) = &self.slot {
            events.push(TurnEvent::Conflict {
                held_generation: lease.generation,
            });
            return Err(fail(
                TurnError::TurnHeld {
                    generation: lease.generation,
                    holder: lease.holder.clone(),
                },
                events,
            ));
        }
        if rev != current_rev {
            return Err(Self::rejected(
                TurnError::StaleRevision {
                    current_rev,
                },
                self.counter,
                &mut events,
            ));
        }
        let Some(fg) = fg_pgrp else {
            return Err(Self::rejected(
                TurnError::ForegroundUnknown,
                self.counter,
                &mut events,
            ));
        };
        self.counter += 1;
        let generation = self.counter;
        let token = new_token();
        let lease = Lease {
            token: token.clone(),
            generation,
            holder: holder.to_string(),
            action: action.to_string(),
            granted_rev: rev,
            fg_pgrp: fg,
            expires_at: now + Duration::from_millis(ttl_ms),
            next_seq: 1,
            effects_sent: 0,
            uncertain: None,
        };
        self.slot = Some(lease);
        self.dead = None;
        events.push(TurnEvent::Granted {
            generation,
            holder: holder.to_string(),
            action: action.to_string(),
            rev,
            fg_pgrp: fg,
            ttl_ms,
        });
        Ok((
            GrantView {
                destination: self.destination.clone(),
                generation,
                token,
                holder: holder.to_string(),
                action: action.to_string(),
                rev,
                fg_pgrp: fg,
                ttl_ms,
            },
            events,
        ))
    }

    /// Revalida los cinco amarres (y token/secuencia/incertidumbre)
    /// antes de un efecto. Sin `Proceed` no se escribe nada.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_effect(
        &mut self,
        now: Instant,
        token: &str,
        generation: u64,
        destination: &str,
        action: &str,
        rev: u64,
        seq: u64,
        payload_len: usize,
        current_rev: u64,
        fg_pgrp: Option<i32>,
    ) -> Result<(BeginEffect, Vec<TurnEvent>), TurnFailure> {
        let mut events = self.expire_if_needed(now);
        if self.slot.is_none() {
            let e = self.no_slot_error(generation);
            return Err(Self::rejected(e, generation, &mut events));
        }
        // Nombre el esperado para los chequeos que no escriben.
        let (lease_generation, expected_action, expected_fg, next_seq) = {
            let lease = self.slot.as_ref().expect("slot comprobado");
            if generation != lease.generation {
                return Err(Self::rejected(
                    TurnError::StaleGeneration,
                    generation,
                    &mut events,
                ));
            }
            if token != lease.token {
                return Err(Self::rejected(
                    TurnError::TurnDenied,
                    generation,
                    &mut events,
                ));
            }
            (lease.generation, lease.action.clone(), lease.fg_pgrp, lease.next_seq)
        };
        let _ = lease_generation;
        if destination != self.destination {
            return Err(Self::rejected(
                TurnError::DestinationMismatch,
                generation,
                &mut events,
            ));
        }
        if action != expected_action {
            return Err(Self::rejected(
                TurnError::ActionMismatch,
                generation,
                &mut events,
            ));
        }
        // Incierto pendiente: repetir la misma secuencia es una
        // consulta (respuesta perdida) que no reenvía; cualquier
        // secuencia nueva exige reconciliar primero. La revisión no
        // se exige aquí: la pantalla ya se movió por el propio
        // efecto aún no reconciliado.
        {
            let lease = self.slot.as_ref().expect("slot comprobado");
            if let Some(u) = &lease.uncertain {
                if seq == u.seq {
                    return Ok((
                        BeginEffect::InquireUncertain {
                            seq: u.seq,
                            len: u.len,
                        },
                        events,
                    ));
                }
                return Err(Self::rejected(
                    TurnError::UncertainPending {
                        uncertain_seq: u.seq,
                    },
                    generation,
                    &mut events,
                ));
            }
        }
        if seq != next_seq {
            return Err(Self::rejected(
                TurnError::StaleSeq { next_seq },
                generation,
                &mut events,
            ));
        }
        if rev != current_rev {
            return Err(Self::rejected(
                TurnError::StaleRevision { current_rev },
                generation,
                &mut events,
            ));
        }
        match fg_pgrp {
            None => {
                return Err(Self::rejected(
                    TurnError::ForegroundUnknown,
                    generation,
                    &mut events,
                ));
            }
            Some(current_fg) if current_fg != expected_fg => {
                // El programa en primer plano ya no es el previsto al
                // conceder: no se envían teclas y el turno muere (hay
                // que conceder otro sobre el nuevo primer plano).
                if let Some(ev) = self.terminate(DeadReason::ForegroundChanged) {
                    events.push(ev);
                }
                events.push(TurnEvent::Rejected {
                    generation,
                    reason: "foreground_changed",
                });
                return Err(fail(
                    TurnError::ForegroundChanged {
                        current_fg,
                        expected_fg,
                    },
                    events,
                ));
            }
            Some(_) => {}
        }
        {
            let lease = self.slot.as_mut().expect("slot comprobado");
            lease.uncertain = Some(Uncertain {
                seq,
                rev,
                len: payload_len,
                written: false,
            });
        }
        Ok((BeginEffect::Proceed { seq }, events))
    }

    /// Cierra la escritura de un efecto en curso y lo deja incierto
    /// hasta reconciliar. Solo cuenta como enviado si la escritura
    /// fue completa.
    pub fn complete_write(&mut self, seq: u64, written: bool) -> Vec<TurnEvent> {
        let mut events = Vec::new();
        if let Some(lease) = &mut self.slot {
            if let Some(u) = &mut lease.uncertain {
                if u.seq == seq {
                    u.written = written;
                    if written {
                        lease.effects_sent += 1;
                    }
                    events.push(TurnEvent::EffectUncertain {
                        generation: lease.generation,
                        seq: u.seq,
                        len: u.len,
                        rev: u.rev,
                        written,
                    });
                }
            }
        }
        events
    }

    /// Reconcilia el efecto incierto tras observar la pantalla.
    /// `applied` desbloquea la siguiente secuencia; `not_applied`
    /// devuelve el turno (repetir exige arriendo nuevo).
    pub fn reconcile(
        &mut self,
        now: Instant,
        token: &str,
        generation: u64,
        seq: u64,
        verdict_applied: bool,
    ) -> Result<(ReconcileView, Vec<TurnEvent>), TurnFailure> {
        let mut events = self.expire_if_needed(now);
        if self.slot.is_none() {
            let e = self.no_slot_error(generation);
            return Err(Self::rejected(e, generation, &mut events));
        }
        {
            let lease = self.slot.as_ref().expect("slot comprobado");
            if generation != lease.generation {
                return Err(Self::rejected(
                    TurnError::StaleGeneration,
                    generation,
                    &mut events,
                ));
            }
            if token != lease.token {
                return Err(Self::rejected(
                    TurnError::TurnDenied,
                    generation,
                    &mut events,
                ));
            }
            match &lease.uncertain {
                None => {
                    return Err(Self::rejected(
                        TurnError::NoUncertainEffect,
                        generation,
                        &mut events,
                    ));
                }
                Some(u) if u.seq != seq => {
                    return Err(Self::rejected(
                        TurnError::StaleSeq {
                            next_seq: lease.next_seq,
                        },
                        generation,
                        &mut events,
                    ));
                }
                Some(_) => {}
            }
        }
        if verdict_applied {
            let lease = self.slot.as_mut().expect("slot comprobado");
            lease.uncertain = None;
            lease.next_seq = seq + 1;
            events.push(TurnEvent::Reconciled {
                generation,
                seq,
                verdict_applied: true,
            });
            Ok((
                ReconcileView {
                    state: "active",
                    generation,
                    seq,
                    next_seq: seq + 1,
                },
                events,
            ))
        } else {
            events.push(TurnEvent::Reconciled {
                generation,
                seq,
                verdict_applied: false,
            });
            if let Some(ev) = self.terminate(DeadReason::NotApplied) {
                events.push(ev);
            }
            Ok((
                ReconcileView {
                    state: "returned",
                    generation,
                    seq,
                    next_seq: seq,
                },
                events,
            ))
        }
    }

    /// Devuelve el turno por voluntad del titular. Lo ya enviado
    /// termina tal cual; si había un incierto, su secuencia queda en
    /// el hecho de devolución.
    pub fn return_turn(
        &mut self,
        now: Instant,
        token: &str,
        generation: u64,
    ) -> Result<(StateView, Vec<TurnEvent>), TurnFailure> {
        let mut events = self.expire_if_needed(now);
        if self.slot.is_none() {
            return match self.dead {
                Some((g, reason)) if g == generation => Ok((
                    StateView {
                        state: "returned",
                        generation,
                        reason: reason.as_str(),
                    },
                    events,
                )),
                _ => {
                    let e = self.no_slot_error(generation);
                    Err(Self::rejected(e, generation, &mut events))
                }
            };
        }
        {
            let lease = self.slot.as_ref().expect("slot comprobado");
            if generation != lease.generation {
                return Err(Self::rejected(
                    TurnError::StaleGeneration,
                    generation,
                    &mut events,
                ));
            }
            if token != lease.token {
                return Err(Self::rejected(
                    TurnError::TurnDenied,
                    generation,
                    &mut events,
                ));
            }
        }
        if let Some(ev) = self.terminate(DeadReason::Returned) {
            events.push(ev);
        }
        Ok((
            StateView {
                state: "returned",
                generation,
                reason: "returned",
            },
            events,
        ))
    }

    /// Intervención humana (o titular arrepentido): cancela lo no
    /// enviado y devuelve el turno. Sin token es válido si la
    /// generación acierta: la autoridad es el socket `0600` del
    /// propietario, igual que `DELETE /revoke`; el token solo evita
    /// interferencias accidentales entre agentes. Idempotente sobre
    /// la generación ya muerta por esta vía.
    pub fn revoke(
        &mut self,
        now: Instant,
        generation: u64,
        token: Option<&str>,
    ) -> Result<(StateView, Vec<TurnEvent>), TurnFailure> {
        let mut events = self.expire_if_needed(now);
        if self.slot.is_none() {
            return match self.dead {
                Some((g, reason))
                    if g == generation
                        && matches!(
                            reason,
                            DeadReason::Revoked | DeadReason::SessionRevoked
                        ) =>
                {
                    Ok((
                        StateView {
                            state: "revoked",
                            generation,
                            reason: reason.as_str(),
                        },
                        events,
                    ))
                }
                _ => {
                    let e = self.no_slot_error(generation);
                    Err(Self::rejected(e, generation, &mut events))
                }
            };
        }
        {
            let lease = self.slot.as_ref().expect("slot comprobado");
            if generation != lease.generation {
                return Err(Self::rejected(
                    TurnError::StaleGeneration,
                    generation,
                    &mut events,
                ));
            }
            if let Some(t) = token {
                if t != lease.token {
                    return Err(Self::rejected(
                        TurnError::TurnDenied,
                        generation,
                        &mut events,
                    ));
                }
            }
        }
        if let Some(ev) = self.terminate(DeadReason::Revoked) {
            events.push(ev);
        }
        Ok((
            StateView {
                state: "revoked",
                generation,
                reason: "revoked",
            },
            events,
        ))
    }

    /// Cierre por fin de sesión (revocación BEG-001 o término del
    /// hijo): el turno muere con la sesión.
    pub fn terminate_session(&mut self, reason: DeadReason) -> Vec<TurnEvent> {
        self.terminate(reason).into_iter().collect()
    }
}

/// Respuesta de concesión (el token viaja solo aquí).
pub struct GrantView {
    pub destination: String,
    pub generation: u64,
    pub token: String,
    pub holder: String,
    pub action: String,
    pub rev: u64,
    pub fg_pgrp: i32,
    pub ttl_ms: u64,
}

impl GrantView {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"state\":\"granted\",\"destination\":\"{}\",\"generation\":{},\"token\":\"{}\",\"holder\":\"{}\",\"action\":\"{}\",\"rev\":{},\"fg_pgrp\":{},\"ttl_ms\":{}}}",
            self.destination,
            self.generation,
            self.token,
            self.holder,
            self.action,
            self.rev,
            self.fg_pgrp,
            self.ttl_ms
        )
    }
}

/// Respuesta de reconciliación.
pub struct ReconcileView {
    pub state: &'static str,
    pub generation: u64,
    pub seq: u64,
    pub next_seq: u64,
}

impl ReconcileView {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"state\":\"{}\",\"generation\":{},\"seq\":{},\"next_seq\":{}}}",
            self.state, self.generation, self.seq, self.next_seq
        )
    }
}

/// Respuesta de devolución/revocación.
pub struct StateView {
    pub state: &'static str,
    pub generation: u64,
    pub reason: &'static str,
}

impl StateView {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"state\":\"{}\",\"generation\":{},\"reason\":\"{}\"}}",
            self.state, self.generation, self.reason
        )
    }
}

fn new_token() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mixed = nanos ^ ((std::process::id() as u128) << 64) ^ ((n as u128).wrapping_mul(0x9E3779B97F4A7C15));
    format!("{mixed:032x}")
}

/// Identificadores declarados (titular/acción): 1..=64 caracteres de
/// `[A-Za-z0-9._-]`. Sin comillas ni controles: pueden citarse en
/// JSON y en la evidencia sin escapar.
pub fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Formato aceptable de token en una petición (el titular recibe 32
/// hex al conceder; cualquier otra cosa es petición mal formada).
pub fn valid_token_format(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Decodifica el payload de un efecto viajando percent-codificado en
/// la query: `%XX` → byte. El resultado debe ser UTF-8 válido (las
/// teclas viajan como texto), de 1..=[`MAX_PAYLOAD_LEN`] bytes y sin
/// NUL. `Err(())` = petición mal formada (400).
pub fn decode_payload(encoded: &str) -> Result<Vec<u8>, ()> {
    let bytes = encoded.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(());
            }
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).map_err(|_| ())?;
            let n = u8::from_str_radix(hex, 16).map_err(|_| ())?;
            out.push(n);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
        if out.len() > MAX_PAYLOAD_LEN {
            return Err(());
        }
    }
    if out.is_empty() || out.contains(&0) {
        return Err(());
    }
    std::str::from_utf8(&out).map_err(|_| ())?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn manager() -> TurnManager {
        TurnManager::new("dest-1".to_string())
    }

    fn grant_ok(m: &mut TurnManager, now: Instant) -> GrantView {
        let (view, _) = m
            .grant(now, "agente-a", "demo", 7, 7, Some(4242), 30_000)
            .unwrap_or_else(|f| panic!("grant: {}", f.error.to_json()));
        view
    }

    #[test]
    fn ids_y_payload_validacion() {
        assert!(valid_id("agente-a.1_x"));
        assert!(!valid_id(""));
        assert!(!valid_id("con espacio"));
        assert!(!valid_id("con\"comilla"));
        assert!(!valid_id(&"x".repeat(65)));
        assert!(valid_token_format("0123456789abcdef0123456789abcdef"));
        assert!(!valid_token_format("no-hex!"));
        assert_eq!(decode_payload("echo%20hola%0A").unwrap(), b"echo hola\n");
        assert_eq!(decode_payload("hola").unwrap(), b"hola");
        assert!(decode_payload("").is_err());
        assert!(decode_payload("%zz").is_err());
        assert!(decode_payload("%").is_err());
        assert!(decode_payload("%00").is_err());
        assert!(decode_payload("%FF").is_err(), "UTF-8 invalido");
        let big = "%41".repeat(MAX_PAYLOAD_LEN + 1);
        assert!(decode_payload(&big).is_err());
    }

    #[test]
    fn segundo_escritor_en_conflicto_y_efecto_revalidado() {
        let mut m = manager();
        let now = Instant::now();
        let g = grant_ok(&mut m, now);
        // Segundo escritor: conflicto explícito, sin cola.
        let err = m
            .grant(now, "agente-b", "demo", 7, 7, Some(4242), 30_000)
            .err()
            .unwrap();
        assert_eq!(err.error.reason(), "turn_held");
        assert!(err.error.to_json().contains("\"agente-a\""));
        // Acción distinta de la prevista: no se envía.
        let err = m
            .begin_effect(now, &g.token, g.generation, "dest-1", "otra", 7, 1, 3, 7, Some(4242))
            .err()
            .unwrap();
        assert_eq!(err.error.reason(), "action_mismatch");
        // Revisión obsoleta: no se envía.
        let err = m
            .begin_effect(now, &g.token, g.generation, "dest-1", "demo", 6, 1, 3, 7, Some(4242))
            .err()
            .unwrap();
        assert_eq!(err.error.reason(), "stale_revision");
        // Destino ajeno: no se envía.
        let err = m
            .begin_effect(now, &g.token, g.generation, "dest-2", "demo", 7, 1, 3, 7, Some(4242))
            .err()
            .unwrap();
        assert_eq!(err.error.reason(), "destination_mismatch");
        // Todo cuadra: procede y queda incierto hasta reconciliar.
        let (begin, _) = m
            .begin_effect(now, &g.token, g.generation, "dest-1", "demo", 7, 1, 3, 7, Some(4242))
            .unwrap();
        assert!(matches!(begin, BeginEffect::Proceed { seq: 1 }));
        let events = m.complete_write(1, true);
        assert_eq!(events.len(), 1);
        let (kind, detail) = events[0].to_fact();
        assert_eq!(kind, "turn_effect_uncertain");
        assert!(detail.contains("seq=1") && detail.contains("len=3"), "{detail}");
        // Reintento identical (respuesta perdida): consulta, no reenvío.
        let (begin, _) = m
            .begin_effect(now, &g.token, g.generation, "dest-1", "demo", 999, 1, 3, 8, Some(1))
            .unwrap();
        assert!(matches!(begin, BeginEffect::InquireUncertain { seq: 1, len: 3 }));
        // Efecto nuevo con incierto pendiente: rechazado.
        let err = m
            .begin_effect(now, &g.token, g.generation, "dest-1", "demo", 8, 2, 3, 8, Some(4242))
            .err()
            .unwrap();
        assert_eq!(err.error.reason(), "uncertain_pending");
        // Reconcilia aplicado y el siguiente efecto ya puede ir.
        let (view, _) = m
            .reconcile(now, &g.token, g.generation, 1, true)
            .unwrap();
        assert_eq!(view.state, "active");
        assert_eq!(view.next_seq, 2);
        let (begin, _) = m
            .begin_effect(now, &g.token, g.generation, "dest-1", "demo", 8, 2, 3, 8, Some(4242))
            .unwrap();
        assert!(matches!(begin, BeginEffect::Proceed { seq: 2 }));
    }

    #[test]
    fn vencimiento_devuelve_el_turno_y_permite_reconceder() {
        let mut m = manager();
        let now = Instant::now();
        let g = grant_ok(&mut m, now);
        let later = now + Duration::from_secs(31);
        let (view, events) = m.status(later, 7);
        assert!(matches!(view, StatusView::Dead { reason: DeadReason::Expired, .. }));
        assert_eq!(events.len(), 1);
        let err = m
            .begin_effect(later, &g.token, g.generation, "dest-1", "demo", 7, 1, 3, 7, Some(4242))
            .err()
            .unwrap();
        assert_eq!(err.error.reason(), "turn_expired");
        let g2 = grant_ok(&mut m, later);
        assert!(g2.generation > g.generation);
        assert_ne!(g2.token, g.token);
    }

    #[test]
    fn primer_plano_cambiado_no_envia_y_mata_el_turno() {
        let mut m = manager();
        let now = Instant::now();
        let g = grant_ok(&mut m, now);
        let err = m
            .begin_effect(now, &g.token, g.generation, "dest-1", "demo", 7, 1, 3, 7, Some(9999))
            .err()
            .unwrap();
        assert_eq!(err.error.reason(), "foreground_changed");
        assert!(err.error.to_json().contains("9999"));
        assert!(err.events.iter().any(|e| matches!(e, TurnEvent::Returned { reason: DeadReason::ForegroundChanged, .. })));
        // El titular de la generación muerta ya no puede actuar.
        let err = m
            .begin_effect(now, &g.token, g.generation, "dest-1", "demo", 7, 1, 3, 7, Some(9999))
            .err()
            .unwrap();
        assert_eq!(err.error.reason(), "foreground_changed");
    }

    #[test]
    fn revocacion_entre_dos_acciones_y_no_aplicado() {
        let mut m = manager();
        let now = Instant::now();
        let g = grant_ok(&mut m, now);
        let (begin, _) = m
            .begin_effect(now, &g.token, g.generation, "dest-1", "demo", 7, 1, 3, 7, Some(4242))
            .unwrap();
        assert!(matches!(begin, BeginEffect::Proceed { seq: 1 }));
        m.complete_write(1, true);
        // Revocar con incierto pendiente: lo enviado terminó; el
        // resto del turno muere (la segunda acción ya no sale).
        let (view, _) = m.revoke(now, g.generation, None).unwrap();
        assert_eq!(view.state, "revoked");
        let err = m
            .begin_effect(now, &g.token, g.generation, "dest-1", "demo", 7, 2, 3, 7, Some(4242))
            .err()
            .unwrap();
        assert_eq!(err.error.reason(), "turn_revoked");
        // Revocar de nuevo es idempotente.
        let (view, _) = m.revoke(now, g.generation, None).unwrap();
        assert_eq!(view.state, "revoked");

        // not_applied: el turno muere y no hay reenvío a ciegas.
        let g2 = grant_ok(&mut m, now);
        let (begin, _) = m
            .begin_effect(now, &g2.token, g2.generation, "dest-1", "demo", 7, 1, 3, 7, Some(4242))
            .unwrap();
        assert!(matches!(begin, BeginEffect::Proceed { seq: 1 }));
        m.complete_write(1, true);
        let (view, _) = m.reconcile(now, &g2.token, g2.generation, 1, false).unwrap();
        assert_eq!(view.state, "returned");
        let err = m
            .begin_effect(now, &g2.token, g2.generation, "dest-1", "demo", 7, 1, 3, 7, Some(4242))
            .err()
            .unwrap();
        assert_eq!(err.error.reason(), "turn_not_applied");
    }

    #[test]
    fn token_y_generacion_ajenos_no_actuan() {
        let mut m = manager();
        let now = Instant::now();
        let g = grant_ok(&mut m, now);
        let err = m
            .begin_effect(now, "ffffffffffffffffffffffffffffffff", g.generation, "dest-1", "demo", 7, 1, 3, 7, Some(4242))
            .err()
            .unwrap();
        assert_eq!(err.error.reason(), "turn_denied");
        let err = m
            .begin_effect(now, &g.token, g.generation + 9, "dest-1", "demo", 7, 1, 3, 7, Some(4242))
            .err()
            .unwrap();
        assert_eq!(err.error.reason(), "stale_generation");
        // Secuencia repetida ya reconciliada: reenvío a ciegas
        // rechazado por stale_seq.
        let (b, _) = m
            .begin_effect(now, &g.token, g.generation, "dest-1", "demo", 7, 1, 3, 7, Some(4242))
            .unwrap();
        assert!(matches!(b, BeginEffect::Proceed { seq: 1 }));
        m.complete_write(1, true);
        m.reconcile(now, &g.token, g.generation, 1, true).unwrap();
        let err = m
            .begin_effect(now, &g.token, g.generation, "dest-1", "demo", 7, 1, 3, 7, Some(4242))
            .err()
            .unwrap();
        assert_eq!(err.error.reason(), "stale_seq");
    }
}
