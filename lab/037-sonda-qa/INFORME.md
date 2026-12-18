# BEG-037 — Informe: sonda QA en una copia WASM propia (ensayo aislado)

**Veredicto: DESCARTAR la adopción en producción.** Whamm es incompatible
con nuestro módulo en sus tres vías útiles (evidencia abajo, con errores
reales). Wirm sí puede instrumentar la copia sin añadir imports y la
señal es legible, pero lo que mide —conteos de llamadas internas sin
nombres ni semántica— no añade ninguna decisión posible frente a lo que
ya dan el productor cooperativo `begira.clipping/1` y los límites
host-side de wasmtime (fuel, epoch, memoria) que Begira ya aplica. El
coste no es de ejecución (+3–5 % de fuel) sino de dependencia, fragilidad
ante recompilaciones del guest y una segunda superficie que validar.

Este directorio es el ensayo completo y reproducible: `scripts/ensayo.sh`
lo ejecuta de principio a fin y deja huellas, salidas comparadas, logs de
error y mediciones en `out/`. Nada aquí toca `src/` ni el artefacto
distribuido; todo vive en `lab/` y las herramientas se instalaron con
`cargo install --root $PWD/.lab-tools` (fuera del commit, ver `.gitignore`).

## Objeto y método

- Artefacto de laboratorio (autorizado, propio): el guest de recorte
  `tests/fixtures/wasm/clipping.wasm` (52 419 bytes, módulo core
  `wasm32-unknown-unknown`, **0 imports**, exports `clip_contract_version`,
  `clip_alloc`, `clip_analyze`, `memory`; la lógica es la misma
  `src/clipping.rs` que corre en nativo — tenemos fuentes, y eso importa
  para la recomendación final).
- La copia se prepara **antes de instanciar** (reescritura binaria sobre
  el `.wasm`, nunca sobre el distribuido) y se ejecuta con un runner
  wasmtime mínimo de laboratorio (`runner/`, instancia fresca por
  repetición, mismo handshake de contrato que el host real).
- Casos (`cases/`): recorte confirmado, sin recorte, hueco relevante,
  falta de fuente, lote inválido y lote grande (4096 entradas, el tope
  `MAX_ENTRIES` de la regla).

## Huellas (sha256) y equivalencia

| Artefacto | sha256 | Bytes |
| --- | --- | --- |
| Original `tests/fixtures/wasm/clipping.wasm` | `70f9b445…51f246` | 52419 |
| Copia Wirm (contador de `call`) | `5f0e81d2…cd87e` | 51765 |
| Copia Whamm sonda vacía | `acc29abb…2ac5cfb` | 49823 |
| Copia Whamm imported (`--no-report`) | `488fc84d…425c990c` | 61420 |
| Monitor Whamm wei (`mon.wasm`) | `7c827044…01bd` | 1818 |

(Huellas completas en `out/resultados.txt`, sección 8.)

- **Equivalencia**: en los 6 casos, la salida TSV de la copia Wirm y de
  la copia Whamm-vacía es **idéntica byte a byte** a la del original
  (`out/salida-*.txt`, `cmp` limpio en `scripts/ensayo.sh` §5).
- **Original intacto**: sha256 antes = después de todo el ensayo
  (`70f9b445…51f246` en ambos extremos, §8). El ensayo solo lee el
  artefacto; las copias nacen en `out/`.

## Vía Whamm 2.0.1: incompatibilidad concreta (AC1)

Whamm se instaló en `.lab-tools/` (23 MB, compila en ~3,5 min). Sobre
nuestro módulo core sin `main`/`start`, las tres vías de reescritura
fallan o degradan, con estos errores **reales** (logs en `out/*.log`):

1. **Variables de reporte** (la única forma de volcar contadores en
   modo reescritura) — comando: `whamm instr --script probes/calls-report.mm --app tests/fixtures/wasm/clipping.wasm`:
   ```
   thread 'main' panicked at whamm-2.0.1/src/emitter/rewriting/visiting_emitter.rs:1435:17:
   not implemented: Your target Wasm has no main or start function...we do not support report variables in this scenario.
   ```
   Exit 101. El guest exporta `clip_*` y no tiene `main` ni sección
   start donde Whamm vuelca el reporte. Añadírselos sería modificar el
   artefacto, fuera de alcance.
2. **Link merged** (`-l merged`, fusionar la librería core en la copia):
   ```
   panicked at whamm-2.0.1/src/lang_features/libraries/actions.rs:37:13:
   not implemented: Have not implemented support for merging core library code.
   ```
   Exit 101: la estrategia que evitaría imports nuevos no está implementada.
3. **Link imported + `--no-report`**: genera copia (61 420 bytes), pero
   añade **16 imports `whamm_core.*`** (`mem_alloc`, `memory`, `puts`,
   `put*`…). Consecuencias: (a) el host Begira la rechaza **antes de
   instanciar** (`ImportDenied`, superficie vacía en `src/wasmrules.rs:395`);
   (b) instanciarla exige enlazar `whamm_core.wasm` (290 170 bytes,
   sha256 `4807ecae…f7bfab7`, **10 imports WASI** preview1) que el host
   a propósito no enlaza; y (c) con `--no-report` el contador nunca se
   vuelca: no queda ninguna vía de lectura (sin exports nuevos, sin
   flush). Señal efectiva: **ninguna**.
4. **Modo wei** (`--wei`): genera `mon.wasm` (1818 bytes) para el motor
   **Wizard** (según el propio `demo/README.md` de Whamm: «must be on
   wizard since it depends on the engine puts host function»). Nuestro
   host es wasmtime; el monitor wei no es ejecutable ahí.

Conclusión Whamm: sin `main/start` no hay reporte; sin merged no hay
copia autocontenida con contadores; imported rompe el contrato de
superficie vacía. No se simula instrumentación: estos son los errores.

## Vía Wirm 6.0.0: copia viable, señal real pero sin significado

`wirm` 6.0.0 **no tiene binario** (`cargo install wirm` →
`error: there is nothing to install… because it has no binaries`): es
una librería de transformación. El laboratorio la usa vía API
(`wirm-instr/`): parsea el módulo core, añade un global mutable exportado
`lab037_calls` (i32, init 0) y antes de cada opcode `call` inyecta
`global.get; i32.const 1; i32.add; global.set`. Whamm 2.0.1 a su vez
embebe wirm 5.2.1, así que esta vía ejercita el mismo motor de
reescritura sin la capa de sondas de Whamm.

Resultado: copia de 51 765 bytes con **0 imports** (supera el chequeo de
superficie del host), 321 sitios de llamada instrumentados, salidas
idénticas (arriba) y contador legible por el host tras cada ejecución:

| Caso | `lab037_calls` |
| --- | --- |
| recorte (`ev-037-recorte`) | 219 |
| sin-recorte | 213 |
| hueco relevante | 215 |
| falta de fuente | 222 |
| lote inválido | 171 |
| grande (4096 entradas) | 308 757 |

Qué es esta señal y qué no es:

- Es el **número total de `call` dinámicos** ejecutados, incluidos los
  internos de std/`BTreeMap`/parseo. Un lote **inválido** (sin veredicto,
  línea `X`) suma 171: el contador no distingue ni correlaciona con el
  veredicto. No se puede inferir recorte, salud ni causa de nada desde
  ese número; sin trabajo adicional por-función daría índices opacos
  (y la re-encode de Wirm no conserva la name section —la copia pesa
  menos pese a añadir ~1284 instrucciones—, así que ni siquiera el
  índice sería traducible a nombre desde la copia misma).
- Es **auto-reportada por el guest**: el global lo escribe el propio
  módulo. En laboratorio (instrumentador propio y de confianza) el
  valor es honesto; como señal de producción sobre reglas de terceros
  sería trivialmente falsificable por el módulo. El fuel/epoch/límite
  de memoria del host ya existente son host-enforced y no adulterables:
  para coste y abuso, la copia no mejora nada.
- El contador es i32 y desborda en silencio a gran escala.

## Coste medido (copia Wirm vs original)

| Magnitud | Original | Copia Wirm | Δ |
| --- | --- | --- | --- |
| Tamaño | 52419 B | 51765 B | −654 B (re-encode sin name section*) |
| Compilación módulo | ~22 ms | ~21 ms | ≈ |
| Tiempo medio, lote grande | 5,62 ms | 5,83 ms | +3,7 % |
| Fuel, lote grande | 37 550 353 | 38 785 381 | +3,3 % |
| Fuel, caso pequeño | 19 627 | 20 503 | +4,5 % |
| Memoria tras ejecutar | 1 769 472 B | 1 769 472 B | 0 |
| Imports | 0 | 0 | 0 |

*Inferido del tamaño (añade instrucciones y aun así pesa menos).
Fuentes: `out/resultados.txt` §7 y corridas de 30 repeticiones. Los
tiempos de µs en casos pequeños son ruidosos; el fuel (determinista) es
la métrica fiable: **+3–5 % de CPU, 0 memoria extra**. La copia Whamm
vacía cuesta lo mismo que el original en fuel (19 628 vs 19 627) y
tampoco aporta señal: es el suelo de la reescritura.

## Permisos efectivos y caso adverso (qué NO puede hacer la copia)

Para el revisor independiente, con wasmtime como motor y el host de
Begira (`src/wasmrules.rs`) como referencia:

- **La copia no gana ningún permiso**: instrumentar no añade imports
  (Wirm) ni los necesita; enlazarla en el host real seguiría exigiendo
  superficie vacía — la copia Whamm-imported muere en `ImportDenied`
  antes de instanciar (`src/wasmrules.rs:395-396`), y la copia Wirm
  pasaría ese chequeo pero el host no conoce ni lee el global
  `lab037_calls`: la señal sería invisible en producción tal cual.
- **La copia no puede observar al host ni a otras instancias**: el
  global vive en la memoria de la instancia del guest; el host solo lo
  lee si el código del host lo pide explícitamente tras la llamada.
  Nada de esto atraviesa el límite de instancia que ya protege la
  sesión (instancia fresca por ejecución, sin estado compartido).
- **La copia no puede acotar**: sigue necesitando exactamente los
  mismos límites host-side (fuel, deadline de epoch, `ResourceLimiter`)
  porque un contador no frena nada. Un guest adversario con contadores
  puede además escribir valores arbitrarios en su propio global:
  la «señal» de un módulo no confiable es testimonio del interesado.
- **La copia no sustituye al distribuido**: es un artefacto derivado
  con huella distinta; cualquier conclusión vale para la copia
  identificada por sha256, no para el `.wasm` que se distribuye (que
  permanece intacto, §huellas). Recompilar el guest invalida la copia:
  habría que re-instrumentar y re-verificar equivalencia por build.

## Frente al productor cooperativo `begira.clipping/1`

El productor cooperativo (misma fuente `src/clipping.rs` compilada al
guest) ya emite por objeto un veredicto tipado y acotado —
`recorte_confirmado` / `sin_recorte` / `no_afirmable` con razón cerrada
(`hueco_relevante`, `falta_fuente`, `escala_distinta`), unidades cuando
afirma, revisión de regla e identidad de evidencia — sin exponer texto
ni anchos. Eso es exactamente la señal con significado de negocio que
un agente puede consumir.

La instrumentación añadiría, como máximo, perfiles de ejecución
(conteos por función, nº de llamadas, caminos). Medido lo medible:

- **Señal adicional real obtenida**: un escalar de actividad total
  (171…308 757 según tamaño/camino) y, potencialmente, conteos
  por-función con más instrumentación. Ninguno discrimina el veredicto
  (inválido=171 ≈ recorte=219) ni explica un fallo mejor que la razón
  tipada que ya existe.
- **Coste real**: +3–5 % fuel en ejecución (aceptable en sí), pero
  dependencia nueva (wirm como librería de reescritura en el camino de
  QA), re-verificación de equivalencia por cada recompilación del
  guest, y riesgo de tratar índices de función como si fueran nombres.
- **Frente a recurso/tiempo**, el host ya mide con autoridad (fuel,
  epoch, memoria) sin cooperación del módulo ni coste de reescritura.

## Alternativas evaluadas

- **`wasm-opt` (Binaryen)**: presente vía shims de asdf en el host,
  pero no invocable desde este worktree sin versión fijada
  (`No version is set for command wasm-opt`, exit 126; no se fijó
  versión por estar fuera del alcance del ensayo). En cualquier caso
  optimiza/reescribe, no cuenta: señal adicional cero.
- **Whamm wei + Wizard**: motor distinto del host (wasmtime); adoptar
  supondría un segundo runtime solo para observar. Descartado.
- **Contadores vía Wirm por-función**: técnicamente posibles (N
  globales), pero multiplican el tamaño de la reescritura y entregan
  índices sin nombres; el problema semántico, no el mecánico, es el
  que bloquea.

## Recomendación

**Descartar** la sonda en copia como mecanismo de producción o de QA
recurrente, y **conservar este laboratorio** (`scripts/ensayo.sh`,
`wirm-instr/`, `runner/`, casos y huellas) como procedimiento de
diagnóstico forense puntual. La condición que reabriría la decisión
sería un guest **sin fuentes disponibles** cuyo comportamiento hubiera
que distinguir por caminos de ejecución y donde el productor no pudiera
cooperar; incluso ahí, la primera señal a pedir sería host-side (fuel
por llamada, límites), y el contador guest-side solo como fingerprint
de «qué camino se tomó», nunca como evidencia de negocio. Con fuentes
propias (nuestro caso: la regla es este mismo repo) la instrumentación
no compra información que no dé ya leer el código.

## Reproducción

```sh
sh lab/037-sonda-qa/scripts/ensayo.sh   # huellas, copias, equivalencia, coste
CARGO_TARGET_DIR=$PWD/target cargo test # el crate sigue en verde
```

Ambos se ejecutaron en la sesión del ensayo: salidas en
`out/resultados.txt`; original intacto (sha256 idéntico antes/después);
`cargo test` del crate principal sin cambios (este ensayo no toca
`src/` ni `Cargo.toml`).

## Adenda BEG-070: paridad visible contra la colección única

Hueco de partida (reproducido antes del cambio): la matriz de la
regla vivía como literales separados en `src/clipping.rs`,
`worker.js` y `run-node.mjs`, y ningún chequeo leía la copia del
Worker — un byte distinto en una copia temporal de `worker.js`
pasaba sin nombre. Además, la equivalencia de este laboratorio
comparaba copia contra original y solo anotaba «DIFIEREN» en el log
sin salir con error.

Mecanismo desde BEG-070 (sin instrumentar el artefacto distribuido):

- Una colección versionada única, `demo/clipping/casos-v1.txt`
  (23 casos: los 18 base, `falsa_correlacion_a/b`, `invalido_unidad`
  y los límites de escala `escala_max_exacta` de 4096 entradas y
  `escala_sobre_max` de 4097), alimenta prueba nativa, oráculo
  wasmtime, Worker, Node y este laboratorio. Ninguna superficie
  mantiene literales de casos.
- La sección 5 del ensayo contrasta cada artefacto (original,
  copia Wirm, copia Whamm-vacía) de forma independiente contra el
  `ESPERADO` de la colección — ninguna copia contra la salida de
  otra — y toda divergencia (o fallo del runner) nombra
  `caso <nombre> copia <copia>`, se acumula y termina en exit 1.
- La sección 5b es el control alterado: 1 byte (`px`→`pt`) en una
  copia temporal del esperado de `justo_sobre` debe detectarse;
  si no, el ensayo falla nombrando el caso. El mismo control puede
  forzarse fuera con `ENSAYO_CASOS=<copia temporal de la colección
  alterada en 1 byte>`.
- La sección 5c y la 8 registran en `out/huellas.txt` los sha256 de
  la colección, de cada WIRE/ESPERADO extraído, de los artefactos
  (original y copias) y de los binarios de laboratorio utilizados
  en cada corrida.

`cases/` se conserva como fixture histórico de coste/contador
(secciones 6–7); la fuente de paridad es la colección. La evidencia
de la corrida de BEG-070 queda en `out/resultados.txt` y
`out/huellas.txt` de esta rama.
