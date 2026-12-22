import contextlib
import io
import os
import tempfile
import unittest
from unittest import mock

from stockroom.cli import main
from stockroom.models import Level, Product
from stockroom.store import Store

NOON = "2026-03-10T12:00:00Z"


class StoreCase(unittest.TestCase):
    """A store in memory with two products, on 10 March 2026 at noon."""

    def setUp(self):
        self.at(NOON)
        self.store = Store()
        self.store.products = {"BOLT-8": Product("BOLT-8", "Bolt 8 mm", 35, ["hardware", "metal"]),
                               "LAMP-1": Product("LAMP-1", "Desk lamp", 2490, ["light"], threshold=3)}
        self.store.levels = {"BOLT-8": Level(1000), "LAMP-1": Level(8)}

    def at(self, moment):
        patch = mock.patch.dict(os.environ, {"STOCKROOM_NOW": moment})
        patch.start()
        self.addCleanup(patch.stop)


class CliCase(unittest.TestCase):
    """Commands on a data file of its own."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = folder.name
        self.db = os.path.join(folder.name, "shop.json")
        patch = mock.patch.dict(os.environ, {"STOCKROOM_NOW": NOON})
        patch.start()
        self.addCleanup(patch.stop)

    def run_cli(self, *words, code=0):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            result = main(["--db", self.db, *words])
        self.assertEqual(result, code, err.getvalue())
        return out.getvalue() if code == 0 else err.getvalue()
