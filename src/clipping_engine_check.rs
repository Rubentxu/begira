//! BEG-034 — Oráculo de equivalencia entre motores (solo tests).
//!
//! Ejecuta el invitado WASM de la regla (`tests/fixtures/wasm/
//! clipping.wasm`, compilado desde el mismo `src/clipping.rs` por
//! `rules/clipping-guest/build-wasm.sh`) bajo wasmtime, con instancia
//! fresca por oráculo y superficie vacía (sin imports), y compara su
//! TSV byte a byte con el motor nativo y con la matriz dorada. El
//! motor web real es el Worker de `demo/clipping/` sobre ESTE mismo
//! artefacto; este oráculo es la comparación exhaustiva que
//! `cargo test` puede repetir.

use wasmtime::{Config, Instance, Memory, Module, Store, TypedFunc};

use crate::clipping;

const GUEST_WASM: &[u8] = include_bytes!("../tests/fixtures/wasm/clipping.wasm");

struct Guest {
    store: Store<()>,
    instance: Instance,
    memory: Memory,
}

impl Guest {
    fn new() -> Self {
        let mut config = Config::new();
        config.consume_fuel(true);
        let engine = wasmtime::Engine::new(&config).expect("engine wasmtime");
        let module = Module::new(&engine, GUEST_WASM).expect("módulo clipping válido");
        let imports: Vec<String> = module
            .imports()
            .map(|i| format!("{}.{}", i.module(), i.name()))
            .collect();
        assert!(imports.is_empty(), "huésped sin imports: {imports:?}");
        let mut store = Store::new(&engine, ());
        store.set_fuel(50_000_000).expect("fuel");
        let instance = Instance::new(&mut store, &module, &[]).expect("instancia");
        let memory = instance.get_memory(&mut store, "memory").expect("memory");
        let version: TypedFunc<(), i32> = instance
            .get_typed_func(&mut store, "clip_contract_version")
            .expect("clip_contract_version");
        assert_eq!(
            version.call(&mut store, ()).expect("handshake"),
            clipping::CONTRACT_VERSION
        );
        for export in ["clip_alloc", "clip_analyze"] {
            assert!(instance.get_export(&mut store, export).is_some());
        }
        Self {
            store,
            instance,
            memory,
        }
    }

    fn run(&mut self, wire: &str) -> String {
        // Fuel por caso (BEG-070): la colección incluye el límite de
        // escala (4096 entradas ≈ 37M de fuel); sin reponer, el caso
        // de escala agotaría el fuel acumulado de los casos previos.
        self.store.set_fuel(50_000_000).expect("fuel");
        let alloc: TypedFunc<i32, i32> = self
            .instance
            .get_typed_func(&mut self.store, "clip_alloc")
            .expect("clip_alloc");
        let analyze: TypedFunc<(i32, i32), i64> = self
            .instance
            .get_typed_func(&mut self.store, "clip_analyze")
            .expect("clip_analyze");
        let ptr = alloc
            .call(&mut self.store, wire.len() as i32)
            .expect("alloc");
        self.memory
            .write(&mut self.store, ptr as usize, wire.as_bytes())
            .expect("escribir lote");
        let packed = analyze
            .call(&mut self.store, (ptr, wire.len() as i32))
            .expect("analyze");
        let out_len = (packed >> 32) as usize;
        let mut buf = vec![0u8; out_len];
        self.memory
            .read(&self.store, (packed & 0xFFFF_FFFF) as usize, &mut buf)
            .expect("leer respuesta");
        String::from_utf8(buf).expect("respuesta UTF-8")
    }

    /// Páginas reservadas (memoria lineal) de esta instancia.
    fn pages(&self) -> u64 {
        self.memory.size(&self.store)
    }
}

fn native_tsv(wire: &str) -> String {
    clipping::render_tsv(&clipping::evaluate_wire(wire).expect("caso válido"))
}

#[test]
fn wasm_engine_matches_native_and_golden() {
    let mut guest = Guest::new();
    for case in clipping::collection_cases() {
        let wasm = guest.run(&case.wire);
        assert_eq!(wasm, case.expected, "WASM caso {}", case.name);
        if case.valid {
            assert_eq!(wasm, native_tsv(&case.wire), "nativo vs WASM caso {}", case.name);
        }
    }
}

#[test]
fn false_correlation_never_merges_on_reused_wasm_instance() {
    // Prueba NEGATIVA del DoD: dos lotes parecidos (mismo objeto,
    // misma seq) con veredictos opuestos NO deben fusionarse ni
    // contaminarse, ni siquiera reutilizando la MISMA instancia
    // WASM (A, B, A): estados separados y correctos.
    let cases = clipping::collection_cases();
    let case_a = clipping::find_case(&cases, "falsa_correlacion_a");
    let case_b = clipping::find_case(&cases, "falsa_correlacion_b");
    let (a, b) = (&case_a.wire, &case_b.wire);
    let (expected_a, expected_b) = (&case_a.expected, &case_b.expected);
    assert_eq!(&native_tsv(a), expected_a);
    assert_eq!(&native_tsv(b), expected_b);

    let mut guest = Guest::new();
    let a1 = guest.run(a);
    let b1 = guest.run(b);
    let a2 = guest.run(a);
    assert_eq!(&a1, expected_a);
    assert_eq!(&b1, expected_b);
    assert_eq!(&a2, expected_a, "A tras B no debe contaminarse");
    assert_ne!(a1, b1);
    assert!(!b1.contains("ev-A") && !a2.contains("ev-B"));

    // Orden inverso con instancia nueva: mismos veredictos.
    let mut guest2 = Guest::new();
    assert_eq!(&guest2.run(b), expected_b);
    assert_eq!(&guest2.run(a), expected_a);
}

#[test]
fn wasm_engine_declares_invalid_batches_like_native() {
    let cases = clipping::collection_cases();
    let bad = clipping::find_case(&cases, "invalido_unidad");
    let mut guest = Guest::new();
    let out = guest.run(&bad.wire);
    assert!(out.starts_with("X\tinvalid_batch\t"), "{out}");
    assert_eq!(out, bad.expected, "caso invalido_unidad");
    assert_eq!(
        clipping::evaluate_wire(&bad.wire).expect_err("inválido").kind(),
        "invalid_batch"
    );
}

/// BEG-102 (AC2/DoD): en UNA instancia reutilizada, tras calentar
/// con el caso máximo (`escala_max_exacta`), 32 repeticiones
/// adicionales mantienen las páginas reservadas estables dentro
/// del límite documentado (`ABI_PAGE_LIMIT_AFTER_WARMUP`) y cada
/// resultado sigue siendo el esperado (sin resultados rancios del
/// búfer de salida reutilizado). Antes del arreglo, cada llamada
/// filtraba entrada y salida y la serie crecía sin estabilizar.
#[test]
fn reused_instance_pages_stabilize_after_warming_with_max_case() {
    let cases = clipping::collection_cases();
    let max = clipping::find_case(&cases, "escala_max_exacta");
    assert!(
        max.wire.len() <= clipping::ABI_MAX_INPUT_BYTES,
        "el caso máximo de calentamiento cabe en el presupuesto del ABI"
    );
    let mut guest = Guest::new();
    assert_eq!(guest.run(&max.wire), max.expected, "calentamiento");
    let warm_pages = guest.pages();
    assert!(
        warm_pages <= clipping::ABI_PAGE_LIMIT_AFTER_WARMUP,
        "tras calentar: {warm_pages} páginas sobre el límite {}",
        clipping::ABI_PAGE_LIMIT_AFTER_WARMUP
    );
    let mut series: Vec<u64> = Vec::with_capacity(32);
    for _ in 0..32 {
        assert_eq!(guest.run(&max.wire), max.expected, "repetición estable");
        series.push(guest.pages());
    }
    assert!(
        series.iter().all(|&p| p == warm_pages),
        "las 32 repeticiones deben quedar en las {warm_pages} del calentamiento: {series:?}"
    );
}

/// BEG-102 (AC3): control de mutación sobre el artefacto
/// reconstruido, en la MISMA instancia reutilizada: mutar el ancho
/// medido de `borde_exacto` (100000 → 100001) debe voltear el
/// veredicto en el WASM igual que en nativo, y deshacer la mutación
/// debe restaurar el resultado. Prueba que la reutilización de
/// búferes no sirve resultados obsoletos.
#[test]
fn mutation_flips_verdict_on_rebuilt_artifact_same_instance() {
    let cases = clipping::collection_cases();
    let borde = clipping::find_case(&cases, "borde_exacto");
    let mutated = borde
        .wire
        .replacen("\t100000\tpx\t1000\t100000\t", "\t100001\tpx\t1000\t100000\t", 1);
    assert_ne!(mutated, borde.wire, "la mutación debe cambiar el cable");
    assert!(native_tsv(&mutated).contains("recorte_confirmado"));

    let mut guest = Guest::new();
    assert_eq!(guest.run(&borde.wire), borde.expected, "original: sin recorte");
    let out = guest.run(&mutated);
    assert_eq!(out, native_tsv(&mutated), "mutado: nativo y WASM coinciden");
    assert!(out.contains("recorte_confirmado"), "{out}");
    assert_eq!(guest.run(&borde.wire), borde.expected, "deshacer: sin recorte otra vez");
}
