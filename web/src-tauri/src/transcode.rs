//! Plays files the built-in player can't decode on its own (HEVC video, AC3/DTS audio, odd mkv files)
//! by converting them with ffmpeg into a rolling HLS stream the player reads from disk.
use koma_store::Store;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tauri::{AppHandle, State};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

#[derive(Default)]
pub struct Transcodes {
    child: Mutex<Option<Child>>,
    n: AtomicU64,
}

pub fn dir(app: &AppHandle) -> PathBuf {
    crate::data_dir(app).join("transcode")
}

/// Clears leftovers from an earlier session.
pub fn clean(app: &AppHandle) {
    let _ = std::fs::remove_dir_all(dir(app));
}

fn base_cmd(ff: &PathBuf, headers: &[(String, String)]) -> Command {
    let mut c = Command::new(ff);
    koma_engine::host_env(c.as_std_mut());
    c.args(["-hide_banner", "-nostdin"]);
    if !headers.is_empty() {
        let h: String = headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
        c.args(["-headers", &h]);
    }
    #[cfg(windows)]
    c.creation_flags(0x08000000);
    c.kill_on_drop(true);
    c
}

/// (video codec, audio codec) of the first video and audio streams, read from ffmpeg's own report.
async fn probe(ff: &PathBuf, url: &str, headers: &[(String, String)]) -> (String, String) {
    let mut c = base_cmd(ff, headers);
    c.args(["-analyzeduration", "10M", "-probesize", "10M", "-i", url]);
    c.stdout(Stdio::null()).stderr(Stdio::piped());
    let Ok(mut child) = c.spawn() else { return Default::default() };
    let Some(err) = child.stderr.take() else { return Default::default() };
    let read = async {
        let (mut v, mut a) = (String::new(), String::new());
        let mut lines = BufReader::new(err).lines();
        while let Ok(Some(l)) = lines.next_line().await {
            if let Some(i) = l.find("Video: ")
                && v.is_empty()
                && !l.contains("attached pic")
            {
                v = l[i + 7..].split([' ', ',', '(']).next().unwrap_or("").to_lowercase();
            }
            if let Some(i) = l.find("Audio: ")
                && a.is_empty()
            {
                a = l[i + 7..].split([' ', ',', '(']).next().unwrap_or("").to_lowercase();
            }
        }
        (v, a)
    };
    let out = tokio::time::timeout(Duration::from_secs(40), read).await.unwrap_or_default();
    let _ = child.kill().await;
    out
}

/// Some distributions (Fedora, openSUSE) ship ffmpeg without x264; their build has OpenH264 instead.
async fn has_x264(ff: &PathBuf) -> bool {
    let mut c = base_cmd(ff, &[]);
    c.arg("-encoders").stderr(Stdio::null());
    c.output().await.map(|o| String::from_utf8_lossy(&o.stdout).contains("libx264")).unwrap_or(true)
}

/// Returns None when the player can read the file directly; otherwise starts converting it and returns
/// the playlist path (relative to the transcode folder, served by `ktrans`).
#[tauri::command]
pub async fn transcode_open(
    app: AppHandle,
    db: State<'_, Store>,
    tc: State<'_, std::sync::Arc<Transcodes>>,
    url: String,
    headers: Vec<(String, String)>,
) -> Result<Option<String>, String> {
    let Some(ff) = crate::downloads::find_ffmpeg(&db) else { return Ok(None) };
    let (v, a) = probe(&ff, &url, &headers).await;
    if v.is_empty() {
        return Ok(None);
    }
    let video_ok = v == "h264" || v == "vp9" || v == "vp8" || v == "av1";
    let audio_ok = a.is_empty() || ["aac", "mp3", "opus", "vorbis", "flac"].contains(&a.as_str());
    if video_ok && audio_ok {
        return Ok(None);
    }
    stop_inner(&tc);
    let n = tc.n.fetch_add(1, Ordering::Relaxed) + 1;
    let out = dir(&app).join(n.to_string());
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let mut c = base_cmd(&ff, &headers);
    c.args(["-loglevel", "error", "-i", &url, "-map", "0:v:0", "-map", "0:a:0?", "-sn"]);
    if v == "h264" {
        c.args(["-c:v", "copy"]);
    } else if has_x264(&ff).await {
        c.args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "23", "-pix_fmt", "yuv420p", "-vf", "scale=-2:min(1080\\,ih)"]);
    } else {
        c.args(["-c:v", "libopenh264", "-b:v", "5M", "-pix_fmt", "yuv420p", "-vf", "scale=-2:min(1080\\,ih)"]);
    }
    c.args(["-c:a", "aac", "-b:a", "192k", "-ac", "2"]);
    c.args(["-f", "hls", "-hls_time", "4", "-hls_list_size", "0", "-hls_playlist_type", "event", "-hls_flags", "independent_segments"]);
    c.arg("-hls_segment_filename").arg(out.join("seg%05d.ts"));
    c.arg(out.join("index.m3u8"));
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let child = c.spawn().map_err(|e| e.to_string())?;
    *tc.child.lock().unwrap() = Some(child);
    // wait for a few segments so playback can start without stalling right away
    let list = out.join("index.m3u8");
    for _ in 0..240 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let segs = std::fs::read_to_string(&list).map(|t| t.matches("#EXTINF").count()).unwrap_or(0);
        if segs >= 3 {
            return Ok(Some(format!("{n}/index.m3u8")));
        }
        if let Some(ch) = tc.child.lock().unwrap().as_mut()
            && let Ok(Some(st)) = ch.try_wait()
        {
            return Err(format!("ffmpeg stopped while converting this video ({st})"));
        }
    }
    stop_inner(&tc);
    Err("converting this video took too long to start".into())
}

fn stop_inner(tc: &Transcodes) {
    if let Some(mut c) = tc.child.lock().unwrap().take() {
        let _ = c.start_kill();
    }
}

#[tauri::command]
pub fn transcode_stop(tc: State<'_, std::sync::Arc<Transcodes>>) {
    stop_inner(&tc);
}
