// BEG-042 — Puertas de prueba rápidas y detección de host ausente.
//
// Uso (desde la raíz del repo):
//   node lab/042-puertas/run-puertas.mjs                    puro + integración
//   node lab/042-puertas/run-puertas.mjs --nivel puro       solo puro (sin binario)
//   node lab/042-puertas/run-puertas.mjs --nivel integracion
//   node lab/042-puertas/run-puertas.mjs --sin-host         binario ausente a propósito
//   node lab/042-puertas/run-puertas.mjs --veces 5          cinco corridas del mismo cambio
//   node lab/042-puertas/run-puertas.mjs --sin-registro     no escribe en corridas.jsonl ni ultima
//
// Qué hace:
// - Antes de ejecutar nada, DESCUBRE UNA SOLA VEZ por invocación los
//   nombres reales de los casos que registra cada fichero de la suite
//   y los compara, por fichero y por nombre, con el manifiesto
//   extension/tests/puertas.json (53 puros + 19 de integración = 72):
//   el conjunto descubierto de un fichero debe ser exactamente la
//   unión puro+integración declarada para ese fichero, y el disco no
//   debe tener ficheros *.test.mjs fuera del manifiesto. Cualquier
//   diferencia —caso añadido, renombrado o borrado, fichero nuevo o
//   ausente— marca el nivel fallida con exit 1 nombrando la
//   divergencia, antes de ejecutar un solo caso. El resultado se
//   cachea en la propia invocación y se reutiliza en el otro nivel y
//   en las corridas de --veces (BEG-094: antes era un proceso de
//   descubrimiento por fichero y nivel, sin caché).
//   El descubrimiento es UN proceso `node --test` con todos los
//   ficheros y el preload descubrir-nombres.mjs bajo --import: envuelve
//   test/it, anota {fichero, nombre} de cada registro (el fichero sale
//   de argv[1] de cada hijo del runner) y los registra como omitidos,
//   sin ejecutar cuerpos. Verificado en Node v25.9.0: filtrar por
//   --test-name-pattern/--test-skip-pattern no enumera los omitidos
//   en la salida TAP de esta versión. Tras ejecutar, los nombres
//   ejecutados se cotejan como multiconjunto contra los declarados
//   del nivel, como segunda guarda.
// - En el nivel puro comprueba, antes de ejecutar ningún caso, la
//   deriva de contratos (BEG-111): regenera docs/contratos.md desde
//   las fuentes (generar-contratos.mjs) y lo compara con el texto
//   commiteado. Si difiere —p. ej. un mensaje nuevo en el contrato
//   sin regenerar— el nivel puro queda fallida con 0 ejecutadas,
//   nombrando la primera divergencia, igual que con el manifiesto.
// - Comprueba el binario UNA vez por corrida (BEGIRA_BIN, si no
//   target/debug/begira local, si no el target-dir de «cargo metadata»
//   resuelto una sola vez). Si falta o no es ejecutable, el nivel de
//   integración termina como «bloqueada» en milisegundos (16 bloqueadas,
//   0 ejecutadas, sin pasarlas por fallidas ni por aprobadas) y no se
//   lanza ningún test del nivel. Con --sin-host ese binario ausente es
//   una ruta inexistente en un directorio temporal vacío: no se compila nada.
// - Ejecuta por nivel en UN proceso `node --test` por nivel (todos los
//   ficheros del nivel, patrón con los nombres del nivel) y se DETIENE
//   ante el primer nivel con fallo real: si el nivel puro falla, la
//   integración ni siquiera arranca («no-ejecutada»). Límite de la
//   agrupación (BEG-094): dentro del nivel fallido, el runner ejecuta
//   también los demás ficheros del nivel en paralelo antes de que el
//   ejecutor nombre el primer fallo; la parada es entre niveles y
//   entre corridas, ya no entre ficheros. Un fallo real nunca se
//   disfraza de bloqueada.
// - Registra por nivel: planificadas, ejecutadas, aprobadas, fallidas,
//   bloqueadas y duración. Cada corrida se añade a corridas.jsonl y
//   sustituye ultima-corrida.json (salvo --sin-registro o --informe).
//
// Códigos de salida: 0 = todo lo ejecutado aprueba; 1 = fallo real o
// error de manifiesto/conteo; 2 = integración bloqueada por host ausente.
//
// Los tiempos son de ESTE equipo en el momento de la corrida; son
// evidencia de orden de magnitud, no umbrales de otra máquina.
import { spawnSync } from "node:child_process";
import {
  accessSync, appendFileSync, constants, existsSync, mkdtempSync,
  readFileSync, readdirSync, rmSync, writeFileSync,
} from "node:fs";
import { hostname, cpus } from "node:os";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { DOC_REL, diferencias, generarContratos } from "./generar-contratos.mjs";

const LAB = dirname(fileURLToPath(import.meta.url));
const ROOT = join(LAB, "..", "..");
const MANIFEST = join(ROOT, "extension", "tests", "puertas.json");

function flag(valor, defecto) {
  const i = process.argv.indexOf(valor);
  return i >= 0 && process.argv[i + 1] ? process.argv[i + 1] : defecto;
}
const tiene = (v) => process.argv.includes(v);
const NIVEL = flag("--nivel", "todo");
const VECES = Math.max(1, Number.parseInt(flag("--veces", "1"), 10) || 1);
const SIN_HOST = tiene("--sin-host");
const SIN_REGISTRO = tiene("--sin-registro");
const INFORME = flag("--informe", null);

let equipoCache = null;

function equipo() {
  if (equipoCache) return equipoCache;
  let cpu = "desconocida";
  try {
    const m = readFileSync("/proc/cpuinfo", "utf8").match(/model name\s+:\s*(.+)/);
    if (m) cpu = m[1].trim();
  } catch { /* otra plataforma */ }
  let cargo = "desconocido";
  try {
    cargo = spawnSync("cargo", ["--version"], { encoding: "utf8" }).stdout.trim();
  } catch { /* sin cargo */ }
  equipoCache = {
    anfitrion: hostname(),
    cpu,
    nucleos: cpus().length,
    node: process.version,
    cargo,
    declaracion: "Mediciones de este equipo en esta corrida; no son tiempos de referencia de otra máquina.",
  };
  return equipoCache;
}

function resolverBinUnaVez() {
  if (SIN_HOST) {
    const dir = mkdtempSync(join(tmpdir(), "beg042-sin-host-"));
    return { bin: join(dir, "begira"), origen: "--sin-host (directorio temporal vacío; no se compila nada)", dirTemporal: dir };
  }
  if (process.env.BEGIRA_BIN) {
    return { bin: process.env.BEGIRA_BIN, origen: "variable BEGIRA_BIN", dirTemporal: null };
  }
  const local = join(ROOT, "target", "debug", "begira");
  if (existsSync(local)) return { bin: local, origen: "target/debug/begira del repo", dirTemporal: null };
  try {
    const out = spawnSync("cargo", ["metadata", "--format-version", "1", "--no-deps"], {
      cwd: ROOT, encoding: "utf8", timeout: 60000,
    });
    if (out.status === 0) {
      const cand = join(JSON.parse(out.stdout).target_directory, "debug", "begira");
      if (existsSync(cand)) return { bin: cand, origen: "target-dir de cargo metadata (resuelto una vez)", dirTemporal: null };
      return { bin: cand, origen: "target-dir de cargo metadata (resuelto una vez)", dirTemporal: null };
    }
  } catch { /* cae a la ruta local */ }
  return { bin: local, origen: "target/debug/begira del repo (ausente)", dirTemporal: null };
}

function comprobarBinarioUnaVez() {
  const t0 = Date.now();
  const r = resolverBinUnaVez();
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

function escaparRegex(s) {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

const PRELOAD_DESCUBRIR = join(LAB, "descubrir-nombres.mjs");
const DIR_PRUEBAS = join(ROOT, "extension", "tests");

// Unión puro+integración declarada por fichero, en orden de manifiesto.
function nombresDeclaradosPorFichero(manifiesto) {
  const union = new Map();
  for (const nivel of ["puro", "integracion"]) {
    for (const [fichero, nombres] of Object.entries(manifiesto.niveles[nivel].ficheros)) {
      union.set(fichero, [...(union.get(fichero) ?? []), ...nombres]);
    }
  }
  return union;
}

// Elementos de `valores` que exceden las apariciones en `referencia`
// (diferencia como multiconjunto; los nombres repetidos cuentan).
function excedentes(valores, referencia) {
  const restantes = new Map();
  for (const v of referencia) restantes.set(v, (restantes.get(v) ?? 0) + 1);
  const extra = [];
  for (const v of valores) {
    const n = restantes.get(v) ?? 0;
    if (n > 0) restantes.set(v, n - 1);
    else extra.push(v);
  }
  return extra;
}

function listaCorta(valores) {
  const visibles = valores.slice(0, 10).map((v) => JSON.stringify(v));
  const resto = valores.length > 10 ? `, …y ${valores.length - 10} más` : "";
  return `[${visibles.join(", ")}${resto}]`;
}

// Descubre los nombres que registra cada fichero de la suite, sin
// ejecutar cuerpos: UN proceso node --test con todos los ficheros y
// el preload de descubrimiento, que anota {fichero, nombre} en un
// JSONL temporal (BEG-094: antes, un proceso por fichero y nivel).
// Cualquier error de carga o del mecanismo se devuelve como error:
// nunca como lista vacía aprobada.
function descubrirSuiteUnaVez(declarados, bin) {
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
      cwd: ROOT, encoding: "utf8", timeout: 60000, maxBuffer: 64 * 1024 * 1024,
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

function descubrimientoDeLaSuite(manifiesto, bin) {
  if (!descubrimientoCache) {
    const declarados = nombresDeclaradosPorFichero(manifiesto);
    descubrimientoCache = { ...descubrirSuiteUnaVez(declarados, bin), reutilizado: false };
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
function verificarDescubrimiento(nivel, manifiesto, bin) {
  const declarados = nombresDeclaradosPorFichero(manifiesto);
  const enDisco = readdirSync(DIR_PRUEBAS)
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
  const { porFichero, error } = descubrimientoDeLaSuite(manifiesto, bin);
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
// puro. Devuelve
// el objeto de fallo si lo regenerado difiere de lo commiteado;
// null si cuadra. Nunca aprueba por defecto: un error al generar o
// un documento ausente es fallo, no silencio.
let contratosCache = null;

function verificarContratos() {
  if (contratosCache) return contratosCache;
  try {
    const { texto } = generarContratos(ROOT);
    const rutaDoc = join(ROOT, DOC_REL);
    if (!existsSync(rutaDoc)) {
      contratosCache = {
        nivel: "puro", fichero: DOC_REL, prueba: null,
        tipo: "deriva-contratos",
        detalle: `falta el documento commiteado ${DOC_REL}; `
          + "regenera con «node lab/042-puertas/generar-contratos.mjs» y commitea el resultado.",
      };
      return contratosCache;
    }
    const commiteado = readFileSync(rutaDoc, "utf8");
    contratosCache = commiteado === texto
      ? null
      : {
          nivel: "puro", fichero: DOC_REL, prueba: null,
          tipo: "deriva-contratos",
          detalle: `deriva de contratos: ${DOC_REL} difiere de lo regenerado desde las fuentes. `
            + `Primeras divergencias: ${diferencias(texto, commiteado).slice(0, 6).join(" | ")}. `
            + "Si el cambio de contrato es intencionado, regenera con "
            + "«node lab/042-puertas/generar-contratos.mjs» y commitea el documento; "
            + "mientras tanto la corrida no ejecuta el nivel puro.",
        };
    return contratosCache;
  } catch (e) {
    contratosCache = {
      nivel: "puro", fichero: DOC_REL, prueba: null,
      tipo: "deriva-contratos",
      detalle: `no se pudieron regenerar los contratos: ${e.message} `
        + "La corrida no puede verificar la deriva y se marca fallida; nunca se aprueba por defecto.",
    };
    return contratosCache;
  }
}

function cargarManifiesto() {
  const m = JSON.parse(readFileSync(MANIFEST, "utf8"));
  const vistos = new Map();
  const nombresEntreNiveles = new Map();
  for (const nivel of ["puro", "integracion"]) {
    let suma = 0;
    for (const [fichero, nombres] of Object.entries(m.niveles[nivel].ficheros)) {
      suma += nombres.length;
      for (const n of nombres) {
        // La unicidad es por (fichero, nombre): hay nombres repetidos
        // entre ficheros (p. ej. «producción intacta: manifiesto...»).
        const clave = `${fichero}::${n}`;
        if (vistos.has(clave)) throw new Error(`caso duplicado: ${clave} (${vistos.get(clave)} y ${nivel})`);
        vistos.set(clave, nivel);
        // La selección agrupada por nivel (BEG-094) filtra por nombre
        // en todos los ficheros del nivel a la vez: un mismo nombre en
        // los dos niveles haría ambiguo qué casos corren en cada uno.
        // Se prohíbe en voz alta; repetir nombre entre ficheros del
        // MISMO nivel sí se admite (ya ocurre hoy).
        const previo = nombresEntreNiveles.get(n);
        if (previo && previo !== nivel) {
          throw new Error(`manifiesto: el nombre «${n}» aparece en ${previo} y en ${nivel}; la selección por nivel no puede distinguirlo`);
        }
        nombresEntreNiveles.set(n, nivel);
      }
    }
    if (suma !== m.niveles[nivel].esperadas) {
      throw new Error(`manifiesto: nivel ${nivel} declara ${m.niveles[nivel].esperadas} pero lista ${suma}`);
    }
  }
  const totalEsperado = m.niveles.puro.esperadas + m.niveles.integracion.esperadas;
  if (vistos.size !== totalEsperado) throw new Error(`manifiesto: la unión debe ser ${totalEsperado} casos y es ${vistos.size}`);
  return m;
}

function parsearTap(salida) {
  const resumen = {};
  for (const linea of salida.split("\n")) {
    const m = linea.match(/^#\s+(tests|pass|fail|skipped|cancelled)\s+(\d+)\s*$/);
    if (m) resumen[m[1]] = Number.parseInt(m[2], 10);
  }
  const fallidas = [];
  const resultados = [];
  for (const linea of salida.split("\n")) {
    const ok = linea.match(/^(not )?ok\s+\d+\s+-\s+(.*)$/);
    if (ok) {
      // El TAP escapa la almohadilla del nombre como \#: se desescapa
      // para cotejar contra los nombres declarados del manifiesto.
      const nombre = ok[2].trim().replace(/\\#/g, "#");
      resultados.push({ nombre, ok: !ok[1] });
      if (ok[1]) fallidas.push(nombre);
    }
  }
  return {
    aprobadas: resumen.pass ?? 0,
    fallidasN: resumen.fail ?? 0,
    resumen,
    fallidas,
    resultados,
  };
}

// Ejecuta un nivel en UN proceso `node --test` con todos sus ficheros
// (BEG-094: antes, un proceso por fichero en serie). La parada ante un
// fallo real es entre niveles: el runner termina el nivel y el
// ejecutor nombra el primer fallo útil. Antes de ejecutar nada, el
// descubrimiento de nombres debe cuadrar con el manifiesto en todos
// los ficheros de la suite (ver verificarDescubrimiento): si diverge,
// el nivel queda fallida con 0 ejecutadas y no se lanza ningún caso.
function ejecutarNivel(nivel, manifiesto, bin) {
  const t0 = Date.now();
  const ficheros = Object.entries(manifiesto.niveles[nivel].ficheros);
  const declarados = nombresDeclaradosPorFichero(manifiesto);
  // BEG-111: la deriva de contratos se comprueba en el nivel puro,
  // antes que nada; si difiere, no se ejecuta ningún caso del nivel.
  let infoContratos = null;
  if (nivel === "puro") {
    const falloContratos = verificarContratos();
    if (falloContratos) {
      return {
        estado: "fallida",
        pruebas_planificadas: manifiesto.niveles[nivel].esperadas,
        pruebas_ejecutadas: 0,
        aprobadas: 0, fallidas: 0, bloqueadas: 0,
        duracion_ms: Date.now() - t0,
        ficheros: [],
        contratos: { verificado: false, documento: DOC_REL },
        descubrimiento: {
          verificado: false,
          ficheros_comprobados: [...declarados.keys()],
          duracion_ms: null,
          reutilizado: false,
        },
        fallo: falloContratos,
      };
    }
    infoContratos = { verificado: true, documento: DOC_REL };
  }
  let falloDescubrimiento = null;
  try {
    falloDescubrimiento = verificarDescubrimiento(nivel, manifiesto, bin);
  } catch (e) {
    falloDescubrimiento = {
      nivel, fichero: null, prueba: null,
      tipo: "descubrimiento-fallido",
      detalle: `descubrimiento fallido: ${e.message} `
        + "La corrida no puede verificar el manifiesto y se marca fallida; nunca se aprueba por defecto.",
    };
  }
  if (falloDescubrimiento) {
    return {
      estado: "fallida",
      pruebas_planificadas: manifiesto.niveles[nivel].esperadas,
      pruebas_ejecutadas: 0,
      aprobadas: 0, fallidas: 0, bloqueadas: 0,
      duracion_ms: Date.now() - t0,
      ficheros: [],
      descubrimiento: {
        verificado: false,
        ficheros_comprobados: [...declarados.keys()],
        duracion_ms: descubrimientoCache?.duracion_ms ?? null,
        reutilizado: descubrimientoCache?.reutilizado ?? false,
      },
      fallo: falloDescubrimiento,
    };
  }

  const nombresNivel = ficheros.flatMap(([, nombres]) => nombres);
  const patron = `^(?:${nombresNivel.map(escaparRegex).join("|")})$`;
  const r = spawnSync(process.execPath, [
    "--test", "--test-reporter=tap", `--test-name-pattern=${patron}`,
    ...ficheros.map(([fichero]) => join("extension", "tests", fichero)),
  ], {
    cwd: ROOT, encoding: "utf8", timeout: 180000, maxBuffer: 64 * 1024 * 1024,
    // BEGIRA_BIN siempre fijado (también si apunta a un ausente): los
    // casos puros no lo usan y así ningún fichero invoca «cargo metadata».
    env: { ...process.env, BEGIRA_BIN: bin },
  });
  const salida = `${r.stdout ?? ""}\n${r.stderr ?? ""}`;
  const tap = parsearTap(salida);
  const aprobadas = tap.aprobadas;
  const fallidasN = tap.fallidasN;
  const ejecutadas = aprobadas + fallidasN;
  const planificadas = manifiesto.niveles[nivel].esperadas;

  // Atribución por fichero de los resultados TAP: la salida agrupada
  // es plana (sin fichero), así que cada nombre ejecutado consume una
  // aparición del multiconjunto declarado de su fichero, en orden de
  // manifiesto. El descubrimiento ya verificó el mapa fichero→nombres
  // exacto; con un nombre repetido entre ficheros del nivel la
  // atribución de instancias concretas es por orden, y los totales
  // del nivel —la guarda— son exactos. La duración por fichero ya no
  // existe en la corrida agrupada: null, sin inventarla.
  const restantes = new Map(ficheros.map(([fichero, nombres]) => {
    const cuentas = new Map();
    for (const n of nombres) cuentas.set(n, (cuentas.get(n) ?? 0) + 1);
    return [fichero, cuentas];
  }));
  const detallePorFichero = new Map(ficheros.map(([fichero, nombres]) => [fichero, {
    fichero, planificadas: nombres.length, ejecutadas: 0,
    aprobadas: 0, fallidas: 0, duracion_ms: null,
  }]));
  function atribuir(nombre) {
    for (const [fichero] of ficheros) {
      const cuentas = restantes.get(fichero);
      const n = cuentas.get(nombre) ?? 0;
      if (n > 0) {
        cuentas.set(nombre, n - 1);
        return fichero;
      }
    }
    // Fallo de carga de un fichero: el TAP nombra la ruta del fichero.
    const base = basename(nombre);
    return detallePorFichero.has(base) ? base : null;
  }
  let primerFallido = null;
  for (const resultado of tap.resultados) {
    const fichero = atribuir(resultado.nombre);
    if (fichero) {
      const d = detallePorFichero.get(fichero);
      d.ejecutadas += 1;
      if (resultado.ok) d.aprobadas += 1; else d.fallidas += 1;
    }
    if (!resultado.ok && primerFallido === null) {
      primerFallido = { fichero, prueba: resultado.nombre };
    }
  }
  const detalle = ficheros.map(([fichero]) => detallePorFichero.get(fichero));

  let falloReal = null;
  if (r.error) {
    falloReal = { nivel, fichero: null, prueba: null, detalle: `error al lanzar node --test: ${r.error.message}` };
  } else if (fallidasN > 0) {
    falloReal = {
      nivel,
      fichero: primerFallido?.fichero ?? null,
      prueba: primerFallido?.prueba ?? tap.fallidas[0] ?? null,
      detalle: "aserción fallida (ver salida TAP)",
    };
  } else if (ejecutadas !== planificadas) {
    const ejecutadosNombres = tap.resultados.map((x) => x.nombre);
    const faltantes = excedentes(nombresNivel, ejecutadosNombres);
    const sobrantes = excedentes(ejecutadosNombres, nombresNivel);
    falloReal = {
      nivel, fichero: faltantes.length > 0 ? atribuir(faltantes[0]) : null, prueba: null,
      detalle: `conteo no cuadra con el manifiesto: ejecutadas ${ejecutadas}, planificadas ${planificadas}; `
        + `nombres declarados no ejecutados=${listaCorta(faltantes)}; `
        + `nombres ejecutados no declarados=${listaCorta(sobrantes)} `
        + "(¿nombre de caso cambiado sin actualizar puertas.json?)",
    };
  } else if (r.status !== 0) {
    falloReal = { nivel, fichero: null, prueba: null, detalle: `node --test terminó con código ${r.status} sin fallos TAP` };
  }
  return {
    estado: falloReal ? "fallida" : (ejecutadas === planificadas ? "ok" : "fallida"),
    pruebas_planificadas: planificadas,
    pruebas_ejecutadas: ejecutadas,
    aprobadas, fallidas: fallidasN, bloqueadas: 0,
    duracion_ms: Date.now() - t0,
    ficheros: detalle,
    ...(infoContratos ? { contratos: infoContratos } : {}),
    descubrimiento: {
      verificado: true,
      ficheros_comprobados: [...declarados.keys()],
      casos_por_fichero: Object.fromEntries(
        [...declarados].map(([f, nombres]) => [f, nombres.length]),
      ),
      duracion_ms: descubrimientoCache?.duracion_ms ?? null,
      reutilizado: descubrimientoCache?.reutilizado ?? false,
    },
    ...(falloReal ? { fallo: falloReal } : {}),
  };
}

function nivelBloqueado(nivel, manifiesto, comp) {
  const n = manifiesto.niveles[nivel].esperadas;
  return {
    estado: "bloqueada",
    pruebas_planificadas: n,
    pruebas_ejecutadas: 0,
    aprobadas: 0, fallidas: 0, bloqueadas: n,
    duracion_ms: comp.duracion_ms,
    motivo: `${comp.motivo} — comprobado una vez al inicio; no se lanzó ningún test del nivel. `
      + `Para ejecutar la integración compila el binario («cargo build») o fija BEGIRA_BIN.`,
    ficheros: [],
  };
}

function nivelNoEjecutado(nivel, manifiesto, motivo) {
  return {
    estado: "no-ejecutada",
    pruebas_planificadas: manifiesto.niveles[nivel].esperadas,
    pruebas_ejecutadas: 0,
    aprobadas: 0, fallidas: 0, bloqueadas: 0,
    duracion_ms: 0, motivo, ficheros: [],
  };
}

function unaCorrida(manifiesto, comp, numCorrida) {
  const niveles = {};
  let falloReal = null;
  let bloqueada = false;

  const correrPuro = () => {
    niveles.puro = ejecutarNivel("puro", manifiesto, comp.bin);
    if (niveles.puro.estado === "fallida") falloReal = niveles.puro.fallo ?? { nivel: "puro" };
  };
  const correrIntegracion = () => {
    if (!comp.disponible) {
      niveles.integracion = nivelBloqueado("integracion", manifiesto, comp);
      bloqueada = true;
      return;
    }
    niveles.integracion = ejecutarNivel("integracion", manifiesto, comp.bin);
    if (niveles.integracion.estado === "fallida") {
      falloReal = niveles.integracion.fallo ?? { nivel: "integracion" };
    }
  };

  if (NIVEL === "puro") {
    correrPuro();
  } else if (NIVEL === "integracion") {
    correrIntegracion();
  } else {
    correrPuro();
    if (niveles.puro.estado === "fallida") {
      niveles.integracion = nivelNoEjecutado(
        "integracion", manifiesto,
        "no se ejecutó porque el nivel puro falló (la integración se detiene ante el primer fallo útil)",
      );
    } else {
      correrIntegracion();
    }
  }

  const informe = {
    tarea: "BEG-042",
    corrida: numCorrida,
    generado_en: new Date().toISOString(),
    nivel_pedido: NIVEL,
    veces_pedidas: VECES,
    equipo: equipo(),
    binario: {
      ruta: comp.bin, disponible: comp.disponible, motivo: comp.motivo,
      origen_ruta: comp.origen, comprobacion: "una vez al inicio de la corrida",
      duracion_comprobacion_ms: comp.duracion_ms,
      sin_host_forzado: SIN_HOST,
    },
    union: {
      casos_node_unicos: manifiesto.niveles.puro.esperadas + manifiesto.niveles.integracion.esperadas,
      puro_planificados: manifiesto.niveles.puro.esperadas,
      integracion_planificados: manifiesto.niveles.integracion.esperadas,
    },
    niveles,
    fallo_real: falloReal,
  };
  const codigo = falloReal ? 1 : (bloqueada ? 2 : 0);
  return { informe, codigo };
}

function imprimirResumen(informe) {
  const b = informe.binario;
  console.log(`BEG-042 corrida ${informe.corrida} — nivel=${informe.nivel_pedido} binario=${b.disponible ? "presente" : "AUSENTE"} (${b.ruta})`);
  for (const [nombre, n] of Object.entries(informe.niveles)) {
    console.log(
      `  ${nombre}: estado=${n.estado} planificadas=${n.pruebas_planificadas} `
      + `ejecutadas=${n.pruebas_ejecutadas} aprobadas=${n.aprobadas} fallidas=${n.fallidas} `
      + `bloqueadas=${n.bloqueadas} duracion_ms=${n.duracion_ms}`,
    );
    if (n.contratos) {
      console.log(`    contratos(${n.contratos.documento}): verificado=${n.contratos.verificado}`);
    }
    if (n.fallo) {
      console.log(`    primer fallo útil: fichero=${n.fallo.fichero} prueba=${n.fallo.prueba ?? "-"} detalle=${n.fallo.detalle}`);
    }
    if (n.motivo) console.log(`    motivo: ${n.motivo}`);
  }
}

function main() {
  let manifiesto;
  try {
    manifiesto = cargarManifiesto();
  } catch (e) {
    console.error(`error de manifiesto: ${e.message}`);
    process.exit(1);
  }
  const comp = comprobarBinarioUnaVez();
  let codigoFinal = 0;
  for (let i = 1; i <= VECES; i++) {
    const { informe, codigo } = unaCorrida(manifiesto, comp, i);
    imprimirResumen(informe);
    if (!SIN_REGISTRO && !INFORME) {
      appendFileSync(join(LAB, "corridas.jsonl"), `${JSON.stringify(informe)}\n`);
      writeFileSync(join(LAB, "ultima-corrida.json"), `${JSON.stringify(informe, null, 2)}\n`);
    }
    if (INFORME) {
      writeFileSync(INFORME, `${JSON.stringify(informe, null, 2)}\n`);
      console.log(`  informe escrito en ${INFORME}`);
    }
    codigoFinal = codigo;
    if (codigo === 1) {
      console.log("  se detiene: fallo real (no se hacen más corridas)");
      break;
    }
  }
  if (comp.dirTemporal) {
    try { rmSync(comp.dirTemporal, { recursive: true, force: true }); } catch { /* ya borrado */ }
  }
  process.exit(codigoFinal);
}

main();
