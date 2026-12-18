# BEG-140 — Verificación: latencia acotada en el evaluador de decisiones

- Base: `565d55e` · Rama: `fix/beg-140-latencia` (worktree
  `beg-140`; sin push, sin tocar `begira-home` ni otros
  worktrees; `src/decision_compare.rs` y `src/system2.rs`
  intactos).
- Commit de código: `b7f3156 feat(beg-140): inferencia
  cancelable con presupuesto y reloj real al recibir`, y
  este commit de documentación.
- Entorno: `rustc 1.99.0 (b940084d7 2026-09-28)`,
  Linux 7.3.6-ogc4.1.fc45.x86_64, 2026-12-18.
  Target fresco `CARGO_TARGET_DIR=$PWD/target-beg140` con
  `TMPDIR=/dev/shm/beg140`, retirado al terminar. Las
  cifras de la medición son del perfil de test (debug) de
  esta máquina: los absolutos no son portables; los
  cocientes se reprodujeron en dos corridas.

## Qué se construyó (solo `src/decision.rs`)

- **`evaluate_bounded(provider: Arc<P>, batch, budget)`**
  (nuevo, aditivo): el proveedor corre en un hilo
  trabajador por llamada y entrega el sobre por un canal
  acotado `sync_channel(1)`; el consumidor espera con
  `recv_timeout(budget)`. Excedido el presupuesto devuelve
  un timeout declarado (`timeout_batches=1`, sin
  candidatos, `cost_units=0` por desconocido). Errores
  declarados: `hilo_no_disponible` (el hilo no se pudo
  lanzar) y `proveedor_sin_respuesta` (canal cerrado sin
  sobre: pánico del proveedor en el trabajador).
  `DEFAULT_INFERENCE_BUDGET_MS = 5_000` como presupuesto
  sugerido.
- **Vigencia contra el reloj real al recibir**: en la vía
  acotada el instante de aplicación es
  `issued_at_ms + elapsed_real` (`Instant`); gobierna la
  caducidad (`expired_batches`) y el `at_ms` del
  candidato. Identidad, revisión (`stale_batches`) y plazo
  lógico se contrastan igual que antes.
- **`evaluate()` no cambia** de firma ni de semántica
  (camino inmediato determinista, reloj lógico `now_ms`);
  su lógica posterior se extrajo a `apply_outcome`,
  compartida por ambas vías. Los contadores de
  `SimulatedProvider` pasan de `Cell` a `AtomicUsize` para
  ser `Send + Sync` (exigencia de la vía acotada) sin
  cambiar su API. Contrato público documentado en la
  cabecera del módulo.

## Medición del coste de localización (AC3)

Prueba permanente `coste_localizacion_medido_lotes_crecientes`
(compara búsqueda lineal `iter().find` frente a índice
`HashMap` por identificador; aserciones de acuerdo entre
ambas y cotas amplias, nunca de tiempos exactos). Segunda
corrida (perfil debug; la primera difiere en <5 %):

| Preguntas (reps=2000, índice reconstruido) | Lineal | Índice |
|---|---|---|
| 1 | 106 µs | 1 786 µs |
| 8 | 1 646 µs | 9 103 µs |
| 16 | 5 614 µs | 17 331 µs |
| 32 | 20 407 µs | 34 620 µs |
| 64 | 79 288 µs | 67 854 µs |

| Respuestas (64 preguntas, índice construido una vez) | Lineal | Índice |
|---|---|---|
| 64 | 69,6 µs | 16,5 µs |
| 640 | 686 µs | 164 µs |
| 6 400 | 6,96 ms | 1,59 ms |
| 64 000 | 69,5 ms | 15,9 ms |

Extremo a extremo por `evaluate` con el lote máximo
(64 preguntas, 64 respuestas): 356 µs.

Lectura: en la forma normal del contrato (respuestas ≈
preguntas ≤ 64) el índice **pierde** hasta 17× en lotes
pequeños y solo empata en el máximo: construirlo domina.
La ganancia (~4,3×) aparece cuando el número de
respuestas —que el sobre no acota y controla el
proveedor— crece por encima del de preguntas. Decisión:
índice **solo si `answers.len() > questions.len()`**;
lineal en el régimen habitual. Coste de construcción
acotado por `MAX_QUESTIONS_PER_BATCH`. Prueba del régimen
con índice: `indice_por_identificador_con_respuestas_en_exceso`
(5 000 respuestas, 1 pregunta: 1 aplicada, 500 desconocidas
y 4 499 duplicadas contadas).

## Verificación ejecutada (comandos exactos)

1. `TMPDIR=/dev/shm/beg140 CARGO_TARGET_DIR=$PWD/target-beg140 cargo test --locked --no-default-features --bin begira -- decision:: decision_compare:: system2::`
   → **39 passed, 0 failed, 0 ignored** (642 filtered out;
   finished in 0.33 s). Por módulo: `decision::` 19 (13
   previas + 6 nuevas), `decision_compare::` 7,
   `system2::` 13. Repetido tras `rustfmt` del fichero
   con idéntico resultado. Pruebas nuevas clave:
   `presupuesto_acotado_no_bloquea_al_consumidor`
   (proveedor que duerme 3 s reales con presupuesto de
   150 ms: el consumidor vuelve con timeout declarado en
   <1,5 s), `acotado_caducidad_contra_reloj_real_al_recibir`
   (TTL lógico de 100 ms, llegada real a ~300 ms:
   `expired_batches=1`), `acotado_rapido_aplica_y_revision_obsoleta_descarta`,
   `acotado_panico_del_proveedor_es_error_declarado`,
   `acotado_lote_invalido_no_lanza_al_proveedor`.
2. `node lab/042-puertas/run-puertas.mjs --nivel puro`
   → **estado ok: 53 aprobadas, 0 fallidas, 0 bloqueadas**
   (duración 455 ms). Incluye la comprobación de deriva
   de contratos (BEG-111): no se tocó superficie de
   contratos (`tabhost`/`background`/`jsonwire` intactos),
   así que `generar-contratos.mjs --check` no aplica como
   paso separado.
3. `node lab/042-puertas/run-puertas.mjs --comprobar-unidades`
   → selección, evaluación y ejecución cuadran por
   separado (corrida al añadir este fichero).

**NOT_RUN (no es PASS):** la suite completa del binario
(681 pruebas; corren 39 por los filtros mandatados), el
nivel `integracion` de las puertas y el perfil de
distribución con `wasm-analyzer` (las corridas usan
`--no-default-features`, como estaba mandatado). El
transporte Jev real sigue siendo BEG-142.

## Límites declarados

- `evaluate()` sigue siendo síncrono por diseño
  (compatibilidad y camino determinista inmediato): un
  proveedor que bloquea bloquea en esa vía. La garantía
  de no bloqueo es de `evaluate_bounded`.
- Un hilo de `std` no se puede matar: tras el timeout el
  trabajador queda desacoplado hasta que `decide`
  retorna; su sobre se descarta al fallar el envío contra
  el receptor retirado. Cada llamada en timeout deja un
  hilo desacoplado vivo mientras el proveedor no retorne
  (uno por llamada; sin pool). El consumidor nunca espera
  más allá del presupuesto más el margen de planificación.
- La vía acotada exige `Arc<P>` con `P: Send + Sync +
  'static`. Proyectar el tiempo real sobre la línea del
  lote presupone que `issued_at_ms` comparte origen
  monotónico con el instante de la llamada (responsabilidad
  del llamante, documentado en la cabecera).
- Presupuesto cero: timeout inmediato salvo entrega ya
  encolada. Un proveedor que entra en pánico en el
  trabajador se declara `proveedor_sin_respuesta` (el
  mensaje `panicked` de std sigue yendo a stderr).
- El número de respuestas del sobre no se acota: con el
  índice el coste por respuesta es constante en la
  localización, pero el bucle sigue siendo lineal en el
  tamaño del vector que el proveedor ya construyó.
