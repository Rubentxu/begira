// BEG-012 — style-inspect.js (solo QA) con DOM simulado:
// correlación acotada (geometría, CSS calculado, escala, fuente,
// variante, componente, tema, reglas que ganan), clasificación de
// token solo con referencia aplicable, evidencia visual omitida
// con campos excluidos sin filtrar valores, y producción intacta.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const EXT = fileURLToPath(new URL("../", import.meta.url));

function loadStyle() {
  const code = readFileSync(`${EXT}style-inspect.js`, "utf8");
  const ctx = vm.createContext({ console });
  vm.runInContext(code, ctx, { filename: "style-inspect.js" });
  return vm.runInContext("globalThis.__begiraStyleFactory", ctx);
}

const plain = (v) => JSON.parse(JSON.stringify(v));

function makeStyle(map = {}) {
  const names = Object.keys(map);
  const style = {
    length: names.length,
    getPropertyValue: (n) => (n in map ? map[n] : ""),
  };
  names.forEach((n, i) => { style[i] = n; });
  return style;
}

function makeEl(opts = {}) {
  const classes = opts.classes || [];
  const el = {
    tagName: (opts.tag || "DIV").toUpperCase(),
    id: opts.id || "",
    value: opts.value,
    scrollWidth: opts.scrollWidth ?? 100,
    clientWidth: opts.clientWidth ?? 100,
    scrollHeight: opts.scrollHeight ?? 20,
    clientHeight: opts.clientHeight ?? 20,
    classList: {
      length: classes.length,
      item: (i) => classes[i] || null,
      contains: (c) => classes.includes(c),
    },
    getAttribute: (k) => (k in (opts.attrs || {}) ? opts.attrs[k] : null),
    getBoundingClientRect: () => opts.rect || { x: 10, y: 20, width: 180, height: 24 },
    matches: (sel) => (opts.matches || []).includes(sel),
    querySelectorAll: (sel) => opts.children || [],
    parentElement: opts.parent || null,
  };
  return el;
}

function makeDoc(opts = {}) {
  const computedMap = opts.computed || {};
  return {
    documentElement: opts.documentElement || makeEl({ tag: "html" }),
    body: opts.body || makeEl({ tag: "body" }),
    defaultView: {
      devicePixelRatio: opts.dpr ?? 1,
      innerWidth: 800,
      innerHeight: 600,
      visualViewport: { scale: 1 },
      matchMedia: (q) => ({ matches: q.includes("dark") ? !!opts.prefersDark : false }),
      getComputedStyle: () => makeStyle(computedMap),
    },
    fonts: {
      check: () => opts.fontCheck ?? true,
      [Symbol.iterator]: function* () { yield* (opts.faces || []); },
    },
    styleSheets: opts.sheets || [],
    querySelectorAll: () => opts.topLevelFields || [],
  };
}

test("truncamiento: medición con tolerancia y recorte exigido", () => {
  const fx = loadStyle();
  const trunc = plain(fx.measureTruncation({
    scrollWidth: 400, clientWidth: 180, scrollHeight: 20, clientHeight: 20,
    overflowX: "hidden", overflowY: "visible", textOverflow: "ellipsis",
  }));
  assert.equal(trunc.isTruncated, true);
  assert.equal(trunc.axis, "horizontal");
  assert.equal(trunc.textOverflowEllipsis, true);

  const dentroDeTolerancia = plain(fx.measureTruncation({
    scrollWidth: 181, clientWidth: 180, scrollHeight: 20, clientHeight: 20,
    overflowX: "hidden", overflowY: "hidden", textOverflow: "ellipsis",
  }));
  assert.equal(dentroDeTolerancia.isTruncated, false);

  const sinRecorte = plain(fx.measureTruncation({
    scrollWidth: 400, clientWidth: 180, scrollHeight: 20, clientHeight: 20,
    overflowX: "visible", overflowY: "visible", textOverflow: "clip",
  }));
  assert.equal(sinRecorte.isTruncated, false);
  assert.equal(sinRecorte.horizontalOverflow, true, "desborde sí, truncamiento no");
});

test("token: defecto solo con referencia aplicable y desviación real", () => {
  const fx = loadStyle();
  const defecto = plain(fx.classifyTokenDeviation({
    property: "font-size", expected: "20px", actual: "13px",
    referenceApplicable: true, reference: "escala/titulo=20px",
  }));
  assert.equal(defecto.classification, "token-defect");
  assert.equal(defecto.isDefect, true);
  assert.equal(defecto.reference, "escala/titulo=20px");

  const conforme = plain(fx.classifyTokenDeviation({
    property: "font-size", expected: "20px", actual: "20PX",
    referenceApplicable: true, reference: "escala/titulo=20px",
  }));
  assert.equal(conforme.classification, "conforming");
  assert.equal(conforme.isDefect, false);

  const propuesta = plain(fx.classifyTokenDeviation({
    property: "font-size", expected: "20px", actual: "15px",
    referenceApplicable: false, reference: "",
  }));
  assert.equal(propuesta.classification, "design-proposal");
  assert.equal(propuesta.isDefect, false, "sin referencia jamás es error");
});

test("evidencia visual: omitida con excluidos, clip acotado si no", () => {
  const fx = loadStyle();
  const omitida = plain(fx.visualEvidenceDecision({ requested: true, hasExcludedFields: true, clip: { x: 0 } }));
  assert.equal(omitida.status, "omitted-excluded-fields");
  assert.equal(omitida.reason, "evidencia visual omitida: región con campos excluidos");
  assert.equal(omitida.clip, null);

  const noPedida = plain(fx.visualEvidenceDecision({ requested: false, hasExcludedFields: true }));
  assert.equal(noPedida.status, "not-requested");

  const clip = plain(fx.boundedClip({ x: 5, y: 5, width: 100, height: 20 }, 999, 2));
  assert.equal(clip.x, 0, "margen acotado y origen nunca negativo");
  assert.equal(clip.width, 100 + 2 * 64, "margen con tope de 64px");
  assert.equal(clip.scale, 2);
});

test("inspección correlaciona geometría, estilo, fuente, variante, tema y regla", () => {
  const fx = loadStyle();
  const sheet = {
    href: null,
    cssRules: [
      {
        selectorText: "#truncado-defecto",
        style: makeStyle({ "font-size": "13px", "white-space": "nowrap", "--superficie": "#fff" }),
      },
      {
        selectorText: ":root",
        style: makeStyle({ "--superficie": "#fff" }),
      },
    ],
  };
  const el = makeEl({
    id: "truncado-defecto",
    classes: ["truncado"],
    attrs: {
      "data-component": "tarjeta-titulo",
      "data-variant": "compacta",
      "data-token-reference": "escala-tipografica/titulo=20px",
      "data-expected-font-size": "20px",
    },
    matches: ["#truncado-defecto"],
    scrollWidth: 420, clientWidth: 180,
  });
  const doc = makeDoc({
    computed: {
      "font-family": '"BegiraEnsayo", Arial, sans-serif',
      "font-size": "13px",
      "font-weight": "400",
      "line-height": "1.2",
      "white-space": "nowrap",
      "text-overflow": "ellipsis",
      "overflow-x": "hidden",
      "overflow-y": "hidden",
      "display": "block",
      "--superficie": "#ffffff",
    },
    faces: [{ family: "BegiraEnsayo", weight: "400", style: "normal", status: "loaded" }],
    sheets: [sheet],
  });
  const r = plain(fx.inspectElement(doc, el));
  assert.equal(r.geometry.rect.width, 180);
  assert.equal(r.geometry.scale.devicePixelRatio, 1);
  assert.equal(r.geometry.truncation.isTruncated, true);
  assert.equal(r.geometry.truncation.axis, "horizontal");
  assert.equal(r.computed.fontSize, "13px");
  assert.equal(r.computed.whiteSpace, "nowrap");
  assert.equal(r.computed.textOverflow, "ellipsis");
  assert.equal(r.font.family, "BegiraEnsayo");
  assert.equal(r.font.checkLoaded, true);
  assert.equal(r.font.faces[0].status, "loaded");
  assert.equal(r.variant, "compacta");
  assert.equal(r.component, "tarjeta-titulo");
  assert.equal(r.theme.cssVars["--superficie"], "#ffffff");
  assert.ok(r.winningRules.some((w) => w.selector === "#truncado-defecto" && w.declarations["font-size"] === "13px"));
  assert.equal(r.token.classification, "token-defect");
  assert.equal(r.token.isDefect, true);
  assert.equal(r.token.reference, "escala-tipografica/titulo=20px");
});

test("sin referencia en la página: propuesta, jamás defecto", () => {
  const fx = loadStyle();
  const el = makeEl({
    id: "truncado-propuesta",
    attrs: { "data-expected-font-size": "20px" },
    scrollWidth: 400, clientWidth: 180,
  });
  const doc = makeDoc({
    computed: { "font-size": "15px", "white-space": "nowrap", "overflow-x": "hidden", "overflow-y": "hidden" },
  });
  const r = plain(fx.inspectElement(doc, el));
  assert.equal(r.token.classification, "design-proposal");
  assert.equal(r.token.isDefect, false);
});

test("control negativo sin truncamiento: geometría limpia y token conforme", () => {
  const fx = loadStyle();
  const el = makeEl({
    id: "control-negativo",
    attrs: { "data-token-reference": "escala/cuerpo=16px", "data-expected-font-size": "16px" },
    scrollWidth: 40, clientWidth: 300,
  });
  const doc = makeDoc({
    computed: { "font-size": "16px", "white-space": "normal", "overflow-x": "visible", "overflow-y": "visible" },
  });
  const r = plain(fx.inspectElement(doc, el));
  assert.equal(r.geometry.truncation.isTruncated, false);
  assert.equal(r.token.classification, "conforming");
});

test("campo excluido en la región: visual omitida y ningún valor filtrado", () => {
  const fx = loadStyle();
  const input = makeEl({ tag: "input", attrs: { type: "text" }, value: "VALOR_SECRETO" });
  const container = makeEl({ id: "truncado-excluido", children: [input] });
  const doc = makeDoc({
    computed: { "font-size": "14px", "white-space": "nowrap", "overflow-x": "hidden", "overflow-y": "hidden" },
  });
  const r = plain(fx.inspectElement(doc, container, { visual: true }));
  assert.equal(r.visualEvidence.status, "omitted-excluded-fields");
  assert.equal(r.visualEvidence.reason, "evidencia visual omitida: región con campos excluidos");
  assert.equal(r.visualEvidence.clip, null);
  assert.ok(!JSON.stringify(r).includes("VALOR_SECRETO"), "el valor del campo jamás sale");
  assert.equal(r.computed.fontSize, "14px", "el resto de la inspección sigue íntegro");
});

test("tema oscuro por clase en la raíz", () => {
  const fx = loadStyle();
  const root = makeEl({ tag: "html", classes: ["tema-oscuro"] });
  const el = makeEl({ id: "x" });
  const doc = makeDoc({ documentElement: root, computed: { "font-size": "16px" } });
  const r = plain(fx.inspectElement(doc, el));
  assert.equal(r.theme.name, "oscuro");
});

test("producción intacta: manifiesto sin debugger ni host_permissions", () => {
  const manifest = JSON.parse(readFileSync(`${EXT}manifest.json`, "utf8"));
  const perms = manifest.permissions || [];
  assert.ok(!perms.includes("debugger"), "sin permiso debugger en la pestaña cotidiana");
  assert.equal(manifest.host_permissions, undefined);
  const content = readFileSync(`${EXT}content.js`, "utf8");
  assert.ok(!content.includes("style-inspect"), "content.js de producción no carga la inspección QA");
});
