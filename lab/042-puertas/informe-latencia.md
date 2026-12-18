# BEG-125 — Informe de medición: latencia extremo a extremo de la cadena de sentido

Huella de corrida (sha256 de pressure/situation/correlation + Cargo.toml/lock + este script): `b996a1bcbd674ee535e76f81e9be99331d0a4d20d7cfc8d7603b66145173bb7e`

Medido por el arnés `pressure::tests::medicion_extremo_a_extremo` sobre la cadena real
(ofrecer en `PressureQueue` → tomar → aplicar a `Situation` → entregar delta → `ack`),
no sobre el runner de tests. Percentiles como cota superior de cubo potencia-de-dos
(error <2×, declarado en cada histograma); media y máximo exactos. Las hipótesis del
paquete (p95 de reglas simples 10 ms, reducciones 90 %/80 %) son objetivos a contrastar,
no resultados: este informe publica lo medido, tal cual sale.

- CPU aproximada del proceso de medición: 1.56 s (ticks 156 / 100 Hz)
- RSS del proceso de medición: 15028 KiB
- Instrumentación encendida vs apagada (mismos 8000 eventos): muro 620.844 ms encendida, 445.645 ms apagada; aplicados 8000 en ambos, muestras con el medidor apagado en end_to_end = 0 (debe ser 0)

## Reposo (trickle con hueco del consumidor)

- Eventos: 200; aplicados: 200; perdidos en cola: 0 (0 bytes); entregados: 200; bytes de entrega: 139166
- Cola: ofrecidos 200 eventos / 800 bytes; retirados 200; descartados 0 (0 bytes); máximo pendiente 1
- Muro del arnés en esta corrida: 430.491 ms

| Etapa | Muestras | p50 ms | p95 ms | p99 ms | Media ms | Máx ms |
|---|---|---|---|---|---|---|
| queue_wait | 200 | 2.097 | 2.097 | 4.194 | 2.079 | 2.706 |
| normalize_apply | 200 | 0.033 | 0.066 | 0.131 | 0.027 | 0.218 |
| deliver | 200 | 0.033 | 0.066 | 0.131 | 0.029 | 0.074 |
| end_to_end | 200 | 4.194 | 4.194 | 4.194 | 2.149 | 2.783 |

## Carga (intercalado sin hueco)

- Eventos: 8000; aplicados: 8000; perdidos en cola: 0 (0 bytes); entregados: 8000; bytes de entrega: 5658874
- Cola: ofrecidos 8000 eventos / 32000 bytes; retirados 8000; descartados 0 (0 bytes); máximo pendiente 1
- Muro del arnés en esta corrida: 461.292 ms

| Etapa | Muestras | p50 ms | p95 ms | p99 ms | Media ms | Máx ms |
|---|---|---|---|---|---|---|
| queue_wait | 8000 | 0.002 | 0.002 | 0.004 | 0.001 | 0.031 |
| normalize_apply | 8000 | 0.016 | 0.033 | 0.033 | 0.012 | 0.146 |
| deliver | 8000 | 0.066 | 0.066 | 0.066 | 0.034 | 0.155 |
| end_to_end | 8000 | 0.066 | 0.131 | 0.131 | 0.055 | 0.225 |

## Ráfaga (desborde contado de la cola acotada)

- Eventos: 3000; aplicados: 256; perdidos en cola: 2744 (10976 bytes); entregados: 256; bytes de entrega: 178338
- Cola: ofrecidos 3000 eventos / 12000 bytes; retirados 256; descartados 2744 (10976 bytes); máximo pendiente 256
- Muro del arnés en esta corrida: 283.424 ms

| Etapa | Muestras | p50 ms | p95 ms | p99 ms | Media ms | Máx ms |
|---|---|---|---|---|---|---|
| queue_wait | 256 | 33.554 | 33.554 | 33.554 | 22.225 | 25.085 |
| normalize_apply | 256 | 0.016 | 0.016 | 0.066 | 0.011 | 0.105 |
| deliver | 256 | 0.016 | 0.033 | 0.033 | 0.016 | 0.047 |
| end_to_end | 256 | 33.554 | 33.554 | 33.554 | 22.261 | 25.195 |

## Límites

- Perfil de desarrollo sin optimizar (`cargo test`, debug), como en BEG-031: los absolutos no son los del binario de distribución.
- Un solo hilo productor/consumidor en el arnés; la concurrencia real del supervisor (hilo lector + consumidor) comparte la misma cola pero suma contención no medida aquí.
- La situación del arnés se declara con la fuente `feed` y eventos observed/`situation.feed`; otras bases/niveles no cambian el coste de aplicar, pero no se midieron.
- CPU del proceso de medición incluye el propio arnés de test; no es el coste marginal de la cadena en un proceso en reposo (para eso, `lab/031-presion/`).
