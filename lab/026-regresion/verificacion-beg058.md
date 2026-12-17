# BEG-058 — Verificación: reproducir un hallazgo exportado sin reescribir su JSON

Reproducible con `bash lab/026-regresion/verificar_beg058.sh` (produce el
hallazgo con la CLI, genera el escenario vinculado y ejecuta los casos).
Evidencia máquina del caso compatible en `resultado.json`; narrativa en
`informe.md`.

## Mecanismo de vinculación hallazgo↔escenario

- El ejecutor (`run_regression.py`, mecanismo BEG-026 reutilizado) consume
  `--hallazgo` (defecto: `hallazgo-exportado.json`) y `--escenario`
  (defecto: `escenario.json`) como ficheros separados: jamás escribe el
  escenario dentro del JSON del hallazgo ni reescribe el hallazgo.
- Vínculo por **identidad**: `escenario.vinculo.hallazgo_id`, si lo fija,
  debe coincidir con `hallazgo.id` de la exportación.
- Vínculo por **canal**: `escenario.vinculo.canal` fino (`teclado`) debe
  ser coherente con `hallazgo.channel` declarado según la regla del repo
  (`src/channel_compare.rs`: operator → ratón/teclado, agent → agente;
  la igualdad directa también vale). La exportación real post-BEG-053
  trae `begira_version` y `app_version` distinguidas; la revisión
  efímera de la preview no persiste en la exportación (diseño BEG-053),
  por lo que el vínculo usa la identidad del hallazgo guardado.
- La validación corre **antes** de importar Playwright, levantar el
  servidor local o abrir navegador: ausente/incompatible → `PENDIENTE`
  con `navegador_lanzado=false` y salida 2.

## Casos ejecutados

Hallazgo producido por la CLI (`serve --pty` + `uat/start` canal
operator + `finding preview/save/show`, fragmentos
hechos,hipotesis,reproduccion,marcas; app_version declarada
`ensayo-beg058-1.0`):

- Identidad: `finding-2632576-1797551696863196554-0`
  (begira_version `0.1.0`, revisión de preview `rev-cbd040ab31c88ad4`
  exigida al guardar).
- Huella sha256 del fichero exportado antes/después de las corridas:
  `d481367a3a73d47b3e2a41ddeb01b2f3a4944b9b956aef5de808ed1e07a620ed`
  (idéntica; el ejecutor no lo altera).

| Caso | Resultado |
|---|---|
| Compatible (hallazgo real + escenario vinculado, teclado) | PASS 11/11: defectuosa ROJO en dos perfiles limpios, corregida VERDE con el mismo Tab+Enter |
| Escenario ausente | PENDIENTE (`escenario: fichero_ausente`), salida 2, navegador_lanzado=false |
| Escenario incompatible (canal agente vs operator) | PENDIENTE (`canal_incompatible`), salida 2, sin navegador |
| Identidad no coincidente | PENDIENTE (`identidad_no_coincidente`), salida 2, sin navegador |
| Fixture heredado `hallazgo-ensayo.json` (bloque embebido BEG-026) | PENDIENTE por identidad frente al escenario actual; el ejecutor ya no lee su bloque `escenario_ensayo` embebido |

Huellas sha256 del documento inicial (al cargar, antes de toda acción):

- Defectuosa, perfil limpio 1:
  `cff2c044cc13a6808ef4a3ecaf4f9b8e804ba573d059dcb786d30e3a2e79f41c` (ROJO)
- Defectuosa, perfil limpio 2:
  `cff2c044cc13a6808ef4a3ecaf4f9b8e804ba573d059dcb786d30e3a2e79f41c` (ROJO, idéntica)
- Corregida:
  `cc3de01c154a72132e7b2cf01be7ca0772432332332290ccf11ff599505806e3b0a` (VERDE)

Sin sesiones humanas reutilizadas: cada corrida crea un
`browser.new_context()` nuevo y vacío (cookies `[]`, localStorage 0;
centinelas del perfil sintético de referencia ausentes); la pestaña de
referencia queda intacta. Variantes reutilizadas de BEG-026:
`extension/tests/pages/channel-form-bloqueado.html` (rota) y
`channel-form-corregido.html` (reparada).

## Límites declarados

- La igualdad de huellas se demuestra entre dos perfiles limpios de la
  **misma variante**; rota y reparada difieren por construcción.
- El hallazgo CLI de demostración nace de un caso UAT `locate-project`
  (paso confirm-folder, resultado `no_evidence` del instante): es un
  artefacto de laboratorio sintético, no un defecto de campo; lo que
  BEG-058 prueba es el consumo sin cambios de la exportación real.
- `hallazgo-ensayo.json` (BEG-026) se conserva como fixture heredado;
  su bloque `escenario_ensayo` embebido ya no es la vía de entrada.
- Sin red externa: socket unix local y servidor http efímero del
  propio laboratorio en 127.0.0.1.
