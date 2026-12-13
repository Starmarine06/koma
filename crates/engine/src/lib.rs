//! Everything a Koma front end needs to talk to sources, with no UI toolkit in it.
/// An AppImage points the library and data search paths inside itself. Programs from the system
/// (mpv, ffmpeg, python, java, xdg-mime) must not inherit that, or they load the wrong libraries.
pub fn host_env(c: &mut std::process::Command) {
    let Some(app) = std::env::var_os("APPDIR").filter(|_| cfg!(target_os = "linux")) else { return };
    let app = app.to_string_lossy().into_owned();
    for (key, value) in std::env::vars_os() {
        let value = value.to_string_lossy().into_owned();
        if !value.contains(&app) {
            continue;
        }
        let kept: Vec<&str> = value.split(':').filter(|p| !p.is_empty() && !p.starts_with(&app)).collect();
        if kept.is_empty() {
            c.env_remove(key);
        } else {
            c.env(key, kept.join(":"));
        }
    }
}

pub mod engine;
pub mod stremio;
pub mod torrent;

/// Where progress events go. The web build forwards them to the window, the native build to its UI.
pub trait Emit: Sync {
    fn emit(&self, name: &str, payload: serde_json::Value);
}
