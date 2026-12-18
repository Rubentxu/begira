# BEG-106 — Verificación: coste individual de cada prueba de la suite

Rama `fix/beg-106-coste`, base `abb86ae`. Sin push. Solo se tocó el
worktree de BEG-106; el repo `begira-home` y su backlog no se tocaron.

## Qué se implementó

- `lab/042-puertas/medir-tiempos.mjs` (nuevo): preload homólogo a
  `descubrir-nombres.mjs`. Cuando `BEG042_TIEMPOS` apunta a un JSONL
  temporal, envuelve `test`/`it` de `node:test`, cronometra cada cuerpo
  con `performance.now()` y anota `{fichero, nombre, duracion_ms,
  fallida}`. El error del cuerpo se relanza tal cual: el veredicto TAP
  no cambia.
- `lab/042-puertas/run-puertas.mjs` (modificado, el runner de BEG-094,
  sin crear otro): al ejecutar un nivel carga el preload, consume los
  registros contra el manifiesto declarado por (fichero, nombre) y los
  publica como `costes_pruebas` por nivel y `coste.ranking` global en
  el informe JSON, imprime una línea `coste_ms=…` por prueba ejecutada
  en la salida, y con el nuevo flag `--coste <ruta.md>` escribe el
  informe Markdown (ranking descendente, sumas por nivel frente a la
  pirámide y sección de coste cero declarado). Inventario, conteos,
  códigos de salida y parada entre niveles, intactos.
- `lab/042-puertas/informe-coste.md` (nuevo): ranking publicado de la
  medición de la suite completa (segunda corrida; ver comandos).

Declaraciones del método, también escritas en el informe generado:
la suma de costes individuales no es el muro del nivel (los ficheros
corren en paralelo y la suma lo puede superar), así que ambos valores
se declaran; el presupuesto de la pirámide se compara contra la suma,
con el mapeo puro↔básico (30–90 s), integración↔medio (2–5 min) y
conjunto↔pesado (5–15 min). Los tiempos son de este equipo
(bazzite-rubentxu, Xeon E5-2682 v4, 64 núcleos, Node v25.9.0), no
umbrales de otra máquina. La suma individual excluye la carga de
módulos y los ganchos de fichero; los subtests no se miden por separado
(la suite usa `test()` plano en el nivel superior).

## Resultados de la suite completa (corrida publicada)

Binario recompilado desde la base en este worktree (`cargo build`,
9,31 s); antes de cambiar nada, la base ya pasaba entera: puro 53/53
(480 ms de muro) e integración 19/19 (779 ms), exit 0.

| Nivel | Suma de costes (ms) | Muro (ms) | Presupuesto | Frente a la suma |
|---|---|---|---|---|
| puro (básico) | 124.359 | 491 | 30000–90000 | por debajo |
| integración (medio) | 772.556 | 760 | 120000–300000 | por debajo |
| conjunto (pesado) | 896.915 | 1251 | 300000–900000 | por debajo |

Las 72 pruebas se midieron (53/53 y 19/19 con coste). La más cara en
ambas corridas medidas fue `BEG-043 AC1: la lista inmediata
pre-concesión llega al anfitrión tras confirmar`
(integración, `background.test.mjs`): 330.635 ms en la primera y
329.897 ms en la segunda. En el nivel puro, la más cara de la corrida
`--nivel puro` fue `inspección correlaciona geometría, estilo, fuente,
variante, tema y regla` (`style-inspect.test.mjs`, 6.374 ms).

## Veredicto por criterio

### AC1 — Duración individual en la salida, sin cambiar inventario ni veredictos: CUMPLE

- La salida imprime una línea `coste_ms=<n> estado=<…> fichero=<…>
  prueba=<…>` por prueba ejecutada: 72 líneas en cada corrida completa
  (`grep -c coste_ms=` → 72) y 53 en la corrida `--nivel puro`.
- El informe JSON guarda `costes_pruebas` (53 puro + 19 integración) y
  `coste.ranking` (72 entradas).
- Veredictos idénticos a la base: antes del cambio, puro 53 ok e
  integración 19 ok (exit 0); después, en las dos corridas completas,
  puro `estado=ok … aprobadas=53 fallidas=0` e integración
  `estado=ok … aprobadas=19 fallidas=0` (exit 0). La puerta pura de
  referencia (`--nivel puro`) pasa tras el cambio.
- La rama de fallo del preload se ejercitó aparte con un mini-test
  temporal (una prueba que pasa y una asíncrona que falla a propósito):
  el TAP salió `ok 1` / `not ok 2` con exit 1, y el JSONL registró
  ambas (`fallida:false` 0.189 ms; `fallida:true` 6.433 ms). El
  veredicto no lo altera la medición.

### AC2 — Informe ordenado por coste descendente y sumas por nivel, reproducible en dos corridas: CUMPLE CON MATIZ DECLARADO

- El informe ordena las 72 pruebas por `duracion_ms` descendente (con
  desempate determinista por nivel, fichero y nombre) y suma por nivel:
  corrida 1, puro 149.101 ms e integración 837.678 ms; corrida 2,
  puro 124.359 ms e integración 772.556 ms.
- Reproducibilidad medida entre las dos corridas completas: mismo
  conjunto de 72 entradas; el nº 1 y los cuatro primeros son los mismos
  en el mismo orden (330.6→329.9, 83.6→79.3, 52.9→47.1, 48.3→46.9 ms);
  9 de los 10 primeros coinciden; pares en orden discordante:
  212 de 2556 (8,3 %), concentrados en pruebas de menos de 2 ms.
- Matiz, sin simular: el orden exacto de las 72 posiciones NO fue
  idéntico entre corridas (15/72 posiciones exactas) porque el jitter
  de medición intercambia pruebas casi empatadas. Lo reproducible es
  el conjunto, los totales por nivel (Δ ≈ 9 % en el conjunto), la
  cabeza del ranking y el mecanismo (mismos comandos, mismo informe);
  el orden fino entre micro-pruebas varía y así se declara.

### AC3 — Bloqueadas o no ejecutadas listadas con motivo y coste cero: CUMPLE

- Con `--sin-host --nivel integracion`: exit 2 (sin cambio), y el
  ranking declara las 72 pruebas sin ejecutar con `duracion_ms: 0`:
  19 `bloqueada` con el motivo del binario ausente y 53
  `no-ejecutada` por nivel no presente en la invocación. Ninguna
  omitida: el ranking siempre tiene 72 entradas contra el manifiesto.
- Con `--nivel puro`: las 19 de integración aparecen como
  `no-ejecutada` con su motivo en la sección «Sin coste» del Markdown.
- En la corrida completa publicada no hubo bloqueadas ni omitidas
  (72/72 medidas); la sección lo declara explícitamente con 0, no por
  ausencia de la sección.

### DoD — Suite completa medida y ranking publicado frente a la pirámide: CUMPLE

- Suite completa medida dos veces (comandos abajo), 72/72 pruebas con
  coste en ambas, exit 0 y veredictos intactos.
- Ranking y totales publicados en `lab/042-puertas/informe-coste.md`.
- Frente a la pirámide, ningún nivel se acerca a su tramo en este
  equipo: puro 124 ms frente a 30–90 s, integración 773 ms frente a
  2–5 min y conjunto 897 ms frente a 5–15 min (sumas; los muros son
  491 ms, 760 ms y 1251 ms). No hay cuello de botella frente a la
  pirámide; el coste individual más alto es una prueba de integración
  de ~0.33 s.

## Comandos ejecutados

```bash
# En el worktree, con TMPDIR dentro del worktree (/tmp al 100 %)
mkdir -p .tmp-beg106
cargo build   # binario desde la base abb86ae (target compartido global)
TMPDIR=$PWD/.tmp-beg106 node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro  # base: 53 ok
TMPDIR=$PWD/.tmp-beg106 node lab/042-puertas/run-puertas.mjs --sin-registro               # base: 53+19 ok, exit 0
node --check lab/042-puertas/run-puertas.mjs && node --check lab/042-puertas/medir-tiempos.mjs
TMPDIR=$PWD/.tmp-beg106 node lab/042-puertas/run-puertas.mjs --nivel puro --informe .tmp-beg106/puro-1.json --coste .tmp-beg106/puro-1.md
TMPDIR=$PWD/.tmp-beg106 node lab/042-puertas/run-puertas.mjs --sin-host --nivel integracion --informe .tmp-beg106/sinhost.json --coste .tmp-beg106/sinhost.md   # exit 2
TMPDIR=$PWD/.tmp-beg106 node lab/042-puertas/run-puertas.mjs --informe .tmp-beg106/todo-1.json --coste .tmp-beg106/todo-1.md   # corrida 1
TMPDIR=$PWD/.tmp-beg106 node lab/042-puertas/run-puertas.mjs --informe .tmp-beg106/todo-2.json --coste lab/042-puertas/informe-coste.md  # corrida 2 (publicada)
```

El directorio `.tmp-beg106` (capturas intermedias) se borró al cerrar;
no forma parte del cambio.

## Límites y no demostrado

- Dos corridas en un solo equipo: no se demuestra comportamiento en
  otra máquina ni con el binario en release.
- No se ejecutó la suite Rust (`cargo test`); no se tocó código Rust.
  El `cargo build` sí compiló el binario sin errores (2 warnings
  previos en `src/`, ajenos a este cambio).
- No se probó `--veces` ni una divergencia de manifiesto con el nuevo
  preload activo; esas rutas reutilizan el mismo `ejecutarNivel` y el
  descubrimiento de BEG-094 sin cambios, pero aquí no se midieron.
- Una prueba cuyo fichero no carga (fallo de import) no tiene cuerpo
  que medir: aparecería con coste cero y estado `no-medida` con su
  motivo, declarado en el informe; no se provocó ese caso.
