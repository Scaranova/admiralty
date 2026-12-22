# edi

Extension `.edi`. Status: planned.

Segments for the exchange with suppliers. A segment ends with `'` and a line break, its elements are separated by `+`:

    HDR+PRODUCTS+2'
    PRD+BOLT-8+Bolt 8 mm+35'
    TAG+hardware'
    TAG+metal'
    MIN+20'
    PRD+NUT-8+Nut 8 mm+12'
    END+2'

`HDR` and `END` carry the number of products. `PRD`: SKU, name, price in cents. `TAG` (one per tag) and `MIN` (the threshold,
left out when there is none) belong to the `PRD` before them, tags first. In an element, `?` is written `??`, `+` is `?+` and
`'` is `?'`.

One segment per line. Errors: a missing `HDR` (line 1, also for an empty file), a wrong count in `HDR` or `END` (on the line of
that segment), a missing `END` (on the last line), anything after `END`, an unknown segment, a wrong number of elements, `TAG`
or `MIN` before the first `PRD`, a segment without its `'`.

The products are written in the order given. `loads(dumps(products)) == products` for every list of products whose fields
follow the rules below. Bad input raises `StockroomError` with a message starting with `line N: `, N counted from 1.
An empty file (or one with only blank lines) is an empty list, unless said otherwise.

Field rules: a SKU is made of letters, digits, `-` and `_`. A name is not empty, has no line break and no space at its ends.
A tag is made of letters, digits and `-`. A price is zero or more cents, a threshold zero or more.
