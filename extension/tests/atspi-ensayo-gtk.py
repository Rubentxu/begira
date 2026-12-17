#!/usr/bin/env python3
"""BEG-014 — Aplicación GTK de ensayo para el montaje AT-SPI real.

Ventana con título exacto conocido, un botón con nombre visible y
foco inicial agarrado, un botón sin nombre accesible (ausencia a
declarar, jamás a inventar) y una entrada de texto. Sirve de
fuente declarada para contrastar contra el árbol AT-SPI leído por
atspi-adapter.py: fuente ↔ árbol, automatizado. No es una pasada
humana con Orca: nadie escucha nada aquí (garantía pendiente).

Uso: python3 extension/tests/atspi-ensayo-gtk.py   (dejar abierto)
"""
import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gtk  # noqa: E402

TITLE = "Begira ensayo AT-SPI BEG-014"


def build_window(app):
    win = Gtk.ApplicationWindow(application=app, title=TITLE)
    win.set_default_size(360, 160)
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
    box.set_margin_top(12)
    box.set_margin_bottom(12)
    box.set_margin_start(12)
    box.set_margin_end(12)

    named = Gtk.Button(label="Abrir diálogo correcto")
    unnamed = Gtk.Button()  # sin etiqueta: nombre accesible vacío
    entry = Gtk.Entry()
    entry.set_placeholder_text("Nombre propio")

    box.append(named)
    box.append(unnamed)
    box.append(entry)
    win.set_child(box)
    win.present()
    named.grab_focus()
    print(f"ensayo AT-SPI listo: titulo={TITLE!r}", flush=True)
    return win


def main():
    app = Gtk.Application(application_id="org.begira.ensayo014")
    app.connect("activate", build_window)
    app.run([])


if __name__ == "__main__":
    main()
