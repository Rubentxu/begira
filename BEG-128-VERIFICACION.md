# BEG-128 — Verificación: comparar Jev con decisiones locales equivalentes

Base `966ebf4`, rama `fix/beg-128-jev`; este documento va en el
commit siguiente al de código. Sin push y sin tocar
`begira-home`.

Qué se construyó (`src/decision_compare.rs`, módulo nuevo sobre
el `DecisionProvider` de BEG-127, sin tocar `wasmrules.rs`):

- **Corpus etiquetado de situaciones propias (28)**: 14 booleanas,
  8 elecciones y 6 puntuaciones derivadas de artefactos reales
  del repo —`tests/fixtures/pipelinek-ok.jsonl`,
  `pipelinek-fail.jsonl`, `pipelinek-fail-console.jsonl`,
  `lab/026-regresion/resultado.json`,
  `lab/031-presion/medicion.json` y
  `lab/105-sesion-fixture/sesion-fixture.json`—. Cada fila declara
  `provenance_path`, un marcador literal exigido por prueba dentro
  del fichero (procedencia BEG-108 ejercitable) y una nota de
  extracción que dice qué se leyó y qué pregunta responde la
  etiqueta. Las booleanas de `health.error_signal`,
  `reflex.hidden_error` y `reflex.repeated_failure` son
  propiedades del corte declarado de la traza; las de
  `reflex.operation_timeout` son el resultado eventual de la
  traza completa (conocido al etiquetar, invisible en el corte:
  ahí el modelo puede fallar honestamente y falla).
- **Clasificador local de salida restringida**
  (`LocalClassifierProvider`, base `decision.local-classifier@v1`
  registrada): modelo logístico/softmax fijo y declarado a
  priori (pesos por familia de regla, no ajustados al corpus)
  sobre cinco señales visibles del corte (cobertura, señal de
  error, fracción de ventana, repetición, cierre en éxito). Ve
  solo señales por referencia de cápsula; las etiquetas quedan
  fuera del modelo. Se abstiene sin cobertura/con señales
  ausentes (`InsufficientContext`) y bajo su confianza mínima
  declarada de 600 permilles (`OutOfScope`). Calibración
  declarada desconocida y coste cero, honestos.
- **Adaptador Jev tras el mismo contrato**
  (`JevAdapter<JevTransport>`, base `decision.jev@v1`
  registrada): construye el payload de salida por una lista
  cerrada de campos tipados (lote, revisión, plazos, pregunta,
  regla, clase declarada, referencia/nivel/base de cápsula) —
  sin texto libre (no existe en `DecisionQuestion`), sin
  etiquetas, sin señales del modelo local y sin credencial
  (su presencia se modela como booleano; el secreto, si el
  operador lo configura, vive en su transporte). Analiza la
  respuesta en el formato de cableado declarado (sobre con
  identidad/versión, revisión, tiempos monotónicos, coste,
  respuestas contestadas/abstenidas) y lo entrega a `evaluate`
  de BEG-127, que reaplica sus descartes. Sin opt-in, sin
  credencial, sin endpoint o sin transporte configurado,
  `status()` declara `NotRun` con el primer motivo cerrado
  (`sin_opt_in`, `sin_credenciales`, `sin_endpoint`,
  `transporte_no_configurado`) y `decide` se abstiene en todo
  el lote sin llamar al transporte: fallo cerrado, nunca
  respuestas fabricadas. El transporte por defecto es
  `UnconfiguredTransport`; no hay cliente HTTP/TLS en el crate
  y no se inventa ninguno.
- **Ejecutor de métricas** (`run_corpus` vía `evaluate`, una
  llamada por situación envoluelta en `TimingProvider`):
  Brier y ECE (10 cubos equiprobables) booleanas, precisión a
  umbral 0.5, exactitud, exactitud y Brier multiclase en
  elecciones, MAE en puntuaciones, cobertura de abstención y
  selectiva, p95 por rango más cercano de la latencia declarada
  por el sobre y de la de pared medida, y coste declarado. Los
  descartes del contrato cuentan aparte (`discarded`), nunca
  como respuesta.

## Estado Jev: NOT_RUN (no medido)

No se midió Jev. Motivo: no hay credenciales ni contrato con
TypeSafe en el entorno (comprobado: sin variables Jev/TypeSafe
en el entorno; primer motivo que declara el adaptador tal cual:
`sin_opt_in`, y aun con opt-in `sin_credenciales`), no se
configuró ningún endpoint (no se inventa ninguno: una sonda a
un host supuesto no resolvió en este entorno y no se persiguió
ninguna otra vía) y el crate no lleva cliente HTTP/TLS para un
endpoint real. Por la regla dura de la tarea, el lado Jev se
archiva como **NOT_RUN explícito** (`estado:"sin_opt_in"` y
métricas `null` en el JSON capturado abajo): NOT_RUN no es PASS
ni cero disfrazado. Las cifras publicadas por el proveedor
(70-500 ms) se tratan como hipótesis suya y no aparecen en
ninguna tabla como medición propia: no han sido contrastadas.

Lo que sí está probado es la ruta, contra un **doble fiel
etiquetado como tal** (`DobleFielJev`, solo en pruebas): lote →
payload redactado → transporte → parseo →
`evaluate` aplica 2 candidatos `jev` validados (base
`decision.jev@v1`, `verified:false`) con 1 abstención contada
y coste 9 declarado por el sobre del doble. Esas cifras son
del doble de prueba, no de Jev: la prueba lo dice en su
nombre y en su comentario, y ninguna métrica de Jev se deriva
de ellas.

## Métricas locales medidas (corpus de 28 situaciones)

Captura de la prueba
`corpus_local_mide_metricas_y_determinista_sirve_de_base`
(`--nocapture`, perfil ligero, `TMPDIR=/dev/shm`, target
`target-beg128` fresco). La p95 de pared varía entre corridas
(orden observado: centésimas de ms en build de pruebas); la
declarada por el sobre es la cifra comparable y en local es 0
por construcción.

| Proveedor | Estado | Resp./Abst. | Brier | ECE | Precisión | Exactitud | Elecciones (acc / Brier) | MAE score | p95 declarada | p95 pared | Coste |
|---|---|---|---|---|---|---|---|---|---|---|---|
| `local-classifier@v1` | measured | 17 / 11 | 0.105461 | 0.105444 | 1.000000 | 0.888889 | 0.400000 / 0.892399 (5 resp.) | 30.000000 (3 resp.) | 0 ms | 0.019043 ms | 0 |
| `local-deterministic@v1` (base BEG-127) | measured | 28 / 0 | 0.217199 | 0.354571 | 0.500000 | 0.714286 | 0.500000 / 0.865000 (8 resp.) | 969.333333 (6 resp.) | 0 ms | 0.002008 ms | 0 |
| `jev@v1` | **NOT_RUN** (`sin_opt_in`) | — | null | null | null | null | — | — | null | null | — |

Lectura honesta: sobre estas 28 situaciones de laboratorio, el
clasificador por señales calibra mejor que la base por huella
(Brier 0.105 frente a 0.217) a cambio de abstenerse en el
39.3 % (11/28: sin cobertura y baja confianza, declaradas); su
exactitud en elecciones es peor que la de la base (0.40 frente
a 0.50) y su MAE de puntuación solo cubre 3 de 6 ítems (los de
rango 0..10000 no se responden: la confianza no alcanza el
umbral declarado). Nada de esto es un veredicto sobre Jev ni
sobre clasificadores en general: es el comportamiento medido
de estos dos proveedores locales sobre este corpus pequeño.

## Veredicto por criterio

| Criterio | Resultado | Evidencia |
|---|---|---|
| AC1 (corpus etiquetado propio con Brier/ECE, precisión, cobertura de abstención, p95 y coste) | Cumple para el lado local | `corpus_con_procedencia_real_y_tamano_declarado` (28 ítems, marcadores de procedencia presentes en los ficheros reales), `metricas_con_valores_conocidos` (Brier/ECE/precisión/p95 con valores calculados a mano) y la tabla medida arriba por `run_corpus` |
| AC2 (sin credenciales, marcar NOT_RUN) | Cumple como declaración; Jev NO medido | `jev_not_run_por_defecto_y_por_motivos`: cascada `sin_opt_in` → `sin_credenciales` → `sin_endpoint` → `transporte_no_configurado`, `decide` sin llamar al transporte, métricas Jev con `estado` NOT_RUN y `null`s (no PASS) |
| AC3 (el núcleo funciona offline) | Cumple | El módulo no contiene código de red (transporte por defecto no configurado; el doble fiel es en proceso) y toda la evidencia de abajo corre sin red; las garantías BEG-119 aplican por construcción (opt-in por defecto apagado, payload de lista cerrada verificado en `jev_con_doble_fiel_aplica_por_evaluate_y_payload_redactado`) |
| DoD1 (evidencia atribuida a revisión y entorno; NOT_RUN ≠ PASS) | Cumple en el presupuesto fijado | Comandos y recuentos abajo sobre esta rama; Jev archivado NOT_RUN con motivo, nunca como PASS |
| DoD2 (pruebas proporcionales y regresiones; coste y límites) | Cumple | 7/7 `decision_compare::` nuevos + vecinos en verde (recuentos abajo) + puerta pura 53/53 + `--comprobar-unidades`. Límites abajo |
| DoD3 (contrato público cambiado documentado; destino autorizado; sin push implícito) | Cumple | Contrato en la cabecera de `decision_compare.rs` y de `decision.rs` sin cambios; dos bases nuevas en `ontology.rs` (`decision.local-classifier@v1`, `decision.jev@v1`), fila en `RETENCIONES.md`, entrada en `lab/042-puertas/mapa-impacto.json`. `docs/contratos.md` no requiere regeneración: `--check` en verde sin tocar `tabhost.rs`/`jsonwire.rs`/`wit/`. Destino: rama local `fix/beg-128-jev`, sin push |

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm` (con `/tmp` al 100 %) y
`CARGO_TARGET_DIR=$PWD/target-beg128` (target fresco propio,
retirado antes de los commits; con él ningún filtro dio 0
tests). Perfil ligero `--no-default-features` en las corridas
Rust.

```
cargo test --locked --no-default-features --bin begira -- decision_compare::   # 7 passed; 0 failed
cargo test --locked --no-default-features --bin begira -- decision_compare:: decision:: ontology:: reflex:: garantias::   # 51 passed; 0 failed (corrida conjunta)
node lab/042-puertas/generar-contratos.mjs --check                              # contratos.md al día (sin regenerar, exit 0)
node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro                # puro: estado=ok 53/53, 0 fallidas, 0 bloqueadas
node lab/042-puertas/run-puertas.mjs --comprobar-unidades                       # selección, evaluación y ejecución cuadran por separado
```

Recuentos por filtro: `decision_compare::` 7, `decision::` 12,
`ontology::` 11, `reflex::` 13, `garantias::` 8 (batería
BEG-119 ejercitable de nuevo sobre el núcleo offline),
`situation::` 7, `capsule::` 6, `correlation::` 30,
`findings::` 11, `health::` 8. `src/decision_compare.rs` queda
limpio a rustfmt (aplicado solo a ese fichero); sin warnings
nuevos en los ficheros tocados (los warnings de la compilación
son previos: `mcp.rs`, `pipelinek.rs`, `tabhost.rs`,
`jsonwire.rs`, `pressure.rs`). No corrido (declarado, no PASS):
perfil completo con wasmtime, suite de integración completa y
`extension/`.

## Límites declarados

- **Jev no medido**: sin credenciales/contrato, sin endpoint
  configurado y sin cliente HTTP/TLS en el crate. El adaptador
  está listo tras `JevTransport` (opt-in, credencial presente
  como booleano, endpoint y transporte declarados) y probado
  contra el doble fiel etiquetado; medir de verdad exige que
  el operador aporte esos tres elementos y un transporte real.
  Las cifras publicadas por el proveedor (70-500 ms) quedan
  como hipótesis no contrastada.
- **Corpus pequeño y de laboratorio**: 2 trazas PipelineK
  reales con cortes declarados más 4 artefactos de laboratorio.
  Las etiquetas de resultado eventual se conocen por ser
  trazas completas; no es un benchmark de campo ni representa
  a la población de situaciones de Begira.
- **Clasificador fijado a priori**: pesos no ajustados al
  corpus (para no fingir generalización), modelo de elecciones
  por posición de opción (agnóstico al nombre) y MAE de
  puntuación sobre rangos mezclados (0..100 y 0..10000): el
  MAE agregado lo dominan los ítems en ms. Su calibración se
  declara desconocida pese a medirse ECE sobre el corpus.
- **Parser de cableado acotado**: analiza el formato
  declarado en este paquete por escaneo de campos; no es un
  parser JSON general (p. ej. llaves dentro de literales de
  identificador no están soportadas). `evaluate` reaplica
  toda la validación fina de valores.
- **Latencia de pared**: medida con `Instant` en build de
  pruebas sobre esta máquina; la p95 declarada (sobre) es la
  comparable entre proveedores y en local vale 0 por
  construcción.

