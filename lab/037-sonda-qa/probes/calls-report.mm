// BEG-037: contador de llamadas directas (opcode call) con variable de reporte.
wasm:opcode:call:before {
    report var calls: u32;
    calls++;
}
