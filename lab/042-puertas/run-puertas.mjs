// BEG-042 — Puertas de prueba rápidas y detección de host ausente.
//
// Uso (desde la raíz del repo):
//   node lab/042-puertas/run-puertas.mjs                    puro + integración
//   node lab/042-puertas/run-puertas.mjs --nivel puro       solo puro (sin binario)
//   node lab/042-puertas/run-puertas.mjs --nivel integracion
//   node lab/042-puertas/run-puertas.mjs --sin-host         binario ausente a propósito
//   node lab/042-puertas/run-puertas.mjs --veces 5          cinco corridas del mismo cambio
//   node lab/042-puertas/run-puertas.mjs --sin-registro     no escribe en corridas.jsonl ni ultima
//   node lab/042-puertas/run-puertas.mjs --coste <ruta.md>  además, informe Markdown del coste por prueba (BEG-106)
//   node lab/042-puertas/run-puertas.mjs --diff <arg-git>   BEG-110: impacto sobre «git diff --name-only <arg-git>»
//   node lab/042-puertas/run-puertas.mjs --ficheros <a,b>   BEG-110: impacto sobre ficheros explícitos (rutas del repo)
//   node lab/042-puertas/run-puertas.mjs --ficheros <a> --solo-seleccion   BEG-110: solo listar, sin ejecutar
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
// - Mide el coste individual de cada prueba ejecutada (BEG-106): el
//   proceso del nivel carga el preload medir-tiempos.mjs, que cronometra
//   cada cuerpo con performance.now() y anota {fichero, nombre,
//   duracion_ms, fallida} en un JSONL temporal. El ejecutor consume los
//   registros contra el manifiesto declarado (atribución exacta por
//   fichero, como el descubrimiento), los publica en la salida y en el
//   informe JSON (`costes_pruebas` por nivel y `coste.ranking` global),
//   y con --coste escribe un informe Markdown con el ranking en orden
//   descendente, las sumas por nivel frente a los presupuestos de la
//   pirámide (básico 30–90 s, medio 2–5 min, pesado 5–15 min) y, con
//   coste cero declarado y su motivo, toda prueba bloqueada o no
//   ejecutada. La medición no altera inventario ni veredictos: el TAP
//   sigue mandando. Ojo: la suma de costes individuales no es el muro
//   del nivel —los ficheros corren en paralelo—, así que ambos se
//   declaran por separado.
//
// - Selección por impacto (BEG-110), solo con --diff o --ficheros:
//   antes de ejecutar nada, resuelve los ficheros tocados («git diff
//   --name-only <arg>» —una sola revisión compara el árbol de trabajo
//   con ella y no ve los no rastreados; un rango «A..B» compara esos
//   extremos— o la lista explícita de --ficheros), los cruza con el
//   mapa versionado mapa-impacto.json (fichero→pruebas «fichero::nombre»,
//   validado contra el manifiesto) e imprime las seleccionadas y las
//   omitidas con su motivo. La puerta pura (53) se ejecuta SIEMPRE
//   completa en este modo: es la red. De integración solo corren las
//   pruebas mapeadas de los ficheros tocados/un contrato y sus
//   consumidores; el descubrimiento y la deriva de contratos siguen
//   comprobando la suite entera como siempre. Si un fichero tocado no
//   tiene entrada en el mapa, se ejecuta la suite completa y se declara
//   la ausencia de cobertura (nunca se omite en silencio). Sin --diff
//   ni --ficheros, el comportamiento y los veredictos no cambian. No
//   se combina con --nivel (es incompatible: exit 1 en voz alta).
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
const COSTE = flag("--coste", null);
const IMPACTO_DIFF = flag("--diff", null);
const IMPACTO_FICHEROS = flag("--ficheros", null);
const SOLO_SELECCION = tiene("--solo-seleccion");
const IMPACTO_ACTIVO = IMPACTO_DIFF !== null || IMPACTO_FICHEROS !== null;

let IMPACTO_SELECCION = null;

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
const PRELOAD_MIDE = join(LAB, "medir-tiempos.mjs");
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

// ── Selección por impacto (BEG-110) ─────────────────────────────────
// Mapa versionado fichero→pruebas junto a este runner. Solo se usa en
// modo impacto; sin --diff/--ficheros ni se lee.
const MAPA_IMPACTO = join(LAB, "mapa-impacto.json");
const MAPA_IMPACTO_REL = "lab/042-puertas/mapa-impacto.json";

// Ficheros tocados: unión de --ficheros (explícitos) y --diff («git
// diff --name-only <arg>»). Cualquier error es excepción en voz alta:
// en modo impacto nunca se aprueba por omisión silenciosa.
function resolverFicherosImpacto() {
  const tocados = [];
  const vistos = new Set();
  const añadir = (f) => {
    if (f && !vistos.has(f)) { vistos.add(f); tocados.push(f); }
  };
  if (IMPACTO_FICHEROS !== null) {
    for (const trozo of IMPACTO_FICHEROS.split(",")) {
      const f = trozo.trim();
      if (!f) continue;
      if (f.startsWith("-") || f.startsWith("/") || f.split("/").includes("..")) {
        throw new Error(`fichero inválido en --ficheros: ${JSON.stringify(f)} (rutas relativas del repo, sin «..»)`);
      }
      añadir(f);
    }
  }
  if (IMPACTO_DIFF !== null) {
    if (IMPACTO_DIFF.startsWith("-")) {
      throw new Error(`argumento --diff inválido: ${JSON.stringify(IMPACTO_DIFF)}`);
    }
    const r = spawnSync("git", ["diff", "--name-only", IMPACTO_DIFF], {
      cwd: ROOT, encoding: "utf8", timeout: 60000,
    });
    if (r.error) {
      throw new Error(`no se pudo lanzar git diff --name-only ${IMPACTO_DIFF}: ${r.error.message}`);
    }
    if (r.status !== 0) {
      throw new Error(`git diff --name-only ${IMPACTO_DIFF} terminó con código ${r.status}: ${(r.stderr ?? "").trim().slice(0, 300)}`);
    }
    for (const linea of r.stdout.split("\n")) añadir(linea.trim());
  }
  return tocados;
}

function cargarMapaImpacto(manifiesto) {
  let doc;
  try {
    doc = JSON.parse(readFileSync(MAPA_IMPACTO, "utf8"));
  } catch (e) {
    throw new Error(`no se pudo leer el mapa de impacto ${MAPA_IMPACTO_REL}: ${e.message}`);
  }
  if (!doc || typeof doc !== "object" || !doc.ficheros || typeof doc.ficheros !== "object") {
    throw new Error("mapa de impacto sin objeto «ficheros»");
  }
  const nivelPorClave = new Map();
  for (const nivel of ["puro", "integracion"]) {
    for (const [fichero, nombres] of Object.entries(manifiesto.niveles[nivel].ficheros)) {
      for (const n of nombres) nivelPorClave.set(`${fichero}::${n}`, nivel);
    }
  }
  for (const [fichero, entrada] of Object.entries(doc.ficheros)) {
    if (!entrada || !Array.isArray(entrada.pruebas)) {
      throw new Error(`mapa de impacto: la entrada ${fichero} no declara una lista «pruebas»`);
    }
    for (const clave of entrada.pruebas) {
      if (!nivelPorClave.has(clave)) {
        throw new Error(`mapa de impacto: la entrada ${fichero} cita una prueba inexistente en el manifiesto: ${clave}`);
      }
    }
  }
  return { doc, nivelPorClave };
}

// Selección: la puerta pura siempre completa (red); de integración,
// la unión de lo mapeado para los ficheros tocados. Sin cobertura del
// mapa para algún fichero tocado → «completa» (suite entera), con la
// ausencia declarada. Las omitidas solo existen en modo «seleccion».
function seleccionarImpacto(manifiesto, mapa, tocados) {
  const sinCobertura = tocados.filter((f) => !(f in mapa.doc.ficheros));
  const modo = sinCobertura.length > 0 ? "completa" : "seleccion";
  const porFichero = new Map();
  const selInteg = new Set();
  for (const f of tocados) {
    const lista = mapa.doc.ficheros[f]?.pruebas ?? [];
    porFichero.set(f, lista);
    if (modo === "seleccion") {
      for (const clave of lista) {
        if (mapa.nivelPorClave.get(clave) === "integracion") selInteg.add(clave);
      }
    }
  }
  const todasInteg = [];
  for (const [f, nombres] of Object.entries(manifiesto.niveles.integracion.ficheros)) {
    for (const n of nombres) todasInteg.push(`${f}::${n}`);
  }
  const seleccionadasIntegracion = modo === "seleccion"
    ? todasInteg.filter((c) => selInteg.has(c))
    : todasInteg;
  const omitidas = [];
  if (modo === "seleccion") {
    const motivo = "omitida por impacto (BEG-110): sin relación con "
      + `[${tocados.join(", ") || "sin ficheros tocados"}] según ${MAPA_IMPACTO_REL}; `
      + "la puerta pura sí se ejecutó completa";
    for (const [f, nombres] of Object.entries(manifiesto.niveles.integracion.ficheros)) {
      for (const n of nombres) {
        if (!selInteg.has(`${f}::${n}`)) {
          omitidas.push({ nivel: "integracion", fichero: f, nombre: n, motivo });
        }
      }
    }
  }
  let subsetPorFichero = null;
  if (modo === "seleccion") {
    subsetPorFichero = new Map();
    for (const clave of seleccionadasIntegracion) {
      const sep = clave.indexOf("::");
      const f = clave.slice(0, sep);
      if (!subsetPorFichero.has(f)) subsetPorFichero.set(f, new Set());
      subsetPorFichero.get(f).add(clave.slice(sep + 2));
    }
  }
  return {
    modo, tocados, sinCobertura, porFichero, omitidas, subsetPorFichero,
    totales: {
      puro: manifiesto.niveles.puro.esperadas,
      integracion: manifiesto.niveles.integracion.esperadas,
    },
    paraInforme: {
      modo,
      mapa: MAPA_IMPACTO_REL,
      ficheros_tocados: tocados,
      sin_cobertura: sinCobertura,
      puro_siempre: true,
      seleccionadas_integracion: seleccionadasIntegracion,
      omitidas,
    },
  };
}

function imprimirImpacto(sel) {
  console.log(
    `impacto BEG-110: modo=${sel.modo} mapa=${MAPA_IMPACTO_REL} `
    + `ficheros_tocados=[${sel.tocados.join(", ") || "ninguno"}]`,
  );
  for (const f of sel.tocados) {
    const lista = sel.porFichero.get(f) ?? [];
    console.log(
      `  impacto fichero=${f} sin_cobertura=${sel.sinCobertura.includes(f)} pruebas_mapeadas=${lista.length}`,
    );
  }
  if (sel.sinCobertura.length > 0) {
    console.log(
      `  impacto AC3: sin cobertura del mapa: [${sel.sinCobertura.join(", ")}] `
      + "-> se ejecuta la suite completa",
    );
  }
  console.log(
    `  impacto seleccionadas: puro=${sel.totales.puro}/${sel.totales.puro} (puerta pura siempre) `
    + `integracion=${sel.paraInforme.seleccionadas_integracion.length}/${sel.totales.integracion} `
    + `omitidas_integracion=${sel.omitidas.length}`,
  );
  for (const clave of sel.paraInforme.seleccionadas_integracion) {
    console.log(`  impacto seleccionada-integracion: ${clave}`);
  }
  for (const o of sel.omitidas) {
    console.log(`  impacto omitida: fichero=${o.fichero} prueba=${o.nombre} motivo=${o.motivo}`);
  }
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
function ejecutarNivel(nivel, manifiesto, bin, subset = null) {
  const t0 = Date.now();
  const ficherosDeclarados = Object.entries(manifiesto.niveles[nivel].ficheros);
  // BEG-110: en modo impacto, el nivel de integración puede venir
  // recortado a un subconjunto por fichero (Map fichero→Set nombres).
  // El nivel puro siempre llega entero (subset null): es la red.
  const ficheros = subset
    ? ficherosDeclarados.map(([f, nombres]) => [f, nombres.filter((n) => subset.get(f)?.has(n))])
    : ficherosDeclarados;
  const planificadasNivel = subset
    ? ficheros.reduce((acc, [, nombres]) => acc + nombres.length, 0)
    : manifiesto.niveles[nivel].esperadas;
  const declarados = nombresDeclaradosPorFichero(manifiesto);
  // BEG-111: la deriva de contratos se comprueba en el nivel puro,
  // antes que nada; si difiere, no se ejecuta ningún caso del nivel.
  let infoContratos = null;
  if (nivel === "puro") {
    const falloContratos = verificarContratos();
    if (falloContratos) {
      return {
        estado: "fallida",
        pruebas_planificadas: planificadasNivel,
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
      pruebas_planificadas: planificadasNivel,
      pruebas_ejecutadas: 0,
      aprobadas: 0, fallidas: 0, bloqueadas: 0,
      duracion_ms: Date.now() - t0,
      costes_pruebas: [],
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

  // BEG-110: subconjunto vacío (p. ej. un módulo solo puro): el
  // descubrimiento ya verificó la suite entera; no hay cuerpos que
  // ejecutar en este nivel y no se lanza ningún proceso.
  if (subset && planificadasNivel === 0) {
    return {
      estado: "ok",
      pruebas_planificadas: 0,
      pruebas_ejecutadas: 0,
      aprobadas: 0, fallidas: 0, bloqueadas: 0,
      duracion_ms: Date.now() - t0,
      costes_pruebas: [],
      ficheros: ficheros.map(([fichero, nombres]) => ({
        fichero, planificadas: nombres.length, ejecutadas: 0,
        aprobadas: 0, fallidas: 0, duracion_ms: null,
      })),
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
    };
  }

  const nombresNivel = ficheros.flatMap(([, nombres]) => nombres);
  const patron = `^(?:${nombresNivel.map(escaparRegex).join("|")})$`;
  // BEG-106: captura de tiempos del preload de medición. Un JSONL
  // temporal por nivel; se lee al terminar el proceso y se borra.
  const dirCostes = mkdtempSync(join(tmpdir(), "beg042-costes-"));
  const capturaCostes = join(dirCostes, "tiempos.jsonl");
  writeFileSync(capturaCostes, "");
  const r = spawnSync(process.execPath, [
    "--import", PRELOAD_MIDE,
    "--test", "--test-reporter=tap", `--test-name-pattern=${patron}`,
    // BEG-110: en modo impacto solo se lanzan los ficheros con casos
    // seleccionados; lanzar uno sin coincidencias hace que Node emita
    // una pseudo-prueba «ok» por el fichero y descuadre el conteo.
    ...(subset ? ficheros.filter(([, nombres]) => nombres.length > 0) : ficheros)
      .map(([fichero]) => join("extension", "tests", fichero)),
  ], {
    cwd: ROOT, encoding: "utf8", timeout: 180000, maxBuffer: 64 * 1024 * 1024,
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
  const salida = `${r.stdout ?? ""}\n${r.stderr ?? ""}`;
  const tap = parsearTap(salida);
  const aprobadas = tap.aprobadas;
  const fallidasN = tap.fallidasN;
  const ejecutadas = aprobadas + fallidasN;
  const planificadas = planificadasNivel;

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

  // BEG-106: consumo de los registros de tiempos contra lo declarado
  // por (fichero, nombre). La atribución es exacta —cada hijo anotó
  // su propio fichero— a diferencia de la salida TAP plana; el estado
  // por prueba sale del propio cuerpo medido (fallida si lanzó), y el
  // veredicto del nivel sigue mandando el TAP. Todo registro que no
  // casa con una aparición declarada se descarta en voz baja del
  // ranking pero no del conteo: las declaradas sin registro las lista
  // construirCoste con coste cero y su motivo.
  const declaradosPorClave = new Map();
  for (const [fichero, nombres] of ficheros) {
    for (const nombre of nombres) {
      const clave = `${fichero}::${nombre}`;
      declaradosPorClave.set(clave, (declaradosPorClave.get(clave) ?? 0) + 1);
    }
  }
  const costesPruebas = [];
  for (const registro of registrosCoste) {
    const clave = `${registro.fichero}::${registro.nombre}`;
    const restantesClave = declaradosPorClave.get(clave) ?? 0;
    if (restantesClave <= 0) continue;
    declaradosPorClave.set(clave, restantesClave - 1);
    costesPruebas.push({
      fichero: registro.fichero,
      nombre: registro.nombre,
      duracion_ms: registro.duracion_ms,
      estado: registro.fallida ? "fallida" : "aprobada",
    });
  }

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
    costes_pruebas: costesPruebas,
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

function nivelBloqueado(nivel, manifiesto, comp, planificadasOverride = null) {
  const n = planificadasOverride ?? manifiesto.niveles[nivel].esperadas;
  return {
    estado: "bloqueada",
    pruebas_planificadas: n,
    pruebas_ejecutadas: 0,
    aprobadas: 0, fallidas: 0, bloqueadas: n,
    duracion_ms: comp.duracion_ms,
    motivo: `${comp.motivo} — comprobado una vez al inicio; no se lanzó ningún test del nivel. `
      + `Para ejecutar la integración compila el binario («cargo build») o fija BEGIRA_BIN.`,
    costes_pruebas: [],
    ficheros: [],
  };
}

function nivelNoEjecutado(nivel, manifiesto, motivo) {
  return {
    estado: "no-ejecutada",
    pruebas_planificadas: manifiesto.niveles[nivel].esperadas,
    pruebas_ejecutadas: 0,
    aprobadas: 0, fallidas: 0, bloqueadas: 0,
    duracion_ms: 0, motivo, costes_pruebas: [], ficheros: [],
  };
}

// Presupuestos de la pirámide (BEG-106): básico 30–90 s para el nivel
// puro, medio 2–5 min para integración y pesado 5–15 min para el
// conjunto. Se comparan contra la SUMA de las duraciones individuales
// (el coste total de los cuerpos); el muro por nivel se declara aparte
// porque los ficheros corren en paralelo y la suma lo puede superar.
const PRESUPUESTOS_PIRAMIDE = {
  puro: { nivel_piramide: "básico", min_ms: 30000, max_ms: 90000 },
  integracion: { nivel_piramide: "medio", min_ms: 120000, max_ms: 300000 },
  conjunto: { nivel_piramide: "pesado", min_ms: 300000, max_ms: 900000 },
};

function redondearMs(x) {
  return Math.round(x * 1000) / 1000;
}

function compararTexto(a, b) {
  return a < b ? -1 : a > b ? 1 : 0;
}

// Construye el coste completo de la suite para una corrida: una
// entrada por cada prueba declarada en el manifiesto (72), ordenada
// por duración descendente con desempate determinista por
// (nivel, fichero, nombre) —mismo orden en dos corridas—. Las pruebas
// sin registro de duración (nivel bloqueado, no ejecutado, no
// solicitado o cuerpo nunca medido) entran con duracion_ms 0, su estado
// y su motivo: el coste cero se declara, nunca se omite en silencio.
function construirCoste(informe, manifiesto) {
  const entradas = [];
  const sumas = {};
  for (const nivel of ["puro", "integracion"]) {
    const n = informe.niveles[nivel] ?? null;
    const porClave = new Map();
    for (const r of n?.costes_pruebas ?? []) {
      const clave = `${r.fichero}::${r.nombre}`;
      if (!porClave.has(clave)) porClave.set(clave, []);
      porClave.get(clave).push(r);
    }
    // BEG-110: las omitidas por impacto mandan sobre el defecto del
    // nivel (bloqueada/no-ejecutada): su motivo es la selección, no el host.
    const omitidasPorClave = new Map();
    for (const o of n?.impacto_omitidas ?? []) {
      omitidasPorClave.set(`${o.fichero}::${o.nombre}`, o.motivo);
    }
    let defecto;
    if (!n) {
      defecto = {
        estado: "no-ejecutada",
        motivo: `nivel no presente en esta invocación (nivel pedido: ${informe.nivel_pedido}); no se ejecutó ninguna de sus pruebas`,
      };
    } else if (n.estado === "bloqueada") {
      defecto = { estado: "bloqueada", motivo: n.motivo ?? "nivel bloqueado sin ejecutar" };
    } else if (n.estado === "no-ejecutada") {
      defecto = { estado: "no-ejecutada", motivo: n.motivo ?? "nivel no ejecutado" };
    } else if (n.pruebas_ejecutadas === 0) {
      defecto = {
        estado: "no-ejecutada",
        motivo: n.fallo?.detalle ?? "el nivel no llegó a ejecutar ninguna prueba",
      };
    } else {
      defecto = {
        estado: "no-medida",
        motivo: "sin registro de duración individual en esta corrida (el cuerpo no se ejecutó o no llegó al preload de medición); coste cero declarado",
      };
    }
    let suma = 0;
    let conCoste = 0;
    let planificadas = 0;
    for (const [fichero, nombres] of Object.entries(manifiesto.niveles[nivel].ficheros)) {
      for (const nombre of nombres) {
        planificadas += 1;
        const cola = porClave.get(`${fichero}::${nombre}`);
        const r = cola && cola.length > 0 ? cola.shift() : null;
        if (r) {
          suma += r.duracion_ms;
          conCoste += 1;
          entradas.push({
            nivel, fichero, nombre,
            duracion_ms: r.duracion_ms, estado: r.estado,
            registrada: true, motivo: null,
          });
        } else if (omitidasPorClave.has(`${fichero}::${nombre}`)) {
          entradas.push({
            nivel, fichero, nombre,
            duracion_ms: 0, estado: "omitida",
            registrada: false, motivo: omitidasPorClave.get(`${fichero}::${nombre}`),
          });
        } else {
          entradas.push({
            nivel, fichero, nombre,
            duracion_ms: 0, estado: defecto.estado,
            registrada: false, motivo: defecto.motivo,
          });
        }
      }
    }
    sumas[nivel] = {
      suma_ms: redondearMs(suma),
      muro_ms: n?.duracion_ms ?? 0,
      presupuesto: PRESUPUESTOS_PIRAMIDE[nivel],
      planificadas,
      con_coste: conCoste,
      sin_coste: planificadas - conCoste,
    };
  }
  const ranking = [...entradas].sort((a, b) =>
    b.duracion_ms - a.duracion_ms
    || compararTexto(a.nivel, b.nivel)
    || compararTexto(a.fichero, b.fichero)
    || compararTexto(a.nombre, b.nombre));
  sumas.conjunto = {
    suma_ms: redondearMs(sumas.puro.suma_ms + sumas.integracion.suma_ms),
    muro_ms: sumas.puro.muro_ms + sumas.integracion.muro_ms,
    presupuesto: PRESUPUESTOS_PIRAMIDE.conjunto,
    planificadas: sumas.puro.planificadas + sumas.integracion.planificadas,
    con_coste: sumas.puro.con_coste + sumas.integracion.con_coste,
    sin_coste: sumas.puro.sin_coste + sumas.integracion.sin_coste,
  };
  return { sumas, ranking };
}

function escaparMd(s) {
  return String(s).replace(/\|/g, "\\|").replace(/\n/g, " ");
}

function veredictoPresupuesto(sumaMs, presupuesto) {
  if (sumaMs < presupuesto.min_ms) return "por debajo";
  if (sumaMs > presupuesto.max_ms) return "por encima";
  return "dentro";
}

// Informe Markdown del coste (BEG-106): totales por nivel frente a la
// pirámide, ranking de las pruebas medidas en orden descendente y
// lista de las de coste cero declarado con su motivo.
function informeMdCoste(informe) {
  const coste = informe.coste;
  const filasTotales = ["puro", "integracion", "conjunto"].map((clave) => {
    const s = coste.sumas[clave];
    const etiqueta = clave === "conjunto" ? "conjunto (puro + integración)" : clave;
    return `| ${etiqueta} | ${s.presupuesto.nivel_piramide} | ${s.suma_ms} | ${s.muro_ms} | ${s.presupuesto.min_ms}–${s.presupuesto.max_ms} | ${veredictoPresupuesto(s.suma_ms, s.presupuesto)} | ${s.con_coste}/${s.planificadas} |`;
  });
  const medidas = coste.ranking.filter((e) => e.registrada);
  const filasRanking = medidas.map((e, i) =>
    `| ${i + 1} | ${e.duracion_ms} | ${e.nivel} | ${escaparMd(e.fichero)} | ${escaparMd(e.nombre)} | ${e.estado} |`);
  const sinCoste = coste.ranking.filter((e) => !e.registrada);
  const filasSinCoste = sinCoste.length === 0
    ? ["| — | — | — | — | sin pruebas en esta situación |"]
    : sinCoste.map((e) =>
      `| ${e.nivel} | ${escaparMd(e.fichero)} | ${escaparMd(e.nombre)} | ${e.estado} | ${escaparMd(e.motivo ?? "")} |`);
  const eq = informe.equipo;
  return [
    "# BEG-106 — Coste individual de la suite de puertas",
    "",
    `Generado en la corrida ${informe.corrida} (${informe.generado_en}) con \`node lab/042-puertas/run-puertas.mjs --coste <ruta>\` (nivel pedido: ${informe.nivel_pedido}).`,
    `Equipo: ${eq.anfitrion}, ${eq.cpu} (${eq.nucleos} núcleos), Node ${eq.node}, ${eq.cargo}.`,
    "",
    eq.declaracion,
    "",
    "Cada duración es el tiempo del cuerpo de la prueba medido con `performance.now()` por el preload `medir-tiempos.mjs`.",
    "La suma de costes individuales no es el muro del nivel: los ficheros corren en paralelo, así que la suma lo puede superar.",
    "El presupuesto de la pirámide se compara contra la suma; el muro se declara en su columna.",
    "",
    "## Totales por nivel frente a la pirámide",
    "",
    "| Nivel | Pirámide | Suma de costes (ms) | Muro del nivel (ms) | Presupuesto (ms) | Frente a la suma | Con coste |",
    "|---|---|---|---|---|---|---|",
    ...filasTotales,
    "",
    `## Ranking de coste descendente (${medidas.length} pruebas medidas)`,
    "",
    "| # | Coste (ms) | Nivel | Fichero | Prueba | Estado |",
    "|---|---|---|---|---|---|",
    ...filasRanking,
    "",
    `## Sin coste: bloqueadas o no ejecutadas (${sinCoste.length}, coste cero declarado)`,
    "",
    "| Nivel | Fichero | Prueba | Estado | Motivo |",
    "|---|---|---|---|---|",
    ...filasSinCoste,
    "",
  ].join("\n");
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
    // BEG-110: en modo impacto «seleccion» solo corre el subconjunto
    // mapeado; en «completa» (sin cobertura) y sin impacto, la suite
    // entera de siempre. El puro nunca se recorta (ver correrPuro).
    const impacto = IMPACTO_SELECCION;
    const subset = impacto?.modo === "seleccion" ? impacto.subsetPorFichero : null;
    const adjuntarOmitidas = () => {
      if (impacto?.modo === "seleccion") {
        niveles.integracion.impacto_omitidas = impacto.omitidas;
      }
    };
    if (!comp.disponible) {
      const nSubset = subset
        ? [...subset.values()].reduce((acc, s) => acc + s.size, 0)
        : null;
      niveles.integracion = nivelBloqueado("integracion", manifiesto, comp, nSubset);
      adjuntarOmitidas();
      bloqueada = true;
      return;
    }
    niveles.integracion = ejecutarNivel("integracion", manifiesto, comp.bin, subset);
    adjuntarOmitidas();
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
      if (IMPACTO_SELECCION?.modo === "seleccion") {
        niveles.integracion.impacto_omitidas = IMPACTO_SELECCION.omitidas;
      }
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
  if (IMPACTO_SELECCION) informe.impacto = IMPACTO_SELECCION.paraInforme;
  informe.coste = construirCoste(informe, manifiesto);
  const codigo = falloReal ? 1 : (bloqueada ? 2 : 0);
  return { informe, codigo };
}

function imprimirResumen(informe) {
  const b = informe.binario;
  console.log(`BEG-042 corrida ${informe.corrida} — nivel=${informe.nivel_pedido} binario=${b.disponible ? "presente" : "AUSENTE"} (${b.ruta})`);
  if (informe.impacto) {
    console.log(
      `  impacto BEG-110: modo=${informe.impacto.modo} `
      + `integracion_seleccionadas=${informe.impacto.seleccionadas_integracion.length} `
      + `omitidas=${informe.impacto.omitidas.length} `
      + `sin_cobertura=[${informe.impacto.sin_cobertura.join(", ")}]`,
    );
  }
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
    // BEG-106: duración individual de cada prueba ejecutada, en el
    // mismo orden descendente del ranking.
    for (const e of informe.coste.ranking) {
      if (e.nivel !== nombre || !e.registrada) continue;
      console.log(`    coste_ms=${e.duracion_ms} estado=${e.estado} fichero=${e.fichero} prueba=${e.nombre}`);
    }
  }
  const sc = informe.coste.sumas;
  console.log(
    `  coste: suma_puro_ms=${sc.puro.suma_ms} suma_integracion_ms=${sc.integracion.suma_ms} `
    + `suma_conjunto_ms=${sc.conjunto.suma_ms} (suma de duraciones individuales; el muro va en duracion_ms)`,
  );
}

function main() {
  let manifiesto;
  try {
    manifiesto = cargarManifiesto();
  } catch (e) {
    console.error(`error de manifiesto: ${e.message}`);
    process.exit(1);
  }
  // BEG-110: la selección se resuelve y se imprime ANTES de ejecutar
  // nada (ni siquiera la comprobación del binario). Una sola vez por
  // invocación, también con --veces.
  if (SOLO_SELECCION && !IMPACTO_ACTIVO) {
    console.error("error de impacto: --solo-seleccion requiere --diff o --ficheros");
    process.exit(1);
  }
  if (IMPACTO_ACTIVO) {
    if (NIVEL !== "todo") {
      console.error("error de impacto: --diff/--ficheros no se combinan con --nivel; quita --nivel o quita el impacto");
      process.exit(1);
    }
    try {
      const tocados = resolverFicherosImpacto();
      const mapa = cargarMapaImpacto(manifiesto);
      IMPACTO_SELECCION = seleccionarImpacto(manifiesto, mapa, tocados);
    } catch (e) {
      console.error(`error de impacto: ${e.message}`);
      process.exit(1);
    }
    imprimirImpacto(IMPACTO_SELECCION);
    if (SOLO_SELECCION) {
      console.log("  solo-seleccion: no se ejecuta ninguna prueba");
      process.exit(0);
    }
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
    if (COSTE) {
      writeFileSync(COSTE, informeMdCoste(informe));
      console.log(`  informe de coste escrito en ${COSTE}`);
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
