#!/usr/bin/python3
"""Which crew the real flagship chooses for a large order: she runs on her real model, every other ship is a stand-in that
takes her orders and does nothing, and the run ends once the crew is chosen. SPENDS TOKENS: 0.1 to 0.3 USD per run, up to 2.5 when
she does the work herself.
    run.py OUT NAME=BINARY[,NAME=BINARY] ORDERS RUNS [AT_ONCE]     e.g. run.py ~/crew before=/x/admiralty,after=/y/admiralty study,manual,two 3
A side named NAME+note=BINARY gives her, as Claude Code's own memory of that folder, the note of note.md.
Appends one line per run to OUT/runs.jsonl. Every daemon has its own port, database and home, and the kernel lets it and all
it starts write only in the run's folder, /tmp and ~/.claude (the login and the session logs)."""
import concurrent.futures, glob, http.client, json, os, re, shutil, signal, socket, sqlite3, subprocess, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
CONFINE = os.path.join(HERE, "../token-benchmark/lib/confine.py")
SWITCHES = dict.fromkeys(("ADMIRALTY_SHORT_TOOLS", "ADMIRALTY_ONE_CALL_VERDICT", "ADMIRALTY_CACHE_5M", "ADMIRALTY_COMPACT_BY_DEBT", "ADMIRALTY_COMPACT_AT_EXPIRY"), "1")
LIMIT, SETTLED = 180, 6     # seconds: a run at most (she then works alone, or beside her crew); the flagship at rest with orders given

SHIM = """#!/usr/bin/python3 -I
import os, sys
if "--input-format" in sys.argv and os.environ.get("ADMIRALTY_CREW", "").split("/")[1:2] != ["1"]:
    for line in sys.stdin: pass        # any ship but the flagship: she is called in, and stays silent
    sys.exit()
os.environ["HOME"] = {home!r}
os.execv({claude!r}, ["claude", *sys.argv[1:]])
"""


def material(folder, order):
    """A fresh repository, of sources already on this machine."""
    crates = lambda name: sorted(glob.glob(os.path.expanduser(f"~/.cargo/registry/src/*/{name}-[0-9]*")))[-1]
    os.makedirs(folder)
    for name, source in order["material"].items():
        source = crates(source[6:]) if source.startswith("crate:") else source
        shutil.copytree(source, os.path.join(folder, name) if name else folder, dirs_exist_ok=True, ignore=shutil.ignore_patterns("__pycache__"))
    git = lambda *a: subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", *a], cwd=folder, check=True, capture_output=True)
    git("init", "-q", "-b", "main"), git("add", "-Af"), git("commit", "-qm", "import")


def run(out, side, binary, key, number):
    order = json.load(open(f"{HERE}/orders.json"))[key]
    top = f"{out}/work/{time.strftime('%m%d-%H%M%S')}-{key}-{side}-{number}"
    repo = f"{top}/{order['folder']}-{os.path.basename(top)}"
    for d in ("home", "bin", "data"): os.makedirs(f"{top}/{d}")
    material(repo, order)
    if side.endswith("+note"):
        memory = os.path.expanduser(f"~/.claude/projects/{re.sub('[^A-Za-z0-9]', '-', repo)}/memory")
        os.makedirs(memory)
        shutil.copy(f"{HERE}/note.md", f"{memory}/flagship-only-manages.md")
        with open(f"{memory}/MEMORY.md", "w") as f:
            f.write("- [Flagship only manages](flagship-only-manages.md) — Nagato does a job for one ship herself; gives out parts, long jobs, and work beside a conversation\n")
    with open(f"{top}/bin/claude", "w") as f:
        f.write(SHIM.format(home=os.path.expanduser("~"), claude=os.path.realpath(shutil.which("claude"))))
    os.chmod(f"{top}/bin/claude", 0o755)
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0)); port = s.getsockname()[1]
    env = {k: v for k, v in os.environ.items() if not k.startswith(("CLAUDE", "ADMIRALTY"))} | SWITCHES | {
        "PATH": f"{top}/bin:{os.environ['PATH']}", "HOME": f"{top}/home", "ADMIRALTY_DB": f"{top}/data/bench.db", "ADMIRALTY_ADDR": f"127.0.0.1:{port}",
        "ADMIRALTY_WORKDIR": repo, "DBUS_SESSION_BUS_ADDRESS": "unix:path=/nonexistent"}

    def api(path, body=None):
        c = http.client.HTTPConnection("127.0.0.1", port, timeout=30)
        c.request("GET" if body is None else "POST", f"/api/{path}", None if body is None else json.dumps(body), {"Content-Type": "application/json"})
        return json.loads(c.getresponse().read() or b"null")

    daemon = subprocess.Popen([sys.executable, "-I", CONFINE, top, "/tmp", os.path.expanduser("~/.claude"), "--", binary, "serve"], cwd=top, env=env,
                              stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
    try:
        for _ in range(100):
            try: names = {s["id"]: s for s in api("snapshot")["ships"]}; break
            except OSError: time.sleep(0.1)
        begun = time.time()
        op = api("operations", {"text": order["text"], "workdir": repo})["id"]
        sql = lambda q: sqlite3.connect(f"file:{top}/data/bench.db?mode=ro", uri=True, timeout=10).execute(q).fetchall()
        rest, chosen = None, None
        while time.time() - begun < LIMIT:
            time.sleep(0.5)
            state = {s["ship"]: s["state"] for s in api("snapshot")["states"] if s["op"] == op}
            given = sql(f"SELECT 1 FROM tasks WHERE op={op}") or sql(f"SELECT 1 FROM messages WHERE op={op} AND author='1' AND body LIKE '→ @%'")
            chosen = chosen or (time.time() - begun if given else None)
            rest = (rest or time.time()) if state.get(1) in ("standby", "waiting") else None
            if chosen and time.time() - begun - chosen > 60: break      # chosen, and she works on herself
            if rest and time.time() - rest > (SETTLED if given else 4 * SETTLED): break
        tasks = [dict(zip(("id", "assignee", "effort", "think", "after", "status", "summary"), t)) for t in sql(f"SELECT id,assignee,effort,think,after,status,summary FROM tasks WHERE op={op}")]
        asked = [b[:200] for (b,) in sql(f"SELECT body FROM messages WHERE op={op} AND kind='question'")]
        sent = [b[:200] for (b,) in sql(f"SELECT body FROM messages WHERE op={op} AND author='1' AND body LIKE '→ @%'")]
        crew = sorted({t["assignee"].strip("@") for t in tasks} | {b[3:].split(":")[0] for b in sent})
        spent = (0, 0, 0) if not sql("SELECT 1 FROM sqlite_master WHERE name='spending'") else sql(f"SELECT COALESCE(SUM(usd),0), COALESCE(SUM(calls),0), COALESCE(SUM(input+cache_write+cache_read+output),0) FROM spending WHERE op={op}")[0]
        row = {"order": key, "side": side, "run": os.path.basename(top), "ships": len(crew), "crew": crew,
               "at_once": len({t["assignee"] for t in tasks if t["status"] == "open"} or crew),
               "models": {s["name"]: s["model"] for s in names.values() if s["name"] in crew}, "tasks": tasks, "sent": sent, "asked": asked,
               "chosen_s": chosen and round(chosen), "usd": round(spent[0], 3), "calls": spent[1], "tokens": spent[2],
               "brief": sql(f"SELECT brief FROM operations WHERE id={op}")[0][0], "says": [b[:1500] for (b,) in sql(f"SELECT body FROM messages WHERE op={op} AND author='1' AND kind='text'")]}
        with open(f"{out}/runs.jsonl", "a") as f: f.write(json.dumps(row, ensure_ascii=False) + "\n")
        return row
    finally:
        os.killpg(daemon.pid, signal.SIGTERM)
        daemon.wait()


if __name__ == "__main__":
    out, sides, orders, runs = os.path.abspath(os.path.expanduser(sys.argv[1])), dict(s.split("=") for s in sys.argv[2].split(",")), sys.argv[3].split(","), int(sys.argv[4])
    os.makedirs(out, exist_ok=True)
    todo = [(out, s, os.path.abspath(b), o, n) for n in range(runs) for o in orders for s, b in sides.items()]
    with concurrent.futures.ThreadPoolExecutor(int(sys.argv[5]) if len(sys.argv) > 5 else 3) as pool:
        for r in pool.map(lambda t: (time.sleep(todo.index(t) % 3), run(*t))[1], todo):
            print(r["order"], r["side"], f"{r['ships']} ships, {r['at_once']} at once", [(t["assignee"], t["effort"], t["think"], t["after"]) for t in r["tasks"]], r["sent"] and "messages", f"{r['chosen_s']} s, {r['usd']} USD", flush=True)
