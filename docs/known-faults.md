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

### An order reported but not marked as done blocks the next ones

- **Seen:** a ship reports without calling `complete_task`; the orders posted with `after` hers wait for ever. Seen in the
  ladder's trial runs, with the ladder on.
- **To fix:** when a ship reports while her order is still open, say so to the one who gave it.

### Merge does not see a branch named in an order

- **Seen:** work committed on a branch the flagship named herself is not found by the Merge button.
- **To fix:** let Merge find that branch, or forbid other names.

## Tried and dropped

### Crew rule: telling managers how many ships to engage, in which roles

Dropped by the Admiral on 24 December 2026. In 18 runs (three tasks, with and without the rule, three runs each) it did not
make the flagship split work, and no gain in speed or tokens showed. Not tested: large operations, or several ships already
engaged. The code stays on the branch `admiralty/op7-crew` (`a65b1df`); the figures are in
`tools/token-benchmark/results/CREW.md` on `admiralty/op4-crew-test` (`cb5de9f`). Neither is merged.
