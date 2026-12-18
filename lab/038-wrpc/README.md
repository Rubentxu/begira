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
- `src/bin/medir.rs` — equivalencia (matriz dorada 18/18),
  adversos (versión, tamaño, inválido, corte + reintento) y bancos
  mismo-lote local vs wRPC.
- `src/lib.rs` — bindings generados, conversiones y cliente
  reutilizable.

Uso rápido:

```sh
cargo test                 # conversiones y copia dorada vs producción
cargo build --release
<target-dir>/release/beg038-medir
```

Versión fijada a propósito: `wrpc = "=0.19.0-rc.3"` con
`default-features = false` (transporte núcleo nada más), como en
los ejemplos oficiales.
