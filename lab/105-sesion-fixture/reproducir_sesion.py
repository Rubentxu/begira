#!/usr/bin/env python3
"""BEG-105 — Reproductor puro de una sesión capturada como fixture.

Reutiliza las categorías ya exportadas en el repo (puerta BEG-042,
hallazgo `begira.finding/1` y escenario/regresión BEG-058/BEG-026)
sin crear un segundo motor de navegador: este ejecutor es puro
(solo biblioteca estándar, sin Playwright, sin red, sin subprocesos)
y recomputa el veredicto de cada evento desde su `payload` embebido
en el fixture versionado, comparándolo con el veredicto registrado
al capturar.

AC3 (validación previa, antes de ejecutar evento alguno): el fixture
debe declarar schema, origen de la sesión y, por evento, origen
(ruta + selector + sha256 del fichero fuente), versión, canal
(actor/medio/gesto del vocabulario BEG-088), payload con su
huella sha256 canónica y veredicto registrado; las `seq` deben ser
1..n consecutivas y los `id` únicos. Incompleto o manipulado sin
actualizar la huella -> RECHAZADO_INCOMPLETO, eventos_ejecutados=0,
salida 2.

AC2: si un veredicto recomputado difiere del registrado, la salida
es DIVERGENCIA (salida 1) y se identifica el primer evento
divergente por `seq` (id, categoría, campo, esperado, obtenido).
El ejecutor jamás escribe el fixture: registra su huella sha256
antes y después y la declara (`sin_cambios`).

Salidas: 0 PASS (mismo veredicto global registrado), 1 DIVERGENCIA,
2 RECHAZADO_INCOMPLETO (validación previa).
"""
import argparse
import hashlib
import json
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
FIXTURE_DEFECTO = HERE / "sesion-fixture.json"
SCHEMA_FIXTURE = "begira.sesion-fixture/1"
SCHEMA_RESULTADO = "begira.sesion-reproduccion/1"

# Vocabulario BEG-088, espejo de lab/026-regresion/run_regression.py
# y de src/uat.rs (`ObservedGesture::from_channel_str`).
ACTORES = {"operator", "agent", "uncertain"}
MEDIOS = {"terminal", "web"}
GESTOS = {"teclado", "raton", "agente", "lector"}
CATEGORIAS = {
    "puerta-corrida",
    "hallazgo-exportado",
    "escenario-regresion",
    "regresion-resultado",
}
VEREDICTOS_REGISTRABLES = {"PASS", "FAIL", "VALIDO", "INVALIDO"}
VEREDICTOS_OK = {"PASS", "VALIDO"}
HEX64 = re.compile(r"^[0-9a-f]{64}$")


def huella_sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def canonico(payload) -> bytes:
    return json.dumps(
        payload, ensure_ascii=False, sort_keys=True, separators=(",", ":")
    ).encode("utf-8")


def huella_payload(payload) -> str:
    return huella_sha256(canonico(payload))


def es_str_no_vacio(valor) -> bool:
    return isinstance(valor, str) and bool(valor)


def validar_fixture(doc):
    """AC3: motivos de rechazo previo. Vacío = fixture completo."""
    motivos = []
    if not isinstance(doc, dict):
        return ["fixture_no_es_objeto_json"]
    if doc.get("schema") != SCHEMA_FIXTURE:
        motivos.append(
            f"esquema_no_reconocido: {doc.get('schema')!r} != '{SCHEMA_FIXTURE}'"
        )
    if not es_str_no_vacio(doc.get("fixture_id")):
        motivos.append("fixture_sin_identidad (fixture_id)")
    origen_sesion = doc.get("origen_sesion")
    if not isinstance(origen_sesion, dict):
        motivos.append("sin_origen_sesion")
    else:
        if not es_str_no_vacio(origen_sesion.get("descripcion")):
            motivos.append("origen_sesion_sin_descripcion")
        fuentes = origen_sesion.get("fuentes")
        if not isinstance(fuentes, list) or not fuentes:
            motivos.append("origen_sesion_sin_fuentes")
    if not es_str_no_vacio(doc.get("veredicto_registrado_global")):
        motivos.append("sin_veredicto_registrado_global")
    eventos = doc.get("eventos")
    if not isinstance(eventos, list) or not eventos:
        return motivos + ["fixture_sin_eventos"]
    ids = set()
    for idx, ev in enumerate(eventos):
        seq_esperado = idx + 1
        donde = f"evento[{idx}]"
        if not isinstance(ev, dict):
            motivos.append(f"{donde}: no_es_objeto")
            continue
        if ev.get("seq") != seq_esperado:
            motivos.append(
                f"{donde}: seq_no_consecutivo (declarado={ev.get('seq')!r}, "
                f"esperado={seq_esperado})"
            )
        eid = ev.get("id")
        if not es_str_no_vacio(eid):
            motivos.append(f"{donde}: sin_id")
        elif eid in ids:
            motivos.append(f"{donde}: id_duplicado:{eid}")
        else:
            ids.add(eid)
        if ev.get("categoria") not in CATEGORIAS:
            motivos.append(f"{donde}: categoria_no_reconocida:{ev.get('categoria')!r}")
        origen = ev.get("origen")
        if not isinstance(origen, dict):
            motivos.append(f"{donde}: sin_origen")
        else:
            if not es_str_no_vacio(origen.get("ruta")):
                motivos.append(f"{donde}: origen_sin_ruta")
            if not es_str_no_vacio(origen.get("selector")):
                motivos.append(f"{donde}: origen_sin_selector")
            sha = origen.get("sha256_fichero_fuente")
            if not (isinstance(sha, str) and HEX64.match(sha)):
                motivos.append(f"{donde}: origen_sin_sha256_fichero_fuente_valido")
        if not es_str_no_vacio(ev.get("version")):
            motivos.append(f"{donde}: sin_version")
        canal = ev.get("canal")
        if not isinstance(canal, dict):
            motivos.append(f"{donde}: sin_canal")
        else:
            if canal.get("actor") not in ACTORES:
                motivos.append(f"{donde}: canal_actor_no_reconocido:{canal.get('actor')!r}")
            if canal.get("medio") not in MEDIOS:
                motivos.append(f"{donde}: canal_medio_no_reconocido:{canal.get('medio')!r}")
            if canal.get("gesto") not in GESTOS:
                motivos.append(f"{donde}: canal_gesto_no_reconocido:{canal.get('gesto')!r}")
        payload = ev.get("payload")
        if not isinstance(payload, dict):
            motivos.append(f"{donde}: sin_payload")
        else:
            declarada = ev.get("huella_payload")
            if not (isinstance(declarada, str) and HEX64.match(declarada)):
                motivos.append(f"{donde}: sin_huella_payload_valida")
            elif declarada != huella_payload(payload):
                motivos.append(f"{donde}: huella_payload_no_coincide_con_el_payload")
        veredicto = ev.get("veredicto_registrado")
        if not isinstance(veredicto, dict) or veredicto.get("veredicto") not in VEREDICTOS_REGISTRABLES:
            motivos.append(f"{donde}: sin_veredicto_registrado_valido")
    return motivos


def _fallo(token_fallo, campo, motivo, detalle=None):
    d = dict(detalle) if isinstance(detalle, dict) else {}
    d["motivo"] = motivo
    return {"veredicto": token_fallo, "campo": campo, "detalle": d}


def _ok(token_ok, detalle):
    return {"veredicto": token_ok, "campo": None, "detalle": detalle}


def reproducir_puerta(payload):
    niveles = payload.get("niveles")
    if not isinstance(niveles, dict) or not niveles:
        return _fallo("FAIL", "payload.niveles", "sin niveles registrados")
    if payload.get("fallo_real") is not None:
        return _fallo("FAIL", "payload.fallo_real", f"{payload.get('fallo_real')!r}")
    detalle = {}
    for nombre, nivel in niveles.items():
        ficheros = nivel.get("ficheros") or []
        suma = {
            "aprobadas": sum(f.get("aprobadas", 0) for f in ficheros),
            "ejecutadas": sum(f.get("ejecutadas", 0) for f in ficheros),
            "fallidas": sum(f.get("fallidas", 0) for f in ficheros),
            "planificadas": sum(f.get("planificadas", 0) for f in ficheros),
        }
        detalle[nombre] = {
            "estado": nivel.get("estado"),
            "aprobadas_declaradas": nivel.get("aprobadas"),
            "suma_ficheros_aprobadas": suma["aprobadas"],
            "fallidas_declaradas": nivel.get("fallidas"),
            "suma_ficheros_fallidas": suma["fallidas"],
        }
        base = f"payload.niveles.{nombre}"
        if nivel.get("estado") != "ok":
            return _fallo("FAIL", f"{base}.estado", f"estado={nivel.get('estado')!r} != 'ok'", detalle)
        if suma["aprobadas"] != nivel.get("aprobadas"):
            return _fallo("FAIL", f"{base}.aprobadas",
                          f"declaradas={nivel.get('aprobadas')} suma_ficheros={suma['aprobadas']}", detalle)
        if suma["ejecutadas"] != nivel.get("pruebas_ejecutadas"):
            return _fallo("FAIL", f"{base}.pruebas_ejecutadas",
                          f"declaradas={nivel.get('pruebas_ejecutadas')} suma_ficheros={suma['ejecutadas']}", detalle)
        if suma["planificadas"] != nivel.get("pruebas_planificadas"):
            return _fallo("FAIL", f"{base}.pruebas_planificadas",
                          f"declaradas={nivel.get('pruebas_planificadas')} suma_ficheros={suma['planificadas']}", detalle)
        if nivel.get("fallidas") != 0 or suma["fallidas"] != 0:
            return _fallo("FAIL", f"{base}.fallidas",
                          f"declaradas={nivel.get('fallidas')} suma_ficheros={suma['fallidas']}", detalle)
        if nivel.get("bloqueadas") != 0:
            return _fallo("FAIL", f"{base}.bloqueadas", f"bloqueadas={nivel.get('bloqueadas')}", detalle)
    return _ok("PASS", detalle)


def reproducir_hallazgo(payload):
    detalle = {
        "id": payload.get("id"),
        "outcome": (payload.get("hechos") or {}).get("outcome"),
        "step_id": payload.get("step_id"),
    }
    if payload.get("schema") != "begira.finding/1":
        return _fallo("INVALIDO", "payload.schema", f"{payload.get('schema')!r}", detalle)
    for campo in ("id", "begira_version", "app_version", "build", "journey", "step_id", "channel"):
        if not es_str_no_vacio(payload.get(campo)):
            return _fallo("INVALIDO", f"payload.{campo}", f"{campo} ausente o vacío", detalle)
    if payload.get("actor") not in ACTORES:
        return _fallo("INVALIDO", "payload.actor", f"{payload.get('actor')!r}", detalle)
    if payload.get("medio") not in MEDIOS:
        return _fallo("INVALIDO", "payload.medio", f"{payload.get('medio')!r}", detalle)
    if payload.get("gesto") not in GESTOS:
        return _fallo("INVALIDO", "payload.gesto", f"{payload.get('gesto')!r}", detalle)
    if not isinstance(payload.get("reproduccion"), list) or not payload["reproduccion"]:
        return _fallo("INVALIDO", "payload.reproduccion", "sin pasos de reproducción", detalle)
    hechos = payload.get("hechos")
    if not isinstance(hechos, dict) or not es_str_no_vacio(hechos.get("outcome")):
        return _fallo("INVALIDO", "payload.hechos.outcome", "sin outcome registrado", detalle)
    return _ok("VALIDO", detalle)


def reproducir_escenario(payload, contexto):
    detalle = {"vinculo": payload.get("vinculo")}
    if payload.get("schema") != "begira.escenario-regresion/1":
        return _fallo("INVALIDO", "payload.schema", f"{payload.get('schema')!r}", detalle)
    vinculo = payload.get("vinculo")
    if not isinstance(vinculo, dict):
        return _fallo("INVALIDO", "payload.vinculo", "sin vínculo", detalle)
    for campo in ("hallazgo_id", "actor", "medio", "gesto", "step_id"):
        if not es_str_no_vacio(vinculo.get(campo)):
            return _fallo("INVALIDO", f"payload.vinculo.{campo}", f"{campo} ausente", detalle)
    if vinculo["actor"] not in ACTORES:
        return _fallo("INVALIDO", "payload.vinculo.actor", f"{vinculo['actor']!r}", detalle)
    if vinculo["medio"] not in MEDIOS:
        return _fallo("INVALIDO", "payload.vinculo.medio", f"{vinculo['medio']!r}", detalle)
    if vinculo["gesto"] not in GESTOS:
        return _fallo("INVALIDO", "payload.vinculo.gesto", f"{vinculo['gesto']!r}", detalle)
    for campo in ("pagina_defectuosa", "pagina_corregida", "control", "campo_inicial", "max_tab"):
        if campo not in payload:
            return _fallo("INVALIDO", f"payload.{campo}", f"{campo} ausente", detalle)
    hallazgo = contexto.get("hallazgo-exportado")
    if isinstance(hallazgo, dict):
        if vinculo["hallazgo_id"] != hallazgo.get("id"):
            return _fallo("INVALIDO", "payload.vinculo.hallazgo_id",
                          f"escenario={vinculo['hallazgo_id']!r} hallazgo={hallazgo.get('id')!r}", detalle)
        if vinculo["step_id"] != hallazgo.get("step_id"):
            return _fallo("INVALIDO", "payload.vinculo.step_id",
                          f"escenario={vinculo['step_id']!r} hallazgo={hallazgo.get('step_id')!r}", detalle)
        for eje in ("actor", "medio", "gesto"):
            if vinculo[eje] != hallazgo.get(eje):
                return _fallo("INVALIDO", f"payload.vinculo.{eje}",
                              f"escenario={vinculo[eje]!r} hallazgo={hallazgo.get(eje)!r}", detalle)
    return _ok("VALIDO", detalle)


def reproducir_regresion(payload, contexto):
    detalle = {
        "veredicto_fuente": payload.get("veredicto"),
        "checks": len(payload.get("checks") or []),
        "checks_ok": sum(1 for c in (payload.get("checks") or []) if c.get("ok") is True),
    }
    if payload.get("schema_resultado") != "begira.regresion/1":
        return _fallo("FAIL", "payload.schema_resultado", f"{payload.get('schema_resultado')!r}", detalle)
    checks = payload.get("checks")
    if not isinstance(checks, list) or not checks:
        return _fallo("FAIL", "payload.checks", "sin checks registrados", detalle)
    for i, chk in enumerate(checks):
        if chk.get("ok") is not True:
            return _fallo("FAIL", f"payload.checks[{i}].ok ({chk.get('check')!r})",
                          "check no superado en la reproducción", detalle)
    hallazgo_res = payload.get("hallazgo") or {}
    if hallazgo_res.get("sin_cambios") is not True:
        return _fallo("FAIL", "payload.hallazgo.sin_cambios",
                      f"{hallazgo_res.get('sin_cambios')!r}", detalle)
    if payload.get("veredicto") != "PASS":
        return _fallo("FAIL", "payload.veredicto", f"{payload.get('veredicto')!r} != 'PASS'", detalle)
    hallazgo = contexto.get("hallazgo-exportado")
    vinculo = payload.get("vinculo_validado") or {}
    if isinstance(hallazgo, dict):
        if vinculo.get("identidad") != hallazgo.get("id"):
            return _fallo("FAIL", "payload.vinculo_validado.identidad",
                          f"regresión={vinculo.get('identidad')!r} hallazgo={hallazgo.get('id')!r}", detalle)
        if vinculo.get("paso") != hallazgo.get("step_id"):
            return _fallo("FAIL", "payload.vinculo_validado.paso",
                          f"regresión={vinculo.get('paso')!r} hallazgo={hallazgo.get('step_id')!r}", detalle)
        for eje in ("actor", "medio", "gesto"):
            if vinculo.get(eje) != hallazgo.get(eje):
                return _fallo("FAIL", f"payload.vinculo_validado.{eje}",
                              f"regresión={vinculo.get(eje)!r} hallazgo={hallazgo.get(eje)!r}", detalle)
    return _ok("PASS", detalle)


def reproducir_evento(ev, contexto):
    categoria = ev["categoria"]
    payload = ev["payload"]
    if categoria == "puerta-corrida":
        return reproducir_puerta(payload)
    if categoria == "hallazgo-exportado":
        return reproducir_hallazgo(payload)
    if categoria == "escenario-regresion":
        return reproducir_escenario(payload, contexto)
    if categoria == "regresion-resultado":
        return reproducir_regresion(payload, contexto)
    raise AssertionError(f"categoría no validada: {categoria}")


def ruta_visible(ruta: Path) -> str:
    """Ruta legible y reproducible: relativa al repo si está bajo él."""
    try:
        return str(ruta.resolve().relative_to(HERE.parents[1]))
    except ValueError:
        return str(ruta)


def escribir_resultado(ruta, resultado):
    ruta.parent.mkdir(parents=True, exist_ok=True)
    ruta.write_text(
        json.dumps(resultado, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )


def main():
    parser = argparse.ArgumentParser(description="Reproductor puro de sesión BEG-105")
    parser.add_argument("--fixture", type=Path, default=FIXTURE_DEFECTO)
    parser.add_argument(
        "--resultado", type=Path, default=HERE / "resultado-reproduccion.json"
    )
    args = parser.parse_args()

    bytes_antes = args.fixture.read_bytes() if args.fixture.is_file() else None
    huella_antes = huella_sha256(bytes_antes) if bytes_antes is not None else None

    def sin_cambios():
        if bytes_antes is None:
            return False
        if not args.fixture.is_file():
            return False
        return huella_sha256(args.fixture.read_bytes()) == huella_antes

    base = {
        "schema_resultado": SCHEMA_RESULTADO,
        "modo": "puro-sin-navegador",
        "navegador_lanzado": False,
        "declaracion": (
            "reproducción pura desde el fixture versionado: sin navegador, "
            "sin red y sin subprocesos; se recomputa el veredicto de cada "
            "evento desde su payload y se contrasta con el registrado"
        ),
        "fixture": {
            "fichero": args.fixture.name,
            "ruta": ruta_visible(args.fixture),
            "sha256_fichero_antes": huella_antes,
        },
    }

    doc, motivo_carga = None, None
    if bytes_antes is None:
        motivo_carga = "fixture_ausente"
    else:
        try:
            doc = json.loads(bytes_antes.decode("utf-8"))
        except Exception as e:
            motivo_carga = f"fixture_json_ilegible ({e})"

    motivos = [motivo_carga] if motivo_carga else validar_fixture(doc)
    if motivos:
        resultado = {
            **base,
            "veredicto": "RECHAZADO_INCOMPLETO",
            "motivo": "fixture_incompleto_antes_de_ejecutar",
            "motivos": motivos,
            "validacion_previa": {"ok": False, "motivos": motivos},
            "eventos_ejecutados": 0,
            "eventos": [],
            "primer_evento_divergente": None,
            "fixture": {
                **base["fixture"],
                "sha256_fichero_despues": (
                    huella_sha256(args.fixture.read_bytes())
                    if args.fixture.is_file() else None
                ),
                "sin_cambios": sin_cambios(),
            },
        }
        escribir_resultado(args.resultado, resultado)
        print(f"veredicto=RECHAZADO_INCOMPLETO motivos={'; '.join(motivos)} "
              f"eventos_ejecutados=0 navegador_lanzado=false resultado={args.resultado}",
              flush=True)
        return 2

    contexto = {}
    for ev in doc["eventos"]:
        contexto.setdefault(ev["categoria"], ev["payload"])

    eventos = []
    primer_divergente = None
    for ev in doc["eventos"]:
        repro = reproducir_evento(ev, contexto)
        registrado = ev["veredicto_registrado"]["veredicto"]
        obtenido = repro["veredicto"]
        coincide = obtenido == registrado
        fila = {
            "seq": ev["seq"],
            "id": ev["id"],
            "categoria": ev["categoria"],
            "canal": ev["canal"],
            "veredicto_registrado": registrado,
            "veredicto_reproducido": obtenido,
            "coincide": coincide,
            "campo": repro["campo"],
            "detalle": repro["detalle"],
        }
        eventos.append(fila)
        if not coincide and primer_divergente is None:
            primer_divergente = {
                "seq": ev["seq"],
                "id": ev["id"],
                "categoria": ev["categoria"],
                "campo": repro["campo"],
                "esperado": registrado,
                "obtenido": obtenido,
                "detalle": repro["detalle"],
            }

    global_reproducido = (
        "PASS" if all(f["veredicto_reproducido"] in VEREDICTOS_OK for f in eventos) else "FAIL"
    )
    global_registrado = doc["veredicto_registrado_global"]
    if primer_divergente is None and global_reproducido != global_registrado:
        primer_divergente = {
            "seq": None,
            "id": None,
            "categoria": None,
            "campo": "veredicto_registrado_global",
            "esperado": global_registrado,
            "obtenido": global_reproducido,
            "detalle": "el veredicto global registrado no se sigue de los eventos",
        }
    divergencia = primer_divergente is not None
    resultado = {
        **base,
        "fixture": {
            **base["fixture"],
            "fixture_id": doc.get("fixture_id"),
            "sha256_fichero_despues": huella_sha256(args.fixture.read_bytes()),
            "sin_cambios": sin_cambios(),
        },
        "veredicto": "DIVERGENCIA" if divergencia else "PASS",
        "validacion_previa": {"ok": True, "motivos": []},
        "eventos_ejecutados": len(eventos),
        "eventos": eventos,
        "primer_evento_divergente": primer_divergente,
        "veredicto_registrado_global": global_registrado,
        "veredicto_reproducido_global": global_reproducido,
        "checks": [
            {
                "check": f"evento {f['seq']} ({f['id']}): veredicto reproducido == registrado",
                "ok": f["coincide"],
                "detalle": f"registrado={f['veredicto_registrado']} reproducido={f['veredicto_reproducido']}",
            }
            for f in eventos
        ],
    }
    escribir_resultado(args.resultado, resultado)
    pd = primer_divergente
    print(
        f"veredicto={resultado['veredicto']} eventos={len(eventos)} "
        f"primer_divergente={None if pd is None else (pd['seq'], pd['id'], pd['campo'])} "
        f"navegador_lanzado=false fixture_sin_cambios={resultado['fixture']['sin_cambios']} "
        f"resultado={args.resultado}",
        flush=True,
    )
    return 1 if divergencia else 0


if __name__ == "__main__":
    sys.exit(main())
