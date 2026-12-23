# stockroom

A small stock and order keeper for a warehouse: products, stock levels, orders, reports. Python 3.10+, standard
library only, data in one JSON file.

    python3 -m stockroom --db shop.json product add BOLT-8 "Bolt 8 mm" 0.35 --tags hardware,metal
    python3 -m stockroom --db shop.json stock receive BOLT-8 500
    python3 -m stockroom --db shop.json order create "Acme" BOLT-8:120
    python3 -m stockroom --db shop.json order confirm 1

Commands: `docs/cli.md`. How the code is organised: `docs/architecture.md`. File formats: `docs/formats/`.

Run the tests with `python3 -m unittest`.
