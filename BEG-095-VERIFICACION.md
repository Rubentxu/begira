# BEG-095 — Verificación: cada tramo de texto JSON se lee una sola vez

Una captura grande de terminal no debe consumir tiempo revalidando el
texto restante por cada carácter. El parser de cadenas de `jsonwire`
lo hacía y el coste crecía con el cuadrado del tamaño; ahora cada
segmento plano se valida y se copia una sola vez, con el mismo
contrato de escapes y errores y sin cambiar el protocolo MCP.

## Causa raíz

En `parse_string` (`src/jsonwire.rs`, tramo citado en la auditoría
sobre `07cda3b9`, líneas 286-292 en la base `ec89f66`), todo byte
ordinario de una cadena —imprimible ASCII o primer byte de un
carácter multibyte— ejecutaba:

```rust
let rest = std::str::from_utf8(&b[*pos..]).map_err(|_| ())?;
let ch = rest.chars().next().ok_or(())?;
out.push(ch);
*pos += ch.len_utf8();
```

`&b[*pos..]` es el resto del documento entero, no la cadena: por cada
carácter se revalidaba todo lo que quedaba por leer. Parsear una
cadena de *n* bytes costaba O(n²) de validación UTF-8. En el camino
MCP esto lo pagaba cada respuesta de pantalla: `upstream_get` parsea
el cuerpo de `/screen` con ese parser ([src/mcp.rs](/var/mnt/DiscoAgentic/Proyectos/10-rust/Begira/.worktrees/beg-095/src/mcp.rs:297)),
y lo mismo ocurre con las líneas JSON-RPC de los tres adaptadores
(servidor MCP, cliente ACP y cliente MCP comparten el único
`parse_json`; ver Equivalencia).

La medición de la auditoría (piloto aislado de 64 KiB: 42,70 ms →
0,041 ms) apuntaba a este mismo coste; con el corpus de pantalla de
esta verificación los absolutos antes son mayores (contenido con
escapes y unicode por repetición), pero la forma es la misma:
cuadrática antes (×4 por cada duplicación de tamaño) y lineal
después.

## Corrección (en la raíz, un solo recorrido)

`parse_string` mantiene `segment_start`, el inicio del segmento
plano aún no copiado. Los bytes ordinarios solo avanzan el cursor;
al llegar a la comilla de cierre o a una barra de escape, el
segmento completo se valida y copia una vez con el nuevo
`push_segment` (`from_utf8` sobre `b[start..end]`), y tras procesar
el escape `segment_start` salta al byte siguiente. Los segmentos
particionan el contenido de la cadena: cada byte se valida y se
copia exactamente una vez en todo el parseo.

El resto del parser no se toca: mismos escapes cortos, mismo
`\uXXXX` con rechazo de surrogates `0xD800..0xE000`, mismo rechazo
de controles crudos `0x00..=0x1F`, misma profundidad máxima 32 y
mismos números. Los bytes de continuación UTF-8 nunca coinciden con
`\"`, `\\` o un control, así que los bordes de segmento (ASCII
especiales) caen siempre en frontera de carácter. La entrada pública
es `&str`, luego `from_utf8` por segmento nunca falla en entradas
alcanzables y toda entrada inválida sigue devolviendo el mismo
`Err(())` opaco de antes. El otro `from_utf8` de `jsonwire`
([src/jsonwire.rs:246](/var/mnt/DiscoAgentic/Proyectos/10-rust/Begira/.worktrees/beg-095/src/jsonwire.rs:246),
el token numérico) ya acotaba su slice al número y no se toca.

Sin cambios de shapes públicos: `parse_json`, `Json`, `render` y los
sobres JSON-RPC conservan firma y salida. En `src/mcp.rs` no cambia
código de producción, solo dos aserciones de test (gen y cursor en
`pantalla_completa_unicode_bajo_presupuesto`).

## Equivalencia

### Mismo corpus antes/después (byte a byte)

Corpus de 50 casos (sonda temporal en `/tmp`, modo `corpus` de un
binario que incluye por `#[path]` el `jsonwire.rs` real de cada
versión): ASCII y unicode crudo, los ocho escapes cortos, `\uXXXX`
válidos en los bordes de los surrogates, cadena vacía, objeto y
arreglo anidados, números (`-0`, `1e2`, `-12.5e-3`), claves
duplicadas y con escape, y los inválidos ya documentados (control
crudo `0x01` y tab, surrogate alto/bajo y par, `\u` incompleto o no
hexadecimal, escape inválido `\x` y `\'`, cadena sin cerrar, barra
final, basura tras el valor, comas finales, comilla simple, `.5`,
`+1`, `1e`, `NaN`, `Infinity`, literal truncado, entrada vacía,
profundidad 40). La salida del lector (render normalizado o `ERR`)
antes y después es idéntica en los 50 casos (`diff` vacío entre las
dos salidas guardadas).

### Lector independiente (Python `json`)

El mismo corpus se clasificó además con `json.loads` de Python en
modo estricto (`parse_constant` rechazando `NaN`/`Infinity`): 44 de
50 coinciden en clase (OK/ERR) con el lector Rust. Las 6 diferencias
son todas previas e intencionadas, y se conservan intactas:

- `surrogate_alto`, `surrogate_bajo`, `par_surrogate`: Python acepta
  surrogates (y el par lo combina); `jsonwire` rechaza todo código
  `0xD800..0xE000` por escape, como documenta el módulo. El par
  tampoco se acepta, ni antes ni después.
- `profundidad_40`: Python acepta; el contrato documentado acota la
  profundidad a 32.
- `cero_a_izquierda` (`01` → `1`) y `punto_final` (`1.` → `1`):
  Python rechaza; `parse_number` ya era laxo con ambos antes de
  BEG-095 y no se ha tocado.

### Los tres adaptadores

Los tres adaptadores llaman al único `parse_json` de `jsonwire`
(servidor MCP en [src/mcp.rs:132](/var/mnt/DiscoAgentic/Proyectos/10-rust/Begira/.worktrees/beg-095/src/mcp.rs:132),
cliente ACP en [src/acp.rs:1145](/var/mnt/DiscoAgentic/Proyectos/10-rust/Begira/.worktrees/beg-095/src/acp.rs:1145),
cliente MCP en [src/mcpclient.rs:690](/var/mnt/DiscoAgentic/Proyectos/10-rust/Begira/.worktrees/beg-095/src/mcpclient.rs:690);
el anfitrión de pestaña Native Messaging consume el mismo lector).
El corpus de `jsonwire` vale así para los tres por construcción, y
sus suites reales pasan en la corrida completa (ver Comandos):
`tests/mcp_stdio.rs` 7, `tests/acp_client.rs` 17 y
`tests/mcp_client.rs` 6, sin ningún cambio de expectativas.

Tests permanentes nuevos: `corpus_cadena_por_segmentos_una_pasada`
(segmentos vacíos entre escapes, unicode junto a cada borde, escape
al final, cadena de >70 KiB render→parse→render byte a byte con
campos posteriores intactos) y `corpus_errores_tras_segmento_largo`
(control crudo, escape inválido, `\u` incompleto y surrogate tras un
prefijo unicode largo siguen siendo `Err(())`).

## Medición: microensayo (9 muestras por tamaño, antes y después)

Sonda temporal (`rustc -O` sobre el `jsonwire.rs` real vía
`#[path]`; mismo equipo y sesión en ambas versiones): una cadena
JSON cuyo contenido (KiB exactos por fila) repite la unidad
`ñandú € 🎉 "comilla" \\ barra␉tab café — …`. Una muestra =
un `parse_json` cronometrado, con verificación de igualdad fuera del
tiempo; 1 calentamiento previo por tamaño y 9 muestras.

| KiB (contenido) | bytes JSON | Antes: 9 muestras (ms) | Antes p50 | Después: 9 muestras (µs) | Después p50 | Factor p50 |
| --- | --- | --- | --- | --- | --- | --- |
| 8 | 8677 | 18.0, 18.0, 18.1, 18.0, 18.0, 18.0, 18.2, 18.1, 18.4 | 18.0 ms | 28, 21, 21, 21, 21, 21, 21, 21, 21 | 21 µs | ×863 |
| 16 | 17350 | 72.3, 72.3, 73.2, 73.0, 72.6, 72.1, 73.0, 72.2, 71.4 | 72.3 ms | 70, 55, 43, 49, 56, 63, 62, 63, 67 | 62 µs | ×1169 |
| 24 | 26025 | 161.5, 161.2, 161.5, 163.2, 163.0, 160.7, 161.7, 162.1, 163.1 | 161.7 ms | 127, 94, 89, 99, 97, 95, 104, 97, 102 | 97 µs | ×1660 |
| 32 | 34698 | 285.4, 285.6, 285.3, 286.9, 291.7, 291.6, 289.9, 287.6, 288.2 | 287.6 ms | 105, 82, 81, 81, 92, 81, 81, 81, 81 | 81 µs | ×3530 |
| 40 | 43371 | 449.6, 453.8, 448.2, 449.2, 446.4, 449.6, 453.9, 453.7, 453.2 | 449.6 ms | 123, 104, 195, 103, 103, 103, 143, 104, 103 | 104 µs | ×4337 |
| 48 | 52046 | 651.4, 649.9, 649.0, 647.9, 645.0, 651.8, 651.0, 653.0, 648.4 | 649.9 ms | 169, 124, 123, 123, 123, 124, 142, 171, 166 | 124 µs | ×5255 |
| 56 | 60719 | 874.0, 870.4, 875.9, 870.5, 881.5, 876.6, 877.8, 874.9, 885.7 | 875.9 ms | 241, 200, 197, 211, 209, 226, 214, 243, 162 | 211 µs | ×4155 |
| 64 | 69394 | 1185.2, 1180.3, 1167.5, 1170.7, 1180.1, 1160.3, 1178.3, 1196.5, 1181.6 | 1180.1 ms | 252, 164, 163, 163, 163, 179, 175, 163, 163 | 163 µs | ×7220 |

El antes escala en cuadrado (18,0 → 72,3 → 161,7 → 287,6 ms a
8, 16, 24 y 32 KiB de contenido: ×4 de 8 a 16 KiB, ×9 a 24 KiB); el después es lineal
(≈21 µs a 8 KiB → 163 µs a 64 KiB). A 64 KiB el p50 pasa de
1180,1 ms a 0,163 ms (×7220). Nótese el ruido en tamaños pequeños
del después (p. ej. 97 µs a 24 KiB frente a 81 µs a 32 KiB): son
variaciones de nanosegundos entre muestras, sin tendencia.

Con forma de pantalla (arreglo de `lines`, parseo + re-render
completo, misma sonda) el p50 a 64 KiB pasa de 1178,0 ms a 0,448 ms
(×2629); a 8 KiB, de 19,7 ms a 64 µs.

| KiB | Antes parse+render p50 | Después parse+render p50 | Factor |
| --- | --- | --- | --- |
| 8 | 19.7 ms | 64 µs | ×307 |
| 16 | 77.0 ms | 114 µs | ×675 |
| 24 | 167.6 ms | 170 µs | ×986 |
| 32 | 302.8 ms | 226 µs | ×1339 |
| 40 | 463.5 ms | 277 µs | ×1674 |
| 48 | 663.4 ms | 335 µs | ×1979 |
| 56 | 894.8 ms | 396 µs | ×2258 |
| 64 | 1178.0 ms | 448 µs | ×2629 |

## Medición extremo a extremo (separada del microensayo)

Sonda temporal como test dentro de `src/mcp.rs` (retirada tras
medir, como en BEG-066), perfil `cargo test` debug: por muestra y
tamaño, `parse_json(cuerpo upstream)` + `apply_budget` +
`parse_json(texto emitido)`, sobre una pantalla con la misma unidad
unicode por línea, 9 muestras. Cada muestra aserta que el
identificador (`gen` = 42) y el cursor (`row` 3, `col` 7) llegan
intactos, que conservadas + omitidas = líneas totales y que el
emitido no supera `MAX_TOOL_BYTES`. Consultas por `tools/call` = 2
(`check_scope` a `/evidence` y `upstream_get` a `/screen`, el camino
de siempre, sin cambios). Las pasadas de render de `apply_budget`
se derivan de su algoritmo (chequeo + búsqueda binaria + chequeo de
`changed` + final) y del `kept` observado: 2 si el cuerpo ya cabe,
11 a 64 KiB (138 líneas → 128 conservadas). Cuerpo, emitido, líneas
y pasadas son idénticos antes y después en los 8 tamaños.

| KiB | Cuerpo (B) | Emitido (B) | Líneas cons./omit. | Pasadas render `apply_budget` | Consultas | Antes total p50 (parse+budget+parse2, ms) | Después total p50 (ms) | Factor |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 8 | 9268 | 9369 | 18/0 | 2 | 2 | 37.0 | 1.04 | ×36 |
| 16 | 17921 | 18022 | 35/0 | 2 | 2 | 135.1 | 1.99 | ×68 |
| 24 | 26574 | 26675 | 52/0 | 2 | 2 | 294.7 | 2.88 | ×102 |
| 32 | 35227 | 35328 | 69/0 | 2 | 2 | 515.5 | 3.79 | ×136 |
| 40 | 44389 | 44490 | 87/0 | 2 | 2 | 814.5 | 4.83 | ×169 |
| 48 | 53046 | 53147 | 104/0 | 2 | 2 | 1177.6 | 5.69 | ×207 |
| 56 | 61716 | 61817 | 121/0 | 2 | 2 | 1588.9 | 6.61 | ×240 |
| 64 | 70386 | 65387 | 128/10 | 11 | 2 | 1927.4 | 23.14 | ×83 |

Desglose p50 antes → después (ms): 8 KiB parse 18.1→0.24, budget 0.6→0.57, parse2 18.4→0.24; 16 KiB parse 66.7→0.45, budget 1.1→1.07, parse2 67.3→0.47; 24 KiB parse 146.2→0.67, budget 1.6→1.54, parse2 147.0→0.67; 32 KiB parse 256.4→0.87, budget 2.1→2.03, parse2 257.0→0.89; 40 KiB parse 405.3→1.11, budget 2.6→2.57, parse2 406.5→1.11; 48 KiB parse 585.8→1.35, budget 3.1→3.04, parse2 582.0→1.32; 56 KiB parse 790.9→1.54, budget 3.6→3.54, parse2 790.3→1.53; 64 KiB parse 1023.6→1.75, budget 19.4→19.63, parse2 883.5→1.66.

Totales por muestra antes (ms): 8 KiB: 37, 37, 37, 37, 37, 37, 37, 37, 37; 16 KiB: 135, 138, 135, 141, 135, 136, 135, 135, 136; 24 KiB: 296, 295, 295, 294, 295, 295, 294, 295, 296; 32 KiB: 515, 516, 515, 515, 518, 517, 518, 520, 515; 40 KiB: 815, 814, 814, 831, 815, 814, 814, 818, 818; 48 KiB: 1171, 1247, 1209, 1178, 1186, 1205, 1161, 1162, 1162; 56 KiB: 1589, 1579, 1583, 1582, 1581, 1594, 1696, 1590, 1682; 64 KiB: 1927, 1924, 1925, 1931, 1925, 1946, 1939, 1935, 1927.
Totales por muestra después (ms): 8 KiB: 1.09, 1.04, 1.03, 1.15, 1.03, 1.39, 1.02, 1.04, 1.03; 16 KiB: 1.99, 2.19, 2.05, 1.97, 1.96, 2.03, 1.94, 1.99, 1.96; 24 KiB: 2.90, 2.88, 2.85, 2.86, 2.85, 3.56, 3.17, 2.86, 2.92; 32 KiB: 3.86, 3.77, 3.75, 3.76, 3.79, 3.79, 3.89, 4.51, 3.81; 40 KiB: 5.64, 4.80, 4.85, 4.83, 4.88, 4.75, 4.83, 4.75, 4.76; 48 KiB: 6.32, 5.95, 5.68, 5.66, 5.67, 5.68, 5.72, 5.89, 5.69; 56 KiB: 7.32, 6.72, 6.70, 6.60, 6.60, 6.59, 6.60, 7.33, 6.61; 64 KiB: 23.08, 23.56, 22.80, 24.05, 23.53, 23.96, 22.76, 23.14, 22.96.

Lectura: donde el presupuesto no recorta (≤56 KiB), el total cae
entre ×36 y ×240 porque el parseo era casi todo el coste. A 64 KiB
el total cae ×83 (1927,4 → 23,1 ms): los dos parseos bajan de
1907 ms sumados a ≈3,4 ms, pero quedan las 11 pasadas de render del
presupuesto (≈19,4 ms en ambas versiones, sin tocar: BEG-066 ya
optimizó el escapado y esta tarea no cambia el presupuesto). La
medición es en proceso, sin socket; el camino stdio real queda
cubierto, sin cronometrar, por `tests/mcp_stdio.rs` en verde. Los
absolutos debug de esta tabla no son comparables con los del
microensayo `-O`, solo el antes/después dentro de cada tabla.

La sonda e2e tardó 58,77 s en total antes y 0,47 s después (todo el
test, debug), coherente con las tablas.

## Comandos

Desde la raíz del worktree (en solitario):

    CARGO_TARGET_DIR=$PWD/target cargo test --bin begira -- corpus pantalla_completa
    CARGO_TARGET_DIR=$PWD/target cargo test

Resultado: corpus+pantalla 8 tests en verde; suite completa con
exit 0, 30 suites con resultado `ok`, 674 tests en verde en total
(481 unitarios del binario —incluidos los 2 nuevos de corpus—
y 193 de integración), 0 fallos, sin flakes que repetir en esta
corrida. Sin cambios de protocolo, sin backlog, sin push.
