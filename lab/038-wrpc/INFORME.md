# BEG-038 — Ensayo wRPC entre dos procesos: informe y decisión

## Decisión: descartar wRPC en el producto y conservar la llamada local

Separar el analizador en otro proceso vía wRPC **funciona** (hay
equivalencia total demostrada abajo), pero **no aporta aislamiento
útil sobre la alternativa simple que ya existe** (llamada local en
proceso, con el analizador invitado aislado por wasmtime según
BEG-033/BEG-034). Añade latencia, un segundo proceso permanente,
superficie de ciclo de vida (sockets, negociación, reconexión) y
una dependencia en versión `0.19.0-rc.3`, sin responder hoy a
ninguna necesidad real: Begira no tiene un segundo proceso
consumidor del analizador fuera de su propio proceso, que es la
premisa explícita de la tarea («Solo si aparece un segundo proceso
consumidor interesa verificar si compartir un contrato compensa
mantener otro transporte»).

Recomendación: **no adoptar**. El laboratorio queda como evidencia
reutilizable; si algún día aparece ese segundo consumidor (otro
lenguaje, despliegue separado, analizador nativo de terceros que
no quepa en wasmtime), este ensayo es el punto de partida y las
mediciones de abajo fijan el coste esperado.

## Qué se construyó (todo en `lab/038-wrpc/`, fuera del producto)

- `wit/deps/analyzer/analyzer.wit` — contrato WIT
  `begira-lab:analyzer@0.1.0`: tipos espejo 1:1 del contrato local
  `begira.clipping/1` (`src/clipping.rs`), `contract-version` para
  negociación y `analyze(batch) -> result<summary, analyze-error>`
  con vocabulario cerrado de errores (`invalid-batch`, `too-large`,
  `incompatible-version`).
- `src/bin/servidor.rs` (`beg038-servidor`) — proceso servidor
  wRPC real (`wrpc =0.19.0-rc.3`, `default-features = false`,
  bindings `wit-bindgen-wrpc` generados, transporte socket Unix de
  tokio en un tmpdir de ensayo). Reconstruye el lote tipado
  **revalidándolo entero** (tamaño ≤ 4096, vocabulario de unidades,
  escala ≠ 0, ids), ejecuta la regla de producción incluida por
  `#[path]` (`clipping::evaluate`, el mismo fuente que corre en
  nativo y en el Worker de BEG-034) y devuelve solo el resumen
  tipado. `analyze` es pura: sin estado ni efectos entre llamadas.
- `src/bin/cliente.rs` (`beg038-cliente`) — consumidor externo como
  proceso independiente: parsea el lote con el MISMO parser local,
  negocia versión y solo entonces invoca; en error sale ≠ 0 con
  stdout vacío.
- `src/bin/medir.rs` (`beg038-medir`) — orquesta procesos reales,
  ejecuta equivalencia y adversos, y mide latencias mismo-lote.
- `src/lib.rs` — bindings cliente/servidor, conversiones
  tipado↔local, cliente reutilizable (`ClienteRemoto`) y copia
  verificada por test de la matriz dorada de producción.

El crate `begira` de producción no gana ninguna dependencia: este
paquete es independiente (`lab/038-wrpc/Cargo.toml`) y su lockfile
es propio.

## Equivalencia con el contrato local (AC #1)

- **18/18 casos dorados** de `clipping::CASES` ejecutados por wRPC
  sobre socket Unix producen un TSV **byte a byte idéntico** al
  resumen local (incluidos borde exacto, escala distinta, hueco
  relevante, último-gana y lote vacío). El cliente renderiza con la
  misma `render_tsv` de producción tras convertir el resumen
  tipado de vuelta, así que la comparación es contra la salida
  local exacta, no contra una reimplementación.
- El consumidor como **subproceso independiente**
  (`beg038-cliente`) sobre el caso `desorden` devuelve por stdout
  exactamente el TSV dorado, exit 0.
- La copia de la matriz dorada en el laboratorio está fijada por el
  test `copia_dorada_igual_a_produccion`: si la matriz de
  producción cambia, el laboratorio falla en vez de comparar contra
  una dorada stale.

## Casos adversos ejecutados (AC #2)

Todos ejecutados por `beg038-medir` contra procesos reales (salida
completa en la sección de mediciones):

| Caso | Resultado observado |
| --- | --- |
| Versión incompatible (servidor declara v2, cliente espera v1) | Cliente sale 2 con `error_version_incompatible`, stdout vacío; el conteo del servidor registra `version=1, analyze=0`: `analyze` jamás se invocó. Negociación previa, como el handshake local de BEG-033. |
| Lote sobre el límite (4097 entradas tipadas, > 4096 del contrato) | Servidor responde error declarado `too-large`, sin resumen. El lote se construyó tipado a mano porque el parser local también lo rechaza por el cable: defensa en profundidad probada en el servidor. El framing wRPC no impone tope de payload (solo profundidad de path, 64); el límite vigente es el de contrato, igual que en local. |
| Lote inválido (unidad `yd` fuera del vocabulario) | Servidor responde `invalid-batch`, sin veredicto. |
| Conexión sobrevive a los rechazos | Un tercer `analyze` válido en la MISMA conexión tras los dos rechazos devuelve el resumen correcto: los errores declarados no rompen el transporte. |
| Corte a mitad de lote (servidor muere con exit 42 durante `analyze`) | Cliente sale 4 con `error_transporte`, stdout vacío: ningún resumen a medias. |
| Reintento tras el corte | Contra un servidor nuevo, el mismo lote devuelve exactamente UN resumen correcto. El conteo total de invocaciones `analyze` es 2 (corte + reintento) y los efectos persistidos son 0: `analyze` es pura, no hay nada que duplicar; el llamador recibió un solo resultado. |

Sin dependencia del servicio Begira: los sockets viven en un
tmpdir del ensayo (`/tmp/begira038-<pid>/`), no se tocó ninguna
ruta ni protocolo del servidor real, y todo el laboratorio se
apaga solo (el medidor mata sus hijos y borra el tmpdir).

## Mediciones mismo-lote en este equipo (AC #3 / DoD)

Dos corridas completas de `beg038-medir` (release), mismo equipo,
mismos lotes. Qué mide cada camino: local = `evaluate` +
`render_tsv` con el lote ya parseado; remoto = enviar el lote
tipado por la conexión reutilizada (incluye la revalidación y la
evaluación en el otro proceso, más codificación WIT-binaria en
ambos extremos) y renderizar el resumen recibido. El parseo del
cable TSV es común a ambos caminos y no se incluye en ninguno.

| Lote | Camino | Mediana | p95 | Media |
| --- | --- | --- | --- | --- |
| Pequeño (3 entradas, caso desorden), corrida 1 | Local (n=20000) | 1.3 µs | 1.3 µs | 1.3 µs |
| | wRPC-UDS conexión reutilizada (n=2000) | 40.4 µs | 57.9 µs | 43.1 µs |
| Pequeño, corrida 2 | Local (n=20000) | 1.3 µs | 1.4 µs | 1.4 µs |
| | wRPC-UDS conexión reutilizada (n=2000) | 41.9 µs | 51.3 µs | 43.3 µs |
| Grande (4096 entradas, 173680 bytes de cable), corrida 1 | Local (n=2000) | 2210 µs | 4645 µs | 3018 µs |
| | wRPC-UDS conexión reutilizada (n=300) | 7652 µs | 8671 µs | 7786 µs |
| Grande, corrida 2 | Local (n=2000) | 2157 µs | 2242 µs | 2167 µs |
| | wRPC-UDS conexión reutilizada (n=300) | 7343 µs | 8017 µs | 7449 µs |
| Pequeño con conexión nueva por llamada (incluye negociación de versión), n=100 | wRPC-UDS | 117–136 µs | 153–165 µs | 124–141 µs |

Lectura honesta de estos números:

- El sobrecoste remoto es **×31–32** en el lote pequeño (la
  evaluación local es ~1 µs, suelo del temporizador: la mediana
  local no debe leerse como coste real fino, pero ni con ese suelo
  la comparación se invierte) y **×3.4–3.5** en el grande. En
  absolutos: ~40 µs por llamada pequeña, ~5.2 ms extra por lote
  grande.
- Para el uso real de Begira (lotes de evidencia pequeños y
  esporádicos, pegados a actividad de terminal), 40 µs serían
  invisibles. El problema de adoptar no es la latencia: es todo lo
  demás (siguiente sección).
- Memoria: RSS del servidor wRPC tras los bancos ≈ **7420–7452 KiB**
  adicionales por proceso permanente (el medidor/cliente ejerció
  4384 KiB de base → 7700 KiB). Es decir, separar el analizador
  cuesta un segundo proceso residente de ~7.3 MiB siempre vivo,
  más su ciclo de vida.
- Tamaños (release): servidor 905 KiB, cliente 835 KiB (el local
  actual no añade binario alguno: es una llamada en proceso).

## Complejidad añadida

| | Local (actual) | Con wRPC (este ensayo) |
| --- | --- | --- |
| Código propio nuevo | 0 (reusa `clipping.rs`) | 943 líneas sin el medidor (lib 557 + servidor 175 + cliente 81 + WIT 130); 1393 con el medidor (450) |
| Dependencias nuevas del árbol | 0 | 70 paquetes únicos en el árbol normal del laboratorio (tokio, wrpc-core, wit-parser, etc.) |
| Procesos | 1 | 2 (servidor siempre residente) |
| Superficie nueva | — | socket Unix y su limpieza, negociación de versión, errores de transporte vs declarados, reconexión |
| Madurez | wasmtime 46 ya presente por BEG-033 | wrpc 0.19.0-**rc.3**: pre-1.0. Su API ya cambió entre rc.3 y la rama principal (en rc.3 se sirve con `Listener::accept` + `handle`; en principal, con `Listener::serve` + `Exports`): adoptar hoy es aceptar churn de API sin red de soporte |

## Aislamiento: qué daría y qué no da frente a BEG-033

El aislamiento que importa para el analizador —un invitado no
confiable no puede tocar la memoria del anfitrión, agotar CPU o
memoria sin límite, ni importar capacidades— ya lo da wasmtime en
proceso (BEG-033: fuel, epoch, `ResourceLimiter`, superficie de
imports vacía, instancia fresca por ejecución). Mover ese mismo
análisis a otro proceso vía wRPC añade aislamiento de proceso
(crash del analizador no tumba al cliente), pero el análisis de
Begira es código propio (BEG-034) sin necesidad de esa barrera, y
su crash ya está contenido por el modelo de ejecución de BEG-033.
El ensayo confirma que el contrato viaja bien; no encuentra un
beneficio de aislamiento que el diseño actual no dé ya.

## Cuándo reconsiderar

- Aparece un segundo proceso consumidor fuera del binario Begira
  (premisa de la propia tarea): otro lenguaje o despliegue
  separado que necesite el mismo contrato.
- Se necesita ejecutar analizadores **nativos** de terceros que no
  quepan en el sandbox WASM, donde el aislamiento de proceso sí
  sea la barrera necesaria.
- wRPC llega a 1.0 estable y el API deja de moverse entre
  versiones.

## Reproducir

```sh
cd lab/038-wrpc
cargo test                                      # conversiones, copia dorada vs producción
cargo build --release
<target-dir>/release/beg038-medir               # equivalencia + adversos + bancos (imprime este informe en crudo)
# A mano, si se quiere ver el cable:
<target-dir>/release/beg038-servidor --socket /tmp/ensayo.sock &
<target-dir>/release/beg038-cliente --socket /tmp/ensayo.sock --lote <lote.tsv>
```

Entorno de las mediciones: Linux 7.3.6 x86_64, rustc 1.99.0,
equipo de 64 núcleos, dos corridas consecutivas de release.
Límites: un solo equipo y dos corridas; el RSS es puntual tras los
bancos; la mediana local del lote pequeño está en el suelo de
resolución de `Instant` y solo vale como suelo, no como coste
fino. Nada de esto se extrapola a otra máquina sin re-medir.

## Comparabilidad para BEG-069: no comparable (declarado)

BEG-069 exige comparar el mismo lote entre la llamada local y el
laboratorio, o declarar el laboratorio no comparable. Se declara
**no comparable** para el contrato del analizador de BEG-069, por
tres motivos comprobables:

- **Contrato distinto.** Este laboratorio implementa
  `begira-lab:analyzer@0.1.0`, espejo de `begira.clipping/1` (lote de
  medidas de recorte → resumen de veredictos, BEG-034). El contrato
  de BEG-069 es `begira:analyzer@0.1.0` (lote de muestras de
  operación → hallazgos, BEG-033): otros tipos, otra operación,
  otra salida. No existe un mismo lote que ambos lados acepten sin
  escribir un servidor nuevo para el contrato del analizador.
- **La equivalencia ya medida aquí no se transfiere.** Lo probado
  arriba (18/18 dorados byte a byte y bancos mismo-lote local frente
  a wRPC sobre socket Unix) vale para el lote de recorte de este
  laboratorio. No demuestra nada sobre el lote de operaciones del
  analizador ni sobre sus hallazgos.
- **Repetirlo exigiría meter transporte en producción.** Servir el
  contrato del analizador por socket desde el producto requeriría
  una ruta wRPC (o un protocolo socket nuevo) en producción, justo
  lo que la decisión de este informe descarta y lo que BEG-069 deja
  fuera de alcance. No se ha hecho.

Lo que sí se comparó en BEG-069 es el mismo lote del analizador por
la ruta local en proceso (anfitrión wasmtime, firma tipada exigida
antes de instanciar), con tipo, límites, aislamiento y recuperación
probados sobre ese lote; el laboratorio queda como evidencia
reutilizable del camino socket para recorte, no como oráculo del
analizador.

## Verificación del producto

El laboratorio no toca `src/`: `cargo test` del crate principal
sigue en verde con el árbol sin cambios fuera de `lab/` (ver la
entrega de la tarea).
