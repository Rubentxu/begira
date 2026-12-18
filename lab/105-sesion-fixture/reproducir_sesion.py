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

BEG-114 — Niveles de reproducción (lenguaje ubicuo del repo). Cada
evento declara el nivel realmente alcanzado y un nivel de artefacto
jamás se presenta como reproducción de comportamiento:

- ``validacion_de_artefacto``: los datos registrados son coherentes
  entre sí (sumas por fichero, campos, vocabulario, vínculos
  declarados). No ejecuta regla de producción alguna.
- ``replay_semantico``: las reglas de producción actuales, reutilizadas
  tal cual (importadas, no copiadas en este arnés), producen el
  veredicto esperado ante los eventos originales. Por categoría:
  hallazgo → ``gesto_observado`` y escenario/regresión (vínculo) →
  ``validar_vinculo``, ambas de ``lab/026-regresion/run_regression.py``
  (la misma función que su ``main`` usa antes de lanzar navegador).
  La puerta NO alcanza este nivel: su regla vive inline en
  ``ejecutarNivel()`` de ``lab/042-puertas/run-puertas.mjs`` (sin
  exportación, acoplada a lanzar ``node --test``/cargo); reutilizarla
  exigiría extraerla de producción, así que se declara no alcanzada
  en vez de simularla. La regla Rust ``validate_provenance_json``
  (``src/findings.rs``) tampoco se invoca desde este arnés puro (sin
  binario ni subprocesos); su vía existente es
  ``begira finding draft`` (BEG-108), declarada y no simulada aquí.
- ``replay_funcional``: la aplicación/navegador real (BEG-026/BEG-058).
  Fuera de alcance de este arnés puro; nunca se declara alcanzado.

Este ejecutor sigue sin navegador, sin red y sin subprocesos; el
replay semántico importa en proceso el módulo de regresión sin
lanzar su ``main`` ni Playwright.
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

# BEG-114: niveles de reproducción (lenguaje ubicuo).
NIVEL_ARTEFACTO = "validacion_de_artefacto"
NIVEL_SEMANTICO = "replay_semantico"
NIVEL_FUNCIONAL = "replay_funcional"
DEFINICIONES_NIVELES = {
    NIVEL_ARTEFACTO: (
        "los datos registrados son coherentes entre sí; ninguna regla "
        "de producción se ejecuta y no es reproducción de comportamiento"
    ),
    NIVEL_SEMANTICO: (
        "las reglas de producción actuales, reutilizadas tal cual, "
        "producen el veredicto esperado ante los eventos originales"
    ),
    NIVEL_FUNCIONAL: (
        "la aplicación/navegador real (BEG-026/BEG-058); fuera de "
        "alcance de este arnés puro"
    ),
}
REPO = HERE.parents[1]
RUN_REGRESSION = REPO / "lab/026-regresion" / "run_regression.py"
REGLA_REGRESION = "lab/026-regresion/run_regression.py"
MOTIVO_FUNCIONAL_NO_ALCANZADO = (
    "replay funcional fuera de alcance en este arnés puro: exige la "
    "aplicación/navegador real de BEG-026/BEG-058"
)
_mod_regr_cache = None
_mod_regr_error = None


def modulo_regresion():
    """Importa en proceso run_regression.py (sin lanzar su main).

    Devuelve (módulo, None) o (None, motivo). Es la reutilización del
    replay semántico: mismas funciones de producción, sin copia.
    """
    global _mod_regr_cache, _mod_regr_error
    if _mod_regr_cache is not None or _mod_regr_error is not None:
        return _mod_regr_cache, _mod_regr_error
    try:
        import importlib.util

        spec = importlib.util.spec_from_file_location(
            "begira_lab026_run_regression_beg114", RUN_REGRESSION
        )
        if spec is None or spec.loader is None:
            raise ImportError(f"sin spec para {RUN_REGRESSION}")
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        _mod_regr_cache = mod
    except Exception as e:  # declarado, nunca simulado
        _mod_regr_error = f"no se pudo importar {REGLA_REGRESSION}: {e!r}"
    return _mod_regr_cache, _mod_regr_error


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
            "ejecutadas_declaradas": nivel.get("pruebas_ejecutadas"),
            "suma_ficheros_ejecutadas": suma["ejecutadas"],
            "planificadas_declaradas": nivel.get("pruebas_planificadas"),
            "suma_ficheros_planificadas": suma["planificadas"],
            "fallidas_declaradas": nivel.get("fallidas"),
            "suma_ficheros_fallidas": suma["fallidas"],
            # BEG-114 AC3: cruce explícito, además de las sumas.
            "cruce_aprobadas_ejecutadas_planificadas": (
                nivel.get("aprobadas") == nivel.get("pruebas_ejecutadas")
                == nivel.get("pruebas_planificadas")
            ),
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
        # BEG-114 AC3: con estado ok, aprobadas==ejecutadas==planificadas
        # (Nivel y sumas). Un payload cuyas sumas cuadren pero con
        # pruebas planificadas nunca ejecutadas falla aquí aunque
        # cada suma iguale su declarado.
        if not (nivel.get("aprobadas") == nivel.get("pruebas_ejecutadas")
                == nivel.get("pruebas_planificadas")):
            return _fallo(
                "FAIL", f"{base}.cruce_contadores",
                f"aprobadas={nivel.get('aprobadas')} "
                f"ejecutadas={nivel.get('pruebas_ejecutadas')} "
                f"planificadas={nivel.get('pruebas_planificadas')}: "
                "pruebas no ejecutadas silenciosas (estado ok exige "
                "aprobadas==ejecutadas==planificadas)",
                detalle)
        if not (suma["aprobadas"] == suma["ejecutadas"]
                == suma["planificadas"]):
            return _fallo(
                "FAIL", f"{base}.cruce_contadores",
                f"suma_aprobadas={suma['aprobadas']} "
                f"suma_ejecutadas={suma['ejecutadas']} "
                f"suma_planificadas={suma['planificadas']}",
                detalle)
        for i, f in enumerate(ficheros):
            if not (f.get("aprobadas") == f.get("ejecutadas")
                    == f.get("planificadas")):
                return _fallo(
                    "FAIL", f"{base}.ficheros[{i}].cruce_contadores",
                    f"fichero={f.get('fichero')!r} aprobadas={f.get('aprobadas')} "
                    f"ejecutadas={f.get('ejecutadas')} planificadas={f.get('planificadas')}",
                    detalle)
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
    """Validación de artefacto (nivel artefacto) — compatibilidad."""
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


def _sem_no_alcanzado(motivo, criterio=None, regla=None):
    d = {"alcanzado": False, "nivel": NIVEL_SEMANTICO, "veredicto": None,
         "campo": None, "motivo": motivo}
    if criterio:
        d["criterio"] = criterio
    if regla:
        d["regla_produccion"] = regla
    return d


def _sem_alcanzado(criterio, regla, veredicto, campo, detalle):
    return {"alcanzado": True, "nivel": NIVEL_SEMANTICO, "criterio": criterio,
            "regla_produccion": regla, "veredicto": veredicto, "campo": campo,
            "detalle": detalle}


def semantico_puerta():
    return _sem_no_alcanzado(
        "la regla que emitió estado/veredicto vive inline en "
        "ejecutarNivel() de lab/042-puertas/run-puertas.mjs, sin "
        "exportar (main() se ejecuta al cargar el módulo) y acoplada "
        "a lanzar node --test/cargo: reutilizarla desde este arnés "
        "exigiría extraerla de producción, así que se declara no "
        "alcanzada en vez de simularla en Python. La puerta pura "
        "actual verde (verificar_beg105.sh, referencia) es el estado "
        "presente del repo, no un replay semántico de este fixture",
        criterio="estado ok == ejecutadas==planificadas sin fallo real (ejecutarNivel)",
        regla="lab/042-puertas/run-puertas.mjs: ejecutarNivel()")


def semantico_hallazgo(payload):
    mod, error = modulo_regresion()
    if mod is None:
        return _sem_no_alcanzado(error)
    criterio = ("actor/medio/gesto observados del hallazgo según la "
                "función del ejecutor BEG-058 (espejo de "
                "ObservedGesture::from_channel_str, src/uat.rs)")
    regla = f"{REGLA_REGRESION}: gesto_observado()"
    actor, medio, gesto, motivo = mod.gesto_observado(payload)
    detalle = {"actor_observado": actor, "medio_observado": medio,
               "gesto_observado": gesto, "motivo_modulo": motivo,
               "limitacion_declarada": (
                   "validate_provenance_json (src/findings.rs, Rust) no "
                   "se invoca desde este arnés puro sin binario ni "
                   "subprocesos; su vía existente es `begira finding "
                   "draft` (BEG-108). No simulada aquí")}
    if motivo:
        return _sem_alcanzado(criterio, regla, "INVALIDO",
                              "payload.actor/medio/gesto (gesto_observado)", detalle)
    if gesto is None:
        detalle["motivo_modulo"] = "sin_gesto_observado"
        return _sem_alcanzado(criterio, regla, "INVALIDO",
                              "payload.gesto (gesto_observado)", detalle)
    for eje, observado in (("actor", actor), ("medio", medio), ("gesto", gesto)):
        if payload.get(eje) != observado:
            return _sem_alcanzado(
                criterio, regla, "INVALIDO",
                f"payload.{eje} (gesto_observado)",
                {**detalle, "eje": eje, "declarado": payload.get(eje)})
    return _sem_alcanzado(criterio, regla, "VALIDO", None, detalle)


def _semantico_vinculo(hallazgo, escenario, token_fallo):
    mod, error = modulo_regresion()
    if mod is None:
        return _sem_no_alcanzado(error)
    criterio = ("vínculo hallazgo↔escenario según la función que el "
                "main de run_regression.py ejecuta antes de importar "
                "Playwright o lanzar navegador (decide PENDIENTE vs "
                "ejecutar)")
    regla = f"{REGLA_REGRESION}: validar_vinculo()"
    compatible, motivos = mod.validar_vinculo(hallazgo, escenario)
    detalle = {"compatible": compatible, "motivos": list(motivos)}
    if compatible:
        token_ok = "PASS" if token_fallo == "FAIL" else "VALIDO"
        return _sem_alcanzado(criterio, regla, token_ok, None, detalle)
    return _sem_alcanzado(criterio, regla, token_fallo,
                          "payload.vinculo (validar_vinculo)", detalle)


def semantico_evento(ev, contexto):
    """Replay semántico por categoría. Nunca simula: o reutiliza la
    regla de producción importada o declara no alcanzado."""
    categoria = ev["categoria"]
    payload = ev["payload"]
    try:
        if categoria == "puerta-corrida":
            return semantico_puerta()
        if categoria == "hallazgo-exportado":
            return semantico_hallazgo(payload)
        if categoria == "escenario-regresion":
            hallazgo = contexto.get("hallazgo-exportado")
            return _semantico_vinculo(hallazgo, payload, "INVALIDO")
        if categoria == "regresion-resultado":
            hallazgo = contexto.get("hallazgo-exportado")
            embebido = payload.get("escenario")
            if not isinstance(embebido, dict):
                return _sem_alcanzado(
                    "vínculo hallazgo↔escenario embebido en el resultado",
                    f"{REGLA_REGRESION}: validar_vinculo()", "FAIL",
                    "payload.escenario (validar_vinculo)",
                    {"compatible": False,
                     "motivos": ["escenario_embebido_ausente"]})
            sem = _semantico_vinculo(hallazgo, embebido, "FAIL")
            if sem["alcanzado"]:
                sem["detalle"] = {**sem["detalle"], "alcance": (
                    "solo el vínculo hallazgo↔escenario embebido; el "
                    "veredicto PASS de las corridas con navegador "
                    "(checks) es replay funcional BEG-026/BEG-058 y "
                    "no se alcanza aquí")}
                sem["criterio"] = ("vínculo hallazgo↔escenario embebido "
                                   "en el resultado, según validar_vinculo")
            return sem
    except Exception as e:  # regla de producción ilegible: declarado
        return _sem_no_alcanzado(
            f"error al ejecutar la regla de producción ({e!r}); "
            "declarado no alcanzado, no simulado")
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
            "sin red y sin subprocesos. Por evento se declara el nivel "
            "alcanzado: la validación de artefacto solo comprueba que los "
            "datos registrados son coherentes y nunca se presenta como "
            "reproducción de comportamiento; el replay semántico reutiliza "
            "las reglas de producción importadas (donde no son "
            "reutilizables sin extraerlas se declara no alcanzado); el "
            "replay funcional (BEG-026/BEG-058) queda fuera de alcance"
        ),
        "niveles_definicion": DEFINICIONES_NIVELES,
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
            "resumen_niveles": {NIVEL_ARTEFACTO: 0, NIVEL_SEMANTICO: 0,
                               NIVEL_FUNCIONAL: 0},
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
        repro = reproducir_evento(ev, contexto)  # nivel artefacto
        sem = semantico_evento(ev, contexto)     # nivel semántico (o declarado)
        registrado = ev["veredicto_registrado"]["veredicto"]
        obtenido = repro["veredicto"]
        coincide_artefacto = obtenido == registrado
        coincide_semantico = (not sem["alcanzado"]
                              or sem["veredicto"] == registrado)
        coincide = coincide_artefacto and coincide_semantico
        nivel_alcanzado = (NIVEL_SEMANTICO if sem["alcanzado"]
                           else NIVEL_ARTEFACTO)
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
            "nivel_alcanzado": nivel_alcanzado,
            "validacion_de_artefacto": {
                "nivel": NIVEL_ARTEFACTO,
                "veredicto": obtenido,
                "coincide": coincide_artefacto,
                "campo": repro["campo"],
            },
            "replay_semantico": sem,
            "replay_funcional": {
                "alcanzado": False,
                "nivel": NIVEL_FUNCIONAL,
                "motivo": MOTIVO_FUNCIONAL_NO_ALCANZADO,
            },
        }
        eventos.append(fila)
        if primer_divergente is None and not coincide_artefacto:
            primer_divergente = {
                "seq": ev["seq"],
                "id": ev["id"],
                "categoria": ev["categoria"],
                "nivel": NIVEL_ARTEFACTO,
                "campo": repro["campo"],
                "esperado": registrado,
                "obtenido": obtenido,
                "detalle": repro["detalle"],
            }
        elif primer_divergente is None and not coincide_semantico:
            primer_divergente = {
                "seq": ev["seq"],
                "id": ev["id"],
                "categoria": ev["categoria"],
                "nivel": NIVEL_SEMANTICO,
                "campo": sem["campo"],
                "esperado": registrado,
                "obtenido": sem["veredicto"],
                "detalle": sem["detalle"],
            }

    resumen_niveles = {
        NIVEL_ARTEFACTO: sum(1 for f in eventos
                             if f["nivel_alcanzado"] == NIVEL_ARTEFACTO),
        NIVEL_SEMANTICO: sum(1 for f in eventos
                             if f["nivel_alcanzado"] == NIVEL_SEMANTICO),
        NIVEL_FUNCIONAL: sum(1 for f in eventos
                             if f["replay_funcional"]["alcanzado"]),
    }
    global_reproducido = (
        "PASS" if all(f["coincide"] and f["veredicto_reproducido"] in VEREDICTOS_OK
                      for f in eventos) else "FAIL"
    )
    global_registrado = doc["veredicto_registrado_global"]
    if primer_divergente is None and global_reproducido != global_registrado:
        primer_divergente = {
            "seq": None,
            "id": None,
            "categoria": None,
            "nivel": NIVEL_ARTEFACTO,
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
        "resumen_niveles": resumen_niveles,
        "eventos": eventos,
        "primer_evento_divergente": primer_divergente,
        "veredicto_registrado_global": global_registrado,
        "veredicto_reproducido_global": global_reproducido,
        "checks": [
            {
                "check": f"evento {f['seq']} ({f['id']}): veredicto reproducido == registrado",
                "ok": f["coincide"],
                "detalle": f"registrado={f['veredicto_registrado']} reproducido={f['veredicto_reproducido']} nivel={f['nivel_alcanzado']}",
            }
            for f in eventos
        ] + [
            {
                "check": f"evento {f['seq']} ({f['id']}): nivel etiquetado honestamente (funcional nunca alcanzado aquí)",
                "ok": (f["nivel_alcanzado"] in (NIVEL_ARTEFACTO, NIVEL_SEMANTICO)
                       and f["replay_funcional"]["alcanzado"] is False
                       and (f["nivel_alcanzado"] != NIVEL_SEMANTICO
                            or f["replay_semantico"]["alcanzado"] is True)),
                "detalle": f"nivel_alcanzado={f['nivel_alcanzado']} semantico_alcanzado={f['replay_semantico']['alcanzado']}",
            }
            for f in eventos
        ],
    }
    escribir_resultado(args.resultado, resultado)
    pd = primer_divergente
    print(
        f"veredicto={resultado['veredicto']} eventos={len(eventos)} "
        f"resumen_niveles={resumen_niveles} "
        f"primer_divergente={None if pd is None else (pd['seq'], pd['id'], pd.get('nivel'), pd['campo'])} "
        f"navegador_lanzado=false fixture_sin_cambios={resultado['fixture']['sin_cambios']} "
        f"resultado={args.resultado}",
        flush=True,
    )
    return 1 if divergencia else 0


if __name__ == "__main__":
    sys.exit(main())
