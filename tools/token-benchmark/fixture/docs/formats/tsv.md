# tsv

Extension `.tsv`. Status: planned.

The same columns as CSV, header included, separated by tabs, without quoting. Inside a field a tab is written `\t`, a line
break `\n` and a backslash `\\`; any other character after a backslash is an error. Tags are joined with `|`.

A missing or different header is an error on line 1, also for an empty file. A wrong number of columns is an error.

The products are written in the order given. `loads(dumps(products)) == products` for every list of products whose fields
follow the rules below. Bad input raises `StockroomError` with a message starting with `line N: `, N counted from 1.
An empty file (or one with only blank lines) is an empty list, unless said otherwise.

Field rules: a SKU is made of letters, digits, `-` and `_`. A name is not empty, has no line break and no space at its ends.
A tag is made of letters, digits and `-`. A price is zero or more cents, a threshold zero or more.
