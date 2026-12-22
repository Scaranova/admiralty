"""Discount coupons: a percentage off an order."""

import re
from datetime import date

from . import StockroomError, clock, money
from .models import CANCELLED, Coupon


def _rate(text: str) -> int:
    if not re.fullmatch(r"\d+(\.\d{1,2})?", text.strip()):
        raise StockroomError(f"not a percentage: {text!r}")
    rate = money.parse(text)
    if not 0 < rate <= 10000:
        raise StockroomError("the percentage must be above 0 and at most 100")
    return rate


def add(store, code: str, percent: str, expires: str | None = None, min_total: str | None = None) -> Coupon:
    code = code.strip().upper()
    if not code:
        raise StockroomError("a coupon needs a code")
    if code in store.coupons:
        raise StockroomError(f"{code} exists already")
    try:
        day = date.fromisoformat(expires).isoformat() if expires else ""
    except ValueError as error:
        raise StockroomError(f"not a date: {expires!r}") from error
    coupon = Coupon(code, _rate(percent), day, money.parse(min_total) if min_total else 0)
    store.coupons[code] = coupon
    return coupon


def used(store, code: str) -> int:
    return sum(1 for order in store.orders.values() if order.coupon == code and order.status != CANCELLED)


def amount_off(store, code: str, amount: int) -> tuple[str, int]:
    """(code, cents off) for an amount after quantity discounts; refused when the coupon does not apply."""
    code = code.strip().upper()
    if code not in store.coupons:
        raise StockroomError(f"unknown coupon: {code}")
    coupon = store.coupons[code]
    if coupon.expires and clock.now().date() > date.fromisoformat(coupon.expires):
        raise StockroomError(f"coupon {code} expired on {coupon.expires}")
    if amount < coupon.min_total:
        raise StockroomError(f"coupon {code} needs an order of {money.format(coupon.min_total)}")
    return code, money.percent(amount, coupon.rate)
