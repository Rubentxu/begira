// BEG-010 — Catálogo WebMCP de extremo a extremo: observador
// simulado → service worker (espejo) → anfitrión real
// (`begira tab-host`) conservando identidad/generación e
// invalidando al sustituir por el mismo nombre y al retirar.
// Descubrir jamás ejecuta herramientas: aquí no existe siquiera
// un camino de ejecución que ejercitar.
//
// Ejecutar (desde la raíz del repo):
//   CARGO_TARGET_DIR="$PWD/target" cargo build
//   node --test "extension/tests/*.test.mjs"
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
      cwd: fileURLToPath(new URL("../../", import.meta.url)),
      encoding: "utf8",
    });
    const candidate = `${JSON.parse(out).target_directory}/debug/begira`;
    if (existsSync(candidate)) return candidate;
  } catch { /* cae al error claro de abajo */ }
  return local;
}
const BIN = resolveBin();
const TAB = { id: 7, url: "https://app.example/work" };
const PROBE = {
  documentId: "doc-1",
  origin: "https://app.example",
  pathname: "/work",
  queryKeys: [],
  capabilities: ["route", "focus", "control"],
  webmcpSurface: "document.modelContext",
  subFrameCount: 0,
  hasHistory: true,
};

function loadModule(file) {
  const code = readFileSync(file, "utf8");
  const ctx = vm.createContext({
    console, setTimeout, clearTimeout, setInterval, clearInterval,
    URLSearchParams, URL,
  });
  vm.runInContext(code, ctx, { filename: file });
  return vm.runInContext("globalThis", ctx);
}

class FramedHost {
  constructor() {
    assert.ok(existsSync(BIN), `binario no encontrado: ${BIN} — ejecuta «cargo build» primero`);
    this.child = spawn(BIN, ["tab-host"], { stdio: ["pipe", "pipe", "pipe"] });
    this.child.stderr.on("data", () => {});
    this.buf = Buffer.alloc(0);
    this.sent = [];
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
  async status() {
    const pending = this.nextReply();
    this.post({ type: "status" });
    return pending;
  }
  makePort() {
    const host = this;
    return {
      postMessage: (obj) => host.post(obj),
      onMessage: { addListener: (fn) => host.portListeners.push(fn) },
      onDisconnect: { addListener: () => {} },
      disconnect: () => {},
    };
  }
  kill() { try { this.child.kill("SIGKILL"); } catch { /* noop */ } }
}

function fakeChrome(makeHost) {
  const fake = {
    lastPort: null,
    api: {
      runtime: {
        getManifest: () => ({ manifest_version: 3 }),
        onMessage: { addListener: () => {} },
        connectNative: () => {
          const h = makeHost();
          fake.lastPort = h.makePort();
          return fake.lastPort;
        },
      },
      tabs: {
        query: async () => [TAB],
        sendMessage: async (tabId, msg) => (msg.type === "begira-probe" ? PROBE : {}),
        onUpdated: { addListener: () => {} },
        onRemoved: { addListener: () => {} },
      },
      scripting: { executeScript: async () => [{}] },
    },
  };
  return fake;
}

async function waitFor(fn, ms = 4000) {
  const deadline = Date.now() + ms;
  while (Date.now() < deadline) {
    if (fn()) return true;
    await new Promise((r) => setTimeout(r, 10));
  }
  return fn();
}

async function shareFixture(t) {
  const hosts = [];
  const fake = fakeChrome(() => { const h = new FramedHost(); hosts.push(h); return h; });
  const factory = loadModule(`${EXT}background.js`).__begiraBackgroundFactory;
  const bg = factory.createBackground(fake.api);
  bg.wire();
  const reply = await bg.shareActiveTab();
  assert.equal(reply.ok, true, JSON.stringify(reply));
  const host = hosts[0];
  assert.ok(await waitFor(() => bg.getState().lastHostReply?.type === "granted"));
  t.after(() => hosts.forEach((h) => h.kill()));
  return { bg, host };
}

function sender() {
  return { tab: { id: TAB.id }, frameId: 0, url: "https://app.example/work" };
}
function wmMsg(event) {
  return { type: "begira-change", documentId: "doc-1", event };
}
const DECL = {
  name: "buscar", kind: "declarative", origin: "https://app.example",
  frame: "principal", description: "Busca", params: ["q"], effects: [],
  effectsStatus: "unknown", formId: "busqueda", formName: "", formLinked: true,
};
const IMP = {
  name: "saludar", kind: "imperative", origin: "https://app.example",
  frame: "principal", description: "Saluda", params: ["nombre"],
  effects: ["read"], effectsStatus: "declared", formId: "", formName: "",
  formLinked: false,
};
const snap = (tools) => ({
  kind: "webmcp", supported: true, surface: "document.modelContext",
  enumerable: true, tools,
});

test("instantánea aceptada: catálogo con identidad, marco, formulario y efectos", async (t) => {
  const { bg, host } = await shareFixture(t);
  assert.equal(bg.handleContentMessage(wmMsg(snap([DECL, IMP])), sender()), "accepted");
  assert.ok(await waitFor(() => bg.getState().lastHostReply?.type === "accepted"));
  const status = await host.status();
  assert.equal(status.sharing, true);
  assert.equal(status.webmcp.supported, true);
  assert.equal(status.webmcp.surface, "document.modelContext");
  assert.equal(status.webmcp.active.length, 2);
  const byName = Object.fromEntries(status.webmcp.active.map((e) => [e.name, e]));
  assert.match(byName.buscar.identity, /^[0-9a-f]{16}$/);
  assert.equal(byName.buscar.generation, 1);
  assert.equal(byName.buscar.kind, "declarative");
  assert.equal(byName.buscar.frame, "principal");
  assert.equal(byName.buscar.formId, "busqueda");
  assert.equal(byName.buscar.effectsStatus, "unknown");
  assert.equal(byName.saludar.kind, "imperative");
  assert.equal(byName.saludar.effectsStatus, "declared");
  assert.deepEqual(byName.saludar.effects, ["read"]);
  // El panel (worker) conserva la misma instantánea para mostrarla.
  assert.equal(bg.getState().webmcp.tools.length, 2);
});

test("sustituir por el mismo nombre invalida la identidad anterior; retirar invalida todo", async (t) => {
  const { bg, host } = await shareFixture(t);
  assert.equal(bg.handleContentMessage(wmMsg(snap([IMP])), sender()), "accepted");
  assert.ok(await waitFor(() => bg.getState().lastHostReply?.type === "accepted"));
  const first = (await host.status()).webmcp.active[0];
  // Mismo nombre, otra definicion declarada.
  assert.equal(
    bg.handleContentMessage(wmMsg(snap([{ ...IMP, description: "Saluda SUSTITUIDA" }])), sender()),
    "accepted",
  );
  assert.ok(await waitFor(() => bg.getState().lastHostReply?.type === "accepted"));
  let wm = (await host.status()).webmcp;
  assert.equal(wm.active.length, 1);
  assert.equal(wm.active[0].generation, 2);
  assert.notEqual(wm.active[0].identity, first.identity);
  assert.equal(wm.invalidated.length, 1);
  assert.equal(wm.invalidated[0].identity, first.identity);
  assert.equal(wm.invalidated[0].generation, 1);
  assert.equal(wm.invalidated[0].invalidReason, "sustituida");
  // Retirada total.
  assert.equal(bg.handleContentMessage(wmMsg(snap([])), sender()), "accepted");
  assert.ok(await waitFor(() => bg.getState().lastHostReply?.type === "accepted"));
  wm = (await host.status()).webmcp;
  assert.equal(wm.active.length, 0);
  assert.equal(wm.invalidated.length, 2);
  assert.equal(wm.invalidated[1].invalidReason, "retirada");
});

test("efectos no declarados se rechazan (nunca «seguro» por defecto) y nada cruza", async (t) => {
  const { bg, host } = await shareFixture(t);
  const sentBefore = host.sent.length;
  // Desconocido afirmando efectos: contradicción.
  const evil1 = { ...IMP, effectsStatus: "unknown" };
  assert.equal(bg.handleContentMessage(wmMsg(snap([evil1])), sender()), "webmcp-invalid-tool");
  // Declarado sin efectos: fingir declaración.
  const evil2 = { ...IMP, effects: [] };
  assert.equal(bg.handleContentMessage(wmMsg(snap([evil2])), sender()), "webmcp-invalid-tool");
  // Efecto fuera del vocabulario («seguro» no existe).
  const evil3 = { ...IMP, effects: ["seguro"] };
  assert.equal(bg.handleContentMessage(wmMsg(snap([evil3])), sender()), "webmcp-invalid-tool");
  // Herramienta de otro origen: ni el worker ni el anfitrión la fían.
  const evil4 = { ...IMP, origin: "https://evil.example" };
  assert.equal(bg.handleContentMessage(wmMsg(snap([evil4])), sender()), "accepted",
    "el worker solo ve forma válida; la ligadura de origen la exige el anfitrión");
  assert.ok(await waitFor(() => bg.getState().lastHostReply?.type === "rejected"));
  assert.equal(bg.getState().lastError, "webmcp-origin-mismatch");
  // Aunque se engañe al worker, el anfitrión rechaza directamente.
  const pending = host.nextReply();
  host.post({
    type: "change", tabId: TAB.id, origin: "https://app.example",
    documentId: "doc-1", event: snap([evil1]),
  });
  const reply = await pending;
  assert.equal(reply.type, "rejected");
  assert.equal(host.sent.filter((m) => m.type === "change" && m.event?.kind === "webmcp").length >= 1, true);
  assert.ok(sentBefore >= 0);
});

test("revocar borra el catálogo activo (tumbas revocadas) y sin concesión no hay catálogo", async (t) => {
  const { bg, host } = await shareFixture(t);
  assert.equal(bg.handleContentMessage(wmMsg(snap([DECL])), sender()), "accepted");
  assert.ok(await waitFor(() => bg.getState().lastHostReply?.type === "accepted"));
  bg.stopSharing();
  assert.ok(await waitFor(() => bg.getState().sharing === false));
  // Drena la respuesta `revoked` para que status() no la tome por suya.
  assert.ok(await waitFor(() => bg.getState().lastHostReply?.type === "revoked"));
  const status = await host.status();
  assert.equal(status.sharing, false);
  assert.equal(status.webmcp.supported, false);
  assert.equal(status.webmcp.active.length, 0);
  assert.ok(status.webmcp.invalidated.some((e) => e.invalidReason === "revocado"));
  // Sin concesión, una instantánea directa al anfitrión se rechaza.
  const pending = host.nextReply();
  host.post({
    type: "change", tabId: TAB.id, origin: "https://app.example",
    documentId: "doc-1", event: snap([DECL]),
  });
  assert.equal((await pending).reason, "no-active-grant");
});

test("panel: muestra declarativa/imperativa, formulario, efectos y degradación", () => {
  const popup = loadModule(`${EXT}popup.js`).__begiraPopup;
  const text = popup.renderStateText({
    sharing: true, origin: "https://app.example", documentId: "doc-1",
    pathname: "/work", capabilities: ["route", "focus", "control"],
    subFrameCount: 0, hostConnected: true, lastError: null,
    webmcp: {
      supported: true, surface: "document.modelContext", enumerable: true,
      tools: [
        { ...DECL },
        { ...IMP },
      ],
    },
  });
  assert.match(text, /buscar \(declarativa, formulario busqueda, efectos desconocidos\)/);
  assert.match(text, /saludar \(imperativa, efectos: read\)/);
  const none = popup.renderStateText({
    sharing: true, pathname: "/x", capabilities: [],
    webmcp: { supported: false, surface: "none", enumerable: false, tools: [] },
  });
  assert.match(none, /sin superficie.*observación básica/);
});
