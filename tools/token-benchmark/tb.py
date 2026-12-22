#!/usr/bin/env python3
"""Tokens, cost and time of the same task on side A (one plain Claude Code session) and on side B (Admiralty).

    tb.py build                     clean build of the Admiralty baseline
    tb.py run CASE SIDE [--auto]    one run (spends tokens)
    tb.py suite --cases 1,2 --runs 3 --yes
    tb.py report [--markdown FILE]  the tables
    tb.py show RUN                  one run call by call, to check it by hand
    tb.py cases                     the cases and their limits
"""

import argparse
import fcntl
import hashlib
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
import fixture
import measure
import sides

BASELINE = "3e5c143"
ROOT = Path(os.environ.get("TB_ROOT", Path.home() / ".local/share/tb"))
PIN = {"model": "claude-opus-5-6", "effort": "medium"}
QUIET = 8.0     # seconds without any work before a turn counts as over; not part of the measured time
SETTINGS = Path.home() / ".claude/settings.json"


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest() if path.exists() else ""


def build(_=None) -> Path:
    folder = ROOT / "build" / BASELINE
    if not (folder / "src/target/release/admiralty").exists():
        (folder / "src").mkdir(parents=True, exist_ok=True)
        tar = subprocess.run(["git", "-C", str(HERE), "archive", "--format=tar", f"{BASELINE}:"], capture_output=True, check=True).stdout
        subprocess.run(["tar", "-x", "-C", str(folder / "src")], input=tar, check=True)
        subprocess.run(["cargo", "build", "--release", "--locked"], cwd=folder / "src", check=True)
    # Every place that starts a model must go through the PATH, where the shim is.
    launches = [line for f in (folder / "src/src").glob("*.rs") for line in f.read_text().splitlines()
                if "Command::new" in line and "claude" in line]
    if len(launches) != 4 or not all('Command::new("claude")' in line for line in launches):
        raise SystemExit(f"the baseline starts claude in unexpected ways: {launches}")
    return folder


class Job:
    def __init__(self, case: dict, side: str, auto: bool, options):
        self.case, self.side = case, side
        self.label = side + ("-auto" if auto else "")
        self.pin = None if auto else {"model": options.model, "effort": options.effort}
        self.quiet = options.quiet
        self.max_minutes, self.max_usd = options.minutes or case["max_minutes"], options.usd or case["max_usd"]
        self.id = f"{datetime.now():%m%d-%H%M%S}-{case['name'].split('-')[0]}{self.label}"
        self.results, self.work = ROOT / "results" / self.id, ROOT / "work" / self.id
        self.results.mkdir(parents=True)
        self.work.mkdir(parents=True)
        # A folder name of its own: worktrees, session logs and Claude Code's memory are filed under it.
        self.repo = self.work / f"stockroom-{self.id.lower()}"
        self.commit = fixture.make(case, self.repo)
        self.build = build() if side == "B" else None
        self.collector = measure.Collector(self.results)
        self.bin = self.work / "bin"
        self.bin.mkdir()
        shutil.copy(HERE / "lib/shim.py", self.bin / "claude")
        os.chmod(self.bin / "claude", 0o755)
        real = options.claude or shutil.which("claude")
        restore = {k: os.environ[k] for k in ("HOME", "DBUS_SESSION_BUS_ADDRESS") if k in os.environ}
        (self.bin / "shim.json").write_text(json.dumps({
            "claude": str(Path(real).absolute()), "procs": str(self.results / "procs"), "collector": self.collector.url, "pin": self.pin,
            "restore": restore, "remove": [k for k in ("DBUS_SESSION_BUS_ADDRESS",) if k not in os.environ]}))
        self.version = subprocess.run([real, "--version"], stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=30).stdout.strip()
        # Started from a session of the live fleet, we carry its marks: neither side may see them.
        self.env = {k: v for k, v in os.environ.items() if not k.startswith(("CLAUDE", "ADMIRALTY", "OTEL_", "STOCKROOM_", "TB_"))}
        self.env |= {"PATH": f"{self.bin}:{os.environ['PATH']}", "TB_RUN": self.id}
        self.started = time.time()

    def metas(self) -> list[dict]:
        return [json.loads(p.read_text()) for p in (self.results / "procs").glob("*/meta.json")]

    def execute(self) -> dict:
        side = sides.Plain(self) if self.side == "A" else sides.Fleet(self)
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
        checks = fixture.check(self.case, self.repo, self.commit, answers)
        (self.results / "answers.json").write_text(json.dumps(answers, indent=1, ensure_ascii=False))
        (self.results / "result.patch").write_text(subprocess.run(["git", "-C", str(self.repo), "diff", self.commit],
                                                                  capture_output=True, text=True).stdout)
        if self.side == "B" and (self.work / "data/bench.db").exists():
            shutil.copy(self.work / "data/bench.db", self.results / "bench.db")
        record = {
            "id": self.id, "case": self.case["name"], "side": self.label, "status": status, "reason": reason,
            "passed": status == "finished" and fixture.passed(checks), "checks": checks,
            "seconds": round(sum(t["seconds"] for t in side.turns), 1), "elapsed": round(time.time() - self.started, 1),
            "turns": side.turns, "pin": self.pin, "claude": self.version, "baseline": BASELINE if self.side == "B" else None,
            "prices": {k: measure.PRICES[k] for k in ("source", "read_on")}, "permissions": side.permissions, "questions": side.replies,
            "notes": side.notes, "api_errors": len(self.collector.errors), "swept": swept,
            "settings_untouched": settings == digest(SETTINGS), **measure.summary(self.results, calls),
        }
        if self.side == "B":
            record |= {"merges": getattr(side, "merges", []), "uncommitted": getattr(side, "leftovers", []), "orders_left_open": getattr(side, "stalled", 0)}
        (self.results / "run.json").write_text(json.dumps(record, indent=1, ensure_ascii=False))
        return record


def one(case: dict, side: str, auto: bool, options) -> dict:
    ROOT.mkdir(parents=True, exist_ok=True)
    with open(ROOT / "lock", "w") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise SystemExit("a run is under way: two at once would disturb each other's times")
        job = Job(case, side, auto, options)
        print(f"{job.id}: {case['title']}, side {job.label}", flush=True)
        record = job.execute()
    good = "passed" if record["passed"] else f"NOT passed ({record['status']} {record['reason']})"
    print(f"  {good}; {record['total']['usd']:.3f} USD, {record['seconds']} s, {record['total']['calls']} calls, {record['processes']} processes")
    for check in record["checks"]:
        if not check["ok"]:
            print(f"  - {check['name']}: {check['detail']}")
    for name, value in (("figures that differ", record["differences"]), ("processes without any call", record["processes_without_calls"]),
                        ("calls without cache split", record["unsplit_calls"]), ("notes", record["notes"])):
        if value:
            print(f"  ! {name}: {value}")
    return record


def run(options) -> int:
    return 0 if one(fixture.cases()[options.case], options.side, options.auto, options)["passed"] else 1


def suite(options) -> int:
    cases = fixture.cases()
    wanted = [cases[c] for c in options.cases.split(",")]
    names = options.sides.split(",")
    total = len(wanted) * len(names) * options.runs
    if not options.yes:
        most = sum(c["max_usd"] for c in wanted) * len(names) * options.runs
        raise SystemExit(f"{total} runs, at most {most:.0f} USD (API-equivalent) by their limits. Add --yes to start.")
    for number in range(options.runs):
        for case in wanted:
            # A B, then B A: neither side always finds the prompt cache warmed by the other.
            for name in names if number % 2 == 0 else names[::-1]:
                one(case, name[0], name.endswith("-auto"), options)
    return 0


def records() -> list[dict]:
    return [json.loads(p.read_text()) for p in sorted((ROOT / "results").glob("*/run.json"))]


def spread(values: list[float], digits: int = 0) -> str:
    if not values:
        return "-"
    middle, low, high = (f"{v:,.{digits}f}" for v in (statistics.median(values), min(values), max(values)))
    return middle if len(values) == 1 else f"{middle} ({low}-{high})"


def tables(runs: list[dict]) -> str:
    out = []
    groups: dict = {}
    for r in runs:
        groups.setdefault((r["case"], r["side"]), []).append(r)
    out += ["## Per case and side", "", "Median (lowest-highest) of the runs that finished, passed or not; runs stopped by a limit or an error are only "
            "in `passed` and in `USD per success` (all that was spent, divided by the passes).", "",
            "| Case | Side | Passed | USD | USD per success | Seconds | API calls | Agent turns | Ships | Processes | Compactions |",
            "|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|"]
    for (case, side), rs in sorted(groups.items()):
        done = [r for r in rs if r["status"] == "finished"]
        wins = sum(r["passed"] for r in rs)
        col = lambda f, d=0: spread([f(r) for r in done], d)
        out.append(f"| {case} | {side} | {wins}/{len(rs)} | {col(lambda r: r['total']['usd'], 3)} | "
                   f"{sum(r['total']['usd'] for r in rs) / wins if wins else float('nan'):.3f} | {col(lambda r: r['seconds'])} | "
                   f"{col(lambda r: r['total']['calls'])} | {col(lambda r: r['agent_turns'])} | {col(lambda r: r['ships'])} | "
                   f"{col(lambda r: r['processes'])} | {col(lambda r: r['compactions'])} |")
    out += ["", "## Tokens, per model", "", "| Case | Side | Model | Fresh input | Cache writes 5 min | Cache writes 1 h | Cache reads | Output | USD |",
            "|---|---|---|---:|---:|---:|---:|---:|---:|"]
    for (case, side), rs in sorted(groups.items()):
        done = [r for r in rs if r["status"] == "finished"]
        for model in sorted({m for r in done for m in r["models"]}):
            zero = dict.fromkeys((*measure.TOKENS, "usd"), 0)
            cells = [spread([r["models"].get(model, zero)[k] for r in done], 3 if k == "usd" else 0) for k in (*measure.TOKENS, "usd")]
            out.append(f"| {case} | {side} | {model} | " + " | ".join(cells) + " |")
    out += ["", "## B against A", "", "Ratio of the medians; below 1, Admiralty needs less.", "", "| Case | Side | USD | Seconds | Output tokens | Cache reads |", "|---|---|---:|---:|---:|---:|"]
    for (case, side), rs in sorted(groups.items()):
        base = [r for r in groups.get((case, "A"), []) if r["status"] == "finished"]
        done = [r for r in rs if r["status"] == "finished"]
        if side == "A" or not base or not done:
            continue
        ratio = lambda f: (lambda a, b: f"{b / a:.2f}" if a else "-")(statistics.median(map(f, base)), statistics.median(map(f, done)))
        out.append(f"| {case} | {side} | {ratio(lambda r: r['total']['usd'])} | {ratio(lambda r: r['seconds'])} | "
                   f"{ratio(lambda r: r['total']['output'])} | {ratio(lambda r: r['total']['read'])} |")
    out += ["", "## Where side B spends", "", "| Case | Side | Kind of process | API calls | USD |", "|---|---|---|---:|---:|"]
    for (case, side), rs in sorted(groups.items()):
        for kind in sorted({k for r in rs for k in r["kinds"]}) if side != "A" else []:
            of = [r["kinds"].get(kind, {"calls": 0, "usd": 0}) for r in rs if r["status"] == "finished"]
            out.append(f"| {case} | {side} | {kind} | {spread([k['calls'] for k in of])} | {spread([k['usd'] for k in of], 4)} |")
    probes = [r["probe"]["usd"] for r in runs if r["side"] != "A"]
    if probes:
        out += ["", f"Overhead of the instance, not counted above: the plan-usage question at each start, {spread(probes, 5)} USD."]
    out += ["", "## To look at", ""]
    for r in runs:
        marks = [f"{r['status']}: {r['reason']}"] if r["status"] != "finished" else []
        marks += [c["name"] + (f" ({c['detail']})" if c["detail"] else "") for c in r["checks"] if not c["ok"] and not c["name"].startswith("(info)")]
        marks += [f"{k}: {r[k]}" for k in ("differences", "processes_without_calls", "unsplit_calls", "api_errors", "notes", "uncommitted", "orders_left_open") if r.get(k)]
        marks += [f"merge refused: {m['branch']}" for m in r.get("merges", []) if not m["ok"]]
        marks += [] if r["settings_untouched"] else ["~/.claude/settings.json changed during the run"]
        if marks:
            out.append(f"- `{r['id']}`: " + "; ".join(marks))
    return "\n".join(out) + "\n"


def report(options) -> int:
    runs = [r for r in records() if not options.only or r["id"] in options.only.split(",")]
    if not runs:
        raise SystemExit(f"no run in {ROOT / 'results'}")
    versions = sorted({r["claude"] for r in runs})
    pins = sorted({f"{r['pin']['model']} at {r['pin']['effort']}" if r["pin"] else "free (auto)" for r in runs})
    text = (f"# Benchmark: {len(runs)} runs\n\nClaude Code {', '.join(versions)}; model {', '.join(pins)}; prices of {measure.PRICES['read_on']}, "
            f"{measure.PRICES['source']}.\n\n" + tables(runs))
    if options.markdown:
        Path(options.markdown).write_text(text, encoding="utf-8")
    print(text)
    return 0


def show(options) -> int:
    folder = ROOT / "results" / options.run
    record = json.loads((folder / "run.json").read_text())
    calls = [json.loads(line) for line in (folder / "calls.jsonl").read_text().splitlines()]
    head = f"{'at':12} {'model':18} {'source':22} {'effort':7}" + "".join(f"{k:>9}" for k in measure.TOKENS) + f"{'USD':>10}"
    for proc in measure.processes(folder):
        mine = [c for c in calls if c["proc"] == proc["proc"]]
        print(f"\n{proc['kind']}{'' if proc['ship'] is None else ' ' + str(proc['ship'])}  {proc['proc']}  results {proc['results']}, "
              f"daemon commands {proc['switches']}, compactions {proc['compactions']}\n{head}")
        for c in mine:
            print(f"{str(c.get('at'))[11:23]:12} {c['model'][:18]:18} {str(c.get('source'))[:22]:22} {str(c.get('effort')):7}"
                  + "".join(f"{int(c[k]):9}" for k in measure.TOKENS) + f"{c['usd']:10.5f}")
        t = measure.total(mine)
        print(f"{'sum':62}" + "".join(f"{t[k]:9}" for k in measure.TOKENS) + f"{t['usd']:10.5f}")
        print("printed by the process itself: " + (json.dumps({m: [u.get(k) for k in ('inputTokens', 'cacheCreationInputTokens', 'cacheReadInputTokens', 'outputTokens', 'costUSD')]
                                                              for m, u in proc["own"].items()}) if proc["own"] else "nothing")
              + ("  DIFFERS: " + "; ".join(measure.reconcile(proc, mine)) if measure.reconcile(proc, mine) else ""))
    print(f"\ntask {record['total']}\nprobe {record['probe']}\nby Claude Code's own price list {record['claude_usd']} USD")
    return 0


def cases(_) -> int:
    for key, case in fixture.cases().items():
        print(f"{key}  {case['title']}: {len(case['turns'])} turn(s), at most {case['max_minutes']} min and {case['max_usd']} USD")
    return 0


def main() -> int:
    top = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = top.add_subparsers(dest="command", required=True)
    commands.add_parser("build").set_defaults(call=lambda o: print(build(o)) or 0)
    commands.add_parser("cases").set_defaults(call=cases)
    spending = argparse.ArgumentParser(add_help=False)
    spending.add_argument("--model", default=PIN["model"])
    spending.add_argument("--effort", default=PIN["effort"])
    spending.add_argument("--minutes", type=float, help="time limit instead of the case's")
    spending.add_argument("--usd", type=float, help="spend limit instead of the case's")
    spending.add_argument("--claude", help="another claude to run (the tests' fake one)")
    spending.add_argument("--quiet", type=float, default=QUIET)
    p = commands.add_parser("run", parents=[spending])
    p.add_argument("case", choices=list(fixture.cases()))
    p.add_argument("side", choices=["A", "B"])
    p.add_argument("--auto", action="store_true", help="leave model and effort to Admiralty (side B-auto)")
    p.set_defaults(call=run)
    p = commands.add_parser("suite", parents=[spending])
    p.add_argument("--cases", required=True)
    p.add_argument("--sides", default="A,B", help="A, B, B-auto")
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
