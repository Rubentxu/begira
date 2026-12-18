# BEG-056 — Verificación en Chrome real (CDP 9224, sin relanzar el perfil)

El Chrome de prueba (perfil QA aislado con la extensión cargada y la
concesión de BEG-007/BEG-057 viva) respondió durante toda la sesión:
nunca se relanzó ni se recargó la extensión. Los arneses versionados
crearon targets propios contra ese CDP, como en su evidencia original.
Servidor estático propio en dos puertos (dos orígenes) sirviendo
`extension/` del worktree: 18056 y 18057.

## Comandos (desde la raíz del worktree)

    node extension/tests/run-ax-chrome.mjs http://127.0.0.1:18056 9224 con-ax   → 56 PASS, 0 FAIL, verdict=PASS
    node extension/tests/run-ax-chrome.mjs http://127.0.0.1:18056 9224 sin-ax   → 34 PASS, 0 FAIL, verdict=PASS
    node extension/tests/run-ax-chrome.mjs http://127.0.0.1:18057 9224 con-ax   → 56 PASS, 0 FAIL, verdict=PASS
    node extension/tests/run-style-chrome.mjs http://127.0.0.1:18056 9224       → 34 PASS, 0 FAIL, verdict=PASS
    node lab/042-puertas/run-puertas.mjs --nivel puro                            → 53/53 (incluye popup y ax-inspect puros)

## AC1 — Selección autorizada y origen visibles; la consulta respeta el foco

- Panel real (`ax-panel.html`, teclas CDP reales): la selección
  anunciada se mueve sin robar el foco de nadie:
  `panel={"state":{"index":1,...},"desc":"ax-row-1",...,"panelActiveAntes":"panel","panelActiveDespues":"panel","observadoAntes":"abrir-ok","observadoDespues":"abrir-ok"}` con
  `PASS AC3 panel: su propio foco no se mueve — panel→panel` y
  `PASS AC3 panel: foco de la página observada intacto — abrir-ok→abrir-ok`.
- Origen visible: el panel de producción (`popup.js:renderStateText`)
  pinta `Origen: <origen>` y está cubierto por el test puro
  «panel: muestra origen, documento, capacidades y cobertura» dentro
  del 53/53. La sonda `axpage.mjs` sobre el target real devolvió los
  controles del documento, p. ej.
  `AX_CONTROLES [{"role":"button","name":"Abrir diálogo correcto"},...]`.

## AC2 — Nombre DOM y nombre del árbol AX por separado (o su ausencia)

El arnés contrasta por separado el nombre calculado del DOM
(`inspectElement`: name/nameSource) y el del árbol AX de Chrome:

    PASS AC1 abrir-ok: nombre calculado — Abrir diálogo correcto
    PASS AC1 abrir-ok: nombre DOM=AX — dom="Abrir diálogo correcto" ax="Abrir diálogo correcto"
    PASS AC1 aceptar: nombre DOM=AX — dom="Acepto las condiciones" ax="Acepto las condiciones"
    insp-sin-nombre={"id":"sin-nombre",...,"name":null,"nameSource":"none",...}
    PASS AC1 sin-nombre: name=null declarado — {...}
    PASS AC1 sin-nombre: nombre DOM=AX — dom="" ax=""

Es decir: con nombre coinciden como fuentes separadas comparadas; sin
nombre, el DOM declara `null`/`none` y el árbol AX devuelve `""` —
ausencia declarada en ambos lados, jamás inventada. En modo `sin-ax`
la ausencia del árbol es simulada y declarada:
`PASS sin-ax: AX ausente (simulado) declarado sin datos fingidos — error=ausente-simulado: corrida sin consulta AX`.

## AC3 — Misma selección: geometría y explicación de estilo con referencia, sin ampliar el ámbito

`run-style-chrome.mjs` inspecciona un único elemento seleccionado
(`truncado-defecto`) y correlaciona sobre él geometría
(`rect`, escala, truncamiento 856>416), CSS calculado, fuente,
variante/componente/tema y la explicación de token con su referencia
(`data-token-reference="escala-tipografica/titulo=20px"`, regla
ganadora declarada). El zoom (DPR≈2) no convierte el truncamiento en
defecto de token. Sin ampliar el ámbito: la única captura es clip al
rect y, con campos excluidos en la región, se omite declarada:
`excluido-visual={"status":"omitted-excluded-fields",...}` con
`PASS AC3 excluido: ningún valor de campo filtrado`.

Defecto corregido en esta verificación (solo arnés, no biblioteca):
`run-style-chrome.mjs` exigía DPR exacto (`>=1`, `===2`) y Chrome
devuelve `0.9999999990686774` / `1.9999999981373549`; corregido a
tolerancia de 1e-6 y reejecutado en verde (34 PASS). La biblioteca
`style-inspect.js` ya reportaba el valor medido sin redondear.

## DoD — Modal correcto y defectuoso, teclado, dos orígenes, pérdida explícita

- Modal correcto: `verdict-ok={"originId":"abrir-ok","afterCloseId":"abrir-ok","returnsFocus":true,"tabOrderPreserved":true}`,
  Tab real no escapa del diálogo.
- Modal defectuoso: `verdict-roto={"originId":"abrir-roto","afterCloseId":"btn-destino-roto","returnsFocus":false,...}`
  con `PASS AC2 roto: hallazgo declarado sin enmascarar`.
- Teclado: Tab y flechas/Home/End/Enter reales por
  `Input.dispatchKeyEvent` en ambos arneses; el panel nunca llama a
  `focus()` (test puro y corrida real).
- Dos orígenes: corridas con-ax completas en 18056 y en 18057
  (56 PASS cada una).
- Pérdida explícita de cobertura: modo sin-ax declarado, visual
  omitida con campos excluidos, y el panel de producción declara
  «solo marco principal; N subframe(s) no observados» (test puro).

## Límites declarados

- Sin lector de pantalla real: nunca se afirma locución (`lector-real=ausente locucion=no-afirmada` en la salida).
- La sonda `/tmp/beg-chain/ax.mjs` no pudo correr: no había target
  `chrome://extensions` abierto (`Cannot read properties of undefined
  (reading 'webSocketDebuggerUrl')`). No se abrió esa UI para no
  perturbar el perfil; el target del service worker sí estaba presente.
- El popup de producción no se abrió como ventana: su render
  (origen/selección) está cubierto por el test puro del 53/53; la
  selección por teclado sí se ejercitó en Chrome real vía el panel QA.
- `/tmp` estaba lleno durante la sesión (100%): los servidores
  propios se lanzaron con log en disco; no se borró nada ajeno.
