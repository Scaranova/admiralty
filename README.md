# Admiralty — Combined Fleet

Command a fleet of Claude Code agents from a Discord-like chat. Each agent is a ship girl named after a real
Imperial Japanese Navy ship, in the role that ship held; each task is an operation (a channel).

## How it works
- Every ship runs a real `claude` CLI process (stream-json) with your login, tools, MCP servers, skills, memory.
- First order in a new operation: the flagship (Nagato) takes command; a cheap Haiku call names the channel.
- `@Name` (autocomplete, several allowed) reaches those ships; anything else goes to the flagship.
- Direct line: private conversation with one ship.
- Hub MCP tools for the ships: send_message, fleet_status, task board, file locks, ask_admiral, checkpoint.
- A ship ordered by another reports back automatically (one hop, no ping-pong).
- checkpoint: after a committed step, an escort reviews only the new diff.
- request_review: before a ship reports her work done, her whole branch goes through four passes (security, correctness,
  load, project rules), each in a fresh Claude Code process that only has reading tools, then a fifth one that tries to
  prove every finding wrong. The author receives what survives, and what was dismissed with the code that disproves it.
  A pass that fails is reported as not covered, never as clean. The passes load the repository's CLAUDE.md and any
  installed skill holding its rules. All of it is in `src/review.rs`.
- Permission requests appear in the chat with ✅/❌ and as desktop notifications.
- Battleships and destroyers work in their own git worktree (~/.local/share/admiralty/worktrees); ⤵ merges.
- ⏹ recalls a ship to port (stops her; she resumes on the next order).
- Badges: class icon, naval rank (rises with completed orders), flagship chrysanthemum.

## Workflow
- Unread channels and direct lines show a white dot; `#operation` names in messages are links.
- Operation brief (set_brief): objective and decisions.
- Context (`src/context.rs`): a ship joining an operation, a `/recon` scout and the council receive the situation (brief, or your
  first order when there is none; open orders; who is at work and on what; last actions and messages). A ship already there
  receives what was said since her last message (8 messages of 300 characters at most).
- Dependent orders: post_task with `after` waits and is handed over automatically when its prerequisites are done.
- reassign_task, broadcast (all ships or one role), recall_ship, close/delete_operation: command tools reserved
  to the flagship and battleships.
- fleet_status shows each ship's state, current action and last message without waking her.
- Operations: create, list, read and post across operations.
- Shells still running after a ship's turn are shown above the input and on her card, in `/status` and in fleet_status: those she
  started with run_in_background, and those she detached herself (nohup, &), found by the `ADMIRALTY_CREW` variable they inherit (Linux).
- Actions fold into one line per ship between two messages, even when several ships act in turn.
- send_file: ask a ship for a file and it arrives in the chat with a download button. A copy is kept in `files/` beside the
  database until the operation is cleared or deleted.
- Plan usage (click it to unfold the gauges): tokens per minute, tokens written, share of the 5-hour window left, its pace, and
  the last hour by ship. Counted in memory since the daemon started; the plan figures cover the whole account.
- Permissions: Allow, Always (this tool, this ship, this channel), Deny.

## Commands
Type `/` in the chat. Direct commands are answered by the daemon, wake no ship and cost nothing:
`/help`, `/status`, `/pause`, `/resume`, `/orders`, `/recall`, `/close`, `/clear`, `/compact` (this one costs each ship a summary).

`/pause` stops every ship and every shell they started, in all operations, and saves who was doing what on whose order,
unanswered questions, file locks and the shells cut short. The PC can then be restarted. `/resume` wakes the ships that were at work,
each in her own conversation, and tells her what was lost; those on standby are not woken. Messages sent meanwhile wait for
`/resume`. Files are not copied: work in /tmp is lost if a restart empties it.

Standing orders are markdown files (`commands/` for the built-in ones):
- `/sortie <task>`: plan, develop, test, review, report; nothing is merged without you.
- `/plan <task>`: the flagship submits a plan; the fleet tools are locked until you answer.
- `/bug <symptom>`: reproduce, cause, failing test, fix, review.
- `/recon <question>`: a side question to a read-only Haiku process; nobody is interrupted, no ship's context grows.
- `/council <question>`: two carriers answer separately, the flagship confronts them.
- `/debrief`: done, decided, left open; stored as the operation's brief.

Yours go in `~/.config/admiralty/commands/<name>.md` (or `ADMIRALTY_COMMANDS`); the same name replaces a built-in one.
Header: `description`, `usage` (starts with `<` when an argument is required), `to` (flagship, a ship or a role; normal
routing when absent), `opens: operation` (from a direct line or the home page, start a new operation), `hold: fleet` (lock
the fleet tools until the Admiral answers), `mode: recon | council`. The body may use `$ARGUMENTS` and `$CHAT` (the
channel's last messages). `/help plan` shows a whole file.

## Fleet
| Ship | Class | Role | Model |
|---|---|---|---|
| Nagato | Battleship | flagship | opus |
| Yamato | Battleship | main force | opus |
| Musashi, Mutsu | Battleship | main force | sonnet |
| Atago | Heavy cruiser | escort leader: directs cruisers and destroyers, tests | sonnet |
| Yahagi | Light cruiser | escort: review | sonnet |
| Yukikaze, Shimakaze | Destroyer | scouting, errands | haiku |
| Akagi, Zuikaku, Shinano | Aircraft carrier | deep reasoning | fable |

## Token economy
Automatic, nothing to change in how you chat:
- Ships load only the fleet hub MCP server (`--strict-mcp-config`): a ship starts at ~28k tokens of context
  instead of ~60k with every connector of the machine.
- Auto-compaction: once a ship's history has grown by `ADMIRALTY_COMPACT_TOKENS` (default 40000) since her start,
  she is compacted between two turns (one quiet line in the chat); she keeps the thread.
Ships start only when addressed; each keeps one session (prompt cache) per operation; only targeted messages
wake a ship; tool activity is shown to you but never fed back to anyone; reviews read the delta only (≤400 lines);
reports are forwarded once; ship-to-ship traffic is capped at 40 messages per Admiral order, and
`ADMIRALTY_OP_BUDGET_USD` caps an operation's spend. Cheap models for cheap roles.

## Run
    mise use rust && cargo build --release
    ./target/release/admiralty           # daemon + desktop window
    ./target/release/admiralty serve     # daemon only, http://127.0.0.1:7341
    ./target/release/admiralty window    # window on a running daemon

From other machines of the network: `./lan.sh` (no login: trusted networks only).

Hyprland hotkey: `bind = SUPER, A, exec, /path/to/admiralty window`.
Env: `ADMIRALTY_WORKDIR`, `ADMIRALTY_DB` (default ~/.local/share/admiralty/admiralty.db), `ADMIRALTY_ADDR`,
`ADMIRALTY_UI`, `ADMIRALTY_TTS` (a command that speaks its argument, e.g. `spd-say`), `ADMIRALTY_OP_BUDGET_USD`.

## Art (not in git)
- Portraits: `ui/portraits/<ship>/<state>.png` (states: standby, docked, thinking, working, waiting, error) and `default.png`.
- Class icons: `ui/icons/classes/{destroyer,cruiser,battleship,aircarrier}.png`. If you use World of Warships icons,
  keep it personal and non-commercial; the UI then shows: "This work is unofficial and is not endorsed by Wargaming."
