// BEG-032: ejecuta el MISMO sonda.wasm fuera del navegador (Node).
// Sustitucion declarada si Chrome headless no puede correr en el sandbox:
// el comando pendiente en navegador real esta en README.md.
import { readFileSync } from 'node:fs';

const bytes = readFileSync(new URL('./sonda.wasm', import.meta.url));
const { instance } = await WebAssembly.instantiate(bytes, {});
const ex = instance.exports;
let acc = 0;
for (let i = 0; i < 3; i++) { acc += ex.sonda_measure_pass(0); acc += ex.sonda_measure_pass(1); }
const t0 = performance.now();
for (let i = 0; i < 20; i++) acc += ex.sonda_measure_pass(0);
const msWithout = (performance.now() - t0) / 20;
const t1 = performance.now();
for (let i = 0; i < 20; i++) acc += ex.sonda_measure_pass(1);
const msWith = (performance.now() - t1) / 20;
const overhead = msWithout > 0 ? ((msWith - msWithout) / msWithout) * 100 : 0;
const pass = ex.sonda_run_all(overhead, msWithout, msWith);
const ptr = ex.sonda_summary_ptr(), len = ex.sonda_summary_len();
const text = new TextDecoder().decode(new Uint8Array(ex.memory.buffer, ptr, len));
console.log(text);
console.log(`wasm_pass=${pass} checksum=${acc.toFixed(3)} runtime=node`);
process.exit(pass === 1 ? 0 : 1);
