//! Parses a repo index (or a single module manifest) into installable entries.
use koma_core::MediaKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IndexEntry {
    /// Stable key for this entry within the repo.
    pub key: String,
    pub name: String,
    pub lang: String,
    pub kind: MediaKind,
    pub version: String,
    pub icon: Option<String>,
    pub nsfw: bool,
    /// "mangayomi" or "sora"
    pub format: String,
    pub code_url: String,
    /// Sora manifests are kept so the module can be built without refetching.
    pub manifest: Option<Value>,
}

#[derive(Debug, Default)]
pub struct ParsedIndex {
    pub entries: Vec<IndexEntry>,
    /// Entries that exist but use a format Koma can't run (APK or Dart sources).
    pub skipped: usize,
}

fn st(v: &Value, k: &str) -> Option<String> {
    v.get(k)
        .and_then(Value::as_str)
        .filter(|x| !x.is_empty())
        .map(str::to_owned)
}

fn one(v: &Value) -> Option<IndexEntry> {
    if let Some(url) = st(v, "scriptUrl") {
        let name = st(v, "sourceName").or_else(|| st(v, "name"))?;
        return Some(IndexEntry {
            key: url.clone(),
            name,
            lang: st(v, "language").unwrap_or_else(|| "all".into()),
            kind: MediaKind::Anime,
            version: st(v, "version").unwrap_or_default(),
            icon: st(v, "iconUrl"),
            nsfw: false,
            format: "sora".into(),
            code_url: url,
            manifest: Some(v.clone()),
        });
    }
    let url = st(v, "sourceCodeUrl")?;
    // sourceCodeLanguage: 1 is JavaScript, 0 is Dart.
    if v.get("sourceCodeLanguage")
        .and_then(Value::as_i64)
        .unwrap_or(1)
        != 1
    {
        return None;
    }
    let is_manga = v.get("isManga").and_then(Value::as_bool).unwrap_or(true);
    Some(IndexEntry {
        key: v
            .get("id")
            .map(|i| i.to_string())
            .unwrap_or_else(|| url.clone()),
        name: st(v, "name")?,
        lang: st(v, "lang").unwrap_or_else(|| "all".into()),
        kind: if is_manga {
            MediaKind::Manga
        } else {
            MediaKind::Anime
        },
        version: st(v, "version").unwrap_or_default(),
        icon: st(v, "iconUrl"),
        nsfw: v.get("isNsfw").and_then(Value::as_bool).unwrap_or(false),
        format: "mangayomi".into(),
        code_url: url,
        manifest: None,
    })
}

// ---- Android extension repos (Mihon and Aniyomi) ----

fn varint(b: &[u8], i: &mut usize) -> Option<u64> {
    let (mut r, mut s) = (0u64, 0u32);
    loop {
        let c = *b.get(*i)?;
        *i += 1;
        r |= u64::from(c & 0x7f).checked_shl(s)?;
        if c & 0x80 == 0 {
            return Some(r);
        }
        s += 7;
        if s > 63 {
            return None;
        }
    }
}

/// Splits a protobuf message into (field number, wire value). Varints come back as `Err(value)`.
type Field<'a> = (u64, std::result::Result<&'a [u8], u64>);

fn fields(b: &[u8]) -> Option<Vec<Field<'_>>> {
    let (mut i, mut out) = (0, Vec::new());
    while i < b.len() {
        let k = varint(b, &mut i)?;
        match k & 7 {
            0 => out.push((k >> 3, Err(varint(b, &mut i)?))),
            2 => {
                let n = usize::try_from(varint(b, &mut i)?).ok()?;
                let end = i.checked_add(n).filter(|e| *e <= b.len())?;
                out.push((k >> 3, Ok(&b[i..end])));
                i = end;
            }
            1 => i = i.checked_add(8).filter(|e| *e <= b.len())?,
            5 => i = i.checked_add(4).filter(|e| *e <= b.len())?,
            _ => return None,
        }
    }
    Some(out)
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// One source inside an Android extension, as listed by the repo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApkSourceRef {
    pub id: String,
    pub name: String,
    pub lang: String,
}

fn apk_entry(
    pkg: String,
    name: String,
    apk: String,
    version: String,
    nsfw: bool,
    srcs: Vec<ApkSourceRef>,
) -> Option<IndexEntry> {
    let kind = if pkg.contains(".animeextension.") {
        MediaKind::Anime
    } else {
        MediaKind::Manga
    };
    let first = srcs.first().map(|s| s.lang.clone());
    let lang = match first {
        Some(l) if srcs.iter().all(|s| s.lang == l) => l,
        _ => "multi".into(),
    };
    let manifest = serde_json::json!({ "pkg": pkg, "sources": srcs });
    Some(IndexEntry {
        key: pkg,
        name,
        lang,
        kind,
        version,
        icon: None,
        nsfw,
        format: "apk".into(),
        code_url: apk,
        manifest: Some(manifest),
    })
}

/// Repo index in the current protobuf layout (gzip-compressed): field 101 holds the list, one repeated field-1 message per extension.
fn parse_pb(raw: &[u8]) -> Result<ParsedIndex, String> {
    use std::io::Read;
    let mut data = Vec::new();
    flate2::read::GzDecoder::new(raw)
        .take(64 * 1024 * 1024)
        .read_to_end(&mut data)
        .map_err(|e| format!("bad gzip: {e}"))?;
    let bad = || "not a repo index".to_string();
    let top = fields(&data).ok_or_else(bad)?;
    let mut out = ParsedIndex::default();
    for (f, v) in top {
        let (101, Ok(list)) = (f, v) else { continue };
        let Some(items) = fields(list) else {
            return Err(bad());
        };
        for (_, item) in items.into_iter().filter(|(k, _)| *k == 1) {
            let Ok(ext) = item else { continue };
            let Some(fs) = fields(ext) else {
                out.skipped += 1;
                continue;
            };
            let (mut name, mut pkg, mut apk, mut ver, mut srcs) = (
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                Vec::new(),
            );
            for (k, v) in fs {
                match (k, v) {
                    (1, Ok(b)) => name = text(b),
                    (2, Ok(b)) => pkg = text(b),
                    (3, Ok(b)) => {
                        if let Some(u) = fields(b)
                            .and_then(|x| x.into_iter().find(|(k, _)| *k == 1))
                            .and_then(|(_, v)| v.ok())
                        {
                            apk = text(u);
                        }
                    }
                    (6, Ok(b)) => ver = text(b),
                    // the source list is field 8 in some repos and field 9 in newer ones
                    (8 | 9, Ok(b)) => {
                        if let Some(s) = fields(b) {
                            let (mut id, mut nm, mut lang) =
                                (String::new(), String::new(), String::new());
                            for (k, v) in s {
                                match (k, v) {
                                    (1, Err(n)) => id = n.to_string(),
                                    (2, Ok(b)) => nm = text(b),
                                    (3, Ok(b)) => lang = text(b),
                                    _ => {}
                                }
                            }
                            if !id.is_empty() {
                                srcs.push(ApkSourceRef { id, name: nm, lang });
                            }
                        }
                    }
                    _ => {}
                }
            }
            if apk.is_empty() || pkg.is_empty() || srcs.is_empty() {
                out.skipped += 1;
            } else if let Some(e) = apk_entry(pkg, name, apk, ver, false, srcs) {
                out.entries.push(e);
            }
        }
    }
    if out.entries.is_empty() && out.skipped == 0 {
        return Err("that index lists no extensions".into());
    }
    Ok(out)
}

/// Older JSON layout for Android repos: `apk` is a file name under `<repo dir>/apk/`.
fn apk_json(v: &Value, base: &str) -> Option<IndexEntry> {
    let apk = st(v, "apk")?;
    let pkg = st(v, "pkg")?;
    let url = if apk.starts_with("http") {
        apk
    } else {
        format!("{}/apk/{apk}", base.rsplit_once('/').map_or(base, |x| x.0))
    };
    let srcs = v
        .get("sources")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|s| {
                    let id = s.get("id").map(|i| {
                        i.as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| i.to_string())
                    })?;
                    Some(ApkSourceRef {
                        id,
                        name: st(s, "name").unwrap_or_default(),
                        lang: st(s, "lang").unwrap_or_default(),
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if srcs.is_empty() {
        return None;
    }
    apk_entry(
        pkg,
        st(v, "name")?,
        url,
        st(v, "version").unwrap_or_default(),
        v.get("nsfw").and_then(Value::as_i64) == Some(1),
        srcs,
    )
}

/// Parses whatever a repo URL returned: gzip protobuf, JSON for Android extensions, Mangayomi or Sora JSON.
/// `base` is the URL it came from, used to resolve relative APK names.
pub fn parse_index_bytes(raw: &[u8], base: &str) -> Result<ParsedIndex, String> {
    if raw.starts_with(&[0x1f, 0x8b]) {
        return parse_pb(raw);
    }
    let text = std::str::from_utf8(raw).map_err(|_| "that isn't a repo index".to_string())?;
    let mut p = parse_index(text)?;
    // JSON entries with `pkg`+`apk` were counted as skipped by the script parser; recover them.
    if p.skipped > 0
        && let Ok(Value::Array(items)) = serde_json::from_str::<Value>(text)
    {
        let apks: Vec<IndexEntry> = items
            .iter()
            .filter(|v| one(v).is_none())
            .filter_map(|v| apk_json(v, base))
            .collect();
        p.skipped -= apks.len();
        p.entries.extend(apks);
    }
    Ok(p)
}

pub fn parse_index(text: &str) -> Result<ParsedIndex, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    let items: Vec<&Value> = match &v {
        Value::Array(a) => a.iter().collect(),
        Value::Object(_) => vec![&v],
        _ => return Err("unexpected index shape".into()),
    };
    let mut out = ParsedIndex::default();
    for it in items {
        match one(it) {
            Some(e) => out.entries.push(e),
            None => out.skipped += 1,
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mangayomi_and_skips_other_formats() {
        let t = r#"[
          {"name":"A","id":1,"lang":"en","isManga":false,"version":"1.0","sourceCodeUrl":"https://x/a.js","sourceCodeLanguage":1},
          {"name":"B","id":2,"lang":"en","isManga":true,"sourceCodeUrl":"https://x/b.dart","sourceCodeLanguage":0},
          {"name":"C","pkg":"eu.kanade.tachiyomi.extension.en.c","apk":"c.apk"},
          {"name":"D","id":4,"isManga":true,"sourceCodeUrl":""}
        ]"#;
        let p = parse_index(t).unwrap();
        assert_eq!(p.entries.len(), 1);
        assert_eq!(p.entries[0].kind, MediaKind::Anime);
        assert_eq!(p.skipped, 3);
    }

    #[test]
    fn json_apk_entries_resolve_relative_names() {
        let t = r#"[{"name":"C","pkg":"eu.kanade.tachiyomi.animeextension.en.c","apk":"c.apk","version":"1.0","nsfw":0,
          "sources":[{"name":"C","lang":"en","id":"7"}]}]"#;
        let p = parse_index_bytes(t.as_bytes(), "https://h.test/o/repo/index.min.json").unwrap();
        assert_eq!(p.skipped, 0);
        assert_eq!(p.entries[0].code_url, "https://h.test/o/repo/apk/c.apk");
        assert_eq!(p.entries[0].kind, MediaKind::Anime);
        assert_eq!(p.entries[0].format, "apk");
    }

    fn put_varint(out: &mut Vec<u8>, mut n: u64) {
        while n >= 0x80 {
            out.push((n & 0x7f) as u8 | 0x80);
            n >>= 7;
        }
        out.push(n as u8);
    }
    fn put_bytes(out: &mut Vec<u8>, field: u64, b: &[u8]) {
        put_varint(out, field << 3 | 2);
        put_varint(out, b.len() as u64);
        out.extend_from_slice(b);
    }

    #[test]
    fn parses_gzip_protobuf_index() {
        use std::io::Write;
        let mut src = Vec::new();
        put_varint(&mut src, 1 << 3);
        put_varint(&mut src, 9124545289113350724);
        put_bytes(&mut src, 2, b"Mock");
        put_bytes(&mut src, 3, b"en");
        let mut apk = Vec::new();
        put_bytes(&mut apk, 1, b"https://h.test/x.apk");
        let mut ext = Vec::new();
        put_bytes(&mut ext, 1, b"Mock");
        put_bytes(&mut ext, 2, b"eu.kanade.tachiyomi.extension.en.mock");
        put_bytes(&mut ext, 3, &apk);
        put_bytes(&mut ext, 6, b"1.6.1");
        put_bytes(&mut ext, 8, &src);
        let mut top = Vec::new();
        put_bytes(&mut top, 1, b"Repo");
        let mut list = Vec::new();
        put_bytes(&mut list, 1, &ext);
        put_bytes(&mut top, 101, &list);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&top).unwrap();
        let p = parse_index_bytes(&gz.finish().unwrap(), "https://h.test/index.pb").unwrap();
        assert_eq!(p.entries.len(), 1);
        let e = &p.entries[0];
        assert_eq!(
            (e.name.as_str(), e.lang.as_str(), e.version.as_str()),
            ("Mock", "en", "1.6.1")
        );
        assert_eq!(e.kind, MediaKind::Manga);
        assert_eq!(e.code_url, "https://h.test/x.apk");
        assert_eq!(
            e.manifest.as_ref().unwrap()["sources"][0]["id"],
            "9124545289113350724"
        );
        assert!(parse_index_bytes(&[0x1f, 0x8b, 1, 2], "x").is_err());
    }

    #[test]
    fn protobuf_sources_in_field_nine_and_stray_flags() {
        use std::io::Write;
        let mut src = Vec::new();
        put_varint(&mut src, 1 << 3);
        put_varint(&mut src, 42);
        put_bytes(&mut src, 2, b"Jelly (1)");
        put_bytes(&mut src, 3, b"all");
        let mut apk = Vec::new();
        put_bytes(&mut apk, 1, b"https://h.test/j.apk");
        let mut ext = Vec::new();
        put_bytes(&mut ext, 1, b"Jelly");
        put_bytes(&mut ext, 2, b"eu.kanade.tachiyomi.animeextension.all.jelly");
        put_bytes(&mut ext, 3, &apk);
        put_varint(&mut ext, 8 << 3);
        put_varint(&mut ext, 1);
        put_bytes(&mut ext, 9, &src);
        let mut list = Vec::new();
        put_bytes(&mut list, 1, &ext);
        let mut top = Vec::new();
        put_bytes(&mut top, 101, &list);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&top).unwrap();
        let p = parse_index_bytes(&gz.finish().unwrap(), "https://h.test/index.pb").unwrap();
        assert_eq!((p.entries.len(), p.skipped), (1, 0));
        assert_eq!(p.entries[0].kind, MediaKind::Anime);
        assert_eq!(
            p.entries[0].manifest.as_ref().unwrap()["sources"][0]["id"],
            "42"
        );
    }

    /// Run with KOMA_TEST_PB=<path to a real index.pb> cargo test -p koma-ext real_pb -- --ignored
    #[test]
    #[ignore]
    fn real_pb_index() {
        let path = std::env::var("KOMA_TEST_PB").unwrap();
        let p = parse_index_bytes(&std::fs::read(path).unwrap(), "https://x/index.pb").unwrap();
        println!("{} entries, {} skipped", p.entries.len(), p.skipped);
        for e in p.entries.iter().take(5) {
            let n = e.manifest.as_ref().unwrap()["sources"]
                .as_array()
                .map_or(0, Vec::len);
            println!(
                "{} | {:?} | {} | {} | {n} sources",
                e.name, e.kind, e.lang, e.code_url
            );
        }
        assert!(!p.entries.is_empty());
    }

    #[test]
    fn parses_single_sora_manifest_and_lists() {
        let m = r#"{"sourceName":"M","version":"1.0.0","language":"English","scriptUrl":"https://x/m.js"}"#;
        let p = parse_index(m).unwrap();
        assert_eq!(p.entries[0].format, "sora");
        let l = parse_index(&format!("[{m},{m}]")).unwrap();
        assert_eq!(l.entries.len(), 2);
        assert!(parse_index("nope").is_err());
    }
}
