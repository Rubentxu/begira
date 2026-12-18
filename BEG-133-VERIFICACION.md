# BEG-133 — Verificación: voz local e interrupción

Base `94f6cf1`, rama `fix/beg-133-voz`, worktree `.worktrees/beg-133`.
Sin push y sin tocar `begira-home`.

Qué se construyó (`src/voice.rs`, módulo nuevo de 1325 líneas
con tests; cableado en `src/main.rs` como subcomando
`begira voice [--probe]`; registro e inventario en
`src/ontology.rs`; fila en `RETENCIONES.md`; entrada
`src/voice.rs` en `lab/042-puertas/mapa-impacto.json`; medición
de motores ya presentes en `lab/133-voz/medir-voz.py`):

- **La voz es otra superficie de la guía** (BEG-131): el
  barge-in no inventa cancelación nueva —aplica el mismo
  `guide::human_intervention` (pausa la guía, revoca turno
  BEG-022 y delegación BEG-024 pendientes; lo ya
  enviado/despachado queda incierto declarado) y emite la
  única notificación ACP existente (`session/cancel` de
  `acp.rs`). `guide.rs` y `acp.rs` no se tocan: se reutilizan.
- **VAD incremental en proceso**: energía RMS por frame de
  20 ms con hangover de 100 ms; el onset de habla abre
  enunciado, los frames de habla alimentan parciales y el
  hangover de silencio lo cierra. Sin binario ni red.
- **Reconocimiento incremental**: el doble etiquetado
  (`voice.asr-double@v1`, `double:true` siempre) reparte un
  guion declarado como parciales crecientes. El real
  (`recognize_with_whisper`, transitorio bajo `TMPDIR` con
  plazo duro y borrado) solo existe donde `whisper` ya está
  en `PATH`; sin binario falla cerrado `whisper_ausente`.
- **Síntesis opcional**: doble etiquetado
  (`voice.tts-double@v1`, `real:false`) sin motor; real con
  `espeak-ng` ya presente (WAV transitorio medido y borrado,
  `retained:false`). Local-first: la sonda declara
  `cloudVoice:false` y ningún servicio en la nube se usa.
- **Micrófono opt-in y revocable** (patrón BEG-119/BEG-130):
  sin grant explícito los frames se rechazan contados
  (`no_consent`) y nada se almacena; revocar detiene la
  captura y la respuesta en curso y borra audio, parciales
  y finales retenidos, con contadores del borrado.
- **Sin retención por defecto**: al cerrar el enunciado el
  audio se descarta salvo aprobación expresa
  (`approve_retention`); guardar a disco sin ella falla
  cerrado (`retention_not_approved`) sin crear fichero.

## Veredicto por criterio

| Criterio | Resultado | Evidencia |
|---|---|---|
| AC1 (la interrupción detiene la respuesta; latencia de parada medida) | Cumple (superficie de módulo) | `beg133_barge_in_detiene_respuesta_y_mide_la_parada`: respuesta en curso + onset de habla → respuesta detenida, guía `paused`, `turnCancelled`/`delegateCancelled:true`, JSON con `session/cancel` y `cancelledBy:"human"`; `stop_latency_ms=0` medido onset→intervención en proceso (granularidad de frame: 20 ms). Sin respuesta activa, `barge_in` devuelve `None` (nada que fingir). El bucle acústico real micrófono→altavoz es **NOT_RUN** (ver Límites) |
| AC2 (micrófono opt-in y revocable) | Cumple | `beg133_sin_consentimiento_no_hay_captura`: sin grant, `Err("no_consent")` contado, cero bytes retenidos. `beg133_revocar_detiene_y_borra_lo_retenido`: con audio y parcial en curso, revocar deja `retainedAudioBytes=0`, parciales/finales vacíos, respuesta detenida, motivo `revoked:<motivo>` en JSON, y reanudar exige grant nuevo |
| AC3 (no retención por defecto) | Cumple | `beg133_sin_retencion_por_defecto_el_audio_no_se_guarda`: enunciado cerrado sin aprobación → `retained_audio_bytes=0`, `save_utterance` = `retention_not_approved` y ningún fichero creado; con aprobación expresa el último enunciado sí se guarda (WAV > 44 bytes, borrado tras la prueba) |
| AC4 (medir latencia en entorno real si hay motor local; si no, NOT_RUN por componente) | Cumple con NOT_RUN declarados | Sonda real abajo: VAD real en proceso; **espeak-ng real medido** (mediana 13,8 ms en 5 reps, Python; 20 ms en caliente en el test Rust, 1189 ms en el primer proceso en frío); **whisper NOT_RUN** y **piper NOT_RUN** sin binario (dobles etiquetados). Ningún doble se presentó como real: `double:true`/`real:false` viajan en cada parcial/informe |
| DoD1 (evidencia atribuida; NOT_RUN ≠ PASS) | Cumple en el presupuesto fijado | Comandos y recuentos abajo. No corrido (declarado): perfil completo con wasmtime; bucle acústico real; whisper real (sin binario) |
| DoD2 (pruebas proporcionales y regresiones; coste y límites) | Cumple | 7/7 `voice::` nuevos + 94/94 con vecinos + suite ligera completa (632 unitarias + suites de integración, 0 fallos) + puerta pura 53/53 + `--comprobar-unidades`. Coste: módulo de 1325 líneas con tests, sin deps nuevas |
| DoD3 (contrato público cambiado y destino autorizado; sin push) | Cumple | Cabecera de `voice.rs`, bases `voice.*@v1` e inventario en `ontology.rs` (47 adaptadores), `RETENCIONES.md`, mapa de impacto y subcomando `begira voice`. `docs/contratos.md` no requiere regeneración: `--check` en verde (no se toca `tabhost.rs`/`jsonwire.rs`/`wit/`) |

## Tabla de motores medida en esta máquina

Entorno: `bazzite-rubentxu` (Bazzite, KDE Wayland,
`WAYLAND_DISPLAY=wayland-1`). Binarios buscados en el `PATH`
real del proceso; nada descargado ni instalado.

| Componente | Estado en sonda | Latencia / evidencia |
|---|---|---|
| VAD por energía (`voice.vad@v1`) | **real** (en proceso, sin binario) | Onset en el primer frame de habla; granularidad 20 ms/frame; hangover 100 ms. El test de barge-in mide `stop_latency_ms=0` onset→intervención en proceso |
| ASR whisper | **NOT_RUN** (`double_only_not_run`, sin binario en PATH) | `recognize_with_whisper` = `Err("whisper_ausente")` probado; solo doble etiquetado `voice.asr-double@v1` |
| TTS piper | **NOT_RUN** (`double_only_not_run`, sin binario en PATH) | Solo doble etiquetado `voice.tts-double@v1` (`real:false`) |
| TTS espeak-ng 1.52.0 (`/usr/bin/espeak-ng`) | **real** | Python 5 reps: mediana **13,8 ms** (mín 13,2, máx 15,0), WAV 82146 bytes, `retained:false`; Rust: 20 ms en caliente (1189 ms el primer proceso en frío del entorno de pruebas) |

Lectura honesta: lo real medido aquí es el VAD en proceso y
la síntesis con espeak-ng (proceso completo hasta el WAV
transitorio, sin reproducción). El reconocimiento real no
se midió porque ningún motor ASR local está presente: se
declara NOT_RUN por componente y el doble mide la tubería
(VAD → parciales → endpoint → barge-in), no la calidad de
ningún modelo de reconocimiento.

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm` (disco `/tmp` al 100%) y
`CARGO_TARGET_DIR=$PWD/target-beg133` (target fresco propio,
retirado antes de los commits). Perfil ligero
`--no-default-features` en las corridas Rust.

```
TMPDIR=/dev/shm python3 lab/133-voz/medir-voz.py
# {"asr_whisper": {"state": "double_only_not_run", "note": "NOT_RUN sin binario local"},
#  "tts_piper": {"state": "double_only_not_run", ...},
#  "tts_espeak": {"state": "real", "binary": "/usr/bin/espeak-ng", "version": "eSpeak NG ... 1.52.0"},
#  "tts_espeak_measured": {"latency_ms_median": 13.8, "latency_ms_min": 13.2,
#    "latency_ms_max": 15.0, "wav_bytes_last": 82146, "retained": false}, ...}
cargo test --locked --no-default-features --bin begira -- voice:: --nocapture
# 7 passed (BEG133-BARGE-IN stop_latency_ms=0 guide_paused=true turn_cancelled=true;
#  BEG133-TTS-REAL elapsed_ms=20 wav_bytes=82146 retained=false)
cargo test --locked --no-default-features --bin begira -- voice:: guide:: turn:: web_delegate:: ontology:: garantias:: acp::
# 94 passed; 0 failed (corrida conjunta)
cargo test --locked --no-default-features
# 632 passed en unitarias + suites de integración, 0 failed
begira voice                  # vad real; whisper/piper double_only_not_run; espeak-ng real; exit 0
begira voice --help           # uso por stderr; exit 2
node lab/042-puertas/generar-contratos.mjs --check        # contratos.md al día (sin regenerar)
node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro   # puro: estado=ok 53/53, 0 fallidas, 0 bloqueadas
node lab/042-puertas/run-puertas.mjs --comprobar-unidades # selección, evaluación y ejecución cuadran por separado, exit 0
rustfmt --edition 2021 --check src/voice.rs               # limpio (solo voice.rs; el resto del crate conserva su formato previo)
```

Sin warnings nuevos en los ficheros tocados (los de la
compilación son previos en `mcp.rs`, `pipelinek.rs`,
`pressure.rs`, `tabhost.rs`).

## Límites declarados

- **Sin captura real de micrófono**: la sesión consume
  frames PCM ya entregados por quien llama, bajo el mismo
  consentimiento. Cablear arecord/PipeWire (o el portal)
  es el paso siguiente; aquí el bucle acústico completo
  micrófono→VAD→parada de altavoz es **NOT_RUN** y no se
  presentó ningún doble como micrófono real.
- **Latencia de parada medida en proceso** (`0 ms` onset→
  intervención aplicada): es la decisión del módulo, no el
  silencio audible. La granularidad física es el frame de
  20 ms; detener la reproducción en un sink real no se midió.
- **ASR real sin ejercitar**: `recognize_with_whisper`
  sigue la CLI habitual de openai-whisper y solo corre
  donde el binario existe; en esta máquina no existe y su
  estado es NOT_RUN en sonda, test y tabla. Un runtime real
  medido llevará su medición propia sin cambiar la sonda.
- **La síntesis real mide proceso+fichero**, no
  reproducción: el WAV es transitorio (se borra tras medir)
  y `retained:false`; la latencia hasta el oído no se midió.
- El VAD es de umbral fijo (500 RMS) sin adaptación al
  hablante ni robustez a ruido medida: los fixtures son
  frames sintéticos (silencio/tone). La precisión del doble
  ASR mide el arnés, no ningún reconocimiento real.
- `barge_in` es lógica de módulo sobre la guía/turno/
  delegación ya cableados por tests directos: exponerla
  como ruta del supervisor (o gesto físico de micrófono
  que la dispare) queda fuera de este incremento, como la
  selección de canal de BEG-131.
- No corrido (declarado, no PASS): perfil completo con
  wasmtime (`--locked` por defecto). El módulo nuevo no
  depende de features y la suite ligera completa sí corrió.
