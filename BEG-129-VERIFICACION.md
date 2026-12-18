# BEG-129 — Verificación: escalado a System 2 con contexto mínimo

Base `966ebf4`, rama `fix/beg-129-system2`, commits `8356b93`
(código) y `3e5e02b` (retenciones y mapa) sobre esa base; este
documento va en el commit siguiente. Sin push y sin tocar
`begira-home`.

Qué se construyó (`src/system2.rs`, módulo nuevo sobre
`decision.rs`/`capsule.rs`/`reflex.rs`/`turn.rs`, con dos
helpers puros nuevos en `src/acp.rs`; `mcp.rs` intacto, la
cápsula ya se sirve por MCP desde BEG-124):

- **Ledger de escalado** (`EscalationLedger`): decide la ruta
  con el informe de la vía local (`route`: alguna respuesta
  aplicada cierra el caso; ninguna aplicada lo deja ambiguo)
  y escala el caso ambiguo **una vez**, con huella de caso
  (sesión, revisión esperada, preguntas y referencias de
  cápsula con nivel+base). Repetir el mismo caso —resuelto,
  preservado o cancelado— deduplica sin nueva llamada; no
  hay bucle de escalado por construcción.
- **Contexto mínimo**: solo los resúmenes (`summary_json`) de
  los ítems referenciados por las preguntas, contrastados
  contra la cápsula recibida con el mismo nivel+base
  declarados. Sin referencia, ausente o con base distinta no
  se escala nada y la incertidumbre se conserva declarada.
  El detalle ampliable y los ítems no referenciados nunca
  entran en el prompt, renderizado en
  `acp::render_escalation_prompt` (reutilizado también por
  `send_cancel_notification` vía `render_escalation_cancel`).
- **Presupuesto acotado y contado**: política con topes de
  llamadas totales (64), bytes por llamada (65 536) y totales
  (1 048 576), y de casos rastreados (256, expulsión FIFO de
  terminales contada). Las reservas de los pendientes cuentan
  al empezar; llamada y bytes se cobran al enviar. Los
  descartes de respuesta se agregan en los contadores
  existentes de BEG-127 (`System2Counters::decision`), sin
  segundo vocabulario.
- **Aplicación por `evaluate`** (BEG-127): identidad del
  sobre, revisión calculada, plazo y TTL deciden, inclusivos
  en la frontera como allí. Candidato aplicado siempre
  `deduced` con `verified:false`, `permission:false` y
  `turn_touched:false`.
- **Cancelación y tardía**: `cancel` libera la reserva sin
  consumir llamada ni bytes y devuelve la notificación ACP
  `session/cancel` (sin `id`, un único intento por caso).
  Completar tras cancelar no llama al agente (ningún turno
  nuevo). Una respuesta tardía (`apply_late`) pasa por el
  mismo `evaluate` solo para contar el descarte: nunca muta
  el estado vigente ni sus candidatos.
- **Sin agente, incertidumbre conservada**: `Preserved`
  con motivo cerrado (`agent_absent`, `insufficient_context`,
  `context_ref_missing`, `over_budget_*`,
  `system2_abstained`, `batch_discarded`), candidatos vacíos
  y `answered:false`. La ausencia de respuesta jamás se
  presenta como respuesta; la abstención de System 2
  conserva igual.
- **Turno humano intacto**: el módulo no recibe ni concede
  turno (BEG-022); el test con un `TurnManager` real muestra
  la vista de estado idéntica antes y después de escalar y
  cancelar.
- **Agente**: doble ACP fiel y etiquetado
  (`ScriptedSystem2Agent`, proveedor `system2-acp-double@v1`
  registrado en `ontology.rs`): guion por pregunta, latencia,
  revisión calculada y TTL configurables, llamadas y prompts
  registrados. Ninguna llamada real a un LLM. Registrado en
  `src/main.rs`, fila `system2` en `ADAPTER_INVENTORY` (45
  módulos, `absent_declared` justificado), fila en
  `RETENCIONES.md` y entrada `src/system2.rs` en
  `lab/042-puertas/mapa-impacto.json`.

## Veredicto por criterio

| Criterio | Resultado | Evidencia |
|---|---|---|
| AC1 (caso conocido resuelto sin LLM) | Cumple | `conocido_local_resuelto_sin_escalar`: el local determinista aplica 1 respuesta, ruta `LocalResolved`, doble System 2 con 0 llamadas y 0 bytes. `conocido_reflex_cierra_sin_agente`: la regla builtin `operation_timeout` de Reflex emite su candidato deducido validable sin agente ni ledger tocado |
| AC2 (caso ambiguo escala una vez) | Cumple | `ambiguo_escala_una_vez_y_deduplica`: abstención local → 1 llamada, candidato `deduced` con base `decision.system2-acp-double@v1`, `verified:false`/`permission:false`/`turn_touched:false`, coste 3 declarado; repetir el caso devuelve `AlreadyTracked{Resolved}` con `deduplicated=1` y las llamadas siguen en 1 |
| AC3 (respuesta tardía no modifica el estado vigente) | Cumple | `cancelacion_no_inicia_turno_y_descarta_tardia`: completar tras cancelar no llama al agente (0 llamadas, 0 bytes) y la notificación es `session/cancel` sin `id`. `tardia_tras_resolver_no_modifica_estado`: respuesta sobre revisión 6 tras resolver → `LateDiscarded`, `stale_batches=1`, candidatos vigentes intactos. `revision_obsoleta_y_plazo_descartan_el_lote`: revisión obsoleta y latencia sobre el plazo preservan con `batch_discarded` |
| AC4 (sin agente se conserva la incertidumbre) | Cumple | `sin_agente_conserva_incertidumbre_declarada`: `Preserved{agent_absent}`, `answered:false`, `candidates:[]`, y repetir con agente ya presente sigue deduplicado con 0 llamadas (sin bucle contra el ausente). `abstencion_system2_conserva_incertidumbre`: la abstención del agente conserva igual, contada en `decision.abstained` |
| DoD1 (evidencia atribuida a revisión y entorno; NOT_RUN ≠ PASS) | Cumple en el presupuesto fijado | Comandos y recuentos abajo, sobre `3e5e02b` (código en `8356b93`). No corrido (declarado, no PASS): perfil completo con wasmtime, suite de integración completa y `extension/` |
| DoD2 (pruebas proporcionales y regresiones; coste y límites) | Cumple | 13/13 `system2::` nuevos + 18/18 `acp::` (2 nuevos: prompt mínimo y cancelación) + vecinos: 11 `ontology::`, 12 `decision::`, 6 `capsule::`, 13 `reflex::`, 6 `turn::`, 8 `garantias::` (87 en la corrida conjunta) + integración `acp_client` 17/17 + puerta pura 53/53 + `--comprobar-unidades` + `--check` de contratos en verde. Límites abajo |
| DoD3 (contrato público documentado; destino autorizado; sin push implícito) | Cumple | Contrato en la cabecera de `system2.rs` y en los helpers de `acp.rs`, registro e inventario en `ontology.rs`, `RETENCIONES.md` y mapa de impacto. `docs/contratos.md` no requiere regeneración: `--check` en verde sin tocar `tabhost.rs`/`jsonwire.rs`/`wit/`. Destino: rama local `fix/beg-129-system2`, sin push |

Extras declarados con prueba: presupuesto de llamadas y
bytes (`presupuesto_de_llamadas_y_bytes`: por-llamada y total
con rechazo contado y 0 llamadas al exceder), contexto
mínimo (`contexto_minimo_solo_referenciados`: incluidos 1,
omitidos 2; el prompt lleva nivel+base y no lleva el segundo
ítem, el no referenciado ni detalle alguno),
contexto insuficiente o no resuelto (`..._preserva`:
sin referencia, ausente y base cruzada preservan sin llamar),
turno intacto (`autoridad_del_turno_intacta`: vista JSON del
`TurnManager` idéntica) y registro acotado
(`registro_acotado_con_expulsion_contada`: 3 casos con tope 2,
`evicted_cases=1`).

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm` (`/tmp` al 100%) y
`CARGO_TARGET_DIR=$PWD/target-beg129` (target fresco propio,
retirado antes de los commits; con él, ningún filtro dio 0
tests). Perfil ligero `--no-default-features` en las
corridas Rust.

```
cargo test --locked --no-default-features --bin begira -- system2::   # 13 passed; 0 failed
cargo test --locked --no-default-features --bin begira -- acp::       # 18 passed; 0 failed
cargo test --locked --no-default-features --bin begira -- system2:: acp:: ontology:: decision:: capsule:: reflex:: turn:: garantias::   # 87 passed; 0 failed (corrida conjunta)
cargo test --locked --no-default-features --test acp_client          # 17 passed; 0 failed
node lab/042-puertas/generar-contratos.mjs --check                   # contratos.md al día (sin regenerar, exit 0)
node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro     # puro: estado=ok 53/53, 0 fallidas, 0 bloqueadas
node lab/042-puertas/run-puertas.mjs --comprobar-unidades            # selección, evaluación y ejecución cuadran por separado
```

Recuentos por filtro: `system2::` 13, `acp::` 18,
`ontology::` 11, `decision::` 12, `capsule::` 6, `reflex::`
13, `turn::` 6, `garantias::` 8. `src/system2.rs` y el toque
en `src/acp.rs` quedan limpios a rustfmt (aplicado solo a
esos ficheros); sin warnings nuevos en los ficheros tocados
(los 7 warnings de la compilación son previos: `mcp.rs`,
`pipelinek.rs`, `pressure.rs`, `tabhost.rs`, `jsonwire.rs`).

## Límites declarados

- Ningún agente real ni llamada a un LLM: el único agente es
  el doble ACP etiquetado `system2-acp-double` (sin red ni
  credenciales), como permite la tarea. Un adaptador ACP real
  ocuparía `System2Agent` (enviar el prompt por
  `session/prompt`, traducir la respuesta a `BatchOutcome`)
  sin cambiar el ledger; su base necesitaría su propia fila
  `decision.<id>@v<n>` en el registro cerrado.
- Transporte síncrono en esta tarea: `begin` prepara el
  prompt y reserva presupuesto; `complete` hace la única
  llamada. Cancelar antes de `complete` es cancelar antes
  del envío (libera la reserva, 0 llamadas). La respuesta
  tardía asíncrona se ejercita con `apply_late` pasando el
  sobre fijo por el mismo `evaluate`; un turno ACP real en
  proceso vivo queda para el adaptador anterior.
- `maybe_escalate` no queda cableado a un productor runtime
  (`serve`/`main` no ganan comando nuevo): el consumo se
  declara sobre el informe local de BEG-127 y la cápsula de
  BEG-124, como ya declaraba BEG-127 para su evaluador. El
  ámbito previsto por la tarea (`acp.rs`, `mcp.rs`) se cubre
  en `acp.rs` (prompt y cancelación compartidos); `mcp.rs`
  queda intacto porque la superficie de cápsula ya existe.
- Resolución parcial local: si el proveedor local aplica
  alguna respuesta y se abstiene en otras, la ruta es
  `LocalResolved` y lo abstenido conserva su incertidumbre
  contada en BEG-127 sin disparar escalado.
- Los bytes contados son los resúmenes de cápsula escalados;
  la cabecera del prompt no se cobra aparte. El coste en
  unidades declaradas por el agente se agrega en
  `decision.cost_units` (BEG-127), sin conversión.
- Un caso expulsado del registro puede volver a escalarse si
  reaparece como huella nueva rastreada; el presupuesto
  total de llamadas/bytes sigue acotando el conjunto.
  Fronteras inclusivas heredadas de `evaluate`: responder
  exactamente en el plazo aplica; aplicar exactamente en la
  caducidad aplica.
- Revisar un agente ACP real local sin credenciales extra no
  se intentó: no hay agente configurado en el entorno y el
  doble etiquetado demuestra la política, que era el
  criterio de la tarea.
