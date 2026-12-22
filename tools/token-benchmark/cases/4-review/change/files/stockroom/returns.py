"""Goods sent back by customers, see docs/returns.md."""

from collections import defaultdict
from datetime import timedelta

from . import StockroomError, clock, config, orders, pricing
from .models import Return


def refund_for(store, order, sku: str, quantity: int, damaged: bool) -> int:
    unit = next(line.unit_price for line in order.lines if line.sku == sku)
    amount = quantity * unit
    amount += pricing.tax(amount, order.region)
    if not damaged:
        amount -= int(amount * (config.get(store, "restocking_fee_bp") / 10000))
    return amount


def create(store, order_id: int, sku: str, quantity: int, damaged: bool = False) -> Return:
    order = store.order(order_id)
    shipped = orders.quantities(order)
    if sku not in shipped:
        raise StockroomError(f"order {order.id} has no {sku}")
    if not 0 < quantity <= shipped[sku]:
        raise StockroomError(f"{sku}: {shipped[sku]} were shipped")
    if clock.now() - clock.parse(order.created) > timedelta(days=config.get(store, "return_days")):
        raise StockroomError(f"order {order.id} is too old to be returned")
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
