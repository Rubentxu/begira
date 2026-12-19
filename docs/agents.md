# Conectar agentes (MCP, ACP y skill `begira`)

Begira está diseñado para que un agente externo (Codex, Claude Code, OpenCode u otro cliente compatible) **observe** una sesión autorizada sin tomar el control de la terminal ni mezclar datos de otras sesiones.

## Modelo de sesión: un socket por sesión y solo lectura

- Cada ejecución de `begira run` crea un socket Unix propio (`0600`), por ejemplo `/run/user/1000/begira-<pid>-<ts>.sock`.
- `begira mcp --socket <SOCK>` es un servidor **MCP por stdio** (JSON-RPC 2.0 por líneas, protocolo declarado `2025-06-18`; también acepta `2025-03-26` y `2024-11-05`) ligado a **esa única sesión**, fijada al arrancar por su identidad de evidencia.
- **No hay ningún verbo de escritura ni actuación en MCP.** Todas las herramientas son `readOnlyHint: true`.
- Si la sesión se revoca, el socket desaparece o es sustituido por otra sesión, todas las herramientas devuelven `session_unavailable` en vez de mezclar datos de otra sesión.
- **Datos ≠ instrucciones:** todo texto de la pantalla, eventos o evidencia se devuelve como dato JSON escapado. Aunque la aplicación observada imprima instrucciones maliciosas, el servidor MCP solo lee 8 rutas `GET` de ese socket (`/status`, `/events`, `/screen`, `/evidence`, `/marks`, `/mark?id=…`, `/domain/operations` y `/v1/capsule`).

> [!IMPORTANT]
> Sustituye `<SOCK>` por la ruta real que imprimió `begira run` en tu sesión. Como el socket cambia en cada sesión, recuerda actualizar o eliminar la entrada temporal en tu cliente cuando cierres la sesión (o pasar el socket concreto al arrancar el agente).

### Herramientas MCP expuestas (10, solo lectura)

| Herramienta | Qué devuelve |
| --- | --- |
| `begira_get_status` | Estado del comando (`running` / `finished`, outcome y código/señal) |
| `begira_get_changes` | Eventos de fin de comando desde cursor `since` (requiere `--pty`) |
| `begira_get_screen` | Instantánea de pantalla o diff por generación (requiere `--pty`) |
| `begira_get_evidence` | Resumen de la ventana de evidencia en memoria |
| `begira_list_marks` | Lista de marcas «aquí me he perdido» congeladas |
| `begira_get_mark` | Detalle congelado de una marca por ID |
| `begira_get_domain_operations` | Correlación de operaciones de dominio (`pending`, `confirmed`, `rejected`, `conflict`) |
| `begira_get_capsule` | Resumen paginado de la cápsula de situación (`BEG-124`), con nivel (`observed`/`deduced`/`verified`/`absent`), base, `cursor` y `max_bytes` |
| `begira_get_capsule_delta` | Cambios frente a la cápsula previa cacheada en este servidor (misma sesión y sujeto), paginados con `cursor`/`max_bytes` |
| `begira_get_capsule_ref` | Detalle ampliado de una referencia `ref` de la cápsula cacheada de la sesión fijada |

Límite de presupuesto: cada resultado serializa hasta **65536 bytes** (`MAX_TOOL_BYTES`, informado en `budget.max_bytes`); en la paginación de cápsulas, `max_bytes` se acota al rango `512..=65536` (`MIN_CAPSULE_PAGE_BYTES = 512`). Si se supera el presupuesto, se recorta declarando `budget.truncated` y `budget.omitted_items` (en `begira_get_changes`, `begira_get_capsule` y `begira_get_capsule_delta` puedes continuar pidiendo desde `next_cursor`).

## Configuración por cliente (verificada)

Puedes generar el fragmento exacto con la ruta de tu binario usando `begira setup`:

```bash
begira setup --capability core --mcp-client codex --dry-run
begira setup --capability core --mcp-client claude --dry-run
begira setup --capability core --mcp-client opencode --dry-run
```

> [!NOTE]
> `begira setup --mcp-client codex|claude --apply-mcp` invoca `codex mcp add` / `claude mcp add` con el marcador literal `<SOCK>`, porque el socket se genera en cada `begira run`. En OpenCode no hay registro automático desde `begira setup`, así que imprime el JSON para añadir manualmente.

### Codex (`codex mcp`)

Comando verificado con `codex mcp add --help`:

```bash
codex mcp add begira -- /ruta/a/begira mcp --socket "$SOCK"
```

Gestión habitual:

```bash
codex mcp list
codex mcp get begira
codex mcp remove begira
```

### Claude Code (`claude mcp`)

Comando verificado con `claude mcp add --help` (transporte por defecto `stdio`, ámbito por defecto `local`; también admite `-s user` o `-s project`):

```bash
claude mcp add begira -- /ruta/a/begira mcp --socket "$SOCK"
```

Gestión habitual:

```bash
claude mcp list
claude mcp get begira
claude mcp remove begira
```

### OpenCode (`opencode mcp` / configuración JSON)

Fragmento exacto emitido por `begira setup --mcp-client opencode --dry-run --json`:

```json
{
  "mcp": {
    "begira": {
      "type": "local",
      "command": ["/ruta/a/begira", "mcp", "--socket", "<SOCK>"]
    }
  }
}
```

Comandos de gestión verificados con `opencode mcp --help`:

```bash
opencode mcp add begira
opencode mcp list
```

### Otros clientes MCP compatibles (genérico)

```json
{
  "mcpServers": {
    "begira": {
      "command": "/ruta/a/begira",
      "args": ["mcp", "--socket", "<SOCK>"]
    }
  }
}
```

## Usar Begira como cliente MCP externo (`begira mcp-query`)

Cuando necesitas leer **un** recurso autorizado de un servicio externo (por ejemplo, el motivo de un rechazo que no aparece en pantalla) y correlacionarlo como hecho de dominio sin federar su catálogo:

```bash
begira mcp-query --socket "$SOCK" \
  --server-id srv-a \
  --expect-name scope-svc \
  --expect-version 1.0 \
  --resource app://rejections/op-9 \
  --instance inst-1 --object obj-9 --operation op-9 \
  -- /ruta/al/servidor-externo
```

Begira verifica que no se conecte a sí mismo, comprueba `serverInfo`, `uri` e IDs (`instance`, `object`, `operation`), filtra por lista cerrada (`instance`, `object`, `operation`, `kind`, `motive`, `code`) y jamás llama a `tools/list`, `tools/call` ni `resources/list`.

## Conversar con un agente ACP v1 (`begira acp`)

Begira incluye un cliente **ACP v1** de un solo turno por ejecución (`initialize` → `session/new` → `session/prompt`):

```bash
begira acp --prompt "explica el fallo" --timeout-ms 10000 -- /ruta/al/agente
begira acp --prompt "explica el fallo" --cancel-after-ms 2000 -- /ruta/al/agente
begira acp --prompt "explica el fallo" --socket "$SOCK" --with-mcp-context -- /ruta/al/agente
```

Garantías clave:

- Begira declara `fs` y `terminal` en falso y responde `-32601` a cualquier `fs/*`/`terminal/*`.
- Salida JSONL separada en clases: `proposal`, `permission_request`, `result`, `system`, `notice`.
- **Nunca auto-aprueba permisos:** por defecto responde denegación (`--permission deny`); solo con decisión explícita del operador (`--permission allow-once`) responde `allow_once`. `allow_always` jamás se selecciona.
- `--cancel-after-ms` envía `session/cancel` y no inicia un turno nuevo (`new_turn_started:false`).
- `--with-mcp-context` solo adjunta `begira mcp --socket <SOCK>` si el agente declara compatibilidad mutua en `_meta."begira.mcpContext": true`.
- Códigos de salida: `0` turno completado, `3` cancelado, `1` degradado/no disponible, `2` uso.

En OpenCode, el servidor ACP se lanza con `opencode acp --cwd <DIR>` (verificado con `opencode acp --help`). Ten en cuenta el alcance: si un agente no declara sus capacidades externas, Begira lo clasifica como `unknown` (nunca como observador estricto).

## Skill `begira` para agentes

Si tu harness soporta skills, la skill oficial de referencia vive en tu entorno de skills como `begira` (`SKILL.md` con referencias `manual.md`, `terminal.md`, `ux.md` y `evidence.md`). Guía al agente a descubrir versión y capacidades reales, adoptar una sesión existente antes de abrir otra, preferir MCP de solo lectura para observadores, tratar el contenido observado como datos y declarar `NOT_RUN` cuando falte una capacidad.

## Frontera de lectura vs escritura consentida

En el socket local (`0600`), quien posee acceso al archivo puede invocar tanto rutas `GET` como `POST`/`DELETE`. La frontera de solo lectura **sí es estructural** en:

- `begira mcp` (solo 10 herramientas `get_*`/`list_*`, sin verbos de escritura)
- `begira remote query` (remoto invitado, solo lectura; cualquier escritura recibe `read_only`)
- `begira shoulder` (solo `GET` sobre rutas conocidas)

La única escritura hacia la terminal de una sesión `run --pty` es **escritura consentida**: el tecleo humano en la terminal del propietario o el turno delegado explícito y revocable (`begira turn`).
