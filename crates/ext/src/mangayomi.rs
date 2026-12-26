//! Adapter for Mangayomi-style JS sources: `class DefaultExtension extends MProvider`.
use crate::net::NetPolicy;
use crate::runtime::{RunSpec, run};
use async_trait::async_trait;
use koma_core::*;
use serde_json::{Value, json};
use std::collections::HashMap;

pub struct MangayomiSource {
    info: SourceInfo,
    spec: RunSpec,
}

fn s(v: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|k| v.get(*k).and_then(Value::as_str))
        .filter(|x| !x.is_empty())
        .map(str::to_owned)
}

fn num_ms(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(t) => t.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn headers_of(v: Option<&Value>) -> Vec<(String, String)> {
    v.and_then(Value::as_object)
        .map(|o| {
            o.iter()
                .filter_map(|(k, v)| v.as_str().map(|x| (k.clone(), x.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

pub fn status_text(v: &Value) -> Option<String> {
    let n = match v {
        Value::Number(n) => n.as_i64()?,
        Value::String(t) => t.parse().ok()?,
        _ => return None,
    };
    Some(
        match n {
            0 => "ongoing",
            1 => "completed",
            2 => "hiatus",
            3 => "cancelled",
            4 => "finished",
            _ => return None,
        }
        .into(),
    )
}

/// Turns the `getSourcePreferences()` list of a script into settings, filled with the saved values.
pub fn js_prefs(list: &Value, saved: &HashMap<String, String>) -> Vec<Pref> {
    let strs = |v: Option<&Value>| -> Vec<String> {
        v.and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|x| {
                        x.as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| x.to_string())
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let json_saved = |k: &str| {
        saved
            .get(k)
            .and_then(|v| v.strip_prefix("json:"))
            .and_then(|v| serde_json::from_str::<Value>(v).ok())
    };
    list.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    let key = p.get("key")?.as_str()?.to_owned();
                    let mk = |kind: &str,
                              d: &Value,
                              value: Value,
                              entries: Vec<String>,
                              ev: Vec<String>| Pref {
                        title: s(d, &["title"]).unwrap_or_else(|| key.clone()),
                        summary: s(d, &["summary"]),
                        key: key.clone(),
                        kind: kind.into(),
                        value,
                        entries,
                        entry_values: ev,
                        enabled: true,
                    };
                    if let Some(d) = p.get("listPreference") {
                        let ev = strs(d.get("entryValues"));
                        let idx = d.get("valueIndex").and_then(Value::as_u64).unwrap_or(0) as usize;
                        let v = saved
                            .get(&key)
                            .cloned()
                            .or_else(|| ev.get(idx).cloned())
                            .unwrap_or_default();
                        return Some(mk("list", d, json!(v), strs(d.get("entries")), ev));
                    }
                    if let Some(d) = p.get("editTextPreference") {
                        let v = saved
                            .get(&key)
                            .cloned()
                            .or_else(|| s(d, &["value"]))
                            .unwrap_or_default();
                        return Some(mk("text", d, json!(v), vec![], vec![]));
                    }
                    if let Some(d) = p
                        .get("switchPreferenceCompat")
                        .or_else(|| p.get("checkBoxPreference"))
                    {
                        let v = json_saved(&key)
                            .and_then(|v| v.as_bool())
                            .or_else(|| d.get("value").and_then(Value::as_bool))
                            .unwrap_or(false);
                        return Some(mk("switch", d, json!(v), vec![], vec![]));
                    }
                    if let Some(d) = p.get("multiSelectListPreference") {
                        let v = json_saved(&key).unwrap_or_else(|| json!(strs(d.get("values"))));
                        return Some(mk(
                            "multi",
                            d,
                            v,
                            strs(d.get("entries")),
                            strs(d.get("entryValues")),
                        ));
                    }
                    None
                })
                .collect()
        })
        .unwrap_or_default()
}

/// How a changed setting is stored: plain text for strings, `json:` plus JSON for switches and multi-selects.
pub fn encode_pref(value: &Value) -> String {
    match value {
        Value::String(t) => t.clone(),
        other => format!("json:{other}"),
    }
}

impl MangayomiSource {
    /// Reads `mangayomiSources` from the script and builds one source per entry.
    /// Runs the script, so it happens on a blocking thread.
    pub async fn load(
        code: &str,
        policy: NetPolicy,
        prefs: HashMap<String, String>,
    ) -> Result<Vec<Self>, String> {
        let code = code.to_owned();
        tokio::task::spawn_blocking(move || Self::load_blocking(&code, policy, prefs))
            .await
            .map_err(|e| e.to_string())?
    }

    fn load_blocking(
        code: &str,
        policy: NetPolicy,
        prefs: HashMap<String, String>,
    ) -> Result<Vec<Self>, String> {
        let probe = RunSpec {
            code: code.into(),
            source_json: "{}".into(),
            prefs: HashMap::new(),
            policy,
        };
        let raw = run(
            &probe,
            "Promise.resolve(JSON.stringify(typeof mangayomiSources === 'undefined' ? [] : mangayomiSources))",
        )?;
        let list: Vec<Value> = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        if list.is_empty() {
            return Err("script has no mangayomiSources".into());
        }
        Ok(list
            .into_iter()
            .map(|m| {
                let is_manga = m.get("isManga").and_then(Value::as_bool).unwrap_or(true);
                let info = SourceInfo {
                    id: m
                        .get("id")
                        .map(|i| i.to_string().trim_matches('"').to_owned())
                        .unwrap_or_default(),
                    name: s(&m, &["name"]).unwrap_or_else(|| "Unnamed".into()),
                    lang: s(&m, &["lang"]).unwrap_or_else(|| "all".into()),
                    kind: if is_manga {
                        MediaKind::Manga
                    } else {
                        MediaKind::Anime
                    },
                    nsfw: m.get("isNsfw").and_then(Value::as_bool).unwrap_or(false),
                    version: s(&m, &["version"]).unwrap_or_default(),
                    icon: s(&m, &["iconUrl"]),
                };
                let spec = RunSpec {
                    code: code.into(),
                    source_json: m.to_string(),
                    prefs: prefs.clone(),
                    policy,
                };
                Self { info, spec }
            })
            .collect())
    }

    async fn call(&self, method: &str, args: Value) -> SourceResult<Value> {
        let spec = self.spec.clone();
        let lit = serde_json::to_string(&args.to_string()).unwrap();
        let js = format!(
            "(async()=>{{ const e=new DefaultExtension(); const r=await e.{method}(...JSON.parse({lit})); return JSON.stringify(r===undefined?null:r); }})()"
        );
        let out = tokio::task::spawn_blocking(move || run(&spec, &js))
            .await
            .map_err(|e| SourceError::Script(e.to_string()))?
            .map_err(SourceError::Script)?;
        serde_json::from_str(&out).map_err(|e| SourceError::Data(e.to_string()))
    }

    /// A page of titles. A script that doesn't return a `list` is an error, not an empty page: an empty grid
    /// would look like "nothing here" when the script is broken.
    fn page(v: Value) -> SourceResult<EntryPage> {
        let list = v
            .get("list")
            .and_then(Value::as_array)
            .ok_or_else(|| SourceError::Data("the source returned no list of titles".into()))?;
        let entries = list
            .iter()
            .filter_map(|e| {
                Some(Entry {
                    title: s(e, &["name", "title"])?,
                    url: s(e, &["link", "url"])?,
                    image: s(e, &["imageUrl", "image", "cover"]),
                })
            })
            .collect();
        Ok(EntryPage {
            entries,
            has_next: v
                .get("hasNextPage")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }
}

#[async_trait]
impl Source for MangayomiSource {
    fn info(&self) -> &SourceInfo {
        &self.info
    }

    async fn popular(&self, page: u32) -> SourceResult<EntryPage> {
        Self::page(self.call("getPopular", json!([page])).await?)
    }

    async fn latest(&self, page: u32) -> SourceResult<EntryPage> {
        Self::page(self.call("getLatestUpdates", json!([page])).await?)
    }

    async fn search(&self, query: &str, page: u32) -> SourceResult<EntryPage> {
        Self::page(self.call("search", json!([query, page, []])).await?)
    }

    async fn prefs(&self) -> SourceResult<Vec<Pref>> {
        let v = self.call("getSourcePreferences", json!([])).await?;
        Ok(js_prefs(&v, &self.spec.prefs))
    }

    async fn detail(&self, url: &str) -> SourceResult<Detail> {
        let v = self.call("getDetail", json!([url])).await?;
        let list = v
            .get("chapters")
            .or_else(|| v.get("episodes"))
            .and_then(Value::as_array);
        let chapters = list
            .map(|a| {
                a.iter()
                    .filter_map(|c| {
                        Some(Chapter {
                            name: s(c, &["name", "title"]).unwrap_or_else(|| "Untitled".into()),
                            url: s(c, &["url", "link"])?,
                            date: c.get("dateUpload").and_then(num_ms),
                            scanlator: s(c, &["scanlator"]),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let genres = match v.get("genre") {
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(|g| g.as_str().map(str::to_owned))
                .collect(),
            Some(Value::String(t)) => t
                .split(',')
                .map(|x| x.trim().to_owned())
                .filter(|x| !x.is_empty())
                .collect(),
            _ => vec![],
        };
        Ok(Detail {
            title: s(&v, &["name", "title"]),
            image: s(&v, &["imageUrl", "image"]),
            description: s(&v, &["description"]),
            author: s(&v, &["author"]),
            genres,
            status: v.get("status").and_then(status_text),
            chapters,
        })
    }

    async fn videos(&self, url: &str) -> SourceResult<Vec<Video>> {
        let v = self.call("getVideoList", json!([url])).await?;
        let arr = v
            .as_array()
            .ok_or_else(|| SourceError::Data("expected a list of videos".into()))?;
        Ok(arr
            .iter()
            .filter_map(|x| {
                let subtitles = x
                    .get("subtitles")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|t| {
                                Some(Subtitle {
                                    url: s(t, &["file", "url"])?,
                                    label: s(t, &["label", "lang"])
                                        .unwrap_or_else(|| "Subtitles".into()),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                Some(Video {
                    url: s(x, &["url"])?,
                    quality: s(x, &["quality"]).unwrap_or_else(|| "Auto".into()),
                    headers: headers_of(x.get("headers")),
                    subtitles,
                    ..Default::default()
                })
            })
            .collect())
    }

    async fn pages(&self, url: &str) -> SourceResult<Vec<PageImage>> {
        let v = self.call("getPageList", json!([url])).await?;
        let arr = v
            .as_array()
            .ok_or_else(|| SourceError::Data("expected a list of pages".into()))?;
        Ok(arr
            .iter()
            .filter_map(|p| match p {
                Value::String(u) => Some(PageImage {
                    url: u.clone(),
                    headers: vec![],
                }),
                o => Some(PageImage {
                    url: s(o, &["url"])?,
                    headers: headers_of(o.get("headers")),
                }),
            })
            .collect())
    }
}
