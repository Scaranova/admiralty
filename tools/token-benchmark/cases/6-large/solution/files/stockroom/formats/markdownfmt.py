"""A Markdown table, see docs/formats/markdown.md."""

import re

from .. import StockroomError, money
from ..models import Product


HEADER = "| SKU | Name | Price | Tags | Threshold |"
RULE = "|---|---|---:|---|---:|"


def _fail(number: int, message) -> StockroomError:
    return StockroomError(f"line {number}: {message}")


def _row(cells: list[str]) -> str:
    written = [re.sub(r"([\\|])", r"\\\1", cell) for cell in cells]
    return "|" + "|".join(f" {cell} " if cell else " " for cell in written) + "|"


def dumps(products: list[Product]) -> str:
    rows = [_row([p.sku, p.name, money.format(p.price), ", ".join(p.tags), "" if p.threshold is None else str(p.threshold)])
            for p in products]
    return "\n".join([HEADER, RULE, *rows]) + "\n"


def _cells(line: str) -> list[str]:
    cells = re.findall(r"((?:\\.|[^\\|])*)\|", line.strip()[1:])
    return [re.sub(r"\\(.)", r"\1", cell.strip()) for cell in cells]


def loads(text: str) -> list[Product]:
    lines = text.split("\n")
    start = next((i for i, line in enumerate(lines) if line.startswith("|")), None)
    if start is None:
        return []
    for offset, expected in enumerate((HEADER, RULE)):
        if start + offset >= len(lines) or lines[start + offset].rstrip() != expected:
            raise _fail(start + offset + 1, f"{expected} expected")
    products = []
    for number, line in enumerate(lines[start + 2:], start=start + 3):
        if not line.startswith("|"):
            break
        cells = _cells(line)
        if len(cells) != 5:
            raise _fail(number, f"5 cells expected, {len(cells)} found")
        sku, name, price, tags, threshold = cells
        try:
            products.append(Product(sku, name, money.parse(price), [t.strip() for t in tags.split(",") if t.strip()],
                                    int(threshold) if threshold else None))
        except (ValueError, StockroomError) as error:
            raise _fail(number, error) from error
    return products
