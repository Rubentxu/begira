//! Servidor de sesión (`begira serve`, interno): posee el comando hijo
//! y el socket Unix de solo lectura que permite vigilar su espera.
//!
//! Garantías:
//! - El hijo recibe stdin nulo (nadie puede enviarle teclas por aquí),
//!   stdout/stderr heredados (la salida no se guarda ni se publica).
//! - Ninguna respuesta incluye argv, stdin ni entorno del hijo.
//! - La ventana de evidencia (BEG-005) solo guarda metadatos de las
//!   transiciones de estado, en memoria y nunca en disco.
//! - Desconectar un cliente no afecta al hijo: cada conexión es un hilo.
//! - Al terminar el hijo, el resultado se conserva durante
//!   `retain` para consultas tardías, salvo revocación previa.
//! - Revocar (`DELETE /revoke`) des-enlaza el socket (la referencia
//!   caduca) sin matar al hijo: si había esperas en curso se les
//!   sigue respondiendo; si no, el comando continúa desacoplado.
//!
//! Con `--pty` (BEG-002) el comando nace en una PTY elegida por
//! Begira (`pty.rs`), su salida se duplica a stdout, a un replay
//! interno acotado y al modelo de pantalla (`screen.rs`), y se
//! exponen `GET /screen` (instantánea o diff `?since=N`) y
//! `POST /resize?cols=&rows=` (control del propietario). Sin
//! `--pty`, `/screen` responde 409 y nada cambia respecto a BEG-001.
//!
//! La misma salida alimenta el aviso de fin de comando (BEG-003,
//! `notice.rs`): marcas OSC 133 observadas pasivamente o indicios
//! (patrón, silencio, prompt) quedan en un registro retenido que se
//! entrega desde un cursor por `GET /events?since=N&timeout_ms=T`.
//! Sin `--pty`, `/events` responde 409 igual que `/screen`; la
//! salida del proceso sigue siendo ámbito de `/wait` (BEG-001).
//!
//! La guía local de un paso cada vez (BEG-004, `guide.rs`) también
//! vive aquí, en el supervisor: su estado no depende de ningún
//! cliente ni agente. `POST /guide/start` crea la máquina y
//! `GET /guide` la evalúa contra la pantalla (BEG-002) y los avisos
//! (BEG-003); pista/pausa/reanudar/abandono son acciones locales que
//! nunca escriben en la PTY ni repiten órdenes dadas. Sin `--pty`,
//! las rutas `/guide*` responden 409 como `/screen` y `/events`.

use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::correlation::{
    parse_capabilities_query, parse_fact_query, render_declaration_json, Correlator,
    IngestOutcome, OperationId,
};
use crate::evidence::{
    render_marks_json, Actor, EvidenceWindow, InstanceId, Source, SystemClock, WindowConfig,
};
use crate::guide::{percent_decode, Guide};
use crate::notice::{EventKind, NoticeConfig, NoticeEvent, NoticeStore};
use crate::protocol::{
    parse_cols_rows, parse_id_param, parse_request_head, parse_since, parse_timeout_ms,
    query_value, render_http_response, render_state_json, Outcome, Request, Route, SessionState,
    REVOKED_JSON,
};
use crate::pty::PtyHandle;
use crate::screen::{render_diff_json, render_snapshot_json, Screen};

struct Shared {
    outcome: Option<Outcome>,
    finished_at: Option<Instant>,
    revoked: bool,
}

/// Error de `POST /resize`: sesión sin PTY o fallo del ioctl.
enum ResizeError {
    NotPty,
    Io,
}

/// Error de las rutas `/guide*` (BEG-004).
enum GuideError {
    NotPty,
    NotStarted,
    AlreadyActive,
    Finished,
    BadRequest(&'static str),
}

/// Bytes de replay interno retenidos (salida de la PTY, acotado).
const REPLAY_CAP: usize = 256 * 1024;

struct Inner {
    state: Mutex<Shared>,
    cond: Condvar,
    /// Ventana de evidencia en memoria (BEG-005), alimentada solo con
    /// transiciones de estado del supervisor. Nunca toca disco.
    evidence: Mutex<EvidenceWindow<SystemClock>>,
    screen: Option<Arc<Mutex<Screen>>>,
    pty: Mutex<Option<Arc<PtyHandle>>>,
    /// Avisos de fin de comando (BEG-003); solo con PTY, como la
    /// pantalla. Retenido en memoria, nunca en disco.
    notice: Option<Arc<NoticeStore>>,
    /// Guía local de un paso cada vez (BEG-004). Vive en el supervisor:
    /// ningún cliente ni agente la posee, así que sobrevive a que el
    /// proveedor de IA (o el cliente que la mira) desaparezca.
    guide: Mutex<Option<Guide>>,
    /// Correlador de hechos de dominio (BEG-015): consume hechos de
    /// un productor externo por el mismo socket. En memoria, como
    /// el resto; ningún estado se deriva del reloj.
    correlation: Mutex<Correlator>,
}

impl Inner {
    fn snapshot(&self) -> SessionState {
        let s = self.state.lock().unwrap();
        match s.outcome {
            Some(o) => SessionState::Finished(o),
            None => SessionState::Running,
        }
    }

    /// Espera a que el hijo termine o venza `timeout`. Devuelve el estado.
    /// La revocación no interrumpe esperas ya en curso.
    fn wait(&self, timeout: Option<Duration>) -> SessionState {
        let mut s = self.state.lock().unwrap();
        let deadline = timeout.map(|d| Instant::now() + d);
        loop {
            if let Some(o) = s.outcome {
                return SessionState::Finished(o);
            }
            match deadline {
                None => {
                    s = self.cond.wait(s).unwrap();
                }
                Some(dl) => {
                    let now = Instant::now();
                    if now >= dl {
                        return SessionState::Running;
                    }
                    let (guard, _) = self.cond.wait_timeout(s, dl - now).unwrap();
                    s = guard;
                }
            }
        }
    }

    fn finish(&self, outcome: Outcome) {
        let mut s = self.state.lock().unwrap();
        s.outcome = Some(outcome);
        s.finished_at = Some(Instant::now());
        drop(s);
        let detail = match outcome {
            Outcome::Success => "outcome=success code=0".to_string(),
            Outcome::ExitCode(code) => format!("outcome=exit_code code={code}"),
            Outcome::Signal(signal) => format!("outcome=signal signal={signal}"),
        };
        self.record_supervisor("session_finished", &detail);
        if let Some(notice) = &self.notice {
            notice.mark_closed();
        }
        self.cond.notify_all();
    }

    fn revoke(&self) {
        let mut s = self.state.lock().unwrap();
        s.revoked = true;
        drop(s);
        self.record_supervisor("session_revoked", "state=revoked");
        if let Some(notice) = &self.notice {
            notice.mark_closed();
        }
        self.cond.notify_all();
    }

    /// Registra una transición de estado como metadato depurado. Los
    /// textos son vocabulario cerrado construido desde enums (sin
    /// argv, stdin ni entorno); un rechazo aquí sería un error de
    /// programación, no de la sesión, y no debe tumbar al hijo.
    fn record_supervisor(&self, kind: &str, detail: &str) {
        let mut evidence = self.evidence.lock().unwrap();
        let _ = evidence.record(Source::Supervisor, Actor::Supervisor, kind, detail);
    }

    /// Alimenta la salida de la PTY al detector de fin de comando
    /// (BEG-003) y anota cada fin en la ventana de evidencia como
    /// hecho de sesión (aditivo: no cambia la semántica de BEG-005).
    fn notice_feed(&self, bytes: &[u8]) {
        if let Some(notice) = &self.notice {
            let emitted = notice.feed(bytes);
            for ev in &emitted {
                self.record_notice_event(ev);
            }
        }
    }

    /// Tick de silencio (BEG-003) con el reloj del sistema.
    fn notice_tick(&self) {
        if let Some(notice) = &self.notice {
            let emitted = notice.tick();
            for ev in &emitted {
                self.record_notice_event(ev);
            }
        }
    }

    fn record_notice_event(&self, ev: &NoticeEvent) {
        if ev.kind != EventKind::CommandFinished {
            return;
        }
        let code = ev
            .code
            .map(|c| c.to_string())
            .unwrap_or_else(|| "unknown".to_string());
        let detail = format!(
            "origin={} certainty={} code={}",
            ev.origin.as_str(),
            ev.certainty.as_str(),
            code
        );
        let mut evidence = self.evidence.lock().unwrap();
        let _ = evidence.record(Source::Session, Actor::System, "command_finished", &detail);
    }

    fn freeze_mark(&self) -> crate::evidence::Mark {
        self.evidence.lock().unwrap().mark()
    }

    fn discard_mark(&self, id: u64) -> bool {
        self.evidence.lock().unwrap().discard_mark(id)
    }

    /// Detalle congelado de una marca (BEG-020): el mismo JSON que
    /// devolvió el `POST /mark` que la creó, sin congelar nada nuevo.
    fn mark_json(&self, id: u64) -> Option<String> {
        self.evidence.lock().unwrap().get_mark(id).map(|m| m.to_json())
    }

    fn marks_json(&self) -> String {
        let evidence = self.evidence.lock().unwrap();
        render_marks_json(&evidence.marks())
    }

    fn evidence_status_json(&self) -> String {
        self.evidence.lock().unwrap().status().to_json()
    }

    /// Anota un hecho de dominio en la ventana de evidencia
    /// (BEG-015 sobre BEG-005): fuente `Domain`, actor `Unknown`
    /// (el productor es externo; nunca se inventa un actor). El
    /// detalle solo lleva identificadores ya validados: los crudos
    /// inválidos los conserva el correlador, no la ventana.
    fn record_domain(&self, kind: &str, detail: &str) {
        let mut evidence = self.evidence.lock().unwrap();
        let _ = evidence.record(Source::Domain, Actor::Unknown, kind, detail);
    }

    /// `POST /domain/capabilities` (BEG-015).
    fn declare_domain_capabilities(&self, target: &str) -> (u16, &'static str, String) {
        match parse_capabilities_query(target) {
            Err(()) => (400, "Bad Request", "{\"error\":\"bad_request\"}".to_string()),
            Ok((instance, caps)) => {
                self.correlation.lock().unwrap().declare(instance.clone(), caps);
                self.record_domain(
                    "domain_capabilities",
                    &format!(
                        "instance={} acceptance={} confirmation={} rejection={}",
                        instance, caps.acceptance, caps.confirmation, caps.rejection
                    ),
                );
                (200, "OK", render_declaration_json(&instance, caps))
            }
        }
    }

    /// `POST /domain/facts` (BEG-015). Una `kind` desconocida es
    /// 400 (petición mal formada, sin registro); identificadores
    /// ausentes o inválidos se conservan sin atribuir (200 con
    /// `attributed:false`), jamás asignados a otra operación.
    fn ingest_domain_fact(&self, target: &str) -> (u16, &'static str, String) {
        let reception = match parse_fact_query(target) {
            Ok(r) => r,
            Err(()) => return (400, "Bad Request", "{\"error\":\"bad_request\"}".to_string()),
        };
        let outcome = {
            let mut correlation = self.correlation.lock().unwrap();
            correlation.ingest(reception)
        };
        match &outcome {
            IngestOutcome::Attributed(view) => {
                let kind = view
                    .facts
                    .last()
                    .map(|f| f.kind.as_str())
                    .unwrap_or("unknown");
                self.record_domain(
                    &format!("domain_{kind}"),
                    &format!(
                        "instance={} operation={} state={}",
                        view.instance,
                        view.operation,
                        view.state.as_str()
                    ),
                );
            }
            IngestOutcome::Unattributed(fact) => {
                // Solo el lado válido entra en el detalle de la
                // ventana; el crudo inválido queda en el correlador.
                let instance = fact
                    .instance_raw
                    .as_deref()
                    .and_then(|s| InstanceId::new(s).ok())
                    .map(|i| i.to_string())
                    .unwrap_or_else(|| "-".to_string());
                let operation = fact
                    .operation_raw
                    .as_deref()
                    .and_then(|s| OperationId::new(s).ok())
                    .map(|o| o.to_string())
                    .unwrap_or_else(|| "-".to_string());
                self.record_domain(
                    "domain_unattributed",
                    &format!(
                        "kind={} reason={} instance={} operation={}",
                        fact.kind.as_str(),
                        fact.reason.as_str(),
                        instance,
                        operation
                    ),
                );
            }
        }
        (200, "OK", outcome.to_json())
    }

    /// `GET /domain/operations` (BEG-015): instantánea completa o,
    /// con `instance` y `operation`, una sola operación (404 si la
    /// clave no existe; 400 si viene solo uno de los dos).
    fn domain_operations(&self, target: &str) -> (u16, &'static str, String) {
        let bad = (400, "Bad Request", "{\"error\":\"bad_request\"}".to_string());
        match (query_value(target, "instance"), query_value(target, "operation")) {
            (None, None) => (200, "OK", self.correlation.lock().unwrap().render_snapshot_json()),
            (Some(i), Some(o)) => {
                let (instance, operation) = match (InstanceId::new(i), OperationId::new(o)) {
                    (Ok(i), Ok(o)) => (i, o),
                    _ => return bad,
                };
                match self
                    .correlation
                    .lock()
                    .unwrap()
                    .operation(&instance, &operation)
                {
                    Some(view) => (200, "OK", view.to_json()),
                    None => (
                        404,
                        "Not Found",
                        "{\"error\":\"operation_not_found\"}".to_string(),
                    ),
                }
            }
            _ => bad,
        }
    }

    fn is_revoked(&self) -> bool {
        self.state.lock().unwrap().revoked
    }

    fn finished_at(&self) -> Option<Instant> {
        self.state.lock().unwrap().finished_at
    }

    /// Redimensiona modelo y PTY (SIGWINCH al hijo). Devuelve la
    /// generación resultante del modelo.
    fn resize_pty(&self, cols: u16, rows: u16) -> Result<u64, ResizeError> {
        let screen = self.screen.clone().ok_or(ResizeError::NotPty)?;
        let gen = screen.lock().unwrap().resize(cols as usize, rows as usize);
        let handle = self
            .pty
            .lock()
            .unwrap()
            .clone()
            .ok_or(ResizeError::NotPty)?;
        handle.resize(cols, rows).map_err(|_| ResizeError::Io)?;
        Ok(gen)
    }

    /// Líneas actuales de la pantalla (BEG-002) para evaluar la guía.
    /// Vacío sin PTY; las rutas de guía ya rechazan ese caso antes.
    fn guide_lines(&self) -> Vec<String> {
        match &self.screen {
            Some(screen) => screen.lock().unwrap().snapshot().lines,
            None => Vec::new(),
        }
    }

    /// Avisos nuevos desde el cursor de la guía (BEG-003). El cursor
    /// es propio y nunca supera la cabeza; si aun así el registro
    /// respondiera `cursor_ahead`, se reinicia a la cabeza declarada
    /// sin eventos (nunca se inventa un fin).
    fn guide_events(&self, cursor: u64) -> (Vec<NoticeEvent>, u64) {
        match &self.notice {
            Some(store) => match store.snapshot_since(cursor) {
                Ok(batch) => (batch.events, batch.next_cursor),
                Err(head) => (Vec::new(), head),
            },
            None => (Vec::new(), cursor),
        }
    }

    /// Crea la guía en el supervisor y devuelve su primera vista
    /// (ya evaluada contra pantalla y avisos). Una guía viva no se
    /// reinicia por accidente: solo se sustituye en estado terminal.
    fn guide_start(
        &self,
        journey: &str,
        expected_dir: Option<String>,
    ) -> Result<String, GuideError> {
        if self.screen.is_none() {
            return Err(GuideError::NotPty);
        }
        let machine =
            Guide::new(journey, expected_dir).map_err(|e| GuideError::BadRequest(e.as_str()))?;
        {
            let mut slot = self.guide.lock().unwrap();
            if let Some(existing) = slot.as_ref() {
                if !existing.restartable() {
                    return Err(GuideError::AlreadyActive);
                }
            }
            *slot = Some(machine);
        }
        self.record_supervisor("guide_started", "journey=locate-project");
        self.guide_get()
    }

    /// Evalúa la guía contra pantalla y avisos y devuelve la vista.
    /// Evaluar es lo único que puede hacer avanzar un paso; nunca
    /// escribe en la terminal.
    fn guide_get(&self) -> Result<String, GuideError> {
        if self.screen.is_none() {
            return Err(GuideError::NotPty);
        }
        let mut slot = self.guide.lock().unwrap();
        let Some(guide) = slot.as_mut() else {
            return Err(GuideError::NotStarted);
        };
        let (events, next_cursor) = self.guide_events(guide.cursor());
        let lines = self.guide_lines();
        Ok(guide.evaluate(&lines, &events, next_cursor).to_json())
    }

    /// Pista del paso actual: no evalúa, no avanza, no repite órdenes.
    fn guide_hint(&self) -> Result<String, GuideError> {
        if self.screen.is_none() {
            return Err(GuideError::NotPty);
        }
        let mut slot = self.guide.lock().unwrap();
        let Some(guide) = slot.as_mut() else {
            return Err(GuideError::NotStarted);
        };
        match guide.hint() {
            Some(view) => Ok(view.to_json()),
            None => Err(GuideError::Finished),
        }
    }

    fn guide_pause(&self) -> Result<String, GuideError> {
        if self.screen.is_none() {
            return Err(GuideError::NotPty);
        }
        let mut slot = self.guide.lock().unwrap();
        let Some(guide) = slot.as_mut() else {
            return Err(GuideError::NotStarted);
        };
        if guide.pause() {
            let body = guide.view_now("paused", "paused").to_json();
            drop(slot);
            self.record_supervisor("guide_paused", "state=paused");
            Ok(body)
        } else {
            Err(GuideError::Finished)
        }
    }

    fn guide_resume(&self) -> Result<String, GuideError> {
        if self.screen.is_none() {
            return Err(GuideError::NotPty);
        }
        {
            let mut slot = self.guide.lock().unwrap();
            let Some(guide) = slot.as_mut() else {
                return Err(GuideError::NotStarted);
            };
            if !guide.resume() {
                return Err(GuideError::Finished);
            }
        }
        self.record_supervisor("guide_resumed", "state=active");
        self.guide_get()
    }

    fn guide_abandon(&self) -> Result<String, GuideError> {
        if self.screen.is_none() {
            return Err(GuideError::NotPty);
        }
        let mut slot = self.guide.lock().unwrap();
        let Some(guide) = slot.as_mut() else {
            return Err(GuideError::NotStarted);
        };
        if guide.abandon() {
            let body = guide.view_now("abandoned", "abandoned").to_json();
            drop(slot);
            self.record_supervisor("guide_abandoned", "state=abandoned");
            Ok(body)
        } else {
            Err(GuideError::Finished)
        }
    }
}

/// Decrementa el contador de manejadores activos al salir de ámbito.
struct ActiveGuard(Arc<AtomicUsize>);
impl Drop for ActiveGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Ejecuta el servidor hasta revocar o hasta que expire la retención.
/// Devuelve el código de salida espejo del hijo (ver
/// [`Outcome::process_exit_code`]); si se revoca con el hijo aún en
/// curso y sin esperas activas, sale con 0 y el hijo continúa desacoplado.
pub fn run(
    socket: &Path,
    retain: Duration,
    pty_size: Option<(u16, u16)>,
    notice_config: NoticeConfig,
    cmd: &[String],
) -> std::io::Result<i32> {
    if cmd.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "falta el comando a ejecutar (usa -- <comando> [argumentos...])",
        ));
    }
    if socket.exists() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("el socket ya existe: {}", socket.display()),
        ));
    }
    let listener = UnixListener::bind(socket)?;
    // Permiso de lectura solo para el propietario: descubrimiento local.
    let _ = std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600));
    listener.set_nonblocking(true)?;

    let screen_arc: Option<Arc<Mutex<Screen>>> = pty_size
        .map(|(cols, rows)| Arc::new(Mutex::new(Screen::new(cols as usize, rows as usize))));
    let notice_arc: Option<Arc<NoticeStore>> =
        pty_size.map(|_| Arc::new(NoticeStore::new(notice_config)));
    let inner = Arc::new(Inner {
        state: Mutex::new(Shared {
            outcome: None,
            finished_at: None,
            revoked: false,
        }),
        cond: Condvar::new(),
        evidence: Mutex::new(EvidenceWindow::new(
            WindowConfig::default(),
            InstanceId::generate(),
            SystemClock,
        )),
        screen: screen_arc.clone(),
        pty: Mutex::new(None),
        notice: notice_arc.clone(),
        guide: Mutex::new(None),
        correlation: Mutex::new(Correlator::new()),
    });

    // Antes de lanzar al hijo: `session_started` es siempre el primer
    // hecho (seq 1), incluso si el comando termina al instante.
    inner.record_supervisor("session_started", "state=running");

    if let Some((cols, rows)) = pty_size {
        let screen_sink = screen_arc.clone().expect("screen creado arriba");
        let sink_inner = Arc::clone(&inner);
        let replay: Arc<Mutex<std::collections::VecDeque<u8>>> =
            Arc::new(Mutex::new(std::collections::VecDeque::new()));
        let handle = crate::pty::spawn(cmd, cols, rows, move |bytes| {
            {
                let mut out = std::io::stdout().lock();
                let _ = out.write_all(bytes);
                let _ = out.flush();
            }
            {
                let mut ring = replay.lock().unwrap();
                ring.extend(bytes.iter().copied());
                while ring.len() > REPLAY_CAP {
                    ring.pop_front();
                }
            }
            screen_sink.lock().unwrap().feed_bytes(bytes);
            sink_inner.notice_feed(bytes);
        })?;
        // Tick periódico del silencio (BEG-003): sin salida no hay
        // trozos que alimenten al detector, así que un hilo liviano
        // comprueba si el silencio ya es indicio. Muere con el proceso.
        let tick_inner = Arc::clone(&inner);
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(50));
            tick_inner.notice_tick();
        });
        let handle_arc = Arc::new(handle);
        *inner.pty.lock().unwrap() = Some(Arc::clone(&handle_arc));
        let waiter_inner = Arc::clone(&inner);
        std::thread::spawn(move || {
            let outcome = handle_arc.wait();
            waiter_inner.finish(outcome);
        });
    } else {
        // Hijo: stdin nulo siempre; su salida va a la terminal heredada.
        let mut child = Command::new(&cmd[0])
            .args(&cmd[1..])
            .stdin(Stdio::null())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .spawn()?;
        let waiter_inner = Arc::clone(&inner);
        std::thread::spawn(move || {
            let outcome = match child.wait() {
                Ok(status) => Outcome::from_exit_status(&status),
                Err(_) => Outcome::ExitCode(-1),
            };
            waiter_inner.finish(outcome);
        });
    }

    let active = Arc::new(AtomicUsize::new(0));
    let mut unlinked = false;
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                active.fetch_add(1, Ordering::SeqCst);
                let handler_inner = Arc::clone(&inner);
                let handler_active = Arc::clone(&active);
                let handler_socket = socket.to_path_buf();
                std::thread::spawn(move || {
                    let _guard = ActiveGuard(handler_active);
                    handle_connection(stream, &handler_inner, &handler_socket);
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }

        let revoked = inner.is_revoked();
        if revoked && !unlinked {
            let _ = std::fs::remove_file(socket);
            unlinked = true;
        }
        let finished_at = inner.finished_at();
        let expired = matches!(finished_at, Some(t) if Instant::now() >= t + retain);
        let no_handlers = active.load(Ordering::SeqCst) == 0;
        if expired || (revoked && no_handlers) {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }

    let _ = std::fs::remove_file(socket);
    Ok(match inner.snapshot() {
        SessionState::Finished(o) => o.process_exit_code(),
        SessionState::Running => 0,
    })
}

/// Lee la cabecera HTTP (hasta `\r\n\r\n` o 8 KiB) y responde.
fn read_head(stream: &mut UnixStream) -> Option<String> {
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .ok()?;
    let mut buf = Vec::with_capacity(1024);
    let mut byte = [0u8; 1];
    loop {
        if buf.len() >= 8192 {
            break;
        }
        match stream.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                buf.push(byte[0]);
                if buf.ends_with(b"\r\n\r\n") || buf.ends_with(b"\n\n") {
                    break;
                }
            }
            Err(_) => return None,
        }
    }
    if buf.is_empty() {
        return None;
    }
    Some(String::from_utf8_lossy(&buf).to_string())
}

fn handle_connection(mut stream: UnixStream, inner: &Inner, socket: &Path) {
    let Some(head) = read_head(&mut stream) else {
        return;
    };
    let Some(req) = parse_request_head(&head) else {
        let _ = stream.write_all(&render_http_response(
            400,
            "Bad Request",
            "{\"error\":\"bad_request\"}",
        ));
        return;
    };
    if req.route().is_none() {
        let _ = stream.write_all(&render_http_response(
            404,
            "Not Found",
            "{\"error\":\"not_found\"}",
        ));
        return;
    }
    if !req.method_allowed() {
        let _ = stream.write_all(&render_http_response(
            405,
            "Method Not Allowed",
            "{\"error\":\"method_not_allowed\"}",
        ));
        return;
    }
    let timeout = match parse_timeout_ms(&req.target) {
        Ok(t) => t,
        Err(()) => {
            let _ = stream.write_all(&render_http_response(
                400,
                "Bad Request",
                "{\"error\":\"bad_request\"}",
            ));
            return;
        }
    };
    let bad = |stream: &mut UnixStream| {
        let _ = stream.write_all(&render_http_response(
            400,
            "Bad Request",
            "{\"error\":\"bad_request\"}",
        ));
    };
    let since = match parse_since(&req.target) {
        Ok(s) => s,
        Err(()) => {
            bad(&mut stream);
            return;
        }
    };
    let dims = if req.route() == Some(Route::Resize) {
        match parse_cols_rows(&req.target) {
            Ok(d) => Some(d),
            Err(()) => {
                bad(&mut stream);
                return;
            }
        }
    } else {
        None
    };
    let _ = respond(&mut stream, inner, socket, &req, timeout, since, dims);
}

/// Escribe la respuesta. Un error de escritura (cliente desconectado a
/// mitad de la espera) se ignora: el hijo nunca se entera.
fn respond(
    stream: &mut UnixStream,
    inner: &Inner,
    socket: &Path,
    req: &Request,
    timeout_ms: Option<u64>,
    since: Option<u64>,
    dims: Option<(u16, u16)>,
) -> std::io::Result<()> {
    let (status, reason, body) = match req.route() {
        Some(Route::Status) => (200, "OK", render_state_json(inner.snapshot())),
        Some(Route::Wait) => {
            let timeout = timeout_ms.map(Duration::from_millis);
            (200, "OK", render_state_json(inner.wait(timeout)))
        }
        Some(Route::Revoke) => {
            // Primero caduca la referencia (ningún cliente nuevo podrá
            // conectar) y después se confirma; el hijo no recibe señal alguna.
            let _ = std::fs::remove_file(socket);
            inner.revoke();
            (200, "OK", REVOKED_JSON.to_string())
        }
        Some(Route::Mark) if req.method == "POST" => (200, "OK", inner.freeze_mark().to_json()),
        Some(Route::Mark) if req.method == "GET" => match parse_id_param(&req.target) {
            Ok(Some(id)) => match inner.mark_json(id) {
                Some(json) => (200, "OK", json),
                None => (
                    404,
                    "Not Found",
                    format!("{{\"error\":\"mark_not_found\",\"id\":{id}}}"),
                ),
            },
            Ok(None) | Err(()) => (
                400,
                "Bad Request",
                "{\"error\":\"bad_request\"}".to_string(),
            ),
        },
        Some(Route::Mark) => match parse_id_param(&req.target) {
            Ok(Some(id)) if inner.discard_mark(id) => {
                (200, "OK", format!("{{\"discarded\":true,\"id\":{id}}}"))
            }
            Ok(Some(_)) => (
                404,
                "Not Found",
                "{\"error\":\"mark_not_found\"}".to_string(),
            ),
            Ok(None) | Err(()) => (
                400,
                "Bad Request",
                "{\"error\":\"bad_request\"}".to_string(),
            ),
        },
        Some(Route::Marks) => (200, "OK", inner.marks_json()),
        Some(Route::Evidence) => (200, "OK", inner.evidence_status_json()),
        Some(Route::DomainCapabilities) => inner.declare_domain_capabilities(&req.target),
        Some(Route::DomainFacts) => inner.ingest_domain_fact(&req.target),
        Some(Route::DomainOperations) => inner.domain_operations(&req.target),
        Some(Route::Screen) => match &inner.screen {
            None => (
                409,
                "Conflict",
                "{\"error\":\"pty_not_enabled\"}".to_string(),
            ),
            Some(screen) => {
                let s = screen.lock().unwrap();
                let body = match since {
                    None => render_snapshot_json(&s.snapshot()),
                    Some(gen) => render_diff_json(&s.diff(gen)),
                };
                (200, "OK", body)
            }
        },
        Some(Route::Events) => match &inner.notice {
            None => (
                409,
                "Conflict",
                "{\"error\":\"pty_not_enabled\"}".to_string(),
            ),
            Some(store) => {
                let since = since.unwrap_or(0);
                let result = match timeout_ms {
                    Some(ms) => store.wait_since(since, Some(Duration::from_millis(ms))),
                    None => store.snapshot_since(since),
                };
                match result {
                    Ok(batch) => (200, "OK", batch.to_json()),
                    Err(head) => (
                        409,
                        "Conflict",
                        format!("{{\"error\":\"cursor_ahead\",\"head\":{head}}}"),
                    ),
                }
            }
        },
        Some(Route::Resize) => {
            let (cols, rows) = dims.expect("dims validados en handle_connection");
            match inner.resize_pty(cols, rows) {
                Ok(gen) => (
                    200,
                    "OK",
                    format!("{{\"cols\":{cols},\"rows\":{rows},\"gen\":{gen}}}"),
                ),
                Err(ResizeError::NotPty) => (
                    409,
                    "Conflict",
                    "{\"error\":\"pty_not_enabled\"}".to_string(),
                ),
                Err(ResizeError::Io) => (
                    500,
                    "Internal Server Error",
                    "{\"error\":\"resize_failed\"}".to_string(),
                ),
            }
        }
        Some(Route::Guide) => guide_response(inner.guide_get()),
        Some(Route::GuideStart) => {
            let journey = query_value(&req.target, "journey").unwrap_or("");
            let expected_dir = query_value(&req.target, "expected_dir").map(percent_decode);
            guide_response(inner.guide_start(journey, expected_dir))
        }
        Some(Route::GuideHint) => guide_response(inner.guide_hint()),
        Some(Route::GuidePause) => guide_response(inner.guide_pause()),
        Some(Route::GuideResume) => guide_response(inner.guide_resume()),
        Some(Route::GuideAbandon) => guide_response(inner.guide_abandon()),
        None => (404, "Not Found", "{\"error\":\"not_found\"}".to_string()),
    };
    stream.write_all(&render_http_response(status, reason, &body))?;
    stream.flush()
}

/// Traduce el resultado de una ruta `/guide*` (BEG-004) a respuesta
/// HTTP: los errores de estado son 409 declarados, nunca un JSON de
/// guía vacío ni un 200 mudo.
fn guide_response(result: Result<String, GuideError>) -> (u16, &'static str, String) {
    match result {
        Ok(json) => (200, "OK", json),
        Err(GuideError::NotPty) => (
            409,
            "Conflict",
            "{\"error\":\"pty_not_enabled\"}".to_string(),
        ),
        Err(GuideError::NotStarted) => (
            409,
            "Conflict",
            "{\"error\":\"guide_not_started\"}".to_string(),
        ),
        Err(GuideError::AlreadyActive) => (
            409,
            "Conflict",
            "{\"error\":\"guide_already_active\"}".to_string(),
        ),
        Err(GuideError::Finished) => (
            409,
            "Conflict",
            "{\"error\":\"guide_finished\"}".to_string(),
        ),
        Err(GuideError::BadRequest(kind)) => {
            (400, "Bad Request", format!("{{\"error\":\"{kind}\"}}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;

    fn test_socket(tag: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("begira-test-{}-{tag}.sock", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    fn http_get(socket: &Path, target: &str) -> String {
        let mut s = UnixStream::connect(socket).unwrap();
        s.write_all(
            format!("GET {target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
        let mut raw = String::new();
        s.read_to_string(&mut raw).unwrap();
        raw
    }

    #[test]
    fn serves_fast_command_and_retains_result() {
        let socket = test_socket("fast");
        let server_socket = socket.clone();
        let handle = std::thread::spawn(move || {
            run(
                &server_socket,
                Duration::from_secs(5),
                None,
                NoticeConfig::default(),
                &["/bin/true".to_string()],
            )
            .unwrap()
        });
        // Esperar a que enlace y a que el comando termine.
        for _ in 0..100 {
            if socket.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        std::thread::sleep(Duration::from_millis(300));
        let resp = http_get(&socket, "/status");
        assert!(resp.contains("\"outcome\":\"success\""), "resp={resp}");
        // Revocar para que el servidor no agote la retención de prueba.
        let mut s = UnixStream::connect(&socket).unwrap();
        s.write_all(b"DELETE /revoke HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut raw = String::new();
        s.read_to_string(&mut raw).unwrap();
        assert!(raw.contains("\"state\":\"revoked\""), "resp={raw}");
        assert_eq!(handle.join().unwrap(), 0);
        let _ = std::fs::remove_file(&socket);
    }
}
