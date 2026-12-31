//! The fleet hub: a stdio MCP server, one per ship process (`admiralty mcp <ship> <op>`).
//! Its tools reach the daemon's /api/hub endpoints; the daemon routes and records.

use serde_json::{json, Value};
use std::io::{BufRead, Read, Write};
use std::net::TcpStream;



/// Minimal blocking HTTP POST of JSON to the daemon.
fn post(path: &str, body: &Value) -> Value {
    let b = body.to_string();
    let go = || -> std::io::Result<Value> {
        let mut s = TcpStream::connect(crate::local_addr())?;
        let key = std::env::var(crate::guard::HUB_ENV).unwrap_or_default();
        write!(s, "POST {path} HTTP/1.1\r\nHost: {}\r\n{}: {key}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}",
               crate::local_addr(), crate::guard::HUB_HEADER, b.len())?;
        let mut r = String::new();
        s.read_to_string(&mut r)?;
        let body = r.split_once("\r\n\r\n").map(|x| x.1).unwrap_or("");
        Ok(serde_json::from_str(body).unwrap_or(json!({"error": body})))
    };
    go().unwrap_or_else(|e| json!({"error": e.to_string()}))
}

/// `flagship`: with the tool only she can use.
fn tools(flagship: bool) -> Value { tools_for(flagship, crate::switches::on(crate::switches::LADDER)) }

fn tools_for(flagship: bool, ladder: bool) -> Value {
    let s = |props: Value, req: &[&str]| json!({"type": "object", "properties": props, "required": req});
    let summary = || json!({"type": "string", "description": "headline of the order for the board, at most 8 words (e.g. \"Fix the login redirect\")"});
    let effort = || json!({"type": "string", "enum": crate::models::EFFORTS,
        "description": "model the order is worked on: light = Haiku (lookups, mechanical edits), standard = Sonnet (code, tests, long checkable work), deep = Opus or the ship's own top model (hard design, bugs). Omit it on a board order to run that on her own model, on a message to follow the work she is on."});
    // With the ladder, what an order of the board says is where it may end, not where it starts.
    let order_effort = || if !ladder { effort() } else { json!({"type": "string", "enum": crate::models::EFFORTS,
        "description": "the strongest model the order may climb to: light = Haiku (lookups, mechanical edits), standard = Sonnet (code, tests, long checkable work), deep = Opus or the ship's own top model (hard design, bugs). She starts on her own model, at most one step under it, and climbs when she is stuck or full reviews keep finding faults; with think xhigh or max she starts on it. Omit it to run the order on her own model."}) };
    let think = || json!({"type": "string", "enum": crate::models::THINKS,
        "description": "how hard the assignee thinks, apart from the model: low = fast (mechanical, obvious), medium = ordinary, high = careful (subtle logic, reviews), xhigh/max = the hardest bugs, proofs, security. Omit to follow effort (light→low, standard→medium, deep→high)."});
    let few = crate::switches::on(crate::switches::NAMED_NO_START);
    let (order_calls, post_calls) = if few {
        ("only the ships the order begins with (@Name, @Name: …) are called in besides, the flagship assigns the others", "or the ships it begins with (@Name: …)")
    } else { ("ships named with @Name in the order are called in", "or the ships @mentioned in it") };
    let mut all = json!([
        {"name": "send_message", "description": "Send a message to another ship of the fleet (by name) in this operation; she joins it if needed and receives it as an order or report. Use for handoffs, questions, results. No small talk.",
         "inputSchema": s(json!({"to": {"type": "string"}, "text": {"type": "string"}, "effort": effort(), "think": think()}), &["to", "text"])},
        {"name": "set_effort", "description": "Set how hard a ship thinks from her next turn on (low, medium, high, xhigh, max): yourself by default; another ship (name) if you are the flagship or a battleship. Lower it for routine work or when the Admiral's plan usage runs high (see fleet_status), raise it before subtle work. It goes before what her open orders asked for, until a new order asks for an effort.",
         "inputSchema": s(json!({"think": think(), "name": {"type": "string", "description": "another ship's name; omit for yourself"}}), &["think"])},
        {"name": "fleet_status", "description": "Ships in this operation, their state and working directory (worktree), and the whole fleet roster. trouble: why a ship may be stuck; minutes_without_sign: since when a ship in a turn has shown nothing (over 10: look closer).",
         "inputSchema": s(json!({}), &[])},
        {"name": "post_task", "description": "Add an order to this operation's board, optionally assigned to a ship (she is told). With `after` (order ids) it waits and is handed over automatically when those are done.",
         "inputSchema": s(json!({"title": {"type": "string", "description": "the whole order, as the ship must receive it"}, "summary": summary(),
                                 "assignee": {"type": "string"}, "effort": order_effort(), "think": think(),
                                 "after": {"type": "array", "items": {"type": "integer"}}}), &["title", "summary"])},
        {"name": "post_tasks", "description": "Post several orders at once (each with title, assignee, optional after): one call to dispatch a whole plan, posted whole or not at all. Prefer it over several post_task.",
         "inputSchema": s(json!({"tasks": {"type": "array", "items": {"type": "object", "properties": {
             "title": {"type": "string"}, "summary": summary(), "assignee": {"type": "string"}, "effort": order_effort(), "think": think(), "after": {"type": "array", "items": {"type": "integer"}}},
             "required": ["title", "summary"]}}}), &["tasks"])},
        {"name": "reassign_task", "description": "Give an open order to another ship (she is told).",
         "inputSchema": s(json!({"id": {"type": "integer"}, "assignee": {"type": "string"}}), &["id", "assignee"])},
        {"name": "broadcast", "description": "One message to every ship of this operation, or to one role (battleship, escort, destroyer, carrier). Cheaper than several send_message.",
         "inputSchema": s(json!({"text": {"type": "string"}, "role": {"type": "string"}}), &["text"])},
        {"name": "set_brief", "description": "Set this operation's brief: objective, key decisions, paths, constraints. Ships joining later get it instead of the whole history; keep it short and current.",
         "inputSchema": s(json!({"text": {"type": "string"}}), &["text"])},
        {"name": "list_tasks", "description": "This operation's task board: headlines, and your own open orders in full. With id: that one order in full.",
         "inputSchema": s(json!({"id": {"type": "integer"}}), &[])},
        {"name": "complete_task", "description": "Mark a task done with a short note.",
         "inputSchema": s(json!({"id": {"type": "integer"}, "note": {"type": "string"}}), &["id"])},
        {"name": "declare_run", "description": "Before you start work that must not be disturbed (a benchmark, timed runs, a long job on the GPU): the ships of every operation are told, so that they warn the Admiral before they disturb it. Nothing is blocked. The answer says what is going on elsewhere now.",
         "inputSchema": s(json!({"what": {"type": "string", "description": "what runs, one line"},
                                 "disturbed_by": {"type": "string", "description": "what others must not do meanwhile, e.g. \"builds, tests, browsers, a restart of the daemon\""},
                                 "minutes": {"type": "integer", "description": "how long it will still take, your estimate"},
                                 "id": {"type": "integer", "description": "a run declared before in this operation, to correct it (e.g. it takes longer)"}}), &["what", "disturbed_by", "minutes"])},
        {"name": "end_run", "description": "A declared run is over, or given up: the ships are told. It never ends by itself, except with its operation.",
         "inputSchema": s(json!({"id": {"type": "integer", "description": "omit it when this operation has only one"}}), &[])},
        {"name": "lock_file", "description": "Reserve a file before editing it so no other ship edits it at the same time. Returns who holds it if taken.",
         "inputSchema": s(json!({"path": {"type": "string"}}), &["path"])},
        {"name": "unlock_file", "description": "Release a file you reserved.", "inputSchema": s(json!({"path": {"type": "string"}}), &["path"])},
        {"name": "recall", "description": "What the fleet already learned about this repository (where things are, how to build and test, traps), best matches first, each marked fresh or stale. Call it before exploring.",
         "inputSchema": s(json!({"query": {"type": "string"}}), &["query"])},
        {"name": "remember", "description": "Record a fact about this repository that other ships would otherwise have to rediscover: one short, precise statement, with the files it rests on (it is shown as stale once they change).",
         "inputSchema": s(json!({"fact": {"type": "string"}, "files": {"type": "array", "items": {"type": "string"}}}), &["fact", "files"])},
        {"name": "forget_fact", "description": "Delete a fact recall returned that is wrong.", "inputSchema": s(json!({"id": {"type": "integer"}}), &["id"])},
        {"name": "prove_fix", "description": "Prove a bug fix: the daemon runs the test command in clean checkouts of red (the commit with the new test, before the fix) and green (with the fix, default HEAD). Proven when it fails on red and passes on green. Answers at once; the verdict comes back as a report.",
         "inputSchema": s(json!({"test": {"type": "string", "description": "shell command run at the repository root, e.g. cargo test name"},
                                 "red": {"type": "string"}, "green": {"type": "string"}}), &["test", "red"])},
        {"name": "send_file", "description": "Send the Admiral a file from this machine: it appears in the chat with a download button; a PNG, JPEG, GIF, WebP or AVIF picture is shown in the chat itself (the Admiral can open it full screen), so use it to show screenshots, charts and diagrams. A copy is taken now. For a directory or several files, send one archive. Credentials, keys, hidden files and files outside your working folders, the output folder and /tmp are refused, wherever a link leads; never put a secret in an archive.",
         "inputSchema": s(json!({"path": {"type": "string", "description": "absolute, or relative to your working directory"},
                                 "paths": {"type": "array", "items": {"type": "string"}, "description": "several files (up to 10) in ONE message, e.g. a set of screenshots shown together; use instead of path"},
                                 "note": {"type": "string", "description": "one short line on what it is"},
                                 "pin": {"type": "boolean", "description": "pin it at once (a milestone screenshot, a key result)"}}), &[])},
        {"name": "pin_message", "description": "Pin a message of this operation so the Admiral finds it again in the pin panel: your latest message (text or file) unless you give its number. Pin milestones, key results and screenshots of progress, not chatter.",
         "inputSchema": s(json!({"message": {"type": "integer", "description": "a message number (from list_pins or send_file); omit for your latest"}}), &[])},
        {"name": "unpin_message", "description": "Unpin a message of this operation (numbers in list_pins).",
         "inputSchema": s(json!({"message": {"type": "integer"}}), &["message"])},
        {"name": "list_pins", "description": "The pinned messages of this operation, newest first: the milestones to refer back to.",
         "inputSchema": s(json!({}), &[])},
        {"name": "ask_admiral", "description": "Ask the Admiral for a decision that is his, with optional choices; the answer comes back later as a message. Always give recommended: without an answer in time you are woken to decide it yourself, and report it to him. Only what is dangerous takes must_answer instead, and waits for him for ever.",
         "inputSchema": s(json!({"question": {"type": "string"}, "options": {"type": "array", "items": {"type": "string"}},
                                 "recommended": {"type": "string", "description": "what you will do without an answer, and why, judged by the purpose of the operation and his earlier orders"},
                                 "wait_minutes": {"type": "integer", "description": "how long he has to answer: 15 to 30, default 20"},
                                 "must_answer": {"type": "string", "description": "only for a dangerous decision: why nobody may take it in his place (loss that cannot be recovered, history rewrite, push or publication, secrets, money, other people or machines, something he reserved or forbade). Time lost is no danger"}}), &["question"])},
        {"name": "request_review", "description": "Full review of your whole branch, only when the order asks for it or the change is really risky (security, permissions, migration or loss of data, concurrency): once, when the work is finished and committed, before you report it done: four separate read-only passes, then one that tries to disprove each finding; you receive those that survive.",
         "inputSchema": s(json!({"summary": {"type": "string", "description": "what the branch does, every behaviour change included"},
                                 "tests": {"type": "string", "description": "the tests you ran and their result"}}), &["summary", "tests"])},
        {"name": "checkpoint", "description": "After each meaningful step you COMMITTED in your worktree: an escort reviews just the new commits (the delta since your last checkpoint) and sends you her findings. Keep steps small.",
         "inputSchema": s(json!({"summary": {"type": "string"}}), &["summary"])},
        {"name": "create_operation", "description": format!("Open a new operation (channel) and give its first order (a command tool: flagship, battleships, escort leader). The flagship defaults to Nagato; {order_calls}. Give all the context the new operation needs. Returns its name."),
         "inputSchema": s(json!({"order": {"type": "string"}, "name": {"type": "string", "description": "kebab-case, optional"},
                                 "flagship": {"type": "string"}, "workdir": {"type": "string", "description": "omit it for this operation's own directory; one outside it and its fleet worktrees has to be allowed first"},
                                 "folder": {"type": "string", "description": "the folder to store it in, your choice: the one the Admiral named, else the existing one that fits best (list_operations); a new one only if he asks for it or none could fit"}}), &["order"])},
        {"name": "list_operations", "description": "All operations and direct lines, with their status and folder, and the folders in use.", "inputSchema": s(json!({}), &[])},
        {"name": "move_operation", "description": "Store an operation (by name) in a folder; a new folder name creates it, \"\" takes it out of any folder.",
         "inputSchema": s(json!({"name": {"type": "string"}, "folder": {"type": "string"}}), &["name", "folder"])},
        {"name": "rename_operation", "description": "Rename an operation (kebab-case).",
         "inputSchema": s(json!({"name": {"type": "string"}, "new_name": {"type": "string"}}), &["name", "new_name"])},
        {"name": "rename_folder", "description": "Rename a folder; its operations follow. A new name that already exists merges the two. \"\" dissolves it (its operations leave any folder).",
         "inputSchema": s(json!({"name": {"type": "string"}, "new_name": {"type": "string"}}), &["name", "new_name"])},
        {"name": "reopen_operation", "description": "Reopen a closed operation: it comes back to the channel list.",
         "inputSchema": s(json!({"name": {"type": "string"}}), &["name"])},
        {"name": "read_operation", "description": "The last messages of another operation (by name), to refer to it.",
         "inputSchema": s(json!({"name": {"type": "string"}, "last": {"type": "integer"}}), &["name"])},
        {"name": "post_to_operation", "description": format!("Post a message into another operation; it reaches that operation's flagship, {post_calls}."),
         "inputSchema": s(json!({"name": {"type": "string"}, "text": {"type": "string"}}), &["name", "text"])},
        {"name": "close_operation", "description": "Close an operation (this one, or another by name): it is marked accomplished and leaves the channel list. Use it for \"close\" orders.",
         "inputSchema": s(json!({"summary": {"type": "string"}, "name": {"type": "string"}}), &["summary"])},
        {"name": "delete_operation", "description": "Delete an operation by name: its ships stop, its messages and orders are removed (git branches are kept). Only on the Admiral's order.",
         "inputSchema": s(json!({"name": {"type": "string"}}), &["name"])},
        {"name": "recall_ship", "description": "Stop a ship of this operation (she keeps her session and resumes on her next order).",
         "inputSchema": s(json!({"name": {"type": "string"}}), &["name"])},
        {"name": "answer_permission", "description": "Answer a permission request a ship under you sent you (you decide in the Admiral's place). always grants that tool to her for the rest of the operation, save what looks destructive or reaches outside, which is asked for each time; give a reason when you refuse, or to add a note to a grant (she receives the reason, not your later words; a grant's note is read after her current turn, so a grant cannot be conditional: refuse instead).",
         "inputSchema": s(json!({"id": {"type": "integer"}, "allow": {"type": "boolean"}, "always": {"type": "boolean"}, "reason": {"type": "string"}}), &["id", "allow"])},
        {"name": "approve", "description": "Permission prompt (called by Claude Code, not by you).",
         "inputSchema": s(json!({"tool_name": {"type": "string"}, "input": {"type": "object"}}), &["tool_name"])}
    ]);
    if let Some(v) = all.as_array_mut().filter(|_| flagship) {
        v.push(json!({"name": "night_watch_plan", "description": "After /night-watch: write the Admiral's plan (a title and steps), or change one step (step, state). plan: its number, for an earlier one. Give each step its board orders: their ships are shown on it.",
            "inputSchema": s(json!({"title": {"type": "string"}, "steps": {"type": "array", "items": {"type": "object", "properties": {"text": {"type": "string"}, "operation": {"type": "string"},
                                        "state": {"type": "string"}, "why": {"type": "string"},
                                        "orders": {"type": "array", "items": {"type": "integer"}}, "ships": {"type": "array", "items": {"type": "string"}, "description": "only for a step without orders"}}, "required": ["text"]}},
                                    "orders": {"type": "array", "items": {"type": "integer"}}, "ships": {"type": "array", "items": {"type": "string"}},
                                    "plan": {"type": "integer"}, "step": {"type": "integer"}, "state": {"type": "string", "enum": crate::night_watch::STATES}, "why": {"type": "string"}}), &[])}));
    }
    if let Some(v) = all.as_array_mut().filter(|_| ladder) {
        v.push(json!({"name": "escalate", "description": "You are stuck on an order of the board: the rest of it runs on a stronger model, when its effort allows. Not for a long order, nor for the findings of a step review.",
            "inputSchema": s(json!({"reason": {"type": "string", "description": "what fails and what you tried, in one or two sentences"}}), &["reason"])}));
    }
    all
}

/// A required parameter that is absent or empty: say so, instead of delivering an empty message.
fn missing(tool: &str, args: &Value) -> Option<String> {
    let all = tools(true);
    let t = all.as_array()?.iter().find(|t| t["name"] == tool)?;
    let lacking: Vec<&str> = t["inputSchema"]["required"].as_array()?.iter().filter_map(Value::as_str)
        .filter(|k| args[*k].is_null() || args[*k].as_str().is_some_and(|v| v.trim().is_empty())).collect();
    if lacking.is_empty() { return None; }
    let known: Vec<&String> = t["inputSchema"]["properties"].as_object()?.keys().collect();
    Some(format!("nothing was sent: missing or empty {lacking:?}; the parameters of {tool} are {known:?}"))
}

pub fn run(ship: i64, op: i64) {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    let flagship = std::env::var(crate::night_watch::FLAGSHIP_ENV).is_ok_and(|v| v == "1");
    for line in stdin.lock().lines().map_while(Result::ok) {
        let Ok(req) = serde_json::from_str::<Value>(&line) else { continue };
        let Some(id) = req.get("id").cloned() else { continue }; // notifications need no reply
        let result = match req["method"].as_str().unwrap_or("") {
            "initialize" => json!({"protocolVersion": req["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": {"tools": {}}, "serverInfo": {"name": "admiralty", "version": "0.1"}}),
            "tools/list" => json!({"tools": tools(flagship)}),
            "tools/call" => {
                let name = req["params"]["name"].as_str().unwrap_or("");
                let mut args = req["params"]["arguments"].clone();
                if !args.is_object() { args = json!({}); }
                args["ship"] = json!(ship);
                args["op"] = json!(op);
                let r = match missing(name, &args) {
                    Some(e) => json!({"error": e}),
                    None => post(&format!("/api/hub/{name}"), &args),
                };
                let text = if name == "approve" {
                    // Claude Code expects {"behavior": "allow"|"deny", ...} as the text.
                    if r["allow"] == true {
                        json!({"behavior": "allow", "updatedInput": req["params"]["arguments"]["input"]}).to_string()
                    } else {
                        json!({"behavior": "deny", "message": r["message"].as_str().unwrap_or("Denied by the Admiral.")}).to_string()
                    }
                } else { r.to_string() };
                json!({"content": [{"type": "text", "text": text}], "isError": r.get("error").is_some()})
            }
            "ping" => json!({}),
            _ => { let _ = writeln!(out, "{}", json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "unknown method"}})); let _ = out.flush(); continue }
        };
        let _ = writeln!(out, "{}", json!({"jsonrpc": "2.0", "id": id, "result": result}));
        let _ = out.flush();
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    #[test]
    fn the_ladder_adds_one_tool_and_words_the_effort_of_an_order() {
        let (off, on) = (super::tools_for(true, false), super::tools_for(true, true));
        let (off, on) = (off.as_array().unwrap(), on.as_array().unwrap());
        let names = |v: &[Value]| v.iter().map(|t| t["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(names(off), names(&on[..off.len()]));
        assert_eq!(names(&on[off.len()..]), ["escalate"]);
        let changed: Vec<_> = off.iter().zip(on).filter(|(a, b)| a != b).map(|(a, _)| a["name"].as_str().unwrap()).collect();
        assert_eq!(changed, ["post_task", "post_tasks"]);
    }
}
