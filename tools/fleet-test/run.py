"""The daemon as a whole, against a stand-in for Claude Code (./claude): no model is called, no token spent.
Each test has its own daemon, HOME, database, repository and free port; they run side by side.
Usage: cargo build && python3 tools/fleet-test/run.py [test names]"""
import concurrent.futures, http.client, json, os, shutil, socket, sqlite3, subprocess, sys, tempfile, threading, time, traceback

HERE = os.path.dirname(os.path.abspath(__file__))
BIN = os.environ.get("ADMIRALTY_BIN") or os.path.join(HERE, "../../target/debug/admiralty")
WAIT = 8
PORTS, PORTS_LOCK = set(), threading.Lock()


def port():
    """A free one that no other test of this run was given: it stays free only until its daemon listens."""
    with PORTS_LOCK:
        while True:
            with socket.socket() as s:
                s.bind(("127.0.0.1", 0))
                p = s.getsockname()[1]
            if p not in PORTS:
                PORTS.add(p)
                return p


class Fleet:
    def __init__(self, **env):
        self.dir = tempfile.mkdtemp(prefix="fleet-test-")
        self.repo, self.log, self.db = f"{self.dir}/repo", f"{self.dir}/log", f"{self.dir}/a.db"
        os.makedirs(f"{self.dir}/bin")
        shutil.copy(f"{HERE}/claude", f"{self.dir}/bin/claude")
        open(self.log, "w").close()
        self.git("init", "-q", "-b", "main", self.repo, cwd=self.dir)
        self.commit("start")
        self.addr = f"127.0.0.1:{port()}"
        self.env = {"PATH": f"{self.dir}/bin:/usr/bin:/bin", "HOME": self.dir, "ADMIRALTY_ADDR": self.addr, "ADMIRALTY_DB": self.db,
                    "ADMIRALTY_WORKDIR": self.repo, "FAKE_LOG": self.log,
                    # Not the desktop's: it would show every notification of every test.
                    "DBUS_SESSION_BUS_ADDRESS": f"unix:path={self.dir}/bus", **env}
        self.start()
        self.id = {s["name"]: s["id"] for s in self.api("snapshot")["ships"]}
        self.op = self.api("operations", {"text": "hello", "workdir": self.repo})["id"]
        self.until(lambda: self.got("Nagato"))
        self.idle()

    def start(self):
        self.p = subprocess.Popen([BIN, "serve"], env=self.env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.until(lambda: self.api("snapshot"))
        assert self.p.poll() is None, "another daemon has this port"

    def stop(self):
        self.p.terminate()
        self.p.wait()

    def git(self, *a, cwd=None):
        return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", *a], cwd=cwd or self.repo, check=True, capture_output=True, text=True).stdout.strip()

    def commit(self, name, cwd=None):
        with open(f"{cwd or self.repo}/{name}", "w") as f:
            f.write(name)
        self.git("add", "-A", cwd=cwd)
        self.git("commit", "-qm", name, cwd=cwd)
        return self.git("rev-parse", "HEAD", cwd=cwd)

    def api(self, path, body=None):
        c = http.client.HTTPConnection(self.addr, timeout=30)
        c.request("GET" if body is None else "POST", f"/api/{path}", None if body is None else json.dumps(body), {"Content-Type": "application/json"})
        r = c.getresponse()
        t = r.read()
        assert r.status == 200, (path, r.status, t)
        return json.loads(t)

    def until(self, f):
        end = time.time() + WAIT
        while time.time() < end:
            try:
                r = f()
                if r:
                    return r
            except OSError:
                pass
            time.sleep(0.05)
        raise AssertionError("waited in vain")

    def idle(self):
        """No ship is in a turn, for a moment."""
        quiet = lambda: all(s["state"] in ("standby", "docked") for s in self.api("snapshot")["states"])
        self.until(lambda: quiet() and (time.sleep(0.3), quiet())[1])

    def entries(self, ship, key):
        return [v[key] for v in map(json.loads, open(self.log)) if v["ship"] == self.id.get(ship, 0) and key in v]

    def got(self, ship):
        return self.entries(ship, "got")

    def order(self, text, *do):
        """A message of the Admiral's, acted out by whoever receives it."""
        self.api(f"operations/{self.op}/messages", {"text": text + ("\nDO: " + json.dumps(do) if do else "")})

    def tell(self, author, tool, body, idle=True):
        """A hub call by `author`, made during a turn of hers. Not `idle`: what it set off may still run."""
        n = len(self.entries(author, "answer"))
        self.order(f"@{author} go", [tool, body])
        self.until(lambda: len(self.entries(author, "answer")) > n)
        if idle:
            self.idle()
        return self.entries(author, "answer")[-1]

    def sql(self, q):
        with sqlite3.connect(f"file:{self.db}?mode=ro", uri=True) as c:
            return c.execute(q).fetchall()


def model_is_kept(f):
    f.tell("Nagato", "send_message", {"to": "Mutsu", "text": "first"})
    f.tell("Nagato", "send_message", {"to": "Mutsu", "text": "look", "effort": "light"})
    models = lambda: [t.split()[1] for t in f.got("Mutsu") if t.startswith("/model")]
    assert models() == ["haiku"], models()
    f.tell("Nagato", "send_message", {"to": "Mutsu", "text": "an order without an effort"})
    assert models() == ["haiku", "sonnet"], models()
    # A deep order holds through a compaction and a question; the Admiral's own words are read on her own model.
    f.tell("Nagato", "post_task", {"title": "build", "summary": "build", "assignee": "Mutsu", "effort": "deep", "think": "xhigh"})  # with the ladder too
    f.api(f"operations/{f.op}/compact", {})
    f.tell("Nagato", "send_message", {"to": "Mutsu", "text": "a finding"})
    assert models()[2:] == ["opus"], models()
    # A compaction with an order right behind it: she stays at work until that order is done.
    f.api(f"operations/{f.op}/compact", {})
    f.order("@Mutsu work", ["sleep", 1.5])
    f.until(lambda: f.got("Mutsu")[-1].startswith("[Admiral]") and "work" in f.got("Mutsu")[-1])
    time.sleep(0.5)
    state = [s["state"] for s in f.api("snapshot")["states"] if s["ship"] == f.id["Mutsu"]]
    assert state == ["thinking"], state
    f.idle()
    assert models()[3:] == ["sonnet"], models()
    f.tell("Nagato", "send_message", {"to": "Mutsu", "text": "another finding"})
    f.tell("Mutsu", "complete_task", {"id": 1})
    f.tell("Nagato", "send_message", {"to": "Mutsu", "text": "thanks"})
    assert models()[4:] == ["opus", "sonnet"], models()
    # An order that waits for the end of her turn keeps its effort when the Admiral breaks in before it.
    f.order("@Mutsu work", ["sleep", 1.5])
    f.tell("Nagato", "send_message", {"to": "Mutsu", "text": "look", "effort": "light"}, idle=False)
    f.order("!@Mutsu quick")
    f.idle()
    assert models()[6:] == ["haiku"] and "quick" in f.got("Mutsu")[-4] and "look" in f.got("Mutsu")[-1], f.got("Mutsu")
    # Breaking in goes straight into her turn: no line for Claude Code before it.
    f.tell("Nagato", "send_message", {"to": "Mutsu", "text": "design\nDO: " + json.dumps([["sleep", 1.5]]), "effort": "deep"}, idle=False)
    f.until(lambda: "design" in f.got("Mutsu")[-1])
    f.order("!@Mutsu quick")
    f.idle()
    assert "design" in f.got("Mutsu")[-2] and "quick" in f.got("Mutsu")[-1], f.got("Mutsu")


def an_effort_ends_with_its_order(f):
    efforts = lambda: [t.split()[1] for t in f.got("Mutsu") if t.startswith("/effort")]
    said = lambda text, **k: f.tell("Nagato", "send_message", {"to": "Mutsu", "text": text, **k})
    said("first")
    said("look", effort="light")
    assert efforts() == ["low"], efforts()
    f.order("@Mutsu and you?")
    f.idle()
    assert efforts() == ["low", "auto"], efforts()
    # An order of the board: until it is done, the Admiral's own words apart.
    f.tell("Nagato", "post_task", {"title": "build", "summary": "build", "assignee": "Mutsu", "think": "xhigh"})
    said("a finding")
    f.order("@Mutsu and you?")
    f.idle()
    said("another finding")
    assert efforts()[2:] == ["xhigh", "auto", "xhigh"], efforts()
    # Her own setting goes before it, and is still hers when the order is done.
    f.tell("Mutsu", "set_effort", {"think": "medium"})
    said("go on")
    said("quick", think="low")
    said("go on")
    assert efforts()[5:] == ["auto", "medium", "low", "xhigh"], efforts()
    f.tell("Mutsu", "complete_task", {"id": 1})
    said("thanks")
    assert efforts()[9:] == ["medium"], efforts()


def a_light_model_does_not_judge(f):
    """An escort left on Haiku by a light errand reviews and gives verdicts on her own model."""
    models = lambda s: [t for t in f.got(s) if t.startswith("/model")]
    f.tell("Nagato", "send_message", {"to": "Yahagi", "text": "errand", "effort": "light"})
    args = f.entries("Yahagi", "args")[0]
    assert models("Yahagi") == [] and args[args.index("--model") + 1] == "haiku"
    f.order("@Mutsu join")
    f.idle()
    f.commit("a", f"{f.dir}/.local/share/admiralty/worktrees/repo/op{f.op}-mutsu")
    f.tell("Mutsu", "checkpoint", {"summary": "a"})
    review = next(i for i, t in enumerate(f.got("Yahagi")) if "STEP REVIEW of @Mutsu" in t)
    assert len(models("Yahagi")) == 1 and "haiku" not in models("Yahagi")[0] and models("Yahagi")[0] in f.got("Yahagi")[review - 2:review], f.got("Yahagi")
    f.tell("Atago", "send_message", {"to": "Nagato", "text": "errand", "effort": "light"})
    assert models("Nagato")[-1] == "/model haiku", models("Nagato")
    assert f.tell("Mutsu", "approve", RM)["allow"] is True
    assert "haiku" not in models("Nagato")[-1], models("Nagato")


def spending_is_recorded(f):
    f.api(f"operations/{f.op}/compact", {})
    f.idle()
    f.order("@Nagato go on")
    f.idle()
    f.stop()
    f.start()
    f.order("@Nagato again")
    f.idle()
    mine = f.sql(f"SELECT kind,input,calls FROM spending WHERE ship={f.id['Nagato']} ORDER BY id")
    # The stand-in starts its totals afresh on a restart; the real one goes on (unit test in src/db.rs).
    assert mine == [("turn", 10, 1), ("compact", 5, 0), ("turn", 10, 1), ("turn", 10, 1)], mine
    assert {k for k, in f.sql("SELECT kind FROM spending WHERE ship=0")} == {"name", "usage"}


def steps_are_reviewed_once(f):
    ranges = lambda: [t.split("STEP REVIEW of @Mutsu (")[1].split(",")[0] for t in f.got("Yahagi") if "STEP REVIEW" in t]
    f.order("@Mutsu join")
    f.idle()
    tree = f"{f.dir}/.local/share/admiralty/worktrees/repo/op{f.op}-mutsu"
    base, a = f.git("rev-parse", "HEAD"), f.commit("a", tree)
    f.tell("Mutsu", "checkpoint", {"summary": "a"})
    # A full review begins at `a`; `b` is reviewed as a step before it ends.
    f.tell("Mutsu", "request_review", {"summary": "all", "tests": "none"}, idle=False)
    b = f.commit("b", tree)
    f.tell("Mutsu", "checkpoint", {"summary": "b"}, idle=False)
    assert len([t for t in f.got("Mutsu") if "full review of your branch" in t]) == 0, "the review ended too early for this test"
    f.until(lambda: [t for t in f.got("Mutsu") if "full review of your branch" in t])
    f.idle()
    f.stop()
    f.start()
    c = f.commit("c", tree)
    f.tell("Mutsu", "checkpoint", {"summary": "c"})
    assert ranges() == [f"{base}..{a}", f"{a}..{b}", f"{b}..{c}"], ranges()
    assert f.tell("Mutsu", "checkpoint", {"summary": "none"})["ok"] is False


def a_rebased_step_is_reviewed_from_the_main_line(f):
    """The commit reviewed last is still in the repository, but no longer in her branch."""
    f.order("@Mutsu join")
    f.idle()
    tree = f"{f.dir}/.local/share/admiralty/worktrees/repo/op{f.op}-mutsu"
    f.commit("a", tree)
    f.tell("Mutsu", "checkpoint", {"summary": "a"})
    main = f.commit("theirs")
    f.git("rebase", "-q", "main", cwd=tree)
    b = f.commit("b", tree)
    f.tell("Mutsu", "checkpoint", {"summary": "b"})
    last = [t for t in f.got("Yahagi") if "STEP REVIEW" in t][-1]
    assert f"({main}..{b}," in last and "+theirs" not in last, last
    # Amended after its review: from the commit before it.
    c = f.commit("c", tree)
    f.tell("Mutsu", "checkpoint", {"summary": "c"})
    f.git("commit", "-q", "--amend", "-m", "c again", cwd=tree)
    f.tell("Mutsu", "checkpoint", {"summary": "c again"})
    last = [t for t in f.got("Yahagi") if "STEP REVIEW" in t][-1]
    assert f"({b}.." in last and c not in last, last


def a_report_arrives_whole(f):
    f.tell("Nagato", "send_message", {"to": "Mutsu", "text": "x\nDO: " + json.dumps([["say", "é" * 9000 + " the end"]])})
    assert any(t.startswith("[Mutsu] Report: é") and t.endswith("the end") for t in f.got("Nagato"))


def a_request_does_not_lose_the_report(f):
    """@Atago ends her turn on @Nagato's order with a shell running, is told something that wants no report, then finishes."""
    reports = lambda: [t for t in f.got("Nagato") if t.startswith("[Atago] Report:")]
    f.tell("Nagato", "send_message", {"to": "Atago", "text": "build\nDO: " + json.dumps([["later", 4]])})
    assert len(reports()) == 1, reports()
    f.tell("Mutsu", "send_message", {"to": "Atago", "text": "Report: a note"}, idle=False)
    f.until(lambda: any("a note" in t for t in f.got("Atago")))
    f.until(lambda: len(reports()) > 1)
    assert reports()[1:] == ["[Atago] Report: the shell has ended"] and not [t for t in f.got("Mutsu") if "[Atago] Report:" in t], reports()


def every_named_ship_is_started(f):
    f.order("@Mutsu builds it, @Atago and @Yahagi stay in port")
    f.idle()
    assert f.got("Mutsu") and f.got("Atago") and f.got("Yahagi")


def named_ships_are_not_started(f):
    f.order("@Mutsu builds it, @Atago and @Yahagi stay in port")
    f.order("so what do you think, @Shinano?")
    f.idle()
    assert f.got("Mutsu") and f.got("Shinano") and not f.got("Atago") and not f.got("Yahagi")
    copy = [t for t in f.got("Nagato") if "You have it as flagship" in t]
    assert len(copy) == 1 and "Also sent to @Mutsu. Named but not called: @Atago, @Yahagi." in copy[0], f.got("Nagato")
    f.order("Have @Akagi build it. @Atago reviews it afterwards.")
    f.idle()
    assert f.got("Atago") and not f.got("Akagi") and "Named but not called: @Akagi." in f.got("Nagato")[-1], f.got("Nagato")
    f.tell("Nagato", "create_operation", {"order": "Split this between @Akagi and @Zuikaku", "name": "new", "flagship": "Yamato"})
    assert f.got("Yamato") and not f.got("Akagi") and not f.got("Zuikaku")


def tools_are_as_shipped(f):
    assert all("--tools" not in a for a in f.entries("Nagato", "args"))


def tools_are_few(f):
    f.order("@Atago report")
    f.idle()
    tools = lambda s: (lambda a: a[a.index("--tools") + 1].split(","))(f.entries(s, "args")[0])
    assert "Skill" in tools("Atago") and "Skill" not in tools("Nagato") and "ToolSearch" in tools("Nagato")
    assert "--disable-slash-commands" not in f.entries("Nagato", "args")[0]


RM = {"tool_name": "Bash", "input": {"command": "rm x"}}
ON = {"ADMIRALTY_ONE_CALL_VERDICT": "1"}


def a_message_at_the_end_of_a_turn_keeps_its_marks(f):
    """The end of a flagship's turn notifies the desktop, here one that takes its time."""
    desktop = socket.socket(socket.AF_UNIX)
    desktop.bind(f"{f.dir}/bus")
    desktop.listen(9)
    threading.Thread(target=lambda: [(time.sleep(1), desktop.accept()[0].close()) for _ in range(9)], daemon=True).start()
    n = len(f.got("Nagato"))
    f.order("@Nagato go")
    f.until(lambda: len(f.got("Nagato")) > n)
    time.sleep(0.3)
    f.order("@Mutsu go", ["approve", RM])
    f.until(lambda: f.entries("Mutsu", "answer"))
    assert f.entries("Mutsu", "answer")[-1]["allow"] is True and not [t for t in f.got("Nagato") if "Still waiting" in t], f.got("Nagato")


def pending(f):
    """The number of the request that waits, once there is one."""
    f.until(lambda: f.api("snapshot"))
    return f.until(lambda: [v["id"] for b, in f.sql("SELECT body FROM messages WHERE kind='permission'") for v in [json.loads(b)] if v["status"] == "pending"])[0]


def a_text_verdict_grants(f):
    assert f.tell("Mutsu", "approve", RM)["allow"] is True
    assert len([t for t in f.got("Nagato") if "GRANT" in t]) == 1


def a_loose_verdict_does_not(f):
    r = f.tell("Mutsu", "approve", RM)
    assert r["allow"] is False and r["message"] == "Denied by @Nagato: no need", r
    asked = [t for t in f.got("Nagato") if "GRANT" in t]
    assert len(asked) == 2 and "Still waiting" in asked[1], asked


def a_reminder_after_a_compaction_repeats_the_request(f):
    f.order("@Nagato go", ["context", 1000])
    f.idle()
    # The turn that leaves the request unanswered also crosses the compaction threshold.
    assert f.tell("Mutsu", "approve", RM)["allow"] is False
    asked = [t for t in f.got("Nagato") if "GRANT" in t]
    assert len(asked) == 2 and "Still waiting" in asked[1], asked
    assert f.got("Nagato").count("/compact") == 1 and "Permission request" in asked[1] and "rm x" in asked[1] and "refuse what is destructive" in asked[1], asked


def nothing_else_grants(f):
    """Two unusable answers from the supervisor, then the right words from another ship and from herself, unasked."""
    f.order("@Mutsu go", ["approve", RM])
    id = pending(f)
    f.until(lambda: len([t for t in f.got("Nagato") if "GRANT" in t]) == 2)
    for who in ("Atago", "Nagato"):
        f.order(f"@{who} go", ["say", f"GRANT {id}"])
        f.until(lambda: any(f"GRANT {id}" in b for b, in f.sql(f"SELECT body FROM messages WHERE kind='text' AND author='{f.id[who]}' ORDER BY id DESC LIMIT 1")))
        time.sleep(0.3)
        assert pending(f) == id and not f.entries("Mutsu", "answer")
    f.api(f"permissions/{id}", {"allow": False})
    f.idle()
    assert f.entries("Mutsu", "answer")[-1]["allow"] is False


def edits_in_the_worktrees_are_granted(f):
    """Not by --add-dir: with it, Claude Code runs rm in there without a word."""
    trees = f"{f.dir}/.local/share/admiralty/worktrees/repo"
    f.order("@Mutsu hello")
    f.order("@Yamato hello")
    f.idle()
    assert not [a for a in f.entries("Mutsu", "args") if "--add-dir" in a]
    theirs = f"{trees}/op{f.op}-yamato"
    os.symlink(f.repo, f"{theirs}/link")
    for tool in ("Read", "Edit", "Write"):
        for path in ("start", "new/dir/file", ".gitignore"):
            assert f.tell("Mutsu", "approve", {"tool_name": tool, "input": {"file_path": f"{theirs}/{path}"}}) == {"allow": True}, (tool, path)
    for tool, input in [("Bash", {"command": "rm -rf ../op1-yamato/src"}), ("Edit", {"file_path": f"{f.repo}/start"}), ("Write", {"file_path": f"{theirs}/link/x"}),
                        ("Write", {"file_path": f"{theirs}/../../../x"}), ("Write", {"file_path": f"{theirs}/.git"}), ("Write", {"file_path": f"{theirs}/.claude/settings.json"})]:
        n = len(f.entries("Mutsu", "answer"))
        f.order("@Mutsu go", ["approve", {"tool_name": tool, "input": input}])
        id = pending(f)
        f.api(f"permissions/{id}", {"allow": False})
        f.until(lambda: len(f.entries("Mutsu", "answer")) > n)
        f.idle()
        assert f.entries("Mutsu", "answer")[-1]["allow"] is False, (tool, input)


def a_second_daemon_leaves_the_database_alone(f):
    f.order("@Mutsu go", ["approve", RM])
    id = pending(f)
    second = subprocess.run([BIN, "serve"], env=f.env, capture_output=True, text=True, timeout=WAIT)
    assert second.returncode and "in use" in second.stderr, second
    assert pending(f) == id
    f.api(f"permissions/{id}", {"allow": False})


def text_is_no_verdict_without_the_switch(f):
    f.order("@Mutsu go", ["approve", RM])
    id = pending(f)
    f.until(lambda: any("answer_permission with id" in t for t in f.got("Nagato")))
    time.sleep(0.5)
    assert pending(f) == id and not f.entries("Mutsu", "answer")
    f.api(f"permissions/{id}", {"allow": True})
    f.idle()
    assert f.entries("Mutsu", "answer")[-1]["allow"] is True


def grow(f, tokens, calls=1):
    """@Mutsu's context at the end of a turn of so many calls; how often she was compacted so far."""
    f.order("@Mutsu work", *[["context", tokens]] * calls)
    f.idle()
    return f.got("Mutsu").count("/compact")


def compaction_as_shipped(f):
    f.tell("Nagato", "post_task", {"title": "build", "summary": "build", "assignee": "Mutsu"})
    assert [grow(f, n) for n in (1000, 30000, 45000)] == [0, 0, 1]
    f.tell("Mutsu", "complete_task", {"id": 1})
    assert [grow(f, n) for n in (1000, 30000)] == [1, 1]


def compaction_waits_for_the_end_of_an_order(f):
    assert [grow(f, n) for n in (1000, 45000)] == [0, 1]  # no order on the board: the usual threshold
    f.tell("Nagato", "post_task", {"title": "build", "summary": "build", "assignee": "Mutsu"})
    assert [grow(f, n) for n in (1000, 90000)] == [1, 1]
    f.tell("Mutsu", "complete_task", {"id": 1})
    assert f.got("Mutsu").count("/compact") == 2
    f.tell("Nagato", "post_task", {"title": "more", "summary": "more", "assignee": "Mutsu"})
    assert [grow(f, n) for n in (1000, 102000)] == [2, 3]  # the hard cap
    assert grow(f, 1000) == 3
    f.tell("Mutsu", "complete_task", {"id": 2})  # little to gain: left alone
    assert f.got("Mutsu").count("/compact") == 3


def compactions(f):
    return f.sql("SELECT why,before,after,ms FROM compactions ORDER BY id")


def compaction_by_debt(f):
    """At 50,000 tokens on the hour's cache a compaction costs 43,500, and each call adds 2,450 of debt."""
    assert [grow(f, 1000), grow(f, 50000)] == [0, 0]  # past the usual threshold, but it has cost nothing yet
    f.tell("Nagato", "post_task", {"title": "build", "summary": "build", "assignee": "Mutsu"})
    assert [grow(f, 50000, 20), grow(f, 50000, 20)] == [0, 1]  # her order is waited for: at twice the price
    assert compactions(f) == [("due", 50000, None, 200)]
    debt, price = f.sql("SELECT debt,price FROM compactions")[0]
    assert 2 * price <= debt < 3 * price and price == 43500, (debt, price)
    assert grow(f, 12000) == 1 and compactions(f)[0][2] == 12000
    f.tell("Mutsu", "complete_task", {"id": 1})
    assert [grow(f, 61000, 5), grow(f, 61000, 12)] == [1, 2]  # nobody waits any more; the first call wrote nothing to the cache
    assert [w for w, *_ in compactions(f)] == ["due", "due"]


def compaction_waits_for_the_cache_to_expire(f):
    f.tell("Nagato", "post_task", {"title": "build", "summary": "build", "assignee": "Mutsu"})
    assert [grow(f, n) for n in (1000, 45000)] == [0, 1]  # her order is waited for: as before
    f.tell("Mutsu", "complete_task", {"id": 1})
    assert [grow(f, n) for n in (1000, 45000)] == [1, 1]
    time.sleep(1.5)
    assert grow(f, 46000) == 1  # a turn began: the wait starts again
    time.sleep(2)
    assert f.got("Mutsu").count("/compact") == 1
    f.until(lambda: f.got("Mutsu").count("/compact") == 2)
    f.idle()
    assert [w for w, *_ in compactions(f)] == ["threshold", "expiry"], compactions(f)
    # Not the flagship, whose cache lasts an hour.
    f.order("@Nagato go", ["context", 1000])
    f.idle()
    f.order("@Nagato go", ["context", 45000])
    f.idle()
    assert f.got("Nagato").count("/compact") == 1


def a_closed_operation_is_not_compacted(f):
    f.tell("Nagato", "close_operation", {"summary": "done"})
    assert [grow(f, 1000), grow(f, 250000)] == [0, 0]


def compactions_are_written_down_as_shipped(f):
    assert [grow(f, n) for n in (1000, 45000, 9000)] == [0, 1, 1]
    f.api(f"operations/{f.op}/compact", {})
    f.until(lambda: len(compactions(f)) == 3)  # hers, and one of each ship
    assert ("threshold", 45000, 9000, 200) in compactions(f) and ("asked", 9000, None, 200) in compactions(f), compactions(f)


def cache_is_as_shipped(f):
    assert f.entries("Nagato", "env") == [{}]


def cache_lasts_five_minutes(f):
    assert f.entries("Nagato", "env") == [{"CLAUDE_CODE_PROMPT_CACHE_TTL": "5m"}]


def cache_follows_the_role(f):
    f.order("@Mutsu hello")
    f.idle()
    assert [f.entries(s, "env") for s in ("Nagato", "Mutsu")] == [[{"CLAUDE_CODE_PROMPT_CACHE_TTL": "1h"}], [{"CLAUDE_CODE_PROMPT_CACHE_TTL": "5m"}]]


def shell_output_is_short(f):
    assert f.entries("Nagato", "env") == [{"BASH_MAX_OUTPUT_LENGTH": "10000"}]


def switched(f, ship, what="model"):
    return [t.split()[1] for t in f.got(ship) if t.startswith(f"/{what} ")]


def models(f, ship):
    """What she was switched to, in order; first the model her process began on."""
    a = f.entries(ship, "args")[0]
    return [a[a.index("--model") + 1]] + switched(f, ship)


def post(f, to, effort="deep", **more):
    return f.tell("Nagato", "post_task", {"title": "build", "summary": "build", "assignee": to, "effort": effort, **more})["id"]


def said(f, text, to="Mutsu", **more):
    f.tell("Nagato", "send_message", {"to": to, "text": text, **more})


def climbs(f):
    return [b for b, in f.sql("SELECT body FROM messages WHERE author='system' AND body LIKE '⬆%' ORDER BY id")]


def join(f, *ships):
    for s in ships:
        f.order(f"@{s} join")
    f.idle()


def where_orders_start(f):
    """Board orders of every kind, and a message with an effort. Returns the models each ship went through."""
    join(f, "Mutsu", "Yukikaze", "Shimakaze", "Yahagi")
    first = post(f, "Mutsu")
    post(f, "Yukikaze")
    post(f, "Yukikaze", think="xhigh")
    post(f, "Shimakaze", after=[first])
    assert models(f, "Shimakaze") == ["haiku"]
    f.tell("Mutsu", "complete_task", {"id": first})
    second = post(f, "Mutsu", "light")
    f.tell("Nagato", "reassign_task", {"id": post(f, "Mutsu"), "assignee": "Yahagi"})
    said(f, "now", effort="deep")
    f.api(f"operations/{f.op}/tasks/{second}", {"assignee": "Yahagi"})
    f.idle()
    return {s: models(f, s) for s in ("Mutsu", "Yukikaze", "Shimakaze", "Yahagi")}


def orders_start_on_their_rating(f):
    got = where_orders_start(f)
    # @Mutsu closes the first one in a turn of the Admiral's, on her own model.
    assert got == {"Mutsu": ["sonnet", "opus", "sonnet", "haiku", "opus"], "Yukikaze": ["haiku", "opus"], "Shimakaze": ["haiku", "opus"],
                   "Yahagi": ["sonnet", "opus", "haiku"]}, got


def orders_start_under_their_rating(f):
    got = where_orders_start(f)
    assert got == {"Mutsu": ["sonnet", "haiku", "sonnet", "opus"], "Yukikaze": ["haiku", "sonnet", "opus"], "Shimakaze": ["haiku", "sonnet"],
                   "Yahagi": ["sonnet", "haiku"]}, got
    assert not climbs(f)


def hub_tools(f):
    r = subprocess.run([BIN, "mcp", "1", "1"], env=f.env, input='{"jsonrpc":"2.0","id":1,"method":"tools/list"}\n', capture_output=True, text=True, timeout=WAIT)
    return {t["name"]: t for t in json.loads(r.stdout)["result"]["tools"]}


def rules(f):
    a = f.entries("Nagato", "args")[0]
    return a[a.index("--append-system-prompt") + 1]


def no_ladder_as_shipped(f):
    assert "escalate" not in hub_tools(f) and "escalate" not in rules(f)
    assert "which picks the model it is worked on" in rules(f)
    assert "model the order is worked on" in hub_tools(f)["post_task"]["inputSchema"]["properties"]["effort"]["description"]


def the_ladder_is_explained(f):
    tools = hub_tools(f)
    effort = lambda t: tools[t]["inputSchema"]["properties"]["effort"]["description"]
    assert "escalate" in tools and "call escalate with the reason" in rules(f)
    assert "may climb to" in rules(f) and "which picks the model it is worked on" not in rules(f)
    assert "may climb to" in effort("post_task") and "model the order is worked on" in effort("send_message")


def stuck_she_climbs(f):
    join(f, "Mutsu")
    n = post(f, "Mutsu")
    reports = lambda: len([t for t in f.got("Nagato") if t.startswith("[Mutsu] Report:")])
    before = reports()
    assert f.tell("Mutsu", "escalate", {"reason": "the test\nstill fails"})["ok"] is True
    got = f.got("Mutsu")
    after = [t for t in got[got.index("/model opus"):] if not t.startswith("/")]
    assert models(f, "Mutsu") == ["sonnet", "opus"] and len(after) == 1 and f"Order {n} goes on" in after[0], got
    # The turn in which she escalated was the Admiral's; the one after it is reported to the order's author.
    assert reports() == before + 1
    assert climbs(f) == [f"⬆ @Mutsu climbs from sonnet to opus for order {n} (escalate): the test still fails"], climbs(f)
    # The Admiral's own words are read on her own model: the order is at its ceiling all the same.
    assert f.tell("Mutsu", "escalate", {"reason": "again"})["ok"] is False and len(climbs(f)) == 1
    f.api(f"operations/{f.op}/compact", {})
    said(f, "a finding")
    said(f, "Report: a note", effort="light")
    said(f, "an errand", effort="light")
    said(f, "another finding")
    assert models(f, "Mutsu") == ["sonnet", "opus", "sonnet", "opus", "haiku", "opus"], models(f, "Mutsu")
    f.tell("Mutsu", "complete_task", {"id": n})
    post(f, "Mutsu")
    said(f, "a finding")
    assert models(f, "Mutsu")[6:] == ["sonnet"], models(f, "Mutsu")


def a_climb_stays_in_its_order(f):
    """Not in another order of hers."""
    join(f, "Mutsu")
    first = post(f, "Mutsu")
    f.tell("Mutsu", "escalate", {"reason": "stuck"})
    post(f, "Mutsu")
    assert models(f, "Mutsu") == ["sonnet", "opus", "sonnet"], models(f, "Mutsu")
    said(f, "a finding")  # the strongest of her open orders
    assert models(f, "Mutsu")[3:] == ["opus"], models(f, "Mutsu")
    f.tell("Mutsu", "complete_task", {"id": first})
    said(f, "a finding")
    assert models(f, "Mutsu")[4:] == ["sonnet"], models(f, "Mutsu")
    again = post(f, "Mutsu")
    # Closed in the turn in which it climbed: it does not raise her any more.
    f.order("@Mutsu go", ["escalate", {"reason": "stuck"}], ["complete_task", {"id": first + 1}])
    f.idle()
    assert len(climbs(f)) == 2 and f"order {first + 1} " in climbs(f)[1] and models(f, "Mutsu")[5:] == [], (climbs(f), models(f, "Mutsu"))
    f.tell("Mutsu", "escalate", {"reason": "stuck"})
    assert models(f, "Mutsu")[5:] == ["opus"] and f"order {again} " in climbs(f)[2], (climbs(f), models(f, "Mutsu"))


def a_cleared_operation_forgets_its_climbs(f):
    join(f, "Mutsu")
    n = post(f, "Mutsu")
    f.tell("Mutsu", "escalate", {"reason": "stuck"})
    assert models(f, "Mutsu") == ["sonnet", "opus"], models(f, "Mutsu")
    f.api(f"operations/{f.op}/clear", {})
    f.idle()
    join(f, "Mutsu")
    assert post(f, "Mutsu") == n  # the number is given again
    said(f, "a finding")
    args = f.entries("Mutsu", "args")
    assert len(args) == 2 and args[1][args[1].index("--model") + 1] == "sonnet" and models(f, "Mutsu") == ["sonnet", "opus"], f.got("Mutsu")
    assert f.tell("Mutsu", "escalate", {"reason": "stuck"})["ok"] is True and models(f, "Mutsu")[2:] == ["opus"], f.got("Mutsu")


def a_climb_leaves_how_hard_she_thinks(f):
    join(f, "Mutsu")
    n = post(f, "Mutsu")
    # Asked by a message, off the board: until the next order. A climb is none.
    said(f, "think\nDO: " + json.dumps([["escalate", {"reason": "stuck"}]]), think="max")
    assert switched(f, "Mutsu", "effort") == ["high", "max"] and models(f, "Mutsu") == ["sonnet", "opus"], f.got("Mutsu")
    f.tell("Mutsu", "complete_task", {"id": n})
    assert switched(f, "Mutsu", "effort")[2:] == ["auto"], f.got("Mutsu")
    # Her own setting goes before what the order asked, climbed or not.
    n = post(f, "Mutsu")
    f.tell("Mutsu", "set_effort", {"think": "medium"})
    f.tell("Mutsu", "escalate", {"reason": "stuck"})
    said(f, "a finding")
    assert switched(f, "Mutsu", "effort")[3:] == ["high", "auto", "medium"] and models(f, "Mutsu")[2:] == ["sonnet", "opus"], f.got("Mutsu")


def the_admiral_breaks_into_a_climb(f):
    join(f, "Mutsu")
    n = post(f, "Mutsu")
    f.order("@Mutsu go", ["escalate", {"reason": "stuck"}], ["sleep", 1.5])
    f.until(lambda: f.entries("Mutsu", "answer"))
    f.order("!@Mutsu quick")
    f.idle()
    got = f.got("Mutsu")
    quick = next(i for i, t in enumerate(got) if "quick" in t)
    assert not got[quick - 1].startswith("/") and "/model opus" in got[quick + 1:-1] and f"Order {n} goes on" in got[-1], got


def an_early_report_is_kept_from_the_author_only(f):
    join(f, "Mutsu", "Yahagi")
    reports = lambda s: [t.split("Report: ", 1)[1] for t in f.got(s) if t.startswith("[Mutsu] Report:")]
    def stuck(author, words):
        """`author` writes to @Mutsu, who escalates in that turn. Returns the reports the author got of it."""
        n = len(reports(author))
        f.tell(author, "send_message", {"to": "Mutsu", "text": "how far?\nDO: " + json.dumps([["escalate", {"reason": "stuck"}], ["say", words]])})
        return reports(author)[n:]
    n = post(f, "Mutsu")
    assert stuck("Nagato", "early") == ["ok"], reports("Nagato")  # of the turn after it, on the stronger model
    assert stuck("Nagato", "no room") == ["no room"], reports("Nagato")  # nothing goes on: she must hear of it
    f.tell("Mutsu", "complete_task", {"id": n})
    post(f, "Mutsu")
    before = len(reports("Nagato"))
    assert stuck("Yahagi", "for Yahagi") == ["for Yahagi"], reports("Yahagi")
    assert reports("Nagato")[before:] == ["ok"] and len(climbs(f)) == 2, reports("Nagato")
    assert [a["ok"] for a in f.entries("Mutsu", "answer") if "note" in a] == [True, False, True], f.entries("Mutsu", "answer")


def closed_in_the_same_turn_nothing_goes_on(f):
    join(f, "Mutsu")
    n = post(f, "Mutsu")
    before = len(f.got("Nagato"))
    said(f, "how far?\nDO: " + json.dumps([["escalate", {"reason": "stuck"}], ["complete_task", {"id": n}], ["say", "closed"]]))
    assert any("[Mutsu] Report: closed" in t for t in f.got("Nagato")[before:]), f.got("Nagato")[before:]
    assert len(climbs(f)) == 1 and not any("goes on" in t for t in f.got("Mutsu")), f.got("Mutsu")
    # She wrote to the author herself in that turn: no report on top of it.
    n = post(f, "Mutsu")
    said(f, "how far?\nDO: " + json.dumps([["escalate", {"reason": "stuck"}], ["send_message", {"to": "Nagato", "text": "by hand"}],
                                           ["complete_task", {"id": n}], ["say", "twice"]]))
    got = f.got("Nagato")
    assert len(climbs(f)) == 2 and any("by hand" in t for t in got) and not any("Report: twice" in t for t in got), got


def given_away_in_the_same_turn_nothing_goes_on(f):
    """By a ship who commands, then by the Admiral on the board. The order stays at its ceiling."""
    join(f, "Mutsu", "Yahagi")
    for k, give in enumerate((lambda n: f.tell("Nagato", "reassign_task", {"id": n, "assignee": "Yahagi"}, idle=False),
                              lambda n: f.api(f"operations/{f.op}/tasks/{n}", {"assignee": "Yahagi"}))):
        n = post(f, "Mutsu")
        f.tell("Nagato", "send_message", {"to": "Mutsu", "text": "how far?\nDO: " + json.dumps([["escalate", {"reason": "stuck"}], ["sleep", 3], ["say", "early"]])}, idle=False)
        f.until(lambda: len(f.entries("Mutsu", "answer")) == k + 1)
        give(n)
        f.idle()
        assert len(climbs(f)) == k + 1 and not any("goes on" in t for t in f.got("Mutsu")), f.got("Mutsu")
        assert sum("[Mutsu] Report: early" in t for t in f.got("Nagato")) == k + 1, f.got("Nagato")
    assert models(f, "Mutsu") == ["sonnet"] and models(f, "Yahagi") == ["sonnet", "opus"], (models(f, "Mutsu"), models(f, "Yahagi"))


def twice_in_a_turn_is_one_climb(f):
    join(f, "Mutsu")
    post(f, "Mutsu")
    post(f, "Mutsu")
    f.order("@Mutsu go", ["escalate", {"reason": "a"}], ["escalate", {"reason": "b"}])
    f.until(lambda: len(f.entries("Mutsu", "answer")) == 2)
    f.idle()
    assert [a["ok"] for a in f.entries("Mutsu", "answer")] == [True, False] and len(climbs(f)) == 1


def no_room_no_climb(f):
    join(f, "Mutsu")
    assert f.tell("Mutsu", "escalate", {"reason": "no order"})["ok"] is False
    post(f, "Mutsu", "standard")
    f.tell("Mutsu", "post_task", {"title": "mine", "summary": "mine", "assignee": "Mutsu", "effort": "deep"})
    r = f.tell("Mutsu", "escalate", {"reason": "at the ceiling"})
    assert r["ok"] is False and "tell the order's author" in r["note"], r
    assert models(f, "Mutsu") == ["sonnet"], models(f, "Mutsu")
    # Begun at its ceiling: not a climb, though the Admiral's words are read on less.
    post(f, "Mutsu", think="max")
    assert f.tell("Mutsu", "escalate", {"reason": "at the ceiling"})["ok"] is False and not climbs(f)


def full_reviews(f, n):
    """@Mutsu with a deep order asks for n full reviews of her branch, one after the other."""
    join(f, "Mutsu")
    f.commit("a", f"{f.dir}/.local/share/admiralty/worktrees/repo/op{f.op}-mutsu")
    order = post(f, "Mutsu")
    reviews = lambda: [t for t in f.got("Mutsu") if "full review of your branch" in t]
    for k in range(n):
        f.tell("Mutsu", "request_review", {"summary": "all", "tests": "none"}, idle=False)
        f.until(lambda: len(reviews()) == k + 1)
        f.idle()
        yield order, reviews()[-1]


def failed_reviews_climb(f):
    seen = [(climbs(f), models(f, "Mutsu"), t, n) for n, t in full_reviews(f, 2)]
    assert seen[0][:2] == ([], ["sonnet"]), seen
    lines, now, text, n = seen[1]
    assert lines == [f"⬆ @Mutsu climbs from sonnet to opus for order {n} (reviews): 2 full reviews with findings"] and now == ["sonnet", "opus"], seen
    assert f"Order {n} goes on" in text and "start:1 broken" in text, text


def clean_reviews_do_not_climb(f):
    assert all("goes on" not in t for _, t in full_reviews(f, 2)) and not climbs(f) and models(f, "Mutsu") == ["sonnet"]


def failed_reviews_as_shipped(f):
    assert all("goes on" not in t for _, t in full_reviews(f, 2)) and not climbs(f)
    # The Admiral's turns on her own model, the reports on the order's.
    assert models(f, "Mutsu") == ["sonnet", "opus", "sonnet", "opus", "sonnet", "opus"], models(f, "Mutsu")


ALL = {f"ADMIRALTY_{k}": "1" for k in ("NAMED_NO_START", "SHORT_TOOLS", "ONE_CALL_VERDICT", "COMPACT_ON_ORDER_END", "COMPACT_BY_DEBT", "COMPACT_AT_EXPIRY",
                                       "CACHE_5M", "CACHE_BY_ROLE", "SMALL_OUTPUT")}

# Each test, with the switches its daemon runs with.
TESTS = [(cache_is_as_shipped, {}), (cache_lasts_five_minutes, {"ADMIRALTY_CACHE_5M": "1"}),
         (cache_follows_the_role, {"ADMIRALTY_CACHE_BY_ROLE": "1"}), (shell_output_is_short, {"ADMIRALTY_SMALL_OUTPUT": "1"}),
         (compaction_by_debt, {"ADMIRALTY_COMPACT_BY_DEBT": "1"}), (compaction_by_debt, {"ADMIRALTY_COMPACT_BY_DEBT": "1", "ADMIRALTY_COMPACT_ON_ORDER_END": "1"}),
         (a_closed_operation_is_not_compacted, {"ADMIRALTY_COMPACT_BY_DEBT": "1"}), (compactions_are_written_down_as_shipped, {}),
         (compaction_waits_for_the_cache_to_expire, {"ADMIRALTY_COMPACT_AT_EXPIRY": "1", "ADMIRALTY_COMPACT_EXPIRY_S": "3"}),
         (model_is_kept, ALL), (steps_are_reviewed_once, {**ALL, "FAKE_OFFICER_S": "2"}), (spending_is_recorded, ALL),
         (compaction_as_shipped, {}), (compaction_waits_for_the_end_of_an_order, {"ADMIRALTY_COMPACT_ON_ORDER_END": "1"}),
         (a_text_verdict_grants, {**ON, "FAKE_VERDICTS": '["GRANT {id}"]'}),
         (a_message_at_the_end_of_a_turn_keeps_its_marks, {**ON, "FAKE_VERDICTS": '["GRANT {id}"]'}),
         (a_loose_verdict_does_not, {**ON, "FAKE_VERDICTS": '["I would GRANT {id}", "REFUSE {id}: no need"]'}),
         (a_reminder_after_a_compaction_repeats_the_request, {**ON, "FAKE_JUDGE_CONTEXT": "50000", "FAKE_VERDICTS": '["hm", "REFUSE {id}: no need"]'}),
         (nothing_else_grants, {**ON, "FAKE_VERDICTS": '["**GRANT {id}**", "GRANT {id} but be careful"]'}),
         (text_is_no_verdict_without_the_switch, {"FAKE_VERDICTS": '["GRANT {id}"]'}),
         (edits_in_the_worktrees_are_granted, {}), (a_second_daemon_leaves_the_database_alone, {}), (tools_are_as_shipped, {}), (tools_are_few, {"ADMIRALTY_SHORT_TOOLS": "1"}), (every_named_ship_is_started, {}), (named_ships_are_not_started, {"ADMIRALTY_NAMED_NO_START": "1"}), (a_rebased_step_is_reviewed_from_the_main_line, {}), (a_report_arrives_whole, {}), (a_request_does_not_lose_the_report, {}), (model_is_kept, {}), (an_effort_ends_with_its_order, {}), (a_light_model_does_not_judge, {**ON, "FAKE_VERDICTS": '["GRANT {id}"]'}), (spending_is_recorded, {}),
         (steps_are_reviewed_once, {"FAKE_OFFICER_S": "2"})]
LADDER = {"ADMIRALTY_LADDER": "1"}
FAULTS = {"FAKE_OFFICER_SAYS": "1. high start:1 broken"}
# The ladder changes nothing that these check.
TESTS += [(test, {**env, **LADDER}) for test, env in TESTS]
TESTS += [(orders_start_on_their_rating, {}), (orders_start_under_their_rating, LADDER), (no_ladder_as_shipped, {}), (the_ladder_is_explained, LADDER),
          (stuck_she_climbs, LADDER), (stuck_she_climbs, {**ALL, **LADDER}), (a_climb_stays_in_its_order, LADDER), (a_climb_leaves_how_hard_she_thinks, LADDER),
          (the_admiral_breaks_into_a_climb, LADDER), (an_early_report_is_kept_from_the_author_only, LADDER), (twice_in_a_turn_is_one_climb, LADDER), (closed_in_the_same_turn_nothing_goes_on, LADDER),
          (given_away_in_the_same_turn_nothing_goes_on, LADDER), (a_cleared_operation_forgets_its_climbs, LADDER),
          (no_room_no_climb, LADDER), (failed_reviews_climb, {**LADDER, **FAULTS}), (clean_reviews_do_not_climb, LADDER),
          (clean_reviews_do_not_climb, {**LADDER, "FAKE_OFFICER_SAYS": "SURVIVE: none\nDISMISSED: 1. a guard upstream"}),
          (failed_reviews_as_shipped, FAULTS)]


def run(test, env):
    f, name = None, test.__name__ + (" (all switches on)" if ALL.items() <= env.items() else "") + (" (ladder)" if LADDER.items() <= env.items() else "")
    try:
        f = Fleet(**env)
        test(f)
        return name, None
    except Exception:
        return name, traceback.format_exc() + (open(f.log).read()[-3000:] if f else "")
    finally:
        if f:
            f.stop()
            shutil.rmtree(f.dir)


if __name__ == "__main__":
    chosen = [t for t in TESTS if not sys.argv[1:] or t[0].__name__ in sys.argv[1:]]
    with concurrent.futures.ThreadPoolExecutor(max(4, (os.cpu_count() or 4) // 2)) as pool:
        results = list(pool.map(lambda t: run(*t), chosen))
    for name, why in results:
        print("ok  " if why is None else "FAIL", name, why or "")
    sys.exit(any(why for _, why in results))
