# Token benchmark: normal session, 1.0.0, 1.1.0, 1.2.0 and 1.2.0 with flexible effort

24 December 2026. Claude Code 2.1.357, API-equivalent cost at the official prices read on 22 December 2026 (`../prices.json`).

**Best version: 1.2.0.** On these six tasks it costs about 31 % less than a normal Claude Code session, with every check passed on both sides
and about the same time. Flexible effort (the ladder) shows no gain and can leave work unfinished: keep it off.

## Overall: all six cases, Opus 5.6 at medium effort

Sum of the six medians, three runs per case and version.

| | Normal session | 1.0.0 (1) | 1.1.0 | 1.2.0 (2) |
|---|---|---|---|---|
| Runs passed | 18/18 | 18/18 | 18/18 | 18/18 |
| Cost, USD | 4.04 | 3.83 | 2.97 | **2.77** |
| Against a normal session | | -5 % | -26 % | **-31 %** |
| Cost at equal cache price, USD (3) | 4.04 | 3.83 | 3.66 | **3.42** |
| Tokens read and written, million | 2.62 | 2.32 | 1.89 | 1.89 |
| Output tokens, thousand | 75.2 | 68.4 | 76.1 | 70.5 |
| Time, seconds | 595 | 531 | 590 | 553 |

1. This column holds commit `3e5c143`, close to 1.0.0 but not identical. 1.0.0 itself was not measured.
2. 1.2.0 was measured some hours later, after a fault of the test setup was fixed (some writes in `/tmp` were refused). 1.1.0 ran on both setups
   and gave $2.97 and $2.94, so the two agree; the comparison with a normal session is still indirect.
3. Since 1.1.0, Admiralty uses the five-minute prompt cache, which is cheaper to write than the one-hour cache of the other two. This line charges
   every version the one-hour price. About half of the saving comes from that cheaper cache, the other half from fewer tokens.

## Per case

Median cost in USD (lowest to highest), then median seconds.

| Case | Normal session | 1.0.0 (1) | 1.1.0 | 1.2.0 (2) | 1.2.0 v normal |
|---|---|---|---|---|---|
| 1 question | 0.254 (0.238-0.265), 16 s | 0.367 (0.238-0.379), 13 s | 0.141 (0.141-0.145), 16 s | 0.130 (0.127-0.140), 12 s | -49 % |
| 2 bug fix | 0.236 (0.225-0.250), 13 s | 0.269 (0.265-0.281), 13 s | 0.128 (0.127-0.163), 15 s | 0.134 (0.129-0.158), 15 s | -43 % |
| 3 feature | 0.568 (0.559-0.687), 74 s | 0.559 (0.498-0.688), 70 s | 0.403 (0.312-0.446), 78 s | 0.381 (0.360-0.393), 67 s | -33 % |
| 4 code review | 0.400 (0.388-0.412), 41 s | 0.364 (0.350-0.380), 26 s | 0.247 (0.235-0.262), 34 s | 0.221 (0.218-0.256), 29 s | -45 % |
| 5 long conversation | 1.259 (1.255-1.320), 174 s | 1.025 (1.007-1.127), 151 s | 1.017 (1.000-1.154), 184 s | 0.891 (0.875-0.969), 171 s | -29 % |
| 6 large job | 1.328 (1.307-1.372), 278 s | 1.250 (1.231-1.277), 258 s | 1.036 (0.988-1.044), 262 s | 1.014 (0.952-1.083), 258 s | -24 % |

The cost ranges of 1.2.0 and a normal session do not touch in any case, also at equal cache price. The time ranges overlap in most cases: no
speed gain is claimed. 1.0.0 was dearer than a normal session on the two smallest tasks (case 2 clearly, case 1 within the noise).

## 1.2.0 against 1.1.0, same setup, same model

| Case | 1.1.0 USD | 1.2.0 USD | Reading |
|---|---|---|---|
| 1 | 0.142 (0.131-0.142) | 0.130 (0.127-0.140) | within the noise |
| 2 | 0.136 (0.134-0.143) | 0.134 (0.129-0.158) | within the noise; 1.2.0 about 1 s slower |
| 3 | 0.333 (0.327-0.394) | 0.381 (0.360-0.393) | within the noise; 1.2.0 uses more tokens (200k against 117k) |
| 4 | 0.221 (0.214-0.221) | 0.221 (0.218-0.256) | within the noise |
| 5 | 1.073 (1.014-1.076) | 0.891 (0.875-0.969) | **-17 %**, and faster |
| 6 | 1.033 (0.932-1.094) | 1.014 (0.952-1.083) | within the noise |
| Sum | 2.94 | 2.77 | -6 %; 3.62 against 3.42 at equal cache price |

- Case 5 is the only clear gain. 1.1.0 compacted the conversation once in each run; 1.2.0 waited and never needed to. The rule was changed after
  case 5 had shown the fault, so this confirms the repair and is not independent proof.
- Two of the three 1.1.0 runs of case 5 hold a 120 s stall from a command the model wrote. Seconds with it: 318 (224-319); without: 199 (198-224);
  1.2.0: 171 (170-183).
- 1.1.0's runs of case 4 were made earlier in the night than 1.2.0's, not in turn with them.

## 1.2.0 with flexible effort against 1.2.0: the ladder

Same commit (`cc538ac`, the code merged into `main` as `21a5aac`), only `ADMIRALTY_LADDER` differs. The ships choose model and effort
freely on both sides, so **do not compare these figures with the tables above**.

| Case | 1.2.0 USD | with flexible effort, USD | 1.2.0 s | with flexible effort, s |
|---|---|---|---|---|
| 1 | 0.127 (0.119-0.142) | 0.130 (0.125-0.135) | 14 | 13 |
| 2 | 0.136 (0.131-0.141) | 0.140 (0.133-0.175) | 15 | 15 |
| 3 | 0.317 (0.306-0.323) | 0.337 (0.327-0.346) | 57 | 59 |
| 4 | 0.218 (0.215-0.269) | 0.212 (0.208-0.222) | 28 | 28 |
| 5 | 0.872 (0.862-0.881) | 0.868 (0.824-0.917) | 166 | 167 |
| 6 | 0.971 (0.940-0.986) | 0.916 (0.888-1.030) | 243 | 231 |
| Sum | 2.64 | 2.60 | 523 | 512 |
| Tokens, output | 1.59 M, 66.0k | 1.71 M, 65.1k | | |

18/18 runs passed on each side. **No difference is proven:** the ladder acts only on orders posted on the board, and no run posted one. In case 3 the
cost ranges do not touch, but the switch did nothing there, so that is chance.

Two tasks with orders for other ships were therefore run apart, 12 runs. Cost and time count only runs in which every order was completed:

| Task | Ladder | Checks | All orders done | USD | Seconds |
|---|---|---|---|---|---|
| F2, feature and review | off | 3/3 | 3/3 | 1.112 (1.052-1.221) | 155 (143-307) |
| F2, feature and review | on | 2/3 | **0/3** | none | none |
| F4, code review | off | 3/3 | 3/3 | 0.603 (0.560-0.634) | 96 (89-105) |
| F4, code review | on | 3/3 | 2/3 | 0.363 and 0.526 | 90 and 122 |

With the ladder on, Haiku built the F2 feature and reported, but never marked her order as done, so the review never started. F4 looks cheaper, but two
complete runs prove nothing. The failed F2 run holds correct code on a branch that Admiralty's Merge button does not look for.

## Where the tokens go

Average cost of one round of the six cases, Opus only, USD.

| | Normal session | 1.0.0 (1) | 1.1.0 | 1.2.0 |
|---|---|---|---|---|
| Cache writes | 2.13 | 2.08 | 1.16 | 1.09 |
| Cache reads | 0.47 | 0.41 | 0.34 | 0.34 |
| Output | 1.51 | 1.35 | 1.48 | 1.38 |
| Fresh input | 0.00 | 0.01 | 0.02 | 0.00 |

Nearly all of the saving is in cache writes: a shorter list of tools and the cheaper cache. A normal session asked for 86 permissions in its 18
runs; Admiralty asked for none.

## Probes of Admiralty's own mechanisms

Median USD of three runs, all passed. They name ships and tools, so a normal session has no figure.

| Probe | 1.0.0 (1) | 1.1.0 | 1.2.0 |
|---|---|---|---|
| Permission request (p1) | 0.456, 27 s | 0.136 (0.135-0.154), 17 s | 0.159 (0.159-0.161), 22 s |
| Message during an order (p2, free choice) | 0.498, 39 s | 0.103, 35 s | 0.106 (0.092-0.199), 39 s |
| Two step reviews (p3) | 0.943, 45 s | 0.441 (0.401-0.447), 28 s | 0.191 (0.155-0.196), 42 s: **free choice**, not comparable |

1.2.0 is dearer than 1.1.0 on p1, mostly from extra calls to load tools and to handle the board order.

## Limits

- Three runs per case cannot show a difference of 2 to 4 %. They do not prove an equal success rate either.
- The model is pinned in the main tables; a normal session at another model or effort gives other figures.
- Case 5's turns follow within seconds. The five-minute cache and the compaction at cache expiry are **not tested with a real pause**: after a pause of more
  than five minutes, Admiralty has to write its cache again.
- Several switches never acted in the six cases: one-call verdicts, no start on a mere mention, compaction at the end of an order.
- The new compaction rules started two compactions with a real model, both on Haiku in F2. Whether they paid off is not shown.
- Cases 1 and 4 are scored by wording, so all 45 answers were checked by hand. All 21 answers to case 1 are right; two of 1.1.0, on the second setup, had
  been marked as failed. All 24 reviews name the nine seeded bugs.
- Cut for lack of time: the six runs of `SMALL_OUTPUT` (it stays off), and the runs with a real pause.
- Four runs were cut short (one normal session, three of 1.1.0) and repeated; they are in no figure. Two p2 runs of 1.0.0 carry a void mark in
  `runs.csv` that was a false alarm of the harness; they count.
- One stray build ran for 30 s during one 1.1.0 run of case 6; the run is kept.

## What to change in Admiralty

1. Keep 1.2.0's five switches on: `SHORT_TOOLS`, `CACHE_5M`, `COMPACT_BY_DEBT`, `COMPACT_AT_EXPIRY`, `ONE_CALL_VERDICT`.
2. Keep `LADDER`, `SMALL_OUTPUT`, `NAMED_NO_START`, `COMPACT_ON_ORDER_END` and `CACHE_BY_ROLE` off.
3. When a ship reports while her order is still open, say so to the one who gave it. Without that, the orders behind it wait for ever.
4. Let the Merge button find a branch the flagship named herself, or forbid other names.
5. Load the tools for orders and reviews in fewer calls: this is what 1.2.0 loses in case 3 and p1.

Figures of every run, without any text of the sessions: `runs.csv`, made by `export.py`. How the runs are made: `../README.md`; the ladder's
own set: `../LADDER-TEST.md`. The conversations stay on the machine and are not in the repository.
