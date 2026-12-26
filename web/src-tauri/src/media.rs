//! Image serving for the UI: remote covers and manga pages through a disk cache (kimg),
//! and downloaded files from the downloads folder (klocal).
use koma_ext::net::{self, NetPolicy};
use std::path::{Path, PathBuf};

pub type Resp = tauri::http::Response<Vec<u8>>;

fn reply(status: u16, ctype: &str, body: Vec<u8>) -> Resp {
    tauri::http::Response::builder()
        .status(status)
        .header("Content-Type", ctype)
        .header("Access-Control-Allow-Origin", "*")
        .header("Cache-Control", "max-age=31536000")
        .body(body)
        .unwrap()
}

pub fn sniff(b: &[u8]) -> &'static str {
    if b.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if b.starts_with(b"GIF") {
        "image/gif"
    } else if b.len() > 12 && &b[8..12] == b"WEBP" {
        "image/webp"
    } else if b.len() > 12 && &b[4..12] == b"ftypavif" {
        "image/avif"
    } else {
        "image/jpeg"
    }
}

pub(crate) fn query_param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|kv| {
        kv.strip_prefix(&format!("{key}=")).map(|v| {
            urlencoding::decode(v)
                .map(|c| c.into_owned())
                .unwrap_or_default()
        })
    })
}

/// kimg://localhost/<encoded url>?h=<encoded json headers>
pub async fn serve_remote(
    dir: PathBuf,
    http: reqwest::Client,
    path: String,
    query: String,
) -> Resp {
    let url = match urlencoding::decode(path.trim_start_matches('/')) {
        Ok(u) => u.into_owned(),
        Err(_) => return reply(400, "text/plain", vec![]),
    };
    // A manga-engine image comes as an engine address (no port, no password). It's fetched by the engine module,
    // which adds the credentials and only talks to the engine's own API. Anything else must pass the app's URL check.
    let engine_img = koma_engine::engine::is_engine_url(&url);
    if !engine_img && net::check_url_app(&url, NetPolicy::app()).is_err() {
        return reply(403, "text/plain", vec![]);
    }
    let headers = query_param(&query, "h").unwrap_or_default();
    let file = dir.join(koma_store::cache_name(&format!("{url}|{headers}")));
    if let Ok(Ok(bytes)) = tauri::async_runtime::spawn_blocking({
        let f = file.clone();
        move || std::fs::read(f)
    })
    .await
    {
        return reply(200, sniff(&bytes), bytes);
    }
    let sent = if engine_img {
        koma_engine::engine::engine_image(&url).await
    } else {
        let mut req = http.get(&url);
        if let Ok(serde_json::Value::Object(m)) = serde_json::from_str(&headers) {
            for (k, v) in m {
                if let Some(v) = v.as_str() {
                    req = req.header(k, v);
                }
            }
        }
        req.send().await.map_err(|e| e.to_string())
    };
    match sent.and_then(|r| r.error_for_status().map_err(|e| e.to_string())) {
        Ok(r) => match r.bytes().await {
            Ok(b) => {
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::fs::write(&file, &b);
                reply(200, sniff(&b), b.to_vec())
            }
            Err(_) => reply(502, "text/plain", vec![]),
        },
        Err(_) => reply(502, "text/plain", vec![]),
    }
}

/// True when `rel` stays inside `root` (no `..`, no absolute paths, no drive letters).
pub fn inside(root: &Path, rel: &str) -> Option<PathBuf> {
    let p = Path::new(rel);
    if p.is_absolute()
        || p.components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    Some(root.join(p))
}

/// Largest slice of a file or stream answered in one go, so a long video is read piece by piece.
const CHUNK: u64 = 6 * 1024 * 1024;
/// Largest body the stream proxy will hold in memory for a request that isn't a range.
const MAX_BODY: u64 = 96 * 1024 * 1024;

/// Parses `bytes=start-end` (either end may be missing) into an inclusive start and optional end.
pub fn parse_range(h: &str) -> Option<(u64, Option<u64>)> {
    let spec = h.trim().strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-')?;
    if b.contains(',') {
        return None;
    }
    let start = a.trim().parse::<u64>().ok()?;
    let end = if b.trim().is_empty() {
        None
    } else {
        Some(b.trim().parse::<u64>().ok()?)
    };
    if end.is_some_and(|e| e < start) {
        return None;
    }
    Some((start, end))
}

pub(crate) fn kind_of(file: &Path, head: &[u8]) -> String {
    match file
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("mp4" | "m4v") => "video/mp4".into(),
        Some("mkv") => "video/x-matroska".into(),
        Some("webm") => "video/webm".into(),
        Some("m3u8") => "application/vnd.apple.mpegurl".into(),
        Some("ts") => "video/mp2t".into(),
        Some("vtt") => "text/vtt".into(),
        _ => sniff(head).into(),
    }
}

/// klocal://localhost/<url-encoded path relative to the downloads folder>. Honours Range so videos can seek.
pub async fn serve_local(root: PathBuf, path: String, range: Option<String>) -> Resp {
    let rel = match urlencoding::decode(path.trim_start_matches('/')) {
        Ok(r) => r.into_owned(),
        Err(_) => return reply(400, "text/plain", vec![]),
    };
    let Some(file) = inside(&root, &rel) else {
        return reply(403, "text/plain", vec![]);
    };
    let r = tauri::async_runtime::spawn_blocking(move || -> std::io::Result<Resp> {
        use std::io::{Read, Seek, SeekFrom};
        let mut f = std::fs::File::open(&file)?;
        let len = f.metadata()?.len();
        let Some(range) = range.as_deref().and_then(parse_range) else {
            let mut b = Vec::new();
            f.read_to_end(&mut b)?;
            let t = kind_of(&file, &b);
            return Ok(reply(200, &t, b));
        };
        if len == 0 || range.0 >= len {
            return Ok(tauri::http::Response::builder()
                .status(416)
                .header("Content-Range", format!("bytes */{len}"))
                .body(vec![])
                .unwrap());
        }
        let end = range
            .1
            .unwrap_or(u64::MAX)
            .min(len - 1)
            .min(range.0 + CHUNK - 1);
        f.seek(SeekFrom::Start(range.0))?;
        let mut b = vec![0u8; (end - range.0 + 1) as usize];
        f.read_exact(&mut b)?;
        let t = kind_of(&file, &b);
        Ok(tauri::http::Response::builder()
            .status(206)
            .header("Content-Type", t)
            .header("Access-Control-Allow-Origin", "*")
            .header("Accept-Ranges", "bytes")
            .header("Content-Range", format!("bytes {}-{end}/{len}", range.0))
            .body(b)
            .unwrap())
    })
    .await;
    match r {
        Ok(Ok(resp)) => resp,
        _ => reply(404, "text/plain", vec![]),
    }
}

fn cors(b: tauri::http::response::Builder) -> tauri::http::response::Builder {
    b.header("Access-Control-Allow-Origin", "*")
        .header("Access-Control-Allow-Headers", "*")
        .header("Access-Control-Allow-Methods", "GET, HEAD, OPTIONS")
        .header(
            "Access-Control-Expose-Headers",
            "Content-Range, Content-Length, Content-Type, Accept-Ranges, X-Final-Url",
        )
}

fn bare(status: u16) -> Resp {
    cors(tauri::http::Response::builder().status(status))
        .body(vec![])
        .unwrap()
}

/// Recently fetched whole responses (segments, playlists) so a retry, a seek back, or a segment the player
/// pre-loaded a moment ago comes back instantly instead of crossing a slow connection twice.
struct SegCache {
    map: std::collections::HashMap<String, (std::time::Instant, String, String, std::sync::Arc<Vec<u8>>)>,
    order: std::collections::VecDeque<String>,
    bytes: usize,
}
const CACHE_MAX: usize = 120 * 1024 * 1024;
const CACHE_ITEM_MAX: usize = 12 * 1024 * 1024;
static SEGS: std::sync::OnceLock<std::sync::Mutex<SegCache>> = std::sync::OnceLock::new();
fn segs() -> &'static std::sync::Mutex<SegCache> {
    SEGS.get_or_init(|| std::sync::Mutex::new(SegCache { map: Default::default(), order: Default::default(), bytes: 0 }))
}
fn cache_get(key: &str, playlist: bool) -> Option<(String, String, std::sync::Arc<Vec<u8>>)> {
    let c = segs().lock().ok()?;
    let (at, ctype, fin, body) = c.map.get(key)?;
    // playlists can change; media segments don't
    let ttl = if playlist { 20 } else { 1800 };
    (at.elapsed().as_secs() < ttl).then(|| (ctype.clone(), fin.clone(), body.clone()))
}
/// Largest piece the Linux media server remembers.
#[cfg(target_os = "linux")]
pub(crate) const CACHE_PIECE: u64 = CACHE_ITEM_MAX as u64;
#[cfg(target_os = "linux")]
pub(crate) fn is_cached(key: &str) -> bool {
    cache_get(key, false).is_some()
}
pub(crate) fn cache_put(key: String, ctype: String, fin: String, body: Vec<u8>) {
    if body.len() > CACHE_ITEM_MAX {
        return;
    }
    let Ok(mut c) = segs().lock() else { return };
    if let Some(old) = c.map.remove(&key) {
        c.bytes -= old.3.len();
        c.order.retain(|k| k != &key);
    }
    c.bytes += body.len();
    c.order.push_back(key.clone());
    c.map.insert(key, (std::time::Instant::now(), ctype, fin, std::sync::Arc::new(body)));
    while c.bytes > CACHE_MAX {
        let Some(k) = c.order.pop_front() else { break };
        if let Some(old) = c.map.remove(&k) {
            c.bytes -= old.3.len();
        }
    }
}

/// Where the bytes of a chunk that starts at `begin` fall inside the wanted window `start..=last`.
pub(crate) fn window_of(begin: u64, len: usize, start: u64, last: u64) -> std::ops::Range<usize> {
    let len64 = len as u64;
    let from = start.saturating_sub(begin).min(len64) as usize;
    let upto = if last < begin { 0 } else { (last - begin + 1).min(len64) as usize };
    from..upto.max(from)
}

/// The bytes `start..=end` of a response that ignored the Range header, read only as far as needed.
/// Returns the slice and the full length when the server said it.
pub(crate) async fn read_window(
    r: reqwest::Response,
    start: u64,
    end: Option<u64>,
) -> Result<(Vec<u8>, Option<u64>), reqwest::Error> {
    use futures_util::StreamExt;
    let total = r.content_length();
    let last = end.unwrap_or(u64::MAX).min(start.saturating_add(CHUNK - 1));
    let mut out = Vec::new();
    let mut pos = 0u64;
    let mut body = r.bytes_stream();
    while let Some(chunk) = body.next().await {
        let chunk = chunk?;
        out.extend_from_slice(&chunk[window_of(pos, chunk.len(), start, last)]);
        pos += chunk.len() as u64;
        if pos > last {
            break;
        }
    }
    Ok((out, total))
}

/// kstream://localhost/<encoded url>?h=<encoded json headers>
/// Fetches video, playlists, segments and subtitles for the player with the headers the source asked for
/// (a Referer, for example, which a web page can't set itself). Answers ranges in slices.
pub async fn serve_stream(
    http: reqwest::Client,
    method: String,
    path: String,
    query: String,
    range: Option<String>,
) -> Resp {
    if method == "OPTIONS" {
        return bare(204);
    }
    let url = match urlencoding::decode(path.trim_start_matches('/')) {
        Ok(u) => u.into_owned(),
        Err(_) => return bare(400),
    };
    if net::check_url_app(&url, NetPolicy::app()).is_err() {
        return bare(403);
    }
    let want = range.as_deref().and_then(parse_range);
    let ckey = format!("{url}|{}", query_param(&query, "h").unwrap_or_default());
    let is_playlist = {
        let p = url.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
        p.ends_with(".m3u8") || p.ends_with(".mpd") || p.contains("playlist")
    };
    if want.is_none() {
        if let Some((ctype, fin, body)) = cache_get(&ckey, is_playlist) {
            return cors(tauri::http::Response::builder())
                .header("Content-Type", ctype)
                .header("Accept-Ranges", "bytes")
                .header("Cache-Control", "no-store")
                .header("X-Final-Url", fin)
                .status(200)
                .body(body.to_vec())
                .unwrap();
        }
    }
    let mut req = http.get(&url);
    if let Some(serde_json::Value::Object(m)) =
        query_param(&query, "h").and_then(|h| serde_json::from_str(&h).ok())
    {
        for (k, v) in m {
            let lk = k.to_ascii_lowercase();
            // the proxy decides about ranges and encodings itself
            if matches!(
                lk.as_str(),
                "range" | "accept-encoding" | "host" | "content-length"
            ) {
                continue;
            }
            if let Some(v) = v.as_str() {
                req = req.header(k, v);
            }
        }
    }
    if let Some((start, end)) = want {
        let end = end.unwrap_or(u64::MAX).min(start.saturating_add(CHUNK - 1));
        req = req.header("Range", format!("bytes={start}-{end}"));
    }
    let r = match req.send().await {
        Ok(r) => r,
        Err(_) => return bare(502),
    };
    let status = r.status().as_u16();
    if status == 416 {
        return cors(tauri::http::Response::builder().status(416))
            .body(vec![])
            .unwrap();
    }
    if !r.status().is_success() {
        return bare(status);
    }
    let ctype = r
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_owned();
    // players resolve relative playlist entries against where a redirect ended up
    let final_url = r.url().to_string();
    let upstream_range = r
        .headers()
        .get("content-range")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    if want.is_none() && r.content_length().is_some_and(|l| l > MAX_BODY) {
        return bare(413);
    }
    if let (Some((start, end)), 200) = (want, status) {
        // the server ignored the range: read only as far as the slice goes instead of the whole file
        let Ok((slice, total)) = read_window(r, start, end).await else {
            return bare(502);
        };
        if slice.is_empty() {
            return bare(416);
        }
        let last = start + slice.len() as u64 - 1;
        let total = total.map_or("*".to_owned(), |t| t.to_string());
        return cors(tauri::http::Response::builder())
            .status(206)
            .header("Content-Type", ctype)
            .header("Accept-Ranges", "bytes")
            .header("Cache-Control", "no-store")
            .header("X-Final-Url", final_url)
            .header("Content-Range", format!("bytes {start}-{last}/{total}"))
            .body(slice)
            .unwrap();
    }
    let Ok(body) = r.bytes().await else {
        return bare(502);
    };
    let (ctype_for_cache, final_for_cache) = (ctype.clone(), final_url.clone());
    let mut out = cors(tauri::http::Response::builder())
        .header("Content-Type", ctype)
        .header("Accept-Ranges", "bytes")
        .header("Cache-Control", "no-store")
        .header("X-Final-Url", final_url);
    match (want, status, upstream_range) {
        (Some(_), 206, Some(cr)) => out = out.status(206).header("Content-Range", cr),
        _ => {
            if want.is_none() {
                cache_put(ckey, ctype_for_cache, final_for_cache, body.to_vec());
            }
            out = out.status(200)
        }
    }
    out.body(body.to_vec()).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_paths_cannot_escape() {
        let root = Path::new("C:/dl");
        assert!(inside(root, "Show/1/001.jpg").is_some());
        assert!(inside(root, "../secret.txt").is_none());
        assert!(inside(root, "a/../../b").is_none());
        // a drive letter is only special on Windows; elsewhere it is an ordinary folder name under root
        #[cfg(windows)]
        assert!(inside(root, "C:/windows/win.ini").is_none());
        assert!(inside(root, "/etc/passwd").is_none());
        #[cfg(windows)]
        assert!(inside(root, r"\\server\share").is_none());
    }

    #[test]
    fn sniffs_formats() {
        assert_eq!(sniff(&[0x89, b'P', b'N', b'G', 0]), "image/png");
        assert_eq!(sniff(&[0xff, 0xd8, 0xff]), "image/jpeg");
    }

    #[test]
    fn parses_ranges() {
        assert_eq!(parse_range("bytes=0-"), Some((0, None)));
        assert_eq!(parse_range("bytes=100-199"), Some((100, Some(199))));
        assert_eq!(parse_range("bytes=5-1"), None);
        assert_eq!(
            parse_range("bytes=-500"),
            None,
            "suffix ranges aren't used by players here"
        );
        assert_eq!(parse_range("bytes=0-1,5-6"), None);
        assert_eq!(parse_range("items=0-1"), None);
    }

    #[tokio::test]
    async fn local_files_answer_ranges() {
        let dir = std::env::temp_dir().join(format!("koma-range-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("a.mp4"),
            (0..=255u8).cycle().take(1000).collect::<Vec<u8>>(),
        )
        .unwrap();
        let r = serve_local(dir.clone(), "/a.mp4".into(), Some("bytes=10-19".into())).await;
        assert_eq!(r.status(), 206);
        assert_eq!(r.body().as_slice(), &(10..20u8).collect::<Vec<u8>>()[..]);
        assert_eq!(r.headers()["content-range"], "bytes 10-19/1000");
        let r = serve_local(dir.clone(), "/a.mp4".into(), Some("bytes=990-".into())).await;
        assert_eq!((r.status().as_u16(), r.body().len()), (206, 10));
        let r = serve_local(dir.clone(), "/a.mp4".into(), Some("bytes=5000-".into())).await;
        assert_eq!(r.status(), 416);
        let r = serve_local(dir.clone(), "/a.mp4".into(), None).await;
        assert_eq!((r.status().as_u16(), r.body().len()), (200, 1000));
        assert_eq!(r.headers()["content-type"], "video/mp4");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn window_takes_only_the_asked_bytes() {
        // a 10-byte chunk that starts at offset 0, asked for bytes 4..=6
        assert_eq!(window_of(0, 10, 4, 6), 4..7);
        // the next chunk starts at 10 and the window ends inside it
        assert_eq!(window_of(10, 10, 4, 14), 0..5);
        // a chunk entirely before the window contributes nothing
        assert_eq!(window_of(0, 10, 20, 30), 10..10);
        // a chunk entirely after the window contributes nothing
        assert_eq!(window_of(30, 10, 4, 6), 0..0);
    }

    #[test]
    fn reads_query() {
        assert_eq!(
            query_param("h=%7B%22a%22%3A1%7D&x=1", "h").as_deref(),
            Some("{\"a\":1}")
        );
        assert_eq!(query_param("x=1", "h"), None);
    }
}
