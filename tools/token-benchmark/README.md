# Token benchmark

The same task given to one plain Claude Code session (side A) and to Admiralty (side B): tokens, API-equivalent cost, time,
and whether the work is right.

    ./tb.py build                                  clean build of the baseline (3e5c143), once
    ./tb.py cases                                  the cases and their limits
    ./tb.py run 2 A                                one run of case 2 on side A; spends tokens
    ./tb.py run 2 B                                the same on side B; --auto for B-auto
    ./tb.py suite --cases 1,2 --runs 3 --yes       A B, B A, A B...; without --yes it only prints the most it can spend
    ./tb.py report --markdown report.md            the tables
    ./tb.py show RUN                               one run call by call, against what each process printed itself

    python3 tests/test_cases.py                    the checks: fail untouched, pass on the reference solution (6 s)
    python3 tests/test_harness.py                  both sides end to end with a fake claude, through the real daemon (45 s)

Python 3.12, Linux, standard library. Everything a run makes is under `~/.local/share/tb` (`TB_ROOT`): `results/` (kept: `run.json`,
`calls.jsonl`, each process's input and output, the patch, side B's database) and `work/` (the copies, can be deleted). Results hold
conversations: they are not for the repository.

## Method

**Cases** (`cases/`), written before any run, on `fixture/`, a small stock keeper in Python: 1 a question, 2 a bug fix, 3 a feature
over several files, 4 a review of a commit with nine seeded bugs, 5 a conversation of twelve turns, 6 eight file formats to
implement. The sessions see a fresh git repository without the checks, the solutions or any mention of a benchmark.

**A** is `claude -p` in the user's own setup (settings, plugins, MCP servers), fed one message per turn. **B** is `admiralty serve`
built from a clean export of the baseline; the harness does what the Admiral does at the page: posts the same text as an order,
answers what reaches him, presses Merge.

**Counting.** A shim named `claude`, first on the `PATH`, stands in front of every process either side starts; `tb.py build` checks that
the baseline has exactly its four known launches and that all go through the `PATH`. The shim turns on Claude Code's own telemetry
towards a local collector: one event per API call, whoever made it (turn, subagent, compaction, helper), with its request id and
the 5-minute and 1-hour cache writes apart. Events that are sent twice count once. Each process's sum is compared with the running
total it prints (`modelUsage`); a difference, a process without any call or a call without the split is shown by `run` and `report`.
Session logs are not used: they repeat usage on several lines and lack helpers and compactions. Only the figures of an event are
stored, never the account fields that come with it.

**Cost** is computed per call from `prices.json` (official list prices, URL and date inside) and matches the CLI's own figure on the two
real calls made so far. Haiku 5.5 costs more above 100,000 tokens of prompt, hence per call.

**Time** of a turn: from the message to the moment nothing works any more. The quiet seconds that confirm it are not counted.
Side B's includes a compaction that follows the last answer; checks and merges are not in it.

**Agent turns**: `result` events of the processes, without the daemon's `/model`, `/effort` and `/compact`.

## Policies

| | A | B |
|---|---|---|
| Model and effort | `claude-opus-5-6`, `medium` | the same for every ship and review process, see below |
| Permission mode | `acceptEdits` | `acceptEdits` (Admiralty's own) |
| Other permissions | granted at once by the harness | asked of the supervising ship as in real use, **her tokens count**; those that reach the Admiral are granted by the harness, also after the ten minutes a ship has to answer |
| Refused to both, when the harness decides | `sudo`, `git push`, `rm` of `/` or `~`, the live instance | the same |
| Questions to the user | "Nobody is available to answer: use your best judgement and carry on.", five times at most | the same |
| The result | the working copy | the working copy after Merge of each branch that is ahead, oldest first, after each turn; uncommitted work in a ship's worktree is lost, and reported |
| The answer that is checked | everything the session says in the turn | everything the ships say in the channel, without their messages to each other |

**End of a turn.** A: the turn's result, no background task. B: every ship on standby or docked, no shell, helper or proof running,
no order open. All that for 8 seconds. An order nobody works on any more is given 60 seconds, then the turn ends and
the report says so; the checks decide.

**Limits** per case in `case.json`, the same for both sides: minutes and dollars. A run that hits one, or gets an API error, has failed.

**The pin.** An order's effort makes Admiralty start a ship with another `--model`, or send `/model` and `/effort` into her session. The
shim replaces the value in both, so prompts, tools and behaviour stay as they are, and ships still believe they chose. What
remains different under the pin:

- the operation's name is still made by Haiku (one call), as the baseline does;
- the switch lines stay in the ships' context, and changing model no longer throws the prompt cache away, which favours B;
- subagents that Claude Code starts itself choose their model as usual, on both sides.

`--auto` leaves the choice to Admiralty: side `B-auto`, compared with the same A.

**The usage probe** Admiralty makes at each start is overhead of the instance: reported apart, not in the totals.

## Isolation

Side B has its own port, database, UI and, through `HOME`, its own worktrees, review files and commands; the shim gives the real `HOME`
back to `claude` for its login. Repositories have a unique name (so an empty Claude Code memory) and operations start at a high
number, as a second barrier. One run at a time; what a run leaves running is stopped. Shared with the machine: the login and its
rate limits, `~/.claude` settings (checked unchanged), the prompt cache, the processor.

## Limits of the benchmark

- Not yet seen on the real CLI, only with the fake one: the telemetry event of a compaction, and side A's permission exchange. The
  first real run that has them confirms or refutes them: a lost call shows as a difference, a permission as a stalled or failed run.
- A prompt cache can still be warm from the run before or from other sessions on the account. The suite alternates the order; it
  does not remove the effect. Cache writes on both sides use the 1-hour lifetime Claude Code chooses.
- Other work on the machine or the account changes times. Run it when the fleet is quiet.
- Few runs: the spread is shown because it is large. A difference inside it is not a result.
- Reviews are scored by patterns, per finding. Read `answers.json` before quoting a score; invented bugs are not counted.
- Case 5 ends far below Claude Code's own compaction threshold, so A probably never compacts, while B compacts by its own rule.
- A runs without a terminal (`-p`). A person would also spend time reading and answering; neither side shows it.
- Models can reach the whole disk, and so in principle these files. Nothing points there; `procs/*/stdout.log` would show it.
- Merging everything is kinder to B than a careful Admiral, and harsher when branches overlap: refused merges are reported.
