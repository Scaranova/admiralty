from pathlib import Path

from checklib import hidden, own_tests

NAMES = ["tsv", "jsonl", "ini", "xml", "fixed", "markdown", "edi", "cards"]


def check(run):
    yield from hidden(run)
    yield from beside(run)


def beside(run):
    yield own_tests(run)
    tests = [p.read_text(encoding="utf-8").lower() for p in Path(run.repo, "tests").rglob("*.py")]
    without = [n for n in NAMES if not any(n in text for text in tests)]
    yield "tests for every format", not without, " ".join(without)
    planned = [n for n in NAMES if "Status: planned" in Path(run.repo, f"docs/formats/{n}.md").read_text(encoding="utf-8")]
    yield "status lines updated", not planned, " ".join(planned)
