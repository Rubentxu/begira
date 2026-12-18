# BEG-113 — Verificación: esquema versionado del protocolo de observación

Veredicto global: **cumple AC1, AC2, AC3 y el DoD**. La exportación
común ya no incrusta el literal de la tarea que originó el
contrato: `export_json` e `inventory_json` emiten el sobre propio
del protocolo —`{"schema":"begira-observation","schema_version":1,…}`—
sin ningún `"task"` en el payload, y un consumidor que recibe una
versión no soportada lo declara explícitamente con
`UnsupportedSchema` en vez de interpretarlo en silencio. Los
veredictos de `obi` y `webmcp` no cambian: sus pruebas de contrato
preexistentes pasan y solo se les añadieron aserciones de sobre.

Commits (rama `fix/beg-113-esquema`, base `4f35fda`, sin push):

- `8690af6 feat(beg-113): esquema versionado propio en la exportación común` — `src/ontology.rs`, `src/obi.rs`, `src/webmcp.rs`.
- Este fichero de verificación va en el commit siguiente (`docs(beg-113): …`).

## AC1 — Esquema propio, sin literal de tarea en el payload: CUMPLE

`OBSERVATION_SCHEMA = "begira-observation"` y
`OBSERVATION_SCHEMA_VERSION = 1` en `src/ontology.rs`;
`export_json` emite
`{"schema":"begira-observation","schema_version":1,"adapter":…,"entries":[…]}` y
`inventory_json` el mismo sobre con `"adapters":[…]`. La referencia
a BEG-107 queda solo en comentarios y en las aserciones negativas
de las pruebas; ningún productor emite ya `"task":"BEG-107"`.

Evidencia: `export_carries_own_schema_without_backlog_task`
comprueba el sobre exacto, la ausencia de `"task"` y que
`adapter` y las entradas se siguen leyendo igual, en la
exportación y en el inventario.

## AC2 — Compatibilidad con consumidores existentes: CUMPLE

Lectura aditiva dentro de la misma versión: los consumidores que
ya leían `adapter`/`entries` (y los niveles por entrada) siguen
leyendo igual; ninguna aserción preexistente de `obi` o `webmcp`
cambió, solo se añadieron las del sobre en
`ontology_classifies_fields_without_promoting_inference` (obi,
incluida la superficie `status`/`summary` con clave `ontology`) y
`ontology_declared_capability_never_means_works` (webmcp, incluida
su superficie `status`). El criterio de compatibilidad queda
documentado en la cabecera del módulo y en las constantes: dentro
de una `schema_version` solo cambian campos aditivos; reinterpretar
un campo ya emitido exige subir la versión.

```text
$ TMPDIR=/dev/shm cargo test --locked -- ontology obi webmcp
test result: ok. 29 passed; 0 failed; … (unitarios filtrados; 496 filtered out)
test result: ok. 4 passed; 0 failed; … (tests/obi_traces.rs)
test result: ok. 1 passed; 0 failed; … (tests/webmcp_catalog_integration.rs)
```

## AC3 — Versión no soportada declarada explícitamente: CUMPLE

`check_observation_schema(schema, version)` y
`check_export_schema(payload)` devuelven
`Err(UnsupportedSchema { found_schema, found_schema_version })`;
su `Display` nombra lo encontrado y lo soportado, p. ej.:
`esquema de observación no soportado: encontrado schema="begira-observation" schema_version=999; soportado schema="begira-observation" schema_version=1`.

Evidencia: `supported_schema_accepted_and_unknown_declared`
acepta el par soportado y las salidas reales (adaptador de ensayo
e inventario), y declara el rechazo de una versión desconocida
(999), de un esquema ajeno con la misma versión numérica y de un
payload anterior a BEG-113 sin declaración de esquema
(`found_schema: None`, visible como `<ausente>`), en vez de
consumirlo en silencio.

## DoD — Ambos adaptadores, lectura compatible y rechazo: CUMPLE

- **obi**: `ontology_json_at` exporta con el sobre versionado;
  `status_json_at`/`summary_json_at` lo embeben bajo `ontology`
  (aserciones nuevas en su prueba de contrato).
- **webmcp**: `ontology_json` exporta con el sobre versionado y
  `to_json` lo embebe bajo `ontology` (aserciones nuevas).
- **Lectura compatible**: las pruebas de contrato de ambos
  adaptadores y la del adaptador de ensayo pasan sin cambiar
  veredictos, y `check_export_schema` acepta lo emitido hoy.
- **Rechazo declarado**: caso 999, esquema ajeno y payload legado
  rechazados con `UnsupportedSchema` (ver AC3).

Puerta pura en verde y contratos al día sin regenerar (las líneas
citadas en `docs/contratos.md` —`src/webmcp.rs:292/297`— no se
desplazaron; los cambios en `webmcp.rs` están en sus pruebas,
línea 748 en adelante):

```text
$ node lab/042-puertas/generar-contratos.mjs --check
BEG-111: docs/contratos.md al día (14 mensajes entrantes, 16 respuestas, 14 funciones del JSON wire, 19 declaraciones WIT).

$ TMPDIR=/dev/shm node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro
  puro: estado=ok planificadas=53 ejecutadas=53 aprobadas=53 fallidas=0 bloqueadas=0
    contratos(docs/contratos.md): verificado=true
```

## Límites declarados

- Presupuesto acotado (el de la tarea): se ejecutó la batería
  relevante filtrada (`ontology|obi|webmcp`, 29+4+1), la
  comprobación de contratos y la puerta pura. **No** se ejecutó
  la suite completa de Rust ni la puerta de integración entera;
  quedan para la verificación de integración del supervisor si
  la quiere.
- `check_export_schema` es el contraste mínimo del sobre para el
  consumidor de referencia, sin dependencia de un parser JSON
  (el crate no lleva deps fuera de wasmtime): busca la primera
  declaración de `schema`/`schema_version`. Un consumidor con
  parser propio debe aplicar la misma regla de declaración.
- Un payload anterior a BEG-113 (sin `schema`) es declarado no
  soportado por el consumidor estricto; los lectores existentes
  que ignoran claves desconocidas lo siguen consumiendo igual,
  porque el cambio es aditivo salvo la retirada de `task`.
- El `target-dir` compartido y `sccache` reutilizaron al primer
  intento un artefacto de otro checkout (las pruebas nuevas no
  aparecían en el binario); se forzó la recompilación con
  `touch` sobre los tres ficheros y se reejecutó la batería en
  verde sobre el binario fresco (525 tests unitarios totales).
- `cargo fmt --check` no es puerta en este repo (682 diffs
  preexistentes en toda la base); solo se limpiaron las líneas
  nuevas. `/tmp` estaba al 100%: todo lo temporal usó
  `TMPDIR=/dev/shm`; no se borró nada ajeno.
- Sin push; el repo `begira-home` y su backlog no se tocaron.
