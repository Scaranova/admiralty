from stockroom import StockroomError, orders

from .helpers import StoreCase


class Orders(StoreCase):
    def order(self, *wanted, region=None):
        return orders.create(self.store, "Acme", list(wanted), region)

    def test_amounts(self):
        order = self.order(("BOLT-8", 100), ("LAMP-1", 1))
        self.assertEqual((order.subtotal, order.discount, order.tax, order.total), (5990, 280, 1142, 6852))

    def test_export_has_no_tax(self):
        self.assertEqual(self.order(("LAMP-1", 1), region="EXPORT").tax, 0)
        with self.assertRaises(StockroomError):
            self.order(("LAMP-1", 1), region="XX")

    def test_life_of_an_order(self):
        order = self.order(("LAMP-1", 2))
        orders.confirm(self.store, order.id)
        self.assertEqual(self.store.level("LAMP-1").available, 6)
        orders.ship(self.store, order.id)
        self.assertEqual(self.store.level("LAMP-1").on_hand, 6)
        with self.assertRaises(StockroomError):
            orders.cancel(self.store, order.id)

    def test_early_cancellation_is_free(self):
        order = self.order(("LAMP-1", 2))
        orders.confirm(self.store, order.id)
        self.at("2026-03-11T12:00:00Z")
        self.assertEqual(orders.cancel(self.store, order.id).fee, 0)
        self.assertEqual(self.store.level("LAMP-1").reserved, 0)

    def test_late_cancellation_has_a_fee_with_a_ceiling(self):
        small, large = self.order(("LAMP-1", 2)), self.order(("BOLT-8", 900))
        self.store.settings["cancel_fee_max"] = 1000
        for order in (small, large):
            orders.confirm(self.store, order.id)
        self.at("2026-03-12T12:00:00Z")
        self.assertEqual(orders.cancel(self.store, small.id).fee, 299)
        self.assertEqual(orders.cancel(self.store, large.id).fee, 1000)
