#!/usr/bin/env python3
"""A `claude` without a model, for the tests: the same protocol and the same telemetry, made-up figures.

FAKE_PLAN names a JSON file: {"case": folder, "answers": [...], "behaviour": "" | "ask" | "hang" | "spend" | "error"}.
As a plain session or as the fleet it really does the reference solution, through the real daemon and its real hub.
"""

import json
import os
import subprocess
import sys
import time
import urllib.request
import uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "lib"))
import fixture

ARGS = sys.argv[1:]
if ARGS == ["--version"]:
    sys.exit(print("fake"))
PLAN = json.loads(Path(os.environ["FAKE_PLAN"]).read_text())
SESSION = str(uuid.uuid4())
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


def bill(source, output=100, write=1000, twice=False):
    """One API call: an event to the collector, and the running total the CLI prints."""
    State.sequence += 1
    use = {"inputTokens": 3, "outputTokens": output, "cacheReadInputTokens": State.context, "cacheCreationInputTokens": write}
    total = State.usage.setdefault(State.model, dict.fromkeys(use, 0))
    for key, value in use.items():
        total[key] += value
    values = {"event.name": "api_request", "event.sequence": State.sequence, "session.id": SESSION, "user.email": "someone@example.invalid",
              "model": State.model, "input_tokens": 3, "output_tokens": output, "cache_read_tokens": State.context, "cache_creation_tokens": write,
              "cache_creation_5m_tokens": 0, "cache_creation_1h_tokens": write, "cost_usd": 0.01, "request_id": f"req_{uuid.uuid4()}",
              "query_source": source, "effort": State.effort, "event.timestamp": time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime())}
    key, tag = os.environ["OTEL_RESOURCE_ATTRIBUTES"].split("=")
    kind = lambda v: {"stringValue": v} if isinstance(v, str) else {"doubleValue": v}
    body = {"resourceLogs": [{"resource": {"attributes": [{"key": key, "value": {"stringValue": tag}}]}, "scopeLogs": [{"logRecords": [
        {"attributes": [{"key": k, "value": kind(v)} for k, v in values.items()]}]}]}]}
    for _ in range(2 if twice else 1):      # an export that is sent again must count once
        urllib.request.urlopen(urllib.request.Request(os.environ["OTEL_EXPORTER_OTLP_ENDPOINT"] + "/v1/logs", json.dumps(body).encode(),
                                                      {"Content-Type": "application/json"}), timeout=5).read()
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


def solve():
    fixture.apply(Path(PLAN["case"]) / "solution", Path.cwd())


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
        solve()
    say(answer(), twice=True)


def flagship(text):
    if "Permission request" in text:
        number = int(text.split("Permission request ")[1].split()[0])
        say("Granted.")
        assert hub("answer_permission", id=number, allow=True).get("ok")
    elif "Report:" in text:
        say(answer())
    else:
        State.turns += 1
        if PLAN["behaviour"] == "ask" and State.turns == 1 and "Nobody is available" not in text:
            State.turns -= 1
            say("I need a decision.")
            hub("ask_admiral", question="Which one?", options=["a", "b"])
        elif State.turns == 1 and PLAN["work"]:
            say("@Yamato takes it.")
            hub("post_tasks", tasks=[{"title": "Do the work", "summary": "Work", "assignee": "Yamato", "effort": "light", "think": "low"}])
        else:
            say(answer(), write=45000)      # enough growth for the daemon's compaction


def battleship(text):
    if "Order " in text and "Report:" not in text:
        order = int(text.rsplit("Order ", 1)[1].split()[0])
        say("On it.")
        assert hub("approve", tool_name="Bash", input={"command": "python3 -m unittest"})["behavior"] == "allow"
        solve()
        subprocess.run("git add -A && git commit -qm 'The work'", shell=True, check=True)
        hub("request_review", summary="The work", tests="all pass")
        hub("complete_task", id=order, note="done")
        say("The branch is ready.")
    else:
        say("Nothing to fix.")


def main():
    if "--input-format" not in ARGS:
        text = sys.stdin.read()
        used = bill("sdk", write=500)
        if "json" in ARGS:
            print(json.dumps({"type": "result", "result": "RAS" if "ONE pass" in text and "question: correctness" not in text else "SURVIVE: none", "usage": used, "total_cost_usd": 0.01,
                              "modelUsage": State.usage, "is_error": False}))
        elif "stream-json" in ARGS:
            result()
        else:
            print("fake-operation")
        return
    crew = os.environ.get("ADMIRALTY_CREW", "").split("/")
    act = session if len(crew) < 3 else {"1": flagship, "2": battleship}[crew[1]]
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
            result()
            continue
        if PLAN["behaviour"] == "hang":
            time.sleep(600)
        if PLAN["behaviour"] == "spend":
            bill("sdk", output=1_000_000)
            time.sleep(600)
        if PLAN["behaviour"] == "error":
            result(is_error=True, result="API Error: 500")
            continue
        act(text)
        result()


main()
