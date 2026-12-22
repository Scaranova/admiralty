"""The life of an order: draft -> confirmed -> shipped, or cancelled before it ships."""

from collections import Counter
from datetime import timedelta

from . import StockroomError, audit, clock, config, inventory, money, pricing
from .models import CANCELLED, CONFIRMED, DRAFT, SHIPPED, Line, Order


def quantities(order: Order) -> dict[str, int]:
    """Per product: an order may list the same one twice."""
    total: Counter = Counter()
    for line in order.lines:
        total[line.sku] += line.quantity
    return dict(total)


def create(store, customer: str, wanted: list[tuple[str, int]], region: str | None = None) -> Order:
    if not customer.strip():
        raise StockroomError("an order needs a customer")
    if not wanted:
        raise StockroomError("an order needs at least one line")
    lines = []
    for sku, quantity in wanted:
        if quantity <= 0:
            raise StockroomError(f"{sku}: the quantity must be positive")
        lines.append(Line(sku, quantity, store.product(sku).price))
    region = region or config.get(store, "region")
    order = Order(store.next_order_id(), customer, lines, region, clock.stamp(clock.now()))
    order.discount = pricing.discount(lines)
    order.tax = pricing.tax(order.subtotal - order.discount, region)
    store.orders[order.id] = order
    audit.record(store, "order.created", order=order.id, total=order.total)
    return order


def _expect(order: Order, *allowed: str) -> None:
    if order.status not in allowed:
        raise StockroomError(f"order {order.id} is {order.status}")


def confirm(store, order_id: int) -> Order:
    order = store.order(order_id)
    _expect(order, DRAFT)
    inventory.reserve(store, quantities(order))
    order.status = CONFIRMED
    order.confirmed = clock.stamp(clock.now())
    audit.record(store, "order.confirmed", order=order.id)
    return order


def ship(store, order_id: int) -> Order:
    order = store.order(order_id)
    _expect(order, CONFIRMED)
    inventory.ship_out(store, quantities(order))
    order.status = SHIPPED
    order.shipped = clock.stamp(clock.now())
    audit.record(store, "order.shipped", order=order.id)
    return order


def cancellation_fee(store, order: Order) -> int:
    if order.status != CONFIRMED:
        return 0
    age = clock.now() - clock.parse(order.confirmed)
    if age <= timedelta(hours=config.get(store, "free_cancel_hours")):
        return 0
    fee = money.percent(order.total, config.get(store, "cancel_fee_bp"))
    return min(fee, config.get(store, "cancel_fee_max"))


def cancel(store, order_id: int) -> Order:
    order = store.order(order_id)
    _expect(order, DRAFT, CONFIRMED)
    order.fee = cancellation_fee(store, order)
    if order.status == CONFIRMED:
        inventory.release(store, quantities(order))
    order.status = CANCELLED
    order.cancelled = clock.stamp(clock.now())
    audit.record(store, "order.cancelled", order=order.id, fee=order.fee)
    return order
