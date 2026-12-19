# Instalación, actualización y desinstalación

Begira se distribuye como un único binario Rust para Linux (`src/main.rs`) más una extensión opcional Chromium MV3 (`extension/`). **No requiere privilegios `root`/`sudo` ni Rust** para el usuario final cuando se instala desde un release precompilado.

> [!IMPORTANT]
> **Antes del primer release publicado:** el repositorio `https://github.com/Rubentxu/begira` aún no tiene binarios subidos en GitHub Releases (`v0.1.0`). La estrategia primaria (contrato aprobado en `decision-001`) define los artefactos y canales descritos abajo; hasta que se publique el primer tag de release, usa la sección [Compilar desde fuente](#compilar-desde-fuente-alternativa-temporal-hasta-el-primer-release).

## Plataforma objetivo y soporte por arquitectura

| Entorno | Arquitectura | Estado |
| --- | --- | --- |
| **Linux (Wayland + Chromium)** | `x86_64-unknown-linux-gnu` | Plataforma primaria validada (incluye Bazzite/OSTree, Fedora, Ubuntu/Debian y Linux genérico) |
| **Linux** | `aarch64-unknown-linux-gnu` (ARM64) | Portabilidad endurecida en `BEG-156` (`src/pty.rs`, `src/pressure.rs`); paridad ARM64 sujeta a smoke real en host ARM64 al publicar release |
| Windows / macOS / móvil | — | Destinos de diseño pendientes de validación, no promesas de paridad |

## Contrato de distribución primaria (`decision-001`)

Una vez publicado un release `v<VERSION>` mediante PipelineK local (sin GitHub Actions):

- Artefactos en `https://github.com/Rubentxu/begira/releases/download/v<VERSION>/`:
  - `begira-<VERSION>-x86_64-unknown-linux-gnu.tar.gz` (y `.tar.zst`)
  - `begira-<VERSION>-aarch64-unknown-linux-gnu.tar.gz` (y `.tar.zst`)
  - `SHA256SUMS`
  - SBOM CycloneDX
  - Firma/atestación `cosign`
- Instalador POSIX `install.sh` (con soporte `--offline` / `--from-bundle` para entornos aislados/air-gap).
- `Cargo.toml` ya declara los metadatos `[package.metadata.binstall]` con formato `tgz` para `cargo-binstall` apuntando a ese mismo tarball:
  ```toml
  [package.metadata.binstall]
  pkg-url = "{ repo }/releases/download/v{ version }/{ name }-{ version }-{ target }.tar.gz"
  bin-dir = "{ bin }{ binary-ext }"
  pkg-fmt = "tgz"
  ```
- Fórmula Homebrew para Linux (pensada para Bazzite/OSTree sin reinicio ni `rpm-ostree`).

> [!NOTE]
> `install.sh` y la fórmula Homebrew se generan/publican junto con el pipeline de release (`BEG-160`). No se afirma aquí que las descargas públicas estén activas antes de etiquetar la primera versión.

## Guía por distribución (una vez publicado el release)

### Bazzite / OSTree inmutable (sin reinicio)

En sistemas inmutables (Bazzite, Silverblue, Kinoite), evita instalar paquetes del sistema con `rpm-ostree` salvo que sea imprescindible. Prefiere espacio de usuario:

- **Opción A — Homebrew (recomendada en Bazzite):** una vez publicado el tap/fórmula,
  ```bash
  brew install begira
  ```
  El binario queda gestionado por Homebrew (`begira doctor` lo detecta como `install_source: "homebrew"` y sugiere `brew upgrade begira` / `brew uninstall begira`).
- **Opción B — Instalador POSIX en `~/.local/bin`:** instala sin root y sin reinicio (asegúrate de tener `$HOME/.local/bin` en tu `PATH`).

### Fedora

Usa el instalador POSIX en `~/.local/bin`, Homebrew para Linux o `cargo-binstall` si ya usas Cargo:

```bash
cargo binstall begira
```

### Ubuntu / Debian

Usa el instalador POSIX en `~/.local/bin`, Homebrew para Linux o `cargo-binstall`:

```bash
cargo binstall begira
```

Los paquetes `.deb`/`.rpm` derivados sin recompilar son opcionales/secundarios según `decision-001` y no sustituyen al binario portátil.

### Linux genérico (`x86_64` y `ARM64`)

1. Descarga el tarball correspondiente a tu arquitectura (`x86_64-unknown-linux-gnu` o `aarch64-unknown-linux-gnu`) y `SHA256SUMS` del release.
2. Verifica la suma SHA-256:
   ```bash
   sha256sum -c SHA256SUMS --ignore-missing
   ```
3. Extrae el binario `begira` en `~/.local/bin` (permiso `0755`) y asegúrate de que esté en `PATH`.
4. Ejecuta `begira version && begira doctor`.

## Compilar desde fuente (alternativa temporal hasta el primer release)

Toolchain fijado en [../rust-toolchain.toml](../rust-toolchain.toml): **Rust `1.99.0`**. Usa `--locked` para respetar `Cargo.lock`:

```bash
# Perfil por defecto (incluye wasm-analyzer con wasmtime/cranelift; SIN jev-real):
cargo build --locked --release

# Perfil ligero (cero dependencias externas; wasm-analyzer se degrada a engine_unavailable):
cargo build --locked --release --no-default-features

# Opt-in con transporte HTTP/TLS real hacia Jev (ureq + rustls):
cargo build --locked --release --features jev-real
```

El binario queda en `target/release/begira`. Puedes copiarlo a `~/.local/bin/begira` (`0755`) y comprobarlo con `begira version` y `begira doctor`.

| Feature | Por defecto | Efecto |
| --- | --- | --- |
| `wasm-analyzer` | **Activa** (`default`) | Habilita `begira wasm-rules` con `wasmtime`/`cranelift` |
| `jev-real` | **Desactivada** (opt-in) | Enlaza `ureq` + `rustls` para transporte HTTP/TLS real hacia Jev; sin ella, los builds por defecto no enlazan red/TLS |

## Extensión del navegador (MV3) y anfitrión Native Messaging

La extensión es opcional y sirve para compartir **únicamente la pestaña elegida** tras un gesto explícito.

### Empaquetar la extensión (ZIP reproducible)

```bash
extension/package-extension.sh [--out RUTA]
```

Incluye exclusivamente los ficheros de runtime ordenados (`background.js`, `content.js`, `manifest.json`, `popup.html`, `popup.js`) con timestamp fijo (`SOURCE_DATE_EPOCH`, defecto `1704067200`), y verifica que `manifest.json` no declare `debugger`, `host_permissions` ni `optional_host_permissions`. Por defecto genera `dist/begira-extension-<version>.zip` e imprime su SHA-256.

### Registrar el anfitrión Native Messaging (sin `sudo`)

```bash
# Opción 1: mediante begira setup (crea también directorios XDG y config.toml)
begira setup --capability core,browser --extension-id <ID_DE_32_CHARS>

# Opción 2: script directo (admite chrome | chromium | brave | edge | all)
extension/install-host.sh --bin "$(command -v begira)" --extension-id <ID_DE_32_CHARS>
extension/install-host.sh --browser chromium --dry-run
```

Rutas de manifiesto soportadas en Linux:

- Chrome: `~/.config/google-chrome/NativeMessagingHosts/com.begira.tab.json`
- Chromium: `~/.config/chromium/NativeMessagingHosts/com.begira.tab.json`
- Brave: `~/.config/BraveSoftware/Brave-Browser/NativeMessagingHosts/com.begira.tab.json`
- Edge: `~/.config/microsoft-edge/NativeMessagingHosts/com.begira.tab.json`

Sin `--extension-id` se escribe el marcador `REPLACE-WITH-EXTENSION-ID`, que el navegador rechazará hasta sustituirlo por el ID real mostrado en `chrome://extensions`. Detalle completo en [../extension/README.md](../extension/README.md).

## Entornos offline / air-gap

Para instalar o actualizar sin conexión a internet:

1. Lleva al equipo aislado el tarball (`begira-<VERSION>-<TARGET>.tar.gz`) y su digest SHA-256 (64 caracteres hexadecimales).
2. Verifica en seco sin reemplazar nada:
   ```bash
   begira update --from-archive /ruta/begira-0.1.0-x86_64-unknown-linux-gnu.tar.gz \
     --checksum <SHA256_DE_64_HEX> \
     --target-bin ~/.local/bin/begira \
     --dry-run --json
   ```
3. Aplica la actualización verificada:
   ```bash
   begira update --from-archive /ruta/begira-0.1.0-x86_64-unknown-linux-gnu.tar.gz \
     --checksum <SHA256_DE_64_HEX> \
     --target-bin ~/.local/bin/begira
   ```

## Actualización y rollback

```bash
begira update --check --json
```

La auto-actualización en línea **no** está habilitada (`status: "not_run"`): `begira update` exige `--from-archive <path> --checksum <sha256>` para actualizaciones verificadas offline.

Qué hace `begira update` internamente (fail-closed):

1. Copia el archivo a un directorio temporal privado (`$XDG_CACHE_HOME/begira/updates/stage-<ts>`, modo `0700`) y calcula el SHA-256 sobre la copia privada (evita TOCTOU).
2. Valida las entradas del tarball (rechaza rutas absolutas, `..`, symlinks, hardlinks y dispositivos) y extrae con `--no-same-owner --no-same-permissions`.
3. Comprueba que el binario extraído responde a `begira version`.
4. Guarda respaldo del binario previo en `$XDG_STATE_HOME/begira/update-backup/backup-<ts>/begira.bak` junto con `rollback.json`.
5. Reemplaza el binario mediante copia en el mismo directorio + `fsync` + `rename` atómico preservando sus permisos. Rechaza reemplazar un destino que sea symlink o fichero no regular.
6. Ejecuta un smoke post-reemplazo (`begira version`). Si el reemplazo o la verificación fallan, restaura automáticamente el respaldo.

Si el binario fue instalado por un gestor externo (p. ej. Homebrew o `/usr/bin`), `begira doctor` te indicará el comando de ese gestor (`brew upgrade begira`, etc.).

## Desinstalación (conservando datos por defecto)

```bash
begira uninstall --dry-run --json       # revisa exactamente qué se tocaría
begira uninstall                        # elimina manifiestos de navegador y binario de usuario
```

Comportamiento de seguridad verificado en `begira uninstall`:

- **Manifiestos de navegador** (`com.begira.tab.json` en Chrome/Chromium/Brave/Edge): se eliminan (también si son symlinks rotos). También puedes usar `extension/install-host.sh --uninstall`.
- **Binario**: se elimina solo si es de usuario (o si pasas `--target-bin <ruta>`). Si es `homebrew` o `system_managed`, se **niega** a borrarlo e indica el comando del gestor; si es un build `cargo_dev` (sin `--target-bin`), lo conserva.
- **`config_dir`** (`~/.config/begira`): **siempre se preserva**.
- **`cache_dir`** (`~/.cache/begira`): solo se borra con `--purge-cache` (rechaza symlinks).
- **`data_dir`** (`~/.local/share/begira`, donde viven tus `findings` y `models`): solo se borra con `--purge-data --yes` (sin `--yes` falla con código `2`).

## Directorios XDG y configuración

Begira respeta las variables `XDG_*` estándar (ignorando valores vacíos o relativos). Consulta las rutas con `begira config path --all` y gestiona claves con:

```bash
begira config init
begira config show --json
begira config get default_profile
begira config set telemetry.obi_service mi-servicio
```

Claves válidas (`schema_version = 1`): `schema_version`, `default_profile`, `findings_dir`, `models_dir`, `jev.endpoint`, `jev.api_key_ref`, `remote.token_ref`, `telemetry.obi_service`, `telemetry.obi_producer`.

**Frontera de credenciales:** los secretos en claro se rechazan al parsear y en `config set`. Las claves `*_ref` (`jev.api_key_ref`, `remote.token_ref`) solo aceptan referencias `env:<VAR>` o `asv://<ruta>` (Agent Secretless Vault).
