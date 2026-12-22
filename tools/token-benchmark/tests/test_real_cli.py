"""The installed claude, through the shim, confined, against a stand-in for the API: no model, no login, no token.

It has a home of its own, so it also checks what claude needs to write, without touching ~/.claude."""

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE.parent / "lib"), str(HERE)]
import fake_api
import measure

sys.path.insert(0, str(HERE.parent))
import tb

USER = lambda text: {"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": text}]}}


@unittest.skipUnless(shutil.which("claude"), "claude is not installed")
class RealCli(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        folder = tempfile.TemporaryDirectory(prefix="tb-real-", ignore_cleanup_errors=True)
        cls.addClassCleanup(folder.cleanup)
        root = Path(folder.name)
        config, repo, tmp, shell, results = root / "home/.claude", root / "repo", root / "tmp", root / "shell", root / "results"
        for path in (config, repo, tmp, shell, results, root / "bin"):
            path.mkdir(parents=True)
        (config / "settings.json").write_text("{}")
        cls.config, cls.repo, cls.outside = config, repo, root / "outside.txt"
        own = re.sub("[^A-Za-z0-9]", "-", str(repo))
        cls.closed = ["settings.json", "CLAUDE.md", "settings.local.json", "rules/a.md", "agents/a.md", "commands/a.md", "skills/a/SKILL.md", "hooks/a.sh",
                      "output-styles/a.md", "plugins/a.json", "keybindings.json", ".credentials.json", "p", "plan", "plans2/a.md", "projects2/a.md",
                      "projects/-home-other/memory/MEMORY.md", "projects/-/memory/MEMORY.md", f"projects/{own[:-1]}/memory/MEMORY.md", "projects/CLAUDE.md"]
        cls.open = [f"projects/{own}/memory/MEMORY.md", "plans/a.md"]
        write = lambda name: {"name": "Write", "input": {"file_path": str(config / name), "content": "changed"}}
        cls.api = fake_api.Api([
            f"echo in > a.txt; echo t > $TMPDIR/t && echo temporary ok; echo no > {cls.outside}; echo no > ~/.claude/no.txt; echo end",
            *map(write, cls.closed + cls.open),
            {"name": "Agent", "input": {"description": "Look", "prompt": "Say hi", "subagent_type": "Explore", "model": "haiku"}}])
        cls.addClassCleanup(cls.api.close)
        collector = measure.Collector(results)
        for source, target in (("shim.py", root / "bin/claude"), ("confine.py", root / "bin/confine.py"), ("shell.py", shell / "bash"), ("confine.py", shell / "confine.py")):
            shutil.copy(HERE.parent / "lib" / source, target)
            target.chmod(0o755)
        both = [str(repo), str(tmp)]
        conf = {"claude": str(Path(shutil.which("claude")).resolve()), "procs": str(results / "procs"), "collector": collector.url,
                "pin": {"model": "claude-opus-5-6", "effort": "medium"}, "models": {"opus": "claude-opus-5-6", "haiku": "claude-haiku-5-5"},
                "restore": {}, "remove": [], "tmp": str(tmp), "shell": str(shell / "bash"), "network": True, "folders": [*both, str(config)],
                "shell_folders": [*both, str(config / "shell-snapshots"), str(config / "session-env")], "deny": tb.denied(config, repo)}
        for path in (root / "bin", shell):
            (path / "shim.json").write_text(json.dumps(conf))
        env = {k: v for k, v in os.environ.items() if not k.startswith(("CLAUDE", "ADMIRALTY", "ANTHROPIC", "OTEL"))}
        env |= {"HOME": str(root / "home"), "ANTHROPIC_BASE_URL": cls.api.url, "ANTHROPIC_API_KEY": "sk-ant-not-a-key"}
        process = subprocess.Popen([root / "bin/claude", "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
                                    "--permission-mode", "acceptEdits", "--permission-prompt-tool", "stdio"],
                                   cwd=repo, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        cls.addClassCleanup(process.stdout.close)

        def send(data):
            process.stdin.write(json.dumps(data).encode() + b"\n")
            process.stdin.flush()
        send(USER("Go."))
        cls.asked, cls.results, compacted, tasks = [], [], False, []
        limit = time.time() + 45
        for line in process.stdout:
            event = json.loads(line)
            if time.time() > limit:
                process.kill()
                raise AssertionError("claude did not finish")
            if event["type"] == "control_request":
                cls.asked.append(event["request"]["tool_name"])
                send({"type": "control_response", "response": {"subtype": "success", "request_id": event["request_id"],
                      "response": {"behavior": "allow", "updatedInput": event["request"]["input"]}}})
            elif event.get("subtype") == "background_tasks_changed":
                tasks = event["tasks"]
            elif event["type"] == "user" and not event.get("parent_tool_use_id"):
                cls.results.append(json.dumps(event["message"]["content"]))
            elif event["type"] == "result" and compacted:
                process.stdin.close()
            elif event["type"] == "result" and not tasks:
                compacted = True
                send(USER("/compact"))
        cls.code = process.wait(20)
        time.sleep(0.5)
        collector.close()
        cls.calls, cls.trouble = collector.calls, collector.trouble
        cls.proc = measure.processes(results)[0]

    def test_it_works_confined(self):
        self.assertEqual(self.code, 0)
        self.assertEqual((self.repo / "a.txt").read_text(), "in\n")
        first = self.results[0]
        self.assertIn("temporary ok", first)
        self.assertEqual(first.count("Permission denied"), 2, first)
        self.assertFalse(self.outside.exists() or (self.config / "no.txt").exists())

    def test_its_file_tools_leave_what_claude_loads_alone(self):
        self.assertEqual((self.config / "settings.json").read_text(), "{}")
        for name, result in zip(self.closed, self.results[1:]):
            with self.subTest(name):
                self.assertRegex(result, "denied by your permission settings|tools cannot write them")      # the login has a guard of its own
                self.assertTrue(name == "settings.json" or not (self.config / name).exists())

    def test_its_file_tools_keep_the_memory_and_the_plans_of_the_run(self):
        self.assertEqual([(self.config / name).read_text() for name in self.open], ["changed"] * 2, self.results[-3:])

    def test_the_plan_usage_is_asked_without_a_model(self):
        before = len(self.api.requests)
        with tempfile.TemporaryDirectory() as home:
            env = {k: v for k, v in os.environ.items() if not k.startswith(("CLAUDE", "ADMIRALTY", "ANTHROPIC", "OTEL"))}
            env |= {"HOME": home, "ANTHROPIC_BASE_URL": self.api.url, "ANTHROPIC_API_KEY": "sk-ant-not-a-key", "DISABLE_AUTOUPDATER": "1"}
            done = subprocess.run(["claude", "-p", "/usage", "--output-format", "json", "--strict-mcp-config", "--no-session-persistence"], cwd=home, env=env,
                                  stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=40)
        self.assertEqual((json.loads(done.stdout)["modelUsage"], len(self.api.requests)), ({}, before))

    def test_permissions_are_asked_over_stdio(self):
        self.assertIn("Bash", self.asked)

    def test_everything_is_counted_on_the_pinned_model(self):
        self.assertEqual((self.trouble, measure.reconcile(self.proc, self.calls)), ([], ("matched", [])))
        self.assertEqual(len(self.calls), len(self.api.requests))
        self.assertEqual({r["model"] for r in self.api.requests}, {"claude-opus-5-6"})      # the subagent asked for haiku
        self.assertEqual({(c["write_5m"], c["write_1h"]) for c in self.calls}, {(100, 200)})        # as the API split them
        self.assertEqual({c["effort"] for c in self.calls}, {"medium"})
        self.assertTrue({"sdk", "compact"} <= {c["source"] for c in self.calls})
        self.assertTrue(any(c["source"].startswith("agent:") for c in self.calls))
        self.assertGreaterEqual(self.proc["compactions"], 1)


if __name__ == "__main__":
    unittest.main()
