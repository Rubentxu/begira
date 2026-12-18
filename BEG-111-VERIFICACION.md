# BEG-111 — Verificación: documentación de contratos generada desde las fuentes

Veredicto global: **cumple AC1, AC2, AC3 y el DoD**. La documentación de
contratos ya no se escribe a mano: la genera
`lab/042-puertas/generar-contratos.mjs` desde `src/tabhost.rs`,
`extension/background.js` / `content.js` / `popup.js`, `src/jsonwire.rs`
y `wit/analyzer.wit`, y la puerta pura falla si el documento commiteado
difiere de lo regenerado. Sin cambios en código Rust ni en la extensión:
el diff sobre la base `abb86ae` toca solo el generador, el documento
generado y el corredor de puertas (935 inserciones en total con el
commit de esta evidencia; el mensaje fantasma de la prueba AC3 se
revirtió y `src/tabhost.rs` quedó intacto).

Commits (rama `fix/beg-111-docs`, sin push):

- `3a61533 feat(beg-111): generar documentación de contratos desde las fuentes reales` — generador + `docs/contratos.md`.
- `f212586 test(beg-111): comprobar deriva de contratos en la puerta pura` — comprobación en `lab/042-puertas/run-puertas.mjs`.
- Este fichero de verificación va en el commit siguiente (`docs(beg-111): …`).

## AC1 — Un comando genera y falla si difiere de lo commiteado: CUMPLE

```sh
node lab/042-puertas/generar-contratos.mjs            # escribe docs/contratos.md
node lab/042-puertas/generar-contratos.mjs --check    # sale 1 si difiere
node lab/042-puertas/generar-contratos.mjs --stdout   # imprime sin escribir
```

Evidencia (salidas reales en esta máquina, Node v25.9.0):

```text
$ node lab/042-puertas/generar-contratos.mjs --check
BEG-111: docs/contratos.md al día (14 mensajes entrantes, 16 respuestas, 14 funciones del JSON wire, 19 declaraciones WIT).
```

Idempotencia: regenerar dos veces deja el mismo md5
(`5a496f0bd2dd5b46641a649af283c189` en ambas corridas). Deriva por el
lado del documento: añadir una «línea apócrifa» a `docs/contratos.md`
hizo salir `--check` con código 1 (y se restauró el fichero).

## AC2 — Cada contrato cita su fuente; nada a mano en el texto generado: CUMPLE

Cada fila de `docs/contratos.md` (212 líneas) cita fichero y línea de
la fuente y el símbolo del que se extrajo. Recuentos generados:

| Sección | Filas |
|---|---|
| Mensajes al anfitrión despachados por `TabHostState::handle_message` | 14 |
| Respuestas del anfitrión (`"type"` en literales, sin tests unitarios) | 16 |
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

Ejemplos de cita: `grant` → manejador `handle_grant`
(`src/tabhost.rs:135`, claves en `src/tabhost.rs:167`);
`change`/`revoke` y los nueve `delegate-*` + `status` con su
`keys_subset`; las claves de primer nivel de cada `postToHost({…})` en
`extension/background.js` (incluido el `event` WebMCP anidado); la
lista cerrada de `kind` con su espejo JS (y la fila `tool`, que solo
existe en el validador JS); las firmas `pub fn` de `src/jsonwire.rs` y
sus cotas literales (`depth > 32`, rango ±9e15, surrogates
`0xd800..0xe000`); paquete, records, enums, funciones y mundo de
`wit/analyzer.wit`. Los literales de los tests unitarios de Rust se
excluyen deliberadamente (`#[cfg(test)]` corta ambas extracciones),
para no documentar como contrato lo que solo son casos de prueba.

## AC3 — Mensaje nuevo sin regenerar hace fallar la puerta pura: CUMPLE

Prueba ejecutada y revertida: se añadió temporalmente la rama
`"fantasma" => self.reject("unknown-type"),` al `match` de
`TabHostState::handle_message` en `src/tabhost.rs`, sin regenerar.

```text
$ node lab/042-puertas/generar-contratos.mjs --stdout | grep fantasma
44:| `fantasma` | `handle_message (en línea)` | — | `src/tabhost.rs:162` | — |

$ node lab/042-puertas/generar-contratos.mjs --check   # código 1
BEG-111: docs/contratos.md difiere de lo regenerado desde las fuentes (deriva de contratos).
línea 11:
  regenerado: | Mensajes al anfitrión despachados por `TabHostState::handle_message` | 15 |
  commiteado: | Mensajes al anfitrión despachados por `TabHostState::handle_message` | 14 |
…

$ node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro   # código 1
BEG-042 corrida 1 — nivel=puro binario=presente (…)
  puro: estado=fallida planificadas=53 ejecutadas=0 aprobadas=0 fallidas=0 bloqueadas=0 duracion_ms=37
    contratos(docs/contratos.md): verificado=false
    primer fallo útil: fichero=docs/contratos.md prueba=- detalle=deriva de contratos: …
```

Tras `git checkout -- src/tabhost.rs` (diff vacío), la puerta pura
volvió a verde (abajo). La comprobación vive en el nivel puro de
`run-puertas.mjs`, antes de ejecutar ningún caso y con el mismo
patrón que la divergencia de manifiesto: nivel `fallida` con
0 ejecutadas y la primera divergencia nombrada.

## DoD — Contratos anfitrión↔extensión y JSON wire, con puerta: CUMPLE

Generados y commiteados §1 (anfitrión↔extensión, con la lista cerrada
grant/change/revoke y los `delegate-*`), §2 (internos de la
extensión), §3 (JSON wire) y §4 (WIT de BEG-103, añadido porque la
fuente ya existe y el coste marginal es una sección). Puerta pura en
verde tras la reversión del fantasma:

```text
$ node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro
BEG-042 corrida 1 — nivel=puro binario=presente (/var/mnt/DiscoChino2-fast/cargo-targets/debug/begira)
  puro: estado=ok planificadas=53 ejecutadas=53 aprobadas=53 fallidas=0 bloqueadas=0 duracion_ms=528
    contratos(docs/contratos.md): verificado=true
```

53/53 como en la base: la comprobación de contratos no añade casos
al manifiesto de `extension/tests/puertas.json` (sigue en 53 puros +
19 de integración); se integra como guarda previa del nivel puro,
igual que el descubrimiento de nombres. No se ejecutó la suite de
Rust (`cargo test`) porque el diff no toca código Rust ni de la
extensión; la única edición Rust fue el fantasma temporal, ya
revertida. Notas de entorno: `/tmp` estaba al 100%, así que las
corridas usaron `TMPDIR=$PWD/.tmp-beg111` (directorio temporal propio,
ya borrado; no se tocó nada ajeno). Sin push; el repo `begira-home`
y su backlog no se tocaron.
