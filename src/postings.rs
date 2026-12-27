//! Store raw term frequencies. Recompute IDF and length normalization over
//! exactly the requested scope so an edit never rewrites unrelated postings.
use super::*;
use rusqlite::params;
use std::collections::{BTreeSet, HashMap};

fn lookup(hits: &[Hit], terms: &BTreeSet<String>, cache: &Path) -> Result<Vec<f32>> {
    let mut db = store::open(cache)?;
    let tx = db.transaction()?;
    let mut ids = HashMap::<i64, Vec<usize>>::new();
    let mut bundles = BTreeSet::new();
    let mut lengths = Vec::with_capacity(hits.len());
    for (i, h) in hits.iter().enumerate() {
        let r = h.record.context("uncached document")?;
        bundles.insert((r.bundle, r.revision));
        ids.entry(r.doc).or_default().push(i);
        lengths.push(r.len);
    }
    for &(id, rev) in &bundles {
        let now: i64 = tx.query_row("SELECT revision FROM bundles_v2 WHERE id=?", [id], |r| {
            r.get(0)
        })?;
        ensure!(now == rev, "bundle changed");
    }
    let n = hits.len() as f32;
    let avg = (lengths.iter().sum::<usize>() as f32 / n).max(1.);
    let mut scores = vec![0.; hits.len()];
    let mut get = tx.prepare("SELECT doc,tf FROM terms_v2 WHERE bundle=? AND term=?")?;
    let mut matches = Vec::new();
    for word in terms {
        matches.clear();
        for &(bundle, _) in &bundles {
            let mut rows = get.query(params![bundle, word])?;
            while let Some(row) = rows.next()? {
                if let Some(indices) = ids.get(&row.get::<_, i64>(0)?) {
                    let f: f32 = row.get(1)?;
                    for &i in indices {
                        matches.push((i, f))
                    }
                }
            }
        }
        let df = matches.len() as f32;
        for &(i, f) in &matches {
            scores[i] += rank::weight(n, df, avg, lengths[i], f);
        }
    }
    Ok(scores)
}
pub fn scores(
    hits: &[Hit],
    terms: &BTreeSet<String>,
    cache: &Path,
    explain: bool,
) -> Option<Vec<f32>> {
    if hits.len() < 256 {
        return None;
    }
    match lookup(hits, terms, cache) {
        Ok(scores) => {
            if explain {
                eprintln!("sqlite bm25: hit")
            }
            Some(scores)
        }
        Err(e) => {
            if explain {
                eprintln!("sqlite bm25: scan fallback ({e})")
            }
            None
        }
    }
}

// For a fresh full bundle, rank in one read snapshot. Only deserialize
// the selected records. On stale or missing data use the ordinary collector.
pub fn shortlist(
    local: &Path,
    global: &Path,
    scope: Scope,
    cache: &Path,
    query: &str,
    limit: usize,
    explain: bool,
) -> Result<Vec<Hit>> {
    let terms: BTreeSet<_> = rank::tokens(query).into_iter().collect();
    ensure!(!terms.is_empty(), "no searchable terms");
    let mut db = store::open(cache)?;
    let tx = db.transaction()?;
    let mut bundles = vec![];
    let (mut count, mut total) = (0i64, 0i64);
    for (prefix, root, skip) in [
        ("project", local, matches!(scope, Scope::Global)),
        ("global", global, matches!(scope, Scope::Project)),
    ] {
        if skip || !root.try_exists()? {
            continue;
        }
        ensure!(root.is_dir(), "invalid bundle");
        let root = root.canonicalize()?;
        let id: i64 = tx.query_row(
            "SELECT id FROM bundles_v2 WHERE root=? AND unixepoch()-checked BETWEEN 0 AND 59",
            [root.as_os_str().as_encoded_bytes()],
            |r| r.get(0),
        )?;
        let (n, len): (i64, i64) = tx.query_row(
            "SELECT count(*),coalesce(sum(len),0) FROM docs_v2 WHERE bundle=? AND meta IS NOT NULL",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        count += n;
        total += len;
        bundles.push((prefix, id));
    }
    ensure!(!bundles.is_empty(), "no bundle");
    let n = count as f32;
    let avg = (total as f32 / n).max(1.);
    let mut matches = Vec::new();
    let mut scores = HashMap::new();
    let mut stmt=tx.prepare("SELECT d.id,d.path,d.len,t.tf FROM terms_v2 t JOIN docs_v2 d ON d.id=t.doc WHERE t.bundle=? AND t.term=?")?;
    for word in terms {
        matches.clear();
        for &(prefix, bundle) in &bundles {
            let mut rows = stmt.query(params![bundle, word])?;
            while let Some(r) = rows.next()? {
                let doc: i64 = r.get(0)?;
                let f: f32 = r.get(3)?;
                let len = usize::try_from(r.get::<_, i64>(2)?)?;
                let path = r.get::<_, String>(1)?;
                scores.entry((prefix, doc)).or_insert((path, 0f32));
                matches.push((prefix, doc, len, f));
            }
        }
        let df = matches.len() as f32;
        for &(prefix, doc, len, f) in &matches {
            scores.get_mut(&(prefix, doc)).unwrap().1 += rank::weight(n, df, avg, len, f);
        }
    }
    let mut ranked: Vec<_> = scores.into_iter().collect();
    ranked.sort_unstable_by(|((pa, _), (a, x)), ((pb, _), (b, y))| {
        y.total_cmp(x)
            .then_with(|| pb.cmp(pa))
            .then_with(|| a.cmp(b))
    });
    let mut get = tx.prepare("SELECT meta FROM docs_v2 WHERE id=?")?;
    let mut out = vec![];
    if explain {
        eprintln!("sqlite bm25: shortlist")
    }
    for ((prefix, doc), (path, score)) in ranked.into_iter().take(limit) {
        let raw: String = get.query_row([doc], |r| r.get(0))?;
        let id = format!("{prefix}:{path}");
        if explain {
            eprintln!("{id} bm25={score:.3} cosine=0.0000 score={score:.3}")
        }
        out.push(Hit {
            id,
            record: None,
            meta: serde_json::from_str(&raw)?,
        });
    }
    Ok(out)
}
