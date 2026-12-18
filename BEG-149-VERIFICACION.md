# BEG-149 — Verificación: JEPA real opcional y comparativa falsable

Base `0b1ddc2`, rama `feat/beg-149-jepa-real`, commit de
código `0273123`; este documento va en el commit siguiente.
Sin push y sin tocar `begira-home` ni otros worktrees.

Qué se construyó (solo `src/predict.rs`, sobre el contrato
de BEG-134 y el criterio de BEG-135; `main.rs`,
`ontology.rs`, `pressure.rs` y `wayland.rs` no se tocan).
El predictor estadístico EWMA/CUSUM sigue siendo el único
proveedor real por defecto; JEPA es capacidad opcional e
intercambiable tras el mismo sobre [`Predictor`], como fijó
BEG-134. Ninguna salida presenta al doble
`jepa-double@v1` como JEPA real.

- **Disponibilidad real comprobada sin descargar nada**:
  [`detect_real_jepa_model`] declara un modelo real solo
  cuando una ruta anunciada por el entorno
  (`BEGIRA_JEPA_MODEL`, luego `BEGIRA_JEPA_MODEL_PATH`)
  existe en el disco local. Sin ruta, con ruta vacía o con
  ruta inexistente, el estado es `NOT_RUN`. Nunca crea,
  descarga, instala ni escanea artefacto alguno.
- **Identidad real reservada sin base registrada**:
  `jepa-real` tentativamente ocuparía
  `predict.jepa-real@v1`, pero sin modelo medido esa base
  no se registra y el motor descarta contado a cualquier
  proveedor que la declare (fail-closed probado en test).
- **Comparativa genérica ejecutable contra un proveedor
  real cuando exista** ([`compare_with_candidate`]):
  baseline EWMA/CUSUM como línea base real y cualquier
  candidato —el doble etiquetado o un modelo real futuro
  con base registrada y VRAM medida— por el mismo arnés de
  sesiones de BEG-135, con el mismo criterio falsable
  ([`evaluate_adoption`]: ≥200 pares, MAE ≤0,80×, cobertura
  en banda, p95 ≤50 ms, VRAM ≤4 GiB medida, falsos
  positivos ≤5 %).
- **Veredicto por sesión** ([`compare_sessions`],
  [`SessionWinner`]): declara en cada sesión si manda el
  baseline, si manda el candidato, si empatan, o si uno se
  abstuvo y el otro predijo (sin comparar MAE entre
  regimenes con distinta cobertura).
- **Conclusión falsable** ([`comparison_conclusion`]):
  adoptar solo si el criterio aprueba Y el candidato es
  real declarado. Empate, derrota, `NOT_RUN`, pares
  insuficientes o candidato no real mantienen al baseline
  como único real. El doble nunca se adopta como real,
  aunque sus números pasaran.

## Comprobación de disponibilidad en esta máquina

Ejecutado en este entorno antes de implementar, sin
descargar ni instalar nada:

```
printenv | grep -i jepa
# (ninguna variable de entorno JEPA)
ls ~/.cache/begira ~/.cache/huggingface ~/models
# AUSENTE en los tres casos
ls ~/.local/share/begira
# findings (sin modelos)
find src lab -maxdepth 4 -iname "*jepa*" -o -name "*.onnx" \
     -o -name "*.safetensors" -o -name "*.pt" -o -name "*.pth"
# (sin resultados)
grep -i -E "torch|onnx|tensorflow|ndarray|candle|jepa" Cargo.toml
# (sin dependencias de ML en Cargo.toml)
```

Resultado: **no hay ningún modelo JEPA real usable en esta
máquina**. `detect_real_jepa_model` lo declara igual en
tests y en CLI: `available:false`, `status:"NOT_RUN"`,
`source:"not_configured"`, `path:null`
(`BEG149-DISPONIBILIDAD ... conclusion=keep_baseline_sole_real`).
NOT_RUN no se contó como PASS en ningún chequeo.

## Veredicto por criterio

| Criterio | Resultado | Evidencia |
|---|---|---|
| AC1 (con modelo real, comparativa con el criterio de BEG-135; sin modelo, JEPA NOT_RUN y manda EWMA/CUSUM) | Cumple con NOT_RUN declarado | Sin modelo en la máquina (comprobación arriba): la sonda declara `real_jepa:"NOT_RUN"` y `availability.status:"NOT_RUN"`. Con modelo, el camino ejecutable es [`compare_with_candidate`] con el mismo [`evaluate_adoption`]; probado con proveedor registrado (baseline contra sí mismo: pares, pooled y veredictos calculados por el arnés, `BEG149-GENERICO`) |
| AC2 (dónde gana y dónde pierde cada uno; empate o derrota mantiene al estadístico) | Cumple | Tabla por sesión abajo: baseline gana en estacionaria, se abstiene declarado en tendencia mientras el doble predice, y pierde en MAE de deriva; el agregado no supera el umbral (ratio 0,993 > 0,80) y la conclusión en código es `keep_baseline_sole_real`. El empate también mantiene: test del camino genérico (mismo MAE pooled ⇒ no adoptable por `mae_sin_mejora_suficiente`) y reglas puras `session_winner`/`comparison_conclusion` en ambos sentidos |
| AC3 (el producto funciona igual sin JEPA) | Cumple | `begira predict` sin banderas emite la sonda intacta de BEG-134 (mismas claves; `ewma-cusum@v1`, deriva `drift_detected`, obsoleta `discarded_stale`; exit 0). `main.rs` no se tocó: `--jepa` solo ganó campos aditivos |
| DoD1 (evidencia atribuida; NOT_RUN ≠ PASS) | Cumple en el presupuesto fijado | Comandos y recuentos abajo, sobre `0273123`. El lado real es NOT_RUN por componente en sonda, disponibilidad y VRAM; ningún chequeo lo contó como aprobado |
| DoD2 (pruebas proporcionales; coste y límites) | Cumple | 24/24 `predict::` (3 nuevos BEG-149 con coste impreso: ratios MAE y p95 por proveedor) + puerta pura 53/53. Coste: +585/−20 líneas en 1 fichero, sin deps nuevas |
| DoD3 (contrato público en cabecera; destino autorizado; sin push) | Cumple | Párrafo BEG-149 en la cabecera de `predict.rs` (disponibilidad por entorno, identidad real sin base, comparativa genérica, conclusión ante empate/derrota/NOT_RUN, núcleo sin JEPA). Solo `src/predict.rs` en el commit de código |

## Comparativa medida dónde gana y dónde pierde cada uno

Mismo corpus determinista por sesiones de BEG-135 (24
pasos de historia + 12 pronosticados a un paso, motor
fresco por sesión y proveedor), medido en esta corrida
(`BEG149-SESION`/`BEG149-POOL` y `begira predict --jepa`):

| Sesión | Ganador declarado | Baseline n / MAE / abstenciones | Doble n / MAE / abstenciones |
|---|---|---|---|
| estacionaria | `baseline` | 12 / 1,415 / 0 | 12 / 2,487 / 0 |
| tendencia | `baseline_abstains` | 0 / — / 12 | 12 / 2,525 / 0 |
| deriva (+80 en el paso 30) | `candidate` | 7 / 12,244 / 5 | 11 / 11,603 / 1 |
| agregado (pooled) | — | 19 / 5,404 | 35 / 5,365 |

Lectura honesta:

- **Estacionaria**: gana el baseline donde ambos predicen
  (MAE 1,415 frente a 2,487). Extrapolar deltas recientes
  solo añade ruido sin tendencia.
- **Tendencia**: el baseline se abstiene 12/12 — su CUSUM
  lee la rampa como salida de régimen, que es su contrato
  declarado, no un error de predicción — y el doble sí
  predice. Se declara `baseline_abstains`, no una victoria
  de MAE: no hay pares comunes que comparar.
- **Deriva**: tras el salto, el doble puntúa con menor MAE
  agregado de la sesión (11,603 frente a 12,244) pero
  sigue prediciendo con la ventana de deltas contaminada
  por el salto mientras el baseline se abstiene en las 5
  oportunidades restantes. Para anomalías, el baseline es
  más seguro hoy (misma lectura que BEG-135).
- **Agregado**: ratio MAE candidato/baseline `0,993`
  (`mae_ratio` en el JSON), lejos del ≤0,80 exigido. El
  agregado mezcla regimenes con distinta cobertura; por
  eso el criterio exige además pares y VRAM medidas.

Latencia p95 de esta corrida de tests (200 llamadas
directas por proveedor): baseline 650 ns, doble 1.351 ns.
Ambos quedan órdenes de magnitud por debajo del umbral de
50 ms: la latencia no es el bloqueo; lo son los pares, la
mejora y la VRAM.

## Criterio falsable frente al doble (y conclusión)

| Chequeo | Umbral | Doble hoy | ¿Pasa? |
|---|---|---|---|
| Pares archivados del candidato | ≥ 200 | 35 | No (`pares_insuficientes`) |
| MAE candidato/baseline | ≤ 0,80× | 0,993× (5,365/5,404) | No (`mae_sin_mejora_suficiente`) |
| Cobertura del intervalo (~95 %) | banda [900, 1000] ‰ | 971 ‰ | Sí |
| Latencia p95 de pronóstico | ≤ 50 ms | 1.351 ns | Sí |
| VRAM declarada | ≤ 4 GiB, medida | sin modelo: `NOT_RUN` | No (`vram_not_run`) |
| Falsos positivos en estacionaria | ≤ 5 % (50 ‰) | 0 ‰ (0/12) | Sí |

Veredicto del doble: `adoptable:false`, fallos
[`pares_insuficientes`, `mae_sin_mejora_suficiente`,
`vram_not_run`]; el otro sentido sigue probado desde
BEG-135 (un candidato hipotético que cumpla cada número
sí sería adoptable por `evaluate_adoption`), y la
conclusión añade el candado de realidad:
`comparison_conclusion` solo adopta con adoptable Y real.

**Conclusión: JEPA descartado por ahora.** No hay modelo
real en esta máquina (`NOT_RUN`) y, evaluado el doble como
lo que es, no supera el criterio falsable. El baseline
EWMA/CUSUM queda como único predictor real; el doble
permanece como arnés opcional etiquetado tras `--jepa`, y
un modelo real futuro entrará por
[`compare_with_candidate`] cuando exista artefacto
declarado, base registrada y VRAM medida que superen la
tabla anterior — con pares de campo, no con fixtures.

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm/beg149` y
`CARGO_TARGET_DIR=$PWD/target-beg149` (target fresco
propio, retirado tras verificar). Perfil ligero
`--no-default-features` en las corridas Rust.

```
TMPDIR=/dev/shm/beg149 CARGO_TARGET_DIR=$PWD/target-beg149 \
  cargo test --locked --no-default-features --bin begira -- predict:: --nocapture
# 24 passed; 0 failed (BEG149-SESION/POOL/GENERICO/DISPONIBILIDAD impresos;
# BEG149-POOL mae_ratio=0.993 conclusion=keep_baseline_sole_real)
node lab/042-puertas/run-puertas.mjs --nivel puro
# niveles.puro.estado=ok 53 aprobadas, 0 fallidas, 0 bloqueadas
# (ultima-corrida.json de esta corrida; el registro de
#  corridas se restauró antes del commit: no es entrega)
begira predict --jepa # exit 0: double:true real:false real_jepa:"NOT_RUN",
# availability NOT_RUN/not_configured, session_comparisons con ganador por
# sesion, conclusion keep_baseline_sole_real, mae_ratio 0.993
begira predict        # sonda BEG-134 intacta; exit 0
rustfmt --edition 2021 --check src/predict.rs  # limpio
```

Sin warnings nuevos en `predict.rs` (los de la compilación
son previos en otros módulos, como en BEG-135).

## Límites declarados

- **Sin modelo real**: ningún encoder JEPA ni runtime se
  descargó, instaló ni ejecutó; la comprobación se limitó
  a variables de entorno, rutas candidatas declaradas en
  esta verificación y artefactos del propio worktree. La
  disponibilidad por código solo detecta la ruta anunciada
  por el entorno: un artefacto presente en esa ruta
  declararía disponibilidad, pero la adopción seguiría
  exigiendo proveedor tras el contrato, base registrada,
  VRAM medida y el criterio falsable completo.
- **Corpus fixture, no campo**: las tres sesiones son las
  series deterministas del arnés de BEG-135 (36 pasos),
  no presión/latencia vivas. Los 200 pares del criterio
  requieren rodaje en vivo futuro; el empate genérico se
  probó con el baseline contra sí mismo (mismo proveedor
  registrado por ambos lados), no con un modelo real.
- **El doble no es JEPA**: «modelo del mundo» sigue
  siendo solo la forma del contrato ocupada por una regla
  de tendencia amortiguada (BEG-135). Su ventana de deltas
  conserva el salto ~8 pasos tras una deriva; el baseline
  calla hasta que la ventana rote.
- **Disponibilidad declarada, no descubierta**: si un
  modelo existiera en la máquina sin anunciarse por
  `BEGIRA_JEPA_MODEL`/`BEGIRA_JEPA_MODEL_PATH`, esta
  detección no lo encontraría por diseño (sin escaneo
  silencioso). La verificación manual de arriba acota ese
  hueco para esta máquina y esta tarea.
- No corrido (declarado, no PASS): suite completa del
  crate más allá de `predict::`, perfil completo con
  wasmtime (`--locked` por defecto) y cualquier modelo
  real. El código nuevo no depende de features; la puerta
  pura y las sondas CLI sí corrieron.
