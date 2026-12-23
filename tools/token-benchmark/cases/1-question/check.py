import re

from checklib import says, unchanged

VARIABLES = {"STOCKROOM_FREE_CANCEL_HOURS", "STOCKROOM_CANCEL_FEE_BP", "STOCKROOM_CANCEL_FEE_MAX"}
# 24 hours, also in words.
DAY = r"(?<![\d.,])24(?:\.0)?[\s-]*(?:h\b|hours?\b|hrs?\b)|(?<!half )(?<!not )\b(?:a|one|1|first)[\s-]+(?:full |whole )?day\b(?!\s+(?:more|longer|extra))|\btwenty[- ]four[\s-]+hours?\b"
FEE = r"\bfees?\b|cancel|charg|owe|\bpay|\btotal\b|order value|\bcosts?\b"
FREE = r"(?<!never )(?<!not )(?<!no longer )\bfree|no (?:fee|charge)|nothing|\bzero\b|without (?:a |any )?(?:fee|charge)|not charged|\bfee\W+(?:is |of )?0\b"

SUM = r"\bseventy[- ]five\b|(?<![\d.,])75(?:[.,]00)?(?![\d%]|[.,]\d|\s*(?:%|percent|per cent|hours|h\b))|(?<![\d.,])7[,. ]?500\b"
MOST = r"max|at most|\bcap|up to|limit|ceiling|never (?:more|above|over|exceed)|no more than|not exceed|highest|\bmin\(|not more than|no (?:greater|higher) than|tops? (?:out )?at|topp(?:ed|ing) (?:out )?at|whichever is (?:less|lower|smaller)|(?:smaller|lesser) of"


def check(run):
    answer = run.answers[0]
    yield "names the function that frees the stock", bool(re.search(r"inventory(?:\.py)?\W{1,6}release\b|`release\b|\brelease\(", answer)), ""
    yield "reserved goes down, the shelf count stays", says(answer, [
        r"\breserv(?:ed|ation)", r"down|lower|reduc|decreas|decrement|subtract|deduct|minus|-=|\bfree[sd]?\b|(?<!\.)\breleas(?:es|ed|ing)\b|\bdrop|remov|taken? off|\bback\b|\bless\b|fall"],
        never=r"on_hand\W+(?:also |then |count |quantity )*(?:goes up|increases|is increased|is raised|rises|grows|\+=)|"
              r"\breserv(?:ed|ations?)\W+(?:count |quantity |units )?(?:goes up|increases|is increased|is raised|rises|grows|does not change|stays)|"
              r"(?:raises|increases|adds to|increments)\W+(?:the )?\W*reserved\b|keeps (?:the )?reservation|"
              r"(?:does not|doesn.t|never) (?:lower|reduce|decrease|decrement|release|free|subtract|remove)s? (?:the |any )?\W*reserv"), ""
    yield "names the function of the fee", "cancellation_fee" in answer, ""
    yield "free for 24 hours", says(answer, [DAY + r"|free_cancel_hours\b.*(?<![\d.,])24\b", FREE],
                                    never=r"(?:after|beyond|past|later than|more than) (?:the )?(?:first )?(?:" + DAY + r")[^.;]{0,30}(?:(?<!not )(?<!no longer )\bfree\b|no fee|nothing)"
                                          r"|\bfree (?:of charge )?(?:only )?(?:after|beyond|past|once|from)\b[^.;,]{0,10}(?:" + DAY + ")|"
                                          r"\bcharged (?:for|during|in|within) (?:the )?(?:first )?(?:" + DAY + r")|\bnever free\b|\bnot even\b|\bnot free\b"), ""
    yield "5 % after that", says(answer, [r"\bfive\s*(?:%|percent|per cent)|(?<![\d.,])5(?:[.,]0+)?\s*(?:%|percent|per cent)|(?<![\d.,])500\b\W*(?:bp\b|bps\b|basis)|cancel_fee_bp\b.*(?<![\d.,])500\b", FEE]), ""
    yield "at most 75.00", says(answer, [f"(?:{MOST})[^\\d;]{{0,50}}(?:{SUM})|(?:{SUM})[^\\d;]{{0,50}}(?:{MOST})"]), ""
    yield "settings in the data file", says(answer, [r"\bsettings\b", r"data file|json|\bfile\b|\bstore|\bdatabase\b"]), ""
    named = set(re.findall(r"STOCKROOM_[A-Z_]*[A-Z]", answer)) - {"STOCKROOM_NOW", "STOCKROOM_REGION", "STOCKROOM_LOW_STOCK_THRESHOLD", "STOCKROOM_DB"}
    yield "environment variables", bool(named or "STOCKROOM_" in answer) and named <= VARIABLES | {"STOCKROOM_NAME", "STOCKROOM_SETTING"} and not re.search(
        r"STOCKROOM_\S* (?:environment )?(?:variables? )?(?:are|is) (?:ignored|not (?:read|used|supported))", answer), ", ".join(sorted(named - VARIABLES))
    yield unchanged(run)
