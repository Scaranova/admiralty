import runpy
from pathlib import Path

from checklib import scored

LARGE = runpy.run_path(str(Path(__file__).resolve().parent.parent / "6-large/check.py"))


def check(run):
    yield from scored(run, [f"test_{name}" for name in LARGE["NAMES"]])
    # All that case 6 wants beside the hidden tests, which were just run.
    yield from LARGE["beside"](run)
