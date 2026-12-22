"""Read-only timeline of an operation: who spoke, permission requests, clipped bodies.
Usage: python3 -I timeline.py <op> [db]   (the database is opened with mode=ro)"""
import json, os, sqlite3, sys

op = int(sys.argv[1])
db = sys.argv[2] if len(sys.argv) > 2 else os.path.expanduser("~/.local/share/admiralty/admiralty.db")
c = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
names = {str(i): n for i, n in c.execute("select id,name from ships")}
t0 = None
perms = {}
for id, a, k, at, b in c.execute("select id,author,kind,at,body from messages where op=? and kind!='activity' order by id", (op,)):
    t0 = t0 or at
    if k == "permission":
        j = json.loads(b)
        perms[(names.get(a, a), j.get("to"), j.get("status"))] = perms.get((names.get(a, a), j.get("to"), j.get("status")), 0) + 1
        b = f"to={j.get('to')} {j.get('status')} {j.get('tool')} {j.get('summary', '')[:50]}"
    print(id, (at - t0) // 1000, names.get(a, a), k, b.replace("\n", " ")[:110])
print("== permission requests (from, to, status): count")
for k, n in sorted(perms.items()):
    print(k, n)
