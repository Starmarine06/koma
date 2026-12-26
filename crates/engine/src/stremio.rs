//! Stremio addons as sources. An addon is a manifest.json URL that serves catalogs, metadata and
//! streams as plain JSON over HTTP, so no script or sidecar is needed.
//!
//! Catalog-only addons (most "discovery" ones) borrow episodes from Cinemeta and streams from
//! whichever installed addon offers them. Only streams that are a direct URL can play; torrent and
//! external-link streams are skipped.
use async_trait::async_trait;
use koma_core::*;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

const CINEMETA: &str = "https://v3-cinemeta.strem.io";

/// Every connection and redirect is checked against the same policy as extension requests, so an addon
/// can't redirect the app to a local service.
pub fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(25))
        .connect_timeout(Duration::from_secs(10))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .dns_resolver(std::sync::Arc::new(koma_ext::net::SafeResolver(koma_ext::net::NetPolicy::app())))
        .redirect(koma_ext::net::redirect_policy(koma_ext::net::NetPolicy::app()))
        .build()
        .unwrap_or_default()
}

/// The addon's root, from whatever the user pasted (stremio:// links, with or without /manifest.json).
pub fn base_of(input: &str) -> String {
    let u = input.trim().replacen("stremio://", "https://", 1);
    let u = u.split(['?', '#']).next().unwrap_or("").trim_end_matches('/');
    u.strip_suffix("/manifest.json").unwrap_or(u).to_owned()
}

pub async fn fetch_manifest(base: &str) -> Result<Value, String> {
    let url = format!("{base}/manifest.json");
    koma_ext::net::check_url(&url, koma_ext::net::NetPolicy::app())?;
    let v: Value = client()
        .get(&url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|_| "that link isn't a Stremio addon manifest".to_string())?;
    if v.get("id").and_then(Value::as_str).is_none()
        || v.get("name").and_then(Value::as_str).is_none()
        || v.get("resources").is_none()
    {
        return Err("that link isn't a Stremio addon manifest".into());
    }
    Ok(v)
}

/// Does the addon offer this resource (resources are plain names or objects with a name)?
fn has_resource(m: &Value, name: &str) -> bool {
    m["resources"].as_array().is_some_and(|a| {
        a.iter()
            .any(|r| r.as_str() == Some(name) || r["name"].as_str() == Some(name))
    })
}

fn rank(kind: &str) -> u8 {
    match kind {
        "series" => 0,
        "anime" => 1,
        "movie" => 2,
        _ => 3,
    }
}

pub struct StremioSource {
    info: SourceInfo,
    base: String,
    manifest: Value,
    /// Roots of the other installed addons that serve streams.
    stream_bases: Vec<String>,
    /// (catalog, page) -> skip to use for it, learned as pages are read.
    skips: Mutex<HashMap<(String, u32), usize>>,
    http: reqwest::Client,
}

impl StremioSource {
    pub fn new(info: SourceInfo, base: String, manifest: Value, stream_bases: Vec<String>) -> Self {
        Self {
            info,
            base,
            manifest,
            stream_bases,
            skips: Mutex::default(),
            http: client(),
        }
    }

    async fn get(&self, root: &str, path: &str) -> SourceResult<Value> {
        let url = format!("{root}/{path}.json");
        let r = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| SourceError::Network(e.to_string()))?;
        if r.status().as_u16() == 404 {
            return Ok(Value::Null);
        }
        r.error_for_status()
            .map_err(|e| SourceError::Network(e.to_string()))?
            .json()
            .await
            .map_err(|e| SourceError::Data(e.to_string()))
    }

    /// Catalogs for shows and films that can be read without a required filter, best kind first.
    fn catalogs(&self, searchable: bool) -> Vec<(String, String)> {
        let mut out: Vec<(u8, String, String)> = Vec::new();
        for c in self.manifest["catalogs"].as_array().into_iter().flatten() {
            let (Some(t), Some(id)) = (c["type"].as_str(), c["id"].as_str()) else {
                continue;
            };
            if !matches!(t, "series" | "anime" | "movie") {
                continue;
            }
            let extras: Vec<&Value> = c["extra"].as_array().into_iter().flatten().collect();
            let has = |n: &str| extras.iter().any(|e| e["name"].as_str() == Some(n));
            let required = extras
                .iter()
                .any(|e| e["isRequired"].as_bool() == Some(true) && e["name"].as_str() != Some("search"));
            let search_only = extras
                .iter()
                .any(|e| e["name"].as_str() == Some("search") && e["isRequired"].as_bool() == Some(true));
            if searchable {
                if !has("search") {
                    continue;
                }
            } else if required || search_only {
                continue;
            }
            out.push((rank(t), t.to_owned(), id.to_owned()));
        }
        out.sort_by_key(|x| x.0);
        out.into_iter().map(|(_, t, i)| (t, i)).collect()
    }

    async fn page(&self, searchable: bool, query: Option<&str>, page: u32) -> SourceResult<EntryPage> {
        let cats = self.catalogs(searchable);
        let Some((t, id)) = cats.first().cloned() else {
            return Ok(EntryPage::default());
        };
        let skip = if page <= 1 {
            0
        } else {
            self.skips
                .lock()
                .unwrap()
                .get(&(id.clone(), page))
                .copied()
                .unwrap_or(0)
        };
        let mut extra = Vec::new();
        if let Some(q) = query {
            extra.push(format!("search={}", urlencoding::encode(q)));
        }
        if skip > 0 {
            extra.push(format!("skip={skip}"));
        }
        let path = if extra.is_empty() {
            format!("catalog/{t}/{id}")
        } else {
            format!("catalog/{t}/{id}/{}", extra.join("&"))
        };
        let v = self.get(&self.base, &path).await?;
        let metas = v["metas"].as_array().cloned().unwrap_or_default();
        self.skips
            .lock()
            .unwrap()
            .insert((id, page + 1), skip + metas.len());
        let entries: Vec<Entry> = metas
            .iter()
            .filter_map(|m| {
                let id = m["id"].as_str()?;
                let name = m["name"].as_str()?;
                Some(Entry {
                    title: name.to_owned(),
                    url: format!("{}/{}", m["type"].as_str().unwrap_or(&t), id),
                    image: m["poster"].as_str().map(str::to_owned),
                })
            })
            .collect();
        Ok(EntryPage {
            has_next: !entries.is_empty() && query.is_none() || entries.len() >= 20,
            entries,
        })
    }

    /// Finds a title on Cinemeta, for catalog addons whose ids (tmdb:, kitsu:) stream addons can't use.
    async fn imdb_for(&self, kind: &str, title: &str) -> Option<String> {
        let k = if kind == "movie" { "movie" } else { "series" };
        let path = format!("catalog/{k}/top/search={}", urlencoding::encode(title));
        let v = self.get(CINEMETA, &path).await.ok()?;
        let want = crate::stremio::norm(title);
        v["metas"]
            .as_array()?
            .iter()
            .find(|m| m["name"].as_str().map(norm).as_deref() == Some(want.as_str()))
            .or_else(|| v["metas"].as_array()?.first())
            .and_then(|m| m["id"].as_str().map(str::to_owned))
    }

    fn episodes(videos: &Value, kind: &str) -> Vec<Chapter> {
        let mut rows: Vec<(i64, i64, Chapter)> = videos
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| {
                let id = v["id"].as_str()?;
                let season = v["season"].as_i64().unwrap_or(0);
                let number = v["episode"].as_i64().or_else(|| v["number"].as_i64()).unwrap_or(0);
                let title = v["title"].as_str().or_else(|| v["name"].as_str()).unwrap_or("");
                let label = if season > 1 {
                    format!("S{season} E{number}")
                } else {
                    format!("Episode {number}")
                };
                let date = v["released"].as_str().and_then(date_ms);
                Some((
                    season,
                    number,
                    Chapter {
                        name: if title.is_empty() || title == label { label } else { format!("{label}: {title}") },
                        url: format!("{kind}/{id}"),
                        date,
                        scanlator: None,
                    },
                ))
            })
            .collect();
        rows.sort_by_key(|r| (r.0 == 0, r.0, r.1));
        rows.into_iter().map(|r| r.2).collect()
    }
}

fn norm(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// "2024-05-03T00:00:00.000Z" to epoch milliseconds, days only (good enough for a list).
fn date_ms(s: &str) -> Option<i64> {
    let d = s.get(0..10)?;
    let mut p = d.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, day) = (p.next()??, p.next()??, p.next()??);
    // days from civil
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((era * 146097 + doe - 719468) * 86_400_000)
}

#[async_trait]
impl Source for StremioSource {
    fn info(&self) -> &SourceInfo {
        &self.info
    }

    async fn popular(&self, page: u32) -> SourceResult<EntryPage> {
        self.page(false, None, page).await
    }

    async fn latest(&self, page: u32) -> SourceResult<EntryPage> {
        self.page(false, None, page).await
    }

    async fn search(&self, query: &str, page: u32) -> SourceResult<EntryPage> {
        self.page(true, Some(query), page).await
    }

    async fn detail(&self, url: &str) -> SourceResult<Detail> {
        let (kind, id) = url.split_once('/').ok_or(SourceError::Data("bad entry".into()))?;
        let mut meta = Value::Null;
        if has_resource(&self.manifest, "meta") {
            let v = self
                .get(&self.base, &format!("meta/{kind}/{}", urlencoding::encode(id)))
                .await?;
            meta = v["meta"].clone();
        }
        let title = meta["name"].as_str().map(str::to_owned);
        let mut stream_kind = kind.to_owned();
        let mut chapters = Self::episodes(&meta["videos"], &stream_kind);
        if chapters.is_empty() && kind == "movie" {
            chapters.push(Chapter {
                name: "Movie".into(),
                url: format!("movie/{id}"),
                date: None,
                scanlator: None,
            });
        }
        if chapters.is_empty() {
            // no episode list here: borrow Cinemeta's through the title
            if let Some(t) = title.as_deref() {
                if let Some(tt) = self.imdb_for(kind, t).await {
                    let k = if kind == "movie" { "movie" } else { "series" };
                    let cm = self.get(CINEMETA, &format!("meta/{k}/{tt}")).await?;
                    stream_kind = k.to_owned();
                    chapters = Self::episodes(&cm["meta"]["videos"], &stream_kind);
                    if chapters.is_empty() {
                        chapters.push(Chapter {
                            name: "Movie".into(),
                            url: format!("{k}/{tt}"),
                            date: None,
                            scanlator: None,
                        });
                    }
                }
            }
        }
        Ok(Detail {
            title,
            image: meta["poster"].as_str().map(str::to_owned),
            description: meta["description"].as_str().map(str::to_owned),
            author: meta["director"]
                .as_array()
                .and_then(|a| a.first())
                .and_then(|d| d.as_str())
                .map(str::to_owned),
            genres: meta["genres"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|g| g.as_str().map(str::to_owned))
                .collect(),
            status: None,
            chapters,
        })
    }

    async fn videos(&self, url: &str) -> SourceResult<Vec<Video>> {
        let (kind, id) = url.split_once('/').ok_or(SourceError::Data("bad entry".into()))?;
        let mut roots: Vec<&str> = Vec::new();
        if has_resource(&self.manifest, "stream") {
            roots.push(&self.base);
        }
        roots.extend(self.stream_bases.iter().map(String::as_str));
        if roots.is_empty() {
            return Err(SourceError::Other(
                "this addon only lists titles. Add a Stremio addon that serves streams too".into(),
            ));
        }
        let mut out: Vec<Video> = Vec::new();
        let mut torrents = 0;
        let mut notice = String::new();
        for root in roots {
            let Ok(v) = self
                .get(root, &format!("stream/{kind}/{}", urlencoding::encode(id)))
                .await
            else {
                continue;
            };
            for s in v["streams"].as_array().into_iter().flatten() {
                // notices ("update your install") point at a web page, not at media
                if s["externalUrl"].is_string() && s["infoHash"].is_null() {
                    notice = s["title"].as_str().or_else(|| s["description"].as_str()).unwrap_or("").replace(char::from(10), " ");
                    continue;
                }
                let magnet;
                let Some(u) = s["url"].as_str().filter(|u| u.starts_with("http")) else {
                    let Some(h) = s["infoHash"].as_str() else { continue };
                    torrents += 1;
                    let mut m = format!("magnet:?xt=urn:btih:{h}");
                    for src in s["sources"].as_array().into_iter().flatten() {
                        if let Some(t) = src.as_str().and_then(|x| x.strip_prefix("tracker:")) {
                            m.push_str(&format!("&tr={}", urlencoding::encode(t)));
                        }
                    }
                    if let Some(i) = s["fileIdx"].as_u64() {
                        m.push_str(&format!("#idx={i}"));
                    }
                    magnet = m;
                    let label = s["title"].as_str().or_else(|| s["description"].as_str()).or_else(|| s["name"].as_str()).unwrap_or("Torrent").replace(char::from(10), " · ");
                    if !out.iter().any(|o| o.url == magnet) {
                        out.push(Video { url: magnet.clone(), quality: format!("Torrent · {label}"), ..Default::default() });
                    }
                    continue;
                };
                let label = s["title"]
                    .as_str()
                    .or_else(|| s["description"].as_str())
                    .or_else(|| s["name"].as_str())
                    .unwrap_or("Stream")
                    .replace('\n', " · ");
                let headers = s["behaviorHints"]["proxyHeaders"]["request"]
                    .as_object()
                    .map(|o| {
                        o.iter()
                            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                            .collect()
                    })
                    .unwrap_or_default();
                let subtitles = s["subtitles"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|x| {
                        Some(Subtitle {
                            url: x["url"].as_str()?.to_owned(),
                            label: x["lang"].as_str().unwrap_or("Subtitles").to_owned(),
                        })
                    })
                    .collect();
                if out.iter().any(|o| o.url == u) {
                    continue;
                }
                out.push(Video {
                    url: u.to_owned(),
                    quality: label,
                    headers,
                    subtitles,
                    ..Default::default()
                });
            }
        }
        let _ = torrents;
        // torrents: most seeded first, and not hundreds of them
        let seeds = |v: &Video| -> u64 {
            v.quality.split("👤 ").nth(1).and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next()).and_then(|n| n.parse().ok()).unwrap_or(0)
        };
        let (mut direct, mut mags): (Vec<Video>, Vec<Video>) = out.into_iter().partition(|v| !v.url.starts_with("magnet:"));
        // streams the in-app player handles well come first: not 4K/HDR/HEVC/remux, not huge
        let heavy = |v: &Video| -> bool {
            let q = v.quality.to_lowercase();
            let gb = q.split("💾 ").nth(1).and_then(|r| r.split_whitespace().next()).and_then(|n| n.parse::<f64>().ok()).unwrap_or(0.0);
            let unit_gb = q.split("💾 ").nth(1).is_some_and(|r| r.split_whitespace().nth(1).is_some_and(|u| u.starts_with("gb")));
            ["2160p", "4k", "hdr", "dolby", "hevc", "x265", "h265", "remux", "av1"].iter().any(|w| q.contains(w)) || (unit_gb && gb > 6.0)
        };
        mags.sort_by_key(|v| (heavy(v), std::cmp::Reverse(seeds(v))));
        mags.truncate(40);
        direct.extend(mags);
        let mut out = direct;
        if out.is_empty() {
            return Err(SourceError::Other(if notice.is_empty() {
                "no addon returned a stream for this".into()
            } else {
                format!("the addon says: {notice}")
            }));
        }
        // direct links first: they start instantly; torrents need peers
        out.sort_by_key(|v| v.url.starts_with("magnet:"));
        Ok(out)
    }

    async fn pages(&self, _url: &str) -> SourceResult<Vec<PageImage>> {
        Err(SourceError::Unsupported)
    }
}
