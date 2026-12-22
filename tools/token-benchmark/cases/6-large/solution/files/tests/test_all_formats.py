import unittest

from stockroom import formats
from stockroom.models import Product

PRODUCTS = [Product("BOLT-8", "Bolt 8 mm", 35, ["hardware", "metal"], 20), Product("X_1", "É | \\ + ? ' <&> ; # =", 0)]


class RoundTrip(unittest.TestCase):
    def test_every_format(self):
        for name in ("tsv", "jsonl", "ini", "xml", "fixed", "markdown", "edi", "cards"):
            with self.subTest(name):
                module = formats.FORMATS[name]
                self.assertEqual(module.loads(module.dumps(PRODUCTS)), PRODUCTS)
