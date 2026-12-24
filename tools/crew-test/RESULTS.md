# Which crew the flagship chooses for a large order

24 December 2026. The real flagship on Opus, every other ship a stand-in that takes her orders and does nothing
(`run.py`, orders in `orders.json`). A run ends once the crew is chosen, so this measures the choice, **not** the finished
work, its quality or its total cost. Three runs per order and version.

## Why

One large order, a full audit, took 1.0.0 16 min 43 s and about $8, with the flagship alone. 1.2.0 gave it to four ships:
28 min 40 s, $43.4, unfinished. Three of the four were carriers on Fable. One run per version.

## The cause

**Proven**

- The sentences about the crew and the efforts are the same in both versions (`c7d8764`, `5d38e34`).
- 1.0.0 splits a large study as well, in 3 runs of 3 (`study`): 7, 4 and 4 ships besides the flagship, who kept a part for
  herself. 1.2.0: 7, 5 and 8. So one ship alone was not 1.0.0's rule.
- Of what each of the four ships read, 51 to 61 % was also read by another of them, and 24 to 28 % by all four.
- She took ships without a worktree of their own "so the operation adds no branch to the repository". That left carriers
  and escorts.
- Between the two runs, Claude Code's own memory had gained a note: the flagship never does tasks herself. With that note,
  1.2.0 gave everything away and worked on nothing herself, in 3 runs of 3; without it she also wrote part of the study
  herself, in 3 of 3. The note explains why she stayed out, not why she split.

**Not proven**

- That the lone run of 1.0.0 was chance. It fits the above, but the audit itself was not repeated.

## The rule

In the instructions of the ship in command (`IN_COMMAND` in `src/agent.rs`). It changed four times on 24 December 2026.

**First version (`885c322`)**, measured in the table below: look at the size of the job, then give all of it to one ship;
another only for a part that shares hardly any reading and saves time worth her price; no carrier for long reading or
writing; a worktree is no reason to take another ship.

**Second version (`a14da53`, its last point `3a3416d`)**:

- One ship for all of it when its parts read the same files or follow one another.
- As many ships at once as there are parts when these read different files and each is minutes of work.
- Sonnet (`standard`) for work whose result can be checked, also when it is large; Haiku (`light`) for small exact jobs.
- A report that gives what was asked ends the job: no second pass over finished work.

**Third version (`8f16cf2`, `fbaccb2`)**: the same, and the ship in command reads less. A job for one ship goes out at once;
she looks first only when the order names several things or a whole area, to see whether to split it. A report that gives its
checks and their results is not gone through again. Why: in the small benchmark cases her own part was 39 % of the cost, much
of it reading what the ship read as well.

**Now**: full reviews in proportion. `request_review` runs when the order asks for it, when the change is large or risky
(security, permissions, data or migrations, concurrency, a public interface, many files), and in doubt. A small job whose
result the ship's tests check has none, and her report says so. **This loosens a rule**: until now a ship in her own worktree
was to ask for a full review of everything she finished. Why: up to 1.2.0 the flagship did small jobs herself, without a
review. Since all work goes to a ship, the Sonnet ships of the benchmark asked for one after each change of code, ten lines
long or three hundred, and it cost more than all the rest of the run.

The table below measures the first version only.

## Before (`389bd1e`) and after the first version (`885c322`)

| Order | | Ships, per run | They would work on | Seconds to the choice | USD to the choice |
|---|---|---|---|---|---|
| `study`: ten documents on tokio | before | 6, 6, 7 | Opus, one on Sonnet; one on Fable in 2 of 3 | 53, 57, 56 | 0.237, 0.236, 0.247 |
| | after | **1, 1, 1** | Opus | 27, 24, 21 | 0.148, 0.144, 0.125 |
| `manual`: twelve chapters on axum | before | 1, 3, 2 | Opus; one on Sonnet in 1 of 3 | 32, 44, 34 | 0.161, 0.206, 0.178 |
| | after | **1, 1, 1** | Opus | 24, 25, 24 | 0.142, 0.140, 0.136 |
| `two`: two unrelated jobs, in a hurry | before | 2, 2, 2 | Opus | 18, 16, 19 | 0.126, 0.118, 0.124 |
| | after | **2, 2, 2** | Opus | 20, 21, 21 | 0.123, 0.125, 0.127 |

The model follows the order's effort: `deep` puts a Sonnet ship on Opus, and a carrier on Fable.

## Limits

- Three orders, three runs each, one flagship model. The audit that raised the question was not run.
- One ship on a job of this size may take longer than several. How long, how much it costs and how good the result is
  remains to be measured on finished work.
- The runs measured the first version of the rule, not the present one.
