//! Everything a Koma front end needs to talk to sources, with no UI toolkit in it.
pub mod engine;
pub mod stremio;
pub mod torrent;

/// Where progress events go. The web build forwards them to the window, the native build to its UI.
pub trait Emit: Sync {
    fn emit(&self, name: &str, payload: serde_json::Value);
}
