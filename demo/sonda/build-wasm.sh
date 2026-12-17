#!/bin/sh
# BEG-032: compilacion exacta del WASM de la demo (desde demo/sonda/).
set -eu
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/../../target}"
cargo build --release --target wasm32-unknown-unknown --lib
cp "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/begira_sonda_demo.wasm" ./sonda.wasm
ls -l ./sonda.wasm
