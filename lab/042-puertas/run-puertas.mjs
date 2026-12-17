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
// - Selecciona cada nivel por nombre de caso según el manifiesto
//   extension/tests/puertas.json (42 puros + 16 de integración = 58).
//   Si el conteo ejecutado por fichero no cuadra con el manifiesto,
//   la corrida se marca fallida: un nombre cambiado no recorta cobertura en silencio.
// - Comprueba el binario UNA vez por corrida (BEGIRA_BIN, si no
//   target/debug/begira local, si no el target-dir de «cargo metadata»
//   resuelto una sola vez). Si falta o no es ejecutable, el nivel de
//   integración termina como «bloqueada» en milisegundos (16 bloqueadas,
//   0 ejecutadas, sin pasarlas por fallidas ni por aprobadas) y no se
//   lanza ningún test del nivel. Con --sin-host ese binario ausente es
//   una ruta inexistente en un directorio temporal vacío: no se compila nada.
// - Ejecuta fichero a fichero y se DETIENE en el primer fichero con
//   fallo real; si el nivel puro falla, la integración ni siquiera arranca
//   («no-ejecutada»). Un fallo real nunca se disfraza de bloqueada.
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
  readFileSync, rmSync, writeFileSync,
} from "node:fs";
import { hostname, cpus } from "node:os";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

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

function equipo() {
  let cpu = "desconocida";
  try {
    const m = readFileSync("/proc/cpuinfo", "utf8").match(/model name\s+:\s*(.+)/);
    if (m) cpu = m[1].trim();
  } catch { /* otra plataforma */ }
  let cargo = "desconocido";
  try {
    cargo = spawnSync("cargo", ["--version"], { encoding: "utf8" }).stdout.trim();
  } catch { /* sin cargo */ }
  return {
    anfitrion: hostname(),
    cpu,
    nucleos: cpus().length,
    node: process.version,
    cargo,
    declaracion: "Mediciones de este equipo en esta corrida; no son tiempos de referencia de otra máquina.",
  };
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

function cargarManifiesto() {
  const m = JSON.parse(readFileSync(MANIFEST, "utf8"));
  const vistos = new Map();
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
      }
    }
    if (suma !== m.niveles[nivel].esperadas) {
      throw new Error(`manifiesto: nivel ${nivel} declara ${m.niveles[nivel].esperadas} pero lista ${suma}`);
    }
  }
  if (vistos.size !== 58) throw new Error(`manifiesto: la unión debe ser 58 casos y es ${vistos.size}`);
  return m;
}

function parsearTap(salida) {
  const resumen = {};
  for (const linea of salida.split("\n")) {
    const m = linea.match(/^#\s+(tests|pass|fail|skipped|cancelled)\s+(\d+)\s*$/);
    if (m) resumen[m[1]] = Number.parseInt(m[2], 10);
  }
  const fallidas = [];
  for (const linea of salida.split("\n")) {
    if (linea.startsWith("not ok")) fallidas.push(linea.replace(/^not ok\s+\d+\s+-\s*/, ""));
  }
  return {
    aprobadas: resumen.pass ?? 0,
    fallidasN: resumen.fail ?? 0,
    resumen,
    fallidas,
  };
}

// Ejecuta un nivel fichero a fichero; se detiene en el primer fichero
// con fallo real o con conteo distinto del manifiesto.
function ejecutarNivel(nivel, manifiesto, bin) {
  const t0 = Date.now();
  const ficheros = Object.entries(manifiesto.niveles[nivel].ficheros);
  const detalle = [];
  let aprobadas = 0, fallidasN = 0, ejecutadas = 0;
  let falloReal = null;
  for (const [fichero, nombres] of ficheros) {
    const patron = `^(?:${nombres.map(escaparRegex).join("|")})$`;
    const tf = Date.now();
    const r = spawnSync(process.execPath, [
      "--test", "--test-reporter=tap", `--test-name-pattern=${patron}`,
      join("extension", "tests", fichero),
    ], {
      cwd: ROOT, encoding: "utf8", timeout: 180000, maxBuffer: 64 * 1024 * 1024,
      // BEGIRA_BIN siempre fijado (también si apunta a un ausente): los
      // casos puros no lo usan y así ningún fichero invoca «cargo metadata».
      env: { ...process.env, BEGIRA_BIN: bin },
    });
    const dur = Date.now() - tf;
    const salida = `${r.stdout ?? ""}\n${r.stderr ?? ""}`;
    const tap = parsearTap(salida);
    const ejec = tap.aprobadas + tap.fallidasN;
    detalle.push({
      fichero, planificadas: nombres.length, ejecutadas: ejec,
      aprobadas: tap.aprobadas, fallidas: tap.fallidasN, duracion_ms: dur,
    });
    aprobadas += tap.aprobadas; fallidasN += tap.fallidasN; ejecutadas += ejec;
    if (r.error) {
      falloReal = { nivel, fichero, prueba: null, detalle: `error al lanzar node --test: ${r.error.message}` };
      break;
    }
    if (tap.fallidasN > 0) {
      falloReal = { nivel, fichero, prueba: tap.fallidas[0] ?? null, detalle: "aserción fallida (ver salida TAP)" };
      break;
    }
    if (ejec !== nombres.length) {
      falloReal = {
        nivel, fichero, prueba: null,
        detalle: `conteo no cuadra con el manifiesto: ejecutadas ${ejec}, planificadas ${nombres.length} (¿nombre de caso cambiado sin actualizar puertas.json?)`,
      };
      break;
    }
    if (r.status !== 0) {
      falloReal = { nivel, fichero, prueba: null, detalle: `node --test terminó con código ${r.status} sin fallos TAP` };
      break;
    }
  }
  const planificadas = manifiesto.niveles[nivel].esperadas;
  return {
    estado: falloReal ? "fallida" : (ejecutadas === planificadas ? "ok" : "fallida"),
    pruebas_planificadas: planificadas,
    pruebas_ejecutadas: ejecutadas,
    aprobadas, fallidas: fallidasN, bloqueadas: 0,
    duracion_ms: Date.now() - t0,
    ficheros: detalle,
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
      casos_node_unicos: 58,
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
