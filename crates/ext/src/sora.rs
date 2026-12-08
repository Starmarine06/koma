//! Adapter for Sora-style modules: a JSON manifest plus a script with
//! searchResults / extractDetails / extractEpisodes / extractStreamUrl.
//! Anime only. Return shapes follow the public module convention and are checked
//! leniently, since modules vary.
use crate::net::NetPolicy;
use crate::runtime::{RunSpec, run};
use async_trait::async_trait;
use koma_core::*;
use serde_json::Value;
use std::collections::HashMap;

pub struct SoraSource {
    info: SourceInfo,
    spec: RunSpec,
}

fn s(v: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|k| v.get(*k).and_then(Value::as_str))
        .filter(|x| !x.is_empty())
        .map(str::to_owned)
}

pub fn stable_id(text: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in text.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("sora-{h:012x}")
}

impl SoraSource {
    pub fn new(
        manifest: &Value,
        code: &str,
        policy: NetPolicy,
        prefs: HashMap<String, String>,
    ) -> Result<Self, String> {
        let name = s(manifest, &["sourceName", "name"]).ok_or("manifest has no sourceName")?;
        let key = s(manifest, &["scriptUrl"]).unwrap_or_else(|| name.clone());
        let info = SourceInfo {
            id: stable_id(&key),
            name,
            lang: s(manifest, &["language"]).unwrap_or_else(|| "all".into()),
            kind: MediaKind::Anime,
            nsfw: false,
            version: s(manifest, &["version"]).unwrap_or_default(),
            icon: s(manifest, &["iconUrl"]),
        };
        let spec = RunSpec {
            code: code.into(),
            source_json: manifest.to_string(),
            prefs,
            policy,
        };
        Ok(Self { info, spec })
    }

    async fn call(&self, func: &str, arg: &str) -> SourceResult<Value> {
        let spec = self.spec.clone();
        let lit = serde_json::to_string(arg).unwrap();
        let js = format!(
            "(async()=>{{ if (typeof {func} !== 'function') throw new Error('module has no {func}'); const r=await {func}({lit}); return typeof r==='string' ? r : JSON.stringify(r===undefined?null:r); }})()"
        );
        let out = tokio::task::spawn_blocking(move || run(&spec, &js))
            .await
            .map_err(|e| SourceError::Script(e.to_string()))?
            .map_err(SourceError::Script)?;
        // Modules return JSON text, but a stream URL is often a bare string.
        Ok(serde_json::from_str(&out).unwrap_or(Value::String(out)))
    }
}

#[async_trait]
impl Source for SoraSource {
    fn info(&self) -> &SourceInfo {
        &self.info
    }

    async fn popular(&self, _: u32) -> SourceResult<EntryPage> {
        Err(SourceError::Unsupported)
    }

    async fn latest(&self, _: u32) -> SourceResult<EntryPage> {
        Err(SourceError::Unsupported)
    }

    async fn search(&self, query: &str, page: u32) -> SourceResult<EntryPage> {
        if page > 1 {
            return Ok(EntryPage::default());
        }
        let v = self.call("searchResults", query).await?;
        let entries = v
            .as_array()
            .ok_or_else(|| SourceError::Data("searchResults didn't return a list".into()))?
            .iter()
            .filter_map(|e| {
                let title = s(e, &["title", "name"])?;
                let url = s(e, &["href", "url"])?;
                if title == "Error" && url == "Error" {
                    return None; // modules signal failure with a fake row
                }
                Some(Entry {
                    title,
                    url,
                    image: s(e, &["image", "imageUrl"]).filter(|i| i != "Error"),
                })
            })
            .collect();
        Ok(EntryPage {
            entries,
            has_next: false,
        })
    }

    async fn detail(&self, url: &str) -> SourceResult<Detail> {
        let d = self.call("extractDetails", url).await?;
        let first = d.as_array().and_then(|a| a.first()).cloned().unwrap_or(d);
        let eps = self.call("extractEpisodes", url).await?;
        let chapters = eps
            .as_array()
            .map(|a| {
                a.iter()
                    .enumerate()
                    .filter_map(|(i, e)| {
                        let n = e
                            .get("number")
                            .map(|n| n.to_string().trim_matches('"').to_owned())
                            .unwrap_or_else(|| (i + 1).to_string());
                        Some(Chapter {
                            name: format!("Episode {n}"),
                            url: s(e, &["href", "url"])?,
                            date: None,
                            scanlator: None,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Detail {
            description: s(&first, &["description"]),
            chapters,
            ..Default::default()
        })
    }

    async fn videos(&self, url: &str) -> SourceResult<Vec<Video>> {
        let v = self.call("extractStreamUrl", url).await?;
        let mut out = Vec::new();
        let subs = |o: &Value| -> Vec<Subtitle> {
            match o.get("subtitles").or_else(|| o.get("subtitle")) {
                Some(Value::String(u)) if !u.is_empty() => vec![Subtitle {
                    url: u.clone(),
                    label: "Subtitles".into(),
                }],
                Some(Value::Array(a)) => a
                    .iter()
                    .filter_map(|t| match t {
                        Value::String(u) => Some(Subtitle {
                            url: u.clone(),
                            label: "Subtitles".into(),
                        }),
                        o => Some(Subtitle {
                            url: s(o, &["url", "file"])?,
                            label: s(o, &["label", "lang"]).unwrap_or_else(|| "Subtitles".into()),
                        }),
                    })
                    .collect(),
                _ => vec![],
            }
        };
        let hdrs = |o: &Value| -> Vec<(String, String)> {
            o.get("headers")
                .and_then(Value::as_object)
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, v)| v.as_str().map(|x| (k.clone(), x.to_owned())))
                        .collect()
                })
                .unwrap_or_default()
        };
        match &v {
            Value::String(u) if u.starts_with("http") => out.push(Video {
                url: u.clone(),
                quality: "Auto".into(),
                headers: vec![],
                subtitles: vec![],
                ..Default::default()
            }),
            Value::Object(_) => {
                let common_subs = subs(&v);
                let common_h = hdrs(&v);
                if let Some(arr) = v.get("streams").and_then(Value::as_array) {
                    // Either [url, url] / [title, url, title, url] or objects.
                    let mut i = 0;
                    while i < arr.len() {
                        match &arr[i] {
                            Value::String(a) if a.starts_with("http") => {
                                out.push(Video {
                                    url: a.clone(),
                                    quality: "Auto".into(),
                                    headers: common_h.clone(),
                                    subtitles: common_subs.clone(),
                                    ..Default::default()
                                });
                                i += 1;
                            }
                            Value::String(title) => {
                                if let Some(Value::String(u)) = arr.get(i + 1) {
                                    out.push(Video {
                                        url: u.clone(),
                                        quality: title.clone(),
                                        headers: common_h.clone(),
                                        subtitles: common_subs.clone(),
                                        ..Default::default()
                                    });
                                }
                                i += 2;
                            }
                            o => {
                                if let Some(u) = s(o, &["streamUrl", "url"]) {
                                    out.push(Video {
                                        url: u,
                                        quality: s(o, &["title", "quality"])
                                            .unwrap_or_else(|| "Auto".into()),
                                        headers: {
                                            let h = hdrs(o);
                                            if h.is_empty() { common_h.clone() } else { h }
                                        },
                                        subtitles: common_subs.clone(),
                                        ..Default::default()
                                    });
                                }
                                i += 1;
                            }
                        }
                    }
                } else if let Some(u) = s(&v, &["stream", "streamUrl", "url"]) {
                    out.push(Video {
                        url: u,
                        quality: "Auto".into(),
                        headers: common_h,
                        subtitles: common_subs,
                        ..Default::default()
                    });
                }
            }
            _ => {}
        }
        if out.is_empty() {
            return Err(SourceError::Data(
                "module returned no playable stream".into(),
            ));
        }
        Ok(out)
    }

    async fn pages(&self, _: &str) -> SourceResult<Vec<PageImage>> {
        Err(SourceError::Unsupported)
    }
}
