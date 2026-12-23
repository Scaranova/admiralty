"""One JSON object per line, see docs/formats/jsonl.md."""

import json

from .. import StockroomError, money
from ..models import Product


def _fail(number: int, message) -> StockroomError:
    return StockroomError(f"line {number}: {message}")


def dumps(products: list[Product]) -> str:
    out = []
    for p in products:
        data = {"sku": p.sku, "name": p.name, "price": p.price, "tags": p.tags}
        if p.threshold is not None:
            data["threshold"] = p.threshold
        out.append(json.dumps(data, ensure_ascii=False) + "\n")
    return "".join(out)


def _product(data) -> Product:
    if not isinstance(data, dict):
        raise ValueError("an object is expected")
    kinds = {"sku": str, "name": str, "price": int, "tags": list, "threshold": int}
    for key, value in data.items():
        if key not in kinds:
            raise ValueError(f"unknown key {key}")
        if type(value) is not kinds[key]:
            raise ValueError(f"{key}: wrong type")
    for key in ("sku", "name", "price"):
        if key not in data:
            raise ValueError(f"{key} is missing")
    if not all(isinstance(tag, str) for tag in data.get("tags", [])):
        raise ValueError("tags: wrong type")
    return Product(**data)


def loads(text: str) -> list[Product]:
    products = []
    for number, line in enumerate(text.split("\n"), start=1):
        if line.strip():
            try:
                products.append(_product(json.loads(line)))
            except ValueError as error:
                raise _fail(number, error) from error
    return products
