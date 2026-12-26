//! Browsing by season and by what just aired, plus the watch list that tells you when a title is fully out.
use koma_store::Store;
use koma_store::watch::{Note, WatchRow};
use koma_tracker::AniList;
use koma_tracker::discover::{Card, CardPage, FindQuery, SeasonQuery};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_notification::NotificationExt;

type Tracker<'a> = State<'a, AniList>;
type Db<'a> = State<'a, Store>;

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[tauri::command]
pub async fn browse_season(al: Tracker<'_>, query: SeasonQuery) -> Result<CardPage, String> {
    al.season(&query).await.map_err(|e| e.to_string())
}

/// Search with filters (genre, year, format, status, sort) for anime or manga, paged.
#[tauri::command]
pub async fn browse_find(al: Tracker<'_>, query: FindQuery) -> Result<CardPage, String> {
    al.find(&query).await.map_err(|e| e.to_string())
}

/// Episodes that aired in the last days, newest first.
#[tauri::command]
pub async fn browse_recent(al: Tracker<'_>, page: Option<u32>) -> Result<CardPage, String> {
    al.recent(now(), page.unwrap_or(1))
        .await
        .map_err(|e| e.to_string())
}

/// What airs between two moments (epoch seconds), soonest first. The window is capped at two weeks.
#[tauri::command]
pub async fn browse_schedule(
    al: Tracker<'_>,
    from: i64,
    to: i64,
    page: Option<u32>,
) -> Result<CardPage, String> {
    let to = to.min(from + 14 * 86_400);
    if to <= from {
        return Ok(CardPage::default());
    }
    al.schedule(from, to, page.unwrap_or(1))
        .await
        .map_err(|e| e.to_string())
}

/// Current state of many titles at once (for the status tags on cards). Asks AniList in batches of 50.
#[tauri::command]
pub async fn card_info(al: Tracker<'_>, ids: Vec<u64>) -> Result<Vec<Card>, String> {
    let mut out = vec![];
    for chunk in ids.chunks(50).take(4) {
        out.extend(al.statuses(chunk).await.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// Episodes already out, given what AniList knows now.
fn aired(c: &Card) -> u32 {
    match (&c.next_airing, c.status.as_deref()) {
        (Some(n), _) => n.episode.saturating_sub(1),
        (None, Some("FINISHED")) => c.episodes.or(c.chapters).unwrap_or(0),
        _ => 0,
    }
}

#[tauri::command]
pub async fn watch_add(
    al: Tracker<'_>,
    db: Db<'_>,
    media_id: u64,
    kind: String,
    title: String,
    cover: Option<String>,
    mode: Option<String>,
) -> Result<WatchRow, String> {
    if kind != "anime" && kind != "manga" {
        return Err("kind must be anime or manga".into());
    }
    let mode = match mode.as_deref() {
        Some("episodes") => "episodes",
        _ => "finished",
    };
    let card = al
        .statuses(&[media_id])
        .await
        .ok()
        .and_then(|v| v.into_iter().next());
    let status = card.as_ref().and_then(|c| c.status.clone());
    let done = status.as_deref() == Some("FINISHED");
    let row = WatchRow {
        media_id,
        kind,
        title,
        cover,
        mode: mode.into(),
        last_episode: card.as_ref().map(aired).unwrap_or(0),
        next_at: card
            .as_ref()
            .and_then(|c| c.next_airing.as_ref().map(|n| n.at)),
        status,
        added: now(),
        // already complete: nothing to wait for, the page says so instead of sending a note
        done,
    };
    db.watch_add(&row).map_err(|e| e.to_string())?;
    // the upsert keeps `done` from earlier, so write the fresh state
    db.watch_update(
        media_id,
        &row.kind,
        row.status.as_deref(),
        row.last_episode,
        row.next_at,
        done,
    )
    .map_err(|e| e.to_string())?;
    db.watch_get(media_id, &row.kind)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "not saved".into())
}

#[tauri::command]
pub fn watch_remove(db: Db<'_>, media_id: u64, kind: String) -> Result<(), String> {
    // someone who unfollows a show doesn't want it followed again behind their back
    remember(&db, "autofollow_skip", &format!("{kind}:{media_id}"), 400);
    db.watch_remove(media_id, &kind).map_err(|e| e.to_string())
}

/// A small remembered list in settings (newest last, capped so it never grows).
fn remember(db: &Store, key: &str, item: &str, cap: usize) {
    let mut v: Vec<String> = db.get(key).ok().flatten().unwrap_or_default().lines().map(str::to_owned).filter(|l| !l.is_empty() && l != item).collect();
    v.push(item.to_owned());
    if v.len() > cap {
        v.drain(..v.len() - cap);
    }
    let _ = db.set(key, &v.join("\n"));
}
fn remembered(db: &Store, key: &str, item: &str) -> bool {
    db.get(key).ok().flatten().unwrap_or_default().lines().any(|l| l == item)
}

/// Called as episodes are watched: once someone is a couple of episodes into a show that is still airing, follow it
/// for new episodes. Returns true when it started following (so the app can say so).
#[tauri::command]
pub async fn auto_follow(al: Tracker<'_>, db: Db<'_>, media_id: u64, title: String, cover: Option<String>, progress: u32) -> Result<bool, String> {
    if progress < 2 || remembered(&db, "autofollow_skip", &format!("anime:{media_id}")) {
        return Ok(false);
    }
    if db.watch_get(media_id, "anime").map_err(|e| e.to_string())?.is_some() {
        return Ok(false);
    }
    let Some(card) = al.statuses(&[media_id]).await.ok().and_then(|v| v.into_iter().next()) else { return Ok(false) };
    if card.status.as_deref() != Some("RELEASING") {
        return Ok(false);
    }
    let row = WatchRow {
        media_id,
        kind: "anime".into(),
        title,
        cover,
        mode: "episodes".into(),
        last_episode: aired(&card),
        next_at: card.next_airing.as_ref().map(|n| n.at),
        status: card.status.clone(),
        added: now(),
        done: false,
    };
    db.watch_add(&row).map_err(|e| e.to_string())?;
    db.watch_update(media_id, "anime", row.status.as_deref(), row.last_episode, row.next_at, false).map_err(|e| e.to_string())?;
    Ok(true)
}

#[tauri::command]
pub fn watch_get(db: Db<'_>, media_id: u64, kind: String) -> Result<Option<WatchRow>, String> {
    db.watch_get(media_id, &kind).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn watch_list(db: Db<'_>) -> Result<Vec<WatchRow>, String> {
    db.watch_list().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn notes_list(db: Db<'_>) -> Result<Vec<Note>, String> {
    db.notes().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn notes_seen(db: Db<'_>) -> Result<(), String> {
    db.notes_seen().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn notes_clear(db: Db<'_>) -> Result<(), String> {
    db.notes_clear().map_err(|e| e.to_string())
}

/// What to tell the user after comparing a row with the latest card, and the row's new state.
#[derive(Debug, PartialEq)]
pub struct Outcome {
    pub note: Option<(String, String)>,
    pub status: Option<String>,
    pub last_episode: u32,
    pub next_at: Option<i64>,
    pub done: bool,
}

pub fn decide(row: &WatchRow, card: &Card) -> Outcome {
    let status = card.status.clone();
    let now_aired = aired(card).max(row.last_episode);
    let next_at = card.next_airing.as_ref().map(|n| n.at);
    let unit = if row.kind == "manga" {
        "chapter"
    } else {
        "episode"
    };
    let finished = status.as_deref() == Some("FINISHED");
    let cancelled = status.as_deref() == Some("CANCELLED");
    let mut done = row.done;
    let mut note = None;
    if !row.done {
        if finished {
            let total = card.episodes.or(card.chapters);
            let body = match total {
                Some(n) => format!("All {n} {unit}s are out. Ready to watch."),
                None => "It has finished releasing. Ready to watch.".into(),
            };
            note = Some((format!("{} is fully released", row.title), body));
            done = true;
        } else if cancelled {
            note = Some((
                format!("{} was cancelled", row.title),
                "It will not be released any further.".into(),
            ));
            done = true;
        } else if row.mode == "episodes" && now_aired > row.last_episode {
            let body = if now_aired - row.last_episode == 1 {
                format!("{} {} is out.", unit, now_aired)
            } else {
                format!("{unit}s {}–{} are out.", row.last_episode + 1, now_aired)
            };
            note = Some((format!("New {unit}: {}", row.title), body));
        }
    }
    Outcome {
        note,
        status,
        last_episode: now_aired,
        next_at,
        done,
    }
}

fn notify(app: &AppHandle, db: &Store, title: &str, body: &str, row: &WatchRow) {
    notify_for(app, db, title, body, row.media_id, &row.kind);
}

fn notify_for(app: &AppHandle, db: &Store, title: &str, body: &str, media_id: u64, kind: &str) {
    let _ = db.note_add(title, body, Some(media_id), Some(kind));
    if db.get("notify").ok().flatten().as_deref() != Some("0") {
        let _ = app.notification().builder().title(title).body(body).show();
    }
    let _ = app.emit("koma-notes", ());
}

/// Checks every title that is still being waited on. Returns how many notes went out.
pub async fn check_watch(app: &AppHandle) -> usize {
    let db = app.state::<Store>();
    let al = app.state::<AniList>();
    let Ok(rows) = db.watch_list() else { return 0 };
    let live: Vec<&WatchRow> = rows.iter().filter(|r| !r.done).collect();
    let mut sent = 0;
    for chunk in live.chunks(50) {
        let ids: Vec<u64> = chunk.iter().map(|r| r.media_id).collect();
        let Ok(cards) = al.statuses(&ids).await else {
            continue;
        };
        for row in chunk {
            let Some(card) = cards.iter().find(|c| c.media.id == row.media_id) else {
                continue;
            };
            let out = decide(row, card);
            let _ = db.watch_update(
                row.media_id,
                &row.kind,
                out.status.as_deref(),
                out.last_episode,
                out.next_at,
                out.done,
            );
            if let Some((t, b)) = out.note {
                notify(app, &db, &t, &b, row);
                sent += 1;
            }
        }
    }
    if sent > 0 {
        let _ = app.emit("koma-watch", ());
    }
    sent
}


/// Reminders that come from what the user is doing, not from a follow they set up:
/// a plan-to-watch (or opened) show that now has enough episodes out to start, and a show they follow that they've fallen behind on.
/// Reads the recommender's cached list (so it needs no sign-in of its own) and asks AniList for fresh airing numbers.
pub async fn nudge_check(app: &AppHandle) -> usize {
    let db = app.state::<Store>();
    let al = app.state::<AniList>();
    let dir = crate::data_dir(app);
    let cache = dir.join("reco_cache.json");
    let Some((_, _, inputs)) = tauri::async_runtime::spawn_blocking(move || crate::read_cache(&cache)).await.ok().flatten() else { return 0 };
    let sig = crate::signals_load(app);
    let in_list: std::collections::HashMap<u64, &koma_tracker::reco::Seen> = inputs.seen.iter().map(|s| (s.item.id, s)).collect();
    // who could be worth a reminder: airing shows that are planned, opened from a suggestion, or being followed
    let mut ids: Vec<u64> = inputs.seen.iter().filter(|s| s.item.airing == "RELEASING" && matches!(s.status.as_str(), "PLANNING" | "CURRENT")).map(|s| s.item.id).collect();
    ids.extend(sig.opened.iter().copied().filter(|i| !in_list.contains_key(i)));
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return 0;
    }
    // AniList takes at most 50 ids a request. Every id is checked, in batches, so none is dropped.
    let mut cards = Vec::new();
    for chunk in ids.chunks(50) {
        if let Ok(c) = al.statuses(chunk).await {
            cards.extend(c);
        }
    }
    if cards.is_empty() {
        return 0;
    }
    let week = now() / (7 * 86_400);
    let mut sent = 0;
    for c in cards.iter().filter(|c| c.status.as_deref() == Some("RELEASING")) {
        if sent >= 3 {
            break;
        }
        let id = c.media.id;
        let out = aired(c);
        let seen = in_list.get(&id);
        let planned_or_new = seen.map(|s| s.status == "PLANNING").unwrap_or(true);
        if planned_or_new && out >= 3 && !remembered(&db, "nudged", &format!("start:{id}")) {
            remember(&db, "nudged", &format!("start:{id}"), 300);
            notify_for(app, &db, &format!("{} has {out} episodes out", c.media.title), "Enough to tell whether it's for you. Good time to start.", id, "anime");
            sent += 1;
        } else if let Some(s) = seen.filter(|s| s.status == "CURRENT") {
            // once a week at most
            let behind = out.saturating_sub(s.progress);
            let key = format!("behind:{id}:{week}");
            if behind >= 2 && !remembered(&db, "nudged", &key) {
                remember(&db, "nudged", &key, 300);
                notify_for(app, &db, &format!("{behind} episodes behind on {}", c.media.title), &format!("You're on episode {}, episode {out} is out.", s.progress), id, "anime");
                sent += 1;
            }
        }
    }
    if sent > 0 {
        let _ = app.emit("koma-notes", ());
    }
    sent
}

#[tauri::command]
pub async fn watch_check_now(app: AppHandle) -> Result<usize, String> {
    Ok(check_watch(&app).await)
}

/// Starts the background check: shortly after launch, then every half hour while the app is open.
pub fn start_watcher(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(20)).await;
        loop {
            check_watch(&app).await;
            nudge_check(&app).await;
            tokio::time::sleep(Duration::from_secs(30 * 60)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use koma_core::{Media, MediaKind};
    use koma_tracker::NextAiring;

    fn row(mode: &str, last: u32) -> WatchRow {
        WatchRow {
            media_id: 1,
            kind: "anime".into(),
            title: "Show".into(),
            cover: None,
            mode: mode.into(),
            status: None,
            last_episode: last,
            next_at: None,
            added: 0,
            done: false,
        }
    }

    fn card(status: &str, next: Option<u32>, episodes: Option<u32>) -> Card {
        Card {
            media: Media {
                id: 1,
                kind: MediaKind::Anime,
                title: "Show".into(),
                cover_url: None,
            },
            format: None,
            episodes,
            chapters: None,
            status: Some(status.into()),
            score: None,
            genres: vec![],
            next_airing: next.map(|e| NextAiring {
                episode: e,
                at: 5000,
            }),
            start: None,
            aired_episode: None,
            aired_at: None,
        }
    }

    #[test]
    fn waits_quietly_while_releasing() {
        let o = decide(&row("finished", 0), &card("RELEASING", Some(4), Some(12)));
        assert!(o.note.is_none() && !o.done);
        assert_eq!((o.last_episode, o.next_at), (3, Some(5000)));
    }

    #[test]
    fn tells_you_once_when_finished() {
        let o = decide(&row("finished", 3), &card("FINISHED", None, Some(12)));
        let (t, b) = o.note.unwrap();
        assert_eq!(t, "Show is fully released");
        assert!(b.contains("12"));
        assert!(o.done);
        let mut already = row("finished", 12);
        already.done = true;
        assert!(
            decide(&already, &card("FINISHED", None, Some(12)))
                .note
                .is_none(),
            "a finished one stays quiet"
        );
    }

    #[test]
    fn episode_mode_reports_new_episodes_only() {
        assert!(
            decide(&row("episodes", 3), &card("RELEASING", Some(4), None))
                .note
                .is_none()
        );
        let o = decide(&row("episodes", 3), &card("RELEASING", Some(5), None));
        assert_eq!(o.note.unwrap().1, "episode 4 is out.");
        let o = decide(&row("episodes", 3), &card("RELEASING", Some(7), None));
        assert_eq!(o.note.unwrap().1, "episodes 4–6 are out.");
        assert!(
            decide(&row("finished", 3), &card("RELEASING", Some(7), None))
                .note
                .is_none(),
            "finished mode ignores single episodes"
        );
    }

    #[test]
    fn cancelled_ends_the_wait() {
        let o = decide(&row("finished", 0), &card("CANCELLED", None, None));
        assert!(o.done && o.note.unwrap().0.contains("cancelled"));
    }
}
