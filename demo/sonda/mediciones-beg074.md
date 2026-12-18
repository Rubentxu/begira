# BEG-074 — Medidas de la observación temporal en navegador

Seguimiento de BEG-032. Objetivo: probar la observación temporal en el
navegador **sin recompilar la aplicación observada**: la sonda se aplica
sobre la instancia ya abierta, se elige **uno de dos objetos**, dura
**10 s**, la pausa y el vencimiento detienen la entrega de verdad y la
pérdida durante la pausa se hace visible sin bloquear los cálculos.

## Hueco reproducido antes del cambio

Sobre el código de partida (base `b2e915c`) se comprobó que faltaba todo
el recorrido vivo:

- `index.html` ejecutaba una pasada única al cargar (instanciar, medir
  sobrecarga, volcar resumen): **0 botones y 0 selectores**. Cambiar de
  objeto o de ventana exigía recargar la página.
- Los exports WASM eran solo `sonda_measure_pass`, `sonda_run_all`,
  `sonda_summary_ptr/len`: la `Probe` se creaba y moría dentro de cada
  pasada en Rust; desde JS no se podía activar, pausar ni leerla sobre
  la instancia abierta.
- La pausa solo hacía silencio: los intentos de emisión durante la
  pausa **no se contaban**. La pérdida era invisible.
- El vencimiento existía como lógica de reloj lógico, pero ninguna
  sesión viva lo conectaba al reloj real del navegador.

## Qué se añadió (solo `demo/sonda`, sin protocolo universal)

- `Probe.paused_missed`: cuenta los intentos del objeto seleccionado
  mientras está en pausa. La geometría se calcula antes; contar la
  pérdida nunca bloquea el cálculo (AC#2).
- `Session` viva: mide **ambos** objetos en cada `app_tick` haya sonda
  o no (la aplicación no se detiene nunca); la sonda entrega eventos
  solo del objeto elegido (`app-obj-A` / `app-obj-B`), solo activa y
  dentro del plazo de 10 s del reloj del anfitrión.
- Exports WASM nuevos sobre la **misma instancia**: `sonda_session_new`,
  `sonda_activate(idx, now_ms, ttl_ms)`, `sonda_pause`,
  `sonda_resume(now_ms)`, `sonda_deactivate`, `sonda_app_tick(now_ms)`,
  `sonda_state/emitted/dropped/paused_missed/app_ticks/queued` y
  `sonda_drain_json` (+ ptr/len).
- `index.html` interactiva: elegir objeto, «Observar 10 s», Pausar,
  Reanudar, Detener; contadores en vivo; la instancia se abre una vez.
- `verify_beg074.py`: arnés Playwright/Chromium local (mismo patrón del
  laboratorio 026, `/tmp/beg026-pw-browsers`, sin instalar nada).

## Método (calentamiento distinguido de medición)

1. **Calentamiento descartado (declarado, no es medición):** 3 pasadas
   completas `sonda_measure_pass` antes de temporizar, más una
   activación de la sesión recortada a mano a los 1,5 s.
2. **Medición:** por objeto, una ventana completa de 10 s sobre la
   instancia abierta (sin recargar): entrega → pausa real de 1,6 s →
   reanudar → vencimiento real. Las ventanas usan **deltas** de
   contadores sobre el baseline posterior al calentamiento.
3. **Costes:** pasada completa de la matriz (6.561 pares) con reloj
   real, 20 repeticiones tras calentamiento; tick de la aplicación
   (medida de ambos objetos) en tandas de 2.000, mediana de 5;
   `performance.memory.usedJSHeapSize` al inicio y fin de ventana.
4. **Misma instancia:** token en memoria de la página + una sola
   navegación (`PerformanceNavigationTiming`) durante ambas ventanas.

Comandos:

```sh
cd demo/sonda
CARGO_TARGET_DIR=$PWD/target cargo test --quiet   # 4 tests (incl. sesión BEG-074)
sh build-wasm.sh
PLAYWRIGHT_BROWSERS_PATH=/tmp/beg026-pw-browsers python3 verify_beg074.py
# Veredicto y medidas crudas: mediciones-beg074.json (este informe las resume)
```

## Resultados (Chromium local, este equipo, ejecución BEG-074)

Resumen de página: `verdict=PASS`, `matrix_pairs=6561 identical=6561`,
`foreign_events=0`, `paused_missed=2` en el escenario nativo/lógico,
`queue_drops=136` con cola llena (capacidad 64).

### Ventana de 10 s por objeto (instancia abierta, sin recarga)

| Objeto | Entregados | Perdidos en pausa | Aj. | Último evento | Vencimiento detectado |
|---|---|---|---|---|---|
| app-obj-A | 164 | 35 | 0 | +9.965 ms | +10.093 ms |
| app-obj-B | 165 | 35 | 0 | +9.982 ms | +10.094 ms |

- En pausa: `emitted` congelado (0 muestras nuevas en 1,6 s),
  `app_ticks` avanzando (la app sigue calculando) y `paused_missed`
  creciendo (55→87 ticks y 3→35 perdidos en A; 276→308 y 39→71 en B):
  la pérdida se ve, no se esconde, y nada bloquea el cálculo.
- Tras vencer: estado `INACTIVA`, cero entregas nuevas y la app sigue
  midiendo (p. ej. A: `app_ticks` 239→253 en 0,7 s con `emitted` fijo).
- Geometría: idéntica en los **6.561 pares** con y sin observación
  (matriz ejecutada en el navegador por la propia página).

### Coste con y sin observación (medido)

|concepto|Sin sonda|Con sonda|Sobre coste|
|---|---|---|---|
|Pasada matriz 6.561|0,875 ms|0,940 ms|+7,43 %|
|Tick de la app (2 objetos)|0,00085 ms|0,00090 ms|+5,88 %|
|Heap JS en ventana|10.000.000 B|10.000.000 B|0 B (delta)|
|Llenado de cola (lógico)|—|64 emitidos / 136 perdidos|sin bloqueo|

La sobrecarga porcentual en una pasada tan corta (sub-milisegundo)
vibra entre ejecuciones (12,50 % en una primera corrida, 7,43 % en la
registrada): se declara el rango, no una cifra única. El heap que
reporta Chromium headless va cuantizado a 10 MB en esta pupila: el
delta 0 B significa «bajo esa resolución», no ausencia física de coste.

Verificación completa: **32/32 comprobaciones PASS** en
`mediciones-beg074.json` (ambos_objetos, pausa, vencimiento, 6.561,
misma_instancia, coste).

## Límites declarados

- Sin protocolo universal de instrumentación: exports explícitos de
  esta demo, sin red y sin transporte fuera de la página.
- Dos objetos sintéticos de la propia sonda (como en BEG-032), no una
  aplicación externa: se prueba el mecanismo temporal, no fidelidad
  tipográfica.
- El reloj de 10 s es el del navegador (`performance.now()` vía JS);
  el cuanto de tick de la app es el intervalo de 50 ms de la página.
- `sonda.wasm` no se versiona (ya estaba en `.gitignore`): se
  reconstruye con `build-wasm.sh`.
