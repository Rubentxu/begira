// BEG-042 — Preload de descubrimiento de nombres de prueba.
//
// Lo usa run-puertas.mjs en UN proceso `node --test` para toda la
// suite (BEG-094: antes era un proceso por fichero y nivel), antes de
// ejecutar, para saber qué casos registra realmente cada fichero sin
// ejecutar ningún cuerpo de prueba:
//
//   node --import <este-fichero> --test --test-reporter=tap <ficheros...>
//
// Mecanismo (verificado empíricamente en Node v25.9.0): este preload
// envuelve `test`/`it` del módulo `node:test` antes de que cargue el
// fichero de prueba. Cada llamada anota {fichero, nombre} en el JSONL
// indicado por BEG042_DESCUBRE —el fichero es `process.argv[1]`, que
// en cada hijo del runner es la ruta del fichero de prueba cargado—
// y registra un caso real con { skip: true }, así que el runner
// enumera todos los nombres como omitidos y no ejecuta ningún cuerpo.
// Filtrar con --test-name-pattern o --test-skip-pattern no sirve para
// esto en esta versión de Node: los casos filtrados no aparecen en la
// salida TAP.
//
// Si BEG042_DESCUBRE no está fijado, el preload no hace nada.
//
// Límites: el código de nivel superior del fichero sí se ejecuta al
// cargarlo (imports y registro de casos, como en cualquier corrida).
// El corpus actual usa solo `test()` plano en el nivel superior; si un
// fichero usara `describe`, los nombres internos se descubrirían sin
// el prefijo de la suite y cualquier divergencia haría fallar la
// corrida en voz alta, nunca aprobarla por defecto.
import { createRequire } from "node:module";
import { appendFileSync } from "node:fs";
import { basename } from "node:path";

const destino = process.env.BEG042_DESCUBRE;

if (destino) {
  const real = createRequire(import.meta.url)("node:test");
  if (typeof real.test !== "function") {
    throw new Error("descubrimiento BEG-042: node:test no expone test()");
  }
  const original = real.test;
  // En cada hijo de `node --test`, argv[1] es la ruta del fichero de
  // prueba que ese hijo está cargando: de ahí sale la atribución por
  // fichero en el proceso agrupado de la suite (BEG-094). Sin argv[1]
  // no hay atribución posible y el ejecutor marca la corrida fallida.
  const fichero = basename(process.argv[1] ?? "") || null;

  function registrar(nombre) {
    appendFileSync(destino, `${JSON.stringify({ fichero, nombre: String(nombre) })}\n`);
    return original(String(nombre), { skip: true }, () => {});
  }

  function envoltura(nombre) {
    return registrar(nombre);
  }
  // Variantes: descubrir el nombre igual, sin ejecutar el cuerpo.
  envoltura.skip = (nombre) => registrar(nombre);
  envoltura.only = (nombre) => registrar(nombre);
  envoltura.todo = (nombre) => registrar(nombre);

  function envolturaDescribe(nombre, ...resto) {
    const cuerpo = resto.find((a) => typeof a === "function");
    if (!cuerpo) return;
    // Stub mínimo: los registros internos pasan por la envoltura y los
    // ganchos no se ejecutan. Un cuerpo que exija más contexto falla
    // al cargar y el ejecutor marca la corrida fallida.
    const contexto = {
      test: envoltura,
      it: envoltura,
      describe: envolturaDescribe,
      before: () => {},
      after: () => {},
      beforeEach: () => {},
      afterEach: () => {},
    };
    cuerpo(contexto);
  }
  envoltura.describe = envolturaDescribe;

  real.test = envoltura;
  if (typeof real.it === "function") real.it = envoltura;
  if (typeof real.describe === "function") real.describe = envolturaDescribe;
}
