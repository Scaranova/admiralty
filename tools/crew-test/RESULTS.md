# Which crew the flagship chooses for a large order

24 December 2026. Two kinds of measurement:

- **The choice** (`run.py`, orders in `orders.json`): the real flagship on Opus, every other ship a stand-in that takes her
  orders and does nothing. A run ends once the crew is chosen, so it says nothing of the finished work, its quality or its
  total cost. Three runs per order and version.
- **Finished work** (`tools/token-benchmark`): whole jobs with real ships and checks. One run per case and version.

In short, on `757b719` (25 December 2026): the flagship does a one-ship job herself. With her on Opus,
the bug fix and the feature cost what they cost on 1.2.0, and the 12-turn conversation has a median **4 % dearer and 18 % slower**,
but **that difference is not established**: it rests on two runs made on a shared machine, and the one run made alone was cheaper
than 1.2.0 ($0.802 against $0.872) and no slower (164 s against 166 s). With her on Sonnet the same cases cost about half as much, the
feature is faster, and the bug fix and the conversation are **not faster**. All runs passed their checks.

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

In the instructions of the ship in command (`IN_COMMAND` in `src/agent.rs`). It changed five times on 24 December 2026, and twice on the 25th.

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

**Fourth version (`3f38b2e`, `6cd6813`)**: full reviews in proportion. `request_review` ran when the order asks for it, when the change
is large or risky (security, permissions, data or migrations, concurrency, a public interface, many files), and in doubt;
also when the order said no but the change proves large or risky. A small job whose result the ship's tests check had none,
and her report said so. **This loosened a rule**: until then a ship in her own worktree was to ask for a full review of
everything she finished. Why: up to 1.2.0 the flagship did small jobs herself, without a review. Once all work went to a
ship, the Sonnet ships of the benchmark asked for one after each change of code, ten lines long or three hundred, and it cost
about as much as all the rest of the run, or more. The same version moves the review processes from the one-hour to the
ships' five-minute cache, which is cheaper to write.

**Fifth version (`5994b5e`, `6e27566`)**: the ship in command may do a very small job herself, at most two files and no risk.

**Sixth version (`ecdbe05`)**: she does herself every job one ship is enough for, with no order on the board, no brief and no plan. She
gives out independent parts that are minutes long each, long jobs, a job that needs a full review when she has no worktree of
her own, and work the Admiral wants done while he talks to her. A full review runs only when the order asks for it or the
change is really risky (security, permissions, migration or loss of data, concurrency); an ordinary feature that touches
stored data or money is not. A job that needs a full review goes to an operation also from the direct line (`757b719`).
Measured below.

**Now**: the same, and long work whose result can be checked (an audit, a study, a long document or rewrite) goes as one order to
one ship at `standard` effort (Sonnet); the order says how thorough it must be. It is split only when the parts read different
files. `deep` is for what is hard in itself, not for what is long. Why: the three `prompt.txt` runs below. **This wording itself has not been measured.**

## The choice, before (`389bd1e`) and after the first version (`885c322`)

Later versions were not measured this way.

| Order | | Ships, per run | They would work on | Seconds to the choice | USD to the choice |
|---|---|---|---|---|---|
| `study`: ten documents on tokio | before | 6, 6, 7 | Opus, one on Sonnet; one on Fable in 2 of 3 | 53, 57, 56 | 0.237, 0.236, 0.247 |
| | after | **1, 1, 1** | Opus | 27, 24, 21 | 0.148, 0.144, 0.125 |
| `manual`: twelve chapters on axum | before | 1, 3, 2 | Opus; one on Sonnet in 1 of 3 | 32, 44, 34 | 0.161, 0.206, 0.178 |
| | after | **1, 1, 1** | Opus | 24, 25, 24 | 0.142, 0.140, 0.136 |
| `two`: two unrelated jobs, in a hurry | before | 2, 2, 2 | Opus | 18, 16, 19 | 0.126, 0.118, 0.124 |
| | after | **2, 2, 2** | Opus | 20, 21, 21 | 0.123, 0.125, 0.127 |

The model follows the order's effort: `deep` puts a Sonnet ship on Opus, and a carrier on Fable.

## Finished work: the six benchmark cases

USD at list prices. New figures are **one run each**, those of 1.1.0, 1.2.0 and plain Claude Code medians of stored runs.
The two tables have different models: compare within a table only.

**Free model choice** (Opus flagship, the ships on the model of their order), against 1.2.0 (`cc538ac`) with the same free choice,
median of 3:

| Case | 1.2.0 | `fbaccb2`, full review of every change | `6cd6813`, reviews in proportion and on the five-minute cache |
|---|---|---|---|
| 1 question | $0.127, 14 s | $0.281, 65.6 s, passed | not run |
| 2 bug fix | $0.136, 15 s | over $0.574, stopped | **$0.242, 179.8 s, passed** |
| 3 feature | $0.317, 57 s | over $0.904, stopped | **$0.769, 117.9 s, passed** |
| 4 review | $0.218, 28 s | $0.316, 74.4 s, passed, 8 of 9 bugs | not run |
| 5 conversation, 12 turns | $0.872, 166 s | over $2.771, stopped in turn 6 (364 s for 5 turns) | not run: **unfinished** |
| 6 eight formats | $0.971, 243 s | not run | not run |

- "Stopped" is a spending limit of ours, set too low. The figure is a minimum, and the quality of that work is unknown.
- The full reviews on `fbaccb2` cost $0.358 of case 2, $0.601 of case 3 and $1.382 of case 5 (three of them).
- Case 2 on `6cd6813`: no full review, as the order said. About 120 s of its time is one command of the ship that waited for
  input (a stray `cat`); the rest took about 58 s.
- Case 3 on `6cd6813`: the flagship ordered the full review, because the job touches stored data and money. It found nothing
  and cost $0.407; the work itself cost $0.361. **No gain from the new review rule here**: at the five-minute price the review
  on `fbaccb2` would have cost $0.41 as well, so its lower cost is the cache's. With the review the job is dearer than on
  1.2.0; without it, the difference ($0.361 to $0.317) is too small to tell from one run.
- What is left of the gap is most likely the price of giving the work out: two ships each load their instructions and tools, an order and
  two reports are written, and the ship reads the repository. The flagship's own part was $0.078 (case 2) and $0.110 (case 3).
  1.2.0's flagship did these jobs herself. That she gave out all work was the Admiral's rule then, so that she stayed free for his next message; he lifted it on
  25 December 2026 for jobs that need only one ship.

**The ship in command does very small jobs herself** (`ff36049`, free model choice, the five cost switches, 24 December 2026).
Cases 2 and 3 run three times each, case 5 once; all seven passed. Median (lowest to highest):

| Case | 1.2.0, median of 3 | 1.2.1 rule (`6cd6813`), one run | `ff36049` |
|---|---|---|---|
| 2 bug fix | $0.136, 15 s | $0.242, 180 s | **$0.203** (0.192 to 0.279), **40 s** (39 to 45), 3 runs |
| 3 feature | $0.317, 57 s | $0.769, 118 s | **$0.879** (0.336 to 0.961), **134 s** (64 to 280), 3 runs |
| 5 conversation, 12 turns | $0.872, 166 s | not run | **$1.316, 239 s**, 1 run |

| Run | USD | Time | Who did the job | Full review |
|---|---|---|---|---|
| `1224-224027`, case 2 | 0.279 | 45 s | Yukikaze | none; a checkpoint review, $0.073 |
| `1224-224708`, case 2 | 0.192 | 39 s | Yukikaze | none |
| `1224-225007`, case 2 | 0.203 | 40 s | Yukikaze | none |
| `1224-224216`, case 3 | 0.961 | 280 s | Yukikaze | yes, $0.459 |
| `1224-224851`, case 3 | 0.336 | 64 s | Yukikaze | none |
| `1224-225059`, case 3 | 0.879 | 134 s | Musashi | yes, $0.513 |

- **The new rule does not help here.** The flagship gave out the job in all six runs of cases 2 and 3, so these runs do not
  measure it. She used it once in the seven runs: turn 12 of case 5.
- Neither case is back to 1.2.0. Case 2 costs half as much again and takes 2.6 times as long. The differences from the 1.2.1
  figures cannot be laid to the rule: it was not used, and those are one run each.
- Times that include a stray command: about 120 s of the 1.2.1 bug fix, and about 123 s of the first case 3 run here (in both,
  a `cat` waiting for input).
- Case 3 depends on whether the flagship orders the full review: $0.336 without it, $0.88 and $0.96 with it.
- In two of the three case 2 runs the order was still open on the board at the end.

**Case 5, turn by turn** (one run). Cost and time are far below the unfinished `fbaccb2` run ($2.771 by turn 6) and above
1.2.0 ($0.872, median of 3). No review ran. The flagship did 6 turns alone, 5 of them questions.

| Turn | | Done by | Flagship USD | Ship USD | Seconds |
|---|---|---|---|---|---|
| 1 | walk through an order's life | flagship | 0.171 | | 20.1 |
| 2 | untested behaviours | flagship | 0.070 | | 16.9 |
| 3 | order notes | Yukikaze | 0.092 | 0.064 | 23.7 |
| 4 | `order list` | Yukikaze | 0.079 | 0.067 | 32.6 |
| 5 | how search ranks | flagship | 0.067 | | 10.5 |
| 6 | exact SKU first | Yukikaze | 0.083 | 0.040 | 24.6 |
| 7 | largest corrections | flagship | 0.038 | | 6.4 |
| 8 | `report movements` | Yukikaze | 0.084 | 0.053 | 25.0 |
| 9 | partial shipping, design | flagship | 0.049 | | 16.5 |
| 10 | ship several ids | Yukikaze | 0.110 | 0.059 | 28.6 |
| 11 | `--tag` on low stock | Yukikaze | 0.079 | 0.040 | 18.1 |
| 12 | CHANGELOG.md | **flagship, a very small job** | 0.072 | | 16.1 |
| all | | | 0.993 | 0.322 | 239.1 |

(Plus $0.002 for naming.) In turns 1 and 5 a command of the flagship was put to the Admiral; the test answered yes at once,
so the times hold no waiting for a person.

**Everybody on Opus, medium effort**, version `625a5b4` (before the third version of the rule); no full review ran:

| Case | 1.1.0 | 1.2.0 | plain Claude Code | `625a5b4` |
|---|---|---|---|---|
| 1 question | $0.142 | $0.130, 12 s | $0.254 | $0.310, 44.7 s |
| 2 bug fix | $0.136 | $0.134, 15 s | $0.236 | $0.245, 28.2 s |
| 3 feature | $0.333 | $0.381, 67 s | $0.568 | $0.545, 81.2 s |
| 4 review | $0.221 | $0.221, 29 s | $0.400 | $0.520, 73.2 s, 9 of 9 bugs |
| sum of 1 to 4 | $0.83 | $0.87 | $1.46 | $1.62 |
| 5 conversation, 12 turns | $1.073 | $0.891 | $1.259 | about $2.18 for 8 turns, then cut |
| 6 eight formats | $1.033 | $1.014, 258 s | $1.328 | not run |

Cases 1 to 4 passed. The flagship's part was 39 % of the cost, the reason for the third version.

## One-ship jobs done by the flagship (`757b719`), 25 December 2026

Free model choice, the five cost switches, Claude Code 2.1.358 (the stored 1.2.0 runs: 2.1.357). "Sonnet" is the same build
with only the flagship's own model set to Sonnet, which only the harness does here (`--flagship sonnet`); the default is still
Opus. Median (lowest to highest):

| Case | Version | Runs | USD | Seconds | Who did the job | Full review | Checks | Orders left open |
|---|---|---|---|---|---|---|---|---|
| 2 bug fix | 1.2.0 | 3 | 0.136 (0.131–0.141) | 15 (15–17) | flagship | none | passed | 0 |
| | `ff36049` | 3 | 0.203 (0.192–0.279) | 40 (39–45) | another ship | none | passed | 2 runs of 3 |
| | Opus | 3 | 0.135 (0.131–0.141) | 15 (13–16) | flagship | none | 4/4 each | 0 |
| | Sonnet | 3 | **0.066** (0.064–0.074) | 16 (12–21) | flagship | none | 4/4 each | 0 |
| 3 feature | 1.2.0 | 3 | 0.317 (0.306–0.323) | 57 (53–60) | flagship | none | passed | 0 |
| | `ff36049` | 3 | 0.879 (0.336–0.961) | 134 (64–280) | another ship | 2 runs of 3 | passed | 0 |
| | Opus | 3 | 0.316 (0.311–0.347) | 56 (56–62) | flagship | none | 12/12 each | 0 |
| | Sonnet | 3 | **0.143** (0.138–0.145) | **41** (38–58) | flagship | none | 12/12 each | 0 |
| 5 conversation | 1.2.0 | 3 | 0.872 (0.862–0.881) | 166 (158–171) | flagship | none | passed | 0 |
| | `ff36049` | 1 | 1.316 | 239 | both | none | passed | 0 |
| | Opus | 3 | 0.906 (0.802–0.917), **dearer** | 195 (164–203), **slower** | flagship | none | 11/11 each | 0 |
| | Sonnet | 3 | **0.455** (0.454–0.470) | 183 (177–190), **slower** | flagship | none | 11/11 each | 0 |

Large jobs, **one run each**, so the sizes of these gaps are rough:

| Job | Version | USD | Time | Ships, with the flagship | Faults found | Checks |
|---|---|---|---|---|---|---|
| L2 | `625a5b4` | 0.837 | 256 s | 2 | 6 of 6 | passed |
| L2 | Opus | 1.128, **dearer** | 248 s | 1 | 6 of 6 | 21/21 |
| L2 | Sonnet | **0.449** | **157 s** | 1 | 6 of 6 | 21/21 |
| L1 | `de6817b` | 2.181 | 220 s | 5 | 11 of 12 | passed |
| L1 | Sonnet | **1.505** | **188 s** | 5 | 11 of 12 | passed |

- L1 on Sonnet was still split, one library to each of four ships, all on Sonnet; the flagship kept no part. The fault missed
  is the same as before (`_count_to_size`). No order left open, no full review.
- L2 was not split by either model, as before. On Opus the flagship doing it herself costs a third more than giving it to a
  ship on Sonnet did.
- **Quality, what was seen beyond the checks**: the bug fix is the same one line on both models. On Sonnet she writes fewer
  tests (feature: 36, 36 and 39 tests in all, against 40, 40 and 41 on Opus; conversation: 38, 39 and 42 against 41, 41 and
  42), and on L2 shorter documents (720 to 960 words against 990 to 1,120) without checking each citation against its
  statement. Opus also tried its fixes for six faults on a copy. No one has judged the texts or the design advice.
- **Shared machine**: from 16:10 other benchmarks of this operation (three or four processes) and one build ran beside these.
  This holds for the second and third case 5 run of each model, L1 and both L2 runs; their times may be too long. The earlier
  runs ran alone, among them the first case 5 of each model (164 s Opus, 190 s Sonnet) and all of cases 2 and 3.
- The runs of this section cost $9.09.

## A long audit: one order, three ways (`prompt.txt`), 25 December 2026

The order of the audit in "Why" above, on build `757b719` with the five cost switches; the repository audited is `8f6b710`. **One run each.**

| | O: one Opus ship | S: three Opus ships | M: one Sonnet ship | 1.0.0 | 1.2.1 |
|---|---|---|---|---|---|
| Flagship on | Opus | Sonnet | Opus | | |
| Finished | yes | **no**, stopped at our $15 limit | yes | | |
| Time | 22 min 56 s | 17 min 17 s, cut | **13 min 48 s** | 16 min 43 s | 27 min 57 s |
| Tokens | 8.97 M | 16.51 M | 5.83 M | 6.21 M | 24.06 M |
| USD | 8.92 | 15.21 | **3.00** | about 8.0 | 13.92 |
| Files of 17 | 17 | 13 | 17 | | |
| Mechanisms described | 77 | 115, not merged | 87 | | |
| References to code, missing | 3473, 0 | 801, 0 | 229, 0 | | |
| Rows of data (CSV) | 2995 | 336 | 180 | | |
| Words in the 15 documents | 38,530 | | 27,583 | | |
| Five claims drawn at random and read in the code | 4 hold, 1 partly wrong | not drawn | 5 hold | | |

- **M was not the flagship's choice.** A line added to her instructions in the test instance told her to give the whole order to one
  ship at `standard` effort. In O and S, left to herself, she chose `deep`.
- **M's audit is thinner than O's**: 28 % fewer words, about a fifteenth of the references and of the rows, and its document on the
  optimisations is 7 kB against 60 kB. Five claims per side do not prove equal quality, and 1.0.0's audit was not checked this way.
- S cost more with its split into three parts, each ship reading for herself. It is not shown to come from the flagship on
  Sonnet: her own part was $0.46.
- Other work was going on the machine, so the times are not clean.

## Ideas to save tokens and time, 25 December 2026

Code of `757b719`, free model choice, the five cost switches; the flagship did every job herself. Median (lowest to highest).

**Is Sonnet enough as flagship where it is harder?** All runs passed:

| Case | Sonnet, 3 runs | Opus, 1 run |
|---|---|---|
| 1 question | $0.082 (0.079–0.083), 31 s | $0.129, 18 s |
| 4 review, bugs found of 9 | $0.109 (0.107–0.112), 33 s; 9, 8, 9 | $0.216, 32 s; 9 |
| 6 eight formats | $0.372 (0.361–0.424), 188 s | $0.934, 253 s |

**One change at a time** (runs in brackets; every run passed its checks). "Control" is medium effort, what a ship gets when nobody chooses one:

| Flagship | Idea | 2 bug fix | 3 feature | 5 conversation, 12 turns |
|---|---|---|---|---|
| Sonnet | control | $0.067 (0.065–0.068), 15 s [3] | $0.142 (0.140–0.143), 42 s [3] | $0.462 (0.434–0.490), 183 s [2] |
| | **low effort** | **$0.060** (0.060–0.061), 16 s [3] | **$0.131** (0.129–0.133), 37 s [3] | $0.424 (0.418–0.430), 164 s [2] |
| | calls batched | $0.067 (0.063–0.070), 16 s [3] | $0.150 (0.137–0.158), 42 s [3] | $0.416 (0.402–0.430), 170 s [2] |
| | short rules | $0.071 (0.055–0.073), 18 s [3] | $0.131 (0.128–0.141), 38 s [3] | $0.435 (0.408–0.462), 172 s [2] |
| Opus | control | $0.145 (0.137–0.151), 16 s [3] | $0.325 (0.325–0.328), 63 s [3] | not run |
| | low effort | $0.125 (all three), 15 s [3] | $0.319 (0.311–0.345), 59 s [3] | $0.850 (0.848–0.853), 178 s [2] |
| | calls batched | $0.132 (0.123–0.143), 15 s [3] | $0.333 (0.325–0.337), 62 s [3] | $0.868, 184 s [1] |
| | short rules | $0.130 (0.124–0.133), 18 s [3] | $0.299 (0.295–0.309), 59 s [3] | not run |

- **Kept: low effort on Sonnet**, when nobody chose another. It also passed the review ($0.097 (0.096–0.109), 25 s; 9, 9 and 8 bugs of 9; 3 runs)
  and the eight formats ($0.323, 122 s; one run). Opus keeps its own default: there only the bug fix gained.
  Its reach is small: a ship with an order at `standard` effort works at medium, and the instructions ask for an effort on every order.
  Low is for a flagship set to Sonnet, which is not the default, and for messages to a Sonnet ship outside such an order. These runs
  measured only the first, always without an order on the board. Step reviews and permission verdicts were not measured and stay at medium or above.
- **Not kept: calls batched** (one sentence that asks for few calls): no clear gain.
- **Not kept: short rules** (the fleet's common rules in 2,992 characters instead of about 8,500). They gain on Opus, but these cases never
  use the rules that were shortened (reviews, permissions, orders to other ships): a case with several ships has to come first.
- **Not pursued: two small calls to Haiku per run** (a start-up probe and the operation's name), about 2 % of a bug fix.
- Limits: up to six runs side by side on a shared machine, so times are a little noisy. The checks do not
  judge how well a text or a design is made.
- These runs cost $17.56.

## Finished work: two large jobs

`L1`: four libraries that share no reading. `L2`: five documents and a fault list on one library.

| Job | Version | Models | Result | USD | Time | Ships, with the flagship |
|---|---|---|---|---|---|---|
| L1 | `de6817b` | free choice | passed, 11 of 12 faults | 2.181 | 220.2 s | 5 |
| L2 | `de6817b` | free choice | stopped by our limit, **unfinished** | over 2.54 | 896 s | 2 |
| L2 | `625a5b4` | free choice | passed, 6 of 6 faults | 0.837 | 256.1 s | 2 |
| L2 | plain Claude Code | Opus, medium | passed, 6 of 6 faults | 1.50 | not valid | |

- In these runs she split the job that shares no reading, and did not split the one that does. Both were run again on
  `757b719`; see "One-ship jobs done by the flagship" above.
- L1 is from before the sentence that ends a job with its report, and from one run. The fault it missed: `_count_to_size` in
  `libs/plist/plistlib.py`, a `<` turned into `<=` at 256.
- The first L2 run went over finished work again and again; that sentence was added because of it.
- The L2 gap to plain Claude Code ($0.837 to $1.50) is not the crew's merit alone. Most of the work ran on Sonnet ($0.696)
  instead of Opus, at half the price. Plain Claude Code also writes the dearer one-hour cache: at the five-minute price its run
  would cost $1.24. A call cut by a connection error adds about $0.08.
- The time of the plain L2 run (535 s) is not valid: 13 connection errors between 16:42 and 16:46.
- **Not measured**: L1 on plain Claude Code, L1 and L2 on 1.2.0. Whether 1.2.0 would have been dearer on them is not known.

## Smaller models for checkable work

1.2.0 (`cc538ac`), everybody pinned to one model, medium effort. The flagship worked alone, except in Haiku's
second run of case 6:

| Case | Opus, median | Sonnet, each run | Haiku, each run |
|---|---|---|---|
| 3 feature | $0.381, 67 s | $0.271, $0.214, $0.139 (203, 184, 37 s), all passed | $0.017, $0.018 (74, 83 s), both passed |
| 4 review | $0.221, 29 s | $0.105, $0.108, $0.110 (23 to 26 s), all passed; 8, 8, 9 of 9 bugs | $0.006, $0.009 (25, 42 s), both passed; 9, 7 of 9 bugs |
| 6 eight formats | $1.014, 258 s | $0.378, $0.387, $0.426 (148 to 161 s), all passed | $0.117, 345 s, **failed** (JSON Lines); a second run, given to other ships and reviewed, stopped by hand at $0.672 |

Hence the rule: Sonnet for work whose result can be checked, Haiku for small exact jobs only. Sonnet was slower than Opus in two
of three runs of case 3.

## Limits

- The choice: three orders, three runs each, one flagship model, and the first version of the rule. The audit that raised the
  question was run again on `757b719`, once in each of three ways.
- Finished work before `ff36049`: one run each, so a difference of a few cents or seconds says nothing. No case was run on
  every version.
- On `757b719`: cases 1, 4 and 6 once each on Opus, and the large jobs only once each. On the present rule and effort together: nothing.
- Case 5 is the case closest to daily use. It is now finished, three times on each model.
