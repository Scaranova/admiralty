# jsonl

Extension `.jsonl`. Status: planned.

One JSON object per line, keys in this order: `sku`, `name`, `price` (cents, an integer), `tags` (a list), `threshold`
(an integer; the key is left out when the product has none). Characters outside ASCII are written as they are.

Blank lines are skipped, but counted. An unknown key, a missing `sku`, `name` or `price`, or a value of the wrong type is an
error; `true` is not an integer. `tags` may be missing: no tags.

The products are written in the order given. `loads(dumps(products)) == products` for every list of products whose fields
follow the rules below. Bad input raises `StockroomError` with a message starting with `line N: `, N counted from 1.
An empty file (or one with only blank lines) is an empty list, unless said otherwise.

Field rules: a SKU is made of letters, digits, `-` and `_`. A name is not empty, has no line break and no space at its ends.
A tag is made of letters, digits and `-`. A price is zero or more cents, a threshold zero or more.
