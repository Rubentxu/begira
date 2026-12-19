# Manual de usuario

Recetas prácticas de extremo a extremo para usar Begira en el día a día. Antes de empezar, asegúrate de haber completado [quickstart.md](quickstart.md).

## 1. Modelo de roles antes de copiar cualquier orden

Cada operación del socket local (`0600`) pertenece a una de cuatro clases:

| Clase | Qué incluye | Efecto sobre la terminal |
| --- | --- | --- |
| **CONSULTA** | `status`, `wait`, `process`, `pressure`, `screen`, `events`, `evidence`, `marks`, `domain/operations`, `v1/obi/status`, `mcp`, `shoulder`, `remote query` | Ninguno. Excepción declarada: `GET /guide`, `GET /uat` y `GET /uat/report` **evalúan** el paso y pueden avanzar su registro en el supervisor (nunca la PTY). |
| **CONTROL LOCAL** | `mark`, `discard`, `resize`, `guide --start/--hint/--pause/--resume/--abandon`, `uat --start/--help`, `finding save/delete`, `pressure pause/resume`, `domain/*`, `POST /v1/traces` | Cambia el estado del supervisor o su almacén local, **nunca teclea en la PTY**. |
| **REVOCACIÓN** | `revoke` (`DELETE /revoke`), `turn revoke`, `remote revoke` | Retira el acceso al instante. |
| **ESCRITURA CONSENTIDA** | Solo con `--pty`: turno delegado (`begira turn grant/effect/reconcile/return`) o tecleo humano en la terminal propia | Escribe en la PTY bajo revalidación (máx. 512 bytes por efecto); lo tecleado no se envía a los observadores. |

---

## 2. Vigilar un comando, espera y presión de proceso (sin PTY)

```bash
# Terminal 1 (propietario)
begira run --retain-secs 600 -- sh -c 'sleep 15; exit 0'

# Terminal 2 (observador, usando SOCK=... impreso por begira run)
begira status --socket "$SOCK"
begira process --socket "$SOCK"
begira pressure --socket "$SOCK"
begira wait --socket "$SOCK" --timeout-ms 20000
```

Qué aporta cada consulta:

- `status`: `{"state":"running"}` o `{"state":"finished","outcome":"success"|"exit_code"|"signal",...}`.
- `process`: identidad `(pid, tiempo de arranque, ámbito cgroup v2)`, veredicto (`alive`, `finished`, `replaced` si se reutilizó el PID, o `unknown`) y presión PSI (`cpu`/`memory`/`io`) **del grupo**, nunca atribuida en falso a la orden ni exponiendo `argv`/`environ` ajenos.
- `pressure`: resumen local de presión de la sesión (espera del origen, evaluación, herramientas y modelo separados; cola acotada y pérdidas declaradas).
- `wait`: bloquea hasta que el comando termine (o venza `--timeout-ms`).

---

## 3. Terminal interactiva observada (`--pty`), eventos y pantalla

```bash
# Terminal 1 (propietario)
begira run --pty --cols 100 --rows 30 \
  --end-pattern "DONE" \
  --silence-ms 5000 \
  -- bash
```

Desde la terminal 2 (observador):

```bash
begira screen --socket "$SOCK"                     # instantánea completa (gen, cursor, líneas)
begira screen --socket "$SOCK" --since "$GEN"      # solo filas modificadas desde GEN
begira events --socket "$SOCK" --since 0 --timeout-ms 30000
```

Si necesitas redimensionar la PTY desde el propietario:

```bash
begira resize --socket "$SOCK" --cols 120 --rows 40
```

Cómo interpretar la certeza de `events`:

| Origen | Certeza | `code` |
| --- | --- | --- |
| Marca OSC 133 `133;D;<code>` | `certain` | Código de la marca (o `null`) |
| `--end-pattern` | `indication` | `null` siempre |
| Silencio (`--silence-ms`, defecto 5000) | `indication` | `null` siempre |
| Retorno del prompt (`--prompt-pattern` o `133;A` sin `D`) | `indication` | `null` siempre |

Si la retención en memoria (1024 eventos) expulsa eventos antiguos anteriores a tu cursor, la respuesta lo declara con `truncated:true`.

---

## 4. Marcas «aquí me he perdido», evidencia y hallazgos locales

La ventana de evidencia conserva en memoria (nunca en disco) hasta 30 segundos de metadatos depurados de la sesión.

```bash
begira mark --socket "$SOCK"             # congela el instante actual y devuelve su id
begira evidence --socket "$SOCK"         # instancia, época, hechos retenidos y pérdidas
begira discard --socket "$SOCK" --id 1   # libera la copia de la marca 1
```

Para guardar un hallazgo duradero en disco (`--findings-dir` o `$XDG_DATA_HOME/begira/findings`):

```bash
# 1. Previsualiza (sin texto libre de pantalla) y copia la revisión efímera
begira finding --socket "$SOCK" preview --step locate-project --app-version 0.1.0

# 2. Guarda SOLO los fragmentos elegidos explícitamente usando esa revisión
begira finding --socket "$SOCK" save \
  --fragments criterio,hechos,hipotesis,reproduccion \
  --revision "$REV" \
  --step locate-project --app-version 0.1.0

# 3. Consulta, exporta o borra
begira finding --socket "$SOCK" list
begira finding --socket "$SOCK" show --id "$ID" --format md
begira finding --socket "$SOCK" show --id "$ID" --format procedencia
begira finding --socket "$SOCK" delete --id "$ID"
```

Si la sesión cambió desde la `preview`, `save` se rechaza con `409` (para no guardar algo distinto a lo revisado). El fragmento `pantalla` solo se incluye si lo pides de forma explícita.

Para preparar un borrador de propuesta al equipo sin red y entregarlo solo con permiso y digest explícito:

```bash
begira finding draft --id "$ID" --format md
begira finding deliver --id "$PROPUESTA" --destino backlog --permiso-explicito --digest "$DIGEST"
```

---

## 5. Guía de un paso cada vez y recorridos UAT

### Guía local (`locate-project`)

Requiere una sesión iniciada con `--pty`. La guía vive en el supervisor y **nunca teclea** en la terminal; avanza solo cuando acredita la condición observable en líneas completas de pantalla.

```bash
begira guide --socket "$SOCK" --start --expected-dir /ruta/al/proyecto
begira guide --socket "$SOCK"            # evalúa y avanza como máximo 1 paso si se acredita
begira guide --socket "$SOCK" --hint     # pista sin avanzar el paso
begira guide --socket "$SOCK" --pause    # congela la evaluación
begira guide --socket "$SOCK" --resume   # reanuda en el mismo paso
begira guide --socket "$SOCK" --abandon  # termina la guía
```

### Recorrido UAT silencioso y atribución por canal

```bash
begira uat --socket "$SOCK" --start --expected-dir /ruta/al/proyecto \
  --channel operator --evidence screen,notice --silent
begira uat --socket "$SOCK"                     # evalúa el paso actual
begira uat --socket "$SOCK" --help assisted     # solicita ayuda (en --silent no emite pistas)
begira uat --socket "$SOCK" --report            # informe por canal (éxito / fallo / falta de evidencia)
```

Para evaluar intentos repetidos por intención (sin puntuación de calidad inventada):

```bash
begira repetition evaluate < intentos.jsonl
```

---

## 6. Turno delegado de escritura consentida (`--pty`)

Cuando un operador decide ceder **un único turno revocable** de escritura sobre la terminal:

```bash
# 1. Conceder turno ligado a titular, acción y revisión vigente de pantalla (GEN)
begira turn --socket "$SOCK" grant --holder operator-helper --action check-dir --rev "$GEN" --ttl-ms 30000

# 2. Consultar estado sin exponer token ni contenido
begira turn --socket "$SOCK" status

# 3. Enviar efecto (queda 'uncertain' hasta reconciliar observando la pantalla)
begira turn --socket "$SOCK" effect \
  --token "$TOKEN" --generation "$TGEN" --destination "$DEST" \
  --action check-dir --rev "$GEN" --seq 1 --data $'ls\n'

# 4. Reconciliar tras observar la pantalla real
begira turn --socket "$SOCK" reconcile \
  --token "$TOKEN" --generation "$TGEN" --seq 1 --verdict applied

# 5. Devolver o revocar el turno
begira turn --socket "$SOCK" return --token "$TOKEN" --generation "$TGEN"
begira turn --socket "$SOCK" revoke --generation "$TGEN"
```

---

## 7. Navegador: pestaña elegida y catálogo WebMCP (solo lectura)

1. Empaqueta o carga `extension/` en modo desarrollador (`chrome://extensions`).
2. Registra el anfitrión Native Messaging (ver [installation.md](installation.md#registrar-el-anfitrión-native-messaging-sin-sudo)):
   ```bash
   begira setup --capability browser --extension-id <ID_DE_32_CHARS>
   ```
3. Abre una pestaña `http(s)` y pulsa el icono de Begira → **«Compartir esta pestaña»**.
4. Solo tras ese gesto explícito se observan **ruta, foco y control** del marco principal de ese origen y ese documento. Nunca se envían valores de formulario (`input`/`change`) ni cuerpos de red.
5. **WebMCP (si el navegador expone `document.modelContext`):** el panel y `status.webmcp` listan herramientas declarativas e imperativas con identidad, generación, formulario vinculado y efectos declarados (o desconocidos si no se afirman en positivo), **sin ejecutar ninguna herramienta**.
6. «Dejar de compartir», navegar a otro documento, cambiar de origen o cerrar la pestaña revocan el acceso al instante.

---

## 8. Compartir en solo lectura con otra máquina (`begira remote`)

Desactivado por defecto. Requiere una invitación explícita con caducidad (defecto 1 h):

```bash
# Propietario: crea invitación y la lista (nunca muestra el token en 'invites')
begira remote invite --socket "$SOCK" --recipient par-remoto --ttl-secs 3600
begira remote invites --socket "$SOCK"

# Opción recomendada (por SSH ya existente, sin abrir puerto nuevo):
# En el extremo remoto: begira remote relay --socket "$SOCK"
begira remote query --ssh usuario@host --remote-socket "$SOCK" \
  --recipient par-remoto --token "$TOKEN" --transport relayed \
  events --since 0

# Revocar al terminar
begira remote revoke --socket "$SOCK" --recipient par-remoto
```

El extremo remoto solo puede consultar `status`, `wait`, `events` o `process`; cualquier intento de escritura devuelve `read_only`.

---

## 9. Diagnóstico del entorno y configuración

```bash
begira capabilities --json
begira doctor --capability browser --json
begira config show --json
begira config path --all
```

Si algo falla, ve directamente a [troubleshooting.md](troubleshooting.md).
