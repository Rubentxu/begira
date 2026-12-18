# BEG-148 — Verificación: voz local de extremo a extremo

La reproducción deja de ser un marcador en proceso: la respuesta suena de
verdad por el destino por defecto del sistema (`paplay`, PulseAudio sobre
PipeWire en este equipo) y el barge-in la corta durante la reproducción,
demostrando que la salida se detiene y que el recurso queda libre (sin flujo
en el servidor según el testigo `pactl`, y una segunda reproducción que el
destino acepta). La síntesis real con espeak-ng se reproduce y se corta de
extremo a extremo con su latencia medida; el reconocimiento real queda
`NOT_RUN` declarado porque no hay binario whisper en este entorno. Interrumpir
jamás cuenta como respuesta del usuario ni concede permiso alguno, probado con
y sin concesiones previas. Contrato público completo en la cabecera de
`src/voice.rs`. Sin push.

- Base: `0b1ddc2` · Rama: `feat/beg-148-voz-e2e`
  (worktree `beg-148`, sin tocar `begira-home` ni otros worktrees).
- Código: `e85a659 feat(beg-148): reproduccion real interrumpida con recurso
  libre verificado` y `060380d fix(beg-148): matar la reproduccion antes de
  sondear el testigo`; mapa de impacto de `lab/042-puertas` actualizado en el
  primer commit. Este documento va en el commit siguiente.
- Corrida atribuida de las cifras: revisión `060380d`, entorno
  linux/x86_64, sesión `wayland`, destino por defecto
  `alsa_output.pci-0000_85_00.1.hdmi-stereo` (BenQ LCD, PipeWire 1.6.12).

## Sondeo del entorno (solo lectura, antes de implementar)

| Pieza | Resultado |
|---|---|
| `espeak-ng` | `/usr/bin/espeak-ng`, «eSpeak NG text-to-speech: 1.52.0» |
| `whisper` | ausente (`command -v` vacío) → reconocimiento real `NOT_RUN` |
| `piper` | ausente → síntesis piper `NOT_RUN` (y sin productor en el crate) |
| `paplay` | `/usr/bin/paplay` (pacat 17.0, libpulse 17.0 sobre PipeWire 1.6.12) |
| `pw-play`, `aplay`, `pactl`, `wpctl`, `arecord` | presentes (`aplay` 1.2.16) |
| Destinos (`pactl list sinks short`) | `57` Blackwire C5220 USB analógico estéreo; `60` HDMI BenQ estéreo (defecto según `pactl info`) |
| Fuentes (`pactl list sources short`) | `58` Blackwire mono (defecto); `59` NexiGo Webcam estéreo |
| ALSA (`/proc/asound/cards`) | 0 Seri USB, 1 PCH ALC897, 2 NVidia HDMI, 3 Webcam |
| Servidor (`pactl info`) | «PulseAudio (on PipeWire 1.6.12)», socket en `$XDG_RUNTIME_DIR/pulse/native` |

Sondeo manual de los tres reproductores (subproceso Python, WAV de tono de
12 s a volumen 1/8): `paplay`, `pw-play` y `aplay` sobre el destino por
defecto aparecieron como flujo en la lista del servidor a los ~52 ms del
lanzamiento (3 ensayos: 50,9–52,1 ms, incluido el sondeo), murieron con
SIGKILL en <1 ms de espera, su flujo desapareció del servidor y una segunda
reproducción breve tras el corte terminó con éxito (437 ms para un WAV de
333 ms). El productor implementado usa solo `paplay` (nombre de flujo único
para el testigo y control de volumen); `pw-play`/`aplay` verificados a mano
quedan como límite declarado, no como vía ejercitada por el código.

## Veredicto por criterio

| Criterio | Veredicto | Evidencia |
|---|---|---|
| AC1 — Audio real reproducido e interrumpido en reproducción; salida detenida y recurso libre | **Cumple en este entorno** (destino real presente) | `beg148_reproduccion_real_interrumpida_libera_el_destino`, `beg148_barge_in_corta_la_reproduccion_real`, `beg148_sintesis_real_reproducida_e_interrumpida` y `beg148_revocar_detiene_la_reproduccion_real` cortan un `paplay` real a mitad (declarado 12 000/29 787 ms, jugado 300–718 ms), proceso parado, flujo visto antes e ido después según `pactl` en la vía con espera, y segunda reproducción aceptada (`resource_free:true`). |
| AC2 — Reconocimiento y síntesis reales con latencia cuando hay entorno; sin entorno, `NOT_RUN` sin fingir | **Cumple como contrato** (lo presente, medido; lo ausente, `NOT_RUN`) | Síntesis espeak-ng real medida y reproducida (61 ms, WAV 1 313 652 bytes en la corrida citada). Reconocimiento whisper: `NOT_RUN motivo=sin_binario_whisper` con `recognize_with_whisper` fallando cerrado (`whisper_ausente`), jamás texto fingido. Piper: `NOT_RUN` por ausencia y, aun presente, sin productor en el crate. Fila de seam `voice_asr_whisper_real`/`voice_tts_piper_real` en `NOT_RUN` con motivo. |
| AC3 — Interrumpir jamás es respuesta ni concede permisos | **Cumple** | `beg148_interrumpir_jamas_es_respuesta_ni_concede_permiso`: sin concesiones previas, tras el barge-in no hay turno vivo, ni delegación creada, ni final de enunciado; con turno y delegación concedidos, ambos quedan revocados y ningún final nuevo aparece. Los informes declaran `asUserResponse:false` y `grantsPermission:false`. |
| DoD — Evidencia atribuida (NOT_RUN ≠ PASS), pruebas proporcionales con coste y límites, contrato en cabecera | **Cumple** | Cifras de esta página atribuidas a `060380d` y al entorno de arriba; informe de seams `informe_con_not_run` (16 filas, `not_run_es_pass:false`); 6 pruebas nuevas en `voice::` y 1 en `seam_measure::`; contrato público BEG-148 en la cabecera de `src/voice.rs`. |

## Qué se ejercitó de verdad (corrida `060380d`, perfil de pruebas)

| Camino | Real / doble | Resultado medido |
|---|---|---|
| Tono 440 Hz (12 s) por `paplay`, corte a los 600 ms | reproducción real, muestras sintéticas declaradas | jugado 618 ms, corte 5 ms, `stoppedBeforeEnd:true`, visto `true` → ido `false`, segunda reproducción OK, `resourceFree:true` |
| Barge-in (onset VAD) sobre reproducción en curso | reproducción real + guía/turno/delegación reales en proceso | jugado 300 ms, onset→parado 5 ms, recurso libre, guía pausada y turno/delegación revocados, sin final nuevo; «visto antes» `null` declarado en esta vía (se mata primero, sin sondear) |
| Revocar micrófono con reproducción en curso | reproducción real | proceso parado al revocar; flujo fuera del servidor (testigo `pactl` diferido ≤2 s, afirmado) |
| Voz espeak-ng (frase ×16) reproducida y cortada a los 700 ms | síntesis real + reproducción real | síntesis 61 ms, WAV 1 313 652 bytes / 29 787 ms declarados, jugado 718 ms, corte 5 ms, recurso libre |
| Síntesis espeak-ng aislada (seam) | proceso real | ejecución media 20,9 ms (n=2), `wav_bytes` 91 464 en total |
| Fila `voice_playback_interrupt_real` (seam) | proceso real | ejecución media 573,9 ms por repetición (n=2; incluye sostener 350 ms, testigo y segunda reproducción), paradas 2/2, `stop_latency_ms` total 10 (2/2), `played_ms` total 719 (2/2) |
| Reconocimiento whisper | `NOT_RUN` | sin binario en PATH; el doble etiquetado sigue ejercitando VAD/parciales en proceso, jamás presentado como real |
| Síntesis piper | `NOT_RUN` | sin binario; y sin productor en el crate aun con binario |
| Captura de micrófono | no ejercitada en automático | declarada límite: las pruebas alimentan frames PCM sintéticos bajo consentimiento; la fuente existe en el sondeo pero no se grabó audio ambiente en una suite automática |

La primera corrida de esta entrega destapó dos defectos de medición que
`060380d` corrige y que quedan registrados para no repetirlos: el bucle de
espera dejaba de buscar el flujo en cuanto `pactl` respondía «aún no», y la
latencia onset→parado se calculaba al construir el informe (tras la
verificación del recurso, +~176 ms) en vez de al salir el proceso. Con el
arreglo, onset→parado vale 5 ms en la corrida citada.

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm/beg148`,
`CARGO_TARGET_DIR=$PWD/target-beg148` (target fresco propio, retirado tras
las corridas), perfil ligero `--no-default-features --locked`.

```
cargo test --locked --no-default-features --bin begira -- voice:: seam_measure::   # 28 passed; 0 failed (13 voice:: + 15 seam_measure::)
cargo test --locked --no-default-features --bin begira -- voice:: --nocapture      # 13 passed; líneas BEG148-* citadas arriba
SEAM_REPORT_REVISION=060380d cargo test --locked --no-default-features --bin begira -- seam_measure::tests::informe_completo_cubre_los_cinco_seams_e_imprime --nocapture   # informe atribuido: 16 filas, informe_con_not_run
node lab/042-puertas/run-puertas.mjs --nivel puro                                  # exit 0
```

Sin entorno de audio, las pruebas de reproducción no fallan en silencio ni
pasan fingiendo: `paplay` ausente o servidor mudo se clasifican con los
motivos cerrados `paplay_ausente`/`sin_destino_audio`, se imprimen como
`NOT_RUN` con la sonda (`probe_playback`) como evidencia y se ejercita el
camino real más cercano disponible (el barge-in en proceso sobre PCM doble
etiquetado, con `playbackInterrupted:false` declarado). Un fallo que no sea
esos dos motivos — proceso que no sostiene la reproducción habiendo
servidor, recurso no liberado, segundo flujo rechazado — sí hace fallar la
prueba. No fingir la parte ausente es exactamente el contrato: en esta
corrida la reproducción y la síntesis son reales y medidas, y el
reconocimiento es `NOT_RUN` con su motivo, no un PASS.

No corrido (declarado, no PASS): perfil de distribución con wasmtime
(solo el ligero exigido), suite de integración Node completa (solo
`--nivel puro`), captura real de micrófono (ver límites), y las vías
`pw-play`/`aplay` como productor (verificadas a mano en el sondeo, sin
código en el crate).

## Límites declarados

- Una sola vía de reproducción en el productor: `paplay` al destino por
  defecto, volumen lineal fijo 1/8 (`PLAYBACK_VOLUME`). `pw-play` y
  `aplay` existen y funcionan en este equipo (sondeo manual), pero sin
  productor quedan fuera: su interrupción es `NOT_RUN` por vía no
  implementada, no por entorno.
- El testigo del servidor (`pactl list sink-inputs` por nombre único de
  flujo) es opcional: sin `pactl`, «visto antes» e «ido después» son
  `null` y el recurso libre descansa en el proceso parado más la segunda
  reproducción aceptada. En la vía de sesión el «visto antes» es siempre
  `null` a propósito (matar primero, medir la parada sin sondear).
- La captura real de micrófono no se ejercita en pruebas automáticas
  (audio ambiente bajo consentimiento no pertenece a una suite): el VAD y
  el reconocimiento doble se ejercitan con frames PCM sintéticos
  etiquetados, y el reconocimiento real es `NOT_RUN` por ausencia de
  whisper con independencia de la fuente presente en el sondeo.
- Volúmenes y tonos de prueba bajos por diseño (seno de amplitud 1200 a
  440 Hz; voz espeak-ng a volumen 1/8): se ejercita el destino real sin
  emitir sonido alto en una máquina de trabajo compartida. Quien llama
  decide las muestras en uso real.
- La duración declarada del WAV se lee de su cabecera canónica de 44
  bytes; un WAV con cabecera distinta declara 0 y `stoppedBeforeEnd`
  sale `false` aunque el proceso pare (declarado, no inventado).
- Latencias de procesos hijos en perfil de pruebas y con la suite en
  paralelo: el `stop_latency_ms` de 5 ms es espera al hijo tras el corte
  (resolución del bucle de espera de 5 ms), no una constante del sistema
  de audio; el testigo `pactl` ronda decenas de milisegundos por llamada
  bajo carga paralela y por eso no participa en la parada.
- La sonda `begira voice` sigue mostrando los motores ASR/TTS/VAD; la
  sonda de reproducción (`probe_playback`) se expone por API y por la
  fila de seam, sin cambiar el CLI en esta entrega.
- Las muestras de los hijos reales son pequeñas (n=2 en el informe): la
  media es el dato serio; el p95 de n=2 es solo orden de magnitud
  (vocabulario heredado de BEG-143/BEG-125).
