use super::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Copy, Debug, ValueEnum, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Rank at most 32 lexical candidates (or the requested limit) with the local encoder
    Cascade,
    /// Route exact labels locally, identifiers to hybrid, and prose to semantic search
    Adaptive,
    Hybrid,
    Bm25,
    Semantic,
}

pub fn tokens(s: &str) -> Vec<String> {
    let mut out = vec![];
    let normalized = s.nfc().collect::<String>().to_lowercase();
    let ko = |c: char| ('가'..='힣').contains(&c);
    for word in normalized
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
    {
        out.push(word.to_owned());
        for run in word.split(|c| !ko(c)).filter(|s| !s.is_empty()) {
            if run != word {
                out.push(run.to_owned());
            }
            if run.chars().count() > 2 {
                for pair in run.chars().collect::<Vec<_>>().windows(2) {
                    out.push(pair.iter().collect())
                }
            }
        }
    }
    out
}

pub(super) fn visit(hit: &Hit, mut f: impl FnMut(String, f32)) -> usize {
    let m = &hit.meta;
    let mut len = 0;
    for (field, weight) in [
        (m.title.as_str(), 4.),
        (&m.tags.join(" "), 3.),
        (hit.id.split_once(':').unwrap().1, 1.5),
        (&m.kind, 1.),
        (&m.description, 1.),
    ] {
        for token in tokens(field) {
            len += 1;
            f(token, weight);
        }
    }
    len
}

pub(super) fn weight(n: f32, df: f32, avg: f32, len: usize, f: f32) -> f32 {
    let norm = 1.2 * (0.25 + 0.75 * len as f32 / avg);
    ((n + 1.) / (df + 0.5)).ln() * 2.2 * f / (f + norm)
}

pub(super) fn scan(hits: &[Hit], terms: &BTreeSet<String>) -> Vec<f32> {
    let mut df = HashMap::new();
    let mut total = 0;
    let mut rows = vec![];
    for hit in hits {
        let mut tf = BTreeMap::new();
        let len = visit(hit, |word, w| {
            if terms.contains(&word) {
                *tf.entry(word).or_insert(0f32) += w;
            }
        });
        for word in tf.keys() {
            *df.entry(word.clone()).or_insert(0f32) += 1.;
        }
        total += len;
        rows.push((tf, len));
    }
    let n = hits.len() as f32;
    let avg = (total as f32 / n).max(1.);
    rows.into_iter()
        .map(|(tf, len)| tf.iter().map(|(w, f)| weight(n, df[w], avg, len, *f)).sum())
        .collect()
}

fn adaptive_mode(hits: &[Hit], query: &str, exact: bool) -> Mode {
    let label = query.trim();
    if !exact
        && hits.iter().any(|h| {
            h.meta.title.eq_ignore_ascii_case(label)
                || h.meta
                    .tags
                    .iter()
                    .any(|tag| tag.eq_ignore_ascii_case(label))
        })
    {
        return Mode::Bm25;
    }
    if label.split_whitespace().any(|word| {
        let word = word.trim_end_matches(['.', '?', '!']);
        word.contains(['-', '_', '.', '/']) && word.chars().any(|c| c.is_ascii_alphanumeric())
    }) {
        return Mode::Hybrid;
    }
    Mode::Semantic
}

// For an explicit cascade on a fresh, unfiltered bundle, decode only
// the lexical candidates. A shortlist miss falls back to full collection.
pub fn cached_cascade(
    local: &Path,
    global: &Path,
    scope: Scope,
    cache: &Path,
    query: &str,
    settings: &Settings,
    limit: usize,
    explain: bool,
    rerank: bool,
) -> Result<Option<Vec<Hit>>> {
    let Ok(hits) = postings::shortlist(local, global, scope, cache, query, limit.max(32), explain)
    else {
        return Ok(None);
    };
    if explain {
        eprintln!("cascade sqlite candidates={}", hits.len());
    }
    if hits.is_empty() {
        return Ok(Some(hits));
    }
    let mut dense = settings.clone();
    dense.mode = Mode::Semantic;
    rank(
        hits, query, cache, dense, explain, limit, false, false, false, rerank,
    )
    .map(Some)
}

pub fn rank(
    mut hits: Vec<Hit>,
    query: &str,
    cache: &Path,
    mut settings: Settings,
    explain: bool,
    limit: usize,
    refresh: bool,
    auto: bool,
    rrf: bool,
    rerank: bool,
) -> Result<Vec<Hit>> {
    let mut result = vec![];
    let terms: BTreeSet<_> = tokens(query).into_iter().collect();
    ensure!(!terms.is_empty(), "no searchable terms");
    if settings.mode == Mode::Cascade {
        settings.mode = Mode::Semantic;
        if !settings.exact {
            let bm = postings::scores(&hits, &terms, cache, explain)
                .unwrap_or_else(|| scan(&hits, &terms));
            let mut selected: Vec<Scored> = bm
                .into_iter()
                .enumerate()
                .filter(|(_, s)| *s > 0.)
                .map(|(i, s)| (s, 0., 0., i))
                .collect();
            top_scores(&mut selected, limit.max(32));
            if explain {
                eprintln!("cascade candidates={}/{}", selected.len(), hits.len());
            }
            hits = selected
                .into_iter()
                .map(|row| std::mem::take(&mut hits[row.3]))
                .collect();
            if hits.is_empty() {
                return Ok(vec![]);
            }
        }
    }
    let mut mode = settings.mode;
    let adaptive = mode == Mode::Adaptive;
    if adaptive {
        mode = adaptive_mode(&hits, query, settings.exact);
        settings.mode = mode;
        if explain {
            eprintln!("adaptive mode={mode:?}");
        }
    }
    let mut scores = if mode == Mode::Semantic {
        vec![0.; hits.len()]
    } else {
        postings::scores(&hits, &terms, cache, explain).unwrap_or_else(|| scan(&hits, &terms))
    };
    let sims = if mode == Mode::Bm25 {
        vec![0.; hits.len()]
    } else {
        match native::similarities(
            &hits, query, cache, &settings, refresh, explain, limit, &scores,
        ) {
            Ok(v) => v,
            Err(e) if (auto || adaptive) && !settings.exact => {
                eprintln!("Embedding unavailable ({e}), using BM25");
                if mode == Mode::Semantic {
                    scores = postings::scores(&hits, &terms, cache, explain)
                        .unwrap_or_else(|| scan(&hits, &terms));
                }
                mode = Mode::Bm25;
                vec![0.; hits.len()]
            }
            Err(e) => return Err(e),
        }
    };
    let mut ranked = vec![];
    for (index, (sim, bm)) in sims.into_iter().zip(scores).enumerate() {
        let bm = if mode == Mode::Semantic { 0. } else { bm };
        let score = match mode {
            Mode::Adaptive | Mode::Cascade => unreachable!("route resolved before scoring"),
            Mode::Bm25 => bm,
            Mode::Semantic => sim,
            Mode::Hybrid => 0.25 * bm / (bm + 3.) + sim.max(0.),
        };
        if score > 0. {
            ranked.push((score, bm, sim, index));
        }
    }
    if mode == Mode::Hybrid && rrf {
        for row in &mut ranked {
            row.0 = 0.;
        }
        for lexical in [true, false] {
            let score = |i: usize| if lexical { ranked[i].1 } else { ranked[i].2 };
            let mut order: Vec<_> = (0..ranked.len()).filter(|&i| score(i) > 0.).collect();
            order.sort_by(|&a, &b| score(b).total_cmp(&score(a)));
            for (pos, i) in order.into_iter().enumerate() {
                ranked[i].0 += 1. / (61. + pos as f32);
            }
        }
    }
    top_scores(&mut ranked, if rerank { limit.max(32) } else { limit });
    if rerank {
        let phrase = query.trim().to_lowercase();
        let count = ranked.len().min(32);
        ranked[..count].sort_by_cached_key(|row| {
            let m = &hits[row.3].meta;
            let title = m.title.to_lowercase();
            let exact = title == phrase || m.tags.iter().any(|t| t.to_lowercase() == phrase);
            let coverage = tokens(&title)
                .into_iter()
                .filter(|t| terms.contains(t))
                .collect::<HashSet<_>>()
                .len();
            std::cmp::Reverse((exact, title.contains(&phrase), coverage))
        });
    }
    for (score, bm, sim, index) in ranked.into_iter().take(limit) {
        let mut hit = std::mem::take(&mut hits[index]);
        if mode == Mode::Semantic && !rerank {
            hit.cosine = Some(sim);
        }
        if explain && mode == Mode::Semantic && !rerank {
            eprintln!("{} cosine={sim:.4}", hit.id);
        } else if explain {
            eprintln!("{} bm25={bm:.3} cosine={sim:.3} score={score:.3}", hit.id);
        }
        result.push(hit);
    }
    Ok(result)
}

// Partition compact scores, preserving the full stable sort's tie order.
type Scored = (f32, f32, f32, usize);
fn top_scores(rows: &mut Vec<Scored>, keep: usize) {
    let compare = |a: &Scored, b: &Scored| b.0.total_cmp(&a.0).then(a.3.cmp(&b.3));
    if rows.len() > keep {
        rows.select_nth_unstable_by(keep, compare);
        rows.truncate(keep);
    }
    rows.sort_unstable_by(compare);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adaptive_routes_without_network() {
        let mut hit = Hit::default();
        hit.meta.title = "Release notes".into();
        hit.meta.tags = vec!["API_KEY".into()];
        let hits = [hit];
        assert_eq!(adaptive_mode(&hits, "release notes", false), Mode::Bm25);
        assert_eq!(adaptive_mode(&hits, "API_KEY", false), Mode::Bm25);
        assert_eq!(adaptive_mode(&hits, "API_KEY", true), Mode::Hybrid);
        assert_eq!(adaptive_mode(&hits, "release notes", true), Mode::Semantic);
        assert_eq!(
            adaptive_mode(&hits, "check deploy.yml", false),
            Mode::Hybrid
        );
        assert_eq!(
            adaptive_mode(&hits, "How do I deploy?", false),
            Mode::Semantic
        );
    }

    #[test]
    fn partial_ranking_preserves_ties() {
        let data: Vec<Scored> = (0..4096)
            .map(|i| (((i * 79) % 109) as f32, 0., 0., i))
            .collect();
        let mut expected = data.clone();
        expected.sort_by(|a, b| b.0.total_cmp(&a.0));
        for k in [0, 1, 8, 32, 64, 4096, 5000] {
            let mut rows = data.clone();
            top_scores(&mut rows, k);
            assert_eq!(rows, expected[..k.min(data.len())]);
        }
    }
    #[test]
    fn korean() {
        assert!(tokens("서버배포를").contains(&"배포".to_owned()));
        assert!(tokens("배포").contains(&"배포".to_owned()));
    }
}
