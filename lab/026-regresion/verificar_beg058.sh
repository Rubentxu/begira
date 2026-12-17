#!/usr/bin/env bash
# BEG-058 — Verificación reproducible (DoD):
#   1. Produce un hallazgo real con la CLI de Begira (serve --pty +
#      uat/start + finding preview/save/show, BEG-053: revisión
#      efímera exigida al guardar y begira_version/app_version
#      distinguidas en la exportación) y lo vuelca SIN cambios a
#      hallazgo-exportado.json de este laboratorio.
#   2. Genera escenario.json (aprobado por separado) vinculado por
#      identidad (hallazgo_id producido) y canal (teclado, fino
#      coherente con el operator declarado).
#   3. Ejecuta el reproductor con esa pareja: la misma prueba de
#      teclado FALLA en la variante rota y PASA en la reparada, en
#      dos perfiles limpios, comparando la huella sha256 del
#      documento inicial (y la del fichero del hallazgo).
#   4. Casos adversos: escenario ausente y escenario incompatible
#      (canal agente frente a operator) → PENDIENTE declarado antes
#      de abrir ningún navegador (salida 2, navegador_lanzado=false).
# Sin sesiones humanas reutilizadas: cada corrida parte de un
# contexto Playwright nuevo. Sin red externa (servidor local del
# propio ejecutor y socket unix local).
#
# Uso:  bash lab/026-regresion/verificar_beg058.sh
# Requiere: cargo (solo si falta el binario), python3 + playwright
# y PLAYWRIGHT_BROWSERS_PATH (defecto /tmp/beg026-pw-browsers).
set -u
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$HERE/../.." && pwd)"
BIN="${BEGIRA_BIN:-$REPO/target/debug/begira}"
export PLAYWRIGHT_BROWSERS_PATH="${PLAYWRIGHT_BROWSERS_PATH:-/tmp/beg026-pw-browsers}"

if [ ! -x "$BIN" ]; then
  echo "== construyendo begira =="
  (cd "$REPO" && CARGO_TARGET_DIR="$REPO/target" cargo build) || exit 1
fi

TMP="$(mktemp -d /tmp/beg058-XXXXXX)"
PROJ="$TMP/proyecto"; DATA="$TMP/datos"; SOCK="$TMP/s.sock"
mkdir -p "$PROJ" "$DATA"
printf '[package]\nname = "demo"\n' > "$PROJ/Cargo.toml"
PROJ_REAL="$(python3 -c 'import os,sys; print(os.path.realpath(sys.argv[1]))' "$PROJ")"

"$BIN" serve --socket "$SOCK" --retain-secs 30 --pty --cols 100 --rows 24 \
  --silence-ms 60000 --findings-dir "$DATA" \
  -- /bin/sh -c "printf 'salida normal\n'; sleep 25" >"$TMP/serve.log" 2>&1 &
SERVE_PID=$!
cleanup() { kill "$SERVE_PID" 2>/dev/null; wait "$SERVE_PID" 2>/dev/null; }
trap cleanup EXIT

for _ in $(seq 1 100); do [ -S "$SOCK" ] && break; sleep 0.05; done
[ -S "$SOCK" ] || { echo "FAIL socket no apareció"; cat "$TMP/serve.log"; exit 1; }

echo "== uat/start (canal operator) =="
curl -s --unix-socket "$SOCK" -X POST \
  "http://localhost/uat/start?journey=locate-project&expected_dir=$PROJ_REAL&channel=operator&evidence=screen,notice"
echo

echo "== finding preview (emite la revisión efímera BEG-053) =="
PREVIEW="$("$BIN" finding --socket "$SOCK" preview --step confirm-folder --app-version ensayo-beg058-1.0)"
echo "$PREVIEW"
REV="$(printf '%s' "$PREVIEW" | python3 -c 'import json,sys; print(json.load(sys.stdin)["revision"])')"

echo "== finding save (exige --revision; fragmentos elegidos) =="
SAVE="$("$BIN" finding --socket "$SOCK" save --step confirm-folder \
  --fragments hechos,hipotesis,reproduccion,marcas --revision "$REV" \
  --app-version ensayo-beg058-1.0)"
echo "$SAVE"
ID="$(printf '%s' "$SAVE" | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])')"

echo "== finding show --format json > hallazgo-exportado.json (sin cambios) =="
"$BIN" finding --socket "$SOCK" show --id "$ID" --format json > "$HERE/hallazgo-exportado.json"
cat "$HERE/hallazgo-exportado.json"
cleanup; trap - EXIT

echo "== escenario.json aprobado por separado (identidad + canal) =="
python3 - "$ID" "$HERE/escenario.json" <<'PY'
import json, sys
fid, out = sys.argv[1], sys.argv[2]
escenario = {
    "schema": "begira.escenario-regresion/1",
    "nota": ("Escenario de prueba aprobado por separado del hallazgo "
             "(BEG-058): el ejecutor lo consume junto a la exportación "
             "real sin escribir nada dentro del JSON del hallazgo. "
             "La revisión efímera de la preview (BEG-053) no persiste "
             "en la exportación; el vínculo es identidad + canal."),
    "vinculo": {"hallazgo_id": fid, "canal": "teclado"},
    "pagina_defectuosa": "tests/pages/channel-form-bloqueado.html",
    "pagina_corregida": "tests/pages/channel-form-corregido.html",
    "control": "exportar-png",
    "campo_inicial": "nombre",
    "max_tab": 8,
    "aserto": "contador-teclado==1 y estado contiene «vía teclado»",
}
open(out, "w", encoding="utf-8").write(json.dumps(escenario, ensure_ascii=False, indent=2) + "\n")
print(out)
PY

echo "== compatible: rota FALLA / reparada PASA (dos perfiles limpios) =="
python3 "$HERE/run_regression.py"
echo "compatible_exit=$?"

echo "== adverso: escenario ausente → PENDIENTE sin navegador =="
python3 "$HERE/run_regression.py" --escenario "$TMP/no-existe.json" \
  --resultado "$TMP/pendiente-ausente.json" --informe "$TMP/pendiente-ausente.md"
echo "ausente_exit=$? (esperado 2)"
python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print("veredicto:", d["veredicto"], "| navegador_lanzado:", d["navegador_lanzado"], "| motivos:", d["motivos"])' "$TMP/pendiente-ausente.json"

echo "== adverso: escenario incompatible (canal agente) → PENDIENTE sin navegador =="
python3 - "$HERE/escenario.json" "$TMP/escenario-incompatible.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
d["vinculo"]["canal"] = "agente"
open(sys.argv[2], "w", encoding="utf-8").write(json.dumps(d, ensure_ascii=False, indent=2) + "\n")
PY
python3 "$HERE/run_regression.py" --escenario "$TMP/escenario-incompatible.json" \
  --resultado "$TMP/pendiente-incompatible.json" --informe "$TMP/pendiente-incompatible.md"
echo "incompatible_exit=$? (esperado 2)"
python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print("veredicto:", d["veredicto"], "| navegador_lanzado:", d["navegador_lanzado"], "| motivos:", d["motivos"])' "$TMP/pendiente-incompatible.json"

echo "== huellas (resultado.json del caso compatible) =="
python3 - "$HERE/resultado.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
ia = d["intento_automatico"]
print("hallazgo sha256 antes/despues:", d["hallazgo"]["huella_sha256_antes"], "/", d["hallazgo"]["huella_sha256_despues"], "sin_cambios:", d["hallazgo"]["sin_cambios"])
print("defectuosa limpio-1 huella:", ia["defectuosa"]["huella_documento_inicial_sha256"], ia["defectuosa"]["veredicto"])
print("defectuosa limpio-2 huella:", ia["defectuosa_perfil2"]["huella_documento_inicial_sha256"], ia["defectuosa_perfil2"]["veredicto"])
print("corregida huella:", ia["corregida"]["huella_documento_inicial_sha256"], ia["corregida"]["veredicto"])
PY
echo "TMP=$TMP (artefactos adversos; el hallazgo y el escenario quedan en lab/026-regresion/)"
