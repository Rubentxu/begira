# BEG-135 — Verificación: doble JEPA y comparativa con el baseline

Base `98b3f5f`, rama `fix/beg-135-jepa`, commit de código
`6ffb00d`; este documento va en el commit siguiente. Sin push y
sin tocar `begira-home`.

Qué se construyó (en `src/predict.rs`, sobre el contrato de
BEG-134; registro en `src/ontology.rs`; bandera `--jepa` en
`begira predict` vía `src/main.rs`; nota en
`lab/042-puertas/mapa-impacto.json`). `pressure.rs`,
`wayland.rs` y el motor de BEG-134 no se tocan: el doble ocupa
el mismo sobre [`Predictor`] y se puntúa con el mismo arnés de
error archivado. JEPA es capacidad predictiva complementaria y
opcional: el núcleo funciona sin el stub, y Jev/System One
sigue siendo la referencia de decisión (un predictor solo
predice estados; nunca decide ni concede permiso).

- **Stub sin modelo real, etiquetado como doble**:
  [`JepaDoublePredictor`] (`predict.jepa-double@v1`, registrada)
  extrapola la media de los últimos 8 deltas amortiguada (×0,85)
  desde el último valor, con incertidumbre ×1,5 sobre la
  volatilidad de deltas, y se abstiene declarado si el último
  delta supera 6× la volatilidad previa (guardia de salto).
  Sus predicciones salen siempre `deduced` con
  `verified:false`/`evidence:false`, igual que el baseline.
  Ninguna salida lo presenta como JEPA real: la sonda declara
  `"double":true`, `"real":false` y `"real_jepa":"NOT_RUN"`,
  y un test prohíbe el predictor `"jepa"` a secas.
- **Comparativa con el mismo arnés de BEG-134**: corpus de tres
  sesiones declaradas y separadas (cada una en su motor fresco,
  ninguna métrica mezcla sesiones), rodaje de pronóstico a un
  paso con puntuación por pares archivados, más latencia p95
  medida por proveedor (200 llamadas directas a `forecast`).
- **Criterio de adopción falsable en código**
  ([`evaluate_adoption`]): un modelo real solo podría sustituir
  o acompañar al baseline si cumple TODOS los umbrales de la
  tabla de abajo, con `NOT_RUN` (VRAM `None`) fallando cerrado.
  El test demuestra ambos sentidos: el doble no es adoptable y
  un candidato hipotético que cumpliera cada número sí lo sería.
- **Wayland (BEG-130) como entrada de estado posible**:
  [`wayland_delta_or_absent`] devuelve el delta solo con
  consentimiento vigente; [`observe_wayland_delta`] lo alimenta
  como serie `BufferedBytes`. Sin consentimiento no hay frame
  y se declara (`no_consent`, rechazo contado, cero muestras).
- **Núcleo sin el stub, igual**: `begira predict` sin banderas
  emite exactamente la sonda de BEG-134 (misma salida); la
  comparativa solo aparece con `--jepa`. Sin deps nuevas, sin
  disco ni red, sin descarga de modelo alguno.

## Veredicto por criterio

| Criterio | Resultado | Evidencia |
|---|---|---|
| AC1 (corpus autorizado separado por sesión) | Cumple | `comparison_corpus`: 3 fixtures deterministas declarados (estacionaria, tendencia, deriva), no captura de campo; cada sesión corre en motor propio (`run_session`) y las métricas se reportan por sesión sin mezclar. Gate Wayland: sin consentimiento, 0 muestras y `no_consent` declarado (`wayland_sin_consentimiento_no_hay_frame_ni_muestra`) |
| AC2 (precisión de anomalías, falsos positivos, p95 y VRAM) | Cumple con VRAM NOT_RUN declarado | Tabla medida abajo: FP estacionaria 0/12 en ambos; tras el salto de deriva el baseline se abstiene 5/5 oportunidades y el doble 1/5 (solo el paso inmediato); p95 medido: baseline 648 ns, doble 1308 ns (200 iter.); **VRAM: NOT_RUN** (no hay modelo real que medir; `vram_not_run` en el veredicto) |
| AC3 (decisión documentada de adoptar o descartar) | Cumple: **descartar por ahora** | Decisión explícita abajo + veredicto en código: el doble no es adoptable (`adoptable:false`) y ningún modelo real se evaluó. El baseline EWMA/CUSUM queda como único predictor real; el doble queda solo como arnés opcional tras `--jepa` |
| AC4 (sin GPU / sin modelo: NOT_RUN) | Cumple con NOT_RUN declarado | Sin runtime ni modelo presentes, el lado JEPA real es `NOT_RUN` por componente en sonda, tests y esta tabla (`"real_jepa":"NOT_RUN"`, `"vram":"NOT_RUN"`). NOT_RUN no se contó como PASS en ningún chequeo |
| DoD1 (evidencia atribuida; NOT_RUN ≠ PASS) | Cumple en el presupuesto fijado | Comandos y recuentos abajo, sobre `6ffb00d`. No corrido (declarado): perfil completo con wasmtime; ningún modelo real (sin binario ni runtime en este entorno, y no se descarga ninguno) |
| DoD2 (pruebas proporcionales y regresiones; coste y límites) | Cumple | 21/21 `predict::` (7 nuevos) + 108/108 con vecinos + suite ligera completa sin fallos (653 unitarias + integración) + puerta pura 53/53 + `--comprobar-unidades`. Coste: +954/−3 líneas en 4 ficheros, sin deps nuevas |
| DoD3 (contrato público documentado; destino autorizado; sin push) | Cumple | Cabecera de `predict.rs` (párrafo BEG-135), bases `predict.ewma-cusum@v1`/`predict.jepa-double@v1` e inventario en `ontology.rs`, nota en el mapa de impacto y `begira predict --jepa`. `docs/contratos.md` no requirió regeneración: `--check` en verde tras el cambio |

## Tabla comparativa medida

Medida en este proceso por `begira predict --jepa` (y los tests
`BEG135-*`): rodaje a un paso por delante, 24 pasos de historia
+ 12 pronosticados por sesión, mismo arnés de BEG-134 para
ambos proveedores. Latencia: 200 llamadas directas a
`forecast` sobre la historia de tendencia (ns).

| Sesión | Proveedor | n | MAE | RMSE | Cobertura | Abstenciones |
|---|---|---|---|---|---|---|
| estacionaria | baseline EWMA/CUSUM | 12 | 1,415 | 1,590 | 1000 ‰ | 0/12 |
| estacionaria | doble JEPA | 12 | 2,487 | 2,548 | 1000 ‰ | 0/12 |
| tendencia | baseline EWMA/CUSUM | 0 | — | — | — | 12/12 |
| tendencia | doble JEPA | 12 | 2,525 | 2,549 | 1000 ‰ | 0/12 |
| deriva (+80 en el paso 30) | baseline EWMA/CUSUM | 7 | 12,244 | 29,440 | 857 ‰ | 5/12 |
| deriva (+80 en el paso 30) | doble JEPA | 11 | 11,603 | 23,942 | 909 ‰ | 1/12 |
| agregado | baseline EWMA/CUSUM | 19 | 5,404 | 17,914 | 947 ‰ | — |
| agregado | doble JEPA | 35 | 5,365 | 13,587 | 971 ‰ | — |

Lectura honesta de la tabla:

- **Estacionaria**: el baseline gana (MAE 1,415 frente a 2,487).
  Extrapolar deltas recientes solo añade ruido cuando no hay
  tendencia. Falsos positivos (abstener en régimen): 0 en ambos.
- **Tendencia**: el baseline no puntúa nada — su CUSUM lee la
  rampa como salida de régimen y se abstiene 12/12, que es su
  contrato declarado (no extrapolar fuera de régimen), no un
  error de predicción. El doble sí predice (MAE 2,525). Son
  comportamientos distintos, no una victoria limpia.
- **Deriva**: el salto del paso 30 se puntúa contra ambos
  (ninguno lo ve venir). Después, el baseline se abstiene en
  las 5 oportunidades restantes (detecta y calla); el doble se
  abstiene solo en la inmediata y luego sigue prediciendo con
  la media de deltas contaminada por el salto durante ~8 pasos.
  Para anomalías, el baseline es más seguro hoy.
- **Agregado**: MAE prácticamente empatado (5,365 doble frente
  a 5,404 baseline; razón 0,99). Ojo: el agregado mezcla
  regímenes con distinta cobertura (el baseline no predice en
  tendencia); por eso el criterio de adopción exige mejora
  agregada suficiente Y pares sobrados, no solo este empate.

Latencia p95 medida (esta corrida CLI): baseline 648 ns
(media 628, máx 1194), doble 1308 ns (media 1287, máx 2019).
El doble cuesta ~2× el baseline, pero ambos están órdenes de
magnitud por debajo del umbral de adopción (50 ms): la latencia
no es el bloqueo; lo son los pares, la mejora y la VRAM.

## Criterio de adopción (falsable, con números)

Un modelo del mundo real (JEPA u otro) podrá sustituir o
acompañar al baseline solo si, medido con este mismo arnés
sobre el corpus por sesiones **ampliado a campo**, cumple a la
vez (`AdoptionCriterion::default`, chequeos independientes):

| Chequeo | Umbral | Doble hoy | ¿Pasa? |
|---|---|---|---|
| Pares archivados del candidato | ≥ 200 | 35 | No (`pares_insuficientes`) |
| MAE candidato/baseline | ≤ 0,80× (≥20 % de mejora) | 0,99× (5,365/5,404) | No (`mae_sin_mejora_suficiente`) |
| Cobertura del intervalo (~95 %) | banda [900, 1000] ‰ | 971 ‰ | Sí |
| Latencia p95 de pronóstico | ≤ 50 ms | 1308 ns | Sí |
| VRAM declarada | ≤ 4 GiB, medida | sin modelo: `NOT_RUN` | No (`vram_not_run`) |
| Falsos positivos en estacionaria | ≤ 5 % (50 ‰) | 0 ‰ (0/12) | Sí |

Veredicto del doble: `adoptable:false`, fallos
[`pares_insuficientes`, `mae_sin_mejora_suficiente`,
`vram_not_run`]. El test
`criterio_de_adopcion_falla_con_el_doble_y_pasa_con_un_candidato_medido`
prueba el otro sentido con un candidato sintético que cumple
cada número (300 pares, MAE 7,0 frente a 10,0, cobertura 940 ‰,
p95 1 ms, VRAM 1 GiB, FP 10 ‰): `adoptable:true`. Sin VRAM
medida, ese mismo candidato cae a `vram_not_run`: NOT_RUN nunca
aprueba.

**Decisión (AC3): descartar la adopción de cualquier modelo
real en este incremento.** Se mantiene el baseline EWMA/CUSUM
como único predictor real. El doble `jepa-double` permanece
como arnés de comparativa opcional (`begira predict --jepa`),
etiquetado, sin tocar el camino por defecto. Reabrir la
decisión exige un modelo real que supere la tabla anterior con
pares de campo, no con fixtures.

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm` (disco `/tmp` al 100%) y
`CARGO_TARGET_DIR=$PWD/target-beg135` (target fresco propio,
retirado antes del commit de código). Perfil ligero
`--no-default-features` en las corridas Rust.

```
cargo test --locked --no-default-features --bin begira -- predict:: --nocapture
# 21 passed; 0 failed (BEG135-DOBLE/BASE por sesion; BEG135-POOL mae 5.365/5.404, fallos=[pares_insuficientes, mae_sin_mejora_suficiente, vram_not_run])
cargo test --locked --no-default-features --bin begira -- predict:: ontology:: pressure:: situation:: correlation:: decision:: garantias::
# 108 passed; 0 failed (corrida conjunta)
cargo test --locked --no-default-features
# 653 passed en unitarias + suites de integracion, 0 fallos
begira predict --jepa # comparativa por sesiones + pooled + latencia + adopcion:false + wayland_gate; exit 0
begira predict        # sonda BEG-134 sin cambios; exit 0
begira predict --help # uso por stderr; exit 2
node lab/042-puertas/generar-contratos.mjs --check        # contratos.md al dia (sin regenerar)
node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro   # puro: estado=ok 53/53, 0 fallidas, 0 bloqueadas
node lab/042-puertas/run-puertas.mjs --comprobar-unidades # seleccion, evaluacion y ejecucion cuadran
rustfmt --edition 2021 --check src/predict.rs             # limpio (el resto del crate ya no lo estaba antes de este cambio)
```

Sin warnings nuevos en los ficheros tocados (los de la
compilación son previos en `guide.rs`, `pressure.rs`,
`tabhost.rs`, `mcp.rs`, `pipelinek.rs`, `wayland.rs`).

## Límites declarados

- **Sin modelo real**: ningún encoder JEPA ni runtime se
  descargó, instaló ni ejecutó; el lado real es `NOT_RUN` por
  componente (inferencia y VRAM) en sonda, tests y tablas. La
  VRAM de un modelo real futuro es requisito del criterio de
  adopción, no una medición de esta tarea.
- **Corpus fixture, no campo**: las tres sesiones son series
  deterministas declaradas del arnés (36 pasos cada una), no
  presión/latencia ni frames reales de una sesión viva. Los
  200 pares que exige el criterio requieren rodaje en vivo
  futuro; aquí solo se ejercitan el libro y la comparación.
- **El doble no es ambiente/jerárquico**: «modelo del mundo»
  aquí es solo la forma del contrato (historia → estado
  futuro con incertidumbre) ocupada por una regla de
  tendencia. Nada de latentes aprendidos, planificación ni
  rollouts; y aunque los hubiera, predecir seguiría sin ser
  decidir (esa frontera es de Jev/System One, BEG-127).
- **Deriva del doble tras el salto**: la guardia abstiene un
  paso, pero la ventana de 8 deltas conserva el salto y la
  media sigue contaminada ~8 pasos (MAE de deriva 11,603 con
  n=11). El baseline, al revés, calla hasta que la ventana
  rote. Ninguno de los dos afirma «detectar anomalías» en
  general: solo se midieron estas abstenciones.
- **Wayland sin stream real**: el gate se ejercita con
  `FrameSample` sintéticos; la captura PipeWire consentida de
  campo sigue siendo el límite declarado de BEG-130. El delta
  alimentado (`bytes_delta_est`) es una entrada de estado
  posible, no una serie conectada a ningún consumidor vivo.
- No corrido (declarado, no PASS): perfil completo con
  wasmtime (`--locked` por defecto). El código nuevo no
  depende de features y la suite ligera completa sí corrió.
