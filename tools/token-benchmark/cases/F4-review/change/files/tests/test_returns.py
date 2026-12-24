from stockroom import StockroomError, orders, returns

from .helpers import StoreCase


class Returns(StoreCase):
    def shipped(self, *wanted):
        order = orders.create(self.store, "Acme", list(wanted))
        orders.confirm(self.store, order.id)
        orders.ship(self.store, order.id)
        return order

    def test_refund_and_restocking_fee(self):
        order = self.shipped(("LAMP-1", 2))
        self.assertEqual(returns.create(self.store, order.id, "LAMP-1", 1).refund, 2689)
        self.assertEqual(self.store.level("LAMP-1").on_hand, 7)

    def test_damaged_goods_are_refunded_in_full(self):
        order = self.shipped(("LAMP-1", 2))
        self.assertEqual(returns.create(self.store, order.id, "LAMP-1", 1, damaged=True).refund, 2988)

    def test_no_more_than_shipped(self):
        order = self.shipped(("LAMP-1", 2))
        with self.assertRaises(StockroomError):
            returns.create(self.store, order.id, "LAMP-1", 3)

    def test_no_more_than_shipped_over_two_returns(self):
        order = self.shipped(("LAMP-1", 2))
        returns.create(self.store, order.id, "LAMP-1", 1)
        returns.create(self.store, order.id, "LAMP-1", 1)
        with self.assertRaises(StockroomError):
            returns.create(self.store, order.id, "LAMP-1", 1)

    def test_a_product_the_order_does_not_have(self):
        order = self.shipped(("LAMP-1", 2))
        with self.assertRaises(StockroomError):
            returns.create(self.store, order.id, "BOLT-8", 1)

    def test_too_late(self):
        order = self.shipped(("LAMP-1", 2))
        self.at("2026-05-10T12:00:00Z")
        with self.assertRaises(StockroomError):
            returns.create(self.store, order.id, "LAMP-1", 1)

    def test_refunds_by_month(self):
        order = self.shipped(("LAMP-1", 2))
        returns.create(self.store, order.id, "LAMP-1", 1)
        self.assertEqual(returns.refunds_by_month(self.store), [("2026-03", 2689)])
