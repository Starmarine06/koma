//! A small HTTP server for video. Casting uses the helpers on every system; the server started here is
//! Linux only: WebKitGTK plays media through GStreamer, which can't read the app's custom protocols,
//! so the same four routes (kimg, klocal, ktrans, kstream) are served over HTTP on 127.0.0.1.
//! A random token in every address keeps other programs and web pages out.
use crate::media::{self, Resp};
use futures_util::StreamExt;
use koma_ext::net::{self, NetPolicy};
#[cfg(target_os = "linux")]
use koma_store::Store;
#[cfg(target_os = "linux")]
use std::io::Read;
use std::io::SeekFrom;
#[cfg(target_os = "linux")]
use tauri::AppHandle;
#[cfg(target_os = "linux")]
use tauri::Manager;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
#[cfg(target_os = "linux")]
use tokio::net::TcpListener;
use tokio::net::TcpStream;

#[cfg(target_os = "linux")]
#[derive(Default)]
pub struct MediaBase(pub Option<String>);

/// Where the UI should load media from. None means the custom protocols work (Windows).
#[cfg(target_os = "linux")]
#[tauri::command]
pub fn media_base(base: tauri::State<'_, MediaBase>) -> Option<String> {
    base.0.clone()
}

/// Only Linux needs a local media server; elsewhere the custom protocols do the job.
#[cfg(not(target_os = "linux"))]
#[tauri::command]
pub fn media_base() -> Option<String> {
    None
}

#[cfg(target_os = "linux")]
#[derive(Clone)]
struct Ctx {
    app: AppHandle,
    http: reqwest::Client,
    stream_http: reqwest::Client,
    token: String,
}

#[cfg(target_os = "linux")]
fn token() -> std::io::Result<String> {
    let mut b = [0u8; 24];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(hex::encode(b))
}

/// Starts the server and returns the address every media URL begins with.
#[cfg(target_os = "linux")]
pub fn start(app: AppHandle, http: reqwest::Client, stream_http: reqwest::Client) -> std::io::Result<String> {
    let std = std::net::TcpListener::bind("127.0.0.1:0")?;
    std.set_nonblocking(true)?;
    let port = std.local_addr()?.port();
    let ctx = Ctx { app, http, stream_http, token: token()? };
    let base = format!("http://127.0.0.1:{port}/{}", ctx.token);
    tauri::async_runtime::spawn(async move {
        let Ok(listener) = TcpListener::from_std(std) else { return };
        loop {
            match listener.accept().await {
                Ok((sock, _)) => {
                    let ctx = ctx.clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = serve(sock, ctx).await;
                    });
                }
                Err(_) => tokio::time::sleep(std::time::Duration::from_millis(100)).await,
            }
        }
    });
    Ok(base)
}

pub(crate) struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    pub range: Option<String>,
}

pub(crate) async fn read_request(sock: &mut TcpStream) -> Option<Request> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = sock.read(&mut chunk).await.ok()?;
        if n == 0 || buf.len() > 64 * 1024 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    parse_request(&String::from_utf8_lossy(&buf))
}

fn parse_request(text: &str) -> Option<Request> {
    let mut lines = text.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = first.next()?.to_owned();
    let target = first.next()?;
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let range = lines
        .take_while(|l| !l.is_empty())
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.eq_ignore_ascii_case("range"))
        .map(|(_, v)| v.trim().to_owned());
    Some(Request { method, path: path.to_owned(), query: query.to_owned(), range })
}

pub(crate) fn head(status: u16, headers: &[(&str, &str)]) -> Vec<u8> {
    let mut s = format!("HTTP/1.1 {status} OK\r\nConnection: close\r\n");
    s.push_str("Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: *\r\n");
    s.push_str("Access-Control-Allow-Methods: GET, HEAD, OPTIONS\r\n");
    s.push_str("Access-Control-Expose-Headers: Content-Range, Content-Length, Content-Type, Accept-Ranges, X-Final-Url\r\n");
    for (k, v) in headers {
        if !v.contains(['\r', '\n']) {
            s.push_str(&format!("{k}: {v}\r\n"));
        }
    }
    s.push_str("\r\n");
    s.into_bytes()
}

async fn send(sock: &mut TcpStream, r: Resp, body: bool) -> std::io::Result<()> {
    let status = r.status().as_u16();
    let len = r.body().len().to_string();
    let mut headers: Vec<(&str, &str)> = r
        .headers()
        .iter()
        .filter(|(k, _)| !k.as_str().starts_with("access-control") && k.as_str() != "content-length")
        .filter_map(|(k, v)| Some((k.as_str(), v.to_str().ok()?)))
        .collect();
    headers.push(("Content-Length", &len));
    sock.write_all(&head(status, &headers)).await?;
    if body {
        sock.write_all(r.body()).await?;
    }
    Ok(())
}

pub(crate) async fn empty(sock: &mut TcpStream, status: u16) -> std::io::Result<()> {
    sock.write_all(&head(status, &[("Content-Length", "0")])).await
}

/// A file from disk, sent in full or as the asked range. Unlike the protocol handler it never
/// cuts a range short, because GStreamer treats the end of a response as the end of the file.
pub(crate) async fn send_file(sock: &mut TcpStream, root: std::path::PathBuf, req: &Request) -> std::io::Result<()> {
    let rel = urlencoding::decode(req.path.trim_start_matches('/')).map(|c| c.into_owned()).unwrap_or_default();
    let Some(path) = media::inside(&root, &rel) else { return empty(sock, 403).await };
    let Ok(mut f) = tokio::fs::File::open(&path).await else { return empty(sock, 404).await };
    let meta = f.metadata().await?;
    if !meta.is_file() {
        return empty(sock, 404).await;
    }
    let len = meta.len();
    let mut start_bytes = [0u8; 16];
    let got = f.read(&mut start_bytes).await?;
    let ctype = media::kind_of(&path, &start_bytes[..got]);
    let range = req.range.as_deref().and_then(media::parse_range);
    let (status, start, end) = match range {
        Some((s, _)) if s >= len => {
            let cr = format!("bytes */{len}");
            return sock.write_all(&head(416, &[("Content-Range", &cr), ("Content-Length", "0")])).await;
        }
        Some((s, e)) => (206, s, e.unwrap_or(u64::MAX).min(len - 1)),
        None => (200, 0, len.saturating_sub(1)),
    };
    let count = if len == 0 { 0 } else { end - start + 1 };
    let count_s = count.to_string();
    let cr = format!("bytes {start}-{end}/{len}");
    let mut headers = vec![("Content-Type", ctype.as_str()), ("Accept-Ranges", "bytes"), ("Content-Length", count_s.as_str())];
    if status == 206 {
        headers.push(("Content-Range", &cr));
    }
    sock.write_all(&head(status, &headers)).await?;
    if req.method != "HEAD" {
        f.seek(SeekFrom::Start(start)).await?;
        tokio::io::copy(&mut f.take(count), sock).await?;
    }
    Ok(())
}

fn is_playlist(url: &str) -> bool {
    let p = url.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
    p.ends_with(".m3u8") || p.ends_with(".mpd") || p.contains("playlist")
}

/// A remote stream. Playlists and small pieces share the protocol handler's cache; anything
/// big (a direct video file) is passed through as it arrives.
///
/// `trusted` is one address that is allowed although it is on this PC (the torrent player's).
pub(crate) async fn send_stream(sock: &mut TcpStream, http: reqwest::Client, req: &Request, trusted: Option<&str>) -> std::io::Result<()> {
    let Ok(url) = urlencoding::decode(req.path.trim_start_matches('/')).map(|c| c.into_owned()) else {
        return empty(sock, 400).await;
    };
    if trusted != Some(url.as_str()) && net::check_url_app(&url, NetPolicy::app()).is_err() {
        return empty(sock, 403).await;
    }
    let headers = media::query_param(&req.query, "h");
    let key = format!("{url}|{}", headers.as_deref().unwrap_or_default());
    let whole = req.range.is_none();
    if is_playlist(&url) || (whole && media::is_cached(&key)) {
        let r = media::serve_stream(http, req.method.clone(), req.path.clone(), req.query.clone(), req.range.clone()).await;
        return send(sock, r, req.method != "HEAD").await;
    }
    let mut out = http.get(&url).timeout(std::time::Duration::from_secs(6 * 60 * 60));
    if let Some(serde_json::Value::Object(m)) = headers.and_then(|h| serde_json::from_str(&h).ok()) {
        for (k, v) in m {
            let lk = k.to_ascii_lowercase();
            if matches!(lk.as_str(), "range" | "accept-encoding" | "host" | "content-length") {
                continue;
            }
            if let Some(v) = v.as_str() {
                out = out.header(k, v);
            }
        }
    }
    if let Some(r) = &req.range {
        out = out.header("Range", r);
    }
    let Ok(r) = out.send().await else { return empty(sock, 502).await };
    let status = r.status().as_u16();
    if !r.status().is_success() {
        return empty(sock, status).await;
    }
    let text = |name: &str| r.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let ctype = text("content-type").unwrap_or_else(|| "application/octet-stream".into());
    let content_range = text("content-range");
    let final_url = r.url().to_string();
    let length = r.content_length();
    if let (Some((start, end)), 200) = (req.range.as_deref().and_then(media::parse_range), status) {
        // the server ignored the range: answer with just the part that was asked for
        let Ok((slice, total)) = media::read_window(r, start, end).await else {
            return empty(sock, 502).await;
        };
        if slice.is_empty() {
            return empty(sock, 416).await;
        }
        let last = start + slice.len() as u64 - 1;
        let total = total.map_or("*".to_owned(), |t| t.to_string());
        let cr = format!("bytes {start}-{last}/{total}");
        let len_s = slice.len().to_string();
        let h = [
            ("Content-Type", ctype.as_str()),
            ("Accept-Ranges", "bytes"),
            ("Cache-Control", "no-store"),
            ("X-Final-Url", final_url.as_str()),
            ("Content-Range", cr.as_str()),
            ("Content-Length", len_s.as_str()),
        ];
        sock.write_all(&head(206, &h)).await?;
        if req.method != "HEAD" {
            sock.write_all(&slice).await?;
        }
        return Ok(());
    }
    let length_s = length.map(|l| l.to_string());
    let mut h = vec![("Content-Type", ctype.as_str()), ("Accept-Ranges", "bytes"), ("Cache-Control", "no-store"), ("X-Final-Url", final_url.as_str())];
    if let Some(l) = &length_s {
        h.push(("Content-Length", l));
    }
    if let Some(c) = &content_range {
        h.push(("Content-Range", c));
    }
    sock.write_all(&head(status, &h)).await?;
    if req.method == "HEAD" {
        return Ok(());
    }
    // small whole pieces are remembered so a prefetched segment is instant when the player asks
    let keep = whole && status == 200 && length.is_some_and(|l| l <= media::CACHE_PIECE);
    let mut kept = Vec::new();
    let mut body = r.bytes_stream();
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(std::io::Error::other)?;
        if keep {
            kept.extend_from_slice(&chunk);
        }
        sock.write_all(&chunk).await?;
    }
    if keep && length == Some(kept.len() as u64) {
        media::cache_put(key, ctype, final_url, kept);
    }
    Ok(())
}

#[cfg(target_os = "linux")]
async fn serve(mut sock: TcpStream, ctx: Ctx) -> std::io::Result<()> {
    let Some(mut req) = read_request(&mut sock).await else { return Ok(()) };
    let Some(rest) = req.path.strip_prefix(&format!("/{}/", ctx.token)) else {
        return empty(&mut sock, 403).await;
    };
    let Some((route, tail)) = rest.split_once('/') else { return empty(&mut sock, 404).await };
    let (route, tail) = (route.to_owned(), format!("/{tail}"));
    req.path = tail;
    if req.method == "OPTIONS" {
        return empty(&mut sock, 204).await;
    }
    match route.as_str() {
        "kstream" => send_stream(&mut sock, ctx.stream_http, &req, None).await,
        "klocal" => {
            let root = crate::downloads::root(&ctx.app, &ctx.app.state::<Store>());
            send_file(&mut sock, root, &req).await
        }
        "ktrans" => {
            // the converted playlist is read whole; its path keeps the folder slashes encoded
            send_file(&mut sock, crate::transcode::dir(&ctx.app), &req).await
        }
        "kimg" => {
            let dir = ctx.app.path().app_cache_dir().unwrap_or_default().join("img");
            let r = media::serve_remote(dir, ctx.http, req.path.clone(), req.query.clone()).await;
            send(&mut sock, r, req.method != "HEAD").await
        }
        _ => empty(&mut sock, 404).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_range_and_query() {
        let r = parse_request("GET /t/kstream/a%2Fb?h=1 HTTP/1.1\r\nHost: x\r\nrange: bytes=5-\r\n\r\n").unwrap();
        assert_eq!((r.method.as_str(), r.path.as_str(), r.query.as_str()), ("GET", "/t/kstream/a%2Fb", "h=1"));
        assert_eq!(r.range.as_deref(), Some("bytes=5-"));
    }

    #[test]
    fn header_values_cannot_inject_lines() {
        let h = String::from_utf8(head(200, &[("X-Final-Url", "a\r\nSet-Cookie: x")])).unwrap();
        assert!(!h.contains("Set-Cookie"));
    }
}
