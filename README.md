# Admiralty

Command a fleet of Claude Code agents from a chat. Each agent is an original ship girl; each task is an operation (channel).

- Every ship runs a real `claude` CLI process (stream-json), with your login, tools, MCP servers, skills and memory.
- First order in a new operation: the flagship takes command, a cheap call names the channel.
- `@Name` in a message sends it to that ship, which joins the operation; anything else goes to the flagship.
- Private messages: one-to-one with a ship.
- The stage at the top shows each ship's state (standby, thinking, in action, docked); tool calls show as short activity lines, never raw JSON.
- Sessions are kept in SQLite and resumed after a restart.

## Run

    cargo run            # http://127.0.0.1:7341

Env: `ADMIRALTY_WORKDIR` (default `$HOME`), `ADMIRALTY_DB` (default `admiralty.db`), `ADMIRALTY_ADDR`, `ADMIRALTY_UI`.

## Next

1. Hub MCP server: ships message each other, recruit escorts, task board, file locks.
2. Permission requests in the chat (`--permission-prompt-tool`).
3. Worktree per ship, merge with review.
4. Tauri shell, desktop notifications, global hotkey.
5. Portraits per state (static, then Live2D), voices.
