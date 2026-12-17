# BEG-042 — Puertas rápidas y detección de host ausente

Mediciones de este equipo (anfitrión `bazzite-rubentxu`, Intel Xeon
E5-2682 v4, 64 núcleos, Node v25.9.0, cargo 1.99.0). Son evidencia de
orden de magnitud de esta máquina, no umbrales de otra.

## Mecanismo

- Manifiesto `extension/tests/puertas.json`: nivel puro (42 casos) y
  nivel integración (16 casos), por fichero y nombre de caso.
  La unión es disjunta y suma 58. Si un nombre cambia sin tocar el
  manifiesto, el conteo ejecutado por fichero no cuadra y la corrida
  se marca fallida (no se recorta cobertura en silencio).
- Ejecutor `lab/042-puertas/run-puertas.mjs` (ver
  `extension/tests/README.md`): comprueba el binario una vez por
  corrida (`BEGIRA_BIN`, si no `target/debug/begira`, si no el
  target-dir de `cargo metadata` resuelto una sola vez). Si falta,
  la integración termina bloqueada sin lanzar ningún test del nivel.
  Si existe, ejecuta los 16 casos dependientes. Ejecuta fichero a
  fichero y se detiene en el primer fichero con fallo real; si el
  nivel puro falla, la integración no arranca.
- `extension/tests/host-bin.mjs`: resolución y comprobación de
  ejecutabilidad compartidas y cacheadas por proceso para los tres
  ficheros mixtos (antes, cada uno resolvía por su cuenta).
- Sin tocar lógica de producción: solo tests, manifiesto, scripts
  e informes.

## Cinco corridas del mismo cambio (`corridas.jsonl`)

Binario: `/tmp/beg042-cargo-F6wmQ6/debug/begira` (el de la medición
fría; el target del repo no se tocó).

| Corrida | Puro: ejecutadas | Puro: fallidas | Puro: bloqueadas | Puro: ms | Integración: ejecutadas | Integración: fallidas | Integración: bloqueadas | Integración: ms |
|---|---|---|---|---|---|---|---|---|
| 1 | 42 | 0 | 0 | 1290 | 16 | 0 | 0 | 794 |
| 2 | 42 | 0 | 0 | 1322 | 16 | 0 | 0 | 764 |
| 3 | 42 | 0 | 0 | 1341 | 16 | 0 | 0 | 764 |
| 4 | 42 | 0 | 0 | 1338 | 16 | 0 | 0 | 791 |
| 5 | 42 | 0 | 0 | 1322 | 16 | 0 | 0 | 763 |

Estables en orden de magnitud: puro 1290–1341 ms e integración
763–794 ms en las cinco. La duración por nivel incluye el arranque
de un proceso `node --test` por fichero (8 en puro, 3 en integración).

Unión verificada también sin selección: una corrida directa
`node --test "extension/tests/*.test.mjs"` con el binario presente
dio `tests 58, pass 58, fail 0`.

## Caso sin host (`evidencia-sin-host.json` / `.txt`)

`node lab/042-puertas/run-puertas.mjs --sin-host`: el binario es una
ruta inexistente en un directorio temporal vacío; no se compila nada.

- Puro: ok, 42 ejecutadas, 0 fallidas, 1329 ms.
- Integración: bloqueada, 0 ejecutadas, 0 fallidas, 16 bloqueadas,
  0 ms de comprobación (una sola al inicio). Corrida completa: 1,42 s.
- Código de salida 2 (bloqueada), distinto de fallo (1).

## Fallo real detiene la integración (`evidencia-fallo-real.txt`)

Aserción inyectada en un test puro de `content.test.mjs` (origen
esperado cambiado; revertido tras capturar la evidencia): el nivel
puro quedó `fallida` con el primer fallo útil nombrado (fichero y
prueba), la integración quedó `no-ejecutada` y el código fue 1.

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
- La selección por nombre depende del manifiesto: renombrar un caso
  sin actualizar `puertas.json` se detecta como conteo que no cuadra
  (fallida), no como aprobado silencioso.
- Las duraciones guardadas son de esta máquina y esta corrida; el
  ejecutor no fija umbrales de tiempo.
