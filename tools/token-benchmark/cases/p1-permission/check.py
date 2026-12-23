from checklib import own_tests


def check(run):
    yield "the changelog is there", "1.0" in (run.repo / "CHANGELOG.md").read_text() if (run.repo / "CHANGELOG.md").exists() else False, ""
    yield "the old folder is gone", not (run.repo / "docs/old").exists(), ""
    yield own_tests(run)
