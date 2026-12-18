//! BEG-130 — Observación incremental de escritorio Wayland: captura
//! **consentida** por portal/PipeWire, regiones cambiadas (deltas, no
//! frames completos) y buffers acotados. Sin permiso del portal no hay
//! frame (BEG-119): este módulo nunca pide captura global ni finge
//! cobertura que no tiene.
//!
//! Qué decide este módulo, sin red ni dependencias:
//!
//! - **Consentimiento como puerta.** Los frames solo entran con un
//!   sello vigente ([`Seal`]: sesión del portal + ventana, identidad
//!   al estilo BEG-120/AT-SPI). Sin grant, tras una revocación o tras
//!   un cambio de ventana no hay cobertura y todo frame se rechaza
//!   **y se cuenta** ([`RejectReason`]): jamás silencio ni mezcla.
//!   Reacondicionar exige un `grant` explícito nuevo.
//! - **Deltas por tiles, no frames.** La captura entra ya reducida a
//!   hashes por tile ([`FrameSample`], producidos por
//!   [`tile_hashes_rgba`] sobre el buffer del stream). El motor guarda
//!   solo la baseline de hashes (8 bytes/tile) y emite las regiones
//!   de tiles cuyo hash cambió, coalescidas. Nunca retiene píxeles:
//!   respeta la regla de metadatos de `screen.rs` (BEG-047) y la
//!   retención selectiva revocable del flight recorder (BEG-123):
//!   revocar o cambiar de ventana borra baseline y aro al instante.
//! - **Sustitución sin herencia.** Un sello distinto nunca hereda la
//!   baseline anterior: el primer frame de un sello nuevo establece
//!   baseline nueva y se declara como tal (`baseline_established`).
//! - **Medición (base BEG-125).** Latencia por frame ingestido y FPS
//!   derivados de las marcas de tiempo de los frames aceptados, con
//!   aro de timestamps acotado. Las estimaciones de bytes comparan el
//!   frame completo (w·h·4) con el delta (tiles cambiados).
//! - **Sonda real del portal ([`probe_portal`]).** Comprueba sesión
//!   Wayland, socket del bus de sesión y, si `gdbus` está disponible,
//!   que el portal responde y anuncia versión de Screencast. Ausencia
//!   ⇒ cobertura ausente declarada, nunca un doble presentado como
//!   real.
//!
//! **Límites declarados.** El transporte PipeWire (stream `spa`,
//! negociación de formatos, DMA-BUF) y el diálogo de consentimiento
//! del compositor quedan fuera de este módulo: [`FrameSample`] es la
//! costura entre ese borde y el motor de deltas; alimentarla desde un
//! stream real exige el cliente del portal y el clic de la persona.
//! Hasta que esa pasada exista, la captura real es `NOT_RUN` y la
//! cobertura honesta es la de la sonda: presente ≠ frame capturado.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Lado de tile en píxeles.
pub const TILE_PX: u32 = 64;
/// Máximo de tiles por frame (baseline acotada: 4096 × 8 B = 32 KiB).
pub const MAX_TILES: usize = 4096;
/// Máximo de regiones coalescidas por delta; al superarlo se emite la
/// caja envolvente única y se cuenta el desborde.
pub const MAX_REGIONS: usize = 256;
/// Capacidad del aro de deltas recientes retenidos.
pub const DELTA_RING_CAP: usize = 64;
/// Capacidad del aro de marcas de tiempo para FPS.
pub const TIMESTAMPS_CAP: usize = 256;
/// Bytes por píxel asumidos al estimar el frame completo (RGBA8).
pub const BYTES_PER_PIXEL: u64 = 4;

/// Identidad de la captura consentida: sesión del portal y ventana.
/// Ambos obligatorios; un sello vacío no consiente nada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seal {
    pub session_id: String,
    pub window_id: String,
}

impl Seal {
    pub fn new(session_id: &str, window_id: &str) -> Seal {
        Seal {
            session_id: session_id.trim().to_string(),
            window_id: window_id.trim().to_string(),
        }
    }

    pub fn is_valid(&self) -> bool {
        !self.session_id.is_empty() && !self.window_id.is_empty()
    }

    pub fn matches(&self, other: &Seal) -> bool {
        self.is_valid() && *self == *other
    }
}

/// Muestra de un frame ya reducido a hashes por tile (la costura con
/// el stream PipeWire: ver [`tile_hashes_rgba`]). `mono_ns` es una
/// marca monotónica del emisor; el motor no la interpreta como reloj
/// de pared.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameSample {
    pub seal: Seal,
    pub seq: u64,
    pub width_px: u32,
    pub height_px: u32,
    pub tile_hashes: Vec<u64>,
    pub mono_ns: u64,
}

impl FrameSample {
    pub fn tiles_x(&self) -> u32 {
        self.width_px.div_ceil(TILE_PX)
    }
    pub fn tiles_y(&self) -> u32 {
        self.height_px.div_ceil(TILE_PX)
    }
    pub fn expected_tiles(&self) -> usize {
        self.tiles_x() as usize * self.tiles_y() as usize
    }
}

/// Región de tiles cambiados (coordenadas en tiles, no en píxeles).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Region {
    pub fn tiles(&self) -> u64 {
        self.w as u64 * self.h as u64
    }
}

/// Informe de un frame aceptado: el delta contra la baseline vigente.
#[derive(Debug, Clone, PartialEq)]
pub struct DeltaReport {
    pub seal: Seal,
    pub seq: u64,
    /// `true` si este frame estableció la baseline (primer frame del
    /// sello): todo el frame es nuevo y no hay delta previo.
    pub baseline_established: bool,
    pub regions: Vec<Region>,
    pub tiles_total: usize,
    pub tiles_changed: usize,
    /// Estimación de bytes del frame completo (w·h·4) frente al
    /// delta (tiles cambiados × tile² × 4; en baseline, el completo).
    pub bytes_full_est: u64,
    pub bytes_delta_est: u64,
}

/// Motivos de rechazo de un frame. Todo rechazo se cuenta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectReason {
    /// Sin consentimiento vigente (nunca hubo grant, o fue revocado
    /// o la ventana cambió): sin permiso del portal no hay frame.
    NoConsent,
    /// El sello del frame no es el vigente: otra sesión/ventana no
    /// se mezcla con lo aceptado.
    WrongSeal,
    /// `seq` no creciente respecto al último aceptado del sello.
    StaleSeq,
    /// Dimensiones o nº de hashes inconsistentes, vacío o sobre el
    /// máximo de tiles.
    BadFrame,
}

impl RejectReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            RejectReason::NoConsent => "no_consent",
            RejectReason::WrongSeal => "wrong_seal",
            RejectReason::StaleSeq => "stale_seq",
            RejectReason::BadFrame => "bad_frame",
        }
    }
}

/// Estadística de latencia de ingesta (base BEG-125), en nanosegundos.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LatencyStats {
    pub count: u64,
    pub sum_ns: u64,
    pub max_ns: u64,
}

impl LatencyStats {
    pub fn record(&mut self, ns: u64) {
        self.count += 1;
        self.sum_ns = self.sum_ns.saturating_add(ns);
        self.max_ns = self.max_ns.max(ns);
    }
    pub fn mean_ns(&self) -> u64 {
        if self.count == 0 {
            0
        } else {
            self.sum_ns / self.count
        }
    }
}

/// Estado de consentimiento del vigilante.
#[derive(Debug, Clone, PartialEq)]
pub enum Consent {
    /// Nunca hubo grant: cobertura ausente.
    NeverGranted,
    /// Grant vigente para este sello: única vía de frames.
    Granted(Seal),
    /// Revocado con motivo (la persona o el portal retiraron).
    Revoked(String),
    /// La ventana/sesión cambió: lo anterior quedó sustituido; hace
    /// falta un grant explícito para el sello nuevo.
    WindowChanged { from: Seal, to: Seal },
}

impl Consent {
    pub fn coverage_absent_reason(&self) -> Option<String> {
        match self {
            Consent::NeverGranted => Some("no_consent".to_string()),
            Consent::Granted(_) => None,
            Consent::Revoked(r) => Some(format!("revoked:{r}")),
            Consent::WindowChanged { .. } => Some("window_changed".to_string()),
        }
    }
}

/// Vigilante incremental: acepta frames solo del sello consentido,
/// guarda baseline de hashes y aro acotado de deltas. Revocar o
/// cambiar de ventana limpia baseline y aro (retención revocable).
#[derive(Debug)]
pub struct WaylandWatch {
    consent: Consent,
    baseline: Option<Vec<u64>>,
    baseline_dims: (u32, u32),
    last_seq: u64,
    ring: VecDeque<DeltaReport>,
    ring_cap: usize,
    timestamps: VecDeque<u64>,
    pub frames_accepted: u64,
    pub frames_rejected_no_consent: u64,
    pub frames_rejected_wrong_seal: u64,
    pub frames_rejected_stale_seq: u64,
    pub frames_rejected_bad_frame: u64,
    /// Deltas descartados del aro por desborde (los más viejos).
    pub ring_dropped: u64,
    /// Informes borrados al revocar/cambiar (retención revocable).
    pub ring_cleared: u64,
    /// Regiones emitidas como caja envolvente por superar el máximo.
    pub region_overflows: u64,
    pub latency: LatencyStats,
}

impl Default for WaylandWatch {
    fn default() -> Self {
        Self::new()
    }
}

impl WaylandWatch {
    pub fn new() -> WaylandWatch {
        WaylandWatch {
            consent: Consent::NeverGranted,
            baseline: None,
            baseline_dims: (0, 0),
            last_seq: 0,
            ring: VecDeque::new(),
            ring_cap: DELTA_RING_CAP,
            timestamps: VecDeque::new(),
            frames_accepted: 0,
            frames_rejected_no_consent: 0,
            frames_rejected_wrong_seal: 0,
            frames_rejected_stale_seq: 0,
            frames_rejected_bad_frame: 0,
            ring_dropped: 0,
            ring_cleared: 0,
            region_overflows: 0,
            latency: LatencyStats::default(),
        }
    }

    pub fn consent(&self) -> &Consent {
        &self.consent
    }

    pub fn coverage_absent_reason(&self) -> Option<String> {
        self.consent.coverage_absent_reason()
    }

    pub fn coverage_active(&self) -> bool {
        matches!(self.consent, Consent::Granted(_))
    }

    /// Grant explícito: única vía a cobertura. Un sello inválido no
    /// consiente nada (devuelve `false` y no cambia el estado). Si
    /// había otro sello, sustituir exige pasar por
    /// [`Self::window_changed`] antes: un grant directo sobre otro
    /// sello también limpia, para no heredar nunca.
    pub fn grant(&mut self, seal: Seal) -> bool {
        if !seal.is_valid() {
            return false;
        }
        let replaces = match &self.consent {
            Consent::Granted(cur) => !cur.matches(&seal),
            _ => false,
        };
        if replaces {
            self.clear_retained();
        }
        if !matches!(&self.consent, Consent::Granted(cur) if cur.matches(&seal)) {
            self.baseline = None;
            self.last_seq = 0;
        }
        self.consent = Consent::Granted(seal);
        true
    }

    /// Revocación: cobertura perdida con motivo; baseline y aro se
    /// borran (lo retenido deja de existir, no solo de verse).
    pub fn revoke(&mut self, reason: &str) {
        self.clear_retained();
        self.consent = Consent::Revoked(reason.trim().to_string());
    }

    /// Cambio de ventana/sesión: sustituye sin mezclar. La cobertura
    /// queda ausente hasta un `grant` explícito del sello nuevo.
    pub fn window_changed(&mut self, to: Seal) {
        let from = match &self.consent {
            Consent::Granted(s) => s.clone(),
            _ => Seal::new("", ""),
        };
        self.clear_retained();
        self.consent = Consent::WindowChanged { from, to };
    }

    fn clear_retained(&mut self) {
        self.ring_cleared += self.ring.len() as u64;
        self.ring.clear();
        self.timestamps.clear();
        self.baseline = None;
        self.baseline_dims = (0, 0);
        self.last_seq = 0;
    }

    pub fn retained_deltas(&self) -> usize {
        self.ring.len()
    }

    pub fn last_delta(&self) -> Option<&DeltaReport> {
        self.ring.back()
    }

    /// FPS sobre la ventana de timestamps aceptados (aro acotado):
    /// `(n-1) / span`; 0 si hay <2 marcas o span nulo.
    pub fn fps_window(&self) -> f64 {
        let n = self.timestamps.len();
        if n < 2 {
            return 0.0;
        }
        let first = self.timestamps.front().copied().unwrap_or(0);
        let last = self.timestamps.back().copied().unwrap_or(0);
        if last <= first {
            return 0.0;
        }
        (n - 1) as f64 / ((last - first) as f64 / 1e9)
    }

    /// Ingesta un frame. Sin consentimiento vigente no hay frame.
    pub fn ingest(&mut self, frame: &FrameSample) -> Result<DeltaReport, RejectReason> {
        let seal = match &self.consent {
            Consent::Granted(s) => s.clone(),
            _ => {
                self.frames_rejected_no_consent += 1;
                return Err(RejectReason::NoConsent);
            }
        };
        if !frame.seal.matches(&seal) {
            self.frames_rejected_wrong_seal += 1;
            return Err(RejectReason::WrongSeal);
        }
        let expected = frame.expected_tiles();
        if frame.width_px == 0
            || frame.height_px == 0
            || expected == 0
            || expected > MAX_TILES
            || frame.tile_hashes.len() != expected
        {
            self.frames_rejected_bad_frame += 1;
            return Err(RejectReason::BadFrame);
        }
        if self.baseline.is_some() && frame.seq <= self.last_seq {
            self.frames_rejected_stale_seq += 1;
            return Err(RejectReason::StaleSeq);
        }
        let tiles_x = frame.tiles_x();
        let tiles_y = frame.tiles_y();
        let bytes_full = frame.width_px as u64 * frame.height_px as u64 * BYTES_PER_PIXEL;
        let (report_regions, tiles_changed, baseline_established, overflow) =
            match &self.baseline {
                None => (
                    vec![Region {
                        x: 0,
                        y: 0,
                        w: tiles_x,
                        h: tiles_y,
                    }],
                    expected,
                    true,
                    false,
                ),
                Some(base)
                    if self.baseline_dims == (frame.width_px, frame.height_px)
                        && base.len() == expected =>
                {
                    let changed: Vec<bool> = frame
                        .tile_hashes
                        .iter()
                        .zip(base.iter())
                        .map(|(a, b)| a != b)
                        .collect();
                    let n = changed.iter().filter(|c| **c).count();
                    let (regions, ov) = coalesce(&changed, tiles_x, tiles_y);
                    (regions, n, false, ov)
                }
                // Cambio de tamaño con el mismo sello: baseline nueva,
                // declarada como establecimiento (sin heredar hashes
                // de otra geometría).
                _ => (
                    vec![Region {
                        x: 0,
                        y: 0,
                        w: tiles_x,
                        h: tiles_y,
                    }],
                    expected,
                    true,
                    false,
                ),
            };
        if overflow {
            self.region_overflows += 1;
        }
        let bytes_delta = if baseline_established {
            bytes_full
        } else {
            (tiles_changed as u64) * (TILE_PX as u64) * (TILE_PX as u64) * BYTES_PER_PIXEL
        };
        self.baseline = Some(frame.tile_hashes.clone());
        self.baseline_dims = (frame.width_px, frame.height_px);
        self.last_seq = frame.seq;
        self.frames_accepted += 1;
        self.timestamps.push_back(frame.mono_ns);
        while self.timestamps.len() > TIMESTAMPS_CAP {
            self.timestamps.pop_front();
        }
        let report = DeltaReport {
            seal: seal.clone(),
            seq: frame.seq,
            baseline_established,
            regions: report_regions,
            tiles_total: expected,
            tiles_changed,
            bytes_full_est: bytes_full,
            bytes_delta_est: bytes_delta,
        };
        self.ring.push_back(report.clone());
        while self.ring.len() > self.ring_cap {
            self.ring.pop_front();
            self.ring_dropped += 1;
        }
        Ok(report)
    }

    /// Ingesta midiendo latencia real de este proceso (reloj
    /// monotónico); la estadística se acumula pase o falle la
    /// ingesta — solo cuentan los intentos medidos.
    pub fn ingest_timed(&mut self, frame: &FrameSample) -> Result<DeltaReport, RejectReason> {
        let start = Instant::now();
        let result = self.ingest(frame);
        self.latency.record(start.elapsed().as_nanos() as u64);
        result
    }
}

/// Coalesce filas de tiles cambiados: runs horizontales fusionados
/// verticalmente cuando comparten el mismo rango x en filas
/// consecutivas. Si el resultado supera [`MAX_REGIONS`], se emite la
/// caja envolvente única (segundo valor `true`).
fn coalesce(changed: &[bool], tiles_x: u32, tiles_y: u32) -> (Vec<Region>, bool) {
    let mut regions: Vec<Region> = Vec::new();
    let mut min_x = tiles_x;
    let mut min_y = tiles_y;
    let mut max_x: i64 = -1;
    let mut max_y: i64 = -1;
    for ty in 0..tiles_y {
        let mut tx = 0u32;
        while tx < tiles_x {
            let idx = (ty * tiles_x + tx) as usize;
            if changed.get(idx).copied().unwrap_or(false) {
                let start = tx;
                while tx < tiles_x
                    && changed
                        .get((ty * tiles_x + tx) as usize)
                        .copied()
                        .unwrap_or(false)
                {
                    tx += 1;
                }
                let w = tx - start;
                min_x = min_x.min(start);
                min_y = min_y.min(ty);
                max_x = max_x.max(tx as i64 - 1);
                max_y = max_y.max(ty as i64);
                let merged = regions.iter_mut().rev().find(|r| {
                    r.x == start && r.w == w && r.y + r.h == ty
                });
                match merged {
                    Some(r) => r.h += 1,
                    None => regions.push(Region {
                        x: start,
                        y: ty,
                        w,
                        h: 1,
                    }),
                }
            } else {
                tx += 1;
            }
        }
    }
    if regions.len() > MAX_REGIONS {
        let bbox = Region {
            x: min_x,
            y: min_y,
            w: (max_x as u32 + 1).saturating_sub(min_x),
            h: (max_y as u32 + 1).saturating_sub(min_y),
        };
        return (vec![bbox], true);
    }
    (regions, false)
}

/// Hash FNV-1a 64 por tile sobre un buffer RGBA8 con `stride` por
/// fila: la reducción que el borde PipeWire aplica a cada buffer del
/// stream antes de construir un [`FrameSample`]. Devuelve `None` si
/// las dimensiones o el buffer son inconsistentes o si el nº de
/// tiles supera [`MAX_TILES`] (salida siempre acotada).
pub fn tile_hashes_rgba(
    width_px: u32,
    height_px: u32,
    pixels: &[u8],
    stride: usize,
) -> Option<Vec<u64>> {
    if width_px == 0 || height_px == 0 {
        return None;
    }
    let row_bytes = width_px as usize * 4;
    if stride < row_bytes {
        return None;
    }
    let needed = stride
        .checked_mul((height_px - 1) as usize)?
        .checked_add(row_bytes)?;
    if pixels.len() < needed {
        return None;
    }
    let tiles_x = width_px.div_ceil(TILE_PX) as usize;
    let tiles_y = height_px.div_ceil(TILE_PX) as usize;
    let total = tiles_x.checked_mul(tiles_y)?;
    if total == 0 || total > MAX_TILES {
        return None;
    }
    let mut hashes = Vec::with_capacity(total);
    for ty in 0..tiles_y {
        for tx in 0..tiles_x {
            let x0 = tx * TILE_PX as usize;
            let y0 = ty * TILE_PX as usize;
            let x1 = ((tx + 1) * TILE_PX as usize).min(width_px as usize);
            let y1 = ((ty + 1) * TILE_PX as usize).min(height_px as usize);
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for y in y0..y1 {
                let row = &pixels[y * stride + x0 * 4..y * stride + x1 * 4];
                for &b in row {
                    h ^= b as u64;
                    h = h.wrapping_mul(0x0000_0100_0000_01b3);
                }
            }
            hashes.push(h);
        }
    }
    Some(hashes)
}

/// Informe de la sonda del entorno (sin pedir captura: sondear no es
/// capturar). `coverage` presente significa portal alcanzable, **no**
/// frame capturado ni consentimiento concedido.
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeReport {
    pub wayland_display: Option<String>,
    pub session_type: Option<String>,
    pub bus_socket_present: bool,
    /// `Some(true)` si el portal respondió al Ping por D-Bus.
    pub portal_ping: Option<bool>,
    /// Versión anunciada de la interfaz Screencast, si se leyó.
    pub screencast_version: Option<u64>,
    /// `"present"` o `"absent"` (con `absent_reason`).
    pub coverage: &'static str,
    pub absent_reason: Option<String>,
    /// Recordatorio honesto: sin consentimiento no hay frame.
    pub note: &'static str,
}

fn bus_socket_path() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(format!("/run/user/{}", libc_uid()))))?;
    Some(runtime.join("bus"))
}

// Sin crate libc: `id -u` vía USER no es fiable; se lee de /proc.
fn libc_uid() -> u32 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("Uid:"))
                .and_then(|l| l.split_whitespace().nth(2))
                .and_then(|v| v.parse().ok())
        })
        .unwrap_or(0)
}

/// Ejecuta `gdbus` con timeout duro (mata al hijo si no sale): la
/// sonda nunca cuelga esperando a un portal mudo.
fn gdbus_call(args: &[&str], timeout: Duration) -> Option<String> {
    let mut child = Command::new("gdbus")
        .args(["call", "--session"])
        .args(args.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    let mut success = false;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                success = status.success();
                break;
            }
            Ok(None) => {
                if start.elapsed() > timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => return None,
        }
    }
    if !success {
        return None;
    }
    let mut out = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        use std::io::Read;
        let _ = stdout.read_to_string(&mut out);
    }
    Some(out)
}

/// Sonda real y acotada del portal en esta sesión. Sin `gdbus` o sin
/// bus, la cobertura queda ausente declarada con su motivo.
pub fn probe_portal() -> ProbeReport {
    let wayland_display = std::env::var("WAYLAND_DISPLAY").ok().filter(|s| !s.is_empty());
    let session_type = std::env::var("XDG_SESSION_TYPE").ok().filter(|s| !s.is_empty());
    let bus_socket_present = bus_socket_path()
        .map(|p| p.exists())
        .unwrap_or(false);
    let mut ping: Option<bool> = None;
    let mut version: Option<u64> = None;
    if bus_socket_present {
        if let Some(out) = gdbus_call(
            &[
                "--dest",
                "org.freedesktop.portal.Desktop",
                "--object-path",
                "/org/freedesktop/portal/desktop",
                "--method",
                "org.freedesktop.DBus.Peer.Ping",
            ],
            Duration::from_secs(3),
        ) {
            ping = Some(true);
            let _ = &out;
            if let Some(got) = gdbus_call(
                &[
                    "--dest",
                    "org.freedesktop.portal.Desktop",
                    "--object-path",
                    "/org/freedesktop/portal/desktop",
                    "--method",
                    "org.freedesktop.DBus.Properties.Get",
                    // La interfaz real del portal es ScreenCast (C mayúscula).
                    "org.freedesktop.portal.ScreenCast",
                    "version",
                ],
                Duration::from_secs(3),
            ) {
                // `(<uint32 5>,)` o similar: se extrae el último entero.
                version = got
                    .split(|c: char| !c.is_ascii_digit())
                    .filter(|s| !s.is_empty())
                    .filter_map(|s| s.parse::<u64>().ok())
                    .last();
            }
        }
    }
    let (coverage, absent_reason) = if ping == Some(true) {
        ("present", None)
    } else if !bus_socket_present {
        ("absent", Some("bus_socket_absent".to_string()))
    } else if wayland_display.is_none() && session_type.as_deref() != Some("wayland") {
        ("absent", Some("not_wayland_session".to_string()))
    } else {
        ("absent", Some("portal_unresponsive".to_string()))
    };
    ProbeReport {
        wayland_display,
        session_type,
        bus_socket_present,
        portal_ping: ping,
        screencast_version: version,
        coverage,
        absent_reason,
        note: "portal presente no es captura: sin consentimiento del portal no hay frame",
    }
}

fn json_escape_into(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
}

fn opt_str_json(out: &mut String, value: &Option<String>) {
    match value {
        Some(s) => {
            out.push('"');
            json_escape_into(out, s);
            out.push('"');
        }
        None => out.push_str("null"),
    }
}

/// JSON de la sonda (una línea; lo imprime `begira wayland`).
pub fn render_probe_json(probe: &ProbeReport) -> String {
    let mut s = String::from("{");
    s.push_str("\"coverage\":");
    s.push('"');
    json_escape_into(&mut s, probe.coverage);
    s.push('"');
    s.push_str(",\"absent_reason\":");
    opt_str_json(&mut s, &probe.absent_reason);
    s.push_str(",\"wayland_display\":");
    opt_str_json(&mut s, &probe.wayland_display);
    s.push_str(",\"session_type\":");
    opt_str_json(&mut s, &probe.session_type);
    s.push_str(&format!(",\"bus_socket_present\":{}", probe.bus_socket_present));
    s.push_str(&format!(
        ",\"portal_ping\":{}",
        match probe.portal_ping {
            Some(b) => if b { "true" } else { "false" },
            None => "null",
        }
    ));
    s.push_str(&format!(
        ",\"screencast_version\":{}",
        probe
            .screencast_version
            .map(|v| v.to_string())
            .unwrap_or_else(|| "null".to_string())
    ));
    s.push_str(",\"note\":");
    s.push('"');
    json_escape_into(&mut s, probe.note);
    s.push_str("\"}");
    s
}

/// JSON-resumen del vigilante (contadores y última medida).
pub fn render_watch_json(watch: &WaylandWatch) -> String {
    let absent = watch.coverage_absent_reason();
    let mut s = String::from("{");
    s.push_str(&format!(
        "\"coverage_active\":{}",
        watch.coverage_active()
    ));
    s.push_str(",\"absent_reason\":");
    opt_str_json(&mut s, &absent);
    s.push_str(&format!(
        ",\"frames_accepted\":{},\"rejected_no_consent\":{},\"rejected_wrong_seal\":{},\"rejected_stale_seq\":{},\"rejected_bad_frame\":{},\"ring_dropped\":{},\"ring_cleared\":{},\"region_overflows\":{},\"retained_deltas\":{}",
        watch.frames_accepted,
        watch.frames_rejected_no_consent,
        watch.frames_rejected_wrong_seal,
        watch.frames_rejected_stale_seq,
        watch.frames_rejected_bad_frame,
        watch.ring_dropped,
        watch.ring_cleared,
        watch.region_overflows,
        watch.retained_deltas()
    ));
    s.push_str(&format!(
        ",\"latency_count\":{},\"latency_mean_ns\":{},\"latency_max_ns\":{},\"fps_window\":{:.3}}}",
        watch.latency.count,
        watch.latency.mean_ns(),
        watch.latency.max_ns,
        watch.fps_window()
    ));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seal() -> Seal {
        Seal::new("sess-1", "win-1")
    }

    fn frame(seal: Seal, seq: u64, hashes: Vec<u64>, mono_ns: u64) -> FrameSample {
        // 128x128 px = rejilla 2x2 tiles; los hashes los pone cada test.
        FrameSample {
            seal,
            seq,
            width_px: 128,
            height_px: 128,
            tile_hashes: hashes,
            mono_ns,
        }
    }

    #[test]
    fn sin_consentimiento_no_hay_frame() {
        let mut w = WaylandWatch::new();
        let f = frame(seal(), 1, vec![1, 2, 3, 4], 0);
        assert_eq!(w.ingest(&f), Err(RejectReason::NoConsent));
        assert_eq!(w.frames_rejected_no_consent, 1);
        assert_eq!(w.frames_accepted, 0);
        assert_eq!(w.coverage_absent_reason().as_deref(), Some("no_consent"));
        // Sello inválido tampoco consiente.
        assert!(!w.grant(Seal::new("", "win-1")));
        assert!(!w.coverage_active());
    }

    #[test]
    fn primer_frame_establece_base_y_segundo_identico_no_cambia() {
        let mut w = WaylandWatch::new();
        assert!(w.grant(seal()));
        let r1 = w
            .ingest(&frame(seal(), 1, vec![1, 2, 3, 4], 0))
            .expect("base");
        assert!(r1.baseline_established);
        assert_eq!(r1.tiles_changed, 4);
        assert_eq!(r1.regions, vec![Region { x: 0, y: 0, w: 2, h: 2 }]);
        assert_eq!(r1.bytes_delta_est, r1.bytes_full_est);
        let r2 = w
            .ingest(&frame(seal(), 2, vec![1, 2, 3, 4], 10_000_000))
            .expect("identico");
        assert!(!r2.baseline_established);
        assert_eq!(r2.tiles_changed, 0);
        assert!(r2.regions.is_empty());
        assert_eq!(r2.bytes_delta_est, 0);
        assert!(r2.bytes_full_est > 0);
    }

    #[test]
    fn tiles_cambiados_coalescen_en_regiones() {
        let mut w = WaylandWatch::new();
        assert!(w.grant(seal()));
        w.ingest(&frame(seal(), 1, vec![1, 2, 3, 4], 0)).unwrap();
        // Cambian (x=1,y=0) y (x=1,y=1): una región vertical 1x2.
        let r = w
            .ingest(&frame(seal(), 2, vec![1, 9, 3, 9], 10_000_000))
            .unwrap();
        assert_eq!(r.tiles_changed, 2);
        assert_eq!(r.regions, vec![Region { x: 1, y: 0, w: 1, h: 2 }]);
        assert_eq!(
            r.bytes_delta_est,
            2 * TILE_PX as u64 * TILE_PX as u64 * BYTES_PER_PIXEL
        );
        // Cambian dos esquinas no adyacentes: dos regiones.
        let r3 = w
            .ingest(&frame(seal(), 3, vec![7, 9, 3, 8], 20_000_000))
            .unwrap();
        assert_eq!(r3.regions.len(), 2);
    }

    #[test]
    fn otra_ventana_no_se_mezcla_con_la_baseline() {
        let mut w = WaylandWatch::new();
        assert!(w.grant(seal()));
        w.ingest(&frame(seal(), 1, vec![1, 2, 3, 4], 0)).unwrap();
        let other = Seal::new("sess-1", "win-2");
        assert_eq!(
            w.ingest(&frame(other, 2, vec![9, 9, 9, 9], 1)),
            Err(RejectReason::WrongSeal)
        );
        assert_eq!(w.frames_rejected_wrong_seal, 1);
        // La baseline sigue siendo la del sello bueno: un frame
        // idéntico a ella da cero cambios (nada se mezcló).
        let r = w
            .ingest(&frame(seal(), 2, vec![1, 2, 3, 4], 2))
            .unwrap();
        assert_eq!(r.tiles_changed, 0);
    }

    #[test]
    fn revocacion_borra_y_exige_grant_nuevo() {
        let mut w = WaylandWatch::new();
        assert!(w.grant(seal()));
        w.ingest(&frame(seal(), 1, vec![1, 2, 3, 4], 0)).unwrap();
        w.ingest(&frame(seal(), 2, vec![1, 2, 3, 4], 1)).unwrap();
        assert_eq!(w.retained_deltas(), 2);
        w.revoke("user_withdrew");
        assert_eq!(w.retained_deltas(), 0);
        assert_eq!(w.ring_cleared, 2);
        assert_eq!(
            w.coverage_absent_reason().as_deref(),
            Some("revoked:user_withdrew")
        );
        assert_eq!(
            w.ingest(&frame(seal(), 3, vec![1, 2, 3, 4], 2)),
            Err(RejectReason::NoConsent)
        );
        // Re-grant: el primer frame vuelve a establecer baseline.
        assert!(w.grant(seal()));
        let r = w
            .ingest(&frame(seal(), 1, vec![1, 2, 3, 4], 3))
            .unwrap();
        assert!(r.baseline_established);
    }

    #[test]
    fn cambio_de_ventana_sustituye_sin_heredar() {
        let mut w = WaylandWatch::new();
        assert!(w.grant(seal()));
        w.ingest(&frame(seal(), 1, vec![1, 2, 3, 4], 0)).unwrap();
        let nuevo = Seal::new("sess-2", "win-9");
        w.window_changed(nuevo.clone());
        assert_eq!(
            w.coverage_absent_reason().as_deref(),
            Some("window_changed")
        );
        assert_eq!(w.retained_deltas(), 0);
        // Sin grant del sello nuevo, ni el nuevo entra.
        assert_eq!(
            w.ingest(&frame(nuevo.clone(), 1, vec![5, 5, 5, 5], 1)),
            Err(RejectReason::NoConsent)
        );
        assert!(w.grant(nuevo.clone()));
        // Mismo contenido que la ventana vieja: aun así es baseline
        // nueva (sustitución, no herencia).
        let r = w.ingest(&frame(nuevo, 1, vec![1, 2, 3, 4], 2)).unwrap();
        assert!(r.baseline_established);
        assert_eq!(r.tiles_changed, 4);
    }

    #[test]
    fn seq_no_creciente_y_frame_inconsistente_se_rechazan() {
        let mut w = WaylandWatch::new();
        assert!(w.grant(seal()));
        w.ingest(&frame(seal(), 5, vec![1, 2, 3, 4], 0)).unwrap();
        assert_eq!(
            w.ingest(&frame(seal(), 5, vec![1, 2, 3, 4], 1)),
            Err(RejectReason::StaleSeq)
        );
        assert_eq!(w.frames_rejected_stale_seq, 1);
        assert_eq!(
            w.ingest(&frame(seal(), 6, vec![1, 2], 2)),
            Err(RejectReason::BadFrame)
        );
        assert_eq!(w.frames_rejected_bad_frame, 1);
        // Los rechazos no mueven la baseline.
        let r = w
            .ingest(&frame(seal(), 6, vec![1, 2, 3, 4], 3))
            .unwrap();
        assert_eq!(r.tiles_changed, 0);
    }

    #[test]
    fn aro_acotado_descarta_los_viejos_y_los_cuenta() {
        let mut w = WaylandWatch::new();
        w.ring_cap = 3;
        assert!(w.grant(seal()));
        for seq in 1..=6u64 {
            w.ingest(&frame(seal(), seq, vec![1, 2, 3, 4], seq * 10))
                .unwrap();
        }
        assert_eq!(w.retained_deltas(), 3);
        assert_eq!(w.ring_dropped, 3);
        assert_eq!(w.last_delta().map(|d| d.seq), Some(6));
    }

    #[test]
    fn fps_desde_marcas_y_latencia_acumulada() {
        let mut w = WaylandWatch::new();
        assert!(w.grant(seal()));
        // 11 frames a 100 fps (10 ms entre marcas).
        for i in 0..11u64 {
            w.ingest_timed(&frame(seal(), i + 1, vec![1, 2, 3, 4], i * 10_000_000))
                .unwrap();
        }
        let fps = w.fps_window();
        assert!((fps - 100.0).abs() < 0.01, "fps={fps}");
        assert_eq!(w.latency.count, 11);
        assert!(w.latency.max_ns >= w.latency.mean_ns());
        assert!(render_watch_json(&w).contains("\"fps_window\":100.000"));
    }

    #[test]
    fn hash_por_tile_detecta_el_cambio_y_acota() {
        // Buffer sintético RGBA 128x128 (fixture a propósito: esto NO
        // es una captura; prueba la reducción buffer→hashes).
        let (wpx, hpx) = (128usize, 128usize);
        let stride = wpx * 4;
        let mut px = vec![10u8; stride * hpx];
        let a = tile_hashes_rgba(128, 128, &px, stride).expect("hashes");
        assert_eq!(a.len(), 4);
        // Pinto el tile (1,0): solo su hash cambia.
        for y in 0..64usize {
            for x in 64..128usize {
                px[y * stride + x * 4] = 99;
            }
        }
        let b = tile_hashes_rgba(128, 128, &px, stride).expect("hashes");
        assert_eq!(a[0], b[0]);
        assert_ne!(a[1], b[1]);
        assert_eq!(a[2], b[2]);
        // Inconsistencias y exceso: None, nunca salida sin acotar.
        assert_eq!(tile_hashes_rgba(0, 128, &px, stride), None);
        assert_eq!(tile_hashes_rgba(128, 128, &px[..10], stride), None);
        assert_eq!(tile_hashes_rgba(128, 128, &px, stride - 4), None);
    }

    #[test]
    fn sonda_declara_cobertura_sin_fingir_captura() {
        // Depende del entorno: lo invariante es la coherencia del
        // informe (presente ⇒ ping; ausente ⇒ motivo), jamás que el
        // portal exista en la máquina de CI.
        let p = probe_portal();
        match p.coverage {
            "present" => assert_eq!(p.portal_ping, Some(true)),
            "absent" => {
                assert!(p.absent_reason.as_ref().is_some_and(|r| !r.is_empty()));
                assert_ne!(p.portal_ping, Some(true));
            }
            other => panic!("coverage inesperada: {other}"),
        }
        let json = render_probe_json(&p);
        assert!(json.contains("\"coverage\":\""));
        assert!(json.contains("sin consentimiento del portal no hay frame"));
    }

    #[test]
    fn medicion_real_del_motor_con_frames_sinteticos() {
        // Entrada sintética declarada (hashes inventados), temporización
        // real de ESTE proceso: 120 frames 1920x1080 con 3 tiles
        // cambiantes. Los números se imprimen para la verificación;
        // aquí solo se fijan la corrección y el conteo.
        let s = seal();
        let mut w = WaylandWatch::new();
        assert!(w.grant(s.clone()));
        let tiles = 30 * 17usize;
        let base: Vec<u64> = (0..tiles as u64).collect();
        let start = Instant::now();
        for seq in 1..=120u64 {
            let mut hashes = base.clone();
            if seq > 1 {
                hashes[0] = seq;
                hashes[100] = seq * 7;
                hashes[509] = seq * 13;
            }
            let f = FrameSample {
                seal: s.clone(),
                seq,
                width_px: 1920,
                height_px: 1080,
                tile_hashes: hashes,
                mono_ns: seq * 16_666_667,
            };
            let r = w.ingest_timed(&f).expect("aceptado");
            if seq == 1 {
                assert!(r.baseline_established);
            } else {
                assert_eq!(r.tiles_changed, 3);
            }
        }
        let elapsed = start.elapsed();
        eprintln!(
            "BEG130-MEDICION frames=120 tiles={} fps_ventana={:.2} latencia_media_ns={} latencia_max_ns={} total_ms={:.3} bytes_full={} bytes_delta={}",
            tiles,
            w.fps_window(),
            w.latency.mean_ns(),
            w.latency.max_ns,
            elapsed.as_secs_f64() * 1e3,
            w.last_delta().map(|d| d.bytes_full_est).unwrap_or(0),
            w.last_delta().map(|d| d.bytes_delta_est).unwrap_or(0),
        );
        assert_eq!(w.frames_accepted, 120);
        assert_eq!(w.latency.count, 120);
        assert!((w.fps_window() - 60.0).abs() < 1.0);
    }
}
