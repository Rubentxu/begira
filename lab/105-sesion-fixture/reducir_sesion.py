#!/usr/bin/env python3
"""BEG-136 — Convierte una sesión fixture en una regresión mínima.

Reduce la secuencia de eventos de un fixture BEG-105 conservando
el veredicto reproducido, con minimización voraz y determinista:
elimina eventos de uno en uno en el orden original, repite pasadas
hasta que una pasada completa no acepta ninguna eliminación
(mínimo-1 alcanzado) o se agota el presupuesto de intentos. Coste
acotado y contado en el informe: `intentos` (toda evaluación del
predicado, incluida la verificación inicial), eliminaciones
aceptadas y descartes del predicado (candidatos rechazados, con la
relación `intentos == 1 + aceptadas + descartes`).

Verificación de cada candidato — sin copias de reglas de
producción: importa en proceso `reproducir_sesion.py` (BEG-105/
BEG-114) y usa sus mismas funciones: `validar_fixture` antes de
reducir, `reproducir_evento` (validación de artefacto) y
`semantico_evento` (replay semántico que importa
`lab/026-regresion/run_regression.py`: `gesto_observado()` y
`validar_vinculo()`, sin lanzar su `main` ni Playwright). Un nivel
de artefacto jamás se presenta como reproducción (BEG-114 AC1):
el evento objetivo debe alcanzar `replay_semantico` con veredicto
== el registrado; si solo alcanza artefacto (p. ej. una puerta),
la reducción se rechaza declarada en vez de minimizar por
coherencia de datos.

Predicado de conservación: el candidato contiene el objetivo,
supera la validación previa del fixture, cada evento conservado
reproduce su veredicto registrado en artefacto y —donde el
semántico se alcanza— en semántico, y el veredicto global
recomputado iguala al registrado del fixture original. Objetivo
por defecto: el primer `regresion-resultado` (la regresión misma)
o, si no hay, el primer `hallazgo-exportado`; `--objetivo ID`
lo fija.

Exclusión de datos no aprobados — sin canal nuevo: reutiliza el
catálogo cerrado de fragmentos de hallazgos (BEG-119) y el
conjunto ya autorizado en la propia exportación del hallazgo
(`authorized_fragments`, BEG-108, espejo de
`findings::fragmentos_no_aprobados` en Rust). Un evento
`hallazgo-exportado` con contenido presente en un fragmento no
autorizado (p. ej. `pantalla` no nula fuera de
`authorized_fragments`) se descarta **antes** de la primera
evaluación —comprobado antes que la reproducción, como el
recorder de BEG-123 exige `Fragment::Marcas` antes que la
existencia—: jamás entra en candidato alguno ni en el fixture
reducido, y su identidad y fragmentos van al informe. Si el
objetivo es ese evento, la reducción se rechaza: no se construye
regresión desde datos no aprobados. Los demás eventos no llevan
fragmento de hallazgo (la puerta y la regresión ya registrada son
artefactos exportados) y no necesitan autorización de fragmentos.

El fixture resultante es formato BEG-105 (`begira.sesion-fixture/1`):
mismos `origen`/`version`/`canal`/`payload`/`huella_payload` por
evento conservado (el payload no se toca: la huella sigue
válida), `seq` renumeradas 1..n en el orden original y
`fixture_id` sufijado `-reducida-beg136`. Se reproduce con el
propio `reproducir_sesion.py` (salida 0 si conserva el resultado).

Salidas: 0 reducido (aunque el presupuesto se agote: queda
declarado y `minimo_1_alcanzado=false`), 2 RECHAZADO (fixture
incompleto según BEG-105, presupuesto fuera de rango, objetivo no
aprobado o sin replay semántico alcanzable), 3
OBJETIVO_NO_REPRODUCE (la verificación inicial del original ya
falla —p. ej. una regla de producción mutada—: no se miniza un
fallo que el original no tiene). En 2/3 el informe se escribe,
pero la salida de fixture jamás.
"""
import argparse
import copy
import hashlib
import json
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import reproducir_sesion as rep  # noqa: E402  (mismo dir; reutiliza, no copia)

SCHEMA_INFORME = "begira.sesion-reduccion/1"
TAREA = "BEG-136"
PRESUPUESTO_DEFECTO = 512
PRESUPUESTO_MAXIMO = 10_000

# Catálogo cerrado de fragmentos de hallazgo (BEG-119): nombre en
# `authorized_fragments` == campo del payload exportado. Espejo de
# `Fragment`/`ALL_FRAGMENTS` en src/findings.rs y de
# `fragmentos_con_contenido` allí: mismo orden del catálogo.
CAMPOS_FRAGMENTO = [
    ("criterio", "criterio"),
    ("hechos", "hechos"),
    ("hipotesis", "hipotesis"),
    ("reproduccion", "reproduccion"),
    ("marcas", "marcas"),
    ("pantalla", "pantalla"),
]


def fragmentos_con_contenido(ev):
    """Fragmentos con contenido presente en un hallazgo exportado."""
    if ev.get("categoria") != "hallazgo-exportado":
        return []
    payload = ev.get("payload") or {}
    return [frag for campo, frag in CAMPOS_FRAGMENTO if payload.get(campo) is not None]


def fragmentos_no_aprobados(ev):
    """Contenido presente fuera de `authorized_fragments` (fail-closed:
    sin lista declarada, nada está autorizado)."""
    if ev.get("categoria") != "hallazgo-exportado":
        return []
    payload = ev.get("payload") or {}
    autorizados = payload.get("authorized_fragments")
    conjunto = set(autorizados) if isinstance(autorizados, list) else set()
    return [f for f in fragmentos_con_contenido(ev) if f not in conjunto]


def elegir_objetivo(doc, explicito):
    if explicito:
        for ev in doc.get("eventos") or []:
            if ev.get("id") == explicito:
                return ev
        return None
    for categoria in ("regresion-resultado", "hallazgo-exportado"):
        for ev in doc.get("eventos") or []:
            if ev.get("categoria") == categoria:
                return ev
    eventos = doc.get("eventos") or []
    return eventos[-1] if eventos else None


def construir_doc(original, seleccionados, objetivo_id):
    """Fixture BEG-105 candidato: payloads intactos, seq renumeradas."""
    eventos = []
    for i, ev in enumerate(seleccionados, start=1):
        copia = copy.deepcopy(ev)
        copia["seq"] = i
        eventos.append(copia)
    fuentes = []
    for ev in eventos:
        ruta = (ev.get("origen") or {}).get("ruta")
        if ruta and ruta not in fuentes:
            fuentes.append(ruta)
    origen_previo = original.get("origen_sesion") or {}
    doc = {
        "schema": original.get("schema"),
        "fixture_id": f"{original.get('fixture_id')}-reducida-beg136",
    }
    if "nota" in original:
        doc["nota"] = original["nota"]
    doc["origen_sesion"] = {
        "descripcion": (
            (origen_previo.get("descripcion") or "")
            + " Reducido a regresión mínima por reducir_sesion.py"
              f" (BEG-136, objetivo {objetivo_id}): se conservan "
              "solo los eventos declarados, con su origen, versión "
              "y canal intactos; las fuentes listan las rutas de "
              "los eventos conservados."
        ).strip(),
        "fuentes": fuentes,
        "limitaciones": list(origen_previo.get("limitaciones") or []),
    }
    doc["veredicto_registrado_global"] = original.get(
        "veredicto_registrado_global"
    )
    doc["reduccion_beg136"] = {
        "tarea": TAREA,
        "fixture_original_id": original.get("fixture_id"),
        "objetivo_id": objetivo_id,
    }
    doc["eventos"] = eventos
    return doc


def evaluar(doc, objetivo_id):
    """Predicado de conservación. Devuelve (conserva, motivo, detalle).

    Reutiliza tal cual `reproducir_evento` y `semantico_evento` de
    `reproducir_sesion.py` (BEG-114): ninguna regla se copia aquí.
    """
    eventos = doc["eventos"]
    objetivo = next((e for e in eventos if e["id"] == objetivo_id), None)
    if objetivo is None:
        return False, "objetivo_ausente", {}
    contexto = {}
    for ev in eventos:
        contexto.setdefault(ev["categoria"], ev["payload"])
    sem_objetivo = None
    for ev in eventos:
        registrado = ev["veredicto_registrado"]["veredicto"]
        art = rep.reproducir_evento(ev, contexto)
        if art["veredicto"] != registrado:
            return False, f"artefacto_diverge:{ev['id']}:{art['campo']}", {}
        sem = rep.semantico_evento(ev, contexto)
        if ev["id"] == objetivo_id:
            sem_objetivo = sem
        if sem["alcanzado"] and sem["veredicto"] != registrado:
            return False, f"semantico_diverge:{ev['id']}:{sem['campo']}", {}
    if sem_objetivo is None or not sem_objetivo["alcanzado"]:
        # AC4: coherencia de artefacto no es reproducción. El
        # objetivo exige replay semántico alcanzado y coincidente.
        return False, "objetivo_solo_validacion_de_artefacto", {
            "semantico_objetivo": sem_objetivo,
        }
    # `coincide` ya vale en todos (recién comprobado); el global
    # recomputado sigue la misma definición que reproducir_sesion.
    global_reproducido = (
        "PASS"
        if all(
            e["veredicto_registrado"]["veredicto"] in rep.VEREDICTOS_OK
            for e in eventos
        )
        else "FAIL"
    )
    if global_reproducido != doc["veredicto_registrado_global"]:
        return False, "veredicto_global_no_conservado", {}
    return True, "", {"semantico_objetivo": sem_objetivo}


def escribir_json(ruta, datos):
    ruta.parent.mkdir(parents=True, exist_ok=True)
    ruta.write_text(
        json.dumps(datos, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )


def main():
    parser = argparse.ArgumentParser(
        description="Reductor a regresión mínima BEG-136 (fixture BEG-105)"
    )
    parser.add_argument("--fixture", type=Path, default=rep.FIXTURE_DEFECTO)
    parser.add_argument(
        "--salida", type=Path, default=HERE / "sesion-fixture-reducida.json"
    )
    parser.add_argument(
        "--informe", type=Path, default=HERE / "resultado-reduccion.json"
    )
    parser.add_argument("--objetivo", default=None,
                        help="id del evento cuyo veredicto se conserva "
                             "(defecto: primera regresion-resultado)")
    parser.add_argument("--presupuesto-intentos", type=int,
                        default=PRESUPUESTO_DEFECTO)
    args = parser.parse_args()
    inicio = time.perf_counter()

    informe = {
        "schema_resultado": SCHEMA_INFORME,
        "tarea": TAREA,
        "modo": "puro-sin-navegador",
        "navegador_lanzado": False,
        "declaracion": (
            "cada candidato se verificó con el replay semántico "
            "importado de reproducir_sesion.py (BEG-114), sin copiar "
            "reglas de producción; la validación de artefacto por "
            "sí sola nunca basta: el objetivo exige replay_semantico "
            "alcanzado coincidente con su veredicto registrado"
        ),
        "presupuesto_intentos": args.presupuesto_intentos,
        "intentos": 0,
        "eliminaciones_aceptadas": 0,
        "descartes_del_predicado": 0,
        "presupuesto_agotado": False,
        "minimo_1_alcanzado": False,
        "descartados_no_aprobados": [],
        "eventos_eliminados": [],
        "resultado": None,
        "salida_escrita": False,
        "motivos": [],
    }

    def cerrar(codigo, veredicto):
        informe["veredicto"] = veredicto
        informe["duracion_ms"] = round((time.perf_counter() - inicio) * 1000, 3)
        escribir_json(args.informe, informe)
        r = informe["resultado"]
        print(
            f"veredicto={veredicto} eventos_antes={informe['fixture_original']['eventos']} "
            f"eventos_despues={None if r is None else r['eventos']} "
            f"objetivo={(informe.get('objetivo') or {}).get('id')} "
            f"intentos={informe['intentos']} descartes={informe['descartes_del_predicado']} "
            f"minimo_1={informe['minimo_1_alcanzado']} "
            f"presupuesto_agotado={informe['presupuesto_agotado']} "
            f"motivos={'; '.join(informe['motivos'])} "
            f"navegador_lanzado=false informe={args.informe}",
            flush=True,
        )
        return codigo

    bytes_antes = args.fixture.read_bytes() if args.fixture.is_file() else None
    informe["fixture_original"] = {
        "fichero": args.fixture.name,
        "ruta": rep.ruta_visible(args.fixture),
        "fixture_id": None,
        "eventos": 0,
        "bytes": len(bytes_antes) if bytes_antes is not None else None,
        "sha256": hashlib.sha256(bytes_antes).hexdigest()
        if bytes_antes is not None else None,
    }
    if args.presupuesto_intentos < 1 or args.presupuesto_intentos > PRESUPUESTO_MAXIMO:
        informe["motivos"] = [
            f"presupuesto_fuera_de_rango: {args.presupuesto_intentos} "
            f"fuera de [1, {PRESUPUESTO_MAXIMO}]"
        ]
        return cerrar(2, "RECHAZADO")
    if bytes_antes is None:
        informe["motivos"] = ["fixture_ausente"]
        return cerrar(2, "RECHAZADO")
    try:
        doc = json.loads(bytes_antes.decode("utf-8"))
    except Exception as e:
        informe["motivos"] = [f"fixture_json_ilegible ({e})"]
        return cerrar(2, "RECHAZADO")
    informe["fixture_original"]["fixture_id"] = (
        doc.get("fixture_id") if isinstance(doc, dict) else None
    )
    informe["fixture_original"]["eventos"] = (
        len(doc.get("eventos") or []) if isinstance(doc, dict) else 0
    )
    motivos_previos = rep.validar_fixture(doc)
    if motivos_previos:
        informe["motivos"] = ["fixture_incompleto_antes_de_reducir"] + motivos_previos
        return cerrar(2, "RECHAZADO")

    objetivo_ev = elegir_objetivo(doc, args.objetivo)
    if objetivo_ev is None:
        informe["motivos"] = [
            f"objetivo_no_encontrado: {args.objetivo!r} no es un evento"
        ]
        return cerrar(2, "RECHAZADO")
    objetivo_id = objetivo_ev["id"]
    informe["objetivo"] = {
        "id": objetivo_id,
        "categoria": objetivo_ev["categoria"],
        "explicito": args.objetivo is not None,
    }

    # Exclusión de no aprobados: antes que cualquier evaluación.
    elegibles = []
    for ev in doc["eventos"]:
        no_aprobados = fragmentos_no_aprobados(ev)
        if no_aprobados:
            informe["descartados_no_aprobados"].append({
                "id": ev["id"],
                "categoria": ev["categoria"],
                "fragmentos_no_aprobados": no_aprobados,
            })
        else:
            elegibles.append(ev)
    informe["eventos_elegibles"] = len(elegibles)
    if any(d["id"] == objetivo_id for d in informe["descartados_no_aprobados"]):
        informe["motivos"] = [
            "objetivo_no_aprobado: el evento objetivo lleva contenido "
            "en fragmentos no autorizados y jamás entra en la regresión"
        ]
        return cerrar(2, "RECHAZADO")

    # Verificación inicial: la secuencia elegible debe reproducir.
    doc_inicial = construir_doc(doc, elegibles, objetivo_id)
    conserva, motivo, detalle = evaluar(doc_inicial, objetivo_id)
    informe["intentos"] = 1
    if not conserva:
        informe["motivos"] = [f"verificacion_inicial: {motivo}"]
        if motivo == "objetivo_solo_validacion_de_artefacto":
            informe["semantico_objetivo"] = detalle.get("semantico_objetivo")
            return cerrar(2, "RECHAZADO")
        return cerrar(3, "OBJETIVO_NO_REPRODUCE")
    sem_obj = detalle["semantico_objetivo"]
    informe["objetivo"]["nivel_objetivo"] = "replay_semantico"
    informe["objetivo"]["regla_produccion"] = sem_obj.get("regla_produccion")

    # Minimización voraz determinista, pasadas hasta mínimo-1.
    kept = list(elegibles)
    presupuesto_agotado = False
    minimo_1 = False
    while True:
        aceptadas_en_pasada = 0
        i = 0
        while i < len(kept):
            if informe["intentos"] >= args.presupuesto_intentos:
                presupuesto_agotado = True
                break
            trial = kept[:i] + kept[i + 1:]
            candidato = construir_doc(doc, trial, objetivo_id)
            conserva, _motivo, _detalle = evaluar(candidato, objetivo_id)
            informe["intentos"] += 1
            if conserva:
                kept = trial
                informe["eliminaciones_aceptadas"] += 1
                aceptadas_en_pasada += 1
            else:
                informe["descartes_del_predicado"] += 1
                i += 1
        if presupuesto_agotado:
            break
        if aceptadas_en_pasada == 0:
            minimo_1 = True
            break
    informe["presupuesto_agotado"] = presupuesto_agotado
    informe["minimo_1_alcanzado"] = minimo_1

    ids_elegibles = [e["id"] for e in elegibles]
    ids_finales = [e["id"] for e in kept]
    informe["eventos_eliminados"] = [x for x in ids_elegibles if x not in ids_finales]
    doc_final = construir_doc(doc, kept, objetivo_id)
    texto = json.dumps(doc_final, ensure_ascii=False, indent=2) + "\n"
    args.salida.parent.mkdir(parents=True, exist_ok=True)
    args.salida.write_text(texto, encoding="utf-8")
    informe["salida_escrita"] = True
    informe["resultado"] = {
        "eventos": len(kept),
        "ids": ids_finales,
        "bytes": len(texto.encode("utf-8")),
        "sha256": hashlib.sha256(texto.encode("utf-8")).hexdigest(),
        "salida": str(args.salida),
        "veredicto_registrado_global": doc_final["veredicto_registrado_global"],
    }
    if presupuesto_agotado:
        informe["motivos"] = [
            "presupuesto_agotado: se devuelve lo reducido hasta el "
            "límite, sin declarar mínimo-1"
        ]
    return cerrar(0, "PRESUPUESTO_AGOTADO" if presupuesto_agotado else "REDUCIDO")


if __name__ == "__main__":
    sys.exit(main())
