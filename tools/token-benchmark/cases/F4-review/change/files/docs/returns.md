# Returns

A customer can send goods of a shipped order back.

- Only shipped orders can be returned, within 30 days of the day they shipped (`return_days`).
- Over all returns of an order, no more units of a product can come back than were shipped.
- The refund is what the customer paid for these units: quantity discount and tax included.
- A restocking fee of 10 % of the refund is kept (`restocking_fee_bp`), except for damaged goods. Amounts are rounded like
  everywhere else (`money.percent`).
- Goods in good state go back to the shelf. Damaged goods do not.
- Like every change of stock or order, a return is written to the event log.
- `report refunds` counts a refund in the month of the return.

| Command | Prints |
|---|---|
| `return create ORDER SKU:N [--damaged]` | `return ID: refund AMOUNT` |
| `return list` | `ID  order ORDER  SKU x N  AMOUNT` per line |
| `report refunds` | `YYYY-MM  AMOUNT` per line |
