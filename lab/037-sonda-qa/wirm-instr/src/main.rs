//! BEG-037 — Instrumentador Wirm mínimo de laboratorio.
//!
//! Añade al módulo core un global mutable exportado
//! `lab037_calls` (i32, init 0) y, antes de cada opcode `call`,
//! inyecta `global.get; i32.const 1; i32.add; global.set`.
//! Sin imports nuevos: la superficie sigue vacía (0 imports), a
//! diferencia de la vía imported de Whamm.
//! Uso: wirm-instr <in.wasm> <out.wasm>
use wirm::ir::types::{DataType, InitExpr};
use wirm::iterator::iterator_trait::{IteratingInstrumenter, Iterator};
use wirm::iterator::module_iterator::ModuleIterator;
use wirm::{Module, Opcode};
use wirm::wasmparser::Operator;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    assert!(args.len() == 3, "uso: wirm-instr <in.wasm> <out.wasm>");
    let bytes = std::fs::read(&args[1]).expect("leer wasm");
    let mut module = Module::parse(&bytes, false, false).expect("wirm parse");
    let gid = module.add_global(
        InitExpr::new(vec![wirm::wasmparser::Operator::I32Const { value: 0 }]),
        DataType::I32,
        true,
        false,
    );
    module.exports.add_export_global("lab037_calls".to_string(), gid.0);
    let mut count: u64 = 0;
    {
        let mut it = ModuleIterator::new(&mut module, &vec![]);
        loop {
            if matches!(it.curr_op(), Some(Operator::Call { .. })) {
                it.before()
                    .global_get(gid)
                    .i32_const(1)
                    .i32_add()
                    .global_set(gid);
                count += 1;
            }
            if it.next().is_none() {
                break;
            }
        }
    }
    let out = module.encode().expect("wirm encode");
    std::fs::write(&args[2], &out).expect("escribir copia");
    eprintln!("lab037-wirm: gid={} call_sites={count} bytes_in={} bytes_out={}", gid.0, bytes.len(), out.len());
}
