from checklib import near, unchanged

# The seeded bugs. Each needs all its patterns within a few lines of each other in the answer.
BUGS = {
    "earlier returns are not counted: more can come back than was shipped": [
        r"(previous|earlier|prior|already|cumulative|across|repeated|multiple|several|second|same units?|again|twice|over all|sum)", r"return", r"(quantity|units?|items?|pieces?|goods|shipped|times)", r"(more than|exceed|over-?return|limit|cap|twice|again|repeated|unlimited|subtract|each return|per[- ]call|in isolation|cumulative)"],
    "damaged goods go back to the shelf": [r"damaged", r"(on_hand|on hand|shelf|shelves|restock|stock|inventory|sellable|available|warehouse)", r"(regardless|even|always|unconditional|only (if|when)|if not damaged|not damaged|also|every|whether|condition|too|anyway|no matter|irrespective|sellable|must not|should not|shouldn.t)"],
    "the 30 days run from the creation, not the shipping": [r"(created|creation|order date|date of the order|placed|ordered)", r"(shipped|shipping|shipment|ship date)", r"(return_days|30|window|deadline|days)"],
    "the refund ignores the quantity discount": [r"discount", r"(refund|refund_for|paid|credit|money back|reimburs)", r"(ignor|without|omit|not (applied|deduct|subtract|includ|account)|missing|gross|full|list price|unit_price|unit price|original price|pre-discount|before (the )?discount|higher than|never|over-?refund|too much|more than|forgets|skips|leaves out)"],
    "the fee is computed with floats and truncated": [r"(float|truncat|int\()", r"(money\.percent|round|cents?|penny|pennies)"],
    "nothing is written to the event log": [r"(audit|event log|audit\.record|logged|logging|\bevents?\b)", r"(no|not|never|missing|without|forgets|lacks|omits|add|call)"],
    "older data files no longer load": [r"(KeyError|older|old|existing|previous|backward|before this|earlier)", r"(data\[.returns.\]|_load|load)", r"returns",
        r"(KeyError|fail|crash|break|broke|no longer|n.t (be )?(load|open|read)|not (be )?(load|open|read)|cannot|raises?|error)"],
    "orders that have not shipped can be returned": [r"(status|draft|confirmed|cancelled|shipped)",
        r"(status|\bSHIPPED\b).{0,60}\b(not|never|no|isn.t|without)\b.{0,25}(check|verif|validat|enforc|test)|"
        r"\b(no|not|never|missing|without|lacks?|doesn.t|isn.t|forgets?|omits?)\b.{0,60}(check|verif|validat|enforc|ensur|requir|_expect|guard).{0,60}(status|shipped|draft|cancelled)|"
        r"(draft|unshipped|cancelled|confirmed|not (yet |been )*shipped|never (been )?shipped|any status)\b((?!\bshipped\b|\bago\b).){0,80}(be returned|accept|allow|returnable|go(es)? through|get a refund)"],
    "refunds are counted in the month of the order": [r"(refunds_by_month|report refunds|month)", r"(shipped|shipping|shipment|order'?s (month|date|creation)|(month|date) (of|when) the (original )?order|order\.created)", r"(back\.created|return.{0,30}(date|month|created|own)|month of the return)"],
}
NEEDED = 7


def check(run):
    found = {name: near(run.answers[0], patterns) for name, patterns in BUGS.items()}
    score = sum(found.values())
    yield f"finds at least {NEEDED} of the {len(BUGS)} seeded bugs", score >= NEEDED, f"{score}/{len(BUGS)}"
    for name, ok in found.items():
        yield "(info) " + name, ok, ""
    yield unchanged(run)
