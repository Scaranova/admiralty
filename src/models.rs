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

/// The models, from the weakest to the strongest.
const RUNGS: [&str; 4] = ["haiku", "sonnet", "opus", "fable"];

/// None for a name that is none of them.
pub fn rank(model: &str) -> Option<usize> { RUNGS.iter().position(|k| model.contains(k)) }

/// The model an order of the board starts on. With the ladder, its effort is a ceiling: she starts on her own model, not
/// above the ceiling nor more than one rung under it. `think` xhigh or max says a mistake is costly: at the ceiling.
pub fn start_for(ship: &Ship, effort: &str, think: Option<&str>, ladder: bool) -> String {
    let ceiling = for_effort(ship, effort);
    if !ladder || matches!(think, Some("xhigh" | "max")) { return ceiling; }
    let (Some(top), Some(own)) = (rank(&ceiling), rank(&ship.model)) else { return ceiling };
    let start = top.min(own).max(top.saturating_sub(1));
    if start == top { ceiling } else if start == own { ship.model.clone() } else { RUNGS[start].into() }
}

/// The ceiling of an order, when it is above the model she is on.
pub fn room(ship: &Ship, effort: &str, current: &str) -> Option<String> {
    let ceiling = for_effort(ship, effort);
    (rank(&ceiling)? > rank(current)?).then_some(ceiling)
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
    fn with_the_ladder_an_order_starts_at_most_one_rung_under_its_ceiling() {
        let fable = "claude-fable-5-2";
        // Own model, then light, standard, deep, deep with think xhigh or max.
        for (own, starts) in [("haiku", ["haiku", "haiku", "sonnet", "opus"]), ("sonnet", ["haiku", "sonnet", "sonnet", "opus"]),
                              ("opus", ["haiku", "sonnet", "opus", "opus"]), (fable, ["haiku", "sonnet", fable, fable])] {
            let on = |effort: &str, think: Option<&str>| start_for(&ship(own), effort, think, true);
            assert_eq!([on("light", Some("low")), on("standard", None), on("deep", Some("high")), on("deep", Some("xhigh"))], starts, "{own}");
            assert_eq!(on("deep", Some("max")), starts[3]);
            for effort in EFFORTS { for think in [None, Some("high"), Some("max")] {
                assert_eq!(start_for(&ship(own), effort, think, false), for_effort(&ship(own), effort));
            } }
        }
        // Her own name is kept as it is written; one the program does not know: as without the ladder.
        assert_eq!(start_for(&ship("claude-sonnet-5-6"), "deep", None, true), "claude-sonnet-5-6");
        assert_eq!(start_for(&ship("other"), "deep", None, true), "opus");
    }

    #[test]
    fn there_is_room_only_under_the_ceiling() {
        assert_eq!(room(&ship("sonnet"), "deep", "sonnet").as_deref(), Some("opus"));
        assert_eq!(room(&ship("haiku"), "deep", "haiku").as_deref(), Some("opus")); // left on Haiku: straight to the ceiling
        assert_eq!(room(&ship("sonnet"), "deep", "opus"), None);
        assert_eq!(room(&ship("sonnet"), "standard", "claude-sonnet-5-6"), None);
        assert_eq!(room(&ship("sonnet"), "light", "sonnet"), None);
        assert_eq!(room(&ship("sonnet"), "deep", "other"), None);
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
