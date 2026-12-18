# BEG-121 — Verificación: situación incremental con procedencia

Base `3a2d764`, rama `fix/beg-121-situacion`, commit `6ca0bd1`.
Sin push y sin tocar `begira-home`.

Qué se construyó (`src/situation.rs`, módulo nuevo sobre
`src/ontology.rs` —no una segunda ontología—):

- **Entidades y relaciones tipadas** (`EntityKind`/`EntityId`/
  `RelationKind` validados, ≤64 bytes): cada vista vigente lleva
  nivel (`observed`/`deduced`/`verified`) y `BasisRef` registrada
  (`situation.feed`, `situation.monotonic_revision`,
  `situation.coverage_required`, `situation.source_present`
  añadidas a `BASIS_REGISTRY` en `ontology.rs`). La validación de
  nivel+base reusa `Classified::validate` de ontology (frontera
  BEG-112); un evento inválido se rechaza declarado en la ingesta
  y nunca entra. La validación de artefactos de BEG-108 sigue en
  `findings.rs` (veredicto separado, artefacto intacto): no se
  duplica ni se sustituye. Sin base de grafos externa ni disco.
- **Revisión monótona por identidad (BEG-120)**: el sujeto es la
  clave de ejes discriminantes (aplicación/ventana/PID/
  generación) extraída de `ObservedIdentity`; `uid`/`cwd`/`exe`
  no parten la identidad. Sin aplicación, ventana o generación
  conocidas en ese orden (el mismo de `ObservedIdentity::relation`)
  el evento se rechaza `identidad_no_verificable:<campo>`. Por
  fuente, `seq` debe crecer en lo aplicado. Por identidad, solo
  una revisión mayor reemplaza: igual+igual contenido =
  duplicado, igual+otro contenido = conflicto, menor = tardía.
- **Vigencia por revisión del almacén**: contador monótono propio
  que solo avanza con cambios aceptados; cada vista guarda
  `valid_from_revision` y cada retirada su
  `valid_until_revision` en el delta. El snapshot es «a fecha de»
  su `revision`.
- **Cobertura declarada**: las fuentes se declaran antes de
  alimentar (`feeding` con `last_seq`, `null` si aún no aplicó
  evento). Fuente no declarada o ausente no alimenta. Al
  declararse la pérdida se retiran en el mismo lote lo afirmado
  solo por esa fuente y las relaciones que tocaban entidades
  retiradas; el regreso de la fuente no resucita nada sin un
  evento nuevo de revisión mayor.
- **Snapshot/delta**: `snapshot()` determinista (ordenado por
  clave) y `delta(desde)` con los cambios retenidos en la
  ventana acotada; `apply_delta` pura reproduce el snapshot
  posterior exacto (entidades, relaciones, cobertura y
  contadores). Fuera de la ventana se declara
  `historia_incompleta` con el horizonte; una revisión futura,
  `revision_futura`. Nunca un delta parcial en silencio.
- endpoints de relación obligatoriamente vigentes al ingerir
  (`endpoint_no_vigente`); sobre propio
  `begira-situation`/`1` sin literal de tarea en el payload.
- Registrado en `src/main.rs`, fila `situation` en
  `ADAPTER_INVENTORY` (40 módulos, `absent_declared` justificado),
  fila en `RETENCIONES.md` y entrada `src/situation.rs` en
  `lab/042-puertas/mapa-impacto.json` (sin ella,
  `--comprobar-unidades` declaraba el hueco).

## Veredicto por criterio

| Criterio | Resultado | Evidencia |
|---|---|---|
| AC1 (duplicados, tardíos y pérdida de cobertura no producen relaciones falsas) | Cumple | `duplicados_tardios_y_conflicto_no_mueven_la_proyeccion`: reentrega por `seq`, duplicado por revisión+contenido, tardío y conflicto dejan snapshot y revisión del almacén intactos, contados; `identidad_incompleta_o_reiniciada_no_se_mezcla`: sin ventana/generación rechazado nombrando el campo y un reinicio (otra generación) estrena su secuencia; `relacion_exige_extremos_vigentes_y_base_registrada`: destino no vigente y bases libre/cruzada rechazadas, 0 relaciones falsas; `perdida_de_cobertura_retira_solo_lo_de_la_fuente_y_sus_relaciones`: al perderse `feed` quedan solo la entidad de la otra fuente y ninguna relación, el evento de la fuente ausente se rechaza y su regreso no resucita nada |
| AC2 (memoria acotada) | Cumple | `memoria_acotada_y_ventana_de_delta_declarada`: 1024 entidades (`MAX_ENTITIES`) aplicadas y la 1025 rechazada `capacidad_entidades` contada; cotas declaradas también en fuentes (64), relaciones (1024) y ventana de cambios (1024) con `dropped_changes` e horizonte `historia_incompleta` verificados; fila en `RETENCIONES.md` |
| AC3 (snapshot y delta equivalentes) | Cumple | `snapshot_y_delta_son_equivalentes`: snapshot en dos cortes + delta aplicado con `apply_delta` == snapshot final exacto (incluidos contadores y `last_seq` de cobertura, causa de un primer fallo real corregido emitiendo el cambio de cobertura junto a cada evento); delta vacío en cabeza reproduce el snapshot y `desde > actual` se declara `revision_futura` |
| DoD1 (evidencia atribuida a revisión y entorno; NOT_RUN ≠ PASS) | Cumple en el presupuesto fijado | Comandos y recuentos abajo, sobre `6ca0bd1` (y base `3a2d764` para ontology: 11/11 antes del cambio). No corrido (declarado, no PASS): perfil completo con wasmtime, suite de integración completa y `extension/` |
| DoD2 (pruebas proporcionales y regresiones; coste y límites) | Cumple | 7/7 `situation::` nuevos + 11/11 `ontology::` (registro e inventario tocados) + 30/30 `correlation::` + 25/25 `process::` + 8/8 `garantias::` + 11/11 `findings::` (92 en la corrida conjunta de vecinos) + 2/2 `domain_correlation` + puerta pura 53/53 + `--comprobar-unidades` en verde. Límites abajo |
| DoD3 (contrato público documentado; destino autorizado; sin push implícito) | Cumple | Contrato nuevo documentado en la cabecera de `situation.rs`, en `ontology.rs` (registro e inventario), `RETENCIONES.md` y el mapa de impacto. `docs/contratos.md` no requiere regeneración: `--check` en verde sin tocar `tabhost.rs`/`jsonwire.rs`/`wit/` (el sobre nuevo no altera las secciones 1–4). Destino: rama local `fix/beg-121-situacion`, sin push |

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm/b121tmp` y
`CARGO_TARGET_DIR=$PWD/target-b121` (target fresco propio,
retirado antes del commit; con él, ningún filtro dio 0 tests).
Perfil ligero `--no-default-features` en las corridas Rust.

```
cargo test --locked --no-default-features --bin begira -- situation::   # 7 passed; 0 failed
cargo test --locked --no-default-features --bin begira -- ontology::    # 11 passed; 0 failed
cargo test --locked --no-default-features --bin begira -- correlation:: process:: garantias:: findings:: situation:: ontology::  # 92 passed; 0 failed (corrida conjunta)
cargo test --locked --no-default-features --test domain_correlation     # 2 passed; 0 failed
node lab/042-puertas/generar-contratos.mjs --check                      # contratos.md al día (sin regenerar, exit 0)
node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro        # puro: estado=ok 53/53, 0 fallidas, 0 bloqueadas
node lab/042-puertas/run-puertas.mjs --comprobar-unidades               # selección, evaluación y ejecución cuadran por separado
```

Recuentos por filtro (misma corrida, target fresco): `situation::`
7, `ontology::` 11, `correlation::` 30, `process::` 25,
`garantias::` 8, `findings::` 11. `src/situation.rs` queda limpio a
rustfmt (aplicado solo a ese fichero); sin warnings nuevos en los
ficheros tocados (los 4 warnings de la compilación son previos:
`pipelinek.rs`, `tabhost.rs`).

## Límites declarados

- La situación es superficie de módulo ejercitada por tests
  unitarios: ningún consumidor de producto (`serve`, MCP, CLI)
  la alimenta aún; cablearla a un adaptador real queda para la
  capa de sentido que la consuma. Por eso el inventario la
  declara `absent_declared` como adaptador.
- La huella de contenido para duplicado/conflicto por revisión
  cubre extremos, clases e identidad, no nivel/base: afirmar la
  misma revisión y contenido con otra base registrada es
  duplicado declarado, no conflicto.
- La ventana de delta es de 1024 cambios: un consumidor que
  retrase más debe resincronizar desde snapshot; el rechazo
  `historia_incompleta` lo declara con el horizonte.
- Una relación re-afirmada tras perder un extremo exige que el
  extremo vuelva a estar vigente primero (nunca se recrea sola).
- Presupuesto acotado cumplido: binario ligero + módulo y
  vecinos tocados + integración `domain_correlation` + puerta
  pura completa + comprobar-unidades. No se corrió el perfil
  completo (wasmtime) ni la suite de integración completa; el
  cambio no toca esa superficie y la batería de garantías pasó
  en ligero.
