#!/bin/sh
# Regenera los .wasm de fixtures BEG-033 desde el invitado de prueba.
# Uso: tests/wasm-guests/build.sh   (requiere target wasm32-unknown-unknown)
set -eu
cd "$(dirname "$0")/analyzer"
OUT=../../../tests/fixtures/wasm
mkdir -p "$OUT"
for spec in \
  "valid:valid" \
  "incompatible:incompatible" \
  "cpu-loop:cpu-loop" \
  "mem-bomb:mem-bomb" \
  "importer:importer" \
  "oversize:oversize" \
  "bad-code:bad-code" \
  "wrong-analyze:wrong-analyze" \
  "wrong-alloc:wrong-alloc" \
  "extra-export:extra-export" \
  "slow-version:slow-version" \
  "split-burn:split-burn"
do
  name=${spec%%:*}
  feature=${spec##*:}
  cargo build --release --target wasm32-unknown-unknown --target-dir "$PWD/target" \
    --no-default-features --features "$feature" -p begira-analyzer-guest
  cp "target/wasm32-unknown-unknown/release/begira_analyzer_guest.wasm" "$OUT/$name.wasm"
  echo "built $OUT/$name.wasm ($feature)"
done
