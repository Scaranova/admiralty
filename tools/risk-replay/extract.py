"""The Bash commands of past permission requests, for `cargo test replay -- --ignored --nocapture`.
The database (opened mode=ro) keeps only the first 80 bytes of a command, so the whole one is taken from the asking
ship's own Claude Code transcript, by that beginning. Prints counts only; the commands go to out/ (gitignored).
Usage: python3 -I tools/risk-replay/extract.py [db]"""
import collections, glob, json, os, sqlite3, sys

home = os.path.expanduser("~")
db = sys.argv[1] if len(sys.argv) > 1 else f"{home}/.local/share/admiralty/admiralty.db"
c = sqlite3.connect(f"file:{db}?mode=ro", uri=True, timeout=5)
dirs = dict(c.execute("select id,workdir from operations"))


def commands(ship, op):
    row = c.execute("select session_id from sessions where ship=? and op=?", (ship, op)).fetchone()
    found = []
    for f in glob.glob(f"{home}/.claude/projects/*/{row[0]}.jsonl") if row else []:
        for l in open(f):
            if '"Bash"' not in l and "prove_fix" not in l:
                continue
            try:
                content = (json.loads(l).get("message") or {}).get("content")
            except ValueError:
                continue
            for x in content if isinstance(content, list) else []:
                if isinstance(x, dict) and x.get("type") == "tool_use":
                    i = x.get("input") or {}
                    found.append(i.get("command") or i.get("test") or "")
    return found


counts, seen, out = collections.Counter(), {}, []
for author, op, body in c.execute("select author,op,body from messages where kind='permission' order by id"):
    v = json.loads(body)
    if v.get("tool") != "Bash":
        counts["not Bash"] += 1
        continue
    key = (author, op)
    if key not in seen:
        seen[key] = commands(int(author), op)
    head = v["summary"].removeprefix("▶ ")
    cut = head.endswith("…")
    head = head.rstrip("…") if cut else head
    match = next((k for k, x in enumerate(seen[key]) if (x.startswith(head) if cut else x == head)), None)
    counts["Bash, " + ("whole command found" if match is not None else "only its beginning known")] += 1
    # Each call is used once: two requests that begin alike are two commands.
    cmd = seen[key].pop(match) if match is not None else head
    repo = os.path.basename(dirs.get(op, "").rstrip("/"))
    out.append({"command": cmd, "whole": match is not None or not cut, "status": v.get("status"), "reason": v.get("reason", ""),
                "dirs": [dirs.get(op, ""), f"{home}/.local/share/admiralty/worktrees/{repo}"]})
path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "out")
os.makedirs(path, exist_ok=True)
with open(f"{path}/commands.jsonl", "w") as f:
    f.writelines(json.dumps(x) + "\n" for x in out)
os.chmod(f"{path}/commands.jsonl", 0o600)
for k, n in counts.items():
    print(k, n)
