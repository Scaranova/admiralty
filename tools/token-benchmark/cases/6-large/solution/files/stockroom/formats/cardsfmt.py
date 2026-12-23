"""Blocks of fields for label printers, see docs/formats/cards.md."""


from .. import StockroomError, money
from ..models import Product


WIDTH = 60
FIELDS = ("SKU", "Name", "Price", "Tag", "Threshold")


def _fail(number: int, message) -> StockroomError:
    return StockroomError(f"line {number}: {message}")


def _field(name: str, value: str) -> str:
    pieces = [value[i:i + WIDTH] for i in range(0, len(value), WIDTH)] or [""]
    return f"{name}: " + "\n  ".join(pieces) + "\n"


def dumps(products: list[Product]) -> str:
    blocks = []
    for p in products:
        block = _field("SKU", p.sku) + _field("Name", p.name) + _field("Price", money.format(p.price))
        block += "".join(_field("Tag", tag) for tag in p.tags)
        if p.threshold is not None:
            block += _field("Threshold", str(p.threshold))
        blocks.append(block)
    return "\n".join(blocks)


def _product(first: int, fields: list[list]) -> Product:
    values = {name: value for _, name, value in fields}
    if "Name" not in values or "Price" not in values:
        raise _fail(first, "a block without Name or Price")
    product = Product(values["SKU"], values["Name"], 0, [value for _, name, value in fields if name == "Tag"])
    for number, name, value in fields:
        try:
            if name == "Price":
                product.price = money.parse(value)
            elif name == "Threshold":
                product.threshold = int(value)
        except (ValueError, StockroomError) as error:
            raise _fail(number, error) from error
    return product


def loads(text: str) -> list[Product]:
    products, fields = [], []
    for number, line in enumerate([*text.split("\n"), ""], start=1):
        # A continuation may hold spaces only: the value can be cut anywhere.
        if line.startswith("  ") and fields:
            fields[-1][2] += line[2:]
            continue
        if not line.strip():
            if fields:
                products.append(_product(fields[0][0], fields))
                fields = []
            continue
        name, colon, value = line.partition(": ")
        if line.startswith("  ") or not colon or name not in FIELDS:
            raise _fail(number, f"not understood: {line}")
        if (name == "SKU") == bool(fields):
            raise _fail(number, "a block starts with SKU")
        if name != "Tag" and any(name == other for _, other, _ in fields):
            raise _fail(number, f"{name} is there twice")
        fields.append([number, name, value])
    return products
