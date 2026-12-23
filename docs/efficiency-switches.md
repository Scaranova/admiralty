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
- Someone named is not called: the flagship gets the message too, with a line saying who else has it and who was only
  named ("Have @Mutsu build it. @Atago reviews it afterwards." must not leave the build to nobody).

Direct lines, commands with a fixed addressee and `send_message` are not touched. A ship not started reads the message
later, with whatever else was said, when she next receives one.

## `ADMIRALTY_SHORT_TOOLS`: a short tool list

Ships start with `--tools Bash,Read,Edit,Write,ToolSearch,TaskStop,WebFetch,WebSearch`; the escorts keep `Skill`
too, since a repository's review rules may be in a skill. The one-shot reviews have their own list and are not touched.
What goes: subagents, notebooks, plans, schedules, workflows.

`Grep` and `Glob` were in the list up to 1.1.0. Claude Code 2.1.357 does not offer them by default, and with them ships
read 7 or 8 files one by one where they had used a single command (benchmark case 1, 2 runs of 2: 674 to 762 output
tokens for that step instead of 174 to 176, about 3 s more). `WebFetch` is no default either, but stays: by default pages
are read through a subagent, and the list has none.

Tried on Claude Code 2.1.356 with Haiku and the real hub (5 API calls in all):

- With this list, `/compact`, `/model` and `/effort` work, and ToolSearch loads the hub's tools, which then run.
- With `--disable-slash-commands` added, all three are refused ("isn't available in this environment"): not used.
- First request of a session: 10,040 tokens with the list and that flag, 17,315 with the list plus `Skill`. The council
  measured 23,791 with all tools, without the hub. The list alone in a new session was not measured.

## `ADMIRALTY_ONE_CALL_VERDICT`: a permission verdict in one call

A supervisor answers a request with a line of text, instead of a tool call followed by closing words. The rule
(`src/verdict.rs`, `text_verdicts` in `src/fleet.rs`):

- Her **whole message** is verdict lines, one per request: `GRANT <id>` or `REFUSE <id>: reason`. One other word, mark,
  code fence or space, a request answered twice, a refusal without a reason: the message decides nothing.
- It counts only from the ship the request was put to, in the turn that put it to her, for a request that is still
  pending with her in that operation. One line about any other request, and none of the lines counts.
- Requests that reach her together are answered in one message. Together with anything else, they ask for `answer_permission`
  instead: words about the other messages would void the lines.
- What her turn leaves unanswered is asked once more (with the whole request if she was compacted meanwhile), then waits; after ten minutes the Admiral is called, as before.
- `answer_permission` still works, and remains the way to grant `always` or to add a note to a grant.

Not tried with a real model: how often a supervisor writes the line as asked. A line she does not get right costs a turn.

## `ADMIRALTY_COMPACT_ON_ORDER_END`: compact when an order ends

Today a ship is compacted after any turn that leaves her context 40,000 tokens above its start
(`ADMIRALTY_COMPACT_TOKENS`), often in the middle of an order. With the switch, at the end of a turn:

| She has… | compacted from a growth of |
|---|---|
| an order just marked done | 20,000 (`ADMIRALTY_COMPACT_MIN`) |
| an open order on the board | 100,000, the hard cap (`ADMIRALTY_COMPACT_CAP`) |
| no order on the board (often the supervisors) | 40,000, as today |

The end of an order is `complete_task`, hers or anyone's, or the Admiral closing it. Known risk: review findings that
arrive after it find her with a summary only.

## `ADMIRALTY_CACHE_5M`: a five-minute prompt cache

Ships' processes get `CLAUDE_CODE_PROMPT_CACHE_TTL=5m`. It is documented (code.claude.com/docs/en/prompt-caching and
env-vars: `5m` or `1h`, for the main conversation, from Claude Code 2.1.242); subagents have a variable of their own, left
alone. A `FORCE_PROMPT_CACHING_5M` in the daemon's environment wins over it. Cheaper to write, but a ship who waits more
than five minutes writes her whole context again: measure it last, with the other changes in place.
Not tried on a real session.
