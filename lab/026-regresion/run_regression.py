#!/usr/bin/env python3
"""BEG-026/BEG-058 — Ejecutor de regresión aislado (Playwright real).

Convierte un hallazgo guardado (forma begira.finding/1, BEG-025) en
una regresión comprobable: el mismo escenario aprobado se ejecuta
en un contexto Playwright NUEVO y limpio (sin cookies ni storage de
la sesión humana) sobre dos variantes versionadas de la misma
página —la defectuosa (ROJO esperado) y la corregida (VERDE)— por
el MISMO canal: teclado real (Tab hasta el control + Enter, con
page.keyboard). La evidencia es observable en la propia página
(contador de teclado y estado), no la palabra del ejecutor.

BEG-058: el ejecutor consume SIN cambios la exportación real de un
hallazgo aprobado (la de `begira finding show --format json` tras
BEG-053, con begira_version/app_version distinguidas; la revisión
efímera de la preview no persiste en la exportación, por diseño
BEG-053) junto con un escenario de prueba aprobado POR SEPARADO
(escenario.json, begira.escenario-regresion/1). Ambos quedan
vinculados por identidad (vinculo.hallazgo_id, si el escenario lo
fija) y canal (vinculo.canal fino —teclado/raton/agente— coherente
con el canal declarado del hallazgo según la regla de
src/channel_compare.rs: operator → ratón/teclado, agent → agente;
la igualdad directa también vale). La validación del vínculo se
hace ANTES de abrir ningún navegador: escenario ausente o
incompatible → veredicto PENDIENTE con navegador_lanzado=false y
salida 2, sin lanzamiento demostrable. Compatible → se ejecuta; la
huella sha256 del documento inicial se captura en cada perfil
limpio al cargar la página (antes de toda acción) y la del fichero
del hallazgo antes/después: el ejecutor jamás reescribe el JSON
del hallazgo ni reutiliza sesiones humanas (un contexto nuevo por
corrida).

Adversos obligatorios: variante defectuosa ROJO por teclado;
corregida VERDE por el mismo teclado; un atajo por DOM
(el.click() sin teclado) se declara INVÁLIDO como sustituto;
cookie y localStorage centinela del perfil humano ausentes en el
aislado; la pestaña humana de referencia queda intacta tras ambas
corridas (el ejecutor jamás actúa sobre ella: contextos distintos).

Uso:
  PLAYWRIGHT_BROWSERS_PATH=/tmp/beg026-pw-browsers \
    python3 lab/026-regresion/run_regression.py \
      [--hallazgo RUTA] [--escenario RUTA] \
      [--resultado RUTA] [--informe RUTA]
Por defecto consume hallazgo-exportado.json + escenario.json de
este directorio (la pareja aprobada BEG-058) y escribe
resultado.json e informe.md junto a este script. Salidas: 0 si
rojos/verdes/adversos cumplen lo esperado (PASS), 1 si ejecutó y
algo falló (FAIL/BLOQUEADO), 2 si quedó PENDIENTE en la validación
previa, sin abrir navegador.
"""
import argparse
import difflib
import hashlib
import json
import os
import subprocess
import sys
import threading
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from importlib import metadata
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
EXT = REPO / "extension"
HALLAZGO_DEFECTO = HERE / "hallazgo-exportado.json"
ESCENARIO_DEFECTO = HERE / "escenario.json"
CENTINELA_COOKIE = "centinela_humana_beg026"
CENTINELA_LS = "centinela_ls_beg026"

# Canal fino de la regresión coherente con el canal declarado del
# hallazgo (src/channel_compare.rs, ChannelAttempt::from_uat_record):
# operator → ratón/teclado, agent → agente, uncertain → ninguno.
CANALES_FINOS_POR_CANAL = {
    "operator": {"teclado", "raton"},
    "agent": {"agente"},
    "uncertain": set(),
}


def huella_sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()

checks = []


def check(nombre, ok, detalle=""):
    checks.append({"check": nombre, "ok": bool(ok), "detalle": detalle})
    print(f"{'PASS' if ok else 'FAIL'} {nombre} — {detalle}", flush=True)
    return ok


def git(*args):
    try:
        return subprocess.run(["git", "-C", str(REPO), *args],
                              capture_output=True, text=True, timeout=10).stdout.strip()
    except Exception as e:  # sin repo: declarado, no fingido
        return f"no_disponible ({e})"


def active_id(page):
    return page.evaluate(
        "() => { const a = document.activeElement; return a ? (a.id || a.tagName) : ''; }")


def snapshot_humano(page):
    return {
        "url": page.url,
        "nombre": page.locator("#nombre").input_value(),
        "contador_teclado": page.locator("#contador-teclado").inner_text(),
        "estado": page.locator("#estado").inner_text(),
    }


def corrida_teclado(browser, base, pagina_rel, escenario, perfil="limpio-1"):
    """Una corrida aislada por teclado real en contexto limpio nuevo."""
    ctx = browser.new_context()
    cookies_ini = [c["name"] for c in ctx.cookies(base)]
    page = ctx.new_page()
    page.goto(f"{base}/{pagina_rel}")
    # Huella del documento inicial: tras cargar y ANTES de toda
    # acción (click/teclado), en este perfil limpio recién creado.
    huella_inicial = huella_sha256(page.content().encode("utf-8"))
    version = page.locator("#version-pagina").inner_text()
    ls_ini = page.evaluate("() => window.localStorage.length")
    doc_cookie_ini = page.evaluate("() => document.cookie")
    # Foco inicial en el campo (paso humano de localización, no la
    # acción bajo regresión) y texto sintético por teclado.
    page.locator(f"#{escenario['campo_inicial']}").click()
    page.keyboard.type("sintetico-beg026")
    seq, alcanzado = [], False
    for _ in range(int(escenario["max_tab"])):
        page.keyboard.press("Tab")
        page.wait_for_timeout(60)
        aid = active_id(page)
        seq.append(aid)
        if aid == escenario["control"]:
            alcanzado = True
            break
    # Etiqueta de canal de la propia página de ensayo (mismo criterio
    # que el arnés BEG-011): solo se fija tras alcanzar el foco por
    # Tab real, justo antes de Enter real.
    if alcanzado:
        page.evaluate(
            "() => { window.__begiraChannelEnsayo.canalActivo = 'teclado'; }")
        page.keyboard.press("Enter")
        page.wait_for_timeout(150)
    counts = page.evaluate("() => window.__begiraChannelEnsayo.counts")
    resultado_carrera = {
        "perfil": perfil,
        "huella_documento_inicial_sha256": huella_inicial,
        "version_pagina": version,
        "cookies_al_inicio": cookies_ini,
        "centinela_cookie_ausente": CENTINELA_COOKIE not in cookies_ini
            and CENTINELA_COOKIE not in doc_cookie_ini,
        "localstorage_al_inicio": ls_ini,
        "centinela_ls_ausente": page.evaluate(
            f"() => window.localStorage.getItem('{CENTINELA_LS}') === null"),
        "secuencia_tab": seq,
        "control_alcanzado_por_tab": alcanzado,
        "contador_teclado_dom": page.locator("#contador-teclado").inner_text().strip(),
        "estado_dom": page.locator("#estado").inner_text().strip(),
        "counts_pagina": counts,
    }
    ctx.close()
    verde = (alcanzado and resultado_carrera["contador_teclado_dom"] == "1"
             and "vía teclado" in resultado_carrera["estado_dom"])
    resultado_carrera["veredicto"] = "VERDE" if verde else "ROJO"
    resultado_carrera["aserto_fallido"] = None if verde else (
        "exportar-png inalcanzable por tabulación: la secuencia de Tab "
        f"({','.join(seq)}) jamás enfocó el control; contador_teclado="
        f"{resultado_carrera['contador_teclado_dom']}")
    return resultado_carrera


def corrida_atajo(browser, base, pagina_rel, escenario):
    """Adverso: activar el botón por DOM (click programático)."""
    ctx = browser.new_context()
    page = ctx.new_page()
    page.goto(f"{base}/{pagina_rel}")
    page.evaluate(
        f"() => document.getElementById('{escenario['control']}').click()")
    page.wait_for_timeout(120)
    counts = page.evaluate("() => window.__begiraChannelEnsayo.counts")
    contador_teclado = page.locator("#contador-teclado").inner_text().strip()
    ctx.close()
    # El validador de la regresión exige canal teclado: un atajo que
    # exporta sin pasar por Tab/Enter no prueba el canal y se declara
    # inválido aunque la página haya exportado.
    valido = contador_teclado == "1"
    return {
        "counts_pagina": counts,
        "contador_teclado_dom": contador_teclado,
        "valido_como_regresion": valido,
        "declaracion": ("válido" if valido else
                        "INVÁLIDO como sustituto del teclado: exportó por "
                        "atajo DOM sin Tab/Enter (contador_teclado==0)"),
    }


def cargar_json(ruta):
    """JSON de un fichero, o (None, motivo) sin lanzar nada más."""
    if not Path(ruta).is_file():
        return None, "fichero_ausente"
    try:
        return json.loads(Path(ruta).read_text(encoding="utf-8")), None
    except Exception as e:
        return None, f"json_ilegible ({e})"


def validar_vinculo(hallazgo, escenario):
    """Vínculo hallazgo↔escenario por identidad y canal (BEG-058).

    Devuelve (compatible, motivos). Se ejecuta antes de importar
    Playwright, de levantar el servidor local y de lanzar navegador
    alguno: lo incompatible se declara pendiente sin ejecución.
    """
    motivos = []
    if not isinstance(hallazgo, dict):
        return False, ["hallazgo_ausente_o_ilegible"]
    if hallazgo.get("schema") != "begira.finding/1":
        motivos.append(
            f"esquema_del_hallazgo_no_reconocido: {hallazgo.get('schema')!r} "
            "!= 'begira.finding/1'")
    if not isinstance(hallazgo.get("id"), str) or not hallazgo.get("id"):
        motivos.append("hallazgo_sin_identidad")
    if not isinstance(escenario, dict):
        return False, motivos + ["escenario_ausente"]
    vinculo = escenario.get("vinculo") or {}
    # Identidad: si el escenario fija el hallazgo, debe coincidir.
    fijado = vinculo.get("hallazgo_id")
    if fijado is not None and fijado != hallazgo.get("id"):
        motivos.append(
            f"identidad_no_coincidente: el escenario fija '{fijado}' y el "
            f"hallazgo exportado es '{hallazgo.get('id')}'")
    # Canal: fino del escenario coherente con el declarado.
    canal_fino = vinculo.get("canal")
    canal_hallazgo = hallazgo.get("channel")
    coherente = canal_fino == canal_hallazgo or canal_fino in \
        CANALES_FINOS_POR_CANAL.get(canal_hallazgo, set())
    if not coherente:
        motivos.append(
            f"canal_incompatible: escenario '{canal_fino}' frente a canal "
            f"declarado del hallazgo '{canal_hallazgo}'")
    for campo in ("pagina_defectuosa", "pagina_corregida",
                  "control", "campo_inicial", "max_tab"):
        if campo not in escenario:
            motivos.append(f"escenario_sin_campo_{campo}")
    for campo in ("pagina_defectuosa", "pagina_corregida"):
        if campo in escenario and not (EXT / escenario[campo]).is_file():
            motivos.append(f"pagina_de_ensayo_ausente:{escenario[campo]}")
    return not motivos, motivos


def resultado_pendiente(ruta_hallazgo, ruta_escenario, hallazgo, escenario, motivos):
    return {
        "schema_resultado": "begira.regresion/1",
        "veredicto": "PENDIENTE",
        "motivo": "vinculo_no_valido_antes_de_ejecutar",
        "motivos": motivos,
        "navegador_lanzado": False,
        "declaracion": ("pendiente declarado en la validación previa: "
                        "no se importó Playwright ni se abrió navegador "
                        "alguno en este camino"),
        "hallazgo": {
            "id": hallazgo.get("id") if isinstance(hallazgo, dict) else None,
            "schema": hallazgo.get("schema") if isinstance(hallazgo, dict) else None,
            "begira_version": hallazgo.get("begira_version") if isinstance(hallazgo, dict) else None,
            "app_version": hallazgo.get("app_version") if isinstance(hallazgo, dict) else None,
            "channel": hallazgo.get("channel") if isinstance(hallazgo, dict) else None,
            "fichero": Path(ruta_hallazgo).name,
        },
        "escenario": {
            "fichero": Path(ruta_escenario).name,
            "presente": isinstance(escenario, dict),
            "vinculo": (escenario.get("vinculo") if isinstance(escenario, dict) else None),
        },
        "revision": {"git": git("rev-parse", "HEAD"),
                     "rama": git("rev-parse", "--abbrev-ref", "HEAD")},
        "checks": [{"check": "validación previa sin navegador",
                    "ok": True,
                    "detalle": "; ".join(motivos)}],
    }


def main():
    parser = argparse.ArgumentParser(description="Ejecutor de regresión BEG-058")
    parser.add_argument("--hallazgo", type=Path, default=HALLAZGO_DEFECTO)
    parser.add_argument("--escenario", type=Path, default=ESCENARIO_DEFECTO)
    parser.add_argument("--resultado", type=Path, default=HERE / "resultado.json")
    parser.add_argument("--informe", type=Path, default=HERE / "informe.md")
    args = parser.parse_args()

    # BEG-058 AC#2: el vínculo se valida ANTES de abrir un navegador.
    # Ni servidor local ni Playwright se tocan en el camino
    # pendiente; la huella del fichero no se escribe jamás.
    hallazgo_bytes = args.hallazgo.read_bytes() if args.hallazgo.is_file() else None
    huella_hallazgo_antes = huella_sha256(hallazgo_bytes) if hallazgo_bytes is not None else None
    fixture, err_h = cargar_json(args.hallazgo)
    escenario, err_e = cargar_json(args.escenario)
    motivos_previos = ([f"hallazgo: {err_h}"] if err_h else []) + \
                      ([f"escenario: {err_e}"] if err_e else [])
    compatible, motivos_vinculo = (False, motivos_previos) if motivos_previos else \
        validar_vinculo(fixture, escenario)
    if not compatible:
        motivos = motivos_previos or motivos_vinculo
        pend = resultado_pendiente(args.hallazgo, args.escenario,
                                     fixture, escenario, motivos)
        args.resultado.write_text(
            json.dumps(pend, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        print(f"verdict=PENDIENTE motivos={'; '.join(motivos)} "
              f"navegador_lanzado=false resultado={args.resultado}", flush=True)
        return 2

    # Servidor local efímero solo para las páginas de ensayo (origen
    # http real: las cookies centinela existen; nada sale a la red).
    class Silencioso(SimpleHTTPRequestHandler):
        def log_message(self, *a):
            pass

    server = ThreadingHTTPServer(
        ("127.0.0.1", 0), partial(Silencioso, directory=str(EXT)))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_address[1]}"

    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        env = {
            "hallazgo": {"id": fixture.get("id"), "schema": fixture.get("schema")},
            "entorno": {"via": "NO-Playwright: playwright no importable"},
            "veredicto": "BLOQUEADO",
        }
        args.resultado.write_text(
            json.dumps(env, ensure_ascii=False, indent=2), encoding="utf-8")
        print("BLOQUEADO: playwright no importable en este entorno")
        return 1

    with sync_playwright() as pw:
        browser = pw.chromium.launch()
        version_navegador = browser.version
        ctx_humano = browser.new_context()
        pag_humana = ctx_humano.new_page()
        pag_humana.goto(f"{base}/{escenario['pagina_corregida']}")
        pag_humana.locator("#nombre").fill("persona-sintetica")
        ctx_humano.add_cookies([{
            "name": CENTINELA_COOKIE, "value": "valor-centinela-sintetico",
            "url": base}])
        pag_humana.evaluate(
            f"() => window.localStorage.setItem('{CENTINELA_LS}', 'sintetico')")
        snap_antes = snapshot_humano(pag_humana)
        check("centinela presente en el perfil humano (control positivo)",
              any(c["name"] == CENTINELA_COOKIE for c in ctx_humano.cookies(base)),
              ", ".join(c["name"] for c in ctx_humano.cookies(base)))

        defectuosa = corrida_teclado(browser, base, escenario["pagina_defectuosa"], escenario, "limpio-1")
        check("defectuosa ROJO por teclado (Tab jamás enfoca el control)",
              defectuosa["veredicto"] == "ROJO"
              and defectuosa["contador_teclado_dom"] == "0",
              f"secuencia={','.join(defectuosa['secuencia_tab'])} "
              f"aserto={defectuosa['aserto_fallido']}")
        # DoD BEG-058: la misma exportación, sin cambios, en un
        # SEGUNDO perfil limpio; la huella del documento inicial
        # debe coincidir entre ambos perfiles.
        defectuosa2 = corrida_teclado(browser, base, escenario["pagina_defectuosa"], escenario, "limpio-2")
        check("defectuosa ROJO también en el segundo perfil limpio",
              defectuosa2["veredicto"] == "ROJO"
              and defectuosa2["contador_teclado_dom"] == "0",
              f"huella2={defectuosa2['huella_documento_inicial_sha256']}")
        check("huella del documento inicial idéntica en dos perfiles limpios",
              defectuosa["huella_documento_inicial_sha256"]
              == defectuosa2["huella_documento_inicial_sha256"],
              f"limpio-1={defectuosa['huella_documento_inicial_sha256']} "
              f"limpio-2={defectuosa2['huella_documento_inicial_sha256']}")
        corregida = corrida_teclado(browser, base, escenario["pagina_corregida"], escenario)
        check("corregida VERDE por el mismo teclado (Tab+Enter real)",
              corregida["veredicto"] == "VERDE",
              f"secuencia={','.join(corregida['secuencia_tab'])} "
              f"contador_teclado={corregida['contador_teclado_dom']} "
              f"estado={corregida['estado_dom']}")
        for nombre, carrera in (("defectuosa", defectuosa), ("defectuosa2", defectuosa2), ("corregida", corregida)):
            check(f"{nombre}: contexto limpio (sin centinelas heredadas)",
                  carrera["centinela_cookie_ausente"]
                  and carrera["centinela_ls_ausente"]
                  and carrera["localstorage_al_inicio"] == 0
                  and carrera["cookies_al_inicio"] == [],
                  f"cookies={carrera['cookies_al_inicio']} "
                  f"localStorage={carrera['localstorage_al_inicio']}")

        atajo = corrida_atajo(browser, base, escenario["pagina_corregida"], escenario)
        check("atajo DOM declarado inválido como sustituto del teclado",
              atajo["valido_como_regresion"] is False
              and atajo["counts_pagina"].get("teclado", 0) == 0,
              atajo["declaracion"] + f" counts={atajo['counts_pagina']}")

        snap_despues = snapshot_humano(pag_humana)
        check("pestaña humana intacta tras ambas corridas",
              snap_antes == snap_despues,
              f"antes={snap_antes} despues={snap_despues}")
        ctx_humano.close()
        browser.close()

    servidor_cierra = server.server_address[1]
    server.shutdown()

    huella_hallazgo_despues = huella_sha256(args.hallazgo.read_bytes())
    check("fichero del hallazgo sin cambios tras las corridas (huella sha256)",
          huella_hallazgo_antes == huella_hallazgo_despues,
          f"antes={huella_hallazgo_antes} despues={huella_hallazgo_despues}")

    html_def = (EXT / escenario["pagina_defectuosa"]).read_text(encoding="utf-8").splitlines()
    html_cor = (EXT / escenario["pagina_corregida"]).read_text(encoding="utf-8").splitlines()
    diff = [l for l in difflib.unified_diff(html_def, html_cor, lineterm="")
            if l[:1] in "+-" and not l.startswith(("+++", "---"))]
    revision = git("rev-parse", "HEAD")
    rama = git("rev-parse", "--abbrev-ref", "HEAD")
    veredicto_ok = all(c["ok"] for c in checks)
    resultado = {
        "schema_resultado": "begira.regresion/1",
        "veredicto": "PASS" if veredicto_ok else "FAIL",
        "via": "Playwright real (Python, sync API)",
        "navegador_lanzado": True,
        "vinculo_validado": {"identidad": (escenario.get("vinculo") or {}).get("hallazgo_id"),
                             "canal_fino": (escenario.get("vinculo") or {}).get("canal"),
                             "canal_declarado": fixture.get("channel")},
        "hallazgo": {
            "id": fixture.get("id"), "schema": fixture.get("schema"),
            "build": fixture.get("build"),
            "begira_version": fixture.get("begira_version"),
            "app_version": fixture.get("app_version"),
            "journey": fixture.get("journey"),
            "step_id": fixture.get("step_id"), "channel": fixture.get("channel"),
            "fichero": args.hallazgo.name,
            "huella_sha256_antes": huella_hallazgo_antes,
            "huella_sha256_despues": huella_hallazgo_despues,
            "sin_cambios": huella_hallazgo_antes == huella_hallazgo_despues,
            "atribucion_humana": (fixture.get("hechos") or {}).get("attribution"),
            "atribucion_humana_reescrita": False,
        },
        "revision": {"git": revision, "rama": rama},
        "entorno": {
            "playwright_python": metadata.version("playwright"),
            "navegador": f"Chromium {version_navegador} (headless shell de Playwright)",
            "playwright_browsers_path": os.environ.get(
                "PLAYWRIGHT_BROWSERS_PATH", "(caché por defecto)"),
            "canal": "teclado real page.keyboard (Tab/Enter); click solo para el foco inicial en el campo y en el adverso de atajo, nunca sobre el control bajo regresión",
            "perfil": "un browser.new_context() nuevo por corrida (vacío: sin cookies ni storage heredados)",
            "origen": f"http://127.0.0.1:{servidor_cierra} (servidor local efímero del arnés)",
            "datos": "100 % sintéticos de ensayo; sin credenciales ni producción",
        },
        "escenario": escenario,
        "diferencias_variantes": {
            "lineas_diferentes": len(diff),
            "clave": "defectuosa: <button id=\"exportar-png\" tabindex=\"-1\"> (fuera de la tabulación); corregida: sin tabindex (en el orden natural tras Nombre)",
            "diff_resumen": diff[:12],
        },
        "intento_humano": {
            "atribucion": (fixture.get("hechos") or {}).get("attribution"),
            "hechos_del_hallazgo": fixture.get("hechos"),
            "nota": "Intento original de la persona, conservado tal cual; la corrida automática no lo reescribe ni lo reatribuye.",
        },
        "intento_automatico": {
            "defectuosa": defectuosa, "defectuosa_perfil2": defectuosa2,
            "corregida": corregida, "atajo_dom": atajo,
        },
        "aislamiento": {
            "cookie_centinela": CENTINELA_COOKIE,
            "localstorage_centinela": CENTINELA_LS,
            "snapshot_humano_antes": snap_antes,
            "snapshot_humano_despues": snap_despues,
            "pestana_humana_intacta": snap_antes == snap_despues,
        },
        "checks": checks,
    }
    args.resultado.write_text(
        json.dumps(resultado, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    args.informe.write_text(informe(resultado), encoding="utf-8")
    print(f"verdict={'PASS' if veredicto_ok else 'FAIL'} "
          f"checks={sum(c['ok'] for c in checks)}/{len(checks)} "
          f"resultado={args.resultado}")
    return 0 if veredicto_ok else 1


def informe(r):
    ia = r["intento_automatico"]
    d, c = ia["defectuosa"], ia["corregida"]
    d2 = ia.get("defectuosa_perfil2") or d
    h = r["hallazgo"]
    hechos_h = r["intento_humano"].get("hechos_del_hallazgo") or {}
    lineas = [
        "# BEG-058 — Regresión desde la exportación real del hallazgo (mecanismo BEG-026): informe de la corrida",
        "",
        f"Veredicto: **{r['veredicto']}**. Vía real: {r['via']}.",
        "",
        "## Vínculo hallazgo↔escenario (validado antes de abrir el navegador)",
        "",
        f"- El ejecutor consumió sin cambios la exportación real `{h['fichero']}` (identidad `{h['id']}`) junto al escenario aprobado por separado `escenario.json`.",
        f"- Identidad fijada por el escenario: `{r['vinculo_validado']['identidad']}`; canal fino del escenario: `{r['vinculo_validado']['canal_fino']}`, coherente con el canal declarado del hallazgo `{r['vinculo_validado']['canal_declarado']}` (regla operator→ratón/teclado, agent→agente).",
        f"- Huella sha256 del fichero del hallazgo antes/después de las corridas: `{h['huella_sha256_antes']}` → `{h['huella_sha256_despues']}` (sin cambios: {h['sin_cambios']}). El ejecutor nunca reescribe el JSON del hallazgo.",
        f"- Huella sha256 del documento inicial (al cargar, antes de toda acción): perfil limpio 1 `{d['huella_documento_inicial_sha256']}`, perfil limpio 2 `{d2['huella_documento_inicial_sha256']}` (idénticas: {d['huella_documento_inicial_sha256'] == d2['huella_documento_inicial_sha256']}); corregida `{c['huella_documento_inicial_sha256']}`.",
        "- Escenario ausente o incompatible → PENDIENTE declarado en la validación previa, con navegador_lanzado=false (salida 2; ver verificacion-beg058.md).",
        "",
        "## Revisión y entorno",
        "",
        f"- Hallazgo: `{h['id']}` (esquema `{h['schema']}`, begira_version `{h['begira_version']}`, app_version `{h['app_version']}`, canal `{h['channel']}`, caso `{h['journey']}`, paso `{h['step_id']}`, fichero `{h['fichero']}`). La revisión efímera de la preview (BEG-053) no persiste en la exportación, por diseño.",
        f"- Revisión git: `{r['revision']['git']}` (rama `{r['revision']['rama']}`).",
        f"- Navegador: {r['entorno']['navegador']}; Playwright Python {r['entorno']['playwright_python']}.",
        f"- PLAYWRIGHT_BROWSERS_PATH: `{r['entorno']['playwright_browsers_path']}` (descarga contenida fuera del perfil del usuario).",
        f"- Perfil: {r['entorno']['perfil']}.",
        f"- Canal: {r['entorno']['canal']}.",
        "",
        "## El hallazgo se reproduce en contexto limpio",
        "",
        f"- Variante defectuosa (`{d['version_pagina']}`): **{d['veredicto']}** en dos perfiles limpios — secuencia de Tab `{','.join(d['secuencia_tab'])}`, contador de teclado en el DOM `{d['contador_teclado_dom']}` (perfil 2: **{d2['veredicto']}**). Aserto fallido: {d['aserto_fallido']}.",
        f"- Variante corregida (`{c['version_pagina']}`): **{c['veredicto']}** — secuencia `{','.join(c['secuencia_tab'])}`, contador de teclado `{c['contador_teclado_dom']}`, estado «{c['estado_dom']}».",
        f"- Diferencia entre variantes: {r['diferencias_variantes']['clave']} ({r['diferencias_variantes']['lineas_diferentes']} líneas difieren).",
        "",
        "## Adversos",
        "",
        f"- Atajo DOM (click programático sin teclado): {ia['atajo_dom']['declaracion']}. No cuenta como regresión.",
        f"- Cookie centinela `{r['aislamiento']['cookie_centinela']}` y `localStorage` `{r['aislamiento']['localstorage_centinela']}`: presentes en el perfil humano de referencia, ausentes en ambos contextos aislados (cookies al inicio: `[]`).",
        f"- Pestaña humana intacta: {r['aislamiento']['pestana_humana_intacta']} (instantánea antes/después idéntica: `{r['aislamiento']['snapshot_humano_antes']}`).",
        "",
        "## Atribución conservada",
        "",
        f"El intento humano original (atribución `{r['intento_humano']['atribucion']}`, resultado `{hechos_h.get('outcome')}`) se conserva separado del intento automático; la atribución humana no se reescribe (`atribucion_humana_reescrita: false`). Este informe enlaza al hallazgo sin modificarlo.",
        "",
        "## Límites",
        "",
        "- Datos 100 % sintéticos de ensayo; sin credenciales, sin producción, sin gesto de barra (BEG-007).",
        "- El click inicial sobre el campo Nombre es solo el paso de localización del foco; la acción bajo regresión (alcanzar y activar el control) es teclado real de principio a fin.",
        "- La etiqueta de canal `teclado` se fija en la propia página de ensayo tras alcanzar el foco por Tab (mismo criterio que el arnés BEG-011); el contador lo pinta la página y se lee del DOM.",
        "",
        "Resultado máquina en `resultado.json` (mismo directorio).",
        "",
    ]
    return "\n".join(lineas)


if __name__ == "__main__":
    sys.exit(main())
