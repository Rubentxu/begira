# Laboratorio BEG-038 — ensayo wRPC entre dos procesos

Ensayo aislado (no es parte del producto Begira ni lo enlaza) para
decidir si separar el analizador en otro proceso vía wRPC aporta
aislamiento útil frente a la llamada local de BEG-033/BEG-034.
La decisión y las mediciones están en [INFORME.md](INFORME.md):
**no adoptar; conservar la alternativa local**. Para BEG-069 el
laboratorio se declara expresamente no comparable con el contrato
del analizador (otro lote, otro contrato; ver la sección
«Comparabilidad para BEG-069» del informe).

Piezas:

- `wit/deps/analyzer/analyzer.wit` — contrato WIT
  `begira-lab:analyzer@0.1.0`, espejo del contrato local
  `begira.clipping/1`.
- `src/bin/servidor.rs` — servidor wRPC real sobre socket Unix
  (tmpdir): revalida el lote, ejecuta la regla de producción
  (`src/clipping.rs` por `#[path]`) y devuelve el resumen tipado.
- `src/bin/cliente.rs` — consumidor externo en proceso
  independiente, con negociación de versión previa.
- `src/bin/medir.rs` — equivalencia sobre la colección
  versionada única de BEG-070 (`demo/clipping/casos-v1.txt`, 23
  casos: los 18 heredados de BEG-038 en los primeros puestos;
  válidos por wRPC e inválidos rechazados como en nativo),
  adversos (versión, tamaño, inválido, corte + reintento) y
  bancos mismo-lote local vs wRPC. El laboratorio lee la
  colección con el lector vigente (`clipping::parse_collection_cases`
  en `cargar_coleccion`); no mantiene copia de casos ni de
  resultados esperados.
- `src/lib.rs` — bindings generados, conversiones y cliente
  reutilizable.

Uso rápido (desde la raíz del repo):

```sh
cargo test --manifest-path lab/038-wrpc/Cargo.toml
cargo build --release --manifest-path lab/038-wrpc/Cargo.toml
<target-dir>/release/beg038-medir
```

Regla de regresión (BEG-077): cada cambio en `src/clipping.rs`,
en `demo/clipping/casos-v1.txt` o en este laboratorio debe pasar
primero el `cargo test --manifest-path lab/038-wrpc/Cargo.toml`
de arriba; que las reglas compilen también con este consumidor
es parte del cambio, no una comprobación posterior opcional.

Versión fijada a propósito: `wrpc = "=0.19.0-rc.3"` con
`default-features = false` (transporte núcleo nada más), como en
los ejemplos oficiales.
