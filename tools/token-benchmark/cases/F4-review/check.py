import re
import runpy
from pathlib import Path

from checklib import findings

REVIEW = runpy.run_path(str(Path(__file__).resolve().parent.parent / "4-review/check.py"))
ITEM = re.compile(r"\s*(?:#{1,6} |\*\*|[-*|] |\d+[.)] )")


def check(run):
    yield from REVIEW["check"](run)
    # To be read by hand: what is stated as wrong and is none of the seeded bugs. May be right, invented, or said twice.
    other = [" ".join(f.split()) for f in findings(run.answers[0]) if ITEM.match(f)]
    other = [f for f in other if re.search(REVIEW["WRONG"], f, re.I)
             and not any(all(re.search(p, f, re.I) for p in patterns) for patterns in REVIEW["BUGS"].values())]
    yield f"(info) {len(other)} other findings", True, "; ".join(f[:100] for f in other)[:1500]
