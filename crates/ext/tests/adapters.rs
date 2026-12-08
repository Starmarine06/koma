use koma_core::{MediaKind, Source};
use koma_ext::{mangayomi::MangayomiSource, net::NetPolicy, sora::SoraSource};
use serde_json::json;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;

fn mock_site() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
            let (ctype, body) = if path.starts_with("/popular") {
                ("text/html", r#"<div class="grid"><a class="card" href="/show/1"><img data-src="/i/1.jpg"><span>Alpha</span></a><a class="card" href="/show/2"><img data-src="/i/2.jpg"><span>Beta</span></a></div><a class="next" href="/popular?page=2">next</a>"#.to_string())
            } else if path.starts_with("/search") {
                (
                    "application/json",
                    r#"[{"t":"Alpha","u":"/show/1","i":"/i/1.jpg"}]"#.to_string(),
                )
            } else if path.starts_with("/show/") {
                ("text/html", r#"<h1>Alpha</h1><p class="d">A <b>great</b> show.</p><ul><li><a href="/ep/2">Episode 2</a></li><li><a href="/ep/1">Episode 1</a></li></ul>"#.to_string())
            } else if path.starts_with("/stream/") {
                ("application/json", r#"{"streams":[{"title":"720p","u":"http://cdn/720.m3u8"},{"title":"1080p","u":"http://cdn/1080.m3u8"}]}"#.to_string())
            } else if path.starts_with("/pages/") {
                (
                    "text/html",
                    r#"<img class="pg" src="/p/1.png"><img class="pg" src="/p/2.png">"#.to_string(),
                )
            } else {
                ("text/plain", "nope".into())
            };
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    format!("http://127.0.0.1:{port}")
}

const LOCAL: NetPolicy = NetPolicy { allow_local: true };

fn mangayomi_code(base: &str, is_manga: bool) -> String {
    format!(
        r#"
const mangayomiSources = [{{ "name": "Mock", "id": 42, "lang": "en", "baseUrl": "{base}", "isManga": {is_manga}, "version": "1.0.0", "isNsfw": false }}];
class DefaultExtension extends MProvider {{
  constructor() {{ super(); this.client = new Client(); }}
  getSourcePreferences() {{ return [{{ key: "q", listPreference: {{ title: "Q", valueIndex: 1, entries: ["a","b"], entryValues: ["720", "1080"] }} }}]; }}
  async list(url) {{
    const doc = new Document((await this.client.get(url)).body);
    const list = doc.select("a.card").map(a => ({{ name: a.selectFirst("span").text, link: a.getHref, imageUrl: this.source.baseUrl + a.selectFirst("img").getSrc }}));
    return {{ list, hasNextPage: doc.selectFirst("a.next") != null }};
  }}
  async getPopular(page) {{ return this.list(this.source.baseUrl + "/popular?page=" + page); }}
  async getLatestUpdates(page) {{ return this.getPopular(page); }}
  async search(q, page, filters) {{
    const r = JSON.parse((await this.client.get(this.source.baseUrl + "/search?q=" + encodeURIComponent(q))).body);
    return {{ list: r.map(x => ({{ name: x.t, link: x.u, imageUrl: x.i }})), hasNextPage: false }};
  }}
  async getDetail(url) {{
    const doc = new Document((await this.client.get(this.source.baseUrl + url)).body);
    return {{
      description: doc.selectFirst("p.d").text, author: "Someone", genre: ["Action", "Drama"], status: 0,
      chapters: doc.select("li a").map(a => ({{ name: a.text, url: a.getHref, dateUpload: "1700000000000" }}))
    }};
  }}
  async getVideoList(url) {{
    const r = JSON.parse((await this.client.get(this.source.baseUrl + "/stream/1")).body);
    const pref = new SharedPreferences().get("q");
    const vids = r.streams.map(s => ({{ url: s.u, originalUrl: s.u, quality: s.title, headers: {{ Referer: this.source.baseUrl }} }}));
    return vids.sort((a, b) => (b.quality.startsWith(pref) ? 1 : 0) - (a.quality.startsWith(pref) ? 1 : 0));
  }}
  async getPageList(url) {{
    const doc = new Document((await this.client.get(this.source.baseUrl + "/pages/1")).body);
    return doc.select("img.pg").map(i => this.source.baseUrl + i.getSrc);
  }}
}}
"#
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn mangayomi_source_full_flow() {
    let base = mock_site();
    let srcs = MangayomiSource::load(&mangayomi_code(&base, false), LOCAL, HashMap::new())
        .await
        .unwrap();
    let s = &srcs[0];
    assert_eq!(
        (s.info().name.as_str(), s.info().id.as_str(), s.info().kind),
        ("Mock", "42", MediaKind::Anime)
    );

    let p = s.popular(1).await.unwrap();
    assert_eq!(p.entries.len(), 2);
    assert!(p.has_next);
    assert_eq!(p.entries[0].title, "Alpha");
    assert_eq!(p.entries[0].url, "/show/1");
    assert_eq!(
        p.entries[0].image.as_deref(),
        Some(format!("{base}/i/1.jpg").as_str())
    );

    assert_eq!(
        s.search("alpha", 1).await.unwrap().entries[0].url,
        "/show/1"
    );

    let d = s.detail("/show/1").await.unwrap();
    assert_eq!(d.description.as_deref(), Some("A great show."));
    assert_eq!(d.genres, vec!["Action", "Drama"]);
    assert_eq!(d.status.as_deref(), Some("ongoing"));
    assert_eq!(d.chapters.len(), 2);
    assert_eq!(d.chapters[0].name, "Episode 2");
    assert_eq!(d.chapters[0].date, Some(1700000000000));

    // Default preference (1080) puts 1080p first.
    let v = s.videos("/ep/1").await.unwrap();
    assert_eq!(v[0].quality, "1080p");
    assert_eq!(v[0].headers[0].0, "Referer");

    // A user preference overrides the default.
    let mut prefs = HashMap::new();
    prefs.insert("q".to_string(), "720".to_string());
    let s2 = &MangayomiSource::load(&mangayomi_code(&base, false), LOCAL, prefs)
        .await
        .unwrap()[0];
    assert_eq!(s2.videos("/ep/1").await.unwrap()[0].quality, "720p");

    let m = &MangayomiSource::load(&mangayomi_code(&base, true), LOCAL, HashMap::new())
        .await
        .unwrap()[0];
    let pages = m.pages("/ch/1").await.unwrap();
    assert_eq!(pages.len(), 2);
    assert!(pages[1].url.ends_with("/p/2.png"));
}

#[tokio::test(flavor = "multi_thread")]
async fn broken_script_gives_an_error_not_a_hang() {
    let code = r#"const mangayomiSources=[{"name":"Bad","id":1,"isManga":true}]; class DefaultExtension extends MProvider { async getPopular(p){ throw new Error("site changed"); } }"#;
    let s = &MangayomiSource::load(code, LOCAL, HashMap::new())
        .await
        .unwrap()[0];
    let e = s.popular(1).await.unwrap_err().to_string();
    assert!(e.contains("site changed"), "{e}");
    assert!(
        MangayomiSource::load("var x = 1;", LOCAL, HashMap::new())
            .await
            .is_err()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sora_module_full_flow() {
    let base = mock_site();
    let manifest = json!({"sourceName":"MockSora","version":"1.0.0","language":"English","scriptUrl":"https://x/mock.js","asyncJS":true});
    let code = format!(
        r#"
async function searchResults(keyword) {{
  const r = await fetchv2("{base}/search?q=" + encodeURIComponent(keyword));
  const j = await r.json();
  return JSON.stringify(j.map(x => ({{ title: x.t, image: x.i, href: x.u }})));
}}
async function extractDetails(url) {{ return JSON.stringify([{{ description: "Sora desc", aliases: "N/A", airdate: "2024" }}]); }}
async function extractEpisodes(url) {{ return JSON.stringify([{{ href: "/ep/1", number: 1 }}, {{ href: "/ep/2", number: 2 }}]); }}
async function extractStreamUrl(url) {{
  const r = await fetchv2("{base}/stream/1"); const j = await r.json();
  return JSON.stringify({{ streams: ["720p", j.streams[0].u, "1080p", j.streams[1].u], subtitles: "http://cdn/en.vtt" }});
}}
"#
    );
    let s = SoraSource::new(&manifest, &code, LOCAL, HashMap::new()).unwrap();
    assert_eq!(s.info().kind, MediaKind::Anime);
    assert!(s.popular(1).await.is_err());
    let r = s.search("alpha", 1).await.unwrap();
    assert_eq!(r.entries[0].title, "Alpha");
    assert!(s.search("alpha", 2).await.unwrap().entries.is_empty());
    let d = s.detail("/show/1").await.unwrap();
    assert_eq!(d.description.as_deref(), Some("Sora desc"));
    assert_eq!(d.chapters[1].name, "Episode 2");
    let v = s.videos("/ep/1").await.unwrap();
    assert_eq!(v.len(), 2);
    assert_eq!(v[1].quality, "1080p");
    assert_eq!(v[0].subtitles[0].url, "http://cdn/en.vtt");
}

#[tokio::test(flavor = "multi_thread")]
async fn sora_bare_url_stream() {
    let manifest = json!({"sourceName":"B","scriptUrl":"https://x/b.js"});
    let s = SoraSource::new(
        &manifest,
        "async function extractStreamUrl(u){ return 'https://cdn/x.m3u8'; }",
        LOCAL,
        HashMap::new(),
    )
    .unwrap();
    assert_eq!(s.videos("u").await.unwrap()[0].url, "https://cdn/x.m3u8");
}

#[tokio::test]
async fn js_settings_are_listed_with_saved_values_and_typed_back() {
    let code = r#"
const mangayomiSources = [{ "name": "P", "id": 7, "lang": "en", "baseUrl": "http://x.test", "isManga": false, "version": "1", "isNsfw": false }];
class DefaultExtension extends MProvider {
  getSourcePreferences() { return [
    { key: "q", listPreference: { title: "Quality", summary: "", valueIndex: 1, entries: ["a","b"], entryValues: ["720","1080"] } },
    { key: "tok", editTextPreference: { title: "Token", summary: "your token", value: "", dialogTitle: "t", dialogMessage: "" } },
    { key: "sub", switchPreferenceCompat: { title: "Subs", summary: "", value: true } },
    { key: "mx", multiSelectListPreference: { title: "Mirrors", summary: "", entries: ["one","two"], entryValues: ["1","2"], values: ["1"] } },
  ]; }
  async getPopular(p) { const P = new SharedPreferences(); return { list: [{ name: typeof P.get("sub") + ":" + P.get("mx").join("+") + ":" + P.get("q"), link: "/x" }], hasNextPage: false }; }
}"#;
    let mut saved = std::collections::HashMap::new();
    let list = MangayomiSource::load(code, LOCAL, saved.clone())
        .await
        .unwrap();
    let prefs = list[0].prefs().await.unwrap();
    assert_eq!(prefs.len(), 4);
    assert_eq!(
        prefs[0].value,
        serde_json::json!("1080"),
        "default comes from valueIndex"
    );
    assert_eq!(prefs[2].value, serde_json::json!(true));
    saved.insert(
        "sub".into(),
        koma_ext::mangayomi::encode_pref(&serde_json::json!(false)),
    );
    saved.insert(
        "mx".into(),
        koma_ext::mangayomi::encode_pref(&serde_json::json!(["1", "2"])),
    );
    saved.insert("q".into(), "720".into());
    let list = MangayomiSource::load(code, LOCAL, saved).await.unwrap();
    let prefs = list[0].prefs().await.unwrap();
    assert_eq!(
        (prefs[0].value.clone(), prefs[2].value.clone()),
        (serde_json::json!("720"), serde_json::json!(false))
    );
    let got = list[0].popular(1).await.unwrap();
    assert_eq!(
        got.entries[0].title, "boolean:1+2:720",
        "scripts see typed values"
    );
}
