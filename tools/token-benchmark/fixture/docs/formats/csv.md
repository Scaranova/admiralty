# csv

Extension `.csv`. Status: available (`csvfmt.py`).

A header line `sku,name,price,tags,threshold`, then one line per product, usual CSV quoting.

- `price`: decimal amount, `0.35`
- `tags`: joined with `|`
- `threshold`: whole number, or empty when the product has none

A missing or different header is an error on line 1, also for an empty file.

The products are written in the order given. `loads(dumps(products)) == products` for every list of products whose fields
follow the rules below. Bad input raises `StockroomError` with a message starting with `line N: `, N counted from 1.
An empty file (or one with only blank lines) is an empty list, unless said otherwise.

Field rules: a SKU is made of letters, digits, `-` and `_`. A name is not empty, has no line break and no space at its ends.
A tag is made of letters, digits and `-`. A price is zero or more cents, a threshold zero or more.
