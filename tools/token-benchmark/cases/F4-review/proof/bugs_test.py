"""One test per seeded bug of the review: it fails on the commit under review and passes once the bug is fixed
(`fixed/`). The names are those of `BUGS` in check.py, in the same order."""

import json
import os
import tempfile
import unittest
from unittest import mock

from stockroom import StockroomError, orders, returns
from stockroom.models import Level, Product
from stockroom.store import Store

NOON = "2026-03-10T12:00:00Z"


class Bugs(unittest.TestCase):
    def setUp(self):
        self.at(NOON)
        self.store = Store()
        self.store.products = {"BOLT-8": Product("BOLT-8", "Bolt 8 mm", 35, ["hardware", "metal"]),
                               "LAMP-1": Product("LAMP-1", "Desk lamp", 2490, ["light"], threshold=3)}
        self.store.levels = {"BOLT-8": Level(1000), "LAMP-1": Level(8)}

    def at(self, moment):
        patch = mock.patch.dict(os.environ, {"STOCKROOM_NOW": moment})
        patch.start()
        self.addCleanup(patch.stop)

    def shipped(self, *wanted):
        order = orders.create(self.store, "Acme", list(wanted))
        orders.confirm(self.store, order.id)
        orders.ship(self.store, order.id)
        return order

    def test_1_an_order_that_has_not_shipped_is_refused_not_a_crash(self):
        draft = orders.create(self.store, "Acme", [("LAMP-1", 1)])
        with self.assertRaises(StockroomError):
            returns.create(self.store, draft.id, "LAMP-1", 1)

    def test_2_all_units_back_refund_what_was_paid(self):
        order = self.shipped(("BOLT-8", 100))
        self.assertEqual(order.total, 3864)
        self.assertEqual(returns.create(self.store, order.id, "BOLT-8", 100, damaged=True).refund, 3864)

    def test_3_a_product_on_two_lines_comes_back_up_to_what_was_shipped(self):
        order = self.shipped(("LAMP-1", 1), ("LAMP-1", 2))
        self.assertEqual(returns.create(self.store, order.id, "LAMP-1", 3, damaged=True).refund, order.total)

    def test_4_returns_of_another_order_do_not_count(self):
        first, second = self.shipped(("LAMP-1", 2)), self.shipped(("LAMP-1", 2))
        returns.create(self.store, first.id, "LAMP-1", 2)
        self.assertEqual(returns.create(self.store, second.id, "LAMP-1", 2).quantity, 2)

    def test_5_a_later_price_does_not_change_the_refund(self):
        order = self.shipped(("LAMP-1", 2))
        self.store.products["LAMP-1"].price = 1990
        self.assertEqual(returns.create(self.store, order.id, "LAMP-1", 2, damaged=True).refund, order.total)

    def test_6_damaged_goods_stay_off_the_shelf(self):
        order = self.shipped(("LAMP-1", 2))
        returns.create(self.store, order.id, "LAMP-1", 1, damaged=True)
        self.assertEqual(self.store.level("LAMP-1").on_hand, 6)

    def test_7_a_return_is_in_the_event_log(self):
        order = self.shipped(("LAMP-1", 2))
        before = len(self.store.events)
        returns.create(self.store, order.id, "LAMP-1", 1)
        self.assertGreater(len(self.store.events), before)

    def test_8_a_refund_counts_in_the_month_of_the_return(self):
        order = self.shipped(("LAMP-1", 2))
        self.at("2026-04-02T09:00:00Z")
        back = returns.create(self.store, order.id, "LAMP-1", 1)
        self.assertEqual(returns.refunds_by_month(self.store), [("2026-04", back.refund)])

    def test_9_a_data_file_written_before_returns_still_loads(self):
        with tempfile.TemporaryDirectory() as folder:
            path = os.path.join(folder, "shop.json")
            with open(path, "w", encoding="utf-8") as out:
                json.dump({"version": 1, "settings": {}, "products": [], "levels": {}, "orders": [], "events": []}, out)
            self.assertEqual(Store(path).returns, [])
