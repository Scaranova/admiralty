from checklib import Cli


class Hidden(Cli):
    def test_a_product_listed_twice_is_freed(self):
        self.cli("product", "add", "A", "Thing", "1.00")
        self.cli("stock", "receive", "A", "50")
        self.cli("order", "create", "Acme", "A:4", "A:7")
        self.cli("order", "create", "Other", "A:5")
        self.cli("order", "confirm", "1")
        self.cli("order", "confirm", "2")
        self.cli("order", "cancel", "1")
        self.assertEqual(self.cli("stock", "level", "A"), "A: 50 on hand, 5 reserved, 45 available\n")

    def test_shipping_still_works(self):
        self.cli("product", "add", "A", "Thing", "1.00")
        self.cli("stock", "receive", "A", "50")
        self.cli("order", "create", "Acme", "A:4", "A:7")
        self.cli("order", "confirm", "1")
        self.cli("order", "ship", "1")
        self.assertEqual(self.cli("stock", "level", "A"), "A: 39 on hand, 0 reserved, 39 available\n")
