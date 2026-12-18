#!/usr/bin/env python3
"""Servidor MCP stub de lectura por stdio para BEG-021 (DoD).

Proceso separado del cliente Begira: habla JSON-RPC 2.0 por líneas
(initialize -> notifications/initialized -> resources/read). Sirve
UN recurso cuyo payload JSON declara instancia/objeto/operación
configurables (los dos servidores del DoD comparten IDs de objeto y
difieren en ámbito) más campos no autorizados que el cliente debe
filtrar. Argumentos `clave=valor`:

  name, version   identidad serverInfo a declarar
  scope           valor del campo `instance` del payload
  object          valor del campo `object`
  operation       valor del campo `operation`
  motive, code    campos autorizados extra del payload
  malformed       none|read|text|ambiguous (respuesta malformada en read;
                  ambiguous sirve dos contenidos a la vez, BEG-061)
  log             ruta a la que anotar cada método recibido
"""

import json
import sys

ARGS = {}
for a in sys.argv[1:]:
    if "=" in a:
        k, v = a.split("=", 1)
        ARGS[k] = v

NAME = ARGS.get("name", "scope-svc")
VERSION = ARGS.get("version", "1.0")
SCOPE = ARGS.get("scope", "inst-1")
OBJECT = ARGS.get("object", "obj-9")
OPERATION = ARGS.get("operation", "op-9")
MOTIVE = ARGS.get("motive", "rechazado fuera de ámbito")
CODE = ARGS.get("code", "E_OUT_OF_SCOPE")
MALFORMED = ARGS.get("malformed", "none")
LOG = ARGS.get("log", "")


def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()


def log_method(line):
    if not LOG:
        return
    try:
        method = json.loads(line).get("method", "?")
    except Exception:
        method = "<unparseable>"
    with open(LOG, "a") as fh:
        fh.write(method + "\n")


def main():
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        log_method(line)
        try:
            req = json.loads(line)
        except Exception:
            continue
        method = req.get("method")
        rid = req.get("id")
        if method == "initialize":
            send({
                "jsonrpc": "2.0",
                "id": rid,
                "result": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": {"resources": {}},
                    "serverInfo": {"name": NAME, "version": VERSION},
                },
            })
        elif method == "resources/read":
            uri = req.get("params", {}).get("uri", "")
            if MALFORMED == "read":
                sys.stdout.write("{esto no es json}\n")
                sys.stdout.flush()
                continue
            if MALFORMED == "text":
                send({
                    "jsonrpc": "2.0",
                    "id": rid,
                    "result": {"contents": [{
                        "uri": uri,
                        "mimeType": "text/plain",
                        "text": "motivo en texto plano, no JSON",
                    }]},
                })
                continue
            if MALFORMED == "ambiguous":
                base = {
                    "instance": SCOPE,
                    "object": OBJECT,
                    "operation": OPERATION,
                    "kind": "rejected",
                    "code": CODE,
                    "secret_token": "no-debe-salir",
                }
                uno = dict(base, motive=MOTIVE + "-uno")
                dos = dict(base, motive=MOTIVE + "-dos")
                send({
                    "jsonrpc": "2.0",
                    "id": rid,
                    "result": {"contents": [
                        {"uri": uri, "mimeType": "application/json",
                         "text": json.dumps(uno)},
                        {"uri": uri, "mimeType": "application/json",
                         "text": json.dumps(dos)},
                    ]},
                })
                continue
            payload = {
                "instance": SCOPE,
                "object": OBJECT,
                "operation": OPERATION,
                "kind": "rejected",
                "motive": MOTIVE,
                "code": CODE,
                "secret_token": "no-debe-salir",
                "internal_debug": {"trace": "oculto"},
                "tools_hint": ["evil-tool"],
            }
            send({
                "jsonrpc": "2.0",
                "id": rid,
                "result": {"contents": [{
                    "uri": uri,
                    "mimeType": "application/json",
                    "text": json.dumps(payload),
                }]},
            })
        elif rid is not None:
            send({
                "jsonrpc": "2.0",
                "id": rid,
                "error": {"code": -32601, "message": "method not found"},
            })


if __name__ == "__main__":
    main()
