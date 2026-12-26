//! Playback through mpv. Koma starts mpv with an IPC pipe, listens for position updates,
//! stores the resume point and reports when the episode is (nearly) finished.
use koma_core::Video;
use koma_store::Store;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};

#[derive(Default)]
pub struct Player {
    child: Mutex<Option<u32>>,
    seq: Mutex<u32>,
}

#[derive(Deserialize, Clone)]
pub struct PlayRequest {
    pub video: Video,
    pub title: String,
    pub media_id: u64,
    /// Identifies the episode for resume points (the source's episode URL).
    pub key: String,
    pub number: u32,
    /// Skip segments in seconds, if known: [(start, end), ...].
    #[serde(default)]
    pub skips: Vec<(f64, f64)>,
    #[serde(default)]
    pub auto_skip: bool,
}

#[derive(Serialize, Clone)]
pub struct PlayerEvent {
    pub state: String,
    pub position: f64,
    pub duration: f64,
    pub key: String,
    pub media_id: u64,
    pub number: u32,
    pub finished: bool,
}

const MPV: &str = if cfg!(windows) { "mpv.exe" } else { "mpv" };

/// A pipe name on Windows, a socket in the user's private runtime folder elsewhere.
fn ipc_path(n: u32) -> String {
    let name = format!("koma-mpv-{}-{n}", std::process::id());
    if cfg!(windows) {
        return format!(r"\\.\pipe\{name}");
    }
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    dir.join(name).to_string_lossy().into_owned()
}

fn kill(pid: u32) {
    #[cfg(windows)]
    let mut c = {
        use std::os::windows::process::CommandExt;
        let mut c = std::process::Command::new("taskkill");
        c.args(["/F", "/PID", &pid.to_string()]).creation_flags(0x0800_0000);
        c
    };
    #[cfg(not(windows))]
    let mut c = {
        let mut c = std::process::Command::new("kill");
        c.arg(pid.to_string());
        c
    };
    let _ = c.stdout(Stdio::null()).stderr(Stdio::null()).status();
}

pub fn resume_key(key: &str) -> String {
    format!("resume:{}", koma_store::cache_name(key))
}

pub fn find_mpv(db: &Store) -> Option<PathBuf> {
    if let Ok(Some(p)) = db.get("mpv_path") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for rel in [MPV, &format!("mpv/{MPV}"), &format!("resources/{MPV}")] {
            let c = dir.join(rel);
            if c.is_file() {
                return Some(c);
            }
        }
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(MPV))
        .find(|c| c.is_file())
}

/// Percentage watched that counts as "finished".
pub const FINISHED_AT: f64 = 0.85;

pub fn is_finished(position: f64, duration: f64) -> bool {
    duration > 60.0 && position / duration >= FINISHED_AT
}

fn mpv_args(req: &PlayRequest, pipe: &str, start: f64) -> Vec<String> {
    let mut a = vec![
        format!("--input-ipc-server={pipe}"),
        "--force-window=yes".into(),
        "--keep-open=yes".into(),
        "--hwdec=auto-safe".into(),
        "--sub-auto=fuzzy".into(),
        "--slang=en,eng".into(),
        "--alang=ja,jp,jpn,en,eng".into(),
        "--save-position-on-quit=no".into(),
        format!("--force-media-title={}", req.title),
        format!("--title={} - Koma", req.title),
    ];
    if start > 5.0 {
        a.push(format!("--start={start}"));
    }
    if !req.video.headers.is_empty() {
        let h: Vec<String> = req
            .video
            .headers
            .iter()
            .map(|(k, v)| format!("{k}: {v}").replace(',', "\\,"))
            .collect();
        a.push(format!("--http-header-fields={}", h.join(",")));
    }
    for s in &req.video.subtitles {
        a.push(format!("--sub-file={}", s.url));
    }
    a.push("--".into());
    a.push(req.video.url.clone());
    a
}

#[tauri::command]
pub fn mpv_available(db: State<'_, Store>) -> bool {
    find_mpv(&db).is_some()
}

#[tauri::command]
pub fn resume_get(db: State<'_, Store>, key: String) -> f64 {
    db.get(&resume_key(&key))
        .ok()
        .flatten()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.0)
}

#[tauri::command]
pub fn resume_set(db: State<'_, Store>, key: String, position: f64) -> Result<(), String> {
    if !position.is_finite() || position < 0.0 {
        return Err("bad position".into());
    }
    db.set(&resume_key(&key), &position.to_string())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn resume_clear(db: State<'_, Store>, key: String) -> Result<(), String> {
    db.remove(&resume_key(&key)).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn play(
    app: AppHandle,
    db: State<'_, Store>,
    pl: State<'_, Player>,
    req: PlayRequest,
) -> Result<(), String> {
    let mpv = find_mpv(&db)
        .ok_or("mpv wasn't found. Install mpv or set its path in Settings.")?;
    let url = req.video.url.clone();
    if !(url.starts_with("http://")
        || url.starts_with("https://")
        || std::path::Path::new(&url).is_file())
    {
        return Err("that stream address isn't playable".into());
    }
    if let Some(pid) = pl.child.lock().unwrap().take() {
        kill(pid);
    }
    let n = {
        let mut s = pl.seq.lock().unwrap();
        *s += 1;
        *s
    };
    let pipe = ipc_path(n);
    let saved: f64 = db
        .get(&resume_key(&req.key))
        .ok()
        .flatten()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.0);
    let args = mpv_args(&req, &pipe, saved);
    let mut command = Command::new(&mpv);
    koma_engine::host_env(command.as_std_mut());
    let child: Child = command
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("couldn't start mpv: {e}"))?;
    *pl.child.lock().unwrap() = child.id();
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move { watch(app2, child, pipe, req).await });
    Ok(())
}

#[cfg(windows)]
async fn connect(pipe: &str) -> Option<tokio::net::windows::named_pipe::NamedPipeClient> {
    use tokio::net::windows::named_pipe::ClientOptions;
    for _ in 0..50 {
        if let Ok(c) = ClientOptions::new().open(pipe) {
            return Some(c);
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    None
}

#[cfg(unix)]
async fn connect(path: &str) -> Option<tokio::net::UnixStream> {
    for _ in 0..50 {
        if let Ok(c) = tokio::net::UnixStream::connect(path).await {
            return Some(c);
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    None
}

async fn watch(app: AppHandle, mut child: Child, pipe: String, req: PlayRequest) {
    let my_pid = child.id();
    let mut position = 0.0f64;
    let mut duration = 0.0f64;
    let mut skipped: Vec<usize> = vec![];
    if let Some(client) = connect(&pipe).await {
        let (rd, mut wr) = tokio::io::split(client);
        for (i, p) in ["time-pos", "duration", "pause"].iter().enumerate() {
            let _ = wr
                .write_all(
                    format!("{{\"command\":[\"observe_property\",{},\"{p}\"]}}\n", i + 1)
                        .as_bytes(),
                )
                .await;
        }
        let mut lines = BufReader::new(rd).lines();
        let mut last_save = std::time::Instant::now();
        let mut last_emit = std::time::Instant::now();
        loop {
            tokio::select! {
              line = lines.next_line() => {
                let Ok(Some(line)) = line else { break };
                let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
                if v["event"] != "property-change" { continue }
                match v["name"].as_str() {
                  Some("time-pos") => if let Some(t) = v["data"].as_f64() { position = t },
                  Some("duration") => if let Some(d) = v["data"].as_f64() { duration = d },
                  _ => {}
                }
                for (i, (s, e)) in req.skips.iter().enumerate() {
                  if position >= *s && position < *e - 1.0 {
                    if req.auto_skip && !skipped.contains(&i) {
                      skipped.push(i);
                      let _ = wr.write_all(format!("{{\"command\":[\"seek\",{e},\"absolute\"]}}\n").as_bytes()).await;
                      let _ = wr.write_all(b"{\"command\":[\"show-text\",\"Skipped intro\",2000]}\n").await;
                    } else if !req.auto_skip && !skipped.contains(&i) {
                      skipped.push(i);
                      let _ = wr.write_all(format!("{{\"command\":[\"keybind\",\"TAB\",\"seek {e} absolute\"]}}\n").as_bytes()).await;
                      let _ = wr.write_all(b"{\"command\":[\"show-text\",\"Press Tab to skip\",4000]}\n").await;
                    }
                  }
                }
                if last_save.elapsed() > Duration::from_secs(5) && position > 5.0 {
                  last_save = std::time::Instant::now();
                  if let Some(db) = app.try_state::<Store>() {
                    let _ = db.set(&resume_key(&req.key), &position.to_string());
                  }
                }
                if last_emit.elapsed() > Duration::from_millis(900) {
                  last_emit = std::time::Instant::now();
                  let _ = app.emit("player", PlayerEvent { state: "playing".into(), position, duration, key: req.key.clone(), media_id: req.media_id, number: req.number, finished: false });
                }
              }
              _ = child.wait() => break,
            }
        }
    }
    let _ = child.wait().await;
    if cfg!(unix) {
        let _ = std::fs::remove_file(&pipe);
    }
    let finished = is_finished(position, duration);
    if let Some(db) = app.try_state::<Store>() {
        if finished {
            let _ = db.remove(&resume_key(&req.key));
        } else if position > 5.0 {
            let _ = db.set(&resume_key(&req.key), &position.to_string());
        }
    }
    // only forget the window this task was watching; a newer mpv may already have taken its place
    if let Some(p) = app.try_state::<Player>() {
        let mut slot = p.child.lock().unwrap();
        if *slot == my_pid {
            *slot = None;
        }
    }
    let _ = app.emit(
        "player",
        PlayerEvent {
            state: "closed".into(),
            position,
            duration,
            key: req.key,
            media_id: req.media_id,
            number: req.number,
            finished,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use koma_core::Subtitle;

    fn req() -> PlayRequest {
        PlayRequest {
            video: Video {
                url: "https://cdn/x.m3u8".into(),
                quality: "1080p".into(),
                headers: vec![
                    ("Referer".into(), "https://a.b".into()),
                    ("X-A".into(), "1,2".into()),
                ],
                subtitles: vec![Subtitle {
                    url: "https://s/en.vtt".into(),
                    label: "en".into(),
                }],
                ..Default::default()
            },
            title: "Show - Ep 1".into(),
            media_id: 1,
            key: "k".into(),
            number: 1,
            skips: vec![],
            auto_skip: false,
        }
    }

    #[test]
    fn builds_mpv_args() {
        let a = mpv_args(&req(), "pipe", 120.0);
        assert!(a.contains(&"--start=120".to_string()));
        assert!(a.contains(&"--http-header-fields=Referer: https://a.b,X-A: 1\\,2".to_string()));
        assert!(a.contains(&"--sub-file=https://s/en.vtt".to_string()));
        assert_eq!(
            a[a.len() - 2],
            "--",
            "url comes after -- so it can't be read as an option"
        );
        assert_eq!(a.last().unwrap(), "https://cdn/x.m3u8");
        assert!(
            !mpv_args(&req(), "pipe", 2.0)
                .iter()
                .any(|x| x.starts_with("--start"))
        );
    }

    #[test]
    fn finished_threshold() {
        assert!(is_finished(1300.0, 1400.0));
        assert!(!is_finished(600.0, 1400.0));
        assert!(!is_finished(30.0, 40.0), "short clips never count");
    }
}
