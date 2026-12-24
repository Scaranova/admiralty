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
        key = (proc, call.get("session"), call.get("sequence"), call.get("request"), event)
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
    calls = []
    for line in (folder / "calls.jsonl").read_text().splitlines():
        try:
            calls.append(json.loads(line))
        except ValueError:
            continue        # cut short by a kill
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


# The words of the shell, the usual commands and Python for a file they may not write, each at the start of a line:
# `bash: line 3: /etc/x: Permission denied`, `cp: cannot create regular file '/etc/x': Permission denied`,
# `PermissionError: [Errno 13] Permission denied: '/etc/x'`. A file that may not be read looks the same in some of them.
REFUSED = re.compile(r"^(?:(?:\S*bash: line \d+|(?:\S*/)?(?:cp|dd|install|ln|mkdir|mktemp|mv|rm|rmdir|sed|tee|touch)): .{1,300}: Permission denied"
                     r"|PermissionError: \[Errno 13\] )", re.M)


def _text(content) -> str:
    return content if isinstance(content, str) else "\n".join(c.get("text", "") for c in content or [] if isinstance(c, dict))


def refused_writes(procs: list[dict]) -> int:
    """Commands in which the shell, a usual command or Python was refused a file."""
    return sum(p["refused"] for p in procs)


def agent_turns(procs: list[dict]) -> int:
    """Turns of the ships and sessions, without the helpers: the process that names the operation prints a result too."""
    return sum(max(0, p["results"] - p["switches"]) for p in procs if p["kind"] not in ("probe", "name"))


def named_in_tmp(folder: Path) -> set[str]:
    """The names directly below /tmp that the calls of a run's sessions mention."""
    return {name for log in (folder / "procs").glob("*/stdout.log") for _, event in _log(log) if event.get("type") == "assistant"
            for part in event["message"]["content"] if part.get("type") == "tool_use"
            for name in re.findall(r"(?<![\w.])/tmp/([\w.+@-]+)", json.dumps(part["input"], ensure_ascii=False))}


def processes(folder: Path) -> list[dict]:
    """Every claude process of the run, with what it was told and what it says about itself."""
    found = []
    for meta in sorted((folder / "procs").glob("*/meta.json")):
        proc = json.loads(meta.read_text())
        proc["results"], proc["own"], proc["compactions"], proc["commands"], proc["texts"] = 0, {}, 0, set(), []
        proc["own_at"], proc["session"], proc["refused"] = 0.0, None, 0
        proc["turns"] = [{"at": at, "text": "\n".join(c.get("text", "") for c in event["message"]["content"] if isinstance(c, dict))}
                         for at, event in _log(meta.parent / "stdin.log") if event.get("type") == "user"]
        for at, event in _log(meta.parent / "stdout.log"):
            proc["session"] = event.get("session_id") or proc["session"]
            if event.get("type") == "assistant":
                for part in event["message"]["content"]:
                    if part.get("type") == "tool_use" and part["name"] == "Bash":
                        proc["commands"].add(part["id"])
                    elif part.get("type") == "text" and not event.get("parent_tool_use_id"):
                        proc["texts"].append((at, part["text"].strip()))
            elif event.get("type") == "user" and isinstance(parts := event["message"]["content"], list):
                proc["refused"] += sum(bool(REFUSED.search(_text(p.get("content")))) for p in parts if p.get("type") == "tool_result")
            if event.get("type") == "result":
                proc["results"] += 1
                if event.get("modelUsage"):
                    proc["own"], proc["own_at"] = event["modelUsage"], at       # a running total: the last one holds
            elif event.get("subtype") == "compact_boundary":
                proc["compactions"] += 1
        found.append(proc)
    return found


# What a turn was for, read from the message that started it, in the wording of either build.
BATCH = re.compile(r"\d+ messages reached you during your last turn\.")
# The daemon may put the channel's latest lines before a message; they quote others.
QUOTING = re.compile(r"^(\d+\. )?(\[[^\]\n]*\] )?\(For information, no order to you:\n")
_FROM = r"^(\d+\. )?(\[[^\]\n]*\] )?"
# The summary of a request is the start of its command, which can have several lines.
REQUEST = re.compile(_FROM + r"Permission request \d+ from @[^\n:]*: .{0,2000}?\n(Why it is asked: .{0,2000}?\n)?Tool: [^\n]*\nInput: ", re.S)
REMINDER = re.compile(_FROM + r"Still waiting for your verdict: \d")
GRANT = re.compile(_FROM + r"Report: with the grant of your permission request \d+: ")
COMMAND = re.compile(r"/(model|effort) \S+$|/compact\b")


def _parts(text: str) -> list[str]:
    return re.split(r"\n\n(?=\d+\. \[)", text)[1:] if BATCH.match(text) else [text]


def _is(part: str, *wanted) -> bool:
    # Where the quoted lines end is not marked: the message begins after one of the closing brackets. The sender's name
    # stands before the quoted lines, so what begins with a name there is one more of them.
    starts = [m.end() for m in re.finditer(r"\)\n(?!\[)", part)] if QUOTING.match(part) else [0]
    return any(w.match(part[at:]) for at in starts for w in wanted)


def _known(part: str) -> str:
    if _is(part, REQUEST, REMINDER, GRANT):
        return "supervision"
    return "review" if "STEP REVIEW of @" in part else ""


def name_purposes(procs: list[dict]) -> None:
    """Gives each turn of the ships its purpose. By what the turn was for, not by who had it: a flagship plans in one
    turn and answers a permission in the next.
      supervision  permission requests to answer, reminders of them and the notes that come with a grant, and nothing else
      echo         the closing words of such a turn, coming back to the asker as a report
      review       a step review
      compaction   /compact
      work         everything else
      mixed        messages of several of these in one turn: cannot be divided, so shown as such
    """
    closing = set()
    for proc in procs:
        for turn, after in zip(proc["turns"], [*proc["turns"][1:], None]):
            turn["parts"] = [_known(p) for p in _parts(turn["text"])]
            if any(_is(p, REQUEST, REMINDER) for p in _parts(turn["text"])):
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


MATCHED, DIFFERS, UNCHECKED = "matched", "differs", "cannot be checked"


def _ended(call: dict) -> float:
    return datetime.fromisoformat(call["at"].replace("Z", "+00:00")).timestamp() if call.get("at") else 0.0


def is_model_test(call: dict) -> bool:
    """The test call Claude Code may send to a model it is switched to by `/model`. It is billed, but claude leaves it out of
    the total it prints. Seen with 2.1.357: always 35 tokens in, 1 out, no cache."""
    return call["input"] == 35 and call["output"] == 1 and not any(call[k] for k in ("read", "write"))


def reconcile(proc: dict, calls: list[dict], earlier: list[tuple[dict, list[dict]]] = ()) -> tuple[str, list[str]]:
    """The calls we received for a process against the total it printed itself: the state, and why it is not `matched`.
    `earlier`: the processes that had the same session before, with their calls. A resumed session goes on from their total."""
    if not proc["own"]:
        if proc["kind"] == "name":
            return UNCHECKED, ["prints no total"]
        return UNCHECKED, ["ended without a total" if calls else "no call and no total"]
    kinds = (("input", "inputTokens"), ("output", "outputTokens"), ("read", "cacheReadInputTokens"), ("write", "cacheCreationInputTokens"))

    def against(some: list[dict]) -> list[str]:
        ours, theirs = (defaultdict(lambda: defaultdict(float)) for _ in range(2))
        for call in some:
            for k, _ in kinds:
                ours[call["model"].split("[")[0]][k] += call[k]
        for model, use in proc["own"].items():
            for k, name in kinds:
                theirs[model.split("[")[0]][k] += use.get(name, 0)
        return [f"{model} {k}: {int(ours[model][k])} received, {int(theirs[model][k])} printed"
                for model in sorted(set(ours) | set(theirs)) for k, _ in kinds if ours[model][k] != theirs[model][k]]

    carried = [c for _, some in earlier for c in some]
    found = against(carried + calls)
    if not found or (carried and not against(calls)):
        return MATCHED, []
    # Calls after the last total, of a turn that was cut: nothing to hold them against. The rest must still agree.
    covered = [c for c in calls if _ended(c) <= proc["own_at"] + 0.002]
    if (late := len(calls) - len(covered)) and (not against(carried + covered) or (carried and not against(covered))):
        return UNCHECKED, [f"{late} calls after the last total"]
    if any(p["end"] is None or not p["own"] or any(_ended(c) > p["own_at"] + 0.002 for c in some) for p, some in earlier):
        return UNCHECKED, ["goes on from a session that was cut", *found]
    # No more of them than changes of model, and nothing else may differ.
    rest = [c for c in calls if not is_model_test(c)]
    switches = sum(t["text"].startswith("/model ") for t in proc.get("turns", []))
    if 0 < len(calls) - len(rest) <= switches and (not against(carried + rest) or (carried and not against(rest))):
        return MATCHED, []
    return DIFFERS, found


def reconciled(procs: list[dict], calls: list[dict]) -> dict[str, tuple[str, list[str]]]:
    mine = {p["proc"]: [c for c in calls if c["proc"] == p["proc"]] for p in procs}
    out = {}
    for p in procs:
        before = [q for q in procs if p.get("session") and q["session"] == p["session"] and q["start"] < p["start"]]
        out[p["proc"]] = reconcile(p, mine[p["proc"]], [(q, mine[q["proc"]]) for q in before])
    return out


def first_calls(procs: list[dict], calls: list[dict]) -> list[dict]:
    """The first call of each process: what it reads from the cache was put there by somebody else, an earlier process of
    the run, an earlier run or another session of the account."""
    out = []
    for p in sorted(procs, key=lambda p: p["start"]):
        mine = [c for c in calls if c["proc"] == p["proc"]]
        if mine:
            call = min(mine, key=lambda c: (_ended(c), c.get("sequence", 0)))
            out.append({"kind": p["kind"], "ship": p["ship"], "resumed": "--resume" in p["args"], "model": call["model"], "read": int(call["read"]),
                        "write": int(call["write_5m"] + call["write_1h"]), "input": int(call["input"])})
    return out


def summary(folder: Path, calls: list[dict], plan: dict) -> dict:
    procs = processes(folder)
    name_purposes(procs)
    known = {p["proc"]: p for p in procs}
    kinds = {p["proc"]: p["kind"] for p in procs}
    task = [c for c in calls if kinds.get(c["proc"]) != "probe"]
    states = reconciled(procs, calls)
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
        "agent_turns": agent_turns(procs),
        "refused_writes": refused_writes(procs),
        "compactions": sum(p["compactions"] for p in procs),
        "claude_usd": round(sum(c.get("claude_usd", 0) for c in task), 6),
        "unsplit_calls": sum(bool(c.get("unsplit")) for c in task),
        "differences": {name: why for name, (state, why) in states.items() if state == DIFFERS},
        "unchecked": {name: [known[name]["kind"], *why] for name, (state, why) in states.items() if state == UNCHECKED},
        "model_tests": sum(is_model_test(c) for c in task),
        "matched": sum(state == MATCHED for state, _ in states.values()),
        "first_calls": first_calls([p for p in procs if p["kind"] != "probe"], calls),
        "processes_without_calls": silent,
        "efforts": sorted({f"{kinds.get(c['proc'], '?')}: {c['model']} {c.get('effort')}" for c in task}),
    }
