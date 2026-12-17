// BEG-010 — Descubrimiento WebMCP en el observador con DOM y
// superficie simulados: clasifica declarativa/imperativa, liga el
// formulario, declara efectos solo si las anotaciones los afirman
// y jamás ejecuta ni registra nada. Sin superficie, la
// observación básica sigue y la instantánea lo declara.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const EXT = fileURLToPath(new URL("../", import.meta.url));

function loadObserver() {
  const code = readFileSync(`${EXT}content.js`, "utf8");
  const ctx = vm.createContext({
    console, setTimeout, clearTimeout, setInterval, clearInterval, URLSearchParams, URL,
  });
  vm.runInContext(code, ctx, { filename: "content.js" });
  return vm.runInContext("globalThis.__begiraObserverFactory.createObserver", ctx);
}
const plain = (v) => JSON.parse(JSON.stringify(v));

function fakeForm(attrs) {
  return {
    id: attrs.id || "",
    getAttribute: (n) => (n in attrs ? attrs[n] : null),
  };
}

function fakeEnv(sent, { tools = [], surfaceOn = "document", forms = [] } = {}) {
  const calls = { getTools: 0, executeTool: 0, registerTool: 0, provideContext: 0 };
  const mc = {
    getTools: async () => { calls.getTools += 1; return tools; },
    executeTool: async () => { calls.executeTool += 1; throw new Error("prohibido"); },
    registerTool: async () => { calls.registerTool += 1; throw new Error("prohibido"); },
    provideContext: async () => { calls.provideContext += 1; throw new Error("prohibido"); },
    addEventListener: () => {},
  };
  const listeners = { window: {}, document: {} };
  const location = {
    origin: "https://app.example",
    pathname: "/work",
    search: "",
    hash: "",
    href: "https://app.example/work",
  };
  const doc = {
    visibilityState: "visible",
    hasFocus: () => true,
    querySelectorAll: (sel) => {
      if (sel === "iframe") return [];
      if (sel === "form[toolname]") return forms;
      return [];
    },
    addEventListener: (type, fn) => { (listeners.document[type] ??= []).push(fn); },
    removeEventListener: () => {},
  };
  if (surfaceOn === "document") doc.modelContext = mc;
  const win = {
    location,
    history: { pushState() {} },
    addEventListener: (type, fn) => { (listeners.window[type] ??= []).push(fn); },
    removeEventListener: () => {},
  };
  if (surfaceOn === "navigator") win.navigator = { modelContext: mc };
  let intervalFn = null;
  const env = {
    window: win,
    document: doc,
    documentId: "doc-1",
    send: (msg) => sent.push(msg),
    setInterval: (fn) => { intervalFn = fn; return 1; },
    clearInterval: () => {},
  };
  return { env, mc, calls, listeners, location, runPoll: () => intervalFn && intervalFn() };
}

const DECL_TOOL = {
  name: "buscar",
  description: "Busca en el catálogo",
  origin: "https://app.example",
  annotations: null,
  inputSchema: { type: "object", properties: { q: { type: "string" }, limite: { type: "string" } } },
};
const IMP_TOOL = {
  name: "saludar",
  description: "Saluda",
  origin: "https://app.example",
  annotations: { readOnlyHint: true, consequentialHint: false },
  inputSchema: { type: "object", properties: { nombre: { type: "string" } } },
};

test("clasifica declarativa con formulario e imperativa con efectos declarados, sin ejecutar", async () => {
  const sent = [];
  const forms = [fakeForm({ id: "busqueda", toolname: "buscar" })];
  const { env, calls } = fakeEnv(sent, { tools: [DECL_TOOL, IMP_TOOL], forms });
  const observer = loadObserver()(env);
  const snap = plain(await observer.discoverWebMCP());
  assert.equal(snap.supported, true);
  assert.equal(snap.surface, "document.modelContext");
  assert.equal(snap.enumerable, true);
  const byName = Object.fromEntries(snap.tools.map((t) => [t.name, t]));
  assert.deepEqual(byName.buscar, {
    name: "buscar", kind: "declarative", origin: "https://app.example",
    frame: "principal", description: "Busca en el catálogo",
    params: ["limite", "q"], effects: [], effectsStatus: "unknown",
    formId: "busqueda", formName: "", formLinked: true,
  });
  assert.equal(byName.saludar.kind, "imperative");
  assert.equal(byName.saludar.formLinked, false);
  assert.equal(byName.saludar.effectsStatus, "declared");
  assert.deepEqual(byName.saludar.effects, ["read"]);
  assert.deepEqual(byName.saludar.params, ["nombre"]);
  assert.equal(calls.executeTool, 0, "descubrir no ejecuta");
  assert.equal(calls.registerTool, 0, "descubrir no registra");
  assert.equal(calls.provideContext, 0, "descubrir no provee contexto");
  assert.ok(calls.getTools >= 1, "enumeró con getTools");
});

test("sin anotaciones afirmativas los efectos son desconocidos, nunca seguros", async () => {
  const sent = [];
  const shy = { ...IMP_TOOL, name: "timida", annotations: { readOnlyHint: false, consequentialHint: false } };
  const { env } = fakeEnv(sent, { tools: [shy] });
  const observer = loadObserver()(env);
  const snap = plain(await observer.discoverWebMCP());
  assert.equal(snap.tools[0].effectsStatus, "unknown");
  assert.deepEqual(snap.tools[0].effects, []);
  assert.ok(!JSON.stringify(snap).includes("seguro"));
});

test("sin superficie: supported:false y la observación básica sigue emitiendo", async () => {
  const sent = [];
  const { env } = fakeEnv(sent, { surfaceOn: "none", forms: [fakeForm({ id: "busqueda", toolname: "buscar" })] });
  const observer = loadObserver()(env);
  const snap = plain(await observer.discoverWebMCP());
  assert.deepEqual(snap, { supported: false, surface: "none", enumerable: false, tools: [] });
  assert.equal(observer.probe().webmcpSurface, null);
  observer.start();
  await observer.checkWebMCP();
  const kinds = sent.map((m) => m.event.kind);
  assert.ok(kinds.includes("route") && kinds.includes("focus"), kinds.join(","));
  const wm = sent.find((m) => m.event.kind === "webmcp");
  assert.ok(wm && wm.event.supported === false, "instantánea sin superficie emitida");
  observer.stop();
});

test("superficie histórica en navigator se reconoce como tal", async () => {
  const sent = [];
  const { env } = fakeEnv(sent, { surfaceOn: "navigator", tools: [IMP_TOOL] });
  const observer = loadObserver()(env);
  const snap = plain(await observer.discoverWebMCP());
  assert.equal(snap.surface, "navigator.modelContext");
  assert.equal(snap.tools[0].name, "saludar");
});

test("superficie sin getTools: apoyada pero no enumerable, sin inventar herramientas", async () => {
  const sent = [];
  const { env, mc } = fakeEnv(sent, { tools: [IMP_TOOL] });
  delete mc.getTools;
  const observer = loadObserver()(env);
  const snap = plain(await observer.discoverWebMCP());
  assert.deepEqual(snap, {
    supported: true, surface: "document.modelContext", enumerable: false, tools: [],
  });
});

test("sustitución y retirada emiten instantáneas nuevas; contadores a cero", async () => {
  const sent = [];
  const live = [{ ...IMP_TOOL, description: "Saluda v1" }];
  const { env, calls } = fakeEnv(sent, { tools: live });
  const observer = loadObserver()(env);
  observer.start();
  await observer.checkWebMCP();
  const snaps = () => sent.filter((m) => m.event.kind === "webmcp").map((m) => plain(m.event));
  assert.equal(snaps().length, 1);
  assert.equal(snaps()[0].tools[0].description, "Saluda v1");
  // Misma herramienta, definición distinta (sustitución).
  live[0] = { ...IMP_TOOL, description: "Saluda v2 sustituida" };
  await observer.checkWebMCP();
  assert.equal(snaps().length, 2);
  assert.equal(snaps()[1].tools[0].description, "Saluda v2 sustituida");
  // Retirada total.
  live.length = 0;
  await observer.checkWebMCP();
  assert.equal(snaps().length, 3);
  assert.deepEqual(snaps()[2].tools, []);
  // Sin cambios no se reemite.
  await observer.checkWebMCP();
  assert.equal(snaps().length, 3);
  assert.equal(calls.executeTool, 0);
  assert.equal(calls.registerTool, 0);
  observer.stop();
  const count = sent.length;
  await observer.checkWebMCP();
  assert.equal(sent.length, count, "tras parar no emite nada");
});
