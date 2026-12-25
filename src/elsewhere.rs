//! What goes on in the rest of Admiralty, put in front of a message so that a ship warns the Admiral before her work
//! disturbs another operation. A warning, not a lock: nothing is blocked. It goes with the message and never into the
//! system prompt, which would cost the prompt cache; every later turn reads it again, so it is capped and sent on change.

use crate::db::{Db, Operation, Run, Ship};
use crate::{now, App};
use serde_json::{json, Value};

const NAME_CHARS: usize = 60;
const PLACES: usize = 5;
const ITEMS: usize = 4;
const RUNS: usize = 6;
const TEXT_CHARS: usize = 160;
const ACTION_CHARS: usize = 60;

/// What a ship was last told, the keys of both parts; an empty key: that there is nothing. None: not known, as after a
/// compaction or a restart. She may then still count on something that is over.
#[derive(Default)]
pub struct Told { runs: Option<String>, work: Option<String> }

impl Told {
    /// For a new session: she knows of nothing.
    pub fn nothing() -> Told { Told { runs: Some(String::new()), work: Some(String::new()) } }

    /// Her conversation was compacted: what she was told may be gone. That there was nothing holds as well without it.
    pub fn compacted(&mut self) {
        for part in [&mut self.runs, &mut self.work] { *part = part.take().filter(String::is_empty); }
    }
}

/// One entry: its name when the list is too long for it, what she reads, and what of it makes it news. The key holds
/// instants and no times of day, which are written differently the day after.
struct Entry { name: String, text: String, key: String }

/// One line, so that no text of another operation can pass for the start of a message.
pub fn clip(t: &str, n: usize) -> String {
    let one = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > n { one.chars().take(n).collect::<String>() + "…" } else { one }
}

fn ship_name(ships: &[Ship], id: i64) -> &str { ships.iter().find(|s| s.id == id).map_or("?", |s| &s.name) }

fn op_name(o: &Operation, ships: &[Ship]) -> String {
    if o.kind == "dm" { format!("direct line of @{}", ship_name(ships, o.flagship)) } else { format!("#{}", clip(&o.name, NAME_CHARS)) }
}

/// A name for an operation as a ship gives it: one short line.
pub fn name(t: &str) -> String { clip(t, NAME_CHARS) }

/// `place`: the operation, or "here"; `clock`: the time of day of an instant.
fn run_line(r: &Run, place: &str, ship: &str, at: i64, clock: &dyn Fn(i64) -> String) -> String {
    let end = if r.ends > at { format!("until about {}", clock(r.ends)) }
        else { format!("OVERDUE since {}, perhaps still going on: ask there before you count on its end", clock(r.ends)) };
    format!("- run {} in {place}, @{ship}: {}. Since {}, {end}. Disturbed by: {}", r.id, clip(&r.what, TEXT_CHARS), clock(r.at), clip(&r.disturbed_by, TEXT_CHARS))
}

/// The part under its title if it is news, and then it counts as told. A part that has emptied is news as well: she would
/// otherwise go on warning about what is over.
fn changed(title: &str, entries: &[Entry], max: usize, told: &mut Option<String>) -> Option<String> {
    let (shown, hidden) = entries.split_at(entries.len().min(max));
    let more = (!hidden.is_empty()).then(|| format!("- and {} more: {}", hidden.len(),
        clip(&hidden.iter().map(|e| e.name.as_str()).collect::<Vec<_>>().join(", "), 2 * TEXT_CHARS)));
    let lines = |of: fn(&Entry) -> &str| shown.iter().map(of).chain(more.as_deref()).collect::<Vec<_>>().join("\n");
    let key = lines(|e| &e.key);
    if told.as_ref() == Some(&key) { return None; }
    *told = Some(key);
    Some(if entries.is_empty() { format!("{title}: none now.") } else { format!("{title}:\n{}", lines(|e| &e.text)) })
}

/// An operation at work: its ships (name, order, action of the moment) and what they left running, with the instant it
/// began. None when it is quiet.
fn place(name: &str, dir: &str, ships: &[(String, String, String)], shells: &[(String, i64)], clock: &dyn Fn(i64) -> String) -> Option<Entry> {
    if ships.is_empty() && shells.is_empty() { return None; }
    let list = |now: bool| {
        // The shells first: they last.
        let mut v: Vec<String> = shells.iter().map(|(what, at)| format!("{what} since {}", if now { clock(*at) } else { at.to_string() })).collect();
        v.extend(ships.iter().map(|(who, order, action)| {
            let action = if now && !action.is_empty() { format!("now {}", clip(action, ACTION_CHARS)) } else { String::new() };
            let what = [clip(order, TEXT_CHARS), action].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("; ");
            if what.is_empty() { format!("{who} at work") } else { format!("{who} at work ({what})") }
        }));
        let more = v.len().saturating_sub(ITEMS);
        v.truncate(ITEMS);
        if more > 0 { v.push(format!("{more} more")); }
        format!("- {name}{dir}: {}", v.join("; "))
    };
    Some(Entry { name: name.into(), text: list(true), key: list(false) })
}

fn clock(db: &Db) -> impl Fn(i64) -> String + '_ { move |t| db.clock(t).unwrap_or_default() }

/// A detached process is known by its command line, which may hold a secret: other operations read the program's name.
fn program(command: &str) -> &str { command.split(' ').next().unwrap_or("").rsplit('/').next().unwrap_or("") }

/// Every declared run, with its operation. `here`: the operation of the ship who reads it.
fn runs(db: &Db, here: i64) -> anyhow::Result<Vec<(i64, Entry)>> {
    let (ships, ops, at) = (db.ships()?, db.operations()?, now());
    Ok(db.runs()?.iter().filter_map(|r| {
        let o = ops.iter().find(|o| o.id == r.op)?;
        let place = if o.id == here { "this operation".into() } else { op_name(o, &ships) };
        let key = format!("{} {place} {} {} {:?} {:?}", r.id, r.ends, r.ends > at, r.what, r.disturbed_by);
        Some((r.op, Entry { name: format!("run {} in {place}", r.id), text: run_line(r, &place, ship_name(&ships, r.ship), at, &clock(db)), key }))
    }).collect())
}

/// The same as lines.
pub fn run_lines(db: &Db, here: i64) -> anyhow::Result<Vec<(i64, String)>> {
    Ok(runs(db, here)?.into_iter().map(|(op, e)| (op, e.text)).collect())
}

/// The other operations with something going on.
fn work(app: &App, db: &Db, to: &Ship, here: &Operation) -> anyhow::Result<Vec<Entry>> {
    let ships = db.ships()?;
    let states = app.states.lock().unwrap().clone();
    let shells = app.shells.lock().unwrap().clone();
    let asked = app.asked.lock().unwrap().clone();
    let midturn = app.busy.lock().unwrap().clone();
    let clock = clock(db);
    let mut out = vec![];
    for o in db.operations()?.iter().filter(|o| o.id != here.id) {
        // read_operation keeps a direct line private: that something runs there is told, what it is is not.
        let private = o.kind == "dm" && o.flagship != to.id;
        let who = |s: &Ship| if s.id == to.id { "you, in another session,".to_string() } else { format!("@{}", s.name) };
        let running: Vec<(String, i64)> = ships.iter().flat_map(|s| {
            let (a, b) = shells.get(&(s.id, o.id)).cloned().unwrap_or_default();
            let named = |label: &str| format!("{} left running {}", who(s), if private { "a shell".into() } else { format!("\"{label}\"") });
            a.iter().map(|x| (named(&x.label), x.since)).chain(b.iter().map(|x| (named(program(&x.label)), x.since))).collect::<Vec<_>>()
        }).collect();
        // Closing an operation does not stop its shells: they still load the machine.
        let busy: Vec<(&Ship, &String)> = ships.iter().filter(|_| o.status != "done").filter_map(|s| {
            let (state, action) = states.get(&(s.id, o.id))?;
            // Waiting for the Admiral's answer is no work; waiting for a permission is, also with a question of hers open.
            let k = (s.id, o.id);
            (matches!(state.as_str(), "thinking" | "working") || state == "waiting" && (!asked.contains(&k) || midturn.contains(&k))).then_some((s, action))
        }).collect();
        if busy.is_empty() && running.is_empty() { continue; }
        let tasks = if busy.is_empty() || private { vec![] } else { db.tasks(o.id)? };
        let at_work: Vec<(String, String, String)> = busy.into_iter().map(|(s, action)| {
            if private { return (who(s), String::new(), String::new()); }
            let order = crate::agent::open_orders(&tasks, s).first()
                .map(|t| crate::fleet::headline(t["summary"].as_str().unwrap_or(""), t["title"].as_str().unwrap_or(""))).unwrap_or_default();
            (who(s), order, action.clone())
        }).collect();
        let dir = if o.kind == "dm" { String::new() } else if o.workdir == here.workdir { " (same directory as here)".into() } else { format!(" ({})", clip(&o.workdir, TEXT_CHARS)) };
        out.extend(place(&op_name(o, &ships), &dir, &at_work, &running, &clock));
    }
    Ok(out)
}

/// What `told` does not hold yet, and then it does; empty when it holds all.
fn tell(app: &App, db: &Db, runs: &[Entry], work: Option<&[Entry]>, told: &mut Told) -> anyhow::Result<String> {
    let parts: Vec<String> = [changed("Declared runs, not to be disturbed", runs, RUNS, &mut told.runs),
        work.and_then(|w| changed("Other operations at work", w, PLACES, &mut told.work))].into_iter().flatten().collect();
    if parts.is_empty() { return Ok(String::new()); }
    Ok(format!("ELSEWHERE IN ADMIRALTY (it is {}; plan usage: {})\n{}", db.clock(now())?, app.usage_line(), parts.join("\n")))
}

fn declared(db: &Db, here: i64) -> anyhow::Result<Vec<Entry>> { Ok(runs(db, here)?.into_iter().map(|(_, e)| e).collect()) }

/// What is new to `to` since she was last told, as a block in front of the message being handed to her: a message may have
/// waited for the end of her turn, and a compaction may have come before it. `admiral`: he is among those who wrote.
pub async fn news(app: &App, to: &Ship, op: i64, admiral: bool) -> anyhow::Result<String> {
    let db = app.db.lock().await;
    let here = db.operation(op)?.ok_or_else(|| anyhow::anyhow!("no such operation"))?;
    let runs = declared(&db, op)?;
    let work = if admiral && commands(to, &here) { Some(work(app, &db, to, &here)?) } else { None };
    let news = tell(app, &db, &runs, work.as_deref(), app.told.lock().unwrap().entry((to.id, op)).or_default())?;
    Ok(if news.is_empty() { news } else { crate::context::block(&news) })
}

/// The ships who take the Admiral's orders and engage others: they get the whole picture with his messages.
pub fn commands(ship: &Ship, o: &Operation) -> bool {
    ranks(ship) || o.flagship == ship.id
}

/// Those who command wherever they are.
pub fn ranks(ship: &Ship) -> bool { matches!(ship.role.as_str(), "flagship" | "battleship" | "escort-lead") }

/// declare_run: a new run, or with `id` one of this operation described afresh. The answer says what is going on elsewhere:
/// she has to know it before she starts.
pub async fn declare(app: &App, me: &Ship, op: i64, b: &Value) -> anyhow::Result<Value> {
    let text = |k: &str| clip(b[k].as_str().unwrap_or(""), 2 * TEXT_CHARS);
    let minutes = b["minutes"].as_i64().filter(|m| (1..=60 * 24 * 30).contains(m))
        .ok_or_else(|| anyhow::anyhow!("minutes: how long it will still take, a whole number from 1 to 43200"))?;
    let (o, id, until) = {
        let db = app.db.lock().await;
        let o = db.operation(op)?.ok_or_else(|| anyhow::anyhow!("no such operation"))?;
        if o.status == "done" { anyhow::bail!("this operation is closed"); }
        let ends = now() + minutes * 60_000;
        let id = match b["id"].as_i64() {
            Some(id) => {
                if !db.change_run(op, id, &text("what"), &text("disturbed_by"), ends)? { anyhow::bail!("no run {id} in this operation"); }
                id
            }
            None => db.add_run(op, me.id, &text("what"), &text("disturbed_by"), now(), ends)?,
        };
        (o, id, db.clock(ends)?)
    };
    app.post_by(op, me.id, &format!("⏱ Run {id}, declared by @{}: {}. Until about {until}. Disturbed by: {}.", me.name, text("what"), text("disturbed_by"))).await;
    // All of it, whatever she was told, and it does not count as told: not every ship gets the rest with her messages.
    // From here on it is not known what she counts on: she hears it with her next message, also what is over by then.
    let elsewhere = {
        let db = app.db.lock().await;
        let all = tell(app, &db, &declared(&db, op)?, Some(&work(app, &db, me, &o)?), &mut Told::nothing())?;
        app.told.lock().unwrap().remove(&(me.id, op));
        all
    };
    Ok(json!({"run": id, "until": until, "elsewhere": elsewhere,
        "note": "The other ships see it with their next message; nobody is stopped. If something at work now would disturb it, settle that before you start. When it is over: end_run."}))
}

/// end_run: `id`, or the only run of this operation. One of another operation is ended by the ships who command.
pub async fn end(app: &App, me: &Ship, op: i64, b: &Value) -> anyhow::Result<Value> {
    let run = {
        let db = app.db.lock().await;
        let runs = db.runs()?;
        let here: Vec<&Run> = runs.iter().filter(|r| r.op == op).collect();
        let run = match (b["id"].as_i64(), here.as_slice()) {
            (Some(id), _) => runs.iter().find(|r| r.id == id).ok_or_else(|| anyhow::anyhow!("no run {id}: already ended"))?,
            (None, [one]) => *one,
            (None, []) => anyhow::bail!("no run is declared in this operation"),
            (None, _) => anyhow::bail!("several runs are declared here, give the id: {}", here.iter().map(|r| format!("{} ({})", r.id, r.what)).collect::<Vec<_>>().join(", ")),
        };
        let o = db.operation(op)?.ok_or_else(|| anyhow::anyhow!("no such operation"))?;
        if run.op != op && !commands(me, &o) { anyhow::bail!("run {} belongs to another operation: ask your flagship", run.id); }
        db.end_run(run.id)?;
        run.clone()
    };
    let line = format!("⏱ Run {} ended by @{}: {}.", run.id, me.name, run.what);
    if run.op == op { app.post_by(op, me.id, &line).await; } else { app.post(run.op, "system", "text", &line).await; }
    Ok(json!({"ok": true, "ended": run.id}))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 3_600_000;

    fn clock(t: i64) -> String { format!("{:02}:{:02}", t / HOUR, t % HOUR / 60_000) }
    fn run() -> Run { Run { id: 4, op: 2, ship: 1, what: "round 3\nof the benchmark".into(), disturbed_by: "builds, tests".into(), at: 21 * HOUR, ends: 23 * HOUR } }
    fn entry(t: &str) -> Entry { Entry { name: t.trim_start_matches("- ").into(), text: t.into(), key: t.into() } }
    fn ship(action: &str) -> (String, String, String) { ("@Mutsu".into(), "Build it".into(), action.into()) }

    #[test]
    fn a_run_is_one_line_until_it_is_overdue() {
        assert_eq!(run_line(&run(), "#bench", "Nagato", 22 * HOUR, &clock),
            "- run 4 in #bench, @Nagato: round 3 of the benchmark. Since 21:00, until about 23:00. Disturbed by: builds, tests");
        // Time passing is no news, except past the end.
        assert_eq!(run_line(&run(), "#bench", "Nagato", 21 * HOUR, &clock), run_line(&run(), "#bench", "Nagato", 22 * HOUR, &clock));
        assert!(run_line(&run(), "#bench", "Nagato", 24 * HOUR, &clock).contains("OVERDUE since 23:00"));
    }

    #[test]
    fn she_is_told_once_and_again_when_it_changes_or_ends() {
        let mut told = Told::nothing().runs;
        assert_eq!(changed("Runs", &[], 3, &mut told), None);
        assert_eq!(changed("Runs", &[entry("- a")], 3, &mut told).as_deref(), Some("Runs:\n- a"));
        assert_eq!(changed("Runs", &[entry("- a")], 3, &mut told), None);
        assert_eq!(changed("Runs", &[entry("- a"), entry("- b")], 3, &mut told).as_deref(), Some("Runs:\n- a\n- b"));
        assert_eq!(changed("Runs", &[], 3, &mut told).as_deref(), Some("Runs: none now."));
        assert_eq!(changed("Runs", &[], 3, &mut told), None);
        // After a restart she may still count on what is over.
        told = Told::default().runs;
        assert_eq!(changed("Runs", &[], 3, &mut told).as_deref(), Some("Runs: none now."));
        assert_eq!(changed("Runs", &[], 3, &mut told), None);
    }

    #[test]
    fn a_compaction_takes_what_she_was_told_and_not_that_there_was_nothing() {
        let mut told = Told::nothing();
        assert!(changed("Runs", &[entry("- a")], 3, &mut told.runs).is_some());
        told.compacted();
        assert_eq!(changed("Runs", &[], 3, &mut told.runs).as_deref(), Some("Runs: none now."));
        assert_eq!(changed("Work", &[], 3, &mut told.work), None);
        assert_eq!(changed("Work", &[entry("- b")], 3, &mut told.work).as_deref(), Some("Work:\n- b"));
    }

    #[test]
    fn a_long_list_is_capped() {
        let many: Vec<Entry> = (0..9).map(|i| entry(&format!("- {i}"))).collect();
        assert_eq!(changed("Runs", &many, 2, &mut None).as_deref(), Some("Runs:\n- 0\n- 1\n- and 7 more: 2, 3, 4, 5, 6, 7, 8"));
        let e = place("#a", "", &vec![ship(&"é".repeat(500)); 9], &[], &clock).unwrap();
        assert!(e.text.ends_with("; 5 more") && e.text.chars().count() < 600, "{}", e.text);
        assert_eq!(clip(&"é".repeat(500), 3), "ééé…");
    }

    #[test]
    fn an_operation_shows_its_work_and_not_every_action_is_news() {
        assert!(place("#a", "", &[], &[], &clock).is_none());
        let shell = [("@Nagato left running \"Round 3 (~45 min)\"".to_string(), 21 * HOUR + 36 * 60_000)];
        let e = |action| place("#a", " (/x)", &[ship(action)], &shell, &clock).unwrap();
        assert_eq!(e("▶ cargo build").text, "- #a (/x): @Nagato left running \"Round 3 (~45 min)\" since 21:36; @Mutsu at work (Build it; now ▶ cargo build)");
        assert_eq!(e("▶ cargo build").key, e("📖 reads x").key);
        assert_ne!(e("").key, place("#a", " (/x)", &[ship("")], &[], &clock).unwrap().key);
        assert_eq!(program("/usr/bin/curl -H token:abc https://x"), "curl");
    }
}
