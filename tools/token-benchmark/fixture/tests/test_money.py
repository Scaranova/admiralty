import unittest

from stockroom import StockroomError, money


class Money(unittest.TestCase):
    def test_parse_and_format(self):
        for text, cents in [("0.35", 35), ("12", 1200), ("7.5", 750), ("-3.05", -305)]:
            self.assertEqual(money.parse(text), cents)
        self.assertEqual(money.format(-305), "-3.05")
        self.assertEqual(money.format(120000), "1200.00")

    def test_bad_amounts(self):
        for text in ["", "1,20", "1.234", "abc", "1e3"]:
            with self.assertRaises(StockroomError):
                money.parse(text)

    def test_percent_rounds_half_away_from_zero(self):
        self.assertEqual(money.percent(1050, 500), 53)
        self.assertEqual(money.percent(-1050, 500), -53)
        self.assertEqual(money.percent(1049, 500), 52)
