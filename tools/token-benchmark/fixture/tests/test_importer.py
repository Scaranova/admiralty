from pathlib import Path

from stockroom import StockroomError, importer

from .helpers import StoreCase

DATA = Path(__file__).parent.parent / "data"


class Importer(StoreCase):
    def test_sample_files(self):
        importer.import_products(self.store, str(DATA / "products.csv"))
        self.assertGreater(importer.import_movements(self.store, str(DATA / "movements.csv")), 180)

    def test_missing_file(self):
        with self.assertRaisesRegex(StockroomError, "No such file"):
            importer.import_products(self.store, "nowhere.csv")
