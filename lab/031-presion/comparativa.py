#!/usr/bin/env python3
"""BEG-065 — Demora de la aplicación frente a demora de acompañarla.

Comparativa extremo a extremo sobre la misma PTY (mismo hijo y
misma configuración de terminal) entre dos variantes:

- control: el hijo corre directamente bajo una PTY creada por este
  script, sin Begira (passthrough declarado: no hay supervisor).
- acompanada: el mismo hijo corre bajo `begira serve --pty`; la
  entrada sintetica llega por el stdin terminal del supervisor
  (tecleo humano designado, BEG-055) y el cambio de pantalla se
  observa en `GET /screen`.

En ambas se mide lo mismo: desde que la entrada sintetica se
escribe hasta que la respuesta unica de esa entrada aparece
(control: en el maestro de la PTY; acompanada: en la pantalla).
Ninguna cifra sale de sondeos de estado tipo `GET /status`: el
sondeo de pantalla de la variante acompanada es el propio acto de
observacion del cambio, con su coste declarado (numero de
consultas por medicion en la evidencia).

Tras calentar (pares descartados) se alternan cien pares con orden
compensado: en los pares pares va primero el control y en los
impares la acompanada (AB/BA), para neutralizar deriva temporal.
Se informa p95 absoluto y relativo, y las desviaciones frente a
los umbrales del DoD (150 ms absolutos y 5 % de sobrecoste) tal
cual salgan. CPU y RSS se toman de /proc del supervisor acompanado
(el control no tiene supervisor: se declara). Perdidas y llamadas
salen del resumen `/pressure` y de `/evidence` de la sesion
acompanada. Todo es de este equipo y este binario.

Uso: python3 comparativa.py --bin ../../target/debug/begira
     [--pares 100] [--calentamiento 10] [--out comparativa.json]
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
    """El mismo hijo bajo `begira serve --pty`, entrada por su stdin."""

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
            stdin=stdin_slave, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
            close_fds=True,
        )
        os.close(stdin_slave)
        deadline = time.time() + 10
        while not os.path.exists(sock):
            if time.time() > deadline:
                raise SystemExit("el socket acompanado no aparecio")
            time.sleep(0.01)
        self.consultas = 0

    def medir(self, token):
        marca = f"RESP::{token}".encode()
        t0 = time.perf_counter()
        os.write(self.stdin_master, f"{token}\n".encode())
        deadline = time.perf_counter() + TIMEOUT_MEDICION
        while time.perf_counter() < deadline:
            self.consultas += 1
            cuerpo = http_raw(self.sock, "/screen")
            if marca in cuerpo:
                return (time.perf_counter() - t0) * 1000.0
        return None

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
        os.close(self.stdin_master)


def token(i, variante):
    return f"TOK{i:04d}{variante}"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin", required=True)
    ap.add_argument("--pares", type=int, default=100)
    ap.add_argument("--calentamiento", type=int, default=10)
    ap.add_argument("--out", default=None)
    args = ap.parse_args()

    ticks = os.sysconf("SC_CLK_TCK")
    sock = f"/tmp/beg065-comp-{os.getpid()}.sock"
    control = ControlPty()
    acc = Acompanada(args.bin, sock)
    try:
        # Calentamiento alternado (descartado): deja ambos caminos calientes.
        for i in range(args.calentamiento):
            control.medir(token(9000 + i, "C"))
            acc.medir(token(9000 + i, "A"))
        time.sleep(0.5)
        cpu_acc0, cpu_ctl0 = cpu_ticks(acc.proc.pid), cpu_ticks(control.proc.pid)
        rss_acc0, rss_ctl0 = rss_kb(acc.proc.pid), rss_kb(control.proc.pid)
        lat_ctl, lat_acc = [], []
        fallos_ctl = fallos_acc = 0
        consultas0 = acc.consultas
        t0 = time.time()
        for i in range(args.pares):
            par = [(control, "C", lat_ctl), (acc, "A", lat_acc)]
            if i % 2 == 1:
                par.reverse()  # orden compensado AB/BA
            for variante_obj, letra, destino in par:
                ms = variante_obj.medir(token(i, letra))
                if ms is None:
                    if letra == "C":
                        fallos_ctl += 1
                    else:
                        fallos_acc += 1
                else:
                    destino.append(ms)
        elapsed = time.time() - t0
        cpu_acc = 100.0 * (cpu_ticks(acc.proc.pid) - cpu_acc0) / ticks / elapsed
        cpu_ctl = 100.0 * (cpu_ticks(control.proc.pid) - cpu_ctl0) / ticks / elapsed
        presion = http_json(sock, "/pressure")
        evidencia = http_json(sock, "/evidence")
        p_ctl = p95(lat_ctl)
        p_acc = p95(lat_acc)
        sobrecoste = (100.0 * (p_acc - p_ctl) / p_ctl) if p_ctl > 0 else 0.0
        resultado = {
            "equipo": equipo(),
            "binario": os.path.abspath(args.bin),
            "metodologia": {
                "hijo": f"/bin/sh -c '{HIJO}'",
                "operacion": "entrada sintetica escrita -> respuesta unica observada "
                             "(control: maestro de su PTY; acompanada: GET /screen)",
                "calentamiento_pares": args.calentamiento,
                "pares_medir": args.pares,
                "orden": "compensado AB/BA por par (pares: control primero; impares: acompanada primero)",
                "p95": "percentil 95 por rango mas cercano",
                "consultas_pantalla_por_medicion_acompanada": (
                    (acc.consultas - consultas0) / max(1, len(lat_acc) + fallos_acc)
                ),
                "fallos_control": fallos_ctl,
                "fallos_acompanada": fallos_acc,
            },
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
            "comparacion": {
                "delta_p95_ms": p_acc - p_ctl,
                "sobrecoste_p95_pct": sobrecoste,
                "umbral_absoluto_ms": 150.0,
                "umbral_relativo_pct": 5.0,
                "p95_acompanada_supera_150ms": p_acc > 150.0,
                "sobrecoste_supera_5pct": sobrecoste > 5.0,
            },
            "segundos_medicion": elapsed,
        }
        print(json.dumps(resultado["comparacion"], indent=2))
        print(f"p95 control={p_ctl:.3f} ms acompanada={p_acc:.3f} ms "
              f"delta={p_acc - p_ctl:+.3f} ms sobrecoste={sobrecoste:+.2f} %")
        print(f"fallos control={fallos_ctl} acompanada={fallos_acc} "
              f"CPU supervisor={cpu_acc:.2f} % RSS supervisor fin={resultado['acompanada_begira_pty']['rss_kb_fin_supervisor']} KiB")
        if args.out:
            with open(args.out, "w") as fh:
                json.dump(resultado, fh, indent=2)
                fh.write("\n")
            print(f"evidencia en {args.out}")
        return 0
    finally:
        control.parar()
        acc.parar()


if __name__ == "__main__":
    sys.exit(main())
