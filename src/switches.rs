//! Changes under test, each off unless its environment variable is set to 1 when the daemon starts.
//! docs/efficiency-switches.md says what each does. The ships' hub processes inherit them.

/// Ships only named with @Name are not started.
pub const NAMED_NO_START: &str = "ADMIRALTY_NAMED_NO_START";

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
