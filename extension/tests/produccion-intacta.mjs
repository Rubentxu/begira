// BEG-118 — Artefacto reutilizable de la garantía G2 (ver
// lab/042-puertas/mapa-garantias.md): el manifiesto de producción
// sigue sin «debugger» ni «host_permissions» (límite de BEG-007).
//
// Antes, esta misma aserción vivía copiada en tres ficheros
// (atspi-guide, ax-inspect, style-inspect) con variantes de forma.
// Ahora se define una sola vez aquí, afirmando la conjunción de las
// tres formas actuales. Cada prueba conserva además su tercera
// aserción propia (la guía jamás llama a focus(); content.js no
// carga ax-inspect ni style-inspect), que no es parte de esta
// garantía y sigue en su fichero.
//
// Entrada: ruta del directorio de la extensión (con «manifest.json»).
// Lanza AssertionError si la garantía se rompe; no devuelve nada.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

export function comprobarManifiestoProduccion(extDir) {
  const manifest = JSON.parse(readFileSync(`${extDir}manifest.json`, "utf8"));
  const perms = [
    ...(manifest.permissions ?? []),
    ...(manifest.host_permissions ?? []),
  ];
  assert.ok(!perms.includes("debugger"), "sin permiso debugger en la pestaña cotidiana (BEG-007)");
  assert.ok(!perms.includes("host_permissions"), "sin host_permissions");
  assert.equal(manifest.host_permissions, undefined);
}
