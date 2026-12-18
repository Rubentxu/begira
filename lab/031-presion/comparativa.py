#!/usr/bin/env python3
"""BEG-065 — Demora de la aplicación frente a demora de acompañarla.
BEG-098 — prevalidación única y separación de rutas de observación.

Comparativa extremo a extremo sobre la misma PTY (mismo hijo y
misma configuración de terminal) entre dos variantes:

- control: el hijo corre directamente bajo una PTY creada por este
  script, sin Begira (passthrough declarado: no hay supervisor).
- acompanada: el mismo hijo corre bajo `begira serve --pty`; la
  entrada sintetica llega por el stdin terminal del supervisor
  (tecleo humano designado, BEG-055).

Prevalidación única (BEG-098): antes de crear variante alguna se
comprueban una sola vez las dependencias (binario y `/bin/sh`
ejecutables), la PTY (`pty.openpty`) y el socket temporal
(asociar/escuchar/conectar/desvincular en el directorio temporal).
Si una capacidad falta se informa bloqueada con su causa y se sale
con código 2 (bloqueado no es éxito), en vez de repetir la espera
de 5 s por medición sobre cada una de las muestras. La ruta que no
depende de la capacidad ausente sigue corriendo: si solo falta el
socket o el binario, el control se mide igualmente y la
comparación se declara bloqueada; si falta la PTY o el hijo, no hay
muestras que entregar y solo se informa el bloqueo.

Mismo punto final en ambas variantes (BEG-098): la comparación
principal observa la respuesta única en el flujo de salida de cada
variante —el maestro de la PTY en el control y el stdout del
supervisor (duplicado de la salida del hijo en `serve --pty`) en la
acompañada—, alternando el orden AB/BA por par, también en el
calentamiento. Ninguna cifra principal sale de sondeos de estado
tipo `GET /status`.

Ruta `/screen` separada: sobre la misma escritura se observa
además la pantalla por `GET /screen`, con su propia latencia
entregada. El coste de esa consulta no se mezcla con la
comparación principal: se cronometra cada consulta, se pausa 1 ms
entre consultas (espera sobre el fd del flujo de salida) y se
informa el coste por consulta junto al número de consultas por
medición.

Tras calentar (pares descartados, con sus fallos contados) se
miden los pares pedidos con orden compensado AB/BA. Se informa por
ruta (control, acompañada por flujo, acompañada por pantalla) las
muestras solicitadas, entregadas y fallos, y el p95 absoluto y
relativo frente al control con las desviaciones frente a los
umbrales del DoD (150 ms absolutos y 5 % de sobrecoste) tal cual
salgan. CPU y RSS se toman de /proc del supervisor acompañado
(el control no tiene supervisor: se declara). Perdidas y llamadas
salen del resumen `/pressure` y de `/evidence` de la sesion
acompanada. Todo es de este equipo y este binario.

`--simular-fallo socket|pty|dependencias` (separados por comas)
fuerza el bloqueo de esa capacidad en la prevalidación; existe
para verificar el camino bloqueado sin romper el entorno. Es solo
para pruebas: producción no lo usa.

Uso: python3 comparativa.py --bin ../../target/debug/begira
     [--pares 100] [--calentamiento 10] [--out comparativa.json]
     [--simular-fallo socket,pty]
"""
import argparse
import json
import math
import os
import pty
import select
import socket
import subprocess
import sys
import tempfile
import time

HIJO = "while IFS= read -r l; do printf 'RESP::%s\\n' \"$l\"; done"
TIMEOUT_MEDICION = 5.0


def http_raw(sock_path, target):
    s = socket.socket(socket.AF_UNIX)
    s.connect(sock_path)
    s.sendall(f"GET {target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n".encode())
    data = b""
    while True:
        chunk = s.recv(65536)
        if not chunk:
            break
        data += chunk
    s.close()
    return data


def http_json(sock_path, target):
    return json.loads(http_raw(sock_path, target).decode().split("\r\n\r\n", 1)[1])


def p95(vals):
    if not vals:
        return 0.0
    orden = sorted(vals)
    rank = math.ceil(0.95 * len(orden))
    return orden[max(1, min(rank, len(orden))) - 1]


def resumen_stats(vals):
    if not vals:
        return {"p95_ms": 0.0, "media_ms": 0.0, "min_ms": 0.0, "max_ms": 0.0, "n": 0}
    return {
        "p95_ms": p95(vals),
        "media_ms": sum(vals) / len(vals),
        "min_ms": min(vals),
        "max_ms": max(vals),
        "n": len(vals),
    }


def rss_kb(pid):
    try:
        with open(f"/proc/{pid}/status") as fh:
            for line in fh:
                if line.startswith("VmRSS:"):
                    return int(line.split()[1])
    except OSError:
        pass
    return 0


def cpu_ticks(pid):
    try:
        with open(f"/proc/{pid}/stat") as fh:
            campos = fh.read().rsplit(")", 1)[1].split()
        return int(campos[11]) + int(campos[12])
    except (OSError, ValueError, IndexError):
        return 0


def equipo():
    cpu = "?"
    try:
        with open("/proc/cpuinfo") as fh:
            for line in fh:
                if line.startswith("model name"):
                    cpu = line.split(":", 1)[1].strip()
                    break
    except OSError:
        pass
    return {
        "hostname": __import__("platform").node(),
        "sistema": f"{__import__('platform').system()} {__import__('platform').release()} {__import__('platform').machine()}",
        "cpu": cpu,
        "cores": os.cpu_count(),
    }


PAUSA_CONSULTA_SCREEN_S = 0.001


def _sonda_socket():
    """Asociar, escuchar, conectar y desvincular en el dir. temporal."""
    ruta = os.path.join(tempfile.gettempdir(), f"beg098-pre-{os.getpid()}.sock")
    srv = socket.socket(socket.AF_UNIX)
    try:
        srv.bind(ruta)
        srv.listen(1)
        cli = socket.socket(socket.AF_UNIX)
        cli.connect(ruta)
        cli.close()
    finally:
        srv.close()
        try:
            os.unlink(ruta)
        except FileNotFoundError:
            pass
    # Capacidad de escritura del temporal (sonda de 8 MiB): si falta,
    # la prevalidación lo informa bloqueado una vez aquí, no por muestra.
    sonda = ruta + ".bin"
    try:
        with open(sonda, "wb") as fh:
            fh.write(b"\0" * (8 * 1024 * 1024))
    except OSError as exc:
        raise OSError(f"sin capacidad de escritura temporal (sonda 8 MiB): {exc}") from exc
    finally:
        try:
            os.unlink(sonda)
        except FileNotFoundError:
            pass
    return ruta


def prevalidar(bin_path, simular=()):
    """Prevalidación única (BEG-098): socket temporal, PTY y dependencias.

    Devuelve `{capacidades: {nombre: {ok, causa, detalle}}}` sin
    esperar nunca el plazo de medición: cada sonda es inmediata.
    `simular` fuerza el bloqueo declarado de esas capacidades
    (verificación del camino bloqueado; no es un fallo real).
    """
    caps = {}

    def registrar(nombre, ok, causa=None, detalle=None):
        caps[nombre] = {"ok": ok, "causa": causa, "detalle": detalle}

    if "dependencias" in simular:
        registrar("dependencias", False, "fallo simulado (--simular-fallo)")
    else:
        faltan = []
        if not (os.path.isfile(bin_path) and os.access(bin_path, os.X_OK)):
            faltan.append(f"binario no ejecutable: {bin_path}")
        if not os.access("/bin/sh", os.X_OK):
            faltan.append("/bin/sh no ejecutable")
        registrar("dependencias", not faltan,
                  "; ".join(faltan) if faltan else None,
                  {"binario": bin_path, "hijo": "/bin/sh -c …"})

    if "pty" in simular:
        registrar("pty", False, "fallo simulado (--simular-fallo)")
    else:
        try:
            master, slave = pty.openpty()
            nombre = os.ttyname(slave)
            os.close(slave)
            os.close(master)
            registrar("pty", True, None, {"terminal": nombre})
        except OSError as exc:
            registrar("pty", False, f"pty.openpty: {exc}")

    if "socket" in simular:
        registrar("socket_temporal", False, "fallo simulado (--simular-fallo)")
    else:
        try:
            registrar("socket_temporal", True, None, {"ruta_sonda": _sonda_socket()})
        except OSError as exc:
            registrar("socket_temporal", False, f"socket temporal: {exc}")

    return {"capacidades": caps, "ok": all(c["ok"] for c in caps.values())}


def rutas_bloqueadas(informe):
    """Rutas de medición que cada capacidad caída bloquea (BEG-098)."""
    caps = informe["capacidades"]
    rutas = set()
    if not caps["pty"]["ok"] or not caps["dependencias"]["ok"]:
        # Sin PTY o sin hijo/binario no hay variante medible de forma útil:
        # el binario solo lo necesita la acompañada, pero la dependencia
        # compartida es el hijo; se distingue por la causa.
        dep = caps["dependencias"]
        hijo_ok = dep["ok"] or "/bin/sh no ejecutable" not in (dep["causa"] or "")
        if not caps["pty"]["ok"] or not hijo_ok:
            rutas.update({"control", "acompanada"})
        else:
            rutas.add("acompanada")
    if not caps["socket_temporal"]["ok"]:
        rutas.add("acompanada")
    return rutas


def imprimir_bloqueos(informe, rutas):
    for nombre, cap in sorted(informe["capacidades"].items()):
        if cap["ok"]:
            print(f"OK {nombre}")
        else:
            print(f"BLOQUEADO {nombre}: {cap['causa']}")
    print("rutas bloqueadas: " + (", ".join(sorted(rutas)) or "ninguna"))


def escribir_resultado(salida, resultado):
    with open(salida, "w") as fh:
        json.dump(resultado, fh, indent=2)
        fh.write("\n")
    print(f"evidencia en {salida}")


class ControlPty:
    """El hijo directo bajo una PTY propia: control sin Begira."""

    def __init__(self):
        self.master, self.slave = pty.openpty()
        self.proc = subprocess.Popen(
            ["/bin/sh", "-c", HIJO],
            stdin=self.slave, stdout=self.slave, stderr=self.slave,
            start_new_session=True, close_fds=True,
        )
        os.close(self.slave)
        self.buffer = b""
        os.set_blocking(self.master, False)

    def medir(self, token):
        marca = f"RESP::{token}".encode()
        t0 = time.perf_counter()
        os.write(self.master, f"{token}\n".encode())
        deadline = time.perf_counter() + TIMEOUT_MEDICION
        while time.perf_counter() < deadline:
            pos = self.buffer.find(marca)
            if pos >= 0:
                self.buffer = self.buffer[pos + len(marca):]
                return (time.perf_counter() - t0) * 1000.0
            listo, _, _ = select.select([self.master], [], [], 0.05)
            if listo:
                try:
                    trozo = os.read(self.master, 65536)
                except BlockingIOError:
                    continue
                if not trozo:
                    break
                self.buffer += trozo
        return None

    def parar(self):
        self.proc.kill()
        try:
            self.proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            pass
        os.close(self.master)


class Acompanada:
    """El mismo hijo bajo `begira serve --pty`, entrada por su stdin.

    La respuesta se observa por dos rutas separadas sobre la misma
    escritura (BEG-098): el flujo de salida del supervisor (stdout,
    duplicado de la salida del hijo —el mismo punto final que el
    maestro de la PTY en el control) y `GET /screen`, cuyo coste por
    consulta se cronometra aparte y no entra en la comparación
    principal.
    """

    def __init__(self, bin_path, sock):
        self.sock = sock
        try:
            os.unlink(sock)
        except FileNotFoundError:
            pass
        self.stdin_master, stdin_slave = pty.openpty()
        self.proc = subprocess.Popen(
            [bin_path, "serve", "--socket", sock, "--retain-secs", "900",
             "--pty", "--", "/bin/sh", "-c", HIJO],
            stdin=stdin_slave, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
            close_fds=True,
        )
        os.close(stdin_slave)
        deadline = time.time() + 10
        while not os.path.exists(sock):
            if time.time() > deadline:
                raise SystemExit("el socket acompanado no aparecio")
            time.sleep(0.01)
        self.consultas = 0
        self.costes_consulta_ms = []
        self.buffer = b""
        self.fd_salida = self.proc.stdout.fileno()
        os.set_blocking(self.fd_salida, False)

    def _drenar_salida(self):
        try:
            trozo = os.read(self.fd_salida, 65536)
        except BlockingIOError:
            return
        except OSError:
            return
        if trozo:
            self.buffer += trozo

    def medir(self, token):
        """Una escritura, dos observaciones separadas (ver docstring)."""
        marca = f"RESP::{token}".encode()
        t0 = time.perf_counter()
        os.write(self.stdin_master, f"{token}\n".encode())
        lat_pty = None
        lat_screen = None
        consultas = 0
        deadline = t0 + TIMEOUT_MEDICION
        while time.perf_counter() < deadline and (lat_pty is None or lat_screen is None):
            if lat_pty is None:
                listo, _, _ = select.select([self.fd_salida], [], [], 0)
                if listo:
                    self._drenar_salida()
                pos = self.buffer.find(marca)
                if pos >= 0:
                    lat_pty = (time.perf_counter() - t0) * 1000.0
                    self.buffer = self.buffer[pos + len(marca):]
            if lat_screen is None:
                tq0 = time.perf_counter()
                try:
                    cuerpo = http_raw(self.sock, "/screen")
                except OSError:
                    cuerpo = b""
                coste = (time.perf_counter() - tq0) * 1000.0
                self.costes_consulta_ms.append(coste)
                consultas += 1
                self.consultas += 1
                if marca in cuerpo:
                    lat_screen = (time.perf_counter() - t0) * 1000.0
            if lat_pty is None or lat_screen is None:
                # Pausa declarada entre consultas: hasta 1 ms esperando
                # el flujo de salida (despierta antes si llega salida).
                select.select([self.fd_salida], [], [], PAUSA_CONSULTA_SCREEN_S)
        return {"pty_ms": lat_pty, "screen_ms": lat_screen, "consultas": consultas}

    def parar(self):
        try:
            s = socket.socket(socket.AF_UNIX)
            s.connect(self.sock)
            s.sendall(b"DELETE /revoke HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            s.recv(4096)
            s.close()
        except OSError:
            pass
        try:
            self.proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            self.proc.kill()
        try:
            self.proc.stdout.close()
        except OSError:
            pass
        os.close(self.stdin_master)


def token(i, variante):
    return f"TOK{i:04d}{variante}"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin", required=True)
    ap.add_argument("--pares", type=int, default=100)
    ap.add_argument("--calentamiento", type=int, default=10)
    ap.add_argument("--out", default=None)
    ap.add_argument("--simular-fallo", default=None,
                    help="solo pruebas: lista por comas de socket,pty,dependencias")
    args = ap.parse_args()
    simular = set()
    if args.simular_fallo:
        simular = {s.strip() for s in args.simular_fallo.split(",") if s.strip()}
        invalidas = simular - {"socket", "pty", "dependencias"}
        if invalidas:
            ap.error(f"--simular-fallo desconocido: {sorted(invalidas)}")

    # Prevalidación única (BEG-098): la capacidad que falta se
    # informa una vez con su causa; no se repite la espera por muestra.
    informe_prev = prevalidar(args.bin, simular)
    rutas = rutas_bloqueadas(informe_prev)
    if rutas == {"control", "acompanada"}:
        imprimir_bloqueos(informe_prev, rutas)
        resultado = {
            "estado": "bloqueado",
            "equipo": equipo(),
            "binario": os.path.abspath(args.bin),
            "prevalidacion": informe_prev,
            "rutas_bloqueadas": sorted(rutas),
            "muestras": {
                "control": {"solicitadas": 0, "entregadas": 0, "fallos": 0},
                "acompanada_flujo": {"solicitadas": 0, "entregadas": 0, "fallos": 0},
                "acompanada_pantalla": {"solicitadas": 0, "entregadas": 0, "fallos": 0},
            },
        }
        if args.out:
            escribir_resultado(args.out, resultado)
        print("estado=bloqueado (sin muestras; no es un exito)")
        return 2

    ticks = os.sysconf("SC_CLK_TCK")
    sock = os.path.join(tempfile.gettempdir(), f"beg065-comp-{os.getpid()}.sock")
    control = None
    acc = None
    try:
        control = ControlPty()
        if "acompanada" not in rutas:
            acc = Acompanada(args.bin, sock)

        lat_ctl, lat_acc, lat_scr = [], [], []
        fallos = {"control": 0, "acompanada_flujo": 0, "acompanada_pantalla": 0}
        fallos_cal = {"control": 0, "acompanada_flujo": 0, "acompanada_pantalla": 0}
        sol_acc = 0

        def una_medicion(letra, i, entregar, destino_fallos):
            nonlocal sol_acc
            if letra == "C":
                ms = control.medir(token(i, "C"))
                if ms is None:
                    destino_fallos["control"] += 1
                elif entregar:
                    lat_ctl.append(ms)
            else:
                if entregar:
                    sol_acc += 1
                r = acc.medir(token(i, "A"))
                if r["pty_ms"] is None:
                    destino_fallos["acompanada_flujo"] += 1
                elif entregar:
                    lat_acc.append(r["pty_ms"])
                if r["screen_ms"] is None:
                    destino_fallos["acompanada_pantalla"] += 1
                elif entregar:
                    lat_scr.append(r["screen_ms"])

        def correr_pares(n, base, entregar, destino_fallos):
            for k in range(n):
                i = base + k
                par = ["C", "A"] if acc is not None else ["C"]
                if k % 2 == 1:
                    par.reverse()  # orden compensado AB/BA, también al calentar
                for letra in par:
                    una_medicion(letra, i, entregar, destino_fallos)

        # Calentamiento alternado (descartado, con fallos contados).
        correr_pares(args.calentamiento, 9000, False, fallos_cal)
        time.sleep(0.5)
        cpu_ctl0 = cpu_ticks(control.proc.pid)
        rss_ctl0 = rss_kb(control.proc.pid)
        if acc is not None:
            cpu_acc0, rss_acc0 = cpu_ticks(acc.proc.pid), rss_kb(acc.proc.pid)
            consultas0 = acc.consultas
            costes0 = len(acc.costes_consulta_ms)
        t0 = time.time()
        correr_pares(args.pares, 0, True, fallos)
        elapsed = time.time() - t0
        cpu_ctl = 100.0 * (cpu_ticks(control.proc.pid) - cpu_ctl0) / ticks / elapsed if elapsed > 0 else 0.0

        muestras = {
            "control": {"solicitadas": args.pares, "entregadas": len(lat_ctl),
                        "fallos": fallos["control"]},
            "acompanada_flujo": {"solicitadas": sol_acc, "entregadas": len(lat_acc),
                                 "fallos": fallos["acompanada_flujo"]},
            "acompanada_pantalla": {"solicitadas": sol_acc, "entregadas": len(lat_scr),
                                    "fallos": fallos["acompanada_pantalla"]},
        }
        p_ctl = p95(lat_ctl)

        if acc is None:
            # Independiente entregado; la comparación queda bloqueada.
            imprimir_bloqueos(informe_prev, rutas)
            resultado = {
                "estado": "parcial_bloqueado",
                "equipo": equipo(),
                "binario": os.path.abspath(args.bin),
                "prevalidacion": informe_prev,
                "rutas_bloqueadas": sorted(rutas),
                "metodologia": {
                    "hijo": f"/bin/sh -c '{HIJO}'",
                    "operacion": "control: entrada sintetica -> respuesta en el maestro de su PTY",
                    "calentamiento_pares": args.calentamiento,
                    "pares_medir": args.pares,
                    "orden": "compensado AB/BA por par (tambien en calentamiento)",
                    "p95": "percentil 95 por rango mas cercano",
                    "fallos_calentamiento": fallos_cal,
                },
                "muestras": muestras,
                "control_sin_begira": {
                    **resumen_stats(lat_ctl),
                    "rss_kb_inicio": rss_ctl0, "rss_kb_fin": rss_kb(control.proc.pid),
                    "cpu_pct_aprox_hijo": cpu_ctl,
                    "nota": "sin supervisor: passthrough por PTY directa; CPU/RSS son del hijo",
                },
                "segundos_medicion": elapsed,
            }
            if args.out:
                escribir_resultado(args.out, resultado)
            print(f"muestras control entregadas={len(lat_ctl)}/{args.pares} "
                  f"fallos={fallos['control']} p95={p_ctl:.3f} ms")
            print("estado=parcial_bloqueado (comparacion bloqueada; no es un exito)")
            return 2

        cpu_acc = 100.0 * (cpu_ticks(acc.proc.pid) - cpu_acc0) / ticks / elapsed if elapsed > 0 else 0.0
        presion = http_json(sock, "/pressure")
        evidencia = http_json(sock, "/evidence")
        p_acc = p95(lat_acc)
        p_scr = p95(lat_scr)
        sobrecoste = (100.0 * (p_acc - p_ctl) / p_ctl) if p_ctl > 0 else 0.0
        sobrecoste_scr = (100.0 * (p_scr - p_ctl) / p_ctl) if p_ctl > 0 else 0.0
        costes_screen = acc.costes_consulta_ms[costes0:]
        sin_muestras = any(m["entregadas"] == 0 for m in muestras.values())
        resultado = {
            "estado": "sin_muestras" if sin_muestras else "ok",
            "equipo": equipo(),
            "binario": os.path.abspath(args.bin),
            "prevalidacion": informe_prev,
            "metodologia": {
                "hijo": f"/bin/sh -c '{HIJO}'",
                "operacion": "entrada sintetica escrita -> respuesta unica observada "
                             "(comparacion principal, mismo punto final: control en el maestro "
                             "de su PTY; acompanada en el flujo de salida del supervisor; "
                             "ruta separada: acompanada en GET /screen)",
                "calentamiento_pares": args.calentamiento,
                "pares_medir": args.pares,
                "orden": "compensado AB/BA por par (tambien en calentamiento)",
                "p95": "percentil 95 por rango mas cercano",
                "pausa_entre_consultas_screen_ms": PAUSA_CONSULTA_SCREEN_S * 1000.0,
                "consultas_pantalla_por_medicion_acompanada": (
                    (acc.consultas - consultas0) / max(1, len(lat_scr) + fallos["acompanada_pantalla"])
                ),
                "fallos_control": fallos["control"],
                "fallos_acompanada": fallos["acompanada_flujo"],
                "fallos_acompanada_pantalla": fallos["acompanada_pantalla"],
                "fallos_calentamiento": fallos_cal,
            },
            "muestras": muestras,
            "control_sin_begira": {
                **resumen_stats(lat_ctl),
                "rss_kb_inicio": rss_ctl0, "rss_kb_fin": rss_kb(control.proc.pid),
                "cpu_pct_aprox_hijo": cpu_ctl,
                "nota": "sin supervisor: passthrough por PTY directa; CPU/RSS son del hijo",
            },
            "acompanada_begira_pty": {
                **resumen_stats(lat_acc),
                "rss_kb_inicio_supervisor": rss_acc0,
                "rss_kb_fin_supervisor": rss_kb(acc.proc.pid),
                "cpu_pct_aprox_supervisor": cpu_acc,
                "resumen_presion": presion,
                "perdidas_evidencia": {
                    "dropped_facts": evidencia.get("dropped_facts"),
                    "dropped_bytes": evidencia.get("dropped_bytes"),
                    "dropped_marks": evidencia.get("dropped_marks"),
                },
            },
            "acompanada_pantalla_screen": {
                **resumen_stats(lat_scr),
                "nota": "misma escritura que la ruta de flujo; su coste de consulta va aparte",
            },
            "coste_consulta_screen": {
                **resumen_stats(costes_screen),
                "nota": "duracion de cada GET /screen durante la fase medida (ms)",
            },
            "comparacion": {
                "delta_p95_ms": p_acc - p_ctl,
                "sobrecoste_p95_pct": sobrecoste,
                "delta_p95_screen_ms": p_scr - p_ctl,
                "sobrecoste_p95_screen_pct": sobrecoste_scr,
                "umbral_absoluto_ms": 150.0,
                "umbral_relativo_pct": 5.0,
                "p95_acompanada_supera_150ms": p_acc > 150.0,
                "sobrecoste_supera_5pct": sobrecoste > 5.0,
            },
            "segundos_medicion": elapsed,
        }
        print(json.dumps(resultado["comparacion"], indent=2))
        print(f"p95 control={p_ctl:.3f} ms acompanada_flujo={p_acc:.3f} ms "
              f"delta={p_acc - p_ctl:+.3f} ms sobrecoste={sobrecoste:+.2f} %")
        print(f"p95 acompanada_pantalla={p_scr:.3f} ms delta={p_scr - p_ctl:+.3f} ms "
              f"sobrecoste_pantalla={sobrecoste_scr:+.2f} % "
              f"coste_consulta_screen_p95={p95(costes_screen):.3f} ms")
        print(f"muestras entregadas control={len(lat_ctl)}/{args.pares} "
              f"acompanada_flujo={len(lat_acc)}/{sol_acc} "
              f"acompanada_pantalla={len(lat_scr)}/{sol_acc}")
        print(f"fallos control={fallos['control']} acompanada_flujo={fallos['acompanada_flujo']} "
              f"acompanada_pantalla={fallos['acompanada_pantalla']} "
              f"fallos_calentamiento={fallos_cal}")
        print(f"CPU supervisor={cpu_acc:.2f} % RSS supervisor fin={resultado['acompanada_begira_pty']['rss_kb_fin_supervisor']} KiB")
        if args.out:
            escribir_resultado(args.out, resultado)
        return 2 if sin_muestras else 0
    finally:
        if control is not None:
            control.parar()
        if acc is not None:
            acc.parar()


if __name__ == "__main__":
    sys.exit(main())
