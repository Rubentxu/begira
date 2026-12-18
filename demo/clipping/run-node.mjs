// BEG-034/BEG-070: ejecuta el MISMO clipping.wasm fuera del navegador
// (Node) con la colección versionada única (casos-v1.txt) y la misma
// instancia reutilizada que el Worker. Ningún caso vive como literal
// en este fichero: la colección alimenta todas las superficies.
// Sustitucion declarada SOLO si Chrome headless no puede correr en el
// sandbox; el comando pendiente en navegador real esta en README.md.
import { readFileSync } from "node:fs";

const COLLECTION_HEADER = "# beg070-casos version=1";

// Parser del formato v1 (espejo de parse_collection_cases en
// src/clipping.rs y del de worker.js; los datos no se duplican).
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
  const packed = ex.clip_analyze(ptr, bytes.length);
  const outPtr = Number(packed & 0xffffffffn);
  const outLen = Number(packed >> 32n);
  return new TextDecoder().decode(new Uint8Array(ex.memory.buffer, outPtr, outLen));
}

const casos = parseCasos(readFileSync(new URL("./casos-v1.txt", import.meta.url), "utf8"));
const bytes = readFileSync(new URL("./clipping.wasm", import.meta.url));
const { instance } = await WebAssembly.instantiate(bytes, {});
const ex = instance.exports;
let pass = true;
let mismatches = 0;
let invalidoOk = false;
console.log(`contract_version=${ex.clip_contract_version()}`);
if (ex.clip_contract_version() !== 1) pass = false;
for (const caso of casos) {
  const got = evaluate(ex, caso.wire);
  if (got !== caso.expected) {
    pass = false;
    mismatches += 1;
    console.log(`case ${caso.name}: MISMATCH expected=${JSON.stringify(caso.expected)} got=${JSON.stringify(got)}`);
  }
  if (caso.name === "invalido_unidad") invalidoOk = got === caso.expected && got.startsWith("X\tinvalid_batch\t");
}
console.log(`matrix_cases=${casos.length} mismatches=${mismatches}`);
const casoA = buscarCaso(casos, "falsa_correlacion_a");
const casoB = buscarCaso(casos, "falsa_correlacion_b");
const a1 = evaluate(ex, casoA.wire), b1 = evaluate(ex, casoB.wire), a2 = evaluate(ex, casoA.wire);
const pairOk = a1 === casoA.expected && b1 === casoB.expected && a2 === casoA.expected && a1 !== b1;
pass = pass && pairOk;
console.log(`false_correlation A-B-A: ${pairOk ? "ok" : "MISMATCH"}`);
pass = pass && invalidoOk;
console.log(`invalid_batch_declared: ${invalidoOk ? "ok" : "MISMATCH"}`);
console.log(`verdict=${pass ? "PASS" : "FAIL"}`);
console.log(`runtime=node`);
process.exit(pass ? 0 : 1);
