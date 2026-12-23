from stockroom import StockroomError, coupons, orders

from .helpers import CliCase, StoreCase


class Coupons(StoreCase):
    def test_off_the_amount_after_quantity_discounts(self):
        coupons.add(self.store, "spring", "10")
        order = orders.create(self.store, "Acme", [("BOLT-8", 100)], None, "Spring")
        self.assertEqual((order.coupon, order.coupon_discount, order.tax, order.total), ("SPRING", 322, 580, 3478))

    def test_refusals(self):
        coupons.add(self.store, "OLD", "10", "2026-03-09")
        coupons.add(self.store, "TODAY", "10", "2026-03-10")
        coupons.add(self.store, "BIG", "10", None, "100.00")
        for code in ("OLD", "BIG", "NONE"):
            with self.assertRaises(StockroomError):
                orders.create(self.store, "Acme", [("LAMP-1", 1)], None, code)
        orders.create(self.store, "Acme", [("LAMP-1", 1)], None, "TODAY")
        self.assertEqual(coupons.used(self.store, "TODAY"), 1)


class Commands(CliCase):
    def test_add_and_list(self):
        self.assertEqual(self.run_cli("coupon", "add", "x", "7.5"), "added X\n")
        self.assertEqual(self.run_cli("coupon", "list"), "X  7.50 %  expires never  min 0.00  used 0\n")
        self.run_cli("coupon", "add", "X", "5", code=1)
