# BEG-110 — Verificación: ejecutar solo las pruebas afectadas por el cambio

Veredicto global: **cumple AC1, AC2, AC3 y el DoD**. Sobre el runner
existente (`lab/042-puertas/run-puertas.mjs`, sin crear otro y sin
cambiar sus veredictos por defecto) se añade la selección por impacto:
un mapa versionado fichero→pruebas y un modo `--diff`/`--ficheros` que
imprime seleccionadas y omitidas con motivo **antes** de ejecutar. La
puerta pura (53) corre siempre completa en este modo; un fichero tocado
sin entrada en el mapa ejecuta la suite completa y declara la ausencia.

Rama `fix/beg-110-impacto`, base `b1ee6c3`. Sin push. Solo se tocó el
worktree de BEG-110; el repo `begira-home` y su backlog no se tocaron.

Commits (cabeceras ≤100):

- `3d2a974 feat(beg-110): mapa fichero-pruebas para la selección por impacto` — `lab/042-puertas/mapa-impacto.json` (24 entradas, 310 claves, 0 colgantes contra el manifiesto al generarlo).
- `773ec0a feat(beg-110): modo impacto en el runner de puertas con --diff/--ficheros` — el modo en `run-puertas.mjs` (+310/−10).
- Este fichero va en el commit siguiente (`docs(beg-110): …`).

## Qué se implementó

- `lab/042-puertas/mapa-impacto.json` (nuevo, junto al runner): cada
  entrada declara las pruebas «fichero.test.mjs::nombre» que un cambio
  en ese fichero puede afectar, con la nota de la relación (carga por
  `vm`/`readFileSync` en los tests, o el binario `begira tab-host` para
  el lado Rust). Los contratos compartidos de BEG-111
  (`src/tabhost.rs`, `src/jsonwire.rs`, `src/main.rs`) mapean a las 19
  de integración (todos sus consumidores); `extension/background.js` y
  `extension/content.js` mapean a sus consumidores JS y de integración;
  `wit/analyzer.wit` y `docs/contratos.md` mapean a 0 pruebas a
  propósito: los cubre siempre la red pura (deriva de contratos).
- `run-puertas.mjs` (modificado): con `--diff <arg-git>` (ficheros de
  «git diff --name-only <arg>»; una revisión compara el árbol de
  trabajo con ella y no ve los no rastreados; «A..B» compara extremos)
  o con `--ficheros <a,b>`, resuelve los tocados, valida el mapa contra
  el manifiesto (clave inexistente ⇒ exit 1) e imprime antes de
  ejecutar nada: modo, ficheros tocados con `sin_cobertura` y
  `pruebas_mapeadas`, seleccionadas de integración y omitidas con su
  motivo. Ejecuta el puro entero y solo el subconjunto de integración
  seleccionado (en el informe JSON quedan `impacto.*` y, en el ranking
  de BEG-106, las omitidas con estado `omitida` y su motivo). Sin
  `--diff` ni `--ficheros` el comportamiento no cambia (sin bloque
  `impacto` en el informe, veredictos idénticos). `--solo-seleccion`
  lista y sale 0 sin ejecutar; el modo no se combina con `--nivel`
  (exit 1 en voz alta). El descubrimiento de nombres y la deriva de
  contratos siguen comprobando la suite entera en ambos niveles.

## Comparador y demostraciones (tiempos medidos)

Suite completa en esta máquina (Node v25.9.0, binario presente), antes
del cambio y después (sin flags): puro 53 ok e integración 19 ok,
exit 0 en ambas. La corrida tras el cambio (comparador de abajo):
puro muro 495 ms (suma de costes 117.776 ms), integración muro 756 ms
(suma 786.732 ms), conjunto por suma 904.508 ms; muro de niveles
1251 ms. Una corrida por demostración, el mismo día y equipo.

| Demo | Ficheros tocados | Integración | Omitidas | Muro niveles | Ahorro de muro | Ahorro de suma |
|---|---|---|---|---|---|---|
| D1 AC1 `e1b62a9^..e1b62a9` | `extension/style-inspect.js` | 0/19 (plan 0) | 19 | 479 ms | 772 ms (62 %) | 783.055 ms |
| D1b AC1 `--ficheros src/web_delegate.rs` | `src/web_delegate.rs` | 5/19 | 14 | 686 ms | 565 ms (45 %) | 742.709 ms |
| D2 AC2 `214794c^..214794c` | `extension/content.js`, `src/main.rs`, `src/tabhost.rs`, `src/web_delegate.rs` | 19/19 | 0 | 1277 ms | 0 (selección completa) | 0 |
| D3 AC3 `41d818f^..41d818f` | `src/process.rs` | 19/19 (completa) | 0 | 1255 ms | 0 (por diseño) | 0 |

Las sumas son las de BEG-106 (cuerpos medidos; los ficheros corren en
paralelo, por eso difieren del muro). El ahorro de suma en D1/D1b es
casi todo el cuerpo de la integración omitida (786.732 ms en el
comparador). Los tres diffs D1/D2/D3 son commits reales existentes de
un solo propósito (se toma su lista de ficheros; la selección es por
fichero, no se re-ejecuta código histórico). D1b usa `--ficheros` con
un fichero real presente. Durante D1b se cazó y corrigió un borde:
lanzar un fichero de-test sin casos coincidentes emite en Node una
pseudo-prueba «ok» por fichero que descuadraba el conteo (7 contra 5);
en modo impacto solo se lanzan los ficheros con casos seleccionados.

## Veredicto por criterio

### AC1 — Diff acotado a un módulo: sus pruebas + puerta pura, omitidas declaradas: CUMPLE

- D1 (`e1b62a9`, solo `extension/style-inspect.js`, commit real
  «fix(estilos): propuesta sin referencia identificable…»): imprime
  `modo=seleccion … pruebas_mapeadas=17`, `puro=53/53 (puerta pura
  siempre) integracion=0/19 omitidas_integracion=19` y las 19 líneas
  `impacto omitida:` con motivo, **antes** de la línea `BEG-042 corrida`.
  Ejecuta puro 53 ok (478 ms) e integración `planificadas=0
  ejecutadas=0` (1 ms); en el ranking, 53 `aprobada` + 19 `omitida`.
  Exit 0. Ahorro frente a la suite completa: 772 ms de muro (62 %) y
  783.055 ms de suma. Las 17 del módulo son subconjunto de la red pura,
  que corre entera como manda el diseño.
- D1b (`src/web_delegate.rs`, módulo del anfitrión): selecciona y
  ejecuta exactamente sus 5 de integración (209 ms, suma 44.664 ms),
  omite y declara las 14 restantes (background 10 + webmcp 4); puro 53
  ok. Exit 0; 58 líneas `coste_ms=` (53+5). Ahorro: 565 ms de muro.

### AC2 — Contrato compartido: también sus consumidores registrados: CUMPLE

- D2 (`214794c`, commit real de delegación web: `content.js`,
  `main.rs`, `tabhost.rs`, `web_delegate.rs`): los cuatro con
  `sin_cobertura=false`; selección de integración 19/19 y omitidas 0.
  Es decir, tocar el contrato `src/tabhost.rs` selecciona a *todos* sus
  consumidores registrados (background 10, web-delegate 5, webmcp 4),
  no solo a las pruebas del fichero vecino. Puro 53 ok e integración
  19 ok, exit 0. Ahorro 0, declarado: en un contrato el impacto es la
  suite de integración entera.
- Listado sin ejecutar: `--ficheros src/jsonwire.rs --solo-seleccion`
  ⇒ `integracion=19/19 omitidas_integracion=0`, exit 0. El JSON wire es
  contrato compartido del anfitrión (BEG-111) y cruza toda la
  integración por stdio.

### AC3 — Sin cobertura del mapa: suite completa y ausencia declarada: CUMPLE

- D3 (`41d818f`, commit real «fix(beg-099)…» que solo toca
  `src/process.rs`, sin entrada en el mapa): imprime
  `impacto AC3: sin cobertura del mapa: [src/process.rs] -> se ejecuta
  la suite completa`, modo `completa`, y ejecuta puro 53 ok +
  integración 19 ok (exit 0), con `impacto.sin_cobertura=["src/process.rs"]`
  en el informe. Nada omitido en silencio. Lo mismo aplica a cualquier
  fichero no mapeado (p. ej. el propio runner o un `BEG-*-VERIFICACION.md`):
  el defecto es conservador, suite entera.

### DoD — Tres diffs reales midiendo el tiempo ahorrado: CUMPLE

La tabla de arriba: D1 (módulo puro, −62 % de muro), D1b (módulo host,
−45 %), D2 (contrato, 0 % por diseño con sus consumidores seleccionados)
y D3 (sin mapear, 0 % por diseño con la ausencia declarada); cada una
con recuentos, muros y sumas medidos frente a la suite completa del
comparador (1251 ms de muro, 904.508 ms de suma). Apoyos ejecutados:
sin flags tras el cambio, 53+19 ok exit 0 y 72 líneas `coste_ms=` como
en la base (sin bloque `impacto`); `--sin-host` con impacto en
`src/web_delegate.rs` sale 2 con puro 53 ok, integración `bloqueadas=5`
(las seleccionadas; ranking: 53 aprobadas, 14 omitidas, 5 bloqueadas);
errores en voz alta (exit 1): `--solo-seleccion` sin diff,
`--nivel`+impacto y `--diff` con referencia inexistente.

## Comandos ejecutados

```bash
# En el worktree, TMPDIR dentro de él (/tmp al 100 %)
mkdir -p .tmp-beg110
TMPDIR=$PWD/.tmp-beg110 node lab/042-puertas/run-puertas.mjs --sin-registro --informe .tmp-beg110/base-completa.json   # base: 53+19 ok
node --check lab/042-puertas/run-puertas.mjs
TMPDIR=$PWD/.tmp-beg110 node lab/042-puertas/run-puertas.mjs --ficheros src/web_delegate.rs --solo-seleccion              # lista, exit 0
TMPDIR=$PWD/.tmp-beg110 node lab/042-puertas/run-puertas.mjs --sin-registro --informe .tmp-beg110/full-final.json         # regresión sin flags: 53+19 ok
TMPDIR=$PWD/.tmp-beg110 node lab/042-puertas/run-puertas.mjs --diff e1b62a9^..e1b62a9 --sin-registro --informe .tmp-beg110/d1-modulo.json
TMPDIR=$PWD/.tmp-beg110 node lab/042-puertas/run-puertas.mjs --ficheros src/web_delegate.rs --sin-registro --informe .tmp-beg110/d1b-webdelegate.json
TMPDIR=$PWD/.tmp-beg110 node lab/042-puertas/run-puertas.mjs --diff 214794c^..214794c --sin-registro --informe .tmp-beg110/d2-contrato.json
TMPDIR=$PWD/.tmp-beg110 node lab/042-puertas/run-puertas.mjs --diff 41d818f^..41d818f --sin-registro --informe .tmp-beg110/d3-sinmapa.json
TMPDIR=$PWD/.tmp-beg110 node lab/042-puertas/run-puertas.mjs --sin-host --ficheros src/web_delegate.rs --sin-registro --informe .tmp-beg110/sinhost-impacto.json   # exit 2
```

El directorio `.tmp-beg110` (capturas intermedias) se borró al cerrar;
no forma parte del cambio.

## Límites y no demostrado

- El mapa es manual y versionado: cubre los ficheros que la suite Node
  ejerce (cargas `vm`/`readFileSync` y el anfitrión `tab-host`). Todo
  lo demás (`src/*.rs` que la suite Node no cruza, el propio runner,
  docs) no tiene entrada y dispara la suite completa: seguro, pero sin
  ahorro. Mantener el mapa al añadir módulos es tarea del cambio que
  los introduce; la guarda de claves colgantes del runner (exit 1) está
  implementada pero no se provocó en corrida (validación al generar:
  310/310 claves contra el manifiesto).
- La puerta pura corre siempre entera: el ahorro posible es solo la
  integración (muro ~756 ms del comparador) y el descubrimiento de la
  suite entera se paga en cada corrida con impacto. Con cambios de
  contrato no hay ahorro de integración, por diseño.
- `--diff <rev>` no ve ficheros no rastreados (para esos,
  `--ficheros`); la selección es por nombre de fichero, insensible al
  contenido del diff (un comentario selecciona igual que un cambio de
  lógica en el mismo fichero).
- Una corrida por demostración en un solo equipo: los ahorros son de
  orden de magnitud (las sumas de BEG-106 varían entre corridas), no
  umbrales. No se ejecutó la suite Rust (`cargo test`); el diff no toca
  código Rust ni de la extensión (el binario usado es el global
  compartido, sin recompilar). `--veces` con impacto reutiliza la misma
  selección, pero no se midió una segunda corrida de `--veces`.
