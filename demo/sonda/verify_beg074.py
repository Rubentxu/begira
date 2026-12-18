#!/usr/bin/env python3
"""BEG-074: verificación en navegador real (Chromium por Playwright).

Sirve demo/sonda por HTTP localhost (fetch de .wasm), abre la instancia
UNA sola vez y, sin recargarla, ejecuta por objeto (app-obj-A, app-obj-B):
activación 10 s -> pausa real (sin entregas, app sigue, pérdida contada)
-> reanudar -> vencimiento real a los 10 s (corta la entrega).
Distingue CALENTAMIENTO (declarado y descartado: pasadas de la página y
una activación recortada) de MEDICIÓN. Escribe mediciones-beg074.json.
"""
import hashlib
import json
import os
import statistics
import sys
import threading
import time
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
os.environ.setdefault("PLAYWRIGHT_BROWSERS_PATH", "/tmp/beg026-pw-browsers")

from playwright.sync_api import sync_playwright  # noqa: E402

RESULTS = []
MEAS = {"task": "BEG-074", "warmup": {}, "windows": {}, "cost": {}, "beg101": {}, "assertions": {}}


def check(name: str, ok: bool, detail: str = "") -> bool:
    RESULTS.append(ok)
    MEAS["assertions"][name] = {"pass": bool(ok), "detail": detail}
    print(("PASS " if ok else "FAIL ") + name + (f" :: {detail}" if detail else ""))
    return ok


def counters(page):
    return page.evaluate("() => window.__beg074.counters()")


def wait_until(page, pred_js, timeout_s=15.0, step=0.1):
    t0 = time.time()
    while time.time() - t0 < timeout_s:
        if page.evaluate(pred_js):
            return True
        time.sleep(step)
    return False


def run_window(page, idx: int, obj_id: str) -> dict:
    btn = "#obj-a" if idx == 0 else "#obj-b"
    page.click(btn)
    c0 = counters(page)
    delivered0 = page.evaluate("() => window.__beg074.delivered.length")
    mem0 = c0["memory"]
    page.click("#btn-start")
    start_now = page.evaluate("() => window.__beg074.startNow")
    wall0 = time.time()

    got = wait_until(page, f"() => window.__beg074.counters().emitted >= {c0['emitted']} + 15", 4)
    check(f"{obj_id}: entrega tras activar en la instancia abierta", got)
    check(f"{obj_id}: estado ACTIVA", counters(page)["state"] == 1)

    # --- Pausa real ---
    page.click("#btn-pause")
    time.sleep(0.15)
    p0 = counters(page)
    check(f"{obj_id}: estado EN PAUSA", p0["state"] == 2, f"state={p0['state']}")
    time.sleep(1.6)
    p1 = counters(page)
    check(f"{obj_id}: pausa detiene la entrega (sin muestras nuevas)",
          p1["emitted"] == p0["emitted"], f"emitted {p0['emitted']}->{p1['emitted']}")
    check(f"{obj_id}: la aplicación sigue calculando en pausa",
          p1["appTicks"] > p0["appTicks"] + 10, f"app_ticks {p0['appTicks']}->{p1['appTicks']}")
    check(f"{obj_id}: pérdida en pausa visible (paused_missed>0)",
          p1["pausedMissed"] > p0["pausedMissed"],
          f"paused_missed {p0['pausedMissed']}->{p1['pausedMissed']}")

    # --- Reanudar ---
    page.click("#btn-resume")
    resumed = wait_until(page, f"() => window.__beg074.counters().emitted > {p1['emitted']}", 3)
    check(f"{obj_id}: reanudar vuelve a entregar", resumed)

    # Eventos hasta aquí (reanudación): ninguno del otro objeto.
    evs_mid = page.evaluate("i => window.__beg074.delivered.slice(i)", delivered0)
    foreign_mid = [e for e in evs_mid if e["object_id"] != obj_id]
    check(f"{obj_id}: cero eventos del otro objeto (hasta reanudar)",
          not foreign_mid, f"entregados={len(evs_mid)} ajenos={len(foreign_mid)}")

    # --- Vencimiento real a los 10 s ---
    expired = wait_until(page, "() => window.__beg074.counters().state === 0", 15)
    exp_now = page.evaluate("() => performance.now()")
    elapsed_exp = exp_now - start_now
    check(f"{obj_id}: vencimiento corta la observación", expired,
          f"detectado_a_ms={elapsed_exp:.0f}")
    check(f"{obj_id}: vencimiento ≈10 s (10000..12000 ms)",
          10000 <= elapsed_exp < 12000, f"{elapsed_exp:.0f} ms")
    e1 = counters(page)
    time.sleep(0.7)
    e2 = counters(page)
    check(f"{obj_id}: tras vencer no hay entregas y la app sigue",
          e2["emitted"] == e1["emitted"] and e2["appTicks"] > e1["appTicks"],
          f"emitted={e2['emitted']} app_ticks {e1['appTicks']}->{e2['appTicks']}")
    # Ventana completa ya vencida: eventos entregados y último tick.
    evs = page.evaluate("i => window.__beg074.delivered.slice(i)", delivered0)
    foreign = [e for e in evs if e["object_id"] != obj_id]
    check(f"{obj_id}: cero eventos ajenos en la ventana completa", not foreign,
          f"entregados_ventana={len(evs)} ajenos={len(foreign)}")
    check(f"{obj_id}: eventos con contrato begira.sonda.geometry/1",
          all(e["contract"] == "begira.sonda.geometry/1" for e in evs) and len(evs) > 0)
    last_tick = max((e["tick"] for e in evs), default=0)
    check(f"{obj_id}: último evento dentro del plazo (<= start+10100)",
          last_tick <= start_now + 10100, f"ultimo_tick-start={last_tick - start_now:.0f} ms")
    return {
        "object": obj_id, "startNow": start_now, "wall_s": round(time.time() - wall0, 2),
        "emitted_window": e2["emitted"] - c0["emitted"],
        "paused_missed_window": p1["pausedMissed"] - c0["pausedMissed"],
        "dropped_window": e2["dropped"] - c0["dropped"],
        "app_ticks_window": e2["appTicks"] - c0["appTicks"],
        "events_in_window": len(evs), "foreign_events": len(foreign),
        "expiry_detected_ms_after_start": round(elapsed_exp),
        "last_event_ms_after_start": round(last_tick - start_now),
        "js_heap_bytes_start": mem0, "js_heap_bytes_end": e2["memory"],
        "js_heap_delta_bytes": (e2["memory"] - mem0) if (mem0 is not None and e2["memory"] is not None) else None,
    }


def run_beg101_pause_expiry(page) -> dict:
    """BEG-101 AC1/AC2 con reloj controlado: pausa en el segundo 9 de
    una ventana de 10 s, sin entregas; el sondeo con reloj caduca la
    pausa en su plazo, las pérdidas dejan de crecer y reanudar exige
    una activación vigente. Todo en una evaluacion sincrona (el
    intervalo de la pagina no se intercala) sobre el binario servido."""
    out = page.evaluate("""() => {
      const ex = window.__beg074.ex, N = Number;
      ex.sonda_deactivate(); ex.sonda_drain_json();
      const e0 = N(ex.sonda_emitted()), pm0 = N(ex.sonda_paused_missed());
      const t0 = performance.now();
      const r = {t0};
      r.activated = ex.sonda_activate(0, t0, 10000);
      ex.sonda_app_tick(t0 + 100);
      r.emitted_after_tick = N(ex.sonda_emitted()) - e0;
      r.paused_at_9s = ex.sonda_pause(t0 + 9000);
      ex.sonda_app_tick(t0 + 9500);
      ex.sonda_app_tick(t0 + 9999);
      r.paused_missed_en_pausa = N(ex.sonda_paused_missed()) - pm0;
      r.state_9999 = ex.sonda_state(t0 + 9999);
      r.state_10000_sondeo_sin_ticks = ex.sonda_state(t0 + 10000);
      const pm1 = N(ex.sonda_paused_missed()), e1 = N(ex.sonda_emitted());
      ex.sonda_app_tick(t0 + 12000);
      ex.sonda_app_tick(t0 + 13000);
      r.paused_missed_tras_caducar = N(ex.sonda_paused_missed()) - pm1;
      r.emitted_tras_caducar = N(ex.sonda_emitted()) - e1;
      r.resume_tras_caducar = ex.sonda_resume(t0 + 13000);
      ex.sonda_app_tick(t0 + 13100);
      r.emitted_tras_resume = N(ex.sonda_emitted()) - e1;
      r.reactivated = ex.sonda_activate(0, t0 + 14000, 10000);
      ex.sonda_app_tick(t0 + 14100);
      r.emitted_tras_reactivar = N(ex.sonda_emitted()) - e1;
      ex.sonda_deactivate();
      return r;
    }""")
    p = "BEG-101"
    check(f"{p} AC1: activacion y entrega inicial",
          out["activated"] == 1 and out["emitted_after_tick"] == 1, str(out))
    check(f"{p} AC1: pausa en el segundo 9 aceptada y contada",
          out["paused_at_9s"] == 1 and out["paused_missed_en_pausa"] == 2
          and out["state_9999"] == 2, str(out))
    check(f"{p} AC1: el sondeo sin ticks caduca la pausa en su plazo",
          out["state_10000_sondeo_sin_ticks"] == 0, str(out))
    check(f"{p} AC2: las perdidas dejan de crecer tras caducar",
          out["paused_missed_tras_caducar"] == 0 and out["emitted_tras_caducar"] == 0,
          str(out))
    check(f"{p} AC2: reanudar tras caducar no resucita (exige reactivar)",
          out["resume_tras_caducar"] == 0 and out["emitted_tras_resume"] == 0
          and out["reactivated"] == 1 and out["emitted_tras_reactivar"] == 1, str(out))
    return out


def run_beg101_cycles(page) -> dict:
    """BEG-101 AC3: 10.000 ciclos drenados y 10.000 saturados, medidos
    por separado; entregadas + perdidas declaradas = intentos."""
    drained = page.evaluate("""() => {
      const ex = window.__beg074.ex, N = Number;
      ex.sonda_deactivate(); ex.sonda_drain_json();
      const e0 = N(ex.sonda_emitted()), d0 = N(ex.sonda_dropped());
      const base = performance.now();
      ex.sonda_activate(0, base, 10000000);
      let delivered = 0;
      for (let i = 1; i <= 10000; i++) {
        ex.sonda_app_tick(base + i);
        delivered += ex.sonda_drain_json();
      }
      const r = {attempts: 10000, delivered,
        emitted_delta: N(ex.sonda_emitted()) - e0,
        dropped_delta: N(ex.sonda_dropped()) - d0,
        queued_end: N(ex.sonda_queued())};
      ex.sonda_deactivate();
      return r;
    }""")
    saturated = page.evaluate("""() => {
      const ex = window.__beg074.ex, N = Number;
      ex.sonda_deactivate(); ex.sonda_drain_json();
      const e0 = N(ex.sonda_emitted()), d0 = N(ex.sonda_dropped());
      const base = performance.now();
      ex.sonda_activate(1, base, 10000000);
      for (let i = 1; i <= 10000; i++) ex.sonda_app_tick(base + i);
      const r = {attempts: 10000,
        emitted_delta: N(ex.sonda_emitted()) - e0,
        dropped_delta: N(ex.sonda_dropped()) - d0,
        queued: N(ex.sonda_queued()),
        delivered_at_end: ex.sonda_drain_json()};
      ex.sonda_deactivate();
      return r;
    }""")
    check("BEG-101 AC3: 10000 ciclos drenados cuadran (entregadas+perdidas=intentos)",
          drained["delivered"] == 10000 and drained["emitted_delta"] == 10000
          and drained["dropped_delta"] == 0
          and drained["delivered"] + drained["dropped_delta"] == drained["attempts"]
          and drained["queued_end"] == 0, str(drained))
    check("BEG-101 AC3: 10000 ciclos saturados cuadran (64 en cola + 9936 perdidas)",
          saturated["emitted_delta"] == 64 and saturated["dropped_delta"] == 9936
          and saturated["queued"] == 64 and saturated["delivered_at_end"] == 64
          and saturated["emitted_delta"] + saturated["dropped_delta"] == saturated["attempts"],
          str(saturated))
    return {"drained_10000": drained, "saturated_10000": saturated}


def main() -> int:
    class Quiet(SimpleHTTPRequestHandler):
        def log_message(self, *a):  # noqa: ANN001
            pass

    server = ThreadingHTTPServer(("127.0.0.1", 0),
                                 lambda *a, **kw: Quiet(*a, directory=str(HERE), **kw))
    port = server.server_address[1]
    threading.Thread(target=server.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{port}/index.html"

    with sync_playwright() as pw:
        browser = pw.chromium.launch(headless=True, args=["--no-sandbox"])
        page = browser.new_page()
        page.goto(url)
        page.wait_for_function("() => window.__beg074 && window.__beg074.ready", timeout=30000)
        summary = page.eval_on_selector("#result", "el => el.textContent")
        print("--- resumen de página ---")
        print(summary)
        check("matriz 6561/6561 idéntica y verdict PASS en navegador",
              "identical=6561" in summary and "verdict=PASS" in summary)
        check("calentamiento declarado y descartado (3 pasadas)",
              "warmup_passes=3" in summary and "warmup_discarded=true" in summary)
        MEAS["summary"] = summary
        token0 = page.evaluate("() => window.__beg074.token")
        nav0 = page.evaluate("() => performance.getEntriesByType('navigation').length")

        # --- CALENTAMIENTO (descartado): activación recortada a mano ---
        page.click("#obj-a")
        page.click("#btn-start")
        time.sleep(1.5)
        page.click("#btn-stop")
        time.sleep(0.2)
        warm = counters(page)
        MEAS["warmup"] = {
            "page_measure_passes_discarded": 3,
            "activation_cut_short_s": 1.5,
            "counters_after_warmup": warm,
            "note": "ejecuciones previas declaradas: NO son medición; las ventanas usan deltas",
        }
        print("--- calentamiento descartado ---", warm)

        # --- MEDICIÓN: ambos objetos, misma instancia abierta ---
        MEAS["windows"]["app-obj-A"] = run_window(page, 0, "app-obj-A")
        MEAS["windows"]["app-obj-B"] = run_window(page, 1, "app-obj-B")

        # --- BEG-101: caducidad durante la pausa + 10.000 ciclos ---
        MEAS["beg101"]["pause_expiry_controlled_clock"] = run_beg101_pause_expiry(page)
        MEAS["beg101"].update(run_beg101_cycles(page))
        wasm_path = HERE / "sonda.wasm"
        MEAS["beg101"]["wasm_sha256"] = hashlib.sha256(wasm_path.read_bytes()).hexdigest()
        MEAS["beg101"]["wasm_bytes"] = wasm_path.stat().st_size
        print("--- BEG-101 ---", MEAS["beg101"])

        token1 = page.evaluate("() => window.__beg074.token")
        nav1 = page.evaluate("() => performance.getEntriesByType('navigation').length")
        check("misma instancia abierta sin recargar (token y navegación únicos)",
              token0 == token1 and nav0 == 1 and nav1 == 1,
              f"token_igual={token0 == token1} navegaciones={nav1}")

        # --- Coste del tick de la app: sin sonda vs con sonda ---
        def tick_cost() -> float:
            # Tandas de 2000 ticks: por encima del cuanto de performance.now().
            return page.evaluate("""() => {
              const ts = [];
              for (let r = 0; r < 5; r++) {
                const t = performance.now();
                for (let i = 0; i < 2000; i++) window.__beg074.ex.sonda_app_tick(performance.now());
                ts.push(performance.now() - t);
              }
              ts.sort((a, b) => a - b);
              return ts[2] / 2000; }""")  # mediana ms/tick
        without = tick_cost()
        page.evaluate("() => window.__beg074.ex.sonda_activate(0, performance.now(), 10000)")
        with_ = tick_cost()
        page.click("#btn-stop")
        MEAS["cost"] = {
            "matriz_overhead_pct_from_summary": summary.split("overhead_pct=")[1].split()[0],
            "app_tick_ms_without_probe_median": round(without, 5),
            "app_tick_ms_with_probe_median": round(with_, 5),
            "app_tick_overhead_pct": round((with_ - without) / without * 100, 2) if without > 0 else None,
            "note": "coste de matriz: pasada completa 6561 con reloj real (resumen); coste tick: mediana de 5 tandas de 2000 app_tick",
        }
        check("coste tick con/sin observación medido", without > 0 and with_ > 0,
              f"sin={without:.5f} ms con={with_:.5f} ms")
        browser.close()
    server.shutdown()

    MEAS["browser"] = "Chromium (Playwright, navegador local /tmp/beg026-pw-browsers)"
    MEAS["url"] = url
    MEAS["verdict"] = "PASS" if all(RESULTS) else "FAIL"
    (HERE / "mediciones-beg074.json").write_text(
        json.dumps(MEAS, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"VERDICT={MEAS['verdict']} checks={sum(RESULTS)}/{len(RESULTS)} -> mediciones-beg074.json")
    return 0 if all(RESULTS) else 1


if __name__ == "__main__":
    sys.exit(main())
