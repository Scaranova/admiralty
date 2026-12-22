import os
from pathlib import Path

from .helpers import CliCase

DATA = Path(__file__).parent.parent / "data"


class Cli(CliCase):
    def test_a_day_at_the_warehouse(self):
        self.assertEqual(self.run_cli("product", "add", "BOLT-8", "Bolt 8 mm", "0.35", "--tags", "metal"), "added BOLT-8\n")
        self.run_cli("stock", "receive", "BOLT-8", "500")
        self.assertEqual(self.run_cli("order", "create", "Acme", "BOLT-8:120"), "order 1: 46.37\n")
        self.run_cli("order", "confirm", "1")
        self.assertEqual(self.run_cli("stock", "level", "BOLT-8"), "BOLT-8: 500 on hand, 120 reserved, 380 available\n")
        self.assertEqual(self.run_cli("order", "cancel", "1"), "order 1 cancelled, fee 0.00\n")
        self.assertEqual(self.run_cli("log", "--last", "1"), "2026-03-10T12:00:00Z  order.cancelled  order=1 fee=0\n")

    def test_errors_are_short(self):
        self.assertEqual(self.run_cli("stock", "receive", "NOPE", "1", code=1), "error: unknown product: NOPE\n")

    def test_import_and_export(self):
        self.assertEqual(self.run_cli("product", "import", str(DATA / "products.csv")), "60 products imported\n")
        copy = os.path.join(self.folder, "copy.csv")
        self.assertEqual(self.run_cli("product", "export", copy), "60 products exported\n")
        self.assertEqual(self.run_cli("search", "copper", "12"), "PIPE-12  Copper pipe 12 mm\n")
