# BEG-134 — Verificación: predictor intercambiable EWMA/CUSUM

Base `0d00b8e`, rama `fix/beg-134-predictor`, commit de código
`23e2b32`; este documento va en el commit siguiente. Sin push y
sin tocar `begira-home`.

Qué se construyó (`src/predict.rs`, módulo nuevo de 1518 líneas
con tests; cableado en `src/main.rs` como subcomando
`begira predict`; base e inventario en `src/ontology.rs`; fila
en `RETENCIONES.md`; entrada `src/predict.rs` en
`lab/042-puertas/mapa-impacto.json`). `pressure.rs` y
`correlation.rs` no se tocan: se consumen como materia prima
(medias del snapshot de presión vía `observe_pressure`) y como
patrón de correlación por identidad/revisión.

- **Contrato `Predictor` agnóstico**: una petición
  (`PredictionRequest`: serie, clase, entidad, `data_revision`,
  horizonte en pasos, `issued_at_ms` monotónico) entra a
  `PredictorEngine::forecast`, que llama UNA vez al proveedor
  con la historia acotada de la serie. El proveedor devuelve
  borrador con intervalo o abstención tipada. El baseline
  EWMA/CUSUM (`predict.ewma-cusum@v1`, registrado) es el
  proveedor real de esta tarea; un modelo del mundo (JEPA,
  BEG-135) ocuparía el mismo sobre sin cambiar consumidores.
  Un doble de prueba de media constante predice por el mismo
  sobre en los tests (`contrato_intercambiable_tras_el_mismo_sobre`).
- **Salida siempre deducida con horizonte y revisión**:
  `Prediction` lleva nivel `deduced`, base `Rule`
  `predict.<predictor>@v<version>`, `revision` de entrada,
  `horizon_steps`, `target_step`, valor e intervalo
  (`sigma * sqrt(horizonte)`, ±1,96·sigma al ~95 % declarado).
  Su JSON declara `verified:false` y `evidence:false`;
  forzar `Verified` o base de evidencia falla `validate()`
  (`nivel_no_deducido` / `base_no_corresponde`). Jamás
  `verified`: predecir no comprueba (patrón BEG-127).
- **Deriva ⇒ abstención**: CUSUM bilateral estandarizado
  (referencia = primera mitad, `k=0,5`, `h=5,0`) sobre la
  ventana monitorizada. Fuera de régimen,
  historia insuficiente (<8) u horizonte >100 pasos: abstención
  declarada contada por motivo, sin pendiente archivado y
  sin extrapolar.
- **Revisión vieja descartada**: `data_revision` distinta de
  la cabeza de la serie ⇒ `DiscardedStale` contado
  (`stale_forecasts`, patrón BEG-127); muestras con revisión
  regresada ⇒ `stale_samples`. Proveedor sin base registrada
  ⇒ descarte contado antes de llamarle.
- **Error medido y archivado**: cada predicción queda
  pendiente hasta su `target_step`; `observe` la puntúa
  (error con signo, absoluto, dentro/fuera del intervalo) y
  el par queda en el libro (≤1024, rotación contada).
  `ScoreMetrics` (MAE/RMSE/sesgo/cobertura) se calcula solo
  sobre pares archivados; sin pares, `n=0` declarado.
  Observar sin pendiente no fabrica score.
- **Materia prima BEG-031/125**: vocabulario cerrado
  `SeriesKind` (espera origen, evaluación, extremo a extremo,
  pendientes, bytes) y `observe_pressure` que vuelca las
  medias del `PressureSnapshot` sin inventar ceros sin
  muestras. Memoria acotada con rotación contada en
  `PredictCounters`; sin disco, sin red, sin deps nuevas.

## Veredicto por criterio

| Criterio | Resultado | Evidencia |
|---|---|---|
| AC1 (comparar predicción con observación posterior) | Cumple | `estacionaria_predice_y_el_error_queda_archivado`: predicción 99,985 (intervalo [96,894; 103,077]) a paso 24, observación posterior 101,000 → par archivado con error +1,015, `inside_interval:true`, MAE=RMSE=sesgo=1,015 con n=1 en `ScoreMetrics`. Sin observación no hay métrica (`n=0`); ver tabla medida abajo |
| AC2 (detectar deriva y abstenerse) | Cumple | `deriva_detectada_abstiene_sin_extrapolar`: serie con salto +80 tras el paso 12 → `Abstained{DriftDetected}`, cero pendientes, `abstained_drift=1`. También abstienen historia insuficiente y horizonte >100 (`historia_insuficiente_y_horizonte_lejano_abstienen`) |
| AC3 (no etiquetar predicción como evidencia) | Cumple | `salida_siempre_deducida_jamas_verificada_ni_evidencia`: nivel siempre `deduced`, base `Rule` registrada `predict.ewma-cusum@v1`, JSON con `verified:false`/`evidence:false`, entrada exportada leída `deduced`; forzar nivel o base falla cerrado. Toda salida lleva `revision` y `horizon_steps` |
| Revisión vieja descartada (extra del paquete) | Cumple | `revision_vieja_se_descarta_y_la_vigente_aplica`: revisión 6 con cabeza 7 ⇒ `DiscardedStale` contado; la vigente aplica. Muestras regresadas fallan (`muestras_fuera_de_orden...`) |
| DoD1 (evidencia atribuida; NOT_RUN ≠ PASS) | Cumple en el presupuesto fijado | Comandos y recuentos abajo, sobre `23e2b32`. No corrido (declarado): perfil completo con wasmtime; predicción sobre series de campo reales (las series de la sonda son fixtures declarados con ruido patrón). JEPA/world-model real: **NOT_RUN** (BEG-135), sin fingir |
| DoD2 (pruebas proporcionales y regresiones; coste y límites) | Cumple | 14/14 `predict::` nuevos + 101/101 con vecinos + suite ligera completa sin fallos (646 unitarias + integración) + puerta pura 53/53 + `--comprobar-unidades`. Coste: módulo de 1518 líneas con tests, sin deps nuevas |
| DoD3 (contrato público documentado; destino autorizado; sin push) | Cumple | Cabecera de `predict.rs`, base e inventario en `ontology.rs` (48 adaptadores), `RETENCIONES.md`, mapa de impacto y subcomando `begira predict`. `docs/contratos.md` no requiere regeneración: `--check` en verde sin tocar `tabhost.rs`/`jsonwire.rs`/`wit/` |

## Tabla predicción-vs-observación medida

Medida en este proceso por la sonda (`begira predict` y test
`sonda_declara_prediccion_deriva_y_obsoleta`; serie fixture
declarado: base 100 ms con ruido patrón en [−2, +2], 24 pasos,
revisión 1, horizonte 1):

| Predicción (deducida) | Observación posterior | Error | ¿Dentro del intervalo? |
|---|---|---|---|
| 99,985 ms, intervalo [96,894; 103,077], sigma 1,577, CUSUM máx 1,043, 24 muestras, revisión 1, objetivo paso 24 | 101,000 ms (paso 24, revisión 2) | +1,015 ms (abs 1,015) | sí |

Agregados archivados sobre ese único par: n=1, MAE 1,015,
RMSE 1,015, sesgo +1,015, cobertura 1000 ‰. Lectura honesta:
es UN par de un fixture declarado para ejercitar el libro;
no afirma calidad de campo ni del baseline en general. La
misma sonda declara la serie con salto +80 como
`abstained/drift_detected` (sin predicción) y la petición
sobre revisión 1 con cabeza 2 como `discarded_stale`.

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm` (disco `/tmp` al 100%) y
`CARGO_TARGET_DIR=$PWD/target-beg134` (target fresco propio,
retirado antes del commit de código). Perfil ligero
`--no-default-features` en las corridas Rust.

```
cargo test --locked --no-default-features --bin begira -- predict:: --nocapture
# 14 passed; 0 failed (BEG134-ESTACIONARIA value=99.985 observed=101.000 error=1.015 mae=1.015)
cargo test --locked --no-default-features --bin begira -- predict:: ontology:: pressure:: situation:: correlation:: decision:: garantias::
# 101 passed; 0 failed (corrida conjunta)
cargo test --locked --no-default-features
# 646 passed en unitarias + suites de integración, 0 fallos
begira predict        # predicción estacionaria puntuada; deriva abstained; obsoleta discarded_stale; exit 0
begira predict --help # uso por stderr; exit 2
node lab/042-puertas/generar-contratos.mjs --check        # contratos.md al día (sin regenerar)
node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro   # puro: estado=ok 53/53, 0 fallidas, 0 bloqueadas
node lab/042-puertas/run-puertas.mjs --comprobar-unidades # selección, evaluación y ejecución cuadran
rustfmt --edition 2021 --check src/predict.rs             # limpio
```

Sin warnings nuevos en los ficheros tocados (los de la
compilación son previos en `guide.rs`, `pressure.rs`,
`tabhost.rs`, `mcp.rs`, `pipelinek.rs`, `wayland.rs`).

## Límites declarados

- **Sin modelo del mundo**: JEPA u otro predictor aprendido
  es BEG-135 y queda NOT_RUN aquí; el contrato lo admite por
  diseño (mismo sobre, otra fila de registro por identidad y
  versión), pero ningún modelo real se ejecutó ni se midió.
- **Sin series de campo**: la sonda y los tests usan fixtures
  deterministas declarados (ruido patrón, salto de deriva
  sintético), no presión/latencia reales de una sesión viva.
  Cablear el motor al supervisor (alimentar `observe` desde
  el libro BEG-031/BEG-125 en vivo y exponer predicciones por
  socket) queda fuera de este incremento, como en BEG-127.
- **Baseline plano**: el pronóstico es el nivel EWMA sin
  extrapolación de tendencia; lo que crece con el horizonte
  es la incertidumbre (`sigma·sqrt(h)`), no una trayectoria.
  La referencia CUSUM es la primera mitad fija de la ventana
  entregada (≤128 muestras): un régimen nuevo sostenido se
  volverá referencia solo cuando la ventana rote.
- **Error de un par**: la tabla medida archiva n=1; MAE/RMSE
  de campo exigen acumular pares en vivo, no se afirmaron.
- No corrido (declarado, no PASS): perfil completo con
  wasmtime (`--locked` por defecto). El módulo nuevo no
  depende de features y la suite ligera completa sí corrió.
