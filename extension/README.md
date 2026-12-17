# Begira · Compartir solo la pestaña elegida (BEG-007)

Extensión Manifest V3 + anfitrión Native Messaging en lectura
(`begira tab-host`). Tras un gesto explícito en el panel, el agente
recibe únicamente cambios de **ruta, foco y control** de **una**
pestaña, **un** origen y **un** documento. Nunca valores de
formulario, textos de controles ni cuerpos de red. Al navegar,
cerrar la pestaña o cambiar de origen, compartir se detiene.

Sin dependencias nuevas: JavaScript plano (sin build) y Rust con
solo `std`.

## Piezas

| Fichero | Rol |
| --- | --- |
| `manifest.json` | MV3: `activeTab`, `scripting`, `nativeMessaging`, `tabs`. Sin `host_permissions`: la inyección nace del gesto (`activeTab`). |
| `popup.html` / `popup.js` | Panel (AC#1): estado, origen, documento, capacidades observadas, cobertura, anfitrión; botones «Compartir esta pestaña» y «Dejar de compartir». |
| `background.js` | Service worker: dueño de la concesión `(tabId, origin, documentId)`, valida cada mensaje de contenido, invalida al navegar, reconecta el anfitrión y deja de compartir si no vuelve. |
| `content.js` | Observador inyectado solo en el marco principal tras el gesto: ruta (pathname + nombres de clave), foco de documento y foco de control (tag/role). No escucha `input`/`change`. |
| `install-host.sh` | Registra `com.begira.tab` en el perfil de usuario de Chrome/Chromium (Linux, sin sudo). |
| `native-host-manifest.json` | Plantilla de referencia del manifiesto del anfitrión. |
| `tests/*.test.mjs` | Arnés Node con `chrome.*` simulado contra el anfitrión real por stdio. |

## Instalación

```bash
cargo build --release
extension/install-host.sh            # escribe el manifiesto con marcador
# 1) chrome://extensions → «Modo de desarrollador» →
#    «Cargar extensión descomprimida» → esta carpeta extension/
# 2) copia el ID que muestra Chrome y registra el anfitrión con él:
extension/install-host.sh --extension-id <ID>
```

Chromium exige ruta absoluta del binario en el manifiesto; el
instalador la resuelve. Queda en
`~/.config/google-chrome/NativeMessagingHosts/com.begira.tab.json`
(y en el de Chromium si existe ese perfil).

## Uso

1. Abre una pestaña `http(s)` en tu perfil habitual.
2. Pulsa el icono de Begira → «Compartir esta pestaña» (gesto
   explícito; sin él no se inyecta nada ni se comparte nada).
3. El panel muestra origen, documento (ruta + documento corto),
   capacidades observadas (`ruta, foco, control`) y cobertura
   («solo marco principal; N subframe(s) no observados»).
4. «Dejar de compartir» revoca al instante (panel, observador y
   anfitrión). Navegar a otro documento, cambiar de origen o cerrar
   la pestaña también revoca sin pedir nada.

Los subframes nunca se observan: un mensaje con `frameId !== 0` se
descarta en la extensión y el anfitrión rechaza cualquier clave
fuera de la lista cerrada (`value`, `body`, `text`, `frameId`, …).

## Tests automatizados (ejecutados en esta entrega)

```bash
# Arnés JS contra el anfitrión real (frames LE+JSON por stdio).
# Con target-dir compartido entre worktrees, compila en el local:
CARGO_TARGET_DIR="$PWD/target" cargo build
node --test "extension/tests/*.test.mjs"        # 13/13

# Anfitrión Rust por stdio + suite completa del repo:
cargo test                                       # todo verde
```

Casos adversos cubiertos: segunda pestaña sin permiso, iframe no
autorizado, cambio de origen, navegación que invalida `documentId`
anteriores, reconexión del anfitrión (proceso nuevo + reenvío de la
concesión solo con el gesto vigente) y ausencia total de valores de
formulario/cuerpos en cualquier mensaje aceptado o en las respuestas.

## BEG-010 — Catálogo WebMCP por capacidades (sin ejecutar)

El observador descubre las capacidades WebMCP del documento
concedido y el anfitrión las cataloga con identidad y vigencia.
**Descubrir nunca ejecuta herramientas ni concede permisos**: el
código no contiene llamada alguna a `executeTool`,
`registerTool` ni `provideContext`; solo lee metadatos.

Superficie real comprobada empíricamente en Chrome 159
(Flatpak, CDP a nivel de página, contexto seguro `localhost`):

- Sin flags, `document.modelContext` y `navigator.modelContext`
  son `undefined` aunque la página declare `<form toolname=…>`:
  las anotaciones quedan inertes y Begira **no** las cataloga
  (no finge registros que el navegador no hizo).
- Con `--enable-features=WebMCP`, existe `document.modelContext`
  (ya no en `navigator`) con `getTools()`/`registerTool()`. Las
  herramientas declarativas (formulario con `toolname`,
  `tooldescription` y parámetros por campo) y las imperativas
  aparecen en `getTools()` con `name`, `description`,
  `inputSchema`, `annotations` y `origin`. Re-registrar el mismo
  nombre sin abortar antes falla (`Duplicate tool name`); retirar
  es abortar el `AbortSignal`. El dominio CDP `WebMCP` existe
  (`WebMCP.toolsAdded` con `backendNodeId`), pero sin métodos de
  listado: la enumeración fiable es `getTools()`.

Qué muestra el catálogo (panel y `status.webmcp` del anfitrión):
herramienta, origen, marco (`principal`: los subframes no se
observan), identidad (hash de la definición) y generación,
parámetros (solo nombres), efectos **declarados** solo si las
anotaciones afirman alguno en positivo (`readOnlyHint` → `read`,
etc.) y **desconocidos** en cualquier otro caso — jamás «seguro»
por defecto —, tipo `declarativa` (con el formulario vinculado:
`id`/`name`) o `imperativa`. Si el mismo nombre vuelve con otra
definición, la identidad anterior se invalida (`sustituida`); si
desaparece, queda retirada; al revocar o navegar, todo el
catálogo se invalida. Sin superficie, la instantánea dice
`supported:false` y la observación básica sigue intacta.

Límites declarados: solo marco principal; la clasificación
declarativa se afirma por coincidencia nombre ↔
`<form toolname>` en el mismo documento (una imperativa con el
mismo nombre que un formulario visible se etiquetaría
declarativa); sin `getTools()` la superficie consta pero las
herramientas no se enumeran (no se inventan); los efectos
declarados son lo que la página afirma, no una garantía.

Verificación ejecutada:

```bash
CARGO_TARGET_DIR="$PWD/target" cargo test              # verde
node --test "extension/tests/*.test.mjs"               # 24/24
# Chrome real por CDP (páginas de ensayo versionadas con
# contadores visibles; detalle en run-webmcp-chrome.mjs):
node extension/tests/run-webmcp-chrome.mjs http://127.0.0.1:18010 9225 con-flag    # PASS, ejecuciones==0
node extension/tests/run-webmcp-chrome.mjs http://127.0.0.1:18010 9225 sin-flag    # PASS, ejecuciones==0
```

## BEG-009 — Inspección AX y teclado en perfil de QA

Superficie solo de pruebas (no forma parte de la extensión en
producción: sin `debugger` ni `host_permissions` nuevos):
`ax-inspect.js` inspecciona el control seleccionado (rol, nombre
calculado o ausencia declarada, estado y contexto mínimo), emite
el veredicto de retorno de foco tras un diálogo conservando el
orden de tabulación observado y ofrece un panel por teclado
(`aria-activedescendant`) que no roba el foco. Páginas de ensayo
(modal correcto, modal roto, diálogo sin trampa y panel) y arnés
CDP en `tests/run-ax-chrome.mjs`, con contraste DOM↔árbol AX en
Chrome real headless y modo sin AX declarado. Detalle y límites
(sin lector real, sin locución) en `tests/ax-informe.md`; salida
PASS/FAIL guardada en `tests/ax-evidencia.txt`.

## BEG-014 — Adaptador AT-SPI acotado y guía por teclado (pasada humana pendiente)

Superficie solo de pruebas (la extensión en producción no cambia):
el lector `tests/atspi-adapter.py` lee el árbol AT-SPI real de la
sesión filtrado por sello exacto (aplicación + ventana), descarta
y cuenta lo de otras aplicaciones y declara la pérdida de
cobertura sin inventar datos; `atspi-guide.js` añade pausa (`p`)
y consulta (`?`) por teclado sin llamar nunca a `focus()` y sin
repetir anuncios idénticos consecutivos; las reglas puras viven
en `src/atspi.rs`. Corrida real contra una app GTK de ensayo y
procedimiento de la pasada humana con Orca (garantía pendiente,
nunca fingida) en `tests/atspi-informe.md` y
`tests/atspi-evidencia.txt`.

## Contraste en Chrome real — PENDIENTE de ejecutar con sesión gráfica

En esta entrega se intentó un smoke headless con el Flatpak
(`--headless=new --load-extension=extension --dump-dom`): Chrome
159 arrancó y volcó el DOM sin errores de la extensión (exit 0,
salvo un aviso de D-Bus del sandbox), pero `chrome://extensions`
volcado no permite confirmar la carga ni ejercitar el gesto del
panel o Native Messaging. Por tanto **no** se declara PASS en
navegador real. Pendiente exacto (en una sesión gráfica con
Chrome 159 Flatpak y el anfitrión registrado como arriba):

```bash
# 1) Dos orígenes locales para la prueba manual:
python3 -m http.server 8001 --directory extension/tests/fixtures-a &
python3 -m http.server 8002 --directory extension/tests/fixtures-b &
flatpak run com.google.Chrome
# 2) En chrome://extensions: cargar extension/ descomprimida.
# 3) Abrir http://127.0.0.1:8001/ → icono Begira → «Compartir esta
#    pestaña» → el panel muestra origen/documento/capacidades.
# 4) Navegar dentro del mismo origen (ruta/foco llegan), abrir una
#    segunda pestaña en 8002 (no hereda), volver y navegar a 8002
#    (revoca), y «Dejar de compartir» (revoca al instante).
#    Con el anfitrión caído (pkill -f 'begira tab-host') la
#    reconexión/revocación fail-closed debe verse en el panel.
```

Smoke headless orientativo (puede fallar sin D-Bus; no sustituye
al paso manual porque el gesto del panel no es automatizable así):

```bash
flatpak run com.google.Chrome --headless=new --disable-gpu \
  --user-data-dir=/tmp/begira-chrome-profile \
  --load-extension="$PWD/extension" about:blank
```
