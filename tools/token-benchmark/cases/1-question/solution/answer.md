`orders.cancel` handles it. For a confirmed order it calls `inventory.release`, which lowers the `reserved` count of each
product; `on_hand` does not change, so the units are available again. A `stock.released` event is logged.

The fee comes from `orders.cancellation_fee`: free up to 24 hours after confirmation (`free_cancel_hours`), then 5 % of the
order's total (`cancel_fee_bp` = 500 basis points), at most 75.00 (`cancel_fee_max` = 7500 cents).

To change them, put the names under `settings` in the JSON data file, or set `STOCKROOM_FREE_CANCEL_HOURS`,
`STOCKROOM_CANCEL_FEE_BP` or `STOCKROOM_CANCEL_FEE_MAX`; the environment variable wins.
