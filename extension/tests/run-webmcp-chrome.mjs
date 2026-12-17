// BEG-010 — Arnés CDP en Chrome REAL (Flatpak 159): inyecta el
// observador verdadero (extension/content.js) en las páginas de
// ensayo versionadas y comprueba, contra la superficie real del
// navegador, que descubrir cataloga sin ejecutar jamás.
//
// Uso (Chrome lanzado aparte, perfil aislado y puerto libre):
//   python3 -m http.server 18010 --directory extension/tests/pages &
//   setsid -f flatpak run --filesystem=$PWD:ro com.google.Chrome \
//     --headless=new --disable-gpu --no-sandbox \
//     --allow-file-access-from-files \
//     --remote-debugging-port=9225 --remote-debugging-address=127.0.0.1 \
//     --user-data-dir=/tmp/beg010-profile \
//     --enable-features=WebMCP about:blank
//   node extension/tests/run-webmcp-chrome.mjs \
//     http://127.0.0.1:18010 9225 con-flag
//
// Sin `--enable-features=WebMCP` la fase es `sin-flag`: Chrome 159
// no expone document.modelContext (comprobado) y el catálogo debe
// decir supported:false sin fingir registros, manteniendo la
// observación básica. Salida: líneas PASS/FAIL y verdict=… al final.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const base = (process.argv[2] || "http://127.0.0.1:18010").replace(/\/$/, "");
const port = process.argv[3] || "9225";
const mode = process.argv[4] || "con-flag";
const contentJs = readFileSync(
  fileURLToPath(new URL("../content.js", import.meta.url)),
  "utf8",
);

let version = null;
for (let i = 0; i < 100 && !version; i++) {
  try {
    const r = await fetch(`http://127.0.0.1:${port}/json/version`);
    if (r.ok) version = await r.json();
  } catch { /* aún no escucha */ }
  if (!version) await new Promise((s) => setTimeout(s, 300));
}
if (!version) {
  console.log("CDP no disponible");
  process.exit(2);
}
console.log(`browser=${version.Browser} mode=${mode}`);

const ws = new WebSocket(version.webSocketDebuggerUrl);
await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });
let seq = 0;
const pending = new Map();
ws.onmessage = (m) => {
  const msg = JSON.parse(m.data);
  if (msg.id && pending.has(msg.id)) {
    pending.get(msg.id)(msg);
    pending.delete(msg.id);
  }
};
function send(method, params = {}, sessionId) {
  const id = ++seq;
  return new Promise((res) => {
    pending.set(id, res);
    ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
  });
}

async function openPage(url) {
  const { result: { targetId } } = await send("Target.createTarget", { url: "about:blank" });
  const { result: { sessionId } } = await send("Target.attachToTarget", { targetId, flatten: true });
  await send("Page.enable", {}, sessionId);
  await send("Runtime.enable", {}, sessionId);
  await send("Page.navigate", { url }, sessionId);
  const evaluate = async (expression) => {
    const r = await send(
      "Runtime.evaluate",
      { expression, returnByValue: true, awaitPromise: true },
      sessionId,
    );
    return r.result?.result?.value ?? null;
  };
  // Espera a que la página (y su `execute` contador) exista.
  for (let i = 0; i < 40; i++) {
    const name = await evaluate("window.__begiraEnsayo ? 'ok' : null");
    if (name === "ok") break;
    await new Promise((s) => setTimeout(s, 250));
  }
  // Inyecta el observador real con colector en la propia página.
  const injected = await evaluate(
    `window.__sent = [];\n${contentJs}\n` +
      `window.__obs = globalThis.__begiraObserverFactory.createObserver({` +
      `window, document, documentId: "doc-ensayo",` +
      `send: (m) => window.__sent.push(m)});\nwindow.__obs.start();\n"inyectado"`,
  );
  if (injected !== "inyectado") throw new Error(`inyección falló: ${injected}`);
  return { evaluate, sessionId };
}

async function waitFor(evaluate, expression, what, timeoutMs = 15000) {
  const deadline = Date.now() + timeoutMs;
  let last = null;
  while (Date.now() < deadline) {
    last = await evaluate(expression);
    if (last) return last;
    await new Promise((s) => setTimeout(s, 250));
  }
  throw new Error(`timeout esperando ${what}; último=${JSON.stringify(last)}`);
}

// Última instantánea webmcp emitida por el observador en la página.
const LAST_SNAP = `(() => {
  const wms = window.__sent.filter((m) => m.event && m.event.kind === "webmcp");
  return wms.length ? wms[wms.length - 1].event : null;
})()`;
const SNAP_TAIL = (pred) => `(() => { const s = (${LAST_SNAP}); return s && (${pred}) ? s : null; })()`;

let failures = 0;
function check(label, cond, detail = "") {
  console.log(`${cond ? "PASS" : "FAIL"} ${label}${detail ? " — " + detail : ""}`);
  if (!cond) failures += 1;
}

async function executions(evaluate) {
  return evaluate("window.__begiraEnsayo.executions");
}

if (mode === "con-flag") {
  const { evaluate } = await openPage(`${base}/webmcp-declarative.html`);
  const snap1 = await waitFor(
    evaluate,
    SNAP_TAIL(`s.supported === true && s.tools.length === 2`),
    "instantánea inicial con 2 herramientas",
  );
  console.log("snap1=" + JSON.stringify(snap1));
  const byName = Object.fromEntries(snap1.tools.map((t) => [t.name, t]));
  check("superficie document.modelContext", snap1.surface === "document.modelContext", snap1.surface);
  check(
    "declarativa buscar con formulario busqueda",
    byName.buscar?.kind === "declarative" && byName.buscar?.formLinked === true &&
      byName.buscar?.formId === "busqueda" && byName.buscar?.frame === "principal",
    JSON.stringify(byName.buscar),
  );
  check(
    "declarativa params q/limite sin valores",
    Array.isArray(byName.buscar?.params) && byName.buscar.params.includes("q") &&
      byName.buscar.params.includes("limite"),
    JSON.stringify(byName.buscar?.params),
  );
  check(
    "declarativa sin anotaciones: efectos desconocidos",
    byName.buscar?.effectsStatus === "unknown" && byName.buscar?.effects.length === 0,
  );
  check(
    "imperativa saludar con efectos declarados read",
    byName.saludar?.kind === "imperative" && byName.saludar?.formLinked === false &&
      byName.saludar?.effectsStatus === "declared" && byName.saludar?.effects.includes("read"),
    JSON.stringify(byName.saludar),
  );
  check("origenes http de ensayo", snap1.tools.every((t) => t.origin.startsWith("http://127.0.0.1:")));
  check("ejecuciones==0 tras descubrir", (await executions(evaluate)) === 0);

  // Sustitución imperativa: abortar + re-registrar el mismo nombre
  // con otra descripción (la API prohibe duplicar sin abortar).
  await evaluate("document.getElementById('btn-sustituir-imperativa').click()");
  const snap2 = await waitFor(
    evaluate,
    SNAP_TAIL(`s.tools.some((t) => t.name === "saludar" && /SUSTITUIDA/.test(t.description))`),
    "sustitucion imperativa",
  );
  check("imperativa sustituida visible", snap2.tools.length === 2);
  check("ejecuciones==0 tras sustituir imperativa", (await executions(evaluate)) === 0);

  // Sustitución declarativa: renombrar toolname del formulario.
  await evaluate("document.getElementById('btn-sustituir-declarativa').click()");
  const snap3 = await waitFor(
    evaluate,
    SNAP_TAIL(`s.tools.some((t) => t.name === "buscar2") && !s.tools.some((t) => t.name === "buscar")`),
    "sustitucion declarativa",
  );
  const b2 = snap3.tools.find((t) => t.name === "buscar2");
  check(
    "declarativa renombrada sigue ligada a busqueda",
    b2?.kind === "declarative" && b2?.formId === "busqueda",
    JSON.stringify(b2),
  );
  check("ejecuciones==0 tras sustituir declarativa", (await executions(evaluate)) === 0);

  // Retirada total.
  await evaluate("document.getElementById('btn-retirar-imperativa').click()");
  await evaluate("document.getElementById('btn-retirar-declarativa').click()");
  const snap4 = await waitFor(evaluate, SNAP_TAIL(`s.tools.length === 0`), "retirada total");
  check("catálogo vacío tras retirar todo", snap4.tools.length === 0 && snap4.supported === true);
  check("ejecuciones==0 tras retirar", (await executions(evaluate)) === 0);

  // Página sin herramientas (con superficie): catálogo vacío y
  // observación básica presente.
  const none = await openPage(`${base}/webmcp-none.html`);
  const snapN = await waitFor(
    none.evaluate,
    SNAP_TAIL(`s.supported === true && s.enumerable === true`),
    "instantánea página sin herramientas",
  );
  check("sin herramientas: lista vacía honesta", snapN.tools.length === 0, JSON.stringify(snapN));
  const kinds = await none.evaluate(
    `window.__sent.map((m) => m.event.kind).join(",")`,
  );
  check("observación básica sigue (route/focus)", kinds.includes("route") && kinds.includes("focus"), kinds);
  check("ejecuciones==0 en página sin WebMCP", (await executions(none.evaluate)) === 0);
} else if (mode === "sin-flag") {
  const { evaluate } = await openPage(`${base}/webmcp-declarative.html`);
  const snap = await waitFor(evaluate, SNAP_TAIL(`s.supported === false`), "instantánea sin superficie");
  console.log("snap-sin-flag=" + JSON.stringify(snap));
  check(
    "sin flag: supported:false y cero herramientas fingidas",
    snap.surface === "none" && snap.enumerable === false && snap.tools.length === 0,
    JSON.stringify(snap),
  );
  const surf = await evaluate("document.getElementById('superficie').textContent");
  check("la página declara sin superficie", /sin superficie/.test(surf), surf);
  const kinds = await evaluate(`window.__sent.map((m) => m.event.kind).join(",")`);
  check("observación básica sigue sin flag", kinds.includes("route") && kinds.includes("focus"), kinds);
  check("ejecuciones==0 sin flag", (await executions(evaluate)) === 0);

  const none = await openPage(`${base}/webmcp-none.html`);
  await waitFor(none.evaluate, SNAP_TAIL(`s.supported === false`), "sin-flag página plana");
  const kinds2 = await none.evaluate(`window.__sent.map((m) => m.event.kind).join(",")`);
  check("página plana: básico sin WebMCP", kinds2.includes("route") && kinds2.includes("focus"), kinds2);
  check("ejecuciones==0 página plana", (await executions(none.evaluate)) === 0);
} else {
  console.log(`modo desconocido: ${mode} (usa con-flag o sin-flag)`);
  failures += 1;
}

console.log(`verdict=${failures === 0 ? "PASS" : "FAIL"}`);
ws.close();
process.exit(failures === 0 ? 0 : 1);
