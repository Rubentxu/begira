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
}

fn native_tsv(wire: &str) -> String {
    clipping::render_tsv(&clipping::evaluate_wire(wire).expect("caso válido"))
}

#[test]
fn wasm_engine_matches_native_and_golden() {
    let mut guest = Guest::new();
    for (name, wire, expected) in clipping::CASES {
        let wasm = guest.run(wire);
        assert_eq!(&wasm, expected, "WASM caso {name}");
        assert_eq!(wasm, native_tsv(wire), "nativo vs WASM caso {name}");
    }
}

#[test]
fn false_correlation_never_merges_on_reused_wasm_instance() {
    // Prueba NEGATIVA del DoD: dos lotes parecidos (mismo objeto,
    // misma seq) con veredictos opuestos NO deben fusionarse ni
    // contaminarse, ni siquiera reutilizando la MISMA instancia
    // WASM (A, B, A): estados separados y correctos.
    let a = "H\tev-A\tcomplete\nE\t1\tobj-x\t200000\tpx\t1000\t100000\tpx\t1000\n";
    let b = "H\tev-B\tcomplete\nE\t1\tobj-x\t50000\tpx\t1000\t100000\tpx\t1000\n";
    let expected_a =
        "S\tbegira.clipping/1\tev-A\t1\t1\t0\t0\nV\tobj-x\trecorte_confirmado\tpx\t-\n";
    let expected_b = "S\tbegira.clipping/1\tev-B\t1\t0\t1\t0\nV\tobj-x\tsin_recorte\tpx\t-\n";
    assert_eq!(native_tsv(a), expected_a);
    assert_eq!(native_tsv(b), expected_b);

    let mut guest = Guest::new();
    let a1 = guest.run(a);
    let b1 = guest.run(b);
    let a2 = guest.run(a);
    assert_eq!(a1, expected_a);
    assert_eq!(b1, expected_b);
    assert_eq!(a2, expected_a, "A tras B no debe contaminarse");
    assert_ne!(a1, b1);
    assert!(!b1.contains("ev-A") && !a2.contains("ev-B"));

    // Orden inverso con instancia nueva: mismos veredictos.
    let mut guest2 = Guest::new();
    assert_eq!(guest2.run(b), expected_b);
    assert_eq!(guest2.run(a), expected_a);
}

#[test]
fn wasm_engine_declares_invalid_batches_like_native() {
    let mut guest = Guest::new();
    let bad = "H\tev\tcomplete\nE\t1\tobj-x\t100\tzz\t1000\t100\tpx\t1000\n";
    let out = guest.run(bad);
    assert!(out.starts_with("X\tinvalid_batch\t"), "{out}");
    assert_eq!(
        clipping::evaluate_wire(bad).expect_err("inválido").kind(),
        "invalid_batch"
    );
}
