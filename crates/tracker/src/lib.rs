//! AniList GraphQL client. Search and detail need no login.
pub mod oauth;

pub mod discover;
use koma_core::{Media, MediaKind};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, RwLock};

const ENDPOINT: &str = "https://graphql.anilist.co";

#[derive(Debug, thiserror::Error)]
pub enum TrackerError {
    #[error("network error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("AniList returned an error: {0}")]
    Api(String),
    #[error("unexpected response shape")]
    Shape,
}

impl TrackerError {
    /// AniList refused the saved token. Only this may sign the user out: a network or server problem keeps the sign-in.
    pub fn is_auth(&self) -> bool {
        match self {
            TrackerError::Api(m) => {
                let m = m.to_lowercase();
                m.contains("invalid token") || m.contains("unauthorized") || m.contains("\"status\":401")
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaDetail {
    #[serde(flatten)]
    pub media: Media,
    pub description: Option<String>,
    pub episodes: Option<u32>,
    pub chapters: Option<u32>,
    pub score: Option<u32>,
    pub genres: Vec<String>,
    pub status: Option<String>,
    pub mal_id: Option<u64>,
    /// Other names the title goes by (romaji, native, synonyms), for finding it in sources that list it differently.
    #[serde(default)]
    pub alt_titles: Vec<String>,
    /// Airing state details used for release tracking.
    #[serde(default)]
    pub next_airing: Option<NextAiring>,
    #[serde(default)]
    pub season: Option<String>,
    #[serde(default)]
    pub season_year: Option<u32>,
    #[serde(default)]
    pub banner: Option<String>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub duration: Option<u32>,
    #[serde(default)]
    pub studios: Vec<String>,
    #[serde(default)]
    pub popularity: Option<u32>,
    #[serde(default)]
    pub favourites: Option<u32>,
    /// community tags, most relevant first, spoilers left out
    #[serde(default)]
    pub tags: Vec<String>,
    /// prequels, sequels and spin-offs: (relation, media)
    #[serde(default)]
    pub related: Vec<Related>,
    /// "people who liked this also liked"
    #[serde(default)]
    pub similar: Vec<Media>,
    #[serde(default)]
    pub trailer: Option<String>,
    /// every studio and producer credited, main studio first
    #[serde(default)]
    pub studio_list: Vec<Studio>,
    /// original material: manga, light novel, original ...
    #[serde(default)]
    pub origin: Option<String>,
    #[serde(default)]
    pub started: Option<String>,
    #[serde(default)]
    pub ended: Option<String>,
    #[serde(default)]
    pub cast: Vec<Person>,
    /// director, composer, character design and the rest of the crew
    #[serde(default)]
    pub staff: Vec<Person>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Work {
    pub media: Media,
    pub role: Option<String>,
    pub format: Option<String>,
    pub year: Option<u32>,
    pub score: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Credits {
    pub id: u64,
    pub kind: String,
    pub name: String,
    pub image: Option<String>,
    pub about: Option<String>,
    pub facts: Vec<(String, String)>,
    pub works: Vec<Work>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Studio {
    pub id: u64,
    pub name: String,
    pub main: bool,
    /// an animation studio (false for a producer or licensor)
    pub animation: bool,
}

/// A person in the credits. For a character, `role` is main or supporting and `voice` is the voice actor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub id: u64,
    pub name: String,
    pub image: Option<String>,
    pub role: Option<String>,
    #[serde(default)]
    pub voice: Option<Box<Person>>,
}

fn person_of(n: &Value, role: Option<&str>) -> Option<Person> {
    Some(Person {
        id: n.get("id")?.as_u64()?,
        name: n.pointer("/name/full")?.as_str()?.to_owned(),
        image: n.pointer("/image/medium").and_then(Value::as_str).map(str::to_owned),
        role: role.map(|r| r.replace('_', " ").to_lowercase()),
        voice: None,
    })
}

fn date_of(d: &Value) -> Option<String> {
    let y = d.get("year")?.as_u64()?;
    Some(match (d.get("month").and_then(Value::as_u64), d.get("day").and_then(Value::as_u64)) {
        (Some(m), Some(day)) => format!("{y}-{m:02}-{day:02}"),
        (Some(m), None) => format!("{y}-{m:02}"),
        _ => y.to_string(),
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Related {
    pub relation: String,
    pub media: Media,
    pub format: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NextAiring {
    pub episode: u32,
    /// Epoch seconds.
    pub at: i64,
}

const SEARCH_Q: &str = "query($q:String,$type:MediaType){Page(perPage:30){media(search:$q,type:$type,sort:SEARCH_MATCH){id title{romaji english} coverImage{large}}}}";
const TRENDING_Q: &str = "query($type:MediaType){Page(perPage:30){media(type:$type,sort:TRENDING_DESC){id title{romaji english} coverImage{large}}}}";
const DETAIL_Q: &str = "query($id:Int){Media(id:$id){id type title{romaji english native} synonyms coverImage{large} bannerImage description(asHtml:false) episodes chapters duration format averageScore popularity favourites genres status idMal season seasonYear nextAiringEpisode{episode airingAt} studios(isMain:true){nodes{name}} allStudios:studios{edges{isMain node{id name isAnimationStudio}}} source startDate{year month day} endDate{year month day} characters(sort:[ROLE,RELEVANCE],perPage:12){edges{role node{id name{full} image{medium}} voiceActors(language:JAPANESE){id name{full} image{medium}}}} staff(sort:RELEVANCE,perPage:18){edges{role node{id name{full} image{medium}}}} tags{name rank isMediaSpoiler} trailer{id site} relations{edges{relationType node{id type format title{romaji english} coverImage{large}}}} recommendations(sort:RATING_DESC,perPage:12){nodes{mediaRecommendation{id type title{romaji english} coverImage{large}}}}}}";

/// Just what the hover card shows, so resting the pointer on a card doesn't pull cast, staff and relations.
const TIP_Q: &str = "query($id:Int){Media(id:$id){id type title{romaji english} coverImage{large} description(asHtml:false) episodes chapters duration format averageScore genres status season seasonYear nextAiringEpisode{episode airingAt} studios(isMain:true){nodes{name}}}}";

/// AniList allows only so many requests a minute, and says how long to wait when that is used up.
/// Waits that out and asks again, and retries a dropped connection or a server error, so a busy moment
/// (startup, mostly) or a flaky connection is a short delay and not an error. Three attempts in all.
async fn send_patiently(req: reqwest::RequestBuilder) -> Result<reqwest::Response, reqwest::Error> {
    const TRIES: u64 = 3;
    let mut attempt = 0u64;
    loop {
        attempt += 1;
        let Some(again) = req.try_clone() else { return req.send().await };
        match again.send().await {
            Ok(res) if res.status() == reqwest::StatusCode::TOO_MANY_REQUESTS && attempt < TRIES => {
                let asked = res.headers().get(reqwest::header::RETRY_AFTER).and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
                tokio::time::sleep(std::time::Duration::from_secs(asked.unwrap_or(5 * attempt).min(65))).await;
            }
            Ok(res) if res.status().is_server_error() && attempt < TRIES => {
                tokio::time::sleep(std::time::Duration::from_millis(800 * attempt)).await;
            }
            Ok(res) => return Ok(res),
            Err(e) if (e.is_connect() || e.is_timeout()) && attempt < TRIES => {
                tokio::time::sleep(std::time::Duration::from_millis(800 * attempt)).await;
            }
            Err(e) => return Err(e),
        }
    }
}

/// Retry-after handling is in `send_patiently`; a client that never waits forever is built here.
fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(25))
        .build()
        .expect("http client")
}

fn type_str(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Anime => "ANIME",
        MediaKind::Manga => "MANGA",
    }
}

fn title_of(v: &Value) -> Option<String> {
    let t = v.get("title")?;
    t.get("english")
        .and_then(Value::as_str)
        .or_else(|| t.get("romaji").and_then(Value::as_str))
        .map(str::to_owned)
}

fn kind_of(v: &Value, fallback: MediaKind) -> MediaKind {
    match v.get("type").and_then(Value::as_str) {
        Some("MANGA") => MediaKind::Manga,
        Some("ANIME") => MediaKind::Anime,
        _ => fallback,
    }
}

pub fn parse_media(v: &Value, fallback: MediaKind) -> Option<Media> {
    Some(Media {
        id: v.get("id")?.as_u64()?,
        kind: kind_of(v, fallback),
        title: title_of(v)?,
        cover_url: v
            .pointer("/coverImage/large")
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

pub fn parse_list(body: &Value, kind: MediaKind) -> Result<Vec<Media>, TrackerError> {
    let items = body
        .pointer("/data/Page/media")
        .and_then(Value::as_array)
        .ok_or(TrackerError::Shape)?;
    Ok(items.iter().filter_map(|m| parse_media(m, kind)).collect())
}

pub fn parse_detail(body: &Value) -> Result<MediaDetail, TrackerError> {
    let m = body.pointer("/data/Media").ok_or(TrackerError::Shape)?;
    let media = parse_media(m, MediaKind::Anime).ok_or(TrackerError::Shape)?;
    Ok(MediaDetail {
        media,
        description: m
            .get("description")
            .and_then(Value::as_str)
            .map(str::to_owned),
        episodes: m.get("episodes").and_then(Value::as_u64).map(|n| n as u32),
        chapters: m.get("chapters").and_then(Value::as_u64).map(|n| n as u32),
        score: m
            .get("averageScore")
            .and_then(Value::as_u64)
            .map(|n| n as u32),
        genres: m
            .get("genres")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|g| g.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default(),
        status: m.get("status").and_then(Value::as_str).map(str::to_owned),
        mal_id: m.get("idMal").and_then(Value::as_u64),
        alt_titles: {
            let mut out: Vec<String> = Vec::new();
            for t in ["romaji", "english", "native"] {
                if let Some(x) = m.pointer(&format!("/title/{t}")).and_then(Value::as_str)
                    && !out.contains(&x.to_string())
                {
                    out.push(x.to_string());
                }
            }
            if let Some(a) = m.get("synonyms").and_then(Value::as_array) {
                for x in a.iter().filter_map(|x| x.as_str()).take(6) {
                    if !out.iter().any(|o| o == x) {
                        out.push(x.to_owned());
                    }
                }
            }
            out
        },
        next_airing: m.get("nextAiringEpisode").and_then(|n| {
            Some(NextAiring {
                episode: n.get("episode")?.as_u64()? as u32,
                at: n.get("airingAt")?.as_i64()?,
            })
        }),
        season: m.get("season").and_then(Value::as_str).map(str::to_owned),
        season_year: m
            .get("seasonYear")
            .and_then(Value::as_u64)
            .map(|n| n as u32),
        banner: m.get("bannerImage").and_then(Value::as_str).map(str::to_owned),
        format: m.get("format").and_then(Value::as_str).map(str::to_owned),
        duration: m.get("duration").and_then(Value::as_u64).map(|n| n as u32),
        studios: m
            .pointer("/studios/nodes")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|n| n.get("name")?.as_str().map(str::to_owned)).collect())
            .unwrap_or_default(),
        popularity: m.get("popularity").and_then(Value::as_u64).map(|n| n as u32),
        favourites: m.get("favourites").and_then(Value::as_u64).map(|n| n as u32),
        tags: m
            .get("tags")
            .and_then(Value::as_array)
            .map(|a| {
                let mut t: Vec<(String, u64)> = a
                    .iter()
                    .filter(|t| !t.get("isMediaSpoiler").and_then(Value::as_bool).unwrap_or(false))
                    .filter_map(|t| Some((t.get("name")?.as_str()?.to_owned(), t.get("rank")?.as_u64()?)))
                    .filter(|t| t.1 >= 40)
                    .collect();
                t.sort_by(|a, b| b.1.cmp(&a.1));
                t.into_iter().take(10).map(|t| t.0).collect()
            })
            .unwrap_or_default(),
        related: m
            .pointer("/relations/edges")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter(|e| matches!(e.get("relationType").and_then(Value::as_str), Some("PREQUEL" | "SEQUEL" | "SIDE_STORY" | "SPIN_OFF" | "PARENT" | "ALTERNATIVE" | "SUMMARY")))
                    .filter_map(|e| {
                        let n = e.get("node")?;
                        let kind = if n.get("type").and_then(Value::as_str) == Some("MANGA") { MediaKind::Manga } else { MediaKind::Anime };
                        Some(Related {
                            relation: e.get("relationType")?.as_str()?.replace('_', " ").to_lowercase(),
                            media: parse_media(n, kind)?,
                            format: n.get("format").and_then(Value::as_str).map(str::to_owned),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default(),
        similar: m
            .pointer("/recommendations/nodes")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|n| {
                        let r = n.get("mediaRecommendation")?;
                        let kind = if r.get("type").and_then(Value::as_str) == Some("MANGA") { MediaKind::Manga } else { MediaKind::Anime };
                        parse_media(r, kind)
                    })
                    .take(10)
                    .collect()
            })
            .unwrap_or_default(),
        studio_list: m
            .pointer("/allStudios/edges")
            .and_then(Value::as_array)
            .map(|a| {
                let mut v: Vec<Studio> = a
                    .iter()
                    .filter_map(|e| {
                        let n = e.get("node")?;
                        Some(Studio { id: n.get("id")?.as_u64()?, name: n.get("name")?.as_str()?.to_owned(), main: e.get("isMain").and_then(Value::as_bool).unwrap_or(false), animation: n.get("isAnimationStudio").and_then(Value::as_bool).unwrap_or(false) })
                    })
                    .collect();
                v.sort_by_key(|s| (!s.main, !s.animation));
                v
            })
            .unwrap_or_default(),
        origin: m.get("source").and_then(Value::as_str).map(|s| {
            let t = s.replace('_', " ").to_lowercase();
            let mut c = t.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or(t)
        }),
        started: m.get("startDate").and_then(date_of),
        ended: m.get("endDate").and_then(date_of),
        cast: m
            .pointer("/characters/edges")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|e| {
                        let mut p = person_of(e.get("node")?, e.get("role").and_then(Value::as_str))?;
                        p.voice = e.pointer("/voiceActors/0").and_then(|v| person_of(v, None)).map(Box::new);
                        Some(p)
                    })
                    .collect()
            })
            .unwrap_or_default(),
        staff: m
            .pointer("/staff/edges")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|e| person_of(e.get("node")?, None).map(|mut p| { p.role = e.get("role").and_then(Value::as_str).map(str::to_owned); p })).collect())
            .unwrap_or_default(),
        trailer: m.get("trailer").and_then(|t| {
            (t.get("site")?.as_str()? == "youtube").then(|| format!("https://www.youtube.com/watch?v={}", t.get("id").and_then(Value::as_str).unwrap_or("")))
        }),
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Viewer {
    pub id: u64,
    pub name: String,
    pub avatar: Option<String>,
    /// How the account scores: POINT_100, POINT_10_DECIMAL, POINT_10, POINT_5 or POINT_3.
    #[serde(default = "default_score_format")]
    pub score_format: String,
    /// Built from the saved token alone because AniList couldn't be reached: the name and settings are not known yet.
    #[serde(default)]
    pub partial: bool,
}

fn default_score_format() -> String {
    "POINT_10".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListEntry {
    pub media: Media,
    pub status: String,
    pub progress: u32,
    pub total: Option<u32>,
    /// When AniList last saw this entry change (unix seconds), 0 if unknown.
    #[serde(default)]
    pub updated: u64,
    /// Your score on a 0 to 100 scale (AniList converts from your own format), 0 when unrated.
    #[serde(default)]
    pub score: u32,
}

pub mod fuzzy;
pub mod reco;

const VIEWER_Q: &str = "query{Viewer{id name avatar{medium} mediaListOptions{scoreFormat}}}";
const LISTS_Q: &str = "query($uid:Int,$type:MediaType){MediaListCollection(userId:$uid,type:$type){lists{entries{status progress updatedAt score(format:POINT_100) media{id type title{romaji english} coverImage{large} episodes chapters}}}}}";
const WRAPPED_Q: &str = "query($uid:Int,$type:MediaType){MediaListCollection(userId:$uid,type:$type){lists{entries{status progress repeat score(format:POINT_100) updatedAt startedAt{year month day} completedAt{year month day} media{id type title{romaji english} coverImage{large} format episodes chapters duration genres studios(isMain:true){nodes{name}}}}}}}";
const SCORE_Q: &str = "mutation($id:Int,$s:Int){SaveMediaListEntry(mediaId:$id,scoreRaw:$s){id score(format:POINT_100)}}";
const SAVE_Q: &str = "mutation($id:Int,$p:Int,$s:MediaListStatus){SaveMediaListEntry(mediaId:$id,progress:$p,status:$s){id progress status}}";

pub fn parse_viewer(body: &Value) -> Result<Viewer, TrackerError> {
    let v = body.pointer("/data/Viewer").ok_or(TrackerError::Shape)?;
    Ok(Viewer {
        partial: false,
        id: v
            .get("id")
            .and_then(Value::as_u64)
            .ok_or(TrackerError::Shape)?,
        name: v
            .get("name")
            .and_then(Value::as_str)
            .ok_or(TrackerError::Shape)?
            .to_owned(),
        avatar: v
            .pointer("/avatar/medium")
            .and_then(Value::as_str)
            .map(str::to_owned),
        score_format: v
            .pointer("/mediaListOptions/scoreFormat")
            .and_then(Value::as_str)
            .map_or_else(default_score_format, str::to_owned),
    })
}

pub fn parse_lists(body: &Value, kind: MediaKind) -> Result<Vec<ListEntry>, TrackerError> {
    let lists = body
        .pointer("/data/MediaListCollection/lists")
        .and_then(Value::as_array)
        .ok_or(TrackerError::Shape)?;
    let mut out: Vec<ListEntry> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for l in lists {
        for e in l
            .get("entries")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(m) = e.get("media") else { continue };
            let Some(media) = parse_media(m, kind) else {
                continue;
            };
            if !seen.insert(media.id) {
                continue; // same entry listed again under a custom list
            }
            let total = m
                .get(if kind == MediaKind::Anime {
                    "episodes"
                } else {
                    "chapters"
                })
                .and_then(Value::as_u64)
                .map(|n| n as u32);
            out.push(ListEntry {
                media,
                status: e
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("CURRENT")
                    .to_owned(),
                progress: e.get("progress").and_then(Value::as_u64).unwrap_or(0) as u32,
                total,
                updated: e.get("updatedAt").and_then(Value::as_u64).unwrap_or(0),
                score: e.get("score").and_then(Value::as_u64).unwrap_or(0) as u32,
            });
        }
    }
    Ok(out)
}

#[derive(Clone)]
pub struct AniList {
    http: reqwest::Client,
    token: Arc<RwLock<Option<String>>>,
}

impl Default for AniList {
    fn default() -> Self {
        Self::new()
    }
}

impl AniList {
    pub fn new() -> Self {
        Self {
            http: http_client(),
            token: Arc::new(RwLock::new(None)),
        }
    }

    pub fn set_token(&self, token: Option<String>) {
        *self.token.write().unwrap() = token;
    }

    pub fn has_token(&self) -> bool {
        self.token.read().unwrap().is_some()
    }

    pub(crate) async fn post_pub(&self, query: &str, vars: Value) -> Result<Value, TrackerError> {
        self.post(query, vars).await
    }

    async fn post(&self, query: &str, vars: Value) -> Result<Value, TrackerError> {
        let mut req = self
            .http
            .post(ENDPOINT)
            .json(&json!({ "query": query, "variables": vars }));
        if let Some(t) = self.token.read().unwrap().as_ref() {
            req = req.bearer_auth(t);
        }
        let res = send_patiently(req).await?;
        if res.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(TrackerError::Api("too many requests, try again in a minute".into()));
        }
        let body: Value = res.json().await?;
        if let Some(errs) = body.get("errors") {
            return Err(TrackerError::Api(errs.to_string()));
        }
        Ok(body)
    }

    async fn search_raw(&self, q: &str, kind: MediaKind) -> Result<Vec<Media>, TrackerError> {
        let body = self
            .post(SEARCH_Q, json!({ "q": q, "type": type_str(kind) }))
            .await?;
        parse_list(&body, kind)
    }

    /// Searches AniList; when nothing matches as typed, tries likely spellings (typos, run-together
    /// words, word beginnings) and ranks what comes back by how close it is to the query.
    pub async fn search(&self, q: &str, kind: MediaKind) -> Result<Vec<Media>, TrackerError> {
        let first = self.search_raw(q, kind).await?;
        if !first.is_empty() || q.trim().len() < 3 {
            return Ok(first);
        }
        let mut found: Vec<Media> = Vec::new();
        let mut answered = false;
        let mut last_err = None;
        for batch in fuzzy::variants(q).chunks(3) {
            let results = futures_util::future::join_all(batch.iter().map(|v| self.search_raw(v, kind))).await;
            for r in results {
                match r {
                    Ok(list) => {
                        answered = true;
                        for m in list {
                            if !found.iter().any(|f| f.id == m.id) {
                                found.push(m);
                            }
                        }
                    }
                    Err(e) => last_err = Some(e),
                }
            }
            if !found.is_empty() {
                break;
            }
        }
        // every spelling failed: that is an outage, not "no matches"
        if !answered && let Some(e) = last_err {
            return Err(e);
        }
        found.sort_by(|a, b| fuzzy::score(q, &b.title).total_cmp(&fuzzy::score(q, &a.title)));
        found.retain(|m| fuzzy::score(q, &m.title) > 0.3);
        found.truncate(30);
        Ok(found)
    }

    pub async fn trending(&self, kind: MediaKind) -> Result<Vec<Media>, TrackerError> {
        let body = self
            .post(TRENDING_Q, json!({ "type": type_str(kind) }))
            .await?;
        parse_list(&body, kind)
    }

    pub async fn viewer(&self) -> Result<Viewer, TrackerError> {
        parse_viewer(&self.post(VIEWER_Q, json!({})).await?)
    }

    pub async fn lists(
        &self,
        user_id: u64,
        kind: MediaKind,
    ) -> Result<Vec<ListEntry>, TrackerError> {
        let body = self
            .post(LISTS_Q, json!({ "uid": user_id, "type": type_str(kind) }))
            .await?;
        parse_lists(&body, kind)
    }

    /// Every entry on one of your lists with the dates, length, genres and studios a yearly recap needs, as AniList sent it.
    pub async fn wrapped_entries(&self, user_id: u64, kind: MediaKind) -> Result<Vec<Value>, TrackerError> {
        let body = self
            .post(WRAPPED_Q, json!({ "uid": user_id, "type": type_str(kind) }))
            .await?;
        let lists = body
            .pointer("/data/MediaListCollection/lists")
            .and_then(Value::as_array)
            .ok_or(TrackerError::Shape)?;
        // a title can sit on a custom list as well as its status list: keep it once
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for e in lists.iter().filter_map(|l| l.get("entries").and_then(Value::as_array)).flatten() {
            if let Some(id) = e.pointer("/media/id").and_then(Value::as_u64) {
                if seen.insert(id) {
                    out.push(e.clone());
                }
            }
        }
        Ok(out)
    }

    /// Set progress (and optionally status, e.g. CURRENT or COMPLETED) on your list.
    pub async fn save_progress(
        &self,
        media_id: u64,
        progress: u32,
        status: Option<&str>,
    ) -> Result<(), TrackerError> {
        self.post(
            SAVE_Q,
            json!({ "id": media_id, "p": progress, "s": status }),
        )
        .await?;
        Ok(())
    }

    /// Set your score (0 to 100; 0 clears it). AniList shows it in whatever format your account uses.
    pub async fn save_score(&self, media_id: u64, score: u32) -> Result<(), TrackerError> {
        self.post(SCORE_Q, json!({ "id": media_id, "s": score.min(100) })).await?;
        Ok(())
    }

    /// What a person, character or studio has worked on, like AniList's own page for them.
    pub async fn credits(&self, kind: &str, id: u64) -> Result<Credits, TrackerError> {
        const M: &str = "id type format seasonYear averageScore title{romaji english} coverImage{large}";
        let (q, root) = match kind {
            "studio" => ("query($id:Int){Studio(id:$id){id name favourites media(sort:POPULARITY_DESC,perPage:50){edges{isMainStudio node{__M__}}}}}", "Studio"),
            "character" => ("query($id:Int){Character(id:$id){id name{full native} image{large} description(asHtml:false) gender age favourites media(sort:POPULARITY_DESC,perPage:50){edges{characterRole node{__M__}}}}}", "Character"),
            _ => ("query($id:Int){Staff(id:$id){id name{full native} image{large} description(asHtml:false) primaryOccupations yearsActive homeTown gender favourites staffMedia(sort:POPULARITY_DESC,perPage:50){edges{staffRole node{__M__}}} characterMedia(sort:POPULARITY_DESC,perPage:30){edges{characterRole node{__M__}}}}}", "Staff"),
        };
        let q = q.replace("__M__", M);
        let body = self.post(&q, json!({ "id": id })).await?;
        let n = body.pointer(&format!("/data/{root}")).filter(|v| !v.is_null()).ok_or(TrackerError::Shape)?;
        let name = n.pointer("/name/full").or_else(|| n.get("name")).and_then(Value::as_str).unwrap_or("").to_owned();
        let mut facts: Vec<(String, String)> = vec![];
        if let Some(native) = n.pointer("/name/native").and_then(Value::as_str) {
            facts.push(("Native name".into(), native.to_owned()));
        }
        for (k, label) in [("gender", "Gender"), ("age", "Age"), ("homeTown", "From")] {
            if let Some(v) = n.get(k).and_then(|v| v.as_str().map(str::to_owned).or_else(|| v.as_u64().map(|x| x.to_string()))) {
                facts.push((label.into(), v));
            }
        }
        if let Some(a) = n.get("primaryOccupations").and_then(Value::as_array) {
            let v: Vec<&str> = a.iter().filter_map(Value::as_str).collect();
            if !v.is_empty() {
                facts.push(("Occupations".into(), v.join(", ")));
            }
        }
        if let Some(a) = n.get("yearsActive").and_then(Value::as_array) {
            let v: Vec<String> = a.iter().filter_map(|x| x.as_u64().map(|y| y.to_string())).collect();
            if let Some(f) = v.first() {
                facts.push(("Active".into(), if v.len() > 1 { format!("{f} to {}", v[1]) } else { format!("since {f}") }));
            }
        }
        if let Some(f) = n.get("favourites").and_then(Value::as_u64) {
            facts.push(("Favourites".into(), f.to_string()));
        }
        let mut works: Vec<Work> = vec![];
        for key in ["media", "staffMedia", "characterMedia"] {
            for e in n.pointer(&format!("/{key}/edges")).and_then(Value::as_array).into_iter().flatten() {
                let Some(node) = e.get("node") else { continue };
                let Some(media) = parse_media(node, MediaKind::Anime) else { continue };
                if works.iter().any(|w| w.media.id == media.id) {
                    continue;
                }
                let role = e.get("staffRole").or_else(|| e.get("characterRole")).and_then(Value::as_str).map(|r| r.replace('_', " ").to_lowercase())
                    .or_else(|| e.get("isMainStudio").and_then(Value::as_bool).map(|m| if m { "main studio".to_owned() } else { "production".to_owned() }));
                works.push(Work {
                    media,
                    role,
                    format: node.get("format").and_then(Value::as_str).map(|f| f.replace('_', " ").to_lowercase()),
                    year: node.get("seasonYear").and_then(Value::as_u64).map(|y| y as u32),
                    score: node.get("averageScore").and_then(Value::as_u64).map(|y| y as u32),
                });
            }
        }
        Ok(Credits {
            id,
            kind: kind.to_owned(),
            name,
            image: n.pointer("/image/large").and_then(Value::as_str).map(str::to_owned),
            about: n.get("description").and_then(Value::as_str).filter(|d| !d.is_empty()).map(str::to_owned),
            facts,
            works,
        })
    }

    /// A light `detail`: the other fields are left empty.
    pub async fn tip(&self, id: u64) -> Result<MediaDetail, TrackerError> {
        parse_detail(&self.post(TIP_Q, json!({ "id": id })).await?)
    }

    pub async fn detail(&self, id: u64) -> Result<MediaDetail, TrackerError> {
        let body = self.post(DETAIL_Q, json!({ "id": id })).await?;
        parse_detail(&body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_list_prefers_english_title() {
        let body = json!({"data":{"Page":{"media":[
            {"id":1,"title":{"romaji":"Shingeki","english":"Attack on Titan"},"coverImage":{"large":"http://x/1.jpg"}},
            {"id":2,"title":{"romaji":"Only Romaji","english":null},"coverImage":{"large":null}},
            {"id":3,"title":{"romaji":null,"english":null}}
        ]}}});
        let list = parse_list(&body, MediaKind::Anime).unwrap();
        assert_eq!(list.len(), 2, "item without any title is dropped");
        assert_eq!(list[0].title, "Attack on Titan");
        assert_eq!(list[1].title, "Only Romaji");
        assert_eq!(list[1].cover_url, None);
    }

    #[test]
    fn list_entries_carry_the_score_on_a_hundred_point_scale() {
        let body = json!({"data":{"MediaListCollection":{"lists":[{"entries":[
            {"status":"COMPLETED","progress":12,"updatedAt":5,"score":85,"media":{"id":1,"type":"ANIME","title":{"romaji":"A","english":null},"coverImage":{"large":null},"episodes":12}},
            {"status":"CURRENT","progress":1,"updatedAt":6,"score":0,"media":{"id":2,"type":"ANIME","title":{"romaji":"B","english":null},"coverImage":{"large":null},"episodes":12}}
        ]}]}}});
        let l = parse_lists(&body, MediaKind::Anime).unwrap();
        assert_eq!((l[0].score, l[1].score), (85, 0));
    }

    #[test]
    fn only_a_refused_token_counts_as_signed_out() {
        assert!(TrackerError::Api(r#"[{"message":"Invalid token","status":400}]"#.into()).is_auth());
        assert!(TrackerError::Api(r#"[{"message":"Unauthorized","status":401}]"#.into()).is_auth());
        assert!(!TrackerError::Api(r#"[{"message":"Too Many Requests","status":429}]"#.into()).is_auth());
        assert!(!TrackerError::Shape.is_auth());
    }

    #[test]
    fn bad_shape_is_an_error() {
        assert!(matches!(
            parse_list(&json!({}), MediaKind::Anime),
            Err(TrackerError::Shape)
        ));
    }

    #[test]
    fn parses_detail() {
        let body = json!({"data":{"Media":{"id":5,"type":"MANGA","title":{"romaji":"Berserk","english":null},
            "coverImage":{"large":"u"},"description":"dark","episodes":null,"chapters":364,
            "averageScore":93,"genres":["Action","Horror"],"status":"RELEASING","idMal":2}}});
        let d = parse_detail(&body).unwrap();
        assert_eq!(d.media.kind, MediaKind::Manga);
        assert_eq!(d.chapters, Some(364));
        assert_eq!(d.mal_id, Some(2));
        assert_eq!(d.genres, vec!["Action", "Horror"]);
    }

    #[test]
    fn lists_dedupe_entries_repeated_in_custom_lists() {
        let e = json!({"status":"CURRENT","progress":1,"media":{"id":1,"type":"ANIME","title":{"romaji":"A","english":null},"coverImage":{"large":null},"episodes":12}});
        let body = json!({"data":{"MediaListCollection":{"lists":[{"entries":[e.clone()]},{"entries":[e]}]}}});
        assert_eq!(parse_lists(&body, MediaKind::Anime).unwrap().len(), 1);
    }

    #[test]
    fn viewer_knows_how_the_account_scores() {
        let with = parse_viewer(&json!({"data":{"Viewer":{"id":1,"name":"a","avatar":null,"mediaListOptions":{"scoreFormat":"POINT_100"}}}})).unwrap();
        let without = parse_viewer(&json!({"data":{"Viewer":{"id":1,"name":"a","avatar":null}}})).unwrap();
        assert_eq!((with.score_format.as_str(), without.score_format.as_str()), ("POINT_100", "POINT_10"));
    }

    #[test]
    fn parses_viewer_and_lists() {
        let v = parse_viewer(
            &json!({"data":{"Viewer":{"id":7,"name":"me","avatar":{"medium":"a.png"}}}}),
        )
        .unwrap();
        assert_eq!(
            (v.id, v.name.as_str(), v.avatar.as_deref()),
            (7, "me", Some("a.png"))
        );
        let body = json!({"data":{"MediaListCollection":{"lists":[
          {"entries":[{"status":"CURRENT","progress":4,"media":{"id":1,"type":"ANIME","title":{"romaji":"A","english":null},"coverImage":{"large":null},"episodes":12,"chapters":null}}]},
          {"entries":[{"status":"PLANNING","progress":0,"media":{"id":2,"type":"ANIME","title":{"romaji":"B","english":null},"coverImage":{"large":null},"episodes":null,"chapters":null}}]}
        ]}}});
        let l = parse_lists(&body, MediaKind::Anime).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!((l[0].progress, l[0].total), (4, Some(12)));
        assert_eq!(l[1].total, None);
    }

    /// Hits the real API. Run with: cargo test -p koma-tracker -- --ignored
    #[tokio::test]
    #[ignore]
    async fn live_search_and_detail() {
        let al = AniList::new();
        let r = al.search("Frieren", MediaKind::Anime).await.unwrap();
        assert!(!r.is_empty());
        let d = al.detail(r[0].id).await.unwrap();
        assert_eq!(d.media.id, r[0].id);
        let t = al.trending(MediaKind::Manga).await.unwrap();
        assert!(!t.is_empty());
    }

    #[test]
    fn detail_carries_cast_staff_and_studios() {
        let body = json!({"data":{"Media":{
            "id": 5, "type": "ANIME", "title": {"romaji": "Show", "english": null}, "source": "LIGHT_NOVEL",
            "startDate": {"year": 2024, "month": 4, "day": 7}, "endDate": {"year": 2024, "month": null, "day": null},
            "allStudios": {"edges": [
                {"isMain": false, "node": {"id": 9, "name": "Producer Co", "isAnimationStudio": false}},
                {"isMain": true, "node": {"id": 3, "name": "Studio X", "isAnimationStudio": true}}]},
            "characters": {"edges": [{"role": "MAIN", "node": {"id": 11, "name": {"full": "Hero"}, "image": {"medium": "h.jpg"}},
                "voiceActors": [{"id": 21, "name": {"full": "Actor"}, "image": {"medium": "a.jpg"}}]}]},
            "staff": {"edges": [{"role": "Director", "node": {"id": 31, "name": {"full": "Dir"}, "image": {"medium": null}}}]}
        }}});
        let d = parse_detail(&body).unwrap();
        assert_eq!(d.studio_list[0].name, "Studio X", "main animation studio first");
        assert_eq!(d.origin.as_deref(), Some("Light novel"));
        assert_eq!(d.started.as_deref(), Some("2024-04-07"));
        assert_eq!(d.ended.as_deref(), Some("2024"));
        assert_eq!(d.cast[0].role.as_deref(), Some("main"));
        assert_eq!(d.cast[0].voice.as_ref().unwrap().id, 21);
        assert_eq!((d.staff[0].id, d.staff[0].role.as_deref()), (31, Some("Director")));
    }
}

#[cfg(test)]
mod patience_tests {
    use super::send_patiently;
    use std::io::{Read, Write};

    /// Answers each connection with the next status in the list, then returns the address.
    fn server(statuses: &'static [&'static str]) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for (status, stream) in statuses.iter().zip(listener.incoming()) {
                let mut stream = stream.unwrap();
                let _ = stream.read(&mut [0; 4096]);
                let _ = write!(stream, "HTTP/1.1 {status}\r\nretry-after: 0\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
            }
        });
        url
    }

    #[tokio::test]
    async fn waits_and_asks_again_after_too_many_requests() {
        let url = server(&["429 Too Many Requests", "200 OK"]);
        let res = send_patiently(reqwest::Client::new().get(url)).await.unwrap();
        assert_eq!(res.status(), 200);
    }

    #[tokio::test]
    async fn retries_a_server_error_once() {
        let url = server(&["503 Service Unavailable", "200 OK"]);
        let res = send_patiently(reqwest::Client::new().get(url)).await.unwrap();
        assert_eq!(res.status(), 200);
    }

    #[tokio::test]
    async fn gives_up_after_three_tries() {
        let url = server(&["429 Too Many Requests", "429 Too Many Requests", "429 Too Many Requests"]);
        let res = send_patiently(reqwest::Client::new().get(url)).await.unwrap();
        assert_eq!(res.status(), 429);
    }
}
