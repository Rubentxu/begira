# Begira

**Acompáñame mientras trabajo. Déjame intentarlo, ayúdame cuando lo necesite y descubre todo aquello que podríamos mejorar en la aplicación.**

Begira es un núcleo Rust para compartir sesiones de trabajo entre una persona y un agente: terminal guiada que sabe cuándo esperar a que termine una operación, observación de la pestaña elegida en el navegador, telemetría OTLP/OBI saneada y evaluación de experiencia de usuario, **sin contaminar el trabajo autónomo de quien está delante**.

## Empieza aquí

| Guía | Para qué sirve |
| --- | --- |
| [Inicio rápido](docs/quickstart.md) | Primera sesión observada en menos de 5 minutos (sin Rust) |
| [Instalación](docs/installation.md) | Bazzite/OSTree/Homebrew, Fedora, Ubuntu/Debian, Linux `x86_64`/ARM64, `cargo-binstall`, offline, actualización y desinstalación |
| [Capacidades](docs/capabilities.md) | Catálogo honesto de los 8 perfiles progresivos (`operational`, `needs_config`, `experimental_partial`, `absent_not_run`) |
| [Agentes (MCP/ACP)](docs/agents.md) | Configurar Codex, Claude Code, OpenCode y clientes compatibles en solo lectura + skill `begira` |
| [Manual de usuario](docs/user-manual.md) | Recetas de extremo a extremo: PTY, eventos, marcas, hallazgos, guía, UAT, turno delegado, navegador y remoto |
| [Integraciones](docs/integrations.md) | Recetas reales para **NextDraw**, **PipelineK**, **IkasForge** y aplicaciones propias (OTLP, OBI, WebMCP, MCP, WASM) |
| [Solución de problemas](docs/troubleshooting.md) | `begira doctor`, errores de socket, longitud `<= 100` bytes, desajuste navegador/anfitrión, permisos y rollback |

Referencias técnicas del repositorio:

- [docs/glosario.md](docs/glosario.md) — Niveles epistemológicos y vocabulario anclado a tipos reales
- [docs/contratos.md](docs/contratos.md) — Contratos anfitrión↔extensión, JSON wire y `wit/analyzer.wit` (generado y verificado)
- [extension/README.md](extension/README.md) — Extensión Chromium MV3 y pruebas de WebMCP/AX/AT-SPI

## La idea

Cuando trabajo en la terminal quiero ayuda para dar el siguiente paso. Cuando evalúo una aplicación necesito descubrir qué ocurre si nadie me ayuda. Begira preserva esa frontera:

- **Observa** — vigila una condición o una sesión UAT silenciosa sin condicionar a la persona.
- **Guíame** — explica un paso, espera su resultado observable y solo reacciona cuando se le pide ayuda.
- **Marca esto** — congela en memoria la ventana anterior de contexto autorizado, sin cambiar el foco.
- **Ayúdame ahora** — propone una sola acción verificable; puede rechazarse o cederse un turno temporal al agente, siempre reversible.

Los canales se comparan por separado: que una herramienta exista para el agente no prueba que una persona pueda completar el flujo con ratón, teclado o lector de pantalla. **Un doble, una sonda o un portal presente nunca cuentan como una capacidad real verificada.**

## Vistazo rápido

```bash
# Terminal 1 (propietario)
begira run -- sleep 30

# Terminal 2 (observador, usando SOCK=... impreso por begira run)
begira status --socket "$SOCK"     # {"state":"running"}
begira process --socket "$SOCK"    # identidad del hijo y presión PSI del grupo
begira wait --socket "$SOCK"       # espera hasta terminar (sin efectos sobre el hijo)

# Al terminar (propietario)
begira revoke --socket "$SOCK"     # {"state":"revoked"}
```

Diagnóstico y descubrimiento del entorno en cualquier momento:

```bash
begira version
begira capabilities --json
begira doctor --json
```

> [!NOTE]
> **Estado de releases (`0.1.0`):** antes del primer tag publicado en GitHub Releases no existen binarios precompilados descargables públicamente. Consulta [docs/installation.md](docs/installation.md) para el contrato de distribución primaria (`decision-001`) y las instrucciones de compilación fijada (`Rust 1.99.0`, `--locked`).

## Roles y fronteras de seguridad

| Clase | Alcance |
| --- | --- |
| **CONSULTA** | Observador: `status`, `wait`, `process`, `pressure`, `screen`, `events`, `evidence`, `marks`, `domain/operations`, `v1/obi/status`, `begira mcp` (10 herramientas `readOnlyHint: true`), `shoulder` y `remote query`. Nota: `GET /guide`, `/uat` y `/uat/report` evalúan y pueden avanzar su registro, nunca la PTY. |
| **CONTROL LOCAL** | Propietario: `mark`, `discard`, `resize`, `guide`, `uat`, `finding`, `pressure`, `domain/*`, `POST /v1/traces`. Cambia el supervisor, nunca teclea en la PTY. |
| **REVOCACIÓN** | Propietario: `revoke`, `turn revoke`, `remote revoke`. |
| **ESCRITURA CONSENTIDA** | Solo con `--pty`: tecleo humano local o turno delegado explícito y revocable (`begira turn`). |

En el socket local (`0600`), la separación es por rol e intención; la solo lectura **estructural** se garantiza en `begira mcp`, `begira remote query` y `begira shoulder`. Begira nunca instala sondas de kernel ni eleva privilegios: OBI/eBPF es únicamente consumo en solo lectura de un productor externo separado.

## Plataforma objetivo

- **Primaria:** Linux (`x86_64`), Wayland y Chromium.
- **ARM64 Linux (`aarch64-unknown-linux-gnu`):** portabilidad endurecida en `BEG-156`, pendiente de smoke real en host ARM64 al publicar release.
- **Otros SO (Windows, macOS, móvil):** destinos de diseño pendientes de validación, no promesas de paridad.

## Licencia

Distribuido bajo licencia [MIT](LICENSE).
