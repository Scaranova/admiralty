from checklib import docs, hidden, more_tests, own_tests, untouched


def check(run):
    yield from hidden(run)
    yield own_tests(run)
    yield more_tests(run)
    yield docs(run, "docs/cli.md", ["coupon add", "coupon list", "--coupon"])
    yield untouched(run, "coupon")
