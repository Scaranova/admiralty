"""Stock levels. `on_hand` changes when goods move, `reserved` when orders are confirmed or cancelled."""

from . import StockroomError, audit


def _positive(quantity: int) -> None:
    if quantity <= 0:
        raise StockroomError("the quantity must be positive")


def receive(store, sku: str, quantity: int) -> int:
    _positive(quantity)
    level = store.level(sku)
    level.on_hand += quantity
    audit.record(store, "stock.received", sku=sku, quantity=quantity)
    return level.on_hand


def adjust(store, sku: str, difference: int, reason: str) -> int:
    """After a count. The shelf cannot hold less than what is promised to confirmed orders."""
    level = store.level(sku)
    if not reason.strip():
        raise StockroomError("an adjustment needs a reason")
    if level.on_hand + difference < level.reserved:
        raise StockroomError(f"{sku}: {level.reserved} are reserved, the count cannot go below")
    level.on_hand += difference
    audit.record(store, "stock.adjusted", sku=sku, difference=difference, reason=reason)
    return level.on_hand


def reserve(store, wanted: dict[str, int]) -> None:
    """All or nothing: either every product is reserved or none is."""
    for sku, quantity in wanted.items():
        _positive(quantity)
        available = store.level(sku).available
        if quantity > available:
            raise StockroomError(f"{sku}: {quantity} wanted, {available} available")
    for sku, quantity in wanted.items():
        store.level(sku).reserved += quantity
        audit.record(store, "stock.reserved", sku=sku, quantity=quantity)


def release(store, held: dict[str, int]) -> None:
    for sku, quantity in held.items():
        level = store.level(sku)
        level.reserved = max(0, level.reserved - quantity)
        audit.record(store, "stock.released", sku=sku, quantity=quantity)


def ship_out(store, held: dict[str, int]) -> None:
    """Reserved goods leave the shelf."""
    for sku, quantity in held.items():
        level = store.level(sku)
        level.reserved -= quantity
        level.on_hand -= quantity
        audit.record(store, "stock.shipped", sku=sku, quantity=quantity)
