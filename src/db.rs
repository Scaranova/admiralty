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
}

#[derive(Serialize, Clone)]
pub struct Message {
    pub id: i64,
    pub op: i64,
    pub author: String, // "admiral", "system" or a ship id
    pub kind: String,   // "text" or "activity"
    pub body: String,
    pub at: i64,
}

pub struct Db(Connection);

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS ships(id INTEGER PRIMARY KEY, name TEXT UNIQUE, class TEXT, role TEXT,
  persona TEXT, color TEXT, model TEXT, permission_mode TEXT);
CREATE TABLE IF NOT EXISTS operations(id INTEGER PRIMARY KEY, name TEXT, kind TEXT, flagship INTEGER,
  workdir TEXT, status TEXT);
CREATE TABLE IF NOT EXISTS messages(id INTEGER PRIMARY KEY, op INTEGER, author TEXT, kind TEXT,
  body TEXT, at INTEGER);
CREATE TABLE IF NOT EXISTS sessions(ship INTEGER, op INTEGER, session_id TEXT, PRIMARY KEY(ship, op));
";

// Original ship girls; personas only colour the tone, never the work.
const SEED: &[(&str, &str, &str, &str, &str)] = &[
    ("Aoi", "Light cruiser", "flagship",
     "Calm, organised fleet leader. Plans the operation, assigns sorties, reports to the Admiral.", "#4f8cff"),
    ("Kaede", "Destroyer", "scout",
     "Quick and curious. Explores the code, reads docs, gathers intel before anyone acts.", "#ff7a59"),
    ("Shirane", "Battleship", "developer",
     "Steady and thorough. Does the heavy implementation work and keeps changes clean.", "#9b6bff"),
    ("Mio", "Repair ship", "reviewer",
     "Careful and kind. Runs the tests, reviews diffs, patches what is broken.", "#3fbf8f"),
];

impl Db {
    pub fn open(path: &str) -> Result<Self> {
        let c = Connection::open(path)?;
        c.execute_batch(SCHEMA)?;
        let n: i64 = c.query_row("SELECT COUNT(*) FROM ships", [], |r| r.get(0))?;
        if n == 0 {
            for (name, class, role, persona, color) in SEED {
                c.execute("INSERT INTO ships(name,class,role,persona,color,model,permission_mode)
                           VALUES(?,?,?,?,?,'sonnet','acceptEdits')",
                          params![name, class, role, persona, color])?;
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
        let mut s = self.0.prepare("SELECT id,name,kind,flagship,workdir,status FROM operations ORDER BY id DESC")?;
        let v = s.query_map([], |r| Ok(Operation { id: r.get(0)?, name: r.get(1)?, kind: r.get(2)?,
            flagship: r.get(3)?, workdir: r.get(4)?, status: r.get(5)? }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn operation(&self, id: i64) -> Result<Option<Operation>> {
        Ok(self.operations()?.into_iter().find(|o| o.id == id))
    }

    pub fn create_operation(&self, name: &str, kind: &str, flagship: i64, workdir: &str) -> Result<i64> {
        self.0.execute("INSERT INTO operations(name,kind,flagship,workdir,status) VALUES(?,?,?,?,'active')",
                       params![name, kind, flagship, workdir])?;
        Ok(self.0.last_insert_rowid())
    }

    pub fn rename_operation(&self, id: i64, name: &str) -> Result<()> {
        self.0.execute("UPDATE operations SET name=? WHERE id=?", params![name, id])?;
        Ok(())
    }

    pub fn add_message(&self, op: i64, author: &str, kind: &str, body: &str, at: i64) -> Result<Message> {
        self.0.execute("INSERT INTO messages(op,author,kind,body,at) VALUES(?,?,?,?,?)",
                       params![op, author, kind, body, at])?;
        Ok(Message { id: self.0.last_insert_rowid(), op, author: author.into(), kind: kind.into(),
                     body: body.into(), at })
    }

    pub fn messages(&self, op: i64) -> Result<Vec<Message>> {
        let mut s = self.0.prepare("SELECT id,op,author,kind,body,at FROM messages WHERE op=? ORDER BY id")?;
        let v = s.query_map([op], |r| Ok(Message { id: r.get(0)?, op: r.get(1)?, author: r.get(2)?,
            kind: r.get(3)?, body: r.get(4)?, at: r.get(5)? }))?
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
}
