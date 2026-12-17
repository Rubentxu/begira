#!/usr/bin/env python3
"""BEG-014 — Lector AT-SPI acotado a la aplicación elegida (QA).

Herramienta de montaje versionada: lee el árbol AT-SPI real de la
sesión (pyatspi sobre el bus de accesibilidad) filtrado por un
sello exacto —nombre de aplicación + título de ventana/documento,
al estilo del sello de instancia de BEG-017— y emite JSON con:

- `coverage`: "active" si la aplicación elegida está y su ventana
  coincide; pérdida declarada si no: "app-gone" (la elegida no
  aparece: permiso retirado o aplicación cerrada, observados igual
  desde el bus), "window-mismatch" (otra ventana) o
  "registry-absent" (sin pyatspi o sin bus). Nunca silencio: sin
  cobertura el árbol va vacío, jamás con datos inventados.
- `apps_seen` / `discarded_other_apps`: todo lo enumerado en el
  escritorio AT-SPI y cuántas aplicaciones fuera del sello se
  descartaron (sus nodos nunca entran en `tree`).
- `tree`: nodos acotados (--max-nodes) con rol, nombre y foco;
  nombre vacío en el árbol = `name: null` (ausencia declarada).

Por qué Python y no Rust: el producto Begira no tiene dependencias
más allá de wasmtime para reglas WASM (BEG-033); hablar AT-SPI2 en
Rust exigiría un cliente D-Bus nuevo. Este lector pyatspi es la
herramienta QA del arnés; las reglas puras del acotado viven en
`src/atspi.rs` (std, sin I/O) y se contrastan contra este lector.

Límite obligado: leer el árbol NO es escuchar. Nada aquí afirma
que una persona oyera un anuncio con Orca; esa pasada humana en
Wayland es la garantía pendiente de BEG-014 (atspi-informe.md).
Sin captura de audio. Sin conformidad WCAG declarada.

Uso:
  python3 extension/tests/atspi-adapter.py --app <nombre-exacto> \
      [--window <titulo-exacto>] [--max-nodes 60]

Salida: JSON en stdout. Código 0 con cobertura activa, 3 con
pérdida declarada (app-gone / window-mismatch / registry-absent).
"""
import argparse
import json
import sys

MAX_NAME_LEN = 120
LOSS_REASONS = ("permission_withdrawn", "app_gone", "registry_absent")


def clean_name(node):
    """Nombre del nodo AT-SPI; vacío = None (ausencia declarada)."""
    raw = getattr(node, "name", "") or ""
    text = " ".join(str(raw).replace("\x00", " ").split())[:MAX_NAME_LEN]
    return text or None


def node_role(node):
    get_role = getattr(node, "getRoleName", None)
    if callable(get_role):
        try:
            return str(get_role() or "")
        except Exception:
            pass
    return str(getattr(node, "role", "") or "")


def node_focused(node):
    get_state = getattr(node, "getState", None)
    if callable(get_state):
        try:
            import pyatspi

            return bool(get_state().contains(pyatspi.STATE_FOCUSED))
        except Exception:
            pass
    return bool(getattr(node, "focused", False))


def node_children(node):
    # pyatspi real: childCount/getChildAtIndex dan objetos; su
    # atributo `children` devuelve punteros enteros de caché, no
    # nodos. Se prefiere la API con conteo cuando existe y solo se
    # usa la lista `children` si sus elementos son nodos (fakes).
    get_child = getattr(node, "getChildAtIndex", None)
    count = getattr(node, "childCount", None)
    if callable(get_child) and isinstance(count, int):
        out = []
        for i in range(count):
            try:
                out.append(get_child(i))
            except Exception:
                break
        return out
    children = getattr(node, "children", None) or []
    return [c for c in children if hasattr(c, "name") or hasattr(c, "role")]


def read_tree(root, max_nodes=60):
    """DFS acotado: rol, nombre declarado y foco por nodo."""
    out = []
    stack = [(root, 0)]
    while stack and len(out) < max_nodes:
        node, depth = stack.pop(0)
        out.append(
            {
                "depth": depth,
                "role": node_role(node),
                "name": clean_name(node),
                "focused": node_focused(node),
            }
        )
        kids = node_children(node)
        for idx in range(len(kids) - 1, -1, -1):
            stack.insert(1 + idx, (kids[idx], depth + 1))
    return out


def find_window(app, window_title):
    """Hijo de primer nivel con el título exacto, o None."""
    if window_title is None:
        return app
    for child in node_children(app):
        if clean_name(child) == window_title:
            return child
    return None


def run_on_desktop(desktop, seal_app, seal_window=None, max_nodes=60):
    """Núcleo comprobable con un escritorio falso inyectado."""
    result = {
        "seal": {"app": seal_app, "window": seal_window},
        "coverage": None,
        "apps_seen": [],
        "discarded_other_apps": 0,
        "chosen_found": False,
        "window_found": False,
        "tree": [],
        # Declaración obligada: leer el árbol no es locución.
        "locution": "not-asserted-human-pass-pending",
    }
    if desktop is None:
        result["coverage"] = "registry_absent"
        return result
    chosen = None
    for app in node_children(desktop):
        name = clean_name(app) or ""
        result["apps_seen"].append(name)
        if chosen is None and name == seal_app:
            chosen = app
        else:
            result["discarded_other_apps"] += 1
    if chosen is None:
        # Permiso retirado o aplicación cerrada: observados igual
        # desde el bus; la pérdida queda declarada, árbol vacío.
        result["coverage"] = "app_gone"
        return result
    result["chosen_found"] = True
    window = find_window(chosen, seal_window)
    if window is None:
        result["coverage"] = "window-mismatch"
        return result
    result["window_found"] = True
    result["coverage"] = "active"
    result["tree"] = read_tree(window, max_nodes=max_nodes)
    return result


def main(argv=None):
    parser = argparse.ArgumentParser(description="Lector AT-SPI acotado (BEG-014)")
    parser.add_argument("--app", required=True, help="nombre exacto de la aplicación")
    parser.add_argument("--window", default=None, help="título exacto de ventana/documento")
    parser.add_argument("--max-nodes", type=int, default=60)
    args = parser.parse_args(argv)

    desktop = None
    try:
        import pyatspi

        desktop = pyatspi.Registry().getDesktop(0)
    except Exception as exc:  # sin pyatspi o sin bus: ausencia declarada
        result = run_on_desktop(None, args.app, args.window, args.max_nodes)
        result["registry_error"] = f"{type(exc).__name__}: {exc}"
        print(json.dumps(result, ensure_ascii=False, indent=2))
        return 3

    result = run_on_desktop(desktop, args.app, args.window, args.max_nodes)
    print(json.dumps(result, ensure_ascii=False, indent=2))
    return 0 if result["coverage"] == "active" else 3


if __name__ == "__main__":
    sys.exit(main())
