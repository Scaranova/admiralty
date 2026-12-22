# Changes under test

Each is off unless its variable is set to `1` in the daemon's environment at its start. They can be combined.
`tools/fleet-test/run.py` runs the daemon with each of them against a stand-in for Claude Code, without spending a token.
What every turn cost is in the table `spending` (see `src/tokens.rs`), for the comparison.

## `ADMIRALTY_NAMED_NO_START`: a ship only named is not started

Without it, every `@Name` in a message starts that ship. With it (`src/named.rs`):

- The Admiral names **one** ship: she gets the message, wherever the `@` stands.
- The Admiral names **several**: those that a line or a sentence begins with get it, lists included ("@Yamato, @Atago:
  report"); the others are named in one system line of the chat, so a ship left out is seen at once.
- A ship writes an order for an operation (`create_operation`, `post_to_operation`): only the ships it begins with.
- Nobody is called: the flagship gets the message.

Direct lines, commands with a fixed addressee and `send_message` are not touched. A ship not started reads the message
later, with whatever else was said, when she next receives one.

## `ADMIRALTY_SHORT_TOOLS`: a short tool list

Ships start with `--tools Bash,Read,Edit,Write,Grep,Glob,ToolSearch,TaskStop,WebFetch,WebSearch`; the escorts keep `Skill`
too, since a repository's review rules may be in a skill. The one-shot reviews have their own list and are not touched.
What goes: subagents, notebooks, plans, schedules, workflows.

Tried on Claude Code 2.1.356 with Haiku and the real hub (5 API calls in all):

- With this list, `/compact`, `/model` and `/effort` work, and ToolSearch loads the hub's tools, which then run.
- With `--disable-slash-commands` added, all three are refused ("isn't available in this environment"): not used.
- First request of a session: 10,040 tokens with the list and that flag, 17,315 with the list plus `Skill`. The council
  measured 23,791 with all tools, without the hub. The list alone in a new session was not measured.
