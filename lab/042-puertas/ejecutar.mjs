// BEG-115 — EJECUCIÓN: cómo correr las pruebas de un nivel.
//
// Contrato (entradas/salidas nombradas):
//   Entrada: un PlanNivel de seleccionar.mjs ({ nivel, ficheros,
//   planificadas, subset }) y el contexto { manifiesto, bin, raiz }.
//   Salida: un CrudoEjecucion que la EVALUACIÓN convierte en veredicto:
//     { tipo: "crudo", salida, status, error, registrosCoste,
//       duracion_ms, infoContratos, infoDescubrimiento }
//   o, si una precondición impide lanzar el proceso:
//     { tipo: "precondicion-fallida", rama: "contratos"|"descubrimiento",
//       fallo, duracion_ms, contratos?/descubrimiento?, ficherosComprobados? }
//   La ejecución no decide ok/fallida: entrega la salida TAP tal cual,
//   el estado del proceso y los registros crudos de coste; qué
//   significa eso es decisión de evaluar.mjs.
//
// Precondiciones (antes de lanzar ningún caso, como siempre):
//   - deriva de contratos (BEG-111) en el nivel puro, consumiendo
//     generar-contratos.mjs sin modificarlo;
//   - descubrimiento de nombres contra el manifiesto (preload
//     descubrir-nombres.mjs), cacheado una vez por invocación.
// El proceso del nivel carga el preload medir-tiempos.mjs (BEG-106),
// que anota {fichero, nombre, duracion_ms, fallida} por cuerpo en un
// JSONL temporal; aquí solo se leen y se entregan crudos.
import { spawnSync } from "node:child_process";
import {
  accessSync, constants, existsSync, mkdtempSync, readFileSync,
  readdirSync, rmSync, writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { DOC_REL, diferencias, generarContratos } from "./generar-contratos.mjs";
import {
  excedentes, listaCorta, nombresDeclaradosPorFichero,
} from "./seleccionar.mjs";

const LAB = dirname(fileURLToPath(import.meta.url));
const PRELOAD_DESCUBRIR = join(LAB, "descubrir-nombres.mjs");
const PRELOAD_MIDE = join(LAB, "medir-tiempos.mjs");

export function escaparRegex(s) {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

// ── Resolución del binario del anfitrión (una vez por invocación) ──
// Entrada: { sinHost, raiz }. Salida: { bin, origen, dirTemporal,
// disponible, motivo, duracion_ms } (comprobarBinarioUnaVez).
export function resolverBinUnaVez({ sinHost = false, raiz }) {
  if (sinHost) {
    const dir = mkdtempSync(join(tmpdir(), "beg042-sin-host-"));
    return { bin: join(dir, "begira"), origen: "--sin-host (directorio temporal vacío; no se compila nada)", dirTemporal: dir };
  }
  if (process.env.BEGIRA_BIN) {
    return { bin: process.env.BEGIRA_BIN, origen: "variable BEGIRA_BIN", dirTemporal: null };
  }
  const local = join(raiz, "target", "debug", "begira");
  if (existsSync(local)) return { bin: local, origen: "target/debug/begira del repo", dirTemporal: null };
  try {
    const out = spawnSync("cargo", ["metadata", "--format-version", "1", "--no-deps"], {
      cwd: raiz, encoding: "utf8", timeout: 60000,
    });
    if (out.status === 0) {
      const cand = join(JSON.parse(out.stdout).target_directory, "debug", "begira");
      if (existsSync(cand)) return { bin: cand, origen: "target-dir de cargo metadata (resuelto una vez)", dirTemporal: null };
      return { bin: cand, origen: "target-dir de cargo metadata (resuelto una vez)", dirTemporal: null };
    }
  } catch { /* cae a la ruta local */ }
  return { bin: local, origen: "target/debug/begira del repo (ausente)", dirTemporal: null };
}

export function comprobarBinarioUnaVez(ops) {
  const t0 = Date.now();
  const r = resolverBinUnaVez(ops);
  let disponible = false;
  let motivo = null;
  if (!existsSync(r.bin)) {
    motivo = `binario no encontrado: ${r.bin}`;
  } else {
    try {
      accessSync(r.bin, constants.X_OK);
      disponible = true;
    } catch {
      motivo = `binario no ejecutable: ${r.bin}`;
    }
  }
  return { ...r, disponible, motivo, duracion_ms: Date.now() - t0 };
}

// Descubre los nombres que registra cada fichero de la suite, sin
// ejecutar cuerpos: UN proceso node --test con todos los ficheros y
// el preload de descubrimiento, que anota {fichero, nombre} en un
// JSONL temporal (BEG-094: antes, un proceso por fichero y nivel).
// Cualquier error de carga o del mecanismo se devuelve como error:
// nunca como lista vacía aprobada.
function descubrirSuiteUnaVez(declarados, bin, raiz) {
  const ficheros = [...declarados.keys()];
  const dirTemporal = mkdtempSync(join(tmpdir(), "beg042-desc-"));
  const t0 = Date.now();
  try {
    const captura = join(dirTemporal, "descubiertos.jsonl");
    writeFileSync(captura, "");
    const r = spawnSync(process.execPath, [
      "--import", PRELOAD_DESCUBRIR,
      "--test", "--test-reporter=tap",
      ...ficheros.map((f) => join("extension", "tests", f)),
    ], {
      cwd: raiz, encoding: "utf8", timeout: 60000, maxBuffer: 64 * 1024 * 1024,
      env: { ...process.env, BEGIRA_BIN: bin, BEG042_DESCUBRE: captura },
    });
    if (r.error) {
      return { error: `no se pudo lanzar el proceso de descubrimiento: ${r.error.message}`, duracion_ms: Date.now() - t0 };
    }
    if (r.status !== 0) {
      return {
        error: `el proceso de descubrimiento terminó con código ${r.status} (¿error de carga de algún fichero o del preload?)`,
        duracion_ms: Date.now() - t0,
      };
    }
    try {
      const porFichero = new Map(ficheros.map((f) => [f, []]));
      for (const linea of readFileSync(captura, "utf8").split("\n")) {
        if (linea.length === 0) continue;
        const fila = JSON.parse(linea);
        if (!fila || typeof fila.nombre !== "string" || typeof fila.fichero !== "string") {
          return {
            error: `captura de descubrimiento sin atribución por fichero: ${linea.slice(0, 120)}`,
            duracion_ms: Date.now() - t0,
          };
        }
        if (!porFichero.has(fila.fichero)) porFichero.set(fila.fichero, []);
        porFichero.get(fila.fichero).push(fila.nombre);
      }
      return { porFichero, duracion_ms: Date.now() - t0 };
    } catch (e) {
      return { error: `no se pudieron leer los nombres descubiertos: ${e.message}`, duracion_ms: Date.now() - t0 };
    }
  } finally {
    try { rmSync(dirTemporal, { recursive: true, force: true }); } catch { /* ya borrado */ }
  }
}

// Caché del descubrimiento en la propia invocación (BEG-094): la suite
// se descubre una sola vez y el resultado —también el de error— se
// reutiliza en el otro nivel y entre corridas de --veces.
let descubrimientoCache = null;

// BEG-118/AC3: la caché solo se reusa con la MISMA huella de corrida
// que la que la llenó. Huella distinta (o una) -> redescubrimiento
// declarado con reutilizado=false; nunca reutilización en silencio.
function descubrimientoDeLaSuite(manifiesto, bin, raiz, huella = null) {
  const clave = huella ?? null;
  if (!descubrimientoCache || descubrimientoCache.huella !== clave) {
    const declarados = nombresDeclaradosPorFichero(manifiesto);
    descubrimientoCache = { ...descubrirSuiteUnaVez(declarados, bin, raiz), reutilizado: false, huella: clave };
  } else {
    descubrimientoCache = { ...descubrimientoCache, reutilizado: true };
  }
  return descubrimientoCache;
}

// Devuelve el objeto de fallo si lo descubierto diverge del manifiesto
// en algún fichero de la suite; null si todo cuadra. El fallo se
// construye antes de ejecutar el nivel, así que una adición no
// declarada nunca se ejecuta ni se aprueba en silencio: el proceso
// de descubrimiento solo carga los ficheros y registra los nombres.
function verificarDescubrimiento({ nivel, manifiesto, bin, raiz, huella = null }) {
  const declarados = nombresDeclaradosPorFichero(manifiesto);
  const dirPruebas = join(raiz, "extension", "tests");
  const enDisco = readdirSync(dirPruebas)
    .filter((f) => f.endsWith(".test.mjs")).sort();
  const noDeclarados = excedentes(enDisco, [...declarados.keys()]);
  const ausentesEnDisco = excedentes([...declarados.keys()], enDisco);
  if (noDeclarados.length > 0 || ausentesEnDisco.length > 0) {
    return {
      nivel, fichero: noDeclarados[0] ?? ausentesEnDisco[0], prueba: null,
      tipo: "divergencia-manifiesto",
      anadidos: noDeclarados, ausentes: ausentesEnDisco,
      detalle: "divergencia de ficheros con el manifiesto: "
        + `ficheros *.test.mjs en disco no declarados=${listaCorta(noDeclarados)}; `
        + `ficheros declarados ausentes en disco=${listaCorta(ausentesEnDisco)}. `
        + "Si el cambio es intencionado, actualiza extension/tests/puertas.json deliberadamente.",
    };
  }
  const { porFichero, error } = descubrimientoDeLaSuite(manifiesto, bin, raiz, huella);
  if (error) {
    return {
      nivel, fichero: null, prueba: null,
      tipo: "descubrimiento-fallido",
      detalle: `descubrimiento fallido: ${error} `
        + "La corrida no puede verificar el manifiesto y se marca fallida; nunca se aprueba por defecto.",
    };
  }
  for (const fichero of declarados.keys()) {
    const nombres = porFichero.get(fichero) ?? [];
    const esperados = declarados.get(fichero) ?? [];
    const anadidos = excedentes(nombres, esperados);
    const ausentes = excedentes(esperados, nombres);
    if (anadidos.length > 0 || ausentes.length > 0) {
      return {
        nivel, fichero, prueba: null,
        tipo: "divergencia-manifiesto",
        anadidos, ausentes,
        detalle: `divergencia con el manifiesto en ${fichero}: `
          + `nombres descubiertos no declarados=${listaCorta(anadidos)}; `
          + `nombres declarados no descubiertos=${listaCorta(ausentes)}. `
          + "Si el cambio es intencionado, actualiza extension/tests/puertas.json y los conteos esperadas deliberadamente; "
          + "mientras tanto la corrida no ejecuta el nivel.",
      };
    }
  }
  // Fichero atribuido en la captura pero no declarado: divergencia.
  const noAtribuidos = [...porFichero.keys()].filter((f) => !declarados.has(f));
  if (noAtribuidos.length > 0) {
    return {
      nivel, fichero: noAtribuidos[0], prueba: null,
      tipo: "divergencia-manifiesto",
      anadidos: noAtribuidos,
      ausentes: [],
      detalle: `divergencia con el manifiesto: nombres atribuidos a ficheros no declarados=${listaCorta(noAtribuidos)}.`,
    };
  }
  return null;
}

// Comprobación de deriva de contratos (BEG-111), solo en el nivel
// puro. Devuelve el objeto de fallo si lo regenerado difiere de lo
// commiteado; null si cuadra. Nunca aprueba por defecto: un error al
// generar o un documento ausente es fallo, no silencio. Consume
// generar-contratos.mjs (no lo modifica).
let contratosCache = null;
let contratosCacheRaiz = null;

// BEG-118: devuelve { fallo, duracion_ms, reutilizado } para que la
// preparación del nivel se mida por fases (la reutilización en la
// invocación se declara con reutilizado=true y duracion_ms=0).
function verificarContratos(raiz) {
  if (contratosCacheRaiz === raiz) {
    return { fallo: contratosCache, duracion_ms: 0, reutilizado: true };
  }
  const t0 = Date.now();
  const fin = (fallo) => {
    contratosCache = fallo;
    contratosCacheRaiz = raiz;
    return { fallo, duracion_ms: Date.now() - t0, reutilizado: false };
  };
  try {
    const { texto } = generarContratos(raiz);
    const rutaDoc = join(raiz, DOC_REL);
    if (!existsSync(rutaDoc)) {
      return fin({
        nivel: "puro", fichero: DOC_REL, prueba: null,
        tipo: "deriva-contratos",
        detalle: `falta el documento commiteado ${DOC_REL}; `
          + "regenera con «node lab/042-puertas/generar-contratos.mjs» y commitea el resultado.",
      });
    }
    const commiteado = readFileSync(rutaDoc, "utf8");
    return fin(commiteado === texto
      ? null
      : {
          nivel: "puro", fichero: DOC_REL, prueba: null,
          tipo: "deriva-contratos",
          detalle: `deriva de contratos: ${DOC_REL} difiere de lo regenerado desde las fuentes. `
            + `Primeras divergencias: ${diferencias(texto, commiteado).slice(0, 6).join(" | ")}. `
            + "Si el cambio de contrato es intencionado, regenera con "
            + "«node lab/042-puertas/generar-contratos.mjs» y commitea el documento; "
            + "mientras tanto la corrida no ejecuta el nivel puro.",
        });
  } catch (e) {
    return fin({
      nivel: "puro", fichero: DOC_REL, prueba: null,
      tipo: "deriva-contratos",
      detalle: `no se pudieron regenerar los contratos: ${e.message} `
        + "La corrida no puede verificar la deriva y se marca fallida; nunca se aprueba por defecto.",
    });
  }
}

function infoDescubrimientoOk(declarados) {
  return {
    verificado: true,
    ficheros_comprobados: [...declarados.keys()],
    casos_por_fichero: Object.fromEntries(
      [...declarados].map(([f, nombres]) => [f, nombres.length]),
    ),
    duracion_ms: descubrimientoCache?.duracion_ms ?? null,
    reutilizado: descubrimientoCache?.reutilizado ?? false,
    huella: descubrimientoCache?.huella ?? null,
  };
}

// Ejecuta un nivel según su PlanNivel y devuelve el CrudoEjecucion.
// UN proceso `node --test` por nivel con todos sus ficheros
// (BEG-094). Antes de lanzar el proceso se cumplen las
// precondiciones (contratos en puro, descubrimiento en todos): si
// alguna falla, se devuelve «precondicion-fallida» sin ejecutar
// ningún caso. Un subconjunto vacío (planificadas 0) no lanza
// proceso: devuelve el crudo vacío, que la evaluación resuelve ok.
export function ejecutarNivelCrudo(plan, { manifiesto, bin, raiz, huella = null }) {
  const t0 = Date.now();
  const { nivel, ficheros, planificadas: planificadasNivel, subset } = plan;
  const declarados = nombresDeclaradosPorFichero(manifiesto);
  // BEG-111: la deriva de contratos se comprueba en el nivel puro,
  // antes que nada; si difiere, no se ejecuta ningún caso del nivel.
  // BEG-118: fases medidas del nivel (preparación antes del proceso;
  // proceso = muro del proceso `node --test`). Lo reutilizado en la
  // invocación se declara con su marca y 0 ms aplicados a este nivel.
  const fases = {
    contratos_ms: 0, contratos_reutilizado: false,
    descubrimiento_ms: 0, descubrimiento_reutilizado: false,
    descubrimiento_crudo_ms: null, proceso_ms: 0,
  };
  let infoContratos = null;
  if (nivel === "puro") {
    const chkContratos = verificarContratos(raiz);
    fases.contratos_ms = chkContratos.duracion_ms;
    fases.contratos_reutilizado = chkContratos.reutilizado;
    if (chkContratos.fallo) {
      return {
        tipo: "precondicion-fallida", rama: "contratos",
        fallo: chkContratos.fallo,
        duracion_ms: Date.now() - t0, fases,
        contratos: { verificado: false, documento: DOC_REL },
        ficherosComprobados: [...declarados.keys()],
      };
    }
    infoContratos = { verificado: true, documento: DOC_REL };
  }
  let falloDescubrimiento = null;
  try {
    falloDescubrimiento = verificarDescubrimiento({ nivel, manifiesto, bin, raiz, huella });
  } catch (e) {
    falloDescubrimiento = {
      nivel, fichero: null, prueba: null,
      tipo: "descubrimiento-fallido",
      detalle: `descubrimiento fallido: ${e.message} `
        + "La corrida no puede verificar el manifiesto y se marca fallida; nunca se aprueba por defecto.",
    };
  }
  // Fase de descubrimiento aplicada a este nivel: si la caché de la
  // invocación ya lo había hecho, el coste aplicado es 0 y el crudo
  // (primera medición) queda declarado aparte.
  fases.descubrimiento_crudo_ms = descubrimientoCache?.duracion_ms ?? null;
  fases.descubrimiento_reutilizado = descubrimientoCache?.reutilizado ?? false;
  fases.descubrimiento_ms = fases.descubrimiento_reutilizado ? 0 : (fases.descubrimiento_crudo_ms ?? 0);
  if (falloDescubrimiento) {
    return {
      tipo: "precondicion-fallida", rama: "descubrimiento",
      fallo: falloDescubrimiento,
      duracion_ms: Date.now() - t0, fases,
      descubrimiento: {
        verificado: false,
        ficheros_comprobados: [...declarados.keys()],
        duracion_ms: descubrimientoCache?.duracion_ms ?? null,
        reutilizado: descubrimientoCache?.reutilizado ?? false,
        huella: descubrimientoCache?.huella ?? null,
      },
    };
  }

  // BEG-110: subconjunto vacío (p. ej. un módulo solo puro): el
  // descubrimiento ya verificó la suite entera; no hay cuerpos que
  // ejecutar en este nivel y no se lanza ningún proceso.
  if (subset && planificadasNivel === 0) {
    return {
      tipo: "crudo", salida: "", status: 0, error: null,
      registrosCoste: [], duracion_ms: Date.now() - t0, fases,
      infoContratos, infoDescubrimiento: infoDescubrimientoOk(declarados),
    };
  }

  const nombresNivel = ficheros.flatMap(([, nombres]) => nombres);
  const patron = `^(?:${nombresNivel.map(escaparRegex).join("|")})$`;
  // BEG-106: captura de tiempos del preload de medición. Un JSONL
  // temporal por nivel; se lee al terminar el proceso y se borra.
  const dirCostes = mkdtempSync(join(tmpdir(), "beg042-costes-"));
  const capturaCostes = join(dirCostes, "tiempos.jsonl");
  writeFileSync(capturaCostes, "");
  const tProceso = Date.now();
  const r = spawnSync(process.execPath, [
    "--import", PRELOAD_MIDE,
    "--test", "--test-reporter=tap", `--test-name-pattern=${patron}`,
    // BEG-110: en modo impacto solo se lanzan los ficheros con casos
    // seleccionados; lanzar uno sin coincidencias hace que Node emita
    // una pseudo-prueba «ok» por el fichero y descuadre el conteo.
    ...(subset ? ficheros.filter(([, nombres]) => nombres.length > 0) : ficheros)
      .map(([fichero]) => join("extension", "tests", fichero)),
  ], {
    cwd: raiz, encoding: "utf8", timeout: 180000, maxBuffer: 64 * 1024 * 1024,
    // BEGIRA_BIN siempre fijado (también si apunta a un ausente): los
    // casos puros no lo usan y así ningún fichero invoca «cargo metadata».
    env: { ...process.env, BEGIRA_BIN: bin, BEG042_TIEMPOS: capturaCostes },
  });
  let registrosCoste = [];
  try {
    for (const linea of readFileSync(capturaCostes, "utf8").split("\n")) {
      if (linea.length === 0) continue;
      try {
        const fila = JSON.parse(linea);
        if (fila && typeof fila.nombre === "string" && typeof fila.duracion_ms === "number") {
          registrosCoste.push(fila);
        }
      } catch { /* línea ilegible: ese coste queda sin registro y el informe lo declara */ }
    }
  } catch { /* sin captura legible: ídem, coste cero declarado aguas arriba */ }
  try { rmSync(dirCostes, { recursive: true, force: true }); } catch { /* ya borrado */ }
  fases.proceso_ms = Date.now() - tProceso;
  const salida = `${r.stdout ?? ""}\n${r.stderr ?? ""}`;
  return {
    tipo: "crudo", salida,
    status: r.status ?? null, error: r.error ?? null,
    registrosCoste, duracion_ms: Date.now() - t0, fases,
    infoContratos, infoDescubrimiento: infoDescubrimientoOk(declarados),
  };
}
