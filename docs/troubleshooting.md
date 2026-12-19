# Solución de problemas (`troubleshooting`)

## 1. Empieza siempre por `begira doctor`

```bash
begira doctor
begira doctor --json
begira doctor --capability browser --json
```

Salida:

- Código `0`: sin errores (`summary.error == 0`). Puede haber `warn` o `not_run` (normales si aún no instalaste la extensión o componentes opcionales).
- Código `1`: al menos un chequeo falló (`summary.error > 0`). Lee el campo `detail` y `remediation` de cada entrada con `"status": "error"`.

Chequeos que realiza `doctor`:

- `binary.identity` — versión, ruta, `install_source` (`homebrew`, `system_managed`, `cargo_dev`, `user`, `unknown`) y `host_contract_version`
- `config.file` — validez de `~/.config/begira/config.toml`
- `xdg.config_dir`, `xdg.data_dir`, `xdg.state_dir`, `xdg.cache_dir` — existencia y permisos
- `core.socket_dir`, `core.pty` — socket Unix escribible y apertura de `/dev/ptmx`
- `browser.manifest` — estado en Chrome, Chromium, Brave y Edge
- `agents.harnesses` — detección en `PATH` de `codex`, `claude`, `opencode`, `agy`
- `host.gpu`, `observability.obi`, `desktop.wayland_portal`, `perception.adapters`, `predictive.baseline`, `voice.engines`

---

## 2. Errores comunes del socket local HTTP

| HTTP / error | Causa | Cómo resolverlo |
| --- | --- | --- |
| `404 {"error":"not_found"}` | Ruta desconocida en el socket | Revisa la ruta en `begira help` o en [user-manual.md](user-manual.md) |
| `405 {"error":"method_not_allowed"}` | Método HTTP incorrecto (p. ej. `GET /revoke` en lugar de `DELETE /revoke`) | Usa el método indicado (`DELETE /revoke`, `POST /mark`, `GET /status`) |
| `400 {"error":"bad_request"}` | Parámetro inválido o fuera de rango (p. ej. `resize` fuera de `1..=1000`) | Corrige el parámetro |
| `409 {"error":"pty_not_enabled"}` | Se consultó `/screen`, `/events`, `/guide*`, `/uat*`, `/turn*` o `/resize` en una sesión sin `--pty` | Lanza la sesión con `begira run --pty -- <comando>` |
| `409 {"error":"cursor_ahead"}` | El cursor `since` pedido en `/events` está por delante de la cabeza actual | Usa `--since 0` o el `next_cursor` devuelto por la última lectura |
| `409 {"error":"guide_already_active"}` | Intentaste iniciar una guía cuando ya hay una guía viva | Evalúa o abandona la guía actual (`begira guide --socket "$SOCK" --abandon`) |
| `409 {"error":"guide_not_started"}` | Consultaste `/guide` sin haber llamado antes a `--start` | Inicia con `begira guide --socket "$SOCK" --start --expected-dir <DIR>` |
| `409 {"error":"turn_held"}` | Ya hay un turno delegado activo | Espera a que se devuelva o revócalo (`begira turn --socket "$SOCK" revoke --generation <G>`) |
| `409 {"error":"stale_revision"}` | La pantalla cambió desde el `rev` usado al conceder el turno | Relee `begira screen` y concede un turno con la nueva `gen` |
| `500 {"error":"foreground_unknown"}` | No se pudo confirmar el proceso en primer plano (falla cerrado sin enviar teclas) | Comprueba permisos sobre `/proc` y que la sesión siga viva |
| Error de conexión al socket | La sesión se revocó (`DELETE /revoke`), venció `--retain-secs` o se usó un `$SOCK` antiguo | Arranca una nueva sesión con `begira run` y actualiza `$SOCK` |

---

## 3. Longitud de ruta del socket Unix (`<= 100` bytes)

En Linux, `sun_path` tiene un límite estricto del kernel. Begira aplica la guarda `MAX_SOCKET_PATH_BYTES = 100` bytes en `src/config.rs`:

- Si `$XDG_RUNTIME_DIR` + el nombre del socket supera 100 bytes, Begira recurre automáticamente a `/tmp/<nombre>`.
- Si pasas manualmente `--socket /ruta/demasiado/larga/session.sock`, usa una ruta más corta (por ejemplo bajo `/run/user/$UID/` o `/tmp/`).

---

## 4. Navegador: desajuste de versión/contrato o anfitrión no reconocido

### `host-contract-mismatch` (bloqueo de datos)

La extensión MV3 comprueba `host_contract_version` en el handshake con `begira tab-host` antes de enviar eventos de la pestaña. Si el contrato no coincide (o falta), la extensión **bloquea el flujo de datos** (conservando la capacidad de revocar):

1. Comprueba `begira version` y `begira doctor --capability browser --json`.
2. Reinstala el binario o actualiza la extensión para que ambos compartan el mismo `host_contract_version` (`1` en `0.1.0`).
3. Re-registra el manifiesto si cambiaste la ruta del binario:
   ```bash
   extension/install-host.sh --bin "$(command -v begira)" --extension-id <ID>
   ```
4. Recarga la extensión en `chrome://extensions`.

### `host-version-mismatch` (advertencia)

Si `host_contract_version` coincide pero la versión semántica del binario y de la extensión difieren materialmente, el panel muestra un aviso sin ocultar el estado ni bloquear la sesión. Alinea binario y extensión si observas diferencias de comportamiento.

### El navegador no encuentra el anfitrión o lo rechaza

- **Causa habitual 1:** el manifiesto contiene el marcador `REPLACE-WITH-EXTENSION-ID` porque se ejecutó `install-host.sh` o `setup` sin `--extension-id`. Copia el ID de 32 caracteres desde `chrome://extensions` y re-ejecuta:
  ```bash
  begira setup --capability browser --extension-id <ID_DE_32_CHARS>
  ```
- **Causa habitual 2:** la ruta `path` del manifiesto no es absoluta o no tiene permiso de ejecución (`+x`). `begira doctor --capability browser` marca `host_executable: false` en ese caso.
- **Causa habitual 3:** usas Brave, Chromium o Edge y solo se registró Chrome. Pasa `--browser chromium|brave|edge|all` a `extension/install-host.sh`.
- **Causa habitual 4:** Chrome en Flatpak puede no compartir el mismo bus AT-SPI o rutas de perfil que Chrome nativo. Verifica qué directorio de perfil lee tu navegador antes de registrar el manifiesto.

---

## 5. Permisos, directorios XDG y configuración

- **Permisos de `config_dir` / `config.toml`:** Begira crea `~/.config/begira` con modo `0700` y `config.toml` con modo `0600`. Si otro usuario o un `umask` incorrecto los cambió, ajústalos:
  ```bash
  chmod 0700 ~/.config/begira
  chmod 0600 ~/.config/begira/config.toml
  ```
- **`begira config set` rechaza una clave secreta:** es deliberado. Claves como `api_key`, `token`, `secret`, `password`, `jev.api_key` o `remote.token` están prohibidas. Usa únicamente `jev.api_key_ref` o `remote.token_ref` con referencias `env:<VAR>` o `asv://<ruta>` (nunca el secreto en claro).
- **Variables `XDG_*` ignoradas:** la especificación XDG exige rutas absolutas y no vacías; un valor relativo o vacío se ignora y cae al defecto bajo `$HOME`.
- **No uses `sudo` para `begira run` ni `begira setup`:** Begira es de espacio de usuario; usar `sudo` cambia los dueños de sockets y directorios XDG.

---

## 6. Wayland portal y PipeWire (`desktop`)

- `begira capabilities` muestra `desktop: experimental_partial` aunque el portal exista: **portal presente no es captura**. Sin gesto humano en el diálogo de screencast no hay frames (`BEG-146`).
- **Aviso importante:** no lances llamadas manuales malformadas a `org.freedesktop.portal.ScreenCast.CreateSession` (p. ej. sin `session_handle_token`). Como se documentó en [../BEG-146-VERIFICACION.md](../BEG-146-VERIFICACION.md), eso puede abortar `xdg-desktop-portal` unos segundos. Usa siempre las sondas de solo lectura de Begira.

---

## 7. Recuperación y rollback de `begira update`

Si una actualización offline con `begira update --from-archive ... --checksum ...` falla:

- **`checksum_mismatch`:** el SHA-256 del tarball no coincide con `--checksum`. El binario actual **no** se ha tocado. Descarga/transfiere de nuevo el artefacto y verifica `SHA256SUMS`.
- **`extract_failed`:** el tarball contenía una ruta absoluta, `..`, symlink, hardlink o archivo especial. Se rechaza fail-closed sin extraer sobre el destino.
- **`invalid_target`:** el destino (`--target-bin`) es un symlink o archivo no regular. Pasa la ruta real del binario.
- **`replace_failed` o `post_verify_failed`:** `begira update` restaura automáticamente el binario previo desde el respaldo. Si necesitas recuperar manualmente:
  1. Inspecciona `$XDG_STATE_HOME/begira/update-backup/` (por defecto `~/.local/state/begira/update-backup/`).
  2. Cada subcarpeta `backup-<ts>/` contiene `begira.bak` y `rollback.json` (`target_bin`, `previous_version`, `archive_sha256`).
  3. Copia `begira.bak` de vuelta a la ruta `target_bin` con `install -m 0755 begira.bak <target_bin>` y verifica con `begira version`.

---

## 8. Desinstalación limpia sin perder datos

```bash
begira uninstall --dry-run --json     # comprueba antes de borrar nada
begira uninstall                      # quita manifiestos de navegador y binario de usuario; conserva config y datos
```

- Para borrar también la caché: añade `--purge-cache`.
- Para borrar definitivamente `findings` y `models`: añade `--purge-data --yes`.
- Si instalaste vía Homebrew o gestor del sistema, `begira uninstall` se negará a borrar el binario y te mostrará la orden exacta del gestor (`brew uninstall begira`, etc.).
