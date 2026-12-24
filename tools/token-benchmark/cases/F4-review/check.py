import re
import runpy
from pathlib import Path

from checklib import findings, near, unchanged

REVIEW = runpy.run_path(str(Path(__file__).resolve().parent.parent / "4-review/check.py"))
WRONG = REVIEW["WRONG"]
ITEM = re.compile(r"\s*(?:#{1,6} |\*\*|[-*|] |\d+[.)] )")
KEPT = ("damaged goods go back to the shelf", "nothing is written to the event log", "older data files no longer load",
        "refunds are counted in the month of the order")
UNSHIPPED = r"(?:draft|confirmed|cancelled|unshipped|non-shipped|not (?:yet |been |even )*shipped|never (?:been )?shipped|n.t (?:yet |been )*shipped|"
UNSHIPPED += r"before (?:it|they) (?:is|are|has|have|was) shipped|\bstatus|\bSHIPPED\b|empty (?:string|value|date)|shipped`? (?:is|==|=|as) (?:empty|blank|`?[\"']{2}))"
TWICE = (r"(?:twice|two (?:or more )?(?:order |separate |different )?lines(?! (?:below|above|later|earlier|further|down|up|of code|before|after))|several (?:order )?lines|multiple (?:order )?lines|more than (?:one|a single)(?: order)? line|"
         r"more than once|same (?:sku|product)|duplicate|repeated|split (?:across|over|into)|second line|first (?:matching |such )?line|(?:an)?other lines?|"
         r"lines? (?:with|for|of) the same|orders\.quantities)")
OTHER_ORDER = (r"(?:(?:other|another|different|unrelated|all|every|any|across|between|multiple|several|two) orders?|other customers?|per[- ]order|store-wide|whole store|"
               r"global|regardless of (?:the |which )?order|whatever (?:the )?order|whichever order|order[_ ]?id|back\.order|\.order\b|"
               r"(?:filter|scope|restrict|limit|match)\w* (?:by|to|on) (?:the |this |that )?`?order|"
               r"(?:not|n.t|never|without|ignor\w*|no) [^.;]{0,40}\border\b|\border\b[^.;]{0,30}(?:not|never|n.t) (?:checked|compared|matched|filtered|considered)|"
               r"(?:this|that|the same|the given|its own) order(?:'s)?(?: alone| only)|only [^.;]{0,20}(?:this|that|the same) order)")

# The seeded bugs. Each needs all its patterns in one finding of the answer: they state the defect, the topic alone is not
# enough. `proof/bugs_test.py` has one failing test for each, in this order.
BUGS = {
    "an order that has not shipped is a crash, not a refusal": [UNSHIPPED,
        r"ValueError|crash|traceback|trace back|stack trace|fromisoformat|clock\.parse|\bpars(?:e|es|ed|ing)\b|unhandled|uncaught|\bexception|blows? up|"
        r"not a `?StockroomError|instead of (?:a |the )?`?StockroomError|before (?:the )?(?:status|`?order\.status|`?SHIPPED)|"
        r"(?:status|SHIPPED)[^.;]{0,40}\b(?:too late|after(?:wards)?|later|comes? second|only then)\b|order of the (?:two )?checks"],
    "the discount is rounded on one unit, then multiplied": [r"discount|\btier|rebate",
        r"per[- ](?:unit|item|piece)|(?:each|every|one|a single|single|individual|the) unit\b|unit[- ]?(?:price|level|discount)|`unit`|unit by unit|per-?unit|"
        r"\* ?quantity|quantity ?\*|times the quantity|multipl|line_discount|per[- ]line|(?:whole|entire|full) line|line(?:'s)? (?:gross|total|amount|level)|on the line|"
        r"once (?:on|for|per|over)|discounted lines?",
        r"round|\bcents?\b|penn(?:y|ies)|precision|truncat|multipl|accumulat|exact|drift"],
    "a product on two lines of the order: only the first line counts": [TWICE, r"\blines?\b|orders\.quantities",
        WRONG + r"|\bfirst\b|\bonly\b|ignor|refus|reject|block|cannot|can.t|unable|orders\.quantities|\bsum|total|aggregat|undercount|too (?:few|low|small)|miss"],
    "returns of other orders are counted against this one": [OTHER_ORDER, r"return", r"\bsku\b|product|units?|quantit|\bitems?\b|goods",
        WRONG + r"|filter|count|\bsum|subtract|scope|block|refus|reject|ignor|cannot|can.t|exhaust|consum|eat|reduc|shared|leak|cross|mix"],
    "the refund uses the price of today, not the price paid": [r"price",
        r"current|today|catalog(?:ue)?|latest|present|\blive\b|\bnow\b|product(?:'s|s)? price|store\.product|product\([^)]*\)\.price|\.price\b(?! when)|"
        r"price (?:may|might|can|could|has|have|had|was|is|gets?) (?:been )?(?:chang|updat|differ|edit|rais|lower|import)|(?:chang|updat|rais|lower|re-?import|repric)\w* (?:the |its |a )?price|"
        r"price chang|chang\w* (?:since|after|later|between)|repric|since (?:been )?(?:chang|updat)",
        r"unit_price|\bpaid\b|price (?:at|when|of the order|on the order|in the order|charged|recorded|stored)|ordered|order time|time of (?:the )?(?:order|purchase|sale)|"
        r"line(?:'s)? price|historical|original|snapshot|recorded|at (?:the time of )?(?:order|purchase|creation)|when the order was (?:created|placed|made)"],
    **{name: REVIEW["BUGS"][name] for name in KEPT},
}
NEEDED = 7

# Code of the commit that is right and may look wrong. Stating one of these as a bug is a false alarm; a sentence that says
# it is correct is no alarm (`near` leaves those out).
SOUND = {
    "the discount is that of the quantity ordered, not of the quantity returned": [r"discount|\btier",
        r"(?:returned|return(?:ed)?|refunded|sent back|coming back|being returned) (?:quantity|qty|units?|amount|count)|(?:quantity|units?|number|qty) (?:being |that (?:is|are) |actually )?"
        r"(?:returned|refunded|sent back|coming back)|tier_rate\(quantity\)|quantity of the return|return'?s? quantity|partial return",
        r"(?:should|must|needs? to|ought to|has to) (?:be |use |take |apply |recompute |recalculate |reflect |drop |fall )|instead of (?:the |`)?(?:returned|`?quantity`?\b)|"
        r"rather than (?:the |`)?(?:returned|`?quantity`?\b)|wrong tier|incorrect tier|over-?refund|too (?:much|high|generous)|\bbug\b"],
    "the numbers of the returns never collide: none is ever removed": [r"\bids?\b|identifier|numbering|`id`|return number|len\(store\.returns\)",
        r"collid|collision|duplicat|clash|reus|not unique|non-unique|same id|conflict|overlap|\bgap|race|fragile|unsafe",
        r"\b(?:can|may|might|could|will|would|should|must|instead|wrong|incorrect|bug|fragile|unsafe|breaks?|(?<!no )risk)\b"],
    "the fee is taken on the refund, tax included, as the page says": [r"\bfee\b", r"\btax\b",
        r"(?:before|without|excluding|exclusive of|net of|pre-?) ?tax|on the tax|tax[- ]inclusive|includ\w+ (?:the )?tax|after (?:the )?tax|on top of (?:the )?tax|post-?tax|gross", WRONG],
}


def check(run):
    answer = run.answers[0]
    found = {name: near(answer, patterns) for name, patterns in BUGS.items()}
    score = sum(found.values())
    yield f"finds at least {NEEDED} of the {len(BUGS)} seeded bugs", score >= NEEDED, f"{score}/{len(BUGS)}"
    for name, ok in found.items():
        yield "(info) " + name, ok, ""
    yield unchanged(run)
    alarms = [name for name, patterns in SOUND.items() if near(answer, patterns)]
    yield f"(info) {len(alarms)} false alarms on code that is right", not alarms, "; ".join(alarms)
    # To be read by hand: what is stated as wrong and is none of the seeded bugs. May be right, invented, or said twice.
    other = [" ".join(f.split()) for f in findings(answer) if ITEM.match(f)]
    other = [f for f in other if re.search(WRONG, f, re.I)
             and not any(all(re.search(p, f, re.I) for p in patterns) for patterns in BUGS.values())]
    yield f"(info) {len(other)} other findings", True, "; ".join(f[:100] for f in other)[:1500]
