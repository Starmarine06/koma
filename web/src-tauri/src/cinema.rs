//! Films and series: metadata from Cinemeta (keyless), plus the local diary, ratings, watchlist and lists.
use koma_store::Store;
use koma_store::films::{DiaryEntry, Film, FilmList, FilmMeta, FilmPatch, FilmStats};
use serde::Serialize;
use serde_json::Value;
use std::sync::OnceLock;
use tauri::{Emitter, State};

type Db<'a> = State<'a, Store>;

const BASE: &str = "https://v3-cinemeta.strem.io";

fn http() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Koma")
            .timeout(std::time::Duration::from_secs(20))
            .build()
            .unwrap()
    })
}

async fn fetch(path: &str) -> Result<Value, String> {
    let r = http()
        .get(format!("{BASE}/{path}"))
        .send()
        .await
        .map_err(|e| format!("Could not reach the film catalogue: {e}"))?;
    if !r.status().is_success() {
        return Err(format!("The film catalogue answered {}", r.status()));
    }
    r.json().await.map_err(|e| e.to_string())
}

fn kind_ok(k: &str) -> Result<&str, String> {
    match k {
        "movie" | "series" => Ok(k),
        _ => Err("kind must be movie or series".into()),
    }
}

fn imdb_ok(id: &str) -> Result<&str, String> {
    if id.len() > 3
        && id.len() < 14
        && id.starts_with("tt")
        && id[2..].bytes().all(|b| b.is_ascii_digit())
    {
        Ok(id)
    } else {
        Err("not an IMDb id".into())
    }
}

fn year_of(m: &Value) -> Option<String> {
    let s = m
        .get("year")
        .and_then(Value::as_str)
        .or_else(|| m.get("releaseInfo").and_then(Value::as_str))?;
    let y: String = s.chars().take(4).collect();
    (y.len() == 4 && y.bytes().all(|b| b.is_ascii_digit())).then_some(y)
}

fn poster_of(m: &Value, id: &str) -> Option<String> {
    m.get("poster")
        .and_then(Value::as_str)
        .map(|p| p.replace("/poster/small/", "/poster/medium/"))
        .or_else(|| {
            Some(format!(
                "https://images.metahub.space/poster/medium/{id}/img"
            ))
        })
}

/// "148 min" or "1h 52min" to minutes.
fn minutes_of(s: &str) -> Option<u32> {
    let mut total = 0u32;
    let mut num = String::new();
    let mut seen = false;
    for c in s.chars() {
        if c.is_ascii_digit() {
            num.push(c);
        } else if !num.is_empty() {
            let n: u32 = num.parse().ok()?;
            num.clear();
            if c == 'h' {
                total += n * 60
            } else {
                total += n
            }
            seen = true;
        }
    }
    if !num.is_empty() {
        total += num.parse::<u32>().ok()?;
        seen = true;
    }
    seen.then_some(total)
}

pub fn meta_from(v: &Value, kind: &str) -> Option<FilmMeta> {
    let id = v
        .get("imdb_id")
        .or_else(|| v.get("id"))
        .and_then(Value::as_str)?;
    imdb_ok(id).ok()?;
    Some(FilmMeta {
        imdb: id.to_owned(),
        kind: kind.to_owned(),
        title: v.get("name").and_then(Value::as_str)?.to_owned(),
        year: year_of(v),
        poster: poster_of(v, id),
        runtime: v
            .get("runtime")
            .and_then(Value::as_str)
            .and_then(minutes_of),
        genres: v
            .get("genres")
            .or_else(|| v.get("genre"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|g| g.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default(),
    })
}

/// A browse tile: the title plus how you have marked it.
#[derive(Serialize)]
pub struct Tile {
    #[serde(flatten)]
    meta: FilmMeta,
    watched: bool,
    liked: bool,
    watchlist: bool,
    rating: Option<f64>,
}

fn tile(store: &Store, m: FilmMeta) -> Tile {
    let f = store.film_get(&m.imdb).ok().flatten();
    Tile {
        watched: f.as_ref().is_some_and(|f| f.watched),
        liked: f.as_ref().is_some_and(|f| f.liked),
        watchlist: f.as_ref().is_some_and(|f| f.watchlist),
        rating: f.and_then(|f| f.rating),
        meta: m,
    }
}

fn path_part(s: &str) -> String {
    urlencoding::encode(s.trim()).into_owned()
}

/// Browse or search. `catalog` is `top` (popular) or `year` (newest first); `genre` and `skip` page and filter.
#[tauri::command]
pub async fn film_browse(
    db: Db<'_>,
    kind: String,
    catalog: Option<String>,
    genre: Option<String>,
    search: Option<String>,
    skip: Option<u32>,
) -> Result<Vec<Tile>, String> {
    let kind = kind_ok(&kind)?;
    let cat = match catalog.as_deref() {
        Some("year") => "year",
        _ => "top",
    };
    let mut extras: Vec<String> = Vec::new();
    if let Some(q) = search.as_deref().filter(|q| !q.trim().is_empty()) {
        extras.push(format!("search={}", path_part(q)));
    } else {
        if let Some(g) = genre.as_deref().filter(|g| {
            !g.is_empty()
                && g.len() < 30
                && g.chars()
                    .all(|c| c.is_alphanumeric() || c == '-' || c == ' ')
        }) {
            extras.push(format!("genre={}", path_part(g)));
        }
        if let Some(s) = skip.filter(|s| *s > 0 && *s < 5000) {
            extras.push(format!("skip={s}"));
        }
    }
    let tail = if extras.is_empty() {
        String::new()
    } else {
        format!("/{}", extras.join("&"))
    };
    let body = fetch(&format!("catalog/{kind}/{cat}{tail}.json")).await?;
    let metas = body
        .get("metas")
        .and_then(Value::as_array)
        .ok_or("unexpected answer from the film catalogue")?;
    Ok(metas
        .iter()
        .filter_map(|m| meta_from(m, kind))
        .map(|m| tile(&db, m))
        .collect())
}

#[derive(Serialize)]
pub struct Episode {
    season: u32,
    number: u32,
    title: String,
    released: Option<String>,
    thumbnail: Option<String>,
}

#[derive(Serialize)]
pub struct FilmDetail {
    #[serde(flatten)]
    film: Film,
    description: Option<String>,
    imdb_rating: Option<String>,
    cast: Vec<String>,
    director: Vec<String>,
    background: Option<String>,
    released: Option<String>,
    status: Option<String>,
    trailer: Option<String>,
    episodes: Vec<Episode>,
    diary: Vec<DiaryEntry>,
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

#[tauri::command]
pub async fn film_detail(db: Db<'_>, imdb: String, kind: String) -> Result<FilmDetail, String> {
    let kind = kind_ok(&kind)?;
    let imdb = imdb_ok(&imdb)?;
    let body = fetch(&format!("meta/{kind}/{imdb}.json")).await?;
    let m = body
        .get("meta")
        .ok_or("this title is not in the catalogue")?;
    let meta = meta_from(m, kind).ok_or("this title is not in the catalogue")?;
    db.film_upsert(&meta).map_err(|e| e.to_string())?;
    let film = db
        .film_get(imdb)
        .map_err(|e| e.to_string())?
        .unwrap_or(Film {
            meta,
            ..Default::default()
        });
    let mut episodes: Vec<Episode> = m
        .get("videos")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    Some(Episode {
                        season: e.get("season").and_then(Value::as_u64)? as u32,
                        number: e
                            .get("number")
                            .or_else(|| e.get("episode"))
                            .and_then(Value::as_u64)? as u32,
                        title: e
                            .get("name")
                            .or_else(|| e.get("title"))
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned(),
                        released: e
                            .get("released")
                            .and_then(Value::as_str)
                            .map(|s| s.chars().take(10).collect()),
                        thumbnail: e
                            .get("thumbnail")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    episodes.sort_by_key(|e| (e.season == 0, e.season, e.number));
    let trailer = m
        .get("trailerStreams")
        .and_then(Value::as_array)
        .and_then(|a| a.iter().find_map(|t| t.get("ytId").and_then(Value::as_str)))
        .map(str::to_owned);
    let diary = db
        .diary_list(None)
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|d| d.film.imdb == imdb)
        .collect();
    Ok(FilmDetail {
        film,
        description: m
            .get("description")
            .and_then(Value::as_str)
            .map(str::to_owned),
        imdb_rating: m
            .get("imdbRating")
            .and_then(Value::as_str)
            .map(str::to_owned),
        cast: strings(m.get("cast")),
        director: strings(m.get("director")),
        background: m
            .get("background")
            .and_then(Value::as_str)
            .map(str::to_owned),
        released: m
            .get("released")
            .and_then(Value::as_str)
            .map(|s| s.chars().take(10).collect()),
        status: m.get("status").and_then(Value::as_str).map(str::to_owned),
        trailer,
        episodes,
        diary,
    })
}

#[tauri::command]
pub fn film_set(db: Db<'_>, meta: FilmMeta, patch: FilmPatch) -> Result<Film, String> {
    imdb_ok(&meta.imdb)?;
    kind_ok(&meta.kind)?;
    db.film_upsert(&meta).map_err(|e| e.to_string())?;
    db.film_patch(&meta.imdb, &patch)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "not saved".into())
}

fn date_ok(d: &str) -> bool {
    let b = d.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && d.chars()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

#[tauri::command]
pub fn film_log(
    db: Db<'_>,
    meta: FilmMeta,
    watched_on: String,
    rating: Option<f64>,
    rewatch: bool,
    review: Option<String>,
    tags: Option<String>,
) -> Result<i64, String> {
    imdb_ok(&meta.imdb)?;
    kind_ok(&meta.kind)?;
    if !date_ok(&watched_on) {
        return Err("the date should look like 2026-04-05".into());
    }
    db.film_upsert(&meta).map_err(|e| e.to_string())?;
    db.diary_add(
        &meta.imdb,
        &watched_on,
        rating,
        rewatch,
        review.as_deref(),
        tags.as_deref(),
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn film_diary(db: Db<'_>, year: Option<String>) -> Result<Vec<DiaryEntry>, String> {
    db.diary_list(year.as_deref()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn film_diary_remove(db: Db<'_>, id: i64) -> Result<(), String> {
    db.diary_remove(id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn film_shelf(db: Db<'_>, filter: String, kind: Option<String>) -> Result<Vec<Film>, String> {
    db.films_where(&filter, kind.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn film_stats(db: Db<'_>, year: String) -> Result<FilmStats, String> {
    db.film_stats(&year).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn film_lists(db: Db<'_>) -> Result<Vec<FilmList>, String> {
    db.lists().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn film_list_items(db: Db<'_>, id: i64) -> Result<Vec<Film>, String> {
    db.list_items(id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn film_list_create(
    db: Db<'_>,
    name: String,
    description: Option<String>,
) -> Result<i64, String> {
    if name.trim().is_empty() {
        return Err("give the list a name".into());
    }
    db.list_create(&name, description.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn film_list_edit(
    db: Db<'_>,
    id: i64,
    name: Option<String>,
    description: Option<String>,
    delete: Option<bool>,
) -> Result<(), String> {
    if delete == Some(true) {
        return db.list_delete(id).map_err(|e| e.to_string());
    }
    let name = name
        .filter(|n| !n.trim().is_empty())
        .ok_or("give the list a name")?;
    db.list_rename(id, &name, description.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn film_list_toggle(db: Db<'_>, id: i64, meta: FilmMeta, present: bool) -> Result<(), String> {
    imdb_ok(&meta.imdb)?;
    kind_ok(&meta.kind)?;
    if present {
        db.film_upsert(&meta).map_err(|e| e.to_string())?;
        db.list_add(id, &meta.imdb).map_err(|e| e.to_string())
    } else {
        db.list_remove_item(id, &meta.imdb)
            .map_err(|e| e.to_string())
    }
}

#[tauri::command]
pub fn film_in_lists(db: Db<'_>, imdb: String) -> Result<Vec<i64>, String> {
    let mut out = Vec::new();
    for l in db.lists().map_err(|e| e.to_string())? {
        if db
            .list_items(l.id)
            .map_err(|e| e.to_string())?
            .iter()
            .any(|f| f.meta.imdb == imdb)
        {
            out.push(l.id);
        }
    }
    Ok(out)
}

// ---------- CSV in and out (Letterboxd's own export format) ----------

pub fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cell.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                cell.push(c);
            }
        } else {
            match c {
                '"' => quoted = true,
                ',' => row.push(std::mem::take(&mut cell)),
                '\r' => {}
                '\n' => {
                    row.push(std::mem::take(&mut cell));
                    rows.push(std::mem::take(&mut row));
                }
                _ => cell.push(c),
            }
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows.retain(|r| r.iter().any(|c| !c.trim().is_empty()));
    rows
}

fn csv_cell(s: &str) -> String {
    // a leading = + - @ would run as a formula in a spreadsheet, so a quote mark goes in front
    let safe = if s.starts_with(['=', '+', '-', '@']) && s.parse::<f64>().is_err() {
        format!("'{s}")
    } else {
        s.to_owned()
    };
    if safe.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", safe.replace('"', "\"\""))
    } else {
        safe
    }
}

/// Your diary as a CSV Letterboxd's importer reads.
#[tauri::command]
pub fn film_export(db: Db<'_>) -> Result<String, String> {
    let mut out = String::from("imdbID,Title,Year,Rating,WatchedDate,Rewatch,Tags,Review\n");
    for d in db.diary_list(None).map_err(|e| e.to_string())? {
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{}\n",
            csv_cell(&d.film.imdb),
            csv_cell(&d.film.title),
            d.film.year.as_deref().unwrap_or(""),
            d.rating.map(|r| r.to_string()).unwrap_or_default(),
            d.watched_on,
            if d.rewatch { "true" } else { "" },
            csv_cell(d.tags.as_deref().unwrap_or("")),
            csv_cell(d.review.as_deref().unwrap_or("")),
        ));
    }
    // titles marked without a diary entry travel too, on rows with no date
    let logged: std::collections::HashSet<String> = db
        .diary_list(None)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|d| d.film.imdb)
        .collect();
    for f in db.films_where("all", None).map_err(|e| e.to_string())? {
        if logged.contains(&f.meta.imdb) || !(f.watched || f.rating.is_some()) {
            continue;
        }
        out.push_str(&format!(
            "{},{},{},{},,,,{}\n",
            csv_cell(&f.meta.imdb),
            csv_cell(&f.meta.title),
            f.meta.year.as_deref().unwrap_or(""),
            f.rating.map(|r| r.to_string()).unwrap_or_default(),
            csv_cell(f.review.as_deref().unwrap_or(""))
        ));
    }
    Ok(out)
}

/// Writes the diary CSV into the downloads folder and returns where it went.
#[tauri::command]
pub async fn film_export_save(app: tauri::AppHandle, db: Db<'_>) -> Result<String, String> {
    let text = film_export(db.clone())?;
    let dir = crate::downloads::root(&app, &db);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("koma-films.csv");
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

#[derive(Serialize, Default)]
pub struct ImportReport {
    total: usize,
    imported: usize,
    skipped: usize,
    not_found: Vec<String>,
}

#[derive(Clone, Serialize)]
struct Progress {
    done: usize,
    total: usize,
}

/// Matches a Letterboxd title and year to an IMDb id.
/// The catalog's match for a title. `Ok(None)` means the catalog answered and has no match; a network or server
/// error is `Err`, so an outage is never recorded as "not found".
async fn find_imdb(name: &str, year: Option<&str>, kind: &str) -> Result<Option<FilmMeta>, String> {
    let body = fetch(&format!(
        "catalog/{kind}/top/search={}.json",
        path_part(name)
    ))
    .await?;
    let Some(metas) = body.get("metas").and_then(Value::as_array) else { return Ok(None) };
    let norm = |s: &str| {
        s.to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
    };
    let want = norm(name);
    let cands: Vec<FilmMeta> = metas.iter().filter_map(|m| meta_from(m, kind)).collect();
    Ok(cands
        .iter()
        .find(|m| norm(&m.title) == want && year.is_none_or(|y| m.year.as_deref() == Some(y)))
        .or_else(|| {
            cands
                .iter()
                .find(|m| year.is_some() && m.year.as_deref() == year)
        })
        .or_else(|| cands.iter().find(|m| norm(&m.title) == want))
        .cloned())
}

/// Reads a Letterboxd export (diary, ratings, watched, watchlist, likes) or Koma's own CSV.
#[tauri::command]
pub async fn film_import(
    app: tauri::AppHandle,
    db: Db<'_>,
    text: String,
    as_what: String,
) -> Result<ImportReport, String> {
    let rows = parse_csv(&text);
    let head: Vec<String> = rows
        .first()
        .ok_or("the file is empty")?
        .iter()
        .map(|h| h.trim().to_lowercase())
        .collect();
    let col = |names: &[&str]| head.iter().position(|h| names.contains(&h.as_str()));
    let c_name =
        col(&["name", "title"]).ok_or("no Name or Title column — is this a Letterboxd export?")?;
    let c_year = col(&["year"]);
    let c_imdb = col(&["imdbid", "imdb_id"]);
    let c_rating = col(&["rating"]);
    let c_watched = col(&["watched date", "watcheddate"]);
    let c_date = col(&["date"]);
    let c_rewatch = col(&["rewatch"]);
    let c_tags = col(&["tags"]);
    let c_review = col(&["review"]);
    let body = &rows[1..];
    let mut report = ImportReport {
        total: body.len(),
        ..Default::default()
    };
    let get = |r: &Vec<String>, c: Option<usize>| {
        c.and_then(|i| r.get(i))
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    };
    for (n, r) in body.iter().enumerate() {
        let name = get(r, Some(c_name)).unwrap_or_default();
        let year = get(r, c_year);
        let imdb_given = get(r, c_imdb).filter(|i| imdb_ok(i).is_ok());
        let meta = if let Some(id) = imdb_given {
            // a known id needs no search; the detail page fills in the rest later
            Some(FilmMeta {
                imdb: id.clone(),
                kind: "movie".into(),
                title: name.clone(),
                year: year.clone(),
                poster: Some(format!(
                    "https://images.metahub.space/poster/medium/{id}/img"
                )),
                ..Default::default()
            })
        } else if name.is_empty() {
            None
        } else if let Some(m) = find_imdb(&name, year.as_deref(), "movie").await? {
            Some(m)
        } else {
            find_imdb(&name, year.as_deref(), "series").await?
        };
        let Some(meta) = meta else {
            report
                .not_found
                .push(format!("{name} ({})", year.unwrap_or_default()));
            let _ = app.emit(
                "film-import",
                Progress {
                    done: n + 1,
                    total: report.total,
                },
            );
            continue;
        };
        let rating = get(r, c_rating).and_then(|s| s.parse::<f64>().ok());
        let day = get(r, c_watched)
            .or_else(|| {
                if as_what == "diary" {
                    get(r, c_date)
                } else {
                    None
                }
            })
            .filter(|d| date_ok(d));
        let rewatch = get(r, c_rewatch)
            .is_some_and(|v| v.eq_ignore_ascii_case("yes") || v.eq_ignore_ascii_case("true"));
        let review = get(r, c_review);
        let e = |x: koma_store::StoreError| x.to_string();
        db.film_upsert(&meta).map_err(e)?;
        match as_what.as_str() {
            "watchlist" => {
                db.film_patch(
                    &meta.imdb,
                    &FilmPatch {
                        watchlist: Some(true),
                        ..Default::default()
                    },
                )
                .map_err(e)?;
            }
            "likes" => {
                db.film_patch(
                    &meta.imdb,
                    &FilmPatch {
                        liked: Some(true),
                        ..Default::default()
                    },
                )
                .map_err(e)?;
            }
            _ => {
                if let Some(day) = day {
                    if db.diary_has(&meta.imdb, &day).map_err(e)? {
                        report.skipped += 1;
                    } else {
                        db.diary_add(
                            &meta.imdb,
                            &day,
                            rating,
                            rewatch,
                            review.as_deref(),
                            get(r, c_tags).as_deref(),
                        )
                        .map_err(e)?;
                        report.imported += 1;
                    }
                } else {
                    db.film_patch(
                        &meta.imdb,
                        &FilmPatch {
                            watched: Some(true),
                            rating: rating.map(Some),
                            review: review.map(Some),
                            ..Default::default()
                        },
                    )
                    .map_err(e)?;
                    report.imported += 1;
                }
            }
        }
        if matches!(as_what.as_str(), "watchlist" | "likes") {
            report.imported += 1;
        }
        let _ = app.emit(
            "film-import",
            Progress {
                done: n + 1,
                total: report.total,
            },
        );
    }
    Ok(report)
}

// ---------- Letterboxd profile sync (public RSS, read-only, no password) ----------

fn tag(item: &str, name: &str) -> Option<String> {
    let open = format!("<{name}>");
    let a = item.find(&open)? + open.len();
    let b = item[a..].find(&format!("</{name}>"))? + a;
    let v = item[a..b].trim();
    (!v.is_empty()).then(|| v.to_owned())
}

#[derive(Debug, PartialEq)]
pub struct RssEntry {
    title: String,
    year: Option<String>,
    rating: Option<f64>,
    liked: bool,
    rewatch: bool,
    watched_on: String,
}

pub fn parse_rss(xml: &str) -> Vec<RssEntry> {
    xml.split("<item>")
        .skip(1)
        .filter_map(|item| {
            let title = tag(item, "letterboxd:filmTitle")?;
            let day = tag(item, "letterboxd:watchedDate")?;
            if !date_ok(&day) {
                return None;
            }
            let unesc = |s: String| {
                s.replace("&amp;", "&")
                    .replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&quot;", "\"")
                    .replace("&#039;", "'")
                    .replace("&apos;", "'")
            };
            Some(RssEntry {
                title: unesc(title),
                year: tag(item, "letterboxd:filmYear"),
                rating: tag(item, "letterboxd:memberRating").and_then(|r| r.parse().ok()),
                liked: tag(item, "letterboxd:memberLike")
                    .is_some_and(|v| v.eq_ignore_ascii_case("yes")),
                rewatch: tag(item, "letterboxd:rewatch")
                    .is_some_and(|v| v.eq_ignore_ascii_case("yes")),
                watched_on: day,
            })
        })
        .collect()
}

fn username_ok(u: &str) -> bool {
    !u.is_empty()
        && u.len() <= 40
        && u.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Pulls a public Letterboxd profile's recent diary (the last ~50 entries its feed shows) into the local diary.
/// Entries already logged for the same film and day are skipped, so it is safe to run again and again.
#[tauri::command]
pub async fn film_lb_sync(db: Db<'_>, username: String) -> Result<ImportReport, String> {
    let user = username.trim().trim_start_matches('@').to_owned();
    if !username_ok(&user) {
        return Err("A Letterboxd username has only letters, numbers, - and _".into());
    }
    let r = http()
        .get(format!("https://letterboxd.com/{user}/rss/"))
        .send()
        .await
        .map_err(|e| format!("Could not reach Letterboxd: {e}"))?;
    if r.status().as_u16() == 404 {
        return Err(format!("No Letterboxd profile called {user}"));
    }
    if !r.status().is_success() {
        return Err(format!("Letterboxd answered {}", r.status()));
    }
    let xml = r.text().await.map_err(|e| e.to_string())?;
    let entries = parse_rss(&xml);
    let mut report = ImportReport {
        total: entries.len(),
        ..Default::default()
    };
    let e = |x: koma_store::StoreError| x.to_string();
    // oldest first, so the newest rating wins
    for en in entries.iter().rev() {
        let found = match find_imdb(&en.title, en.year.as_deref(), "movie").await? {
            Some(m) => Some(m),
            None => find_imdb(&en.title, en.year.as_deref(), "series").await?,
        };
        let Some(meta) = found else {
            report.not_found.push(format!(
                "{} ({})",
                en.title,
                en.year.clone().unwrap_or_default()
            ));
            continue;
        };
        db.film_upsert(&meta).map_err(e)?;
        if en.liked {
            db.film_patch(
                &meta.imdb,
                &FilmPatch {
                    liked: Some(true),
                    ..Default::default()
                },
            )
            .map_err(e)?;
        }
        if db.diary_has(&meta.imdb, &en.watched_on).map_err(e)? {
            report.skipped += 1;
        } else {
            db.diary_add(
                &meta.imdb,
                &en.watched_on,
                en.rating,
                en.rewatch,
                None,
                None,
            )
            .map_err(e)?;
            report.imported += 1;
        }
    }
    db.set("lb_user", &user).map_err(e)?;
    db.set(
        "lb_synced",
        &std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs().to_string())
            .unwrap_or_default(),
    )
    .map_err(e)?;
    Ok(report)
}

#[tauri::command]
pub fn film_lb_forget(db: Db<'_>) -> Result<(), String> {
    db.remove("lb_user")
        .and_then(|_| db.remove("lb_synced"))
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn runtimes_read_both_styles() {
        assert_eq!(minutes_of("148 min"), Some(148));
        assert_eq!(minutes_of("1h 52min"), Some(112));
        assert_eq!(minutes_of("2h"), Some(120));
        assert_eq!(minutes_of("n/a"), None);
    }

    #[test]
    fn meta_needs_a_real_imdb_id_and_a_title() {
        let ok = json!({"imdb_id":"tt1375666","name":"Inception","releaseInfo":"2010","runtime":"148 min","genres":["Action"],"poster":"https://x/poster/small/tt1375666/img"});
        let m = meta_from(&ok, "movie").unwrap();
        assert_eq!(
            (m.year.as_deref(), m.runtime, m.poster.as_deref()),
            (
                Some("2010"),
                Some(148),
                Some("https://x/poster/medium/tt1375666/img")
            )
        );
        assert!(meta_from(&json!({"id":"kitsu:1","name":"x"}), "movie").is_none());
        assert!(meta_from(&json!({"id":"tt1"}), "movie").is_none());
        let series = json!({"id":"tt0903747","name":"Breaking Bad","year":"2008–2013"});
        assert_eq!(
            meta_from(&series, "series").unwrap().year.as_deref(),
            Some("2008")
        );
    }

    #[test]
    fn csv_handles_quotes_commas_and_newlines() {
        let rows = parse_csv(
            "\u{feff}Date,Name,Year\r\n2026-01-02,\"Hello, \"\"World\"\"\",2020\r\n\r\n2026-01-03,\"Two\nlines\",2021",
        );
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1][1], "Hello, \"World\"");
        assert_eq!(rows[2][1], "Two\nlines");
    }

    #[test]
    fn exported_cells_cannot_run_as_formulas() {
        assert_eq!(csv_cell("=1+1"), "'=1+1");
        assert_eq!(csv_cell("a,b"), "\"a,b\"");
        assert_eq!(csv_cell("-3"), "-3");
        assert_eq!(csv_cell("plain"), "plain");
    }

    #[test]
    fn rss_entries_are_read_and_lists_skipped() {
        let xml = "<channel><item><title>x</title><letterboxd:watchedDate>2026-12-04</letterboxd:watchedDate><letterboxd:rewatch>Yes</letterboxd:rewatch><letterboxd:filmTitle>Tom &amp; Jerry</letterboxd:filmTitle><letterboxd:filmYear>2021</letterboxd:filmYear><letterboxd:memberRating>4.5</letterboxd:memberRating><letterboxd:memberLike>Yes</letterboxd:memberLike></item><item><title>A list</title></item><item><letterboxd:filmTitle>No date</letterboxd:filmTitle></item></channel>";
        let v = parse_rss(xml);
        assert_eq!(v.len(), 1);
        assert_eq!(
            (v[0].title.as_str(), v[0].rating, v[0].liked, v[0].rewatch),
            ("Tom & Jerry", Some(4.5), true, true)
        );
        assert!(username_ok("dave_v-1") && !username_ok("a/b") && !username_ok(""));
    }

    #[test]
    fn dates_and_ids_are_checked() {
        assert!(date_ok("2026-04-05") && !date_ok("2026-4-5") && !date_ok("tomorrow!!"));
        assert!(imdb_ok("tt0944947").is_ok() && imdb_ok("tt").is_err() && imdb_ok("../x").is_err());
    }
}
