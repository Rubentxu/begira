# BEG-154 — Verificación: suite contractual común de proveedores

Suite contractual común y reutilizable en `lab/042-puertas/suite-contractual.mjs`:
las comprobaciones comunes a decisión, percepción, predicción y voz se escriben
una sola vez y se aplican a cualquier proveedor (real o doble) mediante
adaptadores finos por familia. Sin tocar `src/`: los contratos se reutilizan
extrayéndolos de las fuentes declaradas (`src/decision.rs`, `src/perception.rs`,
`src/predict.rs`, `src/voice.rs`, `src/ontology.rs`), no redefiniéndolos. Sin
casos nuevos en `extension/tests/puertas.json`: 53 puros + 19 de integración
intactos y presupuestos por nivel intactos.

| Pieza | Fichero | Papel |
|---|---|---|
| Suite común | `lab/042-puertas/suite-contractual.mjs` (777 líneas) | Extracción de superficie declarada, evaluación común (11 comprobaciones nombradas), adaptadores fuente/sonda/sintético, veredictos separados contrato/doble/real, CLI |
| Unidad propia | `lab/042-puertas/comprobar-unidades.mjs` (§4 nueva) | Ejercita la suite sola: superficie + autoprueba conforme/violante + mecánica doble≠real + proveedor nuevo no registrado |
| Mapa de impacto | `lab/042-puertas/mapa-impacto.json` | Entrada `suite-contractual.mjs` → 19 de integración (mecanismo propio, como el resto de `lab/`) |
| Contrato público donde se consume | cabecera de `suite-contractual.mjs` + composición en `run-puertas.mjs` | Entradas/salidas nombradas, capas y garantía AC2 documentadas para quien consuma el arnés |

## Contrato público de la suite (resumen; el texto manda en la cabecera del módulo)

- Entrada: raíz del repo (fuentes declaradas), binario opcional para la sonda, o
  una observación normalizada por adaptador (proveedor nuevo: solo su adaptador).
- Salida: informe por familia con comprobaciones `{id, familia, capa, estado,
  detalle, evidencia}` y veredictos separados `contrato_declarado`, `doble`,
  `real`. `NOT_RUN` nunca es `PASS`; la salida es 1 solo si alguna comprobación
  falla.
- Garantía mecánica AC2: el veredicto `real` solo puede ser `PASS` si una
  observación declara `evidenciaRealEjercida` (proveedor real ejercido con
  candidatos propios). Ningún doble aporta esa evidencia: su lado real queda
  `NOT_RUN` con motivo. Pasar la suite demuestra compatibilidad de contrato, no
  calidad, latencia ni disponibilidad del proveedor real.

## Qué cubre la suite común, por proveedor

Comprobaciones comunes (una vez): esquema/versión declarados, cotas `MAX_*`
positivas, marcas `verified:false` (+`permission:false`/`evidence:false` según
familia) en el JSON declarado, bases `Rule` registradas en `ontology.rs`,
candidatos deducidos jamás verificados, base=identidad del proveedor,
abstención tipada sin candidato fabricado, descarte declarado sin candidato,
doble≠real (un `-double` jamás como real), coste del doble no presentado como
latencia real, forma propia (suma de distribución 1000 en decisión; intervalo
con sigma finita en predicción), sonda legible.

| Familia | Capa fuente (siempre) | Capa sonda (binario fresco) | Queda NOT_RUN |
|---|---|---|---|
| decision | esquema `begira-decision-candidate@v1`, 4 cotas, vocabulario de abstención, 7 contadores de descarte, bases `decision.jev/simulated@v1` | Sin sonda CLI en el binario: NOT_RUN declarado | Ejercicio del contrato en capa Rust: `cargo test decision::` 23/23 (evidencia separada, no de esta suite). Jev real: NOT_RUN (opt-in/credencial, BEG-128) |
| perception | esquema `begira-perception@v1`, cotas y presupuestos, descartes `modelo_ausente/adapter_mismatch/presupuesto_agotado`, bases `decision.*-double@v1` | Estados por adaptador: OCR `double+real_runtime` (tesseract presente, no ejercido), OmniParser/Dexter `double_only_not_run` | Candidatos de percepción en sonda (no llama a ningún modelo); modelos reales OmniParser/Dexter NOT_RUN; reconocimiento OCR real no ejercido por la suite |
| predict | esquema `begira-prediction@v1`, 7 cotas, abstenciones `insufficient_history/drift_detected/horizon_too_far`, bases `predict.ewma-cusum/jepa-double@v1` | Baseline EWMA/CUSUM real local ejercido: candidato deducido válido, abstención por deriva y descarte por revisión vieja tipados. Doble JEPA: `candidate_is_real=false`, `real_jepa=NOT_RUN`, conclusión `keep_baseline_sole_real` | JEPA real (modelo, VRAM, latencia de adopción): NOT_RUN; `vram_not_run` entre los `failed_checks` de adopción |
| voice | esquema `begira-voice@v1`, cotas, bases `voice.vad/asr-double/tts-double@v1`, descarte `no_consent` | `cloudVoice:false`; VAD real en proceso; ASR (whisper) y TTS piper `double_only_not_run`; espeak-ng presente-no-ejercido | Motores reales ejercidos (frames, síntesis): NOT_RUN por componente; presencia en PATH no es ejercicio |

## Comandos ejecutados (revisión y entorno)

Base `501d31b` + cambios de esta tarea sin commitear al correr. Binario de sonda:
construido fresco desde este worktree (`CARGO_TARGET_DIR=/dev/shm/beg154/target`,
retirado tras la verificación; el binario compartido de `cargo metadata` es de una
revisión anterior sin `perception/predict/voice` y no se usó como evidencia).
Entorno: Node v25.9.0, tesseract 5.5.5 presente, espeak-ng presente, whisper y
piper ausentes. `TMPDIR=/dev/shm/beg154` en todas las corridas.

```sh
# Suite completa (fuente + sonda fresca + autoprueba): veredicto PASS, exit 0, coste 70 ms
node lab/042-puertas/suite-contractual.mjs --autoprueba --bin /dev/shm/beg154/target/debug/begira --json <salida>
#   decision:   contrato=PASS doble/sonda=NOT_RUN real=NOT_RUN   (5 PASS, 18 NOT_RUN)
#   perception: contrato=PASS doble/sonda=PASS    real=NOT_RUN   (9 PASS, 14 NOT_RUN)
#   predict:    contrato=PASS doble/sonda=PASS    real=PASS*     (14 PASS, 9 NOT_RUN)
#   voice:      contrato=PASS doble/sonda=PASS    real=NOT_RUN   (9 PASS, 14 NOT_RUN)
#   *real=PASS solo para el baseline EWMA/CUSUM local ejercido por su sonda;
#    el JEPA real sigue NOT_RUN dentro de la misma familia.
# Sin sonda: veredicto PASS, exit 0, coste 10 ms (todo lo ejercitable queda NOT_RUN)
node lab/042-puertas/suite-contractual.mjs --sin-sonda --autoprueba

# Unidades del arnés (incluye la §4 nueva de la suite): en verde
node lab/042-puertas/run-puertas.mjs --comprobar-unidades

# Puerta pura: 53/53, contratos verificados, tres costes 474 ms frente a 30000 ms
node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro

# Impacto BEG-110 sobre el fichero nuevo: selección entera declarada (19/19) y corrida en verde
node lab/042-puertas/run-puertas.mjs --ficheros lab/042-puertas/suite-contractual.mjs --solo-seleccion
BEGIRA_BIN=/dev/shm/beg154/target/debug/begira node lab/042-puertas/run-puertas.mjs --ficheros lab/042-puertas/suite-contractual.mjs --sin-registro
#   puro ok 53/53, integración ok 19/19, modo=seleccion, omitidas=0

# Capa Rust de los cuatro contratos (evidencia separada de la suite JS)
cargo test --bin begira -- decision:: perception:: predict:: voice::
#   65 passed; 0 failed (decision 23, perception 11, predict 24, voice 7)

# Runner de sesión compartido (cabecera de run-puertas.mjs tocada): en verde, exit 0
bash lab/105-sesion-fixture/verificar_beg105.sh
```

## Veredicto por AC

- AC1 (suite común sin duplicar): PASS — `evaluarObservacion` es único; por
  familia solo adaptador + gancho de forma. Un proveedor nuevo entra con su
  observación normalizada (probado en `comprobar-unidades.mjs` §4: un id no
  registrado falla `bases-registradas` sin tocar la suite). Ningún proveedor
  nuevo obliga a ejecutar la suite entera: las capas son independientes y lo no
  aplicable queda NOT_RUN nombrado.
- AC2 (el doble no acredita al real): PASS mecánico — veredicto `real` exige
  `evidenciaRealEjercida`; la autoprueba violante (candidato `verified:true`,
  doble enmascarado como real y latencia real sin ejercicio) falla en las tres
  guardas y aun así no mueve `real` de NOT_RUN. En la corrida real: Jev, modelos
  de percepción, JEPA real y motores de voz quedan NOT_RUN; solo el baseline
  EWMA/CUSUM (real local ejercido por su propia sonda) alcanza `real=PASS` en su
  familia, sin arrastrar al doble JEPA.
- AC3 (impacto y presupuestos): PASS — la suite no añade casos a `puertas.json`;
  `--nivel puro` sigue 53/53 con contratos verificados y tres costes muy bajo el
  objetivo de 30 s; el modo impacto sobre el fichero nuevo selecciona y ejecuta
  53+19 en verde (omitidas 0, declarado). `--comprobar-unidades` y BEG-105 en
  verde.

## Límites declarados

- Decision no tiene sonda CLI: en la suite JS su capa de sonda es NOT_RUN y su
  ejercicio contractual es la capa Rust (65 tests entre los cuatro módulos),
  citada como evidencia separada, nunca como PASS de la suite.
- Las sondas de perception/voice declaran presencia y estados; no ejercitan
  modelos ni motores. Presencia (tesseract, espeak-ng) ≠ ejercicio: sigue
  NOT_RUN y no se presenta como calidad ni latencia real.
- La suite mide compatibilidad de sobre, no calidad predictiva/decisoria:
  ningún número de esta corrida es una métrica de calidad de proveedor.
- Coste de la suite: ~70 ms con sonda fresca (4 procesos cortos) / ~10 ms sin
  sonda en este equipo; no entra en los presupuestos por nivel del runner
  (no es un nivel), y queda publicado en su informe (`resumen.coste_ms`).
