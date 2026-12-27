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
    let mut db = rusqlite::Connection::open_with_flags(
        cache.join("search.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(std::time::Duration::from_millis(200))?;
    db.pragma_update(None, "trusted_schema", false)?;
    // Map pages on demand. Avoid one random metadata lookup per posting.
    db.pragma_update(None, "mmap_size", 64 * 1024 * 1024)?;
    let tx = db.transaction()?;
    let mut bundles = vec![];
    let mut docs = Vec::new();
    let mut total = 0usize;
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
        let mut ids = HashMap::new();
        let mut lengths = tx.prepare(
            "SELECT id,len FROM docs_v2 INDEXED BY docs_path_lengths WHERE bundle=? AND meta IS NOT NULL ORDER BY path",
        )?;
        let mut rows = lengths.query([id])?;
        while let Some(row) = rows.next()? {
            let doc: i64 = row.get(0)?;
            let len = usize::try_from(row.get::<_, i64>(1)?)?;
            total += len;
            ids.insert(doc, docs.len());
            docs.push((prefix, doc, len, 0f32));
        }
        bundles.push((id, ids));
    }
    ensure!(!bundles.is_empty(), "no bundle");
    let n = docs.len() as f32;
    let avg = (total as f32 / n).max(1.);
    let mut matches = Vec::new();
    let mut stmt = tx.prepare("SELECT doc,tf FROM terms_v2 WHERE bundle=? AND term=?")?;
    for word in terms {
        matches.clear();
        for (bundle, ids) in &bundles {
            let mut rows = stmt.query(params![bundle, word])?;
            while let Some(r) = rows.next()? {
                let doc: i64 = r.get(0)?;
                matches.push((
                    *ids.get(&doc).context("missing document")?,
                    r.get::<_, f32>(1)?,
                ));
            }
        }
        let df = matches.len() as f32;
        for &(i, f) in &matches {
            docs[i].3 += rank::weight(n, df, avg, docs[i].2, f);
        }
    }
    // Break ties by original project/global and path order.
    let mut ranked: Vec<_> = (0..docs.len()).filter(|&i| docs[i].3 > 0.).collect();
    let compare = |&a: &usize, &b: &usize| docs[b].3.total_cmp(&docs[a].3).then(a.cmp(&b));
    if ranked.len() > limit {
        ranked.select_nth_unstable_by(limit, compare);
        ranked.truncate(limit);
    }
    ranked.sort_unstable_by(compare);
    let mut get = tx.prepare("SELECT path,meta FROM docs_v2 WHERE id=?")?;
    let mut out = vec![];
    if explain {
        eprintln!("sqlite bm25: shortlist")
    }
    for i in ranked {
        let (prefix, doc, _, score) = &docs[i];
        let (path, raw): (String, String) = get.query_row([doc], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let id = format!("{prefix}:{path}");
        if explain {
            eprintln!("{id} bm25={score:.3} cosine=0.0000 score={score:.3}")
        }
        out.push(Hit {
            cosine: None,
            id,
            record: None,
            meta: serde_json::from_str(&raw)?,
        });
    }
    Ok(out)
}
