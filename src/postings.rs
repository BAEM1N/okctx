//! A snapshot is identified by the ordered, scoped fields used in BM25.
//! Bound storage to eight snapshots. Eviction only affects performance.
use super::*;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{BTreeSet, HashMap};

fn fingerprint(hits: &[Hit]) -> blake3::Hash {
    let mut h = blake3::Hasher::new();
    for hit in hits {
        let m = &hit.meta;
        h.update(&m.tags.len().to_le_bytes());
        for s in [&hit.id, &m.title, &m.kind, &m.description]
            .into_iter()
            .chain(m.tags.iter())
        {
            h.update(&s.len().to_le_bytes());
            h.update(s.as_bytes());
        }
    }
    h.finalize()
}

fn rebuild(db: &mut Connection, hits: &[Hit], key: &[u8], slot: u8) -> Result<()> {
    let mut lists: HashMap<String, Vec<(u32, f32)>> = HashMap::new();
    let mut lengths = Vec::with_capacity(hits.len());
    for (i, hit) in hits.iter().enumerate() {
        let id = u32::try_from(i)?;
        lengths.push(rank::visit(hit, |word, w| {
            let list = lists.entry(word).or_default();
            match list.last_mut() {
                Some((idx, tf)) if *idx == id => *tf += w,
                _ => list.push((id, w)),
            }
        }));
    }
    let n = hits.len() as f32;
    let avg = (lengths.iter().sum::<usize>() as f32 / n).max(1.);
    let tx = db.transaction()?;
    tx.execute("DELETE FROM postings_v1 WHERE slot=?", [slot])?;
    {
        let mut put = tx.prepare("INSERT INTO postings_v1 VALUES(?,?,?)")?;
        let mut blob = Vec::new();
        for (word, list) in lists {
            blob.clear();
            let df = list.len() as f32;
            for (id, tf) in list {
                let score = rank::weight(n, df, avg, lengths[id as usize], tf);
                blob.extend(id.to_le_bytes());
                blob.extend(score.to_le_bytes());
            }
            put.execute(params![slot, word, blob])?;
        }
    }
    tx.execute(
        "INSERT OR REPLACE INTO snapshots_v1 VALUES(?,?)",
        params![slot, key],
    )?;
    tx.commit()?;
    Ok(())
}

fn lookup(
    db: &mut Connection,
    n: usize,
    terms: &BTreeSet<String>,
    key: &[u8],
    slot: u8,
) -> Result<Option<Vec<f32>>> {
    // Hold the same read snapshot even if another CLI replaces this slot.
    let tx = db.transaction()?;
    let valid = tx
        .query_row(
            "SELECT 1 FROM snapshots_v1 WHERE slot=? AND digest=?",
            params![slot, key],
            |_| Ok(()),
        )
        .optional()?;
    if valid.is_none() {
        return Ok(None);
    }
    let mut get = tx.prepare("SELECT scores FROM postings_v1 WHERE slot=? AND term=?")?;
    let mut scores = vec![0.; n];
    for word in terms {
        let Some(blob) = get
            .query_row(params![slot, word], |r| r.get::<_, Vec<u8>>(0))
            .optional()?
        else {
            continue;
        };
        ensure!(blob.len() % 8 == 0, "invalid posting length");
        for pair in blob.chunks_exact(8) {
            let id = u32::from_le_bytes(pair[..4].try_into()?) as usize;
            let weight = f32::from_le_bytes(pair[4..].try_into()?);
            ensure!(weight.is_finite() && weight > 0., "invalid BM25 weight");
            *scores.get_mut(id).context("invalid posting ID")? += weight;
        }
    }
    Ok(Some(scores))
}

pub fn scores(
    hits: &[Hit],
    terms: &BTreeSet<String>,
    cache: &Path,
    refresh: bool,
    explain: bool,
) -> Option<Vec<f32>> {
    if hits.len() < 256 {
        return None;
    }
    let key = fingerprint(hits);
    let key = key.as_bytes().as_slice();
    let slot = key[0] % 8;
    let run = || -> Result<Vec<f32>> {
        let mut db = store::open(cache)?;
        if !refresh && let Some(scores) = lookup(&mut db, hits.len(), terms, key, slot)? {
            if explain {
                eprintln!("sqlite bm25: hit")
            }
            return Ok(scores);
        }
        rebuild(&mut db, hits, key, slot)?;
        if explain {
            eprintln!("sqlite bm25: built")
        }
        lookup(&mut db, hits.len(), terms, key, slot)?.context("snapshot evicted")
    };
    run()
        .map_err(|e| {
            if explain {
                eprintln!("sqlite bm25: scan fallback ({e})")
            }
        })
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn postings_match_scan_and_invalidate() {
        let cache = PathBuf::from(format!("target/score-test-{}", std::process::id()));
        let mut hits:Vec<_>=(0..260).map(|i|Hit{
            id:format!("project:topic-{i}.md"),
            meta:serde_json::from_value(serde_json::json!({"title":format!("배포 {i}"),"description":"배포 후 rollback rollback","type":"Reference","tags":["deploy","배포"]})).unwrap()
        }).collect();
        let words = rank::tokens("배포 2 rollback deploy missing")
            .into_iter()
            .collect();
        for refresh in [true, false] {
            assert_eq!(
                scores(&hits, &words, &cache, refresh, false).unwrap(),
                rank::scan(&hits, &words)
            );
        }
        hits[1].meta.description = "missing".into();
        hits[2].meta.tags.clear();
        hits.swap(1, 3);
        assert_eq!(
            scores(&hits, &words, &cache, false, false).unwrap(),
            rank::scan(&hits, &words)
        );
        assert!(scores(&hits[..8], &words, &cache, false, false).is_none());
        assert!(scores(&hits, &words, &cache.join("search.sqlite3"), false, false).is_none());
    }
}
