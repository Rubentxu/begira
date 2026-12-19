// BEG-115 — Comprobación propia de las tres unidades separadas.
//
// Ejercita cada responsabilidad por separado, sin componer el runner:
//   1. SELECCIÓN sola: manifiesto + mapa + ficheros tocados explícitos
//      → PlanNivel y omitidas, sin ejecutar ninguna prueba. Incluye
//      BEG-116: untracked/modificados sin commitear (repo temporal),
//      completitud del mapa contra el inventario ejercido vigente y
//      selección vacía siempre con motivo declarado.
//   2. EVALUACIÓN sola: un TAP grabado (sintético) con registros de
//      coste sintéticos → veredictos ok/fallida y conteo, sin
//      ejecutar nada (no se lanza ningún proceso de tests).
//   3. EJECUCIÓN sola: el proceso crudo de UNA prueba real del nivel
//      puro → salida TAP y registro de coste crudos, sin veredicto
//      (eso lo decide la evaluación).
//   4. SUITE CONTRACTUAL sola (BEG-154): superficie declarada de los
//      cuatro proveedores + autoprueba sintética, sin sonda. Prueba
//      la suite común, no acredita a ningún proveedor.
//
// Uso: node lab/042-puertas/comprobar-unidades.mjs
// También accesible desde la puerta: run-puertas.mjs --comprobar-unidades
// Salida 0 si las tres comprobaciones cuadran; 1 si alguna falla.
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  cargarManifiesto, cargarMapaImpacto, inventarioVigente, planificarNivel,
  resolverFicherosImpacto, seleccionarImpacto,
} from "./seleccionar.mjs";
import { comprobarBinarioUnaVez, ejecutarNivelCrudo } from "./ejecutar.mjs";
import { huellaCorrida, mismaHuella } from "./huella.mjs";
import {
  construirCoste, evaluarNivel, nivelNoEjecutado, parsearTap,
} from "./evaluar.mjs";
import {
  ejecutarSuite, evaluarObservacion, extraerSuperficieContratos,
  observacionesSinteticas, veredictoFamilia,
} from "./suite-contractual.mjs";

const LAB = dirname(fileURLToPath(import.meta.url));
const ROOT = join(LAB, "..", "..");
const MANIFEST = join(ROOT, "extension", "tests", "puertas.json");
const MAPA = join(LAB, "mapa-impacto.json");

let fallos = 0;
function comprobar(condicion, mensaje) {
  if (condicion) {
    console.log(`  ok: ${mensaje}`);
  } else {
    fallos += 1;
    console.log(`  FALLO: ${mensaje}`);
  }
}

// ── 1. Selección sola ──────────────────────────────────────────────
console.log("unidad seleccion (sin ejecutar):");
{
  const manifiesto = cargarManifiesto(MANIFEST);
  const mapa = cargarMapaImpacto(manifiesto, MAPA);
  const tocados = resolverFicherosImpacto({ diff: null, ficheros: "src/webmcp.rs", cwd: ROOT });
  comprobar(tocados.length === 1 && tocados[0] === "src/webmcp.rs", "resolverFicherosImpacto explícito sin git");
  const sel = seleccionarImpacto(manifiesto, mapa, tocados);
  comprobar(sel.modo === "seleccion", `modo seleccion (es ${sel.modo})`);
  comprobar(sel.totales.puro === 58, `puro siempre completo: ${sel.totales.puro}`);
  comprobar(sel.paraInforme.seleccionadas_integracion.length === 7,
    `integracion seleccionadas 7 (son ${sel.paraInforme.seleccionadas_integracion.length})`);
  comprobar(sel.omitidas.length === 12, `omitidas declaradas 12 (son ${sel.omitidas.length})`);
  comprobar(sel.omitidas.every((o) => typeof o.motivo === "string" && o.motivo.length > 0),
    "toda omitida lleva su motivo");
  const planPuro = planificarNivel("puro", manifiesto, sel);
  const planInteg = planificarNivel("integracion", manifiesto, sel);
  comprobar(planPuro.planificadas === 58 && planPuro.subset === null, "PlanNivel puro entero y sin recorte");
  comprobar(planInteg.planificadas === 7, `PlanNivel integracion recortado a 7 (es ${planInteg.planificadas})`);
  // Sin cobertura del mapa → completa, declarado.
  const selCompleta = seleccionarImpacto(manifiesto, mapa, ["fichero-que-no-existe.rs"]);
  comprobar(selCompleta.modo === "completa" && selCompleta.sinCobertura.length === 1,
    "sin cobertura del mapa → modo completa declarado");
  // BEG-116 AC2: completitud contra el inventario ejercido vigente.
  // Sin huecos (inventario = lo declarado en el mapa) la selección
  // acotada se mantiene; con un fichero ejercido no declarado, la
  // referencia válida pero incompleta se detecta: hueco declarado y
  // suite completa aunque el tocado esté mapeado.
  const inventarioDeclarado = [
    ...Object.keys(mapa.doc.ficheros),
    ...mapa.fueraCobertura.keys(),
  ];
  const selSinHuecos = seleccionarImpacto(manifiesto, mapa, tocados, inventarioDeclarado);
  comprobar(selSinHuecos.modo === "seleccion" && selSinHuecos.huecosMapa.length === 0,
    "AC2: mapa completo contra el inventario → selección acotada sin huecos");
  const hueco = "extension/ejercido-no-mapeado.js";
  const selConHueco = seleccionarImpacto(manifiesto, mapa, tocados, [...inventarioDeclarado, hueco]);
  comprobar(selConHueco.modo === "completa"
    && selConHueco.huecosMapa.length === 1 && selConHueco.huecosMapa[0] === hueco
    && selConHueco.sinCobertura.length === 0,
  "AC2: fichero ejercido sin mapear ni declarar → hueco declarado y suite completa");
  comprobar(selConHueco.paraInforme.huecos_mapa[0] === hueco,
    "AC2: el hueco queda en el informe de impacto");
  // Y contra el inventario real de git: el mapa versionado cubre (o
  // declara fuera) todo el inventario ejercido vigente.
  const reales = inventarioVigente(ROOT);
  const selReales = seleccionarImpacto(manifiesto, mapa, tocados, reales);
  comprobar(selReales.huecosMapa.length === 0,
    `AC2: mapa versionado completo contra git (${reales.length} ficheros ejercidos; huecos: ${selReales.huecosMapa.join(", ") || "ninguno"})`);
  // BEG-116 AC3: ninguna selección vacía silenciosa.
  const selVacia = seleccionarImpacto(manifiesto, mapa, [], inventarioDeclarado);
  comprobar(selVacia.modo === "seleccion"
    && selVacia.paraInforme.seleccionadas_integracion.length === 0
    && /sin ficheros tocados/.test(selVacia.vacioMotivo ?? ""),
  "AC3: sin tocados → vacío con motivo declarado, no silencioso");
  comprobar(planificarNivel("puro", manifiesto, selVacia).planificadas === 58,
    "AC3: la puerta pura corre siempre completa aunque la selección de integración vacíe");
  const fueraUno = mapa.fueraCobertura.keys().next().value;
  const selFuera = seleccionarImpacto(manifiesto, mapa, [fueraUno], inventarioDeclarado);
  comprobar(selFuera.modo === "seleccion" && selFuera.sinCobertura.length === 0
    && selFuera.tocadosFueraCobertura.length === 1
    && selFuera.tocadosFueraCobertura[0].fichero === fueraUno
    && (selFuera.vacioMotivo ?? "").includes(fueraUno),
  "AC3: tocado fuera de cobertura declarado → vacío justificado con su motivo");
}

// ── 1b. Selección: lo no rastreado y lo sin commitear también cuentan ──
// BEG-116 AC1 en un repo git temporal: un fichero nuevo sin rastrear y
// uno modificado sin commitear no los ve «git diff HEAD», pero la
// resolución con --diff sí los incluye vía el estado de trabajo.
console.log("unidad seleccion BEG-116 AC1 (estado de trabajo, repo temporal):");
{
  const dir = mkdtempSync(join(tmpdir(), "beg116-unidad-"));
  try {
    const git = (args) => {
      const r = spawnSync("git", args, { cwd: dir, encoding: "utf8" });
      if (r.status !== 0) throw new Error(`git ${args.join(" ")}: ${(r.stderr ?? "").trim()}`);
    };
    git(["init", "-q"]);
    git(["config", "user.email", "beg116@local"]);
    git(["config", "user.name", "BEG-116"]);
    writeFileSync(join(dir, "tracked.rs"), "v1\n");
    git(["add", "tracked.rs"]);
    git(["commit", "-qm", "chore(beg-116): inicial"]);
    writeFileSync(join(dir, "tracked.rs"), "v2 sin commitear\n");
    writeFileSync(join(dir, "nuevo-sin-rastrear.rs"), "// nuevo\n");
    const tocadosTmp = resolverFicherosImpacto({ diff: "HEAD", ficheros: null, cwd: dir });
    comprobar(tocadosTmp.includes("nuevo-sin-rastrear.rs"),
      "AC1: lo no rastreado entra en los tocados con --diff");
    comprobar(tocadosTmp.includes("tracked.rs"),
      "AC1: lo modificado sin commitear entra en los tocados con --diff");
    // Sin --diff no se invoca git: la lista explícita manda tal cual.
    comprobar(resolverFicherosImpacto({ diff: null, ficheros: "tracked.rs", cwd: dir }).length === 1,
      "AC1: con --ficheros solos no se toca el estado de trabajo");
  } finally {
    try { rmSync(dir, { recursive: true, force: true }); } catch { /* ya borrado */ }
  }
}

// ── 2. Evaluación sola, con TAP grabado ────────────────────────────
console.log("unidad evaluacion (TAP grabado, sin ejecutar nada):");
{
  const manifiestoMini = {
    niveles: {
      puro: { esperadas: 2, ficheros: { "x.test.mjs": ["uno", "dos"] } },
      integracion: { esperadas: 0, ficheros: {} },
    },
  };
  const plan = planificarNivel("puro", manifiestoMini, null);
  const crudoBase = {
    tipo: "crudo", status: 0, error: null, duracion_ms: 10,
    infoContratos: { verificado: true, documento: "docs/contratos.md" },
    infoDescubrimiento: { verificado: true, ficheros_comprobados: ["x.test.mjs"], casos_por_fichero: { "x.test.mjs": 2 }, duracion_ms: 1, reutilizado: false },
    salida: "TAP version 13\nok 1 - uno\nok 2 - dos\n1..2\n# tests 2\n# pass 2\n# fail 0\n",
    registrosCoste: [
      { fichero: "x.test.mjs", nombre: "uno", duracion_ms: 1.5, fallida: false },
      { fichero: "x.test.mjs", nombre: "dos", duracion_ms: 2.5, fallida: false },
    ],
  };
  comprobar(parsearTap(crudoBase.salida).aprobadas === 2, "parsearTap lee el resumen del TAP grabado");
  const ok = evaluarNivel({ plan, crudo: crudoBase });
  comprobar(ok.estado === "ok" && ok.aprobadas === 2 && ok.pruebas_ejecutadas === 2,
    `TAP todo ok → veredicto ok (es ${ok.estado})`);
  comprobar(ok.costes_pruebas.length === 2 && ok.costes_pruebas[0].duracion_ms === 1.5,
    "coste_ms atribuido por (fichero, nombre) sin ejecutar");
  comprobar(ok.ficheros[0].aprobadas === 2, "atribución por fichero del TAP plano");
  // BEG-118: tres costes del crudo sintético (sin fases medidas):
  // preparación = descubrimiento aplicado (1 ms), ejecución = suma
  // de cuerpos (1,5 + 2,5), espera = proceso (10) - ejecución.
  {
    const infMini = {
      corrida: 1, generado_en: "sintético", nivel_pedido: "puro",
      binario: { duracion_comprobacion_ms: 0 },
      niveles: {
        puro: ok,
        integracion: nivelNoEjecutado("integracion", manifiestoMini, "sintético"),
      },
    };
    const tc = construirCoste(infMini, manifiestoMini).sumas.puro.tres_costes;
    comprobar(tc.preparacion_ms === 1 && tc.ejecucion_ms === 4 && tc.espera_ms === 6
      && tc.suma_tres_ms === 11 && tc.solape_ms === 0,
    `tres costes sintéticos cuadran (es ${JSON.stringify(tc)})`);
    comprobar(tc.objetivo_ms === 30000 && tc.nivel_piramide === "puros",
      "objetivo pirámide puros 30 s en el nivel puro");
  }
  {
    const crudoKo = {
      ...crudoBase,
      salida: "TAP version 13\nok 1 - uno\nnot ok 2 - dos\n1..2\n# tests 2\n# pass 1\n# fail 1\n",
    };
    const ko = evaluarNivel({ plan, crudo: crudoKo });
    comprobar(ko.estado === "fallida" && ko.fallo?.prueba === "dos",
      `TAP con not ok → fallida nombrando la prueba (es ${ko.estado}/${ko.fallo?.prueba})`);
  }
  {
    const crudoCorto = {
      ...crudoBase,
      salida: "TAP version 13\nok 1 - uno\n1..1\n# tests 1\n# pass 1\n# fail 0\n",
    };
    const corto = evaluarNivel({ plan, crudo: crudoCorto });
    comprobar(corto.estado === "fallida" && /conteo no cuadra/.test(corto.fallo?.detalle ?? ""),
      "TAP corto contra el plan → fallida de conteo");
  }
}

// ── 3. Ejecución sola: crudo de una prueba real, sin veredicto ─────
console.log("unidad ejecucion (crudo de una prueba real, sin veredicto):");
{
  const manifiesto = cargarManifiesto(MANIFEST);
  const comp = comprobarBinarioUnaVez({ sinHost: false, raiz: ROOT });
  const nombrePuro = manifiesto.niveles.puro.ficheros["webmcp.test.mjs"][0];
  const plan = {
    nivel: "puro",
    ficheros: [["webmcp.test.mjs", [nombrePuro]]],
    planificadas: 1,
    subset: null,
  };
  const crudo = ejecutarNivelCrudo(plan, { manifiesto, bin: comp.bin, raiz: ROOT });
  comprobar(crudo.tipo === "crudo", `ejecución sin precondición fallida (rama: ${crudo.rama ?? "crudo"})`);
  comprobar(/\bok 1 - /.test(crudo.salida), "la salida cruda contiene el ok de la prueba");
  comprobar(crudo.registrosCoste.length === 1
    && crudo.registrosCoste[0].nombre === nombrePuro
    && typeof crudo.registrosCoste[0].duracion_ms === "number",
  "el preload de medición anotó su coste crudo");
  // Y ese crudo, evaluado, cuadra: la composición sigue funcionando.
  const resultado = evaluarNivel({ plan, crudo });
  comprobar(resultado.estado === "ok" && resultado.pruebas_ejecutadas === 1,
    "el crudo ejecutado se evalúa ok en solitario");
  // BEG-118/AC3: huella estable y caché llaveada por huella. Con la
  // misma huella el descubrimiento se reusa (declarado); con una
  // distinta se redescubre (reutilizado=false), nunca en silencio.
  const h1 = huellaCorrida({ raiz: ROOT, manifiesto, bin: comp.bin });
  const h2 = huellaCorrida({ raiz: ROOT, manifiesto, bin: comp.bin });
  comprobar(mismaHuella(h1, h2) && h1.entradas.length >= 15,
    `huella reproducible con ${h1.entradas.length} entradas declaradas`);
  comprobar(!mismaHuella(h1, { ...h1, huella: "0".repeat(64) })
    && !mismaHuella(h1, null),
  "huella distinta o ausente nunca cuenta como misma");
  const conHuella = (huella) => ejecutarNivelCrudo(plan, {
    manifiesto, bin: comp.bin, raiz: ROOT, huella,
  }).infoDescubrimiento;
  const d1 = conHuella("umbral-1");
  comprobar(d1.reutilizado === false && d1.huella === "umbral-1",
    "primera vez con una huella: descubrimiento ejecutado y declarado");
  const d2 = conHuella("umbral-1");
  comprobar(d2.reutilizado === true,
    "misma huella dentro de la invocación: descubrimiento reusado y declarado");
  const d3 = conHuella("umbral-2");
  comprobar(d3.reutilizado === false && d3.huella === "umbral-2",
    "huella distinta: se redescubre, nunca se reusa en silencio");
}

// ── 4. Suite contractual BEG-154 sola (sin acreditar proveedores) ──
// Ejercita la suite común sin sonda ni binario: superficie declarada
// extraída de las fuentes, autoprueba sintética (conforme + violante)
// y la mecánica AC2 (un doble jamás pone el real en PASS). Un
// proveedor nuevo se cubre con su observación normalizada, sin
// tocar la suite: aquí se demuestra con un id no registrado.
console.log("unidad suite contractual (superficie + autoprueba, sin sonda):");
{
  const informe = ejecutarSuite({ raiz: ROOT, conSonda: false, autoprueba: true });
  comprobar(informe.resumen.veredicto === "PASS",
    `suite sin sonda en PASS (es ${informe.resumen.veredicto})`);
  comprobar(informe.autoprueba?.veredicto === "PASS",
    "autoprueba sintética conforme/violante cuadra");
  for (const familia of ["decision", "perception", "predict", "voice"]) {
    comprobar(informe.familias[familia].veredicto.contrato_declarado === "PASS",
      `${familia}: contrato declarado en PASS desde las fuentes`);
    comprobar(informe.familias[familia].veredicto.real === "NOT_RUN",
      `${familia}: sin ejercicio real el veredicto real es NOT_RUN, nunca PASS`);
  }
  comprobar(informe.familias.decision.veredicto.doble === "NOT_RUN",
    "decision sin sonda CLI: doble NOT_RUN declarado (su ejercicio es la capa Rust)");
  const superficie = extraerSuperficieContratos(ROOT);
  const { violante } = observacionesSinteticas(superficie);
  const checksViolante = evaluarObservacion("predict", superficie, violante);
  const idsFail = checksViolante.filter((c) => c.estado === "FAIL").map((c) => c.id);
  comprobar(idsFail.includes("candidatos-deducidos") && idsFail.includes("doble-no-es-real")
    && idsFail.includes("coste-doble-no-es-real"),
  `violante detectado en las tres guardas AC2 (hay [${idsFail.join(", ")}])`);
  comprobar(veredictoFamilia(checksViolante, [violante]).real === "NOT_RUN",
    "AC2: ni el violante más listo pone el real en PASS");
  const desconocido = {
    capa: "sintetico", familia: "predict",
    proveedores: [{ id: "nuevo-doble", version: 1, tipo: "doble", base: "predict.nuevo-doble@v1", realEstado: "NOT_RUN" }],
    candidatos: [], abstenciones: [], descartes: [],
    coste: { dobleDeclarado: true, latenciaRealMs: null }, evidenciaRealEjercida: false,
  };
  const checksNuevo = evaluarObservacion("predict", superficie, desconocido);
  comprobar(checksNuevo.some((c) => c.id === "bases-registradas" && c.estado === "FAIL"),
    "proveedor nuevo con base no registrada: FAIL de registro sin tocar la suite");
}

if (fallos > 0) {
  console.log(`comprobar-unidades: ${fallos} comprobación(es) fallida(s)`);
  process.exit(1);
}
console.log("comprobar-unidades: selección, evaluación, ejecución y suite contractual cuadran por separado");
process.exit(0);
