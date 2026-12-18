# BEG-137 — Verificación: destilar razonamiento en reglas candidatas revisables

- Base: `891198a` · Rama: `fix/beg-137-destilar` (worktree
  `beg-137`, sin push, sin tocar `begira-home`)
- Commits: `feat(beg-137): reglas destiladas candidatas con
  procedencia, aprobación y rollback` y este commit de
  documentación.
- Referencia previa: `verificar_beg105.sh` (BEG-105/BEG-114
  + BEG-136) en verde sobre la base por construcción.

## Qué se construyó

- **Núcleo puro Rust** (`src/distill.rs`, nuevo;
  `mod distill` en `src/main.rs`): destila una **variante
  propuesta** de una familia Reflex registrada (mismo `id`
  de base que la plantilla, p. ej. `reflex.operation_timeout`)
  en un borrador (`DistilledDraft`) que **nace siempre en
  estado `borrador`** —ningún constructor lo crea activo—.
  Dos fuentes de evidencia declaradas, reutilizando los
  cauces existentes sin crear otros:
  - `distill_from_regression`: una regresión mínima ya
    reducida por BEG-136 (`findings::Minimized` con el
    `replay`/`Engine` de producción de BEG-126 como
    predicado), envuelta por `RegressionProvenance`
    (huella de los pasos conservados, intentos,
    mínimo-1, evidencia del candidato).
  - `distill_from_system2`: los candidatos aplicados de
    una respuesta escalada (BEG-129) vía
    `System2Provenance` (preguntas, reglas preguntadas,
    bases `rule:<id>`, proveedor, revisiones y caducidad
    de los candidatos). Sin candidatos o caducados, la
    procedencia es incompleta y no hay destilación.
- **Validación y contraste obligatorios antes de acuñar**:
  la variante pasa la misma `reflex::validate_rules` de
  BEG-126 (ventana/cooldown/cota declarados y en rango,
  base registrada, tipos de filtro; el código de rechazo
  se conserva, p. ej. `sin_ventana`); los casos positivos
  han de emitir con ella en `replay` y los contraejemplos
  no han de emitir nada de su clase, con el recuento
  registrado en el borrador (`positivo_no_emite` /
  `contraejemplo_emite` cierran la destilación).
  Recién entonces existe borrador, inactivo.
- **Procedencia, revisión y caducidad**: el JSON del
  borrador (`begira-distilled-rule/1`) declara siempre
  `nivel:"deduced"`, `verificado:false`, `permiso:false`,
  `activa:false` salvo en estado activa, la procedencia
  completa, los contrastes de replay y las fechas
  obligatorias `destilada_en_ms` < `revisar_en_ms` ≤
  `caduca_en_ms`: sin caducidad declarada no hay borrador
  (`sin_caducidad` / `fechas_desordenadas`).
- **Aprobación y activación por el cauce de revisión
  existente** (`proposal.rs`, BEG-079): `approve` exige
  permiso explícito y el digest de la selección aprobada
  (huella del contenido aprobable —regla, versión,
  procedencia, contrastes, fechas—, estable ante la
  propia aprobación). `Rulebook::activate` solo acepta
  borradores **aprobados** con digest coincidente, ni
  caducados ni con la revisión vencida, en la versión
  siguiente exacta de la familia; cualquier fallo deja
  el libro de reglas intacto. Sin aprobación, la
  candidata es inactiva por construcción (caso negativo
  probado).
- **Rollback de versión**: el libro archiva los
  parámetros sustituidos en cada activación
  (`ActivationRecord` con `previous_rule`); `rollback`
  restaura la versión anterior y baja la versión, con
  traza `is_rollback` que no se revierte a sí misma
  (segundo rollback sin activación intermedia:
  `sin_rollback`).
- **Búsqueda de casos sin base vectorial** (AC#4):
  `CaseIndex` por huella exacta del guion (FNV-1a sobre
  la renderización canónica de pasos) y por clase de
  evento; `DistilledStore::find_by_provenance_fingerprint`
  busca borradores por la huella de su procedencia. Solo
  coinciden coincidencias exactas declaradas; no hay
  embeddings ni similitud inventada.
- **Persistencia**: `DistilledStore` sigue el almacén de
  `proposal.rs` (fichero `distilled-<huella>.json` por
  borrador, renombre desde temporal, `0600`); al cargar
  se contrasta el digest (un fichero manipulado se lee
  corrupto y cuenta en el listado, sin romperlo).
- **Contrato**: cabecera de `src/distill.rs`.
  `docs/contratos.md` no requirió regeneración (`--check`
  en verde: no se tocaron `tabhost.rs`/`jsonwire.rs`/`wit/`).
  `lab/042-puertas/mapa-impacto.json` añade la entrada de
  `src/distill.rs` (la puerta de unidades exige el mapa
  completo contra el inventario vigente).

## Ejemplo destilado medido (regresión mínima BEG-136)

Cadena ejecutada en `destila_desde_regresion_minima_y_nace_inactiva`
+ `activacion_aprobada_y_rollback_de_version`: guion de 6
pasos (declaración, inicio `op1`, ruido `op9`/`op2`
completado, avance a 2000) minimizado con el predicado de
producción de BEG-126 → regresión mínima de **3 pasos**
(declaración + disparador + avance), `one_minimal=true`,
10 intentos (1 + 3 aceptadas + 6 descartes), huella
`2dfa2163bf2486f5`, correlación `…|operation=s:op1`,
evidencia `[seq 1 operation.started @0]`. La variante
destilada (familia `reflex.operation_timeout`, **ventana
2000 → 5000 ms**, versión propuesta 2, borrador
`distilled-3f83c33b99031c7f`):

| Contraste en replay con la variante | Resultado |
|---|---|
| Positivo `positivo-timeout-5s` (inicio + avance 5000) | emite 1 a los 5000 ms (`deduced`) |
| Contraejemplo `contra-completa-4500` (completa a 4500) | emite 0 |
| Discriminante (avance a 4500 antes de completar): plantilla | emite 1 a los 2000 ms (falso positivo) |
| Discriminante con la variante activa | emite 0 |

Ciclo completo probado: borrador inactivo → aprobación
(`operador`/`agente-autorizado`, permiso + digest) →
activación (versión 2, ventana 5000, traza con la regla
anterior) → rollback (ventana 2000, versión 1) → segundo
rollback rechazado. Fechas del ejemplo (ms monotónicos
declarados): destilada 10000, revisar antes de 20000,
caduca 30000.

## Veredicto por AC

### AC1 — Regla candidata no se activa sola ✅

`sin_aprobacion_no_hay_activacion`: activar sin aprobar
devuelve `no_aprobada` y el libro queda en la plantilla
(versión 1, ventana 2000, historial vacío); aprobar sin
permiso devuelve `permiso_explicito_requerido` y con
digest ajeno `digest_no_coincide`, siempre en estado
`borrador`. El borrador nace inactivo por construcción
(`destila_desde_regresion_minima_y_nace_inactiva`: libro
intacto tras destilar, JSON `activa:false`).

### AC2 — Contraejemplos y regresiones comprobados ✅

Positivos y contraejemplos se acercan a la variante en el
`replay` de producción **antes** de acuñar el borrador y
sus recuentos viajan en él. `destilacion_rechaza_contraejemplo_positivo_y_fechas`:
contraejemplo que emite → `contraejemplo_emite`; positivo
silente → `positivo_no_emite`; sin caducidad →
`sin_caducidad`; revisión tras caducidad →
`fechas_desordenadas`; variante sin ventana →
`sin_ventana` (código de BEG-126); sin positivos →
`sin_positivos`. La regresión de origen es la mínima de
BEG-136 (minimizada en el propio test, no un guion a mano).

### AC3 — Rollback de versión ✅

`activacion_aprobada_y_rollback_de_version`: la activación
archiva la regla anterior (ventana 2000) y el rollback la
restaura con la versión a 1 y traza `is_rollback`; sin
activación intermedia el segundo rollback es
`sin_rollback`. Caducidad, revisión vencida y digest
cambiado tras aprobar cierran también la activación
(`activacion_caducada_revision_vencida_y_digest_cambiado`).

### AC4 — Búsqueda de casos sin base vectorial obligatoria ✅

`indice_de_casos_exacto_sin_vectorial`: el índice encuentra
por huella exacta y por clase de evento
(`operation.started` → positivo y contraejemplo en orden
de inserción), devuelve vacío ante lo no coincidente y
rechaza reusar un identificador con otro guion. La
persistencia añade la búsqueda exacta por huella de
procedencia entre borradores guardados.

### AC del paquete — procedencia completa y nunca hecho ✅

De qué regresión (fuente, huella, pasos, intentos,
mínimo-1, correlación, evidencia) o de qué respuesta
System 2 (preguntas, bases, proveedor, revisiones,
caducidad de candidatos), con qué evidencia de replay y
cuándo revisar/caducar: `destila_desde_system2_con_procedencia_completa`
prueba la fuente BEG-129 (y el rechazo sin candidatos o
con candidato caducado). El JSON/Markdown del borrador
declara `deduced`/`verificado:false`/`permiso:false`
siempre: la destilada es un candidato deducido, nunca un
hecho ni una autoactivación.

## DoD

- **DoD1 (evidencia atribuida; NOT_RUN ≠ PASS)** ✅ en el
  presupuesto fijado: corrida conjunta sobre el código
  final, puerta pura 53/53 y `verificar_beg105.sh` pasos
  1-11 en verde. No corrido (declarado, no PASS): suite de
  integración Node completa (`run-puertas --nivel todo`)
  y perfil completo con wasmtime.
- **DoD2 (pruebas proporcionales; coste y límites)** ✅:
  recuentos abajo; costes de los contrastes acotados por
  `MAX_CASES_PER_DISTILL`/`MAX_INDEXED_CASES` y límites
  declarados.
- **DoD3 (contrato documentado; destino; sin push)** ✅:
  contrato en la cabecera de `src/distill.rs`;
  `docs/contratos.md` sin regenerar (`--check` en verde).
  Destino: rama local `fix/beg-137-destilar`, sin push.

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm/beg137tmp` (`/tmp` según encargo)
y `CARGO_TARGET_DIR=$PWD/target-b137` (target fresco propio,
retirado tras las corridas). Perfil ligero
`--no-default-features` en las corridas Rust.

```
TMPDIR=/dev/shm/beg137tmp CARGO_TARGET_DIR=$PWD/target-b137 cargo test --locked --no-default-features --bin begira -- distill::  # 9 passed
TMPDIR=/dev/shm/beg137tmp CARGO_TARGET_DIR=$PWD/target-b137 cargo test --locked --no-default-features --bin begira -- distill:: reflex:: findings:: proposal:: system2:: garantias::  # 78 passed
node lab/042-puertas/run-puertas.mjs --nivel puro        # puro 53/53, estado ok
node lab/042-puertas/run-puertas.mjs --comprobar-unidades  # ok (exit 0; mapa de impacto actualizado con src/distill.rs)
node lab/042-puertas/generar-contratos.mjs --check         # al día (sin regenerar, exit 0)
TMPDIR=/dev/shm/beg137tmp bash lab/105-sesion-fixture/verificar_beg105.sh  # salida 0: pasos 1-11 (puerta pura verde, mutación BEG-114, regresiones BEG-136)
```

Recuentos: `distill::` 9 (nuevos:
`destila_desde_regresion_minima_y_nace_inactiva`,
`sin_aprobacion_no_hay_activacion`,
`activacion_aprobada_y_rollback_de_version`,
`activacion_caducada_revision_vencida_y_digest_cambiado`,
`destilacion_rechaza_contraejemplo_positivo_y_fechas`,
`destila_desde_system2_con_procedencia_completa`,
`indice_de_casos_exacto_sin_vectorial`,
`persistencia_digest_y_busqueda_por_procedencia`,
`module_surface_has_no_network_or_external_processes`);
conjunta `distill:: reflex:: findings:: proposal:: system2:: garantias::`
78 en verde. `rustfmt` aplicado solo a `src/distill.rs`
(fichero nuevo). Formato y superficie: sin red ni procesos
externos, probado por el test de superficie del módulo.

## Límites declarados

- La variante la propone quien destila (razonamiento
  externalizado de System 2 o del agente): el módulo los
  **valida y contrasta**, no infiere parámetros nuevos.
  Sin positivos/contraejemplos en replay no hay borrador.
- La familia de la variante ha de ser una base `Rule`
  registrada (BEG-112/BEG-126): una familia nueva exige su
  fila en `ontology::BASIS_REGISTRY` por el cauce de
  siempre, no una base inventada al destilar. La versión
  es por familia en el libro (1 = plantilla incorporada).
- El aprobador es una etiqueta declarada, no autenticada:
  la autorización real vive en el flujo de quien aprueba
  (firma el digest allí), igual que en BEG-079.
- Los instantes son ms monotónicos del continuo del repo,
  no fechas civiles; `build_draft` no lee relojes.
- La búsqueda de casos es exacta (huella/clase): no
  devuelve parecidos; un caso nuevo con otros pasos es
  otro caso.
- El estado del objeto borrador tras rollback/supersión lo
  gobierna quien lo posee (`mark_superseded`); el libro
  conserva la traza, no los objetos ajenos.
- Sin red ni procesos externos; persistencia local por
  identidad como BEG-025/BEG-079.
