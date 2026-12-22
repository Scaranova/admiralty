"""XML, see docs/formats/xml.md."""

from xml.etree import ElementTree

from .. import StockroomError, money
from ..models import Product


def _fail(number: int, message) -> StockroomError:
    return StockroomError(f"line {number}: {message}")


def dumps(products: list[Product]) -> str:
    root = ElementTree.Element("products")
    root.text = "\n"
    for p in products:
        item = ElementTree.SubElement(root, "product", sku=p.sku, price=money.format(p.price))
        if p.threshold is not None:
            item.set("threshold", str(p.threshold))
        ElementTree.SubElement(item, "name").text = p.name
        for tag in p.tags:
            ElementTree.SubElement(item, "tag").text = tag
    if products:
        ElementTree.indent(root)
    return '<?xml version="1.0" encoding="utf-8"?>\n' + ElementTree.tostring(root, encoding="unicode") + "\n"


def loads(text: str) -> list[Product]:
    if not text.strip():
        raise _fail(1, "empty file")
    try:
        root = ElementTree.fromstring(text.encode("utf-8"))
    except ElementTree.ParseError as error:
        raise _fail(error.position[0], error) from error
    if root.tag != "products":
        raise _fail(1, "the root must be products")
    products = []
    for item in root:
        sku, price, name, threshold = item.get("sku"), item.get("price"), item.findtext("name"), item.get("threshold")
        if item.tag != "product" or not sku or price is None or not name:
            raise _fail(1, "a product without sku, price or name")
        try:
            products.append(Product(sku, name, money.parse(price), [t.text or "" for t in item.findall("tag")],
                                    None if threshold is None else int(threshold)))
        except (ValueError, StockroomError) as error:
            raise _fail(1, error) from error
    return products
