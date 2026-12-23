"""Amounts are integers in cents. Rounding is half up, away from zero."""

import re

from . import StockroomError

_AMOUNT = re.compile(r"^(-?)(\d+)(?:\.(\d{1,2}))?$")


def parse(text: str) -> int:
    match = _AMOUNT.match(text.strip())
    if not match:
        raise StockroomError(f"not an amount: {text!r}")
    sign, whole, cents = match.groups()
    value = int(whole) * 100 + int((cents or "0").ljust(2, "0"))
    return -value if sign else value


def format(cents: int) -> str:
    sign = "-" if cents < 0 else ""
    return f"{sign}{abs(cents) // 100}.{abs(cents) % 100:02d}"


def percent(cents: int, rate_bp: int) -> int:
    """`rate_bp` is in basis points: 100 is 1 %."""
    size = (abs(cents * rate_bp) + 5000) // 10000
    return size if cents * rate_bp >= 0 else -size
