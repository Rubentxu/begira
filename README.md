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

Al iniciar imprime una única instrucción de descubrimiento local (socket Unix con permiso `0600`, solo lectura) para consultar el estado y esperar el resultado desde otra shell:

```bash
curl --unix-socket $SOCK http://localhost/status   # {"state":"running"}
curl --unix-socket $SOCK http://localhost/wait     # bloquea hasta terminar
curl -X DELETE --unix-socket $SOCK http://localhost/revoke  # retira el acceso
```

El resultado se conserva tras terminar el comando y distingue éxito, `exit_code` distinto de cero y `signal` de terminación. Revocar des-enlaza el socket (la referencia caduca) sin matar el comando. El primer plano sale con el código del comando (`128+señal` si muere por señal). Sin dependencias externas: solo `std` de Rust.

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
begira run --pty -- sh -c 'make -j4'           # o tu editor/compilación
curl --unix-socket $SOCK http://localhost/screen          # instantánea JSON
curl --unix-socket $SOCK "http://localhost/screen?since=N" # solo filas modificadas desde N
begira screen --socket $SOCK                  # o el subcomando cliente
begira resize --socket $SOCK --cols 120 --rows 40
```

La instantánea incluye generación, tamaño, cursor (posición y visibilidad), pantalla alternativa activa y filas de texto. El diff desde una generación responde solo las filas tocadas después; si la base ya no sirve (resize, cambio de pantalla, reseteo o pausa) lo marca con `snapshot_required:true` y entrega la instantánea completa. Al salir de una TUI se restaura la pantalla principal (y el cursor guardado con el modo 1049).

Garantías de la vista:

- **Entradas privadas fuera.** Solo entra la salida de la PTY; la esclava nace sin ECHO y no existe ningún camino para escribir hacia ella desde los clientes. Tampoco se exponen argv ni entorno.
- **Zona no depurable = pausa.** Cadenas opacas DCS/APC/PM/SOS (p. ej. gráficos kitty/sixel) congelan la proyección y la marcan (`paused:true`, `pause_reason`); se reanuda con un reseteo completo o al salir de la pantalla alternativa. Nunca se inventa texto.
- **El visor no ejecuta nada.** El modelo consume las secuencias y el JSON devuelve solo texto escapado; la carga de un OSC (p. ej. el portapapeles de OSC 52) nunca entra en la vista.

Sin dependencias externas: PTY vía `/dev/ptmx` + FFI mínimo a libc y un modelo VT propio acotado a ese subconjunto (los atributos SGR no se exponen: la vista es solo texto). Límite del modo PTY: revocar y salir cierra el máster, así que el hijo puede recibir `SIGHUP` al quedarse sin terminal (en modo normal la revocación no toca al comando, como en BEG-001).

## Estado

Repositorio recién creado (diciembre de 2026). El trabajo está planificado en entregas incrementales, empezando por compartir la ejecución de un comando, observar una terminal interactiva, detectar cuándo termina realmente una operación y guiar pasos verificables. La primera entrega (espera compartida local por socket Unix) y la ventana de evidencia en memoria ya funcionan; el resto está por construir.
