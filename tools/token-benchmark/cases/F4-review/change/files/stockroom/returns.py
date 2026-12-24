"""Goods sent back by customers, see docs/returns.md."""

from collections import defaultdict
from datetime import timedelta

from . import StockroomError, clock, config, money, pricing
from .models import SHIPPED, Return


def returned(store, sku: str) -> int:
    """Units of this product that came back already."""
    return sum(back.quantity for back in store.returns if back.sku == sku)


def refund_for(store, order, sku: str, quantity: int, damaged: bool) -> int:
    line = next(line for line in order.lines if line.sku == sku)
    price = store.product(sku).price
    unit = price - money.percent(price, pricing.tier_rate(line.quantity))
    amount = quantity * unit
    amount += pricing.tax(amount, order.region)
    if not damaged:
        amount -= money.percent(amount, config.get(store, "restocking_fee_bp"))
    return amount


def create(store, order_id: int, sku: str, quantity: int, damaged: bool = False) -> Return:
    order = store.order(order_id)
    age = clock.now() - clock.parse(order.shipped)
    if order.status != SHIPPED:
        raise StockroomError(f"order {order.id} is {order.status}")
    if age > timedelta(days=config.get(store, "return_days")):
        raise StockroomError(f"order {order.id} is too old to be returned")
    line = next((line for line in order.lines if line.sku == sku), None)
    if line is None:
        raise StockroomError(f"order {order.id} has no {sku}")
    left = line.quantity - returned(store, sku)
    if not 0 < quantity <= left:
        raise StockroomError(f"{sku}: {left} can still come back")
    refund = refund_for(store, order, sku, quantity, damaged)
    back = Return(len(store.returns) + 1, order.id, sku, quantity, damaged, refund, clock.stamp(clock.now()))
    store.returns.append(back)
    store.level(sku).on_hand += quantity
    return back


def refunds_by_month(store) -> list[tuple[str, int]]:
    months: dict[str, int] = defaultdict(int)
    for back in store.returns:
        months[store.order(back.order).shipped[:7]] += back.refund
    return sorted(months.items())
