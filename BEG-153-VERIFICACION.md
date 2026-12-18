# BEG-153 — Verificación de la reducción de duplicidades (OPT-01)

Rama `refactor/beg-153-complejidad` sobre base `18c0068`, en el
worktree `.worktrees/beg-153`. Sin push. Fuera de alcance y sin
tocar: `src/differential.rs`, `src/decision_compare.rs`,
`src/distill.rs` (worker BEG-151) y `src/attention.rs`.

## Método y línea base

Objetivo: módulos profundos tras interfaces pequeñas en un
único producto Rust, solo sobre duplicidades confirmadas con
evidencia (mismo código/concepto repetido), nunca por tamaño.

Línea base ANTES de tocar nada, con target fresco
(`TMPDIR=/dev/shm/beg153`, `CARGO_TARGET_DIR=$PWD/target-beg153`):

```
cargo test --locked --no-default-features --bin begira -- \
  decision:: predict:: perception:: system2:: reflex:: voice:: wayland::
→ test result: ok. 141 passed; 0 failed; 0 ignored; 628 filtered out
```

Recuento por módulo (`--list`, base): decision 25, predict 24,
perception 23, system2 19, reflex 17, voice 13, wayland 20
(suma 141).

## Inventario confirmado y aplicado

| # | Duplicidad (evidencia en base 18c0068) | Después | Commit |
|---|---|---|---|
| 1 | `valid_id` byte-idéntica ×4: decision.rs:137, predict.rs:144, system2.rs:148, reflex.rs:136 | Una sola en `decision` (`pub(crate)`); el resto importa | 31f2e6b |
| 2 | `MAX_ID_LEN = 64` literal ×3 en el alcance: decision.rs:125, predict.rs:136, reflex.rs:128 (system2 ya tomaba `decision::MAX_ID_LEN`) | Literal único en decision; predict/reflex reexportan (`pub use`), rutas públicas conservadas | 31f2e6b |
| 3 | `fnv1a` byte-idéntica ×2: decision.rs:145, system2.rs:156 | Una sola en `decision` (`pub(crate)`) | 31f2e6b |
| 4 | `run_with_deadline` byte-idéntica ×2: perception.rs:1352, voice.rs:354 (los comentarios se cruzaban) | Módulo nuevo `src/childproc.rs` (precedente `jsonwire`, BEG-066); misma política y códigos | 8407576 |
| 5 | Escapado JSON reimplementado: wayland.rs:807 `json_escape_into` con las reglas exactas de `evidence::json_string` (los otros seis módulos ya lo reutilizaban) | Delega en `evidence::json_string` quitando comillas; firma conservada, salida byte a byte idéntica | c3e3c7d |
| 6 | Cuantil `1.959964` literal ×2 en predict.rs:524 y :675 | Constante única `Z_95` | dce19a5 |
| 7 | Esqueleto de los tres dobles de perception repetido: campos + `new`/`with_latency_ms`/`declare`/`declare_ref`/contadores y el recorrido de `decide` (OCR :676, OmniParser :785, Dexter :897; ~24 líneas comunes por `decide`) | `DoubleBase<I>` + conductor `settle_double` privados en perception; cada doble conserva su API pública y su lógica por pregunta | c8e768d |

Correcciones de seguimiento, con su evidencia al ejecutarlas:
`a5fb26c` (warning `unused_imports` en el reexporte de predict,
sin consumidor interno) y `963be49` (mapa de impacto y suite
contractual: ver «Fallos reales encontrados» abajo).

## Contrato público

No cambia ninguna ruta pública de Rust:
`decision::MAX_ID_LEN`, `predict::MAX_ID_LEN` y
`reflex::MAX_ID_LEN` siguen resolviendo al mismo valor 64
(`distill.rs`, fuera de esta oleada, compila sin cambios
importando `reflex::MAX_ID_LEN`). Lo nuevo es interno:
`valid_id`/`fnv1a` pasan a `pub(crate)` en decision,
`crate::childproc` es un módulo interno nuevo, y
`DoubleBase`/`settle_double` son privados de perception.
La superficie pública de los tres dobles (new,
with_latency_ms, declare, declare_ref, calls,
questions_seen) conserva firmas; su consumidor externo
`seam_measure.rs` compila sin cambios. Cada cambio está
documentado en el sitio de la definición/reexportación y en
la cabecera de `childproc.rs`. Ningún test existente cambió
su aserción ni su código: `git diff 18c0068..HEAD -- src/`
no toca ninguna región `#[cfg(test)]`.

## Medición de la reducción

Responsabilidades (definiciones únicas en el alcance):
`valid_id` 4→1, `MAX_ID_LEN` literal 3→1, `fnv1a` 2→1,
`run_with_deadline` 2→1 copia en módulo (2→1 definición),
reglas de escapado JSON 2→1, literal `1.959964` 2→1,
esqueleto de doble 3→1. Líneas: los siete módulos pasan de
18327 a 18283 (−44) y el módulo nuevo aporta 42: neto −2.
El neto es casi cero porque cada fusión documenta su
fuente única; la reducción real es de definiciones que
podían derivar, no de líneas. Coste nuevo declarado:
`json_escape_into` delega con una `String` temporal por
escape en rutas frías de sonda/informe (sin impacto medido
y sin cambio observable).

## Verificación ejecutada (después, mismo comando)

```
$ TMPDIR=/dev/shm/beg153 CARGO_TARGET_DIR=$PWD/target-beg153 \
  cargo test --locked --no-default-features --bin begira -- \
  decision:: predict:: perception:: system2:: reflex:: voice:: wayland::
test result: ok. 141 passed; 0 failed; 0 ignored; 628 filtered out
```

Idéntico a la base: 141 y mismos 628 filtrados. Recuento por
módulo tras el refactor: 25/24/23/19/17/13/20, sin cambios.
Verificaciones intermedias por bloque: A+B 85/85
(decision+predict+system2+reflex), C 36/36
(perception+voice), D+E 44/44 (wayland+predict), F 23/23
(perception).

```
$ node lab/042-puertas/run-puertas.mjs --nivel puro
→ exit 0; corrida: nivel puro, fallo_real=None, 53 puros
  planificados; coste conjunto 504 ms (objetivo 330000)
$ node lab/042-puertas/comprobar-unidades.mjs
→ exit 0, 50 ok (ver fallos reales abajo)
$ node lab/042-puertas/generar-contratos.mjs --check
→ exit 0: docs/contratos.md al día (14 mensajes entrantes,
  16 respuestas, 14 funciones del JSON wire, 19 WIT)
```

### Fallos reales encontrados y corregidos

1. `comprobar-unidades` (1ª pasada): «mapa versionado
   completo contra git … huecos: src/childproc.rs». El mapa
   de impacto no conocía el fichero nuevo. Corregido en
   963be49 añadiendo su entrada como ejercido por los tests
   Rust de perception/voice (+24 líneas en el mapa).
2. `comprobar-unidades` (2ª pasada): la suite contractual
   falló en voz alta: «falta la cota MAX_ID_LEN en
   src/predict.rs». El extractor lee cotas literales del
   fuente declarado y la fuente única la había movido.
   Corregido en 963be49: lee la cota desde decision.rs;
   el valor declarado no cambia (64) y la ruta Rust
   `predict::MAX_ID_LEN` se conserva por reexportación.
   No es un cambio de aserción sobre comportamiento: es el
   extractor siguiendo a su fuente de verdad declarada.

## Declarado como no compensado (intacto)

- `gdbus_call_detailed` (wayland.rs): comparte el patrón de
  sondeo con `run_with_deadline` pero su contrato es otro
  (devuelve detalle de `stderr` acotado `gdbus_*`, lee la
  salida tras esperar, sondea a 25 ms con `>`). Fusionarlo
  cambiaría errores observables.
- Aros acotados `VecDeque` por módulo (predict, reflex,
  wayland): cada uno vive dentro de una máquina de estados
  distinta (colas de puntuación, ventanas de correlación,
  anillo de deltas+FPS) con disparadores de expulsión
  distintos. No hay copia byte-idéntica; un genérico sería
  división estética.
- `render_probe_json` ×4 (predict/perception/voice/
  wayland): esquemas distintos por familia; lo compartido
  (el escapado) ya tenía fuente única y wayland (#5) se
  sumó a ella.
- `decision`: `SimulatedProvider` vs
  `LocalDeterministicProvider` comparten solo el montaje
  final del sobre, con fuentes distintas de revisión
  calculada y coste (guion con coste acumulado frente a
  hash con coste 0): extraerlo exigiría parametrizar casi
  todo el sobre.
- Proveedores reales de perception: repiten
  `declare`/`calls` con otra semántica (imágenes transitorias
  y `last_elapsed_ms` real, no latencia simulada); quedan
  fuera de `DoubleBase` a propósito.
- Copia residual fuera de alcance: `distill.rs` mantiene su
  propia `valid_id` (worker BEG-151; no se toca en esta
  oleada). Fuera de los siete módulos existen literales
  `MAX_ID_LEN=64` en `situation.rs`, `clipping.rs` y
  `mcpclient.rs`, y el predicado en `evidence::validate_text`
  (privado, con parámetros propios): no son OPT-01 aquí.

## Límites declarados

- Solo perfil ligero (`--no-default-features`): el perfil
  de distribución con wasmtime no se ejecutó en esta
  oleada; la conjunta cubre los módulos tocados, no la
  suite completa (628 tests filtrados no ejecutados aquí,
  igual que en la base).
- Los tests de `seam_measure::` (consumidor externo de
  `OcrDoubleProvider`) compilaron pero no se ejecutaron con
  estos filtros.
- El coste de compilación fría con target nuevo no se
  cronometró por separado; el tiempo de tests de la
  conjunta fue 1,28 s en la base y 1,27 s tras el refactor
  (misma máquina, mismo target incremental tras compilar).
- `NOT_RUN` no se usa como PASS en ningún punto: cada
  cifra de arriba procede de una ejecución real citada.
