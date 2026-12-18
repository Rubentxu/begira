//! Invitado de prueba del contrato BEG-033 (sustitución core declarada:
//! el contrato normativo es `wit/analyzer.wit`; esta ABI de módulo core
//! —versión declarada + lote en memoria + hallazgos empaquetados— es el
//! equivalente ejecutable en esta entrega).
//!
//! Entrada (bytes escritos por el anfitrión en `begira_alloc`):
//! líneas `OP\t<operación>\t<dur_ms>\t<ok|error>`.
//! Salida (bytes señalados por el i64 empaquetado ptr|len<<32):
//! líneas `F\t<código>\t<operación>\t<dur_ms>`.
//!
//! Selecciona el comportamiento con UNA feature por build
//! (`tests/wasm-guests/build.sh` genera cada `.wasm` de fixtures).

/// Quema de CPU sin efectos observables (features slow-version y
/// split-burn de BEG-069): cadena serial que el JIT no puede eliminar.
#[allow(dead_code)]
fn burn(iterations: u64) {
    let mut x: u64 = 0;
    for _ in 0..iterations {
        x = x.wrapping_add(1);
        std::hint::black_box(x);
    }
    std::hint::black_box(x);
}

/// Versión de contrato que declara esta regla antes de recibir datos.
#[no_mangle]
pub extern "C" fn begira_contract_version() -> i32 {
    #[cfg(feature = "slow-version")]
    burn(300_000_000);
    #[cfg(feature = "split-burn")]
    burn(3_000_000);
    if cfg!(feature = "incompatible") {
        2
    } else {
        1
    }
}

#[cfg(not(feature = "wrong-alloc"))]
#[no_mangle]
pub extern "C" fn begira_alloc(size: usize) -> *mut u8 {
    let mut buf = Vec::<u8>::with_capacity(size);
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

/// Misma versión numérica (1) con firma distinta (BEG-069): un
/// parámetro extra que el contrato aceptado no declara.
#[cfg(feature = "wrong-alloc")]
#[no_mangle]
pub extern "C" fn begira_alloc(size: usize, _extra: usize) -> *mut u8 {
    let mut buf = Vec::<u8>::with_capacity(size);
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

/// Exportación fuera del contrato aceptado (BEG-069): la ruta tipada
/// la rechaza; la ruta legacy del módulo anterior la tolera.
#[cfg(feature = "extra-export")]
#[no_mangle]
pub extern "C" fn begira_extra_probe() -> i32 {
    7
}

#[cfg(feature = "importer")]
#[link(wasm_import_module = "begira.net")]
extern "C" {
    fn fetch() -> i32;
}

fn pack(ptr: *mut u8, len: usize) -> i64 {
    ((len as i64) << 32) | (ptr as i64 & 0xFFFF_FFFF)
}

fn leak(bytes: Vec<u8>) -> i64 {
    let len = bytes.len();
    let ptr = bytes.as_ptr() as *mut u8;
    std::mem::forget(bytes);
    pack(ptr, len)
}

#[cfg(not(feature = "wrong-analyze"))]
#[no_mangle]
pub extern "C" fn begira_analyze(ptr: *mut u8, len: usize) -> i64 {
    analyze_body(ptr, len)
}

/// Misma versión numérica (1) con firma distinta (BEG-069): un
/// parámetro extra que el contrato aceptado no declara.
#[cfg(feature = "wrong-analyze")]
#[no_mangle]
pub extern "C" fn begira_analyze(ptr: *mut u8, len: usize, _extra: usize) -> i64 {
    analyze_body(ptr, len)
}

fn analyze_body(ptr: *mut u8, len: usize) -> i64 {
    #[cfg(feature = "split-burn")]
    burn(3_000_000);
    #[cfg(feature = "cpu-loop")]
    {
        let mut x: u64 = 0;
        loop {
            x = x.wrapping_add(1);
            std::hint::black_box(x);
        }
    }
    #[cfg(feature = "mem-bomb")]
    {
        let mut keep: Vec<Vec<u8>> = Vec::new();
        loop {
            keep.push(vec![1u8; 64 * 1024]);
            std::hint::black_box(&keep);
        }
    }
    #[cfg(feature = "importer")]
    {
        // Nunca debería ejecutarse: el anfitrión deniega la
        // importación antes de instanciar. Si llegara, aborta.
        let code = unsafe { fetch() };
        if code == 0 {
            std::process::abort();
        }
    }
    #[cfg(feature = "oversize")]
    {
        return leak(vec![b'A'; 1024 * 1024]);
    }

    let input = unsafe { std::slice::from_raw_parts(ptr, len) };
    let text = String::from_utf8_lossy(input);
    let mut out = String::new();
    for line in text.lines() {
        let mut parts = line.split('\t');
        if parts.next() != Some("OP") {
            continue;
        }
        let (Some(name), Some(dur), Some(state)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let dur_ms: u64 = dur.parse().unwrap_or(0);
        if cfg!(feature = "bad-code") && state == "error" {
            out.push_str(&format!("F\tfree text not in vocabulary\t{name}\t{dur_ms}\n"));
        } else if state == "error" {
            out.push_str(&format!("F\tfailed-operation\t{name}\t{dur_ms}\n"));
        } else if dur_ms >= 1000 {
            out.push_str(&format!("F\tslow-operation\t{name}\t{dur_ms}\n"));
        }
    }
    leak(out.into_bytes())
}
