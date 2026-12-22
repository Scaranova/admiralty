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
