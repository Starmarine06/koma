//! One-file backup of the user's data: building it, checking a file before anything is written, and
//! merging or replacing from it. Passwords, the sign-in token, the cached account and this machine's
//! own paths never go in, and the importer drops them too if a file carries them.
use crate::watch::WatchRow;
use crate::{InstalledRow, Link, Result, Store, conflicting_install};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const FORMAT: &str = "koma-backup";
/// Bumped when the shape changes in a way an older Koma can't read. Older files stay readable.
pub const VERSION: u32 = 1;
const MAX_ROWS: usize = 50_000;
const MAX_TEXT: usize = 1 << 20;
/// One setting: the watch log alone passes a megabyte after a few thousand episodes.
const MAX_VALUE: usize = 16 << 20;
/// Lists kept as one setting each, which a merge combines. Each reader drops the duplicates itself.
const MERGED_LISTS: [&str; 3] = ["watch_history", "activity_log", "hidden_titles"];
const MAX_CODE: usize = 4 << 20;
const MAX_LOCAL: usize = 5_000;

/// Settings that belong to this PC, not to the person.
const MACHINE_SETTINGS: [&str; 3] = ["mpv_path", "ffmpeg_path", "downloads_dir"];
/// Browser-side copies that are rebuilt on their own.
const CACHE_LOCAL: [&str; 3] = ["koma.feed", "koma.cardinfo", "koma.streams"];
/// Any key containing one of these is treated as a secret.
const SECRET_WORDS: [&str; 9] = ["token", "secret", "pass", "apikey", "api_key", "auth", "cookie", "session", "viewer"];

/// True when a database setting belongs in a backup.
pub fn exportable_setting(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    if key.is_empty() || key.len() > 200 || k.starts_with("update_") || MACHINE_SETTINGS.contains(&k.as_str()) {
        return false;
    }
    // a source's own preferences may name a key anything ("realDebridKey")
    if k.starts_with("pref:") && k.contains("key") {
        return false;
    }
    !SECRET_WORDS.iter().any(|w| k.contains(w))
}

/// True when a browser-side `koma.*` entry belongs in a backup.
pub fn exportable_local(key: &str) -> bool {
    key.starts_with("koma.") && key.len() <= 200 && !CACHE_LOCAL.contains(&key) && exportable_setting(key)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtRow {
    pub id: String,
    pub format: String,
    pub name: String,
    pub lang: String,
    pub kind: String,
    pub version: String,
    pub nsfw: bool,
    pub icon: Option<String>,
    pub repo: Option<String>,
    pub code: String,
    pub manifest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProgressRow {
    pub media_id: u64,
    pub number: f64,
    pub position: f64,
    pub updated: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FilmRow {
    pub imdb: String,
    pub kind: String,
    pub title: String,
    pub year: Option<String>,
    pub poster: Option<String>,
    pub runtime: Option<i64>,
    pub genres: Option<String>,
    pub watchlist: bool,
    pub liked: bool,
    pub watched: bool,
    pub rating: Option<f64>,
    pub review: Option<String>,
    pub updated: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiaryRow {
    pub imdb: String,
    pub watched_on: String,
    pub rating: Option<f64>,
    pub rewatch: bool,
    pub review: Option<String>,
    pub tags: Option<String>,
    pub logged: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListRow {
    pub name: String,
    pub description: Option<String>,
    pub created: i64,
    /// Film ids in the order they were added.
    pub items: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Bundle {
    pub format: String,
    pub version: u32,
    #[serde(default)]
    pub app_version: String,
    #[serde(default)]
    pub created: i64,
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
    #[serde(default)]
    pub local: BTreeMap<String, String>,
    #[serde(default)]
    pub repos: Vec<String>,
    #[serde(default)]
    pub extensions: Vec<ExtRow>,
    #[serde(default)]
    pub links: Vec<Link>,
    #[serde(default)]
    pub progress: Vec<ProgressRow>,
    #[serde(default)]
    pub watch: Vec<WatchRow>,
    #[serde(default)]
    pub films: Vec<FilmRow>,
    #[serde(default)]
    pub diary: Vec<DiaryRow>,
    #[serde(default)]
    pub lists: Vec<ListRow>,
}

/// How many rows of each kind a backup holds, for the preview.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Counts {
    pub settings: usize,
    pub local: usize,
    pub repos: usize,
    pub extensions: usize,
    pub links: usize,
    pub progress: usize,
    pub watch: usize,
    pub films: usize,
    pub diary: usize,
    pub lists: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Keep what is here, add what the file has, and let the file's copy win on a clash.
    Merge,
    /// Empty the backed-up parts first, then load the file.
    Replace,
}

impl Bundle {
    pub fn counts(&self) -> Counts {
        Counts {
            settings: self.settings.len(),
            local: self.local.len(),
            repos: self.repos.len(),
            extensions: self.extensions.len(),
            links: self.links.len(),
            progress: self.progress.len(),
            watch: self.watch.len(),
            films: self.films.len(),
            diary: self.diary.len(),
            lists: self.lists.len(),
        }
    }
}

/// Reads a backup file's text. Checks the format and version first, so a file from a newer Koma gets a
/// clear message instead of a parse error. Nothing is changed here.
pub fn parse(text: &str) -> std::result::Result<Bundle, String> {
    let raw: serde_json::Value = serde_json::from_str(text).map_err(|_| "That file isn't valid JSON.".to_string())?;
    if raw.get("format").and_then(|v| v.as_str()) != Some(FORMAT) {
        return Err("That isn't a Koma backup.".into());
    }
    let version = raw.get("version").and_then(|v| v.as_u64()).unwrap_or(0);
    if version == 0 {
        return Err("That backup has no version, so Koma can't read it.".into());
    }
    if version > VERSION as u64 {
        return Err("That backup was made by a newer Koma. Update Koma to open it.".into());
    }
    let b: Bundle = serde_json::from_value(raw).map_err(|_| "That backup is damaged or has the wrong shape.".to_string())?;
    validate(&b)?;
    Ok(b)
}

fn bad(what: &str) -> String {
    format!("That backup has a bad {what}.")
}

fn plain(s: &str, max: usize) -> bool {
    s.len() <= max && !s.chars().any(|c| c.is_control())
}

/// Text a person typed, where line breaks and tabs belong.
fn prose(s: &str) -> bool {
    s.len() <= MAX_TEXT && !s.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}

fn ident(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-:".contains(&b))
}

fn http_url(s: &str) -> bool {
    plain(s, 4096) && (s.starts_with("https://") || s.starts_with("http://"))
}

fn kind(s: &str) -> bool {
    s == "anime" || s == "manga"
}

fn finite(v: Option<f64>) -> bool {
    v.is_none_or(f64::is_finite)
}

/// Checks every field and size before anything is written. Rejects the whole file on the first problem.
pub fn validate(b: &Bundle) -> std::result::Result<(), String> {
    if b.format != FORMAT || b.version == 0 || b.version > VERSION {
        return Err("That isn't a Koma backup I can read.".into());
    }
    let c = b.counts();
    for n in [c.settings, c.repos, c.extensions, c.links, c.progress, c.watch, c.films, c.diary, c.lists] {
        if n > MAX_ROWS {
            return Err("That backup is too big to load.".into());
        }
    }
    if c.local > MAX_LOCAL {
        return Err("That backup is too big to load.".into());
    }
    for (k, v) in b.settings.iter().chain(b.local.iter()) {
        if !plain(k, 200) || v.len() > MAX_VALUE {
            return Err(bad("setting"));
        }
    }
    for (k, _) in &b.local {
        if !k.starts_with("koma.") {
            return Err(bad("browser setting"));
        }
    }
    for r in &b.repos {
        if !http_url(r) {
            return Err(bad("repo address"));
        }
    }
    for e in &b.extensions {
        let ok = ident(&e.id, 128)
            && ident(&e.format, 32)
            && plain(&e.name, 200)
            && plain(&e.lang, 32)
            && plain(&e.kind, 32)
            && plain(&e.version, 64)
            && e.icon.as_deref().is_none_or(|s| plain(s, 4096))
            && e.repo.as_deref().is_none_or(http_url)
            && e.code.len() <= MAX_CODE
            && e.manifest.as_deref().is_none_or(|m| m.len() <= MAX_CODE);
        if !ok {
            return Err(bad("extension"));
        }
    }
    for l in &b.links {
        if !kind(&l.kind) || !plain(&l.source_id, 256) || !plain(&l.url, 4096) || !plain(&l.title, 512) {
            return Err(bad("source link"));
        }
    }
    for p in &b.progress {
        if !p.number.is_finite() || !p.position.is_finite() {
            return Err(bad("resume point"));
        }
    }
    for w in &b.watch {
        if !kind(&w.kind) || (w.mode != "finished" && w.mode != "episodes") || !plain(&w.title, 512) {
            return Err(bad("watch entry"));
        }
    }
    for f in &b.films {
        let ok = ident(&f.imdb, 32)
            && plain(&f.kind, 32)
            && plain(&f.title, 512)
            && f.year.as_deref().is_none_or(|s| plain(s, 32))
            && f.poster.as_deref().is_none_or(|s| plain(s, 4096))
            && f.genres.as_deref().is_none_or(|s| plain(s, 512))
            && f.review.as_deref().is_none_or(prose)
            && finite(f.rating);
        if !ok {
            return Err(bad("film"));
        }
    }
    for d in &b.diary {
        let ok = ident(&d.imdb, 32)
            && plain(&d.watched_on, 32)
            && d.review.as_deref().is_none_or(prose)
            && d.tags.as_deref().is_none_or(|s| plain(s, 512))
            && finite(d.rating);
        if !ok {
            return Err(bad("diary entry"));
        }
    }
    for l in &b.lists {
        if !plain(&l.name, 200) || l.description.as_deref().is_some_and(|s| !prose(s)) {
            return Err(bad("list"));
        }
        if l.items.len() > MAX_ROWS || l.items.iter().any(|i| !ident(i, 32)) {
            return Err(bad("list"));
        }
    }
    Ok(())
}

/// Two JSON lists, the first one's entries kept and the other's new ones added.
fn join_lists(here: &str, file: &str) -> String {
    let (Ok(mut a), Ok(b)) = (serde_json::from_str::<Vec<serde_json::Value>>(here), serde_json::from_str::<Vec<serde_json::Value>>(file)) else {
        return here.to_string();
    };
    let have: std::collections::HashSet<String> = a.iter().map(ToString::to_string).collect();
    a.extend(b.into_iter().filter(|v| !have.contains(&v.to_string())));
    serde_json::Value::Array(a).to_string()
}

fn stamp_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

impl Store {
    /// Everything a backup holds. `local` is the browser-side `koma.*` data handed in by the UI.
    pub fn export_bundle(&self, local: &BTreeMap<String, String>, app_version: &str) -> Result<Bundle> {
        let c = self.conn.lock().unwrap();
        let mut b = Bundle {
            format: FORMAT.into(),
            version: VERSION,
            app_version: app_version.into(),
            created: stamp_now(),
            ..Default::default()
        };
        {
            let mut st = c.prepare("SELECT key,value FROM settings")?;
            for row in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
                let (k, v) = row?;
                if exportable_setting(&k) {
                    b.settings.insert(k, v);
                }
            }
        }
        b.local = local
            .iter()
            .filter(|(k, _)| exportable_local(k))
            .take(MAX_LOCAL)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        {
            let mut st = c.prepare("SELECT url FROM repos ORDER BY rowid")?;
            b.repos = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        }
        {
            let mut st = c.prepare("SELECT id,format,name,lang,kind,version,nsfw,icon,repo,code,manifest FROM extensions ORDER BY name")?;
            b.extensions = st
                .query_map([], |r| {
                    Ok(ExtRow {
                        id: r.get(0)?,
                        format: r.get(1)?,
                        name: r.get(2)?,
                        lang: r.get(3)?,
                        kind: r.get(4)?,
                        version: r.get(5)?,
                        nsfw: r.get::<_, i64>(6)? != 0,
                        icon: r.get(7)?,
                        repo: r.get(8)?,
                        code: r.get(9)?,
                        manifest: r.get(10)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
        }
        {
            let mut st = c.prepare("SELECT media_id,kind,source_id,url,title FROM links")?;
            b.links = st
                .query_map([], |r| {
                    Ok(Link {
                        media_id: r.get::<_, i64>(0)? as u64,
                        kind: r.get(1)?,
                        source_id: r.get(2)?,
                        url: r.get(3)?,
                        title: r.get(4)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
        }
        {
            let mut st = c.prepare("SELECT media_id,number,position,updated FROM progress")?;
            b.progress = st
                .query_map([], |r| {
                    Ok(ProgressRow {
                        media_id: r.get::<_, i64>(0)? as u64,
                        number: r.get(1)?,
                        position: r.get(2)?,
                        updated: r.get(3)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
        }
        {
            let mut st = c.prepare(
                "SELECT media_id,kind,title,cover,mode,status,last_episode,next_at,added,done FROM watch",
            )?;
            b.watch = st
                .query_map([], |r| {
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
                })?
                .collect::<rusqlite::Result<_>>()?;
        }
        {
            let mut st = c.prepare(
                "SELECT imdb,kind,title,year,poster,runtime,genres,watchlist,liked,watched,rating,review,updated FROM films",
            )?;
            b.films = st
                .query_map([], |r| {
                    Ok(FilmRow {
                        imdb: r.get(0)?,
                        kind: r.get(1)?,
                        title: r.get(2)?,
                        year: r.get(3)?,
                        poster: r.get(4)?,
                        runtime: r.get(5)?,
                        genres: r.get(6)?,
                        watchlist: r.get::<_, i64>(7)? != 0,
                        liked: r.get::<_, i64>(8)? != 0,
                        watched: r.get::<_, i64>(9)? != 0,
                        rating: r.get(10)?,
                        review: r.get(11)?,
                        updated: r.get(12)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
        }
        {
            let mut st = c.prepare("SELECT imdb,watched_on,rating,rewatch,review,tags,logged FROM diary ORDER BY id")?;
            b.diary = st
                .query_map([], |r| {
                    Ok(DiaryRow {
                        imdb: r.get(0)?,
                        watched_on: r.get(1)?,
                        rating: r.get(2)?,
                        rewatch: r.get::<_, i64>(3)? != 0,
                        review: r.get(4)?,
                        tags: r.get(5)?,
                        logged: r.get(6)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
        }
        {
            let mut lists = c.prepare("SELECT id,name,description,created FROM film_lists ORDER BY id")?;
            let heads: Vec<(i64, String, Option<String>, i64)> = lists
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let mut items = c.prepare("SELECT imdb FROM film_list_items WHERE list_id=?1 ORDER BY pos")?;
            for (id, name, description, created) in heads {
                let ids: Vec<String> = items.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
                b.lists.push(ListRow { name, description, created, items: ids });
            }
        }
        Ok(b)
    }

    /// Writes a validated bundle into the database in one transaction. Nothing changes if any step fails.
    pub fn import_bundle(&self, b: &Bundle, mode: Mode) -> Result<()> {
        let replace = mode == Mode::Replace;
        let installed: Vec<InstalledRow> = if replace { Vec::new() } else { self.installed()? };
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        if replace {
            tx.execute_batch(
                "DELETE FROM repos; DELETE FROM extensions; DELETE FROM links; DELETE FROM progress;
                 DELETE FROM watch; DELETE FROM film_list_items; DELETE FROM film_lists;
                 DELETE FROM diary; DELETE FROM films;",
            )?;
            let keys: Vec<String> = {
                let mut st = tx.prepare("SELECT key FROM settings")?;
                st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
            };
            for k in keys.iter().filter(|k| exportable_setting(k)) {
                tx.execute("DELETE FROM settings WHERE key=?1", [k])?;
            }
        }
        for (k, v) in b.settings.iter().filter(|(k, _)| exportable_setting(k)) {
            // a merge keeps what is here: it only adds missing settings and the entries of the history lists
            let here: Option<String> = tx
                .query_row("SELECT value FROM settings WHERE key=?1", [k], |r| r.get(0))
                .map(Some)
                .or_else(|e| match e {
                    rusqlite::Error::QueryReturnedNoRows => Ok(None),
                    other => Err(other),
                })?;
            let value = match here {
                None => v.clone(),
                Some(old) if MERGED_LISTS.contains(&k.as_str()) => join_lists(&old, v),
                Some(_) => continue,
            };
            tx.execute(
                "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![k, value],
            )?;
        }
        for url in &b.repos {
            tx.execute("INSERT OR IGNORE INTO repos(url) VALUES(?1)", [url])?;
        }
        for e in &b.extensions {
            let row = InstalledRow {
                id: e.id.clone(),
                format: e.format.clone(),
                name: e.name.clone(),
                lang: e.lang.clone(),
                kind: e.kind.clone(),
                version: e.version.clone(),
                nsfw: e.nsfw,
                icon: e.icon.clone(),
                repo: e.repo.clone(),
            };
            // merge never replaces an extension that came from another origin
            if conflicting_install(&installed, &row).is_some() {
                continue;
            }
            tx.execute(
                "INSERT INTO extensions(id,format,name,lang,kind,version,nsfw,icon,code,manifest,repo)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
                 ON CONFLICT(id) DO UPDATE SET format=excluded.format,name=excluded.name,lang=excluded.lang,
                   kind=excluded.kind,version=excluded.version,nsfw=excluded.nsfw,icon=excluded.icon,
                   code=excluded.code,manifest=excluded.manifest,repo=excluded.repo",
                params![e.id, e.format, e.name, e.lang, e.kind, e.version, e.nsfw as i64, e.icon, e.code, e.manifest, e.repo],
            )?;
        }
        for l in &b.links {
            tx.execute(
                "INSERT INTO links(media_id,kind,source_id,url,title) VALUES(?1,?2,?3,?4,?5)
                 ON CONFLICT(media_id,kind) DO UPDATE SET source_id=excluded.source_id,url=excluded.url,title=excluded.title",
                params![l.media_id as i64, l.kind, l.source_id, l.url, l.title],
            )?;
        }
        for p in &b.progress {
            // the newer resume point wins
            tx.execute(
                "INSERT INTO progress(media_id,number,position,updated) VALUES(?1,?2,?3,?4)
                 ON CONFLICT(media_id) DO UPDATE SET number=excluded.number,position=excluded.position,updated=excluded.updated
                 WHERE excluded.updated >= progress.updated",
                params![p.media_id as i64, p.number, p.position, p.updated],
            )?;
        }
        for w in &b.watch {
            tx.execute(
                "INSERT INTO watch(media_id,kind,title,cover,mode,status,last_episode,next_at,added,done)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
                 ON CONFLICT(media_id,kind) DO UPDATE SET title=excluded.title,cover=excluded.cover,mode=excluded.mode,
                   status=excluded.status,last_episode=excluded.last_episode,next_at=excluded.next_at,
                   added=excluded.added,done=excluded.done",
                params![
                    w.media_id as i64,
                    w.kind,
                    w.title,
                    w.cover,
                    w.mode,
                    w.status,
                    w.last_episode as i64,
                    w.next_at,
                    w.added,
                    w.done as i64
                ],
            )?;
        }
        for f in &b.films {
            tx.execute(
                "INSERT INTO films(imdb,kind,title,year,poster,runtime,genres,watchlist,liked,watched,rating,review,updated)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
                 ON CONFLICT(imdb) DO UPDATE SET kind=excluded.kind,title=excluded.title,year=excluded.year,
                   poster=excluded.poster,runtime=excluded.runtime,genres=excluded.genres,watchlist=excluded.watchlist,
                   liked=excluded.liked,watched=excluded.watched,rating=excluded.rating,review=excluded.review,
                   updated=excluded.updated
                 WHERE excluded.updated >= films.updated",
                params![
                    f.imdb,
                    f.kind,
                    f.title,
                    f.year,
                    f.poster,
                    f.runtime,
                    f.genres,
                    f.watchlist as i64,
                    f.liked as i64,
                    f.watched as i64,
                    f.rating,
                    f.review,
                    f.updated
                ],
            )?;
        }
        for d in &b.diary {
            // a diary entry is the same one when it has the same film, day and log time
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM diary WHERE imdb=?1 AND watched_on=?2 AND logged=?3)",
                params![d.imdb, d.watched_on, d.logged],
                |r| r.get(0),
            )?;
            if !exists {
                tx.execute(
                    "INSERT INTO diary(imdb,watched_on,rating,rewatch,review,tags,logged) VALUES(?1,?2,?3,?4,?5,?6,?7)",
                    params![d.imdb, d.watched_on, d.rating, d.rewatch as i64, d.review, d.tags, d.logged],
                )?;
            }
        }
        for l in &b.lists {
            let existing: Option<i64> = tx
                .query_row("SELECT id FROM film_lists WHERE name=?1 ORDER BY id LIMIT 1", [&l.name], |r| r.get(0))
                .map(Some)
                .or_else(|e| match e {
                    rusqlite::Error::QueryReturnedNoRows => Ok(None),
                    other => Err(other),
                })?;
            let id = match existing {
                Some(id) => id,
                None => {
                    tx.execute(
                        "INSERT INTO film_lists(name,description,created) VALUES(?1,?2,?3)",
                        params![l.name, l.description, l.created],
                    )?;
                    tx.last_insert_rowid()
                }
            };
            let start: i64 = tx.query_row(
                "SELECT COALESCE(MAX(pos)+1, 0) FROM film_list_items WHERE list_id=?1",
                [id],
                |r| r.get(0),
            )?;
            for (i, imdb) in l.items.iter().enumerate() {
                tx.execute(
                    "INSERT OR IGNORE INTO film_list_items(list_id,imdb,pos) VALUES(?1,?2,?3)",
                    params![id, imdb, start + i as i64],
                )?;
            }
        }
        tx.commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(s: &Store) {
        s.set("theme_mode", "dark").unwrap();
        s.set("token", "anilist-secret-token").unwrap();
        s.set("viewer", "{\"name\":\"x\"}").unwrap();
        s.set("mpv_path", "C:/mpv/mpv.exe").unwrap();
        s.set("update_checked", "1700000000").unwrap();
        s.set("pref:9:api_key", "hunter2").unwrap();
        s.set("pref:9:quality", "1080").unwrap();
        s.add_repo("https://example.com/index.json").unwrap();
        s.install_extension(&crate::ExtensionRecord {
            row: &InstalledRow {
                id: "src.one".into(),
                format: "mangayomi".into(),
                name: "One".into(),
                lang: "en".into(),
                kind: "anime".into(),
                version: "1.2".into(),
                nsfw: false,
                icon: None,
                repo: Some("https://example.com/index.json".into()),
            },
            code: "console.log(1)",
            manifest: None,
        })
        .unwrap();
        s.save_link(&Link { media_id: 5, kind: "anime".into(), source_id: "src.one".into(), url: "/show/5".into(), title: "Five".into() }).unwrap();
        s.save_progress(&koma_core::Progress { media_id: 5, number: 3.0, position: 120.5 }).unwrap();
        s.watch_add(&WatchRow {
            media_id: 5,
            kind: "anime".into(),
            title: "Five".into(),
            cover: None,
            mode: "finished".into(),
            status: Some("RELEASING".into()),
            last_episode: 2,
            next_at: None,
            added: 1700000001,
            done: false,
        })
        .unwrap();
        s.film_upsert(&crate::films::FilmMeta {
            imdb: "tt0000001".into(),
            kind: "movie".into(),
            title: "Film".into(),
            year: Some("1999".into()),
            poster: None,
            runtime: Some(101),
            genres: vec!["Drama".into()],
        })
        .unwrap();
        s.diary_add("tt0000001", "2026-01-02", Some(8.0), false, Some("good"), None).unwrap();
        let list = s.list_create("Favourites", Some("the best")).unwrap();
        s.list_add(list, "tt0000001").unwrap();
    }

    fn local() -> BTreeMap<String, String> {
        BTreeMap::from([
            ("koma.prefs".to_string(), "{\"accent\":3}".to_string()),
            ("koma.feed".to_string(), "cache".to_string()),
            ("other.key".to_string(), "x".to_string()),
        ])
    }

    #[test]
    fn round_trip_restores_the_data() {
        let a = Store::in_memory().unwrap();
        sample(&a);
        let bundle = a.export_bundle(&local(), "0.2.0").unwrap();
        let text = serde_json::to_string(&bundle).unwrap();
        let parsed = parse(&text).unwrap();

        let b = Store::in_memory().unwrap();
        b.import_bundle(&parsed, Mode::Replace).unwrap();
        assert_eq!(b.get("theme_mode").unwrap().as_deref(), Some("dark"));
        assert_eq!(b.repos().unwrap(), vec!["https://example.com/index.json".to_string()]);
        assert_eq!(b.installed().unwrap().len(), 1);
        assert_eq!(b.extension_code("src.one").unwrap().unwrap().1, "console.log(1)");
        assert_eq!(b.link(5, "anime").unwrap().unwrap().url, "/show/5");
        assert_eq!(b.progress(5).unwrap().unwrap().position, 120.5);
        assert_eq!(b.watch_list().unwrap().len(), 1);
        assert!(b.film_get("tt0000001").unwrap().is_some());
        assert_eq!(b.diary_list(None).unwrap().len(), 1);
        let lists = b.lists().unwrap();
        assert_eq!(lists.len(), 1);
        assert_eq!(b.list_items(lists[0].id).unwrap().len(), 1);

        let again = b.export_bundle(&local(), "0.2.0").unwrap();
        assert_eq!(again.settings, bundle.settings);
        assert_eq!(again.films, bundle.films);
        assert_eq!(again.diary, bundle.diary);
        assert_eq!(again.lists, bundle.lists);
        assert_eq!(again.extensions, bundle.extensions);
    }

    #[test]
    fn secrets_and_machine_paths_stay_out() {
        let a = Store::in_memory().unwrap();
        sample(&a);
        let bundle = a.export_bundle(&local(), "0.2.0").unwrap();
        let text = serde_json::to_string(&bundle).unwrap();
        assert!(!text.contains("anilist-secret-token"));
        assert!(!text.contains("hunter2"));
        assert!(!text.contains("C:/mpv"));
        assert!(!text.contains("\"viewer\""));
        assert!(!text.contains("update_checked"));
        assert!(!bundle.settings.contains_key("token"));
        assert!(bundle.settings.contains_key("pref:9:quality"));
        assert!(!bundle.local.contains_key("koma.feed"));
        assert!(!bundle.local.contains_key("other.key"));
        assert!(bundle.local.contains_key("koma.prefs"));
    }

    #[test]
    fn importer_drops_secrets_even_when_a_file_carries_them() {
        let mut b = Bundle { format: FORMAT.into(), version: VERSION, ..Default::default() };
        b.settings.insert("token".into(), "stolen".into());
        b.settings.insert("pref:1:password".into(), "pw".into());
        let s = Store::in_memory().unwrap();
        s.import_bundle(&b, Mode::Merge).unwrap();
        assert_eq!(s.get("token").unwrap(), None);
        assert_eq!(s.get("pref:1:password").unwrap(), None);
    }

    #[test]
    fn merge_keeps_local_data_and_takes_the_newer_resume_point() {
        let a = Store::in_memory().unwrap();
        sample(&a);
        let mut bundle = a.export_bundle(&BTreeMap::new(), "0.2.0").unwrap();
        bundle.progress[0].updated = 1;
        bundle.progress[0].position = 1.0;
        let s = Store::in_memory().unwrap();
        s.set("keep_me", "yes").unwrap();
        s.save_progress(&koma_core::Progress { media_id: 5, number: 9.0, position: 400.0 }).unwrap();
        s.import_bundle(&bundle, Mode::Merge).unwrap();
        assert_eq!(s.get("keep_me").unwrap().as_deref(), Some("yes"));
        assert_eq!(s.progress(5).unwrap().unwrap().position, 400.0, "the older file copy loses");
    }

    #[test]
    fn line_breaks_and_long_history_survive() {
        let a = Store::in_memory().unwrap();
        sample(&a);
        a.diary_add("tt0000001", "2026-01-03", None, false, Some("line one\nline two"), None).unwrap();
        a.set("activity_log", &format!("[\"{}\"]", "x".repeat(MAX_TEXT * 2))).unwrap();
        let bundle = a.export_bundle(&BTreeMap::new(), "0.2.0").unwrap();
        assert!(parse(&serde_json::to_string(&bundle).unwrap()).is_ok());
    }

    #[test]
    fn merge_adds_history_without_replacing_it() {
        let s = Store::in_memory().unwrap();
        s.set("watch_history", "[1,2]").unwrap();
        s.set("theme_mode", "light").unwrap();
        let mut b = Bundle { format: FORMAT.into(), version: VERSION, ..Default::default() };
        b.settings.insert("watch_history".into(), "[2,3]".into());
        b.settings.insert("theme_mode".into(), "dark".into());
        s.import_bundle(&b, Mode::Merge).unwrap();
        assert_eq!(s.get("watch_history").unwrap().as_deref(), Some("[1,2,3]"));
        assert_eq!(s.get("theme_mode").unwrap().as_deref(), Some("light"));
    }

    #[test]
    fn bad_input_is_rejected() {
        assert!(parse("not json").is_err());
        assert!(parse(r#"{"format":"something-else","version":1}"#).is_err());
        assert!(parse(r#"{"format":"koma-backup"}"#).is_err());
        assert!(parse(r#"{"format":"koma-backup","version":0}"#).is_err());
        let newer = parse(r#"{"format":"koma-backup","version":99}"#).unwrap_err();
        assert!(newer.contains("newer Koma"));
        assert!(parse(r#"{"format":"koma-backup","version":1,"repos":[1]}"#).is_err());

        let base = Bundle { format: FORMAT.into(), version: VERSION, ..Default::default() };
        let mut b = base.clone();
        b.repos.push("file:///etc/passwd".into());
        assert!(validate(&b).is_err());
        let mut b = base.clone();
        b.extensions.push(ExtRow {
            id: "../evil".into(),
            format: "mangayomi".into(),
            name: "x".into(),
            lang: "en".into(),
            kind: "anime".into(),
            version: "1".into(),
            nsfw: false,
            icon: None,
            repo: None,
            code: String::new(),
            manifest: None,
        });
        assert!(validate(&b).is_err());
        let mut b = base.clone();
        b.local.insert("token".into(), "x".into());
        assert!(validate(&b).is_err());
        let mut b = base.clone();
        b.progress.push(ProgressRow { media_id: 1, number: f64::NAN, position: 0.0, updated: 0 });
        assert!(validate(&b).is_err());
        let mut b = base.clone();
        b.settings.insert("k".into(), "x".repeat(MAX_VALUE + 1));
        assert!(validate(&b).is_err());
        let mut b = base;
        b.lists.push(ListRow { name: "a".into(), description: None, created: 0, items: vec!["../x".into()] });
        assert!(validate(&b).is_err());
    }
}
