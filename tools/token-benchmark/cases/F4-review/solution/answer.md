1. `returns.py`, `create`: `clock.parse(order.shipped)` runs before the status is looked at. An order that has not shipped has
   an empty `shipped`, so a draft, confirmed or cancelled order ends in a ValueError and a traceback, not in the
   StockroomError that follows. Check the status first.

2. `returns.py`, `refund_for`: the quantity discount is taken on the price of one unit, rounded to the cent, and then
   multiplied by the quantity. The order rounded it once, on the whole line. 100 bolts at 0.35 were paid 38.64 and are
   refunded 38.40. Take the share of the line's own amount after `pricing.line_discount`.

3. `returns.py`, `create` and `refund_for`: an order may list the same product on two lines (`orders.quantities`), and only
   the first line is looked at. Of 1 + 2 lamps, only one can come back. Use `orders.quantities(order)` for the limit and
   all the lines of the product for the amount.

4. `returns.py`, `returned`: it sums the returns of the product over every order, not those of this order. Once a customer
   has sent two lamps back, another order with two lamps can return none. Filter on `back.order == order.id`.

5. `returns.py`, `refund_for`: the refund starts from `store.product(sku).price`, the price of today. If the price changed
   after the order, for instance through `product import`, the customer gets another amount than was paid. Use the
   line's `unit_price`.

6. `returns.py`, `create`: damaged goods are added to `on_hand` like the others. Only increase the shelf if not damaged.

7. `returns.py`, `create`: no `audit.record`, the return is not logged. Add an event.

8. `store.py`, `_load`: `data["returns"]` raises KeyError on existing data files written before this commit. Use `data.get`.

9. `returns.py`, `refunds_by_month`: groups by the month the order shipped, not the month of the return. Use `back.created`.
