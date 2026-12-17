#!/bin/sh
# BEG-037 — Ensayo reproducible de la sonda QA sobre copia WASM.
#
# Qué hace, de principio a fin:
#   1. Huella sha256 del artefacto original (antes).
#   2. Instala whamm 2.0.1 en .lab-tools/ del worktree si falta
#      (nunca en ~/.cargo/bin ni en el PATH del sistema).
#   3. Intenta instrumentar el guest clipping con Whamm en sus tres
#      vías (report, imported+no-report, merged, wei) y guarda los
#      errores/salidas reales en out/*.log.
#   4. Instrumenta una copia con Wirm 6.0.0 vía API (wirm-instr/):
#      global exportado incrementado antes de cada `call`, 0 imports.
#   5. Compara salidas original vs copias en todos los casos y mide
#      coste (compile/fuel/memoria/tiempo) con el runner.
#   6. Huella sha256 del original (después): debe ser idéntica.
#
# Uso:  sh lab/037-sonda-qa/scripts/ensayo.sh
# Requiere: cargo (crates.io solo para wasmtime/wirm/whamm en
# .lab-tools), target wasm32-unknown-unknown NO necesario (se usa el
# artefacto ya commiteado tests/fixtures/wasm/clipping.wasm).
set -eu
cd "$(dirname "$0")/../../.."
LAB=lab/037-sonda-qa
OUT=$LAB/out
mkdir -p "$OUT"
ORIG=tests/fixtures/wasm/clipping.wasm
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
RUNNER=$CARGO_TARGET_DIR/release/begira-lab-037-runner
WIRMINSTR=$CARGO_TARGET_DIR/release/begira-lab-037-wirm-instr
WHAMM=$PWD/.lab-tools/bin/whamm
RESUMEN=$OUT/resultados.txt
: > "$RESUMEN"
log() { echo "[ensayo] $*" | tee -a "$RESUMEN"; }

log "== 1. Huella del original (antes) =="
sha256sum "$ORIG" | tee -a "$RESUMEN"
ORIG_SHA=$(sha256sum "$ORIG" | cut -d' ' -f1)

log "== 2. Herramientas de laboratorio =="
if [ ! -x "$WHAMM" ]; then
  log "instalando whamm en .lab-tools (cargo install --root $PWD/.lab-tools whamm)"
  cargo install --root "$PWD/.lab-tools" whamm >>"$OUT/whamm-install.log" 2>&1
fi
log "whamm: $("$WHAMM" --version)"
log "wirm: crate 6.0.0 sin binario (cargo install lo rechaza); se usa via API (wirm-instr/)"
cargo build --release --quiet --manifest-path $LAB/runner/Cargo.toml
cargo build --release --quiet --manifest-path $LAB/wirm-instr/Cargo.toml
log "runner y wirm-instr compilados en $CARGO_TARGET_DIR/release"

log "== 3. Whamm sobre clipping.wasm (errores reales incluidos) =="
run_whamm() { # nombre, resto de args...
  nombre=$1; shift
  set +e
  "$WHAMM" instr "$@" >"$OUT/$nombre.log" 2>&1
  rc=$?
  set -e
  log "whamm $nombre: exit=$rc (detalle en out/$nombre.log)"
  tail -n 2 "$OUT/$nombre.log" | tee -a "$RESUMEN" || true
}
run_whamm whamm-report --script $LAB/probes/calls-report.mm --app "$ORIG" -o "$OUT/clipping-whamm-report.wasm"
run_whamm whamm-imported-noreport --script $LAB/probes/calls-report.mm --app "$ORIG" --no-report -o "$OUT/clipping-whamm-imported.wasm"
run_whamm whamm-merged --script $LAB/probes/calls-report.mm --app "$ORIG" --no-report -l merged -o "$OUT/clipping-whamm-merged.wasm"
run_whamm whamm-wei --script $LAB/probes/calls-report.mm --wei -o "$OUT/mon.wasm"
run_whamm whamm-empty --script $LAB/probes/func-entry.mm --app "$ORIG" -o "$OUT/clipping-whamm-empty.wasm"

log "== 4. Copia Wirm (API, global exportado, 0 imports) =="
"$WIRMINSTR" "$ORIG" "$OUT/clipping-wirm.wasm" 2>&1 | tee -a "$RESUMEN"

log "== 5. Equivalencia de salidas (original vs copias que instancian) =="
for caso in $LAB/cases/*.tsv; do
  nombre=$(basename "$caso" .tsv)
  "$RUNNER" "$ORIG" "$caso" 2>/dev/null >"$OUT/salida-original-$nombre.txt"
  for copia in wirm whamm-empty; do
    case $copia in
      wirm) wasm=$OUT/clipping-wirm.wasm ;;
      whamm-empty) wasm=$OUT/clipping-whamm-empty.wasm ;;
    esac
    "$RUNNER" "$wasm" "$caso" 2>/dev/null >"$OUT/salida-$copia-$nombre.txt"
    if cmp -s "$OUT/salida-original-$nombre.txt" "$OUT/salida-$copia-$nombre.txt"; then
      log "caso $nombre vs $copia: IGUALES"
    else
      log "caso $nombre vs $copia: DIFIEREN (ver diff)"
      diff "$OUT/salida-original-$nombre.txt" "$OUT/salida-$copia-$nombre.txt" | tee -a "$RESUMEN" || true
    fi
  done
done

log "== 6. Contador legible en la copia Wirm (global exportado) =="
for caso in $LAB/cases/*.tsv; do
  nombre=$(basename "$caso" .tsv)
  valor=$("$RUNNER" "$OUT/clipping-wirm.wasm" "$caso" 2>&1 >/dev/null | grep "global lab037_calls" || echo "sin-global")
  log "caso $nombre: $valor"
done

log "== 7. Coste: original vs copia Wirm (lote grande, 5 repeticiones) =="
for wasm in "$ORIG" "$OUT/clipping-wirm.wasm"; do
  log "-- $wasm"
  "$RUNNER" "$wasm" $LAB/cases/grande.tsv --repeat 5 2>&1 >/dev/null \
    | grep -E "compile_ms|rep=" | tee -a "$RESUMEN" || true
done

log "== 8. Huellas: original intacto y copias identificadas =="
sha256sum "$ORIG" "$OUT"/*.wasm | tee -a "$RESUMEN"
DESPUES_SHA=$(sha256sum "$ORIG" | cut -d' ' -f1)
if [ "$ORIG_SHA" = "$DESPUES_SHA" ]; then
  log "ORIGINAL INTACTO: sha256 antes = despues ($ORIG_SHA)"
else
  log "ERROR: el original CAMBIO ($ORIG_SHA -> $DESPUES_SHA)"
  exit 1
fi
stat -c '%n %s bytes' "$ORIG" "$OUT"/*.wasm | tee -a "$RESUMEN"
log "fin del ensayo; salidas en $OUT/"
