#!/usr/bin/env python3
"""BEG-098 — Prevalidación única e inventario por perfil de la suite.

Arnés mínimo declarado (alcance BEG-098): comprueba una sola vez,
antes de lanzar `cargo test`, las capacidades de entorno que las
pruebas necesitan —socket temporal, PTY y dependencias (Rust
fijado, `Cargo.lock`, `/bin/sh` y el binario construido)— e informa
las que faltan como bloqueadas, con su causa, sin marcar éxito y
sin impedir las pruebas independientes, que no usan esa capacidad.

Uso:
  prevalidar.py [--bin target/debug/begira] [--out informe.json]
                [--simular-fallo socket,pty,dependencias]
      Sonda única. Sale 0 si todo está disponible y 2 si alguna
      capacidad está bloqueada (bloqueado no es éxito).

  prevalidar.py --inventario [--out inventario.json]
                [--simular-fallo socket,pty,dependencias]
      Registra `cargo test --locked -- --list` de ambos perfiles
      (distribución: por defecto con wasmtime; ligero:
      `--no-default-features`), con el total por binario/suite, el
      tiempo de cada listado y la diferencia exacta entre perfiles:
      las exclusivas de distribución son las que solo lista el
      completo. Clasifica cada prueba por entorno necesario
      recorriendo las fuentes (regla declarada abajo) y, si se pide
      simulación, lista las pruebas que quedarían bloqueadas por
      cada capacidad ausente y las independientes que seguirían.

Regla de clasificación por fuentes (declarada, aproximada por
fichero): un fichero de `tests/` o `src/` que contiene `"--pty"`,
`Pty::spawn`, `pty_driver` u `openpty` marca sus pruebas como
requirentes de PTY; uno que contiene `UnixListener`, `UnixStream`,
`test_socket` o un stub TCP local (`TcpListener`/`TcpStream`) las
marca como requirentes de socket temporal. Es
una sobreaproximación por fichero: puede marcar una prueba pura de
un fichero con entorno, pero nunca al revés en los patrones
actuales. Las pruebas sin ninguna marca son las «sin entorno».

`--simular-fallo` fuerza el bloqueo declarado de una capacidad
para verificar el camino bloqueado sin romper el entorno real.
Solo para pruebas.
"""
import argparse
import json
import os
import pty
import re
import socket
import subprocess
import sys
import tempfile
import time

RAIZ = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


def _registrar(caps, nombre, ok, causa=None, detalle=None):
    caps[nombre] = {"ok": ok, "causa": causa, "detalle": detalle}


def sonda_socket_temporal():
    d = tempfile.mkdtemp(prefix="beg098-pre-")
    ruta = os.path.join(d, "sonda.sock")
    srv = socket.socket(socket.AF_UNIX)
    try:
        srv.bind(ruta)
        srv.listen(1)
        cli = socket.socket(socket.AF_UNIX)
        cli.connect(ruta)
        cli.close()
    finally:
        srv.close()
        os.unlink(ruta)
    # Capacidad de escritura del temporal: una sonda de 8 MiB que
    # falla aquí (p. ej. ENOSPC) se informa bloqueada una vez, en
    # vez de que decenas de pruebas fallen al escribir su estado.
    try:
        with open(os.path.join(d, "sonda.bin"), "wb") as fh:
            fh.write(b"\0" * (8 * 1024 * 1024))
    except OSError as exc:
        raise OSError(f"sin capacidad de escritura temporal (sonda 8 MiB): {exc}") from exc
    finally:
        try:
            os.unlink(os.path.join(d, "sonda.bin"))
        except FileNotFoundError:
            pass
        os.rmdir(d)
    return ruta


def _version_rust():
    out = subprocess.run(["rustc", "--version"], capture_output=True, text=True, timeout=30)
    if out.returncode != 0:
        raise OSError(out.stderr.strip() or "rustc fallo")
    return out.stdout.strip()


def _canal_fijado():
    ruta = os.path.join(RAIZ, "rust-toolchain.toml")
    with open(ruta) as fh:
        m = re.search(r'channel\s*=\s*"([^"]+)"', fh.read())
    return m.group(1) if m else None


def prevalidar(bin_path, simular=()):
    caps = {}
    if "socket" in simular:
        _registrar(caps, "socket_temporal", False, "fallo simulado (--simular-fallo)")
    else:
        try:
            _registrar(caps, "socket_temporal", True, None,
                       {"ruta_sonda": sonda_socket_temporal()})
        except OSError as exc:
            _registrar(caps, "socket_temporal", False, f"socket temporal: {exc}")

    if "pty" in simular:
        _registrar(caps, "pty", False, "fallo simulado (--simular-fallo)")
    else:
        try:
            master, slave = pty.openpty()
            nombre = os.ttyname(slave)
            os.close(slave)
            os.close(master)
            _registrar(caps, "pty", True, None, {"terminal": nombre})
        except OSError as exc:
            _registrar(caps, "pty", False, f"pty.openpty: {exc}")

    if "dependencias" in simular:
        _registrar(caps, "dependencias", False, "fallo simulado (--simular-fallo)")
    else:
        detalle = {}
        faltan = []
        canal = _canal_fijado()
        detalle["canal_fijado"] = canal
        try:
            detalle["rustc"] = _version_rust()
            if canal and not detalle["rustc"].split()[1].startswith(canal):
                faltan.append(f"rustc {detalle['rustc']} != fijado {canal}")
        except (OSError, IndexError, subprocess.TimeoutExpired) as exc:
            faltan.append(f"rustc no disponible: {exc}")
        candado = os.path.join(RAIZ, "Cargo.lock")
        detalle["cargo_lock"] = candado if os.path.isfile(candado) else None
        if detalle["cargo_lock"] is None:
            faltan.append("Cargo.lock ausente (debe estar versionado)")
        if not os.access("/bin/sh", os.X_OK):
            faltan.append("/bin/sh no ejecutable")
        detalle["binario"] = bin_path
        if not (os.path.isfile(bin_path) and os.access(bin_path, os.X_OK)):
            faltan.append(f"binario no construido o no ejecutable: {bin_path} "
                          "(compilar antes con cargo build --locked)")
        _registrar(caps, "dependencias", not faltan,
                   "; ".join(faltan) if faltan else None, detalle)
    return {"capacidades": caps, "ok": all(c["ok"] for c in caps.values())}


def imprimir(informe):
    for nombre, cap in sorted(informe["capacidades"].items()):
        if cap["ok"]:
            print(f"OK {nombre}")
        else:
            print(f"BLOQUEADO {nombre}: {cap['causa']}")
    bloqueadas = [n for n, c in informe["capacidades"].items() if not c["ok"]]
    print("estado=" + ("ok" if informe["ok"] else f"bloqueado ({', '.join(sorted(bloqueadas))})"))


def listar_perfil(extra_args):
    """`cargo test --locked <extra> -- --list` con tiempos y conteos."""
    t0 = time.perf_counter()
    out = subprocess.run(
        ["cargo", "test", "--locked", *extra_args, "--", "--list"],
        cwd=RAIZ, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    segundos = time.perf_counter() - t0
    if out.returncode != 0:
        return {"ok": False, "segundos": segundos,
                "error": (out.stdout.strip().splitlines() or ["cargo test --list fallo"])[-1],
                "stdout_tail": out.stdout.strip().splitlines()[-5:]}, {}
    binarios = {}
    actual = None
    for linea in out.stdout.splitlines():
        m = re.search(r"Running\s+(unittests\s+\S+|tests/\S+)", linea)
        if m:
            actual = m.group(1)
            binarios[actual] = []
            continue
        m = re.match(r"^(.+): (test|benchmark)$", linea)
        if m and actual is not None:
            binarios[actual].append(m.group(1))
    return {"ok": True, "segundos": segundos,
            "total": sum(len(v) for v in binarios.values()),
            "por_binario": {k: len(v) for k, v in binarios.items()}}, binarios


def _marcas_fichero(ruta):
    with open(ruta, encoding="utf-8", errors="ignore") as fh:
        texto = fh.read()
    usa_pty = ('"--pty"' in texto or "Pty::spawn" in texto
               or "pty_driver" in texto or "openpty" in texto)
    usa_socket = ("UnixListener" in texto or "UnixStream" in texto
                  or "test_socket" in texto or "TcpListener" in texto
                  or "TcpStream" in texto)
    return usa_pty, usa_socket


def clasificar(binarios):
    """Aplica la regla declarada por fichero a los nombres listados."""
    pty_n, sock_n, sin_n = [], [], []
    marcas_tests = {}
    for nombre in sorted(os.listdir(os.path.join(RAIZ, "tests"))):
        if nombre.endswith(".rs"):
            marcas_tests[nombre] = _marcas_fichero(os.path.join(RAIZ, "tests", nombre))
    marcas_src = {}
    for nombre in sorted(os.listdir(os.path.join(RAIZ, "src"))):
        if nombre.endswith(".rs"):
            marcas_src[nombre[:-3]] = _marcas_fichero(os.path.join(RAIZ, "src", nombre))
    for binario, nombres in binarios.items():
        for nombre_prueba in nombres:
            clave = nombre_prueba if binario.startswith("unittests") else f"{binario}::{nombre_prueba}"
            segmentos = nombre_prueba.split("::")
            if binario.startswith("unittests"):
                usa_pty = any(marcas_src.get(seg, (False, False))[0] for seg in segmentos[:-1])
                usa_sock = any(marcas_src.get(seg, (False, False))[1] for seg in segmentos[:-1])
                if not usa_pty and not usa_sock:
                    # Módulos anidados: último segmento de módulo conocido.
                    usa_pty, usa_sock = marcas_src.get(segmentos[0], (False, False)) if len(segmentos) > 1 else (False, False)
            else:
                fichero = os.path.basename(binario)
                usa_pty, usa_sock = marcas_tests.get(fichero, (False, False))
            if usa_pty:
                pty_n.append(clave)
            if usa_sock:
                sock_n.append(clave)
            if not usa_pty and not usa_sock:
                sin_n.append(clave)
    return {"requiere_pty": sorted(pty_n), "requiere_socket": sorted(sock_n),
            "sin_entorno": sorted(sin_n)}


def inventario(simular=()):
    completo, bin_comp = listar_perfil([])
    ligero, bin_lig = listar_perfil(["--no-default-features"])
    if not (completo["ok"] and ligero["ok"]):
        return {"estado": "error", "completo": completo, "ligero": ligero}, 1

    def claves(binarios):
        s = set()
        for b, nombres in binarios.items():
            for n in nombres:
                s.add(n if b.startswith("unittests") else f"{b}::{n}")
        return s

    solo_comp = sorted(claves(bin_comp) - claves(bin_lig))
    solo_lig = sorted(claves(bin_lig) - claves(bin_comp))
    clas = clasificar(bin_comp)
    todas = sorted(claves(bin_comp))
    informe = {
        "estado": "ok",
        "rustc": _version_rust(),
        "canal_fijado": _canal_fijado(),
        "perfiles": {"distribucion": completo, "ligero": ligero},
        "exclusivo_distribucion": solo_comp,
        "exclusivo_ligero": solo_lig,
        "clasificacion_por_entorno": clas,
        "total_clasificado": len(todas),
    }
    if simular:
        bloqueadas = set()
        por_cap = {}
        if "socket" in simular:
            por_cap["socket"] = clas["requiere_socket"]
            bloqueadas.update(clas["requiere_socket"])
        if "pty" in simular:
            por_cap["pty"] = clas["requiere_pty"]
            bloqueadas.update(clas["requiere_pty"])
        if "dependencias" in simular:
            por_cap["dependencias"] = todas
            bloqueadas.update(todas)
        informe["simulacion"] = {
            "capacidades_ausentes": sorted(simular),
            "bloqueadas_por_capacidad": por_cap,
            "bloqueadas": sorted(bloqueadas),
            "independientes_que_corren": sorted(set(todas) - bloqueadas),
        }
    return informe, 0


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--bin", default=os.path.join(RAIZ, "target", "debug", "begira"))
    ap.add_argument("--out", default=None)
    ap.add_argument("--inventario", action="store_true")
    ap.add_argument("--simular-fallo", default=None,
                    help="solo pruebas: lista por comas de socket,pty,dependencias")
    args = ap.parse_args()
    simular = set()
    if args.simular_fallo:
        simular = {s.strip() for s in args.simular_fallo.split(",") if s.strip()}
        invalidas = simular - {"socket", "pty", "dependencias"}
        if invalidas:
            ap.error(f"--simular-fallo desconocido: {sorted(invalidas)}")
    if args.inventario:
        informe, codigo = inventario(simular)
        for nombre in ("distribucion", "ligero"):
            p = informe.get("perfiles", {}).get(nombre, {})
            if p.get("ok"):
                print(f"{nombre}: {p['total']} pruebas en {p['segundos']:.2f} s (--list)")
            else:
                print(f"{nombre}: ERROR {p.get('error')}")
        if codigo == 0:
            print(f"exclusivo_distribucion={len(informe['exclusivo_distribucion'])} "
                  f"exclusivo_ligero={len(informe['exclusivo_ligero'])}")
            c = informe["clasificacion_por_entorno"]
            print(f"clasificacion: requiere_pty={len(c['requiere_pty'])} "
                  f"requiere_socket={len(c['requiere_socket'])} sin_entorno={len(c['sin_entorno'])}")
            if "simulacion" in informe:
                s = informe["simulacion"]
                print(f"simulacion {s['capacidades_ausentes']}: "
                      f"bloqueadas={len(s['bloqueadas'])} "
                      f"independientes={len(s['independientes_que_corren'])}")
        if args.out:
            with open(args.out, "w") as fh:
                json.dump(informe, fh, indent=2)
                fh.write("\n")
            print(f"evidencia en {args.out}")
        return codigo
    informe = prevalidar(args.bin, simular)
    imprimir(informe)
    if args.out:
        with open(args.out, "w") as fh:
            json.dump(informe, fh, indent=2)
            fh.write("\n")
        print(f"evidencia en {args.out}")
    return 0 if informe["ok"] else 2


if __name__ == "__main__":
    sys.exit(main())
