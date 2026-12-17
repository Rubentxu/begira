// BEG-007 — Harnés Node: service worker + observador con APIs
// chrome.* simuladas; el anfitrión Native Messaging es el binario
// real (`begira tab-host`) por stdio con frames LE+JSON.
//
// Ejecutar (desde la raíz del repo):
//   CARGO_TARGET_DIR="$PWD/target" cargo build
//   node --test "extension/tests/*.test.mjs"
// (target local: con target-dir global compartido entre worktrees,
// el binario «begira» puede ser el de otro worker — ver README).
//
// Cubre: sin gesto no hay observación; gesto comparte UNA pestaña;
// otra pestaña, iframe no autorizado, otro origen y navegación
// (documentId viejo / tabs.onUpdated loading) no heredan; ningún
// valor de formulario ni cuerpo de red cruza la frontera; el panel
// refleja estado; reconexión del anfitrión; dejar de compartir.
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
  // El target-dir puede estar redirigido (config de cargo): metadata manda.
  try {
    const out = execFileSync("cargo", ["metadata", "--format-version", "1", "--no-deps"], {
      cwd: fileURLToPath(new URL("../../", import.meta.url)),
      encoding: "utf8",
    });
    const candidate = `${JSON.parse(out).target_directory}/debug/begira`;
    if (existsSync(candidate)) return candidate;
  } catch { /* cae al error claro de abajo */ }
  return local;
}
const BIN = resolveBin();
const SECRET = "SECRET_FORM_VALUE_XYZ";
const TAB = { id: 7, url: "https://app.example/work?session=SECRET_COOKIE" };
const PROBE = {
  documentId: "doc-1",
  origin: "https://app.example",
  pathname: "/work",
  queryKeys: ["session"],
  capabilities: ["route", "focus", "control"],
  subFrameCount: 2,
  hasHistory: true,
};

function loadModule(file, extraGlobals = {}) {
  const code = readFileSync(file, "utf8");
  const ctx = vm.createContext({
    console, setTimeout, clearTimeout, setInterval, clearInterval,
    URLSearchParams, URL, ...extraGlobals,
  });
  vm.runInContext(code, ctx, { filename: file });
  return vm.runInContext("globalThis", ctx);
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function waitFor(fn, ms = 4000) {
  const deadline = Date.now() + ms;
  while (Date.now() < deadline) {
    if (fn()) return true;
    await sleep(10);
  }
  return fn();
}

// ── Anfitrión real por stdio (frames LE) ──────────────────────────
class FramedHost {
  constructor() {
    assert.ok(existsSync(BIN), `binario no encontrado: ${BIN} — ejecuta «cargo build» primero`);
    this.child = spawn(BIN, ["tab-host"], { stdio: ["pipe", "pipe", "pipe"] });
    this.child.stderr.on("data", () => {});
    this.buf = Buffer.alloc(0);
    this.sent = [];
    this.replies = [];
    this.portListeners = [];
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
      this.replies.push(msg);
      for (const fn of this.portListeners) fn(msg);
      const waiters = this.waiters.splice(0);
      for (const w of waiters) w(msg);
    }
  }
  post(obj) {
    const payload = Buffer.from(JSON.stringify(obj), "utf8");
    const header = Buffer.alloc(4);
    header.writeUInt32LE(payload.length, 0);
    this.sent.push(obj);
    this.child.stdin.write(Buffer.concat([header, payload]));
  }
  nextReply() {
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error("timeout esperando reply del host")), 4000);
      this.waiters.push((m) => { clearTimeout(timer); resolve(m); });
    });
  }
  makePort() {
    const host = this;
    const disconnectListeners = [];
    const port = {
      postMessage: (obj) => host.post(obj),
      onMessage: { addListener: (fn) => host.portListeners.push(fn) },
      onDisconnect: { addListener: (fn) => disconnectListeners.push(fn) },
      disconnect: () => {},
      _fireDisconnect: () => { for (const fn of disconnectListeners) fn(); },
    };
    return port;
  }
  kill() { try { this.child.kill("SIGKILL"); } catch { /* noop */ } }
}

// ── chrome.* simulado ─────────────────────────────────────────────
function fakeChrome({ makeHost }) {
  const injected = [];
  const contentStops = [];
  const updatedListeners = [];
  const removedListeners = [];
  const fake = {
    injected, contentStops, updatedListeners, removedListeners,
    lastPort: null,
    api: {
      runtime: {
        getManifest: () => ({ manifest_version: 3 }),
        onMessage: { addListener: () => {} },
        connectNative: (name) => {
          assert.equal(name, "com.begira.tab");
          fake.lastPort = makeHost().makePort();
          return fake.lastPort;
        },
      },
      tabs: {
        query: async () => [TAB],
        sendMessage: async (tabId, msg) => {
          if (msg.type === "begira-probe") return PROBE;
          if (msg.type === "begira-stop") { contentStops.push(tabId); return {}; }
          return {};
        },
        onUpdated: { addListener: (fn) => updatedListeners.push(fn) },
        onRemoved: { addListener: (fn) => removedListeners.push(fn) },
      },
      scripting: {
        executeScript: async (opts) => {
          injected.push(opts);
          return [{}];
        },
      },
    },
  };
  return fake;
}

function loadBackground() {
  const g = loadModule(`${EXT}background.js`);
  return g.__begiraBackgroundFactory;
}

function sender(overrides = {}) {
  return {
    tab: { id: TAB.id },
    frameId: 0,
    url: "https://app.example/work",
    ...overrides,
  };
}
function changeMsg(event, docId = "doc-1") {
  return { type: "begira-change", documentId: docId, event };
}
const ROUTE = { kind: "route", pathname: "/next", queryKeys: ["id"] };

async function shareFixture(t) {
  const hosts = [];
  const fake = fakeChrome({ makeHost: () => { const h = new FramedHost(); hosts.push(h); return h; } });
  const factory = loadBackground();
  const bg = factory.createBackground(fake.api, {
    setTimeoutFn: (fn) => { fn(); return 0; },
    clearTimeout: () => {},
    reconnectDelayMs: 0,
  });
  bg.wire();
  const reply = await bg.shareActiveTab();
  assert.equal(reply.ok, true, JSON.stringify(reply));
  const host = hosts[0];
  assert.ok(await waitFor(() => bg.getState().lastHostReply?.type === "granted"),
    "el anfitrión debió conceder");
  t.after(() => hosts.forEach((h) => h.kill()));
  return { bg, fake, hosts, host };
}

test("sin gesto no hay observación ni mensajes al anfitrión", async (t) => {
  const hosts = [];
  const fake = fakeChrome({ makeHost: () => { const h = new FramedHost(); hosts.push(h); return h; } });
  const bg = loadBackground().createBackground(fake.api);
  t.after(() => hosts.forEach((h) => h.kill()));
  assert.equal(bg.getState().sharing, false);
  assert.equal(bg.handleContentMessage(changeMsg(ROUTE), sender()), "no-active-grant");
  assert.equal(hosts.length, 0, "no debió abrirse puerto al anfitrión");
  assert.equal(fake.injected.length, 0, "no debió inyectarse el observador");
});

test("gesto explícito comparte solo esta pestaña y su documento", async (t) => {
  const { bg, fake, host } = await shareFixture(t);
  const state = bg.getState();
  assert.equal(state.sharing, true);
  assert.equal(state.tabId, TAB.id);
  assert.equal(state.origin, "https://app.example");
  assert.equal(state.documentId, "doc-1");
  assert.deepEqual(JSON.parse(JSON.stringify(state.capabilities)), ["route", "focus", "control"]);
  assert.equal(state.subFrameCount, 2);
  assert.equal(fake.injected.length, 1);
  assert.deepEqual(
    JSON.parse(JSON.stringify(fake.injected[0].target.frameIds)), [0],
    "solo marco principal",
  );
  const grant = host.sent.find((m) => m.type === "grant");
  assert.ok(grant && grant.gesture === true && grant.tabId === TAB.id);
  // Cambio válido llega al anfitrión y se acepta (seq 1).
  assert.equal(bg.handleContentMessage(changeMsg(ROUTE), sender()), "accepted");
  assert.ok(await waitFor(() => bg.getState().lastHostReply?.type === "accepted"));
  assert.equal(bg.getState().pathname, "/next");
  // El valor de la query original jamás cruzó: solo nombres de clave.
  assert.ok(!JSON.stringify(host.sent).includes("SECRET"));
});

test("otra pestaña, iframe, otro origen y otro documento no heredan", async (t) => {
  const { bg, host } = await shareFixture(t);
  const sentBefore = host.sent.length;
  assert.equal(bg.handleContentMessage(changeMsg(ROUTE), sender({ tab: { id: 99 } })), "wrong-tab");
  assert.equal(bg.handleContentMessage(changeMsg(ROUTE), sender({ frameId: 2 })), "unauthorized-frame");
  assert.equal(
    bg.handleContentMessage(changeMsg(ROUTE), sender({ url: "https://evil.example/work" })),
    "origin-mismatch",
  );
  assert.equal(bg.handleContentMessage(changeMsg(ROUTE, "doc-old"), sender()), "document-mismatch");
  assert.equal(host.sent.length, sentBefore, "nada llegó al anfitrión");
  assert.equal(bg.getState().sharing, true, "la concesión buena sigue viva");
});

test("ningún valor de formulario ni cuerpo de red cruza (doble capa)", async (t) => {
  const { bg, host } = await shareFixture(t);
  const evilControl = { kind: "control", phase: "focus", tag: "INPUT", role: "", value: SECRET };
  assert.equal(bg.handleContentMessage(changeMsg(evilControl), sender()), "unexpected-event-keys");
  const evilRoute = { ...ROUTE, body: SECRET };
  assert.equal(bg.handleContentMessage(changeMsg(evilRoute), sender()), "unexpected-event-keys");
  assert.ok(!JSON.stringify(host.sent).includes(SECRET));
  // Aunque la extensión fuera engañada, el anfitrión real rechaza.
  const pending = host.nextReply();
  host.post({
    type: "change", tabId: TAB.id, origin: "https://app.example",
    documentId: "doc-1", event: evilControl,
  });
  const reply = await pending;
  assert.equal(reply.type, "rejected");
  assert.ok(!JSON.stringify(reply).includes(SECRET));
});

test("navegación invalida referencias antiguas (tabs.onUpdated loading)", async (t) => {
  const { bg, fake, host } = await shareFixture(t);
  bg.handleTabUpdated(TAB.id, { status: "loading" }, { id: TAB.id, url: "https://app.example/new" });
  assert.equal(bg.getState().sharing, false);
  assert.ok(await waitFor(() => host.sent.some((m) => m.type === "revoke" && m.reason === "navigation")));
  // El documento viejo ya no puede emitir nada útil.
  assert.equal(bg.handleContentMessage(changeMsg(ROUTE), sender()), "no-active-grant");
  assert.equal(fake.contentStops.length, 0, "el documento viejo ya no existe");
});

test("cambio de origen y cierre de pestaña revocan al instante", async (t) => {
  const { bg: bg1 } = await shareFixture(t);
  bg1.handleTabUpdated(TAB.id, { url: "https://evil.example/" }, { id: TAB.id, url: "https://evil.example/" });
  assert.equal(bg1.getState().sharing, false);
  const { bg: bg2 } = await shareFixture(t);
  bg2.handleTabRemoved(TAB.id);
  assert.equal(bg2.getState().sharing, false);
});

test("dejar de compartir detiene al observador y al anfitrión", async (t) => {
  const { bg, fake, host } = await shareFixture(t);
  const result = bg.stopSharing();
  assert.equal(result.ok, true);
  assert.equal(bg.getState().sharing, false);
  assert.deepEqual(fake.contentStops, [TAB.id]);
  assert.ok(await waitFor(() => host.sent.some((m) => m.type === "revoke")));
  assert.equal(bg.handleContentMessage(changeMsg(ROUTE), sender()), "no-active-grant");
});

test("reconexión del anfitrión: la concesión se reenvía solo con gesto vigente", async (t) => {
  const hosts = [];
  const fake = fakeChrome({ makeHost: () => { const h = new FramedHost(); hosts.push(h); return h; } });
  const bg = loadBackground().createBackground(fake.api, {
    setTimeoutFn: (fn) => { fn(); return 0; },
    reconnectDelayMs: 0,
  });
  t.after(() => hosts.forEach((h) => h.kill()));
  bg.wire();
  const reply = await bg.shareActiveTab();
  assert.equal(reply.ok, true);
  assert.ok(await waitFor(() => bg.getState().lastHostReply?.type === "granted"));
  // Cae el anfitrión: su proceso muere y el puerto avisa
  // onDisconnect, que es lo que en Chrome dispara la reconexión.
  const firstPort = fake.lastPort;
  assert.ok(firstPort, "debió crearse un puerto");
  hosts[0].kill();
  firstPort._fireDisconnect();
  assert.ok(await waitFor(() => hosts.length >= 2 && bg.getState().hostConnected),
    "debió reconectar a un anfitrión nuevo");
  const host2 = hosts[1];
  assert.ok(await waitFor(() => host2.sent.some((m) => m.type === "grant" && m.gesture === true)));
  assert.ok(await waitFor(() => bg.getState().lastHostReply?.type === "granted"));
  assert.equal(bg.getState().sharing, true);
  assert.equal(bg.handleContentMessage(changeMsg(ROUTE), sender()), "accepted");
});

test("panel: muestra origen, documento, capacidades y cobertura (AC#1)", async () => {
  const g = loadModule(`${EXT}popup.js`);
  const text = g.__begiraPopup.renderStateText({
    sharing: true, origin: "https://app.example", documentId: "doc-123456789",
    pathname: "/work", capabilities: ["route", "focus", "control"],
    subFrameCount: 2, hostConnected: true, lastError: null,
  });
  assert.match(text, /Compartiendo/);
  assert.match(text, /https:\/\/app\.example/);
  assert.match(text, /\/work/);
  assert.match(text, /ruta, foco, control/);
  assert.match(text, /2 subframe/);
  const stopped = g.__begiraPopup.renderStateText({ sharing: false, hostConnected: false });
  assert.match(stopped, /No compartiendo/);
});
