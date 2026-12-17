# BEG-011 — Comparación de recorridos por canal: informe del arnés

La operación «Exportar PNG» se ejecuta por tres caminos
independientes sobre copias versionadas de un formulario y el
informe de `begira parity compare` (src/channel_compare.rs) debe
mostrar el resultado de cada canal sin que un éxito oculte otro
bloqueo: en la copia bloqueada el botón tiene `tabindex=-1`
(fuera del orden de tabulación), así que ratón y agente llegan
pero el teclado no; en la copia corregida la tabulación es sana
y el canal de teclado se verifica.

## Método

- Páginas de ensayo versionadas:
  `tests/pages/channel-form-bloqueado.html`
  (versión `formulario-bloqueo-v1`) y
  `tests/pages/channel-form-corregido.html`
  (versión `formulario-corregido-v1`). Cada una cuenta las
  exportaciones por canal y las ejecuciones de su herramienta
  WebMCP imperativa `exportar_png` en la propia página.
- Arnés `tests/run-channel-chrome.mjs` (Chrome 159 headless real
  por CDP, perfil de QA aislado en /tmp y puertos libres):
  ratón con `Input.dispatchMouseEvent` sobre el centro del
  botón, teclado con `Input.dispatchKeyEvent` (Tab desde el
  campo Nombre; activación Enter —o Espacio— solo cuando el
  botón tiene el foco), agente invocando el `execute` de la
  herramienta registrada en la página (registrarla muestra la
  anunciada con contador a 0; solo invocarla lo mueve).
- Cada escenario abre una página fresca por canal y alimenta
  los intentos observados a `begira parity compare`, cuyo
  informe se contrasta línea a línea.
- Modo silencioso: en una página nueva el arnés se abstiene de
  invocar la herramienta y comprueba que su contador sigue a 0;
  la comparación con `--silent` deja el canal agente en
  `pendiente_silencio`, nunca probado.

## Reproducción

```
python3 -m http.server 18021 --bind 127.0.0.1 --directory extension &
setsid -f flatpak run --filesystem=$PWD:ro com.google.Chrome \
  --headless=new --disable-gpu --no-sandbox \
  --allow-file-access-from-files \
  --remote-debugging-port=9241 --remote-debugging-address=127.0.0.1 \
  --user-data-dir=/tmp/beg011-profile --enable-features=WebMCP \
  about:blank
node extension/tests/run-channel-chrome.mjs \
  http://127.0.0.1:18021 9241 con-flag $PWD/target/debug/begira
# sin --enable-features=WebMCP, modo sin-flag: el agente se
# declara no disponible y ningún intento suyo se finge.
```

## Resultado (corrida guardada en channel-evidencia.txt)

Con WebMCP activo: 20 PASS, 0 FAIL, `verdict=PASS`. Líneas
decisivas de la corrida real:

```
PASS bloqueado teclado: Tab jamás enfoca exportar-png — nombre,limpiar,,nombre,limpiar,,nombre
PASS bloqueado agente: anunciada sin ejecutar (contador==0)
PASS bloqueado agente: execute exporta vía agente (ejecuciones==1)
PASS silencio: sin invocación (ejecuciones==0 y agente==0)
PASS corregido teclado: Tab enfoca exportar-png — nombre,exportar-png
PASS parity bloqueado: discrepancia específica de teclado — veredicto=discrepancia_teclado
PASS parity corregido: paridad_completa
PASS parity silencio: agente pendiente_silencio, no probado
PASS parity anunciado: anunciado_no_ejecutado no es éxito
verdict=PASS
```

Es decir: sobre la copia bloqueada, ratón y agente exportan y
el teclado no alcanza el botón nunca (secuencia de tabulación
sin `exportar-png` en 6 Tab); la comparación lo nombra
`teclado_inalcanzable` en vez de un fallo o un éxito global.
Sobre la copia corregida, Tab enfoca el botón, Enter exporta
vía teclado y los tres canales quedan `probado_ok`
(`paridad_completa`). Una herramienta solo anunciada
(ejecuciones=0) queda `anunciado_no_ejecutado`, y en silencio
el agente queda `pendiente_silencio` sin invocación alguna.
Sin `--enable-features=WebMCP` (modo sin-flag): 13 PASS,
`verdict=PASS`, con el agente declarado sin superficie.

## Límites declarados

- Sin lector de pantalla real: el canal `lector` solo existe en
  el vocabulario y sin intento queda `pendiente`; la locución
  no se afirma en ninguna comprobación.
- Sin gesto de barra de BEG-007: ratón y teclado son eventos
  CDP a nivel de página sobre copias de ensayo, nunca la
  sesión humana viva.
- La «exportación» del ensayo es la activación registrada en
  los contadores de la página (no se genera un PNG real ni una
  descarga): lo que se compara es el camino, no el fichero.
- El agente del arnés invoca el `execute` de la herramienta
  registrada en la página de ensayo en nombre del actor
  `agente-webmcp`; no hay otra UI de agente en headless, y el
  contador de ejecuciones es la evidencia de realización.
