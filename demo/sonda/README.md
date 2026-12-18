# BEG-032 — Sonda de geometría en una aplicación Rust/WASM propia

Demostración **aditiva** (no toca el núcleo de Begira ni NextDraw): un
mini-motor de medida de texto/cajas sintético y determinista con objetos
identificables, y un **productor de eventos de geometría** («sonda») que
anuncia medida y caja de un objeto seleccionado durante un plazo.

> Una captura no revela qué medida tomó el motor antes de recortar. Aquí
> esa evidencia previa —medida y caja— llega como evento, solo unos
> segundos y solo del objeto elegido.

## Contrato de eventos: `begira.sonda.geometry/1`

Cada evento lleva `contract: "begira.sonda.geometry/1"` y los campos
`seq`, `object_id`, `measured_width`, `measured_height`,
`box_{x,y,w,h}`, `container_width`, `clipped` y `tick`.
**Nunca contiene el texto medido** (ni por tipo ni por valor: lo cubre
una comprobación con un texto centinela).

## Modelo de activación, plazo y cola

- Estados: `Idle → Active{object, expires_at} ⇄ Paused`.
- `activate(object_id, now_tick, ttl_ticks)`: selección en caliente de
  **un** objeto, sin recargar la instancia (AC#1). Plazo por defecto:
  10 s (`DEFAULT_TTL_TICKS = 10_000` ticks de ms; el anfitrión aporta el
  reloj: `performance.now()` en navegador, `Instant` en nativo).
- `pause()` cesa la emisión conservando selección y vencimiento;
  `resume(now)` reanuda solo si el plazo sigue vivo (AC#2).
- Vencido el plazo, cesa la emisión aunque nadie pause (AC#2).
- Cola acotada de **64** eventos, no bloqueante: si se llena se cuenta
  `dropped` y el cálculo sigue sin esperar al consumidor (AC#2).
- La geometría se calcula **antes** de emitir y el evento es una copia:
  la observación no puede alterar el resultado (AC#3).

## Matriz sintética del DoD: exactamente 6.561 pares

Producto de cuatro ejes de 9 valores (9×9×9×9 = 6.561):

| Eje | Valores |
|---|---|
| caracteres | 0, 1, 2, 5, 10, 20, 40, 80, 160 |
| tamaño de fuente | 8, 10, 12, 14, 16, 20, 24, 32, 48 |
| objetos | `obj-0` … `obj-8` |
| ancho de contenedor | 0, 10, 25, 50, 100, 200, 400, 800, 1600 |

Cada celda es un **par**: misma entrada medida sin sonda y con sonda
activa sobre esa celda. Deben ser idénticas las 6.561 (AC#3).

Métrica sintética (no es una fuente real): ancho por carácter =
factor según clase (` ` 0.30; `ilj.,:;|` 0.28; `mwMW` 0.92; dígitos
0.58; mayúsculas 0.72; resto 0.56) × tamaño; alto = 1.25 × tamaño;
`clipped = medida > contenedor`.

Controles adicionales ejecutados: exclusión del segundo objeto (sonda
en `obj-A` ⇒ cero eventos de `obj-B`), pausa, vencimiento a los 10 s,
reanudar, pérdidas contadas con cola llena (200 intentos, capacidad
64 ⇒ 64 emitidos, 136 perdidos) y sobrecarga medida con/sin sonda
sobre la matriz (20 repeticiones tras calentamiento).

## Cómo compilar y ejecutar

```sh
cd demo/sonda
# Nativo (misma lógica + sobrecarga con reloj real): debe imprimir verdict=PASS
CARGO_TARGET_DIR=$PWD/../../target cargo run --release --quiet --bin sonda-matrix
CARGO_TARGET_DIR=$PWD/../../target cargo test --quiet   # 3 tests de la demo

# WASM propio (wasm32-unknown-unknown, sin dependencias)
sh build-wasm.sh
node run-node.mjs            # mismo .wasm fuera del navegador (sustitución declarada)
```

En navegador real (Chrome 159 por Flatpak) **sí se ejecutó**: la página
vuelca el resumen al DOM (`#result`) y `--dump-dom` lo recoge.
Comando exacto que pasó (la concesión `--filesystem` es necesaria:
sin ella el sandbox de Flatpak no ve la ruta y Chrome responde
`ERR_FILE_NOT_FOUND`; sin `--virtual-time-budget`, `--dump-dom`
captura la página antes de que termine el módulo asíncrono):

```sh
flatpak run --filesystem=/var/mnt/DiscoAgentic:ro com.google.Chrome \
  --headless=new --disable-gpu --no-sandbox --allow-file-access-from-files \
  --virtual-time-budget=8000 --dump-dom file:///.../demo/sonda/index.html
# Resultado observado: verdict=PASS, wasm_pass=1,
# checksum=160058825.280 (idéntico al nativo y a Node), runtime=browser
```

Advertencia de medición: con `--virtual-time-budget`,
`performance.now()` queda congelado y la sobrecarga en navegador sale
0,00 — es un artefacto del reloj virtual, no una medida. La
sobrecarga honesta es la medida con reloj real sobre el mismo
artefacto: **4,72 % en nativo** y **9,35 % en Node** (20 repeticiones
tras calentamiento, pasadas completas de la matriz). También se
contrastó el `.wasm` con wasmtime (`--invoke sonda_measure_pass` ⇒
mismo valor por pasada: 3479539.68 × 46 pasadas = checksum total).

## BEG-074 — Observar en vivo sin recompilar la aplicación

Seguimiento de BEG-032: la misma sonda, pero sobre la instancia **ya
abierta** en el navegador. `index.html` ahora es una instancia viva:
instancia el WASM una sola vez y desde la página eliges **uno de dos
objetos** (`app-obj-A`, `app-obj-B`), lo observas durante **10 s**
(reloj real: `performance.now()`), pausas y reanudas. La aplicación
observada mide ambos objetos cada 50 ms haya sonda o no: la sonda
nunca la recarga, la recompila ni la bloquea.

- `Session` (en `lib.rs`) + exports `sonda_session_new`,
  `sonda_activate`, `sonda_pause`, `sonda_resume`, `sonda_app_tick`,
  contadores (`sonda_emitted/dropped/paused_missed/app_ticks`) y
  `sonda_drain_json`: activación en caliente sobre la instancia abierta.
- **Pérdida visible:** durante la pausa, cada intento del objeto
  seleccionado suma `paused_missed` (contado y mostrado), sin emitir
  y sin bloquear el cálculo. Vencido el plazo, la entrega cesa en la
  misma instancia (estado `INACTIVA`) y la app sigue midiendo.
  (BEG-101) La caducidad también aplica en pausa:
  `sonda_pause(now_ms)` y `sonda_state(now_ms)` llevan el reloj del
  camino de espera, así una pausa sin entregas caduca en su plazo,
  las pérdidas dejan de crecer y reanudar exige una activación nueva.
- **Coste con y sin observación, medido:** pasada de matriz
  0,875 → 0,940 ms (+7,43 % en la corrida registrada; 12,50 % en otra),
  tick de la app 0,00085 → 0,00090 ms (+5,88 %), heap JS sin delta
  sobre el cuanto de 10 MB de Chromium headless.
- **Calentamiento distinguido:** 3 pasadas descartadas + una
  activación recortada antes de medir; las ventanas usan deltas.
- Verificación en navegador real (Chromium local vía Playwright, 32/32
  PASS, ambos objetos, pausa y vencimiento reales): ver
  `mediciones-beg074.md` y `mediciones-beg074.json`, reproducibles con
  `PLAYWRIGHT_BROWSERS_PATH=/tmp/beg026-pw-browsers python3 verify_beg074.py`.

## Límites declarados

- La medida es **sintética**: valida el mecanismo de sonda (contrato,
  activación, exclusión, no-alteración), no la fidelidad tipográfica.
- La cola es en memoria y monoproducción (un motor, un productor); el
  drenado lo hace el anfitrión. Sin transporte de red en esta demo.
- El reloj es lógico (`now_tick`): «10 s» son 10_000 ticks de ms del
  reloj que aporte el anfitrión.
