# BEG-109 — Verificación

Inventario sistemático de retenciones sin límite en `src/` y
`extension/`, con las cotas que faltaban. Entregables:
`RETENCIONES.md` (inventario versionado) y esta verificación.
Base: `abb86ae`. Rama: `fix/beg-109-retenciones`. Sin push.

## Veredicto por criterio

- **AC1 — Inventario versionado: CUMPLIDO.** `RETENCIONES.md`
  enumera cada retención persistente (y las transitorias por
  petición) con su cota, su contador de descartes o su justificación
  (intrínseca, salida, explícita o por invariante del consumidor).
  Recorrido: 39 módulos `src/*.rs` (157 structs con colecciones
  extraídos por script y revisados uno a uno) y 6 JS de
  `extension/`. BEG-031 (cola de presión) y BEG-102 (memoria WASM)
  constan inventariados sin repetir su trabajo.
- **AC2 — Prueba por retención acotada nueva: CUMPLIDO.** Cada cota
  nueva fuerza el crecimiento más allá del límite y verifica el
  descarte declarado sin perder el invariante (detalle en
  `RETENCIONES.md` §Cambios):
  - `screen::tests::csi_enorme_se_descarta_entera_y_se_cuenta`
  - `webmcp::tests::generaciones_acotadas_con_descarte_contado`
  - `webmcp::tests::invalidadas_acotadas_con_descarte_contado`
  - `pressure::tests::fotos_de_descarte_acotadas_y_acreditar_la_olvidada_falla_cerrado`
  - `remote::tests::invitaciones_activas_acotadas_y_rechazo_declarado`
- **AC3 — Contadores existentes con el mismo significado: CUMPLIDO.**
  Ningún `dropped_*` previo cambia de nombre ni de semántica
  (incluido el reenvío de `evidence.dropped_facts` en
  `findings`/`proposal`); quedan inventariados en `RETENCIONES.md`
  §Contadores preexistentes. Los tres únicos contadores nuevos son
  `dropped_csi_sequences`, `dropped_generations` y
  `dropped_invalidated`.
- **DoD — Recorrido completo y suite en verde: CUMPLIDO en el
  presupuesto fijado** (puerta pura + pruebas de los módulos
  tocados, perfil ligero `--no-default-features --locked`): ver
  comandos. La suite completa de distribución no se ejecutó
  (fuera del presupuesto; ningún módulo WASM fue tocado).

## Hallazgos acotados en esta tarea (4 cotas)

1. `screen.rs`: `csi_raw`/`csi_inter` crecían sin límite ante una
   CSI sin byte final. Ahora `MAX_CSI_BYTES=64`: la secuencia se
   descarta entera (estado `CsiDiscard`) y se cuenta en
   `dropped_csi_sequences`, expuesto en `Snapshot` y en su JSON.
2. `webmcp.rs`: `generations` retenía un nombre por herramienta
   distinta jamás vista. Ahora `MAX_GENERATIONS=256` con expulsión
   FIFO y `dropped_generations`; `invalidated` (ya acotada a 128)
   gana `dropped_invalidated`.
3. `pressure.rs`: `dropped_at_seq` crecía una foto por entrega si
   el consumidor dejaba de confirmar. Ahora
   `MAX_DROPPED_SEQ_SNAPSHOTS=4096`; olvidar una foto hace fallar
   cerrado la acreditación hasta esa secuencia (semántica previa).
4. `remote.rs`: la poda solo descartaba muertas, así que las
   invitaciones activas no tenían techo. Ahora `MAX_INVITES=256`
   activas: sin hueco se rechaza declarado
   (`too_many_active_invites`, HTTP 409 en `serve`), sin expulsar
   ninguna activa.

Sin cambios cosméticos fuera de esto: el resto quedó solo
inventariado (intrínseco, transitorio, salida o explícito).

## Comandos y resultados

```
TMPDIR=$PWD/.tmp-beg109 cargo test --no-default-features --locked -- \
  csi_enorme generaciones_acotadas invalidadas_acotadas \
  fotos_de_descarte invitaciones_activas
# 5 passed; 0 failed (binario begira)

TMPDIR=$PWD/.tmp-beg109 cargo test --no-default-features --locked \
  --bin begira -- screen:: webmcp:: pressure:: remote:: serve::
# 64 passed; 0 failed; 0 ignored (24.45 s)

TMPDIR=$PWD/.tmp-beg109 cargo test --no-default-features --locked \
  --test tab_host_integration --test webmcp_catalog_integration
# 2 passed + 1 passed; 0 failed

TMPDIR=$PWD/.tmp-beg109 node lab/042-puertas/run-puertas.mjs --nivel puro
# puro: estado=ok planificadas=53 ejecutadas=53 aprobadas=53 fallidas=0 bloqueadas=0

TMPDIR=$PWD/.tmp-beg109 cargo check --no-default-features --locked
# 2 warnings dead_code preexistentes (guide::prime, pressure::Fence),
# ninguno en archivos tocados
```

Notas de entorno: `/tmp` al 100%, por eso `TMPDIR` dentro del
worktree (directorio retirado tras las corridas, sin tocar nada
ajeno de `/tmp`). `cargo fmt --check` no es puerta del repo: marca
diffs preexistentes en módulos no tocados (p. ej. `atspi.rs`), así
que no se aplicó reformateo global. La puerta pura reescribe
`lab/042-puertas/corridas.jsonl`/`ultima-corrida.json` en cada
corrida; sus cambios de esta sesión se restauraron para no mezclar
artefactos de corrida en el diff.

## Commits

- `f908677` fix(beg-109): acotar la CSI de pantalla a 64 bytes con descarte contado
- `8a3e692` fix(beg-109): acotar generaciones e invalidadas del catálogo WebMCP
- `f1b63a5` fix(beg-109): acotar fotos de resync y rechazar invitaciones al llenar el almacén
- este commit: docs(beg-109) con `RETENCIONES.md` y esta verificación

Residuo declarado (sin cota, con justificación en el inventario):
`uat.receipts` (la deduplicación de acuses exige retenerlos durante
el recorrido) y `pressure.in_flight` (el único consumidor confirma
cada retirada en `serve`).
