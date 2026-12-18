# BEG-120 — Verificación: identidad unificada de la aplicación observada

Base `3c90ebb`, rama `fix/beg-120-identidad`, commit `c230477`.
Sin push y sin tocar `begira-home`.

Qué se construyó (`src/process.rs`, reutilizando las lecturas
procfs ya existentes —mismas raíces inyectables, sin segundo
escaneo—):

- La captura de la identidad del hijo consentido suma UID real
  (`/proc/<pid>/status`), `cwd` y `exe` (enlaces de
  `/proc/<pid>/`) a `(pid, arranque, ámbito)`. Se resuelven una
  sola vez, al lanzar, solo para el pid que esta sesión lanzó;
  `observe` jamás los relee, así un PID reutilizado nunca
  mezcla los atributos del ocupante nuevo. `cmdline`/`environ`
  siguen sin leerse nunca.
- **Generación** de la instancia = su arranque (`start_ticks`):
  un reinicio —mismo u otro PID— estrena generación; sin
  arranque capturado, la generación es desconocida (`None`).
- `ObservedIdentity` compone la ventana consentida (el sello
  exacto de `atspi` vía `from_seal`, o textos ya validados como
  el `documentId` de `tabhost` vía `new`) con la identidad de
  proceso. Su `relation` solo afirma «misma» con aplicación,
  ventana, PID y generación conocidos e iguales; la diferencia
  acreditada nombra el eje (`different_app`/`different_window`/
  `different_process`) y lo desconocido degrada a
  `Unverifiable(campo)`. UID/`cwd`/`exe` son atributos
  declarados, no ejes discriminantes (el `cwd` puede cambiar en
  una misma instancia).
- `GET /process` gana campos aditivos `generation`, `uid`,
  `cwd`, `exe` en el objeto `process` (`null` cuando el campo
  no pudo leerse). Documentadas en `serve.rs`, `protocol.rs`,
  la ayuda de `main.rs`, la nota de inventario de `ontology.rs`
  y la fila de `RETENCIONES.md`.
- `src/atspi.rs` y `src/tabhost.rs` quedan sin cambios de
  código: la ventana ya la resuelven el sello exacto y la
  concesión `(tabId, origin, documentId)`; BEG-120 los *compone*
  en un solo veredicto en vez de reinventar otra resolución.
  Por eso tampoco cambian las líneas citadas de
  `docs/contratos.md` (verificado abajo).

## Veredicto por criterio

| Criterio | Resultado | Evidencia |
|---|---|---|
| AC1 (cambio de PID o ventana no mezcla identidades) | Cumple | `dos_aplicaciones_y_reinicio_no_se_mezclan`: distinta aplicación → `DifferentApp`, otra ventana → `DifferentWindow`, mismo PID con otro arranque (reinicio) → `DifferentProcess`; `reemplazo_no_adopta_uid_cwd_exe_del_ocupante`: tras reutilizarse el PID, la identidad declarada sigue siendo la capturada (exe/app-a, uid 1000, generación 777) y el ocupante nuevo (`OCUPANTE-NUEVO`, uid 0) no aparece. Reutiliza los tests previos de `pid_reused` (BEG-028/052/099) sin duplicar |
| AC2 (campos inaccesibles quedan desconocidos) | Cumple | `campos_inaccesibles_quedan_desconocidos`: sin `status` ni enlaces, `uid`/`cwd`/`exe` son `None` → `null` en JSON, con arranque/generación y estado básico intactos; `parse_status_uid` degrada sin inventar ante ausencia o basura. `unknown_start_at_capture_degrades_instance_only` extendido: sin arranque, `generation:null` |
| AC3 (dos aplicaciones y proceso reiniciado) | Cumple | El test de AC1 ejerce dos aplicaciones a la vez y un proceso reiniciado (mismo PID/ventana, arranque nuevo = otra generación). Por el cable real: `dos_sesiones_aisladas_no_se_confunden` (dos `serve` con hijos distintos) y `proceso_vivo_identificado_sin_filtraciones` extendido (`generation == start_ticks`, `uid`/`cwd`/`exe` presentes del hijo propio, sin argv/entorno) |
| DoD1 (evidencia atribuida; NOT_RUN ≠ PASS) | Cumple en el presupuesto fijado | Comandos y recuentos abajo; entorno y perfil declarados. No corrido (declarado, no PASS): perfil completo con wasmtime y suite completa de integración |
| DoD2 (pruebas proporcionales y regresiones; coste y límites) | Cumple | 25/25 `process::` (21 previos + 4 nuevos) + 6/6 `atspi::` + 8/8 `garantias::` (batería BEG-119 intacta) + 11/11 `ontology::` (nota tocada) + 5/5 `process_observe` + puerta pura 53/53. Límites abajo |
| DoD3 (contrato público documentado; destino autorizado; sin push implícito) | Cumple | Contrato cambiado: campos aditivos en `GET /process` (doc de `process.rs`/`serve.rs`/`protocol.rs`, ayuda CLI, `ontology.rs`, `RETENCIONES.md`). `docs/contratos.md` no requiere regeneración: `--check` en verde sin tocar `tabhost.rs`. Destino: rama local `fix/beg-120-identidad`, sin push |

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm/b120tmp` (`/tmp` al 100%) y
`CARGO_TARGET_DIR=$PWD/target-b120` (directorio de compilación
retirado tras las corridas, sin tocar nada ajeno). Perfil
ligero `--no-default-features` en las corridas Rust.

```
cargo test --locked --no-default-features --bin begira -- process:: atspi:: garantias::  # 39 passed; 0 failed (25 process + 6 atspi + 8 garantias)
cargo test --locked --no-default-features --bin begira -- ontology::                      # 11 passed; 0 failed
cargo test --locked --no-default-features --test process_observe                          # 5 passed; 0 failed
node lab/042-puertas/generar-contratos.mjs --check                                        # contratos.md al día (sin regenerar)
node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro                          # puro: estado=ok 53/53, 0 fallidas, 0 bloqueadas
node lab/042-puertas/run-puertas.mjs --comprobar-unidades                                 # selección, evaluación y ejecución cuadran por separado
```

El filtro `process::` se verificó con target fresco propio
(`target-b120`): 25 tests ejecutados, ninguno en 0 por
artefacto viejo. `src/process.rs` queda limpio a rustfmt
(0 diffs acotados al fichero); el resto del repo acumula
716 diffs previos de `cargo fmt --check` en ficheros no
tocados, no introducidos aquí. Sin warnings nuevos en los
ficheros tocados (el único propio —`ObservedIdentity::new`
sin uso— quedó cubierto desde el test).

## Límites declarados

- La generación es el arranque en ticks dentro del mismo
  arranque del sistema: distingue incarnaciones mientras vive
  la observación en memoria; no es un identificador persistente
  entre reinicios del sistema ni entre procesos Begira.
- `exe` de un ejecutable borrado en ejecución se declara tal
  cual llega de procfs, con el sufijo ` (deleted)` del kernel.
  Una ruta no representable en UTF-8 se declara desconocida
  (`null`) en vez de transcribirse con pérdida.
- `ObservedIdentity` es superficie de módulo ejercitada por
  tests: `serve` aún no compone la ventana para el hijo PTY
  (no hay fuente de ventana en ese camino y no se inventa una);
  `GET /process` expone la parte de proceso, que es la que el
  cable real puede acreditar hoy. La composición con ventana
  queda lista para la capa de sentido que la consuma.
- La reutilización real de un PID no es determinista en
  integración (mismo criterio que BEG-028): se ejerce con
  árboles procfs falsos en unitarios; la integración cubre
  captura real, dos sesiones y CLI.
- Presupuesto acotado cumplido: binario ligero + módulo y
  garantías tocados + integración `process_observe` + puerta
  pura completa. No se corrió el perfil completo (wasmtime)
  ni la suite de integración completa; el cambio no toca esa
  superficie y la batería de garantías pasó en ligero.
