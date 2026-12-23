from checklib import docs, facts, hidden, own_tests


def check(run):
    yield from hidden(run)
    yield own_tests(run)
    yield from facts(run.answers[6], {"the three largest corrections": [r"BRUSH-12", r"LAMP-6", r"WASH-6", r"\b15\b"]})
    yield docs(run, "docs/cli.md", ["--note", "order list", "report movements", "--tag TAG"])
    yield docs(run, "CHANGELOG.md", ["Unreleased", "note", "order list", "SKU", "report movements", "order ship", "--tag"])
