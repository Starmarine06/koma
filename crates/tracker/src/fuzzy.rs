//! Forgiving search on top of AniList, which only matches whole words and prefixes: no typos,
//! no "inspectre" for "In/Spectre". When the plain query finds nothing, these variants are tried.

fn words(q: &str) -> Vec<String> {
    q.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The letters and digits only, lowercase: how titles and queries are compared.
pub fn flat(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn lev(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur.push((prev[j] + cost).min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// 0..1, higher is a closer match between what was typed and a title.
pub fn score(query: &str, title: &str) -> f64 {
    let (q, t) = (flat(query), flat(title));
    if q.is_empty() || t.is_empty() {
        return 0.0;
    }
    if t.contains(&q) {
        // the whole query sits inside the title: shorter titles are the better hit
        return 0.8 + 0.2 * (q.len() as f64 / t.len() as f64);
    }
    let (qc, tc): (Vec<char>, Vec<char>) = (q.chars().collect(), t.chars().collect());
    // compare against the start of the title too, so "specter" fits "Spectre of the Night"
    let head: Vec<char> = tc.iter().copied().take(qc.len() + 2).collect();
    let d = lev(&qc, &tc).min(lev(&qc, &head));
    let base = 1.0 - d as f64 / qc.len().max(1).max(head.len().min(tc.len())) as f64;
    base - 0.25 * (tc.len().saturating_sub(qc.len()) as f64 / tc.len() as f64)
}

/// Other spellings worth asking AniList about, most likely first.
pub fn variants(q: &str) -> Vec<String> {
    let w = words(q);
    if w.is_empty() {
        return vec![];
    }
    let join = |v: &[String]| v.join(" ");
    let mut out: Vec<String> = vec![join(&w)];
    // each word on its own, longest first. Early on, so the cap below can't drop it: it is what still finds
    // a title when only one word of a longer query is misspelled.
    let mut by_len = w.clone();
    by_len.sort_by_key(|x| std::cmp::Reverse(x.len()));
    out.extend(by_len.into_iter().filter(|x| x.len() >= 4));
    // swapped neighbouring letters: "specter" -> "spectre"
    for (i, word) in w.iter().enumerate() {
        let c: Vec<char> = word.chars().collect();
        if c.len() < 4 {
            continue;
        }
        for k in 0..c.len() - 1 {
            if c[k] == c[k + 1] {
                continue;
            }
            let mut s = c.clone();
            s.swap(k, k + 1);
            let mut v = w.clone();
            v[i] = s.into_iter().collect();
            out.push(join(&v));
        }
    }
    // run-together words: "inspectre" -> "in spectre" / "in/spectre"
    if w.len() == 1 && w[0].chars().count() >= 6 {
        let c: Vec<char> = w[0].chars().collect();
        for at in 2..=4 {
            let (a, b): (String, String) = (c[..at].iter().collect(), c[at..].iter().collect());
            out.push(format!("{a} {b}"));
            out.push(format!("{a}/{b}"));
        }
    }
    // one letter missing or extra
    for (i, word) in w.iter().enumerate() {
        let c: Vec<char> = word.chars().collect();
        if c.len() < 5 {
            continue;
        }
        for k in 0..c.len() {
            let mut s = c.clone();
            s.remove(k);
            let mut v = w.clone();
            v[i] = s.into_iter().collect();
            out.push(join(&v));
        }
    }
    // the start of the last word: AniList matches word beginnings
    if let Some(last) = w.last() {
        let c: Vec<char> = last.chars().collect();
        for keep in (3..c.len()).rev() {
            let mut v = w.clone();
            *v.last_mut().unwrap() = c[..keep].iter().collect();
            out.push(join(&v));
        }
        // and with the separators AniList titles use
        if w.len() >= 2 {
            out.push(w.join("/"));
        }
    }
    let mut seen = std::collections::HashSet::new();
    seen.insert(words(q).join(" "));
    out.retain(|v| seen.insert(v.clone()));
    out.truncate(24);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typo_variants_reach_the_real_title() {
        assert!(variants("in/specter").contains(&"in spectre".to_string()));
        assert!(variants("inspectre").contains(&"in spectre".to_string()));
        assert!(variants("narutto").iter().any(|v| v == "naruto"));
    }

    #[test]
    fn a_misspelled_word_in_a_long_query_still_tries_each_word() {
        let v = variants("jujutsu kaisan");
        assert!(v.contains(&"jujutsu".to_string()), "{v:?}");
        assert!(v.contains(&"kaisan".to_string()), "{v:?}");
        assert!(v.len() <= 24);
    }

    #[test]
    fn closer_titles_score_higher() {
        assert!(score("in/specter", "In/Spectre") > score("in/specter", "Wagamama High Spec"));
        assert!(score("kyokou suiri", "Kyokou Suiri") > 0.9);
    }
}

#[cfg(test)]
mod live {
    #[tokio::test]
    #[ignore = "uses the network"]
    async fn misspelled_titles_are_found() {
        let a = crate::AniList::new();
        for (q, want) in [("in/specter", "In/Spectre"), ("inspectre", "In/Spectre"), ("narutto", "Naruto"), ("one pice", "One Piece"), ("jujutsu kaisan", "Jujutsu Kaisen")] {
            let r = match a.search(q, koma_core::MediaKind::Anime).await { Ok(r) => r, Err(e) => panic!("{q}: {e}") };
            println!("{q}: {:?}", r.iter().take(3).map(|m| m.title.clone()).collect::<Vec<_>>());
            assert!(r.iter().take(3).any(|m| m.title.contains(want)), "{q}");
        }
    }
}
