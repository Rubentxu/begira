# BEG-125 — Verificación: latencia y coste extremo a extremo

Medición de la cadena real de sentido —ofrecer en `PressureQueue`
(BEG-031) → tomar → normalizar/correlacionar aplicando a
`Situation` (BEG-121) → entregar el delta serializado → `ack`— con
reloj monotónico (`Instant`) e histogramas de tamaño fijo (64 cubos
potencia-de-dos por etapa, sin muestras retenidas). Sin tocar
`serve.rs` ni el binario: la instrumentación nueva vive en
`src/pressure.rs` (`LatencyHistogram`, `SenseMeter`, `run_sense_chain`)
y el baseline se archiva desde `lab/042-puertas/medir-latencia.mjs`
con la huella de corrida de BEG-118. Sin push.

Qué se construyó:

- **Histograma acotado** (`LatencyHistogram`): 64 cubos `u64` fijos +
  muestras/total/máximo; la memoria no depende del número de
  muestras (probado: tamaño idéntico tras 100 000 registros). Los
  percentiles se publican como **cota superior del cubo** (error
  <2×, declarado en cada JSON con
  `"percentile":"bucket_upper_bound"`); media y máximo exactos.
  Por eso un p50 de cubo puede superar al máximo exacto observado
  cuando las muestras caen justo sobre una potencia de dos.
- **`SenseMeter` desactivable**: apagado, `record` y `timed` no
  leen el reloj, no toman el cerrojo y no asignan (una lectura
  atómica); el trabajo se ejecuta igual y su resultado se devuelve
  intacto. La cola conserva sus contadores BEG-031 siempre —no son
  la instrumentación nueva—; lo apagable es la medición por etapas
  añadida aquí (`queue_wait`, `normalize_apply`, `deliver`,
  `end_to_end`).
- **`run_sense_chain`**: conductor reutilizable de la cadena real
  sobre los componentes del producto, con dos ritmos
  (`Interleaved` con hueco del consumidor = reposo/trickle;
  `Burst` = ofrecer todo y drenar, con el desborde contado por la
  cola acotada). Informe de corrida con pérdidas, bytes de
  entrega, contadores de cola y de situación, e histogramas.
- **Baseline archivado**: `lab/042-puertas/informe-latencia.{json,md}`
  con huella sha256 de `pressure.rs`/`situation.rs`/
  `correlation.rs`/`Cargo.toml`/`Cargo.lock`/el propio script,
  CPU y RSS del proceso de medición, y la comparativa
  encendido/apagado. Reproducible con
  `node lab/042-puertas/medir-latencia.mjs`.
- Registro: fila en `RETENCIONES.md` (histogramas acotados) y
  entradas en `lab/042-puertas/mapa-impacto.json` (script en
  `ficheros`, informes en `fuera_cobertura`, sin lo cual
  `--comprobar-unidades` declaraba el hueco). Sin módulo nuevo:
  no cambia el inventario de adaptadores ni `docs/contratos.md`
  (`--check` en verde sin regenerar).

## Veredicto por criterio

| Criterio | Resultado | Evidencia |
|---|---|---|
| AC1 — Informe p50/p95/p99, CPU, RSS, pérdida y bytes | Cumple | `informe-latencia.md`: percentiles por etapa y extremo a extremo en reposo, carga y ráfaga; CPU 1,56 s y RSS 15028 KiB del proceso de medición; pérdida y bytes contados de cola y de entrega en cada corrida (tabla abajo) |
| AC2 — Baseline reproducible en reposo y carga | Cumple | El mismo script re-corre la medición (200 eventos trickle con hueco de 2 ms; 8000 en carga intercalada; 3000 en ráfaga) y archiva huella + entorno; dos corridas reales archivadas en el proceso (la segunda ya sin la espera espuria del drenado, corregida y declarada en el código) |
| AC3 — Instrumentación desactivable (apagada = coste cero y comportamiento idéntico, demostrado) | Cumple en lo estructural y en resultados; el muro encendido/apagado es ruidoso a esta escala (declarado) | `instrumentacion_apagada_no_deja_muestras_ni_cambia_resultado`: misma cadena (48 eventos) encendida y apagada produce la **misma proyección** (`SituationSnapshot` igual, contadores incluidos) y los mismos contadores de cola/aplicación/bytes; apagada deja 0 muestras en las 4 etapas y `timed` devuelve el resultado intacto. Estructural: apagado no hay `Instant`, ni cerrojo, ni asignación. Los muros del baseline (620,8 ms encendida / 445,6 ms apagada en la corrida archivada; 462,5/461,1 en la anterior) oscilan con la carga de la máquina y **no** se afirman como igualdad de coste |
| DoD1 — Evidencia atribuida; NOT_RUN ≠ PASS | Cumple | Comandos y recuentos abajo sobre este commit, con huella de corrida en el informe. No corrido (declarado, no PASS): perfil completo con wasmtime, medición del supervisor vivo (`serve --pty`, eso es BEG-031/`lab/031-presion`), hilos concurrentes |
| DoD2 — Pruebas proporcionales, regresiones, coste y límites | Cumple | 4 tests nuevos en `pressure::` (histograma, cadena reposo/carga, apagado, arnés de medición) + 15 previos de `pressure::` intactos; suite ligera completa en verde (abajo). Límites en el informe y aquí |
| DoD3 — Contrato público documentado; destino autorizado; sin push | Cumple | Contrato en la cabecera de la sección BEG-125 de `pressure.rs`, `RETENCIONES.md`, `mapa-impacto.json` e `informe-latencia.md`. `docs/contratos.md` sin regenerar (`--check` exit 0: no se toca tabhost/jsonwire/wit). Destino: rama local `fix/beg-125-latencia`, sin push |

## Tabla de mediciones (corrida archivada, huella `b996a1bc…`)

Perfil debug sin optimizar (`cargo test`), un solo hilo
productor/consumidor del arnés. Percentiles = cota superior de
cubo (<2×); media/máx exactos.

| Modo | Etapa | Muestras | p50 ms | p95 ms | p99 ms | Media ms | Máx ms |
|---|---|---|---|---|---|---|---|
| Reposo (200, hueco 2 ms) | queue_wait | 200 | 2,097 | 2,097 | 4,194 | 2,079 | 2,706 |
| Reposo | normalize_apply | 200 | 0,033 | 0,066 | 0,131 | 0,027 | 0,218 |
| Reposo | deliver | 200 | 0,033 | 0,066 | 0,131 | 0,029 | 0,074 |
| Reposo | **end_to_end** | 200 | **4,194** | **4,194** | **4,194** | **2,149** | **2,783** |
| Carga (8000) | queue_wait | 8000 | 0,002 | 0,002 | 0,004 | 0,001 | 0,031 |
| Carga | normalize_apply | 8000 | 0,016 | 0,033 | 0,033 | 0,012 | 0,146 |
| Carga | deliver | 8000 | 0,066 | 0,066 | 0,066 | 0,034 | 0,155 |
| Carga | **end_to_end** | 8000 | **0,066** | **0,131** | **0,131** | **0,055** | **0,225** |
| Ráfaga (3000) | queue_wait | 256 | 33,554 | 33,554 | 33,554 | 22,225 | 25,085 |
| Ráfaga | normalize_apply | 256 | 0,016 | 0,016 | 0,066 | 0,011 | 0,105 |
| Ráfaga | deliver | 256 | 0,016 | 0,033 | 0,033 | 0,016 | 0,047 |
| Ráfaga | **end_to_end** | 256 | **33,554** | **33,554** | **33,554** | **22,261** | **25,195** |

Pérdida y bytes: reposo 0 perdidos (800 bytes ofrecidos a la cola,
139 166 de entrega); carga 0 perdidos (32 000 / 5 658 874); ráfaga
2744 eventos perdidos contados (10 976 bytes; aplicados 256 = la
capacidad `MAX_PENDING`, máximo pendiente 256) e identidad de
bytes de la cola cerrada tras drenar
(`offered = delivered + dropped`). CPU del proceso de medición
1,56 s (156 ticks / 100 Hz); RSS 15 028 KiB. Encendido/apagado
(8000 eventos): 8000 aplicados en ambos, 0 muestras apagado;
muros 620,8 / 445,6 ms (ruidosos bajo carga compartida, ver AC3).

Lectura honesta frente a las hipótesis del paquete: el p95 de
carga intercalada (0,131 ms de cubo; media exacta 0,055 ms) está
muy por debajo de los 10 ms hipotetizados para reglas simples, y
la espera domina solo cuando el consumidor se retrasa (reposo:
hueco impuesto de 2 ms → media 2,149 ms; ráfaga: espera de cola
media 22,2 ms por el drenado en serie de 256 entregas). Las
«reducciones 90 %/80 %» no tienen par antes/después que medir en
esta tarea: no se afirman; quedan como objetivos contra este
baseline cuando exista el cambio que las produzca.

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm/b125tmp`, `CARGO_TARGET_DIR` al `target`
del worktree, perfil ligero `--no-default-features --locked`
(salvo el script del lab, que fija su propio entorno).

```
cargo test --locked --no-default-features --bin begira -- pressure::   # 19 passed; 0 failed (15 previos + 4 nuevos)
cargo test --locked --no-default-features                              # bin 541 passed; integración 200 passed en 30 suites; 0 failed
node lab/042-puertas/medir-latencia.mjs                                # baseline archivado (reposo 200 / carga 8000 / ráfaga 3000)
node lab/042-puertas/run-puertas.mjs --comprobar-unidades              # exit 0 (tras registrar los 3 ficheros nuevos en el mapa)
node lab/042-puertas/run-puertas.mjs --informe /tmp/b125-puertas.json  # puro 53/53 ok, integración ok, exit 0
node lab/042-puertas/generar-contratos.mjs --check                     # contratos.md al día, sin regenerar (exit 0)
```

## Límites declarados

- Perfil debug sin optimizar: los absolutos no son los del binario
  de distribución (mismo criterio que BEG-031).
- Un solo hilo en el arnés: la contención real lector/consumidor
  del supervisor (`serve --pty`) existe pero no se midió aquí; su
  coste marginal en reposo sigue siendo el de
  `lab/031-presion/` (cero modelo, cero entregas).
- Percentiles como cota de cubo potencia-de-dos: basta para
  comparar órdenes de magnitud y detectar dominancias por etapa;
  no para afirmar el objetivo de 10 ms con precisión de µs.
- La comparativa de muro encendido/apagado es ruidosa en máquina
  compartida; la garantía AC3 se apoya en lo estructural (sin
  reloj/cerrojo/asignación apagado) y en la identidad de resultados
  probada, no en el cronómetro.
- Eventos del arnés `observed`/`situation.feed` con 128 entidades
  cíclicas: otros niveles/bases reutilizan la misma frontera de
  ontology, pero su coste no se midió por separado.
