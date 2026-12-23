from stockroom import backorders, inventory, orders
from stockroom.models import CONFIRMED, WAITING

from .helpers import CliCase, StoreCase


class Backorders(StoreCase):
    def confirmed(self, moment, *wanted):
        self.at(f"2026-03-10T{moment}:00Z")
        order = orders.create(self.store, "Acme", list(wanted))
        return orders.confirm(self.store, order.id)

    def test_an_order_for_more_than_there_is_waits(self):
        order = self.confirmed("12:00", ("LAMP-1", 9), ("BOLT-8", 10))
        self.assertEqual((order.status, order.awaiting), (WAITING, ["LAMP-1"]))
        self.assertEqual(self.store.level("BOLT-8").reserved, 0)
        inventory.receive(self.store, "LAMP-1", 1)
        self.assertEqual(backorders.fill(self.store), [order])
        self.assertEqual(order.status, CONFIRMED)
        self.assertEqual((self.store.level("LAMP-1").reserved, self.store.level("BOLT-8").reserved), (9, 10))

    def test_first_confirmed_first_served(self):
        first, second = self.confirmed("12:00", ("LAMP-1", 20)), self.confirmed("12:05", ("LAMP-1", 5))
        self.assertEqual(second.status, WAITING)
        inventory.receive(self.store, "LAMP-1", 7)
        self.assertEqual(backorders.fill(self.store), [])
        inventory.receive(self.store, "LAMP-1", 7)
        self.assertEqual(backorders.fill(self.store), [first])
        inventory.receive(self.store, "LAMP-1", 7)
        self.assertEqual(backorders.fill(self.store), [second])

    def test_a_cancelled_order_makes_room(self):
        first, second = self.confirmed("12:00", ("LAMP-1", 20)), self.confirmed("12:05", ("LAMP-1", 5))
        self.at("2026-03-20T12:00:00Z")
        self.assertEqual(orders.cancel(self.store, first.id).fee, 0)
        self.assertEqual(backorders.fill(self.store), [second])


class BackordersCli(CliCase):
    def test_the_customer_is_told(self):
        self.run_cli("product", "add", "LAMP-1", "Desk lamp", "24.90")
        self.run_cli("order", "create", "Acme", "LAMP-1:2")
        self.assertEqual(self.run_cli("order", "confirm", "1"), "order 1 waits for LAMP-1\n")
        self.assertIn("status: waiting\n", self.run_cli("order", "show", "1"))
        self.assertIn("awaiting: LAMP-1\n", self.run_cli("order", "show", "1"))
        self.assertEqual(self.run_cli("stock", "receive", "LAMP-1", "3"), "LAMP-1: 3 on hand\norder 1 confirmed\n")
        self.assertIn("status: confirmed\n", self.run_cli("order", "show", "1"))
