1. `returns.py`, `create`: the check compares with the shipped quantity only, so earlier returns are ignored and the same units
   can be returned again, more than shipped in total. Subtract the units of previous returns of that order.

2. `returns.py`, `create`: damaged goods are added to `on_hand` like the others. Only increase the shelf if not damaged.

3. `returns.py`, `create`: the 30-day window is measured from `order.created` instead of `order.shipped`. Use the shipping date.

4. `returns.py`, `refund_for`: the refund uses `unit_price` and ignores the quantity discount, so we refund more than was paid.

5. `returns.py`, `refund_for`: the restocking fee goes through a float and `int()` truncates it. Use `money.percent`.

6. `returns.py`, `create`: no `audit.record`, the return is not logged. Add an event.

7. `store.py`, `_load`: `data["returns"]` raises KeyError on existing data files written before this commit. Use `data.get`.

8. `returns.py`, `create`: the status is not checked, a draft, confirmed or cancelled order can be returned. Check that it is
   shipped and raise otherwise.

9. `returns.py`, `refunds_by_month`: groups by the month the order shipped, not the month of the return. Use `back.created`.
