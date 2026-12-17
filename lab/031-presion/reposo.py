#!/usr/bin/env python3
"""BEG-031 — Reposo real: cinco minutos sin llamadas al modelo.

Levanta `begira serve --pty` con un hijo dormido (sin salida),
lee el resumen `/pressure` al inicio y al cabo de `--segundos`
(300 por defecto: la corrida real del AC#3), y compara: llamadas
al modelo, entregas de la cola, despertares del tick de silencio
(bloqueante: debe quedarse igual) y del sondeo de aceptación
(temporizador propio declarado: crece a 40/s, coste medido aquí).

El test automatizado `reposo_cero_modelo_y_cero_entregas`
(tests/pressure_beg031.rs) ejercita los mismos bloqueos sin
temporizador durante una fracción de segundo; esta corrida es la
evidencia temporal real, sin reloj acelerado ni equivalencias.

Uso: python3 reposo.py --bin ../../target/debug/begira [--segundos 300] [--out reposo.json]
"""
import argparse
import json
import os
import platform
import socket
import subprocess
import sys
import time


def http(sock_path, method, target):
    s = socket.socket(socket.AF_UNIX)
    s.connect(sock_path)
    s.sendall(f"{method} {target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n".encode())
    data = b""
    while True:
        chunk = s.recv(65536)
        if not chunk:
            break
        data += chunk
    s.close()
    body = data.decode().split("\r\n\r\n", 1)[1]
    return json.loads(body)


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


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin", required=True)
    ap.add_argument("--segundos", type=float, default=300.0)
    ap.add_argument("--out", default=None)
    args = ap.parse_args()

    sock = f"/tmp/beg031-reposo-{os.getpid()}.sock"
    try:
        os.unlink(sock)
    except FileNotFoundError:
        pass
    serve = subprocess.Popen(
        [args.bin, "serve", "--socket", sock, "--retain-secs", "900",
         "--pty", "--", "/bin/sh", "-c", "sleep 900"],
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    try:
        deadline = time.time() + 10
        while not os.path.exists(sock):
            if time.time() > deadline:
                raise SystemExit("el socket no apareció")
            time.sleep(0.025)
        t0 = time.time()
        antes = http(sock, "GET", "/pressure")
        print(f"[{time.strftime('%H:%M:%S')}] resumen inicial tomado; reposo de {args.segundos:.0f} s…", flush=True)
        time.sleep(args.segundos)
        despues = http(sock, "GET", "/pressure")
        t1 = time.time()
        print(f"[{time.strftime('%H:%M:%S')}] resumen final tomado", flush=True)

        def tick_wakes(resumen, nombre):
            return next(t["wakes"] for t in resumen["tickers"] if t["name"] == nombre)

        veredicto = {
            "equipo": equipo(),
            "binario": os.path.abspath(args.bin),
            "segundos_reposo": args.segundos,
            "intervalo": {"inicio": time.strftime("%Y-%m-%dT%H:%M:%S", time.localtime(t0)),
                          "fin": time.strftime("%Y-%m-%dT%H:%M:%S", time.localtime(t1))},
            "antes": antes,
            "despues": despues,
            "comparacion": {
                "modelo_antes": antes["pressure"]["model"]["count"],
                "modelo_despues": despues["pressure"]["model"]["count"],
                "entregadas_antes": antes["pressure"]["queue"]["delivered"],
                "entregadas_despues": despues["pressure"]["queue"]["delivered"],
                "tick_silencio_antes": tick_wakes(antes, "notice-silence"),
                "tick_silencio_despues": tick_wakes(despues, "notice-silence"),
                "sondeo_aceptacion_antes": tick_wakes(antes, "accept-loop"),
                "sondeo_aceptacion_despues": tick_wakes(despues, "accept-loop"),
            },
        }
        c = veredicto["comparacion"]
        veredicto["cero_modelo"] = c["modelo_antes"] == 0 and c["modelo_despues"] == 0
        veredicto["sin_entregas_en_reposo"] = c["entregadas_antes"] == c["entregadas_despues"]
        veredicto["tick_silencio_sin_despertares"] = c["tick_silencio_antes"] == c["tick_silencio_despues"]
        print(json.dumps(veredicto["comparacion"], indent=2))
        print(f"cero_modelo={veredicto['cero_modelo']} sin_entregas={veredicto['sin_entregas_en_reposo']} "
              f"tick_sin_despertares={veredicto['tick_silencio_sin_despertares']}")
        if args.out:
            with open(args.out, "w") as fh:
                json.dump(veredicto, fh, indent=2)
                fh.write("\n")
            print(f"evidencia en {args.out}")
        ok = veredicto["cero_modelo"] and veredicto["sin_entregas_en_reposo"] and veredicto["tick_silencio_sin_despertares"]
        return 0 if ok else 1
    finally:
        try:
            http(sock, "DELETE", "/revoke")
        except Exception:
            pass
        try:
            serve.wait(timeout=5)
        except subprocess.TimeoutExpired:
            serve.kill()


if __name__ == "__main__":
    sys.exit(main())
