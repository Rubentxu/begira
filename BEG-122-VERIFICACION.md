# BEG-122 — Verificación: salud y errores de la aplicación activa

Base `20a2648`, rama `fix/beg-122-salud`, commit `a38528f`.
Sin push y sin tocar `begira-home`.

Qué se construyó (`src/health.rs`, módulo nuevo de proyección
—ningún colector nuevo— sobre los productores existentes):

- **Unificación por factores**: `process` (identidad BEG-120,
  vivencia y PSI cpu/memoria/io por recurso con incrementos,
  presión siempre **del grupo**, nunca atribuida sola a la
  aplicación), `pressure` (libro de cola BEG-031: pendiente,
  en vuelo, descartes y época de resincronización), `traces`
  (copias saneadas BEG-029: conteos por traza y `dropped_*`
  de la ingesta) y `obi` (contexto opcional BEG-030: objetivo,
  base del productor, disponibilidad monotónica, edad).
  Cada factor presente lleva nivel `observed` y su `BasisRef`
  registrada (`health.process_psi`, `health.queue_pressure`,
  `health.trace_spans`, `health.obi_counters` en
  `ontology.rs`); cada ausente sale `absent` con motivo
  cerrado y base ausente, nunca con datos inventados.
- **Proyección sobre la situación (BEG-121)**: cada
  explicación construye una `Situation` efímera (sin estado
  entre consultas) declarando las cuatro fuentes; los
  factores ausentes se declaran perdidos en la cobertura.
  Con identidad verificable entran la entidad de la
  aplicación (`health.application`), una por factor presente
  (`health.facet`), una por error atribuido (`health.error`)
  y relaciones `health.attributed_to` error→aplicación
  (nivel `deduced`, base `health.attribution`). Sin ventana
  —el caso de `serve` hoy— la proyección se declara
  `identity_unverifiable:window_id` y no entra ningún evento:
  los factores siguen explicados y la atribución se declara
  aparte. El snapshot (revisión, vigencia, cobertura,
  contadores) viaja en la respuesta.
- **Errores y atribución**: señal deducida
  (`health.error_signal`) = segmento exacto `error` en el
  nombre conservado de la operación; el `status` OTLP no se
  conserva en la ingesta BEG-029 (se descarta contado) y
  jamás se presenta como observado. Atribución solo por
  identidad explícita: enlace de dominio
  `begira.instance`+`begira.operation` o `service.name` igual
  a la aplicación de la identidad BEG-120. Sin correspondencia
  queda en `unattributed_errors` con su trace ID, declarado y
  sin fusionar.
- **Endpoint** `GET /v1/health` (`protocol.rs` `Route::Health`,
  `serve.rs`): toma la observación del proceso bajo demanda
  (como `/process`), la foto de la cola, las copias acotadas
  de las trazas (los accesores `obi_config`/`obi_counters` de
  `otlp.rs` solo exponen lo ya almacenado) y proyecta. La
  identidad de sesión conoce proceso y ejecutable (la
  aplicación se declara desde el `exe` capturado BEG-120),
  pero ninguna ventana consentida: se declara, no se rellena.
- Registrado en `src/main.rs` (`mod health` + ayuda),
  fila `health` en `ADAPTER_INVENTORY` (41 módulos,
  `absent_declared` justificado; el sobre es `begira-health/1`
  propio), fila en `RETENCIONES.md` y entrada `src/health.rs`
  en `lab/042-puertas/mapa-impacto.json`.

## Veredicto por criterio

| Criterio | Resultado | Evidencia |
|---|---|---|
| AC1 (demo con aplicación propia que emite error no visible) | Cumple | Integración `error_no_visible_atribuido_por_v1_health`: aplicación propia bajo `serve --pty` (`sh` que imprime `pantalla-ok`) visible en `/screen` sin el error; su telemetría emite el tramo `error-oculto` por el productor OTLP separado y `/v1/health` lo atribuye. Unitario `error_oculto_atribuido_por_identidad_y_trace_sin_secretos` reproduce el mismo payload sobre `TraceStore` |
| AC2 (atribución por identidad y trace ID cuando existe) | Cumple | Por servicio = aplicación de la identidad BEG-120 (`service_identity`, con entidad+relación en la situación y 0 rechazos en ese test); por dominio (`domain_link` con `ext-1`/`op-1` aunque el servicio difiera, unitario e integración); negativo `error_de_otro_servicio_queda_no_atribuido`: sin correspondencia queda no atribuido con su trace ID y ninguna relación |
| AC3 (ausencia de productor explícita) | Cumple | `ausencia_de_productores_es_explicita`: los 4 factores ausentes con motivo y cobertura `missing` en la situación, 0 entidades; OBI `obi_ausente_declarado_y_presente_verificado` (`unknown_no_sample` sin muestra; presente solo con entrega reciente verificada); integración: OBI `not_configured` sin `--obi-service`, y PSI por recurso en `psi_parcial_declara_recurso_ausente` |
| AC4 (sin contenido de red ni secretos) | Cumple | Los payloads llevan `Bearer …`, `db.statement` y `status.message` secretos: ni el unitario ni la integración los encuentran en la salud ni en la pantalla; la salida declara `network_content_captured:false`, `secrets_captured:false`, `otlp_status_retained:false`, `obi_probed:false` y solo lleva ids, nombres saneados, duraciones y conteos `dropped_*`. El módulo no abre red ni lee: consume instantáneas ya saneadas |
| DoD1 (evidencia atribuida a revisión y entorno; NOT_RUN ≠ PASS) | Cumple en el presupuesto fijado | Comandos y recuentos abajo, sobre `a38528f`. No corrido (declarado, no PASS): perfil completo con wasmtime, suite de integración completa y `extension/` |
| DoD2 (pruebas proporcionales y regresiones; coste y límites) | Cumple | 8/8 `health::` nuevos + 11/11 `ontology::` + 7/7 `situation::` + 25/25 `process::` + 15/15 `pressure::` + 7/7 `obi::` + 29/29 `otlp::` (102 en total por filtro) + integración `health_explain` 1/1, `otlp_traces` 4/4, `obi_traces` 4/4, `process_observe` 5/5, `pressure_beg031` 5/5, `domain_correlation` 2/2 (21) + puerta pura 53/53 + `--comprobar-unidades` en verde. Límites abajo |
| DoD3 (contrato público documentado; destino autorizado; sin push implícito) | Cumple | Contrato nuevo documentado en la cabecera de `health.rs`, bases e inventario en `ontology.rs`, `RETENCIONES.md`, mapa de impacto, ruta en `protocol.rs`, handler en `serve.rs` y ayuda en `main.rs`. `docs/contratos.md` no requiere regeneración: `--check` en verde sin tocar `tabhost.rs`/`jsonwire.rs`/`wit/`. Destino: rama local `fix/beg-122-salud`, sin push |

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm` y
`CARGO_TARGET_DIR=$PWD/target-b122` (target fresco propio,
retirado antes del commit; con él, ningún filtro dio 0 tests).
Perfil ligero `--no-default-features` en las corridas Rust.

```
cargo test --locked --no-default-features --bin begira -- health::     # 8 passed; 0 failed
cargo test --locked --no-default-features --bin begira -- ontology::   # 11 passed; 0 failed
cargo test --locked --no-default-features --bin begira -- situation::  # 7 passed; 0 failed
cargo test --locked --no-default-features --bin begira -- process::    # 25 passed; 0 failed
cargo test --locked --no-default-features --bin begira -- pressure::   # 15 passed; 0 failed
cargo test --locked --no-default-features --bin begira -- obi::        # 7 passed; 0 failed
cargo test --locked --no-default-features --bin begira -- otlp::       # 29 passed; 0 failed
cargo test --locked --no-default-features --test health_explain        # 1 passed; 0 failed
cargo test --locked --no-default-features --test otlp_traces           # 4 passed; 0 failed
cargo test --locked --no-default-features --test obi_traces            # 4 passed; 0 failed
cargo test --locked --no-default-features --test process_observe       # 5 passed; 0 failed
cargo test --locked --no-default-features --test pressure_beg031       # 5 passed; 0 failed
cargo test --locked --no-default-features --test domain_correlation    # 2 passed; 0 failed
node lab/042-puertas/generar-contratos.mjs --check                     # contratos.md al día (sin regenerar, exit 0)
node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro       # puro: estado=ok 53/53, 0 fallidas, 0 bloqueadas
node lab/042-puertas/run-puertas.mjs --comprobar-unidades              # selección, evaluación y ejecución cuadran por separado
```

Durante el desarrollo un payload de test mal formado (llaves
del fragmento `events`) fue rechazado por la ingesta y se
corrigió el payload, nunca el parser. `src/health.rs` y
`tests/health_explain.rs` quedan limpios a rustfmt (aplicado
solo a esos ficheros); 0 warnings nuevos en los ficheros
tocados (5 warnings de compilación, previos:
`pipelinek.rs`, `tabhost.rs`).

## Límites declarados

- La señal de error es el nombre conservado de la operación:
  el `status` OTLP se descarta en la ingesta BEG-029 (contado
  en `dropped_fields`), así que no existe atribución por
  estado OTLP. Retener un enum de estado cerrado exigiría
  cambiar la lista cerrada de BEG-029; queda como decisión
  explícita, no como hueco silencioso.
- En `serve` la identidad de sesión no conoce ventana
  consentida (ningún cableado BEG-120 la compone ahí todavía):
  la situación proyectada por el endpoint se declara
  `identity_unverifiable:window_id` con 0 entidades. La
  proyección completa sobre BEG-121 se demuestra en los
  unitarios con identidad completa; cablear la ventana real
  es trabajo de la capa que la conceda.
- La puerta pura corrió 53/53 usando el binario que resuelve
  el propio runner (`/var/mnt/DiscoChino2-fast/…`); las
  pruebas puras son de `extension/` y no ejercitan este
  cambio: la evidencia Rust es la de arriba.
- Presupuesto acotado cumplido: binario ligero + módulo y
  vecinos tocados + integración afectada + puerta pura
  completa + comprobar-unidades. No se corrió el perfil
  completo (wasmtime) ni la suite de integración completa; el
  cambio no toca esa superficie y las baterías vecinas
  pasaron en ligero.
