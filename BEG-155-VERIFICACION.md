# BEG-155 — Evidencia de verificación del glosario operativo

Tarea documental/de contratos, **sin cambios de comportamiento**.
Base: `565d55e`. Rama: `docs/beg-155-glosario`.
Destino autorizado comprobado: solo este worktree
(`.worktrees/beg-155`); sin push, sin tocar `begira-home` ni otros
worktrees. Contrato público afectado: **ninguno** (no cambia wire, API
ni comportamiento); el entregable es `docs/glosario.md` más esta
evidencia. `src/ontology.rs` **no se tocó** en esta oleada (ni código
ni comentarios): otro worker puede tocarlo en otra tarea sin conflicto
con este cambio.

## Qué se hizo

- Se creó `docs/glosario.md` con los nueve términos
  (Observation, Situation, Decision, Prediction, Hypothesis,
  Finding, Authorization, Verification, Coverage), cada uno anclado a
  un tipo o contrato real citado como `fichero:símbolo` (líneas de la
  base `565d55e`) y con su nivel epistemológico
  (observado/deducido/verificado/ausente).
- Las tres confusiones señaladas tienen sección propia con respaldo
  ejecutable citado por nombre de test:
  1. portal detectado ≠ cobertura visual,
  2. modelo configurado/doble ≠ modelo real comprobado (`NOT_RUN`
     declarado, jamás PASS),
  3. respuesta parcial/pendiente ≠ caso resuelto.
- Huecos expresos en vez de tipos inventados: `Verification` no existe
  como tipo; `Hypothesis` tiene dos hogares distintos; `Coverage`
  tiene cuatro sentidos reales que deben cualificarse.

## Veredicto por criterio de aceptación

| Criterio | Veredicto | Evidencia |
|---|---|---|
| AC1: cada término mapea a tipo/contrato real con nivel | PASS | Tabla término→tipo→nivel en `docs/glosario.md`; cada símbolo verificado por búsqueda en `src/` (ver §Comprobación símbolo a símbolo). `Verification` y los sentidos de `Coverage` declarados expresamente. |
| AC2: confusiones cubiertas y respaldadas por tests donde hay contrato ejecutable | PASS | Secciones «Las tres confusiones» del glosario; los 15 tests citados se ejecutaron y pasaron (ver §Tests Rust citados). |
| AC3: tras regenerar, la documentación de contratos no diverge del glosario | PASS | `generar-contratos.mjs --check` en verde sin regenerar (ninguna fuente del generador cambió); el glosario cita solo tipos preexistentes y declara cómo mantenerlo. El nivel puro confirma `contratos(docs/contratos.md): verificado=true`. |

## Comandos ejecutados (atribuidos; NOT_RUN no es PASS)

Todos desde la raíz del worktree. Ningún comando quedó sin ejecutar
por esta tarea salvo lo declarado en §Huecos.

1. `node lab/042-puertas/generar-contratos.mjs --check`
   → exit 0:
   `BEG-117: docs/contratos.md al día (14 mensajes entrantes, 16 respuestas, 14 funciones del JSON wire, 19 declaraciones WIT).`
   Sin regeneración: no cambió ninguna fuente del generador, así que
   no hay diff de `docs/contratos.md` que verificar.
2. `node lab/042-puertas/run-puertas.mjs --nivel puro`
   → exit 0: `puro: estado=ok planificadas=53 ejecutadas=53
   aprobadas=53 fallidas=0 bloqueadas=0` y
   `contratos(docs/contratos.md): verificado=true`.
   La corrida escribió sus artefactos de registro
   (`corridas.jsonl`, `ultima-corrida.json`); se revirtieron para que
   el diff de la tarea sea solo documental (declarado aquí).
3. Comprobación símbolo a símbolo (script Python de búsqueda sobre
   `src/*.rs`, desechable): los 33 símbolos/tipos citados y los 15
   nombres de test citados existen; `struct`/`enum Verification`
   devuelve 0 coincidencias (sustenta el hueco declarado).
4. Tests Rust citados en el glosario, con target fresco y retirado
   tras la corrida:
   `TMPDIR=/dev/shm/beg155 CARGO_TARGET_DIR=$PWD/target-beg155 cargo test --locked --no-default-features --bin begira <test>`
   por cada test (15 invocaciones; la de
   `sin_consentimiento_no_hay_frame` resolvió además por subcadena
   `predict::tests::wayland_sin_consentimiento_no_hay_frame_ni_muestra`).
   Resultado atribuido por test (suite real: `test result: ok` con
   1 passed —2 en el caso de subcadena— y 673 filtered out en el
   resto):
   - `ontology::tests::deduced_never_rendered_as_observed` … ok
   - `ontology::tests::frontier_rejects_invalid_without_manual_validate` … ok
   - `decision::tests::abstencion_no_rompe_al_evaluador` … ok
   - `predict::tests::deriva_detectada_abstiene_sin_extrapolar` … ok
   - `predict::tests::observacion_sin_pendiente_no_fabrica_score` … ok
   - `findings::tests::provenance_verdict_complete_partial_and_broken` … ok
   - `web_delegate::tests::presentation_shows_intention_origin_and_effect_before_grant` … ok
   - `web_delegate::tests::unknown_effects_are_never_presented_as_safe` … ok
   - `wayland::tests::sonda_declara_cobertura_sin_fingir_captura` … ok
   - `wayland::tests::sin_consentimiento_no_hay_frame` … ok
   - `perception::tests::probe_declara_not_run_por_adaptador` … ok
   - `predict::tests::sonda_jepa_declara_doble_not_run_y_adopcion` … ok
   - `predict::tests::doble_deducido_etiquetado_jamas_presentado_como_real` … ok
   - `channel_compare::tests::canal_sin_prueba_queda_pendiente_aunque_otros_funcionen` … ok
   - `correlation::tests::isolated_acceptance_stays_pending_without_any_clock` … ok

   `target-beg155` se eliminó tras la corrida. No se añadieron tests
   Rust nuevos: el respaldo son los tests preexistentes citados, sin
   cambios de comportamiento que probar.

## Huecos declarados

- `Verification` sin tipo propio (nivel `verified` + evidencia
  registrada + reconciliaciones): declarado en el glosario.
- `Hypothesis` no unificado (`repetition` tipado vs. pendientes en
  `findings`): declarado.
- `Coverage` con cuatro sentidos: el glosario exige cualificar;
  unificarlos sería un cambio de comportamiento fuera de alcance.
- El glosario es manual, no generado: renombrar un tipo citado lo
  diverge hasta corregirlo en el mismo cambio. Mecanizar su
  generación (extender `generar-contratos.mjs`) queda fuera de esta
  oleada; AC3 se sostiene por `--check` en verde sin cambios de
  fuente y por la verificación símbolo a símbolo anterior.
- `src/ontology.rs` intacto en esta oleada (declarado): si otro worker
  lo toca, las líneas citadas del glosario deben revisarse (manda el
  símbolo).
