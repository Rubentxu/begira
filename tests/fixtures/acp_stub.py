#!/usr/bin/env python3
"""Agente ACP v1 stub para BEG-023 (DoD), proceso separado del cliente.

Habla JSON-RPC 2.0 por líneas según el esquema público ACP v1
(agentclientprotocol.com/protocol/v1/): initialize -> session/new ->
session/prompt, con session/update, session/request_permission y
session/cancel. Argumentos `clave=valor`:

  protocol     protocolVersion a responder en initialize (defecto 1)
  name, version  agentInfo a declarar
  mode         explain|cancel|late_cancel|ignore_cancel|fs_probe|die_on_cancel|hang (defecto explain)
  gpid_log     ruta donde `hang` anota el pid de su proceso nieto vivo
  external     lista separada por comas para _meta.begira.externalCapabilities
  external_raw JSON literal para _meta.begira.externalCapabilities (matriz
               BEG-085: declaraciones inválidas, p. ej. [123,null] o "terminal")
  external_empty 1 declara _meta.begira.externalCapabilities = [] (explícito vacío)
  strict_guarantee 1 declara _meta."begira.strictObserverGuarantee": true
  mcp_context  1 declara _meta."begira.mcpContext": true
  log          ruta a la que anotar métodos y hechos observados

Log (una línea por hecho):
  <method>                          cada método recibido
  session_new_mcpServers=<json>     mcpServers exactos de session/new
  permission_outcome=<o> option=<id|->   respuesta a request_permission
  fs_response_error=<code|result>   respuesta a su fs/read_text_file
"""

import json
import subprocess
import sys
import time

ARGS = {}
for a in sys.argv[1:]:
    if "=" in a:
        k, v = a.split("=", 1)
        ARGS[k] = v

PROTOCOL = int(ARGS.get("protocol", "1"))
NAME = ARGS.get("name", "stub-agent")
VERSION = ARGS.get("version", "1.0")
MODE = ARGS.get("mode", "explain")
EXTERNAL = [e for e in ARGS.get("external", "").split(",") if e]
EXTERNAL_RAW = ARGS.get("external_raw", "")
EXTERNAL_EMPTY = ARGS.get("external_empty", "0") == "1"
STRICT_GUARANTEE = ARGS.get("strict_guarantee", "0") == "1"
MCP_CONTEXT = ARGS.get("mcp_context", "0") == "1"
LOG = ARGS.get("log", "")
GPID_LOG = ARGS.get("gpid_log", "")
SESSION_ID = "sess-stub-1"


def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()


def log(line):
    if not LOG:
        return
    with open(LOG, "a") as fh:
        fh.write(line + "\n")


def read_req():
    line = sys.stdin.readline()
    if not line:
        return None
    line = line.strip()
    if not line:
        return read_req()
    try:
        req = json.loads(line)
    except Exception:
        log("<unparseable>")
        return read_req()
    method = req.get("method")
    if method:
        log(method)
    return req


def update(update_obj):
    send({
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {"sessionId": SESSION_ID, "update": update_obj},
    })


def prompt_response(rid, stop_reason):
    send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": stop_reason}})


def run_explain(rid):
    update({
        "sessionUpdate": "agent_message_chunk",
        "messageId": "msg-1",
        "content": {"type": "text", "text": "Explico: el fallo viene de la sonda."},
    })
    update({
        "sessionUpdate": "tool_call",
        "toolCallId": "call_1",
        "title": "Ejecutar la prueba",
        "kind": "execute",
        "status": "pending",
    })
    send({
        "jsonrpc": "2.0",
        "id": 9001,
        "method": "session/request_permission",
        "params": {
            "sessionId": SESSION_ID,
            "toolCall": {
                "toolCallId": "call_1",
                "title": "Ejecutar la prueba",
                "kind": "execute",
                "status": "pending",
            },
            "options": [
                {"optionId": "allow-1", "kind": "allow_once", "name": "Permitir una vez"},
                {"optionId": "always-1", "kind": "allow_always", "name": "Permitir siempre"},
                {"optionId": "reject-1", "kind": "reject_once", "name": "Rechazar una vez"},
            ],
        },
    })
    # Espera la decisión del cliente sin ejecutar nada por nosotros.
    while True:
        resp = read_req()
        if resp is None:
            return
        if "method" in resp:
            continue
        outcome = (resp.get("result") or {}).get("outcome") or {}
        log("permission_outcome=%s option=%s" % (
            outcome.get("outcome", "?"), outcome.get("optionId", "-")))
        if outcome.get("outcome") == "selected" and outcome.get("optionId") == "allow-1":
            update({
                "sessionUpdate": "tool_call_update",
                "toolCallId": "call_1",
                "status": "completed",
                "content": [{"type": "text", "text": "salida de la prueba"}],
            })
            update({
                "sessionUpdate": "agent_message_chunk",
                "messageId": "msg-2",
                "content": {"type": "text", "text": "Con permiso, la prueba pasó."},
            })
        else:
            update({
                "sessionUpdate": "agent_message_chunk",
                "messageId": "msg-2",
                "content": {"type": "text", "text": "Sin permiso no ejecuto la acción."},
            })
        break
    prompt_response(rid, "end_turn")


def run_cancel(rid):
    update({
        "sessionUpdate": "agent_message_chunk",
        "messageId": "msg-1",
        "content": {"type": "text", "text": "Trabajando en la explicación…"},
    })
    # Bloquea hasta que llegue la notificación session/cancel.
    while True:
        req = read_req()
        if req is None:
            return
        if req.get("method") == "session/cancel":
            break
    prompt_response(rid, "cancelled")


def run_late_cancel(rid):
    # BEG-060: tras recibir session/cancel, el agente sigue emitiendo
    # actualizaciones (propuesta tardía, resultado tardío y una petición
    # de permiso tardía) antes de responder cancelled al prompt. El
    # cliente no debe presentar lo tardío como vigente ni reanudar.
    update({
        "sessionUpdate": "agent_message_chunk",
        "messageId": "msg-1",
        "content": {"type": "text", "text": "Trabajando antes de cancelar…"},
    })
    while True:
        req = read_req()
        if req is None:
            return
        if req.get("method") == "session/cancel":
            break
    log("cancel_seen")
    update({
        "sessionUpdate": "agent_message_chunk",
        "messageId": "msg-late",
        "content": {"type": "text", "text": "PROPUESTA TARDÍA TRAS CANCELAR"},
    })
    update({
        "sessionUpdate": "tool_call_update",
        "toolCallId": "call_late",
        "status": "completed",
        "content": [{"type": "text", "text": "RESULTADO TARDÍO TRAS CANCELAR"}],
    })
    send({
        "jsonrpc": "2.0",
        "id": 9002,
        "method": "session/request_permission",
        "params": {
            "sessionId": SESSION_ID,
            "toolCall": {
                "toolCallId": "call_late",
                "title": "Acción tardía",
                "kind": "execute",
                "status": "pending",
            },
            "options": [
                {"optionId": "allow-1", "kind": "allow_once", "name": "Permitir una vez"},
                {"optionId": "reject-1", "kind": "reject_once", "name": "Rechazar una vez"},
            ],
        },
    })
    while True:
        resp = read_req()
        if resp is None:
            return
        if "method" in resp:
            continue
        outcome = (resp.get("result") or {}).get("outcome") or {}
        log("late_permission_outcome=%s" % outcome.get("outcome", "?"))
        break
    prompt_response(rid, "cancelled")


def run_ignore_cancel(rid):
    # BEG-060: el agente ignora session/cancel y termina el turno con
    # normalidad (end_turn): la cancelación queda solicitada, no
    # confirmada, y así debe distinguirse.
    update({
        "sessionUpdate": "agent_message_chunk",
        "messageId": "msg-1",
        "content": {"type": "text", "text": "Trabajando antes de cancelar…"},
    })
    while True:
        req = read_req()
        if req is None:
            return
        if req.get("method") == "session/cancel":
            break
    log("cancel_seen")
    update({
        "sessionUpdate": "agent_message_chunk",
        "messageId": "msg-2",
        "content": {"type": "text", "text": "Termino pese a la cancelación."},
    })
    prompt_response(rid, "end_turn")


def run_die_on_cancel(rid):
    # BEG-080: al recibir session/cancel el agente muere sin acusar
    # (EOF sin respuesta al prompt). La intención de cancelar de la
    # persona debe sobrevivir a ese EOF y quedar como solicitada no
    # confirmada e incierta, no como abandono espontáneo.
    update({
        "sessionUpdate": "agent_message_chunk",
        "messageId": "msg-1",
        "content": {"type": "text", "text": "Trabajando en la explicación…"},
    })
    while True:
        req = read_req()
        if req is None:
            return
        if req.get("method") == "session/cancel":
            break
    log("cancel_seen")
    sys.exit(0)


def run_hang(rid):
    # BEG-080 AC3: el agente nunca responde al prompt, ni siquiera
    # tras session/cancel, y deja un proceso nieto vivo en su grupo.
    # El cliente debe terminar dentro de plazo, sin dejar al nieto
    # pendiente, y declarar el desenlace incierto.
    update({
        "sessionUpdate": "agent_message_chunk",
        "messageId": "msg-1",
        "content": {"type": "text", "text": "Trabajando en la explicación…"},
    })
    while True:
        req = read_req()
        if req is None:
            return
        if req.get("method") == "session/cancel":
            break
    log("cancel_seen")
    grandchild = subprocess.Popen(["sleep", "15"])
    if GPID_LOG:
        with open(GPID_LOG, "w") as fh:
            fh.write(str(grandchild.pid))
    log("grandchild_pid=%d" % grandchild.pid)
    while True:
        time.sleep(60)


def run_fs_probe(rid):
    # Pide un fichero al cliente pese a que este no anunció fs: el
    # cliente Begira debe negarlo (-32601) sin leer nada.
    send({
        "jsonrpc": "2.0",
        "id": 9100,
        "method": "fs/read_text_file",
        "params": {"sessionId": SESSION_ID, "path": "/etc/hostname"},
    })
    while True:
        resp = read_req()
        if resp is None:
            return
        if "method" in resp:
            continue
        if "error" in resp:
            log("fs_response_error=%s" % resp["error"].get("code"))
        else:
            log("fs_response_error=result")
        break
    update({
        "sessionUpdate": "agent_message_chunk",
        "messageId": "msg-1",
        "content": {"type": "text", "text": "Sigo sin el fichero."},
    })
    prompt_response(rid, "end_turn")


def main():
    while True:
        req = read_req()
        if req is None:
            return
        method = req.get("method")
        rid = req.get("id")
        if method == "initialize":
            meta = {}
            if MCP_CONTEXT:
                meta["begira.mcpContext"] = True
            if EXTERNAL_RAW:
                try:
                    meta["begira.externalCapabilities"] = json.loads(EXTERNAL_RAW)
                except Exception:
                    meta["begira.externalCapabilities"] = EXTERNAL_RAW
            elif EXTERNAL:
                meta["begira.externalCapabilities"] = EXTERNAL
            elif EXTERNAL_EMPTY:
                meta["begira.externalCapabilities"] = []
            if STRICT_GUARANTEE:
                meta["begira.strictObserverGuarantee"] = True
            caps = {
                "loadSession": False,
                "promptCapabilities": {
                    "image": False, "audio": False, "embeddedContext": False,
                },
                "mcpCapabilities": {"http": False, "sse": False},
            }
            if meta:
                caps["_meta"] = meta
            send({
                "jsonrpc": "2.0",
                "id": rid,
                "result": {
                    "protocolVersion": PROTOCOL,
                    "agentCapabilities": caps,
                    "agentInfo": {"name": NAME, "version": VERSION},
                    "authMethods": [],
                },
            })
        elif method == "session/new":
            servers = req.get("params", {}).get("mcpServers")
            log("session_new_mcpServers=" + json.dumps(servers))
            send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": SESSION_ID}})
        elif method == "session/prompt":
            if MODE == "late_cancel":
                run_late_cancel(rid)
            elif MODE == "ignore_cancel":
                run_ignore_cancel(rid)
            elif MODE == "die_on_cancel":
                run_die_on_cancel(rid)
            elif MODE == "hang":
                run_hang(rid)
            elif MODE == "cancel":
                run_cancel(rid)
            elif MODE == "fs_probe":
                run_fs_probe(rid)
            else:
                run_explain(rid)
        elif method == "session/cancel":
            continue
        elif rid is not None:
            send({
                "jsonrpc": "2.0",
                "id": rid,
                "error": {"code": -32601, "message": "method not found"},
            })


if __name__ == "__main__":
    main()
