import json

from checklib import Cli


class Hidden(Cli):
    def setUp(self):
        super().setUp()
        self.cli("product", "add", "A", "Thing", "10.00", "--tags", "metal,small")
        self.cli("product", "add", "B", "Other", "1.00", "--tags", "wood")
        self.cli("stock", "receive", "A", "8")

    def test_note(self):
        self.cli("order", "create", "Acme", "A:1", "--note", "ring twice")
        self.cli("order", "create", "Acme", "A:1")
        shown = self.cli("order", "show", "1").splitlines()
        self.assertEqual(shown[shown.index("region: FR") + 1], "note: ring twice")
        self.assertNotIn("note", self.cli("order", "show", "2"))

    def test_older_data_files(self):
        self.cli("order", "create", "Acme", "A:1")
        with open(self.db) as file:
            data = json.load(file)
        known = ("id", "customer", "lines", "region", "created", "status", "discount", "tax", "confirmed", "shipped", "cancelled", "fee")
        data["orders"] = [{key: order[key] for key in known} for order in data["orders"]]
        with open(self.db, "w") as file:
            json.dump(data, file)
        self.cli("order", "show", "1")

    def test_order_list(self):
        self.cli("order", "create", "Acme", "A:1")
        self.cli("order", "create", "Zed", "A:2", "--region", "EXPORT")
        self.cli("order", "confirm", "2")
        self.assertEqual(self.cli("order", "list"), "1  draft  Acme  12.00\n2  confirmed  Zed  20.00\n")
        self.assertEqual(self.cli("order", "list", "--status", "confirmed"), "2  confirmed  Zed  20.00\n")

    def test_exact_sku_first(self):
        self.cli("product", "add", "A-Z-1", "Z 1 z-1", "1.00")
        self.cli("product", "add", "Z-1", "Last", "1.00")
        self.assertEqual(self.cli("search", "z-1").splitlines()[0], "Z-1  Last")
        self.assertEqual(len(self.cli("search", "z-1").splitlines()), 2)

    def test_movements(self):
        self.now = "2026-03-11T08:00:00Z"
        self.cli("stock", "adjust", "A", "-2", "broken")
        self.cli("stock", "receive", "B", "5")
        self.cli("order", "create", "Acme", "A:1")
        self.cli("order", "confirm", "1")
        self.assertEqual(self.cli("report", "movements", "A"), "2026-03-10T12:00:00Z  stock.received  8\n"
                         "2026-03-11T08:00:00Z  stock.adjusted  -2\n2026-03-11T08:00:00Z  stock.reserved  1\n")

    def test_ship_several(self):
        for _ in range(3):
            self.cli("order", "create", "Acme", "A:1")
        self.cli("order", "confirm", "1")
        self.cli("order", "confirm", "2")
        self.cli("order", "ship", "1", "2", "3", code=1)
        self.assertIn("8 on hand, 2 reserved", self.cli("stock", "level", "A"))
        self.assertEqual(self.cli("order", "ship", "1", "2"), "order 1 shipped\norder 2 shipped\n")

    def test_low_stock_by_tag(self):
        self.assertEqual(len(self.cli("report", "low-stock").splitlines()), 2)
        self.assertEqual(self.cli("report", "low-stock", "--tag", "metal"), "A  available 8, threshold 10\n")
