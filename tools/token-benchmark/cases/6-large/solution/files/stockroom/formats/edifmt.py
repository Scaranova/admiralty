"""Segments for suppliers, see docs/formats/edi.md."""

import re

from .. import StockroomError, money
from ..models import Product


def _fail(number: int, message) -> StockroomError:
    return StockroomError(f"line {number}: {message}")


def _segment(*elements) -> str:
    return "+".join(re.sub(r"([?+'])", r"?\1", str(e)) for e in elements) + "'\n"


def dumps(products: list[Product]) -> str:
    out = [_segment("HDR", "PRODUCTS", len(products))]
    for p in products:
        out.append(_segment("PRD", p.sku, p.name, p.price))
        out.extend(_segment("TAG", tag) for tag in p.tags)
        if p.threshold is not None:
            out.append(_segment("MIN", p.threshold))
    out.append(_segment("END", len(products)))
    return "".join(out)


def _elements(line: str) -> list[str]:
    if not re.fullmatch(r"(\?.|[^?'])*'", line):
        raise ValueError("a segment ends with '")
    return [re.sub(r"\?(.)", r"\1", e) for e in re.findall(r"((?:\?.|[^?+'])*)[+']", line)]


def loads(text: str) -> list[Product]:
    lines = text.rstrip("\n").split("\n")
    products: list[Product] = []
    announced = None
    ended = False
    for number, line in enumerate(lines, start=1):
        try:
            if ended:
                raise ValueError("nothing can follow END")
            name, *rest = _elements(line)
            if number == 1 and (name != "HDR" or len(rest) != 2 or rest[0] != "PRODUCTS"):
                raise ValueError("HDR+PRODUCTS expected")
            size = {"HDR": 2, "PRD": 3, "TAG": 1, "MIN": 1, "END": 1}.get(name)
            if size is None or len(rest) != size or (name == "HDR" and number > 1):
                raise ValueError(f"unexpected segment {name}")
            if name == "HDR":
                announced = int(rest[1])
            elif name == "PRD":
                products.append(Product(rest[0], rest[1], int(rest[2])))
            elif name == "END":
                ended = True
                if int(rest[0]) != len(products):
                    raise ValueError(f"{rest[0]} products announced, {len(products)} found")
            elif not products:
                raise ValueError(f"{name} before the first PRD")
            elif name == "TAG":
                products[-1].tags.append(rest[0])
            else:
                products[-1].threshold = int(rest[0])
        except ValueError as error:
            raise _fail(number, error) from error
    if not ended:
        raise _fail(len(lines), "END is missing")
    if announced != len(products):
        raise _fail(1, f"{announced} products announced, {len(products)} found")
    return products
