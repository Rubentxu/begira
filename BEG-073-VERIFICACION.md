# BEG-073 — Verificación: una muestra antigua no acredita presencia

«Distinguir la última muestra OBI, el origen verificado y la
disponibilidad desconocida; un segundo servicio no se mezcla.»

Seguimiento de BEG-030 (adaptador OBI de solo lectura) con el
vocabulario de cobertura de BEG-064. Base: `5034070` (rama
`fix/beg-073-obi`).

## Alcance y versión observados

- **Código**: `src/obi.rs`, `src/otlp.rs` (tests en los mismos
  módulos y en `tests/obi_traces.rs`). Sin sondas instaladas,
  sin cambios de privilegios, sin red externa.
- **Productor**: doble local autorizado, etiquetado como tal —
  proceso aparte `begira otlp-producer` (stub fiel al contrato
  OTLP/JSON de BEG-029) entregando por el socket Unix `0600`
  del propietario con `--obi-producer stub-obi`. **No** es un
  productor OBI real (ebpf): en esta máquina no existe y no se
  instala ninguno; el procedimiento real queda en el
  encabezado de `src/obi.rs`, como en BEG-030.
- **Servicios de prueba**: `svc-http`/`svc-obi` (objetivo
  declarado con `--obi-service`) y `svc-other` (segundo
  servicio, fuera de ámbito para OBI).
- **Versión del comportamiento**: ventana de recencia declarada
  `PRODUCER_FRESHNESS_WINDOW_MS = 30000` ms en `src/obi.rs`.

## Defecto reproducido antes del arreglo (base 5034070)

Sonda temporal contra el binario real (afirmaba el
comportamiento correcto; borrada tras el arreglo):

1. Con el productor stub conectado y una muestra OBI previa,
   `GET /v1/obi/status` declaraba `"producer_detected":true`
   y `"state":"producer_detected"` **sin ningún campo**
   de última muestra, edad, origen verificado ni
   disponibilidad: el estado favorable era por inercia del
   contador (`accepted > 0`), para siempre.
2. Un SDK del segundo servicio (`svc-b`, `[10,60]`) solapado
   con el OBI del objetivo (`svc-a`, `[0,100]`) en la misma
   traza producía `"cross_provenance_overlap_ns":50`: la
   reconciliación OBI∩SDK mezclaba servicios distintos.

## Arreglo

- **Última muestra**: cada muestra OBI en ámbito almacenada
  fecha su llegada al endpoint autorizado
  (`last_accepted_unix_ms`); el estado y el resumen exponen
  `last_sample_at_unix_ms` y `last_sample_age_ms` al consultar.
  Las entregas omitidas de otro servicio no la mueven.
- **Origen verificado**: `origin_verified` /
  `verified_origin_service` conservan el hecho histórico de
  que una entrega en ámbito fue aceptada por el endpoint
  autorizado para el servicio objetivo; no caduca.
- **Disponibilidad**: jamás sondeada. Solo cabe
  `recently_observed` dentro de la ventana declarada; sin
  muestra (`unknown_no_sample`) o pasada la ventana
  (`unknown_stale_sample`) es desconocida, el estado pasa a
  `producer_historical_availability_unknown` y
  `producer_detected` vuelve a `false` conservando
  `producer_ever_detected:true`.
- **Segundo servicio**: la explicación desglosa por servicio
  (`services`, `other_service_span_count`, `mixed_services`)
  y el solapamiento OBI∩SDK solo fusiona pares del mismo
  servicio; el SDK del objetivo sigue deduplicándose contra
  su OBI (unión sin doble conteo).
- **Ausencia explícita, consulta intacta**: con disponibilidad
  desconocida y tramos del servicio objetivo, la explicación
  devuelve todo lo ya ingerido y añade el motivo compartido
  de BEG-064 `obi_producer_availability_unknown` a
  `partial_reasons` (detalle y listado coinciden) más el
  bloque `obi_coverage` con objetivo, disponibilidad, origen
  y última muestra.

## Casos ejecutados (después del arreglo)

| Caso | Resultado observado |
|---|---|
| Productor conectado (stub, `svc-http`): estado | `producer_detected:true`, `availability:"recently_observed"`, `origin_verified:true`, muestra fechada (integración) |
| Productor desconectado: reloj avanza más allá de 30 s tras la muestra | `producer_detected:false`, `state:"producer_historical_availability_unknown"`, `availability:"unknown_stale_sample"`, origen verificado conservado; la entrega omitida de `svc-other` no refresca (unitario) |
| Operación ya ingerida sin productor | `explain` devuelve la unión medida intacta, `partial_reasons` con `obi_producer_availability_unknown` y `obi_coverage` explícito; el listado declara el mismo motivo (unitario) |
| Dos servicios, mismo `traceId`: SDK de `svc-other`/`svc-b` solapado con OBI del objetivo | `cross_provenance_overlap_ns:0`, `other_service_span_count:1`, desglose por servicio separado (unitario e integración) |
| SDK del mismo servicio solapado con su OBI | deduplicación conservada: unión `100`, cruce `50` (unitario e integración) |
| Objetivo declarado sin ninguna muestra | `availability:"unknown_no_sample"`, `origin_verified:false`, fechas `null`, operación consultable (unitario) |
| Sin `--obi-service` | comportamiento BEG-030 intacto: nada OBI admitido y límite explicado (integración) |

Suite: unitarios `obi` 7/7 y `otlp` 23/23; integración
`obi_traces` 3/3 y `otlp_traces` 3/3; suite completa
`cargo test` verde (exit 0) sobre esta rama.

## Límites declarados

- La ventana de 30 s es una cota declarada de recencia de
  entrega, no una prueba de vida ni un latido del productor:
  dentro de la ventana tampoco se afirma presencia actual.
- Sin productor OBI real en esta máquina: la prueba real con
  un exportador ebpf-obi sigue el procedimiento documentado
  en `src/obi.rs` y queda pendiente en el entorno que lo tenga.
- La unión y la envolvente de una traza siguen siendo de la
  traza completa (identidad BEG-029 por `traceId`); lo que ya
  no se mezcla es la reconciliación por procedencia y la
  atribución al servicio objetivo.
