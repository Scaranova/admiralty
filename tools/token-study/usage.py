"""Read-only token usage of the fleet's own sessions, from Claude Code's transcripts.
Only the usage numbers are read; no transcript text is printed.
Usage: python3 -I usage.py [db]   (the database is opened with mode=ro)"""
import collections, glob, json, os, sqlite3, sys

db = sys.argv[1] if len(sys.argv) > 1 else os.path.expanduser("~/.local/share/admiralty/admiralty.db")
c = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
names = {i: n for i, n in c.execute("select id,name from ships")}
K = ("input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens", "output_tokens")
print("ship op api_calls turns fresh cache_write cache_read output | first call write/read | largest context | model switches")
for s, o, sid in c.execute("select ship,op,session_id from sessions order by op,ship"):
    fs = glob.glob(os.path.expanduser(f"~/.claude/projects/*/{sid}.jsonl"))
    if not fs:
        print(names[s], o, "no transcript")
        continue
    tot, seen, turns, first, big, models = collections.Counter(), set(), 0, None, 0, []
    for l in open(fs[0]):
        try:
            v = json.loads(l)
        except ValueError:
            continue
        m = v.get("message") or {}
        if v.get("type") == "user" and not v.get("isMeta"):
            cont = m.get("content")
            if isinstance(cont, str) or any(isinstance(x, dict) and x.get("type") == "text" for x in cont or []):
                turns += 1
        if v.get("type") != "assistant" or m.get("id") in seen or m.get("model") == "<synthetic>":
            continue
        seen.add(m.get("id"))
        u = m.get("usage") or {}
        for k in K:
            tot[k] += u.get(k) or 0
        ctx = sum(u.get(k) or 0 for k in K[:3])
        big = max(big, ctx)
        first = first or (u.get(K[1]), u.get(K[2]))
        if not models or models[-1] != m.get("model"):
            models.append(m.get("model"))
    print(names[s], o, len(seen), turns, *(tot[k] for k in K), "|", first, "|", big, "|", len(models) - 1, models)
