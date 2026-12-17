# BEG-042 — Puertas rápidas y detección de host ausente

Mediciones de este equipo (anfitrión `bazzite-rubentxu`, Intel Xeon
E5-2682 v4, 64 núcleos, Node v25.9.0, cargo 1.99.0). Son evidencia de
orden de magnitud de esta máquina, no umbrales de otra.

## Mecanismo

- Manifiesto `extension/tests/puertas.json`: nivel puro (42 casos) y
  nivel integración (16 casos), por fichero y nombre de caso.
  La unión es disjunta y suma 58.
- Descubrimiento antes de ejecutar (corrección sobre la primera
  entrega): cargar el fichero con `--test-name-pattern` y leer los
  nombres de los omitidos en TAP no funciona en Node v25.9.0 —
  verificado empíricamente, los casos filtrados no aparecen en la
  salida (`skipped 0`, solo el subtest del fichero). El ejecutor usa
  en su lugar el preload `lab/042-puertas/descubrir-nombres.mjs`
  bajo `--import`: envuelve `test`/`it` de `node:test` antes de que
  cargue el fichero, anota cada nombre registrado en un JSONL
  temporal y registra cada caso como omitido, sin ejecutar ningún
  cuerpo. Antes de ejecutar un nivel, el conjunto descubierto de
  cada fichero del nivel debe ser exactamente la unión
  puro+integración declarada para ese fichero, y el disco no debe
  tener ficheros `*.test.mjs` fuera del manifiesto. Cualquier
  divergencia —caso añadido, renombrado o borrado, fichero nuevo o
  ausente— marca el nivel fallida (0 ejecutadas) con exit 1 y un
  mensaje que nombra los nombres o ficheros en divergencia, antes
  de ejecutar el nivel. El conteo ejecutado por fichero tras la
  ejecución se sigue comprobando como segunda guarda.
- Ejecutor `lab/042-puertas/run-puertas.mjs` (ver
  `extension/tests/README.md`): comprueba el binario una vez por
  corrida (`BEGIRA_BIN`, si no `target/debug/begira`, si no el
  target-dir de `cargo metadata` resuelto una sola vez). Si falta,
  la integración termina bloqueada sin lanzar ningún test del nivel
  ni su descubrimiento. Si existe, ejecuta los 16 casos
  dependientes. Ejecuta fichero a fichero y se detiene en el primer
  fichero con fallo real; si el nivel puro falla, la integración
  no arranca.
- `extension/tests/host-bin.mjs`: resolución y comprobación de
  ejecutabilidad compartidas y cacheadas por proceso para los tres
  ficheros mixtos (antes, cada uno resolvía por su cuenta).
- Sin tocar lógica de producción: solo tests, manifiesto, scripts
  e informes.

## Cinco corridas del mismo cambio (`corridas.jsonl`, serie previa)

Serie de la primera entrega, generada con el ejecutor anterior a la
corrección; se conserva intacta sin reescribir. Binario:
`/tmp/beg042-cargo-F6wmQ6/debug/begira` (el de la medición fría; el
target del repo no se tocó entonces).

| Corrida | Puro: ejecutadas | Puro: fallidas | Puro: bloqueadas | Puro: ms | Integración: ejecutadas | Integración: fallidas | Integración: bloqueadas | Integración: ms |
|---|---|---|---|---|---|---|---|---|
| 1 | 42 | 0 | 0 | 1290 | 16 | 0 | 0 | 794 |
| 2 | 42 | 0 | 0 | 1322 | 16 | 0 | 0 | 764 |
| 3 | 42 | 0 | 0 | 1341 | 16 | 0 | 0 | 764 |
| 4 | 42 | 0 | 0 | 1338 | 16 | 0 | 0 | 791 |
| 5 | 42 | 0 | 0 | 1322 | 16 | 0 | 0 | 763 |

Estables en orden de magnitud: puro 1290–1341 ms e integración
763–794 ms en las cinco. Esas duraciones son del ejecutor previo:
no incluían el descubrimiento de nombres añadido en la corrección.

Tras la corrección, `corridas.jsonl` tiene una sexta línea: la
corrida limpia real posterior a las sondas (ver la sección de
corrección), con el binario `target/debug/begira` del worktree.
Esa misma corrida regeneró `ultima-corrida.json` (su entrada en
`corridas.jsonl` y `ultima-corrida.json` son el mismo informe).

Unión verificada también sin selección en la primera entrega: una
corrida directa `node --test "extension/tests/*.test.mjs"` con el
binario presente dio `tests 58, pass 58, fail 0`.

## Caso sin host (`evidencia-sin-host.json` / `.txt`)

`node lab/042-puertas/run-puertas.mjs --sin-host`: el binario es una
ruta inexistente en un directorio temporal vacío; no se compila nada.
Evidencia regenerada con el ejecutor corregido.

- Puro: ok, 42 ejecutadas, 0 fallidas, 2674 ms (incluye el
  descubrimiento de los 8 ficheros).
- Integración: bloqueada, 0 ejecutadas, 0 fallidas, 16 bloqueadas,
  0 ms de comprobación (una sola al inicio; el nivel no se descubre
  ni se ejecuta). Corrida completa: 2,77 s.
- Código de salida 2 (bloqueada), distinto de fallo (1).

## Fallo real detiene la integración (`evidencia-fallo-real.txt`)

Aserción inyectada en un test puro de `content.test.mjs` (origen
esperado cambiado; revertido tras capturar la evidencia): el
descubrimiento cuadró (los nombres no cambian), el nivel puro
quedó `fallida` con el primer fallo útil nombrado (fichero y
prueba; 23 ejecutadas, 22 aprobadas, 1 fallida, 1959 ms incluyendo
el descubrimiento), la integración quedó `no-ejecutada` y el
código fue 1. Evidencia regenerada con el ejecutor corregido.

## Corrección: adiciones no declaradas ya no aprueban en silencio

Defecto detectado por el supervisor sobre la primera entrega: la
selección por patrón desde el manifiesto ignoraba en silencio los
tests añadidos no listados (un test nuevo que fallaba dejaba la
corrida en 42/42 con exit 0). El conteo ejecutado solo cazaba
renombres o borrados de nombres listados, no las adiciones.

Sondas ejecutadas con el ejecutor corregido (cada una revertida
tras capturar su evidencia; salidas reales en los ficheros
citados):

1. Test nuevo que falla añadido a `content.test.mjs` (puro):
   corrida fallida, exit 1, nivel puro `fallida` con 0 ejecutadas
   y el detalle nombrando el nombre añadido; integración
   `no-ejecutada`. (`evidencia-sonda-adicion-fallida.txt` / `.json`)
2. Test nuevo que pasa añadido al mismo fichero: también fallida,
   exit 1, con el mismo mensaje — el manifiesto se actualiza
   deliberadamente, no en silencio.
   (`evidencia-sonda-adicion-aprobada.txt` / `.json`)
3. Renombre de un test listado de `content.test.mjs`, sin tocar el
   manifiesto: fallida, exit 1, nombrando tanto el nombre
   descubierto no declarado como el declarado no descubierto.
   (`evidencia-sonda-renombre.txt` / `.json`)
4. Sondas revertidas: corrida limpia completa con el binario del
   worktree (`target/debug/begira`): puro 42/42 ok (2629 ms),
   integración 16/16 ok (1259 ms), exit 0. Esa corrida real se
   añadió a `corridas.jsonl` (sexta línea) y regeneró
   `ultima-corrida.json`. (`evidencia-corrida-limpia.txt`)
5. Caso sin host: la integración sigue bloqueándose con 0 ms de
   comprobación y exit 2 (ver la sección anterior).

Sonda extra: un fichero `*.test.mjs` nuevo no declarado
(`sonda-extra.test.mjs`, ya borrado) también marca la corrida
fallida nombrando el fichero, exit 1.
(`evidencia-sonda-fichero-nuevo.txt`)

## Compilación Rust fría y caliente (`compilacion.json`)

Método declarado: la fría usa `CARGO_TARGET_DIR` temporal vacío
recién creado (`/tmp/beg042-cargo-F6wmQ6`); la caliente es el segundo
`cargo build` sobre ese mismo target. El `target/` del repo no se
creó ni se tocó.

| Medición | Duración |
|---|---|
| Fría (`cargo build`, target vacío) | 73671 ms |
| Caliente (`cargo build` incremental) | 173 ms |
| `cargo test` (mismo target ya caliente) | 28651 ms |

`cargo test` en caliente: 471 pruebas aprobadas en 29 suites según
los resúmenes «test result: ok» de la salida.

## Límites declarados

- La detención ante un fallo real es entre ficheros y entre niveles:
  dentro del fichero que falla, Node ejecuta el resto de casos
  seleccionados de ese fichero antes de detenerse el ejecutor.
- El descubrimiento corre por nivel antes de ejecutarlo y compara
  cada fichero del nivel contra su unión declarada. Si el binario
  falta, el nivel de integración se bloquea (exit 2) sin descubrirse:
  nada se ejecuta ni se aprueba en ese nivel, pero una divergencia
  solo en ese nivel no se nombra hasta que haya binario. En el
  corpus actual todos los ficheros de integración están también en
  puro, así que el descubrimiento puro los cubre.
- El descubrimiento carga cada fichero (su código de nivel superior
  sí se ejecuta, como en cualquier corrida) pero no ejecuta los
  cuerpos: los registra como omitidos. El corpus usa solo `test()`
  plano en el nivel superior; con `describe` anidado los nombres
  internos se descubrirían sin el prefijo de la suite y la
  divergencia resultante haría fallar la corrida en voz alta.
- El mecanismo depende de que el preload pueda envolver `test` en
  el `node:test` de esta versión (verificado en Node v25.9.0). Si en
  otra versión el envoltorio deja de aplicar o el preload falla, el
  descubrimiento no cuadra o el proceso de descubrimiento termina
  con error y la corrida sale fallida (exit 1), nunca aprobada por
  defecto. Las duraciones de nivel incluyen ahora el descubrimiento
  (un proceso `node --test` extra por fichero y nivel, ~150 ms por
  fichero en esta máquina).
- Las duraciones guardadas son de esta máquina y esta corrida; el
  ejecutor no fija umbrales de tiempo.
