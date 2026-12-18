# BEG-107 — Separar lo observado, lo deducido y lo comprobado

Veredicto: **cumplido con alcance mínimo declarado**. El contrato
común tipifica los tres niveles, clasifica las salidas reales de
dos adaptadores (OBI y el catálogo WebMCP servido por tabhost) de
forma aditiva, y el adaptador de ensayo emite sin tocar el motor
de hallazgos, la CLI ni la exportación. El resto de módulos
declara nivel ausente en el inventario, sin fingir clasificación.

## Veredicto por criterio

| Criterio | Veredicto | Evidencia |
|---|---|---|
| AC1 (tres niveles tipificados; adaptadores clasificados o ausentes) | Cumplido | `src/ontology.rs`: `ObservationLevel::{Observed,Deduced,Verified}`, ausencia = `None`/`absent`. Clasificados: OBI y WebMCP. Ausencia declarada: `ADAPTER_INVENTORY` (39 módulos preexistentes) |
| AC2 (deducido nunca como observado en exportación/superficie) | Cumplido | Toda entrada emite `"level"` junto al valor; `producer_detected`/`availability` (OBI) y la declaración WebMCP distinguen nivel. Pruebas `deduced_never_rendered_as_observed`, `ontology_classifies_fields_without_promoting_inference`, `ontology_declared_capability_never_means_works` |
| AC3 (adaptador nuevo sin tocar motor/CLI/exportación) | Cumplido | Trait `ObservationAdapter` + `export_adapter` genérico; adaptador de ensayo en `ontology::tests::trial_adapter_exports_without_touching_consumers`. El diff (`abb86ae..HEAD`) no toca `findings.rs`, `serve.rs`, `otlp.rs` ni el despacho CLI (en `main.rs` solo se registra `mod ontology;`) |
| DoD (≥2 adaptadores reales + ensayo sin tocar consumidores) | Cumplido | OBI (`ontology_entries_at`) y WebMCP (`ontology_entries`); ensayo mínimo en pruebas del contrato |

## El contrato (`src/ontology.rs`)

- **Observado**: valor de fuente autorizada tal como fue recibido
  o almacenado, sin inferencia. La base nombra la fuente.
- **Deducido**: inferencia por regla declarada sobre observados.
  La base nombra la regla. Nunca se renderiza como observado.
- **Comprobado**: resultado de una verificación con evidencia
  dentro de la autoridad del adaptador (el valor puede ser
  `false`: la comprobación se hizo y no encontró evidencia).
  La base nombra la evidencia.
- **Ausente** (`level: None`, exportado `"absent"`): el adaptador
  no clasifica esa salida. Declaración explícita, jamás un
  defecto en observado.

`Classified<T>` (constructores `observed`/`deduced`/`verified`/
`absent` con base obligatoria, `validate()` rechaza base vacía) →
`ClassifiedEntry` → `export_json`/`export_adapter`. Valores
tipados vía `JsonValue` (`String`, `&str`, `u64`, `usize`, `i64`,
`bool`, `Option<T>`).

## Clasificación aplicada (salidas reales)

### OBI — `GET /v1/obi/status` y resumen (clave aditiva `ontology`)

| Campo | Nivel | Base |
|---|---|---|
| `accepted_obi_spans`, `omitted_out_of_scope_spans` | observado | contador almacenado de entregas en ámbito / omitidas |
| `last_sample_at_unix_ms`, `last_sample_at_monotonic_ms` | observado | sello de llegada almacenado (civil solo contexto, BEG-100) |
| `last_sample_age_ms` | deducido | `now_mono − último sello monotónico`; sin sello, indeterminada (fail-closed) |
| `availability`, `state`, `producer_detected` | deducido | regla monotónica + ventana `PRODUCER_FRESHNESS_WINDOW_MS`; detección reciente ≠ presencia comprobada (Begira nunca sondea) |
| `origin_verified`, `verified_origin_service` | comprobado | verificación en ingesta: entrega en ámbito aceptada por el endpoint autorizado |
| `producer_source` | comprobado si `observed`; deducido si `declared`/`indeterminate` | la etiqueta declarada jamás se presenta observada |
| `target_service`, `producer_label` | ausente declarado | declaración del operador (`--obi-service`/`--obi-producer`): declararla no es observarla |

### WebMCP — catálogo en el `status` de tabhost (clave aditiva `ontology`)

| Campo | Nivel | Base |
|---|---|---|
| `snapshot_supported`, `snapshot_surface`, `active_count`, `invalidated_count` | observado | instantánea validada y conteos almacenados |
| `declared_as_in_snapshot` | observado | efectos/metadatos tal como la página los declara en la instantánea observada vía la extensión; declarados, **no verificados** por el anfitrión |
| `tool_identity_rule`, `tool_generation` | deducido | huella FNV-1a de la definición declarada; diff por nombre e identidad |
| `tool_works`, `execution_result` | ausente declarado | declarar una capacidad no demuestra que funcione; autorizar una ejecución (BEG-024) no es conseguir el resultado |

La introducción de la tarea queda así cubierta en superficie:
una herramienta que declara una capacidad no se presenta como
funcionamiento verificado, y terminar/autorizar una operación
no se confunde con el resultado.

## Inventario de cobertura

`ADAPTER_INVENTORY` en `src/ontology.rs` (render: `inventory_json()`)
lista los 39 módulos preexistentes a BEG-107 (con el nuevo
`ontology.rs`, `src/` tiene 40 ficheros): **2 clasificados**
(`obi`, `webmcp`) y **37 con ausencia declarada**
(`absent_declared`), sin fingir nivel alguno. `tabhost` declara
ausente para sus campos propios (concesión/conteos): lo
clasificado es el catálogo WebMCP embebido en su `status`.

## Adaptador de ensayo (AC3)

`EnsayoAdapter` (solo en pruebas de `ontology`) implementa
`ObservationAdapter` emitiendo un observado, un deducido y una
ausencia, y `export_adapter` lo exporta sin conocerlo. Ningún
consumidor cambió: `findings.rs` (esquema `begira.finding/1`
intacto), la CLI y `serve.rs`/`protocol.rs` conservan su contrato;
en `main.rs` el único cambio es registrar el módulo nuevo.

## Comandos y recuentos

Entorno: `/tmp` al 100% (tmpfs 48G/48G); se usó `TMPDIR` dentro
del worktree/copia. Ver límites: varias pruebas de integración
fallan por longitud de ruta del socket (>108) o por envoltura a
80 columnas de la ruta temporal, en la base igual que aquí.

- Contrato y adaptadores (binario):
  `cargo test --locked --bin begira ontology` →
  **7 passed** (5 de `ontology` incl. el ensayo, 1 de `obi`, 1 de `webmcp`).
- Suite completa en copia de ruta corta (`b107-real`, mismo
  código): `cargo test --locked --no-fail-fast` →
  **703 passed, 7 failed** en 30 destinos. Binario: **512 passed,
  0 failed**. Integraciones relevantes: `obi_traces` 4/4,
  `webmcp_catalog_integration` 1/1, `tab_host_integration` 2/2,
  `findings_journey` 2/2, `notice_events` 13/13.
- Los 7 fallos son ambientales y reproducidos idénticos sobre la
  base `abb86ae` en las mismas condiciones (copia `b107-base`):
  `guide_journey` 2 (`path_mismatch`: la ruta temporal larga se
  envuelve a 80 columnas y no casa la línea exacta) y
  `uat_journey` 4 (misma causa), iguales en base y aquí;
  `screen_pty` 1 fallo por carga en la corrida completa (5/5 en
  reejecución aislada aquí y en base). Con la ruta del worktree,
  además, `findings_journey`/`notice_events`/`otlp_traces` fallan
  por socket de 109 caracteres (>108); con ruta corta pasan (arriba).
- Puerta pura: `node lab/042-puertas/run-puertas.mjs --nivel puro`
  → **53/53 ok** en la base y **53/53 ok** con el cambio
  (esta última con `--sin-registro` para no reescribir el registro).

## Límites declarados

- Solo dos adaptadores reales quedan clasificados; el resto
  declara ausencia en el inventario. Clasificarlos es trabajo
  futuro por adaptador, no parte de este mínimo viable.
- `web_delegate` (BEG-024) no se clasifica en BEG-107: conserva
  su separación preexistente (`executionsAuthorized` frente a
  `effectVerified`, reportado por la extensión) y su fila en el
  inventario es `absent_declared` en este contrato.
- La exportación de hallazgos (`begira.finding/1`) no cambia:
  AC2 se cumple en las superficies de adaptador y en el
  render genérico del contrato, no reescribiendo el esquema.
- `verified` solo significa verificación dentro de la autoridad
  del adaptador emisor (OBI: aceptación en ámbito por el endpoint
  autorizado). WebMCP no emite ningún `verified`.
- La clasificación es **aditiva**: las claves y valores previos
  de `status`/resumen OBI y del catálogo se conservan; los
  consumidores actuales (`contains` en pruebas, extensión) no
  se ven afectados, como confirman las suites verdes arriba.

## Commits

- `06fcdba` feat(beg-107): contrato comun observado/deducido/comprobado
- `a106443` feat(beg-107): clasificar salidas OBI y catalogo WebMCP
- este documento (commit siguiente en la rama `fix/beg-107-ontologia`)
