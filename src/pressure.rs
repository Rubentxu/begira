//! BEG-031 — Presión de cola de una sesión acompañada: cuánto cuesta
//! mantener la ayuda activa, separado por causa, sin bloquear nunca
//! la entrada del origen.
//!
//! Compone, no duplica: los almacenes ya acotados de la casa
//! (ventana de evidencia BEG-005, correlador BEG-015, trazas
//! BEG-029, avisos BEG-003) conservan sus propios presupuestos y
//! contadores `dropped_*`; este módulo añade la gobernanza de la
//! entrega **entre** el origen y su evaluación local:
//!
//! - Una cola acotada (`MAX_PENDING` entradas y
//!   `MAX_BUFFERED_BYTES` bytes) entre quien produce y quien
//!   evalúa. Ofrecer nunca bloquea: solo toma el cerrojo un
//!   instante; si no cabe, el excedente se descarta **contado**
//!   (`dropped_overflow`/`dropped_bytes`), jamás en silencio —
//!   el mismo vocabulario declarado del arreglo de la fuga.
//! - Agrupación (coalescing) por identidad `(fuente, clave)`: los
//!   cambios repetidos de la misma identidad pendientes a la vez
//!   se funden en una sola entrega. Con [`Coalesce::Append`] los
//!   trozos de un flujo se concatenan (no se pierde ningún byte al
//!   agrupar); con [`Coalesce::Replace`] manda el último cambio
//!   (una instantánea repetida no se evalúa dos veces).
//! - Pausa por fuente: el consumidor se salta las fuentes pausadas
//!   (sus entregas quedan retenidas en la cola, acotada y contada)
//!   y al reanudar las consume una sola vez, sin duplicar
//!   efectos. Pausar no reinicia la sesión ni toca al hijo.
//! - Libro de tiempos por causa, medido en el único punto donde
//!   cada tramo ocurre: espera del origen (de ofrecer a tomar),
//!   evaluación (el trabajo local del consumidor, registrado por
//!   quien evalúa), llamadas de herramienta salientes y modelo
//!   (inferencia **externa** atribuida; en el proceso local de
//!   Begira no hay LLM, así que aquí vale 0 salvo atribución
//!   explícita de un agente externo vía
//!   [`PressureQueue::record_model`]). En reposo no hay temporizador
//!   alguno en esta cola: tomar bloquea sobre un `Condvar` hasta
//!   que haya una entrega disponible o se cierre.
//!
//! BEG-047: retirada no es aplicada. `take_next` retira la entrega
//! de la cola pero esta sigue «en vuelo» hasta que el consumidor
//! confirma con [`PressureQueue::ack`] que ya alimentó pantalla y
//! avisos; mientras tanto el vaciado no se declara completo
//! (`await_drained` espera también el vuelo a cero) y el libro lo
//! expone como `in_flight`. Confirmar exige reconocer la secuencia:
//! un `ack` ajeno o repetido no cierra nada. La cota de vuelo es la
//! del consumidor (una entrega cada vez en el supervisor): acotada
//! por construcción, sin crecer la retención ni frenar al productor.
//!
//! La fuente cableada hoy en el supervisor es `pty` (el flujo de
//! salida que alimenta pantalla BEG-002 y avisos BEG-003; pausarla
//! deja de pagar su evaluación sin tocar al hijo). Las demás
//! fuentes existen como vocabulario cerrado y resumen honesto:
//! pausar una fuente sin consumidor cableado se rechaza declarado
//! (`source_not_queued`) en vez de fingir un efecto.
//!
//! BEG-081: la frontera de una marca distingue tres cortes de
//! bytes —pendientes (en cola o retirados sin aplicar),
//! aplicados (`ack`) y descartados— vía [`PressureQueue::fence`].
//! Un descarte en la época vigente deja la cobertura parcial
//! **aunque la cola se vacíe después** (aun si los bytes perdidos
//! eran invisibles, p. ej. BEL): solo una resincronización
//! acreditada ([`PressureQueue::accredit_resync`], p. ej. el RIS
//! que el consumidor acaba de aplicar, con su secuencia) abre una
//! época íntegra para las vistas futuras, sin reescribir las
//! fronteras ya tomadas.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// Revisión del resumen de presión, en cada salida.
pub const REVISION: &str = "begira.presion/1";
/// Máximo de entregas pendientes en la cola.
pub const MAX_PENDING: usize = 256;
/// Máximo de bytes retenidos a la vez (suma de cargas pendientes).
pub const MAX_BUFFERED_BYTES: usize = 256 * 1024;
/// Máximo de fotos de descarte por secuencia retenidas (BEG-109):
/// una por entrega asignada; sin cota crecerían sin límite si el
/// consumidor dejara de confirmar/aplicar. Al llenarla se olvida
/// la más antigua y acreditar hasta una secuencia olvidada falla
/// cerrado (no acredita nada), como ya documenta
/// [`PressureQueue::accredit_resync`].
pub const MAX_DROPPED_SEQ_SNAPSHOTS: usize = 4096;

/// Fuente de cambios acompañados: vocabulario cerrado.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SourceKind {
    /// Flujo de salida de la PTY (pantalla BEG-002 + avisos
    /// BEG-003): la única con consumidor cableado hoy.
    Pty,
    /// Vista de pantalla evaluada (guía BEG-004/uat BEG-008 leen
    /// bajo demanda; su pausa propia es `/guide/pause`).
    Screen,
    /// Avisos de fin de comando (BEG-003) como fuente separada.
    Notice,
    /// Guía local de un paso (BEG-004).
    Guide,
    /// Hechos de dominio correlados (BEG-015).
    Domain,
    /// Trazas OTLP saneadas (BEG-029).
    Traces,
}

impl SourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SourceKind::Pty => "pty",
            SourceKind::Screen => "screen",
            SourceKind::Notice => "notice",
            SourceKind::Guide => "guide",
            SourceKind::Domain => "domain",
            SourceKind::Traces => "traces",
        }
    }

    pub fn parse(value: &str) -> Option<SourceKind> {
        match value {
            "pty" => Some(SourceKind::Pty),
            "screen" => Some(SourceKind::Screen),
            "notice" => Some(SourceKind::Notice),
            "guide" => Some(SourceKind::Guide),
            "domain" => Some(SourceKind::Domain),
            "traces" => Some(SourceKind::Traces),
            _ => None,
        }
    }

    /// Fuentes con consumidor real tras esta cola hoy. Pausar el
    /// resto se declara no cableado, nunca fingido.
    pub fn queued(self) -> bool {
        matches!(self, SourceKind::Pty)
    }

    pub const ALL: [SourceKind; 6] = [
        SourceKind::Pty,
        SourceKind::Screen,
        SourceKind::Notice,
        SourceKind::Guide,
        SourceKind::Domain,
        SourceKind::Traces,
    ];
}

/// Cómo se agrupan dos cambios pendientes de la misma identidad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Coalesce {
    /// Los trozos se concatenan en la entrega pendiente (flujo de
    /// bytes: agrupar no pierde nada).
    Append,
    /// La carga pendiente se sustituye por la última (cambios de
    /// estado repetidos: se evalúa solo el más reciente).
    Replace,
}

/// Resultado de ofrecer una entrega: nunca bloqueante.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OfferOutcome {
    /// Entra como entrega nueva (con su secuencia).
    Queued(u64),
    /// Se funde con la entrega pendiente de la misma identidad
    /// (conserva su secuencia).
    Coalesced(u64),
    /// La cola está llena: se descarta contado, sin bloquear.
    DroppedOverflow,
}

/// Una entrega tomada por el consumidor, con su espera ya medida.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct Delivery {
    pub seq: u64,
    pub source: SourceKind,
    pub key: String,
    pub payload: Vec<u8>,
    /// Tiempo entre ofrecerla en el origen y tomarla el consumidor.
    pub origin_wait: Duration,
}

struct Entry {
    seq: u64,
    source: SourceKind,
    key: String,
    payload: Vec<u8>,
    enqueued_at: Instant,
}

struct State {
    entries: VecDeque<Entry>,
    /// Secuencias retiradas por `take_next` y aún no confirmadas
    /// con `ack` (BEG-047): la barrera entre retirada y aplicación.
    /// Cada entrada lleva sus bytes para poder contar los
    /// aplicados al confirmar (BEG-081).
    in_flight: Vec<(u64, usize)>,
    paused: Vec<SourceKind>,
    closed: bool,
    next_seq: u64,
    buffered_bytes: usize,
    max_pending_seen: usize,
    offered: u64,
    offered_bytes: u64,
    coalesced: u64,
    dropped_overflow: u64,
    dropped_bytes: u64,
    delivered: u64,
    delivered_bytes: u64,
    /// Bytes confirmados con `ack` (procesados de verdad, BEG-081).
    applied_bytes: u64,
    /// Época de resincronización acreditada vigente (BEG-081):
    /// 0 = ninguna acreditada aún.
    resync_epoch: u64,
    /// `dropped_bytes` acumulado al acreditar la resincronización:
    /// lo descartado antes de esta marca ya no tiñe la época nueva.
    dropped_bytes_at_resync: u64,
    /// Por secuencia recién asignada, el `dropped_bytes` acumulado
    /// en ese instante: permite acreditar «hasta esta entrega»
    /// sin borrar descartes posteriores a ella. Se poda al
    /// confirmar secuencias anteriores.
    dropped_at_seq: std::collections::VecDeque<(u64, u64)>,
    origin_wait_ns_total: u128,
    origin_wait_max_ns: u64,
    origin_samples: u64,
    eval_ns_total: u128,
    eval_max_ns: u64,
    eval_samples: u64,
    tool_calls: u64,
    tool_ns_total: u128,
    model_calls: u64,
    model_ns_total: u128,
}

/// Cola de presión acotada, coalescente y pausable por fuente.
/// Compartida entre el origen (productor, nunca bloqueado) y el
/// consumidor-evaluador local.
pub struct PressureQueue {
    state: Mutex<State>,
    cond: Condvar,
}

impl PressureQueue {
    pub fn new() -> PressureQueue {
        PressureQueue {
            state: Mutex::new(State {
                entries: VecDeque::new(),
                in_flight: Vec::new(),
                paused: Vec::new(),
                closed: false,
                next_seq: 1,
                buffered_bytes: 0,
                max_pending_seen: 0,
                offered: 0,
                offered_bytes: 0,
                coalesced: 0,
                dropped_overflow: 0,
                dropped_bytes: 0,
                delivered: 0,
                delivered_bytes: 0,
                applied_bytes: 0,
                resync_epoch: 0,
                dropped_bytes_at_resync: 0,
                dropped_at_seq: std::collections::VecDeque::new(),
                origin_wait_ns_total: 0,
                origin_wait_max_ns: 0,
                origin_samples: 0,
                eval_ns_total: 0,
                eval_max_ns: 0,
                eval_samples: 0,
                tool_calls: 0,
                tool_ns_total: 0,
                model_calls: 0,
                model_ns_total: 0,
            }),
            cond: Condvar::new(),
        }
    }

    /// Ofrece una entrega sin bloquear jamás al origen. Si ya hay
    /// una pendiente de la misma identidad, se agrupa en ella; si
    /// la cola está llena, se descarta contado.
    pub fn offer(
        &self,
        source: SourceKind,
        key: &str,
        payload: Vec<u8>,
        coalesce: Coalesce,
    ) -> OfferOutcome {
        let mut st = self.state.lock().unwrap();
        st.offered += 1;
        st.offered_bytes += payload.len() as u64;
        let bytes = payload.len();
        let found = st
            .entries
            .iter()
            .position(|e| e.source == source && e.key == key);
        if let Some(pos) = found {
            match coalesce {
                Coalesce::Append => {
                    if st.buffered_bytes + bytes > MAX_BUFFERED_BYTES {
                        st.dropped_overflow += 1;
                        st.dropped_bytes += bytes as u64;
                        return OfferOutcome::DroppedOverflow;
                    }
                    st.entries[pos].payload.extend_from_slice(&payload);
                    st.buffered_bytes += bytes;
                }
                Coalesce::Replace => {
                    let old = st.entries[pos].payload.len();
                    if st.buffered_bytes - old + bytes > MAX_BUFFERED_BYTES {
                        st.dropped_overflow += 1;
                        st.dropped_bytes += bytes as u64;
                        return OfferOutcome::DroppedOverflow;
                    }
                    st.buffered_bytes = st.buffered_bytes - old + bytes;
                    st.entries[pos].payload = payload;
                }
            }
            st.coalesced += 1;
            let seq = st.entries[pos].seq;
            self.cond.notify_all();
            return OfferOutcome::Coalesced(seq);
        }
        if st.entries.len() >= MAX_PENDING || st.buffered_bytes + bytes > MAX_BUFFERED_BYTES {
            st.dropped_overflow += 1;
            st.dropped_bytes += bytes as u64;
            return OfferOutcome::DroppedOverflow;
        }
        let seq = st.next_seq;
        st.next_seq += 1;
        // BEG-081: foto del acumulado de descartes al asignar esta
        // secuencia, para acreditar resincronizaciones «hasta aquí».
        let dropped_then = st.dropped_bytes;
        st.dropped_at_seq.push_back((seq, dropped_then));
        while st.dropped_at_seq.len() > MAX_DROPPED_SEQ_SNAPSHOTS {
            st.dropped_at_seq.pop_front();
        }
        st.entries.push_back(Entry {
            seq,
            source,
            key: key.to_string(),
            payload,
            enqueued_at: Instant::now(),
        });
        st.buffered_bytes += bytes;
        st.max_pending_seen = st.max_pending_seen.max(st.entries.len());
        self.cond.notify_all();
        OfferOutcome::Queued(seq)
    }

    /// Toma la siguiente entrega disponible (las fuentes pausadas
    /// se saltan y quedan retenidas). Sin disponibilidad bloquea
    /// sobre el `Condvar` —no hay temporizador que despierte en
    /// reposo— hasta que llegue una, venza `timeout` (`None` =
    /// sin límite) o se cierre la cola. Cada entrega se toma una
    /// sola vez.
    pub fn take_next(&self, timeout: Option<Duration>) -> Option<Delivery> {
        let mut st = self.state.lock().unwrap();
        let deadline = timeout.map(|d| Instant::now() + d);
        loop {
            if st.closed {
                return None;
            }
            if let Some(pos) = st
                .entries
                .iter()
                .position(|e| !st.paused.contains(&e.source))
            {
                let entry = st.entries.remove(pos).expect("posición recién hallada");
                let wait_ns = entry.enqueued_at.elapsed().as_nanos();
                st.origin_wait_ns_total += wait_ns;
                st.origin_wait_max_ns = st.origin_wait_max_ns.max(wait_ns as u64);
                st.origin_samples += 1;
                st.delivered += 1;
                st.delivered_bytes += entry.payload.len() as u64;
                st.buffered_bytes -= entry.payload.len();
                // BEG-047: retirada ≠ aplicada. La entrega queda
                // en vuelo hasta que el consumidor confirme con
                // `ack` que ya la aplicó (pantalla y avisos).
                st.in_flight.push((entry.seq, entry.payload.len()));
                let delivery = Delivery {
                    seq: entry.seq,
                    source: entry.source,
                    key: entry.key,
                    payload: entry.payload,
                    origin_wait: Duration::from_nanos(wait_ns as u64),
                };
                self.cond.notify_all();
                return Some(delivery);
            }
            match deadline {
                None => {
                    st = self.cond.wait(st).unwrap();
                }
                Some(dl) => {
                    let now = Instant::now();
                    if now >= dl {
                        return None;
                    }
                    let (guard, _) = self.cond.wait_timeout(st, dl - now).unwrap();
                    st = guard;
                }
            }
        }
    }

    /// Confirma que una entrega retirada ya fue aplicada
    /// (pantalla y avisos alimentados). Devuelve si la secuencia
    /// estaba en vuelo: un `ack` ajeno o repetido no cierra nada
    /// y quien espera al vaciado no se da por satisfecho con él.
    pub fn ack(&self, seq: u64) -> bool {
        let mut st = self.state.lock().unwrap();
        let Some(pos) = st.in_flight.iter().position(|s| s.0 == seq) else {
            return false;
        };
        let (_, bytes) = st.in_flight.remove(pos);
        st.applied_bytes += bytes as u64;
        // Las fotos de descarte anteriores a esta secuencia ya no
        // se acreditarán (solo «hasta» la confirmada); la suya se
        // conserva para una acreditación inmediata.
        while st
            .dropped_at_seq
            .front()
            .map(|(s, _)| *s < seq)
            .unwrap_or(false)
        {
            st.dropped_at_seq.pop_front();
        }
        self.cond.notify_all();
        true
    }

    /// Frontera de la cola en este instante (BEG-081): copia
    /// inmutable de los tres cortes —pendientes en cola, en vuelo
    /// sin aplicar, aplicados con `ack`— y de lo descartado en la
    /// época de resincronización vigente. Tomarla no altera la
    /// cola ni reescribe fronteras anteriores.
    pub fn fence(&self) -> Fence {
        let st = self.state.lock().unwrap();
        Fence {
            resync_epoch: st.resync_epoch,
            pending: st.entries.len(),
            pending_bytes: st.buffered_bytes as u64,
            in_flight: st.in_flight.len(),
            in_flight_bytes: st.in_flight.iter().map(|(_, b)| *b as u64).sum(),
            applied_bytes: st.applied_bytes,
            discarded_bytes: st.dropped_bytes,
            discarded_since_resync: st.dropped_bytes - st.dropped_bytes_at_resync,
        }
    }

    /// Acredita una resincronización hasta la entrega `up_to_seq`
    /// (BEG-081): el consumidor la llama tras aplicar una frontera
    /// íntegra nueva (p. ej. el RIS de pantalla). Los descartes
    /// acumulados **hasta la asignación de esa secuencia** dejan
    /// de teñir las vistas futuras; los posteriores siguen
    /// contando. Devuelve la época vigente: si la foto de esa
    /// secuencia ya no está retenida, no acredita nada (cerrado:
    /// la cobertura sigue parcial) y devuelve la época actual.
    /// Las fronteras ya tomadas no se alteran.
    pub fn accredit_resync(&self, up_to_seq: u64) -> u64 {
        let mut st = self.state.lock().unwrap();
        let watermark = st
            .dropped_at_seq
            .iter()
            .rev()
            .find(|(s, _)| *s <= up_to_seq)
            .map(|(_, d)| *d);
        let Some(watermark) = watermark else {
            return st.resync_epoch;
        };
        // La marca solo avanza: una acreditación repetida o con
        // una secuencia anterior nunca reabre pérdida ya cubierta.
        st.dropped_bytes_at_resync = watermark.max(st.dropped_bytes_at_resync);
        st.resync_epoch += 1;
        while st
            .dropped_at_seq
            .front()
            .map(|(s, _)| *s <= up_to_seq)
            .unwrap_or(false)
        {
            st.dropped_at_seq.pop_front();
        }
        self.cond.notify_all();
        st.resync_epoch
    }

    /// Si no queda nada por aplicar: ni pendiente en la cola ni
    /// retirado sin confirmar (BEG-047). Es la condición para
    /// declarar una vista/marca «actualizada»; con la fuente
    /// pausada y retenciones vivas devuelve `false` a propósito,
    /// aunque `await_drained` no haga esperar por la pausa.
    #[allow(dead_code)]
    pub fn is_drained(&self) -> bool {
        let st = self.state.lock().unwrap();
        st.entries.is_empty() && st.in_flight.is_empty()
    }

    /// Espera a que la cola se vacíe (todo lo ofrecido ya evaluado:
    /// sin pendientes **y** sin entregas retiradas sin aplicar,
    /// BEG-047)
    /// o a que `stop_source` esté pausado —con la fuente pausada
    /// lo retenido es intencional y quien lee no espera— o venza
    /// el plazo. Devuelve si quedó vacía/pausada a tiempo.
    pub fn await_drained(&self, timeout: Duration, stop_source: SourceKind) -> bool {
        let mut st = self.state.lock().unwrap();
        let deadline = Instant::now() + timeout;
        loop {
            if st.in_flight.is_empty()
                && (st.entries.is_empty() || st.paused.contains(&stop_source) || st.closed)
            {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let (guard, _) = self.cond.wait_timeout(st, deadline - now).unwrap();
            st = guard;
        }
    }

    /// Cierra la cola: el consumidor en espera despierta y sale
    /// tras entregar lo disponible no pausado.
    pub fn close(&self) {
        let mut st = self.state.lock().unwrap();
        st.closed = true;
        self.cond.notify_all();
        drop(st);
    }

    /// Pausa una fuente. Devuelve si el estado cambió.
    pub fn pause(&self, source: SourceKind) -> bool {
        let mut st = self.state.lock().unwrap();
        if st.paused.contains(&source) {
            return false;
        }
        st.paused.push(source);
        self.cond.notify_all();
        true
    }

    /// Reanuda una fuente: lo retenido se consume una sola vez.
    /// Devuelve si el estado cambió.
    pub fn resume(&self, source: SourceKind) -> bool {
        let mut st = self.state.lock().unwrap();
        if let Some(pos) = st.paused.iter().position(|s| *s == source) {
            st.paused.remove(pos);
            self.cond.notify_all();
            true
        } else {
            false
        }
    }

    #[allow(dead_code)]
    pub fn is_paused(&self, source: SourceKind) -> bool {
        self.state.lock().unwrap().paused.contains(&source)
    }

    /// Registra el tiempo de evaluación local ya medido por quien
    /// evaluó (p. ej. alimentar pantalla y avisos).
    pub fn record_eval(&self, elapsed: Duration) {
        let mut st = self.state.lock().unwrap();
        let ns = elapsed.as_nanos();
        st.eval_ns_total += ns;
        st.eval_max_ns = st.eval_max_ns.max(ns as u64);
        st.eval_samples += 1;
    }

    /// Registra una llamada de herramienta saliente ya medida
    /// (hacia una herramienta o anfitrión externo). En el camino
    /// local del supervisor no se llama: vale 0 declarado.
    #[allow(dead_code)]
    pub fn record_tool(&self, elapsed: Duration) {
        let mut st = self.state.lock().unwrap();
        st.tool_calls += 1;
        st.tool_ns_total += elapsed.as_nanos();
    }

    /// Atribuye una inferencia de modelo externa ya medida. El
    /// proceso local de Begira no infiere: solo un agente externo
    /// (vía MCP/ACP) puede atribuir aquí su tiempo, separado de
    /// los avisos locales. En reposo local vale 0.
    #[allow(dead_code)]
    pub fn record_model(&self, elapsed: Duration) {
        let mut st = self.state.lock().unwrap();
        st.model_calls += 1;
        st.model_ns_total += elapsed.as_nanos();
    }

    #[allow(dead_code)]
    pub fn pending(&self) -> usize {
        self.state.lock().unwrap().entries.len()
    }

    pub fn snapshot(&self) -> PressureSnapshot {
        let st = self.state.lock().unwrap();
        PressureSnapshot {
            pending: st.entries.len(),
            in_flight: st.in_flight.len(),
            buffered_bytes: st.buffered_bytes,
            max_pending: MAX_PENDING,
            max_buffered_bytes: MAX_BUFFERED_BYTES,
            max_pending_seen: st.max_pending_seen,
            offered: st.offered,
            offered_bytes: st.offered_bytes,
            coalesced: st.coalesced,
            dropped_overflow: st.dropped_overflow,
            dropped_bytes: st.dropped_bytes,
            delivered: st.delivered,
            delivered_bytes: st.delivered_bytes,
            applied_bytes: st.applied_bytes,
            in_flight_bytes: st.in_flight.iter().map(|(_, b)| *b as u64).sum(),
            resync_epoch: st.resync_epoch,
            dropped_since_resync: st.dropped_bytes - st.dropped_bytes_at_resync,
            paused: st.paused.clone(),
            origin_wait_ns_total: st.origin_wait_ns_total,
            origin_wait_max_ns: st.origin_wait_max_ns,
            origin_samples: st.origin_samples,
            eval_ns_total: st.eval_ns_total,
            eval_max_ns: st.eval_max_ns,
            eval_samples: st.eval_samples,
            tool_calls: st.tool_calls,
            tool_ns_total: st.tool_ns_total,
            model_calls: st.model_calls,
            model_ns_total: st.model_ns_total,
        }
    }
}

/// Fotografía del libro de presión, sin contenido de usuario.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PressureSnapshot {
    pub pending: usize,
    /// Entregas retiradas sin aplicar todavía (BEG-047).
    pub in_flight: usize,
    pub buffered_bytes: usize,
    pub max_pending: usize,
    pub max_buffered_bytes: usize,
    pub max_pending_seen: usize,
    pub offered: u64,
    pub offered_bytes: u64,
    pub coalesced: u64,
    pub dropped_overflow: u64,
    pub dropped_bytes: u64,
    pub delivered: u64,
    pub delivered_bytes: u64,
    /// Bytes confirmados con `ack` (BEG-081).
    pub applied_bytes: u64,
    /// Bytes retirados aún sin aplicar (BEG-081).
    pub in_flight_bytes: u64,
    /// Época de resincronización acreditada vigente (BEG-081).
    pub resync_epoch: u64,
    /// Bytes descartados desde esa acreditación en esta época.
    pub dropped_since_resync: u64,
    pub paused: Vec<SourceKind>,
    pub origin_wait_ns_total: u128,
    pub origin_wait_max_ns: u64,
    pub origin_samples: u64,
    pub eval_ns_total: u128,
    pub eval_max_ns: u64,
    pub eval_samples: u64,
    pub tool_calls: u64,
    pub tool_ns_total: u128,
    pub model_calls: u64,
    pub model_ns_total: u128,
}

fn ms3(ns_total: u128) -> String {
    format!("{:.3}", ns_total as f64 / 1_000_000.0)
}

impl PressureSnapshot {
    /// JSON del libro: tiempos separados por causa (espera del
    /// origen, evaluación local, herramientas, modelo) y pérdidas
    /// contadas de la propia cola. Los `dropped_*` de los almacenes
    /// los añade el resumen del supervisor.
    pub fn to_json(&self) -> String {
        let paused = self
            .paused
            .iter()
            .map(|s| format!("\"{}\"", s.as_str()))
            .collect::<Vec<_>>()
            .join(",");
        let queued = SourceKind::ALL
            .iter()
            .filter(|s| s.queued())
            .map(|s| format!("\"{}\"", s.as_str()))
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"revision\":\"{REVISION}\",\
             \"origin_wait\":{{\"total_ms\":{},\"max_ms\":{},\"samples\":{}}},\
             \"evaluation\":{{\"total_ms\":{},\"max_ms\":{},\"samples\":{}}},\
             \"tool_calls\":{{\"count\":{},\"total_ms\":{}}},\
             \"model\":{{\"count\":{},\"total_ms\":{},\"note\":\"sin inferencia en el proceso local; solo atribución externa explícita\"}},\
             \"queue\":{{\"pending\":{},\"in_flight\":{},\"buffered_bytes\":{},\"capacity\":{},\"max_buffered_bytes\":{},\"max_pending_seen\":{},\
             \"offered\":{},\"offered_bytes\":{},\"coalesced\":{},\"dropped_overflow\":{},\"dropped_bytes\":{},\
             \"delivered\":{},\"delivered_bytes\":{},\"applied_bytes\":{},\"in_flight_bytes\":{},\
             \"resync_epoch\":{},\"dropped_since_resync\":{},\"paused_sources\":[{}],\"queued_sources\":[{}]}}}}",
            ms3(self.origin_wait_ns_total),
            format!("{:.3}", self.origin_wait_max_ns as f64 / 1_000_000.0),
            self.origin_samples,
            ms3(self.eval_ns_total),
            format!("{:.3}", self.eval_max_ns as f64 / 1_000_000.0),
            self.eval_samples,
            self.tool_calls,
            ms3(self.tool_ns_total),
            self.model_calls,
            ms3(self.model_ns_total),
            self.pending,
            self.in_flight,
            self.buffered_bytes,
            self.max_pending,
            self.max_buffered_bytes,
            self.max_pending_seen,
            self.offered,
            self.offered_bytes,
            self.coalesced,
            self.dropped_overflow,
            self.dropped_bytes,
            self.delivered,
            self.delivered_bytes,
            self.applied_bytes,
            self.in_flight_bytes,
            self.resync_epoch,
            self.dropped_since_resync,
            paused,
            queued,
        )
    }
}

/// Frontera de bytes en un instante (BEG-081): los tres cortes
/// que toda vista/marca debe distinguir —pendientes (en cola más
/// retirados sin aplicar), aplicados y descartados— con la
/// pérdida acotada a la época de resincronización acreditada.
/// Es una copia: acreditar después no reescribe esta frontera.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fence {
    /// Época de resincronización acreditada al tomarla.
    pub resync_epoch: u64,
    /// Entregas aún en cola (sin retirar).
    pub pending: usize,
    /// Bytes aún en cola (sin retirar).
    pub pending_bytes: u64,
    /// Entregas retiradas sin confirmar.
    pub in_flight: usize,
    /// Bytes retirados sin confirmar.
    pub in_flight_bytes: u64,
    /// Bytes aplicados de verdad (confirmados con `ack`).
    pub applied_bytes: u64,
    /// Bytes descartados acumulados (todas las épocas).
    pub discarded_bytes: u64,
    /// Bytes descartados desde la acreditación vigente.
    pub discarded_since_resync: u64,
}

impl Fence {
    /// Cobertura parcial: queda algo sin aplicar o se perdió
    /// algo en esta época —aunque la cola ya esté vacía—.
    pub fn is_partial(&self) -> bool {
        self.pending > 0
            || self.in_flight > 0
            || self.discarded_since_resync > 0
    }

    /// Cobertura plena en esta frontera: drenada y sin pérdida
    /// desde la última resincronización acreditada.
    pub fn is_complete(&self) -> bool {
        !self.is_partial()
    }

    pub fn coverage(&self) -> &'static str {
        if self.is_partial() {
            "partial"
        } else {
            "complete"
        }
    }

    pub fn to_json(&self) -> String {
        format!(
            "{{\"pending\":{},\"pending_bytes\":{},\"in_flight\":{},\"in_flight_bytes\":{},\
             \"applied_bytes\":{},\"discarded_bytes\":{},\"discarded_since_resync\":{},\
             \"resync_epoch\":{},\"coverage\":\"{}\"}}",
            self.pending,
            self.pending_bytes,
            self.in_flight,
            self.in_flight_bytes,
            self.applied_bytes,
            self.discarded_bytes,
            self.discarded_since_resync,
            self.resync_epoch,
            self.coverage(),
        )
    }
}

/// Percentil por rango más cercano sobre muestras ya ordenadas por
/// el llamante en ms: el índice `ceil(p/100 * n)` (mínimo 1). Sin
/// muestras devuelve 0 y quien informa debe declarar `samples:0`.
#[allow(dead_code)]
pub fn percentile_ms(sorted_ms: &[f64], p: f64) -> f64 {
    if sorted_ms.is_empty() {
        return 0.0;
    }
    let rank = (p / 100.0 * sorted_ms.len() as f64).ceil() as usize;
    let idx = rank.clamp(1, sorted_ms.len()) - 1;
    sorted_ms[idx]
}

// ---------------------------------------------------------------------------
// BEG-125 — Latencia y coste extremo a extremo de la cadena de sentido:
// productor → cola de presión → normalización/correlación en la situación
// → entrega (delta). Reloj monotónico (`Instant`) y contadores acotados:
// los histogramas tienen tamaño fijo (64 cubos) y no guardan muestras.
//
// Instrumentación desactivable: [`SenseMeter::timed`] apagado no toma el
// reloj, no cierra cerrojo y no asigna —una sola lectura atómica— y ejecuta
// el mismo cierre devolviendo su resultado intacto. La cola conserva sus
// contadores BEG-031 siempre (no son esta instrumentación nueva); lo que
// se apaga aquí es la medición por etapas que este módulo añade. Que el
// apagado no cambia el comportamiento se demuestra en las pruebas: la
// misma cadena produce la misma proyección y los mismos contadores de la
// cola con el medidor encendido y apagado, y apagado no deja muestra alguna.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::situation::{ApplyOutcome, Situation, SituationEvent};

/// Etapas de la cadena de sentido medidas por [`SenseMeter`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SenseStage {
    /// Ofrecer en la cola → tomar el consumidor (espera en la cola,
    /// el `origin_wait` que la cola ya medía en BEG-031).
    QueueWait,
    /// Normalización + correlación/inferencia local: aplicar el
    /// evento a la situación (identidad, base, revisión monótona,
    /// extremos vigentes).
    NormalizeApply,
    /// Entrega: serializar el delta incremental resultante.
    Deliver,
    /// Extremo a extremo por evento: de ofrecer a confirmar (`ack`).
    EndToEnd,
}

impl SenseStage {
    pub fn as_str(self) -> &'static str {
        match self {
            SenseStage::QueueWait => "queue_wait",
            SenseStage::NormalizeApply => "normalize_apply",
            SenseStage::Deliver => "deliver",
            SenseStage::EndToEnd => "end_to_end",
        }
    }

    pub const ALL: [SenseStage; 4] = [
        SenseStage::QueueWait,
        SenseStage::NormalizeApply,
        SenseStage::Deliver,
        SenseStage::EndToEnd,
    ];
}

/// Cubos del histograma: potencias de dos en nanosegundos (64 cubos
/// cubren de &lt;2 ns a &gt;2^63 ns). Tamaño fijo: la memoria del
/// histograma no depende del número de muestras.
pub const HISTOGRAM_BUCKETS: usize = 64;

/// Histograma acotado de latencias en cubos potencia-de-dos (ns).
/// Los percentiles se declaran como **cota superior del cubo**
/// (error &lt; 2×, declarado en cada salida); la media y el máximo son
/// exactos. Sin muestras, todo vale 0 y quien informa declara las
/// muestras en cero.
#[derive(Clone, Debug)]
pub struct LatencyHistogram {
    buckets: [u64; HISTOGRAM_BUCKETS],
    samples: u64,
    total_ns: u128,
    max_ns: u64,
}

impl Default for LatencyHistogram {
    fn default() -> Self {
        Self::new()
    }
}

impl LatencyHistogram {
    pub fn new() -> Self {
        LatencyHistogram {
            buckets: [0; HISTOGRAM_BUCKETS],
            samples: 0,
            total_ns: 0,
            max_ns: 0,
        }
    }

    fn bucket_of(ns: u64) -> usize {
        if ns == 0 {
            0
        } else {
            (63 - ns.leading_zeros() as usize).min(HISTOGRAM_BUCKETS - 1)
        }
    }

    fn bucket_upper_ns(bucket: usize) -> u64 {
        if bucket + 1 >= 64 {
            u64::MAX
        } else {
            (1u64 << (bucket + 1)) - 1
        }
    }

    pub fn record(&mut self, elapsed: Duration) {
        let ns = elapsed.as_nanos().min(u64::MAX as u128) as u64;
        self.buckets[Self::bucket_of(ns)] += 1;
        self.samples += 1;
        self.total_ns += elapsed.as_nanos();
        self.max_ns = self.max_ns.max(ns);
    }

    pub fn merge(&mut self, other: &LatencyHistogram) {
        for (dst, src) in self.buckets.iter_mut().zip(other.buckets.iter()) {
            *dst += *src;
        }
        self.samples += other.samples;
        self.total_ns += other.total_ns;
        self.max_ns = self.max_ns.max(other.max_ns);
    }

    pub fn samples(&self) -> u64 {
        self.samples
    }

    /// Cota superior (ns) del cubo del percentil `p` (0–100) por
    /// rango más cercano sobre los cubos acumulados.
    pub fn percentile_ns(&self, p: f64) -> u64 {
        if self.samples == 0 {
            return 0;
        }
        let rank = ((p / 100.0) * self.samples as f64).ceil() as u64;
        let rank = rank.clamp(1, self.samples);
        let mut cumulative = 0u64;
        for (bucket, count) in self.buckets.iter().enumerate() {
            cumulative += *count;
            if cumulative >= rank {
                return Self::bucket_upper_ns(bucket);
            }
        }
        Self::bucket_upper_ns(HISTOGRAM_BUCKETS - 1)
    }

    pub fn mean_ns(&self) -> u64 {
        if self.samples == 0 {
            0
        } else {
            (self.total_ns / self.samples as u128) as u64
        }
    }

    pub fn max_ns(&self) -> u64 {
        self.max_ns
    }

    fn ms3(ns: u64) -> String {
        format!("{:.3}", ns as f64 / 1_000_000.0)
    }

    /// JSON con p50/p95/p99 como cota superior del cubo en ms, media
    /// y máximo exactos, y el carácter aproximado declarado.
    pub fn to_json(&self) -> String {
        format!(
            "{{\"samples\":{},\"p50_ms\":{},\"p95_ms\":{},\"p99_ms\":{},\"mean_ms\":{},\"max_ms\":{},\"percentile\":\"bucket_upper_bound\"}}",
            self.samples,
            Self::ms3(self.percentile_ns(50.0)),
            Self::ms3(self.percentile_ns(95.0)),
            Self::ms3(self.percentile_ns(99.0)),
            Self::ms3(self.mean_ns()),
            Self::ms3(self.max_ns()),
        )
    }
}

/// Medidor por etapas de la cadena, desactivable. Apagado =
/// [`record`](SenseMeter::record) y [`timed`](SenseMeter::timed) no
/// hacen nada medible: no leen el reloj, no toman el cerrojo y no
/// asignan; el trabajo medido se ejecuta igual y su resultado se
/// devuelve intacto.
pub struct SenseMeter {
    enabled: AtomicBool,
    state: std::sync::Mutex<SenseMeterState>,
}

struct SenseMeterState {
    histograms: [LatencyHistogram; 4],
}

impl SenseMeter {
    pub fn new(enabled: bool) -> Self {
        SenseMeter {
            enabled: AtomicBool::new(enabled),
            state: std::sync::Mutex::new(SenseMeterState {
                histograms: [
                    LatencyHistogram::new(),
                    LatencyHistogram::new(),
                    LatencyHistogram::new(),
                    LatencyHistogram::new(),
                ],
            }),
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    /// Registra una duración ya medida por el llamante. Apagado: no-op.
    pub fn record(&self, stage: SenseStage, elapsed: Duration) {
        if !self.enabled() {
            return;
        }
        self.state.lock().unwrap().histograms[stage as usize].record(elapsed);
    }

    /// Ejecuta `f` midiendo su duración en `stage`. Apagado: ejecuta
    /// `f` sin reloj ni cerrojo y devuelve su resultado tal cual.
    pub fn timed<T>(&self, stage: SenseStage, f: impl FnOnce() -> T) -> T {
        if !self.enabled() {
            return f();
        }
        let started = Instant::now();
        let out = f();
        self.record(stage, started.elapsed());
        out
    }

    pub fn histogram(&self, stage: SenseStage) -> LatencyHistogram {
        self.state.lock().unwrap().histograms[stage as usize].clone()
    }

    /// Instantáneo con relojes ya tomados por el llamante (p. ej. el
    /// `origin_wait` de la cola): si está apagado no registra nada.
    pub fn snapshot(&self) -> SenseSnapshot {
        let st = self.state.lock().unwrap();
        SenseSnapshot {
            enabled: self.enabled(),
            stages: [
                st.histograms[SenseStage::QueueWait as usize].clone(),
                st.histograms[SenseStage::NormalizeApply as usize].clone(),
                st.histograms[SenseStage::Deliver as usize].clone(),
                st.histograms[SenseStage::EndToEnd as usize].clone(),
            ],
        }
    }
}

/// Fotografía del medidor: un histograma por etapa, en el orden de
/// [`SenseStage::ALL`].
#[derive(Clone, Debug)]
pub struct SenseSnapshot {
    pub enabled: bool,
    pub stages: [LatencyHistogram; 4],
}

impl SenseSnapshot {
    pub fn stage(&self, stage: SenseStage) -> &LatencyHistogram {
        &self.stages[stage as usize]
    }

    pub fn to_json(&self) -> String {
        let parts: Vec<String> = SenseStage::ALL
            .iter()
            .map(|s| format!("\"{}\":{}", s.as_str(), self.stage(*s).to_json()))
            .collect();
        format!(
            "{{\"enabled\":{},{} }}",
            self.enabled,
            parts.join(",")
        )
    }
}

/// Ritmo de la cadena medida en [`run_sense_chain`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChainMode {
    /// Productor y consumidor alternos por evento, con una espera
    /// del consumidor (`consumer_delay`) entre ofrecer y tomar: el
    /// perfil de reposo/trickle (la cola no se llena).
    Interleaved { consumer_delay: Duration },
    /// Ráfaga: se ofrece todo primero y se drena después; lo que no
    /// cabe en la cola acotada se pierde **contado**, como en BEG-031.
    Burst,
}

/// Informe de una corrida de la cadena real (BEG-125): pérdidas y
/// bytes de la cola, veredictos de la situación e histogramas por
/// etapa del medidor. Todo contado, nada en silencio.
#[derive(Clone, Debug)]
pub struct ChainReport {
    pub mode: &'static str,
    /// Eventos que intentaron entrar en la cadena.
    pub offered_events: u64,
    /// Eventos descartados por la cola al ofrecer (nunca aplicados).
    pub lost_events: u64,
    pub lost_bytes: u64,
    /// Entregas tomadas de la cola y aplicadas a la situación.
    pub delivered: u64,
    pub applied: u64,
    pub duplicates: u64,
    pub stale_revisions: u64,
    pub conflicts: u64,
    pub rejected: u64,
    /// Bytes de entrega producidos (JSON del delta por evento).
    pub delivered_bytes: u64,
    /// Contadores de la cola en la misma corrida (BEG-031).
    pub queue_offered: u64,
    pub queue_offered_bytes: u64,
    pub queue_delivered: u64,
    pub queue_dropped_overflow: u64,
    pub queue_dropped_bytes: u64,
    pub queue_max_pending_seen: usize,
    /// Contadores finales de la situación (BEG-121).
    pub situation_applied: u64,
    pub situation_rejected: u64,
    pub situation_dropped_changes: u64,
    pub meter: SenseSnapshot,
}

impl ChainReport {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"revision\":\"begira.sense-latency/1\",\"mode\":{},\"offered_events\":{},\"lost_events\":{},\"lost_bytes\":{},\"delivered\":{},\"applied\":{},\"duplicates\":{},\"stale_revisions\":{},\"conflicts\":{},\"rejected\":{},\"delivered_bytes\":{},\"queue\":{{\"offered\":{},\"offered_bytes\":{},\"delivered\":{},\"dropped_overflow\":{},\"dropped_bytes\":{},\"max_pending_seen\":{}}},\"situation\":{{\"applied\":{},\"rejected\":{},\"dropped_changes\":{}}},\"stages\":{}}}",
            crate::evidence::json_string(self.mode),
            self.offered_events,
            self.lost_events,
            self.lost_bytes,
            self.delivered,
            self.applied,
            self.duplicates,
            self.stale_revisions,
            self.conflicts,
            self.rejected,
            self.delivered_bytes,
            self.queue_offered,
            self.queue_offered_bytes,
            self.queue_delivered,
            self.queue_dropped_overflow,
            self.queue_dropped_bytes,
            self.queue_max_pending_seen,
            self.situation_applied,
            self.situation_rejected,
            self.situation_dropped_changes,
            self.meter.to_json(),
        )
    }
}

fn chain_payload(index: u32) -> Vec<u8> {
    index.to_le_bytes().to_vec()
}

/// Corre la cadena real de sentido sobre componentes del producto:
/// productor que ofrece en la [`PressureQueue`] → consumidor que
/// toma (espera medida por la propia cola) → normalización y
/// correlación aplicando el evento a la [`Situation`] → entrega del
/// delta incremental serializado → `ack` a la cola. La carga útil
/// que viaja por la cola lleva el índice del evento, como el trozo
/// de un flujo lleva su posición; el evento tipado lo conserva el
/// consumidor, igual que el supervisor conserva su pantalla.
///
/// En `Burst` el drenado puede perder eventos por saturación: van
/// contados (`lost_*`) y nunca se aplican. En `Interleaved` cada
/// evento se confirma antes de ofrecer el siguiente.
pub fn run_sense_chain(
    queue: &PressureQueue,
    situation: &mut Situation,
    meter: &SenseMeter,
    events: Vec<SituationEvent>,
    mode: ChainMode,
) -> ChainReport {
    let total = events.len() as u64;
    let mut pending: Vec<Option<SituationEvent>> = events.into_iter().map(Some).collect();
    let mut report = ChainReport {
        mode: match mode {
            ChainMode::Interleaved { .. } => "interleaved",
            ChainMode::Burst => "burst",
        },
        offered_events: total,
        lost_events: 0,
        lost_bytes: 0,
        delivered: 0,
        applied: 0,
        duplicates: 0,
        stale_revisions: 0,
        conflicts: 0,
        rejected: 0,
        delivered_bytes: 0,
        queue_offered: 0,
        queue_offered_bytes: 0,
        queue_delivered: 0,
        queue_dropped_overflow: 0,
        queue_dropped_bytes: 0,
        queue_max_pending_seen: 0,
        situation_applied: 0,
        situation_rejected: 0,
        situation_dropped_changes: 0,
        meter: meter.snapshot(),
    };
    // Relojes de extremo a extremo por índice de evento, solo si el
    // medidor está encendido (apagado: ni el `Instant` se toma).
    let mut offered_at: Vec<Option<Instant>> = vec![None; pending.len()];
    let mut apply_delivery = |delivery: &Delivery,
                              pending: &mut Vec<Option<SituationEvent>>,
                              situation: &mut Situation,
                              served_from: &std::collections::HashMap<u64, Instant>|
     -> u64 {
        let index = u32::from_le_bytes(
            delivery.payload[..4.min(delivery.payload.len())]
                .try_into()
                .unwrap_or([0; 4]),
        ) as usize;
        let Some(event) = pending.get_mut(index).and_then(Option::take) else {
            return 0;
        };
        report.delivered += 1;
        meter.record(SenseStage::QueueWait, delivery.origin_wait);
        let prev_revision = situation.revision();
        let outcome = meter.timed(SenseStage::NormalizeApply, || situation.apply(event));
        match &outcome {
            ApplyOutcome::Applied { .. } => report.applied += 1,
            ApplyOutcome::Duplicate => report.duplicates += 1,
            ApplyOutcome::StaleRevision => report.stale_revisions += 1,
            ApplyOutcome::Conflict => report.conflicts += 1,
            ApplyOutcome::Rejected(_) => report.rejected += 1,
        }
        // Entrega: el delta incremental desde antes de aplicar,
        // serializado; fuera de la ventana se entrega el snapshot.
        let bytes = meter.timed(SenseStage::Deliver, || match situation.delta(prev_revision) {
            Ok(delta) => delta.to_json().len() as u64,
            Err(_) => situation.snapshot().to_json().len() as u64,
        });
        report.delivered_bytes += bytes;
        queue.ack(delivery.seq);
        if let Some(started) = served_from.get(&delivery.seq) {
            meter.record(SenseStage::EndToEnd, started.elapsed());
        }
        bytes
    };

    match mode {
        ChainMode::Interleaved { consumer_delay } => {
            for index in 0..pending.len() {
                if meter.enabled() {
                    offered_at[index] = Some(Instant::now());
                }
                let outcome = queue.offer(
                    SourceKind::Domain,
                    &format!("sense-{index}"),
                    chain_payload(index as u32),
                    Coalesce::Replace,
                );
                match outcome {
                    OfferOutcome::DroppedOverflow => {
                        report.lost_events += 1;
                        report.lost_bytes += chain_payload(index as u32).len() as u64;
                        pending[index] = None;
                        continue;
                    }
                    OfferOutcome::Queued(seq) | OfferOutcome::Coalesced(seq) => {
                        if !consumer_delay.is_zero() {
                            std::thread::sleep(consumer_delay);
                        }
                        let delivery = queue
                            .take_next(Some(Duration::from_secs(10)))
                            .expect("la entrega recién ofrecida se toma");
                        debug_assert_eq!(delivery.seq, seq);
                        let served: std::collections::HashMap<u64, Instant> = offered_at[index]
                            .map(|t| [(seq, t)].into_iter().collect())
                            .unwrap_or_default();
                        apply_delivery(&delivery, &mut pending, situation, &served);
                    }
                }
            }
        }
        ChainMode::Burst => {
            let mut served: std::collections::HashMap<u64, Instant> =
                std::collections::HashMap::new();
            for index in 0..pending.len() {
                let started = if meter.enabled() {
                    Some(Instant::now())
                } else {
                    None
                };
                let outcome = queue.offer(
                    SourceKind::Domain,
                    &format!("sense-{index}"),
                    chain_payload(index as u32),
                    Coalesce::Replace,
                );
                match outcome {
                    OfferOutcome::DroppedOverflow => {
                        report.lost_events += 1;
                        report.lost_bytes += chain_payload(index as u32).len() as u64;
                        pending[index] = None;
                    }
                    OfferOutcome::Queued(seq) | OfferOutcome::Coalesced(seq) => {
                        if let Some(t) = started {
                            served.insert(seq, t);
                        }
                    }
                }
            }
            // Todo lo ofrecido ya está dentro: el drenado no espera
            // más que un margen breve para el último `take_next`
            // sobre la cola vacía (BEG-125: sin él, cada ráfaga
            // pagaría el timeout entero al cerrar).
            while let Some(delivery) = queue.take_next(Some(Duration::from_millis(250))) {
                apply_delivery(&delivery, &mut pending, situation, &served);
            }
        }
    }

    let snap = queue.snapshot();
    report.queue_offered = snap.offered;
    report.queue_offered_bytes = snap.offered_bytes;
    report.queue_delivered = snap.delivered;
    report.queue_dropped_overflow = snap.dropped_overflow;
    report.queue_dropped_bytes = snap.dropped_bytes;
    report.queue_max_pending_seen = snap.max_pending_seen;
    let counters = situation.counters();
    report.situation_applied = counters.applied;
    report.situation_rejected = counters.rejected;
    report.situation_dropped_changes = counters.dropped_changes;
    report.meter = meter.snapshot();
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn queue() -> Arc<PressureQueue> {
        Arc::new(PressureQueue::new())
    }

    #[test]
    fn burst_coalesces_bounds_and_counts_every_byte() {
        // Adverso: ráfaga repetida sin consumidor. La entrada nunca
        // bloquea (todas las ofertas vuelven al instante, incluso
        // al saturar), la cola queda acotada en entradas y bytes, y
        // cada byte ofrecido está entregado, retenido o contado
        // como perdido.
        let q = queue();
        let chunk = vec![b'x'; 1024];
        let mut offered_bytes = 0u64;
        for _ in 0..4096 {
            offered_bytes += chunk.len() as u64;
            let out = q.offer(SourceKind::Pty, "pty-stream", chunk.clone(), Coalesce::Append);
            assert!(matches!(
                out,
                OfferOutcome::Queued(_) | OfferOutcome::Coalesced(_) | OfferOutcome::DroppedOverflow
            ));
        }
        // Otras identidades hasta llenar las entradas.
        for i in 0..1000 {
            q.offer(
                SourceKind::Traces,
                &format!("trace-{i}"),
                b"t".to_vec(),
                Coalesce::Replace,
            );
        }
        let snap = q.snapshot();
        assert!(snap.pending <= MAX_PENDING, "pending={}", snap.pending);
        assert!(snap.buffered_bytes <= MAX_BUFFERED_BYTES);
        assert!(snap.coalesced > 0, "debe agrupar repetidos: {snap:?}");
        assert!(snap.dropped_overflow > 0, "el exceso se cuenta: {snap:?}");
        assert_eq!(
            snap.offered_bytes,
            snap.delivered_bytes + snap.buffered_bytes as u64 + snap.dropped_bytes,
            "identidad de bytes sin drenar: {snap:?}"
        );
        assert_eq!(snap.offered_bytes, offered_bytes + 1000);
        // Al drenar, la identidad se cierra sin perder la cuenta.
        let mut drained = 0usize;
        while q.take_next(Some(Duration::from_millis(50))).is_some() {
            drained += 1;
        }
        assert_eq!(drained, snap.pending);
        let done = q.snapshot();
        assert_eq!(done.pending, 0);
        assert_eq!(done.offered_bytes, done.delivered_bytes + done.dropped_bytes);
    }

    #[test]
    fn burst_distinct_sources_never_exceeds_entry_cap() {
        let q = queue();
        for i in 0..(MAX_PENDING * 4) {
            q.offer(
                SourceKind::Domain,
                &format!("op-{i}"),
                b"d".to_vec(),
                Coalesce::Replace,
            );
        }
        let snap = q.snapshot();
        assert_eq!(snap.pending, MAX_PENDING);
        assert_eq!(snap.dropped_overflow as usize, MAX_PENDING * 3);
        assert_eq!(snap.coalesced, 0);
    }

    #[test]
    fn pause_holds_and_resume_delivers_once_without_duplicates() {
        // Adverso: pausada la fuente, su consumo se retrasa de
        // verdad (agota el plazo sin entregar nada suyo); al
        // reanudar se pone al día una sola vez por entrega.
        let q = queue();
        q.offer(SourceKind::Pty, "k", b"uno".to_vec(), Coalesce::Append);
        assert!(q.pause(SourceKind::Pty));
        assert!(!q.pause(SourceKind::Pty));
        let held = q.take_next(Some(Duration::from_millis(120)));
        assert!(held.is_none(), "pausada no debe entregar: {held:?}");
        q.offer(SourceKind::Pty, "k", b"-dos".to_vec(), Coalesce::Append);
        let snap = q.snapshot();
        assert_eq!(snap.pending, 1, "agrupada en una entrega: {snap:?}");
        assert_eq!(snap.coalesced, 1);
        assert!(q.resume(SourceKind::Pty));
        let first = q
            .take_next(Some(Duration::from_secs(2)))
            .expect("reanudar consume lo retenido");
        assert_eq!(first.payload, b"uno-dos".to_vec());
        assert!(q.take_next(Some(Duration::from_millis(80))).is_none());
        let done = q.snapshot();
        assert_eq!(done.delivered, 1);
        assert_eq!(done.delivered_bytes, 7);
    }

    #[test]
    fn paused_source_does_not_block_other_sources() {
        let q = queue();
        q.offer(SourceKind::Pty, "k", b"x".to_vec(), Coalesce::Append);
        q.offer(SourceKind::Traces, "t1", b"y".to_vec(), Coalesce::Replace);
        q.pause(SourceKind::Pty);
        let d = q
            .take_next(Some(Duration::from_secs(2)))
            .expect("otra fuente avanza");
        assert_eq!(d.source, SourceKind::Traces);
        assert_eq!(q.pending(), 1);
    }

    #[test]
    fn injected_delays_attribute_to_their_stage() {
        // Adverso de atribución: una demora antes de tomar la
        // entrega engorda solo la espera del origen; una demora
        // durante la evaluación engorda solo la evaluación. El
        // modelo y las herramientas quedan a cero sin atribución.
        let q = queue();
        q.offer(SourceKind::Pty, "k", b"datos".to_vec(), Coalesce::Append);
        std::thread::sleep(Duration::from_millis(60));
        let d = q
            .take_next(Some(Duration::from_secs(2)))
            .expect("entrega disponible");
        assert!(
            d.origin_wait >= Duration::from_millis(50),
            "espera del origen medida: {:?}",
            d.origin_wait
        );
        let t0 = Instant::now();
        std::thread::sleep(Duration::from_millis(60));
        q.record_eval(t0.elapsed());
        let snap = q.snapshot();
        assert!(
            snap.origin_wait_ns_total >= 50_000_000,
            "origen: {} ns",
            snap.origin_wait_ns_total
        );
        assert!(
            snap.eval_ns_total >= 50_000_000,
            "evaluación: {} ns",
            snap.eval_ns_total
        );
        assert_eq!(snap.model_calls, 0);
        assert_eq!(snap.tool_calls, 0);
        let json = snap.to_json();
        assert!(json.contains("\"model\":{\"count\":0"), "json={json}");
        assert!(json.contains("\"origin_wait\""), "json={json}");
        assert!(json.contains("\"evaluation\""), "json={json}");
    }

    #[test]
    fn idle_take_next_times_out_without_delivering_or_model_work() {
        // Reposo corto del montaje: sin ofertas no hay entregas y
        // el libro de modelo/herramientas queda a cero. La corrida
        // real de cinco minutos vive en lab/031-presion/reposo.py
        // contra el binario: aquí se prueba el mismo bloqueo sin
        // temporizador (take_next duerme en el Condvar).
        let q = queue();
        assert!(q.take_next(Some(Duration::from_millis(250))).is_none());
        let snap = q.snapshot();
        assert_eq!(snap.delivered, 0);
        assert_eq!(snap.model_calls, 0);
        assert_eq!(snap.tool_calls, 0);
        assert_eq!(snap.offered, 0);
    }

    #[test]
    fn replace_coalescing_keeps_only_latest_change() {
        let q = queue();
        q.offer(SourceKind::Traces, "t1", b"viejo".to_vec(), Coalesce::Replace);
        let out = q.offer(
            SourceKind::Traces,
            "t1",
            b"nuevo!".to_vec(),
            Coalesce::Replace,
        );
        assert!(matches!(out, OfferOutcome::Coalesced(_)));
        let d = q.take_next(Some(Duration::from_secs(2))).unwrap();
        assert_eq!(d.payload, b"nuevo!".to_vec());
        let snap = q.snapshot();
        assert_eq!(snap.buffered_bytes, 0);
        assert_eq!(snap.delivered_bytes, 6);
    }

    #[test]
    fn percentile_nearest_rank() {
        assert_eq!(percentile_ms(&[], 95.0), 0.0);
        let v: Vec<f64> = (1..=100).map(f64::from).collect();
        assert_eq!(percentile_ms(&v, 95.0), 95.0);
        assert_eq!(percentile_ms(&v, 50.0), 50.0);
        assert_eq!(percentile_ms(&[7.0], 95.0), 7.0);
    }

    #[test]
    fn retirada_sin_aplicar_impide_declarar_el_vaciado() {
        // BEG-047 AC#1: barrera controlada entre retirada y
        // aplicación — la entrega se toma y se retiene sin
        // aplicarla (sin temporizadores: el plazo cero decide) —.
        // La cola ya no se da por vacía ni la vista por actualizada
        // hasta el `ack` de esa secuencia; un `ack` ajeno o
        // repetido no cierra nada.
        let q = queue();
        q.offer(SourceKind::Pty, "pty-stream", b"hola".to_vec(), Coalesce::Append);
        let delivery = q.take_next(Some(Duration::from_secs(2))).unwrap();
        assert_eq!(q.pending(), 0, "ya retirada de la cola");
        assert!(!q.is_drained(), "retirada sin aplicar no es vaciada");
        assert!(
            !q.await_drained(Duration::ZERO, SourceKind::Pty),
            "el vaciado no puede declararse completo"
        );
        let held = q.snapshot();
        assert_eq!(held.in_flight, 1, "en vuelo: {held:?}");
        assert!(
            held.to_json().contains("\"in_flight\":1"),
            "json={}",
            held.to_json()
        );
        assert!(!q.ack(delivery.seq + 99), "ack ajeno no cierra");
        assert!(!q.await_drained(Duration::ZERO, SourceKind::Pty));
        assert!(q.ack(delivery.seq), "ack de la secuencia en vuelo");
        assert!(!q.ack(delivery.seq), "ack repetido no vuelve a cerrar");
        assert!(q.is_drained());
        assert!(q.await_drained(Duration::ZERO, SourceKind::Pty));
        assert_eq!(q.snapshot().in_flight, 0);
    }

    #[test]
    fn desbordamiento_queda_contado_y_el_vaciado_es_explicito() {
        // BEG-047 AC#2/AC#3 en la cola: forzar el desbordamiento
        // descarta contado sin frenar al productor, la pérdida
        // queda en dropped_* y nada se declara actualizado hasta
        // drenar aplicando (take + ack por entrega).
        let q = queue();
        for i in 0..MAX_PENDING {
            q.offer(SourceKind::Domain, &format!("op-{i}"), b"d".to_vec(), Coalesce::Replace);
        }
        assert_eq!(
            q.offer(SourceKind::Domain, "op-extra", b"x".to_vec(), Coalesce::Replace),
            OfferOutcome::DroppedOverflow,
            "el productor no se frena: se descarta contado"
        );
        let snap = q.snapshot();
        assert_eq!(snap.pending, MAX_PENDING);
        assert_eq!(snap.dropped_overflow, 1);
        assert_eq!(snap.dropped_bytes, 1);
        assert!(!q.is_drained(), "con pendientes no hay vista actualizada");
        let mut applied = 0u64;
        while let Some(d) = q.take_next(Some(Duration::from_secs(2))) {
            assert!(q.ack(d.seq), "cada retirada se aplica una vez");
            applied += 1;
        }
        assert_eq!(applied, MAX_PENDING as u64);
        let done = q.snapshot();
        assert_eq!(done.in_flight, 0);
        assert!(q.is_drained(), "tras aplicar todo, vaciada: {done:?}");
        assert_eq!(
            done.offered_bytes,
            done.delivered_bytes + done.dropped_bytes,
            "bytes: ofrecidos = aplicados + perdidos: {done:?}"
        );
    }

    #[test]
    fn frontera_distinque_pendientes_aplicados_y_descartados() {
        // BEG-081 AC1: la frontera separa en cola, en vuelo sin
        // aplicar, aplicados (ack) y descartados; cada byte
        // ofrecido cae en exactamente un corte.
        let q = queue();
        for i in 0..MAX_PENDING {
            q.offer(SourceKind::Domain, &format!("op-{i}"), b"d".to_vec(), Coalesce::Replace);
        }
        assert_eq!(
            q.offer(SourceKind::Domain, "op-extra", b"xy".to_vec(), Coalesce::Replace),
            OfferOutcome::DroppedOverflow
        );
        let f = q.fence();
        assert_eq!(f.pending, MAX_PENDING);
        assert_eq!(f.pending_bytes, MAX_PENDING as u64);
        assert_eq!(f.in_flight, 0);
        assert_eq!(f.applied_bytes, 0);
        assert_eq!(f.discarded_bytes, 2);
        assert_eq!(f.discarded_since_resync, 2);
        assert!(f.is_partial());
        assert!(f.to_json().contains("\"coverage\":\"partial\""), "json={}", f.to_json());
        // Retirada sin aplicar: pasa a en vuelo, no a aplicada.
        let d = q.take_next(Some(Duration::from_secs(2))).unwrap();
        let f = q.fence();
        assert_eq!(f.in_flight, 1);
        assert_eq!(f.in_flight_bytes, 1);
        assert_eq!(f.applied_bytes, 0, "retirada no es aplicada");
        assert_eq!(
            f.pending_bytes + f.in_flight_bytes + f.applied_bytes + f.discarded_bytes,
            MAX_PENDING as u64 + 2,
            "identidad de bytes en la frontera: {f:?}"
        );
        assert!(q.ack(d.seq));
        let f = q.fence();
        assert_eq!(f.in_flight, 0);
        assert_eq!(f.applied_bytes, 1, "ack cuenta lo procesado");
    }

    #[test]
    fn fotos_de_descarte_acotadas_y_acreditar_la_olvidada_falla_cerrado() {
        // BEG-109: retirar entregas sin confirmar nunca apila fotos
        // de descarte sin límite; la olvidada no acredita (cerrado:
        // la época no avanza) y la retenida sí.
        let q = queue();
        let mut first_seq = 0u64;
        let mut last_seq = 0u64;
        for i in 0..(MAX_DROPPED_SEQ_SNAPSHOTS + 16) {
            match q.offer(
                SourceKind::Domain,
                &format!("k{i}"),
                b"d".to_vec(),
                Coalesce::Replace,
            ) {
                OfferOutcome::Queued(seq) => {
                    if i == 0 {
                        first_seq = seq;
                    }
                    last_seq = seq;
                }
                other => panic!("oferta {i} descartada: {other:?}"),
            }
            let d = q
                .take_next(Some(Duration::from_secs(2)))
                .expect("entrega retirada");
            assert_eq!(d.seq, last_seq);
        }
        assert_eq!(
            q.state.lock().unwrap().dropped_at_seq.len(),
            MAX_DROPPED_SEQ_SNAPSHOTS,
            "las fotos no crecen más allá de la cota"
        );
        assert_eq!(
            q.accredit_resync(first_seq),
            0,
            "acreditar hasta una secuencia olvidada no abre época"
        );
        assert_eq!(
            q.accredit_resync(last_seq),
            1,
            "acreditar hasta una secuencia retenida abre la época"
        );
    }

    #[test]
    fn descarte_drenado_sigue_parcial_y_resync_recupera_sin_reescribir() {
        // BEG-081 AC2+AC3: tras drenar todo, un descarte de la
        // época sigue tiñendo la frontera aunque la cola esté
        // vacía; acreditar la resincronización (entrega posterior
        // aplicada, p. ej. un RIS) abre época íntegra para el
        // futuro sin tocar la frontera ya tomada, y un descarte
        // nuevo vuelve a teñir.
        let q = queue();
        q.pause(SourceKind::Pty);
        let bel = vec![0x07u8; 1024];
        let mut saw_drop = false;
        for _ in 0..320 {
            if q.offer(SourceKind::Pty, "pty-stream", bel.clone(), Coalesce::Append)
                == OfferOutcome::DroppedOverflow
            {
                saw_drop = true;
            }
        }
        assert!(saw_drop, "saturación en pausa descarta contado");
        assert!(q.resume(SourceKind::Pty));
        while let Some(d) = q.take_next(Some(Duration::from_secs(2))) {
            assert!(q.ack(d.seq));
            let _ = d;
        }
        assert!(q.is_drained(), "cola físicamente vacía");
        let before = q.fence();
        assert!(before.is_partial(), "AC2: drenada pero con descarte: {before:?}");
        assert!(before.discarded_since_resync > 0);
        assert_eq!(before.pending, 0);
        // Llega una entrega íntegra posterior (la frontera nueva).
        q.offer(SourceKind::Pty, "pty-stream", b"\x1bc".to_vec(), Coalesce::Append);
        let ris = q.take_next(Some(Duration::from_secs(2))).unwrap();
        assert!(q.ack(ris.seq));
        assert_eq!(q.accredit_resync(ris.seq), 1, "acreditada la época 1");
        let after = q.fence();
        assert!(after.is_complete(), "AC3: época íntegra drenada: {after:?}");
        assert_eq!(after.discarded_since_resync, 0);
        assert_eq!(after.discarded_bytes, before.discarded_bytes, "el acumulado no se borra");
        assert!(before.is_partial(), "la frontera anterior no se reescribe");
        // Un descarte nuevo tiñe la época nueva.
        for i in 0..MAX_PENDING {
            q.offer(SourceKind::Domain, &format!("nuevo-{i}"), b"d".to_vec(), Coalesce::Replace);
        }
        assert_eq!(
            q.offer(SourceKind::Domain, "nuevo-extra", b"z".to_vec(), Coalesce::Replace),
            OfferOutcome::DroppedOverflow
        );
        let f = q.fence();
        assert!(f.is_partial());
        assert_eq!(f.discarded_since_resync, 1);
        assert_eq!(f.resync_epoch, 1);
    }

    #[test]
    fn control_sin_perdidas_frontera_completa() {
        // Control BEG-081: sin descartes y drenado, la frontera es
        // plena y la identidad cierra solo con aplicados.
        let q = queue();
        assert!(q.fence().is_complete());
        q.offer(SourceKind::Pty, "pty-stream", b"hola".to_vec(), Coalesce::Append);
        let d = q.take_next(Some(Duration::from_secs(2))).unwrap();
        assert!(q.ack(d.seq));
        let f = q.fence();
        assert!(f.is_complete(), "{f:?}");
        assert_eq!(f.applied_bytes, 4);
        assert_eq!(f.discarded_bytes, 0);
        assert!(f.to_json().contains("\"coverage\":\"complete\""), "json={}", f.to_json());
    }

    #[test]
    fn source_vocabulary_is_closed() {
        assert_eq!(SourceKind::parse("pty"), Some(SourceKind::Pty));
        assert_eq!(SourceKind::parse("inexistente"), None);
        assert!(SourceKind::Pty.queued());
        assert!(!SourceKind::Domain.queued());
    }

    // -- BEG-125: cadena extremo a extremo, histograma y apagado --

    use crate::ontology::{BasisRef, ObservationLevel};
    use crate::process::{ObservedIdentity, ProcessIdentity};
    use crate::situation::{
        EntityEvent, EntityId, EntityKind, SituationEvent, SourceId,
    };

    fn sense_identity(pid: u32, generation: u64) -> ObservedIdentity {
        ObservedIdentity::new(
            Some("app-beg125".to_string()),
            Some("win-1".to_string()),
            ProcessIdentity {
                pid,
                start_ticks: Some(generation),
                scope: Some("/user.slice".to_string()),
                uid: Some(1000),
                cwd: Some(std::path::PathBuf::from("/work/app")),
                exe: Some(std::path::PathBuf::from("/usr/bin/app")),
            },
        )
    }

    /// Eventos válidos y crecientes: `seq` y revisión globales
    /// crecientes (monótonos por sujeto), entidades cíclicas acotadas.
    fn sense_events(count: usize) -> Vec<SituationEvent> {
        (0..count)
            .map(|i| {
                let n = i as u64;
                SituationEvent::Entity(EntityEvent {
                    source: SourceId::new("feed").unwrap(),
                    seq: n + 1,
                    subject: sense_identity(1000 + (i % 16) as u32, 7000 + (i % 16) as u64),
                    kind: EntityKind::new("window").unwrap(),
                    id: EntityId::new(&format!("e{}", i % 128)).unwrap(),
                    revision: n + 1,
                    level: ObservationLevel::Observed,
                    basis: BasisRef::source("situation.feed"),
                })
            })
            .collect()
    }

    fn sense_situation() -> crate::situation::Situation {
        let mut s = crate::situation::Situation::new();
        assert!(matches!(
            s.declare_source(SourceId::new("feed").unwrap()),
            ApplyOutcome::Applied { .. }
        ));
        s
    }

    #[test]
    fn histograma_acotado_percentiles_como_cota_del_cubo() {
        // AC1 (instrumento): memoria fija, percentiles declarados como
        // cota superior del cubo, media/máximo exactos, vacío en cero.
        assert!(
            std::mem::size_of::<LatencyHistogram>() <= 600,
            "histograma={} bytes",
            std::mem::size_of::<LatencyHistogram>()
        );
        let mut h = LatencyHistogram::new();
        assert_eq!(h.percentile_ns(95.0), 0);
        assert_eq!(h.samples(), 0);
        for _ in 0..100 {
            h.record(Duration::from_micros(10));
        }
        for _ in 0..3 {
            h.record(Duration::from_millis(5));
        }
        assert_eq!(h.samples(), 103);
        assert_eq!(h.max_ns(), 5_000_000);
        // p50 cae en el cubo de ~10 µs: cota < 16 µs, nunca por debajo
        // de la muestra real ni por encima del doble +1.
        let p50 = h.percentile_ns(50.0);
        assert!(p50 >= 10_000 && p50 < 32_768, "p50={p50}");
        let p99 = h.percentile_ns(99.0);
        assert!(p99 >= 5_000_000, "p99={p99} debe cubrir el máximo");
        assert!(h.mean_ns() > 9_000 && h.mean_ns() < 200_000, "mean={}", h.mean_ns());
        // Registrar 100k muestras no crece el histograma.
        let before = std::mem::size_of_val(&h);
        for _ in 0..100_000 {
            h.record(Duration::from_micros(3));
        }
        assert_eq!(std::mem::size_of_val(&h), before);
        assert!(h.to_json().contains("\"percentile\":\"bucket_upper_bound\""));
    }

    #[test]
    fn cadena_reposo_y_carga_sobre_los_componentes_reales() {
        // AC1/AC2: la cadena productor→cola→situación→entrega medida
        // por etapas; en reposo (trickle) sin pérdidas y con la misma
        // proyección que aplicar directamente; en ráfaga, la pérdida
        // por saturación contada y la identidad de eventos cerrada.
        let meter = SenseMeter::new(true);

        // Reposo: hueco del consumidor de 1 ms, 24 eventos.
        let q = queue();
        let mut situation = sense_situation();
        let events = sense_events(24);
        let expected: Vec<SituationEvent> = events.clone();
        let report = run_sense_chain(
            &q,
            &mut situation,
            &meter,
            events,
            ChainMode::Interleaved {
                consumer_delay: Duration::from_millis(1),
            },
        );
        assert_eq!(report.lost_events, 0, "{report:?}");
        assert_eq!(report.applied, 24);
        assert_eq!(report.delivered_bytes as usize > 0, true);
        for stage in SenseStage::ALL {
            assert_eq!(
                meter.histogram(stage).samples(),
                24,
                "etapa {} sin muestras: {report:?}",
                stage.as_str()
            );
        }
        // La espera en cola recoge el hueco del consumidor (≥ ~1 ms
        // en el máximo) y el extremo a extremo la domina.
        let wait = meter.histogram(SenseStage::QueueWait);
        assert!(wait.max_ns() >= 900_000, "wait max={}ns", wait.max_ns());
        // Misma proyección que aplicar los eventos sin cadena.
        let mut direct = sense_situation();
        for event in expected {
            direct.apply(event);
        }
        assert_eq!(situation.snapshot(), direct.snapshot());

        // Carga en ráfaga: 400 ofertas distintas > 256 de la cola.
        let q2 = queue();
        let mut situation2 = sense_situation();
        let meter2 = SenseMeter::new(true);
        let report2 = run_sense_chain(&q2, &mut situation2, &meter2, sense_events(400), ChainMode::Burst);
        assert_eq!(report2.offered_events, 400);
        assert_eq!(report2.applied + report2.lost_events, 400, "{report2:?}");
        assert!(report2.lost_events > 0, "la ráfaga debe desbordar: {report2:?}");
        assert!(report2.queue_max_pending_seen <= MAX_PENDING);
        assert_eq!(report2.queue_dropped_overflow, report2.lost_events);
        // Identidad de la cola tras drenar: sin pendientes ni vuelo.
        let snap = q2.snapshot();
        assert_eq!(snap.pending, 0);
        assert_eq!(snap.in_flight, 0);
        assert_eq!(
            snap.offered_bytes,
            snap.delivered_bytes + snap.dropped_bytes,
            "bytes de la cola sin cerrar: {snap:?}"
        );
    }

    #[test]
    fn instrumentacion_apagada_no_deja_muestras_ni_cambia_resultado() {
        // AC3: apagada = coste cero (sin reloj, sin cerrojo, sin
        // muestras) y comportamiento idéntico demostrado ejecutando
        // la misma cadena encendida y apagada.
        let run = |enabled: bool| {
            let q = queue();
            let mut situation = sense_situation();
            let meter = SenseMeter::new(enabled);
            let report = run_sense_chain(
                &q,
                &mut situation,
                &meter,
                sense_events(48),
                ChainMode::Interleaved {
                    consumer_delay: Duration::ZERO,
                },
            );
            (situation.snapshot(), report, meter)
        };
        let (snap_on, report_on, meter_on) = run(true);
        let (snap_off, report_off, meter_off) = run(false);

        assert_eq!(snap_on, snap_off, "la proyección no puede depender del medidor");
        for (field_on, field_off) in [
            (report_on.applied, report_off.applied),
            (report_on.lost_events, report_off.lost_events),
            (report_on.delivered_bytes, report_off.delivered_bytes),
            (report_on.queue_offered, report_off.queue_offered),
            (report_on.queue_delivered, report_off.queue_delivered),
            (report_on.situation_applied, report_off.situation_applied),
        ] {
            assert_eq!(field_on, field_off);
        }
        for stage in SenseStage::ALL {
            assert_eq!(
                meter_off.histogram(stage).samples(),
                0,
                "apagado no debe registrar la etapa {}",
                stage.as_str()
            );
            assert_eq!(meter_on.histogram(stage).samples(), 48);
        }
        // `timed` apagado devuelve el resultado intacto y encendido mide.
        let off = SenseMeter::new(false);
        assert_eq!(off.timed(SenseStage::Deliver, || 42), 42);
        assert_eq!(off.histogram(SenseStage::Deliver).samples(), 0);
        let on = SenseMeter::new(true);
        assert_eq!(on.timed(SenseStage::Deliver, || 42), 42);
        assert_eq!(on.histogram(SenseStage::Deliver).samples(), 1);
    }

    /// Query `USER_HZ` (`_SC_CLK_TCK`) via `sysconf`, falling back to `100`
    /// when unavailable or non-positive.
    fn clock_ticks_per_second() -> u64 {
        const SC_CLK_TCK: std::ffi::c_int = 2; // Linux glibc (x86_64 and aarch64)
        extern "C" {
            fn sysconf(name: std::ffi::c_int) -> std::ffi::c_long;
        }
        // SAFETY: `sysconf(_SC_CLK_TCK)` has no pointer arguments or preconditions.
        let hz = unsafe { sysconf(SC_CLK_TCK) };
        clk_tck_or_fallback(hz)
    }

    fn clk_tck_or_fallback(raw: std::ffi::c_long) -> u64 {
        if raw > 0 {
            raw as u64
        } else {
            100
        }
    }

    #[test]
    fn clock_ticks_per_second_is_positive_with_safe_fallback() {
        assert_eq!(clk_tck_or_fallback(-1), 100);
        assert_eq!(clk_tck_or_fallback(0), 100);
        assert_eq!(clk_tck_or_fallback(250), 250);
        assert!(clock_ticks_per_second() > 0);
    }

    fn proc_self_stats() -> (u64, u64) {
        // (VmRSS KiB, utime+stime ticks) del propio proceso.
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let rss_kib: u64 = status
            .lines()
            .find(|l| l.starts_with("VmRSS:"))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
        let ticks: u64 = stat
            .rsplit(')')
            .next()
            .map(|tail| {
                let f: Vec<&str> = tail.split_whitespace().collect();
                // Tras comm: campo 3 en adelante; utime=14, stime=15 (1-based)
                let utime: u64 = f.get(11).and_then(|v| v.parse().ok()).unwrap_or(0);
                let stime: u64 = f.get(12).and_then(|v| v.parse().ok()).unwrap_or(0);
                utime + stime
            })
            .unwrap_or(0);
        (rss_kib, ticks)
    }

    /// Arnés de medición BEG-125: reposo, carga, ráfaga y encendido/
    /// apagado sobre la cadena real, con invariantes siempre
    /// comprobadas. Por defecto corre pequeño (rápido en la suite);
    /// con `BEG125_MEASURE=1` corre el tamaño del baseline que
    /// `lab/042-puertas/medir-latencia.mjs` archiva. Imprime una
    /// línea `BEG125_JSON=...` que el laboratorio convierte en
    /// informe; sin la variable, el JSON se imprime igual pero con
    /// tamaños de suite (nadie lo archiva como baseline).
    #[test]
    fn medicion_extremo_a_extremo() {
        let measure = std::env::var("BEG125_MEASURE").is_ok();
        let (reposo_n, carga_n, burst_n, onoff_n, delay_ms) = if measure {
            (200usize, 8000usize, 3000usize, 8000usize, 2u64)
        } else {
            (24usize, 400usize, 600usize, 200usize, 1u64)
        };

        let run = |count: usize, mode: ChainMode, enabled: bool| {
            let q = queue();
            let mut situation = sense_situation();
            let meter = SenseMeter::new(enabled);
            let started = Instant::now();
            let report = run_sense_chain(&q, &mut situation, &meter, sense_events(count), mode);
            let wall_ms = started.elapsed().as_secs_f64() * 1000.0;
            (report, wall_ms)
        };

        let (reposo, reposo_wall) = run(
            reposo_n,
            ChainMode::Interleaved {
                consumer_delay: Duration::from_millis(delay_ms),
            },
            true,
        );
        let (carga, carga_wall) = run(
            carga_n,
            ChainMode::Interleaved {
                consumer_delay: Duration::ZERO,
            },
            true,
        );
        let (burst, burst_wall) = run(burst_n, ChainMode::Burst, true);
        let (on, on_wall) = run(
            onoff_n,
            ChainMode::Interleaved {
                consumer_delay: Duration::ZERO,
            },
            true,
        );
        let (off, off_wall) = run(
            onoff_n,
            ChainMode::Interleaved {
                consumer_delay: Duration::ZERO,
            },
            false,
        );

        assert_eq!(reposo.lost_events, 0);
        assert_eq!(reposo.applied, reposo_n as u64);
        assert_eq!(carga.lost_events, 0);
        assert_eq!(carga.applied, carga_n as u64);
        assert_eq!(burst.applied + burst.lost_events, burst_n as u64);
        assert_eq!((on.applied, on.delivered_bytes), (off.applied, off.delivered_bytes));
        for stage in SenseStage::ALL {
            assert_eq!(off.meter.stage(stage).samples(), 0);
        }

        let (rss_kib, cpu_ticks) = proc_self_stats();
        let hz = clock_ticks_per_second();
        println!(
            "BEG125_JSON={}",
            format!(
                "{{\"measure\":{},\"reposo\":{{\"wall_ms\":{reposo_wall:.3},\"report\":{},\"events\":{reposo_n}}},\"carga\":{{\"wall_ms\":{carga_wall:.3},\"report\":{},\"events\":{carga_n}}},\"burst\":{{\"wall_ms\":{burst_wall:.3},\"report\":{},\"events\":{burst_n}}},\"instrumentacion\":{{\"on_wall_ms\":{on_wall:.3},\"off_wall_ms\":{off_wall:.3},\"on\":{},\"off\":{},\"events\":{onoff_n}}},\"proceso\":{{\"rss_kib\":{rss_kib},\"cpu_ticks\":{cpu_ticks},\"cpu_hz\":{hz}}}}}",
                measure,
                reposo.to_json(),
                carga.to_json(),
                burst.to_json(),
                on.to_json(),
                off.to_json(),
            )
        );
    }

}
