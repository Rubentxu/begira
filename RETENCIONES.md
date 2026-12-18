# Inventario de retenciones acotadas y justificadas (BEG-109)

Inventario sistemático de todo lo que el producto retiene en memoria
(más la persistencia explícita en disco), con su cota, su contador de
descartes o su justificación de no-acotación. Recorrido: los 39
módulos de `src/` y los 6 JS de `extension/`, buscando campos
`Vec`/`HashMap`/`HashSet`/`VecDeque`/`String` duraderos y cada sitio
`push`/`insert` sobre estado vivo. Base: `abb86ae`.

Claves: **ACOTADA** (cota + contador), **ACOTADA-SIN-CONTADOR**
(cota; el descarte es por diseño y su pérdida se declara por otra
vía), **INTRÍNSECA** (≤ tamaño finito que imponen el protocolo o una
definición en código), **TRANSITORIA** (vive lo que dura una
petición/operación y nace acotada por el tope de su entrada),
**SALIDA** (es el informe de su propia operación, no retención entre
operaciones), **EXPLÍCITA** (disco, un fichero por acto del usuario).

## Retenciones persistentes

| Módulo y retención | Cota | Descarte / contador |
|---|---|---|
| `evidence.rs` `EvidenceWindow.facts` | 65 536 B (`DEFAULT_MAX_BYTES`) y ventana 30 s (`MAX_WINDOW_MS`) | `dropped_facts`, `dropped_bytes` |
| `evidence.rs` `EvidenceWindow.marks` | 32 marcas (`MAX_MARKS`); cada `Mark.facts` ≤ ventana | `dropped_marks` |
| `evidence.rs` `FlightRecorder.scopes` (BEG-123) | 16 ámbitos (`MAX_SCOPES`) × la ventana de cada uno (bytes+edad de `WindowConfig`); el total simultáneo es ≤ 16 × esa ventana | ámbito nuevo sin hueco: rechazo declarado (`TooManyScopes`, `rejected_scopes`); la rotación de cada ventana va en sus `dropped_*`. `scope_order` y los `open_anomalies` por ámbito cuelgan de estas cotas |
| `evidence.rs` `FlightRecorder.anomalies` (BEG-123) | 32 contextos (`MAX_ANOMALIES`) × ≤ 129 hechos copiados (64 previos + anomalía + 64 posteriores, `MAX_CONTEXT_FACTS`) | `dropped_anomalies` al expulsar el más antiguo |
| `situation.rs` `Situation` | 64 fuentes (`MAX_SOURCES`), 1024 entidades (`MAX_ENTITIES`), 1024 relaciones (`MAX_RELATIONS`), ventana de delta 1024 cambios (`MAX_CHANGES`) | rechazo contado `capacidad_*`; `dropped_changes` y horizonte `historia_incompleta` en delta |
| `health.rs` proyección de salud | sin estado propio entre consultas: se construye por petición desde las cotas de sus productores (256 trazas de `otlp.rs`, situación de BEG-121); errores listados ≤64 por clase (`MAX_ERRORS_LISTED`) | TRANSITORIA; el exceso de errores se cuenta en `errors_truncated` |
| `capsule.rs` cápsula (BEG-124) | sin estado propio en `serve` (se construye por petición como la salud); elementos ≤4096 (`MAX_CAPSULE_ITEMS`) dentro de las cotas de situación+salud | el exceso se cuenta en `items_truncated`. En el servidor MCP, una sola cápsula cacheada + su base de delta, ≤2 000 000 B (`MAX_CAPSULE_BYTES`): por encima, `capsule_too_large` declarado; la caché se purga si la sesión fijada cambió |
| `reflex.rs` motor de reglas (BEG-126) | pendientes ≤ cota declarada por regla (`MAX_PENDING_PER_RULE` 1024) y ≤4096 totales (`MAX_PENDING_TOTAL`); conteos ≤4096 claves (`MAX_COUNT_KEYS`); últimas emisiones ≤4096 (`MAX_LAST_EMIT`, expulsión FIFO) | descarte contado: `pending_dropped` al llenar, `keys_evicted` al expulsar; `cooldown_suppressed` y `expired_without_coverage` cuentan emisiones no hechas |
| `reflex.rs` sesión continua (BEG-145) | sin retención propia de candidatos (se devuelven por ingesta/avance); rigen las cotas de `situation.rs` (fila anterior de situación) y del motor sobre esta fila: la sesión solo alimenta el motor con lo aplicado en situación | pares incoherentes y no aplicados contados en `SessionCounters`; el coste por etapa se acumula en `SessionCost` vía el seam `NanoClock` (sin cota: son escalares) |
| `decision.rs` contrato DecisionProvider (BEG-127) | sin estado propio entre evaluaciones: el lote es transitorio y ≤64 preguntas (`MAX_QUESTIONS_PER_BATCH`), cada elección ≤16 opciones (`MAX_OPTIONS`); el proveedor simulado (pruebas/laboratorio) retiene solo su guion programado y dos contadores `Cell` de llamadas; el local determinista no retiene nada | TRANSITORIA; todo descarte contado en `DecisionCounters`: `abstained`, `timeout_batches`, `stale_batches`, `expired_batches`, `discarded_invalid`, `discarded_unknown_question`, `discarded_unregistered_basis`, `mismatch_batches`; el coste se declara en `cost_units` |
| `decision_compare.rs` comparativa BEG-128 | el clasificador local retiene solo su mapa de senales por referencia (<=1 entrada por situacion preguntada, sin etiquetas) y el adaptador Jev contadores `Cell` de llamadas; el ejecutor de metricas retiene las muestras de latencia declarada/de pared de la corrida (28 valores en el corpus) | TRANSITORIA; abstenciones y descartes contados en `ProviderMetrics`; Jev sin opt-in/credencial declara NOT_RUN y no retiene payloads |
| `system2.rs` ledger de escalado (BEG-129) | casos rastreados ≤256 (`DEFAULT_MAX_TRACKED_CASES`, política); cada caso retiene su lote (≤64 preguntas de BEG-127), sus candidatos si resolvió y su prompt preparado (resúmenes de cápsula referenciados, ≤65 536 B por llamada por defecto); el doble ACP de pruebas retiene guion, prompts vistos y un contador de llamadas | expulsión FIFO de terminales contada en `evicted_cases`; presupuesto contado en `calls_made`/`context_bytes` (rechazos `rejected_over_budget_*`); sin espacio de rastreo sin terminales expulsables: `sin_espacio_rastreo` declarado. Cancelar antes de completar libera la reserva sin consumir llamada |
| `perception.rs` percepción especializada (BEG-132) | los dobles retienen solo sus entradas declaradas por referencia (tokens/cajas/señales ya reducidos, sin píxeles) y contadores `Cell` de llamadas; la puerta retiene el libro de presupuesto compartido y contadores; el reconocimiento OCR real es TRANSITORIO (la imagen vive solo durante la llamada al hijo bajo `TMPDIR` y se borra) | presupuesto GPU/CPU contado en `SharedBudget` (`rejected_calls`); abstenciones y descartes contados en `GateCounters` y en `DecisionCounters` de BEG-127; sin modelo degrada a `absent_declared` sin cobrar |
| `predict.rs` motor de predicción (BEG-134) | 64 series (`MAX_SERIES`) × 256 muestras (`MAX_SAMPLES_PER_SERIES`, anillo); 256 predicciones pendientes (`MAX_PENDING_PREDICTIONS`); 1024 pares puntuados (`MAX_SCORED`) | rotación FIFO contada: `dropped_samples`, `dropped_pending`, `dropped_scored`; abstenciones por motivo (`abstained_insufficient`/`abstained_drift`/`abstained_horizon`), revisiones viejas (`stale_forecasts`, `stale_samples`) y bases no registradas contadas en `PredictCounters` |
| `correlation.rs` `Correlator.operations` | 1024 (`MAX_OPERATIONS`) | `dropped_operations` |
| `correlation.rs` hechos por operación | 64 (`MAX_FACTS_PER_OPERATION`) | `dropped_facts` |
| `correlation.rs` `unattributed` | 1024 (`MAX_UNATTRIBUTED`) | `dropped_unattributed` |
| `correlation.rs` `violations` | 256 (`MAX_VIOLATIONS`) | `dropped_violations` |
| `correlation.rs` `declared` (instancias) | 256 (`MAX_INSTANCES`), poda por orden | `dropped_instances` |
| `correlation.rs` `evicted_fingerprints` | anillo 4096 (`MAX_EVICTED_FINGERPRINTS`) | `dropped_evicted_fingerprints` |
| `pressure.rs` `entries` pendientes | 256 (`MAX_PENDING`) y 256 KiB (`MAX_BUFFERED_BYTES`) | `dropped_overflow`, `dropped_bytes` |
| `pressure.rs` `dropped_at_seq` | **4096 (`MAX_DROPPED_SEQ_SNAPSHOTS`, BEG-109)**; olvidar una foto hace fallar cerrado `accredit_resync` hasta esa secuencia | sin contador nuevo: el olvido se declara por la época no acreditada (semántica previa) |
| `pressure.rs` `in_flight` | ≤ retiradas sin `ack`; el único consumidor (`serve`) aplica y confirma cada entrega antes de la siguiente retirada | invariante del consumidor, ver nota |
| `pressure.rs` `paused` | vocabulario cerrado `SourceKind` (3 fuentes) | INTRÍNSECA |
| `pressure.rs` histogramas `SenseMeter` (BEG-125) | 4 etapas × 64 cubos `u64` fijos (`HISTOGRAM_BUCKETS`) + muestras/total/máx; sin muestras retenidas, memoria constante ≤600 B por histograma | INTRÍNSECA (tamaño fijo); apagado no registra nada |
| `notice.rs` `Tracker.events` | `max_events` (def. 1024) | `dropped_events` |
| `notice.rs` `text_buf` | ≤ `holdback` tras cada `feed` (≤ suma de patrones, ≤ 2×256) | INTRÍNSECA; `text_cur` solo vive dentro de `feed` |
| `notice.rs` `osc_buf` | 512 (`MAX_OSC_CHARS`) + marca `osc_overflow` | descarte declarado por la marca |
| `notice.rs`/`screen.rs` `pending` (bytes) | cola UTF-8 incompleta retenida: ≤ 3 bytes tras drenar lo válido | INTRÍNSECA |
| `screen.rs` rejillas principal/alterna | `cols`×`rows` con clamp 1..=1000 (también `row_versions`, `dirty`) | INTRÍNSECA |
| `screen.rs` `csi_raw`+`csi_inter` | **64 B (`MAX_CSI_BYTES`, BEG-109)**: la secuencia entera se descarta al rebasar | `dropped_csi_sequences` (en `Snapshot` y su JSON) |
| `screen.rs` OSC/cadenas opacas | sin búfer: consumo carácter a carácter hasta ST/CAN/SUB | INTRÍNSECA (pausa declarada) |
| `serve.rs` replay interno | anillo 256 KiB (`REPLAY_CAP`) | ACOTADA-SIN-CONTADOR: anillo best-effort; la pérdida contada vive en `pressure.dropped_*`/`Continuity` |
| `otlp.rs` `TraceStore.traces` | 256 (`MAX_TRACES`), expulsión de la más antigua | `evicted_traces` |
| `otlp.rs` tramos por traza | 4096 (`MAX_SPANS_PER_TRACE`) | `dropped_spans` + hint `spans_overflow_dropped`; `DropCounters` (atributos/eventos/campos) |
| `otlp.rs` índices por traza (`duplicates`, `dangling_parents`) | ≤ tramos de la traza (≤ 4096) | INTRÍNSECA; `hints` deduplicado sobre vocabulario `&'static` |
| `remote.rs` `InvitationStore.invites` | **256 activas (`MAX_INVITES`, BEG-109)**: al llenar se purgan las muertas; sin hueco, rechazo declarado | JSON `too_many_active_invites` + HTTP 409 en `serve`; ninguna activa se expulsa |
| `webmcp.rs` `WebMcpCatalog.active` | 64 (`MAX_TOOLS`); la validación de instantánea rechaza más | INTRÍNSECA por validación |
| `webmcp.rs` `invalidated` | 128 (`MAX_INVALIDATED`) | ** `dropped_invalidated` (BEG-109)** |
| `webmcp.rs` `generations` | **256 nombres (`MAX_GENERATIONS`, BEG-109)**, expulsión FIFO del más antiguo | **`dropped_generations` (BEG-109)**; renacer en 1 es fail-closed: el delegado compara identidad Y generación |
| `tabhost.rs` `TabHostState` | una `Grant` (`Option` único) + escalares `seq/accepted/rejected` | INTRÍNSECA |
| `web_delegate.rs` `WebDelegateManager` | un `record` (`Option` único) + escalares | INTRÍNSECA (una concesión efímera) |
| `turn.rs` `TurnManager` | un `Lease` (`Option`) + una tumba (`Option`) | INTRÍNSECA (un destino, un turno) |
| `guide.rs` `Guide.history` | 1 registro por avance y `current` monótono ⇒ ≤ `steps` | INTRÍNSECA: `steps` es la definición finita del recorrido en código |
| `uat.rs` `UatRun.records` | 1 por paso acreditado ⇒ ≤ pasos | INTRÍNSECA |
| `uat.rs` `UatRun.observations` | 1 por `step_id` (`&'static`) del recorrido | INTRÍNSECA |
| `uat.rs` `UatRun.receipts` | 1 por `(generation, seq)` despachado en el recorrido, deduplicado | Sin cota por justificación, ver nota |
| `atspi.rs` adaptador/anunciador | sello y último anuncio como `Option<String>` con reemplazo | `dropped_other_app`, `dropped_no_coverage` |
| `serve.rs` `Shared`/`Continuity`/`InputArbiter` | escalares y `Option` | INTRÍNSECA |
| `process.rs` `ProcessWatch` | escalares y dos rutas acotadas por el kernel (identidad capturada una vez y línea base) | INTRÍNSECA |
| `pipelinek.rs` `Tracker.console_cursors` (+lectura) | ≤ operaciones distintas del único recorrido explicado | INTRÍNSECA al artefacto: el log de una ejecución es finito y la instantánea se sobrescribe por run |
| `findings.rs` `FindingStore` | en memoria solo el directorio; disco: 1 fichero por hallazgo | EXPLÍCITA: cada fichero nace de un guardado del usuario y hay API de borrado |
| `clipping.rs` `AbiBuffers` | marca de agua ≤ 1 MiB entrada/salida (`ABI_MAX_*_BYTES`, BEG-102) | ACOTADA (BEG-102, no repetido aquí) |
| `acp.rs` `Presenter.lines`/`AcpReport.lines` | sesión con deadline absoluto = `timeout` configurado; línea ≤ 4000 caracteres (`MAX_ENTRY_TEXT`) | SALIDA: es el informe de la sesión, no retención entre sesiones |
| `voice.rs` `VoiceSession` | audio del enunciado en curso ≤ 30 s (`MAX_UTTERANCE_SAMPLES`, exceso contado en `dropped_samples`); parciales/finales solo texto en memoria | REVOCABLE (BEG-133): sin consentimiento no hay captura; al cerrar el enunciado el audio se descarta salvo aprobación expresa de retención (último enunciado, en memoria hasta guardado explícito); revocar borra audio, parciales y finales con contadores `audio_cleared_on_revoke_bytes`/`partials_cleared_on_revoke` |

## Contadores preexistentes (AC3, sin cambio de semántica)

Mismo nombre y mismo significado que antes de BEG-109; solo se
inventarían:

- `atspi`: `dropped_other_app` (otra app/ventana), `dropped_no_coverage`
  (cobertura perdida).
- `correlation`: `dropped_operations`, `dropped_facts`,
  `dropped_unattributed`, `dropped_violations`, `dropped_instances`,
  `dropped_evicted_fingerprints`.
- `evidence`: `dropped_facts`, `dropped_bytes`, `dropped_marks`
  (`findings`/`proposal` reenvían `dropped_facts` en el JSON guardado:
  mismo valor de la ventana, sin recomputar).
- `notice`: `dropped_events`.
- `otlp`: `DropCounters{attributes, events, fields}` (total y por
  traza), `dropped_spans`, `evicted_traces`.
- `pressure`: `dropped_overflow`, `dropped_bytes` y el derivado
  `dropped_since_resync` (diferencia entre épocas, sin contador nuevo).
- `acp`: `malformed_lines`, `refused_client_capabilities` (descartes
  de entrada a la sesión, misma política de conteo).

Contadores nuevos de BEG-109 (únicos añadidos): `screen`
`dropped_csi_sequences`; `webmcp` `dropped_generations`,
`dropped_invalidated`.

Contadores nuevos de BEG-123 (solo en `evidence.rs`,
`FlightRecorder`): por ámbito, `sampled_out` (muestreo
adaptativo de lo rutinario) y `backpressured` (contrapresión),
con la contabilidad cerrada `offered == recorded + sampled_out
+ backpressured`; agregados, `revoked_offers` (ofertas tras
revocar: captura detenida), `rejected_scopes` (ámbito nuevo sin
hueco) e `invalid_offers` (texto o tamaño rechazados antes de
declarar ámbito). La rotación de cada ventana de ámbito sigue
siendo `dropped_facts`/`dropped_bytes` de BEG-005, sin cambio de
semántica.

## Sin cota: justificación

- **`uat.receipts`.** Cada recibo existe para deduplicar acuses por
  `(generation, seq)` y ligar el efecto a su paso (BEG-075): podar
  consumidos rompería la deduplicación (un acuse repetido podría
  reaplicarse). Vive lo que dura el recorrido, lo alimenta solo el
  agente local ya autorizado a despachar efectos, y
  `actions_emitted` declara cuántas se acreditaron. Residuo
  aceptado: un agente que despache sin fin en el mismo paso la hace
  crecer durante ese recorrido.
- **`pressure.in_flight`.** Crece solo si el consumidor retira sin
  confirmar; el bucle de `serve` confirma cada entrega tras
  aplicarla (`ack` por retirada), así que en producto no supera el
  tamaño de un ciclo. La foto asociada (`dropped_at_seq`) sí quedó
  acotada con independencia del consumidor.
- **`guide.history` / `uat.records` / `pipelinek.console_cursors`.**
  No necesitan contador: su cota es estructural (pasos de una
  definición, operaciones de una ejecución), verificable leyendo el
  único sitio de inserción.

## Transitorias por petición u operación

Nacen y mueren con la operación; su tamaño lo fija el tope de entrada
indicado (rechazo o corte declarado al superarlo):

| Ámbito | Tope de entrada |
|---|---|
| Cabecera HTTP en `serve::read_head` | 8 KiB por conexión |
| Cuerpo OTLP (`serve` + `otlp`) | 4 MiB (`MAX_BODY_BYTES`); profundidad JSON ≤ 100 |
| Cliente `client::request` | lectura del servidor propio por socket Unix (mismo usuario); toda respuesta se construye desde retenciones acotadas/intrínsecas de la tabla persistente |
| `mcpclient` respuesta | 256 KiB (`MAX_RESPONSE_BYTES`, corte en lectura) |
| `shoulder` respuesta | 16 MiB (`take(MAX+1)` y rechazo) |
| `tabhost` mensaje stdio | 1 MiB (`MAX_MESSAGE_BYTES`) |
| `mcp` herramientas/respuestas | 64 KiB (`MAX_TOOL_BYTES`, `MAX_REQUEST_BYTES`) |
| `acp` línea de entrada | 256 KiB (`MAX_LINE_BYTES`) |
| `pipelinek` línea de consola | 1 MiB (`MAX_LINE_BYTES`); `ExcerptBuilder` ≤ `max_lines`/`max_bytes` con parada declarada |
| `clipping`/`wasmrules` lote | 4096 entradas y 1 MiB de cable (`MAX_ENTRIES`, validado en ambos motores) |
| `nextdraw` barrido | 16 páginas × 200 límite, texto ≤ 8192 (`MAX_*`) |
| `representation` muestras | 3 (`MAX_SAMPLES`, rechazo) |
| `save_watch` recibos | 1024 (`MAX_RECEIPTS`, rechazo) |
| Informes puros (`channel_compare`, `repetition`, `proposal`, `internal_measure`, `findings` vista previa) | sin estado entre llamadas: se construyen desde entradas ya acotadas en esta tabla |

## Extensión (`extension/`)

Sin retenciones crecientes entre operaciones:

- `background.js`: una concesión (`grant` con reemplazo) y escalares
  (`reconnectAttempts` ≤ 3, `lastError`); la validación de la
  instantánea WebMCP aplicada a toda herramienta declarada rechaza
  más de 64 (`webmcp-invalid-tools`), espejo de `webmcp.rs`; los
  `Set` de nombres son por validación.
- `content.js`: topes declarados por llamada (`MAX_TOOLS` 64,
  `MAX_PARAMS` 32, claves de consulta 32, longitudes 64/256);
  `disposers` contiene solo los registros fijos de `install()` y se
  drena en `begira-stop`.
- `ax-inspect.js` / `style-inspect.js` / `atspi-guide.js`:
  colecciones por inspección con `MAX_*` (clases 16, reglas 20 con
  `truncated` declarado, caras 8, sondeos de variables 64, nombres
  120) y estado escalar de último anuncio.
- `popup.js`: render transitorio por apertura, sin estado propio.

## Cambios de BEG-109 y su prueba (AC2)

| Retención acotada | Crecimiento forzado en la prueba | Descarte verificado |
|---|---|---|
| `screen` CSI | `csi_enorme_se_descarta_entera_y_se_cuenta`: 5000 bytes de parámetros, luego texto y ESC | nada aplicado de la secuencia; `dropped_csi_sequences=1` en `Snapshot` y JSON; CSI normal posterior intacta |
| `webmcp` generaciones | `generaciones_acotadas_con_descarte_contado`: 266 nombres distintos | mapa y orden ≤ 256; `dropped_generations=10`; el olvidado renace en generación 1 |
| `webmcp` invalidadas | `invalidadas_acotadas_con_descarte_contado`: 200 sustituciones | ≤ 128 retenidas; `dropped_invalidated=72`; generación activa sigue su curso (201) |
| `pressure` fotos | `fotos_de_descarte_acotadas_y_acreditar_la_olvidada_falla_cerrado`: 4112 retiradas sin `ack` | ≤ 4096 fotos; acreditar la olvidada no abre época, la retenida sí |
| `remote` invitaciones | `invitaciones_activas_acotadas_y_rechazo_declarado`: 256 activas + 1 | rechazo `too_many_active_invites` sin crear nada; revocar libera hueco y la siguiente entra |

Pruebas preexistentes que ya cubren su cota (no repetidas):
`evidence` (ventana/marcas), `correlation`
(`evicted_operation_reentry_after_1025_keys_signals_incomplete_history`),
`notice` (`eviction_declares_truncation`), `pressure`
(`desbordamiento_queda_contado_y_el_vaciado_es_explicito`), `otlp`
(«evicted_traces»), `clipping` marca de agua BEG-102.
