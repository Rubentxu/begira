# BEG-066 — Verificación: una única codificación JSON entre adaptadores

Un cambio de serialización debe poder probarse una vez sin depender del
navegador. Antes había que tocar tres copias y el anfitrión de pestaña.

## Causa raíz: las copias que existían

- `src/mcp.rs` (servidor MCP, BEG-020), `src/acp.rs` (cliente ACP,
  BEG-023) y `src/mcpclient.rs` (cliente MCP, BEG-021) mantenían cada
  uno su copia **idéntica** de `render`/`render_into` (1258 bytes,
  diff vacío entre las tres) y de `obj_get`/`obj_get_str` (más
  `obj_get_bool` en ACP).
- Los tres importaban el tipo `Json`, `json_string` y `parse_json`
  desde `src/tabhost.rs` (anfitrión Native Messaging, BEG-007): el
  renderizador vivía en un módulo de navegador.
- MCP y ACP duplicaban además el sobre `result` (`render_result` ≈
  `rpc_result_reply`, mismo orden `jsonrpc,id,result`); ACP y el
  cliente MCP construían a mano los sobres de petición/notificación.

## Diseño: módulo nuevo mínimo `jsonwire`

Criterio declarado: módulo nuevo `src/jsonwire.rs`, sin dependencias,
en vez de reutilizar un módulo existente (todos eran de dominio).
Contiene, movido verbatim desde `tabhost.rs`: el tipo `Json`
(orden de campos = orden del `Vec`, duplicados incluidos), los
accesores `obj_get*`/`keys_subset`, `json_string`, el parser
`parse_json` (profundidad 32, surrogates y controles crudos
rechazados) y su escaparate. Nuevo en un solo sitio: `render`
(mismos números: enteros sin fracción en [-9e15, 9e15], resto con
`Display` de f64) y los sobres `render_result`, `render_error`,
`render_request`, `render_notification` con el orden ya documentado.

Único cambio de coste: el renderizador escapa con `escape_into`
directo en el búfer de salida; antes cada cadena/clave pasaba por la
`String` intermedia de `json_string`. Salida byte a byte igual.

Los tres adaptadores usan `jsonwire` y borran sus copias
(`rpc_request`/`rpc_result_reply` en ACP pasan a
`render_request`/`render_result`; `rpc_refusal_reply` queda como
mensaje propio ACP delegando en `render_error`). `tabhost.rs` deja
de ser la fuente: consume `jsonwire` y ya no exporta el JSON.
El resto de consumidores (`findings`, `internal_measure`,
`nextdraw`, `proposal`, `representation`, `save_watch`,
`web_delegate`, `webmcp`, `main`) solo cambia la ruta de import,
sin tocar lógica. Fuera de alcance y sin tocar: los `json_string`
propios de `evidence.rs`/`clipping.rs`.

## Equivalencia: corpus único antes/después

El corpus dorado vive una vez en los tests de `src/jsonwire.rs`
(Unicode y escapes, controles U+0001/U+007F/U+0085, números y el
borde ±9e15/1e16, orden y duplicados, vacíos, los cuatro sobres,
parser con límites y round-trip `1e2→100`, `-0→0`). Las tres copias
viejas eran idénticas entre sí (diff vacío), así que no divergían;
para demostrar que los dorados son la salida anterior se ejecutó el
código viejo (base 29c1b97 en un worktree temporal) sobre el mismo
corpus: las 19 salidas de `render`/sobres coincidieron byte a byte
con los dorados nuevos. Ninguna expectativa de la suite cambió de
salida; solo se renombraron llamadas en un test de ACP.

## Medición AC#3: lectura MCP de pantalla completa

Mismo corpus en ambos lados (test
`pantalla_completa_unicode_bajo_presupuesto` en `src/mcp.rs`:
instantánea de 200 líneas Unicode de ~380 caracteres, presupuesto
`MAX_TOOL_BYTES`; contadores temporales equivalentes insertados en
el renderizador viejo y en `jsonwire`, retirados tras medir):

| Métrica | Antes | Después |
| --- | --- | --- |
| Bytes finales emitidos | 65387 | 65387 |
| Líneas conservadas / omitidas | 128 / 72 | 128 / 72 |
| Pasadas de render en `apply_budget` | 10 | 10 |
| Bytes serializados (suma de pasadas) | 692631 | 692631 |
| Clones completos de `data` | 9 | 9 |
| Copias intermedias por cadena (`json_string`) | 1526 llamadas, 690554 bytes | 0 / 0 |
| Consultas upstream por `tools/call` | 2 | 2 |

Descomposición de pasadas (igual en ambos): 1 chequeo de `lines` +
7 sondas de búsqueda binaria + 1 chequeo de `changed` + 1 final;
clones: 1 + 7 + 1. Consultas: `check_scope` (`/evidence`) y
`/screen`, medidas por delta en el recorrido stdio de abajo
(antes: mismo camino, `call_tool` no se tocó).

## Recorridos stdio (DoD)

- Suite completa en verde, incluidos los recorridos stdio reales
  ya existentes: `tests/mcp_stdio.rs` (servidor MCP),
  `tests/mcp_client.rs` (cliente MCP) y `tests/acp_client.rs` (ACP).
- Sonda adicional con el mismo marcador Unicode
  (`ñandú € 🎉 "comilla" \ barra<TAB>café — corpus`) por los tres
  adaptadores: el interior escapado es idéntico en la respuesta del
  servidor MCP (con round-trip exacto a la línea original), en el
  prompt saliente y el stdout de ACP, y en el `resources/read`
  saliente y el hecho renderizado del cliente MCP.

## Comandos (desde la raíz del worktree)

    CARGO_TARGET_DIR=$PWD/target cargo test
    CARGO_TARGET_DIR=$PWD/target cargo test --bin begira -- corpus pantalla_completa

Resultado: 593 tests en verde (423 unitarios, 6 de ellos nuevos:
5 de corpus en `jsonwire` y 1 de pantalla completa en `mcp`),
0 fallos. Sin cambios de semántica de protocolo, sin backlog, sin push.
