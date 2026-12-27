use super::*;
use std::collections::{HashMap, HashSet};
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Copy, ValueEnum, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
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

pub fn rank(
    hits: Vec<Hit>,
    query: &str,
    cache: &Path,
    settings: &Settings,
    explain: bool,
    limit: usize,
    refresh: bool,
    auto: bool,
    rrf: bool,
    rerank: bool,
) -> Result<Vec<Hit>> {
    let mut result = vec![];
    let terms: HashSet<_> = tokens(query).into_iter().collect();
    ensure!(!terms.is_empty(), "no searchable terms");
    let mut mode = settings.mode;
    let sims = if mode == Mode::Bm25 {
        vec![0.; hits.len()]
    } else {
        match native::similarities(&hits, query, cache, settings, refresh, explain) {
            Ok(v) => v,
            Err(e) if auto => {
                eprintln!("Embedding unavailable ({e}), using BM25");
                mode = Mode::Bm25;
                vec![0.; hits.len()]
            }
            Err(e) => return Err(e),
        }
    };
    if mode == Mode::Semantic && !rerank {
        let mut items: Vec<_> = hits.into_iter().zip(sims).collect();
        items.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (hit, sim) in items.into_iter().filter(|(_, s)| *s > 0.).take(limit) {
            if explain {
                eprintln!("{} cosine={sim:.4}", hit.id);
            }
            result.push(hit);
        }
        return Ok(result);
    }
    let mut df = HashMap::new();
    let mut total = 0usize;
    let n = hits.len() as f32;
    let mut rows = vec![];
    for (hit, sim) in hits.into_iter().zip(sims) {
        let m = &hit.meta;
        let mut tf = HashMap::new();
        let mut len = 0;
        for (field, weight) in [
            (m.title.as_str(), 4.),
            (&m.tags.join(" "), 3.),
            (hit.id.split_once(':').unwrap().1, 1.5),
            (&m.kind, 1.),
            (&m.description, 1.),
        ] {
            if mode == Mode::Semantic {
                break;
            }
            for token in tokens(field) {
                len += 1;
                if terms.contains(&token) {
                    *tf.entry(token).or_insert(0f32) += weight;
                }
            }
        }
        for word in tf.keys() {
            *df.entry(word.clone()).or_insert(0f32) += 1.;
        }
        total += len;

        rows.push((hit, tf, len, sim));
    }
    let avg = (total as f32 / n).max(1.);
    let mut ranked = vec![];
    for (hit, tf, len, sim) in rows {
        let norm = 1.2 * (0.25 + 0.75 * len as f32 / avg);
        let bm = tf
            .iter()
            .map(|(w, f)| ((n + 1.) / (df[w] + 0.5)).ln() * 2.2 * f / (f + norm))
            .sum::<f32>();
        let score = match mode {
            Mode::Bm25 => bm,
            Mode::Semantic => sim,
            Mode::Hybrid => 0.25 * bm / (bm + 3.) + sim.max(0.),
        };
        if score > 0. {
            ranked.push((score, bm, sim, hit));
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
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    if rerank {
        let phrase = query.trim().to_lowercase();
        let count = ranked.len().min(32);
        ranked[..count].sort_by_cached_key(|row| {
            let m = &row.3.meta;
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
    for (score, bm, sim, hit) in ranked.into_iter().take(limit) {
        if explain {
            eprintln!("{} bm25={bm:.3} cosine={sim:.3} score={score:.3}", hit.id);
        }
        result.push(hit);
    }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn korean() {
        assert!(tokens("서버배포를").contains(&"배포".to_owned()));
        assert!(tokens("배포").contains(&"배포".to_owned()));
    }
}
