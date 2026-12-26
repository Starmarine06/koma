//! Separate profiles on one PC. The first profile keeps the data exactly where it always was; each extra one
//! gets its own folder under `profiles/`. Switching restarts the app, so nothing has to reload in place.
//! A PIN keeps other people out of a profile from inside Koma. It does not encrypt the files.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Manager};

pub const DEFAULT: &str = "default";
const MAX_PROFILES: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub salt: String,
    /// Empty means no PIN.
    #[serde(default)]
    pub pin: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profiles {
    pub active: String,
    pub list: Vec<Profile>,
}

impl Default for Profiles {
    fn default() -> Self {
        Profiles { active: DEFAULT.into(), list: vec![Profile { id: DEFAULT.into(), name: "Me".into(), salt: String::new(), pin: String::new() }] }
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

impl Profiles {
    /// Reads the list. A missing or unusable file means only the first profile exists.
    pub fn load(base: &Path) -> Profiles {
        let mut p: Profiles = std::fs::read(base.join("profiles.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        p.list.retain(|x| valid_id(&x.id));
        if !p.list.iter().any(|x| x.id == DEFAULT) {
            p.list.insert(0, Profiles::default().list.remove(0));
        }
        if !p.list.iter().any(|x| x.id == p.active) {
            p.active = DEFAULT.into();
        }
        p
    }

    fn save(&self, base: &Path) -> Result<(), String> {
        std::fs::create_dir_all(base).map_err(|e| e.to_string())?;
        let tmp = base.join("profiles.json.part");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        std::fs::rename(tmp, base.join("profiles.json")).map_err(|e| e.to_string())
    }

    fn get(&self, id: &str) -> Result<&Profile, String> {
        self.list.iter().find(|p| p.id == id).ok_or_else(|| "That profile doesn't exist.".to_string())
    }

    fn get_mut(&mut self, id: &str) -> Result<&mut Profile, String> {
        self.list.iter_mut().find(|p| p.id == id).ok_or_else(|| "That profile doesn't exist.".to_string())
    }
}

pub fn folder_of(base: &Path, id: &str) -> PathBuf {
    if id == DEFAULT { base.to_path_buf() } else { base.join("profiles").join(id) }
}

fn hash(salt: &str, pin: &str) -> String {
    hex::encode(Sha256::digest(format!("{salt}:{pin}").as_bytes()))
}

fn check(p: &Profile, pin: &str) -> Result<(), String> {
    if p.pin.is_empty() || hash(&p.salt, pin) == p.pin {
        return Ok(());
    }
    // slows down guessing by hand
    std::thread::sleep(std::time::Duration::from_secs(1));
    Err("That PIN isn't right.".into())
}

fn set_pin(p: &mut Profile, pin: &str) -> Result<(), String> {
    if pin.is_empty() {
        p.pin.clear();
        p.salt.clear();
        return Ok(());
    }
    if !(4..=12).contains(&pin.len()) || !pin.bytes().all(|b| b.is_ascii_digit()) {
        return Err("A PIN is 4 to 12 digits.".into());
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    p.salt = hash(&p.id, &format!("{now}-{}", std::process::id()));
    p.pin = hash(&p.salt, pin);
    Ok(())
}

fn clean_name(name: &str) -> Result<String, String> {
    let n: String = name.trim().chars().filter(|c| !c.is_control()).take(24).collect();
    if n.is_empty() { Err("Give the profile a name.".into()) } else { Ok(n) }
}

/// The app's own data folder, above every profile.
pub fn base(app: &AppHandle) -> PathBuf {
    if cfg!(debug_assertions)
        && let Some(d) = std::env::var_os("KOMA_DATA_DIR")
    {
        return PathBuf::from(d);
    }
    app.path().app_data_dir().unwrap_or_default()
}

/// Which profile this run is using, fixed at first use so a switch only takes effect after the restart.
pub fn active(app: &AppHandle) -> String {
    static ACTIVE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ACTIVE.get_or_init(|| Profiles::load(&base(app)).active).clone()
}

/// The folder an extra profile keeps its browser data in. The first profile uses the standard place.
pub fn webview_dir(app: &AppHandle) -> Option<PathBuf> {
    let id = active(app);
    (id != DEFAULT).then(|| folder_of(&base(app), &id).join("webview"))
}

/// Set once the current profile's PIN has been typed in this run.
#[derive(Default)]
pub struct Unlocked(AtomicBool);

#[derive(Serialize)]
pub struct ProfileView {
    id: String,
    name: String,
    has_pin: bool,
}

#[derive(Serialize)]
pub struct State_ {
    active: String,
    locked: bool,
    list: Vec<ProfileView>,
}

#[tauri::command]
pub fn profiles_get(app: AppHandle, unlocked: tauri::State<'_, Unlocked>) -> State_ {
    let p = Profiles::load(&base(&app));
    let active = active(&app);
    let locked = !unlocked.0.load(Ordering::Relaxed) && p.get(&active).is_ok_and(|x| !x.pin.is_empty());
    State_ { active, locked, list: p.list.into_iter().map(|x| ProfileView { id: x.id, name: x.name, has_pin: !x.pin.is_empty() }).collect() }
}

#[tauri::command]
pub async fn profile_unlock(app: AppHandle, unlocked: tauri::State<'_, Unlocked>, pin: String) -> Result<(), String> {
    check(Profiles::load(&base(&app)).get(&active(&app))?, &pin)?;
    unlocked.0.store(true, Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
pub fn profile_create(app: AppHandle, name: String, pin: String) -> Result<(), String> {
    let base = base(&app);
    let mut p = Profiles::load(&base);
    if p.list.len() >= MAX_PROFILES {
        return Err("That's as many profiles as Koma keeps.".into());
    }
    let id = (2..).map(|n| format!("p{n}")).find(|id| p.get(id).is_err() && !folder_of(&base, id).exists()).unwrap_or_default();
    let mut new = Profile { id, name: clean_name(&name)?, salt: String::new(), pin: String::new() };
    set_pin(&mut new, &pin)?;
    p.list.push(new);
    p.save(&base)
}

/// Renames a profile or changes its PIN (empty `new_pin` removes it). Needs the current PIN when there is one.
#[tauri::command]
pub async fn profile_update(app: AppHandle, id: String, pin: String, name: Option<String>, new_pin: Option<String>) -> Result<(), String> {
    let base = base(&app);
    let mut p = Profiles::load(&base);
    let x = p.get_mut(&id)?;
    check(x, &pin)?;
    if let Some(n) = name {
        x.name = clean_name(&n)?;
    }
    if let Some(n) = new_pin {
        set_pin(x, &n)?;
    }
    p.save(&base)
}

/// Removes a profile and everything in its folder. Never the first one, and never the one in use.
#[tauri::command]
pub async fn profile_delete(app: AppHandle, id: String, pin: String) -> Result<(), String> {
    let base = base(&app);
    let mut p = Profiles::load(&base);
    if id == DEFAULT || id == active(&app) {
        return Err("That profile can't be removed while it's the first one or in use.".into());
    }
    check(p.get(&id)?, &pin)?;
    let dir = folder_of(&base, &id);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| format!("Couldn't remove its files: {e}"))?;
    }
    p.list.retain(|x| x.id != id);
    p.save(&base)
}

#[tauri::command]
pub async fn profile_switch(app: AppHandle, id: String, pin: String) -> Result<(), String> {
    let base = base(&app);
    let mut p = Profiles::load(&base);
    check(p.get(&id)?, &pin)?;
    p.active = id;
    p.save(&base)?;
    app.restart();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_or_broken_file_leaves_just_the_first_profile() {
        let d = std::env::temp_dir().join(format!("koma-profiles-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("profiles.json"), "not json").unwrap();
        let p = Profiles::load(&d);
        assert_eq!((p.active.as_str(), p.list.len()), (DEFAULT, 1));
        // an id that could walk out of the folder is dropped
        std::fs::write(d.join("profiles.json"), r#"{"active":"../x","list":[{"id":"../x","name":"bad"}]}"#).unwrap();
        let p = Profiles::load(&d);
        assert_eq!((p.active.as_str(), p.list.len()), (DEFAULT, 1));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn pins_are_checked_and_never_stored_as_typed() {
        let mut p = Profiles::default().list.remove(0);
        assert!(set_pin(&mut p, "12").is_err());
        assert!(set_pin(&mut p, "abcd").is_err());
        set_pin(&mut p, "4821").unwrap();
        assert!(!p.pin.contains("4821"));
        assert!(check(&p, "4821").is_ok());
        assert!(check(&p, "0000").is_err());
        set_pin(&mut p, "").unwrap();
        assert!(check(&p, "anything").is_ok());
    }

    #[test]
    fn the_first_profile_stays_where_the_data_always_was() {
        let base = Path::new("base");
        assert_eq!(folder_of(base, DEFAULT), base);
        assert_eq!(folder_of(base, "p2"), base.join("profiles").join("p2"));
    }
}
