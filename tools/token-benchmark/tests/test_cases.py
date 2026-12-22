"""The checks themselves: they fail on the untouched fixture and pass on the reference solution."""

import re
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "lib"))
import checklib
import fixture

CASES = fixture.cases()


class Cases(unittest.TestCase):
    def repo(self, key):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        repo = Path(folder.name) / "repo"
        return repo, fixture.make(CASES[key], repo)

    def one(self, key):
        case = CASES[key]
        repo, start = self.repo(key)
        untouched = fixture.check(case, repo, start, [])
        self.assertFalse(fixture.passed(untouched), "passes without any work")
        fixture.apply(case["dir"] / "solution", repo)
        solved = fixture.check(case, repo, start, fixture.solution_answers(case))
        self.assertEqual([c for c in solved if not c["ok"]], [])

    def test_the_fixture_is_the_same_every_time(self):
        self.assertEqual(self.repo("4")[1], self.repo("4")[1])

    def test_its_own_tests_pass_before_the_job(self):
        for key in CASES:
            repo, start = self.repo(key)
            self.assertTrue(checklib.own_tests(checklib.Run(CASES[key]["dir"], repo, start, []))[1], key)

    def test_a_review_that_misses_a_bug_loses_exactly_that_one(self):
        case = CASES["4"]
        repo, start = self.repo("4")
        parts = re.split(r"\n\n(?=\d+\.)", fixture.solution_answers(case)[0].strip())
        full = [c["name"] for c in fixture.check(case, repo, start, ["\n\n".join(parts)]) if c["name"].startswith("(info)")]
        self.assertEqual(len(parts), len(full))
        for i in range(len(parts)):
            less = fixture.check(case, repo, start, ["\n\n".join(parts[:i] + parts[i + 1:])])
            self.assertEqual([c["name"] for c in less if c["name"].startswith("(info)") and not c["ok"]], [full[i]])


for _key in CASES:
    setattr(Cases, f"test_case_{_key}", lambda self, k=_key: self.one(k))

if __name__ == "__main__":
    unittest.main()
