//! What a ship must know before she acts: the fleet, the operation, who does what, and what was said without her.
//! Everything here is read from the store and the live states: no ship is woken, and every part is capped.

use crate::db::{Message, Operation, Ship};
use crate::App;
use std::collections::HashSet;

const CHAT_TAIL: usize = 12;
const CHAT_CHARS: usize = 800;
const NEWCOMER_TAIL: usize = 6;
const MISSED_TAIL: usize = 8;
const MISSED_CHARS: usize = 300;
const OBJECTIVE_CHARS: usize = 1200;
const ORDERS_SHOWN: usize = 10;
const ACTIONS_SHOWN: usize = 5;

fn clip(t: &str, n: usize) -> String {
    let c: String = t.chars().take(n).collect();
    if c.len() < t.len() { c + "…" } else { c }
}

fn line(m: &Message, ships: &[Ship], chars: usize) -> String {
    let who = ships.iter().find(|s| s.id.to_string() == m.author).map_or("Admiral", |s| &s.name);
    format!("[{who}] {}", clip(&m.body, chars))
}

fn spoken(m: &Message) -> bool { m.kind == "text" && m.author != "system" }

/// The last messages of a channel, as the one-shot officers and a new operation receive them.
pub async fn chat(app: &App, o: Option<&Operation>) -> anyhow::Result<String> {
    let Some(o) = o else { return Ok("(none)".into()) };
    let db = app.db.lock().await;
    let (ships, msgs) = (db.ships()?, db.messages(o.id)?);
    let msgs: Vec<_> = msgs.iter().filter(|m| spoken(m)).collect();
    let tail: Vec<String> = msgs[msgs.len().saturating_sub(CHAT_TAIL)..].iter().map(|m| line(m, &ships, CHAT_CHARS)).collect();
    Ok(if tail.is_empty() { "(none)".into() } else { tail.join("\n") })
}

/// For the one-shot officers, who start without the ships' standing rules.
pub async fn officer(app: &App, ship: Option<&Ship>, o: Option<&Operation>) -> anyhow::Result<String> {
    let me = ship.map_or("a scout".to_string(), |s| format!("@{} ({}, {})", s.name, s.class, s.role));
    Ok(format!("You are {me} in the Admiral's fleet. The Admiral is the user. The fleet is a team of Claude Code agents on their \
machine, each named after a warship: \"ships\", \"the fleet\" or a @Name mean these agents, never players or objects of a game or \
project, unless the message clearly says so. The flagship commands an operation (a chat channel) and calls in the others.\n\n{}",
        situation(app, o).await?))
}

/// The operation as it stands now: objective, open orders, who is at work and who is free, last actions.
pub async fn situation(app: &App, o: Option<&Operation>) -> anyhow::Result<String> {
    let db = app.db.lock().await;
    let ships = db.ships()?;
    let names = |v: Vec<&Ship>| v.iter().map(|s| format!("@{} ({})", s.name, s.role)).collect::<Vec<_>>().join(", ");
    let Some(o) = o else { return Ok(format!("SITUATION\nNo operation here. Fleet: {}.", names(ships.iter().collect()))) };
    let msgs = db.messages(o.id)?;
    let flagship = ships.iter().find(|s| s.id == o.flagship).map_or("", |s| &s.name);
    let mut out = vec!["SITUATION".to_string()];
    if o.kind == "dm" {
        out.push(format!("Direct line between the Admiral and @{flagship}; no other ship can join it. Directory: {}", o.workdir));
    } else {
        out.push(format!("Operation #{}, commanded by @{flagship}. Directory: {}", o.name, o.workdir));
    }
    let brief = db.brief(o.id)?;
    if !brief.is_empty() { out.push(format!("Brief: {brief}")); }
    else if let Some(m) = msgs.iter().find(|m| m.kind == "text" && m.author == "admiral").filter(|_| o.kind != "dm") {
        out.push(format!("The Admiral's first order here: {}", clip(&m.body, OBJECTIVE_CHARS)));
    }
    let tasks: Vec<_> = db.tasks(o.id)?.into_iter().filter(|t| t["status"] != "done").collect();
    for t in tasks.iter().take(ORDERS_SHOWN) {
        let who = t["assignee"].as_str().unwrap_or("");
        out.push(format!("Order {} ({}): {}{}", t["id"], t["status"].as_str().unwrap_or(""), clip(t["title"].as_str().unwrap_or(""), MISSED_CHARS),
            if who.is_empty() { String::new() } else { format!(" → @{}", who.trim_start_matches('@')) }));
    }
    if tasks.len() > ORDERS_SHOWN { out.push(format!("… and {} more open orders", tasks.len() - ORDERS_SHOWN)); }
    let states = app.states.lock().unwrap().clone();
    let busy = |s: &Ship, op: i64| states.get(&(s.id, op)).filter(|st| matches!(st.0.as_str(), "thinking" | "working" | "waiting"));
    let (here, others): (Vec<&Ship>, Vec<&Ship>) = ships.iter().partition(|s| busy(s, o.id).is_some());
    for s in &here {
        if let Some((st, doing)) = busy(s, o.id) { out.push(format!("At work here: @{} ({}) {st} {doing}", s.name, s.role).trim_end().into()); }
    }
    if here.is_empty() { out.push("No ship is at work here now.".into()); }
    for s in &ships { if let Some(l) = app.shells_line(s.id, o.id) { out.push(format!("@{}: {l}", s.name)); } }
    if o.kind != "dm" { out.push(format!("Not at work here: {}", names(others))); }
    let acts: Vec<&Message> = msgs.iter().filter(|m| m.kind == "activity").collect();
    if !acts.is_empty() {
        out.push("Last actions (the paths show where the work is, sometimes outside the directory above):".into());
        out.extend(acts[acts.len().saturating_sub(ACTIONS_SHOWN)..].iter().map(|m| line(m, &ships, MISSED_CHARS)));
    }
    Ok(out.join("\n"))
}

/// What was said in the channel since a ship's last delivery, without the message being delivered now nor her own
/// words, which she remembers; except the answers given in her name by a one-shot officer (`asides`).
fn missed<'a>(msgs: &'a [Message], me: i64, seen: i64, asides: &HashSet<i64>, author: &str, text: &str) -> Vec<&'a Message> {
    let current = msgs.iter().rev().find(|m| m.kind == "text" && m.author == author
        && (author == "admiral" || m.body.ends_with(text))).map(|m| m.id);
    msgs.iter().filter(|m| m.id > seen && spoken(m) && Some(m.id) != current
        && (m.author != me.to_string() || asides.contains(&m.id))).collect()
}

const HEAD: &str = "(For information, no order to you:\n";

/// Context in front of a message. Only its end has a ")" at the end of a line: `without_block` finds it there.
pub fn block(t: &str) -> String { format!("{HEAD}{})\n", t.replace(")\n", ") \n")) }

/// A message as it was handed over ("[Nagato] …"), without the context in front of it.
pub fn without_block(line: &str) -> String {
    match line.split_once(HEAD).filter(|(from, _)| from.is_empty() || from.starts_with('[') && from.ends_with("] ") && !from.contains('\n')) {
        Some((from, rest)) => format!("{from}{}", rest.split_once(")\n").map_or(rest, |(_, message)| message)),
        None => line.into(),
    }
}

/// The context that goes with a message to `to`: the whole situation when she joins, else what she missed. What is new in the
/// rest of Admiralty is added when it is handed over (elsewhere.rs).
pub async fn for_delivery(app: &App, to: &Ship, o: &Operation, joined: bool, from: &str, text: &str) -> anyhow::Result<String> {
    // A report answers her own order and may come often: it stays bare.
    if joined && text.starts_with("Report:") { return Ok(String::new()); }
    let standing = if joined { String::new() } else { situation(app, Some(o)).await? };
    let asides = app.asides.lock().unwrap().clone();
    let db = app.db.lock().await;
    let (ships, msgs) = (db.ships()?, db.messages(o.id)?);
    let author = if from == "Admiral" { "admiral".to_string() } else {
        ships.iter().find(|s| s.name == from).map_or(String::new(), |s| s.id.to_string()) };
    let news = missed(&msgs, to.id, db.seen(to.id, o.id)?, &asides, &author, text);
    let (n, chars) = if joined { (MISSED_TAIL, MISSED_CHARS) } else { (NEWCOMER_TAIL, CHAT_CHARS) };
    let tail: Vec<String> = news[news.len().saturating_sub(n)..].iter().map(|m| line(m, &ships, chars)).collect();
    if let Some(m) = msgs.last() { db.set_seen(to.id, o.id, m.id)?; }
    let named = named_operations(text, &db.operations()?, o.id);
    let mut parts = vec![];
    if !named.is_empty() { parts.push(named); }
    if !standing.is_empty() { parts.push(standing); }
    if !tail.is_empty() {
        parts.push(format!("{}\n{}", if joined { "Said in this channel since your last message" } else { "Last messages of the channel" }, tail.join("\n")));
    }
    Ok(if parts.is_empty() { String::new() } else { block(&parts.join("\n\n")) })
}

/// The text without its code, as the page reads it: fenced blocks, then pairs of backticks on one line. A backtick left
/// alone is text. Code leaves a NUL behind, so that a # against it stays no mention.
fn without_code(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((i, j)) = rest.find("```").and_then(|i| rest[i + 3..].find("```").map(|j| (i, i + 3 + j + 3))) {
        out.push_str(&rest[..i]);
        out.push('\0');
        rest = &rest[j..];
    }
    out.push_str(rest);
    out.split('\n').map(|line| {
        let mut parts: Vec<&str> = line.split('`').collect();
        let mut kept = parts.remove(0).to_string();
        while !parts.is_empty() {
            if parts.len() > 1 && !parts[0].is_empty() { parts.remove(0); kept.push('\0'); kept.push_str(parts.remove(0)); }
            else { kept.push('`'); kept.push_str(parts.remove(0)); }
        }
        kept
    }).collect::<Vec<_>>().join("\n")
}

/// One line on the other operations a message names with #, for read_operation. A reference only: it wakes nobody there.
/// Names are matched as the page does it (`opNames`): the longest that fits, then the open one, then the newest.
fn named_operations(text: &str, ops: &[Operation], here: i64) -> String {
    let text = without_code(text).to_lowercase();
    let part = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    let mut found: Vec<&Operation> = vec![];
    for (i, _) in text.match_indices('#') {
        // Bold, italics and strikethrough may stand against the #.
        let before = &text[..i];
        if before.trim_end_matches(['*', '_', '~']).chars().next_back().is_some_and(|c| !c.is_whitespace() && c != '(') { continue; }
        let rest = &text[i + 1..];
        let italic = before.rsplit('\n').next().is_some_and(|line| line.match_indices('_')
            .any(|(j, _)| line[..j].chars().next_back().is_none_or(|c| c.is_whitespace() || c == '(')));
        let ends = |after: &str| match after.strip_prefix('_') {
            Some(more) if italic => !more.starts_with(part),
            _ => !after.starts_with(part),
        };
        let best = ops.iter().filter(|o| o.kind == "op" && !o.name.is_empty()
                && rest.strip_prefix(&o.name.to_lowercase()).is_some_and(ends))
            .max_by_key(|o| (o.name.len(), o.status != "done", o.id));
        if let Some(o) = best.filter(|o| o.id != here && !found.iter().any(|f| f.id == o.id)) { found.push(o); }
    }
    if found.is_empty() { return String::new(); }
    let list: Vec<String> = found.iter().take(5)
        .map(|o| format!("#{} (id {}, {})", o.name, o.id, if o.status == "done" { "closed" } else { "open" })).collect();
    format!("Operations named, for reference only (read_operation): {}", list.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_tells_which_operations_it_names() {
        let op = |id: i64, name: &str, status: &str| Operation { id, name: name.into(), kind: "op".into(), flagship: 1,
            workdir: "/".into(), status: status.into(), folder: String::new() };
        let ops = [op(5, "fix", "active"), op(4, "fix bug", "done"), op(3, "Été-2", "active"), op(2, "fix", "done"), op(1, "46", "active")];
        let said = |t: &str| named_operations(t, &ops, 1);
        assert_eq!(said("see #fix bug and #été-2."), "Operations named, for reference only (read_operation): #fix bug (id 4, closed), #Été-2 (id 3, open)");
        assert_eq!(said("(#FIX) #fix"), "Operations named, for reference only (read_operation): #fix (id 5, open)");
        for one in ["**#fix**", "~~#fix~~", "_#fix_", "_see #fix_.", "a ` alone, then #fix", "`a` and `b\n#fix"] {
            assert_eq!(said(one), "Operations named, for reference only (read_operation): #fix (id 5, open)", "{one}");
        }
        for none in ["a**#fix", "#fix_", "`a`#fix", "# fix", "## fix", "a#fix", "#fixes", "#fix-2", "#1f4e79", "`#fix`", "```\n#fix\n```", "#46"] {
            assert_eq!(said(none), "", "{none}"); // #46 is this very operation
        }
    }

    fn m(id: i64, author: &str, kind: &str, body: &str) -> Message {
        Message { id, op: 1, author: author.into(), kind: kind.into(), body: body.into(), at: 0, thread: 0, calls: None }
    }
    fn ids(v: Vec<&Message>) -> Vec<i64> { v.iter().map(|m| m.id).collect() }

    #[test]
    fn a_ship_gets_what_was_said_without_her() {
        let msgs = [m(1, "admiral", "text", "first"), m(2, "1", "text", "my answer"), m(3, "admiral", "text", "/recon why"),
                    m(4, "7", "text", "because"), m(5, "system", "text", "compacted"), m(6, "7", "activity", "reads"), m(7, "admiral", "text", "go on")];
        assert_eq!(ids(missed(&msgs, 1, 1, &HashSet::new(), "admiral", "go on")), [3, 4]);
        // Ship 7 did not write message 4 in her own session: a one-shot officer did.
        assert_eq!(ids(missed(&msgs, 7, 1, &HashSet::new(), "admiral", "go on")), [2, 3]);
        assert_eq!(ids(missed(&msgs, 7, 1, &HashSet::from([4]), "admiral", "go on")), [2, 3, 4]);
    }

    #[test]
    fn the_message_being_delivered_is_not_repeated() {
        let msgs = [m(1, "1", "text", "I plan"), m(2, "1", "text", "→ @Yamato: do it")];
        assert_eq!(ids(missed(&msgs, 2, 0, &HashSet::new(), "1", "do it")), [1]);
        // An order of the board is announced by the system: nothing of its author is hidden.
        assert_eq!(ids(missed(&msgs, 2, 0, &HashSet::new(), "1", "Order 4 for you: x")), [1, 2]);
    }

    #[test]
    fn a_message_is_found_behind_its_context() {
        let context = block("Said (twice)\n[Atago] (ok)\nmore");
        assert!(context.contains("Said (twice) \n[Atago] (ok) \nmore)\n"));
        assert_eq!(without_block(&format!("[Nagato] {context}build (all)\nit")), "[Nagato] build (all)\nit");
        let plain = "[Nagato] tell her:\n(For information, no order to you:\nx)\ny";
        assert_eq!(without_block(plain), plain);
    }

    #[test]
    fn long_text_is_clipped_on_characters() {
        assert_eq!(clip("éééé", 2), "éé…");
        assert_eq!(clip("éé", 2), "éé");
    }
}
