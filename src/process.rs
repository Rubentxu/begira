//! Observación del proceso hijo de la sesión y de la presión de
//! su grupo (BEG-028): explicar una espera local sin inspeccionar
//! proyectos vecinos.
//!
//! Modelo de identidad: la instancia observada es
//! `(pid, tiempo de arranque, ámbito/cgroup)`, nunca el PID solo.
//! El tiempo de arranque es el campo 22 de `/proc/<pid>/stat`
//! (ticks desde el arranque del sistema) y el ámbito es la ruta
//! cgroup v2 unificada de `/proc/<pid>/cgroup` (`0::/ruta`). Si
//! al observar de nuevo el arranque no coincide, la instancia
//! anterior terminó y el PID fue reutilizado: se declara
//! `replaced`/`pid_reused` y **no** se sigue al ocupante nuevo.
//! Si el arranque coincide, es la misma instancia aunque haya
//! cambiado de ámbito (`scope_changed` declarado; la presión se
//! lee entonces del ámbito actual, donde la instancia está).
//!
//! Identidad unificada (BEG-120): esa tupla se amplía con la
//! **generación** de la instancia —el propio arranque, que
//! distingue incarnaciones del mismo PID: un reinicio estrena
//! generación y nunca se mezcla con la anterior— y con los
//! atributos resueltos solo del hijo consentido en la captura:
//! UID real (`/proc/<pid>/status`), `cwd` y `exe` (enlaces de
//! `/proc/<pid>/`). Todo campo no legible en la captura queda
//! `None` y se exporta como desconocido declarado (`null` en
//! JSON), jamás inventado ni deducido del ocupante posterior:
//! la captura se hace una sola vez, al lanzar, y `observe`
//! nunca relee esos atributos del PID —si el PID fue
//! reutilizado, lo capturado sigue describiendo a la instancia
//! observada, no al ocupante nuevo—. [`ObservedIdentity`]
//! compone además la ventana consentida (el sello exacto de
//! `atspi` o el documento de la concesión, como textos ya
//! validados por quien concede) con esta identidad de proceso,
//! y su veredicto de relación solo afirma «misma identidad» con
//! aplicación, ventana, PID y generación conocidos e iguales;
//! cualquier campo desconocido degrada a `unverifiable`
//! nombrando el campo. La memoria es acotada: un conjunto fijo
//! de escalares y dos rutas (acotadas por el kernel), sin
//! histórico ni acumulación por observación.
//!
//! Ámbito de observación: solo el hijo que el propio supervisor
//! de esta sesión lanzó. No se escanea `/proc` ni se inspecciona
//! ningún proceso ajeno: el pid observado lo fija `serve` al
//! lanzar al hijo y no se acepta ningún pid externo por la API.
//!
//! Presión (AC#2): PSI de cgroup v2
//! (`<raíz>/<ámbito>/cpu.pressure`, `memory.pressure`,
//! `io.pressure`) cuando el ámbito existe y los ficheros son
//! legibles. Se presenta siempre como presión **del grupo**
//! (`cgroup_v2:<ámbito>`, campo `attribution` explícito), jamás
//! atribuida automáticamente a la orden observada: que el grupo
//! tenga presión no dice qué proceso la causa. Junto a cada
//! recurso viaja el incremento de `total` desde la línea base
//! del segmento vigente (grupo e instancia observados), para
//! leer los cambios. Al cambiar de grupo —la instancia viva se
//! traslada— o al reutilizarse el PID, la primera observación
//! del segmento nuevo fija la base con incremento cero: jamás
//! se restan contadores de dos grupos o de dos procesos
//! distintos, que se leería como un pico falso de la operación
//! (BEG-052). La base se invalida **antes** de leer el PSI del
//! grupo nuevo, aunque esa lectura no traiga datos (BEG-099):
//! si el grupo intermedio no se pudo leer y luego se vuelve
//! al anterior, no se resta el contador acumulado durante la
//! ausencia. Si un mismo grupo se recrea y sus contadores
//! retroceden, la base de ese recurso también se reinicia.
//! Cada recurso PSI es una fuente independiente: que falte
//! una (`psi_missing`/`psi_unreadable`/`psi_parse_error`)
//! declara ese recurso ausente sin descartar los demás ni la
//! identidad observada (BEG-099); solo si faltan las tres se
//! declara la presión no disponible. Tras una sustitución del
//! proceso solo se lee el grupo capturado; si se desconoce,
//! se declara `scope_unavailable` en vez de leer el grupo del
//! ocupante nuevo.
//!
//! Degradación (AC#3): sin permisos para leer `/proc` o sin PSI
//! legible se conserva el estado básico de la sesión
//! (`running`/`finished` con su resultado) y la presión o la
//! instancia se declaran no disponibles con su motivo cerrado.
//! Cada atributo de identidad es una fuente independiente: el
//! que falte queda desconocido declarado sin descartar a los
//! demás ni a la instancia. En ningún caso se leen `cmdline`
//! ni `environ` de proceso alguno; `cwd`, `exe` y UID solo se
//! resuelven del pid que esta sesión lanzó, en el instante de
//! la captura, dentro de ese alcance consentido.
//!
//! Adaptador sin privilegios: solo lecturas permitidas a nuestro
//! usuario (`/proc` propio + PSI legible). Si algo exigiera
//! privilegios, se declara no disponible; nunca se eleva nada.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::atspi::AppSeal;
use crate::protocol::{Outcome, SessionState};

/// Raíz `/proc` del sistema (producción).
pub const PROC_ROOT: &str = "/proc";
/// Raíz cgroup v2 del sistema (producción).
pub const CGROUP_ROOT: &str = "/sys/fs/cgroup";

/// Identidad capturada de la instancia observada al lanzarla:
/// `(pid, arranque, ámbito)` más los atributos BEG-120 (`uid`,
/// `cwd`, `exe`) resueltos solo de este pid en ese instante.
/// Cada campo salvo `pid` es `None` cuando no pudo leerse en
/// la captura (p. ej. un hijo que terminó al instante o sin
/// permiso): desconocido declarado, nunca inventado; la
/// observación degrada la instancia a `unknown` en vez de
/// inventar una identidad cuando falta el arranque. Los
/// atributos se capturan una sola vez: si el PID se reutiliza,
/// describen a la instancia observada, jamás al ocupante nuevo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessIdentity {
    pub pid: u32,
    pub start_ticks: Option<u64>,
    pub scope: Option<String>,
    /// UID real en la captura (`Uid:` de `/proc/<pid>/status`).
    pub uid: Option<u32>,
    /// Directorio de trabajo en la captura (`/proc/<pid>/cwd`).
    pub cwd: Option<PathBuf>,
    /// Ejecutable en la captura (`/proc/<pid>/exe`).
    pub exe: Option<PathBuf>,
}

impl ProcessIdentity {
    /// Generación de la instancia (BEG-120): el tiempo de
    /// arranque distingue incarnaciones del mismo PID —un
    /// reinicio, con el mismo o con otro PID, estrena
    /// generación y nunca se mezcla con la anterior—. Sin
    /// arranque capturado la generación es desconocida (`None`),
    /// jamás deducida.
    pub fn generation(&self) -> Option<u64> {
        self.start_ticks
    }

    /// ¿Es la misma incarnación que `other`? Solo afirmable con
    /// el mismo PID y el mismo arranque, ambos conocidos: con
    /// algún arranque desconocido no se afirma ni se niega.
    pub fn same_incarnation(&self, other: &ProcessIdentity) -> bool {
        self.pid == other.pid && self.start_ticks.is_some() && self.start_ticks == other.start_ticks
    }
}

/// Veredicto de relación entre dos identidades observadas
/// (BEG-120): «misma» solo con aplicación, ventana, PID y
/// generación conocidos e iguales; la diferencia acreditada
/// nombra el eje que difiere y la incógnita degrada a
/// `Unverifiable` nombrando el campo desconocido. Nunca se
/// mezcla una identidad con otra por parecido parcial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentityRelation {
    /// Mismos aplicación, ventana, PID y generación conocidos.
    Same,
    /// La aplicación difiere (ambas conocidas).
    DifferentApp,
    /// La ventana difiere (ambas conocidas).
    DifferentWindow,
    /// El PID difiere, o la generación difiere con el mismo PID
    /// (proceso reiniciado o PID reutilizado).
    DifferentProcess,
    /// Falta el campo nombrado en alguna de las dos: no se
    /// puede afirmar ni la igualdad ni la diferencia por él.
    Unverifiable(&'static str),
}

/// Identidad unificada de la aplicación observada (BEG-120):
/// la ventana consentida —aplicación y ventana/documento, ya
/// validadas por quien concede (el sello exacto de `atspi`, la
/// concesión de `tabhost`)— compuesta con la identidad de
/// proceso capturada. `app_name`/`window_id` son `None` cuando
/// no hay ventana consentida verificada: sin identidad de
/// ventana no se finge cobertura. UID, `cwd` y `exe` viajan
/// como atributos declarados de la instancia; los ejes que
/// discriminan entre identidades son aplicación, ventana, PID
/// y generación (el `cwd` puede cambiar en una misma instancia
/// y no discrimina).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObservedIdentity {
    pub app_name: Option<String>,
    pub window_id: Option<String>,
    pub process: ProcessIdentity,
}

impl ObservedIdentity {
    /// Compone desde el sello exacto de la ventana elegida. Un
    /// sello incompleto (sin aplicación o sin ventana) deja
    /// ambos campos desconocidos: no hay ventana consentida
    /// que declarar.
    pub fn from_seal(seal: &AppSeal, process: ProcessIdentity) -> Self {
        if seal.is_valid() {
            Self {
                app_name: Some(seal.app_name.clone()),
                window_id: Some(seal.window_id.clone()),
                process,
            }
        } else {
            Self {
                app_name: None,
                window_id: None,
                process,
            }
        }
    }

    /// Compone desde textos ya validados por quien concede la
    /// ventana (p. ej. el `documentId` de una concesión de
    /// `tabhost`): este módulo no revalida el alcance, solo
    /// declara lo que recibe; `None` es desconocido declarado.
    pub fn new(
        app_name: Option<String>,
        window_id: Option<String>,
        process: ProcessIdentity,
    ) -> Self {
        Self {
            app_name,
            window_id,
            process,
        }
    }

    /// Generación de la instancia de proceso (ver
    /// [`ProcessIdentity::generation`]).
    pub fn generation(&self) -> Option<u64> {
        self.process.generation()
    }

    /// Relación con `other` por ejes, en orden aplicación →
    /// ventana → proceso: el primer eje que difiere con datos
    /// conocidos decide; un eje desconocido en alguna de las
    /// dos degrada a `Unverifiable(campo)` sin afirmar nada
    /// sobre los ejes posteriores.
    pub fn relation(&self, other: &ObservedIdentity) -> IdentityRelation {
        match (&self.app_name, &other.app_name) {
            (Some(a), Some(b)) if a != b => return IdentityRelation::DifferentApp,
            (Some(_), Some(_)) => {}
            _ => return IdentityRelation::Unverifiable("app_name"),
        }
        match (&self.window_id, &other.window_id) {
            (Some(a), Some(b)) if a != b => return IdentityRelation::DifferentWindow,
            (Some(_), Some(_)) => {}
            _ => return IdentityRelation::Unverifiable("window_id"),
        }
        if self.process.pid != other.process.pid {
            return IdentityRelation::DifferentProcess;
        }
        match (self.process.generation(), other.process.generation()) {
            (Some(a), Some(b)) if a != b => IdentityRelation::DifferentProcess,
            (Some(_), Some(_)) => IdentityRelation::Same,
            _ => IdentityRelation::Unverifiable("generation"),
        }
    }

    /// JSON aditivo de la identidad unificada: cada campo
    /// desconocido va como `null` declarado, nunca omitido ni
    /// inventado. Una ruta no representable en UTF-8 se declara
    /// desconocida en vez de transcribirse con pérdida.
    pub fn to_json(&self) -> String {
        let mut out = String::from("{");
        // Los `opt_*_json` anteponen su coma separadora: el
        // primer campo la pierde para no emitir `{,…}`.
        out.push_str(opt_str_json("app_name", self.app_name.as_deref()).trim_start_matches(','));
        out.push_str(&opt_str_json("window_id", self.window_id.as_deref()));
        out.push_str(&format!(",\"pid\":{}", self.process.pid));
        out.push_str(&opt_u64_json("generation", self.generation()));
        out.push_str(&opt_u64_json("start_ticks", self.process.start_ticks));
        out.push_str(&opt_str_json("scope", self.process.scope.as_deref()));
        out.push_str(&opt_u64_json("uid", self.process.uid.map(u64::from)));
        out.push_str(&opt_path_json("cwd", self.process.cwd.as_deref()));
        out.push_str(&opt_path_json("exe", self.process.exe.as_deref()));
        out.push('}');
        out
    }
}

/// Cómo terminó la instancia observada respecto a la capturada.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstanceLiveness {
    /// El arranque coincide: sigue viva la misma instancia.
    Alive,
    /// `/proc/<pid>` ya no existe: la instancia terminó.
    Finished,
    /// El pid existe con otro arranque: reutilización del PID;
    /// la instancia anterior terminó y no se sigue a la nueva.
    Replaced,
    /// No se pudo verificar (sin arranque capturado o sin permiso).
    Unknown,
}

impl InstanceLiveness {
    pub fn as_str(self) -> &'static str {
        match self {
            InstanceLiveness::Alive => "alive",
            InstanceLiveness::Finished => "finished",
            InstanceLiveness::Replaced => "replaced",
            InstanceLiveness::Unknown => "unknown",
        }
    }
}

/// Una línea `some`/`full` de un fichero PSI ya parseada.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PsiLine {
    pub avg10: f64,
    pub avg60: f64,
    pub avg300: f64,
    pub total_us: u64,
}

/// Presión de un recurso (cpu/memoria/io) del grupo observado.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResourcePressure {
    pub some: PsiLine,
    pub full: PsiLine,
}

/// Instantánea PSI del ámbito elegido. Cada recurso es una
/// fuente independiente (BEG-099): `Ok` si su fichero se leyó
/// y se interpretó; `Err(motivo cerrado)` si faltaba, no era
/// legible o no interpretaba, sin descartar a los demás.
#[derive(Clone, Debug, PartialEq)]
pub struct PressureSnapshot {
    /// Ámbito cgroup v2 del que se leyó (p. ej. `/user.slice/...`).
    pub scope: String,
    pub cpu: Result<ResourcePressure, &'static str>,
    pub memory: Result<ResourcePressure, &'static str>,
    pub io: Result<ResourcePressure, &'static str>,
}

impl PressureSnapshot {
    /// Si al menos una fuente PSI trajo datos en esta lectura.
    fn any_available(&self) -> bool {
        self.cpu.is_ok() || self.memory.is_ok() || self.io.is_ok()
    }

    /// Primer motivo de ausencia en orden cpu→memory→io.
    /// Solo se invoca cuando ninguna fuente trajo datos.
    fn first_reason(&self) -> &'static str {
        match (&self.cpu, &self.memory, &self.io) {
            (Err(r), _, _) => r,
            (_, Err(r), _) => r,
            (_, _, Err(r)) => r,
            _ => "psi_missing",
        }
    }
}

/// Resultado de intentar leer la presión del grupo.
#[derive(Clone, Debug, PartialEq)]
pub enum PressureOutcome {
    /// Al menos una fuente PSI trajo datos; las ausentes
    /// quedan declaradas por recurso en la instantánea.
    Available(PressureSnapshot),
    /// Motivo cerrado: `psi_missing` (no existe el fichero PSI),
    /// `psi_unreadable` (sin permiso u otro error de lectura),
    /// `psi_parse_error` (contenido no interpretable) o
    /// `scope_unavailable` (se desconoce el ámbito del proceso).
    Unavailable {
        reason: &'static str,
        scope: Option<String>,
    },
}

/// Incrementos de `total` por línea PSI desde la línea base
/// del segmento vigente (grupo e instancia); ceros en la
/// primera observación de cada segmento.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PressureDeltas {
    pub cpu_some_us: u64,
    pub cpu_full_us: u64,
    pub memory_some_us: u64,
    pub memory_full_us: u64,
    pub io_some_us: u64,
    pub io_full_us: u64,
}

/// Una observación completa en un instante: identidad, veredicto
/// de instancia y presión del grupo (con sus incrementos).
#[derive(Clone, Debug)]
pub struct Observation {
    pub identity: ProcessIdentity,
    pub current_scope: Option<String>,
    pub scope_changed: bool,
    pub liveness: InstanceLiveness,
    /// Detalle cerrado: `same_instance`, `exited`, `pid_reused`,
    /// `start_unavailable` o `proc_unreadable`.
    pub detail: &'static str,
    pub pid_reused: bool,
    pub pressure: PressureOutcome,
    pub deltas: Option<PressureDeltas>,
}

/// Línea base de presión de un segmento continuo: el grupo
/// leído y si la instancia ya fue sustituida. Cambiar de grupo
/// o entrar en `replaced` abre un segmento nuevo (BEG-052), y
/// la base se invalida antes de leer el PSI del segmento nuevo
/// aunque esa lectura falle (BEG-099). Cada contador es
/// `Some` solo si su fuente ya aportó datos en este segmento.
struct PressureBaseline {
    scope: Option<String>,
    replaced: bool,
    totals: [Option<u64>; 6],
}

/// Vigía de la instancia de un hijo de esta sesión: conserva la
/// identidad capturada al lanzar y la línea base de presión del
/// segmento vigente para expresar los cambios. Las raíces
/// `/proc` y cgroup son inyectables para pruebas deterministas
/// con árboles falsos; en producción son las del sistema.
pub struct ProcessWatch {
    proc_root: PathBuf,
    cgroup_root: PathBuf,
    identity: ProcessIdentity,
    baseline: Mutex<Option<PressureBaseline>>,
}

impl ProcessWatch {
    /// Captura la identidad del `pid` recién lanzado leyendo el
    /// sistema real. Nunca lee cmdline/environ; `cwd`, `exe` y
    /// UID solo de este pid consentido, solo aquí (BEG-120).
    pub fn system(pid: u32) -> Self {
        Self::with_roots(Path::new(PROC_ROOT), Path::new(CGROUP_ROOT), pid)
    }

    /// Como [`ProcessWatch::system`] con raíces inyectables.
    /// La captura es única, en el lanzamiento: `observe` jamás
    /// relee UID/`cwd`/`exe`, así un PID reutilizado nunca
    /// mezcla los atributos del ocupante nuevo con los de la
    /// instancia observada.
    pub fn with_roots(proc_root: &Path, cgroup_root: &Path, pid: u32) -> Self {
        let identity = ProcessIdentity {
            pid,
            start_ticks: read_start_ticks(proc_root, pid).ok(),
            scope: read_scope(proc_root, pid),
            uid: read_uid(proc_root, pid),
            cwd: read_link_path(proc_root, pid, "cwd"),
            exe: read_link_path(proc_root, pid, "exe"),
        };
        Self {
            proc_root: proc_root.to_path_buf(),
            cgroup_root: cgroup_root.to_path_buf(),
            identity,
            baseline: Mutex::new(None),
        }
    }

    // Lo ejercitan las pruebas del módulo; `serve` solo observa.
    #[allow(dead_code)]
    pub fn identity(&self) -> &ProcessIdentity {
        &self.identity
    }

    /// Observa la instancia ahora mismo y la presión de su grupo.
    /// Cada llamada relee `/proc` y el PSI: es una consulta bajo
    /// demanda, sin hilo ni muestreo en segundo plano.
    pub fn observe(&self) -> Observation {
        let pid = self.identity.pid;
        let current_start = read_start_ticks(&self.proc_root, pid);
        let current_scope = read_scope(&self.proc_root, pid);
        let (liveness, detail, pid_reused) = match current_start {
            Ok(now) => match self.identity.start_ticks {
                Some(captured) if now == captured => {
                    (InstanceLiveness::Alive, "same_instance", false)
                }
                Some(_) => (InstanceLiveness::Replaced, "pid_reused", true),
                None => (InstanceLiveness::Unknown, "start_unavailable", false),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                (InstanceLiveness::Finished, "exited", false)
            }
            Err(_) => (InstanceLiveness::Unknown, "proc_unreadable", false),
        };
        let scope_changed = matches!(
            (&self.identity.scope, &current_scope),
            (Some(a), Some(b)) if a != b
        );
        // Del grupo de la instancia observada, nunca del ocupante
        // nuevo tras una reutilización: si sigue viva se lee su
        // ámbito actual; si fue sustituida, solo el capturado
        // (desconocido explícito si no se capturó, BEG-099);
        // en el resto manda el capturado y el actual suple su
        // ausencia. Cada fuente (stat, cgroup, cada PSI) se lee
        // siempre: que falte una no descarta a las demás.
        let replaced = liveness == InstanceLiveness::Replaced;
        let pressure_scope = match liveness {
            InstanceLiveness::Alive => current_scope
                .clone()
                .or_else(|| self.identity.scope.clone()),
            InstanceLiveness::Replaced => self.identity.scope.clone(),
            _ => self
                .identity
                .scope
                .clone()
                .or_else(|| current_scope.clone()),
        };
        // BEG-099 AC1: ante un segmento nuevo (otro grupo —o
        // desconocido— o entrada en `replaced`) la base se
        // invalida **antes** de leer el PSI, aunque luego
        // falten datos: así, un grupo intermedio sin lectura
        // no deja una base vieja contra la que restar al
        // volver al grupo anterior (AC2).
        self.invalidate_if_segment_changed(&pressure_scope, replaced);
        let (pressure, deltas) = match pressure_scope {
            None => (
                PressureOutcome::Unavailable {
                    reason: "scope_unavailable",
                    scope: None,
                },
                None,
            ),
            Some(scope) => {
                let snapshot = read_pressure(&self.cgroup_root, &scope);
                if snapshot.any_available() {
                    let deltas = self.update_deltas(&snapshot, replaced);
                    (PressureOutcome::Available(snapshot), Some(deltas))
                } else {
                    (
                        PressureOutcome::Unavailable {
                            reason: snapshot.first_reason(),
                            scope: Some(scope),
                        },
                        None,
                    )
                }
            }
        };
        Observation {
            identity: self.identity.clone(),
            current_scope,
            scope_changed,
            liveness,
            detail,
            pid_reused,
            pressure,
            deltas,
        }
    }

    /// Descarta la base si el segmento que se va a leer (grupo
    /// y marca de sustitución) no es el de la base vigente.
    /// Se llama antes de leer el PSI (BEG-099 AC1), para que
    /// la invalidación ocurra aunque la lectura no traiga
    /// datos de ninguna fuente.
    fn invalidate_if_segment_changed(&self, scope: &Option<String>, replaced: bool) {
        let mut baseline = self.baseline.lock().unwrap();
        let stale = match baseline.as_ref() {
            Some(b) => b.replaced != replaced || &b.scope != scope,
            None => false,
        };
        if stale {
            *baseline = None;
        }
    }

    fn update_deltas(&self, snapshot: &PressureSnapshot, replaced: bool) -> PressureDeltas {
        let two = |r: &Result<ResourcePressure, &'static str>| {
            (
                r.as_ref().ok().map(|p| p.some.total_us),
                r.as_ref().ok().map(|p| p.full.total_us),
            )
        };
        let (cpu_s, cpu_f) = two(&snapshot.cpu);
        let (mem_s, mem_f) = two(&snapshot.memory);
        let (io_s, io_f) = two(&snapshot.io);
        let totals: [Option<u64>; 6] = [cpu_s, cpu_f, mem_s, mem_f, io_s, io_f];
        let mut baseline = self.baseline.lock().unwrap();
        // Segmento nuevo si no hay base o si esta no es del
        // grupo/estado leído (la invalidación previa de
        // `observe` ya lo cubre; esto es la red defensiva).
        // En cada recurso: sin base previa en este segmento o
        // con el contador retrocedido (grupo recreado), la
        // muestra fija la base con incremento cero; un recurso
        // ausente ahora conserva su base del segmento y su
        // incremento se declara cero en esta lectura. Nunca
        // se resta entre grupos ni procesos distintos (BEG-052).
        let restart = match baseline.as_ref() {
            None => true,
            Some(b) => {
                b.scope.as_deref() != Some(snapshot.scope.as_str()) || b.replaced != replaced
            }
        };
        if restart {
            *baseline = Some(PressureBaseline {
                scope: Some(snapshot.scope.clone()),
                replaced,
                totals,
            });
        }
        let mut deltas = [0u64; 6];
        {
            let base = baseline
                .as_mut()
                .expect("base vigente tras reiniciar si hacía falta");
            for i in 0..6 {
                match (totals[i], base.totals[i]) {
                    (Some(cur), Some(prev)) if cur >= prev => deltas[i] = cur - prev,
                    (Some(cur), _) => base.totals[i] = Some(cur),
                    (None, _) => {}
                }
            }
        }
        PressureDeltas {
            cpu_some_us: deltas[0],
            cpu_full_us: deltas[1],
            memory_some_us: deltas[2],
            memory_full_us: deltas[3],
            io_some_us: deltas[4],
            io_full_us: deltas[5],
        }
    }
}

/// Lee el tiempo de arranque (campo 22) de `/proc/<pid>/stat`.
/// Solo se lee ese fichero: jamás `cmdline` ni `environ`.
fn read_start_ticks(proc_root: &Path, pid: u32) -> io::Result<u64> {
    let content = std::fs::read_to_string(proc_root.join(pid.to_string()).join("stat"))?;
    parse_stat_start(&content)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "stat sin campo 22"))
}

/// Extrae el campo 22 de una línea `stat`. El `comm` entre
/// paréntesis puede contener espacios y paréntesis, así que el
/// resto de campos se cuenta desde el **último** `)`: el primer
/// token tras él es el campo 3 (`state`) y el 22 es el índice 19.
fn parse_stat_start(content: &str) -> Option<u64> {
    let close = content.rfind(')')?;
    let rest = content.get(close + 1..)?;
    rest.split_whitespace().nth(19)?.parse::<u64>().ok()
}

/// Lee el ámbito cgroup v2 unificado (`0::/ruta`) de
/// `/proc/<pid>/cgroup`. `None` si no se puede leer o si solo
/// hay jerarquías v1 (sin línea `0::`): degradación declarada.
fn read_scope(proc_root: &Path, pid: u32) -> Option<String> {
    let content = std::fs::read_to_string(proc_root.join(pid.to_string()).join("cgroup")).ok()?;
    parse_cgroup_scope(&content)
}

/// Lee el UID real de `/proc/<pid>/status` (primer campo de
/// la línea `Uid:`). `None` si el fichero no se puede leer o
/// la línea no interpreta: desconocido declarado (BEG-120).
/// Solo se invoca en la captura del pid consentido.
fn read_uid(proc_root: &Path, pid: u32) -> Option<u32> {
    let content = std::fs::read_to_string(proc_root.join(pid.to_string()).join("status")).ok()?;
    parse_status_uid(&content)
}

fn parse_status_uid(content: &str) -> Option<u32> {
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            return rest.split_whitespace().next()?.parse::<u32>().ok();
        }
    }
    None
}

/// Lee el enlace `cwd`/`exe` de `/proc/<pid>/`. `None` si no
/// se puede leer (sin permiso, proceso desaparecido): el
/// atributo queda desconocido declarado, jamás deducido de
/// otro proceso. Solo se invoca en la captura (BEG-120). En
/// procfs real, un ejecutable borrado en ejecución llega con
/// el sufijo ` (deleted)` del kernel y se declara tal cual.
fn read_link_path(proc_root: &Path, pid: u32, name: &str) -> Option<PathBuf> {
    std::fs::read_link(proc_root.join(pid.to_string()).join(name)).ok()
}

fn parse_cgroup_scope(content: &str) -> Option<String> {
    for line in content.lines() {
        if let Some(path) = line.strip_prefix("0::") {
            let path = path.trim();
            if !path.is_empty() {
                return Some(path.to_string());
            }
        }
    }
    None
}

/// Lee el PSI del ámbito por fuentes independientes
/// (`cpu`/`memory`/`io`): el motivo cerrado de una fuente
/// ausente no descarta a las demás (BEG-099 AC3).
fn read_pressure(cgroup_root: &Path, scope: &str) -> PressureSnapshot {
    let dir = cgroup_root.join(scope.trim_start_matches('/'));
    PressureSnapshot {
        scope: scope.to_string(),
        cpu: read_psi_file(&dir.join("cpu.pressure")),
        memory: read_psi_file(&dir.join("memory.pressure")),
        io: read_psi_file(&dir.join("io.pressure")),
    }
}

fn read_psi_file(path: &Path) -> Result<ResourcePressure, &'static str> {
    let content = match std::fs::read_to_string(path) {
        Ok(c) => c,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err("psi_missing"),
        Err(_) => return Err("psi_unreadable"),
    };
    parse_pressure(&content).ok_or("psi_parse_error")
}

/// Parsea un fichero PSI (`some avg10=… total=…` + `full …`).
/// `None` si falta alguna línea o algún valor no interpreta.
fn parse_pressure(content: &str) -> Option<ResourcePressure> {
    let mut some = None;
    let mut full = None;
    for line in content.lines() {
        let mut parts = line.split_whitespace();
        let kind = match parts.next() {
            Some(k) => k,
            None => continue,
        };
        let parsed = parse_psi_line(parts)?;
        match kind {
            "some" => some = Some(parsed),
            "full" => full = Some(parsed),
            _ => {}
        }
    }
    Some(ResourcePressure {
        some: some?,
        full: full?,
    })
}

fn parse_psi_line<'a>(tokens: impl Iterator<Item = &'a str>) -> Option<PsiLine> {
    let (mut avg10, mut avg60, mut avg300, mut total) = (None, None, None, None);
    for token in tokens {
        if let Some(v) = token.strip_prefix("avg10=") {
            avg10 = v.parse::<f64>().ok();
        } else if let Some(v) = token.strip_prefix("avg60=") {
            avg60 = v.parse::<f64>().ok();
        } else if let Some(v) = token.strip_prefix("avg300=") {
            avg300 = v.parse::<f64>().ok();
        } else if let Some(v) = token.strip_prefix("total=") {
            total = v.parse::<u64>().ok();
        }
    }
    Some(PsiLine {
        avg10: avg10?,
        avg60: avg60?,
        avg300: avg300?,
        total_us: total?,
    })
}

impl Observation {
    /// JSON aditivo de `GET /process`: primero el estado básico
    /// de la sesión (el mismo de `/status`, siempre presente) y
    /// después la instancia observada y la presión del grupo.
    /// Ningún campo lleva argv ni entorno; `cwd`/`exe`/`uid`
    /// (BEG-120) son solo los capturados del hijo consentido y
    /// figuran como `null` cuando no pudieron leerse.
    pub fn to_json(&self, state: SessionState) -> String {
        let mut out = String::from("{");
        out.push_str(&state_fields(state));
        out.push_str(",\"process\":{");
        out.push_str(&format!("\"pid\":{}", self.identity.pid));
        out.push_str(&opt_u64_json("start_ticks", self.identity.start_ticks));
        // BEG-120: generación (= arranque) y atributos de la
        // captura; desconocido declarado como `null`.
        out.push_str(&opt_u64_json("generation", self.identity.generation()));
        out.push_str(&opt_str_json("scope", self.identity.scope.as_deref()));
        out.push_str(&opt_str_json(
            "current_scope",
            self.current_scope.as_deref(),
        ));
        out.push_str(&opt_u64_json("uid", self.identity.uid.map(u64::from)));
        out.push_str(&opt_path_json("cwd", self.identity.cwd.as_deref()));
        out.push_str(&opt_path_json("exe", self.identity.exe.as_deref()));
        out.push_str(&format!(",\"scope_changed\":{}", self.scope_changed));
        out.push_str(&format!(
            ",\"instance\":\"{}\",\"detail\":\"{}\",\"pid_reused\":{}",
            self.liveness.as_str(),
            self.detail,
            self.pid_reused
        ));
        out.push('}');
        out.push_str(",\"pressure\":");
        out.push_str(&self.pressure_json());
        out.push('}');
        out
    }

    fn pressure_json(&self) -> String {
        match &self.pressure {
            PressureOutcome::Available(s) => {
                let d = self.deltas.unwrap_or_default();
                let mut missing: Vec<String> = Vec::new();
                let cpu =
                    resource_or_null(&s.cpu, "cpu", d.cpu_some_us, d.cpu_full_us, &mut missing);
                let memory = resource_or_null(
                    &s.memory,
                    "memory",
                    d.memory_some_us,
                    d.memory_full_us,
                    &mut missing,
                );
                let io = resource_or_null(&s.io, "io", d.io_some_us, d.io_full_us, &mut missing);
                let missing_field = if missing.is_empty() {
                    String::new()
                } else {
                    format!(",\"missing\":{{{}}}", missing.join(","))
                };
                format!(
                    "{{\"available\":true,\"origin\":\"cgroup_v2:{}\",\
                     \"attribution\":\"group_pressure_not_attributed_to_command\",\
                     \"cpu\":{},\"memory\":{},\"io\":{}{}}}",
                    escape_json(&s.scope),
                    cpu,
                    memory,
                    io,
                    missing_field,
                )
            }
            PressureOutcome::Unavailable { reason, scope } => {
                let origin = match scope {
                    Some(s) => format!("\"cgroup_v2:{}\"", escape_json(s)),
                    None => "null".to_string(),
                };
                format!(
                    "{{\"available\":false,\"reason\":\"{reason}\",\"origin\":{origin},\
                     \"attribution\":\"group_pressure_not_attributed_to_command\"}}"
                )
            }
        }
    }
}

/// Respuesta degradada sin identidad capturada (el hijo aún no
/// se lanzó o su captura quedó vacía): solo el estado básico.
pub fn unavailable_json(state: SessionState) -> String {
    format!(
        "{{{},\"process\":null,\"pressure\":{{\"available\":false,\
         \"reason\":\"scope_unavailable\",\"origin\":null,\
         \"attribution\":\"group_pressure_not_attributed_to_command\"}}}}",
        state_fields(state)
    )
}

/// Campos `state`/`outcome` con el mismo formato que `/status`.
fn state_fields(state: SessionState) -> String {
    match state {
        SessionState::Running => "\"state\":\"running\"".to_string(),
        SessionState::Finished(Outcome::Success) => {
            "\"state\":\"finished\",\"outcome\":\"success\",\"code\":0".to_string()
        }
        SessionState::Finished(Outcome::ExitCode(code)) => {
            format!("\"state\":\"finished\",\"outcome\":\"exit_code\",\"code\":{code}")
        }
        SessionState::Finished(Outcome::Signal(signal)) => {
            format!("\"state\":\"finished\",\"outcome\":\"signal\",\"signal\":{signal}")
        }
    }
}

fn opt_u64_json(key: &str, value: Option<u64>) -> String {
    match value {
        Some(v) => format!(",\"{key}\":{v}"),
        None => format!(",\"{key}\":null"),
    }
}

fn opt_str_json(key: &str, value: Option<&str>) -> String {
    match value {
        Some(v) => format!(",\"{key}\":\"{}\"", escape_json(v)),
        None => format!(",\"{key}\":null"),
    }
}

/// Ruta como cadena JSON, o `null` si no hay ruta o no es
/// UTF-8 válido: lo no representable sin pérdida se declara
/// desconocido, nunca transcrito con pérdida (BEG-120).
fn opt_path_json(key: &str, value: Option<&Path>) -> String {
    match value.and_then(|p| p.to_str()) {
        Some(v) => format!(",\"{key}\":\"{}\"", escape_json(v)),
        None => format!(",\"{key}\":null"),
    }
}

fn line_json(line: &PsiLine) -> String {
    format!(
        "{{\"avg10\":{},\"avg60\":{},\"avg300\":{},\"total_us\":{}}}",
        line.avg10, line.avg60, line.avg300, line.total_us
    )
}

/// JSON de un recurso presente, o `null` anotando su motivo
/// cerrado en `missing` (BEG-099: la fuente ausente se declara
/// sin descartar a las demás).
fn resource_or_null(
    r: &Result<ResourcePressure, &'static str>,
    name: &str,
    delta_some: u64,
    delta_full: u64,
    missing: &mut Vec<String>,
) -> String {
    match r {
        Ok(p) => resource_json(p, delta_some, delta_full),
        Err(reason) => {
            missing.push(format!("\"{name}\":\"{reason}\""));
            "null".to_string()
        }
    }
}

fn resource_json(r: &ResourcePressure, delta_some: u64, delta_full: u64) -> String {
    format!(
        "{{\"some\":{},\"full\":{},\"delta_some_total_us\":{delta_some},\
         \"delta_full_total_us\":{delta_full}}}",
        line_json(&r.some),
        line_json(&r.full)
    )
}

/// Escape mínimo para el ámbito cgroup (ruta del kernel, sin
/// sorpresas habituales; se escapa igual por construcción).
fn escape_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fake_roots(tag: &str) -> (PathBuf, PathBuf) {
        let base =
            std::env::temp_dir().join(format!("begira-proc-test-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let proc_root = base.join("proc");
        let cg_root = base.join("cgroup");
        fs::create_dir_all(&proc_root).unwrap();
        fs::create_dir_all(&cg_root).unwrap();
        (proc_root, cg_root)
    }

    fn write_stat(proc_root: &Path, pid: u32, start: u64) {
        let dir = proc_root.join(pid.to_string());
        fs::create_dir_all(&dir).unwrap();
        // Tokens tras `comm`: campo 3..22; el índice 19 es el arranque.
        let line = format!(
            "{pid} (sleep) S 1 1 1 0 -1 4194304 0 0 0 0 0 0 0 0 20 0 1 0 {start} 100000 100\n"
        );
        fs::write(dir.join("stat"), line).unwrap();
    }

    fn write_scope(proc_root: &Path, pid: u32, scope: &str) {
        let dir = proc_root.join(pid.to_string());
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("cgroup"), format!("0::{scope}\n")).unwrap();
    }

    fn write_status(proc_root: &Path, pid: u32, uid: u32) {
        let dir = proc_root.join(pid.to_string());
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("status"),
            format!("Name:\tsleep\nUid:\t{uid}\t{uid}\t{uid}\t{uid}\n"),
        )
        .unwrap();
    }

    #[cfg(unix)]
    fn link_in(proc_root: &Path, pid: u32, name: &str, target: &str) {
        let dir = proc_root.join(pid.to_string());
        fs::create_dir_all(&dir).unwrap();
        let link = dir.join(name);
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink(target, &link).unwrap();
    }

    fn identidad(pid: u32, start: Option<u64>) -> ProcessIdentity {
        ProcessIdentity {
            pid,
            start_ticks: start,
            scope: Some(SCOPE_A.to_string()),
            uid: Some(1000),
            cwd: Some(PathBuf::from("/work/app-a")),
            exe: Some(PathBuf::from("/usr/bin/app-a")),
        }
    }

    fn write_pressure(cg_root: &Path, scope: &str, totals: (u64, u64, u64)) {
        let dir = cg_root.join(scope.trim_start_matches('/'));
        fs::create_dir_all(&dir).unwrap();
        let body = |t: u64| {
            format!(
                "some avg10=1.50 avg60=2.25 avg300=3.00 total={t}\n\
                 full avg10=0.50 avg60=0.25 avg300=0.00 total={}\n",
                t / 2
            )
        };
        fs::write(dir.join("cpu.pressure"), body(totals.0)).unwrap();
        fs::write(dir.join("memory.pressure"), body(totals.1)).unwrap();
        fs::write(dir.join("io.pressure"), body(totals.2)).unwrap();
    }

    const SCOPE_A: &str = "/user.slice/begira-a.scope";
    const SCOPE_B: &str = "/user.slice/begira-b.scope";
    const SCOPE_C: &str = "/user.slice/begira-c.scope";

    #[test]
    fn alive_same_instance_with_group_pressure() {
        let (proc_root, cg_root) = fake_roots("alive");
        write_stat(&proc_root, 4242, 777);
        write_scope(&proc_root, 4242, SCOPE_A);
        write_pressure(&cg_root, SCOPE_A, (1_000_000, 2_000_000, 3_000_000));
        let watch = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        assert_eq!(watch.identity().start_ticks, Some(777));
        assert_eq!(watch.identity().scope.as_deref(), Some(SCOPE_A));
        let obs = watch.observe();
        assert_eq!(obs.liveness, InstanceLiveness::Alive);
        assert_eq!(obs.detail, "same_instance");
        assert!(!obs.pid_reused);
        match &obs.pressure {
            PressureOutcome::Available(s) => {
                assert_eq!(s.scope, SCOPE_A);
                let cpu = s.cpu.as_ref().expect("cpu presente");
                assert_eq!(cpu.some.total_us, 1_000_000);
                assert_eq!(cpu.some.avg10, 1.5);
            }
            other => panic!("presión disponible esperada: {other:?}"),
        }
        let json = obs.to_json(SessionState::Running);
        assert!(json.contains("\"state\":\"running\""), "{json}");
        assert!(json.contains("\"instance\":\"alive\""), "{json}");
        assert!(json.contains("\"pid\":4242"), "{json}");
        assert!(json.contains("\"start_ticks\":777"), "{json}");
        assert!(
            json.contains("\"attribution\":\"group_pressure_not_attributed_to_command\""),
            "{json}"
        );
        // Primera observación: incrementos a cero (línea base).
        assert!(json.contains("\"delta_some_total_us\":0"), "{json}");
    }

    #[test]
    fn pressure_deltas_show_changes_since_first_observation() {
        let (proc_root, cg_root) = fake_roots("deltas");
        write_stat(&proc_root, 4242, 777);
        write_scope(&proc_root, 4242, SCOPE_A);
        write_pressure(&cg_root, SCOPE_A, (1_000_000, 2_000_000, 3_000_000));
        let watch = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        let _ = watch.observe();
        write_pressure(&cg_root, SCOPE_A, (1_005_000, 2_000_000, 3_500_000));
        let obs = watch.observe();
        let d = obs.deltas.expect("deltas en segunda observación");
        assert_eq!(d.cpu_some_us, 5_000);
        assert_eq!(d.memory_some_us, 0);
        assert_eq!(d.io_some_us, 500_000);
        let json = obs.to_json(SessionState::Running);
        assert!(json.contains("\"delta_some_total_us\":5000"), "{json}");
    }

    #[test]
    fn finished_when_proc_entry_gone() {
        let (proc_root, cg_root) = fake_roots("finished");
        write_stat(&proc_root, 4242, 777);
        write_scope(&proc_root, 4242, SCOPE_A);
        write_pressure(&cg_root, SCOPE_A, (1_000_000, 2_000_000, 3_000_000));
        let watch = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        fs::remove_dir_all(proc_root.join("4242")).unwrap();
        let obs = watch.observe();
        assert_eq!(obs.liveness, InstanceLiveness::Finished);
        assert_eq!(obs.detail, "exited");
        assert!(!obs.pid_reused);
        // La presión del grupo capturado sigue leyéndose: el
        // grupo puede sobrevivir a la instancia observada.
        assert!(matches!(obs.pressure, PressureOutcome::Available(_)));
        let json = obs.to_json(SessionState::Finished(Outcome::Success));
        assert!(json.contains("\"outcome\":\"success\""), "{json}");
        assert!(json.contains("\"instance\":\"finished\""), "{json}");
    }

    #[test]
    fn pid_reused_is_declared_and_not_followed() {
        // Reutilización simulada del PID: mismo pid, otro arranque.
        let (proc_root, cg_root) = fake_roots("reused");
        write_stat(&proc_root, 4242, 777);
        write_scope(&proc_root, 4242, SCOPE_A);
        write_pressure(&cg_root, SCOPE_A, (1_000_000, 2_000_000, 3_000_000));
        // El ocupante nuevo vive en otro grupo con otra presión.
        write_pressure(&cg_root, SCOPE_B, (9_000_000, 9_000_000, 9_000_000));
        let watch = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        // El proceso original muere y el kernel reasigna el pid.
        write_stat(&proc_root, 4242, 888);
        write_scope(&proc_root, 4242, SCOPE_B);
        let obs = watch.observe();
        assert_eq!(obs.liveness, InstanceLiveness::Replaced);
        assert_eq!(obs.detail, "pid_reused");
        assert!(obs.pid_reused);
        // La presión se lee del grupo capturado, no del nuevo:
        // la instancia anterior no se sigue al nuevo ocupante.
        match &obs.pressure {
            PressureOutcome::Available(s) => {
                assert_eq!(s.scope, SCOPE_A);
                assert_eq!(
                    s.cpu.as_ref().expect("cpu presente").some.total_us,
                    1_000_000
                );
            }
            other => panic!("presión del grupo capturado esperada: {other:?}"),
        }
        let json = obs.to_json(SessionState::Finished(Outcome::Success));
        assert!(json.contains("\"instance\":\"replaced\""), "{json}");
        assert!(json.contains("\"pid_reused\":true"), "{json}");
        assert!(!json.contains("\"instance\":\"alive\""), "{json}");
        assert!(!json.contains("9000000"), "{json}");
    }

    #[test]
    fn unknown_start_at_capture_degrades_instance_only() {
        let (proc_root, cg_root) = fake_roots("unknown-start");
        // Nada capturable al lanzar (hijo ya salido al capturar).
        let watch = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        assert_eq!(watch.identity().start_ticks, None);
        write_stat(&proc_root, 4242, 777);
        write_scope(&proc_root, 4242, SCOPE_A);
        write_pressure(&cg_root, SCOPE_A, (1_000_000, 2_000_000, 3_000_000));
        let obs = watch.observe();
        assert_eq!(obs.liveness, InstanceLiveness::Unknown);
        assert_eq!(obs.detail, "start_unavailable");
        // El estado básico de la sesión se conserva (AC#3).
        let json = obs.to_json(SessionState::Running);
        assert!(json.contains("\"state\":\"running\""), "{json}");
        assert!(json.contains("\"start_ticks\":null"), "{json}");
        // BEG-120: sin arranque capturado la generación también
        // queda desconocida declarada, nunca deducida.
        assert!(json.contains("\"generation\":null"), "{json}");
    }

    #[test]
    fn unreadable_proc_is_unknown_not_finished() {
        let (proc_root, cg_root) = fake_roots("unreadable");
        write_stat(&proc_root, 4242, 777);
        write_scope(&proc_root, 4242, SCOPE_A);
        write_pressure(&cg_root, SCOPE_A, (1_000_000, 2_000_000, 3_000_000));
        let watch = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        let stat = proc_root.join("4242").join("stat");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&stat, fs::Permissions::from_mode(0o000)).unwrap();
        }
        let obs = watch.observe();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&stat, fs::Permissions::from_mode(0o644));
        }
        assert_eq!(obs.liveness, InstanceLiveness::Unknown);
        assert_eq!(obs.detail, "proc_unreadable");
        let json = obs.to_json(SessionState::Running);
        assert!(json.contains("\"instance\":\"unknown\""), "{json}");
    }

    #[test]
    fn missing_psi_degrades_pressure_instance_stays_alive() {
        let (proc_root, cg_root) = fake_roots("psi-missing");
        write_stat(&proc_root, 4242, 777);
        write_scope(&proc_root, 4242, SCOPE_A);
        // Sin ficheros de presión en el grupo: kernel sin PSI o
        // grupo sin controladores — se declara, no se inventa.
        let watch = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        let obs = watch.observe();
        assert_eq!(obs.liveness, InstanceLiveness::Alive);
        match &obs.pressure {
            PressureOutcome::Unavailable { reason, scope } => {
                assert_eq!(*reason, "psi_missing");
                assert_eq!(scope.as_deref(), Some(SCOPE_A));
            }
            other => panic!("psi_missing esperado: {other:?}"),
        }
        let json = obs.to_json(SessionState::Running);
        assert!(json.contains("\"available\":false"), "{json}");
        assert!(json.contains("\"reason\":\"psi_missing\""), "{json}");
        assert!(json.contains("\"instance\":\"alive\""), "{json}");
    }

    #[test]
    fn unreadable_psi_degrades_pressure() {
        let (proc_root, cg_root) = fake_roots("psi-unreadable");
        write_stat(&proc_root, 4242, 777);
        write_scope(&proc_root, 4242, SCOPE_A);
        write_pressure(&cg_root, SCOPE_A, (1_000_000, 2_000_000, 3_000_000));
        let cpu_file = cg_root
            .join(SCOPE_A.trim_start_matches('/'))
            .join("cpu.pressure");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&cpu_file, fs::Permissions::from_mode(0o000)).unwrap();
        }
        let watch = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        let obs = watch.observe();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&cpu_file, fs::Permissions::from_mode(0o644));
        }
        assert_eq!(obs.liveness, InstanceLiveness::Alive);
        // BEG-099 AC3: la fuente ilegible se declara por
        // recurso sin descartar a las demás de la lectura.
        #[cfg(unix)]
        match &obs.pressure {
            PressureOutcome::Available(s) => {
                assert_eq!(s.cpu, Err("psi_unreadable"));
                assert!(s.memory.is_ok(), "memory conservada: {s:?}");
                assert!(s.io.is_ok(), "io conservada: {s:?}");
            }
            other => panic!("disponible parcial esperado: {other:?}"),
        }
        #[cfg(not(unix))]
        match &obs.pressure {
            PressureOutcome::Unavailable { reason, .. } => {
                assert_eq!(*reason, "psi_unreadable");
            }
            other => panic!("psi_unreadable esperado: {other:?}"),
        }
    }

    #[test]
    fn unknown_scope_degrades_pressure_only() {
        let (proc_root, cg_root) = fake_roots("no-scope");
        write_stat(&proc_root, 4242, 777);
        // Sin fichero cgroup: ámbito desconocido en captura y lectura.
        let watch = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        assert_eq!(watch.identity().scope, None);
        let obs = watch.observe();
        assert_eq!(obs.liveness, InstanceLiveness::Alive);
        match &obs.pressure {
            PressureOutcome::Unavailable { reason, scope } => {
                assert_eq!(*reason, "scope_unavailable");
                assert_eq!(*scope, None);
            }
            other => panic!("scope_unavailable esperado: {other:?}"),
        }
        let json = obs.to_json(SessionState::Running);
        assert!(json.contains("\"scope\":null"), "{json}");
        assert!(json.contains("\"state\":\"running\""), "{json}");
    }

    #[test]
    fn scope_change_same_instance_reads_new_group() {
        let (proc_root, cg_root) = fake_roots("scope-changed");
        write_stat(&proc_root, 4242, 777);
        write_scope(&proc_root, 4242, SCOPE_A);
        write_pressure(&cg_root, SCOPE_A, (1_000_000, 2_000_000, 3_000_000));
        write_pressure(&cg_root, SCOPE_B, (7_000_000, 8_000_000, 9_000_000));
        let watch = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        // La misma instancia (mismo arranque) cambia de grupo.
        write_scope(&proc_root, 4242, SCOPE_B);
        let obs = watch.observe();
        assert_eq!(obs.liveness, InstanceLiveness::Alive);
        assert!(obs.scope_changed);
        match &obs.pressure {
            PressureOutcome::Available(s) => {
                assert_eq!(s.scope, SCOPE_B);
                assert_eq!(
                    s.cpu.as_ref().expect("cpu presente").some.total_us,
                    7_000_000
                );
            }
            other => panic!("presión del grupo actual esperada: {other:?}"),
        }
        let json = obs.to_json(SessionState::Running);
        assert!(json.contains("\"scope_changed\":true"), "{json}");
    }

    #[test]
    fn migration_to_higher_counters_is_not_a_peak_and_return_resets_too() {
        // BEG-052: A→B con contadores acumulados mayores en B no
        // debe restar A de B (pico falso); la primera observación
        // en B fija la base (delta cero) y las siguientes solo
        // suman muestras de B. El regreso B→A reinicia igual.
        let (proc_root, cg_root) = fake_roots("migra-ab");
        write_stat(&proc_root, 4242, 777);
        write_scope(&proc_root, 4242, SCOPE_A);
        write_pressure(&cg_root, SCOPE_A, (1_000_000, 2_000_000, 3_000_000));
        write_pressure(&cg_root, SCOPE_B, (7_000_000, 8_000_000, 9_000_000));
        let watch = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        let obs = watch.observe();
        assert_eq!(obs.deltas, Some(PressureDeltas::default()));
        write_pressure(&cg_root, SCOPE_A, (1_005_000, 2_000_000, 3_000_000));
        let obs = watch.observe();
        assert_eq!(obs.deltas.expect("delta en A").cpu_some_us, 5_000);
        // La misma instancia se traslada de A a B.
        write_scope(&proc_root, 4242, SCOPE_B);
        let obs = watch.observe();
        assert_eq!(obs.liveness, InstanceLiveness::Alive);
        assert!(obs.scope_changed);
        match &obs.pressure {
            PressureOutcome::Available(s) => assert_eq!(s.scope, SCOPE_B),
            other => panic!("presión de B esperada: {other:?}"),
        }
        assert_eq!(
            obs.deltas,
            Some(PressureDeltas::default()),
            "la transición A→B no resta contadores de A"
        );
        // Incrementos posteriores: solo muestras de B.
        write_pressure(&cg_root, SCOPE_B, (7_005_000, 8_000_000, 9_500_000));
        let obs = watch.observe();
        let d = obs.deltas.expect("delta en B");
        assert_eq!(d.cpu_some_us, 5_000);
        assert_eq!(d.memory_some_us, 0);
        assert_eq!(d.io_some_us, 500_000);
        // Regreso B→A: también base nueva, sin restar B ni la A antigua.
        write_scope(&proc_root, 4242, SCOPE_A);
        write_pressure(&cg_root, SCOPE_A, (2_000_000, 2_000_000, 3_000_000));
        let obs = watch.observe();
        match &obs.pressure {
            PressureOutcome::Available(s) => assert_eq!(s.scope, SCOPE_A),
            other => panic!("presión de A esperada: {other:?}"),
        }
        assert_eq!(
            obs.deltas,
            Some(PressureDeltas::default()),
            "la transición B→A tampoco resta entre grupos"
        );
    }

    #[test]
    fn migration_to_lower_counters_establishes_new_baseline() {
        // BEG-052 (AC#1 literal): contadores menores en B tampoco
        // se restan de A; B fija su propia base.
        let (proc_root, cg_root) = fake_roots("migra-menor");
        write_stat(&proc_root, 4242, 777);
        write_scope(&proc_root, 4242, SCOPE_A);
        write_pressure(&cg_root, SCOPE_A, (10_000_000, 10_000_000, 10_000_000));
        write_pressure(&cg_root, SCOPE_B, (500_000, 600_000, 700_000));
        let watch = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        let _ = watch.observe();
        write_scope(&proc_root, 4242, SCOPE_B);
        let obs = watch.observe();
        assert_eq!(obs.deltas, Some(PressureDeltas::default()));
        write_pressure(&cg_root, SCOPE_B, (505_000, 600_000, 700_000));
        let obs = watch.observe();
        assert_eq!(obs.deltas.expect("delta en B").cpu_some_us, 5_000);
    }

    #[test]
    fn pid_reuse_breaks_pressure_continuity() {
        // BEG-052 (AC#2): si el PID se reutiliza, la primera
        // observación tras el reemplazo fija base nueva (delta
        // cero) en vez de restar entre procesos distintos; las
        // siguientes solo suman muestras posteriores al corte.
        let (proc_root, cg_root) = fake_roots("reuso-roto");
        write_stat(&proc_root, 4242, 777);
        write_scope(&proc_root, 4242, SCOPE_A);
        write_pressure(&cg_root, SCOPE_A, (1_000_000, 2_000_000, 3_000_000));
        write_pressure(&cg_root, SCOPE_B, (9_000_000, 9_000_000, 9_000_000));
        let watch = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        let _ = watch.observe();
        write_pressure(&cg_root, SCOPE_A, (1_005_000, 2_000_000, 3_000_000));
        let obs = watch.observe();
        assert_eq!(obs.deltas.expect("delta viva").cpu_some_us, 5_000);
        // La instancia muere y el pid pasa a otro proceso en B;
        // el grupo capturado A siguió acumulando presión ajena.
        write_stat(&proc_root, 4242, 888);
        write_scope(&proc_root, 4242, SCOPE_B);
        write_pressure(&cg_root, SCOPE_A, (5_000_000, 6_000_000, 7_000_000));
        let obs = watch.observe();
        assert_eq!(obs.liveness, InstanceLiveness::Replaced);
        assert!(obs.pid_reused);
        match &obs.pressure {
            PressureOutcome::Available(s) => assert_eq!(s.scope, SCOPE_A),
            other => panic!("presión del grupo capturado: {other:?}"),
        }
        assert_eq!(
            obs.deltas,
            Some(PressureDeltas::default()),
            "el reemplazo rompe la continuidad: sin delta entre procesos"
        );
        write_pressure(&cg_root, SCOPE_A, (5_002_500, 6_000_000, 7_000_000));
        let obs = watch.observe();
        assert_eq!(obs.liveness, InstanceLiveness::Replaced);
        assert_eq!(obs.deltas.expect("delta tras el corte").cpu_some_us, 2_500);
    }

    #[test]
    fn two_groups_are_isolated() {
        let (proc_root, cg_root) = fake_roots("two-groups");
        write_stat(&proc_root, 4242, 777);
        write_scope(&proc_root, 4242, SCOPE_A);
        write_stat(&proc_root, 5151, 888);
        write_scope(&proc_root, 5151, SCOPE_B);
        write_pressure(&cg_root, SCOPE_A, (1_111_111, 2_222_222, 3_333_333));
        write_pressure(&cg_root, SCOPE_B, (9_999_999, 8_888_888, 7_777_777));
        let watch_a = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        let watch_b = ProcessWatch::with_roots(&proc_root, &cg_root, 5151);
        let json_a = watch_a.observe().to_json(SessionState::Running);
        let json_b = watch_b.observe().to_json(SessionState::Running);
        assert!(json_a.contains("begira-a.scope"), "{json_a}");
        assert!(json_a.contains("1111111"), "{json_a}");
        assert!(!json_a.contains("9999999"), "{json_a}");
        assert!(json_b.contains("begira-b.scope"), "{json_b}");
        assert!(json_b.contains("9999999"), "{json_b}");
        assert!(!json_b.contains("1111111"), "{json_b}");
        assert_ne!(json_a, json_b);
    }

    #[test]
    fn never_reads_cmdline_or_environ() {
        let (proc_root, cg_root) = fake_roots("no-leak");
        write_stat(&proc_root, 4242, 777);
        write_scope(&proc_root, 4242, SCOPE_A);
        write_pressure(&cg_root, SCOPE_A, (1_000_000, 2_000_000, 3_000_000));
        // Centinelas en los ficheros que jamás deben leerse.
        let dir = proc_root.join("4242");
        fs::write(dir.join("cmdline"), b"/bin/sh\0ARGV_SENTINEL_PROC\0").unwrap();
        fs::write(dir.join("environ"), b"ENV_SENTINEL_PROC=secreto").unwrap();
        let watch = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        let json = watch.observe().to_json(SessionState::Running);
        assert!(!json.contains("ARGV_SENTINEL_PROC"), "{json}");
        assert!(!json.contains("ENV_SENTINEL_PROC"), "{json}");
        assert!(!json.contains("secreto"), "{json}");
        assert!(!json.contains("/bin/sh"), "{json}");
        // BEG-120: sin enlaces en la captura, cwd/exe quedan
        // desconocidos (jamás se toman de cmdline).
        assert!(json.contains("\"cwd\":null"), "{json}");
        assert!(json.contains("\"exe\":null"), "{json}");
    }

    #[test]
    fn stat_start_survives_weird_comm_and_cgroup_parses_v2_line() {
        // `comm` con espacios y paréntesis: manda el último `)`.
        let line =
            "99 (my (weird) proc) S 1 1 1 0 -1 4194304 0 0 0 0 0 0 0 0 20 0 1 0 12345 100 100\n";
        assert_eq!(parse_stat_start(line), Some(12345));
        assert_eq!(parse_stat_start("basura sin parentesis"), None);
        let cg = "12:memory:/user.slice\n0::/user.slice/user-1000.slice\n";
        assert_eq!(
            parse_cgroup_scope(cg).as_deref(),
            Some("/user.slice/user-1000.slice")
        );
        // Solo v1: sin línea unificada no hay ámbito declarable.
        assert_eq!(parse_cgroup_scope("12:memory:/user.slice\n"), None);
        let psi = "some avg10=0.03 avg60=0.05 avg300=0.03 total=5069224338\n\
                   full avg10=0.00 avg60=0.00 avg300=0.00 total=0\n";
        let parsed = parse_pressure(psi).expect("PSI de ejemplo");
        assert_eq!(parsed.some.total_us, 5_069_224_338);
        assert_eq!(parsed.some.avg10, 0.03);
        assert_eq!(parsed.full.total_us, 0);
        assert_eq!(parse_pressure("some avg10=x total=1\n"), None);
    }

    #[test]
    fn grupo_intermedio_sin_lectura_reinicia_base_al_volver() {
        // BEG-099 AC2: A=100, la instancia viva pasa a C sin
        // lectura PSI posible allí, y vuelve a A con 500. La
        // base debe ser nueva: ningún incremento de 400
        // atribuible al segmento anterior. Contraste: dentro
        // del segmento nuevo el delta sí se conserva (600−500).
        let (proc_root, cg_root) = fake_roots("grupo-intermedio");
        write_stat(&proc_root, 4242, 777);
        write_scope(&proc_root, 4242, SCOPE_A);
        write_pressure(&cg_root, SCOPE_A, (100, 100, 100));
        let watch = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        let obs = watch.observe();
        assert_eq!(obs.deltas, Some(PressureDeltas::default()));
        // A sigue acumulando presión ajena mientras el grupo
        // observado es C, donde no hay PSI legible.
        write_pressure(&cg_root, SCOPE_A, (500, 500, 500));
        write_scope(&proc_root, 4242, SCOPE_C);
        let obs = watch.observe();
        assert_eq!(obs.liveness, InstanceLiveness::Alive);
        assert!(obs.scope_changed);
        match &obs.pressure {
            PressureOutcome::Unavailable { reason, scope } => {
                assert_eq!(*reason, "psi_missing");
                assert_eq!(scope.as_deref(), Some(SCOPE_C));
            }
            other => panic!("psi_missing de C esperado: {other:?}"),
        }
        assert_eq!(obs.deltas, None);
        // Regreso a A: base nueva, incremento cero.
        write_scope(&proc_root, 4242, SCOPE_A);
        let obs = watch.observe();
        match &obs.pressure {
            PressureOutcome::Available(s) => assert_eq!(s.scope, SCOPE_A),
            other => panic!("presión de A esperada: {other:?}"),
        }
        assert_eq!(
            obs.deltas,
            Some(PressureDeltas::default()),
            "el grupo intermedio sin lectura invalida la base de A"
        );
        // Contraste: sin cambio de grupo intermedio, el delta
        // dentro del segmento nuevo se calcula con normalidad.
        write_pressure(&cg_root, SCOPE_A, (600, 500, 500));
        let obs = watch.observe();
        assert_eq!(
            obs.deltas.expect("delta en el segmento nuevo").cpu_some_us,
            100
        );
    }

    #[test]
    fn sustituido_sin_grupo_capturado_declara_desconocido() {
        // BEG-099 AC3: tras la sustitución se preserva el grupo
        // original o se indica desconocido; jamás se lee la
        // presión del grupo del ocupante nuevo.
        let (proc_root, cg_root) = fake_roots("sustituido-sin-grupo");
        write_stat(&proc_root, 4242, 777);
        // Sin fichero cgroup al capturar: grupo desconocido.
        write_pressure(&cg_root, SCOPE_B, (9_000_000, 9_000_000, 9_000_000));
        let watch = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        assert_eq!(watch.identity().scope, None);
        write_stat(&proc_root, 4242, 888);
        write_scope(&proc_root, 4242, SCOPE_B);
        let obs = watch.observe();
        assert_eq!(obs.liveness, InstanceLiveness::Replaced);
        assert!(obs.pid_reused);
        match &obs.pressure {
            PressureOutcome::Unavailable { reason, scope } => {
                assert_eq!(*reason, "scope_unavailable");
                assert_eq!(*scope, None);
            }
            other => panic!("desconocido explícito esperado: {other:?}"),
        }
        assert_eq!(obs.deltas, None);
        let json = obs.to_json(SessionState::Finished(Outcome::Success));
        assert!(json.contains("\"origin\":null"), "{json}");
        assert!(!json.contains("9000000"), "{json}");
    }

    #[test]
    fn fuente_ausente_no_descarta_las_demas() {
        // BEG-099 AC3: sin `memory.pressure`, cpu e io de la
        // misma lectura se conservan (con su delta) y memory
        // se declara ausente; identidad y grupo tampoco se
        // descartan. Al volver memory en el mismo segmento,
        // fija su base nueva sin restar la ausencia.
        let (proc_root, cg_root) = fake_roots("fuente-ausente");
        write_stat(&proc_root, 4242, 777);
        write_scope(&proc_root, 4242, SCOPE_A);
        write_pressure(&cg_root, SCOPE_A, (1_000, 2_000, 3_000));
        let mem_file = cg_root
            .join(SCOPE_A.trim_start_matches('/'))
            .join("memory.pressure");
        fs::remove_file(&mem_file).unwrap();
        let watch = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        let obs = watch.observe();
        assert_eq!(obs.liveness, InstanceLiveness::Alive);
        match &obs.pressure {
            PressureOutcome::Available(s) => {
                assert_eq!(s.cpu.as_ref().expect("cpu conservada").some.total_us, 1_000);
                assert_eq!(s.memory, Err("psi_missing"));
                assert_eq!(s.io.as_ref().expect("io conservada").some.total_us, 3_000);
            }
            other => panic!("disponible parcial esperado: {other:?}"),
        }
        assert_eq!(obs.deltas, Some(PressureDeltas::default()));
        let json = obs.to_json(SessionState::Running);
        assert!(json.contains("\"available\":true"), "{json}");
        assert!(json.contains("\"memory\":null"), "{json}");
        assert!(
            json.contains("\"missing\":{\"memory\":\"psi_missing\"}"),
            "{json}"
        );
        assert!(json.contains("\"total_us\":1000"), "{json}");
        // Vuelve memory ya crecida en el mismo segmento:
        // cpu/io suman desde su base; memory estrena base.
        write_pressure(&cg_root, SCOPE_A, (1_500, 2_600, 3_300));
        let obs = watch.observe();
        let d = obs.deltas.expect("deltas tras volver memory");
        assert_eq!(d.cpu_some_us, 500);
        assert_eq!(d.memory_some_us, 0);
        assert_eq!(d.io_some_us, 300);
    }

    #[test]
    fn dos_procesos_registran_fuentes_por_lectura() {
        // DoD BEG-099: dos procesos en grupos separados,
        // registrando las fuentes disponibles en cada lectura
        // (stat→veredicto, ámbito actual, cpu/memory/io). La
        // ausencia de una fuente en un proceso no descarta las
        // demás fuentes de su lectura ni contamina al otro.
        fn fuentes(obs: &Observation) -> (InstanceLiveness, bool, [bool; 3]) {
            let psi = match &obs.pressure {
                PressureOutcome::Available(s) => [s.cpu.is_ok(), s.memory.is_ok(), s.io.is_ok()],
                PressureOutcome::Unavailable { .. } => [false, false, false],
            };
            (obs.liveness, obs.current_scope.is_some(), psi)
        }
        let (proc_root, cg_root) = fake_roots("dos-procesos-fuentes");
        write_stat(&proc_root, 4242, 777);
        write_scope(&proc_root, 4242, SCOPE_A);
        write_stat(&proc_root, 5151, 888);
        write_scope(&proc_root, 5151, SCOPE_B);
        write_pressure(&cg_root, SCOPE_A, (1_000_000, 2_000_000, 3_000_000));
        write_pressure(&cg_root, SCOPE_B, (7_000_000, 8_000_000, 9_000_000));
        let watch_a = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        let watch_b = ProcessWatch::with_roots(&proc_root, &cg_root, 5151);
        let mut lecturas_a = Vec::new();
        let mut lecturas_b = Vec::new();
        let obs = watch_a.observe();
        lecturas_a.push(fuentes(&obs));
        assert_eq!(obs.deltas, Some(PressureDeltas::default()));
        let obs = watch_b.observe();
        lecturas_b.push(fuentes(&obs));
        assert_eq!(obs.deltas, Some(PressureDeltas::default()));
        // Segunda lectura: A pierde su entrada en /proc (el
        // grupo capturado y su PSI siguen leyéndose) y a B le
        // falta `memory.pressure`; ambos grupos evolucionan.
        write_pressure(&cg_root, SCOPE_A, (1_010_000, 2_000_000, 3_500_000));
        write_pressure(&cg_root, SCOPE_B, (7_005_000, 8_000_000, 9_500_000));
        fs::remove_file(
            cg_root
                .join(SCOPE_B.trim_start_matches('/'))
                .join("memory.pressure"),
        )
        .unwrap();
        fs::remove_dir_all(proc_root.join("4242")).unwrap();
        let obs = watch_a.observe();
        lecturas_a.push(fuentes(&obs));
        let d = obs.deltas.expect("deltas de A sin stat");
        assert_eq!(d.cpu_some_us, 10_000);
        assert_eq!(d.io_some_us, 500_000);
        let obs = watch_b.observe();
        lecturas_b.push(fuentes(&obs));
        let d = obs.deltas.expect("deltas de B sin memory");
        assert_eq!(d.cpu_some_us, 5_000);
        assert_eq!(d.memory_some_us, 0);
        assert_eq!(d.io_some_us, 500_000);
        assert_eq!(
            lecturas_a,
            [
                (InstanceLiveness::Alive, true, [true, true, true]),
                (InstanceLiveness::Finished, false, [true, true, true]),
            ]
        );
        assert_eq!(
            lecturas_b,
            [
                (InstanceLiveness::Alive, true, [true, true, true]),
                (InstanceLiveness::Alive, true, [true, false, true]),
            ]
        );
    }

    #[test]
    fn unavailable_without_identity_keeps_basic_state() {
        let json = unavailable_json(SessionState::Finished(Outcome::ExitCode(3)));
        assert!(json.contains("\"state\":\"finished\""), "{json}");
        assert!(json.contains("\"code\":3"), "{json}");
        assert!(json.contains("\"process\":null"), "{json}");
        assert!(json.contains("\"available\":false"), "{json}");
    }

    #[cfg(unix)]
    #[test]
    fn captura_resuelve_uid_cwd_exe_y_generacion() {
        // BEG-120: la captura del hijo consentido resuelve UID,
        // cwd y exe de su entrada en procfs, y la generación es
        // el arranque de esa incarnación.
        let (proc_root, cg_root) = fake_roots("beg120-captura");
        write_stat(&proc_root, 4242, 777);
        write_scope(&proc_root, 4242, SCOPE_A);
        write_status(&proc_root, 4242, 1000);
        link_in(&proc_root, 4242, "cwd", "/work/app-a");
        link_in(&proc_root, 4242, "exe", "/usr/bin/app-a");
        write_pressure(&cg_root, SCOPE_A, (1_000_000, 2_000_000, 3_000_000));
        let watch = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        let id = watch.identity();
        assert_eq!(id.uid, Some(1000));
        assert_eq!(id.cwd.as_deref(), Some(Path::new("/work/app-a")));
        assert_eq!(id.exe.as_deref(), Some(Path::new("/usr/bin/app-a")));
        assert_eq!(id.generation(), Some(777));
        assert!(id.same_incarnation(&identidad(4242, Some(777))));
        assert!(!id.same_incarnation(&identidad(4242, Some(888))));
        let json = watch.observe().to_json(SessionState::Running);
        assert!(json.contains("\"generation\":777"), "{json}");
        assert!(json.contains("\"uid\":1000"), "{json}");
        assert!(json.contains("\"cwd\":\"/work/app-a\""), "{json}");
        assert!(json.contains("\"exe\":\"/usr/bin/app-a\""), "{json}");
    }

    #[test]
    fn campos_inaccesibles_quedan_desconocidos() {
        // BEG-120 AC2: sin status ni enlaces en la captura, UID,
        // cwd y exe quedan desconocidos declarados (null), sin
        // descartar arranque/generación ni estado básico.
        let (proc_root, cg_root) = fake_roots("beg120-desconocido");
        write_stat(&proc_root, 4242, 777);
        write_scope(&proc_root, 4242, SCOPE_A);
        write_pressure(&cg_root, SCOPE_A, (1_000_000, 2_000_000, 3_000_000));
        let watch = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        let id = watch.identity();
        assert_eq!(id.uid, None);
        assert_eq!(id.cwd, None);
        assert_eq!(id.exe, None);
        assert_eq!(id.generation(), Some(777));
        // El parser de UID degrada sin inventar ante basura.
        assert_eq!(parse_status_uid("Name:\tsleep\n"), None);
        assert_eq!(parse_status_uid("Uid:\tabc\t1000\n"), None);
        assert_eq!(
            parse_status_uid("Uid:\t1000\t0\t0\t0\n"),
            Some(1000),
            "manda el UID real (primer campo)"
        );
        let json = watch.observe().to_json(SessionState::Running);
        assert!(json.contains("\"uid\":null"), "{json}");
        assert!(json.contains("\"cwd\":null"), "{json}");
        assert!(json.contains("\"exe\":null"), "{json}");
        assert!(json.contains("\"generation\":777"), "{json}");
        assert!(json.contains("\"instance\":\"alive\""), "{json}");
    }

    #[cfg(unix)]
    #[test]
    fn reemplazo_no_adopta_uid_cwd_exe_del_ocupante() {
        // BEG-120 AC1 (proceso): si el PID se reutiliza, la
        // identidad declarada sigue siendo la capturada de la
        // instancia observada; los atributos del ocupante nuevo
        // jamás se mezclan ni se siguen.
        let (proc_root, cg_root) = fake_roots("beg120-reemplazo");
        write_stat(&proc_root, 4242, 777);
        write_scope(&proc_root, 4242, SCOPE_A);
        write_status(&proc_root, 4242, 1000);
        link_in(&proc_root, 4242, "cwd", "/work/app-a");
        link_in(&proc_root, 4242, "exe", "/usr/bin/app-a");
        write_pressure(&cg_root, SCOPE_A, (1_000_000, 2_000_000, 3_000_000));
        let watch = ProcessWatch::with_roots(&proc_root, &cg_root, 4242);
        // El proceso muere y el kernel reasigna el pid a otro
        // proceso de root, en otro grupo y otro ejecutable.
        write_stat(&proc_root, 4242, 888);
        write_scope(&proc_root, 4242, SCOPE_B);
        write_status(&proc_root, 4242, 0);
        link_in(&proc_root, 4242, "cwd", "/root");
        link_in(&proc_root, 4242, "exe", "/usr/bin/OCUPANTE-NUEVO");
        let obs = watch.observe();
        assert_eq!(obs.liveness, InstanceLiveness::Replaced);
        assert!(obs.pid_reused);
        assert_eq!(obs.identity.uid, Some(1000));
        assert_eq!(obs.identity.cwd.as_deref(), Some(Path::new("/work/app-a")));
        assert_eq!(
            obs.identity.exe.as_deref(),
            Some(Path::new("/usr/bin/app-a"))
        );
        assert_eq!(obs.identity.generation(), Some(777));
        let json = obs.to_json(SessionState::Finished(Outcome::Success));
        assert!(json.contains("\"exe\":\"/usr/bin/app-a\""), "{json}");
        assert!(json.contains("\"generation\":777"), "{json}");
        assert!(!json.contains("OCUPANTE-NUEVO"), "{json}");
        assert!(!json.contains("\"uid\":0"), "{json}");
    }

    #[test]
    fn dos_aplicaciones_y_reinicio_no_se_mezclan() {
        // BEG-120 AC1+AC3: dos aplicaciones observadas a la vez
        // y un proceso reiniciado (mismo PID, otro arranque)
        // jamás se confunden entre sí; el cambio de ventana
        // tampoco; y lo desconocido degrada sin afirmar.
        let sello_a = AppSeal::new("ensayo-gtk", "ventana-1");
        let a = ObservedIdentity::from_seal(&sello_a, identidad(4242, Some(777)));
        // Otra aplicación, otro proceso: el eje aplicación decide.
        let b = ObservedIdentity::from_seal(
            &AppSeal::new("otra-app", "ventana-9"),
            identidad(5151, Some(888)),
        );
        assert_eq!(a.relation(&b), IdentityRelation::DifferentApp);
        assert_eq!(b.relation(&a), IdentityRelation::DifferentApp);
        // Misma aplicación y proceso, otra ventana: no se mezcla.
        let otra_ventana = ObservedIdentity::from_seal(
            &AppSeal::new("ensayo-gtk", "ventana-2"),
            identidad(4242, Some(777)),
        );
        assert_eq!(a.relation(&otra_ventana), IdentityRelation::DifferentWindow);
        // Proceso reiniciado: mismo PID y ventana, otro
        // arranque = otra generación = otro proceso.
        let reiniciado = ObservedIdentity::from_seal(&sello_a, identidad(4242, Some(999)));
        assert_eq!(a.generation(), Some(777));
        assert_eq!(reiniciado.generation(), Some(999));
        assert_eq!(a.relation(&reiniciado), IdentityRelation::DifferentProcess);
        // Copia fiel de la misma identidad: misma.
        let copia = ObservedIdentity::from_seal(&sello_a, identidad(4242, Some(777)));
        assert_eq!(a.relation(&copia), IdentityRelation::Same);
        // Sin generación capturada no se afirma la igualdad.
        // (Vía `new`: la composición desde textos ya validados
        // por quien concede la ventana, p. ej. un documento de
        // `tabhost`.)
        let sin_gen = ObservedIdentity::new(
            Some("ensayo-gtk".to_string()),
            Some("ventana-1".to_string()),
            identidad(4242, None),
        );
        assert_eq!(
            a.relation(&sin_gen),
            IdentityRelation::Unverifiable("generation")
        );
        // Sello incompleto: sin ventana consentida verificada,
        // aplicación y ventana quedan desconocidas declaradas.
        let sin_sello = ObservedIdentity::from_seal(
            &AppSeal::new("ensayo-gtk", ""),
            identidad(4242, Some(777)),
        );
        assert_eq!(sin_sello.app_name, None);
        assert_eq!(sin_sello.window_id, None);
        assert_eq!(
            a.relation(&sin_sello),
            IdentityRelation::Unverifiable("app_name")
        );
        let json = sin_sello.to_json();
        assert!(json.contains("\"app_name\":null"), "{json}");
        assert!(json.contains("\"window_id\":null"), "{json}");
        assert!(json.contains("\"generation\":777"), "{json}");
        // Y la identidad completa se declara con todos sus campos.
        let json = a.to_json();
        assert!(json.starts_with("{\"app_name\""), "JSON válido: {json}");
        assert!(json.contains("\"app_name\":\"ensayo-gtk\""), "{json}");
        assert!(json.contains("\"window_id\":\"ventana-1\""), "{json}");
        assert!(json.contains("\"pid\":4242"), "{json}");
        assert!(json.contains("\"generation\":777"), "{json}");
        assert!(json.contains("\"uid\":1000"), "{json}");
        assert!(json.contains("\"cwd\":\"/work/app-a\""), "{json}");
        assert!(json.contains("\"exe\":\"/usr/bin/app-a\""), "{json}");
    }
}
