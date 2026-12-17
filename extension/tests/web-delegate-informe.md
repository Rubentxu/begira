# BEG-024 — Delegación web acotada: informe del arnés

Una acción web delegada y vuelta al navegador sin dejar
autorización persistente: la persona ve intención, origen y
efecto antes de conceder un turno para UNA herramienta y UN
documento concretos, y el efecto se verifica contra su condición
en la propia página. La UAT humana no queda aprobada ni tocada:
todo el contraste corre sobre copias de ensayo por CDP, jamás
sobre una sesión humana viva ni con el gesto de barra de BEG-007.

## Método

- Página de ensayo versionada `tests/pages/web-delegate.html`:
  la herramienta imperativa `exportar_png` (efectos declarados
  `consequential`) se registra como v1 y puede sustituirse por
  v2 con el mismo nombre —contadores separados por versión,
  `contador-v1`/`contador-v2` visibles—; una segunda herramienta,
  `anunciar`, no declara efecto alguno (`unknown`). Un modo
  incierto hace que el `execute` cuente el efecto y nunca
  responda.
- Arnés `tests/run-web-delegate-chrome.mjs` (Chrome 159 headless
  real por CDP, perfil de QA aislado en /tmp y puerto libre):
  por escenario abre la página, inyecta el observador verdadero
  (`extension/content.js`), alimenta el anfitrión real
  (`begira tab-host`) con la instantánea descubierta y recorre
  presentación → concesión → autorización → despacho por
  `document.modelContext.executeTool` (vía el ejecutor delegado
  inyectado, que revalida la identidad al despachar) →
  verificación contra el contador/estado de la página.
- Hecho contrastado en Chrome que motiva la doble revalidación:
  el objeto Tool anterior a una sustitución sigue ejecutando la
  implementación nueva; por eso el anfitrión autoriza contra
  identidad+generación vigentes y el ejecutor recalcula la
  identidad (espejo FNV-1a de Rust) en el instante del despacho.

## Reproducción

```
python3 -m http.server 18261 --bind 127.0.0.1 --directory extension/tests/pages &
setsid -f flatpak run --filesystem=$PWD:ro com.google.Chrome \
  --headless=new --disable-gpu --no-sandbox \
  --allow-file-access-from-files \
  --remote-debugging-port=9261 --remote-debugging-address=127.0.0.1 \
  --user-data-dir=/tmp/beg024-profile --enable-features=WebMCP \
  about:blank
node extension/tests/run-web-delegate-chrome.mjs \
  http://127.0.0.1:18261 9261 $PWD/target/debug/begira
```

## Resultado (corrida guardada en web-delegate-evidencia.txt)

Con WebMCP activo: 40 PASS, 0 FAIL, `verdict=PASS`. Líneas
decisivas de la corrida real:

```
PASS aprobación: persona ve intención/origen/efecto antes de conceder
PASS aprobación: sin sí explícito no hay concesión
PASS aprobación: efecto verificado contra la condición (v1==1, estado agente-v1)
PASS aprobación: segundo despacho rechazado (sin reenvío)
PASS aprobación: figura como delegado con efecto verificado
PASS revocación: cero ejecuciones reales
PASS revocación: executionsAuthorized==0
PASS navegación: outcome invalidated_navigation y 0 ejecuciones
PASS sustitución: autorización de v1 rechazada
PASS sustitución: el ejecutor tampoco despacha v2 con la identidad de v1
PASS sustitución: cero ejecuciones (v1==0 y v2==0)
PASS sustitución: v2 ejecuta solo tras nueva presentación y concesión
PASS incierto: contador no supera 1 (sin reenvío)
PASS incierto: reconcilia observando, jamás reejecutando
PASS silencio: cero escrituras autorizadas y sin registro
verdict=PASS
```

Es decir: con aprobación hay exactamente una ejecución real
(contador de la página en 1, estado `vía agente-v1`) registrada
como `delegated` con `effectVerified:true`; revocar, navegar o
sustituir tras el permiso dejan el contador a 0 y ninguna
autorización viva; la versión sustituida solo ejecuta tras nueva
presentación y concesión (generación 2, contador v2 en 1); el
resultado incierto se reconcilia observando la condición sin
superar nunca 1 ejecución; y en silencio la herramienta está
registrada y visible pero no hay presentación, concesión ni
escritura alguna.

## Límites declarados

- Sin gesto de barra de BEG-007 (pendiente de clic humano): el
  flujo persona→presentación→sí se ejerce por mensajes al
  anfitrión y CDP en copias de QA; el cableado de popup/
  background para una sesión viva queda fuera y no se afirma.
- Aceptar cualquier herramienta declarada de solo lectura sigue
  fuera de alcance: toda ejecución exige su presentación y su
  sí explícito, sean los efectos declarados o desconocidos.
- La verificación del efecto la hace el titular observando la
  página (contador/estado); la palabra de la herramienta no
  acredita nada. El registro es atributivo, no una certificación
  de un recorrido humano (BEG-008).
- Descubrir (BEG-010) permanece intacto: catalogar jamás
  ejecuta; el único despacho es el delegado aquí descrito.
