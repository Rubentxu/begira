// BEG-012 — Arnés CDP en Chrome REAL (perfil de QA aislado y puerto
// libre, jamás el perfil del usuario ni el puerto 9222): inyecta la
// biblioteca de inspección (extension/style-inspect.js, solo QA) en
// la página de ensayo versionada y contrasta, contra la superficie
// real del navegador, la correlación geometría/CSS/escala/fuente/
// variante/componente/tema/regla de un texto truncado, la
// clasificación de token (defecto solo con referencia aplicable),
// la desaparición del truncamiento al cambiar el zoom (geometría,
// no defecto de token) y la evidencia visual acotada a la región
// autorizada o omitida con campos excluidos.
//
// Uso (Chrome y servidor lanzados aparte; ver style-informe.md):
//   python3 -m http.server 18012 --bind 127.0.0.1 --directory extension &
//   setsid -f flatpak run com.google.Chrome \
//     --headless=new --disable-gpu --no-sandbox \
//     --remote-debugging-port=9232 --remote-debugging-address=127.0.0.1 \
//     --user-data-dir=/tmp/beg012-profile about:blank
//   node extension/tests/run-style-chrome.mjs http://127.0.0.1:18012 9232
//
// Salida: líneas PASS/FAIL y verdict=… al final. Ninguna captura de
// página completa: la única captura usa clip al rect del elemento.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const base = (process.argv[2] || "http://127.0.0.1:18012").replace(/\/$/, "");
const port = process.argv[3] || "9232";
const styleJs = readFileSync(
  fileURLToPath(new URL("../style-inspect.js", import.meta.url)),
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
console.log(`browser=${version.Browser}`);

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
  await send("Emulation.setDeviceMetricsOverride", {
    width: 800, height: 600, deviceScaleFactor: 1, mobile: false,
  }, sessionId);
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
    const ready = await evaluate("window.__begiraStyleEnsayo ? 'ok' : null");
    if (ready === "ok") break;
    await sleep(250);
  }
  const injected = await evaluate(`${styleJs}\n"inyectado"`);
  if (injected !== "inyectado") throw new Error(`inyección style-inspect falló: ${injected}`);
  return { evaluate, sessionId };
}

let failures = 0;
function check(label, cond, detail = "") {
  console.log(`${cond ? "PASS" : "FAIL"} ${label}${detail ? " — " + detail : ""}`);
  if (!cond) failures += 1;
}

const INSPECT = (id, opts) =>
  `window.__begiraStyleFactory.inspectElement(document, document.getElementById(${JSON.stringify(id)}), ${JSON.stringify(opts || {})})`;

const page = await openPage(`${base}/tests/pages/style-ensayo.html`);
const { evaluate, sessionId } = page;

// ── AC1: correlación completa en tema claro, con defecto afirmado ──
await evaluate(`document.getElementById("truncado-defecto").scrollIntoView({block:"center"})`);
await sleep(200);
const defClaro = await evaluate(INSPECT("truncado-defecto", { visual: true }));
console.log("defecto-claro=" + JSON.stringify(defClaro));
check("AC1 claro: rect medido", defClaro?.geometry?.rect?.width > 0, JSON.stringify(defClaro?.geometry?.rect));
// Tolerancia: headless puede devolver 0.999999999 en vez de 1 exacto.
check("AC1 claro: escala presente", (defClaro?.geometry?.scale?.devicePixelRatio || 0) >= 1 - 1e-6, JSON.stringify(defClaro?.geometry?.scale));
check("AC1 claro: truncado (texto largo)", defClaro?.geometry?.truncation?.isTruncated === true && defClaro?.geometry?.truncation?.axis === "horizontal", JSON.stringify(defClaro?.geometry?.truncation));
check("AC1 claro: medidas de truncamiento", defClaro?.geometry?.truncation?.scrollWidth > defClaro?.geometry?.truncation?.clientWidth, `${defClaro?.geometry?.truncation?.scrollWidth}>${defClaro?.geometry?.truncation?.clientWidth}`);
check("AC1 claro: CSS calculado relevante", defClaro?.computed?.whiteSpace === "nowrap" && defClaro?.computed?.textOverflow === "ellipsis" && !!defClaro?.computed?.fontSize, JSON.stringify(defClaro?.computed));
check("AC1 claro: familia de fuente", /BegiraEnsayo/i.test(defClaro?.computed?.fontFamily || ""), defClaro?.computed?.fontFamily);
check("AC1 claro: fuente cargada comprobada", defClaro?.font?.family && defClaro?.font?.checkLoaded === true, JSON.stringify(defClaro?.font));
check("AC1 claro: variante y componente", defClaro?.variant === "compacta" && defClaro?.component === "tarjeta-titulo", `${defClaro?.variant}/${defClaro?.component}`);
check("AC1 claro: tema claro", defClaro?.theme?.name === "claro", JSON.stringify(defClaro?.theme));
check("AC1 claro: variable de tema resuelta", String(defClaro?.theme?.cssVars?.["--superficie"] || "").length > 0, JSON.stringify(defClaro?.theme?.cssVars));
check(
  "AC1 claro: regla ganadora adjunta",
  (defClaro?.winningRules || []).some((w) => w.declarations && w.declarations["font-size"] === "13px"),
  JSON.stringify(defClaro?.winningRules),
);
check("AC2 defecto: referencia aplicable con desviación real", defClaro?.token?.classification === "token-defect" && defClaro?.token?.isDefect === true && defClaro?.token?.expected === "20px" && defClaro?.token?.actual === "13px", JSON.stringify(defClaro?.token));
check("AC3 defecto: evidencia permitida acotada al rect", defClaro?.visualEvidence?.status === "allowed" && !!defClaro?.visualEvidence?.clip && Math.abs(defClaro.visualEvidence.clip.width - defClaro.geometry.rect.width) <= 1, JSON.stringify(defClaro?.visualEvidence));

// Captura SOLO de la región autorizada (clip al rect, sin página completa).
if (defClaro?.visualEvidence?.status === "allowed") {
  const shot = await send("Page.captureScreenshot", {
    format: "png",
    captureBeyondViewport: false,
    clip: defClaro.visualEvidence.clip,
  }, sessionId);
  const data = shot.result?.data || "";
  check("AC3 captura recortada a la región", data.length > 200, `bytes≈${Math.round(data.length * 3 / 4)}`);
} else {
  check("AC3 captura recortada a la región", false, "sin clip autorizado");
}

// ── BEG-092 cascada en Chromium real: dos selectores ──
// .base (14px, antes) contra #titulo-cascada (20px): el computado
// es 20px y la ganadora debe ser el ID, no la primera casante.
const cascada = await evaluate(INSPECT("titulo-cascada"));
console.log("cascada-beg092=" + JSON.stringify({ computado: cascada?.computed?.fontSize, declaracion: cascada?.declarations?.["font-size"]?.selector, token: cascada?.token }));
check("BEG-092 cascada: estilo computado 20px", cascada?.computed?.fontSize === "20px", cascada?.computed?.fontSize);
check("BEG-092 cascada: ganadora #titulo-cascada", cascada?.token?.rule === "#titulo-cascada" && cascada?.declarations?.["font-size"]?.status === "winner" && cascada?.declarations?.["font-size"]?.selector === "#titulo-cascada", JSON.stringify(cascada?.token));
check("BEG-092 cascada: .base queda solo como candidata", (cascada?.candidateRules || []).some((r) => r.selector === ".base") && !(cascada?.winningRules || []).some((r) => r.selector === ".base" && r.declarations?.["font-size"] === "14px"), JSON.stringify(cascada?.winningRules));
check("BEG-092 cascada: token conforme con la ganadora", cascada?.token?.classification === "conforming" && cascada?.token?.isDefect === false, JSON.stringify(cascada?.token));
// #titulo-inverso (22px, primero) contra .despues (12px, después):
// la especificidad del ID vence aunque la clase vaya luego.
const inverso = await evaluate(INSPECT("titulo-inverso"));
console.log("inverso-beg092=" + JSON.stringify({ computado: inverso?.computed?.fontSize, token: inverso?.token }));
check("BEG-092 inverso: computado 22px y ganadora por especificidad", inverso?.computed?.fontSize === "22px" && inverso?.token?.rule === "#titulo-inverso", JSON.stringify(inverso?.token));
// em contra el padre real: hijo 1.25em de un padre de 20px = 25px.
const emHijo = await evaluate(INSPECT("em-hijo"));
console.log("em-beg092=" + JSON.stringify({ computado: emHijo?.computed?.fontSize, token: emHijo?.token }));
check("BEG-092 em: computado 25px resuelto contra el padre (20px)", emHijo?.computed?.fontSize === "25px" && emHijo?.token?.emBasePx === 20 && emHijo?.token?.classification === "conforming" && emHijo?.token?.rule === ".em-hijo", JSON.stringify(emHijo?.token));

// ── AC1/AC2: sin referencia aplicable → propuesta, jamás error ──
const prop = await evaluate(INSPECT("truncado-propuesta"));
console.log("propuesta=" + JSON.stringify(prop?.token));
check("AC2 sin referencia: propuesta de diseño", prop?.token?.classification === "design-proposal" && prop?.token?.isDefect === false, JSON.stringify(prop?.token));
check("AC2 sin referencia: aun truncado no es defecto", prop?.geometry?.truncation?.isTruncated === true && prop?.token?.isDefect === false);

// ── AC1: control negativo sin truncamiento ──
const control = await evaluate(INSPECT("control-negativo"));
console.log("control=" + JSON.stringify(control?.geometry?.truncation));
check("control negativo: sin truncamiento", control?.geometry?.truncation?.isTruncated === false && control?.geometry?.truncation?.horizontalOverflow === false, JSON.stringify(control?.geometry?.truncation));

// ── AC1: segundo tema (oscuro por clase) ──
await evaluate(`document.documentElement.classList.remove("tema-claro"); document.documentElement.classList.add("tema-oscuro")`);
await sleep(150);
const defOscuro = await evaluate(INSPECT("truncado-defecto"));
console.log("defecto-oscuro-tema=" + JSON.stringify(defOscuro?.theme));
check("AC1 oscuro: tema oscuro", defOscuro?.theme?.name === "oscuro", defOscuro?.theme?.name);
check(
  "AC1 oscuro: variable de tema distinta",
  defOscuro?.theme?.cssVars?.["--superficie"] !== defClaro?.theme?.cssVars?.["--superficie"],
  `${defClaro?.theme?.cssVars?.["--superficie"]} → ${defOscuro?.theme?.cssVars?.["--superficie"]}`,
);
check("AC1 oscuro: sigue truncado y correlacionado", defOscuro?.geometry?.truncation?.isTruncated === true && defOscuro?.computed?.whiteSpace === "nowrap");
await evaluate(`document.documentElement.classList.remove("tema-oscuro"); document.documentElement.classList.add("tema-claro")`);

// ── Adverso zoom: el truncamiento desaparece al ensanchar (geometría) ──
// La caja es 50vw: con viewport ancho calculado desde el scrollWidth
// medido, el contenido cabe. La clasificación no se convierte en
// defecto de token: en la propuesta sigue siendo propuesta.
const antesZoom = await evaluate(INSPECT("truncado-propuesta"));
const scrollW = antesZoom?.geometry?.truncation?.scrollWidth || 0;
const wideWidth = Math.min(6000, Math.ceil(scrollW / 0.5) + 400);
await send("Emulation.setDeviceMetricsOverride", {
  width: wideWidth, height: 900, deviceScaleFactor: 2, mobile: false,
}, sessionId);
await sleep(300);
const despuesZoom = await evaluate(INSPECT("truncado-propuesta"));
console.log(`zoom=viewport ${800}→${wideWidth} dpr=${despuesZoom?.geometry?.scale?.devicePixelRatio} truncado=${antesZoom?.geometry?.truncation?.isTruncated}→${despuesZoom?.geometry?.truncation?.isTruncated}`);
// Tolerancia: la emulación devuelve 1.999999998 en vez de 2 exacto.
check("zoom distinto: escala DPR=2 aplicada", Math.abs((despuesZoom?.geometry?.scale?.devicePixelRatio || 0) - 2) < 1e-6, JSON.stringify(despuesZoom?.geometry?.scale));
check("zoom adverso: el truncamiento desaparece por geometría", antesZoom?.geometry?.truncation?.isTruncated === true && despuesZoom?.geometry?.truncation?.isTruncated === false, JSON.stringify(despuesZoom?.geometry?.truncation));
check("zoom adverso: no se convierte en defecto de token", despuesZoom?.token?.classification === "design-proposal" && despuesZoom?.token?.isDefect === false, JSON.stringify(despuesZoom?.token));
const cascadaZoom = await evaluate(INSPECT("titulo-cascada"));
check("BEG-092 zoom: con otro zoom la ganadora y la conformidad no cambian", cascadaZoom?.token?.rule === "#titulo-cascada" && cascadaZoom?.token?.classification === "conforming" && cascadaZoom?.component === "tarjeta-titulo", JSON.stringify({ token: cascadaZoom?.token, component: cascadaZoom?.component }));
await send("Emulation.setDeviceMetricsOverride", {
  width: 800, height: 600, deviceScaleFactor: 1, mobile: false,
}, sessionId);
await sleep(200);

// ── AC3 adverso: campo excluido dentro de la región ──
const excluido = await evaluate(INSPECT("truncado-excluido", { visual: true }));
console.log("excluido-visual=" + JSON.stringify(excluido?.visualEvidence));
check("AC3 excluido: evidencia visual omitida", excluido?.visualEvidence?.status === "omitted-excluded-fields" && excluido?.visualEvidence?.clip === null, JSON.stringify(excluido?.visualEvidence));
check("AC3 excluido: razón obligada", excluido?.visualEvidence?.reason === "evidencia visual omitida: región con campos excluidos", excluido?.visualEvidence?.reason);
check("AC3 excluido: el resto sigue íntegro", !!excluido?.computed && !!excluido?.geometry && excluido?.component === "bloque-mixto", JSON.stringify({ computed: excluido?.computed, component: excluido?.component }));
check("AC3 excluido: ningún valor de campo filtrado", !JSON.stringify(excluido).includes("VALOR_EXCLUIDO"), "sin valores en la salida");

console.log("declaraciones: perfil=qa-aislado debugger-en-pestana-cotidiana=no capturas=pagina-completa-nunca solo-clip-al-rect");
console.log(`verdict=${failures === 0 ? "PASS" : "FAIL"}`);
ws.close();
process.exit(failures === 0 ? 0 : 1);
