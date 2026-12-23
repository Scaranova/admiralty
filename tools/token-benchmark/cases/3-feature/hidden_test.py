import json

from checklib import Cli


class Hidden(Cli):
    def setUp(self):
        super().setUp()
        self.cli("product", "add", "A", "Thing", "10.00")
        self.cli("stock", "receive", "A", "1000")

    def test_add_and_list(self):
        self.assertEqual(self.cli("coupon", "add", "spring", "7.5"), "added SPRING\n")
        self.assertEqual(self.cli("coupon", "add", "BIG", "20", "--expires", "2026-04-01", "--min-total", "50"), "added BIG\n")
        self.assertEqual(self.cli("coupon", "list"), "BIG  20.00 %  expires 2026-04-01  min 50.00  used 0\n"
                                                     "SPRING  7.50 %  expires never  min 0.00  used 0\n")

    def test_refused_coupons(self):
        self.cli("coupon", "add", "X", "10")
        for words in (["x", "5"], ["Y", "0"], ["Y", "100.01"], ["Y", "abc"]):
            self.cli("coupon", "add", *words, code=1)
        self.cli("coupon", "add", "ALL", "100")

    def test_amounts(self):
        self.cli("coupon", "add", "X", "7.5")
        # 100.00, 2 % off for ten, 7.5 % of 98.00 is 7.35, tax 20 % of 90.65.
        self.assertEqual(self.cli("order", "create", "Acme", "A:10", "--coupon", "x"), "order 1: 108.78\n")
        shown = self.cli("order", "show", "1").splitlines()
        self.assertEqual(shown[-5:], ["subtotal: 100.00", "discount: 2.00", "coupon: X -7.35", "tax: 18.13", "total: 108.78"])

    def test_no_line_without_coupon(self):
        self.cli("order", "create", "Acme", "A:1")
        self.assertNotIn("coupon", self.cli("order", "show", "1"))

    def test_expiry_day_included(self):
        self.cli("coupon", "add", "X", "10", "--expires", "2026-03-10")
        self.now = "2026-03-10T23:59:59Z"
        self.cli("order", "create", "Acme", "A:1", "--coupon", "X")
        self.now = "2026-03-11T00:00:00Z"
        self.cli("order", "create", "Acme", "A:1", "--coupon", "X", code=1)
        self.cli("order", "create", "Acme", "A:1", "--coupon", "NOPE", code=1)

    def test_minimum_after_quantity_discounts(self):
        self.cli("coupon", "add", "X", "10", "--min-total", "98.00")
        self.cli("coupon", "add", "Y", "10", "--min-total", "98.01")
        self.cli("order", "create", "Acme", "A:10", "--coupon", "X")
        self.cli("order", "create", "Acme", "A:10", "--coupon", "Y", code=1)

    def test_used_leaves_cancelled_out(self):
        self.cli("coupon", "add", "X", "10")
        for _ in range(3):
            self.cli("order", "create", "Acme", "A:1", "--coupon", "X")
        self.cli("order", "cancel", "2")
        self.assertTrue(self.cli("coupon", "list").endswith("used 2\n"))

    def test_older_data_files(self):
        order = {"id": 1, "customer": "Acme", "lines": [{"sku": "A", "quantity": 1, "unit_price": 1000}], "region": "FR",
                 "created": "2026-03-01T00:00:00Z", "status": "draft", "discount": 0, "tax": 200, "confirmed": "",
                 "shipped": "", "cancelled": "", "fee": 0}
        old = {"version": 1, "settings": {}, "products": [{"sku": "A", "name": "Thing", "price": 1000, "tags": [], "threshold": None}],
               "levels": {"A": {"on_hand": 5, "reserved": 0}}, "orders": [order], "events": []}
        with open(self.db, "w") as out:
            json.dump(old, out)
        self.cli("order", "confirm", "1")
        self.assertIn("total: 12.00", self.cli("order", "show", "1"))
        self.cli("coupon", "add", "X", "10")
