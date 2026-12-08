//! Domain types shared by every crate. No I/O here.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    Anime,
    Manga,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Media {
    pub id: u64,
    pub kind: MediaKind,
    pub title: String,
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Progress {
    pub media_id: u64,
    /// Episode or chapter number, fractional allowed (e.g. 10.5).
    pub number: f32,
    /// Seconds watched, or page index for manga.
    pub position: f32,
}

/// A card in a browse or search result from a source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub title: String,
    /// Opaque to the app. Handed back to the source to get details.
    pub url: String,
    pub image: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct EntryPage {
    pub entries: Vec<Entry>,
    pub has_next: bool,
}

/// One episode or chapter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    pub name: String,
    pub url: String,
    /// Epoch milliseconds when known.
    pub date: Option<i64>,
    pub scanlator: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Detail {
    pub title: Option<String>,
    pub image: Option<String>,
    pub description: Option<String>,
    pub author: Option<String>,
    pub genres: Vec<String>,
    pub status: Option<String>,
    pub chapters: Vec<Chapter>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Subtitle {
    pub url: String,
    pub label: String,
}

/// A stretch of an episode a viewer may want to jump over.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkipSegment {
    /// `op`, `ed`, `recap`, `mixed-op` or `mixed-ed`.
    pub kind: String,
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Video {
    pub url: String,
    pub quality: String,
    pub headers: Vec<(String, String)>,
    pub subtitles: Vec<Subtitle>,
    /// Skip times the source itself knows about.
    #[serde(default)]
    pub skips: Vec<SkipSegment>,
    /// The source marked this stream as its recommended one.
    #[serde(default)]
    pub preferred: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageImage {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

/// What an installed source says about itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceInfo {
    pub id: String,
    pub name: String,
    pub lang: String,
    pub kind: MediaKind,
    pub nsfw: bool,
    pub version: String,
    pub icon: Option<String>,
}

/// One setting an extension offers (the equivalent of a line on its Android settings screen).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pref {
    pub key: String,
    /// `switch`, `text`, `list` or `multi`.
    pub kind: String,
    pub title: String,
    pub summary: Option<String>,
    /// Bool for switches, string for text and list, array of strings for multi.
    pub value: serde_json::Value,
    pub entries: Vec<String>,
    pub entry_values: Vec<String>,
    pub enabled: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    #[error("this source doesn't support that")]
    Unsupported,
    /// A message that is already written for the user.
    #[error("{0}")]
    Other(String),
    #[error("source script error: {0}")]
    Script(String),
    #[error("network error: {0}")]
    Network(String),
    #[error("bad data from source: {0}")]
    Data(String),
}

pub type SourceResult<T> = Result<T, SourceError>;

/// The one interface every source adapter (Mangayomi JS, Sora JS, native) implements.
#[async_trait::async_trait]
pub trait Source: Send + Sync {
    fn info(&self) -> &SourceInfo;
    async fn popular(&self, page: u32) -> SourceResult<EntryPage>;
    async fn latest(&self, page: u32) -> SourceResult<EntryPage>;
    async fn search(&self, query: &str, page: u32) -> SourceResult<EntryPage>;
    async fn detail(&self, url: &str) -> SourceResult<Detail>;
    /// Anime: streams for an episode.
    async fn videos(&self, url: &str) -> SourceResult<Vec<Video>>;
    /// Manga: page images for a chapter.
    async fn pages(&self, url: &str) -> SourceResult<Vec<PageImage>>;
    /// The settings this source offers. Empty when it has none.
    async fn prefs(&self) -> SourceResult<Vec<Pref>> {
        Ok(Vec::new())
    }
    /// Changes one setting (the new value is shaped like `Pref::value`).
    async fn set_pref(&self, _key: &str, _value: serde_json::Value) -> SourceResult<()> {
        Err(SourceError::Unsupported)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AppInfo {
    pub name: &'static str,
    pub version: &'static str,
}

pub fn app_info() -> AppInfo {
    AppInfo {
        name: "Koma",
        version: env!("CARGO_PKG_VERSION"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_serializes_lowercase() {
        assert_eq!(
            serde_json::to_string(&MediaKind::Anime).unwrap(),
            "\"anime\""
        );
    }

    #[test]
    fn info_has_name() {
        assert_eq!(app_info().name, "Koma");
    }
}
