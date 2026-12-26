//! Streams a torrent to the player. A magnet link is added to a private session, and the chosen
//! file is served on a loopback port with range support, so the player can start and seek while
//! the pieces are still arriving. Only one title is kept at a time; the previous one is removed.
use librqbit::{AddTorrent, AddTorrentOptions, ManagedTorrent, Session};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::OnceCell;

type Handle = Arc<ManagedTorrent>;

#[derive(Default)]
pub struct Torrents {
    session: OnceCell<Arc<Session>>,
    port: OnceCell<u16>,
    active: Mutex<HashMap<String, Handle>>,
    current: Mutex<Option<usize>>,
}

const VIDEO: &[&str] = &["mkv", "mp4", "m4v", "webm", "avi", "mov", "ts", "m2ts"];

fn ext(name: &str) -> String {
    name.rsplit('.').next().unwrap_or("").to_lowercase()
}

fn mime(name: &str) -> &'static str {
    match ext(name).as_str() {
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "mov" => "video/quicktime",
        _ => "application/octet-stream",
    }
}

/// On Linux /tmp is often held in memory and shared between users, so videos go to the user's cache folder.
fn torrent_dir() -> std::path::PathBuf {
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".cache")))
        .filter(|_| cfg!(target_os = "linux"));
    cache.unwrap_or_else(std::env::temp_dir).join("koma-torrents")
}

impl Torrents {
    async fn session(&self) -> Result<&Arc<Session>, String> {
        self.session
            .get_or_try_init(|| async {
                let dir = torrent_dir();
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                Session::new(dir).await.map_err(|e| e.to_string())
            })
            .await
    }

    async fn port(self: &Arc<Self>) -> Result<u16, String> {
        let me = self.clone();
        self.port
            .get_or_try_init(|| async move {
                let l = TcpListener::bind("127.0.0.1:0")
                    .await
                    .map_err(|e| e.to_string())?;
                let port = l.local_addr().map_err(|e| e.to_string())?.port();
                tokio::spawn(async move {
                    while let Ok((sock, _)) = l.accept().await {
                        let me = me.clone();
                        tokio::spawn(async move {
                            let _ = me.serve(sock).await;
                        });
                    }
                });
                Ok::<u16, String>(port)
            })
            .await
            .copied()
    }

    /// Whether an address belongs to the server that plays torrents.
    pub fn serves(&self, url: &str) -> bool {
        self.port.get().is_some_and(|p| url.starts_with(&format!("http://127.0.0.1:{p}/")))
    }

    /// Adds the magnet, waits for its file list, and returns a local URL for the file to play.
    /// Only magnet links are accepted: a plain http URL would make the torrent engine fetch arbitrary addresses.
    /// `url` is a magnet link, optionally ending in `#idx=N` to name the file.
    pub async fn open(self: &Arc<Self>, url: &str) -> Result<String, String> {
        let (magnet, idx) = match url.split_once("#idx=") {
            Some((m, i)) => (m, i.parse::<usize>().ok()),
            None => (url, None),
        };
        if !magnet_ok(magnet) {
            return Err("that isn't a torrent (magnet) link".into());
        }
        let session = self.session().await?.clone();
        // one title at a time
        let old: Vec<Handle> = self.active.lock().unwrap().drain().map(|x| x.1).collect();
        for h in old {
            let _ = session
                .delete(librqbit::api::TorrentIdOrHash::Hash(h.info_hash()), true)
                .await;
        }
        let added = tokio::time::timeout(
            std::time::Duration::from_secs(90),
            session.add_torrent(
                AddTorrent::from_url(magnet.to_owned()),
                Some(AddTorrentOptions {
                    overwrite: true,
                    ..Default::default()
                }),
            ),
        )
        .await
        .map_err(|_| "couldn't find peers for that torrent in time. Try another stream".to_string())?
        .map_err(|e| e.to_string())?;
        let handle = added.into_handle().ok_or("torrent didn't start")?;
        let files: Vec<(usize, String, u64)> = handle
            .with_metadata(|m| {
                m.file_infos
                    .iter()
                    .enumerate()
                    .map(|(i, f)| (i, f.relative_filename.to_string_lossy().into_owned(), f.len))
                    .collect()
            })
            .map_err(|e| e.to_string())?;
        let pick = idx
            .and_then(|i| files.iter().find(|f| f.0 == i))
            .or_else(|| {
                files
                    .iter()
                    .filter(|f| VIDEO.contains(&ext(&f.1).as_str()))
                    .max_by_key(|f| f.2)
            })
            .ok_or("that torrent has no video file")?;
        let hash = handle.info_hash().as_string();
        *self.current.lock().unwrap() = Some(pick.0);
        self.active.lock().unwrap().insert(hash.clone(), handle);
        let port = self.port().await?;
        let name = pick.1.rsplit(['/', '\\']).next().unwrap_or("video");
        Ok(format!(
            "http://127.0.0.1:{port}/{hash}/{}/{}",
            pick.0,
            urlencoding::encode(name)
        ))
    }

    async fn serve(&self, sock: TcpStream) -> Result<(), String> {
        let (rd, mut wr) = sock.into_split();
        let mut rd = BufReader::new(rd);
        let mut head = String::new();
        let mut range: Option<(u64, Option<u64>)> = None;
        let mut first = String::new();
        loop {
            let mut line = String::new();
            let n = tokio::io::AsyncBufReadExt::read_line(&mut rd, &mut line)
                .await
                .map_err(|e| e.to_string())?;
            if n == 0 || line == "\r\n" || line == "\n" {
                break;
            }
            if first.is_empty() {
                first = line.clone();
            }
            head.push_str(&line);
            let l = line.to_lowercase();
            if let Some(r) = l.trim().strip_prefix("range: bytes=") {
                let (a, b) = r.split_once('-').unwrap_or((r, ""));
                range = a.parse().ok().map(|a| (a, b.parse().ok()));
            }
        }
        let path = first.split_whitespace().nth(1).unwrap_or("/");
        let mut parts = path.trim_start_matches('/').split('/');
        let (hash, file) = (parts.next().unwrap_or(""), parts.next().and_then(|x| x.parse::<usize>().ok()));
        let name = parts.next().map(|n| urlencoding::decode(n).map(|c| c.into_owned()).unwrap_or_default()).unwrap_or_default();
        let handle = self.active.lock().unwrap().get(hash).cloned();
        let (Some(handle), Some(file)) = (handle, file) else {
            let _ = wr.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await;
            return Ok(());
        };
        let mut stream = handle.stream(file).await.map_err(|e| e.to_string())?;
        let total = stream.len();
        let (start, end) = match range {
            Some((a, b)) => (a.min(total.saturating_sub(1)), b.unwrap_or(total - 1).min(total - 1)),
            None => (0, total.saturating_sub(1)),
        };
        let len = end + 1 - start;
        let status = if range.is_some() { "206 Partial Content" } else { "200 OK" };
        let mut resp = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {}\r\nAccept-Ranges: bytes\r\nContent-Length: {len}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n",
            mime(&name)
        );
        if range.is_some() {
            resp.push_str(&format!("Content-Range: bytes {start}-{end}/{total}\r\n"));
        }
        resp.push_str("\r\n");
        wr.write_all(resp.as_bytes()).await.map_err(|e| e.to_string())?;
        stream
            .seek(std::io::SeekFrom::Start(start))
            .await
            .map_err(|e| e.to_string())?;
        let mut left = len;
        let mut buf = vec![0u8; 256 * 1024];
        while left > 0 {
            let want = buf.len().min(left as usize);
            let n = stream.read(&mut buf[..want]).await.map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            if wr.write_all(&buf[..n]).await.is_err() {
                break; // the player closed the connection (a seek)
            }
            left -= n as u64;
        }
        Ok(())
    }

    /// Progress of what's being streamed: (downloaded bytes, total bytes, peers, download speed in bytes/s).
    pub fn progress(&self) -> Option<(u64, u64, usize, f64)> {
        let h = self.active.lock().unwrap().values().next().cloned()?;
        let st = h.stats();
        let live = st.live.as_ref();
        Some((
            st.progress_bytes,
            st.total_bytes,
            live.map(|l| l.snapshot.peer_stats.live as usize).unwrap_or(0),
            live.map(|l| l.download_speed.mbps * 125_000.0).unwrap_or(0.0),
        ))
    }

    pub async fn stop(&self) {
        let Some(session) = self.session.get() else { return };
        let old: Vec<Handle> = self.active.lock().unwrap().drain().map(|x| x.1).collect();
        for h in old {
            let _ = session
                .delete(librqbit::api::TorrentIdOrHash::Hash(h.info_hash()), true)
                .await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "network"]
    async fn streams_open_torrent() {
        let t = Arc::new(Torrents::default());
        let m = "magnet:?xt=urn:btih:dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c&tr=udp%3A%2F%2Ftracker.opentrackr.org%3A1337%2Fannounce&tr=udp%3A%2F%2Fopen.tracker.cl%3A1337%2Fannounce";
        let url = t.open(m).await.unwrap();
        println!("url {url}");
        let r = reqwest::Client::new().get(&url).header("Range", "bytes=0-1048575").send().await.unwrap();
        println!("status {} len {:?}", r.status(), r.headers().get("content-range"));
        let b = r.bytes().await.unwrap();
        println!("got {} bytes, head {:?}", b.len(), &b[..8]);
        assert_eq!(b.len(), 1048576);
        println!("progress {:?}", t.progress());
        t.stop().await;
    }
}

/// A magnet link with a BitTorrent info hash: the only kind of torrent source the app accepts.
pub fn magnet_ok(m: &str) -> bool {
    let Some(query) = m.strip_prefix("magnet:?") else { return false };
    query.split('&').any(|kv| {
        kv.strip_prefix("xt=urn:btih:")
            .is_some_and(|h| (h.len() == 40 && h.bytes().all(|b| b.is_ascii_hexdigit())) || (h.len() == 32 && h.bytes().all(|b| b.is_ascii_alphanumeric())))
    })
}

#[cfg(test)]
mod magnet_tests {
    use super::magnet_ok;

    #[test]
    fn only_magnets_with_an_info_hash_pass() {
        let hex = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=x";
        assert!(magnet_ok(hex));
        assert!(magnet_ok("magnet:?dn=x&xt=urn:btih:0123456789abcdef0123456789abcdef01234567"));
        assert!(!magnet_ok("http://127.0.0.1:8080/secret"));
        assert!(!magnet_ok("file:///C:/Windows/win.ini"));
        assert!(!magnet_ok("magnet:?xt=urn:btih:xyz"));
        assert!(!magnet_ok("magnet:?xt=urn:sha1:0123456789abcdef0123456789abcdef01234567"));
    }
}
