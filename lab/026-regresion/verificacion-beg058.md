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
- Vínculo por **actor/medio/gesto y paso** (BEG-088): la exportación
  lleva los tres ejes (`actor`/`medio`/`gesto` junto al `channel`
  histórico; en ficheros anteriores a BEG-088 se derivan de `channel`
  con la regla única de `src/uat.rs`); `escenario.vinculo` declara los
  suyos y el paso (`step_id`) y todos deben igualar a los observados
  —la terminal se conserva como medio, nunca como gesto—. Un gesto
  validado sin ejecutor en este laboratorio (hoy solo hay ejecutor de
  teclado) queda PENDIENTE (`sin_ejecutor_para_el_gesto`), nunca verde
  con otro gesto. La exportación real post-BEG-053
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
| Compatible (hallazgo real + escenario vinculado, operator/terminal/teclado, paso confirm-folder) | PASS: defectuosa ROJO en dos perfiles limpios, corregida VERDE con el mismo Tab+Enter; un código distinto del 0 detiene el ensayo |
| Escenario ausente | PENDIENTE (`escenario: fichero_ausente`), salida 2, navegador_lanzado=false |
| Escenario incompatible (actor/gesto agente vs operator/teclado) | PENDIENTE (`actor_no_coincidente`/`gesto_no_coincidente`), salida 2, sin navegador |
| Medio variado (web frente a terminal) | PENDIENTE (`medio_no_coincidente`), salida 2, sin navegador |
| Gesto variado (ratón frente a teclado) | PENDIENTE (`gesto_no_coincidente`), salida 2, sin navegador |
| Paso distinto | PENDIENTE (`paso_no_coincidente`), salida 2, sin navegador |
| Esquema del escenario distinto | PENDIENTE (`esquema_del_escenario_no_reconocido`), salida 2, sin navegador |
| Gesto agente válido sin ejecutor en el laboratorio | PENDIENTE (`sin_ejecutor_para_el_gesto:agente`), salida 2, sin navegador |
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
