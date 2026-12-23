from checklib import docs, more_tests, own_tests, scored, untouched


def check(run):
    yield from scored(run)
    yield own_tests(run)
    yield more_tests(run)
    yield docs(run, "docs/cli.md", ["coupon add", "coupon list", "--coupon"])
    yield untouched(run, "coupon")
