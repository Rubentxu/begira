# Begira

**Acompáñame mientras trabajo. Déjame intentarlo, ayúdame cuando lo necesite y descubre todo aquello que podríamos mejorar en la aplicación.**

Begira es un núcleo Rust para compartir sesiones de trabajo entre una persona y un agente: terminal guiada que sabe cuándo esperar a que termine una operación, observación de aplicaciones en el navegador y evaluación continua de la experiencia de usuario, sin contaminar el trabajo autónomo de quien está delante.

## La idea

Cuando trabajo en la terminal quiero ayuda para dar el siguiente paso. Cuando evalúo una aplicación necesito descubrir qué ocurre si nadie me ayuda. La decisión central de Begira es que la misma sesión pueda servir para ambas cosas y preservar la frontera entre ellas:

- **Observa** — vigila una condición; sobre un caso de aceptación, activa una UAT silenciosa que no condiciona a la persona.
- **Guíame** — explica un paso, espera su resultado observable y solo reacciona cuando se le pide ayuda.
- **Marca esto** — conserva el intervalo anterior de contexto autorizado, sin cambiar el foco.
- **Ayúdame ahora** — propone una sola acción con su comprobación; puede rechazarse o cederse un turno temporal al agente, siempre reversible.

Los canales se comparan por separado: que una herramienta exista para el agente no prueba que una persona pueda completar el flujo con ratón, teclado o lector de pantalla. Cada afirmación enlaza con una observación o se presenta como hipótesis. La instrumentación profunda (sondas temporales, observabilidad interna de la aplicación) expira por defecto y solo pide la señal adicional que pueda cambiar el diagnóstico.

## Plataforma objetivo

Primera plataforma: **Linux, Wayland y Chromium**. Otras plataformas (Windows con ConPTY/UI Automation, macOS con AXObserver, móvil con UI Automator) son destinos de diseño pendientes de validación, no promesas de paridad.

## Decisiones técnicas

| Pieza | Elección |
| --- | --- |
| Núcleo | Rust |
| Runtime y servidor | Tokio, Axum |
| Terminales | portable-pty, avt |
| Interfaz de aplicaciones | CDP, WebMCP, AT-SPI |
| Interoperabilidad con agentes | MCP, ACP |
| Observabilidad | OpenTelemetry, eBPF |
| Analizadores extensibles | Wasmtime, WIT |
| Persistencia local selectiva | SQLite |

## Compartir la espera de un comando local (BEG-001)

Primera entrega utilizable: ejecutar un trabajo largo vigilado por otro cliente local sin enviar teclas al comando ni exponer argv, stdin o entorno.

```bash
cargo build --release
./target/release/begira run -- sleep 30
```

Al iniciar imprime una única instrucción de descubrimiento local (socket Unix con permiso `0600`) en la que cada operación va etiquetada por clase (BEG-072, sección siguiente). Desde otra shell:

```bash
# CONSULTA (observador, solo lectura; no escribe en el comando):
curl --unix-socket $SOCK http://localhost/status   # 200 {"state":"running"}
curl --unix-socket $SOCK http://localhost/wait     # 200 al terminar; bloquea hasta entonces
# REVOCACIÓN (propietario; retira el acceso, no es una consulta):
curl -X DELETE --unix-socket $SOCK http://localhost/revoke  # 200 {"state":"revoked"}
```

Contrato de estos tres ejemplos: `/status` responde `200` con `{"state":"running"}` en curso y, tras terminar, el resultado conservado (`{"state":"finished","outcome":"success","code":0}`, `outcome":"exit_code"` con su `code`, o `outcome":"signal"` con su `signal`); `/wait` responde ese mismo JSON al terminar el comando (bloquea hasta entonces salvo `?timeout_ms=N`) y no tiene ningún efecto sobre el hijo; `DELETE /revoke` responde `200 {"state":"revoked"}`, des-enlaza el socket (la referencia caduca: las conexiones nuevas ya no encuentran la ruta) sin matar el comando en modo normal. Errores comunes de cualquier ruta publicada: `404 {"error":"not_found"}` si la ruta no existe, `405 {"error":"method_not_allowed"}` si el método no es el admitido por esa ruta y `400 {"error":"bad_request"}` ante parámetros inválidos. El primer plano sale con el código del comando (`128+señal` si muere por señal). Sin dependencias externas: solo `std` de Rust.

## Propietario, observador y escritura consentida (BEG-072)

Antes de probar una sesión conviene distinguir quién hace qué. El **propietario** es quien comparte su sesión (`begira run`); el **observador** la consulta sin tocarla. Con `--pty` existe además una única escritura hacia la terminal, y es siempre consentida y revocable. La ayuda (`begira help`), el anuncio de descubrimiento de `run` y esta sección separan las tres clases con el vocabulario ya existente; no se añadió ninguna opción a la CLI.

| Clase | Quién | Operaciones (vocabulario existente) | Resultado y errores | Efecto |
| --- | --- | --- | --- | --- |
| **CONSULTA** | Observador | `GET /status`, `/wait`, `/process`, `/pressure`, `/screen`, `/events`, `/evidence`, `/marks`, `/domain/operations`, `/v1/obi/status`; subcomandos `status`, `wait`, `screen`, `process`, `events`, `evidence`…; MCP `get_*` (BEG-020); consumo de Shoulder solo-GET (BEG-006); `remote query` invitado (BEG-036) | JSON de estado/pantalla/eventos (ver cada sección). Sin `--pty`: `409 {"error":"pty_not_enabled"}` en `/screen`, `/events`, `/guide*`, `/uat*`, `/turn*` y `/resize`. Cursor de `/events` adelantado: `409 {"error":"cursor_ahead"}` | Ninguno sobre el hijo ni la PTY: no escribe teclas. `/wait` y `/events?timeout_ms=` solo esperan. Excepción declarada: `GET /guide`, `GET /uat` y `GET /uat/report` **evalúan** el paso contra pantalla y avisos y, al acreditar la condición, avanzan el registro de la guía/UAT en el supervisor (una sola vez por paso); cambian ese registro, nunca la PTY. Lo tecleado por otros nunca entra en la vista del observador |
| **CONTROL LOCAL** | Propietario | `POST /guide/start|hint|pause|resume|abandon` (`begira guide --start/--hint/--pause/--resume/--abandon`); `POST /uat/start`, `POST /uat/help`; `POST /mark`, `DELETE /mark`; `POST /resize`; `finding save/delete`; `pressure pause/resume`; `POST /domain/capabilities`, `POST /domain/facts`; `POST /v1/traces` | JSON de la operación; salida 0 solo con HTTP 200 en los clientes. Errores: `409 guide_already_active` (ya hay guía viva), `409 guide_not_started`, `409 guide_finished`, `409 pty_not_enabled` sin `--pty`, `400 bad_request` | Cambia el estado del supervisor o su almacén local (crea la guía/UAT, congela o descarta una marca, redimensiona, guarda o borra un hallazgo, anota un hecho, ingiere trazas), pero **nunca teclea en la PTY**: `guide --start` muestra la propuesta sin ejecutarla. Antes de copiar una de estas órdenes, cuenta con ese cambio en la sesión |
| **REVOCACIÓN** | Propietario | `DELETE /revoke` (`begira revoke`); `POST /turn/revoke` (revocar el turno); `remote revoke` / `DELETE /remote/invite` (revocar una invitación) | `DELETE /revoke` responde `200 {"state":"revoked"}`; revocar el turno cancela lo no enviado; revocar una invitación cierra nuevas consultas remotas | `/revoke` des-enlaza el socket (referencia caduca) sin matar el comando en modo normal; con `--pty`, al cerrar el máster el hijo puede recibir `SIGHUP`. Revocar el turno no deshace lo ya enviado. `shoulder disconnect` **no** es revocación del servidor: solo invalida el acceso local del consumidor y la sesión original sigue |
| **ESCRITURA CONSENTIDA** | Propietario, o delegado con turno | Turno delegado (BEG-022): `begira turn grant/effect/reconcile/return`, rutas `/turn/*`. Tecleo humano local (BEG-055): la terminal propia de quien lanzó `run --pty` | `grant` responde token+generation una vez; `effect` queda `uncertain` hasta `reconcile applied\|not_applied`. Errores `409`: `turn_held`, `stale_revision`, `foreground_changed`, `uncertain_pending`, `stale_seq`, `destination_mismatch`, `action_mismatch`, `no_turn`; `500 foreground_unknown` (falla cerrado, sin enviar); `400 bad_request` ante parámetros inválidos; sin `--pty`, `409 pty_not_enabled` | Escribe en la PTY solo tras revalidar arriendo, destino, acción, revisión, secuencia, vencimiento y programa en primer plano (tope de 512 bytes por efecto). Lo tecleado no se comunica a los observadores: fuera de pantalla, replay y evidencia (solo metadatos) |

Dos precisiones para no prometer de más. Primera: en el socket local la separación es por rol e intención, no por autenticación por cliente —el socket nace `0600` y quien tenga acceso local a esa ruta (el mismo usuario) puede llamar cualquier ruta publicada, incluida la revocación; el titular de un turno se autodeclara (su nombre queda como actor desconocido en la evidencia, nunca inventado). Segunda: la lectura estricta sí es estructural donde no hay socket del propietario —MCP (BEG-020, solo `get_*`), el remoto invitado (BEG-036, solo consulta; cualquier escritura responde `read_only`) y el adaptador de Shoulder (BEG-006, solo GET sobre rutas conocidas, con `run`/`send-keys` deshabilitados) no exponen verbo de escritura. El resto de rutas POST del socket (marcar, redimensionar, guía, hallazgos, dominio, trazas) es control local del propietario sobre el supervisor: actúa sobre la sesión, pero no teclea en la PTY. Y al revés: `GET /guide`, `GET /uat` y `GET /uat/report` parecen consultas puras, pero evalúan y pueden avanzar el registro de la guía/UAT; la ayuda y el anuncio los etiquetan como «consulta que evalúa» para que lo sepas antes de copiarlos. El anuncio de `run` muestra la ruta del socket una sola vez (`SOCK=…`) y refiere todas las órdenes a `$SOCK`, sin repetir la ruta en cada ejemplo.

Demostración en dos terminales (la respuesta real de cada ejemplo se verificó contra las rutas publicadas; el procedimiento y sus salidas están en la entrega de BEG-072). Terminal del propietario, que arranca una sesión observada cuya shell anuncia cada línea que recibe:

```bash
begira run --pty --cols 80 --rows 24 -- sh -c 'while IFS= read -r line; do printf "ORDEN:%s\n" "$line"; eval "$line"; done'
# el anuncio etiqueta consulta / revocación / escritura consentida y la ruta $SOCK
```

Terminal del observador, solo consulta por curl sobre ese socket:

```bash
curl --unix-socket $SOCK http://localhost/status            # CONSULTA: 200 {"state":"running"}
curl --unix-socket $SOCK http://localhost/screen            # CONSULTA: 200 instantánea JSON (gen, cursor, líneas)
curl --unix-socket $SOCK 'http://localhost/events?since=0'   # CONSULTA: 200 eventos retenidos desde el cursor
curl --unix-socket $SOCK http://localhost/turn              # CONSULTA: 200 {"state":"none",...} (sin token ni contenido)
curl --unix-socket $SOCK http://localhost/nope              # error: 404 {"error":"not_found"}
```

Y la escritura consentida, ya como propietario/delegado y no como observador: se concede el turno único con la revisión vigente de la pantalla (`rev=GEN`), un segundo `grant` responde `409 turn_held`, el `effect` deja el envío incierto hasta reconciliar `applied` observando la pantalla —donde aparece el efecto `ORDEN:`— y `return` cierra el arriendo; revocar el acceso (`DELETE /revoke`, clase revocación) es lo último, porque des-enlaza el socket. El tecleo humano en la primera terminal es el otro camino de escritura consentida (BEG-055) y tampoco sale hacia el observador. Sin `--pty` no hay escritura consentida posible: `/screen`, `/events` y `/turn*` responden `409 pty_not_enabled` y `/status` sigue consultable.

Caducidad del anuncio, en las dos sesiones contrarias (BEG-104): **con observador**, mientras la sesión vive el anuncio sigue siendo válido —fijado una vez con `SOCK=<ruta>`, cada consulta del observador responde sobre el mismo socket y ninguna cambia la sesión—. **Desconectada**, tras `DELETE /revoke` el socket se des-enlaza: la ruta deja de existir y cualquier `curl` nuevo con ese `$SOCK` falla al conectar (la referencia caducó), aunque el comando siga ejecutándose en modo normal. Ese es el «antes de copiar» de cada orden: consulta (sin efecto, salvo la evaluación declarada de `/guide` y `/uat`), control (cambia el supervisor, no la PTY), revocación (caduca el anuncio) y escritura consentida (solo el turno, solo con `--pty`).

Contraste con Shoulder conservando la sesión original (BEG-006): contra una sesión de Shoulder ya compartida en lectura y autorizada, `begira shoulder discover/screen/status/output/wait` consume solo GET sobre las rutas conocidas de la guía y `disconnect` invalida únicamente el acceso local —la sesión original permanece intacta y sigue sirviendo tras desconectar—. En esta máquina Shoulder no está instalado, así que el contraste ejecutado para BEG-072 (como el de BEG-006) se hizo contra un **doble fiel etiquetado** como tal: un stub local que implementa el contrato de la guía en su variante compatible y registra todas las peticiones (cero no-GET); el contraste contra una instalación real autorizada queda pendiente de una máquina que la tenga, siguiendo el mismo procedimiento.

## Marcar «aquí me he perdido» (BEG-005)

Cuando pides ayuda, el instante relevante suele haber pasado. La ventana de evidencia conserva solo en memoria —nunca en disco— hasta 30 segundos de metadatos depurados de la sesión (límite de bytes y contador de pérdidas incluidos), sin grabar la sesión entera ni prometer historia anterior a su inicio.

```bash
begira mark     --socket $SOCK          # congela la ventana («aquí me he perdido»)
begira evidence --socket $SOCK          # instancia, época, hechos retenidos y pérdidas
begira discard  --socket $SOCK --id 1   # descarta la marca 1 y libera su copia
curl -X POST --unix-socket $SOCK http://localhost/mark
```

Cada hecho conserva fuente, instancia, época, secuencia y actor conocido (o `unknown` explícito). Reinicios, cambios de instancia y huecos por rotación se denuncian como huecos o truncamiento en la propia marca: nunca se reconstruye una historia que no encaja. Al salir el supervisor, la ventana desaparece con el proceso. Por ahora la ventana se alimenta de las transiciones del supervisor; la alimentación desde la terminal interactiva está en la sección siguiente (BEG-002).
## Terminal interactiva observada (BEG-002)

Con `--pty`, el comando nace en una PTY elegida por Begira y su pantalla visible se puede consultar sin recorrer el historial:

```bash
begira run --pty -- sh -c 'make -j4'           # PROPIETARIO: o tu editor/compilación
curl --unix-socket $SOCK http://localhost/screen          # CONSULTA: 200 instantánea JSON
curl --unix-socket $SOCK "http://localhost/screen?since=N" # CONSULTA: 200 solo filas modificadas desde N
begira screen --socket $SOCK                  # CONSULTA: o el subcomando cliente
begira resize --socket $SOCK --cols 120 --rows 40  # CONTROL LOCAL del propietario: 200 {"cols":120,"rows":40,"gen":N}
```

La instantánea incluye generación, tamaño, cursor (posición y visibilidad), pantalla alternativa activa y filas de texto. El diff desde una generación responde solo las filas tocadas después; si la base ya no sirve (resize, cambio de pantalla, reseteo o pausa) lo marca con `snapshot_required:true` y entrega la instantánea completa. Al salir de una TUI se restaura la pantalla principal (y el cursor guardado con el modo 1049). Contrato: `GET /screen` responde `200` con esa instantánea o diff; sin `--pty`, `409 {"error":"pty_not_enabled"}`. `POST /resize?cols=N&rows=M` (control local, no teclea) responde `200 {"cols":N,"rows":M,"gen":G}` y redimensiona PTY y modelo (el hijo recibe `SIGWINCH`); sin `--pty` responde el mismo `409`, con dimensiones fuera de `1..=1000` responde `400 {"error":"bad_request"}`, y si el ioctl falla, `500 {"error":"resize_failed"}`. Los límites completos del adaptador PTY (creación, escritura acotada en la capa de turno, espera cacheada y primer plano) están en la cabecera de `src/pty.rs`.

Garantías de la vista:

- **Entradas privadas fuera.** Solo entra la salida de la PTY en la vista; la esclava nace sin ECHO, así el eco de lo tecleado tampoco entra. Escribir hacia ella solo es posible como escritura consentida (BEG-072): el turno delegado y revalidado de BEG-022 o el tecleo humano local de BEG-055 —ninguna ruta de consulta escribe, y lo escrito no se comunica a los observadores—. Tampoco se exponen argv ni entorno. Límite: si el propio programa hijo reactiva ECHO, su eco sería indistinguible de su salida.
- **Zona no depurable = pausa.** Cadenas opacas DCS/APC/PM/SOS (p. ej. gráficos kitty/sixel) congelan la proyección y la marcan (`paused:true`, `pause_reason`); se reanuda con un reseteo completo o al salir de la pantalla alternativa. Nunca se inventa texto.
- **El visor no ejecuta nada.** El modelo consume las secuencias y el JSON devuelve solo texto escapado; la carga de un OSC (p. ej. el portapapeles de OSC 52) nunca entra en la vista.

Sin dependencias externas: PTY vía `/dev/ptmx` + FFI mínimo a libc y un modelo VT propio acotado a ese subconjunto (los atributos SGR no se exponen: la vista es solo texto). Límite del modo PTY: revocar y salir cierra el máster, así que el hijo puede recibir `SIGHUP` al quedarse sin terminal (en modo normal la revocación no toca al comando, como en BEG-001).

## Consumir una sesión de Shoulder ya compartida en lectura (BEG-006)

Si ya compartes una terminal con [Shoulder](https://github.com/boldsoftware/shoulder) en modo de solo lectura, puedes mirarla desde Begira sin arrancar una segunda terminal:

```bash
begira shoulder discover --url http://127.0.0.1:7357/<TOKEN>   # guía: origen, versión si consta, operaciones
begira shoulder screen   --url http://127.0.0.1:7357/<TOKEN>   # pantalla actual (capture-pane)
begira shoulder status   --url http://127.0.0.1:7357/<TOKEN>   # estado JSON
begira shoulder output   --url http://127.0.0.1:7357/<TOKEN>   # salida incremental
begira shoulder wait     --url http://127.0.0.1:7357/<TOKEN> --idle
begira shoulder disconnect --url http://127.0.0.1:7357/<TOKEN> # invalida el acceso local; la sesión sigue
```

El adaptador es de solo lectura estricta: la guía se trata como datos (nunca se ejecuta lo que sugiera), antes de consumir comprueba identidad, alcance de lectura y versión si consta (una guía incompatible no se consume y se dice por qué), y solo emite `GET` sobre las rutas locales conocidas (`capture-pane`, `status`, `output`, `wait`). Toda capacidad desconocida o de escritura (`run`, `send-keys`) aparece deshabilitada y jamás se invoca. Desconectar no envía nada al servidor: invalida el acceso local del consumidor y la sesión original permanece intacta. Transporte TCP por loopback o socket Unix (`--unix-socket RUTA --url http://shoulder/<TOKEN>`). Sin dependencias nuevas: solo `std`.

El contraste de esta entrega se hizo contra un servidor stub local que implementa el contrato de la guía en dos variantes (compatible e incompatible) y registra todas las peticiones (cero no-GET); Shoulder no está instalado en esta máquina y el contraste contra una instalación real autorizada queda pendiente.

## Explicar el resultado de una ejecución de PipelineK (BEG-016)

El observador de PipelineK puede terminar con código cero aunque el job haya fallado (`pipelinek events --typed --follow` sale 0 al alcanzar el `RunFinished`, falle o no el job), así que el código del lector no es la fuente de verdad: **el resultado es el `outcome` del `RunFinished` de la ejecución seguida, filtrado por `runId`**.

```bash
begira pipelinek explain --run <RUNID> --db <journal.db>          # resultado desde el RunFinished
begira pipelinek follow  --run <RUNID> --db <journal.db>          # avisos en streaming, una vez por evento
begira pipelinek excerpt --run <RUNID> --db <journal.db> --control-dir <dir>  # consola del paso fallido, bajo demanda
```

`explain`/`follow` imprimen JSON con `state` (`finished`/`interrupted`), `outcome` (solo del `RunFinished`; `null` sin terminal propio, aunque el lector salga con 0), `reader_exit` como dato separado y los cursores de eventos y consola, independientes. Si el lector cae antes del terminal, el seguimiento queda `interrupted` (código 3); al reanudar con el mismo `--state`, el cursor persistido evita el segundo aviso del mismo evento. El extracto del paso fallido (depurado de escapes y acotado) solo se entrega al pedir `excerpt`. Códigos: 0 éxito confirmado, 1 fallo confirmado u otro error, 2 uso, 3 seguimiento interrumpido. Solo verbos de lectura de PipelineK (`events`, `console`); no relanza jobs. Sin dependencias nuevas: solo `std` (parseo mínimo acotado a los campos necesarios).

## Avisar del fin de un comando en una shell interactiva (BEG-003)

La shell sobrevive a cada orden, así que su salida no es la señal de fin de un comando. Begira observa pasivamente su salida (sin cambiar su perfil ni escribirle nada) y registra avisos con **origen y certeza** explícitos, entregados desde un cursor sobre los eventos retenidos en la sesión:

| Origen | Certeza | Código |
| --- | --- | --- |
| Marca OSC 133 `133;D;<code>` (FinalTerm) | `certain` | el de la marca, o `null` si la marca no lo trae |
| Patrón configurado (`--end-pattern`) | `indication` | `null` siempre |
| Silencio de 5 s (`--silence-ms` para ajustar) | `indication` | `null` siempre |
| Retorno del prompt (`--prompt-pattern` o `133;A` sin `D`) | `indication` | `null` siempre |

```bash
curl --unix-socket $SOCK 'http://localhost/events?since=0&timeout_ms=60000'
begira events --socket $SOCK --since 4 --timeout-ms 60000
```

Cada aviso relaciona comienzo y fin cuando hay marca `133;C` (`started_seq` + `command_id` compartidos). La entrega es **exactamente una vez por cursor**: un evento rápido acaecido entre la consulta del cursor y la suscripción queda retenido y no se pierde; cancelar o dejar vencer una espera no consume eventos futuros no entregados, y repetir desde el cursor avanzado no duplica avisos. Si la retención (1024 eventos, solo en memoria) expulsa eventos anteriores a tu cursor, la respuesta lo declara (`truncated:true`); un cursor por delante responde `409 cursor_ahead`. Sin `--pty`, `/events` responde `409` como `/screen`: la salida del proceso sigue siendo cosa de `/wait`.

Límites declarados: sin marcas ni patrón de prompt, el comienzo de un ciclo se infiere de la primera salida visible y el silencio solo cierra ciclos abiertos — son indicios, nunca éxito. Un comando totalmente silencioso sin marcas solo se delata si el prompt (o el patrón) vuelve a aparecer.

## Compartir solo la pestaña elegida en el navegador (BEG-007)

Prueba la aplicación abierta en tu perfil habitual sin exponer otras pestañas ni arrancar un navegador paralelo: extensión MV3 (`extension/`) más anfitrión Native Messaging en lectura (`begira tab-host`, frames LE+JSON por stdio). Detalle completo en [extension/README.md](extension/README.md).

```bash
cargo build --release
extension/install-host.sh --extension-id <ID_DE_LA_EXTENSION>   # ver extension/README.md
```

Tras un gesto explícito en el panel («Compartir esta pestaña»), la sesión recibe solo cambios de **ruta, foco y control** de esa pestaña, ese origen y ese documento. Otra pestaña, un iframe no autorizado, un cambio de origen o cualquier navegación invalidan el permiso al instante (sin gesto no hay observación; el anfitrión rechaza además cualquier clave fuera de la lista cerrada). El panel muestra origen, documento y capacidades observadas, y «Dejar de compartir» revoca de inmediato. Nunca cruzan valores de formulario ni cuerpos de red: el observador ni siquiera escucha `input`/`change`.

El contraste automatizado (arnés Node con `chrome.*` simulado contra el anfitrión real, más integración Rust por stdio) cubre los casos adversos; el paso manual en Chrome real con dos orígenes queda pendiente de sesión gráfica — comando exacto en [extension/README.md](extension/README.md).

## Guiar un diagnóstico de un paso cada vez (BEG-004)

La guía es una máquina de pasos **local**: su estado vive en el supervisor de la sesión (con `--pty`), no en el cliente ni en ningún agente. Si el proveedor de IA deja de responder —o cambia quién está mirando—, cualquier cliente puede seguir consultándola por el mismo socket y encontrará el mismo paso y el mismo historial.

En cada paso la guía muestra **una sola propuesta** (el texto que la persona puede teclear ella misma), su **efecto esperado** y la **condición observable** para avanzar. Begira **nunca escribe en la terminal ni ejecuta la propuesta**: observa el resultado en la pantalla (BEG-002) y en los avisos (BEG-003) y decide el avance solo cuando la condición se acredita.

```bash
begira guide --socket $SOCK --start --expected-dir /ruta/al/proyecto  # CONTROL local: crea la guía en el supervisor y muestra la propuesta (no la teclea)
begira guide --socket $SOCK            # CONSULTA QUE EVALÚA: comprueba el paso y, si la condición se acredita, avanza un paso en la guía (sin escribir en la PTY)
begira guide --socket $SOCK --hint     # CONTROL local: pista sin avanzar el paso
begira guide --socket $SOCK --pause    # CONTROL local: congela la evaluación
begira guide --socket $SOCK --resume   # CONTROL local: reanuda en el MISMO paso
begira guide --socket $SOCK --abandon  # CONTROL local: termina la guía (sin propuesta)
```

El avance exige la condición, no la apariencia: la condición se comprueba sobre líneas completas de pantalla, nunca sobre subcadenas. Que el error de `ls` mencione `Cargo.toml` **no** acredita el manifiesto; lo acredita una línea que sea exactamente `Cargo.toml`, venga de la propuesta (`ls Cargo.toml`) o de una **acción equivalente** (`ls` a secas): la máquina no ve lo tecleado, solo el resultado acreditado (`via:"condition_met"`).

El recorrido de referencia, `locate-project`, distingue explícitamente: carpeta incorrecta (`not_satisfied`/`path_mismatch`: hay otra ruta en pantalla), manifiesto ausente (`not_satisfied`/`missing_manifest`) y comando aún pendiente (`pending`/`command_running` si un ciclo abierto según BEG-003 no terminó; `pending`/`awaiting_command` si aún no hay evidencia). Un fin consumido sin acreditar la condición es `not_satisfied`/`finished_without_condition`, y la vista conserva el último aviso en `last_notice` con su origen, certeza y código o `null`: un indicio nunca se presenta como éxito cierto. Cada evaluación avanza como máximo un paso; pista, pausa y abandono no repiten órdenes ya dadas (el historial registra cada paso una sola vez y el acuse de `--hint` —`verdict=hint`— no abre una orden nueva). Ojo antes de copiar: `--start` es **control** (nace la guía; con una viva responde `409 guide_already_active` y solo sustituye a una terminal) y la consulta sin acción **evalúa** (puede avanzar la guía), aunque ninguna de las dos escribe en la PTY. Sin `--pty`, las rutas `/guide*` responden `409` (`pty_not_enabled`); sin guía creada, `409 guide_not_started`; reiniciar una guía viva, `409 guide_already_active`. Solo se sustituye una guía en estado terminal (completada o abandonada).

Límites declarados: hoy existe un solo recorrido (`locate-project`: carpeta → manifiesto → toolchain). Los marcadores de contradicción del manifiesto cubren el error de `ls` en C y es_ES; la condición exacta (línea completa) no depende del idioma. Si la pantalla es pequeña y las líneas acreditadas ruedan fuera de la vista, la guía deja de verlas: hay que volver a dejar la evidencia en pantalla, como haría mirar la terminal.

## Agente externo en solo lectura por MCP (BEG-020)

`begira mcp --socket RUTA` es un servidor MCP por stdio (JSON-RPC 2.0 por líneas) que ofrece a un agente externo ya en marcha **solo el contexto de una operación**: la sesión de Begira fijada al arrancar el servidor. El cliente que lo lanza es el propio agente (su configuración `mcpServers` ejecuta este comando); Begira no hereda herramientas del sistema ni del entorno, y el servidor no acepta ninguna ruta, sesión ni destino como argumento en tiempo de ejecución.

Protocolo declarado: MCP `2025-06-18` (la negociación de `initialize` acepta también `2025-03-26` y `2024-11-05`; ante otra versión se responde con la declarada). Ciclo de vida: `initialize` → `notifications/initialized` → `tools/list` / `tools/call`, con `ping` en cualquier momento. Ejemplo mínimo de configuración en un cliente MCP:

```json
{
  "mcpServers": {
    "begira": {
      "command": "/ruta/a/begira",
      "args": ["mcp", "--socket", "/ruta/al/socket.sock"]
    }
  }
}
```

Herramientas expuestas (todas `get_*`/`list_*`, anunciadas `readOnlyHint: true`): `begira_get_status` (estado), `begira_get_changes` (eventos desde un cursor `since`, reutilizando la retención de BEG-003), `begira_get_screen` (pantalla o diff por generación si hay PTY, BEG-002), `begira_get_evidence` (resumen de la ventana de BEG-005), `begira_list_marks`, `begira_get_mark` (detalle congelado de una marca) y `begira_get_domain_operations` (correlación de BEG-015). No hay ningún verbo de actuación: nada ejecuta, escribe en la terminal, crea/descarta marcas, redimensiona, revoca ni controla la sesión; eso sigue siendo del operador por el socket y los subcomandos CLI.

Sin suscripciones: las novedades se recuperan pidiendo desde el cursor (`next_cursor` de cada respuesta). Cada resultado serializa como máximo **65536 bytes** de texto; si no cabe, se recortan elementos por el final declarando `budget.truncated` y `budget.omitted_items`, y en `begira_get_changes` el cursor devuelto retrocede al último evento entregado (recuperar lo omitido es repetir la llamada desde ahí). Los huecos propios de la sesión (truncamientos y pérdidas de BEG-003/BEG-005) viajan en `data` tal como los declara el supervisor. La identidad de la sesión queda fijada al arrancar (instancia de la evidencia): si la referencia caduca —sesión revocada, socket retirado o sustituido por otra sesión— cada herramienta responde `session_unavailable` en vez de datos de otra sesión. Sin PTY, `begira_get_changes` y `begira_get_screen` responden el error declarado `pty_not_enabled`.

Todo texto procedente de la aplicación observada (pantalla, salida, evidencia) entra y sale como dato JSON escapado: aunque pida más permisos o contenga instrucciones, jamás se interpreta ni se ejecuta. La guía de `instructions` del handshake lo declara igual, pero la garantía es estructural: el servidor solo sabe leer siete rutas GET de un socket.

Límites declarados: una instancia de `begira mcp` sirve una única sesión (otro agente/sesión necesita otro proceso); el recorte por presupuesto de pantalla pierde filas declaradamente (en cambios por cursor no pierde ninguno: solo reparte en varias llamadas). El contraste del DoD (handshake, cursor, marca, dos ámbitos, referencia caducada y contenido engañoso) se hizo con un arnés cliente propio por stdio (`tests/mcp_stdio.rs`), porque esta máquina no tiene instalado ningún SDK de cliente MCP; el arnés ejerce el bucle de alambre real contra procesos `serve` y `mcp` reales.

## Motivo de un rechazo desde un servicio autorizado por MCP (BEG-021)

Un servicio autorizado puede aportar el motivo de un rechazo que no aparece en pantalla. `begira mcp-query` actúa como **cliente** MCP (stdio, JSON-RPC 2.0 por líneas, protocolo declarado `2025-06-18`, el mismo que BEG-020) frente a un servidor **externo** elegido y declarado explícitamente por la persona tras `--` —nunca descubierto por escaneo— y lee **un** recurso autorizado (`resources/read`). Begira no se conecta a su propio servidor MCP (BEG-020) ni a ninguna instancia Begira.

```bash
begira mcp-query --socket $SOCK --server-id srv-a --expect-name scope-svc \
  --expect-version 1.0 --resource app://rejections/op-9 \
  --instance inst-1 --object obj-9 --operation op-9 \
  -- /ruta/al/servidor-externo [argumentos...]
```

Antes de asociar nada se verifica, en este orden: que el servidor seleccionado no sea ambiguo (dos declaraciones con el mismo id no llegan a conectar), que no sea el propio Begira (identidad esperada `begira`, programa declarado = este binario, o `serverInfo.name == begira` al conectar), que la identidad respondida (`serverInfo`) sea exactamente la esperada, y que el `uri` devuelto y los campos `instance`/`object`/`operation`/`kind` del payload coincidan con lo seleccionado. La respuesta se filtra por una lista cerrada de campos autorizados (`instance`, `object`, `operation`, `kind`, `motive`, `code`); el resto se descarta conservando solo sus nombres en `dropped_fields`. Si todo verifica, el hecho entra en la sesión por la ingesta de dominio de BEG-015 (`POST /domain/facts`: en la ventana queda como `Source::Domain`) y la salida conserva la procedencia completa (servidor, recurso, instancia, objeto, operación y versión de protocolo). Si algo no verifica, el resultado queda **sin asociar** con la evidencia de la discrepancia —y el motivo del servidor equivocado no se filtra al hecho—; si el servidor cae o responde mal, el fallo es un hecho declarado (`associated:false`) y la sesión sigue intacta. Este cliente jamás envía `tools/list`, `tools/call` ni `resources/list`: ningún catálogo ajeno se pide, se federan herramientas ni se publica de forma transitiva (el resultado entra como hecho, no como herramientas propias); el log de métodos del servidor stub en los tests lo acredita.

Límites declarados: la comprobación anti-bucle es por ruta/nombre del programa e identidad declarada, no criptográfica; solo payloads JSON en `contents[0].text` (sin `blob`); el motivo viaja en la salida declarativa del cliente además de entrar el `kind` en la correlación del supervisor (que no almacena textos libres ajenos, como el resto de BEG-015). El contraste del DoD —dos servidores de lectura por stdio con los mismos IDs de objeto y ámbitos distintos, una respuesta malformada, la caída y el intento de autoconexión— se hizo con servidores stub externos en procesos separados (`tests/fixtures/mcp_stub.py`, `tests/mcp_client.rs`).

## Conversar con un agente ACP y cancelar desde Begira (BEG-023)

`begira acp` es un **cliente del Agent Client Protocol v1** (JSON-RPC 2.0 por líneas sobre el stdio del agente) frente a un agente configurado explícitamente por la persona tras `--` —sin descubrimiento— para pedir una explicación sin cambiar de herramienta y poder detener al agente. Esquema contrastado contra la fuente pública ([agentclientprotocol.com/protocol/v1](https://agentclientprotocol.com/protocol/v1/): inicialización, sesión y turno de prompt): `initialize` (`protocolVersion: 1`, entero) → `session/new` → `session/prompt`, con `session/update` y `session/request_permission` en sentido contrario y `session/cancel` como notificación.

```bash
begira acp --prompt "explica el fallo" --timeout-ms 10000 -- /ruta/al/agente
begira acp --prompt "explica el fallo" --cancel-after-ms 2000 -- /ruta/al/agente
begira acp --prompt "explica el fallo" --socket $SOCK --with-mcp-context -- /ruta/al/agente
```

**Negociación y degradación (AC#1, AC#3).** Al arrancar se negocia la versión y las capacidades (`agentCapabilities`, `agentInfo`, `promptCapabilities`, transportes MCP, claves de `sessionCapabilities`). Begira declara `fs` y `terminal` en falso y responde con `-32601` a cualquier `fs/*`/`terminal/*` del agente, sin ejecutar nada. Si el agente responde otra versión mayor que `1`, no se abre sesión alguna —ni `session/new`, sin modo ACP a medias—: la salida declara `state:"degraded"` con el motivo y la sesión HTTP de Begira sigue disponible intacta (este cliente no la escribe nunca). Salidas: `0` turno completado, `3` cancelado, `1` degradado/no disponible, `2` uso.

**Contexto MCP acotado solo si es compatible.** Solo cuando la persona pasa `--socket RUTA --with-mcp-context` **y** el agente declara compatibilidad en `_meta."begira.mcpContext": true` (punto de extensión previsto por ACP) se ofrece en `mcpServers` de `session/new` exactamente un servidor stdio: la superficie de lectura de BEG-020 (`begira mcp --socket RUTA`). Sin declaración mutua, ACP continúa sin contexto MCP. Jamás se depende del transporte experimental MCP-sobre-ACP: nunca se envían entradas `http`/`sse`.

**Presentación de turnos en tres clases distinguibles (AC#2).** La salida es JSONL y cada entrada lleva su clase: `proposal` (lo que el agente propone: `agent_message_chunk`, `tool_call`, `plan`…), `permission_request` (`session/request_permission`, con la herramienta propuesta y sus opciones; requiere decisión humana —por defecto se deniega con `reject_once` o `cancelled`, nunca se auto-aprueba (`allow_always` jamás se selecciona) y Begira no ejecuta acción alguna en nombre del agente; solo `--permission allow-once`, decisión explícita de la persona, responde `allow_once`) y `result` (`tool_call_update` y el desenlace `stopReason` del turno). La negociación y el resumen final van como `system`, y el resto de `session/update` como `notice`, sin mezclarse.

**Cancelación sin turno nuevo.** `--cancel-after-ms N` envía una única notificación `session/cancel` y después solo espera el `stopReason:"cancelled"` del prompt pendiente: el único `session/prompt` de la ejecución ya se había enviado, así que ningún turno nuevo se inicia automáticamente (`turns_sent:1`, `new_turn_started:false` en el resumen).

**Observador estricto y su límite.** Begira no da FS ni terminal al agente, pero las capacidades externas **del agente** (herramientas/FS/sistema fuera de la conversación) solo se conocen por declaración: la extensión `_meta."begira.externalCapabilities"` y los transportes `mcpCapabilities.http/sse` anunciados. Si declara alguna, la negociación lista `observer_limit` (`agent_external_capability_not_isolated:<capacidad>`), marca `strict_observer:false` y Begira no lo ofrece como observador estricto. `strict_observer:true` significa «nada declarado y Begira no le da FS/terminal», nunca una garantía sobre el interior del agente.

Límites declarados: un turno por ejecución (sin `session/load`, modos ni modelos); solo bloques de texto en el prompt; el texto presentado por entrada se acota (con `text_truncated` declarado); la compatibilidad MCP mutua usa la extensión `_meta` documentada (el esquema ACP no tiene un campo estándar para declarar «acepto servidores stdio», que es la línea base de `session/new`). El contraste del DoD —agente stub compatible (propuesta visible, permiso no auto-aprobado, cancelación que detiene sin turno nuevo), agente incompatible (degradación limpia con la sesión HTTP viva) y contexto MCP solo si compatible— se hizo con un agente stub en proceso separado (`tests/fixtures/acp_stub.py`, `tests/acp_client.rs`); no hay un agente ACP real instalado en esta máquina contra el que contrastar.
## Explicar una espera local sin inspeccionar proyectos vecinos (BEG-028)

Cuando varios proyectos compiten en la misma máquina, «sigue ejecutando» no basta: hace falta saber si la instancia observada sigue viva y qué presión soporta **su grupo**, sin cotillear en los procesos de los demás. `GET /process` (y `begira process --socket $SOCK`) responde eso solo para el hijo que el propio supervisor lanzó —nunca escanea `/proc` ni acepta un pid externo—:

```bash
begira process --socket $SOCK   # o curl --unix-socket $SOCK http://localhost/process
```

La identidad de la instancia es `(pid, tiempo de arranque, ámbito cgroup v2)`, nunca el pid solo. Cada consulta relee el arranque (campo 22 de `/proc/<pid>/stat`) y el ámbito (`/proc/<pid>/cgroup`): si el arranque coincide, la misma instancia sigue viva (`alive`; si cambió de grupo, `scope_changed:true` y la presión se lee del grupo actual); si el proceso ya no está, `finished`; si el pid vive con otro arranque, el kernel lo reutilizó —se declara `replaced` con `pid_reused:true` y **no** se sigue al ocupante nuevo (su grupo ni siquiera se lee). La presión es PSI de cgroup v2 (`cpu`/`memory`/`io`, líneas `some`/`full`) del ámbito elegido, con el origen `cgroup_v2:<ámbito>` y el incremento de cada `total` desde la primera observación de la sesión: es presión **del grupo**, jamás atribuida automáticamente a la orden observada (el campo `attribution` lo dice en cada respuesta). Sin permisos o sin PSI legible se conserva el estado básico de la sesión (`running`/`finished` con su resultado) y el campo afectado se declara no disponible con su motivo cerrado (`psi_missing`, `psi_unreadable`, `psi_parse_error`, `scope_unavailable`, instancia `unknown`); en ningún caso se leen `cmdline`, `environ` ni rutas de proceso alguno —ni siquiera del propio hijo más allá de pid, arranque y ámbito—. Adaptador sin privilegios: solo lecturas permitidas a nuestro usuario; nada de elevar permisos ni de tocar cgroups del sistema (solo leerlos). Sin dependencias nuevas: solo `std`.

El contraste del DoD se hizo en tres capas: dos sesiones reales concurrentes con salidas aisladas por socket (tests de integración), reutilización simulada de PID y dos grupos con presiones distintas en árboles `/proc`+cgroup falsos inyectados (tests unitarios de `src/process.rs`), y sesiones reales bajo dos ámbitos `systemd-run --user --scope` distintos consultadas en esta máquina Bazzite.

## Ver un servicio sin SDK mediante un productor OBI separado (BEG-030)

Algunas aplicaciones observadas carecen de instrumentación, pero Begira **no instala sondas de kernel ni eleva privilegios**: consume la telemetría de un productor OBI separado y autorizado (un exportador OTLP/JSON externo que la persona operadora despliega fuera de Begira) a través de la misma ingesta saneada de BEG-029. El servicio objetivo se declara explícitamente al arrancar —nunca se escanea— y solo sus mediciones OBI se conservan; las de cualquier otro servicio se omiten y se declaran.

```bash
begira run --obi-service <service.name> --obi-producer <etiqueta> -- <comando>
begira obi-status --socket $SOCK   # o curl --unix-socket $SOCK http://localhost/v1/obi/status
```

La detección es por evidencia: el estado pasa a `producer_detected` solo cuando el productor ha entregado mediciones en ámbito (`begira.source=obi` y `service.name` declarado) por `POST /v1/traces`; antes explica el límite (`not_configured` o `configured_no_producer_detected`, incluida la posibilidad de permiso sobre el socket `0600`) sin bloquear el resto de la sesión. En la explicación por traza la procedencia viaja por tramo (`obi`/`sdk`/`unknown`, enum cerrado saneado), el solapamiento OBI∩SDK se declara fusionado y la duración explicada es la unión medida: el tiempo común nunca se suma dos veces. La prueba de integración usa un servicio HTTP propio sin SDK sobre loopback y un productor *stub* fiel al contrato OTLP/JSON; la prueba con un productor OBI real queda pendiente en el entorno que lo tenga, siguiendo el procedimiento documentado en `src/obi.rs`.

## Estado

Repositorio recién creado (diciembre de 2026). El trabajo está planificado en entregas incrementales, empezando por compartir la ejecución de un comando, observar una terminal interactiva, detectar cuándo termina realmente una operación y guiar pasos verificables. La primera entrega (espera compartida local por socket Unix), la ventana de evidencia en memoria, el consumo en lectura de una sesión de Shoulder ya compartida y compartir solo la pestaña elegida del navegador ya funcionan (con el contraste en Chrome real de esta última pendiente de sesión gráfica); el resto está por construir.
