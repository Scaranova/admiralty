"""Columns of fixed width, see docs/formats/fixed.md."""


from .. import StockroomError, money
from ..models import Product


SKU, NAME, PRICE, THRESHOLD = 16, 40, 10, 6
WIDTH = SKU + NAME + PRICE + THRESHOLD


def _fail(number: int, message) -> StockroomError:
    return StockroomError(f"line {number}: {message}")


def _number(text: str) -> int:
    if not (text.isascii() and text.isdigit()):
        raise ValueError(f"not a number: {text!r}")
    return int(text)


def dumps(products: list[Product]) -> str:
    out = []
    for p in products:
        price, threshold = str(p.price).zfill(PRICE), " " * THRESHOLD if p.threshold is None else str(p.threshold).zfill(THRESHOLD)
        if len(p.sku) > SKU or len(p.name) > NAME or len(price) > PRICE or len(threshold) > THRESHOLD or any(" " in t for t in p.tags):
            raise StockroomError(f"{p.sku} does not fit the fixed format")
        out.append(p.sku.ljust(SKU) + p.name.ljust(NAME) + price + threshold + " ".join(p.tags) + "\n")
    return "".join(out)


def loads(text: str) -> list[Product]:
    products = []
    for number, line in enumerate(text.split("\n"), start=1):
        if not line.strip():
            continue
        if len(line) < WIDTH:
            raise _fail(number, f"shorter than {WIDTH} characters")
        price, threshold = line[SKU + NAME:SKU + NAME + PRICE], line[WIDTH - THRESHOLD:WIDTH]
        try:
            products.append(Product(line[:SKU].rstrip(), line[SKU:SKU + NAME].rstrip(), _number(price), line[WIDTH:].split(),
                                    _number(threshold) if threshold.strip() else None))
        except ValueError as error:
            raise _fail(number, error) from error
    return products
