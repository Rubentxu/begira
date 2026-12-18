# BEG-112 — Verificación: validez estructural de las observaciones clasificadas

Veredicto global: **cumple AC1, AC2, AC3, AC4 y el DoD**. La base de
una observación clasificada ya no es texto libre: `observed`,
`deduced` y `verified` exigen una referencia tipada
(`BasisRef::source` / `::rule` / `::evidence`) cuyo identificador
resuelve en `BASIS_REGISTRY` (22 filas: 12 de `obi`, 7 de `webmcp`
y 3 del adaptador de ensayo de las pruebas), y la validación vive en
la frontera de exportación (`export_json` / `export_adapter` vía
`entries_json`): lo que no resuelve sale degradado a `absent` con el
motivo, nunca con el nivel declarado. Los veredictos de `obi` y
`webmcp` no cambian: sus pruebas preexistentes pasan sin tocar una
sola aserción y las descripciones del registro son verbatim las
bases que BEG-107 renderizaba como texto libre.

Commits (rama `fix/beg-112-validez`, base `347d65a`, sin push):

- `76b094c feat(beg-112): referencias tipadas y frontera de exportación en ontology` — `src/ontology.rs`, `src/obi.rs`, `src/webmcp.rs`.
- `534957f docs(beg-112): regenerar contratos tras el desplazamiento en webmcp` — `docs/contratos.md` (solo líneas 292/297).
- Este fichero de verificación va en el commit siguiente (`docs(beg-112): …`).

## AC1 — Referencia inexistente: nunca exportada como verificada: CUMPLE

`validate_basis` exige base no vacía, tipo acorde al nivel y
resolución en el registro (`Err("referencia_no_registrada")`). En la
frontera, `frontier_entry` degrada la entrada inválida a nivel
ausente con motivo `invalidado en la frontera de exportación
(BEG-112): referencia_no_registrada; …`, conservando nombre y valor
para localizar el rechazo.

Evidencia: `frontier_rejects_invalid_without_manual_validate`
construye el caso H04 —`verified` con evidencia de texto libre— y
exporta sin llamar a `validate()`: el JSON no contiene
`"level":"verified"`, contiene `"name":"origen","level":"absent"`,
el motivo y `"value":true`. `unregistered_or_mistyped_basis_rejected`
fija además los códigos `referencia_no_registrada`,
`tipo_basis_incorrecto` y `basis_vacia` vía `validate()`.

## AC2 — Validación en la frontera, sin llamada manual: CUMPLE

`entries_json` (al que llaman `export_json` y `export_adapter`)
pasa cada entrada por `frontier_entry` antes de renderizar; ningún
llamante necesita acordarse de `validate()`.

Evidencia: además del test anterior por `export_json`,
`export_adapter_is_the_frontier` usa un adaptador que emite un
`verified` con evidencia inexistente junto a un `observed` válido:
al exportar (sin `validate()` previo) lo inválido sale `absent`
con motivo y lo válido pasa intacto, incluida su descripción del
registro. Tipo incorrecto y base vacía también se degradan en el
mismo test de frontera.

## AC3 — Bases tipadas y registradas, compatibilidad obi/webmcp: CUMPLE

Los constructores ya no aceptan `String` para los tres niveles
clasificados: reciben `BasisRef` (la ausencia declarada conserva
su motivo libre, porque no afirma nivel). La descripción visible
se lee del registro al renderizar (`BasisRef::render`), no del
texto del llamante. `obi` (12 referencias: 4 fuentes, 5 reglas,
3 evidencias) y `webmcp` (7: 5 fuentes, 2 reglas) se migraron en
`ontology_entries_at` y `ontology_entries` sin tocar sus pruebas.

Evidencia:

```text
$ TMPDIR=/dev/shm cargo test --locked -- ontology obi webmcp
test obi::tests::ontology_classifies_fields_without_promoting_inference ... ok
test webmcp::tests::ontology_declared_capability_never_means_works ... ok
test result: ok. 27 passed; 0 failed; … (binario unitario, filtro)
test result: ok. 4 passed; 0 failed; … (tests/obi_traces.rs)
test result: ok. 1 passed; 0 failed; … (tests/webmcp_catalog_integration.rs)
```

`registry_resolves_only_with_matching_kind` comprueba que toda
fila del registro resuelve consigo misma, sin descripciones
vacías ni duplicados (tipo+identificador), y que un identificador
con otro tipo no resuelve.

## AC4 — Inventario con decisión por productor: CUMPLE

`ADAPTER_INVENTORY` (39 filas) lleva ahora una nota con decisión
BEG-112 explícita por productor: `obi` y `webmcp`, `classified`
con referencias tipadas registradas; los otros 37,
`absent_declared` justificado uno a uno (transporte o
infraestructura sin superficie de observación, vocabulario propio
ya tipado, u adopción diferida hasta que una superficie la
necesite). Ningún módulo nuevo se clasifica: el conjunto de
clasificados sigue siendo exactamente `["obi", "webmcp"]`, fijado
por `inventory_declares_coverage_honestly`, que además exige la
decisión BEG-112 en cada fila.

## DoD — Caso real por nivel, inválido rechazado y puerta pura: CUMPLE

Casos reales por nivel (con contadores y estado reales, no
sintéticos):

- **Observed**: `obi` — `accepted_obi_spans` desde el contador
  almacenado (`ontology_classifies_fields_without_promoting_inference`);
  `webmcp` — `active_count` e instantánea validada.
- **Deduced**: `obi` — `last_sample_age_ms`, `availability`,
  `state`, `producer_detected` por las reglas registradas;
  `webmcp` — `tool_identity_rule` (`fnv1a-64`) y generación.
- **Verified**: `obi` — `origin_verified` con `accepted>0` y
  `producer_source` observado por entrega en ámbito; ensayo —
  `lecturas_comprobadas`.
- **Inválido en la frontera**: evidencia de texto libre y
  evidencia inexistente degradadas a `absent` con motivo
  (tests de AC1/AC2), sin llamada manual a `validate()`.

Puerta pura en verde tras regenerar contratos (el comentario en
`webmcp.rs` desplazó `ontology_json` de la línea 289 a la 292):

```text
$ TMPDIR=/dev/shm node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro
  puro: estado=ok planificadas=53 ejecutadas=53 aprobadas=53 fallidas=0 bloqueadas=0
    contratos(docs/contratos.md): verificado=true
```

Binario: `TMPDIR=/dev/shm cargo build --locked` termina OK (2
warnings preexistentes en `src/guide.rs` y `src/pressure.rs`,
ajenos a este cambio). `/tmp` estaba al 100%: todo lo temporal de
esta corrida usó `/dev/shm`; no se borró nada ajeno.

## Límites declarados

- Presupuesto acotado (el de la tarea): se ejecutó la batería
  relevante filtrada (`ontology|obi|webmcp`, unitarios e
  integración de `obi_traces` y `webmcp_catalog`), el binario y la
  puerta pura. **No** se ejecutó la suite completa de Rust ni la
  puerta de integración entera; quedan para la verificación de
  integración del supervisor si la quiere.
- La frontera es `export_json` / `export_adapter` (vía
  `entries_json`). `ClassifiedEntry::to_json()` renderiza la
  entrada tal cual y no valida por sí solo (está documentado en
  el método): un consumidor que renderice entradas a mano sin
  pasar por la exportación no obtiene la degradación.
- El registro es central (`BASIS_REGISTRY` en `src/ontology.rs`):
  un adaptador nuevo registra allí sus bases (tipo,
  identificador, descripción). Es el punto único de resolución
  deliberado; no hay registro por productor ni carga dinámica.
- La ausencia declarada (`absent`) conserva motivo en texto
  libre: no afirma nivel alguno y AC3 solo exige tipar
  `verified`/`deduced` (aquí `observed` también quedó tipado por
  consistencia). `inventory_json` mantiene su campo
  `"task":"BEG-107"`; solo cambian las notas de decisión.
- Sin push; el repo `begira-home` y su backlog no se tocaron.
