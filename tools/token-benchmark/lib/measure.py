"""Counting. The source is Claude Code's own telemetry: one `api_request` event per API call, whoever made it
(a turn, a subagent, a compaction, a helper), with its request id and its cache writes split by lifetime."""

import json
import re
import threading
from collections import defaultdict
from datetime import datetime
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

PRICES = json.loads((Path(__file__).resolve().parent.parent / "prices.json").read_text())
TOKENS = ("input", "write_5m", "write_1h", "read", "output")
# Kept from an event. The others name the account and the person: never written.
FIELDS = {"model": "model", "input_tokens": "input", "output_tokens": "output", "cache_read_tokens": "read",
          "cache_creation_tokens": "write", "cache_creation_5m_tokens": "write_5m", "cache_creation_1h_tokens": "write_1h",
          "cost_usd": "claude_usd", "duration_ms": "ms", "request_id": "request", "query_source": "source", "effort": "effort",
          "speed": "speed", "event.timestamp": "at", "session.id": "session", "event.sequence": "sequence"}
NUMBERS = {"input", "output", "read", "write", "write_5m", "write_1h", "claude_usd", "ms", "sequence"}


def price(call: dict) -> float:
    """API-equivalent dollars of one call, at the list prices of prices.json. KeyError: the model has no price."""
    model = PRICES["models"].get(call["model"].split("[")[0])
    if model is None:
        raise KeyError(f"no price for {call['model']}: add it to prices.json")
    prompt = sum(call[k] for k in TOKENS if k != "output")
    rates = model["over"] if "over" in model and prompt > model["over"]["prompt"] else model
    return sum(call[k] * rates[k] for k in TOKENS) / 1e6


class Collector:
    """A local OTLP/HTTP receiver, one per run."""

    def __init__(self, folder: Path):
        self.calls: list[dict] = []
        self.errors: list[dict] = []
        self.trouble: list[str] = []        # what makes the figures of this run unusable
        self.seen: set = set()
        self.lock = threading.Lock()
        self.file = open(folder / "calls.jsonl", "a", encoding="utf-8")
        collector = self

        class Handler(BaseHTTPRequestHandler):
            def do_POST(self):
                body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
                if self.path == "/v1/logs":
                    try:
                        collector.take(json.loads(body))
                    except Exception as error:      # never lose an event in silence
                        collector.trouble.append(f"an event could not be read: {error!r}")
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", "2")
                self.end_headers()
                self.wfile.write(b"{}")

            def log_message(self, *_):
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def take(self, body: dict) -> None:
        for resource in body.get("resourceLogs", []):
            tags = {a["key"]: next(iter(a["value"].values()), None) for a in resource.get("resource", {}).get("attributes", [])}
            for scope in resource.get("scopeLogs", []):
                for record in scope.get("logRecords", []):
                    values = {a["key"]: next(iter(a["value"].values()), None) for a in record.get("attributes", [])}
                    if values.get("event.name") in ("api_request", "api_error"):
                        self.keep(values["event.name"], str(tags.get("tb.proc", "")), values)

    def keep(self, event: str, proc: str, values: dict) -> None:
        call = {"proc": proc}
        for key, name in FIELDS.items():
            if key in values:
                call[name] = float(values[key]) if name in NUMBERS else values[key]
        # An export that is sent again carries the same events.
        key = (proc, call.get("session"), call.get("sequence"), event)
        with self.lock:
            if key in self.seen:
                return
            self.seen.add(key)
            if event == "api_error":
                self.errors.append({"proc": proc, "at": call.get("at"), "model": call.get("model"), "status": str(values.get("status_code", ""))})
                return
            for name in ("input", "output", "read", "write"):
                call.setdefault(name, 0.0)
            # Without the split, a write would be priced by guess: marked, and priced at the dearer rate.
            if "write_5m" not in call or "write_1h" not in call:
                call["unsplit"] = call["write"] > 0
                call["write_5m"], call["write_1h"] = 0.0, call["write"]
            # Kept first, priced after: a call without a price is still a call.
            self.file.write(json.dumps(call) + "\n")
            self.file.flush()
            self.calls.append(call)
            try:
                call["usd"] = price(call)
            except KeyError as error:
                call["usd"] = 0.0
                self.trouble.append(error.args[0])

    def usd(self) -> float:
        with self.lock:
            return sum(c["usd"] for c in self.calls)

    def close(self) -> None:
        self.server.shutdown()
        self.server.server_close()
        self.file.close()


def load(folder: Path) -> list[dict]:
    """The calls of a past run, priced again."""
    calls = [json.loads(line) for line in (folder / "calls.jsonl").read_text().splitlines()]
    for call in calls:
        try:
            call["usd"] = price(call)
        except KeyError:
            call["usd"] = 0.0
    return calls


LIMIT = re.compile(r"hit your [\w' ]*limit|usage limit reached", re.I)


def limit_in(event: dict) -> str:
    """What an event of claude's output says about a plan or rate limit that was reached, "" when it says nothing of it."""
    kind = event.get("type")
    if kind == "rate_limit_event":
        info = event.get("rate_limit_info") or {}
        # Also when the work goes on as paid extra usage: not what was planned.
        return f"{info.get('rateLimitType') or 'plan'} limit reached" if info.get("status") == "rejected" else ""
    if kind == "assistant" and event.get("error") == "rate_limit":
        return "a request was refused: rate limit"
    if kind == "result" and event.get("is_error") and (event.get("api_error_status") == 429 or LIMIT.search(str(event.get("result")))):
        return str(event.get("result") or "rate limit")[:200]
    return ""


class Limits:
    """Watches the output of a run's processes for a limit, reading only what is new."""

    def __init__(self, folder: Path):
        self.folder, self.read = folder, defaultdict(int)

    def look(self) -> str:
        for path in (self.folder / "procs").glob("*/stdout.log"):
            with open(path, "rb") as log:
                log.seek(self.read[path])
                new = log.read()
            new = new[:new.rfind(b"\n") + 1]        # a line still being written is for the next look
            self.read[path] += len(new)
            for raw in new.splitlines():
                if b"limit" in raw or b"429" in raw:
                    event = json.loads(raw)["line"]
                    if isinstance(event, dict) and (found := limit_in(event)):
                        return found
        return ""


def total(calls: list[dict]) -> dict:
    out = {k: int(sum(c[k] for c in calls)) for k in TOKENS}
    return out | {"calls": len(calls), "usd": round(sum(c["usd"] for c in calls), 6)}


def _log(path: Path):
    """(time, event) of a log of the shim."""
    for raw in path.read_bytes().splitlines() if path.exists() else []:
        try:
            entry = json.loads(raw)
        except ValueError:
            continue        # cut short by a kill
        if isinstance(entry["line"], dict):
            yield entry["at"], entry["line"]


def processes(folder: Path) -> list[dict]:
    """Every claude process of the run, with what it was told and what it says about itself."""
    found = []
    for meta in sorted((folder / "procs").glob("*/meta.json")):
        proc = json.loads(meta.read_text())
        proc["results"], proc["own"], proc["compactions"], proc["commands"], proc["texts"] = 0, {}, 0, set(), []
        proc["turns"] = [{"at": at, "text": "\n".join(c.get("text", "") for c in event["message"]["content"] if isinstance(c, dict))}
                         for at, event in _log(meta.parent / "stdin.log") if event.get("type") == "user"]
        for at, event in _log(meta.parent / "stdout.log"):
            if event.get("type") == "assistant":
                for part in event["message"]["content"]:
                    if part.get("type") == "tool_use" and part["name"] == "Bash":
                        proc["commands"].add(part["id"])
                    elif part.get("type") == "text" and not event.get("parent_tool_use_id"):
                        proc["texts"].append((at, part["text"].strip()))
            if event.get("type") == "result":
                proc["results"] += 1
                proc["own"] = event.get("modelUsage") or proc["own"]     # a running total: the last one holds
            elif event.get("subtype") == "compact_boundary":
                proc["compactions"] += 1
        found.append(proc)
    return found


# What a turn was for, read from the message that started it; the wording is the same in both builds.
BATCH = re.compile(r"\d+ messages reached you during your last turn\.")
REQUEST = re.compile(r"(^|\] )Permission request \d+ from @[^\n]*\n(Why it is asked: [^\n]*\n)?Tool: ", re.M)
COMMAND = re.compile(r"/(model|effort) \S+$|/compact\b")


def _parts(text: str) -> list[str]:
    return re.split(r"\n\n(?=\d+\. \[)", text)[1:] if BATCH.match(text) else [text]


def name_purposes(procs: list[dict]) -> None:
    """Gives each turn of the ships its purpose. By what the turn was for, not by who had it: a flagship plans in one
    turn and answers a permission in the next.
      supervision  permission requests to answer, and nothing else
      echo         the closing words of such a turn, coming back to the asker as a report
      review       a step review
      compaction   /compact
      work         everything else
      mixed        messages of several of these in one turn: cannot be divided, so shown as such
    """
    closing = set()
    for proc in procs:
        for turn, after in zip(proc["turns"], [*proc["turns"][1:], None]):
            turn["parts"] = ["supervision" if REQUEST.search(p) else "review" if "STEP REVIEW of @" in p else "" for p in _parts(turn["text"])]
            if "supervision" in turn["parts"]:
                said = [t for at, t in proc["texts"] if at >= turn["at"] and (after is None or at < after["at"])]
                closing.update(t[:80] for t in said[-1:])
    for proc in procs:
        for turn in proc["turns"]:
            for n, text in enumerate(_parts(turn["text"])):
                if not turn["parts"][n]:
                    report = text.rpartition("] Report: ")[2][:80] if "] Report: " in text else None
                    echo = report and any(report.startswith(c) or c.startswith(report) for c in closing if c)
                    turn["parts"][n] = "echo" if echo else "work"
            kinds = set(turn["parts"])
            turn["command"] = bool(COMMAND.match(turn["text"]))
            turn["purpose"] = "compaction" if turn["text"].startswith("/compact") else kinds.pop() if len(kinds) == 1 else "mixed"


def purpose(call: dict, proc: dict | None) -> str:
    """The turn a call belongs to is the last one started before it: a call is stamped when it ends, within its turn.
    A subagent in the background counts for the turn during which it answers."""
    if proc is None:
        return "unknown process"
    if proc["kind"] in ("one-shot", "name", "probe", "other"):
        return {"one-shot": "review"}.get(proc["kind"], proc["kind"])
    if "compact" in str(call.get("source")):
        return "compaction"
    at = datetime.fromisoformat(call["at"].replace("Z", "+00:00")).timestamp()
    before = [t for t in proc["turns"] if t["at"] <= at + 0.002]
    return before[-1]["purpose"] if before else "work"


def unplanned(call: dict, kind: str | None, plan: dict) -> bool:
    """Whether a call used a model outside the plan. The plan: the pinned model, or with a free choice the IDs of the
    table. Beside a pin, two kinds of helper may use the table's Haiku: the process that names the operation (and the
    usage probe), and the small calls Claude Code makes for itself, which are neither a conversation's (sdk), nor a
    subagent's (agent:...), nor a compaction."""
    model = call["model"].split("[")[0]
    if not plan["pin"]:
        return model not in plan["models"].values()
    if model == plan["pin"]["model"]:
        return False
    own = kind in ("ship", "session", "one-shot") and str(call.get("source")).startswith(("sdk", "repl", "agent", "compact", "None"))
    return own or model != plan["models"]["haiku"]


def reconcile(proc: dict, calls: list[dict]) -> list[str]:
    """Differences between the calls we received for a process and the total it printed itself."""
    if not proc["own"]:
        return []       # plain-text helpers print none; a killed process may not have had the time
    ours = defaultdict(lambda: defaultdict(float))
    for call in calls:
        for k in ("input", "output", "read", "write"):
            ours[call["model"].split("[")[0]][k] += call[k]
    theirs = defaultdict(lambda: defaultdict(float))
    for model, use in proc["own"].items():
        for k, name in (("input", "inputTokens"), ("output", "outputTokens"), ("read", "cacheReadInputTokens"), ("write", "cacheCreationInputTokens")):
            theirs[model.split("[")[0]][k] += use.get(name, 0)
    return [f"{model} {k}: {int(ours[model][k])} received, {int(theirs[model][k])} printed"
            for model in sorted(set(ours) | set(theirs)) for k in ("input", "output", "read", "write") if ours[model][k] != theirs[model][k]]


def summary(folder: Path, calls: list[dict], plan: dict) -> dict:
    procs = processes(folder)
    name_purposes(procs)
    known = {p["proc"]: p for p in procs}
    kinds = {p["proc"]: p["kind"] for p in procs}
    task = [c for c in calls if kinds.get(c["proc"]) != "probe"]
    differences = {p["proc"]: d for p in procs if (d := reconcile(p, [c for c in calls if c["proc"] == p["proc"]]))}
    silent = [p["proc"] for p in procs if not any(c["proc"] == p["proc"] for c in calls)]
    by = lambda key: {k: total([c for c in task if key(c) == k]) for k in sorted({key(c) for c in task})}
    return {
        "total": total(task),
        "models": by(lambda c: c["model"]),
        "kinds": by(lambda c: kinds.get(c["proc"], "unknown process")),
        "purposes": by(lambda c: purpose(c, known.get(c["proc"]))),
        "unplanned": sorted({f"{c['model']} in {kinds.get(c['proc'])}, {c.get('source')}" for c in calls if unplanned(c, kinds.get(c["proc"]), plan)}),
        "shell_commands": sum(len(p["commands"]) for p in procs),
        "sources": by(lambda c: str(c.get("source"))),
        "probe": total([c for c in calls if kinds.get(c["proc"]) == "probe"]),
        "ships": len({p["ship"] for p in procs if p["ship"] is not None}),
        "processes": sum(p["kind"] != "probe" for p in procs),
        "agent_turns": sum(max(0, p["results"] - p["switches"]) for p in procs if p["kind"] != "probe"),
        "compactions": sum(p["compactions"] for p in procs),
        "claude_usd": round(sum(c.get("claude_usd", 0) for c in task), 6),
        "unsplit_calls": sum(bool(c.get("unsplit")) for c in task),
        "differences": differences,
        "processes_without_calls": silent,
        "efforts": sorted({f"{kinds.get(c['proc'], '?')}: {c['model']} {c.get('effort')}" for c in task}),
    }
