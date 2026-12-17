//! BEG-037 — Runner mínimo de laboratorio (NO producción).
//!
//! Ejecuta el guest `begira.clipping/1` (exports `clip_contract_version`,
//! `clip_alloc`, `clip_analyze`, memoria `memory`) sobre un `.wasm`
//! cualquiera pasado por línea de comandos —original o copia
//! instrumentada— con instancia fresca por repetición, y mide:
//! tiempo de compilación del módulo, tiempo por ejecución, fuel
//! restante (si el motor lo mide) y tamaño de memoria tras la llamada.
//!
//! Uso:
//!   runner <wasm> <wire.tsv> [--repeat N] [--fuel N] [--list]
//!
//! Salida por stdout: el TSV del guest (tal cual). Diagnósticos y
//! mediciones por stderr con prefijo `lab037:`.

use std::time::Instant;

use wasmtime::{Config, Engine, ExternType, Instance, Memory, Module, Store, TypedFunc, Val};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("uso: runner <wasm> <wire.tsv> [--repeat N] [--fuel N] [--list]");
        std::process::exit(2);
    }
    let wasm_path = &args[1];
    let wire_path = &args[2];
    let mut repeat: usize = 1;
    let mut fuel: u64 = 50_000_000;
    let mut list_only = false;
    let mut i = 3;
    while i < args.len() {
        match args[i].as_str() {
            "--repeat" => {
                repeat = args[i + 1].parse().expect("--repeat numérico");
                i += 2;
            }
            "--fuel" => {
                fuel = args[i + 1].parse().expect("--fuel numérico");
                i += 2;
            }
            "--list" => {
                list_only = true;
                i += 1;
            }
            other => {
                eprintln!("argumento desconocido: {other}");
                std::process::exit(2);
            }
        }
    }

    let bytes = std::fs::read(wasm_path).expect("leer wasm");
    let wire = std::fs::read_to_string(wire_path).expect("leer wire");

    let mut config = Config::new();
    config.consume_fuel(true);
    let engine = Engine::new(&config).expect("engine");
    let t0 = Instant::now();
    let module = match Module::new(&engine, &bytes) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("lab037: ERROR al compilar/módulo inválido: {e:#}");
            std::process::exit(3);
        }
    };
    eprintln!("lab037: compile_ms={:.3}", t0.elapsed().as_secs_f64() * 1e3);

    let imports: Vec<String> = module
        .imports()
        .map(|im| format!("{}.{}", im.module(), im.name()))
        .collect();
    eprintln!("lab037: imports={imports:?}");
    for export in module.exports() {
        eprintln!("lab037: export {} : {:?}", export.name(), export.ty());
    }
    if list_only {
        return;
    }

    let mut last_out = String::new();
    for rep in 0..repeat {
        let mut store = Store::new(&engine, ());
        if let Err(e) = store.set_fuel(fuel) {
            eprintln!("lab037: ERROR set_fuel: {e:#}");
            std::process::exit(4);
        }
        let instance = match Instance::new(&mut store, &module, &[]) {
            Ok(inst) => inst,
            Err(e) => {
                eprintln!("lab037: ERROR al instanciar (rep {rep}): {e:#}");
                std::process::exit(5);
            }
        };
        let memory: Memory = instance
            .get_memory(&mut store, "memory")
            .expect("export memory");
        let version: TypedFunc<(), i32> = instance
            .get_typed_func(&mut store, "clip_contract_version")
            .expect("clip_contract_version");
        let declared = version.call(&mut store, ()).expect("handshake");
        assert_eq!(declared, 1, "contrato esperado 1, declarado {declared}");
        let alloc: TypedFunc<i32, i32> = instance
            .get_typed_func(&mut store, "clip_alloc")
            .expect("clip_alloc");
        let analyze: TypedFunc<(i32, i32), i64> = instance
            .get_typed_func(&mut store, "clip_analyze")
            .expect("clip_analyze");

        let t1 = Instant::now();
        let ptr = alloc.call(&mut store, wire.len() as i32).expect("alloc");
        memory
            .write(&mut store, ptr as usize, wire.as_bytes())
            .expect("escribir lote");
        let packed = analyze
            .call(&mut store, (ptr, wire.len() as i32))
            .expect("analyze");
        let elapsed_ms = t1.elapsed().as_secs_f64() * 1e3;

        let out_len = (packed >> 32) as usize;
        let mut buf = vec![0u8; out_len];
        memory
            .read(&store, (packed & 0xFFFF_FFFF) as usize, &mut buf)
            .expect("leer respuesta");
        last_out = String::from_utf8(buf).expect("respuesta UTF-8");

        let fuel_left = store.get_fuel().unwrap_or(u64::MAX);
        let mem_pages = memory.size(&store);
        let mem_bytes = mem_pages * 65536;
        eprintln!(
            "lab037: rep={rep} run_ms={elapsed_ms:.3} fuel_used={} mem_bytes={mem_bytes}",
            fuel - fuel_left
        );
        // Globales exportados: una copia instrumentada podría exponer
        // contadores ahí; se reportan si existen (señal real o ausencia).
        for export in module.exports() {
            if matches!(export.ty(), ExternType::Global(_)) {
                if let Some(g) = instance.get_global(&mut store, export.name()) {
                    let v: Val = g.get(&mut store);
                    eprintln!("lab037: global {} = {:?}", export.name(), v);
                }
            }
        }
    }
    print!("{last_out}");
}
