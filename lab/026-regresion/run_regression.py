#!/usr/bin/env python3
"""BEG-026 — Ejecutor de regresión aislado (Playwright real).

Convierte un hallazgo guardado (forma begira.finding/1, BEG-025) en
una regresión comprobable: el mismo escenario aprobado se ejecuta
en un contexto Playwright NUEVO y limpio (sin cookies ni storage de
la sesión humana) sobre dos variantes versionadas de la misma
página —la defectuosa (ROJO esperado) y la corregida (VERDE)— por
el MISMO canal: teclado real (Tab hasta el control + Enter, con
page.keyboard). La evidencia es observable en la propia página
(contador de teclado y estado), no la palabra del ejecutor.

Adversos obligatorios: variante defectuosa ROJO por teclado;
corregida VERDE por el mismo teclado; un atajo por DOM
(el.click() sin teclado) se declara INVÁLIDO como sustituto;
cookie y localStorage centinela del perfil humano ausentes en el
aislado; la pestaña humana de referencia queda intacta tras ambas
corridas (el ejecutor jamás actúa sobre ella: contextos distintos).

Uso:
  PLAYWRIGHT_BROWSERS_PATH=/tmp/beg026-pw-browsers \
    python3 lab/026-regresion/run_regression.py
Escribe resultado.json e informe.md junto a este script y sale 0
solo si rojos/verdes/adversos cumplen lo esperado.
"""
import difflib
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
FIXTURE = HERE / "hallazgo-ensayo.json"
CENTINELA_COOKIE = "centinela_humana_beg026"
CENTINELA_LS = "centinela_ls_beg026"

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


def corrida_teclado(browser, base, pagina_rel, escenario):
    """Una corrida aislada por teclado real en contexto limpio nuevo."""
    ctx = browser.new_context()
    cookies_ini = [c["name"] for c in ctx.cookies(base)]
    page = ctx.new_page()
    page.goto(f"{base}/{pagina_rel}")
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


def main():
    fixture = json.loads(FIXTURE.read_text(encoding="utf-8"))
    escenario = fixture["escenario_ensayo"]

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
            "hallazgo": {"id": fixture["id"], "schema": fixture["schema"]},
            "entorno": {"via": "NO-Playwright: playwright no importable"},
            "veredicto": "BLOQUEADO",
        }
        (HERE / "resultado.json").write_text(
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

        defectuosa = corrida_teclado(browser, base, escenario["pagina_defectuosa"], escenario)
        check("defectuosa ROJO por teclado (Tab jamás enfoca el control)",
              defectuosa["veredicto"] == "ROJO"
              and defectuosa["contador_teclado_dom"] == "0",
              f"secuencia={','.join(defectuosa['secuencia_tab'])} "
              f"aserto={defectuosa['aserto_fallido']}")
        corregida = corrida_teclado(browser, base, escenario["pagina_corregida"], escenario)
        check("corregida VERDE por el mismo teclado (Tab+Enter real)",
              corregida["veredicto"] == "VERDE",
              f"secuencia={','.join(corregida['secuencia_tab'])} "
              f"contador_teclado={corregida['contador_teclado_dom']} "
              f"estado={corregida['estado_dom']}")
        for nombre, carrera in (("defectuosa", defectuosa), ("corregida", corregida)):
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
        "hallazgo": {
            "id": fixture["id"], "schema": fixture["schema"],
            "build": fixture["build"], "journey": fixture["journey"],
            "step_id": fixture["step_id"], "channel": fixture["channel"],
            "fichero": FIXTURE.name,
            "atribucion_humana": fixture["hechos"]["attribution"],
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
            "atribucion": fixture["hechos"]["attribution"],
            "hechos_del_hallazgo": fixture["hechos"],
            "nota": "Intento original de la persona, conservado tal cual; la corrida automática no lo reescribe ni lo reatribuye.",
        },
        "intento_automatico": {
            "defectuosa": defectuosa, "corregida": corregida, "atajo_dom": atajo,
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
    (HERE / "resultado.json").write_text(
        json.dumps(resultado, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    (HERE / "informe.md").write_text(informe(resultado), encoding="utf-8")
    print(f"verdict={'PASS' if veredicto_ok else 'FAIL'} "
          f"checks={sum(c['ok'] for c in checks)}/{len(checks)} "
          f"resultado=lab/026-regresion/resultado.json")
    return 0 if veredicto_ok else 1


def informe(r):
    ia = r["intento_automatico"]
    d, c = ia["defectuosa"], ia["corregida"]
    lineas = [
        "# BEG-026 — Regresión aislada desde un hallazgo: informe de la corrida",
        "",
        f"Veredicto: **{r['veredicto']}**. Vía real: {r['via']}.",
        "",
        "## Revisión y entorno",
        "",
        f"- Hallazgo: `{r['hallazgo']['id']}` (esquema `{r['hallazgo']['schema']}`, build `{r['hallazgo']['build']}`, canal `{r['hallazgo']['channel']}`, fichero `{r['hallazgo']['fichero']}`).",
        f"- Revisión git: `{r['revision']['git']}` (rama `{r['revision']['rama']}`).",
        f"- Navegador: {r['entorno']['navegador']}; Playwright Python {r['entorno']['playwright_python']}.",
        f"- PLAYWRIGHT_BROWSERS_PATH: `{r['entorno']['playwright_browsers_path']}` (descarga contenida fuera del perfil del usuario).",
        f"- Perfil: {r['entorno']['perfil']}.",
        f"- Canal: {r['entorno']['canal']}.",
        "",
        "## El hallazgo se reproduce en contexto limpio",
        "",
        f"- Variante defectuosa (`{d['version_pagina']}`): **{d['veredicto']}** — secuencia de Tab `{','.join(d['secuencia_tab'])}`, contador de teclado en el DOM `{d['contador_teclado_dom']}`. Aserto fallido: {d['aserto_fallido']}.",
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
        f"El intento humano original (atribución `{r['intento_humano']['atribucion']}`, resultado `{r['intento_humano']['hechos_del_hallazgo']['outcome']}`) se conserva separado del intento automático; la atribución humana no se reescribe (`atribucion_humana_reescrita: false`). Este informe enlaza al hallazgo sin modificarlo.",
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
