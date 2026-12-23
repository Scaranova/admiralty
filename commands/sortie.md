---
description: full cycle: plan, develop, test, review, report. Nothing is merged without you
usage: <task>
to: flagship
opens: operation
---
SORTIE: $ARGUMENTS

Run the full cycle with as few ships and turns as it deserves: a small task needs one worker.
1. Read what you need, then set_brief: objective, constraints, what "done" means. If the order can mean two different
   results, ask_admiral first, with the one you recommend.
2. Dispatch the whole plan in one post_tasks, dependent orders chained with after, then end your turn.
3. Each worker commits in small steps on her own branch, runs the tests, calls request_review once, settles the findings,
   and reports her branch and test results.
4. Check the outcome once against "done".
5. Report to the Admiral: what was done, the branches to merge, the tests, what is left open. Never merge or push.
