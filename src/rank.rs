use super::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Copy, Debug, ValueEnum, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Rank at most 32 lexical candidates (or the requested limit) with the local encoder
    Cascade,
    /// Resolve a unique exact label first, then embed at most max(8, limit) lexical candidates locally
    Staged,
    /// Send query and up to 32 candidate titles/descriptions to the configured embedding API
    #[serde(skip_deserializing)]
    Remote,
    /// Route exact labels locally, identifiers to hybrid, and prose to semantic search
    Adaptive,
    Hybrid,
    Bm25,
    /// Rank complete Markdown bodies with a local full-text index, built on first use
    Body,
    Semantic,
}

fn pool(settings: &Settings, limit: usize) -> usize {
    match settings.mode {
        Mode::Remote => usize::from(settings.remote_candidates.unwrap_or(32)),
        Mode::Staged => limit.max(8),
        _ => limit.max(32),
    }
}

fn exact_label(hits: &[Hit], query: &str) -> Option<usize> {
    let mut labels = hits
        .iter()
        .enumerate()
        .filter(|(_, h)| h.meta.title.eq_ignore_ascii_case(query.trim()));
    let (i, _) = labels.next()?;
    labels.next().is_none().then_some(i)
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
    weighted_tf(weight_factor(n, df), avg, len, f)
}
pub(super) fn weight_factor(n: f32, df: f32) -> f32 {
    ((n + 1.) / (df + 0.5)).ln() * 2.2
}
pub(super) fn weighted_tf(factor: f32, avg: f32, len: usize, f: f32) -> f32 {
    let norm = 1.2 * (0.25 + 0.75 * len as f32 / avg);
    factor * f / (f + norm)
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

// For an explicit cascade on a fresh bundle or folder, decode only
// the lexical candidates. A shortlist miss falls back to full collection.
pub fn cached_cascade(
    selection: postings::Selection<'_>,
    query: &str,
    settings: &Settings,
    limit: usize,
    explain: bool,
    rerank: bool,
) -> Result<Option<Vec<Hit>>> {
    if settings.mode == Mode::Remote {
        ensure!(
            !rerank && limit <= 32,
            "remote requires a limit <= 32 and no --rerank"
        );
    }
    let cache = selection.cache;
    let Ok(mut hits) = selection.shortlist(query, pool(settings, limit), explain) else {
        return Ok(None);
    };
    if explain {
        eprintln!("cascade sqlite candidates={}", hits.len());
    }
    if hits.is_empty() {
        return Ok(Some(hits));
    }
    if settings.mode == Mode::Staged
        && limit == 1
        && let Some(i) = exact_label(&hits, query)
    {
        if explain {
            eprintln!("staged exact label");
        }
        return Ok(Some(vec![hits.swap_remove(i)]));
    }
    let mut dense = settings.clone();
    if settings.mode == Mode::Remote {
        // The SQLite shortlist already applied lexical ranking.

        return remote::rerank(
            hits,
            query,
            cache,
            limit,
            settings.remote_candidates,
            explain,
            false,
        )
        .map(Some);
    }
    dense.mode = Mode::Semantic;
    rank(
        hits,
        query,
        cache,
        dense,
        Options {
            explain,
            limit,
            refresh: false,
            auto: false,
            rrf: false,
            rerank,
        },
        None,
    )
    .map(Some)
}

#[derive(Clone, Copy)]
pub(crate) struct Options {
    pub explain: bool,
    pub limit: usize,
    pub refresh: bool,
    pub auto: bool,
    pub rrf: bool,
    pub rerank: bool,
}
pub fn rank(
    mut hits: Vec<Hit>,
    query: &str,
    cache: &Path,
    mut settings: Settings,
    options: Options,
    prepared: Option<native::PreparedQuery>,
) -> Result<Vec<Hit>> {
    let Options {
        explain,
        limit,
        refresh,
        auto,
        rrf,
        rerank,
    } = options;
    let mut result = vec![];
    let terms: BTreeSet<_> = tokens(query).into_iter().collect();
    ensure!(!terms.is_empty(), "no searchable terms");
    let remote = settings.mode == Mode::Remote;
    if remote {
        ensure!(
            !settings.exact && !rrf && !rerank && limit <= 32,
            "remote requires a limit <= 32 and no --exact, --rrf or --rerank"
        );
    }
    // Body ranking reads its own index and never reaches the metadata rankers.
    ensure!(
        settings.mode != Mode::Body,
        "body ranking does not combine with this option"
    );
    let source_mode = settings.mode;
    if matches!(source_mode, Mode::Cascade | Mode::Remote | Mode::Staged) {
        let candidates = pool(&settings, limit);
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
            top_scores(&mut selected, candidates);
            if explain {
                eprintln!("cascade candidates={}/{}", selected.len(), hits.len());
            }
            hits = selected
                .into_iter()
                .map(|row| std::mem::take(&mut hits[row.3]))
                .collect();
            if source_mode == Mode::Staged
                && limit == 1
                && let Some(i) = exact_label(&hits, query)
            {
                if explain {
                    eprintln!("staged exact label");
                }
                return Ok(vec![hits.swap_remove(i)]);
            }
            if hits.is_empty() {
                return Ok(vec![]);
            }
        }
    }
    if remote {
        return remote::rerank(
            hits,
            query,
            cache,
            limit,
            settings.remote_candidates,
            explain,
            refresh,
        );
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
        match native::similarities(&hits, query, cache, &settings, options, &scores, prepared) {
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
            Mode::Adaptive | Mode::Body | Mode::Cascade | Mode::Remote | Mode::Staged => {
                unreachable!("route resolved before scoring")
            }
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
