// BEG-007 — Observador inyectado con DOM simulado: la lista cerrada
// se cumple en origen. Teclear (value) nunca sale; la query viaja
// solo como nombres; el hash con pinta de token se omite entero.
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

function fakeEnv(sent) {
  const listeners = { window: {}, document: {} };
  const location = {
    origin: "https://app.example",
    pathname: "/work",
    search: "?session=SECRET_COOKIE&id=7",
    hash: "#/board?token=SECRET_TOKEN",
    href: "https://app.example/work?session=SECRET_COOKIE&id=7#/board?token=SECRET_TOKEN",
  };
  const input = {
    tagName: "INPUT",
    value: "SECRET_FORM_VALUE",
    getAttribute: () => null,
  };
  const win = {
    location,
    history: { pushState() {} },
    addEventListener: (type, fn) => { (listeners.window[type] ??= []).push(fn); },
    removeEventListener: () => {},
  };
  const doc = {
    visibilityState: "visible",
    hasFocus: () => true,
    querySelectorAll: (sel) => (sel === "iframe" ? [{}, {}] : []),
    addEventListener: (type, fn) => { (listeners.document[type] ??= []).push(fn); },
    removeEventListener: () => {},
  };
  let intervalFn = null;
  const env = {
    window: win,
    document: doc,
    documentId: "doc-1",
    send: (msg) => sent.push(msg),
    setInterval: (fn) => { intervalFn = fn; return 1; },
    clearInterval: () => {},
  };
  return { env, listeners, location, input, runPoll: () => intervalFn && intervalFn() };
}

const kinds = (sent) => sent.map((m) => m.event.kind);
// Los objetos nacen en el realm vm: se normalizan antes de comparar.
const plain = (v) => JSON.parse(JSON.stringify(v));

test("probe describe origen, documento y capacidades sin valores", () => {
  const sent = [];
  const { env } = fakeEnv(sent);
  const observer = loadObserver()(env);
  const probe = observer.probe();
  assert.equal(probe.origin, "https://app.example");
  assert.equal(probe.pathname, "/work");
  assert.deepEqual(plain(probe.queryKeys), ["id", "session"]);
  assert.deepEqual(plain(probe.capabilities), ["route", "focus", "control"]);
  assert.equal(probe.subFrameCount, 2);
  assert.ok(!JSON.stringify(probe).includes("SECRET"));
});

test("route lleva solo pathname, nombres de clave y hash-ruta limpia", () => {
  const sent = [];
  const { env } = fakeEnv(sent);
  const observer = loadObserver()(env);
  observer.start();
  const route = sent.find((m) => m.event.kind === "route");
  assert.ok(route, "debió emitir ruta inicial");
  assert.equal(route.event.pathname, "/work");
  assert.deepEqual(plain(route.event.queryKeys), ["id", "session"]);
  assert.equal(route.event.hashRoute, "#/board", "el token del hash no viaja");
  assert.ok(!JSON.stringify(sent).includes("SECRET"), JSON.stringify(sent));
  assert.ok(kinds(sent).includes("focus"));
  observer.stop();
});

test("foco en un control emite tag/role, jamás su valor", () => {
  const sent = [];
  const { env, listeners, input } = fakeEnv(sent);
  const observer = loadObserver()(env);
  observer.start();
  sent.length = 0;
  const focusin = listeners.document.focusin[0];
  assert.equal(typeof focusin, "function");
  focusin({ target: input });
  assert.equal(sent.length, 1);
  assert.deepEqual(plain(sent[0].event), { kind: "control", phase: "focus", tag: "INPUT", role: "" });
  assert.ok(!JSON.stringify(sent).includes("SECRET_FORM_VALUE"));
  observer.stop();
});

test("cambio de ruta detectado por sondeo; parar silencia todo", () => {
  const sent = [];
  const { env, location, runPoll } = fakeEnv(sent);
  const observer = loadObserver()(env);
  observer.start();
  sent.length = 0;
  location.pathname = "/inbox";
  location.search = "?page=3";
  location.href = "https://app.example/inbox?page=3";
  runPoll();
  const routes = sent.filter((m) => m.event.kind === "route");
  assert.equal(routes.length, 1);
  assert.equal(routes[0].event.pathname, "/inbox");
  assert.deepEqual(plain(routes[0].event.queryKeys), ["page"]);
  observer.stop();
  const count = sent.length;
  observer.routeEvent();
  runPoll();
  assert.equal(sent.length, count, "tras parar no emite nada");
});
