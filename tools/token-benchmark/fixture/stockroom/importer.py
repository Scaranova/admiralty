"""Products and stock movements from files."""

import csv
from pathlib import Path

from . import StockroomError, formats, inventory


def _read(path: str) -> str:
    try:
        return Path(path).read_text(encoding="utf-8")
    except OSError as error:
        raise StockroomError(f"{path}: {error.strerror}") from error


def import_products(store, path: str, name: str | None = None) -> int:
    """Known products are updated, the others created. Nothing is kept of a file with an error."""
    products = formats.find(name, path).loads(_read(path))
    for product in products:
        store.products[product.sku] = product
    return len(products)


def export_products(store, path: str, name: str | None = None) -> int:
    products = sorted(store.products.values(), key=lambda p: p.sku)
    Path(path).write_text(formats.find(name, path).dumps(products), encoding="utf-8")
    return len(products)


def import_movements(store, path: str) -> int:
    """CSV lines `sku,difference,reason`, no header: positive ones are received, negative ones adjusted."""
    count = 0
    for number, row in enumerate(csv.reader(_read(path).splitlines()), start=1):
        if not row:
            continue
        try:
            sku, difference, reason = row
            if int(difference) > 0:
                inventory.receive(store, sku, int(difference))
            else:
                inventory.adjust(store, sku, int(difference), reason)
        except (ValueError, StockroomError) as error:
            raise StockroomError(f"line {number}: {error}") from error
        count += 1
    return count
