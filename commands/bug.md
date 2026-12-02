---
description: reproduce, find the cause, write a failing test, fix, review
usage: <symptom>
to: flagship
opens: operation
---
BUG: $ARGUMENTS

One worker carries it from start to finish; call a carrier only if the cause resists her. In this order, no step skipped:
1. Reproduce it. If it cannot be reproduced, stop and report what was tried and what is missing.
2. Find the cause and show the evidence, not a guess. Look for the same cause elsewhere in the code.
3. Write a test that fails because of it, and see it fail.
4. Make the smallest fix; see that test and the others pass.
5. Commit on her branch and call request_review.
Report to the Admiral: cause, fix, the test, other places affected, the branch. Never merge or push.
