#!/usr/bin/env bash
# BEG-105 — Verificación reproducible (DoD):
#   1. Recaptura desde las fuentes versionadas == fixture versionado.
#   2. Reproducción pura (sin navegador) de la sesión capturada:
#      mismo veredicto global registrado (PASS), fixture sin cambios.
#   3. Divergencia provocada en una copia: DIVERGENCIA con el primer
#      evento divergente identificado, fixture original intacto.
#   4. Fixtures incompletos (sin versión, sin canal, sin origen,
#      payload manipulado sin actualizar su huella): RECHAZADO antes
#      de ejecutar evento alguno.
#   5. Referencia: puerta pura del repo sigue verde sin escribir
#      registro (--sin-registro).
# Un código de salida distinto del esperado detiene el ensayo.
#
# Uso: bash lab/105-sesion-fixture/verificar_beg105.sh
# Requiere: python3 (solo biblioteca estándar) y node (paso 5).
# El temporal vive dentro de este directorio (no en /tmp): el
# entorno de laboratorio puede tener /tmp lleno.
set -u
export PYTHONDONTWRITEBYTECODE=1

esperar_codigo() {
  if [ "$2" != "$1" ]; then
    echo "FAIL $3: código de salida $2, esperado $1 — el ensayo se detiene"
    exit 1
  fi
  echo "OK $3: código $2 (esperado)"
}

rechazado() {
  local etiqueta="$1" fixture="$2" res="$3" cod
  python3 "$HERE/reproducir_sesion.py" --fixture "$fixture" --resultado "$res"
  cod=$?
  esperar_codigo 2 "$cod" "$etiqueta"
  python3 - "$res" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
assert d["veredicto"] == "RECHAZADO_INCOMPLETO", d["veredicto"]
assert d["eventos_ejecutados"] == 0, d["eventos_ejecutados"]
assert d["navegador_lanzado"] is False
print("  veredicto:", d["veredicto"], "| motivos:", d["motivos"])
PY
}

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$HERE/../.." && pwd)"
FIXTURE="$HERE/sesion-fixture.json"
TMP="$(mktemp -d "$HERE/.tmp-verif-XXXXXX")"
cleanup() { rm -rf "$TMP"; }
trap cleanup EXIT
mkdir -p "$TMP/node-tmp"

echo "== 1. recaptura desde fuentes versionadas == fixture versionado =="
python3 "$HERE/capturar_sesion.py" --salida "$TMP/sesion-recapturada.json"
esperar_codigo 0 "$?" "capturar_sesion"
if ! cmp -s "$FIXTURE" "$TMP/sesion-recapturada.json"; then
  echo "FAIL la recaptura difiere del fixture versionado"
  diff "$FIXTURE" "$TMP/sesion-recapturada.json" | head -40
  exit 1
fi
echo "OK recaptura idéntica al fixture versionado"

echo "== 2. reproducción pura de la sesión real capturada (DoD) =="
HUELLA_ANTES="$(sha256sum "$FIXTURE" | cut -d' ' -f1)"
python3 "$HERE/reproducir_sesion.py"
esperar_codigo 0 "$?" "reproducción compatible"
HUELLA_DESPUES="$(sha256sum "$FIXTURE" | cut -d' ' -f1)"
if [ "$HUELLA_ANTES" != "$HUELLA_DESPUES" ]; then
  echo "FAIL el fixture cambió durante la reproducción"
  exit 1
fi
echo "OK fixture sin cambios sha256=$HUELLA_ANTES"
python3 - "$HERE/resultado-reproduccion.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
assert d["veredicto"] == "PASS", d["veredicto"]
assert d["navegador_lanzado"] is False
assert d["veredicto_registrado_global"] == d["veredicto_reproducido_global"] == "PASS"
assert d["primer_evento_divergente"] is None
assert d["fixture"]["sin_cambios"] is True
for e in d["eventos"]:
    print(f"  seq={e['seq']} {e['id']}: registrado={e['veredicto_registrado']} "
          f"reproducido={e['veredicto_reproducido']} coincide={e['coincide']}")
print(f"eventos={len(d['eventos'])} checks={len(d['checks'])}")
PY

echo "== 3. divergencia provocada en copia (primer evento divergente) =="
python3 - "$FIXTURE" "$TMP/divergente.json" "$HERE" <<'PY'
import json, sys
from pathlib import Path
sys.path.insert(0, sys.argv[3])
from reproducir_sesion import huella_payload
fx = json.load(open(sys.argv[1], encoding="utf-8"))
ev = fx["eventos"][3]  # regresion-beg058
ev["payload"]["checks"][3]["ok"] = False
ev["huella_payload"] = huella_payload(ev["payload"])
Path(sys.argv[2]).write_text(
    json.dumps(fx, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
print("copia mutada: evento 4, checks[3].ok=false, huella actualizada")
PY
python3 "$HERE/reproducir_sesion.py" --fixture "$TMP/divergente.json" \
  --resultado "$TMP/res-divergente.json"
esperar_codigo 1 "$?" "divergencia provocada"
python3 - "$TMP/res-divergente.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
assert d["veredicto"] == "DIVERGENCIA", d["veredicto"]
pd = d["primer_evento_divergente"]
assert pd["seq"] == 4 and pd["id"] == "regresion-beg058", pd
assert "checks[3]" in pd["campo"], pd["campo"]
assert pd["esperado"] == "PASS" and pd["obtenido"] == "FAIL", pd
assert [e["coincide"] for e in d["eventos"]] == [True, True, True, False]
print("  primer_evento_divergente:", pd)
PY
HUELLA_TRAS_DIV="$(sha256sum "$FIXTURE" | cut -d' ' -f1)"
if [ "$HUELLA_ANTES" != "$HUELLA_TRAS_DIV" ]; then
  echo "FAIL el fixture original cambió tras la divergencia"
  exit 1
fi
echo "OK fixture original intacto tras la divergencia"

echo "== 4. fixtures incompletos: rechazo antes de ejecutar =="
python3 - "$FIXTURE" "$TMP" <<'PY'
import json, sys
from pathlib import Path
src, tmp = sys.argv[1], Path(sys.argv[2])
base = json.load(open(src, encoding="utf-8"))

def guardar(nombre, mutar):
    fx = json.loads(json.dumps(base))
    mutar(fx)
    (tmp / nombre).write_text(
        json.dumps(fx, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

guardar("sin-version.json", lambda fx: fx["eventos"][1].pop("version"))
guardar("sin-canal.json", lambda fx: fx["eventos"][0]["canal"].pop("gesto"))
guardar("sin-origen.json", lambda fx: fx["eventos"][2].pop("origen"))
# Payload manipulado sin actualizar huella_payload: se rechaza en la
# validación previa (huella), no como divergencia de veredicto.
guardar("huella-manipulada.json",
        lambda fx: fx["eventos"][1]["payload"].__setitem__("step_id", "otro-paso"))
print("copias incompletas generadas en", tmp)
PY
rechazado "sin versión (evento 2)" "$TMP/sin-version.json" "$TMP/res-sin-version.json"
rechazado "sin canal.gesto (evento 1)" "$TMP/sin-canal.json" "$TMP/res-sin-canal.json"
rechazado "sin origen (evento 3)" "$TMP/sin-origen.json" "$TMP/res-sin-origen.json"
rechazado "huella manipulada sin actualizar" "$TMP/huella-manipulada.json" "$TMP/res-huella.json"

echo "== 5. referencia: puerta pura del repo (sin registro) =="
(cd "$REPO" && TMPDIR="$TMP/node-tmp" \
  node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro)
esperar_codigo 0 "$?" "puerta pura de referencia"

echo "BEG-105 OK: reproducción PASS (4 eventos), divergencia en seq 4, 4 rechazos previos, puerta pura verde"
echo "TMP=$TMP (eliminado al salir; el fixture y resultado-reproduccion.json quedan en lab/105-sesion-fixture/)"
