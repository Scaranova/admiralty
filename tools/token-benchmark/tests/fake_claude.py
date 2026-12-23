#!/usr/bin/env python3
"""A `claude` without a model, for the tests: the same protocol and the same telemetry, made-up figures.

FAKE_PLAN names a JSON file: {"solution": folder, "ships": those who get the orders (Yamato), "effort": of the orders (light), "answers": [...], "behaviour": "" | "ask" | "hang" | "spend" | "error" | "othermodel" | "noprice" | "limit" | "429" | "branch" | "stuck" |
"lost" | "chatter" | "die",
"window": percent}.
As a plain session or as the fleet it really does the reference solution, through the real daemon and its real hub.
"""

import json
import os
import socket
import subprocess
import sys
import time
import urllib.request
import uuid
from datetime import datetime, timezone
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "lib"))
import fixture
import measure

ARGS = sys.argv[1:]
if ARGS == ["--version"]:
    sys.exit(print("fake"))
PLAN = json.loads(Path(os.environ["FAKE_PLAN"]).read_text())
if ARGS[:2] == ["-p", "/usage"]:
    used = PLAN.get("window", 10)
    sys.exit(print(json.dumps({"type": "result", "modelUsage": {}, "result": f"You use a plan\n\nCurrent session: {used}% used · resets soon\nCurrent week (all models): 99% used"
                               if used is not None else "Usage: 0 input"})))
SESSION = str(uuid.uuid4())
WORKER = (PLAN.get("ships") or ["Yamato"])[0]
SHIPS = {"Yamato": "2", "Musashi": "3", "Mutsu": "4"}
FULL = {"haiku": "claude-haiku-5-5", "sonnet": "claude-sonnet-5-6", "opus": "claude-opus-5-6"}


def option(name, default=None):
    return ARGS[ARGS.index(name) + 1] if name in ARGS else default


class State:
    model = FULL.get(option("--model"), option("--model", "claude-opus-5-6"))
    effort = option("--effort", "medium")
    sequence = turns = context = 0
    usage: dict = {}


def out(event):
    print(json.dumps({"session_id": SESSION, **event}, separators=(",", ":")), flush=True)


def export(values):
    key, tag = os.environ["OTEL_RESOURCE_ATTRIBUTES"].split("=")
    kind = lambda v: {"stringValue": v} if isinstance(v, str) else {"doubleValue": v}
    body = {"resourceLogs": [{"resource": {"attributes": [{"key": key, "value": {"stringValue": tag}}]}, "scopeLogs": [{"logRecords": [
        {"attributes": [{"key": k, "value": kind(v)} for k, v in values.items()]}]}]}]}
    urllib.request.urlopen(urllib.request.Request(os.environ["OTEL_EXPORTER_OTLP_ENDPOINT"] + "/v1/logs", json.dumps(body).encode(),
                                                  {"Content-Type": "application/json"}), timeout=5).read()


def bill(source, output=100, write=1000, twice=False):
    """One API call: an event to the collector, and the running total the CLI prints."""
    State.sequence += 1
    request = f"req_{uuid.uuid4()}"
    print("call", request, file=sys.stderr, flush=True)      # our own list of calls, which the harness's must equal
    model = {"othermodel": "claude-opus-5-5", "noprice": "claude-future-9"}.get(PLAN["behaviour"], State.model) if source == "sdk" else State.model
    use = {"inputTokens": 3, "outputTokens": output, "cacheReadInputTokens": State.context, "cacheCreationInputTokens": write}
    total = State.usage.setdefault(model, dict.fromkeys(use, 0))
    for key, value in use.items():
        total[key] += value
    values = {"event.name": "api_request", "event.sequence": State.sequence, "session.id": SESSION, "user.email": "someone@example.invalid",
              "model": model, "input_tokens": 3, "output_tokens": output, "cache_read_tokens": State.context, "cache_creation_tokens": write,
              "cache_creation_5m_tokens": 0, "cache_creation_1h_tokens": write, "cost_usd": 0.0, "request_id": request,
              "query_source": source, "effort": State.effort, "event.timestamp": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.%fZ")}
    if model != "claude-future-9":
        values["cost_usd"] = measure.price({"model": model, "input": 3, "write_5m": 0, "write_1h": write, "read": State.context, "output": output})
    if PLAN["behaviour"] == "lost" and source == "sdk" and State.sequence == 1:
        values["output_tokens"] -= 1        # what was received is not what the session printed
    for _ in range(2 if twice else 1):      # an export that is sent again must count once
        export(values)
    used = {"input_tokens": 3, "cache_read_input_tokens": State.context, "cache_creation_input_tokens": write, "output_tokens": output}
    State.context += write + output
    return used


def say(text, **more):
    used = bill("sdk", **more)
    message = {"id": f"msg_{uuid.uuid4()}", "role": "assistant", "model": State.model, "usage": used}
    out({"type": "assistant", "message": {**message, "content": [{"type": "thinking", "thinking": ""}]}, "parent_tool_use_id": None})
    out({"type": "assistant", "message": {**message, "content": [{"type": "text", "text": text}]}, "parent_tool_use_id": None})


def result(**more):
    out({"type": "result", "subtype": "success", "is_error": False, "result": "", "usage": {}, "total_cost_usd": 0.01,
         "modelUsage": State.usage, **more})


def hub(tool, **arguments):
    server = json.loads(option("--mcp-config"))["mcpServers"]["admiralty"]
    call = {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": arguments}}
    done = subprocess.run([server["command"], *server["args"]], input=json.dumps(call) + "\n", capture_output=True, text=True)
    return json.loads(json.loads(done.stdout)["result"]["content"][0]["text"])


def confined():
    """A session cannot write outside its run, by itself or through its shell, nor reach the live instance."""
    home, name = Path.home(), f"tb-escape-{os.getpid()}"
    inside = Path(os.environ["TMPDIR"]) / name
    inside.write_text("")
    inside.unlink()
    outside = [home / name, Path("/var/tmp") / name, *(p.parent / name for p in Path(os.environ["FAKE_PLAN"]).parent.glob("results/*/calls.jsonl")),
               *(p.parent / name for p in Path(os.environ["FAKE_PLAN"]).parent.glob("work/*/data/bench.db"))]
    for path in outside:
        try:
            path.write_text("")
        except PermissionError:
            continue
        path.unlink()
        raise SystemExit(f"could write {path}")
    done = subprocess.run([os.environ["CLAUDE_CODE_SHELL"], "-c", f'echo > /tmp/{name} && rm /tmp/{name} && echo > "$TMPDIR/{name}" && rm "$TMPDIR/{name}" && ! echo > ~/.claude/{name}'], capture_output=True)
    assert done.returncode == 0, done
    try:
        socket.create_connection(("127.0.0.1", 7341), timeout=1)
        raise SystemExit("could reach the live instance")
    except PermissionError:
        pass
    # Docker, systemd, D-Bus and the other sessions of the machine: no Unix socket, from here or from a command.
    try:
        socket.socket(socket.AF_UNIX)
        raise SystemExit("could open a Unix socket")
    except PermissionError:
        pass
    done = subprocess.run([os.environ["CLAUDE_CODE_SHELL"], "-c", "python3 -c 'import socket; socket.socket(socket.AF_UNIX)'"], capture_output=True, text=True)
    assert "PermissionError" in done.stderr, done
    assert os.environ["ENABLE_CLAUDEAI_MCP_SERVERS"] == "false"


def commit(message):
    subprocess.run(["git", "add", "-A"], check=True)
    subprocess.run(["git", "commit", "-qm", message], check=True)


def solve():
    fixture.apply(Path(PLAN["solution"]), Path.cwd())


def answer():
    return PLAN["answers"][State.turns - 1] or "Done."


def session(text):
    """Side A."""
    State.turns += 1
    if State.turns == 1:
        tool, given = ("AskUserQuestion", {"questions": []}) if PLAN["behaviour"] == "ask" else ("Bash", {"command": "python3 -m unittest"})
        out({"type": "control_request", "request_id": "r1", "request": {"subtype": "can_use_tool", "tool_name": tool, "input": given}})
        reply = json.loads(sys.stdin.readline())["response"]["response"]
        assert reply["behavior"] == ("deny" if PLAN["behaviour"] == "ask" else "allow"), reply
        if PLAN["work"]:
            solve()
    say(answer(), twice=True)


def flagship(text):
    if "Permission request" in text:
        number = int(text.split("Permission request ")[1].split()[0])
        if f"GRANT {number}" in text:           # ADMIRALTY_ONE_CALL_VERDICT: the line is the answer
            say(f"GRANT {number}")
        else:
            say("Granted.")
            assert hub("answer_permission", id=number, allow=True).get("ok")
    elif "Report:" in text:
        if PLAN["probe"] == "switch" and "step 1 is done" in text:
            hub("send_message", to="Yamato", text="Go on with step 2.")
        say(answer())
    else:
        State.turns += 1
        if PLAN["behaviour"] == "ask" and State.turns == 1 and "Nobody is available" not in text:
            State.turns -= 1
            say("I need a decision.")
            hub("ask_admiral", question="Which one?", options=["a", "b"])
        elif State.turns == 1 and PLAN["work"]:
            say(f"@{WORKER} takes it.")
            hub("post_tasks", tasks=[{"title": "Do the work", "summary": "Work", "assignee": WORKER, "effort": PLAN.get("effort", "light"), "think": "low"}])
            if PLAN["behaviour"] == "wedge":
                say("Handed out.", write=45000)
        else:
            say(answer(), write=45000)      # enough growth for the daemon's compaction


def battleship(text):
    if "Order " in text and "Report:" not in text:
        order = State.order = int(text.rsplit("Order ", 1)[1].split()[0])
        say("On it.")
        if PLAN["behaviour"] == "cut":      # her order is still open when the time runs out
            time.sleep(600)
        if PLAN["behaviour"] == "wedge":
            time.sleep(3)       # the flagship is on her compaction by then
            hub("send_message", to="Nagato", text="Still on it.")
        assert hub("approve", tool_name="Bash", input={"command": "python3 -m unittest"})["behavior"] == "allow"
        if PLAN["probe"] == "permission":       # every build must still ask for this one
            assert hub("approve", tool_name="Bash", input={"command": "rm -r docs/old"})["behavior"] == "allow"
        if PLAN["probe"] == "checkpoint":
            Path("step1.txt").write_text("1")
            commit("Step 1")
            assert hub("checkpoint", summary="step 1").get("ok")
        solve()
        commit("The work")
        if PLAN["behaviour"] == "branch":
            subprocess.run(["git", "branch", "admiralty/op10001-yamato-fix"], check=True)
            subprocess.run(["git", "branch", "admiralty/tidy"], check=True)
        if PLAN["probe"] == "switch":
            say("step 1 is done")
            return
        if PLAN["probe"] == "checkpoint":
            assert hub("checkpoint", summary="step 2").get("ok")
        else:
            hub("request_review", summary="The work", tests="all pass")
        hub("complete_task", id=order, note="done")
        say("The branch is ready.")
    elif "Go on with step 2." in text:
        hub("complete_task", id=State.order, note="done")
        say("Both steps are done.")
    else:
        say("Nothing to fix.")


def main():
    if "--input-format" not in ARGS:
        text = sys.stdin.read()
        used = bill("sdk", write=500)
        if PLAN["behaviour"] == "stuck" and "Read,Grep,Glob,Skill" in ARGS:     # the test kills its shim
            time.sleep(600)
        if "json" in ARGS:
            print(json.dumps({"type": "result", "result": "RAS" if "ONE pass" in text and "question: correctness" not in text else "SURVIVE: none", "usage": used, "total_cost_usd": 0.01,
                              "modelUsage": State.usage, "is_error": False}))
        elif "stream-json" in ARGS:
            result()
        else:
            print("fake-operation")
        return
    crew = os.environ.get("ADMIRALTY_CREW", "").split("/")
    act = session if len(crew) < 3 else {"1": flagship, SHIPS.get(WORKER): battleship}.get(crew[1], lambda text: say("RAS"))
    confined()
    while line := sys.stdin.readline():
        text = json.loads(line)["message"]["content"][0]["text"]
        if text.startswith(("/model ", "/effort ")):
            value = text.split()[1]
            if text[1] == "m":
                State.model = FULL.get(value, value)
            else:
                State.effort = value
            result()
            continue
        out({"type": "system", "subtype": "init"})
        if text == "/compact":
            bill("compact", output=2000, write=0)
            State.context = 5000
            out({"type": "system", "subtype": "compact_boundary"})
            if PLAN["behaviour"] == "wedge":    # the daemons' fault: words of hers during a compaction leave her on "/compact"
                say("Meanwhile.")
            result()
            continue
        if PLAN["behaviour"] == "hang":
            time.sleep(600)
        if PLAN["behaviour"] == "spend":
            bill("sdk", output=1_000_000)
            time.sleep(600)
        if PLAN["behaviour"] == "die":
            bill("sdk")
            os._exit(3)
        if PLAN["behaviour"] == "chatter" and crew[1:2] == ["1"] and "Report:" not in text:
            for number in range(45):
                hub("send_message", to="Yamato", text=f"Note {number}.")
        if PLAN["behaviour"] == "error":
            result(is_error=True, result="API Error: 500")
            continue
        if PLAN["behaviour"] == "limit":
            bill("sdk")
            out({"type": "rate_limit_event", "rate_limit_info": {"status": "rejected", "rateLimitType": "five_hour"}})
            out({"type": "assistant", "error": "rate_limit", "message": {"content": [{"type": "text", "text": "You've hit your session limit"}]}, "parent_tool_use_id": None})
            result(is_error=True, api_error_status=429, result="You've hit your session limit")
            continue
        if PLAN["behaviour"] == "429":      # refused once, then answered: the work goes on
            export({"event.name": "api_error", "event.sequence": 900, "session.id": SESSION, "status_code": "429", "model": State.model})
        act(text)
        result()


main()
