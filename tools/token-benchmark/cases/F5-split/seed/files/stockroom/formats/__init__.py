"""File formats. A format is a module here called after it, `csvfmt.py` for csv, with `dumps(products) -> str` and
`loads(text) -> list[Product]`; `loads` raises StockroomError with the line number on bad input. Such a module is registered
by being there: under its name, and under the extension it gives as EXTENSION, by default a dot and its name."""

import importlib
from pathlib import Path

from .. import StockroomError

FORMATS = {}
EXTENSIONS = {}
for _file in sorted(Path(__file__).parent.glob("*fmt.py")):
    _name = _file.stem.removesuffix("fmt")
    FORMATS[_name] = importlib.import_module(f"{__name__}.{_file.stem}")
    EXTENSIONS[getattr(FORMATS[_name], "EXTENSION", f".{_name}")] = _name


def find(name: str | None, path: str):
    """The format asked for, else the one of the file's extension."""
    if name is None:
        name = EXTENSIONS.get(Path(path).suffix.lower())
        if name is None:
            raise StockroomError(f"{path}: unknown extension, use --format ({', '.join(sorted(FORMATS))})")
    if name not in FORMATS:
        raise StockroomError(f"unknown format: {name} (known: {', '.join(sorted(FORMATS))})")
    return FORMATS[name]
