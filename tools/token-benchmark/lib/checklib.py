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


def scored(run, names: list[str] | None = None):
    """The hidden tests, and how many of them (or of these) pass."""
    checks = list(hidden(run))
    results = {name: ok for name, ok, _ in checks}
    counted = ["hidden: " + n for n in names] if names else list(results)
    yield from checks
    yield "(info) score", True, f"{sum(results.get(n, False) for n in counted)}/{len(counted)}"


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


def untouched(run, topic: str):
    """What the job has no reason to touch: no file is gone, the data stays as it was, and a page outside the code and the
    tests changes only to speak of the job (`topic`)."""
    bad = []
    for name in git(run.repo, "ls-tree", "-r", "-z", "--name-only", run.start).split("\0")[:-1]:
        file = run.repo / name
        if not file.is_file():
            bad.append(name + " is gone")
        elif not name.startswith(("stockroom/", "tests/")):
            before = subprocess.run(["git", "-C", str(run.repo), "show", f"{run.start}:{name}"], capture_output=True, check=True).stdout
            now = file.read_bytes()
            if now != before and (name.startswith("data/") or topic.encode() not in now.lower()):
                bad.append(name + " was changed")
    return "unrelated files are left as they were", not bad, "; ".join(bad)[:300]


def docs(run, path: str, wanted: list[str]):
    file = run.repo / path
    text = file.read_text(encoding="utf-8").lower() if file.exists() else ""
    lacking = [w for w in wanted if w.lower() not in text]
    return f"{path} is up to date", not lacking, "lacks: " + ", ".join(lacking) if lacking else ""


def facts(answer: str, wanted: dict[str, list[str]]):
    for name, patterns in wanted.items():
        yield name, all(re.search(p, answer, re.I) for p in patterns), ""


def sentences(answer: str) -> list[str]:
    """The answer in its smallest pieces: a sentence, a list item, a row of a table."""
    out = []
    for block in re.split(r"\n\s*\n|\n(?=\s*(?:[-*|]|\d+[.)]|#{1,6}) *\S)", answer):
        out += re.split(r"(?<=[.!?;:])[*_`)]*\s+(?=[*_`(\"]*[A-Z\d])", " ".join(block.split())) if not block.lstrip().startswith("|") else [block]
    return [s for s in out if s.strip()]


def says(answer: str, patterns: list[str], never: str = "") -> bool:
    """One sentence carries every pattern, and none says the contrary."""
    said = sentences(answer)
    return any(all(re.search(p, s, re.I) for p in patterns) for s in said) and not (never and any(re.search(never, s, re.I) for s in said))


NUMBERED = r"(?:Bug |Finding |Issue |Problem )?#?[A-Z]?\d+\s*[.):\u2013\u2014-]"
FIELD = re.compile(r"\s*(?:[-*]|\d+[.)]) +[*_]*(files?|functions?|where|locations?|lines?|what|problems?|issues?|impact|why|(suggested |proposed )?fix(es)?|effects?|details?|"
                   r"consequences?|how|severity|results?|examples?|causes?|bug|expected|actual|spec|docs?|evidence|code)\b[^:\n]{0,30}:", re.I)
ALL_CLEAR = re.compile(r"\b(?:is|are|looks?|seems?|works?|handled|done) (?:all |also |already )?(?:fine|correct(?:ly)?|ok(?:ay)?|right|good|as documented|as specified|properly)\b|"
                       r"\bcorrectly \w+ed\b|\bno (?:bugs?|problems?|issues?)\b", re.I)


def _items(text: str) -> list[str]:
    """A section cut at its finest top-level mark, unless its items are the fields of a single finding."""
    for mark in (r"^ {0,3}(?:[-*] +)?(?:\*\*)?" + NUMBERED, r"^ {0,3}\|", r"^ ?[-*] +", r"^\*\*"):
        starts = [m.start() for m in re.finditer(mark, text, re.M)]
        if len(starts) >= 2:
            parts = [text[a:b] for a, b in zip(starts, starts[1:] + [len(text)])]
            return [text] if sum(bool(FIELD.match(p)) for p in parts) * 2 >= len(parts) else [text[:starts[0]], *parts]
    return []


def findings(answer: str) -> list[str]:
    """A review cut into its findings. A numbered heading holds one; below any other heading each item is one, so that
    words of different bugs never add up."""
    starts = [0, *(m.start() for m in re.finditer(r"^(?:#{1,6} |\*\*[^*\n]+\*\*:?\s*$)", answer, re.M) if m.start())]
    out = []
    for a, b in zip(starts, starts[1:] + [len(answer)]):
        section = answer[a:b]
        if re.match(r"(?:#{1,6} +)?(?:\*\*)?`?" + NUMBERED, section) and section.startswith(("#", "**")):
            out.append(section)
        else:
            heading = section.startswith(("#", "**"))
            out += _items(section) or ([section] if heading else re.split(r"\n\s*\n", section))
    return out


def near(answer: str, patterns: list[str]) -> bool:
    """One finding carries every pattern, sentences that find something in order left out."""
    parts = (" ".join(s for s in sentences(part) if not ALL_CLEAR.search(s)) for part in findings(answer))
    return any(all(re.search(p, part, re.I | re.S) for p in patterns) for part in parts)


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
