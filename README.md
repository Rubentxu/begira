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

Cada hecho conserva fuente, instancia, época, secuencia y actor conocido (o `unknown` explícito). Reinicios, cambios de instancia y huecos por rotación se denuncian como huecos o truncamiento en la propia marca: nunca se reconstruye una historia que no encaja. Al salir el supervisor, la ventana desaparece con el proceso. Por ahora la ventana se alimenta de las transiciones del supervisor; la alimentación desde la terminal interactiva llegará con BEG-002.

## Estado

Repositorio recién creado (diciembre de 2026). El trabajo está planificado en entregas incrementales, empezando por compartir la ejecución de un comando, observar una terminal interactiva, detectar cuándo termina realmente una operación y guiar pasos verificables. La primera entrega (espera compartida local por socket Unix) y la ventana de evidencia en memoria ya funcionan; el resto está por construir.
