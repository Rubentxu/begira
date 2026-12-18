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
#   5. Paridad BEG-070: cada artefacto (original y cada copia) se
#      contrasta de forma independiente contra la colección
#      versionada demo/clipping/casos-v1.txt (ESP. por caso). Toda
#      divergencia nombra caso y copia, se acumula y hace fallar el
#      ensayo con exit 1. Incluye el control alterado (1 byte en una
#      copia temporal del esperado debe detectarse) y registra las
#      huellas sha256 de colección, casos y artefactos en
#      out/huellas.txt. Variable ENSAYO_CASOS: ruta alternativa a la
#      colección (p. ej. una copia temporal alterada en 1 byte).
#   6. Contador legible en la copia Wirm y coste con el runner
#      (fixtures históricos de coste en cases/).
#   7. Huella sha256 del original (después): debe ser idéntica.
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
CASOS=${ENSAYO_CASOS:-demo/clipping/casos-v1.txt}
RESUMEN=$OUT/resultados.txt
HUELLAS=$OUT/huellas.txt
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

log "== 5. Paridad BEG-070: cada copia contra la colección versionada =="
: > "$HUELLAS"
fallos=0
fallos_detalle=""
if ! grep -q '^# beg070-casos version=1' "$CASOS"; then
  log "FALLO PARIDAD: $CASOS sin cabecera de colección v1 (# beg070-casos version=1)"
  exit 1
fi
log "colección: $CASOS"
sha256sum "$CASOS" | tee -a "$RESUMEN" "$HUELLAS"
extraer() { # nombre seccion destino
  awk -F'\t' -v nom="$1" -v sec="$2" '
    $1 == "CASO" { en = ($2 == nom); modo = ""; next }
    en && $0 == sec { modo = sec; next }
    en && $0 == "ESPERADO" && sec == "WIRE" { modo = ""; next }
    en && $0 == "FIN" { modo = ""; en = 0; next }
    en && modo == sec { print }
  ' "$CASOS" >"$3"
}
for nombre in $(awk -F'\t' '$1 == "CASO" { print $2 }' "$CASOS"); do
  extraer "$nombre" WIRE "$OUT/wire-$nombre.tsv"
  extraer "$nombre" ESPERADO "$OUT/esperado-$nombre.txt"
  if [ ! -s "$OUT/wire-$nombre.tsv" ] || [ ! -s "$OUT/esperado-$nombre.txt" ]; then
    log "FALLO PARIDAD caso $nombre copia extraccion: WIRE/ESPERADO vacíos desde $CASOS"
    fallos=$((fallos + 1))
    fallos_detalle="$fallos_detalle caso:$nombre/copia:extraccion;"
    continue
  fi
  sha256sum "$OUT/wire-$nombre.tsv" "$OUT/esperado-$nombre.txt" >>"$HUELLAS"
  for copia in original wirm whamm-empty; do
    case $copia in
      original) wasm=$ORIG ;;
      wirm) wasm=$OUT/clipping-wirm.wasm ;;
      whamm-empty) wasm=$OUT/clipping-whamm-empty.wasm ;;
    esac
    set +e
    "$RUNNER" "$wasm" "$OUT/wire-$nombre.tsv" >"$OUT/salida-$copia-$nombre.txt" 2>"$OUT/runner-$copia.log"
    rc=$?
    set -e
    if [ "$rc" -ne 0 ]; then
      log "FALLO PARIDAD caso $nombre copia $copia: runner exit=$rc"
      tail -n 3 "$OUT/runner-$copia.log" | tee -a "$RESUMEN" || true
      fallos=$((fallos + 1))
      fallos_detalle="$fallos_detalle caso:$nombre/copia:$copia(rc=$rc);"
    elif cmp -s "$OUT/esperado-$nombre.txt" "$OUT/salida-$copia-$nombre.txt"; then
      log "caso $nombre copia $copia: IGUAL"
    else
      log "FALLO PARIDAD caso $nombre copia $copia: DIFIERE de la colección (ver diff)"
      diff "$OUT/esperado-$nombre.txt" "$OUT/salida-$copia-$nombre.txt" | head -n 20 | tee -a "$RESUMEN" || true
      fallos=$((fallos + 1))
      fallos_detalle="$fallos_detalle caso:$nombre/copia:$copia;"
    fi
  done
done

log "== 5b. Control alterado: 1 byte en copia temporal debe detectarse =="
if [ "$fallos" -eq 0 ]; then
  CTRL=$OUT/control-alterado
  mkdir -p "$CTRL"
  cp "$OUT/esperado-justo_sobre.txt" "$CTRL/esperado.txt"
  sed -i 's/px/pt/' "$CTRL/esperado.txt"
  ndiff=$(cmp -l "$OUT/esperado-justo_sobre.txt" "$CTRL/esperado.txt" | wc -l)
  if [ "$ndiff" -eq 1 ] && ! cmp -s "$CTRL/esperado.txt" "$OUT/salida-original-justo_sobre.txt"; then
    log "CONTROL ALTERADO ok: caso justo_sobre, copia temporal difiere en $ndiff byte y se detecta contra la salida"
  else
    log "FALLO PARIDAD caso justo_sobre copia control-alterada: el byte alterado NO se detectó (ndiff=$ndiff)"
    fallos=$((fallos + 1))
    fallos_detalle="$fallos_detalle caso:justo_sobre/copia:control-alterada;"
  fi
  sha256sum "$CTRL/esperado.txt" | tee -a "$RESUMEN" "$HUELLAS"
else
  log "control alterado omitido: ya hay $fallos fallos de paridad"
fi

log "== 5c. Huellas de los artefactos utilizados =="
for artefacto in "$ORIG" "$OUT/clipping-wirm.wasm" "$OUT/clipping-whamm-empty.wasm" "$RUNNER" "$WIRMINSTR"; do
  if [ -f "$artefacto" ]; then
    sha256sum "$artefacto" | tee -a "$RESUMEN" "$HUELLAS"
  else
    log "huella ausente (artefacto no generado): $artefacto"
  fi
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
sha256sum "$ORIG" "$OUT"/*.wasm | tee -a "$RESUMEN" >>"$HUELLAS"
DESPUES_SHA=$(sha256sum "$ORIG" | cut -d' ' -f1)
if [ "$ORIG_SHA" = "$DESPUES_SHA" ]; then
  log "ORIGINAL INTACTO: sha256 antes = despues ($ORIG_SHA)"
else
  log "ERROR: el original CAMBIO ($ORIG_SHA -> $DESPUES_SHA)"
  exit 1
fi
stat -c '%n %s bytes' "$ORIG" "$OUT"/*.wasm | tee -a "$RESUMEN"
if [ "$fallos" -gt 0 ]; then
  log "RESULTADO PARIDAD BEG-070: FAIL fallos=$fallos detalle:$fallos_detalle"
  log "fin del ensayo; salidas en $OUT/"
  exit 1
fi
log "RESULTADO PARIDAD BEG-070: PASS (original y copias contra la colección; control alterado detectado; huellas en $HUELLAS)"
log "fin del ensayo; salidas en $OUT/"
