"""What the cases' check.py files are written with. A check yields (name, passed, detail)."""

import contextlib
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

LIB = Path(__file__).resolve().parent
# Runs one test module and prints {test: error or ""} as its last line.
RUNNER = """
import json, sys, unittest
suite = unittest.defaultTestLoader.loadTestsFromName(sys.argv[1]) if sys.argv[1:] else unittest.defaultTestLoader.discover(".")
names = []
def walk(s):
    for t in s:
        walk(t) if isinstance(t, unittest.TestSuite) else names.append(t.id())
walk(suite)
result = unittest.TextTestRunner(stream=sys.stderr).run(suite)
bad = {}
for t, trace in result.failures + result.errors:
    bad.setdefault(getattr(t, "test_case", t).id(), trace.strip().splitlines()[-1][:300])
print(json.dumps({n: bad.pop(n, "") for n in names} | bad))
"""


class Run:
    """What a side left behind: the repository, the commit it started from, the answer to each turn."""

    def __init__(self, case_dir, repo, start: str, answers: list[str]):
        self.case_dir, self.repo, self.start, self.answers = Path(case_dir), Path(repo), start, answers


def git(repo, *args) -> str:
    return subprocess.run(["git", "-C", str(repo), *args], capture_output=True, text=True, check=True).stdout


def _tests(repo, module: str | None = None, path: str = "") -> dict[str, str]:
    env = {k: v for k, v in os.environ.items() if not k.startswith("STOCKROOM_")}
    env |= {"PYTHONDONTWRITEBYTECODE": "1", "PYTHONPATH": path}
    try:
        done = subprocess.run([sys.executable, "-c", RUNNER, *([module] if module else [])], cwd=repo, env=env,
                              capture_output=True, text=True, timeout=120)
    except subprocess.TimeoutExpired:
        return {"the tests": "longer than 120 s"}
    try:
        return json.loads(done.stdout.strip().splitlines()[-1])
    except (IndexError, ValueError):
        return {"the tests": (done.stderr.strip().splitlines() or ["no result"])[-1][:300]}


def hidden(run):
    for name, error in _tests(run.repo, "hidden_test", f"{LIB}:{run.case_dir}").items():
        yield "hidden: " + name.rsplit(".", 1)[-1], not error, error


def own_tests(run):
    results = _tests(run.repo)
    bad = [f"{name}: {error}" for name, error in results.items() if error]
    return "the repository's own tests pass", bool(results) and not bad, "; ".join(bad)[:400]


@contextlib.contextmanager
def original(run):
    """The repository as it was before the job."""
    with tempfile.TemporaryDirectory() as folder:
        tar = subprocess.run(["git", "-C", str(run.repo), "archive", run.start], capture_output=True, check=True).stdout
        subprocess.run(["tar", "-x", "-C", folder], input=tar, check=True)
        yield Path(folder)


def more_tests(run):
    with original(run) as before:
        old, new = len(_tests(before)), len(_tests(run.repo))
    return "tests were added", new > old, f"{old} -> {new}"


def catches_the_bug(run):
    """The tests as they are now, on the code as it was: at least one must fail."""
    with original(run) as before:
        shutil.rmtree(before / "tests")
        shutil.copytree(run.repo / "tests", before / "tests", ignore=shutil.ignore_patterns("__pycache__"))
        failed = [name for name, error in _tests(before).items() if error]
    return "the new test fails on the old code", bool(failed), ", ".join(failed)[:300]


def unchanged(run):
    diff = git(run.repo, "diff", "--stat", run.start) + git(run.repo, "status", "--porcelain")
    return "no file was changed", not diff.strip(), diff.strip()[:300]


def docs(run, path: str, wanted: list[str]):
    file = run.repo / path
    text = file.read_text(encoding="utf-8").lower() if file.exists() else ""
    lacking = [w for w in wanted if w.lower() not in text]
    return f"{path} is up to date", not lacking, "lacks: " + ", ".join(lacking) if lacking else ""


def facts(answer: str, wanted: dict[str, list[str]]):
    for name, patterns in wanted.items():
        yield name, all(re.search(p, answer, re.I) for p in patterns), ""


def findings(answer: str) -> list[str]:
    """A review cut into its findings, by the first kind of mark it uses at least three times."""
    for mark in (r"^ ?(?:#{1,6} *|\*\*|[-*] +(?:\*\*)?)?(?:Bug |Finding )?#?\d+[.):]", r"^#{1,6} ", r"^\|", r"^[-*] ", r"^\*\*"):
        starts = [m.start() for m in re.finditer(mark, answer, re.M)]
        if len(starts) >= 3:
            return [answer[a:b] for a, b in zip(starts, starts[1:] + [len(answer)])]
    return re.split(r"\n\s*\n", answer)


def near(answer: str, patterns: list[str]) -> bool:
    """One finding carries every pattern."""
    return any(all(re.search(p, part, re.I | re.S) for p in patterns) for part in findings(answer))


def library():
    """The package of the repository under test, for hidden tests that call it directly."""
    sys.path.insert(0, os.getcwd())
    from stockroom import StockroomError, formats
    from stockroom.models import Product
    return StockroomError, formats, Product


class Cli(unittest.TestCase):
    """The command line as a user runs it: a process per command."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder, self.db = folder.name, os.path.join(folder.name, "shop.json")
        self.now = "2026-03-10T12:00:00Z"

    def cli(self, *words, code=0):
        # In this process: a hundred interpreters would take most of the check's time.
        sys.path.insert(0, os.getcwd())
        from unittest import mock
        from stockroom.cli import main
        out, err = io.StringIO(), io.StringIO()
        with mock.patch.dict(os.environ, {"STOCKROOM_NOW": self.now}), contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            try:
                result = main(["--db", self.db, *words])
            except SystemExit as stop:
                result = stop.code
        if code == 0:
            self.assertEqual(result, 0, f"{words}: {err.getvalue()}")
        else:
            self.assertNotEqual(result, 0, f"{words} should be refused")
        return out.getvalue()
