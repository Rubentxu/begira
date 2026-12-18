# BEG-064 — Coste del listado de totales con trazas largas

Mediciones de este equipo (build de pruebas debug, sin optimizar),
obtenidas con la sonda permanente `beg064_sonda_coste_listado`
(`src/otlp.rs`, tests del módulo): una traza por tamaño —raíz
`0..n*10+10` e hijos disjuntos `k*10..k*10+5`—, 1 explicación de
control, 1 listado para contar y 7 listados cronometrados
(p50/p95 en microsegundos). Repetir con:

    CARGO_TARGET_DIR=$PWD/target cargo test --bin begira beg064_sonda -- --nocapture

Conteos: `explain_calls` = construcciones de la explicación
completa (`TraceStore::explain_call_count`); `pairs` = pares de
tramos examinados por el explicador (`pair_examination_count`:
solapamiento entre tramos + cruce OBI×SDK). Memoria: bytes del
JSON del detalle completo construido por elemento (lo que el
listado construía antes por traza) frente a bytes del elemento
del listado, y texto retenido estimado en el almacén (suma de
longitudes de los campos de texto conservados; excluye la
sobrecarga por `String`/`Vec`, constante por tramo en ambas
versiones). La salida del listado no cambia (~533–537 bytes en
todos los tamaños): cambia lo que se construye para producirla.

Nota de la sonda «antes»: los tamaños declarados 256 y 4096 se
midieron con 255 y 4095 tramos aceptados porque un hijo de la
sonda colisionaba por ID con la raíz (`...a0`) y quedaba
deduplicado; la aserción de `span_count` del test nuevo lo
detectó y el ID ya no colisiona. El «después» usa 256 y 4096
exactos (pares del detalle de control: 32640 = 256·255/2 y
8386560 = 4096·4095/2, que confirman el tamaño aceptado).

## Antes (listado = resumen de la explicación completa por traza)

| Tramos | p50 (µs) | p95 (µs) | explain/listado | pares/listado | detalle construido (bytes) | elemento listado (bytes) | texto retenido (bytes) |
|---|---|---|---|---|---|---|---|
| 16 | 352 | 372 | 1 | 120 | 8546 | 533 | 1295 |
| 256 (255 aceptados) | 70769 | 78976 | 1 | 32385 | 132371 | 535 | 20893 |
| 4096 (4095 aceptados) | 17986548 | 18266020 | 1 | 8382465 | 2147755 | 537 | 335773 |

El test `beg064_listado_sin_explicador_ni_pares` fallaba antes
del arreglo con `left: 1, right: 0` (una explicación completa
por listado con una sola traza de 4096 tramos).

## Después (listado desde totales precomputados + pase ligero)

| Tramos | p50 (µs) | p95 (µs) | explain/listado | pares/listado | detalle de control (bytes) | elemento listado (bytes) | texto retenido (bytes) |
|---|---|---|---|---|---|---|---|
| 16 | 44 | 81 | 0 | 0 | 8546 | 533 | 1295 |
| 256 | 516 | 521 | 0 | 0 | 132850 | 535 | 20975 |
| 4096 | 9556 | 14506 | 0 | 0 | 2148234 | 537 | 335855 |

Mejora del p50 del listado: ×8 a 16 tramos, ×137 a 256 y
×1882 a 4096. El coste restante a 4096 (≈10 ms en debug) es el
pase ligero del tramo más largo (`longest_segment_light`:
intervalos propios y huecos, sin pares) y no crece en cuadratura.

## Concurrencia e identidad

- Con lectura concurrente durante la consulta (hilo que ingiere
  50 trazas mientras el principal lista 20 veces sobre una
  traza de 256): sin bloqueos más allá de la instantánea;
  `explain_calls` y `pairs` permanecen en 0 en cada listado
  (test `beg064_listado_concurrente_con_ingesta`).
- Detalle antes/después: la suite previa de BEG-029/BEG-030
  (14 tests del módulo y la matriz HTTP `tests/otlp_traces.rs`)
  pasa sin cambios de expectativas; el test nuevo
  `beg064_detalle_desde_instantanea_identico_y_aislada` compara
  el JSON del detalle directo y desde la instantánea sobre los
  mismos datos (colas, huecos, solapes, duplicados, enlaces
  colgantes) y verifica que una ingesta posterior no mueve la
  instantánea. A 16 tramos, los bytes del detalle de control
  son idénticos antes y después (8546).
