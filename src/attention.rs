//! What awaits the Admiral himself: the questions he has not answered and the permission requests he must
//! decide. The page asks for the list at load, and again on each `attention` event.

use crate::{err, App, Key, R, S};
use axum::extract::State;
use axum::Json;
use serde_json::{json, Value};
use std::collections::HashSet;

/// How far back a ship's open requests are looked for: she makes a few at once at most.
const RECENT: i64 = 20;

/// The open entries, oldest first. `asked`: the ships with an unanswered question; one asked before the questions had
/// their own table is her last. `live`: the numbers of the
/// permission requests a ship still waits on, with who made them.
fn list(db: &crate::db::Db, asked: &HashSet<Key>, live: &[(i64, Key)]) -> anyhow::Result<Vec<Value>> {
    let mut out = vec![];
    // Not those she was woken to decide herself.
    let open: Vec<_> = db.questions()?.into_iter().filter(|q| !q.sent).collect();
    let mut questions = open.iter().map(|q| db.message(q.id)).collect::<anyhow::Result<Vec<_>>>()?;
    for &(ship, op) in asked.iter().filter(|k| !open.iter().any(|q| (q.ship, q.op) == **k)) {
        questions.extend(db.last_of_kind(op, ship, "question", 1)?.into_iter().map(Some));
    }
    for m in questions.into_iter().flatten() {
        let (ship, op) = (m.author.parse::<i64>()?, m.op);
        let b: Value = serde_json::from_str(&m.body).unwrap_or_default();
        out.push(json!({"id": m.id, "op": op, "ship": ship, "kind": "question", "text": b["question"], "at": m.at}));
    }
    let makers: HashSet<Key> = live.iter().map(|x| x.1).collect();
    for (ship, op) in makers {
        for m in db.last_of_kind(op, ship, "permission", RECENT)? {
            let b: Value = serde_json::from_str(&m.body).unwrap_or_default();
            if b["status"] != "pending" || b["to"] != "Admiral" || !live.iter().any(|x| b["id"] == x.0) { continue; }
            out.push(json!({"id": m.id, "op": op, "ship": ship, "kind": "permission", "text": b["summary"], "at": m.at, "request": b["id"]}));
        }
    }
    out.sort_by_key(|x| x["id"].as_i64());
    Ok(out)
}

impl App {
    /// Tells the page that what awaits the Admiral changed.
    pub fn attention_changed(&self) { self.emit(json!({"kind": "attention"})); }

    /// She was recalled: she no longer waits for the Admiral. His own messages go through decisions::answered.
    pub fn answered(&self, key: Key) {
        if self.asked.lock().unwrap().remove(&key) { self.attention_changed(); }
    }

    /// Addresses an unanswered permission request to the Admiral, in the chat and in what awaits him. Her
    /// supervisor can still answer it: the first answer wins. False when it is already settled.
    pub async fn to_admiral(&self, id: i64, op: i64, msg: i64, body: &mut Value) -> bool {
        if !self.pending.lock().await.contains_key(&id) { return false; }
        body["to"] = json!("Admiral");
        let _ = self.db.lock().await.update_message(msg, &body.to_string());
        self.emit(json!({"kind": "update", "id": msg, "op": op, "body": body.to_string()}));
        self.attention_changed();
        true
    }

    /// Forgets the permission requests of a stopped ship, or of all in the operation. Her hub process can
    /// outlive her, still waiting for the answer.
    pub async fn drop_requests(&self, op: i64, ship: Option<i64>) {
        self.pending.lock().await.retain(|_, p| p.1 != op || ship.is_some_and(|s| s != p.2));
    }
}

pub async fn attention(State(app): S) -> R {
    // A request whose ship was stopped is nobody's any more.
    let gone = |k: &Key| app.states.lock().unwrap().get(k).is_none_or(|s| s.0 == "docked");
    let live: Vec<(i64, Key)> = app.pending.lock().await.iter()
        .filter(|(_, p)| !p.0.is_closed()).map(|(id, p)| (*id, (p.2, p.1))).filter(|(_, k)| !gone(k)).collect();
    // After the lock: what closes a question holds it until both places know.
    let db = app.db.lock().await;
    let asked = app.open_questions();
    Ok(Json(json!(list(&db, &asked, &live).map_err(err)?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A daemon in memory where ship 2 waits for the Admiral in operation 1 and has no process, as after a
    /// /resume; and the events it sends from now on.
    fn asking() -> (std::sync::Arc<App>, tokio::sync::broadcast::Receiver<String>) {
        let app = crate::open_app(":memory:", String::new()).unwrap();
        app.asked.lock().unwrap().insert((2, 1));
        app.state(2, 1, "waiting", "question to the Admiral");
        let events = app.events.subscribe();
        (app, events)
    }

    fn told(events: &mut tokio::sync::broadcast::Receiver<String>) -> bool {
        std::iter::from_fn(|| events.try_recv().ok()).any(|e| e == json!({"kind": "attention"}).to_string())
    }

    #[tokio::test]
    async fn a_question_of_an_older_version_is_settled_with_news() {
        // Open before the upgrade: there is no row, so the answer must still tell the page.
        let (app, mut events) = asking();
        let ship = crate::db::Ship { id: 2, name: "Brest".into(), class: String::new(), role: String::new(), persona: String::new(), color: String::new(), model: String::new(), permission_mode: String::new() };
        crate::decisions::answered(&app, &ship, 1, "go on").await;
        assert!(told(&mut events) && app.asked.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn stopping_the_ships_tells_the_page() {
        let (app, mut events) = asking();
        crate::stop_ships(&app, 1).await.unwrap();
        assert!(told(&mut events));
    }

    #[tokio::test]
    async fn a_recalled_ship_waits_for_nobody() {
        let (app, mut events) = asking();
        let _ = crate::recall_ship(app.clone(), 1, 2, "the Admiral").await.unwrap();
        assert!(app.open_questions().is_empty());
        assert!(told(&mut events));
        assert_eq!(app.states.lock().unwrap()[&(2, 1)].0, "docked");
    }

    #[tokio::test]
    async fn a_request_goes_with_its_ship() {
        let (app, _) = asking();
        app.asked.lock().unwrap().clear();
        let (tx, _rx) = tokio::sync::oneshot::channel();
        app.pending.lock().await.insert(10, (tx, 1, 2, "Bash".into(), None, String::new()));
        app.db.lock().await.add_message(1, "2", "permission", r#"{"id":10,"summary":"x","status":"pending","to":"Admiral"}"#, 0, 0).unwrap();
        let count = || async { attention(State(app.clone())).await.unwrap().0.as_array().unwrap().len() };
        assert_eq!(count().await, 1);
        app.state(2, 1, "docked", "");
        assert_eq!(count().await, 0);
        app.states.lock().unwrap().clear();
        assert_eq!(count().await, 0);
    }

    #[tokio::test]
    async fn each_open_question_is_listed_until_it_is_settled() {
        let (app, mut events) = asking();
        let ship = app.db.lock().await.ship(2).unwrap().unwrap();
        let ids = {
            let db = app.db.lock().await;
            [None, Some(9), Some(9)].map(|left| {
                let id = db.add_message(1, "2", "question", r#"{"question":"Which port?","status":"open"}"#, 0, 0).unwrap().id;
                db.add_question(id, 1, 2, left, "").unwrap();
                id
            })
        };
        let open = || async { attention(State(app.clone())).await.unwrap().0.as_array().unwrap().iter().map(|x| x["id"].as_i64().unwrap()).collect::<Vec<_>>() };
        assert_eq!(open().await, ids);
        // She was woken to decide the second one herself.
        app.db.lock().await.send_question(ids[1]).unwrap();
        assert_eq!(open().await, [ids[0], ids[2]]);
        // An answer to one leaves the other open, and the page hears of it.
        told(&mut events);
        crate::decisions::answered(&app, &ship, 1, &format!("Brest [question {}]", ids[2])).await;
        assert!(told(&mut events));
        assert_eq!(open().await, [ids[0]]);
        // Words without a number settle all of them.
        crate::decisions::answered(&app, &ship, 1, "go on").await;
        assert!(open().await.is_empty() && app.open_questions().is_empty());
    }

    #[test]
    fn only_what_the_admiral_must_answer_is_listed() {
        let db = crate::db::Db::open(":memory:").unwrap();
        let add = |op, ship: &str, kind, body: Value| db.add_message(op, ship, kind, &body.to_string(), 7, 0).unwrap().id;
        let perm = |id: i64, to: &str, status: &str| json!({"id": id, "summary": format!("▶ run {id}"), "status": status, "to": to});
        add(1, "2", "question", json!({"question": "old one"}));
        let q = add(1, "2", "question", json!({"question": "Which port?"}));
        add(1, "4", "question", json!({"question": "answered since"}));
        let p = add(2, "3", "permission", perm(10, "Admiral", "pending"));
        add(2, "3", "permission", perm(11, "Atago", "pending"));   // her supervisor decides
        add(2, "3", "permission", perm(12, "Admiral", "allowed")); // decided
        add(2, "3", "permission", perm(13, "Admiral", "pending")); // no ship waits on it any more
        let l = list(&db, &HashSet::from([(2, 1), (9, 1)]), &[(10, (3, 2)), (11, (3, 2)), (12, (3, 2))]).unwrap();
        assert_eq!(l, vec![
            json!({"id": q, "op": 1, "ship": 2, "kind": "question", "text": "Which port?", "at": 7}),
            json!({"id": p, "op": 2, "ship": 3, "kind": "permission", "text": "▶ run 10", "at": 7, "request": 10}),
        ]);
    }
}
