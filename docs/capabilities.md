# Catálogo de capacidades (8 perfiles progresivos)

Begira organiza sus capacidades en **8 perfiles progresivos** con estados honestos comprobados en vivo por `begira capabilities --json`. Un doble, una sonda o un portal presente **nunca** se presentan como una capacidad real en marcha.

## Leyenda de estados

| Estado (`status`) | Significado exacto |
| --- | --- |
| `operational` | Funciona en el entorno actual con los componentes reales ya disponibles |
| `needs_config` | El binario o el host tienen soporte parcial/opcional, pero falta configurar flags, variables, endpoint o perfil |
| `experimental_partial` | Existe una parte real operativa o probada, pero otra parte sigue pendiente de gesto humano, pesos/binario externo o validación adicional (`NOT_RUN`) |
| `absent_not_run` | No está instalado o configurado en este host; Begira declara la ausencia sin inventar datos |

## Resumen verificado en el host de referencia

Instantánea literal de `begira capabilities --json` ejecutada sobre el binario compilado con `--no-default-features` en Linux `x86_64` / Wayland (NVIDIA GeForce RTX 4060 Ti, arneses `codex`, `claude`, `opencode`, `agy` en `PATH`):

```json
{
  "version": "0.1.0",
  "host_contract_version": 1,
  "features": { "wasm_analyzer": false, "jev_real": false },
  "harnesses": ["codex", "claude", "opencode", "agy"]
}
```

> [!NOTE]
> Tu salida exacta de `begira capabilities --json` variará según tu distribución, las features compiladas (`wasm_analyzer`, `jev_real`), el navegador registrado y las herramientas presentes en `PATH`.

| # | Perfil | Estado observado | Motivo / alcance verificado |
| --- | --- | --- | --- |
| 1 | `core` | `operational` | PTY lista (`/dev/ptmx`) y directorio de sockets escribible (`/run/user/1000`). Incluye `run`, `status`, `wait`, `process`, `pressure`, `screen`, `events`, `mark`, `evidence`, `guide`, `uat`, `finding`, `turn`, `remote`, `mcp`, `acp`, `shoulder`, `pipelinek`, `nextdraw` y `clipping`. |
| 2 | `observability` | `operational` | Ingesta OTLP/JSON integrada (`POST /v1/traces`, `begira otlp-producer`, `GET /v1/traces/explain`, `GET /v1/health`). OBI/eBPF es **estrictamente consumo en solo lectura de un productor externo separado** (`begira obi-status`): Begira nunca instala sondas de kernel ni eleva privilegios. Sin productor desplegado, OBI queda en `NOT_RUN`. |
| 3 | `desktop` | `experimental_partial` | Portal Wayland y socket PipeWire presentes, pero **portal presente ≠ captura**: sin gesto humano explícito de consentimiento no hay frame (`BEG-146`). AT-SPI automatizado probado contra ensayo GTK, pero la **pasada humana con Orca en Wayland (`BEG-062`) sigue pendiente e intransferible**. |
| 4 | `browser` | `absent_not_run` | Sin manifiestos Native Messaging (`com.begira.tab.json`) instalados en este host. Al registrar la extensión MV3 (`begira setup --capability browser --extension-id <ID>`), habilita compartir solo la pestaña elegida y el catálogo WebMCP de solo lectura (sin ejecutar herramientas). |
| 5 | `cognitive` | `needs_config` | En el build `--no-default-features`, `wasm-analyzer=false` y `jev-real=false`, y `jev_endpoint_set=false`. Con el perfil por defecto (`default = ["wasm-analyzer"]`), `begira wasm-rules` está disponible con `wasmtime`. El transporte HTTP/TLS real hacia Jev (`--features jev-real`) es opt-in. Los arneses externos (`codex`, `claude`, `opencode`, `agy`) se detectan solo para integración MCP/ACP. |
| 6 | `perception` | `experimental_partial` | OCR real con `tesseract` (`5.5.5` en el host de referencia) operativo y medido (`BEG-147`). `omniparser` y `dexter` reales están en `NOT_RUN` (sin comando ni pesos configurados); los dobles etiquetados jamás cuentan como modelos reales. |
| 7 | `predictive` | `experimental_partial` | Baseline estadístico `EWMA/CUSUM` real operativo en arnés sintético (predice estacionaria, abstiene en deriva, descarta obsoletos). Los modelos aprendidos / **JEPA real** siguen en `NOT_RUN` sin ruta de modelo real configurada (`BEG-149`). |
| 8 | `voice` | `experimental_partial` | VAD en proceso + `espeak-ng` real en `PATH` y reproducción interrumpible vía `paplay` verificada (`BEG-148`). Reconocimiento `whisper` y síntesis `piper` están en `NOT_RUN` (sin binario; y `piper` sin productor en el crate). |

## Límites clave y evidencia atribuida

### `observability` — OBI/eBPF de mínimo privilegio (solo productor externo)

Begira **no** incluye sondas eBPF, no requiere `CAP_BPF`/`CAP_SYS_ADMIN` ni `sudo`, y no captura tráfico del kernel. Su adaptador OBI (`BEG-030`) consume mediciones OTLP/JSON enviadas por un productor externo autorizado a `POST /v1/traces` con `begira.source=obi` y el `service.name` declarado en `--obi-service`. Si no hay entregas en ámbito, `begira obi-status` informa `configured_no_producer_detected` sin bloquear la sesión.

### `desktop` — Wayland/PipeWire (`BEG-146`) y Orca (`BEG-062`)

- **Wayland/PipeWire (`BEG-146`):** la captura real de frames requiere un gesto humano explícito en el diálogo de screencast del escritorio (AC1 = `NOT_RUN` / `awaiting_human_gesture`). En la verificación de [../BEG-146-VERIFICACION.md](../BEG-146-VERIFICACION.md) se documentó un incidente real: una llamada `ScreenCast.CreateSession` sin `session_handle_token` hizo abortar `xdg-desktop-portal`, por lo que Begira valida ambos tokens en local antes de hablar con el portal.
- **AT-SPI y Orca (`BEG-062`):** el lector QA `extension/tests/atspi-adapter.py` y las reglas puras en `src/atspi.rs` están verificados de forma automática contra un ensayo GTK (con descarte contado de otras apps). Sin embargo, la **pasada humana con Orca en Wayland (`BEG-062`, citada también en [../BEG-152-VERIFICACION.md](../BEG-152-VERIFICACION.md) y [../extension/tests/atspi-informe.md](../extension/tests/atspi-informe.md))** no se ha ejecutado y es **intransferible**: ninguna prueba automatizada ni doble la sustituye.

### `perception` — Modelos reales vs dobles (`BEG-147`)

Detalle completo en [../BEG-147-VERIFICACION.md](../BEG-147-VERIFICACION.md):

- **Tesseract OCR (real):** medido en `tesseract 5.5.5` (fixture PNG `ocr-texto.png`, 2/2 tokens; también límites de tamaño, ruido e idioma).
- **OmniParser / Dexter (reales):** `NOT_RUN` salvo que existan **comando y pesos** en las variables `BEGIRA_OMNIPARSER_CMD` + `BEGIRA_OMNIPARSER_WEIGHTS` / `BEGIRA_DEXTER_CMD` + `BEGIRA_DEXTER_WEIGHTS` (o pesos por defecto en `$XDG_DATA_HOME/begira/models/<clase>`). Los dobles (`omniparser-double@v1`, `dexter-double@v1`) nunca cuentan como modelo real.

### `voice` — Voz local y barge-in (`BEG-148`)

Detalle completo en [../BEG-148-VERIFICACION.md](../BEG-148-VERIFICACION.md):

- **Síntesis y reproducción real interrumpible:** `espeak-ng` + `paplay` (PulseAudio sobre PipeWire) probados con corte real (barge-in) y liberación de flujo verificada con `pactl`. Interrumpir jamás cuenta como respuesta del usuario ni concede permisos.
- **Whisper / Piper:** `NOT_RUN` sin binario en `PATH` (`piper` tampoco tiene productor en el crate). La captura de micrófono real en ambiente no se ejercita en la suite automática.

### `predictive` — EWMA/CUSUM vs JEPA (`BEG-149`)

Detalle completo en [../BEG-149-VERIFICACION.md](../BEG-149-VERIFICACION.md):

- **Baseline real por defecto:** `EWMA/CUSUM` es el único proveedor predictivo real por defecto.
- **JEPA real opcional:** solo se considera disponible si existe una ruta real en `BEGIRA_JEPA_MODEL` o `BEGIRA_JEPA_MODEL_PATH`. Sin ella queda en `NOT_RUN` (`keep_baseline_sole_real`). El doble `jepa-double@v1` nunca se adopta como modelo real.

## Cómo consultar el vocabulario epistemológico

Begira separa estrictamente observación, situación, decisión, predicción, hipótesis, hallazgo, autorización y cobertura. Antes de interpretar salidas de informes o JSON, consulta [glosario.md](glosario.md).
