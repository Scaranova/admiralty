"""The JSON file. Loaded whole, saved whole, replaced atomically."""

import json
import os
import tempfile
from pathlib import Path

from . import StockroomError
from .models import Level, Order, Product

VERSION = 1


class Store:
    def __init__(self, path: str | None = None):
        self.path = Path(path) if path else None
        self.products: dict[str, Product] = {}
        self.levels: dict[str, Level] = {}
        self.orders: dict[int, Order] = {}
        self.events: list[dict] = []
        self.settings: dict = {}
        if self.path and self.path.exists():
            self._load()

    def _load(self) -> None:
        try:
            data = json.loads(self.path.read_text(encoding="utf-8"))
        except ValueError as error:
            raise StockroomError(f"{self.path} is not valid JSON: {error}") from error
        if data.get("version") != VERSION:
            raise StockroomError(f"{self.path}: unknown version {data.get('version')}")
        self.products = {p["sku"]: Product.from_dict(p) for p in data["products"]}
        self.levels = {sku: Level.from_dict(level) for sku, level in data["levels"].items()}
        self.orders = {o["id"]: Order.from_dict(o) for o in data["orders"]}
        self.events = data["events"]
        self.settings = data["settings"]

    def save(self) -> None:
        if not self.path:
            return
        data = {
            "version": VERSION,
            "settings": self.settings,
            "products": [p.to_dict() for p in self.products.values()],
            "levels": {sku: level.to_dict() for sku, level in self.levels.items()},
            "orders": [o.to_dict() for o in self.orders.values()],
            "events": self.events,
        }
        handle, name = tempfile.mkstemp(dir=self.path.parent or ".", prefix=".stockroom-")
        try:
            with os.fdopen(handle, "w", encoding="utf-8") as out:
                json.dump(data, out, indent=1, ensure_ascii=False)
            os.replace(name, self.path)
        except BaseException:
            os.unlink(name)
            raise

    def product(self, sku: str) -> Product:
        if sku not in self.products:
            raise StockroomError(f"unknown product: {sku}")
        return self.products[sku]

    def level(self, sku: str) -> Level:
        self.product(sku)
        return self.levels.setdefault(sku, Level())

    def order(self, order_id: int) -> Order:
        if order_id not in self.orders:
            raise StockroomError(f"unknown order: {order_id}")
        return self.orders[order_id]

    def next_order_id(self) -> int:
        return max(self.orders, default=0) + 1
