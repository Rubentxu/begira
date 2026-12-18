# BEG-118 — Verificación: coste completo de validación y redundancias

Medición del coste completo (preparación, ejecución y espera) por
nivel frente a la pirámide objetivo de la auditoría, mapa de garantías
con la redundancia degradada declarada antes de tocar nada, y huella
de corrida que llavea la única reutilización existente. Sin código
Rust tocado (el diff es Node + documentación) y sin push.

## Veredicto por criterio

| Criterio | Veredicto | Evidencia |
|---|---|---|
| AC1 — tres costes por nivel + pirámide + comparativa antes/después | **Cumple** | Cada nivel publica `preparacion_ms`, `ejecucion_ms`, `espera_ms`, su suma y el solape; el informe los compara con los objetivos 30 s / 2 min / 5 min. Tabla antes/después reproducible abajo. |
| AC2 — mapa garantía→comprobaciones; redundantes eliminadas/degradadas declarando cuáles | **Cumple** | `lab/042-puertas/mapa-garantias.md` (G1–G14, 72 casos) se commiteó antes de degradar (89cca68). Única redundancia: G2 (aserción de manifiesto ×3) degradada a artefacto reutilizable (ca332b8); el resto se retiene como complementario con motivo. Sin pérdida de cobertura: 53 + 19 = 72 se mantiene. |
| AC3 — reutilización por huella sin reuso silencioso | **Cumple en lo implementado; límite declarado** | `huella.mjs`: sha256 de código de pruebas + contrato + manifiesto/mapa + `Cargo.toml`/`Cargo.lock` + fixtures + binario (17 entradas, publicada en cada informe). La caché de descubrimiento solo se reusa con la misma huella; con huella distinta redescubre y lo declara (`reutilizado=false`), ejercitado en `comprobar-unidades`. La reutilización de veredictos entre invocaciones **no** está implementada: diseño fijado en la cabecera de `huella.mjs`, no simulado. |
| DoD — medición completa + redundancias publicadas con suite en verde y sin perder cobertura | **Cumple** | Puertas 53 + 19 ok (exit 0), `comprobar-unidades` ok, `cargo test --locked` 724 passed / 0 failed (30 suites ok; ver nota TMPDIR). |

## Definición operativa de los tres costes

- **Preparación**: fases previas al proceso del nivel — deriva de
  contratos (solo puro) + descubrimiento aplicado a ese nivel (0 y
  declarado cuando la caché de la invocación lo reusa) + comprobación
  del binario una vez por corrida, atribuida a integración.
- **Ejecución**: suma de las duraciones individuales de los cuerpos
  (`performance.now()`, BEG-106).
- **Espera**: muro del proceso `node --test` menos la ejecución,
  acotada a ≥ 0 (carga de módulos, cola del planificador, cierre).
- **Solape**: cuando la ejecución supera al muro del proceso, el
  exceso es paralelismo entre ficheros y se declara aparte; la suma
  de los tres costes supera entonces el muro del nivel en ese exceso.
- La compilación Rust no la paga este runner: se mide aparte
  (`cargo build`, abajo) y no entra en la preparación.

## Tabla de costes antes/después (ms, este equipo)

«Antes» = runner BEG-106 sobre la base 7f6779b (medía ejecución y
muro; preparación/espera no existían como magnitud). «Después» =
esta tarea. Mismo equipo, mismo binario (target compartido vía
`cargo metadata`), `TMPDIR` en el worktree, siempre `--informe`.

| Corrida | Nivel | Ejecución antes → después | Muro antes → después | Preparación después | Espera después | Suma 3 costes después | Objetivo |
|---|---|---|---|---|---|---|---|
| Completa | puro (53) | 120,69 → 118,18 | 480 → 474 | 223 | 130,82 | 472 | 30 000 (30 s, puros) |
| Completa | integración (19) | 791,86 → 772,34 | 775 → 749 | 40 | 0 (solape 24,34) | 812,34 | 300 000 (5 min, completa) |
| Completa | conjunto (72) | 912,55 → 890,52 | 1 255 → 1 223 | 263 | 130,82 | 1 284,34 | 330 000 |
| Seleccionada (`--ficheros src/webmcp.rs`) | puro (53) | 134,85 → 113,63 | 482 → 465 | 230 | 119,37 | 463 | 30 000 |
| Seleccionada | integración (7/19, 12 omitidas declaradas) | 620,57 → 611,13 | 642 → 630 | 43 | 17,87 | 672 | 120 000 (2 min, seleccionada) |
| Seleccionada | conjunto | 755,42 → 724,76 | 1 124 → 1 095 | 273 | 137,24 | 1 135 | 150 000 |

Preparación de compilación (fuera del runner): primera
`cargo build --locked` del worktree contra el target compartido
8,40 s (incremental con trabajo); segunda, no-op en caliente:
0,35 s. La auditoría no fija objetivo de compilación por nivel; se
declara como magnitud del entorno.

## Comandos de verificación

```sh
export TMPDIR="$PWD/.tmp"   # /tmp al 100 % en este equipo
node lab/042-puertas/run-puertas.mjs --informe .tmp/antes.json --coste .tmp/antes-coste.md
node lab/042-puertas/run-puertas.mjs --ficheros src/webmcp.rs --informe .tmp/antes-seleccion.json
node lab/042-puertas/comprobar-unidades.mjs
cargo build --locked
node lab/042-puertas/run-puertas.mjs --informe .tmp/despues.json --coste lab/042-puertas/informe-coste.md
node lab/042-puertas/run-puertas.mjs --ficheros src/webmcp.rs --informe .tmp/despues-seleccion.json
node lab/042-puertas/run-puertas.mjs --sin-host --sin-registro   # exit 2, bloqueada declarada
TMPDIR=/var/mnt/DiscoChino2-fast/tmp-beg118 cargo test --locked --no-fail-fast
```

Resultados: puertas completa exit 0 (puro ok 53/53, integración ok
19/19, ranking 72 con coste 72/72); seleccionada exit 0 (7/7, 12
omitidas con motivo); sin-host exit 2 con integración bloqueada y
tres costes a cero declarados; `comprobar-unidades` exit 0 (26
comprobaciones: selección, evaluación con tres costes sintéticos
prep 1 / ejec 4 / espera 6, ejecución real y huella —misma huella
reusa declarado, huella distinta redescubre—); `informe-coste.md`
regenerado con la sección de tres costes.

Nota TMPDIR para `cargo test`: con `TMPDIR` dentro del worktree,
3 pruebas de `findings_journey` fallan con «socket no apareció»
porque la ruta del socket Unix (109 caracteres) supera el límite
`sun_path` (~108). Es ambiental (longitud de ruta), no del diff
(sin Rust tocado): con un `TMPDIR` corto la suite completa pasa
(724 passed, 0 failed). Queda declarado para quien repita la
medición desde rutas largas.

## Redundancias (resumen; detalle en mapa-garantias.md)

- **G2 degradada**: aserción «manifiesto sin debugger ni
  host_permissions» copiada en `atspi-guide`, `ax-inspect` y
  `style-inspect` → artefacto único
  `extension/tests/produccion-intacta.mjs` (conjunción de las tres
  formas). Cada prueba conserva su tercera aserción distinta
  (`focus()` jamás; `content.js` no carga ax/style-inspect), por lo
  que no se borra ninguna prueba ni cambia el conteo. Ahorro de
  coste ≈ 0 (declarado); ganancia: una sola definición de la
  garantía. Probada en negativo (manifiesto con `debugger` → lanza)
  y en positivo (manifiesto real → aprobada).
- **Retenidas como complementarias** (no eliminables sin perder
  garantía): G1 no-emisión/no-recepción de valores, G9/G10
  clasificación frente a aceptación en el anfitrión, G11 ausencia
  sin gesto frente a ciclo con host, G12 identidad en JS frente a
  igualdad JS↔Rust. Severidad y motivos en el mapa publicado antes
  de tocar nada (commit 89cca68, degradación en ca332b8).

## Huella (AC3)

- Huella de las corridas «después»: `dedc2789905769b7…` (17
  entradas: 8 ficheros de prueba declarados + artefacto compartido,
  `puertas.json`, `mapa-impacto.json`, `docs/contratos.md`,
  `Cargo.toml`, `Cargo.lock`, 2 fixtures y el binario). Idéntica en
  completa y seleccionada (mismas entradas; cambia el plan, no el
  entorno) y reproducible entre llamadas (ejercitado).
- Límite honesto: entre invocaciones no se salta ninguna ejecución
  por huella (no hay reuso de veredictos que llavar todavía). Lo
  implementado hoy es la publicación de la huella en cada informe y
  la llave sobre la caché de descubrimiento, con el camino de
  huella distinta ejercitado en `comprobar-unidades`.

## Límites declarados (no simulados)

- **Replay semántico (30 s)**: sin nivel separado en el runner; la
  lógica pura Node actúa como replay sin host. No se inventa un
  nivel ni se le asigna tiempo.
- **UAT bajo demanda**: `cargo test` (`uat_journey.rs` y otros) se
  ejecuta como suite verde, sin presupuesto de pirámide.
- **Mapa Rust garantía a garantía**: inventariadas las familias por
  fichero en el mapa; el detalle aserción a aserción queda como
  paso fijado, fuera del presupuesto de esta tarea.
- **Presión de analizadores (BEG-031)**: existen artefactos previos
  en `lab/031-presion/`; su remedición no entra en el núcleo de
  BEG-118 (tres costes del runner) y no se ha ejecutado aquí.
- Los tiempos son de este equipo en estas corridas: evidencia de
  orden de magnitud y comparativa antes/después, no umbrales de
  otra máquina.
