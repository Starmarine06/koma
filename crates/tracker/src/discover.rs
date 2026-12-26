//! Browsing the catalogue by season, by what aired recently, and by what airs next, plus the status
//! lookups the release watcher needs. All of it comes from AniList.
use crate::{AniList, NextAiring, TrackerError};
use koma_core::{Media, MediaKind};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const CARD: &str = "id type title{romaji english} coverImage{large} format episodes chapters status averageScore genres isAdult nextAiringEpisode{episode airingAt} startDate{year month day} season seasonYear";

/// A title in a browse grid, with enough detail to say what it is without opening it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub media: Media,
    pub format: Option<String>,
    pub episodes: Option<u32>,
    pub chapters: Option<u32>,
    pub status: Option<String>,
    pub score: Option<u32>,
    pub genres: Vec<String>,
    pub next_airing: Option<NextAiring>,
    /// `2026-04-05` style, with missing parts left off.
    pub start: Option<String>,
    /// For the new-episode feed: which episode aired and when (epoch seconds).
    pub aired_episode: Option<u32>,
    pub aired_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CardPage {
    pub cards: Vec<Card>,
    pub has_next: bool,
}

fn title_of(t: &Value) -> Option<String> {
    t.get("english")
        .and_then(Value::as_str)
        .or_else(|| t.get("romaji").and_then(Value::as_str))
        .map(str::to_owned)
}

pub fn parse_card(m: &Value) -> Option<Card> {
    if m.get("isAdult").and_then(Value::as_bool).unwrap_or(false) {
        return None;
    }
    let kind = if m.get("type").and_then(Value::as_str) == Some("MANGA") {
        MediaKind::Manga
    } else {
        MediaKind::Anime
    };
    let start = {
        let y = m.pointer("/startDate/year").and_then(Value::as_u64);
        let mo = m.pointer("/startDate/month").and_then(Value::as_u64);
        let d = m.pointer("/startDate/day").and_then(Value::as_u64);
        match (y, mo, d) {
            (Some(y), Some(mo), Some(d)) => Some(format!("{y}-{mo:02}-{d:02}")),
            (Some(y), Some(mo), None) => Some(format!("{y}-{mo:02}")),
            (Some(y), None, _) => Some(y.to_string()),
            _ => None,
        }
    };
    Some(Card {
        media: Media {
            id: m.get("id")?.as_u64()?,
            kind,
            title: title_of(m.get("title")?)?,
            cover_url: m
                .pointer("/coverImage/large")
                .and_then(Value::as_str)
                .map(str::to_owned),
        },
        format: m.get("format").and_then(Value::as_str).map(str::to_owned),
        episodes: m.get("episodes").and_then(Value::as_u64).map(|n| n as u32),
        chapters: m.get("chapters").and_then(Value::as_u64).map(|n| n as u32),
        status: m.get("status").and_then(Value::as_str).map(str::to_owned),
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
        next_airing: m.get("nextAiringEpisode").and_then(|n| {
            Some(NextAiring {
                episode: n.get("episode")?.as_u64()? as u32,
                at: n.get("airingAt")?.as_i64()?,
            })
        }),
        start,
        aired_episode: None,
        aired_at: None,
    })
}

pub fn parse_media_page(body: &Value) -> Result<CardPage, TrackerError> {
    let page = body.pointer("/data/Page").ok_or(TrackerError::Shape)?;
    let list = page
        .get("media")
        .and_then(Value::as_array)
        .ok_or(TrackerError::Shape)?;
    Ok(CardPage {
        cards: list.iter().filter_map(parse_card).collect(),
        has_next: page
            .pointer("/pageInfo/hasNextPage")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

/// Airing-schedule rows become cards that carry the episode and the time it aired (or airs).
pub fn parse_schedule_page(body: &Value) -> Result<CardPage, TrackerError> {
    let page = body.pointer("/data/Page").ok_or(TrackerError::Shape)?;
    let rows = page
        .get("airingSchedules")
        .and_then(Value::as_array)
        .ok_or(TrackerError::Shape)?;
    let mut seen = std::collections::HashSet::new();
    let mut cards = Vec::new();
    for r in rows {
        let Some(m) = r.get("media") else { continue };
        let Some(mut c) = parse_card(m) else { continue };
        c.aired_episode = r.get("episode").and_then(Value::as_u64).map(|n| n as u32);
        c.aired_at = r.get("airingAt").and_then(Value::as_i64);
        // a show can have two episodes in one window; the newest (first) one is enough for a feed
        if seen.insert((c.media.id, c.aired_episode)) {
            cards.push(c);
        }
    }
    Ok(CardPage {
        cards,
        has_next: page
            .pointer("/pageInfo/hasNextPage")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

/// What the browse screen asks for.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct SeasonQuery {
    pub season: Option<String>,
    pub year: Option<u32>,
    pub sort: Option<String>,
    pub format: Option<String>,
    pub genre: Option<String>,
    pub status: Option<String>,
    pub search: Option<String>,
    #[serde(default)]
    pub page: u32,
}

/// What the Browse search box asks for: a typed query plus filters, for anime or manga.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct FindQuery {
    /// `anime` (default) or `manga`.
    pub kind: Option<String>,
    pub search: Option<String>,
    pub year: Option<u32>,
    pub sort: Option<String>,
    pub format: Option<String>,
    pub genre: Option<String>,
    pub status: Option<String>,
    #[serde(default)]
    pub page: u32,
}

const FIND_SORTS: [&str; 7] = [
    "SEARCH_MATCH",
    "POPULARITY_DESC",
    "SCORE_DESC",
    "TRENDING_DESC",
    "START_DATE_DESC",
    "FAVOURITES_DESC",
    "TITLE_ROMAJI",
];
const MANGA_FORMATS: [&str; 3] = ["MANGA", "NOVEL", "ONE_SHOT"];

const SORTS: [&str; 6] = [
    "POPULARITY_DESC",
    "SCORE_DESC",
    "TRENDING_DESC",
    "START_DATE_DESC",
    "START_DATE",
    "TITLE_ROMAJI",
];
const SEASONS: [&str; 4] = ["WINTER", "SPRING", "SUMMER", "FALL"];
const FORMATS: [&str; 7] = ["TV", "TV_SHORT", "MOVIE", "SPECIAL", "OVA", "ONA", "MUSIC"];
const STATUSES: [&str; 4] = ["RELEASING", "NOT_YET_RELEASED", "FINISHED", "CANCELLED"];

fn pick(v: &Option<String>, allowed: &[&str]) -> Option<String> {
    v.as_deref()
        .filter(|x| allowed.contains(x))
        .map(str::to_owned)
}

impl AniList {
    pub async fn season(&self, q: &SeasonQuery) -> Result<CardPage, TrackerError> {
        let query = format!(
            "query($season:MediaSeason,$year:Int,$sort:[MediaSort],$page:Int,$format:MediaFormat,$genre:String,$status:MediaStatus,$search:String){{Page(page:$page,perPage:30){{pageInfo{{hasNextPage}} media(type:ANIME,season:$season,seasonYear:$year,sort:$sort,format:$format,genre:$genre,status:$status,search:$search,isAdult:false){{{CARD}}}}}}}"
        );
        let sort = pick(&q.sort, &SORTS).unwrap_or_else(|| "POPULARITY_DESC".into());
        // AniList reads an explicit null as "must be empty", so only filters that are set go in
        let mut vars = serde_json::Map::new();
        vars.insert("sort".into(), json!([sort]));
        vars.insert("page".into(), json!(q.page.max(1)));
        if let Some(v) = pick(&q.season, &SEASONS) {
            vars.insert("season".into(), json!(v));
        }
        if let Some(v) = q.year.filter(|y| (1940..=2100).contains(y)) {
            vars.insert("year".into(), json!(v));
        }
        if let Some(v) = pick(&q.format, &FORMATS) {
            vars.insert("format".into(), json!(v));
        }
        if let Some(v) = q.genre.as_deref().filter(|g| {
            g.len() < 40
                && g.chars()
                    .all(|c| c.is_alphanumeric() || c == ' ' || c == '-')
        }) {
            vars.insert("genre".into(), json!(v));
        }
        if let Some(v) = pick(&q.status, &STATUSES) {
            vars.insert("status".into(), json!(v));
        }
        if let Some(v) = q.search.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            vars.insert("search".into(), json!(v));
        }
        let vars = Value::Object(vars);
        parse_media_page(&self.post_pub(&query, vars).await?)
    }

    /// Search with filters for the Browse screen: anime or manga, paged, and when a typed query finds nothing it
    /// tries likely spellings (typos, run-together words, word beginnings) and ranks those by closeness.
    pub async fn find(&self, q: &FindQuery) -> Result<CardPage, TrackerError> {
        let page = self.find_once(q, q.search.as_deref()).await?;
        let typed = q.search.as_deref().map(str::trim).unwrap_or("");
        if !page.cards.is_empty() || q.page > 1 || typed.len() < 3 {
            return Ok(page);
        }
        let mut found: Vec<Card> = Vec::new();
        let mut answered = false;
        let mut last_err = None;
        for batch in crate::fuzzy::variants(typed).chunks(3) {
            let results = futures_util::future::join_all(batch.iter().map(|v| self.find_once(q, Some(v)))).await;
            for r in results {
                match r {
                    Ok(page) => {
                        answered = true;
                        for c in page.cards {
                            if !found.iter().any(|f| f.media.id == c.media.id) {
                                found.push(c);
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
        found.sort_by(|a, b| {
            crate::fuzzy::score(typed, &b.media.title).total_cmp(&crate::fuzzy::score(typed, &a.media.title))
        });
        found.retain(|c| crate::fuzzy::score(typed, &c.media.title) > 0.3);
        found.truncate(30);
        Ok(CardPage { cards: found, has_next: false })
    }

    async fn find_once(&self, q: &FindQuery, search: Option<&str>) -> Result<CardPage, TrackerError> {
        let manga = q.kind.as_deref() == Some("manga");
        let search = search.map(str::trim).filter(|s| !s.is_empty());
        // AniList reads an explicit null as "must be empty", so only filters that are set go in, declared and used together
        let mut decl = String::from("$type:MediaType,$sort:[MediaSort],$page:Int");
        let mut args = String::from("type:$type,sort:$sort,isAdult:false");
        let mut vars = serde_json::Map::new();
        vars.insert("type".into(), json!(if manga { "MANGA" } else { "ANIME" }));
        vars.insert("page".into(), json!(q.page.max(1)));
        // a typed query ranks by how well it matches unless a sort was chosen
        let sort = pick(&q.sort, &FIND_SORTS).unwrap_or_else(|| {
            if search.is_some() { "SEARCH_MATCH" } else { "POPULARITY_DESC" }.into()
        });
        vars.insert("sort".into(), json!([sort]));
        if let Some(y) = q.year.filter(|y| (1940..=2100).contains(y)) {
            if manga {
                // manga has no seasons, so its year is matched against the start date
                decl.push_str(",$like:String");
                args.push_str(",startDate_like:$like");
                vars.insert("like".into(), json!(format!("{y}%")));
            } else {
                decl.push_str(",$year:Int");
                args.push_str(",seasonYear:$year");
                vars.insert("year".into(), json!(y));
            }
        }
        let formats: &[&str] = if manga { &MANGA_FORMATS } else { &FORMATS };
        if let Some(v) = pick(&q.format, formats) {
            decl.push_str(",$format:MediaFormat");
            args.push_str(",format:$format");
            vars.insert("format".into(), json!(v));
        }
        if let Some(v) = q.genre.as_deref().filter(|g| {
            g.len() < 40 && g.chars().all(|c| c.is_alphanumeric() || c == ' ' || c == '-')
        }) {
            decl.push_str(",$genre:String");
            args.push_str(",genre:$genre");
            vars.insert("genre".into(), json!(v));
        }
        if let Some(v) = pick(&q.status, &STATUSES) {
            decl.push_str(",$status:MediaStatus");
            args.push_str(",status:$status");
            vars.insert("status".into(), json!(v));
        }
        if let Some(v) = search {
            decl.push_str(",$search:String");
            args.push_str(",search:$search");
            vars.insert("search".into(), json!(v));
        }
        let query = format!(
            "query({decl}){{Page(page:$page,perPage:30){{pageInfo{{hasNextPage}} media({args}){{{CARD}}}}}}}"
        );
        parse_media_page(&self.post_pub(&query, Value::Object(vars)).await?)
    }

    /// Episodes that aired before `now`, newest first.
    pub async fn recent(&self, now: i64, page: u32) -> Result<CardPage, TrackerError> {
        let query = format!(
            "query($now:Int,$page:Int){{Page(page:$page,perPage:40){{pageInfo{{hasNextPage}} airingSchedules(airingAt_lesser:$now,sort:TIME_DESC){{episode airingAt media{{{CARD}}}}}}}}}"
        );
        parse_schedule_page(
            &self
                .post_pub(&query, json!({ "now": now, "page": page.max(1) }))
                .await?,
        )
    }

    /// Episodes airing between two moments, soonest first.
    pub async fn schedule(&self, from: i64, to: i64, page: u32) -> Result<CardPage, TrackerError> {
        let query = format!(
            "query($from:Int,$to:Int,$page:Int){{Page(page:$page,perPage:50){{pageInfo{{hasNextPage}} airingSchedules(airingAt_greater:$from,airingAt_lesser:$to,sort:TIME){{episode airingAt media{{{CARD}}}}}}}}}"
        );
        parse_schedule_page(
            &self
                .post_pub(
                    &query,
                    json!({ "from": from, "to": to, "page": page.max(1) }),
                )
                .await?,
        )
    }

    /// Current state of a set of titles, for the release watcher.
    pub async fn statuses(&self, ids: &[u64]) -> Result<Vec<Card>, TrackerError> {
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let query = format!(
            "query($ids:[Int]){{Page(perPage:50){{pageInfo{{hasNextPage}} media(id_in:$ids){{{CARD}}}}}}}"
        );
        let ids: Vec<u64> = ids.iter().copied().take(50).collect();
        // adult titles are filtered from browse lists but a watched one should still report its state
        let body = self
            .post_pub(&query.replace("isAdult\n", ""), json!({ "ids": ids }))
            .await?;
        let page = body
            .pointer("/data/Page/media")
            .and_then(Value::as_array)
            .ok_or(TrackerError::Shape)?;
        // browse lists hide adult titles, but one the user is waiting on should still report its state
        Ok(page
            .iter()
            .filter_map(|m| {
                let mut m = m.clone();
                m["isAdult"] = json!(false);
                parse_card(&m)
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_has_dates_and_hides_adult() {
        let ok = json!({"id":1,"type":"ANIME","title":{"romaji":"A","english":null},"coverImage":{"large":"u"},"format":"TV","episodes":12,"status":"RELEASING",
            "averageScore":80,"genres":["Action"],"isAdult":false,"nextAiringEpisode":{"episode":3,"airingAt":1000},"startDate":{"year":2026,"month":4,"day":5}});
        let c = parse_card(&ok).unwrap();
        assert_eq!(
            (
                c.media.title.as_str(),
                c.start.as_deref(),
                c.next_airing.as_ref().map(|n| n.episode)
            ),
            ("A", Some("2026-04-05"), Some(3))
        );
        let mut adult = ok.clone();
        adult["isAdult"] = json!(true);
        assert!(parse_card(&adult).is_none());
        let partial = json!({"id":2,"type":"ANIME","title":{"romaji":"B"},"startDate":{"year":2027,"month":null,"day":null}});
        assert_eq!(parse_card(&partial).unwrap().start.as_deref(), Some("2027"));
    }

    #[test]
    fn schedule_rows_carry_the_episode() {
        let body = json!({"data":{"Page":{"pageInfo":{"hasNextPage":true},"airingSchedules":[
            {"episode":5,"airingAt":900,"media":{"id":1,"title":{"romaji":"A"}}},
            {"episode":5,"airingAt":900,"media":{"id":1,"title":{"romaji":"A"}}},
            {"episode":2,"airingAt":800,"media":{"id":2,"title":{"romaji":"B"},"isAdult":true}}]}}});
        let p = parse_schedule_page(&body).unwrap();
        assert!(p.has_next);
        assert_eq!(p.cards.len(), 1, "duplicates and adult titles drop out");
        assert_eq!(
            (p.cards[0].aired_episode, p.cards[0].aired_at),
            (Some(5), Some(900))
        );
    }
}
