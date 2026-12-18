# BEG-115 — Verificación: separar selección, ejecución y evaluación

Separación de `lab/042-puertas/run-puertas.mjs` (1297 líneas) en tres unidades
con contratos explícitos, dejando el runner como orquestador fino. Sin servicios
ni crates nuevos; sin tocar `generar-contratos.mjs` (solo consumido).

| Unidad | Fichero | Responsabilidad | Contrato |
|---|---|---|---|
| Selección | `seleccionar.mjs` (287 líneas) | qué casos corren: manifiesto, mapa de impacto (BEG-110), `PlanNivel` | Entrada: manifiesto + mapa + tocados → `SelecciónImpacto` / `PlanNivel {nivel, ficheros, planificadas, subset}` |
| Ejecución | `ejecutar.mjs` (386 líneas) | cómo correrlos: binario una vez, descubrimiento, deriva de contratos (BEG-111), proceso `node --test` por nivel con medir-tiempos (BEG-106) | Entrada: `PlanNivel` + `{manifiesto, bin, raiz}` → `CrudoEjecucion` (`crudo` con TAP/estado/registros, o `precondicion-fallida` con rama) |
| Evaluación | `evaluar.mjs` (406 líneas) | qué significa el resultado: TAP, atribución, consumo de costes, veredicto de conteo, coste agregado (BEG-106) e informe Md | Entrada: `{plan, crudo}` → `ResultadoNivel` con la misma forma que antes, rama a rama |
| Orquestador | `run-puertas.mjs` (323 líneas, antes 1297) | CLI, equipo, composición por nivel, registro e informes | Compone: `planificarNivel → ejecutarNivelCrudo → evaluarNivel` |
| Comprobación propia | `comprobar-unidades.mjs` (142 líneas) | ejercita cada unidad por separado (AC3) | `node lab/042-puertas/comprobar-unidades.mjs` o `--comprobar-unidades` |

Los preloads existentes quedaron como frontera natural, sin cambios:
`descubrir-nombres.mjs` (82) y `medir-tiempos.mjs` (94) siguen siendo los
mecanismos de proceso; `generar-contratos.mjs` (642) se consume intacto.

## Comandos de verificación

Corridas antes/después con el mismo binario (`target` compartido vía
`cargo metadata`), `TMPDIR` dentro del worktre (`/tmp` al 100 %), siempre con
`--informe` para no tocar `corridas.jsonl` ni `ultima-corrida.json`:

```sh
export TMPDIR="$PWD/tmp-beg115"
node lab/042-puertas/run-puertas.mjs --informe tmp-beg115/antes-sin-flags.json    # y despues-*
node lab/042-puertas/run-puertas.mjs --ficheros src/webmcp.rs --informe tmp-beg115/antes-impacto.json  # y despues-*
node lab/042-puertas/run-puertas.mjs --sin-host --sin-registro
node lab/042-puertas/comprobar-unidades.mjs
node lab/042-puertas/run-puertas.mjs --comprobar-unidades
node lab/042-puertas/run-puertas.mjs --ficheros src/webmcp.rs --solo-seleccion
```

La comparativa se hizo con un script sobre los informes JSON (antes/despues,
ambas corridas) comparando, por nivel: estado, planificadas/ejecutadas/
aprobadas/fallidas/bloqueadas, claves de la forma del resultado, `contratos`,
`descubrimiento` (verificado, ficheros, casos por fichero), detalle por
fichero, conjunto de `(fichero, nombre, estado)` con coste y su positividad,
`impacto` completo, ranking (72) y sumas `(planificadas, con_coste, sin_coste)`.
Los valores `duracion_ms`/`coste_ms` varían entre corridas por naturaleza; se
comparan su presencia, positividad y orden de magnitud.

## Comparativa antes / después (DoD #1)

| Corrida | Puerta | Antes | Después | Veredicto |
|---|---|---|---|---|
| Sin flags (exit 0) | Pura | ok 53/53, `contratos verificado=true` | ok 53/53, `verificado=true` | idéntico |
| Sin flags | Integración | ok 19/19 | ok 19/19 | idéntico |
| Sin flags | Coste | ranking 72, registradas 72 (53+19) | ranking 72, registradas 72 (53+19) | idéntico (mismos conjuntos por prueba) |
| `--ficheros src/webmcp.rs` (exit 0) | Pura | ok 53/53, `verificado=true` | ok 53/53, `verificado=true` | idéntico |
| Impacto | Integración | ok 7/7, seleccionadas 7/19, omitidas 12 con motivo | ok 7/7, seleccionadas 7/19, omitidas 12 con motivo | idéntico |
| Impacto | Coste | ranking 72, registradas 60 (53+7) | ranking 72, registradas 60 (53+7) | idéntico |

Tiempos de la suite (mismo equipo; órdenes de magnitud equivalentes):

| Corrida | Muro puro antes → después (ms) | Muro integración antes → después (ms) | Suma de costes conjunto antes → después (ms) |
|---|---|---|---|
| Sin flags | 487 → 500 | 754 → 744 | 901,9 → 887,5 |
| Impacto | 487 → 491 | 642 → 623 | 732,0 → 730,5 |

Borde adicional tras la separación: `--sin-host` → exit 2, pura ok 53/53,
integración `bloqueada` 19/19 sin lanzar tests. Resultado del comparador:
`PARIDAD TOTAL` en las dos corridas (sin flags y con impacto).

## Veredicto por AC / DoD

- **AC1 — unidades separadas con contratos explícitos: CUMPLIDO.**
  `seleccionar.mjs` / `ejecutar.mjs` / `evaluar.mjs` con entradas/salidas
  nombradas (`PlanNivel`, `CrudoEjecucion`, `ResultadoNivel`); `run-puertas.mjs`
  opera solo compone (CLI, equipo, secuencia de niveles, registro) y ya no
  contiene la lógica de las tres (1297 → 323 líneas).
- **AC2 — mismos resultados funcionales: CUMPLIDO.** Pura 53 e integración 19
  (7 en impacto) con idénticos veredictos, recuentos, forma del informe,
  conjuntos de `coste_ms` por prueba, `contratos verificado=true` y coste
  declarado en sin flags y con `--ficheros`, según la tabla anterior.
- **AC3 — cada responsabilidad ejercitable sola: CUMPLIDO.**
  `comprobar-unidades.mjs` (también vía `run-puertas.mjs --comprobar-unidades`,
  exit 0): selección sola sin ejecutar (9 ok, incl. sin-cobertura → completa),
  evaluación sola con TAP grabado sin ejecutar nada (6 ok: ok, not ok y conteo
  corto), ejecución sola con el crudo de una prueba real sin veredicto (4 ok).
  `--solo-seleccion` sigue funcionando igual (exit 0, 7 seleccionadas, 12 omitidas).
- **DoD #1 — comparativa antes/después publicada: CUMPLIDO.** Tabla anterior
  con recuentos, veredictos y tiempos de la suite, más paridad estructural
  completa por comparador sobre los informes.

Nota: los informes JSON crudos de las corridas vivieron en `tmp-beg115/`
(`TMPDIR` del worktree, no versionado); el binario usado fue el mismo antes y
después (resuelto por `cargo metadata`). `generar-contratos.mjs` no se tocó.
