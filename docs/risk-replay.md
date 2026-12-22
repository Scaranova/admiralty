# Past permission requests against `risk.rs`

`src/risk.rs` lets a ship run a shell command without asking unless its text looks destructive or reaches outside
the work. This replays the Bash requests the fleet really made through it, to see what would still ask.

    python3 -I tools/risk-replay/extract.py                    # commands into tools/risk-replay/out/ (gitignored)
    cargo test replay -- --ignored --nocapture                 # counts by reason

The database is opened read-only and keeps only the beginning of a command; the whole one comes from the asking
ship's own transcript. Only counts are kept in the repository.

## The rule as the Admiral wrote it (2026-12-22, 389 requests: 291 Bash, 98 other tools)

All 291 commands were found whole. **260 (89 %) run without asking, 31 still ask:**

| | |
|---|---|
| `git merge` | 10 |
| `rm` | 8 |
| `claude` | 4 |
| writes outside the work | 3 |
| `npm -g`, `.env`, `.claude/settings`, `os.unlink`, `rmtree`, `urlopen` | 1 each |

7 of the 260 had been refused then, each time only because the request reached the supervisor cut off at 1,500
characters: none for what it did.

**Let through, and should have asked** (none did harm): `fuser -k` on a port (1), `git checkout <file>`, which drops
uncommitted work (2), a file written after `cd` into a folder outside the work (1). The replay cannot show what no
ship has tried yet; reading the rule found more, listed with the fix.
