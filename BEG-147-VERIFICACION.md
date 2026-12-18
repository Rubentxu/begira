# BEG-147 — Verificación: percepción real bajo demanda

OmniParser, Dexter y el OCR real ejercitados por la ruta de
percepción cuando el entorno los provee, con identidad,
versión y coste declarados; los dobles siguen etiquetados y
nunca cuentan como modelo real. Donde el modelo real no está,
`NOT_RUN` con la comprobación exacta que lo demuestra. Sin
descargas ni instalaciones. Toca `src/perception.rs` y, por
necesidad del registro de bases (ver «Desviación»), tres filas
en `src/ontology.rs`. No toca `src/wayland.rs`, `src/main.rs`
ni `src/seam_measure.rs`. Sin push.

- Base: `0b1ddc2` · Rama: `feat/beg-147-percepcion-real`
  (worktree `beg-147`, sin tocar `begira-home` ni otros
  worktrees).
- Código: `8d51e9f feat(beg-147): percepción real bajo
  demanda con NOT_RUN comprobado y degradación declarada` y
  este commit de documentación.
- Referencia previa: BEG-143 midió Tesseract real (162,6 ms
  de media, 2 muestras) sobre
  `tests/fixtures/beg-143/ocr-texto.png` y declaró sin pesos
  OmniParser/Dexter. Esta tarea refuerza esa ruta y crea la
  vía real simétrica para las tres clases.

## Veredicto por criterio

| Criterio | Veredicto | Evidencia |
|---|---|---|
| AC1 — OmniParser y Dexter reales cuando hay entorno; identidad, versión y coste declarados; dobles etiquetados que nunca cuentan como real | **Cumple con `NOT_RUN` declarado en este entorno** | Identidades separadas `double`/`real_model` con versión de contrato y coste de clase (`ProviderIdentity`, probado en `identidades_doble_y_real_separadas_con_costo`); proveedores reales por comando externo declarado (`OmniParserRealProvider`, `DexterRealProvider`) ejercitados en su mecánica completa (proceso, parseo JSON plano, puerta tipada, bases `decision.omniparser-real@v1` / `decision.dexter-real@v1`) con comandos guion de prueba. El modelo real en esta máquina es `NOT_RUN`: la sonda publica las cinco comprobaciones por clase (abajo). OCR real sí corre aquí (`tesseract-ocr`, binario 5.5.5). |
| AC2 — OCR con Tesseract medido sobre imágenes reales del entorno, con aciertos y límites | **Cumple** | Dos imágenes reales distintas: el PNG versionado `ocr-texto.png` (320×80, «hola begira», 2/2 tokens con confianza TSV) y el PGM sintético versionado en el test (3/3 palabras). Límites observados en esta máquina: tamaño (escala 1: 1/3), ruido (300 ‰ de píxeles invertidos: 0/3) e idioma (18 instalados; `spa` lee el fixture; idioma sin datos → `idioma_ausente`). Detalle en la tabla de límites. |
| AC3 — Proveedor ausente o fallido degrada a la vía básica declarando la pérdida, sin romper el núcleo | **Cumple** | Sin proveedor: `absent_declared`/`modelo_ausente` y selección `DegradedBasic` con `sin_proveedor:via_basica`. Solo doble: `DoubleOnly` con `sin_modelo_real:doble_etiquetado` (jamás presentado como real). Fallo del real: `proveedor_real_typed` degrada a `proveedor_real_fallo` con contador `provider_failures`, sin candidato y con la búsqueda semántica resolviendo en la misma corrida (probado en `seleccion_degrada_con_perdida_declarada` y `omniparser_real_ejercita_comando_y_degrada_si_falla`). |
| DoD — Evidencia atribuida (NOT_RUN no es PASS), pruebas proporcionales con coste y límites, contrato en cabecera | **Cumple** | Este documento atribuido a `8d51e9f` y a este entorno; la sonda y las pruebas distinguen medido de `NOT_RUN` siempre; 10 pruebas nuevas en `perception::` (21 en total) registrando elapsed, aciertos y límites; contrato público completo (descubrimiento, env vars, rutas, contrato de salida de comandos, degradación) en la cabecera de `src/perception.rs`. |

## Qué se comprobó en el entorno (sin instalar ni descargar)

Comandos exactos de esta corrida y su resultado literal:

```
$ command -v tesseract            → /usr/bin/tesseract
$ tesseract --version | head -1   → tesseract 5.5.5
$ tesseract --list-langs | head -1 → List of available languages in "/usr/share/tesseract/tessdata/" (18):
$ command -v omniparser           → (sin salida: no en PATH)
$ command -v dexter               → (sin salida: no en PATH)
$ printenv BEGIRA_OMNIPARSER_CMD BEGIRA_OMNIPARSER_WEIGHTS BEGIRA_DEXTER_CMD BEGIRA_DEXTER_WEIGHTS
                                  → sin salida (variables sin definir)
$ ls -d ~/.local/share/begira/models/omniparser ~/.local/share/begira/models/dexter ~/.cache/huggingface
                                  → No existe el fichero o el directorio (las tres rutas)
```

La sonda `begira perception` reproduce esas comprobaciones
por adaptador (`checks`), p. ej. para OmniParser:
`env:BEGIRA_OMNIPARSER_CMD->sin_definir`,
`PATH:omniparser->ausente`, `env:BEGIRA_OMNIPARSER_WEIGHTS->sin_definir`,
`pesos_por_defecto:/home/rubentxu/.local/share/begira/models/omniparser->ausente`,
`--version->sin_respuesta_o_sin_comando`.

Rutas declaradas para un entorno que sí provea los modelos:
comando por `BEGIRA_OMNIPARSER_CMD` / `BEGIRA_DEXTER_CMD`
(ruta o nombre en `PATH`) y pesos por
`BEGIRA_OMNIPARSER_WEIGHTS` / `BEGIRA_DEXTER_WEIGHTS`
(ruta existente) o por defecto
`$XDG_DATA_HOME/begira/models/<clase>` /
`~/.local/share/begira/models/<clase>`. Se exigen comando **y**
pesos; uno solo no basta para decir «presente».

## Tabla por proveedor (medido vs NOT_RUN)

Costes = unidades GPU/CPU declaradas por llamada de la clase
(la pared real la mide el proveedor en su contador).



| Proveedor | Identidad / versión | Coste | En este entorno |
|---|---|---|---|
| OCR doble | `ocr-double@v1` (double) | 0 GPU + 1 CPU | Etiquetado; nunca cuenta como real |
| OCR real | `tesseract-ocr@v1` + binario `tesseract 5.5.5` | 0 + 1 | **Medido**: fixture PNG 2/2 tokens, 183 ms (sonda+OCR); vía puerta 172 ms, 1 llamada, acierto `hola` |
| OmniParser doble | `omniparser-double@v1` (double) | 8 + 1 | Etiquetado; nunca cuenta como real |
| OmniParser real | `omniparser-real@v1` | 8 + 1 | **NOT_RUN** (comprobaciones arriba); mecánica de comando externo ejercitada con guion: 10 ms, caja 500/250, fallo `/bin/false` degrada declarado |
| Dexter doble | `dexter-double@v1` (double) | 6 + 1 | Etiquetado; nunca cuenta como real |
| Dexter real | `dexter-real@v1` | 6 + 1 | **NOT_RUN** (comprobaciones arriba); mecánica ejercitada con guion: 10 ms, `p_visible=880`; zona gris 500 abstiene sin fallo |

Lectura honesta: los 10 ms de OmniParser/Dexter miden la
mecánica (spawn, temporal, parseo, puerta) con un comando
guion, **no** el modelo: el modelo real no se ejecutó en esta
máquina y ninguna cifra de esa fila es de inferencia. El
elapsed OCR (172–183 ms) incluye la sonda por llamada
(`--version` + `--list-langs`, dos spawns cortos) además del
reconocimiento; es coherente con los 162,6 ms de BEG-143 sin
sonda de idiomas por llamada sobre el mismo fixture.

## Límites OCR observados (tesseract 5.5.5, este entorno)

Medidos por las pruebas `ocr_real_*` (salida `BEG147-OCR-*`)
y, donde se indica, por sondas manuales del mismo binario
sobre el fixture:

- **Tamaño**: el PGM sintético escala 6 lee 3/3; el mismo
  texto a escala 1 (glifos 5×7 px) lee 1/3. Manual sobre el
  fixture: reducido al 25 % (80×20) no produce ningún token.
- **Ruido**: con 300 ‰ de píxeles invertidos (determinista)
  el sintético lee 0/3. Manual sobre el fixture: ruido 25 %
  produce solo `-`; ruido 60 %, nada.
- **Idioma**: 18 idiomas con datos instalados (entre ellos
  `eng` y `spa`). El fixture en español se lee con `eng`
  (defecto declarado `-l eng`) y con `spa`. Un idioma sin
  datos (`xyz`) es error cerrado `idioma_ausente`, nunca una
  lectura en otro idioma. La confianza por palabra del
  fixture: `hola` 77,3 → 773 ‰; `begira` 34,0 → 340 ‰ (TSV).
- **No es límite aquí**: el fixture invertido (negado) se
  lee igual de bien (sonda manual).

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm/beg147`,
`CARGO_TARGET_DIR=$PWD/target-beg147` (target fresco propio,
retirado tras las corridas), perfil ligero
`--locked --no-default-features`.

```
cargo test --locked --no-default-features --bin begira -- perception:: seam_measure::
# test result: ok. 35 passed; 0 failed (21 perception:: + 14 seam_measure::)
cargo test --locked --no-default-features --bin begira -- perception:: --nocapture
# BEG147-OCR-GATE binario=tesseract 5.5.5 elapsed_ms=172 calls=1
# BEG147-OCR-FIXTURE lines=["hola begira"] tokens=2 elapsed_ms=183 … version=tesseract 5.5.5
# BEG147-OCR-LIMITES clean_escala6=3/3 pequena_escala1=1/3 ruido300=0/3
# BEG147-OMNI-REAL-CMD elapsed_ms=10 · BEG147-DEXTER-REAL-CMD elapsed_ms=10 (mecánica; modelo NOT_RUN)
# test result: ok. 21 passed; 0 failed
cargo build --locked --no-default-features --bin begira && ./target-beg147/debug/begira perception
# JSON con real_present=true solo en ocr; omniparser/dexter NOT_RUN con checks
node lab/042-puertas/run-puertas.mjs --nivel puro
# puro: estado=ok planificadas=53 ejecutadas=53 aprobadas=53 fallidas=0 bloqueadas=0 · exit 0
rustfmt --edition 2021 --check src/perception.rs   # sin diffs en el archivo tocado
```

Notas de corrida: la primera corrida con target fresco
compiló sin el artefacto `begira` (mismo efecto ambiental
que anotó BEG-143; tras `cargo build` la sonda por CLI se
ejercitó). Los artefactos que `run-puertas` escribe en
`lab/042-puertas/` (`corridas.jsonl`, `ultima-corrida.json`)
se revirtieron tras las corridas: no forman parte del cambio.
`src/ontology.rs` no era conforme a rustfmt antes de esta
tarea; por eso solo se le añaden las tres filas del registro
sin reformatear el archivo.

No corrido (declarado, no PASS): ningún modelo OmniParser o
Dexter real (no existen en este entorno); suite completa
con perfil de distribución (wasmtime); suite de integración
Node más allá de `--nivel puro`; captura de frames
(BEG-146, fuera de alcance).

## Desviación de ámbito (mínima y forzada por el contrato)

El ámbito pedía `src/perception.rs`. La evidencia obligó a
tres filas en `src/ontology.rs`: `validate_basis` exige que
toda base `decision.<id>@v<n>` esté registrada, y sin
registrar `tesseract-ocr` / `omniparser-real` /
`dexter-real` la puerta rechazaba los contextos reales con
`contexto_invalido` (observado en la primera corrida: ruta
`absent_declared` en vez de candidata). Las tres filas
describen los proveedores reales con el mismo texto
disciplinado que las de los dobles. Nada más fuera de
`perception.rs` cambió.

## Límites declarados

- Los absolutos OCR son de este binario (tesseract 5.5.5) y
  este entorno, perfil de pruebas sin optimizar; la media
  es el dato serio (órdenes de 172–183 ms con sonda incluida
  por llamada), no una constante de distribución.
- El contrato de salida de los comandos externos
  (`{"x":..,"y":..,"confidence":..}` / `{"p_visible":..}`) es
  el declarado por este módulo: un comando real que no lo
  cumpla fallará declarado (`salida_no_parseable` →
  `proveedor_real_fallo`), nunca producirá una caja inventada.
- La confianza del OCR real es la que tesseract publica por
  palabra en TSV; en el fixture, `begira` vale 340 ‰: con
  opciones competidoras fuertes puede abstenerse aunque la
  palabra se lea. Eso es el umbral declarado, no un defecto
  oculto.
- Las imágenes sintéticas de los límites son glifos 5×7
  escalados y con ruido determinista: miden el límite
  del binario sobre entradas controladas, no la variabilidad
  de una captura real (BEG-146).
- `default_model_dir` y las variables `BEGIRA_*` son la
  declaración de rutas de esta tarea: otro despliegue puede
  declarar las suyas por entorno sin tocar código.
