# BEG-058 — Regresión desde la exportación real del hallazgo (mecanismo BEG-026): informe de la corrida

Veredicto: **PASS**. Vía real: Playwright real (Python, sync API).

## Vínculo hallazgo↔escenario (validado antes de abrir el navegador)

- El ejecutor consumió sin cambios la exportación real `hallazgo-exportado.json` (identidad `finding-2632576-1797551696863196554-0`) junto al escenario aprobado por separado `escenario.json`.
- Identidad fijada por el escenario: `finding-2632576-1797551696863196554-0`; canal fino del escenario: `teclado`, coherente con el canal declarado del hallazgo `operator` (regla operator→ratón/teclado, agent→agente).
- Huella sha256 del fichero del hallazgo antes/después de las corridas: `d481367a3a73d47b3e2a41ddeb01b2f3a4944b9b956aef5de808ed1e07a620ed` → `d481367a3a73d47b3e2a41ddeb01b2f3a4944b9b956aef5de808ed1e07a620ed` (sin cambios: True). El ejecutor nunca reescribe el JSON del hallazgo.
- Huella sha256 del documento inicial (al cargar, antes de toda acción): perfil limpio 1 `cff2c044cc13a6808ef4a3ecaf4f9b8e804ba573d059dcb786d30e3a2e79f41c`, perfil limpio 2 `cff2c044cc13a6808ef4a3ecaf4f9b8e804ba573d059dcb786d30e3a2e79f41c` (idénticas: True); corregida `cc3de01c154a72132e7b2cf01be7ca0772432332290ccf11ff599505806e3b0a`.
- Escenario ausente o incompatible → PENDIENTE declarado en la validación previa, con navegador_lanzado=false (salida 2; ver verificacion-beg058.md).

## Revisión y entorno

- Hallazgo: `finding-2632576-1797551696863196554-0` (esquema `begira.finding/1`, begira_version `0.1.0`, app_version `ensayo-beg058-1.0`, canal `operator`, caso `locate-project`, paso `confirm-folder`, fichero `hallazgo-exportado.json`). La revisión efímera de la preview (BEG-053) no persiste en la exportación, por diseño.
- Revisión git: `19a2a70846c426b2353159461a7ff882bc07662c` (rama `feat/beg-058-regresion`).
- Navegador: Chromium 160.0.8195.19 (headless shell de Playwright); Playwright Python 1.66.0.
- PLAYWRIGHT_BROWSERS_PATH: `/tmp/beg026-pw-browsers` (descarga contenida fuera del perfil del usuario).
- Perfil: un browser.new_context() nuevo por corrida (vacío: sin cookies ni storage heredados).
- Canal: teclado real page.keyboard (Tab/Enter); click solo para el foco inicial en el campo y en el adverso de atajo, nunca sobre el control bajo regresión.

## El hallazgo se reproduce en contexto limpio

- Variante defectuosa (`formulario-bloqueo-v1`): **ROJO** en dos perfiles limpios — secuencia de Tab `limpiar,BODY,nombre,limpiar,BODY,nombre,limpiar,BODY`, contador de teclado en el DOM `0` (perfil 2: **ROJO**). Aserto fallido: exportar-png inalcanzable por tabulación: la secuencia de Tab (limpiar,BODY,nombre,limpiar,BODY,nombre,limpiar,BODY) jamás enfocó el control; contador_teclado=0.
- Variante corregida (`formulario-corregido-v1`): **VERDE** — secuencia `exportar-png`, contador de teclado `1`, estado «Exportado PNG vía teclado (total=1)».
- Diferencia entre variantes: defectuosa: <button id="exportar-png" tabindex="-1"> (fuera de la tabulación); corregida: sin tabindex (en el orden natural tras Nombre) (21 líneas difieren).

## Adversos

- Atajo DOM (click programático sin teclado): INVÁLIDO como sustituto del teclado: exportó por atajo DOM sin Tab/Enter (contador_teclado==0). No cuenta como regresión.
- Cookie centinela `centinela_humana_beg026` y `localStorage` `centinela_ls_beg026`: presentes en el perfil humano de referencia, ausentes en ambos contextos aislados (cookies al inicio: `[]`).
- Pestaña humana intacta: True (instantánea antes/después idéntica: `{'url': 'http://127.0.0.1:38385/tests/pages/channel-form-corregido.html', 'nombre': 'persona-sintetica', 'contador_teclado': '0', 'estado': 'Sin exportar'}`).

## Atribución conservada

El intento humano original (atribución `None`, resultado `no_evidence`) se conserva separado del intento automático; la atribución humana no se reescribe (`atribucion_humana_reescrita: false`). Este informe enlaza al hallazgo sin modificarlo.

## Límites

- Datos 100 % sintéticos de ensayo; sin credenciales, sin producción, sin gesto de barra (BEG-007).
- El click inicial sobre el campo Nombre es solo el paso de localización del foco; la acción bajo regresión (alcanzar y activar el control) es teclado real de principio a fin.
- La etiqueta de canal `teclado` se fija en la propia página de ensayo tras alcanzar el foco por Tab (mismo criterio que el arnés BEG-011); el contador lo pinta la página y se lee del DOM.

Resultado máquina en `resultado.json` (mismo directorio).
