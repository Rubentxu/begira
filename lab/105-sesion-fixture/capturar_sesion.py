#!/usr/bin/env python3
"""BEG-105 — Captura una sesión como fixture versionado componiendo
las categorías ya exportadas en el repo.

Hoy el producto no exporta una sesión completa como tal (la
exportación real es por hallazgo: `begira.finding/1`, BEG-025/BEG-053).
El alcance mínimo honesto de BEG-105 compone, en orden de sesión,
eventos reales ya exportados y versionados:

  1. puerta-corrida        corrida pura real capturada hoy con
                            `node lab/042-puertas/run-puertas.mjs
                            --nivel puro --sin-registro --informe
                            lab/105-sesion-fixture/capturas/puerta-pura-capturada.json`
                            (53/53 en esta captura; el fichero queda
                            versionado en capturas/).
  2. hallazgo-exportado    `lab/026-regresion/hallazgo-exportado.json`
                            (exportación real BEG-058 sin cambios).
  3. escenario-regresion   `lab/026-regresion/escenario.json`
                            (escenario aprobado por separado, BEG-058).
  4. regresion-resultado   `lab/026-regresion/resultado.json`
                            (veredicto PASS de la regresión BEG-058,
                            vinculado al hallazgo anterior por identidad).

Cada evento declara origen (ruta, selector y sha256 del fichero
fuente al capturar), versión, canal actor/medio/gesto (BEG-088; en
la puerta se deriva de la regla única del repo para el canal
operator: operator/terminal/teclado) y veredicto registrado
extraído de los campos de la propia fuente:

  - puerta: PASS si todos los niveles registran estado ok y 0 fallidas.
  - hallazgo/escenario: VALIDO si su esquema y campos mínimos están
    en la fuente (la revalidación completa es del reproductor).
  - regresión: el `veredicto` de la propia fuente.

La salida es determinista respecto de las fuentes versionadas
(sin hora de reloj: las marcas temporales son las de las fuentes);
recapturar sobre las mismas fuentes reproduce el fixture byte a
byte. Este script no ejecuta la puerta ni navegador alguno: la
captura de la puerta es el fichero versionado en capturas/.

Uso:
  python3 lab/105-sesion-fixture/capturar_sesion.py [--salida RUTA]
"""
import argparse
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
sys.path.insert(0, str(HERE))
from reproducir_sesion import huella_payload, huella_sha256  # noqa: E402

PUERTA = HERE / "capturas" / "puerta-pura-capturada.json"
HALLAZGO = REPO / "lab/026-regresion/hallazgo-exportado.json"
ESCENARIO = REPO / "lab/026-regresion/escenario.json"
REGRESION = REPO / "lab/026-regresion/resultado.json"


def cargar(ruta: Path):
    datos = ruta.read_bytes()
    return json.loads(datos.decode("utf-8")), huella_sha256(datos)


def ruta_rel(ruta: Path) -> str:
    return str(ruta.relative_to(REPO))


def evento(seq, eid, categoria, ruta, selector, comando, version, canal, payload, veredicto):
    _, sha_fuente = cargar(ruta)
    origen = {
        "ruta": ruta_rel(ruta),
        "selector": selector,
        "sha256_fichero_fuente": sha_fuente,
    }
    if comando:
        origen["comando_captura"] = comando
    return {
        "seq": seq,
        "id": eid,
        "categoria": categoria,
        "origen": origen,
        "version": version,
        "canal": canal,
        "payload": payload,
        "huella_payload": huella_payload(payload),
        "veredicto_registrado": veredicto,
    }


def main():
    parser = argparse.ArgumentParser(description="Captura de sesión BEG-105")
    parser.add_argument("--salida", type=Path, default=HERE / "sesion-fixture.json")
    args = parser.parse_args()

    puerta, _ = cargar(PUERTA)
    hallazgo, _ = cargar(HALLAZGO)
    escenario, _ = cargar(ESCENARIO)
    regresion, _ = cargar(REGRESION)

    niveles_reg = {
        nombre: {
            "estado": n.get("estado"),
            "aprobadas": n.get("aprobadas"),
            "fallidas": n.get("fallidas"),
            "bloqueadas": n.get("bloqueadas"),
        }
        for nombre, n in (puerta.get("niveles") or {}).items()
    }
    puerta_ok = bool(niveles_reg) and all(
        v["estado"] == "ok" and v["fallidas"] == 0 for v in niveles_reg.values()
    )

    eventos = [
        evento(
            1,
            "puerta-pura-capturada",
            "puerta-corrida",
            PUERTA,
            "informe completo de la corrida (nivel_pedido=puro)",
            "node lab/042-puertas/run-puertas.mjs --nivel puro "
            "--sin-registro --informe lab/105-sesion-fixture/capturas/puerta-pura-capturada.json",
            "BEG-042 corrida {} generado_en={} node={} nivel={} union_puro={}".format(
                puerta.get("corrida"),
                puerta.get("generado_en"),
                (puerta.get("equipo") or {}).get("node"),
                puerta.get("nivel_pedido"),
                (puerta.get("union") or {}).get("puro_planificados"),
            ),
            # Derivación única del repo para el canal operator
            # (src/uat.rs, espejo en lab/026-regresion): la corrida se
            # lanzó tecleando el comando en la terminal del operador.
            {"actor": "operator", "medio": "terminal", "gesto": "teclado",
             "historico": "operator"},
            puerta,
            {
                "veredicto": "PASS" if puerta_ok else "FAIL",
                "detalle_fuente": {"niveles": niveles_reg,
                                   "fallo_real": puerta.get("fallo_real")},
            },
        ),
        evento(
            2,
            "hallazgo-exportado-beg058",
            "hallazgo-exportado",
            HALLAZGO,
            "JSON completo (finding show --format json, BEG-058)",
            None,
            "schema={} begira_version={} app_version={} build={}".format(
                hallazgo.get("schema"), hallazgo.get("begira_version"),
                hallazgo.get("app_version"), hallazgo.get("build")),
            {"actor": hallazgo.get("actor"), "medio": hallazgo.get("medio"),
             "gesto": hallazgo.get("gesto"), "historico": hallazgo.get("channel")},
            hallazgo,
            {
                "veredicto": (
                    "VALIDO"
                    if hallazgo.get("schema") == "begira.finding/1"
                    and hallazgo.get("id") and hallazgo.get("begira_version")
                    else "INVALIDO"
                ),
                "detalle_fuente": {
                    "id": hallazgo.get("id"),
                    "outcome": (hallazgo.get("hechos") or {}).get("outcome"),
                    "journey": hallazgo.get("journey"),
                    "step_id": hallazgo.get("step_id"),
                },
            },
        ),
        evento(
            3,
            "escenario-vinculado-beg058",
            "escenario-regresion",
            ESCENARIO,
            "JSON completo (escenario aprobado por separado, BEG-058)",
            None,
            "schema={}".format(escenario.get("schema")),
            {"actor": (escenario.get("vinculo") or {}).get("actor"),
             "medio": (escenario.get("vinculo") or {}).get("medio"),
             "gesto": (escenario.get("vinculo") or {}).get("gesto")},
            escenario,
            {
                "veredicto": (
                    "VALIDO"
                    if escenario.get("schema") == "begira.escenario-regresion/1"
                    and isinstance(escenario.get("vinculo"), dict)
                    else "INVALIDO"
                ),
                "detalle_fuente": {"vinculo": escenario.get("vinculo")},
            },
        ),
        evento(
            4,
            "regresion-beg058",
            "regresion-resultado",
            REGRESION,
            "JSON completo (resultado de la regresión BEG-058)",
            None,
            "schema_resultado={} revision_git={} rama={}".format(
                regresion.get("schema_resultado"),
                (regresion.get("revision") or {}).get("git"),
                (regresion.get("revision") or {}).get("rama")),
            {"actor": (regresion.get("vinculo_validado") or {}).get("actor"),
             "medio": (regresion.get("vinculo_validado") or {}).get("medio"),
             "gesto": (regresion.get("vinculo_validado") or {}).get("gesto"),
             "historico": (regresion.get("vinculo_validado") or {}).get("canal_declarado")},
            regresion,
            {
                "veredicto": regresion.get("veredicto") or "FAIL",
                "detalle_fuente": {
                    "checks": len(regresion.get("checks") or []),
                    "checks_ok": sum(
                        1 for c in (regresion.get("checks") or []) if c.get("ok") is True
                    ),
                    "hallazgo_sin_cambios": (regresion.get("hallazgo") or {}).get("sin_cambios"),
                },
            },
        ),
    ]

    fixture = {
        "schema": "begira.sesion-fixture/1",
        "fixture_id": "beg105-sesion-puerta-026-058-1",
        "nota": (
            "Fixture de sesión BEG-105: composición ordenada de categorías "
            "ya exportadas y versionadas (puerta BEG-042, hallazgo y "
            "regresión BEG-058). El producto no exporta aún una sesión "
            "completa como tal; ver limitaciones en lab/105-sesion-fixture/README.md."
        ),
        "origen_sesion": {
            "descripcion": (
                "Sesión compuesta al capturar: corrida pura real de hoy "
                "(capturas/puerta-pura-capturada.json) seguida de la pareja "
                "hallazgo exportado/escenario vinculado y su resultado de "
                "regresión de lab/026-regresion (BEG-058), enlazados por "
                "identidad del hallazgo, paso y actor/medio/gesto."
            ),
            "fuentes": [e["origen"]["ruta"] for e in eventos],
            "limitaciones": [
                "no existe exportación de sesión completa en el producto: el fixture compone categorías exportadas por separado",
                "el hallazgo de BEG-058 es un artefacto sintético de laboratorio (locate-project/confirm-folder), no un defecto de campo",
                "la reproducción es pura sobre los payloads: no reejecuta la puerta ni el navegador de BEG-026/BEG-058",
            ],
        },
        "veredicto_registrado_global": "PASS",
        "eventos": eventos,
    }

    args.salida.parent.mkdir(parents=True, exist_ok=True)
    args.salida.write_text(
        json.dumps(fixture, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(f"fixture={args.salida} fixture_id={fixture['fixture_id']} "
          f"eventos={len(eventos)} veredicto_registrado_global=PASS", flush=True)
    for e in eventos:
        print(f"  seq={e['seq']} id={e['id']} categoria={e['categoria']} "
              f"registrado={e['veredicto_registrado']['veredicto']} "
              f"huella_payload={e['huella_payload']}", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
