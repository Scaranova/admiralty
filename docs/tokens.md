# Where the fleet's tokens go

A study of one real operation (#isometric-office, 12 sessions, 11 ships, about 50 minutes in), read from
the live database (opened read-only) and from the usage numbers of the fleet's own Claude Code transcripts.

## How it was measured

- `python3 -I tools/token-study/usage.py`: per session, the API calls, turns, tokens by kind (fresh input,
  cache write, cache read, output), the first call, the largest context and the model switches. It reads
  usage numbers only, never transcript text.
- `python3 -I tools/token-study/timeline.py <op>`: who spoke when, and the permission requests by
  (asker, supervisor, outcome).
- Both only print. Redirect their output to `tools/token-study/out/`, which is gitignored: the timeline
  holds message excerpts. Only aggregates are quoted here.

Nothing below is a price: the four kinds of tokens are billed very differently (a cache read is about a
tenth of fresh input, a cache write more than fresh input), and the models differ. Counts are exact, the
split of a session's turns between causes is not, and is marked as an estimate where it is one.

## Measured figures

Snapshot taken on 2026-12-22 at about 22:40 local time, mid-operation; the live counts have moved since.

| | API calls | turns | cache write | cache read | output |
|---|---|---|---|---|---|
| Whole fleet | 299 | 135 | 1 040 180 | 15 117 293 | 180 664 |
| @Nagato, flagship and supervisor (op 2) | 93 | 44 | 122 398 | 4 679 616 | 25 564 |
| @Atago, escort leader and supervisor | 91 | 46 | 54 757 | 4 382 392 | 9 395 |
| The seven working ships together | 100 | 38 | 804 165 | 5 604 081 | 140 076 |
| @Nagato's direct line (op 1) | 13 | 5 | 25 212 | 424 284 | 5 577 |
| @Zuikaku and @Shinano (reserve) | 2 | 2 | 33 648 | 26 920 | 52 |

Fresh (uncached) input is negligible: 818 tokens in all. The fleet's bill is context re-read from the
cache, once per API call, and cache writes.

1. **Supervision is 60 % of the context read.** The two supervisors account for 9 062 008 of 15 117 293
   cache-read tokens and 184 of 299 API calls, yet only 19 % of the output. In the same period the board
   shows 98 permission requests (52 to @Nagato, 46 to @Atago; 5 refused). Every request is a full turn of
   the supervisor: two API calls, each re-reading her 50 000 to 86 000 token context. The split between
   permission turns and her other turns is an estimate: @Atago had almost nothing else to do, so nearly all
   of her 4.4 M is permissions; @Nagato also planned and received reports.
2. **Each answer came back twice.** The supervisor's closing words were forwarded to the asking ship as a
   `Report:`. The ship was busy (she was waiting on that very tool call), so the reports queued and cost
   her one more turn at the end of hers ("N messages reached you … handle EVERY one"), and her answer to
   that batch was then reported back to the supervisor, who took a turn to say it was her own report echoed
   back. One ship's wake-up message carried nine such reports.
3. **A cut-off request is refused, then sent again.** The tool input shown to the supervisor is clipped at
   1 500 characters (`src/fleet.rs`, `approve`). Two refusals seen during this study gave that as their
   only reason; each cost a refusal turn, a rewrite and a new request. The other refusals were not read.
4. **A wake-up costs about 30 000 tokens before a word is read.** A session's first call writes 14 000 to
   16 800 tokens to the cache and reads 13 460 (Claude Code's own prompt, shared by all ships). The fleet
   rules (`RULES` in `src/agent.rs` on `feat/isometric-office`, 6 152 characters, roughly 1 500 tokens at 4 characters per token; not measured with a tokenizer) are a small part of it; the rest is Claude
   Code's environment, the Admiral's skills and agent listings, and the tool names. The hub's tool
   schemas are deferred by Claude Code (loaded on demand), so they are not paid on every turn: not
   measured separately.
5. **Naming a ship wakes her.** The first order of the operation, opened with `create_operation`, named
   ten ships while describing the split. All ten were started, none had an order, the flagship was not
   among the recipients, and each answer came back to her as a report. @Zuikaku and @Shinano show the bare
   price: 30 290 tokens of context each for a 26-token "standing by", 60 580 in all; the eight others paid
   the same first turn (about 242 000 tokens) before their real orders arrived.
6. **A model switch rewrites the whole context.** The prompt cache is per model. @Musashi, @Yukikaze and
   @Shimakaze each switched twice (an order's effort, then back to their own model). @Musashi wrote
   250 189 tokens to the cache and @Shimakaze 158 594, against 41 000 to 107 000 for ships of similar
   activity that never switched. The cause of the switch back is in `say` (`src/agent.rs`): any message
   that is not a report and carries no effort returns her to her own model.
7. **Reviews.** No full review had run when the figures were taken: not measured. By reading the code,
   the four passes and the judge each receive up to 1 500 diff lines; the comment says they share the
   prompt cache, but they start at the same moment and the common text is in the same block as the
   question, so sharing is doubtful. Not measured.
8. **Context for a delivery** (`src/context.rs`) is capped (8 lines of 300 characters, 6 of 800 for a
   newcomer) and small beside the above. Not measured separately.

## Implemented

**A permission request is no longer reported back** (`reply_target` in `src/agent.rs`, `PERMISSION_HEAD`
and `grant_note` in `src/fleet.rs`). The decision already returns to the asking ship as the result of her
tool call. So that nothing is lost, the `reason` of `answer_permission` now also travels with a grant: it
reaches the ship as one report, only when the supervisor wrote one. She reads it after her current turn,
as she read the forwarded words before, so a grant cannot be conditional; a ship recalled or stopped
meanwhile is not started again for it. The request text and the tool
description tell the supervisor so. Her closing words still appear in the channel.

- Before: 98 requests, each followed by a forwarded report; these were batched into extra turns of the
  asking ships (at least one per ship turn that asked for anything) and echo turns of the supervisors.
- A grant with a note still costs the asking ship one report (batched with whatever else reached her
  during her turn), so only bare grants save the extra turn.
- After: not measured. It needs the daemon restarted on this build and a comparable operation. Expected
  from the mechanism: no report for a bare grant, hence no extra turn for the ship and no echo turn for
  the supervisor. `usage.py` before and after gives the figure (turns and cache read of the supervisors).
- Tests: `a_permission_request_is_not_reported_back`, `what_a_supervisor_adds_to_a_grant_reaches_the_ship`.

## Not implemented: larger, riskier

Ordered by what the figures suggest they would save.

1. **Fewer permission requests** (the 60 %). They change who is allowed what, so they are the Admiral's
   call: grant read-only tools (Read, Grep, Glob) inside the operation's directories and worktrees without
   asking; give carriers and escorts a worktree or add the worktrees with `--add-dir`, since a read outside
   the working directory asks every time; have supervisors use `always` for a tool once judged.
2. **Answer requests outside the flagship's session**: a fresh read-only one-shot on a small model with
   the order and the request, instead of a turn of a session holding 86 000 tokens. Changes who judges.
3. **Show the supervisor the whole input**, or its head and tail, instead of the first 1 500 characters.
   More tokens per request, fewer refusals; the balance is not measured.
4. **Do not start a ship that is merely named**: in `give_order`, an order naming many ships starts them
   all and skips the flagship. Routing it to the flagship unless it comes from the Admiral would have
   saved about 300 000 tokens here, but it changes what `@Name` does.
5. **Keep the model across messages that carry no effort** (resume after a pause, a question from another
   ship), so the cache is not rewritten twice. Changes which model works.
6. **Gather reports for a few seconds** before waking an idle flagship: ten reports become one turn.
   Adds a delay.
7. **Reviews**: start one pass first and the others once it has answered, and send the common part as its
   own block, so the diff is written to the cache once. To be measured before and after with `usage.py`.
8. **Slimmer first turn**: the skills and agent listings of the Admiral's Claude Code setup are in every
   ship's context. Removing them would take away skills the reviews rely on.
