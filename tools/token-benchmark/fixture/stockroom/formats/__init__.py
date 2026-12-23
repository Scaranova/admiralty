"""File formats. A format is a module with `dumps(products) -> str` and `loads(text) -> list[Product]`, registered here
under its name and its extensions. `loads` raises StockroomError with the line number on bad input."""

from pathlib import Path

from .. import StockroomError
from . import csvfmt

FORMATS = {"csv": csvfmt}
EXTENSIONS = {".csv": "csv"}


def find(name: str | None, path: str):
    """The format asked for, else the one of the file's extension."""
    if name is None:
        name = EXTENSIONS.get(Path(path).suffix.lower())
        if name is None:
            raise StockroomError(f"{path}: unknown extension, use --format ({', '.join(sorted(FORMATS))})")
    if name not in FORMATS:
        raise StockroomError(f"unknown format: {name} (known: {', '.join(sorted(FORMATS))})")
    return FORMATS[name]
