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
//!
//! PROPIEDAD Y DURACIÓN DE LOS BÚFERES DEL ABI (BEG-102; detalle en
//! `clipping::AbiBuffers`): el invitado es dueño de UN búfer de
//! entrada y UN búfer de salida por instancia, reutilizados en cada
//! llamada — nunca se filtran con `mem::forget`. Secuencia por
//! llamada: el anfitrión llama `clip_alloc(size)` (el invitado
//! reserva/reutiliza la entrada y devuelve su puntero), escribe
//! exactamente `size` bytes, llama `clip_analyze(ptr, len)` (el
//! invitado lee la entrada y deja el resultado en la salida
//! reutilizable) y copia la salida desde el `ptr|len<<32` devuelto
//! ANTES de la siguiente llamada (la siguiente evaluación
//! sobrescribe la salida). Ambos búferes conservan la capacidad del
//! máximo visto (marca de agua acotada por
//! `clipping::ABI_MAX_INPUT_BYTES`/`ABI_MAX_OUTPUT_BYTES`) y viven
//! lo que la instancia: al destruirse, el anfitrión libera toda la
//! memoria lineal. Así, un Worker de larga vida comprueba escenas
//! repetidamente en la misma instancia con las páginas reservadas
//! estables tras calentar con el caso máximo (AC2).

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

/// Búferes del ABI de ESTA instancia (BEG-102): entrada y salida
/// reutilizables, creados perezosamente en la primera llamada.
/// Nunca se liberan por llamada ni se olvidan: la capacidad queda
/// retenida en la marca de agua y la memoria se devuelve solo al
/// destruir la instancia.
#[cfg(target_arch = "wasm32")]
static mut ABI_BUFFERS: Option<clipping::AbiBuffers> = None;

#[cfg(target_arch = "wasm32")]
fn with_buffers<R>(f: impl FnOnce(&mut clipping::AbiBuffers) -> R) -> R {
    unsafe {
        let slot = &mut *std::ptr::addr_of_mut!(ABI_BUFFERS);
        match slot {
            Some(buffers) => f(buffers),
            None => {
                *slot = Some(clipping::AbiBuffers::new());
                f(slot.as_mut().expect("búferes recién creados"))
            }
        }
    }
}

/// Handshake: el host exige esta versión antes de entregar un lote.
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn clip_contract_version() -> i32 {
    clipping::CONTRACT_VERSION
}

/// Reserva (o reutiliza) el buffer donde el host escribirá el
/// lote. El búfer es del invitado y se reutiliza en la siguiente
/// llamada (BEG-102): el host escribe `size` bytes y no libera nada.
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn clip_alloc(size: usize) -> *mut u8 {
    with_buffers(|buffers| buffers.alloc_input(size))
}

/// Evalúa el lote en memoria y devuelve el resumen empaquetado en
/// el búfer de salida reutilizable del invitado. El host debe
/// copiar la salida antes de la siguiente llamada (BEG-102).
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn clip_analyze(ptr: *mut u8, len: usize) -> i64 {
    // El resultado se materializa como `String` propia antes de
    // tocar los búferes: la rebanada de entrada (prestado del búfer
    // reutilizable) no sobrevive a la copia a la salida.
    let result = {
        let input = unsafe { std::slice::from_raw_parts(ptr, len) };
        let text = String::from_utf8_lossy(input);
        evaluate_text(&text)
    };
    with_buffers(|buffers| {
        buffers.set_output(result.as_bytes());
        pack(buffers.output().as_ptr() as *mut u8, buffers.output().len())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load_collection() -> Vec<clipping::CollectionCase> {
        // BEG-070: la colección única vive en demo/clipping/ y este
        // crate la lee desde el árbol (su raíz es rules/clipping-guest).
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../demo/clipping/casos-v1.txt");
        let text = std::fs::read_to_string(&path).expect("leer casos-v1.txt");
        clipping::parse_collection_cases(&text).expect("colección v1 válida")
    }

    #[test]
    fn guest_shares_the_same_cases_as_native() {
        // Este crate compila el mismo clipping.rs: su `cargo test`
        // nativo reejecuta la colección versionada de la regla.
        let cases = load_collection();
        assert_eq!(cases.len(), 23);
        for case in &cases {
            assert_eq!(&evaluate_text(&case.wire), &case.expected, "caso {}", case.name);
        }
    }

    #[test]
    fn guest_declares_invalid_batches() {
        let cases = load_collection();
        let bad = clipping::find_case(&cases, "invalido_unidad");
        let out = evaluate_text(&bad.wire);
        assert!(out.starts_with("X\tinvalid_batch\t"), "{out}");
        assert_eq!(out, bad.expected, "caso invalido_unidad");
    }
}
