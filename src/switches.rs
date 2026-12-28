//! Changes under test, each off unless its environment variable is set to 1 when the daemon starts.
//! docs/efficiency-switches.md says what each does. The ships' hub processes inherit them.

/// Ships only named with @Name are not started.
pub const NAMED_NO_START: &str = "ADMIRALTY_NAMED_NO_START";

/// Ships start with SHORT_TOOLS_LIST instead of all of Claude Code's tools.
pub const SHORT_TOOLS: &str = "ADMIRALTY_SHORT_TOOLS";
/// ToolSearch loads the hub's own tools; TaskStop ends a shell left in the background. Without WebFetch no page could be
/// read: Claude Code reads them through a subagent, which this list leaves out. Not Grep and Glob, which Claude Code
/// 2.1.357 does not offer by default: with them, ships read file after file where one command did.
/// CronCreate and CronDelete: /night-watch has the ships set a timer for the usage reset.
pub const SHORT_TOOLS_LIST: &str = "Bash,Read,Edit,Write,ToolSearch,TaskStop,WebFetch,WebSearch,CronCreate,CronDelete";

/// Supervisors answer permission requests with a line of text (verdict.rs).
pub const ONE_CALL_VERDICT: &str = "ADMIRALTY_ONE_CALL_VERDICT";

/// A request to a supervisor who is in a turn is read at once by a small model, which may grant it (quick.rs).
pub const QUICK_JUDGE: &str = "ADMIRALTY_QUICK_JUDGE";

/// A ship at work on an order is compacted when it ends rather than in the middle (agent.rs, auto_compact).
pub const COMPACT_ON_ORDER_END: &str = "ADMIRALTY_COMPACT_ON_ORDER_END";

/// Compaction when re-reading what a conversation grew by has cost as much as one (compaction.rs). Takes over from
/// COMPACT_ON_ORDER_END.
pub const COMPACT_BY_DEBT: &str = "ADMIRALTY_COMPACT_BY_DEBT";

/// A compaction that no one waits behind is left for the end of her cache's life, and dropped if she is called before.
pub const COMPACT_AT_EXPIRY: &str = "ADMIRALTY_COMPACT_AT_EXPIRY";

/// Ships' conversations are cached for five minutes instead of an hour.
pub const CACHE_5M: &str = "ADMIRALTY_CACHE_5M";

/// An hour for the flagship of the operation, five minutes for the others. Takes over from CACHE_5M.
pub const CACHE_BY_ROLE: &str = "ADMIRALTY_CACHE_BY_ROLE";

/// What a shell command prints beyond SMALL_OUTPUT_CHARS goes to a file, of which the ship is shown the beginning.
pub const SMALL_OUTPUT: &str = "ADMIRALTY_SMALL_OUTPUT";
pub const SMALL_OUTPUT_CHARS: &str = "10000";

/// The effort of an order on the board is the strongest model it may climb to, no longer the one it starts on (ladder.rs).
pub const LADDER: &str = "ADMIRALTY_LADDER";

pub fn on(name: &str) -> bool { is_on(std::env::var(name).ok().as_deref()) }

fn is_on(v: Option<&str>) -> bool { matches!(v.map(str::trim), Some("1" | "true" | "on" | "yes")) }

#[cfg(test)]
mod tests {
    #[test]
    fn a_switch_is_off_unless_clearly_on() {
        for v in [None, Some(""), Some("0"), Some("false"), Some("off"), Some("2")] { assert!(!super::is_on(v), "{v:?}"); }
        for v in ["1", "true", " on "] { assert!(super::is_on(Some(v)), "{v}"); }
    }
}
