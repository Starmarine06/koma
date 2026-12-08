//! Titles the user plans to watch once they are fully out, and the notes Koma leaves about them.
use super::{Result, Store};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchRow {
    pub media_id: u64,
    pub kind: String,
    pub title: String,
    pub cover: Option<String>,
    /// `finished` (tell me once every episode is out) or `episodes` (tell me about each new one).
    pub mode: String,
    /// Last status AniList reported.
    pub status: Option<String>,
    pub last_episode: u32,
    pub next_at: Option<i64>,
    pub added: i64,
    /// Set once the "fully released" note has gone out.
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: i64,
    pub at: i64,
    pub title: String,
    pub body: String,
    pub media_id: Option<u64>,
    pub kind: Option<String>,
    pub seen: bool,
}

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS watch (
  media_id INTEGER NOT NULL, kind TEXT NOT NULL, title TEXT NOT NULL, cover TEXT,
  mode TEXT NOT NULL DEFAULT 'finished', status TEXT, last_episode INTEGER NOT NULL DEFAULT 0,
  next_at INTEGER, added INTEGER NOT NULL DEFAULT (strftime('%s','now')), done INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (media_id, kind)
);
CREATE TABLE IF NOT EXISTS notes (
  id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL DEFAULT (strftime('%s','now')),
  title TEXT NOT NULL, body TEXT NOT NULL, media_id INTEGER, kind TEXT, seen INTEGER NOT NULL DEFAULT 0
);";

const COLS: &str = "media_id,kind,title,cover,mode,status,last_episode,next_at,added,done";

fn row(r: &rusqlite::Row) -> rusqlite::Result<WatchRow> {
    Ok(WatchRow {
        media_id: r.get::<_, i64>(0)? as u64,
        kind: r.get(1)?,
        title: r.get(2)?,
        cover: r.get(3)?,
        mode: r.get(4)?,
        status: r.get(5)?,
        last_episode: r.get::<_, i64>(6)? as u32,
        next_at: r.get(7)?,
        added: r.get(8)?,
        done: r.get::<_, i64>(9)? != 0,
    })
}

impl Store {
    /// Adds a title to the watch list, or updates its title, cover and mode if it is already there.
    pub fn watch_add(&self, w: &WatchRow) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "INSERT INTO watch(media_id,kind,title,cover,mode,status,last_episode,next_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT(media_id,kind) DO UPDATE SET title=excluded.title, cover=excluded.cover, mode=excluded.mode,
               done=CASE WHEN watch.mode<>excluded.mode THEN 0 ELSE watch.done END",
            params![w.media_id as i64, w.kind, w.title, w.cover, w.mode, w.status, w.last_episode as i64, w.next_at],
        )?;
        Ok(())
    }

    pub fn watch_remove(&self, media_id: u64, kind: &str) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "DELETE FROM watch WHERE media_id=?1 AND kind=?2",
            params![media_id as i64, kind],
        )?;
        Ok(())
    }

    pub fn watch_get(&self, media_id: u64, kind: &str) -> Result<Option<WatchRow>> {
        let c = self.conn.lock().unwrap();
        c.query_row(
            &format!("SELECT {COLS} FROM watch WHERE media_id=?1 AND kind=?2"),
            params![media_id as i64, kind],
            row,
        )
        .optional()
    }

    pub fn watch_list(&self) -> Result<Vec<WatchRow>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(&format!(
            "SELECT {COLS} FROM watch ORDER BY done, COALESCE(next_at, 9999999999), title"
        ))?;
        st.query_map([], row)?.collect()
    }

    pub fn watch_update(
        &self,
        media_id: u64,
        kind: &str,
        status: Option<&str>,
        last_episode: u32,
        next_at: Option<i64>,
        done: bool,
    ) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "UPDATE watch SET status=?3, last_episode=?4, next_at=?5, done=?6 WHERE media_id=?1 AND kind=?2",
            params![media_id as i64, kind, status, last_episode as i64, next_at, done as i64],
        )?;
        Ok(())
    }

    pub fn note_add(
        &self,
        title: &str,
        body: &str,
        media_id: Option<u64>,
        kind: Option<&str>,
    ) -> Result<i64> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "INSERT INTO notes(title,body,media_id,kind) VALUES(?1,?2,?3,?4)",
            params![title, body, media_id.map(|m| m as i64), kind],
        )?;
        // keep the log short
        c.execute(
            "DELETE FROM notes WHERE id NOT IN (SELECT id FROM notes ORDER BY id DESC LIMIT 200)",
            [],
        )?;
        Ok(c.last_insert_rowid())
    }

    pub fn notes(&self) -> Result<Vec<Note>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(
            "SELECT id,at,title,body,media_id,kind,seen FROM notes ORDER BY id DESC LIMIT 100",
        )?;
        st.query_map([], |r| {
            Ok(Note {
                id: r.get(0)?,
                at: r.get(1)?,
                title: r.get(2)?,
                body: r.get(3)?,
                media_id: r.get::<_, Option<i64>>(4)?.map(|m| m as u64),
                kind: r.get(5)?,
                seen: r.get::<_, i64>(6)? != 0,
            })
        })?
        .collect()
    }

    pub fn notes_seen(&self) -> Result<()> {
        self.conn
            .lock()
            .unwrap()
            .execute("UPDATE notes SET seen=1", [])?;
        Ok(())
    }

    pub fn notes_clear(&self) -> Result<()> {
        self.conn.lock().unwrap().execute("DELETE FROM notes", [])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(id: u64) -> WatchRow {
        WatchRow {
            media_id: id,
            kind: "anime".into(),
            title: "T".into(),
            cover: None,
            mode: "finished".into(),
            status: None,
            last_episode: 0,
            next_at: None,
            added: 0,
            done: false,
        }
    }

    #[test]
    fn watch_list_roundtrip_and_mode_change_rearms() {
        let s = Store::in_memory().unwrap();
        s.watch_add(&w(1)).unwrap();
        s.watch_update(1, "anime", Some("FINISHED"), 12, None, true)
            .unwrap();
        assert!(s.watch_get(1, "anime").unwrap().unwrap().done);
        s.watch_add(&w(1)).unwrap();
        assert!(
            s.watch_get(1, "anime").unwrap().unwrap().done,
            "same mode keeps it done"
        );
        let mut other = w(1);
        other.mode = "episodes".into();
        s.watch_add(&other).unwrap();
        assert!(
            !s.watch_get(1, "anime").unwrap().unwrap().done,
            "a new mode asks again"
        );
        s.watch_remove(1, "anime").unwrap();
        assert!(s.watch_list().unwrap().is_empty());
    }

    #[test]
    fn notes_keep_order_and_mark_seen() {
        let s = Store::in_memory().unwrap();
        s.note_add("a", "x", Some(3), Some("anime")).unwrap();
        s.note_add("b", "y", None, None).unwrap();
        let n = s.notes().unwrap();
        assert_eq!((n[0].title.as_str(), n[0].seen), ("b", false));
        s.notes_seen().unwrap();
        assert!(s.notes().unwrap().iter().all(|n| n.seen));
        s.notes_clear().unwrap();
        assert!(s.notes().unwrap().is_empty());
    }
}
