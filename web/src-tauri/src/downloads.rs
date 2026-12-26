//! Offline downloads: manga pages as image files, episodes as video files.
use crate::sources::{Registry, source};
use koma_store::{DownloadRow, Store};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::io::AsyncWriteExt;

#[derive(Default)]
pub struct Jobs {
    cancel: Mutex<HashMap<i64, Arc<AtomicBool>>>,
}

#[derive(Deserialize, Clone)]
pub struct DownloadRequest {
    pub media_id: u64,
    pub kind: String,
    pub title: String,
    pub cover: Option<String>,
    pub chapter: String,
    pub source_id: String,
    pub url: String,
    /// The stream the app already found (with fallback sources). Without it the source is asked again.
    #[serde(default)]
    pub video: Option<koma_core::Video>,
    /// Other streams for the same episode, tried in order if the chosen one can't be downloaded.
    #[serde(default)]
    pub alts: Vec<koma_core::Video>,
    /// Words that identify the subtitle languages to keep (lowercase). Empty keeps none.
    #[serde(default)]
    pub sub_words: Vec<String>,
}

pub fn safe_name(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let t = cleaned.trim().trim_end_matches('.').trim();
    let t: String = t.chars().take(80).collect();
    if t.is_empty() { "untitled".into() } else { t }
}

pub fn root(app: &AppHandle, db: &Store) -> PathBuf {
    match db.get("downloads_dir") {
        Ok(Some(p)) if !p.is_empty() => PathBuf::from(p),
        _ => crate::data_dir(app).join("downloads"),
    }
}

fn ext_of(url: &str, bytes: &[u8]) -> &'static str {
    let _ = url;
    match crate::media::sniff(bytes) {
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/avif" => "avif",
        _ => "jpg",
    }
}

pub fn find_ffmpeg(db: &Store) -> Option<PathBuf> {
    if let Ok(Some(p)) = db.get("ffmpeg_path") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(d) = exe.parent()
    {
        dirs.push(d.to_path_buf());
        dirs.push(d.join("tools"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    if let Some(m) = crate::player::find_mpv(db)
        && let Some(d) = m.parent()
    {
        dirs.push(d.to_path_buf());
    }
    dirs.into_iter().map(|d| d.join(if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" })).find(|c| c.is_file())
}

/// Copies a stream (HLS or DASH) into one file with ffmpeg, reporting progress as a percentage.
async fn ffmpeg_copy(
    app: &AppHandle,
    id: i64,
    ff: &Path,
    file: &Path,
    v: &koma_core::Video,
    cancel: &AtomicBool,
) -> Result<(), String> {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let mut cmd = tokio::process::Command::new(ff);
    koma_engine::host_env(cmd.as_std_mut());
    cmd.args(["-hide_banner", "-loglevel", "error", "-y", "-nostdin", "-progress", "pipe:1", "-nostats"]);
    if !v.headers.is_empty() {
        let h: String = v.headers.iter().map(|(k, val)| format!("{k}: {val}\r\n")).collect();
        cmd.args(["-headers", &h]);
    }
    cmd.args(["-allowed_extensions", "ALL", "-extension_picky", "0", "-i", &v.url, "-map", "0:v:0?", "-map", "0:a?", "-c", "copy", "-bsf:a", "aac_adtstoasc", "-movflags", "+faststart", "-f", "mp4"]);
    cmd.arg(file);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let mut lines = BufReader::new(child.stdout.take().ok_or("no output")?).lines();
    let mut err = BufReader::new(child.stderr.take().ok_or("no output")?).lines();
    let db = app.state::<Store>();
    let mut shown = 0u32;
    let mut last_err = String::new();
    loop {
        tokio::select! {
            l = lines.next_line() => match l {
                Ok(Some(l)) => {
                    // no duration is known for live-style playlists, so show seconds as a count up
                    if let Some(us) = l.strip_prefix("out_time_us=").and_then(|x| x.trim().parse::<i64>().ok()) {
                        let secs = (us / 1_000_000).max(0) as u32;
                        if secs >= shown + 5 { shown = secs; set_state(app, &db, id, "downloading", secs, 0); }
                    }
                }
                _ => break,
            },
            e = err.next_line() => if let Ok(Some(e)) = e { last_err = e; },
            _ = tokio::time::sleep(std::time::Duration::from_millis(400)) => {
                if cancel.load(Ordering::Relaxed) { let _ = child.kill().await; return Err("cancelled".into()); }
            }
        }
    }
    while let Ok(Some(e)) = err.next_line().await {
        last_err = e;
    }
    let st = child.wait().await.map_err(|e| e.to_string())?;
    if st.success() { Ok(()) } else { Err(format!("ffmpeg couldn't download the stream: {last_err}")) }
}

/// Plain HLS without ffmpeg: follows the playlist (best variant) and joins the segments into one file.
async fn hls_to_file(
    app: &AppHandle,
    id: i64,
    file: &Path,
    v: &koma_core::Video,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let http = reqwest::Client::builder().timeout(std::time::Duration::from_secs(60)).build().map_err(|e| e.to_string())?;
    let get = |url: String| {
        let mut req = http.get(&url);
        for (k, val) in &v.headers {
            req = req.header(k, val);
        }
        async move { req.send().await.and_then(|r| r.error_for_status())?.bytes().await }
    };
    let join = |base: &str, rel: &str| -> String {
        reqwest::Url::parse(base).and_then(|b| b.join(rel)).map(|u| u.to_string()).unwrap_or_else(|_| rel.to_owned())
    };
    let mut url = v.url.clone();
    let mut text = String::from_utf8_lossy(&get(url.clone()).await.map_err(|e| e.to_string())?).into_owned();
    if text.contains("#EXT-X-STREAM-INF") {
        // a master playlist: take the variant with the highest bandwidth
        let mut best: Option<(u64, String)> = None;
        let mut bw = 0u64;
        for l in text.lines() {
            if let Some(a) = l.strip_prefix("#EXT-X-STREAM-INF:") {
                bw = a.split(',').find_map(|p| p.trim().strip_prefix("BANDWIDTH=")?.parse().ok()).unwrap_or(0);
            } else if !l.starts_with('#') && !l.trim().is_empty() && best.as_ref().is_none_or(|b| bw > b.0) {
                best = Some((bw, l.trim().to_owned()));
            }
        }
        let (_, rel) = best.ok_or("empty playlist")?;
        url = join(&url, &rel);
        text = String::from_utf8_lossy(&get(url.clone()).await.map_err(|e| e.to_string())?).into_owned();
    }
    if text.contains("#EXT-X-KEY:METHOD=AES") {
        return Err("this stream is encrypted; install ffmpeg to download it".into());
    }
    let mut parts: Vec<String> = Vec::new();
    for l in text.lines() {
        if let Some(m) = l.strip_prefix("#EXT-X-MAP:").and_then(|a| a.split("URI=\"").nth(1)).and_then(|a| a.split('"').next()) {
            parts.push(join(&url, m));
        } else if !l.starts_with('#') && !l.trim().is_empty() {
            parts.push(join(&url, l.trim()));
        }
    }
    if parts.is_empty() {
        return Err("the playlist has no segments".into());
    }
    let total = parts.len() as u32;
    let db = app.state::<Store>();
    let mut f = tokio::fs::File::create(file).await.map_err(|e| e.to_string())?;
    for (i, p) in parts.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let mut last = String::new();
        let mut ok = None;
        for _ in 0..3 {
            match get(p.clone()).await {
                Ok(b) => { ok = Some(b); break; }
                Err(e) => last = e.to_string(),
            }
        }
        let bytes = ok.ok_or(format!("segment {} failed: {last}", i + 1))?;
        f.write_all(&bytes).await.map_err(|e| e.to_string())?;
        set_state(app, &db, id, "downloading", (i as u32 + 1) * 100 / total, 100);
    }
    f.flush().await.map_err(|e| e.to_string())
}

fn emit(app: &AppHandle) {
    let _ = app.emit("downloads", ());
}

fn set_state(app: &AppHandle, db: &Store, id: i64, state: &str, done: u32, total: u32) {
    let _ = db.update_download(id, state, done, total);
    emit(app);
}

async fn get_images(
    app: &AppHandle,
    id: i64,
    dir: &Path,
    pages: Vec<koma_core::PageImage>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?;
    let total = pages.len() as u32;
    let db = app.state::<Store>();
    for (i, p) in pages.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        // a manga-engine page comes as an engine address and is fetched with the engine's credentials
        let sent = if koma_engine::engine::is_engine_url(&p.url) {
            koma_engine::engine::engine_image(&p.url).await?
        } else {
            koma_ext::net::check_url_app(&p.url, koma_ext::net::NetPolicy::app())?;
            let mut req = http.get(&p.url);
            for (k, v) in &p.headers {
                req = req.header(k, v);
            }
            req.send().await.map_err(|e| e.to_string())?
        };
        let bytes = sent
            .error_for_status()
            .map_err(|e| e.to_string())?
            .bytes()
            .await
            .map_err(|e| e.to_string())?;
        let name = format!("{:03}.{}", i + 1, ext_of(&p.url, &bytes));
        std::fs::write(dir.join(name), &bytes).map_err(|e| e.to_string())?;
        set_state(app, &db, id, "downloading", i as u32 + 1, total);
    }
    Ok(())
}

async fn get_video(
    app: &AppHandle,
    id: i64,
    file: &Path,
    v: &koma_core::Video,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let db = app.state::<Store>();
    let mut v = v.clone();
    let mut own = false; // Koma's own torrent server on loopback
    if v.url.starts_with("magnet:") {
        let t = app.state::<Arc<koma_engine::torrent::Torrents>>();
        v.url = t.open(&v.url).await?;
        own = true;
    } else {
        koma_ext::net::check_url_app(&v.url, koma_ext::net::NetPolicy::app())?;
    }
    let v = &v;
    let lower = v.url.to_lowercase();
    let is_hls = !own && (lower.contains(".m3u8") || lower.contains("/hls/") || lower.contains(".mpd"));
    if is_hls {
        if let Some(ff) = find_ffmpeg(&db) {
            return ffmpeg_copy(app, id, &ff, file, v, cancel).await;
        }
        if lower.contains(".m3u8") {
            return hls_to_file(app, id, file, v, cancel).await;
        }
        return Err("this stream needs ffmpeg to download. Install it (scoop install ffmpeg) and try again".into());
    }
    // a connection that goes quiet fails here, so the next stream is tried instead of hanging forever
    // Koma's own torrent server is exempt: it goes quiet for as long as peers take to answer
    let mut builder = reqwest::Client::builder().connect_timeout(std::time::Duration::from_secs(20));
    if !own {
        builder = builder.read_timeout(std::time::Duration::from_secs(45));
    }
    let http = builder
        .build()
        .map_err(|e| e.to_string())?;
    let mut req = http.get(&v.url);
    for (k, val) in &v.headers {
        req = req.header(k, val);
    }
    let mut resp = req
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?;
    let total = resp.content_length().unwrap_or(0);
    let ctype = resp
        .headers()
        .get("content-type")
        .and_then(|c| c.to_str().ok())
        .unwrap_or("")
        .to_lowercase();
    if ctype.starts_with("text/") || ctype.contains("json") || ctype.contains("mpegurl") || ctype.contains("dash+xml") {
        return Err(format!("that link isn't a video file ({ctype})"));
    }
    let mut f = tokio::fs::File::create(file)
        .await
        .map_err(|e| e.to_string())?;
    let mut got = 0u64;
    let mut last = std::time::Instant::now();
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        f.write_all(&chunk).await.map_err(|e| e.to_string())?;
        got += chunk.len() as u64;
        if last.elapsed() > std::time::Duration::from_millis(700) {
            last = std::time::Instant::now();
            let pct = (got * 100).checked_div(total).unwrap_or(0) as u32;
            set_state(app, &db, id, "downloading", pct, 100);
        }
    }
    f.flush().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn download_start(
    app: AppHandle,
    db: State<'_, Store>,
    jobs: State<'_, Jobs>,
    req: DownloadRequest,
) -> Result<i64, String> {
    let base = root(&app, &db);
    let folder = safe_name(&req.title);
    let chapter = safe_name(&req.chapter);
    let rel = if req.kind == "manga" {
        format!("{folder}/{chapter}")
    } else {
        format!("{folder}/{chapter}.mp4")
    };
    let row = DownloadRow {
        id: 0,
        media_id: req.media_id,
        kind: req.kind.clone(),
        title: req.title.clone(),
        chapter: req.chapter.clone(),
        path: rel.clone(),
        state: "queued".into(),
        done: 0,
        total: 0,
        cover: req.cover.clone(),
    };
    let id = db.add_download(&row).map_err(|e| e.to_string())?;
    let cancel = Arc::new(AtomicBool::new(false));
    jobs.cancel.lock().unwrap().insert(id, cancel.clone());
    emit(&app);
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        let db = app2.state::<Store>();
        let reg = app2.state::<Registry>();
        let eng = app2.state::<Arc<koma_engine::engine::Engine>>();
        set_state(&app2, &db, id, "downloading", 0, 0);
        let result: Result<(), String> = async {
            let src = source(&db, &reg, &eng, &req.source_id).await?;
            let target = base.join(&rel);
            if req.kind == "manga" {
                let pages = src.pages(&req.url).await.map_err(|e| e.to_string())?;
                if pages.is_empty() {
                    return Err("the source returned no pages".into());
                }
                get_images(&app2, id, &target, pages, &cancel).await
            } else {
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                let mut vids = match req.video.clone() {
                    Some(v) => std::iter::once(v).chain(req.alts.iter().cloned()).collect(),
                    None => src
                        .videos(&req.url)
                        .await
                        .map_err(|e| format!("couldn't get streams from the source: {e}"))?,
                };
                // direct links before torrents, keeping the chosen one first among equals
                vids.sort_by_key(|v| v.url.starts_with("magnet:"));
                if vids.is_empty() {
                    return Err("the source returned no streams".into());
                }
                let mut last = String::new();
                for v in vids.iter().take(6) {
                    match get_video(&app2, id, &target, v, &cancel).await {
                        Ok(()) => {
                            // keep the subtitles next to the video; use any stream's list if this one has none
                            let subs = if v.subtitles.is_empty() {
                                vids.iter().find(|o| !o.subtitles.is_empty()).map(|o| o.subtitles.clone()).unwrap_or_default()
                            } else {
                                v.subtitles.clone()
                            };
                            let subs: Vec<_> = subs
                                .into_iter()
                                .filter(|s| {
                                    let l = s.label.to_lowercase();
                                    req.sub_words.iter().any(|w| l.contains(w.as_str()))
                                })
                                .collect();
                            save_subs(&target, &subs, &v.headers).await;
                            return Ok(());
                        }
                        Err(e) if e == "cancelled" => return Err(e),
                        Err(e) => last = e,
                    }
                }
                Err(last)
            }
        }
        .await;
        match result {
            Ok(()) => {
                let row = db.download(id).ok().flatten();
                let total = row
                    .as_ref()
                    .map(|r| r.total.max(r.done))
                    .unwrap_or(1)
                    .max(1);
                set_state(&app2, &db, id, "done", total, total);
            }
            Err(e) if e == "cancelled" => {
                let _ = db.remove_download(id);
                let _ = std::fs::remove_file(base.join(&rel));
                emit(&app2);
            }
            Err(e) => {
                // a half-written file is no use to anyone; the row stays so the reason can be read
                let _ = std::fs::remove_file(base.join(&rel));
                let _ = db.update_download(id, &format!("failed: {e}"), 0, 0);
                emit(&app2);
            }
        }
        app2.state::<Jobs>().cancel.lock().unwrap().remove(&id);
    });
    Ok(id)
}

#[tauri::command]
pub fn download_list(db: State<'_, Store>) -> Result<Vec<DownloadRow>, String> {
    db.downloads().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn download_cancel(jobs: State<'_, Jobs>, id: i64) {
    if let Some(c) = jobs.cancel.lock().unwrap().get(&id) {
        c.store(true, Ordering::Relaxed);
    }
}

/// Saves subtitle tracks beside the video as `<video name>.sub-<n>-<label>.<ext>`. Best effort: a
/// track that can't be fetched is skipped, the episode itself is already saved.
async fn save_subs(video: &Path, subs: &[koma_core::Subtitle], headers: &[(String, String)]) {
    let http = reqwest::Client::builder().timeout(std::time::Duration::from_secs(30)).build().unwrap_or_default();
    let stem = video.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let dir = video.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    for (n, sub) in subs.iter().filter(|s| seen.insert(s.url.clone())).take(60).enumerate() {
        if koma_ext::net::check_url_app(&sub.url, koma_ext::net::NetPolicy::app()).is_err() {
            continue;
        }
        let path = sub.url.split(['?', '#']).next().unwrap_or("");
        let ext = match path.rsplit('.').next().map(str::to_ascii_lowercase).as_deref() {
            Some(e @ ("vtt" | "srt" | "ass" | "ssa")) => e.to_owned(),
            _ => "vtt".to_owned(),
        };
        let mut req = http.get(&sub.url);
        for (k, v) in headers {
            req = req.header(k, v);
        }
        let Ok(resp) = req.send().await.and_then(|r| r.error_for_status()) else { continue };
        let Ok(body) = resp.bytes().await else { continue };
        if body.is_empty() || body.len() > 20 * 1024 * 1024 {
            continue;
        }
        let label: String = safe_name(&sub.label).chars().take(40).collect();
        let _ = std::fs::write(dir.join(format!("{stem}.sub-{n}-{label}.{ext}")), &body);
    }
}

#[derive(serde::Serialize)]
pub struct SubFile {
    label: String,
    /// relative to the downloads folder, served by klocal
    path: String,
}

/// Subtitle files saved with a downloaded episode.
#[tauri::command]
pub fn download_subs(app: AppHandle, db: State<'_, Store>, id: i64) -> Result<Vec<SubFile>, String> {
    let d = db.download(id).map_err(|e| e.to_string())?.ok_or("no such download")?;
    let base = root(&app, &db);
    let video = crate::media::inside(&base, &d.path).ok_or("bad path")?;
    let (Some(dir), Some(stem)) = (video.parent(), video.file_stem().map(|s| s.to_string_lossy().into_owned())) else {
        return Ok(vec![]);
    };
    let rel_dir = d.path.rsplit_once('/').map(|x| x.0).unwrap_or("");
    let prefix = format!("{stem}.sub-");
    let mut out: Vec<(usize, SubFile)> = vec![];
    for e in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(rest) = name.strip_prefix(&prefix) else { continue };
        let Some((n, tail)) = rest.split_once('-') else { continue };
        let label = tail.rsplit_once('.').map(|x| x.0).unwrap_or(tail).to_owned();
        out.push((n.parse().unwrap_or(0), SubFile { label, path: format!("{rel_dir}/{name}") }));
    }
    out.sort_by_key(|x| x.0);
    Ok(out.into_iter().map(|x| x.1).collect())
}

/// Saves a frame grabbed from the player (base64 PNG) under <downloads>/Screenshots.
#[tauri::command]
pub fn save_screenshot(app: AppHandle, db: State<'_, Store>, name: String, png: String) -> Result<String, String> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(png.as_bytes()).map_err(|e| e.to_string())?;
    if bytes.len() > 40 * 1024 * 1024 {
        return Err("image too large".into());
    }
    let dir = root(&app, &db).join("Screenshots");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let file = dir.join(format!("{} {stamp}.png", safe_name(&name)));
    std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
    Ok(file.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn download_remove(app: AppHandle, db: State<'_, Store>, id: i64) -> Result<(), String> {
    if let Some(d) = db.download(id).map_err(|e| e.to_string())?
        && let Some(p) = crate::media::inside(&root(&app, &db), &d.path)
    {
        if p.is_dir() {
            let _ = std::fs::remove_dir_all(p);
        } else {
            // the subtitle files saved beside it go with it
            if let (Some(dir), Some(stem)) = (p.parent(), p.file_stem().map(|s| s.to_string_lossy().into_owned())) {
                let prefix = format!("{stem}.sub-");
                for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                    if e.file_name().to_string_lossy().starts_with(&prefix) {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
            }
            let _ = std::fs::remove_file(p);
        }
    }
    db.remove_download(id).map_err(|e| e.to_string())?;
    emit(&app);
    Ok(())
}

/// For manga: relative image paths (served by klocal). For anime: the relative video path.
#[tauri::command]
pub fn download_files(
    app: AppHandle,
    db: State<'_, Store>,
    id: i64,
) -> Result<Vec<String>, String> {
    let d = db
        .download(id)
        .map_err(|e| e.to_string())?
        .ok_or("no such download")?;
    let base = root(&app, &db);
    let p = crate::media::inside(&base, &d.path).ok_or("bad path")?;
    if d.kind == "manga" {
        let mut files: Vec<String> = std::fs::read_dir(&p)
            .map_err(|e| e.to_string())?
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        files.sort();
        Ok(files
            .into_iter()
            .map(|f| format!("{}/{f}", d.path))
            .collect())
    } else {
        // relative to the downloads folder, like manga pages, so klocal can serve it
        Ok(vec![d.path.clone()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_names() {
        assert_eq!(safe_name("Re:Zero / S2?"), "Re_Zero _ S2_");
        assert_eq!(safe_name("..."), "untitled");
        assert_eq!(safe_name("  a.  "), "a");
        assert_eq!(safe_name("../../x"), ".._.._x");
        assert!(safe_name(&"x".repeat(300)).len() <= 80);
    }
}
