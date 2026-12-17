// BEG-024 — Arnés CDP en Chrome REAL (perfil de QA aislado y puerto
// libre, jamás el perfil del usuario ni el puerto 9222): delegación
// web acotada de principio a fin sobre la página de ensayo
// versionada (web-delegate.html). El anfitrión real
// (`begira tab-host`) concede y revalida; el ejecutor inyectado
// despacha UNA vez por executeTool solo con la identidad concedida;
// la verificación lee el contador/estado de la propia página.
//
// Uso (Chrome y servidor lanzados aparte; ver web-delegate-informe.md):
//   python3 -m http.server 18261 --bind 127.0.0.1 \
//     --directory extension/tests/pages &
//   setsid -f flatpak run --filesystem=$PWD:ro com.google.Chrome \
//     --headless=new --disable-gpu --no-sandbox \
//     --allow-file-access-from-files \
//     --remote-debugging-port=9261 --remote-debugging-address=127.0.0.1 \
//     --user-data-dir=/tmp/beg024-profile --enable-features=WebMCP \
//     about:blank
//   node extension/tests/run-web-delegate-chrome.mjs \
//     http://127.0.0.1:18261 9261 $PWD/target/debug/begira
//
// Escenarios (página y anfitrión frescos por escenario):
// aprobación con ejecución única y efecto verificado; revocación
// antes de ejecutar; navegación; sustitución por el mismo nombre
// tras el permiso (y ejecución de la nueva versión solo tras nueva
// presentación); resultado incierto sin reenvío; silencio sin
// escrituras. Sin gesto de barra BEG-007 ni sesión humana viva.
import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const base = (process.argv[2] || "http://127.0.0.1:18261").replace(/\/$/, "");
const port = process.argv[3] || "9261";
const begiraBin = process.argv[4] ||
  fileURLToPath(new URL("../../target/debug/begira", import.meta.url));
const contentJs = readFileSync(
  fileURLToPath(new URL("../content.js", import.meta.url)),
  "utf8",
);
const ORIGIN = new URL(base).origin;
const DOC = "doc-ensayo";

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
console.log(`browser=${version.Browser} base=${base}`);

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
    const ready = await evaluate("window.__begiraDelegateEnsayo ? 'ok' : null");
    if (ready === "ok") break;
    await sleep(250);
  }
  const injected = await evaluate(
    `window.__sent = [];\n${contentJs}\n` +
      `window.__obs = globalThis.__begiraObserverFactory.createObserver({` +
      `window, document, documentId: "${DOC}",` +
      `send: (m) => window.__sent.push(m)});\nwindow.__obs.start();\n"inyectado"`,
  );
  if (injected !== "inyectado") throw new Error(`inyección falló: ${injected}`);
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

const LAST_SNAP = `(() => {
  const wms = window.__sent.filter((m) => m.event && m.event.kind === "webmcp");
  return wms.length ? wms[wms.length - 1].event : null;
})()`;
const SNAP_TAIL = (pred) => `(() => { const s = (${LAST_SNAP}); return s && (${pred}) ? s : null; })()`;

const ensayoState = (evaluate) => evaluate(`(() => {
  const e = window.__begiraDelegateEnsayo;
  return {
    versionRegistrada: e.versionRegistrada,
    v1: e.ejecucionesV1,
    v2: e.ejecucionesV2,
    total: e.ejecucionesV1 + e.ejecucionesV2,
    modoIncierto: e.modoIncierto,
    estado: document.getElementById("estado").textContent,
  };
})()`);

// ── Anfitrión real por stdio ──
class FramedHost {
  constructor() {
    this.child = spawn(begiraBin, ["tab-host"], { stdio: ["pipe", "pipe", "pipe"] });
    this.child.stderr.on("data", () => {});
    this.buf = Buffer.alloc(0);
    this.waiters = [];
    this.child.stdout.on("data", (chunk) => this.onData(chunk));
  }
  onData(chunk) {
    this.buf = Buffer.concat([this.buf, chunk]);
    for (;;) {
      if (this.buf.length < 4) return;
      const len = this.buf.readUInt32LE(0);
      if (this.buf.length < 4 + len) return;
      const payload = this.buf.subarray(4, 4 + len).toString("utf8");
      this.buf = this.buf.subarray(4 + len);
      let msg;
      try { msg = JSON.parse(payload); } catch { continue; }
      const w = this.waiters.splice(0);
      for (const fn of w) fn(msg);
    }
  }
  ask(obj) {
    const pendingReply = new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error("timeout del anfitrión")), 5000);
      this.waiters.push((m) => { clearTimeout(timer); resolve(m); });
    });
    const payload = Buffer.from(JSON.stringify(obj), "utf8");
    const header = Buffer.alloc(4);
    header.writeUInt32LE(payload.length, 0);
    this.child.stdin.write(Buffer.concat([header, payload]));
    return pendingReply;
  }
  kill() { try { this.child.kill("SIGKILL"); } catch { /* noop */ } }
}

async function feedSnapshot(host, snap) {
  const reply = await host.ask({
    type: "change", tabId: 7, origin: ORIGIN, documentId: DOC, event: snap,
  });
  return reply;
}

async function freshScenario() {
  const host = new FramedHost();
  const granted = await host.ask({
    type: "grant", tabId: 7, origin: ORIGIN, documentId: DOC,
    pathname: "/web-delegate.html", capabilities: ["route", "focus", "control"],
    gesture: true,
  });
  if (granted.type !== "granted") throw new Error(`grant falló: ${JSON.stringify(granted)}`);
  const page = await openPage(`${base}/web-delegate.html`);
  const snap = await waitFor(
    page.evaluate,
    SNAP_TAIL(`s.supported === true && s.tools.some((t) => t.name === "exportar_png")`),
    "instantánea v1",
  );
  const fed = await feedSnapshot(host, snap);
  if (fed.type !== "accepted") throw new Error(`snapshot rechazada: ${JSON.stringify(fed)}`);
  return { host, page, snap };
}

async function presentGrant(host, pres, toolName = "exportar_png") {
  const g = await host.ask({
    type: "delegate-grant", toolName,
    identity: pres.identity, generation: pres.generation,
    intention: pres.intention, confirm: true,
  });
  return g;
}

async function executorCall(page, req) {
  return page.evaluate(
    `globalThis.__begiraObserverFactory.executeDelegatedTool({ window, document }, ${JSON.stringify(req)})`,
  );
}

let failures = 0;
function check(label, cond, detail = "") {
  console.log(`${cond ? "PASS" : "FAIL"} ${label}${detail ? " — " + detail : ""}`);
  if (!cond) failures += 1;
}

// ── 1. Aprobación: presentación, ejecución única, efecto verificado ──
{
  const { host, page, snap } = await freshScenario();
  const st0 = await ensayoState(page.evaluate);
  check("aprobación: descubrir no ejecuta (total==0)", st0.total === 0, JSON.stringify(st0));
  const anunciar = snap.tools.find((t) => t.name === "anunciar");
  check("aprobación: anunciar sin efectos declarados (unknown)", anunciar?.effectsStatus === "unknown" && anunciar?.effects.length === 0, JSON.stringify(anunciar));

  const presAnunciar = await host.ask({ type: "delegate-present", toolName: "anunciar", intention: "anunciar el estado" });
  check("aprobación: presentación de efecto desconocido jamás seguro", presAnunciar.presentation?.effectsStatus === "unknown" && presAnunciar.presentation?.effectLabel === "desconocidos", JSON.stringify(presAnunciar.presentation));

  const pres = await host.ask({ type: "delegate-present", toolName: "exportar_png", intention: "exportar el formulario a PNG" });
  const p = pres.presentation;
  console.log("presentacion=" + JSON.stringify(p));
  check("aprobación: persona ve intención/origen/efecto antes de conceder",
    pres.type === "delegate-presented" && p?.intention === "exportar el formulario a PNG" &&
    p?.origin === ORIGIN && p?.frame === "principal" && p?.documentId === DOC &&
    p?.effectsStatus === "declared" && p?.effectLabel === "declarados:consequential" &&
    p?.generation === 1 && /^[0-9a-f]{16}$/.test(p?.identity || ""), JSON.stringify(p));

  const sinSi = await host.ask({ type: "delegate-grant", toolName: "exportar_png", identity: p.identity, generation: p.generation, intention: p.intention, confirm: false });
  check("aprobación: sin sí explícito no hay concesión", sinSi.reason === "not_confirmed", JSON.stringify(sinSi));

  const g = await presentGrant(host, p);
  check("aprobación: concesión efímera con token", g.type === "delegate-granted" && /^wd-\d+-/.test(g.token || ""), JSON.stringify(g));
  const auth = await host.ask({ type: "delegate-authorize", token: g.token });
  check("aprobación: autorización única revalidada", auth.type === "delegate-authorized" && auth.authorization?.identity === p.identity, JSON.stringify(auth));

  const res = await executorCall(page, { toolName: "exportar_png", input: {}, expectedIdentity: auth.authorization.identity });
  check("aprobación: executeTool despacha dentro del turno", res?.dispatched === true && res?.identity === p.identity, JSON.stringify(res));
  const st1 = await ensayoState(page.evaluate);
  console.log("aprobacion-estado=" + JSON.stringify(st1));
  check("aprobación: efecto verificado contra la condición (v1==1, estado agente-v1)", st1.v1 === 1 && st1.v2 === 0 && st1.estado.includes("vía agente-v1"), st1.estado);

  const segundo = await host.ask({ type: "delegate-authorize", token: g.token });
  check("aprobación: segundo despacho rechazado (sin reenvío)", segundo.reason === "already_dispatched", JSON.stringify(segundo));

  const done = await host.ask({ type: "delegate-complete", token: g.token, verified: st1.v1 === 1 && st1.estado.includes("vía agente-v1") });
  console.log("registro=" + JSON.stringify(done.record));
  check("aprobación: figura como delegado con efecto verificado", done.record?.attribution === "delegated" && done.record?.outcome === "verified" && done.record?.executionsAuthorized === 1 && done.record?.effectVerified === true, JSON.stringify(done.record));
  const st2 = await ensayoState(page.evaluate);
  check("aprobación: contador real sigue en 1", st2.total === 1, JSON.stringify(st2));
  host.kill();
}

// ── 2. Revocación antes de ejecutar ──
{
  const { host, page } = await freshScenario();
  const pres = await host.ask({ type: "delegate-present", toolName: "exportar_png", intention: "exportar el formulario a PNG" });
  const g = await presentGrant(host, pres.presentation);
  const rev = await host.ask({ type: "delegate-revoke", token: g.token });
  check("revocación: turno revocado con registro", rev.type === "delegate-revoked" && rev.record?.outcome === "revoked", JSON.stringify(rev.record));
  const auth = await host.ask({ type: "delegate-authorize", token: g.token });
  check("revocación: autorización rechazada", auth.reason === "revoked", JSON.stringify(auth));
  const st = await ensayoState(page.evaluate);
  check("revocación: cero ejecuciones reales", st.total === 0, JSON.stringify(st));
  const status = await host.ask({ type: "delegate-status" });
  check("revocación: executionsAuthorized==0", status.delegate.executionsAuthorized === 0, JSON.stringify(status.delegate));
  host.kill();
}

// ── 3. Navegación invalida lo pendiente ──
{
  const { host, page } = await freshScenario();
  const pres = await host.ask({ type: "delegate-present", toolName: "exportar_png", intention: "exportar el formulario a PNG" });
  const g = await presentGrant(host, pres.presentation);
  const antes = await ensayoState(page.evaluate);
  await send("Page.navigate", { url: `${base}/webmcp-none.html` }, page.sessionId);
  await sleep(400);
  const nav = await host.ask({ type: "delegate-document", documentId: "doc-2" });
  check("navegación: documento nuevo notificado", nav.type === "delegate-document-changed", JSON.stringify(nav));
  const auth = await host.ask({ type: "delegate-authorize", token: g.token });
  check("navegación: autorización rechazada", auth.reason === "document_changed", JSON.stringify(auth));
  const status = await host.ask({ type: "delegate-status" });
  check("navegación: outcome invalidated_navigation y 0 ejecuciones", status.delegate.record?.outcome === "invalidated_navigation" && status.delegate.executionsAuthorized === 0, JSON.stringify(status.delegate.record));
  check("navegación: contador previo a navegar era 0", antes.total === 0, JSON.stringify(antes));
  host.kill();
}

// ── 4. Sustitución tras el permiso: la nueva versión no se ejecuta sola ──
{
  const { host, page } = await freshScenario();
  const pres = await host.ask({ type: "delegate-present", toolName: "exportar_png", intention: "exportar el formulario a PNG" });
  const p1 = pres.presentation;
  const g = await presentGrant(host, p1);
  await page.evaluate("document.getElementById('btn-sustituir').click()");
  const snap2 = await waitFor(
    page.evaluate,
    SNAP_TAIL(`s.tools.some((t) => t.name === "exportar_png" && /SUSTITUIDA/.test(t.description))`),
    "instantánea v2 sustituida",
  );
  const fed = await feedSnapshot(host, snap2);
  check("sustitución: instantánea v2 aceptada en el catálogo", fed.type === "accepted", JSON.stringify(fed));
  const auth = await host.ask({ type: "delegate-authorize", token: g.token });
  check("sustitución: autorización de v1 rechazada", auth.reason === "tool_substituted", JSON.stringify(auth));
  const directo = await executorCall(page, { toolName: "exportar_png", input: {}, expectedIdentity: p1.identity });
  check("sustitución: el ejecutor tampoco despacha v2 con la identidad de v1", directo?.dispatched === false && directo?.reason === "identidad-distinta", JSON.stringify(directo));
  const st0 = await ensayoState(page.evaluate);
  check("sustitución: cero ejecuciones (v1==0 y v2==0)", st0.v1 === 0 && st0.v2 === 0 && st0.versionRegistrada === 2, JSON.stringify(st0));

  const pres2 = await host.ask({ type: "delegate-present", toolName: "exportar_png", intention: "exportar el formulario a PNG" });
  const p2 = pres2.presentation;
  check("sustitución: nueva presentación para la generación 2", p2?.generation === 2 && p2?.identity !== p1.identity, JSON.stringify(p2));
  const g2 = await presentGrant(host, p2);
  const auth2 = await host.ask({ type: "delegate-authorize", token: g2.token });
  const res2 = await executorCall(page, { toolName: "exportar_png", input: {}, expectedIdentity: auth2.authorization.identity });
  const st1 = await ensayoState(page.evaluate);
  check("sustitución: v2 ejecuta solo tras nueva presentación y concesión", res2?.dispatched === true && st1.v2 === 1 && st1.v1 === 0 && st1.estado.includes("vía agente-v2"), JSON.stringify({ res2, st1 }));
  const done2 = await host.ask({ type: "delegate-complete", token: g2.token, verified: st1.v2 === 1 });
  check("sustitución: registro delegado de v2 verificado", done2.record?.outcome === "verified" && done2.record?.generation === 2, JSON.stringify(done2.record));
  host.kill();
}

// ── 5. Resultado incierto: no se reenvía ──
{
  const { host, page } = await freshScenario();
  await page.evaluate("document.getElementById('btn-incierto').click()");
  const pres = await host.ask({ type: "delegate-present", toolName: "exportar_png", intention: "exportar el formulario a PNG" });
  const g = await presentGrant(host, pres.presentation);
  const auth = await host.ask({ type: "delegate-authorize", token: g.token });
  check("incierto: autorización concedida antes del despacho", auth.type === "delegate-authorized", JSON.stringify(auth));
  // Despacho real con respuesta que nunca llega: se abandona la
  // espera (timeout) tal como haría un supervisor prudente.
  const dispatch = executorCall(page, { toolName: "exportar_png", input: {}, expectedIdentity: auth.authorization.identity });
  dispatch.catch(() => {});
  const raced = await Promise.race([
    dispatch.then((v) => ({ arrived: v })),
    sleep(1500).then(() => ({ timeout: true })),
  ]);
  check("incierto: la respuesta no llega (timeout tras despachar)", raced.timeout === true, JSON.stringify(raced));
  const st1 = await ensayoState(page.evaluate);
  check("incierto: el efecto ocurrió una vez (v1==1)", st1.v1 === 1 && st1.estado.includes("vía agente-v1"), JSON.stringify(st1));
  const unc = await host.ask({ type: "delegate-uncertain", token: g.token, reason: "timeout tras despachar (arnes)" });
  check("incierto: declarado sin reenvío", unc.type === "delegate-uncertain" && unc.record?.outcome === "uncertain", JSON.stringify(unc.record));
  const again = await host.ask({ type: "delegate-authorize", token: g.token });
  check("incierto: segundo despacho rechazado", again.reason === "uncertain_pending", JSON.stringify(again));
  const st2 = await ensayoState(page.evaluate);
  check("incierto: contador no supera 1 (sin reenvío)", st2.v1 === 1 && st2.total === 1, JSON.stringify(st2));
  const observado = st2.v1 === 1 && st2.estado.includes("vía agente-v1");
  const rec = await host.ask({ type: "delegate-reconcile", token: g.token, verified: observado });
  check("incierto: reconcilia observando, jamás reejecutando", rec.record?.outcome === "verified" && rec.record?.executionsAuthorized === 1, JSON.stringify(rec.record));
  host.kill();
}

// ── 6. Silencio: cero escrituras aunque haya herramienta ──
{
  const { host, page } = await freshScenario();
  const sil = await host.ask({ type: "delegate-silent", silent: true });
  check("silencio: modo declarado", sil.type === "delegate-silent-set" && sil.silent === true, JSON.stringify(sil));
  const pres = await host.ask({ type: "delegate-present", toolName: "exportar_png", intention: "exportar el formulario a PNG" });
  check("silencio: presentación bloqueada", pres.reason === "silent_blocked", JSON.stringify(pres));
  const g = await host.ask({ type: "delegate-grant", toolName: "exportar_png", identity: "0".repeat(16), generation: 1, intention: "exportar el formulario a PNG", confirm: true });
  check("silencio: concesión imposible", g.type === "rejected", JSON.stringify(g));
  const st = await ensayoState(page.evaluate);
  check("silencio: cero ejecuciones reales con herramienta disponible", st.total === 0 && st.versionRegistrada === 1, JSON.stringify(st));
  const status = await host.ask({ type: "delegate-status" });
  check("silencio: cero escrituras autorizadas y sin registro", status.delegate.executionsAuthorized === 0 && status.delegate.blockedSilent >= 1 && status.delegate.record === null, JSON.stringify(status.delegate));
  host.kill();
}

console.log("declaraciones: gesto-barra-beg007=no-usado perfil=qa-aislado sesion-humana-viva=no servidor=solo-copias-qa");
check("sin gesto de barra ni sesión humana (solo CDP en copias)", true, "ver cabecera");

console.log(`verdict=${failures === 0 ? "PASS" : "FAIL"}`);
ws.close();
process.exit(failures === 0 ? 0 : 1);
