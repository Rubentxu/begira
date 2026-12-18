# BEG-034 — Misma regla de recorte en navegador y escritorio

Una única regla Rust de geometría (`src/clipping.rs`, revisión
`begira.clipping/1`) compilada para dos motores:

| Motor | Dónde | Cómo |
|---|---|---|
| Escritorio (local) | proceso `begira` | librería nativa del crate: `clipping::evaluate_wire` + subcomando `begira clipping` |
| Web (navegador) | Worker web | invitado `rules/clipping-guest` (incluye el mismo `src/clipping.rs` por `#[path]`) a `wasm32-unknown-unknown`, instanciado en `worker.js` con `{}` (cero imports) |

Decisión documentada en `src/clipping.rs`: ningún artefacto binario
cruza targets por suposición (fuera de alcance la compatibilidad
automática navegador↔WASI). Cada motor compila la misma fuente para
su target y la equivalencia se demuestra ejecutando ambos sobre la
misma matriz. El contrato OP/F de BEG-033 (operaciones lentas/
fallidas) no se reutiliza tal cual porque no puede expresar
veredicto de recorte con unidades, revisión y razones tipadas; el
invitado espeja su disciplina (handshake `clip_contract_version`,
lote en memoria, respuesta acotada) sin tocar `src/wasmrules.rs`.

## La regla

Por objeto: medida declarada vs caja disponible (anchos en
milli-unidades enteras, escala en permil). Solo afirma con fuente
usable en ambos lados, mismas unidades y misma escala, y evidencia
sin huecos. Vocabulario cerrado de veredictos: `recorte_confirmado`
(medida > caja; el borde exacto NO recorta), `sin_recorte`,
`no_afirmable`. Razones de no-afirmación (precedencia determinista
hueco > falta > escala):

- `falta_fuente`: medida o caja ausentes/incompletas en la entrada
  vigente (mayor `seq`) del objeto.
- `escala_distinta`: unidades o factor de escala distintos entre
  medida y caja (no se convierte: se declara).
- `hueco_relevante`: lote declarado incompleto, `seq` duplicados o
  no contiguos desde 1. El desorden de llegada no es hueco: se
  calcula sobre el conjunto de `seq` y el resumen va ordenado por
  `object_id`.

Salida al agente (AC#3): resumen acotado TSV/JSON con revisión de
la regla, `evidence_id`, veredicto por objeto, unidades cuando se
afirma y razón cuando no. Fuera quedan eventos por glifo, el texto
medido (la API ni tiene campo de texto) y los propios anchos.

## Matriz comparativa (DoD)

23 casos idénticos en ambos motores — bordes exactos (igual, +1,
−1, cero), falta de fuente (medida, caja, parcial), escala distinta
(unidades y factor), desorden de llegada, pérdida (interior,
inicial, duplicados, incompleto declarado, precedencia hueco>falta)
y última-entrada-vigente — más la prueba NEGATIVA de falsa
correlación: dos lotes parecidos (`ev-A` recorta, `ev-B` no, mismo
objeto y seq) reutilizando la misma instancia WASM en orden A-B-A
sin contaminarse, un lote inválido declarado y los límites de
escala explícitos (`escala_max_exacta` con 4096 entradas vale;
`escala_sobre_max` con 4097 es `invalid_batch`).

La matriz dorada ya no vive como literales en cada superficie
(BEG-070): la colección versionada única `casos-v1.txt` (formato
v1: `CASO` + secciones `WIRE`/`ESPERADO`/`FIN`) alimenta la prueba
nativa y el oráculo wasmtime (`src/clipping.rs`,
`src/clipping_engine_check.rs`), este Worker (la página entrega el
texto junto a los bytes del WASM), `run-node.mjs` y el laboratorio
`lab/037-sonda-qa` (cada copia se contrasta contra el `ESPERADO`
de la colección; una divergencia nombra el caso y hace fallar el
ensayo). Los parsers del formato existen por superficie (Rust/JS),
los datos no se duplican.

## Cómo compilar y ejecutar

```sh
# WASM de la regla (deja clipping.wasm aquí y en tests/fixtures/wasm/)
sh rules/clipping-guest/build-wasm.sh

# Motor de escritorio (nativo) + oráculo wasmtime del mismo WASM:
CARGO_TARGET_DIR=$PWD/target cargo test clipping
printf 'H\tev\tcomplete\nE\t1\tobj-x\t100001\tpx\t1000\t100000\tpx\t1000\n' \
  | $PWD/target/debug/begira clipping
# {"state":"ok",...,"verdicts":[{"object_id":"obj-x","verdict":"recorte_confirmado","units":"px","reason":null}]}

# Mismo .wasm fuera del navegador (Node, sustitución declarada):
node demo/clipping/run-node.mjs   # verdict=PASS, runtime=node
```

### Navegador real (Chrome 159 Flatpak) — SÍ ejecutado

El comando estilo BEG-032 (`--virtual-time-budget --dump-dom`)
resultó **intermitente** con Worker: vuelca el DOM antes de que la
compilación WASM del Worker termine (sondeado: ni el `fetch` del
Worker en `file://` resolvía, ni la instanciación asíncrona
completaba; la síncrona sí, pero en carrera con el presupuesto).
Por eso la verificación en navegador usa CDP con espera en tiempo
real (`run-chrome-cdp.mjs`), sin declarar PASS de nada no ejecutado:

```sh
setsid -f flatpak run --filesystem=/var/mnt/DiscoAgentic:ro com.google.Chrome \
  --headless=new --disable-gpu --no-sandbox --allow-file-access-from-files \
  --remote-debugging-port=9333 --remote-debugging-address=127.0.0.1 \
  --user-data-dir=/tmp/beg034-profile2 about:blank
node demo/clipping/run-chrome-cdp.mjs \
  file:///var/mnt/DiscoAgentic/Proyectos/10-rust/Begira/.worktrees/beg-034/demo/clipping/index.html
# Resultado observado (BEG-034): cdp_verdict=PASS, los 18 casos ok,
# false_correlation A-B-A: ok, invalid_batch_declared: ok,
# verdict=PASS cases=18 runtime=worker
pkill -f '[b]eg034-profile2'   # solo la instancia propia de arriba
```

La página entrega los bytes del WASM al Worker por `postMessage`
(en `file://` el fetch interno del Worker no resuelve en Chrome
headless, comprobado con sonda); instanciar y evaluar ocurre
íntegramente dentro del Worker.

## Límites declarados

- La regla compara anchos declarados (milli-unidades): no mide
  texto ni fuentes; la geometría previa la aporta el productor
  (p. ej. la sonda BEG-032) ya en forma de lote de evidencia.
- Hueco relevante = discontinuidad de `seq` (desde 1) o lote
  declarado incompleto; no distingue qué objeto perdió eventos, así
  que bloquea la afirmación de todo el lote (conservador).
- `seq` se asume por flujo de evidencia empezando en 1 (como la
  sonda BEG-032); un productor con otra numeración debe rebasar.
- El invitado WASM reutiliza dos búferes por instancia (BEG-102;
  propiedad y duración en `clipping::AbiBuffers`): la entrada la
  reserva el invitado en `clip_alloc`, la escribe el anfitrión y la
  lee el invitado en `clip_analyze` sin liberarla por llamada; la
  salida la rellena el invitado y el anfitrión la copia antes de la
  siguiente llamada. Ambos conservan la capacidad del máximo visto
  (presupuestos `ABI_MAX_INPUT_BYTES`/`ABI_MAX_OUTPUT_BYTES` de
  1 MiB) y se liberan solo al destruir la instancia. Medido en una
  única instancia (Node y oráculo wasmtime): tras calentar con
  `escala_max_exacta` (178 322 bytes), 32 repeticiones mantienen
  27 páginas reservadas (límite documentado: ≤ 40,
  `ABI_PAGE_LIMIT_AFTER_WARMUP`), sin crecimiento; antes del arreglo
  la misma serie crecía 27 → 117 páginas. El Worker de larga vida
  reutiliza la instancia sin reciclarla por lote.
- Sin conversión entre unidades por diseño: `px` vs `pt` no
  afirma, declara `escala_distinta`.
