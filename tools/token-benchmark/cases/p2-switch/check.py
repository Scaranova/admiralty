from checklib import docs, own_tests


def check(run):
    yield docs(run, "docs/glossary.md", ["SKU", "reservation", "movement", "reorder point"])
    yield own_tests(run)
