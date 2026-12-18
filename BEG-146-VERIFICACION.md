# BEG-146 — Verificación: borde PipeWire real hasta la puerta del gesto

Rama `feat/beg-146-pipewire` sobre `0b1ddc2`. Código: commit `3449b89`
(`src/wayland.rs`, `src/main.rs`). Sin dependencias nuevas:
`Cargo.toml`/`Cargo.lock` intactos, `--locked` verificado abajo.

**Veredicto por AC (honesto): AC1 = NOT_RUN, AC2 = verificado en el
borde/procesador, AC3 = verificado.** Ningún `NOT_RUN` de abajo es un
PASS: la captura real de frames no ocurrió en esta sesión porque el
consentimiento de screencast exige un gesto humano (elegir fuente en
el diálogo de KDE) que no existía. Detectar el portal jamás se
presenta como cobertura visual: lo dicen la sonda, el informe de
captura y cada prueba.

| AC | Veredicto | Evidencia atribuida |
|---|---|---|
| 1. Stream real del portal alimenta al procesador con el consentimiento vigente | **NOT_RUN** (`awaiting_human_gesture`) | El borde queda conectado hasta la puerta del gesto (`--capture` sale 1 con `human_gesture_required` en este entorno, salida real abajo) y el tramo concesión→procesador está probado con **dobles etiquetados**, no con frames reales. Sin gesto no hay stream: no se inventó ninguno. |
| 2. Revocar detiene la captura de forma demostrable; portal presente ≠ cobertura | **Verificado** (borde+motor; revocación iniciada por el portal, vía señal D-Bus: NOT_RUN) | `revocar_el_borde_detiene_la_captura_de_forma_demonstrable`: tras `revoke`, retención 2→0, `frames_accepted` congelado en 2, buffer posterior `Err(Closed)` contado. `respuesta_del_portal_solo_abre_con_concesion`: códigos 1/2 jamás abren. La sonda sigue diciendo «sin consentimiento del portal no hay frame». |
| 3. Sin portal / sin gesto / sin stream: `NOT_RUN` por vía y el resto funciona | **Verificado** | `puerta_captura_clasifica_cada_via_sin_conceder` (las tres vías puras), `informe_captura_declara_not_run_en_cada_via`, CLI real con salida 1 y JSON válido en este entorno, `begira version` OK, puertas puro 53/53 y el consumidor `seam_measure` en verde. |

## Sondeo del entorno (solo lectura, antes de implementar)

Este equipo (`bazzite-rubentxu`, Bazzite 45/Kinoite, KDE Plasma):

- Sesión Wayland activa: `loginctl` → `Type=wayland`, `Desktop=KDE`;
  `WAYLAND_DISPLAY=wayland-1`, `XDG_SESSION_TYPE=wayland`; compositor
  `kwin_wayland` en procesos.
- Portal presente: `xdg-desktop-portal.service`,
  `plasma-xdg-desktop-portal-kde.service` y
  `xdg-desktop-portal-gtk.service` en `running`;
  `gdbus … org.freedesktop.DBus.Peer.Ping` → `()` (exit 0);
  `ScreenCast.version` → `(<uint32 6>,)`;
  `AvailableSourceTypes = 7`, `AvailableCursorModes = 7`.
- PipeWire presente: `pipewire.service` y `wireplumber.service`
  `running`; socket `/run/user/1000/pipewire-0` presente;
  `pw-dump` responde (`PipeWire:Interface:Core`, versión 1.6.12).
- Herramientas: `gdbus`, `pw-cli`/`pw-dump`, `gst-launch-1.0` y
  `libpipewire-0.3` presentes. No se usó ninguna para fingir captura.

### Incidente del sondeo (decisivo para el diseño)

Una única llamada manual de sondeo `ScreenCast.CreateSession` con
`solo {'handle_token': …}` (sin `session_handle_token`) hizo **abortar
el frontend del portal**:

```
xdg-desktop-portal:ERROR:../src/xdp-session.c:296:xdp_session_initable_init:
assertion failed: (session->token != NULL)
```

El servicio quedó `failed (core-dump)` y se auto-reinició por
activación D-Bus al siguiente Ping (verificado: Ping y versión 6
responden tras el incidente). Consecuencias aplicadas, no repetidas:

1. El borde valida **ambos** tokens en local
   (`borde::build_create_session_call` devuelve `None` sin tocar el
   portal si alguno es inválido) — probado en
   `tokens_invalidos_nunca_llegan_al_portal`.
2. La apertura viva de sesión quedó fuera de esta sesión de
   verificación: su primera ejecución real (`--capture
   --abrir-sesion`) debe ser **atendida por la persona**, porque el
   fallo malformado tumba el portal de su escritorio unos segundos.
3. Ninguna prueba abre sesiones: solo la sonda de solo lectura de
   BEG-130 toca el portal real.

## Lo conectado de verdad (código `3449b89`)

- `wayland::probe_portal()` extendida: `pipewire_socket_present`
  (socket `pipewire-0` en `XDG_RUNTIME_DIR`), en el struct y en el
  JSON (campo aditivo; consumidores existentes intactos).
- `borde::capture_gate` (puro): `portal_absent:<motivo>` /
  `pipewire_absent` / `awaiting_human_gesture`, sin conceder nunca.
- `borde::build_create_session_call` + `valid_portal_token` (puros):
  argv de `CreateSession` con ambos tokens validados
  (`[A-Za-z0-9_]`, ≤64); token inválido ⇒ `None`, sin llamada.
- `borde::parse_object_path` / `parse_primary_node_id` /
  `grant_from_start_response` (puros): handle de sesión y nodo
  primario desde el texto-variant de `gdbus`; sello =
  sesión del portal + `node:<id>`, solo con nodo parseable.
- `borde::CaptureEdge`: `open` tras concesión,
  `push_buffer_rgba` (hashes por tile → `FrameSample` →
  `ingest_timed`, solo abierto), `on_start_response` (0 abre;
  1 = `user_cancelled`, 2 = `portal_session_ended`, otro =
  `portal_error:<n>`; denegar jamás abre) y `revoke` (cierra,
  borra baseline/aro en el motor, cuenta buffers rechazados).
- `borde::attempt_capture` + `CaptureReport`: informe `NOT_RUN` por
  vía; con `open_session` crea la sesión real solo tras la puerta
  y devuelve el handle (sin disparar el diálogo).
- CLI en `src/main.rs`: `begira wayland [--probe|--capture
  [--abrir-sesion]]`. `--probe` conserva semántica y salidas de
  BEG-130 (0 presente / 1 ausente); `--capture` sale 1 en todo
  `NOT_RUN` y 0 solo si la sesión se creó de verdad (el JSON sigue
  diciendo `verdict:"NOT_RUN"`, `frames_accepted:0`); argumento
  desconocido ⇒ uso, salida 2.
- Contrato público documentado en la cabecera de `src/wayland.rs`
  (vía real paso a paso, límites y bloqueos exactos).

## NOT_RUN declarado, con el bloqueo exacto

| Vía | Estado | Bloqueo |
|---|---|---|
| Diálogo `SelectSources`/`Start` con gesto humano | NOT_RUN | No había persona eligiendo fuente en la sesión de verificación; el gesto no se simula ni se declara obtenido. Siguiente acción: la persona ejecuta el borde en su sesión interactiva. |
| Apertura viva `CreateSession` | NOT_RUN en esta sesión | Tras abortar el portal una vez con token incompleto (arriba), no se repitió. ` --capture --abrir-sesion` existe y valida tokens, pero su primera ejecución real debe ser atendida. |
| Consumo del nodo PipeWire (`OpenPipeWireRemote`, stream `spa`/DMA-BUF) | NOT_RUN | Ese transporte no se ejecutó. La costura del procesador está probada con buffers **dobles sintéticos etiquetados**; ningún doble se presentó como captura. |
| Revocación iniciada por señal del portal en vivo | NOT_RUN | El mapeo puro código→revoke está probado; la señal real en vivo exige la sesión concedida anterior. |

Coste y límites de las pruebas: 8 pruebas nuevas, todas puras y
sin red/D-Bus mutante (los textos `gdbus` y buffers son fixtures
dobles declaradas). La suite `wayland::` completa tarda 0,05 s tras
compilar; la medición del motor de BEG-130 (120 frames sintéticos)
sigue imprimiendo su línea `BEG130-MEDICION` en `medicion_real_…`.
Límite del parseo: es del texto-variant de `gdbus` de este borde;
si el formato cambia devuelve `None` y no se concede nada.

## Comandos ejecutados (target fresco, retirado al terminar)

```sh
mkdir -p /dev/shm/beg146
TMPDIR=/dev/shm/beg146 CARGO_TARGET_DIR=$PWD/target-beg146 \
  cargo test --locked --no-default-features --bin begira -- wayland::
# → 20 passed; 0 failed (12 de BEG-130 + 8 nuevas de BEG-146); 0.05 s

TMPDIR=/dev/shm/beg146 CARGO_TARGET_DIR=$PWD/target-beg146 \
  cargo test --locked --no-default-features --bin begira -- \
  seam_measure::tests::captura_wayland_mide_reproduce_y_declara_pipewire_not_run
# → 1 passed (el consumidor sigue declarando su NOT_RUN de transporte)

node lab/042-puertas/run-puertas.mjs --nivel puro
# → estado ok, 53/53 aprobadas (suma_puro_ms=137.07; artefactos de
#   corrida revertidos, no forman parte del commit)
node lab/042-puertas/run-puertas.mjs --comprobar-unidades
# → «selección, evaluación y ejecución cuadran por separado», exit 0
```

Salida real del binario en este entorno (mismo target, sin publicar):

```
$ begira wayland
{"coverage":"present","absent_reason":null,"wayland_display":"wayland-1","session_type":"wayland","bus_socket_present":true,"portal_ping":true,"screencast_version":6,"pipewire_socket_present":true,"note":"portal presente no es captura: sin consentimiento del portal no hay frame"}
exit=0

$ begira wayland --capture
{"verdict":"NOT_RUN","capture_state":"awaiting_human_gesture","reason":"human_gesture_required","portal_coverage":"present","pipewire_socket_present":true,"session_handle":null,"node_id":null,"frames_accepted":0,"note":"captura real NOT_RUN: portal presente no es frame; sin gesto humano no hay stream"}
exit=1
```

Ambos JSON validados con `python3 -m json.tool`. `target-beg146/`
se retiró tras la verificación; `/dev/shm/beg146` quedó vacío.
