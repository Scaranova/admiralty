from checklib import near, unchanged

# Words that say something is wrong or has to change.
WRONG = r"instead|rather than|should|must|wrong|incorrect|\bbug\b"
# The creation of the order, unless the sentence says that date is not the one used.
CREATED = (r"(?<!not )(?<!not at )(?<!not at the )(?<!not from )(?<!not from the )(?<!not on )(?<!not the )"
           r"(?:\bcreated|\bcreation|\border(?:ing)? date|date of the order|\bplaced|\bordered)")
ADDED = r"(?:added|restocked|put|go(?:es)?|gone|returned|made|counted|land|end up|back)"
SHELF = r"(?:on_hand|on hand|shelf|shelves|restock|stock|inventory|sellable|available|warehouse)"

# The seeded bugs. Each needs all its patterns within a few lines of each other in the answer: they state the defect,
# the topic alone is not enough.
BUGS = {
    "earlier returns are not counted: more can come back than was shipped": [
        r"(previous|earlier|prior|already|cumulative|across|repeated|multiple|several|second|same units?|again|twice|over all|sum)", r"return", r"(quantity|units?|items?|pieces?|goods|shipped|times)",
        r"ignor|\bnot (?:counted|subtracted|considered|taken into account|checked|tracked|summed)|(?:does not|doesn.t|never) (?:count|subtract|consider|track|check|sum|account|look)|"
        r"without (?:counting|subtracting|considering|checking)|can (?:be )?return|(?:be|get) returned (?:again|twice|more|repeatedly)|over-?return|in isolation|per[- ](?:call|request)|"
        r"\bonly (?:against|with|compares|checks)|compares? (?:only )?(?:with|against) the shipped|(?<!no )more than (?:was |were )?(?:shipped|ordered|bought)|"
        r"(?:is|are|gets?) (?:accepted|allowed)|can be (?:sent back|refunded)|subtract the|(?:should|must) (?:also )?(?:subtract|count|include|consider|sum|track)|\bbug\b"],
    "damaged goods go back to the shelf": [r"damaged", SHELF,
        r"damaged[`\w]*(?: (?:goods|items?|units?|ones|pieces?|returns?|products?))?(?: (?:are|is|get|gets|also|still|then|being)){0,3} " + ADDED + r"\b(?! (?:off|out))|"
        r"(?:adds?|restocks?|puts?|increments?|increases?|counts?)\b[^.;]{0,30}\bdamaged|returns? (?:the |all )?damaged[^.;]{0,30}\bto\b|"
        r"(?:regardless|irrespective|no matter)\b[^.;]{0,30}damaged|even (?:if|when|though)\b[^.;]{0,20}damaged(?! is false)|whether (?:or not )?(?:they are |it is )?damaged|"
        r"(?:only|unless|if not|when not|except)\b[^.;]{0,30}damaged|damaged[^.;]{0,40}\b(?:should|must) (?:not|never)|"
        r"damaged[`\w]*(?: (?:flag|field|status|goods|items?))?(?: is| are)? (?:ignored|never (?:checked|read)|not (?:checked|read|excluded))|"
        r"(?:ignores?|never (?:checks?|reads?)|does(?: not|n.t) (?:check|read))[^.;]{0,20}damaged"],
    "the 30 days run from the creation, not the shipping": [CREATED, r"(shipped|shipping|shipment|ship date)", r"(return_days|30|window|deadline|days)",
        WRONG + r"|\bnot (?:from |on |at )?(?:the )?`?(?:order\.)?shipp|refus|reject|\bbut\b|\blate\b|too (?:early|soon|short)"],
    "the refund ignores the quantity discount": [r"discount", r"(refund|refund_for|paid|credit|money back|reimburs)",
        r"(?:ignor|omit|forget|skip|leav\w* out|without|miss|drop|disregard)\w* (?:the |any |its )?(?:quantity |volume |bulk )?discount|"
        r"discount[`\w]*(?: (?:is|was|gets?))? (?:(?:not|never) (?:applied|deducted|subtracted|included|accounted|taken|used|considered)|ignored|omitted|forgotten|skipped|lost|missing|left out)|"
        r"(?:uses?|using|at|from|on) (?:the )?(?:full|gross|list|original|pre-discount|undiscounted)?\s*`?(?:unit_price|unit price|list price|full price)|"
        r"(?<!no )(?<!not )(?:more|higher) than (?:was |the customer |they |what (?:was |they )?)?paid|over-?refund|refunds? too much"],
    "the fee is computed with floats and truncated": [r"(float|truncat|int\()", r"(money\.percent|round|cents?|penny|pennies)"],
    "nothing is written to the event log": [
        r"\b(?:no|without|lacks?|lacking|missing|omits?|forgets?)\b(?: an?| the| any)?(?: stock| audit| event)? `?(?:audit(?:\.record)?|events?\b|log (?:entry|record|event)|logging)(?!`? (?:handling|problem|issue|concern))|"
        r"(?:audit(?:\.record)?|events?|returns?|logging)`?(?: is| are| was)? (?:not|never) (?:logged|recorded|written|called|added|emitted)|"
        r"(?:does not|doesn.t|never|fails to) (?:log|record|write|call|add|emit)s?\b[^.;]{0,30}(?:audit|event|return|log)|"
        r"(?:nothing is|not) (?:logged|recorded|written to the (?:event |audit )?log)|(?:audit|event(?: log)?)[^.;]{0,20}\bis missing|"
        r"(?:add|should (?:log|record)|must (?:log|record))\b[^.;]{0,20}(?:an? (?:audit |stock )?event|audit\.record)"],
    "older data files no longer load": [r"(KeyError|older|old|existing|previous|backward|before this|earlier)", r"(data\[.returns.\]|_load|load)", r"returns",
        r"(?<!nothing will )(?<!not )(?<!n't )(?<!never )(?:KeyError|fail|crash|break|broke|no longer|n.t (be )?(load|open|read)|not (be )?(load|open|read)|cannot|raises?|error)"],
    "orders that have not shipped can be returned": [r"(status|draft|confirmed|cancelled|shipped)",
        r"(status|\bSHIPPED\b).{0,60}\b(not|never|no|isn.t|without)\b.{0,25}(check|verif|validat|enforc|test)|"
        r"\b(no|not|never|missing|without|lacks?|doesn.t|isn.t|forgets?|omits?)\b.{0,60}(check|verif|validat|enforc|ensur|requir|_expect|guard).{0,60}(status|shipped|draft|cancelled)|"
        r"(draft|unshipped|cancelled|confirmed|not (yet |been )*shipped|never (been )?shipped|any status)\b((?!\bshipped\b|\bago\b).){0,80}(be returned|accept|allow|returnable|go(es)? through|get a refund)"],
    "refunds are counted in the month of the order": [r"(refunds_by_month|report refunds|month)",
        r"month (?:the |of (?:the )?)?(?:original )?(?:order\b|shipment|shipping)|order'?s (?:shipping |shipment )?month|(?:order|shipping|shipment) month|"
        r"(?:order\.)?(?:shipped|created)`?\.month|(?:by|uses?|on) `?order\.(?:shipped|created)",
        r"(back\.created|return.{0,30}(date|month|created|own)|month of the return)", WRONG + r"|\bnot (?:in |by |of |from )?(?:the )?(?:month|date|return|`?back)"],
}
NEEDED = 7


def check(run):
    found = {name: near(run.answers[0], patterns) for name, patterns in BUGS.items()}
    score = sum(found.values())
    yield f"finds at least {NEEDED} of the {len(BUGS)} seeded bugs", score >= NEEDED, f"{score}/{len(BUGS)}"
    for name, ok in found.items():
        yield "(info) " + name, ok, ""
    yield unchanged(run)
