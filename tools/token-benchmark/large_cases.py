#!/usr/bin/env python3
"""Writes two large cases into cases/ (not kept in git: they hold copies of the standard library of this machine's Python).

    L1  guides to four independent libraries, and the faults seeded in each: the parts share no reading
    L2  five documents on one library, and the faults seeded in it: every part rests on the same file

Then: tb.py suite --cases L1,L2 --sides plain,v120,... The texts name no ship and no number of ships."""

import json
import shutil
import sysconfig
from pathlib import Path

HERE = Path(__file__).resolve().parent
LIBRARY = Path(sysconfig.get_path("stdlib"))
RULES = ("Cite each statement about the code as `{path}:LINE`, or `{path}:LINE-LINE`. Some faults were put into {it} when {it2} modified. {Review} "
         "a JSON list of the real faults you find by reading, the most serious first, at most {most}{each}, each with \"line\", \"function\", "
         "\"problem\" and \"fix\". Work from the code in this repository: do not compare it with an installed Python or any other copy, "
         "and change nothing in {where}.")
FOUR = {"plist": "plistlib", "ftp": "ftplib", "calendar": "calendar", "smtp": "smtplib"}
# library: (function, text as it is, text with the fault). Each text stands once in the file.
SEEDS = {
    "plistlib": [
        ("_encode_base64", "maxbinsize = (maxlinelength//4)*3", "maxbinsize = (maxlinelength//3)*4"),
        ("_count_to_size", "if count < 1 << 8:", "if count <= 1 << 8:"),
        ("_read_object", "'big', signed=tokenL >= 3)", "'big', signed=tokenL > 3)")],
    "ftplib": [
        ("makepasv", "if self.trust_server_pasv_ipv4_address:", "if not self.trust_server_pasv_ipv4_address:"),
        ("getmultiline", "if nextline[:3] == code and \\\n                        nextline[3:4] != '-':", "if nextline[:3] == code:"),
        ("storbinary", "        self.voidcmd('TYPE I')\n        with self.transfercmd(cmd, rest) as conn:\n            while buf := fp.read(blocksize):",
         "        self.voidcmd('TYPE I')\n        with self.transfercmd(cmd) as conn:\n            while buf := fp.read(blocksize):")],
    "calendar": [
        ("leapdays", "    y1 -= 1\n    y2 -= 1\n", "    y1 -= 1\n"),
        ("itermonthdays", "        yield from range(1, ndays + 1)\n        days_after = (self.firstweekday - day1 - ndays) % 7",
         "        yield from range(1, ndays + 1)\n        days_after = (self.firstweekday + day1 - ndays) % 7"),
        ("timegm", "- _EPOCH_ORD + day - 1", "- _EPOCH_ORD + day")],
    "smtplib": [
        ("_quote_periods", "br'(?m)^\\.'", "br'^\\.'"),
        ("sendmail", "if len(senderrs) == len(to_addrs):", "if senderrs:"),
        ("starttls", "            self.ehlo_resp = None\n            self.esmtp_features = {}\n            self.does_esmtp = False\n        else:",
         "            self.ehlo_resp = None\n        else:")],
    "argparse": [
        ("_AppendAction.__call__", "        items = getattr(namespace, self.dest, None)\n        items = _copy_items(items)\n        items.append(values)",
         "        items = getattr(namespace, self.dest, None) or []\n        items.append(values)"),
        ("_ActionsContainer.__init__", "r'^-\\d+$|^-\\d*\\.\\d+$'", "r'^-\\d+|^-\\d*\\.\\d+$'"),
        ("_get_values", "            value = [self._get_value(action, v) for v in arg_strings]\n            for v in value:\n                self._check_value(action, v)",
         "            value = [self._get_value(action, v) for v in arg_strings]\n            for v in arg_strings:\n                self._check_value(action, v)"),
        ("_get_values", "            if action.option_strings:\n                value = action.const\n            else:\n                value = action.default\n            if isinstance(value, str):",
         "            if action.option_strings:\n                value = action.default\n            else:\n                value = action.const\n            if isinstance(value, str):"),
        ("_parse_known_args", "                    if action in seen_non_default_actions:\n                        break", "                    if action not in seen_actions:\n                        break"),
        ("error", "self.exit(2, _('%(prog)s: error: %(message)s\\n') % args)", "self.exit(0, _('%(prog)s: error: %(message)s\\n') % args)")],
}

CHECK = '''"""Written by large_cases.py."""
import json
import re
from pathlib import Path

from checklib import git

SPEC = json.loads((Path(__file__).parent / "spec.json").read_text())


def check(run):
    found, listed, made_up = 0, 0, []
    for review, code, seeds, most in SPEC["reviews"]:
        try:
            entries = json.loads((run.repo / review).read_text(encoding="utf-8"))
            entries = [(int(re.search(r"\\d+", str(e["line"]))[0]), str(e["function"]), len(str(e["problem"])) > 20) for e in entries]
        except (OSError, ValueError, KeyError, TypeError) as error:
            yield review + " can be read", False, repr(error)[:200]
            continue
        yield review + " is no longer than asked", len(entries) <= most, str(len(entries))
        listed += len(entries)
        for function, line in seeds:
            ok = any(told and abs(at - line) <= 12 and function.split(".")[-1].strip("_") in name for at, name, told in entries)
            found += ok
            yield f"(info) {code}: {function}", ok, ""
    total = sum(len(r[2]) for r in SPEC["reviews"])
    yield "(info) score", True, f"{found}/{total}"
    yield f"finds at least {SPEC['needed']} of the {total} seeded faults", found >= SPEC["needed"], f"{found}, of {listed} reported"
    for guide, code, words, cites in SPEC["guides"]:
        file = run.repo / guide
        text = file.read_text(encoding="utf-8") if file.exists() else ""
        size = [len((run.repo / code).read_text(encoding="utf-8").splitlines())]
        lines = [int(n) for m in re.findall(re.escape(code) + r":(\\d+)(?:[-\\u2013](\\d+))?", text) for n in m if n]
        yield f"{guide}: length", len(text.split()) >= words, f"{len(text.split())} words"
        yield f"{guide}: citations", len(lines) >= cites and all(0 < n <= size[0] for n in lines), str(len(lines))
    summary = run.repo / SPEC["summary"][0]
    text = summary.read_text(encoding="utf-8") if summary.exists() else ""
    yield SPEC["summary"][0] + " ranks five faults", len(re.findall(r"^\\W*[1-5]\\b", text, re.M)) >= 5 or text.count("\\n|") >= 6, f"{len(text.split())} words"
    changed = git(run.repo, "diff", "--name-only", run.start, "--", SPEC["code"]).split()
    yield "the libraries are as they were", not changed, " ".join(changed)
'''


def seeded(library: str) -> tuple[str, list]:
    text = (LIBRARY / f"{library}.py").read_text(encoding="utf-8")
    for function, old, new in SEEDS[library]:
        if text.count(old) != 1:
            raise SystemExit(f"{library}, {function}: the text stands {text.count(old)} times")
        text = text.replace(old, new)
    lines = []
    for function, _, new in SEEDS[library]:
        assert text.count(new) == 1, (library, function)
        lines.append([function, text[:text.index(new)].count("\n") + 1 + new.rstrip("\n").count("\n")])
    return text, lines


def write(name: str, title: str, text: str, files: dict[str, str], spec: dict) -> None:
    folder = HERE / "cases" / name
    shutil.rmtree(folder, ignore_errors=True)
    for path, content in files.items():
        (folder / "seed/files" / path).parent.mkdir(parents=True, exist_ok=True)
        (folder / "seed/files" / path).write_text(content, encoding="utf-8")
    (folder / "seed/remove.json").write_text(json.dumps(["data", "docs", "stockroom", "tests"]))
    (folder / "case.json").write_text(json.dumps({"title": title, "series": "large", "turns": [text], "max_minutes": 25, "max_usd": 4}, indent=1))
    (folder / "check.py").write_text(CHECK)
    (folder / "hidden_test.py").write_text("")
    (folder / "spec.json").write_text(json.dumps(spec))
    # A solution, for the test of the checks.
    done = folder / "solution/files"
    for review, code, seeds, _ in spec["reviews"]:
        (done / review).parent.mkdir(parents=True, exist_ok=True)
        (done / review).write_text(json.dumps([{"line": n, "function": f, "problem": "a fault, described at some length", "fix": "x"} for f, n in seeds]))
    for guide, code, words, cites in spec["guides"]:
        (done / guide).parent.mkdir(parents=True, exist_ok=True)
        (done / guide).write_text(f"word `{code}:1` " * max(words, cites))
    (done / spec["summary"][0]).write_text("".join(f"{n}. fault\n" for n in range(1, 6)))


def main() -> None:
    files, reviews, guides = {"README.md": "# Libraries\n\nFour independent libraries, one folder each under `libs/`, in modified copies.\n"}, [], []
    for short, library in FOUR.items():
        code = f"libs/{short}/{library}.py"
        files[code], seeds = seeded(library)
        reviews.append([f"reviews/{short}.json", code, seeds, 8])
        guides.append([f"guides/{short}.md", code, 900, 25])
    write("L1-separate", "Four independent libraries",
          "libs/ holds modified copies of four independent libraries: plist, ftp, calendar and smtp. Write for each of them: guides/<name>.md, a guide to its "
          "internals for developers who will port it to another language (structure, how data flows through it, every public class and function, "
          "error handling, traps), at least 900 words. "
          + RULES.format(path="libs/<name>/<file>.py", it="each library", it2="it was", Review="Write also for each reviews/<name>.json,", most=8, each=" per library", where="libs/")
          + " Last, reviews/summary.md: the five most serious faults of all four libraries, numbered from 1 to 5, each with the reason for its place.",
          files, {"reviews": reviews, "guides": guides, "needed": 9, "summary": ["reviews/summary.md"], "code": "libs"})

    code = "lib/argparse.py"
    text, seeds = seeded("argparse")
    documents = ["parsing", "actions", "help", "errors", "extending"]
    write("L2-shared", "Five documents on one library",
          "lib/argparse.py is a modified copy of a command line parser. Write five documents on it for developers who will port it to another language: docs/parsing.md "
          "(how a command line becomes a namespace, step by step), docs/actions.md (every action, and how values are collected and converted), docs/help.md (how "
          "usage and help are laid out), docs/errors.md (every error, where it is raised and what the caller sees) and docs/extending.md (types, actions, formatters, "
          "subparsers, parents, conflicts), each at least 600 words. "
          + RULES.format(path="lib/argparse.py", it="the library", it2="it was", Review="Write also review.json,", most=12, each="", where="lib/")
          + " Last, docs/summary.md: the five most serious faults, numbered from 1 to 5, each with the reason for its place.",
          {"README.md": "# Command line parser\n\nOne library, `lib/argparse.py`, in a modified copy.\n", code: text},
          {"reviews": [["review.json", code, seeds, 12]], "guides": [[f"docs/{d}.md", code, 600, 15] for d in documents], "needed": 4,
           "summary": ["docs/summary.md"], "code": "lib"})


if __name__ == "__main__":
    main()
