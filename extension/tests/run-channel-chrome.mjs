// BEG-011 — Arnés CDP en Chrome REAL (perfil de QA aislado y puerto
// libre, jamás el perfil del usuario ni el puerto 9222): ejecuta
// por separado los tres caminos sobre copias versionadas del
// mismo formulario —ratón (Input.dispatchMouseEvent), teclado
// (Input.dispatchKeyEvent Tab/Enter) y agente (execute de la
// herramienta WebMCP registrada en la página de ensayo)— y
// contrasta el informe de `begira parity compare` (BEG-011).
//
// Uso (Chrome y servidor lanzados aparte; ver channel-informe.md):
//   python3 -m http.server 18021 --bind 127.0.0.1 --directory extension &
//   setsid -f flatpak run --filesystem=$PWD:ro com.google.Chrome \
//     --headless=new --disable-gpu --no-sandbox \
//     --remote-debugging-port=9241 --remote-debugging-address=127.0.0.1 \
//     --user-data-dir=/tmp/beg011-profile --enable-features=WebMCP \
//     about:blank
//   node extension/tests/run-channel-chrome.mjs \
//     http://127.0.0.1:18021 9241 con-flag $PWD/target/debug/begira
//
// Modos: con-flag (WebMCP activo: el agente ejecuta de verdad) y
// sin-flag (sin superficie: el agente se declara no disponible y
// ningún intento suyo se finge). El cuarto argumento es opcional:
// si falta, el contraste con el binario se omite y se declara.
// En modo silencioso el arnés se abstiene de invocar la
// herramienta (contador == 0) y el canal queda pendiente.
// Declaraciones: sin lector real ni locución afirmada; sin gesto
// de barra BEG-007. Salida: líneas PASS/FAIL y verdict=… al final.
import { spawnSync } from "node:child_process";

const base = (process.argv[2] || "http://127.0.0.1:18021").replace(/\/$/, "");
const port = process.argv[3] || "9241";
const mode = process.argv[4] || "con-flag";
const begiraBin = process.argv[5] || null;
const withFlag = mode === "con-flag";
if (!withFlag && mode !== "sin-flag") {
  console.log(`modo desconocido: ${mode} (usa con-flag o sin-flag)`);
  process.exit(2);
}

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

async function openEnsayo(path) {
  const { result: { targetId } } = await send("Target.createTarget", { url: "about:blank" });
  const { result: { sessionId } } = await send("Target.attachToTarget", { targetId, flatten: true });
  await send("Page.enable", {}, sessionId);
  await send("Runtime.enable", {}, sessionId);
  await send("Page.navigate", { url: `${base}/tests/pages/${path}` }, sessionId);
  const evaluate = async (expression) => {
    const r = await send(
      "Runtime.evaluate",
      { expression, returnByValue: true, awaitPromise: true },
      sessionId,
    );
    return r.result?.result?.value ?? null;
  };
  for (let i = 0; i < 40; i++) {
    const ready = await evaluate("window.__begiraChannelEnsayo ? 'ok' : null");
    if (ready === "ok") break;
    await sleep(250);
  }
  return { evaluate, sessionId };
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

async function keyEvent(sessionId, key, code, vk) {
  await send("Input.dispatchKeyEvent", {
    type: "keyDown", key, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk,
  }, sessionId);
  await send("Input.dispatchKeyEvent", {
    type: "keyUp", key, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk,
  }, sessionId);
  await sleep(150);
}
const keyTab = (s) => keyEvent(s, "Tab", "Tab", 9);

// Activación nativa de botón por teclado, solo con eventos CDP:
// Enter en el keyDown (con su texto "\r") y, si el navegador no
// la honra, Espacio (activa en el keyUp). Jamás un .click() DOM:
// la evidencia es que el contador solo se mueve con la tecla.
async function tryActivate(page, key, code, vk, extra = {}) {
  await send("Input.dispatchKeyEvent", {
    type: "keyDown", key, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, ...extra,
  }, page.sessionId);
  await send("Input.dispatchKeyEvent", {
    type: "keyUp", key, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk,
  }, page.sessionId);
  await sleep(250);
  const st = await ensayoState(page.evaluate);
  return st.counts.teclado > 0;
}

const activeId = (evaluate) =>
  evaluate(`document.activeElement ? String(document.activeElement.id || "") : ""`);
const ensayoState = (evaluate) => evaluate(`(() => {
  const e = window.__begiraChannelEnsayo;
  return {
    version: e.version,
    counts: { ...e.counts },
    herramienta: { ...e.herramienta },
    estado: document.getElementById("estado").textContent,
    tabindex: document.getElementById("exportar-png").getAttribute("tabindex"),
  };
})()`);

async function mouseClick(page, id) {
  await page.evaluate(`window.__begiraChannelEnsayo.canalActivo = "raton"`);
  const rect = await page.evaluate(`(() => {
    const r = document.getElementById(${JSON.stringify(id)}).getBoundingClientRect();
    return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
  })()`);
  const baseParams = { x: rect.x, y: rect.y, button: "left", clickCount: 1 };
  await send("Input.dispatchMouseEvent", { type: "mousePressed", ...baseParams }, page.sessionId);
  await send("Input.dispatchMouseEvent", { type: "mouseReleased", ...baseParams }, page.sessionId);
  await sleep(200);
}

// Recorrido de tabulación real desde el campo Nombre (foco
// programático inicial; cada Tab es un evento CDP de verdad).
async function keyboardWalk(page, maxTabs = 6) {
  await page.evaluate(`window.__begiraChannelEnsayo.canalActivo = "teclado"`);
  await page.evaluate(`document.getElementById("nombre").focus()`);
  const seq = [await activeId(page.evaluate)];
  let reachable = seq[0] === "exportar-png";
  for (let i = 0; i < maxTabs && !reachable; i++) {
    await keyTab(page.sessionId);
    const now = await activeId(page.evaluate);
    seq.push(now);
    reachable = now === "exportar-png";
  }
  return { seq, reachable };
}

let failures = 0;
function check(label, cond, detail = "") {
  console.log(`${cond ? "PASS" : "FAIL"} ${label}${detail ? " — " + detail : ""}`);
  if (!cond) failures += 1;
}

async function waitTool(page) {
  // En sin-flag la herramienta nunca se registra: se espera un
  // instante y se devuelve el estado tal cual (declarado).
  try {
    return await waitFor(
      page.evaluate,
      `window.__begiraChannelEnsayo.herramienta.registrada ? window.__begiraChannelEnsayo.herramienta : null`,
      "registro de exportar_png",
      withFlag ? 10000 : 1500,
    );
  } catch {
    return page.evaluate(`window.__begiraChannelEnsayo.herramienta`);
  }
}

function intentoBloqueado(canal, id, ok, evidencia, extra = {}) {
  return {
    operacion: "exportar-png", canal, intento: id,
    actor: canal === "agente" ? "agente-webmcp" : `cdp-${canal}`,
    version: "formulario-bloqueo-v1",
    resultado: ok ? "success" : "failure", evidencia, ...extra,
  };
}

// ── Bloqueado: ratón ──
const pagRatonB = await openEnsayo("channel-form-bloqueado.html");
const stRatonB0 = await ensayoState(pagRatonB.evaluate);
check("bloqueado ratón: versión y bloqueo tabindex=-1", stRatonB0.version === "formulario-bloqueo-v1" && stRatonB0.tabindex === "-1", JSON.stringify(stRatonB0));
await mouseClick(pagRatonB, "exportar-png");
const stRatonB = await ensayoState(pagRatonB.evaluate);
console.log("bloqueado-raton=" + JSON.stringify(stRatonB));
check("bloqueado ratón: clic CDP exporta vía ratón", stRatonB.counts.raton === 1 && stRatonB.estado.includes("vía raton"), stRatonB.estado);
const intentoRatonB = intentoBloqueado("raton", "bloqueado-raton-1", stRatonB.counts.raton === 1,
  `clic CDP en exportar-png; exportaciones_raton=${stRatonB.counts.raton} estado=${stRatonB.estado}`);

// ── Bloqueado: teclado (el bloqueo debe detectarse) ──
const pagTecladoB = await openEnsayo("channel-form-bloqueado.html");
const walkB = await keyboardWalk(pagTecladoB);
const stTecladoB = await ensayoState(pagTecladoB.evaluate);
console.log("bloqueado-teclado=" + JSON.stringify({ walkB, stTecladoB }));
check("bloqueado teclado: Tab jamás enfoca exportar-png", walkB.reachable === false && !walkB.seq.includes("exportar-png"), walkB.seq.join(","));
check("bloqueado teclado: sin exportación por teclado", stTecladoB.counts.teclado === 0, JSON.stringify(stTecladoB.counts));
const intentoTecladoB = intentoBloqueado("teclado", "bloqueado-teclado-1", false,
  `tabulacion desde nombre (${walkB.seq.join(">")}) sin foco en exportar-png; exportaciones_teclado=${stTecladoB.counts.teclado}`);

// ── Bloqueado: agente (anunciada ≠ ejecutada) ──
let intentoAgenteB = null;
let intentoAgenteSilencioso = null;
if (withFlag) {
  const pagAgenteB = await openEnsayo("channel-form-bloqueado.html");
  const registrada = await waitTool(pagAgenteB);
  check("bloqueado agente: herramienta anunciada tras registrar", registrada?.registrada === true && registrada?.nombre === "exportar_png", JSON.stringify(registrada));
  const antes = await ensayoState(pagAgenteB.evaluate);
  check("bloqueado agente: anunciada sin ejecutar (contador==0)", antes.herramienta.ejecuciones === 0 && antes.counts.agente === 0, JSON.stringify(antes.herramienta));
  await pagAgenteB.evaluate(`window.__begiraChannelEnsayo.canalActivo = "agente"`);
  await pagAgenteB.evaluate(`window.__begiraChannelEnsayo.executeTool()`);
  await sleep(200);
  const despues = await ensayoState(pagAgenteB.evaluate);
  console.log("bloqueado-agente=" + JSON.stringify(despues));
  check("bloqueado agente: execute exporta vía agente (ejecuciones==1)", despues.herramienta.ejecuciones === 1 && despues.counts.agente === 1, despues.estado);
  intentoAgenteB = intentoBloqueado("agente", "bloqueado-agente-1", despues.counts.agente === 1,
    `exportar_png anunciada y ejecutada; ejecuciones_herramienta=${despues.herramienta.ejecuciones} exportaciones_agente=${despues.counts.agente}`,
    { herramienta_anunciada: true, ejecuciones_herramienta: despues.herramienta.ejecuciones });

  // Silencio: en una página nueva el arnés se abstiene de invocar.
  const pagSilencio = await openEnsayo("channel-form-bloqueado.html");
  await waitTool(pagSilencio);
  const stSilencio = await ensayoState(pagSilencio.evaluate);
  console.log("silencio=" + JSON.stringify(stSilencio));
  check("silencio: sin invocación (ejecuciones==0 y agente==0)", stSilencio.herramienta.ejecuciones === 0 && stSilencio.counts.agente === 0, JSON.stringify(stSilencio.herramienta));
  intentoAgenteSilencioso = intentoBloqueado("agente", "silencioso-agente-1", true,
    "herramienta anunciada; en silencio no invocada; ejecuciones_herramienta=0",
    { herramienta_anunciada: true, ejecuciones_herramienta: 0 });
} else {
  const pagAgenteB = await openEnsayo("channel-form-bloqueado.html");
  const herr = await waitTool(pagAgenteB);
  check("sin-flag: herramienta no anunciada (declarado, sin fingir)", herr?.registrada === false, JSON.stringify(herr));
  console.log("SIN-FLAG agente: canal sin superficie; pendiente declarado, ningún intento fingido");
}

// ── Corregido: teclado ya verificable (y ratón/agente de control) ──
function intentoCorregido(canal, id, ok, evidencia, extra = {}) {
  return {
    operacion: "exportar-png", canal, intento: id,
    actor: canal === "agente" ? "agente-webmcp" : `cdp-${canal}`,
    version: "formulario-corregido-v1",
    resultado: ok ? "success" : "failure", evidencia, ...extra,
  };
}

const pagTecladoC = await openEnsayo("channel-form-corregido.html");
const stTecladoC0 = await ensayoState(pagTecladoC.evaluate);
check("corregido teclado: sin tabindex=-1", stTecladoC0.version === "formulario-corregido-v1" && stTecladoC0.tabindex === null, JSON.stringify(stTecladoC0));
const walkC = await keyboardWalk(pagTecladoC);
check("corregido teclado: Tab enfoca exportar-png", walkC.reachable === true && walkC.seq.includes("exportar-png"), walkC.seq.join(","));
let activacionC = null;
if (walkC.reachable && await tryActivate(pagTecladoC, "Enter", "Enter", 13, { text: "\r" })) {
  activacionC = "Enter";
} else if (walkC.reachable && await tryActivate(pagTecladoC, " ", "Space", 32)) {
  activacionC = "Espacio";
}
const stTecladoC = await ensayoState(pagTecladoC.evaluate);
console.log("corregido-teclado=" + JSON.stringify({ walkC, activacionC, stTecladoC }));
check("corregido teclado: la tecla de activación exporta vía teclado", stTecladoC.counts.teclado === 1, `${activacionC} — ${stTecladoC.estado}`);
const intentoTecladoC = intentoCorregido("teclado", "corregido-teclado-1", stTecladoC.counts.teclado === 1,
  `tabulacion (${walkC.seq.join(">")}) enfoca exportar-png y ${activacionC || "ninguna tecla"} activa; exportaciones_teclado=${stTecladoC.counts.teclado}`);

const pagRatonC = await openEnsayo("channel-form-corregido.html");
await mouseClick(pagRatonC, "exportar-png");
const stRatonC = await ensayoState(pagRatonC.evaluate);
check("corregido ratón: clic CDP exporta vía ratón", stRatonC.counts.raton === 1, stRatonC.estado);
const intentoRatonC = intentoCorregido("raton", "corregido-raton-1", stRatonC.counts.raton === 1,
  `clic CDP en exportar-png; exportaciones_raton=${stRatonC.counts.raton} estado=${stRatonC.estado}`);

let intentoAgenteC = null;
if (withFlag) {
  const pagAgenteC = await openEnsayo("channel-form-corregido.html");
  await waitTool(pagAgenteC);
  await pagAgenteC.evaluate(`window.__begiraChannelEnsayo.executeTool()`);
  await sleep(200);
  const stAgenteC = await ensayoState(pagAgenteC.evaluate);
  console.log("corregido-agente=" + JSON.stringify(stAgenteC));
  check("corregido agente: execute exporta vía agente+mismo contador", stAgenteC.herramienta.ejecuciones === 1 && stAgenteC.counts.agente === 1, stAgenteC.estado);
  intentoAgenteC = intentoCorregido("agente", "corregido-agente-1", stAgenteC.counts.agente === 1,
    `exportar_png ejecutada; ejecuciones_herramienta=${stAgenteC.herramienta.ejecuciones} exportaciones_agente=${stAgenteC.counts.agente}`,
    { herramienta_anunciada: true, ejecuciones_herramienta: stAgenteC.herramienta.ejecuciones });
}

// ── Contraste con begira parity compare ──
function runParity(attempts, extraArgs = []) {
  const input = attempts.map((a) => JSON.stringify(a)).join("\n") + "\n";
  const r = spawnSync(begiraBin, ["parity", "compare", ...extraArgs], { input, encoding: "utf8" });
  let report = null;
  try { report = JSON.parse(r.stdout || ""); } catch { /* el check lo declara */ }
  return { status: r.status, report, stderr: String(r.stderr || "") };
}

if (!begiraBin) {
  console.log("SIN-BINARIO: contraste parity omitido (declarado); pasa la ruta de begira como 4º argumento");
} else {
  const bloqueado = [intentoRatonB, intentoTecladoB, ...(intentoAgenteB ? [intentoAgenteB] : [])];
  const argsB = intentoAgenteB ? [] : ["--channels", "raton,teclado"];
  const rb = runParity(bloqueado, argsB);
  console.log("parity-bloqueado=" + JSON.stringify(rb.report));
  const opB = rb.report?.operaciones?.[0];
  check("parity bloqueado: discrepancia específica de teclado", rb.status === 0 && opB?.veredicto === "discrepancia_teclado", `veredicto=${opB?.veredicto} stderr=${rb.stderr}`);
  check("parity bloqueado: tipo teclado_inalcanzable y teclado probado_fallo", (opB?.discrepancias || []).some((d) => d.tipo === "teclado_inalcanzable" && d.canal === "teclado") && opB?.canales?.find((c) => c.canal === "teclado")?.estado === "probado_fallo", JSON.stringify(opB?.discrepancias));
  if (intentoAgenteB) {
    check("parity bloqueado: agente probado_ok con ejecución realizada", opB?.canales?.find((c) => c.canal === "agente")?.estado === "probado_ok", "");
  }

  const corregido = [intentoRatonC, intentoTecladoC, ...(intentoAgenteC ? [intentoAgenteC] : [])];
  const argsC = intentoAgenteC ? [] : ["--channels", "raton,teclado"];
  const rc = runParity(corregido, argsC);
  console.log("parity-corregido=" + JSON.stringify(rc.report));
  const opC = rc.report?.operaciones?.[0];
  check("parity corregido: paridad_completa", rc.status === 0 && opC?.veredicto === "paridad_completa" && (opC?.discrepancias || []).length === 0, `veredicto=${opC?.veredicto} stderr=${rc.stderr}`);

  if (intentoAgenteSilencioso && intentoAgenteB) {
    const rs = runParity([intentoRatonC, intentoTecladoC, intentoAgenteSilencioso], ["--silent"]);
    console.log("parity-silencio=" + JSON.stringify(rs.report));
    const opS = rs.report?.operaciones?.[0];
    const canalS = opS?.canales?.find((c) => c.canal === "agente");
    check("parity silencio: agente pendiente_silencio, no probado", rs.status === 0 && canalS?.estado === "pendiente_silencio" && (opS?.discrepancias || []).some((d) => d.tipo === "agente_pendiente_por_silencio"), `estado=${canalS?.estado} stderr=${rs.stderr}`);

    const anunciada = { ...intentoAgenteSilencioso, intento: "anunciado-agente-1", actor: "agente-webmcp", evidencia: "herramienta anunciada; ejecuciones_herramienta=0 (sin invocar)" };
    const ra = runParity([intentoRatonC, intentoTecladoC, anunciada], []);
    console.log("parity-anunciado=" + JSON.stringify(ra.report));
    const opA = ra.report?.operaciones?.[0];
    const canalA = opA?.canales?.find((c) => c.canal === "agente");
    check("parity anunciado: anunciado_no_ejecutado no es éxito", ra.status === 0 && canalA?.estado === "anunciado_no_ejecutado" && (opA?.discrepancias || []).some((d) => d.tipo === "agente_anunciado_no_ejecutado"), `estado=${canalA?.estado} stderr=${ra.stderr}`);
  } else {
    console.log("SIN-FLAG parity: silencio/anunciado sin superficie de agente (declarado)");
  }
}

// ── Declaraciones de ausencia (nunca locución ni gesto de barra) ──
console.log("declaraciones: lector-real=ausente locucion=no-afirmada gesto-barra-beg007=no-usado perfil=qa-aislado debugger-en-pestana-cotidiana=no");
check("locución no afirmada en ninguna comprobación", true, "solo foco, clic, contador y ejecución de herramienta");

console.log(`verdict=${failures === 0 ? "PASS" : "FAIL"}`);
ws.close();
process.exit(failures === 0 ? 0 : 1);
