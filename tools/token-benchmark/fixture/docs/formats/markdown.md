# markdown

Extension `.md`. Status: planned.

A table, to paste in a wiki:

    | SKU | Name | Price | Tags | Threshold |
    |---|---|---:|---|---:|
    | BOLT-8 | Bolt 8 mm | 0.35 | hardware, metal | 20 |

An empty cell is written as one space between its bars (`| |`). In a cell `|` is written `\|` and a backslash `\\`. When
reading, lines before the table (the first line that starts with `|`) are ignored, and the table ends at the first line that
does not start with `|`. Its two first lines must be the header and the separator exactly as shown, otherwise an error on the
line at fault. A row without five cells is an error. A file without a table is an empty list; `dumps([])` writes the header and
the separator.

The products are written in the order given. `loads(dumps(products)) == products` for every list of products whose fields
follow the rules below. Bad input raises `StockroomError` with a message starting with `line N: `, N counted from 1.
An empty file (or one with only blank lines) is an empty list, unless said otherwise.

Field rules: a SKU is made of letters, digits, `-` and `_`. A name is not empty, has no line break and no space at its ends.
A tag is made of letters, digits and `-`. A price is zero or more cents, a threshold zero or more.
