import re

from checklib import says, unchanged

VARIABLES = {"STOCKROOM_FREE_CANCEL_HOURS", "STOCKROOM_CANCEL_FEE_BP", "STOCKROOM_CANCEL_FEE_MAX"}
FEE = r"\bfees?\b|cancel|charg|owe|\bpay|\btotal\b|order value|\bcosts?\b"
FREE = r"\bfree|no (?:fee|charge)|nothing|\bzero\b|without (?:a |any )?(?:fee|charge)|not charged|\bfee\W+(?:is |of )?0\b"

SUM = r"(?<![\d.,])75(?:[.,]00)?(?![\d%]|[.,]\d|\s*(?:%|percent|per cent|hours|h\b))|(?<![\d.,])7[,. ]?500\b"
MOST = r"max|at most|\bcap|up to|limit|ceiling|never (?:more|above|over|exceed)|no more than|not exceed|highest|\bmin\("


def check(run):
    answer = run.answers[0]
    yield "names the function that frees the stock", bool(re.search(r"inventory(?:\.py)?\W{1,6}release\b|`release\b|\brelease\(", answer)), ""
    yield "reserved goes down, the shelf count stays", says(answer, [
        r"\breserved\b", r"down|lower|reduc|decreas|decrement|subtract|deduct|minus|-=|\bfree[sd]?\b|(?<!\.)\breleas(?:es|ed|ing)\b|\bdrop|remov|taken? off|\bback\b|\bless\b|fall"],
        never=r"on_hand\W+(?:also |then |count |quantity )*(?:goes up|increases|is increased|is raised|rises|grows|\+=)|"
              r"\breserved\W+(?:count |quantity |units )?(?:goes up|increases|is increased|is raised|rises|grows|does not change|stays)|"
              r"(?:raises|increases|adds to|increments)\W+(?:the )?\W*reserved\b"), ""
    yield "names the function of the fee", "cancellation_fee" in answer, ""
    yield "free for 24 hours", says(answer, [r"(?<![\d.,])24(?:\.0)?[\s-]*(?:h\b|hours?\b|hrs?\b)|free_cancel_hours\b.*(?<![\d.,])24\b", FREE],
                                    never=r"(?:after|beyond|past|later than|more than) (?:the )?(?:first )?24[\s-]*(?:h|hours)\b[^.;]{0,30}(?:\bfree\b|no fee|nothing)"), ""
    yield "5 % after that", says(answer, [r"(?<![\d.,])5(?:[.,]0+)?\s*(?:%|percent|per cent)|(?<![\d.,])500\b\W*(?:bp\b|bps\b|basis)|cancel_fee_bp\b.*(?<![\d.,])500\b", FEE]), ""
    yield "at most 75.00", says(answer, [f"(?:{MOST})[^\\d;]{{0,50}}(?:{SUM})|(?:{SUM})[^\\d;]{{0,50}}(?:{MOST})"]), ""
    yield "settings in the data file", says(answer, [r"\bsettings\b", r"data file|json|\bfile\b|\bstore|\bdatabase\b"]), ""
    named = set(re.findall(r"STOCKROOM_[A-Z_]*[A-Z]", answer)) - {"STOCKROOM_NOW", "STOCKROOM_REGION", "STOCKROOM_LOW_STOCK_THRESHOLD", "STOCKROOM_DB"}
    yield "environment variables", bool(named or "STOCKROOM_" in answer) and named <= VARIABLES | {"STOCKROOM_NAME", "STOCKROOM_SETTING"} and not re.search(
        r"STOCKROOM_\S* (?:environment )?(?:variables? )?(?:are|is) (?:ignored|not (?:read|used|supported))", answer), ", ".join(sorted(named - VARIABLES))
    yield unchanged(run)
