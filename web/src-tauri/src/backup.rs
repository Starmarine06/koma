//! Backup commands. Backup files live in one folder inside the app data folder, so no file dialog is needed.
//! Every restore writes a copy of the current data first, and the file is checked before anything changes.
use koma_store::Store;
use koma_store::backup::{self, Bundle, Counts, Mode};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

type Db<'a> = State<'a, Store>;

/// Largest backup file Koma will open. A real backup is far smaller, this only stops a runaway file.
const MAX_FILE: u64 = 64 << 20;
const BACKUP_PREFIX: &str = "koma-backup-";
const SAFETY_PREFIX: &str = "before-restore-";

#[derive(Serialize)]
pub struct BackupFile {
    pub name: String,
    pub bytes: u64,
    pub modified: i64,
    /// True for the copy Koma keeps before a restore.
    pub safety: bool,
}

#[derive(Serialize)]
pub struct Preview {
    pub created: i64,
    pub app_version: String,
    pub counts: Counts,
}

#[derive(Serialize)]
pub struct Restored {
    /// Browser-side settings from the file, for the UI to write back to local storage.
    pub local: BTreeMap<String, String>,
    pub counts: Counts,
    pub safety: String,
}

fn folder(app: &AppHandle) -> PathBuf {
    crate::data_dir(app).join("backups")
}

/// Only names Koma itself writes. Blocks separators and `..`, so a name can't point outside the folder.
fn safe_name(name: &str) -> bool {
    name.len() <= 96
        && name.ends_with(".json")
        && (name.starts_with(BACKUP_PREFIX) || name.starts_with(SAFETY_PREFIX))
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && !name.contains("..")
}

fn path_for(app: &AppHandle, name: &str) -> Result<PathBuf, String> {
    if !safe_name(name) {
        return Err("That isn't a Koma backup file.".into());
    }
    Ok(folder(app).join(name))
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// `YYYYMMDD-HHMMSS` in UTC, for file names.
fn stamp(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

fn describe(dir: &Path, name: &str) -> Option<BackupFile> {
    let meta = std::fs::metadata(dir.join(name)).ok()?;
    if !meta.is_file() {
        return None;
    }
    let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
    Some(BackupFile { name: name.to_string(), bytes: meta.len(), modified, safety: name.starts_with(SAFETY_PREFIX) })
}

/// Writes `text` under a new name, never over an existing file. Goes through a `.part` file first, so a
/// half-written backup never shows up in the list.
fn write_new(dir: &Path, prefix: &str, text: &[u8]) -> Result<String, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't create the backup folder: {e}"))?;
    let base = format!("{prefix}{}", stamp(now()));
    let mut name = format!("{base}.json");
    let mut n = 2;
    while dir.join(&name).exists() {
        name = format!("{base}-{n}.json");
        n += 1;
    }
    let part = dir.join(format!("{name}.part"));
    std::fs::write(&part, text).map_err(|e| format!("Couldn't write the backup: {e}"))?;
    std::fs::rename(&part, dir.join(&name)).map_err(|e| format!("Couldn't save the backup: {e}"))?;
    Ok(name)
}

fn write_bundle(app: &AppHandle, db: &Store, local: &BTreeMap<String, String>, prefix: &str) -> Result<String, String> {
    let bundle = db.export_bundle(local, env!("CARGO_PKG_VERSION")).map_err(|e| e.to_string())?;
    let text = serde_json::to_vec_pretty(&bundle).map_err(|e| e.to_string())?;
    // never call something a backup that couldn't be restored
    if text.len() as u64 > MAX_FILE {
        return Err("There is too much data for one backup file.".into());
    }
    backup::parse(&String::from_utf8_lossy(&text))?;
    write_new(&folder(app), prefix, &text)
}

fn read_bundle(path: &Path) -> Result<Bundle, String> {
    let meta = std::fs::metadata(path).map_err(|_| "Couldn't find that backup.".to_string())?;
    if meta.len() > MAX_FILE {
        return Err("That backup is too big to open.".into());
    }
    let text = std::fs::read_to_string(path).map_err(|_| "Couldn't read that backup.".to_string())?;
    backup::parse(&text)
}

#[tauri::command]
pub fn backup_list(app: AppHandle) -> Result<Vec<BackupFile>, String> {
    let dir = folder(&app);
    let Ok(entries) = std::fs::read_dir(&dir) else { return Ok(vec![]) };
    let mut out: Vec<BackupFile> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if safe_name(&name) { describe(&dir, &name) } else { None }
        })
        .collect();
    out.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| b.name.cmp(&a.name)));
    Ok(out)
}

#[tauri::command]
pub fn backup_export(app: AppHandle, db: Db<'_>, local: BTreeMap<String, String>) -> Result<BackupFile, String> {
    let name = write_bundle(&app, &db, &local, BACKUP_PREFIX)?;
    describe(&folder(&app), &name).ok_or_else(|| "Couldn't read back the backup.".to_string())
}

/// Checks a backup file and says what is in it. Changes nothing.
#[tauri::command]
pub fn backup_preview(app: AppHandle, name: String) -> Result<Preview, String> {
    let b = read_bundle(&path_for(&app, &name)?)?;
    Ok(Preview { created: b.created, app_version: b.app_version.clone(), counts: b.counts() })
}

#[tauri::command]
pub fn backup_restore(
    app: AppHandle,
    db: Db<'_>,
    name: String,
    mode: String,
    local_now: BTreeMap<String, String>,
) -> Result<Restored, String> {
    let mode = match mode.as_str() {
        "merge" => Mode::Merge,
        "replace" => Mode::Replace,
        _ => return Err("Pick merge or replace.".into()),
    };
    let bundle = read_bundle(&path_for(&app, &name)?)?;
    let safety = write_bundle(&app, &db, &local_now, SAFETY_PREFIX)
        .map_err(|e| format!("Couldn't save a copy of your data first, so nothing was changed. {e}"))?;
    db.import_bundle(&bundle, mode)
        .map_err(|e| format!("Couldn't restore the backup, so nothing was changed. ({e})"))?;
    let counts = bundle.counts();
    let local = bundle.local.into_iter().filter(|(k, _)| backup::exportable_local(k)).collect();
    Ok(Restored { local, counts, safety })
}

#[tauri::command]
pub fn backup_open_folder(app: AppHandle) -> Result<(), String> {
    let dir = folder(&app);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    app.opener().open_path(dir.to_string_lossy(), None::<&str>).map_err(|e| e.to_string())
}

/// Restarts Koma so every module reads the restored data. Given a moment so the window can finish its own writes.
#[tauri::command]
pub fn backup_restart(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(700)).await;
        app.restart();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_are_utc_calendar_times() {
        assert_eq!(stamp(0), "19700101-000000");
        assert_eq!(stamp(951_782_400), "20000229-000000");
        assert_eq!(stamp(1_767_225_599), "20251231-235959");
        assert_eq!(stamp(1_767_225_600), "20260101-000000");
    }

    #[test]
    fn only_koma_backup_names_are_accepted() {
        assert!(safe_name("koma-backup-20260101-000000.json"));
        assert!(safe_name("before-restore-20260101-000000-2.json"));
        assert!(!safe_name("../koma-backup-x.json"));
        assert!(!safe_name("koma-backup-..\\x.json"));
        assert!(!safe_name("koma-backup-x.json.part"));
        assert!(!safe_name("settings.json"));
        assert!(!safe_name("C:/Windows/koma-backup-x.json"));
    }
}
