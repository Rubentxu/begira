# BEG-026 — Regresión aislada desde un hallazgo: informe de la corrida

Veredicto: **PASS**. Vía real: Playwright real (Python, sync API).

## Revisión y entorno

- Hallazgo: `beg026-sintetico-001` (esquema `begira.finding/1`, build `0.1.0`, canal `teclado`, fichero `hallazgo-ensayo.json`).
- Revisión git: `16b5fb59721ab012871ad14007b2c809ee39748d` (rama `feat/beg-026-regresion`).
- Navegador: Chromium 160.0.8195.19 (headless shell de Playwright); Playwright Python 1.66.0.
- PLAYWRIGHT_BROWSERS_PATH: `/tmp/beg026-pw-browsers` (descarga contenida fuera del perfil del usuario).
- Perfil: un browser.new_context() nuevo por corrida (vacío: sin cookies ni storage heredados).
- Canal: teclado real page.keyboard (Tab/Enter); click solo para el foco inicial en el campo y en el adverso de atajo, nunca sobre el control bajo regresión.

## El hallazgo se reproduce en contexto limpio

- Variante defectuosa (`formulario-bloqueo-v1`): **ROJO** — secuencia de Tab `limpiar,BODY,nombre,limpiar,BODY,nombre,limpiar,BODY`, contador de teclado en el DOM `0`. Aserto fallido: exportar-png inalcanzable por tabulación: la secuencia de Tab (limpiar,BODY,nombre,limpiar,BODY,nombre,limpiar,BODY) jamás enfocó el control; contador_teclado=0.
- Variante corregida (`formulario-corregido-v1`): **VERDE** — secuencia `exportar-png`, contador de teclado `1`, estado «Exportado PNG vía teclado (total=1)».
- Diferencia entre variantes: defectuosa: <button id="exportar-png" tabindex="-1"> (fuera de la tabulación); corregida: sin tabindex (en el orden natural tras Nombre) (21 líneas difieren).

## Adversos

- Atajo DOM (click programático sin teclado): INVÁLIDO como sustituto del teclado: exportó por atajo DOM sin Tab/Enter (contador_teclado==0). No cuenta como regresión.
- Cookie centinela `centinela_humana_beg026` y `localStorage` `centinela_ls_beg026`: presentes en el perfil humano de referencia, ausentes en ambos contextos aislados (cookies al inicio: `[]`).
- Pestaña humana intacta: True (instantánea antes/después idéntica: `{'url': 'http://127.0.0.1:39705/tests/pages/channel-form-corregido.html', 'nombre': 'persona-sintetica', 'contador_teclado': '0', 'estado': 'Sin exportar'}`).

## Atribución conservada

El intento humano original (atribución `persona`, resultado `fallo`) se conserva separado del intento automático; la atribución humana no se reescribe (`atribucion_humana_reescrita: false`). Este informe enlaza al hallazgo sin modificarlo.

## Límites

- Datos 100 % sintéticos de ensayo; sin credenciales, sin producción, sin gesto de barra (BEG-007).
- El click inicial sobre el campo Nombre es solo el paso de localización del foco; la acción bajo regresión (alcanzar y activar el control) es teclado real de principio a fin.
- La etiqueta de canal `teclado` se fija en la propia página de ensayo tras alcanzar el foco por Tab (mismo criterio que el arnés BEG-011); el contador lo pinta la página y se lee del DOM.

Resultado máquina en `resultado.json` (mismo directorio).
