//! Repos, installed extensions and the calls the UI makes into a source.
use koma_core::*;
use koma_ext::{
    index::{self, ApkSourceRef, IndexEntry},
    mangayomi::MangayomiSource,
    net::{self, NetPolicy},
    sora::SoraSource,
};
use koma_store::{ExtensionRecord, InstalledRow, Link, Store};
use serde::Serialize;
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tauri::State;

use koma_engine::engine::{AniyomiSource, ApkSource, Engine};
use tauri::AppHandle;

type Eng<'a> = State<'a, Arc<Engine>>;
type Db<'a> = State<'a, Store>;
type Reg<'a> = State<'a, Registry>;

const MAX_DOWNLOAD: usize = 2 * 1024 * 1024;
const MAX_INDEX: usize = 48 * 1024 * 1024;

#[derive(Default)]
pub struct Registry {
    cache: Mutex<HashMap<String, Arc<dyn Source>>>,
}

#[derive(Serialize)]
pub struct Listing {
    pub url: String,
    pub entries: Vec<ListedEntry>,
    pub skipped: usize,
}

#[derive(Serialize)]
pub struct ListedEntry {
    #[serde(flatten)]
    pub entry: IndexEntry,
    pub installed: bool,
}

/// Downloads at most `max` bytes. Every redirect hop and connected address is checked, and the body stops
/// being read as soon as it passes the limit.
async fn fetch_bytes(url: &str, max: usize) -> Result<Vec<u8>, String> {
    net::check_url(url, NetPolicy::app())?;
    let mut r = net::async_client(NetPolicy::app())
        .get(url)
        .timeout(std::time::Duration::from_secs(120))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    if r.content_length().is_some_and(|n| n > max as u64) {
        return Err("file is too large to be an extension or index".into());
    }
    let mut out = Vec::new();
    while let Some(chunk) = r.chunk().await.map_err(|e| e.to_string())? {
        if out.len() + chunk.len() > max {
            return Err("file is too large to be an extension or index".into());
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

async fn fetch_text(url: &str) -> Result<String, String> {
    String::from_utf8(fetch_bytes(url, MAX_DOWNLOAD).await?)
        .map_err(|_| "file isn't text".to_string())
}

fn listing(url: &str, raw: &[u8], db: &Store) -> Result<Listing, String> {
    let parsed = index::parse_index_bytes(raw, url)?;
    // an entry counts as installed only when this repo installed one with that name; a same-named extension
    // from another repo is a different source
    let have: Vec<(Option<String>, String)> = db
        .installed()
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|r| (r.repo, r.name))
        .collect();
    Ok(Listing {
        url: url.to_owned(),
        skipped: parsed.skipped,
        entries: parsed
            .entries
            .into_iter()
            .map(|e| ListedEntry {
                installed: have.iter().any(|(repo, name)| repo.as_deref() == Some(url) && *name == e.name),
                entry: e,
            })
            .collect(),
    })
}

/// Installs a Stremio addon from its manifest link.
#[tauri::command]
pub async fn stremio_add(db: Db<'_>, reg: Reg<'_>, url: String) -> Result<InstalledRow, String> {
    let base = koma_engine::stremio::base_of(&url);
    let m = koma_engine::stremio::fetch_manifest(&base).await?;
    let row = InstalledRow {
        id: format!("stremio-{}", m["id"].as_str().unwrap_or_default()),
        format: "stremio".into(),
        name: m["name"].as_str().unwrap_or("Stremio addon").to_owned(),
        lang: "all".into(),
        kind: "anime".into(),
        version: m["version"].as_str().unwrap_or_default().to_owned(),
        nsfw: false,
        icon: m["logo"].as_str().map(str::to_owned),
        repo: None,
    };
    db.install_extension(&ExtensionRecord {
        row: &row,
        code: &base,
        manifest: Some(&m.to_string()),
    })
    .map_err(|e| e.to_string())?;
    reg.cache.lock().unwrap().clear();
    Ok(row)
}

#[tauri::command]
pub fn repo_list(db: Db<'_>) -> Result<Vec<String>, String> {
    db.repos().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn repo_add(db: Db<'_>, url: String) -> Result<Listing, String> {
    let url = url.trim().to_owned();
    let raw = fetch_bytes(&url, MAX_INDEX).await?;
    let l = listing(&url, &raw, &db)?;
    if l.entries.is_empty() {
        return Err(format!(
            "nothing Koma can run in that repo ({} entries use other formats)",
            l.skipped
        ));
    }
    db.add_repo(&url).map_err(|e| e.to_string())?;
    Ok(l)
}

#[tauri::command]
pub async fn repo_browse(db: Db<'_>, url: String) -> Result<Listing, String> {
    let raw = fetch_bytes(&url, MAX_INDEX).await?;
    listing(&url, &raw, &db)
}

#[tauri::command]
pub fn repo_remove(db: Db<'_>, url: String) -> Result<(), String> {
    db.remove_repo(&url).map_err(|e| e.to_string())
}

fn row_of(info: &SourceInfo, format: &str, repo: Option<&str>) -> InstalledRow {
    InstalledRow {
        id: info.id.clone(),
        format: format.into(),
        name: info.name.clone(),
        lang: info.lang.clone(),
        kind: if info.kind == MediaKind::Anime {
            "anime"
        } else {
            "manga"
        }
        .into(),
        version: info.version.clone(),
        nsfw: info.nsfw,
        icon: info.icon.clone(),
        repo: repo.map(str::to_owned),
    }
}

/// Languages whose sources get added when an Android extension offers many (setting `langs`, default English).
fn wanted_langs(db: &Store) -> Vec<String> {
    let raw = db
        .get("langs")
        .ok()
        .flatten()
        .unwrap_or_else(|| "en".into());
    raw.split(',')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

async fn install_apk(
    app: AppHandle,
    db: &Store,
    eng: &Arc<Engine>,
    entry: &IndexEntry,
    repo: Option<String>,
) -> Result<Vec<InstalledRow>, String> {
    let anime = entry.kind == MediaKind::Anime;
    let refs: Vec<ApkSourceRef> = serde_json::from_value(
        entry
            .manifest
            .clone()
            .unwrap_or_default()
            .get("sources")
            .cloned()
            .unwrap_or_default(),
    )
    .map_err(|e| e.to_string())?;
    let langs = wanted_langs(db);
    let keep: Vec<ApkSourceRef> = {
        let k: Vec<_> = refs
            .iter()
            .filter(|r| r.lang == "all" || langs.contains(&r.lang.to_lowercase()))
            .cloned()
            .collect();
        if k.is_empty() { refs.clone() } else { k }
    };
    let found = if anime {
        // the extension reports its own sources, so apply the language choice afterwards
        let all = eng.install_anime(&crate::WinEmit(app.clone()), &entry.key, &entry.code_url).await?;
        let k: Vec<_> = all
            .iter()
            .filter(|r| r.lang == "all" || langs.contains(&r.lang.to_lowercase()))
            .cloned()
            .collect();
        if k.is_empty() { all } else { k }
    } else {
        eng.install(&crate::WinEmit(app.clone()), &entry.key, &entry.code_url, &keep)
            .await?
    };
    let mut rows = Vec::new();
    for r in found {
        let row = InstalledRow {
            id: format!("{}:{}", if anime { "aniyomi" } else { "apk" }, r.id),
            format: if anime { "aniyomi" } else { "apk" }.into(),
            name: r.name.clone(),
            lang: r.lang.clone(),
            kind: if anime { "anime" } else { "manga" }.into(),
            version: entry.version.clone(),
            nsfw: entry.nsfw,
            icon: None,
            repo: repo.clone(),
        };
        let manifest = json!({ "pkg": entry.key, "sid": r.id }).to_string();
        db.check_install_origin(&row)?;
        db.install_extension(&ExtensionRecord {
            row: &row,
            code: "",
            manifest: Some(&manifest),
        })
        .map_err(|e| e.to_string())?;
        rows.push(row);
    }
    Ok(rows)
}

#[tauri::command]
pub async fn ext_install(
    app: AppHandle,
    db: Db<'_>,
    reg: Reg<'_>,
    eng: Eng<'_>,
    entry: IndexEntry,
    repo: Option<String>,
) -> Result<Vec<InstalledRow>, String> {
    if entry.format == "apk" {
        let rows = install_apk(app, &db, &eng, &entry, repo).await?;
        reg.cache.lock().unwrap().clear();
        return Ok(rows);
    }
    let code = fetch_text(&entry.code_url).await?;
    let mut rows = Vec::new();
    if entry.format == "sora" {
        let manifest = entry.manifest.clone().unwrap_or_default();
        let s = SoraSource::new(&manifest, &code, NetPolicy::app(), HashMap::new())?;
        let row = row_of(s.info(), "sora", repo.as_deref());
        db.check_install_origin(&row)?;
        db.install_extension(&ExtensionRecord {
            row: &row,
            code: &code,
            manifest: Some(&manifest.to_string()),
        })
        .map_err(|e| e.to_string())?;
        rows.push(row);
    } else {
        let list = MangayomiSource::load(&code, NetPolicy::app(), HashMap::new()).await?;
        for s in &list {
            let row = row_of(s.info(), "mangayomi", repo.as_deref());
            db.check_install_origin(&row)?;
            db.install_extension(&ExtensionRecord {
                row: &row,
                code: &code,
                manifest: None,
            })
            .map_err(|e| e.to_string())?;
            rows.push(row);
        }
    }
    reg.cache.lock().unwrap().clear();
    Ok(rows)
}

#[tauri::command]
pub fn ext_list(db: Db<'_>) -> Result<Vec<InstalledRow>, String> {
    db.installed().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn ext_remove(db: Db<'_>, reg: Reg<'_>, eng: Eng<'_>, id: String) -> Result<(), String> {
    let pkg = db
        .extension_code(&id)
        .ok()
        .flatten()
        .filter(|(f, _, _)| f == "apk" || f == "aniyomi")
        .and_then(|(_, _, m)| m)
        .and_then(|m| serde_json::from_str::<serde_json::Value>(&m).ok())
        .and_then(|v| v["pkg"].as_str().map(str::to_owned));
    db.remove_extension(&id).map_err(|e| e.to_string())?;
    reg.cache.lock().unwrap().remove(&id);
    // drop the extension from the engine once none of its sources are left
    if let Some(pkg) = pkg {
        let left = db
            .installed()
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|r| r.format == "apk" || r.format == "aniyomi")
            .filter_map(|r| db.extension_code(&r.id).ok().flatten())
            .filter_map(|(_, _, m)| m)
            .any(|m| m.contains(&format!("\"{pkg}\"")));
        if !left {
            eng.remove_anime_files(&pkg);
            if eng.status().await.running {
                let _ = eng.uninstall(&pkg).await;
            }
        }
    }
    Ok(())
}

fn prefs_of(db: &Store, id: &str) -> HashMap<String, String> {
    let prefix = format!("pref:{id}:");
    db.settings_with_prefix(&prefix)
        .unwrap_or_default()
        .into_iter()
        .map(|(k, v)| (k[prefix.len()..].to_owned(), v))
        .collect()
}

pub async fn source(
    db: &Store,
    reg: &Registry,
    eng: &Arc<Engine>,
    id: &str,
) -> Result<Arc<dyn Source>, String> {
    if let Some(s) = reg.cache.lock().unwrap().get(id) {
        return Ok(s.clone());
    }
    let (format, code, manifest) = db
        .extension_code(id)
        .map_err(|e| e.to_string())?
        .ok_or("that source isn't installed")?;
    let prefs = prefs_of(db, id);
    let s: Arc<dyn Source> = if format == "stremio" {
        let m: serde_json::Value =
            serde_json::from_str(&manifest.unwrap_or_default()).map_err(|e| e.to_string())?;
        let row = db
            .installed()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|r| r.id == id)
            .ok_or("that source isn't installed")?;
        // the other addons that serve streams, so a catalog-only addon can still play things
        let streams = db
            .installed()
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|r| r.format == "stremio" && r.id != id)
            .filter_map(|r| db.extension_code(&r.id).ok().flatten())
            .filter(|(_, _, m)| m.as_deref().is_some_and(|m| m.contains("\"stream\"")))
            .map(|(_, code, _)| code)
            .collect();
        let info = SourceInfo {
            id: id.to_owned(),
            name: row.name,
            lang: row.lang,
            kind: MediaKind::Anime,
            nsfw: row.nsfw,
            version: row.version,
            icon: row.icon,
        };
        Arc::new(koma_engine::stremio::StremioSource::new(info, code, m, streams))
    } else if format == "aniyomi" {
        let m: serde_json::Value =
            serde_json::from_str(&manifest.unwrap_or_default()).map_err(|e| e.to_string())?;
        let sid = m["sid"]
            .as_str()
            .ok_or("source record is damaged; reinstall it")?
            .to_owned();
        let pkg = m["pkg"]
            .as_str()
            .ok_or("source record is damaged; reinstall it")?
            .to_owned();
        let row = db
            .installed()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|r| r.id == id)
            .ok_or("that source isn't installed")?;
        let info = SourceInfo {
            id: id.to_owned(),
            name: row.name,
            lang: row.lang,
            kind: MediaKind::Anime,
            nsfw: row.nsfw,
            version: row.version,
            icon: row.icon,
        };
        Arc::new(AniyomiSource::new(eng.clone(), info, pkg, sid))
    } else if format == "apk" {
        let m: serde_json::Value =
            serde_json::from_str(&manifest.unwrap_or_default()).map_err(|e| e.to_string())?;
        let sid = m["sid"]
            .as_str()
            .ok_or("source record is damaged; reinstall it")?
            .to_owned();
        let row = db
            .installed()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|r| r.id == id)
            .ok_or("that source isn't installed")?;
        let info = SourceInfo {
            id: id.to_owned(),
            name: row.name,
            lang: row.lang,
            kind: MediaKind::Manga,
            nsfw: row.nsfw,
            version: row.version,
            icon: row.icon,
        };
        Arc::new(ApkSource::new(eng.clone(), info, sid))
    } else if format == "sora" {
        let m: serde_json::Value =
            serde_json::from_str(&manifest.unwrap_or_default()).map_err(|e| e.to_string())?;
        Arc::new(SoraSource::new(&m, &code, NetPolicy::app(), prefs)?)
    } else {
        let list = MangayomiSource::load(&code, NetPolicy::app(), prefs).await?;
        let found = list
            .into_iter()
            .find(|s| s.info().id == id)
            .ok_or("source no longer in its script")?;
        Arc::new(found)
    };
    reg.cache.lock().unwrap().insert(id.to_owned(), s.clone());
    Ok(s)
}

fn err(e: SourceError) -> String {
    e.to_string()
}

#[tauri::command]
pub async fn src_popular(
    db: Db<'_>,
    reg: Reg<'_>,
    eng: Eng<'_>,
    id: String,
    page: u32,
) -> Result<EntryPage, String> {
    source(&db, &reg, &eng, &id)
        .await?
        .popular(page)
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn src_latest(
    db: Db<'_>,
    reg: Reg<'_>,
    eng: Eng<'_>,
    id: String,
    page: u32,
) -> Result<EntryPage, String> {
    source(&db, &reg, &eng, &id)
        .await?
        .latest(page)
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn src_search(
    db: Db<'_>,
    reg: Reg<'_>,
    eng: Eng<'_>,
    id: String,
    query: String,
    page: u32,
) -> Result<EntryPage, String> {
    source(&db, &reg, &eng, &id)
        .await?
        .search(&query, page)
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn src_detail(
    db: Db<'_>,
    reg: Reg<'_>,
    eng: Eng<'_>,
    id: String,
    url: String,
) -> Result<Detail, String> {
    source(&db, &reg, &eng, &id)
        .await?
        .detail(&url)
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn src_videos(
    db: Db<'_>,
    reg: Reg<'_>,
    eng: Eng<'_>,
    id: String,
    url: String,
) -> Result<Vec<Video>, String> {
    source(&db, &reg, &eng, &id)
        .await?
        .videos(&url)
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn src_pages(
    db: Db<'_>,
    reg: Reg<'_>,
    eng: Eng<'_>,
    id: String,
    url: String,
) -> Result<Vec<PageImage>, String> {
    source(&db, &reg, &eng, &id)
        .await?
        .pages(&url)
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn src_prefs(
    db: Db<'_>,
    reg: Reg<'_>,
    eng: Eng<'_>,
    id: String,
) -> Result<Vec<Pref>, String> {
    source(&db, &reg, &eng, &id)
        .await?
        .prefs()
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn src_pref_set(
    db: Db<'_>,
    reg: Reg<'_>,
    eng: Eng<'_>,
    id: String,
    key: String,
    value: serde_json::Value,
) -> Result<(), String> {
    let format = db
        .extension_code(&id)
        .map_err(|e| e.to_string())?
        .ok_or("that source isn't installed")?
        .0;
    match format.as_str() {
        // scripts get their saved settings handed in when they load, so save and load them again
        "mangayomi" => {
            db.set(
                &format!("pref:{id}:{key}"),
                &koma_ext::mangayomi::encode_pref(&value),
            )
            .map_err(|e| e.to_string())?;
            reg.cache.lock().unwrap().remove(&id);
            Ok(())
        }
        _ => source(&db, &reg, &eng, &id)
            .await?
            .set_pref(&key, value)
            .await
            .map_err(err),
    }
}

#[tauri::command]
pub fn link_get(db: Db<'_>, media_id: u64, kind: String) -> Result<Option<Link>, String> {
    db.link(media_id, &kind).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn link_set(db: Db<'_>, link: Link) -> Result<(), String> {
    db.save_link(&link).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn link_clear(db: Db<'_>, media_id: u64, kind: String) -> Result<(), String> {
    db.clear_link(media_id, &kind).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn setting_get(db: Db<'_>, key: String) -> Result<Option<String>, String> {
    // the sign-in token has its own protected storage and is never handed to the UI
    if key == "token" {
        return Ok(None);
    }
    db.get(&key).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn setting_set(db: Db<'_>, key: String, value: String) -> Result<(), String> {
    if key == "token" {
        return Err("that setting is managed by sign-in".into());
    }
    db.set(&key, &value).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn engine_status(eng: Eng<'_>) -> Result<koma_engine::engine::EngineStatus, String> {
    Ok(eng.status().await)
}

#[tauri::command]
pub async fn engine_setup(
    app: AppHandle,
    eng: Eng<'_>,
) -> Result<koma_engine::engine::EngineStatus, String> {
    eng.setup(&crate::WinEmit(app.clone())).await
}

/// Starts streaming a magnet link and returns the local URL to play.
#[tauri::command]
pub async fn torrent_open(t: State<'_, Arc<koma_engine::torrent::Torrents>>, url: String) -> Result<String, String> {
    t.open(&url).await
}

#[tauri::command]
pub fn torrent_progress(t: State<'_, Arc<koma_engine::torrent::Torrents>>) -> Option<(u64, u64, usize, f64)> {
    t.progress()
}

#[tauri::command]
pub async fn torrent_stop(t: State<'_, Arc<koma_engine::torrent::Torrents>>) -> Result<(), String> {
    t.stop().await;
    Ok(())
}
