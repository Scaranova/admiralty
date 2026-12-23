from stockroom import inventory, orders, reports

from .helpers import StoreCase


class Reports(StoreCase):
    def shipped(self, sku, quantity, moment):
        self.at(moment)
        order = orders.create(self.store, "Acme", [(sku, quantity)], "EXPORT")
        orders.confirm(self.store, order.id)
        orders.ship(self.store, order.id)

    def test_low_stock(self):
        self.assertEqual(reports.low_stock(self.store), [])
        inventory.adjust(self.store, "LAMP-1", -6, "broken")
        self.assertEqual(reports.low_stock(self.store), [("LAMP-1", 2, 3)])

    def test_value(self):
        self.assertEqual(reports.stock_value(self.store), 1000 * 35 + 8 * 2490)

    def test_sales_by_month(self):
        self.shipped("LAMP-1", 1, "2026-03-31T23:30:00Z")
        self.shipped("LAMP-1", 2, "2026-04-01T00:30:00Z")
        self.assertEqual(reports.sales_by_month(self.store), [("2026-03", 1, 2490), ("2026-04", 1, 4980)])

    def test_top_products(self):
        self.shipped("LAMP-1", 2, "2026-03-31T10:00:00Z")
        self.shipped("BOLT-8", 5, "2026-03-31T10:00:00Z")
        self.assertEqual(reports.top_products(self.store), [("BOLT-8", 5), ("LAMP-1", 2)])
        self.assertEqual(reports.top_products(self.store, 1), [("BOLT-8", 5)])
