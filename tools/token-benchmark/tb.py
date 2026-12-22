#!/usr/bin/env python3
"""Tokens, cost and time of the same task given to a plain Claude Code session and to builds of Admiralty.

    tb.py build [NAME]              clean builds of the Admiralty versions of builds.json
    tb.py run CASE SIDE [--auto]    one run (spends tokens); SIDE is `plain` or a build: `before`, `after`
    tb.py suite --cases 1,2 --runs 3 --yes
    tb.py report [--markdown FILE]  the tables
    tb.py show RUN                  one run call by call, to check it by hand
    tb.py cases                     the cases and their limits

    --build NAME=REF[,ADMIRALTY_X=1...] adds or replaces a build: REF is a commit, a branch or the path of a binary.
"""

import argparse
import fcntl
import hashlib
import itertools
import json
import os
import shutil
import statistics
import subprocess
import sys
import time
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
OWN_VARIABLES = {"ADMIRALTY_DB", "ADMIRALTY_ADDR", "ADMIRALTY_WORKDIR", "ADMIRALTY_UI"}


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest() if path.exists() else ""


def builds(options) -> dict[str, dict]:
    """builds.json, then what --build says: {name: {"ref": ..., "switches": {...}}}."""
    found = json.loads((HERE / "builds.json").read_text())
    for text in options.build or []:
        name, _, rest = text.partition("=")
        ref, *switches = rest.split(",")
        found[name] = {"ref": ref, "switches": dict(s.split("=", 1) for s in switches)}
    for name, wanted in found.items():
        if name == "plain" or not name.isalnum():
            raise SystemExit(f"a build cannot be called {name!r}")
        if bad := [k for k in wanted["switches"] if not k.startswith("ADMIRALTY_") or k in OWN_VARIABLES]:
            raise SystemExit(f"not a switch of Admiralty's: {', '.join(bad)}")
    return found


def built(name: str, wanted: dict) -> dict:
    """The build, made if need be: from a clean export of a commit, never from a working copy."""
    ref, switches = wanted["ref"], wanted["switches"]
    if not ref:
        raise SystemExit(f"builds.json does not say yet what `{name}` is: --build {name}=REF")
    if "/" in ref and Path(ref).is_file():
        binary, commit = Path(ref).resolve(), None
        ui = next((p / "ui" for p in binary.parents if (p / "ui/index.html").exists()), None)
        if ui is None:
            raise SystemExit(f"no ui/ folder above {binary}")
    else:
        commit = subprocess.run(["git", "-C", str(HERE), "rev-parse", "--verify", f"{ref}^{{commit}}"], capture_output=True, text=True, check=True).stdout.strip()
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


class Job:
    def __init__(self, case: dict, side: str, auto: bool, options, build: dict | None):
        if not confine.available():
            raise SystemExit("this kernel cannot confine the runs (Landlock 6 or later): not started")
        self.case, self.side, self.build = case, side, build
        self.pin = None if auto else {"model": options.model, "effort": options.effort}
        self.plan = {"pin": self.pin, "models": MODELS}
        self.quiet = options.quiet
        self.max_minutes, self.max_usd = options.minutes or case["max_minutes"], options.usd or case["max_usd"]
        self.id = f"{datetime.now():%m%d-%H%M%S}-{case['name'].split('-')[0]}-{side}{'-auto' if auto else ''}"
        self.results, self.work, self.config = ROOT / "results" / self.id, ROOT / "work" / self.id, CONFIG
        # Under /tmp, like the temporary folder of any session: Admiralty's rules treat that place apart.
        self.tmp = Path("/tmp") / f"tb-{self.id}-{os.getpid()}"
        self.results.mkdir(parents=True)
        (self.work / "home").mkdir(parents=True)
        self.tmp.mkdir(mode=0o700)
        # A folder name of its own: worktrees, session logs and Claude Code's memory are filed under it.
        self.repo = self.work / f"stockroom-{self.id.lower()}"
        self.commit = fixture.make(case, self.repo)
        self.collector = measure.Collector(self.results)
        self.bin = self.work / "bin"
        self.bin.mkdir()
        (self.work / "shell").mkdir()
        for source, target in (("shim.py", self.bin / "claude"), ("shell.py", self.work / "shell/bash"), ("confine.py", self.bin / "confine.py"),
                               ("confine.py", self.work / "shell/confine.py")):
            shutil.copy(HERE / "lib" / source, target)
            target.chmod(0o755)
        # The versioned file, not the link that an update moves.
        real = str(Path(options.claude or shutil.which("claude")).resolve())
        open_to_all = [str(p) for p in (self.repo, self.work / "home", self.tmp)]
        restore = {k: os.environ[k] for k in ("HOME", "DBUS_SESSION_BUS_ADDRESS") if k in os.environ}
        conf = {
            "claude": real, "procs": str(self.results / "procs"), "collector": self.collector.url, "pin": self.pin, "models": MODELS,
            "restore": restore, "remove": [k for k in ("DBUS_SESSION_BUS_ADDRESS",) if k not in os.environ],
            "tmp": str(self.tmp), "shell": str(self.work / "shell/bash"), "network": build is None,
            "folders": [*open_to_all, str(CONFIG)],      # claude renews the login and writes its session logs there
            "shell_folders": [*open_to_all, str(CONFIG / "shell-snapshots"), str(CONFIG / "session-env")],
            "deny": self.denied()}
        for folder in (self.bin, self.work / "shell"):
            (folder / "shim.json").write_text(json.dumps(conf))
        self.version = subprocess.run([real, "--version"], stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=30).stdout.strip()
        # Started from a session of the live fleet, we carry its marks: neither side may see them.
        self.env = {k: v for k, v in os.environ.items() if not k.startswith(("CLAUDE", "ADMIRALTY", "OTEL_", "STOCKROOM_", "TB_"))}
        self.env |= {"PATH": f"{self.bin}:{os.environ['PATH']}", "TB_RUN": self.id, "TMPDIR": str(self.tmp)}
        self.started = time.time()

    @staticmethod
    def denied() -> list[str]:
        """Rules for claude's own file tools, which run inside claude and so may write where it may: everything that is
        under ~/.claude now is closed to them. What a run adds, such as the memory of its own project, is not there yet."""
        there = [p for p in (*CONFIG.glob("*"), *CONFIG.glob("projects/*")) if p != CONFIG / "projects"]
        return [f"Edit(/{p}{'/**' if p.is_dir() else ''})" for p in sorted(there)]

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

    def metas(self) -> list[dict]:
        return [json.loads(p.read_text()) for p in (self.results / "procs").glob("*/meta.json")]

    def execute(self) -> dict:
        side = sides.Fleet(self) if self.build else sides.Plain(self)
        settings, answers, status, reason = digest(SETTINGS), [], "finished", ""
        try:
            side.start()
            for number, text in enumerate(self.case["turns"], start=1):
                answers.append(side.turn(text))
                print(f"  turn {number}/{len(self.case['turns'])}: {side.turns[-1]['seconds']} s, "
                      f"{self.collector.usd():.3f} USD so far", flush=True)
        except sides.Stop as stop:
            status, reason = stop.status, str(stop)
        except KeyboardInterrupt:
            status, reason = "error", "interrupted"
        finally:
            if hasattr(side, "process"):
                side.stop()
            swept = sides.sweep(self.id)
            time.sleep(0.5)
            self.collector.close()
        calls = self.collector.calls
        checks = fixture.confined_check(self.case, self.repo, self.commit, answers, self.tmp)
        (self.results / "answers.json").write_text(json.dumps(answers, indent=1, ensure_ascii=False))
        (self.results / "result.patch").write_text(self.git("diff", "--no-ext-diff", "--no-textconv", self.commit) + "\n")
        ending = side.finish()
        figures = measure.summary(self.results, calls, self.plan)
        shutil.rmtree(self.tmp, ignore_errors=True)
        invalid = list(dict.fromkeys(self.collector.trouble)) + [f"a model outside the plan: {u}" for u in figures["unplanned"]]
        if "other" in figures["kinds"] or "unknown process" in figures["kinds"]:
            invalid.append("a claude process of an unknown kind")
        record = {
            "id": self.id, "case": self.case["name"], "probe_of": self.case.get("probe"), "side": self.side, "build": self.build, "invalid": invalid, "status": status, "reason": reason,
            "passed": status == "finished" and not invalid and fixture.passed(checks), "checks": checks,
            "seconds": round(sum(t["seconds"] for t in side.turns), 1), "elapsed": round(time.time() - self.started, 1),
            "turns": side.turns, 
            # Runs are put together or compared only when all of this is the same.
            "setting": {"model": self.pin["model"] if self.pin else "free choice", "effort": self.pin["effort"] if self.pin else "free choice",
                        "models": MODELS, "claude": self.version, "case": fixture.digest(self.case)},
            "prices": {k: measure.PRICES[k] for k in ("source", "read_on")}, "permissions": side.permissions, "questions": side.replies,
            "notes": side.notes, "api_errors": len(self.collector.errors), "swept": swept,
            "settings_untouched": settings == digest(SETTINGS), **ending, **figures,
        }
        if self.build:
            record |= {"merges": getattr(side, "merges", []), "uncommitted": getattr(side, "leftovers", []), "orders_left_open": getattr(side, "stalled", 0)}
        (self.results / "run.json").write_text(json.dumps(record, indent=1, ensure_ascii=False))
        return record


def one(case: dict, side: str, auto: bool, options, build: dict | None) -> dict:
    if case.get("probe") and not build:
        raise SystemExit(f"{case['name']} is a probe of Admiralty's own workings: only for builds")
    auto = auto or case.get("auto", False)
    ROOT.mkdir(parents=True, exist_ok=True)
    with open(ROOT / "lock", "w") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise SystemExit("a run is under way: two at once would disturb each other's times")
        job = Job(case, side, auto, options, build)
        print(f"{job.id}: {case['title']}, {build['label'] if build else side}{' (free model choice)' if auto else ''}", flush=True)
        record = job.execute()
    good = "passed" if record["passed"] else f"NOT passed ({record['status']} {record['reason']})"
    print(f"  {good}; {record['total']['usd']:.3f} USD, {record['seconds']} s, {record['total']['calls']} calls, {record['processes']} processes")
    for check in record["checks"]:
        if not check["ok"]:
            print(f"  - {check['name']}: {check['detail']}")
    for name, value in (("INVALID", record["invalid"]), ("figures that differ", record["differences"]), ("processes without any call", record["processes_without_calls"]),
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
        chosen = built(options.side, known[options.side])
    return 0 if one(fixture.cases()[options.case], options.side, options.auto, options, chosen)["passed"] else 1


def suite(options) -> int:
    cases, known = fixture.cases(), builds(options)
    keys = [k for c in options.cases.split(",") for k in
            ([k for k in cases if bool(cases[k].get("probe")) == (c == "probes")] if c in ("all", "probes") else [c])]
    names = options.sides.split(",")
    if missing := [k for k in keys if k not in cases] + [n for n in names if n.removesuffix("-auto") not in ("plain", *known) or n == "plain-auto"]:
        raise SystemExit(f"unknown: {', '.join(missing)}")
    for name in names:
        if name != "plain" and not known[name.removesuffix("-auto")]["ref"]:
            built(name, known[name.removesuffix("-auto")])       # says what is missing
    plan = []
    for number in range(options.runs):
        for case in (cases[k] for k in keys):
            sides_of = [n for n in names if not case.get("probe") or n != "plain"]
            # Each side comes first in turn: none always finds the prompt cache warmed by another.
            turn = number % len(sides_of) if sides_of else 0
            plan += [(case, name) for name in sides_of[turn:] + sides_of[:turn]]
    if not options.yes:
        most = sum(options.usd or case["max_usd"] for case, _ in plan)
        raise SystemExit("\n".join(f"{case['name']:14} {name}" for case, name in plan)
                         + f"\n{len(plan)} runs, at most {most:.0f} USD (API-equivalent) by their limits. Add --yes to start.")
    # Once for the whole suite: a branch that moves meanwhile does not change what is compared.
    made = {n: built(n, known[n]) for n in {n.removesuffix("-auto") for n in names} - {"plain"}}
    for case, name in plan:
        base = name.removesuffix("-auto")
        one(case, base, name != base, options, made.get(base))
    return 0


def records() -> list[dict]:
    return [json.loads(p.read_text()) for p in sorted((ROOT / "results").glob("*/run.json"))]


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
    ("- refused", lambda r: r["requests"]["refused"], 0, False), ("Shell commands", lambda r: r["shell_commands"], 0, False),
    ("Ships", lambda r: r["ships"], 0, False), ("Processes", lambda r: r["processes"], 0, False), ("Compactions", lambda r: r["compactions"], 0, False)]


def side_of(r: dict) -> tuple:
    order = ["plain", "before", "after"]
    label = r["build"]["label"] if r["build"] else "plain"
    # The binary too: a label shows seven characters of the commit, not what was compiled.
    return order.index(r["side"]) if r["side"] in order else len(order), label, r["build"]["sha256"] if r["build"] else ""


def table(head: list[str], rows: list[list[str]], left: int = 1) -> list[str]:
    return ["| " + " | ".join(head) + " |", "|" + "---|" * left + "---:|" * (len(head) - left), *("| " + " | ".join(row) + " |" for row in rows), ""]


def case_tables(title: str, runs: list[dict]) -> list[str]:
    columns: dict = {}
    for r in sorted(runs, key=side_of):
        columns.setdefault(side_of(r), []).append(r)
    probe = runs[0]["probe_of"]
    # A probe says something only when what it is for took place.
    counted = {c: [r for r in rs if r["status"] == "finished" and (not probe or r["mechanisms"].get(probe))] for c, rs in columns.items()}
    names = [c[1] for c in columns]
    money = lambda rs: f"{sum(r['total']['usd'] for r in rs) / wins:.3f}" if (wins := sum(r["passed"] for r in rs)) else "-"
    rows = [["Passed", *(f"{sum(r['passed'] for r in rs)}/{len(rs)}" for rs in columns.values())]]
    if probe:
        rows.append([f"Mechanism met ({probe})", *(f"{sum(bool(r.get('mechanisms', {}).get(probe)) for r in rs)}/{len(rs)}" for rs in columns.values())])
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
    return out


def marks_of(r: dict) -> list[str]:
    marks = [f"{r['status']}: {r['reason']}"] if r["status"] != "finished" else []
    marks += [c["name"] + (f" ({c['detail']})" if c["detail"] else "") for c in r["checks"] if not c["ok"] and not c["name"].startswith("(info)")]
    marks += [f"{k}: {r[k]}" for k in ("differences", "processes_without_calls", "unsplit_calls", "api_errors", "notes", "uncommitted", "orders_left_open") if r.get(k)]
    marks += [f"merge refused: {m['branch']}" for m in r.get("merges", []) if not m["ok"]]
    if r["setting"]["effort"] != "free choice" and (odd := [e for e in r["efforts"] if "haiku" not in e and not e.endswith(f" {r['setting']['effort']}")]):
        marks.append(f"another effort than the pin: {odd}")
    return marks + ([] if r["settings_untouched"] else ["~/.claude/settings.json changed during the run"])


def tables(runs: list[dict]) -> str:
    valid = [r for r in runs if not r["invalid"]]
    settings: dict = {}
    for r in valid:
        same = {k: v for k, v in r["setting"].items() if k != "case"}
        settings.setdefault(json.dumps(same, sort_keys=True), []).append(r)
    out = ["Median (lowest-highest) of the valid runs that finished, passed or not. Runs stopped by a limit or an error count in `Passed` and in "
           "`USD spent per success`. A change is marked when the runs of the two sides overlap, or are fewer than three.", ""]
    for text, group in sorted(settings.items()):
        s = json.loads(text)
        out += [f"## {s['model']}, effort {s['effort']}, Claude Code {s['claude']}", "",
                "Aliases and helpers: " + ", ".join(f"{a} = {m}" for a, m in s["models"].items()) + ".", ""]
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
    starts = [r["probe"]["usd"] for r in valid if r["build"]]
    if starts:
        out += [f"Overhead of an instance, not counted above: the plan-usage question at each start, {spread(starts, 5)} USD.", ""]
    if bad := [r for r in runs if r["invalid"]]:
        out += ["## Invalid runs, in no figure above", "", *(f"- `{r['id']}` ({r['total']['usd']:.3f} USD): " + "; ".join(r["invalid"]) for r in bad), ""]
    out += ["## To look at", "", *(f"- `{r['id']}`: " + "; ".join(m) for r in valid if (m := marks_of(r)))]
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


def show(options) -> int:
    folder = ROOT / "results" / options.run
    record = json.loads((folder / "run.json").read_text())
    calls = measure.load(folder)
    head = f"{'at':12} {'model':18} {'source':22} {'purpose':12} {'effort':7}" + "".join(f"{k:>9}" for k in measure.TOKENS) + f"{'USD':>10}"
    procs = measure.processes(folder)
    measure.name_purposes(procs)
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
              + ("  DIFFERS: " + "; ".join(measure.reconcile(proc, mine)) if measure.reconcile(proc, mine) else ""))
    print(f"\ntask {record['total']}\nprobe {record['probe']}\nby Claude Code's own price list {record['claude_usd']} USD")
    return 0


def cases(_) -> int:
    for key, case in fixture.cases().items():
        print(f"{key}  {case['title']}: {len(case['turns'])} turn(s), at most {case['max_minutes']} min and {case['max_usd']} USD"
              + (f"; probe ({case['probe']}), builds only" if case.get("probe") else ""))
    return 0


def main() -> int:
    top = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = top.add_subparsers(dest="command", required=True)
    versions = argparse.ArgumentParser(add_help=False)
    versions.add_argument("--build", action="append", metavar="NAME=REF[,ADMIRALTY_X=1]", help="add or replace a build of builds.json")
    p = commands.add_parser("build", parents=[versions])
    p.add_argument("names", nargs="*")
    p.set_defaults(call=build)
    commands.add_parser("cases").set_defaults(call=cases)
    spending = argparse.ArgumentParser(add_help=False)
    spending.add_argument("--model", default=PIN["model"])
    spending.add_argument("--effort", default=PIN["effort"])
    spending.add_argument("--minutes", type=float, help="time limit instead of the case's")
    spending.add_argument("--usd", type=float, help="spend limit instead of the case's")
    spending.add_argument("--claude", help="another claude to run (the tests' fake one)")
    spending.add_argument("--quiet", type=float, default=QUIET)
    p = commands.add_parser("run", parents=[spending, versions])
    p.add_argument("case", choices=list(fixture.cases()))
    p.add_argument("side", help="plain, or the name of a build")
    p.add_argument("--auto", action="store_true", help="leave model and effort to Admiralty")
    p.set_defaults(call=run)
    p = commands.add_parser("suite", parents=[spending, versions])
    p.add_argument("--cases", required=True, help="keys, or `all` (the six), or `probes`")
    p.add_argument("--sides", default="plain,before,after", help="plain and builds; NAME-auto leaves the model choice to it")
    p.add_argument("--runs", type=int, default=1)
    p.add_argument("--yes", action="store_true")
    p.set_defaults(call=suite)
    p = commands.add_parser("report")
    p.add_argument("--markdown")
    p.add_argument("--only", help="run ids, comma separated")
    p.set_defaults(call=report)
    p = commands.add_parser("show")
    p.add_argument("run")
    p.set_defaults(call=show)
    options = top.parse_args()
    return options.call(options)




if __name__ == "__main__":
    sys.exit(main())
