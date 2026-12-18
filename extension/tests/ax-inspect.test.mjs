// BEG-009 — ax-inspect.js (solo QA) con DOM simulado: nombre
// calculado por fuentes, ausencia declarada sin inventar, estados,
// contexto mínimo, orden de tabulación, veredicto de retorno de
// foco, escape de tabulación y panel por teclado sin robar el foco.
// También: el manifiesto de producción sigue sin debugger ni
// host_permissions (el límite de BEG-007 no se rompe).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const EXT = fileURLToPath(new URL("../", import.meta.url));

function loadAx() {
  const code = readFileSync(`${EXT}ax-inspect.js`, "utf8");
  const ctx = vm.createContext({ console });
  vm.runInContext(code, ctx, { filename: "ax-inspect.js" });
  return vm.runInContext("globalThis.__begiraAxFactory", ctx);
}

const plain = (v) => JSON.parse(JSON.stringify(v));

function makeEl(opts = {}) {
  const el = {
    tagName: (opts.tag || "DIV").toUpperCase(),
    id: opts.id || "",
    textContent: opts.text || "",
    value: opts.value,
    getAttribute: (k) => (k in (opts.attrs || {}) ? opts.attrs[k] : null),
    getClientRects: () => (opts.hidden ? [] : [{}]),
    querySelector: (sel) => (sel === "legend" ? opts.legend || null : null),
    closest(sel) {
      let node = this;
      let guard = 0;
      while (node && guard++ < 32) {
        const tag = String(node.tagName || "").toLowerCase();
        if (sel === "form" && tag === "form") return node;
        if (sel === "label" && tag === "label") return node;
        if (sel === "fieldset" && tag === "fieldset") return node;
        if (sel === "[data-ax-container]" && node.getAttribute("data-ax-container") !== null) return node;
        node = node.parentElement || null;
      }
      return null;
    },
  };
  if ("disabled" in opts) el.disabled = opts.disabled;
  if ("checked" in opts) el.checked = opts.checked;
  if ("selected" in opts) el.selected = opts.selected;
  if ("tabIndex" in opts) el.tabIndex = opts.tabIndex;
  if (opts.form) el.form = opts.form;
  if (opts.labels) el.labels = opts.labels;
  if (opts.parent) el.parentElement = opts.parent;
  return el;
}

function makeDoc(byId, tabbables = []) {
  return {
    activeElement: null,
    getElementById: (id) => byId.get(id) || null,
    querySelectorAll(sel) {
      if (sel.startsWith('label[for="')) {
        const id = sel.slice('label[for="'.length, -2);
        const lab = byId.get("label:" + id);
        return lab ? [lab] : [];
      }
      return tabbables;
    },
  };
}

test("nombre: aria-labelledby une las fuentes en orden", () => {
  const ax = loadAx();
  const a = makeEl({ id: "t1", text: "Guardar" });
  const b = makeEl({ id: "t2", text: "borrador" });
  const el = makeEl({ tag: "button", attrs: { "aria-labelledby": "t1 t2" }, text: "otro" });
  const doc = makeDoc(new Map([["t1", a], ["t2", b]]));
  const r = plain(ax.inspectElement(doc, el));
  assert.equal(r.name, "Guardar borrador");
  assert.equal(r.nameSource, "aria-labelledby");
});

test("nombre: aria-label gana al contenido; <label> nombra al input", () => {
  const ax = loadAx();
  const btn = makeEl({ tag: "button", text: "Texto", attrs: { "aria-label": " Etiqueta aria " } });
  const doc = makeDoc(new Map());
  assert.equal(plain(ax.inspectElement(doc, btn)).name, "Etiqueta aria");

  const form = makeEl({ tag: "form", id: "f1", attrs: { name: "formulario-uno" } });
  const input = makeEl({ tag: "input", id: "in1", attrs: { type: "checkbox" }, form });
  const lab = makeEl({ tag: "label", text: "Acepto" });
  const byId = new Map([["in1", input], ["label:in1", lab]]);
  const doc2 = makeDoc(byId);
  const r2 = plain(ax.inspectElement(doc2, input));
  assert.equal(r2.name, "Acepto");
  assert.equal(r2.nameSource, "label");
  assert.equal(r2.role, "checkbox");
  assert.equal(r2.context.formId, "f1");
  assert.equal(r2.context.formName, "formulario-uno");
});

test("sin nombre: null declarado y el value jamás es el nombre", () => {
  const ax = loadAx();
  const doc = makeDoc(new Map());
  const iconBtn = makeEl({ tag: "button", text: "   " });
  const r = plain(ax.inspectElement(doc, iconBtn));
  assert.equal(r.name, null);
  assert.equal(r.nameSource, "none");
  assert.equal(r.role, "button");

  const input = makeEl({ tag: "input", attrs: { type: "text" }, value: "SECRETO_TECLEADO" });
  const r2 = plain(ax.inspectElement(doc, input));
  assert.equal(r2.name, null);
  assert.ok(!JSON.stringify(r2).includes("SECRETO"));
});

test("roles implícitos y explícito; estados focused/disabled/checked", () => {
  const ax = loadAx();
  const byId = new Map();
  const doc = makeDoc(byId);
  const link = makeEl({ tag: "a", text: "Ir", attrs: { href: "/x" } });
  assert.equal(plain(ax.inspectElement(doc, link)).role, "link");
  const plainDiv = makeEl({ tag: "div", text: "caja", attrs: { role: "dialog" } });
  assert.equal(plain(ax.inspectElement(doc, plainDiv)).role, "dialog");
  assert.equal(plain(ax.inspectElement(doc, makeEl({ tag: "div" }))).role, "generic");

  const chk = makeEl({ tag: "input", id: "c1", checked: true, disabled: false });
  doc.activeElement = chk;
  const r = plain(ax.inspectFocused(doc));
  assert.equal(r.states.focused, true);
  assert.equal(r.states.checked, true);
  assert.equal(r.states.disabled, false);

  const dis = makeEl({ tag: "button", disabled: true, text: "No" });
  assert.equal(plain(ax.inspectElement(doc, dis)).states.disabled, true);
});

test("contexto mínimo: fieldset con leyenda como contenedor", () => {
  const ax = loadAx();
  const legend = makeEl({ tag: "legend", text: "Datos de envío" });
  const fieldset = makeEl({ tag: "fieldset", legend });
  const input = makeEl({ tag: "input", id: "i9", parent: fieldset });
  const doc = makeDoc(new Map([["i9", input]]));
  const r = plain(ax.inspectElement(doc, input));
  assert.equal(r.context.containerLabel, "Datos de envío");
});

test("tabulación observable: tabindex>0 primero; -1, disabled y oculto fuera", () => {
  const ax = loadAx();
  const a = makeEl({ tag: "button", id: "a" });
  const b = makeEl({ tag: "button", id: "b", tabIndex: 2 });
  const c = makeEl({ tag: "button", id: "c", tabIndex: 1 });
  const neg = makeEl({ tag: "button", id: "neg", tabIndex: -1 });
  const dis = makeEl({ tag: "button", id: "dis", disabled: true });
  const hid = makeEl({ tag: "button", id: "hid", hidden: true });
  const doc = makeDoc(new Map(), [a, b, c, neg, dis, hid]);
  assert.deepEqual(plain(ax.collectTabbable(doc)), ["c", "b", "a"]);
});

test("BEG-093 AC1: identidad anónima estable y sin depender del índice", () => {
  const ax = loadAx();
  const a = makeEl({ tag: "button" });
  const b = makeEl({ tag: "button" });
  const lista = [a, b];
  const doc = makeDoc(new Map(), lista);
  const s1 = plain(ax.collectTabbable(doc));
  assert.equal(s1.length, 2);
  assert.notEqual(s1[0], s1[1], "dos nodos anónimos reciben identidades distintas");
  // Control sin cambios: recolectar de nuevo no altera la secuencia.
  assert.deepEqual(plain(ax.collectTabbable(doc)), s1);
  // La identidad viaja con el nodo, no con la posición: al mover b
  // delante, su token ocupa la primera posición.
  lista.reverse();
  assert.deepEqual(plain(ax.collectTabbable(doc)), [s1[1], s1[0]]);
});

test("BEG-093 AC2: reordenar anónimos altera la secuencia; sustituir informa identidad nueva", () => {
  const ax = loadAx();
  const a = makeEl({ tag: "button" });
  const b = makeEl({ tag: "button" });
  const lista = [a, b];
  const doc = makeDoc(new Map(), lista);
  const antes = plain(ax.collectTabbable(doc));
  lista.reverse();
  const reordenada = plain(ax.collectTabbable(doc));
  assert.notDeepEqual(reordenada, antes, "reordenar dos anónimos idénticos no debe ser invisible");
  assert.equal(ax.sameSequence(antes, reordenada), false);
  // Sustitución: un botón nuevo e idéntico en el mismo lugar.
  const c = makeEl({ tag: "button" });
  lista[0] = c;
  const sustituida = plain(ax.collectTabbable(doc));
  assert.notDeepEqual(sustituida, reordenada);
  assert.notEqual(sustituida[0], reordenada[0], "el nodo sustituido recibe identidad nueva");
  assert.equal(sustituida[1], reordenada[1], "el nodo no sustituido conserva su identidad");
});

test("BEG-093 AC3: un documento nuevo no hereda la identidad del anterior", () => {
  const ax = loadAx();
  const a = makeEl({ tag: "button" });
  const b = makeEl({ tag: "button" });
  const docViejo = makeDoc(new Map(), [a, b]);
  const antes = plain(ax.collectTabbable(docViejo));

  // Navegación nueva con nodos nuevos: ningún token se hereda.
  const c = makeEl({ tag: "button" });
  const d = makeEl({ tag: "button" });
  const docNuevo = makeDoc(new Map(), [c, d]);
  const despues = plain(ax.collectTabbable(docNuevo));
  for (const t of despues) {
    assert.ok(!antes.includes(t), `token heredado de la navegación anterior: ${t}`);
  }

  // Incluso si el doble reutiliza los objetos, manda el documento:
  // el par (documento, nodo) recibe identidad nueva en el documento nuevo.
  const docReusado = makeDoc(new Map(), [a, b]);
  const reusada = plain(ax.collectTabbable(docReusado));
  for (const t of reusada) {
    assert.ok(!antes.includes(t), `token heredado al reutilizar nodos: ${t}`);
  }
  // Y en el documento nuevo la identidad vuelve a ser estable.
  assert.deepEqual(plain(ax.collectTabbable(docReusado)), reusada);
});

test("veredicto de retorno: vuelve/no vuelve y orden conservado", () => {
  const ax = loadAx();
  const ok = plain(ax.evaluateDialogReturn({
    originId: "abrir", afterCloseId: "abrir",
    tabOrderBefore: ["a", "abrir"], tabOrderAfter: ["a", "abrir"],
  }));
  assert.equal(ok.returnsFocus, true);
  assert.equal(ok.tabOrderPreserved, true);

  const roto = plain(ax.evaluateDialogReturn({
    originId: "abrir", afterCloseId: "otro",
    tabOrderBefore: ["a", "abrir"], tabOrderAfter: ["a", "abrir"],
  }));
  assert.equal(roto.returnsFocus, false, "el retorno roto es hallazgo, jamás éxito");

  const body = plain(ax.evaluateDialogReturn({
    originId: "abrir", afterCloseId: "",
    tabOrderBefore: ["a"], tabOrderAfter: ["a", "b"],
  }));
  assert.equal(body.returnsFocus, false);
  assert.equal(body.tabOrderPreserved, false);
});

test("escape de tabulación: primer id fuera del diálogo", () => {
  const ax = loadAx();
  const dentro = plain(ax.tabEscape(["d1", "d2", "d1"], ["d1", "d2"]));
  assert.equal(dentro.escapes, false);
  const fuera = plain(ax.tabEscape(["d1", "d2", "detras"], ["d1", "d2"]));
  assert.equal(fuera.escapes, true);
  assert.equal(fuera.escapedAt, "detras");
  assert.equal(fuera.index, 2);
});

test("panel por teclado: flechas/Home/End/Enter sin envoltura", () => {
  const ax = loadAx();
  let s = { index: 0, count: 3 };
  s = plain(ax.handlePanelKey("ArrowDown", s));
  assert.equal(s.index, 1);
  s = plain(ax.handlePanelKey("ArrowDown", s));
  s = plain(ax.handlePanelKey("ArrowDown", s)); // tope: no envuelve
  assert.equal(s.index, 2);
  s = plain(ax.handlePanelKey("End", s));
  assert.equal(s.index, 2);
  s = plain(ax.handlePanelKey("Home", s));
  assert.equal(s.index, 0);
  s = plain(ax.handlePanelKey("ArrowUp", s));
  assert.equal(s.index, 0);
  const enter = plain(ax.handlePanelKey("Enter", s));
  assert.equal(enter.activate, true);
  assert.equal(enter.index, 0);
  const vacio = plain(ax.handlePanelKey("Enter", { index: -1, count: 0 }));
  assert.equal(vacio.activate, false);
  assert.equal(vacio.index, -1);
  const otra = plain(ax.handlePanelKey("F9", { index: 1, count: 3 }));
  assert.equal(otra.index, 1);
  assert.equal(otra.activate, false);
});

test("panel real: navegar jamás llama a focus() sobre las opciones", () => {
  const ax = loadAx();
  const docEl = {
    createElement() {
      return {
        id: "", attrs: {}, textContent: "",
        setAttribute(k, v) { this.attrs[k] = v; },
        getAttribute(k) { return this.attrs[k]; },
        focus() { throw new Error("el panel robó el foco"); },
      };
    },
  };
  const container = {
    ownerDocument: docEl,
    children: [],
    attrs: {},
    listeners: {},
    innerHTML: "",
    setAttribute(k, v) { this.attrs[k] = v; },
    removeAttribute(k) { delete this.attrs[k]; },
    getAttribute(k) { return this.attrs[k]; },
    appendChild(child) { this.children.push(child); },
    addEventListener(type, fn) { this.listeners[type] = fn; },
  };
  let activated = null;
  const nav = ax.createPanelNavigator(container, [{ label: "uno" }, { label: "dos" }], (row, i) => {
    activated = { row, i };
  });
  assert.equal(container.attrs["aria-activedescendant"], "ax-row-0");
  nav.handleKey({ key: "ArrowDown", preventDefault() {} });
  assert.equal(container.attrs["aria-activedescendant"], "ax-row-1");
  assert.equal(container.children[1].attrs["aria-selected"], "true");
  nav.handleKey({ key: "Enter", preventDefault() {} });
  assert.equal(activated.i, 1);
  assert.equal(activated.row.label, "dos");
});

test("producción intacta: manifiesto sin debugger ni host_permissions", () => {
  const manifest = JSON.parse(readFileSync(`${EXT}manifest.json`, "utf8"));
  const perms = manifest.permissions || [];
  assert.ok(!perms.includes("debugger"), "sin permiso debugger en la pestaña cotidiana");
  assert.equal(manifest.host_permissions, undefined);
  const content = readFileSync(`${EXT}content.js`, "utf8");
  assert.ok(!content.includes("ax-inspect"), "content.js de producción no carga la inspección QA");
});
