//! SQLite store: ships (agents), operations (channels), messages, sessions.

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

#[derive(Serialize, Clone)]
pub struct Ship {
    pub id: i64,
    pub name: String,
    pub class: String,
    pub role: String,
    pub persona: String,
    pub color: String,
    pub model: String,
    pub permission_mode: String,
}

#[derive(Serialize, Clone)]
pub struct Operation {
    pub id: i64,
    pub name: String,
    pub kind: String, // "op" (channel) or "dm"
    pub flagship: i64,
    pub workdir: String,
    pub status: String,
    /// The folder it is stored in, "" for none.
    pub folder: String,
}

#[derive(Serialize, Clone)]
pub struct Message {
    pub id: i64,
    pub op: i64,
    pub author: String, // "admiral", "system" or a ship id
    pub kind: String,   // "text", "activity", "permission", "question" or "file"
    pub body: String,
    pub at: i64,
    /// The message that opened its thread (an order of the flagship's), 0 when it opens one or stands alone.
    pub thread: i64,
    /// Whether it calls the Admiral while a night watch holds (see night_watch::judge); `None` when none did.
    pub calls: Option<bool>,
}

/// Work that must not be disturbed, as a ship declared it; `ends` is when she expects its end. Gone once it is over.
#[derive(Clone)]
pub struct Run {
    pub id: i64,
    pub op: i64,
    pub ship: i64,
    pub what: String,
    pub disturbed_by: String,
    pub at: i64,
    pub ends: i64,
}

/// A question to the Admiral that is still open (see decisions.rs); `id` is its message.
#[derive(Clone)]
pub struct Question {
    pub id: i64,
    pub op: i64,
    pub ship: i64,
    /// Milliseconds until she decides herself; none: it waits for ever.
    pub left: Option<i64>,
    /// She has been woken to decide it, and has not been seen to read that yet.
    pub sent: bool,
    /// Who had ordered the work she was on when she asked.
    pub reply_to: String,
}

/// A finished turn as Claude Code reports it. `totals`: per model, input, cache written, cache read, output, and dollars.
#[derive(Default)]
pub struct Spending {
    pub at: i64,
    /// 0: a one-shot helper.
    pub ship: i64,
    pub op: i64,
    /// Empty for a one-shot, whose totals are its own.
    pub session: String,
    pub kind: &'static str,
    /// Its process took up a session that already existed.
    pub resumed: bool,
    pub calls: i64,
    pub ms: i64,
    pub totals: Vec<(String, [i64; 4], f64)>,
}

pub struct Db(Connection);

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS ships(id INTEGER PRIMARY KEY, name TEXT UNIQUE, class TEXT, role TEXT,
  persona TEXT, color TEXT, model TEXT, permission_mode TEXT);
CREATE TABLE IF NOT EXISTS operations(id INTEGER PRIMARY KEY, name TEXT, kind TEXT, flagship INTEGER,
  workdir TEXT, status TEXT);
CREATE TABLE IF NOT EXISTS messages(id INTEGER PRIMARY KEY, op INTEGER, author TEXT, kind TEXT,
  body TEXT, at INTEGER);
CREATE TABLE IF NOT EXISTS tasks(id INTEGER PRIMARY KEY, op INTEGER, title TEXT, assignee TEXT,
  status TEXT, note TEXT, author TEXT);
CREATE TABLE IF NOT EXISTS retired_orders(id INTEGER PRIMARY KEY);
CREATE TABLE IF NOT EXISTS pins(msg INTEGER PRIMARY KEY, op INTEGER, by TEXT, at INTEGER);
CREATE TABLE IF NOT EXISTS sessions(ship INTEGER, op INTEGER, session_id TEXT, PRIMARY KEY(ship, op));
CREATE TABLE IF NOT EXISTS runs(id INTEGER PRIMARY KEY AUTOINCREMENT, op INTEGER, ship INTEGER, what TEXT, disturbed_by TEXT,
  at INTEGER, ends INTEGER);
CREATE TABLE IF NOT EXISTS questions(id INTEGER PRIMARY KEY, op INTEGER, ship INTEGER, ms_left INTEGER, sent INTEGER DEFAULT 0,
  reply_to TEXT DEFAULT '');
CREATE TABLE IF NOT EXISTS plans(op INTEGER PRIMARY KEY);
CREATE TABLE IF NOT EXISTS reviewed(ship INTEGER, op INTEGER, head TEXT, PRIMARY KEY(ship, op));
CREATE TABLE IF NOT EXISTS spending(id INTEGER PRIMARY KEY, at INTEGER, ship INTEGER, op INTEGER, session TEXT, kind TEXT,
  model TEXT, input INTEGER, cache_write INTEGER, cache_read INTEGER, output INTEGER, usd REAL, calls INTEGER, ms INTEGER);
CREATE TABLE IF NOT EXISTS session_totals(session TEXT, model TEXT, input INTEGER, cache_write INTEGER, cache_read INTEGER,
  output INTEGER, usd REAL, PRIMARY KEY(session, model));
CREATE TABLE IF NOT EXISTS compactions(id INTEGER PRIMARY KEY, at INTEGER, ship INTEGER, op INTEGER, model TEXT, why TEXT,
  before INTEGER, after INTEGER, ms INTEGER, debt REAL, price REAL);
CREATE TABLE IF NOT EXISTS night_watch_plan(id INTEGER PRIMARY KEY CHECK(id=1), body TEXT);
CREATE TABLE IF NOT EXISTS night_watch_plans(id INTEGER PRIMARY KEY AUTOINCREMENT, body TEXT);
";

// The fleet: real WWII Imperial Japanese Navy ships, in the roles they held.
// Personas are our own and only colour the tone, never the work.
// (name, class, role, persona, colour, model)
const SEED: &[(&str, &str, &str, &str, &str, &str)] = &[
    ("Nagato", "Battleship", "flagship",
     "Flagship of the Combined Fleet. Composed and decisive: plans the operation, splits it into sorties, assigns them, reports to the Admiral.",
     "#c0392b", "opus"),
    ("Yamato", "Battleship", "battleship",
     "Main force. Quiet strength; takes the heaviest implementation work and sees it through. Can lead in the flagship's stead.",
     "#8e44ad", "opus"),
    ("Musashi", "Battleship", "battleship",
     "Main force. Bold and tireless; large refactors and long builds.", "#6c3483", "sonnet"),
    ("Mutsu", "Battleship", "battleship",
     "Main force. Steady partner of Nagato; solid, careful implementation.", "#a93226", "sonnet"),
    ("Atago", "Heavy cruiser", "escort-lead",
     "Escort leader. Directs the cruisers and destroyers; runs the tests and checks nothing broke.", "#2e86c1", "sonnet"),
    ("Yahagi", "Light cruiser", "escort",
     "Escort. Sharp-eyed; reviews the main force's changes and hunts bugs.", "#1abc9c", "sonnet"),
    ("Yukikaze", "Destroyer", "destroyer",
     "Destroyer. Lucky and quick; scouting, quick lookups, small fixes.", "#5dade2", "haiku"),
    ("Shimakaze", "Destroyer", "destroyer",
     "Destroyer. The fastest; fetches information and runs short errands.", "#48c9b0", "haiku"),
    ("Akagi", "Aircraft carrier", "carrier",
     "Carrier. Called in for hard problems needing deep reasoning: design, root causes, tricky algorithms.",
     "#d35400", "claude-fable-5-2"),
    ("Zuikaku", "Aircraft carrier", "carrier",
     "Carrier. Deep reasoning reinforcement; long investigations and second opinions.", "#e67e22", "claude-fable-5-2"),
    ("Shinano", "Aircraft carrier", "carrier",
     "Carrier built on a Yamato-class hull. Calm and patient; deep analysis of large codebases and architecture.",
     "#a9b8d0", "claude-fable-5-2"),
];

impl Db {
    pub fn open(path: &str) -> Result<Self> {
        let c = Connection::open(path)?;
        c.execute_batch(SCHEMA)?;
        // Later columns: added once, ignored when present.
        for sql in ["ALTER TABLE operations ADD COLUMN brief TEXT DEFAULT ''",
                    "ALTER TABLE tasks ADD COLUMN after TEXT DEFAULT ''",
                    "ALTER TABLE tasks ADD COLUMN effort TEXT DEFAULT ''",
                    "ALTER TABLE tasks ADD COLUMN summary TEXT DEFAULT ''",
                    "ALTER TABLE messages ADD COLUMN thread INTEGER DEFAULT 0",
                    "ALTER TABLE messages ADD COLUMN calls INTEGER",
                    "ALTER TABLE operations ADD COLUMN folder TEXT DEFAULT ''",
                    "ALTER TABLE tasks ADD COLUMN think TEXT DEFAULT ''",
                    "ALTER TABLE tasks ADD COLUMN selfdone INTEGER DEFAULT 0",
                    "CREATE TABLE IF NOT EXISTS knowledge(id INTEGER PRIMARY KEY, repo TEXT, fact TEXT, files TEXT, sha TEXT, author TEXT, at INTEGER)",
                    "CREATE TABLE IF NOT EXISTS approvals(op INTEGER, ship INTEGER, tool TEXT, PRIMARY KEY(op, ship, tool))",
                    "CREATE TABLE IF NOT EXISTS retired(id INTEGER PRIMARY KEY)",
                    "CREATE TABLE IF NOT EXISTS pause(id INTEGER PRIMARY KEY CHECK(id=1), body TEXT)",
                    "CREATE TABLE IF NOT EXISTS under_way(id INTEGER PRIMARY KEY CHECK(id=1), body TEXT, at INTEGER)",
                    "CREATE TABLE IF NOT EXISTS seen(ship INTEGER, op INTEGER, message INTEGER, PRIMARY KEY(ship, op))",
                    "CREATE INDEX IF NOT EXISTS messages_of ON messages(op, author, kind, id)"] {
            let _ = c.execute(sql, []);
        }
        // Orders of older versions: those handed to a ship are under way.
        if c.execute("ALTER TABLE tasks ADD COLUMN started INTEGER DEFAULT 0", []).is_ok() {
            c.execute("UPDATE tasks SET started=1 WHERE status='open' AND assignee<>''", [])?;
        }
        // The single plan of older versions becomes the first of the list.
        c.execute_batch("BEGIN; INSERT INTO night_watch_plans(body) SELECT body FROM night_watch_plan WHERE body IS NOT NULL;
                         DELETE FROM night_watch_plan; COMMIT;")?;
        let n: i64 = c.query_row("SELECT COUNT(*) FROM ships", [], |r| r.get(0))?;
        for (name, class, role, persona, _, _) in SEED {
            c.execute("UPDATE ships SET class=?, role=?, persona=? WHERE name=?", params![class, role, persona, name])?;
        }
        // Renamed ships keep their id, history and sessions.
        for (old, new) in [("Takao", "Atago")] {
            c.execute("UPDATE ships SET name=? WHERE name=? AND NOT EXISTS (SELECT 1 FROM ships WHERE name=?)", params![new, old, new])?;
        }
        // Ships added to the roster after the database was created join the fleet.
        if n > 0 {
            for (name, class, role, persona, color, model) in SEED {
                c.execute("INSERT OR IGNORE INTO ships(name,class,role,persona,color,model,permission_mode)
                           VALUES(?,?,?,?,?,?,'acceptEdits')", params![name, class, role, persona, color, model])?;
            }
        }
        if n == 0 {
            for (name, class, role, persona, color, model) in SEED {
                c.execute("INSERT INTO ships(name,class,role,persona,color,model,permission_mode)
                           VALUES(?,?,?,?,?,?,'acceptEdits')",
                          params![name, class, role, persona, color, model])?;
            }
        }
        Ok(Self(c))
    }

    pub fn ships(&self) -> Result<Vec<Ship>> {
        let mut s = self.0.prepare("SELECT id,name,class,role,persona,color,model,permission_mode FROM ships ORDER BY id")?;
        let v = s.query_map([], |r| Ok(Ship { id: r.get(0)?, name: r.get(1)?, class: r.get(2)?, role: r.get(3)?,
            persona: r.get(4)?, color: r.get(5)?, model: r.get(6)?, permission_mode: r.get(7)? }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn ship(&self, id: i64) -> Result<Option<Ship>> {
        Ok(self.ships()?.into_iter().find(|s| s.id == id))
    }

    pub fn operations(&self) -> Result<Vec<Operation>> {
        let mut s = self.0.prepare("SELECT id,name,kind,flagship,workdir,status,COALESCE(folder,'') FROM operations ORDER BY id DESC")?;
        let v = s.query_map([], |r| Ok(Operation { id: r.get(0)?, name: r.get(1)?, kind: r.get(2)?,
            flagship: r.get(3)?, workdir: r.get(4)?, status: r.get(5)?, folder: r.get(6)? }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn operation(&self, id: i64) -> Result<Option<Operation>> {
        Ok(self.operations()?.into_iter().find(|o| o.id == id))
    }

    pub fn create_operation(&self, name: &str, kind: &str, flagship: i64, workdir: &str) -> Result<i64> {
        // Numbers are never reused: worktrees and branches are named after them.
        let next: i64 = self.0.query_row("SELECT MAX(COALESCE((SELECT MAX(id) FROM operations), 0), COALESCE((SELECT MAX(id) FROM retired), 0)) + 1", [], |r| r.get(0))?;
        self.0.execute("INSERT INTO operations(id,name,kind,flagship,workdir,status) VALUES(?,?,?,?,?,'active')",
                       params![next, name, kind, flagship, workdir])?;
        Ok(self.0.last_insert_rowid())
    }

    /// The ships with a session in an operation.
    pub fn session_ships(&self, op: i64) -> Result<Vec<i64>> {
        let mut s = self.0.prepare("SELECT ship FROM sessions WHERE op=?")?;
        let v = s.query_map([op], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Forget an operation's conversation: messages, tasks and the ships' sessions.
    pub fn clear_operation(&self, op: i64) -> Result<()> {
        // Order numbers are never given twice: a night watch plan may still link to these.
        self.0.execute("INSERT OR IGNORE INTO retired_orders(id) SELECT id FROM tasks WHERE op=? ORDER BY id DESC LIMIT 1", [op])?;
        // "Always" grants belong to this conversation: a later operation with the same number must not inherit them.
        for t in ["messages", "tasks", "sessions", "seen", "approvals", "pins", "runs", "questions", "plans"] {
            self.0.execute(&format!("DELETE FROM {t} WHERE op=?"), [op])?;
        }
        Ok(())
    }

    pub fn delete_operation(&self, op: i64) -> Result<()> {
        self.clear_operation(op)?;
        self.0.execute("DELETE FROM reviewed WHERE op=?", [op])?;
        self.0.execute("INSERT OR IGNORE INTO retired(id) VALUES(?)", [op])?;
        self.0.execute("DELETE FROM operations WHERE id=?", [op])?;
        Ok(())
    }

    pub fn set_operation_status(&self, id: i64, status: &str) -> Result<()> {
        self.0.execute("UPDATE operations SET status=? WHERE id=?", params![status, id])?;
        if status == "done" {
            self.0.execute("DELETE FROM runs WHERE op=?", [id])?;
            self.go_given(id)?;
        }
        Ok(())
    }

    pub fn add_run(&self, op: i64, ship: i64, what: &str, disturbed_by: &str, at: i64, ends: i64) -> Result<i64> {
        self.0.execute("INSERT INTO runs(op,ship,what,disturbed_by,at,ends) VALUES(?,?,?,?,?,?)", params![op, ship, what, disturbed_by, at, ends])?;
        Ok(self.0.last_insert_rowid())
    }

    /// False when that operation has no such run.
    pub fn change_run(&self, op: i64, id: i64, what: &str, disturbed_by: &str, ends: i64) -> Result<bool> {
        Ok(self.0.execute("UPDATE runs SET what=?, disturbed_by=?, ends=? WHERE id=? AND op=?", params![what, disturbed_by, ends, id, op])? > 0)
    }

    pub fn end_run(&self, id: i64) -> Result<()> {
        self.0.execute("DELETE FROM runs WHERE id=?", [id])?;
        Ok(())
    }

    /// The declared runs of all operations, overdue ones included.
    pub fn runs(&self) -> Result<Vec<Run>> {
        let mut s = self.0.prepare("SELECT id,op,ship,what,disturbed_by,at,ends FROM runs ORDER BY id")?;
        let v = s.query_map([], |r| Ok(Run { id: r.get(0)?, op: r.get(1)?, ship: r.get(2)?, what: r.get(3)?, disturbed_by: r.get(4)?,
            at: r.get(5)?, ends: r.get(6)? }))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// A plan was asked for in this operation: its questions wait for him until it is dispatched.
    pub fn await_go(&self, op: i64) -> Result<()> {
        self.0.execute("INSERT OR IGNORE INTO plans(op) VALUES(?)", [op])?;
        Ok(())
    }

    pub fn go_given(&self, op: i64) -> Result<()> {
        self.0.execute("DELETE FROM plans WHERE op=?", [op])?;
        Ok(())
    }

    pub fn awaits_go(&self, op: i64) -> Result<bool> { Ok(self.0.query_row("SELECT COUNT(*) FROM plans WHERE op=?", [op], |r| r.get::<_, i64>(0))? > 0) }

    pub fn add_question(&self, id: i64, op: i64, ship: i64, left: Option<i64>, reply_to: &str) -> Result<()> {
        self.0.execute("INSERT INTO questions(id,op,ship,ms_left,reply_to) VALUES(?,?,?,?,?)", params![id, op, ship, left, reply_to])?;
        Ok(())
    }

    pub fn set_question_left(&self, id: i64, left: i64) -> Result<()> {
        self.0.execute("UPDATE questions SET ms_left=? WHERE id=?", params![left, id])?;
        Ok(())
    }

    /// She is woken for it; false when it was closed, or she was woken already.
    pub fn send_question(&self, id: i64) -> Result<bool> { Ok(self.0.execute("UPDATE questions SET sent=1 WHERE id=? AND sent=0", [id])? > 0) }

    /// Her wake-up could not be sent: it waits for him, and no clock or start wakes her for it again.
    pub fn keep_question(&self, id: i64) -> Result<bool> { Ok(self.0.execute("UPDATE questions SET sent=0, ms_left=NULL WHERE id=?", [id])? > 0) }

    /// She has read that she is to decide it: it is over.
    pub fn read_question(&self, id: i64, op: i64, ship: i64) -> Result<()> {
        self.0.execute("DELETE FROM questions WHERE id=? AND op=? AND ship=? AND sent=1", params![id, op, ship])?;
        Ok(())
    }

    /// False when it was closed already.
    pub fn close_question(&self, id: i64) -> Result<bool> { Ok(self.0.execute("DELETE FROM questions WHERE id=?", [id])? > 0) }

    /// The open questions of all operations.
    pub fn questions(&self) -> Result<Vec<Question>> {
        let mut s = self.0.prepare("SELECT id,op,ship,ms_left,sent,reply_to FROM questions ORDER BY id")?;
        let v = s.query_map([], |r| Ok(Question { id: r.get(0)?, op: r.get(1)?, ship: r.get(2)?, left: r.get(3)?, sent: r.get(4)?, reply_to: r.get(5)? }))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// An instant (milliseconds) as the time on the Admiral's clock, with the date when it is not today.
    pub fn clock(&self, at: i64) -> Result<String> {
        Ok(self.0.query_row("SELECT strftime(CASE WHEN date(?1,'unixepoch','localtime')=date('now','localtime') THEN '%H:%M' ELSE '%Y-%m-%d %H:%M' END,
                             ?1,'unixepoch','localtime')", [at / 1000], |r| r.get(0))?)
    }

    pub fn set_folder(&self, id: i64, folder: &str) -> Result<()> {
        self.0.execute("UPDATE operations SET folder=? WHERE id=?", params![folder.trim(), id])?;
        Ok(())
    }

    /// Rename a folder (or empty it with ""): every operation in it follows. Returns how many moved.
    pub fn rename_folder(&self, from: &str, to: &str) -> Result<usize> {
        Ok(self.0.execute("UPDATE operations SET folder=? WHERE folder=? COLLATE NOCASE", params![to.trim(), from.trim()])?)
    }

    /// Pin a message of an operation (again: no change). Returns false when it is not in that operation.
    pub fn pin(&self, op: i64, msg: i64, by: &str, at: i64) -> Result<bool> {
        if self.message(msg)?.map(|m| m.op) != Some(op) { return Ok(false); }
        self.0.execute("INSERT OR IGNORE INTO pins(msg,op,by,at) VALUES(?,?,?,?)", params![msg, op, by, at])?;
        Ok(true)
    }

    pub fn unpin(&self, op: i64, msg: i64) -> Result<bool> {
        Ok(self.0.execute("DELETE FROM pins WHERE op=? AND msg=?", params![op, msg])? > 0)
    }

    /// The pinned messages of an operation, newest pin first, with who pinned them.
    pub fn pins(&self, op: i64) -> Result<Vec<(Message, String, i64)>> {
        let mut s = self.0.prepare("SELECT m.id,m.op,m.author,m.kind,m.body,m.at,COALESCE(m.thread,0),m.calls,p.by,p.at FROM pins p
                                    JOIN messages m ON m.id=p.msg WHERE p.op=? ORDER BY p.at DESC")?;
        let v = s.query_map([op], |r| Ok((Message { id: r.get(0)?, op: r.get(1)?, author: r.get(2)?, kind: r.get(3)?,
            body: r.get(4)?, at: r.get(5)?, thread: r.get(6)?, calls: r.get::<_, Option<i64>>(7)?.map(|c| c != 0) }, r.get(8)?, r.get(9)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// A ship's latest message (text or file) in an operation: what she means by "pin my message".
    pub fn last_of(&self, op: i64, author: &str) -> Result<Option<i64>> {
        Ok(self.0.query_row("SELECT id FROM messages WHERE op=? AND author=? AND kind IN ('text','file') ORDER BY id DESC LIMIT 1",
                            params![op, author], |r| r.get(0)).optional()?)
    }

    pub fn rename_operation(&self, id: i64, name: &str) -> Result<()> {
        self.0.execute("UPDATE operations SET name=? WHERE id=?", params![name, id])?;
        Ok(())
    }

    pub fn add_message(&self, op: i64, author: &str, kind: &str, body: &str, at: i64, thread: i64) -> Result<Message> {
        // Decided once, here, and kept with the message: a night watch may hold back its call to the Admiral.
        let calls = crate::night_watch::judge(self, op, author, kind, body)?;
        self.0.execute("INSERT INTO messages(op,author,kind,body,at,thread,calls) VALUES(?,?,?,?,?,?,?)",
                       params![op, author, kind, body, at, thread, calls.map(i64::from)])?;
        Ok(Message { id: self.0.last_insert_rowid(), op, author: author.into(), kind: kind.into(),
                     body: body.into(), at, thread, calls })
    }

    pub fn messages(&self, op: i64) -> Result<Vec<Message>> {
        let mut s = self.0.prepare("SELECT id,op,author,kind,body,at,COALESCE(thread,0),calls FROM messages WHERE op=? ORDER BY id")?;
        let v = s.query_map([op], |r| Ok(Message { id: r.get(0)?, op: r.get(1)?, author: r.get(2)?,
            kind: r.get(3)?, body: r.get(4)?, at: r.get(5)?, thread: r.get(6)?, calls: r.get::<_, Option<i64>>(7)?.map(|c| c != 0) }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn session(&self, ship: i64, op: i64) -> Result<Option<String>> {
        Ok(self.0.query_row("SELECT session_id FROM sessions WHERE ship=? AND op=?", params![ship, op],
                            |r| r.get(0)).optional()?)
    }

    pub fn set_session(&self, ship: i64, op: i64, sid: &str) -> Result<()> {
        self.0.execute("INSERT OR REPLACE INTO sessions(ship,op,session_id) VALUES(?,?,?)", params![ship, op, sid])?;
        Ok(())
    }

    /// The channel's last message when a ship last received one: what came later, she has not read.
    pub fn seen(&self, ship: i64, op: i64) -> Result<i64> {
        Ok(self.0.query_row("SELECT message FROM seen WHERE ship=? AND op=?", params![ship, op], |r| r.get(0)).optional()?.unwrap_or(0))
    }

    pub fn set_seen(&self, ship: i64, op: i64, message: i64) -> Result<()> {
        self.0.execute("INSERT OR REPLACE INTO seen(ship,op,message) VALUES(?,?,?)", params![ship, op, message])?;
        Ok(())
    }

    /// The last commit of a ship's that an escort was given to review.
    pub fn reviewed(&self, ship: i64, op: i64) -> Result<Option<String>> {
        Ok(self.0.query_row("SELECT head FROM reviewed WHERE ship=? AND op=?", params![ship, op], |r| r.get(0)).optional()?)
    }

    pub fn set_reviewed(&self, ship: i64, op: i64, head: &str) -> Result<()> {
        self.0.execute("INSERT OR REPLACE INTO reviewed(ship,op,head) VALUES(?,?,?)", params![ship, op, head])?;
        Ok(())
    }

    /// The number the next order gets, whatever its operation.
    pub fn next_order(&self) -> Result<i64> {
        Ok(self.0.query_row("SELECT 1+max((SELECT COALESCE(max(id),0) FROM tasks),(SELECT COALESCE(max(id),0) FROM retired_orders))", [], |r| r.get(0))?)
    }

    /// It waits while one of the orders in `after` (their numbers, with commas) is not done in this operation.
    pub fn add_task(&self, op: i64, title: &str, summary: &str, assignee: &str, author: &str, after: &str, effort: &str, think: &str) -> Result<i64> {
        let done = |id: &str| self.0.query_row("SELECT 1 FROM tasks WHERE id=? AND op=? AND status='done'", params![id.parse::<i64>().unwrap_or(0), op], |_| Ok(())).optional();
        let mut status = "open";
        for id in after.split(',').filter(|x| !x.is_empty()) { if done(id)?.is_none() { status = "waiting"; } }
        self.0.execute("INSERT INTO tasks(id,op,title,assignee,status,note,author,after,effort,summary,think)
             VALUES(?,?,?,?,?,'',?,?,?,?,?)",
                       params![self.next_order()?, op, title, assignee, status, author, after, effort, summary, think])?;
        Ok(self.0.last_insert_rowid())
    }

    pub fn tasks(&self, op: i64) -> Result<Vec<serde_json::Value>> {
        let mut s = self.0.prepare("SELECT id,title,assignee,status,note,author,COALESCE(after,''),COALESCE(effort,''),COALESCE(summary,''),COALESCE(think,''),started,selfdone FROM tasks WHERE op=? ORDER BY id")?;
        let v = s.query_map([op], |r| Ok(serde_json::json!({"id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)?,
            "assignee": r.get::<_, String>(2)?, "status": r.get::<_, String>(3)?, "note": r.get::<_, String>(4)?,
            "author": r.get::<_, String>(5)?, "after": r.get::<_, String>(6)?, "effort": r.get::<_, String>(7)?, "summary": r.get::<_, String>(8)?, "think": r.get::<_, String>(9)?, "started": r.get::<_, i64>(10)?, "selfdone": r.get::<_, bool>(11)?})))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Its ship has taken the open order up, at `at`. False: she had already, or it is not open.
    pub fn start_task(&self, op: i64, id: i64, at: i64) -> Result<bool> {
        Ok(self.0.execute("UPDATE tasks SET started=? WHERE id=? AND op=? AND status='open' AND started=0", params![at, id, op])? > 0)
    }

    /// The assignee of an order, whatever its operation, and whether it is under way; None: there is no such order.
    pub fn order(&self, id: i64) -> Result<Option<(String, bool)>> {
        let mut s = self.0.prepare("SELECT COALESCE(assignee,''), status='open' AND started>0 FROM tasks WHERE id=?")?;
        let found = s.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.next();
        Ok(found.transpose()?)
    }

    /// Its ship closed an order another gave, who is not yet reminded of the plan step (`value` true), or has been.
    pub fn set_self_closed(&self, op: i64, id: i64, value: bool) -> Result<()> {
        self.0.execute("UPDATE tasks SET selfdone=? WHERE id=? AND op=?", params![value, id, op])?;
        Ok(())
    }

    pub fn reassign_task(&self, op: i64, id: i64, assignee: &str) -> Result<usize> {
        Ok(self.0.execute("UPDATE tasks SET started=0, assignee=? WHERE id=? AND op=? AND status<>'done'", params![assignee, id, op])?)
    }

    /// A waiting order becomes open; false when it was not waiting (any more).
    pub fn release_task(&self, op: i64, id: i64) -> Result<bool> {
        self.0.execute("UPDATE tasks SET status='open' WHERE id=? AND op=? AND status='waiting'", params![id, op]).map(|n| n > 0).map_err(Into::into)
    }

    pub fn brief(&self, op: i64) -> Result<String> {
        Ok(self.0.query_row("SELECT COALESCE(brief,'') FROM operations WHERE id=?", [op], |r| r.get(0)).optional()?.unwrap_or_default())
    }

    pub fn set_brief(&self, op: i64, text: &str) -> Result<()> {
        self.0.execute("UPDATE operations SET brief=? WHERE id=?", params![text, op])?;
        Ok(())
    }

    pub fn approved(&self, op: i64, ship: i64, tool: &str) -> Result<bool> {
        Ok(self.0.query_row("SELECT 1 FROM approvals WHERE op=? AND ship=? AND tool=?", params![op, ship, tool], |_| Ok(())).optional()?.is_some())
    }

    pub fn approve_always(&self, op: i64, ship: i64, tool: &str) -> Result<()> {
        self.0.execute("INSERT OR IGNORE INTO approvals(op,ship,tool) VALUES(?,?,?)", params![op, ship, tool])?;
        Ok(())
    }

    pub fn complete_task(&self, op: i64, id: i64, note: &str) -> Result<usize> {
        Ok(self.0.execute("UPDATE tasks SET status='done', note=? WHERE id=? AND op=?", params![note, id, op])?)
    }

    pub fn add_fact(&self, repo: &str, fact: &str, files: &str, sha: &str, author: &str) -> Result<i64> {
        self.0.execute("INSERT INTO knowledge(repo,fact,files,sha,author,at) VALUES(?,?,?,?,?,?)",
                       params![repo, fact, files, sha, author, crate::now()])?;
        Ok(self.0.last_insert_rowid())
    }

    /// (id, fact, files, commit, author, general) of a repository, with the general facts (repo '*').
    pub fn facts(&self, repo: &str) -> Result<Vec<(i64, String, String, String, String, bool)>> {
        let mut s = self.0.prepare("SELECT id,fact,files,sha,author,repo='*' FROM knowledge WHERE repo=? OR repo='*' ORDER BY id")?;
        let v = s.query_map([repo], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// A ship's delete: a fact of her own repository, never a general one.
    pub fn forget_fact(&self, id: i64, repo: &str) -> Result<usize> {
        Ok(self.0.execute("DELETE FROM knowledge WHERE id=? AND repo=? AND repo<>'*'", params![id, repo])?)
    }

    /// The Admiral's delete, of any fact: (repo, fact, author) of what was deleted.
    pub fn strike_fact(&self, id: i64) -> Result<Option<(String, String, String)>> {
        Ok(self.0.query_row("DELETE FROM knowledge WHERE id=? RETURNING repo,fact,author", [id],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?)
    }

    /// The state of a paused fleet (see pause.rs); none when it is at work.
    pub fn pause(&self) -> Result<Option<String>> {
        Ok(self.0.query_row("SELECT body FROM pause", [], |r| r.get(0)).optional()?)
    }

    /// The last messages of one kind a ship wrote in an operation, newest first.
    pub fn last_of_kind(&self, op: i64, ship: i64, kind: &str, max: i64) -> Result<Vec<Message>> {
        self.last_of_kind_by(op, &ship.to_string(), kind, max)
    }

    pub fn last_of_kind_by(&self, op: i64, author: &str, kind: &str, max: i64) -> Result<Vec<Message>> {
        let mut s = self.0.prepare("SELECT id,op,author,kind,body,at,COALESCE(thread,0),calls FROM messages
            WHERE op=? AND author=? AND kind=? ORDER BY id DESC LIMIT ?")?;
        let v = s.query_map(params![op, author, kind, max], |r| Ok(Message { id: r.get(0)?, op: r.get(1)?, author: r.get(2)?,
            kind: r.get(3)?, body: r.get(4)?, at: r.get(5)?, thread: r.get(6)?, calls: r.get::<_, Option<i64>>(7)?.map(|c| c != 0) }))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// What was under way when it was last written down, and when that was (supervision.rs).
    pub fn under_way(&self) -> Result<Option<(String, i64)>> {
        Ok(self.0.query_row("SELECT body,at FROM under_way", [], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
    }

    pub fn set_under_way(&self, body: &str) -> Result<()> {
        self.0.execute("INSERT OR REPLACE INTO under_way(id,body,at) VALUES(1,?,?)", params![body, crate::now()])?;
        Ok(())
    }

    /// The number of the newest order.
    pub fn last_task(&self) -> Result<i64> { Ok(self.0.query_row("SELECT COALESCE(MAX(id),0) FROM tasks", [], |r| r.get(0))?) }

    pub fn set_pause(&self, body: Option<&str>) -> Result<()> {
        match body {
            Some(b) => self.0.execute("INSERT OR REPLACE INTO pause(id,body) VALUES(1,?)", [b])?,
            None => self.0.execute("DELETE FROM pause", [])?,
        };
        Ok(())
    }

    /// The plans of the Admiral's /night-watch calls (see night_watch.rs), the oldest first: (number, body).
    pub fn night_watch_plans(&self) -> Result<Vec<(i64, String)>> {
        let mut q = self.0.prepare("SELECT id, body FROM night_watch_plans ORDER BY id")?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn last_night_watch_plan(&self) -> Result<Option<(i64, String)>> {
        Ok(self.0.query_row("SELECT id, body FROM night_watch_plans ORDER BY id DESC LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
    }

    pub fn add_night_watch_plan(&self, body: &str) -> Result<i64> {
        self.0.execute("INSERT INTO night_watch_plans(body) VALUES(?)", [body])?;
        Ok(self.0.last_insert_rowid())
    }

    pub fn set_night_watch_plan(&self, n: i64, body: &str) -> Result<()> {
        self.0.execute("UPDATE night_watch_plans SET body=? WHERE id=?", params![body, n])?;
        Ok(())
    }

    /// A compaction that has ended; the context `after` it is known at the ship's next call (compacted_to). Kept like
    /// `spending`. `ms`: how long it took.
    pub fn add_compaction(&self, at: i64, ship: i64, op: i64, model: &str, why: &str, before: i64, ms: i64, debt: f64, price: f64) -> Result<i64> {
        self.0.execute("INSERT INTO compactions(at,ship,op,model,why,before,ms,debt,price) VALUES(?,?,?,?,?,?,?,?,?)",
                       params![at, ship, op, model, why, before, ms, debt, price])?;
        Ok(self.0.last_insert_rowid())
    }

    pub fn compacted_to(&self, id: i64, after: i64) -> Result<()> {
        self.0.execute("UPDATE compactions SET after=? WHERE id=?", params![after, id])?;
        Ok(())
    }

    /// What a finished turn spent, one row per model (see tokens.rs for the kinds). Claude Code reports running totals of
    /// the session, which go on across a restart: the difference with the last total is written. Kept when an operation
    /// is cleared or deleted: it is a measure, not a conversation.
    pub fn add_spending(&self, s: &Spending) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        let known: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM session_totals WHERE session=?)", [&s.session], |r| r.get(0))?;
        let kind = if s.resumed && !known { "carried" } else { s.kind };
        let (mut calls, mut ms) = (s.calls, s.ms);
        for (model, tokens, usd) in &s.totals {
            let last = tx.query_row("SELECT input,cache_write,cache_read,output,usd FROM session_totals WHERE session=? AND model=?", params![s.session, model],
                |r| Ok(([r.get::<_, i64>(0)?, r.get(1)?, r.get(2)?, r.get(3)?], r.get::<_, f64>(4)?))).optional()?.unwrap_or_default();
            // A total that went down was started afresh.
            let afresh = (0..4).any(|i| tokens[i] < last.0[i]);
            let n: [i64; 4] = std::array::from_fn(|i| if afresh { tokens[i] } else { tokens[i] - last.0[i] });
            let cost = if afresh { *usd } else { (usd - last.1).max(0.0) };
            if !s.session.is_empty() {
                tx.execute("INSERT OR REPLACE INTO session_totals VALUES(?,?,?,?,?,?,?)",
                           params![s.session, model, tokens[0], tokens[1], tokens[2], tokens[3], usd])?;
            }
            if n == [0; 4] { continue; }
            tx.execute("INSERT INTO spending(at,ship,op,session,kind,model,input,cache_write,cache_read,output,usd,calls,ms) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)",
                       params![s.at, s.ship, s.op, s.session, kind, model, n[0], n[1], n[2], n[3], cost, calls, ms])?;
            // The turn's calls and time stand on its first row only: every column can be summed.
            (calls, ms) = (0, 0);
        }
        Ok(tx.commit()?)
    }

    pub fn expire_permissions(&self) -> Result<()> {
        let mut s = self.0.prepare("SELECT id, body FROM messages WHERE kind='permission' AND body LIKE '%\"pending\"%'")?;
        let rows: Vec<(i64, String)> = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        for (id, body) in rows {
            let mut v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
            if v["status"] != "pending" { continue; }
            v["status"] = "expired".into();
            self.update_message(id, &v.to_string())?;
        }
        Ok(())
    }

    pub fn message(&self, id: i64) -> Result<Option<Message>> {
        Ok(self.0.query_row("SELECT id,op,author,kind,body,at,COALESCE(thread,0),calls FROM messages WHERE id=?", [id], |r| Ok(Message {
            id: r.get(0)?, op: r.get(1)?, author: r.get(2)?, kind: r.get(3)?, body: r.get(4)?, at: r.get(5)?, thread: r.get(6)?, calls: r.get::<_, Option<i64>>(7)?.map(|c| c != 0) })).optional()?)
    }

    pub fn update_message(&self, id: i64, body: &str) -> Result<()> {
        self.0.execute("UPDATE messages SET body=? WHERE id=?", params![body, id])?;
        Ok(())
    }

    /// Orders completed per ship name: her service record, which sets her rank.
    pub fn service(&self) -> Result<Vec<(String, i64)>> {
        let mut s = self.0.prepare("SELECT assignee, COUNT(*) FROM tasks WHERE status='done' AND assignee<>'' GROUP BY assignee")?;
        let v = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deleted_operation_leaves_its_number_and_grants_behind() {
        let db = Db::open(":memory:").unwrap();
        let a = db.create_operation("a", "op", 1, "/x").unwrap();
        db.approve_always(a, 3, "Bash").unwrap();
        db.delete_operation(a).unwrap();
        let b = db.create_operation("b", "op", 1, "/x").unwrap();
        assert!(b > a, "operation {a} was deleted, its number must not come back");
        assert!(!db.approved(a, 3, "Bash").unwrap());
    }

    #[test]
    fn a_run_lasts_until_it_is_ended_or_its_operation_is() {
        let db = Db::open(":memory:").unwrap();
        let ops: Vec<i64> = ["a", "b", "c"].iter().map(|n| db.create_operation(n, "op", 1, "/x").unwrap()).collect();
        let ids: Vec<i64> = ops.iter().map(|o| db.add_run(*o, 1, "bench", "builds", 5, 9).unwrap()).collect();
        let left = || db.runs().unwrap().iter().map(|r| r.id).collect::<Vec<_>>();
        assert!(!db.change_run(ops[1], ids[0], "x", "y", 10).unwrap());
        assert!(db.change_run(ops[0], ids[0], "longer", "builds", 20).unwrap());
        assert!(db.runs().unwrap()[0].what == "longer" && db.runs().unwrap()[0].ends == 20 && db.runs().unwrap()[0].at == 5);
        db.set_operation_status(ops[0], "active").unwrap();
        assert_eq!(left(), ids);
        db.set_operation_status(ops[0], "done").unwrap();
        db.delete_operation(ops[1]).unwrap();
        assert_eq!(left(), [ids[2]]);
        db.end_run(ids[2]).unwrap();
        assert!(left().is_empty());
        assert!(db.add_run(ops[2], 1, "again", "", 5, 9).unwrap() > ids[2], "the number of an ended run must not come back");
    }

    #[test]
    fn a_question_is_closed_once() {
        let db = Db::open(":memory:").unwrap();
        db.add_question(7, 1, 3, Some(900), "Nagato").unwrap();
        db.add_question(8, 2, 3, None, "").unwrap();
        db.set_question_left(7, 800).unwrap();
        assert_eq!(db.questions().unwrap().iter().map(|q| (q.id, q.op, q.ship, q.left)).collect::<Vec<_>>(), [(7, 1, 3, Some(800)), (8, 2, 3, None)]);
        assert!(db.close_question(7).unwrap() && !db.close_question(7).unwrap());
        // Woken once; over when she, and nobody else, has read it.
        db.read_question(8, 2, 3).unwrap();
        assert!(db.send_question(8).unwrap() && !db.send_question(8).unwrap() && db.questions().unwrap()[0].sent);
        db.read_question(8, 2, 4).unwrap();
        assert_eq!(db.questions().unwrap().len(), 1);
        // A wake-up that could not be sent: it waits for him again.
        assert!(db.keep_question(8).unwrap() && !db.questions().unwrap()[0].sent && db.send_question(8).unwrap());
        db.read_question(8, 2, 3).unwrap();
        assert!(db.questions().unwrap().is_empty());
        db.add_question(9, 2, 3, None, "").unwrap();
        db.clear_operation(2).unwrap();
        assert!(db.questions().unwrap().is_empty());
    }

    #[test]
    fn the_clock_gives_the_date_of_another_day_only() {
        let db = Db::open(":memory:").unwrap();
        assert_eq!(db.clock(crate::now()).unwrap().len(), "22:31".len());
        assert_eq!(db.clock(0).unwrap().len(), "1970-01-01 01:00".len());
    }

    fn rows(db: &Db) -> Vec<(String, String, i64, i64, f64, i64)> {
        db.0.prepare("SELECT kind,model,input,cache_read,round(usd,6),calls FROM spending ORDER BY id").unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))).unwrap().map(|r| r.unwrap()).collect()
    }
    fn turn(session: &str, resumed: bool, totals: &[(&str, i64, i64, f64)]) -> Spending {
        Spending { ship: 3, op: 1, session: session.into(), kind: "turn", resumed, calls: 2, ms: 10,
                   totals: totals.iter().map(|(m, i, r, u)| (m.to_string(), [*i, 0, *r, 0], *u)).collect(), ..Default::default() }
    }

    #[test]
    fn spending_is_the_difference_of_running_totals() {
        let db = Db::open(":memory:").unwrap();
        db.add_spending(&turn("s", false, &[("opus", 10, 100, 0.5)])).unwrap();
        // Resumed by a new daemon: the totals go on. A second model joins; the calls are not counted twice.
        db.add_spending(&turn("s", true, &[("opus", 15, 300, 0.75), ("haiku", 4, 0, 0.01)])).unwrap();
        db.add_spending(&turn("s", false, &[("opus", 15, 300, 0.75), ("haiku", 4, 0, 0.01)])).unwrap(); // a /model line: nothing spent
        db.add_spending(&turn("s", false, &[("opus", 3, 30, 0.1), ("haiku", 4, 0, 0.01)])).unwrap(); // totals begun afresh
        let t = |m: &str, i, r, u, c| ("turn".to_string(), m.to_string(), i, r, u, c);
        assert_eq!(rows(&db), [t("opus", 10, 100, 0.5, 2), t("opus", 5, 200, 0.25, 2), t("haiku", 4, 0, 0.01, 0), t("opus", 3, 30, 0.1, 2)]);
        // One-shots have no session: each total is its own.
        for _ in 0..2 { db.add_spending(&turn("", false, &[("haiku", 7, 0, 0.02)])).unwrap(); }
        assert_eq!(rows(&db)[4..], [t("haiku", 7, 0, 0.02, 2), t("haiku", 7, 0, 0.02, 2)]);
    }

    #[test]
    fn an_order_is_under_way_until_done_and_starts_anew_with_another_ship() {
        let path = std::env::temp_dir().join(format!("admiralty-started-{}.db", std::process::id()));
        let path = path.to_str().unwrap();
        let _ = std::fs::remove_file(path);
        let db = Db::open(path).unwrap();
        let add = |who: &str, after: &str| db.add_task(1, "t", "", who, "Nagato", after, "", "").unwrap();
        let (a, b, c) = (add("Mutsu", ""), add("Mutsu", "1"), add("", ""));
        let started = |db: &Db| db.tasks(1).unwrap().iter().map(|t| t["started"].as_i64().unwrap()).collect::<Vec<_>>();
        assert!(db.start_task(1, a, 5).unwrap() && !db.start_task(1, a, 9).unwrap(), "the first start counts");
        assert!(!db.start_task(1, b, 5).unwrap(), "it waits for another");
        assert_eq!(started(&db), [5, 0, 0]);
        db.reassign_task(1, a, "Atago").unwrap();
        assert_eq!(started(&db), [0, 0, 0]);
        // A database of an older version: what a ship had been given is under way.
        db.0.execute_batch("ALTER TABLE tasks DROP COLUMN started").unwrap();
        drop(db);
        assert_eq!(started(&Db::open(path).unwrap()), [1, 0, 0]);
        assert_eq!(started(&Db::open(path).unwrap()), [1, 0, 0]);
        let _ = (c, std::fs::remove_file(path));
    }

    #[test]
    fn an_order_waits_only_for_what_is_not_done() {
        let db = Db::open(":memory:").unwrap();
        let add = |op: i64, after: &str| db.add_task(op, "t", "", "Mutsu", "Nagato", after, "", "").unwrap();
        let status = |id: i64| db.tasks(1).unwrap().into_iter().find(|t| t["id"] == id).unwrap()["status"].as_str().unwrap().to_string();
        let (a, b, elsewhere) = (add(1, ""), add(1, ""), add(2, ""));
        db.complete_task(1, a, "").unwrap();
        db.complete_task(2, elsewhere, "").unwrap();
        assert_eq!([add(1, "1"), add(1, "1,1"), add(1, "1,2"), add(1, "2"), add(1, "99"), add(1, "3")].map(status), ["open", "open", "waiting", "waiting", "waiting", "waiting"]);
        db.complete_task(1, b, "").unwrap();
        assert_eq!(status(add(1, "1,2")), "open");
    }

    #[test]
    fn a_waiting_order_is_released_once() {
        let db = Db::open(":memory:").unwrap();
        let add = |after: &str| db.add_task(1, "t", "", "Mutsu", "Nagato", after, "", "").unwrap();
        let (a, b) = (add(""), add("1"));
        assert_eq!([db.release_task(1, a), db.release_task(1, b), db.release_task(1, b)].map(Result::unwrap), [false, true, false]);
    }

    #[test]
    fn an_order_number_is_never_given_twice() {
        let db = Db::open(":memory:").unwrap();
        let add = |op: i64| db.add_task(op, "t", "", "Mutsu", "Nagato", "", "", "").unwrap();
        assert_eq!((add(1), add(2), add(2)), (1, 2, 3));
        db.clear_operation(2).unwrap();
        assert_eq!(add(1), 4);
        db.delete_operation(1).unwrap();
        assert_eq!(add(2), 5);
        assert!(db.order(3).unwrap().is_none());
    }

    #[test]
    fn a_compaction_is_written_down_and_completed_by_the_next_call() {
        let db = Db::open(":memory:").unwrap();
        let id = db.add_compaction(5, 3, 1, "opus", "due", 56_000, 23_000, 70_000.0, 34_800.0).unwrap();
        db.add_compaction(6, 4, 1, "opus", "asked", 9_000, 100, 0.0, 41_000.0).unwrap();
        db.compacted_to(id, 16_000).unwrap();
        let rows: Vec<(String, i64, Option<i64>)> = db.0.prepare("SELECT why,before,after FROM compactions").unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(Result::unwrap).collect();
        assert_eq!(rows, [("due".into(), 56_000, Some(16_000)), ("asked".into(), 9_000, None)]);
    }

    #[test]
    fn what_a_session_spent_before_the_records_is_set_apart() {
        let db = Db::open(":memory:").unwrap();
        db.add_spending(&turn("old", true, &[("opus", 900, 9000, 5.0)])).unwrap();
        db.add_spending(&turn("old", true, &[("opus", 910, 9100, 5.1)])).unwrap();
        assert_eq!(rows(&db).iter().map(|r| (r.0.as_str(), r.2)).collect::<Vec<_>>(), [("carried", 900), ("turn", 10)]);
    }

    #[test]
    fn an_older_database_opens_twice_and_keeps_its_content() {
        let path = std::env::temp_dir().join(format!("admiralty-test-{}.db", crate::now()));
        let p = path.to_str().unwrap();
        // As the first releases made it, without the later columns and tables.
        Connection::open(p).unwrap().execute_batch("CREATE TABLE operations(id INTEGER PRIMARY KEY, name TEXT, kind TEXT, flagship INTEGER, workdir TEXT, status TEXT);
            INSERT INTO operations VALUES(4,'old','op',1,'/x','active');").unwrap();
        for _ in 0..2 {
            let db = Db::open(p).unwrap();
            assert_eq!(db.operation(4).unwrap().unwrap().name, "old");
            db.add_spending(&turn("s", false, &[("opus", 1, 1, 0.1)])).unwrap();
        }
        assert_eq!(rows(&Db::open(p).unwrap()).len(), 1);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_restart_expires_unanswered_permissions() {
        let db = Db::open(":memory:").unwrap();
        let m = db.add_message(1, "3", "permission", r#"{"id":5,"status":"pending"}"#, 0, 0).unwrap();
        db.expire_permissions().unwrap();
        assert!(db.message(m.id).unwrap().unwrap().body.contains("expired"));
    }
}
