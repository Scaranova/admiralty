# Admiralty — Rengō Kantai 連合艦隊

Command a fleet of Claude Code agents from a Discord-like chat. Each agent is a ship girl named after a real
Imperial Japanese Navy ship, in the role that ship held; each task is a sakusen (operation, a channel).

## How it works
- Every ship runs a real `claude` CLI process (stream-json) with your login, tools, MCP servers, skills, memory.
- First meirei in a new sakusen: the kikan (flagship, Nagato) takes command; a cheap Haiku call names the channel.
- `@Name` (autocomplete, several allowed) reaches those ships; anything else goes to the flagship.
- Liaison directe: private conversation with one ship.
- Hub MCP tools for the ships: send_message, fleet_status, task board, file locks, ask_admiral, checkpoint.
- A ship ordered by another reports back automatically (one hop, no ping-pong).
- checkpoint: after a committed step, an escort reviews only the new diff.
- Permission requests appear in the chat with ✅/❌ and as desktop notifications.
- Battleships and destroyers work in their own git worktree (~/.local/share/admiralty/worktrees); ⤵ merges.
- ⏹ recalls a ship to port (stops her; she resumes on the next order).
- Badges: class pictogram, IJN rank (rises with completed orders), kikan 旗艦. Cost per ship and per sakusen.

## Fleet
| Ship | Class | Role | Model |
|---|---|---|---|
| Nagato | Senkan 戦艦 | kikan (flagship) | opus |
| Yamato | Senkan | main force | opus |
| Musashi, Mutsu | Senkan | main force | sonnet |
| Takao | Jūjun 重巡 | escort: review | sonnet |
| Yahagi | Keijun 軽巡 | escort: tests | sonnet |
| Yukikaze, Shimakaze | Kuchikukan 駆逐艦 | scouting, errands | haiku |
| Akagi, Zuikaku | Kūbo 空母 | deep reasoning | fable |

## Token economy
Ships start only when addressed; each keeps one session (prompt cache) per sakusen; only targeted messages
reach a ship; tool activity is shown to you but never fed back to anyone; reviews read the delta only (≤400 lines);
reports are forwarded once; ship-to-ship traffic is capped at 40 messages per Teitoku order, and
`ADMIRALTY_OP_BUDGET_USD` caps a sakusen's spend. Cheap models for cheap roles.

## Run
    mise use rust && cargo build --release
    ./target/release/admiralty           # daemon + desktop window
    ./target/release/admiralty serve     # daemon only, http://127.0.0.1:7341
    ./target/release/admiralty window    # window on a running daemon

Hyprland hotkey: `bind = SUPER, A, exec, /path/to/admiralty window`.
Env: `ADMIRALTY_WORKDIR`, `ADMIRALTY_DB` (default ~/.local/share/admiralty/admiralty.db), `ADMIRALTY_ADDR`,
`ADMIRALTY_UI`, `ADMIRALTY_TTS` (a command that speaks its argument, e.g. `spd-say`), `ADMIRALTY_OP_BUDGET_USD`.

## Art (not in git)
- Portraits: `ui/portraits/<ship>/<state>.png` (states: standby, docked, thinking, working, waiting, error) and `default.png`.
- Class icons: `ui/icons/classes/{destroyer,cruiser,battleship,aircarrier}.png`. If you use World of Warships icons,
  keep it personal and non-commercial; the UI then shows: "This work is unofficial and is not endorsed by Wargaming."
