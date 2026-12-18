//! BEG-153 — Ejecutor acotado de procesos hijo, fuente única.
//!
//! Antes, la sonda OCR (`perception.rs`, BEG-132) y la voz
//! (`voice.rs`, BEG-148) mantenían cada una su copia
//! byte-idéntica de `run_with_deadline`: un cambio en el
//! plazo, el sondeo o los códigos de error había que probarlo
//! en dos sitios. Ahora la política vive aquí una sola vez,
//! con el mismo precedente que `jsonwire` (BEG-066).
//!
//! Semántica intacta: sondeo cada 10 ms, muerte del hijo al
//! vencer el plazo, y los mismos errores literales
//! (`proceso_hijo_timeout` / `proceso_hijo_error`). La sonda
//! del portal en `wayland.rs` NO se fusiona: devuelve el
//! `stderr` acotado como detalle (`gdbus_*`) y lee la salida
//! tras la espera, un contrato distinto declarado en
//! BEG-153-VERIFICACION.md.

use std::process::Child;
use std::time::{Duration, Instant};

/// Resultado acotado de un proceso hijo con deadline: mata
/// al hijo si no sale a tiempo.
pub(crate) fn run_with_deadline(
    mut child: Child,
    timeout: Duration,
) -> Result<std::process::Output, &'static str> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return child.wait_with_output().map_err(|_| "proceso_hijo_error"),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("proceso_hijo_timeout");
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return Err("proceso_hijo_error"),
        }
    }
}
