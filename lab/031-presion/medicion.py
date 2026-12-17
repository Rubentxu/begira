#!/usr/bin/env python3
"""BEG-031 — Medición alternada control vs acompañada (DoD).

Condiciones sobre el mismo equipo y binario:
- control: `begira serve` sin `--pty` (sin pantalla ni avisos);
  el hijo imprime una línea cada 50 ms a un stdout descartado.
- acompanada: `begira serve --pty` con el mismo hijo; cada trozo
  paga la cola de presión y la evaluación local (pantalla+avisos).

Tras calentamiento se alternan las condiciones muestra a muestra
(control, acompanada, control, …): la latencia de interés es la
misma operación básica en ambas, `GET /status` por el socket Unix.
Se registran equipo, RSS y CPU del proceso supervisor, bytes de
respuesta y pérdidas declaradas (`/pressure` y `/evidence`).
El p95 de cada condición se compara contra el control y contra
los objetivos declarados (150 ms absolutos y 5 % de sobrecoste)
sin ocultar desviaciones: si el número supera un objetivo, el
informe lo dice tal cual.

Uso: python3 medicion.py --bin ../../target/debug/begira [--muestras 100] [--calentamiento 20] [--out medicion.json]
"""
import argparse
import json
import os
import platform
import socket
import subprocess
import sys
import time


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


def muestra(sock_path, target="/status"):
    t0 = time.perf_counter()
    data = http_raw(sock_path, target)
    return (time.perf_counter() - t0) * 1000.0, len(data)


def p95(vals):
    if not vals:
        return 0.0
    orden = sorted(vals)
    import math
    rank = math.ceil(0.95 * len(orden))
    return orden[max(1, min(rank, len(orden))) - 1]


def rss_kb(pid):
    with open(f"/proc/{pid}/status") as fh:
        for line in fh:
            if line.startswith("VmRSS:"):
                return int(line.split()[1])
    return 0


def cpu_ticks(pid):
    with open(f"/proc/{pid}/stat") as fh:
        campos = fh.read().rsplit(")", 1)[1].split()
    # utime y stime: campos 14 y 15 (índices 11 y 12 tras el paréntesis)
    return int(campos[11]) + int(campos[12])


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
        "hostname": platform.node(),
        "sistema": f"{platform.system()} {platform.release()} {platform.machine()}",
        "cpu": cpu,
        "cores": os.cpu_count(),
    }


def lanzar(bin_path, sock, pty):
    try:
        os.unlink(sock)
    except FileNotFoundError:
        pass
    cmd = [bin_path, "serve", "--socket", sock, "--retain-secs", "900"]
    if pty:
        cmd += ["--pty"]
    cmd += ["--", "/bin/sh", "-c", "while true; do echo marca; sleep 0.05; done"]
    proc = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    deadline = time.time() + 10
    while not os.path.exists(sock):
        if time.time() > deadline:
            raise SystemExit(f"el socket {sock} no apareció")
        time.sleep(0.01)
    return proc


def parar(sock, proc):
    try:
        s = socket.socket(socket.AF_UNIX)
        s.connect(sock)
        s.sendall(b"DELETE /revoke HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        s.recv(4096)
        s.close()
    except OSError:
        pass
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        proc.kill()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin", required=True)
    ap.add_argument("--muestras", type=int, default=100)
    ap.add_argument("--calentamiento", type=int, default=20)
    ap.add_argument("--out", default=None)
    args = ap.parse_args()

    ticks = os.sysconf("SC_CLK_TCK")
    sock_ctl = f"/tmp/beg031-med-ctl-{os.getpid()}.sock"
    sock_acc = f"/tmp/beg031-med-acc-{os.getpid()}.sock"
    ctl = lanzar(args.bin, sock_ctl, pty=False)
    acc = lanzar(args.bin, sock_acc, pty=True)
    try:
        # Calentamiento alternado (descartado) y línea base de CPU/RSS.
        for _ in range(args.calentamiento):
            muestra(sock_ctl)
            muestra(sock_acc)
        time.sleep(0.5)
        base_cpu_ctl, base_cpu_acc = cpu_ticks(ctl.pid), cpu_ticks(acc.pid)
        rss_ctl_ini, rss_acc_ini = rss_kb(ctl.pid), rss_kb(acc.pid)
        t0 = time.time()
        lat_ctl, lat_acc, bytes_ctl, bytes_acc = [], [], 0, 0
        for _ in range(args.muestras):
            ms, n = muestra(sock_ctl)
            lat_ctl.append(ms)
            bytes_ctl += n
            ms, n = muestra(sock_acc)
            lat_acc.append(ms)
            bytes_acc += n
        elapsed = time.time() - t0
        cpu_ctl = 100.0 * (cpu_ticks(ctl.pid) - base_cpu_ctl) / ticks / elapsed
        cpu_acc = 100.0 * (cpu_ticks(acc.pid) - base_cpu_acc) / ticks / elapsed
        presion = http_json(sock_acc, "/pressure")
        evidencia_ctl = http_json(sock_ctl, "/evidence")
        p_ctl, p_acc = p95(lat_ctl), p95(lat_acc)
        sobrecoste = (100.0 * (p_acc - p_ctl) / p_ctl) if p_ctl > 0 else 0.0
        resultado = {
            "equipo": equipo(),
            "binario": os.path.abspath(args.bin),
            "metodologia": {
                "calentamiento_por_condicion": args.calentamiento,
                "muestras_por_condicion": args.muestras,
                "alternancia": "control, acompanada, control, … (muestra a muestra)",
                "operacion": "GET /status por socket Unix (misma operación básica en ambas)",
                "hijo": "/bin/sh -c 'while true; do echo marca; sleep 0.05; done'",
                "p95": "percentil 95 por rango más cercano",
            },
            "control": {
                "p95_ms": p_ctl,
                "media_ms": sum(lat_ctl) / len(lat_ctl),
                "rss_kb_inicio": rss_ctl_ini, "rss_kb_fin": rss_kb(ctl.pid),
                "cpu_pct_aprox": cpu_ctl,
                "bytes_respuesta": bytes_ctl,
                "perdidas_evidencia": {
                    "dropped_facts": evidencia_ctl["dropped_facts"],
                    "dropped_bytes": evidencia_ctl["dropped_bytes"],
                    "dropped_marks": evidencia_ctl["dropped_marks"],
                },
            },
            "acompanada": {
                "p95_ms": p_acc,
                "media_ms": sum(lat_acc) / len(lat_acc),
                "rss_kb_inicio": rss_acc_ini, "rss_kb_fin": rss_kb(acc.pid),
                "cpu_pct_aprox": cpu_acc,
                "bytes_respuesta": bytes_acc,
                "resumen_presion": presion,
            },
            "comparacion": {
                "delta_p95_ms": p_acc - p_ctl,
                "sobrecoste_p95_pct": sobrecoste,
                "objetivo_absoluto_ms": 150.0,
                "objetivo_sobrecoste_pct": 5.0,
                "p95_acompanada_supera_150ms": p_acc > 150.0,
                "sobrecoste_supera_5pct": sobrecoste > 5.0,
            },
            "segundos_medicion": elapsed,
        }
        print(json.dumps(resultado["comparacion"], indent=2))
        print(f"p95 control={p_ctl:.3f} ms acompanada={p_acc:.3f} ms "
              f"delta={p_acc - p_ctl:+.3f} ms sobrecoste={sobrecoste:+.2f} %")
        print(f"RSS KB control={resultado['control']['rss_kb_fin']} acompanada={resultado['acompanada']['rss_kb_fin']} "
              f"CPU% control={cpu_ctl:.2f} acompanada={cpu_acc:.2f}")
        if args.out:
            with open(args.out, "w") as fh:
                json.dump(resultado, fh, indent=2)
                fh.write("\n")
            print(f"evidencia en {args.out}")
        return 0
    finally:
        parar(sock_ctl, ctl)
        parar(sock_acc, acc)


if __name__ == "__main__":
    sys.exit(main())
