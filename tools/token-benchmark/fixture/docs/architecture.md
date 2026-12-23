# Architecture

| Module | Role |
|---|---|
| `models.py` | Plain dataclasses (`Product`, `Level`, `Order`, `Line`), to and from dictionaries |
| `money.py` | Amounts are integers in cents; parsing, formatting, percentages |
| `store.py` | Loads and saves the JSON file; the only module that touches it |
| `config.py` | Settings: defaults, then the `settings` of the data file, then `STOCKROOM_*` variables |
| `clock.py` | The current time, in UTC; `STOCKROOM_NOW` fixes it for tests |
| `inventory.py` | Stock levels: receive, reserve, release, ship out, adjust |
| `pricing.py` | Quantity discounts and tax |
| `orders.py` | Life of an order: draft, confirmed, shipped or cancelled |
| `reports.py` | Read-only figures for the CLI |
| `search.py` | Product search |
| `importer.py` | Products and stock movements from files |
| `formats/` | One module per file format, found through a registry |
| `audit.py` | The event log |
| `cli.py` | Command line; prints, never computes |

Rules of the house:

- Amounts are cents (`int`). Never use floats for money.
- `on_hand` is what stands on the shelf, `reserved` what confirmed orders hold of it. What can be sold is
  `Level.available`.
- Errors meant for the user are `StockroomError`; the CLI prints them on stderr and exits with 1.
- Every change of stock or order goes through `audit.record`.
- Every module has its tests in `tests/`, every command its line in `docs/cli.md`.
