# BEG-067 — Recorridos largos sin multiplicar la memoria por copias intermedias

Mediciones de este equipo, build release (`cargo build --release`),
del comando `begira repetition evaluate` sobre corpus JSONL
generados: un solo grupo (misma intención/paso), intentos
`confirmed` con inspección compartida (misma regla+componente+
variante). «Iguales»: misma operación confirmada y misma pantalla
en todos los intentos. «Distintos»: operación y pantalla únicas
por intento. Tiempos: reloj de pared de Python alrededor del
proceso (una pasada por caso). Memoria máxima: RSS máximo por
proceso según `/usr/bin/time -v` (una pasada por caso; repetido
tres veces a 10000 distintos después: 25,64 / 25,63 / 25,44 MiB).

## Causa raíz (antes)

1. `cmd_repetition` leía todo stdin con `read_to_string` (el
   recorrido completo como texto) y además retenía los intentos
   analizados: dos copias vivas del recorrido.
2. `group_facts` deduplicaba las operaciones confirmadas con
   `Vec::contains` (búsqueda lineal por intento) y
   `build_clusters` barría `cluster.screens` con `contains` en
   cada intento: coste cuadrático con operaciones/pantallas
   distintas.
3. `evaluate_attempts` clonaba cada intento al agrupar y otra vez
   al montar el grupo (tres copias vivas contando la entrada), y
   `to_json` recogía cada grupo/intento como `String` intermedio
   para volver a unirlo (otra copia completa del informe).

## Antes

| Intentos | Caso | Tiempo (s) | RSS máx. (MiB) | Entrada (B) | Salida (B) |
|---|---|---|---|---|---|
| 100 | iguales | 0,004 | 5,86 | 29880 | 41226 |
| 100 | distintos | 0,003 | 6,09 | 29260 | 43614 |
| 1000 | iguales | 0,022 | 8,76 | 300780 | 388629 |
| 1000 | distintos | 0,023 | 8,82 | 296560 | 418917 |
| 10000 | iguales | 0,180 | 43,51 | 3027780 | 3952632 |
| 10000 | distintos | 0,577 | 45,42 | 3005560 | 4315920 |

## Después

Lectura incremental línea a línea (`read_attempts_streaming` con
`BufReader`, el texto completo ya no se retiene), deduplicación
con conjuntos conservando el orden observable de primera
aparición, evaluación por valor (`evaluate_attempts_owned`) que
mueve los intentos sin clonarlos, agrupación por índices en la
vía prestada y `to_json` escribiendo directo en el búfer final.

| Intentos | Caso | Tiempo (s) | RSS máx. (MiB) | Entrada (B) | Salida (B) |
|---|---|---|---|---|---|
| 100 | iguales | 0,004 | 6,16 | 29880 | 41226 |
| 100 | distintos | 0,007 | 6,41 | 29260 | 43614 |
| 1000 | iguales | 0,016 | 7,66 | 300780 | 388629 |
| 1000 | distintos | 0,013 | 7,64 | 296560 | 418917 |
| 10000 | iguales | 0,110 | 22,95 | 3027780 | 3952632 |
| 10000 | distintos | 0,112 | 25,62 | 3005560 | 4315920 |

A 10000 distintos: 0,577 s → 0,112 s y 45,42 MiB → 25,62 MiB.
A 10000 iguales: 0,180 s → 0,110 s y 43,51 MiB → 22,95 MiB.
El resto de la memoria a 10000 es la inherente al informe: los
intentos se conservan por separado y la salida JSON es de ~4 MB
(el RSS incluye además la retención del asignador; es una
medición de proceso completo, no solo del módulo).

## Equivalencia de salida

Para el mismo corpus, la salida JSON normalizada (parseada y
reemitida con claves ordenadas; los arrays conservan su orden)
es byte a byte idéntica antes y después en los seis casos
(100/1000/10000 × iguales/distintos), comprobado con `cmp` sobre
los seis ficheros normalizados. Los tests nuevos de
`src/repetition.rs` y `tests/repetition_cli.rs` cubren además:
línea errónea comunicada con su número físico (contando las
blancas), orden de operaciones confirmadas deduplicadas, orden
de hallazgos/pantallas con variantes, e igualdad del informe por
la vía prestada y por valor.

Nota honesta: el CLI ya comunicaba la línea errónea con su
número antes del arreglo (pero tras cargar todo stdin); el test
de CLI `linea_erronea_se_comunica_con_su_numero` ya pasaba antes
y queda como guarda de regresión. Los tests de unidad nuevos
sí fallaban antes (la API de lectura incremental y la de
evaluación por valor no existían: error de compilación).
