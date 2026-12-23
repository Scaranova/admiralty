"""Tab-separated values, see docs/formats/tsv.md."""

import re

from .. import StockroomError, money
from ..models import Product


COLUMNS = ["sku", "name", "price", "tags", "threshold"]
ESCAPES = {"\\": "\\\\", "\t": "\\t", "\n": "\\n"}
PLAIN = {written: char for char, written in ESCAPES.items()}


def _fail(number: int, message) -> StockroomError:
    return StockroomError(f"line {number}: {message}")


def _escape(text: str) -> str:
    return "".join(ESCAPES.get(c, c) for c in text)


def _unescape(text: str) -> str:
    def plain(match):
        if match[0] not in PLAIN:
            raise ValueError(f"unknown escape {match[0]!r}")
        return PLAIN[match[0]]
    return re.sub(r"\\.?", plain, text)


def dumps(products: list[Product]) -> str:
    rows = [COLUMNS]
    for p in products:
        rows.append([p.sku, p.name, money.format(p.price), "|".join(p.tags), "" if p.threshold is None else str(p.threshold)])
    return "".join("\t".join(map(_escape, row)) + "\n" for row in rows)


def loads(text: str) -> list[Product]:
    lines = text.split("\n")
    if lines[0].split("\t") != COLUMNS:
        raise _fail(1, "the header is missing or different")
    products = []
    for number, line in enumerate(lines[1:], start=2):
        if not line:
            continue
        try:
            row = [_unescape(field) for field in line.split("\t")]
            if len(row) != len(COLUMNS):
                raise ValueError(f"{len(COLUMNS)} columns expected, {len(row)} found")
            sku, name, price, tags, threshold = row
            products.append(Product(sku, name, money.parse(price), [t for t in tags.split("|") if t],
                                    int(threshold) if threshold else None))
        except (ValueError, StockroomError) as error:
            raise _fail(number, error) from error
    return products
