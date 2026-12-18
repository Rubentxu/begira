# BEG-130 — Verificación: observar escritorio Wayland de forma incremental

- **Fecha/entorno:** 2026-12-18T18:41+01:00, `bazzite-rubentxu` (Bazzite, KDE Wayland, `WAYLAND_DISPLAY=wayland-1`, `XDG_SESSION_TYPE=wayland`). Base `13f4e88`, rama `fix/beg-130-wayland`, worktree `.worktrees/beg-130`. Sin push.
- **Qué se construyó:** módulo nuevo `src/wayland.rs` (1115 líneas con tests) + subcomando `begira wayland` (sonda) en `src/main.rs` + entrada en `lab/042-puertas/mapa-impacto.json`. Sin dependencias nuevas (solo std + `gdbus` si está en PATH, con timeout duro). `docs/contratos.md` no cambia (`--check` en verde, sin regenerar).
- **Diseño:** consentimiento como puerta (sello sesión+ventana estilo BEG-120/AT-SPI); frames solo como hashes por tile (`FrameSample`, producidos por `tile_hashes_rgba` FNV-1a acotado); baseline de hashes (nunca píxeles, regla de metadatos de `screen.rs`/BEG-047); deltas coalescidos por regiones; aros acotados (64 deltas, 256 timestamps, 4096 tiles, 256 regiones con caja envolvente declarada); revocación/cambio de ventana borran baseline y aro (retención revocable BEG-123); latencia/FPS medibles (base BEG-125).

## Veredicto por AC

| AC | Veredicto | Evidencia |
|---|---|---|
| #1 Prueba real en Bazzite | **PARCIAL honesto** | Sonda real sobre el portal de esta máquina: `presence=present`, Ping D-Bus OK, `ScreenCast` versión **6** (salida abajo). La captura real de frames es **NOT_RUN**: exige el clic de consentimiento de la persona en el diálogo del compositor y el transporte PipeWire (`spa`), fuera de este módulo; no se presentó ningún doble como captura. |
| #2 Revocación y cambio de ventana | PASS (motor) | Tests `revocacion_borra_y_exige_grant_nuevo`, `cambio_de_ventana_sustituye_sin_heredar`, `otra_ventana_no_se_mezcla_con_la_baseline`: revocar/cambiar limpia baseline+aro (contado), el sello viejo no mezcla, el nuevo sin grant no entra, con grant el primer frame es baseline nueva. |
| #3 Comparación de copias, FPS y latencia | PASS con entrada declarada | Medición real del motor en este proceso: 120 frames 1920×1080 (510 tiles), 3 tiles cambiantes/frame → `bytes_full=8294400` vs `bytes_delta=49152` (copia completa evitada en los 119 frames no-baseline); latencia media ≈25,8 µs, máx ≈51,6 µs; FPS de ventana 60,00 desde timestamps del emisor (sintéticos a 60 Hz). La entrada es sintética declarada; la temporización es real. |
| #4 Sin portal, cobertura ausente | PASS | Sin bus/sesión: `{"coverage":"absent","absent_reason":"bus_socket_absent",...}` con salida 1; en el motor, sin grant todo frame se rechaza como `no_consent` y se cuenta. Nunca cobertura fingida. |

## Comandos y recuentos

- `TMPDIR=/dev/shm cargo test --locked wayland -- --nocapture` → **12/12** ok (incluye la medición impresa `BEG130-MEDICION frames=120 tiles=510 fps_ventana=60.00 latencia_media_ns=25805 latencia_max_ns=51637 total_ms=3.168 bytes_full=8294400 bytes_delta=49152` en la corrida registrada; varía por corrida).
- `TMPDIR=/dev/shm cargo test --locked` (log completo) → **832 passed, 0 failed, 32 suites**, exit 0. (Una corrida intermedia agregada reportó 1 fallo sin nombre capturado; la corrida completa con log quedó limpia: se declara como anomalía no reproducida.)
- `node lab/042-puertas/run-puertas.mjs --nivel puro` → **53/53** (`estado: ok`, 53 planificadas/ejecutadas/aprobadas, 0 fallidas) en 470 ms. Incluye el chequeo de `docs/contratos.md` regenerado.
- `node lab/042-puertas/run-puertas.mjs --comprobar-unidades` → selección/evaluación/ejecución cuadran por separado, exit 0.
- `node lab/042-puertas/generar-contratos.mjs --check` → `docs/contratos.md al día`, sin cambios que commitear.
- Sonda real: `begira wayland` →
  `{"coverage":"present","absent_reason":null,"wayland_display":"wayland-1","session_type":"wayland","bus_socket_present":true,"portal_ping":true,"screencast_version":6,"note":"portal presente no es captura: sin consentimiento del portal no hay frame"}`, exit 0.
- Sonda degradada (sin bus ni sesión Wayland): `{"coverage":"absent","absent_reason":"bus_socket_absent","wayland_display":null,"session_type":null,"bus_socket_present":false,"portal_ping":null,"screencast_version":null,...}`, exit 1.

## Definition of Done

- **DoD #1 (evidencia atribuida):** cada AC lleva arriba su comando, salida y entorno; `NOT_RUN` (captura real de frames) declarado como tal, nunca como PASS. AC #1 queda parcial por diseño honesto, no por omisión: el portal responde, pero consentir una captura es un gesto de la persona que no había en esta sesión.
- **DoD #2 (pruebas y regresiones):** 12 tests nuevos del módulo + suite completa 832/0 + puerta pura 53/53 + unidades. Coste: módulo de ~1115 líneas (productos+tests), sin tocar `screen.rs`/`atspi.rs` (la regla de metadatos de BEG-047 se respeta por construcción: solo hashes).
- **DoD #3 (contrato público):** superficie nueva = módulo `wayland` + subcomando `begira wayland` (sonda sin captura). `docs/contratos.md` no se altera (verificado con `--check`); `mapa-impacto.json` sí, con entrada `src/wayland.rs`. Sin push.

## Límites declarados

1. **Transporte PipeWire no implementado.** `FrameSample` es la costura: un consumidor real del stream `spa` (negociación de formato, DMA-BUF, diálogo de consentimiento del compositor) debe alimentarla. `tile_hashes_rgba` sí es la reducción real buffer→hashes, ejercitada con buffers sintéticos etiquetados como tales.
2. **Consentimiento interactivo NOT_RUN.** Esta sesión no tenía una persona pulsando el diálogo de KDE; por tanto no hay FPS/latencia de captura real, solo del motor de deltas. Portal presente ≠ frame capturado (lo dice la propia sonda).
3. **FPS** se deriva de marcas monotónicas del emisor dentro del aro acotado; no mide el compositor ni el stream.
4. La sonda usa `gdbus` si existe (timeout 3 s por llamada, mata al hijo si no sale); sin `gdbus` degrada a comprobar sesión+socket y declara `portal_unresponsive` si no puede confirmar.
