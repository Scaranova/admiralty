"""Counting. The source is Claude Code's own telemetry: one `api_request` event per API call, whoever made it
(a turn, a subagent, a compaction, a helper), with its request id and its cache writes split by lifetime."""

import json
import threading
from collections import defaultdict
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
    """API-equivalent dollars of one call, at the list prices of prices.json."""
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
        self.seen: set = set()
        self.lock = threading.Lock()
        self.file = open(folder / "calls.jsonl", "a", encoding="utf-8")
        collector = self

        class Handler(BaseHTTPRequestHandler):
            def do_POST(self):
                body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
                if self.path == "/v1/logs":
                    collector.take(json.loads(body))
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
                self.errors.append({"proc": proc, "at": call.get("at"), "model": call.get("model")})
                return
            for name in ("input", "output", "read", "write"):
                call.setdefault(name, 0.0)
            # Without the split, a write would be priced by guess: marked, and priced at the dearer rate.
            if "write_5m" not in call or "write_1h" not in call:
                call["unsplit"] = call["write"] > 0
                call["write_5m"], call["write_1h"] = 0.0, call["write"]
            call["usd"] = price(call)
            self.calls.append(call)
            self.file.write(json.dumps(call) + "\n")
            self.file.flush()

    def usd(self) -> float:
        with self.lock:
            return sum(c["usd"] for c in self.calls)

    def close(self) -> None:
        self.server.shutdown()
        self.server.server_close()
        self.file.close()


def total(calls: list[dict]) -> dict:
    out = {k: int(sum(c[k] for c in calls)) for k in TOKENS}
    return out | {"calls": len(calls), "usd": round(sum(c["usd"] for c in calls), 6)}


def processes(folder: Path) -> list[dict]:
    """Every claude process of the run, with what it says about itself."""
    found = []
    for meta in sorted((folder / "procs").glob("*/meta.json")):
        proc = json.loads(meta.read_text())
        proc["results"], proc["own"], proc["compactions"] = 0, {}, 0
        for line in (meta.parent / "stdout.log").read_bytes().splitlines() if (meta.parent / "stdout.log").exists() else []:
            try:
                event = json.loads(line)
            except ValueError:
                continue
            if not isinstance(event, dict):
                continue
            if event.get("type") == "result":
                proc["results"] += 1
                proc["own"] = event.get("modelUsage") or proc["own"]     # a running total: the last one holds
            elif event.get("subtype") == "compact_boundary":
                proc["compactions"] += 1
        found.append(proc)
    return found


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


def summary(folder: Path, calls: list[dict]) -> dict:
    procs = processes(folder)
    kinds = {p["proc"]: p["kind"] for p in procs}
    task = [c for c in calls if kinds.get(c["proc"]) != "probe"]
    differences = {p["proc"]: d for p in procs if (d := reconcile(p, [c for c in calls if c["proc"] == p["proc"]]))}
    silent = [p["proc"] for p in procs if not any(c["proc"] == p["proc"] for c in calls)]
    by = lambda key: {k: total([c for c in task if key(c) == k]) for k in sorted({key(c) for c in task})}
    return {
        "total": total(task),
        "models": by(lambda c: c["model"]),
        "kinds": by(lambda c: kinds.get(c["proc"], "unknown process")),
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
