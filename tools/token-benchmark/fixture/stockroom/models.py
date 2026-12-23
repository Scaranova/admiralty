"""What the store keeps. Every class goes to and from a plain dictionary."""

from dataclasses import asdict, dataclass, field

DRAFT, CONFIRMED, SHIPPED, CANCELLED = "draft", "confirmed", "shipped", "cancelled"


@dataclass
class Product:
    sku: str
    name: str
    price: int
    tags: list[str] = field(default_factory=list)
    # None: the default threshold of the settings.
    threshold: int | None = None

    def to_dict(self) -> dict:
        return asdict(self)

    @classmethod
    def from_dict(cls, data: dict) -> "Product":
        return cls(**data)


@dataclass
class Level:
    on_hand: int = 0
    reserved: int = 0

    @property
    def available(self) -> int:
        return self.on_hand - self.reserved

    def to_dict(self) -> dict:
        return asdict(self)

    @classmethod
    def from_dict(cls, data: dict) -> "Level":
        return cls(**data)


@dataclass
class Line:
    sku: str
    quantity: int
    # The price of one unit when the order was created.
    unit_price: int

    @property
    def gross(self) -> int:
        return self.quantity * self.unit_price


@dataclass
class Order:
    id: int
    customer: str
    lines: list[Line]
    region: str
    created: str
    status: str = DRAFT
    discount: int = 0
    tax: int = 0
    confirmed: str = ""
    shipped: str = ""
    cancelled: str = ""
    fee: int = 0

    @property
    def subtotal(self) -> int:
        return sum(line.gross for line in self.lines)

    @property
    def total(self) -> int:
        return self.subtotal - self.discount + self.tax

    def to_dict(self) -> dict:
        return asdict(self)

    @classmethod
    def from_dict(cls, data: dict) -> "Order":
        data = dict(data)
        data["lines"] = [Line(**line) for line in data["lines"]]
        return cls(**data)
