# BEG-117 — Verificación: documentación desde declaraciones de contratos

Rama `fix/beg-117-declaraciones`, base `347d65a`. Sin push; `begira-home` no tocado.
`TMPDIR` usado dentro del worktree (`tmp_probe/`, sin commitear) porque `/tmp` va al 100%.

## Cambios

- `fce8cc8 feat(beg-117): declaraciones de contrato consumidas por el producto`
  - `src/tabhost.rs`: bloque `BEG-117:DECLARATIONS` con `ALLOWED_CAPABILITIES`, constantes
    `RESP_*`, tabla `INCOMING_MESSAGES` (tipo, etiqueta de manejador, claves cerradas,
    puntero al manejador), `HOST_RESPONSES` y `EVENT_KINDS`. `handle_message` despacha
    desde la tabla y comprueba las claves de la fila (los 14 manejadores comprobaban lo
    mismo: `keys_subset` → `reject("unexpected-keys")`); las ramas en línea
    `delegate-status`/`status` pasan a métodos. Los 16 `format!` de respuesta usan las
    constantes `RESP_*`. `validate_event` consulta `EVENT_KINDS` (`webmcp` declara sin
    claves: las hace cumplir `webmcp::parse_snapshot`).
  - `src/jsonwire.rs`: constantes de cota consumidas por parser/renderizador
    (`MAX_PARSE_DEPTH=32`, `SURROGATE_MIN/SURROGATE_MAX=0xd800/0xe000`,
    `MAX_SAFE_INTEGER=9.0e15`) y tabla `WIRE_BOUNDS` (cota + etiqueta de función).
  - `extension/background.js`: declaraciones `ALLOWED_CAPABILITIES`, `EVENT_KEYS`,
    `HOST_OUTGOING` y `HOST_RESPONSES_OBSERVED`. `validateEvent` consulta `EVENT_KEYS`;
    `postToHost` rechaza todo tipo/clave fuera de `HOST_OUTGOING`
    (`host-contract-violation`, fail-closed); el listener consulta
    `HOST_RESPONSES_OBSERVED` con la misma semántica de antes.
- `4dfafb8 refactor(beg-117): el generador lee declaraciones sin regex de sintaxis`:
  `lab/042-puertas/generar-contratos.mjs` (642 → 579 líneas) lee solo los bloques
  `BEG-117:DECLARATIONS-BEGIN/END` de los tres ficheros de producto (más el enum `Json`
  y las firmas `pub fn` normalizadas del JSON wire). Se eliminan los extractores por
  nombre de función (`handle_message`, `self.<handler>(obj)`, `postToHost({`,
  `msg.type ===`, `keys_subset` por proximidad, cotas literales).
- `f2546ac docs(beg-117): regenerar contratos desde las declaraciones`: `docs/contratos.md`
  regenerado (13 836 bytes).

## Criterio de alcance (lo que sigue con extracción, y por qué)

Siguen extrayéndose del texto, declarado en el generador y en el propio documento:
los `kind` emitidos desde `extension/content.js`, los internos `begira-*`, los
sub-objetos `status` (`src/webmcp.rs`, `src/web_delegate.rs`) y el WIT. Criterio: ahí
no hay una segunda fuente en el producto que haga cumplir el contrato (son emisiones
sin servidor que las valide o definiciones que ya son declaración en su propio formato,
como el WIT); migrarlos exigiría declaraciones también en `content.js`/`webmcp.rs`,
fuera del alcance mínimo del DoD (anfitrión↔extensión + JSON wire). Renombrar una
función pública del JSON wire seguirá cambiando el documento a propósito: es un
cambio de API, no un refmt. Insertar líneas por encima de un bloque desplaza las
citas `fichero:línea` (ruido acotado previsto en AC#2); los renombres/refmts dentro
de líneas no.

## Veredicto por AC / DoD

### AC#1 — Los contratos nacen de declaraciones consumidas por el producto

Cumplido para anfitrión↔extensión (despacho, claves, respuestas, eventos,
capacidades, salientes) y JSON wire (cotas, enum, API normalizada). La demo de
invariancia (abajo) renombra `handle_grant`→`aplicar_grant` (definición y puntero;
la etiqueta declarada no cambia), `parse_value`→`parse_value_rec`,
`escape_into`→`escape_into_buf`, `sendGrantToHost`→`enviarGrantAlHost` y reformatea
espacios en `handle_change`, `obj_get` y el cuerpo de `handle_change`: el documento
sale byte-idéntico y los tests de `tabhost` siguen verdes (13 passed).

### AC#2 — Cambio sintáctico sin efecto contractual deja el documento byte-idéntico

Cumplido en la demo: `cmp docs/contratos.md <regenerado>` idéntico y `--check` en 0
con la demo aplicada (antes de revertirla). Único ruido aceptado: las citas de línea
se desplazan si se insertan líneas sobre los bloques (declarado arriba).

### AC#3 — La puerta pura sigue fallando ante una deriva real con el mismo detalle

Cumplido. Con una fila fantasma (`tipo: "fantasma"`) añadida a `INCOMING_MESSAGES`
sin regenerar: `--check` sale 1 mostrando `línea 11: regenerado 15 / commiteado 14`
y la fila fantasma en la línea 44 (mismo formato `diferencias()` de siempre), y
`node lab/042-puertas/run-puertas.mjs --nivel puro` sale 1 con
`contratos(docs/contratos.md): verificado=false` y ese detalle como primer fallo útil.

### DoD#1 — Generar anfitrión↔extensión y JSON wire desde las declaraciones; invariancia y fantasma

Cumplido: las dos demos anteriores cubren invariancia ante renombre/formato y
falsedad ante mensaje fantasma. Recuentos del documento regenerado: 14 entrantes,
16 respuestas, 5 observados, 3 salientes declarados (antes 4 sitios de llamada:
`change` se emitía desde dos funciones; ahora una fila declarada), 4 kinds de
anfitrión, 5 listas `EVENT_KEYS`, 4 kinds de contenido, 6 internos, 6 variantes,
14 funciones del JSON wire, 3 cotas, 19 declaraciones WIT.

## Comandos y resultados (en este sandbox)

- `node lab/042-puertas/generar-contratos.mjs --check` → 0
  (`14 mensajes entrantes, 16 respuestas, 14 funciones del JSON wire, 19 declaraciones WIT`).
- `node lab/042-puertas/run-puertas.mjs --nivel puro` → exit 0, `verificado=true`,
  0 líneas `estado=fallida` (base `347d65a` también verde antes de tocar nada).
- `cargo test --bin begira` → 523 passed, 0 failed (incluye corpus de `jsonwire` y
  los 13 de `tabhost`); `node --check extension/background.js` → OK.
- `tests/acp_client` (integración): 3 tests fallan en este sandbox por entorno
  (ruta de socket de 108 caracteres con el `TMPDIR` instruido; con `TMPDIR` corto el
  agente falso muere con EOF en `initialize`). Reproducido igual en la base
  `347d65a` sin mis cambios (worktree temporal, ya retirado): preexistente, ajeno a
  BEG-117; la suite unitaria que cubre `jsonwire`/`tabhost` va verde.
- Artefactos `lab/042-puertas/corridas.jsonl` y `ultima-corrida.json` se restauran
  tras cada corrida de la puerta (salida de ejecución, no de este cambio).

## Commits

- `fce8cc8` feat(beg-117): declaraciones de contrato consumidas por el producto
- `4dfafb8` refactor(beg-117): el generador lee declaraciones sin regex de sintaxis
- `f2546ac` docs(beg-117): regenerar contratos desde las declaraciones
- este fichero de verificación: commit siguiente `docs(beg-117): evidencia de verificación`
