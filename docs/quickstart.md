# Inicio rápido (< 5 min)

Esta guía te lleva desde cero hasta tu primera sesión observada con Begira, sin necesidad de instalar Rust ni tocar el código de tu aplicación.

> [!NOTE]
> **Estado de publicación de binarios:** Begira `0.1.0` todavía no tiene binarios precompilados publicados en GitHub Releases (antes del primer tag de release). Cuando se publique el primer release, podrás instalarlo con `install.sh`, Homebrew o `cargo-binstall` según [installation.md](installation.md). Mientras tanto, usa un binario ya instalado en tu máquina o compílalo una sola vez como se indica en [installation.md](installation.md#compilar-desde-fuente-alternativa-temporal-hasta-el-primer-release).

## 1. Comprueba el binario y el entorno

Verifica la versión instalada y ejecuta el diagnóstico inicial de solo lectura:

```bash
begira version
begira doctor
```

Salida real observada para `begira version`:

```text
begira 0.1.0
```

`begira doctor` revisa sin modificar nada: identidad del binario, `config.toml`, directorios XDG, socket Unix, PTY (`/dev/ptmx`), manifiestos de navegador, arneses de agentes (`codex`, `claude`, `opencode`, `agy`) y sondas por capacidad. Devuelve código `0` si no hay errores (`error: 0`); las advertencias (`warn`) y comprobaciones no ejecutadas (`not_run`) son normales en una instalación recién hecha.

Si quieres ver en formato máquina qué perfiles están operativos en tu equipo:

```bash
begira capabilities --json
```

Detalle completo de los 8 perfiles en [capabilities.md](capabilities.md).

## 2. Inicializa la configuración XDG (opcional pero recomendado)

Para crear los directorios XDG (`0700` en `~/.config/begira`) y una plantilla `config.toml` (`0600`) sin instalar la extensión del navegador ni usar `sudo`:

```bash
begira setup --capability core --dry-run   # previsualiza sin tocar el disco
begira setup --capability core             # aplica la configuración inicial
```

Puedes comprobar las rutas efectivas en cualquier momento:

```bash
begira config path --all
```

En Linux estándar verás:

```text
config_dir=/home/<usuario>/.config/begira
config_file=/home/<usuario>/.config/begira/config.toml
data_dir=/home/<usuario>/.local/share/begira
findings_dir=/home/<usuario>/.local/share/begira/findings
models_dir=/home/<usuario>/.local/share/begira/models
extensions_dir=/home/<usuario>/.local/share/begira/extensions
state_dir=/home/<usuario>/.local/state/begira
cache_dir=/home/<usuario>/.cache/begira
runtime_dir=/run/user/<uid>
```

## 3. Primera sesión observada (sin PTY)

En la **terminal 1 (propietario)**, ejecuta cualquier comando largo envuelto por Begira:

```bash
begira run -- sh -c 'echo "compilando..."; sleep 30; echo "listo"'
```

Begira imprime una sola línea de descubrimiento con la ruta exacta del socket Unix (`0600`), etiquetando cada clase de operación (`consulta`, `revocación`, `control local`, `escritura consentida`). Ejemplo real observado:

```text
begira listo: vigila este comando sin depender de esta terminal — en otra terminal: SOCK=/run/user/1000/begira-<pid>-<ts>.sock · consulta (observador, solo lectura): estado: curl --unix-socket $SOCK http://localhost/status · espera: curl --unix-socket $SOCK http://localhost/wait · proceso y presión del grupo: curl --unix-socket $SOCK http://localhost/process · revocación (propietario): curl -X DELETE --unix-socket $SOCK http://localhost/revoke · control local del propietario: marcar «aquí me he perdido»: curl -X POST --unix-socket $SOCK http://localhost/mark · compartir en solo lectura con otra máquina (consulta remota, opcional, apagado por defecto): begira remote invite --socket $SOCK --recipient ID · escritura consentida: ninguna sin --pty (sin turno ni tecleo; /screen, /events y /turn* responden 409 pty_not_enabled)
```

En la **terminal 2 (observador)**, copia `SOCK=...` del anuncio y consulta la sesión sin interferir con el comando:

```bash
begira status --socket "$SOCK"     # {"state":"running"} o {"state":"finished",...}
begira process --socket "$SOCK"    # identidad del proceso hijo y presión PSI del grupo
begira wait --socket "$SOCK"       # bloquea hasta que el comando termine
```

También puedes usar `curl --unix-socket "$SOCK" http://localhost/status` o `/wait`. Cuando el comando termina, `wait` devuelve:

```json
{"state":"finished","outcome":"success","code":0}
```

(O `outcome:"exit_code"` con `code:N`, o `outcome:"signal"` con `signal:N`.)

## 4. Terminal interactiva observada (`--pty`)

Si quieres observar la pantalla visible y recibir avisos de fin de comando dentro de una shell o TUI interactiva, añade `--pty`:

```bash
begira run --pty -- sh -c 'echo "hola desde pty"; sleep 20'
```

Desde la otra terminal:

```bash
begira screen --socket "$SOCK"                       # instantánea de pantalla visible
begira events --socket "$SOCK" --since 0             # avisos de fin de comando (cursor)
begira mark --socket "$SOCK"                         # congela la ventana de evidencia (en memoria)
begira evidence --socket "$SOCK"                     # resume hechos retenidos y pérdidas
```

Recuerda: las consultas (`status`, `wait`, `screen`, `events`, `evidence`, `process`) **nunca escriben teclas** en la terminal.

## 5. Cerrar y revocar la sesión

Cuando termines, revoca el acceso al socket desde el propietario:

```bash
begira revoke --socket "$SOCK"
```

Respuesta esperada:

```json
{"state":"revoked"}
```

El socket se des-enlaza al instante: cualquier consulta nueva fallará al conectar. Sin `--pty`, el comando hijo sigue ejecutándose hasta terminar; con `--pty`, al cerrar el máster el hijo puede recibir `SIGHUP`.

## Siguientes pasos

- Conectar un agente (Codex, Claude Code, OpenCode) en solo lectura: [agents.md](agents.md)
- Casos de uso completos (guías paso a paso, UAT, hallazgos, navegador): [user-manual.md](user-manual.md)
- Entender qué perfiles son reales hoy y cuáles están en `experimental_partial` o `absent_not_run`: [capabilities.md](capabilities.md)
- Integrar NextDraw, PipelineK, IkasForge o tus propias aplicaciones: [integrations.md](integrations.md)
- Resolver problemas frecuentes: [troubleshooting.md](troubleshooting.md)
- Instalar la extensión MV3 para compartir una pestaña del navegador: [../extension/README.md](../extension/README.md)
