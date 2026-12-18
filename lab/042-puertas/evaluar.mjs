// BEG-115 — EVALUACIÓN: qué significa el resultado de una corrida.
//
// Contrato (entradas/salidas nombradas):
//   Entrada: el PlanNivel de seleccionar.mjs y el CrudoEjecucion de
//   ejecutar.mjs (o un TAP grabado con registros sintéticos: la
//   evaluación no ejecuta nada por sí misma).
//   Salida: el ResultadoNivel del informe { estado, pruebas_*,
//   aprobadas, fallidas, bloqueadas, duracion_ms, costes_pruebas,
//   ficheros, contratos?, descubrimiento, fallo? } con la misma forma
//   que antes de la separación, rama a rama.
// Aquí viven el análisis TAP, la atribución por fichero, el consumo
// de costes contra lo declarado (BEG-106), el veredicto de conteo y
// los informes de coste. El TAP sigue mandando: los costes nunca
// cambian inventario ni veredictos.
import { basename } from "node:path";
import { excedentes, listaCorta } from "./seleccionar.mjs";

export function parsearTap(salida) {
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

// BEG-118: fases del crudo con reserva para crudos sintéticos sin
// medir (comprobar-unidades): el proceso es entonces todo el muro y
// el descubrimiento aplicado sale de infoDescubrimiento.
function fasesDe(crudo) {
  if (crudo.fases) return crudo.fases;
  const desc = crudo.infoDescubrimiento ?? null;
  return {
    contratos_ms: 0, contratos_reutilizado: false,
    descubrimiento_ms: desc?.reutilizado ? 0 : (desc?.duracion_ms ?? 0),
    descubrimiento_reutilizado: desc?.reutilizado ?? false,
    descubrimiento_crudo_ms: desc?.duracion_ms ?? null,
    proceso_ms: crudo.duracion_ms ?? 0,
  };
}

// Convierte un CrudoEjecucion en ResultadoNivel según el PlanNivel.
// Entrada: { plan, crudo }. Sin ejecutar nada: se puede ejercitar
// solo con un TAP grabado (comprobar-unidades.mjs).
export function evaluarNivel({ plan, crudo }) {
  const { nivel, ficheros, planificadas } = plan;
  if (crudo.tipo === "precondicion-fallida") {
    if (crudo.rama === "contratos") {
      return {
        estado: "fallida",
        pruebas_planificadas: planificadas,
        pruebas_ejecutadas: 0,
        aprobadas: 0, fallidas: 0, bloqueadas: 0,
        duracion_ms: crudo.duracion_ms, fases: fasesDe(crudo),
        ficheros: [],
        contratos: crudo.contratos,
        descubrimiento: {
          verificado: false,
          ficheros_comprobados: crudo.ficherosComprobados,
          duracion_ms: null,
          reutilizado: false,
        },
        fallo: crudo.fallo,
      };
    }
    return {
      estado: "fallida",
      pruebas_planificadas: planificadas,
      pruebas_ejecutadas: 0,
      aprobadas: 0, fallidas: 0, bloqueadas: 0,
      duracion_ms: crudo.duracion_ms, fases: fasesDe(crudo),
      costes_pruebas: [],
      ficheros: [],
      descubrimiento: crudo.descubrimiento,
      fallo: crudo.fallo,
    };
  }

  const tap = parsearTap(crudo.salida);
  const aprobadas = tap.aprobadas;
  const fallidasN = tap.fallidasN;
  const ejecutadas = aprobadas + fallidasN;
  const nombresNivel = ficheros.flatMap(([, nombres]) => nombres);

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
  for (const registro of crudo.registrosCoste) {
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
  if (crudo.error) {
    falloReal = { nivel, fichero: null, prueba: null, detalle: `error al lanzar node --test: ${crudo.error.message}` };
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
  } else if (crudo.status !== 0) {
    falloReal = { nivel, fichero: null, prueba: null, detalle: `node --test terminó con código ${crudo.status} sin fallos TAP` };
  }
  return {
    estado: falloReal ? "fallida" : (ejecutadas === planificadas ? "ok" : "fallida"),
    pruebas_planificadas: planificadas,
    pruebas_ejecutadas: ejecutadas,
    aprobadas, fallidas: fallidasN, bloqueadas: 0,
    duracion_ms: crudo.duracion_ms, fases: fasesDe(crudo),
    costes_pruebas: costesPruebas,
    ficheros: detalle,
    ...(crudo.infoContratos ? { contratos: crudo.infoContratos } : {}),
    descubrimiento: crudo.infoDescubrimiento,
    ...(falloReal ? { fallo: falloReal } : {}),
  };
}

// Resultado de un nivel que no se lanzó por host ausente: la
// EVALUACIÓN de «no hay binario» como bloqueada (sin ejecutar nada).
export function nivelBloqueado(nivel, manifiesto, comp, planificadasOverride = null) {
  const n = planificadasOverride ?? manifiesto.niveles[nivel].esperadas;
  return {
    estado: "bloqueada",
    pruebas_planificadas: n,
    pruebas_ejecutadas: 0,
    aprobadas: 0, fallidas: 0, bloqueadas: n,
    duracion_ms: comp.duracion_ms,
    fases: {
      contratos_ms: 0, contratos_reutilizado: false,
      descubrimiento_ms: 0, descubrimiento_reutilizado: false,
      descubrimiento_crudo_ms: null, proceso_ms: 0,
    },
    motivo: `${comp.motivo} — comprobado una vez al inicio; no se lanzó ningún test del nivel. `
      + `Para ejecutar la integración compila el binario («cargo build») o fija BEGIRA_BIN.`,
    costes_pruebas: [],
    ficheros: [],
  };
}

export function nivelNoEjecutado(nivel, manifiesto, motivo) {
  return {
    estado: "no-ejecutada",
    pruebas_planificadas: manifiesto.niveles[nivel].esperadas,
    pruebas_ejecutadas: 0,
    aprobadas: 0, fallidas: 0, bloqueadas: 0,
    duracion_ms: 0, fases: {
      contratos_ms: 0, contratos_reutilizado: false,
      descubrimiento_ms: 0, descubrimiento_reutilizado: false,
      descubrimiento_crudo_ms: null, proceso_ms: 0,
    }, motivo, costes_pruebas: [], ficheros: [],
  };
}

// Pirámide objetivo de la auditoría (BEG-118, sección 7): puros 30 s,
// replay semántico 30 s (sin nivel separado en este runner: ver
// mapa-garantias.md), integración seleccionada 2 min, integración
// completa 5 min, UAT/distribución bajo demanda (sin presupuesto).
// La suma de los tres costes de cada nivel se compara contra el
// objetivo de su fila; el muro se declara aparte porque los ficheros
// corren en paralelo y la suma de cuerpos lo puede superar.
function objetivosPiramide(informe) {
  const seleccion = informe.impacto?.modo === "seleccion";
  const puro = { nivel_piramide: "puros", objetivo_ms: 30000 };
  const integracion = seleccion
    ? { nivel_piramide: "integración seleccionada", objetivo_ms: 120000 }
    : { nivel_piramide: "integración completa", objetivo_ms: 300000 };
  return {
    puro,
    integracion,
    conjunto: {
      nivel_piramide: "conjunto (puro + integración)",
      objetivo_ms: puro.objetivo_ms + integracion.objetivo_ms,
    },
  };
}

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
export function construirCoste(informe, manifiesto) {
  const entradas = [];
  const sumas = {};
  const objetivos = objetivosPiramide(informe);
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
    // BEG-118: tres costes por nivel. Preparación = fases previas al
    // proceso (contratos + descubrimiento aplicado a este nivel; la
    // comprobación del binario, una vez por corrida, se atribuye a
    // integración, el único nivel que la necesita). Ejecución = suma
    // de cuerpos (BEG-106). Espera = muro del proceso menos la suma
    // de cuerpos, acotada a >= 0: recoge carga de módulos, cola del
    // planificador y cierre del proceso. Si la suma de cuerpos supera
    // el muro del proceso, el exceso es solape por paralelismo y se
    // declara aparte (solape_ms); la suma de los tres costes puede
    // superar entonces el muro del nivel en ese exceso.
    const fasesN = n?.fases ?? {};
    const binarioMs = nivel === "integracion"
      ? (informe.binario?.duracion_comprobacion_ms ?? 0)
      : 0;
    const preparacionMs = redondearMs(
      (fasesN.contratos_ms ?? 0) + (fasesN.descubrimiento_ms ?? 0) + binarioMs,
    );
    const ejecucionMs = redondearMs(suma);
    const procesoMs = fasesN.proceso_ms ?? 0;
    const esperaMs = redondearMs(Math.max(0, procesoMs - ejecucionMs));
    const solapeMs = redondearMs(Math.max(0, ejecucionMs - procesoMs));
    sumas[nivel] = {
      suma_ms: ejecucionMs,
      muro_ms: n?.duracion_ms ?? 0,
      presupuesto: objetivos[nivel],
      tres_costes: {
        preparacion_ms: preparacionMs,
        ejecucion_ms: ejecucionMs,
        espera_ms: esperaMs,
        suma_tres_ms: redondearMs(preparacionMs + ejecucionMs + esperaMs),
        proceso_ms: procesoMs,
        solape_ms: solapeMs,
        objetivo_ms: objetivos[nivel].objetivo_ms,
        nivel_piramide: objetivos[nivel].nivel_piramide,
      },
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
    presupuesto: objetivos.conjunto,
    tres_costes: {
      preparacion_ms: redondearMs(sumas.puro.tres_costes.preparacion_ms + sumas.integracion.tres_costes.preparacion_ms),
      ejecucion_ms: redondearMs(sumas.puro.tres_costes.ejecucion_ms + sumas.integracion.tres_costes.ejecucion_ms),
      espera_ms: redondearMs(sumas.puro.tres_costes.espera_ms + sumas.integracion.tres_costes.espera_ms),
      suma_tres_ms: redondearMs(sumas.puro.tres_costes.suma_tres_ms + sumas.integracion.tres_costes.suma_tres_ms),
      proceso_ms: redondearMs(sumas.puro.tres_costes.proceso_ms + sumas.integracion.tres_costes.proceso_ms),
      solape_ms: redondearMs(sumas.puro.tres_costes.solape_ms + sumas.integracion.tres_costes.solape_ms),
      objetivo_ms: objetivos.conjunto.objetivo_ms,
      nivel_piramide: objetivos.conjunto.nivel_piramide,
    },
    planificadas: sumas.puro.planificadas + sumas.integracion.planificadas,
    con_coste: sumas.puro.con_coste + sumas.integracion.con_coste,
    sin_coste: sumas.puro.sin_coste + sumas.integracion.sin_coste,
  };
  return { sumas, ranking };
}

function escaparMd(s) {
  return String(s).replace(/\|/g, "\\|").replace(/\n/g, " ");
}

// BEG-118: veredicto contra el objetivo único de la pirámide de la
// auditoría (no horquillas): cumple si la suma de los tres costes no
// supera el objetivo del nivel.
function veredictoPresupuesto(sumaTresMs, objetivoMs) {
  return sumaTresMs <= objetivoMs ? "cumple" : "supera el objetivo";
}

// Informe Markdown del coste (BEG-106): totales por nivel frente a la
// pirámide, ranking de las pruebas medidas en orden descendente y
// lista de las de coste cero declarado con su motivo.
export function informeMdCoste(informe) {
  const coste = informe.coste;
  const filasTotales = ["puro", "integracion", "conjunto"].map((clave) => {
    const s = coste.sumas[clave];
    const etiqueta = clave === "conjunto" ? "conjunto (puro + integración)" : clave;
    return `| ${etiqueta} | ${s.presupuesto.nivel_piramide} | ${s.suma_ms} | ${s.muro_ms} | ${s.presupuesto.objetivo_ms} | ${veredictoPresupuesto(s.tres_costes.suma_tres_ms, s.presupuesto.objetivo_ms)} | ${s.con_coste}/${s.planificadas} |`;
  });
  const filasTres = ["puro", "integracion", "conjunto"].map((clave) => {
    const t = coste.sumas[clave].tres_costes;
    const etiqueta = clave === "conjunto" ? "conjunto (puro + integración)" : clave;
    return `| ${etiqueta} | ${t.preparacion_ms} | ${t.ejecucion_ms} | ${t.espera_ms} | ${t.suma_tres_ms} | ${coste.sumas[clave].muro_ms} | ${t.solape_ms} | ${t.objetivo_ms} | ${veredictoPresupuesto(t.suma_tres_ms, t.objetivo_ms)} |`;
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
    "# BEG-118 — Coste completo de la suite de puertas (tres costes por nivel)",
    "",
    `Generado en la corrida ${informe.corrida} (${informe.generado_en}) con \`node lab/042-puertas/run-puertas.mjs --coste <ruta>\` (nivel pedido: ${informe.nivel_pedido}).`,
    `Equipo: ${eq.anfitrion}, ${eq.cpu} (${eq.nucleos} núcleos), Node ${eq.node}, ${eq.cargo}.`,
    "",
    eq.declaracion,
    "",
    "Tres costes por nivel (BEG-118): preparación = fases previas al proceso (deriva de contratos en puro + descubrimiento aplicado a ese nivel + comprobación del binario atribuida a integración); ejecución = suma de los cuerpos medidos con `performance.now()` (BEG-106); espera = muro del proceso `node --test` menos la suma de cuerpos, acotada a >= 0 (carga de módulos, cola del planificador y cierre).",
    "Si la suma de cuerpos supera el muro del proceso, el exceso es solape por paralelismo (columna aparte) y la suma de los tres costes supera el muro del nivel en ese exceso: se declara, no se oculta.",
    "La compilación Rust («cargo build») no la paga este runner: se mide aparte (véase BEG-118-VERIFICACION.md) y no entra en la preparación de abajo.",
    "Pirámide objetivo de la auditoría: puros 30 s, replay semántico 30 s (sin nivel separado en este runner), integración seleccionada 2 min, integración completa 5 min, UAT bajo demanda (sin presupuesto).",
    "",
    "## Tres costes por nivel frente a la pirámide objetivo",
    "",
    "| Nivel | Preparación (ms) | Ejecución (ms) | Espera (ms) | Suma tres costes (ms) | Muro del nivel (ms) | Solape (ms) | Objetivo pirámide (ms) | Veredicto |",
    "|---|---|---|---|---|---|---|---|---|",
    ...filasTres,
    "",
    "## Totales por nivel frente a la pirámide (ejecución BEG-106)",
    "",
    "Cada duración del ranking es el tiempo del cuerpo de la prueba medido por el preload `medir-tiempos.mjs`.",
    "La suma de costes individuales no es el muro del nivel: los ficheros corren en paralelo, así que la suma lo puede superar.",
    "",
    "| Nivel | Pirámide | Suma de costes (ms) | Muro del nivel (ms) | Objetivo (ms) | Frente a la suma de tres | Con coste |",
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
