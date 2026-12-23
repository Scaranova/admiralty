//! What goes on in the rest of Admiralty, put in front of a message so that a ship warns the Admiral before her work
//! disturbs another operation. A warning, not a lock: nothing is blocked. It goes with the message and never into the
//! system prompt, which would cost the prompt cache; every later turn reads it again, so it is capped and sent on change.

use crate::db::{Db, Operation, Run, Ship};
use crate::{now, App};
use serde_json::{json, Value};

const PLACES: usize = 5;
const ITEMS: usize = 4;
const RUNS: usize = 6;
const TEXT_CHARS: usize = 160;
const ACTION_CHARS: usize = 60;

/// What a ship was last told, the keys of both parts; forgotten when she is compacted.
#[derive(Default)]
pub struct Told { runs: String, work: String }

/// One entry: what she reads, and what of it makes it news. Times are times of day, so that time passing changes nothing.
struct Entry { text: String, key: String }

/// One line, so that no text of another operation can pass for the start of a message.
fn clip(t: &str, n: usize) -> String {
    let one = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > n { one.chars().take(n).collect::<String>() + "…" } else { one }
}

fn ship_name(ships: &[Ship], id: i64) -> &str { ships.iter().find(|s| s.id == id).map_or("?", |s| &s.name) }

fn op_name(o: &Operation, ships: &[Ship]) -> String {
    if o.kind == "dm" { format!("direct line of @{}", ship_name(ships, o.flagship)) } else { format!("#{}", o.name) }
}

/// `place`: the operation, or "here"; `clock`: the time of day of an instant.
fn run_line(r: &Run, place: &str, ship: &str, at: i64, clock: &dyn Fn(i64) -> String) -> String {
    let end = if r.ends > at { format!("until about {}", clock(r.ends)) }
        else { format!("OVERDUE since {}, perhaps still going on: ask there before you count on its end", clock(r.ends)) };
    format!("- run {} in {place}, @{ship}: {}. Since {}, {end}. Disturbed by: {}", r.id, clip(&r.what, TEXT_CHARS), clock(r.at), clip(&r.disturbed_by, TEXT_CHARS))
}

/// The part under its title if it is news, and then it counts as told. A part that has emptied is news as well: she would
/// otherwise go on warning about what is over.
fn changed(title: &str, entries: &[Entry], max: usize, told: &mut String) -> Option<String> {
    let key = entries.iter().map(|e| e.key.as_str()).collect::<Vec<_>>().join("\n");
    if key == *told { return None; }
    *told = key;
    if entries.is_empty() { return Some(format!("{title}: none any more.")); }
    let more = format!("- and {} more: see list_operations", entries.len().saturating_sub(max));
    let mut lines: Vec<&str> = entries.iter().take(max).map(|e| e.text.as_str()).collect();
    if entries.len() > max { lines.push(&more); }
    Some(format!("{title}:\n{}", lines.join("\n")))
}

/// An operation at work: its ships (name, order, action of the moment) and what they left running. None when it is quiet.
fn place(name: &str, dir: &str, ships: &[(String, String, String)], shells: &[String]) -> Option<Entry> {
    if ships.is_empty() && shells.is_empty() { return None; }
    let list = |now: bool| {
        // The shells first: they last.
        let mut v: Vec<String> = shells.to_vec();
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
    Some(Entry { text: list(true), key: list(false) })
}

fn clock(db: &Db) -> impl Fn(i64) -> String + '_ { move |t| db.clock(t).unwrap_or_default() }

/// Every declared run as a line, with its operation. `here`: the operation of the ship who reads it.
pub fn run_lines(db: &Db, here: i64) -> anyhow::Result<Vec<(i64, String)>> {
    let (ships, ops, at) = (db.ships()?, db.operations()?, now());
    Ok(db.runs()?.iter().filter_map(|r| {
        let o = ops.iter().find(|o| o.id == r.op)?;
        let place = if o.id == here { "this operation".into() } else { op_name(o, &ships) };
        Some((r.op, run_line(r, &place, ship_name(&ships, r.ship), at, &clock(db))))
    }).collect())
}

/// The other operations with something going on.
fn work(app: &App, db: &Db, to: &Ship, here: &Operation) -> anyhow::Result<Vec<Entry>> {
    let ships = db.ships()?;
    let states = app.states.lock().unwrap().clone();
    let shells = app.shells.lock().unwrap().clone();
    let asked = app.asked.lock().unwrap().clone();
    let busy = app.busy.lock().unwrap().clone();
    let clock = clock(db);
    let mut out = vec![];
    for o in db.operations()?.iter().filter(|o| o.id != here.id) {
        // read_operation keeps a direct line private: that something runs there is told, what it is is not.
        let private = o.kind == "dm" && o.flagship != to.id;
        let who = |s: &Ship| if s.id == to.id { "you, in another session,".to_string() } else { format!("@{}", s.name) };
        let running: Vec<String> = ships.iter().flat_map(|s| {
            let (a, b) = shells.get(&(s.id, o.id)).cloned().unwrap_or_default();
            a.into_iter().chain(b).map(|x| format!("{} left running{} since {}", who(s),
                if private { " a shell".into() } else { format!(" \"{}\"", x.label) }, clock(x.since))).collect::<Vec<_>>()
        }).collect();
        // Closing an operation does not stop its shells: they still load the machine.
        let tasks = if o.status == "done" { None } else { Some(db.tasks(o.id)?) };
        let at_work: Vec<(String, String, String)> = tasks.iter().flat_map(|tasks| ships.iter().filter_map(|s| {
            let (state, action) = states.get(&(s.id, o.id))?;
            // Waiting for the Admiral's answer is no work; waiting for a permission is, also with a question of hers open.
            let k = (s.id, o.id);
            if !(matches!(state.as_str(), "thinking" | "working") || state == "waiting" && (!asked.contains(&k) || busy.contains(&k))) { return None; }
            if private { return Some((who(s), String::new(), String::new())); }
            let order = crate::agent::open_orders(tasks, s).first()
                .map(|t| crate::fleet::headline(t["summary"].as_str().unwrap_or(""), t["title"].as_str().unwrap_or(""))).unwrap_or_default();
            Some((who(s), order, action.clone()))
        }).collect::<Vec<_>>()).collect();
        let dir = if o.kind == "dm" { String::new() } else if o.workdir == here.workdir { " (same directory as here)".into() } else { format!(" ({})", o.workdir) };
        out.extend(place(&op_name(o, &ships), &dir, &at_work, &running));
    }
    Ok(out)
}

/// What is new to `to` since she was last told: the declared runs, and with `whole` what the other operations are at.
/// Empty when nothing is.
pub async fn news(app: &App, to: &Ship, here: &Operation, whole: bool) -> anyhow::Result<String> {
    let db = app.db.lock().await;
    let runs: Vec<Entry> = run_lines(&db, here.id)?.into_iter().map(|(_, l)| Entry { text: l.clone(), key: l }).collect();
    let work = if whole { Some(work(app, &db, to, here)?) } else { None };
    let parts: Vec<String> = {
        let mut all = app.told.lock().unwrap();
        let told = all.entry((to.id, here.id)).or_default();
        [changed("Declared runs, not to be disturbed", &runs, RUNS, &mut told.runs),
         work.and_then(|w| changed("Other operations at work", &w, PLACES, &mut told.work))].into_iter().flatten().collect()
    };
    if parts.is_empty() { return Ok(String::new()); }
    Ok(format!("ELSEWHERE IN ADMIRALTY (it is {}; plan usage: {})\n{}", db.clock(now())?, app.usage_line(), parts.join("\n")))
}

/// The ships who take the Admiral's orders and engage others: they get the whole picture with his messages.
pub fn commands(ship: &Ship, o: &Operation) -> bool {
    matches!(ship.role.as_str(), "flagship" | "battleship" | "escort-lead") || o.flagship == ship.id
}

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
    let elsewhere = news(app, me, &o, true).await?;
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
    fn entry(t: &str) -> Entry { Entry { text: t.into(), key: t.into() } }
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
        let mut told = String::new();
        assert_eq!(changed("Runs", &[], 3, &mut told), None);
        assert_eq!(changed("Runs", &[entry("- a")], 3, &mut told).as_deref(), Some("Runs:\n- a"));
        assert_eq!(changed("Runs", &[entry("- a")], 3, &mut told), None);
        assert_eq!(changed("Runs", &[entry("- a"), entry("- b")], 3, &mut told).as_deref(), Some("Runs:\n- a\n- b"));
        assert_eq!(changed("Runs", &[], 3, &mut told).as_deref(), Some("Runs: none any more."));
        assert_eq!(changed("Runs", &[], 3, &mut told), None);
        // As after a compaction, which forgets what she was told.
        told = Told::default().runs;
        assert!(changed("Runs", &[entry("- a")], 3, &mut told).is_some());
    }

    #[test]
    fn a_long_list_is_capped() {
        let many: Vec<Entry> = (0..9).map(|i| entry(&format!("- {i}"))).collect();
        assert_eq!(changed("Runs", &many, 2, &mut String::new()).as_deref(), Some("Runs:\n- 0\n- 1\n- and 7 more: see list_operations"));
        let e = place("#a", "", &vec![ship(&"é".repeat(500)); 9], &[]).unwrap();
        assert!(e.text.ends_with("; 5 more") && e.text.chars().count() < 600, "{}", e.text);
        assert_eq!(clip(&"é".repeat(500), 3), "ééé…");
    }

    #[test]
    fn an_operation_shows_its_work_and_not_every_action_is_news() {
        assert!(place("#a", "", &[], &[]).is_none());
        let shell = ["@Nagato left running \"Round 3 (~45 min)\" since 21:36".to_string()];
        let e = |action| place("#a", " (/x)", &[ship(action)], &shell).unwrap();
        assert_eq!(e("▶ cargo build").text, "- #a (/x): @Nagato left running \"Round 3 (~45 min)\" since 21:36; @Mutsu at work (Build it; now ▶ cargo build)");
        assert_eq!(e("▶ cargo build").key, e("📖 reads x").key);
        assert_ne!(e("").key, place("#a", " (/x)", &[ship("")], &[]).unwrap().key);
    }
}
