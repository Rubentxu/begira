// BEG-042/BEG-115 — Puertas de prueba rápidas y detección de host ausente.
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
//   node lab/042-puertas/run-puertas.mjs --comprobar-unidades   BEG-115: ejercita selección/evaluación/ejecución por separado
//   node lab/042-puertas/suite-contractual.mjs [--autoprueba] [--bin <ruta>]  BEG-154: suite contractual común de proveedores (no es un nivel más)
//
// Composición (BEG-115): este archivo es solo el orquestador; la
// lógica vive en tres unidades con contratos explícitos:
//   - seleccionar.mjs — SELECCIÓN: qué casos corren (manifiesto,
//     mapa de impacto BEG-110, PlanNivel por nivel). No ejecuta nada.
//   - ejecutar.mjs — EJECUCIÓN: cómo correrlos (binario una vez,
//     descubrimiento contra el manifiesto, deriva de contratos
//     BEG-111 consumiendo generar-contratos.mjs, un proceso
//     `node --test` por nivel con el preload de medición BEG-106).
//     Entrega el CrudoEjecucion (salida TAP, estado del proceso,
//     registros crudos de coste); no decide veredictos.
//   - evaluar.mjs — EVALUACIÓN: qué significa el resultado (análisis
//     TAP, atribución por fichero, consumo de costes, veredictos de
//     conteo, coste agregado e informe Markdown). No ejecuta nada.
// comprobar-unidades.mjs ejercita cada unidad por separado.
//   - suite-contractual.mjs — SUITE CONTRACTUAL (BEG-154): las
//     comprobaciones comunes de los proveedores (decisión,
//     percepción, predicción, voz) escritas una sola vez y
//     aplicadas a cualquier proveedor real o doble mediante
//     adaptadores finos por familia. No forma parte de la corrida
//     por niveles ni añade casos a puertas.json: presupuestos e
//     impacto BEG-110 intactos. Su contrato público (entradas,
//     salidas, capas y la garantía doble≠real) vive en su cabecera.
//
// Qué hace cada corrida (sin cambios funcionales respecto a antes de
// la separación; ver BEG-115-VERIFICACION.md):
// - Antes de ejecutar nada, DESCUBRE UNA SOLA VEZ por invocación los
//   nombres reales de los casos que registra cada fichero de la suite
//   y los compara, por fichero y por nombre, con el manifiesto
//   extension/tests/puertas.json (53 puros + 19 de integración = 72).
//   Cualquier divergencia marca el nivel fallida con exit 1 antes de
//   ejecutar un solo caso; el resultado se cachea en la invocación.
// - En el nivel puro comprueba, antes de ejecutar ningún caso, la
//   deriva de contratos (BEG-111) contra el texto commiteado.
// - Comprueba el binario UNA vez por corrida; si falta, la
//   integración termina «bloqueada» en milisegundos sin lanzar tests.
// - Ejecuta por nivel en UN proceso `node --test` por nivel y se
//   DETIENE ante el primer nivel con fallo real (la integración ni
//   arranca si el puro falla: «no-ejecutada»).
// - Mide el coste individual de cada prueba (BEG-106) y lo publica en
//   la salida, el informe JSON y, con --coste, un Markdown con el
//   ranking y los presupuestos de la pirámide. La medición no altera
//   inventario ni veredictos: el TAP sigue mandando.
// - Selección por impacto (BEG-110), solo con --diff o --ficheros:
//   la puerta pura se ejecuta SIEMPRE completa; de integración solo
//   corren las pruebas mapeadas de los ficheros tocados. Sin
//   cobertura del mapa se ejecuta la suite completa, declarado. Sin
//   --diff ni --ficheros, el comportamiento no cambia. Incompatible
//   con --nivel (exit 1 en voz alta).
// - Selección conservadora (BEG-116): con --diff también cuentan lo
//   no rastreado y lo modificado sin commitear; la completitud del
//   mapa se comprueba contra el inventario ejercido vigente y todo
//   hueco ejecuta la suite completa, declarado; ninguna selección
//   vacía es silenciosa (motivo impreso antes de ejecutar).
//
// Códigos de salida: 0 = todo lo ejecutado aprueba; 1 = fallo real o
// error de manifiesto/conteo; 2 = integración bloqueada por host ausente.
//
// Los tiempos son de ESTE equipo en el momento de la corrida; son
// evidencia de orden de magnitud, no umbrales de otra máquina.
import { spawnSync } from "node:child_process";
import {
  appendFileSync, readFileSync, rmSync, writeFileSync,
} from "node:fs";
import { hostname, cpus } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  cargarManifiesto, cargarMapaImpacto, imprimirImpacto, inventarioVigente,
  planificarNivel, resolverFicherosImpacto, seleccionarImpacto,
} from "./seleccionar.mjs";
import { comprobarBinarioUnaVez, ejecutarNivelCrudo } from "./ejecutar.mjs";
import {
  construirCoste, evaluarNivel, informeMdCoste,
  nivelBloqueado, nivelNoEjecutado,
} from "./evaluar.mjs";
import { huellaCorrida } from "./huella.mjs";

const LAB = dirname(fileURLToPath(import.meta.url));
const ROOT = join(LAB, "..", "..");
const MANIFEST = join(ROOT, "extension", "tests", "puertas.json");
const MAPA_IMPACTO = join(LAB, "mapa-impacto.json");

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

// Una corrida compone las tres unidades por nivel:
// planificarNivel (selección) → ejecutarNivelCrudo (ejecución) →
// evaluarNivel (evaluación). El binario ausente convierte la
// integración en «bloqueada» sin lanzar proceso.
function unaCorrida(manifiesto, comp, numCorrida, seleccion, huella = null) {
  const niveles = {};
  let falloReal = null;
  let bloqueada = false;

  const correrPuro = () => {
    const plan = planificarNivel("puro", manifiesto, seleccion);
    const crudo = ejecutarNivelCrudo(plan, { manifiesto, bin: comp.bin, raiz: ROOT, huella: huella?.huella ?? null });
    niveles.puro = evaluarNivel({ plan, crudo });
    if (niveles.puro.estado === "fallida") falloReal = niveles.puro.fallo ?? { nivel: "puro" };
  };
  const correrIntegracion = () => {
    // BEG-110: en modo impacto «seleccion» solo corre el subconjunto
    // mapeado; en «completa» (sin cobertura) y sin impacto, la suite
    // entera de siempre. El puro nunca se recorta (ver correrPuro).
    const plan = planificarNivel("integracion", manifiesto, seleccion);
    const adjuntarOmitidas = () => {
      if (seleccion?.modo === "seleccion") {
        niveles.integracion.impacto_omitidas = seleccion.omitidas;
      }
    };
    if (!comp.disponible) {
      niveles.integracion = nivelBloqueado(
        "integracion", manifiesto, comp,
        seleccion?.modo === "seleccion" ? plan.planificadas : null,
      );
      adjuntarOmitidas();
      bloqueada = true;
      return;
    }
    const crudo = ejecutarNivelCrudo(plan, { manifiesto, bin: comp.bin, raiz: ROOT, huella: huella?.huella ?? null });
    niveles.integracion = evaluarNivel({ plan, crudo });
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
      if (seleccion?.modo === "seleccion") {
        niveles.integracion.impacto_omitidas = seleccion.omitidas;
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
  if (seleccion) informe.impacto = seleccion.paraInforme;
  // BEG-118/AC3: huella completa de esta corrida, publicada para que
  // ningún consumidor reuse un veredicto con entradas distintas.
  if (huella) informe.huella = huella;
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
  // BEG-118: los tres costes por nivel y su suma frente al objetivo.
  for (const clave of ["puro", "integracion", "conjunto"]) {
    const t = sc[clave]?.tres_costes;
    if (!t) continue;
    console.log(
      `  tres_costes ${clave}: preparacion_ms=${t.preparacion_ms} ejecucion_ms=${t.ejecucion_ms} `
      + `espera_ms=${t.espera_ms} suma_tres_ms=${t.suma_tres_ms} solape_ms=${t.solape_ms} `
      + `objetivo_ms=${t.objetivo_ms} (${t.nivel_piramide})`,
    );
  }
}

function main() {
  // BEG-115 AC3: la comprobación de unidades separadas se ejerce
  // desde la propia puerta sin alterar las corridas normales.
  if (tiene("--comprobar-unidades")) {
    const r = spawnSync(process.execPath, [join(LAB, "comprobar-unidades.mjs")], {
      cwd: ROOT, encoding: "utf8", stdio: "inherit",
      env: { ...process.env },
    });
    process.exit(r.status === 0 ? 0 : 1);
  }
  let manifiesto;
  try {
    manifiesto = cargarManifiesto(MANIFEST);
  } catch (e) {
    console.error(`error de manifiesto: ${e.message}`);
    process.exit(1);
  }
  // BEG-110: la selección se resuelve y se imprime ANTES de ejecutar
  // nada (ni siquiera la comprobación del binario). Una sola vez por
  // invocación, también con --veces.
  let seleccion = null;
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
      const tocados = resolverFicherosImpacto({ diff: IMPACTO_DIFF, ficheros: IMPACTO_FICHEROS, cwd: ROOT });
      const mapa = cargarMapaImpacto(manifiesto, MAPA_IMPACTO);
      // BEG-116 AC2: la completitud se comprueba contra el inventario
      // ejercido vigente en cada invocación de impacto; sin impacto
      // no se lee ni el mapa ni el inventario.
      seleccion = seleccionarImpacto(manifiesto, mapa, tocados, inventarioVigente(ROOT));
    } catch (e) {
      console.error(`error de impacto: ${e.message}`);
      process.exit(1);
    }
    imprimirImpacto(seleccion);
    if (SOLO_SELECCION) {
      console.log("  solo-seleccion: no se ejecuta ninguna prueba");
      process.exit(0);
    }
  }
  const comp = comprobarBinarioUnaVez({ sinHost: SIN_HOST, raiz: ROOT });
  // BEG-118/AC3: una huella por invocación (con --veces se declara la
  // misma en cada corrida; el binario ya está resuelto).
  const huella = huellaCorrida({ raiz: ROOT, manifiesto, bin: comp.bin });
  console.log(`  huella BEG-118: ${huella.huella.slice(0, 16)}… (${huella.entradas.length} entradas, sha256)`);
  let codigoFinal = 0;
  for (let i = 1; i <= VECES; i++) {
    const { informe, codigo } = unaCorrida(manifiesto, comp, i, seleccion, huella);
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
