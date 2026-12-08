//! Koma, native build. No webview: the interface is Slint, the logic is the same crates the
//! web build uses. Data is cached on disk so every screen still opens with no internet.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod services;

use koma_core::{Detail, Entry, Media, MediaKind, Video};
use koma_store::{Store, cache_name};
use koma_tracker::{AniList, ListEntry};
use services::Services;
use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

slint::include_modules!();

#[derive(Default)]
struct Browse {
    kind: String,
    sources: Vec<koma_store::InstalledRow>,
    idx: usize,
    results: Vec<Entry>,
}

struct App {
    svc: Arc<Services>,
    tracker: AniList,
    http: reqwest::Client,
    img_dir: PathBuf,
    browse: Mutex<Browse>,
    /// The title page that is open: source, kind, details.
    open: Mutex<Option<(String, String, Detail)>>,
}

fn data_dir() -> PathBuf {
    // the same folder the web build uses, so the library, links and downloads carry over
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default();
    base.join("app.koma.desktop")
}

fn log(msg: &str) {
    let dir = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default().join("koma-native");
    let _ = std::fs::create_dir_all(&dir);
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("log.txt")) {
        let _ = writeln!(f, "{msg}");
    }
}

/// Cover art: from disk if cached, else downloaded once and kept. Scaled down so a screen of
/// posters stays small in memory.
async fn load_image(app: &App, url: &str, width: u32, headers: &[(String, String)]) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let file = app.img_dir.join(format!("{}-{width}.png", cache_name(url)));
    let bytes = match std::fs::read(&file) {
        Ok(b) => b,
        Err(_) => {
            let mut req = app.http.get(url);
            for (k, v) in headers {
                req = req.header(k, v);
            }
            let raw = req.send().await.ok()?.error_for_status().ok()?.bytes().await.ok()?;
            let img = image::load_from_memory(&raw).ok()?;
            let img = img.resize(width, width * 4, image::imageops::FilterType::Triangle).to_rgba8();
            let mut png = Vec::new();
            image::DynamicImage::ImageRgba8(img)
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .ok()?;
            let _ = std::fs::write(&file, &png);
            png
        }
    };
    let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    Some(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(img.as_raw(), img.width(), img.height()))
}

/// One poster to show: title, small caption, an id the click handler understands, and a cover link.
#[derive(Clone)]
struct Item {
    title: String,
    caption: String,
    id: i32,
    cover: Option<String>,
}

fn media_items(items: Vec<(Media, String)>) -> Vec<Item> {
    items.into_iter().map(|(m, c)| Item { title: m.title, caption: c, id: m.id as i32, cover: m.cover_url }).collect()
}

type Pick = fn(&MainWindow) -> ModelRc<Card>;

/// Puts cards on screen at once, then fills in the pictures as they arrive.
fn show(app: &Arc<App>, ui: &slint::Weak<MainWindow>, pick: Pick, set: fn(&MainWindow, ModelRc<Card>), items: Vec<Item>) {
    let data: Vec<(String, String, i32)> = items.iter().map(|i| (i.title.clone(), i.caption.clone(), i.id)).collect();
    let u = ui.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(w) = u.upgrade() {
            let cards: Vec<Card> = data
                .into_iter()
                .map(|(title, caption, id)| Card { title: title.into(), caption: caption.into(), image: Image::default(), has_image: false, progress: 0.0, id })
                .collect();
            set(&w, ModelRc::new(VecModel::from(cards)));
        }
    });
    for (i, item) in items.into_iter().enumerate() {
        let Some(url) = item.cover else { continue };
        let (app, ui) = (app.clone(), ui.clone());
        tokio::spawn(async move {
            let Some(buf) = load_image(&app, &url, 340, &[]).await else { return };
            let _ = slint::invoke_from_event_loop(move || {
                let Some(w) = ui.upgrade() else { return };
                let model = pick(&w);
                if let Some(mut row) = model.row_data(i) {
                    row.image = Image::from_rgba8(buf);
                    row.has_image = true;
                    model.set_row_data(i, row);
                }
            });
        });
    }
}

fn cached<T: serde::de::DeserializeOwned>(db: &Store, key: &str) -> Option<T> {
    serde_json::from_str(&db.get(key).ok()??).ok()
}

fn remember<T: serde::Serialize>(db: &Store, key: &str, v: &T) {
    if let Ok(s) = serde_json::to_string(v) {
        let _ = db.set(key, &s);
    }
}

async fn load_home(app: Arc<App>, ui: slint::Weak<MainWindow>) {
    let db = &app.svc.db;
    let mut fetched = app.tracker.trending(MediaKind::Anime).await;
    for _ in 0..3 {
        if fetched.is_ok() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        fetched = app.tracker.trending(MediaKind::Anime).await;
    }
    let (offline, trending) = match fetched {
        Ok(t) => {
            remember(db, "native:trending", &t);
            (false, t)
        }
        Err(e) => {
            log(&format!("trending failed: {e}"));
            (true, cached::<Vec<Media>>(db, "native:trending").unwrap_or_default())
        }
    };
    let name = match app.tracker.viewer().await {
        Ok(v) => {
            let _ = db.set("native:user", &v.name);
            v.name
        }
        Err(_) => db.get("native:user").ok().flatten().unwrap_or_default(),
    };
    let u = ui.clone();
    let hero = trending.first().cloned();
    let hero_title = hero.as_ref().map(|h| h.title.clone());
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(w) = u.upgrade() {
            w.set_user_name(SharedString::from(name));
            w.set_status_text(if offline { "Offline: showing what was saved last time".into() } else { "".into() });
            if let Some(t) = hero_title {
                w.set_hero_title(t.into());
            }
        }
    });
    if let Some(h) = hero
        && let Some(url) = h.cover_url
        && let Some(buf) = load_image(&app, &url, 340, &[]).await
    {
        let u = ui.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(w) = u.upgrade() {
                w.set_hero_image(Image::from_rgba8(buf));
                w.set_hero_has_image(true);
            }
        });
    }
    let rest: Vec<(Media, String)> = trending.into_iter().skip(1).map(|m| (m, "Anime".to_string())).collect();
    show(&app, &ui, |w| w.get_trending(), |w, m| w.set_trending(m), media_items(rest));
    load_lists(app, ui, "CURRENT".into(), true, MediaKind::Anime).await;
}

async fn load_lists(app: Arc<App>, ui: slint::Weak<MainWindow>, status: String, for_home: bool, kind: MediaKind) {
    let db = &app.svc.db;
    let key = if kind == MediaKind::Anime { "native:lists:anime" } else { "native:lists:manga" };
    let uid: Option<u64> = match app.tracker.viewer().await {
        Ok(v) => {
            let _ = db.set("native:uid", &v.id.to_string());
            Some(v.id)
        }
        Err(_) => db.get("native:uid").ok().flatten().and_then(|s| s.parse().ok()),
    };
    let Some(uid) = uid else { return };
    let entries: Vec<ListEntry> = match app.tracker.lists(uid, kind).await {
        Ok(l) => {
            remember(db, key, &l);
            l
        }
        Err(_) => cached(db, key).unwrap_or_default(),
    };
    let mut items: Vec<(Media, String)> = entries
        .into_iter()
        .filter(|e| e.status == status)
        .map(|e| {
            let cap = match e.total {
                Some(t) => format!("{} / {t}", e.progress),
                None => format!("Episode {}", e.progress),
            };
            (e.media, cap)
        })
        .collect();
    items.sort_by(|a, b| a.0.title.to_lowercase().cmp(&b.0.title.to_lowercase()));
    let items = media_items(items);
    if for_home {
        show(&app, &ui, |w| w.get_continue_list(), |w, m| w.set_continue_list(m), items);
    } else {
        show(&app, &ui, |w| w.get_library(), |w, m| w.set_library(m), items);
    }
}

// ---- browse ----

fn set_ui(ui: &slint::Weak<MainWindow>, f: impl FnOnce(&MainWindow) + Send + 'static) {
    let ui = ui.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(w) = ui.upgrade() {
            f(&w);
        }
    });
}

async fn browse_kind(app: Arc<App>, ui: slint::Weak<MainWindow>, kind: String) {
    let sources = app.svc.installed(&kind);
    let names: Vec<String> = sources.iter().map(|s| if s.lang == "all" || s.lang == "en" { s.name.clone() } else { format!("{} ({})", s.name, s.lang) }).collect();
    {
        let mut b = app.browse.lock().unwrap();
        b.kind = kind.clone();
        b.sources = sources;
        b.idx = 0;
        b.results.clear();
    }
    let empty = names.is_empty();
    let k = kind.clone();
    set_ui(&ui, move |w| {
        w.set_browse_kind(k.into());
        w.set_browse_sources(ModelRc::new(VecModel::from(names.into_iter().map(SharedString::from).collect::<Vec<_>>())));
        w.set_browse_source(0);
        w.set_browse_results(ModelRc::new(VecModel::from(Vec::<Card>::new())));
        w.set_browse_note(if empty { "No sources installed for this yet. Add some in Settings.".into() } else { "".into() });
    });
    if !empty {
        browse_run(app, ui, None).await;
    }
}

async fn browse_run(app: Arc<App>, ui: slint::Weak<MainWindow>, query: Option<String>) {
    let (id, name) = {
        let b = app.browse.lock().unwrap();
        match b.sources.get(b.idx) {
            Some(s) => (s.id.clone(), s.name.clone()),
            None => return,
        }
    };
    set_ui(&ui, |w| {
        w.set_browse_busy(true);
        w.set_browse_note("".into());
    });
    let res = async {
        let src = app.svc.source(&id).await?;
        match query.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
            Some(q) => src.search(q, 1).await,
            None => src.popular(1).await,
        }
        .map_err(|e| e.to_string())
    }
    .await;
    match res {
        Ok(page) => {
            let items: Vec<Item> =
                page.entries.iter().enumerate().map(|(i, e)| Item { title: e.title.clone(), caption: name.clone(), id: i as i32, cover: e.image.clone() }).collect();
            let none = items.is_empty();
            app.browse.lock().unwrap().results = page.entries;
            set_ui(&ui, move |w| {
                w.set_browse_busy(false);
                w.set_browse_note(if none { "Nothing found.".into() } else { "".into() });
            });
            show(&app, &ui, |w| w.get_browse_results(), |w, m| w.set_browse_results(m), items);
        }
        Err(e) => {
            log(&format!("browse failed: {e}"));
            set_ui(&ui, move |w| {
                w.set_browse_busy(false);
                w.set_browse_note(format!("That source didn't answer: {e}").into());
            });
        }
    }
}

async fn open_title(app: Arc<App>, ui: slint::Weak<MainWindow>, index: usize) {
    let (id, kind, entry) = {
        let b = app.browse.lock().unwrap();
        let (Some(s), Some(e)) = (b.sources.get(b.idx), b.results.get(index)) else { return };
        (s.id.clone(), b.kind.clone(), e.clone())
    };
    let (t, k) = (entry.title.clone(), kind.clone());
    set_ui(&ui, move |w| {
        w.set_detail_title(t.into());
        w.set_detail_kind(k.into());
        w.set_detail_desc("".into());
        w.set_detail_note("Loading…".into());
        w.set_detail_has_image(false);
        w.set_detail_rows(ModelRc::new(VecModel::from(Vec::<Row>::new())));
        w.set_detail_open(true);
    });
    let res = async { app.svc.source(&id).await?.detail(&entry.url).await.map_err(|e| e.to_string()) }.await;
    match res {
        Ok(d) => {
            let rows: Vec<(String, String)> = d.chapters.iter().map(|c| (c.name.clone(), c.scanlator.clone().unwrap_or_default())).collect();
            let (title, desc) = (d.title.clone().unwrap_or(entry.title.clone()), d.description.clone().unwrap_or_default());
            let note = if rows.is_empty() { "No episodes or chapters were listed.".to_string() } else { format!("{} listed", rows.len()) };
            let image = d.image.clone().or(entry.image);
            *app.open.lock().unwrap() = Some((id, kind, d));
            set_ui(&ui, move |w| {
                w.set_detail_title(title.into());
                w.set_detail_desc(desc.into());
                w.set_detail_note(note.into());
                w.set_detail_rows(ModelRc::new(VecModel::from(
                    rows.into_iter().map(|(name, sub)| Row { name: name.into(), sub: sub.into() }).collect::<Vec<_>>(),
                )));
            });
            if let Some(url) = image
                && let Some(buf) = load_image(&app, &url, 360, &[]).await
            {
                set_ui(&ui, move |w| {
                    w.set_detail_image(Image::from_rgba8(buf));
                    w.set_detail_has_image(true);
                });
            }
        }
        Err(e) => {
            log(&format!("detail failed: {e}"));
            set_ui(&ui, move |w| w.set_detail_note(format!("Couldn't open it: {e}").into()));
        }
    }
}

fn best(videos: Vec<Video>) -> Option<Video> {
    videos
        .iter()
        .find(|v| v.preferred && !v.url.starts_with("magnet:"))
        .or_else(|| videos.iter().find(|v| !v.url.starts_with("magnet:")))
        .or(videos.first())
        .cloned()
}

async fn open_chapter(app: Arc<App>, ui: slint::Weak<MainWindow>, index: usize) {
    let Some((id, kind, detail)) = app.open.lock().unwrap().clone() else { return };
    let Some(ch) = detail.chapters.get(index).cloned() else { return };
    let title = detail.title.clone().unwrap_or_default();
    if kind == "anime" {
        set_ui(&ui, |w| w.set_detail_note("Finding a stream…".into()));
        let res = async {
            let videos = app.svc.source(&id).await?.videos(&ch.url).await.map_err(|e| e.to_string())?;
            let v = best(videos).ok_or("the source returned no streams")?;
            app.svc.play(v, &format!("{title} - {}", ch.name)).await
        }
        .await;
        set_ui(&ui, move |w| {
            w.set_detail_note(match res {
                Ok(()) => "Playing in mpv".into(),
                Err(e) => format!("Couldn't play it: {e}").into(),
            })
        });
    } else {
        set_ui(&ui, |w| {
            w.set_reader_pages(ModelRc::new(VecModel::from(Vec::<Page>::new())));
            w.set_reader_note("Loading pages…".into());
            w.set_reader_open(true);
        });
        let pages = async { app.svc.source(&id).await?.pages(&ch.url).await.map_err(|e| e.to_string()) }.await;
        let pages = match pages {
            Ok(p) if !p.is_empty() => p,
            Ok(_) => {
                set_ui(&ui, |w| w.set_reader_note("The source returned no pages.".into()));
                return;
            }
            Err(e) => {
                set_ui(&ui, move |w| w.set_reader_note(format!("Couldn't load pages: {e}").into()));
                return;
            }
        };
        let n = pages.len();
        set_ui(&ui, move |w| {
            w.set_reader_pages(ModelRc::new(VecModel::from(vec![Page { image: Image::default(), ready: false, ratio: 1.45 }; n])));
        });
        for (i, p) in pages.into_iter().enumerate() {
            let buf = load_image(&app, &p.url, 900, &p.headers).await;
            let last = i + 1 == n;
            set_ui(&ui, move |w| {
                if !w.get_reader_open() {
                    return;
                }
                if let Some(b) = buf {
                    let ratio = b.height() as f32 / b.width().max(1) as f32;
                    let m = w.get_reader_pages();
                    m.set_row_data(i, Page { image: Image::from_rgba8(b), ready: true, ratio });
                }
                if last {
                    w.set_reader_note("End of chapter".into());
                }
            });
        }
    }
}

fn main() -> Result<(), slint::PlatformError> {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(3).enable_all().build().expect("runtime");
    let dir = data_dir();
    let img_dir = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default().join("koma-native").join("img");
    let _ = std::fs::create_dir_all(&img_dir);
    let db = Store::open(&dir.join("koma.db")).expect("open koma.db");
    let tracker = AniList::new();
    tracker.set_token(db.get("token").ok().flatten());
    let _guard = rt.enter();
    let app = Arc::new(App {
        svc: Services::new(db, dir),
        tracker,
        http: reqwest::Client::builder().timeout(std::time::Duration::from_secs(20)).build().expect("http"),
        img_dir,
        browse: Mutex::default(),
        open: Mutex::default(),
    });

    let ui = MainWindow::new()?;
    let weak = ui.as_weak();

    let (a, w) = (app.clone(), weak.clone());
    ui.on_library_status(move |s| {
        let (a, w) = (a.clone(), w.clone());
        let s = s.to_string();
        let mut kind = MediaKind::Anime;
        if let Some(win) = w.upgrade() {
            win.set_lib_status(s.clone().into());
            if win.get_lib_kind() == "manga" {
                kind = MediaKind::Manga;
            }
        }
        tokio::spawn(async move { load_lists(a, w, s, false, kind).await });
    });
    let (a, w) = (app.clone(), weak.clone());
    ui.on_library_kind(move |k| {
        let (a, w) = (a.clone(), w.clone());
        let mut status = String::from("CURRENT");
        if let Some(win) = w.upgrade() {
            win.set_lib_kind(k.clone());
            win.set_library(ModelRc::new(VecModel::from(Vec::<Card>::new())));
            status = win.get_lib_status().to_string();
        }
        let kind = if k == "manga" { MediaKind::Manga } else { MediaKind::Anime };
        tokio::spawn(async move { load_lists(a, w, status, false, kind).await });
    });
    let (a, w) = (app.clone(), weak.clone());
    ui.on_navigate(move |p| {
        let (a, w) = (a.clone(), w.clone());
        match p {
            1 => {
                tokio::spawn(async move { load_lists(a, w, "CURRENT".into(), false, MediaKind::Anime).await });
            }
            2 => {
                tokio::spawn(async move { browse_kind(a, w, "anime".into()).await });
            }
            _ => {}
        }
    });
    let (a, w) = (app.clone(), weak.clone());
    ui.on_browse_set_kind(move |k| {
        let (a, w) = (a.clone(), w.clone());
        let k = k.to_string();
        tokio::spawn(async move { browse_kind(a, w, k).await });
    });
    let (a, w) = (app.clone(), weak.clone());
    ui.on_browse_pick(move |i| {
        a.browse.lock().unwrap().idx = i.max(0) as usize;
        let (a, w) = (a.clone(), w.clone());
        tokio::spawn(async move { browse_run(a, w, None).await });
    });
    let (a, w) = (app.clone(), weak.clone());
    ui.on_browse_search(move |q| {
        let (a, w) = (a.clone(), w.clone());
        let q = q.to_string();
        tokio::spawn(async move { browse_run(a, w, Some(q)).await });
    });
    let (a, w) = (app.clone(), weak.clone());
    ui.on_browse_open(move |i| {
        let (a, w) = (a.clone(), w.clone());
        tokio::spawn(async move { open_title(a, w, i.max(0) as usize).await });
    });
    let w = weak.clone();
    ui.on_detail_close(move || {
        if let Some(win) = w.upgrade() {
            win.set_detail_open(false);
        }
    });
    let (a, w) = (app.clone(), weak.clone());
    ui.on_detail_chapter(move |i| {
        let (a, w) = (a.clone(), w.clone());
        tokio::spawn(async move { open_chapter(a, w, i.max(0) as usize).await });
    });
    let w = weak.clone();
    ui.on_reader_close(move || {
        if let Some(win) = w.upgrade() {
            win.set_reader_open(false);
            win.set_reader_pages(ModelRc::new(VecModel::from(Vec::<Page>::new())));
        }
    });
    ui.on_open(|_| {});

    // clear out an engine left running by a force-closed session
    let reaper = app.svc.engine.clone();
    tokio::spawn(async move {
        reaper.reap_stale().await;
    });
    tokio::spawn(load_home(app.clone(), weak.clone()));
    ui.run()
}
