# BEG-138 — Verificación: recorrido diferencial de Begira

- Base: `1e52201` · Rama: `test/beg-138-diferencial` (worktree
  `beg-138`, sin push, sin tocar `begira-home`)
- Commits: `13ecf3b feat(beg-138): recorrido diferencial con
  diferencias atribuidas y NOT_RUN declarado` y este commit de
  documentación.
- Referencia previa: `verificar_beg105.sh` (BEG-105/BEG-114 +
  BEG-136) en verde sobre la base y sobre este árbol.

## Qué se construyó

- **Núcleo puro Rust** (`src/differential.rs`, nuevo;
  `mod differential` en `src/main.rs`): ejecuta el mismo
  recorrido por varias vías y atribuye cada diferencia. Un
  recorrido es una secuencia ordenada de pasos
  (`JourneyStep`: id, operación, revisión esperada opcional);
  cada vía declarada (`DeclaredVia`) deja un intento por paso
  (`RouteAttempt`) con resultado del vocabulario BEG-008,
  evidencia, revisión declarada, fuente (`real` o
  `doble_etiquetado`) y dimensiones declaradas —latencia,
  consumo, inferencias, tokens, todas opcionales—.
- **Vías del vocabulario cerrado**: `observacion` (productor
  directo), `reglas` (replay semántico del mismo `Engine` de
  BEG-126, estilo BEG-114), `agente_capsula` (la cápsula de
  BEG-124 que viaja entre vías), `modelo` (System 2 BEG-129 /
  percepción BEG-132 cuando hay proveedor real) y
  `lector_pantalla` (reservado: sin lector real se declara
  `NOT_RUN`, jamás se finge probado).
- **Honestidad por construcción**: una vía `not_run` con
  motivo cerrado rechaza intentos (`intento_en_via_not_run`:
  fingir su ejecución es error, no PASS); una vía declarada
  sin intentos y sin motivo es también error
  (`via_declarada_sin_ejecucion`). El veredicto nunca vale
  PASS con huecos: `sin_suficiencia_diferencial` con menos de
  dos vías medidas, `coinciden_con_not_run` si las medidas
  coinciden pero alguna declarada es `NOT_RUN`, `divergente`
  si discrepan, `coinciden` solo sin divergencias ni `NOT_RUN`.
  El JSON declara `not_run_es_pass:false` siempre.
- **Atribución cerrada de cada diferencia**
  (`AttributionKind`): `canal` (las vías discrepan en el
  resultado del paso), `revision` (la revisión declarada no es
  la esperada), `cobertura` (la vía no intentó el paso) y
  `latencia` (declarada en unas vías y no en otras). El primer
  paso divergente se identifica en orden del recorrido,
  estilo BEG-114 (`primer_divergente`).
- **Dimensiones sin estimar**: los totales por vía (latencia,
  consumo, inferencias, tokens) solo se suman si **todos** los
  intentos declaran la dimensión; si falta alguna, el total es
  `null` con su recuento `*_declarado_en` a la vista. Las
  unidades las declara quien mide (en la vía agente los
  «tokens» son los bytes del resumen de cápsula entregado, no
  tokens de un modelo).
- **Adaptadores desde productores reales** (el módulo no
  ejecuta nada, mapea lo ya producido): `from_pipelinek_tracker`
  (BEG-016: manda el `RunFinished` propio, nunca el código del
  lector), `from_capsule_item` (BEG-124: solo `observed`/
  `verified` acreditan; una hipótesis deducida no), 
  `from_reflex_emitted` (BEG-126: mismo motor en vivo y en
  replay) y `from_nextdraw_resolution` (BEG-017: resuelto
  acredita con su revisión, caducada/ajena es fallo demostrado,
  sin puente no hay evidencia).
- **Sin comparación con Skydive**: el informe declara siempre
  `sin_comparacion_equivalente:["skydive"]`. No se ejecutó
  comparación equivalente alguna y no se afirma superioridad
  sobre Skydive ni sobre ningún sistema externo (AC#3).
- `docs/contratos.md` no requirió regeneración (`--check` en
  verde: no se tocaron `tabhost.rs`/`jsonwire.rs`/`wit/`).
  `lab/042-puertas/mapa-impacto.json` añade la entrada de
  `src/differential.rs` (la puerta de unidades exige el mapa
  completo contra el inventario vigente).

## Recorrido 1 medido: diagnóstico PipelineK (fixture real)

`pipelinek_diagnostico_dos_vias_reales_con_divergencia_y_cobertura`:
el run fallido real de `tests/fixtures/pipelinek-fail.jsonl`
(run `7c3d526b-…`, terminal `seq=9`, `outcome_raw=failure` con
lector en 0) ejecutado por dos vías reales —observación
directa con el `Tracker` de producción y agente vía cápsula
de BEG-124 alimentada con los mismos hechos acreditados
(entidad `pipelinek.run/terminal` observada, elemento
`e-00d4354c6d15080d`, resumen de 99 bytes)—. Modelo y lector,
declarados `NOT_RUN`. Veredicto: `divergente`,
`primer_divergente=resultado_success`.

| Paso | Observación (Tracker) | Agente vía cápsula | Atribución |
|---|---|---|---|
| `terminal_propio` | success (seq 9) | success (observed) | coinciden |
| `resultado_success` | **failure** (terminal != success) | **no_evidence** (la cápsula no lleva el outcome) | `canal`: primer divergente |
| `paso_fallido` | success (opId `…-s0-0`) | sin intento | `cobertura`: 666 ‰ (2/3) |

Resumen por vía (RUN1): observación 3/3 intentos, 2 éxitos,
consumo declarado en 1 intento (cursor de eventos) con total
`null`, latencia/inferencias/tokens `null` (0 declarados —
dimensión `NOT_RUN` parcial, no cero); agente-cápsula 2/3,
1 éxito, tokens declarados en 1 (99 bytes de resumen) con
total `null`; modelo `not_run`
(`sin_proveedor_de_modelo_real_configurado`); lector
`not_run` (`sin_lector_de_pantalla_real_en_esta_maquina`),
cobertura `null` en ambas.

## Recorrido 2 medido: discriminante de timeout Reflex (BEG-137)

`reflex_discriminante_diverge_desde_el_primer_paso`: el mismo
guion (disparo de `op1` y avance sin completar) por la vía
observación en vivo con la variante de ventana 5000 ms y por
la vía reglas en replay de producción con la plantilla de
2000 ms. Control previo en el propio test: con la variante el
replay a 4500 no emite; con la plantilla emite (falso
positivo de BEG-137). Veredicto: `divergente`,
`primer_divergente=emite_a_2000`.

| Paso | Observación (Engine vivo, ventana 5000) | Reglas (replay plantilla, ventana 2000) | Atribución |
|---|---|---|---|
| `emite_a_2000` | no_evidence (sin emisión) | success (emite) | `canal`: primer divergente |
| `emite_a_4500` | no_evidence (sin emisión) | success (emite) | `canal` |

La diferencia es de revisión de regla —la ventana declarada
en la evidencia de cada intento—, no de transporte: ambos
motores son el mismo `Engine` de BEG-126 (control de BEG-114:
mutar la regla muta ambas vías por igual). Resumen: observación
0 éxitos, consumo total 2 (1 avance + 1 avance), latencia de
pared total 0 ms en 2 declaradas (por debajo de la resolución
de 1 ms: declarado, no precisión fingida); reglas 2 éxitos,
consumo total 6 (pasos plegados), latencia de pared 0 ms;
inferencias y tokens `null` en ambas vías.

## Veredicto por AC

### AC1 — Informe con éxito funcional, evidencia, latencia, consumo, inferencias y tokens ✅

El informe `begira-differential/1` lleva por paso el éxito
funcional de cada vía con su evidencia y revisión, y por vía
las cuatro dimensiones con totales solo si están completos.
RUN1 mide consumo (cursor del Tracker) y tokens (bytes de
resumen de cápsula) donde existen y declara `null` el resto;
RUN2 mide latencia de pared y consumo (pasos) en ambas vías e
inferencias/tokens `null` declarados. Nada estimado: AUSENTE
en una dimensión se lee `null` + recuento, nunca 0.

### AC2 — Distinguir NOT_RUN ✅

`ViaState` separa `medida` de `not_run` con motivo cerrado;
los intentos sobre una vía `NOT_RUN` son error por
construcción y el veredicto con huecos es
`coinciden_con_not_run` o `sin_suficiencia_diferencial`,
jamás un PASS global. Probado en
`suficiencia_not_run_y_doble_etiquetado` (una vía →
`sin_suficiencia`; intento fingido en lector →
`intento_en_via_not_run`; doble de modelo etiquetado →
`coinciden_con_not_run` con `fuente:"doble_etiquetado"`).

### AC3 — Sin superioridad sobre Skydive sin comparación equivalente ✅

No se ejecutó comparación alguna con Skydive. El informe
declara `sin_comparacion_equivalente:["skydive"]` siempre y
ningún veredicto, evidencia o texto del módulo afirma
superioridad sobre sistema externo alguno.

### AC del paquete — Dos vías reales, diferencias atribuidas, resto NOT_RUN ✅

Al menos dos vías reales distintas sobre la misma aplicación
en cada recorrido (RUN1: Tracker + cápsula de producción sobre
el fixture real; RUN2: Engine en vivo + replay del mismo
motor), cada diferencia atribuida por tipo cerrado (canal,
revisión —probada además en `revision_distinta_diverge_y_se_atribuye`
con el sello de NextDraw 7 vs 9—, cobertura, latencia) con el
primer divergente identificado estilo BEG-114, y lo no
ejercitable (lector real, modelo real, puente NextDraw real)
declarado `NOT_RUN` por vía, jamás PASS fingido. Un recorrido
con dos vías reales y el resto declarado `NOT_RUN` vale más
que tres fingidas: es exactamente lo que RUN1 demuestra.

## DoD

- **DoD1 (evidencia atribuida; NOT_RUN ≠ PASS)** ✅ en el
  presupuesto fijado: corrida conjunta sobre el código final,
  puerta pura 53/53 y `verificar_beg105.sh` pasos 1-11 en
  verde. No corrido (declarado, no PASS): suite de integración
  Node completa (`run-puertas --nivel todo`), perfil completo
  con wasmtime, E2E con navegador (sigue `NOT_RUN` dentro del
  arnés puro, paso 11 de BEG-105) y puente NextDraw real.
- **DoD2 (pruebas proporcionales; coste y límites)** ✅:
  recuentos abajo; el módulo es núcleo puro sin red ni
  procesos externos (probado por su test de superficie).
- **DoD3 (contrato documentado; destino; sin push)** ✅:
  contrato en la cabecera de `src/differential.rs`;
  `docs/contratos.md` sin regenerar (`--check` en verde).
  Destino: rama local `test/beg-138-diferencial`, sin push.

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm/beg138tmp` (`/tmp` según encargo) y
`CARGO_TARGET_DIR=$PWD/target-b138` (target fresco propio,
retirado tras las corridas). Perfil ligero
`--no-default-features` en las corridas Rust.

```
TMPDIR=/dev/shm/beg138tmp CARGO_TARGET_DIR=$PWD/target-b138 cargo test --locked --no-default-features --bin begira -- differential:: --nocapture  # 7 passed (JSON RUN1/RUN2 capturados)
TMPDIR=/dev/shm/beg138tmp CARGO_TARGET_DIR=$PWD/target-b138 cargo test --locked --no-default-features --bin begira -- differential:: capsule:: pipelinek:: reflex:: nextdraw:: channel_compare:: garantias::  # 92 passed
node lab/042-puertas/run-puertas.mjs --nivel puro        # puro 53/53, estado ok
node lab/042-puertas/run-puertas.mjs --comprobar-unidades  # ok (exit 0; mapa de impacto actualizado con src/differential.rs)
node lab/042-puertas/generar-contratos.mjs --check         # al día (sin regenerar, exit 0)
TMPDIR=/dev/shm/beg138tmp bash lab/105-sesion-fixture/verificar_beg105.sh  # salida 0: pasos 1-11 (recaptura, PASS, divergencia, mutación BEG-114, regresiones BEG-136)
```

Recuentos: `differential::` 7 (nuevos:
`pipelinek_diagnostico_dos_vias_reales_con_divergencia_y_cobertura`,
`reflex_discriminante_diverge_desde_el_primer_paso`,
`adaptadores_nextdraw_mapean_resolucion_y_revision`,
`suficiencia_not_run_y_doble_etiquetado`,
`revision_distinta_diverge_y_se_atribuye`,
`contrato_cierra_errores_sin_descarte_silencioso`,
`module_surface_has_no_network_or_external_processes`);
conjunta `differential:: capsule:: pipelinek:: reflex::
nextdraw:: channel_compare:: garantias::` 92 en verde.
`rustfmt` aplicado solo a `src/differential.rs` (fichero nuevo).

## Límites declarados

- **Por vía — observación (PipelineK)**: el fixture
  `pipelinek-fail.jsonl` es captura real versionada y el
  `Tracker` es el de producción; la latencia no se midió
  (`null`, 0 declaradas) y el consumo solo se declaró en el
  primer intento (total `null` por construcción). Sin
  terminal propio el adaptador devuelve `no_evidence`, nunca
  éxito del lector.
- **Por vía — agente vía cápsula**: la situación de entrada se
  alimenta en el test desde los hechos que el Tracker
  acredita, con base registrada (`situation.feed`): el código
  de cápsula ejercido es el de producción, la alimentación es
  la del arnés. Que la cápsula no lleve el outcome del run ni
  la consola del paso fallido es el hallazgo medido (divergencia
  de canal + cobertura 666 ‰), no un defecto del arnés.
- **Por vía — reglas/observación Reflex**: la variante de
  ventana 5000 se construye como en los tests de BEG-137; la
  activación destilada real vía `Rulebook` no se reejercita
  aquí. La latencia de pared quedó en 0 ms (sub-ms): el total
  declarado es correcto a esa resolución y así se declara.
- **Por vía — modelo**: `NOT_RUN` (`sin_proveedor_de_modelo_real_configurado`).
  Los dobles de System 2 (BEG-129) y percepción (BEG-132)
  existen y están probados en sus módulos, pero un doble jamás
  cuenta como modelo medido: en el diferencial solo entra
  etiquetado `doble_etiquetado` (probado en el test mini).
- **Por vía — lector de pantalla**: `NOT_RUN`
  (`sin_lector_de_pantalla_real_en_esta_maquina`). Sin lector
  real no hay intento posible: el módulo lo cierra por
  construcción. El gesto humano real igual: la guía humana
  simulada con doble etiquetado sigue siendo un doble, no una
  persona ejercitada.
- **NextDraw**: el adaptador se prueba sobre `Resolution`
  construidas (incluida la revisión caducada); el puente real
  de la página (consentimiento WebMCP en navegador) es
  `NOT_RUN` en esta máquina. Una transcripción futura entraría
  como `doble_etiquetado`, nunca como puente real.
- **Sin consumidor CLI cableado todavía**: superficie de
  módulo + arnés de pruebas, igual que BEG-123/BEG-136/BEG-137;
  cablearlo a una ruta del supervisor queda para quien lo
  consuma. Sin red ni procesos externos; persistencia ninguna
  (el informe es un valor, quien lo ejecuta lo guarda).
- Presupuesto acotado: binario ligero (módulos tocados y
  vecinos) + `verificar_beg105.sh` completo (incluida puerta
  pura 53/53) + comprobar-unidades + contratos. No se corrieron
  el perfil completo (wasmtime) ni la suite de integración
  completa; el cambio no toca esa superficie y `garantias::`
  pasó en la conjunta.
