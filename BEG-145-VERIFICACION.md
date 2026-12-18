# BEG-145 — Verificación: Reflex en sesión continua real

Base `9126283`, rama `feat/beg-145-reflex-continua`, commit
`b320378` (código y retenciones); este documento va en el
commit siguiente. Sin push y sin tocar `begira-home` ni
`decision.rs`/`system2.rs`/`capsule.rs`.

Qué se construyó (`src/reflex.rs`, sobre `situation.rs` —
sin tocarlo—; la captura PipeWire real es BEG-146):

- **`ContinuousSession`**: arnés de sesión viva que posee un
  almacén de situación (BEG-121) y un motor de Reflex
  (BEG-126) y los alimenta en orden cerrado. Cada ingesta es
  un par [`LiveObservation`] con los productores ya
  acreditados (`SituationEvent` con identidad BEG-120 +
  `ReflexEvent`): misma fuente, mismo `seq` y sujeto = clave
  de la identidad. El par incoherente (fuente/`seq`/sujeto,
  identidad no verificable o reloj regresado) se rechaza
  **antes** de aplicar nada (`inconsistent`); solo lo que la
  situación aplica (`Applied`) llega al motor —duplicados,
  tardías, conflictos y rechazos cuentan en
  `situation_not_applied` y nunca se evalúan—.
- **Cobertura única**: declarar/presente/ausente solo ocurre
  por la sesión, que aplica a ambos almacenes y sincroniza
  la cobertura del motor desde el snapshot de situación
  (`sync_coverage`): al perder la fuente, la situación retira
  lo afirmado por ella y lo que vence sin cobertura no emite
  (`expired_without_coverage`), sin fabricar detecciones.
- **Atribución** ([`AttributedCandidate`]): cada candidato
  sale con su evidencia propia (los `seq` de origen) más la
  `situation_revision` del almacén en la emisión. Sigue siendo
  deducido con `BasisRef::Rule` (ontology): detectar no es
  verificar ni conceder.
- **Retenciones**: la sesión no retiene candidatos (salida
  por ingesta/avance); rigen las cotas vigentes de ambos
  almacenes. Fila nueva en `RETENCIONES.md`.
- **Coste por seam**: `NanoClock` inyectable
  (`SystemNanoClock` en producción, `ManualNanoClock` de
  paso fijo en pruebas) acumula por etapa en
  `SessionCost` (situación / motor, ingestas alimentadas y
  avances). Contrato documentado en la cabecera de
  `reflex.rs`.

## Veredicto por criterio

| Criterio | Resultado | Evidencia |
|---|---|---|
| AC1 (detección continua atribuida; no solo unitario/replay) | Cumple | `sesion_continua_detecta_con_evidencia_y_revision`: sesión viva con las tres reglas built-in —espera que vence (`operation_timeout`, evidencia seq 3, revisión 4), error oculto (seqs 4+5, revisión 6 del desenlace aplicado), repetición (seqs 6+7+8)— más pérdida de cobertura a mitad de sesión (retira entidades, vence sin emitir, contado) y recuperación con re-afirmación. Toda detección valida en frontera `deduced` y las revisiones atribuidas son monótonas. `sesion_rechaza_pares_incoherentes_y_no_aplicados`: 4 pares rechazados sin tocar almacén y duplicado/tardía que nunca llegan al motor |
| AC2 (retenciones y límites en sesión prolongada, descartes declarados) | Cumple | `sesion_prolongada_respeta_retenciones_y_declara_desartes`: 800 observaciones —200 esperas simultáneas llenan la cota de pendientes de la regla (128 retenidos→emiten al vencer, **72 `pending_dropped`** declarados); 600 fallos rotan la ventana de delta (**577 `dropped_changes`**, `delta(0)` → `historia_incompleta` con horizonte 289) y el cooldown suprime **199** emisiones. Nada crece sin cota: pendientes 0 al cerrar, entidades 201 ≤ `MAX_ENTITIES` |
| AC3 (coste medido por seam o NOT_RUN) | Cumple por seam | `coste_de_sesion_medido_por_seam`: con paso fijo de 100 ns/lectura, 5 ingestas miden exactamente situación 500 ns / motor 500 ns (+100 ns del avance; `reflex_fed=5`, `advances=1`); con `SystemNanoClock` la sesión acumula coste real > 0 y monotónico. **NOT_RUN** (no PASS): benchmark dedicado con percentiles en hardware objetivo —fuera del presupuesto fijado; el seam queda para ejecutarlo— |
| DoD1 (evidencia a revisión/entorno; NOT_RUN ≠ PASS) | Cumple en el presupuesto fijado | Comandos y recuentos abajo, sobre `b320378`. Declarado NOT_RUN: perfil completo con wasmtime, suite de integración completa, `extension/` y el filtro `capsule::` (módulo no tocado) |
| DoD2 (pruebas proporcionales; coste y límites) | Cumple | 4 tests nuevos de sesión + regresiones de ambos módulos; puerta pura y replay BEG-105 en verde; coste y límites arriba y en la cabecera del módulo |
| DoD3 (contrato público documentado; destino autorizado; sin push) | Cumple | Contrato de la sesión en la cabecera de `reflex.rs` y fila en `RETENCIONES.md`; sin cambios en ontology/main/mapa (superficie dentro de `reflex.rs`, ya registrado). Destino: rama local `feat/beg-145-reflex-continua`, sin push |

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm/beg145` y
`CARGO_TARGET_DIR=$PWD/target-beg145` (target fresco propio,
retirado tras la verificación). Perfil ligero
`--no-default-features`.

```
cargo test --locked --no-default-features --bin begira -- reflex:: situation::   # 24 passed; 0 failed
node lab/042-puertas/run-puertas.mjs --nivel puro                                  # puro: estado=ok 53/53, 0 fallidas, 0 bloqueadas
node lab/042-puertas/run-puertas.mjs --comprobar-unidades                          # selección, evaluación y ejecución cuadran por separado
bash lab/105-sesion-fixture/verificar_beg105.sh                                    # BEG-105 OK (exit 0, fixture intacto)
```

Recuentos por filtro: `reflex::` 17 (13 previos + 4 nuevos:
continua, pares incoherentes, prolongada, coste),
`situation::` 7. `src/reflex.rs` limpio a rustfmt (aplicado
solo a ese fichero) y con 0 warnings localizados en él
(`cargo check --tests`: los warnings restantes son previos
en otros módulos). La corrida de puerta pura registró su
corridas/última-corrida; esos ficheros de registro no se
commitean (revertidos tras comprobar el resumen 53/53).

Descartes declarados por la sesión prolongada (800
observaciones): `pending_dropped=72`,
`dropped_changes=577` (horizonte de delta 289),
`cooldown_suppressed=199`, `expired_without_coverage=1` en
la sesión de cobertura. En la sesión de pares:
`inconsistent=4`, `situation_not_applied=2`,
`reflex_errors=0` (inalcanzable por construcción: los
prechequeos descartan reloj/`seq`/sujeto antes de aplicar).

## Límites declarados

- `ContinuousSession` es superficie de producción del
  módulo, pero ningún consumidor de producto (`serve`, MCP,
  CLI) la alimenta aún: la captura continua real es BEG-146
  y queda fuera; aquí las fuentes son los pares acreditados
  de BEG-120/121/126 construidos por quien llama.
- La revisión atribuida es la del almacén de situación en la
  emisión (la situación no lleva reloj propio): en avances
  sin observación es la revisión vigente, no un instante de
  situación nuevo.
- Cada ingesta exige el par completo y coherente; una
  observación que solo tenga representación en un almacén no
  entra en la sesión (decisión de contrato, no descuido).
- El coste por etapa está medido por el seam en la corrida
  de pruebas; el benchmark dedicado (hardware objetivo,
  percentiles) queda NOT_RUN con el motivo dicho arriba.
