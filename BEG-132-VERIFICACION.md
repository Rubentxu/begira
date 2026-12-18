# BEG-132 — Verificación: percepción especializada bajo demanda

Base `5888a03`, rama `fix/beg-132-percepcion`, commit de código
`2b0cf6d`; este documento va en el commit siguiente. Sin push y
sin tocar `begira-home`.

Qué se construyó (`src/perception.rs`, módulo nuevo; cableado en
`src/main.rs` como subcomando `begira perception [--probe]`;
registro e inventario en `src/ontology.rs`; fila en
`RETENCIONES.md`; entrada `src/perception.rs` en
`lab/042-puertas/mapa-impacto.json`; medición OCR real en
`lab/132-percepcion/medir-ocr.py`):

- **Semántica primero**: la puerta declara la ruta por cobertura
  (`SemanticObservation` sobre DOM/AX de `ax.rs`, AT-SPI de
  `atspi.rs`, WebMCP de `webmcp.rs`). Si una fuente semántica
  cubre el objetivo, el adaptador **no se consulta** (contado en
  `semantic_first_skips`, coste cero); un Canvas que afirmara
  cubrir no cubre (sin nodos no hay a quien resolver). La vía
  semántica es búsqueda exacta rol+nombre (`semantic_find` /
  `semantic_find_atspi`): un control sin nombre calculado nunca
  resuelve un objetivo con nombre — jamás se inventa un nombre.
- **Tres adaptadores como un proveedor más de BEG-127**: OCR
  (elección de texto leído), OmniParser (localización `Locate`)
  y Dexter (booleano de resultado visible), cada uno un doble
  **etiquetado** (`ocr-double`, `omniparser-double`,
  `dexter-double`, bases `decision.*-double@v1` registradas y
  reglas de pregunta `perception.ocr_read` /
  `perception.ui_grounding` / `perception.outcome_verify`).
  Entradas declaradas por referencia de cápsula —tokens, cajas
  y señales ya reducidos, sin píxeles retenidos, en la regla de
  la superficie visual de BEG-130—. Salida siempre **deducida**
  con su base, `verified:false` y `permission:false`; abstención
  declarada bajo confianza mínima (600 permilles) o en zona gris.
- **Presupuesto GPU/CPU compartido y contado aunque el adaptador
  sea doble**: un solo libro (`SharedBudget`, defecto 64 GPU +
  64 CPU) para los tres; OCR cobra 0 GPU + 1 CPU, OmniParser
  8 + 1, Dexter 6 + 1 por llamada, cobrados en la puerta antes
  de consultar (las mismas unidades viajan como `cost_units`
  del sobre). Sin hueco: `absent_declared` por
  `presupuesto_agotado`, sin llamar a nadie y sin cobrar.
- **Sin modelo el núcleo no falla** (patrón BEG-119): sin
  adaptador configurado la ruta es `absent_declared`
  (`modelo_ausente`) y la vía semántica sigue operando en la
  misma corrida. **Ningún modelo real se descarga ni se
  requiere**: la sonda declara OmniParser y Dexter reales
  `NOT_RUN` por adaptador; el OCR real solo se mide donde un
  runtime ya presente lo permite (`probe_tesseract` +
  `recognize_with_tesseract`, transitorio bajo `TMPDIR` con
  plazo duro y borrado; sin retención de imagen).
- **Ninguna percepción concede permiso**: el módulo no recibe
  ni concede turno alguno (el turno de BEG-022 queda intacto);
  forzado a `verified`, el candidato no valida en la frontera.

## Veredicto por criterio

| Criterio | Resultado | Evidencia |
|---|---|---|
| AC1 (evaluación en Canvas y UI semántica) | Cumple | `comparativa_canvas_vs_semantica_mide`: en superficie semántica la vía exacta resuelve **3/4** (el 4º objetivo es un botón de Canvas sin nombre calculado); en Canvas puro resuelve **0/3 por construcción**. La especializada solo entra ahí: 5 evaluados, 4 resueltos, 3 aciertos entre resueltos y 1 abstención declarada |
| AC2 (comparar precisión y latencia) | Cumple | Tabla medida abajo por vía y adaptador: semántica ≈47 ns/op frente a ≈14,9 µs/op de la evaluación especializada **del doble en proceso** (no es latencia de modelo); OCR **real** con tesseract 5.5.5: 20/20 etiquetas exactas, mediana 180,7 ms/proceso. OmniParser/Dexter reales: latencia y precisión **NOT_RUN** declarados, nunca PASS |
| AC3 (sin modelo no falla el núcleo) | Cumple | `sin_modelo_degrada_ausente_y_nucleo_sigue` (ruta `absent_declared`/`modelo_ausente`, presupuesto intacto, búsqueda semántica operativa después); sonda CLI sin `tesseract` en PATH: estados declarados y salida 0 |
| AC4 (ninguna percepción concede permiso) | Cumple | `canvas_si_consulta_y_sale_deduced_sin_permiso`: nivel siempre `deduced`, base registrada `decision.ocr-double@v1`, JSON con `verified:false`/`permission:false`; forzar `Verified` falla `validate()` con `nivel_no_deducido`. El sobre de la puerta declara ambas marcas también |
| DoD1 (evidencia atribuida; NOT_RUN ≠ PASS) | Cumple en el presupuesto fijado | Comandos y recuentos abajo, sobre `2b0cf6d`. No corrido (declarado): perfil completo con wasmtime. OmniParser/Dexter reales quedan NOT_RUN por adaptador en la sonda y en esta tabla |
| DoD2 (pruebas proporcionales y regresiones; coste y límites) | Cumple | 11/11 `perception::` nuevos + 72/72 con vecinos + suite ligera completa (625 unitarias + 31 suites de integración, 0 fallos) + puerta pura 53/53 + `--comprobar-unidades`. Coste: módulo de ~1900 líneas con tests, sin deps nuevas |
| DoD3 (contrato público documentado; destino autorizado; sin push) | Cumple | Cabecera de `perception.rs`, bases e inventario en `ontology.rs` (46 adaptadores; test actualizado), `RETENCIONES.md`, mapa de impacto y subcomando `begira perception`. `docs/contratos.md` no requiere regeneración: `--check` en verde sin tocar `tabhost.rs`/`jsonwire.rs`/`wit/` |

## Tabla comparativa medida

Medida en este proceso y máquina (`bazzite-rubentxu`, Bazzite;
las cifras de latencia varían por corrida — se archiva la corrida
registrada, no una constante):

| Vía | Precisión (fixture declarado) | Latencia medida | Coste cobrado |
|---|---|---|---|
| Semántica exacta (AX, rol+nombre) en UI semántica | 3/4 (falla solo el objetivo sin nombre) | ≈47 ns/op (bucle `semantic_find`) | 0 unidades |
| Semántica exacta en Canvas puro | 0/3 por construcción (sin nodos) | — | 0 unidades |
| OCR doble (guion etiquetado) | acierta ACEPTAR; falla GUARDAR (lee CANCELAR, conf. 850); se abstiene con conf. 300 | ≈14,9 µs/evaluación completa en proceso (puerta + `evaluate` + doble; **no** es latencia de modelo) | 0 GPU + 1 CPU/llamada |
| OmniParser doble | localiza dentro de ±60 permilles; se abstiene con caja conf. 400 | incluida en la anterior (mismo arnés) | 8 GPU + 1 CPU/llamada |
| Dexter doble | confirma con señal 880; se abstiene en gris (500) | incluida en la anterior | 6 GPU + 1 CPU/llamada |
| **OCR real** (tesseract 5.5.5 ya presente, CPU) | **20/20 etiquetas exactas** (4 etiquetas × 5 repeticiones, imagen PIL sintética declarada, `--psm 6`) | mediana **180,7 ms** por proceso (mín 166,4, máx 214,0; incluye arranque del hijo) | medido fuera del libro (runtime del sistema); en el crate su clase declara 0 GPU + 1 CPU |
| OCR real (fixture bitmap del test Rust) | 3/3 palabras (`ACEPTAR:`/`GUARDAR`/`CANCELAR`) | 192 ms en la corrida registrada (incluye sonda `--version`) | ídem |
| OmniParser real | **NOT_RUN** (sin pesos descargados por diseño de esta tarea) | **NOT_RUN** | cargaría 8 GPU + 1 CPU |
| Dexter real | **NOT_RUN** (sin pesos descargados) | **NOT_RUN** | cargaría 6 GPU + 1 CPU |

Lectura honesta: donde hay semántica, manda y es exacta, gratis y
~300× más rápida que cruzar la puerta especializada incluso con un
doble en proceso; la especializada solo compra algo donde la
semántica no llega (Canvas: 0/3 → 4/5 resueltos por los dobles),
pagando presupuesto y aceptando abstenciones y fallos declarados.
La precisión de los dobles mide el arnés y sus guiones, **no** la
calidad de ningún modelo real; la única precisión de campo real
medida aquí es la del OCR con tesseract sobre fixtures sintéticos.

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm` (disco `/tmp` al 100%) y
`CARGO_TARGET_DIR=$PWD/target-beg132` (target fresco propio,
retirado antes de los commits). Perfil ligero
`--no-default-features` en las corridas Rust.

```
TMPDIR=/dev/shm python3 lab/132-percepcion/medir-ocr.py
# {"runtime": "tesseract 5.5.5", ..., "exact_label_hits": 20,
#  "exact_label_total": 20, "accuracy": 1.0,
#  "latency_ms_median": 180.7, "latency_ms_min": 166.4, "latency_ms_max": 214.0, ...}
cargo test --locked --no-default-features --bin begira -- perception:: --nocapture
# 11 passed (BEG132-MEDICION semantic_hits=3/4 canvas_semantic_hits=0/3
#  specialized_hits=3/4_resolved specialized_evaluated=5
#  semantic_ns_per_op=47 specialized_ns_per_op=14926;
#  BEG132-OCR-REAL words=3/3 elapsed_ms=192)
cargo test --locked --no-default-features --bin begira -- perception:: ontology:: decision:: ax:: atspi:: webmcp:: wayland:: garantias::
# 72 passed; 0 failed (corrida conjunta)
cargo test --locked --no-default-features
# 625 passed en unitarias + 31 suites de integración, 0 failed
begira perception            # ocr double+real_runtime (tesseract 5.5.5); omniparser/dexter double_only_not_run; exit 0
PATH=/nonexistent begira perception   # ocr double_only_not_run (runtime ausente declarado); exit 0
node lab/042-puertas/generar-contratos.mjs --check        # contratos.md al día (sin regenerar)
node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro   # puro: estado=ok 53/53, 0 fallidas, 0 bloqueadas
node lab/042-puertas/run-puertas.mjs --comprobar-unidades # selección, evaluación y ejecución cuadran por separado
```

Sin warnings nuevos en los ficheros tocados (los de la
compilación son previos en `mcp.rs`, `pipelinek.rs`,
`tabhost.rs`, `wayland.rs`). `src/perception.rs` queda limpio a
rustfmt. Único cambio en `decision.rs`: cota `?Sized` en
`evaluate()` para aceptar proveedores por `&dyn` desde la puerta
(cambio compatible; la firma pública gana una relajación, no una
rotura).

## Límites declarados

- **Ningún modelo real de OmniParser/Dexter**: sin descarga por
  diseño de esta tarea; sus adaptadores son dobles etiquetados y
  lo real es NOT_RUN en sonda y tabla. Un runtime real llevará su
  propia fila `decision.<id>@v<n>` en el registro sin cambiar la
  puerta, como ya previó BEG-127 para Jev.
- **El OCR real no queda cableado como `DecisionProvider`** con
  imagen retenida: la regla de no retener píxeles por defecto
  (BEG-130) lo impide; el reconocimiento real es transitorio
  (temporal bajo `TMPDIR`, plazo duro de 30 s con muerte del
  hijo, borrado tras la llamada) y su salida entra como tokens
  declarados. Medido sobre fixtures sintéticos (PIL y bitmap
  5×7, `--psm 6`): no es un benchmark de campo ni cubre
  tipografías reales, ruido o varios idiomas (el runtime declara
  18 idiomas instalados; solo se ejercitó el reconocimiento).
- **La latencia especializada medida (~14,9 µs) es el coste del
  doble en proceso**, no de un modelo: no se archivan cifras de
  proveedores ajenos como medición propia. Las unidades
  GPU/CPU son estimaciones declaradas por clase de llamada,
  cobradas parejas a dobles y a futuros runtimes; no miden
  tiempo de GPU real.
- El presupuesto se cobra en la puerta **antes** de `evaluate`:
  un lote ya validado que luego descarte `evaluate` por reloj no
  monotónico queda cobrado y contado (camino raro; el lote
  inválido se rechaza antes de cobrar).
- La búsqueda semántica es exacta (rol+nombre): sin difusos ni
  normalización de nombre. El corpus de la comparativa es
  pequeño y de laboratorio (4 objetivos semánticos, 3 de Canvas),
  como el de BEG-128: mide la puerta, no la web en general.
- `evaluate_perception` no retiene informes: devuelve el
  `PerceptionReport` de la llamada; la retención durable de
  candidatos es del consumidor, como en BEG-127.
- No corrido (declarado, no PASS): perfil completo con
  wasmtime (`--locked` por defecto). El módulo nuevo no depende
  de features y la suite ligera completa sí corrió.
