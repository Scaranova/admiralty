from stockroom import search
from stockroom.models import Product

from .helpers import StoreCase


class Search(StoreCase):
    def found(self, query):
        return [p.sku for p in search.search(self.store, query)]

    def test_every_word_must_match(self):
        self.assertEqual(self.found("bolt metal"), ["BOLT-8"])
        self.assertEqual(self.found("bolt light"), [])
        self.assertEqual(self.found(""), [])

    def test_accents_do_not_matter(self):
        self.store.products["CLE-1"] = Product("CLE-1", "Clé plate", 900)
        self.assertEqual(self.found("cle"), ["CLE-1"])
        self.assertEqual(self.found("platé"), ["CLE-1"])

    def test_a_whole_word_comes_before_a_prefix(self):
        self.store.products["X-1"] = Product("X-1", "Lamps, box of ten", 900)
        self.assertEqual(self.found("lamp"), ["LAMP-1", "X-1"])
