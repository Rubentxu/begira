# BEG-143 — Verificación: coste real por seam

Medición por seam (captura, decisión, percepción, voz,
actuación) con los proveedores reales medibles hoy y `NOT_RUN`
explícito con motivo donde no hay entorno real. Módulo nuevo
`src/seam_measure.rs` (registrado en `src/main.rs` y en
`lab/042-puertas/mapa-impacto.json`), sin tocar
`src/decision.rs`, `src/system2.rs` ni `src/ontology.rs` (solo
se componen sus APIs públicas). Reutiliza los tres costes de
BEG-118 (preparación/ejecución/espera), los histogramas de
BEG-125 y el patrón de honestidad de BEG-138 (`NOT_RUN` ≠ PASS,
totales `null` con recuento). Sin push.

- Base: `565d55e` · Rama: `feat/beg-143-medicion-seams`
  (worktree `beg-143`, sin tocar `begira-home`).
- Código: `a34e157 feat(beg-143): coste real por seam con
  NOT_RUN declarado` y este commit de documentación.
- Corrida de la tabla: informe `begira-seam-cost/1` con
  revisión declarada `a34e157`, entorno linux/x86_64, sesión
  `wayland`, portal presente (sonda BEG-130: presente no es
  captura), veredicto `informe_con_not_run`, 15 filas.

## Veredicto por criterio

| Criterio | Veredicto | Evidencia |
|---|---|---|
| AC1 — Cada seam declara entorno, revisión y coste medido, o `NOT_RUN` con motivo | **Cumple** | 15 filas en la tabla: cada fila lleva `entorno` (SO/arquitectura/sesión/detalle), `revision` declarada, triple de costes y unidades, o es fila `not_run` con cero muestras y motivo cerrado. Ningún seam queda sin fila. |
| AC2 — Preparación, ejecución y espera distinguidas; reproducible sobre el mismo fixture | **Cumple** | Cada fila publica las tres fases por separado (histogramas BEG-125; la espera ausente se declara con motivo y `declarado_en: 0`). Cada prueba de procedimiento corre la medición dos veces sobre el mismo fixture y compara recuentos y unidades (idénticos); solo la pared varía y no se compara. |
| AC3 — Ninguna estimación como medida; ausencia declarada con recuento | **Cumple** | La latencia simulada del proveedor viaja como `latencia_simulada_declarada_ms`, separada del histograma de pared; los bytes del motor de deltas se nombran `*_estimados_reconstruccion`; inferencias/tokens sin productor van `null` con `declarado_en: 0/N`. Probado en `decision_local_separa_latencia_simulada_de_pared` y `triple_coherente_y_dimension_ausente_con_recuento`. |
| DoD — Evidencia atribuida (NOT_RUN no es PASS), pruebas proporcionales, contrato en cabecera | **Cumple** | Tabla de corrida propia atribuida a `a34e157` y entorno; `not_run_es_pass:false` siempre y veredicto jamás completo con huecos; 14 pruebas nuevas en `seam_measure::`; contrato público completo en la cabecera del módulo. |

## Tabla por seam (corrida `a34e157`, perfil de pruebas)

Percentiles = cota superior del cubo (<2×, BEG-125); media y
máximo exactos. «Unidades» son totales de la corrida con su
recuento `declarado/total` abreviado entre paréntesis cuando no
es completo. La espera de pared es ausente declarada en todos
los caminos en proceso (síncronos o de reloj lógico); en los
hijos reales (tesseract/espeak) la espera va dentro de la
ejecución, declarado.

| Seam / procedimiento | Fuente | Ejecución (media ms, p95 ms, muestras) | Preparación (media ms) | Unidades medidas | NOT_RUN |
|---|---|---|---|---|---|
| captura / `wayland_delta_engine_ingest` | real proceso | 0,003 / 0,016 (12) | 5,441 | tiles 16; regiones 8; bytes_full_est 3.145.728; bytes_delta_est 1.114.112 | transporte PipeWire: `sin_pasada_pipewire_real:portal_presente_no_es_captura` |
| captura / `pipelinek_tracker_fixture` | fixture versionado | 0,188 / 0,262 (4) | 0,003 | cursor terminal seq 36 (9×4); bytes explicación 2324; inferencias y tokens `null` (0/4) | seguimiento vivo: `sin_proceso_pipelinek_real` |
| decisión / `reflex_engine_guion` | real proceso | 0,010 / 0,033 (20) | 0,036 | ms lógicos avanzados 18.000; inferencias/tokens `null` (0/4) | — |
| decisión / `decision_evaluate_local` | real proceso | 0,021 / 0,066 (4) | 0,003 | coste 0; llamadas 4; latencia simulada declarada 20 ms (5×4) | — |
| decisión / `jev_adapter_real` | NOT_RUN | 0 muestras | ausente | coste `null` (0/1) | `jev_real: sin_opt_in` |
| percepción / `perception_gate_doble_ocr` | doble etiquetado | 0,010 / 0,066 (8) | 0,001 | GPU 0, CPU 4 (1/llamada); llamadas doble 4; saltos semántica 4 | — (el doble no es el modelo: ver filas siguientes) |
| percepción / `perception_ocr_real_tesseract` | real proceso | 162,558 / 268,435 (2) | 20,730 (sonda de versión) | líneas reconocidas 2; bytes imagen 1254 | — |
| percepción / `perception_omniparser_real` | NOT_RUN | 0 muestras | ausente | coste `null` (0/1) | `sin_descarga_ni_pesos:modelo_real_not_run` |
| percepción / `perception_dexter_real` | NOT_RUN | 0 muestras | ausente | coste `null` (0/1) | `sin_descarga_ni_pesos:modelo_real_not_run` |
| voz / `voice_session_frames` | doble etiquetado (VAD real) | 0,004 / 0,008 (36) | 0,001 | enunciados 4; finales doble 4; retenidos 0; frames hangover 24 | — |
| voz / `voice_barge_in` | real proceso | 0,016 / 0,033 (4) | 0,021 | paradas 4; `stop_latency_ms` del productor 0 (4/4, bajo resolución de 1 ms) | — |
| voz / `voice_asr_whisper_real` | NOT_RUN | 0 muestras | ausente | coste `null` (0/1) | `sin_binario_whisper:reconocimiento_real_not_run` |
| voz / `voice_tts_piper_real` | NOT_RUN | 0 muestras | ausente | coste `null` (0/1) | `sin_binario_piper:sintesis_real_not_run` |
| voz / `voice_tts_espeak_real` | real proceso | 20,830 / 33,554 (2) | 0,000 | wav_bytes 91.464; `elapsed_ms` del productor 40 | — |
| actuación / `turn_gate_validacion` | real proceso | 0,001 / 0,016 (12) | 0,000 | efectos validados 4; payload declarado 20 bytes; bytes escritos PTY `null` (0/4) | escritura PTY: `turn_solo_valida:escribe_el_supervisor_beg022` |

Lecturas honestas de esta corrida: el OCR real con tesseract
(162,6 ms de media, 2 muestras) y la síntesis espeak-ng
(20,8 ms) dominan por dos−cinco órdenes todo el coste en
proceso (microsegundos a décimas de milisegundo); la
preparación del motor de deltas (5,4 ms: hashes de 3 frames
256×256) supera a su ejecución por frame (0,003 ms de media).
El `stop_latency_ms` del barge-in vale 0 por debajo de la
resolución de 1 ms del productor: se declara con su recuento
(4/4), no como precisión. Ninguna cifra de esta tabla es de
otro entorno: son la atribución que BEG-144 debe respetar al
fijar presupuestos.

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm/beg143`,
`CARGO_TARGET_DIR=$PWD/target-beg143` (target fresco propio,
retirado tras las corridas), perfil ligero
`--no-default-features --locked`.

```
cargo test --locked --no-default-features --bin begira -- seam_measure::          # 14 passed; 0 failed
cargo test --locked --no-default-features --bin begira                            # 687 passed; 1 failed por artefacto del binario ausente en el target fresco (ver nota); sin ese fallo tras `cargo build`
SEAM_REPORT_REVISION=a34e157 cargo test --locked --no-default-features --bin begira -- informe_completo_cubre_los_cinco_seams_e_imprime --nocapture   # JSON atribuido de la tabla (15 filas)
node lab/042-puertas/run-puertas.mjs --nivel puro                                 # exit 0
node lab/042-puertas/run-puertas.mjs --comprobar-unidades                         # exit 0
node lab/042-puertas/generar-contratos.mjs --check                                # exit 0 (sin regenerar: no se tocaron tabhost/jsonwire/wit)
```

Nota de la única prueba roja intermedia: con el target fresco,
`tecleo_en_run_pty_con_dos_escritores_y_sin_eco_a_observadores`
falló por «falta el binario bajo prueba» (el artefacto `begira`
aún no existía en `target-beg143/debug`); tras
`cargo build --locked --no-default-features --bin begira`
pasó (1 passed). Es ambiental de la primera corrida con target
nuevo, no del cambio: el único toque en `src/main.rs` es el
registro del módulo nuevo. No corrido (declarado, no PASS):
suite de integración Node completa (solo se exigió `--nivel
puro`), perfil completo con wasmtime, coste del supervisor
vivo escribiendo en la PTY (la fila de actuación lo declara
`NOT_RUN`).

## Límites declarados

- Perfil de pruebas sin optimizar y un solo hilo en proceso:
  los absolutos en proceso son órdenes de magnitud de este
  entorno, no constantes del binario de distribución.
- La espera de pared no existe como fase separada en los
  caminos síncronos o de reloj lógico medidos (declarada
  ausente con motivo en cada fila); en tesseract y espeak-ng
  la espera del hijo se contó dentro de la ejecución porque
  el productor no la separa.
- Frames de captura y PCM de voz sintéticos deterministas:
  se midió el motor (deltas, VAD, sesión), no el sensor ni el
  transporte real, que quedan `NOT_RUN` por dimensión.
- Muestras pequeñas en los hijos reales (2 por procedimiento
  en el informe): sus percentiles son cota de cubo sobre n=2;
  la media es el dato serio, el p95 solo orden de magnitud.
- La revisión begira de cada fila la declara quien mide
  (`a34e157` en la corrida archivada); el módulo no descubre
  el commit por sí mismo.
