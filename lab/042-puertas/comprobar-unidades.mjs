// BEG-115 — Comprobación propia de las tres unidades separadas.
//
// Ejercita cada responsabilidad por separado, sin componer el runner:
//   1. SELECCIÓN sola: manifiesto + mapa + ficheros tocados explícitos
//      → PlanNivel y omitidas, sin ejecutar ninguna prueba ni git.
//   2. EVALUACIÓN sola: un TAP grabado (sintético) con registros de
//      coste sintéticos → veredictos ok/fallida y conteo, sin
//      ejecutar nada (no se lanza ningún proceso de tests).
//   3. EJECUCIÓN sola: el proceso crudo de UNA prueba real del nivel
//      puro → salida TAP y registro de coste crudos, sin veredicto
//      (eso lo decide la evaluación).
//
// Uso: node lab/042-puertas/comprobar-unidades.mjs
// También accesible desde la puerta: run-puertas.mjs --comprobar-unidades
// Salida 0 si las tres comprobaciones cuadran; 1 si alguna falla.
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  cargarManifiesto, cargarMapaImpacto, planificarNivel,
  resolverFicherosImpacto, seleccionarImpacto,
} from "./seleccionar.mjs";
import { comprobarBinarioUnaVez, ejecutarNivelCrudo } from "./ejecutar.mjs";
import { huellaCorrida, mismaHuella } from "./huella.mjs";
import {
  construirCoste, evaluarNivel, nivelNoEjecutado, parsearTap,
} from "./evaluar.mjs";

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
  comprobar(sel.totales.puro === 53, `puro siempre completo: ${sel.totales.puro}`);
  comprobar(sel.paraInforme.seleccionadas_integracion.length === 7,
    `integracion seleccionadas 7 (son ${sel.paraInforme.seleccionadas_integracion.length})`);
  comprobar(sel.omitidas.length === 12, `omitidas declaradas 12 (son ${sel.omitidas.length})`);
  comprobar(sel.omitidas.every((o) => typeof o.motivo === "string" && o.motivo.length > 0),
    "toda omitida lleva su motivo");
  const planPuro = planificarNivel("puro", manifiesto, sel);
  const planInteg = planificarNivel("integracion", manifiesto, sel);
  comprobar(planPuro.planificadas === 53 && planPuro.subset === null, "PlanNivel puro entero y sin recorte");
  comprobar(planInteg.planificadas === 7, `PlanNivel integracion recortado a 7 (es ${planInteg.planificadas})`);
  // Sin cobertura del mapa → completa, declarado.
  const selCompleta = seleccionarImpacto(manifiesto, mapa, ["fichero-que-no-existe.rs"]);
  comprobar(selCompleta.modo === "completa" && selCompleta.sinCobertura.length === 1,
    "sin cobertura del mapa → modo completa declarado");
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

if (fallos > 0) {
  console.log(`comprobar-unidades: ${fallos} comprobación(es) fallida(s)`);
  process.exit(1);
}
console.log("comprobar-unidades: selección, evaluación y ejecución cuadran por separado");
process.exit(0);
