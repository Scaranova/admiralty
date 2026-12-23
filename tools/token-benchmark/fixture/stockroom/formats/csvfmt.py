"""CSV with a header line, see docs/formats/csv.md."""

import csv
import io

from .. import StockroomError, money
from ..models import Product

COLUMNS = ["sku", "name", "price", "tags", "threshold"]


def dumps(products: list[Product]) -> str:
    out = io.StringIO()
    writer = csv.writer(out, lineterminator="\n")
    writer.writerow(COLUMNS)
    for p in products:
        writer.writerow([p.sku, p.name, money.format(p.price), "|".join(p.tags),
                         "" if p.threshold is None else p.threshold])
    return out.getvalue()


def loads(text: str) -> list[Product]:
    reader = csv.reader(io.StringIO(text))
    header = next(reader, None)
    if header != COLUMNS:
        raise StockroomError(f"line 1: the header must be {','.join(COLUMNS)}")
    products = []
    for row in reader:
        if not row:
            continue
        if len(row) != len(COLUMNS):
            raise StockroomError(f"line {reader.line_num}: {len(COLUMNS)} columns expected, {len(row)} found")
        sku, name, price, tags, threshold = row
        try:
            products.append(Product(sku, name, money.parse(price), [t for t in tags.split("|") if t],
                                    int(threshold) if threshold else None))
        except (ValueError, StockroomError) as error:
            raise StockroomError(f"line {reader.line_num}: {error}") from error
    return products
