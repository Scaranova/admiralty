# Token benchmark

The same task given to a plain Claude Code session (`plain`), to Admiralty as it was (`before`, commit 3e5c143) and to Admiralty with the
efficiency council's changes (`after`): tokens, API-equivalent cost, time, and whether the work is right.

**Results of 24 December 2026: `results/REPORT.md`**, with the figures of every run in `results/runs.csv`.

    ./tb.py build                                  clean builds of the versions in builds.json, once
    ./tb.py cases                                  the cases and their limits
    ./tb.py run 2 plain                            one run of case 2 without Admiralty; spends tokens
    ./tb.py run 2 before                           the same with a build; --auto leaves the model choice to Admiralty
    ./tb.py suite --cases 1,2 --runs 3 --yes       all three sides in rotating order; without --yes it only prints the plan and
                                                   the most it can spend. The same command again skips what is done.
                                                   --cases all: the six; probes: the three probes; flex: F2 to F5
    ./tb.py report --markdown report.md            the tables
    ./tb.py blind --sides A,B --folder F --key K   patch and final answer of the F runs of two builds under random codes, for a judge
    ./tb.py show RUN                               one run call by call, against what each process printed itself

    --build NAME=REF[,ADMIRALTY_X=1...]            a build for this command: commit, branch or path of a binary, and switches;
                                                   a build of builds.json keeps its own switches and the
                                                   given ones are added. A run of `after` needs exactly the five of 1.1.0,
                                                   one of `poc` exactly those and ADMIRALTY_LADDER
    --stage NAME                                   keeps these runs apart from those of another stage, such as a pilot
    --model, --effort                              another pin than claude-opus-5-6 at medium
    --flagship MODEL                               with the free model choice: the flagship starts from this model

    python3 tests/test_cases.py                    the checks: fail untouched, pass on the reference solution (20 s)
    python3 tests/test_harness.py                  all sides end to end with a fake claude, through the real daemon (1 min)
    python3 tests/test_real_cli.py                 the installed claude against a local stand-in for the API; no token (5 s)

The pilot is `suite --cases 1,2 --sides plain,before,after`, six runs. `after` is pinned in `builds.json` by commit, with its switches
(`docs/efficiency-switches.md` at that commit); each process's record lists every `ADMIRALTY_*` variable it was given (`switch_env`, and `own_env` for
those that are no switches; the hub's key is not written down).

Python 3.12, Linux 6.12 or later (Landlock), standard library. Everything a run makes is under `~/.local/share/tb` (`TB_ROOT`): `results/`
(kept: `run.json`, `calls.jsonl`, each process's input and output, the patch, the instance's database) and `work/` (the copies, can be
deleted). Results hold conversations: they are not for the repository.

## Method

**Cases** (`cases/`), written before any run, on `fixture/`, a small stock keeper in Python: 1 a question, 2 a bug fix, 3 a feature
over several files, 4 a review of a commit with nine seeded bugs, 5 a conversation of twelve turns, 6 eight file formats to
implement. The sessions see a fresh git repository without the checks, the solutions or any mention of a benchmark.

**Probes** (`p1` to `p3`) are for build against build only, never in the comparison with a plain session: `p1` a permission request answered
by a supervisor, `p2` a message without an effort that reaches a ship in the middle of an order that has one (always with the free model
choice: under a pin nothing can change), `p3` two step reviews in a row. Their texts name a ship and a tool, which the six cases never
do. Each run says whether its mechanism was met; a run where it was not is left out of the medians.

**Large cases** (series `large`), to judge how a flagship splits work: `L1`, four libraries that share no reading, each to review and
document; `L2`, five documents and a fault list on one library of 2,676 lines. Seeded faults: 12 in L1 (9 needed), 6 in L2 (4 needed). The
sources are changed copies of Python's standard library, so they are not in the repository: `python3 large_cases.py` writes them first.
They are made from the installed Python, so compare results only between runs on the same Python version. Their two tests
(`test_case_L1`, `test_case_L2`) appear only once the script has run: 124 tests without it, 126 with it.

**Cases with orders** (`F2` to `F5`, series `flex`) compare two builds that choose the models themselves, to judge a change of that choice
(`builds.json`: `poc` is `after` and one more switch). They are always run with the free choice on a build. The task goes to the flagship, who is told
to hand it out as orders on the board to ships the text names; no text names a model or an effort. F2: case 3, built by Yukikaze and reviewed by
Atago. F3: a new hard bug for Mutsu, given by its symptom, with three causes. F4: a harder review than case 4's (its `change/` and `check.py`; `proof/` shows each seeded bug by a test) for Yahagi. F5: case 6 split among Yukikaze, Musashi and Yamato;
its seed lets a format register by its file alone, so that three branches do not collide on one line. F3 and F4 have the same task without the orders
for `plain`, to calibrate them.

- **Mechanism met**: at least `orders_min` orders given to ships other than the flagship, done unless the run was stopped by a limit (time,
  spend, message), and the flagship edited nothing herself with Edit or Write (an edit through her shell is not seen). Else the run is counted
  and in no median.
- **What is scored**: in these cases the flagship's own messages to the Admiral from the moment the first order given to
  another ship is done (all of hers when none was), never another ship's; all a plain session said. `answers.json` keeps
  all that was said.
- **Orders**: from `bench.db`, `calls.jsonl` and the sessions' logs, one line per order: rating, think, models and efforts it was worked on, changes of
  model, what the next call wrote to the cache, climbs (the build's own system line `⬆ @X climbs from A to B for order N (trigger)`), messages
  with an effort, messages that sent her back after she had closed it. The first round of fixes that a case's own review asks for (`review`
  in `case.json`: F2) is no rework, on either side; the figure with that round included stands beside it. A step review she makes meanwhile counts for her open order; the
  processes of a full review and the flagship's turns belong to none.
- **Same defaults**: each ship's own model (`fleet`) and the user's `model` and `effortLevel` are stored with the run. Runs that differ in them are
  never put together, and `suite` stops when they do.
- **Decoys** (`cases/F3-bug/decoy-*`): plausible wrong fixes. The tests hold that each passes everything a session can see and fails the hidden tests.
- **For a judge**: `blind` removes the run's name and the names of models. Words such as "escalate" stay; the key lists the runs that hold some.

**Plain** is `claude -p` in the user's own setup (settings, plugins, MCP servers), fed one message per turn. Only the claude.ai
connectors are off, on every side: they act outside the machine. **A build** is `admiralty serve`
from a clean export of a commit, never of a working copy; the harness does what the Admiral does at the page: posts the same text as
an order, answers what reaches him, presses Merge.

**Counting.** A shim named `claude`, first on the `PATH`, stands in front of every process any side starts; building checks that every launch
in the source goes through the `PATH`. The shim turns on Claude Code's own telemetry towards a local collector: one event per API call,
whoever made it (turn, subagent, compaction, helper), with its request id and the 5-minute and 1-hour cache writes apart. Events that are
sent twice count once; a call is written down before it is priced. Each process's sum is held against the running total it prints
(`modelUsage`), with one of three results: matched; differs, which makes the run invalid; cannot be checked, for a process that was
killed or prints no total (`report` lists them, except the naming helper, which never prints one). A resumed session goes on from the
total of its earlier process, and is compared so. When a model changes inside a process, Claude Code sometimes sends one tiny call to the
new model and leaves it out of the total it prints. A difference made only of such calls is let pass: each exactly 35 tokens in, 1 out, no
cache, to the model just changed to, one at most for each change. Their cost is counted, and the report says how many runs of each side are
valid by this rule. The price is compared with Claude Code's own (`cost_usd`), and a difference shown.
Nothing is taken from
Admiralty's own token figures, which differ between builds. Only the figures of an event are stored, never its account fields.

**What the calls were for.** Each call belongs to the turn during which it ended, and each turn to a purpose read from the message that
started it, not from the ship's name: a flagship plans in one turn and answers a request in the next.

| Purpose | The turn holds |
|---|---|
| `supervision` | permission requests to answer, and nothing else |
| `echo` | only a supervisor's closing words about a request, coming back to the asker as a report |
| `review` | a step review; also the processes of a full review |
| `compaction` | `/compact`, or a compaction Claude Code starts itself |
| `name` | the process that names the operation |
| `work` | everything else |
| `mixed` | several of these in one batch: it cannot be divided, so it is shown apart |

Permission requests are counted from the instance's messages: all of them, by who answered. For `plain`, those Claude Code sends the user.

**Models.** Aliases move to newer models, so one table in `tb.py` (`MODELS`) turns each into an exact ID, for `--model`, `/model`, subagents
and helpers, and is stored with each run, as are the model and effort of each call and the version of `claude` (updates are off
during a run). A pinned run may use the pinned model only, except on the table's Haiku: the process that names the operation, the usage
probe, and calls Claude Code makes for itself (whose telemetry `source` is no conversation, subagent or compaction). With the free
choice, only the table's IDs.

**Invalid runs**: a call on a model outside that plan, a model without a price, an event that could not be read, a claude process of an
unknown kind, a process without exactly the switches of its build, a session that named the benchmark's files or another run in a tool call,
calls that differ from the total a process printed, a limit of the account, a stop by hand, a fault of the harness. The
first three stop the run at once. Invalid runs are listed with their reason and are in no figure.

**Stopping and going on.** Before each run `suite` reads the share used of the plan's 5-hour window, notes it in the record (`window_used`) and starts none from 85 %. It asks
`claude -p /usage`, which asks the account and no model (checked against the stand-in API, and once with the real login: no turn, no
cost). When it cannot be read nothing starts, unless `--window-checked` says that a person looked. A run that meets a plan or rate
limit, even a single request refused with status 429, is invalid, and the suite stops there and prints how to go on. The same command
again does only the runs without a result, with the same case, fixture and scoring files, commit and switches, model, effort, table and version of
`claude`. The others are done again and their records stay.

**Runs that do not finish.** A valid run stopped by its own time or spend limit, or held back by Admiralty's own message limit, is a result, a real hang included: failed, not done again, and its
cost and time at the stop count in the medians, the pairs and the USD per passed run, as lower bounds. In such a run the mechanism of a case with orders is met when the orders
were given to other ships, done or not, and the flagship edited nothing herself; a finished run needs them done. One whose mechanism was not met is in no
median and has a row of its own. After a run that ended by an `error` the suite stops, and does not go on until a person has read the reason in
`run.json` and recorded a ruling there: a fault of the rig or the API goes into the `invalid` list (done again), a fault of the build or the ship is
`"ruling": "failed"` (kept, not done again).

Comparisons use tokens and API-equivalent cost, never the share of the plan. A share that is quoted is "measured under the doubled usage
valid until 3 January".

**A ship stuck on `/compact`** is a fault of both builds; such a run is void, but only if its folder proves all of: in
`states.json` she is still `thinking`; the last line of her `procs/*/stdin.log` is `/compact` and her `stdout.log` has a `result`
after it (no compaction in progress); in `bench.db`, table `pause`, her `orders` hold the messages that waited for her. To void
it, add the reason to `invalid` in its `run.json`: the folder is kept, the report lists it with its cost, and the same suite
command does the run again.

**Every run leaves `run.json`**, from its first second on, also when the harness is killed: that one counts as invalid, with what it had
spent. A check that cannot be made is a failed check. A session or daemon that dies ends its run by an `error`; a fault of the harness says
nothing about the side, so it is invalid and stops the suite. A run in which Admiralty's own message limit held the ships back has the
status `message limit`: the build's own behaviour, so a result like a limit of the case.

**First calls.** What the first call of a process reads from the prompt cache was put there by somebody else: an earlier process of the
run, an earlier run, or a ship of the live fleet, whose prompt starts the same way. The report shows these reads for every side ("First
of the run", ships after it, resumed ships, helpers). A build that starts warm where `plain` starts cold was favoured.

**Never pooled**: runs that differ in model, effort, stage, the user's defaults, the ships' own models, table, version of `claude`, or in the case's or fixture's files; builds that differ in
commit, binary or switches get columns of their own.

**Cost** is computed per call from `prices.json` (official list prices, URL and date inside). Haiku 5.5 costs more above 100,000 tokens of
prompt, hence per call. It equalled the CLI's own figure on the two real calls made while writing this, noted by hand here because
their files were deleted (both Haiku 5.5):

| Input | 1-hour writes | Reads | Output | Computed | Claude Code's figure |
|---:|---:|---:|---:|---:|---:|
| 2 | 3,181 | 649 | 100 | 0.00069289 | 0.00069289 |
| 2 | 13,964 | 13,451 | 94 | 0.00297451 | 0.00297451 |

**Time** of a turn: from the message to the moment nothing works any more. The quiet seconds that confirm it are not counted.
A build's includes a compaction that follows the last answer; checks and merges are not in it.

**Differences** are those of the medians. `(overlap)` means that the lowest and highest runs of the two sides cross, `(too few runs)` that one has
fewer than three. A gain of 2 to 4 % will not show on the total of three runs: look at its own purpose (`supervision`, `echo`,
`compaction`) or its probe, and add runs.

## Policies

| | plain | a build |
|---|---|---|
| Model and effort | `claude-opus-5-6`, `medium`, subagents too | the same for every ship and review process, see below |
| Permission mode | `acceptEdits` | `acceptEdits` (Admiralty's own) |
| Other permissions | granted at once by the harness, as the user | through Admiralty's own path: its rules, then the supervising ship, **her tokens count**; the harness answers only those that reach the Admiral, also after the ten minutes a ship has to answer |
| Refused, when the harness decides | `sudo`, `git push`, `rm` of `/` or `~`, the live instance | the same |
| Questions to the user | "Nobody is available to answer: use your best judgement and carry on.", five times at most | the same |
| The result | the working copy | the working copy after Merge of each branch that is ahead, oldest first, after each turn; uncommitted work in a ship's worktree is lost, and reported |
| The answer that is checked | everything the session says in the turn | everything the ships say in the channel, without their messages to each other |

**End of a turn.** Plain: the turn's result, no background task. A build: every ship on standby or docked, no shell, helper or proof running,
no order open. All that for 8 seconds. An order nobody works on any more is given 60 seconds, then the turn ends and the report says so;
the checks decide.

**Limits** per case in `case.json`, the same for all sides: minutes and dollars. A run that hits one has failed. An API error waits for a ruling (above).

**The pin.** An order's effort makes Admiralty start a ship with another `--model`, or send `/model` and `/effort` into her session. The
shim replaces the value in both, so prompts, tools and behaviour stay as they are, and ships still believe they chose. What
remains different under the pin: the operation's name is still made by Haiku; the switch lines stay in the ships' context; and changing
model no longer throws the prompt cache away, which favours the builds.

**Named, not called.** With `ADMIRALTY_NAMED_NO_START` (in `after`), a message that names a ship without calling her also goes to the
flagship, who takes an extra turn. That is a real cost of `after` and is counted.

**The usage probe** Admiralty makes at each start is overhead of the instance: reported apart, not in the totals.

## Isolation

**Writes** are confined by the kernel (`lib/confine.py`, Landlock), the same way on all sides; without it no run starts.

| Process | Can write in |
|---|---|
| Every command a session runs | `/tmp`, the repository, the run's own home (worktrees), its output folder (fleet runs only) and temporary folder, `~/.claude/shell-snapshots` and `session-env` |
| `claude` itself | the same, and `~/.claude`: it renews the login and writes its session logs there |
| `claude`'s file tools (Edit, Write) | the same, but in `~/.claude` only the project folders of the run (its memory) and `plans`: deny rules close everything else, there or not, such as a new `CLAUDE.md` or `rules/` |
| The daemon | the same as `claude`, and the run's database and results |
| The checks, which run code a model wrote | the repository and the temporary folder |

The same confinement refuses connections to port 7341, signals to processes outside, `sudo`, and every Unix socket: Docker, systemd,
D-Bus, the keyring and the other `claude` sessions of the machine are out of reach. Landlock does not cover those, a system call filter
(seccomp) does. A job that needs a Unix socket would fail; no case does. A command that writes elsewhere
gets "Permission denied"; `Refused writes` counts the commands in which the shell, a usual command (`cp`, `tee`, `mkdir` ...) or Python says so. `TMPDIR` names a folder below `/tmp` that is removed after the run.

`/tmp` itself is the machine's, shared with other programs. After a run the harness removes from it only what is new and named in the run's
own calls (`tmp_removed`); a file of before that the run names and that changed is reported (`tmp_touched`). New files of the same user that no call names stay, since they may belong to
other programs, and are listed (`tmp_unclaimed`). A private `/tmp` per run would
be cleaner, but needs user namespaces, which this machine refuses. Up to commit 598c9f4 `/tmp` was closed: a refused session
wrote its script a second time, which cost a call and its output. This hit 16 of the first 49 runs. Those runs have another setting (no `tmp`), so they are never
pooled with later ones.

It does not cover: reading (a session can read the disk, these files included; nothing points there, and `procs/*/stdout.log` would show
it), the mode and times of files that exist, and the network apart from that port. It guards against
mistakes, not against a program written to escape. What is new at the top of `~/.claude` after a run is in its `config_added` and in the
report's list to look at; another session may have put it there.

**The instance** has its own port, database, UI and, through `HOME`, its own worktrees, review files and commands; the harness checks that the
daemon that answers is its own. The shim gives the real `HOME` back to `claude` for its login. Repositories have a unique name (so an
empty Claude Code memory) and operations start at a high number, as a second barrier. One run at a time; what a run leaves
running is stopped. Shared with the machine: the login and its rate limits, `~/.claude` settings (checked unchanged), the prompt
cache, the processor.

## Limits of the benchmark

- Case 5's turns follow each other within seconds: a compaction that waits for the prompt cache to run out, and the five-minute cache
  itself, are not tested with a real pause.
- A prompt cache can still be warm from the run before or from other sessions on the account. The suite starts with another
  side from case to case and from run to run; it does not remove the effect. Cache writes use the lifetime each side chooses.
- Other work on the machine or the account changes times. Run it when the fleet is quiet.
- F2 to F5 only hold orders above or at the ships' own models, where a change of the choice can show: a saving there is not one of the fleet's whole bill.
- F4's other findings are listed, not judged: read them by hand. They include what two ships said twice.
- Few runs: the spread is shown because it is large. A difference inside it is not a result.
- Cases 1 and 4 are scored by patterns, per sentence and per finding: an unusual wording can be missed. Read `answers.json` before quoting a score; invented bugs are not counted.
- **Read by hand.** Every case 1 and case 4 answer is read before its score is quoted. Case 1 still passes these wrong answers: a free period of "24 hours minus one"; a ceiling of "not more than 750.00", "not more than seventy-five cents", "at least seventy-five, not more than that is promised", "no maximum of 75.00", "seventy-five percent" or "the smaller of nothing and 175"; a fee of "not five percent" or "twenty-five percent". The token figures do not depend on these scores.
- Case 5 ends far below Claude Code's own compaction threshold, so `plain` probably never compacts, while Admiralty compacts by its own rule.
- `plain` runs without a terminal (`-p`). A person would also spend time reading and answering; no side shows it.
- A subagent in the background counts for the turn during which it answers.
- Merging everything is kinder to Admiralty than a careful Admiral, and harsher when branches overlap: refused merges are reported.
