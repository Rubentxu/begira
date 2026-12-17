// BEG-034 — Motor web: Worker del navegador que instancia el WASM
// de la regla de recorte (mismo artefacto que el oráculo wasmtime y
// que Node) y ejecuta la matriz completa de casos + la prueba
// NEGATIVA de falsa correlación, reutilizando UNA instancia.
// Los casos espejan la matriz dorada de src/clipping.rs (CASES).
const CASES = [
  ["borde_exacto", "H\tev-borde\tcomplete\nE\t1\tobj-x\t100000\tpx\t1000\t100000\tpx\t1000\n", "S\tbegira.clipping/1\tev-borde\t1\t0\t1\t0\nV\tobj-x\tsin_recorte\tpx\t-\n"],
  ["justo_sobre", "H\tev-sobre\tcomplete\nE\t1\tobj-x\t100001\tpx\t1000\t100000\tpx\t1000\n", "S\tbegira.clipping/1\tev-sobre\t1\t1\t0\t0\nV\tobj-x\trecorte_confirmado\tpx\t-\n"],
  ["justo_bajo", "H\tev-bajo\tcomplete\nE\t1\tobj-x\t99999\tpx\t1000\t100000\tpx\t1000\n", "S\tbegira.clipping/1\tev-bajo\t1\t0\t1\t0\nV\tobj-x\tsin_recorte\tpx\t-\n"],
  ["cero_a_cero", "H\tev-cero\tcomplete\nE\t1\tobj-x\t0\tpx\t1000\t0\tpx\t1000\n", "S\tbegira.clipping/1\tev-cero\t1\t0\t1\t0\nV\tobj-x\tsin_recorte\tpx\t-\n"],
  ["falta_medida", "H\tev-falta\tcomplete\nE\t1\tobj-x\t-\t-\t-\t100000\tpx\t1000\n", "S\tbegira.clipping/1\tev-falta\t1\t0\t0\t1\nV\tobj-x\tno_afirmable\t-\tfalta_fuente\n"],
  ["falta_caja", "H\tev-falta2\tcomplete\nE\t1\tobj-x\t100000\tpx\t1000\t-\t-\t-\n", "S\tbegira.clipping/1\tev-falta2\t1\t0\t0\t1\nV\tobj-x\tno_afirmable\t-\tfalta_fuente\n"],
  ["falta_parcial", "H\tev-parcial\tcomplete\nE\t1\tobj-x\t100000\t-\t1000\t100000\tpx\t1000\n", "S\tbegira.clipping/1\tev-parcial\t1\t0\t0\t1\nV\tobj-x\tno_afirmable\t-\tfalta_fuente\n"],
  ["escala_unidades", "H\tev-uni\tcomplete\nE\t1\tobj-x\t100000\tpx\t1000\t100000\tpt\t1000\n", "S\tbegira.clipping/1\tev-uni\t1\t0\t0\t1\nV\tobj-x\tno_afirmable\t-\tescala_distinta\n"],
  ["escala_factor", "H\tev-esc\tcomplete\nE\t1\tobj-x\t100000\tpx\t1000\t100000\tpx\t2000\n", "S\tbegira.clipping/1\tev-esc\t1\t0\t0\t1\nV\tobj-x\tno_afirmable\t-\tescala_distinta\n"],
  ["desorden", "H\tev-orden\tcomplete\nE\t3\tobj-c\t-\t-\t-\t50000\tpx\t1000\nE\t1\tobj-a\t10000\tpx\t1000\t20000\tpx\t1000\nE\t2\tobj-b\t30000\tpx\t1000\t20000\tpx\t1000\n", "S\tbegira.clipping/1\tev-orden\t3\t1\t1\t1\nV\tobj-a\tsin_recorte\tpx\t-\nV\tobj-b\trecorte_confirmado\tpx\t-\nV\tobj-c\tno_afirmable\t-\tfalta_fuente\n"],
  ["perdida_interior", "H\tev-hueco\tcomplete\nE\t1\tobj-x\t200000\tpx\t1000\t100000\tpx\t1000\nE\t3\tobj-y\t10000\tpx\t1000\t20000\tpx\t1000\n", "S\tbegira.clipping/1\tev-hueco\t2\t0\t0\t2\nV\tobj-x\tno_afirmable\t-\thueco_relevante\nV\tobj-y\tno_afirmable\t-\thueco_relevante\n"],
  ["perdida_inicial", "H\tev-hueco0\tcomplete\nE\t2\tobj-x\t200000\tpx\t1000\t100000\tpx\t1000\n", "S\tbegira.clipping/1\tev-hueco0\t1\t0\t0\t1\nV\tobj-x\tno_afirmable\t-\thueco_relevante\n"],
  ["duplicado", "H\tev-dup\tcomplete\nE\t1\tobj-x\t200000\tpx\t1000\t100000\tpx\t1000\nE\t1\tobj-y\t10000\tpx\t1000\t20000\tpx\t1000\n", "S\tbegira.clipping/1\tev-dup\t2\t0\t0\t2\nV\tobj-x\tno_afirmable\t-\thueco_relevante\nV\tobj-y\tno_afirmable\t-\thueco_relevante\n"],
  ["incompleto_declarado", "H\tev-inc\tincomplete\nE\t1\tobj-x\t200000\tpx\t1000\t100000\tpx\t1000\n", "S\tbegira.clipping/1\tev-inc\t1\t0\t0\t1\nV\tobj-x\tno_afirmable\t-\thueco_relevante\n"],
  ["hueco_antes_que_falta", "H\tev-prec\tcomplete\nE\t1\tobj-a\t-\t-\t-\t100000\tpx\t1000\nE\t3\tobj-b\t10000\tpx\t1000\t20000\tpx\t1000\n", "S\tbegira.clipping/1\tev-prec\t2\t0\t0\t2\nV\tobj-a\tno_afirmable\t-\thueco_relevante\nV\tobj-b\tno_afirmable\t-\thueco_relevante\n"],
  ["ultimo_gana", "H\tev-ult\tcomplete\nE\t1\tobj-x\t200000\tpx\t1000\t100000\tpx\t1000\nE\t2\tobj-x\t100000\tpx\t1000\t100000\tpx\t1000\n", "S\tbegira.clipping/1\tev-ult\t1\t0\t1\t0\nV\tobj-x\tsin_recorte\tpx\t-\n"],
  ["ultimo_sin_fuente", "H\tev-ult2\tcomplete\nE\t1\tobj-x\t200000\tpx\t1000\t100000\tpx\t1000\nE\t2\tobj-x\t-\t-\t-\t100000\tpx\t1000\n", "S\tbegira.clipping/1\tev-ult2\t1\t0\t0\t1\nV\tobj-x\tno_afirmable\t-\tfalta_fuente\n"],
  ["vacio", "H\tev-vacio\tcomplete\n", "S\tbegira.clipping/1\tev-vacio\t0\t0\t0\t0\n"],
];
const PAIR_A = "H\tev-A\tcomplete\nE\t1\tobj-x\t200000\tpx\t1000\t100000\tpx\t1000\n";
const PAIR_B = "H\tev-B\tcomplete\nE\t1\tobj-x\t50000\tpx\t1000\t100000\tpx\t1000\n";
const EXPECTED_A = "S\tbegira.clipping/1\tev-A\t1\t1\t0\t0\nV\tobj-x\trecorte_confirmado\tpx\t-\n";
const EXPECTED_B = "S\tbegira.clipping/1\tev-B\t1\t0\t1\t0\nV\tobj-x\tsin_recorte\tpx\t-\n";

function evaluate(ex, wire) {
  const bytes = new TextEncoder().encode(wire);
  const ptr = ex.clip_alloc(bytes.length);
  new Uint8Array(ex.memory.buffer, ptr, bytes.length).set(bytes);
  const packed = ex.clip_analyze(ptr, bytes.length); // BigInt i64
  const outPtr = Number(packed & 0xffffffffn);
  const outLen = Number(packed >> 32n);
  return new TextDecoder().decode(new Uint8Array(ex.memory.buffer, outPtr, outLen));
}

// La página entrega los bytes del WASM por mensaje: en file:// el
// fetch desde el Worker no resuelve en Chrome headless (comprobado
// con sonda), mientras que toda la evaluación corre aquí dentro.
// Instanciación SÍNCRONA: la asíncrona no completa antes del
// --dump-dom con virtual-time-budget (comprobado con sonda); para
// 52 KiB el coste de compilar en línea es asumible en esta demo.
self.onmessage = (e) => {
  const lines = [];
  let pass = true;
  try {
    const bytes = e.data.bytes;
    const instance = new WebAssembly.Instance(new WebAssembly.Module(bytes), {});
    const ex = instance.exports;
    const version = ex.clip_contract_version();
    lines.push(`contract_version=${version}`);
    if (version !== 1) pass = false;
    for (const [name, wire, expected] of CASES) {
      const got = evaluate(ex, wire);
      const ok = got === expected;
      if (!ok) pass = false;
      lines.push(`case ${name}: ${ok ? 'ok' : 'MISMATCH'}`);
      if (!ok) lines.push(`  expected=${JSON.stringify(expected)} got=${JSON.stringify(got)}`);
    }
    // Prueba NEGATIVA de falsa correlación sobre la MISMA instancia.
    const a1 = evaluate(ex, PAIR_A);
    const b1 = evaluate(ex, PAIR_B);
    const a2 = evaluate(ex, PAIR_A);
    const pairOk = a1 === EXPECTED_A && b1 === EXPECTED_B && a2 === EXPECTED_A && a1 !== b1;
    pass = pass && pairOk;
    lines.push(`false_correlation A-B-A: ${pairOk ? 'ok' : 'MISMATCH'}`);
    if (!pairOk) lines.push(`  A=${JSON.stringify(a1)} B=${JSON.stringify(b1)} A2=${JSON.stringify(a2)}`);
    // Lote inválido: declarado, sin veredicto.
    const bad = evaluate(ex, "H\tev\tcomplete\nE\t1\tobj-x\t100\tzz\t1000\t100\tpx\t1000\n");
    const badOk = bad.startsWith("X\tinvalid_batch\t");
    pass = pass && badOk;
    lines.push(`invalid_batch_declared: ${badOk ? 'ok' : 'MISMATCH ' + JSON.stringify(bad)}`);
  } catch (e) {
    pass = false;
    lines.push('ERROR ' + (e && e.stack || e));
  }
  lines.push(`verdict=${pass ? 'PASS' : 'FAIL'}`);
  lines.push(`cases=${CASES.length} runtime=worker`);
  self.postMessage({ pass, text: lines.join('\n') });
};
