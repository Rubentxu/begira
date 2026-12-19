// BEG-007 — Harnés Node: service worker + observador con APIs
// chrome.* simuladas; el anfitrión Native Messaging es el binario
// real (`begira tab-host`) por stdio con frames LE+JSON.
//
// Ejecutar (desde la raíz del repo) con las puertas de BEG-042:
//   node lab/042-puertas/run-puertas.mjs             (puro + integración)
//   node lab/042-puertas/run-puertas.mjs --sin-host  (integración bloqueada)
// Este fichero es mixto: sus casos puros y los dependientes del
// anfitrión se seleccionan por nombre según extension/tests/puertas.json.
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
import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { assertHostOnce, resolveBin } from "./host-bin.mjs";

const EXT = fileURLToPath(new URL("../", import.meta.url));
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
    assertHostOnce(); // comprobación única por proceso (BEG-042)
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
  assert.equal(state.contractVersion, 1);
  assert.equal(typeof state.hostVersion, "string");
  assert.equal(state.hostCompatibility.compatible, true);
  assert.equal(state.hostCompatibility.warning, null);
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

// ── BEG-043: sincronizar el catálogo al confirmar y al reconectar ──
const WM_SALUDAR = {
  name: "saludar", kind: "imperative", origin: "https://app.example",
  frame: "principal", description: "Saluda", params: ["nombre"],
  effects: ["read"], effectsStatus: "declared", formId: "", formName: "",
  formLinked: false,
};
const wmSnapMsg = (tools) => changeMsg({
  kind: "webmcp", supported: true, surface: "document.modelContext",
  enumerable: true, tools,
});

async function hostStatus(host) {
  const from = host.replies.length;
  host.post({ type: "status" });
  assert.ok(
    await waitFor(() => host.replies.slice(from).some((m) => m.type === "status")),
    "el anfitrión debió responder status",
  );
  return host.replies.slice(from).filter((m) => m.type === "status").pop();
}

test("BEG-043 AC2: reconexión reenvía la instantánea vigente sin cambio de página", async (t) => {
  const { bg, fake, hosts, host } = await shareFixture(t);
  assert.equal(bg.handleContentMessage(wmSnapMsg([WM_SALUDAR]), sender()), "accepted");
  assert.ok(await waitFor(() => bg.getState().lastHostReply?.type === "accepted"));
  let st = await hostStatus(host);
  assert.deepEqual(st.webmcp.active.map((e) => e.name), ["saludar"]);

  const firstPort = fake.lastPort;
  hosts[0].kill();
  firstPort._fireDisconnect();
  assert.ok(await waitFor(() => hosts.length >= 2 && bg.getState().hostConnected),
    "debió reconectar a un anfitrión nuevo");
  const host2 = hosts[1];
  assert.ok(await waitFor(() => host2.sent.some((m) => m.type === "grant" && m.gesture === true)));
  assert.ok(
    await waitFor(() => host2.sent.some((m) => m.type === "change" && m.event?.kind === "webmcp")),
    "el anfitrión nuevo debió recibir la instantánea tras el grant",
  );
  const tipos = host2.sent.map((m) => (m.type === "change" ? `change:${m.event.kind}` : m.type));
  assert.ok(tipos.indexOf("grant") < tipos.indexOf("change:webmcp"),
    "orden por el puerto: primero grant, después la instantánea");
  st = await hostStatus(host2);
  assert.equal(st.sharing, true);
  assert.deepEqual(st.webmcp.active.map((e) => e.name), ["saludar"],
    "misma instantánea en el anfitrión nuevo aunque la página no cambió");
  assert.deepEqual(bg.getState().webmcp.tools.map((x) => x.name), ["saludar"]);
  assert.equal(st.webmcp.active.length, bg.getState().webmcp.tools.length);
});

test("BEG-043 AC1: la lista inmediata pre-concesión llega al anfitrión tras confirmar", async (t) => {
  const hosts = [];
  let observer = null;
  let bg = null;
  const sendResults = [];
  const fake = {
    lastPort: null,
    api: {
      runtime: {
        getManifest: () => ({ manifest_version: 3 }),
        onMessage: { addListener: () => {} },
        connectNative: (name) => {
          assert.equal(name, "com.begira.tab");
          const h = new FramedHost();
          hosts.push(h);
          fake.lastPort = h.makePort();
          return fake.lastPort;
        },
      },
      tabs: {
        query: async () => [TAB],
        sendMessage: async (tabId, msg) => {
          if (msg.type === "begira-probe") return observer.probe();
          if (msg.type === "begira-refresh-webmcp") { observer.checkWebMCP(true); return {}; }
          if (msg.type === "begira-stop") { observer.stop(); return {}; }
          return {};
        },
        onUpdated: { addListener: () => {} },
        onRemoved: { addListener: () => {} },
      },
      scripting: { executeScript: async () => [{}] },
    },
  };
  bg = loadBackground().createBackground(fake.api, {
    setTimeoutFn: (fn) => { fn(); return 0; },
    reconnectDelayMs: 0,
  });
  t.after(() => { observer.stop(); hosts.forEach((h) => h.kill()); });
  bg.wire();

  // Observador real: arranca antes de la concesión, como al inyectar.
  const ctFactory = loadModule(`${EXT}content.js`).__begiraObserverFactory;
  const toolRaw = {
    name: "saludar", description: "Saluda ensayo",
    inputSchema: { type: "object", properties: { nombre: {} } },
    annotations: { readOnlyHint: true },
  };
  const fakeDoc = {
    hasFocus: () => true, visibilityState: "visible", activeElement: null,
    modelContext: {
      getTools: async () => [toolRaw],
      executeTool: async () => { throw new Error("descubrir jamás ejecuta"); },
    },
    querySelectorAll: () => [],
    addEventListener: () => {}, removeEventListener: () => {},
  };
  const fakeWin = {
    location: { origin: "https://app.example", pathname: "/work", search: "", hash: "", href: "https://app.example/work" },
    history: { pushState: () => {} }, navigator: {}, document: fakeDoc,
    addEventListener: () => {}, removeEventListener: () => {},
  };
  observer = ctFactory.createObserver({
    window: fakeWin, document: fakeDoc,
    send: (msg) => {
      const r = bg.handleContentMessage(msg, {
        tab: { id: TAB.id }, frameId: 0, url: "https://app.example/work",
      });
      sendResults.push(r);
      return r;
    },
  });
  observer.start();
  await sleep(300);
  assert.ok(sendResults.includes("no-active-grant"),
    "la emisión inmediata previa a la concesión se descarta fail-closed");
  assert.equal(bg.getState().sharing, false);
  assert.equal(hosts.length, 0, "sin concesión no hay puerto al anfitrión");

  const reply = await bg.shareActiveTab();
  assert.equal(reply.ok, true, JSON.stringify(reply));
  assert.ok(await waitFor(() => hosts.length >= 1));
  const host = hosts[0];
  assert.ok(
    await waitFor(() => bg.getState().webmcp.tools.length === 1),
    "el redescubrimiento forzado debió poblar la instantánea del worker",
  );
  assert.ok(await waitFor(() => bg.getState().lastHostReply?.type === "accepted"));
  const st = await hostStatus(host);
  assert.deepEqual(st.webmcp.active.map((e) => e.name), ["saludar"],
    "la lista inmediata se conserva hasta que el anfitrión confirma");
  assert.deepEqual(
    JSON.parse(JSON.stringify(bg.getState().webmcp.tools.map((x) => x.name))),
    ["saludar"],
  );
});

test("BEG-043 AC3: tras parar y navegar la instantánea no recupera vigencia y ejecuciones en cero", async (t) => {
  const { bg, host } = await shareFixture(t);
  assert.equal(bg.handleContentMessage(wmSnapMsg([WM_SALUDAR]), sender()), "accepted");
  assert.ok(await waitFor(() => bg.getState().lastHostReply?.type === "accepted"));
  let st = await hostStatus(host);
  assert.equal(st.webmcp.active.length, 1);
  assert.equal(st.delegate.executionsAuthorized, 0);

  bg.stopSharing();
  assert.equal(bg.getState().sharing, false);
  assert.deepEqual(JSON.parse(JSON.stringify(bg.getState().webmcp.tools)), []);
  assert.ok(await waitFor(() => host.sent.some((m) => m.type === "revoke")));
  assert.equal(bg.handleContentMessage(wmSnapMsg([WM_SALUDAR]), sender()), "no-active-grant",
    "un evento anterior a parar no recupera vigencia");
  st = await hostStatus(host);
  assert.equal(st.sharing, false);
  assert.deepEqual(st.webmcp.active, []);
  assert.equal(st.delegate.executionsAuthorized, 0);

  const nav = await shareFixture(t);
  assert.equal(nav.bg.handleContentMessage(wmSnapMsg([WM_SALUDAR]), sender()), "accepted");
  assert.ok(await waitFor(() => nav.bg.getState().lastHostReply?.type === "accepted"));
  nav.bg.handleTabUpdated(TAB.id, { status: "loading" }, { id: TAB.id, url: "https://app.example/new" });
  assert.equal(nav.bg.getState().sharing, false);
  assert.equal(nav.bg.handleContentMessage(wmSnapMsg([WM_SALUDAR]), sender()), "no-active-grant",
    "tras navegar el documento viejo no recupera vigencia");
  const stNav = await hostStatus(nav.host);
  assert.equal(stNav.sharing, false);
  assert.deepEqual(stNav.webmcp.active, []);
  assert.equal(stNav.delegate.executionsAuthorized, 0);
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
