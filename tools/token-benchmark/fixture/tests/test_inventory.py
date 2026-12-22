from stockroom import StockroomError, inventory

from .helpers import StoreCase


class Inventory(StoreCase):
    def test_receive_and_adjust(self):
        self.assertEqual(inventory.receive(self.store, "LAMP-1", 4), 12)
        self.assertEqual(inventory.adjust(self.store, "LAMP-1", -2, "broken"), 10)
        self.assertEqual([e["event"] for e in self.store.events], ["stock.received", "stock.adjusted"])

    def test_reserve_is_all_or_nothing(self):
        with self.assertRaises(StockroomError):
            inventory.reserve(self.store, {"BOLT-8": 10, "LAMP-1": 9})
        self.assertEqual(self.store.level("BOLT-8").reserved, 0)

    def test_a_count_cannot_go_below_what_is_reserved(self):
        inventory.reserve(self.store, {"LAMP-1": 6})
        with self.assertRaises(StockroomError):
            inventory.adjust(self.store, "LAMP-1", -3, "count")

    def test_ship_out(self):
        inventory.reserve(self.store, {"LAMP-1": 6})
        inventory.ship_out(self.store, {"LAMP-1": 6})
        level = self.store.level("LAMP-1")
        self.assertEqual((level.on_hand, level.reserved), (2, 0))
