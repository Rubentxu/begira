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
#   6. (BEG-114) Cruce de contadores: payload con sumas coherentes
#      pero planificadas nunca ejecutadas -> DIVERGENCIA artefacto.
#   7. (BEG-114) Mutación temporal en validar_vinculo() de producción
#      (lab/026-regresion/run_regression.py) -> DIVERGENCIA semántica
#      en seq 3; restaurada siempre (trap) y reverificada en PASS.
#   8. (BEG-136) Reducción a regresión mínima: 4 -> 2 eventos con el
#      predicado semántico importado (7 intentos, 4 descartes,
#      mínimo-1); el fixture reducido reproduce PASS.
#   9. (BEG-136) La misma mutación de regla hace fallar la regresión
#      reducida (semántico seq 2, artefacto intacto) y el reductor
#      declara OBJETIVO_NO_REPRODUCE sin emitir fixture; restaurada.
#  10. (BEG-136) Datos no aprobados jamás entran: hallazgo extra con
#      `pantalla` fuera de authorized_fragments se descarta antes de
#      evaluar; el contaminado cierra sin fixture reducido.
#  11. (BEG-136) Presupuesto agotado declarado y objetivo solo
#      artefacto rechazado; comparación de tiempos puro completo
#      frente a reducido (mediana en proceso).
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
cleanup() {
  # BEG-114 paso 7: restaurar siempre la regla de producción mutada.
  if [ -f "$TMP/run-regression-backup.py" ]; then
    cp -f "$TMP/run-regression-backup.py" \
      "$REPO/lab/026-regresion/run_regression.py" || true
  fi
  rm -rf "$TMP"
}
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
# BEG-114 AC1: nivel por evento; funcional nunca alcanzado aquí.
assert d["resumen_niveles"] == {"validacion_de_artefacto": 1,
                                 "replay_semantico": 3,
                                 "replay_funcional": 0}, d["resumen_niveles"]
assert [e["nivel_alcanzado"] for e in d["eventos"]] == [
    "validacion_de_artefacto", "replay_semantico",
    "replay_semantico", "replay_semantico"]
for e in d["eventos"]:
    assert e["replay_funcional"]["alcanzado"] is False, e["id"]
    assert e["validacion_de_artefacto"]["nivel"] == "validacion_de_artefacto"
assert d["eventos"][0]["replay_semantico"]["alcanzado"] is False
assert "ejecutarNivel" in d["eventos"][0]["replay_semantico"]["motivo"]
for e in d["eventos"][1:]:
    assert e["replay_semantico"]["alcanzado"] is True, e["id"]
    assert "run_regression.py" in e["replay_semantico"]["regla_produccion"]
for e in d["eventos"]:
    print(f"  seq={e['seq']} {e['id']}: registrado={e['veredicto_registrado']} "
          f"reproducido={e['veredicto_reproducido']} coincide={e['coincide']} "
          f"nivel={e['nivel_alcanzado']}")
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
assert pd["nivel"] == "validacion_de_artefacto", pd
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

echo "== 6. (BEG-114 AC3) cruce: sumas coherentes, planificadas no ejecutadas =="
python3 - "$FIXTURE" "$TMP/cruce-roto.json" "$HERE" <<'PY'
import json, sys
from pathlib import Path
sys.path.insert(0, sys.argv[3])
from reproducir_sesion import huella_payload
fx = json.load(open(sys.argv[1], encoding="utf-8"))
nivel = fx["eventos"][0]["payload"]["niveles"]["puro"]
# 13 planificadas jamás ejecutadas: declarados y sumas cuadran entre
# sí (40==40) pero planificadas sigue en 53: solo el cruce lo caza.
nivel["pruebas_ejecutadas"] = 40
nivel["aprobadas"] = 40
for f in nivel["ficheros"]:
    if f["fichero"] == "ax-inspect.test.mjs":
        f["ejecutadas"] = 1
        f["aprobadas"] = 1
ev = fx["eventos"][0]
ev["huella_payload"] = huella_payload(ev["payload"])
Path(sys.argv[2]).write_text(
    json.dumps(fx, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
print("copia mutada: evento 1, aprobadas=ejecutadas=40 planificadas=53, huella actualizada")
PY
python3 "$HERE/reproducir_sesion.py" --fixture "$TMP/cruce-roto.json" \
  --resultado "$TMP/res-cruce.json"
esperar_codigo 1 "$?" "cruce de contadores (BEG-114 AC3)"
python3 - "$TMP/res-cruce.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
assert d["veredicto"] == "DIVERGENCIA", d["veredicto"]
pd = d["primer_evento_divergente"]
assert pd["seq"] == 1 and pd["id"] == "puerta-pura-capturada", pd
assert pd["nivel"] == "validacion_de_artefacto", pd
assert "cruce_contadores" in pd["campo"], pd["campo"]
assert pd["esperado"] == "PASS" and pd["obtenido"] == "FAIL", pd
ev1 = d["eventos"][0]
assert ev1["nivel_alcanzado"] == "validacion_de_artefacto", ev1
assert ev1["replay_semantico"]["alcanzado"] is False
print("  primer_evento_divergente:", pd["campo"], "|", pd["detalle"])
PY

echo "== 7. (BEG-114 AC2/AC4) mutación temporal en regla de producción =="
REGRESION_PY="$REPO/lab/026-regresion/run_regression.py"
cp -f "$REGRESION_PY" "$TMP/run-regression-backup.py"
SHA_REG_ANTES="$(sha256sum "$REGRESION_PY" | cut -d' ' -f1)"
python3 - "$REGRESION_PY" <<'PY'
import sys
from pathlib import Path
ruta = Path(sys.argv[1])
texto = ruta.read_text(encoding="utf-8")
viejo = 'fijado != hallazgo.get("id")'
nuevo = 'fijado == hallazgo.get("id")'
assert texto.count(viejo) == 1, texto.count(viejo)
ruta.write_text(texto.replace(viejo, nuevo), encoding="utf-8")
print("mutación aplicada en validar_vinculo: identidad != -> ==")
PY
python3 "$HERE/reproducir_sesion.py" --fixture "$FIXTURE" \
  --resultado "$TMP/res-mutacion.json"
esperar_codigo 1 "$?" "mutación de regla de producción (BEG-114 AC2)"
python3 - "$TMP/res-mutacion.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
assert d["veredicto"] == "DIVERGENCIA", d["veredicto"]
pd = d["primer_evento_divergente"]
assert pd["seq"] == 3 and pd["id"] == "escenario-vinculado-beg058", pd
assert pd["nivel"] == "replay_semantico", pd
assert "validar_vinculo" in pd["campo"], pd["campo"]
assert pd["esperado"] == "VALIDO" and pd["obtenido"] == "INVALIDO", pd
assert [e["coincide"] for e in d["eventos"]] == [True, True, False, False], \
    [e["coincide"] for e in d["eventos"]]
# El artefacto del seq 3 sigue coherente: lo que falló es la regla.
assert d["eventos"][2]["validacion_de_artefacto"]["coincide"] is True
print("  primer_evento_divergente:", pd["campo"], "|", pd["detalle"])
PY
cp -f "$TMP/run-regression-backup.py" "$REGRESION_PY"
if ! cmp -s "$TMP/run-regression-backup.py" "$REGRESION_PY"; then
  echo "FAIL run_regression.py no restaurado tras la mutación"
  exit 1
fi
SHA_REG_DESPUES="$(sha256sum "$REGRESION_PY" | cut -d' ' -f1)"
if [ "$SHA_REG_ANTES" != "$SHA_REG_DESPUES" ]; then
  echo "FAIL sha256 de run_regression.py distinto tras restaurar"
  exit 1
fi
echo "OK regla de producción restaurada sha256=$SHA_REG_DESPUES"
rm -f "$TMP/run-regression-backup.py"
python3 "$HERE/reproducir_sesion.py"
esperar_codigo 0 "$?" "reproducción PASS tras revertir la mutación"

echo "== 8. (BEG-136) reducción a regresión mínima que conserva el resultado =="
python3 "$HERE/reducir_sesion.py" --fixture "$FIXTURE" \
  --salida "$TMP/reducida.json" --informe "$TMP/inf-reduccion.json"
esperar_codigo 0 "$?" "reducción del fixture real (BEG-136)"
python3 - "$TMP/inf-reduccion.json" "$FIXTURE" "$TMP/reducida.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
orig = json.load(open(sys.argv[2], encoding="utf-8"))
red = json.load(open(sys.argv[3], encoding="utf-8"))
assert d["veredicto"] in ("REDUCIDO", "PRESUPUESTO_AGOTADO"), d["veredicto"]
assert d["veredicto"] == "REDUCIDO" and d["minimo_1_alcanzado"] is True, d
assert d["presupuesto_agotado"] is False
assert d["objetivo"]["id"] == "regresion-beg058", d["objetivo"]
assert d["objetivo"]["nivel_objetivo"] == "replay_semantico", d["objetivo"]
assert "validar_vinculo" in d["objetivo"]["regla_produccion"], d["objetivo"]
assert d["intentos"] == 7, d["intentos"]
assert d["eliminaciones_aceptadas"] == 2, d["eliminaciones_aceptadas"]
assert d["descartes_del_predicado"] == 4, d["descartes_del_predicado"]
assert d["intentos"] == 1 + d["eliminaciones_aceptadas"] + d["descartes_del_predicado"]
assert d["descartados_no_aprobados"] == []
assert d["eventos_eliminados"] == ["puerta-pura-capturada",
                                  "escenario-vinculado-beg058"], d["eventos_eliminados"]
assert d["resultado"]["ids"] == ["hallazgo-exportado-beg058",
                                 "regresion-beg058"], d["resultado"]
assert d["resultado"]["bytes"] < d["fixture_original"]["bytes"]
assert [e["seq"] for e in red["eventos"]] == [1, 2]
assert red["schema"] == "begira.sesion-fixture/1"
assert red["veredicto_registrado_global"] == "PASS"
# Origen/versión/canal por evento: intactos frente al original.
por_id = {e["id"]: e for e in orig["eventos"]}
for e in red["eventos"]:
    o = por_id[e["id"]]
    assert e["origen"] == o["origen"], e["id"]
    assert e["version"] == o["version"], e["id"]
    assert e["canal"] == o["canal"], e["id"]
    assert e["payload"] == o["payload"], e["id"]
print(f"  reducción: intentos={d['intentos']} descartes={d['descartes_del_predicado']} "
      f"bytes {d['fixture_original']['bytes']}->{d['resultado']['bytes']}")
PY
python3 "$HERE/reproducir_sesion.py" --fixture "$TMP/reducida.json" \
  --resultado "$TMP/res-reducida.json"
esperar_codigo 0 "$?" "reproducción del fixture reducido (BEG-136 AC fixture conserva resultado)"
python3 - "$TMP/res-reducida.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
assert d["veredicto"] == "PASS" and d["veredicto_reproducido_global"] == "PASS", d["veredicto"]
assert d["resumen_niveles"] == {"validacion_de_artefacto": 0,
                                "replay_semantico": 2,
                                "replay_funcional": 0}, d["resumen_niveles"]
assert all(e["nivel_alcanzado"] == "replay_semantico" for e in d["eventos"])
print("  reducido PASS: 2 eventos, ambos replay_semantico (0 artefacto-solo)")
PY

echo "== 9. (BEG-136 AC1/AC4) mutación de regla hace fallar la regresión reducida =="
cp -f "$REGRESION_PY" "$TMP/run-regression-backup.py"
SHA_REG_ANTES="$(sha256sum "$REGRESION_PY" | cut -d' ' -f1)"
python3 - "$REGRESION_PY" <<'PY'
import sys
from pathlib import Path
ruta = Path(sys.argv[1])
texto = ruta.read_text(encoding="utf-8")
viejo = 'fijado != hallazgo.get("id")'
nuevo = 'fijado == hallazgo.get("id")'
assert texto.count(viejo) == 1, texto.count(viejo)
ruta.write_text(texto.replace(viejo, nuevo), encoding="utf-8")
print("mutación aplicada en validar_vinculo: identidad != -> ==")
PY
python3 "$HERE/reproducir_sesion.py" --fixture "$TMP/reducida.json" \
  --resultado "$TMP/res-reducida-mutada.json"
esperar_codigo 1 "$?" "mutación sobre la regresión reducida (BEG-136 AC1)"
python3 - "$TMP/res-reducida-mutada.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
assert d["veredicto"] == "DIVERGENCIA", d["veredicto"]
pd = d["primer_evento_divergente"]
assert pd["seq"] == 2 and pd["id"] == "regresion-beg058", pd
assert pd["nivel"] == "replay_semantico", pd
# AC4: el artefacto sigue coherente; lo que cayó es la ejecución
# semántica de la regla, no la validación de datos.
assert d["eventos"][1]["validacion_de_artefacto"]["coincide"] is True, d["eventos"][1]
assert d["eventos"][1]["replay_semantico"]["alcanzado"] is True
print("  primer_evento_divergente:", pd["campo"], "| artefacto coincide=true")
PY
python3 "$HERE/reducir_sesion.py" --fixture "$FIXTURE" \
  --salida "$TMP/reducida-mutada.json" --informe "$TMP/inf-mutada.json"
esperar_codigo 3 "$?" "reductor con regla mutada: objetivo no reproduce (BEG-136 AC1)"
test ! -e "$TMP/reducida-mutada.json" || { echo "FAIL se emitió fixture con la regla mutada"; exit 1; }
echo "OK sin fixture reducido bajo regla mutada"
cp -f "$TMP/run-regression-backup.py" "$REGRESION_PY"
if ! cmp -s "$TMP/run-regression-backup.py" "$REGRESION_PY"; then
  echo "FAIL run_regression.py no restaurado tras la mutación BEG-136"
  exit 1
fi
SHA_REG_DESPUES="$(sha256sum "$REGRESION_PY" | cut -d' ' -f1)"
[ "$SHA_REG_ANTES" = "$SHA_REG_DESPUES" ] || { echo "FAIL sha256 distinto tras restaurar (BEG-136)"; exit 1; }
echo "OK regla de producción restaurada sha256=$SHA_REG_DESPUES"
rm -f "$TMP/run-regression-backup.py"
python3 "$HERE/reducir_sesion.py" --fixture "$FIXTURE" \
  --salida "$TMP/reducida-restaurada.json" --informe "$TMP/inf-restaurada.json"
esperar_codigo 0 "$?" "reductor PASS tras revertir la mutación (BEG-136)"

echo "== 10. (BEG-136) exclusión de datos no aprobados (fragmentos BEG-119) =="
python3 - "$FIXTURE" "$TMP" "$HERE" <<'PY'
import copy, json, sys
from pathlib import Path
sys.path.insert(0, sys.argv[3])
from reproducir_sesion import huella_payload
base = json.load(open(sys.argv[1], encoding="utf-8"))
tmp = Path(sys.argv[2])
# Extra: hallazgo con `pantalla` presente pero fuera de
# authorized_fragments (omitido en la exportación): jamás entra.
fx = copy.deepcopy(base)
extra = copy.deepcopy(fx["eventos"][1])
extra["id"] = "hallazgo-extra-no-aprobado"
extra["payload"]["pantalla"] = {"autorizado_por_la_persona": False,
  "lineas": ["CENTINELA-PANTALLA-NO-APROBADA-BEG136"], "truncada": False}
extra["huella_payload"] = huella_payload(extra["payload"])
fx["eventos"].insert(2, extra)
for i, e in enumerate(fx["eventos"], 1):
    e["seq"] = i
(tmp / "con-extra.json").write_text(
    json.dumps(fx, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
# Contaminado: el propio hallazgo del vínculo, con pantalla no aprobada.
fx2 = copy.deepcopy(base)
fx2["eventos"][1]["payload"]["pantalla"] = {"autorizado_por_la_persona": False,
  "lineas": ["CENTINELA-PANTALLA-NO-APROBADA-BEG136"], "truncada": False}
fx2["eventos"][1]["huella_payload"] = huella_payload(fx2["eventos"][1]["payload"])
(tmp / "contaminado.json").write_text(
    json.dumps(fx2, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
print("copias generadas: extra no aprobado (5 eventos) y contaminado (4)")
PY
python3 "$HERE/reducir_sesion.py" --fixture "$TMP/con-extra.json" \
  --salida "$TMP/red-extra.json" --informe "$TMP/inf-extra.json"
esperar_codigo 0 "$?" "reducción con extra no aprobado descartado (BEG-136)"
python3 - "$TMP/inf-extra.json" "$TMP/red-extra.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
assert d["descartados_no_aprobados"] == [{"id": "hallazgo-extra-no-aprobado",
  "categoria": "hallazgo-exportado", "fragmentos_no_aprobados": ["pantalla"]}], d["descartados_no_aprobados"]
# Descartado antes de evaluar: los intentos son los del fixture limpio.
assert d["intentos"] == 7, d["intentos"]
assert d["resultado"]["ids"] == ["hallazgo-exportado-beg058", "regresion-beg058"]
texto = open(sys.argv[2], encoding="utf-8").read()
assert "CENTINELA-PANTALLA-NO-APROBADA-BEG136" not in texto
assert "hallazgo-extra-no-aprobado" not in texto
print("  centinela ausente del reducido; descartado_no_aprobados declarado")
PY
python3 "$HERE/reducir_sesion.py" --fixture "$TMP/contaminado.json" \
  --salida "$TMP/red-contaminado.json" --informe "$TMP/inf-contaminado.json"
esperar_codigo 3 "$?" "hallazgo contaminado: cierre sin regresión (BEG-136)"
test ! -e "$TMP/red-contaminado.json" || { echo "FAIL se emitió reducido desde datos no aprobados"; exit 1; }
python3 - "$TMP/inf-contaminado.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
assert d["veredicto"] == "OBJETIVO_NO_REPRODUCE", d["veredicto"]
assert d["salida_escrita"] is False
assert [x["id"] for x in d["descartados_no_aprobados"]] == ["hallazgo-exportado-beg058"]
print("  contaminado: veredicto", d["veredicto"], "| motivos:", d["motivos"])
PY

echo "== 11. (BEG-136) presupuesto acotado, objetivo artefacto y tiempos =="
python3 "$HERE/reducir_sesion.py" --presupuesto-intentos 2 \
  --salida "$TMP/red-presupuesto.json" --informe "$TMP/inf-presupuesto.json"
esperar_codigo 0 "$?" "presupuesto agotado declarado (BEG-136)"
python3 - "$TMP/inf-presupuesto.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
assert d["veredicto"] == "PRESUPUESTO_AGOTADO", d["veredicto"]
assert d["intentos"] == 2 and d["presupuesto_agotado"] is True
assert d["minimo_1_alcanzado"] is False
assert d["resultado"]["eventos"] == 3, d["resultado"]
print("  presupuesto=2: intentos=2, eventos=3, minimo_1=false (declarado)")
PY
python3 "$HERE/reducir_sesion.py" --objetivo puerta-pura-capturada \
  --salida "$TMP/red-puerta.json" --informe "$TMP/inf-puerta.json"
esperar_codigo 2 "$?" "objetivo solo validación de artefacto rechazado (BEG-136 AC4)"
test ! -e "$TMP/red-puerta.json" || { echo "FAIL se minimizó por artefacto sin semántico"; exit 1; }
python3 - "$FIXTURE" "$TMP/reducida.json" "$HERE" <<'PY'
import json, sys, time, statistics
sys.path.insert(0, sys.argv[3])
import reproducir_sesion as rep

def evaluar_todos(doc):
    contexto = {}
    for ev in doc["eventos"]:
        contexto.setdefault(ev["categoria"], ev["payload"])
    n = 0
    for ev in doc["eventos"]:
        rep.reproducir_evento(ev, contexto)
        sem = rep.semantico_evento(ev, contexto)
        n += 1 if sem["alcanzado"] else 0
    return n

completo = json.load(open(sys.argv[1], encoding="utf-8"))
reducido = json.load(open(sys.argv[2], encoding="utf-8"))
for _ in range(3):
    evaluar_todos(completo); evaluar_todos(reducido)
def mediana(doc, reps=30):
    ts = []
    for _ in range(reps):
        t0 = time.perf_counter(); evaluar_todos(doc); ts.append((time.perf_counter() - t0) * 1000)
    return statistics.median(ts)
ms_full = mediana(completo); ms_red = mediana(reducido)
print(f"  tiempo replay puro (mediana 30): completo={ms_full:.2f}ms reducido={ms_red:.2f}ms "
      f"ratio={ms_full / ms_red:.2f}x")
assert ms_red < ms_full, (ms_red, ms_full)
print("  E2E con navegador (BEG-026): NOT_RUN en este arnés puro; no es PASS")
PY

echo "BEG-105 OK: reproducción PASS (4 eventos), divergencia en seq 4, 4 rechazos previos, puerta pura verde, cruce AC3, mutación semántica BEG-114 y regresiones mínimas BEG-136 (reducción, mutación, no aprobados, presupuesto/tiempos)"
echo "TMP=$TMP (eliminado al salir; el fixture y resultado-reproduccion.json quedan en lab/105-sesion-fixture/)"
