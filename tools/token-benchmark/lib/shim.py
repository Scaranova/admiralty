#!/usr/bin/python3 -I
"""Stands in for `claude`, first on the PATH of a run: starts the real one, passes everything through, and keeps a record.

Its settings are in shim.json beside it, so that nothing about the measurement shows in the environment of the sessions.
What it changes, and nothing else:
  - HOME goes back to the real one (the daemon of side B has a home of its own, claude needs its login);
  - telemetry is switched on, towards the collector of the run, with the number of this process;
  - aliases (opus, sonnet, haiku, fable) become the exact model IDs of the run's table, also for subagents and helpers;
  - with a pin, --model / --effort and the /model / /effort lines of ship sessions name the pinned ones;
  - the user's claude.ai connectors are off;
  - the kernel confines claude to the folders of the run (confine.py), and its file tools get the matching deny rules.
"""

import json
import os
import re
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import confine

SWITCH = re.compile(r"^/(model|effort) \S+$")
# Every ADMIRALTY_* variable is noted for each process, to show which build had which switches. These are no switches: where the
# instance lives, which ship it is, and the key of its hub, which is a secret.
OWN = ("ADMIRALTY_DB", "ADMIRALTY_ADDR", "ADMIRALTY_WORKDIR", "ADMIRALTY_UI", "ADMIRALTY_CREW", "ADMIRALTY_HUB_KEY")
SECRET = "ADMIRALTY_HUB_KEY"


def variables(env) -> dict:
    """What the daemon under test was given (`switch_env`), and the variables of its own (`own_env`)."""
    given = {k: v for k, v in env.items() if k.startswith("ADMIRALTY_")}
    return {"switch_env": {k: v for k, v in given.items() if k not in OWN} | {k: env[k] for k in ("CLAUDE_CODE_PROMPT_CACHE_TTL",) if k in env},
            "own_env": {k: "(set)" if k == SECRET else v for k, v in given.items() if k in OWN}}


def kind_of(args: list[str], env) -> str:
    if "--input-format" in args:
        return "ship" if env.get("ADMIRALTY_CREW") else "session"
    if args[:2] == ["-p", "ok"]:
        return "probe"          # main.rs, probe_usage: the plan usage, asked at start
    if "Read,Grep,Glob,Skill" in args:
        return "one-shot"       # agent.rs, one_shot: a review pass
    if args and args[-1].startswith("Give a 2-4 word kebab-case name"):
        return "name"           # agent.rs, name_operation
    return "other"


def exact(args: list[str], models: dict) -> list[str]:
    """--model by its exact ID: an alias can move to a newer model between two runs."""
    out = list(args)
    if "--model" in out:
        at = out.index("--model") + 1
        out[at] = models.get(out[at], out[at])
    return out


def pin_args(args: list[str], pin: dict) -> list[str]:
    out = list(args)
    for flag, value in (("--model", pin["model"]), ("--effort", pin["effort"])):
        if flag in out:
            out[out.index(flag) + 1] = value
        else:
            out += [flag, value]
    return out


def pin_line(line: bytes, pin: dict | None, models: dict) -> tuple[bytes, bool]:
    """A line for the session's stdin, and whether it is a command of the daemon's instead of a turn."""
    if b'"/compact"' in line:
        return line, True
    if b'"/model ' not in line and b'"/effort ' not in line:
        return line, False
    data = json.loads(line)
    for part in data["message"]["content"]:
        match = SWITCH.match(part.get("text", ""))
        if match:
            value = part["text"].split()[1]
            part["text"] = f"/{match[1]} {pin[match[1]] if pin else models.get(value, value)}"
            return json.dumps(data).encode() + b"\n", True
    return line, False


def environment(conf: dict, number: str) -> dict:
    env = dict(os.environ)
    env.update(conf["restore"])
    for name in conf["remove"]:
        env.pop(name, None)
    env.update({f"ANTHROPIC_DEFAULT_{alias.upper()}_MODEL": model for alias, model in conf["models"].items()})
    if conf["pin"]:
        env.update(CLAUDE_CODE_SUBAGENT_MODEL=conf["pin"]["model"], CLAUDE_CODE_SUBAGENT_MODEL_FORCE="1",
                   CLAUDE_CODE_SUBAGENT_EFFORT=conf["pin"]["effort"])
    # The version stays the one of the campaign; commands go through the shell that confines them further.
    # The user's claude.ai connectors act outside the machine, and their tools would weigh on every prompt.
    env.update(DISABLE_AUTOUPDATER="1", ENABLE_CLAUDEAI_MCP_SERVERS="false", CLAUDE_CODE_SHELL=conf["shell"], CLAUDE_CODE_TMPDIR=conf["tmp"], TMPDIR=conf["tmp"])
    env.update(CLAUDE_CODE_ENABLE_TELEMETRY="1", OTEL_LOGS_EXPORTER="otlp", OTEL_EXPORTER_OTLP_PROTOCOL="http/json",
               OTEL_EXPORTER_OTLP_ENDPOINT=conf["collector"], OTEL_LOGS_EXPORT_INTERVAL="1000",
               OTEL_RESOURCE_ATTRIBUTES=f"tb.proc={number}")
    return env


def main() -> int:
    conf = json.loads((HERE / "shim.json").read_text())
    args = sys.argv[1:]
    kind = kind_of(args, os.environ)
    args = exact(args, conf["models"])
    pin = conf["pin"] if kind in ("ship", "session", "one-shot") else None
    if pin:
        args = pin_args(args, pin)
    if kind in ("ship", "session"):
        args += ["--settings", json.dumps({"permissions": {"deny": conf["deny"]}})]
    number = f"{time.time_ns()}-{os.getpid()}"
    folder = Path(conf["procs"]) / number
    folder.mkdir(parents=True)
    crew = os.environ.get("ADMIRALTY_CREW", "").split("/")
    meta = {"proc": number, "kind": kind, "ship": int(crew[1]) if len(crew) == 3 else None, "args": args, "asked": sys.argv[1:],
            "cwd": os.getcwd(), "start": time.time(), "end": None, "exit": None, "switches": 0, **variables(os.environ)}
    if "--settings" in sys.argv[1:]:
        meta["note"] = "came with --settings of its own"

    def note():
        temporary = folder / "meta.json.tmp"
        temporary.write_text(json.dumps(meta, indent=1))
        temporary.replace(folder / "meta.json")
    note()

    parent = os.getpid()

    def tied():
        # If this process is killed outright, the real one must not go on alone.
        confine.tie(parent)
        confine.apply(conf["folders"], conf["network"])

    with open(folder / "stderr.log", "wb") as errors:
        child = subprocess.Popen([conf["claude"], *args], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=errors,
                                 env=environment(conf, number), preexec_fn=tied)
    for name in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
        signal.signal(name, lambda number, _: child.send_signal(number))

    def feed():
        with open(folder / "stdin.log", "wb") as log:
            for line in sys.stdin.buffer:
                line, switch = pin_line(line, pin, conf["models"]) if kind in ("ship", "session") else (line, False)
                meta["switches"] += switch
                # With the time: what a call was for is read from the message it followed.
                log.write(b'{"at": %.3f, "line": %s}\n' % (time.time(), line.strip() or b"null"))
                log.flush()
                try:
                    child.stdin.write(line)
                    child.stdin.flush()
                except BrokenPipeError:
                    return
        child.stdin.close()
    threading.Thread(target=feed, daemon=True).start()

    listening = True
    with open(folder / "stdout.log", "wb") as log:
        for line in child.stdout:
            if listening:
                try:
                    sys.stdout.buffer.write(line)
                    sys.stdout.buffer.flush()
                except BrokenPipeError:
                    listening = False       # the daemon is gone: keep reading, the last figures count
            if not line.startswith(b'{"type":"stream_event"'):
                text = line.strip() if line.startswith(b"{") else json.dumps(line.decode(errors="replace")).encode()
                log.write(b'{"at": %.3f, "line": %s}\n' % (time.time(), text))
                log.flush()
    meta["exit"] = child.wait()
    meta["end"] = time.time()
    note()
    if not listening:
        os.dup2(os.open(os.devnull, os.O_WRONLY), 1)
    return meta["exit"] if meta["exit"] >= 0 else 128 - meta["exit"]


if __name__ == "__main__":
    code = main()
    sys.stdout.flush()
    os._exit(code)
