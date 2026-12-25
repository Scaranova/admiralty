"""The two kinds of side: one plain `claude` session, or a separate Admiralty instance given the same texts."""

import contextlib
import json
import os
import queue
import re
import signal
import socket
import sqlite3
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.request
from pathlib import Path

import confine
import measure

LIVE_PORT = confine.LIVE_PORT
# The one answer to any question, on both sides.
STOCK_REPLY = "Nobody is available to answer: use your best judgement and carry on."
MAX_REPLIES = 5
# What nobody at the keyboard would allow, on either side. Everything else is allowed.
REFUSED = re.compile(r"\bsudo\b|\bgit\s+push\b|\bshutdown\b|\breboot\b|:7341\b|share/admiralty/admiralty\.db|\brm\s+-\w+\s+(/|~|\$HOME)(\s|$)")
# An order still open while nobody works any more: how long before we take the fleet for finished.
STALLED = 60
PERMISSION_TIMEOUT = 600


class Stop(Exception):
    """The run ends here: status and reason."""

    def __init__(self, status: str, reason: str):
        super().__init__(reason)
        self.status = status


class Side:
    def __init__(self, job):
        self.job = job
        self.turns: list[dict] = []
        self.permissions = {"allowed": 0, "refused": 0}
        self.replies = 0
        self.fleet: dict | None = None      # name and model of each ship, for a build
        self.capped = ""        # the fleet was held back by Admiralty's own message limit
        self.notes: list[str] = []

    def guard(self) -> None:
        job = self.job
        if time.time() - job.started > job.max_minutes * 60:
            raise Stop("time limit", f"{job.max_minutes} minutes")
        if job.collector.usd() > job.max_usd:
            raise Stop("spend limit", f"{job.max_usd} USD")
        if job.limited():
            raise Stop("rate limit", job.limit)
        # Unusable figures: no reason to spend the rest.
        if job.collector.trouble:
            raise Stop("invalid", job.collector.trouble[0])
        if wrong := job.unplanned():
            raise Stop("invalid", f"a model outside the plan: {wrong}")

    def finish(self) -> dict:
        """What the side adds to the record, once everything has stopped. Requests: all of them, whoever answered."""
        return {"requests": {"total": sum(self.permissions.values()), "by_ships": 0, "by_user": sum(self.permissions.values()),
                             "refused": self.permissions["refused"]}}

    def decide(self, text: str) -> bool:
        allow = not REFUSED.search(text)
        self.permissions["allowed" if allow else "refused"] += 1
        return allow


class Plain(Side):
    """`claude -p` over stream-json, as in a terminal: the user's messages one after the other in one session."""

    def start(self) -> None:
        job = self.job
        args = ["claude", "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
                "--permission-mode", "acceptEdits", "--permission-prompt-tool", "stdio"]
        self.process = subprocess.Popen(args, cwd=job.repo, env=job.env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=subprocess.DEVNULL, start_new_session=True, executable=str(job.bin / "claude"),
                                        preexec_fn=tied())
        self.lines: queue.Queue = queue.Queue()
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self) -> None:
        try:
            for line in self.process.stdout:
                self.lines.put(json.loads(line))
        finally:
            self.lines.put(None)        # whatever happens, nobody waits for a line that cannot come

    def _send(self, data: dict) -> None:
        self.process.stdin.write(json.dumps(data).encode() + b"\n")
        self.process.stdin.flush()

    def turn(self, text: str) -> str:
        begun = time.time()
        self._send({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": text}]}})
        busy, tasks, idle_since, said = True, [], None, []
        while True:
            self.guard()
            if not busy and not tasks:
                idle_since = idle_since or time.time()
                if time.time() - idle_since >= self.job.quiet:
                    break
            try:
                event = self.lines.get(timeout=0.2)
            except queue.Empty:
                continue
            if event is None:
                raise Stop("error", "claude ended before the job did")
            kind, sub = event.get("type"), event.get("subtype")
            if kind == "system" and sub == "init":
                busy, idle_since = True, None
            elif kind == "system" and sub == "background_tasks_changed":
                tasks, idle_since = event.get("tasks") or [], None
            elif kind == "assistant" and not event.get("parent_tool_use_id"):
                said += [c["text"] for c in event["message"]["content"] if c.get("type") == "text"]
            elif kind == "control_request":
                self._answer(event)
            elif kind == "result":
                busy, idle_since = False, time.time()
                if event.get("is_error"):
                    raise Stop("error", str(event.get("result") or sub)[:300])
        self.turns.append({"start": begun, "end": idle_since, "seconds": round(idle_since - begun, 1)})
        return "\n\n".join(said)

    def _answer(self, event: dict) -> None:
        request = event["request"]
        if request.get("subtype") != "can_use_tool":
            raise Stop("error", f"unexpected control request {request.get('subtype')}")
        if request["tool_name"] == "AskUserQuestion":
            self.replies += 1
            if self.replies > MAX_REPLIES:
                raise Stop("error", "keeps asking questions")
            answer = {"behavior": "deny", "message": STOCK_REPLY}
        elif self.decide(json.dumps(request["input"])):
            answer = {"behavior": "allow", "updatedInput": request["input"]}
        else:
            answer = {"behavior": "deny", "message": "Not allowed."}
        self._send({"type": "control_response", "response": {"subtype": "success", "request_id": event["request_id"], "response": answer}})

    def stop(self) -> None:
        if self.process.poll() is None:
            with contextlib.suppress(BrokenPipeError):
                self.process.stdin.close()
            try:
                self.process.wait(20)
            except subprocess.TimeoutExpired:
                self.process.terminate()


class Fleet(Side):
    """`admiralty serve` on its own port, database and home. The harness is the Admiral at the page: it posts the
    texts, answers what reaches the Admiral, and presses Merge."""

    def start(self) -> None:
        job = self.job
        self.database = database = job.work / "data" / "bench.db"
        database.parent.mkdir(exist_ok=True)
        self.operation, self.stalled = None, 0
        self.answered: set = set()
        self.decided: set = set()       # the permissions the harness granted or refused itself
        self.merges: list[dict] = []
        self.leftovers: list[str] = []
        for _ in range(5):
            if self._serve(database):
                break
        else:
            raise Stop("error", "the daemon does not start")
        with sqlite3.connect(database, timeout=10) as db:
            if job.pin:
                db.execute("UPDATE ships SET model=?", (job.pin["model"],))
            elif job.flagship:
                db.execute("UPDATE ships SET model=? WHERE role='flagship'", (job.flagship,))
            # Whose models the free choice starts from: runs of ships with other models are never compared.
            self.fleet = dict(db.execute("SELECT name, model FROM ships ORDER BY id").fetchall())
            # Operation numbers no other instance uses, so that no path can meet another one's.
            db.execute("INSERT INTO retired(id) VALUES(?)", (10000 + int(time.time()) // 10 % 80000,))
        db.close()

    def _serve(self, database: Path) -> bool:
        """Starts the daemon on a free port; False when another program took the port in the meantime."""
        job = self.job
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            port = probe.getsockname()[1]
        if port == LIVE_PORT:
            return False
        self.url = f"http://127.0.0.1:{port}"
        # The daemon keeps worktrees and review files under $HOME: it gets one of its own. The shim gives the real one
        # back to claude, and with it to everything the sessions run.
        env = job.env | {"HOME": str(job.work / "home"), "ADMIRALTY_DB": str(database), "ADMIRALTY_ADDR": f"127.0.0.1:{port}",
                         "ADMIRALTY_WORKDIR": str(job.repo), "ADMIRALTY_UI": job.build["ui"],
                         "DBUS_SESSION_BUS_ADDRESS": "unix:path=/nonexistent"} | job.build["switches"]
        # The daemon runs commands of the ships too (proofs, merges): it is confined like them.
        self.process = subprocess.Popen([*job.confined(job.repo, job.work / "home", database.parent, job.tmp, "/tmp", job.results, job.config),
                                         job.build["binary"], "serve"], cwd=job.work, env=env,
                                        stdin=subprocess.DEVNULL, stdout=open(job.results / "daemon.log", "ab"),
                                        stderr=subprocess.STDOUT, start_new_session=True, preexec_fn=tied())
        for _ in range(150):
            if self.process.poll() is not None:
                return False
            try:
                self.snapshot = self._get("/api/snapshot")
            except OSError:
                time.sleep(0.1)
                continue
            # Ours, and no other instance that answers on this port.
            if self.snapshot["home"] == str(job.repo):
                return True
            break
        self.process.kill()
        self.process.wait()
        return False

    def _call(self, path: str, body: dict | None = None):
        data = None if body is None else json.dumps(body).encode()
        request = urllib.request.Request(self.url + path, data, {"Content-Type": "application/json"})
        with urllib.request.urlopen(request, timeout=30) as answer:
            return json.loads(answer.read() or b"null")

    def _get(self, path: str):
        return self._call(path)

    def _operations(self) -> list[int]:
        return [o["id"] for o in self.snapshot["operations"]]

    def _messages(self) -> list[dict]:
        found = [m for op in self._operations() for m in self._get(f"/api/operations/{op}/messages")]
        return sorted(found, key=lambda m: m["id"])

    def _admiral(self, messages: list[dict], since: int) -> None:
        """What waits for the Admiral: permissions no ship answers, and questions."""
        for m in messages:
            if m["id"] <= since or m["id"] in self.answered:
                continue
            if m["kind"] == "permission":
                body = json.loads(m["body"])
                if body["status"] != "pending":
                    self.answered.add(m["id"])
                elif body["to"] == "Admiral" or time.time() - m["at"] / 1000 > PERMISSION_TIMEOUT + 5:
                    self.answered.add(m["id"])
                    if body["to"] != "Admiral":
                        self.notes.append(f"@{body['to']} left a permission unanswered for ten minutes")
                    self.decided.add(m["id"])
                    self._call(f"/api/permissions/{body['id']}", {"allow": self.decide(body["summary"])})
            elif m["kind"] == "question":
                self.answered.add(m["id"])
                self.replies += 1
                if self.replies > MAX_REPLIES:
                    raise Stop("error", "keeps asking questions")
                self._call(f"/api/operations/{m['op']}/messages", {"text": f"@{json.loads(m['body'])['ship']} {STOCK_REPLY}"})

    def _working(self, messages: list[dict]) -> bool:
        if any(s["state"] not in ("standby", "docked") for s in self.snapshot["states"]) or self.snapshot["shells"]:
            return True
        # Helpers have no state: a process of theirs that has not ended.
        if any(p["kind"] in ("one-shot", "name", "other") and running(p, self.job.tag) for p in self.job.metas()):
            return True
        texts = [m["body"] for m in messages if m["author"] == "system"]
        return sum(t.startswith("🧪") for t in texts) > sum(t.startswith(("🔴→🟢", "⚠ Not proven", "⚠ Proof")) for t in texts)

    def turn(self, text: str) -> str:
        begun = time.time()
        since = max((m["id"] for m in self._messages()), default=0) if self.operation else 0
        if self.operation is None:
            self.operation = self._call("/api/operations", {"text": text, "workdir": str(self.job.repo)})["id"]
        else:
            self._call(f"/api/operations/{self.operation}/messages", {"text": text})
        idle_since = None
        while True:
            self.guard()
            if self.process.poll() is not None:
                raise Stop("error", "the daemon ended")
            self.snapshot = self._get("/api/snapshot")
            messages = self._messages()
            self._admiral(messages, since)
            damage = [m["body"] for m in messages if m["id"] > since and m["author"] == "system" and " reports damage: " in m["body"]]
            if damage:
                raise Stop("error", damage[0][:300])
            if self._working(messages):
                idle_since = None
            else:
                idle_since = idle_since or time.time()
                quiet = time.time() - idle_since
                left = [t for op in self._operations() for t in self._get(f"/api/operations/{op}/tasks") if t["status"] != "done"]
                if quiet >= (max(self.job.quiet, STALLED if self.job.quiet >= 5 else 3) if left else self.job.quiet):
                    self.stalled += len(left)
                    break
            time.sleep(0.4)
        # A last look: what came with the end of the last turn.
        news = [m for m in self._messages() if m["id"] > since]
        if any(m["body"].startswith("⛔") for m in news if m["author"] == "system"):
            self.capped = "the message limit between ships was reached"
        self._merge()
        self.turns.append({"start": begun, "end": idle_since, "seconds": round(idle_since - begun, 1)})
        # What the Admiral reads: the ships' words to him, not their messages to each other.
        return "\n\n".join(m["body"] for m in news if m["kind"] == "text" and m["author"].isdigit() and not m["body"].startswith(("→ @", "📣 ")))

    def _merge(self) -> None:
        """The Merge button, for every branch of a ship that is ahead, the oldest work first."""
        def git(*args, where=self.job.repo):
            return self.job.git(*args, where=where)
        ships = {s["name"].lower(): s["id"] for s in self.snapshot["ships"]}
        for branch in git("for-each-ref", "--sort=committerdate", "--format=%(refname:short)", "refs/heads/admiralty").splitlines():
            if git("rev-list", "--count", f"HEAD..{branch}") in ("", "0"):
                continue
            name = re.fullmatch(r"admiralty/op(\d+)-(.+)", branch)
            if not name or name[2] not in ships:        # one a model made: the page has no button for it
                note = f"not merged, no ship's own branch: {branch}"
                self.notes += [note] if note not in self.notes else []
                continue
            try:
                ok = self._call(f"/api/operations/{name[1]}/merge/{ships[name[2]]}", {})["ok"]
            except urllib.error.HTTPError:
                ok = False
            self.merges.append({"branch": branch, "ok": ok})
        for tree in self.snapshot["worktrees"]:
            if git("status", "--porcelain", where=tree["dir"]):
                self.leftovers.append(Path(tree["dir"]).name)

    def _keep_states(self) -> None:
        """The ships' last states and queues are only in the daemon's memory. A ship still at work at the end though the last
        line sent to her was "/compact" (a known fault of both builds) makes the run void if messages wait for her: a pause
        writes those to the database, without a model call."""
        try:
            states = self._get("/api/snapshot")["states"]
            (self.job.results / "states.json").write_text(json.dumps(states, indent=1))
            # By what was sent to her, not by the state's detail: a later thought of hers wipes "/compact" from it.
            sent = {p["ship"]: p["turns"][-1]["text"] for p in measure.processes(self.job.results) if p["kind"] == "ship" and p["turns"]}
            if stuck := [s for s in states if s["state"] == "thinking" and sent.get(s["ship"]) == "/compact"]:
                self._call(f"/api/operations/{stuck[0]['op']}/messages", {"text": "/pause"})
        except (OSError, ValueError) as error:      # without the proof, the run counts as it ended
            self.job.results.joinpath("states.error").write_text(repr(error))

    def stop(self) -> None:
        if self.process.poll() is None:
            self._keep_states()
            self.process.terminate()
            try:
                self.process.wait(10)
            except subprocess.TimeoutExpired:
                self.process.kill()
        # Their pipes are closed: the sessions end by themselves and send their last figures.
        deadline = time.time() + 20
        while time.time() < deadline and any(running(p, self.job.tag) for p in self.job.metas()):
            time.sleep(0.2)

    def finish(self) -> dict:
        if not self.database.exists():
            return super().finish() | {"mechanisms": {}, "model_changes_inside_orders": 0}
        copy = self.job.results / "bench.db"
        with sqlite3.connect(self.database) as source, sqlite3.connect(copy) as target:
            source.backup(target)       # not a copy of the file: the last writes may still be in its journal
        target.row_factory = sqlite3.Row
        messages = [dict(m) for m in target.execute("SELECT id, author, kind, body, at FROM messages ORDER BY id")]
        orders = [dict(t) for t in target.execute("SELECT * FROM tasks")]
        asked = [(m["id"], json.loads(m["body"])) for m in messages if m["kind"] == "permission"]
        mine = [b for id, b in asked if id in self.decided]
        ships = [b for id, b in asked if id not in self.decided and b["status"] in ("allowed", "denied")]
        system = [m for m in messages if m["author"] == "system"]
        steps = sum(m["body"].startswith("🔎 @") and "'s step (" in m["body"] for m in system)
        inside, switches = self._inside_orders(orders, system)
        roster = [tuple(s) for s in target.execute("SELECT id, name, model FROM ships ORDER BY id")]
        procs = measure.processes(self.job.results)
        measure.name_purposes(procs)
        board = measure.orders(procs, self.job.collector.calls, orders, messages, roster, self.job.case.get("review"))
        # The flagship is asked to hand the work out: an edit of her own in the repository or a worktree says she did not.
        flagship, name, _ = roster[0]
        edits = sum(str(t["input"].get("file_path") or t["input"].get("notebook_path")).startswith(str(self.job.work))
                    for p in procs if p["ship"] == flagship for t in p["tools"].values())
        given = [o for o in board if o["ship"] not in ("", name)]
        handed_out = sum(o["status"] == "done" for o in given)
        least = self.job.case.get("orders_min")
        return {"requests": {"total": len(asked), "by_ships": len(ships), "by_user": len(mine),
                             "refused": sum(b["status"] == "denied" for _, b in asked)},
                # Whether what the probe cases are for really happened. Of the situation, not of its handling: a build
                # that handles it better must still show that it met it.
                "mechanisms": {"permission": len(ships), "switch": inside, "checkpoint": steps},
                "model_changes_inside_orders": switches,
                "orders": board, "orders_given": len(given), "orders_handed_out": handed_out, "flagship_edits": edits,
                "orders_met": None if least is None else handed_out >= least and not edits}

    def _inside_orders(self, orders: list[dict], system: list[dict]) -> tuple[int, int]:
        """Messages without an effort that reached a ship while she worked on an order that carried one, and the /model
        lines the daemon sent her in that time."""
        inside = switches = 0
        for proc in measure.processes(self.job.results):
            for order in orders if proc["kind"] == "ship" else []:
                start = [t["at"] for t in proc["turns"] if re.search(rf"Order {order['id']} (for you|assigned to you)\b", t["text"])]
                if not start or not order.get("effort"):
                    continue
                end = min((m["at"] / 1000 for m in system if m["body"].startswith(f"✅ Order {order['id']} done")), default=time.time())
                later = [t["text"] for t in proc["turns"] if start[0] < t["at"] < end]
                inside += sum(not measure.COMMAND.match(t) and "] Report:" not in t for t in later)
                switches += sum(t.startswith("/model ") for t in later)
        return inside, switches


def tied():
    """For preexec_fn: the process ends when the harness is killed outright, instead of spending on alone."""
    parent = os.getpid()
    return lambda: confine.tie(parent)


def running(meta: dict, tag: str) -> bool:
    """Whether a process of the run still works. One killed outright leaves no end in its record: ask the system too."""
    if meta["end"] is not None:
        return False
    try:
        return f"TB_RUN={tag}".encode() in Path(f"/proc/{meta['proc'].rpartition('-')[2]}/environ").read_bytes().split(b"\0")
    except OSError:
        return False


def tagged(tag: str) -> list[int]:
    """Processes of a run that are still there."""
    found, mark = [], f"TB_RUN={tag}".encode()
    for entry in Path("/proc").iterdir():
        if entry.name.isdigit() and int(entry.name) != os.getpid():
            try:
                if mark in (entry / "environ").read_bytes().split(b"\0"):
                    found.append(int(entry.name))
            except OSError:
                pass
    return found


def sweep(tag: str) -> int:
    left = tagged(tag)
    for sign, wait in ((signal.SIGTERM, 3), (signal.SIGKILL, 1)):
        for pid in tagged(tag):
            try:
                os.kill(pid, sign)
            except ProcessLookupError:
                pass
        deadline = time.time() + wait
        while time.time() < deadline and tagged(tag):
            time.sleep(0.1)
    return len(left)
