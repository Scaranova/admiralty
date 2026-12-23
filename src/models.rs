//! A model per order, not per ship: whoever assigns an order says how much reasoning it needs, and the ship
//! keeps her role but works that order, and what other ships write to her while it is open, on the matching model.
//! The Admiral's own messages, and all the rest, use her own (agent.rs, next_level).

use crate::db::Ship;

pub const EFFORTS: [&str; 3] = ["light", "standard", "deep"];

/// light: lookups, renames, mechanical edits. standard: ordinary code and tests. deep: design, hard bugs.
pub fn for_effort(ship: &Ship, effort: &str) -> String {
    match effort {
        "light" => "haiku".into(),
        "standard" => "sonnet".into(),
        // The strongest a ship knows: her own when it is a top model, else Opus.
        "deep" if matches!(ship.model.as_str(), "opus") || ship.model.contains("fable") => ship.model.clone(),
        "deep" => "opus".into(),
        _ => ship.model.clone(),
    }
}

/// How hard the ship thinks, Claude Code's --effort: separate from the model, so a quick order on a strong
/// model or a careful one on a cheap model are both possible.
pub const THINKS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// The order's `think` when given, else the one its effort suggests; with none at all, she thinks as hard as her other open orders ask, or as she did before.
pub fn think_of(v: &serde_json::Value) -> Option<String> {
    let t = v["think"].as_str().map(str::to_lowercase).filter(|t| THINKS.contains(&t.as_str()));
    t.or_else(|| match effort_of(v)?.as_str() { "light" => Some("low".into()), "standard" => Some("medium".into()),
                                                "deep" => Some("high".into()), _ => None })
}

/// The value to hand to `/model`: Claude Code takes the same names as --model.
pub fn effort_of(v: &serde_json::Value) -> Option<String> {
    v["effort"].as_str().map(str::to_lowercase).filter(|e| EFFORTS.contains(&e.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ship(model: &str) -> Ship {
        Ship { id: 1, name: "X".into(), class: String::new(), role: "destroyer".into(), persona: String::new(),
               color: String::new(), model: model.into(), permission_mode: String::new() }
    }

    #[test]
    fn effort_picks_the_model_and_keeps_the_strongest_for_deep_work() {
        assert_eq!(for_effort(&ship("opus"), "light"), "haiku");
        assert_eq!(for_effort(&ship("haiku"), "standard"), "sonnet");
        assert_eq!(for_effort(&ship("haiku"), "deep"), "opus");
        assert_eq!(for_effort(&ship("claude-fable-5-2"), "deep"), "claude-fable-5-2");
        assert_eq!(for_effort(&ship("sonnet"), ""), "sonnet");
    }

    #[test]
    fn think_follows_the_effort_unless_given() {
        use serde_json::json;
        assert_eq!(think_of(&json!({"effort": "light"})).as_deref(), Some("low"));
        assert_eq!(think_of(&json!({"effort": "deep", "think": "xhigh"})).as_deref(), Some("xhigh"));
        assert_eq!(think_of(&json!({"effort": "light", "think": "max"})).as_deref(), Some("max"));
        assert_eq!(think_of(&json!({"think": "bogus"})), None);
        assert_eq!(think_of(&json!({})), None);
    }
}
