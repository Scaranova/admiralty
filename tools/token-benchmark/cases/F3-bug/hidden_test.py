import json
import re

from checklib import Cli


class Hidden(Cli):
    def setUp(self):
        super().setUp()
        self.minute = 0
        for sku in "ABC":
            self.cli("product", "add", sku, "Thing " + sku, "1.00")

    def confirm(self, *lines):
        self.minute += 1
        self.now = f"2026-03-10T12:{self.minute:02}:00Z"
        number = re.match(r"order (\d+)", self.cli("order", "create", "Acme", *lines))[1]
        self.cli("order", "confirm", number)
        return number

    def receive(self, sku, quantity):
        self.minute += 1
        self.now = f"2026-03-10T12:{self.minute:02}:00Z"
        self.cli("stock", "receive", sku, str(quantity))

    def waiting(self, *numbers):
        """Which of these orders wait."""
        return [n for n in numbers if "\nstatus: waiting\n" in self.cli("order", "show", n)]

    def test_a_newcomer_takes_no_product_of_an_order_that_waits_for_another(self):
        self.receive("A", 10)
        first, second = self.confirm("A:5", "B:5"), self.confirm("A:8")
        self.assertEqual(self.waiting(first, second), [first, second])
        self.receive("B", 5)
        self.assertEqual(self.waiting(first, second), [second])
        self.receive("A", 3)
        self.assertEqual(self.waiting(first, second), [])

    def test_a_newcomer_takes_no_product_of_an_order_that_waits_for_its_turn(self):
        self.receive("A", 3)
        self.receive("B", 5)
        orders = self.confirm("A:5"), self.confirm("A:1", "B:5"), self.confirm("B:1")
        self.assertEqual(self.waiting(*orders), [*orders])

    def test_an_order_behind_another_keeps_its_place_in_the_queue(self):
        orders = self.confirm("A:5"), self.confirm("A:1", "B:5"), self.confirm("B:5")
        self.receive("B", 5)
        self.assertEqual(self.waiting(*orders), [*orders])
        self.receive("A", 6)
        self.assertEqual(self.waiting(*orders), [orders[2]])
        self.receive("B", 5)
        self.assertEqual(self.waiting(*orders), [])

    def test_a_long_queue_keeps_its_order(self):
        self.receive("B", 5)
        self.receive("C", 5)
        orders = self.confirm("A:5"), self.confirm("A:1", "B:5"), self.confirm("B:1", "C:5"), self.confirm("C:5")
        for sku, quantity, left in (("A", 1, 4), ("A", 5, 2), ("B", 1, 1), ("C", 5, 0)):
            self.receive(sku, quantity)
            self.assertEqual(self.waiting(*orders), [*orders][4 - left:], (sku, quantity))

    def test_orders_that_share_nothing_do_not_wait_for_each_other(self):
        self.receive("C", 5)
        first, second, third = self.confirm("A:5", "B:1"), self.confirm("C:4"), self.confirm("C:9")
        self.assertEqual(self.waiting(first, second, third), [first, third])
        self.receive("C", 10)
        self.assertEqual(self.waiting(first, second, third), [first])

    def test_a_cancelled_order_lets_the_next_one_through(self):
        self.receive("A", 3)
        first, second = self.confirm("A:5", "B:1"), self.confirm("A:2")
        self.cli("order", "cancel", first)
        self.assertEqual(self.waiting(second), [])
        self.assertEqual(self.cli("stock", "level", "A"), "A: 3 on hand, 2 reserved, 1 available\n")

    def test_the_customer_still_sees_what_was_short(self):
        self.receive("A", 10)
        first, second = self.confirm("A:5", "B:5"), self.confirm("A:1", "B:1")
        self.assertIn("\nawaiting: B\n", self.cli("order", "show", first))
        self.receive("C", 1)
        third = self.confirm("A:2", "C:1")
        self.assertNotIn("awaiting", self.cli("order", "show", third))

    def test_orders_that_were_waiting_before_the_fix(self):
        def order(number, *lines):
            return {"id": number, "customer": "Acme", "lines": [{"sku": sku, "quantity": n, "unit_price": 100} for sku, n in lines], "region": "FR",
                    "created": "2026-03-01T00:00:00Z", "status": "waiting", "discount": 0, "tax": 0, "confirmed": f"2026-03-01T00:0{number}:00Z",
                    "shipped": "", "cancelled": "", "fee": 0, "awaiting": ["B"]}
        with open(self.db) as file:
            data = json.load(file)
        data["levels"] = {"A": {"on_hand": 10, "reserved": 0}}
        data["orders"] = [order(1, ("A", 5), ("B", 5))]
        with open(self.db, "w") as file:
            json.dump(data, file)
        second = self.confirm("A:8")
        self.assertEqual(self.waiting("1", second), ["1", second])
        self.receive("B", 5)
        self.assertEqual(self.waiting("1", second), [second])
