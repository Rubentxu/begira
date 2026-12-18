# Contratos de Begira — documento generado (BEG-111)

<!-- Generado por lab/042-puertas/generar-contratos.mjs. No editar a mano: regenera con `node lab/042-puertas/generar-contratos.mjs`. La puerta pura (`node lab/042-puertas/run-puertas.mjs --nivel puro`) falla si este fichero difiere de lo regenerado desde las fuentes. -->

Cada fila cita la fuente (fichero y línea) de la que se extrajo; ningún contrato se documenta a mano en este texto.

## Recuentos

| Sección | Filas |
|---|---|
| Mensajes al anfitrión despachados por `TabHostState::handle_message` | 14 |
| Respuestas del anfitrión (`"type"` en literales) | 16 |
| Tipos de respuesta observados en `extension/background.js` | 5 |
| Mensajes extensión→anfitrión enviados desde `extension/background.js` | 4 |
| `kind` de evento en `validate_event` (`src/tabhost.rs`) | 4 |
| Listas `keysSubset` en `validateEvent` (`extension/background.js`) | 5 |
| `kind` emitidos desde `extension/content.js` | 4 |
| Tipos internos `begira-*` de la extensión | 6 |
| Variantes de `Json` (`src/jsonwire.rs`) | 6 |
| Funciones públicas del JSON wire | 14 |
| Cotas literales del JSON wire | 3 |
| Declaraciones WIT (`wit/analyzer.wit`) | 19 |

## 1. Anfitrión↔extensión: mensajes que despacha el anfitrión

Fuente: el `match msg_type.as_str()` de `TabHostState::handle_message` en `src/tabhost.rs`; las claves son el primer `keys_subset` del manejador citado.

| `type` entrante | Manejador | Claves permitidas (`keys_subset`) | Fuente del `type` | Fuente de las claves |
|---|---|---|---|---|
| `grant` | `handle_grant` | `type`, `tabId`, `origin`, `documentId`, `pathname`, `capabilities`, `gesture` | `src/tabhost.rs:135` | `src/tabhost.rs:167` |
| `change` | `handle_change` | `type`, `tabId`, `origin`, `documentId`, `event` | `src/tabhost.rs:136` | `src/tabhost.rs:230` |
| `revoke` | `handle_revoke` | `type`, `tabId`, `reason` | `src/tabhost.rs:137` | `src/tabhost.rs:288` |
| `delegate-silent` | `handle_delegate_silent` | `type`, `silent` | `src/tabhost.rs:138` | `src/tabhost.rs:351` |
| `delegate-present` | `handle_delegate_present` | `type`, `toolName`, `intention` | `src/tabhost.rs:139` | `src/tabhost.rs:364` |
| `delegate-grant` | `handle_delegate_grant` | `type`, `toolName`, `identity`, `generation`, `intention`, `confirm`, `ttlMs` | `src/tabhost.rs:140` | `src/tabhost.rs:402` |
| `delegate-authorize` | `handle_delegate_authorize` | `type`, `token` | `src/tabhost.rs:141` | `src/tabhost.rs:465` |
| `delegate-complete` | `handle_delegate_complete` | `type`, `token`, `verified` | `src/tabhost.rs:142` | `src/tabhost.rs:499` |
| `delegate-uncertain` | `handle_delegate_uncertain` | `type`, `token`, `reason` | `src/tabhost.rs:143` | `src/tabhost.rs:520` |
| `delegate-reconcile` | `handle_delegate_reconcile` | `type`, `token`, `verified` | `src/tabhost.rs:144` | `src/tabhost.rs:538` |
| `delegate-revoke` | `handle_delegate_revoke` | `type`, `token` | `src/tabhost.rs:145` | `src/tabhost.rs:559` |
| `delegate-document` | `handle_delegate_document` | `type`, `documentId` | `src/tabhost.rs:146` | `src/tabhost.rs:573` |
| `delegate-status` | `handle_message (en línea)` | `type` | `src/tabhost.rs:147` | `src/tabhost.rs:148` |
| `status` | `handle_message (en línea)` | `type` | `src/tabhost.rs:156` | `src/tabhost.rs:157` |

### Respuestas del anfitrión

Fuente: literales `"type":"…"` en las respuestas construidas en `src/tabhost.rs`, con la función envolvente de cada literal.

| `type` de respuesta | Función que lo construye | Fuente |
|---|---|---|
| `delegate-status` | `handle_message` | `src/tabhost.rs:152` |
| `granted` | `handle_grant` | `src/tabhost.rs:222` |
| `accepted` | `handle_change` | `src/tabhost.rs:284` |
| `revoked` | `handle_revoke` | `src/tabhost.rs:305` |
| `status` | `status_reply` | `src/tabhost.rs:317` |
| `delegate-silent-set` | `handle_delegate_silent` | `src/tabhost.rs:357` |
| `delegate-presented` | `handle_delegate_present` | `src/tabhost.rs:394` |
| `delegate-granted` | `handle_delegate_grant` | `src/tabhost.rs:447` |
| `delegate-authorized` | `handle_delegate_authorize` | `src/tabhost.rs:491` |
| `delegate-completed` | `handle_delegate_complete` | `src/tabhost.rs:512` |
| `delegate-uncertain` | `handle_delegate_uncertain` | `src/tabhost.rs:530` |
| `delegate-reconciled` | `handle_delegate_reconcile` | `src/tabhost.rs:551` |
| `delegate-revoked` | `handle_delegate_revoke` | `src/tabhost.rs:565` |
| `delegate-document-changed` | `handle_delegate_document` | `src/tabhost.rs:584` |
| `rejected` | `reject` | `src/tabhost.rs:592` |
| `rejected` | `run_stdio` | `src/tabhost.rs:737` |

### Tipos de respuesta que la extensión observa

Fuente: comparaciones `msg.type === "…"` en el listener del puerto nativo de `extension/background.js`.

| `type` observado | Fuente |
|---|
| `granted` | `extension/background.js:311` |
| `accepted` | `extension/background.js:311` |
| `status` | `extension/background.js:312` |
| `revoked` | `extension/background.js:312` |
| `rejected` | `extension/background.js:315` |

### Mensajes que la extensión envía al anfitrión

Fuente: objetos pasados a `postToHost({…})` en `extension/background.js`; las claves son las de primer nivel del literal (y las del objeto `event` anidado, si lo hay).

| `type` enviado | Función emisora | Claves de primer nivel | Claves de `event` | Fuente |
|---|---|---|---|---|
| `grant` | `sendGrantToHost` | `type`, `tabId`, `origin`, `documentId`, `pathname`, `capabilities`, `gesture` | — | `extension/background.js:234` |
| `change` | `sendWebmcpToHost` | `type`, `tabId`, `origin`, `documentId`, `event` | `kind`, `supported`, `surface`, `enumerable`, `tools` | `extension/background.js:250` |
| `revoke` | `revokeLocal` | `type`, `tabId`, `reason` | — | `extension/background.js:362` |
| `change` | `handleContentMessage` | `type`, `tabId`, `origin`, `documentId`, `event` | — | `extension/background.js:462` |

### Capacidades cerradas

- Rust (`ALLOWED_CAPABILITIES`): `route`, `focus`, `control` — `src/tabhost.rs:71`
- Extensión (`ALLOWED_CAPABILITIES`): `route`, `focus`, `control` — `extension/background.js:19`

### Sub-objetos JSON de la respuesta `status`

Fuente: funciones públicas `*_json`/`to_json` de los módulos que construyen los sub-objetos inyectados en la respuesta `status`/`delegate-status` de `src/tabhost.rs`.

| Símbolo | Fuente |
|---|
| `ontology_json` | `src/webmcp.rs:289` |
| `to_json` | `src/webmcp.rs:294` |
| `to_json` | `src/web_delegate.rs:91` |
| `to_json` | `src/web_delegate.rs:129` |
| `to_json` | `src/web_delegate.rs:163` |
| `record_json` | `src/web_delegate.rs:780` |
| `status_json` | `src/web_delegate.rs:788` |

### Lista cerrada de eventos (`change.event`)

Fuentes: las ramas `kind` de `validate_event` en `src/tabhost.rs`, el espejo `validateEvent` en `extension/background.js` y los `kind` emitidos en `extension/content.js`.

| `kind` (anfitrión) | Claves en `validate_event` | Claves en `validateEvent` (contexto) | Fuente anfitrión | Fuente extensión |
|---|---|---|---|---|
| `route` | `kind`, `pathname`, `queryKeys`, `hashRoute` | `kind`, `pathname`, `queryKeys`, `hashRoute` (`extension/background.js:50`) | `src/tabhost.rs:603` (claves `src/tabhost.rs:604`) | `extension/background.js:49` |
| `focus` | `kind`, `focused`, `visibility` | `kind`, `focused`, `visibility` (`extension/background.js:76`) | `src/tabhost.rs:622` (claves `src/tabhost.rs:623`) | `extension/background.js:75` |
| `control` | `kind`, `phase`, `tag`, `role` | `kind`, `phase`, `tag`, `role` (`extension/background.js:86`) | `src/tabhost.rs:634` (claves `src/tabhost.rs:635`) | `extension/background.js:85` |
| `webmcp` | — | `kind`, `supported`, `surface`, `enumerable`, `tools` (`extension/background.js:103`) | `src/tabhost.rs:659` | `extension/background.js:99` |
| `tool` | — (sin rama en `validate_event`) | `name`, `kind`, `origin`, `frame`, `description`, `params`, `effects`, `effectsStatus`, `formId`, `formName`, `formLinked` | — | `extension/background.js:130` |

#### `kind` emitidos desde el contenido

| `kind` emitido | Función emisora | Fuente |
|---|---|---|
| `route` | `routeEvent` | `extension/content.js:359` |
| `focus` | `focusEvent` | `extension/content.js:370` |
| `control` | `controlEvent` | `extension/content.js:379` |
| `webmcp` | `checkWebMCP` | `extension/content.js:446` |

## 2. Mensajes internos de la extensión (`begira-*`)

Fuente: literales `type: "begira-…"` y comparaciones `msg.type ===/!== "begira-…"` en `extension/background.js`, `extension/content.js` y `extension/popup.js`.

| `type` | Apariciones (fichero:línea) |
|---|
| `begira-change` | `extension/background.js:432`, `extension/content.js:353` |
| `begira-get-state` | `extension/background.js:492`, `extension/background.js:514`, `extension/popup.js:122` |
| `begira-probe` | `extension/background.js:393`, `extension/content.js:575` |
| `begira-refresh-webmcp` | `extension/background.js:284`, `extension/content.js:579` |
| `begira-share` | `extension/background.js:496`, `extension/background.js:513`, `extension/popup.js:129` |
| `begira-stop` | `extension/background.js:349`, `extension/background.js:502`, `extension/background.js:513`, `extension/content.js:577`, `extension/popup.js:137` |

## 3. JSON wire (`src/jsonwire.rs`)

### Variantes de `Json`

| Variante | Fuente |
|---|
| `Null,` | `src/jsonwire.rs:37` |
| `Bool(bool),` | `src/jsonwire.rs:38` |
| `Num(f64),` | `src/jsonwire.rs:39` |
| `Str(String),` | `src/jsonwire.rs:40` |
| `Arr(Vec<Json>),` | `src/jsonwire.rs:41` |
| `Obj(Vec<(String, Json)>),` | `src/jsonwire.rs:42` |

### API pública

Fuente: líneas `pub fn …` de `src/jsonwire.rs` (firma tal cual, sin la llave de apertura).

| Símbolo | Firma | Fuente |
|---|---|---|
| `as_object` | `pub fn as_object(&self) -> Option<&[(String, Json)]>` | `src/jsonwire.rs:46` (impl en `impl Json` `src/jsonwire.rs:45`) |
| `obj_get` | `pub fn obj_get<'a>(obj: &'a [(String, Json)], key: &str) -> Option<&'a Json>` | `src/jsonwire.rs:54` |
| `obj_get_str` | `pub fn obj_get_str<'a>(obj: &'a [(String, Json)], key: &str) -> Option<&'a str>` | `src/jsonwire.rs:58` |
| `obj_get_bool` | `pub fn obj_get_bool(obj: &[(String, Json)], key: &str) -> Option<bool>` | `src/jsonwire.rs:65` |
| `obj_get_int` | `pub fn obj_get_int(obj: &[(String, Json)], key: &str) -> Option<i64>` | `src/jsonwire.rs:72` |
| `obj_get_str_array` | `pub fn obj_get_str_array(obj: &[(String, Json)], key: &str) -> Option<Vec<String>>` | `src/jsonwire.rs:83` |
| `keys_subset` | `pub fn keys_subset(obj: &[(String, Json)], allowed: &[&str]) -> bool` | `src/jsonwire.rs:99` |
| `json_string` | `pub fn json_string(s: &str) -> String` | `src/jsonwire.rs:103` |
| `parse_json` | `pub fn parse_json(text: &str) -> Result<Json, ()>` | `src/jsonwire.rs:130` |
| `render` | `pub fn render(value: &Json) -> String` | `src/jsonwire.rs:333` |
| `render_result` | `pub fn render_result(id: Json, result: Json) -> String` | `src/jsonwire.rs:379` |
| `render_error` | `pub fn render_error(id: Json, code: i64, message: &str) -> String` | `src/jsonwire.rs:389` |
| `render_request` | `pub fn render_request(id: i64, method: &str, params: Json) -> String` | `src/jsonwire.rs:406` |
| `render_notification` | `pub fn render_notification(method: &str, params: Json) -> String` | `src/jsonwire.rs:418` |

### Cotas literales del wire

Fuente: líneas de `src/jsonwire.rs` con la cota de profundidad, el rango entero o el rechazo de surrogates escritos en el código.

| Línea literal | Función envolvente | Fuente |
|---|---|---|
| `if depth > 32 {` | `parse_value` | `src/jsonwire.rs:148` |
| `if (0xd800..0xe000).contains(&code) {` | `parse_string` | `src/jsonwire.rs:306` |
| `if n.fract() == 0.0 && *n >= -9.0e15 && *n <= 9.0e15 {` | `render_into` | `src/jsonwire.rs:344` |

## 4. Contrato WIT del analizador (`wit/analyzer.wit`)

Fuente: declaraciones del fichero WIT (paquete, interfaces, records, enums, funciones y mundo), en orden de aparición.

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

