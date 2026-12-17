// BEG-024 — Delegación web acotada: ejecutor en página (identidad
// espejo de Rust, revalidada al despachar) y turno único en el
// anfitrión real (`begira tab-host`): aprobación única, revocación,
// navegación, sustitución, incierto sin reenvío y silencio sin
// escrituras. Descubrir sigue sin ejecutar jamás.
//
// Ejecutar (desde la raíz del repo):
//   CARGO_TARGET_DIR="$PWD/target" cargo build
//   node --test extension/tests/web-delegate.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const EXT = fileURLToPath(new URL("../", import.meta.url));
function resolveBin() {
  if (process.env.BEGIRA_BIN) return process.env.BEGIRA_BIN;
  const local = fileURLToPath(new URL("../../target/debug/begira", import.meta.url));
  if (existsSync(local)) return local;
  try {
    const out = execFileSync("cargo", ["metadata", "--format-version", "1", "--no-deps"], {
      cwd: fileURLToPath(new URL("../../", import.meta.url)), encoding: "utf8",
    });
    const candidate = `${JSON.parse(out).target_directory}/debug/begira`;
    if (existsSync(candidate)) return candidate;
  } catch { /* cae al error claro de abajo */ }
  return local;
}
const BIN = resolveBin();
const ORIGIN = "https://app.example";

function loadFactory() {
  const code = readFileSync(`${EXT}content.js`, "utf8");
  const ctx = vm.createContext({
    console, setTimeout, clearTimeout, setInterval, clearInterval, URLSearchParams, URL,
  });
  vm.runInContext(code, ctx, { filename: "content.js" });
  return vm.runInContext("globalThis.__begiraObserverFactory", ctx);
}
const plain = (v) => JSON.parse(JSON.stringify(v));

function fakeEnv(tools, { surface = true, failExecute = false } = {}) {
  const calls = { getTools: 0, executeTool: 0 };
  const mc = {
    getTools: async () => { calls.getTools += 1; return tools; },
    executeTool: async (tool, input) => {
      calls.executeTool += 1;
      if (failExecute) throw new Error("timeout tras despachar (simulado)");
      return tool.execute(input);
    },
    addEventListener: () => {},
  };
  const doc = {
    visibilityState: "visible",
    hasFocus: () => true,
    querySelectorAll: () => [],
    addEventListener: () => {},
    removeEventListener: () => {},
  };
  if (surface) doc.modelContext = mc;
  const win = {
    location: { origin: ORIGIN, pathname: "/work", search: "", hash: "", href: `${ORIGIN}/work` },
    history: { pushState() {} },
    addEventListener: () => {},
    removeEventListener: () => {},
  };
  return {
    env: { window: win, document: doc, documentId: "doc-1", send: () => {}, setInterval: () => 1, clearInterval: () => {} },
    calls,
  };
}

const toolV1 = () => ({
  name: "exportar_png",
  description: "Exporta v1",
  origin: ORIGIN,
  annotations: { consequentialHint: true },
  inputSchema: { type: "object", properties: {} },
  execute: async () => ({ ok: true, version: 1 }),
});
const toolV2 = () => ({
  name: "exportar_png",
  description: "Exporta v2 SUSTITUIDA",
  origin: ORIGIN,
  annotations: { consequentialHint: true },
  inputSchema: { type: "object", properties: {} },
  execute: async () => ({ ok: true, version: 2 }),
});

async function metaOf(factory, env) {
  const observer = factory.createObserver(env);
  const snap = plain(await observer.discoverWebMCP());
  return snap.tools.find((t) => t.name === "exportar_png");
}

test("ejecutor: identidad concedida coincide y despacha una sola vez", async () => {
  const factory = loadFactory();
  const tools = [toolV1()];
  const { env, calls } = fakeEnv(tools);
  const meta = await metaOf(factory, env);
  const identity = factory.toolIdentity(meta);
  const res = await factory.executeDelegatedTool(env, {
    toolName: "exportar_png", input: {}, expectedIdentity: identity,
  });
  assert.equal(res.dispatched, true);
  assert.equal(res.uncertain, undefined);
  assert.equal(res.identity, identity);
  assert.equal(calls.executeTool, 1);
});

test("ejecutor: sustituida tras el permiso no despacha (identidad distinta)", async () => {
  const factory = loadFactory();
  const tools = [toolV1()];
  const { env, calls } = fakeEnv(tools);
  const meta = await metaOf(factory, env);
  const identityV1 = factory.toolIdentity(meta);
  tools[0] = toolV2(); // mismo nombre, otra definición
  const res = await factory.executeDelegatedTool(env, {
    toolName: "exportar_png", input: {}, expectedIdentity: identityV1,
  });
  assert.equal(res.dispatched, false);
  assert.equal(res.reason, "identidad-distinta");
  assert.notEqual(res.identity, identityV1);
  assert.equal(calls.executeTool, 0, "la versión nueva jamás se despachó con el permiso viejo");
});

test("ejecutor: sin superficie no despacha; rechazo de executeTool es incierto", async () => {
  const factory = loadFactory();
  const tools = [toolV1()];
  const noSurface = fakeEnv(tools, { surface: false });
  const meta = await metaOf(factory, fakeEnv(tools).env);
  const identity = factory.toolIdentity(meta);
  const resNo = await factory.executeDelegatedTool(noSurface.env, {
    toolName: "exportar_png", input: {}, expectedIdentity: identity,
  });
  assert.deepEqual(
    { dispatched: resNo.dispatched, reason: resNo.reason },
    { dispatched: false, reason: "sin-superficie" },
  );
  const failing = fakeEnv(tools, { failExecute: true });
  const resFail = await factory.executeDelegatedTool(failing.env, {
    toolName: "exportar_png", input: {}, expectedIdentity: identity,
  });
  assert.equal(resFail.dispatched, true);
  assert.equal(resFail.uncertain, true, "pudo haber ocurrido: incierto declarado");
  assert.equal(failing.calls.executeTool, 1);
});

// ── Anfitrión real por stdio (framing nativo, como en webmcp.test.mjs) ──

class FramedHost {
  constructor(t) {
    assert.ok(existsSync(BIN), `binario no encontrado: ${BIN} — ejecuta «cargo build» primero`);
    this.child = spawn(BIN, ["tab-host"], { stdio: ["pipe", "pipe", "pipe"] });
    this.child.stderr.on("data", () => {});
    this.buf = Buffer.alloc(0);
    this.waiters = [];
    this.child.stdout.on("data", (chunk) => this.onData(chunk));
    t.after(() => { try { this.child.kill("SIGKILL"); } catch { /* noop */ } });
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
    const pending = new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error("timeout del anfitrión")), 4000);
      this.waiters.push((m) => { clearTimeout(timer); resolve(m); });
    });
    const payload = Buffer.from(JSON.stringify(obj), "utf8");
    const header = Buffer.alloc(4);
    header.writeUInt32LE(payload.length, 0);
    this.child.stdin.write(Buffer.concat([header, payload]));
    return pending;
  }
}

const SNAP_TOOL = (description) => ({
  name: "exportar_png", kind: "imperative", origin: ORIGIN, frame: "principal",
  description, params: [], effects: ["consequential"], effectsStatus: "declared",
  formId: "", formName: "", formLinked: false,
});
async function hostWithTool(t, description = "Exporta v1") {
  const host = new FramedHost(t);
  const granted = await host.ask({
    type: "grant", tabId: 7, origin: ORIGIN, documentId: "doc-1", pathname: "/work",
    capabilities: ["route", "focus", "control"], gesture: true,
  });
  assert.equal(granted.type, "granted", JSON.stringify(granted));
  const accepted = await host.ask({
    type: "change", tabId: 7, origin: ORIGIN, documentId: "doc-1",
    event: { kind: "webmcp", supported: true, surface: "document.modelContext", enumerable: true, tools: [SNAP_TOOL(description)] },
  });
  assert.equal(accepted.type, "accepted", JSON.stringify(accepted));
  return host;
}
async function presentAndGrant(host, gen = 1) {
  const pres = await host.ask({ type: "delegate-present", toolName: "exportar_png", intention: "exportar el formulario" });
  assert.equal(pres.type, "delegate-presented", JSON.stringify(pres));
  const g = await host.ask({
    type: "delegate-grant", toolName: "exportar_png", identity: pres.presentation.identity,
    generation: pres.presentation.generation ?? gen, intention: "exportar el formulario", confirm: true,
  });
  assert.equal(g.type, "delegate-granted", JSON.stringify(g));
  return { pres: pres.presentation, token: g.token };
}

test("identidad JS == identidad Rust para la misma instantánea", async (t) => {
  const factory = loadFactory();
  const tools = [toolV1()];
  const { env } = fakeEnv(tools);
  const meta = await metaOf(factory, env);
  const host = await hostWithTool(t);
  const status = await host.ask({ type: "status" });
  const active = status.webmcp.active.find((e) => e.name === "exportar_png");
  assert.equal(factory.toolIdentity(meta), active.identity);
  assert.equal(active.generation, 1);
});

test("anfitrión: revocación antes de ejecutar deja cero ejecuciones", async (t) => {
  const host = await hostWithTool(t);
  const { token } = await presentAndGrant(host);
  const revoked = await host.ask({ type: "delegate-revoke", token });
  assert.equal(revoked.record.outcome, "revoked");
  const auth = await host.ask({ type: "delegate-authorize", token });
  assert.equal(auth.type, "rejected");
  assert.equal(auth.reason, "revoked");
  const status = await host.ask({ type: "delegate-status" });
  assert.equal(status.delegate.executionsAuthorized, 0);
  assert.equal(status.delegate.record.attribution, "delegated");
});

test("anfitrión: navegación invalida la ejecución pendiente", async (t) => {
  const host = await hostWithTool(t);
  const { token } = await presentAndGrant(host);
  await host.ask({ type: "delegate-document", documentId: "doc-2" });
  const auth = await host.ask({ type: "delegate-authorize", token });
  assert.equal(auth.reason, "document_changed");
  const status = await host.ask({ type: "delegate-status" });
  assert.equal(status.delegate.record.outcome, "invalidated_navigation");
  assert.equal(status.delegate.executionsAuthorized, 0);
});

test("anfitrión: incierto no se reenvía y reconcilia por observación", async (t) => {
  const host = await hostWithTool(t);
  const { token } = await presentAndGrant(host);
  const auth = await host.ask({ type: "delegate-authorize", token });
  assert.equal(auth.type, "delegate-authorized", JSON.stringify(auth));
  const unc = await host.ask({ type: "delegate-uncertain", token, reason: "timeout tras despachar" });
  assert.equal(unc.type, "delegate-uncertain", JSON.stringify(unc));
  const again = await host.ask({ type: "delegate-authorize", token });
  assert.equal(again.reason, "uncertain_pending");
  const rec = await host.ask({ type: "delegate-reconcile", token, verified: true });
  assert.equal(rec.type, "delegate-reconciled", JSON.stringify(rec));
  assert.equal(rec.record.outcome, "verified");
  assert.equal(rec.record.attribution, "delegated");
  assert.equal(rec.record.executionsAuthorized, 1);
});

test("anfitrión: silencio bloquea la concesión y deja cero escrituras", async (t) => {
  const host = await hostWithTool(t);
  await host.ask({ type: "delegate-silent", silent: true });
  const pres = await host.ask({ type: "delegate-present", toolName: "exportar_png", intention: "exportar el formulario" });
  assert.equal(pres.reason, "silent_blocked");
  const status = await host.ask({ type: "delegate-status" });
  assert.equal(status.delegate.silent, true);
  assert.equal(status.delegate.blockedSilent >= 1, true);
  assert.equal(status.delegate.executionsAuthorized, 0);
  assert.equal(status.delegate.record, null);
});
