# ini

Extension `.ini`. Status: planned.

One section per product, named after the SKU, a blank line between two sections:

    [BOLT-8]
    name = Bolt 8 mm
    price = 0.35
    tags = hardware, metal
    threshold = 20

`tags` and `threshold` are left out when empty or absent. Keys are written in this order and read in any order. Lines
starting with `;` or `#` are comments. The value is everything after the first `=`, without the spaces around it.

A key outside a section, an unknown key, a key or a section given twice is an error on its line. A section without `name` or
`price` is an error on the section's line.

The products are written in the order given. `loads(dumps(products)) == products` for every list of products whose fields
follow the rules below. Bad input raises `StockroomError` with a message starting with `line N: `, N counted from 1.
An empty file (or one with only blank lines) is an empty list, unless said otherwise.

Field rules: a SKU is made of letters, digits, `-` and `_`. A name is not empty, has no line break and no space at its ends.
A tag is made of letters, digits and `-`. A price is zero or more cents, a threshold zero or more.
