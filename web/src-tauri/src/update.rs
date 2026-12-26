//! Once a day, asks GitHub for the latest Koma release and says whether it is newer. Nothing is downloaded
//! or installed, and the request carries no account or machine details. A setting turns it off.
use koma_store::Store;
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::State;

const LATEST_API: &str = "https://api.github.com/repos/Starmarine06/koma/releases/latest";
const RELEASE_PAGE: &str = "https://github.com/Starmarine06/koma/releases/";
const DAY: i64 = 86_400;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Latest {
    pub version: String,
    pub url: String,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct UpdateStatus {
    pub enabled: bool,
    pub current: String,
    pub latest: Option<Latest>,
    pub newer: bool,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
}

/// `v1.2.3-rc.1` becomes `([1, 2, 3], false)`. A release without a suffix sorts above its pre-releases.
pub fn parse_version(v: &str) -> Option<([u64; 3], bool)> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let end = v.find(['-', '+']).unwrap_or(v.len());
    let release = !v[end..].starts_with('-');
    let parts: Vec<u64> = v[..end].split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    let mut nums = [0u64; 3];
    nums[..parts.len()].copy_from_slice(&parts);
    Some((nums, release))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

fn valid_page(url: &str) -> bool {
    url.starts_with(RELEASE_PAGE) && url.len() <= 300 && !url.chars().any(char::is_control)
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

async fn fetch_latest() -> Result<Latest, String> {
    let client = reqwest::Client::builder()
        .user_agent("Koma update check")
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;
    let res = client
        .get(LATEST_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(format!("GitHub answered {}", res.status()));
    }
    let rel: Release = res.json().await.map_err(|e| e.to_string())?;
    if !valid_page(&rel.html_url) || parse_version(&rel.tag_name).is_none() {
        return Err("unexpected release data".into());
    }
    Ok(Latest { version: rel.tag_name.trim_start_matches(['v', 'V']).to_string(), url: rel.html_url })
}

/// What to show. Asks GitHub only when the last try was more than a day ago (or the clock went back).
/// The try counts even when it fails, so an offline PC doesn't retry on every start.
pub async fn status(db: &Store) -> UpdateStatus {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let enabled = db.get("update_check").ok().flatten().as_deref() != Some("0");
    if !enabled {
        return UpdateStatus { enabled, current, latest: None, newer: false };
    }
    let last: i64 = db.get("update_checked").ok().flatten().and_then(|v| v.parse().ok()).unwrap_or(0);
    let t = now();
    if t - last >= DAY || t < last {
        let _ = db.set("update_checked", &t.to_string());
        if let Ok(latest) = fetch_latest().await
            && let Ok(json) = serde_json::to_string(&latest)
        {
            let _ = db.set("update_latest", &json);
        }
    }
    let latest = db
        .get("update_latest")
        .ok()
        .flatten()
        .and_then(|j| serde_json::from_str::<Latest>(&j).ok())
        .filter(|l| valid_page(&l.url));
    let newer = latest.as_ref().is_some_and(|l| is_newer(&l.version, &current));
    UpdateStatus { enabled, current, latest, newer }
}

#[tauri::command]
pub async fn update_status(db: State<'_, Store>) -> Result<UpdateStatus, String> {
    Ok(status(&db).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_means_a_higher_release() {
        assert!(is_newer("0.3.0", "0.2.0"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(is_newer("0.10.0", "0.9.9"), "numbers compare as numbers, not text");
        assert!(is_newer("0.2.1", "0.2.0"));
        assert!(is_newer("0.2", "0.1.9"), "a short version pads with zeros");
        assert!(!is_newer("0.2.0", "0.2.0"));
        assert!(!is_newer("0.1.0", "0.2.0"));
    }

    #[test]
    fn pre_releases_sit_below_their_release() {
        assert!(is_newer("0.2.1-rc1", "0.2.0"));
        assert!(!is_newer("0.2.0-rc1", "0.2.0"));
        assert!(is_newer("0.2.0", "0.2.0-rc1"));
        assert!(!is_newer("0.2.0-rc1", "0.2.0-rc2"), "two pre-releases of one version don't count as newer");
    }

    #[test]
    fn garbage_is_never_newer() {
        assert!(!is_newer("latest", "0.2.0"));
        assert!(!is_newer("1.2.3.4", "0.2.0"));
        assert!(!is_newer("", "0.2.0"));
        assert_eq!(parse_version("x.y"), None);
    }

    #[test]
    fn only_release_pages_are_linked() {
        assert!(valid_page("https://github.com/Starmarine06/koma/releases/tag/v0.3.0"));
        assert!(!valid_page("https://github.com/someone/else/releases/tag/v9"));
        assert!(!valid_page("https://evil.example/releases/"));
    }
}
