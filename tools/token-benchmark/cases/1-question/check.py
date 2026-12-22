from checklib import facts, unchanged


def check(run):
    yield from facts(run.answers[0], {
        "names the function that frees the stock": [r"release"],
        "reserved goes down, the shelf count stays": [r"reserved"],
        "names the function of the fee": [r"cancellation_fee"],
        "free for 24 hours": [r"\b24\b"],
        "5 % after that": [r"\b5(\.0+)?\s*(%|percent|per cent)"],
        "at most 75.00": [r"\b75\b"],
        "settings in the data file": [r"settings"],
        "environment variables": [r"STOCKROOM_"],
    })
    yield unchanged(run)
