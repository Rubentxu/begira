//! BEG-034 — Huésped WASM de la regla de recorte compartida.
//!
//! Incluye `src/clipping.rs` del crate principal por `#[path]`: la
//! lógica que corre en el Worker web es el MISMO fuente que la
//! librería nativa de escritorio (una regla, dos compilaciones).
//! Este fichero solo aporta la ABI de huésped, espejo de la disciplina
//! BEG-033 (handshake de versión, lote en memoria, respuesta
//! empaquetada `ptr|len<<32`, cero imports): el host JS instancia con
//! `{}` y deniega cualquier import declarado.
//!
//! Entrada: el cable TSV de `clipping::parse_wire`.
//! Salida: el TSV canónico de `clipping::render_tsv`, o una línea
//! `X\t<kind>\t<motivo>` si el lote es inválido (declarado, sin
//! veredicto). Sin imports, sin WASI: nada se supone compatible
//! entre targets; cada motor ejecuta su propia compilación.

#[path = "../../../src/clipping.rs"]
pub mod clipping;

/// Evalúa un lote en texto y devuelve el TSV del resumen (o la
/// línea `X` de error declarado). Usable en nativo y en WASM.
pub fn evaluate_text(input: &str) -> String {
    match clipping::evaluate_wire(input) {
        Ok(summary) => clipping::render_tsv(&summary),
        Err(e) => {
            let reason: String = e
                .to_string()
                .chars()
                .filter(|c| *c != '\t' && *c != '\n')
                .collect();
            format!("X\t{}\t{}\n", e.kind(), reason)
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn pack(ptr: *mut u8, len: usize) -> i64 {
    ((len as i64) << 32) | (ptr as i64 & 0xFFFF_FFFF)
}

#[cfg(target_arch = "wasm32")]
fn leak(bytes: Vec<u8>) -> i64 {
    let len = bytes.len();
    let ptr = bytes.as_ptr() as *mut u8;
    std::mem::forget(bytes);
    pack(ptr, len)
}

/// Handshake: el host exige esta versión antes de entregar un lote.
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn clip_contract_version() -> i32 {
    clipping::CONTRACT_VERSION
}

/// Reserva el buffer donde el host escribirá el lote.
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn clip_alloc(size: usize) -> *mut u8 {
    let mut buf = Vec::<u8>::with_capacity(size);
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

/// Evalúa el lote en memoria y devuelve el resumen empaquetado.
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn clip_analyze(ptr: *mut u8, len: usize) -> i64 {
    let input = unsafe { std::slice::from_raw_parts(ptr, len) };
    let text = String::from_utf8_lossy(input);
    leak(evaluate_text(&text).into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_shares_the_same_cases_as_native() {
        // Este crate compila el mismo clipping.rs: su `cargo test`
        // nativo reejecuta la matriz dorada de la regla.
        assert_eq!(clipping::CASES.len(), 18);
        for (name, wire, expected) in clipping::CASES {
            assert_eq!(&evaluate_text(wire), expected, "caso {name}");
        }
    }

    #[test]
    fn guest_declares_invalid_batches() {
        let out = evaluate_text("H\tev\tcomplete\nE\t1\tobj-x\t100\tzz\t1000\t100\tpx\t1000\n");
        assert!(out.starts_with("X\tinvalid_batch\t"), "{out}");
    }
}
