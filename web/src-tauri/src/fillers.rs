//! Filler and recap labels for anime episodes, from Jikan (the public MyAnimeList API). Only the MyAnimeList id
//! is sent. Results are cached in the store for a week. Any failure gives no labels, and nothing is shown for it.

use koma_store::Store;
use std::time::Duration;
use tauri::Manager;

const BASE: &str = "https://api.jikan.moe/v4/anime";
const CACHE_PREFIX: &str = "filler.";
const WEEK_SECS: u64 = 7 * 24 * 3600;
/// Jikan allows about 3 requests a second and 60 a minute. A second between pages stays well under both.
const PAGE_GAP: Duration = Duration::from_millis(1000);
const RETRY_WAIT: Duration = Duration::from_millis(1500);
/// 100 episodes a page, so this covers 3000 episodes. Anything longer keeps what it has.
const MAX_PAGES: u32 = 30;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EpFlag {
    pub number: u32,
    pub filler: bool,
    pub recap: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Cached {
    at: u64,
    eps: Vec<EpFlag>,
}

/// The flags on one page of Jikan's episode list, and whether another page follows.
pub fn parse_page(v: &serde_json::Value) -> (Vec<EpFlag>, bool) {
    let eps = v["data"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| {
                    let number = u32::try_from(x["mal_id"].as_u64()?).ok()?;
                    if number == 0 {
                        return None;
                    }
                    Some(EpFlag {
                        number,
                        filler: x["filler"].as_bool().unwrap_or(false),
                        recap: x["recap"].as_bool().unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let more = v["pagination"]["has_next_page"].as_bool().unwrap_or(false);
    (eps, more)
}

/// Whether a cached copy is still fresh at `now` (unix seconds).
fn fresh(at: u64, now: u64) -> bool {
    now.saturating_sub(at) < WEEK_SECS
}

async fn get_json(client: &reqwest::Client, url: &str) -> Option<serde_json::Value> {
    for attempt in 0..2 {
        let r = client
            .get(url)
            .timeout(Duration::from_secs(8))
            .send()
            .await
            .ok()?;
        if r.status().as_u16() == 429 && attempt == 0 {
            tokio::time::sleep(RETRY_WAIT).await;
            continue;
        }
        if !r.status().is_success() {
            return None;
        }
        return r.json::<serde_json::Value>().await.ok();
    }
    None
}

/// Every episode's flags for a MyAnimeList id. None when the first page can't be read at all.
/// The flags, and whether every page arrived.
async fn fetch_all(mal_id: u64) -> Option<(Vec<EpFlag>, bool)> {
    let client = reqwest::Client::new();
    let mut out = Vec::new();
    for page in 1..=MAX_PAGES {
        let url = format!("{BASE}/{mal_id}/episodes?page={page}");
        let Some(v) = get_json(&client, &url).await else {
            if page == 1 {
                return None;
            }
            return Some((out, false));
        };
        let (eps, more) = parse_page(&v);
        out.extend(eps);
        if !more {
            break;
        }
        tokio::time::sleep(PAGE_GAP).await;
    }
    Some((out, true))
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Filler and recap flags for an anime's episodes. Empty when unknown or when the lookup fails.
#[tauri::command]
pub async fn anime_fillers(app: tauri::AppHandle, mal_id: u64) -> Vec<EpFlag> {
    if mal_id == 0 {
        return vec![];
    }
    let key = format!("{CACHE_PREFIX}{mal_id}");
    let db = app.state::<Store>();
    let cached: Option<Cached> = db
        .get(&key)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok());
    let now = unix_now();
    if let Some(c) = &cached {
        if fresh(c.at, now) {
            return c.eps.clone();
        }
    }
    match fetch_all(mal_id).await {
        Some((eps, true)) => {
            if let Ok(body) = serde_json::to_string(&Cached { at: now, eps: eps.clone() }) {
                let _ = db.set(&key, &body);
            }
            eps
        }
        // part of a long show: an older full copy is better, and a partial one is never kept
        Some((eps, false)) => cached.map(|c| c.eps).unwrap_or(eps),
        None => cached.map(|c| c.eps).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_flags_and_pagination() {
        let v = json!({
            "pagination": { "last_visible_page": 2, "has_next_page": true },
            "data": [
                { "mal_id": 1, "title": "Pilot", "filler": false, "recap": false },
                { "mal_id": 2, "title": "Gone", "filler": true, "recap": false },
                { "mal_id": 3, "title": "Recap", "filler": false, "recap": true }
            ]
        });
        let (eps, more) = parse_page(&v);
        assert!(more);
        assert_eq!(
            eps,
            vec![
                EpFlag { number: 1, filler: false, recap: false },
                EpFlag { number: 2, filler: true, recap: false },
                EpFlag { number: 3, filler: false, recap: true },
            ]
        );
    }

    #[test]
    fn last_page_stops_paging() {
        let v = json!({ "pagination": { "has_next_page": false }, "data": [{ "mal_id": 9 }] });
        let (eps, more) = parse_page(&v);
        assert!(!more);
        assert_eq!(eps, vec![EpFlag { number: 9, filler: false, recap: false }]);
    }

    #[test]
    fn missing_fields_do_not_break_the_page() {
        let v = json!({ "data": [
            { "title": "no number" },
            { "mal_id": 0, "filler": true },
            { "mal_id": "7" },
            { "mal_id": 4, "filler": "yes" }
        ] });
        let (eps, more) = parse_page(&v);
        assert!(!more);
        assert_eq!(eps, vec![EpFlag { number: 4, filler: false, recap: false }]);
    }

    #[test]
    fn a_bad_body_gives_nothing() {
        let (eps, more) = parse_page(&json!({ "error": "Not found" }));
        assert!(eps.is_empty());
        assert!(!more);
    }

    #[test]
    fn cache_is_fresh_for_a_week_only() {
        assert!(fresh(1000, 1000 + WEEK_SECS - 1));
        assert!(!fresh(1000, 1000 + WEEK_SECS));
        // a clock that went backwards must not look expired forever
        assert!(fresh(2000, 1000));
    }

    #[test]
    fn cached_copy_round_trips() {
        let c = Cached { at: 5, eps: vec![EpFlag { number: 3, filler: true, recap: false }] };
        let s = serde_json::to_string(&c).unwrap();
        let back: Cached = serde_json::from_str(&s).unwrap();
        assert_eq!(back.at, 5);
        assert_eq!(back.eps, c.eps);
    }
}
