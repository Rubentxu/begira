// BEG-115 — SELECCIÓN: qué pruebas corren.
//
// Contrato (entradas/salidas nombradas):
//   Entradas: el manifiesto extension/tests/puertas.json, el mapa de
//   impacto versionado mapa-impacto.json y los ficheros tocados
//   (explícitos vía --ficheros o resueltos con «git diff --name-only»).
//   Salidas: una SelecciónImpacto { modo, tocados, sinCobertura,
//   porFichero, omitidas, subsetPorFichero, totales, paraInforme } y,
//   por nivel, un PlanNivel { nivel, ficheros, planificadas, subset }
//   (planificarNivel): los ficheros y nombres exactos que la EJECUCIÓN
//   debe lanzar. La puerta pura siempre va completa (es la red); de
//   integración solo corren las mapeadas para los ficheros tocados, y
//   si algún fichero tocado no tiene cobertura del mapa, el modo es
//   «completa» (suite entera) con la ausencia declarada —nunca omisión
//   silenciosa—.
//
// Este módulo no ejecuta ninguna prueba ni lanza procesos de tests:
// «git diff» solo se invoca si se le pide resolver el diff. Se puede
// ejercitar solo (p. ej. comprobar-unidades.mjs o --solo-seleccion).
// Sin modo impacto no se lee el mapa ni cambia nada aguas arriba.
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";

export const MAPA_IMPACTO_REL = "lab/042-puertas/mapa-impacto.json";

// ── Manifiesto: la lista declarada de pruebas ──────────────────────
// Es la entrada de las tres responsabilidades; sus operaciones de
// conjunto (unión por fichero, excedentes) viven aquí porque definen
// «qué existe», no cómo correrlo ni qué significa el resultado.

export function cargarManifiesto(rutaManifiesto) {
  const m = JSON.parse(readFileSync(rutaManifiesto, "utf8"));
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

// Unión puro+integración declarada por fichero, en orden de manifiesto.
export function nombresDeclaradosPorFichero(manifiesto) {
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
export function excedentes(valores, referencia) {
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

export function listaCorta(valores) {
  const visibles = valores.slice(0, 10).map((v) => JSON.stringify(v));
  const resto = valores.length > 10 ? `, …y ${valores.length - 10} más` : "";
  return `[${visibles.join(", ")}${resto}]`;
}

// ── Selección por impacto (BEG-110) ─────────────────────────────────
// Mapa versionado fichero→pruebas junto a este runner. Solo se usa en
// modo impacto; sin --diff/--ficheros ni se lee.

// Ficheros tocados: unión de --ficheros (explícitos) y --diff («git
// diff --name-only <arg>»). Cualquier error es excepción en voz alta:
// en modo impacto nunca se aprueba por omisión silenciosa.
// Entrada: { diff, ficheros, cwd } (valores ya leídos de la CLI).
// Salida: lista de rutas del repo, sin duplicados, en orden de aparición.
export function resolverFicherosImpacto({ diff = null, ficheros = null, cwd }) {
  const tocados = [];
  const vistos = new Set();
  const añadir = (f) => {
    if (f && !vistos.has(f)) { vistos.add(f); tocados.push(f); }
  };
  if (ficheros !== null) {
    for (const trozo of ficheros.split(",")) {
      const f = trozo.trim();
      if (!f) continue;
      if (f.startsWith("-") || f.startsWith("/") || f.split("/").includes("..")) {
        throw new Error(`fichero inválido en --ficheros: ${JSON.stringify(f)} (rutas relativas del repo, sin «..»)`);
      }
      añadir(f);
    }
  }
  if (diff !== null) {
    if (diff.startsWith("-")) {
      throw new Error(`argumento --diff inválido: ${JSON.stringify(diff)}`);
    }
    const r = spawnSync("git", ["diff", "--name-only", diff], {
      cwd, encoding: "utf8", timeout: 60000,
    });
    if (r.error) {
      throw new Error(`no se pudo lanzar git diff --name-only ${diff}: ${r.error.message}`);
    }
    if (r.status !== 0) {
      throw new Error(`git diff --name-only ${diff} terminó con código ${r.status}: ${(r.stderr ?? "").trim().slice(0, 300)}`);
    }
    for (const linea of r.stdout.split("\n")) añadir(linea.trim());
  }
  return tocados;
}

// Carga y valida el mapa contra el manifiesto: toda prueba citada
// debe existir en el manifiesto. Entrada: { manifiesto, rutaMapa }.
// Salida: { doc, nivelPorClave } (clave «fichero::nombre» → nivel).
export function cargarMapaImpacto(manifiesto, rutaMapa) {
  let doc;
  try {
    doc = JSON.parse(readFileSync(rutaMapa, "utf8"));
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
// Entrada: { manifiesto, mapa, tocados }. Salida: SelecciónImpacto.
export function seleccionarImpacto(manifiesto, mapa, tocados) {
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

// Plan de un nivel: el contrato entre SELECCIÓN y EJECUCIÓN.
// Entrada: nivel, manifiesto y la SelecciónImpacto (o null sin impacto).
// Salida: PlanNivel { nivel, ficheros, planificadas, subset } donde
// `ficheros` es [[fichero, nombres…]] ya recortado si aplica, y
// `planificadas` el total a ejecutar en ese nivel. El nivel puro
// nunca se recorta (subset null): es la red.
export function planificarNivel(nivel, manifiesto, seleccion = null) {
  const subset = nivel === "integracion" && seleccion?.modo === "seleccion"
    ? seleccion.subsetPorFichero
    : null;
  const ficherosDeclarados = Object.entries(manifiesto.niveles[nivel].ficheros);
  const ficheros = subset
    ? ficherosDeclarados.map(([f, nombres]) => [f, nombres.filter((n) => subset.get(f)?.has(n))])
    : ficherosDeclarados;
  const planificadas = subset
    ? ficheros.reduce((acc, [, nombres]) => acc + nombres.length, 0)
    : manifiesto.niveles[nivel].esperadas;
  return { nivel, ficheros, planificadas, subset };
}

export function imprimirImpacto(sel) {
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
