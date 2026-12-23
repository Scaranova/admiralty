"""Figures for the CLI. Nothing here changes the store."""

from collections import Counter, defaultdict

from . import config, orders
from .models import SHIPPED


def threshold(store, product) -> int:
    if product.threshold is not None:
        return product.threshold
    return config.get(store, "low_stock_threshold")


def low_stock(store) -> list[tuple[str, int, int]]:
    """(sku, available, threshold) of what can no longer be sold comfortably, the most urgent first."""
    low = []
    for product in store.products.values():
        level = store.level(product.sku)
        limit = threshold(store, product)
        if level.available < limit:
            low.append((product.sku, level.available, limit))
    return sorted(low, key=lambda row: (row[1] - row[2], row[0]))


def stock_value(store) -> int:
    return sum(store.level(p.sku).on_hand * p.price for p in store.products.values())


def sales_by_month(store) -> list[tuple[str, int, int]]:
    """(month, number of orders, total), by the month they shipped in."""
    months: dict[str, list[int]] = defaultdict(list)
    for order in store.orders.values():
        if order.status == SHIPPED:
            months[order.shipped[:7]].append(order.total)
    return [(month, len(totals), sum(totals)) for month, totals in sorted(months.items())]


def top_products(store, limit: int = 5) -> list[tuple[str, int]]:
    sold: Counter = Counter()
    for order in store.orders.values():
        if order.status == SHIPPED:
            sold.update(orders.quantities(order))
    return sorted(sold.items(), key=lambda row: (-row[1], row[0]))[:limit]
