# BEG-116 — Verificación: selección conservadora ante dependencias desconocidas

Hallazgo H07 de la auditoría del evolutivo `347d65a` sobre el modo impacto
(BEG-110, separado en BEG-115). Todo el cambio vive en la SELECCIÓN
(`lab/042-puertas/seleccionar.mjs` + cableado fino en `run-puertas.mjs`) y en
el mapa versionado; ejecución y evaluación no cambian. Sin flags de impacto
el comportamiento no cambia (ni se lee el mapa ni el inventario).

| Pieza | Fichero | Qué hace ahora |
|---|---|---|
| Resolución | `seleccionar.mjs` · `resolverFicherosImpacto` + `ficherosDelEstadoDeTrabajo` | Con `--diff`, además del diff contra `<ref>`, suma `git status --porcelain=v1 -z --untracked-files=all`: lo no rastreado, lo modificado/preparado sin commitear y ambos lados de un renombre cuentan como tocados (AC1). Con `--ficheros` solos no se invoca git. |
| Mapa | `mapa-impacto.json` | 119 ficheros ejercidos declarados: 69 en `ficheros` (24 previos + 33 `src/*.rs` restantes a las 19 de integración —los compila el binario que ejercitan— + 10 del propio runner y el mapa a las 19) y 50 en la nueva `fuera_cobertura` con motivo por fichero. |
| Completitud | `seleccionar.mjs` · `inventarioVigente` + `comprobarCompletitudMapa` | Inventario ejercido vigente vía `git ls-files --cached --others --exclude-standard` sobre `src/`, `extension/`, `wit/`, `docs/contratos.md`, `lab/042-puertas/`. Hueco = ejercido ni mapeado ni declarado fuera → suite completa, declarado (AC2). |
| Vacío | `seleccionar.mjs` · `vacioMotivo` en `seleccionarImpacto`/`imprimirImpacto` | En modo «seleccion» con 0 de integración, el motivo (sin tocados / solo fuera de cobertura / entradas vacías declaradas) se imprime antes de ejecutar; la pura corre siempre (AC3). |

## Comandos de verificación

Con `TMPDIR` dentro del worktree (`/tmp` al 100 %) y `--sin-registro` para no
tocar `corridas.jsonl` ni `ultima-corrida.json` versionados:

```sh
export TMPDIR="$PWD/.tmp-beg116"
node lab/042-puertas/comprobar-unidades.mjs                 # 29 ok
node lab/042-puertas/run-puertas.mjs --comprobar-unidades   # ídem vía puerta
node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro
# Fichero nuevo sin rastrear (caso 1):
printf '// Sonda BEG-116.\n' > extension/sonda-beg116.js
node lab/042-puertas/run-puertas.mjs --diff HEAD --sin-registro
rm extension/sonda-beg116.js
# Dependencia fuera del mapa, retirada a mano (caso 2): ver abajo.
# Selección acotada normal (caso 3):
node lab/042-puertas/run-puertas.mjs --ficheros src/webmcp.rs --sin-registro
node lab/042-puertas/run-puertas.mjs --ficheros extension/README.md --solo-seleccion  # AC3
node lab/042-puertas/run-puertas.mjs --sin-host --sin-registro
```

## Los tres casos del DoD (salidas reales recortadas)

**Caso 1 — fichero nuevo sin rastrear.** `extension/sonda-beg116.js` untracked
no lo ve `git diff HEAD`; con BEG-116 entra en tocados, sin cobertura y como
hueco del inventario → suite completa **ejecutada** (19/19) y declarada antes
de ejecutar:

```
impacto BEG-110: modo=completa ... ficheros_tocados=[extension/sonda-beg116.js]
  impacto AC3: sin cobertura del mapa: [extension/sonda-beg116.js] -> se ejecuta la suite completa
  impacto BEG-116 AC2: huecos de completitud del mapa contra el inventario ejercido: [extension/sonda-beg116.js] -> se ejecuta la suite completa
  impacto BEG-110: modo=completa integracion_seleccionadas=19 omitidas=0 sin_cobertura=[extension/sonda-beg116.js]
  puro:        estado=ok planificadas=53 ejecutadas=53 aprobadas=53
  integracion: estado=ok planificadas=19 ejecutadas=19 aprobadas=19
```

**Caso 2 — dependencia real ausente del mapa, corregida a mano en la demo.**
Se retiró a mano la entrada `extension/content.js` (dependencia real de
content/webmcp-content/web-delegate) del mapa en una copia temporal y se
restauró tras la demo (`git status` limpio). Las referencias restantes eran
válidas pero el mapa, incompleto: hueco AC2 + sin cobertura → completa
declarada (19/19 seleccionadas; demo con `--solo-seleccion`):

```
impacto BEG-110: modo=completa ... ficheros_tocados=[extension/content.js]
  impacto fichero=extension/content.js sin_cobertura=true pruebas_mapeadas=0
  impacto BEG-116 AC2: huecos de completitud del mapa contra el inventario ejercido: [extension/content.js] -> se ejecuta la suite completa
  impacto seleccionadas: puro=53/53 (puerta pura siempre) integracion=19/19 omitidas_integracion=0
```

**Caso 3 — diff normal con selección acotada.** `--ficheros src/webmcp.rs`,
ejecutado de verdad: pura completa 53/53, integración acotada 7/7 con las 12
omitidas declaradas con motivo, sin huecos contra el inventario real:

```
impacto BEG-110: modo=seleccion ... ficheros_tocados=[src/webmcp.rs]
  impacto seleccionadas: puro=53/53 (puerta pura siempre) integracion=7/19 omitidas_integracion=12
  puro:        estado=ok planificadas=53 ejecutadas=53 aprobadas=53
  integracion: estado=ok planificadas=7  ejecutadas=7  aprobadas=7
```

Extra AC3 (vacío justificado, no silencioso) — `--ficheros extension/README.md`:

```
  impacto BEG-116 AC2: fuera de cobertura declarado: fichero=extension/README.md motivo=documentación fuera de la suite de puertas: ...
  impacto BEG-116 AC3: selección de integración vacía, motivo declarado: solo ficheros fuera de cobertura declarados: [extension/README.md]; la puerta pura se ejecuta siempre completa
  impacto seleccionadas: puro=53/53 (puerta pura siempre) integracion=0/19 omitidas_integracion=19
```

## Recuentos

- `comprobar-unidades`: **29 ok, 0 fallos** (16 de selección previos y BEG-116
  AC2/AC3 + 3 AC1 en repo temporal + 6 de evaluación + 4 de ejecución).
- Puerta pura: **53/53 ok**, `contratos verificado=true`. Sin flags con
  `--sin-host`: pura 53/53 ok, integración `bloqueada` 19/19 declarada (sin
  impacto, el comportamiento es el previo).
- Mapa contra inventario real: **119 ejercidos = 69 mapeados + 50 fuera de
  cobertura, 0 huecos, 0 solapes, 0 motivos vacíos** (comprobado también en
  tiempo de ejecución por `comprobar-unidades` vía `git ls-files`).
- Árbol limpio tras las demos (sondas borradas, mapa restaurado, registros
  versionados intactos).

## Límite honesto

La completitud comprobada es a nivel de **fichero del inventario ejercido**,
operacionalización del AC2: detecta el fichero ejercido nuevo o la entrada
retirada (caso 2), pero no una arista fichero→prueba borrada dentro de una
entrada viva; esa corrección la sigue validando `cargarMapaImpacto` (toda cita
debe existir en el manifiesto), como antes. `fuera_cobertura` es una
declaración manual revisable: si una prueba futura pasa a cargar un fichero
declarado fuera, hay que moverlo a `ficheros` en el mismo cambio. La deriva en
el otro sentido sí se corta en voz alta: declarar fuera un fichero ausente del
inventario vigente es error de carga.

## Veredicto por AC / DoD

- **AC1 — lo no rastreado/modificado sin commitear cuenta y, sin mapa,
  completa: CUMPLIDO.** Caso 1 ejecutado (19/19) + unidad en repo temporal
  (untracked y modificado entran con `--diff`; con `--ficheros` no se toca git).
- **AC2 — completitud contra el inventario vigente, hueco declarado:
  CUMPLIDO.** 119/119 declarados; caso 2 (entrada real retirada a mano)
  detectado como hueco con suite completa; `huecos_mapa` viaja en el informe.
- **AC3 — ninguna selección vacía silenciosa, motivo antes de ejecutar y pura
  siempre: CUMPLIDO.** `vacioMotivo` por causa (sin tocados, fuera de
  cobertura, entradas vacías), impreso por `imprimirImpacto` antes de ejecutar
  nada; `planificarNivel("puro")` sigue siempre entero (test explícito).
- **DoD #1 — los tres casos demostrados, suite completa declarada en los dos
  primeros: CUMPLIDO** (caso 1 además ejecutado 19/19; caso 2 en
  `--solo-seleccion` con el mapa restaurado tras la demo).
