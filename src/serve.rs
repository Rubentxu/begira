//! Servidor de sesión (`begira serve`, interno): posee el comando hijo
//! y el socket Unix de solo lectura que permite vigilar su espera.
//!
//! Garantías:
//! - El hijo recibe stdin nulo (nadie puede enviarle teclas por aquí;
//!   única excepción: el tecleo humano local designado de BEG-055
//!   ante un stdin propio terminal con `--pty`),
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
//!
//! El recorrido UAT con atribución (BEG-008, `uat.rs`) vive también
//! aquí: `POST /uat/start` declara el caso (objetivo, canal,
//! condición esperada, evidencia mínima y silencio), `GET /uat` lo
//! evalúa contra pantalla y avisos registrando cada paso como
//! autónomo, asistido o delegado, `POST /uat/help` pide la ayuda
//! que congela el tramo autónomo (en silencio no emite nada) y
//! `GET /uat/report` separa éxito, fallo y falta de evidencia por
//! canal. Sin `--pty`, las rutas `/uat*` responden 409 igual.
//! BEG-041: la petición de ayuda incorpora antes todos los
//! eventos pendientes (el corte no depende de una lectura previa
//! del informe) y la atribución delegada exige el recibo del
//! turno —efecto reconciliado aplicado— enlazado al paso;
//! pedir sin ejecutar no acredita al agente y lo observado sin
//! actor probado queda incierto.
//!
//! Los hallazgos locales (BEG-025, `findings.rs`) viven también
//! aquí: `GET /findings/preview` previsualiza un paso del informe
//! UAT sin texto libre, `POST /findings/save` persiste solo los
//! fragmentos elegidos explícitamente en `--findings-dir` (un
//! fichero por hallazgo), y `GET /findings`, `/findings/item`,
//! `/findings/export` y `DELETE /findings/item` recuperan, exportan
//! (JSON/Markdown, sin publicar nada) y borran sin tocar a los
//! demás. Esas cuatro últimas no exigen PTY: el almacén local
//! sobrevive al reinicio del supervisor. BEG-053: la preview emite
//! una revisión efímera del conjunto revisado y el guardado la
//! exige (`revision=`); si el contenido cambió entre ambas
//! operaciones, el guardado se rechaza (409 `preview_stale`) y se
//! pide nueva aprobación. El informe distingue la versión de
//! Begira de la de la aplicación (`app_version=`, declarada).
//!
//! El turno revocable (BEG-022, `turn.rs`) es el camino delegado de
//! escritura de teclas a la PTY: un arriendo único y caducable
//! ligado a (destino, acción prevista, revisión de pantalla,
//! vencimiento, generación), revalidado antes de cada efecto. Sin
//! `--pty`, las rutas `/turn*` responden 409 como las demás. Sus
//! hechos de control (concesión, efecto incierto, reconciliación,
//! devolución) entran en la ventana de evidencia (BEG-005) solo
//! como metadatos; las teclas en sí nunca se registran.
//!
//! El tecleo humano local (BEG-055) es el segundo y último camino:
//! cuando el stdin propio de este proceso es una terminal, un hilo
//! designado del supervisor lee ahí las teclas de la persona y las
//! escribe en la PTY elegida. Ningún cliente de lectura puede usar
//! este camino (no hay ruta para ello: los observadores jamás
//! escriben). Cada intervención revoca primero cualquier arriendo
//! delegado pendiente —concedido sin enviar o incierto sin
//! reconciliar— en el vocabulario de turnos, y revalida el grupo en
//! primer plano en el acto de escribir: si el programa al frente
//! cambió desde que se leyó el trozo, el trozo se cancela y no se
//! entrega al programa nuevo.
//!
//! BEG-084: la intervención humana y la cesión delegada son
//! transiciones únicas serializadas por un árbitro de entrada con
//! espera acotada ([`InputArbiter`]): decisión, efecto y registro
//! ocurren sin soltar el árbitro, así ningún intercalado local/
//! delegado produce un resultado ambiguo ni una doble decisión. La
//! entrada local tiene prioridad (mientras la persona espera o
//! actúa, lo delegado no adquiere el árbitro) y, si la espera vence,
//! lo delegado no concede ni escribe y el trozo humano se cancela:
//! el control queda en la persona. Al conceder se reevalúan en ese
//! acto la identidad del programa en primer plano y la revisión de
//! pantalla acordada; ante la duda (sin primer plano legible,
//! revisión obsoleta o sesión terminada) no hay concesión. Lo
//! tecleado queda fuera de pantalla,
//! replay y evidencia (solo metadatos: longitud y primer plano); la
//! persona recibe la salida por el stdout heredado, como hasta
//! ahora.
//!
//! El adaptador OBI (BEG-030, `obi.rs`) también vive aquí: la
//! declaración explícita del servicio objetivo (`--obi-service`)
//! entra al almacén de trazas saneadas y `GET /v1/obi/status`
//! expone detección del productor separado, ámbito y el límite
//! explicado. Sin declaración o sin productor la sesión sigue
//! intacta; ninguna ruta se bloquea por ello y jamás se instalan
//! sondas ni se eleva privilegio alguno.
//!
//! La observación del proceso hijo (BEG-028, `process.rs`) vive
//! también aquí: al lanzar al hijo se captura su identidad
//! `(pid, generación/arranque, ámbito cgroup, uid, cwd, exe)`
//! —los tres últimos, solo del hijo consentido y solo en esa
//! captura (BEG-120)— y `GET /process` la revalida
//! bajo demanda, declarando salida o reutilización del PID sin
//! seguir al ocupante nuevo, junto a la presión PSI de su grupo
//! (nunca atribuida a la orden). Sin permisos o sin PSI degrada
//! al estado básico de la sesión; no se lee cmdline ni entorno
//! de ningún proceso, esté o no en PTY.
//!
//! La presión de la sesión acompañada (BEG-031, `pressure.rs`)
//! vive también aquí: la salida de la PTY se ofrece sin bloquear
//! a una cola acotada que agrupa trozos repetidos del mismo flujo
//! y cuenta cualquier descarte, un consumidor local la alimenta a
//! pantalla y avisos midiendo espera del origen y evaluación por
//! separado, y `GET /pressure` resume ambas causas (más
//! herramientas y modelo, a cero en este proceso local), las
//! pérdidas declaradas de cada almacén y los despertares de los
//! temporizadores propios (silencio y aceptación bloqueantes,
//! sin despertares en reposo; BEG-065 sustituyó el sondeo de
//! aceptación de 25 ms por disponibilidad en `Condvar`/`accept()`).
//! `POST /pressure/pause|resume` pausa o
//! reanuda la fuente `pty` sin reiniciar la sesión; leer pantalla,
//! eventos, guía, recorrido o turno espera antes a que la cola se
//! ponga al día (salvo con la fuente pausada, donde lo retenido
//! es intencional).
//!
//! BEG-047: retirada no es aplicada. El consumidor confirma cada
//! entrega con `ack` tras alimentar pantalla y avisos, y el
//! vaciado espera también ese vuelo a cero; mientras haya una
//! entrega en proceso —o retenida tras una pausa, o vencido el
//! plazo— `/screen` no se declara actualizada (`up_to_date:false`,
//! `pending_apply:N` explícitos). Si la cola perdió bytes, la
//! continuidad del diferencial queda rota en la marca
//! (`continuity_broken:true`, contadores `dropped_*` de la cola)
//! hasta que el cliente tome una instantánea completa como base
//! fiable: todo diff desde una generación anterior a la pérdida
//! se sirve como `snapshot_required`.
//!
//! BEG-081: la marca de pantalla y la de evidencia comparten la
//! frontera de terminal (pendientes/aplicados/descartados). Un
//! descarte en la época tiñe de parcial aunque la cola se vacíe
//! —también si los bytes eran invisibles—; solo un RIS aplicado
//! y acreditado abre época íntegra, sin reescribir marcas ya
//! congeladas.
//!
//! El transporte remoto opcional (BEG-036, `remote.rs`) vive fuera
//! de este proceso: aquí solo se crean, listan, revocan y validan
//! las invitaciones de solo lectura (ligadas a instancia,
//! destinatario y caducidad) sobre el socket local. Sin invitación
//! explícita no se abre listener alguno; el proxy directo o
//! retransmitido es un proceso aparte que revalida en cada petición
//! y solo reenvía consultas de lectura. Revocar la sesión revoca
//! también las invitaciones.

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
    render_marks_json, Actor, Clock, EvidenceWindow, InstanceId, Source, SystemClock,
    WindowConfig,
};
use crate::findings::{
    assemble_finding, build_preview, fragments_json, parse_fragment_list, summarize_marks,
    valid_revision_format, FindingError, FindingStore, BUILD,
};
use crate::guide::{percent_decode, Guide, ScreenFreshness, ScreenStamp};
use crate::notice::{EventKind, NoticeConfig, NoticeEvent, NoticeStore};
use crate::otlp::{explain_snapshot, DomainLinkView, TraceStore, MAX_BODY_BYTES};
use crate::protocol::{
    content_length, parse_cols_rows, parse_id_param, parse_request_head, parse_since,
    parse_timeout_ms, query_value, render_http_response, render_http_response_typed,
    render_state_json, Outcome,
    Request, Route, SessionState, REVOKED_JSON,
};
use crate::pressure::{Coalesce, PressureQueue, SourceKind};
use crate::pty::PtyHandle;
use crate::screen::{render_diff_json, render_snapshot_json, Diff, Screen};
use crate::turn::{
    decode_payload, valid_id, valid_token_format, BeginEffect, DeadReason, StatusView,
    TurnError, TurnEvent, TurnManager, DEFAULT_TTL_MS, MAX_TTL_MS, MIN_TTL_MS,
};
use crate::uat::{
    parse_evidence_list, CaseOptions, Channel, EvidenceKind, HelpKind, UatRun,
};

struct Shared {
    outcome: Option<Outcome>,
    finished_at: Option<Instant>,
    revoked: bool,
    /// Instante de arranque de la sesión (BEG-065): acota la
    /// ventana de adjunción del primer plano de `begira run` tras
    /// una revocación en el arranque (ver [`STARTUP_ATTACH_GRACE`]).
    started_at: Instant,
    /// Manejadores de conexión en curso (BEG-065): el ciclo de vida
    /// espera su drenaje tras revocar, por disponibilidad.
    handlers: usize,
    /// Alguna espera (`GET /wait`) empezó ya a ejecutarse.
    wait_attached: bool,
    /// El hilo de aceptación murió por un error no interrumpido.
    accept_failed: bool,
}

/// Ventana de adjunción tras el arranque (BEG-065): si la sesión se
/// revoca antes de que ninguna espera haya empezado a ejecutarse, el
/// desenlace del socket aguarda —en el `Condvar`, sin sondeo— a que
/// el primer plano de `begira run` adjunte su espera o venza este
/// plazo. Cubre la carrera de arranque que el sondeo de 25 ms de la
/// base disimulaba por accidente (su retraso de aceptación daba esa
/// misma ventana sin declararla). Pasada la ventana, o una vez
/// adjunta una espera, revocar desenlaza al instante, como siempre.
const STARTUP_ATTACH_GRACE: Duration = Duration::from_secs(1);

/// Espera máxima de una transición de entrada (BEG-084): la
/// intervención humana y la cesión/efecto delegado aguardan el
/// árbitro como mucho este plazo; vencido, no se concede, no se
/// escribe y el resultado es inequívoco (el control queda en la
/// persona). Los efectos reales son escrituras breves (≤512 bytes
/// delegados, ≤256 por trozo humano), muy por debajo del plazo.
const INPUT_WAIT: Duration = Duration::from_secs(2);

/// Árbitro de entrada única (BEG-084): serializa la intervención
/// humana local y la cesión/efecto delegado como transiciones
/// completas (decisión + efecto + registro) sin soltarlo entre
/// medias. La entrada local tiene prioridad: mientras la persona
/// espera (`human_waiting > 0`) o actúa, lo delegado no adquiere;
/// quien espera lo hace con plazo ([`INPUT_WAIT`]) y, si vence,
/// desiste sin efecto alguno. El orden de cerrojos es siempre
/// árbitro → turno → (pantalla/pty/evidencia), nunca al revés: las
/// operaciones de turno que no pasan por el árbitro (consultar,
/// reconciliar, devolver, revocar por el socket, fin de sesión)
/// solo toman el candado del turno y quedan serializadas por él.
struct InputArbiter {
    state: Mutex<ArbiterState>,
    cond: Condvar,
}

#[derive(Default)]
struct ArbiterState {
    holder: Option<ArbiterHolder>,
    human_waiting: usize,
    delegated_waiting: usize,
    /// Secuencia de intervenciones humanas decididas (BEG-084):
    /// cada trozo leído produce exactamente un número, el de su
    /// única decisión registrada (escrito o cancelado).
    human_seq: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ArbiterHolder {
    Human,
    Delegated,
}

/// Guarda del árbitro: al soltarla el turno de entrada queda libre
/// y los contendientes despiertan en el `Condvar`.
struct ArbiterGuard<'a> {
    arbiter: &'a InputArbiter,
    holder: ArbiterHolder,
}

impl Drop for ArbiterGuard<'_> {
    fn drop(&mut self) {
        let mut state = self.arbiter.state.lock().unwrap();
        if state.holder == Some(self.holder) {
            state.holder = None;
        }
        drop(state);
        self.arbiter.cond.notify_all();
    }
}

impl InputArbiter {
    fn new() -> InputArbiter {
        InputArbiter {
            state: Mutex::new(ArbiterState::default()),
            cond: Condvar::new(),
        }
    }

    /// Adquiere el árbitro para la intervención local, aguardando
    /// como mucho `wait`. `None` si el plazo venció sin turno: el
    /// trozo se cancela sin tocar la PTY ni el turno delegado.
    fn acquire_human(&self, wait: Duration) -> Option<ArbiterGuard<'_>> {
        let deadline = Instant::now() + wait;
        let mut state = self.state.lock().unwrap();
        state.human_waiting += 1;
        let acquired = loop {
            if state.holder.is_none() {
                state.holder = Some(ArbiterHolder::Human);
                break true;
            }
            let now = Instant::now();
            if now >= deadline {
                break false;
            }
            let (guard, _) = self.cond.wait_timeout(state, deadline - now).unwrap();
            state = guard;
        };
        state.human_waiting -= 1;
        if acquired {
            Some(ArbiterGuard {
                arbiter: self,
                holder: ArbiterHolder::Human,
            })
        } else {
            None
        }
    }

    /// Adquiere el árbitro para una transición delegada (conceder o
    /// efecto), aguardando como mucho `wait` y siempre tras la
    /// entrada local: si la persona espera o actúa, lo delegado no
    /// entra. `None` si el plazo venció: no se concede ni se
    /// escribe nada, y la secuencia del arriendo queda intacta.
    fn acquire_delegated(&self, wait: Duration) -> Option<ArbiterGuard<'_>> {
        let deadline = Instant::now() + wait;
        let mut state = self.state.lock().unwrap();
        state.delegated_waiting += 1;
        let acquired = loop {
            if state.holder.is_none() && state.human_waiting == 0 {
                state.holder = Some(ArbiterHolder::Delegated);
                break true;
            }
            let now = Instant::now();
            if now >= deadline {
                break false;
            }
            let (guard, _) = self.cond.wait_timeout(state, deadline - now).unwrap();
            state = guard;
        };
        state.delegated_waiting -= 1;
        if acquired {
            Some(ArbiterGuard {
                arbiter: self,
                holder: ArbiterHolder::Delegated,
            })
        } else {
            None
        }
    }

    /// Siguiente secuencia de intervención humana (BEG-084).
    fn next_human_seq(&self) -> u64 {
        let mut state = self.state.lock().unwrap();
        state.human_seq += 1;
        state.human_seq
    }

    /// ¿Hay entrada local actuando o esperando el árbitro?
    fn human_pending(&self) -> bool {
        let state = self.state.lock().unwrap();
        state.holder == Some(ArbiterHolder::Human) || state.human_waiting > 0
    }

    #[cfg(test)]
    fn waiting_humans(&self) -> usize {
        self.state.lock().unwrap().human_waiting
    }

    #[cfg(test)]
    fn waiting_delegated(&self) -> usize {
        self.state.lock().unwrap().delegated_waiting
    }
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

/// Error de las rutas `/uat*` (BEG-008).
enum UatError {
    NotPty,
    NotStarted,
    AlreadyActive,
    Finished,
    BadRequest(&'static str),
}

/// Error de las rutas `/findings*` (BEG-025).
enum FindingHttpError {
    NotPty,
    UatNotStarted,
    NotFound,
    BadRequest(&'static str),
    /// BEG-053: el contenido cambió entre la vista previa aprobada
    /// y el guardado; se exige una nueva aprobación, no se guarda.
    PreviewStale,
    Store(FindingError),
}

/// Bytes de replay interno retenidos (salida de la PTY, acotado).
const REPLAY_CAP: usize = 256 * 1024;

/// Continuidad del diferencial tras pérdidas de la cola
/// (BEG-047): qué descarte ya quedó reflejado en la pantalla
/// aplicada y desde qué generación la base anterior no sirve.
#[derive(Default)]
struct Continuity {
    /// `dropped_overflow` de la cola ya reflejado al aplicar.
    reflected_dropped: u64,
    /// Generación de pantalla en que se reflejó la última
    /// pérdida: todo `since` menor debe pedir instantánea.
    broken_since_gen: Option<u64>,
    /// RIS de pantalla ya acreditadas ante la cola (BEG-081).
    resync_seen: u64,
}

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
    /// Recorrido UAT con atribución (BEG-008): compone su propia
    /// guía interna y separa éxito/fallo/falta de evidencia por
    /// canal. En memoria, como el resto; sin PTY no hay rutas.
    uat: Mutex<Option<UatRun>>,
    /// Hallazgos locales persistidos (BEG-025): directorio de datos
    /// local con un fichero por hallazgo. A diferencia del resto del
    /// estado, sobrevive al reinicio del supervisor; listar,
    /// recuperar, exportar y borrar no exigen PTY.
    findings: FindingStore,
    /// Procedencia de los hallazgos acuñados por esta sesión: la
    /// misma instancia que identifica evidencia y turno.
    instance: String,
    /// Correlador de hechos de dominio (BEG-015): consume hechos de
    /// un productor externo por el mismo socket. En memoria, como
    /// el resto; ningún estado se deriva del reloj.
    correlation: Mutex<Correlator>,
    /// Trazas OTLP saneadas (BEG-029): ingesta por identidad
    /// explícita y explicación medido/solapamiento/sin-señal.
    /// En memoria, como el resto; nunca se expone contenido crudo.
    traces: Mutex<TraceStore>,
    /// Turno de escritura revocable (BEG-022): único camino de
    /// teclas a la PTY. Su destino es la instancia de evidencia de
    /// esta sesión; en memoria, como el resto.
    turn: Mutex<TurnManager>,
    /// Vigía del proceso hijo (BEG-028): identidad `(pid,
    /// arranque, ámbito)` capturada al lanzar y línea base de
    /// presión. `None` solo hasta la captura tras el lanzamiento.
    process: Mutex<Option<crate::process::ProcessWatch>>,
    /// Invitaciones remotas de solo lectura (BEG-036): ligadas a
    /// esta instancia de sesión. En memoria, como el resto; ningún
    /// transporte sale de este proceso.
    remote: Mutex<crate::remote::InvitationStore>,
    /// Cola de presión (BEG-031): entre la PTY y su evaluación
    /// (pantalla + avisos). Acotada, coalescente y pausable; el
    /// lector de la PTY nunca se bloquea en ella.
    pressure: Arc<PressureQueue>,
    /// Libro del presupuesto de atención común (BEG-144) de
    /// esta sesión: su foto viaja en `GET /v1/health`. Ningún
    /// seam del supervisor lo cobra hoy (percepción y decisión
    /// lo cobran en sus propios procesos); el libro existe
    /// con sus límites declarados y consumo 0 honesto.
    attention: Arc<crate::attention::AttentionBudget>,
    /// Despertares del hilo bloqueante de silencio (BEG-031):
    /// evaluaciones de tick realmente hechas, para declarar el
    /// coste del temporizador propio en el resumen.
    tick_wakes: AtomicUsize,
    /// Vaciamientos de la cola que vencieron su plazo al leer
    /// (BEG-031): la lectura siguió con el estado disponible.
    flush_timeouts: AtomicUsize,
    /// Conexiones aceptadas por el hilo bloqueante de aceptación
    /// (BEG-065): cuenta solo conexiones reales; en reposo no crece.
    accept_wakes: AtomicUsize,
    /// Continuidad pantalla/marca tras pérdidas (BEG-047).
    continuity: Mutex<Continuity>,
    /// Árbitro de entrada única (BEG-084): serializa la
    /// intervención humana local y la cesión/efecto delegado como
    /// transiciones completas con espera acotada y prioridad local.
    input_arbiter: InputArbiter,
    /// Barrera determinista de prueba (BEG-084, solo en pruebas):
    /// si hay un gancho, la intervención humana lo ejecuta dentro
    /// de su transición —con el árbitro y el turno tomados, tras
    /// revocar lo pendiente y antes de revalidar/escribir—, que es
    /// exactamente la ventana de intercalado a cubrir. En
    /// producción nunca se instala.
    #[cfg(test)]
    human_transition_hook: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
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
        // Aviso con el cerrojo aún tomado (BEG-031): quien espera
        // en este `Condvar` no pierde el aviso entre soltar el
        // cerrojo y despertar.
        self.cond.notify_all();
        drop(s);
        let detail = match outcome {
            Outcome::Success => "outcome=success code=0".to_string(),
            Outcome::ExitCode(code) => format!("outcome=exit_code code={code}"),
            Outcome::Signal(signal) => format!("outcome=signal signal={signal}"),
        };
        self.record_supervisor("session_finished", &detail);
        // El turno muere con la sesión (BEG-022): sin hijo no hay
        // efecto que revalidar.
        let turn_events = self
            .turn
            .lock()
            .unwrap()
            .terminate_session(DeadReason::SessionFinished);
        self.record_turn_events(turn_events);
        if let Some(notice) = &self.notice {
            notice.mark_closed();
        }
        self.cond.notify_all();
    }

    fn revoke(&self) {
        let mut s = self.state.lock().unwrap();
        s.revoked = true;
        // Aviso con el cerrojo tomado, como en `finish` (BEG-031).
        self.cond.notify_all();
        drop(s);
        self.record_supervisor("session_revoked", "state=revoked");
        // BEG-036: revocar la sesión también impide nuevas
        // consultas remotas (el proxy revalida contra este almacén).
        self.remote.lock().unwrap().revoke_all();
        // Revocar la sesión (BEG-001) también devuelve el turno sin
        // interrumpir una orden ya enviada (BEG-022, AC#2).
        let turn_events = self
            .turn
            .lock()
            .unwrap()
            .terminate_session(DeadReason::SessionRevoked);
        self.record_turn_events(turn_events);
        if let Some(notice) = &self.notice {
            notice.mark_closed();
        }
        self.cond.notify_all();
    }

    /// Marca que una espera empezó a ejecutarse (BEG-065) y avisa a
    /// quien aguardaba la adjunción en el arranque.
    fn mark_wait_attached(&self) {
        let mut s = self.state.lock().unwrap();
        s.wait_attached = true;
        self.cond.notify_all();
    }

    /// Aguarda en el `Condvar` a que una espera se adjunte o venza
    /// `deadline` (BEG-065): la revocación en el arranque no
    /// desenlaza el socket antes de dar al primer plano de
    /// `begira run` su ventana de adjunción. Si ya hay una espera
    /// adjunta o el plazo ya venció, no aguarda nada.
    fn await_startup_attach(&self, deadline: Instant) {
        let mut s = self.state.lock().unwrap();
        while !s.wait_attached {
            let now = Instant::now();
            if now >= deadline {
                return;
            }
            let (guard, _) = self.cond.wait_timeout(s, deadline - now).unwrap();
            s = guard;
        }
    }

    /// Plazo de la ventana de adjunción (BEG-065): arranque más la
    /// gracia declarada en [`STARTUP_ATTACH_GRACE`].
    fn startup_attach_deadline(&self) -> Instant {
        self.state.lock().unwrap().started_at + STARTUP_ATTACH_GRACE
    }

    /// Registra una transición de estado como metadato depurado. Los
    /// textos son vocabulario cerrado construido desde enums (sin
    /// argv, stdin ni entorno); un rechazo aquí sería un error de
    /// programación, no de la sesión, y no debe tumbar al hijo.
    fn record_supervisor(&self, kind: &str, detail: &str) {
        let mut evidence = self.evidence.lock().unwrap();
        let _ = evidence.record(Source::Supervisor, Actor::Supervisor, kind, detail);
    }

    /// Vuelca los hechos de control del turno (BEG-022) en la
    /// evidencia (BEG-005) como metadatos depurados. El titular se
    /// autodeclara (sin autenticar más allá del socket `0600`), así
    /// que el actor es `Unknown`, nunca inventado; las teclas en sí
    /// no se registran jamás.
    fn record_turn_events(&self, events: Vec<TurnEvent>) {
        if events.is_empty() {
            return;
        }
        let mut evidence = self.evidence.lock().unwrap();
        for event in &events {
            let (kind, detail) = event.to_fact();
            let _ = evidence.record(Source::Supervisor, Actor::Unknown, kind, &detail);
        }
    }

    /// Contexto vivo para revalidar un turno (BEG-022): revisión de
    /// pantalla y grupo en primer plano de la PTY, leídos en el
    /// momento de la petición. `None` en el primer plano si
    /// `tcgetpgrp` falla: el gestor falla cerrado ante `None`.
    fn turn_context(&self) -> (u64, Option<i32>) {
        let rev = self
            .screen
            .as_ref()
            .map(|s| s.lock().unwrap().gen())
            .unwrap_or(0);
        let fg = self
            .pty
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|h| h.foreground_pgrp());
        (rev, fg)
    }

    fn turn_not_pty() -> (u16, &'static str, String) {
        (
            409,
            "Conflict",
            "{\"error\":\"pty_not_enabled\"}".to_string(),
        )
    }

    fn turn_bad_request() -> (u16, &'static str, String) {
        (400, "Bad Request", "{\"error\":\"bad_request\"}".to_string())
    }

    fn turn_finished() -> (u16, &'static str, String) {
        (
            409,
            "Conflict",
            "{\"error\":\"session_finished\"}".to_string(),
        )
    }

    fn turn_error(&self, error: TurnError, events: Vec<TurnEvent>) -> (u16, &'static str, String) {
        let (status, reason) = error.http_status();
        let body = error.to_json();
        self.record_turn_events(events);
        (status, reason, body)
    }

    /// Espera del árbitro vencida (BEG-084): la transición delegada
    /// no se concede ni se escribe, y queda una única decisión
    /// registrada como metadato. Si la causa es la entrada local,
    /// el error lo nombra (`human_input_priority`); en caso
    /// contrario, contención genérica (`input_busy`). En ambos
    /// casos el control permanece en la persona y el solicitante
    /// puede reintentar después con la revisión vigente.
    fn turn_deferred(
        &self,
        op: &str,
        generation: Option<u64>,
        seq: Option<u64>,
    ) -> (u16, &'static str, String) {
        let reason = if self.input_arbiter.human_pending() {
            "human_input_priority"
        } else {
            "input_busy"
        };
        let mut detail = format!("op={op} reason={reason}");
        if let Some(g) = generation {
            detail.push_str(&format!(" generation={g}"));
        }
        if let Some(s) = seq {
            detail.push_str(&format!(" seq={s}"));
        }
        self.record_supervisor("turn_deferred", &detail);
        (409, "Conflict", format!("{{\"error\":\"{reason}\"}}"))
    }

    /// `POST /turn/grant` (BEG-022).
    fn turn_grant(&self, target: &str) -> (u16, &'static str, String) {
        if self.screen.is_none() {
            return Self::turn_not_pty();
        }
        if matches!(self.snapshot(), SessionState::Finished(_)) {
            return Self::turn_finished();
        }
        let holder = query_value(target, "holder").unwrap_or("");
        let action = query_value(target, "action").unwrap_or("");
        let rev = query_value(target, "rev").and_then(|v| v.parse::<u64>().ok());
        let ttl_ms = match query_value(target, "ttl_ms") {
            None => DEFAULT_TTL_MS,
            Some(v) => match v.parse::<u64>() {
                Ok(n) if (MIN_TTL_MS..=MAX_TTL_MS).contains(&n) => n,
                _ => return Self::turn_bad_request(),
            },
        };
        let Some(rev) = rev else {
            return Self::turn_bad_request();
        };
        if !valid_id(holder) || !valid_id(action) {
            return Self::turn_bad_request();
        }
        // BEG-084: la concesión es una transición única bajo el
        // árbitro de entrada, con espera acotada y prioridad local.
        // Si la persona está interviniendo (o su espera vence tras
        // ella), no se concede nada: el control queda en la persona
        // y el solicitante reintenta con la revisión vigente. Todo
        // lo que sigue ocurre ya con el árbitro tomado, sin que
        // ninguna intervención local se interponga entre la
        // reevaluación y el efecto.
        let Some(_guard) = self.input_arbiter.acquire_delegated(INPUT_WAIT) else {
            return self.turn_deferred("grant", None, None);
        };
        if matches!(self.snapshot(), SessionState::Finished(_)) {
            return Self::turn_finished();
        }
        // BEG-055/BEG-084: revisión e identidad del programa en
        // primer plano se reevalúan con el árbitro y el candado del
        // turno tomados, en el mismo acto que concede —nunca antes
        // de aguardar el árbitro, cuando ya serían historia—: el
        // acuse nombra al programa vigente al conceder y la acción
        // acordada queda ligada al arriendo en este acto; ante la
        // duda (revisión obsoleta o primer plano ilegible) el
        // gestor rechaza y el control sigue en la persona.
        let mut turn = self.turn.lock().unwrap();
        let (current_rev, fg) = self.turn_context();
        let result = turn.grant(
            Instant::now(),
            holder,
            action,
            rev,
            current_rev,
            fg,
            ttl_ms,
        );
        match result {
            Ok((view, events)) => {
                self.record_turn_events(events);
                (200, "OK", view.to_json())
            }
            Err(f) => self.turn_error(f.error, f.events),
        }
    }

    /// `GET /turn` (BEG-022): estado sin token ni contenido.
    fn turn_status(&self) -> (u16, &'static str, String) {
        if self.screen.is_none() {
            return Self::turn_not_pty();
        }
        let (current_rev, _) = self.turn_context();
        let (view, events) = self
            .turn
            .lock()
            .unwrap()
            .status(Instant::now(), current_rev);
        self.record_turn_events(events);
        (200, "OK", view.to_json())
    }

    /// `POST /turn/effect` (BEG-022): el único camino de teclas.
    /// Revalida (turno, token, generación, destino, acción,
    /// secuencia, revisión, vencimiento, primer plano) y solo
    /// entonces escribe; el efecto queda incierto hasta reconciliar.
    fn turn_effect(&self, target: &str) -> (u16, &'static str, String) {
        if self.screen.is_none() {
            return Self::turn_not_pty();
        }
        if matches!(self.snapshot(), SessionState::Finished(_)) {
            return Self::turn_finished();
        }
        let token = query_value(target, "token").unwrap_or("");
        let destination = query_value(target, "destination").unwrap_or("");
        let action = query_value(target, "action").unwrap_or("");
        let generation = query_value(target, "generation")
            .and_then(|v| v.parse::<u64>().ok());
        let rev = query_value(target, "rev").and_then(|v| v.parse::<u64>().ok());
        let seq = query_value(target, "seq").and_then(|v| v.parse::<u64>().ok());
        let payload = query_value(target, "data")
            .and_then(|v| decode_payload(v).ok());
        let (Some(generation), Some(rev), Some(seq), Some(payload)) =
            (generation, rev, seq, payload)
        else {
            return Self::turn_bad_request();
        };
        if !valid_token_format(token) || !valid_id(action) || seq == 0 || destination.is_empty()
        {
            return Self::turn_bad_request();
        }
        let Some(handle) = self.pty.lock().unwrap().clone() else {
            return Self::turn_not_pty();
        };
        // BEG-084: el efecto delegado es una transición única bajo
        // el árbitro de entrada (decisión + escritura + registro,
        // sin soltarlo entre medias), con espera acotada y
        // prioridad local. Si la espera vence por una intervención
        // humana en curso, no se escribe una tecla y la secuencia
        // queda intacta: el titular reintenta tras la intervención
        // con la revisión vigente, sin resultado ambiguo.
        let Some(_guard) = self.input_arbiter.acquire_delegated(INPUT_WAIT) else {
            return self.turn_deferred("effect", Some(generation), Some(seq));
        };
        // El candado del turno se mantiene durante la escritura: es
        // breve (≤512 bytes) y serializa concesión/efecto/revocación
        // entre sí, sin bloquear al resto de rutas.
        let mut turn = self.turn.lock().unwrap();
        // BEG-055: revisión y primer plano se leen ya con el candado
        // tomado, en el acto de revalidar. Con el candado libre, un
        // cambio de programa entre la lectura y la validación habría
        // dejado pasar un envío dirigido al programa anterior.
        let (current_rev, fg) = self.turn_context();
        let begun = turn.begin_effect(
            Instant::now(),
            token,
            generation,
            destination,
            action,
            rev,
            seq,
            payload.len(),
            current_rev,
            fg,
        );
        let begun = match begun {
            Ok(pair) => pair,
            Err(f) => {
                let error = f.error;
                let events = f.events;
                drop(turn);
                return self.turn_error(error, events);
            }
        };
        let (begin, mut events) = begun;
        match begin {
            BeginEffect::InquireUncertain { seq, len } => {
                // Respuesta perdida: consulta idempotente. No se
                // reenvía ninguna tecla.
                drop(turn);
                self.record_turn_events(events);
                (
                    200,
                    "OK",
                    format!(
                        "{{\"effect\":\"uncertain\",\"state\":\"uncertain\",\"generation\":{generation},\"seq\":{seq},\"len\":{len},\"reconcile\":\"required\"}}"
                    ),
                )
            }
            BeginEffect::Proceed { seq } => {
                // BEG-055: revalidación exacta del primer plano en el
                // acto de escribir, todavía con el candado tomado y
                // antes de tocar el máster. Si el programa al frente
                // cambió desde la validación de `begin_effect`, el
                // envío pendiente se cancela aquí: el turno muere por
                // `foreground_changed` y no se escribe una sola tecla
                // al programa nuevo (nada incierto que repetir: la
                // respuesta lo dice y el titular concede otro arriendo
                // sobre el programa vigente para seguir).
                let (expected_fg, mut status_events) =
                    match turn.status(Instant::now(), current_rev) {
                        (
                            StatusView::Active { fg_pgrp, .. }
                            | StatusView::Uncertain { fg_pgrp, .. },
                            status_events,
                        ) => (Some(fg_pgrp), status_events),
                        (_, status_events) => (None, status_events),
                    };
                events.append(&mut status_events);
                let fg_now = handle.foreground_pgrp();
                if fg_now.is_none() || fg_now != expected_fg {
                    events.extend(turn.terminate_session(DeadReason::ForegroundChanged));
                    drop(turn);
                    return self.turn_error(
                        match fg_now {
                            Some(current_fg) => TurnError::ForegroundChanged {
                                current_fg,
                                expected_fg: expected_fg.unwrap_or(0),
                            },
                            None => TurnError::ForegroundUnknown,
                        },
                        events,
                    );
                }
                let written = handle.write_input(&payload).is_ok();
                events.extend(turn.complete_write(seq, written));
                drop(turn);
                // BEG-075: al despachar el efecto se incorpora la
                // evidencia pendiente y el efecto queda ligado en
                // el recorrido UAT al paso vigente, con su turno y
                // la frontera de evidencia del instante; el acuse
                // posterior confirmará ese paso, no el que sea
                // vigente cuando alguien consulte la guía.
                {
                    let mut slot = self.uat.lock().unwrap();
                    if let Some(run) = slot.as_mut() {
                        self.uat_evaluate_all(run);
                        run.note_turn_effect_dispatched(generation, seq);
                    }
                }
                self.record_turn_events(events);
                if written {
                    (
                        200,
                        "OK",
                        format!(
                            "{{\"effect\":\"written\",\"state\":\"uncertain\",\"generation\":{generation},\"seq\":{seq},\"len\":{},\"reconcile\":\"required\"}}",
                            payload.len()
                        ),
                    )
                } else {
                    (
                        500,
                        "Internal Server Error",
                        format!(
                            "{{\"error\":\"effect_write_failed\",\"state\":\"uncertain\",\"generation\":{generation},\"seq\":{seq},\"reconcile\":\"required\"}}"
                        ),
                    )
                }
            }
        }
    }

    /// `POST /turn/reconcile` (BEG-022).
    fn turn_reconcile(&self, target: &str) -> (u16, &'static str, String) {
        if self.screen.is_none() {
            return Self::turn_not_pty();
        }
        let token = query_value(target, "token").unwrap_or("");
        let verdict = query_value(target, "verdict").unwrap_or("");
        let generation = query_value(target, "generation")
            .and_then(|v| v.parse::<u64>().ok());
        let seq = query_value(target, "seq").and_then(|v| v.parse::<u64>().ok());
        let (Some(generation), Some(seq)) = (generation, seq) else {
            return Self::turn_bad_request();
        };
        if !valid_token_format(token) || seq == 0 {
            return Self::turn_bad_request();
        }
        let applied = match verdict {
            "applied" => true,
            "not_applied" => false,
            _ => return Self::turn_bad_request(),
        };
        let result = self
            .turn
            .lock()
            .unwrap()
            .reconcile(Instant::now(), token, generation, seq, applied);
        match result {
            Ok((view, events)) => {
                // BEG-041: el recibo aplicado es la prueba que
                // puede acreditar un paso delegado en el UAT.
                if applied {
                    let mut slot = self.uat.lock().unwrap();
                    if let Some(run) = slot.as_mut() {
                        run.note_turn_effect_applied(generation, seq);
                    }
                }
                self.record_turn_events(events);
                (200, "OK", view.to_json())
            }
            Err(f) => self.turn_error(f.error, f.events),
        }
    }

    /// `POST /turn/return` (BEG-022).
    fn turn_return(&self, target: &str) -> (u16, &'static str, String) {
        if self.screen.is_none() {
            return Self::turn_not_pty();
        }
        let token = query_value(target, "token").unwrap_or("");
        let generation = query_value(target, "generation")
            .and_then(|v| v.parse::<u64>().ok());
        let Some(generation) = generation else {
            return Self::turn_bad_request();
        };
        if !valid_token_format(token) {
            return Self::turn_bad_request();
        }
        let result = self
            .turn
            .lock()
            .unwrap()
            .return_turn(Instant::now(), token, generation);
        match result {
            Ok((view, events)) => {
                self.record_turn_events(events);
                (200, "OK", view.to_json())
            }
            Err(f) => self.turn_error(f.error, f.events),
        }
    }

    /// `POST /turn/revoke` (BEG-022): intervención humana.
    fn turn_revoke(&self, target: &str) -> (u16, &'static str, String) {
        if self.screen.is_none() {
            return Self::turn_not_pty();
        }
        let generation = query_value(target, "generation")
            .and_then(|v| v.parse::<u64>().ok());
        let Some(generation) = generation else {
            return Self::turn_bad_request();
        };
        let token = query_value(target, "token");
        if let Some(t) = token {
            if !valid_token_format(t) {
                return Self::turn_bad_request();
            }
        }
        let result = self
            .turn
            .lock()
            .unwrap()
            .revoke(Instant::now(), generation, token);
        match result {
            Ok((view, events)) => {
                self.record_turn_events(events);
                (200, "OK", view.to_json())
            }
            Err(f) => self.turn_error(f.error, f.events),
        }
    }

    /// Anota un hecho del tecleo humano local (BEG-055) como
    /// metadato del operador: longitud y primer plano, jamás las
    /// teclas. La evidencia que ve un observador no contiene la
    /// entrada de la persona.
    fn record_human(&self, kind: &str, detail: &str) {
        let mut evidence = self.evidence.lock().unwrap();
        let _ = evidence.record(Source::Supervisor, Actor::Operator, kind, detail);
    }

    /// Registra la decisión completa de una intervención humana
    /// (BEG-084): primero los hechos del turno que la componen
    /// (p. ej. la revocación de lo pendiente) y después el hecho
    /// humano, bajo una única toma del candado de evidencia. Así
    /// la ventana conserva solo metadatos y la decisión queda como
    /// un bloque contiguo, con su secuencia humana, sin que ningún
    /// hecho ajeno se interponga entre decisión y efecto.
    fn record_turn_and_human(&self, events: Vec<TurnEvent>, kind: &str, detail: &str) {
        let mut evidence = self.evidence.lock().unwrap();
        for event in &events {
            let (ekind, edetail) = event.to_fact();
            let _ = evidence.record(Source::Supervisor, Actor::Unknown, ekind, &edetail);
        }
        let _ = evidence.record(Source::Supervisor, Actor::Operator, kind, detail);
    }

    /// Escribe un trozo tecleado por la persona en la terminal
    /// local (BEG-055), el único escritor humano designado: ningún
    /// cliente de lectura llega hasta aquí. Orden garantizado:
    /// 1. revoca cualquier arriendo delegado pendiente (activo sin
    ///    enviar o incierto sin reconciliar) en el vocabulario de
    ///    turnos, antes de que pueda producirse otro efecto
    ///    delegado —ese arriendo muere y su titular deberá conceder
    ///    otro revalidando destino, acción, revisión y primer
    ///    plano; un efecto incierto jamás se repite—;
    /// 2. revalida el grupo en primer plano en el acto: si difiere
    ///    del capturado al leer el trozo (o no se puede leer), el
    ///    trozo se cancela y no se entrega al programa nuevo;
    /// 3. solo entonces escribe en el máster.
    ///
    /// BEG-084: los tres pasos, la escritura y el registro son UNA
    /// sola transición bajo el árbitro de entrada y el candado del
    /// turno —nunca se sueltan entre la decisión y el efecto—: el
    /// árbitro se adquiere con espera acotada y prioridad local
    /// antes de revocar, y no se libera hasta haber registrado la
    /// única decisión del trozo (con su secuencia). Si la espera
    /// vence, el trozo se cancela sin tocar la PTY ni el turno y
    /// queda registrado como cancelado. Ninguna concesión ni
    /// efecto delegado puede interponerse entre la revocación y la
    /// escritura: el resultado es inequívoco.
    fn human_write(&self, bytes: &[u8], fg_at_read: Option<i32>) -> HumanOutcome {
        if matches!(self.snapshot(), SessionState::Finished(_)) {
            return HumanOutcome::Closed;
        }
        let Some(handle) = self.pty.lock().unwrap().clone() else {
            return HumanOutcome::Closed;
        };
        let Some(_guard) = self.input_arbiter.acquire_human(INPUT_WAIT) else {
            let seq = self.input_arbiter.next_human_seq();
            self.record_human(
                "human_input_cancelled",
                &format!(
                    "seq={seq} len={} reason=wait_timeout revoked_pending=false",
                    bytes.len()
                ),
            );
            return HumanOutcome::CancelledWaitTimeout;
        };
        if matches!(self.snapshot(), SessionState::Finished(_)) {
            return HumanOutcome::Closed;
        }
        let seq = self.input_arbiter.next_human_seq();
        let mut turn = self.turn.lock().unwrap();
        // 1. Intervención: lo delegado pendiente muere antes de
        // escribir (y antes del siguiente efecto delegado, que
        // encontrará la generación muerta). El candado del turno ya
        // no se suelta hasta registrar la decisión completa.
        let now = Instant::now();
        let (view, mut events) = turn.status(now, self.turn_context().0);
        let pending_generation = match &view {
            StatusView::Active { generation, .. }
            | StatusView::Uncertain { generation, .. } => Some(*generation),
            _ => None,
        };
        let mut revoked_pending = false;
        if let Some(generation) = pending_generation {
            match turn.revoke(now, generation, None) {
                Ok((_, revoke_events)) => {
                    events.extend(revoke_events);
                    revoked_pending = true;
                }
                Err(f) => events.extend(f.events),
            }
        }
        // Barrera determinista de prueba (BEG-084): en este punto la
        // decisión ya está tomada y el efecto, pendiente —exacto el
        // intercalado que el árbitro hace imposible de explotar—.
        #[cfg(test)]
        if let Some(hook) = self.human_transition_hook.lock().unwrap().clone() {
            hook();
        }
        // 2. Primer plano exacto en el acto de escribir, todavía
        // bajo árbitro y candado del turno.
        let fg_now = handle.foreground_pgrp();
        if fg_at_read.is_none() || fg_now.is_none() || fg_now != fg_at_read {
            self.record_turn_and_human(
                events,
                "human_input_cancelled",
                &format!(
                    "seq={seq} len={} reason=foreground_changed revoked_pending={revoked_pending}",
                    bytes.len()
                ),
            );
            return HumanOutcome::CancelledForeground;
        }
        let fg = fg_now.expect("comprobado arriba");
        // 3. Escritura al máster de la sesión elegida, aún sin
        // soltar árbitro ni candado: ningún efecto delegado puede
        // adelantarse a estas teclas ya decididas.
        match handle.write_input(bytes) {
            Ok(()) => {
                self.record_turn_and_human(
                    events,
                    "human_input",
                    &format!(
                        "seq={seq} len={} fg={fg} revoked_pending={revoked_pending}",
                        bytes.len()
                    ),
                );
                HumanOutcome::Written {
                    len: bytes.len(),
                    fg,
                    revoked_pending,
                }
            }
            Err(_) => {
                self.record_turn_and_human(
                    events,
                    "human_input_cancelled",
                    &format!(
                        "seq={seq} len={} reason=write_failed revoked_pending={revoked_pending}",
                        bytes.len()
                    ),
                );
                HumanOutcome::WriteFailed
            }
        }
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

    /// Anota un aviso de fin de comando (BEG-003) en la evidencia.
    /// El tick de silencio lo invoca el hilo dedicado que bloquea
    /// en `NoticeStore::await_silence_tick` (BEG-031); sin ciclo
    /// activo ese hilo no despierta nunca.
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

    /// Espera a que la cola de presión se ponga al día antes de
    /// leer pantalla/avisos/guía/turno (BEG-031): la evaluación es
    /// asíncrona desde la desactivación del lector de la PTY y
    /// esta espera conserva la lectura fresca sin reacoplar el
    /// coste de evaluar a la entrada. Con la fuente pausada no
    /// espera (lo retenido es intencional); si vence el plazo, la
    /// lectura sigue con lo disponible y queda contado.
    fn flush_pressure(&self) {
        if self.screen.is_none() {
            return;
        }
        if !self
            .pressure
            .await_drained(Duration::from_secs(2), SourceKind::Pty)
        {
            self.flush_timeouts.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Refleja en la continuidad cualquier pérdida de la cola que
    /// ya quedó aplicada en pantalla (BEG-047): desde la
    /// generación actual, todo diferencial anterior deja de servir
    /// y la marca exige instantánea hasta recuperar base fiable.
    /// Se llama tras aplicar y confirmar cada entrega; si una
    /// pérdida aún no se refleja, la marca falla cerrada
    /// (`continuity_broken` por pérdida sin reflejar).
    fn note_delivery_applied(&self) {
        let dropped = self.pressure.snapshot().dropped_overflow;
        let mut continuity = self.continuity.lock().unwrap();
        if dropped > continuity.reflected_dropped {
            continuity.reflected_dropped = dropped;
            continuity.broken_since_gen = self
                .screen
                .as_ref()
                .map(|s| s.lock().unwrap().gen());
        }
    }

    /// Acredita ante la cola la resincronización recién aplicada
    /// (BEG-081): si la pantalla procesó un RIS nuevo hasta la
    /// entrega `seq`, la época de la frontera se abre en esa
    /// secuencia. Sin RIS nuevo no acredita nada.
    fn note_resync_if_seen(&self, seq: u64, resyncs: u64) {
        let mut fresh = false;
        {
            let mut continuity = self.continuity.lock().unwrap();
            if resyncs > continuity.resync_seen {
                continuity.resync_seen = resyncs;
                fresh = true;
            }
        }
        if fresh {
            self.pressure.accredit_resync(seq);
        }
    }

    /// Cuerpo de `GET /screen` con la marca de BEG-047: si la
    /// vista ya incorpora el último cambio (`up_to_date`), cuánto
    /// queda por aplicar (`pending_apply`: pendientes + en vuelo)
    /// y si la continuidad del diferencial está rota por bytes
    /// perdidos (`continuity_broken`, con los `dropped_*` de la
    /// cola). Con la continuidad rota y base anterior a la
    /// pérdida, el diff se sirve como instantánea completa
    /// (`snapshot_required:true`): nunca un diferencial sobre
    /// bytes que faltan.
    /// Marca de continuidad de la vista (BEG-047) compartida por
    /// `GET /screen` y la guía (BEG-048): `(up_to_date,
    /// pending_apply, continuity_broken, dropped_overflow,
    /// dropped_bytes, unreflected_loss, snapshot)`. La fotografía
    /// de la cola viaja con la marca para que pantalla y frontera
    /// comparen la misma instantánea (BEG-081). Sin `since`, «base
    /// anterior a la pérdida» no aplica.
    fn continuity_view(
        &self,
        since: Option<u64>,
    ) -> (bool, u64, bool, u64, u64, bool, crate::pressure::PressureSnapshot) {
        let queue = self.pressure.snapshot();
        let (reflected, broken_since) = {
            let continuity = self.continuity.lock().unwrap();
            (continuity.reflected_dropped, continuity.broken_since_gen)
        };
        let unreflected_loss = queue.dropped_overflow > reflected;
        let broken_before = since
            .zip(broken_since)
            .map(|(s, g)| s < g)
            .unwrap_or(false);
        // BEG-081: un descarte en la época vigente tiñe la vista
        // aunque ya esté reflejado y la cola vacía (invisible o
        // no); solo una resincronización acreditada lo cierra.
        let loss_since_resync = queue.dropped_since_resync > 0;
        let continuity_broken = unreflected_loss || broken_before || loss_since_resync;
        let up_to_date = queue.pending == 0
            && queue.in_flight == 0
            && !unreflected_loss
            && !loss_since_resync;
        let pending_apply = (queue.pending + queue.in_flight) as u64;
        (
            up_to_date,
            pending_apply,
            continuity_broken,
            queue.dropped_overflow,
            queue.dropped_bytes,
            unreflected_loss,
            queue,
        )
    }

    fn screen_body(&self, since: Option<u64>) -> String {
        let Some(screen) = &self.screen else {
            return "{\"error\":\"pty_not_enabled\"}".to_string();
        };
        let (
            up_to_date,
            pending_apply,
            continuity_broken,
            dropped_overflow,
            dropped_bytes,
            unreflected_loss,
            queue,
        ) = self.continuity_view(since);
        let s = screen.lock().unwrap();
        let base = match since {
            None => render_snapshot_json(&s.snapshot()),
            Some(gen) if continuity_broken && (unreflected_loss || gen < s.gen()) => {
                render_diff_json(&Diff::Snapshot(s.snapshot()))
            }
            Some(gen) => render_diff_json(&s.diff(gen)),
        };
        // BEG-081: la misma frontera de tres cortes que congela
        // la marca, visible en la pantalla: pendientes, en vuelo,
        // aplicados y descartados (por época y acumulados), desde
        // la fotografía única de `continuity_view`.
        let terminal = format!(
            "\"terminal\":{{\"pending_bytes\":{},\"in_flight_bytes\":{},\
             \"applied_bytes\":{},\"discarded_bytes\":{},\"discarded_since_resync\":{},\
             \"resync_epoch\":{},\"coverage\":\"{}\"}}",
            queue.buffered_bytes,
            queue.in_flight_bytes,
            queue.applied_bytes,
            queue.dropped_bytes,
            queue.dropped_since_resync,
            queue.resync_epoch,
            if queue.dropped_since_resync > 0
                || queue.pending > 0
                || queue.in_flight > 0
            {
                "partial"
            } else {
                "complete"
            },
        );
        format!(
            "{{\"up_to_date\":{},\"continuity_broken\":{},\"pending_apply\":{},\
             \"dropped_overflow\":{},\"dropped_bytes\":{},{},{}",
            up_to_date,
            continuity_broken,
            pending_apply,
            dropped_overflow,
            dropped_bytes,
            terminal,
            &base[1..]
        )
    }

    /// `GET /pressure` (BEG-031): el resumen local separa espera
    /// del origen, evaluación, herramientas y modelo; declara la
    /// cola acotada, los despertares de los temporizadores propios
    /// y las pérdidas `dropped_*` de evidencia, avisos, dominio y
    /// trazas. Sin contenido de usuario, como todo este socket.
    fn pressure_summary_json(&self) -> String {
        let queue = self.pressure.snapshot();
        let evidence = self.evidence.lock().unwrap().status();
        let notice_dropped = self.notice.as_ref().map(|n| n.dropped_events()).unwrap_or(0);
        let (d_ops, d_facts, d_unattr, d_viol, d_inst) =
            self.correlation.lock().unwrap().dropped_counts();
        let otlp_dropped = self.traces.lock().unwrap().dropped_total();
        let tick_wakes = self.tick_wakes.load(Ordering::SeqCst);
        let accept_wakes = self.accept_wakes.load(Ordering::SeqCst);
        let flush_timeouts = self.flush_timeouts.load(Ordering::SeqCst);
        let base = queue.to_json();
        format!(
            "{{\"pressure\":{}}},\
             \"dropped\":{{\"evidence_facts\":{},\"evidence_bytes\":{},\"evidence_marks\":{},\
             \"notice_events\":{},\"domain_operations\":{},\"domain_facts\":{},\"domain_unattributed\":{},\
             \"domain_violations\":{},\"domain_instances\":{},\"otlp_attributes\":{},\"otlp_events\":{},\"otlp_fields\":{}}},\
             \"tickers\":[{{\"name\":\"notice-silence\",\"wakes\":{},\"blocking\":true}},\
             {{\"name\":\"accept-loop\",\"wakes\":{},\"blocking\":true}}],\
             \"flush_timeouts\":{}}}",
            &base[..base.len() - 1],
            evidence.dropped_facts,
            evidence.dropped_bytes,
            evidence.dropped_marks,
            notice_dropped,
            d_ops,
            d_facts,
            d_unattr,
            d_viol,
            d_inst,
            otlp_dropped.attributes,
            otlp_dropped.events,
            otlp_dropped.fields,
            tick_wakes,
            accept_wakes,
            flush_timeouts,
        )
    }

    /// `POST /pressure/pause|resume?source=X` (BEG-031): conmuta la
    /// fuente indicada sin reiniciar la sesión. Fuente desconocida
    /// o sin consumidor cableado: rechazo declarado (400/409),
    /// nunca una pausa fingida.
    fn pressure_set_paused(
        &self,
        target: &str,
        pause: bool,
    ) -> (u16, &'static str, String) {
        let raw = query_value(target, "source").unwrap_or("");
        let Some(source) = SourceKind::parse(raw) else {
            return (
                400,
                "Bad Request",
                "{\"error\":\"unknown_source\"}".to_string(),
            );
        };
        if !source.queued() {
            return (
                409,
                "Conflict",
                format!(
                    "{{\"error\":\"source_not_queued\",\"source\":\"{}\"}}",
                    source.as_str()
                ),
            );
        }
        if self.screen.is_none() {
            return (
                409,
                "Conflict",
                "{\"error\":\"pty_not_enabled\"}".to_string(),
            );
        }
        let changed = if pause {
            self.pressure.pause(source)
        } else {
            self.pressure.resume(source)
        };
        self.record_supervisor(
            if pause {
                "pressure_paused"
            } else {
                "pressure_resumed"
            },
            &format!("source={}", source.as_str()),
        );
        (
            200,
            "OK",
            format!(
                "{{\"source\":\"{}\",\"paused\":{},\"changed\":{}}}",
                source.as_str(),
                pause,
                changed
            ),
        )
    }

    fn freeze_mark(&self) -> crate::evidence::Mark {
        // BEG-081: la marca congela la frontera de terminal del
        // mismo instante (pendientes/aplicados/descartados); con
        // descarte en la época queda parcial para siempre.
        let fence = self.pressure.fence();
        self.evidence.lock().unwrap().mark_with_fence(&fence)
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
                        fact.kind.map(|k| k.as_str()).unwrap_or("unknown"),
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

    /// `GET /process` (BEG-028): estado básico de la sesión más
    /// la observación bajo demanda del hijo. Siempre 200: lo que
    /// no sea legible se declara dentro del JSON (instancia
    /// `unknown` o presión no disponible), nunca se inventa.

    fn process_observe_json(&self) -> String {
        let state = self.snapshot();
        let guard = self.process.lock().unwrap();
        match guard.as_ref() {
            Some(watch) => watch.observe().to_json(state),
            None => crate::process::unavailable_json(state),
        }
    }

    /// Anota la ingesta OTLP en la ventana de evidencia
    /// (BEG-029 sobre BEG-005): fuente `Otlp`, actor `Unknown`,
    /// detalle solo con conteos — jamás contenido de las trazas.
    fn record_otlp(&self, detail: &str) {
        let mut evidence = self.evidence.lock().unwrap();
        let _ = evidence.record(Source::Otlp, Actor::Unknown, "otlp_ingested", detail);
    }

    /// `POST /v1/traces` (BEG-029): cuerpo OTLP/JSON ya enmarcado
    /// por `Content-Length`. Carga mal formada = 400 sin registro;
    /// tramos inválidos individuales se descartan contados.
    fn otlp_ingest(&self, body: &[u8]) -> (u16, &'static str, String) {
        let report = {
            let mut traces = self.traces.lock().unwrap();
            traces.ingest_json(body)
        };
        match report {
            Err(()) => (400, "Bad Request", "{\"error\":\"invalid_otlp\"}".to_string()),
            Ok(report) => {
                self.record_otlp(&format!(
                    "traces={} accepted={} duplicates={} invalid={} dropped_attributes={} dropped_events={} dropped_fields={} obi_accepted={} obi_out_of_scope={}",
                    report.trace_ids.len(),
                    report.accepted,
                    report.duplicates,
                    report.invalid_dropped,
                    report.dropped.attributes,
                    report.dropped.events,
                    report.dropped.fields,
                    report.obi_accepted,
                    report.obi_out_of_scope,
                ));
                (200, "OK", report.to_json())
            }
        }
    }

    /// Vista del enlace de dominio (BEG-015) de una traza, resuelta
    /// contra el correlador: declarada sin hechos = sin resolver.
    fn domain_view_for(&self, trace_id: &str) -> Option<DomainLinkView> {
        let (instance, operation) = self.traces.lock().unwrap().domain_link(trace_id)?;
        let state = self
            .correlation
            .lock()
            .unwrap()
            .operation(&instance, &operation)
            .map(|view| view.state.as_str().to_string());
        Some(DomainLinkView {
            resolved: state.is_some(),
            state,
            instance,
            operation,
        })
    }

    /// `GET /v1/traces` (BEG-029): resúmenes por traza. La
    /// instantánea ligera de totales se copia bajo el bloqueo
    /// del almacén (BEG-064) y el JSON se renderiza fuera de él,
    /// resolviendo el dominio contra el correlador sin retener
    /// el almacén: listar ya no construye explicaciones completas
    /// ni examina pares de tramos.
    fn otlp_list(&self) -> (u16, &'static str, String) {
        let snapshot = self.traces.lock().unwrap().list_snapshot();
        let correlation = self.correlation.lock().unwrap();
        let body = snapshot.to_json(&|instance, operation| {
            correlation
                .operation(instance, operation)
                .map(|view| view.state.as_str().to_string())
        });
        (200, "OK", body)
    }

    /// `GET /v1/traces/explain?trace_id=...` (BEG-029).
    fn otlp_explain(&self, target: &str) -> (u16, &'static str, String) {
        let bad = (400, "Bad Request", "{\"error\":\"bad_request\"}".to_string());
        let Some(raw) = query_value(target, "trace_id") else {
            return bad;
        };
        if raw.len() != 32
            || !raw.bytes().all(|b| b.is_ascii_hexdigit())
            || raw.bytes().all(|b| b == b'0')
        {
            return bad;
        }
        let trace_id = raw.to_ascii_lowercase();
        let view = self.domain_view_for(&trace_id);
        // La explicación corre sobre la instantánea acotada, ya
        // fuera del bloqueo del almacén (BEG-064): el resultado
        // es el mismo y los escritores no esperan al detalle.
        let snapshot = self.traces.lock().unwrap().snapshot(&trace_id);
        match snapshot {
            Some(snapshot) => (200, "OK", explain_snapshot(&snapshot, view.as_ref()).to_json()),
            None => (
                404,
                "Not Found",
                "{\"error\":\"trace_not_found\"}".to_string(),
            ),
        }
    }

    /// `GET /v1/obi/status` (BEG-030): estado del adaptador OBI
    /// sin tocar disco ni red: declaración, detección por
    /// evidencia de entrega en ámbito, contadores y explicación
    /// del límite sin productor o sin permiso.
    fn obi_status(&self) -> (u16, &'static str, String) {
        let body = self.traces.lock().unwrap().obi_status_json();
        (200, "OK", body)
    }

    /// `GET /v1/health` (BEG-122): salud y errores de la
    /// aplicación activa como proyección explicativa sobre la
    /// situación (BEG-121), sin colectores nuevos: observación
    /// del proceso hijo bajo demanda (BEG-028, como `/process`),
    /// foto del libro de presión de cola (BEG-031), copias
    /// acotadas de las trazas saneadas (BEG-029) y contexto OBI
    /// almacenado (BEG-030). La identidad de la sesión en `serve`
    /// conoce proceso y ejecutable, pero ninguna ventana
    /// consentida: la situación lo declara
    /// `identity_unverifiable:window_id` en vez de rellenarlo.
    /// Sin contenido de red ni secretos: solo sale lo que los
    /// productores ya saneados exponen.
    fn health_explain(&self) -> (u16, &'static str, String) {
        (200, "OK", self.build_health_explanation().to_json())
    }

    /// `GET /v1/capsule` (BEG-124): cápsula de situación para
    /// agentes construida desde la misma explicación de salud
    /// que `/v1/health`, ligada a la instancia de esta sesión.
    /// Sin resúmenes del flight recorder aprobados en esta
    /// superficie: la cápsula lo declara ausente
    /// (`fragment_not_approved`), nunca lo fabrica.
    fn capsule_explain(&self) -> (u16, &'static str, String) {
        let explanation = self.build_health_explanation();
        let raw_context_bytes = explanation.to_json().len();
        let capsule = crate::capsule::build(crate::capsule::CapsuleInputs {
            health: &explanation,
            session_instance: &self.instance,
            raw_context_bytes,
            approved_evidence: None,
        });
        (200, "OK", capsule.to_json())
    }

    fn build_health_explanation(&self) -> crate::health::HealthExplanation {
        let (identity, observation) = {
            let guard = self.process.lock().unwrap();
            match guard.as_ref() {
                Some(watch) => {
                    let observed = watch.observe();
                    let process = watch.identity().clone();
                    let app_name = process
                        .exe
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .and_then(|n| n.to_str())
                        .map(str::to_string);
                    (
                        crate::process::ObservedIdentity::new(app_name, None, process),
                        Some(observed),
                    )
                }
                None => (
                    crate::process::ObservedIdentity::new(
                        None,
                        None,
                        crate::process::ProcessIdentity {
                            pid: 0,
                            start_ticks: None,
                            scope: None,
                            uid: None,
                            cwd: None,
                            exe: None,
                        },
                    ),
                    None,
                ),
            }
        };
        let queue = self.pressure.snapshot();
        let store = self.traces.lock().unwrap();
        let snapshots: Vec<crate::otlp::TraceSnapshot> = store
            .trace_ids()
            .iter()
            .filter_map(|id| store.snapshot(id))
            .collect();
        let counters = store.obi_counters();
        let attention = self.attention.snapshot();
        let explanation = crate::health::HealthExplanation::build(crate::health::HealthInputs {
            identity: &identity,
            observation: observation.as_ref(),
            queue: Some(&queue),
            traces: Some(&snapshots),
            obi: Some((store.obi_config(), &counters, crate::obi::monotonic_now_ms())),
            attention: Some(&attention),
        });
        drop(store);
        explanation
    }

    /// `POST /remote/invite?...` (BEG-036, solo socket local):
    /// crea una invitación de solo lectura ligada a (instancia,
    /// destinatario, caducidad). El token se entrega solo aquí.
    fn remote_invite_create(&self, target: &str) -> (u16, &'static str, String) {
        let bad = (400, "Bad Request", "{\"error\":\"bad_request\"}".to_string());
        let Some(raw_recipient) = query_value(target, "recipient") else {
            return bad;
        };
        let recipient = percent_decode(raw_recipient);
        if !crate::remote::valid_recipient(&recipient) {
            return bad;
        }
        let ttl_ms: u64 = if let Some(v) = query_value(target, "ttl_ms") {
            match v.parse::<u64>() {
                Ok(n) if (crate::remote::MIN_TTL_MS..=crate::remote::MAX_TTL_MS).contains(&n) => n,
                _ => return bad,
            }
        } else if let Some(v) = query_value(target, "ttl_secs") {
            match v.parse::<u64>() {
                Ok(n) if (1..=86_400).contains(&n) => n * 1000,
                _ => return bad,
            }
        } else {
            crate::remote::DEFAULT_TTL_MS
        };
        let body = self
            .remote
            .lock()
            .unwrap()
            .create_json(&recipient, ttl_ms);
        // BEG-109: almacén lleno de activas — rechazo declarado,
        // sin crear nada ni dejar indicador de creada en evidencia.
        if body.starts_with("{\"error\"") {
            return (409, "Conflict", body);
        }
        // Indicador en evidencia: destinatario sí, token jamás.
        self.record_supervisor(
            "remote_invite_created",
            &format!("recipient={recipient} access=read_only"),
        );
        (200, "OK", body)
    }

    /// `GET /remote/invites` (BEG-036): indicador visible local de
    /// destinatarios con invitación; nunca incluye tokens.
    fn remote_invites(&self) -> (u16, &'static str, String) {
        (200, "OK", self.remote.lock().unwrap().list_json())
    }

    /// `DELETE /remote/invite?recipient=ID|?token=` (BEG-036):
    /// revoca al instante de ese destinatario. Exactamente uno de
    /// los dos parámetros; ninguno activo = 404 declarado.
    fn remote_invite_revoke(&self, target: &str) -> (u16, &'static str, String) {
        let bad = (400, "Bad Request", "{\"error\":\"bad_request\"}".to_string());
        let recipient = query_value(target, "recipient").map(percent_decode);
        let token = query_value(target, "token").map(percent_decode);
        let revoked = match (&recipient, &token) {
            (Some(r), None) => {
                if !crate::remote::valid_recipient(r) {
                    return bad;
                }
                self.remote.lock().unwrap().revoke_recipient(r)
            }
            (None, Some(t)) => {
                if !crate::remote::valid_token_format(t) {
                    return bad;
                }
                self.remote.lock().unwrap().revoke_token(t)
            }
            _ => return bad,
        };
        if revoked {
            let who = recipient.as_deref().unwrap_or("token");
            self.record_supervisor(
                "remote_invite_revoked",
                &format!("recipient={who} access=read_only"),
            );
            let key = if recipient.is_some() {
                format!("\"recipient\":\"{}\"", recipient.unwrap())
            } else {
                "\"by\":\"token\"".to_string()
            };
            (200, "OK", format!("{{\"revoked\":true,{key}}}"))
        } else {
            (
                404,
                "Not Found",
                "{\"error\":\"invite_not_found\"}".to_string(),
            )
        }
    }

    /// `POST /remote/validate?...` (BEG-036): revalidación del
    /// proxy remoto en cada petición. Una denegación se anota con
    /// el destinatario declarado (sin token); un acierto no genera
    /// hecho por petición.
    fn remote_validate(&self, target: &str) -> (u16, &'static str, String) {
        let bad = (400, "Bad Request", "{\"error\":\"bad_request\"}".to_string());
        let (Some(raw_r), Some(raw_t)) =
            (query_value(target, "recipient"), query_value(target, "token"))
        else {
            return bad;
        };
        let recipient = percent_decode(raw_r);
        let token = percent_decode(raw_t);
        if !crate::remote::valid_recipient(&recipient) || !crate::remote::valid_token_format(&token)
        {
            return bad;
        }
        let (status, body) = self.remote.lock().unwrap().validate_json(&recipient, &token);
        if status != 200 {
            let reason = crate::remote::json_str_value(&body, "error")
                .unwrap_or_else(|| "invite_invalid".to_string());
            self.record_supervisor(
                "remote_invite_denied",
                &format!("recipient={recipient} reason={reason}"),
            );
        }
        (status, if status == 200 { "OK" } else { "Forbidden" }, body)
    }

    fn is_revoked(&self) -> bool {
        self.state.lock().unwrap().revoked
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

    /// Líneas y sello de generación de la misma instantánea
    /// (BEG-087): la guía liga su marca a la generación para no
    /// acreditar lo restaurado tras un cambio de pantalla.
    fn guide_lines_stamp(&self) -> (Vec<String>, ScreenStamp) {
        match &self.screen {
            Some(screen) => {
                let snap = screen.lock().unwrap().snapshot();
                (snap.lines.clone(), ScreenStamp::from_snapshot(&snap))
            }
            None => (Vec::new(), ScreenStamp::ZERO),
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
        let mut machine =
            Guide::new(journey, expected_dir).map_err(|e| GuideError::BadRequest(e.as_str()))?;
        // BEG-048: la marca del primer paso se fija con la pantalla
        // y la cabeza de avisos de este instante; el texto que ya
        // estaba en pantalla no resuelve la primera orden.
        let (prime_lines, prime_stamp) = self.guide_lines_stamp();
        let prime_cursor = self.notice.as_ref().map(|s| s.head()).unwrap_or(0);
        machine.prime_at(&prime_lines, prime_cursor, prime_stamp);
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
        let (lines, stamp) = self.guide_lines_stamp();
        // BEG-047 reutilizado, sin duplicar: si la entrega aún no
        // se aplicó, la guía no avanza sobre esa vista.
        let (up_to_date, pending_apply, ..) = self.continuity_view(None);
        let freshness = ScreenFreshness {
            up_to_date,
            pending_apply,
        };
        Ok(guide
            .evaluate_at(&lines, &events, next_cursor, freshness, stamp)
            .to_json())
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

    /// Crea el recorrido UAT (BEG-008) y devuelve su primera vista
    /// evaluada. Un recorrido vivo no se reinicia por accidente:
    /// solo se sustituye en estado terminal, como la guía.
    fn uat_start(&self, target: &str) -> Result<String, UatError> {
        if self.screen.is_none() {
            return Err(UatError::NotPty);
        }
        let journey = query_value(target, "journey").unwrap_or("");
        let expected_dir = query_value(target, "expected_dir").map(percent_decode);
        let channel = match query_value(target, "channel") {
            None => Channel::Operator,
            Some(v) => Channel::parse(v).ok_or(UatError::BadRequest("invalid_channel"))?,
        };
        let silent = match query_value(target, "silent") {
            None | Some("false") | Some("0") => false,
            Some("true") | Some("1") => true,
            Some(_) => return Err(UatError::BadRequest("invalid_silent")),
        };
        let min_evidence = match query_value(target, "evidence") {
            None => vec![EvidenceKind::Screen],
            Some(v) => {
                parse_evidence_list(&percent_decode(v))
                    .map_err(|_| UatError::BadRequest("invalid_evidence"))?
            }
        };
        let machine = UatRun::new(
            journey,
            expected_dir,
            CaseOptions {
                channel,
                min_evidence,
                silent,
            },
        )
        .map_err(|e| UatError::BadRequest(e.as_str()))?;
        {
            let mut slot = self.uat.lock().unwrap();
            if let Some(existing) = slot.as_ref() {
                if !existing.restartable() {
                    return Err(UatError::AlreadyActive);
                }
            }
            *slot = Some(machine);
        }
        self.record_supervisor(
            "uat_started",
            &format!("channel={} silent={silent}", channel.as_str()),
        );
        self.uat_get()
    }

    /// Incorpora TODOS los eventos pendientes al recorrido: la
    /// guía acredita como máximo un paso por evaluación, así que
    /// se reevalúa con la misma pantalla hasta que ningún paso
    /// nuevo se acredita. La petición de ayuda lo usa antes de
    /// congelar el corte, para que este no dependa de que alguien
    /// haya leído antes `/uat` o `/uat/report` (BEG-041, AC#1);
    /// el informe y los hallazgos lo usan para que la primera
    /// lectura ya refleje todo lo ocurrido.
    fn uat_evaluate_all(&self, run: &mut UatRun) {
        let (events, next_cursor) = self.guide_events(run.cursor());
        let lines = self.guide_lines();
        let mut view = run.evaluate(&lines, &events, next_cursor);
        let mut accredited = view.records.len();
        for _ in 0..run.case().steps.len() {
            if view.status == "completed" || view.status == "abandoned" {
                break;
            }
            let cursor = run.cursor();
            view = run.evaluate(&lines, &[], cursor);
            if view.records.len() == accredited {
                break;
            }
            accredited = view.records.len();
        }
    }

    /// Evalúa el recorrido contra pantalla y avisos (como la guía)
    /// y devuelve la vista con el registro de atribución.
    fn uat_get(&self) -> Result<String, UatError> {
        if self.screen.is_none() {
            return Err(UatError::NotPty);
        }
        let mut slot = self.uat.lock().unwrap();
        let Some(run) = slot.as_mut() else {
            return Err(UatError::NotStarted);
        };
        let (events, next_cursor) = self.guide_events(run.cursor());
        let lines = self.guide_lines();
        Ok(run.evaluate(&lines, &events, next_cursor).to_json())
    }

    /// Pide ayuda (`assisted`/`delegated`): incorpora antes todos
    /// los eventos pendientes, congela el tramo autónomo y emite
    /// la pista o registra la petición delegada (BEG-041: pedir
    /// delegación no ejecuta ni acredita nada), salvo en silencio,
    /// donde no se emite nada y el bloqueo queda registrado.
    fn uat_help(&self, target: &str) -> Result<String, UatError> {
        if self.screen.is_none() {
            return Err(UatError::NotPty);
        }
        let kind = HelpKind::parse(query_value(target, "kind").unwrap_or(""))
            .ok_or(UatError::BadRequest("invalid_help_kind"))?;
        let outcome = {
            let mut slot = self.uat.lock().unwrap();
            let Some(run) = slot.as_mut() else {
                return Err(UatError::NotStarted);
            };
            self.uat_evaluate_all(run);
            match run.request_help(kind) {
                Some(outcome) => outcome,
                None => return Err(UatError::Finished),
            }
        };
        self.record_supervisor(
            "uat_help",
            &format!(
                "kind={} emitted={}",
                outcome.kind.as_str(),
                outcome.emitted
            ),
        );
        Ok(outcome.view.to_json())
    }

    /// Incorpora todo lo pendiente y devuelve el informe por
    /// canal, con el tramo autónomo inicial conservado (BEG-008,
    /// AC#3; BEG-041: la primera lectura ya incluye el corte y
    /// repetirla no reatribuye lo acreditado).
    fn uat_report(&self) -> Result<String, UatError> {
        if self.screen.is_none() {
            return Err(UatError::NotPty);
        }
        let mut slot = self.uat.lock().unwrap();
        let Some(run) = slot.as_mut() else {
            return Err(UatError::NotStarted);
        };
        self.uat_evaluate_all(run);
        Ok(run.report().to_json())
    }

    /// `app_version=` declarado por quien revisa (BEG-053, AC#3):
    /// la versión de la aplicación observada, distinta de la de
    /// Begira. Vacío o ausente: sin declarar (`null`).
    fn findings_app_version(target: &str) -> Option<String> {
        query_value(target, "app_version")
            .map(|v| percent_decode(v))
            .filter(|v| !v.is_empty())
    }

    /// Previsualiza el hallazgo de un paso (BEG-025, AC#1): incorpora
    /// lo pendiente como el informe y compone paso, canal,
    /// build, criterio, hechos, hipótesis pendientes y reproducción.
    /// Nunca incluye líneas de pantalla: solo su conteo. Sin PTY o
    /// sin recorrido UAT iniciado: 409 declarado.
    ///
    /// BEG-053: la respuesta emite la revisión efímera del conjunto
    /// revisado; el guardado solo acepta ese conjunto.
    fn findings_preview(&self, target: &str) -> Result<String, FindingHttpError> {
        if self.screen.is_none() {
            return Err(FindingHttpError::NotPty);
        }
        let step = query_value(target, "step").map(percent_decode);
        let app_version = Self::findings_app_version(target);
        let report = {
            let mut slot = self.uat.lock().unwrap();
            let Some(run) = slot.as_mut() else {
                return Err(FindingHttpError::UatNotStarted);
            };
            self.uat_evaluate_all(run);
            run.report()
        };
        let marks = {
            let evidence = self.evidence.lock().unwrap();
            summarize_marks(evidence.marks().into_iter())
        };
        let pantalla_lines = self.guide_lines();
        build_preview(
            &report,
            step.as_deref(),
            BUILD,
            app_version.as_deref(),
            &marks,
            &pantalla_lines,
        )
        .map(|p| p.to_json())
        .map_err(|e| FindingHttpError::BadRequest(e.as_str()))
    }

    /// Guarda un hallazgo local (BEG-025, AC#2): exige la lista
    /// explícita `fragments=`; sin ella (o vacía/desconocida) no se
    /// persiste nada. Solo entran los fragmentos elegidos; la
    /// pantalla, solo si `pantalla` fue elegida. La respuesta resume
    /// la elección, nunca vuelca contenido guardado.
    ///
    /// BEG-053: exige además `revision=` con la revisión efímera de
    /// la vista previa aprobada. El contenido se recompone en el
    /// instante de guardar y su revisión debe coincidir con la
    /// aprobada: si la pantalla (o los hechos, o las marcas, o la
    /// versión declarada) cambió entre ambas operaciones, el
    /// guardado se rechaza con 409 `preview_stale` y no persiste
    /// nada — la confirmación nunca ampara un conjunto distinto.
    fn findings_save(&self, target: &str) -> Result<String, FindingHttpError> {
        if self.screen.is_none() {
            return Err(FindingHttpError::NotPty);
        }
        let Some(raw_fragments) = query_value(target, "fragments") else {
            return Err(FindingHttpError::BadRequest(
                "explicit_fragment_choice_required",
            ));
        };
        let authorized = parse_fragment_list(&percent_decode(raw_fragments))
            .map_err(|_| FindingHttpError::BadRequest("invalid_fragments"))?;
        let Some(revision) = query_value(target, "revision").map(percent_decode) else {
            return Err(FindingHttpError::BadRequest(
                "preview_revision_required",
            ));
        };
        if !valid_revision_format(&revision) {
            return Err(FindingHttpError::BadRequest("invalid_preview_revision"));
        }
        let step = query_value(target, "step").map(percent_decode);
        let app_version = Self::findings_app_version(target);
        let report = {
            let mut slot = self.uat.lock().unwrap();
            let Some(run) = slot.as_mut() else {
                return Err(FindingHttpError::UatNotStarted);
            };
            self.uat_evaluate_all(run);
            run.report()
        };
        let marks = {
            let evidence = self.evidence.lock().unwrap();
            summarize_marks(evidence.marks().into_iter())
        };
        let pantalla_lineas = self.guide_lines();
        let preview = build_preview(
            &report,
            step.as_deref(),
            BUILD,
            app_version.as_deref(),
            &marks,
            &pantalla_lineas,
        )
        .map_err(|e| FindingHttpError::BadRequest(e.as_str()))?;
        if preview.revision != revision {
            return Err(FindingHttpError::PreviewStale);
        }
        let finding = assemble_finding(
            &preview,
            &authorized,
            &self.instance,
            &marks,
            &pantalla_lineas,
            SystemClock.now_ms(),
        )
        .map_err(FindingHttpError::Store)?;
        self.findings.save(&finding).map_err(FindingHttpError::Store)?;
        let fragment_names: Vec<&str> = finding
            .authorized_fragments
            .iter()
            .map(|f| f.as_str())
            .collect();
        self.record_supervisor(
            "finding_saved",
            &format!(
                "fragments={} pantalla_autorizada={}",
                fragment_names.join(","),
                finding.con_pantalla_autorizada()
            ),
        );
        let app_version_json = match &finding.app_version {
            Some(v) => crate::evidence::json_string(v),
            None => "null".to_string(),
        };
        Ok(format!(
            "{{\"saved\":true,\"id\":{},\"build\":{},\"begira_version\":{},\"app_version\":{},\"revision\":{},\"step_id\":{},\"channel\":{},\"created_at_ms\":{},\"authorized_fragments\":{},\"omitted_fragments\":{},\"pantalla_lineas_no_guardadas\":{}}}",
            crate::evidence::json_string(&finding.id),
            crate::evidence::json_string(&finding.build),
            crate::evidence::json_string(&finding.build),
            app_version_json,
            crate::evidence::json_string(&preview.revision),
            crate::evidence::json_string(&finding.step_id),
            crate::evidence::json_string(&finding.channel),
            finding.created_at_ms,
            fragments_json(&finding.authorized_fragments),
            fragments_json(&finding.omitted_fragments),
            finding.pantalla_lineas_no_guardadas,
        ))
    }

    /// Lista los hallazgos locales (resúmenes sin contenido).
    /// No exige PTY: funciona tras reiniciar el supervisor.
    fn findings_list(&self) -> Result<String, FindingHttpError> {
        let (findings, corrupt) = self.findings.load_all().map_err(FindingHttpError::Store)?;
        let items: Vec<String> = findings.iter().map(|f| f.summary_json()).collect();
        Ok(format!(
            "{{\"findings\":[{}],\"count\":{},\"corrupt_files\":{}}}",
            items.join(","),
            findings.len(),
            corrupt
        ))
    }

    fn finding_by_id(&self, target: &str) -> Result<crate::findings::SavedFinding, FindingHttpError> {
        let Some(raw_id) = query_value(target, "id") else {
            return Err(FindingHttpError::BadRequest("missing_finding_id"));
        };
        let id = percent_decode(raw_id);
        if !crate::findings::valid_finding_id(&id) {
            return Err(FindingHttpError::BadRequest("invalid_finding_id"));
        }
        self.findings.get(&id).map_err(|e| match e {
            FindingError::NotFound(_) => FindingHttpError::NotFound,
            other => FindingHttpError::Store(other),
        })
    }

    /// Recupera un hallazgo guardado por identidad (sin PTY).
    fn findings_item(&self, target: &str) -> Result<String, FindingHttpError> {
        Ok(self.finding_by_id(target)?.to_json())
    }

    /// Exporta el informe local (JSON o Markdown, BEG-025, AC#3):
    /// identidad y procedencia, fragmentos no autorizados omitidos,
    /// y ninguna publicación. Sin PTY: lee el almacén local.
    ///
    /// BEG-108: `format=procedencia` no devuelve el informe sino
    /// el veredicto de procedencia **por separado**, calculado
    /// sobre el artefacto tal cual está persistido (sin derivar
    /// ejes ausentes) y sin tocar su fichero (AC3); un hallazgo
    /// con la procedencia rota se declara `invalida` con
    /// motivos en vez de fallar como corrupto genérico.
    fn findings_export(&self, target: &str) -> Result<String, FindingHttpError> {
        let format = query_value(target, "format").unwrap_or("json");
        if format == "procedencia" {
            let Some(raw_id) = query_value(target, "id") else {
                return Err(FindingHttpError::BadRequest("missing_finding_id"));
            };
            let id = percent_decode(raw_id);
            if !crate::findings::valid_finding_id(&id) {
                return Err(FindingHttpError::BadRequest("invalid_finding_id"));
            }
            let text = self.findings.read_artefact(&id).map_err(|e| match e {
                FindingError::NotFound(_) => FindingHttpError::NotFound,
                other => FindingHttpError::Store(other),
            })?;
            return Ok(crate::findings::validate_provenance_json(&text).to_json());
        }
        if format != "json" && format != "md" {
            return Err(FindingHttpError::BadRequest("invalid_format"));
        }
        let finding = self.finding_by_id(target)?;
        if format == "md" {
            Ok(finding.to_markdown())
        } else {
            Ok(finding.to_json())
        }
    }

    /// Borra un hallazgo local sin tocar los demás (sin PTY).
    fn findings_delete(&self, target: &str) -> Result<String, FindingHttpError> {
        let Some(raw_id) = query_value(target, "id") else {
            return Err(FindingHttpError::BadRequest("missing_finding_id"));
        };
        let id = percent_decode(raw_id);
        if !crate::findings::valid_finding_id(&id) {
            return Err(FindingHttpError::BadRequest("invalid_finding_id"));
        }
        let deleted = self.findings.delete(&id).map_err(FindingHttpError::Store)?;
        if !deleted {
            return Err(FindingHttpError::NotFound);
        }
        self.record_supervisor("finding_deleted", "deleted=true");
        Ok(format!(
            "{{\"deleted\":true,\"id\":{}}}",
            crate::evidence::json_string(&id)
        ))
    }
}

/// Resultado de escribir un trozo tecleado por la persona
/// (BEG-055): escrito tal cual, cancelado por cambio de primer
/// plano, fallo de escritura al máster o sesión ya cerrada.
/// BEG-084 añade la cancelación por espera vencida del árbitro:
/// ni la PTY ni el turno se tocaron.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HumanOutcome {
    Written {
        len: usize,
        fg: i32,
        revoked_pending: bool,
    },
    CancelledForeground,
    CancelledWaitTimeout,
    WriteFailed,
    Closed,
}

/// Bucle del escritor humano designado (BEG-055): lee trozos del
/// `reader` propio del proceso (su stdin cuando es una terminal;
/// en las pruebas, un par de socket desechable) y los entrega a
/// [`Inner::human_write`], que revoca lo delegado pendiente y
/// revalida el primer plano antes de escribir. Termina al EOF del
/// lector, al terminar la sesión o al revocarla; un trozo cancelado
/// por cambio de programa no detiene el bucle (la persona sigue
/// tecleando, ya sobre el programa nuevo). Nunca recibe de cliente
/// alguno: no hay ruta hacia este bucle.
fn human_input_loop<R: Read>(inner: Arc<Inner>, mut reader: R) {
    let mut buf = [0u8; 256];
    loop {
        if matches!(inner.snapshot(), SessionState::Finished(_)) || inner.is_revoked() {
            break;
        }
        match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let fg_at_read = inner
                    .pty
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|h| h.foreground_pgrp());
                match inner.human_write(&buf[..n], fg_at_read) {
                    HumanOutcome::Closed => break,
                    _ => {}
                }
            }
        }
    }
}

/// Cuenta el manejador activo en el estado compartido (BEG-065) y,
/// al salir de ámbito, lo descuenta avisando al ciclo de vida en el
/// `Condvar`: el drenaje tras revocar se responde por disponibilidad.
struct ActiveGuard(Arc<Inner>);
impl ActiveGuard {
    fn new(inner: Arc<Inner>) -> Self {
        inner.state.lock().unwrap().handlers += 1;
        Self(inner)
    }
}
impl Drop for ActiveGuard {
    fn drop(&mut self) {
        let mut s = self.0.state.lock().unwrap();
        s.handlers = s.handlers.saturating_sub(1);
        self.0.cond.notify_all();
    }
}

/// Decisión del ciclo de vida (BEG-065), pura para poder probarla
/// con instantes controlados: salir si la retención ya venció o si
/// se revocó y no quedan manejadores. Devuelve también el próximo
/// vencimiento que vigilar (fin de la retención), si lo hay.
fn lifecycle_decision(
    finished_at: Option<Instant>,
    revoked: bool,
    handlers: usize,
    now: Instant,
    retain: Duration,
) -> (bool, Option<Instant>) {
    if let Some(finished) = finished_at {
        let deadline = finished + retain;
        if now >= deadline {
            return (true, None);
        }
        return (revoked && handlers == 0, Some(deadline));
    }
    (revoked && handlers == 0, None)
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
    obi_config: crate::obi::ObiConfig,
    findings_dir: &Path,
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
    // BEG-065: el oyente es bloqueante y lo acepta un hilo dedicado
    // que duerme en `accept()` sin temporizador; el ciclo de vida
    // (abajo) espera en el `Condvar` de `Inner`. La carrera de
    // arranque de `begira run` que frenó este cambio en BEG-031 la
    // cubre ahora la ventana de adjunción declarada
    // ([`STARTUP_ATTACH_GRACE`]), no un retraso accidental de sondeo.

    let screen_arc: Option<Arc<Mutex<Screen>>> = pty_size
        .map(|(cols, rows)| Arc::new(Mutex::new(Screen::new(cols as usize, rows as usize))));
    let notice_arc: Option<Arc<NoticeStore>> =
        pty_size.map(|_| Arc::new(NoticeStore::new(notice_config)));
    let instance_id = InstanceId::generate();
    let inner = Arc::new(Inner {
        state: Mutex::new(Shared {
            outcome: None,
            finished_at: None,
            revoked: false,
            started_at: Instant::now(),
            handlers: 0,
            wait_attached: false,
            accept_failed: false,
        }),
        cond: Condvar::new(),
        evidence: Mutex::new(EvidenceWindow::new(
            WindowConfig::default(),
            instance_id.clone(),
            SystemClock,
        )),
        screen: screen_arc.clone(),
        pty: Mutex::new(None),
        notice: notice_arc.clone(),
        guide: Mutex::new(None),
        uat: Mutex::new(None),
        // BEG-025: el almacén local se abre sobre el directorio de
        // datos fijado al arrancar; los hallazgos guardados por una
        // ejecución anterior son recuperables desde el primer uso.
        findings: FindingStore::new(findings_dir.to_path_buf()),
        instance: instance_id.to_string(),
        correlation: Mutex::new(Correlator::new()),
        // BEG-030: el ámbito OBI declarado al arrancar acota qué
        // mediciones del productor separado se conservan.
        traces: Mutex::new(TraceStore::new_with_obi(obi_config)),
        // El destino del turno es esta sesión (BEG-022): la misma
        // instancia que identifica sus hechos de evidencia.
        turn: Mutex::new(TurnManager::new(instance_id.to_string())),
        process: Mutex::new(None),
        // BEG-036: las invitaciones nacen ligadas a esta instancia
        // (la misma que identifica la evidencia y el turno).
        remote: Mutex::new(crate::remote::InvitationStore::new(
            instance_id.to_string(),
        )),
        pressure: Arc::new(PressureQueue::new()),
        attention: Arc::new(crate::attention::AttentionBudget::with_defaults()),
        tick_wakes: AtomicUsize::new(0),
        flush_timeouts: AtomicUsize::new(0),
        accept_wakes: AtomicUsize::new(0),
        continuity: Mutex::new(Continuity::default()),
        input_arbiter: InputArbiter::new(),
        #[cfg(test)]
        human_transition_hook: Mutex::new(None),
    });

    // Antes de lanzar al hijo: `session_started` es siempre el primer
    // hecho (seq 1), incluso si el comando termina al instante.
    inner.record_supervisor("session_started", "state=running");

    if let Some((cols, rows)) = pty_size {
        let screen_sink = screen_arc.clone().expect("screen creado arriba");
        let pressure_sink = Arc::clone(&inner.pressure);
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
            // BEG-031: la evaluación (pantalla + avisos) sale de
            // este lector a la cola de presión. Ofrecer nunca
            // bloquea y agrupa trozos repetidos del mismo flujo;
            // un descarte por saturación queda contado en la cola.
            let _ = pressure_sink.offer(
                SourceKind::Pty,
                "pty-stream",
                bytes.to_vec(),
                Coalesce::Append,
            );
        })?;
        // Consumidor-evaluador local (BEG-031): bloquea en la cola
        // sin temporizador en reposo, alimenta pantalla y avisos
        // y registra la evaluación medida. Muere al cerrarse la
        // cola al salir `run` (o con el proceso).
        let consumer_inner = Arc::clone(&inner);
        std::thread::spawn(move || {
            while let Some(delivery) = consumer_inner.pressure.take_next(None) {
                let started = Instant::now();
                let resyncs = {
                    let mut screen = screen_sink.lock().unwrap();
                    screen.feed_bytes(&delivery.payload);
                    screen.resync_count()
                };
                consumer_inner.notice_feed(&delivery.payload);
                // BEG-047: retirada ≠ aplicada. Solo tras alimentar
                // pantalla y avisos se confirma la entrega; hasta
                // el `ack` el vaciado no se declara completo y la
                // marca no se dice actualizada. La evaluación se
                // registra y cualquier pérdida ya aplicada queda
                // reflejada en la continuidad de la marca.
                consumer_inner.pressure.ack(delivery.seq);
                consumer_inner.pressure.record_eval(started.elapsed());
                // BEG-081: un RIS recién aplicado abre época íntegra.
                consumer_inner.note_resync_if_seen(delivery.seq, resyncs);
                consumer_inner.note_delivery_applied();
            }
        });
        // Silencio (BEG-003+BEG-031): este hilo bloquea hasta que
        // el silencio venza de verdad (`await_silence_tick` duerme
        // en el Condvar de avisos sin plazo si no hay ciclo); cada
        // evaluación de tick hecha se cuenta en el resumen.
        let tick_inner = Arc::clone(&inner);
        std::thread::spawn(move || {
            let Some(store) = tick_inner.notice.clone() else {
                return;
            };
            while let Some(emitted) = store.await_silence_tick() {
                tick_inner.tick_wakes.fetch_add(1, Ordering::SeqCst);
                for ev in &emitted {
                    tick_inner.record_notice_event(ev);
                }
            }
        });
        // Identidad del hijo (BEG-028/BEG-120) antes de que el
        // hilo de espera pueda reaparlo: `(pid, arranque,
        // ámbito, uid, cwd, exe)`.
        let child_pid = handle.pid();
        *inner.process.lock().unwrap() =
            Some(crate::process::ProcessWatch::system(child_pid as u32));
        let handle_arc = Arc::new(handle);
        *inner.pty.lock().unwrap() = Some(Arc::clone(&handle_arc));
        let waiter_inner = Arc::clone(&inner);
        std::thread::spawn(move || {
            let outcome = handle_arc.wait();
            waiter_inner.finish(outcome);
        });
        // BEG-055: escritor humano designado. Solo si el stdin propio
        // de este proceso es una terminal (la persona ante `begira
        // run --pty` o ante un `serve` directo en su terminal): el
        // hilo lee de ahí —jamás del socket— y cada trozo revoca lo
        // delegado pendiente antes de escribir a esta misma PTY. Con
        // stdin no terminal (tuberías, pruebas) no se lee nada.
        if crate::pty::is_terminal(0) {
            let human_inner = Arc::clone(&inner);
            std::thread::spawn(move || {
                human_input_loop(human_inner, std::io::stdin());
            });
        }
    } else {
        // Hijo: stdin nulo siempre; su salida va a la terminal heredada.
        let mut child = Command::new(&cmd[0])
            .args(&cmd[1..])
            .stdin(Stdio::null())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .spawn()?;
        // Identidad del hijo (BEG-028) nada más lanzarlo, antes
        // de entregarlo al hilo que lo espera y reapa.
        *inner.process.lock().unwrap() = Some(crate::process::ProcessWatch::system(child.id()));
        let waiter_inner = Arc::clone(&inner);
        std::thread::spawn(move || {
            let outcome = match child.wait() {
                Ok(status) => Outcome::from_exit_status(&status),
                Err(_) => Outcome::ExitCode(-1),
            };
            waiter_inner.finish(outcome);
        });
    }

    // Hilo de aceptación bloqueante (BEG-065): duerme en `accept()`
    // sin temporizador y solo despierta con una conexión real, que
    // cuenta en `accept_wakes`. Al salir `run` el proceso termina y
    // este hilo muere con él (en pruebas en proceso queda dormido
    // en `accept()`, como el consumidor de la cola). Un error no
    // interrumpido se declara en el estado y despierta al ciclo de
    // vida, que devuelve el error como el bucle anterior.
    let listener = Arc::new(listener);
    {
        let accept_inner = Arc::clone(&inner);
        let accept_socket = socket.to_path_buf();
        std::thread::spawn(move || loop {
            match listener.accept() {
                Ok((stream, _)) => {
                    accept_inner.accept_wakes.fetch_add(1, Ordering::SeqCst);
                    let handler_inner = Arc::clone(&accept_inner);
                    let handler_socket = accept_socket.clone();
                    std::thread::spawn(move || {
                        let _guard = ActiveGuard::new(handler_inner.clone());
                        handle_connection(stream, &handler_inner, &handler_socket);
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => {
                    let mut s = accept_inner.state.lock().unwrap();
                    s.accept_failed = true;
                    accept_inner.cond.notify_all();
                    return;
                }
            }
        });
    }

    // Ciclo de vida por disponibilidad (BEG-065): duerme en el
    // `Condvar` hasta que el estado cambie (fin, revocación,
    // drenaje de manejadores, adjunción) o venza la retención; sin
    // despertares periódicos. Recomputa la decisión tras cada aviso.
    let mut s = inner.state.lock().unwrap();
    let accept_failed = loop {
        if s.accept_failed {
            break true;
        }
        let now = Instant::now();
        let (exit, wake_at) = lifecycle_decision(s.finished_at, s.revoked, s.handlers, now, retain);
        if exit {
            break false;
        }
        match wake_at {
            Some(deadline) if deadline > now => {
                s = inner.cond.wait_timeout(s, deadline - now).unwrap().0;
            }
            Some(_) => {}
            None => {
                s = inner.cond.wait(s).unwrap();
            }
        }
    };
    drop(s);
    if accept_failed {
        inner.pressure.close();
        let _ = std::fs::remove_file(socket);
        return Err(std::io::Error::other(
            "la aceptación del socket terminó por error",
        ));
    }
    // El consumidor de la cola despierta y sale (BEG-031).
    inner.pressure.close();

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
    // BEG-029: único cuerpo que se lee — el de `POST /v1/traces`,
    // enmarcado por Content-Length (las cabeceras solo dan la
    // longitud; nunca se conservan). Tope: MAX_BODY_BYTES.
    let body: Vec<u8> =
        if req.route() == Some(Route::Traces) && req.method == "POST" {
            match content_length(&head) {
                Some(len) if len <= MAX_BODY_BYTES => {
                    let mut buf = vec![0u8; len];
                    if stream.read_exact(&mut buf).is_err() {
                        let _ = stream.write_all(&render_http_response(
                            400,
                            "Bad Request",
                            "{\"error\":\"bad_request\"}",
                        ));
                        return;
                    }
                    buf
                }
                Some(_) => {
                    let _ = stream.write_all(&render_http_response(
                        413,
                        "Payload Too Large",
                        "{\"error\":\"payload_too_large\"}",
                    ));
                    return;
                }
                None => {
                    let _ = stream.write_all(&render_http_response(
                        400,
                        "Bad Request",
                        "{\"error\":\"bad_request\"}",
                    ));
                    return;
                }
            }
        } else {
            Vec::new()
        };
    let _ = respond(&mut stream, inner, socket, &req, timeout, since, dims, &body);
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
    body: &[u8],
) -> std::io::Result<()> {
    // La exportación Markdown de hallazgos (BEG-025) es el único
    // cuerpo que no es JSON en este socket.
    let content_type = if matches!(req.route(), Some(Route::FindingExport))
        && query_value(&req.target, "format") == Some("md")
    {
        "text/markdown"
    } else {
        "application/json"
    };
    // BEG-031: las lecturas acompañadas esperan a que la cola de
    // presión se ponga al día antes de evaluar; con la fuente
    // pausada la espera se salta a propósito (ver `flush_pressure`).
    if matches!(
        req.route(),
        // BEG-047: la marca también espera a incorporar el último
        // cambio (pantalla y avisos aplicados) antes de congelarse.
        Some(Route::Mark)
            | Some(Route::Screen)
            | Some(Route::Events)
            | Some(Route::Guide)
            | Some(Route::GuideStart)
            | Some(Route::GuideHint)
            | Some(Route::GuidePause)
            | Some(Route::GuideResume)
            | Some(Route::GuideAbandon)
            | Some(Route::Uat)
            | Some(Route::UatStart)
            | Some(Route::UatHelp)
            | Some(Route::UatReport)
            | Some(Route::FindingPreview)
            | Some(Route::Turn)
            | Some(Route::TurnGrant)
            | Some(Route::TurnEffect)
            | Some(Route::TurnReconcile)
            | Some(Route::TurnReturn)
            | Some(Route::TurnRevoke)
    ) {
        inner.flush_pressure();
    }
    let (status, reason, body) = match req.route() {
        Some(Route::Status) => (200, "OK", render_state_json(inner.snapshot())),
        Some(Route::Wait) => {
            // BEG-065: esta espera queda adjunta antes de bloquearse
            // (cierra la ventana de adjunción del arranque).
            inner.mark_wait_attached();
            let timeout = timeout_ms.map(Duration::from_millis);
            (200, "OK", render_state_json(inner.wait(timeout)))
        }
        Some(Route::Revoke) => {
            // Primero caduca la referencia (ningún cliente nuevo podrá
            // conectar) y después se confirma; el hijo no recibe señal alguna.
            // BEG-065: en el arranque, antes de desenlazar se aguarda
            // en el `Condvar` a que el primer plano adjunte su espera
            // o venza la ventana declarada; después, al instante.
            inner.revoke();
            inner.await_startup_attach(inner.startup_attach_deadline());
            let _ = std::fs::remove_file(socket);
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
        Some(Route::Traces) if req.method == "POST" => inner.otlp_ingest(body),
        Some(Route::Traces) => inner.otlp_list(),
        Some(Route::TraceExplain) => inner.otlp_explain(&req.target),
        Some(Route::ObiStatus) => inner.obi_status(),
        Some(Route::Health) => inner.health_explain(),
        Some(Route::Capsule) => inner.capsule_explain(),
        Some(Route::Screen) => match &inner.screen {
            None => (
                409,
                "Conflict",
                "{\"error\":\"pty_not_enabled\"}".to_string(),
            ),
            Some(_) => (200, "OK", inner.screen_body(since)),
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
        Some(Route::Uat) => uat_response(inner.uat_get()),
        Some(Route::UatStart) => uat_response(inner.uat_start(&req.target)),
        Some(Route::UatHelp) => uat_response(inner.uat_help(&req.target)),
        Some(Route::UatReport) => uat_response(inner.uat_report()),
        Some(Route::FindingPreview) => finding_response(inner.findings_preview(&req.target)),
        Some(Route::FindingSave) => finding_response(inner.findings_save(&req.target)),
        Some(Route::Findings) => finding_response(inner.findings_list()),
        Some(Route::FindingItem) if req.method == "GET" => {
            finding_response(inner.findings_item(&req.target))
        }
        Some(Route::FindingItem) => finding_response(inner.findings_delete(&req.target)),
        Some(Route::FindingExport) => finding_response(inner.findings_export(&req.target)),
        Some(Route::Turn) => inner.turn_status(),
        Some(Route::TurnGrant) => inner.turn_grant(&req.target),
        Some(Route::TurnEffect) => inner.turn_effect(&req.target),
        Some(Route::TurnReconcile) => inner.turn_reconcile(&req.target),
        Some(Route::TurnReturn) => inner.turn_return(&req.target),
        Some(Route::TurnRevoke) => inner.turn_revoke(&req.target),
        Some(Route::Process) => (200, "OK", inner.process_observe_json()),
        Some(Route::RemoteInvite) if req.method == "POST" => {
            inner.remote_invite_create(&req.target)
        }
        Some(Route::RemoteInvite) => inner.remote_invite_revoke(&req.target),
        Some(Route::RemoteInvites) => inner.remote_invites(),
        Some(Route::RemoteValidate) => inner.remote_validate(&req.target),
        Some(Route::Pressure) => (200, "OK", inner.pressure_summary_json()),
        Some(Route::PressurePause) => inner.pressure_set_paused(&req.target, true),
        Some(Route::PressureResume) => inner.pressure_set_paused(&req.target, false),
        None => (404, "Not Found", "{\"error\":\"not_found\"}".to_string()),
    };
    stream.write_all(&render_http_response_typed(status, reason, &body, content_type))?;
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

/// Traduce el resultado de una ruta `/findings*` (BEG-025) a
/// respuesta HTTP: 409 sin PTY/recorrido, 400 ante elección inválida
/// o identidad mal formada, 404 si el hallazgo no está en el
/// almacén local y 500 ante un fallo del directorio de datos.
fn finding_response(result: Result<String, FindingHttpError>) -> (u16, &'static str, String) {
    match result {
        Ok(body) => (200, "OK", body),
        Err(FindingHttpError::NotPty) => (
            409,
            "Conflict",
            "{\"error\":\"pty_not_enabled\"}".to_string(),
        ),
        Err(FindingHttpError::UatNotStarted) => (
            409,
            "Conflict",
            "{\"error\":\"uat_not_started\"}".to_string(),
        ),
        Err(FindingHttpError::PreviewStale) => (
            409,
            "Conflict",
            "{\"error\":\"preview_stale\"}".to_string(),
        ),
        Err(FindingHttpError::NotFound) => (
            404,
            "Not Found",
            "{\"error\":\"finding_not_found\"}".to_string(),
        ),
        Err(FindingHttpError::BadRequest(kind)) => {
            (400, "Bad Request", format!("{{\"error\":\"{kind}\"}}"))
        }
        Err(FindingHttpError::Store(e)) => (
            500,
            "Internal Server Error",
            format!("{{\"error\":\"{}\"}}", e.as_str()),
        ),
    }
}

/// Traduce el resultado de una ruta `/uat*` (BEG-008) a respuesta
/// HTTP, con el mismo criterio que las de la guía.
fn uat_response(result: Result<String, UatError>) -> (u16, &'static str, String) {
    match result {
        Ok(json) => (200, "OK", json),
        Err(UatError::NotPty) => (
            409,
            "Conflict",
            "{\"error\":\"pty_not_enabled\"}".to_string(),
        ),
        Err(UatError::NotStarted) => (
            409,
            "Conflict",
            "{\"error\":\"uat_not_started\"}".to_string(),
        ),
        Err(UatError::AlreadyActive) => (
            409,
            "Conflict",
            "{\"error\":\"uat_already_active\"}".to_string(),
        ),
        Err(UatError::Finished) => (
            409,
            "Conflict",
            "{\"error\":\"uat_finished\"}".to_string(),
        ),
        Err(UatError::BadRequest(kind)) => {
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
                crate::obi::ObiConfig::default(),
                &std::env::temp_dir().join("begira-test-findings-fast"),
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

    fn test_inner(tag: &str) -> Arc<Inner> {
        let instance = InstanceId::generate();
        Arc::new(Inner {
            state: Mutex::new(Shared {
                outcome: None,
                finished_at: None,
                revoked: false,
                started_at: Instant::now(),
                handlers: 0,
                wait_attached: false,
                accept_failed: false,
            }),
            cond: Condvar::new(),
            evidence: Mutex::new(EvidenceWindow::new(
                WindowConfig::default(),
                instance.clone(),
                SystemClock,
            )),
            screen: Some(Arc::new(Mutex::new(Screen::new(80, 24)))),
            pty: Mutex::new(None),
            notice: Some(Arc::new(NoticeStore::new(NoticeConfig::default()))),
            guide: Mutex::new(None),
            uat: Mutex::new(None),
            findings: FindingStore::new(
                std::env::temp_dir().join(format!("begira-beg047-{}-{tag}", std::process::id())),
            ),
            instance: instance.to_string(),
            correlation: Mutex::new(Correlator::new()),
            traces: Mutex::new(TraceStore::new_with_obi(
                crate::obi::ObiConfig::default(),
            )),
            turn: Mutex::new(TurnManager::new(instance.to_string())),
            process: Mutex::new(None),
            remote: Mutex::new(crate::remote::InvitationStore::new(instance.to_string())),
            pressure: Arc::new(PressureQueue::new()),
            attention: Arc::new(crate::attention::AttentionBudget::with_defaults()),
            tick_wakes: AtomicUsize::new(0),
            flush_timeouts: AtomicUsize::new(0),
            accept_wakes: AtomicUsize::new(0),
            continuity: Mutex::new(Continuity::default()),
            input_arbiter: InputArbiter::new(),
            human_transition_hook: Mutex::new(None),
        })
    }

    #[test]
    fn lifecycle_decision_con_instantes_controlados() {
        // BEG-065: la decisión de salir se prueba sin dormir, con
        // instantes fijados por la prueba.
        let t0 = Instant::now();
        let retain = Duration::from_secs(30);
        // En curso, sin revocar: seguir, sin próximo vencimiento.
        let (exit, wake) = lifecycle_decision(None, false, 0, t0, retain);
        assert!(!exit);
        assert_eq!(wake, None);
        // En curso con manejadores: seguir.
        let (exit, _) = lifecycle_decision(None, false, 2, t0, retain);
        assert!(!exit);
        // Terminado, retención en curso: seguir hasta el vencimiento.
        let finished = t0;
        let (exit, wake) = lifecycle_decision(Some(finished), false, 0, t0, retain);
        assert!(!exit);
        assert_eq!(wake, Some(finished + retain));
        // Terminado y retención vencida: salir aunque haya manejadores
        // (como el bucle anterior: el vencimiento manda).
        let (exit, _) = lifecycle_decision(Some(finished), false, 3, finished + retain, retain);
        assert!(exit);
        // Revocado con manejadores en vuelo: no salir hasta drenar.
        let (exit, _) = lifecycle_decision(None, true, 1, t0, retain);
        assert!(!exit);
        // Revocado y drenado: salir.
        let (exit, _) = lifecycle_decision(None, true, 0, t0, retain);
        assert!(exit);
        // Revocado y drenado antes del vencimiento: salir ya.
        let (exit, wake) = lifecycle_decision(Some(finished), true, 0, t0, retain);
        assert!(exit);
        assert_eq!(wake, Some(finished + retain));
    }

    #[test]
    fn wait_vence_a_su_plazo_sin_que_nada_termine() {
        // BEG-065: el vencimiento se conserva sin sondeo: la espera
        // vuelve por su propio plazo, no por vueltas de un bucle.
        let inner = test_inner("wait-timeout");
        let started = Instant::now();
        let state = inner.wait(Some(Duration::from_millis(60)));
        assert!(matches!(state, SessionState::Running));
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "la espera no venció a su plazo"
        );
    }

    #[test]
    fn revocar_no_libera_una_espera_en_curso() {
        // BEG-065: revocar avisa al `Condvar` pero no interrumpe la
        // espera: solo el fin (o su plazo) la libera, como siempre.
        let inner = test_inner("revoke-keeps-wait");
        let (tx, rx) = std::sync::mpsc::channel();
        let waiter = Arc::clone(&inner);
        let handle = std::thread::spawn(move || {
            let _ = tx.send(waiter.wait(None));
        });
        std::thread::sleep(Duration::from_millis(120));
        inner.revoke();
        std::thread::sleep(Duration::from_millis(120));
        assert!(
            matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)),
            "la revocación liberó una espera que seguía en curso"
        );
        inner.finish(crate::protocol::Outcome::Success);
        let state = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("la espera no despertó al terminar el hijo");
        assert!(matches!(state, SessionState::Finished(_)));
        handle.join().unwrap();
    }

    #[test]
    fn gracia_de_adjuncion_en_tres_caminos() {
        // BEG-065: la ventana de arranque responde por disponibilidad.
        // Ya adjunta: no aguarda aunque el plazo esté lejos.
        let inner = test_inner("grace-attached");
        inner.mark_wait_attached();
        let started = Instant::now();
        inner.await_startup_attach(Instant::now() + Duration::from_secs(60));
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "con espera adjunta no debía aguardar"
        );
        // Plazo ya vencido sin adjuntar: no aguarda.
        let inner = test_inner("grace-expired");
        let started = Instant::now();
        inner.await_startup_attach(Instant::now() - Duration::from_millis(1));
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "con el plazo vencido no debía aguardar"
        );
        // Se adjunta durante la espera: despierta al instante.
        let inner = test_inner("grace-arrives");
        let attacher = Arc::clone(&inner);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(60));
            attacher.mark_wait_attached();
        });
        let started = Instant::now();
        inner.await_startup_attach(Instant::now() + Duration::from_secs(60));
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "debía despertar cuando la espera se adjuntó"
        );
    }

    /// Aplica la siguiente entrega como el consumidor real
    /// (pantalla → ack → continuidad) y devuelve si había alguna.
    fn apply_next(inner: &Inner) -> bool {
        let Some(delivery) = inner.pressure.take_next(Some(Duration::from_secs(2))) else {
            return false;
        };
        let resyncs = {
            let mut screen = inner.screen.as_ref().unwrap().lock().unwrap();
            screen.feed_bytes(&delivery.payload);
            screen.resync_count()
        };
        assert!(inner.pressure.ack(delivery.seq), "la retirada se aplica una vez");
        inner.note_resync_if_seen(delivery.seq, resyncs);
        inner.note_delivery_applied();
        true
    }

    fn json_gen(body: &str) -> u64 {
        let patron = "\"gen\":";
        let pos = body.find(patron).expect("gen en la marca") + patron.len();
        let resto = &body[pos..];
        let fin = resto.find(|c: char| !c.is_ascii_digit()).unwrap_or(resto.len());
        resto[..fin].parse().expect("gen numérico")
    }

    #[test]
    fn marca_no_actualizada_con_entrega_retirada_sin_aplicar() {
        // BEG-047 AC#1: barrera controlada entre retirada y
        // aplicación (se retiene la entrega tomada sin alimentarla).
        // La marca no se declara actualizada hasta aplicar; la
        // lectura limpia posterior sí, y coincide (diff vacío).
        let inner = test_inner("barrera");
        inner.pressure.offer(
            SourceKind::Pty,
            "pty-stream",
            b"hola-047\n".to_vec(),
            Coalesce::Append,
        );
        let delivery = inner
            .pressure
            .take_next(Some(Duration::from_secs(2)))
            .expect("entrega retirada");
        let body = inner.screen_body(None);
        assert!(body.contains("\"up_to_date\":false"), "en proceso no actualizada: {body}");
        assert!(body.contains("\"pending_apply\":1"), "una en vuelo: {body}");
        assert!(!body.contains("hola-047"), "aún sin aplicar: {body}");
        // Aplicar pantalla y confirmar (los avisos siguen el mismo ack).
        inner
            .screen
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .feed_bytes(&delivery.payload);
        assert!(inner.pressure.ack(delivery.seq));
        inner.note_delivery_applied();
        let body = inner.screen_body(None);
        assert!(body.contains("\"up_to_date\":true"), "aplicada: {body}");
        assert!(body.contains("\"pending_apply\":0"), "sin pendientes: {body}");
        assert!(body.contains("hola-047"), "ya incorporada: {body}");
        let gen = json_gen(&body);
        let diff = inner.screen_body(Some(gen));
        assert!(diff.contains("\"snapshot_required\":false"), "limpia incremental: {diff}");
        assert!(diff.contains("\"up_to_date\":true"), "limpia actualizada: {diff}");
        assert!(diff.contains("\"changed\":[]"), "sin cambios tras aplicar: {diff}");
    }

    #[test]
    fn perdida_fuerza_snapshot_hasta_recuperar_base_fiable() {
        // BEG-047 AC#2 + BEG-081: desbordamiento forzado con bytes
        // perdidos. La marca refleja la continuidad rota y todo
        // diff desde la base anterior se sirve como instantánea;
        // desde la generación nueva el diferencial vuelve a ser
        // mecánicamente incremental, pero la cobertura sigue
        // parcial hasta una resincronización acreditada (RIS).
        let inner = test_inner("perdida");
        inner.pressure.offer(
            SourceKind::Pty,
            "pty-stream",
            b"base\n".to_vec(),
            Coalesce::Append,
        );
        assert!(apply_next(&inner));
        let base_gen = inner.screen.as_ref().unwrap().lock().unwrap().gen();
        inner.pressure.offer(
            SourceKind::Pty,
            "pty-stream",
            b"parcial\n".to_vec(),
            Coalesce::Append,
        );
        for i in 0..crate::pressure::MAX_PENDING {
            inner.pressure.offer(
                SourceKind::Traces,
                &format!("relleno-{i}"),
                b"r".to_vec(),
                Coalesce::Replace,
            );
        }
        assert_eq!(
            inner.pressure.offer(
                SourceKind::Traces,
                "perdido",
                b"PERDIDO".to_vec(),
                Coalesce::Replace,
            ),
            crate::pressure::OfferOutcome::DroppedOverflow,
            "productor no frenado: descarte contado"
        );
        // Pérdida aún sin reflejar en pantalla aplicada.
        let body = inner.screen_body(Some(base_gen));
        assert!(body.contains("\"continuity_broken\":true"), "sin reflejar: {body}");
        assert!(body.contains("\"up_to_date\":false"), "sin reflejar: {body}");
        assert!(body.contains("\"snapshot_required\":true"), "exige base: {body}");
        // Se aplica lo que queda; la pérdida queda reflejada.
        assert!(apply_next(&inner));
        let body = inner.screen_body(Some(base_gen));
        assert!(body.contains("\"continuity_broken\":true"), "rota: {body}");
        assert!(body.contains("\"snapshot_required\":true"), "base vieja no sirve: {body}");
        assert!(body.contains("parcial"), "instantánea completa: {body}");
        while apply_next(&inner) {}
        let gen = inner.screen.as_ref().unwrap().lock().unwrap().gen();
        let body = inner.screen_body(Some(base_gen));
        assert!(body.contains("\"snapshot_required\":true"), "la base vieja nunca se recupera por diff: {body}");
        let body = inner.screen_body(Some(gen));
        assert!(body.contains("\"snapshot_required\":false"), "base mecánica nueva: {body}");
        // BEG-081: reflejar la pérdida no basta para declararla
        // recuperada: sin resincronización acreditada la cobertura
        // sigue parcial aunque el diff desde la base nueva sirva.
        assert!(body.contains("\"continuity_broken\":true"), "sin resync sigue rota: {body}");
        assert!(body.contains("\"up_to_date\":false"), "no actualizada plena: {body}");
        assert!(body.contains("\"coverage\":\"partial\""), "cobertura parcial declarada: {body}");
        assert!(body.contains("\"pending_apply\":0"), "sin pendientes: {body}");
        // Una resincronización acreditada (RIS aplicado) abre época
        // íntegra: la base nueva ya es plena; la vieja, nunca.
        inner.pressure.offer(
            SourceKind::Pty,
            "pty-stream",
            b"\x1bcfresh\n".to_vec(),
            Coalesce::Append,
        );
        assert!(apply_next(&inner));
        let gen2 = inner.screen.as_ref().unwrap().lock().unwrap().gen();
        let body = inner.screen_body(Some(gen2));
        assert!(body.contains("\"snapshot_required\":false"), "base tras RIS: {body}");
        assert!(body.contains("\"continuity_broken\":false"), "recuperada con RIS: {body}");
        assert!(body.contains("\"up_to_date\":true"), "al día tras RIS: {body}");
        assert!(body.contains("\"coverage\":\"complete\""), "cobertura plena tras RIS: {body}");
        assert!(body.contains("\"discarded_since_resync\":0"), "época limpia: {body}");
        let body = inner.screen_body(Some(base_gen));
        assert!(body.contains("\"snapshot_required\":true"), "la base vieja nunca se recupera por diff: {body}");
    }

    #[test]
    fn pausa_deja_cobertura_explicita_en_la_marca() {
        // BEG-047 AC#3: con la fuente pausada lo retenido es
        // intencional (el lector no espera), pero la marca lo
        // declara: no actualizada, con su pendiente contado, y la
        // memoria sigue acotada en la cola. Al reanudar y aplicar,
        // la lectura limpia vuelve a declararse actualizada.
        let inner = test_inner("pausa");
        inner.pressure.offer(
            SourceKind::Pty,
            "pty-stream",
            b"retenido\n".to_vec(),
            Coalesce::Append,
        );
        assert!(inner.pressure.pause(SourceKind::Pty));
        assert!(
            inner.pressure.await_drained(Duration::ZERO, SourceKind::Pty),
            "pausada: el lector no espera (semántica BEG-031 intacta)"
        );
        let body = inner.screen_body(None);
        assert!(body.contains("\"up_to_date\":false"), "pausada no actualizada: {body}");
        assert!(body.contains("\"pending_apply\":1"), "retenida contada: {body}");
        let snap = inner.pressure.snapshot();
        assert!(snap.paused.contains(&SourceKind::Pty), "pausa declarada: {snap:?}");
        assert_eq!(snap.pending, 1);
        assert!(snap.buffered_bytes <= crate::pressure::MAX_BUFFERED_BYTES);
        assert!(inner.pressure.resume(SourceKind::Pty));
        assert!(apply_next(&inner));
        let body = inner.screen_body(None);
        assert!(body.contains("\"up_to_date\":true"), "reanudada y aplicada: {body}");
        assert!(body.contains("retenido"), "incorporada: {body}");
    }

    #[test]
    fn pausa_con_bel_descartado_y_sin_cambio_visible_sigue_parcial() {
        // BEG-081 AC2 (reproducción): pausa de la fuente, saturación
        // con BEL (sin cambio visible) y descarte contado; tras
        // reanudar y drenar, la cola queda vacía y la generación no
        // se mueve, pero la frontera debe seguir parcial: ni la
        // pantalla ni la marca pueden declararse completas.
        let inner = test_inner("bel-081");
        inner.pressure.offer(
            SourceKind::Pty,
            "pty-stream",
            b"base\n".to_vec(),
            Coalesce::Append,
        );
        assert!(apply_next(&inner));
        let base_gen = screen_gen(&inner);
        assert!(inner.pressure.pause(SourceKind::Pty));
        let bel = vec![0x07u8; 1024];
        let mut saw_drop = false;
        for _ in 0..320 {
            if inner.pressure.offer(
                SourceKind::Pty,
                "pty-stream",
                bel.clone(),
                Coalesce::Append,
            ) == crate::pressure::OfferOutcome::DroppedOverflow
            {
                saw_drop = true;
            }
        }
        assert!(saw_drop, "la saturación en pausa descarta contado");
        assert!(inner.pressure.resume(SourceKind::Pty));
        while apply_next(&inner) {}
        assert_eq!(screen_gen(&inner), base_gen, "BEL no mueve la pantalla");
        let body = inner.screen_body(Some(base_gen));
        assert!(body.contains("\"up_to_date\":false"), "con descarte invisible y cola vacía, parcial: {body}");
        assert!(body.contains("\"coverage\":\"partial\""), "pantalla declara parcial: {body}");
        let dropped = json_u64_field(&body, "dropped_bytes");
        assert!(dropped > 0, "descarte contado en pantalla: {body}");
        // Misma frontera en pantalla, marca y cola (DoD BEG-081).
        let mark = inner.freeze_mark();
        assert!(!mark.is_complete(), "la marca no puede ser completa con bytes perdidos: {mark:?}");
        assert_eq!(mark.terminal_discarded_bytes, dropped, "marca y pantalla, mismo descarte");
        assert_eq!(mark.terminal_discarded_since_resync, dropped);
        assert_eq!(mark.terminal_pending_bytes, 0, "cola ya vacía y aun así parcial");
        assert_eq!(inner.pressure.snapshot().dropped_bytes, dropped);
        assert!(body.contains(&format!("\"discarded_since_resync\":{dropped}")), "pantalla: {body}");
        // Resincronización acreditada (RIS): vistas futuras plenas
        // sin reescribir la marca anterior.
        inner.pressure.offer(
            SourceKind::Pty,
            "pty-stream",
            b"\x1bcfresh\n".to_vec(),
            Coalesce::Append,
        );
        assert!(apply_next(&inner));
        let body = inner.screen_body(None);
        assert!(body.contains("\"up_to_date\":true"), "tras RIS, plena: {body}");
        assert!(body.contains("\"coverage\":\"complete\""), "tras RIS: {body}");
        let mark2 = inner.freeze_mark();
        assert!(mark2.is_complete(), "marca tras RIS completa: {mark2:?}");
        assert_eq!(mark2.terminal_discarded_bytes, dropped, "el acumulado no se borra");
        assert_eq!(mark2.terminal_discarded_since_resync, 0);
        let stored = inner.evidence.lock().unwrap().get_mark(mark.id).cloned();
        assert_eq!(stored, Some(mark), "la marca anterior no se reescribe");
        // Control sin pérdidas: misma lectura, completa.
        let clean = test_inner("bel-081-clean");
        clean.pressure.offer(
            SourceKind::Pty,
            "pty-stream",
            b"base\n".to_vec(),
            Coalesce::Append,
        );
        assert!(apply_next(&clean));
        let body = clean.screen_body(None);
        assert!(body.contains("\"up_to_date\":true"), "control actualizada: {body}");
        assert!(body.contains("\"coverage\":\"complete\""), "control plena: {body}");
        let clean_mark = clean.freeze_mark();
        assert!(clean_mark.is_complete(), "control completa: {clean_mark:?}");
        assert_eq!(clean_mark.terminal_discarded_bytes, 0);
    }

    /// Extrae un campo cadena `"campo":"valor"` de un JSON de prueba.
    fn json_str_field(body: &str, field: &str) -> String {
        let patron = format!("\"{field}\":\"");
        let pos = body.find(&patron).expect("campo presente") + patron.len();
        let resto = &body[pos..];
        resto[..resto.find('"').expect("cierre del campo")].to_string()
    }

    /// Extrae un campo entero `"campo":N` de un JSON de prueba.
    fn json_u64_field(body: &str, field: &str) -> u64 {
        let patron = format!("\"{field}\":");
        let pos = body.find(&patron).expect("campo presente") + patron.len();
        let resto = &body[pos..];
        let fin = resto
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(resto.len());
        resto[..fin].parse().expect("entero del campo")
    }

    fn screen_gen(inner: &Inner) -> u64 {
        inner.screen.as_ref().unwrap().lock().unwrap().gen()
    }

    /// Lanza `cmd` en una PTY real cableada a la presión de `inner`
    /// (la pantalla se aplica a mano con `apply_next`, como el
    /// consumidor de `run`).
    fn spawn_test_pty(inner: &Arc<Inner>, cmd: &[String]) -> Arc<PtyHandle> {
        let sink_pressure = Arc::clone(&inner.pressure);
        let handle = crate::pty::spawn(cmd, 80, 24, move |bytes| {
            let _ = sink_pressure.offer(
                SourceKind::Pty,
                "pty-stream",
                bytes.to_vec(),
                Coalesce::Append,
            );
        })
        .expect("PTY desechable de prueba");
        let arc = Arc::new(handle);
        *inner.pty.lock().unwrap() = Some(Arc::clone(&arc));
        arc
    }

    /// Espera hasta que la pantalla aplicada contenga `needle`
    /// (aplicando entregas como el consumidor real).
    fn wait_screen(inner: &Inner, needle: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            while apply_next(inner) {}
            if inner.screen_body(None).contains(needle) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timeout esperando {needle:?} en pantalla"
            );
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    fn turn_grant_ok(inner: &Inner, holder: &str) -> (String, u64, String, i32) {
        while apply_next(inner) {}
        let rev = screen_gen(inner);
        let (status, _, body) = inner.turn_grant(&format!(
            "?holder={holder}&action=enviar&rev={rev}&ttl_ms=30000"
        ));
        assert_eq!(status, 200, "concesión: {body}");
        (
            json_str_field(&body, "token"),
            json_u64_field(&body, "generation"),
            json_str_field(&body, "destination"),
            json_u64_field(&body, "fg_pgrp") as i32,
        )
    }

    fn turn_effect_call(
        inner: &Inner,
        token: &str,
        generation: u64,
        destination: &str,
        seq: u64,
        data: &str,
    ) -> (u16, String) {
        while apply_next(inner) {}
        let rev = screen_gen(inner);
        let encoded = crate::guide::percent_encode(data);
        let (status, _, body) = inner.turn_effect(&format!(
            "?token={token}&generation={generation}&destination={destination}&action=enviar&rev={rev}&seq={seq}&data={encoded}"
        ));
        (status, body)
    }

    #[test]
    fn tecleo_humano_dos_escritores_revoca_lo_pendiente_y_no_ecoa() {
        // BEG-055 DoD sobre una PTY desechable real: escritor humano
        // designado (bucle sobre un lector propio, como el stdin del
        // supervisor) frente a un cliente de lectura que intenta
        // escribir por el camino delegado sin arriendo válido.
        // La intervención humana revoca lo delegado pendiente —primero
        // un arriendo concedido sin enviar, luego un efecto incierto
        // sin reconciliar— y nada de lo tecleado (ni humano ni el
        // intento del lector) aparece en pantalla ni en la evidencia
        // que ve un observador; el hijo sí recibe las líneas válidas.
        let inner = test_inner("humano055");
        let script = "printf 'LISTO\\n'; \
                      IFS= read -r l1; printf 'len1=%s\\n' \"${#l1}\"; \
                      IFS= read -r l2; printf 'len2=%s\\n' \"${#l2}\"; \
                      IFS= read -r l3; printf 'len3=%s\\n' \"${#l3}\"; \
                      sleep 2";
        let handle = spawn_test_pty(
            &inner,
            &["/bin/sh".to_string(), "-c".to_string(), script.to_string()],
        );
        wait_screen(&inner, "LISTO");

        // Lector del humano designado: un par de socket local hace las
        // veces del stdin propio del supervisor (en producción, el
        // hilo lee del fd 0; ningún cliente llega a este bucle).
        let (mut human_tx, human_rx) = UnixStream::pair().unwrap();
        let loop_inner = Arc::clone(&inner);
        let loop_thread = std::thread::spawn(move || {
            human_input_loop(loop_inner, human_rx);
        });

        // Segundo escritor: un cliente de lectura intenta un efecto
        // delegado sin token válido. Debe fallar sin escribir nada.
        let (status, body) = turn_effect_call(
            &inner,
            "deadbeefdeadbeef",
            1,
            "destino-ajeno",
            1,
            "DELEGADOX\n",
        );
        assert_ne!(status, 200, "efecto sin arriendo: {body}");

        // Delegado con arriendo concedido pero aún sin enviar: queda
        // pendiente. El acuse nombra el primer plano exacto (el hijo).
        let (token, generation, destination, fg) = turn_grant_ok(&inner, "delegado");
        assert_eq!(fg, handle.pid(), "acuse exacto del primer plano");

        // Intervención humana: escribe su línea y deja recibo solo
        // como metadato. El arriendo pendiente muere revocado antes
        // de que pudiera enviarse después de ella.
        human_tx.write_all(b"SECRETOHUMANO\n").unwrap();
        wait_screen(&inner, "len1=13");
        let (_, _, status_body) = inner.turn_status();
        assert!(
            status_body.contains("\"dead_reason\":\"revoked\""),
            "pendiente revocado al intervenir: {status_body}"
        );

        // El titular anterior comprueba destino/acción vigentes: su
        // generación murió; reintentar el efecto es rechazado y sus
        // teclas no llegan al hijo (la línea 2 será la válida).
        let (status, body) =
            turn_effect_call(&inner, &token, generation, &destination, 1, "DELEGADOX\n");
        assert_ne!(status, 200, "efecto de generación revocada: {body}");
        assert!(
            body.contains("turn_revoked") || body.contains("stale_generation"),
            "rechazo declarado: {body}"
        );

        // Turno nuevo y efecto delegado válido: queda incierto.
        let (token2, generation2, destination2, fg2) = turn_grant_ok(&inner, "delegado");
        assert_eq!(fg2, handle.pid());
        let (status, body) =
            turn_effect_call(&inner, &token2, generation2, &destination2, 1, "TERCERA\n");
        assert_eq!(status, 200, "efecto válido: {body}");
        assert!(body.contains("\"effect\":\"written\""), "{body}");
        wait_screen(&inner, "len2=7");

        // Segunda intervención, ahora con el efecto incierto sin
        // reconciliar: se invalida antes de escribir lo humano, y el
        // incierto jamás se repite (ni reenvío ni reconciliación
        // tardía acreditan nada sobre la generación muerta).
        human_tx.write_all(b"cuarta\n").unwrap();
        wait_screen(&inner, "len3=6");
        let mate = inner.freeze_mark().to_json();
        assert!(
            mate.contains("uncertain_seq=1"),
            "incierto registrado al revocar: {mate}"
        );
        let (status, body) =
            turn_effect_call(&inner, &token2, generation2, &destination2, 1, "REPETIDA\n");
        assert_ne!(status, 200, "repetición del incierto: {body}");
        while apply_next(&inner) {}
        let (status, _, body) = inner.turn_reconcile(&format!(
            "?token={token2}&generation={generation2}&seq=1&verdict=applied"
        ));
        assert_ne!(status, 200, "reconciliar un incierto muerto: {body}");

        // Ausencia de eco: la pantalla del observador muestra solo los
        // efectos (longitudes), jamás ninguna línea tecleada.
        while apply_next(&inner) {}
        let screen = inner.screen_body(None);
        for needle in ["len1=13", "len2=7", "len3=6"] {
            assert!(screen.contains(needle), "falta {needle}: {screen}");
        }
        for secret in ["SECRETOHUMANO", "TERCERA", "DELEGADOX", "REPETIDA", "cuarta"] {
            assert!(!screen.contains(secret), "eco a observadores: {secret}");
        }
        // La evidencia tampoco registra contenido: solo metadatos de
        // turno y del tecleo (longitud y primer plano).
        let mate = inner.freeze_mark().to_json();
        assert!(mate.contains("human_input"), "hecho humano: {mate}");
        assert!(mate.contains("len=14"), "longitud sin contenido: {mate}");
        for secret in ["SECRETOHUMANO", "TERCERA", "DELEGADOX", "REPETIDA"] {
            assert!(!mate.contains(secret), "fuga a evidencia: {secret}");
        }
        // El intento del lector nunca fue una escritura: ningún hecho
        // humano lo ampara y su texto no llegó al hijo (len1/len2/len3
        // son exactamente las líneas válidas, en orden).

        drop(human_tx);
        handle.kill(crate::pty::SIGKILL);
        let _ = loop_thread.join();
    }

    #[test]
    fn cambio_de_programa_cancela_el_envio_pendiente_con_acuse_exacto() {
        // BEG-055 AC#3 sobre una PTY desechable: el turno se concede
        // ligado al programa inicial; cuando un auxiliar pasa a
        // primer plano, el envío pendiente se cancela sin escribir
        // una tecla al programa nuevo y el acuse nombra ambos
        // grupos exactos (vigente y esperado).
        let dir = std::env::temp_dir().join(format!(
            "begira-beg055fg-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let go = dir.join("go");
        let helper_script = dir.join("helper.py");
        std::fs::write(
            &helper_script,
            "import os, signal, sys, time\n\
             signal.signal(signal.SIGTTOU, signal.SIG_IGN)\n\
             pid = os.fork()\n\
             if pid == 0:\n\
             \x20   while not os.path.exists(sys.argv[1]):\n\
             \x20       time.sleep(0.02)\n\
             \x20   os.setpgid(0, 0)\n\
             \x20   os.tcsetpgrp(0, os.getpgrp())\n\
             \x20   print('FGHELPER-ACTIVE', flush=True)\n\
             \x20   line = sys.stdin.buffer.readline()\n\
             \x20   print('FGHELPER-GOT:' + line.decode(errors='replace').strip(), flush=True)\n\
             \x20   os._exit(0)\n\
             print('PARENT-READY', flush=True)\n\
             os.waitpid(pid, 0)\n\
             print('PARENT-DONE', flush=True)\n",
        )
        .unwrap();
        let inner = test_inner("fg055");
        let cmd = vec![
            "/bin/sh".to_string(),
            "-c".to_string(),
            format!(
                "exec python3 {} {}",
                helper_script.display(),
                go.display()
            ),
        ];
        let handle = spawn_test_pty(&inner, &cmd);
        wait_screen(&inner, "PARENT-READY");
        assert_eq!(
            handle.foreground_pgrp(),
            Some(handle.pid()),
            "el padre es el primer plano inicial"
        );

        // Concesión ligada al padre: acuse exacto de su grupo.
        let (token, generation, destination, fg) = turn_grant_ok(&inner, "delegado");
        assert_eq!(fg, handle.pid(), "acuse de concesión: fg={fg}");

        // El auxiliar pasa a primer plano; el acuse vigente debe
        // nombrarlo a él, no al padre.
        std::fs::write(&go, b"si").unwrap();
        wait_screen(&inner, "FGHELPER-ACTIVE");
        let deadline = Instant::now() + Duration::from_secs(5);
        let helper_fg = loop {
            if let Some(fg) = handle.foreground_pgrp() {
                if fg != handle.pid() {
                    break fg;
                }
            }
            assert!(Instant::now() < deadline, "el auxiliar no llegó al frente");
            std::thread::sleep(Duration::from_millis(25));
        };

        // El envío pendiente, dirigido al padre, se cancela: 409 con
        // ambos grupos exactos y cero teclas al programa nuevo.
        let (status, body) =
            turn_effect_call(&inner, &token, generation, &destination, 1, "ALPROGRAMANUEVO\n");
        assert_eq!(status, 409, "envío tras el cambio: {body}");
        assert!(
            body.contains(&format!("\"fg_pgrp\":{helper_fg}")),
            "acuse del vigente ({helper_fg}): {body}"
        );
        assert!(
            body.contains(&format!("\"expected_fg_pgrp\":{}", handle.pid())),
            "acuse del esperado: {body}"
        );
        std::thread::sleep(Duration::from_millis(400));
        while apply_next(&inner) {}
        let screen = inner.screen_body(None);
        assert!(
            !screen.contains("FGHELPER-GOT"),
            "nada llegó al programa nuevo: {screen}"
        );
        assert!(!screen.contains("ALPROGRAMANUEVO"), "sin eco: {screen}");
        let (_, _, status_body) = inner.turn_status();
        assert!(
            status_body.contains("\"dead_reason\":\"foreground_changed\""),
            "turno muerto por el cambio: {status_body}"
        );

        handle.kill(crate::pty::SIGKILL);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn arbitro_entrada_prioridad_local_y_espera_acotada() {
        // BEG-084 AC1 (sin PTY): el árbitro serializa con espera
        // acotada y la entrada local tiene prioridad —un delegado
        // en espera nunca adelanta a la persona aunque se libere
        // el árbitro, y quien vence su plazo desiste sin efecto—.
        let arbiter = Arc::new(InputArbiter::new());
        let delegated = arbiter
            .acquire_delegated(Duration::from_secs(2))
            .expect("adquiere el delegado con el árbitro libre");

        let started = Instant::now();
        assert!(
            arbiter.acquire_human(Duration::from_millis(30)).is_none(),
            "la persona desiste al vencer su espera acotada"
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "la espera no es indefinida"
        );
        assert!(
            arbiter.acquire_delegated(Duration::from_millis(30)).is_none(),
            "otro delegado también desiste al vencer"
        );

        let wait_until = |pred: &dyn Fn() -> bool, what: &str| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !pred() {
                assert!(Instant::now() < deadline, "timeout esperando {what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };

        // La persona espera primero; el delegado, después.
        let (human_tx, human_rx) = std::sync::mpsc::channel::<()>();
        let (human_rel_tx, human_rel_rx) = std::sync::mpsc::channel::<()>();
        let arb_h = Arc::clone(&arbiter);
        let human_thread = std::thread::spawn(move || {
            let guard = arb_h
                .acquire_human(Duration::from_secs(10))
                .expect("la persona adquiere al liberarse el árbitro");
            human_tx.send(()).unwrap();
            let _ = human_rel_rx.recv();
            drop(guard);
        });
        wait_until(&|| arbiter.waiting_humans() == 1, "persona en espera");

        let (del_tx, del_rx) = std::sync::mpsc::channel::<()>();
        let arb_d = Arc::clone(&arbiter);
        let delegated_thread = std::thread::spawn(move || {
            let guard = arb_d
                .acquire_delegated(Duration::from_secs(10))
                .expect("el delegado adquiere tras la persona");
            del_tx.send(()).unwrap();
            drop(guard);
        });
        wait_until(
            &|| arbiter.waiting_delegated() == 1,
            "delegado en espera tras la persona",
        );

        drop(delegated);
        human_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("la entrada local adquiere primero");
        assert!(
            matches!(del_rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)),
            "el delegado no se adelanta a la persona en espera"
        );
        human_rel_tx.send(()).unwrap();
        del_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("el delegado adquiere cuando la persona libera");
        human_thread.join().unwrap();
        delegated_thread.join().unwrap();

        // Secuencia de intervenciones: un número por decisión.
        assert_eq!(arbiter.next_human_seq(), 1);
        assert_eq!(arbiter.next_human_seq(), 2);
    }

    #[test]
    fn intercalado_humano_delegado_serializado_con_barrera() {
        // BEG-084 DoD sobre una PTY desechable inocua (lee líneas y
        // anuncia longitudes): con la intervención humana detenida
        // por una barrera determinista justo tras revocar lo
        // delegado y antes de escribir —la ventana de intercalado
        // del defecto—, una concesión y un efecto delegados
        // intentados en ese instante no completan ni escriben nada;
        // al liberarse, las teclas humanas son la primera línea, el
        // efecto viejo muere revocado, la reevaluación al conceder
        // decide sin ambigüedad y el registro conserva una única
        // decisión humana contigua, solo con metadatos.
        let inner = test_inner("barrera084");
        let script = "printf 'LISTO\\n'; \
                      IFS= read -r l1; printf 'len1=%s\\n' \"${#l1}\"; \
                      IFS= read -r l2; printf 'len2=%s\\n' \"${#l2}\"; \
                      sleep 2";
        let handle = spawn_test_pty(
            &inner,
            &["/bin/sh".to_string(), "-c".to_string(), script.to_string()],
        );
        wait_screen(&inner, "LISTO");
        let (token, generation, destination, fg) = turn_grant_ok(&inner, "delegado");
        assert_eq!(fg, handle.pid());
        while apply_next(&inner) {}
        let rev0 = screen_gen(&inner);

        // Barrera de dos fases: la intervención avisa al entrar en
        // la ventana (decisión tomada, efecto pendiente) y aguarda
        // a que la prueba la libere. Sin sleeps como sincronización.
        let entered = Arc::new(std::sync::Barrier::new(2));
        let release = Arc::new(std::sync::Barrier::new(2));
        let fired = Arc::new(std::sync::atomic::AtomicBool::new(false));
        {
            let entered = Arc::clone(&entered);
            let release = Arc::clone(&release);
            let fired = Arc::clone(&fired);
            *inner.human_transition_hook.lock().unwrap() = Some(Arc::new(move || {
                if !fired.swap(true, Ordering::SeqCst) {
                    entered.wait();
                    release.wait();
                }
            }));
        }

        let (mut human_tx, human_rx) = UnixStream::pair().unwrap();
        let loop_inner = Arc::clone(&inner);
        let loop_thread = std::thread::spawn(move || {
            human_input_loop(loop_inner, human_rx);
        });
        human_tx.write_all(b"SECRETOHUMANO\n").unwrap();
        entered.wait(); // la persona está dentro de su transición

        // Intercalado: efecto con el arriendo ya revocado y
        // concesión nueva con la revisión previa a la intervención.
        let (attempt_tx, attempt_rx) = std::sync::mpsc::channel::<()>();
        let attempt_tx_g = attempt_tx.clone();
        let (effect_tx, effect_rx) = std::sync::mpsc::channel::<(u16, String)>();
        let inner_e = Arc::clone(&inner);
        let (token_e, dest_e) = (token.clone(), destination.clone());
        std::thread::spawn(move || {
            attempt_tx.send(()).unwrap();
            // Directo (sin el rodeo de aplicar entregas del ayudante
            // `turn_effect_call`): el intento debe llegar al árbitro
            // de inmediato para que la barrera sea determinista.
            let encoded = crate::guide::percent_encode("DELEGADOX\n");
            let (status, _, body) = inner_e.turn_effect(&format!(
                "?token={token_e}&generation={generation}&destination={dest_e}&action=enviar&rev={rev0}&seq=1&data={encoded}"
            ));
            let _ = effect_tx.send((status, body));
        });
        let (grant_tx, grant_rx) = std::sync::mpsc::channel::<(u16, String)>();
        let inner_g = Arc::clone(&inner);
        std::thread::spawn(move || {
            attempt_tx_g.send(()).unwrap();
            let (status, _, body) = inner_g.turn_grant(&format!(
                "?holder=agente-b&action=enviar&rev={rev0}&ttl_ms=30000"
            ));
            let _ = grant_tx.send((status, body));
        });
        // Ambos intentos están en curso y bloqueados en el árbitro
        // (condición observable, no un plazo): nada ha completado.
        attempt_rx.recv().unwrap();
        attempt_rx.recv().unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while inner.input_arbiter.waiting_delegated() != 2 {
            assert!(
                Instant::now() < deadline,
                "los delegados no llegaron a esperar el árbitro"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            matches!(effect_rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)),
            "ningún efecto delegado completa durante la intervención"
        );
        assert!(
            matches!(grant_rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)),
            "ninguna concesión se cuela durante la intervención"
        );

        release.wait(); // la persona escribe su línea: primera.
        wait_screen(&inner, "len1=13");

        let (status, body) = effect_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("el efecto intercalado termina tras la intervención");
        assert_ne!(status, 200, "efecto viejo: {body}");
        assert!(
            body.contains("turn_revoked")
                || body.contains("stale_generation")
                || body.contains("human_input_priority"),
            "rechazo inequívoco del arriendo muerto: {body}"
        );

        let (gstatus, gbody) = grant_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("la concesión intercalada termina tras la intervención");
        let (token2, generation2, destination2) = if gstatus == 200 {
            // La pantalla aún no había aplicado la salida humana al
            // reevaluar: concesión posterior a la intervención, con
            // su secuencia probada abajo por el registro.
            assert!(gbody.contains("\"state\":\"granted\""), "{gbody}");
            (
                json_str_field(&gbody, "token"),
                json_u64_field(&gbody, "generation"),
                json_str_field(&gbody, "destination"),
            )
        } else {
            // La revisión previa quedó obsoleta por la intervención:
            // la duda devuelve el control a la persona (sin arriendo).
            assert_eq!(gstatus, 409, "{gbody}");
            assert!(gbody.contains("stale_revision"), "{gbody}");
            let (_, _, status_body) = inner.turn_status();
            assert!(
                status_body.contains("\"dead_reason\":\"revoked\""),
                "sin arriendo tras la duda: {status_body}"
            );
            let (t, g, d, fg2) = turn_grant_ok(&inner, "agente-b");
            assert_eq!(fg2, handle.pid());
            (t, g, d)
        };
        assert!(generation2 > generation, "generación nueva y única");

        // Con el turno ya reevaluado y concedido tras la persona,
        // su efecto es la segunda línea: el orden es inequívoco.
        let (status, body) =
            turn_effect_call(&inner, &token2, generation2, &destination2, 1, "DELIBERADA\n");
        assert_eq!(status, 200, "efecto tras la intervención: {body}");
        assert!(body.contains("\"effect\":\"written\""), "{body}");
        wait_screen(&inner, "len2=10");

        while apply_next(&inner) {}
        let screen = inner.screen_body(None);
        for needle in ["len1=13", "len2=10"] {
            assert!(screen.contains(needle), "falta {needle}: {screen}");
        }
        for secret in ["SECRETOHUMANO", "DELEGADOX", "DELIBERADA"] {
            assert!(!screen.contains(secret), "eco a observadores: {secret}");
        }

        // AC3: una única decisión humana, contigua a la revocación
        // que la compone y anterior a toda concesión posterior;
        // solo metadatos en el registro.
        let mark = inner.freeze_mark();
        let facts = &mark.facts;
        let human: Vec<_> = facts.iter().filter(|f| f.kind == "human_input").collect();
        assert_eq!(human.len(), 1, "una sola decisión humana: {facts:?}");
        assert!(
            !facts.iter().any(|f| f.kind == "human_input_cancelled"),
            "sin cancelaciones en este intercalado: {facts:?}"
        );
        assert!(human[0].detail.contains("seq=1"), "secuencia: {}", human[0].detail);
        assert!(human[0].detail.contains("len=14"), "longitud: {}", human[0].detail);
        let human_idx = facts.iter().position(|f| f.kind == "human_input").unwrap();
        assert!(human_idx > 0, "la decisión humana sigue a su composición");
        let prev = &facts[human_idx - 1];
        assert_eq!(prev.kind, "turn_returned", "composición: {prev:?}");
        assert!(
            prev.detail.contains(&format!("generation={generation}"))
                && prev.detail.contains("reason=revoked"),
            "revocación del arriendo previo: {}",
            prev.detail
        );
        assert_eq!(
            human[0].seq,
            prev.seq + 1,
            "decisión+efecto registrados sin interposición"
        );
        let granted2_idx = facts
            .iter()
            .position(|f| {
                f.kind == "turn_granted"
                    && f.detail.contains(&format!("generation={generation2} "))
            })
            .expect("concesión posterior registrada");
        assert!(
            human_idx < granted2_idx,
            "toda concesión posterior sigue a la intervención humana"
        );
        for f in facts {
            for secret in ["SECRETOHUMANO", "DELEGADOX", "DELIBERADA", token.as_str(), token2.as_str()] {
                assert!(
                    !f.detail.contains(secret),
                    "contenido fuera de metadatos: {f:?}"
                );
            }
        }

        drop(human_tx);
        handle.kill(crate::pty::SIGKILL);
        let _ = loop_thread.join();
    }
}
