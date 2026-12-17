#!/bin/sh
# BEG-034: compilación exacta del WASM de la regla de recorte.
# Compila src/clipping.rs (vía este invitado) a wasm32-unknown-unknown
# y deja el artefacto en los dos sitios que lo consumen:
#   - tests/fixtures/wasm/clipping.wasm  (oráculo wasmtime en cargo test)
#   - demo/clipping/clipping.wasm        (Worker web / Node)
# Uso: sh rules/clipping-guest/build-wasm.sh
set -eu
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/../../target}"
cargo build --release --target wasm32-unknown-unknown --lib
SRC="$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/begira_clipping_guest.wasm"
cp "$SRC" ../../tests/fixtures/wasm/clipping.wasm
cp "$SRC" ../../demo/clipping/clipping.wasm
ls -l ../../tests/fixtures/wasm/clipping.wasm ../../demo/clipping/clipping.wasm
