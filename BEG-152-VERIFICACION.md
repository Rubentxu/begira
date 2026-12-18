# BEG-152 — Verificación: recorrido cognitivo completo

- Base: `a446fc3` · Rama: `feat/beg-152-recorrido-cognitivo`
  (worktree `.worktrees/beg-152`; sin push; `begira-home` y
  otros worktrees intactos; ningún módulo productor tocado —
  solo lectura— salvo el registro en `src/main.rs`).
- Commit de código: `436a9a2 feat(beg-152): recorrido
  cognitivo completo con evidencia por vía y regresión
  reproducible` (`src/journey.rs` nuevo,
  `lab/042-puertas/mapa-impacto.json`), y este commit de
  documentación.
- Entorno: `rustc 1.99.0 (b940084d7 2026-09-28)`,
  Linux 7.3.6-ogc4.1.fc45.x86_64, 2026-12-18.
  Target fresco `CARGO_TARGET_DIR=$PWD/target-beg152` con
  `TMPDIR=/dev/shm/beg152`, retirado al terminar.

## Qué se construyó (`src/journey.rs`, nuevo)

Composición sin motor nuevo de los módulos entregados —
situación (BEG-121), sesión continua Reflex (BEG-126/145),
proyección de cápsula (BEG-141), decisión acotada (BEG-140),
escalado parcial (BEG-139), diferencial (BEG-138),
desacuerdos (BEG-151) y regresiones (BEG-136)— tras la única
entrada pública `run_capstone` (contrato en la cabecera del
módulo). El recorrido no captura nada: consume las
observaciones vivas y la cápsula ya construidas por el
llamante con los productores existentes (en las pruebas, un
feed doble etiquetado de la interacción y una cápsula
construida por salud BEG-122 sobre una traza ingerida por
`TraceStore` + cápsula BEG-124, revisión 9).

## Recorrido paso a paso por vía (medido o NOT_RUN)

Escenario ejecutado (`recorrido_completo_punta_a_punta`):
feed de 4 observaciones para `export-animation` (started
seq1@0 ms + 3 de ruido correlacionado ajeno) y avance a
2000 ms. Situación: 4/4 aplicadas, 0 inconsistentes, revisión
5 a la emisión; Reflex: 4 eventos aplicados, 1 candidato.
Coste de sesión por seam en la corrida atribuida:
`situation_ns=55313 + reflex_ns=81940` (perfil debug; el total
varió entre corridas, orden 1,1–1,4·10⁵ ns).

1. **Inicia la exportación** — vía observación, **doble
   etiquetado**: `seq1 operation.started@0ms` aplicado en
   situación (consumo declarado: 4 observaciones); fuente
   `doble_etiquetado` propagada al diferencial.
   Capacidad `puente_nextdraw_webmcp_real`: **NOT_RUN** —
   Chrome no expone WebMCP en este entorno; comprobación
   declarada: sin lectura WebMCP ejecutada contra navegador
   real en este arnés, solo la transcripción doble anterior.
2. **Espera anómala** — vía reglas, **medido**:
   `reflex.operation_timeout` emite `operation_timeout` con
   correlación `operation=s:export-animation` y evidencia
   `seq1:operation.started@0` a revisión de situación 5
   (sigue `deduced`, nunca verificado). Vía observación
   (doble): sin `operation.completed` correlacionado en el
   feed. El replay derivado (6 pasos: declaración + 4
   eventos + avance) reproduce el candidato con el mismo
   motor (BEG-114); su latencia de pared se declara en 1 de
   los 2 intentos de la vía reglas, así que el total de
   latencia de la vía es `null` declarado, no un cero.
3. **System One clasifica** — vía acotada BEG-140, **doble
   etiquetado** en este escenario (proveedor `simulated`
   declarado por quien llama): 1 lote, 1 aplicada
   (`q-resuelta`, Bool p=900‰, coste declarado 1), 2
   abstenciones, 0 timeouts. Vía agente_cápsula, **medido**:
   item `f-traces` (`observed`) acredita el paso por
   `from_capsule_item`. En prueba separada,
   `system_one_local_acotado_sin_escalado` ejerce el
   proveedor local determinista real por la misma vía
   acotada: 1 aplicada, ruta local, System 2 con 0 llamadas.
   Capacidad `jev_real`: **NOT_RUN** — sin endpoint ni
   credenciales (BEG-142); comprobación: ningún sobre Jev
   recibido ni coste Jev medido en este entorno.
4. **System 2 recibe solo las pendientes** — vía modelo,
   **doble etiquetado** (`system2-acp-double`): exactamente
   1 llamada sobre `q-pendiente` (335 bytes de contexto
   contados, inferencias=1); el prompt visto contiene la
   referencia escalada `e-6f30362211ec70bd` y **no** contiene
   `q-resuelta`, `q-complementaria` ni la referencia
   `f-traces` (resuelta en local). La proyección BEG-141 de
   la pendiente amplía con la autorización de la sesión
   (`expanded:true`); sin autorización viaja opaca
   (`sin_autorizacion`, prueba
   `sin_autorizacion_proyeccion_opaca`). Capacidad
   `system2_agente` real: **NOT_RUN** en este entorno (solo
   el doble etiquetado, ningún agente real configurado).
5. **Explicación respaldada** — vía agente_cápsula,
   **medido**: 6 afirmaciones construidas solo desde los
   artefactos anteriores (candidato Reflex con evidencia y
   revisión, candidato local aplicado, respuesta del doble
   solo a `[q-pendiente]`, bandera de proyección, huella de
   la regresión, veredicto diferencial), con
   `verified:false`/`permission:false`; ninguna atribuye
   puente, Jev, frame ni lector reales. Lo no afirmado va
   explícito en `no_afirmado` (4 entradas NOT_RUN).
6. **Regresión reproducible** — vía reglas, **medido**:
   desacuerdo Reflex/System One registrado sin verificar con
   hipótesis deducida (BEG-151) y verificado solo al
   conservar la regresión mínima: huella
   `87b61e9e593fc87b`, 3 de 6 pasos conservados,
   10 intentos, `minimo_1:true` (abajo, AC3).

Frame real: capacidad `frame_wayland_real` **NOT_RUN** —
sin gesto humano (BEG-146); ningún frame real capturado.
Lector real: vía `lector_pantalla` **NOT_RUN** en el
diferencial (0 intentos, motivo declarado) y capacidad
`lector_pantalla_real` **NOT_RUN** — sin pasada humana
(BEG-062 intransferible). Veredicto diferencial del
recorrido: `coinciden_con_not_run`, sin primer divergente;
resúmenes por vía: observación 2/2 (fuente doble), reglas
2/2 (real, consumo 16), agente_cápsula 2/2 (real), modelo
1/1 (doble, 1 inferencia, 335 tokens declarados =
bytes de resumen), lector_pantalla NOT_RUN. El informe
declara `not_run_es_pass:false` en todos los niveles.

## Medición de la regresión y AC3 ejecutado

Prueba permanente `recorrido_completo_punta_a_punta`
(`--nocapture`, perfil de test de esta máquina):

```
MEDICION recorrido_beg152 replay_pasos=6 conservados=3 originales=6 intentos=10 coste_sesion_ns=113697 coste_local=1 contexto_system2_bytes=335
```

(el coste de sesión en ns varía por corrida —113697 en la
corrida de la línea, 129252 en una repetición inmediata—;
el resto de cifras se reprodujo igual en cada corrida).
Fallo y
corrección **comprobados ejecutando**, no declarados:

- **Fallo**: plegar la secuencia mínima conservada con
  `replay(builtin_rules(), …)` emite `operation_timeout`
  para `s:export-animation` — la regresión reproduce.
- **Corrección 1 (regla mutada, patrón BEG-114)**: con la
  ventana de `reflex.operation_timeout` mutada a 5000 ms, el
  mismo replay (avance a 2000 ms) no emite candidato alguno:
  no hay veredicto guardado, la regla decide.
- **Corrección 2 (operación completada en ventana)**: al
  insertar `operation.completed@1000` correlacionado en la
  secuencia mínima, el replay con la regla incorporada
  tampoco emite — completar en ventana corrige la espera.

El replay completo de referencia se ejercita además con
`bash lab/105-sesion-fixture/verificar_beg105.sh` (abajo):
reproducción PASS, divergencia en seq 4, mutación semántica
BEG-114 y regresiones mínimas BEG-136 verificadas de punta a
punta sobre el fixture real.

## Verificación ejecutada (comandos exactos)

Con `TMPDIR=/dev/shm/beg152` y
`CARGO_TARGET_DIR=$PWD/target-beg152` (target fresco):

```
cargo test --locked --no-default-features --bin begira -- journey:: situation:: reflex:: decision:: system2:: capsule:: differential:: disagreement:: health::
# 114 passed; 0 failed (journey 4, situation 7, reflex 17,
# decision 25, system2 19, capsule 19, differential 7,
# disagreement 7, health 9); sin warnings de journey.rs
cargo test --locked --no-default-features --bin begira -- journey:: --nocapture
# 4 passed; línea MEDICION de arriba
cargo build --locked --no-default-features --bin begira
cargo test --locked --no-default-features --bin begira
# 780 passed; 0 failed (suite completa del binario)
node lab/042-puertas/run-puertas.mjs --nivel puro
# puro: estado=ok planificadas=53 ejecutadas=53 aprobadas=53
# fallidas=0 bloqueadas=0 (589 ms en la corrida atribuida)
node lab/042-puertas/run-puertas.mjs --comprobar-unidades
# selección, evaluación, ejecución y suite contractual
# cuadran por separado (con la entrada src/journey.rs en el mapa)
bash lab/105-sesion-fixture/verificar_beg105.sh
# BEG-105 OK: reproducción PASS (4 eventos), divergencia en
# seq 4, 4 rechazos previos, puerta pura verde, cruce AC3,
# mutación semántica BEG-114 y regresiones mínimas BEG-136
rustfmt --edition 2021 --check src/journey.rs
# exit 0
```

Los registros de corrida generados por la puerta pura
(`ultima-corrida.json`/`corridas.jsonl`) se restauraron tras
medir: no forman parte del cambio.

**NOT_RUN (no es PASS):** el nivel `integracion` de las
puertas (solo se ejecutó el puro mandatado), el perfil con
`wasm-analyzer`, el E2E con navegador del arnés BEG-105
(declarado NOT_RUN por el propio script), y las cuatro
capacidades reales de la tabla de arriba (puente WebMCP,
Jev, frame Wayland, lector de pantalla), además del agente
System 2 real: en este entorno solo corrieron sus dobles
etiquetados o, para System One local, el proveedor local
determinista de BEG-127.

## Veredicto por AC

- **AC1 (punta a punta con evidencia por paso y vía;
  NOT_RUN por vía)**: cumplido —
  `recorrido_completo_punta_a_punta` ejecuta los 6 pasos con
  el diferencial anidado (veredicto
  `coinciden_con_not_run`, lector NOT_RUN) y las 11
  capacidades declaradas (4 NOT_RUN reales, 3 dobles
  etiquetados, resto medido).
- **AC2 (System 2 solo con pendientes obligatorias; la
  explicación solo afirma lo respaldado)**: cumplido —
  pendientes = `[q-pendiente]` (la resuelta en local y la
  complementaria quedan fuera del prompt, verificado sobre
  el prompt real del doble); la parcial de BEG-139
  (`parcial_local_una_de_tres_no_resuelve_y_escala_acotado`)
  sigue verde en la conjunta; las 6 afirmaciones salen de
  artefactos y las
  4 no-capacidades van a `no_afirmado`.
- **AC3 (regresión reproducible con fallo y corrección
  ejecutados)**: cumplido — regresión mínima 3/6 conservada
  vía BEG-151/BEG-136 (`one_minimal:true`), fallo reproducido
  por replay, corrección por mutación de regla y por
  completed en ventana, ambas ejecutadas en la prueba; más
  el replay BEG-105/BEG-114 completo en verde.

## Límites declarados

- Sin captura nueva: las observaciones y la cápsula las
  construye el llamante; en las pruebas son un feed doble
  etiquetado y una cápsula de salud construida en proceso.
  Declarar real una vía con solo doble queda cerrado por
  `fuente` declarada por el llamante y propagada sin ascender.
- System One general por `P: DecisionProvider + Send + Sync`
  en la vía acotada; el recorrido exige un candidato aplicado
  (local o System 2) para formar el contraste del desacuerdo
  (`sin_contraste` declarado si no hay ninguno) y un
  `operation_timeout` correlacionado (`sin_deteccion` si la
  operación completa en ventana).
- La latencia del replay en el diferencial es la pared
  medida en este proceso truncada a ms (puede ser 0); la
  dimensión queda `null` por vía si no la declaran todos los
  intentos — el coste fino es el de la sesión en ns.
- El resultado verificado que cierra el desacuerdo describe
  el feed alimentado (sin completed correlacionado al vencer
  la ventana), no una verdad sobre NextDraw real: el puente
  real es NOT_RUN y la explicación no lo afirma.
- Sin red ni procesos externos; memoria acotada por las
  cotas de cada productor compuesto. Presupuesto de
  minimización declarado en la entrada (512 intentos en las
  pruebas; consumidos 10).
