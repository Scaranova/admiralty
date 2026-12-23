"""One section per product, see docs/formats/ini.md."""


from .. import StockroomError, money
from ..models import Product


def _fail(number: int, message) -> StockroomError:
    return StockroomError(f"line {number}: {message}")


def dumps(products: list[Product]) -> str:
    sections = []
    for p in products:
        lines = [f"[{p.sku}]", f"name = {p.name}", f"price = {money.format(p.price)}"]
        if p.tags:
            lines.append(f"tags = {', '.join(p.tags)}")
        if p.threshold is not None:
            lines.append(f"threshold = {p.threshold}")
        sections.append("\n".join(lines) + "\n")
    return "\n".join(sections)


def loads(text: str) -> list[Product]:
    sections: list[tuple[int, str, dict]] = []
    for number, line in enumerate(text.split("\n"), start=1):
        line = line.strip()
        if not line or line[0] in ";#":
            continue
        if line.startswith("[") and line.endswith("]"):
            sku = line[1:-1]
            if any(sku == other for _, other, _ in sections):
                raise _fail(number, f"{sku} is there twice")
            sections.append((number, sku, {}))
            continue
        key, equals, value = (part.strip() for part in line.partition("="))
        if not equals or key not in ("name", "price", "tags", "threshold"):
            raise _fail(number, f"not understood: {line}")
        if not sections or key in sections[-1][2]:
            raise _fail(number, f"{key} outside a section or given twice")
        try:
            sections[-1][2][key] = {"name": str, "price": money.parse, "threshold": int,
                                    "tags": lambda v: [t.strip() for t in v.split(",") if t.strip()]}[key](value)
        except (ValueError, StockroomError) as error:
            raise _fail(number, error) from error
    for number, sku, fields in sections:
        if "name" not in fields or "price" not in fields:
            raise _fail(number, f"{sku} has no name or no price")
    return [Product(sku, **fields) for _, sku, fields in sections]
