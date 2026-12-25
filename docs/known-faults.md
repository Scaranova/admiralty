# Known faults and settled questions

For whoever works on Admiralty next. Remove an entry in the commit that fixes it.

## Open faults

### The flagship's own reviews are refused

- **Seen:** `request_review` answers "no commit of yours to review", and `checkpoint` "nothing new committed since the last
  review", to a ship who commits on a branch in the operation's own directory. In the crew measurement of 24 December 2026,
  all five `request_review` calls were refused this way. Ships in their own worktree are not affected.
- **Cause:** `change()` in `src/review.rs` takes the `HEAD` of the operation's directory (`o.workdir`) as the main line. When
  she works in that directory, her `HEAD` is compared with itself and the range is empty.
- **To fix:** find the main line another way when `dir` is the operation's directory, for example the default branch. Decide
  what to do when she commits directly on that branch. Add a test in `tools/fleet-test/`.
- **Status:** postponed by the Admiral on 24 December 2026. Expect more reviews, so more cost, once it works.

### The benchmark tool does not notice dropped connections

- **Seen:** in the plain run of case L2 (`1224-164154-L2-plain`, 24 December 2026) the network failed from 16:42 to 16:46.
  Claude Code tried again 13 times (ECONNRESET, EAI_AGAIN), but the record says `api_errors: 0` and the run counts as valid.
  Its time is worthless, and a call that was cut but billed is in the cost.
- **Cause:** `tools/token-benchmark` counts the errors that reach its collector. The repeated attempts stand only in the
  session's transcript, as system lines with `"subtype":"api_error"`.
- **To fix:** count those lines after each run, store the number, and leave such a run's time out of the medians.
- **Until then:** search the transcripts for `"subtype":"api_error"` before you quote a time.

### A review in progress is lost when the program ends without a pause

- **Seen:** by reading the code, 26 December 2026. When Admiralty is stopped or dies without `/pause`, the escort's turn, the
  step reviews still out and who is owed the report are gone, and nobody is woken. The commits are reviewed again with the
  next step, but the author who waits for the answer goes on waiting. A `/pause` keeps all of it.
- **To fix:** keep the reviews still out in the database, and tell their authors at the start that they are to be asked again.

### What a ship concludes from another ship's answer reaches nobody

- **Seen:** by reading the code, 26 December 2026. A ship on an order asks another ship something with `send_message` and ends her turn.
  The answer comes back as a "Report:", which owes no report, so what she writes after it is not forwarded to whoever gave
  her the order. For the answers to reviews this is repaired (`owed` in `src/review.rs`).
- **To fix:** remember who gave the work with such a question too, without waking the giver for each exchange.
- **Until then:** she writes to the giver with `send_message`, or closes the order with a note.

### Merge does not see a branch named in an order

- **Seen:** work committed on a branch the flagship named herself is not found by the Merge button.
- **To fix:** let Merge find that branch, or forbid other names.

## Tried and dropped

### Crew rule: telling managers how many ships to engage, in which roles

Dropped by the Admiral on 24 December 2026. In 18 runs (three tasks, with and without the rule, three runs each) it did not
make the flagship split work, and no gain in speed or tokens showed. Not tested: large operations, or several ships already
engaged. The code stays on the branch `admiralty/op7-crew` (`a65b1df`); the figures are in
`tools/token-benchmark/results/CREW.md` on `admiralty/op4-crew-test` (`cb5de9f`). Neither is merged.

Another rule replaced it the same day: one ship when the parts of a job read the same files, several at once when they read
different ones. How it came about, and what was measured: [tools/crew-test/RESULTS.md](../tools/crew-test/RESULTS.md).
