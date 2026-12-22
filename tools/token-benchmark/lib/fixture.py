"""The copy of the fixture a run works on, and the check of what it left."""

import importlib.util
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WHO = {"GIT_AUTHOR_NAME": "Dev", "GIT_AUTHOR_EMAIL": "dev@example.invalid", "GIT_COMMITTER_NAME": "Dev",
       "GIT_COMMITTER_EMAIL": "dev@example.invalid", "GIT_AUTHOR_DATE": "2026-03-01T09:00:00Z", "GIT_COMMITTER_DATE": "2026-03-01T09:00:00Z"}


def cases() -> dict[str, dict]:
    found = {}
    for folder in sorted((ROOT / "cases").iterdir()):
        if (folder / "case.json").exists():
            found[folder.name.split("-")[0]] = {"name": folder.name, "dir": folder, **json.loads((folder / "case.json").read_text())}
    return found


def apply(layer: Path, repo: Path) -> None:
    """A layer: whole files, then edits, each of which must match exactly once."""
    if (layer / "files").exists():
        shutil.copytree(layer / "files", repo, dirs_exist_ok=True)
    if (layer / "edits.json").exists():
        for edit in json.loads((layer / "edits.json").read_text()):
            path = repo / edit["file"]
            text = path.read_text(encoding="utf-8")
            if text.count(edit["old"]) != 1:
                raise ValueError(f"{layer}: {edit['old']!r} is {text.count(edit['old'])} times in {edit['file']}")
            path.write_text(text.replace(edit["old"], edit["new"]), encoding="utf-8")


def _git(repo: Path, *args: str) -> str:
    return subprocess.run(["git", "-C", str(repo), *args], env=os.environ | WHO, capture_output=True, text=True, check=True).stdout.strip()


def make(case: dict, repo: Path) -> str:
    """A fresh repository for the case; returns its starting commit, the same for every run."""
    shutil.copytree(ROOT / "fixture", repo, ignore=shutil.ignore_patterns("__pycache__"))
    apply(case["dir"] / "seed", repo)
    _git(repo, "init", "-q", "-b", "main")
    # In the repository itself: the ships commit and the daemon merges without the user's own git settings.
    for key, value in (("user.name", "Dev"), ("user.email", "dev@example.invalid"), ("commit.gpgsign", "false"), ("core.hooksPath", "/dev/null")):
        _git(repo, "config", key, value)
    _git(repo, "add", "-A")
    _git(repo, "commit", "-q", "-m", "Stock, orders and reports")
    if (case["dir"] / "change").exists():
        apply(case["dir"] / "change", repo)
        _git(repo, "add", "-A")
        _git(repo, "commit", "-q", "-m", case["change_message"])
    return _git(repo, "rev-parse", "HEAD")


def check(case: dict, repo: Path, start: str, answers: list[str]) -> list[dict]:
    if str(ROOT / "lib") not in sys.path:
        sys.path.insert(0, str(ROOT / "lib"))
    import checklib
    spec = importlib.util.spec_from_file_location("check_" + case["name"].replace("-", "_"), case["dir"] / "check.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    run = checklib.Run(case["dir"], repo, start, answers + [""] * (len(case["turns"]) - len(answers)))
    return [{"name": name, "ok": bool(ok), "detail": detail} for name, ok, detail in module.check(run)]


def passed(checks: list[dict]) -> bool:
    return bool(checks) and all(c["ok"] for c in checks if not c["name"].startswith("(info)"))


def solution_answers(case: dict) -> list[str]:
    folder = case["dir"] / "solution"
    if (folder / "answers.json").exists():
        return json.loads((folder / "answers.json").read_text())
    if (folder / "answer.md").exists():
        return [(folder / "answer.md").read_text(encoding="utf-8")]
    return [""] * len(case["turns"])
