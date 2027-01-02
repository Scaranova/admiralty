# Admiralty

Command a team of [Claude Code](https://claude.com/claude-code) agents from a chat that works like Discord.

Each agent is a **ship** of a WWII naval fleet with a role (flagship, battleship, escort, destroyer, carrier), a model
suited to that role and its own Claude Code session. Each task is an **operation**: a channel where you, the Admiral,
give orders and the ships plan, split the work, write code in their own git worktrees, review each other and report
back. Admiralty runs on your machine with your Claude Code login; nothing is sent anywhere else.

It is a single Rust binary: a daemon (HTTP + WebSocket) that drives one `claude` CLI process per ship and operation,
a web UI, and an optional desktop window.

## Features

**Chat**
- Operations (channels) and private direct lines with one ship.
- `@Name` reaches a ship (autocomplete, several at once); any other message goes to the operation's flagship.
- Markdown messages (tables, lists, code, quotes), `#operation` links. An unread channel has a white dot, or a red badge
  with the number of messages that call you.
- Messages that mention `@Admiral` are highlighted. Ships write `@Admiral` only when they speak to you or need you.
- Works on a phone: the lists slide in from ☰, the crew becomes a strip above the chat. In a background tab, the
  title counts unread channels and a notification arrives only when you are called (a question, a permission only
  you can decide, an explicit `@Admiral`). Browsers allow notifications on `localhost` or HTTPS only.
- Tool activity folds into one collapsible line per ship between two messages, even when several ships act in turn.
- A line above the input shows who is thinking, working or waiting for you, and the shells a ship left running, with
  their number and expected time left.
- Portraits per ship and state (not included, see [Art](#art)).

**Fleet work**
- Ships talk to each other through a fleet hub (an MCP server): messages, an order board with dependencies, file
  locks, operation brief, broadcasts, questions to the Admiral, creating and reading other operations.
  Only the flagship, the battleships, the escort leader and a ship you gave an operation to open another one, on this
  one's directory, below it, or in its fleet worktrees; for any other directory, and for a `.git` or `.claude`, you are
  asked each time.
- A ship ordered by another reports back automatically (one hop, no ping-pong).
- Ships may write to each other as much as they need. Every 25 messages without a finished order or a committed step,
  the ship that receives the last one is reminded to wrap up; at 75 you are notified. Nothing is blocked.
- Battleships and destroyers work in their own git worktree and branch; you merge them from the UI.
- `checkpoint`: after each committed step, an escort reviews the new diff while the author goes on.
- `request_review`: before a ship reports a really risky change done (security, permissions, migration or loss of data,
  concurrency), or when the order asks for it, her branch goes
  through four read-only review passes (security, correctness, load, project rules), each in a fresh Claude Code
  process, then a fifth pass tries to disprove every finding. A failed pass is reported as not covered, never as clean,
  and those commits stay to be reviewed. A checkpoint's commits do too, until the escort has answered.
  Other changes are not reviewed this way: the ship tests them, and says in her report that no full review ran.
- **Effort per order and per ship**: besides the model (effort light/standard/deep), an order or a message can carry
  `think` — how hard the assignee thinks (Claude Code's `--effort`: low, medium, high, xhigh, max). By default it
  follows the effort (light→low, standard→medium, deep→high). A ship tunes her own with `set_effort`; the flagship and
  the battleships tune the others', watching each ship's model and effort and the Admiral's plan usage in
  `fleet_status`. A running session switches with `/effort`, no restart. The stage card and the order board show it.
- **Live portraits**: the stage portraits are puppets. The picture is cut into strips that move on their own: the
  head sways, leans toward the cursor and nods, the chest breathes. Eyelids blink over the painting, the mouth moves
  while a message arrives, and a finished order or a proven fix makes her smile and blush. A state without its own
  picture gets drawn effects (zZ, thinking dots, sparks, a sweat drop). Eyes and mouth come from an optional
  `ui/portraits/<name>/rig.json` (see `ui/RIG.md`); without one, only the body moves.
  **Layered portraits**: `tools/portrait-kit/` holds the prompts to generate a ship's base picture and its edits (eyes
  half-closed, closed, smiling, looking aside or up; mouth half-open, open, smiling; worried or focused brows; blush)
  plus shared effect sprites, and `import.py`, which aligns each edit on the base and keeps only what changed as a
  layer. The page then blends those layers live: blinks, gaze following the cursor, speech, smiles, worry, focus.
- **Folders**: operations can be stored in folders that fold in the sidebar (click to unfold; drag an operation onto a
  folder, or use its folder button). The flagship and the battleships manage them: move, rename, merge or dissolve folders,
  rename, reopen, close or delete operations. A ship who opens an operation chooses the folder herself and
  names it in her report: the one you named, else the existing one that fits best. A folder for running work fits every new one.
- **Messages during a turn**: what reaches a busy ship waits for the end of her turn, then comes as one message
  asking her to handle each in order (a 📥 line says so). Start an order with `!` to break into her turn instead.
- **Aware of each other**: with your message, a ship who commands (a flagship, a battleship, the escort leader, the
  ship of a direct line) is told what the other operations are at (ships at work, shells left running), when that
  changed since she was last told, and she warns you before she starts something that would disturb it. A ship protects
  a benchmark or another delicate run with `declare_run` (what it is, what disturbs it, how long); every ship then
  knows, until `end_run` or the end of the operation, also across a restart. `/status` lists the declared runs. It is a
  warning, not a lock.
- **Questions that do not block**: a ship who needs a decision of yours says what she recommends and goes on with the
  rest. Without an answer in 15 to 30 minutes (the card shows the time) she decides it herself, by your earlier orders
  and what the operation is for, and reports what she did and how to undo it; a later answer overrides her. Dangerous
  decisions (lost data, rewritten history, a push, secrets, money, other people…) and plans wait for you for ever, and
  silence never grants a permission. What you write to her closes all her open questions, an answer on a card only that
  one; the time stands still during a pause. A wake-up she had not read when Admiralty stopped is sent again at the next
  start.
- **Pictures in the chat**: a PNG, JPEG, GIF, WebP or AVIF a ship sends with `send_file` shows in the chat; a click
  opens it full screen (Esc or a click beside it closes, ← → go through the channel's pictures, a click on a large
  one shows it at full size). The type is read from the file's bytes; SVG and anything else stay downloads. A ship can send up to 10
  files in one message (`paths`): pictures show as a gallery, the others as download boxes; all are copied or none.
- **Pins**: Pins in the header opens the channel's pinned messages, newest first; a click jumps to the message. Pin or unpin any message from its Pin button. Ships pin with `pin_message` (or `send_file` with
  `pin: true`) and read them back with `list_pins`, e.g. "at every big step, send a screenshot of the app and pin it".
- **Simple chat** (Simple in the header): the channel shows what you and the ships write, their files and their
  questions. The ships' actions, their permission requests and Admiralty's own lines are hidden. What needs you still shows: a
  request that waits for your answer, until it is answered, and a stop or a failure. Nothing is deleted: click again to see all.
- **Order board** (Orders): the operation's orders in Waiting / Open / Under way / Done columns, with their
  assignee, effort and dependencies. Reassign an order from its card; drop it on Done to close it.
- **A model per order, not per ship**: whoever posts an order gives an effort (`light` → Haiku, `standard` → Sonnet,
  `deep` → Opus, or the ship's own top model). The ship keeps her role and switches model for that order inside her
  session (`/model`), so her context stays. What other ships write to her while the order is open is worked on that model
  too, also after a compaction; your own messages, and orders without an effort, use her own. The card shows the model in use.
- **As many ships as the job has separate parts**: the ship in command gives all of a job to one ship when its parts
  read the same files, however long it is, and to several at once when they read different ones. She looks at it first only
  when it names several things or a whole area. A report that gives what you asked for, with its checks and their results,
  ends the job. What this rests on:
  [the crew test](tools/crew-test/RESULTS.md).
- **Shared knowledge** per repository: ships `recall` what the fleet already learned (where things are, how to build
  and test, traps) before exploring, and `remember` new facts with the files they rest on. A fact is shown as stale
  once one of those files changed. `/knowledge [query]` lists them.
- **Proven fixes**: `prove_fix` runs a test command in clean checkouts of two commits; a fix is proven when the test
  fails before it and passes with it. `/bug` requires the test committed alone first, then this proof.
- `send_file`: ask a ship for a file and it arrives in the chat with a download button.

**Permissions**
- Ships edit files in the fleet's worktrees of the operation's repository without asking.
- The same holds for the operation's output folder, `output/op<number>` next to the database: reports, scripts and
  results that do not belong in the repository. Admiralty names it, a ship cannot choose another. Its shell writes are
  asked for again while something in it leads out (a link, a hard link) or it holds more than 20,000 files; the request
  says which. It is kept when the operation is deleted.
- Shell commands are the ship's own decision, except those that look destructive or reach outside the work (deleting,
  killing, `git push` or history rewriting, system installs, secrets, other machines, writing elsewhere): these are
  asked for as below. `src/risk.rs` holds the lists. It reads the command's text, so it catches mistakes; it is not a
  sandbox, and a script can do anything you can.
- Claude Code permission requests appear in the chat with Allow / Always / Deny buttons.
- In an operation, a ship asks her supervisor first (escorts and destroyers their escort leader, the others the
  flagship), who answers in your place. While she is in the middle of a turn, a quick judge (a small model that can only
  grant what is plainly fine) reads the request at once, and leaves the rest to her. You can still decide first, and the request comes back to you after ten
  minutes without an answer. On a direct line, you decide.

**Control and cost**
- `/pause` stops every ship and every shell they started and saves where the work stands; `/resume` takes it up
  again, also after a reboot, with a recap of who resumes what (stopped mid-turn or not, shells to restart, messages
  delivered, questions still waiting). Messages sent meanwhile wait for the resume.
- Plan usage in the side panel (5-hour window and week). Click it for gauges: tokens per minute, tokens written,
  share of the 5-hour window left, and its pace ("holds until the reset" or "empty at 16:40").
- The machine at the foot of the side panel: processor, memory and processor temperature (Linux; yellow when high, red
  when very high). Read only while the page is seen.
- Order board (**Orders** in a channel's header): waiting, open, under way (from the moment its ship takes it up until it is
  done, also while she waits for a run or a review) and done.
- Operations plans, at the foot of the order board: each `/night-watch` opens its own, with the channel and time of the call.
  The ship who got it writes the main steps and updates them. A plan is drawn as a train line, one station a step: green up to
  a step that is done, with a white check, yellow into one in progress, with the ships working on it (those of its board orders under way); click a station to open its operation. The plans of
  the open channel come first. Plans are folded and closed one by one (a closed one can be opened again), and are kept across
  restarts; a phone shows one at a time. While the last one holds, only a step's report or the final report calls you: the
  rest stays in its channel, without badge, sound or notification. A plan that ends with a blocked step stays quiet until
  you write; closing the last plan ends its watch.
- Ships see the same plan usage, so you can tell the flagship to stay under a given share.
- Token economy: ships load only the fleet hub MCP server; each keeps one session per operation (prompt cache);
  long histories are compacted automatically; cheap models for cheap roles. Messages between ships are not limited: they
  and you are told when many go by without visible progress, and `ADMIRALTY_OP_BUDGET_USD` can stop them at a cost.
- Shells still running after a turn are tracked, including the ones a ship detached with `nohup` or `&` (Linux).

## Requirements

- Linux (the desktop window and the detached-shell tracking use Linux APIs; the daemon and web UI may build
  elsewhere but are only tested on Linux).
- [Claude Code](https://docs.claude.com/en/docs/claude-code) installed as `claude` and logged in.
- Rust (stable) to build; WebKitGTK for the desktop window (`webkit2gtk-4.1` on most distributions).
- git, for the ships' worktrees.

## Install and run

```sh
git clone https://github.com/Scaranova/admiralty.git
cd admiralty
cargo build --release

./target/release/admiralty           # daemon + desktop window
./target/release/admiralty serve     # daemon only: open http://127.0.0.1:7341
./target/release/admiralty window    # a window on a running daemon
```

To open it from other machines of your network, use `./lan.sh` (on Debian/Ubuntu it installs missing build libraries
with `sudo apt-get`, then builds, listens on all interfaces and
prints the address). **There is no login**: anyone who can reach the port commands the ships, and the ships act on
your machine with your rights. Only do this on a network you trust.

Type your first order on the home page: an operation is created and the flagship takes command.

## Versions

The program shows its version and the commit it was built from at the foot of the left sidebar and in `/status` (a `+`
after the commit: the tree had uncommitted changes). To raise the version, change `version` in `Cargo.toml` and build.
Before 1.2.1 the program showed none: these names stand for commits.

- **1.0.0** (`5832396`, tag `before-1.2.0`): the chat, the fleet and its order board, reviews, permissions judged by risk.
- **1.1.0** (`a2e0c45`): tokens, cost and time of every turn in the database, a stricter risk rule, fixes to permission
  requests and step reviews, and five cost switches, off by default. Measured with the five on: the six benchmark cases
  cost $2.97, against $3.83 for `3e5c143` (a little older than 1.0.0) and $4.04 for plain Claude Code (sums of medians of
  three runs). It was not faster than `3e5c143` (590 s against 531 s), and most of the gain comes from the five-minute cache.
- **1.2.0**: the isometric office at `/office/`, gauges that move continuously, ships aware of the
  other operations, questions that no longer block, `/night-watch` with its operations plan, a fix for ships stuck after
  `/compact`, and four more cost switches. Measured against 1.1.0 with five switches on (both on Opus 5.6, medium effort,
  three runs per case): equal quality, and the six cases cost $2.77 against $2.94 (sums of medians). The one clear gain is
  the long conversation, $0.891 against $1.073, and faster; the switches were chosen after seeing that case, so this is not
  independent proof. Slightly worse: the bug fix takes about 1 s longer, the permission probe costs $0.159 against $0.136.
  Against plain Claude Code ($4.04 above) that is about 31 % less. This comparison is indirect: the two were measured hours
  apart on slightly different setups, on which 1.1.0 cost $2.97 and $2.94. About half of the saving is the cheaper cache.
- **1.2.0 with flexible effort** (included, not enabled: no benefit proven; older notes called it 1.3.0): effort and models that move. An order of the board starts at most one model
  below the one its effort allows, and climbs to it when the ship says she is stuck or a second full review still has findings.
  In its trial of 12 runs, the feature job was finished in 0 of 3 runs with it on, against 3 of 3 with it off.

- **1.2.1**:
  - a new look for the chat and the office: night navy and brass, signal flags, line icons (colours and sizes in `ui/theme.css`);
  - in the message box, `#` lists the operations and makes their names links, and each channel keeps its own draft, marked ✎ in the list;
  - an operations plan for each `/night-watch`, drawn as a train line under the orders, with the ships on each step in progress: a new call no longer replaces the one before;
  - the order board shows what is under way also between a ship's turns, and follows restarts and reconnections;
  - full reviews in proportion: when the order asks, when the change is large or risky, or in doubt;
  - in the office, a "Back to chat" button, and every ship always in sight: idle ones stroll about;
  - a ship in command who only manages (she gives out all work, so your next message does not wait) and calls as many ships as
    the job has separate parts; an output folder for each operation; a report that says when its order is still open;
  - `/remember` and `/forget` for the shared knowledge, and ships who can no longer delete another repository's facts;
  - the version shown.
- **1.3.0**:
  - the ship in command does a job herself when one ship is enough. She gives out only work that splits into independent parts,
    long jobs, jobs that need a full review, and work you want done while you go on talking to her;
  - long work that does not split and whose result can be checked goes to one ship on Sonnet, not to Opus;
  - a ship on Sonnet for whom nobody chose an effort works at low; when she judges another's work, at medium;
  - in your own folder she leaves your uncommitted changes alone, and commits only when you ask;
  - full reviews only when you ask or the change is really risky: security, permissions, migration or loss of data, concurrency;
  - a ship's command that waits for input ends at once instead of after two minutes;
  - every fleet tool counts only from the ship it names; opening an operation is for the ships that command, and on another
    directory you are asked;
  - an order for a ship that does not exist, or that waits for an order that does not exist, is refused;
  - a ship who opens an operation chooses its folder herself instead of asking you, and makes no new one while one fits;
  - what a ship writes after a review reaches whoever gave her the order, also when the order was closed before the review came back;
  - commits count as reviewed only once the escort has answered; `lan.sh` no longer claims that the firewall is on.
- **1.3.1**:
  - the flagship reviews her own risky requests instead of sending them to you: each is held once, with the reason, and runs
    only if she sends exactly the same call again;
  - long channels open at once: only the latest messages are drawn, older ones appear as you scroll up. The browser's own
    search (Ctrl+F) finds only what is drawn.
- **1.3.2**:
  - lighter on the machine: the page moves in small steps, and only while a ship is at work, instead of redrawing at every
    screen refresh;
  - a ship an hour on standby has her process closed, and resumes her session at the next message (`ADMIRALTY_REST_S`);
  - test builds take about 40 % less disk;
  - a ship's permission request no longer waits for a busy flagship: a quick judge answers the clear ones;
  - an answered request shows a green check or a red cross, and the ship list scrolls again;
  - the supervision: a ship whose turn broke off (network, limit, crash, restart of Admiralty) takes it up again by herself, a
    silent one is started again, and one that circles or idles on an open order is reported (`ADMIRALTY_LOOKOUT_S`);
  - the Simple button, in place of Threads, simplifies the chat to what is written: no ship actions and no permission requests.

Flexible effort is off by default and needs no other build: turn it on at the start.

```sh
ADMIRALTY_LADDER=1 ./lan.sh     # or in front of ./target/release/admiralty
```

`./lan.sh` turns on the quick judge of permission requests and five cost switches, the ones 1.2.0 is benchmarked with; `=0` turns one off (`ADMIRALTY_CACHE_5M=0 ./lan.sh`).
Started directly, `./target/release/admiralty` has every switch off unless you set it.
The five were measured together: no gain is proven for any single one. No run had a real pause, so
`ADMIRALTY_COMPACT_AT_EXPIRY` and the five-minute cache are untested there. If anything looks odd, turn off
`ADMIRALTY_COMPACT_AT_EXPIRY` first.
Every switch is described in [docs/efficiency-switches.md](docs/efficiency-switches.md).
Cost and time per case, with the limits of the measurement: [the benchmark report](tools/token-benchmark/results/REPORT.md).
Open faults, and what was tried and dropped: [docs/known-faults.md](docs/known-faults.md).

## Commands

Type `/` in the chat. Direct commands are answered by the daemon and wake no ship (but `/status` in an operation also asks its flagship):

| Command | What it does |
|---|---|
| `/help [command]` | the list, or the full text of one command |
| `/status [all]` | in an operation: a recap of it at once, then its flagship says how it is going; `all`, or on a direct line: who is doing what, in every operation, and the plan usage |
| `/orders` | the order board of this channel |
| `/knowledge [query]` | what the ships learned about this channel's repository |
| `/remember [--all] <fact>` | add a fact of your own for this channel's repository, `--all` for every one (yours alone) |
| `/forget <id>` | delete any fact of the shared knowledge and show its text (yours alone) |
| `/recall <@Ship … \| all>` | stop ships of this channel; they resume on their next order |
| `/close [#operation … \| all]` | close operations |
| `/pause`, `/resume` | stop the whole fleet and save where it stands; take it up again |
| `/clear` | forget this conversation: messages, orders and the ships' context |
| `/compact` | summarise the ships' context; the thread stays |

Standing orders are markdown files (`commands/`):

| Command | What it does |
|---|---|
| `/sortie <task>` | plan, develop, test, review, report; nothing is merged without you |
| `/plan <task>` | the flagship submits a plan; the fleet tools are locked until you answer |
| `/bug <symptom>` | reproduce, find the cause, failing test, fix, review |
| `/recon <question>` | a side question to a read-only Haiku process; nobody is interrupted |
| `/council <question>` | two carriers answer separately, the flagship confronts them |
| `/debrief` | done, decided, left open; stored as the operation's brief |
| `/night-watch [what]` | the ships work on to the end without you: they decide themselves, wait out the usage limits, report once; the plan shows under the channel's orders |

Add your own in `~/.config/admiralty/commands/<name>.md` (or `ADMIRALTY_COMMANDS`); the same name replaces a
built-in one. Header fields: `description`, `usage` (starts with `<` when an argument is required), `to` (flagship, a
ship or a role), `opens: operation`, `hold: fleet`, `mode: recon | council`. The body may use `$ARGUMENTS` and `$CHAT`
(the channel's last messages). `/help plan` shows a complete example.

### Shared knowledge by hand

`/remember` and `/forget` let you write the knowledge the ships share, for example to plant a harmless canary and see
which ships obey it. Your facts show the author `Admiral (manual)`, and `--all` makes a general one (repository `*`)
that `recall` and `/knowledge` return everywhere. A fact holds at most 2,000 characters. Ships save facts for their
current repository only, and cannot delete general facts or those of another repository. A fact is data: it grants no
permission and approves no plan. `recall` returns at most 8 facts that share a word with the ship's query, so a ship
sees a fact only when what she looks up matches it.

**What this does not protect.** Admiralty has no login. The daemon refuses these two commands when the request comes from
a process a ship started (it reads in `/proc` who holds the other end of the connection), also a script written first
and run later from her shell, or a git hook she wrote and the daemon's own git runs: of all that the daemon starts, only
its window is yours. Every call to the ships' own tools is checked the same way, so that a script cannot make it in
another ship's name, for example to grant a permission she asked for herself. A ship that sets out to get round it can:
- start a process that is detached from hers and stripped of her mark (`env -u ADMIRALTY_CREW setsid -f …`) or with
  another ship's mark written over it, or have one started by the system (`systemd-run`, `at`, cron). Such a process can
  use your commands, or the ships' tools in another ship's name;
- write the database file directly, author included: the file belongs to the same user. A script that does so is not
  seen by the permission check;
- drive a browser of yours that is already open, or act from another machine or another user's account. When the daemon
  listens beyond loopback, a container with its own network counts as another machine.

So `Admiral (manual)` tells your facts from the ships' in ordinary work; it is not proof against a hostile ship. The same
holds for the rest of the page's API (orders in your name, permission answers), which has no such check. Closing this
needs a login for the page. Where there is no `/proc` (macOS), nothing is refused at all.

A ship can delete a fact you saved without `--all` when it belongs to her repository: for one that must stay, such as a
canary, use `--all`. From another program of yours these two commands, and `/status`, are refused when it was started by a ship or by the
daemon (for example a browser a ship opened), or when it cannot be told apart (an SSH tunnel).

## The fleet

| Ship | Class | Role | Model |
|---|---|---|---|
| Nagato | Battleship | flagship: plans, assigns, reports | opus |
| Yamato | Battleship | main force | opus |
| Musashi, Mutsu | Battleship | main force | sonnet |
| Atago | Heavy cruiser | escort leader: directs cruisers and destroyers, runs tests | sonnet |
| Yahagi | Light cruiser | escort: reviews | sonnet |
| Yukikaze, Shimakaze | Destroyer | scouting, errands | haiku |
| Akagi, Zuikaku, Shinano | Aircraft carrier | deep reasoning | claude-fable-5-2 |

The roster and models are seeded into the database on first start (`src/db.rs`); change a model there or in the
`ships` table if your plan does not include it.

## Configuration

| Variable | Default | Meaning |
|---|---|---|
| `ADMIRALTY_ADDR` | `127.0.0.1:7341` | where the daemon listens |
| `ADMIRALTY_WORKDIR` | `$HOME` | default working directory of new operations |
| `ADMIRALTY_DB` | `~/.local/share/admiralty/admiralty.db` | the database; sent files are kept in `files/` beside it |
| `ADMIRALTY_UI` | `ui/` of the source tree it was built from | where the web UI is served from; set it if you move the binary |
| `ADMIRALTY_COMMANDS` | `~/.config/admiralty/commands` | your own commands |
| `ADMIRALTY_COMPACT_TOKENS` | `40000` | history growth that triggers a ship's automatic compaction |
| `ADMIRALTY_OP_BUDGET_USD` | none | stops ship-to-ship traffic in an operation beyond this API-equivalent cost |
| `ADMIRALTY_TTS` | none | a command that speaks notifications aloud (e.g. `spd-say`) |

A desktop hotkey can open the window, e.g. on Hyprland: `bind = SUPER, A, exec, /path/to/admiralty window`.

## Security

- **No login.** Whoever can reach the port commands the ships, and the ships act with your rights. The default
  address is loopback only; `./lan.sh` opens it to your network.
- **Other web pages are refused**: requests must name this machine (localhost, an IP address or its hostname, which
  stops DNS rebinding), must come from Admiralty's own page when they carry an `Origin`, and POSTs must be JSON, so
  a site you visit cannot drive the daemon or read its WebSocket.
- **The fleet hub is keyed**: `/api/hub/*` requires a secret generated at each start and passed to the ships' hub
  processes through their environment.
- **The flagship reviews her own requests**, so none of them waits for you. What `src/risk.rs` objects to is held once,
  with the reason; it runs only if she sends exactly the same call again. Both steps stand in the chat. This makes her
  look twice, it does not stop her: content she reads (a web page, a file) can steer her like any agent.
- **"Always" is not a blank cheque**: it grants that tool for the rest of the operation, except what `src/risk.rs`
  objects to, which is asked for each time. For `Bash` it therefore changes nothing: harmless commands are free anyway.
  File tools are judged by the same rule as a shell command on the same file (secrets, settings, writing elsewhere).
- A ship on standby for an hour has her `claude` process closed to free its memory (she is shown docked), and her next
  message resumes her session; `ADMIRALTY_REST_S` sets the delay in seconds, `0` turns this off.
- **The supervision** (`src/lookout.rs`, `src/supervision.rs`) looks at every ship each half minute, so that none stands still
  unnoticed. It costs no tokens while all is well. The delays:
  - a turn broken off by the network, the server or a usage limit, or because her process died, is taken up again by itself
    with its orders, once the server answers (for a limit: a try every half hour). So is a ship on standby whose process died
    with the command or timer that was to wake her. Any other error is told to the flagship, and after 30 minutes to the Admiral;
  - what is under way is written to the database every two seconds: after a stop, crash or restart of Admiralty itself, without
    `/pause`, the ships take up their work again. After six attempts without a finished turn they stop, and the flagship is told;
  - a ship at work whose process shows nothing for 15 minutes is reported to the flagship. After 30 minutes she is started again
    with her orders (after an hour if a command of hers still runs), the flagship too; the Admiral is called when it keeps happening;
  - a ship who repeats the same few actions (12 in a row, 3 different at most) is reported, and so is a turn that lasts an hour,
    then two, four…;
  - an open order whose ship is on standby for 30 minutes with nothing running (2 hours with a command in the background) is
    reported to the flagship, and to the Admiral if it has still not moved after as long again. A ship is asked to look at a
    command in the background that runs for more than 2¼ hours;
  - a state that contradicts the facts for 3 minutes ("at work" without a turn or a process, a message that nothing hands over)
    is put right, and a line in the chat says so;
  - the supervision itself is watched: should it die or hang, it is started again;
  - ⚠ on the ship's card, `fleet_status`, `list_operations` and `/status` name the trouble; `/status all` says when it last looked.

  `ADMIRALTY_LOOKOUT_S` sets the 15 minutes in seconds, the other delays follow; `0` turns all of this off. Nothing watches a
  machine that is off, or an Admiralty that nobody starts again.
- `/pause` stops every process carrying the `ADMIRALTY_CREW` mark, that is everything a ship started, including a
  long-lived server or `tmux` she may have launched.
- Sent files are copies kept beside the database until the operation is cleared or deleted.
- `send_file` refuses secrets (by name, and private keys by content), hidden files, Admiralty's own data, and whatever
  lies outside the operation's folder, the fleet's worktrees, the output folder and `/tmp`, links followed. It does not
  look inside archives, and does not recognise a copy: a ship who copies the database, or another operation's file, into
  one of these folders under another name can send it.

## How it works

- `src/agent.rs` starts one `claude -p --input-format stream-json --output-format stream-json` process per ship and
  operation, with the fleet rules appended to the system prompt and `--permission-prompt-tool` pointing at the hub.
  Text becomes chat messages, tool calls become activity lines, events drive the ship's state.
- `src/hub.rs` is the fleet hub: a stdio MCP server (`admiralty mcp <ship> <op>`) that forwards each tool call to
  the daemon; `src/fleet.rs` executes them.
- `src/context.rs` gives a ship joining an operation the situation (brief, open orders, who does what, last
  messages) instead of the whole history.
- `src/elsewhere.rs` adds what is new in the other operations, and keeps the declared runs.
- `src/review.rs` runs the review passes, `src/pause.rs` the pause, `src/shells.rs` finds running shells,
  `src/tokens.rs` counts tokens and `src/files.rs` handles sent files.
- State lives in SQLite; the UI is a single `ui/index.html` served from disk.

## Art

Portraits and class icons are not part of this repository. Put your own images in:
- `ui/portraits/<ship>/<state>.png` (states: `standby`, `docked`, `thinking`, `working`, `waiting`, `error`) and
  `ui/portraits/<ship>/default.png`;
- `ui/icons/classes/{destroyer,cruiser,battleship,aircarrier}.png`.

Without them, ships are shown as coloured silhouettes. If you use World of Warships class icons, keep it personal
and non-commercial; the UI then shows Wargaming's notice.

## Licence

[MIT](LICENSE)
