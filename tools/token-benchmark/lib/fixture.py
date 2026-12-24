"""The copy of the fixture a run works on, and the check of what it left."""

import hashlib
import importlib.util
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCORING = ("checklib.py", "fixture.py")      # decide a score in every case, beside the case's own check.py
WHO = {"GIT_AUTHOR_NAME": "Dev", "GIT_AUTHOR_EMAIL": "dev@example.invalid", "GIT_COMMITTER_NAME": "Dev",
       "GIT_COMMITTER_EMAIL": "dev@example.invalid", "GIT_AUTHOR_DATE": "2026-03-01T09:00:00Z", "GIT_COMMITTER_DATE": "2026-03-01T09:00:00Z"}


def cases() -> dict[str, dict]:
    found = {}
    for folder in sorted((ROOT / "cases").iterdir()):
        if (folder / "case.json").exists():
            found[folder.name.split("-")[0]] = {"name": folder.name, "dir": folder, **json.loads((folder / "case.json").read_text())}
    return found


def part(case: dict, name: str) -> Path:
    """A layer or file of a case: its own, else that of the case it builds on (`base` in case.json)."""
    own = case["dir"] / name
    return own if own.exists() or "base" not in case else ROOT / "cases" / case["base"] / name


def apply(layer: Path, repo: Path) -> None:
    """A layer: whole files, then edits, each of which must match exactly once, then folders to remove."""
    if (layer / "files").exists():
        shutil.copytree(layer / "files", repo, dirs_exist_ok=True)
    if (layer / "edits.json").exists():
        for edit in json.loads((layer / "edits.json").read_text()):
            path = repo / edit["file"]
            text = path.read_text(encoding="utf-8")
            if text.count(edit["old"]) != 1:
                raise ValueError(f"{layer}: {edit['old']!r} is {text.count(edit['old'])} times in {edit['file']}")
            path.write_text(text.replace(edit["old"], edit["new"]), encoding="utf-8")
    if (layer / "remove.json").exists():
        for name in json.loads((layer / "remove.json").read_text()):
            shutil.rmtree(repo / name)


def _git(repo: Path, *args: str) -> str:
    return subprocess.run(["git", "-C", str(repo), *args], env=os.environ | WHO, capture_output=True, text=True, check=True).stdout.strip()


def make(case: dict, repo: Path) -> str:
    """A fresh repository for the case; returns its starting commit, the same for every run."""
    shutil.copytree(ROOT / "fixture", repo, ignore=shutil.ignore_patterns("__pycache__"))
    apply(part(case, "seed"), repo)
    _git(repo, "init", "-q", "-b", "main")
    # In the repository itself: the ships commit and the daemon merges without the user's own git settings.
    for key, value in (("user.name", "Dev"), ("user.email", "dev@example.invalid"), ("commit.gpgsign", "false"), ("core.hooksPath", "/dev/null")):
        _git(repo, "config", key, value)
    _git(repo, "add", "-A")
    _git(repo, "commit", "-q", "-m", "Stock, orders and reports")
    if part(case, "change").exists():
        apply(part(case, "change"), repo)
        _git(repo, "add", "-A")
        _git(repo, "commit", "-q", "-m", case["change_message"])
    return _git(repo, "rev-parse", "HEAD")


def confined_check(case: dict, repo: Path, start: str, answers: list[str], temporary: Path) -> list[dict]:
    """The same in a confined process: the checks run code a model wrote."""
    lib = ROOT / "lib"
    done = subprocess.run([sys.executable, "-I", lib / "confine.py", repo, temporary, "--", sys.executable, __file__],
                          input=json.dumps([case["name"].split("-")[0], str(repo), start, answers]), capture_output=True, text=True,
                          env=os.environ | {"TMPDIR": str(temporary)}, cwd=repo)
    if done.returncode:
        raise RuntimeError(f"the checks failed to run: {done.stderr[-2000:]}")
    return json.loads(done.stdout.splitlines()[-1])


def digest(case: dict) -> str:
    """Names the fixture, the case and what scores it as they are: runs of different versions are never put together."""
    whole = hashlib.sha256()
    for folder in (ROOT / "fixture", case["dir"], *([ROOT / "cases" / case["base"]] if "base" in case else []), ROOT / "lib"):
        for path in sorted(p for p in folder.rglob("*") if p.is_file() and "__pycache__" not in p.parts):
            if folder.name != "lib" or path.name in SCORING:
                whole.update(str(path.relative_to(ROOT)).encode() + b"\0" + path.read_bytes() + b"\0")
    return whole.hexdigest()[:10]


def check(case: dict, repo: Path, start: str, answers: list[str]) -> list[dict]:
    if str(ROOT / "lib") not in sys.path:
        sys.path.insert(0, str(ROOT / "lib"))
    import checklib
    spec = importlib.util.spec_from_file_location("check_" + case["name"].replace("-", "_"), part(case, "check.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    run = checklib.Run(part(case, "hidden_test.py").parent, repo, start, answers + [""] * (len(case["turns"]) - len(answers)))
    out = []
    try:
        for name, ok, detail in module.check(run):
            out.append({"name": name, "ok": bool(ok), "detail": detail})
    except Exception as error:      # such as a file the job removed: what cannot be checked is not right
        out.append({"name": "the checks reached their end", "ok": False, "detail": repr(error)[:300]})
    return out


def passed(checks: list[dict]) -> bool:
    return bool(checks) and all(c["ok"] for c in checks if not c["name"].startswith("(info)"))


def solution_answers(case: dict) -> list[str]:
    folder = part(case, "solution")
    if (folder / "answers.json").exists():
        return json.loads((folder / "answers.json").read_text())
    if (folder / "answer.md").exists():
        return [(folder / "answer.md").read_text(encoding="utf-8")]
    return [""] * len(case["turns"])


if __name__ == "__main__":
    key, repo, start, answers = json.load(sys.stdin)
    print(json.dumps(check(cases()[key], Path(repo), start, answers)))
