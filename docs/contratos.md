# Contratos de Begira — documento generado (BEG-111/BEG-117)

<!-- Generado por lab/042-puertas/generar-contratos.mjs. No editar a mano: regenera con `node lab/042-puertas/generar-contratos.mjs`. La puerta pura (`node lab/042-puertas/run-puertas.mjs --nivel puro`) falla si este fichero difiere de lo regenerado desde las fuentes. -->

Cada fila cita su declaración o fuente. Las secciones 1 y 3 nacen de las declaraciones explícitas BEG-117 que el producto consume (bloques `BEG-117:DECLARATIONS` en `src/tabhost.rs`, `extension/background.js` y `src/jsonwire.rs`): renombrar o reformatear una función fuera de esos bloques no altera este documento. Los `kind` emitidos desde `extension/content.js`, los internos `begira-*`, los sub-objetos `status` y el WIT se siguen extrayendo del texto (extracción acotada declarada en el generador).

## Recuentos

| Sección | Filas |
|---|---|
| Mensajes al anfitrión despachados por `TabHostState::handle_message` | 14 |
| Respuestas del anfitrión declaradas | 16 |
| Tipos de respuesta observados en `extension/background.js` | 5 |
| Mensajes extensión→anfitrión declarados en `extension/background.js` | 4 |
| `kind` de evento en `validate_event` (`src/tabhost.rs`) | 4 |
| Listas de claves `EVENT_KEYS` en `extension/background.js` | 5 |
| `kind` emitidos desde `extension/content.js` | 4 |
| Tipos internos `begira-*` de la extensión | 6 |
| Variantes de `Json` (`src/jsonwire.rs`) | 6 |
| Funciones públicas del JSON wire | 14 |
| Cotas declaradas del JSON wire | 3 |
| Declaraciones WIT (`wit/analyzer.wit`) | 19 |

## 1. Anfitrión↔extensión: mensajes que despacha el anfitrión

Fuente: la tabla declarada `INCOMING_MESSAGES` en `src/tabhost.rs` (bloque BEG-117), consumida por el despacho de `TabHostState::handle_message`: sin fila no hay mensaje, y las claves son las cerradas de su fila. El manejador es la etiqueta declarada, no el nombre de la función en el texto.

| `type` entrante | Manejador declarado | Claves permitidas | Fuente de la declaración |
|---|---|---|---|
| `grant` | `handle_grant` | `type`, `tabId`, `origin`, `documentId`, `pathname`, `capabilities`, `gesture` | `src/tabhost.rs:111` |
| `change` | `handle_change` | `type`, `tabId`, `origin`, `documentId`, `event` | `src/tabhost.rs:112` |
| `revoke` | `handle_revoke` | `type`, `tabId`, `reason` | `src/tabhost.rs:113` |
| `delegate-silent` | `handle_delegate_silent` | `type`, `silent` | `src/tabhost.rs:114` |
| `delegate-present` | `handle_delegate_present` | `type`, `toolName`, `intention` | `src/tabhost.rs:115` |
| `delegate-grant` | `handle_delegate_grant` | `type`, `toolName`, `identity`, `generation`, `intention`, `confirm`, `ttlMs` | `src/tabhost.rs:116` |
| `delegate-authorize` | `handle_delegate_authorize` | `type`, `token` | `src/tabhost.rs:117` |
| `delegate-complete` | `handle_delegate_complete` | `type`, `token`, `verified` | `src/tabhost.rs:118` |
| `delegate-uncertain` | `handle_delegate_uncertain` | `type`, `token`, `reason` | `src/tabhost.rs:119` |
| `delegate-reconcile` | `handle_delegate_reconcile` | `type`, `token`, `verified` | `src/tabhost.rs:120` |
| `delegate-revoke` | `handle_delegate_revoke` | `type`, `token` | `src/tabhost.rs:121` |
| `delegate-document` | `handle_delegate_document` | `type`, `documentId` | `src/tabhost.rs:122` |
| `delegate-status` | `handle_delegate_status` | `type` | `src/tabhost.rs:123` |
| `status` | `handle_status` | `type` | `src/tabhost.rs:124` |

### Respuestas del anfitrión

Fuente: la tabla declarada `HOST_RESPONSES` con las constantes `RESP_*` en `src/tabhost.rs` (bloque BEG-117); los `format!` que construyen cada respuesta usan esas constantes.

| `type` de respuesta | Constructor declarado | Fuente de la declaración |
|---|---|---|
| `delegate-status` | `handle_delegate_status` | `src/tabhost.rs:129` |
| `granted` | `handle_grant` | `src/tabhost.rs:130` |
| `accepted` | `handle_change` | `src/tabhost.rs:131` |
| `revoked` | `handle_revoke` | `src/tabhost.rs:132` |
| `status` | `status_reply` | `src/tabhost.rs:133` |
| `delegate-silent-set` | `handle_delegate_silent` | `src/tabhost.rs:134` |
| `delegate-presented` | `handle_delegate_present` | `src/tabhost.rs:135` |
| `delegate-granted` | `handle_delegate_grant` | `src/tabhost.rs:136` |
| `delegate-authorized` | `handle_delegate_authorize` | `src/tabhost.rs:137` |
| `delegate-completed` | `handle_delegate_complete` | `src/tabhost.rs:138` |
| `delegate-uncertain` | `handle_delegate_uncertain` | `src/tabhost.rs:139` |
| `delegate-reconciled` | `handle_delegate_reconcile` | `src/tabhost.rs:140` |
| `delegate-revoked` | `handle_delegate_revoke` | `src/tabhost.rs:141` |
| `delegate-document-changed` | `handle_delegate_document` | `src/tabhost.rs:142` |
| `rejected` | `reject` | `src/tabhost.rs:143` |
| `rejected` | `run_stdio` | `src/tabhost.rs:144` |

### Tipos de respuesta que la extensión observa

Fuente: la declaración `HOST_RESPONSES_OBSERVED` en `extension/background.js` (bloque BEG-117), consultada por el listener del puerto nativo.

| `type` observado | Fuente de la declaración |
|---|
| `granted` | `extension/background.js:42` |
| `accepted` | `extension/background.js:42` |
| `status` | `extension/background.js:42` |
| `revoked` | `extension/background.js:42` |
| `rejected` | `extension/background.js:42` |

### Mensajes que la extensión envía al anfitrión

Fuente: la declaración `HOST_OUTGOING` en `extension/background.js` (bloque BEG-117), hecha cumplir por `postToHost` para todo mensaje saliente.

| `type` enviado | Claves de primer nivel | Claves de `event` | Fuente de la declaración |
|---|---|---|---|
| `status` | `type` | — | `extension/background.js:37` |
| `grant` | `type`, `tabId`, `origin`, `documentId`, `pathname`, `capabilities`, `gesture` | — | `extension/background.js:38` |
| `change` | `type`, `tabId`, `origin`, `documentId`, `event` | `kind`, `supported`, `surface`, `enumerable`, `tools` | `extension/background.js:39` |
| `revoke` | `type`, `tabId`, `reason` | — | `extension/background.js:40` |

### Capacidades cerradas

- Rust (`ALLOWED_CAPABILITIES`): `route`, `focus`, `control` — `src/tabhost.rs:86`
- Extensión (`ALLOWED_CAPABILITIES`): `route`, `focus`, `control` — `extension/background.js:26`

### Sub-objetos JSON de la respuesta `status`

Fuente: funciones públicas `*_json`/`to_json` de los módulos que construyen los sub-objetos inyectados en la respuesta `status`/`delegate-status` de `src/tabhost.rs` (extracción acotada BEG-117).

| Símbolo | Fuente |
|---|
| `ontology_json` | `src/webmcp.rs:292` |
| `to_json` | `src/webmcp.rs:297` |
| `to_json` | `src/web_delegate.rs:91` |
| `to_json` | `src/web_delegate.rs:129` |
| `to_json` | `src/web_delegate.rs:163` |
| `record_json` | `src/web_delegate.rs:780` |
| `status_json` | `src/web_delegate.rs:788` |

### Lista cerrada de eventos (`change.event`)

Fuentes: las declaraciones `EVENT_KINDS` en `src/tabhost.rs` y `EVENT_KEYS` en `extension/background.js` (bloques BEG-117), consumidas por `validate_event` y `validateEvent`. `webmcp` declara sin claves en el anfitrión porque las suyas las hace cumplir `webmcp::parse_snapshot`. Los `kind` emitidos desde el contenido sí se extraen del texto (extracción acotada BEG-117).

| `kind` (anfitrión) | Claves en `validate_event` | Claves en `validateEvent` (contexto) | Fuente anfitrión | Fuente extensión |
|---|---|---|---|---|
| `route` | `kind`, `pathname`, `queryKeys`, `hashRoute` | `kind`, `pathname`, `queryKeys`, `hashRoute` (`extension/background.js:28`) | `src/tabhost.rs:153` | `extension/background.js:28` |
| `focus` | `kind`, `focused`, `visibility` | `kind`, `focused`, `visibility` (`extension/background.js:29`) | `src/tabhost.rs:154` | `extension/background.js:29` |
| `control` | `kind`, `phase`, `tag`, `role` | `kind`, `phase`, `tag`, `role` (`extension/background.js:30`) | `src/tabhost.rs:155` | `extension/background.js:30` |
| `webmcp` | — | `kind`, `supported`, `surface`, `enumerable`, `tools` (`extension/background.js:31`) | `src/tabhost.rs:156` | `extension/background.js:31` |
| `tool` | — (sin entrada en `EVENT_KINDS`) | `name`, `kind`, `origin`, `frame`, `description`, `params`, `effects`, `effectsStatus`, `formId`, `formName`, `formLinked` | — | `extension/background.js:32` |

#### `kind` emitidos desde el contenido

| `kind` emitido | Función emisora | Fuente |
|---|---|---|
| `route` | `routeEvent` | `extension/content.js:359` |
| `focus` | `focusEvent` | `extension/content.js:370` |
| `control` | `controlEvent` | `extension/content.js:379` |
| `webmcp` | `checkWebMCP` | `extension/content.js:446` |

## 2. Mensajes internos de la extensión (`begira-*`)

Fuente: literales `type: "begira-…"` y comparaciones `msg.type ===/!== "begira-…"` en `extension/background.js`, `extension/content.js` y `extension/popup.js` (extracción acotada BEG-117).

| `type` | Apariciones (fichero:línea) |
|---|
| `begira-change` | `extension/background.js:633`, `extension/content.js:353` |
| `begira-get-state` | `extension/background.js:699`, `extension/background.js:721`, `extension/popup.js:172` |
| `begira-probe` | `extension/background.js:594`, `extension/content.js:575` |
| `begira-refresh-webmcp` | `extension/background.js:450`, `extension/content.js:579` |
| `begira-share` | `extension/background.js:703`, `extension/background.js:720`, `extension/popup.js:179` |
| `begira-stop` | `extension/background.js:549`, `extension/background.js:709`, `extension/background.js:720`, `extension/content.js:577`, `extension/popup.js:187` |

## 3. JSON wire (`src/jsonwire.rs`)

### Variantes de `Json`

Fuente: el bloque `pub enum Json` de `src/jsonwire.rs`, declaración del tipo del wire (espacios normalizados).

| Variante | Fuente |
|---|
| `Null,` | `src/jsonwire.rs:56` |
| `Bool(bool),` | `src/jsonwire.rs:57` |
| `Num(f64),` | `src/jsonwire.rs:58` |
| `Str(String),` | `src/jsonwire.rs:59` |
| `Arr(Vec<Json>),` | `src/jsonwire.rs:60` |
| `Obj(Vec<(String, Json)>),` | `src/jsonwire.rs:61` |

### API pública

Fuente: firmas `pub fn …` de `src/jsonwire.rs` (normalizadas: espacios y saltos de línea no cambian el documento; renombrar una función pública sí, porque es un cambio de API).

| Símbolo | Firma | Fuente |
|---|---|---|
| `as_object` | `pub fn as_object(&self) -> Option<&[(String, Json)]> ` | `src/jsonwire.rs:65` (impl en `impl Json` `src/jsonwire.rs:64`) |
| `obj_get` | `pub fn obj_get<'a>(obj: &'a [(String, Json)], key: &str) -> Option<&'a Json> ` | `src/jsonwire.rs:73` |
| `obj_get_str` | `pub fn obj_get_str<'a>(obj: &'a [(String, Json)], key: &str) -> Option<&'a str> ` | `src/jsonwire.rs:77` |
| `obj_get_bool` | `pub fn obj_get_bool(obj: &[(String, Json)], key: &str) -> Option<bool> ` | `src/jsonwire.rs:84` |
| `obj_get_int` | `pub fn obj_get_int(obj: &[(String, Json)], key: &str) -> Option<i64> ` | `src/jsonwire.rs:91` |
| `obj_get_str_array` | `pub fn obj_get_str_array(obj: &[(String, Json)], key: &str) -> Option<Vec<String>> ` | `src/jsonwire.rs:102` |
| `keys_subset` | `pub fn keys_subset(obj: &[(String, Json)], allowed: &[&str]) -> bool ` | `src/jsonwire.rs:118` |
| `json_string` | `pub fn json_string(s: &str) -> String ` | `src/jsonwire.rs:122` |
| `parse_json` | `pub fn parse_json(text: &str) -> Result<Json, ()> ` | `src/jsonwire.rs:149` |
| `render` | `pub fn render(value: &Json) -> String ` | `src/jsonwire.rs:352` |
| `render_result` | `pub fn render_result(id: Json, result: Json) -> String ` | `src/jsonwire.rs:398` |
| `render_error` | `pub fn render_error(id: Json, code: i64, message: &str) -> String ` | `src/jsonwire.rs:408` |
| `render_request` | `pub fn render_request(id: i64, method: &str, params: Json) -> String ` | `src/jsonwire.rs:425` |
| `render_notification` | `pub fn render_notification(method: &str, params: Json) -> String ` | `src/jsonwire.rs:437` |

### Cotas declaradas del wire

Fuente: las constantes de cota del bloque BEG-117 de `src/jsonwire.rs`, aplicadas por el parser y el renderizador; cada fila cita la línea de `WIRE_BOUNDS`.

| Cota | Valor | Función declarada | Fuente de la declaración |
|---|---|---|---|
| `MAX_PARSE_DEPTH` | `32` | `parse_value` | `src/jsonwire.rs:48` |
| `SURROGATE_RANGE` | `0xd800..0xe000` | `parse_string` | `src/jsonwire.rs:49` |
| `MAX_SAFE_INTEGER` | `9.0e15` | `render_into` | `src/jsonwire.rs:50` |

## 4. Contrato WIT del analizador (`wit/analyzer.wit`)

Fuente: declaraciones del fichero WIT (paquete, interfaces, records, enums, funciones y mundo), en orden de aparición (extracción acotada BEG-117).

| Declaración | Contenedor | Fuente |
|---|---|---|
| `package begira:analyzer@0.1.0;` | `paquete` | `wit/analyzer.wit:68` |
| `interface types {` | `interfaz` | `wit/analyzer.wit:70` |
| `record operation-sample {` | `types.record` | `wit/analyzer.wit:73` |
| `operation: string,` | `types.operation-sample` | `wit/analyzer.wit:74` |
| `duration-ms: u64,` | `types.operation-sample` | `wit/analyzer.wit:75` |
| `failed: bool,` | `types.operation-sample` | `wit/analyzer.wit:76` |
| `enum finding-code {` | `types.enum` | `wit/analyzer.wit:81` |
| `slow-operation,` | `types.enum finding-code` | `wit/analyzer.wit:82` |
| `failed-operation,` | `types.enum finding-code` | `wit/analyzer.wit:83` |
| `record finding {` | `types.record` | `wit/analyzer.wit:87` |
| `code: finding-code,` | `types.finding` | `wit/analyzer.wit:88` |
| `operation: string,` | `types.finding` | `wit/analyzer.wit:89` |
| `duration-ms: u64,` | `types.finding` | `wit/analyzer.wit:90` |
| `interface rules {` | `interfaz` | `wit/analyzer.wit:94` |
| `use types.{operation-sample, finding};` | `rules` | `wit/analyzer.wit:95` |
| `contract-version: func() -> u32;` | `rules` | `wit/analyzer.wit:99` |
| `analyze: func(batch: list<operation-sample>) -> list<finding>;` | `rules` | `wit/analyzer.wit:103` |
| `world analyzer {` | `mundo` | `wit/analyzer.wit:106` |
| `export rules;` | `world analyzer` | `wit/analyzer.wit:107` |

