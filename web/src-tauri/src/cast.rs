//! Playing on another screen. While casting, a small server on the local network hands out the one
//! video being watched (and nothing else) to a Chromecast, a DLNA television, or any web browser.
//! It stops when casting stops. Addresses carry a random token.
use crate::{cast_dlna, cast_v2, loopback, media};
use koma_ext::net::{self, NetPolicy};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Manager, State};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// "chromecast" or "dlna"
    pub kind: &'static str,
    #[serde(skip)]
    pub target: Target,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Chromecast(SocketAddr),
    /// The television's AVTransport control address.
    Dlna(String),
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Status {
    /// "connecting", "playing", "paused", "buffering", "ended", "error" or "waiting" (browser link)
    pub state: String,
    pub position: f64,
    pub duration: f64,
    pub error: Option<String>,
}

pub type Shared<T> = Arc<Mutex<T>>;

pub enum Control {
    Play,
    Pause,
    Seek(f64),
    Stop,
}

/// What a device needs to start playing.
pub struct Load {
    pub url: String,
    pub content_type: String,
    pub title: String,
    pub position: f64,
    pub subtitles: Option<String>,
}

#[derive(Deserialize)]
pub struct Source {
    /// "remote" (a stream address), "file" (a download) or "converted" (a file Koma is converting)
    kind: String,
    /// The stream address, or the path inside the downloads or conversion folder.
    path: String,
    #[serde(default)]
    headers: Vec<(String, String)>,
    title: String,
    #[serde(default)]
    position: f64,
    /// The chosen subtitle track as WebVTT text.
    #[serde(default)]
    subtitles: Option<String>,
}

#[derive(Serialize)]
pub struct Started {
    link: Option<String>,
    /// The link as a QR code (SVG).
    qr: Option<String>,
}

struct Session {
    server: tauri::async_runtime::JoinHandle<()>,
    control: Option<mpsc::UnboundedSender<Control>>,
    status: Shared<Status>,
}

#[derive(Default)]
pub struct Cast {
    devices: Mutex<Vec<Device>>,
    session: tokio::sync::Mutex<Option<Session>>,
    /// Goes up with every start and stop, so a slow start that has been overtaken gives up.
    generation: AtomicU64,
}

/// Most a playlist may weigh, and most addresses one cast may collect (a day-long live stream needs far fewer).
const PLAYLIST_MAX: usize = 4 * 1024 * 1024;
const REMOTES_MAX: usize = 50_000;
const ANSWER_WITHIN: Duration = Duration::from_secs(30);

/// A reply's text, refused past `max` bytes.
pub async fn text_up_to(mut r: reqwest::Response, max: usize) -> Option<String> {
    let mut body = Vec::new();
    while let Some(chunk) = r.chunk().await.ok()? {
        if body.len() + chunk.len() > max {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    Some(String::from_utf8_lossy(&body).into_owned())
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Remote {
    url: String,
    playlist: bool,
}

struct Server {
    token: String,
    http: reqwest::Client,
    /// The folder local files are served from, and the only file allowed in it (None: the whole folder,
    /// which is then a single conversion).
    local: Option<(PathBuf, Option<String>)>,
    headers: String,
    remotes: Mutex<(Vec<Remote>, HashMap<Remote, usize>)>,
    subtitles: Option<String>,
    title: String,
    position: f64,
    /// The torrent player's address for this video, which is on this PC and otherwise not allowed.
    trusted: Option<String>,
    /// Path of the video, after the token.
    video: Mutex<String>,
}

impl Server {
    /// The path that serves a stream address. The same address keeps the same path, so a live
    /// playlist that is read again doesn't pile up entries.
    fn register(&self, url: String, playlist: bool) -> String {
        let key = Remote { url, playlist };
        let mut r = self.remotes.lock().unwrap();
        let id = match r.1.get(&key) {
            Some(&id) => id,
            None if r.0.len() >= REMOTES_MAX => REMOTES_MAX,
            None => {
                let id = r.0.len();
                r.0.push(key.clone());
                r.1.insert(key.clone(), id);
                id
            }
        };
        let name = if playlist { "index.m3u8".to_owned() } else { format!("s.{}", extension(&key.url)) };
        format!("m/{id}/{name}")
    }
}

/// A short, harmless file extension from an address, so a television can guess the type.
fn extension(url: &str) -> &str {
    let path = url.split(['?', '#']).next().unwrap_or("");
    match path.rsplit_once('.') {
        Some((_, e)) if (1..=4).contains(&e.len()) && e.bytes().all(|b| b.is_ascii_alphanumeric()) => e,
        _ => "bin",
    }
}

/// Points every address in an HLS playlist back at this server.
fn rewrite_playlist(text: &str, base: &reqwest::Url, mut register: impl FnMut(String, bool) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    let mut next_is_playlist = false;
    for line in text.lines() {
        let line = line.trim_end();
        if line.starts_with('#') {
            next_is_playlist |= line.starts_with("#EXT-X-STREAM-INF");
            let nested = line.starts_with("#EXT-X-MEDIA:") || line.starts_with("#EXT-X-I-FRAME-STREAM-INF");
            match line.find("URI=\"").map(|i| i + 5).and_then(|i| line[i..].find('"').map(|j| (i, i + j))) {
                Some((a, b)) => match base.join(&line[a..b]) {
                    // keys marked skd:// and the like are not web addresses and stay as they are
                    Ok(u) if u.scheme().starts_with("http") => {
                        out.push_str(&line[..a]);
                        out.push_str("../../");
                        out.push_str(&register(u.to_string(), nested));
                        out.push_str(&line[b..]);
                    }
                    _ => out.push_str(line),
                },
                None => out.push_str(line),
            }
        } else if line.is_empty() {
        } else {
            match base.join(line) {
                Ok(u) => {
                    out.push_str("../../");
                    out.push_str(&register(u.to_string(), next_is_playlist));
                }
                Err(_) => out.push_str(line),
            }
            next_is_playlist = false;
        }
        out.push('\n');
    }
    out
}

fn with_headers(req: reqwest::RequestBuilder, headers: &str) -> reqwest::RequestBuilder {
    let Ok(serde_json::Value::Object(m)) = serde_json::from_str(headers) else { return req };
    m.into_iter()
        .filter(|(k, _)| !matches!(k.to_ascii_lowercase().as_str(), "range" | "accept-encoding" | "host" | "content-length"))
        .fold(req, |r, (k, v)| match v.as_str() {
            Some(v) => r.header(k, v),
            None => r,
        })
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn page(s: &Server) -> String {
    let video = s.video.lock().unwrap().clone();
    let track = if s.subtitles.is_some() { r#"<track default kind="subtitles" label="Subtitles" src="sub.vtt">"# } else { "" };
    format!(
        r#"<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>{title} - Koma</title>
<style>body{{margin:0;background:#000;color:#eee;font:15px system-ui;text-align:center}}video{{width:100%;max-height:85vh}}a{{color:#9bf}}</style>
<video controls autoplay playsinline src="{video}">{track}</video>
<p>{title}</p><p><a href="{video}">Open the video file</a> if it doesn't play here (VLC can open it too).</p>
<script>const v=document.querySelector('video');v.addEventListener('loadedmetadata',()=>{{v.currentTime={pos}}},{{once:true}})</script>"#,
        title = esc(&s.title),
        pos = s.position.max(0.0),
    )
}

async fn reply(sock: &mut TcpStream, ctype: &str, body: &[u8], send_body: bool) -> std::io::Result<()> {
    let len = body.len().to_string();
    sock.write_all(&loopback::head(200, &[("Content-Type", ctype), ("Content-Length", &len), ("Cache-Control", "no-store")])).await?;
    if send_body {
        sock.write_all(body).await?;
    }
    Ok(())
}

async fn serve(mut sock: TcpStream, s: Arc<Server>) -> std::io::Result<()> {
    let Ok(Some(mut req)) = tokio::time::timeout(Duration::from_secs(20), loopback::read_request(&mut sock)).await else {
        return Ok(());
    };
    let Some(rest) = req.path.strip_prefix(&format!("/{}/", s.token)).map(str::to_owned) else {
        return loopback::empty(&mut sock, 403).await;
    };
    let body = req.method != "HEAD";
    match req.method.as_str() {
        "OPTIONS" => return loopback::empty(&mut sock, 204).await,
        "GET" | "HEAD" => {}
        _ => return loopback::empty(&mut sock, 405).await,
    }
    if rest.is_empty() {
        return reply(&mut sock, "text/html; charset=utf-8", page(&s).as_bytes(), body).await;
    }
    if rest == "sub.vtt" {
        return match &s.subtitles {
            Some(v) => reply(&mut sock, "text/vtt; charset=utf-8", v.as_bytes(), body).await,
            None => loopback::empty(&mut sock, 404).await,
        };
    }
    if let Some(rel) = rest.strip_prefix("f/") {
        let Some((root, only)) = &s.local else { return loopback::empty(&mut sock, 404).await };
        let wanted = urlencoding::decode(rel).map(|c| c.into_owned()).unwrap_or_default();
        if only.as_ref().is_some_and(|o| *o != wanted) {
            return loopback::empty(&mut sock, 403).await;
        }
        req.path = format!("/{rel}");
        return loopback::send_file(&mut sock, root.clone(), &req).await;
    }
    let remote = rest
        .strip_prefix("m/")
        .and_then(|r| r.split('/').next())
        .and_then(|id| id.parse::<usize>().ok())
        .and_then(|id| s.remotes.lock().unwrap().0.get(id).cloned());
    let Some(remote) = remote else { return loopback::empty(&mut sock, 404).await };
    let trusted = s.trusted.as_deref();
    if trusted != Some(remote.url.as_str()) && net::check_url_app(&remote.url, NetPolicy::app()).is_err() {
        return loopback::empty(&mut sock, 403).await;
    }
    if remote.playlist {
        let got = with_headers(s.http.get(&remote.url), &s.headers).timeout(ANSWER_WITHIN).send().await.and_then(|r| r.error_for_status());
        let Ok(r) = got else { return loopback::empty(&mut sock, 502).await };
        let base = r.url().clone();
        let Some(text) = text_up_to(r, PLAYLIST_MAX).await else { return loopback::empty(&mut sock, 502).await };
        let text = rewrite_playlist(&text, &base, |u, p| s.register(u, p));
        return reply(&mut sock, "application/vnd.apple.mpegurl", text.as_bytes(), body).await;
    }
    req.path = format!("/{}", urlencoding::encode(&remote.url));
    req.query = format!("h={}", urlencoding::encode(&s.headers));
    loopback::send_stream(&mut sock, s.http.clone(), &req, trusted).await
}

/// Addresses on a home network (or a private network such as Tailscale).
fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let o = v.octets();
            v.is_private() || v.is_loopback() || v.is_link_local() || (o[0] == 100 && (64..128).contains(&o[1]))
        }
        IpAddr::V6(v) => v.is_loopback(),
    }
}

/// This computer's address on the network that leads to `toward`. Nothing is sent.
pub fn lan_ip(toward: Ipv4Addr) -> Option<Ipv4Addr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect((toward, 9)).ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(v) if !v.is_unspecified() => Some(v),
        _ => None,
    }
}

fn random_token() -> Result<String, String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|e| e.to_string())?;
    Ok(hex::encode(b))
}

async fn accept(listener: TcpListener, server: Arc<Server>) {
    // dropping the set (when this task is aborted) also cuts connections that are still open
    let mut open = tokio::task::JoinSet::new();
    let mut peers = HashMap::new();
    loop {
        tokio::select! {
            got = listener.accept() => match got {
                // one machine can't take every place and shut the television out
                Ok((sock, peer)) if is_local(peer.ip()) && open.len() < 96 && peers.values().filter(|&&ip| ip == peer.ip()).count() < 16 => {
                    let s = server.clone();
                    let task = open.spawn(async move { let _ = serve(sock, s).await; });
                    peers.insert(task.id(), peer.ip());
                }
                Ok(_) => {}
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            },
            Some(done) = open.join_next_with_id() => {
                let id = match done {
                    Ok((id, _)) => id,
                    Err(e) => e.id(),
                };
                peers.remove(&id);
            }
        }
    }
}

/// Where the video is and what type it is.
async fn prepare(server: &Server, source: &Source) -> Result<(String, String), String> {
    const HLS: &str = "application/vnd.apple.mpegurl";
    if source.kind != "remote" {
        let (root, only) = server.local.as_ref().ok_or("that video isn't available")?;
        let name = only.clone().unwrap_or_else(|| "master.m3u8".into());
        let file = media::inside(root, &name).filter(|f| f.is_file()).ok_or("that video file is missing")?;
        let ctype = media::kind_of(&file, &[]);
        let ctype = if ctype.starts_with("image/") { "video/mp4".to_owned() } else { ctype };
        let path: Vec<String> = name.split('/').map(|p| urlencoding::encode(p).into_owned()).collect();
        return Ok((format!("f/{}", path.join("/")), ctype));
    }
    let url = source.path.as_str();
    if server.trusted.as_deref() != Some(url) {
        net::check_url_app(url, NetPolicy::app()).map_err(|_| "Koma won't cast from that address")?;
    }
    let r = with_headers(server.http.get(url), &server.headers)
        .header("Range", "bytes=0-1023")
        .timeout(ANSWER_WITHIN)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|_| "the video server didn't answer")?;
    let said = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    let mut start = Vec::new();
    let mut body = r;
    while start.len() < 16 {
        match body.chunk().await {
            Ok(Some(c)) => start.extend_from_slice(&c),
            _ => break,
        }
    }
    let text = String::from_utf8_lossy(&start);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if text.starts_with("#EXTM3U") || said.contains("mpegurl") {
        return Ok((server.register(url.to_owned(), true), HLS.into()));
    }
    if text.starts_with("<?xml") || text.starts_with("<MPD") || said.contains("dash") {
        return Err("This stream type (DASH) can't be cast. Try another quality or source.".into());
    }
    let ctype = if said.starts_with("video/") {
        said.split(';').next().unwrap_or("video/mp4").to_owned()
    } else {
        match extension(url) {
            "mkv" => "video/x-matroska".into(),
            "webm" => "video/webm".into(),
            _ => "video/mp4".into(),
        }
    };
    Ok((server.register(url.to_owned(), false), ctype))
}

/// Looks for Chromecasts and televisions on the network for a few seconds.
#[tauri::command]
pub async fn cast_devices(cast: State<'_, Cast>) -> Result<Vec<Device>, String> {
    let (mut found, tvs) = tokio::join!(cast_v2::discover(Duration::from_secs(3)), cast_dlna::discover(Duration::from_secs(3)));
    found.extend(tvs);
    found.sort_by_key(|d| d.name.to_lowercase());
    found.dedup_by(|a, b| a.id == b.id);
    *cast.devices.lock().unwrap() = found.clone();
    Ok(found)
}

async fn end(cast: &Cast) -> f64 {
    cast.generation.fetch_add(1, Ordering::SeqCst);
    let Some(s) = cast.session.lock().await.take() else { return 0.0 };
    close(s).await
}

async fn close(s: Session) -> f64 {
    let position = s.status.lock().unwrap().position;
    if let Some(c) = s.control {
        let _ = c.send(Control::Stop);
        // the television is told to stop before the server it plays from goes away
        let _ = tokio::time::timeout(Duration::from_secs(3), c.closed()).await;
    }
    s.server.abort();
    position
}

/// Starts casting to a device found by `cast_devices`, or (without one) just serves the video for a web browser.
#[tauri::command]
pub async fn cast_start(app: AppHandle, cast: State<'_, Cast>, device: Option<String>, source: Source) -> Result<Started, String> {
    end(&cast).await;
    let mine = cast.generation.load(Ordering::SeqCst);
    let device = match device {
        Some(id) => Some(cast.devices.lock().unwrap().iter().find(|d| d.id == id).cloned().ok_or("That device is gone. Search again.")?),
        None => None,
    };
    let toward = match device.as_ref().map(|d| &d.target) {
        Some(Target::Chromecast(SocketAddr::V4(a))) => *a.ip(),
        Some(Target::Dlna(url)) => cast_dlna::host_of(url).unwrap_or(Ipv4Addr::new(192, 168, 1, 1)),
        _ => Ipv4Addr::new(8, 8, 8, 8),
    };
    let ip = match &device {
        Some(_) => lan_ip(toward),
        // for the browser link, a home network address beats the default route, which may be a VPN
        None => [Ipv4Addr::new(192, 168, 1, 1), Ipv4Addr::new(192, 168, 0, 1)]
            .into_iter()
            .filter_map(lan_ip)
            .find(|ip| ip.octets()[..2] == [192, 168])
            .or_else(|| lan_ip(toward)),
    }
    .ok_or("This PC doesn't seem to be on a network.")?;
    let local = match source.kind.as_str() {
        "file" => {
            let root = crate::downloads::root(&app, &app.state::<koma_store::Store>());
            Some((root, Some(source.path.clone())))
        }
        "converted" => {
            let folder = source.path.split('/').next().unwrap_or("");
            let dir = media::inside(&crate::transcode::dir(&app), folder).filter(|_| !folder.is_empty());
            Some((dir.ok_or("that video isn't available")?, None))
        }
        "remote" => None,
        _ => return Err("unknown video kind".into()),
    };
    let headers: serde_json::Map<String, serde_json::Value> =
        source.headers.iter().map(|(k, v)| (k.clone(), v.clone().into())).collect();
    let server = Arc::new(Server {
        token: random_token()?,
        http: reqwest::Client::builder()
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/130.0 Safari/537.36")
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(60))
            .dns_resolver(Arc::new(net::SafeResolver(NetPolicy::app())))
            .redirect(reqwest::redirect::Policy::custom(|a| {
                if a.previous().len() < 8 && net::check_url_app(a.url().as_str(), NetPolicy::app()).is_ok() { a.follow() } else { a.stop() }
            }))
            .build()
            .map_err(|e| e.to_string())?,
        local,
        headers: serde_json::Value::Object(headers).to_string(),
        remotes: Default::default(),
        subtitles: source.subtitles.clone().filter(|s| s.len() < 4 * 1024 * 1024),
        title: source.title.clone(),
        position: source.position,
        trusted: (source.kind == "remote" && app.state::<Arc<koma_engine::torrent::Torrents>>().serves(&source.path)).then(|| source.path.clone()),
        video: Default::default(),
    });
    let (video, content_type) = prepare(&server, &source).await?;
    *server.video.lock().unwrap() = video.clone();
    let listener = TcpListener::bind("0.0.0.0:0").await.map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let base = format!("http://{ip}:{port}/{}", server.token);
    let status: Shared<Status> = Arc::new(Mutex::new(Status {
        state: if device.is_some() { "connecting" } else { "waiting" }.into(),
        position: source.position,
        ..Default::default()
    }));
    let handle = tauri::async_runtime::spawn(accept(listener, server.clone()));
    let mut control = None;
    let mut started = Started { link: None, qr: None };
    match device {
        Some(d) => {
            let load = Load {
                url: format!("{base}/{video}"),
                content_type,
                title: source.title.clone(),
                position: source.position,
                subtitles: server.subtitles.as_ref().map(|_| format!("{base}/sub.vtt")),
            };
            let (tx, rx) = mpsc::unbounded_channel();
            control = Some(tx);
            let st = status.clone();
            tauri::async_runtime::spawn(async move {
                let result = match d.target {
                    Target::Chromecast(addr) => cast_v2::run(addr, load, rx, st.clone()).await,
                    Target::Dlna(url) => cast_dlna::run(url, load, rx, st.clone()).await,
                };
                if let Err(e) = result {
                    let mut s = st.lock().unwrap();
                    s.state = "error".into();
                    s.error = Some(e);
                }
            });
        }
        None => {
            let link = format!("{base}/");
            started.qr = qrcode::QrCode::new(link.as_bytes())
                .ok()
                .map(|c| c.render::<qrcode::render::svg::Color>().min_dimensions(200, 200).build());
            started.link = Some(link);
        }
    }
    let session = Session { server: handle, control, status };
    let mut held = cast.session.lock().await;
    if cast.generation.load(Ordering::SeqCst) != mine {
        drop(held);
        close(session).await;
        return Err("Casting was cancelled.".into());
    }
    *held = Some(session);
    Ok(started)
}

/// Tells the other screen to stop before the app quits.
pub fn shutdown(app: &AppHandle) {
    let cast = app.state::<Cast>();
    tauri::async_runtime::block_on(end(&cast));
}

#[tauri::command]
pub async fn cast_status(cast: State<'_, Cast>) -> Result<Option<Status>, String> {
    Ok(cast.session.lock().await.as_ref().map(|s| s.status.lock().unwrap().clone()))
}

#[tauri::command]
pub async fn cast_control(cast: State<'_, Cast>, action: String, value: Option<f64>) -> Result<(), String> {
    let c = match action.as_str() {
        "play" => Control::Play,
        "pause" => Control::Pause,
        "seek" => Control::Seek(value.unwrap_or(0.0).max(0.0)),
        _ => return Err("unknown action".into()),
    };
    let held = cast.session.lock().await;
    let tx = held.as_ref().and_then(|s| s.control.as_ref()).ok_or("nothing is being cast")?;
    tx.send(c).map_err(|_| "the device disconnected".into())
}

/// Stops casting and returns how far the device got, so this PC can carry on from there.
#[tauri::command]
pub async fn cast_stop(cast: State<'_, Cast>) -> Result<f64, String> {
    Ok(end(&cast).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playlists_point_back_at_us() {
        let base = reqwest::Url::parse("https://cdn.example/show/master.m3u8?t=1").unwrap();
        let text = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,URI=\"a/en.m3u8\"\n#EXT-X-STREAM-INF:BANDWIDTH=1\n720/index.m3u8\n#EXT-X-KEY:METHOD=AES-128,URI=\"/k.key\"\n#EXTINF:4,\nseg1.ts\n";
        let mut seen = Vec::new();
        let out = rewrite_playlist(text, &base, |u, p| {
            seen.push((u, p));
            format!("m/{}/x", seen.len() - 1)
        });
        assert_eq!(
            seen,
            vec![
                ("https://cdn.example/show/a/en.m3u8".to_string(), true),
                ("https://cdn.example/show/720/index.m3u8".to_string(), true),
                ("https://cdn.example/k.key".to_string(), false),
                ("https://cdn.example/show/seg1.ts".to_string(), false),
            ]
        );
        assert!(out.contains("URI=\"../../m/0/x\""), "{out}");
        assert!(out.contains("\n../../m/1/x\n"), "{out}");
        assert!(!out.contains("cdn.example"), "{out}");
    }

    #[test]
    fn only_home_networks_are_answered() {
        for ok in ["192.168.1.4", "10.0.0.2", "172.16.3.3", "127.0.0.1", "169.254.1.1", "100.100.1.1"] {
            assert!(is_local(ok.parse().unwrap()), "{ok}");
        }
        for no in ["8.8.8.8", "100.200.1.1", "172.32.0.1"] {
            assert!(!is_local(no.parse().unwrap()), "{no}");
        }
    }

    #[test]
    fn extensions_stay_short_and_plain() {
        assert_eq!(extension("https://a/b/seg.ts?x=.exe"), "ts");
        assert_eq!(extension("https://a.example/b/seg"), "bin");
        assert_eq!(extension("https://a/x.<script>"), "bin");
    }
}
