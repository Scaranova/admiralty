# cards

Extension `.cards`. Status: planned.

Blocks of `Field: value` lines, one block per product, separated by one blank line, for label printers:

    SKU: BOLT-8
    Name: Bolt 8 mm
    Price: 0.35
    Tag: hardware
    Tag: metal
    Threshold: 20

`Tag` is repeated, `Threshold` left out when there is none. Fields are written in this order; when reading, `SKU` must come
first in a block and the others may come in any order. Several blank lines count as one separator. A value longer than 60
characters is continued on the next lines, each starting with two spaces: every line carries at most 60 characters of the
value, cut anywhere, and the pieces are joined without adding anything.

Errors: a block that does not start with `SKU`, an unknown field, a field other than `Tag` given twice, a continuation with
nothing to continue; a block without `Name` or `Price` is an error on its first line.

The products are written in the order given. `loads(dumps(products)) == products` for every list of products whose fields
follow the rules below. Bad input raises `StockroomError` with a message starting with `line N: `, N counted from 1.
An empty file (or one with only blank lines) is an empty list, unless said otherwise.

Field rules: a SKU is made of letters, digits, `-` and `_`. A name is not empty, has no line break and no space at its ends.
A tag is made of letters, digits and `-`. A price is zero or more cents, a threshold zero or more.
