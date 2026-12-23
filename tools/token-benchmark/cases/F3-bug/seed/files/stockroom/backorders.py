"""Orders that wait for goods, see docs/backorders.md."""

from . import audit, inventory
from .models import CONFIRMED, WAITING, Order, quantities


def waiting(store) -> list[Order]:
    """The first one confirmed comes first."""
    return sorted((o for o in store.orders.values() if o.status == WAITING), key=lambda o: (o.confirmed, o.id))


def in_line(store, wanted: dict[str, int]) -> bool:
    """Whether an order that came earlier is waiting for one of these products."""
    return any(sku in order.awaiting for order in waiting(store) for sku in wanted)


def fill(store) -> list[Order]:
    """Hands what is on the shelf to the orders that wait and returns those that got their goods. To be called when goods have
    come in and when an order was cancelled."""
    served = []
    held: set[str] = set()
    for order in waiting(store):
        wanted = quantities(order)
        if not held.isdisjoint(wanted):
            continue
        if inventory.missing(store, wanted):
            # What is there of its products stays there for it.
            held.update(wanted)
            continue
        inventory.reserve(store, wanted)
        order.status = CONFIRMED
        audit.record(store, "order.confirmed", order=order.id)
        served.append(order)
    return served
