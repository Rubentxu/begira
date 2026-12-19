# Integraciones del ecosistema

Begira se integra mediante contratos explícitos de solo lectura o ingestas saneadas (nunca invade ni parchea el código ajeno). Aquí tienes las recetas reales para **NextDraw**, **PipelineK**, **IkasForge** y **aplicaciones propias**.

---

## 1. NextDraw (escena, comparación pantalla/SVG/PNG y explicación de recorte)

Begira nunca ejecuta puentes de escritura ni fuerza exportaciones sobre una sesión viva de NextDraw: verifica sellos `(instancia, documento, fuente, revisión, vista)` sobre muestras ya autorizadas.

### Comprobar disponibilidad del puente

```bash
begira nextdraw diagnose
```

Si el puente WebMCP autorizado no está presente, `diagnose` declara qué falta y el recorrido humano sigue disponible.

### Resolver texto vinculado a un contenedor (`BEG-017`)

Lee lecturas JSONL ya obtenidas por el anfitrión autorizado desde `stdin`:

```bash
begira nextdraw resolve \
  --container box-1 \
  --instance inst-1 \
  --document doc-1 \
  --source scene \
  --revision rev-3 \
  --view main < lecturas.jsonl
```

Cualquier lectura de otro documento (aunque el `id` coincida) se descarta; las revisiones caducadas se marcan explícitamente.

### Comparar pantalla / SVG / PNG y explicar origen de recorte (`BEG-019`, `BEG-035`)

```bash
begira nextdraw compare --file muestras.json
begira nextdraw explain --file muestras-con-medida.json
begira nextdraw watch --file recibos.jsonl        # escucha pasiva de recibos de autoguardado (BEG-018)
```

- `compare` clasifica la etapa sin adivinar (`estilo-sin-aplicar`, `desviacion-de-pantalla`, `recorte-exclusivo-png` o `comparacion-invalida`).
- `explain` vincula una medida interna autorizada (mismo texto, revisión, vista, destino y operación exactos) para distinguir si el recorte nace en la medición o en la caja de exportación; si falta el puente, conserva el diagnóstico sin guardar nada.

### Regla de recorte nativa compartida (`BEG-034`)

```bash
begira clipping --file evidencia.tsv
```

Devuelve solo el resumen JSON acotado (`begira.clipping/1`) sin anchos ni texto medido; ante falta de fuente, escala distinta o hueco relevante no afirma recorte y conserva la razón.

---

## 2. PipelineK (explicación de ejecuciones, seguimiento y consola)

En PipelineK, `pipelinek events --typed --follow` puede terminar con código `0` aunque el job haya fallado. Begira usa el `outcome` del evento `RunFinished` filtrado por `runId` como fuente de verdad (`BEG-016`), nunca el código del lector.

```bash
# Explicar una ejecución concreta
begira pipelinek explain --run "$RUNID" --db /ruta/a/journal.db

# Seguir eventos en streaming (una sola vez por evento, cursor persistente)
begira pipelinek follow --run "$RUNID" --db /ruta/a/journal.db --state /tmp/pk-state.json

# Extracto depurado (sin escapes ANSI) de la consola del paso fallido, bajo demanda
begira pipelinek excerpt --run "$RUNID" --db /ruta/a/journal.db --control-dir /ruta/a/control
```

(También acepta `--events-file FICHERO` en lugar de `--db DB`, y `--pipelinek-bin BIN` si el binario no está en `PATH`.)

Códigos de salida:

- `0`: éxito confirmado (`RunFinished` exitoso)
- `1`: fallo confirmado u otro error
- `2`: error de uso
- `3`: seguimiento interrumpido (sin terminal propio; reanuda con el mismo `--state` sin duplicar avisos)

Begira invoca únicamente verbos de lectura de PipelineK (`events`, `console`): nunca relanza jobs.

---

## 3. IkasForge (Studio v3 local-first)

IkasForge Studio v3 es una aplicación **Go local-first** que corre en loopback (`127.0.0.1`) y usa como interfaz principal la extensión **IkasForge Aula** para VS Code (su antigua interfaz web v3 quedó congelada con lápida `410 web_ui_sunset`). Por tanto, la integración recomendada con Begira es a nivel de **proceso/CLI, telemetría OTLP/JSON y agente MCP de solo lectura** (sin suponer ningún puente WebMCP web para la UI retirada).

```bash
# 1. Arranca el Core o una práctica de IkasForge bajo supervisión de Begira
begira run --obi-service ikasforge-core --obi-producer otlp-local -- ikasforge serve

# 2. Observa estado, proceso y presión del grupo desde otra terminal
begira status --socket "$SOCK"
begira process --socket "$SOCK"
begira obi-status --socket "$SOCK"

# 3. Si el Core emite trazas OTLP/JSON, ingiérelas en el supervisor
begira otlp-producer --socket "$SOCK" < trazas.jsonl
curl --unix-socket "$SOCK" "http://localhost/v1/traces/explain?trace_id=$TRACE_ID"

# 4. Comparte la sesión en solo lectura con un agente externo (Codex / Claude Code / OpenCode)
begira mcp --socket "$SOCK"
```

Si despliegas un productor OBI externo separado para el servicio Go en loopback, configura `telemetry.obi_service` en `~/.config/begira/config.toml` (`begira config set telemetry.obi_service ikasforge-core`) o pásalo en `begira run --obi-service ikasforge-core`. Begira no instala sondas de kernel ni eleva privilegios.

---

## 4. Tus propias aplicaciones

### A. Ingesta OTLP/JSON saneada (`BEG-029`)

Begira expone `POST /v1/traces` en el socket de la sesión y la herramienta CLI `begira otlp-producer --socket "$SOCK"` (una carga OTLP/JSON por línea de `stdin`):

```bash
begira otlp-producer --socket "$SOCK" < trazas.jsonl
curl --unix-socket "$SOCK" http://localhost/v1/traces
curl --unix-socket "$SOCK" "http://localhost/v1/traces/explain?trace_id=$TRACE_ID"
curl --unix-socket "$SOCK" http://localhost/v1/health
```

El supervisor sanea por lista cerrada (descartando cabeceras, contenidos y atributos ajenos, siempre contados) y correlaciona únicamente por `traceId`, `parentSpanId`, `links`, `begira.instance` y `begira.operation` — nunca por proximidad temporal.

### B. Productor OBI externo de solo lectura (`BEG-030`)

Si tu aplicación no tiene SDK de telemetría, puedes apuntar un productor OBI externo autorizado al socket `0600` marcando los spans con `begira.source=obi` y el `service.name` declarado:

```bash
begira run --obi-service mi-api --obi-producer obi-local -- ./mi-api
begira obi-status --socket "$SOCK"
```

Sin entregas en ámbito, `obi-status` declara `configured_no_producer_detected` sin bloquear la sesión.

### C. Hechos de dominio (aceptado vs confirmado vs rechazado, `BEG-015`)

Un productor separado puede declarar capacidades y emitir hechos explícitos por `stdin`:

```bash
begira ext-producer --socket "$SOCK" --instance inst-1 <<'EOF'
capabilities inst-1 1 1 1
accepted op-42 inst-1
confirmed op-42 inst-1
EOF

curl --unix-socket "$SOCK" http://localhost/domain/operations
```

Los estados posibles por operación son `pending`, `confirmed`, `rejected` y `conflict`.

### D. Aplicaciones web con WebMCP (`BEG-010`)

Si tu aplicación web expone herramientas vía `document.modelContext` (p. ej. Chromium con `--enable-features=WebMCP`), al compartir la pestaña desde la extensión MV3 Begira las cataloga en `status.webmcp` con identidad, generación, marco (`principal`), formulario vinculado y efectos declarados (o `unknown` si no se afirman en positivo). Descubrir **nunca** ejecuta herramientas.

### E. MCP bidireccional seguro (`BEG-020` / `BEG-021`)

- **Para que un agente lea tu sesión:** usa `begira mcp --socket "$SOCK"` (ver [agents.md](agents.md)).
- **Para leer un recurso concreto de tu backend autorizado:** usa `begira mcp-query` indicando explícitamente `--server-id`, `--expect-name`, `--expect-version`, `--resource`, `--instance`, `--object` y `--operation`.

### F. Analizadores WASM acotados (`BEG-033`)

En builds con la feature por defecto `wasm-analyzer` habilitada:

```bash
begira wasm-rules --component regla.wasm --session sess-1 \
  --op build:1200:ok --op test:450:error \
  --fuel 100000 --timeout-ms 100
```

Deniega toda importación (red, archivos, actuación) y acota CPU (`fuel`), tiempo (`epoch`), memoria y tamaño de respuesta según el contrato `wit/analyzer.wit` (ver [contratos.md](contratos.md)). En builds `--no-default-features` devuelve el error tipado `engine_unavailable`.
