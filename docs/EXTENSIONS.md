# Extension runtime spec

Findings from reading real extension repos on 2026-12-06. Koma bundles no sources.

## Licences
- Mangayomi app and the extension repos checked are Apache-2.0.
- Sora (the app) is GPL-3.0 and archived. Its module format is a convention, not code.
- Koma copies no code from either. We implement the documented contracts from scratch, so licences don't bind us. Individual extensions keep their own licences and are never shipped by us.

## Mangayomi format (JS)
One `.js` file per source. It declares metadata, then a class:

    const mangayomiSources = [{ name, id, baseUrl, apiUrl, lang, isManga, isNsfw, version, ... }];
    class DefaultExtension extends MProvider { ... }

Repo index: a JSON array of source records, each with `sourceCodeUrl`, `version`, `isManga`, `lang`, `name`.

Methods the host calls:

| Method | Returns |
|---|---|
| getPopular(page) | { list: [{name, imageUrl, link}], hasNextPage } |
| getLatestUpdates(page) | same |
| search(query, page, filters) | same |
| getDetail(url) | { description, author, genre[], status, chapters: [{name, url, dateUpload, scanlator}] } |
| getVideoList(url) | [{ url, originalUrl, quality, headers?, subtitles? }] |
| getPageList(url) | [string] or [{ url, headers }] |

Optional: getFilterList(), getSourcePreferences(), getHeaders(url).
Pages start at 1. `status` is an int: 0 ongoing, 1 complete, 2 hiatus, 3 canceled, 4 publishing finished, 5 unknown. `dateUpload` is epoch milliseconds as a string.

Globals the scripts use (counted across 25 real files):
- `Client` with get/post/put/delete: returns { body, statusCode, headers }
- `Document` / elements: selectFirst, select, attr, text, html, outerHtml, innerHtml, className, getHref, getSrc
- `SharedPreferences` (get, getString), `this.getPreference`, `this.source`
- string helpers: substringAfter, substringAfterLast, substringBefore, substringBeforeLast, substringBetween
- console.log, atob, btoa, URL, encodeURIComponent
- later: unpackJs, AES helpers (encryptAESCryptoJS, decryptAESCryptoJS, cryptoHandler)

## Sora format (JS + JSON)
A JSON manifest (sourceName, version, language, baseUrl, searchBaseUrl, scriptUrl, streamType, asyncJS, type) plus one script exposing:
- searchResults(keyword) -> JSON string [{title, image, href}]
- extractDetails(url) -> JSON string [{description, aliases, airdate}]
- extractEpisodes(url) -> JSON string of episodes
- extractStreamUrl(url) -> stream URL
- host function `fetchv2(url, headers, method, body)`
Anime and shows only. No manga. Adapter comes after Mangayomi. Episode and stream return shapes need confirming against a real module before coding.

## Koma design
- `koma-core` defines the one `Source` trait and plain data types (Entry, Page, Detail, Chapter, Video, PageImage).
- `koma-ext` holds the JS runtime (QuickJS via rquickjs) and one adapter per format. Each adapter implements `Source`.
- Host functions are synchronous and run on a blocking thread. A fresh JS runtime per call keeps sources isolated.
- Sandbox: no file or process access from JS. HTTP only to http/https. Loopback and private addresses are blocked unless a test turns that on. Memory cap 256 MB, 60 s run limit, 30 s per request.
- The DOM lives in Rust (scraper). JS holds integer handles.
