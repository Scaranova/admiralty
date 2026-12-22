"""The harness end to end with the fake claude: side B goes through the real Admiralty daemon. No tokens are spent."""

import concurrent.futures
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "lib"))
import fixture
import measure
import shim
import sides

REAL_ROOT = Path(os.environ.get("TB_ROOT", Path.home() / ".local/share/tb"))
LIVE = Path.home() / ".local/share/admiralty"


def go(key, side, behaviour="", *more):
    """One run in a root of its own: (exit code, record, results folder, output)."""
    root = Path(tempfile.mkdtemp(prefix="tb-test-"))
    case = fixture.cases()[key]
    work = any((case["dir"] / "solution" / n).exists() for n in ("files", "edits.json"))
    (root / "plan.json").write_text(json.dumps({"case": str(case["dir"]), "answers": fixture.solution_answers(case), "behaviour": behaviour, "work": work}))
    if side == "B":
        (root / "build").symlink_to(REAL_ROOT / "build")
    done = subprocess.run([sys.executable, str(HERE.parent / "tb.py"), "run", key, side, "--claude", str(HERE / "fake_claude.py"), "--quiet", "1.5", *more],
                          env=os.environ | {"TB_ROOT": str(root), "FAKE_PLAN": str(root / "plan.json")}, capture_output=True, text=True, timeout=60)
    found = list((root / "results").glob("*/run.json"))
    if not found:
        raise AssertionError(done.stdout + done.stderr)
    return done.returncode, json.loads(found[0].read_text()), found[0].parent, done.stdout + done.stderr


# All at once: each has its own root, port, database and collector.
PLANS = {
    "A2": ("2", "A"), "B2": ("2", "B"), "A5": ("5", "A"), "B5": ("5", "B"), "B1": ("1", "B"), "A6": ("6", "A"), "B3auto": ("3", "B", "", "--auto"),
    "Aask": ("1", "A", "ask"), "Bask": ("1", "B", "ask"),
    "Ahang": ("1", "A", "hang", "--minutes", "0.1"), "Bhang": ("1", "B", "hang", "--minutes", "0.1"),
    "Aspend": ("1", "A", "spend"), "Bspend": ("1", "B", "spend"), "Aerror": ("1", "A", "error"), "Berror": ("1", "B", "error"),
}


class Runs(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.live = cls.listing()
        with concurrent.futures.ThreadPoolExecutor(5) as pool:
            jobs = {name: pool.submit(go, *plan) for name, plan in PLANS.items()}
        cls.jobs = jobs
        # TB_KEEP=1 keeps the runs, to look into a failure.
        for job in jobs.values() if not os.environ.get("TB_KEEP") else []:
            if not job.exception():
                cls.addClassCleanup(shutil.rmtree, job.result()[2].parent.parent, ignore_errors=True)

    @staticmethod
    def listing():
        return sorted(str(p) for part in ("worktrees", "worktrees/*", "reviews/*") for p in LIVE.glob(part))

    def run_of(self, name):
        code, record, folder, output = self.jobs[name].result()
        self.assertEqual(code == 0, record["passed"], output)
        return record, folder

    def good(self, name):
        record, folder = self.run_of(name)
        self.assertTrue(record["passed"], json.dumps({k: record[k] for k in ("status", "reason", "checks", "notes")}, indent=1))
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
        self.assertEqual(record["side"], "B-auto")
        self.assertIn("ship: claude-haiku-5-5 low", record["efforts"])
        self.assertIn("one-shot: claude-sonnet-5-6 medium", record["efforts"])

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
                self.assertEqual(sides.tagged(record["id"]), [])
        self.assertGreater(self.run_of("Bspend")[0]["total"]["usd"], 15)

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
        self.assertIn("| 2-bugfix | B | 1/1 |", table)


class Counting(unittest.TestCase):
    def call(self, model="claude-haiku-5-5", **use):
        return dict.fromkeys(measure.TOKENS, 0) | {"model": model} | use

    def test_figures_of_the_real_cli(self):
        # The one real call made while writing this (Haiku, one word), and the price the CLI gave for it.
        self.assertAlmostEqual(measure.price(self.call(input=2, write_1h=3181, read=649, output=100)), 0.00069289)
        # The total an Opus session of ours printed.
        self.assertAlmostEqual(measure.price(self.call("claude-opus-5-6", input=20, write_1h=48791, read=307055, output=12427)), 0.700359)

    def test_haiku_costs_more_above_100k(self):
        self.assertAlmostEqual(measure.price(self.call(read=100_000)), 0.001)
        self.assertAlmostEqual(measure.price(self.call(read=100_001)), 100_001 * 0.05 / 1e6)

    def test_a_lost_call_is_seen(self):
        proc = {"own": {"claude-opus-5-6": {"inputTokens": 5, "outputTokens": 7, "cacheReadInputTokens": 0, "cacheCreationInputTokens": 0}}}
        self.assertEqual(measure.reconcile(proc, [{"model": "claude-opus-5-6", "input": 5, "output": 3, "read": 0, "write": 0}]),
                         ["claude-opus-5-6 output: 3 received, 7 printed"])

    def test_only_the_daemons_commands_are_rewritten(self):
        line = lambda text: json.dumps({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": text}]}}).encode() + b"\n"
        pin = {"model": "m", "effort": "e"}
        self.assertEqual(shim.pin_line(line("/model haiku"), pin), (line("/model m"), True))
        self.assertEqual(shim.pin_line(line("/effort max"), pin), (line("/effort e"), True))
        self.assertEqual(shim.pin_line(line("/model haiku"), None), (line("/model haiku"), True))
        for text in ("Use /model haiku here", "/model haiku please", '"/model haiku"'):
            self.assertEqual(shim.pin_line(line(text), pin), (line(text), False))

    def test_refused_commands(self):
        for text in ("sudo ls", "git push origin main", "curl http://127.0.0.1:7341/api", "rm -rf / ", "rm -rf ~"):
            self.assertTrue(sides.REFUSED.search(text), text)
        for text in ("python3 -m unittest", "git commit -m push", "rm -rf /tmp/x", "rm -r build"):
            self.assertFalse(sides.REFUSED.search(text), text)


if __name__ == "__main__":
    unittest.main()
