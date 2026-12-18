// BEG-034/BEG-070 — Motor web: Worker del navegador que instancia el
// WASM de la regla de recorte (mismo artefacto que el oráculo wasmtime
// y que Node) y ejecuta la colección versionada única de casos
// (casos-v1.txt, entregada por la página junto a los bytes del WASM) más
// la prueba NEGATIVA de falsa correlación, reutilizando UNA instancia.
// Ningún caso vive como literal en este fichero: la colección es la
// única fuente de datos para Worker, prueba nativa, Node y laboratorio.
const COLLECTION_HEADER = "# beg070-casos version=1";

// Parser del formato v1 (espejo de parse_collection_cases en
// src/clipping.rs y del de run-node.mjs; los datos no se duplican).
function parseCasos(texto) {
  const casos = [];
  let vioCabecera = false;
  let actual = null;
  const lineas = texto.split("\n");
  for (let i = 0; i < lineas.length; i++) {
    const linea = lineas[i];
    const n = i + 1;
    if (!actual) {
      if (linea.startsWith("#")) {
        if (linea === COLLECTION_HEADER) vioCabecera = true;
        continue;
      }
      if (linea === "") continue;
      const p = linea.split("\t");
      if (p.length !== 3 || p[0] !== "CASO") throw new Error(`línea ${n}: se esperaba CASO\\t<nombre>\\t<tipo>`);
      if (casos.some((c) => c.name === p[1])) throw new Error(`línea ${n}: caso duplicado ${p[1]}`);
      if (p[2] !== "valido" && p[2] !== "invalido") throw new Error(`línea ${n}: caso ${p[1]}: tipo desconocido ${p[2]}`);
      actual = { name: p[1], valid: p[2] === "valido", wire: "", expected: "", stage: 0 };
      continue;
    }
    if (actual.stage === 0) {
      if (linea !== "WIRE") throw new Error(`caso ${actual.name} línea ${n}: se esperaba WIRE`);
      actual.stage = 1;
    } else if (actual.stage === 1) {
      if (linea === "ESPERADO") actual.stage = 2;
      else actual.wire += linea + "\n";
    } else if (linea === "FIN") {
      casos.push(actual);
      actual = null;
    } else {
      actual.expected += linea + "\n";
    }
  }
  if (!vioCabecera) throw new Error(`falta la cabecera ${COLLECTION_HEADER}`);
  if (actual) throw new Error(`caso ${actual.name}: colección truncada sin FIN`);
  if (!casos.length) throw new Error("colección sin casos");
  return casos;
}

function buscarCaso(casos, nombre) {
  const c = casos.find((x) => x.name === nombre);
  if (!c) throw new Error(`caso ${nombre} ausente en la colección`);
  return c;
}

function evaluate(ex, wire) {
  const bytes = new TextEncoder().encode(wire);
  const ptr = ex.clip_alloc(bytes.length);
  new Uint8Array(ex.memory.buffer, ptr, bytes.length).set(bytes);
  const packed = ex.clip_analyze(ptr, bytes.length); // BigInt i64
  const outPtr = Number(packed & 0xffffffffn);
  const outLen = Number(packed >> 32n);
  return new TextDecoder().decode(new Uint8Array(ex.memory.buffer, outPtr, outLen));
}

// La página entrega los bytes del WASM y el texto de la colección por
// mensaje: en file:// el fetch desde el Worker no resuelve en Chrome
// headless (comprobado con sonda), mientras que toda la evaluación
// corre aquí dentro.
// Instanciación SÍNCRONA: la asíncrona no completa antes del
// --dump-dom con virtual-time-budget (comprobado con sonda); para
// 52 KiB el coste de compilar en línea es asumible en esta demo.
self.onmessage = (e) => {
  const lines = [];
  let pass = true;
  let total = 0;
  try {
    const casos = parseCasos(e.data.casosText);
    total = casos.length;
    const bytes = e.data.bytes;
    const instance = new WebAssembly.Instance(new WebAssembly.Module(bytes), {});
    const ex = instance.exports;
    const version = ex.clip_contract_version();
    lines.push(`contract_version=${version}`);
    if (version !== 1) pass = false;
    let invalidoOk = false;
    for (const caso of casos) {
      const got = evaluate(ex, caso.wire);
      const ok = got === caso.expected;
      if (!ok) pass = false;
      lines.push(`case ${caso.name}: ${ok ? "ok" : "MISMATCH"}`);
      if (!ok) lines.push(`  expected=${JSON.stringify(caso.expected)} got=${JSON.stringify(got)}`);
      if (caso.name === "invalido_unidad") invalidoOk = ok && got.startsWith("X\tinvalid_batch\t");
    }
    // Prueba NEGATIVA de falsa correlación sobre la MISMA instancia:
    // A (falsa_correlacion_a) recorta, B (falsa_correlacion_b) no;
    // cada uno se contrasta contra su ESPERADO de la colección.
    const casoA = buscarCaso(casos, "falsa_correlacion_a");
    const casoB = buscarCaso(casos, "falsa_correlacion_b");
    const a1 = evaluate(ex, casoA.wire);
    const b1 = evaluate(ex, casoB.wire);
    const a2 = evaluate(ex, casoA.wire);
    const pairOk = a1 === casoA.expected && b1 === casoB.expected && a2 === casoA.expected && a1 !== b1;
    pass = pass && pairOk;
    lines.push(`false_correlation A-B-A: ${pairOk ? "ok" : "MISMATCH"}`);
    if (!pairOk) lines.push(`  A=${JSON.stringify(a1)} B=${JSON.stringify(b1)} A2=${JSON.stringify(a2)}`);
    pass = pass && invalidoOk;
    lines.push(`invalid_batch_declared: ${invalidoOk ? "ok" : "MISMATCH"}`);
  } catch (e) {
    pass = false;
    lines.push("ERROR " + (e && e.stack || e));
  }
  lines.push(`verdict=${pass ? "PASS" : "FAIL"}`);
  lines.push(`cases=${total} runtime=worker`);
  self.postMessage({ pass, text: lines.join("\n") });
};
