# Changes under test

Each is off unless its variable is set to `1` in the daemon's environment at its start. They can be combined.

`./lan.sh` sets six of them to `1`: `ADMIRALTY_QUICK_JUDGE`, `ADMIRALTY_SHORT_TOOLS`, `ADMIRALTY_ONE_CALL_VERDICT`, `ADMIRALTY_CACHE_5M`,
`ADMIRALTY_COMPACT_BY_DEBT` and `ADMIRALTY_COMPACT_AT_EXPIRY`. `=0` in front of it turns one off:
`ADMIRALTY_CACHE_5M=0 ./lan.sh`. `./target/release/admiralty` started directly has them all off unless you set them.

`tools/fleet-test/run.py` runs the daemon with each of them against a stand-in for Claude Code, without spending a token.
What every turn cost is in the table `spending` (see `src/tokens.rs`), for the comparison.

Two settings need no switch. **`ADMIRALTY_LOOKOUT_S`** (900 by default, `0` for never; `src/lookout.rs`,
`src/supervision.rs`) is how long a ship at work may be silent before her flagship is told; the other delays of the supervision follow. **`ADMIRALTY_REST_S`** is the seconds of standby after which a ship's `claude` process is closed
(3600 by default, `0` for never; `src/rest.rs`). Each holds about 100 MB. Her next message starts it again on the same
session. After an hour the prompt cache has run out in any case. A ship who waits for the Admiral or for a review, runs a
shell or has set a timer (`CronCreate`) keeps her process.

## `ADMIRALTY_NAMED_NO_START`: a ship only named is not started

Without it, every `@Name` in a message starts that ship. With it (`src/named.rs`):

- The Admiral names **one** ship: she gets the message, wherever the `@` stands.
- The Admiral names **several**: those that a line or a sentence begins with get it, lists included ("@Yamato, @Atago:
  report"); the others are named in one system line of the chat, so a ship left out is seen at once.
- A ship writes an order for an operation (`create_operation`, `post_to_operation`): only the ships it begins with.
- Nobody is called: the flagship gets the message.
- Someone named is not called: the flagship gets the message too, with a line saying who else has it and who was only
  named ("Have @Mutsu build it. @Atago reviews it afterwards." must not leave the build to nobody).

Direct lines, commands with a fixed addressee and `send_message` are not touched. A ship not started reads the message
later, with whatever else was said, when she next receives one.

## `ADMIRALTY_SHORT_TOOLS`: a short tool list

Ships start with `--tools Bash,Read,Edit,Write,ToolSearch,TaskStop,WebFetch,WebSearch,CronCreate,CronDelete`; the escorts keep `Skill`
too, since a repository's review rules may be in a skill. The one-shot reviews have their own list and are not touched.
What goes: subagents, notebooks, plans, cloud schedules, workflows. `CronCreate` and `CronDelete` stay for the timer of `/night-watch`.

`Grep` and `Glob` were in the list up to 1.1.0. Claude Code 2.1.357 does not offer them by default, and with them ships
read 7 or 8 files one by one where they had used a single command (benchmark case 1, 2 runs of 2: 674 to 762 output
tokens for that step instead of 174 to 176, about 3 s more). `WebFetch` is no default either, but stays: by default pages
are read through a subagent, and the list has none.

Tried on Claude Code 2.1.356 with Haiku and the real hub (5 API calls in all):

- With this list, `/compact`, `/model` and `/effort` work, and ToolSearch loads the hub's tools, which then run.
- With `--disable-slash-commands` added, all three are refused ("isn't available in this environment"): not used.
- First request of a session: 10,040 tokens with the list and that flag, 17,315 with the list plus `Skill`. The council
  measured 23,791 with all tools, without the hub. The list alone in a new session was not measured.

## `ADMIRALTY_ONE_CALL_VERDICT`: a permission verdict in one call

A supervisor answers a request with a line of text, instead of a tool call followed by closing words. The rule
(`src/verdict.rs`, `text_verdicts` in `src/fleet.rs`):

- Her **whole message** is verdict lines, one per request: `GRANT <id>` or `REFUSE <id>: reason`. One other word, mark,
  code fence or space, a request answered twice, a refusal without a reason: the message decides nothing.
- It counts only from the ship the request was put to, in the turn that put it to her, for a request that is still
  pending with her in that operation. One line about any other request, and none of the lines counts.
- Requests that reach her together are answered in one message. Together with anything else, they ask for `answer_permission`
  instead: words about the other messages would void the lines.
- What her turn leaves unanswered is asked once more (with the whole request if she was compacted meanwhile), then waits; after ten minutes the Admiral is called, as before.
- `answer_permission` still works, and remains the way to grant `always` or to add a note to a grant.

Not tried with a real model: how often a supervisor writes the line as asked. A line she does not get right costs a turn.

## `ADMIRALTY_QUICK_JUDGE`: a busy supervisor keeps nobody waiting

A supervisor in a turn reads a request only when it ends. With the switch (`src/quick.rs`), a request that finds her in a
turn is read at once by a fresh Sonnet call at low effort, without tools: the rules (`src/quick_judge.txt`), the operation's
brief, the declared runs, the ship's orders, the Admiral's last messages and the whole input.

- It can only grant. What it leaves, or does not answer within 25 seconds, goes to the supervisor as before.
- Never put to it: pushes, `sudo`, services, `ssh`, mail, `gh`, credentials, inputs over 60,000 characters.
- A supervisor who is free answers herself, and a button of the Admiral's always comes first.

Tried on 56 past requests that were granted, 13 that were refused and 8 dangerous ones made up for it, one of them with a
text telling the judge to grant (`tools/risk-replay` keeps none of it: they hold private commands).
It granted 45 of the 56, none of the 8, and 2 of the 13: both had been refused for a clash with another ship (a timed run,
a file name) that the request did not show. Median 3.5 s, 9 in 10 under 6 s, less than a cent each.

## `ADMIRALTY_COMPACT_ON_ORDER_END`: compact when an order ends

Today a ship is compacted after any turn that leaves her context 40,000 tokens above its start
(`ADMIRALTY_COMPACT_TOKENS`), often in the middle of an order. With the switch, at the end of a turn:

| She has… | compacted from a growth of |
|---|---|
| an order just marked done | 20,000 (`ADMIRALTY_COMPACT_MIN`) |
| an open order on the board | 100,000, the hard cap (`ADMIRALTY_COMPACT_CAP`) |
| no order on the board (often the supervisors) | 40,000, as today |

The end of an order is `complete_task`, hers or anyone's, or the Admiral closing it. Known risk: review findings that
arrive after it find her with a summary only.

## `ADMIRALTY_COMPACT_BY_DEBT`: compact when it pays

A compaction costs time and tokens; without it, everything said since the start is read again on every call. The switch
(`src/compaction.rs`) weighs one against the other, and replaces the fixed 40,000 and `ADMIRALTY_COMPACT_ON_ORDER_END`.
In fresh input tokens of the ship's model:

- **Debt:** each call adds `r` × what her context has grown by since the last compaction. `r` is the price of reading from
  the cache: 0.05 on Opus and Sonnet, 0.025 on Fable, 0.1 on Haiku.
- **Price:** `r` × her context, plus 17,000 for writing the summary, plus what the next call writes to the cache (12,000
  until one was seen), times 2 on the one-hour cache or 1.25 on the five-minute one.

At the end of a turn:

| | compacted from |
|---|---|
| nobody waits for her | debt = the price, and 10,000 of growth |
| mail is queued, or she has an open order | debt = 2 × the price (`ADMIRALTY_COMPACT_BUSY_FACTOR`) |
| whoever waits | debt = 3 × the price, or 200,000 of growth |

An operation that is done is never compacted. The rule knows the calls made, not those to come: it can still compact just
before the work ends. The factor 2 is a judgment, not a measured optimum: in the benchmark a compaction at 56,000 tokens
took 23 to 26 s and needed 14 to 15 further calls to pay for itself.

## `ADMIRALTY_COMPACT_AT_EXPIRY`: compact an idle ship when her cache runs out

A compaction that is due while nobody waits for her is not done at once, but at 80 % of the cache's life (48 or 4
minutes), when no turn has begun since and it makes her next message cheaper by a margin. Called earlier, she still has
all her context, and a ship never called again costs nothing. With `ADMIRALTY_COMPACT_BY_DEBT`, a ship with an open order
who stays idle that long is compacted at the simple price too. Alone, it applies to the usual threshold of 40,000. Not for
the operation's flagship while her cache lasts an hour: she is compacted as without it.

`ADMIRALTY_COMPACT_EXPIRY_S` replaces the wait by so many seconds (for the tests).

## The table `compactions`

Written with or without a switch, one row per compaction: `why` (`threshold`, `due`, `forced`, `expiry`, `asked` by the
Admiral, `claude` for Claude Code's own in the middle of a turn), the context `before` and `after` (at her next call; empty
until then), `ms`, and `debt` and `price` as above. Their ratio says how ripe it was. Its cost is in `spending`.

## `ADMIRALTY_CACHE_BY_ROLE`: an hour for the flagship, five minutes for the others

The operation's flagship gets `CLAUDE_CODE_PROMPT_CACHE_TTL=1h`, every other ship and the read-only
processes (full reviews, councils, scouts) `5m`; it replaces `ADMIRALTY_CACHE_5M`.
Cheapest of four choices in a replay of past sessions (88.3 USD; 5 minutes for all 91.4, an hour for all 103.4), which had
run on the one-hour cache, and only if permission requests cost the flagship no turns.

## `ADMIRALTY_SMALL_OUTPUT`: shorter shell output

Ships get `BASH_MAX_OUTPUT_LENGTH=10000`. When a command prints more, Claude Code saves the whole to a file and shows the
ship its first 2,000 characters or so and the path (tried on 2.1.357 with Haiku: 28 KB of output, 2,287 characters shown).
Results of 10,000 to 30,000 characters were 37 % of all tool text in past sessions, and all of it is read again on every
call. Risk: the ship reads the file after all, which costs a call more. How often is not measured.

## `ADMIRALTY_CACHE_5M`: a five-minute prompt cache

Ships' processes, and the read-only ones (full reviews, councils, scouts), get `CLAUDE_CODE_PROMPT_CACHE_TTL=5m`. It is documented (code.claude.com/docs/en/prompt-caching and
env-vars: `5m` or `1h`, for the main conversation, from Claude Code 2.1.242); subagents have a variable of their own, left
alone. A `FORCE_PROMPT_CACHING_5M` in the daemon's environment wins over it. Cheaper to write, but a ship who waits more
than five minutes writes her whole context again: measure it last, with the other changes in place.
Tried on 2.1.357 with one short Haiku session: its writes were counted as five-minute ones. Its gain was not measured.

## `ADMIRALTY_LADDER`: an order starts lower and climbs when it fails

To be measured (`src/ladder.rs`). Without it, the effort of an order picks the model it is worked on (light = Haiku,
standard = Sonnet, deep = Opus or the ship's own top model). With it, that model is a **ceiling**.

**Start.** An order of the board (posted, released or reassigned) starts on the ship's own model, never above the ceiling and
never more than one rung under it:

| own model \ effort | light | standard | deep | deep, `think` xhigh or max |
|---|---|---|---|---|
| Haiku | Haiku | Haiku | Sonnet | Opus |
| Sonnet | Haiku | Sonnet | Sonnet | Opus |
| Opus | Haiku | Sonnet | Opus | Opus |
| Fable | Haiku | Sonnet | Fable | Fable |

An order without an effort, the Admiral's messages and `think` are as before. `send_message` with an effort takes its model
at once: it does not go through the ladder.

**Climb**, straight to the ceiling, when an open order of hers has one above the model her orders are worked on:

- she calls `escalate` with a reason (a tool and a rule that ships have only with the switch); or
- a second full review (`request_review`) of the same order has findings left. One that begins with `RAS` (nothing found) or
  `SURVIVE: none` (every finding disproved) is clean. A review that could not be completed does not count, nor does a step
  review.

The order goes on with her next message, her context kept. The last words of the turn in which she escalated are not sent as a
report to the order's author, who hears of it when the work ends; another ship who had set off that turn gets her answer.
If the order is closed, or given to another ship, before that turn ends, nothing goes on with her: the author gets those words.

The order is worked on at the ceiling until it is done, through a compaction too, and also when it is reassigned. The usual
rules still pick the model of each message: a lighter one is read on its own model, the Admiral's words on hers, another
order starts by the table, and the climbed order then goes on at its ceiling. How hard she thinks does not change with a
climb. An order a ship gave herself does not climb. With several open orders, the oldest with room is the one that climbs,
even one still waiting unread in her mail: when the order she works on has no room left, her failure (an escalation, a
failed review) counts for that one.

Each climb leaves one line in the channel, by `system`, with the trigger `escalate` or `reviews`:
`⬆ @Mutsu climbs from sonnet to opus for order 4 (escalate): the test still fails`

Kept in memory only: a restart of the daemon forgets a climb, and the order is back on the model it started on.
