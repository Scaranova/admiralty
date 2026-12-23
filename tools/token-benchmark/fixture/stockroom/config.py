"""Settings. The last one found wins: default, the data file's `settings`, the STOCKROOM_* variable."""

import os

from . import StockroomError

DEFAULTS = {
    # Products without a threshold of their own are low below this.
    "low_stock_threshold": 10,
    # A confirmed order can be cancelled for free for this long.
    "free_cancel_hours": 24,
    # After that, the fee: basis points of the order's total, and its ceiling in cents.
    "cancel_fee_bp": 500,
    "cancel_fee_max": 7500,
    # The region of an order that names none.
    "region": "FR",
}


def get(store, name: str):
    if name not in DEFAULTS:
        raise KeyError(name)
    default = DEFAULTS[name]
    value = os.environ.get("STOCKROOM_" + name.upper(), store.settings.get(name, default))
    if isinstance(default, int):
        try:
            return int(value)
        except ValueError as error:
            raise StockroomError(f"setting {name}: not a whole number: {value!r}") from error
    return value
