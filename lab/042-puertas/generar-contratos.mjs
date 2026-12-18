// BEG-111/BEG-117 — Genera la documentación de contratos.
//
// Uso (desde la raíz del repo):
//   node lab/042-puertas/generar-contratos.mjs           escribe docs/contratos.md
//   node lab/042-puertas/generar-contratos.mjs --check   compara lo regenerado
//                                                        con lo commiteado;
//                                                        sale 1 si difiere
//   node lab/042-puertas/generar-contratos.mjs --stdout  imprime sin escribir
//
// BEG-117: las secciones 1 (anfitrión↔extensión) y 3 (JSON wire) se
// generan desde declaraciones explícitas que el producto consume,
// delimitadas con marcadores BEG-117:DECLARATIONS-BEGIN/END en
// src/tabhost.rs (INCOMING_MESSAGES, HOST_RESPONSES, EVENT_KINDS,
// ALLOWED_CAPABILITIES), extension/background.js (HOST_OUTGOING,
// EVENT_KEYS, HOST_RESPONSES_OBSERVED, ALLOWED_CAPABILITIES) y
// src/jsonwire.rs (constantes de cota, WIRE_BOUNDS y el enum Json).
// Este lector solo interpreta esos bloques: renombrar o reformatear
// cualquier función fuera de ellos no altera el documento, y toda
// fila cita la línea de su declaración.
//
// Extracción textual acotada (declarada, no migrada en BEG-117 por
// criterio de presupuesto): los `kind` emitidos desde
// extension/content.js, los tipos internos `begira-*`, los
// sub-objetos JSON de `status` (src/webmcp.rs, src/web_delegate.rs)
// y las declaraciones de wit/analyzer.wit. Ahí no hay una segunda
// fuente que haga cumplir el contrato en el producto: el propio
// texto es la única definición posible. Migrarlos exigiría
// declaraciones también en content.js/webmcp.rs; queda como paso
// siguiente si el coste compensa.
//
// La puerta pura (run-puertas.mjs) ejecuta la misma comparación
// en --nivel puro.
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const DOC_REL = "docs/contratos.md";

const LAB = dirname(fileURLToPath(import.meta.url));
export const ROOT_DEFECTO = join(LAB, "..", "..");

function leer(root, rel) {
  const texto = readFileSync(join(root, rel), "utf8");
  return { rel, texto, lineas: texto.split("\n") };
}

function citar(fichero, linea) {
  return `\`${fichero}:${linea}\``;
}

function celda(s) {
  return String(s).replace(/\|/g, "\\|").replace(/\n/g, " ");
}

function lista(claves) {
  return claves.length ? claves.map((c) => `\`${c}\``).join(", ") : "—";
}

function cadenas(texto) {
  return [...texto.matchAll(/"([^"]*)"/g)].map((m) => m[1]);
}

// Bloque de declaraciones BEG-117 de un fichero: texto entre los
// marcadores y número de línea (1-based) de su primera línea.
function bloqueDeclaraciones(fichero) {
  const ini = fichero.lineas.findIndex((l) => l.includes("BEG-117:DECLARATIONS-BEGIN"));
  const fin = fichero.lineas.findIndex((l) => l.includes("BEG-117:DECLARATIONS-END"));
  if (ini < 0 || fin < 0 || fin <= ini) {
    throw new Error(`BEG-117: faltan los marcadores de declaración en ${fichero.rel}`);
  }
  return {
    texto: fichero.lineas.slice(ini + 1, fin).join("\n"),
    primeraLinea: ini + 2,
  };
}

// Línea (1-based) de un offset dentro del texto del bloque.
function lineaEn(bloque, offset) {
  return bloque.primeraLinea + (bloque.texto.slice(0, offset).match(/\n/g)?.length ?? 0);
}

// Símbolo `fn NAME` más cercano por encima de la línea dada (1-based).
// Solo lo usa la extracción acotada restante (content.js).
function fnEnvolvente(fichero, linea) {
  let nombre = null;
  let lineaFn = null;
  for (let i = 0; i < linea - 1 && i < fichero.lineas.length; i++) {
    const m = fichero.lineas[i].match(/^\s*(?:pub\s+)?(?:async\s+)?fn\s+(\w+)/)
      ?? fichero.lineas[i].match(/^\s*(?:async\s+)?function\s+(\w+)/)
      ?? fichero.lineas[i].match(/^\s*function\s+(\w+)/);
    if (m) { nombre = m[1]; lineaFn = i + 1; }
  }
  return nombre ? { nombre, linea: lineaFn } : null;
}

// ── Declaraciones del anfitrión (src/tabhost.rs) ──────────────────

function declaracionesTabhost(tabhost) {
  const b = bloqueDeclaraciones(tabhost);
  const respConsts = new Map();
  for (const m of b.texto.matchAll(/const\s+(RESP_\w+)\s*:\s*&str\s*=\s*"([^"]*)"/g)) {
    respConsts.set(m[1], m[2]);
  }
  const entrantes = [];
  for (const m of b.texto.matchAll(/tipo:\s*"([^"]*)"\s*,\s*manejador:\s*"([^"]*)"\s*,\s*claves:\s*&\[([^\]]*)\]/g)) {
    entrantes.push({
      tipo: m[1],
      manejador: m[2],
      claves: cadenas(m[3]),
      linea: lineaEn(b, m.index),
    });
  }
  const respuestas = [];
  for (const m of b.texto.matchAll(/\(\s*(RESP_\w+)\s*,\s*"([^"]*)"\s*\)/g)) {
    respuestas.push({
      tipo: respConsts.get(m[1]) ?? m[1],
      constructor: m[2],
      linea: lineaEn(b, m.index),
    });
  }
  const eventos = [];
  for (const m of b.texto.matchAll(/kind:\s*"([^"]*)"\s*,\s*claves:\s*&\[([^\]]*)\]/g)) {
    eventos.push({
      kind: m[1],
      claves: cadenas(m[2]),
      linea: lineaEn(b, m.index),
    });
  }
  const capacidadesRust = [];
  for (const m of b.texto.matchAll(/ALLOWED_CAPABILITIES[^=]*=\s*\[([^\]]*)\]/g)) {
    capacidadesRust.push({ valores: cadenas(m[1]), linea: lineaEn(b, m.index) });
  }
  if (!entrantes.length || !respuestas.length || !eventos.length) {
    throw new Error("BEG-117: el bloque de declaraciones de src/tabhost.rs quedó vacío");
  }
  return { entrantes, respuestas, eventos, capacidadesRust };
}

// ── Declaraciones de la extensión (extension/background.js) ───────

function segmentoVar(bloque, nombre) {
  const ini = bloque.texto.indexOf(`var ${nombre}`);
  if (ini < 0) throw new Error(`BEG-117: falta la declaración ${nombre} en extension/background.js`);
  const fin = bloque.texto.indexOf("};", ini);
  const finArr = bloque.texto.indexOf("];", ini);
  const corte = fin < 0 ? finArr : (finArr < 0 ? fin : Math.min(fin, finArr));
  return { texto: bloque.texto.slice(ini, corte + 2), offset: ini };
}

function declaracionesBackground(background) {
  const b = bloqueDeclaraciones(background);
  const segEventos = segmentoVar(b, "EVENT_KEYS");
  const eventosBackground = [];
  const clavesEvento = new Map();
  for (const m of segEventos.texto.matchAll(/(\w+):\s*\[([^\]]*)\]/g)) {
    const claves = cadenas(m[2]);
    clavesEvento.set(m[1], claves);
    eventosBackground.push({
      contexto: m[1],
      claves,
      linea: lineaEn(b, segEventos.offset + m.index),
    });
  }
  const segOut = segmentoVar(b, "HOST_OUTGOING");
  const alAnfitrion = [];
  for (const m of segOut.texto.matchAll(/(\w+):\s*\{\s*claves:\s*\[([^\]]*)\]\s*,\s*event:\s*(null|EVENT_KEYS\.(\w+))/g)) {
    alAnfitrion.push({
      tipo: m[1],
      claves: cadenas(m[2]),
      clavesEvento: m[4] ? (clavesEvento.get(m[4]) ?? []) : null,
      linea: lineaEn(b, segOut.offset + m.index),
    });
  }
  const segObs = segmentoVar(b, "HOST_RESPONSES_OBSERVED");
  const observadasBackground = [];
  for (const m of segObs.texto.matchAll(/"([^"]*)"/g)) {
    observadasBackground.push({
      tipo: m[1],
      linea: lineaEn(b, segObs.offset + m.index),
    });
  }
  const capacidadesJs = [];
  for (const m of b.texto.matchAll(/ALLOWED_CAPABILITIES\s*=\s*\[([^\]]*)\]/g)) {
    capacidadesJs.push({ valores: cadenas(m[1]), linea: lineaEn(b, m.index) });
  }
  if (!alAnfitrion.length || !eventosBackground.length || !observadasBackground.length) {
    throw new Error("BEG-117: el bloque de declaraciones de extension/background.js quedó vacío");
  }
  return { alAnfitrion, eventosBackground, observadasBackground, capacidadesJs };
}

// ── JSON wire (src/jsonwire.rs): declaración y API ────────────────

function jsonWire(jsonwire) {
  const b = bloqueDeclaraciones(jsonwire);
  const constantes = new Map();
  for (const m of b.texto.matchAll(/pub const\s+(\w+)\s*:\s*[^=;]+=\s*([^;]+);/g)) {
    constantes.set(m[1], { valor: m[2].trim(), linea: lineaEn(b, m.index) });
  }
  const cotas = [];
  for (const m of b.texto.matchAll(/\(\s*"(\w+)"\s*,\s*"(\w+)"\s*\)/g)) {
    const nombre = m[1];
    const valor = nombre === "SURROGATE_RANGE"
      ? `${constantes.get("SURROGATE_MIN")?.valor}..${constantes.get("SURROGATE_MAX")?.valor}`
      : (constantes.get(nombre)?.valor ?? "?");
    cotas.push({
      constante: nombre,
      valor,
      funcion: m[2],
      linea: lineaEn(b, m.index),
    });
  }
  if (!cotas.length) {
    throw new Error("BEG-117: el bloque de declaraciones de src/jsonwire.rs quedó vacío");
  }
  // El enum Json es la declaración del tipo wire: se lee su bloque
  // normalizando espacios (un refmt no cambia el documento).
  const variantes = [];
  const inicioEnum = jsonwire.lineas.findIndex((l) => /pub enum Json/.test(l));
  for (let i = inicioEnum + 1; i < jsonwire.lineas.length; i++) {
    if (/^\}/.test(jsonwire.lineas[i])) break;
    const texto = jsonwire.lineas[i].trim().replace(/\s+/g, " ");
    if (texto) variantes.push({ variante: texto, linea: i + 1 });
  }
  // API pública: firmas `pub fn` normalizadas (espacios y saltos de
  // línea no cambian el documento). Renombrar una función pública
  // sí lo cambia: es un cambio de API.
  const impls = [];
  for (let i = 0; i < jsonwire.lineas.length; i++) {
    const mi = jsonwire.lineas[i].match(/^impl\s+(\w+)\s*\{/);
    if (!mi) continue;
    let finImpl = jsonwire.lineas.length - 1;
    for (let j = i + 1; j < jsonwire.lineas.length; j++) {
      if (/^}/.test(jsonwire.lineas[j])) { finImpl = j; break; }
    }
    impls.push({ tipo: mi[1], desde: i + 1, hasta: finImpl + 1 });
  }
  const api = [];
  for (let i = 0; i < jsonwire.lineas.length; i++) {
    if (/^\s*#\[cfg\(test\)\]/.test(jsonwire.lineas[i])) break;
    const m = jsonwire.lineas[i].match(/^\s*pub fn (\w+)/);
    if (!m) continue;
    const linea = i + 1;
    let trozo = jsonwire.lineas[i];
    while (!trozo.includes("{") && i + 1 < jsonwire.lineas.length) {
      trozo += " " + jsonwire.lineas[++i];
    }
    const firma = trozo.trim().replace(/\{\s*$/, "").replace(/\s+/g, " ");
    const impl = impls.find((x) => linea > x.desde && linea < x.hasta) ?? null;
    api.push({
      simbolo: m[1],
      firma,
      linea,
      dentroDe: impl ? { nombre: `impl ${impl.tipo}`, linea: impl.desde } : null,
    });
  }
  return { variantes, api, cotas };
}

// ── Extracción acotada restante ───────────────────────────────────

function tiposObservados(fichero, regex) {
  const filas = [];
  for (let i = 0; i < fichero.lineas.length; i++) {
    for (const m of fichero.lineas[i].matchAll(regex)) {
      filas.push({ tipo: m[1], linea: i + 1 });
    }
  }
  return filas;
}

function eventosContent(content) {
  const filas = [];
  for (let i = 0; i < content.lineas.length; i++) {
    const m = content.lineas[i].match(/kind:\s*"([^"]+)"/);
    if (!m) continue;
    const env = fnEnvolvente(content, i + 1);
    filas.push({ kind: m[1], simbolo: env, linea: i + 1 });
  }
  return filas;
}

function mensajesInternos(ficheros) {
  const porTipo = new Map();
  for (const f of ficheros) {
    for (let i = 0; i < f.lineas.length; i++) {
      const linea = f.lineas[i];
      const tipos = new Set([
        ...linea.matchAll(/type:\s*"(begira-[^"]+)"/g),
        ...linea.matchAll(/msg\.type\s*===\s*"(begira-[^"]+)"/g),
        ...linea.matchAll(/msg\.type\s*!==\s*"(begira-[^"]+)"/g),
      ]);
      for (const m of tipos) {
        if (!porTipo.has(m[1])) porTipo.set(m[1], []);
        porTipo.get(m[1]).push({ fichero: f.rel, linea: i + 1 });
      }
    }
  }
  return [...porTipo.entries()]
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([tipo, apariciones]) => ({ tipo, apariciones }));
}

// ── WIT (wit/analyzer.wit) — extracción acotada ───────────────────

function declaracionesWit(wit) {
  const filas = [];
  let contenedor = null;
  let recordVigente = null;
  for (let i = 0; i < wit.lineas.length; i++) {
    const t = wit.lineas[i].trim();
    const linea = i + 1;
    if (/^package\s/.test(t)) {
      filas.push({ declaracion: t, simbolo: "paquete", linea });
      continue;
    }
    const mIface = t.match(/^interface\s+(\w+)\s*\{/);
    if (mIface) {
      contenedor = mIface[1];
      filas.push({ declaracion: t, simbolo: "interfaz", linea });
      continue;
    }
    const mWorld = t.match(/^world\s+(\w+)\s*\{/);
    if (mWorld) {
      contenedor = `world ${mWorld[1]}`;
      filas.push({ declaracion: t, simbolo: "mundo", linea });
      continue;
    }
    if (/^\}$/.test(t)) {
      if (recordVigente) recordVigente = null;
      else contenedor = null;
      continue;
    }
    if (!contenedor || t.startsWith("//")) continue;
    const mRecord = t.match(/^record\s+([\w-]+)\s*\{/);
    if (mRecord) {
      recordVigente = mRecord[1];
      filas.push({ declaracion: t, simbolo: `${contenedor}.record`, linea });
      continue;
    }
    const mEnum = t.match(/^enum\s+([\w-]+)\s*\{/);
    if (mEnum) {
      recordVigente = `enum ${mEnum[1]}`;
      filas.push({ declaracion: t, simbolo: `${contenedor}.enum`, linea });
      continue;
    }
    if (recordVigente) {
      filas.push({ declaracion: t, simbolo: `${contenedor}.${recordVigente}`, linea });
      continue;
    }
    if (/^[\w-]+:\s*func\(/.test(t) || /^use\s/.test(t) || /^export\s/.test(t)) {
      filas.push({ declaracion: t, simbolo: contenedor, linea });
    }
  }
  return filas;
}

// ── Generación del documento ──────────────────────────────────────

export function extraerContratos(root) {
  const tabhost = leer(root, "src/tabhost.rs");
  const jsonwire = leer(root, "src/jsonwire.rs");
  const background = leer(root, "extension/background.js");
  const content = leer(root, "extension/content.js");
  const popup = leer(root, "extension/popup.js");
  const wit = leer(root, "wit/analyzer.wit");
  const webmcp = leer(root, "src/webmcp.rs");
  const webDelegate = leer(root, "src/web_delegate.rs");

  const declHost = declaracionesTabhost(tabhost);
  const declBg = declaracionesBackground(background);

  return {
    entrantes: declHost.entrantes,
    respuestas: declHost.respuestas,
    observadasBackground: declBg.observadasBackground,
    alAnfitrion: declBg.alAnfitrion,
    capacidadesRust: declHost.capacidadesRust,
    capacidadesJs: declBg.capacidadesJs,
    eventosTabhost: declHost.eventos,
    eventosBackground: declBg.eventosBackground,
    eventosContent: eventosContent(content),
    internos: mensajesInternos([background, content, popup]),
    json: jsonWire(jsonwire),
    wit: declaracionesWit(wit),
    subObjetosStatus: [
      ...tiposObservados(webmcp, /pub fn (\w+_json|\w+_to_json|to_json)\b/g)
        .map((r) => ({ fichero: webmcp.rel, simbolo: r.tipo, linea: r.linea })),
      ...tiposObservados(webDelegate, /pub fn (\w+_json|to_json)\b/g)
        .map((r) => ({ fichero: webDelegate.rel, simbolo: r.tipo, linea: r.linea })),
    ],
    fuentes: [tabhost, jsonwire, background, content, popup, wit, webmcp, webDelegate],
  };
}

export function generarContratos(root = ROOT_DEFECTO) {
  const c = extraerContratos(root);
  const L = [];
  L.push("# Contratos de Begira — documento generado (BEG-111/BEG-117)", "");
  L.push("<!-- Generado por lab/042-puertas/generar-contratos.mjs. No editar a mano: regenera con `node lab/042-puertas/generar-contratos.mjs`. La puerta pura (`node lab/042-puertas/run-puertas.mjs --nivel puro`) falla si este fichero difiere de lo regenerado desde las fuentes. -->", "");
  L.push("Cada fila cita su declaración o fuente. Las secciones 1 y 3 nacen de las declaraciones explícitas BEG-117 que el producto consume (bloques `BEG-117:DECLARATIONS` en `src/tabhost.rs`, `extension/background.js` y `src/jsonwire.rs`): renombrar o reformatear una función fuera de esos bloques no altera este documento. Los `kind` emitidos desde `extension/content.js`, los internos `begira-*`, los sub-objetos `status` y el WIT se siguen extrayendo del texto (extracción acotada declarada en el generador).", "");
  L.push("## Recuentos", "");
  L.push("| Sección | Filas |", "|---|---|");
  L.push(`| Mensajes al anfitrión despachados por \`TabHostState::handle_message\` | ${c.entrantes.length} |`);
  L.push(`| Respuestas del anfitrión declaradas | ${c.respuestas.length} |`);
  L.push(`| Tipos de respuesta observados en \`extension/background.js\` | ${c.observadasBackground.length} |`);
  L.push(`| Mensajes extensión→anfitrión declarados en \`extension/background.js\` | ${c.alAnfitrion.length} |`);
  L.push(`| \`kind\` de evento en \`validate_event\` (\`src/tabhost.rs\`) | ${c.eventosTabhost.length} |`);
  L.push(`| Listas de claves \`EVENT_KEYS\` en \`extension/background.js\` | ${c.eventosBackground.length} |`);
  L.push(`| \`kind\` emitidos desde \`extension/content.js\` | ${c.eventosContent.length} |`);
  L.push(`| Tipos internos \`begira-*\` de la extensión | ${c.internos.length} |`);
  L.push(`| Variantes de \`Json\` (\`src/jsonwire.rs\`) | ${c.json.variantes.length} |`);
  L.push(`| Funciones públicas del JSON wire | ${c.json.api.length} |`);
  L.push(`| Cotas declaradas del JSON wire | ${c.json.cotas.length} |`);
  L.push(`| Declaraciones WIT (\`wit/analyzer.wit\`) | ${c.wit.length} |`);
  L.push("");
  return { texto: `${L.join("\n")}\n${secciones(c)}`, datos: c };
}

function secciones(c) {
  const L = [];
  L.push("## 1. Anfitrión↔extensión: mensajes que despacha el anfitrión", "");
  L.push("Fuente: la tabla declarada `INCOMING_MESSAGES` en `src/tabhost.rs` (bloque BEG-117), consumida por el despacho de `TabHostState::handle_message`: sin fila no hay mensaje, y las claves son las cerradas de su fila. El manejador es la etiqueta declarada, no el nombre de la función en el texto.", "");
  L.push("| `type` entrante | Manejador declarado | Claves permitidas | Fuente de la declaración |", "|---|---|---|---|");
  for (const f of c.entrantes) {
    L.push(`| \`${celda(f.tipo)}\` | \`${celda(f.manejador)}\` | ${lista(f.claves)} | ${citar("src/tabhost.rs", f.linea)} |`);
  }
  L.push("", "### Respuestas del anfitrión", "");
  L.push("Fuente: la tabla declarada `HOST_RESPONSES` con las constantes `RESP_*` en `src/tabhost.rs` (bloque BEG-117); los `format!` que construyen cada respuesta usan esas constantes.", "");
  L.push("| `type` de respuesta | Constructor declarado | Fuente de la declaración |", "|---|---|---|");
  for (const f of c.respuestas) {
    L.push(`| \`${celda(f.tipo)}\` | \`${celda(f.constructor)}\` | ${citar("src/tabhost.rs", f.linea)} |`);
  }
  L.push("", "### Tipos de respuesta que la extensión observa", "");
  L.push("Fuente: la declaración `HOST_RESPONSES_OBSERVED` en `extension/background.js` (bloque BEG-117), consultada por el listener del puerto nativo.", "");
  L.push("| `type` observado | Fuente de la declaración |", "|---|");
  for (const f of c.observadasBackground) {
    L.push(`| \`${celda(f.tipo)}\` | ${citar("extension/background.js", f.linea)} |`);
  }
  L.push("", "### Mensajes que la extensión envía al anfitrión", "");
  L.push("Fuente: la declaración `HOST_OUTGOING` en `extension/background.js` (bloque BEG-117), hecha cumplir por `postToHost` para todo mensaje saliente.", "");
  L.push("| `type` enviado | Claves de primer nivel | Claves de `event` | Fuente de la declaración |", "|---|---|---|---|");
  for (const f of c.alAnfitrion) {
    L.push(`| \`${celda(f.tipo)}\` | ${lista(f.claves)} | ${f.clavesEvento ? lista(f.clavesEvento) : "—"} | ${citar("extension/background.js", f.linea)} |`);
  }
  L.push("", "### Capacidades cerradas", "");
  for (const f of c.capacidadesRust) {
    L.push(`- Rust (\`ALLOWED_CAPABILITIES\`): ${lista(f.valores)} — ${citar("src/tabhost.rs", f.linea)}`);
  }
  for (const f of c.capacidadesJs) {
    L.push(`- Extensión (\`ALLOWED_CAPABILITIES\`): ${lista(f.valores)} — ${citar("extension/background.js", f.linea)}`);
  }
  L.push("", "### Sub-objetos JSON de la respuesta `status`", "");
  L.push("Fuente: funciones públicas `*_json`/`to_json` de los módulos que construyen los sub-objetos inyectados en la respuesta `status`/`delegate-status` de `src/tabhost.rs` (extracción acotada BEG-117).", "");
  L.push("| Símbolo | Fuente |", "|---|");
  for (const f of c.subObjetosStatus) {
    L.push(`| \`${celda(f.simbolo)}\` | ${citar(f.fichero, f.linea)} |`);
  }
  L.push("", "### Lista cerrada de eventos (`change.event`)", "");
  L.push("Fuentes: las declaraciones `EVENT_KINDS` en `src/tabhost.rs` y `EVENT_KEYS` en `extension/background.js` (bloques BEG-117), consumidas por `validate_event` y `validateEvent`. `webmcp` declara sin claves en el anfitrión porque las suyas las hace cumplir `webmcp::parse_snapshot`. Los `kind` emitidos desde el contenido sí se extraen del texto (extracción acotada BEG-117).", "");
  L.push("| `kind` (anfitrión) | Claves en `validate_event` | Claves en `validateEvent` (contexto) | Fuente anfitrión | Fuente extensión |", "|---|---|---|---|---|");
  const porKindBg = new Map();
  for (const f of c.eventosBackground) {
    if (!porKindBg.has(f.contexto)) porKindBg.set(f.contexto, []);
    porKindBg.get(f.contexto).push(f);
  }
  for (const f of c.eventosTabhost) {
    const espejos = porKindBg.get(f.kind) ?? [];
    const cellEspejo = espejos.length
      ? espejos.map((e) => `${lista(e.claves)} (${citar("extension/background.js", e.linea)})`).join("; ")
      : "—";
    L.push(`| \`${celda(f.kind)}\` | ${f.claves.length ? lista(f.claves) : "—"} | ${cellEspejo} | ${citar("src/tabhost.rs", f.linea)} | ${espejos[0] ? citar("extension/background.js", espejos[0].linea) : "—"} |`);
  }
  const kindsExtra = [...porKindBg.keys()].filter(
    (k) => !c.eventosTabhost.some((e) => e.kind === k),
  );
  for (const k of kindsExtra) {
    for (const e of porKindBg.get(k)) {
      L.push(`| \`${celda(k)}\` | — (sin entrada en \`EVENT_KINDS\`) | ${lista(e.claves)} | — | ${citar("extension/background.js", e.linea)} |`);
    }
  }
  L.push("", "#### `kind` emitidos desde el contenido", "");
  L.push("| `kind` emitido | Función emisora | Fuente |", "|---|---|---|");
  for (const f of c.eventosContent) {
    L.push(`| \`${celda(f.kind)}\` | \`${celda(f.simbolo?.nombre ?? "?")}\` | ${citar("extension/content.js", f.linea)} |`);
  }
  return `${L.join("\n")}\n${secciones2(c)}`;
}

function secciones2(c) {
  const L = [];
  L.push("", "## 2. Mensajes internos de la extensión (`begira-*`)", "");
  L.push("Fuente: literales `type: \"begira-…\"` y comparaciones `msg.type ===/!== \"begira-…\"` en `extension/background.js`, `extension/content.js` y `extension/popup.js` (extracción acotada BEG-117).", "");
  L.push("| `type` | Apariciones (fichero:línea) |", "|---|");
  for (const f of c.internos) {
    const aps = f.apariciones.map((a) => citar(a.fichero, a.linea)).join(", ");
    L.push(`| \`${celda(f.tipo)}\` | ${aps} |`);
  }
  L.push("", "## 3. JSON wire (`src/jsonwire.rs`)", "");
  L.push("### Variantes de `Json`", "");
  L.push("Fuente: el bloque `pub enum Json` de `src/jsonwire.rs`, declaración del tipo del wire (espacios normalizados).", "");
  L.push("| Variante | Fuente |", "|---|");
  for (const f of c.json.variantes) {
    L.push(`| \`${celda(f.variante)}\` | ${citar("src/jsonwire.rs", f.linea)} |`);
  }
  L.push("", "### API pública", "");
  L.push("Fuente: firmas `pub fn …` de `src/jsonwire.rs` (normalizadas: espacios y saltos de línea no cambian el documento; renombrar una función pública sí, porque es un cambio de API).", "");
  L.push("| Símbolo | Firma | Fuente |", "|---|---|---|");
  for (const f of c.json.api) {
    const donde = f.dentroDe ? ` (impl en \`${celda(f.dentroDe.nombre)}\` ${citar("src/jsonwire.rs", f.dentroDe.linea)})` : "";
    L.push(`| \`${celda(f.simbolo)}\` | \`${celda(f.firma)}\` | ${citar("src/jsonwire.rs", f.linea)}${donde} |`);
  }
  L.push("", "### Cotas declaradas del wire", "");
  L.push("Fuente: las constantes de cota del bloque BEG-117 de `src/jsonwire.rs`, aplicadas por el parser y el renderizador; cada fila cita la línea de `WIRE_BOUNDS`.", "");
  L.push("| Cota | Valor | Función declarada | Fuente de la declaración |", "|---|---|---|---|");
  for (const f of c.json.cotas) {
    L.push(`| \`${celda(f.constante)}\` | \`${celda(f.valor)}\` | \`${celda(f.funcion)}\` | ${citar("src/jsonwire.rs", f.linea)} |`);
  }
  L.push("", "## 4. Contrato WIT del analizador (`wit/analyzer.wit`)", "");
  L.push("Fuente: declaraciones del fichero WIT (paquete, interfaces, records, enums, funciones y mundo), en orden de aparición (extracción acotada BEG-117).", "");
  L.push("| Declaración | Contenedor | Fuente |", "|---|---|---|");
  for (const f of c.wit) {
    L.push(`| \`${celda(f.declaracion)}\` | \`${celda(f.simbolo)}\` | ${citar("wit/analyzer.wit", f.linea)} |`);
  }
  L.push("");
  return `${L.join("\n")}\n`;
}

// ── CLI ───────────────────────────────────────────────────────────

export function diferencias(esperado, encontrado) {
  const a = esperado.split("\n");
  const b = encontrado.split("\n");
  const L = [];
  const max = Math.max(a.length, b.length);
  for (let i = 0; i < max && L.length < 40; i++) {
    if (a[i] !== b[i]) {
      L.push(`línea ${i + 1}:`);
      L.push(`  regenerado: ${a[i] ?? "(ausente)"}`);
      L.push(`  commiteado: ${b[i] ?? "(ausente)"}`);
    }
  }
  return L;
}

function main() {
  const args = process.argv.slice(2);
  const { texto, datos } = generarContratos(ROOT_DEFECTO);
  const destino = join(ROOT_DEFECTO, DOC_REL);
  if (args.includes("--stdout")) {
    process.stdout.write(texto);
    return;
  }
  if (args.includes("--check")) {
    if (!existsSync(destino)) {
      console.error(`BEG-117: falta el documento commiteado ${DOC_REL}; regenera con «node lab/042-puertas/generar-contratos.mjs».`);
      process.exit(1);
    }
    const commiteado = readFileSync(destino, "utf8");
    if (commiteado !== texto) {
      console.error(`BEG-117: ${DOC_REL} difiere de lo regenerado desde las fuentes (deriva de contratos).`);
      for (const l of diferencias(texto, commiteado)) console.error(l);
      console.error("Regenera con «node lab/042-puertas/generar-contratos.mjs» y commitea el resultado si el cambio de contrato es intencionado.");
      process.exit(1);
    }
    console.log(
      `BEG-117: ${DOC_REL} al día (${datos.entrantes.length} mensajes entrantes, `
      + `${datos.respuestas.length} respuestas, ${datos.json.api.length} funciones del JSON wire, `
      + `${datos.wit.length} declaraciones WIT).`,
    );
    return;
  }
  writeFileSync(destino, texto);
  console.log(`BEG-117: escrito ${DOC_REL} (${texto.length} bytes).`);
}

const esPrincipal = process.argv[1]
  && resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (esPrincipal) main();
