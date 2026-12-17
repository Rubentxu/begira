//! BEG-032 demo - reserva nativa: ejecuta la misma logica que el WASM
//! (matriz 6.561, escenarios AC#1-2, sobrecarga medida con reloj real)
//! e imprime el resumen. Salida 0 solo si verdict=PASS.

use begira_sonda_demo::{full_summary, measure_pass};
use std::time::Instant;

fn main() {
    // Calentamiento + repeticiones para una medicion honesta.
    let mut acc = 0.0f64;
    for _ in 0..3 { acc += measure_pass(false); acc += measure_pass(true); }
    let t0 = Instant::now();
    for _ in 0..20 { acc += measure_pass(false); }
    let ms_without = t0.elapsed().as_secs_f64() * 1000.0 / 20.0;
    let t1 = Instant::now();
    for _ in 0..20 { acc += measure_pass(true); }
    let ms_with = t1.elapsed().as_secs_f64() * 1000.0 / 20.0;
    let overhead = if ms_without > 0.0 { (ms_with - ms_without) / ms_without * 100.0 } else { 0.0 };
    let summary = full_summary(overhead, ms_with, ms_without);
    println!("{summary}");
    println!("checksum={acc:.3}");
    std::process::exit(if summary.contains("verdict=PASS") { 0 } else { 1 });
}
