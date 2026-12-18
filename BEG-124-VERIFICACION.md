# BEG-124 — Verificación: cápsulas de situación a agentes

Base `b045870`, rama `fix/beg-124-capsulas`. Sin push y sin
tocar `begira-home`.

Qué se construyó (`src/capsule.rs`, módulo nuevo de proyección
—ningún colector ni transporte nuevos— sobre la salud BEG-122
y la situación BEG-121 que esta ya proyecta):

- **Cápsula etiquetada** (`begira-capsule/1`, sobre
  `begira-observation` v1 de BEG-113): cada elemento lleva
  siempre nivel y base registrados —`observed` con base
  `source`, `deduced` con `rule`, `verified` con `evidence`,
  `absent` con motivo— para entidades, relaciones, factores,
  errores, cobertura, identidad y evidencia. Las hipótesis
  (relaciones deducidas, atribución de errores) jamás se
  presentan como hechos; los desconocidos (factor sin
  productor, fuente ausente, identidad sin ventana, evidencia
  sin aprobar) salen `absent` con su motivo cerrado. Bases
  nuevas registradas en `ontology.rs`:
  `capsule.snapshot_diff` (regla del delta) y
  `capsule.approved_summary` (evidencia del resumen exportado
  solo con el fragmento `marcas` aprobado, BEG-123).
- **Superficie**: `GET /v1/capsule` en `serve` (misma
  explicación que `/v1/health`, sin estado entre consultas,
  ligada a la instancia de la sesión) y tres herramientas en
  el servidor MCP existente: `begira_get_capsule` (resumen
  paginado), `begira_get_capsule_delta` (cambios contra la
  cápsula anterior de este servidor) y `begira_get_capsule_ref`
  (detalle de una referencia de la cápsula cacheada). ACP no
  cambia: ya ofrece este servidor MCP con `--with-mcp-context`.
- **Paginación y presupuesto**: `cursor` + `max_bytes`
  (declarados en `budget`, con `next_cursor`, `items_total`,
  `omitted_items` y `truncated`); ninguna página parte un
  elemento ni salta huecos, y si ni un elemento cabe se
  declara `capsule_page_too_small` con el mínimo. La caché
  MCP retiene una sola cápsula (+ su base), ≤2 000 000 B
  (`capsule_too_large` declarado).
- **Sin fuga entre sesiones**: el servidor MCP sigue fijado a
  una instancia (`check_scope` previo, como el resto de
  herramientas); la cápsula declara `session_instance` y
  `subject`, las referencias de situación incorporan el
  sujeto en su huella, y el delta entre sesiones o sujetos
  distintos es `capsule_subject_mismatch` declarado. Sin
  base previa, `capsule_baseline_missing`; referencia ajena,
  `capsule_ref_not_found`. Ningún argumento acepta otra
  sesión, ruta o sujeto.
- **Evidencia (BEG-123)**: sin resúmenes aportados con el
  fragmento aprobado, el elemento es `absent`
  (`fragment_not_approved`); con resumen aprobado entra
  `verified` con su `anchor_revision`. `serve` no cablea
  aún el recorder: por esta superficie siempre se declara
  ausente (ver Límites).
- **Bug preexistente cazado por la integración**: `ObservedIdentity::to_json`
  emitía `{,…}` (coma inicial tras la llave), así que tanto
  `/v1/health` como la cápsula llevaban JSON inválido en su
  campo `identity`. Corregido en la raíz (`src/process.rs`,
  el primer campo pierde su coma separadora) con aserción de
  arranque añadida al test existente.
- Registrado en `src/main.rs`, bases e inventario (42 filas,
  `capsule` `absent_declared`) en `src/ontology.rs`, ruta en
  `src/protocol.rs`, handler en `src/serve.rs`, fila en
  `RETENCIONES.md` y entrada `src/capsule.rs` en
  `lab/042-puertas/mapa-impacto.json`. `docs/contratos.md`
  no requiere regeneración: `--check` en verde sin tocar
  `tabhost.rs`/`jsonwire.rs`/`wit/`.

## Veredicto por criterio

| Criterio | Resultado | Evidencia |
|---|---|---|
| AC1 (agente distingue hechos, hipótesis y desconocidos) | Cumple | `todo_elemento_lleva_nivel_y_base_acorde`: 11 elementos (5 observed, 1 deduced, 1 verified, 4 absent) con nivel+base acordes y resolubles en el registro; la relación sale deduced y la cobertura ausente sale absent. En MCP, `capsule_delta_labels_added_removed_and_changed`: altas/bajas/cambios con su nivel (y el anterior en cambios). Integración: refs == niveles en la página real y `identity_unverifiable:window_id` declarado |
| AC2 (paginación y presupuesto) | Cumple | `paginacion_acotada_sin_huecos_ni_repetidos`: 127 elementos en páginas ≤1024 B, unión exacta sin repetidos, fin con `next_cursor:null`, cursor fuera de rango y página diminuta declarados. `capsule_page_fits_budget_and_paginates` en MCP (≤1024 B por respuesta, sin detail en resumen). Integración: página de 2048 B declarada y respetada |
| AC3 (sin fuga entre sesiones) | Cumple | `referencias_de_otro_sujeto_no_resuelven_en_esta_capsula`: la referencia de la identidad B no resuelve en la cápsula A y su JSON no contiene app ni sesión B. Delta entre sesiones/sujetos: `capsule_subject_mismatch` (test MCP). Integración con dos `serve` y dos MCP: cada cabecera declara solo su instancia y la ajena no aparece; `begira_get_capsule_ref` inexistente → `capsule_ref_not_found` |
| AC4 (comparar bytes y llamadas con contexto bruto) | Cumple | `comparacion_bytes_y_llamadas_frene_al_contexto_bruto` + MEDICION abajo: contexto bruto 99 539 B (snapshot 97 787 B) que no cabe en una sola llamada MCP de 64 KiB sin truncar; primera página de cápsula 2 033 B a presupuesto 2048 (49× menos), 62 páginas para leer todos los resúmenes de 307 elementos y 369 llamadas para reconstruir todo el detalle (páginas + una ampliación por elemento), coste declarado frente a 1 llamada bruta truncada. La cabecera declara `raw_context_bytes` para que el agente compare en cada entrega |
| DoD1 (evidencia atribuida a revisión y entorno; NOT_RUN ≠ PASS) | Cumple en el presupuesto fijado | Comandos y recuentos abajo, con target fresco propio. No corrido (declarado, no PASS): perfil completo con wasmtime, suite de integración completa y `extension/` |
| DoD2 (pruebas proporcionales y regresiones; coste y límites) | Cumple | 6/6 `capsule::` nuevos + 19/19 filtro `mcp::` + 11/11 `ontology::` (registro e inventario tocados) + 7/7 `situation::` + 8/8 `health::` + 25/25 `process::` (bug corregido) + 26/26 `evidence::` + 8/8 `garantias::` (110 por filtros) + integración `capsule_mcp` 1/1, `mcp_stdio` 7/7, `health_explain` 1/1, `domain_correlation` 2/2 (11) + puerta pura 53/53 + `--comprobar-unidades` y contratos `--check` en verde. Límites abajo |
| DoD3 (contrato público documentado; destino autorizado; sin push implícito) | Cumple | Contrato nuevo en la cabecera de `capsule.rs`, ruta en `protocol.rs`, handler en `serve.rs`, herramientas e instrucciones en `mcp.rs`, bases e inventario en `ontology.rs`, `RETENCIONES.md` y mapa de impacto. Destino: rama local `fix/beg-124-capsulas`, sin push |

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm/b124tmp` y
`CARGO_TARGET_DIR=$PWD/target-b124` (target fresco propio,
retirado antes del commit; con él, ningún filtro dio 0 tests).
Perfil ligero `--no-default-features` en las corridas Rust.

```
cargo test --locked --no-default-features --bin begira -- capsule::     # 6 passed; 0 failed
cargo test --locked --no-default-features --bin begira -- mcp::         # 19 passed (incl. mcpclient); 0 failed
cargo test --locked --no-default-features --bin begira -- ontology::    # 11 passed; 0 failed
cargo test --locked --no-default-features --bin begira -- situation::   # 7 passed; 0 failed
cargo test --locked --no-default-features --bin begira -- health::      # 8 passed; 0 failed
cargo test --locked --no-default-features --bin begira -- process::     # 25 passed; 0 failed
cargo test --locked --no-default-features --bin begira -- evidence::    # 26 passed; 0 failed
cargo test --locked --no-default-features --bin begira -- garantias::   # 8 passed; 0 failed
cargo test --locked --no-default-features --test capsule_mcp            # 1 passed; 0 failed
cargo test --locked --no-default-features --test mcp_stdio             # 7 passed; 0 failed
cargo test --locked --no-default-features --test health_explain        # 1 passed; 0 failed
cargo test --locked --no-default-features --test domain_correlation    # 2 passed; 0 failed
cargo test --locked --no-default-features --bin begira -- capsule::tests::comparacion_bytes_y_llamadas_frene_al_contexto_bruto --nocapture
# MEDICION capsula bruto_bytes=99539 bruto_snapshot_bytes=97787 pagina1_bytes=2033 paginas=62 resumen_total_bytes=117161 elementos=307 llamadas_reconstruccion=369
node lab/042-puertas/generar-contratos.mjs --check                      # contratos.md al día (sin regenerar, exit 0)
node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro        # puro: estado=ok 53/53, 0 fallidas, 0 bloqueadas
node lab/042-puertas/run-puertas.mjs --comprobar-unidades               # selección, evaluación y ejecución cuadran por separado
```

Durante el desarrollo la integración cazó el JSON inválido de
`identity` descrito arriba (la primera llamada real a
`/v1/capsule` no parseaba): se corrigió el productor
(`process.rs`), nunca el consumidor. `src/capsule.rs`,
`src/mcp.rs` y `tests/capsule_mcp.rs` quedan limpios a
rustfmt (aplicado solo a esos ficheros, con la deriva de
formateo revertida); sin warnings nuevos en los ficheros
tocados (los warnings de compilación son previos en
`pipelinek.rs`, `tabhost.rs` y afines).

## Límites declarados

- En `serve` la identidad de sesión sigue sin ventana
  consentida (el mismo límite de BEG-122): la cápsula real se
  declara `identity_unverifiable:window_id` con sujeto `null`
  y sin entidades de situación; la proyección completa con
  sujeto se demuestra en los unitarios con identidad
  completa. Cablear la ventana real es trabajo de la capa
  que la conceda.
- `serve` no posee un `FlightRecorder` cableado: por la
  superficie HTTP/MCP la evidencia siempre se declara
  `absent` (`fragment_not_approved`). La entrada `verified`
  con resumen aprobado existe en el módulo y está probada;
  cablear recorder + aprobación en `serve` queda para
  quien conecte esa superficie.
- El delta MCP compara contra la cápsula anterior obtenida
  por este mismo servidor (no contra `Situation::delta`
  persistente): reiniciar el servidor MCP pierde la base y
  el delta lo declara (`capsule_baseline_missing`); la
  resincronización es `begira_get_capsule`.
- Leer TODOS los resúmenes por páginas puede sumar más
  bytes que el bruto (117 161 B frente a 99 539 B en la
  medición, por cabeceras repetidas y bases visibles): el
  ahorro de la cápsula es por llamada y selectivo —primera
  página 49× menor y ampliación solo de lo pedido—, no un
  ahorro de reconstrucción total.
- Las referencias de factores y errores (`f-*`, `x-*`) no
  llevan el sujeto en el propio ref: el ámbito lo imponen
  la sesión fijada del servidor MCP, la comprobación previa
  y la cabecera declarada. Las de situación sí incorporan
  el sujeto en su huella.
- Presupuesto acotado cumplido: binario ligero + módulo y
  vecinos tocados + integraciones MCP/salud/correlación +
  puerta pura completa + comprobar-unidades. No se corrió
  el perfil completo (wasmtime) ni la suite de integración
  completa; el cambio no toca esa superficie.
