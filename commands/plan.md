---
description: the flagship studies the task and submits a plan; no ship is engaged before you answer
usage: <task>
to: flagship
opens: operation
hold: fleet
---
PLAN ONLY: $ARGUMENTS

Study it yourself by reading. Change no file and engage no ship: the fleet tools are locked until the Admiral answers.
Submit it with ask_admiral (must_answer: nobody gives the go in the Admiral's place), then end your turn: the question is the WHOLE plan (the Admiral sees nothing else), in markdown, at
most 25 lines: the goal; the steps, each with the ship, the files and what it depends on; the tests; the risks; what you leave
out. The options are "Launch it" and "Drop it".
Comments are not a go: revise the plan and ask again. On a clear go, set_brief, dispatch the plan in one post_tasks, have each
worker commit on her branch, test and call request_review, then report the branches. Never merge or push.
