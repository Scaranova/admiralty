//! Slash commands. Direct ones are answered by the daemon and wake nobody. Standing orders are markdown files:
//! the built-in ones in commands/, the Admiral's own in ~/.config/admiralty/commands/ (same name: his wins).

use crate::caller::Caller;
use crate::db::{Operation, Ship};
use crate::elsewhere::clip;
use crate::{agent, context, App};
use serde_json::{json, Value};
use std::sync::Arc;

const BUILTIN: [(&str, &str); 7] = [
    ("sortie", include_str!("../commands/sortie.md")), ("plan", include_str!("../commands/plan.md")),
    ("bug", include_str!("../commands/bug.md")), ("recon", include_str!("../commands/recon.md")),
    ("council", include_str!("../commands/council.md")), ("debrief", include_str!("../commands/debrief.md")),
    ("night-watch", include_str!("../commands/night-watch.md")),
];

const DIRECT: [(&str, &str, &str); 12] = [
    ("help", "[command]", "this list, or the full text of one command"),
    ("status", "[all]", "where this operation stands, and its flagship's word on it; all: who is doing what, in every operation"),
    ("orders", "", "the order board of this channel"),
    ("recall", "<@Ship … | all>", "stop ships of this channel; they resume on their next order"),
    ("close", "[#operation … | all]", "close this operation, others, or all of them"),
    ("clear", "", "forget this conversation: messages, orders and the ships' context"),
    ("pause", "", "stop the whole fleet and save where it stands, e.g. before restarting the PC"),
    ("resume", "", "take up the work where /pause stopped it"),
    ("knowledge", "[query]", "what the ships learned about this channel's repository"),
    ("compact", "", "summarise the ships' context; the thread stays"),
    ("remember", "[--all] <fact>", "save a fact for this channel's repository, with --all for every one; yours alone"),
    ("forget", "<id>", "delete a fact of the shared knowledge and show its text; yours alone"),
];

/// The Admiral's alone: not for a process a ship started, whatever it claims to be.
// status: in an operation it speaks to the flagship in his name.
const HIS: [&str; 3] = ["remember", "forget", "status"];

const SCOUT_MODEL: &str = "haiku";

struct Template { name: String, description: String, usage: String, to: String, mode: String, opens: bool, hold: bool, body: String, raw: String, own: bool }

fn parse(name: &str, text: &str, own: bool) -> Template {
    let (head, body) = text.strip_prefix("---\n").and_then(|t| t.split_once("\n---")).unwrap_or(("", text));
    let get = |k: &str| head.lines().filter_map(|l| l.split_once(':')).find(|(a, _)| a.trim() == k)
        .map(|(_, v)| v.trim().to_string()).unwrap_or_default();
    Template { name: name.into(), description: get("description"), usage: get("usage"), to: get("to"), mode: get("mode"),
               opens: get("opens") == "operation", hold: get("hold") == "fleet", body: body.trim().into(), raw: text.trim().into(), own }
}

fn own_dir() -> std::path::PathBuf {
    if let Ok(d) = std::env::var("ADMIRALTY_COMMANDS") { return d.into(); }
    std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config/admiralty/commands")
}

fn templates() -> Vec<Template> {
    let mut v: Vec<Template> = BUILTIN.iter().map(|(n, t)| parse(n, t, false)).collect();
    let mut files: Vec<_> = std::fs::read_dir(own_dir()).into_iter().flatten().flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "md")).collect();
    files.sort();
    for p in files {
        let name = p.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
        // A direct command keeps its name; a file that cannot be typed as a command is not one.
        if split(&format!("/{name}")).is_none() || DIRECT.iter().any(|d| d.0 == name) { continue; }
        let Ok(text) = std::fs::read_to_string(&p) else { continue };
        let t = parse(&name, &text, true);
        match v.iter_mut().find(|x| x.name == name) { Some(x) => *x = t, None => v.push(t) }
    }
    v
}

/// "/name rest" → (name, rest); a path such as /home/x is no command.
pub fn split(text: &str) -> Option<(String, String)> {
    let t = text.trim().strip_prefix('/')?;
    let (name, rest) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
    let ok = name.starts_with(|c: char| c.is_ascii_alphabetic()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    ok.then(|| (name.to_lowercase(), rest.trim().to_string()))
}

/// For the chat's autocompletion.
pub fn list() -> Value {
    let mut v: Vec<Value> = DIRECT.iter().map(|(n, u, d)| json!({"name": n, "usage": u, "description": d})).collect();
    v.extend(templates().iter().map(|t| json!({"name": t.name, "usage": t.usage, "description": t.description})));
    json!(v)
}

fn notice(text: impl Into<String>) -> Value { json!({"ok": true, "notice": text.into()}) }
/// Nothing was done: the chat shows why and gives the text back.
fn refused(text: impl Into<String>) -> Value { json!({"ok": false, "notice": text.into()}) }

async fn caller(app: &App, peer: std::net::SocketAddr) -> Caller {
    let ships = app.pids.lock().unwrap().iter().map(|(seat, pid)| (*pid, *seat)).collect();
    let port = crate::addr().rsplit_once(':').and_then(|(_, p)| p.parse().ok()).unwrap_or(0);
    tokio::task::spawn_blocking(move || crate::caller::who(peer, port, &ships)).await.unwrap_or(Caller::Ship(None))
}

/// Whether the hub call in the name of `seat` (ship, operation) may be hers: not when it comes from another ship's
/// process, or from one of the daemon's that cannot be told. What no longer looks like a ship's passes (see the README).
pub async fn own_seat(app: &App, peer: std::net::SocketAddr, seat: (i64, i64)) -> bool {
    match caller(app, peer).await {
        Caller::Outside => true,
        Caller::Ship(s) => s == Some(seat),
    }
}

/// The refusal of a command the client at `peer` may not give; None when it may.
pub async fn barred(app: &App, name: &str, peer: std::net::SocketAddr) -> Option<Value> {
    if !HIS.contains(&name) { return None; }
    (caller(app, peer).await != Caller::Outside).then(|| refused(format!("`/{name}` is the Admiral's alone, and this request comes from a process a ship started, or one that cannot be told apart. Nothing was done: type it in Admiralty's own page.")))
}

/// Run a command typed in channel `op` (none on the home page).
pub async fn run(app: Arc<App>, name: &str, args: &str, op: Option<i64>, workdir: Option<String>) -> anyhow::Result<Value> {
    let channel = match op { Some(id) => app.db.lock().await.operation(id)?, None => None };
    if DIRECT.iter().any(|d| d.0 == name) { return direct(&app, name, args, channel).await; }
    let Some(t) = templates().into_iter().find(|t| t.name == name) else {
        return Ok(refused(format!("Unknown command `/{name}`. Type `/help` for the list.")));
    };
    if args.is_empty() && t.usage.starts_with('<') { return Ok(refused(format!("Usage: `/{} {}`", t.name, t.usage))); }
    order(app, t, args, channel, workdir).await
}

// ---------- direct commands

async fn direct(app: &Arc<App>, name: &str, args: &str, channel: Option<Operation>) -> anyhow::Result<Value> {
    match name {
        "help" => return Ok(notice(help(args))),
        // In an operation: that one. `all`, the home page and a direct line: every operation.
        "status" => return Ok(notice(match channel {
            Some(o) if o.kind == "op" && !args.eq_ignore_ascii_case("all") => how_is_it_going(app, &o).await?,
            _ => status(app).await?,
        })),
        "pause" => return Ok(notice(crate::pause::pause(app).await?)),
        "resume" => return Ok(notice(crate::pause::resume(app).await?)),
        "close" => return close(app, args, channel).await,
        _ => {}
    }
    let Some(o) = channel else { return Ok(refused(format!("`/{name}` works inside an operation or a direct line."))) };
    Ok(match name {
        "orders" => notice(orders(app, &o).await?),
        "knowledge" => notice(crate::knowledge::list(app, o.id, args).await?),
        "remember" => crate::knowledge::by_hand(app, &o.workdir, args).await?.map_or_else(refused, notice),
        "forget" => crate::knowledge::strike(app, args).await?.map_or_else(refused, notice),
        "recall" => recall(app, args, &o).await?,
        "clear" => { crate::clear_operation(app, o.id).await?; json!({"ok": true}) }
        _ => if crate::compact_operation(app, o.id).await? { json!({"ok": true}) } else { refused("Nothing to compact here.") },
    })
}

fn help(which: &str) -> String {
    let which = which.trim_start_matches('/').to_lowercase();
    let all = templates();
    if !which.is_empty() {
        if let Some(t) = all.iter().find(|t| t.name == which) {
            return format!("**/{}** {}\n{}\n```\n{}\n```", t.name, t.usage, t.description, t.raw);
        }
        return match DIRECT.iter().find(|d| d.0 == which) {
            Some((n, u, d)) => format!("**/{n}** {u}\n{d}"),
            None => format!("Unknown command `/{which}`."),
        };
    }
    let line = |n: &str, u: &str, d: &str| format!("- **/{n}** {u}{}{d}", if u.is_empty() { "— " } else { " — " });
    let mut s = vec!["**Direct commands** (no ship is woken, except by /status in an operation, /compact and /resume)".to_string()];
    s.extend(DIRECT.iter().map(|(n, u, d)| line(n, u, d)));
    s.push("**Standing orders**".into());
    s.extend(all.iter().filter(|t| !t.own).map(|t| line(&t.name, &t.usage, &t.description)));
    s.push("**Your own**".into());
    s.extend(all.iter().filter(|t| t.own).map(|t| line(&t.name, &t.usage, &t.description)));
    s.push(format!("Add or replace one with a file `{}/name.md`; `/help plan` shows a model.", own_dir().display()));
    s.join("\n")
}

async fn status(app: &App) -> anyhow::Result<String> {
    let db = app.db.lock().await;
    let (ships, states) = (db.ships()?, app.states.lock().unwrap().clone());
    let runs = crate::elsewhere::run_lines(&db, 0)?;
    let mut s = vec![];
    for o in db.operations()?.into_iter().filter(|o| o.status != "done") {
        let here: Vec<_> = ships.iter().filter_map(|x| states.get(&(x.id, o.id)).map(|st| (x, st))).collect();
        if o.kind == "dm" && here.iter().all(|(_, st)| matches!(st.0.as_str(), "standby" | "docked")) && !ships.iter().any(|x| app.shells_line(x.id, o.id).is_some()) && !runs.iter().any(|r| r.0 == o.id) { continue; }
        let open = db.tasks(o.id)?.iter().filter(|t| t["status"] != "done").count();
        s.push(format!("**{}**{}", if o.kind == "dm" { format!("Direct line {}", o.name) } else { format!("#{}", o.name) },
                       if open > 0 { format!(" · {open} open order{}", if open > 1 { "s" } else { "" }) } else { String::new() }));
        if here.is_empty() { s.push("- no ship has sailed since the application started".into()); }
        for (x, (st, detail)) in here {
            let st = match st.as_str() { "waiting" => "**awaits you**", "working" => "in action", other => other };
            s.push(format!("- @{}: {st}{}", x.name, if detail.is_empty() { String::new() } else { format!(" · {detail}") }));
            if let Some(t) = crate::lookout::trouble(app, (x.id, o.id)) { s.push(format!("  - ⚠ {t}")); }
        }
        for x in &ships { if let Some(l) = app.shells_line(x.id, o.id) { s.push(format!("- @{}: {l}", x.name)); } }
        s.extend(runs.iter().filter(|r| r.0 == o.id).map(|r| r.1.clone()));
    }
    let plan = format!("{}**Supervision**: {}\n**Plan usage**: {}", paused_line(app), crate::supervision::line(app), app.usage_line());
    let plan = format!("{plan}\n{}", crate::version());
    Ok(if s.is_empty() { format!("No operation under way.\n\n{plan}") } else { format!("{}\n\n{plan}", s.join("\n")) })
}

fn paused_line(app: &App) -> &'static str {
    if app.paused_at().is_some() { "⏸ **Fleet paused**: `/resume` takes up the work.\n" } else { "" }
}

/// What `/status` asks the flagship, as the chat shows it.
const QUESTION: &str = "So, how is it going?";

/// The recap of an operation and, when it is open, the question to its flagship, with the recap in it.
async fn how_is_it_going(app: &Arc<App>, o: &Operation) -> anyhow::Result<String> {
    let recap = recap(app, o).await?;
    let flagship = app.db.lock().await.ship(o.flagship)?;
    let Some(flagship) = flagship.filter(|_| o.status != "done") else { return Ok(recap) };
    let waits = if app.paused_at().is_some() { " once the fleet resumes" }
        else if app.busy.lock().unwrap().contains(&(flagship.id, o.id)) { " when her turn ends: she is at work" } else { "" };
    let sent = format!("{QUESTION}\n\n(Asked with /status. Say where the operation stands, what is done, what is under way, what comes next \
and what you need from me: a few lines, plain words, from what you know. No tools unless you really need one, and give no orders. The \
recap below was just taken, so no fleet_status. This answers no question of yours.)\n\n{recap}");
    // Not give_order: an order of the Admiral's closes her open questions and lifts a plan-only hold; asking how it goes does neither.
    app.post(o.id, "admiral", "text", QUESTION).await;
    crate::deliver(app.clone(), flagship.clone(), o.id, "Admiral", &sent).await?;
    Ok(format!("{recap}\n\n@{} is asked how it is going and answers in the channel{waits}.", flagship.name))
}

/// Where one operation stands, from the database and memory: no model is called.
async fn recap(app: &App, o: &Operation) -> anyhow::Result<String> {
    // Read before the database is locked.
    let asked: Vec<(i64, i64)> = app.pending.lock().await.iter().filter(|(_, p)| p.1 == o.id && p.4.is_none()).map(|(id, p)| (*id, p.2)).collect();
    let states = app.states.lock().unwrap().clone();
    let db = app.db.lock().await;
    let (ships, tasks, msgs, now) = (db.ships()?, db.tasks(o.id)?, db.messages(o.id)?, crate::now());
    let mut s = vec![format!("**#{}**{}", o.name, if o.status == "done" { " · closed" } else { "" })];
    for (x, v) in ships.iter().zip(crate::fleet::roster(app, &db, o.id, &states)?) {
        if v["in_operation"] != true && db.session(x.id, o.id)?.is_none() { continue; }
        let state = match v["state"].as_str() { Some("waiting") => "waiting", Some("thinking" | "working") => "working", _ => "standing by" };
        let open = crate::agent::open_orders(&tasks, x);
        let order = open.iter().find(|t| crate::fleet::under_way(t)).or_else(|| open.first());
        let mut line = format!("- @{}: {state}", x.name);
        let doing = v["doing"].as_str().filter(|_| state != "standing by");
        if let Some(d) = doing { line += &format!(" · {}", clip(d, 80)); }
        if let Some(t) = order { line += &format!(" · order {}{}", t["id"], doing.map_or_else(|| format!(": {}", clip(t["title"].as_str().unwrap_or(""), 80)), |_| String::new())); }
        // Since her order was taken up; without one, since her turn began.
        let since = order.and_then(|t| t["started"].as_i64()).filter(|at| *at > 0).map(|at| (now - at).max(0) / 1000)
            .or_else(|| app.meters.lock().unwrap().get(&(x.id, o.id)).and_then(|m| m.began).filter(|_| state != "standing by").map(|b| b.elapsed().as_secs() as i64));
        if let Some(t) = since { line += &format!(" · for {}", lasted(t)); }
        line += &format!(" · {}", v["model"].as_str().unwrap_or(&x.model));
        if let Some(t) = v["think"].as_str() { line += &format!(", effort {t}"); }
        if let Some(l) = v["shells"].as_str() { line += &format!(" · {l}"); }
        if let Some(t) = v["trouble"].as_str() { line += &format!(" · ⚠ {t}"); }
        s.push(line);
    }
    if s.len() == 1 { s.push("- no ship has joined yet".into()); }
    let done = tasks.iter().filter(|t| t["status"] == "done").count();
    let going = tasks.iter().filter(|t| crate::fleet::under_way(t)).count();
    s.push(format!("**Orders**: {done} done, {going} under way, {} waiting", tasks.len() - done - going));
    let name = |id: i64| ships.iter().find(|x| x.id == id).map_or("?", |x| x.name.as_str());
    let card = |id: i64, key: &str| msgs.iter().find(|m| m.id == id).and_then(|m| serde_json::from_str::<Value>(&m.body).ok())
        .map_or_else(String::new, |v| clip(v[key].as_str().unwrap_or(""), 120));
    let mut waiting: Vec<String> = db.questions()?.iter().filter(|q| q.op == o.id)
        .map(|q| format!("- question of @{}: {}", name(q.ship), card(q.id, "question"))).collect();
    // A permission request is known by the number of its request, which its message holds.
    waiting.extend(asked.iter().map(|(id, ship)| {
        let what = msgs.iter().filter(|m| m.kind == "permission").filter_map(|m| serde_json::from_str::<Value>(&m.body).ok())
            .find(|v| v["id"] == *id).map_or_else(String::new, |v| clip(v["summary"].as_str().unwrap_or(""), 120));
        format!("- permission for @{}: {what}", name(*ship))
    }));
    if waiting.is_empty() { s.push("**Waiting for you**: nothing".into()); }
    else { s.push("**Waiting for you**:".into()); s.extend(waiting); }
    let runs: Vec<String> = crate::elsewhere::run_lines(&db, o.id)?.into_iter().filter(|r| r.0 == o.id).map(|r| r.1).collect();
    if !runs.is_empty() { s.push("**Declared runs**:".into()); s.extend(runs); }
    s.push(format!("{}**Plan usage**: {} · {}", paused_line(app), app.usage_line(), crate::version()));
    Ok(s.join("\n"))
}

fn lasted(secs: i64) -> String {
    match secs / 60 { 0 => "under a minute".into(), m @ 1..=59 => format!("{m} min"), m => format!("{}h{:02}", m / 60, m % 60) }
}

async fn orders(app: &App, o: &Operation) -> anyhow::Result<String> {
    let tasks = app.db.lock().await.tasks(o.id)?;
    if tasks.is_empty() { return Ok("No order on the board.".into()); }
    let t = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    Ok(tasks.iter().map(|x| format!("- {} {}. {}{}{}{}", match x["status"].as_str() { Some("done") => "✅", Some("waiting") => "⏳", _ if crate::fleet::under_way(x) => "▶", _ => "○" },
        x["id"], t(x, "title"), if t(x, "assignee").is_empty() { String::new() } else { format!(" → @{}", t(x, "assignee")) },
        if x["status"] == "waiting" { format!(" (after {})", t(x, "after")) } else { String::new() },
        if t(x, "note").is_empty() { String::new() } else { format!(" · {}", t(x, "note")) })).collect::<Vec<_>>().join("\n"))
}

async fn recall(app: &Arc<App>, args: &str, o: &Operation) -> anyhow::Result<Value> {
    let ships = app.db.lock().await.ships()?;
    let running: Vec<i64> = app.pids.lock().unwrap().keys().filter(|k| k.1 == o.id).map(|k| k.0).collect();
    let wanted: Vec<String> = args.split([' ', ',']).filter(|w| !w.is_empty()).map(|w| w.trim_start_matches('@').to_lowercase()).collect();
    if wanted.is_empty() { return Ok(refused("Usage: `/recall @Ship …` or `/recall all`")); }
    let all = wanted.iter().any(|w| w == "all");
    if let Some(bad) = wanted.iter().find(|w| *w != "all" && !ships.iter().any(|s| s.name.to_lowercase() == **w)) {
        return Ok(refused(format!("No ship is called {bad}: nobody was recalled.")));
    }
    let targets: Vec<&Ship> = ships.iter().filter(|s| running.contains(&s.id) && (all || wanted.contains(&s.name.to_lowercase()))).collect();
    if targets.is_empty() { return Ok(notice("No such ship is running here.")); }
    for s in targets { let _ = crate::recall_ship(app.clone(), o.id, s.id, "the Admiral").await.map_err(|e| anyhow::anyhow!(e.1))?; }
    Ok(json!({"ok": true}))
}

async fn close(app: &Arc<App>, args: &str, channel: Option<Operation>) -> anyhow::Result<Value> {
    let open: Vec<Operation> = app.db.lock().await.operations()?.into_iter().filter(|o| o.kind == "op" && o.status != "done").collect();
    let wanted: Vec<String> = args.split([' ', ',']).filter(|w| !w.is_empty()).map(|w| w.trim_start_matches('#').to_lowercase()).collect();
    let targets: Vec<Operation> = if wanted.is_empty() {
        match channel {
            Some(o) if o.kind == "op" => vec![o],
            _ => return Ok(refused("Which one? `/close #operation …` or `/close all`. A direct line is emptied with `/clear`.")),
        }
    } else if wanted == ["all"] { open } else {
        if let Some(bad) = wanted.iter().find(|w| !open.iter().any(|o| o.name.to_lowercase() == **w)) {
            return Ok(refused(format!("No open operation is called #{bad}: nothing was closed.")));
        }
        open.into_iter().filter(|o| wanted.contains(&o.name.to_lowercase())).collect()
    };
    if targets.is_empty() { return Ok(notice("No operation is open.")); }
    for o in &targets {
        crate::stop_ships(app, o.id).await?;
        app.db.lock().await.set_operation_status(o.id, "done")?;
    }
    app.emit(json!({"kind": "operations"}));
    Ok(notice(format!("Closed: {}.", targets.iter().map(|o| format!("`{}`", o.name)).collect::<Vec<_>>().join(", "))))
}

// ---------- standing orders

/// $ARGUMENTS and $CHAT, in one pass: what they bring in is never expanded again.
fn fill(body: &str, args: &str, chat: &str) -> String {
    let mut out = String::new();
    let mut rest = body;
    while let Some(i) = rest.find('$') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if let Some(r) = rest.strip_prefix("$ARGUMENTS") { out.push_str(args); rest = r; }
        else if let Some(r) = rest.strip_prefix("$CHAT") { out.push_str(chat); rest = r; }
        else { out.push('$'); rest = &rest[1..]; }
    }
    out + rest
}

async fn order(app: Arc<App>, t: Template, args: &str, channel: Option<Operation>, workdir: Option<String>) -> anyhow::Result<Value> {
    let typed = format!("/{} {args}", t.name).trim_end().to_string();
    let talk = context::chat(&app, channel.as_ref()).await?;
    let mut sent = fill(&t.body, args, &talk);
    if !args.is_empty() && !t.body.contains("$ARGUMENTS") { sent.push_str(&format!("\n\n{args}")); }
    if t.mode == "recon" {
        let dir = channel.as_ref().map(|o| o.workdir.clone()).or(workdir).filter(|w| !w.is_empty()).unwrap_or_else(|| app.home.clone());
        let Some(o) = channel else {
            // On the home page there is no channel to post in: the answer comes back to the page.
            let sent = format!("{}\n\n{sent}", context::officer(&app, None, None).await?);
            return Ok(match agent::one_shot(&app, None, SCOUT_MODEL, &dir, &[], sent).await { Ok(a) => notice(a), Err(e) => refused(format!("The scout failed: {e}")) });
        };
        app.post(o.id, "admiral", "text", &typed).await;
        tokio::spawn(recon(app, o, dir, sent));
        return Ok(json!({"ok": true}));
    }
    // An order that engages the fleet gets its own operation unless it was given inside one.
    let o = match channel {
        Some(o) if !(t.opens && o.kind == "dm") => o,
        None if !t.opens => return Ok(refused(format!("`/{}` works inside an operation or a direct line.", t.name))),
        from => {
            if let Some(d) = &from {
                if t.mode != "council" && talk != "(none)" {
                    sent.push_str(&format!("\n\nThis comes from the Admiral's direct line with {}. Its last messages, for context:\n{talk}", d.name));
                }
            }
            let dir = from.map(|d| d.workdir).or(workdir);
            let id = crate::new_channel(&app, dir, None, None, None, args).await?;
            app.db.lock().await.operation(id)?.ok_or_else(|| anyhow::anyhow!("operation lost"))?
        }
    };
    let id = o.id;
    if t.mode == "council" {
        app.post(id, "admiral", "text", &typed).await;
        tokio::spawn(council(app, o, args.to_string(), sent));
    } else {
        let to = match t.to.as_str() {
            "" => None,
            "flagship" => Some(o.flagship),
            other => {
                let w = other.trim_start_matches('@').to_lowercase();
                let ships = app.db.lock().await.ships()?;
                let Some(s) = ships.iter().find(|s| s.name.to_lowercase() == w).or_else(|| ships.iter().find(|s| s.role == w)) else {
                    return Ok(refused(format!("`/{}` is addressed to \"{other}\", which is neither a ship nor a role.", t.name)));
                };
                Some(if o.kind == "dm" { o.flagship } else { s.id })
            }
        };
        // Before she can read the order, whose first act is to write the plan.
        if t.name == "night-watch" {
            let n = crate::night_watch::begin(&app, to.unwrap_or(o.flagship), id).await?;
            sent.push_str(&format!("\n\nThis watch's plan is number {n} (`plan` of night_watch_plan)."));
        }
        crate::give_order(app.clone(), id, &typed, &sent, "Admiral", to).await.map_err(|e| anyhow::anyhow!(e.1))?;
        if t.hold {
            app.held.lock().unwrap().insert(id);
            app.db.lock().await.await_go(id)?;
        }
    }
    Ok(json!({"ok": true, "id": id}))
}

/// Show a ship at work for a one-shot answer, unless her own session already runs here.
async fn show(app: &App, ship: &Ship, op: i64, state: &str, detail: &str) {
    if !app.procs.lock().await.contains_key(&(ship.id, op)) { app.state(ship.id, op, state, detail); }
}

/// Where the ships of an operation may be working outside its directory: their worktrees, and the temporary folder.
fn work_dirs(app: &App, op: i64) -> Vec<String> {
    let mut v: Vec<String> = app.worktrees.lock().unwrap().iter().filter(|(k, _)| k.1 == op).map(|(_, d)| d.clone()).collect();
    v.push(std::env::temp_dir().to_string_lossy().into_owned());
    v
}

async fn recon(app: Arc<App>, o: Operation, dir: String, prompt: String) {
    let Ok(ships) = app.db.lock().await.ships() else { return };
    let busy: Vec<i64> = app.procs.lock().await.keys().filter(|k| k.1 == o.id).map(|k| k.0).collect();
    // On a direct line its own ship answers; elsewhere a destroyer, a free one if possible.
    let scout = if o.kind == "dm" { ships.iter().find(|s| s.id == o.flagship) } else {
        let mut d = ships.iter().filter(|s| s.role == "destroyer");
        d.clone().find(|s| !busy.contains(&s.id)).or_else(|| d.next())
    };
    let Some(scout) = scout else { return };
    let Ok(situation) = context::officer(&app, Some(scout), Some(&o)).await else { return };
    show(&app, scout, o.id, "thinking", "recon").await;
    let answer = agent::one_shot(&app, Some(o.id), SCOUT_MODEL, &dir, &work_dirs(&app, o.id), format!("{situation}\n\n{prompt}")).await;
    show(&app, scout, o.id, "docked", "").await;
    match answer {
        Ok(a) => app.post_aside(o.id, scout.id, &a).await,
        Err(e) => { app.post(o.id, "system", "text", &format!("The recon failed: {e}")).await; }
    }
}

async fn council(app: Arc<App>, o: Operation, question: String, prompt: String) {
    let Ok(ships) = app.db.lock().await.ships() else { return };
    let officers: Vec<&Ship> = ships.iter().filter(|s| s.role == "carrier").take(2).collect();
    app.post(o.id, "system", "text", &format!("🏛 Council: {} answer separately, then the flagship confronts their opinions.",
        officers.iter().map(|s| format!("@{}", s.name)).collect::<Vec<_>>().join(" and "))).await;
    let runs = officers.iter().map(|s| { let (app, o, p) = (&app, &o, prompt.clone()); async move {
        let p = match context::officer(app, Some(s), Some(o)).await { Ok(c) => format!("{c}\n\n{p}"), Err(_) => p };
        show(app, s, o.id, "thinking", "council").await;
        let r = agent::one_shot(app, Some(o.id), &s.model, &o.workdir, &work_dirs(app, o.id), p).await;
        show(app, s, o.id, "docked", "").await;
        match &r {
            Ok(a) => app.post_aside(o.id, s.id, a).await,
            Err(e) => { app.post(o.id, "system", "text", &format!("@{} gave no opinion: {e}", s.name)).await; }
        }
        r.ok().map(|a| format!("## {}\n{a}", s.name))
    }});
    let opinions: Vec<String> = futures::future::join_all(runs).await.into_iter().flatten().collect();
    if opinions.is_empty() { app.post(o.id, "system", "text", "The council failed: no opinion was given.").await; return; }
    let sent = format!("COUNCIL on: {question}\n\nOpinions, given separately{}:\n\n{}\n\nConfront them; engage no ship. Where they agree, \
say if the agreement is well founded. Where they differ, settle it by checking the facts yourself, not by averaging. Then give the \
Admiral, in at most 15 lines: your recommendation, what decided it, the remaining risk, and what is still unknown.",
        if opinions.len() < officers.len() { " (one officer failed to answer: say so)" } else { "" }, opinions.join("\n\n"));
    if let Err(e) = crate::give_order(app.clone(), o.id, "", &sent, "Admiral", Some(o.flagship)).await {
        app.post(o.id, "system", "text", &format!("The flagship could not be reached: {}", e.1)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_commands_are_split() {
        assert_eq!(split("/Sortie  do it\nnow"), Some(("sortie".into(), "do it\nnow".into())));
        assert_eq!(split("/status"), Some(("status".into(), String::new())));
        for s in ["/home/x is full", "status", "/", "/ x", "a /status", "/-x"] { assert_eq!(split(s), None, "{s}"); }
    }

    #[test]
    fn arguments_are_not_expanded_twice() {
        assert_eq!(fill("a $ARGUMENTS b $CHAT c $X", "$CHAT", "$ARGUMENTS"), "a $CHAT b $ARGUMENTS c $X");
    }

    #[test]
    fn builtin_orders_are_complete() {
        for (n, t) in BUILTIN {
            let t = parse(n, t, false);
            assert!(!t.description.is_empty() && !t.body.is_empty() && !t.body.contains("---"), "{n}");
            assert!(t.body.contains("$ARGUMENTS"), "{n}");
            assert!(!DIRECT.iter().any(|d| d.0 == n), "{n}");
        }
        assert!(parse("plan", BUILTIN[1].1, false).hold);
    }

    #[tokio::test]
    async fn the_recap_is_of_one_operation() {
        let app = crate::open_app(":memory:", String::new()).unwrap();
        let (o, here) = {
            let db = app.db.lock().await;
            let ships = db.ships().unwrap();
            let here = (ships[0].clone(), ships[1].clone());
            let id = db.create_operation("alpha", "op", here.0.id, "/tmp").unwrap();
            let other = db.create_operation("bravo", "op", here.0.id, "/tmp").unwrap();
            let order = db.add_task(id, "sink the bug", "", &here.1.name, &here.0.name, "", "", "").unwrap();
            db.start_task(id, order, crate::now() - 125_000).unwrap();
            db.add_task(id, "next", "", "", &here.0.name, "", "", "").unwrap();
            db.add_task(other, "elsewhere", "", "", &here.0.name, "", "", "").unwrap();
            let q = db.add_message(id, &here.0.id.to_string(), "question", r#"{"question":"Merge it?"}"#, 0, 0).unwrap().id;
            db.add_question(q, id, here.0.id, None, "").unwrap();
            db.add_run(id, here.1.id, "timed run", "builds", crate::now(), crate::now() + 60_000).unwrap();
            db.add_run(other, here.1.id, "not this one", "builds", crate::now(), crate::now() + 60_000).unwrap();
            (db.operation(id).unwrap().unwrap(), here)
        };
        app.state(here.0.id, o.id, "standby", "");
        app.state(here.1.id, o.id, "working", "Bash: cargo test");
        app.set_model((here.1.id, o.id), "haiku");
        let got = recap(&app, &o).await.unwrap();
        for want in [format!("- @{}: standing by · {}", here.0.name, here.0.model), format!("- @{}: working · Bash: cargo test · order 1 · for 2 min · haiku", here.1.name),
                     "**Orders**: 0 done, 1 under way, 1 waiting".into(), format!("- question of @{}: Merge it?", here.0.name), "timed run".into(), "**Plan usage**".into()] {
            assert!(got.contains(&want), "{want}\n{got}");
        }
        assert!(!got.contains("bravo") && !got.contains("not this one") && got.lines().filter(|l| l.starts_with("- @")).count() == 2, "{got}");
    }
}
