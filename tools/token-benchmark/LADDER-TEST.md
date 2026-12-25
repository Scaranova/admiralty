# The ladder alone: 1.2.0 against 1.2.0 with flexible effort on cases with orders

Written on 24 December 2026, before any run of this set.

**Why.** 1.2.0 and 1.2.0 with flexible effort are one commit (`202ff8a`); `ADMIRALTY_LADDER=1` is the only difference. The ladder acts only on
orders posted on the board above the ship's own model. The six cases post none, and the probes p2 and p3 ask for effort `light`, the
lowest rung. So those runs cannot show what the ladder does.

**Runs.** Cases F2 (feature and review, two ships) and F4 (code review, another ship), sides `v120-auto` and `v130-auto`, three runs
per case and side, interleaved, each side first in turn: 12 runs. Claude Code 2.1.357, models chosen by Admiralty on both sides.

    TB_ROOT=~/.local/share/tb-ladder ./tb.py suite --cases F2,F4 --sides v120-auto,v130-auto --runs 3 --stage ladder --claude CLAUDE --yes
    TB_ROOT=~/.local/share/tb-ladder ./ladder_test.py          # the table
    TB_ROOT=~/.local/share/tb-ladder ./ladder_test.py --gate   # stops the set when the ladder did not act

**Check before the repeats.** In the first run with the ladder on, at least one order must have started on a model below the one its
effort names (light: Haiku, standard: Sonnet, deep: Opus). If none did, the set stops there and that is the result.

**What is reported, per case and side:** runs passed, orders done, cost, seconds, model each order started on, climbs and rework
(median, lowest and highest). Runs that fail or meet a limit are shown and counted, not removed. Runs made void by the harness or by a
limit of the account are listed and repeated.

**How it is read.** Passes first. A difference in cost or time is called "not proven" when the runs of the two sides overlap, whatever
the medians say. Three runs per side cannot prove an equal success rate.

**What it does not do.** It is kept in its own table and never added to the six cases. It changes no default: the ladder stays off
whatever comes out. F2 and F4 are tasks that Sonnet passes, so they do not test a ship that starts too low and has to climb.

**Changed after the first pair (F2, one run per side), before the other ten runs.** The harness marked both runs void because each ship's
process carries `ADMIRALTY_FLAGSHIP`, which the daemon sets itself since 1.2.0 and which is no switch. The check now ignores it. Both runs
are kept with that one reason removed; the records as first written are beside them (`run.as-recorded.json`). The table also says in how
many runs all orders were done: the first ladder-on run passed every check of the code with its review and fix orders never started, so
its cost and time are not those of the whole job.
