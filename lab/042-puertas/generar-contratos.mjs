// BEG-111 — Genera la documentación de contratos desde las fuentes.
//
// Uso (desde la raíz del repo):
//   node lab/042-puertas/generar-contratos.mjs           escribe docs/contratos.md
//   node lab/042-puertas/generar-contratos.mjs --check   compara lo regenerado
//                                                        con lo commiteado;
//                                                        sale 1 si difiere
//   node lab/042-puertas/generar-contratos.mjs --stdout  imprime sin escribir
//
// Extrae (sin documentar nada a mano en el texto generado) los
// mensajes anfitrión↔extensión de src/tabhost.rs y extension/
// background.js/content.js/popup.js, la API pública del JSON wire
// de src/jsonwire.rs y las declaraciones de wit/analyzer.wit.
// Cada fila cita fichero y línea de la fuente. La puerta pura
// (run-puertas.mjs) ejecuta la misma comparación en --nivel puro.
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

// Símbolo `fn NAME` más cercano por encima de la línea dada (1-based).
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

// Claves de un array `keys_subset(obj, &[...])` que empieza en la
// línea dada (1-based); el array puede ocupar varias líneas.
function clavesDesde(fichero, linea) {
  let trozo = "";
  for (let i = linea - 1; i < fichero.lineas.length && i < linea + 12; i++) {
    trozo += fichero.lineas[i] + "\n";
    if (trozo.includes("])") || trozo.includes("]") && trozo.indexOf("[") < trozo.indexOf("]")) {
      if (/\]\s*\)/.test(trozo)) break;
    }
  }
  const abre = trozo.indexOf("[");
  const cierra = trozo.indexOf("]", abre);
  if (abre < 0 || cierra < 0) return null;
  return [...trozo.slice(abre, cierra).matchAll(/"([^"]+)"/g)].map((m) => m[1]);
}

// Índice (0-based) de la primera línea `desde` en adelante que casa.
function buscarDesde(fichero, desde, regex) {
  for (let i = desde; i < fichero.lineas.length; i++) {
    if (regex.test(fichero.lineas[i])) return i;
  }
  return -1;
}

// ── Anfitrión: types que despacha handle_message ──────────────────

function mensajesEntrantes(tabhost) {
  const filas = [];
  const inicio = buscarDesde(tabhost, 0, /pub fn handle_message/);
  const finArma = buscarDesde(tabhost, inicio, /^\s*_ =>/);
  for (let i = inicio; i < finArma; i++) {
    const m = tabhost.lineas[i].match(/^\s*"([^"]+)"\s*=>/);
    if (!m) continue;
    const tipo = m[1];
    const resto = tabhost.lineas.slice(i, i + 3).join(" ");
    const handler = resto.match(/self\.(\w+)\(obj\)/)?.[1] ?? null;
    let claves = null;
    let lineaClaves = null;
    if (handler) {
      const iFn = buscarDesde(tabhost, 0, new RegExp(`fn ${handler}\\b`));
      const iKs = buscarDesde(tabhost, iFn, /keys_subset\(/);
      if (iKs >= 0 && iKs < iFn + 20) {
        claves = clavesDesde(tabhost, iKs + 1);
        lineaClaves = iKs + 1;
      }
    } else {
      // Rama en línea dentro del propio handle_message (status):
      // sus claves solo valen si el keys_subset está en su bloque,
      // antes de la siguiente rama del match.
      const iSig = buscarDesde(tabhost, i + 1, /^\s*(?:_|"[^"]+")\s*=>/);
      const iKs = buscarDesde(tabhost, i, /keys_subset\(/);
      if (iKs >= 0 && iKs < i + 8 && (iSig < 0 || iKs < iSig)) {
        claves = clavesDesde(tabhost, iKs + 1);
        lineaClaves = iKs + 1;
      }
    }
    filas.push({
      tipo,
      handler: handler ?? `handle_message (en línea)`,
      lineaTipo: i + 1,
      claves,
      lineaClaves,
    });
  }
  return filas;
}

function respuestasAnfitrion(tabhost) {
  const vistas = new Set();
  const filas = [];
  for (let i = 0; i < tabhost.lineas.length; i++) {
    // Las literales de los tests unitarios no son contrato.
    if (/^\s*#\[cfg\(test\)\]/.test(tabhost.lineas[i])) break;
    for (const m of tabhost.lineas[i].matchAll(/\\"type\\":\\"([^"\\]+)\\"/g)) {
      const env = fnEnvolvente(tabhost, i + 1);
      const clave = `${m[1]}::${env?.nombre ?? "?"}`;
      if (vistas.has(clave)) continue;
      vistas.add(clave);
      filas.push({ tipo: m[1], simbolo: env, linea: i + 1 });
    }
  }
  return filas;
}

function tiposObservados(fichero, regex) {
  const filas = [];
  for (let i = 0; i < fichero.lineas.length; i++) {
    for (const m of fichero.lineas[i].matchAll(regex)) {
      filas.push({ tipo: m[1], linea: i + 1 });
    }
  }
  return filas;
}

// ── Extensión: objetos postToHost({ type: …, … }) de background.js ─

// Escanea el literal que empieza en el índice `ini` (0-based) del
// texto y devuelve sus claves de primer nivel, el valor de `type` y
// las claves del objeto anidado bajo `event`, si lo hay.
function escanearObjeto(texto, ini) {
  let profundidad = 0;
  let enString = null;
  let claves = [];
  let tipo = null;
  let clavesEvento = null;
  let i = ini;
  while (i < texto.length) {
    const c = texto[i];
    if (enString) {
      if (c === "\\") i++;
      else if (c === enString) enString = null;
      i++;
      continue;
    }
    if (c === '"' || c === "'" || c === "`") { enString = c; i++; continue; }
    if (c === "{") { profundidad++; i++; continue; }
    if (c === "}") {
      profundidad--;
      i++;
      if (profundidad === 0) break;
      continue;
    }
    if (profundidad === 1 && /[A-Za-z_$]/.test(c)) {
      const id = texto.slice(i).match(/^[A-Za-z_$][\w$]*/)[0];
      const resto = texto.slice(i + id.length);
      if (/^\s*:/.test(resto)) {
        claves.push(id);
        const valor = resto.match(/^\s*:\s*"([^"]+)"/);
        if (id === "type" && valor) tipo = valor[1];
        if (id === "event") {
          const sub = resto.match(/^\s*:\s*\{/);
          if (sub) {
            const esc = escanearObjeto(texto, i + id.length + sub[0].length - 1);
            clavesEvento = esc.claves;
          }
        }
      }
      i += id.length;
      continue;
    }
    i++;
  }
  return { claves, tipo, clavesEvento };
}

function mensajesAlAnfitrion(background) {
  const filas = [];
  for (let i = 0; i < background.lineas.length; i++) {
    const m = background.lineas[i].match(/postToHost\(\{/);
    if (!m) continue;
    // Offset absoluto de la `{` para el escáner por texto.
    let ini = 0;
    for (let j = 0; j < i; j++) ini += background.lineas[j].length + 1;
    ini += background.lineas[i].indexOf("{", m.index);
    const esc = escanearObjeto(background.texto, ini);
    const env = fnEnvolvente(background, i + 1);
    filas.push({
      tipo: esc.tipo ?? "(sin type literal)",
      simbolo: env,
      linea: i + 1,
      claves: esc.claves,
      clavesEvento: esc.clavesEvento,
    });
  }
  return filas;
}

// ── Lista cerrada de eventos (change.event) ───────────────────────

function eventosTabhost(tabhost) {
  const filas = [];
  const inicio = buscarDesde(tabhost, 0, /fn validate_event/);
  let fin = tabhost.lineas.length;
  for (let i = inicio + 1; i < tabhost.lineas.length; i++) {
    if (i > inicio + 3 && /^fn |^pub fn |^impl /.test(tabhost.lineas[i])) { fin = i; break; }
  }
  for (let i = inicio; i < fin; i++) {
    const m = tabhost.lineas[i].match(/^\s*"([^"]+)"\s*=>/);
    if (!m) continue;
    let claves = null;
    let lineaClaves = null;
    const iKs = buscarDesde(tabhost, i, /keys_subset\(/);
    if (iKs >= 0 && iKs < i + 4) {
      claves = clavesDesde(tabhost, iKs + 1);
      lineaClaves = iKs + 1;
    }
    filas.push({ kind: m[1], linea: i + 1, claves, lineaClaves });
  }
  return filas;
}

function eventosBackground(background) {
  const filas = [];
  let kindVigente = null;
  for (let i = 0; i < background.lineas.length; i++) {
    const mk = background.lineas[i].match(/event\.kind === "([^"]+)"/);
    if (mk) kindVigente = { kind: mk[1], linea: i + 1 };
    if (/keysSubset\(/.test(background.lineas[i]) && !/function keysSubset/.test(background.lineas[i])) {
      const trozo = background.lineas.slice(i, i + 4).join("\n");
      const arr = trozo.match(/\[([^\]]*)\]/);
      const contexto = /keysSubset\(tool,/.test(background.lineas[i])
        ? "tool"
        : (kindVigente?.kind ?? "—");
      if (arr) {
        filas.push({
          contexto,
          claves: [...arr[1].matchAll(/"([^"]+)"/g)].map((x) => x[1]),
          linea: i + 1,
          lineaKind: kindVigente?.linea ?? null,
        });
      }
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

// ── Mensajes internos de la extensión (begira-*) ──────────────────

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

// ── JSON wire (src/jsonwire.rs) ───────────────────────────────────

function jsonWire(jsonwire) {
  const variantes = [];
  const inicioEnum = buscarDesde(jsonwire, 0, /pub enum Json/);
  for (let i = inicioEnum + 1; i < jsonwire.lineas.length; i++) {
    const m = jsonwire.lineas[i].match(/^\s+(\w+)(?:\(.+\))?,?\s*$/);
    if (m) variantes.push({ variante: jsonwire.lineas[i].trim(), linea: i + 1 });
    if (/^\}/.test(jsonwire.lineas[i])) break;
  }
  // Bloques `impl X { … }`: una `pub fn` dentro de uno no es libre.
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
    const m = jsonwire.lineas[i].match(/^\s*pub fn (\w+)/);
    if (!m) continue;
    const impl = impls.find((b) => i + 1 > b.desde && i + 1 < b.hasta) ?? null;
    api.push({
      simbolo: m[1],
      firma: jsonwire.lineas[i].trim().replace(/\s*\{\s*$/, ""),
      linea: i + 1,
      dentroDe: impl ? { nombre: `impl ${impl.tipo}`, linea: impl.desde } : null,
    });
  }
  const cotas = [];
  for (let i = 0; i < jsonwire.lineas.length; i++) {
    if (/^\s*#\[cfg\(test\)\]/.test(jsonwire.lineas[i])) break;
    if (/9\.0e15|depth > \d+|0xd800\.\.0xe000/.test(jsonwire.lineas[i])) {
      const env = fnEnvolvente(jsonwire, i + 1);
      cotas.push({ texto: jsonwire.lineas[i].trim(), simbolo: env, linea: i + 1 });
    }
  }
  return { variantes, api, cotas };
}

// ── WIT (wit/analyzer.wit) ────────────────────────────────────────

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

  const capacidadesRust = [];
  for (let i = 0; i < tabhost.lineas.length; i++) {
    const m = tabhost.lineas[i].match(/pub const ALLOWED_CAPABILITIES.*=\s*\[([^\]]*)\]/);
    if (m) capacidadesRust.push({
      valores: [...m[1].matchAll(/"([^"]+)"/g)].map((x) => x[1]),
      linea: i + 1,
    });
  }
  const capacidadesJs = [];
  for (let i = 0; i < background.lineas.length; i++) {
    const m = background.lineas[i].match(/var ALLOWED_CAPABILITIES\s*=\s*\[([^\]]*)\]/);
    if (m) capacidadesJs.push({
      valores: [...m[1].matchAll(/"([^"]+)"/g)].map((x) => x[1]),
      linea: i + 1,
    });
  }

  return {
    entrantes: mensajesEntrantes(tabhost),
    respuestas: respuestasAnfitrion(tabhost),
    // Solo respuestas del anfitrión: los `begira-*` son internos (§2).
    observadasBackground: tiposObservados(background, /msg\.type === "([^"]+)"/g)
      .filter((t) => !t.tipo.startsWith("begira-")),
    alAnfitrion: mensajesAlAnfitrion(background),
    capacidadesRust,
    capacidadesJs,
    eventosTabhost: eventosTabhost(tabhost),
    eventosBackground: eventosBackground(background),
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
  L.push("# Contratos de Begira — documento generado (BEG-111)", "");
  L.push("<!-- Generado por lab/042-puertas/generar-contratos.mjs. No editar a mano: regenera con `node lab/042-puertas/generar-contratos.mjs`. La puerta pura (`node lab/042-puertas/run-puertas.mjs --nivel puro`) falla si este fichero difiere de lo regenerado desde las fuentes. -->", "");
  L.push("Cada fila cita la fuente (fichero y línea) de la que se extrajo; ningún contrato se documenta a mano en este texto.", "");
  L.push("## Recuentos", "");
  L.push("| Sección | Filas |", "|---|---|");
  L.push(`| Mensajes al anfitrión despachados por \`TabHostState::handle_message\` | ${c.entrantes.length} |`);
  L.push(`| Respuestas del anfitrión (\`"type"\` en literales) | ${c.respuestas.length} |`);
  L.push(`| Tipos de respuesta observados en \`extension/background.js\` | ${c.observadasBackground.length} |`);
  L.push(`| Mensajes extensión→anfitrión enviados desde \`extension/background.js\` | ${c.alAnfitrion.length} |`);
  L.push(`| \`kind\` de evento en \`validate_event\` (\`src/tabhost.rs\`) | ${c.eventosTabhost.length} |`);
  L.push(`| Listas \`keysSubset\` en \`validateEvent\` (\`extension/background.js\`) | ${c.eventosBackground.length} |`);
  L.push(`| \`kind\` emitidos desde \`extension/content.js\` | ${c.eventosContent.length} |`);
  L.push(`| Tipos internos \`begira-*\` de la extensión | ${c.internos.length} |`);
  L.push(`| Variantes de \`Json\` (\`src/jsonwire.rs\`) | ${c.json.variantes.length} |`);
  L.push(`| Funciones públicas del JSON wire | ${c.json.api.length} |`);
  L.push(`| Cotas literales del JSON wire | ${c.json.cotas.length} |`);
  L.push(`| Declaraciones WIT (\`wit/analyzer.wit\`) | ${c.wit.length} |`);
  L.push("");
  return { texto: `${L.join("\n")}\n${secciones(c)}`, datos: c };
}

function secciones(c) {
  const L = [];
  L.push("## 1. Anfitrión↔extensión: mensajes que despacha el anfitrión", "");
  L.push("Fuente: el `match msg_type.as_str()` de `TabHostState::handle_message` en `src/tabhost.rs`; las claves son el primer `keys_subset` del manejador citado.", "");
  L.push("| `type` entrante | Manejador | Claves permitidas (`keys_subset`) | Fuente del `type` | Fuente de las claves |", "|---|---|---|---|---|");
  for (const f of c.entrantes) {
    L.push(`| \`${celda(f.tipo)}\` | \`${celda(f.handler)}\` | ${lista(f.claves ?? [])} | ${citar("src/tabhost.rs", f.lineaTipo)} | ${f.lineaClaves ? citar("src/tabhost.rs", f.lineaClaves) : "—"} |`);
  }
  L.push("", "### Respuestas del anfitrión", "");
  L.push("Fuente: literales `\"type\":\"…\"` en las respuestas construidas en `src/tabhost.rs`, con la función envolvente de cada literal.", "");
  L.push("| `type` de respuesta | Función que lo construye | Fuente |", "|---|---|---|");
  for (const f of c.respuestas) {
    L.push(`| \`${celda(f.tipo)}\` | \`${celda(f.simbolo?.nombre ?? "?")}\` | ${citar("src/tabhost.rs", f.linea)} |`);
  }
  L.push("", "### Tipos de respuesta que la extensión observa", "");
  L.push("Fuente: comparaciones `msg.type === \"…\"` en el listener del puerto nativo de `extension/background.js`.", "");
  L.push("| `type` observado | Fuente |", "|---|");
  for (const f of c.observadasBackground) {
    L.push(`| \`${celda(f.tipo)}\` | ${citar("extension/background.js", f.linea)} |`);
  }
  L.push("", "### Mensajes que la extensión envía al anfitrión", "");
  L.push("Fuente: objetos pasados a `postToHost({…})` en `extension/background.js`; las claves son las de primer nivel del literal (y las del objeto `event` anidado, si lo hay).", "");
  L.push("| `type` enviado | Función emisora | Claves de primer nivel | Claves de `event` | Fuente |", "|---|---|---|---|---|");
  for (const f of c.alAnfitrion) {
    L.push(`| \`${celda(f.tipo)}\` | \`${celda(f.simbolo?.nombre ?? "?")}\` | ${lista(f.claves)} | ${f.clavesEvento ? lista(f.clavesEvento) : "—"} | ${citar("extension/background.js", f.linea)} |`);
  }
  L.push("", "### Capacidades cerradas", "");
  for (const f of c.capacidadesRust) {
    L.push(`- Rust (\`ALLOWED_CAPABILITIES\`): ${lista(f.valores)} — ${citar("src/tabhost.rs", f.linea)}`);
  }
  for (const f of c.capacidadesJs) {
    L.push(`- Extensión (\`ALLOWED_CAPABILITIES\`): ${lista(f.valores)} — ${citar("extension/background.js", f.linea)}`);
  }
  L.push("", "### Sub-objetos JSON de la respuesta `status`", "");
  L.push("Fuente: funciones públicas `*_json`/`to_json` de los módulos que construyen los sub-objetos inyectados en la respuesta `status`/`delegate-status` de `src/tabhost.rs`.", "");
  L.push("| Símbolo | Fuente |", "|---|");
  for (const f of c.subObjetosStatus) {
    L.push(`| \`${celda(f.simbolo)}\` | ${citar(f.fichero, f.linea)} |`);
  }
  L.push("", "### Lista cerrada de eventos (`change.event`)", "");
  L.push("Fuentes: las ramas `kind` de `validate_event` en `src/tabhost.rs`, el espejo `validateEvent` en `extension/background.js` y los `kind` emitidos en `extension/content.js`.", "");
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
    L.push(`| \`${celda(f.kind)}\` | ${f.claves ? lista(f.claves) : "—"} | ${cellEspejo} | ${citar("src/tabhost.rs", f.linea)}${f.lineaClaves ? ` (claves ${citar("src/tabhost.rs", f.lineaClaves)})` : ""} | ${espejos[0] && espejos[0].lineaKind ? citar("extension/background.js", espejos[0].lineaKind) : "—"} |`);
  }
  const kindsExtra = [...porKindBg.keys()].filter(
    (k) => !c.eventosTabhost.some((e) => e.kind === k),
  );
  for (const k of kindsExtra) {
    for (const e of porKindBg.get(k)) {
      L.push(`| \`${celda(k)}\` | — (sin rama en \`validate_event\`) | ${lista(e.claves)} | — | ${citar("extension/background.js", e.linea)} |`);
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
  L.push("Fuente: literales `type: \"begira-…\"` y comparaciones `msg.type ===/!== \"begira-…\"` en `extension/background.js`, `extension/content.js` y `extension/popup.js`.", "");
  L.push("| `type` | Apariciones (fichero:línea) |", "|---|");
  for (const f of c.internos) {
    const aps = f.apariciones.map((a) => citar(a.fichero, a.linea)).join(", ");
    L.push(`| \`${celda(f.tipo)}\` | ${aps} |`);
  }
  L.push("", "## 3. JSON wire (`src/jsonwire.rs`)", "");
  L.push("### Variantes de `Json`", "");
  L.push("| Variante | Fuente |", "|---|");
  for (const f of c.json.variantes) {
    L.push(`| \`${celda(f.variante)}\` | ${citar("src/jsonwire.rs", f.linea)} |`);
  }
  L.push("", "### API pública", "");
  L.push("Fuente: líneas `pub fn …` de `src/jsonwire.rs` (firma tal cual, sin la llave de apertura).", "");
  L.push("| Símbolo | Firma | Fuente |", "|---|---|---|");
  for (const f of c.json.api) {
    const donde = f.dentroDe ? ` (impl en \`${celda(f.dentroDe.nombre)}\` ${citar("src/jsonwire.rs", f.dentroDe.linea)})` : "";
    L.push(`| \`${celda(f.simbolo)}\` | \`${celda(f.firma)}\` | ${citar("src/jsonwire.rs", f.linea)}${donde} |`);
  }
  L.push("", "### Cotas literales del wire", "");
  L.push("Fuente: líneas de `src/jsonwire.rs` con la cota de profundidad, el rango entero o el rechazo de surrogates escritos en el código.", "");
  L.push("| Línea literal | Función envolvente | Fuente |", "|---|---|---|");
  for (const f of c.json.cotas) {
    L.push(`| \`${celda(f.texto)}\` | \`${celda(f.simbolo?.nombre ?? "?")}\` | ${citar("src/jsonwire.rs", f.linea)} |`);
  }
  L.push("", "## 4. Contrato WIT del analizador (`wit/analyzer.wit`)", "");
  L.push("Fuente: declaraciones del fichero WIT (paquete, interfaces, records, enums, funciones y mundo), en orden de aparición.", "");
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
      console.error(`BEG-111: falta el documento commiteado ${DOC_REL}; regenera con «node lab/042-puertas/generar-contratos.mjs».`);
      process.exit(1);
    }
    const commiteado = readFileSync(destino, "utf8");
    if (commiteado !== texto) {
      console.error(`BEG-111: ${DOC_REL} difiere de lo regenerado desde las fuentes (deriva de contratos).`);
      for (const l of diferencias(texto, commiteado)) console.error(l);
      console.error("Regenera con «node lab/042-puertas/generar-contratos.mjs» y commitea el resultado si el cambio de contrato es intencionado.");
      process.exit(1);
    }
    console.log(
      `BEG-111: ${DOC_REL} al día (${datos.entrantes.length} mensajes entrantes, `
      + `${datos.respuestas.length} respuestas, ${datos.json.api.length} funciones del JSON wire, `
      + `${datos.wit.length} declaraciones WIT).`,
    );
    return;
  }
  writeFileSync(destino, texto);
  console.log(`BEG-111: escrito ${DOC_REL} (${texto.length} bytes).`);
}

const esPrincipal = process.argv[1]
  && resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (esPrincipal) main();



