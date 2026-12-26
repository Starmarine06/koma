//! Local persistence: settings (including the tracker token) and watch/read progress.
pub mod backup;
pub mod films;
pub mod secret;
pub mod watch;
use koma_core::Progress;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;
use std::sync::Mutex;

pub struct Store {
    conn: Mutex<Connection>,
    /// The keyring entry this database's sign-in is kept under (Linux). Extra profiles get their own.
    account: String,
}

/// Version of the tables this build expects, stored in SQLite's `user_version`. A database from before
/// versioning reports 0 and already has version 1's tables. Future changes add a step that runs only
/// when the stored version is lower, so each one happens exactly once.
pub const SCHEMA_VERSION: i64 = 2;

/// Before an update changes the tables of an existing database, saves it as it was next to it
/// (`koma.before-v2.db`), without the sign-in. A copy that can't be made doesn't stop the app.
fn keep_a_copy(path: &Path) {
    let _ = (|| -> Result<()> {
        if !path.is_file() {
            return Ok(());
        }
        let copy = path.with_extension(format!("before-v{SCHEMA_VERSION}.db"));
        let conn = Connection::open(path)?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        let tables: i64 = conn.query_row("SELECT count(*) FROM sqlite_master WHERE type='table'", [], |r| r.get(0))?;
        if version >= SCHEMA_VERSION || tables == 0 || copy.exists() {
            return Ok(());
        }
        conn.execute("VACUUM INTO ?1", [copy.to_string_lossy()])?;
        Connection::open(&copy)?.execute_batch("DELETE FROM settings WHERE key='token'; VACUUM;")?;
        Ok(())
    })();
}

pub type StoreError = rusqlite::Error;
pub type Result<T> = std::result::Result<T, StoreError>;

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        keep_a_copy(path);
        Self::from_conn(Connection::open(path)?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::from_conn(Connection::open_in_memory()?)
    }

    /// Opens the database. A damaged file (not a database, or corrupt) is moved aside with its
    /// `-wal` and `-shm` companions and a new one is created, so the app still starts. Returns where
    /// the damaged file went. Any other error, such as a lock held by another instance, leaves the file alone.
    pub fn open_recovering(path: &Path) -> Result<(Self, Option<std::path::PathBuf>)> {
        let err = match Self::open(path) {
            Ok(store) => return Ok((store, None)),
            Err(err) => err,
        };
        let damaged = matches!(
            &err,
            rusqlite::Error::SqliteFailure(e, _)
                if matches!(e.code, rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt)
        );
        if !damaged {
            return Err(err);
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let aside = path.with_extension(format!("damaged-{stamp}"));
        if std::fs::rename(path, &aside).is_err() {
            return Err(err);
        }
        for suffix in ["-wal", "-shm"] {
            let companion = std::path::PathBuf::from(format!("{}{suffix}", path.display()));
            if companion.exists() {
                let _ = std::fs::rename(&companion, format!("{}{suffix}", aside.display()));
            }
        }
        Ok((Self::open(path)?, Some(aside)))
    }

    fn from_conn(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS progress (
               media_id INTEGER PRIMARY KEY,
               number REAL NOT NULL,
               position REAL NOT NULL,
               updated INTEGER NOT NULL DEFAULT (strftime('%s','now'))
             );
             CREATE TABLE IF NOT EXISTS repos (url TEXT PRIMARY KEY);
             CREATE TABLE IF NOT EXISTS extensions (
               id TEXT PRIMARY KEY, format TEXT NOT NULL, name TEXT NOT NULL, lang TEXT NOT NULL,
               kind TEXT NOT NULL, version TEXT NOT NULL, nsfw INTEGER NOT NULL, icon TEXT,
               code TEXT NOT NULL, manifest TEXT, repo TEXT
             );
             CREATE TABLE IF NOT EXISTS links (
               media_id INTEGER NOT NULL, kind TEXT NOT NULL, source_id TEXT NOT NULL,
               url TEXT NOT NULL, title TEXT NOT NULL,
               PRIMARY KEY (media_id, kind)
             );
             CREATE TABLE IF NOT EXISTS downloads (
               id INTEGER PRIMARY KEY AUTOINCREMENT, media_id INTEGER NOT NULL, kind TEXT NOT NULL,
               title TEXT NOT NULL, chapter TEXT NOT NULL, path TEXT NOT NULL,
               state TEXT NOT NULL, done INTEGER NOT NULL DEFAULT 0, total INTEGER NOT NULL DEFAULT 0,
               cover TEXT, UNIQUE(media_id, kind, chapter)
             );",
        )?;
        conn.execute_batch(watch::SCHEMA)?;
        conn.execute_batch(films::SCHEMA)?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version < SCHEMA_VERSION {
            // all or nothing: a half-done upgrade would leave a database that can't be opened again
            let tx = conn.unchecked_transaction()?;
            if version < 2 {
                // download queue columns, and the title joins the key so unlinked shows don't share rows
                tx.execute_batch(
                    "CREATE TABLE downloads_new (
                       id INTEGER PRIMARY KEY AUTOINCREMENT, media_id INTEGER NOT NULL, kind TEXT NOT NULL,
                       title TEXT NOT NULL, chapter TEXT NOT NULL, path TEXT NOT NULL,
                       state TEXT NOT NULL, done INTEGER NOT NULL DEFAULT 0, total INTEGER NOT NULL DEFAULT 0,
                       cover TEXT, prio INTEGER NOT NULL DEFAULT 0, request TEXT NOT NULL DEFAULT '',
                       meta TEXT NOT NULL DEFAULT '', UNIQUE(media_id, kind, title, chapter)
                     );
                     INSERT INTO downloads_new(id,media_id,kind,title,chapter,path,state,done,total,cover)
                       SELECT id,media_id,kind,title,chapter,path,state,done,total,cover FROM downloads;
                     DROP TABLE downloads;
                     ALTER TABLE downloads_new RENAME TO downloads;",
                )?;
            }
            // migrations from older versions go here, in order, before the stamp below
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            tx.commit()?;
        }
        // profiles keep their database in profiles/<id>/
        let account = conn
            .path()
            .map(std::path::Path::new)
            .and_then(|p| p.parent())
            .filter(|d| d.parent().is_some_and(|p| p.ends_with("profiles")))
            .and_then(|d| d.file_name())
            .map_or_else(|| "anilist".to_string(), |id| format!("anilist-{}", id.to_string_lossy()));
        Ok(Self {
            conn: Mutex::new(conn),
            account,
        })
    }

    pub fn get(&self, key: &str) -> Result<Option<String>> {
        let c = self.conn.lock().unwrap();
        c.query_row("SELECT value FROM settings WHERE key=?1", [key], |r| {
            r.get(0)
        })
        .optional()
    }

    pub fn set(&self, key: &str, value: &str) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "INSERT INTO settings(key,value) VALUES(?1,?2)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn settings_with_prefix(&self, prefix: &str) -> Result<Vec<(String, String)>> {
        let c = self.conn.lock().unwrap();
        let mut st =
            c.prepare("SELECT key,value FROM settings WHERE substr(key,1,length(?1))=?1")?;
        st.query_map([prefix], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    }

    pub fn remove(&self, key: &str) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute("DELETE FROM settings WHERE key=?1", [key])?;
        Ok(())
    }

    pub fn save_progress(&self, p: &Progress) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "INSERT INTO progress(media_id,number,position) VALUES(?1,?2,?3)
             ON CONFLICT(media_id) DO UPDATE SET number=excluded.number,
               position=excluded.position, updated=strftime('%s','now')",
            params![p.media_id as i64, p.number, p.position],
        )?;
        Ok(())
    }

    pub fn progress(&self, media_id: u64) -> Result<Option<Progress>> {
        let c = self.conn.lock().unwrap();
        c.query_row(
            "SELECT media_id,number,position FROM progress WHERE media_id=?1",
            [media_id as i64],
            |r| {
                Ok(Progress {
                    media_id: r.get::<_, i64>(0)? as u64,
                    number: r.get(1)?,
                    position: r.get(2)?,
                })
            },
        )
        .optional()
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct InstalledRow {
    pub id: String,
    pub format: String,
    pub name: String,
    pub lang: String,
    pub kind: String,
    pub version: String,
    pub nsfw: bool,
    pub icon: Option<String>,
    pub repo: Option<String>,
}

/// An installed extension that a new install would overwrite: same id and format, but from another
/// repository (or a different origin). Installs are keyed by the id a script declares, and two repositories
/// can declare the same one, so the new install must not silently replace the other.
pub fn conflicting_install<'a>(installed: &'a [InstalledRow], new: &InstalledRow) -> Option<&'a InstalledRow> {
    installed
        .iter()
        .find(|r| r.id == new.id && r.format == new.format && r.repo != new.repo)
}

pub struct ExtensionRecord<'a> {
    pub row: &'a InstalledRow,
    pub code: &'a str,
    pub manifest: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Link {
    pub media_id: u64,
    pub kind: String,
    pub source_id: String,
    pub url: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DownloadRow {
    pub id: i64,
    pub media_id: u64,
    pub kind: String,
    pub title: String,
    pub chapter: String,
    pub path: String,
    pub state: String,
    pub done: u32,
    pub total: u32,
    pub cover: Option<String>,
    /// Queue order: lower starts first, ties go by id.
    #[serde(default)]
    pub prio: i64,
}

impl Store {
    pub fn add_repo(&self, url: &str) -> Result<()> {
        self.conn
            .lock()
            .unwrap()
            .execute("INSERT OR IGNORE INTO repos(url) VALUES(?1)", [url])?;
        Ok(())
    }

    pub fn remove_repo(&self, url: &str) -> Result<()> {
        self.conn
            .lock()
            .unwrap()
            .execute("DELETE FROM repos WHERE url=?1", [url])?;
        Ok(())
    }

    pub fn repos(&self) -> Result<Vec<String>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare("SELECT url FROM repos ORDER BY rowid")?;
        st.query_map([], |r| r.get(0))?.collect()
    }

    pub fn install_extension(&self, e: &ExtensionRecord) -> Result<()> {
        let r = e.row;
        self.conn.lock().unwrap().execute(
            "INSERT INTO extensions(id,format,name,lang,kind,version,nsfw,icon,code,manifest,repo)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
             ON CONFLICT(id) DO UPDATE SET format=excluded.format,name=excluded.name,lang=excluded.lang,
               kind=excluded.kind,version=excluded.version,nsfw=excluded.nsfw,icon=excluded.icon,
               code=excluded.code,manifest=excluded.manifest,repo=excluded.repo",
            params![r.id, r.format, r.name, r.lang, r.kind, r.version, r.nsfw as i64, r.icon, e.code, e.manifest, r.repo],
        )?;
        Ok(())
    }

    /// Refuses an install that would replace an extension from another origin. Reinstalling or updating
    /// from the same origin still goes through, as before.
    pub fn check_install_origin(&self, row: &InstalledRow) -> std::result::Result<(), String> {
        let all = self.installed().map_err(|e| e.to_string())?;
        match conflicting_install(&all, row) {
            Some(other) => Err(format!(
                "{} is already installed from another repository ({}); remove it first",
                other.name,
                other.repo.as_deref().unwrap_or("added by URL")
            )),
            None => Ok(()),
        }
    }

    pub fn installed(&self) -> Result<Vec<InstalledRow>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(
            "SELECT id,format,name,lang,kind,version,nsfw,icon,repo FROM extensions ORDER BY name",
        )?;
        st.query_map([], |r| {
            Ok(InstalledRow {
                id: r.get(0)?,
                format: r.get(1)?,
                name: r.get(2)?,
                lang: r.get(3)?,
                kind: r.get(4)?,
                version: r.get(5)?,
                nsfw: r.get::<_, i64>(6)? != 0,
                icon: r.get(7)?,
                repo: r.get(8)?,
            })
        })?
        .collect()
    }

    /// (format, code, manifest) for one installed extension.
    pub fn extension_code(&self, id: &str) -> Result<Option<(String, String, Option<String>)>> {
        let c = self.conn.lock().unwrap();
        c.query_row(
            "SELECT format,code,manifest FROM extensions WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
    }

    pub fn remove_extension(&self, id: &str) -> Result<()> {
        self.conn
            .lock()
            .unwrap()
            .execute("DELETE FROM extensions WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn save_link(&self, l: &Link) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "INSERT INTO links(media_id,kind,source_id,url,title) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(media_id,kind) DO UPDATE SET source_id=excluded.source_id,url=excluded.url,title=excluded.title",
            params![l.media_id as i64, l.kind, l.source_id, l.url, l.title],
        )?;
        Ok(())
    }

    pub fn link(&self, media_id: u64, kind: &str) -> Result<Option<Link>> {
        let c = self.conn.lock().unwrap();
        c.query_row(
            "SELECT media_id,kind,source_id,url,title FROM links WHERE media_id=?1 AND kind=?2",
            params![media_id as i64, kind],
            |r| {
                Ok(Link {
                    media_id: r.get::<_, i64>(0)? as u64,
                    kind: r.get(1)?,
                    source_id: r.get(2)?,
                    url: r.get(3)?,
                    title: r.get(4)?,
                })
            },
        )
        .optional()
    }

    pub fn clear_link(&self, media_id: u64, kind: &str) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "DELETE FROM links WHERE media_id=?1 AND kind=?2",
            params![media_id as i64, kind],
        )?;
        Ok(())
    }

    pub fn add_download(&self, d: &DownloadRow) -> Result<i64> {
        let c = self.conn.lock().unwrap();
        // a show known to AniList is the same one whatever its title says; others are told apart by title
        let existing: Option<i64> = c
            .query_row(
                "SELECT id FROM downloads WHERE media_id=?1 AND kind=?2 AND chapter=?3 AND (?1!=0 OR title=?4)",
                params![d.media_id as i64, d.kind, d.chapter, d.title],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            c.execute(
                "UPDATE downloads SET path=?2,state=?3,done=0,total=?4 WHERE id=?1",
                params![id, d.path, d.state, d.total],
            )?;
            return Ok(id);
        }
        c.execute(
            "INSERT INTO downloads(media_id,kind,title,chapter,path,state,done,total,cover)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![d.media_id as i64, d.kind, d.title, d.chapter, d.path, d.state, d.done, d.total, d.cover],
        )?;
        Ok(c.last_insert_rowid())
    }

    pub fn update_download(&self, id: i64, state: &str, done: u32, total: u32) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "UPDATE downloads SET state=?2,done=?3,total=?4 WHERE id=?1",
            params![id, state, done, total],
        )?;
        Ok(())
    }

    pub fn downloads(&self) -> Result<Vec<DownloadRow>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare("SELECT id,media_id,kind,title,chapter,path,state,done,total,cover,prio FROM downloads ORDER BY id DESC")?;
        st.query_map([], |r| {
            Ok(DownloadRow {
                id: r.get(0)?,
                media_id: r.get::<_, i64>(1)? as u64,
                kind: r.get(2)?,
                title: r.get(3)?,
                chapter: r.get(4)?,
                path: r.get(5)?,
                state: r.get(6)?,
                done: r.get(7)?,
                total: r.get(8)?,
                cover: r.get(9)?,
                prio: r.get(10)?,
            })
        })?
        .collect()
    }

    pub fn set_download_prio(&self, id: i64, prio: i64) -> Result<()> {
        self.conn.lock().unwrap().execute("UPDATE downloads SET prio=?2 WHERE id=?1", params![id, prio])?;
        Ok(())
    }

    /// The saved request (JSON) and the queue details (JSON) of a download; empty when there are none.
    pub fn download_meta(&self, id: i64) -> Result<(String, String)> {
        let c = self.conn.lock().unwrap();
        Ok(c.query_row("SELECT request,meta FROM downloads WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?
            .unwrap_or_default())
    }

    pub fn set_download_meta(&self, id: i64, request: &str, meta: &str) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "UPDATE downloads SET request=?2,meta=?3 WHERE id=?1",
            params![id, request, meta],
        )?;
        Ok(())
    }

    pub fn download(&self, id: i64) -> Result<Option<DownloadRow>> {
        Ok(self.downloads()?.into_iter().find(|d| d.id == id))
    }

    pub fn remove_download(&self, id: i64) -> Result<()> {
        self.conn
            .lock()
            .unwrap()
            .execute("DELETE FROM downloads WHERE id=?1", [id])?;
        Ok(())
    }
}

/// Stable 64-bit FNV-1a hash, used to name cached files. Not for security.
pub fn cache_name(url: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in url.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_roundtrip_and_overwrite() {
        let s = Store::in_memory().unwrap();
        assert_eq!(s.get("token").unwrap(), None);
        s.set("token", "a").unwrap();
        s.set("token", "b").unwrap();
        assert_eq!(s.get("token").unwrap().as_deref(), Some("b"));
        s.remove("token").unwrap();
        assert_eq!(s.get("token").unwrap(), None);
    }

    #[test]
    fn progress_upserts() {
        let s = Store::in_memory().unwrap();
        s.save_progress(&Progress {
            media_id: 9,
            number: 3.0,
            position: 10.0,
        })
        .unwrap();
        s.save_progress(&Progress {
            media_id: 9,
            number: 4.0,
            position: 0.5,
        })
        .unwrap();
        let p = s.progress(9).unwrap().unwrap();
        assert_eq!((p.number, p.position), (4.0, 0.5));
        assert!(s.progress(1).unwrap().is_none());
    }

    #[test]
    fn repos_extensions_links_downloads() {
        let s = Store::in_memory().unwrap();
        s.add_repo("https://a/index.json").unwrap();
        s.add_repo("https://a/index.json").unwrap();
        assert_eq!(s.repos().unwrap().len(), 1);
        let row = InstalledRow {
            id: "1".into(),
            format: "mangayomi".into(),
            name: "Z".into(),
            lang: "en".into(),
            kind: "anime".into(),
            version: "1".into(),
            nsfw: false,
            icon: None,
            repo: None,
        };
        s.install_extension(&ExtensionRecord {
            row: &row,
            code: "v1",
            manifest: None,
        })
        .unwrap();
        s.install_extension(&ExtensionRecord {
            row: &row,
            code: "v2",
            manifest: Some("{}"),
        })
        .unwrap();
        assert_eq!(s.installed().unwrap().len(), 1);
        assert_eq!(s.extension_code("1").unwrap().unwrap().1, "v2");
        s.remove_extension("1").unwrap();
        assert!(s.extension_code("1").unwrap().is_none());

        let l = Link {
            media_id: 5,
            kind: "anime".into(),
            source_id: "1".into(),
            url: "/x".into(),
            title: "T".into(),
        };
        s.save_link(&l).unwrap();
        assert_eq!(s.link(5, "anime").unwrap().unwrap(), l);
        assert!(s.link(5, "manga").unwrap().is_none());
        s.clear_link(5, "anime").unwrap();
        assert!(s.link(5, "anime").unwrap().is_none());

        let d = DownloadRow {
            id: 0,
            media_id: 5,
            kind: "manga".into(),
            title: "T".into(),
            chapter: "1".into(),
            path: "p".into(),
            state: "queued".into(),
            done: 0,
            total: 10,
            cover: None,
            prio: 0,
        };
        let id = s.add_download(&d).unwrap();
        s.update_download(id, "done", 10, 10).unwrap();
        assert_eq!(s.download(id).unwrap().unwrap().state, "done");
        assert_eq!(
            s.add_download(&d).unwrap(),
            id,
            "same chapter reuses its row"
        );
        s.remove_download(id).unwrap();
        assert!(s.downloads().unwrap().is_empty());
    }

    #[test]
    fn download_queue_fields_round_trip() {
        let s = Store::in_memory().unwrap();
        let d = DownloadRow {
            id: 0,
            media_id: 9,
            kind: "anime".into(),
            title: "T".into(),
            chapter: "1".into(),
            path: "T/1.mp4".into(),
            state: "queued".into(),
            done: 0,
            total: 0,
            cover: None,
            prio: 0,
        };
        let id = s.add_download(&d).unwrap();
        s.set_download_prio(id, -3).unwrap();
        s.set_download_meta(id, "{\"a\":1}", "{\"magnet\":\"magnet:?x\"}").unwrap();
        assert_eq!(s.download(id).unwrap().unwrap().prio, -3);
        assert_eq!(s.download_meta(id).unwrap(), ("{\"a\":1}".to_string(), "{\"magnet\":\"magnet:?x\"}".to_string()));
        assert_eq!(s.download_meta(999).unwrap(), (String::new(), String::new()));
    }

    #[test]
    fn a_new_database_is_stamped_and_reopens() {
        let s = Store::in_memory().unwrap();
        let v: i64 = s.conn.lock().unwrap().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, SCHEMA_VERSION);
    }

    #[test]
    fn a_damaged_file_is_set_aside_and_replaced() {
        let dir = std::env::temp_dir().join(format!("koma-store-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("koma.db");
        std::fs::write(&path, b"this is not a sqlite database at all, just text padding padding padding").unwrap();
        let (store, aside) = Store::open_recovering(&path).unwrap();
        let aside = aside.expect("the damaged file is kept");
        assert!(aside.exists());
        store.set("k", "v").unwrap();
        assert_eq!(store.get("k").unwrap().as_deref(), Some("v"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_healthy_file_is_left_alone() {
        let dir = std::env::temp_dir().join(format!("koma-store-ok-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("koma.db");
        {
            let (s, aside) = Store::open_recovering(&path).unwrap();
            assert!(aside.is_none());
            s.set("k", "kept").unwrap();
        }
        let (s, aside) = Store::open_recovering(&path).unwrap();
        assert!(aside.is_none());
        assert_eq!(s.get("k").unwrap().as_deref(), Some("kept"));
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cache_name_is_stable_and_distinct() {
        assert_eq!(cache_name("a"), cache_name("a"));
        assert_ne!(cache_name("a"), cache_name("b"));
        assert_eq!(cache_name("a").len(), 16);
    }
}
#[cfg(test)]
mod origin_tests {
    use super::*;

    fn row(id: &str, repo: Option<&str>) -> InstalledRow {
        InstalledRow {
            id: id.into(),
            format: "mangayomi".into(),
            name: "n".into(),
            lang: "en".into(),
            kind: "manga".into(),
            version: "1".into(),
            nsfw: false,
            icon: None,
            repo: repo.map(str::to_owned),
        }
    }

    #[test]
    fn same_id_from_another_repo_conflicts() {
        let installed = vec![row("7", Some("https://a.example/index.json"))];
        assert!(conflicting_install(&installed, &row("7", Some("https://b.example/index.json"))).is_some());
        assert!(conflicting_install(&installed, &row("7", None)).is_some());
    }

    #[test]
    fn same_origin_updates_and_new_ids_do_not_conflict() {
        let installed = vec![row("7", Some("https://a.example/index.json"))];
        assert!(conflicting_install(&installed, &row("7", Some("https://a.example/index.json"))).is_none());
        assert!(conflicting_install(&installed, &row("8", Some("https://b.example/index.json"))).is_none());
    }

    #[test]
    fn a_copy_is_kept_before_an_upgrade_without_the_sign_in() {
        let dir = std::env::temp_dir().join(format!("koma-keep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("koma.db");
        let copy = dir.join(format!("koma.before-v{SCHEMA_VERSION}.db"));
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
            INSERT INTO settings VALUES ('token','secret'), ('theme','dark'); PRAGMA user_version=1;").unwrap();
        drop(c);
        keep_a_copy(&path);
        let c = rusqlite::Connection::open(&copy).unwrap();
        let keys: String = c.query_row("SELECT group_concat(key) FROM settings", [], |r| r.get(0)).unwrap();
        let v: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!((keys.as_str(), v), ("theme", 1));
        drop(c);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_old_database_upgrades_and_keeps_its_downloads() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE downloads (
               id INTEGER PRIMARY KEY AUTOINCREMENT, media_id INTEGER NOT NULL, kind TEXT NOT NULL,
               title TEXT NOT NULL, chapter TEXT NOT NULL, path TEXT NOT NULL,
               state TEXT NOT NULL, done INTEGER NOT NULL DEFAULT 0, total INTEGER NOT NULL DEFAULT 0,
               cover TEXT, UNIQUE(media_id, kind, chapter)
             );
             INSERT INTO downloads(media_id,kind,title,chapter,path,state,done,total) VALUES(0,'anime','Show A','Episode 1','a/1.mp4','done',1,1);
             PRAGMA user_version=1;",
        )
        .unwrap();
        let s = Store::from_conn(c).unwrap();
        let rows = s.downloads().unwrap();
        assert_eq!((rows.len(), rows[0].title.as_str(), rows[0].state.as_str()), (1, "Show A", "done"));
        // another unlinked show's episode 1 gets its own row
        let mut other = rows[0].clone();
        other.title = "Show B".into();
        other.path = "b/1.mp4".into();
        assert_ne!(s.add_download(&other).unwrap(), rows[0].id);
        assert_eq!(s.downloads().unwrap().len(), 2);
    }
}
