# BEG-043 — Evidencia de la corrección (resync al reconectar)

## Causa raíz

`extension/background.js:connectPort` solo reenviaba el `grant` al
(re)conectar. El anfitrión nuevo nace con el catálogo WebMCP vacío
(su `handle_grant` lo limpia) y `content.js` no reemite la instantánea
sin cambios (firma idéntica), así que tras una caída del anfitrión los
lados divergían hasta el próximo cambio de página. Además, la
instantánea inmediata del observador se emite antes de que exista la
concesión (al inyectarlo en `shareActiveTab`) y el worker la
descartaba `no-active-grant` dándola por emitida en el contenido.

## Arreglo (sin mensajes nuevos al anfitrión)

- `background.js`: `sendWebmcpToHost()` reenvía la instantánea vigente
  como `change` válido de la lista cerrada, tras el grant, en cada
  (re)conexión (`connectPort` y rama de puerto ya conectado).
- `background.js`: al crear la concesión pide
  `begira-refresh-webmcp` (mensaje interno SW↔contenido, no sale al
  anfitrión) y `content.js:checkWebMCP(true)` redescubre forzando la
  emisión aunque la firma no cambie. Sin concesión nada se acepta ni
  se almacena (fail-closed intacto).

## Comandos y recuento (desde la raíz del worktree)

    node --test extension/tests/background.test.mjs        → 12 pass, 0 fail
    node lab/042-puertas/run-puertas.mjs --nivel puro       → 53/53 estado=ok
    node lab/042-puertas/run-puertas.mjs --nivel integracion→ 19/19 estado=ok (puertas.json: 16→19, tres casos BEG-043 en background.test.mjs)
    cargo test --test tab_host_integration                  → 2 passed

Antes/después: con la fuente original y los tests nuevos, AC1 y AC2
fallaban (`pass 10, fail 2`); AC3 ya era guarda verde. Con el arreglo,
12/12. El contrato Rust no cambió (grant/change/revoke cerrado;
`tab_host_integration` verde sin tocar `src/tabhost.rs`).
