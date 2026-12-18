# BEG-123 — Verificación: evidencia selectiva (flight recorder)

Base `20a2648`, rama `fix/beg-123-evidencia`, commit `5f01fe7`.
Sin push y sin tocar `begira-home`.

Qué se construyó (`src/evidence.rs`, sobre la ventana de BEG-005
sin sustituirla): `FlightRecorder`, una composición selectiva
del búfer circular existente —no un almacén paralelo—:

- **Por ámbito**: cada `ScopeId` declarado tiene su propia
  `EvidenceWindow` (mismas cotas de bytes/edad y mismos
  contadores `dropped_*`); la carga de un ámbito nunca desaloja
  la historia de otro. El ámbito se deriva de los ejes de la
  identidad observada (`ScopeId::from_subject_parts`: aplicación/
  ventana/pid/generación, en el orden de `SubjectKey` de
  BEG-120/BEG-121) o de un nombre validado de subsistema.
- **Contexto de anomalía**: al ofrecer `anomaly=true` se congela
  una copia (`AnomalyContext`, como una `Mark`) con los últimos
  hechos retenidos del ámbito y el hecho anómalo, y se capturan
  los posteriores hasta reunir la cuota o vencer la ventana
  posterior. Quien produce declara la revisión de la situación
  (`anchor_revision`, leída de `Situation::revision()` de
  BEG-121): el recorder la guarda en el contexto y no la avanza
  ni la interpreta — la retención queda anclada a revisión e
  identidad, sin segundo almacén.
- **Muestreo adaptativo**: lo rutinario se conserva 1 de cada
  `sample_every`; desde el 50 % de ocupación de bytes del ámbito
  la tasa se ×4 y desde el 75 % ×16 (tope 1/1024), decidido por
  contador determinista. Anomalías y contexto posterior nunca
  se muestrean.
- **Contrapresión**: desde el umbral configurado (def. 900‰) lo
  rutinario se rechaza declarado en vez de desalojar historia
  retenida; anomalía y posterior la ignoran y solo rotan por la
  vía normal de la ventana, contada en sus `dropped_*`.
- **Revocación** (BEG-119): `revoke()` detiene toda captura,
  cierra la posterior abierta y cada oferta posterior falla
  cerrado `CaptureRevoked` contando `revoked_offers`.
- **Exportación**: el único camino es `export_anomaly_summary`,
  que exige el fragmento `marcas` ya aprobado del catálogo de
  hallazgos (`Fragment::Marcas`, BEG-119) —comprobado antes que
  la existencia— y entrega solo el resumen sin hechos, el mismo
  perímetro que `summarize_marks`. No se abre canal nuevo.
- **Ancla `screen.rs` declarada fuera**: su rejilla ya es
  intrínsecamente acotada (BEG-109: `cols`×`rows` con clamp y
  CSI a 64 bytes contada); volcar texto libre de pantalla en la
  evidencia rompería la regla «solo metadatos» del módulo (la
  pantalla viaja por su fragmento aprobado `pantalla`). No se
  forzó el ancla.
- Registrado en `RETENCIONES.md` (filas de ámbitos y contextos,
  contadores nuevos; los `dropped_*` previos no cambian).
  `docs/contratos.md` no requirió regeneración (`--check` en
  verde: no se tocaron `tabhost.rs`/`jsonwire.rs`/`wit/`).
  Sin fichero nuevo en `src/`: `src/evidence.rs` ya tenía su
  entrada en `lab/042-puertas/mapa-impacto.json`.

## Veredicto por criterio

| Criterio | Resultado | Evidencia |
|---|---|---|
| AC1 (carga sostenida mantiene límite de bytes y edad) | Cumple | `carga_sostenida_mantiene_bytes_y_edad_por_ambito`: 100 ofertas con reloj avanzando, `bytes ≤ 310` tras cada una, edad de lo retenido < ventana, rotación y muestreo contados; el ámbito B conserva su hecho hasta su propia expiración por edad (1) |
| AC2 (pérdida declarada) | Cumple | `perdida_declarada_contrapresion_expiracion_y_expulsion` + `muestreo_adaptativo_conserva_anomalias_y_cuenta_la_perdida`: contabilidad cerrada `offered == recorded + sampled_out + backpressured` por ámbito en toda la batería; contrapresión sin desalojo (`dropped_facts=0` con 2 rechazos), posterior vencido incompleto declarado, expulsión de contextos `dropped_anomalies=8` de 40 |
| AC3 (revocación detiene la captura) | Cumple | `revocacion_detiene_la_captura`: tras `revoke()` lo rutinario y la anomalía fallan `CaptureRevoked` (2 intentos contados), `fact_count` intacto, contexto previo conservado con `post_closed=true`; segunda revocación devuelve `false` |
| AC4 (exportación requiere aprobación existente) | Cumple | `exportacion_requiere_marcas_aprobado_y_ancla_a_revision`: sin fragmentos o solo `hechos` → `ExportNotApproved` (también para id inexistente: no se aprende existencia); con `parse_fragment_list("marcas")` → resumen con `anchor_revision` de la situación real y ámbito `app-a/win-1/4242/777`, sin el detalle centinela en el JSON |
| DoD1 (evidencia a revisión/entorno; NOT_RUN ≠ PASS) | Cumple en el presupuesto fijado | Corrida conjunta sobre `5f01fe7` con target fresco propio (ningún filtro dio 0): abajo. No corrido (declarado, no PASS): perfil completo con wasmtime, suite de integración completa |
| DoD2 (pruebas proporcionales; coste y límites) | Cumple | 7 tests nuevos `evidence::` (26/26 en el módulo) + vecinos 82/82 en conjunta + puerta pura 53/53 + `--comprobar-unidades` y contratos `--check` en verde. Límites abajo |
| DoD3 (contrato documentado; destino; sin push) | Cumple | Contrato en la cabecera de `evidence.rs`, filas y contadores en `RETENCIONES.md`. Destino: rama local `fix/beg-123-evidencia`, sin push |

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm/b123tmp` (`/tmp` al 100%) y
`CARGO_TARGET_DIR=$PWD/target-b123` (target fresco propio,
retirado tras las corridas; ningún filtro dio 0 tests).
Perfil ligero `--no-default-features` en las corridas Rust.

```
cargo test --locked --no-default-features --bin begira -- evidence:: garantias:: situation:: findings:: correlation::  # 82 passed; 0 failed
node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro        # puro: estado=ok 53/53 aprobadas, 0 fallidas, 0 bloqueadas
node lab/042-puertas/run-puertas.mjs --comprobar-unidades               # selección, evaluación y ejecución cuadran por separado
node lab/042-puertas/generar-contratos.mjs --check                      # contratos.md al día (sin regenerar, exit 0)
```

Recuentos: `evidence::` 26 (7 nuevos de BEG-123:
`carga_sostenida_mantiene_bytes_y_edad_por_ambito`,
`muestreo_adaptativo_conserva_anomalias_y_cuenta_la_perdida`,
`contexto_previo_y_posterior_a_la_anomalia`,
`perdida_declarada_contrapresion_expiracion_y_expulsion`,
`revocacion_detiene_la_captura`,
`ambitos_acotados_y_ofertas_invalidas_declaradas`,
`exportacion_requiere_marcas_aprobado_y_ancla_a_revision`);
conjunta con vecinos 82 (evidence 26 + correlation 30 +
findings 11 + garantias 8 + situation 7). Dos escenarios de
prueba se corrigieron contra el comportamiento real antes de
cerrar (la contrapresión solo se alcanza tras el muestreo ×4
del tramo 500‰; `boom` cuesta 53 bytes y desaloja uno por
anomalía): los valores finales son los contados por la ventana.

Warnings de la compilación de tests: 4 preexistentes en
ficheros no tocados (`pipelinek.rs`, `jsonwire.rs`,
`tabhost.rs`); ninguno en `evidence.rs`. El diff es solo de
inserciones en `src/evidence.rs` (rustfmt aplicado al código
nuevo; los hunks de formato preexistentes del fichero quedaron
como estaban).

## Límites declarados

- **Sin consumidor de producto cableado todavía**: `serve`,
  MCP y CLI no instancian `FlightRecorder` aún; es superficie
  de módulo ejercitada por tests unitarios, igual que la
  situación en BEG-121. Cablearla a un adaptador real (y
  decidir qué hechos se ofrecen como anomalía) queda para la
  capa de sentido que la consuma.
- **Ancla declarada, no verificada contra el almacén**: el
  recorder no posee la `Situation`; `anchor_revision` y el
  ámbito llegan del productor (en el test, de una situación y
  una clave de sujeto reales). Nada impide a un productor
  interno declarar una revisión que no sea la vigente: es la
  misma confianza que ya fija los `kind` de los hechos.
- **Total simultáneo por ámbito**: la cota declarada es por
  ventana de ámbito; con 16 ámbitos a la ventana por defecto
  el techo conjunto es 16 × 65 536 B en hechos más 32 × 129
  hechos copiados de contexto (declarado en `RETENCIONES.md`).
- **Muestreo determinista**: el 1-de-N por contador es
  reproducible y auditable, pero un productor periódico puede
  aparecer sistemáticamente en fase o fuera de ella.
- El contexto posterior se copia a **todos** los contextos
  abiertos del mismo ámbito (fan-out acotado por
  `MAX_ANOMALIES`); ámbitos distintos no se mezclan.
- Presupuesto acotado: binario ligero + módulo y vecinos +
  puerta pura completa + comprobar-unidades + contratos. No
  se corrieron el perfil completo (wasmtime) ni la suite de
  integración completa; el cambio no toca esa superficie y
  `garantias::` pasó en la conjunta. La puerta pura corrió
  con binario presente del target compartido del entorno.


