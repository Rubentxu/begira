//! Aviso de fin de comando en una sesión interactiva (BEG-003):
//! «avisar de un final de comando sin confundir silencio con éxito».
//!
//! Una shell interactiva sobrevive a cada orden, así que su salida
//! (el proceso hijo de BEG-001/002) no sirve como señal de fin: hace
//! falta una señal distinta. Este módulo observa **pasivamente** la
//! salida de la PTY (nunca cambia el perfil de la shell ni le escribe
//! nada) y convierte lo observado en un registro retenido de eventos
//! [`NoticeEvent`] con origen y nivel de certeza explícitos:
//!
//! - **Marca OSC 133 (FinalTerm) `133;D;<code>`**: certeza. El mismo
//!   registro relaciona el comienzo (`133;C`, evento
//!   `command_started` cierto) con el fin: el `command_finished`
//!   lleva el código disponible (`null` si la marca `D` no trae
//!   código: certeza sobre el fin, código desconocido declarado) y
//!   el `started_seq` del comienzo emparejado.
//! - **Indicios** (probabilidad, jamás éxito): un patrón configurado
//!   (`--end-pattern`), el silencio de 5 s por defecto
//!   (`--silence-ms`, origen `silence` con su `silence_ms`), o el
//!   retorno del prompt (patrón `--prompt-pattern` o marca
//!   `133;A` sin `D` previa). Todo indicio lleva `code: null`:
//!   un indicio nunca presenta un código inventado.
//!
//! **Entrega desde cursor (AC#3).** Los eventos quedan retenidos en
//! la sesión (acotado en memoria, como la ventana de evidencia) con
//! secuencia monótona desde 1. Un cliente pide «desde mi cursor»
//! (`since=N`): repetir la petición con el mismo cursor devuelve lo
//! mismo (lectura idempotente), y avanzar el cursor a `next_cursor`
//! entrega cada evento una sola vez por cursor. Una espera vencida
//! o cancelada no consume nada (el cursor es del cliente, el
//! servidor no guarda estado por cliente), y un evento rápido
//! acaecido entre la consulta del cursor y la suscripción no se
//! pierde: está en el registro cuando la espera empieza. Si la
//! retención expulsó eventos anteriores al cursor, la respuesta lo
//! declara (`truncated:true`); un cursor por delante de la cabeza es
//! un error declarado (`cursor_ahead`), nunca una lista vacía muda.
//!
//! **Máquina de estados (heurística declarada).** Sin marcas, un
//! «ciclo de comando» se abre de forma inferida con la primera salida
//! visible no vacía tras un fin/prompt (sin evento de comienzo: el
//! `started_seq` queda `null` y solo correlaciona el `command_id`).
//! El silencio solo cierra un ciclo abierto, una vez; tras un indicio
//! el ciclo queda cerrado y cualquier salida posterior abre otro.
//! Un ciclo abierto por `133;C` no lo cierran ni el silencio ni el
//! prompt (BEG-046+BEG-086): emiten un `command_waiting` (indicio
//! sin cierre, mismo `command_id` y `started_seq`, una vez por
//! ventana de silencio) y el `D` tardío enlaza con su `C`. Si el
//! prompt visible abrió un ciclo inferido antes del `C`, la marca
//! lo confirma con su `command_started` en vez de perderse.
//! El prompt inicial no genera evento; ver el prompt de nuevo sin
//! `D` (comando silencioso o vacío) es un indicio `prompt_return`.
//! Los patrones son literales sobre el texto extraído de la salida
//! (las secuencias de control no cuentan como texto) y pueden llegar
//! partidos entre trozos.
//!
//! El reloj entra como parámetro (`now_ms`) en [`Tracker`] para
//! pruebas deterministas; [`NoticeStore`] (Mutex+Condvar) lo usa con
//! el reloj del sistema y lo comparten el hilo lector de la PTY, el
//! tick de silencio y los clientes que esperan.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::evidence::{Clock, SystemClock};

/// Silencio por defecto que se describe como indicio: 5 segundos.
pub const DEFAULT_SILENCE_MS: u64 = 5_000;
/// Eventos retenidos en la sesión por defecto (en memoria).
pub const DEFAULT_MAX_EVENTS: usize = 1024;
/// Longitud máxima aceptada para un patrón configurado (caracteres).
pub const MAX_PATTERN_CHARS: usize = 256;
/// Carga máxima de una secuencia OSC antes de dejar de guardarla
/// (se sigue consumiendo hasta el terminador; solo importan las 133).
const MAX_OSC_CHARS: usize = 512;

/// Configuración de la detección: patrones literales opcionales y
/// umbral de silencio. Sin marcas ni patrones, solo el silencio y el
/// retorno del prompt por `133;A` pueden cerrar un ciclo inferido.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoticeConfig {
    pub end_pattern: Option<String>,
    pub prompt_pattern: Option<String>,
    pub silence_ms: u64,
    pub max_events: usize,
}

impl NoticeConfig {
    pub fn new(
        end_pattern: Option<String>,
        prompt_pattern: Option<String>,
        silence_ms: u64,
    ) -> Self {
        Self {
            end_pattern,
            prompt_pattern,
            silence_ms,
            max_events: DEFAULT_MAX_EVENTS,
        }
    }
}

impl Default for NoticeConfig {
    fn default() -> Self {
        Self::new(None, None, DEFAULT_SILENCE_MS)
    }
}

/// Nivel de certeza del vínculo comienzo→fin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Certainty {
    /// Marca OSC 133: la shell afirma el fin (y el código si lo trae).
    Certain,
    /// Indicio: probabilidad con origen declarado, sin código.
    Indication,
}

impl Certainty {
    pub fn as_str(self) -> &'static str {
        match self {
            Certainty::Certain => "certain",
            Certainty::Indication => "indication",
        }
    }
}

/// De dónde procede la observación que generó el evento.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// `ESC ] 133 ; C` (comienzo de la ejecución del comando).
    Osc133C,
    /// `ESC ] 133 ; D [; <code>]` (fin del comando con marca).
    Osc133D,
    /// `ESC ] 133 ; A` (prompt) sin `D` previa: retorno del prompt.
    Osc133APrompt,
    /// Patrón literal configurado (`--end-pattern`).
    Pattern,
    /// Silencio durante `silence_ms` (5 s por defecto).
    Silence,
    /// Patrón de prompt configurado (`--prompt-pattern`) reaparecido.
    PromptPatternReturn,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Osc133C => "osc133_c",
            Origin::Osc133D => "osc133_d",
            Origin::Osc133APrompt => "osc133_a_prompt",
            Origin::Pattern => "pattern",
            Origin::Silence => "silence",
            Origin::PromptPatternReturn => "prompt_pattern",
        }
    }
}

/// Clase de evento del registro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    CommandStarted,
    CommandFinished,
    /// Indicio sin cierre (BEG-086): silencio prolongado o prompt
    /// visto sobre un ciclo cierto aún abierto. No es un fin: el
    /// ciclo sigue abierto en el rastreador y su `133;D` tardío
    /// emitirá el único `CommandFinished` cierto del comando.
    CommandWaiting,
}

impl EventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            EventKind::CommandStarted => "command_started",
            EventKind::CommandFinished => "command_finished",
            EventKind::CommandWaiting => "command_waiting",
        }
    }
}

/// Un aviso retenido. `code` solo existe en un `command_finished`
/// cierto cuya marca `133;D` traía código; en cualquier otro caso es
/// `null` explícito. `started_seq` enlaza el fin con el comienzo
/// cierto emparejado (mismo `command_id`); es `null` cuando el
/// comienzo no se observó con marca `C`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoticeEvent {
    pub seq: u64,
    pub kind: EventKind,
    pub command_id: u64,
    pub started_seq: Option<u64>,
    pub certainty: Certainty,
    pub origin: Origin,
    pub code: Option<i32>,
    /// Umbral aplicado cuando `origin == silence`; `null` en el resto.
    pub silence_ms: Option<u64>,
}

fn opt_u64(v: Option<u64>) -> String {
    v.map(|n| n.to_string())
        .unwrap_or_else(|| "null".to_string())
}

fn opt_i32(v: Option<i32>) -> String {
    v.map(|n| n.to_string())
        .unwrap_or_else(|| "null".to_string())
}

impl NoticeEvent {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"seq\":{},\"kind\":\"{}\",\"command_id\":{},\"started_seq\":{},\
             \"certainty\":\"{}\",\"origin\":\"{}\",\"code\":{},\"silence_ms\":{}}}",
            self.seq,
            self.kind.as_str(),
            self.command_id,
            opt_u64(self.started_seq),
            self.certainty.as_str(),
            self.origin.as_str(),
            opt_i32(self.code),
            opt_u64(self.silence_ms),
        )
    }
}

/// Lote entregado desde un cursor: los eventos con `seq > since`
/// retenidos, el cursor siguiente (`next_cursor`: repetir desde ahí
/// no repite avisos; repetir desde el `since` original es una
/// relectura idempotente, p. ej. tras cancelar o vencer una espera)
/// y los contadores de la retención.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Batch {
    pub events: Vec<NoticeEvent>,
    pub next_cursor: u64,
    pub head: u64,
    pub truncated: bool,
    pub dropped_events: u64,
    /// La sesión terminó o fue revocada: no vendrán más eventos.
    pub closed: bool,
}

impl Batch {
    pub fn to_json(&self) -> String {
        let events = self
            .events
            .iter()
            .map(|e| e.to_json())
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"events\":[{}],\"next_cursor\":{},\"head\":{},\"truncated\":{},\
             \"dropped_events\":{},\"closed\":{}}}",
            events, self.next_cursor, self.head, self.truncated, self.dropped_events, self.closed,
        )
    }
}

/// Ciclo de comando abierto (cierto si lo abrió `133;C`, inferido si
/// lo abrió la salida visible sin marca).
#[derive(Clone, Copy, Debug)]
struct Cycle {
    id: u64,
    started_seq: Option<u64>,
    /// Ya se emitió el indicio sin cierre de la ventana de silencio
    /// actual (BEG-086); lo limpia cualquier actividad nueva.
    quiet_noted: bool,
}

/// Analizador mínimo de la salida: extrae texto plano (para patrones
/// y para saber si hay actividad) y las marcas OSC 133, en orden.
/// El resto de secuencias (CSI, otros OSC, cadenas opacas DCS/APC/PM/
/// SOS, escapes de un carácter) se consume sin contar como texto,
/// igual que en `screen.rs`: un cursor que se mueve no es salida de
/// un comando ni puede disparar un patrón.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PState {
    Ground,
    Esc,
    EscInter,
    Charset,
    Csi,
    Osc,
    OscEsc,
    Str,
    StrEsc,
}

/// Rastreador puro del fin de comando: se alimenta con trozos de
/// salida y con ticks de reloj explícitos, y acumula el registro
/// retenido. Sin hilos ni relojes propios (eso es [`NoticeStore`]).
pub struct Tracker {
    config: NoticeConfig,
    events: VecDeque<NoticeEvent>,
    dropped_events: u64,
    next_seq: u64,
    next_command_id: u64,
    current: Option<Cycle>,
    prompt_seen: bool,
    closed: bool,
    has_activity: bool,
    last_activity_ms: u64,
    /// Texto aún no clasificado: aloja el posible prefijo de patrón
    /// partido entre trozos (cola de `holdback` caracteres).
    text_buf: String,
    holdback: usize,
    // Analizador de secuencias.
    state: PState,
    pending: Vec<u8>,
    text_cur: String,
    osc_buf: String,
    osc_overflow: bool,
}

impl Tracker {
    pub fn new(mut config: NoticeConfig) -> Self {
        if config.end_pattern.as_deref() == Some("") {
            config.end_pattern = None;
        }
        if config.prompt_pattern.as_deref() == Some("") {
            config.prompt_pattern = None;
        }
        if config.silence_ms == 0 {
            config.silence_ms = DEFAULT_SILENCE_MS;
        }
        if config.max_events == 0 {
            config.max_events = 1;
        }
        let holdback = [config.end_pattern.as_ref(), config.prompt_pattern.as_ref()]
            .into_iter()
            .flatten()
            .map(|p| p.chars().count().saturating_sub(1))
            .max()
            .unwrap_or(0);
        Tracker {
            config,
            events: VecDeque::new(),
            dropped_events: 0,
            next_seq: 1,
            next_command_id: 1,
            current: None,
            prompt_seen: false,
            closed: false,
            has_activity: false,
            last_activity_ms: 0,
            text_buf: String::new(),
            holdback,
            state: PState::Ground,
            pending: Vec::new(),
            text_cur: String::new(),
            osc_buf: String::new(),
            osc_overflow: false,
        }
    }

    pub fn head(&self) -> u64 {
        self.next_seq - 1
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Eventos expulsados del retenido por falta de hueco
    /// (BEG-031: el resumen de presión los declara agregados).
    pub fn dropped_events(&self) -> u64 {
        self.dropped_events
    }

    /// Instante (reloj del sistema, ms) en el que el silencio ya
    /// sería indicio, si hay ciclo abierto con actividad; `None`
    /// en caso contrario (sin ciclo el silencio no dice nada). Lo
    /// usa el hilo de silencio para dormir sin temporizador en
    /// reposo en vez de despertar cada 50 ms para nada (BEG-031).
    pub fn silence_deadline_ms(&self) -> Option<u64> {
        // Todo ciclo abierto tiene plazo: en uno inferido el tick
        // cierra como indicio; en uno cierto por `133;C` solo anota
        // el indicio sin cierre (BEG-086) y su `D` tardío enlaza.
        // Ya anotado en esta ventana no hay nada que esperar hasta
        // que llegue actividad nueva (el `feed` despierta al hilo).
        let cyc = self.current?;
        if self.closed || !self.has_activity || cyc.quiet_noted {
            return None;
        }
        Some(self.last_activity_ms.saturating_add(self.config.silence_ms))
    }

    /// La sesión no producirá más eventos (fin o revocación): las
    /// esperas en curso despiertan con lo retenido hasta aquí.
    pub fn mark_closed(&mut self) {
        self.closed = true;
    }

    /// Eventos retenidos ahora mismo (para pruebas y diagnóstico).
    #[allow(dead_code)]
    pub fn retained(&self) -> Vec<NoticeEvent> {
        self.events.iter().cloned().collect()
    }

    /// Lote desde el cursor `since`. `Err(head)` si el cursor está
    /// por delante de la cabeza (cursor de otra vida: se declara).
    pub fn batch_since(&self, since: u64) -> Result<Batch, u64> {
        let head = self.head();
        if since > head {
            return Err(head);
        }
        let first_seq = self.events.front().map(|e| e.seq).unwrap_or(head + 1);
        let truncated = since + 1 < first_seq;
        let events: Vec<NoticeEvent> = self
            .events
            .iter()
            .filter(|e| e.seq > since)
            .cloned()
            .collect();
        let next_cursor = events.last().map(|e| e.seq).unwrap_or(since);
        Ok(Batch {
            events,
            next_cursor,
            head,
            truncated,
            dropped_events: self.dropped_events,
            closed: self.closed,
        })
    }
}

impl Tracker {
    fn alloc_command_id(&mut self) -> u64 {
        let id = self.next_command_id;
        self.next_command_id += 1;
        id
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        kind: EventKind,
        command_id: u64,
        started_seq: Option<u64>,
        certainty: Certainty,
        origin: Origin,
        code: Option<i32>,
        silence_ms: Option<u64>,
        emitted: &mut Vec<NoticeEvent>,
    ) -> NoticeEvent {
        let ev = NoticeEvent {
            seq: self.next_seq,
            kind,
            command_id,
            started_seq,
            certainty,
            origin,
            code,
            silence_ms,
        };
        self.next_seq += 1;
        self.events.push_back(ev.clone());
        while self.events.len() > self.config.max_events {
            self.events.pop_front();
            self.dropped_events += 1;
        }
        emitted.push(ev.clone());
        ev
    }

    fn open_inferred(&mut self) {
        let id = self.alloc_command_id();
        self.current = Some(Cycle {
            id,
            started_seq: None,
            quiet_noted: false,
        });
        self.prompt_seen = false;
    }

    /// Texto visible fuera de patrones: abre un ciclo inferido salvo
    /// que sea solo espacio en blanco (el salto antes del prompt no
    /// es un comando; la heurística queda declarada en el módulo).
    fn classify_output(&mut self, text: &str) {
        if self.current.is_none() && text.chars().any(|c| !c.is_whitespace()) {
            self.open_inferred();
        }
    }

    fn finish_indicia(
        &mut self,
        origin: Origin,
        silence_ms: Option<u64>,
        emitted: &mut Vec<NoticeEvent>,
    ) {
        let (id, started_seq) = match self.current.take() {
            Some(cyc) => (cyc.id, cyc.started_seq),
            None => (self.alloc_command_id(), None),
        };
        self.push(
            EventKind::CommandFinished,
            id,
            started_seq,
            Certainty::Indication,
            origin,
            None,
            silence_ms,
            emitted,
        );
    }

    /// Indicio sin cierre sobre el ciclo cierto abierto
    /// (BEG-086): mismo `command_id`/`started_seq`, sin tocar el
    /// ciclo, una sola vez por ventana de silencio. Un `CommandFinished`
    /// aquí robaría el cierre al `D` tardío y desbloquearía a los
    /// consumidores que tratan todo fin como terminal.
    fn note_waiting(
        &mut self,
        origin: Origin,
        silence_ms: Option<u64>,
        emitted: &mut Vec<NoticeEvent>,
    ) {
        let Some(cyc) = self.current else { return };
        if cyc.quiet_noted {
            return;
        }
        self.push(
            EventKind::CommandWaiting,
            cyc.id,
            cyc.started_seq,
            Certainty::Indication,
            origin,
            None,
            silence_ms,
            emitted,
        );
        if let Some(cyc) = self.current.as_mut() {
            cyc.quiet_noted = true;
        }
    }

    fn certain_cycle_open(&self) -> bool {
        matches!(self.current, Some(cyc) if cyc.started_seq.is_some())
    }

    /// Retorno del prompt (marca `133;A` o patrón de prompt): con
    /// ciclo inferido abierto lo cierra como indicio; sobre un ciclo
    /// cierto solo anota el indicio sin cierre (BEG-086); sin ciclo,
    /// el prompt repetido tras uno ya visto delata un comando
    /// silencioso o vacío y también es indicio; el primer prompt
    /// solo se anota.
    fn prompt_trigger(&mut self, origin: Origin, emitted: &mut Vec<NoticeEvent>) {
        if self.certain_cycle_open() {
            self.note_waiting(origin, None, emitted);
            self.prompt_seen = true;
            return;
        }
        if self.current.is_some() || self.prompt_seen {
            self.finish_indicia(origin, None, emitted);
        }
        self.prompt_seen = true;
    }

    fn pattern_trigger(&mut self, emitted: &mut Vec<NoticeEvent>) {
        if self.certain_cycle_open() {
            self.note_waiting(Origin::Pattern, None, emitted);
        } else {
            self.finish_indicia(Origin::Pattern, None, emitted);
        }
        self.prompt_seen = false;
    }

    fn start_certain(&mut self, emitted: &mut Vec<NoticeEvent>) {
        match self.current {
            // C duplicado sobre un ciclo ya cierto: se ignora.
            Some(cyc) if cyc.started_seq.is_some() => {}
            // El prompt visible (o la salida previa) abrió un ciclo
            // inferido: la marca C lo confirma con su comienzo en
            // el mismo command_id en vez de perderse (BEG-086).
            Some(cyc) => {
                let ev = self.push(
                    EventKind::CommandStarted,
                    cyc.id,
                    None,
                    Certainty::Certain,
                    Origin::Osc133C,
                    None,
                    None,
                    emitted,
                );
                self.current = Some(Cycle {
                    id: cyc.id,
                    started_seq: Some(ev.seq),
                    quiet_noted: cyc.quiet_noted,
                });
            }
            None => {
                let id = self.alloc_command_id();
                let ev = self.push(
                    EventKind::CommandStarted,
                    id,
                    None,
                    Certainty::Certain,
                    Origin::Osc133C,
                    None,
                    None,
                    emitted,
                );
                self.current = Some(Cycle {
                    id,
                    started_seq: Some(ev.seq),
                    quiet_noted: false,
                });
            }
        }
        self.prompt_seen = false;
    }

    fn finish_certain(&mut self, code: Option<i32>, emitted: &mut Vec<NoticeEvent>) {
        let (id, started_seq) = match self.current.take() {
            Some(cyc) => (cyc.id, cyc.started_seq),
            None => (self.alloc_command_id(), None),
        };
        self.push(
            EventKind::CommandFinished,
            id,
            started_seq,
            Certainty::Certain,
            Origin::Osc133D,
            code,
            None,
            emitted,
        );
        self.prompt_seen = false;
    }

    /// Reloj explícito: si un ciclo abierto lleva `silence_ms` sin
    /// actividad, el silencio avisa una vez. En un ciclo inferido
    /// lo cierra como indicio; en uno cierto por `133;C` solo anota
    /// el indicio sin cierre (BEG-086, antes BEG-046): su `D`
    /// tardío debe enlazar con el comienzo, no nacer huérfano tras
    /// un cierre. Fuera de un ciclo abierto el silencio no dice
    /// nada (una shell en espera también calla) y no genera evento.
    pub fn tick(&mut self, now_ms: u64) -> Vec<NoticeEvent> {
        let mut emitted = Vec::new();
        if !self.has_activity
            || now_ms < self.last_activity_ms.saturating_add(self.config.silence_ms)
        {
            return emitted;
        }
        match self.current {
            Some(cyc) if cyc.started_seq.is_none() => {
                let silence = self.config.silence_ms;
                self.finish_indicia(Origin::Silence, Some(silence), &mut emitted);
                self.prompt_seen = false;
            }
            Some(cyc) if cyc.started_seq.is_some() && !cyc.quiet_noted => {
                let silence = self.config.silence_ms;
                self.note_waiting(Origin::Silence, Some(silence), &mut emitted);
            }
            _ => {}
        }
        emitted
    }

    /// Alimenta un trozo de salida de la PTY en el instante `now_ms`.
    /// Devuelve los eventos nuevos emitidos por este trozo.
    pub fn feed_bytes(&mut self, bytes: &[u8], now_ms: u64) -> Vec<NoticeEvent> {
        let mut emitted = Vec::new();
        if !bytes.is_empty() {
            self.has_activity = true;
            self.last_activity_ms = now_ms;
            // Actividad nueva: la ventana de silencio cambia y un
            // próximo silencio prolongado vuelve a anotar (BEG-086).
            if let Some(cyc) = self.current.as_mut() {
                cyc.quiet_noted = false;
            }
        }
        // UTF-8 partido entre trozos: mismo recompose que `screen`.
        self.pending.extend_from_slice(bytes);
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(s) => {
                    let text = s.to_owned();
                    self.pending.clear();
                    for c in text.chars() {
                        self.process_char(c, &mut emitted);
                    }
                    break;
                }
                Err(e) => {
                    let valid = e.valid_up_to();
                    let text = String::from_utf8_lossy(&self.pending[..valid]).into_owned();
                    for c in text.chars() {
                        self.process_char(c, &mut emitted);
                    }
                    match e.error_len() {
                        Some(len) => {
                            self.process_char('\u{FFFD}', &mut emitted);
                            self.pending.drain(..valid + len);
                        }
                        None => {
                            self.pending.drain(..valid);
                            break;
                        }
                    }
                }
            }
        }
        self.flush_text(&mut emitted);
        emitted
    }

    fn flush_text(&mut self, emitted: &mut Vec<NoticeEvent>) {
        if !self.text_cur.is_empty() {
            let seg = std::mem::take(&mut self.text_cur);
            self.handle_text(&seg, emitted);
        }
    }

    /// Busca los patrones configurados en el texto acumulado (con la
    /// cola retenida entre trozos), clasifica lo anterior a cada
    /// coincidencia como salida y aplica el disparador en orden.
    fn handle_text(&mut self, seg: &str, emitted: &mut Vec<NoticeEvent>) {
        self.text_buf.push_str(seg);
        loop {
            let prompt_at = self
                .config
                .prompt_pattern
                .as_ref()
                .and_then(|p| self.text_buf.find(p.as_str()));
            let end_at = self
                .config
                .end_pattern
                .as_ref()
                .and_then(|p| self.text_buf.find(p.as_str()));
            let (idx, pat_len, is_pattern) = match (prompt_at, end_at) {
                (Some(p), Some(e)) => {
                    if e <= p {
                        (e, self.config.end_pattern.as_ref().unwrap().len(), true)
                    } else {
                        (p, self.config.prompt_pattern.as_ref().unwrap().len(), false)
                    }
                }
                (Some(p), None) => (p, self.config.prompt_pattern.as_ref().unwrap().len(), false),
                (None, Some(e)) => (e, self.config.end_pattern.as_ref().unwrap().len(), true),
                (None, None) => break,
            };
            let before: String = self.text_buf[..idx].to_string();
            if !before.is_empty() {
                self.classify_output(&before);
            }
            self.text_buf.drain(..idx + pat_len);
            if is_pattern {
                self.pattern_trigger(emitted);
            } else {
                self.prompt_trigger(Origin::PromptPatternReturn, emitted);
            }
        }
        // Sin coincidencia completa: clasifica todo salvo la cola
        // que aún puede ser el prefijo de un patrón partido.
        let nchars = self.text_buf.chars().count();
        if nchars > self.holdback {
            let cut_at = nchars - self.holdback;
            let byte_cut = self
                .text_buf
                .char_indices()
                .nth(cut_at)
                .map(|(i, _)| i)
                .unwrap_or(self.text_buf.len());
            let before: String = self.text_buf[..byte_cut].to_string();
            self.text_buf.drain(..byte_cut);
            self.classify_output(&before);
        }
    }

    fn process_char(&mut self, c: char, emitted: &mut Vec<NoticeEvent>) {
        if c == '\u{18}' || c == '\u{1A}' {
            // CAN/SUB abortan la secuencia en curso (y su OSC).
            self.state = PState::Ground;
            self.osc_buf.clear();
            self.osc_overflow = false;
            return;
        }
        match self.state {
            PState::Ground => match c {
                '\u{1B}' => self.state = PState::Esc,
                '\r' | '\n' | '\t' => self.text_cur.push(c),
                _ if c.is_control() => {}
                _ => self.text_cur.push(c),
            },
            PState::Esc => match c {
                '\u{1B}' => {}
                '[' => self.state = PState::Csi,
                ']' => {
                    self.osc_buf.clear();
                    self.osc_overflow = false;
                    self.state = PState::Osc;
                }
                'P' | 'X' | '^' | '_' => self.state = PState::Str,
                '(' | ')' | '*' | '+' => self.state = PState::Charset,
                '#' | '%' => self.state = PState::EscInter,
                _ if ('\u{20}'..='\u{2F}').contains(&c) => self.state = PState::EscInter,
                _ => self.state = PState::Ground,
            },
            PState::EscInter => {
                if ('\u{30}'..='\u{7E}').contains(&c) || !('\u{20}'..='\u{2F}').contains(&c) {
                    self.state = PState::Ground;
                }
            }
            PState::Charset => self.state = PState::Ground,
            PState::Csi => match c {
                '\u{40}'..='\u{7E}' => self.state = PState::Ground,
                '\u{1B}' => self.state = PState::Esc,
                _ => {}
            },
            PState::Osc => match c {
                '\u{7}' => {
                    self.state = PState::Ground;
                    self.finish_osc(emitted);
                }
                '\u{1B}' => self.state = PState::OscEsc,
                _ => {
                    if self.osc_buf.chars().count() < MAX_OSC_CHARS {
                        self.osc_buf.push(c);
                    } else {
                        self.osc_overflow = true;
                    }
                }
            },
            PState::OscEsc => match c {
                '\\' => {
                    self.state = PState::Ground;
                    self.finish_osc(emitted);
                }
                _ => {
                    self.state = PState::Esc;
                    self.process_char(c, emitted);
                }
            },
            PState::Str => {
                if c == '\u{1B}' {
                    self.state = PState::StrEsc;
                }
            }
            PState::StrEsc => match c {
                '\\' => self.state = PState::Ground,
                _ => {
                    self.state = PState::Esc;
                    self.process_char(c, emitted);
                }
            },
        }
    }

    /// Cierra una secuencia OSC: solo las `133` de FinalTerm generan
    /// evento (o disparador); cualquier otra carga se descarta sin
    /// entrar en el registro ni en el texto.
    fn finish_osc(&mut self, emitted: &mut Vec<NoticeEvent>) {
        let payload = std::mem::take(&mut self.osc_buf);
        let overflow = self.osc_overflow;
        self.osc_overflow = false;
        if overflow {
            return;
        }
        let mut fields = payload.split(';');
        if fields.next() != Some("133") {
            return;
        }
        self.flush_text(emitted);
        match fields.next() {
            Some("A") => self.prompt_trigger(Origin::Osc133APrompt, emitted),
            Some("C") => self.start_certain(emitted),
            Some("D") => {
                let code = fields.next().and_then(|f| f.trim().parse::<i32>().ok());
                self.finish_certain(code, emitted);
            }
            _ => {}
        }
    }
}

/// Almacén compartido del registro: un [`Tracker`] tras `Mutex` con
/// `Condvar` para las esperas por cursor. Lo alimentan el hilo lector
/// de la PTY (`feed`) y el tick de silencio (`tick`); lo consultan los
/// clientes. La espera vencida o cancelada no consume eventos: el
/// cursor vive en el cliente y el lote se recalcula en cada petición.
pub struct NoticeStore {
    tracker: Mutex<Tracker>,
    cond: Condvar,
}

impl NoticeStore {
    pub fn new(config: NoticeConfig) -> Self {
        NoticeStore {
            tracker: Mutex::new(Tracker::new(config)),
            cond: Condvar::new(),
        }
    }

    fn now_ms(&self) -> u64 {
        SystemClock.now_ms()
    }

    /// Alimenta un trozo de salida y despierta a los que esperan.
    /// Devuelve los eventos nuevos (para el registro de evidencia).
    /// El aviso es incondicional (BEG-031): cada trozo mueve el
    /// plazo de silencio que `await_silence_tick` está esperando;
    /// quien espera eventos se despierta, reevalúa y vuelve a
    /// dormir si aún no hay nada.
    pub fn feed(&self, bytes: &[u8]) -> Vec<NoticeEvent> {
        let emitted = {
            let mut t = self.tracker.lock().unwrap();
            t.feed_bytes(bytes, self.now_ms())
        };
        self.cond.notify_all();
        emitted
    }

    /// Eventos expulsados del retenido por falta de hueco.
    pub fn dropped_events(&self) -> u64 {
        self.tracker.lock().unwrap().dropped_events()
    }

    #[allow(dead_code)]
    pub fn is_closed(&self) -> bool {
        self.tracker.lock().unwrap().is_closed()
    }

    /// Bloquea hasta que el silencio venza de verdad (o la fuente
    /// se cierre) y entonces hace el tick una vez. Sin ciclo con
    /// actividad duerme en el `Condvar` sin plazo: cero
    /// despertares en reposo, en vez del sondeo periódico de
    /// 50 ms (BEG-031). Devuelve los eventos del tick hecho, o
    /// `None` solo al cerrarse la fuente (el hilo del supervisor
    /// anota entonces cada emisión en la evidencia).
    pub fn await_silence_tick(&self) -> Option<Vec<NoticeEvent>> {
        let mut t = self.tracker.lock().unwrap();
        loop {
            if t.is_closed() {
                return None;
            }
            let now = self.now_ms();
            match t.silence_deadline_ms() {
                None => {
                    t = self.cond.wait(t).unwrap();
                }
                Some(deadline) if now < deadline => {
                    let remaining = Duration::from_millis(deadline - now);
                    let (guard, _) = self.cond.wait_timeout(t, remaining).unwrap();
                    t = guard;
                }
                Some(_) => {
                    let emitted = t.tick(now);
                    let any = !emitted.is_empty();
                    drop(t);
                    if any {
                        self.cond.notify_all();
                    }
                    return Some(emitted);
                }
            }
        }
    }

    /// Tick del silencio con el reloj del sistema. Conservado
    /// como API manual del almacén; el supervisor usa el hilo
    /// bloqueante `await_silence_tick` (BEG-031).
    #[allow(dead_code)]
    pub fn tick(&self) -> Vec<NoticeEvent> {
        let emitted = {
            let mut t = self.tracker.lock().unwrap();
            t.tick(self.now_ms())
        };
        if !emitted.is_empty() {
            self.cond.notify_all();
        }
        emitted
    }

    /// Cierra la fuente: las esperas en curso devuelven lo retenido.
    pub fn mark_closed(&self) {
        self.tracker.lock().unwrap().mark_closed();
        self.cond.notify_all();
    }

    #[allow(dead_code)]
    pub fn head(&self) -> u64 {
        self.tracker.lock().unwrap().head()
    }

    /// Lote inmediato desde `since` (sin esperar).
    pub fn snapshot_since(&self, since: u64) -> Result<Batch, u64> {
        self.tracker.lock().unwrap().batch_since(since)
    }

    /// Espera hasta que haya eventos tras `since`, venza `timeout`
    /// (`None` = sin límite) o se cierre la fuente. Un evento acaecido
    /// entre la consulta de la cabeza y esta llamada está retenido y
    /// se entrega al instante: no se pierde; y repetir la espera
    /// desde el cursor devuelto no entrega duplicados.
    pub fn wait_since(&self, since: u64, timeout: Option<Duration>) -> Result<Batch, u64> {
        let mut t = self.tracker.lock().unwrap();
        let head = t.head();
        if since > head {
            return Err(head);
        }
        let deadline = timeout.map(|d| Instant::now() + d);
        loop {
            let batch = t.batch_since(since).expect("cursor ya validado");
            if !batch.events.is_empty() || t.is_closed() {
                return Ok(batch);
            }
            match deadline {
                None => {
                    t = self.cond.wait(t).unwrap();
                }
                Some(dl) => {
                    let now = Instant::now();
                    if now >= dl {
                        return Ok(batch);
                    }
                    let (guard, _) = self.cond.wait_timeout(t, dl - now).unwrap();
                    t = guard;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const ESC: &str = "\u{1B}";
    const BEL: &str = "\u{7}";

    fn osc(payload: &str) -> String {
        format!("{ESC}]133;{payload}{BEL}")
    }

    fn cfg() -> NoticeConfig {
        NoticeConfig {
            end_pattern: None,
            prompt_pattern: None,
            silence_ms: 5_000,
            max_events: DEFAULT_MAX_EVENTS,
        }
    }

    fn finished(t: &Tracker) -> Vec<NoticeEvent> {
        t.retained()
            .into_iter()
            .filter(|e| e.kind == EventKind::CommandFinished)
            .collect()
    }

    #[test]
    fn osc133_paired_start_and_failed_code() {
        let mut t = Tracker::new(cfg());
        let out = t.feed_bytes(
            format!("{}{}salida\r\n{}{}", osc("C"), "", osc("D;3"), osc("A")).as_bytes(),
            0,
        );
        assert_eq!(out.len(), 2, "{out:?}");
        let (started, fin) = (&out[0], &out[1]);
        assert_eq!(started.kind, EventKind::CommandStarted);
        assert_eq!(started.certainty, Certainty::Certain);
        assert_eq!(started.origin, Origin::Osc133C);
        assert_eq!(fin.kind, EventKind::CommandFinished);
        assert_eq!(fin.certainty, Certainty::Certain);
        assert_eq!(fin.origin, Origin::Osc133D);
        assert_eq!(fin.code, Some(3));
        assert_eq!(fin.command_id, started.command_id);
        assert_eq!(fin.started_seq, Some(started.seq));
        // `A` tras el `D` no genera un segundo aviso.
        assert_eq!(finished(&t).len(), 1);
    }

    #[test]
    fn osc133_silent_command_certain_code_zero() {
        // Comando silencioso CON marcas: sin salida entre C y D;0.
        let mut t = Tracker::new(cfg());
        t.feed_bytes(format!("{}{}", osc("C"), osc("D;0")).as_bytes(), 100);
        let fins = finished(&t);
        assert_eq!(fins.len(), 1);
        assert_eq!(fins[0].certainty, Certainty::Certain);
        // El 0 viene de la marca: no es silencio confundido con éxito.
        assert_eq!(fins[0].code, Some(0));
    }

    #[test]
    fn osc133_d_without_code_and_without_start() {
        let mut t = Tracker::new(cfg());
        t.feed_bytes(osc("D").as_bytes(), 0);
        t.feed_bytes(osc("D;").as_bytes(), 10);
        t.feed_bytes(osc("D;7;aid=xyz").as_bytes(), 20);
        let fins = finished(&t);
        assert_eq!(fins.len(), 3);
        assert!(fins.iter().all(|f| f.certainty == Certainty::Certain));
        assert_eq!(fins[0].code, None);
        assert_eq!(fins[1].code, None);
        assert_eq!(fins[2].code, Some(7));
        // Sin `C` previa: desenparejados, declarados con null.
        assert!(fins.iter().all(|f| f.started_seq.is_none()));
        assert_eq!(fins[0].command_id, 1);
        assert_eq!(fins[2].command_id, 3);
    }

    #[test]
    fn osc133_st_terminator_and_split_chunks() {
        let mut t = Tracker::new(cfg());
        let st = format!("{ESC}]133;D;5{ESC}\\");
        let (a, b) = st.split_at(st.len() / 2);
        let e1 = t.feed_bytes(a.as_bytes(), 0);
        let e2 = t.feed_bytes(b.as_bytes(), 10);
        assert!(e1.is_empty());
        assert_eq!(e2.len(), 1);
        assert_eq!(e2[0].code, Some(5));
        // Otro OSC (52, portapapeles) se consume sin evento ni texto.
        let other = format!("{ESC}]52;c;aGVsbG8{BEL}");
        assert!(t.feed_bytes(other.as_bytes(), 20).is_empty());
        assert_eq!(t.head(), 1);
    }

    #[test]
    fn prompt_mark_on_certain_cycle_is_waiting_without_close() {
        // BEG-086: la marca A sin D previa sobre un ciclo cierto ya
        // no lo cierra como indicio (robaba el fin al D tardío):
        // es un indicio sin cierre del mismo comando, sin código.
        let mut t = Tracker::new(cfg());
        t.feed_bytes(format!("{}texto{}{}", osc("C"), "", osc("A")).as_bytes(), 0);
        assert!(
            finished(&t).is_empty(),
            "el prompt no cierra el ciclo cierto"
        );
        let waiting: Vec<NoticeEvent> = t
            .retained()
            .into_iter()
            .filter(|e| e.kind == EventKind::CommandWaiting)
            .collect();
        assert_eq!(waiting.len(), 1, "{waiting:?}");
        assert_eq!(waiting[0].certainty, Certainty::Indication);
        assert_eq!(waiting[0].origin, Origin::Osc133APrompt);
        assert_eq!(waiting[0].code, None, "un indicio nunca inventa éxito");
        assert_eq!(waiting[0].started_seq, Some(1));
    }

    #[test]
    fn no_marks_prompt_pattern_failed_command_is_indicia() {
        // Comando fallido SIN marcas: el prompt vuelve, pero el código
        // es desconocido — indicio con code null, jamás éxito.
        let mut t = Tracker::new(NoticeConfig {
            prompt_pattern: Some("$ ".into()),
            ..cfg()
        });
        t.feed_bytes(b"$ ", 0); // prompt inicial: sin evento
        assert!(t.retained().is_empty());
        t.feed_bytes(b"fallo\r\n$ ", 10);
        let fins = finished(&t);
        assert_eq!(fins.len(), 1);
        assert_eq!(fins[0].certainty, Certainty::Indication);
        assert_eq!(fins[0].origin, Origin::PromptPatternReturn);
        assert_eq!(fins[0].code, None);
        assert_eq!(fins[0].started_seq, None);
    }

    #[test]
    fn no_marks_silent_command_prompt_again_is_indicia() {
        let mut t = Tracker::new(NoticeConfig {
            prompt_pattern: Some("$ ".into()),
            ..cfg()
        });
        t.feed_bytes(b"$ ", 0);
        t.feed_bytes(b"$ ", 1_000); // nada entre prompts
        let fins = finished(&t);
        assert_eq!(fins.len(), 1);
        assert_eq!(fins[0].origin, Origin::PromptPatternReturn);
        assert_eq!(fins[0].code, None);
    }

    #[test]
    fn no_marks_end_pattern_split_across_chunks() {
        let mut t = Tracker::new(NoticeConfig {
            end_pattern: Some("FIN".into()),
            ..cfg()
        });
        assert!(t.feed_bytes(b"trabajo FI", 0).is_empty());
        let out = t.feed_bytes(b"N\r\n", 10);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].origin, Origin::Pattern);
        assert_eq!(out[0].certainty, Certainty::Indication);
        assert_eq!(out[0].code, None);
        assert_eq!(out[0].started_seq, None);
    }

    #[test]
    fn no_marks_silence_fires_once_and_only_inside_cycle() {
        let mut t = Tracker::new(cfg());
        // Sin ciclo abierto, el silencio no dice nada.
        assert!(t.tick(99_000).is_empty());
        t.feed_bytes(b"salida", 1_000);
        assert!(t.tick(5_999).is_empty(), "aún no van 5 s");
        let out = t.tick(6_000);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].origin, Origin::Silence);
        assert_eq!(out[0].silence_ms, Some(5_000));
        assert_eq!(out[0].code, None);
        // El ciclo ya cerró: más silencio no repite el aviso.
        assert!(t.tick(60_000).is_empty());
        assert_eq!(finished(&t).len(), 1);
    }

    #[test]
    fn control_sequences_are_not_command_output() {
        let mut t = Tracker::new(NoticeConfig {
            end_pattern: Some("FIN".into()),
            silence_ms: 100,
            ..cfg()
        });
        // Una cadena opaca APC con el literal dentro debe ignorarse;
        // sin texto visible tampoco se abre ciclo (el silencio
        // posterior no dispara).
        t.feed_bytes(format!("{ESC}_FIN{ESC}\\").as_bytes(), 0);
        assert!(t.tick(10_000).is_empty());
        assert!(t.retained().is_empty());
    }

    #[test]
    fn cursor_batches_are_disjoint_and_idempotent() {
        let mut t = Tracker::new(cfg());
        t.feed_bytes(format!("{}{}", osc("C"), osc("D;1")).as_bytes(), 0);
        let b0 = t.batch_since(0).unwrap();
        assert_eq!(b0.next_cursor, 2);
        assert!(!b0.truncated);
        // Releer desde el mismo cursor: lo mismo (idempotente).
        assert_eq!(t.batch_since(0).unwrap(), b0);
        // Avanzando el cursor: nada se repite.
        let b2 = t.batch_since(b0.next_cursor).unwrap();
        assert!(b2.events.is_empty());
        assert_eq!(b2.next_cursor, 2, "el cursor vencido no se mueve");
        assert_eq!(b2.head, 2);
        // Cursor por delante: error declarado con la cabeza.
        assert_eq!(t.batch_since(99), Err(2));
    }

    #[test]
    fn eviction_declares_truncation() {
        let mut c = cfg();
        c.max_events = 2;
        let mut t = Tracker::new(c);
        for _ in 0..3 {
            t.feed_bytes(osc("D;1").as_bytes(), 0);
        }
        let b = t.batch_since(0).unwrap();
        assert!(b.truncated, "el seq 1 ya no está retenido: {b:?}");
        assert_eq!(b.dropped_events, 1);
        assert_eq!(b.events.len(), 2);
        assert_eq!(b.events[0].seq, 2);
        // Desde el hueco exacto no hay truncamiento.
        assert!(!t.batch_since(1).unwrap().truncated);
    }

    #[test]
    fn store_wait_expired_then_repeated_from_cursor() {
        let store = Arc::new(NoticeStore::new(cfg()));
        // Espera que vence sin eventos: cursor intacto, nada consumido.
        let empty = store
            .wait_since(0, Some(Duration::from_millis(30)))
            .unwrap();
        assert!(empty.events.is_empty());
        assert_eq!(empty.next_cursor, 0);
        // El evento rápido llega después (entre consulta y suscripción).
        store.feed(format!("{}{}", osc("C"), osc("D;9")).as_bytes());
        let got = store
            .wait_since(empty.next_cursor, Some(Duration::from_secs(2)))
            .unwrap();
        assert_eq!(got.events.len(), 2);
        assert_eq!(got.events[1].code, Some(9));
        // Repetir avanzando el cursor no repite el aviso.
        let again = store
            .wait_since(got.next_cursor, Some(Duration::from_millis(30)))
            .unwrap();
        assert!(again.events.is_empty());
        assert_eq!(again.next_cursor, got.next_cursor);
    }

    #[test]
    fn store_wait_wakes_with_late_event() {
        let store = Arc::new(NoticeStore::new(cfg()));
        let head_at_query = store.head();
        let s2 = Arc::clone(&store);
        let waiter = std::thread::spawn(move || {
            s2.wait_since(head_at_query, Some(Duration::from_secs(5)))
                .unwrap()
        });
        std::thread::sleep(Duration::from_millis(50));
        store.feed(osc("D;4").as_bytes());
        let got = waiter.join().unwrap();
        assert_eq!(got.events.len(), 1);
        assert_eq!(got.events[0].code, Some(4));
        // Cursor futuro: error declarado.
        assert_eq!(store.wait_since(99, Some(Duration::from_millis(1))), Err(1));
    }

    #[test]
    fn late_d_after_silence_links_with_c_single_certain_close() {
        // BEG-046+BEG-086: C a t=1000, cinco segundos sin salida y
        // D tardío. El silencio no cierra ni olvida la identidad
        // abierta: anota un indicio sin cierre del mismo comando y
        // el D enlaza con su C con exactamente un cierre cierto.
        let mut t = Tracker::new(cfg());
        let started = t.feed_bytes(osc("C").as_bytes(), 1_000);
        assert_eq!(started.len(), 1, "{started:?}");
        assert_eq!(started[0].kind, EventKind::CommandStarted);
        // Aún no van los 5 s; al vencerlos hay indicio sin cierre.
        assert!(t.tick(5_999).is_empty());
        let noted = t.tick(6_000);
        assert_eq!(noted.len(), 1, "{noted:?}");
        assert_eq!(noted[0].kind, EventKind::CommandWaiting);
        assert_eq!(noted[0].origin, Origin::Silence);
        assert_eq!(noted[0].command_id, started[0].command_id);
        assert_eq!(noted[0].started_seq, Some(started[0].seq));
        assert!(
            t.tick(61_000).is_empty(),
            "la identidad persiste tras el silencio, sin repetir el indicio"
        );
        assert_eq!(t.head(), 2, "comienzo e indicio retenidos, ningún fin");
        assert!(finished(&t).is_empty());
        // D tardío con código 7: enlaza con el C original.
        let out = t.feed_bytes(osc("D;7").as_bytes(), 62_000);
        assert_eq!(out.len(), 1, "{out:?}");
        let fin = &out[0];
        assert_eq!(fin.kind, EventKind::CommandFinished);
        assert_eq!(fin.certainty, Certainty::Certain);
        assert_eq!(fin.origin, Origin::Osc133D);
        assert_eq!(fin.code, Some(7));
        assert_eq!(fin.command_id, started[0].command_id);
        assert_eq!(fin.started_seq, Some(started[0].seq));
        assert_eq!(finished(&t).len(), 1, "exactamente un cierre en total");
        // Releer por cursor: idempotente desde 0, vacío avanzando.
        let b0 = t.batch_since(0).unwrap();
        assert_eq!(t.batch_since(0).unwrap(), b0);
        let b2 = t.batch_since(b0.next_cursor).unwrap();
        assert!(b2.events.is_empty());
        assert_eq!(b2.next_cursor, b0.next_cursor);
    }

    #[test]
    fn silence_without_marks_remains_indication() {
        // Contraste BEG-046 (AC3): sin marcas, el silencio sigue
        // siendo un indicio sin código, distinto del cierre cierto.
        let mut t = Tracker::new(cfg());
        t.feed_bytes(b"salida", 1_000);
        let out = t.tick(6_000);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].certainty, Certainty::Indication);
        assert_eq!(out[0].origin, Origin::Silence);
        assert_eq!(out[0].code, None);
        assert_eq!(out[0].started_seq, None);
        assert!(t.tick(60_000).is_empty(), "sin repetir el indicio");
    }

    #[test]
    fn beg086_visible_prompt_before_c_does_not_swallow_start() {
        // AC1: el texto visible del prompt («$ ») abre un ciclo
        // inferido; la marca C posterior debe confirmar ESE ciclo
        // (mismo command_id, con su command_started) y no perder su
        // secuencia: el D enlaza con el C pese al prompt previo.
        let mut t = Tracker::new(cfg());
        assert!(t.feed_bytes(b"$ ", 0).is_empty());
        let started = t.feed_bytes(osc("C").as_bytes(), 10);
        assert_eq!(
            started.len(),
            1,
            "C confirma el ciclo del prompt: {started:?}"
        );
        assert_eq!(started[0].kind, EventKind::CommandStarted);
        t.feed_bytes(b"salida\r\n", 20);
        let out = t.feed_bytes(osc("D;7").as_bytes(), 30);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].code, Some(7));
        assert_eq!(out[0].command_id, started[0].command_id);
        assert_eq!(out[0].started_seq, Some(started[0].seq));
        assert_eq!(finished(&t).len(), 1);
    }

    #[test]
    fn beg086_prompt_mark_between_c_and_d_keeps_linkage() {
        // AC1: una marca A (prompt) entre C y D no roba el cierre:
        // queda como indicio sin cierre del mismo comando y el D
        // tardío conserva código y started_seq del C.
        let mut t = Tracker::new(cfg());
        let started = t.feed_bytes(osc("C").as_bytes(), 0);
        t.feed_bytes(b"x\r\n", 10);
        let on_prompt = t.feed_bytes(osc("A").as_bytes(), 20);
        assert_eq!(on_prompt.len(), 1, "{on_prompt:?}");
        assert_eq!(on_prompt[0].kind, EventKind::CommandWaiting);
        assert_eq!(on_prompt[0].origin, Origin::Osc133APrompt);
        assert_eq!(on_prompt[0].command_id, started[0].command_id);
        assert_eq!(on_prompt[0].started_seq, Some(started[0].seq));
        assert_eq!(on_prompt[0].code, None);
        assert!(
            finished(&t).is_empty(),
            "el prompt no cierra el ciclo cierto"
        );
        let out = t.feed_bytes(osc("D;7").as_bytes(), 30);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].code, Some(7));
        assert_eq!(out[0].command_id, started[0].command_id);
        assert_eq!(out[0].started_seq, Some(started[0].seq));
        assert_eq!(finished(&t).len(), 1, "una sola transición final cierta");
    }

    #[test]
    fn beg086_silence_on_certain_cycle_notes_without_closing() {
        // AC2: vencido el silencio sobre un ciclo con C hay indicio
        // (origen silence, sin código) asociado al mismo comando,
        // pero el ciclo sigue abierto: repetir el tick no duplica,
        // más salida permite un nuevo indicio y el D tardío enlaza.
        let mut t = Tracker::new(cfg());
        let started = t.feed_bytes(osc("C").as_bytes(), 1_000);
        t.feed_bytes(b"salida", 1_000);
        assert!(t.tick(5_999).is_empty());
        let noted = t.tick(6_000);
        assert_eq!(noted.len(), 1, "{noted:?}");
        assert_eq!(noted[0].kind, EventKind::CommandWaiting);
        assert_eq!(noted[0].origin, Origin::Silence);
        assert_eq!(noted[0].silence_ms, Some(5_000));
        assert_eq!(noted[0].code, None);
        assert_eq!(noted[0].command_id, started[0].command_id);
        assert_eq!(noted[0].started_seq, Some(started[0].seq));
        assert!(finished(&t).is_empty(), "indicio sin cierre");
        assert!(t.tick(61_000).is_empty(), "sin repetir el indicio");
        t.feed_bytes(b"mas", 62_000);
        let noted2 = t.tick(67_000);
        assert_eq!(noted2.len(), 1, "{noted2:?}");
        assert_eq!(noted2[0].kind, EventKind::CommandWaiting);
        assert_eq!(noted2[0].command_id, started[0].command_id);
        let out = t.feed_bytes(osc("D;7").as_bytes(), 68_000);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].code, Some(7));
        assert_eq!(out[0].started_seq, Some(started[0].seq));
        assert_eq!(finished(&t).len(), 1);
    }

    #[test]
    fn beg086_fragmented_equals_whole_and_reread_single_final() {
        // AC3+DoD: la misma secuencia con reloj simulado, entera o
        // troceada byte a byte (mismos instantes por paso), retiene
        // eventos idénticos; la relectura por cursor no duplica la
        // única transición final cierta de cada comando.
        let steps: Vec<(Vec<u8>, u64)> = vec![
            (b"$ ".to_vec(), 0),
            (osc("C").into_bytes(), 10),
            (b"trabajo\r\n".to_vec(), 20),
            // tick en 5020 (plazo de silencio) entre este paso y el siguiente
            (osc("A").into_bytes(), 5_030),
            (osc("D;7").into_bytes(), 5_040),
            (osc("A").into_bytes(), 5_050),
            (b"$ ".to_vec(), 5_060),
            (osc("C").into_bytes(), 5_070),
            (b"otro\r\n".to_vec(), 5_080),
            (osc("D;0").into_bytes(), 5_090),
            (osc("A").into_bytes(), 5_100),
        ];
        let mut whole = Tracker::new(cfg());
        for (i, (bytes, now)) in steps.iter().enumerate() {
            whole.feed_bytes(bytes, *now);
            if i == 2 {
                assert_eq!(whole.tick(5_020).len(), 1, "indicio de silencio");
            }
        }
        let mut frag = Tracker::new(cfg());
        for (i, (bytes, now)) in steps.iter().enumerate() {
            for b in bytes {
                frag.feed_bytes(&[*b], *now);
            }
            if i == 2 {
                assert_eq!(frag.tick(5_020).len(), 1, "indicio de silencio");
            }
        }
        assert_eq!(
            whole.retained(),
            frag.retained(),
            "fragmentar no cambia el registro"
        );
        let fins: Vec<NoticeEvent> = whole
            .retained()
            .into_iter()
            .filter(|e| e.kind == EventKind::CommandFinished && e.certainty == Certainty::Certain)
            .collect();
        let kinds: Vec<EventKind> = whole.retained().iter().map(|e| e.kind).collect();
        assert_eq!(
            kinds,
            [
                EventKind::CommandStarted,
                EventKind::CommandWaiting,
                EventKind::CommandWaiting,
                EventKind::CommandFinished,
                EventKind::CommandStarted,
                EventKind::CommandFinished,
            ],
            "silencio y prompt anotan sin cerrar; un fin cierto por comando"
        );
        assert_eq!(fins.len(), 2, "una transición final cierta por comando");
        assert_eq!(fins[0].code, Some(7));
        assert_eq!(fins[1].code, Some(0));
        assert!(fins.iter().all(|f| f.started_seq.is_some()), "{fins:?}");
        assert_ne!(fins[0].command_id, fins[1].command_id);
        // Relectura desde cursor: idempotente y sin duplicar al avanzar.
        let b0 = whole.batch_since(0).unwrap();
        assert_eq!(whole.batch_since(0).unwrap(), b0);
        let bnext = whole.batch_since(b0.next_cursor).unwrap();
        assert!(bnext.events.is_empty());
        assert_eq!(bnext.next_cursor, b0.next_cursor);
    }

    #[test]
    fn event_json_declares_nulls() {
        let ev = NoticeEvent {
            seq: 3,
            kind: EventKind::CommandFinished,
            command_id: 2,
            started_seq: None,
            certainty: Certainty::Indication,
            origin: Origin::Silence,
            code: None,
            silence_ms: Some(5_000),
        };
        assert_eq!(
            ev.to_json(),
            "{\"seq\":3,\"kind\":\"command_finished\",\"command_id\":2,\
             \"started_seq\":null,\"certainty\":\"indication\",\"origin\":\"silence\",\
             \"code\":null,\"silence_ms\":5000}"
        );
    }
}
