#!/usr/bin/env python3
"""BEG-014 — Tests automáticos del lector AT-SPI acotado con un
escritorio falso inyectado: otra aplicación descartada y contada,
pérdida de cobertura registrada al desaparecer la elegida,
ventana distinta declarada, nombre ausente declarado y árbol
acotado. Estos tests prueban el filtro, NO una escucha: la
garantía humana con Orca va separada y pendiente (atspi-informe.md).

Uso: python3 extension/tests/atspi_adapter_test.py
"""
import importlib.util
import unittest
from pathlib import Path

_spec = importlib.util.spec_from_file_location(
    "atspi_adapter", Path(__file__).with_name("atspi-adapter.py")
)
_mod = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(_mod)
run_on_desktop = _mod.run_on_desktop


class FakeNode:
    def __init__(self, name="", role="", focused=False, children=()):
        self.name = name
        self.role = role
        self.focused = focused
        self.children = list(children)


def fake_desktop():
    chosen_window = FakeNode(
        "Begira ensayo AT-SPI BEG-014",
        "frame",
        children=[
            FakeNode("Abrir diálogo correcto", "push button", focused=True),
            FakeNode("", "push button"),  # sin nombre accesible
            FakeNode("Nombre propio", "entry"),
        ],
    )
    chosen = FakeNode("ensayo-gtk", "application", children=[chosen_window])
    other = FakeNode(
        "otra-app",
        "application",
        children=[FakeNode("Ventana ajena", "frame")],
    )
    return FakeNode("main", "desktop", children=[other, chosen])


class TestAcotado(unittest.TestCase):
    def test_otra_aplicacion_descartada_y_contada(self):
        r = run_on_desktop(
            fake_desktop(), "ensayo-gtk", "Begira ensayo AT-SPI BEG-014"
        )
        self.assertEqual(r["coverage"], "active")
        self.assertTrue(r["chosen_found"])
        self.assertEqual(r["apps_seen"], ["otra-app", "ensayo-gtk"])
        self.assertEqual(r["discarded_other_apps"], 1)
        names = [n["name"] for n in r["tree"]]
        self.assertNotIn("Ventana ajena", names)
        self.assertNotIn("otra-app", names)

    def test_nombre_y_foco_del_arbol_elegido(self):
        r = run_on_desktop(
            fake_desktop(), "ensayo-gtk", "Begira ensayo AT-SPI BEG-014"
        )
        focused = [n for n in r["tree"] if n["focused"]]
        self.assertEqual(len(focused), 1)
        self.assertEqual(focused[0]["name"], "Abrir diálogo correcto")
        self.assertEqual(focused[0]["role"], "push button")

    def test_sin_nombre_declarado_nunca_inventado(self):
        r = run_on_desktop(
            fake_desktop(), "ensayo-gtk", "Begira ensayo AT-SPI BEG-014"
        )
        unnamed = [n for n in r["tree"] if n["role"] == "push button"]
        self.assertTrue(any(n["name"] is None for n in unnamed))

    def test_app_desaparecida_pérdida_registrada_sin_inventar(self):
        # Sin la elegida (permiso retirado o app cerrada): cobertura
        # perdida declarada y árbol vacío, jamás datos fingidos.
        desktop = FakeNode(
            "main", "desktop", children=[FakeNode("otra-app", "application")]
        )
        r = run_on_desktop(desktop, "ensayo-gtk", "Begira ensayo AT-SPI BEG-014")
        self.assertEqual(r["coverage"], "app_gone")
        self.assertFalse(r["chosen_found"])
        self.assertEqual(r["tree"], [])
        self.assertEqual(r["discarded_other_apps"], 1)

    def test_ventana_distinta_declarada(self):
        r = run_on_desktop(fake_desktop(), "ensayo-gtk", "Otra ventana")
        self.assertEqual(r["coverage"], "window-mismatch")
        self.assertTrue(r["chosen_found"])
        self.assertFalse(r["window_found"])
        self.assertEqual(r["tree"], [])

    def test_sin_registro_ausencia_declarada(self):
        r = run_on_desktop(None, "ensayo-gtk")
        self.assertEqual(r["coverage"], "registry_absent")
        self.assertEqual(r["tree"], [])
        self.assertEqual(r["locution"], "not-asserted-human-pass-pending")

    def test_arbol_acotado_por_max_nodes(self):
        r = run_on_desktop(
            fake_desktop(),
            "ensayo-gtk",
            "Begira ensayo AT-SPI BEG-014",
            max_nodes=2,
        )
        self.assertEqual(len(r["tree"]), 2)


if __name__ == "__main__":
    unittest.main(verbosity=2)
