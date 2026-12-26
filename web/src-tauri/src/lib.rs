use koma_engine::{engine, torrent};

/// Lets the shared engine report progress to the window.
pub struct WinEmit(pub tauri::AppHandle);
impl koma_engine::Emit for WinEmit {
    fn emit(&self, name: &str, payload: serde_json::Value) {
        use tauri::Emitter;
        let _ = self.0.emit(name, payload);
    }
}

mod transcode;
mod cinema;
mod downloads;
mod fillers;
mod media;
mod loopback;
mod cast;
mod cast_dlna;
mod cast_v2;
mod player;
mod release;
mod backup;
mod update;
mod profiles;
mod sources;

use koma_core::{Media, MediaKind, Progress};
use koma_store::Store;
use koma_tracker::{AniList, ListEntry, MediaDetail, Viewer, oauth};
use std::time::Duration;
use tauri::{Manager, State};
use tauri_plugin_opener::OpenerExt;

type Tracker<'a> = State<'a, AniList>;
type Db<'a> = State<'a, Store>;

/// The current profile's data folder. A debug build can point the app elsewhere with KOMA_DATA_DIR so tests
/// never touch real data.
pub fn data_dir(app: &tauri::AppHandle) -> std::path::PathBuf {
    profiles::folder_of(&profiles::base(app), &profiles::active(app))
}

/// Same for every window (WebView2 requires it), and lets the mini player start playing without a click.
const WEBVIEW_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required";

/// Recommendations from the user's taste. `mode` is "for_you" (a curated list) or "next" (shows worth starting now).
/// The AniList data behind it is cached on disk for six hours; `refresh` fetches it again.
static REFRESHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Only what the recommender reads, so the file on disk stays small: weak tags go, and the baseline set loses its titles and covers.
fn compact(mut inp: koma_tracker::reco::Inputs) -> koma_tracker::reco::Inputs {
    // the strongest few tags are all the model reads
    let trim = |i: &mut koma_tracker::reco::Item| {
        i.tags.retain(|t| t.1 >= 60);
        i.tags.sort_by(|a, b| b.1.cmp(&a.1));
        i.tags.truncate(8);
    };
    for s in &mut inp.seen {
        trim(&mut s.item);
        s.item.cover = None; // only suggestions are drawn, never the user's own list
    }
    inp.candidates.iter_mut().for_each(trim);
    for u in &mut inp.universe {
        trim(u);
        u.title.clear();
        u.cover = None;
        u.prequels.clear();
    }
    inp
}

/// The cache is stored compressed (it is repetitive text, so it shrinks to a fraction of its size). A plain file from an
/// older version is still read.
fn read_cache(file: &std::path::Path) -> Option<(u64, u64, koma_tracker::reco::Inputs)> {
    use std::io::Read;
    if let Ok(f) = std::fs::File::open(file.with_extension("json.gz")) {
        let mut raw = vec![];
        flate2::read::GzDecoder::new(f).read_to_end(&mut raw).ok()?;
        return serde_json::from_slice(&raw).ok();
    }
    std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok())
}
fn write_cache(file: &std::path::Path, v: &(u64, u64, &koma_tracker::reco::Inputs)) {
    use std::io::Write;
    let Ok(raw) = serde_json::to_vec(v) else { return };
    let mut z = flate2::write::GzEncoder::new(vec![], flate2::Compression::default());
    if z.write_all(&raw).is_ok()
        && let Ok(out) = z.finish()
        && std::fs::write(file.with_extension("json.gz"), out).is_ok()
    {
        let _ = std::fs::remove_file(file); // the old uncompressed copy
    }
}

async fn fetch_inputs(state: AniList, user_id: u64, recent: std::collections::HashMap<u64, f32>, file: std::path::PathBuf, now: u64) -> Result<koma_tracker::reco::Inputs, String> {
    let inp = compact(state.reco_inputs(user_id, &recent).await.map_err(|e| e.to_string())?);
    // compressing and writing the cache is file I/O, so it runs off the async workers
    let inp = tauri::async_runtime::spawn_blocking(move || {
        write_cache(&file, &(now, user_id, &inp));
        inp
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(inp)
}

/// The AniList data behind the recommendations, cached on disk. A cache older than six hours is still used straight away
/// while a fresh copy is fetched in the background, so opening Home never waits on the network after the first time.
async fn reco_inputs_cached(app: &tauri::AppHandle, state: &AniList, user_id: u64, recent: Vec<(u64, f32)>, refresh: bool) -> Result<(u64, koma_tracker::reco::Inputs), String> {
    use std::sync::atomic::Ordering;
    let file = data_dir(app).join("reco_cache.json");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let cached = {
        let f = file.clone();
        tauri::async_runtime::spawn_blocking(move || read_cache(&f)).await.ok().flatten()
    };
    let recent_map: std::collections::HashMap<u64, f32> = recent.into_iter().collect();
    let inputs = match cached {
        Some((at, uid, mut inp)) if !refresh && uid == user_id && inp.candidates.iter().any(|c| c.trend > 0.0) && inp.candidates.iter().any(|c| c.aired > 0) => {
            if now.saturating_sub(at) >= 6 * 3600 && !REFRESHING.swap(true, Ordering::SeqCst) {
                let (st, rm, f) = (state.clone(), recent_map.clone(), file.clone());
                tauri::async_runtime::spawn(async move {
                    let _ = fetch_inputs(st, user_id, rm, f, now).await;
                    REFRESHING.store(false, Ordering::SeqCst);
                });
            }
            for s in &mut inp.seen {
                s.recent = recent_map.get(&s.item.id).copied().unwrap_or(0.0);
            }
            inp
        }
        _ => fetch_inputs(state.clone(), user_id, recent_map, file, now).await?,
    };
    Ok((now, inputs))
}

pub(crate) fn signals_load(app: &tauri::AppHandle) -> koma_tracker::reco::Signals {
    let mut s: koma_tracker::reco::Signals = std::fs::read(data_dir(app).join("reco_signals.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    s.day = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) / 86_400) as u32;
    s
}
fn signals_save(app: &tauri::AppHandle, s: &koma_tracker::reco::Signals) {
    if let Ok(b) = serde_json::to_vec(s) {
        let _ = std::fs::write(data_dir(app).join("reco_signals.json"), b);
    }
}

#[tauri::command]
async fn reco(app: tauri::AppHandle, state: Tracker<'_>, user_id: u64, mode: String, recent: Vec<(u64, f32)>, refresh: bool) -> Result<Vec<koma_tracker::reco::Rec>, String> {
    use koma_tracker::reco::{Params, apply_dislikes, next_up, recommend};
    let (now, inputs) = reco_inputs_cached(&app, &state, user_id, recent, refresh).await?;
    let p = Params::default();
    let seen = apply_dislikes(&inputs.seen, &inputs.candidates, &signals_load(&app));
    Ok(match mode.as_str() {
        "next" => next_up(&seen, &inputs.candidates, &inputs.universe, now, 8, &p),
        _ => recommend(&seen, &inputs.candidates, &inputs.universe, now, 24, &p),
    })
}

/// The home feed: several shelves, each from a different source, shaped by what was dismissed, opened and left unclicked.
#[tauri::command]
async fn reco_feed(app: tauri::AppHandle, state: Tracker<'_>, user_id: u64, recent: Vec<(u64, f32)>, refresh: bool) -> Result<Vec<koma_tracker::reco::Shelf>, String> {
    use koma_tracker::reco::{Params, feed};
    let (now, inputs) = reco_inputs_cached(&app, &state, user_id, recent, refresh).await?;
    let mut sig = signals_load(&app);
    let shelves = feed(&inputs.seen, &inputs.candidates, &inputs.universe, now, &sig, &Params::default());
    sig.record_shown(shelves.iter().flat_map(|s| s.items.iter().map(|r| r.item.id)));
    signals_save(&app, &sig);
    Ok(shelves)
}

/// "dismiss" (not interested), "open" (clicked into it) or "undo" (take a dismissal back).
#[tauri::command]
async fn reco_feedback(app: tauri::AppHandle, id: u64, action: String) {
    let mut sig = signals_load(&app);
    match action.as_str() {
        "dismiss" => {
            if !sig.dismissed.contains(&id) {
                sig.dismissed.push(id);
            }
        }
        "undo" => sig.dismissed.retain(|x| *x != id),
        "open" => {
            if !sig.opened.contains(&id) {
                sig.opened.push(id);
            }
        }
        _ => return,
    }
    signals_save(&app, &sig);
}

/// How much you'd like each of these shows, as a match percentage on the same scale as the recommendations.
#[tauri::command]
async fn match_for(app: tauri::AppHandle, state: Tracker<'_>, user_id: u64, ids: Vec<u64>) -> Result<Vec<koma_tracker::reco::Match>, String> {
    use koma_tracker::reco::{Params, apply_dislikes, match_items};
    let (now, inputs) = reco_inputs_cached(&app, &state, user_id, vec![], false).await?;
    let seen = apply_dislikes(&inputs.seen, &inputs.candidates, &signals_load(&app));
    let targets = state.items_by_ids(&ids).await;
    Ok(match_items(&seen, &inputs.candidates, &inputs.universe, &targets, now, &Params::default()))
}

/// Sets your score on AniList (0 to 100, 0 clears it).
#[tauri::command]
async fn rate_media(state: Tracker<'_>, media_id: u64, score: u32) -> Result<(), String> {
    if !state.has_token() {
        return Err("Sign in to AniList to save a score.".into());
    }
    state.save_score(media_id, score).await.map_err(|e| e.to_string())
}

/// Closes the mini player for good, whatever state its page is in.
#[tauri::command]
async fn pip_close(app: tauri::AppHandle) -> Result<(), String> {
    use tauri::Manager;
    if let Some(w) = app.get_webview_window("pip") {
        w.destroy().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Koma's own picture-in-picture: a small always-on-top window that plays the same stream.
#[tauri::command]
async fn pip_open(app: tauri::AppHandle) -> Result<(), String> {
    use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
    if let Some(w) = app.get_webview_window("pip") {
        let _ = w.set_focus();
        return Ok(());
    }
    let mut builder = WebviewWindowBuilder::new(&app, "pip", WebviewUrl::App("index.html".into()));
    if let Some(dir) = profiles::webview_dir(&app) {
        builder = builder.data_directory(dir);
    }
    let w = builder
        .title("Koma")
        .inner_size(480.0, 270.0)
        .min_inner_size(240.0, 135.0)
        .decorations(false)
        .always_on_top(true)
        .additional_browser_args(WEBVIEW_ARGS)
        .resizable(true)
        .shadow(true)
        .background_color(tauri::window::Color(0, 0, 0, 255))
        .build()
        .map_err(|e| e.to_string())?;
    // bottom-right corner of the screen the app is on
    if let Some(m) = app.get_webview_window("main").and_then(|m| m.current_monitor().ok().flatten()) {
        let (sw, sh, sx, sy) = (m.size().width as f64, m.size().height as f64, m.position().x as f64, m.position().y as f64);
        let k = m.scale_factor();
        let _ = w.set_position(tauri::PhysicalPosition::new((sx + sw - (480.0 * k) - 24.0 * k) as i32, (sy + sh - (270.0 * k) - 64.0 * k) as i32));
    }
    Ok(())
}

#[tauri::command]
fn app_info() -> koma_core::AppInfo {
    koma_core::app_info()
}

#[tauri::command]
async fn search(state: Tracker<'_>, query: String, kind: MediaKind) -> Result<Vec<Media>, String> {
    state.search(&query, kind).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn trending(state: Tracker<'_>, kind: MediaKind) -> Result<Vec<Media>, String> {
    state.trending(kind).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn person_page(state: Tracker<'_>, kind: String, id: u64) -> Result<koma_tracker::Credits, String> {
    state.credits(&kind, id).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn media_detail(state: Tracker<'_>, id: u64) -> Result<MediaDetail, String> {
    state.detail(id).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn media_tip(state: Tracker<'_>, id: u64) -> Result<MediaDetail, String> {
    state.tip(id).await.map_err(|e| e.to_string())
}

/// Returns the signed-in user if a saved token still works, otherwise None.
#[tauri::command]
async fn session(state: Tracker<'_>, db: Db<'_>) -> Result<Option<Viewer>, String> {
    if !state.has_token() {
        return Ok(None);
    }
    match state.viewer().await {
        Ok(v) => {
            cache_viewer(&db, &v);
            Ok(Some(v))
        }
        // Only AniList refusing the token ends the sign-in.
        Err(e) if e.is_auth() => {
            state.set_token(None);
            let _ = db.save_token(None);
            let _ = db.remove(VIEWER_KEY);
            Ok(None)
        }
        // A network drop or an outage keeps the user signed in, showing the account from the last successful check.
        Err(_) => Ok(cached_viewer(&db).or_else(|| db.load_token().and_then(|t| viewer_from_token(&t)))),
    }
}

/// The account id is inside the token, which is enough to stay signed in when nothing has been cached yet
/// (the first launch after an update). Nothing is written to the list until it has loaded.
fn viewer_from_token(token: &str) -> Option<Viewer> {
    let payload = token.split('.').nth(1)?;
    let bytes = base64::Engine::decode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, payload.trim_end_matches('=')).ok()?;
    let claims: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let sub = claims.get("sub")?;
    let id = sub.as_u64().or_else(|| sub.as_str()?.parse().ok())?;
    Some(Viewer { id, name: "AniList".into(), avatar: None, score_format: "POINT_10".into(), partial: true })
}

const VIEWER_KEY: &str = "viewer";

/// The signed-in account, saved so it can be shown when AniList can't be reached at launch.
fn cache_viewer(db: &Store, v: &Viewer) {
    if let Ok(json) = serde_json::to_string(v) {
        let _ = db.set(VIEWER_KEY, &json);
    }
}

fn cached_viewer(db: &Store) -> Option<Viewer> {
    db.get(VIEWER_KEY).ok().flatten().and_then(|j| serde_json::from_str(&j).ok())
}

#[tauri::command]
async fn login(app: tauri::AppHandle, state: Tracker<'_>, db: Db<'_>) -> Result<Viewer, String> {
    // Open the browser first: if that fails, no callback listener is left bound on the port.
    // The user needs seconds to sign in before AniList redirects, so the listener is ready in time.
    app.opener()
        .open_url(oauth::auth_url(), None::<&str>)
        .map_err(|e| e.to_string())?;
    let token = tauri::async_runtime::spawn_blocking(|| {
        oauth::wait_for_token(oauth::PORT, Duration::from_secs(180))
    })
    .await
    .map_err(|e| e.to_string())??;
    state.set_token(Some(token.clone()));
    match state.viewer().await {
        Ok(v) => {
            db.save_token(Some(&token)).map_err(|e| e.to_string())?;
            cache_viewer(&db, &v);
            Ok(v)
        }
        Err(e) => {
            state.set_token(None);
            Err(e.to_string())
        }
    }
}

#[tauri::command]
fn logout(state: Tracker<'_>, db: Db<'_>) -> Result<(), String> {
    state.set_token(None);
    let _ = db.remove(VIEWER_KEY);
    db.save_token(None).map_err(|e| e.to_string())
}

#[tauri::command]
async fn my_lists(
    state: Tracker<'_>,
    user_id: u64,
    kind: MediaKind,
) -> Result<Vec<ListEntry>, String> {
    state.lists(user_id, kind).await.map_err(|e| e.to_string())
}

/// Raw list entries with dates, length, genres and studios, for the yearly recap.
#[tauri::command]
async fn wrapped_lists(
    state: Tracker<'_>,
    user_id: u64,
    kind: MediaKind,
) -> Result<Vec<serde_json::Value>, String> {
    state
        .wrapped_entries(user_id, kind)
        .await
        .map_err(|e| e.to_string())
}

/// Saves locally first (works offline), then pushes to AniList when signed in.
#[tauri::command]
async fn sync_progress(
    state: Tracker<'_>,
    db: Db<'_>,
    media_id: u64,
    number: u32,
    status: Option<String>,
) -> Result<(), String> {
    db.save_progress(&Progress {
        media_id,
        number: number as f32,
        position: 0.0,
    })
    .map_err(|e| e.to_string())?;
    if state.has_token() {
        state
            .save_progress(media_id, number, status.as_deref())
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[derive(serde::Serialize, Clone)]
struct Skip {
    kind: String,
    start: f64,
    end: f64,
}

/// Looks up the MyAnimeList id for an AniList id (ani.zip keeps the mapping), for titles the tracker doesn't link itself.
async fn mal_for(anilist_id: u64) -> Option<u64> {
    let url = format!("https://api.ani.zip/mappings?anilist_id={anilist_id}");
    let v = reqwest::Client::new()
        .get(url)
        .timeout(Duration::from_secs(6))
        .send()
        .await
        .ok()?
        .json::<serde_json::Value>()
        .await
        .ok()?;
    v["mappings"]["mal_id"].as_u64()
}

async fn aniskip(mal_id: u64, episode: u32, length: f64) -> Vec<Skip> {
    let types = "types=op&types=ed&types=recap&types=mixed-op&types=mixed-ed";
    let tries: &[f64] = if length > 0.0 { &[length, 0.0] } else { &[0.0] };
    for &len in tries {
        // AniSkip matches times to the cut of the episode, so the real length gives the best match
        let url = format!(
            "https://api.aniskip.com/v2/skip-times/{mal_id}/{episode}?{types}&episodeLength={}",
            len.round() as u64
        );
        let Ok(r) = reqwest::Client::new()
            .get(url)
            .timeout(Duration::from_secs(8))
            .send()
            .await
        else {
            continue;
        };
        let Ok(v) = r.json::<serde_json::Value>().await else {
            continue;
        };
        let found: Vec<Skip> = v["results"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| {
                        Some(Skip {
                            kind: x["skipType"].as_str()?.to_owned(),
                            start: x["interval"]["startTime"].as_f64()?,
                            end: x["interval"]["endTime"].as_f64()?,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        if !found.is_empty() {
            return found;
        }
    }
    vec![]
}

/// Skip times from the online databases. Empty when nobody knows them (the player then falls back to what the
/// source itself reports, an estimate from earlier episodes, and a manual skip).
#[tauri::command]
async fn skip_times(anilist_id: u64, mal_id: Option<u64>, episode: u32, length: f64) -> Vec<Skip> {
    let mal = match mal_id {
        Some(m) => Some(m),
        None if anilist_id != 0 => mal_for(anilist_id).await,
        None => None,
    };
    match mal {
        Some(m) => aniskip(m, episode, length).await,
        None => vec![],
    }
}

/// Letters, digits, dash, dot and space only, so a name can never leave the folder it is meant for.
fn safe_part(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == ' ' { c } else { '_' })
        .collect::<String>()
        .trim_matches('.')
        .to_string()
}

fn koma_pictures(app: &tauri::AppHandle, folder: Option<&str>) -> Result<std::path::PathBuf, String> {
    let mut dir = app.path().picture_dir().map_err(|e| e.to_string())?.join("Koma");
    if let Some(f) = folder.map(safe_part).filter(|f| !f.is_empty()) {
        dir = dir.join(f);
    }
    Ok(dir)
}

/// Saves a PNG (a recap card or story page) into Pictures\Koma, optionally in a sub-folder, and returns where it went.
#[tauri::command]
async fn save_png(app: tauri::AppHandle, name: String, bytes: Vec<u8>, folder: Option<String>) -> Result<String, String> {
    let clean = safe_part(&name);
    if !clean.ends_with(".png") || bytes.len() > 20_000_000 {
        return Err("not a PNG I can save".into());
    }
    let dir = koma_pictures(&app, folder.as_deref())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(clean);
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

/// Opens a folder under Pictures\Koma in Explorer.
#[tauri::command]
async fn open_pictures(app: tauri::AppHandle, folder: String) -> Result<(), String> {
    let dir = koma_pictures(&app, Some(&folder))?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(dir.to_string_lossy(), None::<&str>)
        .map_err(|e| e.to_string())
}

// ---- sharing the recap: open the app if it is installed, otherwise the website ----

/// Everything a share target needs, for text already percent-encoded: (name, URL scheme of the desktop app, app link, website link).
fn share_def(id: &str, t: &str) -> Option<(&'static str, Option<&'static str>, Option<String>, String)> {
    Some(match id {
        "whatsapp" => ("WhatsApp", Some("whatsapp"), Some(format!("whatsapp://send?text={t}")), format!("https://wa.me/?text={t}")),
        "telegram" => ("Telegram", Some("tg"), Some(format!("tg://msg?text={t}")), "https://web.telegram.org/".into()),
        "instagram" => ("Instagram", Some("instagram"), Some("instagram://app".into()), "https://www.instagram.com/".into()),
        "x" => ("X", Some("twitter"), Some(format!("twitter://post?message={t}")), format!("https://x.com/intent/post?text={t}")),
        "reddit" => ("Reddit", None, None, format!("https://www.reddit.com/submit?title={t}")),
        "discord" => ("Discord", Some("discord"), Some("discord://-/channels/@me".into()), "https://discord.com/app".into()),
        _ => return None,
    })
}
const SHARE_IDS: [&str; 6] = ["whatsapp", "telegram", "instagram", "x", "reddit", "discord"];

fn percent_encode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => o.push(b as char),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

/// Whether the desktop has an app registered for a link scheme such as `whatsapp:`.
#[cfg(target_os = "linux")]
fn scheme_installed(scheme: &str) -> bool {
    let mut c = std::process::Command::new("xdg-mime");
    c.args(["query", "default", &format!("x-scheme-handler/{scheme}")]);
    koma_engine::host_env(&mut c);
    c.output().is_ok_and(|o| o.status.success() && !o.stdout.trim_ascii().is_empty())
}
/// Whether Windows has an app registered for a link scheme such as `whatsapp:`.
#[cfg(windows)]
fn scheme_installed(scheme: &str) -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("reg")
        .args(["query", &format!("HKCR\\{scheme}"), "/v", "URL Protocol"])
        .creation_flags(0x0800_0000) // no console window
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}
#[cfg(not(any(windows, target_os = "linux")))]
fn scheme_installed(_: &str) -> bool {
    false
}

#[derive(serde::Serialize)]
struct ShareTarget {
    id: &'static str,
    name: &'static str,
    /// The desktop app is installed, so sharing opens it. Otherwise the website opens.
    app: bool,
}

#[tauri::command]
async fn share_targets() -> Vec<ShareTarget> {
    SHARE_IDS
        .iter()
        .filter_map(|id| {
            let (name, scheme, _, _) = share_def(id, "")?;
            Some(ShareTarget { id, name, app: scheme.is_some_and(scheme_installed) })
        })
        .collect()
}

/// Opens the chosen app (or its website when the app isn't there) with a short message ready. Only these targets exist: no arbitrary links.
#[tauri::command]
async fn share_open(app: tauri::AppHandle, target: String, text: String) -> Result<String, String> {
    let text: String = text.chars().take(280).collect();
    let (_, scheme, app_url, web_url) = share_def(&target, &percent_encode(&text)).ok_or("unknown share target")?;
    let (url, via) = match (scheme, app_url) {
        (Some(sc), Some(u)) if scheme_installed(sc) => (u, "app"),
        _ => (web_url, "website"),
    };
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())?;
    Ok(via.into())
}

#[tauri::command]
async fn open_folder(app: tauri::AppHandle, db: Db<'_>, which: String) -> Result<(), String> {
    let path = match which.as_str() {
        "downloads" => downloads::root(&app, &db),
        _ => data_dir(&app),
    };
    std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn downloads_dir(app: tauri::AppHandle, db: Db<'_>) -> String {
    downloads::root(&app, &db).to_string_lossy().into_owned()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
/// Write panics to crash.log in the app data folder so a bug report has something to attach.
fn install_crash_log() {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(std::path::PathBuf::from)
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/share")))
    };
    let dir = base.map(|a| a.join("app.koma.desktop"));
    std::panic::set_hook(Box::new(move |info| {
        eprintln!("{info}");
        if let Some(d) = &dir {
            let _ = std::fs::create_dir_all(d);
            let line = format!(
                "[{:?}] {info}
",
                std::time::SystemTime::now()
            );
            let _ = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(d.join("crash.log"))
                .and_then(|mut f| std::io::Write::write_all(&mut f, line.as_bytes()));
        }
    }));
}

pub fn run() {
    install_crash_log();
    // WebKitGTK's DMA-BUF renderer draws a blank window with NVIDIA's own driver
    #[cfg(target_os = "linux")]
    if std::path::Path::new("/proc/driver/nvidia/version").exists() && std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        // SAFETY: nothing else is running yet, so no other thread can be reading the environment
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
    }
    let http = reqwest::Client::builder()
    .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/130.0 Safari/537.36")
    .timeout(Duration::from_secs(30))
    .build()
    .expect("http client");
    // the player's stream proxy re-checks every redirect, so a stream can't bounce into a local service
    let stream_http = reqwest::Client::builder()
    .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/130.0 Safari/537.36")
    .connect_timeout(Duration::from_secs(15))
    .timeout(Duration::from_secs(60))
    .redirect(reqwest::redirect::Policy::custom(|a| {
      if a.previous().len() < 8 && koma_ext::net::check_url_app(a.url().as_str(), koma_ext::net::NetPolicy::app()).is_ok() { a.follow() } else { a.stop() }
    }))
    .build()
    .expect("stream client");
    #[cfg(target_os = "linux")]
    let (img_http, proxy_http) = (http.clone(), stream_http.clone());
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        // size, position and maximised state come back next launch (not for the mini player, which always opens in its corner)
        .plugin(tauri_plugin_window_state::Builder::default().with_denylist(&["pip"]).build())
        .plugin(tauri_plugin_notification::init())
        .manage(AniList::new())
        .manage(sources::Registry::default())
        .manage(player::Player::default())
        .manage(downloads::Jobs::default())
        .manage(profiles::Unlocked::default())
        .manage(cast::Cast::default())
        .manage(std::sync::Arc::new(torrent::Torrents::default()))
        .manage(std::sync::Arc::new(transcode::Transcodes::default()))
        .register_asynchronous_uri_scheme_protocol("kimg", move |ctx, request, responder| {
            let dir = ctx
                .app_handle()
                .path()
                .app_cache_dir()
                .unwrap_or_default()
                .join("img");
            let http = http.clone();
            let path = request.uri().path().to_owned();
            let query = request.uri().query().unwrap_or("").to_owned();
            tauri::async_runtime::spawn(async move {
                responder.respond(media::serve_remote(dir, http, path, query).await);
            });
        })
        .register_asynchronous_uri_scheme_protocol("klocal", move |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let path = request.uri().path().to_owned();
            let range = request
                .headers()
                .get("range")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            tauri::async_runtime::spawn(async move {
                let root = downloads::root(&app, &app.state::<Store>());
                responder.respond(media::serve_local(root, path, range).await);
            });
        })
        .register_asynchronous_uri_scheme_protocol("ktrans", move |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let path = request.uri().path().to_owned();
            let range = request.headers().get("range").and_then(|v| v.to_str().ok()).map(str::to_owned);
            tauri::async_runtime::spawn(async move {
                responder.respond(media::serve_local(transcode::dir(&app), path, range).await);
            });
        })
        .register_asynchronous_uri_scheme_protocol("kstream", move |_ctx, request, responder| {
            let http = stream_http.clone();
            let method = request.method().as_str().to_owned();
            let path = request.uri().path().to_owned();
            let query = request.uri().query().unwrap_or("").to_owned();
            let range = request
                .headers()
                .get("range")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            tauri::async_runtime::spawn(async move {
                responder.respond(media::serve_stream(http, method, path, query, range).await);
            });
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            loopback::media_base,
            cast::cast_devices,
            cast::cast_start,
            cast::cast_status,
            cast::cast_control,
            cast::cast_stop,
            pip_open,
            reco,
            reco_feed,
            reco_feedback,
            match_for,
            rate_media,
            pip_close,
            search,
            trending,
            media_detail,
            media_tip,
            person_page,
            session,
            login,
            logout,
            my_lists,
            wrapped_lists,
            save_png,
            open_pictures,
            share_targets,
            share_open,
            sync_progress,
            skip_times,
            fillers::anime_fillers,
            open_folder,
            downloads_dir,
            profiles::profiles_get,
            profiles::profile_unlock,
            profiles::profile_create,
            profiles::profile_update,
            profiles::profile_delete,
            profiles::profile_switch,
            backup::backup_list,
            backup::backup_export,
            backup::backup_preview,
            backup::backup_restore,
            backup::backup_open_folder,
            backup::backup_restart,
            update::update_status,
            sources::stremio_add,
            sources::torrent_open,
            sources::torrent_progress,
            sources::torrent_stop,
            sources::repo_list,
            sources::repo_add,
            sources::repo_browse,
            sources::repo_remove,
            sources::ext_install,
            sources::ext_list,
            sources::ext_remove,
            sources::src_popular,
            sources::src_latest,
            sources::src_search,
            sources::src_detail,
            sources::src_videos,
            sources::src_pages,
            sources::src_prefs,
            sources::src_pref_set,
            sources::link_get,
            sources::link_set,
            sources::link_clear,
            sources::setting_get,
            sources::setting_set,
            sources::engine_status,
            sources::engine_setup,
            player::mpv_available,
            player::resume_get,
            player::resume_set,
            player::resume_clear,
            player::play,
            downloads::download_start,
            downloads::download_list,
            downloads::download_cancel,
            downloads::download_remove,
            downloads::download_pause,
            downloads::download_resume,
            downloads::download_retry,
            downloads::download_top,
            downloads::download_pause_all,
            downloads::download_resume_all,
            downloads::download_concurrency,
            downloads::download_set_concurrency,
            downloads::download_magnet,
            downloads::download_files,
            downloads::download_subs,
            downloads::save_screenshot,
            transcode::transcode_open,
            transcode::transcode_subs,
            transcode::transcode_stop,
            release::browse_season,
            release::browse_find,
            release::browse_recent,
            release::browse_schedule,
            release::card_info,
            release::watch_add,
            release::auto_follow,
            release::watch_remove,
            release::watch_get,
            release::watch_list,
            release::watch_check_now,
            release::notes_list,
            release::notes_seen,
            release::notes_clear,
            cinema::film_browse,
            cinema::film_detail,
            cinema::film_set,
            cinema::film_log,
            cinema::film_diary,
            cinema::film_diary_remove,
            cinema::film_shelf,
            cinema::film_stats,
            cinema::film_lists,
            cinema::film_list_items,
            cinema::film_list_create,
            cinema::film_list_edit,
            cinema::film_list_toggle,
            cinema::film_in_lists,
            cinema::film_lb_sync,
            cinema::film_lb_forget,
            cinema::film_export,
            cinema::film_export_save,
            cinema::film_import,
        ])
        .setup(move |app| {
            #[cfg(target_os = "linux")]
            {
                let base = loopback::start(app.handle().clone(), img_http, proxy_http)?;
                app.manage(loopback::MediaBase(Some(base)));
            }
            transcode::clean(app.handle());
            let dir = data_dir(app.handle());
            std::fs::create_dir_all(&dir)?;
            // a damaged database is set aside (kept as koma.db.damaged-*) and a new one is made, so the app still opens
            let (store, set_aside) = Store::open_recovering(&dir.join("koma.db"))?;
            if let Some(p) = set_aside {
                eprintln!("koma: the database was damaged and has been moved to {}", p.display());
            }
            if let Some(t) = store.load_token() {
                app.state::<AniList>().set_token(Some(t));
            }
            app.manage(store);
            let eng_dir = std::env::var_os("KOMA_ENGINE_DIR")
                .filter(|_| cfg!(debug_assertions))
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| dir.join("engine")); // per profile: removing a source or its login must not touch another's
            let eng = engine::Engine::new(eng_dir);
            let reaper = eng.clone();
            tauri::async_runtime::spawn(async move {
                reaper.reap_stale().await;
            });
            koma_engine::engine::share(eng.clone());
            app.manage(eng);
            // queued downloads from last time start again; ones that were mid-way go back in line
            downloads::recover(app.handle());
            release::start_watcher(app.handle().clone());
            // the window is made here rather than by the config, so another profile can have its own browser data
            let conf = app.config().app.windows.first().cloned().ok_or("no window configured")?;
            let mut window = tauri::WebviewWindowBuilder::from_config(app.handle(), &conf)?;
            if let Some(dir) = profiles::webview_dir(app.handle()) {
                window = window.data_directory(dir);
            }
            let window = window.build()?;
            // the taskbar and Alt+Tab use the window's own icon, so set it rather than rely on the exe's resource
            if let Some(i) = app.default_window_icon().cloned() {
                let _ = window.set_icon(i);
            }
            if cfg!(debug_assertions) {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Info)
                        .build(),
                )?;
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                cast::shutdown(app);
                app.state::<std::sync::Arc<engine::Engine>>().kill_now();
            }
        });
}

#[cfg(test)]
mod viewer_token_tests {
    use super::*;

    #[test]
    fn the_account_id_is_read_from_the_token() {
        // header.{"sub":"42"}.signature
        let v = viewer_from_token("e30.eyJzdWIiOiI0MiJ9.sig").unwrap();
        assert_eq!((v.id, v.partial), (42, true));
        assert!(viewer_from_token("not-a-token").is_none());
        assert!(viewer_from_token("a.e30.b").is_none());
    }
}
