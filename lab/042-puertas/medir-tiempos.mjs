// BEG-106 — Preload de medición del coste individual por prueba.
//
// Lo usa run-puertas.mjs al ejecutar un nivel, vía
// `--import <este-fichero>`, solo cuando BEG042_TIEMPOS apunta a un
// JSONL temporal. Envuelve `test`/`it` de `node:test` (el mismo
// punto de interceptación que descubrir-nombres.mjs) y mide la
// duración de cada cuerpo de prueba con `performance.now()`:
// al terminar —aprobando o lanzando— anota
// {fichero, nombre, duracion_ms, fallida} en el JSONL. El error, si
// lo hay, se relanza tal cual: el veredicto TAP no cambia.
//
// El fichero sale de `process.argv[1]` en cada hijo del runner, como
// en el descubrimiento. Los casos `skip`/`todo` nunca ejecutan el
// cuerpo: se dejan pasar sin registro, y el ejecutor lista esas
// pruebas con coste cero declarado (nunca omitidas en silencio).
// Los subtests `t.test(...)` no se miden por separado: su tiempo
// queda dentro del cuerpo padre. La suite actual usa solo `test()`
// plano en el nivel superior.
//
// Si BEG042_TIEMPOS no está fijado, el preload no hace nada.
import { createRequire } from "node:module";
import { appendFileSync } from "node:fs";
import { basename } from "node:path";
import { performance } from "node:perf_hooks";

const destino = process.env.BEG042_TIEMPOS;

if (destino) {
  const real = createRequire(import.meta.url)("node:test");
  if (typeof real.test !== "function") {
    throw new Error("medición BEG-106: node:test no expone test()");
  }
  const original = real.test;
  // En cada hijo de `node --test`, argv[1] es la ruta del fichero de
  // prueba que ese hijo está cargando: de ahí sale la atribución por
  // fichero en el proceso agrupado del nivel.
  const fichero = basename(process.argv[1] ?? "") || null;

  function registrar(nombre, duracionMs, fallida) {
    appendFileSync(destino, `${JSON.stringify({
      fichero,
      nombre: String(nombre),
      duracion_ms: Math.round(duracionMs * 1000) / 1000,
      fallida,
    })}\n`);
  }

  // Envuelve el cuerpo en la posición que ocupe dentro de los
  // argumentos de registro: `test(nombre, fn)` o
  // `test(nombre, opciones, fn)`. Sin cuerpo (todo) no hay nada que
  // medir y el registro pasa intacto.
  function envolver(nombre, resto) {
    const indice = resto.findIndex((a) => typeof a === "function");
    if (indice < 0) return resto;
    const cuerpo = resto[indice];
    const medido = async (...args) => {
      const t0 = performance.now();
      try {
        const resultado = await cuerpo(...args);
        registrar(nombre, performance.now() - t0, false);
        return resultado;
      } catch (e) {
        registrar(nombre, performance.now() - t0, true);
        throw e;
      }
    };
    const nuevos = [...resto];
    nuevos[indice] = medido;
    return nuevos;
  }

  function envoltura(nombre, ...resto) {
    return original(nombre, ...envolver(nombre, resto));
  }
  if (typeof original.only === "function") {
    envoltura.only = (nombre, ...resto) => original.only(nombre, ...envolver(nombre, resto));
  }
  if (typeof original.skip === "function") {
    // El cuerpo nunca corre: pasa sin registro; el ejecutor lista la
    // prueba con coste cero declarado.
    envoltura.skip = (nombre, ...resto) => original.skip(nombre, ...resto);
  }
  if (typeof original.todo === "function") {
    envoltura.todo = (nombre, ...resto) => original.todo(nombre, ...resto);
  }
  if (typeof real.describe === "function") {
    // `describe` no se envuelve: los `test` internos pasan por la
    // envoltura vía el binding importado del módulo.
    envoltura.describe = real.describe;
  }

  real.test = envoltura;
  if (typeof real.it === "function") real.it = envoltura;
}
