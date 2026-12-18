// BEG-009 — Arnés CDP en Chrome REAL (perfil de QA aislado y puerto
// libre, jamás el perfil del usuario ni el puerto 9222): inyecta la
// biblioteca de inspección (extension/ax-inspect.js, solo QA) en las
// páginas de ensayo versionadas y contrasta, contra la superficie
// real del navegador, rol/nombre/estado/foco del control, el retorno
// de foco tras un diálogo y un panel operable por teclado que no
// roba el foco de la página observada.
//
// Uso (Chrome y servidor lanzados aparte; ver ax-informe.md):
//   python3 -m http.server 18011 --bind 127.0.0.1 --directory extension &
//   setsid -f flatpak run com.google.Chrome \
//     --headless=new --disable-gpu --no-sandbox \
//     --remote-debugging-port=9231 --remote-debugging-address=127.0.0.1 \
//     --user-data-dir=/tmp/beg009-profile about:blank
//   node extension/tests/run-ax-chrome.mjs http://127.0.0.1:18011 9231 con-ax
//   node extension/tests/run-ax-chrome.mjs http://127.0.0.1:18011 9231 sin-ax
//
// Modos:
// - con-ax: Accessibility.enable + getFullAXTree; cada control
//   focalizado se contrasta DOM ↔ árbol AX (rol y nombre).
// - sin-ax: la corrida no consulta el árbol AX (ausencia simulada
//   y declarada como tal: Chrome 159 devuelve el árbol aunque no
//   se habilite el dominio, comprobado por sonda); el arnés se
//   limita a la inspección DOM, sin datos AX fingidos.
//
// Declaraciones obligadas en la salida: ausencia de lector de
// pantalla real y locución jamás afirmada. Cerrar un modal roto se
// declara hallazgo (returnsFocus=false), nunca éxito enmascarado.
// Salida: líneas PASS/FAIL y verdict=… al final.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const base = (process.argv[2] || "http://127.0.0.1:18011").replace(/\/$/, "");
const port = process.argv[3] || "9231";
const mode = process.argv[4] || "con-ax";
const withAx = mode === "con-ax";
if (!withAx && mode !== "sin-ax") {
  console.log(`modo desconocido: ${mode} (usa con-ax o sin-ax)`);
  process.exit(2);
}
const axInspectJs = readFileSync(
  fileURLToPath(new URL("../ax-inspect.js", import.meta.url)),
  "utf8",
);

const sleep = (ms) => new Promise((s) => setTimeout(s, ms));

let version = null;
for (let i = 0; i < 100 && !version; i++) {
  try {
    const r = await fetch(`http://127.0.0.1:${port}/json/version`);
    if (r.ok) version = await r.json();
  } catch { /* aún no escucha */ }
  if (!version) await sleep(300);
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
  for (let i = 0; i < 40; i++) {
    const ready = await evaluate("window.__begiraAxEnsayo ? 'ok' : null");
    if (ready === "ok") break;
    await sleep(250);
  }
  const injected = await evaluate(`${axInspectJs}\n"inyectado"`);
  if (injected !== "inyectado") throw new Error(`inyección ax-inspect falló: ${injected}`);
  return { evaluate, sessionId, targetId };
}

async function waitFor(evaluate, expression, what, timeoutMs = 15000) {
  const deadline = Date.now() + timeoutMs;
  let last = null;
  while (Date.now() < deadline) {
    last = await evaluate(expression);
    if (last) return last;
    await sleep(250);
  }
  throw new Error(`timeout esperando ${what}; último=${JSON.stringify(last)}`);
}

async function keyTab(sessionId) {
  await send("Input.dispatchKeyEvent", {
    type: "keyDown", key: "Tab", code: "Tab",
    windowsVirtualKeyCode: 9, nativeVirtualKeyCode: 9,
  }, sessionId);
  await send("Input.dispatchKeyEvent", {
    type: "keyUp", key: "Tab", code: "Tab",
    windowsVirtualKeyCode: 9, nativeVirtualKeyCode: 9,
  }, sessionId);
  await sleep(120);
}

async function keyNamed(sessionId, key, code, vk) {
  await send("Input.dispatchKeyEvent", {
    type: "keyDown", key, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk,
  }, sessionId);
  await send("Input.dispatchKeyEvent", {
    type: "keyUp", key, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk,
  }, sessionId);
  await sleep(120);
}

const activeIdExpr = `document.activeElement ? String(document.activeElement.id || "") : ""`;

// Nodo AX focalizado (o null). En sin-ax la corrida ni siquiera
// consulta el árbol: la ausencia se declara como simulada, jamás
// se finge un error del navegador que no ocurrió.
async function axFocused(sessionId) {
  if (!withAx) return { ok: false, error: "ausente-simulado: corrida sin consulta AX" };
  const r = await send("Accessibility.getFullAXTree", {}, sessionId);
  if (r.error || !r.result || !Array.isArray(r.result.nodes)) return { ok: false, error: r.error?.message || "sin-nodos" };
  // RootWebArea lleva focused=true siempre (el documento); el
  // control focalizado es el nodo focused que no es la raíz.
  const focusedNodes = r.result.nodes.filter((n) =>
    (n.properties || []).some((p) => p.name === "focused" && p.value && p.value.value === true)
    && (n.role?.value ?? "") !== "RootWebArea");
  const node = focusedNodes.length ? focusedNodes[focusedNodes.length - 1] : null;
  if (!node) return { ok: true, focused: null };
  return {
    ok: true,
    focused: {
      role: node.role?.value ?? "",
      name: node.name?.value ?? "",
    },
  };
}

async function axFindByName(sessionId, name) {
  const r = await send("Accessibility.getFullAXTree", {}, sessionId);
  if (r.error || !r.result) return null;
  return r.result.nodes.find((n) => (n.name?.value ?? "") === name) || null;
}

let failures = 0;
function check(label, cond, detail = "") {
  console.log(`${cond ? "PASS" : "FAIL"} ${label}${detail ? " — " + detail : ""}`);
  if (!cond) failures += 1;
}
function declare(label, cond, detail = "") {
  console.log(`${cond ? "PASS" : "FAIL"} ${label}${detail ? " — " + detail : ""}`);
  if (!cond) failures += 1;
}

const INSPECT_FOCUSED = `window.__begiraAxFactory.inspectFocused(document)`;
const INSPECT_BY_ID = (id) =>
  `window.__begiraAxFactory.inspectElement(document, document.getElementById(${JSON.stringify(id)}))`;
const TAB_ORDER = `window.__begiraAxFactory.collectTabbable(document)`;

// Contraste DOM ↔ AX del control focalizado (solo con-ax).
async function crossCheckFocused(sessionId, evaluate, label) {
  if (!withAx) {
    console.log(`SIN-AX ${label}: contraste AX omitido (declarado)`);
    return;
  }
  const dom = await evaluate(INSPECT_FOCUSED);
  const ax = await axFocused(sessionId);
  check(`${label}: árbol AX legible`, ax.ok === true, ax.ok ? "" : String(ax.error));
  if (!ax.ok) return;
  check(`${label}: existe nodo AX focalizado`, !!ax.focused, JSON.stringify(ax.focused));
  if (!ax.focused || !dom) return;
  const domName = dom.name == null ? "" : dom.name;
  check(
    `${label}: rol DOM=AX`,
    dom.role === ax.focused.role,
    `dom=${dom.role} ax=${ax.focused.role}`,
  );
  check(
    `${label}: nombre DOM=AX`,
    domName === ax.focused.name,
    `dom=${JSON.stringify(domName)} ax=${JSON.stringify(ax.focused.name)}`,
  );
}

// ── AC1: rol, nombre calculado, estado, foco y contexto mínimo ──
const ok = await openPage(`${base}/tests/pages/ax-dialog-ok.html`);
if (withAx) await send("Accessibility.enable", {}, ok.sessionId);

await ok.evaluate(`document.getElementById("abrir-ok").focus()`);
const inspAbrir = await ok.evaluate(INSPECT_FOCUSED);
console.log("insp-abrir-ok=" + JSON.stringify(inspAbrir));
check("AC1 abrir-ok: rol button", inspAbrir?.role === "button", inspAbrir?.role);
check("AC1 abrir-ok: nombre calculado", inspAbrir?.name === "Abrir diálogo correcto", inspAbrir?.name);
check("AC1 abrir-ok: nameSource contents", inspAbrir?.nameSource === "contents", inspAbrir?.nameSource);
check("AC1 abrir-ok: focused", inspAbrir?.states?.focused === true);
await crossCheckFocused(ok.sessionId, ok.evaluate, "AC1 abrir-ok");

// Checkbox con etiqueta y formulario: estado + contexto mínimo.
await ok.evaluate(`document.getElementById("aceptar").focus()`);
const inspAceptar = await ok.evaluate(INSPECT_FOCUSED);
console.log("insp-aceptar=" + JSON.stringify(inspAceptar));
check("AC1 aceptar: rol checkbox", inspAceptar?.role === "checkbox", inspAceptar?.role);
check("AC1 aceptar: nombre desde <label>", inspAceptar?.name === "Acepto las condiciones" && inspAceptar?.nameSource === "label", JSON.stringify(inspAceptar?.name));
check("AC1 aceptar: checked=false inicial", inspAceptar?.states?.checked === false);
check("AC1 aceptar: contexto formulario", inspAceptar?.context?.formId === "form-ensayo", JSON.stringify(inspAceptar?.context));
await crossCheckFocused(ok.sessionId, ok.evaluate, "AC1 aceptar");
await ok.evaluate(`document.getElementById("aceptar").click()`);
const inspAceptar2 = await ok.evaluate(INSPECT_BY_ID("aceptar"));
check("AC1 aceptar: checked=true tras clic", inspAceptar2?.states?.checked === true, JSON.stringify(inspAceptar2?.states));

// Control sin nombre accesible: declarado, jamás inventado.
await ok.evaluate(`document.getElementById("sin-nombre").focus()`);
const inspSin = await ok.evaluate(INSPECT_FOCUSED);
console.log("insp-sin-nombre=" + JSON.stringify(inspSin));
check("AC1 sin-nombre: name=null declarado", inspSin?.name === null && inspSin?.nameSource === "none", JSON.stringify(inspSin));
check("AC1 sin-nombre: rol button igualmente", inspSin?.role === "button", inspSin?.role);
await crossCheckFocused(ok.sessionId, ok.evaluate, "AC1 sin-nombre");

// Estado disabled (sin foco posible: inspección directa del elemento).
const inspDis = await ok.evaluate(INSPECT_BY_ID("btn-deshabilitado"));
check("AC1 deshabilitado: disabled=true", inspDis?.states?.disabled === true, JSON.stringify(inspDis?.states));
if (withAx) {
  const axDis = await axFindByName(ok.sessionId, "Botón deshabilitado");
  const disProp = axDis && (axDis.properties || []).find((p) => p.name === "disabled");
  check("AC1 deshabilitado: AX lo marca disabled", !!disProp && disProp.value?.value === true, JSON.stringify(disProp));
} else {
  console.log("SIN-AX AC1 deshabilitado: contraste AX omitido (declarado)");
}

// Orden de tabulación observable antes del diálogo.
const tabBefore = await ok.evaluate(TAB_ORDER);
console.log("tab-before=" + JSON.stringify(tabBefore));
check("AC1 tabulación incluye orden esperado", JSON.stringify(tabBefore) === JSON.stringify(["enlace-ok", "aceptar", "abrir-ok", "sin-nombre"]), JSON.stringify(tabBefore));

// Secuencia real por teclado desde abrir-ok: Tab → sin-nombre.
await ok.evaluate(`document.getElementById("abrir-ok").focus()`);
await keyTab(ok.sessionId);
const afterTab = await ok.evaluate(activeIdExpr);
check("AC1 Tab real avanza al siguiente control", afterTab === "sin-nombre", afterTab);

// ── AC2: modal correcto devuelve el foco y conserva la tabulación ──
await ok.evaluate(`document.getElementById("abrir-ok").focus()`);
await ok.evaluate(`document.getElementById("abrir-ok").click()`);
await waitFor(ok.evaluate, `document.activeElement && document.activeElement.id === "dlg-ok-accion"`, "foco en el diálogo correcto");
if (withAx) {
  const axDlg = await axFindByName(ok.sessionId, "Diálogo correcto");
  check("AC2 diálogo correcto: nodo AX role=dialog", axDlg?.role?.value === "dialog", axDlg?.role?.value);
  await crossCheckFocused(ok.sessionId, ok.evaluate, "AC2 dentro del diálogo");
}
// La trampa contiene la tabulación: 3 Tab y sigue dentro.
const seqOk = [];
for (let i = 0; i < 3; i++) {
  await keyTab(ok.sessionId);
  seqOk.push(await ok.evaluate(activeIdExpr));
}
console.log("seq-ok=" + JSON.stringify(seqOk));
const escOk = await ok.evaluate(
  `window.__begiraAxFactory.tabEscape(${JSON.stringify(seqOk)}, ["dlg-ok-accion", "dlg-ok-cerrar"])`,
);
check("AC2 diálogo correcto: Tab no escapa", escOk?.escapes === false, JSON.stringify(escOk));

await ok.evaluate(`document.getElementById("dlg-ok-cerrar").click()`);
await waitFor(ok.evaluate, `document.activeElement && document.activeElement.id === "abrir-ok"`, "retorno al origen (correcto)", 5000).catch(() => null);
const afterOkId = await ok.evaluate(activeIdExpr);
const tabAfterOk = await ok.evaluate(TAB_ORDER);
const verdictOk = await ok.evaluate(
  `window.__begiraAxFactory.evaluateDialogReturn({originId: "abrir-ok", afterCloseId: ${JSON.stringify(afterOkId)}, tabOrderBefore: ${JSON.stringify(tabBefore)}, tabOrderAfter: ${JSON.stringify(tabAfterOk)}})`,
);
console.log("verdict-ok=" + JSON.stringify(verdictOk));
check("AC2 correcto: el foco vuelve al origen", verdictOk?.returnsFocus === true, `afterClose=${afterOkId}`);
check("AC2 correcto: orden de tabulación conservado", verdictOk?.tabOrderPreserved === true, JSON.stringify(tabAfterOk));

// ── AC2 adverso: modal roto NO devuelve (hallazgo, no éxito) ──
const roto = await openPage(`${base}/tests/pages/ax-dialog-roto.html`);
if (withAx) await send("Accessibility.enable", {}, roto.sessionId);
const tabRotoBefore = await roto.evaluate(TAB_ORDER);
await roto.evaluate(`document.getElementById("abrir-roto").click()`);
await waitFor(roto.evaluate, `document.activeElement && document.activeElement.id === "dlg-roto-accion"`, "foco en el diálogo roto");
if (withAx) await crossCheckFocused(roto.sessionId, roto.evaluate, "AC2 roto dentro");
await roto.evaluate(`document.getElementById("dlg-roto-cerrar").click()`);
await sleep(300);
const afterRotoId = await roto.evaluate(activeIdExpr);
const tabRotoAfter = await roto.evaluate(TAB_ORDER);
const verdictRoto = await roto.evaluate(
  `window.__begiraAxFactory.evaluateDialogReturn({originId: "abrir-roto", afterCloseId: ${JSON.stringify(afterRotoId)}, tabOrderBefore: ${JSON.stringify(tabRotoBefore)}, tabOrderAfter: ${JSON.stringify(tabRotoAfter)}})`,
);
console.log("verdict-roto=" + JSON.stringify(verdictRoto));
check("AC2 roto: detectado que NO vuelve al origen", verdictRoto?.returnsFocus === false && afterRotoId === "btn-destino-roto", `afterClose=${afterRotoId}`);
check("AC2 roto: hallazgo declarado sin enmascarar", verdictRoto?.returnsFocus === false, "returnsFocus=false es el resultado esperado del ensayo roto");

// ── AC2 adverso: tabulación que se sale del diálogo sin trampa ──
const suelto = await openPage(`${base}/tests/pages/ax-dialog-sin-trampa.html`);
if (withAx) await send("Accessibility.enable", {}, suelto.sessionId);
await suelto.evaluate(`document.getElementById("abrir-suelto").click()`);
await waitFor(suelto.evaluate, `document.activeElement && document.activeElement.id === "dlg-suelto-primero"`, "foco en el diálogo sin trampa");
const seqSuelto = [await suelto.evaluate(activeIdExpr)];
for (let i = 0; i < 4; i++) {
  await keyTab(suelto.sessionId);
  const now = await suelto.evaluate(activeIdExpr);
  seqSuelto.push(now);
  if (!now.startsWith("dlg-suelto")) break;
}
console.log("seq-sin-trampa=" + JSON.stringify(seqSuelto));
const escSuelto = await suelto.evaluate(
  `window.__begiraAxFactory.tabEscape(${JSON.stringify(seqSuelto)}, ["dlg-suelto-primero", "dlg-suelto-cerrar"])`,
);
check("AC2 sin-trampa: la salida del diálogo se detecta", escSuelto?.escapes === true, JSON.stringify(escSuelto));

// ── AC3: panel por teclado sin robar el foco ──
// La página observada conserva su foco mientras el panel navega.
await ok.evaluate(`document.getElementById("abrir-ok").focus()`);
const observadoAntes = await ok.evaluate(activeIdExpr);
const panel = await openPage(`${base}/tests/pages/ax-panel.html`);
const rows = [inspAbrir, inspAceptar, inspSin].map((r) => ({
  label: `${r.role} · ${r.name == null ? "(sin nombre)" : r.name}`,
}));
await panel.evaluate(`window.__begiraPanel.setRows(${JSON.stringify(rows)})`);
await panel.evaluate(`document.getElementById("panel").focus()`);
const panelActiveAntes = await panel.evaluate(activeIdExpr);
await keyNamed(panel.sessionId, "ArrowDown", "ArrowDown", 40);
await keyNamed(panel.sessionId, "ArrowDown", "ArrowDown", 40);
await keyNamed(panel.sessionId, "End", "End", 35);
await keyNamed(panel.sessionId, "Home", "Home", 36);
await keyNamed(panel.sessionId, "ArrowDown", "ArrowDown", 40);
const panelState = await panel.evaluate(`window.__begiraPanel.getState()`);
const panelDesc = await panel.evaluate(`document.getElementById("panel").getAttribute("aria-activedescendant")`);
await keyNamed(panel.sessionId, "Enter", "Enter", 13);
const activaciones = await panel.evaluate(`window.__activaciones`);
const panelActiveDespues = await panel.evaluate(activeIdExpr);
const observadoDespues = await ok.evaluate(activeIdExpr);
console.log(`panel=${JSON.stringify({ state: panelState, desc: panelDesc, activaciones, panelActiveAntes, panelActiveDespues, observadoAntes, observadoDespues })}`);
check("AC3 panel: flechas mueven la selección anunciada", panelState?.index === 1 && panelDesc === "ax-row-1", JSON.stringify(panelState));
check("AC3 panel: Enter activa sin mover foco", Array.isArray(activaciones) && activaciones.length === 1 && activaciones[0].index === 1, JSON.stringify(activaciones));
check("AC3 panel: su propio foco no se mueve", panelActiveAntes === "panel" && panelActiveDespues === "panel", `${panelActiveAntes}→${panelActiveDespues}`);
check("AC3 panel: foco de la página observada intacto", observadoAntes === "abrir-ok" && observadoDespues === "abrir-ok", `${observadoAntes}→${observadoDespues}`);

// ── BEG-093: identidad anónima ante reordenación con Tab real ──
// Dos botones SIN id y SIN texto: rol y nombre coinciden (null),
// así que solo la identidad del nodo en el documento puede decir
// si la secuencia cambió al reordenarlos. Las referencias A/B se
// guardan en window solo para observar el foco real por Tab.
await ok.evaluate(`(() => {
  const a = document.createElement("button"); a.type = "button";
  const b = document.createElement("button"); b.type = "button";
  document.body.appendChild(a); document.body.appendChild(b);
  window.__beg093A = a; window.__beg093B = b;
  return "creados";
})()`);
const QUIEN = `document.activeElement === window.__beg093A ? "A"
  : document.activeElement === window.__beg093B ? "B" : "otro"`;
const inspAnon = await ok.evaluate(
  `window.__begiraAxFactory.inspectElement(document, window.__beg093A)`,
);
check("BEG-093: botones anónimos idénticos (sin nombre accesible)", inspAnon?.name === null && inspAnon?.id === "", JSON.stringify(inspAnon?.name));
const ordenAnonAntes = await ok.evaluate(TAB_ORDER);
const anonAntes = (ordenAnonAntes || []).filter((t) => String(t).startsWith("button#"));
console.log("beg093-orden-antes=" + JSON.stringify(ordenAnonAntes));
check("BEG-093: dos tokens propios y distintos para los anónimos", anonAntes.length === 2 && anonAntes[0] !== anonAntes[1], JSON.stringify(anonAntes));
// Control sin cambios: recolectar otra vez conserva la secuencia.
const ordenControl = await ok.evaluate(TAB_ORDER);
check("BEG-093 control: sin cambios la secuencia se conserva", JSON.stringify(ordenControl) === JSON.stringify(ordenAnonAntes));
// Tab real antes de reordenar: A -> B.
await ok.evaluate(`window.__beg093A.focus()`);
await keyTab(ok.sessionId);
const tabAntesQui = await ok.evaluate(QUIEN);
check("BEG-093: Tab real antes va de A a B", tabAntesQui === "B", tabAntesQui);
// Reordenación real en el DOM: B pasa delante de A.
await ok.evaluate(`document.body.insertBefore(window.__beg093B, window.__beg093A)`);
const ordenAnonDespues = await ok.evaluate(TAB_ORDER);
const anonDespues = (ordenAnonDespues || []).filter((t) => String(t).startsWith("button#"));
console.log("beg093-orden-despues=" + JSON.stringify(ordenAnonDespues));
check("BEG-093: reordenar altera la secuencia (tokens invertidos)", JSON.stringify(anonDespues) === JSON.stringify([anonAntes[1], anonAntes[0]]), JSON.stringify(anonDespues));
// Tab real después de reordenar: B -> A.
await ok.evaluate(`window.__beg093B.focus()`);
await keyTab(ok.sessionId);
const tabDespuesQui = await ok.evaluate(QUIEN);
check("BEG-093: Tab real después va de B a A", tabDespuesQui === "A", tabDespuesQui);
// Sustitución: un botón nuevo e idéntico recibe identidad nueva;
// el de B se conserva.
await ok.evaluate(`(() => {
  const c = document.createElement("button"); c.type = "button";
  window.__beg093A.remove(); document.body.appendChild(c);
  window.__beg093C = c;
  return "sustituido";
})()`);
const ordenSustituida = await ok.evaluate(TAB_ORDER);
const anonSust = (ordenSustituida || []).filter((t) => String(t).startsWith("button#"));
console.log("beg093-orden-sustituida=" + JSON.stringify(ordenSustituida));
check(
  "BEG-093: sustituir informa identidad nueva y conserva la otra",
  anonSust.length === 2 && !anonAntes.includes(anonSust[1]) && anonSust.includes(anonAntes[1]),
  JSON.stringify(anonSust),
);
// Navegación nueva: target nuevo con reinyección; ningún token heredado.
const navegada = await openPage(`${base}/tests/pages/ax-dialog-ok.html`);
await navegada.evaluate(`(() => {
  const a = document.createElement("button"); a.type = "button";
  const b = document.createElement("button"); b.type = "button";
  document.body.appendChild(a); document.body.appendChild(b);
  return "creados";
})()`);
const ordenNavegada = await navegada.evaluate(TAB_ORDER);
const anonNavegada = (ordenNavegada || []).filter((t) => String(t).startsWith("button#"));
console.log("beg093-orden-navegacion-nueva=" + JSON.stringify(ordenNavegada));
check(
  "BEG-093 AC3: la navegación nueva no hereda identidades anteriores",
  anonNavegada.length === 2 && anonNavegada.every((t) => !anonAntes.includes(t) && !anonSust.includes(t)),
  JSON.stringify(anonNavegada),
);
// Limpieza: la página observada vuelve a su estado (sin anónimos).
await ok.evaluate(`(() => {
  if (window.__beg093B) window.__beg093B.remove();
  if (window.__beg093C) window.__beg093C.remove();
  document.getElementById("abrir-ok").focus();
  return "limpio";
})()`);

// ── Declaraciones de ausencia (nunca locución) ──
if (withAx) {
  const axFinal = await axFocused(ok.sessionId);
  declare("AX presente en este modo (contraste realizado)", axFinal.ok === true, axFinal.ok ? "" : String(axFinal.error));
} else {
  const axAusente = await axFocused(ok.sessionId);
  declare(
    "sin-ax: AX ausente (simulado) declarado sin datos fingidos",
    axAusente.ok === false,
    `error=${axAusente.error}`,
  );
}
console.log("declaraciones: lector-real=ausente locucion=no-afirmada perfil=qa-aislado debugger-en-pestana-cotidiana=no");
declare("locución no afirmada en ninguna comprobación", true, "solo rol/nombre/estado/foco y árbol AX");

console.log(`verdict=${failures === 0 ? "PASS" : "FAIL"}`);
ws.close();
process.exit(failures === 0 ? 0 : 1);
