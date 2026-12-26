//! Taste-based recommendations.
//!
//! What the user has watched, how far they got, what they dropped, what they favourited and what they played
//! recently in Koma all become a taste profile over genres and AniList's community tags. That profile is compared
//! with candidate shows (AniList's own "people who liked this also liked" lists plus popular shows in the user's
//! favourite genres). Candidates are ranked by similarity, community recommendation votes and quality, shows
//! the user has no way into (a sequel of something unseen) are pushed down, and the final list is re-ranked
//! so it isn't ten copies of the same thing.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: u64,
    pub title: String,
    pub cover: Option<String>,
    pub genres: Vec<String>,
    /// community tags with relevance 0..100, spoilers removed
    pub tags: Vec<(String, u32)>,
    pub avg: u32,
    pub pop: u32,
    pub eps: u32,
    pub format: String,
    pub year: u32,
    pub airing: String,
    pub prequels: Vec<u64>,
    /// weighted votes from AniList's "also liked" lists, filled in for candidates
    #[serde(default)]
    pub rec: f32,
    /// ids of the user's liked shows whose "also liked" list contains this one
    #[serde(default)]
    pub from: Vec<u64>,
    /// 0..1, how high it sits on AniList's trending chart (0 when it doesn't)
    #[serde(default)]
    pub trend: f32,
    /// episodes that have aired so far (the full count once finished, 0 when unknown)
    #[serde(default)]
    pub aired: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Seen {
    pub item: Item,
    pub status: String,
    /// 0 when the user didn't score it, else 0..10
    pub score: f32,
    pub progress: u32,
    /// unix seconds the entry last changed
    pub updated: u64,
    pub favourite: bool,
    /// 0..1, how recently it was played in Koma
    pub recent: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Params {
    pub half_life_years: f32,
    pub genre_w: f32,
    pub tag_w: f32,
    pub tag_min: u32,
    pub w_sim: f32,
    pub w_rec: f32,
    pub w_quality: f32,
    pub w_pop: f32,
    pub neg_w: f32,
    pub prequel_penalty: f32,
    pub mmr: f32,
    /// share of the similarity that comes from the closest liked shows rather than the average taste
    pub knn_mix: f32,
    pub knn_k: usize,
}
impl Default for Params {
    fn default() -> Self {
        // tuned against the user's own library (held-out finished shows ranked among popular unseen ones), see `eval::tune`
        Params { half_life_years: 3.0, genre_w: 1.0, tag_w: 1.0, tag_min: 70, w_sim: 3.0, w_rec: 0.35, w_quality: 0.1, w_pop: 1.3, neg_w: 0.6, prequel_penalty: 0.6, mmr: 0.8, knn_mix: 0.5, knn_k: 3 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rec {
    pub item: Item,
    pub score: f32,
    /// 0..99, shown as "87% match"
    pub matched: u32,
    /// what in the show lines up with the user's taste
    pub traits: Vec<String>,
    /// shows the user watched that this is most like
    pub because: Vec<String>,
    pub planned: bool,
    /// the parts of the score, for "why am I seeing this" (only filled in for the feed)
    #[serde(default)]
    pub why: Vec<(String, f32)>,
}

// ------------------------------------------------------------------ parsing

pub fn item_from_json(m: &Value) -> Option<Item> {
    let id = m.get("id")?.as_u64()?;
    let t = m.get("title")?;
    let title = t.get("english").and_then(Value::as_str).filter(|s| !s.is_empty()).or_else(|| t.get("romaji").and_then(Value::as_str))?.to_owned();
    let genres = m.get("genres").and_then(Value::as_array).map(|a| a.iter().filter_map(|g| g.as_str().map(str::to_owned)).collect()).unwrap_or_default();
    let tags = m
        .get("tags")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter(|t| !t.get("isMediaSpoiler").and_then(Value::as_bool).unwrap_or(false))
                .filter_map(|t| Some((t.get("name")?.as_str()?.to_owned(), t.get("rank")?.as_u64()? as u32)))
                .collect()
        })
        .unwrap_or_default();
    let prequels = m
        .pointer("/relations/edges")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter(|e| e.get("relationType").and_then(Value::as_str) == Some("PREQUEL") && e.pointer("/node/type").and_then(Value::as_str) == Some("ANIME"))
                .filter_map(|e| e.pointer("/node/id")?.as_u64())
                .collect()
        })
        .unwrap_or_default();
    let n = |k: &str| m.get(k).and_then(Value::as_u64).unwrap_or(0) as u32;
    Some(Item {
        id,
        title,
        cover: m.pointer("/coverImage/large").and_then(Value::as_str).map(str::to_owned),
        genres,
        tags,
        avg: n("averageScore"),
        pop: n("popularity"),
        eps: n("episodes"),
        format: m.get("format").and_then(Value::as_str).unwrap_or("").to_owned(),
        year: n("seasonYear"),
        airing: m.get("status").and_then(Value::as_str).unwrap_or("").to_owned(),
        prequels,
        rec: 0.0,
        from: vec![],
        trend: 0.0,
        aired: match m.pointer("/nextAiringEpisode/episode").and_then(Value::as_u64) {
            Some(next) => next.saturating_sub(1) as u32,
            None if m.get("status").and_then(Value::as_str) == Some("FINISHED") => n("episodes"),
            None => 0,
        },
    })
}

// ------------------------------------------------------------------ the model

type Vecf = HashMap<String, f32>;

fn features(i: &Item, p: &Params) -> Vecf {
    let mut v = Vecf::new();
    for g in &i.genres {
        v.insert(format!("g:{g}"), p.genre_w);
    }
    for (t, r) in &i.tags {
        if *r >= p.tag_min {
            v.insert(format!("t:{t}"), p.tag_w * (*r as f32 / 100.0));
        }
    }
    v
}

/// How much a library entry says about taste: positive for things enjoyed, negative for things abandoned.
pub fn affinity(s: &Seen, now: u64, p: &Params) -> f32 {
    let eps = if s.item.eps > 0 { s.item.eps } else { 12 } as f32;
    let base = match s.status.as_str() {
        "COMPLETED" => {
            if s.score > 0.0 { ((s.score - 5.5) / 3.5).clamp(-0.6, 1.2) } else { 0.8 }
        }
        "REPEATING" => 1.2,
        "CURRENT" => {
            if s.progress >= 2 { 0.6 + 0.4 * (s.progress as f32 / eps.min(12.0)).min(1.0) } else { 0.2 }
        }
        "PAUSED" => 0.2,
        "PLANNING" => 0.15,
        "DROPPED" => -(0.95 - 0.75 * (s.progress as f32 / eps.min(12.0)).min(1.0)),
        _ => 0.0,
    };
    let mut a = base;
    // keeping up with a show week by week as it airs says more than binging it later
    if s.status == "CURRENT" && s.item.airing == "RELEASING" && s.item.aired >= 3 && s.progress + 1 >= s.item.aired {
        a += 0.25;
    }
    if s.favourite {
        a += 1.0;
    }
    if base > 0.0 {
        let age_years = now.saturating_sub(s.updated) as f32 / 31_557_600.0;
        let decay = 0.5f32.powf(age_years / p.half_life_years.max(0.1)).max(0.35);
        a *= decay;
        a += 0.6 * s.recent;
    }
    a
}

pub struct Profile {
    pos: Vecf,
    neg: Vecf,
    base: Vecf,
    /// median episode count of what the user finishes
    pub typical_eps: f32,
    pub top: Vec<(String, f32)>,
    liked: Vec<(f32, Vecf)>,
}

fn dot(a: &Vecf, b: &Vecf) -> f32 {
    let (s, l) = if a.len() < b.len() { (a, b) } else { (b, a) };
    s.iter().map(|(k, v)| v * l.get(k).copied().unwrap_or(0.0)).sum()
}
fn norm(a: &Vecf) -> f32 {
    a.values().map(|v| v * v).sum::<f32>().sqrt()
}

/// `universe` is a spread of popular shows, used as the "what an average viewer sees" baseline, so a genre
/// everybody watches doesn't dominate the profile.
pub fn build_profile(seen: &[Seen], universe: &[Item], now: u64, p: &Params) -> Profile {
    let mut base = Vecf::new();
    for it in universe {
        for (k, v) in features(it, p) {
            *base.entry(k).or_default() += v / universe.len().max(1) as f32;
        }
    }
    let (mut pos, mut neg) = (Vecf::new(), Vecf::new());
    let (mut wp, mut wn) = (0.0f32, 0.0f32);
    let mut done_eps: Vec<f32> = vec![];
    for s in seen {
        let a = affinity(s, now, p);
        let f = features(&s.item, p);
        if a > 0.0 {
            wp += a;
            for (k, v) in f {
                *pos.entry(k).or_default() += a * v;
            }
            if s.status == "COMPLETED" && s.item.eps > 0 {
                done_eps.push(s.item.eps as f32);
            }
        } else if a < 0.0 {
            wn += -a;
            for (k, v) in f {
                *neg.entry(k).or_default() += -a * v;
            }
        }
    }
    for v in pos.values_mut() {
        *v /= wp.max(1e-6);
    }
    for v in neg.values_mut() {
        *v /= wn.max(1e-6);
    }
    // deviation from the baseline: what this user over-indexes on
    let dev = |m: &Vecf| -> Vecf { m.iter().map(|(k, v)| (k.clone(), v - base.get(k).copied().unwrap_or(0.0))).collect() };
    let pos = dev(&pos);
    // only dislikes that are stronger than the baseline say anything; scaled by how much was disliked
    let neg: Vecf = dev(&neg).into_iter().map(|(k, v)| (k, (v * (wn / (wp + wn + 1e-6)).min(0.5) * 2.0))).collect();
    done_eps.sort_by(|a, b| a.total_cmp(b));
    let typical = if done_eps.is_empty() { 12.0 } else { done_eps[done_eps.len() / 2] };
    let mut top: Vec<(String, f32)> = pos.iter().filter(|(_, v)| **v > 0.0).map(|(k, v)| (k.clone(), *v)).collect();
    top.sort_by(|a, b| b.1.total_cmp(&a.1));
    top.truncate(24);
    let mut liked: Vec<(f32, Vecf)> = seen
        .iter()
        .map(|s| (affinity(s, now, p), s))
        .filter(|(a, _)| *a > 0.25)
        .map(|(a, s)| {
            let mut v = features(&s.item, p);
            for (k, b) in &base {
                *v.entry(k.clone()).or_default() -= b;
            }
            (a, v)
        })
        .collect();
    liked.sort_by(|a, b| b.0.total_cmp(&a.0));
    liked.truncate(250);
    Profile { pos, neg, base, typical_eps: typical, top, liked }
}

fn centered(it: &Item, pr: &Profile, p: &Params) -> Vecf {
    // candidate features minus the baseline, so shared "everyone has Action" mass cancels out
    let mut v = features(it, p);
    for (k, b) in &pr.base {
        let e = v.entry(k.clone()).or_default();
        *e -= b;
    }
    v
}

pub fn similarity(it: &Item, pr: &Profile, p: &Params) -> f32 {
    let c = centered(it, pr, p);
    let n = norm(&c).max(1e-6);
    let up = dot(&c, &pr.pos) / (n * norm(&pr.pos).max(1e-6));
    let un = dot(&c, &pr.neg) / (n * norm(&pr.neg).max(1e-6));
    let centroid = up - p.neg_w * un.max(0.0);
    if p.knn_mix <= 0.0 || pr.liked.is_empty() {
        return centroid;
    }
    // item to item: how close is it to the few liked shows it most resembles
    let mut sims: Vec<(f32, f32)> = pr.liked.iter().map(|(a, v)| (dot(&c, v) / (n * norm(v).max(1e-6)), *a)).collect();
    sims.sort_by(|a, b| b.0.total_cmp(&a.0));
    let k = p.knn_k.max(1).min(sims.len());
    let (num, den) = sims[..k].iter().fold((0.0, 0.0), |(n, d), (s, a)| (n + s * a, d + a));
    let knn = num / den.max(1e-6);
    (1.0 - p.knn_mix) * centroid + p.knn_mix * knn
}

fn quality(it: &Item) -> f32 {
    if it.avg == 0 { 0.0 } else { ((it.avg as f32 - 72.0) / 15.0).clamp(-1.0, 1.0) }
}
fn popularity(it: &Item) -> f32 {
    // 0 for a niche show up to about 1 for a household name
    if it.pop == 0 { 0.0 } else { (((it.pop as f32).log10() - 3.7) / 2.0).clamp(0.0, 1.2) }
}

/// Raw ranking score before diversity and before squashing into a match percentage.
pub fn raw_score(it: &Item, pr: &Profile, seen_ids: &HashSet<u64>, max_rec: f32, p: &Params) -> f32 {
    let sim = similarity(it, pr, p);
    let rec = if max_rec > 0.0 { (1.0 + it.rec.max(0.0)).ln() / (1.0 + max_rec).ln() } else { 0.0 };
    let mut s = p.w_sim * sim + p.w_rec * rec + p.w_quality * quality(it) + p.w_pop * popularity(it);
    // a sequel of something the user hasn't watched is a poor place to start
    if !it.prequels.is_empty() && it.prequels.iter().any(|q| !seen_ids.contains(q)) {
        s -= p.prequel_penalty;
    }
    s
}

fn jaccard(a: &Item, b: &Item) -> f32 {
    let fa: HashSet<&str> = a.genres.iter().map(String::as_str).chain(a.tags.iter().filter(|t| t.1 >= 60).map(|t| t.0.as_str())).collect();
    let fb: HashSet<&str> = b.genres.iter().map(String::as_str).chain(b.tags.iter().filter(|t| t.1 >= 60).map(|t| t.0.as_str())).collect();
    let i = fa.intersection(&fb).count() as f32;
    let u = fa.union(&fb).count() as f32;
    if u == 0.0 { 0.0 } else { i / u }
}

fn franchise_key(i: &Item) -> String {
    // sequels and spin-offs share a leading title; avoid listing three seasons of one show
    let t = i.title.to_lowercase();
    let cut = [":", " season", " 2nd", " 3rd", " part ", " ii", " iii", " the final", " final season"].iter().filter_map(|s| t.find(s)).min().unwrap_or(t.len());
    t[..cut].trim().to_owned()
}

/// A readable name for a show without its season suffix.
fn franchise_key_title(i: &Item) -> String {
    let t = &i.title;
    let cut = [" season", " 2nd", " 3rd", " part ", " the final"].iter().filter_map(|s| find_ci(t, s)).min().unwrap_or(t.len());
    t[..cut].trim().trim_end_matches(':').to_owned()
}

/// Byte offset of an ASCII pattern in `text`, matched case-insensitively. Offsets come from `text` itself, so
/// they always fall on a character boundary (lowercasing a copy can change byte lengths).
fn find_ci(text: &str, pat: &str) -> Option<usize> {
    text.char_indices().map(|(i, _)| i).find(|&i| {
        let head: String = text[i..].chars().flat_map(char::to_lowercase).take(pat.len()).collect();
        head == pat
    })
}

/// One entry per show, the first one listed. AniList lists a show again under every custom list it is on,
/// not always next to its first entry, so duplicates have to be removed by id.
pub fn dedupe_seen(seen: Vec<Seen>) -> Vec<Seen> {
    let mut ids = HashSet::new();
    seen.into_iter().filter(|s| ids.insert(s.item.id)).collect()
}

fn explain(it: &Item, pr: &Profile, seen: &[Seen], p: &Params) -> (Vec<String>, Vec<String>) {
    let c = features(it, p);
    let mut contrib: Vec<(String, f32)> = c.iter().filter_map(|(k, v)| pr.pos.get(k).filter(|x| **x > 0.0).map(|x| (k.clone(), v * x))).collect();
    contrib.sort_by(|a, b| b.1.total_cmp(&a.1));
    let traits = contrib.into_iter().take(4).map(|(k, _)| k[2..].to_owned()).collect();
    let mut sims: Vec<(f32, &Seen)> = seen
        .iter()
        .filter(|s| matches!(s.status.as_str(), "COMPLETED" | "CURRENT" | "REPEATING") || s.favourite)
        .map(|s| (jaccard(it, &s.item) * (if s.favourite { 1.3 } else { 1.0 }), s))
        .collect();
    sims.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut because: Vec<String> = vec![];
    let mut fam: HashSet<String> = HashSet::new();
    for (sc, s) in sims {
        if sc <= 0.12 || because.len() >= 2 {
            break;
        }
        if fam.insert(franchise_key(&s.item)) {
            because.push(franchise_key_title(&s.item));
        }
    }
    (traits, because)
}

fn squash(raw: f32, lo: f32, hi: f32) -> u32 {
    let t = ((raw - lo) / (hi - lo).max(1e-6)).clamp(0.0, 1.0);
    (55.0 + 44.0 * t).round() as u32
}

/// "How much will I like this": a match percentage for each target, on the same scale as the recommendation list.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Match {
    pub id: u64,
    pub matched: u32,
    pub traits: Vec<String>,
    pub because: Vec<String>,
}

pub fn match_items(seen: &[Seen], candidates: &[Item], universe: &[Item], targets: &[Item], now: u64, p: &Params) -> Vec<Match> {
    let pr = build_profile(seen, universe, now, p);
    let owned: HashSet<u64> = seen.iter().filter(|s| matches!(s.status.as_str(), "COMPLETED" | "CURRENT" | "REPEATING" | "PAUSED")).map(|s| s.item.id).collect();
    let max_rec = candidates.iter().map(|c| c.rec).fold(0.0, f32::max);
    let raws: Vec<f32> = candidates.iter().filter(|c| c.avg >= 60).map(|c| raw_score(c, &pr, &owned, max_rec, p)).collect();
    let lo = raws.iter().copied().fold(f32::MAX, f32::min);
    let hi = raws.iter().copied().fold(f32::MIN, f32::max);
    let (lo, hi) = if raws.is_empty() { (0.0, 1.0) } else { (lo, hi) };
    targets
        .iter()
        .map(|t| {
            // a show that is also in the candidate pool keeps its community "also liked" votes
            let mut it = t.clone();
            if let Some(c) = candidates.iter().find(|c| c.id == t.id) {
                it.rec = c.rec;
            }
            let s = raw_score(&it, &pr, &owned, max_rec, p);
            let (traits, because) = explain(&it, &pr, seen, p);
            Match { id: t.id, matched: squash(s, lo, hi), traits, because }
        })
        .collect()
}

/// Greedy diversity re-ranking (maximal marginal relevance): best score, minus a penalty for resembling what is already picked.
fn diversify<'a>(mut pool: Vec<(f32, &'a Item)>, limit: usize, p: &Params) -> Vec<(f32, &'a Item)> {
    let mut picked: Vec<(f32, &Item)> = vec![];
    let mut keys: HashSet<String> = HashSet::new();
    while picked.len() < limit && !pool.is_empty() {
        let mut best = 0usize;
        let mut best_v = f32::MIN;
        for (i, (s, c)) in pool.iter().enumerate() {
            let redundancy = picked.iter().map(|(_, q)| jaccard(c, q)).fold(0.0, f32::max);
            let v = p.mmr * s - (1.0 - p.mmr) * redundancy;
            if v > best_v {
                best_v = v;
                best = i;
            }
        }
        let (s, c) = pool.remove(best);
        if !keys.insert(franchise_key(c)) {
            continue;
        }
        picked.push((s, c));
    }
    picked
}

/// The curated "recommended for you" list.
pub fn recommend(seen: &[Seen], candidates: &[Item], universe: &[Item], now: u64, limit: usize, p: &Params) -> Vec<Rec> {
    let pr = build_profile(seen, universe, now, p);
    let in_list: HashSet<u64> = seen.iter().map(|s| s.item.id).collect();
    let started: HashSet<u64> = seen.iter().filter(|s| s.status != "PLANNING").map(|s| s.item.id).collect();
    let owned: HashSet<u64> = seen.iter().filter(|s| matches!(s.status.as_str(), "COMPLETED" | "CURRENT" | "REPEATING" | "PAUSED")).map(|s| s.item.id).collect();
    let finished: HashSet<u64> = seen.iter().filter(|s| matches!(s.status.as_str(), "COMPLETED" | "REPEATING")).map(|s| s.item.id).collect();
    let max_rec = candidates.iter().map(|c| c.rec).fold(0.0, f32::max);
    let mut scored: Vec<(f32, &Item)> = candidates
        .iter()
        .filter(|c| !started.contains(&c.id) && !in_list.contains(&c.id) && c.avg >= 60)
        // a later season is only offered once the one before it is on the user's finished or current list
        .filter(|c| c.prequels.iter().all(|q| finished.contains(q)))
        .map(|c| {
            // a new season of something finished is fine, but a show that is new to them ranks a little higher
            let seq = if c.prequels.is_empty() { 0.0 } else { 0.2 };
            (raw_score(c, &pr, &owned, max_rec, p) - seq, c)
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (lo, hi) = (scored.last().map(|x| x.0).unwrap_or(0.0), scored.first().map(|x| x.0).unwrap_or(1.0));
    let picked = diversify(scored.into_iter().take(limit * 6).collect(), limit, p);
    picked
        .into_iter()
        .map(|(s, c)| {
            let (traits, because) = explain(c, &pr, seen, p);
            Rec { item: c.clone(), score: s, matched: squash(s, lo, hi), traits, because, planned: false, why: vec![] }
        })
        .collect()
}

/// One show to start next: the user's own plan-to-watch list and the recommendations, ranked for "worth starting now"
/// (right length, finished, a good first season, close to what they love). The top few are returned in order so the
/// caller can pick among them and offer "another".
pub fn next_up(seen: &[Seen], candidates: &[Item], universe: &[Item], now: u64, limit: usize, p: &Params) -> Vec<Rec> {
    let pr = build_profile(seen, universe, now, p);
    let owned: HashSet<u64> = seen.iter().filter(|s| matches!(s.status.as_str(), "COMPLETED" | "CURRENT" | "REPEATING" | "PAUSED")).map(|s| s.item.id).collect();
    let dropped: HashSet<u64> = seen.iter().filter(|s| s.status == "DROPPED").map(|s| s.item.id).collect();
    let planned: HashSet<u64> = seen.iter().filter(|s| s.status == "PLANNING").map(|s| s.item.id).collect();
    let finished: HashSet<u64> = seen.iter().filter(|s| matches!(s.status.as_str(), "COMPLETED" | "REPEATING")).map(|s| s.item.id).collect();
    let max_rec = candidates.iter().map(|c| c.rec).fold(0.0, f32::max);
    let mut all: Vec<&Item> = seen.iter().filter(|s| s.status == "PLANNING").map(|s| &s.item).collect();
    all.extend(candidates.iter().filter(|c| !owned.contains(&c.id) && !dropped.contains(&c.id) && !planned.contains(&c.id)));
    let mut seen_ids = HashSet::new();
    let mut rows: Vec<(f32, &Item)> = all
        .into_iter()
        .filter(|c| seen_ids.insert(c.id))
        .filter(|c| c.airing != "NOT_YET_RELEASED" && c.airing != "CANCELLED")
        .filter(|c| c.prequels.iter().all(|q| finished.contains(q))) // a first season, or one the user is ready for
        .map(|c| {
            let mut s = raw_score(c, &pr, &owned, max_rec, p);
            if planned.contains(&c.id) {
                s += 0.18; // they already wanted to watch it
            }
            // length: near what the user usually finishes
            if c.eps > 0 {
                let ratio = c.eps as f32 / pr.typical_eps.max(6.0);
                if ratio > 2.2 {
                    s -= 0.2 * (ratio - 2.2).min(2.0);
                } else if c.eps <= 26 {
                    s += 0.08;
                }
            }
            if c.airing == "FINISHED" {
                s += 0.05; // binge-able right now
            }
            if !c.prequels.is_empty() {
                s -= 0.3; // this is for starting something new, not the next season of something
            }
            if c.avg > 0 && c.avg < 66 {
                s -= 0.25;
            }
            (s, c)
        })
        .collect();
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (lo, hi) = (rows.last().map(|x| x.0).unwrap_or(0.0), rows.first().map(|x| x.0).unwrap_or(1.0));
    let mut fams = HashSet::new();
    rows.into_iter()
        .filter(|(_, c)| fams.insert(franchise_key(c)))
        .take(limit)
        .map(|(s, c)| {
            let (traits, because) = explain(c, &pr, seen, p);
            Rec { item: c.clone(), score: s, matched: squash(s, lo, hi), traits, because, planned: planned.contains(&c.id), why: vec![] }
        })
        .collect()
}


// ------------------------------------------------------------------ the feed

/// What the user did with earlier recommendations. This is the feedback loop: dismissed shows teach the model
/// what to avoid, shows seen day after day without being opened fade, opened ones don't.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Signals {
    pub dismissed: Vec<u64>,
    pub opened: Vec<u64>,
    /// show id -> (days it was on screen, the last day number it counted)
    pub shown: HashMap<u64, (u32, u32)>,
    /// days since 1970; seeds the daily shuffle
    #[serde(default)]
    pub day: u32,
}

impl Signals {
    /// Counts one more day on screen for each of these, at most once per day.
    pub fn record_shown(&mut self, ids: impl IntoIterator<Item = u64>) {
        for id in ids {
            let e = self.shown.entry(id).or_insert((0, 0));
            if e.1 != self.day {
                *e = (e.0 + 1, self.day);
            }
        }
    }
}

/// The list as the model should read it: shows marked "not interested" count as dropped at the first minute.
pub fn apply_dislikes(seen: &[Seen], pool: &[Item], sig: &Signals) -> Vec<Seen> {
    let no: HashSet<u64> = sig.dismissed.iter().copied().collect();
    let mut out: Vec<Seen> = seen
        .iter()
        .cloned()
        .map(|mut s| {
            if no.contains(&s.item.id) && matches!(s.status.as_str(), "PLANNING" | "PAUSED") {
                s.status = "DROPPED".into();
                s.progress = 0;
            }
            s
        })
        .collect();
    let have: HashSet<u64> = out.iter().map(|s| s.item.id).collect();
    for it in pool.iter().filter(|i| no.contains(&i.id) && !have.contains(&i.id)) {
        out.push(Seen { item: it.clone(), status: "DROPPED".into(), score: 0.0, progress: 0, updated: 0, favourite: false, recent: 0.0 });
    }
    out
}

/// Shows opened from a suggestion count as a mild "interested" for the taste profile (about as strong as plan to watch).
fn with_clicks(seen: &[Seen], pool: &[Item], sig: &Signals, now: u64) -> Vec<Seen> {
    let have: HashSet<u64> = seen.iter().map(|s| s.item.id).collect();
    let mut out = seen.to_vec();
    for it in pool.iter().filter(|i| sig.opened.contains(&i.id) && !have.contains(&i.id)) {
        out.push(Seen { item: it.clone(), status: "PLANNING".into(), score: 0.0, progress: 0, updated: now, favourite: false, recent: 0.0 });
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Shelf {
    pub id: String,
    pub title: String,
    pub items: Vec<Rec>,
}

/// Small, stable-for-a-day wobble so the page isn't identical every morning.
fn wobble(id: u64, day: u32) -> f32 {
    let x = (id.wrapping_mul(0x9E3779B97F4A7C15) ^ (day as u64).wrapping_mul(0xBF58476D1CE4E5B9)).rotate_left(17) % 1000;
    x as f32 / 500.0 - 1.0
}

/// A page of shelves, each fed by a different source, the way a video site builds its home feed: top picks, shows like
/// the ones you just watched, what is trending that suits you, hidden gems, and a little exploration. A show appears once.
pub fn feed(seen_in: &[Seen], candidates: &[Item], universe: &[Item], now: u64, sig: &Signals, p: &Params) -> Vec<Shelf> {
    let seen = apply_dislikes(seen_in, candidates, sig);
    let in_list: HashSet<u64> = seen.iter().map(|s| s.item.id).collect();
    let seen = with_clicks(&seen, candidates, sig, now);
    let pr = build_profile(&seen, universe, now, p);
    let owned: HashSet<u64> = seen.iter().filter(|s| matches!(s.status.as_str(), "COMPLETED" | "CURRENT" | "REPEATING" | "PAUSED")).map(|s| s.item.id).collect();
    let finished: HashSet<u64> = seen.iter().filter(|s| matches!(s.status.as_str(), "COMPLETED" | "REPEATING")).map(|s| s.item.id).collect();
    let opened: HashSet<u64> = sig.opened.iter().copied().collect();
    let max_rec = candidates.iter().map(|c| c.rec).fold(0.0, f32::max);

    struct C<'a> {
        it: &'a Item,
        s: f32,
        sim: f32,
        why: Vec<(String, f32)>,
    }
    let mut pool: Vec<C> = candidates
        .iter()
        .filter(|c| !in_list.contains(&c.id) && c.avg >= 60 && c.airing != "NOT_YET_RELEASED" && c.airing != "CANCELLED")
        .filter(|c| c.prequels.iter().all(|q| finished.contains(q)))
        .map(|c| {
            let seq = if c.prequels.is_empty() { 0.0 } else { 0.2 };
            // on screen for days without a click: it fades, so the page keeps moving
            let days = if opened.contains(&c.id) { 0 } else { sig.shown.get(&c.id).map(|x| x.0).unwrap_or(0) };
            let tired = 0.12 * days.saturating_sub(2).min(5) as f32;
            let sim = similarity(c, &pr, p);
            let wob = 0.08 * wobble(c.id, sig.day);
            let s = raw_score(c, &pr, &owned, max_rec, p) - seq - tired + wob + 0.1 * c.trend;
            let r = if max_rec > 0.0 { (1.0 + c.rec.max(0.0)).ln() / (1.0 + max_rec).ln() } else { 0.0 };
            let why = vec![
                ("taste".to_owned(), p.w_sim * sim),
                ("others also liked".to_owned(), p.w_rec * r),
                ("rating".to_owned(), p.w_quality * quality(c)),
                ("popularity".to_owned(), p.w_pop * popularity(c)),
                ("trending".to_owned(), 0.1 * c.trend),
                ("sequel".to_owned(), -seq),
                ("seen a lot".to_owned(), -tired),
                ("daily shuffle".to_owned(), wob),
            ];
            C { it: c, s, sim, why }
        })
        .collect();
    pool.sort_by(|a, b| b.s.total_cmp(&a.s));
    let (lo, hi) = (pool.last().map(|x| x.s).unwrap_or(0.0), pool.first().map(|x| x.s).unwrap_or(1.0));
    let mk = |c: &C| {
        let (traits, because) = explain(c.it, &pr, &seen, p);
        Rec { item: c.it.clone(), score: c.s, matched: squash(c.s, lo, hi), traits, because, planned: false, why: c.why.iter().filter(|w| w.1.abs() >= 0.02).cloned().collect() }
    };
    let mut used: HashSet<u64> = HashSet::new();
    let mut fams: HashSet<String> = HashSet::new();
    let mut claim = |list: Vec<&C>, n: usize| -> Vec<Rec> {
        let mut out = vec![];
        for c in list {
            if out.len() >= n {
                break;
            }
            if used.contains(&c.it.id) || fams.contains(&franchise_key(c.it)) {
                continue;
            }
            used.insert(c.it.id);
            fams.insert(franchise_key(c.it));
            out.push(mk(c));
        }
        out
    };
    let shelf = |id: &str, title: String, items: Vec<Rec>| if items.len() >= 4 { Some(Shelf { id: id.into(), title, items }) } else { None };

    // 1. top picks: the best overall, spread out so it isn't ten of the same thing
    let top: Vec<(f32, &Item)> = pool.iter().take(80).map(|c| (c.s, c.it)).collect();
    let by_id: HashMap<u64, &C> = pool.iter().map(|c| (c.it.id, c)).collect();
    let top_picks: Vec<&C> = diversify(top, 14, p).into_iter().filter_map(|(_, i)| by_id.get(&i.id).copied()).collect();
    let picks = shelf("top", "Top picks for you".into(), claim(top_picks, 14));

    // 2. because you watched ...: the shows you liked most lately, each with its own "people also liked" list.
    // Which ones lead rotates daily so the page doesn't read the same every visit.
    let mut seeds: Vec<(f32, &Seen)> = seen.iter().map(|s| (affinity(s, now, p), s)).filter(|x| x.0 > 0.5).collect();
    seeds.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut seed_fams = HashSet::new();
    let seeds: Vec<&Seen> = seeds.into_iter().map(|x| x.1).filter(|s| seed_fams.insert(franchise_key(&s.item))).take(8).collect();
    let mut because: Vec<Shelf> = vec![];
    if !seeds.is_empty() {
        let start = sig.day as usize % seeds.len();
        for k in 0..seeds.len() {
            if because.len() >= 3 {
                break;
            }
            let sd = seeds[(start + k) % seeds.len()];
            let list: Vec<&C> = pool.iter().filter(|c| c.it.from.contains(&sd.item.id)).collect();
            if let Some(sh) = shelf(&format!("because-{}", sd.item.id), format!("Because you watched {}", franchise_key_title(&sd.item)), claim(list, 10)) {
                because.push(sh);
            }
        }
    }

    // 3. airing now and a few episodes in: enough out to judge it, and you can watch along as it comes
    let air: Vec<&C> = pool.iter().filter(|c| c.it.airing == "RELEASING" && c.it.aired >= 3).collect();
    let airing = shelf("airing", "Airing now, a few episodes in".into(), claim(air, 10));

    // 3b. trending right now, filtered through your taste
    let mut tr: Vec<&C> = pool.iter().filter(|c| c.it.trend > 0.0).collect();
    tr.sort_by(|a, b| (b.s + 0.25 * b.it.trend).total_cmp(&(a.s + 0.25 * a.it.trend)));
    let trending = shelf("trending", "Trending, and your kind of thing".into(), claim(tr, 10));

    // 4. hidden gems: well rated, not many people have found them, close to your taste
    let gems: Vec<&C> = pool.iter().filter(|c| c.it.pop > 0 && c.it.pop < 30_000 && c.it.avg >= 75).collect();
    let gems = shelf("gems", "Hidden gems".into(), claim(gems, 10));

    // 5. something different: well rated shows from the middle of your taste range, so the model can find out what else you like
    let mut mid: Vec<f32> = pool.iter().map(|c| c.sim).collect();
    mid.sort_by(|a, b| a.total_cmp(b));
    let (m_lo, m_hi) = if mid.len() > 10 { (mid[mid.len() * 3 / 10], mid[mid.len() * 7 / 10]) } else { (f32::MIN, f32::MAX) };
    let mut ex: Vec<&C> = pool.iter().filter(|c| c.sim >= m_lo && c.sim <= m_hi && c.it.avg >= 78).collect();
    ex.sort_by(|a, b| wobble(b.it.id, sig.day ^ 0x55).total_cmp(&wobble(a.it.id, sig.day ^ 0x55)));
    let different = shelf("explore", "Something different".into(), claim(ex, 8));

    let mut because = because.into_iter();
    [picks, because.next(), airing, trending, because.next(), gems, because.next(), different].into_iter().flatten().collect()
}

// ------------------------------------------------------------------ fetching

const F: &str = "id title{romaji english} coverImage{large} genres averageScore popularity episodes format seasonYear status nextAiringEpisode{episode} tags{name rank isMediaSpoiler} relations{edges{relationType node{id type}}}";

/// Everything the recommender needs, fetched once and then cached by the caller.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Inputs {
    pub seen: Vec<Seen>,
    pub candidates: Vec<Item>,
    pub universe: Vec<Item>,
}

impl super::AniList {
    async fn items_page(&self, filter: &str, page: u32) -> Result<Vec<Item>, super::TrackerError> {
        let q = format!("query{{Page(page:{page},perPage:50){{media(type:ANIME,isAdult:false,format_not_in:[MUSIC,SPECIAL,OVA,ONA,TV_SHORT],{filter}){{{F}}}}}}}");
        let b = self.post(&q, serde_json::json!({})).await?;
        Ok(b.pointer("/data/Page/media").and_then(Value::as_array).map(|a| a.iter().filter_map(item_from_json).collect()).unwrap_or_default())
    }

    /// Metadata for specific shows, in the shape the recommender scores.
    pub async fn items_by_ids(&self, ids: &[u64]) -> Vec<Item> {
        let mut out = vec![];
        for chunk in ids.chunks(50) {
            let list = chunk.iter().map(u64::to_string).collect::<Vec<_>>().join(",");
            let q = format!("query{{Page(page:1,perPage:50){{media(type:ANIME,id_in:[{list}]){{{F}}}}}}}");
            if let Ok(b) = self.post(&q, serde_json::json!({})).await {
                out.extend(b.pointer("/data/Page/media").and_then(Value::as_array).map(|a| a.iter().filter_map(item_from_json).collect::<Vec<_>>()).unwrap_or_default());
            }
        }
        out
    }

    pub async fn reco_inputs(&self, user_id: u64, recent: &HashMap<u64, f32>) -> Result<Inputs, super::TrackerError> {
        let q = format!("query($u:Int){{MediaListCollection(userId:$u,type:ANIME){{lists{{entries{{status score(format:POINT_10_DECIMAL) progress updatedAt media{{{F}}}}}}}}}}}");
        let body = self.post(&q, serde_json::json!({ "u": user_id })).await?;
        let favs: HashSet<u64> = match self
            .post("query($u:Int){User(id:$u){favourites{anime(perPage:50){nodes{id}}}}}", serde_json::json!({ "u": user_id }))
            .await
        {
            Ok(b) => b.pointer("/data/User/favourites/anime/nodes").and_then(Value::as_array).map(|a| a.iter().filter_map(|n| n.get("id")?.as_u64()).collect()).unwrap_or_default(),
            Err(_) => HashSet::new(),
        };
        let mut seen: Vec<Seen> = vec![];
        for l in body.pointer("/data/MediaListCollection/lists").and_then(Value::as_array).ok_or(super::TrackerError::Shape)? {
            for e in l.get("entries").and_then(Value::as_array).into_iter().flatten() {
                let Some(item) = e.get("media").and_then(item_from_json) else { continue };
                seen.push(Seen {
                    favourite: favs.contains(&item.id),
                    recent: recent.get(&item.id).copied().unwrap_or(0.0),
                    item,
                    status: e.get("status").and_then(Value::as_str).unwrap_or("CURRENT").to_owned(),
                    score: e.get("score").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                    progress: e.get("progress").and_then(Value::as_u64).unwrap_or(0) as u32,
                    updated: e.get("updatedAt").and_then(Value::as_u64).unwrap_or(0),
                });
            }
        }
        let seen = dedupe_seen(seen);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let p = Params::default();

        // the baseline everyone is compared with: the most watched shows
        let pops = futures_util::future::join_all((1..=4).map(|pg| self.items_page("sort:POPULARITY_DESC,popularity_greater:15000", pg))).await;
        let mut universe: Vec<Item> = vec![];
        let mut pop_err = None;
        for r in pops {
            match r {
                Ok(v) => universe.extend(v),
                Err(e) => pop_err = Some(e),
            }
        }
        // no baseline at all means AniList didn't answer: fail, so an empty pool is never cached as the result
        if universe.is_empty()
            && let Some(e) = pop_err
        {
            return Err(e);
        }

        // first pass of taste, to know which genres and which shows to look around
        let prof = build_profile(&seen, &universe, now, &p);
        let top_genres: Vec<String> = prof.top.iter().filter(|(k, _)| k.starts_with("g:")).take(3).map(|(k, _)| k[2..].to_owned()).collect();
        let mut liked: Vec<(f32, u64)> = seen.iter().map(|s| (affinity(s, now, &p), s.item.id)).filter(|x| x.0 > 0.5).collect();
        liked.sort_by(|a, b| b.0.total_cmp(&a.0));
        let seeds: Vec<u64> = liked.into_iter().take(16).map(|x| x.1).collect();

        let filters: Vec<String> = top_genres.iter().map(|g| format!("genre_in:[\"{g}\"],sort:SCORE_DESC,popularity_greater:20000")).collect();
        let genre_items = futures_util::future::join_all(filters.iter().map(|f| self.items_page(f, 1))).await;
        // less-watched shows in those genres (for "hidden gems"), and what is trending now
        let niche_filters: Vec<String> = top_genres.iter().map(|g| format!("genre_in:[\"{g}\"],sort:SCORE_DESC,popularity_greater:3000,popularity_lesser:30000")).collect();
        let niche_items = futures_util::future::join_all(niche_filters.iter().map(|f| self.items_page(f, 1))).await;
        let trending = futures_util::future::join_all((1..=2).map(|pg| self.items_page("sort:TRENDING_DESC", pg))).await;

        let mut candidates: HashMap<u64, Item> = HashMap::new();
        for it in universe.iter().cloned().chain(genre_items.into_iter().filter_map(Result::ok).flatten()).chain(niche_items.into_iter().filter_map(Result::ok).flatten()) {
            candidates.insert(it.id, it);
        }
        for (rank, it) in trending.into_iter().filter_map(Result::ok).flatten().enumerate() {
            let t = 1.0 - rank as f32 / 100.0;
            candidates.entry(it.id).or_insert(it).trend = t.max(0.05);
        }
        // "people who liked this also liked": AniList's own community recommendations of the user's favourites
        for chunk in seeds.chunks(8) {
            let aliases: String = chunk.iter().enumerate().map(|(i, id)| format!("m{i}:Media(id:{id}){{recommendations(sort:RATING_DESC,perPage:12){{nodes{{rating mediaRecommendation{{{F}}}}}}}}}")).collect::<Vec<_>>().join(" ");
            let Ok(b) = self.post(&format!("query{{{aliases}}}"), serde_json::json!({})).await else { continue };
            for i in 0..chunk.len() {
                for n in b.pointer(&format!("/data/m{i}/recommendations/nodes")).and_then(Value::as_array).into_iter().flatten() {
                    let votes = n.get("rating").and_then(Value::as_f64).unwrap_or(0.0).max(0.0) as f32;
                    let Some(it) = n.get("mediaRecommendation").and_then(item_from_json) else { continue };
                    let e = candidates.entry(it.id).or_insert(it);
                    e.rec += votes;
                    if !e.from.contains(&chunk[i]) {
                        e.from.push(chunk[i]);
                    }
                }
            }
        }
        Ok(Inputs { seen, candidates: candidates.into_values().collect(), universe })
    }
}

#[cfg(test)]
mod eval {
    use super::*;

    fn load(dir: &str) -> Option<(Vec<Seen>, Vec<Item>)> {
        let lists: Value = serde_json::from_str(&std::fs::read_to_string(format!("{dir}/lists.json")).ok()?).ok()?;
        let pool: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(format!("{dir}/pool.json")).ok()?).ok()?;
        let fav: Value = serde_json::from_str(&std::fs::read_to_string(format!("{dir}/fav.json")).ok()?).ok()?;
        let favs: HashSet<u64> = fav.pointer("/data/User/favourites/anime/nodes").and_then(Value::as_array).map(|a| a.iter().filter_map(|n| n.get("id")?.as_u64()).collect()).unwrap_or_default();
        let mut seen = vec![];
        for l in lists.pointer("/data/MediaListCollection/lists")?.as_array()? {
            for e in l.get("entries")?.as_array()? {
                let Some(item) = e.get("media").and_then(item_from_json) else { continue };
                seen.push(Seen {
                    favourite: favs.contains(&item.id),
                    item,
                    status: e.get("status")?.as_str()?.to_owned(),
                    score: e.get("score").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                    progress: e.get("progress").and_then(Value::as_u64).unwrap_or(0) as u32,
                    updated: e.get("updatedAt").and_then(Value::as_u64).unwrap_or(0),
                    recent: 0.0,
                });
            }
        }
        Some((seen, pool.iter().filter_map(item_from_json).collect()))
    }

    fn h(id: u64, salt: u64) -> u64 {
        (id.wrapping_mul(0x9E3779B97F4A7C15) ^ salt.wrapping_mul(0xBF58476D1CE4E5B9)).rotate_left(17) % 1000
    }

    /// Hold out some of what the user finished, rank them against shows they never touched, and measure where they land.
    fn run(seen: &[Seen], pool: &[Item], p: &Params, fold: u64, mode: &str) -> (f32, f32, f32) {
        let pool_ids: HashSet<u64> = pool.iter().map(|i| i.id).collect();
        let is_test = |s: &Seen| s.status == "COMPLETED" && pool_ids.contains(&s.item.id) && h(s.item.id, fold) < 200;
        let train: Vec<Seen> = seen.iter().filter(|s| !is_test(s)).cloned().collect();
        let tests: Vec<&Seen> = seen.iter().filter(|s| is_test(s)).collect();
        let listed: HashSet<u64> = seen.iter().map(|s| s.item.id).collect();
        // negatives: popular shows the user never put on any list
        let mut cands: Vec<Item> = pool.iter().filter(|i| !listed.contains(&i.id)).cloned().collect();
        let n_neg = cands.len();
        cands.extend(tests.iter().map(|s| s.item.clone()));
        let now = 1_796_000_000;
        let scores: Vec<f32> = match mode {
            "pop" => cands.iter().map(|c| c.pop as f32).collect(),
            "quality" => cands.iter().map(|c| c.avg as f32).collect(),
            _ => {
                let pr = build_profile(&train, pool, now, p);
                let owned: HashSet<u64> = train.iter().filter(|s| s.status != "PLANNING").map(|s| s.item.id).collect();
                cands.iter().map(|c| raw_score(c, &pr, &owned, 0.0, p)).collect()
            }
        };
        let (neg, pos) = scores.split_at(n_neg);
        let mut auc = 0.0;
        let mut hit = 0.0;
        let mut band = 0.0;
        for (pi, ps) in pos.iter().enumerate() {
            // taste alone: only compare against shows about as popular as this one
            let pp = cands[n_neg + pi].pop as f32;
            let near: Vec<f32> = (0..n_neg).filter(|&j| (cands[j].pop as f32) > pp * 0.5 && (cands[j].pop as f32) < pp * 2.0).map(|j| neg[j]).collect();
            band += if near.is_empty() { 0.5 } else { near.iter().filter(|n| **n < *ps).count() as f32 / near.len() as f32 };
            let below = neg.iter().filter(|n| **n < *ps).count() as f32;
            auc += below / neg.len() as f32;
            if neg.iter().filter(|n| **n > *ps).count() < 25 {
                hit += 1.0;
            }
        }
        let n = pos.len().max(1) as f32;
        (auc / n, hit / n, band / n)
    }

    fn avg(seen: &[Seen], pool: &[Item], p: &Params, mode: &str) -> (f32, f32, f32) {
        let (mut a, mut b, mut c) = (0.0, 0.0, 0.0);
        for f in 0..5 {
            let (x, y, z) = run(seen, pool, p, f, mode);
            a += x;
            b += y;
            c += z;
        }
        (a / 5.0, b / 5.0, c / 5.0)
    }

    #[test]
    #[ignore = "needs KOMA_RECO_DIR with lists.json, pool.json, fav.json"]
    fn tune() {
        let Ok(dir) = std::env::var("KOMA_RECO_DIR") else { return };
        let (seen, pool) = load(&dir).expect("fixtures");
        println!("entries {}, pool {}", seen.len(), pool.len());
        for m in ["pop", "quality"] {
            println!("baseline {m}: auc/hit@25 {:?}", avg(&seen, &pool, &Params::default(), m));
        }
        let d = Params::default();
        println!("default: {:?}", avg(&seen, &pool, &d, "model"));
        let sweep = |name: &str, f: &dyn Fn(&mut Params)| {
            let mut p = d.clone();
            f(&mut p);
            println!("{name}: {:?}", avg(&seen, &pool, &p, "model"));
        };
        for (ws, wp, k, tm, wq) in [(2.0, 1.0, 3, 70, 0.1), (3.0, 1.0, 3, 70, 0.1), (3.0, 0.6, 3, 70, 0.1), (2.0, 0.8, 5, 70, 0.0), (4.0, 1.0, 3, 70, 0.1), (3.0, 1.0, 3, 60, 0.0), (3.0, 1.5, 3, 70, 0.1), (5.0, 1.5, 3, 70, 0.1)] {
            sweep(&format!("ws {ws} wp {wp} k {k} tm {tm} wq {wq}"), &|p| { p.w_sim = ws; p.w_pop = wp; p.knn_k = k; p.tag_min = tm; p.w_quality = wq });
        }
    }
}

#[cfg(test)]
mod live {
    use super::*;
    #[tokio::test]
    #[ignore = "uses the network"]
    async fn show_lists() {
        let a = crate::AniList::new();
        let inp = a.reco_inputs(6508461, &HashMap::new()).await.unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let p = Params::default();
        println!("seen {} candidates {} universe {}", inp.seen.len(), inp.candidates.len(), inp.universe.len());
        let pr = build_profile(&inp.seen, &inp.universe, now, &p);
        println!("TASTE: {:?}", pr.top.iter().take(14).map(|(k, v)| format!("{} {:.2}", &k[2..], v)).collect::<Vec<_>>());
        println!("typical eps {}", pr.typical_eps);
        println!("--- FOR YOU");
        for r in recommend(&inp.seen, &inp.candidates, &inp.universe, now, 15, &p) {
            println!("{:>3}% {:<48} {:?} because {:?}", r.matched, r.item.title, r.traits, r.because);
        }
        println!("--- NEXT UP");
        for r in next_up(&inp.seen, &inp.candidates, &inp.universe, now, 8, &p) {
            println!("{:>3}% {:<48} planned={} eps={} {:?} because {:?}", r.matched, r.item.title, r.planned, r.item.eps, r.traits, r.because);
        }
    }
}

#[cfg(test)]
mod feed_tests {
    use super::*;

    fn it(id: u64, genre: &str, avg: u32, pop: u32) -> Item {
        Item { id, title: format!("Show {id}"), genres: vec![genre.into(), "Drama".into()], avg, pop, eps: 12, airing: "FINISHED".into(), ..Default::default() }
    }
    fn world() -> (Vec<Seen>, Vec<Item>) {
        let seen = (1..=6).map(|i| Seen { item: it(i, "Action", 80, 90_000), status: "COMPLETED".into(), score: 9.0, progress: 12, updated: 1_790_000_000, ..Default::default() }).collect();
        let mut c: Vec<Item> = (100..160).map(|i| { let mut x = it(i, if i % 2 == 0 { "Action" } else { "Romance" }, 70 + (i % 15) as u32, 10_000 + (i as u32 * 900)); x.from = vec![1 + i % 3]; if i % 5 == 0 { x.trend = 0.8 } x }).collect();
        c.extend((1..=6).map(|i| it(i, "Action", 80, 90_000)));
        for x in c.iter_mut().filter(|x| x.id % 7 == 0) {
            x.airing = "RELEASING".into();
            x.aired = 5;
        }
        (seen, c)
    }

    #[test]
    fn shelves_never_repeat_a_show() {
        let (seen, cands) = world();
        let shelves = feed(&seen, &cands, &cands, 1_796_000_000, &Signals { day: 20_000, ..Default::default() }, &Params::default());
        assert!(shelves.len() >= 2, "{} shelves", shelves.len());
        assert!(shelves.iter().any(|s| s.id == "airing"), "an airing shelf should appear");
        let mut ids = HashSet::new();
        for s in &shelves {
            for r in &s.items {
                assert!(ids.insert(r.item.id), "{} twice", r.item.id);
            }
        }
    }

    #[test]
    fn dismissed_shows_disappear_and_fatigue_demotes() {
        let (seen, cands) = world();
        let p = Params::default();
        let all = |sig: &Signals| feed(&seen, &cands, &cands, 1_796_000_000, sig, &p).into_iter().flat_map(|s| s.items).map(|r| r.item.id).collect::<Vec<_>>();
        let base = all(&Signals { day: 20_000, ..Default::default() });
        let victim = base[0];
        let gone = all(&Signals { day: 20_000, dismissed: vec![victim], ..Default::default() });
        assert!(!gone.contains(&victim));
        let mut sig = Signals { day: 20_000, ..Default::default() };
        sig.shown.insert(victim, (7, 19_999));
        let tired = all(&sig);
        let pos = |v: &[u64]| v.iter().position(|x| *x == victim);
        assert!(pos(&tired).is_none_or(|t| t > pos(&base).unwrap()), "fatigue should push it down");
        sig.opened.push(victim);
        assert_eq!(pos(&all(&sig)), pos(&base), "opening it clears the fatigue");
    }
}

#[cfg(test)]
mod fix_tests {
    use super::*;

    fn seen(id: u64, title: &str) -> Seen {
        Seen { item: Item { id, title: title.into(), ..Default::default() }, status: "CURRENT".into(), ..Default::default() }
    }

    #[test]
    fn a_show_on_a_custom_list_counts_once_even_when_listed_apart() {
        let out = dedupe_seen(vec![seen(1, "A"), seen(2, "B"), seen(1, "A")]);
        assert_eq!(out.iter().map(|s| s.item.id).collect::<Vec<_>>(), vec![1, 2]);
    }

    #[test]
    fn season_labels_never_panic_on_titles_whose_lowercase_changes_length() {
        // U+0130 lowercases to two characters, so a lowercased copy has different byte offsets
        let item = Item { id: 1, title: "\u{130}nu Season 2".into(), ..Default::default() };
        assert_eq!(franchise_key_title(&item), "\u{130}nu");
        let item = Item { id: 2, title: "Kaguya-sama: Love Is War SEASON 2".into(), ..Default::default() };
        assert_eq!(franchise_key_title(&item), "Kaguya-sama: Love Is War");
    }
}
