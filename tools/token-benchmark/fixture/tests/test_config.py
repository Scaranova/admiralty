import os
from unittest import mock

from stockroom import StockroomError, config

from .helpers import StoreCase


class Config(StoreCase):
    def test_the_last_one_wins(self):
        self.assertEqual(config.get(self.store, "free_cancel_hours"), 24)
        self.store.settings["free_cancel_hours"] = 48
        self.assertEqual(config.get(self.store, "free_cancel_hours"), 48)
        with mock.patch.dict(os.environ, {"STOCKROOM_FREE_CANCEL_HOURS": "12"}):
            self.assertEqual(config.get(self.store, "free_cancel_hours"), 12)

    def test_bad_values(self):
        self.store.settings["cancel_fee_bp"] = "five"
        with self.assertRaises(StockroomError):
            config.get(self.store, "cancel_fee_bp")
