//! BEG-032 — Sonda de geometría en una aplicación Rust y WASM **propia**.
//!
//! Una captura no revela qué medida tomó el motor antes de recortar un
//! texto. Esta demo es un mini-motor de medida de texto/cajas sintético
//! (determinista, sin fuentes reales) con objetos identificables, más un
//! **productor de eventos de geometría** («la sonda») que anuncia medida
//! y caja de UN objeto seleccionado durante un plazo, sin recargar la
//! instancia (activación en caliente).
//!
//! Contrato de eventos (versión identificada en cada evento):
//! `begira.sonda.geometry/1`. Campos: `contract`, `seq`, `object_id`,
//! `measured_width`, `measured_height`, `box_{x,y,w,h}`,
//! `container_width`, `clipped`, `tick`. **Nunca** el texto medido: solo
//! medidas, cajas e ids.
//!
//! Modelo de activación: `Idle -> Active{object, expires_at} <-> Paused`.
//! El llamante aporta un reloj lógico monótono (`now_tick`, en ms): en
//! navegador es `performance.now()`, en nativo `Instant::elapsed`. Al
//! pausar o vencer el plazo cesa la emisión. La cola es acotada y no
//! bloqueante: si se llena se cuentan `dropped` y el cálculo nunca
//! espera al consumidor. La observación no altera el resultado: la
//! geometría se calcula primero y el evento es una copia posterior.

use std::collections::VecDeque;

/// Versión del contrato, presente en cada evento y en el resumen.
pub const CONTRACT: &str = "begira.sonda.geometry/1";
/// Capacidad fija de la cola de eventos (no bloqueante).
pub const QUEUE_CAPACITY: usize = 64;
/// Plazo por defecto de la activación: diez segundos (en ticks de ms).
pub const DEFAULT_TTL_TICKS: u64 = 10_000;

/// Caja de un objeto medido, en unidades sintéticas (px de la demo).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Box_ {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Geometría devuelta por el motor para un objeto.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geometry {
    pub box_: Box_,
    pub measured_width: f64,
    pub measured_height: f64,
    pub clipped: bool,
}

/// Un evento del contrato `begira.sonda.geometry/1`. Sin texto jamás.
#[derive(Debug, Clone, PartialEq)]
pub struct GeometryEvent {
    pub contract: &'static str,
    pub seq: u64,
    pub object_id: String,
    pub measured_width: f64,
    pub measured_height: f64,
    pub box_x: f64,
    pub box_y: f64,
    pub box_w: f64,
    pub box_h: f64,
    pub container_width: f64,
    pub clipped: bool,
    pub tick: u64,
}

#[derive(Debug, Clone, PartialEq)]
enum ProbeState {
    Idle,
    Active { object_id: String, expires_at: u64 },
    Paused { object_id: String, expires_at: u64 },
}

/// Productor de eventos de geometría: activación en caliente por
/// objeto y plazo, cola acotada no bloqueante con pérdidas contadas.
#[derive(Debug)]
pub struct Probe {
    state: ProbeState,
    queue: VecDeque<GeometryEvent>,
    next_seq: u64,
    pub emitted: u64,
    pub dropped: u64,
    /// Intentos de emisión del objeto seleccionado mientras la sonda
    /// estaba en pausa: la pérdida se cuenta y se declara, no se oculta,
    /// y nunca bloquea el cálculo que la provoca.
    pub paused_missed: u64,
}

impl Probe {
    pub fn new() -> Self {
        Probe {
            state: ProbeState::Idle,
            queue: VecDeque::new(),
            next_seq: 1,
            emitted: 0,
            dropped: 0,
            paused_missed: 0,
        }
    }

    /// Activa (o re-apunta) la sonda a UN objeto hasta `now + ttl`.
    /// En caliente: no requiere recargar ni recrear el motor.
    pub fn activate(&mut self, object_id: &str, now_tick: u64, ttl_ticks: u64) {
        self.state = ProbeState::Active {
            object_id: object_id.to_string(),
            expires_at: now_tick.saturating_add(ttl_ticks),
        };
    }

    /// Pausa la emisión sin perder la selección ni el vencimiento.
    pub fn pause(&mut self) {
        if let ProbeState::Active { object_id, expires_at } = &self.state {
            self.state = ProbeState::Paused { object_id: object_id.clone(), expires_at: *expires_at };
        }
    }

    /// Pausa en `now_tick`: primero caduca si el plazo ya venció, así
    /// pausar tarde jamás crea una pausa zombi más allá de `expires_at`.
    pub fn pause_at(&mut self, now_tick: u64) {
        self.expire_if_needed(now_tick);
        self.pause();
    }

    /// Reanuda si el plazo sigue vivo en `now_tick`; si venció, cesa
    /// (`Idle`): reanudar una pausa caducada exige `activate` nuevo.
    pub fn resume(&mut self, now_tick: u64) {
        if let ProbeState::Paused { object_id, expires_at } = &self.state {
            if now_tick < *expires_at {
                self.state = ProbeState::Active { object_id: object_id.clone(), expires_at: *expires_at };
            } else {
                self.state = ProbeState::Idle;
            }
        }
    }

    pub fn deactivate(&mut self) {
        self.state = ProbeState::Idle;
    }

    /// Transición perezosa a `Idle` si el plazo venció en `now_tick`.
    /// Aplica a `Active` y a `Paused` (BEG-101): pausar no congela el
    /// plazo contratado; sin esto, una pausa cerca del vencimiento
    /// mantenía la sesión viva y las pérdidas crecían sin límite.
    pub fn expire_if_needed(&mut self, now_tick: u64) {
        let expired = match &self.state {
            ProbeState::Active { expires_at, .. } | ProbeState::Paused { expires_at, .. } => {
                now_tick >= *expires_at
            }
            ProbeState::Idle => false,
        };
        if expired {
            self.state = ProbeState::Idle;
        }
    }

    /// ¿Está en pausa apuntando a este objeto?
    pub fn is_paused_for(&self, object_id: &str) -> bool {
        matches!(&self.state, ProbeState::Paused { object_id: sel, .. } if sel == object_id)
    }

    /// Código de estado: 0 inactivo, 1 activo, 2 en pausa.
    pub fn state_code(&self) -> i32 {
        match &self.state {
            ProbeState::Idle => 0,
            ProbeState::Active { .. } => 1,
            ProbeState::Paused { .. } => 2,
        }
    }

    /// ¿Emite para este objeto en este tick? (activo, mismo objeto, no vencido)
    pub fn is_active_for(&self, object_id: &str, now_tick: u64) -> bool {
        match &self.state {
            ProbeState::Active { object_id: sel, expires_at } => {
                sel == object_id && now_tick < *expires_at
            }
            _ => false,
        }
    }

    /// Intento no bloqueante de encolar. Si la cola está llena, cuenta
    /// la pérdida y devuelve `false` sin esperar jamás al consumidor.
    pub fn try_emit(&mut self, ev: GeometryEvent) -> bool {
        if self.queue.len() >= QUEUE_CAPACITY {
            self.dropped += 1;
            return false;
        }
        self.queue.push_back(ev);
        self.emitted += 1;
        true
    }

    /// Drena la cola (lo que haría el consumidor: p. ej. volcar a DOM/log).
    pub fn drain(&mut self) -> Vec<GeometryEvent> {
        self.queue.drain(..).collect()
    }

    pub fn queued(&self) -> usize {
        self.queue.len()
    }
}

impl Default for Probe {
    fn default() -> Self {
        Self::new()
    }
}

/// Mini-motor de medida sintético y determinista.
///
/// Ancho = suma por carácter de un factor según su clase × tamaño de
/// fuente; alto de línea = 1.25 × tamaño. La caja se desplaza según el
/// índice del objeto. `clipped` si la medida supera el contenedor: es
/// la decisión de recorte cuya evidencia previa quiere capturar la sonda.
pub struct Engine;

impl Engine {
    pub fn measure(
        &self,
        probe: Option<&mut Probe>,
        object_id: &str,
        object_index: usize,
        text: &str,
        font_size: f64,
        container_width: f64,
        now_tick: u64,
    ) -> Geometry {
        let width: f64 = text.chars().map(|c| char_factor(c) * font_size).sum();
        let height = font_size * 1.25;
        let geom = Geometry {
            box_: Box_ {
                x: (object_index as f64) * 4.0,
                y: (object_index as f64) * height,
                w: width,
                h: height,
            },
            measured_width: width,
            measured_height: height,
            clipped: width > container_width,
        };
        // La observación ocurre DESPUÉS de calcular y no toca `geom`:
        // misma geometría con y sin sonda, por construcción.
        if let Some(p) = probe {
            p.expire_if_needed(now_tick);
            if p.is_paused_for(object_id) {
                // Pérdida visible y contada; el cálculo ya terminó y
                // no espera a nadie (BEG-074 AC#2).
                p.paused_missed += 1;
            }
            if p.is_active_for(object_id, now_tick) {
                let seq = p.next_seq;
                p.next_seq += 1;
                let ev = GeometryEvent {
                    contract: CONTRACT,
                    seq,
                    object_id: object_id.to_string(),
                    measured_width: geom.measured_width,
                    measured_height: geom.measured_height,
                    box_x: geom.box_.x,
                    box_y: geom.box_.y,
                    box_w: geom.box_.w,
                    box_h: geom.box_.h,
                    container_width,
                    clipped: geom.clipped,
                    tick: now_tick,
                };
                let _ = p.try_emit(ev); // nunca bloquea; si llena, cuenta
            }
        }
        geom
    }
}

fn char_factor(c: char) -> f64 {
    // Métrica sintética documentada (no es una fuente real).
    match c {
        ' ' => 0.30,
        'i' | 'l' | 'j' | '.' | ',' | ':' | ';' | '|' => 0.28,
        'm' | 'w' | 'M' | 'W' => 0.92,
        '0'..='9' => 0.58,
        _ if c.is_uppercase() => 0.72,
        _ => 0.56,
    }
}

/// Texto sintético de `n` caracteres (clases variadas, determinista).
pub fn synthetic_text(n: usize) -> String {
    const POOL: [char; 9] = ['a', 'i', 'm', 'W', '7', ' ', 'K', 'l', 'o'];
    (0..n).map(|i| POOL[i % POOL.len()]).collect()
}

/// Ejes exactos de la matriz sintética del DoD (producto = 6.561 pares):
/// 9 longitudes × 9 tamaños × 9 objetos × 9 anchos de contenedor.
pub const AXIS_CHARS: [usize; 9] = [0, 1, 2, 5, 10, 20, 40, 80, 160];
pub const AXIS_FONT: [f64; 9] = [8.0, 10.0, 12.0, 14.0, 16.0, 20.0, 24.0, 32.0, 48.0];
pub const AXIS_OBJECTS: [&str; 9] = [
    "obj-0", "obj-1", "obj-2", "obj-3", "obj-4", "obj-5", "obj-6", "obj-7", "obj-8",
];
pub const AXIS_CONTAINER: [f64; 9] = [0.0, 10.0, 25.0, 50.0, 100.0, 200.0, 400.0, 800.0, 1600.0];
pub const MATRIX_PAIRS: usize = 9 * 9 * 9 * 9; // 6.561

/// Resultado de comparar, celda a celda, la geometría sin sonda y con
/// sonda activa sobre esa celda: deben ser idénticas en las 6.561.
pub struct MatrixReport {
    pub pairs: usize,
    pub identical: usize,
    pub events_emitted: u64,
    pub events_dropped: u64,
    pub foreign_events: usize, // eventos de objetos no seleccionados (debe ser 0)
}

pub fn run_matrix(engine: &Engine) -> MatrixReport {
    let mut identical = 0usize;
    let mut emitted = 0u64;
    let mut dropped = 0u64;
    let mut foreign = 0usize;
    for &n in &AXIS_CHARS {
        for &font in &AXIS_FONT {
            for (idx, obj) in AXIS_OBJECTS.iter().enumerate() {
                for &cont in &AXIS_CONTAINER {
                    let text = synthetic_text(n);
                    let plain = engine.measure(None, obj, idx, &text, font, cont, 0);
                    // Sonda activada en caliente para ESTE objeto antes
                    // de medirlo; el reloj lógico no vence (ttl grande).
                    let mut probe = Probe::new();
                    probe.activate(obj, 0, u64::MAX / 2);
                    let observed =
                        engine.measure(Some(&mut probe), obj, idx, &text, font, cont, 1);
                    if plain == observed {
                        identical += 1;
                    }
                    emitted += probe.emitted;
                    dropped += probe.dropped;
                    for ev in probe.drain() {
                        if ev.object_id != *obj || ev.contract != CONTRACT {
                            foreign += 1;
                        }
                    }
                }
            }
        }
    }
    MatrixReport { pairs: MATRIX_PAIRS, identical, events_emitted: emitted, events_dropped: dropped, foreign_events: foreign }
}

/// Comprobaciones de escenario de los AC#1-2, ejecutables en nativo y WASM.
pub struct ScenarioReport {
    pub activated_hot: bool,     // AC#1: selección en caliente, sin recargar
    pub exclusion_ok: bool,      // sonda en A => cero eventos de B
    pub paused_silent: bool,     // AC#2: pausar => cesan los eventos
    pub paused_missed: u64,      // AC#2 (BEG-074): pérdida en pausa contada
    pub paused_expired_ok: bool, // BEG-101: pausa en el 9 s caduca en su plazo
    pub expired_silent: bool,    // AC#2: vencer (10 s) => cesan
    pub resumed_emits: bool,     // reanudar dentro de plazo => vuelve a emitir
    pub queue_drops: u64,        // AC#2: cola llena => pérdidas contadas
    pub queue_emitted: u64,
    pub text_leaked: bool,       // ningún evento contiene el texto (por tipo y por valor)
    pub sample_event: String,    // primer evento serializado (evidencia)
}

pub fn run_scenarios(engine: &Engine) -> ScenarioReport {
    let secret = "texto-secreto-que-no-debe-salir";
    // AC#1: el motor ya existe; la sonda se activa en caliente para
    // obj-A con plazo de 10 s (10_000 ticks de ms) en tick 1_000.
    let mut probe = Probe::new();
    probe.activate("obj-A", 1_000, DEFAULT_TTL_TICKS);
    let hot = probe.is_active_for("obj-A", 1_001) && !probe.is_active_for("obj-B", 1_001);

    let _ = engine.measure(Some(&mut probe), "obj-A", 0, secret, 16.0, 100.0, 1_002);
    let _ = engine.measure(Some(&mut probe), "obj-B", 1, secret, 16.0, 100.0, 1_003);
    let _ = engine.measure(Some(&mut probe), "obj-A", 0, secret, 16.0, 100.0, 1_004);
    let evs = probe.drain();
    let exclusion_ok = evs.len() == 2 && evs.iter().all(|e| e.object_id == "obj-A");
    let text_leaked = evs.iter().any(|e| format!("{:?}", e).contains("texto-secreto"));
    let sample_event = evs.first().map(|e| format!(
        "{{\"contract\":\"{}\",\"seq\":{},\"object_id\":\"{}\",\"measured_width\":{},\
\"measured_height\":{},\"box\":[{},{},{},{}],\"container_width\":{},\"clipped\":{},\"tick\":{}}}",
        e.contract, e.seq, e.object_id, e.measured_width, e.measured_height,
        e.box_x, e.box_y, e.box_w, e.box_h, e.container_width, e.clipped, e.tick)).unwrap_or_default();

    // AC#2 pausa: en pausa no emite; al reanudar (dentro de plazo) sí.
    // BEG-074: la pérdida durante la pausa se cuenta (paused_missed).
    probe.pause();
    let before = probe.emitted;
    let _ = engine.measure(Some(&mut probe), "obj-A", 0, secret, 16.0, 100.0, 2_000);
    let _ = engine.measure(Some(&mut probe), "obj-A", 0, secret, 16.0, 100.0, 2_001);
    let paused_silent =
        probe.emitted == before && probe.queued() == 0 && probe.paused_missed == 2;
    let paused_missed = probe.paused_missed;
    probe.resume(2_001);
    let _ = engine.measure(Some(&mut probe), "obj-A", 0, secret, 16.0, 100.0, 2_002);
    let resumed_emits = probe.emitted == before + 1;
    probe.drain();

    // BEG-101: pausa en el segundo 9 sin entregas; al llegar el plazo
    // (11_000) la pausa caduca, las pérdidas cesan y reanudar no
    // resucita: hace falta una activación vigente explícita.
    let mut p4 = Probe::new();
    p4.activate("obj-A", 1_000, DEFAULT_TTL_TICKS);
    let _ = engine.measure(Some(&mut p4), "obj-A", 0, secret, 16.0, 100.0, 1_001);
    p4.pause_at(10_000);
    let _ = engine.measure(Some(&mut p4), "obj-A", 0, secret, 16.0, 100.0, 10_999);
    p4.expire_if_needed(11_000);
    let _ = engine.measure(Some(&mut p4), "obj-A", 0, secret, 16.0, 100.0, 99_000);
    p4.resume(99_001);
    let _ = engine.measure(Some(&mut p4), "obj-A", 0, secret, 16.0, 100.0, 99_002);
    let paused_expired_ok = p4.state_code() == 0 && p4.paused_missed == 1 && p4.emitted == 1;
    p4.activate("obj-A", 100_000, DEFAULT_TTL_TICKS);
    let _ = engine.measure(Some(&mut p4), "obj-A", 0, secret, 16.0, 100.0, 100_001);
    let paused_expired_ok = paused_expired_ok && p4.emitted == 2;

    // AC#2 vencimiento: activa en 1_000 con 10_000 ms => muere en 11_000.
    let mut p2 = Probe::new();
    p2.activate("obj-A", 1_000, DEFAULT_TTL_TICKS);
    let _ = engine.measure(Some(&mut p2), "obj-A", 0, secret, 16.0, 100.0, 10_999);
    let alive_before_deadline = p2.emitted == 1;
    let _ = engine.measure(Some(&mut p2), "obj-A", 0, secret, 16.0, 100.0, 11_000);
    let _ = engine.measure(Some(&mut p2), "obj-A", 0, secret, 16.0, 100.0, 99_000);
    let expired_silent = alive_before_deadline && p2.emitted == 1;

    // AC#2 cola llena: 200 emisiones sin drenar, capacidad 64.
    let mut p3 = Probe::new();
    p3.activate("obj-A", 0, u64::MAX / 2);
    for i in 0..200u64 {
        let _ = engine.measure(Some(&mut p3), "obj-A", 0, secret, 16.0, 100.0, i + 1);
    }
    ScenarioReport {
        activated_hot: hot,
        exclusion_ok,
        paused_silent,
        paused_missed,
        paused_expired_ok,
        expired_silent,
        resumed_emits,
        queue_drops: p3.dropped,
        queue_emitted: p3.emitted,
        text_leaked,
        sample_event,
    }
}

/// Resumen completo en texto (mismo formato en nativo, Node y navegador).
/// `overhead_pct` lo mide el anfitrión (reloj real), aquí se inserta.
pub fn full_summary(overhead_pct: f64, elapsed_ms_with: f64, elapsed_ms_without: f64) -> String {
    let engine = Engine;
    let m = run_matrix(&engine);
    let s = run_scenarios(&engine);
    let ok = m.identical == m.pairs && m.foreign_events == 0 && s.activated_hot
        && s.exclusion_ok && s.paused_silent && s.paused_expired_ok && s.expired_silent
        && s.resumed_emits
        && !s.text_leaked && s.queue_drops == 200 - QUEUE_CAPACITY as u64
        && s.queue_emitted == QUEUE_CAPACITY as u64;
    format!(
        "contract={} verdict={}\n\
         matrix_pairs={} identical={} events_emitted={} events_dropped={} foreign_events={}\n\
         overhead_pct={:.2} elapsed_ms_without={:.3} elapsed_ms_with={:.3}\n\
         activated_hot={} exclusion_ok={} paused_silent={} paused_expired_ok={} expired_silent={} resumed_emits={}\n\
         queue_capacity={} queue_emitted={} queue_drops={} paused_missed={} text_leaked={}\n\
         sample_event={}",
        CONTRACT, if ok { "PASS" } else { "FAIL" },
        m.pairs, m.identical, m.events_emitted, m.events_dropped, m.foreign_events,
        overhead_pct, elapsed_ms_without, elapsed_ms_with,
        s.activated_hot, s.exclusion_ok, s.paused_silent, s.paused_expired_ok,
        s.expired_silent, s.resumed_emits,
        QUEUE_CAPACITY, s.queue_emitted, s.queue_drops, s.paused_missed, s.text_leaked,
        s.sample_event)
}

/// Una pasada completa de medida sobre la matriz (para que el anfitrión
/// mida la sobrecarga con su reloj real). Devuelve una suma de control.
pub fn measure_pass(with_probe: bool) -> f64 {
    let engine = Engine;
    let mut probe = Probe::new();
    if with_probe {
        probe.activate(AXIS_OBJECTS[0], 0, u64::MAX / 2);
    }
    let mut acc = 0.0f64;
    for &n in &AXIS_CHARS {
        let text = synthetic_text(n);
        for &font in &AXIS_FONT {
            for (idx, obj) in AXIS_OBJECTS.iter().enumerate() {
                for &cont in &AXIS_CONTAINER {
                    let g = if with_probe {
                        engine.measure(Some(&mut probe), obj, idx, &text, font, cont, 7)
                    } else {
                        engine.measure(None, obj, idx, &text, font, cont, 7)
                    };
                    acc += g.measured_width + g.box_.x + g.box_.y;
                }
            }
        }
    }
    acc + probe.emitted as f64 * 0.0 // la sonda no entra en la geometría
}

/// Serializa un evento del contrato (sin texto jamás).
pub fn event_json(e: &GeometryEvent) -> String {
    format!(
        "{{\"contract\":\"{}\",\"seq\":{},\"object_id\":\"{}\",\"measured_width\":{},\
\"measured_height\":{},\"box\":[{},{},{},{}],\"container_width\":{},\"clipped\":{},\"tick\":{}}}",
        e.contract, e.seq, e.object_id, e.measured_width, e.measured_height,
        e.box_x, e.box_y, e.box_w, e.box_h, e.container_width, e.clipped, e.tick)
}

/// Los DOS objetos de la instancia abierta (BEG-074 AC#1): el anfitrión
/// elige uno por índice y la sesión lo observa sin recargar la instancia.
pub const DEMO_OBJECTS: [&str; 2] = ["app-obj-A", "app-obj-B"];
pub const DEMO_TEXTS: [&str; 2] = [
    "medida sintetica del primer objeto de la instancia abierta",
    "Wm7 segundo objeto, mas breve",
];
pub const DEMO_FONT: f64 = 16.0;
pub const DEMO_CONTAINER: f64 = 120.0;

/// Sesión viva sobre la instancia YA abierta (BEG-074): el motor mide
/// ambos objetos en cada `app_tick` haya sonda o no (la aplicación no
/// se detiene nunca); la sonda solo entrega eventos del objeto
/// seleccionado mientras está activa y dentro de plazo.
pub struct Session {
    probe: Probe,
    pub app_ticks: u64,
    checksum: f64,
    last_now: u64,
}

impl Session {
    pub fn new() -> Self {
        Session { probe: Probe::new(), app_ticks: 0, checksum: 0.0, last_now: 0 }
    }

    pub fn activate_idx(&mut self, idx: usize, now_tick: u64, ttl_ticks: u64) -> bool {
        match DEMO_OBJECTS.get(idx) {
            Some(obj) => {
                self.last_now = now_tick;
                self.probe.activate(obj, now_tick, ttl_ticks);
                true
            }
            None => false,
        }
    }

    pub fn pause(&mut self) -> bool {
        self.pause_at(self.last_now)
    }

    /// Pausa en `now_tick` (reloj del camino de espera): caduca antes
    /// de pausar si el plazo ya venció. Devuelve 1 si estaba activa.
    pub fn pause_at(&mut self, now_tick: u64) -> bool {
        self.last_now = now_tick;
        self.probe.expire_if_needed(now_tick);
        let was = self.probe.state_code() == 1;
        self.probe.pause();
        was
    }

    pub fn resume(&mut self, now_tick: u64) -> bool {
        self.last_now = now_tick;
        self.probe.resume(now_tick);
        self.probe.state_code() == 1
    }

    pub fn deactivate(&mut self) {
        self.probe.deactivate();
    }

    /// Un tick de la aplicación observada: mide AMBOS objetos siempre.
    /// Devuelve la suma de control acumulada (avanza con y sin sonda,
    /// en pausa y tras vencer: la app sigue calculando).
    pub fn app_tick(&mut self, now_tick: u64) -> f64 {
        self.last_now = now_tick;
        let engine = Engine;
        for (idx, obj) in DEMO_OBJECTS.iter().enumerate() {
            let g = engine.measure(
                Some(&mut self.probe), obj, idx, DEMO_TEXTS[idx], DEMO_FONT,
                DEMO_CONTAINER, now_tick);
            self.checksum += g.measured_width + g.box_.x + g.box_.y;
        }
        self.app_ticks += 1;
        self.checksum
    }

    pub fn state_code(&mut self) -> i32 {
        self.probe.expire_if_needed(self.last_now);
        self.probe.state_code()
    }

    /// Sondeo en `now_tick`: el camino de espera también lleva reloj,
    /// así una pausa sin ticks caduca al llegar a su plazo aunque no
    /// haya entregas ni medidas intermedias.
    pub fn state_code_at(&mut self, now_tick: u64) -> i32 {
        self.last_now = now_tick;
        self.probe.expire_if_needed(now_tick);
        self.probe.state_code()
    }

    pub fn emitted(&self) -> u64 { self.probe.emitted }
    pub fn dropped(&self) -> u64 { self.probe.dropped }
    pub fn paused_missed(&self) -> u64 { self.probe.paused_missed }
    pub fn queued(&self) -> usize { self.probe.queued() }

    /// Drena la cola y la serializa como array JSON de eventos.
    pub fn drain_json(&mut self) -> String {
        let evs = self.probe.drain();
        let parts: Vec<String> = evs.iter().map(event_json).collect();
        format!("[{}]", parts.join(","))
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------
// Frontera WASM (wasm32-unknown-unknown, sin dependencias): el anfitrión
// (página en navegador, Node o wasmtime) instancia, mide overhead con
// su reloj, llama `sonda_run_all` y lee el resumen del buffer.
// ---------------------------------------------------------------------
#[cfg(target_arch = "wasm32")]
static mut SUMMARY: Vec<u8> = Vec::new();

/// Ejecuta matriz + escenarios y deja el resumen en el buffer.
/// Devuelve 1 si todo pasa, 0 si algo falla.
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn sonda_run_all(overhead_pct: f64, ms_without: f64, ms_with: f64) -> i32 {
    let text = full_summary(overhead_pct, ms_with, ms_without);
    let pass = text.contains("verdict=PASS");
    unsafe { SUMMARY = text.into_bytes() };
    if pass { 1 } else { 0 }
}

#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn sonda_summary_ptr() -> *const u8 {
    unsafe { (*std::ptr::addr_of!(SUMMARY)).as_ptr() }
}

#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn sonda_summary_len() -> usize {
    unsafe { (*std::ptr::addr_of!(SUMMARY)).len() }
}

/// Pasada de medida para temporizar en el anfitrión. `with_probe != 0`
/// activa la sonda sobre el primer objeto de la matriz.
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn sonda_measure_pass(with_probe: i32) -> f64 {
    measure_pass(with_probe != 0)
}

// ---------------------------------------------------------------------
// Sesión viva BEG-074: el anfitrión instancia UNA vez y desde JS elige
// objeto (0/1), activa con plazo, pausa/reanuda y lee contadores y
// eventos drenados, sin recargar ni recompilar la instancia.
// ---------------------------------------------------------------------
#[cfg(target_arch = "wasm32")]
static mut SESSION: Option<Session> = None;
#[cfg(target_arch = "wasm32")]
static mut DRAIN: Vec<u8> = Vec::new();

#[cfg(target_arch = "wasm32")]
fn with_session<R>(f: impl FnOnce(&mut Session) -> R, default: R) -> R {
    unsafe {
        match &mut *std::ptr::addr_of_mut!(SESSION) {
            Some(s) => f(s),
            None => default,
        }
    }
}

/// Crea (o reinicia) la sesión viva. Devuelve 1.
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn sonda_session_new() -> i32 {
    unsafe { *std::ptr::addr_of_mut!(SESSION) = Some(Session::new()) };
    1
}

/// Activa la sonda sobre el objeto `idx` (0 o 1) hasta `now_ms + ttl_ms`
/// (reloj del anfitrión, p. ej. `performance.now()`). Devuelve 1 si el
/// índice es válido.
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn sonda_activate(idx: i32, now_ms: f64, ttl_ms: f64) -> i32 {
    let ok = with_session(
        |s| s.activate_idx(idx.max(0) as usize, now_ms as u64, ttl_ms as u64),
        false);
    if ok { 1 } else { 0 }
}

/// Pausa la entrega en `now_ms` (la app sigue midiendo): caduca antes
/// de pausar si el plazo ya venció. Devuelve 1 si estaba activa.
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn sonda_pause(now_ms: f64) -> i32 {
    if with_session(|s| s.pause_at(now_ms as u64), false) { 1 } else { 0 }
}

/// Reanuda en `now_ms` si el plazo sigue vivo. Devuelve 1 si reanudó.
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn sonda_resume(now_ms: f64) -> i32 {
    if with_session(|s| s.resume(now_ms as u64), false) { 1 } else { 0 }
}

#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn sonda_deactivate() {
    with_session(|s| s.deactivate(), ());
}

/// Un tick de la aplicación observada en `now_ms`: mide ambos objetos.
/// Devuelve la suma de control acumulada.
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn sonda_app_tick(now_ms: f64) -> f64 {
    with_session(|s| s.app_tick(now_ms as u64), 0.0)
}

/// Estado sondeado en `now_ms`: el camino de espera lleva reloj, así
/// una pausa sin ticks caduca al llegar a su plazo (BEG-101).
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn sonda_state(now_ms: f64) -> i32 {
    with_session(|s| s.state_code_at(now_ms as u64), 0)
}

#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn sonda_emitted() -> u64 {
    with_session(|s| s.emitted(), 0)
}

#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn sonda_dropped() -> u64 {
    with_session(|s| s.dropped(), 0)
}

#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn sonda_paused_missed() -> u64 {
    with_session(|s| s.paused_missed(), 0)
}

#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn sonda_app_ticks() -> u64 {
    with_session(|s| s.app_ticks, 0)
}

#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn sonda_queued() -> u32 {
    with_session(|s| s.queued() as u32, 0)
}

/// Drena la cola a un buffer JSON leíble con `sonda_drain_ptr/len`.
/// Devuelve el número de eventos drenados.
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn sonda_drain_json() -> u32 {
    let n = with_session(|s| {
        let text = s.drain_json();
        let count = text.matches("\"seq\"").count() as u32;
        unsafe { *std::ptr::addr_of_mut!(DRAIN) = text.into_bytes() };
        count
    }, 0);
    n
}

#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn sonda_drain_ptr() -> *const u8 {
    unsafe { (*std::ptr::addr_of!(DRAIN)).as_ptr() }
}

#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn sonda_drain_len() -> usize {
    unsafe { (*std::ptr::addr_of!(DRAIN)).len() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_6561_identical() {
        assert_eq!(MATRIX_PAIRS, 6561);
        let r = run_matrix(&Engine);
        assert_eq!(r.pairs, 6561);
        assert_eq!(r.identical, 6561);
        assert_eq!(r.foreign_events, 0);
        assert_eq!(r.events_emitted, 6561);
        assert_eq!(r.events_dropped, 0);
    }

    #[test]
    fn scenarios_all_ok() {
        let s = run_scenarios(&Engine);
        assert!(s.activated_hot && s.exclusion_ok && s.paused_silent && s.paused_expired_ok);
        assert_eq!(s.paused_missed, 2);
        assert!(s.expired_silent && s.resumed_emits && !s.text_leaked);
        assert_eq!(s.queue_emitted, QUEUE_CAPACITY as u64);
        assert_eq!(s.queue_drops, 200 - QUEUE_CAPACITY as u64);
        assert!(s.sample_event.contains(CONTRACT));
        assert!(s.sample_event.contains("\"object_id\":\"obj-A\""));
    }

    #[test]
    fn session_pause_loss_visible_and_app_continues() {
        // BEG-074: sesión viva sobre la instancia abierta.
        let mut s = Session::new();
        assert!(s.activate_idx(1, 1_000, DEFAULT_TTL_TICKS)); // app-obj-B
        assert!(!s.activate_idx(9, 1_000, DEFAULT_TTL_TICKS));
        s.app_tick(1_050);
        s.app_tick(1_100);
        assert_eq!(s.emitted(), 2);
        let json = s.drain_json();
        assert!(json.contains("app-obj-B") && !json.contains("app-obj-A"));
        // Pausa: la app sigue midiendo, no se entrega nada y la
        // pérdida se cuenta en vez de ocultarse.
        assert!(s.pause());
        let ticks_before = s.app_ticks;
        s.app_tick(1_150);
        s.app_tick(1_200);
        assert_eq!(s.emitted(), 2);
        assert_eq!(s.paused_missed(), 2);
        assert!(s.app_ticks > ticks_before);
        assert_eq!(s.queued(), 0);
        // Reanudar dentro de plazo vuelve a entregar.
        assert!(s.resume(1_250));
        s.app_tick(1_300);
        assert_eq!(s.emitted(), 3);
        // Vencimiento a los 10 s: corta la entrega en la sesión abierta
        // y el estado pasa a inactivo; la app_tick sigue sumando.
        assert_eq!(s.state_code(), 1);
        s.app_tick(11_000);
        assert_eq!(s.emitted(), 3);
        assert_eq!(s.state_code(), 0);
        let ticks = s.app_ticks;
        s.app_tick(11_050);
        assert_eq!(s.app_ticks, ticks + 1);
    }

    #[test]
    fn beg101_pause_at_9s_expires_and_losses_stop() {
        // AC1/AC2 (reloj controlado): activación en 1_000 con TTL 10_000
        // => vence en 11_000. Pausa en el segundo 9 (tick 10_000) SIN
        // entregas posteriores: al llegar el plazo, la sesión caduca
        // también en pausa, las pérdidas dejan de crecer y reanudar
        // exige una activación vigente explícita.
        let e = Engine;
        let t = "abc";
        let mut p = Probe::new();
        p.activate("obj-A", 1_000, DEFAULT_TTL_TICKS);
        let _ = e.measure(Some(&mut p), "obj-A", 0, t, 16.0, 100.0, 1_001);
        assert_eq!(p.emitted, 1);
        p.pause();
        assert_eq!(p.state_code(), 2);
        let _ = e.measure(Some(&mut p), "obj-A", 0, t, 16.0, 100.0, 10_000);
        let _ = e.measure(Some(&mut p), "obj-A", 0, t, 16.0, 100.0, 10_999);
        assert_eq!(p.paused_missed, 2);
        // Sin medir: el sondeo con reloj en el plazo caduca la pausa.
        p.expire_if_needed(11_000);
        assert_eq!(p.state_code(), 0, "la pausa no sobrevive a su plazo");
        // Tras caducar, las pérdidas dejan de crecer.
        let _ = e.measure(Some(&mut p), "obj-A", 0, t, 16.0, 100.0, 11_000);
        let _ = e.measure(Some(&mut p), "obj-A", 0, t, 16.0, 100.0, 99_000);
        assert_eq!(p.paused_missed, 2);
        assert_eq!(p.emitted, 1);
        assert_eq!(p.dropped, 0);
        // Reanudar tras caducar no resucita la sesión.
        p.resume(99_001);
        assert_eq!(p.state_code(), 0);
        let _ = e.measure(Some(&mut p), "obj-A", 0, t, 16.0, 100.0, 99_002);
        assert_eq!(p.emitted, 1);
        // Una activación vigente explícita sí vuelve a entregar.
        p.activate("obj-A", 100_000, DEFAULT_TTL_TICKS);
        let _ = e.measure(Some(&mut p), "obj-A", 0, t, 16.0, 100.0, 100_001);
        assert_eq!(p.emitted, 2);
    }

    #[test]
    fn beg101_session_pause_expires_on_poll_without_ticks() {
        // AC1 en la sesión viva: pausa en el segundo 9 y NINGÚN tick de
        // app después; el sondeo con reloj (state_code_at) caduca igual.
        let mut s = Session::new();
        assert!(s.activate_idx(0, 1_000, DEFAULT_TTL_TICKS));
        s.app_tick(10_000);
        assert_eq!(s.emitted(), 1);
        assert!(s.pause());
        s.app_tick(10_999);
        assert_eq!(s.paused_missed(), 1);
        assert_eq!(s.state_code_at(11_500), 0);
        s.app_tick(12_000);
        s.app_tick(13_000);
        assert_eq!(s.paused_missed(), 1, "las pérdidas cesan tras caducar");
        assert_eq!(s.emitted(), 1);
        assert!(!s.resume(13_001), "reanudar tras caducar exige reactivar");
        assert!(s.activate_idx(0, 14_000, DEFAULT_TTL_TICKS));
        s.app_tick(14_100);
        assert_eq!(s.emitted(), 2);
    }

    #[test]
    fn beg101_10000_cycles_drained_and_saturated_square() {
        // AC3: 10.000 intentos drenados y 10.000 saturados, por separado;
        // entregadas + pérdidas declaradas = intentos.
        let e = Engine;
        let t = "abc";
        let attempts = 10_000u64;
        // Drenado: se drena tras cada intento (consumidor al día).
        let mut p = Probe::new();
        p.activate("obj-A", 0, u64::MAX / 2);
        let mut delivered = 0u64;
        for i in 1..=attempts {
            let _ = e.measure(Some(&mut p), "obj-A", 0, t, 16.0, 100.0, i);
            delivered += p.drain().len() as u64;
        }
        assert_eq!(delivered, attempts);
        assert_eq!(p.emitted, attempts);
        assert_eq!(p.dropped, 0);
        assert_eq!(p.emitted + p.dropped, attempts);
        // Saturado: sin drenar; la cola se llena en QUEUE_CAPACITY.
        let mut p = Probe::new();
        p.activate("obj-A", 0, u64::MAX / 2);
        for i in 1..=attempts {
            let _ = e.measure(Some(&mut p), "obj-A", 0, t, 16.0, 100.0, i);
        }
        assert_eq!(p.emitted, QUEUE_CAPACITY as u64);
        assert_eq!(p.dropped, attempts - QUEUE_CAPACITY as u64);
        assert_eq!(p.emitted + p.dropped, attempts);
        assert_eq!(p.drain().len() as u64, QUEUE_CAPACITY as u64);
    }

    #[test]
    fn probe_never_changes_geometry() {
        let e = Engine;
        let t = synthetic_text(80);
        let mut p = Probe::new();
        p.activate("obj-3", 0, DEFAULT_TTL_TICKS);
        assert_eq!(
            e.measure(None, "obj-3", 3, &t, 20.0, 50.0, 5),
            e.measure(Some(&mut p), "obj-3", 3, &t, 20.0, 50.0, 5));
    }
}
