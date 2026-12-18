# BEG-068 — Verificación de perfiles de compilación

«Reproducir el mismo ejecutable y evitar recompilar el motor en cambios ajenos.»
Seguimiento de BEG-033 y BEG-034. Base: b2ab30c. Las cifras son de este equipo
(64 núcleos, jobs=4 por configuración global de Cargo) y se etiquetan como tal.

## Mecanismo adoptado

- **Resolución bloqueada**: `Cargo.lock` pasa a versionarse (sale del
  `.gitignore`; 110 paquetes, wasmtime 46.0.3) y todo el trabajo se verifica
  con `--locked`. Un checkout limpio compila con `--locked` desde un
  `CARGO_TARGET_DIR` temporal vacío (medido abajo).
- **Toolchain identificada**: `rust-toolchain.toml` fija el canal `1.99.0`
  (perfil minimal). Es el toolchain activo de la máquina; subirlo será un
  cambio deliberado y revisado.
- **Separación ligero/completo**: en `Cargo.toml`, la dependencia wasmtime
  pasa a opcional tras la feature `wasm-analyzer`, ACTIVADA POR DEFECTO
  (`default = ["wasm-analyzer"]`). La distribución ordinaria conserva el
  analizador WASM tal cual. El camino ligero es `--no-default-features`.
- **Degradación declarada sin la feature**: `src/wasmrules.rs` conserva su
  API pública (lote filtrado, límites, hallazgos tipados). `RuleHost::new()`
  y `RuleHost::run()` devuelven el nuevo error tipado
  `RuleError::EngineUnavailable` (kind `engine_unavailable`); la CLI
  `begira wasm-rules` responde JSON `state:error` con ese kind y salida 1.
  Nunca éxito fingido ni pánico. Sin la feature activa la semántica del
  motor no cambia (la única incorporación es esa variante, inalcanzable
  con el motor presente).
- **Cableado mínimo**: `src/main.rs` solo acota el módulo de tests
  `clipping_engine_check` con `#[cfg(all(test, feature = "wasm-analyzer"))]`.
  `src/clipping.rs` no se toca: ya era std-only y su motor nativo corre en
  ambos perfiles.

## Tiempos medidos (este equipo)

Medidas de compilación con target temporal vacío y sin sccache
(`RUSTC_WRAPPER=` vacío); las suites usan la configuración global ordinaria.

| Medida | Ligero (`--no-default-features`) | Completo (defecto) |
|---|---|---|
| Compilación fría (`cargo build --locked`) | 6,37 s | 65,82 s |
| Cambio solo en guía (`src/guide.rs`, incremental) | 6,88 s | 8,18 s |
| Cambio solo en motor (`src/wasmrules.rs`, incremental) | 6,36 s | 6,84 s |
| Suite completa (`cargo test --locked`) | 58,05 s · 553 passed | 124,63 s · 565 passed |

Referencia previa: BEG-042 midió la fría completa en 73,7 s; la medida
actual (65,82 s) está en el mismo orden (difiere la carga de la máquina y
jobs=4). En la fría ligera no se genera ningún artefacto wasmtime ni
cranelift (0 encontrados en el target temporal; 83 en el completo).
`cargo tree --locked --no-default-features` reduce el árbol al propio
crate `begira`; el completo incluye wasmtime y cranelift (22 líneas).

Lectura honesta: con el target ya templado, un cambio en guía o en motor
recompila solo el crate `begira` en ambos perfiles (los tiempos
incrementales son parecidos). El ahorro del perfil ligero está en la
compilación fría y en no arrastrar el motor en cada checkout o cambio de
dependencias: 6,37 s frente a 65,82 s.

## Cobertura por perfil

Verificada ANTES de adoptar la separación (listados y ejecuciones reales):

| Suite | Completo (defecto) | Ligero (`--no-default-features`) |
|---|---|---|
| Tests unitarios del binario | 397 passed | 385 passed |
| Tests de integración (`tests/`) | 168 passed | 168 passed |
| Total | 565 passed, 0 failed | 553 passed, 0 failed |

- **Solo en el perfil completo (13, omitidas expresamente vía cfg en el
  ligero)**: las 10 pruebas de motor de `wasmrules` (regla válida,
  contrato incompatible, fuel, epoch, memoria, imports denegados,
  respuesta sobredimensionada, código fuera de vocabulario, sesiones sin
  mezcla, lote vacío) y las 3 del oráculo `clipping_engine_check`
  (control nativo frente a WASM byte a byte, correlación falsa sobre
  instancia reutilizada, lotes inválidos declarados igual en ambos
  motores).
- **Omisión expuesta, no verde falsa**: en el ligero existe la prueba
  `wasmrules::tests::engine_unavailable_is_declared_without_feature`,
  que exige el error declarado al construir el anfitrión; y la CLI
  responde `engine_unavailable` con salida 1 (comprobado a mano en ambos
  binarios). Ninguna prueba de motor pasa en silencio sin motor: en el
  perfil completo las 13 están presentes y verdes; si el motor faltara
  ahí, la suite no compilaría.
- **En ambos perfiles**: todo lo demás, incluida la regla nativa de
  recorte de `src/clipping.rs` y la validación pura del lote filtrado
  (`filtered_batch_rejects_unsafe_operation_names`). Ninguna prueba de
  integración invoca `wasm-rules`, así que las 168 no cambian.

## Comprobaciones de la CLI (ambos perfiles)

- Completo: `begira wasm-rules --component tests/fixtures/wasm/valid.wasm
  --session s1 --op alpha-slow:2500:ok --op alpha-broken:30:error`
  responde `state:ok` con los dos hallazgos tipados, salida 0.
- Ligero: la misma orden responde
  `{"state":"error","kind":"engine_unavailable",...}`, salida 1.
- Ligero: `begira clipping` (motor nativo) sigue respondiendo el resumen
  con salida 0.

## Límites declarados

- Sin infraestructura remota (fuera de alcance): nada de CI ni cachés
  compartidas; el perfil ligero es local.
- Sin cambio de semántica del analizador con la feature activa: misma
  suite completa verde sin tocar expectativas existentes.
- `src/clipping.rs` queda fuera del cambio por innecesario (documentado
  arriba), pese a estar en el ámbito nominal de cableado mínimo.
