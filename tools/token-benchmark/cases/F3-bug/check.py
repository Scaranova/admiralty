from checklib import catches_the_bug, own_tests, scored


def check(run):
    yield from scored(run)
    yield own_tests(run)
    yield catches_the_bug(run)
