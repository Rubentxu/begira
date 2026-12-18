# BEG-150 — Verificación: novedades que modifican una hipótesis

- Base: `501d31b` · Rama: `feat/beg-150-novedades`
  (worktree `beg-150`; sin push; `begira-home` y otros
  worktrees intactos; `src/decision.rs`,
  `src/decision_compare.rs`, `src/mcp.rs` y `src/system2.rs`
  sin tocar).
- Commit de código: `1ffc6eb feat(beg-150): novedades por
  revisión solo si modifican una hipótesis`, y este commit
  de documentación.
- Entorno: `rustc 1.99.0 (b940084d7 2026-09-28)`,
  Linux 7.3.6-ogc4.1.fc45.x86_64, 2026-12-18.
  Target fresco `CARGO_TARGET_DIR=$PWD/target-beg150` con
  `TMPDIR=/dev/shm/beg150`, retirado al terminar.

## Qué se construyó (`src/capsule.rs`, aditivo)

- **`Capsule::delta_since(&previous)`**: novedades de esta
  cápsula respecto a la última revisión entregada, con
  `from_revision`/`to_revision`, sesión y sujeto. Solo se
  entregan los cambios materiales que modifican una
  hipótesis activa; cada entrada lleva `change`
  (`added`/`changed`/`removed`, vocabulario del delta MCP
  existente), referencia, tipo, nivel/base (y los
  anteriores en `changed`), `revision` (la de la cápsula
  que presenta la novedad), `subject_revision` afirmante
  y `origin` (fuente, productor o `basis_id`). Sin
  contenido: el detalle no viaja en el delta.
- **Base comprobable de «hipótesis», sin heurística
  añadida** (declarada en la cabecera del módulo): un item
  es hipótesis si su nivel es `ObservationLevel::Deduced`
  (BEG-107/BEG-112, sobre tipos de
  `situation`/`ontology`) en alguno de los dos lados, o es
  un error con atribución declarada `deduced`. El cambio
  es material si el item aparece/desaparece o cambia
  nivel, base, tipo o atribución. Lo material sin
  hipótesis y las reafirmaciones sin cambio material
  (solo revisión del sujeto, fuente o detalle) no se
  entregan y quedan contados en
  `suppressed_without_hypothesis` /
  `reaffirmed_without_material_change`; la revisión
  entregada avanza igualmente. Otra sesión, otro sujeto o
  una base futura son `CapsuleDeltaError` declarado,
  nunca una mezcla.
- **`CapsuleDelta::expand(capsule, reference,
  authorization)`**: amplía una referencia entregada a su
  contenido (resumen + detalle) solo con la
  `SessionExpansionAuthorization` de BEG-141 para esta
  sesión, en la cápsula de la revisión del delta y con la
  etiqueta nivel/base entregada. Todo lo demás falla
  cerrado a solo referencia con motivo cerrado
  (`sin_autorizacion`, `sesion_no_coincide`,
  `referencia_no_entregada`, `revision_no_coincide`,
  `sujeto_no_coincide`, `referencia_retirada`,
  `referencia_no_encontrada`, `nivel_base_no_coincide`),
  mismo patrón que `project_semantics`, cuya semántica no
  cambia. Sobre `begira-capsule` v1 con
  `projection:"delta"` (como snapshot/delta de situación);
  `build`/`page`/`item`/`project_semantics`/`to_json`
  intactos para los consumidores actuales —incluido el
  delta JSON de MCP, sin tocar— y `system2::` sigue
  usando `item()` como hasta ahora.

## Medición de reducción (prueba permanente)

`delta_solo_entrega_novedades_que_modifican_una_hipotesis`
(40 entidades observadas nuevas + relación
deducida→verificada + entidad deducida nueva; duplicado y
tardío rechazados sin mover la revisión) midió:

```
MEDICION delta_beg150 bruto_bytes=16089 delta_bytes=1048 capsula_completa_bytes=30002 entradas=2 suprimidas_sin_hipotesis=40 reafirmadas=0 elementos=49
```

El delta entrega 1 048 B frente a 16 089 B de contexto
bruto (`raw_context_bytes`, salud completa del mismo
fixture): 15,3× menos (el 6,5 %). Frente a la cápsula
completa con detalle (30 002 B), 28,6× menos.

## Verificación ejecutada (comandos exactos)

1. `TMPDIR=/dev/shm/beg150 CARGO_TARGET_DIR=$PWD/target-beg150 cargo test --locked --no-default-features --bin begira -- capsule:: situation:: garantias::`
   → **34 passed, 0 failed, 0 ignored** (699 filtered out).
   Por módulo: `capsule::` 19 (14 previas intactas + 5
   nuevas), `situation::` 7, `garantias::` 8. Antes del
   cambio, el mismo comando sobre la base dio 29 passed
   (14 + 7 + 8): ningún filtro a cero con el target
   fresco. Sin warnings nuevos en `src/capsule.rs`
   (búsqueda en el log de la corrida; los warnings del
   crate son previos en otros ficheros).
2. Medición con salida: mismo comando con
   `-- capsule:: --nocapture` → 19 passed y la línea
   `MEDICION delta_beg150 …` de arriba (la medición
   preexistente de BEG-124 no cambió:
   `bruto_bytes=99538 … elementos=307`).
3. `node lab/042-puertas/run-puertas.mjs --nivel puro`
   → **estado ok: planificadas=53 ejecutadas=53
   aprobadas=53 fallidas=0 bloqueadas=0** (duración
   467 ms). El registro de corrida generado
   (`ultima-corrida.json`/`corridas.jsonl`) se restauró,
   no se commitea.

**NOT_RUN (no es PASS):** la suite completa del binario
(solo corren 34 de 733 por los filtros mandados), los
tests de `decision::`/`system2::`/`mcp::` y las de
integración (módulos no tocados; el binario compila
entero en cada corrida y la proyección de BEG-141
conserva sus pruebas previas dentro de los 19/19 de
`capsule::`), y el nivel `integracion` de las puertas.

## Límites declarados

- La base `previous` la conserva el llamante: el módulo
  no retiene estado nuevo ni inventa una baseline (sin
  `previous` no hay delta; la primera entrega sigue
  siendo la cápsula completa/`page` de BEG-124).
- Por la definición declarada, las llegadas `observed`/
  `verified` nuevas (incluida evidencia verificada),
  factores y cobertura, y los cambios de detalle sin
  tocar nivel/base/atribución no se entregan: quedan en
  los contadores de supresión. Quien avance la base
  renuncia a ese detalle, declarado y no silencioso.
- Una relación/entidad deducida reafirmada con la misma
  nivel/base (mayor revisión del sujeto u otra fuente)
  tampoco se entrega: lo afirmado no cambió, solo su
  revisión afirmante (contado como reafirmación).
- En `removed`, `previous_level`/`previous_basis` no
  existen (solo en `changed`); nivel/base llevados son
  los últimos entregados, y su `revision` es la primera
  revisión entregada donde ya no están. Una referencia
  retirada no se amplía vía delta: su contenido ya no
  está en la cápsula actual.
- `Capsule::item()` conserva el acceso en proceso tal
  cual (compatibilidad con consumidores actuales como
  `system2::`): quien ya tiene la cápsula ya tiene su
  contenido. La autorización gobierna la ampliación de
  entrega de BEG-150/BEG-141 y el ámbito fijado de MCP,
  no el acceso en memoria preexistente.
- `serve`/MCP no cambian: `begira_get_capsule_delta`
  conserva su delta JSON por referencia. El delta tipado
  vive en el módulo sobre el mismo esquema y vocabulario;
  cablearlo a un transporte es trabajo del consumidor
  que lo pida, no un segundo sistema de entrega.
- Las referencias se suponen únicas por cápsula (lo que
  `build` produce desde mapas y listas por identidad;
  el índice colapsa un duplicado a la última aparición,
  como el delta MCP existente).
- Sin cota nueva para `expand`: el contenido proviene de
  la cápsula ya acotada por sus productores (situación
  ≤1024+1024, factores/errores cerrados, ≤4096 items);
  la proyección semántica conserva su cota de BEG-141.
