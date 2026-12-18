# BEG-151 — Verificación: registro de desacuerdos entre canales

- Base: `f554dba` · Rama: `feat/beg-151-desacuerdos`
  (worktree `beg-151`; sin push; `begira-home` y otros
  worktrees intactos; `src/decision.rs`, `src/capsule.rs`,
  `src/perception.rs`, `src/voice.rs` y
  `src/seam_measure.rs` sin tocar —solo lectura—).
- Commit de código: `06b57bf feat(beg-151): registro
  tipado de desacuerdos entre canales con efectos
  verificados`, y este commit de documentación.
- Entorno: `rustc 1.99.0 (b940084d7 2026-09-28)`,
  Linux 7.3.6-ogc4.1.fc45.x86_64, 2026-12-18.
  Target fresco `CARGO_TARGET_DIR=$PWD/target-beg151` con
  `TMPDIR=/dev/shm/beg151`, retirado al terminar.

## Qué se construyó (`src/disagreement.rs`, nuevo)

- **`Conclusion` tipada por canal** (`reflex`,
  `system_one`, `predictor`, `observacion_directa`):
  valor contrastable (`BoolPermille`, `ChoiceWinner`
  por argmax primero-máximo, `Score`, `Numeric` con
  intervalo, `Label`), evidencia declarada, revisión
  declarada del productor, nivel de `ontology` y base
  renderizada. Adaptadores que consumen sin modificar a
  los productores y validan en su frontera:
  `from_reflex_candidate` (BEG-126),
  `from_decision_candidate` (BEG-127),
  `from_prediction` (BEG-134). Una conclusión jamás nace
  `verified`; un candidato forzado a otro nivel se
  rechaza con el motivo del productor.
- **`DisagreementRecord` + `DisagreementRegister`**:
  el desacuerdo nace sin verificar y sin efectos, con
  huella determinista (tema + conclusiones). El registro
  exige ≥2 conclusiones con ≥2 pares canal/resumen
  distintos y rechaza duplicados. Todo informe declara
  `not_run_es_pass:false`.
- **Verificación atómica con efecto (AC#2)**:
  `VerifiedOutcome` exige evidencia, revisión y base de
  evidencia registrada validada con
  `Classified::verified` de `ontology` (BEG-112); si el
  efecto falla, el registro queda sin verificar.
  - `verify_with_calibration`: calibra el canal
    probabilístico declarado contra el valor real
    (Brier/probabilidad en booleanas, argmax en
    elecciones, error absoluto en puntuaciones y
    numéricas, dentro/fuera del intervalo en
    predictores). Tipo incompatible ⇒ rechazo.
  - `verify_with_rule_candidate`: enlaza un
    `DistilledDraft` de BEG-137 en estado `borrador`
    (inactivo; su JSON anidado sigue
    `verificado:false`). Este módulo no destila ni
    activa nada.
  - `verify_with_regression`: minimiza con
    `minimize_sequence` (BEG-136) bajo el `replay` de
    producción (BEG-114/126) como predicado y conserva
    los pasos mínimos en el efecto, reproducibles al
    plegarlos de nuevo.
- **Aprendizaje sin verificación (AC#3)**:
  `learn_unverified` guarda `UnverifiedLesson` de tipo
  `hipotesis`/`deduccion`, siempre `nivel:deduced`,
  `verificado:false`, `permiso:false`; nunca es efecto
  y se rechaza sobre registros ya verificados. Las
  lecciones previas quedan como historia declarada.
- **`disagreements_from_differential`** (BEG-138): un
  registro por paso divergente con ≥2 resultados
  distintos; tema `recorrido:paso` (el primer divergente
  queda así localizable). Mapeo de vías declarado en la
  cabecera: Reglas→reflex, Modelo/AgenteCapsula→
  system_one, Observacion/LectorPantalla→
  observacion_directa.

## Medición de la regresión (prueba permanente)

`ciclo_hasta_regresion_reproducible` minimiza 6 pasos
ruidosos a 3 conservados (declaración + started + avance):

```
MEDICION regresion_beg151 intentos=10 conservados=3 originales=6
```

El efecto conserva la secuencia mínima, su huella exacta
(`steps_fingerprint`) y la contabilidad BEG-136
(intentos, eliminaciones, `minimo_1:true`); la prueba
re-pliega la regresión con el motor de producción y
exige que siga emitiendo `operation_timeout` para `s:op1`.

## Verificación ejecutada (comandos exactos)

Con `TMPDIR=/dev/shm/beg151` y
`CARGO_TARGET_DIR=$PWD/target-beg151`:

```
cargo test --locked --no-default-features --bin begira -- disagreement:: differential:: decision_compare:: distill:: predict:: reflex::
# running 77 tests — 77 passed; 0 failed (7 de disagreement)
cargo test --locked --no-default-features --bin begira -- disagreement::
# 7 passed; 0 failed (3 ciclos + diferencial + fronteras + lecciones + predictor)
cargo test --locked --no-default-features --bin begira
# 763 passed; 0 failed (suite completa del binario)
node lab/042-puertas/run-puertas.mjs --nivel puro
# puro: estado=ok planificadas=53 ejecutadas=53 aprobadas=53 fallidas=0 bloqueadas=0
bash lab/105-sesion-fixture/verificar_beg105.sh
# BEG-105 OK: reproducción PASS (4 eventos), divergencia en seq 4,
# 4 rechazos previos, puerta pura verde, cruce AC3, mutación
# semántica BEG-114 y regresiones mínimas BEG-136
```

Nota de entorno: en la primera pasada de la suite completa
falló `tests::tecleo_en_run_pty_con_dos_escritores_y_sin_eco_a_observadores`
por ausencia del binario bajo prueba en el target fresco
(`cargo test` no deja `target-beg151/debug/begira`); tras
`cargo build --locked --no-default-features --bin begira`
la misma prueba pasa y la suite completa quedó 763/763.
Es un requisito del target fresco, no de este cambio
(ningún fichero de esa ruta se tocó).

Ciclo probado por las pruebas del módulo: desacuerdo
registrado con los tres canales → hipótesis deducida sin
verificar (sin efectos) → verificación del resultado real
→ efecto (calibración booleana Brier=0.01 con p=0.9,
calibración numérica con error 300 dentro del intervalo,
regla candidata en borrador, regresión mínima
reproducible). Rechazos probados: candidato forzado a
`observed`, base de evidencia no registrada, duplicado,
conflicto inventado, tipo incompatible, canal no
calibrable, borrador activo, secuencia que no reproduce,
re-verificación y lección tras verificar.

## Límites declarados

- Sin resolución por mayoría ni autoridad de canal: el
  registro conserva quién afirmó qué; ningún efecto
  elige un ganador (la calibración compara contra el
  resultado real, no contra otro canal).
- Semántica de Reflex, del evaluador de decisiones y de
  los predictores intacta: solo se consumen sus tipos
  validados. `src/decision.rs` y demás ficheros vedados
  sin cambios.
- Registro en memoria; el JSON del registro/informe es
  el artefacto persistible por el consumidor (sin
  almacén propio en disco, a diferencia de BEG-137/136).
- La revisión de Reflex es su correlación e instante de
  emisión, y la del diferencial el sello declarado por
  la vía (`sin_revision_declarada:<via>` si la vía no
  declaró ninguna): etiqueta opaca del productor, no un
  contador común entre canales.
- Una calibración por verificación y canal: el canal a
  calibrar se declara en la llamada; conclusiones de
  tipos incompatibles con el valor observado no se
  fuerzan (error cerrado).
- El efecto de regla consume borradores BEG-137 ya
  destilados por quien propone la variante; este módulo
  no infiere parámetros ni activa reglas.
- Sin red ni procesos externos; coste de la regresión
  acotado por el presupuesto de intentos declarado en
  la llamada (el recibido en pruebas: 512).
