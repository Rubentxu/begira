# BEG-136 — Verificación: convertir hallazgos en regresiones mínimas

- Base: `8e00087` · Rama: `fix/beg-136-regresiones` (worktree
  `beg-136`, sin push, sin tocar `begira-home`)
- Commits: `a36a5bf feat(beg-136): regresiones mínimas con replay
  semántico y exclusión de no aprobados` y este commit de
  documentación.
- Referencia previa: `verificar_beg105.sh` (BEG-105/BEG-114) en
  verde sobre la base por construcción (pasos 1-7 intactos).

## Qué se construyó

- **Núcleo puro Rust** (`src/findings.rs`, sección BEG-136):
  `minimize_sequence` — minimización voraz y determinista de uno
  en uno con pasadas hasta una sin eliminaciones, presupuesto de
  intentos acotado (`MINIMIZE_DEFAULT_ATTEMPTS=512`, techo
  `MINIMIZE_MAX_ATTEMPTS=10_000`) y contabilidad cerrada
  (`attempts == 1 + accepted_removals + rejected_removals`, con
  la verificación inicial contada). El predicado lo pone quien
  llama: en los tests es el `replay`/`Engine` de producción de
  `reflex` (BEG-126) y `validate_provenance` de BEG-108. Errores
  cerrados: `presupuesto_vacio`, `presupuesto_excesivo`,
  `longitudes_no_coinciden`, `original_no_reproduce`.
- **Puerta de fragmentos** (`src/findings.rs`):
  `fragmentos_con_contenido` / `fragmentos_no_aprobados` leen el
  catálogo cerrado `Fragment` (BEG-119) y el
  `authorized_fragments` ya guardado. En la minimización, un
  elemento con fragmento no aprobado se descarta **antes** de la
  primera evaluación (los tests prueban que el predicado jamás
  lo ve), comprobado antes que la reproducción como BEG-123
  comprueba `Fragment::Marcas` antes que la existencia. Sin
  canal de aprobación nuevo; la expiración de BEG-123 no inventa
  aprobación: lo expirado ya no está en la ventana y lo presente
  sin autorizar queda fuera por esta misma puerta.
- **Adaptador de fixture** (`lab/105-sesion-fixture/reducir_sesion.py`):
  importa en proceso `reproducir_sesion.py` (BEG-105/BEG-114) y
  verifica **cada candidato** con sus `validar_fixture`,
  `reproducir_evento` y `semantico_evento` tal cual —sin copiar
  `validar_vinculo()` ni `gesto_observado()`—. Objetivo por
  defecto: la primera `regresion-resultado`. Informe
  `begira.sesion-reduccion/1` con intentos, aceptadas, descartes,
  descartados no aprobados, eliminados, bytes y duración.
  Salidas: 0 reducido (o presupuesto agotado declarado), 2
  rechazado, 3 objetivo no reproduce; en 2/3 jamás se escribe el
  fixture de salida.
- **Fixture reducido en formato BEG-105**: payloads intactos
  (huellas siguen válidas), `seq` renumeradas 1..n,
  `fixture_id` sufijado `-reducida-beg136`, origen/versión/canal
  por evento sin tocar.

## Ejemplo reducido medido (fixture real BEG-105)

| Magnitud | Valor |
|---|---|
| Eventos antes → después | 4 → 2 (`hallazgo-exportado-beg058`, `regresion-beg058`) |
| Bytes del fichero | 25 023 → 17 801 (−29 %) |
| Intentos del predicado | 7 (1 inicial + 2 eliminaciones aceptadas + 4 descartes) |
| Eliminados | `puerta-pura-capturada`, `escenario-vinculado-beg058` |
| Objetivo | `regresion-beg058`, `replay_semantico` vía `validar_vinculo()` |
| Mínimo-1 | alcanzado (pasada final sin aceptadas), presupuesto no agotado |
| Reproducción del reducido | PASS, resumen_niveles 0 artefacto / 2 semántico / 0 funcional |

La salida de ejemplo se generó dentro del temporal del
verificador (paso 8); no se commitea fixture reducido alguno.

## Veredicto por AC

### AC1 — Mutación de regla hace fallar la regresión ✅

Paso 9 de `verificar_beg105.sh`: mutación temporal en
`validar_vinculo()` de producción (lab/026, `!=`→`==`) sobre la
**regresión reducida** → `DIVERGENCIA`, `primer_divergente`
seq 2 `regresion-beg058`, nivel `replay_semantico`, campo
`payload.vinculo (validar_vinculo)`. El reductor, ante la misma
mutación, declara `OBJETIVO_NO_REPRODUCE` (salida 3) sin emitir
fixture. Restauración con backup + trap, `cmp` y sha256
`8a70454df8f0…` antes/después idénticos, y reducción de nuevo en
PASS. En Rust, mutar la ventana de `reflex.operation_timeout`
(2000→2001 ms) hace que el mismo `replay` no emita y que
`minimize_sequence` devuelva `original_no_reproduce`
(`mutated_reflex_rule_fails_replay_and_minimization`).

### AC2 — El fixture reducido conserva el resultado ✅

Paso 8: el reducido (2 eventos) se reproduce con el propio
`reproducir_sesion.py` en PASS con veredicto global PASS igual
al registrado, ambos eventos en `replay_semantico` coincidentes
—el hallazgo conserva su `VALIDO` por `gesto_observado()` y la
regresión su `PASS` por `validar_vinculo()`, es decir, el
veredicto del hallazgo original y de su regresión— y con
origen/versión/canal/payload por evento idénticos al fixture
original (asserts por evento en el paso).

### AC3 — Comparación de tiempo frente a E2E ✅ (con límites)

Medido en esta máquina (una corrida E2E; medianas donde se
dice):

| Camino | Tiempo |
|---|---|
| Replay puro en proceso, completo (mediana 30) | 0,19 ms |
| Replay puro en proceso, reducido (mediana 30) | 0,09 ms (ratio 2,07×) |
| CLI `reproducir_sesion.py` completo (mediana 5) | 164,8 ms |
| CLI `reproducir_sesion.py` reducido (mediana 5) | 164,5 ms |
| CLI `reducir_sesion.py` (7 intentos, mediana 3) | 162,8 ms, una sola vez |
| E2E funcional BEG-026 (Playwright real, 1 corrida) | 3,66 s, PASS 11/11 |

El reducido cuesta la mitad por evaluación en proceso; a nivel
CLI el arranque de intérprete domina (~165 ms en ambos) y el
fixture es demasiado pequeño para que el tamaño mande. Frente
al E2E con navegador, el coste de reducir una vez (~0,16 s) es
~1/22 de una corrida E2E (3,66 s). La corrida E2E de medición
escribió resultado e informe en `/dev/shm` (fuera del repo:
`git status` sobre lab/026 limpio); dentro del arnés puro el
E2E sigue `NOT_RUN` declarado, nunca PASS (paso 11).

### AC4 — No confundir validación de artefacto con ejecución ✅

Tres caras, todas ejecutadas: (a) paso 9 —con la regla mutada,
`validacion_de_artefacto.coincide=true` en el seq 2 mientras el
semántico diverge: lo que cayó no es la coherencia del artefacto—;
(b) paso 11 —`--objetivo puerta-pura-capturada` (cuyo semántico
BEG-114 declara no alcanzable) → salida 2, `RECHAZADO` con
motivo `objetivo_solo_validacion_de_artefacto`, sin fixture:
minimizar por artefacto está cerrado—; (c) el reducido del
ejemplo queda 0 artefacto / 2 semántico / 0 funcional, sin
presentar ningún nivel inferior como reproducción.

### AC del paquete — exclusión de datos no aprobados ✅

Paso 10: un evento `hallazgo-exportado` extra con `pantalla`
presente pero fuera de `authorized_fragments` se descarta antes
de evaluar (los intentos quedan en 7, los del fixture limpio: el
extra jamás se evaluó), su centinela no aparece en los bytes del
reducido y el informe lo lista con su fragmento. Si el propio
hallazgo del vínculo va contaminado, se descarta y la reducción
cierra en `OBJETIVO_NO_REPRODUCE` (salida 3) sin fixture. En
Rust: `fragment_gate_declares_content_without_authorization`
declara `[criterio, pantalla]` presentes sin autorizar y
`minimize_excludes_unapproved_before_predicate_and_counts`
prueba que el predicado nunca ve el ítem no aprobado.

### AC del paquete — coste acotado y contado ✅

Paso 11 con `--presupuesto-intentos 2`: `PRESUPUESTO_AGOTADO`,
intentos=2, 3 eventos conservados, `minimo_1_alcanzado=false`
declarado. Techo 10 000 y defecto 512 en ambos lenguajes;
presupuesto 0 o excesivo es error cerrado en Rust
(`presupuesto_vacio` / `presupuesto_excesivo`) y rechazo
declarado en el reductor.

## DoD

- **DoD1 (evidencia atribuida; NOT_RUN ≠ PASS)** ✅ en el
  presupuesto fijado: corrida conjunta sobre `a36a5bf` con
  target fresco propio (ningún filtro dio 0). No corrido
  (declarado, no PASS): suite de integración completa y perfil
  completo con wasmtime. El E2E de navegador dentro del arnés
  puro es `NOT_RUN` (paso 11); el E2E de medición de AC3 sí
  corrió una vez, fuera del arnés.
- **DoD2 (pruebas proporcionales; coste y límites)** ✅:
  recuentos abajo; coste de la reducción en el informe de cada
  corrida y límites declarados.
- **DoD3 (contrato documentado; destino; sin push)** ✅:
  contrato en la cabecera de `src/findings.rs`, sección BEG-136
  en el README de lab/105 y docstring del reductor (salidas
  0/2/3, informe `begira.sesion-reduccion/1`).
  `docs/contratos.md` no requirió regeneración (`--check` en
  verde: no se tocaron `tabhost.rs`/`jsonwire.rs`/`wit/`).
  Destino: rama local `fix/beg-136-regresiones`, sin push.

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm/beg136tmp` (`/tmp` según encargo) y
`CARGO_TARGET_DIR=$PWD/target-b136` (target fresco propio,
retirado tras las corridas). Perfil ligero
`--no-default-features` en las corridas Rust.

```
TMPDIR=/dev/shm/beg136tmp CARGO_TARGET_DIR=$PWD/target-b136 cargo test --locked --no-default-features --bin begira -- findings::        # 16 passed (5 nuevos de BEG-136)
TMPDIR=/dev/shm/beg136tmp CARGO_TARGET_DIR=$PWD/target-b136 cargo test --locked --no-default-features --bin begira -- findings:: reflex:: garantias::  # 37 passed
TMPDIR=/dev/shm/beg136tmp bash lab/105-sesion-fixture/verificar_beg105.sh   # salida 0: pasos 1-11 (recaptura, PASS, divergencia, 4 rechazos, puerta pura 53/53, cruce AC3, mutación BEG-114, reducción+mutación+no aprobados+presupuesto/tiempos BEG-136)
node lab/042-puertas/run-puertas.mjs --comprobar-unidades                  # ok (exit 0)
node lab/042-puertas/generar-contratos.mjs --check                         # al día (sin regenerar, exit 0)
PLAYWRIGHT_BROWSERS_PATH=/tmp/beg026-pw-browsers python3 lab/026-regresion/run_regression.py --resultado /dev/shm/…/resultado-e2e.json --informe /dev/shm/…/informe-e2e.md  # PASS 11/11 en 3,66 s (medición AC3, fuera del arnés)
```

Recuentos: `findings::` 16 (5 nuevos:
`minimize_excludes_unapproved_before_predicate_and_counts`,
`fragment_gate_declares_content_without_authorization`,
`minimize_with_reflex_replay_keeps_only_trigger_steps`,
`mutated_reflex_rule_fails_replay_and_minimization`,
`minimize_with_provenance_predicate_removes_noise_finding`);
conjunta `findings:: reflex:: garantias::` 37 en verde.
Formato: `rustfmt` aplicado solo a los hunks nuevos de
`findings.rs` (los preexistentes del fichero quedaron como
estaban). `run_regression.py` quedó byte a byte intacto tras
las mutaciones (sha256 `8a70454df8f0…`).

## Límites declarados

- **Mínimo-1, no mínimo global**: la voracidad determinista en
  el orden original alcanza un mínimo-1 (ninguna eliminación
  simple más dentro del presupuesto); otro orden podría llegar
  a otro conjunto. Se declara `minimo_1_alcanzado` solo cuando
  una pasada completa termina sin aceptadas.
- **Objetivo puerta rechazado por diseño**: un evento
  `puerta-corrida` nunca es objetivo válido (su regla sigue
  inline en BEG-114 sin exportar); la reducción exige un
  objetivo con replay semántico alcanzable en vez de simularlo.
- **Alcance de la exclusión**: aplica a eventos
  `hallazgo-exportado` con contenido presente fuera del
  `authorized_fragments` exportado. Eventos sin fragmento de
  hallazgo (puerta, escenario aprobado por separado en BEG-058,
  regresión ya registrada) son elegibles sin autorización
  adicional: su aprobación es la propia exportación registrada.
  Contenido presente con la autorización declarada entra —
  incluida `pantalla` autorizada por la persona (BEG-053)—,
  igual que en la exportación del hallazgo.
- **Espejo Rust/Python del algoritmo**: comparten
  especificación y contabilidad declarada, no código; en cada
  ecosistema el predicado es el de producción local (Rust:
  `Engine`/`validate_provenance`; Python: el replay importado
  de BEG-114). No hay consumidor CLI cableado en el binario
  todavía (superficie de módulo + arnés de laboratorio), igual
  que BEG-123; cablearlo queda para quien lo consuma.
- **Sin replay funcional nuevo**: el reducido se verifica por
  artefacto + semántico; el funcional sigue siendo el ejecutor
  con navegador de BEG-026/BEG-058, aquí solo medido una vez.
- Presupuesto acotado: binario ligero (módulos tocados y
  vecinos) + `verificar_beg105.sh` completo (incluida puerta
  pura 53/53) + comprobar-unidades + contratos. No se corrieron
  el perfil completo (wasmtime) ni la suite de integración
  completa; el cambio no toca esa superficie y `garantias::`
  pasó en la conjunta.
