# BEG-126 — Verificación: Reflex DSL determinista

Base `17b45ed`, rama `fix/beg-126-reflex`, commits `c6e50b2`
(código) y `23dd8ff` (retenciones y mapa) sobre esa base; este
documento va en el commit siguiente. Sin push y sin tocar
`begira-home`.

Qué se construyó (`src/reflex.rs`, módulo nuevo sobre
`ontology.rs` y `situation.rs` —sin tocar
`wasmrules.rs`, que es otro mecanismo WIT—):

- **AST tipado sin comandos**: cuerpos `ExpectAbsent`,
  `AfterWithin` y `CountWithin`; patrones por `kind` con
  filtros `Eq/Ne/Gt/Lt/Ge/Le/Contains` sobre `Value::{Str,Int,
  Bool}`; correlación por `SubjectKey` de BEG-121 más campos
  declarados (`correlate_by`, campo ausente = no casa, nunca
  relleno). Ningún cuerpo ejecuta nada: solo detecta y emite.
- **Tres reglas útiles** (`builtin_rules`): espera —
  `operation.started` sin `operation.completed` en 2 s
  (`reflex.operation_timeout`, el ejemplo del paquete);
  error oculto — `operation.error` con `surfaced=false`
  seguido de `operation.completed` con `outcome="ok"`
  correlacionado en 5 s (`reflex.hidden_error`); repetición
  — 3 `operation.failed` correlacionados en 60 s
  (`reflex.repeated_failure`).
- **Salida deducida**: `Candidate` con nivel `deduced` y
  `BasisRef::Rule(<id de la regla>)` registrada en
  `BASIS_REGISTRY` (tres filas `reflex.*` nuevas); valida en
  la frontera de ontology (`Classified::deduced`) y se lee
  siempre `deduced`. Nunca hecho verificado ni permiso: el
  candidato no lleva campo de autorización.
- **Ausencia con cobertura**: `ExpectAbsent` solo emite si la
  fuente del disparador sigue `feeding` al vencer (declarada
  con `declare_source`/`report_source_present|missing`, o
  sincronizada desde un snapshot de situación con
  `sync_coverage`); sin cobertura se cuenta
  `expired_without_coverage` y no hay candidato.
- **Límites obligatorios**: `validate_rules` rechaza
  `sin_ventana`/`sin_cooldown`/`sin_cota_pendientes` (los
  tres `Option` a propósito), fuera de rango, umbral <2,
  `base_no_registrada`, `regla_duplicada` y
  `tipo_filtro_incompatible` (ordenar bool, contener int).
  Ningún `Engine` se construye sobre reglas inválidas.
- **Incremental e indexado**: índice `kind → (regla, rol)`;
  un evento solo se evalúa contra sus reglas indexadas.
  Reloj monotónico inyectable (`ManualClock`/`Clock`,
  `advance_to`/`advance_to_clock`); retroceso y `seq`
  repetido por fuente rechazados contados. Ventanas
  acotadas por regla y totales `MAX_*` con descartes
  contados; cooldown por (regla, correlación) que suprime
  consumiendo el estado (sin ráfaga al vencer).
- **Replay (dependencia BEG-114)**: `replay()` pliega un
  `ReplayStep` grabado por el mismo `Engine::on_event`/
  `advance_to` de producción —no hay segunda evaluación—.
  Registrado en `src/main.rs`, fila `reflex` en
  `ADAPTER_INVENTORY` (43 módulos, `absent_declared`
  justificado), fila en `RETENCIONES.md` y entrada
  `src/reflex.rs` en `lab/042-puertas/mapa-impacto.json`.

## Veredicto por criterio

| Criterio | Resultado | Evidencia |
|---|---|---|
| AC1 (tres reglas detectan espera, error oculto y repetición) | Cumple | `espera_emite_candidato_deducido_al_vencer` (sin completar a los 2 s emite; evidencia = seq del `started`); `cumplido_en_ventana_o_en_deadline_no_emite` (a tiempo y en el deadline exacto, frontera inclusiva declarada); `error_oculto_solo_si_no_surgido_y_cierre_ok` (las tres variantes); `repeticion_emite_al_umbral_dentro_de_ventana` (3 en ventana sí, espaciadas no); `correlacion_no_mezcla_operaciones` |
| AC2 (replay usa lógica de producción) | Cumple | `replay_usa_la_misma_evaluacion_de_produccion`: `replay()` == directo (mismos candidatos y contadores) y mutar la ventana de 2 s a 1 s cambia el replay (vacío → 1 candidato), sin veredicto guardado. Además `verificar_beg105.sh` sigue PASS intacto (abajo) |
| AC3 (errores de tipos y reglas sin límites rechazados) | Cumple | `validacion_rechaza_sin_limites_y_tipos`: `sin_ventana`, `sin_cooldown`, `sin_cota_pendientes`, `ventana_fuera_de_rango`, `base_no_registrada`, `regla_duplicada`, `umbral_invalido`, `tipo_filtro_incompatible` ×2 y `Engine::new` rechazando; `sin_cobertura_al_expirar_no_emite` y `cobertura_sincronizada_desde_situacion` para la ausencia |
| DoD1 (evidencia atribuida a revisión y entorno; NOT_RUN ≠ PASS) | Cumple en el presupuesto fijado | Comandos y recuentos abajo, sobre `23dd8ff`. No corrido (declarado, no PASS): perfil completo con wasmtime, suite de integración completa y `extension/` |
| DoD2 (pruebas proporcionales y regresiones; coste y límites) | Cumple | 13/13 `reflex::` nuevos + 11/11 `ontology::` (registro e inventario tocados) + 7/7 `situation::` + vecinos 30 `correlation::`, 8 `garantias::`, 11 `findings::`, 8 `health::`, 6 `capsule::` (94 en la corrida conjunta) + puerta pura 53/53 + `--comprobar-unidades` + `--check` de contratos + `verificar_beg105.sh` en verde. Límites abajo |
| DoD3 (contrato público documentado; destino autorizado; sin push implícito) | Cumple | Contrato en la cabecera de `reflex.rs`, registro e inventario en `ontology.rs`, `RETENCIONES.md` y mapa de impacto. `docs/contratos.md` no requiere regeneración: `--check` en verde sin tocar `tabhost.rs`/`jsonwire.rs`/`wit/`. Destino: rama local `fix/beg-126-reflex`, sin push |

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm` y
`CARGO_TARGET_DIR=$PWD/target-beg126` (target fresco propio,
retirado antes del commit; con él, ningún filtro dio 0 tests).
Perfil ligero `--no-default-features` en las corridas Rust.

```
cargo test --locked --no-default-features --bin begira -- reflex:: ontology:: situation::   # 31 passed; 0 failed
cargo test --locked --no-default-features --bin begira -- reflex:: ontology:: situation:: correlation:: garantias:: findings:: health:: capsule::   # 94 passed; 0 failed (corrida conjunta)
node lab/042-puertas/generar-contratos.mjs --check                      # contratos.md al día (sin regenerar, exit 0)
node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro        # puro: estado=ok 53/53, 0 fallidas, 0 bloqueadas
node lab/042-puertas/run-puertas.mjs --comprobar-unidades               # selección, evaluación y ejecución cuadran por separado
bash lab/105-sesion-fixture/verificar_beg105.sh                         # BEG-105 OK (exit 0, fixture intacto)
```

Recuentos por filtro: `reflex::` 13, `ontology::` 11,
`situation::` 7, `correlation::` 30, `garantias::` 8,
`findings::` 11, `health::` 8, `capsule::` 6. `src/reflex.rs`
queda limpio a rustfmt (aplicado solo a ese fichero); sin
warnings nuevos en los ficheros tocados (los warnings de la
compilación son previos: `pipelinek.rs`, `tabhost.rs`,
`mcp.rs`).

## Límites declarados

- La detección es superficie de módulo ejercitada por tests
  unitarios: ningún consumidor de producto (`serve`, MCP,
  CLI) alimenta el motor aún; cablearla a un productor real
  queda para la capa que la consuma. Por eso el inventario
  la declara `absent_declared` como adaptador.
- Una regla de producción nueva exige registrar su id como
  `BasisKind::Rule` en `ontology.rs` (un renglón): la
  extensibilidad es deliberada y cerrada al registro, como
  en BEG-112; un id no registrado se rechaza
  `base_no_registrada`, nunca se emite con base libre.
- Fronteras inclusivas declaradas: lo esperado que llega
  exactamente en el deadline cuenta como a tiempo (se
  procesa antes de vencer); `AfterWithin` emite con
  `then` exactamente en `first+ventana`.
- El cooldown suprimido consume el estado (el pendiente o
  el conteo se vacía igual que si emitiera): al vencer el
  cooldown no se dispara una ráfaga de lo acumulado.
- El replay de Reflex es `replay()` en Rust sobre el mismo
  `Engine`; el arnés Python de `lab/105-sesion-fixture`
  sigue puro sin binario (declaración BEG-114) y no se le
  añadió evento Reflex: sus 4 eventos son de otros
  productores y su huella quedó intacta (verificado arriba).
- `expire` recorre los pendientes acotados (≤4096) por
  llamada: coste O(n) acotado por las cotas, contado en
  `RETENCIONES.md`.
- Presupuesto acotado cumplido: binario ligero + módulo y
  vecinos tocados + puerta pura completa +
  comprobar-unidades + contratos + script BEG-105. No se
  corrió el perfil completo (wasmtime) ni la suite de
  integración completa; el cambio no toca esa superficie
  (`wasmrules.rs` intacto, sin tocar).
