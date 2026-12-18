# BEG-105 — Sesión capturada como fixture determinista de regresión

Reproducible con `bash lab/105-sesion-fixture/verificar_beg105.sh`.
Evidencia máquina de la reproducción compatible en
`resultado-reproduccion.json`; veredicto por AC/DoD en
`BEG-105-VERIFICACION.md` (raíz del repo).

## Alcance honesto (qué no existe aún)

El producto **no exporta una sesión completa como tal**: la
exportación real existente es por hallazgo (`begira.finding/1`,
`finding show --format json`, BEG-025/BEG-053) y la regresión de
BEG-058 reproduce **un** hallazgo. Esta tarea no crea un segundo
motor de navegador: define el formato de fixture de sesión
componiendo, en orden, categorías ya exportadas y versionadas, y
lo reproduce de forma pura (sin navegador real) reutilizando el
vocabulario de canal de BEG-088. La reejecución en navegador sigue
siendo el ejecutor de `lab/026-regresion/` (BEG-026/BEG-058); aquí
no se repite.

## Fixture (`sesion-fixture.json`, schema `begira.sesion-fixture/1`)

- `fixture_id`, `nota`, `origen_sesion` (descripción, fuentes y
  limitaciones declaradas) y `veredicto_registrado_global`.
- `eventos[]`, en orden de sesión (`seq` 1..n consecutivos, `id`
  únicos). Cada evento declara, como exige AC3:
  - `categoria`: `puerta-corrida` | `hallazgo-exportado` |
    `escenario-regresion` | `regresion-resultado`.
  - `origen`: `ruta` y `selector` de la fuente versionada,
    `sha256_fichero_fuente` de ese fichero al capturar y, si aplica,
    `comando_captura`.
  - `version`: versión/esquema de la fuente (p. ej.
    `begira_version`/`app_version` del hallazgo, corrida y `node`
    de la puerta, `revision_git` de la regresión).
  - `canal`: `actor`/`medio`/`gesto` del vocabulario cerrado
    BEG-088 (`src/uat.rs`), tomados de la fuente; en la puerta se
    deriva con la regla única del repo para el canal `operator`
    (operator/terminal/teclado) porque la corrida se lanzó en la
    terminal del operador.
  - `payload`: el JSON real embebido tal cual de la fuente.
  - `huella_payload`: sha256 del JSON canónico del payload
    (claves ordenadas, separadores compactos, UTF-8).
  - `veredicto_registrado`: veredicto al capturar, extraído de los
    campos de la propia fuente (`PASS`/`FAIL` en puerta y regresión;
    `VALIDO`/`INVALIDO` en hallazgo y escenario).

La captura (`capturar_sesion.py`, sin reloj: las marcas son las
de las fuentes) compone cuatro eventos reales:

| seq | id | categoría | fuente versionada |
|---|---|---|---|
| 1 | `puerta-pura-capturada` | `puerta-corrida` | `capturas/puerta-pura-capturada.json`, corrida real de hoy (`--nivel puro --sin-registro --informe`, 53/53) |
| 2 | `hallazgo-exportado-beg058` | `hallazgo-exportado` | `lab/026-regresion/hallazgo-exportado.json` (exportación real BEG-058) |
| 3 | `escenario-vinculado-beg058` | `escenario-regresion` | `lab/026-regresion/escenario.json` |
| 4 | `regresion-beg058` | `regresion-resultado` | `lab/026-regresion/resultado.json` (veredicto PASS BEG-058) |

## Reproducción (`reproducir_sesion.py`, puro, solo stdlib)

1. **Validación previa (AC3)**, antes de ejecutar evento alguno:
   esquema, identidad del fixture, origen de la sesión y, por
   evento, origen/versión/canal/payload/veredicto registrados,
   `seq` consecutivos, `id` únicos y `huella_payload` coincidente
   con el payload. Incompleto o manipulado sin actualizar la
   huella → `RECHAZADO_INCOMPLETO`, `eventos_ejecutados=0`, sin
   navegador, salida 2.
2. **Recómputo por categoría** desde el payload embebido:
   - `puerta-corrida`: cada nivel en estado `ok`, sin fallo real, y
     las sumas por fichero (aprobadas/ejecutadas/planificadas)
     igualan lo declarado, con 0 fallidas y 0 bloqueadas.
   - `hallazgo-exportado`: esquema `begira.finding/1`, versiones,
     identidad, paso, canal en vocabulario, reproducción no vacía
     y `hechos.outcome` presente.
   - `escenario-regresion`: esquema y vínculo completos en
     vocabulario; además, identidad/paso/ejes contra el evento
     hallazgo de la misma sesión.
   - `regresion-resultado`: todos los `checks` superados, hallazgo
     sin cambios y veredicto de la fuente `PASS`; además, identidad/
     paso/ejes contra el hallazgo de la sesión.
3. **Comparación (AC1/AC2)**: veredicto reproducido contra el
   registrado por evento y global (`PASS` si todo es `PASS`/`VALIDO`).
   Si difieren, `DIVERGENCIA` (salida 1) con el primer evento
   divergente por `seq`: id, categoría, campo exacto
   (p. ej. `payload.checks[3].ok (...)`), esperado y obtenido. El
   fixture jamás se escribe: el resultado declara su sha256 antes y
   después (`sin_cambios`).

Salidas: `0` PASS, `1` DIVERGENCIA, `2` RECHAZADO_INCOMPLETO.
Sin navegador real en ningún camino (`navegador_lanzado=false`).

## Límites declarados

- No hay exportación de sesión completa en el producto: el fixture
  compone categorías exportadas por separado (puerta, hallazgo,
  escenario, regresión), enlazadas por la identidad/paso/ejes que
  BEG-058 ya usa entre hallazgo y regresión. Cuando exista una
  exportación de sesión nativa, este formato deberá migrar a ella
  en vez de componer.
- La reproducción es **del veredicto registrado sobre los payloads
  capturados**, no una reejecución de las acciones originales: no
  vuelve a correr la puerta como parte del replay (la corrida del
  evento 1 es la captura real versionada y la verificación corre
  la puerta pura actual como referencia separada) ni abre las
  páginas de BEG-026. Que el comportamiento siga vivo es trabajo
  del ejecutor con navegador de BEG-058, no de este replay puro.
- El hallazgo embebido es el artefacto sintético de laboratorio de
  BEG-058 (`locate-project`/`confirm-folder`, sin defecto de campo
  real), con su vínculo y su regresión ya versionados; lo que
  BEG-105 prueba es el mecanismo fixture→replay→veredicto.
- El canal del evento puerta es derivado (regla única del repo),
  no observado en la corrida: la puerta no registra gesto.
- `sha256_fichero_fuente` es procedencia al capturar, no una
  dependencia en tiempo de replay: el fixture se reproduce sin las
  fuentes presentes.
