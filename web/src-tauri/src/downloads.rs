//! Offline downloads: manga pages as image files, episodes as video files.
//!
//! Downloads go through a queue. At most `limit` run at once (default 2). The rest wait as "queued",
//! or "paused" when the user holds them. A download that was running when the app closed comes back as
//! queued at the next start. Direct video links resume from the bytes already on disk when the server
//! allows it. Everything else starts clean, and a file is only marked done once it's complete.
use crate::sources::{Registry, source};
use koma_store::{DownloadRow, Store};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::io::AsyncWriteExt;

pub const DEFAULT_LIMIT: usize = 2;
pub const MAX_LIMIT: usize = 8;
const PAUSED: &str = "paused";
const CANCELLED: &str = "cancelled";

const RUN: u8 = 0;
const PAUSE: u8 = 1;
const CANCEL: u8 = 2;

/// What a running download has been asked to do. A cancel wins over a pause.
#[derive(Default)]
pub struct Ctl(AtomicU8);

impl Ctl {
    fn request(&self, to: u8) {
        self.0.fetch_max(to, Ordering::Relaxed);
    }

    fn stopping(&self) -> bool {
        self.0.load(Ordering::Relaxed) != RUN
    }

    /// Ok while the download may keep going. Otherwise the error the download stops with.
    fn check(&self) -> Result<(), String> {
        match self.0.load(Ordering::Relaxed) {
            RUN => Ok(()),
            PAUSE => Err(PAUSED.into()),
            _ => Err(CANCELLED.into()),
        }
    }
}

#[derive(Default)]
pub struct Jobs {
    running: Mutex<HashMap<i64, Arc<Ctl>>>,
    /// 0 until the user sets it; then the default applies.
    limit: AtomicUsize,
}

impl Jobs {
    fn limit(&self) -> usize {
        match self.limit.load(Ordering::Relaxed) {
            0 => DEFAULT_LIMIT,
            n => n,
        }
    }

    fn stopping(&self, id: i64) -> bool {
        self.running.lock().unwrap().get(&id).is_some_and(|c| c.stopping())
    }

    /// Tells a running download to stop. False when it isn't running.
    fn signal(&self, id: i64, to: u8) -> bool {
        match self.running.lock().unwrap().get(&id) {
            Some(c) => {
                c.request(to);
                true
            }
            None => false,
        }
    }
}

#[derive(Deserialize, Serialize, Clone)]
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

/// Queue details kept beside a download: its torrent link (for copying), and the direct link and size
/// of a partial file so a paused or interrupted download can pick up where it stopped.
#[derive(Serialize, Deserialize, Default, Clone, Debug)]
#[serde(default)]
struct Meta {
    magnet: String,
    url: String,
    bytes: u64,
}

/// A user's request on one download. `after_action` decides what state it leads to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Pause,
    Resume,
    Retry,
}

/// The state a download moves to on an action, or None when the action doesn't apply.
pub fn after_action(state: &str, action: Action) -> Option<&'static str> {
    match (action, state) {
        (Action::Pause, "queued" | "downloading") => Some("paused"),
        (Action::Resume, "paused") => Some("queued"),
        (Action::Retry, s) if s.starts_with("failed") => Some("queued"),
        _ => None,
    }
}

/// The downloads to start now: queued ones, in queue order, that aren't running, up to the free slots.
pub fn plan_starts(rows: &[DownloadRow], running: &[i64], limit: usize) -> Vec<i64> {
    let free = limit.saturating_sub(running.len());
    let mut waiting: Vec<&DownloadRow> = rows.iter().filter(|r| r.state == "queued" && !running.contains(&r.id)).collect();
    waiting.sort_by_key(|r| (r.prio, r.id));
    waiting.into_iter().take(free).map(|r| r.id).collect()
}

/// The queue order that puts a download first.
pub fn top_prio(rows: &[DownloadRow]) -> i64 {
    rows.iter().map(|r| r.prio).min().unwrap_or(0) - 1
}

/// The total from a Content-Range header value such as `bytes 100-199/1000`.
pub fn parse_content_range_total(value: &str) -> Option<u64> {
    value.rsplit('/').next()?.trim().parse().ok()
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
    ctl: &Ctl,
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
                if let Err(e) = ctl.check() { let _ = child.kill().await; return Err(e); }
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
    ctl: &Ctl,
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
        ctl.check()?;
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
    // a download that is pausing or being cancelled keeps the state it was given, not "downloading"
    if state == "downloading" && app.state::<Jobs>().stopping(id) {
        return;
    }
    let _ = db.update_download(id, state, done, total);
    emit(app);
}

fn read_meta(db: &Store, id: i64) -> (String, Meta) {
    let (req, meta) = db.download_meta(id).unwrap_or_default();
    (req, serde_json::from_str(&meta).unwrap_or_default())
}

fn write_meta(db: &Store, id: i64, meta: &Meta) {
    let req = db.download_meta(id).map(|(r, _)| r).unwrap_or_default();
    let _ = db.set_download_meta(id, &req, &serde_json::to_string(meta).unwrap_or_default());
}

async fn get_images(
    app: &AppHandle,
    id: i64,
    dir: &Path,
    pages: Vec<koma_core::PageImage>,
    ctl: &Ctl,
) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?;
    let total = pages.len() as u32;
    let db = app.state::<Store>();
    // pages saved by an earlier try are kept; each page is written under a .part name and renamed when whole
    let saved: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    for (i, p) in pages.iter().enumerate() {
        ctl.check()?;
        let stem = format!("{:03}.", i + 1);
        if saved.iter().any(|n| n.starts_with(&stem) && !n.ends_with(".part")) {
            set_state(app, &db, id, "downloading", i as u32 + 1, total);
            continue;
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
        let name = format!("{stem}{}", ext_of(&p.url, &bytes));
        let tmp = dir.join(format!("{name}.part"));
        std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, dir.join(&name)).map_err(|e| e.to_string())?;
        set_state(app, &db, id, "downloading", i as u32 + 1, total);
    }
    // leftovers from a save that was cut off
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().ends_with(".part") {
            let _ = std::fs::remove_file(e.path());
        }
    }
    Ok(())
}

async fn open_stream(http: &reqwest::Client, v: &koma_core::Video, from: u64) -> Result<reqwest::Response, String> {
    let mut req = http.get(&v.url);
    for (k, val) in &v.headers {
        req = req.header(k, val);
    }
    if from > 0 {
        req = req.header("Range", format!("bytes={from}-"));
    }
    req.send().await.and_then(|r| r.error_for_status()).map_err(|e| e.to_string())
}

/// Opens a direct stream from `have` bytes in when the server honours the range and the size matches the
/// earlier try. Anything else starts from the beginning. Returns the response and the byte it starts at.
async fn start_stream(http: &reqwest::Client, v: &koma_core::Video, have: u64, expect: u64) -> Result<(reqwest::Response, u64), String> {
    if have > 0
        && let Ok(r) = open_stream(http, v, have).await
        && r.status().as_u16() == 206
        && r.headers().get("content-range").and_then(|c| c.to_str().ok()).and_then(parse_content_range_total) == Some(expect)
    {
        return Ok((r, have));
    }
    Ok((open_stream(http, v, 0).await?, 0))
}

async fn get_video(
    app: &AppHandle,
    id: i64,
    file: &Path,
    v: &koma_core::Video,
    ctl: &Ctl,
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
    let (_, mut meta) = read_meta(&db, id);
    if is_hls {
        // these can't resume, so no partial link is kept for them
        meta.url.clear();
        meta.bytes = 0;
        write_meta(&db, id, &meta);
        if let Some(ff) = find_ffmpeg(&db) {
            return ffmpeg_copy(app, id, &ff, file, v, ctl).await;
        }
        if lower.contains(".m3u8") {
            return hls_to_file(app, id, file, v, ctl).await;
        }
        return Err("this stream needs ffmpeg to download. Install it (scoop install ffmpeg) and try again".into());
    }
    // the bytes from an earlier try count only when it was the same link and the file is still short of its size
    let have = match std::fs::metadata(file) {
        Ok(m) if !own && meta.url == v.url && meta.bytes > 0 && m.len() < meta.bytes => m.len(),
        _ => 0,
    };
    // a connection that goes quiet fails here, so the next stream is tried instead of hanging forever
    // Koma's own torrent server is exempt: it goes quiet for as long as peers take to answer
    let mut builder = reqwest::Client::builder().connect_timeout(std::time::Duration::from_secs(20));
    if !own {
        builder = builder.read_timeout(std::time::Duration::from_secs(45));
    }
    let http = builder.build().map_err(|e| e.to_string())?;
    let (mut resp, from) = start_stream(&http, v, have, meta.bytes).await?;
    let total = if from > 0 { meta.bytes } else { resp.content_length().unwrap_or(0) };
    let ctype = resp
        .headers()
        .get("content-type")
        .and_then(|c| c.to_str().ok())
        .unwrap_or("")
        .to_lowercase();
    if ctype.starts_with("text/") || ctype.contains("json") || ctype.contains("mpegurl") || ctype.contains("dash+xml") {
        return Err(format!("that link isn't a video file ({ctype})"));
    }
    // a size of 0 means unknown, which can't resume; the link is kept only when the size is known
    meta.url = if own { String::new() } else { v.url.clone() };
    meta.bytes = total;
    write_meta(&db, id, &meta);
    let db = &db;
    let mut f = if from > 0 {
        tokio::fs::OpenOptions::new().append(true).open(file).await
    } else {
        tokio::fs::File::create(file).await
    }
    .map_err(|e| e.to_string())?;
    let mut got = from;
    let mut last = std::time::Instant::now();
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        if let Err(e) = ctl.check() {
            let _ = f.flush().await;
            return Err(e);
        }
        f.write_all(&chunk).await.map_err(|e| e.to_string())?;
        got += chunk.len() as u64;
        if last.elapsed() > std::time::Duration::from_millis(700) {
            last = std::time::Instant::now();
            let pct = (got * 100).checked_div(total).unwrap_or(0) as u32;
            set_state(app, db, id, "downloading", pct, 100);
        }
    }
    f.flush().await.map_err(|e| e.to_string())?;
    if total > 0 && got != total {
        return Err("the download stopped early".into());
    }
    Ok(())
}

/// Runs one download to the end (done, paused, cancelled or failed), then starts whatever is next in line.
async fn run(app: AppHandle, id: i64, ctl: Arc<Ctl>) {
    let result = work(&app, id, &ctl).await;
    finish(&app, id, result);
    app.state::<Jobs>().running.lock().unwrap().remove(&id);
    pump(&app);
}

async fn work(app: &AppHandle, id: i64, ctl: &Ctl) -> Result<(), String> {
    let db = app.state::<Store>();
    let row = db.download(id).map_err(|e| e.to_string())?.ok_or("that download is gone")?;
    let (req_json, _) = db.download_meta(id).map_err(|e| e.to_string())?;
    let req: DownloadRequest = serde_json::from_str(&req_json).map_err(|_| "this was saved by an older version, so download it again".to_string())?;
    let base = root(app, &db);
    let target = base.join(&row.path);
    let reg = app.state::<Registry>();
    let eng = app.state::<Arc<koma_engine::engine::Engine>>();
    if req.kind == "manga" {
        let src = source(&db, &reg, &eng, &req.source_id).await?;
        let pages = src.pages(&req.url).await.map_err(|e| e.to_string())?;
        if pages.is_empty() {
            return Err("the source returned no pages".into());
        }
        return get_images(app, id, &target, pages, ctl).await;
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    // the streams already found first: they carry the viewer's choice and may come from a fallback source
    let saved: Vec<koma_core::Video> = req.video.iter().cloned().chain(req.alts.iter().cloned()).collect();
    let mut last = String::new();
    if !saved.is_empty() {
        match try_streams(app, id, &target, saved.clone(), &req, ctl).await {
            Ok(()) => return Ok(()),
            Err(e) if e == CANCELLED || e == PAUSED => return Err(e),
            Err(e) => last = e,
        }
    }
    // links expire, so ask the source again
    let fresh = match source(&db, &reg, &eng, &req.source_id).await {
        Ok(src) => src.videos(&req.url).await.map_err(|e| format!("couldn't get streams from the source: {e}")),
        Err(e) => Err(e),
    };
    let mut fresh = match fresh {
        Ok(v) if !v.is_empty() => v,
        Ok(_) if last.is_empty() => return Err("the source returned no streams".into()),
        Err(e) if last.is_empty() => return Err(e),
        _ => return Err(last),
    };
    // the quality picked the first time comes first again
    if let Some(chosen) = saved.first() {
        fresh.sort_by_key(|v| v.quality != chosen.quality);
    }
    try_streams(app, id, &target, fresh, &req, ctl).await
}

/// Tries up to six streams in turn and keeps the subtitles of the one that works.
async fn try_streams(
    app: &AppHandle,
    id: i64,
    target: &Path,
    mut vids: Vec<koma_core::Video>,
    req: &DownloadRequest,
    ctl: &Ctl,
) -> Result<(), String> {
    let db = app.state::<Store>();
    // direct links before torrents, keeping the chosen one first among equals
    vids.sort_by_key(|v| v.url.starts_with("magnet:"));
    if let Some(m) = vids.iter().find(|v| v.url.starts_with("magnet:")) {
        let (_, mut meta) = read_meta(&db, id);
        meta.magnet = m.url.clone();
        write_meta(&db, id, &meta);
    }
    let mut last = String::new();
    for v in vids.iter().take(6) {
        match get_video(app, id, target, v, ctl).await {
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
                save_subs(target, &subs, &v.headers).await;
                return Ok(());
            }
            Err(e) if e == CANCELLED || e == PAUSED => return Err(e),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Records how a run ended. Done files are final; paused and failed ones keep only what can resume.
fn finish(app: &AppHandle, id: i64, result: Result<(), String>) {
    let db = app.state::<Store>();
    let Ok(Some(row)) = db.download(id) else { return };
    let base = root(app, &db);
    match result {
        Ok(()) => {
            let (_, mut meta) = read_meta(&db, id);
            meta.url.clear();
            meta.bytes = 0;
            write_meta(&db, id, &meta);
            let total = row.total.max(row.done).max(1);
            let _ = db.update_download(id, "done", total, total);
        }
        Err(e) if e == CANCELLED => {
            delete_files(&base, &row.path);
            let _ = db.remove_download(id);
        }
        Err(e) => {
            let (_, meta) = read_meta(&db, id);
            // manga pages are whole files and always resume; a video only resumes from a known size
            let resumable = row.kind == "manga" || (!meta.url.is_empty() && meta.bytes > 0);
            if !resumable {
                remove_partial(&base, &row.path);
            }
            if e == PAUSED {
                let _ = db.update_download(id, "paused", row.done, row.total);
            } else {
                let _ = db.update_download(id, &format!("failed: {e}"), 0, 0);
            }
        }
    }
    emit(app);
}

/// Starts queued downloads while there are free slots.
pub fn pump(app: &AppHandle) {
    let db = app.state::<Store>();
    let jobs = app.state::<Jobs>();
    if let Ok(rows) = db.downloads() {
        let mut running = jobs.running.lock().unwrap();
        let busy: Vec<i64> = running.keys().copied().collect();
        for id in plan_starts(&rows, &busy, jobs.limit()) {
            let ctl = Arc::new(Ctl::default());
            running.insert(id, ctl.clone());
            let _ = db.update_download(id, "downloading", 0, 0);
            tauri::async_runtime::spawn(run(app.clone(), id, ctl));
        }
    }
    emit(app);
}

/// At startup: downloads that were running go back to the queue (their partial files stay for a resume),
/// the saved concurrency comes back, and queued work starts again. Paused and failed ones stay as they were.
pub fn recover(app: &AppHandle) {
    let db = app.state::<Store>();
    let jobs = app.state::<Jobs>();
    if let Some(n) = db.get("download_concurrency").ok().flatten().and_then(|s| s.parse::<usize>().ok()) {
        jobs.limit.store(n.clamp(1, MAX_LIMIT), Ordering::Relaxed);
    }
    if let Ok(rows) = db.downloads() {
        for d in rows.iter().filter(|d| d.state == "downloading") {
            let _ = db.update_download(d.id, "queued", 0, 0);
        }
    }
    pump(app);
}

/// Applies a user action to one download.
fn act(app: &AppHandle, id: i64, action: Action) -> Result<(), String> {
    let db = app.state::<Store>();
    let Some(row) = db.download(id).map_err(|e| e.to_string())? else { return Ok(()) };
    let Some(next) = after_action(&row.state, action) else { return Ok(()) };
    // a running download stops at its next chunk and records the pause itself
    if action == Action::Pause && app.state::<Jobs>().signal(id, PAUSE) {
        return Ok(());
    }
    db.update_download(id, next, row.done, row.total).map_err(|e| e.to_string())?;
    pump(app);
    Ok(())
}

fn magnet_in(req: &DownloadRequest) -> String {
    req.video
        .iter()
        .chain(req.alts.iter())
        .map(|v| v.url.clone())
        .find(|u| u.starts_with("magnet:"))
        .unwrap_or_default()
}

#[tauri::command]
pub fn download_start(app: AppHandle, db: State<'_, Store>, req: DownloadRequest) -> Result<i64, String> {
    let folder = safe_name(&req.title);
    let chapter = safe_name(&req.chapter);
    let rel = if req.kind == "manga" {
        format!("{folder}/{chapter}")
    } else {
        format!("{folder}/{chapter}.mp4")
    };
    let rows = db.downloads().map_err(|e| e.to_string())?;
    let same = |d: &DownloadRow| {
        d.media_id == req.media_id && d.kind == req.kind && d.chapter == req.chapter && (d.media_id != 0 || d.title == req.title)
    };
    if rows.iter().any(|d| same(d) && matches!(d.state.as_str(), "queued" | "downloading" | "paused")) {
        return Err("That one is already in your downloads.".into());
    }
    // two entries must never share files: cancelling one would delete the other's
    // (Windows treats names that differ only in case as one folder)
    if rows.iter().any(|d| !same(d) && d.path.to_lowercase() == rel.to_lowercase()) {
        return Err("Something with the same name is already in your downloads.".into());
    }
    // pages saved from another source can't be topped up: they would end up mixed into one chapter
    if req.kind == "manga" {
        // only a folder Koma recorded itself is ever cleared: one it knows nothing about may be the user's own
        let other_source = rows.iter().find(|d| same(d) && d.path == rel).is_some_and(|d| {
            let saved = db.download_meta(d.id).map(|(r, _)| r).unwrap_or_default();
            !serde_json::from_str::<DownloadRequest>(&saved).is_ok_and(|p| p.source_id == req.source_id && p.url == req.url)
        });
        if other_source {
            delete_files(&root(&app, &db), &rel);
        }
    }
    let row = DownloadRow {
        id: 0,
        media_id: req.media_id,
        kind: req.kind.clone(),
        title: req.title.clone(),
        chapter: req.chapter.clone(),
        path: rel,
        state: "queued".into(),
        done: 0,
        total: 0,
        cover: req.cover.clone(),
        prio: 0,
    };
    let id = db.add_download(&row).map_err(|e| e.to_string())?;
    // new downloads go to the back of the line
    let next = rows.iter().map(|r| r.prio).max().unwrap_or(0) + 1;
    db.set_download_prio(id, next).map_err(|e| e.to_string())?;
    let meta = Meta { magnet: magnet_in(&req), ..Default::default() };
    let saved = serde_json::to_string(&req).map_err(|e| e.to_string())?;
    db.set_download_meta(id, &saved, &serde_json::to_string(&meta).unwrap_or_default()).map_err(|e| e.to_string())?;
    pump(&app);
    Ok(id)
}

#[tauri::command]
pub fn download_list(db: State<'_, Store>) -> Result<Vec<DownloadRow>, String> {
    db.downloads().map_err(|e| e.to_string())
}

/// Removes a download. A running one is stopped first, and it cleans up after itself.
fn remove(app: &AppHandle, id: i64) -> Result<(), String> {
    if app.state::<Jobs>().signal(id, CANCEL) {
        return Ok(());
    }
    let db = app.state::<Store>();
    if let Some(d) = db.download(id).map_err(|e| e.to_string())? {
        delete_files(&root(app, &db), &d.path);
    }
    db.remove_download(id).map_err(|e| e.to_string())?;
    pump(app);
    Ok(())
}

#[tauri::command]
pub fn download_cancel(app: AppHandle, id: i64) -> Result<(), String> {
    remove(&app, id)
}

#[tauri::command]
pub fn download_pause(app: AppHandle, id: i64) -> Result<(), String> {
    act(&app, id, Action::Pause)
}

#[tauri::command]
pub fn download_resume(app: AppHandle, id: i64) -> Result<(), String> {
    act(&app, id, Action::Resume)
}

#[tauri::command]
pub fn download_retry(app: AppHandle, id: i64) -> Result<(), String> {
    act(&app, id, Action::Retry)
}

/// Moves a waiting or paused download to the front of the queue.
#[tauri::command]
pub fn download_top(app: AppHandle, db: State<'_, Store>, id: i64) -> Result<(), String> {
    let rows = db.downloads().map_err(|e| e.to_string())?;
    if let Some(d) = rows.iter().find(|d| d.id == id && matches!(d.state.as_str(), "queued" | "paused")) {
        db.set_download_prio(d.id, top_prio(&rows)).map_err(|e| e.to_string())?;
        pump(&app);
    }
    Ok(())
}

#[tauri::command]
pub fn download_pause_all(app: AppHandle, db: State<'_, Store>) -> Result<(), String> {
    for d in db.downloads().map_err(|e| e.to_string())? {
        let _ = act(&app, d.id, Action::Pause);
    }
    Ok(())
}

#[tauri::command]
pub fn download_resume_all(app: AppHandle, db: State<'_, Store>) -> Result<(), String> {
    for d in db.downloads().map_err(|e| e.to_string())? {
        let _ = act(&app, d.id, Action::Resume);
    }
    Ok(())
}

#[tauri::command]
pub fn download_concurrency(jobs: State<'_, Jobs>) -> usize {
    jobs.limit()
}

/// Sets how many downloads run at once (1 to 8) and remembers it.
#[tauri::command]
pub fn download_set_concurrency(app: AppHandle, db: State<'_, Store>, jobs: State<'_, Jobs>, n: usize) -> Result<usize, String> {
    let n = n.clamp(1, MAX_LIMIT);
    jobs.limit.store(n, Ordering::Relaxed);
    db.set("download_concurrency", &n.to_string()).map_err(|e| e.to_string())?;
    pump(&app);
    Ok(n)
}

/// The torrent link behind a download, for copying. None when it came from a direct link.
#[tauri::command]
pub fn download_magnet(db: State<'_, Store>, id: i64) -> Option<String> {
    let (_, meta) = read_meta(&db, id);
    (!meta.magnet.is_empty()).then_some(meta.magnet)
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

/// Deletes a download's files: the folder for manga, or the video with its subtitle files.
fn delete_files(base: &Path, rel: &str) {
    let Some(p) = crate::media::inside(base, rel) else { return };
    if p.is_dir() {
        let _ = std::fs::remove_dir_all(&p);
        return;
    }
    // the subtitle files saved beside it go with it
    if let (Some(dir), Some(stem)) = (p.parent(), p.file_stem().map(|s| s.to_string_lossy().into_owned())) {
        let prefix = format!("{stem}.sub-");
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().starts_with(&prefix) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let _ = std::fs::remove_file(&p);
}

/// Drops a video's partial file, the one that can't resume.
fn remove_partial(base: &Path, rel: &str) {
    if let Some(p) = crate::media::inside(base, rel)
        && p.is_file()
    {
        let _ = std::fs::remove_file(&p);
    }
}

#[tauri::command]
pub fn download_remove(app: AppHandle, id: i64) -> Result<(), String> {
    remove(&app, id)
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

    fn row(id: i64, prio: i64, state: &str) -> DownloadRow {
        DownloadRow {
            id,
            media_id: 1,
            kind: "anime".into(),
            title: "T".into(),
            chapter: format!("{id}"),
            path: format!("T/{id}.mp4"),
            state: state.into(),
            done: 0,
            total: 0,
            cover: None,
            prio,
        }
    }

    #[test]
    fn safe_names() {
        assert_eq!(safe_name("Re:Zero / S2?"), "Re_Zero _ S2_");
        assert_eq!(safe_name("..."), "untitled");
        assert_eq!(safe_name("  a.  "), "a");
        assert_eq!(safe_name("../../x"), ".._.._x");
        assert!(safe_name(&"x".repeat(300)).len() <= 80);
    }

    #[test]
    fn pause_resume_retry_lead_to_the_right_state() {
        use Action::*;
        assert_eq!(after_action("queued", Pause), Some("paused"));
        assert_eq!(after_action("downloading", Pause), Some("paused"));
        assert_eq!(after_action("paused", Pause), None);
        assert_eq!(after_action("done", Pause), None);
        assert_eq!(after_action("paused", Resume), Some("queued"));
        assert_eq!(after_action("queued", Resume), None);
        assert_eq!(after_action("failed: boom", Retry), Some("queued"));
        assert_eq!(after_action("done", Retry), None);
        assert_eq!(after_action("downloading", Retry), None);
    }

    #[test]
    fn starts_respect_the_limit_queue_order_and_running_ones() {
        let rows = vec![row(1, 0, "queued"), row(2, 0, "queued"), row(3, 0, "queued"), row(4, 0, "paused")];
        assert_eq!(plan_starts(&rows, &[], 2), vec![1, 2]);
        assert_eq!(plan_starts(&rows, &[1], 2), vec![2]);
        assert!(plan_starts(&rows, &[1, 2], 2).is_empty());
        assert_eq!(plan_starts(&rows, &[], 8), vec![1, 2, 3], "paused rows never start on their own");
    }

    #[test]
    fn a_moved_download_starts_first() {
        let mut rows = vec![row(1, 0, "queued"), row(2, 1, "queued"), row(3, 2, "queued")];
        assert_eq!(top_prio(&rows), -1);
        rows[2].prio = top_prio(&rows);
        assert_eq!(plan_starts(&rows, &[], 1), vec![3]);
        assert!(top_prio(&[]) < 0);
    }

    #[test]
    fn concurrency_limit_of_one_runs_one_at_a_time() {
        let rows = vec![row(1, 0, "queued"), row(2, 0, "queued")];
        assert_eq!(plan_starts(&rows, &[], 1), vec![1]);
        assert!(plan_starts(&rows, &[1], 1).is_empty());
    }

    #[test]
    fn a_cancel_beats_a_pause_and_a_pause_stops_with_its_own_message() {
        let c = Ctl::default();
        assert!(c.check().is_ok() && !c.stopping());
        c.request(PAUSE);
        assert_eq!(c.check(), Err(PAUSED.to_string()));
        c.request(CANCEL);
        c.request(PAUSE);
        assert_eq!(c.check(), Err(CANCELLED.to_string()));
    }

    #[test]
    fn content_range_totals_parse() {
        assert_eq!(parse_content_range_total("bytes 100-199/1000"), Some(1000));
        assert_eq!(parse_content_range_total("bytes */1000"), Some(1000));
        assert_eq!(parse_content_range_total("bytes 0-1/*"), None);
        assert_eq!(parse_content_range_total("nonsense"), None);
    }
}
