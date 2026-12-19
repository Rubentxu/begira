//! Adaptador PTY elegido por Begira (BEG-002): nace una PTY con
//! `/dev/ptmx` + `fork`/`execvp` (FFI mínimo a libc, sin crates),
//! el hijo queda como líder de sesión con la esclava como terminal
//! de control (stdin/stdout/stderr y `$TERM`), y un hilo lector
//! entrega cada trozo de **salida** a un sumidero (en `serve`: tee a
//! stdout, replay interno y modelo de pantalla).
//!
//! Entradas privadas: la esclava nace con ECHO y ECHONL desactivados,
//! así el eco de la disciplina de línea nunca entra en la salida. Hay
//! dos caminos acotados para escribir hacia la PTY y ninguno más:
//! el turno revocable de BEG-022 (`turn.rs`, servido por `serve`) y
//! el tecleo humano local designado de BEG-055 (el stdin propio del
//! proceso `serve` cuando es una terminal: lo lee el supervisor, no
//! cliente alguno, y cada intervención revoca cualquier arriendo
//! delegado pendiente antes de escribir). Ninguna ruta de lectura
//! escribe en el máster, y lo tecleado sigue sin formar parte de la
//! vista ni del replay. (`write_input` es `pub(crate)` y solo lo
//! llaman esos caminos y las pruebas del adaptador.) Si un programa
//! hijo reactivara ECHO, el eco sería indistinguible de su salida
//! (límite documentado; las aplicaciones que piden secretos
//! desactivan el eco ellas mismas).
//!
//! Límites e invariantes de las operaciones de este adaptador
//! (BEG-072; el contrato público llamable es el de `serve`):
//! - `spawn` exige comando no vacío y `cols`/`rows` >= 1: con
//!   cualquier dimensión a 0, comando vacío o argumento con NUL
//!   devuelve `InvalidInput` sin crear hijo. El hijo nace líder de
//!   sesión con la esclava como terminal de control y stdio;
//!   `$TERM` solo se fija a `xterm-256color` si no venía dado. Un
//!   hilo lector entrega trozos de salida al sumidero hasta EOF/EIO;
//!   este adaptador no acota ni retiene: el tope de replay, vista y
//!   evidencia lo aplica el consumidor (`serve`/`screen`), no la PTY.
//! - `resize` aplica `TIOCSWINSZ` sobre el máster (el hijo en primer
//!   plano recibe `SIGWINCH` por el kernel) y devuelve el error del
//!   ioctl si falla. El rango útil 1..=1000 lo valida el llamante
//!   (cliente `--cols`/`--rows` y ruta `/resize`); el adaptador no
//!   revalida el rango ni redimensiona modelo alguno por sí mismo.
//! - `write_input` escribe todos los bytes dados o devuelve el error
//!   de E/S, con la escritura completa serializada por manejador
//!   (BEG-084: dos escritores concurrentes nunca entrelazan trozos):
//!   no acota por sí mismo (el tope de 512 bytes por efecto y
//!   la revalidación de arriendo, destino, acción, revisión,
//!   secuencia, vencimiento y primer plano son de `turn.rs`/`serve`,
//!   y el tecleo humano revalida su primer plano en `serve`). Sin
//!   turno válido o sin intervención local no hay llamante: las
//!   rutas de consulta del socket no llegan a esta función.
//! - `wait` cachea el desenlace del hijo (éxito, código != 0 o señal;
//!   `-1` solo si `waitpid` falla de forma inesperada) y reintenta
//!   ante `EINTR`. `foreground_pgrp` devuelve `None` si `tcgetpgrp`
//!   falla, y el turno falla cerrado ante ese `None` (no envía).
//! - `RawTerminal` (tecleo humano local) restaura el `termios`
//!   guardado al soltar la guarda, mejor esfuerzo vía `TCSETS`; si
//!   el proceso muere con la guarda viva, la restauración no ocurre.

use std::ffi::CString;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::sync::Mutex;

use crate::protocol::Outcome;

extern "C" {
    fn fork() -> i32;
    fn setsid() -> i32;
    fn dup2(oldfd: i32, newfd: i32) -> i32;
    fn close(fd: i32) -> i32;
    fn ioctl(fd: i32, request: std::ffi::c_ulong, ...) -> i32;
    fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    #[allow(dead_code)]
    fn kill(pid: i32, sig: i32) -> i32;
    fn signal(signum: i32, handler: usize) -> usize;
    fn execvp(file: *const std::ffi::c_char, argv: *const *const std::ffi::c_char) -> i32;
    fn getenv(name: *const std::ffi::c_char) -> *mut std::ffi::c_char;
    fn setenv(name: *const std::ffi::c_char, value: *const std::ffi::c_char, overwrite: i32)
        -> i32;
    fn isatty(fd: i32) -> i32;
    fn tcgetpgrp(fd: i32) -> i32;
    fn _exit(status: i32) -> !;
}

// Verified against Linux `asm-generic/ioctls.h`, `asm-generic/fcntl.h`,
// and `asm-generic/termbits.h` on both `x86_64` and `aarch64` (glibc 2.28+).
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
const TIOCGWINSZ: std::ffi::c_ulong = 0x5413;
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
const TIOCSWINSZ: std::ffi::c_ulong = 0x5414;
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
const TIOCSCTTY: std::ffi::c_ulong = 0x540E;
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
const TCGETS: std::ffi::c_ulong = 0x5401;
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
const TCSETS: std::ffi::c_ulong = 0x5402;
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
const TIOCGPTN: std::ffi::c_ulong = 0x8004_5430;
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
const TIOCSPTLCK: std::ffi::c_ulong = 0x4004_5431;
/// `O_NOCTTY` (Linux `asm-generic/fcntl.h`: `1 << 8` = `0o400` = `0x100`).
/// Prevents acquiring the slave as the supervisor's controlling terminal.
/// (Note: `0x40` is `O_CREAT`, NOT `O_NOCTTY`.)
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
const O_NOCTTY: i32 = 0x100;
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
const O_CLOEXEC: i32 = 0x80000;

// Linux `asm-generic/termbits.h` / `termbits-common.h` constants.
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
const NCCS: usize = 19;
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
const VTIME: usize = 5;
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
const VMIN: usize = 6;
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
const IXON: u32 = 0x0400;
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
const ICRNL: u32 = 0x0100;
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
const ISIG: u32 = 0x0001;
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
const ICANON: u32 = 0x0002;
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
const ECHO: u32 = 0x0008;
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
const ECHONL: u32 = 0x0040;
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
const IEXTEN: u32 = 0x8000;

const EINTR: i32 = 4;
pub const SIGPIPE: i32 = 13;
#[allow(dead_code)]
pub const SIGTERM: i32 = 15;
#[allow(dead_code)]
pub const SIGKILL: i32 = 9;

#[repr(C)]
struct Winsize {
    ws_row: u16,
    ws_col: u16,
    ws_xpixel: u16,
    ws_ypixel: u16,
}

/// Kernel `struct termios` for raw `TCGETS`/`TCSETS` ioctls on Linux
/// `x86_64` and `aarch64` (`asm-generic/termbits.h`, 36 bytes total).
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct KernelTermios {
    c_iflag: u32,
    c_oflag: u32,
    c_cflag: u32,
    c_lflag: u32,
    c_line: u8,
    c_cc: [u8; NCCS],
}

impl KernelTermios {
    fn without_echo(mut self) -> Self {
        self.c_lflag &= !(ECHO | ECHONL);
        self
    }

    fn into_raw_input(mut self) -> Self {
        self.c_iflag &= !(IXON | ICRNL);
        self.c_lflag &= !(ISIG | ICANON | ECHO | ECHONL | IEXTEN);
        self.c_cc[VTIME] = 0;
        self.c_cc[VMIN] = 1;
        self
    }
}

fn ioctl_ptr(fd: i32, request: std::ffi::c_ulong, arg: *mut std::ffi::c_void) -> io::Result<()> {
    // SAFETY: `arg` points to the struct required by `request`
    // (Winsize/KernelTermios/u32/i32) and remains valid for the call.
    let rc = unsafe { ioctl(fd, request, arg) };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Tamaño `(columnas, filas)` de un fd si es una terminal con tamaño
/// conocido; `None` en caso contrario.
pub fn terminal_size(fd: i32) -> Option<(u16, u16)> {
    let mut ws = Winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    ioctl_ptr(fd, TIOCGWINSZ, &mut ws as *mut Winsize as *mut _).ok()?;
    if ws.ws_col == 0 || ws.ws_row == 0 {
        None
    } else {
        Some((ws.ws_col, ws.ws_row))
    }
}

/// Tamaño de stdout si es una terminal.
pub fn stdout_size() -> Option<(u16, u16)> {
    terminal_size(1)
}

/// Si el fd es una terminal.
#[allow(dead_code)]
pub fn is_terminal(fd: i32) -> bool {
    // SAFETY: isatty no tiene precondiciones sobre el fd.
    unsafe { isatty(fd) == 1 }
}

/// Desactiva ECHO/ECHONL en la esclava vía TCGETS/TCSETS sobre el
/// buffer del kernel (c_lflag está en el offset 12, layout estable).
/// Mejor esfuerzo: si falla, la esclava queda con sus valores.
/// Terminal local en modo inmediato (BEG-055): comportamiento de
/// `cfmakeraw` recortado (sin ICANON/ECHO/ECHONL/ISIG/IEXTEN en
/// `c_lflag` ni IXON/ICRNL en `c_iflag`, `VMIN=1`/`VTIME=0`), para que
/// el tecleo de la persona llegue tecla a tecla al lector designado
/// sin eco local ni señales del terminal exterior: Ctrl-C viaja como
/// byte a la esclava, cuya disciplina (ISIG propia) interrumpe al
/// programa de la sesión, no a Begira. Los offsets son los del
/// `struct termios` del ioctl `TCGETS` (layout estable, como en
/// [`clear_echo`]). Al soltar la guarda se restaura lo guardado;
/// quien la crea es el proceso que espera en primer plano (`run` o
/// un `serve` directo), nunca el supervisor desacoplado, para que la
/// restauración no dependa de cuándo salga aquel.
pub struct RawTerminal {
    fd: i32,
    saved: KernelTermios,
}

impl RawTerminal {
    /// Pone el `fd` en modo inmediato y guarda su estado previo.
    /// `None` si el fd no es una terminal o el ioctl falla.
    pub fn new(fd: i32) -> Option<RawTerminal> {
        let mut saved = KernelTermios::default();
        ioctl_ptr(fd, TCGETS, &mut saved as *mut KernelTermios as *mut _).ok()?;
        let mut raw = saved.into_raw_input();
        ioctl_ptr(fd, TCSETS, &mut raw as *mut KernelTermios as *mut _).ok()?;
        Some(RawTerminal { fd, saved })
    }
}

impl Drop for RawTerminal {
    fn drop(&mut self) {
        let _ = ioctl_ptr(self.fd, TCSETS, &mut self.saved as *mut KernelTermios as *mut _);
    }
}

fn clear_echo(fd: i32) {
    let mut term = KernelTermios::default();
    if ioctl_ptr(fd, TCGETS, &mut term as *mut KernelTermios as *mut _).is_err() {
        return;
    }
    let mut updated = term.without_echo();
    let _ = ioctl_ptr(fd, TCSETS, &mut updated as *mut KernelTermios as *mut _);
}

/// Sesión PTY viva: pid del hijo, máster para resize y espera.
pub struct PtyHandle {
    pid: i32,
    master: File,
    outcome: Mutex<Option<Outcome>>,
    /// Serializa cada escritura de entrada completa (BEG-084): dos
    /// caminos de escritura concurrentes nunca intercalan sus
    /// bytes en el máster, decida quien decida antes.
    input_lock: Mutex<()>,
}

impl PtyHandle {
    #[allow(dead_code)]
    pub fn pid(&self) -> i32 {
        self.pid
    }

    /// Redimensiona la PTY (`TIOCSWINSZ`): el hijo recibe SIGWINCH.
    /// Devuelve el error del ioctl si falla; el rango lo valida el
    /// llamante (ver límites del módulo).
    pub fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        let mut ws = Winsize {
            ws_row: rows,
            ws_col: cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        ioctl_ptr(
            self.master.as_raw_fd(),
            TIOCSWINSZ,
            &mut ws as *mut Winsize as *mut _,
        )
    }

    /// Grupo de procesos en primer plano de la terminal
    /// (`tcgetpgrp` sobre el máster). Es la señal que BEG-022 usa
    /// para detectar que el programa en primer plano cambió
    /// respecto al previsto al conceder el turno: `None` si la
    /// consulta falla (el turno falla cerrado ante `None`).
    pub(crate) fn foreground_pgrp(&self) -> Option<i32> {
        // SAFETY: tcgetpgrp sobre nuestro máster; sin precondiciones
        // más allá de un fd válido, que es el caso.
        let rc = unsafe { tcgetpgrp(self.master.as_raw_fd()) };
        if rc > 0 {
            Some(rc)
        } else {
            None
        }
    }

    /// Escribe hacia la PTY (dirección de entrada del hijo). Caminos
    /// productivos: el turno de BEG-022 en `serve` (tras revalidar el
    /// arriendo) y el tecleo humano local de BEG-055 (tras revocar lo
    /// delegado pendiente y revalidar el primer plano). Las pruebas
    /// del adaptador lo usan para probar que la entrada tecleada
    /// queda fuera de la salida, el replay y la vista.
    pub(crate) fn write_input(&self, bytes: &[u8]) -> io::Result<()> {
        // BEG-084: la escritura completa es la unidad: el candado
        // se mantiene hasta entregar todos los bytes, así dos
        // escritores concurrentes nunca entrelazan sus trozos.
        let _input = self.input_lock.lock().unwrap();
        let mut m = self.master.try_clone()?;
        m.write_all(bytes)
    }

    /// Envía una señal al hijo (pruebas y limpieza).
    #[allow(dead_code)]
    pub fn kill(&self, sig: i32) {
        // SAFETY: kill por pid propio; un error (ya muerto) se ignora.
        unsafe {
            kill(self.pid, sig);
        }
    }

    /// Espera al hijo y devuelve su resultado (cacheado).
    pub fn wait(&self) -> Outcome {
        let mut cache = self.outcome.lock().unwrap();
        if let Some(o) = *cache {
            return o;
        }
        // SAFETY: waitpid sobre nuestro hijo; `status` es memoria válida.
        let outcome = loop {
            let mut status: i32 = 0;
            let rc = unsafe { waitpid(self.pid, &mut status, 0) };
            if rc == self.pid {
                break decode_status(status);
            }
            if rc == -1 && io::Error::last_os_error().raw_os_error() == Some(EINTR) {
                continue;
            }
            break Outcome::ExitCode(-1);
        };
        *cache = Some(outcome);
        outcome
    }
}

fn decode_status(status: i32) -> Outcome {
    let sig = status & 0x7F;
    if sig == 0 {
        let code = (status >> 8) & 0xFF;
        if code == 0 {
            Outcome::Success
        } else {
            Outcome::ExitCode(code)
        }
    } else if sig != 0x7F {
        Outcome::Signal(sig)
    } else {
        Outcome::ExitCode(-1)
    }
}

/// Lanza `cmd` en una PTY nueva de `cols`×`rows`. `sink` recibe cada
/// trozo de salida leído del máster en un hilo dedicado (bloqueante),
/// hasta que la salida se agota (EOF/EIO al morir el hijo). Errores:
/// `InvalidInput` si falta el comando, alguna dimensión es 0 o un
/// argumento contiene NUL; en otro caso, el error de E/S que frene la
/// creación. Este adaptador no retiene ni acota lo entregado al
/// sumidero (ver límites del módulo).
pub fn spawn<F>(cmd: &[String], cols: u16, rows: u16, sink: F) -> io::Result<PtyHandle>
where
    F: Fn(&[u8]) + Send + Sync + 'static,
{
    if cmd.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "falta el comando a ejecutar en la PTY",
        ));
    }
    if cols == 0 || rows == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cols y rows de la PTY deben ser >= 1",
        ));
    }
    // argv construido antes del fork (el hijo no debe alocar).
    let argv_c: Vec<CString> = cmd
        .iter()
        .map(|a| {
            CString::new(a.as_bytes())
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "argumento con NUL"))
        })
        .collect::<io::Result<Vec<_>>>()?;
    let mut argv_ptr: Vec<*const std::ffi::c_char> = argv_c.iter().map(|c| c.as_ptr()).collect();
    argv_ptr.push(std::ptr::null());

    let master = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(O_CLOEXEC)
        .open("/dev/ptmx")?;
    let mfd = master.as_raw_fd();
    let mut unit: u32 = 0;
    ioctl_ptr(mfd, TIOCGPTN, &mut unit as *mut u32 as *mut _)?;
    let mut unlock: i32 = 0;
    ioctl_ptr(mfd, TIOCSPTLCK, &mut unlock as *mut i32 as *mut _)?;
    {
        let mut ws = Winsize {
            ws_row: rows,
            ws_col: cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        ioctl_ptr(mfd, TIOCSWINSZ, &mut ws as *mut Winsize as *mut _)?;
    }
    let pts_name = format!("/dev/pts/{unit}");
    let slave = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(O_NOCTTY | O_CLOEXEC)
        .open(&pts_name)?;
    let sfd = slave.as_raw_fd();
    clear_echo(sfd);
    // SAFETY: fork crea el hijo; en el hijo solo se hacen llamadas
    // simples al sistema antes de execvp (sin alocar ni bloquear).
    let pid = unsafe { fork() };
    if pid == -1 {
        return Err(io::Error::last_os_error());
    }
    if pid == 0 {
        unsafe {
            child_exec(sfd, mfd, &argv_ptr);
        }
    }
    drop(slave);
    let sink = std::sync::Arc::new(sink);
    let mut reader = master.try_clone()?;
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => sink(&buf[..n]),
                Err(_) => break,
            }
        }
    });
    Ok(PtyHandle {
        pid,
        master,
        outcome: Mutex::new(None),
        input_lock: Mutex::new(()),
    })
}

/// Camino del hijo tras `fork` (nunca vuelve): sesión propia, esclava
/// como terminal de control y stdio, resto de fds cerrados, `execvp`.
/// # Safety
/// Solo debe llamarse en el proceso hijo recién creado por `fork`.
unsafe fn child_exec(sfd: i32, mfd: i32, argv: &[*const std::ffi::c_char]) -> ! {
    setsid();
    ioctl(sfd, TIOCSCTTY, 0 as std::ffi::c_int);
    // Rust deja SIGPIPE ignorada; el hijo debe recuperar SIG_DFL
    // (las ignoradas sobreviven a execvp).
    signal(SIGPIPE, 0);
    let term = CString::new("TERM").unwrap();
    if getenv(term.as_ptr()).is_null() {
        let val = CString::new("xterm-256color").unwrap();
        setenv(term.as_ptr(), val.as_ptr(), 1);
    }
    dup2(sfd, 0);
    dup2(sfd, 1);
    dup2(sfd, 2);
    if mfd > 2 {
        close(mfd);
    }
    if sfd > 2 {
        close(sfd);
    }
    for fd in 3..1024 {
        close(fd);
    }
    execvp(argv[0], argv.as_ptr());
    _exit(127);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::{render_snapshot_json, Screen};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    fn wait_until<F: FnMut() -> bool>(mut pred: F, what: &str) {
        let deadline = Instant::now() + Duration::from_secs(8);
        while !pred() {
            assert!(Instant::now() < deadline, "timeout esperando {what}");
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    /// Lanza un `sh -c` en una PTY registrando el replay (bytes de
    /// salida) y alimentando una pantalla en vivo, igual que `serve`.
    fn spawn_collect(
        script: &str,
        cols: u16,
        rows: u16,
    ) -> (PtyHandle, Arc<Mutex<Vec<u8>>>, Arc<Mutex<Screen>>) {
        let replay: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
        let screen: Arc<Mutex<Screen>> =
            Arc::new(Mutex::new(Screen::new(cols as usize, rows as usize)));
        let r2 = Arc::clone(&replay);
        let s2 = Arc::clone(&screen);
        let handle = spawn(
            &["/bin/sh".to_string(), "-c".to_string(), script.to_string()],
            cols,
            rows,
            move |bytes| {
                r2.lock().unwrap().extend_from_slice(bytes);
                s2.lock().unwrap().feed_bytes(bytes);
            },
        )
        .unwrap();
        (handle, replay, screen)
    }

    #[test]
    fn dod_replay_unicode_progreso_alt_y_valor_excluido() {
        // DoD BEG-002 frente a una PTY real: Unicode, barra de
        // progreso (reescritura con CR), pantalla alternativa que se
        // abandona restaurando la principal, y un valor sintético
        // inyectado por la entrada que debe quedar fuera de todo.
        let script = "printf 'hola \u{00F1}and\u{00FA} \u{1F30D}\\r\\n'; \
                      printf '10%%\\r50%%\\r100%%\\r\\n'; \
                      printf '\u{1B}[?1049hALTSCAN\u{1B}[2;1HMENU\u{1B}[?1049l'; \
                      printf 'main-vuelto\\r\\n'; sleep 0.5";
        let (handle, replay, screen) = spawn_collect(script, 40, 6);
        // Valor sintético privado por la dirección de entrada: con
        // ECHO desactivado no debe aparecer en salida ni en la vista.
        handle.write_input(b"CLAVE-SINTETICA-99\n").unwrap();
        wait_until(
            || String::from_utf8_lossy(&replay.lock().unwrap()).contains("main-vuelto"),
            "la salida completa de la PTY",
        );
        assert_eq!(handle.wait(), Outcome::Success);
        // La pantalla puede tardar un instante tras el último byte.
        wait_until(
            || screen.lock().unwrap().snapshot().lines[2] == "main-vuelto",
            "la pantalla en vivo",
        );
        let replay_bytes = replay.lock().unwrap().clone();
        let live = screen.lock().unwrap();
        let snap = live.snapshot();
        assert_eq!(snap.cols, 40);
        assert_eq!(snap.rows, 6);
        assert!(
            snap.lines[0].contains("hola \u{00F1}and\u{00FA} \u{1F30D}"),
            "{:?}",
            snap.lines
        );
        assert_eq!(snap.lines[1], "100%", "la barra termina en 100%");
        assert_eq!(snap.lines[2], "main-vuelto");
        assert!(!snap.alt, "la TUI abandono la pantalla alternativa");
        for line in &snap.lines {
            assert!(!line.contains("ALTSCAN"), "sin resto de alt: {line}");
            assert!(!line.contains("MENU"), "sin resto de alt: {line}");
        }
        assert_eq!(snap.cursor.x, 0);
        assert_eq!(snap.cursor.y, 3);
        drop(live);
        // Replay: una pantalla nueva alimentada solo con los bytes
        // grabados reproduce exactamente la sesión en vivo.
        let mut replay_screen = Screen::new(40, 6);
        replay_screen.feed_bytes(&replay_bytes);
        // Mismo contenido visible; `gen` difiere segun el troceado
        // de lectura (vivo llega en varios trozos, el replay en uno).
        let rsnap = replay_screen.snapshot();
        assert_eq!(
            (
                rsnap.cols,
                rsnap.rows,
                rsnap.cursor,
                rsnap.alt,
                rsnap.paused,
                &rsnap.lines
            ),
            (
                snap.cols,
                snap.rows,
                snap.cursor,
                snap.alt,
                snap.paused,
                &snap.lines
            )
        );
        // El valor excluido no esta ni en el replay ni en la vista.
        let replay_text = String::from_utf8_lossy(&replay_bytes).into_owned();
        assert!(
            !replay_text.contains("CLAVE-SINTETICA-99"),
            "fuga al replay"
        );
        let json = render_snapshot_json(&snap);
        assert!(
            !json.contains("CLAVE-SINTETICA-99"),
            "fuga a la vista: {json}"
        );
        assert!(!json.contains('\u{1B}'), "sin secuencias crudas: {json}");
    }

    #[test]
    fn resize_real_observado_por_el_hijo() {
        let script = "trap 'printf \"WINCH:%s\\n\" \"$(stty size)\"' WINCH; \
                      printf 'LISTO\\n'; \
                      printf '\u{1B}[5;10H'; \
                      while :; do sleep 0.05; done";
        let (handle, replay, screen) = spawn_collect(script, 80, 24);
        wait_until(
            || String::from_utf8_lossy(&replay.lock().unwrap()).contains("LISTO"),
            "LISTO inicial",
        );
        handle.resize(40, 10).unwrap();
        screen.lock().unwrap().resize(40, 10);
        wait_until(
            || String::from_utf8_lossy(&replay.lock().unwrap()).contains("WINCH:10 40"),
            "el hijo observa el nuevo tamano (stty size)",
        );
        let snap = screen.lock().unwrap().snapshot();
        assert_eq!(snap.cols, 40);
        assert_eq!(snap.rows, 10);
        assert!(
            snap.cursor.x < 40 && snap.cursor.y < 10,
            "cursor acotado: {:?}",
            snap.cursor
        );
        handle.kill(SIGKILL);
        assert_eq!(handle.wait(), Outcome::Signal(9));
    }

    #[test]
    fn kernel_termios_layout_and_linux_constants_match_abi() {
        // Matches Linux `asm-generic/termbits.h` on both x86_64 and aarch64.
        assert_eq!(std::mem::size_of::<KernelTermios>(), 36);
        assert_eq!(std::mem::align_of::<KernelTermios>(), 4);
        assert_eq!(std::mem::offset_of!(KernelTermios, c_iflag), 0);
        assert_eq!(std::mem::offset_of!(KernelTermios, c_oflag), 4);
        assert_eq!(std::mem::offset_of!(KernelTermios, c_cflag), 8);
        assert_eq!(std::mem::offset_of!(KernelTermios, c_lflag), 12);
        assert_eq!(std::mem::offset_of!(KernelTermios, c_line), 16);
        assert_eq!(std::mem::offset_of!(KernelTermios, c_cc), 17);
        assert_eq!(NCCS, 19);

        // Matches Linux `asm-generic/fcntl.h`, `ioctls.h`, and `termbits*.h`.
        assert_eq!(O_NOCTTY, 0o400);
        assert_eq!(O_CLOEXEC, 0o2_000_000);
        assert_eq!(TIOCGWINSZ, 0x5413);
        assert_eq!(TIOCSWINSZ, 0x5414);
        assert_eq!(TIOCSCTTY, 0x540E);
        assert_eq!(TCGETS, 0x5401);
        assert_eq!(TCSETS, 0x5402);
        assert_eq!(TIOCGPTN, 0x8004_5430);
        assert_eq!(TIOCSPTLCK, 0x4004_5431);
        assert_eq!(VTIME, 5);
        assert_eq!(VMIN, 6);
        assert_eq!(IXON, 0x0400);
        assert_eq!(ICRNL, 0x0100);
        assert_eq!(ISIG, 0x0001);
        assert_eq!(ICANON, 0x0002);
        assert_eq!(ECHO, 0x0008);
        assert_eq!(ECHONL, 0x0040);
        assert_eq!(IEXTEN, 0x8000);
        assert_eq!(EINTR, 4);
    }

    #[test]
    fn kernel_termios_helpers_only_clear_expected_bits() {
        let base = KernelTermios {
            c_iflag: u32::MAX,
            c_oflag: 0xDEAD_BEEF,
            c_cflag: 0xCAFE_BABE,
            c_lflag: u32::MAX,
            c_line: 7,
            c_cc: [0xAA; NCCS],
        };

        let no_echo = base.without_echo();
        assert_eq!(no_echo.c_iflag, u32::MAX);
        assert_eq!(no_echo.c_oflag, 0xDEAD_BEEF);
        assert_eq!(no_echo.c_cflag, 0xCAFE_BABE);
        assert_eq!(no_echo.c_lflag, u32::MAX & !(ECHO | ECHONL));
        assert_eq!(no_echo.c_line, 7);
        assert_eq!(no_echo.c_cc, [0xAA; NCCS]);

        let raw = base.into_raw_input();
        assert_eq!(raw.c_iflag, u32::MAX & !(IXON | ICRNL));
        assert_eq!(raw.c_oflag, 0xDEAD_BEEF);
        assert_eq!(raw.c_cflag, 0xCAFE_BABE);
        assert_eq!(raw.c_lflag, u32::MAX & !(ISIG | ICANON | ECHO | ECHONL | IEXTEN));
        assert_eq!(raw.c_line, 7);
        assert_eq!(raw.c_cc[VTIME], 0);
        assert_eq!(raw.c_cc[VMIN], 1);
        for (i, &byte) in raw.c_cc.iter().enumerate() {
            if i != VTIME && i != VMIN {
                assert_eq!(byte, 0xAA, "unexpected mutation at c_cc[{i}]");
            }
        }
    }

    #[test]
    fn o_noctty_does_not_create_missing_file() {
        // Guards against the previous bug where O_NOCTTY was set to 0x40 (O_CREAT).
        let unique = format!(
            "begira-o-noctty-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let path = std::env::temp_dir().join(unique);
        let err = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(O_NOCTTY | O_CLOEXEC)
            .open(&path)
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        assert!(!path.exists());
    }
}
