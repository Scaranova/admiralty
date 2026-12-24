---
description: work on to the end without the Admiral: the ships decide themselves, wait out the usage limits and report when all is done
usage: [what must be finished, or limits of your own]
to: flagship
---
NIGHT WATCH: finish without me. $ARGUMENTS

The Admiral is away. Carry the work to its end; whoever commands gives it out and does none herself. It covers this operation; on a direct line, every open operation, unless he
names some above. This order holds until all is finished or he says otherwise.

It gives you time, not rights. Pushing, deleting, restarting and merging into main still need the Admiral's own words, here
above or in an earlier order of his.

1. Now: list_tasks and fleet_status (on a direct line list_operations too). Write down what "finished" means and what is left;
   put this order and that list in set_brief, so that they outlive a compaction and reach every ship who joins. Pass points
   2 to 4 and 6 on to the ships at work, and to the flagships of the other operations if they are covered.
   At once too: night_watch_plan with a title and steps, the plan he follows under his orders. The 3 to 7 main steps in order, one short line
   each, with the operation concerned and its state (waiting, in progress, done, blocked or left out with why, and its board orders in `orders`, which show the ships on it). Then change a step
   (step, state) when its state really changes, and only then: it is what he goes by. Each /night-watch has its own plan:
   yours is the latest of this operation, and `plan` with its number reaches an earlier one. Never mark done what is not tested.
2. Decide yourself. No ask_admiral, no "shall I?", no waiting for his go: ships ask their flagship, and she decides from the
   purpose of the work and his earlier orders. Work whose value is its data is redone when in doubt, even if that costs time;
   if he asked for speed, take the fastest sound path. Note each decision that matters: what, why, how to undo it.
   What stays his: loss that cannot be undone, rewriting history, pushing or publishing, secrets, money, other people or
   machines, and all he reserved or forbade. Never do those on your own: leave that part ready, note it, go on with the rest.
3. Tokens. Read the plan usage in fleet_status when you wake, never in a loop. Above 70 % of the 5-hour window: lower efforts,
   engage no more ships than needed, start nothing large that can wait. At about 95 %: every ship commits and writes down her
   next step, and nothing new starts. Before 98 %: all stop. Mind the weekly window the same way: if it will not last until
   the work is done, finish the most important part first, and say so in the report.
4. Resets. Before you stop, every ship with work left sets a CronCreate timer for a few minutes after the reset
   (fleet_status gives the time left), saying what she takes up again. When it wakes her she checks the usage and goes on.
5. Nothing stays stuck. End your turns, reports wake you; keep one timer about every hour as a safety net. At each one: a ship
   silent or idle with an open order, a run past its time, a question or permission left open: settle it. After two failed
   attempts, change the approach or leave that part out, and say so.
6. Do not call him. Writing @Admiral notifies him: only a flagship does it, for the report of a big step of the plan or the
   final report. Every other message, whoever writes it, says "the Admiral", without @; what awaits him goes into those reports.
7. Speed never replaces tests and reviews. What fails them is left out and reported, not forced in.

When all is finished: mark the last steps in the plan, remove your timers and send @Admiral one report: what is done and
tested, the decisions taken for him and how to undo them, what was left out and why, what awaits him.
