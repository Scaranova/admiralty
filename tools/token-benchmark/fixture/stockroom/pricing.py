"""Discounts and tax."""

from . import StockroomError, money
from .models import Line

# (from this quantity of one product, basis points off that line), best first.
TIERS = [(500, 1200), (100, 800), (50, 500), (10, 200)]

# Tax by region, in basis points.
TAX = {"FR": 2000, "DE": 1900, "ES": 2100, "IT": 2200, "CH": 810, "EXPORT": 0}


def tier_rate(quantity: int) -> int:
    for minimum, rate in TIERS:
        if quantity >= minimum:
            return rate
    return 0


def line_discount(line: Line) -> int:
    return money.percent(line.gross, tier_rate(line.quantity))


def discount(lines: list[Line]) -> int:
    return sum(line_discount(line) for line in lines)


def tax(amount: int, region: str) -> int:
    if region not in TAX:
        raise StockroomError(f"unknown region: {region} (known: {', '.join(sorted(TAX))})")
    return money.percent(amount, TAX[region])
