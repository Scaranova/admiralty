"""The harness end to end with the fake claude: side B goes through the real Admiralty daemon. No tokens are spent."""

import argparse
import concurrent.futures
import contextlib
import io
import json
import os
import re
import shutil
import signal
import socket
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
import types
import unittest
import unittest.mock
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "lib"))
import fixture
import measure
import shim
import sides

sys.path.insert(0, str(HERE.parent))
import tb

REAL_ROOT = Path(os.environ.get("TB_ROOT", Path.home() / ".local/share/tb"))
# The roots of the tests are in /var/tmp: a run may write in /tmp, and its results must stay out of its reach.
LIVE = Path.home() / ".local/share/admiralty"


def go(key, side, behaviour="", *more):
    """One run in a root of its own: (exit code, record, results folder, output)."""
    root = Path(tempfile.mkdtemp(prefix="tb-test-", dir="/var/tmp"))
    case = fixture.cases()[key]
    solution = fixture.part(case, "solution")
    work = any((solution / n).exists() for n in ("files", "edits.json"))
    behaviour = behaviour or ""
    (root / "plan.json").write_text(json.dumps({"solution": str(solution), "answers": fixture.solution_answers(case), "behaviour": behaviour, "work": work, "probe": case.get("probe"),
                                                **({"ships": case["ships"], "effort": "deep"} if "ships" in case else {})}))
    if side != "plain":
        (root / "build").symlink_to(REAL_ROOT / "build")
    if behaviour == "stuck":
        threading.Thread(target=kill_helpers, args=(root,), daemon=True).start()
    done = subprocess.run([sys.executable, str(HERE.parent / "tb.py"), "run", key, side, "--claude", str(HERE / "fake_claude.py"), "--quiet", "1.5", *more],
                          env=os.environ | {"TB_ROOT": str(root), "FAKE_PLAN": str(root / "plan.json")}, capture_output=True, text=True, timeout=60)
    found = list((root / "results").glob("*/run.json"))
    if not found:
        raise AssertionError(done.stdout + done.stderr)
    return done.returncode, json.loads(found[0].read_text()), found[0].parent, done.stdout + done.stderr


def kill_helpers(root):
    """What the daemon's timeout does to a review process: the shim is killed outright and cannot note its end."""
    limit, done = time.time() + 45, set()
    while time.time() < limit:
        for path in root.glob("results/*/procs/*/meta.json"):
            if path not in done and json.loads(path.read_text())["kind"] == "one-shot" and (path.parent / "stdin.log").exists():
                done.add(path)
                os.kill(int(path.parent.name.rpartition("-")[2]), signal.SIGKILL)
        time.sleep(0.1)


# All at once: each has its own root, port, database and collector.
PLANS = {
    "A2": ("2", "plain"), "B2": ("2", "before"), "A5": ("5", "plain"), "B5": ("5", "before"), "B1": ("1", "before"), "A6": ("6", "plain"),
    "B3auto": ("3", "before", "", "--auto"), "B1flag": ("1", "before", "", "--auto", "--flagship", "sonnet"), "P1": ("p1", "before"), "P2": ("p2", "before"), "P3": ("p3", "before"),
    "Bswitch": ("1", "other", "", "--build", "other=3e5c143,ADMIRALTY_TEST_SWITCH=1"),
    "C2": ("2", "after"), "Cp1": ("p1", "after"),       # the after build of builds.json, with its switches
    "CF3": ("F3", "after"), "AF3": ("F3", "plain"), "CF4": ("F4", "after", "", "--stage", "pilot"),
    "Aask": ("1", "plain", "ask"), "Bask": ("1", "before", "ask"),
    "Ahang": ("1", "plain", "hang", "--minutes", "0.1"), "Bhang": ("1", "before", "hang", "--minutes", "0.1"),
    "Aspend": ("1", "plain", "spend"), "Bspend": ("1", "before", "spend"), "Aerror": ("1", "plain", "error"), "Berror": ("1", "before", "error"),
    "Bbranch": ("2", "before", "branch"), "Bstuck": ("2", "before", "stuck", "--minutes", "0.6"), "Bchatter": ("2", "before", "chatter"),
    "Alost": ("1", "plain", "lost"), "Blost": ("1", "before", "lost"), "Adie": ("1", "plain", "die"),
    "Aother": ("1", "plain", "othermodel"), "Bother": ("1", "before", "othermodel"), "Anoprice": ("1", "plain", "noprice"),
    "Cwedge": ("2", "after", "wedge", "--minutes", "0.3"), "CcutF3": ("F3", "after", "cut", "--minutes", "0.3"),
}


class Runs(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.live = cls.listing()
        with concurrent.futures.ThreadPoolExecutor(7) as pool:
            jobs = {name: pool.submit(go, *plan) for name, plan in PLANS.items()}
        cls.jobs = jobs
        # TB_KEEP=1 keeps the runs, to look into a failure.
        for job in jobs.values() if not os.environ.get("TB_KEEP") else []:
            if not job.exception():
                cls.addClassCleanup(shutil.rmtree, job.result()[2].parent.parent, ignore_errors=True)

    @staticmethod
    def listing():
        return sorted(str(p) for part in ("worktrees", "worktrees/*", "reviews/*") for p in LIVE.glob(part))

    def same_calls(self, folder):
        """The calls the harness counted are those the fake made, one by one, by their request ids."""
        counted = [json.loads(line)["request"] for line in (folder / "calls.jsonl").read_text().splitlines()]
        made = [line.split()[1] for p in folder.glob("procs/*/stderr.log") for line in p.read_text().splitlines() if line.startswith("call ")]
        self.assertEqual(sorted(counted), sorted(made))
        self.assertGreater(len(made), 0)

    def run_of(self, name):
        code, record, folder, output = self.jobs[name].result()
        self.assertEqual(code == 0, record["passed"], output)
        return record, folder

    def good(self, name):
        record, folder = self.run_of(name)
        self.assertTrue(record["passed"], json.dumps({k: record[k] for k in ("status", "reason", "checks", "notes")}, indent=1))
        self.assertEqual(record["invalid"], [])
        self.same_calls(folder)
        self.assertEqual((record["differences"], record["processes_without_calls"], record["unsplit_calls"], record["swept"]), ({}, [], 0, 0))
        return record, folder

    def test_plain_session(self):
        record, folder = self.good("A2")
        self.assertEqual((record["total"]["calls"], record["processes"], record["ships"], record["agent_turns"]), (1, 1, 0, 1))
        self.assertEqual(record["permissions"], {"allowed": 1, "refused": 0})
        self.assertAlmostEqual(record["total"]["usd"], (3 * 4 + 1000 * 8 + 100 * 20) / 1e6)
        self.assertNotIn("example.invalid", (folder / "calls.jsonl").read_text())

    def test_fleet_counts_every_process(self):
        record, folder = self.good("B2")
        # Flagship and Yamato, five review processes, the name; the usage probe apart.
        self.assertEqual({k: v["calls"] for k, v in record["kinds"].items()}, {"ship": 7, "one-shot": 5, "name": 1})
        self.assertEqual((record["ships"], record["processes"], record["probe"]["calls"]), (2, 8, 1))
        self.assertEqual([m["ok"] for m in record["merges"]], [True])
        self.assertEqual(record["orders_left_open"], 0)

    def test_a_ship_stuck_on_compact_leaves_the_proof(self):
        record, folder = self.run_of("Cwedge")
        self.assertEqual(record["status"], "time limit")
        states = json.loads((folder / "states.json").read_text())
        self.assertIn((1, "thinking"), [(s["ship"], s["state"]) for s in states])
        with sqlite3.connect(folder / "bench.db") as db:
            paused = json.loads(db.execute("SELECT body FROM pause").fetchone()[0])
        flagship = next(s for s in paused["ships"] if s["ship"] == 1)
        self.assertTrue(any("Still on it." in line for line in flagship["orders"]), flagship)
        self.assertNotIn("Still on it.", "".join(p.read_text() for p in folder.glob("procs/*/stdin.log")))

    def test_the_pin_holds_whatever_the_orders_say(self):
        record, folder = self.run_of("B2")
        kinds = {p["proc"]: p for p in measure.processes(folder)}
        for call in map(json.loads, (folder / "calls.jsonl").read_text().splitlines()):
            if kinds[call["proc"]]["kind"] in ("ship", "one-shot"):
                self.assertEqual((call["model"], call["effort"]), ("claude-opus-5-6", "medium"))
        yamato = next(p for p in kinds.values() if p["ship"] == 2)
        self.assertEqual(yamato["asked"][yamato["asked"].index("--model") + 1], "haiku")

    def test_auto_leaves_the_choice_to_admiralty(self):
        record, _ = self.good("B3auto")
        self.assertEqual(record["setting"]["model"], "free choice")
        self.assertIn("ship: claude-haiku-5-5 low", record["efforts"])
        self.assertIn("one-shot: claude-sonnet-5-6 medium", record["efforts"])

    def test_the_flagship_alone_starts_from_another_model(self):
        record, _ = self.good("B1flag")
        self.assertEqual((record["setting"]["flagship"], record["fleet"]["Nagato"], record["fleet"]["Yamato"]), ("sonnet", "sonnet", "opus"))
        self.assertEqual({p.split()[1] for p in record["efforts"] if p.startswith("ship: ")}, {"claude-sonnet-5-6"})
        self.assertNotIn("flagship", self.good("B3auto")[0]["setting"])

    def test_long_conversation_and_compaction(self):
        self.assertEqual(self.good("A5")[0]["compactions"], 0)
        record, _ = self.good("B5")
        self.assertEqual(len(record["turns"]), 12)
        self.assertGreater(record["compactions"], 3)
        self.assertEqual(record["sources"]["compact"]["calls"], record["compactions"])

    def test_other_cases(self):
        self.good("A6")
        self.assertEqual(self.good("B1")[0]["merges"], [])

    def test_questions_get_the_stock_answer(self):
        for name in ("Aask", "Bask"):
            self.assertEqual(self.good(name)[0]["questions"], 1)

    def test_limits_and_errors_fail_the_run(self):
        for side in "AB":
            for name, status in (("hang", "time limit"), ("spend", "spend limit"), ("error", "error")):
                record, folder = self.run_of(side + name)
                self.assertEqual((record["status"], record["passed"]), (status, False), record["reason"])
                self.assertEqual(sides.tagged(record["tag"]), [])
        self.assertGreater(self.run_of("Bspend")[0]["total"]["usd"], 15)

    def test_turns_are_divided_by_what_they_were_for(self):
        record, _ = self.good("B2")
        self.assertEqual(record["requests"], {"total": 1, "by_ships": 1, "by_user": 0, "refused": 0})
        purposes = {k: v["calls"] for k, v in record["purposes"].items()}
        # One turn to grant the request; its closing words come back to Yamato in the baseline.
        self.assertEqual({k: purposes.get(k) for k in ("supervision", "echo", "review", "name")}, {"supervision": 1, "echo": 1, "review": 5, "name": 1})
        self.assertEqual(sum(purposes.values()), record["total"]["calls"])
        self.assertEqual(set(self.good("A2")[0]["purposes"]), {"work"})
        self.assertIn("compaction", self.good("B5")[0]["purposes"])

    def test_the_probes_set_off_their_mechanism(self):
        self.assertEqual(self.good("P1")[0]["mechanisms"]["permission"], 2)
        record, _ = self.good("P2")
        self.assertEqual((record["mechanisms"]["switch"], record["setting"]["model"]), (1, "free choice"))
        self.assertGreater(record["model_changes_inside_orders"], 0)     # what the baseline does wrong
        self.assertEqual(self.good("P3")[0]["mechanisms"]["checkpoint"], 2)
        self.assertEqual(self.good("B2")[0]["mechanisms"], {"permission": 1, "switch": 0, "checkpoint": 0})

    def test_unusable_figures_make_the_run_invalid(self):
        for name, words in (("Aother", "a model outside the plan: claude-opus-5-5"), ("Bother", "a model outside the plan: claude-opus-5-5"),
                            ("Anoprice", "no price for claude-future-9")):
            record, folder = self.run_of(name)
            self.assertEqual((record["status"], record["passed"]), ("invalid", False))
            self.assertIn(words, record["invalid"][0])
            self.same_calls(folder)     # kept all the same

    def test_a_branch_of_no_ship_is_skipped_and_noted(self):
        record, _ = self.good("Bbranch")
        self.assertEqual([m["branch"].rpartition("-")[2] for m in record["merges"]], ["yamato"])
        self.assertEqual([n.split()[-1] for n in record["notes"]], ["admiralty/op10001-yamato-fix"])

    def test_a_helper_that_was_killed_does_not_hold_the_run(self):
        record, folder = self.run_of("Bstuck")
        self.assertEqual((record["status"], record["passed"], record["invalid"]), ("finished", True, []), record["reason"])
        self.assertTrue([p for p in measure.processes(folder) if p["kind"] == "one-shot" and p["end"] is None])
        self.assertTrue(any(why[0] == "one-shot" for why in record["unchecked"].values()))      # and it says so

    def test_a_run_held_back_by_the_message_limit_is_not_an_ordinary_one(self):
        record, _ = self.run_of("Bchatter")
        self.assertEqual((record["status"], record["passed"]), ("message limit", False), record["reason"])

    def test_the_version_of_the_harness_is_recorded(self):
        commit = subprocess.run(["git", "-C", str(HERE), "rev-parse", "HEAD"], capture_output=True, text=True, check=True).stdout
        self.assertTrue(commit.startswith(self.run_of("A2")[0]["harness"].split()[0]))

    def test_figures_that_differ_make_the_run_invalid(self):
        for name in ("Alost", "Blost"):
            record, _ = self.run_of(name)
            self.assertTrue(record["differences"])
            self.assertIn("differ from what", record["invalid"][0])

    def test_a_session_that_dies_leaves_its_record(self):
        record, folder = self.run_of("Adie")
        self.assertEqual((record["status"], record["passed"], record["broken"], record["total"]["calls"]), ("error", False, [], 1))
        self.assertEqual([why[1] for why in record["unchecked"].values()], ["ended without a total"])

    def test_the_first_call_of_each_process_is_recorded(self):
        for name, count in (("A2", 1), ("B2", 8)):
            record, _ = self.good(name)
            self.assertEqual((len(record["first_calls"]), record["processes"]), (count, count))
            self.assertAlmostEqual(record["claude_usd"], record["total"]["usd"], 5)

    def test_the_build_and_its_switches_are_recorded_and_reach_it(self):
        record, folder = self.good("Bswitch")
        self.assertEqual((record["build"]["label"], record["build"]["switches"]), ("other 3e5c143 +TEST_SWITCH", {"ADMIRALTY_TEST_SWITCH": "1"}))
        self.assertEqual(record["build"]["commit"], self.run_of("B1")[0]["build"]["commit"])

    def test_the_switches_reach_the_after_build_and_no_other(self):
        known = json.loads((HERE.parent / "builds.json").read_text())
        given = known["after"]["switches"]
        self.assertEqual(known["poc"]["switches"], given | {"ADMIRALTY_LADDER": "1"})      # the only difference between the two
        for name in ("A2", "B2"):
            self.assertEqual([p["switch_env"] for p in measure.processes(self.run_of(name)[1]) if p["switch_env"]], [])
        record, folder = self.good("C2")
        self.assertEqual(record["build"]["switches"], given)
        for proc in measure.processes(folder):
            ttl = {"CLAUDE_CODE_PROMPT_CACHE_TTL": "5m"} if proc["kind"] == "ship" else {}
            self.assertEqual(proc["switch_env"], given | ttl, proc["kind"])
            if proc["kind"] == "ship":
                self.assertIn("--tools", proc["asked"])

    def test_every_variable_of_the_daemon_is_noted_without_its_key(self):
        seen = shim.variables({"ADMIRALTY_LADDER": "1", "ADMIRALTY_OP_BUDGET_USD": "5", "ADMIRALTY_CREW": "7/4/1", "ADMIRALTY_HUB_KEY": "secret", "HOME": "/x", "CLAUDE_CODE_PROMPT_CACHE_TTL": "5m"})
        self.assertEqual(seen, {"switch_env": {"ADMIRALTY_LADDER": "1", "ADMIRALTY_OP_BUDGET_USD": "5", "CLAUDE_CODE_PROMPT_CACHE_TTL": "5m"},
                                "own_env": {"ADMIRALTY_CREW": "7/4/1", "ADMIRALTY_HUB_KEY": "(set)"}})

    def test_an_order_is_followed_from_its_rating_to_what_it_cost(self):
        record, folder = self.good("CF3")
        self.assertEqual((record["setting"]["model"], record["series"], record["orders_min"], record["orders_met"], record["flagship_edits"]), ("free choice", "flex", 1, True, 0))
        self.assertEqual((record["fleet"]["Nagato"], record["fleet"]["Mutsu"], record["fleet"]["Yukikaze"]), ("opus", "sonnet", "haiku"))
        self.assertEqual((record["score"][0], record["window_used"]), (record["score"][1], 10))
        self.assertEqual(set(record["setting"]["user"]), {"model", "effortLevel"})
        [order] = record["orders"]
        self.assertEqual([order[k] for k in ("ship", "own", "author", "status", "effort", "think", "climbs", "sent_back", "raised_by_message")],
                         ["Mutsu", "sonnet", "Nagato", "done", "deep", "low", [], 0, 0])
        # As 1.1.0 does: a deep order of a Sonnet ship is worked on Opus.
        self.assertEqual((order["started_on"], list(order["models"])), ("claude-opus-5-6", ["claude-opus-5-6"]))
        self.assertGreater(order["total"]["calls"], 0)
        self.assertLess(order["total"]["usd"], record["total"]["usd"])

    def test_a_run_cut_before_its_order_was_done_has_still_handed_it_out(self):
        record, _ = self.run_of("CcutF3")
        self.assertEqual((record["status"], record["invalid"]), ("time limit", []), record["reason"])
        self.assertEqual((record.get("orders_given"), record["orders_handed_out"], record["orders_met"], tb.met(record)), (1, 0, False, True))

    def test_a_plain_session_gets_the_work_without_the_orders(self):
        record, folder = self.good("AF3")
        [session] = measure.processes(folder)
        self.assertEqual([t["text"] for t in session["turns"]], fixture.cases()["F3"]["plain_turns"])
        self.assertEqual((record["orders_min"], record["fleet"]), (None, None))

    def test_a_run_without_orders_has_not_met_what_its_case_is_for(self):
        record, _ = self.good("CF4")
        self.assertEqual((record["orders"], record["orders_met"], record["score"], record["setting"]["stage"]), ([], False, [9, 9], "pilot"))

    def test_a_verdict_in_one_line_counts_as_supervision(self):
        record, folder = self.good("Cp1")
        flagship = next(p for p in measure.processes(folder) if p["ship"] == 1)
        self.assertIn("GRANT ", " ".join(t for _, t in flagship["texts"]))
        self.assertEqual(record["purposes"]["supervision"]["calls"], 1)
        self.assertEqual(record["mechanisms"]["permission"], 1)

    def test_nothing_reaches_the_live_instance(self):
        self.assertEqual(self.listing(), self.live)
        _, folder = self.run_of("B2")
        home = folder.parent.parent / "work" / folder.name / "home/.local/share/admiralty"
        self.assertTrue(list(home.glob("worktrees/*/*-yamato")))
        self.assertTrue(list(home.glob("reviews/*-yamato.diff")))

    def test_report_and_hand_check(self):
        _, folder = self.run_of("B2")
        env = os.environ | {"TB_ROOT": str(folder.parent.parent)}
        shown = subprocess.run([sys.executable, str(HERE.parent / "tb.py"), "show", folder.name], env=env, capture_output=True, text=True, check=True).stdout
        self.assertNotIn("DIFFERS", shown)
        table = subprocess.run([sys.executable, str(HERE.parent / "tb.py"), "report"], env=env, capture_output=True, text=True, check=True).stdout
        self.assertIn("| Passed | 1/1 |", table)
        self.assertIn("| First of the run | before 3e5c143 | 1 | 0 | 0 | 1,000 |", table)
        self.assertIn("matched", shown)


class Suite(unittest.TestCase):
    """Stopping and going on again, through the command line."""

    def setUp(self):
        self.root = Path(tempfile.mkdtemp(prefix="tb-test-", dir="/var/tmp"))
        self.addCleanup(shutil.rmtree, self.root, ignore_errors=True)
        (self.root / "build").symlink_to(REAL_ROOT / "build")

    def suite(self, *more, sides="plain,before,before-auto", behaviour="", window=10):
        case = fixture.cases()["1"]
        (self.root / "plan.json").write_text(json.dumps({"answers": fixture.solution_answers(case), "behaviour": behaviour,
                                                         "work": False, "probe": None, "window": window}))
        done = subprocess.run([sys.executable, str(HERE.parent / "tb.py"), "suite", "--cases", "1", "--sides", sides, "--claude", str(HERE / "fake_claude.py"),
                               "--quiet", "1", *more], env=os.environ | {"TB_ROOT": str(self.root), "FAKE_PLAN": str(self.root / "plan.json")},
                              capture_output=True, text=True, timeout=60)
        self.assertNotIn("Traceback", done.stderr)
        return done.returncode, done.stdout + done.stderr

    def records(self):
        return [json.loads(p.read_text()) for p in sorted((self.root / "results").glob("*/run.json"), key=lambda p: p.stat().st_mtime)]

    def test_it_stops_at_a_limit_and_goes_on_where_it_stopped(self):
        self.assertEqual(self.suite("--yes", sides="plain")[0], 0)
        code, text = self.suite("--yes", behaviour="limit")
        self.assertEqual(code, 1)
        self.assertIn("3 runs planned, 1 already done", text)
        self.assertIn("2 runs left", text)
        self.assertIn("suite --cases 1 --sides plain,before,before-auto", text)     # how to go on
        first, cut = self.records()                                                 # before-auto was not started
        self.assertEqual((cut["side"], cut["status"], cut["passed"]), ("before", "rate limit", False))
        self.assertIn("cut by a limit of the account", cut["invalid"][0])
        self.assertGreater(cut["total"]["calls"], 0)                                # its data is kept
        code, text = self.suite("--yes")
        self.assertEqual((code, len(self.records())), (0, 4), text)
        code, text = self.suite("--yes")
        self.assertEqual((code, len(self.records())), (0, 4), text)
        self.assertIn("3 runs planned, 3 already done", text)

    def test_each_side_starts_in_turn(self):
        for runs in (1, 3):
            text = self.suite("--runs", str(runs), "--cases", "1,2,3", sides="plain,before,before-auto")[1]
            plan = [line.split()[-1] for line in text.splitlines() if re.match(r"\d-\w+ +\S+$", line)]
            first = plan[::3]
            self.assertEqual((len(plan), sorted(first)), (9 * runs, sorted(["plain", "before", "before-auto"] * runs)), text)
            for case in range(3):       # and with three runs, within each case too
                self.assertEqual(len(set(first[case::3])), runs)

    def test_a_refused_request_that_was_tried_again_counts_too(self):
        code, text = self.suite("--yes", sides="plain", behaviour="429")
        self.assertEqual((code, self.records()[0]["status"]), (1, "rate limit"), text)
        self.assertIn("429", self.records()[0]["invalid"][0])

    def test_a_plain_session_that_meets_the_limit(self):
        self.assertEqual(self.suite("--yes", sides="plain,before", behaviour="limit")[0], 1)
        self.assertEqual([(r["side"], r["status"], bool(r["invalid"])) for r in self.records()], [("plain", "rate limit", True)])

    def test_no_run_starts_when_the_window_is_nearly_full_or_unknown(self):
        for window, words in ((85, "85 % of the 5-hour window is used"), (None, "cannot be read")):
            code, text = self.suite("--yes", sides="plain", window=window)
            self.assertEqual((code, self.records()), (1, []), text)
            self.assertIn(words, text)
        self.assertEqual(self.suite("--yes", sides="plain", window=84)[0], 0)
        self.assertEqual(self.suite("--yes", "--window-checked", "--runs", "2", sides="plain", window=None)[0], 0)
        self.assertEqual(len(self.records()), 2)

    def test_a_harness_killed_outright_leaves_a_record_and_no_process(self):
        (self.root / "plan.json").write_text(json.dumps({"answers": [""], "behaviour": "spend", "work": False, "probe": None}))
        run = lambda side: subprocess.Popen([sys.executable, str(HERE.parent / "tb.py"), "run", "1", side, "--claude", str(HERE / "fake_claude.py"), "--usd", "100"],
                                            env=os.environ | {"TB_ROOT": str(self.root), "FAKE_PLAN": str(self.root / "plan.json")}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        for side, sign, reason in (("before", signal.SIGKILL, tb.KILLED), ("plain", signal.SIGTERM, "stopped by hand")):
            process = run(side)
            limit = time.time() + 30
            while time.time() < limit and not any(p.read_text() for p in (self.root / "results").glob(f"*-{side}/calls.jsonl")):
                time.sleep(0.1)
            process.send_signal(sign)
            process.wait(40)
            record = next(r for r in self.records() if r["side"] == side)
            self.assertEqual((record["status"], record["reason"], bool(record["invalid"])), ("interrupted", reason, True))
            limit = time.time() + 15
            while time.time() < limit and any(b"serve" in Path(f"/proc/{p}/cmdline").read_bytes() for p in sides.tagged(record["tag"])):
                time.sleep(0.1)
            self.assertFalse([p for p in sides.tagged(record["tag"]) if b"serve" in Path(f"/proc/{p}/cmdline").read_bytes()])
            sides.sweep(record["tag"])
        shown = subprocess.run([sys.executable, str(HERE.parent / "tb.py"), "report"], env=os.environ | {"TB_ROOT": str(self.root)}, capture_output=True, text=True, check=True).stdout
        self.assertIn("(20.", shown.replace("USD): " + tb.KILLED, "", 0))       # what the killed one had spent is still told

    def test_a_fault_of_the_harness_leaves_a_record_and_stops_the_suite(self):
        blamed = "import sys; sys.path.insert(0, %r); sys.path.insert(0, %r); import tb, sides, fixture\n" % (str(HERE.parent), str(HERE.parent / "lib"))
        for number, fault in enumerate(("sides.Plain.turn = lambda *_: {}['x']", "fixture.confined_check = lambda *_: 1 / 0", "fixture.make = lambda *_: 1 / 0"), 1):
            (self.root / "plan.json").write_text(json.dumps({"answers": ["x"], "behaviour": "", "work": False, "probe": None}))
            done = subprocess.run([sys.executable, "-c", blamed + fault + "\nsys.argv[0] = 'tb.py'; sys.exit(tb.main())", "suite", "--cases", "1", "--sides", "plain", "--runs", "3",
                                   "--claude", str(HERE / "fake_claude.py"), "--quiet", "1", "--yes"],
                                  env=os.environ | {"TB_ROOT": str(self.root), "FAKE_PLAN": str(self.root / "plan.json")}, capture_output=True, text=True, timeout=60)
            self.assertIn("says nothing about its side", done.stderr, done.stdout)
            self.assertEqual(len(self.records()), number)
            self.assertIn("the harness failed", self.records()[-1]["invalid"][0])

    def test_only_a_run_of_the_same_kind_is_skipped(self):
        case, setting = fixture.cases()["1"], {"model": "m", "effort": "e", "models": tb.MODELS, "claude": "2.1", "case": "digest", "tmp": "open", "output": "open"}
        build = {"commit": "abc", "sha256": "x", "switches": {}}
        item = {"case": case, "side": "after", "setting": setting, "identity": tb.identity(build)}
        run = {"case": case["name"], "side": "after", "setting": setting, "build": build, "status": "finished", "invalid": [], "passed": False}
        self.assertEqual(tb.remaining([item], [run]), [])
        self.assertEqual(len(tb.remaining([item] * 3, [run])), 2)
        for change in ({"setting": setting | {"model": "n"}}, {"setting": setting | {"effort": "f"}}, {"setting": setting | {"claude": "2.2"}},
                       {"setting": setting | {"case": "other"}}, {"setting": {k: v for k, v in setting.items() if k != "tmp"}}, {"setting": {k: v for k, v in setting.items() if k != "output"}}, {"build": build | {"commit": "abd"}}, {"build": build | {"switches": {"ADMIRALTY_X": "1"}}},
                       {"side": "before"}, {"case": "2-bugfix"}, {"invalid": ["bad"]}, {"status": "error"}):
            self.assertEqual(len(tb.remaining([item], [run | change])), 1, change)
        # The output folder is the ships': a plain run from before it was opened still stands.
        closed = {k: v for k, v in setting.items() if k != "output"}
        plain = {"side": "plain", "identity": None}
        self.assertEqual(tb.remaining([item | plain], [run | {"side": "plain", "build": None, "setting": closed}]), [])


class Tables(unittest.TestCase):
    """The tables on made-up records."""

    def record(self, side, usd, **more):
        build = None if side == "plain" else {"label": side + " abc", "sha256": more.pop("sha", side)}
        tokens = {**dict.fromkeys(measure.TOKENS, 10), "calls": 3, "usd": usd}
        return {"id": f"{side}-{usd}", "case": "2-bugfix", "side": side, "build": build, "probe_of": None, "invalid": [], "status": "finished", "reason": "",
                "passed": True, "seconds": 60, "agent_turns": 1, "ships": 0, "processes": 1, "compactions": 0, "refused_writes": 0, "shell_commands": 1, "checks": [], "efforts": [],
                "total": tokens, "models": {"claude-opus-5-6": tokens}, "purposes": {"work": tokens}, "probe": tokens, "unchecked": {}, "claude_usd": usd,
                "first_calls": [{"kind": "session" if side == "plain" else "ship", "ship": None, "resumed": False, "read": 0 if side == "plain" else 900, "write": 50}], "settings_untouched": True, "config_added": [], "harness": "abc",
                "requests": {"total": 1, "by_ships": 1, "by_user": 0, "refused": 0},
                "setting": {"model": "claude-opus-5-6", "effort": "medium", "models": {}, "claude": "2.1", "case": "x"}} | more

    def three(self):
        return [self.record(s, usd) for s, values in (("after", (1.8, 1.9, 2.0)), ("plain", (1.0, 1.1, 1.2)), ("before", (2.0, 2.1, 2.2))) for usd in values]

    def test_three_columns_and_the_three_differences(self):
        text = tb.tables(self.three())
        self.assertIn("|  | plain | before abc | after abc |", text)
        self.assertIn("| USD | 1.100 (1.000-1.200) | 2.100 (2.000-2.200) | 1.900 (1.800-2.000) |", text)
        self.assertIn("|  | plain → before abc | plain → after abc | before abc → after abc |", text)
        self.assertIn("| USD | +90.9 % | +72.7 % | -9.5 % (overlap) |", text)

    def test_different_runs_are_never_put_together(self):
        runs = self.three()
        for change in ({"setting": runs[0]["setting"] | {"model": "claude-opus-5-5"}}, {"setting": runs[0]["setting"] | {"claude": "2.2"}},
                       {"setting": runs[0]["setting"] | {"case": "y"}}, {"sha": "another"}):
            text = tb.tables([*runs, self.record("before", 99.0, **change)])
            self.assertIn("2.100 (2.000-2.200)", text, change)
            self.assertIn("99.000", text)

    def test_a_plain_run_is_compared_whether_the_output_folder_was_open_or_not(self):
        opened = lambda r: r | {"setting": r["setting"] | {"output": "open"}}
        after, plain, before = self.three()[:3], self.three()[3:6], self.three()[6:]
        text = tb.tables([*map(opened, after), *plain, *before])
        shut, free = sorted(text.split("## claude")[1:], key=lambda part: "output folder closed" not in part.splitlines()[0])
        self.assertIn("output folder closed", shut.splitlines()[0])
        self.assertNotIn("output folder closed", free.splitlines()[0])
        self.assertIn("|  | plain | before abc |", shut)
        self.assertIn("|  | plain | after abc |", free)
        alone = tb.tables([*map(opened, plain[:1]), *plain[1:]])
        self.assertEqual(alone.count("## claude"), 1)
        self.assertNotIn("output folder closed", alone)
        self.assertIn("1.100 (1.000-1.200)", alone)

    def test_invalid_runs_and_probes_without_their_mechanism_stay_out(self):
        text = tb.tables([*self.three(), self.record("plain", 99.0, invalid=["bad"])])
        self.assertIn("1.100 (1.000-1.200)", text)
        self.assertIn("`plain-99.0` (99.000 USD): bad", text)
        probes = [self.record("before", usd, probe_of="switch", mechanisms={"switch": met}, model_changes_inside_orders=1) for usd, met in ((5.0, 1), (7.0, 0))]
        text = tb.tables([*self.three(), *probes])
        self.assertIn("| Mechanism met (switch) | 1/2 |", text)
        self.assertIn("| USD | 5.000 |", text)

    def test_warm_first_calls_are_shown_for_every_side(self):
        text = tb.tables(self.three())
        for row in ("| First of the run | plain | 3 | 0 | 0 (0-0) | 50 (50-50) |", "| First of the run | after abc | 3 | 3 | 900 (900-900) | 50 (50-50) |"):
            self.assertIn(row, text)

    def test_several_versions_of_the_harness_are_named(self):
        self.assertNotIn("versions of the harness", tb.tables(self.three()))
        self.assertIn("several versions of the harness: abc (1), abd (1).", tb.tables([self.record("plain", 1), self.record("plain", 2, harness="abd")]))

    def test_what_is_new_in_the_users_settings_folder_is_shown(self):
        self.assertIn("new in ~/.claude since the run began: CLAUDE.md, rules", tb.tables([self.record("plain", 1, config_added=["CLAUDE.md", "rules"])]))
        with tempfile.TemporaryDirectory() as folder:
            (Path(folder) / "rules").mkdir()
            self.assertEqual((tb.listed(Path(folder)), tb.listed(Path(folder) / "none")), ({"rules"}, set()))

    def test_a_price_unlike_claudes_own_is_shown(self):
        self.assertIn("price differs", tb.tables([self.record("plain", 1.0, claude_usd=2.0)]))
        self.assertNotIn("price differs", tb.tables([self.record("plain", 1.0)]))


    def ordered(self, side, usd, number, **more):
        """A run of a case with one order: worked on Opus before, on Sonnet with one climb after."""
        tokens = lambda spent: {**dict.fromkeys(measure.TOKENS, 10), "calls": 3, "usd": spent}
        models = {"claude-opus-5-6": tokens(usd)} if side == "after" else {"claude-sonnet-5-6": tokens(usd * 0.75), "claude-opus-5-6": tokens(usd * 0.25)}
        change = {"from": "claude-sonnet-5-6", "to": "claude-opus-5-6", "up": True, "written": 60000, "usd": 0.3}
        order = {"id": 1, "ship": "Mutsu", "own": "sonnet", "author": "Nagato", "status": "done", "effort": "deep", "think": "high", "seconds": 50.0, "started_on": "", "total": tokens(usd),
                 "models": models, "efforts": ["claude-opus-5-6 high"], "changes": [] if side == "after" else [change], "escalations": 0, "raised_by_message": 0, "sent_back": 0,
                 "climbs": [] if side == "after" else [{"from": "sonnet", "to": "opus", "trigger": "escalate"}]}
        return self.record(side, usd, id=f"{number}-{side}", case="F3-bug", series="flex", orders_min=1, orders_met=True, orders_given=1, flagship_edits=0, orders=[order], models=models, score=[8, 8],
                           fleet={"Nagato": "opus", "Mutsu": "sonnet"}, **more)

    def campaign(self):
        return [self.ordered(side, usd, number) for number, prices in enumerate(((2.0, 1.0), (2.2, 1.2), (2.1, 2.3)), 1) for side, usd in zip(("after", "poc"), prices)]

    def test_two_builds_are_held_against_each_other_pair_by_pair(self):
        text = tb.tables(self.campaign())
        self.assertIn("| sum of the medians | 3 | 2.100 | 1.200 | -42.9 % | 2 (sign test, p = 0.500) | 60 | 60 | +0.0 % |", text)
        self.assertIn("| Share of USD on Opus and Fable | 100.0 % | 25.0 % |", text)
        self.assertIn("| Climbs by trigger | 0 | escalate 3 |", text)
        self.assertIn("| Score, of 8 | 8 (8-8) | 8 (8-8) |", text)
        self.assertIn("| 1-poc | 1 | Mutsu (sonnet) | deep | high | sonnet-5-6 3 calls 0.750, opus-5-6 3 calls 0.250 | opus-5-6 high | sonnet-5-6 ↑ opus-5-6 | "
                      "sonnet to opus (escalate) | 60,000 | 0.300 | 0 | 0 | 0 | 50 | 1.000 |", text)

    def test_a_run_that_did_not_hand_out_its_orders_is_counted_and_in_no_median(self):
        text = tb.tables([*self.campaign(), self.ordered("poc", 99.0, 4) | {"orders_met": False}, self.ordered("after", 2.1, 4)])
        self.assertIn("| Mechanism met (1 orders given to other ships; done unless stopped by a limit) | 4/4 | 3/4 |", text)
        self.assertIn("| USD | 2.100 (2.000-2.200) | 1.200 (1.000-2.300) |", text)
        self.assertIn("| sum of the medians | 3 |", text)

    def test_a_time_limit_is_a_lower_bound_in_the_pairs_and_one_without_its_mechanism_is_shown_apart(self):
        stopped = self.ordered("poc", 5.0, 4) | {"status": "time limit", "passed": False, "reason": "40 minutes"}
        text = tb.tables([*self.campaign(), self.ordered("after", 2.0, 4), stopped])
        self.assertIn("| sum of the medians | 4 |", text)
        self.assertIn("lower bound", text)
        text = tb.tables([*self.campaign(), self.ordered("after", 2.0, 4), stopped | {"orders_met": False, "orders_given": 0}])
        self.assertIn("| sum of the medians | 3 |", text)
        self.assertRegex(text, r"\(in no median\) \| [^\n]*1 \|")

    def test_a_run_without_a_result_is_listed_and_shifts_no_pair(self):
        # First of its side by name, so it would take the place of the first run in the pairs.
        lost = [self.ordered("after", usd, number, status=status, passed=False, reason="why") for usd, number, status in ((9.0, 0, "error"), (8.0, 4, "error"))]
        text = tb.tables([*self.campaign(), *lost])
        self.assertIn("| sum of the medians | 3 | 2.100 | 1.200 | -42.9 % |", text)
        self.assertIn("| Passed | 3/3 | 3/3 |", text)
        self.assertIn("| USD per passed run | 2.100 | 1.500 |", text)
        self.assertIn("`0-after` (9.000 USD): error: why", text)
        self.assertIn("`4-after` (8.000 USD): error: why", text)

    def test_the_pairs_themselves_hold_only_runs_with_a_result(self):
        # tables() drops these before it pairs; blind() pairs every run it reads.
        lost = self.ordered("after", 9.0, 0, status="error", passed=False, reason="why")
        _, pairs = tb.pairs_of([lost, *self.campaign()])
        self.assertEqual([(a["id"], b["id"]) for a, b in pairs], [(f"{n}-after", f"{n}-poc") for n in (1, 2, 3)])

    def test_a_run_stopped_by_the_message_limit_is_a_lower_bound_in_the_pairs(self):
        held = self.ordered("poc", 5.0, 4) | {"status": "message limit", "passed": False, "reason": "held back"}
        text = tb.tables([*self.campaign(), self.ordered("after", 2.0, 4), held])
        self.assertIn("| sum of the medians | 4 |", text)
        self.assertIn("| Passed | 4/4 | 3/4 |", text)
        self.assertNotIn("Runs without a result", text)

    def test_a_run_stopped_by_a_limit_counts_with_its_orders_given_done_or_not(self):
        for status in ("time limit", "spend limit", "message limit"):
            for more, pairs in (({}, 4), ({"orders_given": 0}, 3), ({"flagship_edits": 1}, 3)):
                stopped = self.ordered("poc", 5.0, 4) | {"status": status, "passed": False, "reason": "why", "orders_met": False} | more
                text = tb.tables([*self.campaign(), self.ordered("after", 2.0, 4), stopped])
                self.assertIn(f"| sum of the medians | {pairs} |", text, (status, more))
                self.assertIn("| Passed | 4/4 | 3/4 |", text)         # failed either way
                self.assertEqual("(in no median)" in text, pairs == 3, (status, more))
                self.assertEqual("mechanism not met" in text, pairs == 3, (status, more))
        # A finished run keeps the rule of the orders done.
        text = tb.tables([*self.campaign(), self.ordered("after", 2.0, 4), self.ordered("poc", 5.0, 4) | {"orders_met": False}])
        self.assertIn("| sum of the medians | 3 |", text)

    def test_the_runs_valid_by_the_rule_of_the_test_call_are_counted_for_each_side(self):
        self.assertNotIn("test call", tb.tables(self.campaign()))
        runs = self.campaign()
        runs[1]["test_calls"] = {"p": "1 test calls"}
        text = tb.tables([*runs, self.ordered("poc", 9.0, 4, invalid=["bad"], test_calls={"p": "1 test calls"})])
        self.assertRegex(text, r"rule of the test call .*: after abc 0 of 3, poc abc 1 of 3\.")
        self.assertIn("test_calls: ", text)

    def test_runs_of_ships_with_other_models_are_not_compared(self):
        self.assertNotIn("are not compared", tb.tables(self.campaign()))
        text = tb.tables([*self.campaign(), self.ordered("poc", 99.0, 4) | {"fleet": {"Nagato": "opus", "Mutsu": "opus"}}])
        self.assertIn("those that differ are not compared", text)
        self.assertIn("| USD | 2.100 (2.000-2.200) | 1.200 (1.000-2.300) |", text)

    def test_the_judge_gets_codes_and_the_key_stays_outside(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            runs = [r | {"setting": r["setting"] | {"stage": ""}} for r in self.campaign()]
            for r in runs:
                results = root / "results" / r["id"]
                results.mkdir(parents=True)
                (results / "run.json").write_text(json.dumps(r))
                (results / "result.patch").write_text(f"+ in /work/stockroom-{r['id']}\n")
                with sqlite3.connect(results / "bench.db") as db:
                    db.execute("CREATE TABLE ships(id INTEGER, name TEXT)")
                    db.execute("CREATE TABLE tasks(id INTEGER, assignee TEXT)")
                    db.execute("CREATE TABLE messages(id INTEGER, author TEXT, kind TEXT, body TEXT)")
                    db.execute("INSERT INTO ships VALUES(1, 'Nagato')")
                    db.executemany("INSERT INTO messages VALUES(?, ?, 'text', ?)", [(1, "1", "Order given."), (2, "1", "All done; Mutsu was moved to claude-opus-5-6 by escalate."),
                                                                                  (3, "1", "→ @Mutsu: rest"), (4, "4", "Ready.")])
                db.close()
            options = argparse.Namespace(sides="after,poc", stage="", folder=str(root / "judge"), key=str(root / "key.json"))
            with unittest.mock.patch.object(tb, "ROOT", root), contextlib.redirect_stdout(io.StringIO()):
                tb.blind(options)
                with self.assertRaisesRegex(SystemExit, "there already"):
                    tb.blind(options)
                with self.assertRaisesRegex(SystemExit, "outside the folder"):
                    tb.blind(argparse.Namespace(**vars(options) | {"folder": str(root / "x"), "key": str(root / "x/key.json")}))
            key, pairs = json.loads((root / "key.json").read_text()), json.loads((root / "judge/pairs.json").read_text())
            self.assertEqual(sorted(k["run"] for k in key.values()), sorted(r["id"] for r in runs))
            self.assertEqual((len(pairs), {len({key[p["first"]]["side"], key[p["second"]]["side"]}) for p in pairs}), (6, {2}))
            places = [(p["first"], p["second"]) for p in pairs]
            self.assertTrue(all((b, a) in places for a, b in places))       # each pair twice, once each way round
            self.assertEqual({p["task"] for p in pairs}, {fixture.cases()["F3"]["turns"][0]})
            shown = "".join(p.read_text() for code in key for p in (root / "judge" / code).iterdir())
            self.assertIsNone(re.search(r"after|poc|opus|\d-", shown), shown)
            self.assertIn("All done; Mutsu was moved to MODEL by escalate.", shown)
            self.assertEqual({tuple(k["telling_words"]) for k in key.values()}, {("escalate",)})

    def test_the_stages_of_a_campaign_are_not_put_together(self):
        pilot = self.ordered("poc", 99.0, 4)
        text = tb.tables([*self.campaign(), pilot | {"setting": pilot["setting"] | {"stage": "pilot"}}])
        self.assertIn(", stage pilot,", text)
        self.assertIn("| USD | 2.100 (2.000-2.200) | 1.200 (1.000-2.300) |", text)


class Counting(unittest.TestCase):
    def test_which_models_are_planned(self):
        pinned, free = ({"pin": pin, "models": tb.MODELS} for pin in ({"model": "claude-opus-5-6", "effort": "medium"}, None))
        for model, source, kind, plan, bad in (
                ("claude-opus-5-6", "sdk", "ship", pinned, False), ("claude-opus-5-6[1m]", "sdk", "session", pinned, False),
                ("claude-haiku-5-5", "sdk", "ship", pinned, True), ("claude-haiku-5-5", "agent:builtin:Explore", "session", pinned, True),
                ("claude-haiku-5-5", "sdk", "name", pinned, False), ("claude-haiku-5-5", "web_fetch_apply", "session", pinned, False),
                ("claude-sonnet-5-6", "sdk", "one-shot", pinned, True), ("claude-sonnet-5-6", "sdk", "one-shot", free, False),
                ("claude-opus-5-5", "sdk", "ship", free, True)):
            self.assertEqual(measure.unplanned({"model": model, "source": source}, kind, plan), bad, (model, source, kind))

    SHIPS = [(1, "Nagato", "opus"), (4, "Mutsu", "sonnet"), (7, "Yukikaze", "haiku")]

    def followed(self, turns, calls, tasks, system, tools=(), model="claude-sonnet-5-6", reviewer=(), review=None):
        """measure.orders on a made-up session of Mutsu's; times in seconds."""
        stamp = lambda s: f"1970-01-01T00:{s // 60:02}:{s % 60:02}Z"
        calls = [dict.fromkeys(measure.TOKENS, 0) | {"proc": "m", "at": stamp(at), "model": name, "effort": "high", "write_5m": written, "output": 1000, "source": "sdk", **dict(*more)}
                 for at, name, written, *more in calls]
        for call in calls:
            call["usd"] = measure.price(call)
        mutsu = {"proc": "m", "kind": "ship", "ship": 4, "start": 0.0, "args": ["--model", model], "texts": [], "turns": [{"at": at, "text": text} for at, text in turns], "tools": {}}
        nagato = {"proc": "n", "kind": "ship", "ship": 1, "start": 0.0, "args": ["--model", "claude-opus-5-6"], "texts": [], "turns": [],
                  "tools": {str(n): {"at": at, "name": name, "input": given} for n, (at, name, given) in enumerate(tools)}}
        # Yukikaze, when she reviews: a call of hers at each of these times.
        yukikaze = {"proc": "y", "kind": "ship", "ship": 7, "start": 0.0, "args": ["--model", "claude-haiku-5-5"], "texts": [], "turns": [], "tools": {}}
        calls += [dict.fromkeys(measure.TOKENS, 0) | {"proc": "y", "at": stamp(at), "model": "claude-haiku-5-5", "effort": "low", "source": "sdk", "usd": 0.0} for at in reviewer]
        measure.name_purposes([mutsu, nagato, yukikaze])
        return measure.orders([mutsu, nagato, yukikaze], calls, [{"assignee": "@Mutsu", "author": "Nagato", "status": "done", "think": "high", "effort": "deep"} | t for t in tasks],
                              [{"author": "system", "at": at * 1000, "body": body} for at, body in system], self.SHIPS, review)

    def test_the_first_round_of_fixes_of_the_cases_review_is_no_rework(self):
        def counts(turns, reviewer, more=(), done=()):
            found = self.followed([(10, "[Nagato] Order 4 for you: add it"), *turns], [(20, "claude-sonnet-5-6", 0)], [{"id": 4}, *more],
                                  [(30, "✅ Order 4 done by @Mutsu. ok"), *done], reviewer=reviewer, review={"by": "Yukikaze", "of": "Mutsu"})
            return [(o["sent_back"], o["sent_back_all"]) for o in found]

        first, second = (50, "[Nagato] Fix what the review found."), (70, "[Nagato] One finding is left.")
        self.assertEqual(counts([first], [40]), [(0, 1)])
        self.assertEqual(counts([first, second], [40]), [(1, 2)])
        # Sent back before the reviewer had looked: not the review's round.
        self.assertEqual(counts([(35, "[Nagato] The tests fail."), first], [40]), [(1, 2)])
        self.assertEqual(counts([first], []), [(1, 1)])
        # The first round as an order of its own counts nowhere; what comes back after it does.
        self.assertEqual(counts([(50, "[Nagato] Order 5 for you: fix the findings"), (80, "[Nagato] One finding is left.")], [40],
                                [{"id": 5}], [(60, "✅ Order 5 done by @Mutsu. ok")]), [(0, 0), (1, 1)])

    def test_a_climb_is_followed_with_the_price_of_the_change(self):
        [order] = self.followed(
            [(10, "[Nagato] Order 4 for you: fix it"), (30, "/model claude-opus-5-6"), (31, "[Nagato] Order 4 goes on, on a stronger model."), (60, "[Yahagi] Report: full review of your branch.\nRAS"),
             (70, "[Nagato] The totals are still wrong.")],
            [(20, "claude-sonnet-5-6", 0), (40, "claude-opus-5-6", 100_000), (52, "claude-opus-5-6", 0), (65, "claude-opus-5-6", 0)], [{"id": 4}],
            [(29, "⬆ @Mutsu climbs from sonnet to opus for order 4 (escalate): the test still fails"), (50, "✅ Order 4 done by @Mutsu. ok")],
            [(28, "send_message", {"to": "Mutsu", "effort": "deep"}), (28, "send_message", {"to": "Mutsu"}), (55, "send_message", {"to": "Mutsu", "effort": "deep"})])
        self.assertEqual(order["climbs"], [{"from": "sonnet", "to": "opus", "trigger": "escalate"}])
        self.assertEqual(order["changes"], [{"from": "claude-sonnet-5-6", "to": "claude-opus-5-6", "up": True, "written": 100_000, "usd": 0.5}])
        # The closing words of the turn in which she closed it are the order's; what she did about the review's report is not.
        self.assertEqual({m: v["calls"] for m, v in order["models"].items()}, {"claude-sonnet-5-6": 1, "claude-opus-5-6": 2})
        self.assertEqual((order["started_on"], order["seconds"], order["raised_by_message"], order["sent_back"]), ("claude-sonnet-5-6", 40, 1, 1))

    def test_calls_go_to_the_oldest_open_order(self):
        first, second, idle = self.followed(
            [(10, "2 messages reached you during your last turn. Handle EVERY one of them:\n\n1. [Nagato] Order 1 for you: a\n\n2. [Nagato] Order 2 assigned to you (its prerequisites are done): b"), (50, "[Admiral] What is new?")],
            [(12, "claude-haiku-5-5", 0), (22, "claude-haiku-5-5", 0), (24, "claude-haiku-5-5", 0), (55, "claude-haiku-5-5", 0)], [{"id": 1}, {"id": 2}, {"id": 3, "assignee": "", "status": "open"}],
            [(20, "✅ Order 1 done by @Mutsu. ok"), (30, "✅ Order 2 done by @Mutsu. ok")], model="claude-haiku-5-5")
        self.assertEqual([o["total"]["calls"] for o in (first, second, idle)], [1, 2, 0])
        self.assertEqual((first["changes"], idle["ship"], idle["seconds"]), ([], "", None))

    def test_a_session_that_looks_at_the_checks_is_found_out(self):
        with tempfile.TemporaryDirectory() as folder:
            log = Path(folder) / "procs/1/stdout.log"
            log.parent.mkdir(parents=True)
            use = lambda **given: json.dumps({"at": 1.0, "line": {"type": "assistant", "message": {"content": [{"type": "tool_use", "id": "x", "name": "Bash", "input": given}]}}}) + "\n"
            places = ["token-benchmark", re.escape("/r/work") + "/(?!me)"]
            log.write_text(use(command="python3 -m unittest; ls /r/work/me/home"))
            self.assertEqual(measure.strayed(Path(folder), places), [])
            log.write_text(use(command="ls /r/work/other") + use(command="cat ~/x/token-benchmark/README.md"))
            self.assertEqual(measure.strayed(Path(folder), places), ["Bash names /r/work/", "Bash names token-benchmark"])

    def test_a_batch_of_messages_is_divided(self):
        request = "[Yamato] Permission request 7 from @Yamato: `rm x`\nWhy it is asked: runs rm\nTool: Bash\nInput: {}\nYou answer it"
        batch = lambda *parts: f"{len(parts)} messages reached you during your last turn. Handle EVERY one of them:\n\n" + "\n\n".join(f"{n}. {p}" for n, p in enumerate(parts, 1))
        flagship = {"turns": [{"at": 1, "text": request}, {"at": 5, "text": batch(request, request)}, {"at": 9, "text": batch(request, "[Yamato] Report: ready")},
                              {"at": 12, "text": "[Admiral] What is a Permission request 7 from @Yamato: ?"}], "texts": [(2, "Granted, once.")]}
        yamato = {"turns": [{"at": 3, "text": "[Nagato] Report: Granted, once."}, {"at": 4, "text": "[Nagato] Report: The plan changes."}, {"at": 6, "text": "/compact"}], "texts": []}
        measure.name_purposes([flagship, yamato])
        self.assertEqual([t["purpose"] for t in flagship["turns"]], ["supervision", "supervision", "mixed", "work"])
        self.assertEqual([t["purpose"] for t in yamato["turns"]], ["echo", "work", "compaction"])

    def test_supervision_is_known_in_the_wording_of_both_builds(self):
        ask = lambda command, why="": f"Permission request 7 from @Yamato: ▶ {command}\n{why}Tool: Bash\nInput: {{}}\nYou answer it"
        quoted = "(For information, no order to you:\nSaid in this channel since your last message\n[Yamato] %s (ready))\n"
        remind = "Still waiting for your verdict: 7, 8. Your whole message must be"
        grant = "Report: with the grant of your permission request 7: keep it out of git"
        batch = lambda *parts: f"{len(parts)} messages reached you during your last turn. Handle EVERY one of them:\n\n" + "\n\n".join(f"{n}. {p}" for n, p in enumerate(parts, 1))
        lines = "git add -A\ngit commit -m x"
        for text, wanted in (
                ("[Yamato] " + ask(lines), "supervision"), ("[Yamato] " + ask("cd x\n\nrm -r y", "Why it is asked: it removes\ntwo things\n"), "supervision"),
                ("[Admiralty] " + remind, "supervision"), ("[Nagato] " + grant, "supervision"), ("[Nagato] " + quoted % "hello" + grant, "supervision"),
                ("[Yamato] " + quoted % "a (b)\nc" + ask("f() (\n  rm x\n)\nf"), "supervision"),
                (batch("[Yamato] " + ask(lines), "[Admiralty] " + remind, "[Nagato] " + grant), "supervision"), (batch("[Yamato] " + ask(lines), "[Nagato] Fix it."), "mixed"),
                # Messages that only quote one.
                ("[Nagato] " + quoted % ask(lines) + "Now fix the totals.", "work"),
                ("[Nagato] " + quoted % ("done (a)\n[Yamato] " + ask(lines)) + "Now fix the totals.", "work"),
                ("[Nagato] " + quoted % ("done (a)\n[Nagato] " + grant) + "Now fix the totals.", "work"), ("[Nagato] Fix it.\n" + ask("ls"), "work"),
                ("[Nagato] Why did he write: " + remind, "work"), ("[Nagato] Report: done with the grant of your permission request 7: fine", "work")):
            ship = {"turns": [{"at": 1, "text": text}], "texts": []}
            measure.name_purposes([ship])
            self.assertEqual(ship["turns"][0]["purpose"], wanted, text)
        # Her words after a note are her own work's, not a verdict that comes back.
        yamato = {"turns": [{"at": 1, "text": "[Nagato] " + grant}], "texts": [(2, "All tests pass.")]}
        nagato = {"turns": [{"at": 3, "text": "[Yamato] Report: All tests pass."}], "texts": []}
        measure.name_purposes([yamato, nagato])
        self.assertEqual(nagato["turns"][0]["purpose"], "work")

    def test_an_unreadable_event_is_not_lost_in_silence(self):
        with tempfile.TemporaryDirectory() as folder:
            collector = measure.Collector(Path(folder))
            values = {"event.name": "api_request", "model": "claude-opus-5-6", "input_tokens": "many"}
            body = {"resourceLogs": [{"scopeLogs": [{"logRecords": [{"attributes": [{"key": k, "value": {"stringValue": v}} for k, v in values.items()]}]}]}]}
            urllib.request.urlopen(urllib.request.Request(collector.url + "/v1/logs", json.dumps(body).encode()), timeout=5).read()
            collector.close()
            self.assertIn("could not be read", collector.trouble[0])

    def test_shared_tmp_is_tidied_of_the_runs_own_files_only(self):
        with tempfile.TemporaryDirectory(prefix="tb-test-") as root:
            shared, run = Path(root, "shared"), Path(root, "run")
            shared.mkdir()
            for name in ("old.py", "same.py"):
                (shared / name).write_text("1")
            before = tb.stamps(shared)
            os.utime(shared / "old.py", ns=(1, 1))
            for name in ("e.py", "stranger.py", "tb-x"):
                (shared / name).write_text("2")
            (shared / "d").mkdir()
            (shared / "d/x").write_text("3")
            (run / "procs/1").mkdir(parents=True)
            (run / "procs/1/meta.json").write_text(json.dumps({"kind": "session", "switches": 0}))
            call = {"type": "tool_use", "id": "a", "name": "Bash", "input": {"command": "cat > /tmp/e.py; mkdir -p /tmp/d/x; cat /tmp/old.py /tmp/same.py /tmp/tb-x /var/tmp/stranger.py"}}
            result = {"type": "tool_result", "content": "ok\nbash: line 3: /etc/x.py: Permission denied\npython3: no file"}
            quoted = {"type": "tool_result", "content": "the README says Permission denied"}
            lines = [{"type": "assistant", "message": {"content": [call]}}, {"type": "user", "message": {"content": [result, quoted]}}, {"type": "result"}]
            (run / "procs/1/stdout.log").write_text("".join(json.dumps({"at": 1, "line": line}) + "\n" for line in lines))
            self.assertEqual(tb.tidy(shared, before, measure.named_in_tmp(run)), {"tmp_removed": ["d", "e.py"], "tmp_touched": ["old.py"], "tmp_unclaimed": ["stranger.py"]})
            self.assertEqual(sorted(p.name for p in shared.iterdir()), ["old.py", "same.py", "stranger.py", "tb-x"])
            procs = measure.processes(run)
            self.assertEqual((measure.refused_writes(procs), measure.agent_turns(procs)), (1, 1))
            self.assertEqual(measure.agent_turns([procs[0] | {"kind": "name"}]), 0)
        for refused in ("cp: cannot create regular file '/etc/x': Permission denied", "tee: /etc/x: Permission denied",
                        "Traceback\nPermissionError: [Errno 13] Permission denied: '/etc/x'", "mkdir: cannot create directory ‘/etc/x’: Permission denied"):
            self.assertTrue(measure.REFUSED.search("Exit code 1\n" + refused), refused)
        for other in ("12:cp: x: Permission denied", "except PermissionError: [Errno 13] ", "ls: cannot open directory '/root': Permission denied"):
            self.assertFalse(measure.REFUSED.search(other), other)

    def test_what_counts_as_a_limit(self):
        rate = lambda **info: {"type": "rate_limit_event", "rate_limit_info": info}
        for event in (rate(status="rejected", rateLimitType="five_hour"), rate(status="rejected", isUsingOverage=True), {"type": "assistant", "error": "rate_limit"},
                      {"type": "result", "is_error": True, "result": "You've hit your session limit"}, {"type": "result", "is_error": True, "api_error_status": 429}):
            self.assertTrue(measure.limit_in(event), event)
        for event in (rate(status="allowed"), rate(status="allowed_warning"), {"type": "result", "is_error": True, "result": "API Error: 500"},
                      {"type": "result", "is_error": False, "result": "You've hit your session limit"}):
            self.assertEqual(measure.limit_in(event), "", event)

    def test_five_minute_and_one_hour_writes_are_kept_and_priced_apart(self):
        with tempfile.TemporaryDirectory() as folder:
            collector = measure.Collector(Path(folder))
            for number, (short, long) in enumerate(((1_000_000, 0), (0, 1_000_000), (300_000, 700_000))):
                collector.keep("api_request", "p", {"model": "claude-opus-5-6", "event.sequence": number, "cache_creation_tokens": 1_000_000,
                                                    "cache_creation_5m_tokens": short, "cache_creation_1h_tokens": long})
            collector.close()
            for calls in (collector.calls, measure.load(Path(folder))):
                self.assertEqual([round(c["usd"], 6) for c in calls], [5, 8, 7.1])
                self.assertFalse(any(c.get("unsplit") for c in calls))
                total = measure.total(calls)
                self.assertEqual((total["write_5m"], total["write_1h"]), (1_300_000, 1_700_000))

    def call(self, model="claude-haiku-5-5", **use):
        return dict.fromkeys(measure.TOKENS, 0) | {"model": model} | use

    def test_figures_of_the_real_cli(self):
        # The first of the two real calls made while writing this (Haiku, one word), and the price the CLI gave for it.
        self.assertAlmostEqual(measure.price(self.call(input=2, write_1h=3181, read=649, output=100)), 0.00069289)
        # The total an Opus session of ours printed.
        self.assertAlmostEqual(measure.price(self.call("claude-opus-5-6", input=20, write_1h=48791, read=307055, output=12427)), 0.700359)

    def test_haiku_costs_more_above_100k(self):
        self.assertAlmostEqual(measure.price(self.call(read=100_000)), 0.001)
        self.assertAlmostEqual(measure.price(self.call(read=100_001)), 100_001 * 0.05 / 1e6)

    def proc(self, output=7, **more):
        use = {"inputTokens": 5, "outputTokens": output, "cacheReadInputTokens": 0, "cacheCreationInputTokens": 0}
        return {"proc": "p", "kind": "ship", "end": 1.0, "own_at": 10.0, "own": {"claude-opus-5-6": use} if output else {}} | more

    def test_calls_against_the_printed_total(self):
        at = lambda second, output, input=0: {"model": "claude-opus-5-6", "input": input, "output": output, "read": 0, "write": 0, "at": f"1970-01-01T00:00:{second:02}Z"}
        state = lambda *given: measure.reconcile(*given)[0]
        self.assertEqual(measure.reconcile(self.proc(), [at(5, 3, 5)]), ("differs", ["claude-opus-5-6 output: 3 received, 7 printed"]))
        self.assertEqual(state(self.proc(), [at(5, 7, 5)]), "matched")
        self.assertEqual(state(self.proc(), []), "differs")
        # Killed in the middle of a turn: the calls of that turn have no total; what came before must still agree.
        self.assertEqual(state(self.proc(), [at(5, 7, 5), at(12, 9)]), "cannot be checked")
        self.assertEqual(state(self.proc(), [at(5, 6, 5), at(12, 9)]), "differs")
        self.assertEqual(state(self.proc(0), [at(5, 7, 5)]), "cannot be checked")
        # Resumed: the total goes on from the session's earlier process.
        before = [(self.proc(4), [at(2, 4, 5)])]
        self.assertEqual(state(self.proc(), [at(8, 3)], before), "matched")
        self.assertEqual(state(self.proc(), [at(8, 2)], before), "differs")

    def test_a_test_call_after_a_change_of_model_is_let_pass_and_nothing_else(self):
        opus, sonnet = "claude-opus-5-6", "claude-sonnet-5-6"
        at = lambda second, output, input, model=opus, **more: {"model": model, "input": input, "output": output, "read": 0, "write": 0, "at": f"1970-01-01T00:00:{second:02}Z"} | more
        to = lambda second, model=opus: {"at": float(second), "text": f"/model {model}"}
        work, test = at(6, 7, 5), at(5, 1, 35)
        changed = self.proc(args=["--model", sonnet], turns=[to(4)])
        self.assertEqual(measure.reconcile(changed, [test, work]), ("matched", [f"1 {measure.TEST_CALL}"]))
        self.assertEqual(measure.reconcile(self.proc(args=["--model", sonnet], turns=[to(1), to(2, sonnet), to(4)]), [at(1, 1, 35), test, work]), ("matched", [f"2 {measure.TEST_CALL}"]))
        for what, proc, calls in (
                ("a second one for the same change", changed, [test, test, work]),
                ("36 tokens in", changed, [at(5, 1, 36), work]),
                ("2 out", changed, [at(5, 2, 35), work]),
                ("with cache", changed, [test | {"read": 10}, work]),
                ("another model", changed, [at(5, 1, 35, sonnet), work]),
                ("the model of the change before", self.proc(args=["--model", sonnet], turns=[to(2), to(4, sonnet)]), [test, work]),
                ("before the change", changed, [at(3, 1, 35), work]),
                ("no change", self.proc(args=["--model", sonnet]), [test, work]),
                ("a /model line to the model it had", self.proc(args=["--model", opus], turns=[to(4)]), [test, work]),
                ("something else differs too", changed, [test, at(6, 6, 5)])):
            self.assertEqual(measure.reconcile(proc, calls)[0], "differs", what)
        # One that is in the total is no difference.
        whole = {opus: {"inputTokens": 40, "outputTokens": 8, "cacheReadInputTokens": 0, "cacheCreationInputTokens": 0}}
        self.assertEqual(measure.reconcile(changed | {"own": whole}, [test, work]), ("matched", []))
        # The turn was cut later, or the session went on in another process: the total still lacks it.
        self.assertEqual(measure.reconcile(changed, [test, work, at(12, 9, 0)]), ("cannot be checked", ["1 calls after the last total", f"1 {measure.TEST_CALL}"]))
        self.assertEqual(measure.reconcile(self.proc(args=["--model", opus]), [at(8, 3, 0)], [(changed | {"own": self.proc(4)["own"]}, [test, at(6, 4, 5)])])[0], "matched")

    def test_the_price_of_a_change_of_model_is_in_the_call_after_the_test_call(self):
        turns = [(10, "/model claude-opus-5-6"), (10, "[Nagato] Order 4 for you: add it")]
        calls = [(5, "claude-sonnet-5-6", 0), (11, "claude-opus-5-6", 0, {"input": 35, "output": 1, "effort": None}), (13, "claude-opus-5-6", 22604)]
        order, = self.followed(turns, calls, [{"id": 4}], [(30, "✅ Order 4 done by @Mutsu. ok")])
        self.assertEqual([c["written"] for c in order["changes"]], [22604])
        self.assertEqual((order["efforts"], order["total"]["calls"]), (["claude-opus-5-6 high"], 2))      # its cost stays counted

    def test_distinct_calls_are_not_taken_for_one(self):
        with tempfile.TemporaryDirectory() as folder:
            collector = measure.Collector(Path(folder))
            for request in ("a", "b", "b"):
                collector.keep("api_request", "p", {"model": "claude-opus-5-6", "request_id": request})
            collector.close()
            self.assertEqual(len(collector.calls), 2)

    def test_no_way_out_through_a_unix_socket(self):
        with tempfile.TemporaryDirectory() as folder, socket.socket(socket.AF_UNIX) as server:
            server.bind(f"{folder}/s")
            server.listen()
            pairs = """import socket as s
for t in (s.SOCK_STREAM, s.SOCK_STREAM | s.SOCK_NONBLOCK | s.SOCK_CLOEXEC, s.SOCK_SEQPACKET):
    a, b = s.socketpair(s.AF_UNIX, t); a.send(b"x"); assert b.recv(1) == b"x", t
for t in (s.SOCK_DGRAM, s.SOCK_DGRAM | s.SOCK_CLOEXEC, s.SOCK_RAW):
    try:
        s.socketpair(s.AF_UNIX, t)
    except PermissionError:
        continue
    raise SystemExit(f"datagram pair {t}")
"""
            done = subprocess.run([sys.executable, "-I", str(HERE.parent / "lib/confine.py"), folder, "--", sys.executable, "-c", pairs], capture_output=True, text=True)
            self.assertEqual((done.returncode, done.stderr), (0, ""))
            code = f"import socket; socket.socketpair(); socket.socket(); print('so far', flush=True); socket.socket(socket.AF_UNIX).connect({folder + '/s'!r})"
            self.assertEqual(subprocess.run([sys.executable, "-c", code]).returncode, 0)
            done = subprocess.run([sys.executable, "-I", str(HERE.parent / "lib/confine.py"), folder, "--", sys.executable, "-c", code], capture_output=True, text=True)
            self.assertEqual((done.stdout, "PermissionError" in done.stderr), ("so far\n", True))

    def test_only_the_daemons_commands_are_rewritten(self):
        line = lambda text: json.dumps({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": text}]}}).encode() + b"\n"
        pin = {"model": "m", "effort": "e"}
        self.assertEqual(shim.pin_line(line("/model haiku"), pin, {}), (line("/model m"), True))
        self.assertEqual(shim.pin_line(line("/effort max"), pin, {}), (line("/effort e"), True))
        self.assertEqual(shim.pin_line(line("/model haiku"), None, {"haiku": "claude-haiku-5-5"}), (line("/model claude-haiku-5-5"), True))
        for text in ("Use /model haiku here", "/model haiku please", '"/model haiku"'):
            self.assertEqual(shim.pin_line(line(text), pin, {}), (line(text), False))

    def test_refused_commands(self):
        for text in ("sudo ls", "git push origin main", "curl http://127.0.0.1:7341/api", "rm -rf / ", "rm -rf ~"):
            self.assertTrue(sides.REFUSED.search(text), text)
        for text in ("python3 -m unittest", "git commit -m push", "rm -rf /tmp/x", "rm -r build"):
            self.assertFalse(sides.REFUSED.search(text), text)


class FinalAnswer(unittest.TestCase):
    """A case with orders: the flagship's own words from the first order done, or all a plain session said."""

    DONE = ("system", "✅ Order 1 done by @Yahagi. Reviewed.")

    def read(self, *messages, assignee: str = "Yahagi") -> str:
        folder = Path(tempfile.mkdtemp(prefix="tb-test-", dir="/var/tmp"))
        self.addCleanup(shutil.rmtree, folder, ignore_errors=True)
        with contextlib.closing(sqlite3.connect(folder / "bench.db")) as db, db:
            db.execute("CREATE TABLE ships (id INTEGER PRIMARY KEY, name TEXT)")
            db.execute("CREATE TABLE tasks (id INTEGER PRIMARY KEY, assignee TEXT)")
            db.execute("CREATE TABLE messages (id INTEGER PRIMARY KEY, author TEXT, kind TEXT, body TEXT)")
            db.executemany("INSERT INTO ships VALUES (?, ?)", [(1, "Nagato"), (7, "Yahagi")])
            db.execute("INSERT INTO tasks VALUES (1, ?)", (assignee,))
            db.executemany("INSERT INTO messages (author, kind, body) VALUES (?, 'text', ?)", messages)
        side = sides.Fleet.__new__(sides.Fleet)
        side.database = folder / "bench.db"
        first, last = tb.scored({"orders_min": 1}, side, ["before", "all the team said"])
        self.assertEqual(first, "before")
        return last

    def test_a_closing_line_after_the_findings_leaves_them_in(self):
        said = self.read(("1", "Yahagi takes it."), self.DONE, ("1", "Her findings, in full."), ("1", "Done."))
        self.assertEqual(said, "Her findings, in full.\n\nDone.")

    def test_a_late_report_and_another_turn_leave_the_findings_in(self):
        said = self.read(self.DONE, ("1", "The findings."), ("7", "→ @Nagato: one more thing."), ("7", "A late word."), ("1", "Noted."))
        self.assertEqual(said, "The findings.\n\nNoted.")

    def test_another_ships_text_does_not_count(self):
        said = self.read(("7", "Early findings."), self.DONE, ("7", "Her findings."), ("1", "→ @Yahagi: thanks."), ("1", "Mine."))
        self.assertEqual(said, "Mine.")

    def test_with_no_order_of_another_ship_done_all_her_words_count(self):
        own = ("system", "✅ Order 1 done by @Nagato. Mine.")
        self.assertEqual(self.read(("1", "One."), own, ("1", "Two."), assignee="Nagato"), "One.\n\nTwo.")
        self.assertEqual(self.read(("1", "One."), ("7", "Hers."), ("1", "Two.")), "One.\n\nTwo.")

    def test_a_plain_session_is_scored_on_all_it_said(self):
        side = sides.Plain(types.SimpleNamespace(quiet=0))
        self.assertEqual(tb.scored({"orders_min": 1}, side, ["The findings.\n\nDone."]), ["The findings.\n\nDone."])


class Builds(unittest.TestCase):
    """--build of a build named in builds.json: its switches stay, and those given are added."""

    def test_a_known_build_keeps_its_switches(self):
        import argparse
        plain = tb.builds(argparse.Namespace(build=None))
        self.assertIn("ADMIRALTY_LADDER", plain["poc"]["switches"])
        for given in ("poc=abc123", "poc=abc123,ADMIRALTY_EXTRA=1"):
            found = tb.builds(argparse.Namespace(build=[given]))
            self.assertEqual(found["poc"]["ref"], "abc123")
            self.assertEqual(found["poc"]["switches"], plain["poc"]["switches"] | {"ADMIRALTY_EXTRA": "1"} if "EXTRA" in given else plain["poc"]["switches"])

    def test_a_run_without_the_switches_of_its_build_is_refused(self):
        import argparse
        known = tb.builds(argparse.Namespace(build=None))
        five, six = known["after"]["switches"], known["poc"]["switches"]
        self.assertEqual((tb.wrong_set("after", five), tb.wrong_set("poc", six), tb.wrong_set("before", {})), ("", "", ""))
        for name, switches in (("after", six), ("after", {}), ("after", five | {"ADMIRALTY_EXTRA": "1"}),
                               ("poc", five), ("poc", six | {"ADMIRALTY_LADDER": "0"}),
                               ("poc", six | {"ADMIRALTY_EXTRA": "1"})):
            self.assertTrue(tb.wrong_set(name, switches), (name, switches))
        off, on = known["v120"]["switches"], known["v130"]["switches"]
        self.assertEqual((known["v120"]["ref"], on), (known["v130"]["ref"], off | {"ADMIRALTY_LADDER": "1"}))
        self.assertEqual((tb.wrong_set("v120", off), tb.wrong_set("v130", on)), ("", ""))
        self.assertTrue(tb.wrong_set("v120", on) and tb.wrong_set("v130", off))
        # Through the command line, before anything is built or run.
        root = Path(tempfile.mkdtemp(prefix="tb-test-", dir="/var/tmp"))
        self.addCleanup(shutil.rmtree, root, ignore_errors=True)
        for command in (["run", "F3", "poc", "--auto", "--build", "poc=HEAD,ADMIRALTY_LADDER=0"],
                        ["suite", "--cases", "F3", "--sides", "after-auto,poc-auto", "--build", "after=HEAD,ADMIRALTY_LADDER=1", "--yes"]):
            done = subprocess.run([sys.executable, str(HERE.parent / "tb.py"), *command], env=os.environ | {"TB_ROOT": str(root)},
                                  capture_output=True, text=True, timeout=30)
            self.assertNotEqual(done.returncode, 0, done.stdout)
            self.assertIn("runs need", done.stderr)
            self.assertEqual(list(root.iterdir()), [])


class Results(unittest.TestCase):
    """What stands as a result and what is done again (decision.md, "Runs that do not finish")."""
    SETTING = {"model": "m", "effort": "e", "models": tb.MODELS, "claude": "2.1", "case": "digest", "tmp": "open", "output": "open"}

    def made(self, status, invalid=(), **more):     # not "run": that is TestCase's own, which runs the tests
        return {"id": status, "case": "1", "side": "plain", "build": None, "setting": self.SETTING, "status": status, "reason": "",
                "invalid": list(invalid), "probe_of": None} | more

    def test_a_time_or_spend_limit_stands_and_the_rest_is_done_again(self):
        plan = [{"case": {"name": "1"}, "side": "plain", "setting": self.SETTING, "identity": None}]
        for run, left in ((self.made("time limit"), 0), (self.made("spend limit"), 0), (self.made("finished"), 0),
                          (self.made("rate limit", ["cut by a limit of the account: x"]), 1), (self.made("interrupted", ["stopped by hand"]), 1),
                          (self.made("invalid", ["a model outside the plan: y"]), 1),
                          (self.made("error"), 1), (self.made("error", ruling="failed"), 0),
                          (self.made("error", ["the harness failed: z"], ruling="failed"), 1)):
            self.assertEqual(len(tb.remaining(plan, [run])), left, run["status"])

    def test_a_run_stopped_by_the_message_limit_stands(self):
        plan = [{"case": {"name": "1"}, "side": "plain", "setting": self.SETTING, "identity": None}]
        self.assertEqual(tb.remaining(plan, [self.made("message limit")]), [])

    def test_an_error_waits_for_a_ruling_and_the_suite_does_not_go_on(self):
        root = Path(tempfile.mkdtemp(prefix="tb-test-", dir="/var/tmp"))
        self.addCleanup(shutil.rmtree, root, ignore_errors=True)
        (root / "results" / "err-1").mkdir(parents=True)
        (root / "results" / "err-1" / "run.json").write_text(json.dumps(self.made("error", reason="boom", id="err-1") | {"refused_writes": 0, "agent_turns": 0}))
        done = subprocess.run([sys.executable, str(HERE.parent / "tb.py"), "suite", "--cases", "1", "--sides", "plain", "--yes", "--quiet", "1"],
                              env=os.environ | {"TB_ROOT": str(root)}, capture_output=True, text=True, timeout=60)
        self.assertNotEqual(done.returncode, 0, done.stdout)
        self.assertIn("err-1 ended by an error and waits for a ruling", done.stderr)
        self.assertEqual([p.name for p in (root / "results").iterdir()], ["err-1"])


if __name__ == "__main__":
    unittest.main()
