// BEG-118 — Huella de la corrida: versión de código + contrato +
// configuración + fixture, como un solo sha256 reproducible.
//
// Entradas (en orden, con su propio sha256 declarado en el informe):
//   - código de las pruebas: cada fichero declarado en el manifiesto
//     y el artefacto compartido produccion-intacta.mjs;
//   - contrato: el manifiesto de puertas, el mapa de impacto y el
//     documento de contratos commiteado (DOC_REL de BEG-111);
//   - configuración: Cargo.toml y Cargo.lock;
//   - fixture: ficheros bajo extension/tests/fixtures-a|b;
//   - binario del anfitrión usado (si existe; si no, entrada ausente
//     declarada con sha256 null, nunca omitida).
//
// Contrato de reutilización (AC3): dos resultados solo son
// intercambiables si sus huellas coinciden por completo. Hoy la
// única reutilización dentro del runner es la caché de
// descubrimiento de la invocación, y queda llaveada por esta huella:
// si la huella entrante difiere de la cacheada, se redescubre y se
// declara reutilizado=false (nunca se reusa en silencio). La
// reutilización de veredictos entre invocaciones NO está
// implementada: la huella se publica en cada informe para que un
// consumidor futuro compare antes de saltarse una ejecución —con
// huella distinta se ejecuta y se declara—. No se simula más.
import { createHash } from "node:crypto";
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { DOC_REL } from "./generar-contratos.mjs";

function sha256De(rutaAbsoluta) {
  const contenido = readFileSync(rutaAbsoluta);
  return {
    sha256: createHash("sha256").update(contenido).digest("hex"),
    bytes: contenido.length,
  };
}

function entradasDeDirectorio(raiz, relBase, entradas) {
  const absBase = join(raiz, relBase);
  if (!existsSync(absBase)) return;
  const pendientes = [absBase];
  while (pendientes.length > 0) {
    const actual = pendientes.pop();
    for (const nombre of readdirSync(actual).sort()) {
      const ruta = join(actual, nombre);
      if (statSync(ruta).isDirectory()) pendientes.push(ruta);
      else entradas.push({ ruta: relative(raiz, ruta), ...sha256De(ruta) });
    }
  }
}

// Entrada: { raiz, manifiesto, bin }. Salida: { algoritmo, huella,
// entradas: [{ ruta, sha256, bytes? }] } con el binario identificado
// por su ruta tal como lo resolvió el runner.
export function huellaCorrida({ raiz, manifiesto, bin }) {
  const entradas = [];
  const declarados = new Set();
  for (const nivel of ["puro", "integracion"]) {
    for (const fichero of Object.keys(manifiesto.niveles[nivel].ficheros)) {
      declarados.add(fichero);
    }
  }
  const rutas = [
    "extension/tests/puertas.json",
    "lab/042-puertas/mapa-impacto.json",
    DOC_REL,
    "Cargo.toml",
    "Cargo.lock",
    "extension/tests/produccion-intacta.mjs",
    ...[...declarados].sort().map((f) => `extension/tests/${f}`),
  ];
  for (const rel of rutas) {
    const abs = join(raiz, rel);
    entradas.push(existsSync(abs)
      ? { ruta: rel, ...sha256De(abs) }
      : { ruta: rel, sha256: null, bytes: null });
  }
  for (const rel of ["extension/tests/fixtures-a", "extension/tests/fixtures-b"]) {
    entradasDeDirectorio(raiz, rel, entradas);
  }
  entradas.push(bin && existsSync(bin)
    ? { ruta: bin, ...sha256De(bin) }
    : { ruta: bin ?? "(sin binario)", sha256: null, bytes: null });
  entradas.sort((a, b) => (a.ruta < b.ruta ? -1 : a.ruta > b.ruta ? 1 : 0));
  const combinada = createHash("sha256");
  for (const e of entradas) {
    combinada.update(`${e.ruta}\0${e.sha256 ?? "-"}\n`);
  }
  return { algoritmo: "sha256", huella: combinada.digest("hex"), entradas };
}

// Igualdad de huella completa: acepta el objeto de huellaCorrida o
// su hex suelto. Huella distinta (o ausente) nunca es «misma».
export function mismaHuella(a, b) {
  const hex = (x) => (typeof x === "string" ? x : x?.huella ?? null);
  const ha = hex(a);
  return ha !== null && ha === hex(b);
}
