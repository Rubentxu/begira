// BEG-014 — atspi-guide.js (solo QA) con DOM simulado: pausa y
// consulta por teclado sin mover document.activeElement, ráfaga
// idéntica anunciada una sola vez, vacío nunca anunciado. Estos
// tests automáticos NO prueban locución: la garantía de escucha
// real con Orca queda pendiente de la pasada humana (ver
// atspi-informe.md). También: el manifiesto de producción sigue
// sin debugger ni host_permissions (límite de BEG-007 intacto).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const EXT = fileURLToPath(new URL("../", import.meta.url));

function loadGuide() {
  const code = readFileSync(`${EXT}atspi-guide.js`, "utf8");
  const ctx = vm.createContext({ console });
  vm.runInContext(code, ctx, { filename: "atspi-guide.js" });
  return vm.runInContext("globalThis.__begiraAtspiGuideFactory", ctx);
}

// Documento simulado con espía de focus(): cualquier llamada a
// focus() sobre cualquier elemento cuenta, y activeElement es
// observable para probar que la guía no lo mueve.
function makeDoc() {
  const doc = { focusCalls: 0, activeElement: null };
  function el(id) {
    return {
      id,
      focus() {
        doc.focusCalls += 1;
        doc.activeElement = this;
      },
    };
  }
  doc.taskButton = el("tarea-observada");
  doc.activeElement = doc.taskButton;
  return doc;
}

test("guía: ráfaga idéntica anuncia una sola vez y cuenta el resto", () => {
  const g = loadGuide();
  const delivered = [];
  const an = g.createAnnouncer((t) => delivered.push(t));
  assert.equal(an.announce("Botón Abrir, enfocado").announced, true);
  for (let i = 0; i < 4; i++) {
    const v = an.announce("Botón Abrir, enfocado");
    assert.equal(v.announced, false);
    assert.equal(v.reason, "duplicate");
  }
  // Misma grafía de espacios tras limpiar: sigue siendo duplicado.
  assert.equal(an.announce("  Botón   Abrir,  enfocado ").announced, false);
  assert.deepEqual(delivered, ["Botón Abrir, enfocado"]);
  const stats = an.stats();
  assert.equal(stats.suppressedDuplicates, 5);
  // Un cambio real sí se anuncia.
  assert.equal(an.announce("Botón Cerrar, enfocado").announced, true);
  assert.equal(delivered.length, 2);
});

test("guía: pausa por teclado detiene anuncios sin mover el foco", () => {
  const g = loadGuide();
  const doc = makeDoc();
  const delivered = [];
  const an = g.createAnnouncer((t) => delivered.push(t));
  assert.equal(an.announce("Paso 1 de 3").announced, true);
  const r = an.handleKey("p", "Paso 1 de 3");
  assert.equal(r.action, "toggle-pause");
  assert.equal(r.paused, true);
  assert.equal(an.isPaused(), true);
  // En pausa los automáticos no salen (contados, no en silencio).
  assert.equal(an.announce("Paso 2 de 3").reason, "paused");
  assert.equal(an.announce("Paso 3 de 3").reason, "paused");
  assert.equal(an.stats().suppressedPaused, 2);
  // Reanudar con la misma tecla.
  const r2 = an.handleKey("p", "Paso 1 de 3");
  assert.equal(r2.paused, false);
  // La guía jamás llamó a focus() ni movió el foco de la tarea.
  assert.equal(doc.focusCalls, 0);
  assert.equal(doc.activeElement, doc.taskButton);
});

test("guía: consulta por teclado no roba el foco ni repite sola", () => {
  const g = loadGuide();
  const doc = makeDoc();
  const delivered = [];
  const an = g.createAnnouncer((t) => delivered.push(t));
  an.handleKey("p", "Paso 1"); // pausa
  const q = an.handleKey("?", "Paso 2 de 3, manifiesto ausente");
  assert.equal(q.action, "query");
  assert.equal(q.verdict.announced, true);
  assert.equal(q.verdict.reason, "query");
  assert.deepEqual(delivered.at(-1), "Paso 2 de 3, manifiesto ausente");
  // Tras consultar (sin pausa), el automático no repite lo ya oído.
  const an2 = g.createAnnouncer(() => {});
  an2.query("Paso 2 de 3, manifiesto ausente");
  const after = an2.announce("Paso 2 de 3, manifiesto ausente");
  assert.equal(after.announced, false);
  assert.equal(after.reason, "duplicate");
  // Reanudar se anuncia como «Guía reanudada» (cambia el último).
  const back = an.handleKey("p", "");
  assert.equal(back.paused, false);
  assert.equal(back.verdict.announced, true);
  assert.equal(back.verdict.text, "Guía reanudada");
  assert.equal(doc.focusCalls, 0);
  assert.equal(doc.activeElement, doc.taskButton);
});

test("guía: vacío nunca se anuncia ni se inventa", () => {
  const g = loadGuide();
  const delivered = [];
  const an = g.createAnnouncer((t) => delivered.push(t));
  assert.equal(an.announce("   ").reason, "empty");
  assert.equal(an.query("").reason, "empty");
  assert.equal(an.handleKey("h", "  ").verdict.reason, "empty");
  assert.deepEqual(delivered, []);
});

test("guía: teclas ajenas a la guía no anuncian", () => {
  const g = loadGuide();
  assert.equal(g.handleGuideKey("p").action, "toggle-pause");
  assert.equal(g.handleGuideKey("?").action, "query");
  assert.equal(g.handleGuideKey("h").action, "query");
  assert.equal(g.handleGuideKey("ArrowDown").action, "none");
  assert.equal(g.handleGuideKey("Enter").action, "none");
  const delivered = [];
  const an = g.createAnnouncer((t) => delivered.push(t));
  assert.equal(an.handleKey("ArrowDown", "Botón").action, "none");
  assert.deepEqual(delivered, []);
});

test("guía: el manifiesto de producción sigue sin debugger ni host_permissions", () => {
  const manifest = JSON.parse(readFileSync(`${EXT}manifest.json`, "utf8"));
  const perms = [
    ...(manifest.permissions ?? []),
    ...(manifest.host_permissions ?? []),
  ];
  assert.ok(!perms.includes("debugger"), "sin debugger (BEG-007)");
  assert.ok(!perms.includes("host_permissions"), "sin host_permissions");
  const content = readFileSync(`${EXT}atspi-guide.js`, "utf8");
  assert.ok(!content.includes(".focus("), "la guía jamás llama a focus()");
});
