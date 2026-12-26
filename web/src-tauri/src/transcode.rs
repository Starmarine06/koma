//! Plays files the built-in player can't decode on its own (HEVC video, AC3/DTS audio, odd mkv files)
//! by converting them with ffmpeg into a rolling HLS stream the player reads from disk. Text subtitle
//! tracks are saved beside the stream so they still show. A finished conversion is kept and reused.
use koma_store::Store;
use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, State};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

#[derive(Default)]
pub struct Transcodes {
    child: Mutex<Option<Child>>,
    subs: Mutex<Option<Child>>,
}

/// What the player gets back for a converted file.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Converted {
    /// Playlist path relative to the transcode folder (served by `ktrans`).
    pub playlist: String,
    /// Text subtitle tracks saved beside the playlist.
    pub subs: Vec<SubOut>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SubOut {
    pub label: String,
    /// Relative to the transcode folder, like the playlist.
    pub path: String,
}

/// Finished conversions kept on disk, the newest first. Older ones are deleted when a new file starts.
const KEEP: usize = 3;

pub fn dir(app: &AppHandle) -> PathBuf {
    crate::data_dir(app).join("transcode")
}

/// Clears leftovers from an earlier session.
pub fn clean(app: &AppHandle) {
    let _ = std::fs::remove_dir_all(dir(app));
}

/// Folder name for one source. The same address always maps to the same folder, so it can be reused.
pub fn cache_name(url: &str) -> String {
    let mut h = DefaultHasher::new();
    url.hash(&mut h);
    format!("{:016x}", h.finish())
}

/// ffmpeg writes this line when the playlist is finished. Until then the conversion is still running or was cut short.
pub fn is_complete(playlist: &str) -> bool {
    playlist.contains("#EXT-X-ENDLIST")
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

/// Language code of a stream line such as `  Stream #0:2(eng): Subtitle: ass`.
fn stream_lang(line: &str) -> String {
    let head = line.split(": ").next().unwrap_or("");
    match (head.find('('), head.find(')')) {
        (Some(a), Some(b)) if a < b => head[a + 1..b].to_owned(),
        _ => String::new(),
    }
}

/// Text subtitle codec -> (file extension, ffmpeg subtitle encoder, output format). Bitmap subtitles are skipped.
fn sub_format(codec: &str) -> Option<(&'static str, &'static str, &'static str)> {
    match codec {
        "ass" | "ssa" => Some(("ass", "copy", "ass")),
        "subrip" | "srt" => Some(("srt", "srt", "srt")),
        "webvtt" | "mov_text" => Some(("vtt", "webvtt", "webvtt")),
        _ => None,
    }
}

/// Most audio tracks a converted file keeps. Each one costs a full AAC encode.
const MAX_AUDIO: usize = 6;

#[derive(Default, Debug, PartialEq)]
struct Probe {
    video: String,
    /// (codec, language) of each audio stream, in ffmpeg's order.
    audio: Vec<(String, String)>,
    /// (codec, language) of each subtitle stream, in ffmpeg's order.
    subs: Vec<(String, String)>,
}

/// Codecs of the first video and audio streams and every subtitle stream, read from ffmpeg's own report.
async fn probe(ff: &PathBuf, url: &str, headers: &[(String, String)]) -> Probe {
    let mut c = base_cmd(ff, headers);
    c.args(["-analyzeduration", "10M", "-probesize", "10M", "-i", url]);
    c.stdout(Stdio::null()).stderr(Stdio::piped());
    let Ok(mut child) = c.spawn() else { return Default::default() };
    let Some(err) = child.stderr.take() else { return Default::default() };
    let read = async {
        let mut p = Probe::default();
        let mut lines = BufReader::new(err).lines();
        while let Ok(Some(l)) = lines.next_line().await {
            if let Some(i) = l.find("Video: ")
                && p.video.is_empty()
                && !l.contains("attached pic")
            {
                p.video = l[i + 7..].split([' ', ',', '(']).next().unwrap_or("").to_lowercase();
            }
            if let Some(i) = l.find("Audio: ")
                && l.contains("Stream #")
            {
                let codec = l[i + 7..].split([' ', ',', '(']).next().unwrap_or("").to_lowercase();
                p.audio.push((codec, stream_lang(&l)));
            }
            if let Some(i) = l.find("Subtitle: ")
                && l.contains("Stream #")
            {
                let codec = l[i + 10..].split([' ', ',', '(']).next().unwrap_or("").to_lowercase();
                p.subs.push((codec, stream_lang(&l)));
            }
        }
        p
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

/// Saves every text subtitle track as its own file in one pass over the input. Bitmap tracks are left out.
/// Stops early when the player moves on.
async fn extract_subs(ff: &PathBuf, tc: &Transcodes, url: &str, headers: &[(String, String)], out: &Path, folder: &str, subs: &[(String, String)]) -> Vec<SubOut> {
    let mut c = base_cmd(ff, headers);
    c.args(["-y", "-loglevel", "error", "-i", url]);
    let mut wanted = Vec::new();
    for (k, (codec, lang)) in subs.iter().enumerate().take(12) {
        let Some((ext, enc, fmt)) = sub_format(codec) else { continue };
        c.arg("-map").arg(format!("0:s:{k}")).args(["-c:s", enc, "-f", fmt]).arg(out.join(format!("sub-{k}.{ext}")));
        let label = if lang.is_empty() { format!("Subtitles {}", k + 1) } else { lang.clone() };
        wanted.push((label, format!("sub-{k}.{ext}")));
    }
    if wanted.is_empty() {
        return Vec::new();
    }
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
    let Ok(child) = c.spawn() else { return Vec::new() };
    *tc.subs.lock().unwrap() = Some(child);
    for _ in 0..2400 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let status = match tc.subs.lock().unwrap().as_mut() {
            Some(ch) => ch.try_wait(),
            None => return Vec::new(),
        };
        match status {
            Ok(Some(st)) if st.success() => {
                return wanted
                    .into_iter()
                    .filter(|(_, f)| out.join(f).exists())
                    .map(|(label, f)| SubOut { label, path: format!("{folder}/{f}") })
                    .collect();
            }
            Ok(None) => {}
            _ => return Vec::new(),
        }
    }
    Vec::new()
}

/// The variant playlists a master playlist points at (audio groups and video variants).
fn variant_files(master: &str) -> Vec<String> {
    let mut files = Vec::new();
    for line in master.lines().map(str::trim) {
        if let Some(i) = line.find("URI=\"") {
            let rest = &line[i + 5..];
            if let Some(j) = rest.find('"') {
                files.push(rest[..j].to_owned());
            }
        } else if !line.is_empty() && !line.starts_with('#') {
            files.push(line.to_owned());
        }
    }
    files
}

/// The ffmpeg `-var_stream_map` value: the video as one variant, then one audio variant per track.
/// Every audio variant is in the same group, so the player can switch between them. Variant folders are
/// named `video` and `a0`, `a1`, ...
fn var_stream_map(audios: &[(String, String)]) -> String {
    if audios.is_empty() {
        return "v:0,name:video".into();
    }
    let mut parts = vec!["v:0,agroup:aud,name:video".to_string()];
    for (k, (_, lang)) in audios.iter().enumerate() {
        let mut p = format!("a:{k},agroup:aud,name:a{k}");
        let lang: String = lang.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        if !lang.is_empty() {
            p.push_str(&format!(",language:{lang}"));
        }
        if k == 0 {
            p.push_str(",default:yes");
        }
        parts.push(p);
    }
    parts.join(" ")
}

/// The finished conversion already in `out`, if there is one: the master playlist and every variant in it
/// have ended.
fn read_done(out: &Path) -> Option<Converted> {
    let master = std::fs::read_to_string(out.join("master.m3u8")).ok()?;
    let files = variant_files(&master);
    if files.is_empty() || !files.iter().all(|f| std::fs::read_to_string(out.join(f)).map(|t| is_complete(&t)).unwrap_or(false)) {
        return None;
    }
    serde_json::from_str(&std::fs::read_to_string(out.join("subs.json")).ok()?).ok()
}

/// Deletes all but the newest `KEEP` conversion folders, never the one named `keep`.
fn prune(root: &Path, keep: &str) {
    let Ok(rd) = std::fs::read_dir(root) else { return };
    let mut dirs: Vec<(SystemTime, PathBuf)> = rd
        .flatten()
        .filter(|e| e.path().is_dir() && e.file_name().to_string_lossy() != keep)
        .map(|e| (e.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH), e.path()))
        .collect();
    dirs.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, p) in dirs.into_iter().skip(KEEP - 1) {
        let _ = std::fs::remove_dir_all(p);
    }
}

/// Returns None when the player can read the file directly; otherwise converts it (or reuses an earlier
/// finished conversion) and returns the playlist and subtitle paths, relative to the transcode folder.
#[tauri::command]
pub async fn transcode_open(
    app: AppHandle,
    db: State<'_, Store>,
    tc: State<'_, std::sync::Arc<Transcodes>>,
    url: String,
    headers: Vec<(String, String)>,
) -> Result<Option<Converted>, String> {
    let Some(ff) = crate::downloads::find_ffmpeg(&db) else { return Ok(None) };
    let p = probe(&ff, &url, &headers).await;
    if p.video.is_empty() {
        return Ok(None);
    }
    let video_ok = p.video == "h264" || p.video == "vp9" || p.video == "vp8" || p.video == "av1";
    let audio_ok = p.audio.iter().all(|(codec, _)| ["aac", "mp3", "opus", "vorbis", "flac"].contains(&codec.as_str()));
    if video_ok && audio_ok {
        return Ok(None);
    }
    stop_inner(&tc);
    let name = cache_name(&url);
    let root = dir(&app);
    let out = root.join(&name);
    if let Some(done) = read_done(&out) {
        return Ok(Some(done));
    }
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(out.join("video")).map_err(|e| e.to_string())?;
    prune(&root, &name);
    let audios: Vec<(String, String)> = p.audio.iter().take(MAX_AUDIO).cloned().collect();
    for k in 0..audios.len() {
        std::fs::create_dir_all(out.join(format!("a{k}"))).map_err(|e| e.to_string())?;
    }
    let mut c = base_cmd(&ff, &headers);
    c.args(["-loglevel", "error", "-i", &url, "-map", "0:v:0"]);
    for k in 0..audios.len() {
        c.arg("-map").arg(format!("0:a:{k}"));
    }
    c.arg("-sn");
    if p.video == "h264" {
        c.args(["-c:v", "copy"]);
    } else if has_x264(&ff).await {
        c.args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "23", "-pix_fmt", "yuv420p", "-vf", "scale=-2:min(1080\\,ih)"]);
    } else {
        c.args(["-c:v", "libopenh264", "-b:v", "5M", "-pix_fmt", "yuv420p", "-vf", "scale=-2:min(1080\\,ih)"]);
    }
    c.args(["-c:a", "aac", "-b:a", "192k", "-ac", "2"]);
    // %v is the variant folder (video, a0, a1, ...); the master playlist lists them all
    let folder = out.display().to_string().replace('\\', "/");
    c.args(["-f", "hls", "-hls_time", "4", "-hls_list_size", "0", "-hls_playlist_type", "event", "-hls_flags", "independent_segments"]);
    c.args(["-master_pl_name", "master.m3u8"]);
    c.arg("-var_stream_map").arg(var_stream_map(&audios));
    c.arg("-hls_segment_filename").arg(format!("{folder}/%v/seg%05d.ts"));
    c.arg(format!("{folder}/%v/index.m3u8"));
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let child = c.spawn().map_err(|e| e.to_string())?;
    *tc.child.lock().unwrap() = Some(child);
    // wait for a few segments of the picture so playback can start without stalling right away
    let list = out.join("video").join("index.m3u8");
    let mut ready = false;
    for _ in 0..240 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let segs = std::fs::read_to_string(&list).map(|t| t.matches("#EXTINF").count()).unwrap_or(0);
        if segs >= 3 {
            ready = true;
            break;
        }
        if let Some(ch) = tc.child.lock().unwrap().as_mut()
            && let Ok(Some(st)) = ch.try_wait()
        {
            return Err(format!("ffmpeg stopped while converting this video ({st})"));
        }
    }
    if !ready {
        stop_inner(&tc);
        return Err("converting this video took too long to start".into());
    }
    // subtitles are fetched separately (`transcode_subs`) so they never hold up the start of playback
    let done = Converted { playlist: format!("{name}/master.m3u8"), subs: Vec::new() };
    // written now so a later open can reuse it; the playlist only counts as finished once ffmpeg ends it
    if let Ok(json) = serde_json::to_vec(&done) {
        let _ = std::fs::write(out.join("subs.json"), json);
    }
    Ok(Some(done))
}

/// The text subtitles of a file that `transcode_open` converted, saved beside its playlist.
#[tauri::command]
pub async fn transcode_subs(
    app: AppHandle,
    db: State<'_, Store>,
    tc: State<'_, std::sync::Arc<Transcodes>>,
    url: String,
    headers: Vec<(String, String)>,
) -> Result<Vec<SubOut>, String> {
    let Some(ff) = crate::downloads::find_ffmpeg(&db) else { return Ok(Vec::new()) };
    let name = cache_name(&url);
    let out = dir(&app).join(&name);
    let saved: Option<Converted> = std::fs::read_to_string(out.join("subs.json")).ok().and_then(|t| serde_json::from_str(&t).ok());
    let Some(mut done) = saved else { return Ok(Vec::new()) };
    if done.subs.is_empty() {
        let p = probe(&ff, &url, &headers).await;
        done.subs = extract_subs(&ff, &tc, &url, &headers, &out, &name, &p.subs).await;
        if let Ok(json) = serde_json::to_vec(&done) {
            let _ = std::fs::write(out.join("subs.json"), json);
        }
    }
    Ok(done.subs)
}

fn stop_inner(tc: &Transcodes) {
    for slot in [&tc.child, &tc.subs] {
        if let Some(mut c) = slot.lock().unwrap().take() {
            let _ = c.start_kill();
        }
    }
}

#[tauri::command]
pub fn transcode_stop(tc: State<'_, std::sync::Arc<Transcodes>>) {
    stop_inner(&tc);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_address_same_folder() {
        assert_eq!(cache_name("https://a/x.mkv"), cache_name("https://a/x.mkv"));
        assert_ne!(cache_name("https://a/x.mkv"), cache_name("https://a/y.mkv"));
        assert_eq!(cache_name("https://a/x.mkv").len(), 16);
    }

    #[test]
    fn only_a_finished_playlist_is_reused() {
        assert!(is_complete("#EXTM3U\n#EXTINF:4.0,\nseg0.ts\n#EXT-X-ENDLIST\n"));
        assert!(!is_complete("#EXTM3U\n#EXTINF:4.0,\nseg0.ts\n"));
    }

    #[test]
    fn reads_subtitle_streams_from_ffmpeg_report() {
        let line = "  Stream #0:3(eng): Subtitle: ass (default)";
        assert_eq!(stream_lang(line), "eng");
        assert_eq!(stream_lang("  Stream #0:4: Subtitle: subrip"), "");
        let codec = line.split("Subtitle: ").nth(1).unwrap().split([' ', ',', '(']).next().unwrap();
        assert_eq!(sub_format(codec), Some(("ass", "copy", "ass")));
    }

    #[test]
    fn every_audio_track_gets_a_grouped_variant() {
        let audios = vec![("ac3".to_string(), "eng".to_string()), ("ac3".to_string(), "jp n".to_string()), ("aac".to_string(), String::new())];
        assert_eq!(
            var_stream_map(&audios),
            "v:0,agroup:aud,name:video a:0,agroup:aud,name:a0,language:eng,default:yes a:1,agroup:aud,name:a1,language:jpn a:2,agroup:aud,name:a2"
        );
        assert_eq!(var_stream_map(&[]), "v:0,name:video");
    }

    #[test]
    fn master_playlist_lists_its_variants() {
        let master = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"g\",URI=\"a0/index.m3u8\"\n#EXT-X-STREAM-INF:AUDIO=\"g\"\nvideo/index.m3u8\n";
        assert_eq!(variant_files(master), vec!["a0/index.m3u8".to_string(), "video/index.m3u8".to_string()]);
        assert!(variant_files("#EXTM3U\n").is_empty());
    }

    #[test]
    fn audio_streams_are_read_in_order() {
        let line = "  Stream #0:2(jpn): Audio: ac3, 44100 Hz, mono";
        assert_eq!(stream_lang(line), "jpn");
        let codec = line.split("Audio: ").nth(1).unwrap().split([' ', ',', '(']).next().unwrap();
        assert_eq!(codec, "ac3");
    }

    #[test]
    fn bitmap_subtitles_are_not_extracted() {
        assert_eq!(sub_format("hdmv_pgs_subtitle"), None);
        assert_eq!(sub_format("dvd_subtitle"), None);
        assert_eq!(sub_format("mov_text"), Some(("vtt", "webvtt", "webvtt")));
    }
}
