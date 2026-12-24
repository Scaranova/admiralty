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

## After the fix

**255 (88 %) run without asking, 36 still ask:** `git merge` 10, `rm` 8, writes outside the work 5, `claude` 4,
`git checkout <file>` 2, and one each of `fuser -k`, `npm -g`, `.env`, `.claude/settings`, `os.unlink`, `rmtree`,
`urlopen`. The 5 more are those named above plus one more write outside.

Now asked for as well, each with a test in `src/risk.rs`:

- **A ship approving herself or speaking as the Admiral:** running `admiralty mcp` (it inherits the hub key), reading
  `/proc/*/environ`, opening the live database for writing (the `approvals` table grants a tool for good), posting to
  the live daemon by any other way than `curl`, starting a second `admiralty serve` on the live database.
- **Programs named in git settings:** every `git -c` asks, except a short list of harmless settings; the same for the
  variables that name a program (`GIT_EDITOR`, `GIT_SSH_COMMAND`, `GIT_PAGER`…), unless the value is `true` or `cat`.
  `at` asks where it is the command. The replay figures did not move.
- **Arguments behind a quoted one**, which the rule did not see: `git -C "$dir" push`, `curl -H "…" -d …`,
  `find "$dir" -delete`. Grouped options too: `curl -sXPOST`.
- **A wrapper's option with a value:** `xargs -I % rm %`, `timeout -s KILL 5 rm x`.
- **Unseen code from the network:** `bash <(curl …)`, `bash -c "$(curl …)"`, `curl … | python3`.
- **Writes after a `cd` outside**, and by `curl -o`, `wget -O`, `tar -C`, `unzip -d`.
- **git:** `checkout <file>`, `pull`, `-c alias.…`; a merge counts as one between worktrees only when it runs in one.
- `fuser -k`, `pip install`, `systemd-run`, `loginctl`, `chattr`, `setfacl`.

**Still not seen**, by design of a text rule: what a script or a test does once started, a target held in a variable
(`cp a "$D/b"`), a program name put together from pieces, a Python `open()` for writing outside the work.

## The operation's output folder (2026-12-24)

Four ships on one large study asked 94 times: 35 shell commands, 57 file writes and edits, 2 reads. They had made a folder
of their own beside the database. All 57 writes and edits went there. Their 184 shell commands, replayed as if that folder
had been the operation's output folder: **20 ask instead of 35**, and none of the 57 edits.

A shell command that writes only there still asks when it could put a link there and then write through it (`ln`, `cp -s`,
an archive or a recursive copy with more commands after it), and when the folder already holds something that leads out.
None of the 184 commands asked for that reason. **Not seen**, as everywhere: a link made by a script the command starts.
