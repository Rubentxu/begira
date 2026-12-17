# BEG-031 — Informe de medición: presión de una sesión acompañada

Medir cuánto cuesta mantener la ayuda activa sobre una sesión
acompañada, separar los tiempos por causa y comprobar que en
reposo no se llama al modelo. Sin afirmaciones frente a Go: no hay
medidas comparables en este informe y no se hace ninguna.

## Superficie medida

- `GET /pressure`: resumen local (`begira pressure --socket RUTA`)
  que separa espera del origen, evaluación local, llamadas de
  herramienta y modelo, con la cola acotada/coalescente, las
  pérdidas `dropped_*` de evidencia, avisos, dominio y trazas, y
  los despertares de los temporizadores propios.
- `POST /pressure/pause|resume?source=pty`: pausa/reanuda el
  consumo de la fuente `pty` sin reiniciar la sesión. Es hoy la
  única fuente con consumidor cableado; el resto del vocabulario
  (`screen`, `notice`, `guide`, `domain`, `traces`) se rechaza
  declarado como `source_not_queued`, nunca fingido.
- Cola de presión (`src/pressure.rs`): 256 entregas y 256 KiB
  retenidos como máximo; ofrecer nunca bloquea al origen; los
  trozos repetidos del mismo flujo se agrupan (append) y el
  excedente se descarta contado (`dropped_overflow`/`dropped_bytes`).

## Metodología (medicion.py)

- Condiciones, mismo equipo y binario:
  - **control**: `begira serve` sin `--pty`.
  - **acompañada**: `begira serve --pty`; cada trozo de salida paga
    además la cola y la evaluación local (pantalla + avisos).
- Mismo hijo en ambas: `/bin/sh -c 'while true; do echo marca; sleep 0.05; done'`.
- Calentamiento alternado de 20 muestras por condición (descartado),
  después **100 muestras por condición alternando**
  (control, acompañada, control, …) muestra a muestra.
- Operación básica idéntica en ambas: `GET /status` por el socket
  Unix, cronometrada en el cliente. p95 por rango más cercano.
- Registro por condición: equipo, RSS del supervisor
  (`/proc/<pid>/status`, VmRSS), CPU aproximada
  (`utime+stime` de `/proc/<pid>/stat` sobre la ventana), bytes de
  respuesta y pérdidas declaradas (`/pressure`, `/evidence`).
- Inferencia separada de avisos locales: el proceso `begira` no
  infiere; `model` en el resumen solo crece si un agente externo
  atribuye su tiempo vía `record_model` (MCP/ACP). En estas
  corridas vale **0** en ambas condiciones y en reposo.
- Objetivos declarados que se contrastan sin maquillar:
  **p95 ≤ 150 ms** y **sobrecoste p95 ≤ 5 %** frente al control.

## Equipo

| Campo | Valor |
|---|---|
| hostname | bazzite-rubentxu |
| sistema | Linux 7.3.6-ogc4.1.fc45.x86_64 x86_64 |
| cpu | Intel(R) Xeon(R) CPU E5-2682 v4 @ 2.50GHz |
| cores | 64 |

## Resultados (medicion.json, corrida real)

Ventana de medición alternada: 2,52 s. Binario de desarrollo
(`target/debug/begira`, sin optimizar).

| Magnitud | Control | Acompañada |
|---|---|---|
| p95 `GET /status` | 16,953 ms | 9,784 ms |
| media `GET /status` | 16,170 ms | 9,031 ms |
| RSS inicio → fin | 13520 → 13520 KiB | 16108 → 16212 KiB |
| CPU aprox. del supervisor | 1,59 % | 1,98 % |
| Bytes de respuesta (100 muestras) | 10900 | 10900 |
| Pérdidas declaradas | 0 / 0 / 0 | 0 en todos los `dropped_*` |

Durante la ventana la condición acompañada entregó 69 trozos a
la cola (483 bytes): espera del origen total 2,504 ms
(máx. 0,079 ms) y evaluación local total 4,450 ms
(máx. 0,319 ms) por trozo, medidas en el resumen `/pressure`.
Descartes por saturación: 0 (`dropped_overflow=0`,
`dropped_bytes=0`); la cola nunca pasó de 1 entrega pendiente.

### Comparación contra los objetivos, tal cual sale

- **150 ms absolutos**: la acompañada da 9,784 ms de p95 —
  cumple con un margen de ×15. El control da 16,953 ms.
  Ninguna condición se acerca al objetivo; no hay desviación que ocultar.
- **5 % de sobrecoste**: la acompañada no supera al control
  (sobrecoste −42,29 %; delta −7,170 ms), así que **no supera el 5 %**.
  Declaración honesta de magnitud: ese delta es menor que el cuanto
  de sondeo de aceptación (25 ms, el temporizador propio declarado
  de ambas condiciones) y las fases de sondeo de cada proceso no se
  controlan al alternar; con p95 de 10–17 ms dominados por ese
  sondeo, el porcentaje no es atribuible al acompañamiento ni en
  un sentido ni en otro. Lo afirmable es el absoluto (ambos p95
  muy por debajo de 150 ms) y el coste por trozo medido en la
  propia cola (evaluación ≤ 0,319 ms en la ventana).
  Una segunda corrida de corroboración (mismo procedimiento; su
  salida no se archiva, solo la primera es evidencia) dio p95
  14,024 ms en control y 11,767 ms en acompañada (delta −2,257 ms):
  mismo signo y misma magnitud sub-cuantum.
- **RSS**: la acompañada retiene ≈ +2,7 MiB frente al control
  (16108–16212 KiB frente a 13520 KiB): pantalla, avisos, la cola y
  los hilos del consumidor y del silencio. Estable dentro de la ventana.
- **CPU**: 1,98 % frente a 1,59 % del supervisor durante la ventana
  con eco cada 50 ms (hijo aparte, no contado en el supervisor).

## Reposo de cinco minutos (reposo.json, corrida real)

`reposo.py` levanta `serve --pty` con un hijo dormido sin salida,
toma `/pressure` y espera 300 s reales de reloj (sin acelerar).
La evidencia completa (ambos resúmenes) está en `reposo.json`.

| Magnitud (antes → después de 300 s) | Valor |
|---|---|
| llamadas al modelo | 0 → 0 |
| entregas de la cola evaluadas | 0 → 0 |
| despertares `notice-silence` (bloqueante) | 0 → 0 |
| despertares `accept-loop` (sondeo declarado) | 2 → 11948 |

Intervalo real: 22:13:50 → 22:18:50 (300 s de reloj, sin acelerar).
Veredicto de la corrida: `cero_modelo=True sin_entregas=True
tick_sin_despertares=True`. El único trabajo periódico observable
en reposo es el sondeo de aceptación: 11946 despertares en 300 s
(≈39,8 por segundo; el sondeo duerme 25 ms y acepta en cada vuelta),
el temporizador propio declarado con su coste medido. Sin llamadas
al modelo en ningún momento.

## Temporizadores propios declarados

| Temporizador | Mecanismo | Despertares en reposo |
|---|---|---|
| `notice-silence` | bloqueante en `Condvar` hasta que el silencio vence de verdad (`await_silence_tick`) | 0 (ver reposo) |
| `accept-loop` | sondeo de 25 ms de la base (aceptar + comprobar retención/revocación) | crece a ≈40/s, contado en `tickers` |

Se intentó sustituir el sondeo de aceptación por un hilo bloqueante
en `accept()` y se descartó con medida: la revocación pasaba a
desenlazar el socket al instante y rompía la carrera de arranque de
`begira run` (su primer plano aún conecta la espera cuando otro
cliente revoca; el test `revoke_expires_reference_command_continues`
fallaba 3/3 así y pasa 5/5 en la base). El sondeo queda como
temporizador propio declarado, con sus despertares contados en el
resumen y su presencia señalada en esta misma comparación: es el
cuanto que domina ambos p95.

## Límites declarados

- Sin medidas de Go: ninguna ventaja ni desventaja frente a Go se afirma.
- Una sola fuente cableada a la cola (`pty`); pausar el resto se
  rechaza declarado en vez de fingirse.
- Con la fuente `pty` pausada (o el consumidor detenido) y más de
  256 KiB retenidos, la entrada no bloquea: descarta y cuenta
  (`dropped_bytes`). Esas pérdidas, si ocurren, quedan en el resumen.
- p95 medido sobre el binario de desarrollo; las cifras absolutas
  son de este equipo y esta ventana, no una promesa para otros.

## Reproducción

```sh
CARGO_TARGET_DIR=$PWD/target cargo build
python3 lab/031-presion/medicion.py --bin ./target/debug/begira \
  --muestras 100 --calentamiento 20 --out lab/031-presion/medicion.json
python3 lab/031-presion/reposo.py --bin ./target/debug/begira \
  --segundos 300 --out lab/031-presion/reposo.json
CARGO_TARGET_DIR=$PWD/target cargo test
```
