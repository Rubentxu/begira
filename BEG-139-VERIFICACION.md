# BEG-139 — Verificación: las parciales no resuelven y el escalado va acotado

- Base: `565d55e` · Rama: `fix/beg-139-incertidumbres` (worktree
  `.worktrees/beg-139`, sin push, sin tocar `begira-home` ni
  otros worktrees). Solo se toca `src/system2.rs`;
  `src/decision.rs` queda intacto (worker paralelo BEG-140).
- Commits: `feat(beg-139): …` (código y tests) y este commit
  de documentación.

## Qué se construyó

- **Clasificación obligatoria/complementaria** en el propio
  caso (`QuestionObligation`, `QuestionClassification`,
  `EscalationCase.classifications`): cobertura exacta del
  lote, sin duplicados ni ajenas y con al menos una
  obligatoria, o `clasificacion_invalida`. La materialidad
  la declara quien construye el caso; no se infiere de la
  regla ni de la clase de pregunta.
- **Ruta corregida**: `route(case, report)` (antes solo el
  informe) y `pending_mandatory_questions(case, report)`.
  `LocalResolved` solo si toda obligatoria tiene candidato
  en el informe local; una parcial con obligatorias
  pendientes escala y cuenta en el contador nuevo
  `partial_local`. Lo no clasificado cuenta como obligatorio
  (cerrado ante el error) en las funciones puras.
- **Escalado acotado a lo material pendiente**: el lote
  rastreado, el prompt, el contexto y los bytes son solo el
  subconjunto de obligatorias pendientes
  (`begin_pending`, interno). `begin` directo sin informe
  escala todas las obligatorias, nunca las complementarias.
  El alcance se declara en `PendingEscalation::question_ids`
  (y `"questions"` en su JSON) y en el contador
  `escalated_questions`.
- **Misma cobertura en `complete`**: System 2 solo resuelve
  si contesta todas las preguntas escaladas; una parcial
  suya se cuenta en `decision.answers_applied` pero no se
  promueve a candidato y el caso queda `Preserved`.
- Contrato público cambiado documentado en la cabecera del
  módulo (firma de `route`, campo requerido
  `classifications`, `question_ids`, claves `partial_local`
  y `escalated_questions` en `System2Counters::to_json`).
- Fuera de alcance, sin tocar: cancelación de inferencias
  (BEG-140) y Jev real (BEG-142).

## Verificación ejecutada (atribuida a esta revisión y entorno)

Entorno: worktree `.worktrees/beg-139` sobre `565d55e`,
target fresco `target-beg139/` (retirado al entregar).

1. `TMPDIR=/dev/shm/beg139 CARGO_TARGET_DIR=$PWD/target-beg139
   cargo test --locked --no-default-features --bin begira --
   system2:: decision::` → **31 passed, 0 failed** (19 de
   `system2::`: 13 preexistentes + 6 nuevos BEG-139; 12 de
   `decision::`), 649 filtered out. Primera compilación en
   el target fresco ~17 s; la ejecución de tests reportó
   0,00 s. Reejecutado tras `rustfmt` con el mismo recuento.
2. `node lab/042-puertas/run-puertas.mjs --nivel puro` →
   **puro ok: 53 planificadas, 53 ejecutadas, 53 aprobadas,
   0 fallidas, 0 bloqueadas** (duración 499 ms en la corrida
   atribuida; suma de costes individuales ~113 ms, orden de
   magnitud de este equipo, no umbral). Contratos
   (`docs/contratos.md`) verificados. Los registros
   generados de la corrida (`corridas.jsonl`,
   `ultima-corrida.json`) se restauraron: no forman parte
   del cambio.
3. `rustfmt --edition 2021 --check src/system2.rs` → exit 0
   (sin gate de formato declarado en CI/Makefile; se ejecutó
   igualmente sobre el fichero tocado).
4. `node lab/042-puertas/run-puertas.mjs
   --comprobar-unidades` (por añadir este fichero) → **36 ok,
   0 fallos**: selección, evaluación y ejecución «cuadran
   por separado».

No ejecutado, declarado (NOT_RUN no es PASS):

- `verificar_beg105`: no aplica a este cambio; no ejecutado.
- Suites `differential::` / `channel_compare::`: NOT_RUN —
  no se tocaron contratos compartidos (`src/decision.rs`
  intacto; el lote acotado es un `DecisionBatch` más que
  consume el `evaluate` existente).
- Agente ACP/LLM real: NOT_RUN, como en BEG-129; solo el
  doble etiquetado `system2-acp-double` en las pruebas.

## Veredicto por AC

- AC1 (clasificar y resolver solo con todas las obligatorias
  contestadas): **cumplido** —
  `clasificacion_invalida_declarada`,
  `complementaria_pendiente_no_bloquea_resolucion_local`,
  `conocido_local_resuelto_sin_escalar` (preexistente).
- AC2 (escalar solo incertidumbres materiales pendientes):
  **cumplido** — `escala_solo_obligatorias_pendientes_no_complementarias`,
  `begin_directo_escala_solo_obligatorias`; el prompt
  excluye la pregunta ya contestada y la complementaria, y
  los bytes contados son solo los resúmenes referenciados
  por el subconjunto escalado.
- AC3 (auditoría: 1 de 3 con dos desconocidas no resuelve y
  genera escalado acotado): **cumplido** —
  `parcial_local_una_de_tres_no_resuelve_y_escala_acotado`
  (ruta `Escalate`, pendientes `[q2, q3]`, `partial_local=1`,
  `escalated_questions=2`, una llamada, candidatos solo del
  subconjunto). Consecuencia simétrica en `complete`:
  `respuesta_parcial_system2_no_resuelve`.

## Límites declarados

- La clasificación es un contrato del constructor del caso:
  un caso mal clasificado escala o resuelve según lo
  declarado, no según una materialidad deducida.
- `begin` directo no conoce el informe local: escala todas
  las obligatorias aunque alguna estuviera ya contestada
  por otra vía; el camino parcial-aware es `maybe_escalate`.
- Los candidatos locales ya aplicados en una parcial no
  viajan en el desenlace `Resolved` del escalado (viven en
  el informe local del llamante); `apply_late` evalúa contra
  el lote acotado escalado, no contra el lote completo.
