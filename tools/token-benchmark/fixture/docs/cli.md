# Command line

`python3 -m stockroom [--db FILE] COMMAND`. The data file defaults to `stockroom.json`.

| Command | Effect | Prints |
|---|---|---|
| `product add SKU NAME PRICE [--tags a,b] [--threshold N]` | Creates a product | `added SKU` |
| `product list` | | `SKU  NAME  PRICE` per line |
| `product import FILE [--format F]` | Creates or updates products | `N products imported` |
| `product export FILE [--format F]` | Writes every product | `N products exported` |
| `stock receive SKU N` | Adds to the shelf | `SKU: X on hand` |
| `stock adjust SKU N REASON` | Corrects the shelf count by N (may be negative) | `SKU: X on hand` |
| `stock level SKU` | | `SKU: X on hand, Y reserved, Z available` |
| `order create CUSTOMER SKU:N... [--region R]` | Creates a draft | `order ID: TOTAL` |
| `order confirm ID` | Reserves the stock | `order ID confirmed` |
| `order ship ID` | Takes the goods off the shelf | `order ID shipped` |
| `order cancel ID` | Frees the stock | `order ID cancelled, fee FEE` |
| `order show ID` | | One line per field, one per order line |
| `report low-stock` | Products to buy again | `SKU  available Z, threshold T` per line |
| `report value` | Value of the shelf | `TOTAL` |
| `report sales` | Shipped orders by month | `YYYY-MM  N orders  TOTAL` per line |
| `report top [--limit N]` | Best sellers by quantity shipped | `SKU  N` per line |
| `search WORDS...` | Best match first | `SKU  NAME` per line |
| `log [--last N]` | The event log | `TIME  EVENT  DETAILS` per line |

Import and export pick the format from the file's extension unless `--format` is given.
