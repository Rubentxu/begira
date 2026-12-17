# BEG-009 — Informe breve: inspección AX y teclado en perfil de QA

Superficie entregada (solo QA; la extensión de producción no cambia):

- `extension/ax-inspect.js` — inspección del control focalizado o
  indicado: rol (explícito o implícito), nombre calculado
  (aria-labelledby → aria-label → `<label>` → alt → contenido),
  estado (focused/disabled/checked/expanded/selected cuando aplica)
  y contexto mínimo (formulario y contenedor con leyenda/etiqueta).
  Sin nombre: `name:null` declarado. Nunca lee el `value` del
  control como nombre. Incluye orden de tabulación observable,
  veredicto puro de retorno de foco, detector de escape de
  tabulación y navegador de panel por teclado
  (`aria-activedescendant`, jamás `focus()` sobre las opciones).
- `extension/tests/pages/ax-dialog-ok.html` — modal con trampa que
  devuelve el foco al origen; incluye checkbox con etiqueta dentro
  de un formulario, botón deshabilitado y botón sin nombre.
- `extension/tests/pages/ax-dialog-roto.html` — modal cuyo cierre
  manda el foco a otro control (retorno roto deliberado).
- `extension/tests/pages/ax-dialog-sin-trampa.html` — diálogo sin
  trampa: Tab sale hacia el control de detrás.
- `extension/tests/pages/ax-panel.html` — panel de resultados
  operable con flechas/Home/End/Enter.
- `extension/tests/run-ax-chrome.mjs` — arnés CDP estilo BEG-010:
  perfil aislado en `/tmp`, puerto libre (9231 en la evidencia), CDP
  a nivel de página, Tab y flechas reales por
  `Input.dispatchKeyEvent`, contraste DOM ↔ árbol AX
  (`Accessibility.getFullAXTree`).
- `src/ax.rs` — espejo Rust (std) de los veredictos puros con tests.

## Qué se comprobó (Chrome 159.0.8154.107 headless, corrida real)

Salida completa guardada en `ax-evidencia.txt` (74 PASS, 0 FAIL,
`verdict=PASS` en los dos modos):

- AC1: rol, nombre calculado, estado y foco de botón, checkbox
  (antes/después del clic) y botón sin nombre, con contexto de
  formulario; contraste rol/nombre DOM↔AX en modo `con-ax`,
  incluido el nodo `dialog` y el `disabled` del árbol.
- AC2: modal correcto devuelve el foco al origen conservando el
  orden de tabulación observado y sin escapes durante 3 Tab.
  Modal roto: detectado `returnsFocus=false` con destino
  `btn-destino-roto` — se declara hallazgo, no éxito. Sin trampa:
  la salida del diálogo se detecta en la secuencia de Tab.
- AC3: el panel navega con flechas reales (teclas CDP) y activa con
  Enter sin mover el foco del panel ni el de la página observada
  (dos targets: el foco ajeno quedó en `abrir-ok`).
- Adverso sin AX: en modo `sin-ax` la corrida no consulta el árbol
  y lo declara («ausente-simulado») sin afirmar dato AX alguno.
  Advertencia empírica: Chrome 159 devuelve el árbol igualmente
  aunque no se habilite el dominio (ni tras `Accessibility.disable`,
  sondado); por eso la ausencia es simulación declarada, no un
  error del navegador fingido. Nota de contraste: `RootWebArea`
  lleva `focused=true` permanente; el control focalizado es el
  nodo `focused` no raíz.

## Qué NO se comprobó (declarado)

- Sin lector de pantalla real y sin locución: nunca se afirma qué
  anunciaría un lector. El contraste es teclado + árbol AX.
- Sin gesto real de la barra de producción (BEG-007 sigue pendiente
  de clic humano): no se usa ni se declara. `manifest.json` sigue
  sin `debugger` ni `host_permissions` (test Node lo guarda) y
  `content.js` no carga esta biblioteca.
- Solo Chrome headless (`--headless=new`) con perfil de QA en
  `/tmp/beg009-profile`; nada con el perfil del usuario. Ventana
  headed y eventos XTEST/ydotool no ejercitados (no alcanzan la UI
  en este entorno, según el supervisor).

## Reproducción

```bash
python3 -m http.server 18011 --bind 127.0.0.1 --directory extension &
setsid -f flatpak run com.google.Chrome \
  --headless=new --disable-gpu --no-sandbox \
  --remote-debugging-port=9231 --remote-debugging-address=127.0.0.1 \
  --user-data-dir=/tmp/beg009-profile about:blank
node extension/tests/run-ax-chrome.mjs http://127.0.0.1:18011 9231 con-ax
node extension/tests/run-ax-chrome.mjs http://127.0.0.1:18011 9231 sin-ax
CARGO_TARGET_DIR=$PWD/target cargo test
node --test "extension/tests/*.test.mjs"
```
