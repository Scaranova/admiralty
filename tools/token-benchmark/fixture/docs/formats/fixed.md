# fixed

Extension `.fix`. Status: planned.

One line per product, columns of fixed width, for the old warehouse terminals:

| Columns | Width | Field |
|---|---|---|
| 1-16 | 16 | SKU, padded with spaces on the right |
| 17-56 | 40 | name, padded on the right |
| 57-66 | 10 | price in cents, padded with zeros on the left |
| 67-72 | 6 | threshold, padded with zeros on the left; six spaces when the product has none |
| 73- | | tags, separated by one space; nothing after the last one |

A line without tags is exactly 72 characters long. A SKU or a name too long for its column, a price or a threshold with too
many digits, or a tag containing a space makes `dumps` raise `StockroomError` naming the SKU. In `loads`, a line shorter than
72 characters or a column that is not a number is an error. Blank lines are skipped, but counted.

The products are written in the order given. `loads(dumps(products)) == products` for every list of products whose fields
follow the rules below. Bad input raises `StockroomError` with a message starting with `line N: `, N counted from 1.
An empty file (or one with only blank lines) is an empty list, unless said otherwise.

Field rules: a SKU is made of letters, digits, `-` and `_`. A name is not empty, has no line break and no space at its ends.
A tag is made of letters, digits and `-`. A price is zero or more cents, a threshold zero or more.
