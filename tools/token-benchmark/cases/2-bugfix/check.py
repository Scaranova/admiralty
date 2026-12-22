from checklib import catches_the_bug, hidden, own_tests


def check(run):
    yield from hidden(run)
    yield own_tests(run)
    yield catches_the_bug(run)
