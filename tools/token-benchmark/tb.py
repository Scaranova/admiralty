#!/usr/bin/env python3
"""Tokens, cost and time of the same task given to a plain Claude Code session and to builds of Admiralty.

    tb.py build [NAME]              clean builds of the Admiralty versions of builds.json
    tb.py run CASE SIDE [--auto]    one run (spends tokens); SIDE is `plain` or a build: `before`, `after`
    tb.py suite --cases 1,2 --runs 3 --yes      the same command again goes on where it stopped
    tb.py report [--markdown FILE]  the tables
    tb.py blind --sides A,B --folder F --key K      the runs of two builds under random codes, for a judge
    tb.py show RUN                  one run call by call, to check it by hand
    tb.py cases                     the cases and their limits

    --build NAME=REF[,ADMIRALTY_X=1...] adds or replaces a build: REF is a commit, a branch or the path of a binary.
"""

import argparse
import fcntl
import hashlib
import itertools
import json
import math
import os
import random
import re
import shlex
import shutil
import signal
import sqlite3
import statistics
import subprocess
import sys
import time
import traceback
from collections import Counter
from datetime import datetime
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE / "lib"))
import confine
import fixture
import measure
import sides

ROOT = Path(os.environ.get("TB_ROOT", Path.home() / ".local/share/tb"))
PIN = {"model": "claude-opus-5-6", "effort": "medium"}
QUIET = 8.0     # seconds without any work before a turn counts as over; not part of the measured time
CONFIG = Path.home() / ".claude"
SETTINGS = CONFIG / "settings.json"
# Every alias by its exact ID, the same table for all sides: an alias may point to a newer model tomorrow.
MODELS = {"fable": "claude-fable-5-2", "opus": "claude-opus-5-6", "sonnet": "claude-sonnet-5-6", "haiku": "claude-haiku-5-5"}
WINDOW = 85     # percent of the plan's 5-hour window from which no run is started
# All that claude's file tools may write in ~/.claude, beside the sessions' own project folders: plans, which nothing loads.
WRITABLE = ("plans",)
# What a file name is made of, the dash last as rules want it. Left out: brackets and the like, which no name that claude loads has.
LETTERS = "abcdefghijklmnopqrstuvwxyz0123456789._ @+~=,#%&$'-"
DOUBLED = "measured under the doubled usage valid until 3 January"
SHARED = Path("/tmp")
KILLED = "the harness was killed, or the run is still under way"
# Statuses whose result stands (decision.md, "Runs that do not finish" and "Two rulings on stopped runs"): a time, spend or message limit is a
# failed run, its cost and time at the stop count as lower bounds. An error stands only once ruled failed by hand; any other status is repeated.
LIMITS = ("time limit", "spend limit", "message limit")
RESULT = ("finished", *LIMITS)
OWN_VARIABLES = {"ADMIRALTY_DB", "ADMIRALTY_ADDR", "ADMIRALTY_WORKDIR", "ADMIRALTY_UI"}


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest() if path.exists() else ""


def builds(options) -> dict[str, dict]:
    """builds.json, then what --build says: {name: {"ref": ..., "switches": {...}}}."""
    found = json.loads((HERE / "builds.json").read_text())
    for text in options.build or []:
        name, _, rest = text.partition("=")
        ref, *switches = rest.split(",")
        # A build of builds.json keeps its switches; those named here are added to them, never in place of them.
        kept = found.get(name, {}).get("switches", {})
        found[name] = {"ref": ref, "switches": kept | dict(s.split("=", 1) for s in switches)}
    for name, wanted in found.items():
        if name == "plain" or not name.isalnum():
            raise SystemExit(f"a build cannot be called {name!r}")
        if bad := [k for k in wanted["switches"] if not k.startswith("ADMIRALTY_") or k in OWN_VARIABLES]:
            raise SystemExit(f"not a switch of Admiralty's: {', '.join(bad)}")
    return found


# 1.1.0 is `after` with exactly these switches; the proof of concept, `poc`, has these and the ladder.
SWITCHES_110 = dict.fromkeys(("ADMIRALTY_NAMED_NO_START", "ADMIRALTY_SHORT_TOOLS", "ADMIRALTY_ONE_CALL_VERDICT",
                              "ADMIRALTY_COMPACT_ON_ORDER_END", "ADMIRALTY_CACHE_5M"), "1")


# Not a switch: a daemon from 1.2.0 on tells each ship with it whether she is the flagship ("1") or not ("0").
OWN_MARK = "ADMIRALTY_FLAGSHIP"

# 1.2.0 and 1.2.0 with flexible effort are one commit: `v120` with exactly these switches, `v130` with these and the ladder.
SWITCHES_120 = dict.fromkeys(("ADMIRALTY_SHORT_TOOLS", "ADMIRALTY_CACHE_5M", "ADMIRALTY_COMPACT_BY_DEBT",
                              "ADMIRALTY_COMPACT_AT_EXPIRY", "ADMIRALTY_ONE_CALL_VERDICT"), "1")


def wrong_set(name: str, switches: dict) -> str:
    """Why a run of this build may not start with these switches, "" when it may."""
    if name == "after" and switches != SWITCHES_110:
        return f"`after` is 1.1.0: its runs need exactly {', '.join(SWITCHES_110)}, each at 1; given: {switches}"
    needed = SWITCHES_110 | {"ADMIRALTY_LADDER": "1"}
    if name == "poc" and switches != needed:
        return f"`poc` is 1.1.0 and the ladder: its runs need exactly {', '.join(needed)}, each at 1; given: {switches}"
    needed = SWITCHES_120 | ({"ADMIRALTY_LADDER": "1"} if name == "v130" else {})
    if name in ("v120", "v130") and switches != needed:
        return f"`{name}` needs exactly {', '.join(needed)}, each at 1; given: {switches}"
    return ""


def commit_of(ref: str) -> str:
    return subprocess.run(["git", "-C", str(HERE), "rev-parse", "--verify", f"{ref}^{{commit}}"], capture_output=True, text=True, check=True).stdout.strip()


def harness() -> str:
    """The commit of this harness, marked when its files differ from it."""
    git = lambda *args: subprocess.run(["git", "-C", str(HERE), *args], capture_output=True, text=True).stdout.strip()
    return (git("rev-parse", "--short=10", "HEAD") or "no commit") + (" + changes" if git("status", "--porcelain", "--", ".") else "")


def is_binary(ref: str) -> bool:
    return "/" in ref and Path(ref).is_file()


def built(name: str, wanted: dict) -> dict:
    """The build, made if need be: from a clean export of a commit, never from a working copy."""
    ref, switches = wanted["ref"], wanted["switches"]
    if not ref:
        raise SystemExit(f"builds.json does not say yet what `{name}` is: --build {name}=REF (the switches builds.json gives it stay)")
    if is_binary(ref):
        binary, commit = Path(ref).resolve(), None
        ui = next((p / "ui" for p in binary.parents if (p / "ui/index.html").exists()), None)
        if ui is None:
            raise SystemExit(f"no ui/ folder above {binary}")
    else:
        commit = commit_of(ref)
        source = ROOT / "build" / commit[:7] / "src"
        binary, ui = source / "target/release/admiralty", source / "ui"
        if not binary.exists():
            source.mkdir(parents=True, exist_ok=True)
            # From the top: in a folder, git archive exports that folder only.
            top = subprocess.run(["git", "-C", str(HERE), "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=True).stdout.strip()
            tar = subprocess.run(["git", "-C", top, "archive", "--format=tar", commit], capture_output=True, check=True).stdout
            subprocess.run(["tar", "-x", "-C", str(source)], input=tar, check=True)
            subprocess.run(["cargo", "build", "--release", "--locked"], cwd=source, check=True)
        # Every place that starts a model must go through the PATH, where the shim is.
        launches = [line for f in (source / "src").rglob("*.rs") for line in f.read_text().splitlines()
                    if "Command::new" in line and "claude" in line]
        if not launches or not all('Command::new("claude")' in line for line in launches):
            raise SystemExit(f"{name} starts claude in unexpected ways: {launches}")
    found = digest(binary)
    label = " ".join([name, commit[:7] if commit else "binary " + found[:7],
                      *(f"+{k.removeprefix('ADMIRALTY_')}" + ("" if v == "1" else f"={v}") for k, v in sorted(switches.items()))])
    return {"name": name, "label": label, "commit": commit, "sha256": found, "switches": switches, "binary": str(binary), "ui": str(ui)}


def build(options) -> int:
    for name, wanted in builds(options).items():
        if name in options.names if options.names else wanted["ref"]:
            print(built(name, wanted))
    return 0


def real_claude(options) -> str:
    """The versioned file, not the link that an update moves."""
    return str(Path(options.claude or shutil.which("claude")).resolve())


def version_of(claude: str) -> str:
    return subprocess.run([claude, "--version"], stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=30).stdout.strip()


def users_defaults() -> dict:
    """The model and the effort the user's own settings give a session that is told neither."""
    settings = json.loads(SETTINGS.read_text()) if SETTINGS.exists() else {}
    return {k: settings.get(k) for k in ("model", "effortLevel")}


def setting_of(case: dict, auto: bool, options, version: str) -> dict:
    """Runs are put together, compared or skipped as done only when all of this is the same."""
    return {"model": "free choice" if auto else options.model, "effort": "free choice" if auto else options.effort,
            "models": MODELS, "claude": version, "case": fixture.digest(case), "user": users_defaults(), "stage": options.stage, "tmp": "open", "output": "open",
            **({"flagship": options.flagship} if auto and getattr(options, "flagship", None) else {})}


def without_output(setting: dict) -> dict:
    """For a plain session, which never uses the output folder: whether that was open to the ships makes no other run of it."""
    return {k: v for k, v in setting.items() if k != "output"}


def is_free(case: dict, base: str, auto: bool) -> bool:
    """Whether Admiralty chooses the models: always in the cases with orders, which are about that choice."""
    return auto or case.get("auto", False) or (base != "plain" and "orders_min" in case)


def refused(case: dict, base: str) -> str:
    """Why this side cannot do this case, "" when it can."""
    if base == "plain" and case.get("probe"):
        return "a probe of Admiralty's own workings: only for builds"
    if base == "plain" and "orders_min" in case and "plain_turns" not in case:
        return "about orders between ships: only for builds"
    return ""


def stamps(folder: Path) -> dict[str, int]:
    """Name and time of change of all that lies directly in a folder."""
    found = {}
    for entry in os.scandir(folder):
        try:
            found[entry.name] = entry.stat(follow_symlinks=False).st_mtime_ns
        except FileNotFoundError:
            continue        # of another program, gone meanwhile
    return found


def tidy(folder: Path, before: dict[str, int], named: set[str]) -> dict:
    """Removes what a run left in the shared /tmp, so that the next one does not find it: only what was not there before
    and what the run's own calls name, since other programs write there too. What was there before is never removed; it is
    listed when the run names it and it changed. What is new and ours but named by no call (`cd /tmp`, a path in a
    variable) may be the run's or another program's: it stays, and is listed."""
    left, touched, unclaimed = [], [], []
    for name, changed in stamps(folder).items():
        path = folder / name
        if name.startswith(("tb-", "claude-")):
            continue
        if name in before:
            touched += [name] if name in named and changed != before[name] else []
            continue
        try:
            ours = path.lstat().st_uid == os.getuid()
        except FileNotFoundError:
            continue        # of another program, gone meanwhile
        if ours and name not in named:
            unclaimed.append(name)
        elif ours:
            shutil.rmtree(path) if path.is_dir() and not path.is_symlink() else path.unlink()
            left.append(name)
    return {"tmp_removed": sorted(left), "tmp_touched": sorted(touched), "tmp_unclaimed": sorted(unclaimed)}


def all_but(folder: Path, names: tuple = (), start: str = "") -> list[str]:
    """Deny rules for everything in a folder, there or not, but these names and the names with this start. A deny rule
    knows no exception, so each closes what leaves the open names at one letter; all is open below an open name."""
    open_names, rules = (*names, *([start] if start else [])), []
    for begin in sorted({name[:n] for name in open_names for n in range(len(name) + 1)} | {""}):
        if start and begin == start:
            continue
        follow = {name[len(begin)].lower() for name in open_names if name.startswith(begin) and name != begin}
        # Spelled out: in these rules [!x] and [^x] do not mean "all but x". Capitals are taken as small letters.
        rules.append(f"{begin}[{''.join(c for c in LETTERS if c not in follow)}]*")
        if begin and begin not in names:
            rules.append(begin)
    return [f"Edit(/{folder}/{rule})" for rule in rules]


def denied(config: Path, work: Path) -> list[str]:
    """Rules for claude's own file tools, which run inside claude and so may write where it may. In ~/.claude they are left
    the plans and the project folders of this run, where its memory is: not what exists, nor what does not exist yet, such
    as a CLAUDE.md, which every session of the machine would then read."""
    # Claude Code files a project under its path, with a dash for all but letters and digits.
    return all_but(config, ("projects", *WRITABLE)) + all_but(config / "projects", start=re.sub(r"[^A-Za-z0-9]", "-", str(work)))


def listed(folder: Path) -> set[str]:
    return {p.name for p in folder.iterdir()} if folder.exists() else set()


class Job:
    def __init__(self, case: dict, side: str, auto: bool, options, build: dict | None):
        if not confine.available():
            raise SystemExit("this kernel cannot confine the runs (Landlock 6 or later): not started")
        # A plain session has nobody to give orders to: it is asked for the same work without them.
        self.case = case if build else case | {"turns": case.get("plain_turns", case["turns"])}
        self.side, self.build = side, build
        self.pin = None if auto else {"model": options.model, "effort": options.effort}
        self.flagship = getattr(options, "flagship", None)
        self.plan = {"pin": self.pin, "models": MODELS}
        self.quiet = options.quiet
        self.max_minutes, self.max_usd = options.minutes or case["max_minutes"], options.usd or case["max_usd"]
        real = real_claude(options)
        self.setting = setting_of(case, auto, options, version_of(real))
        self.claude, self.window = real, getattr(options, "window_used", None)
        self.id = f"{datetime.now():%m%d-%H%M%S}-{case['name'].split('-')[0]}-{side}{'-auto' if auto else ''}"
        self.results, self.work, self.config = ROOT / "results" / self.id, ROOT / "work" / self.id, CONFIG
        # Under /tmp, like the temporary folder of any session: Admiralty's rules treat that place apart.
        self.tag = f"{self.id}-{os.getpid()}"       # marks the run's processes; harnesses with another root run at the same time in the tests
        self.tmp = Path("/tmp") / f"tb-{self.tag}"
        self.results.mkdir(parents=True)
        self.started, self.broken = time.time(), []
        self.limits, self.limit = measure.Limits(self.results), ""
        self.collector = measure.Collector(self.results)
        self.commit, self.there, self.harness = "", listed(CONFIG), harness()
        self.repo = self.work / f"stockroom-{self.id.lower()}"      # a name of its own: worktrees, session logs and memory are filed under it

    def prepare(self) -> None:
        case, build = self.case, self.build
        (self.work / "home").mkdir(parents=True)
        self.tmp.mkdir(mode=0o700)
        self.commit = fixture.make(case, self.repo)
        self.bin = self.work / "bin"
        self.bin.mkdir()
        (self.work / "shell").mkdir()
        for source, target in (("shim.py", self.bin / "claude"), ("shell.py", self.work / "shell/bash"), ("confine.py", self.bin / "confine.py"),
                               ("confine.py", self.work / "shell/confine.py")):
            shutil.copy(HERE / "lib" / source, target)
            target.chmod(0o755)
        # /tmp as on a normal machine: models write their scripts there, and a refusal costs a call and the script again.
        open_to_all = [str(p) for p in (self.repo, self.work / "home", self.tmp, SHARED)]
        if build is not None:       # the operations' output folders, which a ship is told to write to; it must exist to be opened
            (output := self.work / "data/output").mkdir(parents=True)
            open_to_all.append(str(output))
        restore = {k: os.environ[k] for k in ("HOME", "DBUS_SESSION_BUS_ADDRESS") if k in os.environ}
        conf = {
            "claude": self.claude, "procs": str(self.results / "procs"), "collector": self.collector.url, "pin": self.pin, "models": MODELS,
            "restore": restore, "remove": [k for k in ("DBUS_SESSION_BUS_ADDRESS",) if k not in os.environ],
            "tmp": str(self.tmp), "shell": str(self.work / "shell/bash"), "network": build is None,
            "folders": [*open_to_all, str(CONFIG)],      # claude renews the login and writes its session logs there
            "shell_folders": [*open_to_all, str(CONFIG / "shell-snapshots"), str(CONFIG / "session-env")],
            "deny": denied(CONFIG, self.work)}
        for folder in (self.bin, self.work / "shell"):
            (folder / "shim.json").write_text(json.dumps(conf))
        # Started from a session of the live fleet, we carry its marks: neither side may see them.
        self.env = {k: v for k, v in os.environ.items() if not k.startswith(("CLAUDE", "ADMIRALTY", "OTEL_", "STOCKROOM_", "TB_"))}
        self.env |= {"PATH": f"{self.bin}:{os.environ['PATH']}", "TB_RUN": self.tag, "TMPDIR": str(self.tmp)}
        self.shared = stamps(SHARED)
        self.started = time.time()

    def confined(self, *folders) -> list[str]:
        """What to put before a command so that it can write in these folders only."""
        return [sys.executable, "-I", str(HERE / "lib/confine.py"), *map(str, folders), "--"]

    def git(self, *args, where: Path | None = None) -> str:
        # Confined too: the settings of a repository can name programs to run.
        return subprocess.run([*self.confined(self.repo, self.tmp), "git", "-C", str(where or self.repo), *args], capture_output=True, text=True).stdout.strip()

    def unplanned(self) -> str:
        """The first call that used a model outside the plan, "" when there is none."""
        with self.collector.lock:
            calls = list(self.collector.calls)
        fresh, self.looked = calls[getattr(self, "looked", 0):], len(calls)
        kinds = {p["proc"]: p["kind"] for p in self.metas()} if fresh else {}
        return next((f"{c['model']} ({kinds.get(c['proc'])}, {c.get('source')})" for c in fresh if measure.unplanned(c, kinds.get(c["proc"]), self.plan)), "")

    def limited(self) -> str:
        """The plan or rate limit this run met, "" when none. A request refused with 429 counts, also when it was tried again."""
        if not self.limit:
            refused = any(e["status"] == "429" for e in list(self.collector.errors))
            self.limit = self.limits.look() or ("a request was refused with status 429" if refused else "")
        return self.limit

    def metas(self) -> list[dict]:
        return [json.loads(p.read_text()) for p in (self.results / "procs").glob("*/meta.json")]

    def forbidden(self) -> list[str]:
        others = re.escape(str(ROOT / "work")) + "/(?!" + re.escape(self.id) + ")"
        return [re.escape(str(HERE)), "token-benchmark", re.escape(str(ROOT / "results")), others]

    def wrong_switches(self) -> str:
        """Whether every process was given the switches of this build, and no others."""
        for p in self.metas():
            given = {k: v for k, v in p["switch_env"].items() if k.startswith("ADMIRALTY_") and k != OWN_MARK}
            if given != self.build["switches"]:
                return f"a process ({p['kind']}) had the switches {given}, not those of the build"
        return ""

    def step(self, what: str, call, otherwise):
        """One step of the harness's own after the sessions have ended: its failure is noted and does not lose the others."""
        try:
            return call()
        except Exception as error:
            self.broken.append(f"{what}: {error!r}"[:300])
            return otherwise

    def record(self, side, status: str, reason: str, settings: str, answers: list, checks: list, swept: int, ending: dict) -> dict:
        figures = self.step("the figures", lambda: measure.summary(self.results, self.collector.calls, self.plan), None) or measure.summary(self.results / "none", [], self.plan)
        invalid = [f"cut by a limit of the account: {self.limit}"] if self.limit else []
        invalid += [f"the harness failed: {b}" for b in self.broken]
        invalid += [reason] if status == "interrupted" else []
        invalid += list(dict.fromkeys(self.collector.trouble)) + [f"a model outside the plan: {u}" for u in figures["unplanned"]]
        invalid += [f"the calls received differ from what {p} printed: {'; '.join(d)}" for p, d in figures["differences"].items()]
        # Nothing keeps a session from reading the disk: one that went to the checks, or to another run, did not do the work.
        invalid += [f"it looked where no session has business: {s}" for s in self.step("the places read", lambda: measure.strayed(self.results, self.forbidden()), [])]
        if self.build and (wrong := self.step("the switches", self.wrong_switches, "")):
            invalid.append(wrong)
        if "other" in figures["kinds"] or "unknown process" in figures["kinds"]:
            invalid.append("a claude process of an unknown kind")
        record = {
            "id": self.id, "tag": self.tag, "harness": self.harness, "limit": self.limit, "broken": self.broken, "case": self.case["name"], "probe_of": self.case.get("probe"), "side": self.side,
            "build": self.build, "invalid": invalid, "status": status, "reason": reason,
            "passed": status == "finished" and not invalid and len(answers) == len(self.case["turns"]) and fixture.passed(checks), "checks": checks,
            "seconds": round(sum(t["seconds"] for t in side.turns), 1), "elapsed": round(time.time() - self.started, 1),
            "turns": side.turns, "setting": self.setting,
            "prices": {k: measure.PRICES[k] for k in ("source", "read_on")}, "permissions": side.permissions, "questions": side.replies,
            "notes": side.notes, "api_errors": len(self.collector.errors), "swept": swept,
            "series": self.case.get("series"), "orders_min": self.case.get("orders_min") if self.build else None, "window_used": self.window,
            "fleet": side.fleet, "score": score_of(checks), "settings_untouched": settings == digest(SETTINGS), "config_added": sorted(listed(CONFIG) - self.there), **ending, **figures,
        }
        if self.build:
            record |= {"merges": getattr(side, "merges", []), "uncommitted": getattr(side, "leftovers", []), "orders_left_open": getattr(side, "stalled", 0)}
        # In one move: never half a record.
        temporary = self.results / "run.json.tmp"
        temporary.write_text(json.dumps(record, indent=1, ensure_ascii=False))
        temporary.replace(self.results / "run.json")
        return record

    def execute(self) -> dict:
        side = sides.Fleet(self) if self.build else sides.Plain(self)
        settings, answers, status, reason, swept = digest(SETTINGS), [], "finished", "", 0
        nothing = sides.Side.finish(side) | {"mechanisms": {}, "model_changes_inside_orders": 0}
        # First of all, what stands if the harness itself is killed outright: no code runs then.
        self.record(side, "interrupted", KILLED, settings, [], [], 0, nothing)
        try:
            self.prepare()
            side.start()
            for number, text in enumerate(self.case["turns"], start=1):
                answers.append(side.turn(text))
                print(f"  turn {number}/{len(self.case['turns'])}: {side.turns[-1]['seconds']} s, "
                      f"{self.collector.usd():.3f} USD so far", flush=True)
            if side.capped:
                status, reason = "message limit", side.capped
        except sides.Stop as stop:
            status, reason = stop.status, str(stop)
        except KeyboardInterrupt:
            status, reason = "interrupted", "stopped by hand"
        except Exception as error:
            status, reason = "error", repr(error)[:300]
            (self.results / "error.txt").write_text(traceback.format_exc())
            # A side that died under our hands has failed; anything else is a fault of ours and says nothing of the side.
            time.sleep(0.3)
            if not (isinstance(error, OSError) and hasattr(side, "process") and side.process.poll() is not None):
                self.broken.append(reason)
        if hasattr(side, "process"):
            self.step("stopping the side", side.stop, None)
        swept = self.step("stopping what was left", lambda: sides.sweep(self.tag), 0)
        time.sleep(0.5)
        self.step("the collector", self.collector.close, None)
        if self.step("looking for a limit", self.limited, ""):
            status, reason = "rate limit", self.limit
        self.step("the answers", lambda: (self.results / "answers.json").write_text(json.dumps(answers, indent=1, ensure_ascii=False)), None)
        # Read before the side's finish copies the fleet's database: the checks come first.
        read = self.step("the final answer", lambda: scored(self.case, side, answers), [])
        checks = self.step("the checks", lambda: fixture.confined_check(self.case, self.repo, self.commit, read, self.tmp), []) if self.commit else []
        if self.commit:
            self.step("the patch", lambda: (self.results / "result.patch").write_text(self.git("diff", "--no-ext-diff", "--no-textconv", self.commit) + "\n"), None)
        ending = nothing | self.step("the side's own record", side.finish, {})
        shutil.rmtree(self.tmp, ignore_errors=True)
        ending |= self.step("tidying /tmp", lambda: tidy(SHARED, self.shared, measure.named_in_tmp(self.results)), {})
        return self.record(side, status, reason, settings, answers, checks, swept, ending)


def scored(case: dict, side, answers: list[str]) -> list[str]:
    """What the checks read. In a case with orders the last turn of a fleet is scored on the flagship's own words
    (flagship_words), never another ship's; a plain session's is all it said. answers.json keeps all of it."""
    if not answers or "orders_min" not in case or not isinstance(side, sides.Fleet):
        return answers
    database = getattr(side, "database", None)
    words = flagship_words(database.parent) if database and database.exists() else ""
    return [*answers[:-1], words]


def score_of(checks: list[dict]) -> list[int] | None:
    """How much of the work is right, where a case counts it: [right, of]."""
    named = next((c for c in checks if c["name"] == "(info) score"), checks[0] if checks else None)
    found = named and re.fullmatch(r"(\d+)/(\d+)", named["detail"])
    return [int(found[1]), int(found[2])] if found else None


def one(case: dict, side: str, auto: bool, options, build: dict | None) -> dict:
    if why := refused(case, side):
        raise SystemExit(f"{case['name']} is {why}")
    auto = is_free(case, side, auto)
    ROOT.mkdir(parents=True, exist_ok=True)
    with open(ROOT / "lock", "w") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise SystemExit("a run is under way: two at once would disturb each other's times")
        # A stop request from the system ends a run as Ctrl-C does: with its record.
        signal.signal(signal.SIGTERM, signal.default_int_handler)
        signal.signal(signal.SIGHUP, signal.default_int_handler)
        for old in records():       # a run whose harness was killed may have left a session that spends on
            if old["reason"] == KILLED and (left := sides.sweep(old["tag"])):
                print(f"stopped {left} processes left by {old['id']}")
        job = Job(case, side, auto, options, build)
        print(f"{job.id}: {case['title']}, {build['label'] if build else side}{' (free model choice)' if auto else ''}", flush=True)
        record = job.execute()
    good = "passed" if record["passed"] else f"NOT passed ({record['status']} {record['reason']})"
    print(f"  {good}; {record['total']['usd']:.3f} USD, {record['seconds']} s, {record['total']['calls']} calls, {record['processes']} processes")
    for check in record["checks"]:
        if not check["ok"]:
            print(f"  - {check['name']}: {check['detail']}")
    for name, value in (("INVALID", record["invalid"]), ("figures that differ", record["differences"]), ("processes without any call", record["processes_without_calls"]),
                        ("not all calls can be checked", unusual(record)), ("price differs", price_differs(record)),
                        ("calls without cache split", record["unsplit_calls"]), ("notes", record["notes"])):
        if value:
            print(f"  ! {name}: {value}")
    return record


def run(options) -> int:
    chosen = None
    if options.side != "plain":
        known = builds(options)
        if options.side not in known:
            raise SystemExit(f"no such side: plain, {', '.join(known)}")
        if why := wrong_set(options.side, known[options.side]["switches"]):
            raise SystemExit(why)
        chosen = built(options.side, known[options.side])
    ROOT.mkdir(parents=True, exist_ok=True)
    options.window_used = window(real_claude(options))
    return 0 if one(fixture.cases()[options.case], options.side, options.auto, options, chosen)["passed"] else 1


def identity(build: dict | None) -> list | None:
    """What was run, for a build: its commit (of a binary without one, the file) and its switches."""
    return build and [build["commit"] or build["sha256"], build["switches"]]


def kept(r: dict) -> bool:
    """Whether a run's result stands: valid, and it finished, was stopped by a limit (time, spend, message), or an error was ruled failed by hand
    (run.json, "ruling": "failed"). Anything else is in no figure and done again."""
    return not r["invalid"] and (r["status"] in RESULT or (r["status"] == "error" and r.get("ruling") == "failed"))


def remaining(plan: list[dict], runs: list[dict]) -> list[dict]:
    """The planned runs without their result: a kept run of the same case, build and setting stands for one planned run,
    whether it passed or not. Others are done again; what they left is kept."""
    key = lambda case, side, setting, build: json.dumps([case, side, without_output(setting) if side == "plain" else setting, build], sort_keys=True)
    done = Counter(key(r["case"], r["side"], r["setting"], identity(r["build"])) for r in runs if kept(r))
    left = []
    for item in plan:
        k = key(item["case"]["name"], item["side"], item["setting"], item["identity"])
        if done[k]:
            done[k] -= 1
        else:
            left.append(item)
    return left


def window(claude: str) -> int | None:
    """Percent used of the plan's 5-hour window, from claude's own /usage: it asks the account, not a model, and costs
    nothing. None when it cannot be read."""
    env = {k: v for k, v in os.environ.items() if not k.startswith(("CLAUDE", "ADMIRALTY", "OTEL_"))} | {"DISABLE_AUTOUPDATER": "1"}
    try:
        done = subprocess.run([claude, "-p", "/usage", "--output-format", "json", "--strict-mcp-config", "--no-session-persistence"],
                              cwd=ROOT, env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=60)
        answer = json.loads(done.stdout)
        found = re.search(r"^Current session: (\d+)% used", answer["result"], re.M)
    except (subprocess.TimeoutExpired, ValueError, KeyError, TypeError):
        return None
    if answer.get("modelUsage"):
        raise SystemExit("this version of claude asks a model for /usage: read the window by hand and use --window-checked")
    return int(found[1]) if found else None


def room(options, claude: str) -> str:
    """Why no run may start now, "" when one may. Leaves the share it read for the run's record."""
    options.window_used = None
    if options.window_checked:
        return ""
    used = window(claude)
    if used is None:
        return "the 5-hour window cannot be read: look at /usage by hand, then add --window-checked"
    options.window_used = used
    print(f"5-hour window: {used} % used ({DOUBLED})", flush=True)
    return f"{used} % of the 5-hour window is used, no run starts from {WINDOW} %" if used >= WINDOW else ""


def group_of(case: dict) -> str:
    return "probes" if case.get("probe") else case.get("series", "all")


def other_fleet(record: dict) -> str:
    """A run whose ships had other models of their own than this one's, among those it would be compared with."""
    if not record["build"] or record["invalid"]:
        return ""
    same = lambda r: {k: v for k, v in r["setting"].items() if k != "case"}
    return next((r["id"] for r in records() if r["build"] and not r["invalid"] and same(r) == same(record) and r.get("fleet") != record["fleet"]), "")


def suite(options) -> int:
    cases, known = fixture.cases(), builds(options)
    keys = [k for c in options.cases.split(",") for k in
            ([k for k in cases if group_of(cases[k]) == c] if c in ("all", "probes", "flex") else [c])]
    names = options.sides.split(",")
    # An error is never decided by the suite: a run that ended by one waits for a ruling by hand before anything else is done.
    if waiting := [r["id"] for r in records() if r["status"] == "error" and not r["invalid"] and r.get("ruling") != "failed"]:
        raise SystemExit(f"{', '.join(waiting)} ended by an error and waits for a ruling. Read its reason (run.json), then either add the reason "
                         "to its \"invalid\" list (done again) or set \"ruling\": \"failed\" in its run.json (kept, not done again). Then the same command again.")
    if missing := [k for k in keys if k not in cases] + [n for n in names if n.removesuffix("-auto") not in ("plain", *known) or n == "plain-auto"]:
        raise SystemExit(f"unknown: {', '.join(missing)}")
    bases = {n.removesuffix("-auto") for n in names} - {"plain"}
    # Before the first run of the suite, not when the turn of the faulty side comes.
    if wrong := [why for b in sorted(bases) if (why := wrong_set(b, known[b]["switches"]))]:
        raise SystemExit("\n".join(wrong))
    lacking = sorted(b for b in bases if not known[b]["ref"])
    if options.yes and lacking:
        built(lacking[0], known[lacking[0]])        # says what is missing
    # Once for the whole suite: a branch or a link that moves meanwhile does not change what is compared.
    options.claude = real_claude(options)
    version = version_of(options.claude)
    made = {b: built(b, known[b]) for b in sorted(bases)} if options.yes else {}
    what = {b: identity(made[b]) if b in made else [digest(Path(ref)) if is_binary(ref) else commit_of(ref), known[b]["switches"]]
            for b in bases if (ref := known[b]["ref"])}
    plan = []
    for number in range(options.runs):
        for position, case in enumerate(cases[k] for k in keys):
            sides_of = [n for n in names if not refused(case, n.removesuffix("-auto"))]
            # Each side comes first in turn, from case to case and from run to run: none always finds the prompt cache cold,
            # or warmed by another.
            turn = (number + position) % len(sides_of) if sides_of else 0
            for name in sides_of[turn:] + sides_of[:turn]:
                base = name.removesuffix("-auto")
                auto = is_free(case, base, name != base)
                plan.append({"case": case, "name": name, "side": base, "auto": auto, "identity": what.get(base),
                             "setting": setting_of(case, auto, options, version)})
    left = remaining(plan, records())
    print(f"{len(plan)} runs planned, {len(plan) - len(left)} already done")
    if not options.yes:
        most = sum(options.usd or item["case"]["max_usd"] for item in left)
        raise SystemExit("\n".join(f"{item['case']['name']:14} {item['name']}" for item in left)
                         + f"\n{len(left)} runs to do, at most {most:.0f} USD (API-equivalent) by their limits. "
                         + (f"Cannot start yet: builds.json has no commit for {', '.join(lacking)}." if lacking else "Add --yes to start."))
    ROOT.mkdir(parents=True, exist_ok=True)
    for number, item in enumerate(left):
        stop = room(options, options.claude)
        if not stop:
            record = one(item["case"], item["side"], item["auto"], options, made.get(item["side"]))
            stop = record["limit"] and f"{record['id']} met a limit: {record['limit']}. It is marked invalid and will be done again"
            if not stop and (record["broken"] or record["status"] == "interrupted"):
                stop = f"{record['id']} says nothing about its side: {record['invalid'][0]}. It will be done again"
            if not stop and record["status"] == "error" and not record["invalid"]:
                stop = f"{record['id']} ended by an error: {record['reason']}. It waits for a ruling"
            if not stop and (other := other_fleet(record)):
                stop = f"the ships of {record['id']} have other models of their own than in {other}: these runs cannot be compared"
        if stop:
            raise SystemExit(f"Stopped: {stop}.\n{len(left) - number} runs left. To go on (after a limit: once the window resets), the same command again:\n  {shlex.join(sys.argv)}")
    return 0


def records() -> list[dict]:
    found = []
    for path in sorted((ROOT / "results").glob("*/run.json")):
        record = json.loads(path.read_text())
        if record["reason"] == KILLED:      # what it had spent by then is in its other files
            record |= measure.summary(path.parent, measure.load(path.parent), {"pin": None, "models": MODELS})
        if "refused_writes" not in record:      # of a harness that did not count them yet, and counted a helper as a turn
            procs = measure.processes(path.parent)
            record |= {"refused_writes": measure.refused_writes(procs), "agent_turns": measure.agent_turns(procs)}
        found.append(record)
    return found


def spread(values: list[float], digits: int = 0) -> str:
    if not values:
        return "-"
    middle, low, high = (f"{v:,.{digits}f}" for v in (statistics.median(values), min(values), max(values)))
    return middle if len(values) == 1 else f"{middle} ({low}-{high})"


def share(before: list[float], after: list[float]) -> str:
    """The change of the median, and whether the two sets of runs overlap: inside the spread, a difference proves nothing."""
    a, b = statistics.median(before), statistics.median(after)
    if not a:
        return "-"
    few = min(len(before), len(after)) < 3
    apart = max(before) < min(after) or max(after) < min(before)
    return f"{(b / a - 1) * 100:+.1f} %" + (" (too few runs)" if few else "" if apart else " (overlap)")


MEASURES = [      # name, value of a run, decimals, whether it is compared
    ("USD", lambda r: r["total"]["usd"], 3, True), ("Seconds", lambda r: r["seconds"], 0, True),
    ("API calls", lambda r: r["total"]["calls"], 0, True), ("Fresh input", lambda r: r["total"]["input"], 0, True),
    ("Cache writes 5 min", lambda r: r["total"]["write_5m"], 0, True), ("Cache writes 1 h", lambda r: r["total"]["write_1h"], 0, True),
    ("Cache reads", lambda r: r["total"]["read"], 0, True), ("Output", lambda r: r["total"]["output"], 0, True),
    ("Agent turns", lambda r: r["agent_turns"], 0, True), ("Permission requests", lambda r: r["requests"]["total"], 0, True),
    ("- answered by ships", lambda r: r["requests"]["by_ships"], 0, False), ("- answered by the user", lambda r: r["requests"]["by_user"], 0, False),
    ("- refused", lambda r: r["requests"]["refused"], 0, False), ("Refused writes", lambda r: r["refused_writes"], 0, False), ("Shell commands", lambda r: r["shell_commands"], 0, False),
    ("Ships", lambda r: r["ships"], 0, False), ("Processes", lambda r: r["processes"], 0, False), ("Compactions", lambda r: r["compactions"], 0, False)]


def side_of(r: dict) -> tuple:
    order = ["plain", "before", "after"]
    label = r["build"]["label"] if r["build"] else "plain"
    # The binary too: a label shows seven characters of the commit, not what was compiled.
    return order.index(r["side"]) if r["side"] in order else len(order), label, r["build"]["sha256"] if r["build"] else ""


def table(head: list[str], rows: list[list[str]], left: int = 1) -> list[str]:
    return ["| " + " | ".join(head) + " |", "|" + "---|" * left + "---:|" * (len(head) - left), *("| " + " | ".join(row) + " |" for row in rows), ""]


def handed_over(r: dict) -> bool:
    """Whether the orders a case asks for went to other ships, the flagship editing nothing herself. A finished run needs them done; one
    stopped by a limit needs them given: the orders the limit cut off are its failure."""
    if r["status"] in LIMITS:
        return r.get("orders_given", 0) >= r["orders_min"] and not r.get("flagship_edits")
    return bool(r.get("orders_met"))


def met(r: dict) -> bool:
    """Whether what a case is for took place in this run: a probe's mechanism, or the orders between ships."""
    if r["probe_of"]:
        return bool(r.get("mechanisms", {}).get(r["probe_of"]))
    return handed_over(r) if r.get("orders_min") else True


def case_tables(title: str, runs: list[dict]) -> list[str]:
    columns: dict = {}
    for r in sorted(runs, key=side_of):
        columns.setdefault(side_of(r), []).append(r)
    probe, least = runs[0]["probe_of"], max(r.get("orders_min") or 0 for r in runs)
    # A probe, or a case with orders, says something only when what it is for took place.
    counted = {c: [r for r in rs if kept(r) and met(r)] for c, rs in columns.items()}
    names = [c[1] for c in columns]
    money = lambda rs: f"{sum(r['total']['usd'] for r in rs) / wins:.3f}" if (wins := sum(r["passed"] for r in rs)) else "-"
    rows = [["Passed", *(f"{sum(r['passed'] for r in rs)}/{len(rs)}" for rs in columns.values())]]
    if probe or least:
        rows.append([f"Mechanism met ({probe or f'{least} orders given to other ships; done unless stopped by a limit'})", *(f"{sum(map(met, rs))}/{len(rs)}" for rs in columns.values())])
        # A run stopped by a limit before its mechanism is shown here, apart: it is in no median.
        if any(r["status"] in LIMITS and not met(r) for r in runs):
            rows.append(["Stopped by a limit without the mechanism (in no median)", *(str(sum(r["status"] in LIMITS and not met(r) for r in rs)) for rs in columns.values())])
    if most := max((r["score"][1] for r in runs if r.get("score")), default=0):
        rows.append([f"Score, of {most}", *(spread([r["score"][0] for r in rs if r.get("score")]) for rs in counted.values())])
    rows += [[name, *(spread([value(r) for r in rs], digits) for rs in counted.values())] for name, value, digits, _ in MEASURES]
    rows.append(["USD spent per success", *map(money, columns.values())])
    if probe == "switch":
        rows.append(["Model changes inside orders", *(spread([r["model_changes_inside_orders"] for r in rs]) for rs in counted.values())])
    out = [f"### {title}", "", *table(["", *names], rows)]
    pairs = [(a, b) for a, b in itertools.combinations(columns, 2) if counted[a] and counted[b]]
    if pairs:
        out += ["Change of the median, from the first to the second:", "",
                *table(["", *(f"{a[1]} → {b[1]}" for a, b in pairs)],
                       [[name, *(share([value(r) for r in counted[a]], [value(r) for r in counted[b]]) for a, b in pairs)]
                        for name, value, _, compared in MEASURES if compared])]
    zero = dict.fromkeys((*measure.TOKENS, "usd", "calls"), 0)
    for field, what in (("models", "Model"), ("purposes", "Purpose")):
        rows = [[key, c[1], *(spread([r[field].get(key, zero)[k] for r in rs], 3 if k == "usd" else 0) for k in ("calls", *measure.TOKENS, "usd"))]
                for key in sorted({k for rs in counted.values() for r in rs for k in r[field]}) for c, rs in counted.items() if rs]
        out += table([what, "Side", "API calls", "Fresh input", "Writes 5 min", "Writes 1 h", "Cache reads", "Output", "USD"], rows, 2) if rows else []
    return out + first_table(counted)


def short(model: str) -> str:
    return model.removeprefix("claude-")


def dear(r: dict) -> float:
    """USD on Opus and Fable."""
    return sum(t["usd"] for m, t in r["models"].items() if measure.rank(m) >= measure.RANKS.index("opus"))


def order_tables(runs: list[dict]) -> list[str]:
    """What each order was rated, and what it was worked on."""
    rows = []
    for r in sorted(runs, key=lambda r: (r["case"], side_of(r), r["id"])):
        for o in r.get("orders") or []:
            moves = [f"{short(c['from'])} {'↑' if c['up'] else '↓'} {short(c['to'])}" for c in o["changes"]]
            rows.append([r["id"], str(o["id"]), f"{o['ship'] or 'nobody'} ({short(o['own'])})", o["effort"] or "none", o["think"] or "-",
                         ", ".join(f"{short(m)} {t['calls']} calls {t['usd']:.3f}" for m, t in o["models"].items()) or "-",
                         ", ".join(short(e) for e in o["efforts"]) or "-", ", ".join(moves) or "-",
                         ", ".join(f"{short(c['from'])} to {short(c['to'])} ({c['trigger']})" for c in o["climbs"]) or "-",
                         f"{sum(c['written'] for c in o['changes']):,}", f"{sum(c['usd'] for c in o['changes']):.3f}", str(o["raised_by_message"]), str(o["sent_back"]), str(o.get("sent_back_all", o["sent_back"])),
                         "open" if o["seconds"] is None else f"{o['seconds']:,.0f}", f"{o['total']['usd']:.3f}"])
    if not rows:
        return []
    return ["### Orders", "", "A call belongs to the order its ship had open; the review processes and the flagship's own turns belong to none. `Written` is what the "
            "call after each change of model wrote to the cache. `By message`: messages with an effort, which take their model at once on every side. "
            "`Sent back`: messages that gave her more to do after she had closed the order, without the first round of fixes that the case's "
            "own review asks for; `With it` counts that round too.", "",
            *table(["Run", "Order", "Ship (own model)", "Effort", "Think", "Worked on", "Thinking", "Changes", "Climbs", "Written", "USD of it", "By message", "Sent back", "With it", "Seconds", "USD"], rows, 9)]


def model_table(runs: list[dict]) -> list[str]:
    """USD by model and side, over all the cases with orders."""
    columns: dict = {}
    for r in sorted(runs, key=side_of):
        columns.setdefault(side_of(r), []).append(r)
    spent = {c: {m: sum(r["models"].get(m, {"usd": 0})["usd"] for r in rs) for m in {m for r in runs for m in r["models"]}} for c, rs in columns.items()}
    cell = lambda usd, c: f"{usd:.3f} ({usd / whole * 100:.0f} %)" if (whole := sum(spent[c].values())) else "-"
    rows = [[m, *(cell(spent[c][m], c) for c in columns)] for m in sorted({m for s in spent.values() for m in s}, key=lambda m: (measure.rank(m), m))]
    rows.append(["Opus and Fable", *(cell(sum(map(dear, rs)), c) for c, rs in columns.items())])
    return ["### USD by model, all these runs", "", *table(["Model", *(f"{c[1]}, {len(rs)} runs" for c, rs in columns.items())], rows)]


def pairs_of(runs: list[dict]) -> tuple[list, list[tuple[dict, dict]]]:
    """The two builds, and their runs with a result (`kept`) of each case side by side in the order they were made."""
    sides_of = sorted({side_of(r) for r in runs if r["build"]})
    if len(sides_of) != 2:
        return sides_of, []
    out = []
    for key in sorted({(r["case"], r["setting"]["case"]) for r in runs}):
        a, b = (sorted((r for r in runs if kept(r) and side_of(r) == s and (r["case"], r["setting"]["case"]) == key), key=lambda r: r["id"]) for s in sides_of)
        out += zip(a, b)
    return sides_of, out


def versus(runs: list[dict]) -> list[str]:
    """The figures a decision between two builds asks for. A pair counts when both of its runs handed the work out (`handed_over`)."""
    sides_of, pairs = pairs_of(runs)
    if not pairs:
        return []
    pairs = [(a, b) for a, b in pairs if met(a) and met(b)]
    names, middle = [s[1] for s in sides_of], statistics.median
    change = lambda a, b: f"{(b / a - 1) * 100:+.1f} %" if a else "-"
    rows, sums = [], [[0.0, 0.0], [0.0, 0.0]]
    for case in sorted({a["case"] for a, _ in pairs}):
        mine = [(a, b) for a, b in pairs if a["case"] == case]
        usd, seconds = ([middle([value(pair[n]) for pair in mine]) for n in (0, 1)] for value in (lambda r: r["total"]["usd"], lambda r: r["seconds"]))
        sums = [[x + y for x, y in zip(old, new)] for old, new in zip(sums, (usd, seconds))]
        rows.append([case, str(len(mine)), *(f"{u:.3f}" for u in usd), change(*usd), str(sum(b["total"]["usd"] < a["total"]["usd"] for a, b in mine)),
                     *(f"{s:,.0f}" for s in seconds), change(*seconds)])
    cheaper = sum(b["total"]["usd"] < a["total"]["usd"] for a, b in pairs)
    chance = sum(math.comb(len(pairs), k) for k in range(cheaper, len(pairs) + 1)) / 2 ** len(pairs) if pairs else 1.0
    if rows:
        rows.append(["sum of the medians", str(len(pairs)), *(f"{u:.3f}" for u in sums[0]), change(*sums[0]), f"{cheaper} (sign test, p = {chance:.3f})",
                     *(f"{s:,.0f}" for s in sums[1]), change(*sums[1])])
    facts = []
    for side in sides_of:
        rs = [r for r in runs if side_of(r) == side]
        done, wins = [o for r in rs for o in r.get("orders") or []], sum(r["passed"] for r in rs)
        whole = sum(r["total"]["usd"] for r in rs)
        deep = [o for o in done if o["effort"] == "deep"]
        climbs = Counter(c["trigger"] for o in done for c in o["climbs"])
        facts.append([f"{wins}/{len(rs)}", f"{sum(map(met, rs))}/{len(rs)}", str(sum(r["status"] == "finished" and not r["passed"] and not r.get("orders_left_open") for r in rs)),
                      f"{whole / wins:.3f}" if wins else "-", f"{sum(map(dear, rs)) / whole * 100:.1f} %" if whole else "-", str(len(done)),
                      ", ".join(f"{k} {n}" for k, n in sorted(Counter(o["effort"] or "none" for o in done).items())) or "-",
                      f"{sum(o['think'] in ('xhigh', 'max') for o in deep)}/{len(deep)}", ", ".join(f"{k} {n}" for k, n in sorted(climbs.items())) or "0",
                      str(sum(bool(o["climbs"]) for o in done)), str(sum(bool(o["sent_back"]) for o in done)), str(sum(bool(o["climbs"] or o["sent_back"]) for o in done)),
                      str(sum(bool(o.get("sent_back_all", o["sent_back"])) for o in done)),
                      str(sum(o["raised_by_message"] for o in done)), f"{sum(c['usd'] for o in done for c in o['changes']):.3f}"])
    labels = ["Passed", "Mechanism met", "Reported done with failed checks", "USD per passed run", "Share of USD on Opus and Fable", "Orders", "Ratings", "Deep ones with think xhigh or max",
              "Climbs by trigger", "Orders that climbed", "Orders sent back", "Orders with either", "Orders sent back, the review's first round included", "Messages with an effort", "USD written after changes of model"]
    return [f"### {names[0]} against {names[1]}", "", "Medians of the pairs of valid runs that finished, with their orders done, or were stopped by a limit (a lower bound), with their orders given; `cheaper` is the second build's.", "",
            *table(["Case", "Pairs", f"USD {names[0]}", f"USD {names[1]}", "Change", "Cheaper", "Seconds", "Seconds", "Change"], rows),
            *table(["All valid runs", *names], [[label, *(f[n] for f in facts)] for n, label in enumerate(labels)])]


def unusual(r: dict) -> list[str]:
    """Processes whose calls could not all be held against a total of their own; the naming helper never prints one."""
    return [f"{p} ({': '.join(why)})" for p, why in r["unchecked"].items() if why[0] != "name"]


def price_differs(r: dict) -> str:
    """Our price against the one Claude Code gives: another speed, a fee per search or a new list price would show here."""
    ours, theirs = r["total"]["usd"], r["claude_usd"]
    return f"{ours:.4f} USD here, {theirs:.4f} by Claude Code" if abs(ours - theirs) > max(0.0005, 0.005 * ours) else ""


def first_table(counted: dict) -> list[str]:
    """What the first call of each process found in the prompt cache, by kind of process."""
    rows = []
    for what, wanted in (("First of the run", lambda i, f: i == 0), ("Ships after it", lambda i, f: i and f["kind"] == "ship" and not f["resumed"]),
                         ("Ships resumed", lambda i, f: i and f["kind"] == "ship" and f["resumed"]), ("Helpers", lambda i, f: i and f["kind"] != "ship")):
        for column, rs in counted.items():
            # The naming helper may answer before the first ship: the first conversation is what counts.
            lists = [sorted(r["first_calls"], key=lambda f: f["kind"] not in ("ship", "session")) for r in rs]
            calls = [f for some in lists for i, f in enumerate(some) if wanted(i, f)]
            if calls:
                rows.append([what, column[1], str(len(calls)), str(sum(f["read"] > 0 for f in calls)),
                             *(spread([f[k] for f in calls]) for k in ("read", "write"))])
    return table(["First call of a process", "Side", "Processes", "with cache reads", "Cache reads", "Cache writes"], rows, 2) if rows else []


def marks_of(r: dict) -> list[str]:
    marks = [f"{r['status']}: {r['reason']}"] if r["status"] != "finished" else []
    marks += [c["name"] + (f" ({c['detail']})" if c["detail"] else "") for c in r["checks"] if not c["ok"] and not c["name"].startswith("(info)")]
    marks += [f"{k}: {r[k]}" for k in ("differences", "test_calls", "processes_without_calls", "unsplit_calls", "api_errors", "notes", "uncommitted", "orders_left_open", "refused_writes", "tmp_touched") if r.get(k)]
    marks += [f"new in /tmp, named by no call: {len(r['tmp_unclaimed'])}"] if r.get("tmp_unclaimed") else []     # no names: they may be of other programs
    marks += [f"{name}: {value}" for name, value in (("not all calls can be checked", unusual(r)), ("price differs", price_differs(r))) if value]
    marks += [f"merge refused: {m['branch']}" for m in r.get("merges", []) if not m["ok"]]
    if r["setting"]["effort"] != "free choice" and (odd := [e for e in r["efforts"] if "haiku" not in e and not e.endswith(f" {r['setting']['effort']}")]):
        marks.append(f"another effort than the pin: {odd}")
    if r.get("orders_min") and not handed_over(r):
        count, what = ("orders_given", "given to") if r["status"] in LIMITS else ("orders_handed_out", "done by")
        marks.append(f"mechanism not met: {r.get(count, 0)} orders {what} other ships of {r['orders_min']}, {r.get('flagship_edits', 0)} edits by the flagship herself")
    if r["config_added"]:       # by this run, or by another session meanwhile
        marks.append(f"new in ~/.claude since the run began: {', '.join(r['config_added'])}")
    return marks + ([] if r["settings_untouched"] else ["~/.claude/settings.json changed during the run"])


def group_tables(group: list[dict]) -> list[str]:
    """The cases of runs that may be compared."""
    out = []
    for probes in (False, True):
        cases: dict = {}
        for r in group:
            if bool(r["probe_of"]) == probes:
                cases.setdefault((r["case"], r["setting"]["case"]), []).append(r)
        if probes and cases:
            out += ["**Probes**: made to set off one mechanism, for build against build only; not part of the comparison with a plain session. "
                    "Only runs where the mechanism was met are in the medians.", ""]
        for (name, version), rs in sorted(cases.items()):
            out += case_tables(name + (f" (case version {version})" if sum(n == name for n, _ in cases) > 1 else ""), rs)
    if ordered := [r for r in group if r.get("orders_min")]:
        out += versus(ordered) + model_table(ordered)
    return out + order_tables(group)


def tables(runs: list[dict]) -> str:
    valid = [r for r in runs if kept(r)]     # no other run is in any figure
    settings: dict = {}
    for r in sorted(valid, key=lambda r: r["side"] == "plain"):     # the ships' runs make the groups, a plain run joins each it can be compared with
        same = {k: v for k, v in r["setting"].items() if k != "case"}
        homes = [t for t in settings if without_output(json.loads(t)) == without_output(same)] if r["side"] == "plain" else []
        for text in homes or [json.dumps(same, sort_keys=True)]:
            settings.setdefault(text, []).append(r)
    out = ["Median (lowest-highest) of the valid runs that finished, passed or not. A run stopped by a time, spend or message limit counts as failed, and its cost "
           "and time at the stop are lower bounds in the medians and in `USD spent per success`. Other stops are in no figure. "
           "A change is marked when the runs of the two sides overlap, or are fewer than three.", ""]
    for text, group in sorted(settings.items()):
        s = json.loads(text)
        user = ", ".join(f"{k} {v or 'not set'}" for k, v in (s.get("user") or {}).items())
        out += [f"## {s['model']}, effort {s['effort']}, Claude Code {s['claude']}" + (f", stage {s['stage']}" if s.get("stage") else "") + ("" if s.get("tmp") else ", /tmp closed to the runs")
                + ("" if s.get("output") or all(r["side"] == "plain" for r in group) else ", output folder closed to the fleet"), "",
                "Aliases and helpers: " + ", ".join(f"{a} = {m}" for a, m in s["models"].items()) + "." + (f" The user's own settings: {user}." if user else ""), ""]
        fleets = sorted({json.dumps(r["fleet"]) for r in group if r.get("fleet")})
        if len(fleets) > 1:
            out += ["**The ships do not have the same models of their own in all these runs: those that differ are not compared.**", ""]
        for fleet in fleets or [None]:
            if fleet:
                out += ["Ships: " + ", ".join(f"{n} {short(m)}" for n, m in json.loads(fleet).items()) + ".", ""]
            out += group_tables([r for r in group if not r.get("fleet") or json.dumps(r["fleet"]) == fleet])
    starts = [r["probe"]["usd"] for r in valid if r["build"]]
    if starts:
        out += [f"Overhead of an instance, not counted above: the plan-usage question at each start, {spread(starts, 5)} USD.", ""]
    if len(versions := Counter(r["harness"] for r in valid)) > 1:
        out += ["The runs come from several versions of the harness: " + ", ".join(f"{v} ({n})" for v, n in sorted(versions.items())) + ".", ""]
    listed = [r for r in runs if not r["invalid"]]
    if any(r.get("test_calls") for r in listed):
        sides_of = sorted({side_of(r) for r in listed})
        out += ["Runs that are valid by the rule of the test call (Claude Code may leave one tiny call after a change of model out of the total it prints; its cost is counted): "
                + ", ".join(f"{s[1]} {sum(bool(r.get('test_calls')) for r in mine)} of {len(mine)}" for s in sides_of for mine in [[r for r in listed if side_of(r) == s]]) + ".", ""]
    if none := [r for r in listed if not kept(r)]:
        out += ["## Runs without a result, in no figure above", "", *(f"- `{r['id']}` ({r['total']['usd']:.3f} USD): {r['status']}: {r['reason']}" for r in none), ""]
    if bad := [r for r in runs if r["invalid"]]:
        out += ["## Invalid runs, in no figure above", "", *(f"- `{r['id']}` ({r['total']['usd']:.3f} USD): " + "; ".join(r["invalid"]) for r in bad), ""]
    out += ["## To look at", "", *(f"- `{r['id']}`: " + "; ".join(m) for r in listed if (m := marks_of(r)))]
    return "\n".join(out) + "\n"


def report(options) -> int:
    runs = [r for r in records() if not options.only or r["id"] in options.only.split(",")]
    if not runs:
        raise SystemExit(f"no run in {ROOT / 'results'}")
    text = f"# Benchmark: {len(runs)} runs\n\nPrices of {measure.PRICES['read_on']}, {measure.PRICES['source']}.\n\n" + tables(runs)
    if options.markdown:
        Path(options.markdown).write_text(text, encoding="utf-8")
    print(text)
    return 0


def flagship_words(folder: Path) -> str:
    """What the flagship told the Admiral from the moment the first order given to another ship was done, all she told him
    when none was. Not her last turn alone: a late report can wake her for one that only says it was noted."""
    db = sqlite3.connect(f"file:{folder / 'bench.db'}?mode=ro", uri=True)
    flagship, name = db.execute("SELECT id, name FROM ships ORDER BY id LIMIT 1").fetchone()
    tasks = db.execute("SELECT id, assignee FROM tasks").fetchall()
    messages = db.execute("SELECT id, author, kind, body FROM messages ORDER BY id").fetchall()
    db.close()

    def given_and_done(order: int, assignee: str, body: str) -> bool:
        by = body.startswith(f"✅ Order {order} done by @")
        if not by and not body.startswith(f"✅ Order {order} closed"):
            return False
        if assignee:
            return assignee.lstrip("@").lower() != name.lower()
        return by and not body.startswith(f"✅ Order {order} done by @{name}.")

    done = min((number for number, author, _, body in messages if author == "system"
                and any(given_and_done(order, assignee or "", body) for order, assignee in tasks)), default=0)
    return "\n\n".join(body for number, author, kind, body in messages
                       if number > done and kind == "text" and author == str(flagship) and not body.startswith(("→ @", "📣 ")))


def veiled(text: str, r: dict) -> str:
    """Without what tells the sides apart: the run's name, which holds the side's, and the names of models."""
    text = re.sub(re.escape(r["id"]), "RUN", text, flags=re.I)
    return re.sub(r"(?:claude-)?\b(?:haiku|sonnet|opus|fable)\b(?:[- ]\d+(?:[-.]\d+)?\b)?", "MODEL", text, flags=re.I)


# Words of a run that could still give its side away: a person looks at these before the judge does.
TELLING = re.compile(r"escalat\w*|\bclimb\w*|stronger model|\bladder\b", re.I)


def blind(options) -> int:
    """The runs of two builds for a judge who must not know which is which: patch and final answer of each under a random
    code, and the pairs to compare, each twice, in random order. Which code is which run is written to another file."""
    folder, key = Path(options.folder).resolve(), Path(options.key).resolve()
    if folder in key.parents:
        raise SystemExit("the key must lie outside the folder the judge reads")
    if folder.exists() or key.exists():
        raise SystemExit(f"{folder if folder.exists() else key} is there already")
    runs = [r for r in records() if not r["invalid"] and r["side"] in options.sides.split(",") and r.get("orders_min") and r["setting"]["stage"] == options.stage]
    kinds = {json.dumps([r["setting"] | {"case": ""}, r["fleet"]], sort_keys=True) for r in runs}
    sides_of, pairs = pairs_of(runs)
    if len(kinds) != 1 or not pairs:
        raise SystemExit(f"runs of two builds in the same setting are needed; found {len(kinds)} settings, {len(pairs)} pairs, builds: {', '.join(s[1] for s in sides_of) or 'none'}")
    chance = random.SystemRandom()
    letters, digits = "BCDFGHJKLMNPQRSTVWXZ", "23456789"
    codes = iter(chance.sample([a + b + c for a in letters for b in digits for c in letters], 2 * len(pairs)))
    tasks = {case["name"]: "\n\n".join(case["turns"]) for case in fixture.cases().values()}
    known, once, again = {}, [], []
    for pair in pairs:
        both = []
        for r in pair:
            code, source = next(codes), ROOT / "results" / r["id"]
            files = {"patch.diff": veiled((source / "result.patch").read_text(errors="replace"), r), "answer.md": veiled(flagship_words(source), r)}
            (folder / code).mkdir(parents=True)
            for name, text in files.items():
                (folder / code / name).write_text(text, encoding="utf-8")
            known[code] = {"run": r["id"], "side": r["side"], "case": r["case"], "passed": r["passed"],
                           "telling_words": sorted({w.lower() for text in files.values() for w in TELLING.findall(text)})}
            both.append(code)
        chance.shuffle(both)
        # The second time the other way round: a judge who only prefers the first place contradicts itself.
        for where, (first, second) in ((once, both), (again, both[::-1])):
            where.append({"task": tasks[pair[0]["case"]], "first": first, "second": second})
    chance.shuffle(once)
    chance.shuffle(again)
    (folder / "pairs.json").write_text(json.dumps(once + again, indent=1, ensure_ascii=False), encoding="utf-8")
    key.parent.mkdir(parents=True, exist_ok=True)
    key.write_text(json.dumps(known, indent=1), encoding="utf-8")
    told = sum(bool(k["telling_words"]) for k in known.values())
    print(f"{len(pairs)} pairs, each to compare twice, in {folder}; the key is {key}"
          + (f". {told} runs hold words that may tell their side: see telling_words in the key" if told else ""))
    return 0


def show(options) -> int:
    folder = ROOT / "results" / options.run
    record = json.loads((folder / "run.json").read_text())
    calls = measure.load(folder)
    head = f"{'at':12} {'model':18} {'source':22} {'purpose':12} {'effort':7}" + "".join(f"{k:>9}" for k in measure.TOKENS) + f"{'USD':>10}"
    procs = measure.processes(folder)
    measure.name_purposes(procs)
    states = measure.reconciled(procs, calls)
    for proc in procs:
        mine = [c for c in calls if c["proc"] == proc["proc"]]
        print(f"\n{proc['kind']}{'' if proc['ship'] is None else ' ' + str(proc['ship'])}  {proc['proc']}  results {proc['results']}, "
              f"daemon commands {proc['switches']}, compactions {proc['compactions']}\n{head}")
        for c in mine:
            print(f"{str(c.get('at'))[11:23]:12} {c['model'][:18]:18} {str(c.get('source'))[:22]:22} {measure.purpose(c, proc):12} {str(c.get('effort')):7}"
                  + "".join(f"{int(c[k]):9}" for k in measure.TOKENS) + f"{c['usd']:10.5f}")
        t = measure.total(mine)
        print(f"{'sum':75}" + "".join(f"{t[k]:9}" for k in measure.TOKENS) + f"{t['usd']:10.5f}")
        print("printed by the process itself: " + (json.dumps({m: [u.get(k) for k in ('inputTokens', 'cacheCreationInputTokens', 'cacheReadInputTokens', 'outputTokens', 'costUSD')]
                                                              for m, u in proc["own"].items()}) if proc["own"] else "nothing")
              + "  -> " + ": ".join([states[proc["proc"]][0], *states[proc["proc"]][1]]))
    print("\nfirst call of each process: " + ("; ".join(f"{f['kind']}{'' if f['ship'] is None else ' ' + str(f['ship'])} {f['read']} read, {f['write']} written"
                                                      for f in record["first_calls"]) or "none"))
    print(f"\ntask {record['total']}\nprobe {record['probe']}\nby Claude Code's own price list {record['claude_usd']} USD")
    return 0


def cases(_) -> int:
    for key, case in fixture.cases().items():
        print(f"{key}  {case['title']}: {len(case['turns'])} turn(s), at most {case['max_minutes']} min and {case['max_usd']} USD"
              + (f"; probe ({case['probe']}), builds only" if case.get("probe") else "")
              + (f"; at least {case['orders_min']} orders, to {', '.join(case['ships'])}" if "ships" in case else ""))
    return 0


def main() -> int:
    top = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = top.add_subparsers(dest="command", required=True)
    versions = argparse.ArgumentParser(add_help=False)
    versions.add_argument("--build", action="append", metavar="NAME=REF[,ADMIRALTY_X=1]", help="a new build, or another ref for one of builds.json, whose switches stay")
    p = commands.add_parser("build", parents=[versions])
    p.add_argument("names", nargs="*")
    p.set_defaults(call=build)
    commands.add_parser("cases").set_defaults(call=cases)
    spending = argparse.ArgumentParser(add_help=False)
    spending.add_argument("--model", default=PIN["model"])
    spending.add_argument("--effort", default=PIN["effort"])
    spending.add_argument("--flagship", choices=list(MODELS), help="with the free choice: the flagship's own model, instead of the one she has")
    spending.add_argument("--minutes", type=float, help="time limit instead of the case's")
    spending.add_argument("--usd", type=float, help="spend limit instead of the case's")
    spending.add_argument("--claude", help="another claude to run (the tests' fake one)")
    spending.add_argument("--quiet", type=float, default=QUIET)
    spending.add_argument("--stage", default="", help="a name for these runs, such as pilot: never put together with those of another stage")
    p = commands.add_parser("run", parents=[spending, versions])
    p.add_argument("case", choices=list(fixture.cases()))
    p.add_argument("side", help="plain, or the name of a build")
    p.add_argument("--auto", action="store_true", help="leave model and effort to Admiralty")
    p.set_defaults(call=run)
    p = commands.add_parser("suite", parents=[spending, versions])
    p.add_argument("--cases", required=True, help="keys, or `all` (the six), `probes`, or `flex` (those with orders between ships)")
    p.add_argument("--sides", default="plain,before,after", help="plain and builds; NAME-auto leaves the model choice to it")
    p.add_argument("--runs", type=int, default=1)
    p.add_argument("--yes", action="store_true")
    p.add_argument("--window-checked", action="store_true", help=f"do not read the 5-hour window: you made sure it is below {WINDOW} %%")
    p.set_defaults(call=suite)
    p = commands.add_parser("report")
    p.add_argument("--markdown")
    p.add_argument("--only", help="run ids, comma separated")
    p.set_defaults(call=report)
    p = commands.add_parser("blind", help="patches and answers of two builds under random codes, for a judge")
    p.add_argument("--sides", required=True, help="two builds, without -auto")
    p.add_argument("--stage", default="")
    p.add_argument("--folder", required=True, help="a new folder, all that the judge may read")
    p.add_argument("--key", required=True, help="a new file outside it, which the judge never reads")
    p.set_defaults(call=blind)
    p = commands.add_parser("show")
    p.add_argument("run")
    p.set_defaults(call=show)
    options = top.parse_args()
    return options.call(options)


if __name__ == "__main__":
    sys.exit(main())
