# xml

Extension `.xml`. Status: planned.

    <?xml version="1.0" encoding="utf-8"?>
    <products>
      <product sku="BOLT-8" price="0.35" threshold="20">
        <name>Bolt 8 mm</name>
        <tag>hardware</tag>
        <tag>metal</tag>
      </product>
    </products>

Indented with two spaces as shown, a line break at the end; no products: `<products>` and `</products>` on two lines.
`threshold` is left out when the product has none. An empty file is an error on line 1. Text that is not well-formed XML is
an error on the line the parser reports; a wrong root, a missing attribute or name, or a bad amount may be reported as
`line 1: ` whatever its place.

The products are written in the order given. `loads(dumps(products)) == products` for every list of products whose fields
follow the rules below. Bad input raises `StockroomError` with a message starting with `line N: `, N counted from 1.
An empty file (or one with only blank lines) is an empty list, unless said otherwise.

Field rules: a SKU is made of letters, digits, `-` and `_`. A name is not empty, has no line break and no space at its ends.
A tag is made of letters, digits and `-`. A price is zero or more cents, a threshold zero or more.
