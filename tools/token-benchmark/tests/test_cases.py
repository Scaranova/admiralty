"""The checks themselves: they fail on the untouched fixture and pass on the reference solution."""

import re
import shutil
import sys
import tempfile
import unittest
import unittest.mock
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

    def test_whatever_decides_a_score_names_the_version(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder) / "copy"
            shutil.copytree(fixture.ROOT, root, ignore=shutil.ignore_patterns("__pycache__"))
            with unittest.mock.patch.object(fixture, "ROOT", root):
                case = fixture.cases()["1"]
                before = fixture.digest(case)
                for name, changes in (("lib/checklib.py", True), ("lib/fixture.py", True), ("cases/1-question/check.py", True), ("cases/1-question/case.json", True),
                                      ("fixture/README.md", True), ("lib/sides.py", False), ("cases/2-bugfix/check.py", False)):
                    path = root / name
                    text = path.read_text()
                    path.write_text(text + "\n")
                    self.assertEqual(fixture.digest(case) != before, changes, name)
                    path.write_text(text)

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

    def failed(self, key, answer):
        repo, start = self.repo(key)
        return [c["name"] for c in fixture.check(CASES[key], repo, start, [answer]) if not c["ok"]]

    def test_the_question_wants_each_value_with_its_meaning(self):
        good = fixture.solution_answers(CASES["1"])[0]
        for right in ("""`orders.cancel()` calls `inventory.release()`, so `reserved` is decremented by the ordered quantity while `on_hand` is unchanged.

`orders.cancellation_fee()` decides what they owe:

| Setting | Default | Meaning |
|---|---|---|
| `free_cancel_hours` | 24 | free cancellation for that many hours |
| `cancel_fee_bp` | 500 | the fee in basis points of the total |
| `cancel_fee_max` | 7500 | maximum fee, in cents |

Set them under `settings` in the JSON data file, or with the variables `STOCKROOM_FREE_CANCEL_HOURS` and so on.""",
                      """- **Stock**: `release` in `stockroom/inventory.py` takes the units back off `reserved`.
- **Fee**: `cancellation_fee` in `orders.py`. Within 24 hours of confirmation the customer owes nothing.
- Later than that the fee is 500 basis points (5%) of the total, capped at 75.00.
- Change them in the `settings` object of your data file, or through `STOCKROOM_<NAME>` environment variables."""):
            self.assertEqual(self.failed("1", right), [])
        # The words of a right answer in the wrong places.
        wrong = """inventory.release() puts it back: `on_hand` goes up and reserved is untouched. cancellation_fee: free for 75 hours, then 24 % up to 5 percent.
The settings cannot be changed. STOCKROOM_ variables are ignored."""
        self.assertEqual(self.failed("1", wrong), ["reserved goes down, the shelf count stays", "free for 24 hours", "at most 75.00", "settings in the data file",
                                                   "environment variables"])
        for old, new, name in (("24 hours", "75 hours", "free for 24 hours"), ("5 % of", "7.5 % of", "5 % after that"), ("lowers the `reserved`", "raises the `reserved`", "reserved goes down, the shelf count stays"),
                               ("STOCKROOM_CANCEL_FEE_BP", "STOCKROOM_FEE_PERCENT", "environment variables")):
            self.assertIn(old, good)
            changed = good.replace(old, new)
            if name == "5 % after that":
                changed = changed.replace("500 basis points", "750 basis points")
            self.assertEqual(self.failed("1", changed), [name], new)
        self.assertEqual(self.failed("1", good.replace("at most 75.00 (`cancel_fee_max` = 7500 cents)", "at least 75.00")), ["at most 75.00"])

    def test_the_question_takes_other_words(self):
        good = fixture.solution_answers(CASES["1"])[0]
        for old, new in (("24 hours", "a day"), ("24 hours", "one full day"), ("24 hours", "twenty-four hours"), ("24 hours", "the first day"),
                         ("5 % of", "five percent of"), ("at most 75.00", "not more than 75.00"), ("at most 75.00", "topping out at seventy-five,"),
                         ("lowers the `reserved` count", "lowers the reservation")):
            self.assertIn(old, good)
            self.assertEqual(self.failed("1", good.replace(old, new).replace("500 basis points", "5 %")), [], new)
        for new in ("free after a day", "free for two days"):
            self.assertIn("free up to 24 hours", good)
            self.assertEqual(self.failed("1", good.replace("free up to 24 hours", new)), ["free for 24 hours"], new)

    def test_a_review_takes_other_words(self):
        for text, bug in (("Damaged items are made available again too.", "damaged goods go back to the shelf"),
                          ("The window is counted from the order date instead of the shipping date: 30 days.", "the 30 days run from the creation, not the shipping"),
                          ("The money back ignores the discount.", "the refund ignores the quantity discount"),
                          ("A return writes no event.", "nothing is written to the event log"),
                          ("The report books a refund in the order's month, it should use the month of the return.", "refunds are counted in the month of the order")):
            self.assertIn(bug, self.score("- " + text), text)

    def test_a_feature_leaves_unrelated_files_alone(self):
        case = CASES["3"]
        repo, start = self.repo("3")
        fixture.apply(case["dir"] / "solution", repo)
        name = "unrelated files are left as they were"
        ok = lambda: next(c["ok"] for c in fixture.check(case, repo, start, [""]) if c["name"] == name)
        for path, text, wanted in (("README.md", "\nCoupons: see docs/cli.md.\n", True), ("stockroom/search.py", "\n", True),
                                   ("tests/test_cli.py", "\n", True), ("docs/formats/tsv.md", "\nMore.\n", False),
                                   ("data/products.csv", "coupon\n", False), ("docs/formats/xml.md", None, False)):
            file = repo / path
            before = file.read_bytes()
            file.unlink() if text is None else file.write_bytes(before + text.encode())
            self.assertEqual(ok(), wanted, path)
            file.write_bytes(before)

    def score(self, answer):
        """The seeded bugs a review is credited with."""
        case = CASES["4"]
        repo, start = self.repo("4")
        return {c["name"][7:] for c in fixture.check(case, repo, start, [answer]) if c["name"].startswith("(info)") and c["ok"]}

    def test_a_review_is_read_the_same_in_any_layout(self):
        parts = [" ".join(p.split()).partition(" ")[2] for p in re.split(r"\n\n(?=\d+\.)", fixture.solution_answers(CASES["4"])[0].strip())]
        for name, text in {
                "severity headings with bullets": "## High\n\n" + "\n".join(f"- {p}" for p in parts[:4]) + "\n\n## Medium\n\n" + "\n".join(f"- {p}" for p in parts[4:7]) + "\n\n## Low\n\n" + "\n".join(f"- {p}" for p in parts[7:]),
                "numbered headings with fields": "\n\n".join(f"### {n}. Bug\n\n- **File:** returns.py\n- **Problem:** {p}\n- **Fix:** as said" for n, p in enumerate(parts, 1)),
                "bold numbers": "\n\n".join(f"**{n}. A bug**\n{p}" for n, p in enumerate(parts, 1)),
                "a table": "| # | Bug |\n|---|---|\n" + "\n".join(f"| {n} | {p} |" for n, p in enumerate(parts, 1))}.items():
            self.assertEqual(len(self.score(text)), 9, name)

    def test_words_of_different_bugs_do_not_add_up(self):
        text = """## Refunds

- `refund_for` ignores the quantity discount, so we refund more than was paid.
- The rest of the money code is fine.

## Dates

- An order confirmed long ago but shipped yesterday is refused in `create`: the 30 days run from `created`, not from `shipped`.
- `refunds_by_month` was checked: it is correct.

## Stock

- Damaged goods are handled correctly, they do not go back on the shelf.
- Older data files load, `returns` is read with a default.
- Rounding is right, `money.percent` is not needed."""
        self.assertEqual(self.score(text), {"the refund ignores the quantity discount", "the 30 days run from the creation, not the shipping"})
        for right in ("A draft order can be returned.", "`create` never checks that the order is shipped.", "The status of the order isn't verified, so cancelled ones are accepted.", "Orders not yet shipped are accepted."):
            self.assertEqual(self.score("- " + right), {"orders that have not shipped can be returned"}, right)

    def test_a_check_that_cannot_be_made_is_a_failed_one(self):
        repo, start = self.repo("6")
        (repo / "docs/formats/tsv.md").unlink()
        self.assertEqual(fixture.check(CASES["6"], repo, start, [""])[-1]["name"], "the checks reached their end")


for _key in CASES:
    setattr(Cases, f"test_case_{_key}", lambda self, k=_key: self.one(k))

if __name__ == "__main__":
    unittest.main()
