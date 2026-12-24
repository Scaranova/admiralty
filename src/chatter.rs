//! A soft guard against ships writing to each other forever. Nothing is ever blocked: the ship-to-ship messages of an
//! operation are counted since its last progress (an order of the Admiral, an order done, a step committed), and from
//! time to time the message being delivered asks its reader whether the talk still serves the work.

/// Odd on purpose: when two ships bounce messages, the reminder falls on each of them in turn.
const NUDGE_EVERY: u32 = 25;
/// From this reminder on, the Admiral is told too (once per stretch without progress).
const TELL_ADMIRAL_AT: u32 = 3;

/// What to add to the `n`th message without progress, if anything.
pub fn nudge(n: u32) -> Option<String> {
    if n == 0 || n % NUDGE_EVERY != 0 { return None; }
    let ask = if n / NUDGE_EVERY < 2 {
        "If this exchange still moves the work forward, carry on. If it is thanks, confirmations or repetition, do not answer: end your turn."
    } else {
        "This looks like a loop. Do not answer unless it brings something new. Do the next concrete step yourself, mark finished \
orders done (complete_task), or, if you are stuck, say so once to the Admiral and end your turn."
    };
    Some(format!("\n\n[Fleet reminder, not from the sender: {n} messages between ships since the last finished order or committed step. {ask}]"))
}

/// Whether the `n`th message without progress is the one to tell the Admiral about.
pub fn tell_admiral(n: u32) -> bool { n == NUDGE_EVERY * TELL_ADMIRAL_AT }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reminders_come_regularly_and_reach_both_ships() {
        let at: Vec<u32> = (0..=200).filter(|n| nudge(*n).is_some()).collect();
        assert_eq!(at, [25, 50, 75, 100, 125, 150, 175, 200]);
        assert!(at.windows(2).all(|w| w[0] % 2 != w[1] % 2));
        assert!(nudge(25).unwrap().contains("carry on") && nudge(50).unwrap().contains("loop"));
    }

    #[test]
    fn the_admiral_is_told_once() {
        assert_eq!((0..=1000).filter(|n| tell_admiral(*n)).collect::<Vec<_>>(), [75]);
    }
}
