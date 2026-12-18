// BEG-115 — SELECCIÓN: qué pruebas corren.
//
// Contrato (entradas/salidas nombradas):
//   Entradas: el manifiesto extension/tests/puertas.json, el mapa de
//   impacto versionado mapa-impacto.json, los ficheros tocados
//   (explícitos vía --ficheros, o resueltos con «git diff --name-only»
//   más el estado de trabajo: ver BEG-116 abajo) y, opcionalmente, el
//   inventario ejercido vigente para comprobar la completitud.
//   Salidas: una SelecciónImpacto { modo, tocados, sinCobertura,
//   huecosMapa, tocadosFueraCobertura, vacioMotivo, porFichero,
//   omitidas, subsetPorFichero, totales, paraInforme } y, por nivel,
//   un PlanNivel { nivel, ficheros, planificadas, subset }
//   (planificarNivel): los ficheros y nombres exactos que la EJECUCIÓN
//   debe lanzar. La puerta pura siempre va completa (es la red); de
//   integración solo corren las mapeadas para los ficheros tocados, y
//   si algún fichero tocado no tiene cobertura del mapa, el modo es
//   «completa» (suite entera) con la ausencia declarada —nunca omisión
//   silenciosa—.
//
// Este módulo no ejecuta ninguna prueba ni lanza procesos de tests:
// «git diff»/«git status»/«git ls-files» solo se invocan si se les
// pide resolverlos. Se puede ejercitar solo (p. ej.
// comprobar-unidades.mjs o --solo-seleccion). Sin modo impacto no se
// lee el mapa, ni el inventario, ni cambia nada aguas arriba.
//
// Selección conservadora ante lo desconocido (BEG-116, hallazgo H07):
//   - AC1: con --diff, lo no rastreado o modificado sin commitear del
//     árbol de trabajo también cuenta como tocado («git diff» solo no
//     lo ve). Si no está en el mapa ni declarado fuera: suite completa.
//   - AC2: la completitud del mapa se comprueba contra el inventario
//     ejercido vigente (git ls-files sobre src/, extension/, wit/,
//     docs/contratos.md y lab/042-puertas/): cada fichero ejercido
//     debe estar mapeado o declarado en «fuera_cobertura» con motivo.
//     Un hueco —incluida una entrada válida del mapa a la que le falta
//     un fichero ejercido— fuerza la suite completa, declarado. La
//     corrección arista a arista la sigue validando cargarMapaImpacto.
//   - AC3: ninguna selección vacía silenciosa. Si en modo «seleccion»
//     no corre ninguna prueba de integración, el motivo (sin tocados,
//     solo fuera de cobertura declarados o entradas vacías declaradas)
//     queda en `vacioMotivo` y se imprime ANTES de ejecutar; la puerta
//     pura corre siempre completa en cualquier caso.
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

// Ficheros del estado de trabajo sin commitear «git status
// --porcelain=v1 -z --untracked-files=all» (BEG-116 AC1): lo no
// rastreado («??»), lo modificado o preparado según HEAD y los
// orígenes/destinos de renombres. «git diff --name-only <ref>» no ve
// lo no rastreado (ni lo preparado si <ref> no es HEAD), así que sin
// este añadido un fichero nuevo sin commitear podía no seleccionar
// nada y parecer «sin impacto». En modo -z cada entrada es
// «XY <ruta>\0» y un renombre/copia añade el token de origen a
// continuación; ambos se incluyen (conservador). Cualquier error es
// excepción en voz alta. Salida: rutas del repo, en orden de estado.
export function ficherosDelEstadoDeTrabajo(cwd) {
  const r = spawnSync("git", ["status", "--porcelain=v1", "-z", "--untracked-files=all"], {
    cwd, encoding: "utf8", timeout: 60000,
  });
  if (r.error) {
    throw new Error(`no se pudo lanzar git status: ${r.error.message}`);
  }
  if (r.status !== 0) {
    throw new Error(`git status terminó con código ${r.status}: ${(r.stderr ?? "").trim().slice(0, 300)}`);
  }
  const rutas = [];
  const tokens = r.stdout.split("\0");
  for (let i = 0; i < tokens.length; i++) {
    const tok = tokens[i];
    if (!tok || tok.length < 4) continue;
    const xy = tok.slice(0, 2);
    rutas.push(tok.slice(3));
    if (xy.includes("R") || xy.includes("C")) {
      const origen = tokens[i + 1];
      if (origen) { rutas.push(origen); i += 1; }
    }
  }
  return rutas;
}

// Ficheros tocados: unión de --ficheros (explícitos), --diff («git
// diff --name-only <arg>») y, solo con --diff, el estado de trabajo
// sin commitear (BEG-116 AC1). Con --ficheros solos no se invoca git:
// la lista explícita manda tal cual. Cualquier error es excepción en
// voz alta: en modo impacto nunca se aprueba por omisión silenciosa.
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
    // BEG-116 AC1: lo no rastreado o sin commitear según HEAD también
    // cuenta (el diff contra <ref> no lo ve todo). Un error aquí es
    // excepción: nunca se sigue con la lista parcial en silencio.
    for (const f of ficherosDelEstadoDeTrabajo(cwd)) añadir(f);
  }
  return tocados;
}

// Carga y valida el mapa contra el manifiesto: toda prueba citada
// debe existir en el manifiesto (corrección). BEG-116 AC2: lee además
// «fuera_cobertura» (fichero → motivo no vacío), sin solape con
// «ficheros»; la completitud contra el inventario se comprueba aparte
// porque necesita el inventario vigente. Entrada: { manifiesto,
// rutaMapa }. Salida: { doc, nivelPorClave, fueraCobertura } donde
// nivelPorClave es «fichero::nombre» → nivel y fueraCobertura es
// ruta → motivo.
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
  // BEG-116 AC2: «fuera_cobertura» declara ficheros ejercidos que el
  // mapa no cubre, cada uno con su motivo. Sin solape con «ficheros»:
  // un fichero está mapeado, declarado fuera o es un hueco (y el
  // hueco fuerza la suite completa en seleccionarImpacto).
  const fueraCobertura = new Map();
  const fueraCrudo = doc.fuera_cobertura ?? {};
  if (!fueraCrudo || typeof fueraCrudo !== "object" || Array.isArray(fueraCrudo)) {
    throw new Error("mapa de impacto: «fuera_cobertura» debe ser un objeto ruta → motivo");
  }
  for (const [fichero, motivo] of Object.entries(fueraCrudo)) {
    if (typeof motivo !== "string" || motivo.trim().length === 0) {
      throw new Error(`mapa de impacto: la declaración fuera de cobertura de ${fichero} no trae un motivo no vacío`);
    }
    if (fichero in doc.ficheros) {
      throw new Error(`mapa de impacto: ${fichero} está a la vez en «ficheros» y en «fuera_cobertura»; elige una declaración`);
    }
    fueraCobertura.set(fichero, motivo);
  }
  return { doc, nivelPorClave, fueraCobertura };
}

// Inventario ejercido vigente (BEG-116 AC2): los ficheros que la suite
// de puertas o el propio mecanismo de selección ejercen/consumen.
// Hoy: fuentes del binario y de la extensión (src/, extension/),
// contrato WIT (wit/), el documento derivado verificado
// (docs/contratos.md) y el runner (lab/042-puertas/). Un fichero nuevo
// bajo estos prefijos que nadie mapea ni declara fuera es un hueco del
// mapa, no un «sin impacto»: fuerza la suite completa, declarado.
export const INVENTARIO_EJERCIDO = {
  prefijos: ["src/", "extension/", "wit/", "lab/042-puertas/"],
  exactos: ["docs/contratos.md"],
};

// Inventario vigente con «git ls-files --cached --others
// --exclude-standard» acotado al alcance ejercido: versionados más
// no rastreados no ignorados, en orden de git. Filtrado también aquí
// por prefijo/exacto, por si git devolviera rutas fuera del alcance.
// Cualquier error es excepción en voz alta (nunca inventario vacío
// aprobado). Entrada: cwd. Salida: lista de rutas del repo.
export function inventarioVigente(cwd) {
  const { prefijos, exactos } = INVENTARIO_EJERCIDO;
  const r = spawnSync("git", [
    "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--",
    ...prefijos, ...exactos,
  ], { cwd, encoding: "utf8", timeout: 60000 });
  if (r.error) {
    throw new Error(`no se pudo lanzar git ls-files: ${r.error.message}`);
  }
  if (r.status !== 0) {
    throw new Error(`git ls-files terminó con código ${r.status}: ${(r.stderr ?? "").trim().slice(0, 300)}`);
  }
  const enAlcance = (f) => exactos.includes(f) || prefijos.some((p) => f.startsWith(p));
  return r.stdout.split("\0").filter((f) => f && enAlcance(f));
}

// Completitud del mapa contra el inventario vigente (BEG-116 AC2):
// cada fichero ejercido debe estar en «ficheros» o en
// «fuera_cobertura» con motivo. Entrada: mapa (de cargarMapaImpacto) e
// inventario (de inventarioVigente o lista equivalente). Salida:
// { huecos } en orden de inventario. Una declaración fuera de
// cobertura cuyo fichero ya no está en el inventario es deriva de la
// declaración: excepción en voz alta, como una cita inexistente.
export function comprobarCompletitudMapa(mapa, inventario) {
  const fuera = mapa.fueraCobertura ?? new Map();
  const enInventario = new Set(inventario);
  const obsoletos = [...fuera.keys()].filter((f) => !enInventario.has(f));
  if (obsoletos.length > 0) {
    throw new Error(
      "mapa de impacto: «fuera_cobertura» declara ficheros ausentes "
      + `del inventario vigente: ${listaCorta(obsoletos)}; retira la declaración o restaura el fichero`,
    );
  }
  const huecos = inventario.filter(
    (f) => !(f in mapa.doc.ficheros) && !fuera.has(f),
  );
  return { huecos };
}

// Selección: la puerta pura siempre completa (red); de integración,
// la unión de lo mapeado para los ficheros tocados. Sin cobertura del
// mapa para algún fichero tocado, o con huecos de completitud del
// mapa contra el inventario (BEG-116 AC2), → «completa» (suite
// entera), con la ausencia o el hueco declarados. Un tocado declarado
// en «fuera_cobertura» no fuerza la completa: selecciona vacío por
// declaración, con su motivo. Las omitidas solo existen en modo
// «seleccion».
// Entrada: manifiesto, mapa (de cargarMapaImpacto), tocados y, si se
// pasa, el inventario ejercido vigente. Salida: SelecciónImpacto.
export function seleccionarImpacto(manifiesto, mapa, tocados, inventario = null) {
  const fuera = mapa.fueraCobertura ?? new Map();
  const { huecos } = inventario
    ? comprobarCompletitudMapa(mapa, inventario)
    : { huecos: [] };
  const tocadosFueraCobertura = tocados
    .filter((f) => fuera.has(f))
    .map((f) => ({ fichero: f, motivo: fuera.get(f) }));
  const sinCobertura = tocados.filter(
    (f) => !(f in mapa.doc.ficheros) && !fuera.has(f),
  );
  const modo = sinCobertura.length > 0 || huecos.length > 0 ? "completa" : "seleccion";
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
  // BEG-116 AC3: en modo «seleccion» con cero pruebas de integración,
  // el vacío lleva su motivo según la causa — nunca silencio. Las
  // causas por hueco no llegan aquí: hueco o sin cobertura ya es
  // «completa», no vacío. Puede ser «sin tocados», solo fuera de
  // cobertura declarados, entradas vacías declaradas, o mezcla.
  let vacioMotivo = null;
  if (modo === "seleccion" && seleccionadasIntegracion.length === 0) {
    const causas = [];
    if (tocados.length === 0) {
      causas.push("sin ficheros tocados (diff y estado de trabajo vacíos)");
    }
    if (tocadosFueraCobertura.length > 0) {
      causas.push(
        `solo ficheros fuera de cobertura declarados: [${tocadosFueraCobertura.map((f) => f.fichero).join(", ")}]`,
      );
    }
    const entradasVacias = tocados.filter(
      (f) => f in mapa.doc.ficheros && (mapa.doc.ficheros[f].pruebas ?? []).length === 0,
    );
    if (entradasVacias.length > 0) {
      causas.push(`entradas vacías declaradas en el mapa: [${entradasVacias.join(", ")}]`);
    }
    vacioMotivo = causas.length > 0
      ? causas.join("; ")
      : "ninguna prueba de integración mapeada para los ficheros tocados";
  }
  return {
    modo, tocados, sinCobertura, huecosMapa: huecos, tocadosFueraCobertura,
    vacioMotivo, porFichero, omitidas, subsetPorFichero,
    totales: {
      puro: manifiesto.niveles.puro.esperadas,
      integracion: manifiesto.niveles.integracion.esperadas,
    },
    paraInforme: {
      modo,
      mapa: MAPA_IMPACTO_REL,
      ficheros_tocados: tocados,
      sin_cobertura: sinCobertura,
      huecos_mapa: huecos,
      fuera_cobertura_tocados: tocadosFueraCobertura,
      vacio_motivo: vacioMotivo,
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
  if (sel.huecosMapa?.length > 0) {
    console.log(
      `  impacto BEG-116 AC2: huecos de completitud del mapa contra el inventario ejercido: [${sel.huecosMapa.join(", ")}] `
      + "-> se ejecuta la suite completa",
    );
  }
  for (const f of sel.tocadosFueraCobertura ?? []) {
    console.log(
      `  impacto BEG-116 AC2: fuera de cobertura declarado: fichero=${f.fichero} motivo=${f.motivo}`,
    );
  }
  if (sel.vacioMotivo) {
    console.log(
      `  impacto BEG-116 AC3: selección de integración vacía, motivo declarado: ${sel.vacioMotivo}; `
      + "la puerta pura se ejecuta siempre completa",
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
