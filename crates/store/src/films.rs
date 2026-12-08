//! A film and series diary in the spirit of Letterboxd: what you watched, rated, liked, want to see and reviewed.
use super::{Result, Store};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS films (
  imdb TEXT PRIMARY KEY, kind TEXT NOT NULL, title TEXT NOT NULL, year TEXT, poster TEXT, runtime INTEGER, genres TEXT,
  watchlist INTEGER NOT NULL DEFAULT 0, liked INTEGER NOT NULL DEFAULT 0, watched INTEGER NOT NULL DEFAULT 0,
  rating REAL, review TEXT, updated INTEGER NOT NULL DEFAULT (strftime('%s','now'))
);
CREATE TABLE IF NOT EXISTS diary (
  id INTEGER PRIMARY KEY AUTOINCREMENT, imdb TEXT NOT NULL, watched_on TEXT NOT NULL, rating REAL, rewatch INTEGER NOT NULL DEFAULT 0,
  review TEXT, tags TEXT, logged INTEGER NOT NULL DEFAULT (strftime('%s','now'))
);
CREATE INDEX IF NOT EXISTS diary_day ON diary(watched_on DESC);
CREATE TABLE IF NOT EXISTS film_lists (
  id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, description TEXT, created INTEGER NOT NULL DEFAULT (strftime('%s','now'))
);
CREATE TABLE IF NOT EXISTS film_list_items (
  list_id INTEGER NOT NULL, imdb TEXT NOT NULL, pos INTEGER NOT NULL, PRIMARY KEY (list_id, imdb)
);";

/// What is known about a title, whether or not you have logged it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct FilmMeta {
    pub imdb: String,
    pub kind: String,
    pub title: String,
    pub year: Option<String>,
    pub poster: Option<String>,
    pub runtime: Option<u32>,
    pub genres: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Film {
    #[serde(flatten)]
    pub meta: FilmMeta,
    pub watchlist: bool,
    pub liked: bool,
    pub watched: bool,
    /// Half stars, 0.5 to 5.
    pub rating: Option<f64>,
    pub review: Option<String>,
}

/// Fields to change; `None` leaves a field alone. `rating: Some(None)` clears the rating.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct FilmPatch {
    pub watchlist: Option<bool>,
    pub liked: Option<bool>,
    pub watched: Option<bool>,
    pub rating: Option<Option<f64>>,
    pub review: Option<Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiaryEntry {
    pub id: i64,
    pub watched_on: String,
    pub rating: Option<f64>,
    pub rewatch: bool,
    pub review: Option<String>,
    pub tags: Option<String>,
    pub film: FilmMeta,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FilmList {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    pub count: u32,
    pub posters: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct FilmStats {
    pub watched: u32,
    pub movies: u32,
    pub series: u32,
    pub hours: u32,
    pub rated: u32,
    pub average: Option<f64>,
    pub liked: u32,
    pub watchlist: u32,
    /// Count per half-star step, index 0 = 0.5 stars … index 9 = 5 stars.
    pub histogram: [u32; 10],
    pub by_year: Vec<(String, u32)>,
    pub top_genres: Vec<(String, u32)>,
    pub this_year: u32,
}

const FILM_COLS: &str =
    "imdb,kind,title,year,poster,runtime,genres,watchlist,liked,watched,rating,review";

fn film(r: &rusqlite::Row) -> rusqlite::Result<Film> {
    let genres: Option<String> = r.get(6)?;
    Ok(Film {
        meta: FilmMeta {
            imdb: r.get(0)?,
            kind: r.get(1)?,
            title: r.get(2)?,
            year: r.get(3)?,
            poster: r.get(4)?,
            runtime: r.get::<_, Option<i64>>(5)?.map(|n| n as u32),
            genres: genres
                .map(|g| {
                    g.split('|')
                        .filter(|x| !x.is_empty())
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
        },
        watchlist: r.get::<_, i64>(7)? != 0,
        liked: r.get::<_, i64>(8)? != 0,
        watched: r.get::<_, i64>(9)? != 0,
        rating: r.get(10)?,
        review: r.get(11)?,
    })
}

fn clean_rating(r: f64) -> f64 {
    ((r.clamp(0.5, 5.0)) * 2.0).round() / 2.0
}

impl Store {
    /// Remembers a title's details without changing how you have marked it.
    pub fn film_upsert(&self, m: &FilmMeta) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "INSERT INTO films(imdb,kind,title,year,poster,runtime,genres) VALUES(?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(imdb) DO UPDATE SET kind=excluded.kind, title=excluded.title,
               year=COALESCE(excluded.year,films.year), poster=COALESCE(excluded.poster,films.poster),
               runtime=COALESCE(excluded.runtime,films.runtime),
               genres=CASE WHEN excluded.genres<>'' THEN excluded.genres ELSE films.genres END",
            params![m.imdb, m.kind, m.title, m.year, m.poster, m.runtime.map(|n| n as i64), m.genres.join("|")],
        )?;
        Ok(())
    }

    pub fn film_get(&self, imdb: &str) -> Result<Option<Film>> {
        let c = self.conn.lock().unwrap();
        c.query_row(
            &format!("SELECT {FILM_COLS} FROM films WHERE imdb=?1"),
            [imdb],
            film,
        )
        .optional()
    }

    pub fn film_patch(&self, imdb: &str, p: &FilmPatch) -> Result<Option<Film>> {
        {
            let c = self.conn.lock().unwrap();
            if let Some(v) = p.watchlist {
                c.execute(
                    "UPDATE films SET watchlist=?2, updated=strftime('%s','now') WHERE imdb=?1",
                    params![imdb, v as i64],
                )?;
            }
            if let Some(v) = p.liked {
                c.execute(
                    "UPDATE films SET liked=?2, updated=strftime('%s','now') WHERE imdb=?1",
                    params![imdb, v as i64],
                )?;
            }
            if let Some(v) = p.watched {
                // watching something takes it off the watchlist
                c.execute("UPDATE films SET watched=?2, watchlist=CASE WHEN ?2=1 THEN 0 ELSE watchlist END, updated=strftime('%s','now') WHERE imdb=?1", params![imdb, v as i64])?;
            }
            if let Some(v) = &p.rating {
                // a rating counts as having watched it
                c.execute(
                    "UPDATE films SET rating=?2, watched=CASE WHEN ?2 IS NOT NULL THEN 1 ELSE watched END,
                       watchlist=CASE WHEN ?2 IS NOT NULL THEN 0 ELSE watchlist END, updated=strftime('%s','now') WHERE imdb=?1",
                    params![imdb, v.map(clean_rating)],
                )?;
            }
            if let Some(v) = &p.review {
                c.execute(
                    "UPDATE films SET review=?2, updated=strftime('%s','now') WHERE imdb=?1",
                    params![imdb, v.as_deref().map(str::trim).filter(|t| !t.is_empty())],
                )?;
            }
        }
        self.film_get(imdb)
    }

    /// `all`, `watchlist`, `liked`, `watched`, `rated` or `reviewed`; `kind` of `movie` or `series` narrows it.
    pub fn films_where(&self, filter: &str, kind: Option<&str>) -> Result<Vec<Film>> {
        let cond = match filter {
            "watchlist" => "watchlist=1",
            "liked" => "liked=1",
            "watched" => "watched=1",
            "rated" => "rating IS NOT NULL",
            "reviewed" => "review IS NOT NULL",
            _ => {
                "(watchlist=1 OR liked=1 OR watched=1 OR rating IS NOT NULL OR review IS NOT NULL)"
            }
        };
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(&format!("SELECT {FILM_COLS} FROM films WHERE {cond} AND (?1 IS NULL OR kind=?1) ORDER BY updated DESC"))?;
        st.query_map([kind], film)?.collect()
    }

    pub fn diary_add(
        &self,
        imdb: &str,
        watched_on: &str,
        rating: Option<f64>,
        rewatch: bool,
        review: Option<&str>,
        tags: Option<&str>,
    ) -> Result<i64> {
        let c = self.conn.lock().unwrap();
        let rating = rating.map(clean_rating);
        let review = review.map(str::trim).filter(|t| !t.is_empty());
        let tags = tags.map(str::trim).filter(|t| !t.is_empty());
        c.execute("INSERT INTO diary(imdb,watched_on,rating,rewatch,review,tags) VALUES(?1,?2,?3,?4,?5,?6)", params![imdb, watched_on, rating, rewatch as i64, review, tags])?;
        let id = c.last_insert_rowid();
        // logging a viewing marks the title watched, keeps the latest rating, and clears the watchlist
        c.execute(
            "UPDATE films SET watched=1, watchlist=0, rating=COALESCE(?2,rating), review=COALESCE(?3,review), updated=strftime('%s','now') WHERE imdb=?1",
            params![imdb, rating, review],
        )?;
        Ok(id)
    }

    pub fn diary_list(&self, year: Option<&str>) -> Result<Vec<DiaryEntry>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(
            "SELECT d.id,d.watched_on,d.rating,d.rewatch,d.review,d.tags,f.imdb,f.kind,f.title,f.year,f.poster,f.runtime,f.genres
             FROM diary d JOIN films f ON f.imdb=d.imdb WHERE (?1 IS NULL OR substr(d.watched_on,1,4)=?1)
             ORDER BY d.watched_on DESC, d.id DESC",
        )?;
        st.query_map([year], |r| {
            let genres: Option<String> = r.get(12)?;
            Ok(DiaryEntry {
                id: r.get(0)?,
                watched_on: r.get(1)?,
                rating: r.get(2)?,
                rewatch: r.get::<_, i64>(3)? != 0,
                review: r.get(4)?,
                tags: r.get(5)?,
                film: FilmMeta {
                    imdb: r.get(6)?,
                    kind: r.get(7)?,
                    title: r.get(8)?,
                    year: r.get(9)?,
                    poster: r.get(10)?,
                    runtime: r.get::<_, Option<i64>>(11)?.map(|n| n as u32),
                    genres: genres
                        .map(|g| {
                            g.split('|')
                                .filter(|x| !x.is_empty())
                                .map(str::to_owned)
                                .collect()
                        })
                        .unwrap_or_default(),
                },
            })
        })?
        .collect()
    }

    pub fn diary_remove(&self, id: i64) -> Result<()> {
        self.conn
            .lock()
            .unwrap()
            .execute("DELETE FROM diary WHERE id=?1", [id])?;
        Ok(())
    }

    /// True if this exact viewing is already logged (used so re-importing a diary does not double it).
    pub fn diary_has(&self, imdb: &str, watched_on: &str) -> Result<bool> {
        let c = self.conn.lock().unwrap();
        Ok(c.query_row(
            "SELECT 1 FROM diary WHERE imdb=?1 AND watched_on=?2",
            params![imdb, watched_on],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
    }

    pub fn list_create(&self, name: &str, description: Option<&str>) -> Result<i64> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "INSERT INTO film_lists(name,description) VALUES(?1,?2)",
            params![
                name.trim(),
                description.map(str::trim).filter(|t| !t.is_empty())
            ],
        )?;
        Ok(c.last_insert_rowid())
    }

    pub fn list_delete(&self, id: i64) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute("DELETE FROM film_list_items WHERE list_id=?1", [id])?;
        c.execute("DELETE FROM film_lists WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn list_rename(&self, id: i64, name: &str, description: Option<&str>) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "UPDATE film_lists SET name=?2, description=?3 WHERE id=?1",
            params![
                id,
                name.trim(),
                description.map(str::trim).filter(|t| !t.is_empty())
            ],
        )?;
        Ok(())
    }

    pub fn list_add(&self, id: i64, imdb: &str) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "INSERT OR IGNORE INTO film_list_items(list_id,imdb,pos) VALUES(?1,?2,(SELECT COALESCE(MAX(pos),0)+1 FROM film_list_items WHERE list_id=?1))",
            params![id, imdb],
        )?;
        Ok(())
    }

    pub fn list_remove_item(&self, id: i64, imdb: &str) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "DELETE FROM film_list_items WHERE list_id=?1 AND imdb=?2",
            params![id, imdb],
        )?;
        Ok(())
    }

    pub fn lists(&self) -> Result<Vec<FilmList>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare("SELECT l.id,l.name,l.description,(SELECT COUNT(*) FROM film_list_items i WHERE i.list_id=l.id) FROM film_lists l ORDER BY l.id DESC")?;
        let base: Vec<(i64, String, Option<String>, i64)> = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_>>()?;
        let mut out = Vec::new();
        for (id, name, description, count) in base {
            let mut p = c.prepare("SELECT f.poster FROM film_list_items i JOIN films f ON f.imdb=i.imdb WHERE i.list_id=?1 AND f.poster IS NOT NULL ORDER BY i.pos LIMIT 4")?;
            let posters = p
                .query_map([id], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>>>()?;
            out.push(FilmList {
                id,
                name,
                description,
                count: count as u32,
                posters,
            });
        }
        Ok(out)
    }

    pub fn list_items(&self, id: i64) -> Result<Vec<Film>> {
        let c = self.conn.lock().unwrap();
        let cols = FILM_COLS
            .split(',')
            .map(|x| format!("f.{x}"))
            .collect::<Vec<_>>()
            .join(",");
        let mut st = c.prepare(&format!("SELECT {cols} FROM film_list_items i JOIN films f ON f.imdb=i.imdb WHERE i.list_id=?1 ORDER BY i.pos"))?;
        st.query_map([id], film)?.collect()
    }

    pub fn film_stats(&self, this_year: &str) -> Result<FilmStats> {
        let films = self.films_where("all", None)?;
        let mut s = FilmStats::default();
        let mut years: std::collections::BTreeMap<String, u32> = Default::default();
        let mut genres: std::collections::HashMap<String, u32> = Default::default();
        let mut sum = 0.0;
        let mut minutes = 0u64;
        for f in &films {
            s.liked += f.liked as u32;
            s.watchlist += f.watchlist as u32;
            if let Some(r) = f.rating {
                s.rated += 1;
                sum += r;
                s.histogram[((r * 2.0).round() as usize).clamp(1, 10) - 1] += 1;
            }
            if f.watched {
                s.watched += 1;
                if f.meta.kind == "series" {
                    s.series += 1
                } else {
                    s.movies += 1
                }
                minutes += f.meta.runtime.unwrap_or(0) as u64;
                for g in &f.meta.genres {
                    *genres.entry(g.clone()).or_default() += 1;
                }
            }
        }
        for d in self.diary_list(None)? {
            let y = d.watched_on.chars().take(4).collect::<String>();
            if y == this_year {
                s.this_year += 1
            }
            *years.entry(y).or_default() += 1;
        }
        s.hours = (minutes / 60) as u32;
        s.average = (s.rated > 0).then(|| (sum / s.rated as f64 * 10.0).round() / 10.0);
        s.by_year = years.into_iter().rev().take(12).collect();
        let mut g: Vec<_> = genres.into_iter().collect();
        g.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        s.top_genres = g.into_iter().take(8).collect();
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(id: &str) -> FilmMeta {
        FilmMeta {
            imdb: id.into(),
            kind: "movie".into(),
            title: format!("Film {id}"),
            year: Some("2010".into()),
            poster: Some("p".into()),
            runtime: Some(120),
            genres: vec!["Drama".into(), "Sci-Fi".into()],
        }
    }

    #[test]
    fn rating_marks_watched_and_clears_watchlist() {
        let s = Store::in_memory().unwrap();
        s.film_upsert(&meta("tt1")).unwrap();
        s.film_patch(
            "tt1",
            &FilmPatch {
                watchlist: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        let f = s
            .film_patch(
                "tt1",
                &FilmPatch {
                    rating: Some(Some(4.3)),
                    ..Default::default()
                },
            )
            .unwrap()
            .unwrap();
        assert_eq!((f.rating, f.watched, f.watchlist), (Some(4.5), true, false));
        let f = s
            .film_patch(
                "tt1",
                &FilmPatch {
                    rating: Some(None),
                    ..Default::default()
                },
            )
            .unwrap()
            .unwrap();
        assert_eq!(
            (f.rating, f.watched),
            (None, true),
            "clearing a rating keeps it watched"
        );
    }

    #[test]
    fn upsert_keeps_marks_and_known_details() {
        let s = Store::in_memory().unwrap();
        s.film_upsert(&meta("tt1")).unwrap();
        s.film_patch(
            "tt1",
            &FilmPatch {
                liked: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        let mut thin = meta("tt1");
        thin.poster = None;
        thin.runtime = None;
        thin.genres = vec![];
        s.film_upsert(&thin).unwrap();
        let f = s.film_get("tt1").unwrap().unwrap();
        assert!(f.liked);
        assert_eq!(
            (
                f.meta.poster.as_deref(),
                f.meta.runtime,
                f.meta.genres.len()
            ),
            (Some("p"), Some(120), 2)
        );
    }

    #[test]
    fn diary_and_stats() {
        let s = Store::in_memory().unwrap();
        s.film_upsert(&meta("tt1")).unwrap();
        let mut m2 = meta("tt2");
        m2.kind = "series".into();
        s.film_upsert(&m2).unwrap();
        s.diary_add("tt1", "2026-02-01", Some(4.0), false, Some(" great "), None)
            .unwrap();
        s.diary_add("tt1", "2026-05-01", None, true, None, None)
            .unwrap();
        s.diary_add("tt2", "2025-12-30", Some(3.0), false, None, Some("tv"))
            .unwrap();
        assert!(s.diary_has("tt1", "2026-02-01").unwrap());
        assert!(!s.diary_has("tt1", "2026-02-02").unwrap());
        let d = s.diary_list(Some("2026")).unwrap();
        assert_eq!((d.len(), d[0].watched_on.as_str()), (2, "2026-05-01"));
        assert_eq!(
            s.film_get("tt1").unwrap().unwrap().review.as_deref(),
            Some("great")
        );
        let st = s.film_stats("2026").unwrap();
        assert_eq!(
            (
                st.watched,
                st.movies,
                st.series,
                st.hours,
                st.rated,
                st.this_year
            ),
            (2, 1, 1, 4, 2, 2)
        );
        assert_eq!(st.average, Some(3.5));
        assert_eq!((st.histogram[7], st.histogram[5]), (1, 1));
        assert_eq!(st.top_genres[0].1, 2);
    }

    #[test]
    fn lists_keep_order_and_show_posters() {
        let s = Store::in_memory().unwrap();
        s.film_upsert(&meta("tt1")).unwrap();
        s.film_upsert(&meta("tt2")).unwrap();
        let id = s.list_create(" Best ", Some("")).unwrap();
        s.list_add(id, "tt2").unwrap();
        s.list_add(id, "tt1").unwrap();
        s.list_add(id, "tt1").unwrap();
        let l = &s.lists().unwrap()[0];
        assert_eq!(
            (
                l.name.as_str(),
                l.count,
                l.posters.len(),
                l.description.clone()
            ),
            ("Best", 2, 2, None)
        );
        assert_eq!(s.list_items(id).unwrap()[0].meta.imdb, "tt2");
        s.list_remove_item(id, "tt2").unwrap();
        assert_eq!(s.list_items(id).unwrap().len(), 1);
        s.list_delete(id).unwrap();
        assert!(s.lists().unwrap().is_empty());
    }
}
