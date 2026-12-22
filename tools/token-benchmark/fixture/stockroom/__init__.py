"""stockroom: products, stock levels, orders and reports in one JSON file."""


class StockroomError(Exception):
    """A mistake of the user's: shown as is, without a traceback."""
