"""Goods sent back by customers, see docs/returns.md."""

from collections import defaultdict
from datetime import timedelta

from . import StockroomError, audit, clock, config, money, orders, pricing
from .models import SHIPPED, Return


def returned(store, order, sku: str) -> int:
    """Units of this product that came back from this order already."""
    return sum(back.quantity for back in store.returns if back.order == order.id and back.sku == sku)


def refund_for(store, order, sku: str, quantity: int, damaged: bool) -> int:
    lines = [line for line in order.lines if line.sku == sku]
    paid = sum(line.gross - pricing.line_discount(line) for line in lines)
    units = sum(line.quantity for line in lines)
    amount = (2 * paid * quantity + units) // (2 * units)
    amount += pricing.tax(amount, order.region)
    if not damaged:
        amount -= money.percent(amount, config.get(store, "restocking_fee_bp"))
    return amount


def create(store, order_id: int, sku: str, quantity: int, damaged: bool = False) -> Return:
    order = store.order(order_id)
    if order.status != SHIPPED:
        raise StockroomError(f"order {order.id} is {order.status}")
    if clock.now() - clock.parse(order.shipped) > timedelta(days=config.get(store, "return_days")):
        raise StockroomError(f"order {order.id} is too old to be returned")
    shipped = orders.quantities(order)
    if sku not in shipped:
        raise StockroomError(f"order {order.id} has no {sku}")
    left = shipped[sku] - returned(store, order, sku)
    if not 0 < quantity <= left:
        raise StockroomError(f"{sku}: {left} can still come back")
    refund = refund_for(store, order, sku, quantity, damaged)
    back = Return(len(store.returns) + 1, order.id, sku, quantity, damaged, refund, clock.stamp(clock.now()))
    store.returns.append(back)
    if not damaged:
        store.level(sku).on_hand += quantity
    audit.record(store, "return.created", id=back.id, order=order.id, sku=sku, quantity=quantity, refund=refund)
    return back


def refunds_by_month(store) -> list[tuple[str, int]]:
    months: dict[str, int] = defaultdict(int)
    for back in store.returns:
        months[back.created[:7]] += back.refund
    return sorted(months.items())
