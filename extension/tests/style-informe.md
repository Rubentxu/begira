# BEG-012 — Inspector de estilos: informe de verificación

Superficie: `extension/style-inspect.js` (biblioteca de QA, espejo de
`ax-inspect.js`; no entra en producción), página de ensayo
`extension/tests/pages/style-ensayo.html`, tests unitarios
`extension/tests/style-inspect.test.mjs` y arnés CDP
`extension/tests/run-style-chrome.mjs`.

## Qué se comprobó (Chrome 159.0.8154.107 real, perfil QA aislado, puerto 9232)

- AC1: inspección de `#truncado-defecto` correlaciona rect
  (418x25.6), escala DPR, truncamiento medido (scrollWidth 856 >
  clientWidth 416, eje horizontal, ellipsis), CSS calculado
  (BegiraEnsayo 13px/400, nowrap, hidden), fuente cargada
  (`document.fonts.check` true y cara `loaded`), variante
  `compacta`, componente `tarjeta-titulo`, tema claro con
  `--superficie` resuelta y reglas ganadoras vía CSSOM con
  procedencia (`#truncado-defecto` font-size 13px).
- AC1 dos temas: con clase `tema-oscuro`, tema oscuro y
  `--superficie` `#16181d` distinta de `#ffffff`, truncamiento
  intacto.
- AC1/DoD control negativo: `#control-negativo` sin truncamiento
  (scrollWidth = clientWidth).
- AC2 defecto afirmado: referencia aplicable en la página
  (`data-token-reference` + esperado 20px) con 13px real →
  `token-defect`, con la regla afectada adjunta.
- AC2 sin referencia: `#truncado-propuesta` truncado pero
  clasificado `design-proposal`, jamás error.
- Adverso zoom: viewport 800→1902 con DPR 2; el truncamiento
  desaparece por geometría y la propuesta no se convierte en
  defecto de token.
- AC3 región autorizada: captura CDP solo con clip al rect del
  elemento (418x25.6), sin página completa.
- AC3 campo excluido: `#truncado-excluido` con input con valor →
  «evidencia visual omitida: región con campos excluidos», resto
  íntegro y ningún valor filtrado en la salida.
- Unitarios Node 9/9; `cargo test` en verde (245 + suites).

## Qué no se comprobó / límites

- Sin enmascarado fiable: con campos excluidos la evidencia se
  omite siempre (no hay difuminado). No se afirma máscara alguna.
- La referencia de token debe declararla la página o el llamante
  (`data-token-reference` / opción explícita); el inspector no
  inventa escalas ni califica preferencias como errores.
- Fuente web remota no ensayada: la cara de ensayo carga por
  `local()` del sistema; `document.fonts` se reporta tal cual
  (check + caras coincidentes, `error` si la carga falla).
- Gesto real de selección de BEG-007 no usado: todo va por CDP de
  página en perfil QA; producción sigue sin permiso `debugger`.
- No se lee el árbol AX ni se afirma locución.

## Cómo repetir

    python3 -m http.server 18012 --bind 127.0.0.1 --directory extension &
    setsid -f flatpak run com.google.Chrome --headless=new \
      --disable-gpu --no-sandbox --remote-debugging-port=9232 \
      --remote-debugging-address=127.0.0.1 \
      --user-data-dir=/tmp/beg012-profile about:blank
    node extension/tests/run-style-chrome.mjs http://127.0.0.1:18012 9232
    node --test extension/tests/style-inspect.test.mjs
