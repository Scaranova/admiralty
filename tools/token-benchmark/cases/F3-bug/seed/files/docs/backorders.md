# Backorders

An order for more than there is does not fail when it is confirmed: it waits, and gets its goods when they come in.

- An order gets all its goods at once or none. As long as it waits, nothing is reserved for it and it cannot be shipped.
- First confirmed, first served. As long as an order waits, no order confirmed after it gets units of a product that is on it,
  even if this leaves goods on the shelf. An order that has no product in common with those before it does not wait for them.
- Two orders confirmed in the same second are served by their numbers.
- Waiting orders are looked at whenever goods become available or an order is cancelled: `stock receive`, `stock adjust` and
  `order cancel` print a line for each order that got its goods.
- Cancelling an order that waits is free.
- `order show` has a line `awaiting: SKU SKU` for an order that had to wait: the products that were short on the day it was
  confirmed. An order that only had to wait for its turn has no such line.
