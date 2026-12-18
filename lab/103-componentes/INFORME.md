# BEG-103 — Laboratorio de componentes: identificación y contraste de tipos

## Qué responde

«Quiero saber qué tipo de complemento ha aceptado el anfitrión»
(auditoría 2026-12-18, seguimiento de BEG-069/033). Antes de este
cambio el anfitrión aceptaba un módulo core sin declarar su tipo y
rechazaba cualquier componente WIT real con el mismo error genérico
`invalid_component: failed to parse WebAssembly module`, sin
distinguirlo de un módulo corrupto ni contrastar sus registros
contra `wit/analyzer.wit`.

## Qué hace este laboratorio

Paquete aislado `begira-lab-103-componentes` (no lo enlaza el
producto; mismo patrón que `lab/038-wrpc/`). Al ejecutarlo
(`cargo run --offline` desde este directorio):

1. Lee `../../wit/analyzer.wit` y deriva de él los tipos esperados
   del mundo `begira:analyzer@0.1.0`: campos de `operation-sample`
   y `finding`, casos de `finding-code`, y las firmas de
   `contract-version` y `analyze`.
2. Genera dos componentes **reales** (binarios del modelo de
   componentes, 590 y 572 bytes) que exportan las instancias
   `begira:analyzer/types@0.1.0` y `begira:analyzer/rules@0.1.0`
   con la **misma versión declarada** (`contract-version: () -> u32`)
   pero registros `operation-sample` distintos:
   - `compatible`: `duration-ms: u64` (como el WIT).
   - `incompatible`: `duration-ms: string`; su `analyze` es
     `unreachable` a propósito: si el anfitrión lo ejecutara tras
     el diagnóstico, atraparía.
3. Compila cada componente midiendo la compilación **aparte** de
   la ejecución (huella FNV-1a, bytes, ms en `resultado.json`) e
   inspecciona los tipos exportados con
   `Component::component_type()` **sin instanciar**.
4. Contrasta esos tipos contra el mundo derivado del WIT:
   - Compatible → aceptado: se instancia, `contract-version`
     devuelve 1 en runtime y `analyze` se ejecuta (devuelve la
     lista vacía; el núcleo de laboratorio no implementa la regla,
     solo el enlace y el paso de tipos).
   - Incompatible → `type_diagnostic` con el campo divergente
     (`duration-ms: u64` esperado, `string` encontrado): **no se
     instancia ni se ejecuta `analyze`** (`analyze_executed: false`).
5. Verifica que los binarios coinciden byte a byte con las
   fixtures versionadas `tests/fixtures/wasm/component-*.wasm`
   (las mismas que consumen las pruebas de `src/wasmrules.rs`) y
   escribe `resultado.json`. Sale 0 solo si todo se cumple.

## Límites honestos de entorno (declarados, no fingidos)

- El producto fija wasmtime **46.0.3** sin `component-model`. El
  crate `wasmtime-internal-component-macro` 46.0.3 de esa versión
  **no está en la caché local** y sin red no se puede descargar
  (comprobado: `cargo run --offline` con la feature
  `component-model` falla al resolverlo). Por eso este laboratorio
  usa wasmtime **48.0.11**, presente en la caché. La identificación
  y la ruta core del producto sí se prueban contra 46.0.3 en la
  suite principal.
- No hay target `wasm32-wasip2` instalado ni red para añadirlo:
  los invitados del laboratorio son **WAT con lift canónico
  escritos a mano** (núcleo core auxiliar mínimo: memoria,
  `realloc` de juguete con búfer fijo de 8192, y dos funciones),
  no invitados Rust con `wit-bindgen`. El contraste de tipos y la
  aceptación/diagnóstico son reales; la lógica de regla dentro de
  `analyze` no se ejercita aquí (eso lo cubre la ruta core del
  producto contra 46.0.3).
- Las huellas FNV-1a son deterministas pero **no criptográficas**:
  identifican «el mismo binario», no autentican procedencia.
- Los `compile_ms` son de esta máquina y cambian entre corridas;
  `resultado.json` guarda la última corrida del laboratorio.

## Resultado de la corrida versionada

Ver `resultado.json` (salida completa de la última ejecución):
huellas `45f4d3f774c58e6a` (compatible) y `656c66cf7167888b`
(incompatible), tipos renderizados de cada exportación, veredictos
y si `analyze` llegó a ejecutarse. Resumen: compatible aceptado y ejecutado;
incompatible diagnosticado por tipos antes de ejecutar.
