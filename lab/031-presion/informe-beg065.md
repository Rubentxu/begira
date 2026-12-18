# BEG-065 — Informe: demora de la aplicación frente a demora de acompañarla

Distinguir cuánto tarda la aplicación en responder de cuánto añade
Begira al acompañarla, y eliminar la espera fija de 25 ms que
mezclaba ambas. Seguimiento de BEG-031 (su informe sigue en
`informe-medicion.md` como registro histórico: allí el sondeo de
aceptación era un temporizador propio declarado y dominante).

## El sondeo que había y qué lo sustituye

La espera del fin del hijo (`Inner::wait`) ya respondía por
disponibilidad en un `Condvar` desde BEG-031. El sondeo fijo de
25 ms vivía en el bucle principal de `run()` en `src/serve.rs`:
oyente no bloqueante, `accept()` + comprobación de
retención/revocación + `sleep(25 ms)`. Ese ciclo despertaba
≈40 veces por segundo también en reposo (11 948 despertares en
300 s en la corrida de BEG-031) y su cuanto dominaba cualquier
medición por el socket: en el informe de BEG-031, con p95 de
10–17 ms, el porcentaje no era atribuible al acompañamiento.

BEG-065 lo sustituye por disponibilidad (`src/serve.rs`):

- Un hilo dedicado duerme en `accept()` bloqueante y solo despierta
  con una conexión real (contada en `accept_wakes`; el ticker
  `accept-loop` se declara ahora `blocking:true`).
- El ciclo de vida duerme en el `Condvar` de `Inner` hasta que el
  estado cambia (fin, revocación, drenaje de manejadores) o vence
  la retención (`wait_timeout` hasta `finished_at + retain`).
  Cero despertares periódicos.
- La decisión de salir es una función pura (`lifecycle_decision`)
  probada con instantes controlados: retención vencida manda;
  revocado se sale solo con los manejadores drenados.
- La carrera de arranque de `begira run` que en BEG-031 frenó este
  cambio (el primer plano aún conecta su espera cuando otro
  cliente revoca) queda cubierta de forma determinista, no por
  accidente de sondeo: si la sesión se revoca antes de que ninguna
  espera se haya adjuntado y dentro de la ventana declarada de
  1 s desde el arranque, el desenlace del socket aguarda en el
  `Condvar` a la adjunción o al vencimiento. Pasada la ventana, o
  con una espera ya adjunta, revocar desenlaza al instante, como
  siempre. Vencimiento y revocación se conservan (tests
  `wait_vence_a_su_plazo_sin_que_nada_termine`,
  `revocar_no_libera_una_espera_en_curso`,
  `gracia_de_adjuncion_en_tres_caminos`,
  `lifecycle_decision_con_instantes_controlados`, y el reposo
  corto de `tests/pressure_beg031.rs`).

## Comparativa extremo a extremo (comparativa.py, comparativa.json)

Método, sobre la misma PTY (mismo hijo y configuración):

- Hijo idéntico en ambas variantes: bucle `read`/`printf` de
  `/bin/sh` que responde `RESP::<token>` a cada línea.
- Control, sin Begira (passthrough declarado): el hijo corre
  directamente bajo una PTY del script; se escribe la entrada en
  el maestro y se cronometra hasta leer la respuesta única.
- Acompañada: el mismo hijo bajo `begira serve --pty`; la entrada
  sintética llega por el stdin terminal del supervisor (tecleo
  humano designado, BEG-055) y el cambio de pantalla se observa
  en `GET /screen`. Ninguna cifra sale de `GET /status`.
- 10 pares de calentamiento descartados y **100 pares** medidos
  con orden compensado AB/BA (pares: control primero; impares:
  acompañada primero). Tokens únicos por medición. Sin fallos
  (0/100 en cada variante).

| Magnitud (p95, rango más cercano) | Control | Acompañada |
|---|---|---|
| p95 entrada → respuesta/pantalla | 0,099 ms | 0,526 ms |
| Media | 0,052 ms | 0,455 ms |
| Mín – máx | 0,026 – 0,132 ms | 0,379 – 0,674 ms |

Coste propio por entrega en la cola (`/pressure`, 110 entregas):
espera del origen total 1,844 ms (máx. 0,049 ms) y evaluación
(pantalla + avisos) total 2,808 ms (máx. 0,042 ms) por trozo.

### Desviaciones frente a los umbrales del DoD, tal cual salen

- **150 ms absolutos**: la acompañada da 0,526 ms de p95 —
  cumple holgadamente. El **delta absoluto es +0,427 ms**.
- **5 % relativo**: el sobrecoste es **+433,8 %** y por tanto se
  supera el 5 % en porcentaje. Declaración honesta de magnitud:
  la base de control es 0,099 ms, así que el 5 % serían 0,005 ms,
  muy por debajo de la resolución del método de observación de
  la variante acompañada (1,0 consultas de pantalla por medición
  de media; el lag de observación es del orden de una consulta,
  ≈0,4 ms, comparable al propio delta). El delta absoluto de
  +0,427 ms no es atribuible solo al acompañamiento: incluye ese
  método de observación. Lo afirmable es el absoluto (ambos p95
  muy por debajo de 150 ms) y el coste por trozo medido en la
  propia cola (evaluación ≤ 0,042 ms por entrega).

### CPU, RSS, pérdidas y llamadas (ventana de medición, 0,051 s)

- RSS del supervisor acompañado: 17 144 → 17 268 KiB (estable).
  El control no tiene supervisor (passthrough): su hijo,
  4 096 → 4 100 KiB; no es comparable y se declara.
- CPU aproximada (`utime+stime` de `/proc`): supervisor 116,6 %
  en una ventana de 0,051 s bajo el sondeo de pantalla del propio
  observador (el cuanto de ticks a esa ventana hace la cifra solo
  de orden de magnitud). En reposo no hay despertares que la
  sostengan (ver reposo). Hijo de control: 0,0 %.
- Pérdidas: cero en todos los `dropped_*` (evidencia, avisos,
  dominio y trazas) y en la cola (`dropped_overflow=0`,
  `dropped_bytes=0`; 110 ofrecidas = 110 entregadas, 0 pendientes
  y 0 en vuelo al cierre).
- Llamadas instrumentadas: `tool_calls=0`, `model=0`. Desconocidas
  atribuidas por el resumen: `domain_unattributed=0`.

## Reposo de cinco minutos (reposo-beg065.json, corrida real)

`reposo.py` con el binario nuevo: `serve --pty` con hijo dormido,
300 s reales de reloj (01:16:11 → 01:21:11), mismo equipo.

| Magnitud (antes → después de 300 s) | BEG-031 | BEG-065 |
|---|---|---|
| Despertares `accept-loop` | 2 → 11 948 | 1 → 2 |
| Despertares `notice-silence` | 0 → 0 | 0 → 0 |
| Llamadas al modelo | 0 → 0 | 0 → 0 |
| Entregas de la cola | 0 → 0 | 0 → 0 |

El único incremento de aceptación es la propia lectura final de
`/pressure`. En reposo el supervisor ya no despierta por sí mismo.
Veredicto de la corrida: `cero_modelo=True sin_entregas=True
tick_sin_despertares=True`. Pérdidas declaradas al cierre: cero en
todos los `dropped_*`.

## Equipo

| Campo | Valor |
|---|---|
| hostname | bazzite-rubentxu |
| sistema | Linux 7.3.6-ogc4.1.fc45.x86_64 x86_64 |
| cpu | Intel(R) Xeon(R) CPU E5-2682 v4 @ 2.50GHz |
| cores | 64 |

Todas las cifras son de este equipo, este binario de desarrollo
(`target/debug/begira`, sin optimizar) y estas ventanas.

## Límites declarados

- Sin afirmaciones desde `GET /status`: la comparativa mide de
  entrada sintética a respuesta/cambio de pantalla. El sondeo de
  pantalla de la variante acompañada es su método de observación
  (1,0 consultas por medición de media) y su lag está incluido en
  la cifra acompañada, declarado arriba.
- El 5 % relativo se supera en porcentaje sobre una base de
  0,099 ms; la magnitud absoluta (+0,427 ms) es la informativa.
- La CPU de la ventana de comparativa (0,051 s) es aproximada y
  está cargada por el observador; el reposo de 300 s es la
  evidencia de coste en vacío.
- `begira run` conserva en `src/main.rs` su espera de
  descubrimiento del socket al arrancar (lado cliente, fuera del
  camino de respuesta del supervisor y del ámbito de esta tarea).
- Una sola fuente cableada a la cola (`pty`), como en BEG-031.

## Reproducción

```sh
CARGO_TARGET_DIR=$PWD/target cargo build
python3 lab/031-presion/comparativa.py --bin ./target/debug/begira \
  --pares 100 --calentamiento 10 --out lab/031-presion/comparativa.json
python3 lab/031-presion/reposo.py --bin ./target/debug/begira \
  --segundos 300 --out lab/031-presion/reposo-beg065.json
CARGO_TARGET_DIR=$PWD/target cargo test
```
