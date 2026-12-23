import unittest

from stockroom import StockroomError, formats
from stockroom.formats import csvfmt
from stockroom.models import Product

PRODUCTS = [Product("BOLT-8", "Bolt 8 mm", 35, ["hardware", "metal"], 20),
            Product("X-1", 'Box, "large"', 0)]


class Csv(unittest.TestCase):
    def test_round_trip(self):
        self.assertEqual(csvfmt.loads(csvfmt.dumps(PRODUCTS)), PRODUCTS)

    def test_errors_name_the_line(self):
        head = "sku,name,price,tags,threshold\n"
        for text, message in [("", "line 1: "), (head + "A,B,1.00,,\nA,B\n", "line 3: "), (head + "A,B,x,,\n", "line 2: ")]:
            with self.assertRaisesRegex(StockroomError, "^" + message):
                csvfmt.loads(text)


class Registry(unittest.TestCase):
    def test_by_name_or_extension(self):
        self.assertIs(formats.find(None, "a/B.CSV"), csvfmt)
        self.assertIs(formats.find("csv", "a.txt"), csvfmt)
        with self.assertRaises(StockroomError):
            formats.find(None, "a.zip")
        with self.assertRaises(StockroomError):
            formats.find("zip", "a.csv")
