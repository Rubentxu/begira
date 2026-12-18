# BEG-098 — Verificación: prerrequisitos, pruebas ligeras y distribución

«Evitar decenas de esperas cuando falta el entorno necesario para
las pruebas.» Seguimiento de BEG-068 (perfiles), BEG-065 (coste
PTY), BEG-031 y BEG-001. Base: `origin/main` 583cb41. Las cifras
son de este equipo (64 núcleos, `jobs=4` por configuración global
de Cargo) y se etiquetan como tal. Toolchain fijado: Rust 1.99.0
(`rust-toolchain.toml`), siempre con `--locked` sobre el
`Cargo.lock` versionado y `CARGO_TARGET_DIR=$PWD/target` en
solitario para lo afectado, salvo los destinos fríos declarados.

## Causa raíz (reproducida antes del arreglo)

Sin capacidad de entorno, cada prueba esperaba el plazo completo
por su cuenta y fallaba sin declarar la causa:

- Suite Rust con `TMPDIR` inexistente: los 8 tests de
  `tests/integration.rs` esperaron los 5 s de `wait_socket` cada
  uno (5,02 s en paralelo dentro del binario; con build, 12,15 s
  de reloj) y panicked solo con «socket no apareció»
  (`env TMPDIR=/nonexistent-beg098 CARGO_TARGET_DIR=$PWD/target
  cargo test --locked --no-default-features --test integration`).
  Repetido por los 29 binarios de integración y las unitarias con
  socket/PTY, son decenas de esperas antes de saber que el
  entorno —no el producto— es el problema.
- `lab/031-presion/comparativa.py --bin /bin/false --pares 2
  --calentamiento 1`: 10,07 s esperando un socket que nunca
  aparecería, y aun apareciendo, cada medición fallida habría
  esperado sus 5 s (220 esperas en la corrida por defecto).

## Mecanismo adoptado

- **Prevalidación única** (`lab/098-prevalidacion/prevalidar.py`,
  arnés mínimo declarado de este alcance; y la misma sonda en
  `comparativa.py`): una sola vez, antes de lanzar nada, se
  comprueba el socket temporal (asociar/escuchar/conectar en el
  directorio temporal más una escritura sonda de 8 MiB, que detecta
  un temporal sin capacidad), la PTY (`openpty`) y las dependencias
  (`/bin/sh` y el binario ejecutables; en el arnés además Rust
  fijado frente a `rust-toolchain.toml` y `Cargo.lock` presente).
  Lo que falta se informa `BLOQUEADO <capacidad>: <causa>`, la
  salida es 2 (bloqueado no es éxito) y las pruebas/rutas que no
  necesitan esa capacidad corren igualmente. `--simular-fallo
  socket,pty,dependencias` fuerza el bloqueo declarado para
  verificar el camino sin romper el entorno.
- **Separación por perfil** (`Cargo.toml`, comentario de perfiles):
  *distribución* (defecto, `wasm-analyzer` con wasmtime/cranelift)
  frente a *ligero* (`--no-default-features`, sin motor: el
  analizador degrada a `engine_unavailable` declarado). Las
  exclusivas de distribución se omiten expresamente en el ligero
  vía cfg; nunca pasan en silencio.
- **Coste PTY** (`comparativa.py`): la comparación principal
  observa ambas variantes en el mismo punto final —flujo de salida
  del hijo (maestro de la PTY en el control; stdout del supervisor
  en la acompañada)— con orden AB/BA también en el calentamiento.
  `GET /screen` pasa a ruta separada sobre la misma escritura: su
  latencia, su número de consultas y el coste por consulta (cada
  una cronometrada, con pausa declarada de 1 ms) se informan
  aparte y no entran en la comparación principal. Se presentan
  siempre, por ruta, muestras solicitadas/entregadas y fallos
  (también los del calentamiento, antes descartados en silencio).

## Inventario `--list` por perfil (con `Cargo.lock`)

Registrado con `prevalidar.py --inventario` (evidencia:
`lab/098-prevalidacion/inventario.json`); tiempos de listado en
caliente al final de la tabla de tiempos.

| Perfil | Total | Unitarias (`src/main.rs`) | Integración (`tests/`) |
|---|---|---|---|
| Distribución (defecto) | 681 | 486 | 195 (29 binarios) |
| Ligero (`--no-default-features`) | 663 | 468 | 195 (29 binarios) |

Conciliación exacta de la diferencia (681 − 663 = 18 netas):

- **Exclusivas de distribución (19)**: las 16 de motor en
  `wasmrules::tests::` (`valid_rule_returns_typed_findings_on_filtered_batch`,
  `incompatible_contract_rejected_without_delivering_batch`,
  `fuel_budget_covers_whole_cycle_not_each_phase`,
  `fuel_exhaustion_kills_looping_rule_and_host_continues`,
  `epoch_budget_covers_version_phase`,
  `epoch_timeout_kills_looping_rule_and_host_continues`,
  `memory_limit_kills_allocating_rule_and_host_continues`,
  `imports_are_denied_before_instantiation`,
  `oversized_response_is_rejected_by_size_limit`,
  `finding_code_outside_vocabulary_is_rejected`,
  `session_batches_never_mix_data`, `empty_batch_returns_no_findings`,
  `extra_export_outside_contract_is_rejected`,
  `legacy_route_runs_extra_export_but_still_checks_core_signatures`,
  `same_version_wrong_alloc_signature_is_rejected`,
  `same_version_wrong_analyze_signature_is_rejected`) y las 3 del
  oráculo `clipping_engine_check::`
  (`wasm_engine_matches_native_and_golden`,
  `false_correlation_never_merges_on_reused_wasm_instance`,
  `wasm_engine_declares_invalid_batches_like_native`).
  Todas bajo `#[cfg(feature = "wasm-analyzer")]` en
  `src/wasmrules.rs` o `cfg(all(test, feature = "wasm-analyzer"))`
  en `src/main.rs`: presentes y verdes en distribución, omitidas
  expresamente en el ligero.
- **Exclusiva del ligero (1)**: `wasmrules::tests::engine_unavailable_is_declared_without_feature`
  (`#[cfg(not(feature = "wasm-analyzer"))]`), que exige el error
  declarado al construir el anfitrión: la omisión queda expuesta,
  no en verde falsa.

Clasificación por entorno necesario sobre el inventario completo
(regla declarada en el arnés: marcas por fichero —PTY si el
fichero usa `--pty`/`Pty::spawn`/`pty_driver`/`openpty`; socket si
usa `UnixListener`/`UnixStream`/`test_socket` o un stub TCP local):
`requiere_pty=69`, `requiere_socket=135` (las 69 de PTY están
incluidas: todo `serve --pty` abre socket), `sin_entorno=546`.
135 + 546 = 681, conciliado. Con `--simular-fallo socket,pty` el
arnés lista bloqueadas=135 e independientes=546: cada una de las
135 queda informada sin esperar, y las 546 sin entorno siguen.

## Tiempos frío y caliente (este equipo)

Frío = `CARGO_TARGET_DIR` vacío recién creado en el disco del
worktree (el `/tmp` del anfitrión estaba al 100 %: 48 G ocupados
por destinos de otras tareas; un intento inicial en `/tmp` murió
con `No space left on device`, que es justo la ausencia que la
sonda de 8 MiB detecta ahora) y `RUSTC_WRAPPER=` vacío para no
enmascarar el frío con sccache. Caliente = mismo
`CARGO_TARGET_DIR=$PWD/target` ya templado.

| Medida | Ligero | Distribución |
|---|---|---|
| `--list` en frío (compila y lista) | 16,07 s | 70,71 s |
| `--list` en caliente | 0,16 s | 0,23 s |
| Ejecución en frío (compila y corre) | 69,31 s | 124,73 s |
| Ejecución en caliente (reloj, 663/681 passed) | 53,96 s | 53,68 s |
| Tamaño del destino frío tras el `--list` | 249 M | 1,2 G |

Comandos: `cargo test --locked [--no-default-features] -- --list`
y `cargo test --locked [--no-default-features]`, cronometrados
con `/usr/bin/time -f elapsed=%es`. Lectura: el ahorro del ligero
está en el frío (16,07 s frente a 70,71 s de `--list`; 69,31 s
frente a 124,73 s de ejecución completa) y en no arrastrar
wasmtime/cranelift en cada checkout; en caliente ambos perfiles
corren la suite en ~54 s porque el destino ya está templado.

## Ejecución con entorno disponible

`CARGO_TARGET_DIR=$PWD/target cargo test --locked` (y su gemelo
`--no-default-features`), con el Rust fijado 1.99.0:

- Ligero: 663 passed, 0 failed (468 unitarias + 195 integración).
- Distribución: 681 passed, 0 failed (486 + 195), salida 0.
- Sonda previa: `prevalidar.py` en verde (dependencias, PTY y
  socket temporal OK, salida 0).

## Ejecución con capacidad ausente (simulada y real)

- Simulación en el arnés: `prevalidar.py --simular-fallo socket,pty`
  informa ambas bloqueadas con causa en 0,11 s y sale 2; el
  subconjunto independiente sin entorno sigue verde a
  continuación (`cargo test --locked --no-default-features --bin
  begira clipping`: 6 passed).
- Simulación en la comparativa: `--simular-fallo socket` entrega
  el control (10/10 muestras, 0 fallos, p95 0,129 ms), declara la
  comparación `parcial_bloqueado` y sale 2 en 0,57 s;
  `--simular-fallo pty` sale 2 en 0,08 s sin muestras. Con el
  binario inexistente (`--bin /nonexistent/begira`, ausencia real)
  el bloqueo de dependencias se informa al instante (0,58 s,
  control entregado 2/2) en vez de los 10,07 s de espera de la
  reproducción.
- Conciliación de bloqueadas: con socket+PTY ausentes quedan
  bloqueadas exactamente las 135 clasificadas `requiere_socket`
  (incluidas las 69 `requiere_pty`), listadas por nombre en
  `inventario.json` (`simulacion.bloqueadas`); las 546 sin entorno
  no se saltan. Ninguna bloqueada se marca como éxito: todo camino
  bloqueado sale con código 2.

## Coste PTY con la metodología BEG-098

Corrida: `python3 lab/031-presion/comparativa.py --bin
$PWD/target/debug/begira --pares 100 --calentamiento 10 --out
lab/098-prevalidacion/comparativa-beg098.json` (1,27 s; la
comparativa BEG-065 original queda intacta como histórico).

| Ruta | Entregadas | Fallos | p95 | Δ frente a control |
|---|---|---|---|---|
| Control (maestro PTY) | 100/100 | 0 | 0,097 ms | — |
| Acompañada por flujo (mismo punto final) | 100/100 | 0 | 0,584 ms | +0,487 ms (+503,10 %) |
| Acompañada por pantalla (`GET /screen`) | 100/100 | 0 | 0,572 ms | +0,475 ms (+490,84 %) |

Coste de la consulta `/screen` aparte: n=100 consultas en la fase
medida (1,0 por medición), media 0,472 ms y p95 0,563 ms por
consulta. Fallos también en calentamiento: 0 en las tres rutas.
Fase medida: 0,056 s. Frente al histórico BEG-065
(`comparativa.json`: Δp95 +0,427 ms, +433,75 % por la única ruta
`/screen`), el orden no cambia; ahora la comparación principal es
flujo contra flujo y la pantalla se declara por separado.

Límites declarados de esta corrida: el p95 del control (~0,1 ms)
está en el suelo de resolución, así que el porcentaje relativo no
es concluyente en valor absoluto (el Δ absoluto, +0,487 ms, queda
muy por debajo del umbral de 150 ms y por encima del 5 % relativo:
ambos se informan tal cual salen); la ventana de medición es de
0,056 s, suficiente para latencias pero no para un %CPU estable
(el registrado, 107 % del supervisor, no se presenta como
evidencia de consumo); una sola corrida en este equipo y este
binario, como en BEG-065.

## Límites y notas de entorno de esta verificación

- El `/tmp` del anfitrión estaba saturado (48 G al 100 %) por
  destinos de otras tareas durante la verificación: la primera
  corrida ligera registró 30 fallos `ENOSPC` en unitarias que
  escriben en el temporal. Es la clase de ausencia que BEG-098
  convierte en bloqueo informado; las corridas verdes finales se
  hicieron con el temporal por defecto ya utilizable y la sonda
  de 8 MiB en verde. No se borró nada de `/tmp` ajeno.
- La longitud de la ruta del socket Unix (≤107 caracteres) y las
  80 columnas de la PTY de las pruebas de guía hacen que un
  `TMPDIR` dentro de este worktree (ruta larga) rompa pruebas
  concretas (`acp_client`, `guide_journey`) por causas ajenas al
  producto; por eso los destinos temporales de esta verificación
  quedaron fuera del worktree o con ruta corta, y así se declara
  en cada comando.
- Fuera de alcance (no se ha hecho): reducir el alcance de la
  validación previa a la entrega; tocar las esperas internas de
  los tests individuales (cada test conserva su plazo: lo que
  cambia es que la ausencia del entorno se detecta una vez antes
  y se informa con causa); infraestructura remota o CI.
