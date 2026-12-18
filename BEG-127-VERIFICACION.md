# BEG-127 — Verificación: DecisionProvider tipado en Reflex

Base `cb7ef3f`, rama `fix/beg-127-decision`, commits `92aaa9f`
(código) y `5557452` (retenciones y mapa) sobre esa base; este
documento va en el commit siguiente. Sin push y sin tocar
`begira-home`.

Qué se construyó (`src/decision.rs`, módulo nuevo sobre
`ontology.rs` —sin tocar `wasmrules.rs`, que es el mecanismo
WIT de analizadores ajenos—):

- **Contrato `DecisionProvider` agnóstico**: un proveedor
  responde un `DecisionBatch` entero en una llamada
  (`decide`) y devuelve un `BatchOutcome` con identidad y
  versión, revisión calculada, `answered_at_ms`, caducidad
  TTL en ms monotónicos, coste declarado y una respuesta por
  pregunta (contestada o abstención tipada). Es la
  referencia de Jev (System One) hecha contrato —
  distribución, versión, revisión, TTL, coste y abstención
  — sin atarse a Jev: un proveedor local determinista o
  simulado lo ocupa igual (la comparativa Jev vs local es
  BEG-128, no esta tarea). Ningún proveedor real, ninguna
  llamada de red, ninguna credencial.
- **Cuatro clases tipadas**: `Bool` (booleano
  probabilístico, `p_true` en permilles — el tipo
  `Permille` hace imposible salir de 0..=1000—), `Choice`
  (distribución sobre opciones declaradas que ha de sumar
  1000), `Score` (valor dentro de `[min,max]` declarados con
  su confianza) y `Locate` (localización opcional por
  construcción: abstenerse ante ella no rompe el lote).
- **Solo donde una regla lo declara**: cada pregunta nace
  de un `DecisionAsk` cuya regla ha de resolver como
  `BasisKind::Rule` en el registro (las de Reflex de
  BEG-126); el contexto preguntado viaja como referencia a
  ítem de cápsula (BEG-124) con nivel y base clasificados,
  contrastados contra la frontera de ontology — un par
  cruzado (`observed` con base de regla) rechaza el lote
  antes de llamar al proveedor.
- **Salida nunca verificada ni permiso**: `DecisionCandidate`
  sale siempre `deduced` con `BasisRef::Rule` al
  `decision.<proveedor>@v<version>` registrado (dos filas
  nuevas en `BASIS_REGISTRY`), valida en la frontera de
  ontology, y su JSON declara `verified:false` y
  `permission:false`. Probabilidad y calibración van
  declaradas o desconocidas honestamente
  (`Calibration::Unknown`, jamás rellenada).
- **Descarte honesto y contado** (`evaluate`, orden
  declarado): sobre ajeno (`mismatch_batches`, coste 0),
  revisión calculada distinta de la esperada
  (`stale_batches`), respuesta tardía
  (`answered_at_ms > deadline_ms`, `timeout_batches`),
  TTL vencido al aplicar (`expired_batches`), y por
  respuesta: pregunta desconocida/duplicada, valor inválido
  para su clase y base del proveedor no registrada. La
  abstención por pregunta solo se cuenta (`abstained`): no
  invalida el lote ni bloquea a la regla. Fronteras
  inclusivas declaradas: responder exactamente en el plazo
  aplica; aplicar exactamente en la caducidad aplica.
  Fechas solo como revisión + ms monotónicos tipados.
- **Dos ocupantes de prueba**: `SimulatedProvider`
  determinista con guion por pregunta, latencia, revisión
  calculada y TTL configurables (cuenta llamadas y
  preguntas para demostrar el lote en una sola llamada), y
  `LocalDeterministicProvider` sin guion (huella FNV de
  pregunta+contexto, calibración desconocida, coste cero,
  abstención sin contexto). Registrado en `src/main.rs`,
  fila `decision` en `ADAPTER_INVENTORY` (44 módulos,
  `absent_declared` justificado), fila en `RETENCIONES.md`
  y entrada `src/decision.rs` en
  `lab/042-puertas/mapa-impacto.json`.

## Veredicto por criterio

| Criterio | Resultado | Evidencia |
|---|---|---|
| AC1 (batch, abstención, timeout y revisión obsoleta con proveedor simulado) | Cumple | `batch_en_una_sola_llamada_tres_tipos` (3 preguntas —bool/choice/score— en 1 llamada, `calls()==1`, coste 3+5+2=10 declarado); `abstencion_no_rompe_al_evaluador` (mixta: 2 aplicadas + 1 abstención contada, y el siguiente lote aplica igual); `timeout_descarta_y_frontera_aplica` (latencia 5001 > plazo descarta con `timeout_batches=1` y coste declarado; exactamente en plazo aplica); `revision_obsoleta_descarta_y_coincidente_aplica` (calculada sobre rev 6 con esperada 7: `stale_batches=1`, cero candidatos; coincidente aplica) |
| AC2 (salida tipada no es hecho verificado ni permiso) | Cumple | `salida_nunca_verificada_ni_permiso`: nivel siempre `deduced`, base `Rule` registrada al proveedor@versión, entrada exportada leída `deduced`, JSON con `verified:false`/`permission:false` y sin `level:verified`; forzar nivel `Verified` o base `Evidence` falla `validate()` (`nivel_no_deducido`/`base_no_corresponde`). `calibracion_desconocida_se_declara_honesta` cubre el desconocido honesto |
| DoD1 (evidencia atribuida a revisión y entorno; NOT_RUN ≠ PASS) | Cumple en el presupuesto fijado | Comandos y recuentos abajo, sobre `5557452` (código en `92aaa9f`). No corrido (declarado, no PASS): perfil completo con wasmtime, suite de integración completa y `extension/` |
| DoD2 (pruebas proporcionales y regresiones; coste y límites) | Cumple | 12/12 `decision::` nuevos + vecinos: 11 `ontology::` (registro e inventario tocados), 13 `reflex::`, 7 `situation::`, 6 `capsule::`, 30 `correlation::`, 8 `garantias::`, 11 `findings::`, 8 `health::` (106 en la corrida conjunta) + puerta pura 53/53 + `--comprobar-unidades` + `--check` de contratos en verde. Límites abajo |
| DoD3 (contrato público documentado; destino autorizado; sin push implícito) | Cumple | Contrato en la cabecera de `decision.rs`, registro e inventario en `ontology.rs`, `RETENCIONES.md` y mapa de impacto. `docs/contratos.md` no requiere regeneración: `--check` en verde sin tocar `tabhost.rs`/`jsonwire.rs`/`wit/`. Destino: rama local `fix/beg-127-decision`, sin push |

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm` y
`CARGO_TARGET_DIR=$PWD/target-beg127` (target fresco propio,
retirado antes de los commits; con él, ningún filtro dio 0
tests). Perfil ligero `--no-default-features` en las
corridas Rust.

```
cargo test --locked --no-default-features --bin begira -- decision::   # 12 passed; 0 failed
cargo test --locked --no-default-features --bin begira -- decision:: ontology:: reflex:: situation:: correlation:: garantias:: findings:: health:: capsule::   # 106 passed; 0 failed (corrida conjunta)
node lab/042-puertas/generar-contratos.mjs --check                      # contratos.md al día (sin regenerar, exit 0)
node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro        # puro: estado=ok 53/53, 0 fallidas, 0 bloqueadas
node lab/042-puertas/run-puertas.mjs --comprobar-unidades               # selección, evaluación y ejecución cuadran por separado
```

Recuentos por filtro: `decision::` 12, `ontology::` 11,
`reflex::` 13, `capsule::` 6, `situation::` 7,
`correlation::` 30, `garantias::` 8, `findings::` 11,
`health::` 8. `src/decision.rs` queda limpio a rustfmt
(aplicado solo a ese fichero); sin warnings nuevos en los
ficheros tocados (los warnings de la compilación son
previos: `mcp.rs`, `pipelinek.rs`, `tabhost.rs`).

## Límites declarados

- Ningún proveedor real: solo el simulado con guion y el
  local determinista de este módulo, ambos sin red ni
  credenciales. Un proveedor Jev real y su comparativa con
  el local corresponden a BEG-128; el contrato ya le deja
  sitio sin cambiar (su base sería una fila más
  `decision.<id>@v<n>` en el registro).
- El `Engine` determinista de Reflex (BEG-126) no queda
  cableado a `evaluate()` en esta tarea: el consumo se
  declara por `DecisionAsk` sobre una regla registrada y
  el evaluador es puro sobre lotes. Cablearlo a un
  productor real de eventos queda para la capa que lo
  consuma, como ya declaraba BEG-126 para su motor.
- El registro es cerrado por diseño (BEG-112): un
  proveedor cuya base `decision.<id>@v<n>` no tenga fila
  en `ontology.rs` no produce candidatos (se cuenta
  `discarded_unregistered_basis`), nunca una base libre.
- Fronteras inclusivas declaradas: responder exactamente
  en `deadline_ms` aplica; aplicar exactamente en
  `expires_at_ms` aplica. El descarte por timeout,
  revisión obsoleta o TTL es por lote entero; la invalidez
  de una respuesta solo descarta esa respuesta.
- El coste son unidades declaradas por el proveedor, sin
  conversión entre proveedores; el sobre ajeno
  (identidad incoherente) se descarta con coste 0. Un lote
  descartado por timeout/revisión/TTL sí declara su coste:
  se gastó aunque no se aplicara.
- El proveedor local determinista es una heurística por
  huella FNV-1a, no un modelo calibrado: por eso declara
  `Calibration::Unknown` y coste cero, y se abstiene sin
  contexto de cápsula. No debe leerse como estimación
  probabilística con garantías.
- `wasmrules.rs` (ancla prevista en la descripción de la
  tarea) queda intacto: aloja analizadores WASM ajenos por
  el mundo WIT y no participa en este contrato; el
  contexto es la cápsula de BEG-124 vía `CapsuleContextRef`.
