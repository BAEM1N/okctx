//! Explicit, query-independent warming for large, relatively stable catalogs.
//! Persist the same lossless posting representation used by streaming search.
use super::*;
use rusqlite::{Connection, OptionalExtension, Transaction};
use serde_json::{Value, json};

const MAX_TERMS: usize = 128;
const MIN_DOCS: usize = 1024;
const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS prepared_terms_v1(
    bundle INTEGER NOT NULL REFERENCES bundles_v2(id) ON DELETE CASCADE,
    term TEXT NOT NULL,revision INTEGER NOT NULL,packed BLOB NOT NULL,
    PRIMARY KEY(bundle,term)) WITHOUT ROWID;
    CREATE TABLE IF NOT EXISTS prepared_ready_v1(
    bundle INTEGER PRIMARY KEY REFERENCES bundles_v2(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL, terms INTEGER NOT NULL, bytes INTEGER NOT NULL);";

fn hasher(bundle: i64, revision: i64, word: &str) -> blake3::Hasher {
    let mut h = blake3::Hasher::new();
    h.update(&bundle.to_le_bytes());
    h.update(&revision.to_le_bytes());
    h.update(word.as_bytes());
    h.update(&[0]);
    h
}

// The cache is optional. Even a malformed row must never become evidence,
// panic during decoding, or leave partial contributions in the score array.
fn decode(raw: &[u8], mut h: blake3::Hasher, n: usize) -> Option<Common> {
    if !(34..=WINDOW_WORDS * 2).contains(&raw.len()) || !raw.len().is_multiple_of(2) {
        return None;
    }
    let (stamp, body) = raw.split_at(32);
    if h.update(body).finalize().as_bytes() != stamp {
        return None;
    }
    let data = body
        .chunks_exact(2)
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .collect::<Vec<_>>();
    let mut iter = data.iter().copied();
    let (mut last, mut count) = (0u32, 0usize);
    while let Some(a) = iter.next() {
        let (i, tf) = if a != 0 {
            (
                last.checked_add(u32::from(a >> 5))?,
                f32::from(a & 31) * 0.5,
            )
        } else {
            let mut word = || Some(u32::from(iter.next()?) | (u32::from(iter.next()?) << 16));
            (word()?, f32::from_bits(word()?))
        };
        if i as usize >= n || (count != 0 && i <= last) || !tf.is_finite() || tf <= 0. {
            return None;
        }
        last = i;
        count += 1;
    }
    Some(Common {
        count,
        reads: 1,
        packed: Some(data.into_boxed_slice()),
    })
}

pub(super) fn available(tx: &Connection, folder: &str, n: usize) -> bool {
    folder.is_empty()&& n>=MIN_DOCS && tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='prepared_terms_v1')",
        [],|row|row.get(0)).unwrap_or(false)
}

pub(super) fn load(tx: &Connection, b: &mut Snapshot, word: &str) -> bool {
    if !b.prepared
        || word.len() > 64
        || b.frequencies.len() >= 256
        || b.frequencies.contains_key(word)
    {
        return false;
    }
    let read = || -> Result<Option<Common>> {
        Ok(tx.prepare_cached("SELECT packed FROM prepared_terms_v1 WHERE bundle=? AND term=? AND revision=? AND length(packed)<=?")?
          .query_row(params![b.bundle,word,b.revision,(WINDOW_WORDS*2) as i64], |r| {
             Ok(r.get_ref(0)?.as_blob().ok().and_then(|buf|decode(buf,hasher(b.bundle,b.revision,word),b.docs.len())))
          }).optional()?.flatten())
    };
    let Ok(Some(list)) = read() else { return false };
    let used: usize = b
        .frequencies
        .values()
        .filter_map(|c| c.packed.as_ref())
        .map(|p| p.len())
        .sum();
    if used + list.packed.as_ref().map_or(0, |p| p.len()) > WINDOW_WORDS {
        return false;
    }
    b.frequencies.insert(word.to_owned(), list);
    true
}

fn compile(tx: &Transaction<'_>, snapshot: &Snapshot) -> Result<Vec<(String, Vec<u8>)>> {
    let n = snapshot.docs.len();
    if n < MIN_DOCS {
        return Ok(vec![]);
    }
    let bundle = snapshot.bundle;
    // Lexicon frequencies only. No prompt, user search history, or selected
    // query is ever stored. Build at most one bounded working list at a time.
    let mut candidates = tx.prepare(
        "SELECT term, count(*) AS df FROM terms_v2 WHERE bundle=?1
         GROUP BY term HAVING df>=?2 AND df<=?3 AND length(CAST(term AS BLOB))<=64
         ORDER BY df DESC,term LIMIT ?4",
    )?;
    let mut rows = candidates.query(params![
        bundle,
        (n / 32).max(256) as i64,
        WINDOW_WORDS as i64,
        MAX_TERMS as i64
    ])?;
    let mut fetch = tx.prepare("SELECT doc,tf FROM terms_v2 WHERE bundle=? AND term=?")?;
    let (mut out, mut left) = (Vec::new(), WINDOW_WORDS * 2);
    while let Some(row) = rows.next()? {
        let word = row.get_ref(0)?.as_str()?;
        let df = usize::try_from(row.get::<_, i64>(1)?)?;
        if df * 2 + 32 > left {
            continue;
        }
        let mut terms = fetch.query(params![bundle, word])?;
        let mut hits = Vec::with_capacity(df);
        while let Some(r) = terms.next()? {
            let i = snapshot.ids.get(r.get(0)?).context("missing document")?;
            hits.push((0, i, r.get::<_, f32>(1)?));
        }
        ensure!(hits.len() == df, "posting count changed");
        hits.sort_unstable_by_key(|r| r.1);
        let Some(words) = encode_list(&hits) else {
            continue;
        };
        if words.len() * 2 + 32 > left {
            continue;
        }
        let mut data = Vec::with_capacity(words.len() * 2 + 32);
        data.resize(32, 0);
        for w in words.iter() {
            data.extend_from_slice(&w.to_le_bytes());
        }
        let stamp = hasher(bundle, snapshot.revision, word)
            .update(&data[32..])
            .finalize();
        data[..32].copy_from_slice(stamp.as_bytes());
        left -= data.len();
        out.push((word.to_owned(), data));
    }
    Ok(out)
}

// A warm index with no eligible terms also counts as complete. Check its
// revision and the stamps of all stored lists (at most 4 MiB) before reusing
// it. This does not scan the dictionary or allocate a document snapshot.
fn cached(tx: &Connection, bundle: i64, revision: i64) -> Result<Option<(usize, usize, usize)>> {
    let info = tx
        .query_row(
            "SELECT length(l.packed)/12, m.terms, m.bytes FROM prepared_ready_v1 m
         JOIN lengths_v1 l ON l.bundle=m.bundle AND l.revision=m.revision
         WHERE m.bundle=? AND m.revision=? AND length(l.packed)%12=0",
            params![bundle, revision],
            |r| {
                Ok((
                    r.get::<_, u32>(0)? as usize,
                    r.get::<_, u32>(1)? as usize,
                    r.get::<_, u32>(2)? as usize,
                ))
            },
        )
        .optional()?;
    let Some((_, terms, bytes)) = info else {
        return Ok(None);
    };
    if terms > MAX_TERMS || bytes > WINDOW_WORDS * 2 {
        return Ok(None);
    }
    let mut left = bytes;
    let mut read =
        tx.prepare("SELECT term,revision,packed FROM prepared_terms_v1 WHERE bundle=?")?;
    let mut rows = read.query([bundle])?;
    for _ in 0..terms {
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let word = row.get_ref(0)?.as_str()?;
        let data = row.get_ref(2)?.as_blob()?;
        if row.get::<_, i64>(1)? != revision
            || word.len() > 64
            || !(34..=left).contains(&data.len())
            || !data.len().is_multiple_of(2)
        {
            return Ok(None);
        }
        let (stamp, body) = data.split_at(32);
        if hasher(bundle, revision, word)
            .update(body)
            .finalize()
            .as_bytes()
            != stamp
        {
            return Ok(None);
        }
        left -= data.len();
    }
    if left != 0 || rows.next()?.is_some() {
        return Ok(None);
    }
    Ok(info)
}

fn report(
    label: &str,
    revision: i64,
    docs: usize,
    terms: usize,
    bytes: usize,
    paths: path_index::Stats,
) -> Value {
    json!({"kind":"prepared","scope":label,"revision":revision,"documents":docs,"terms":terms,"posting_bytes":bytes,"path_pages":paths.pages,"path_bytes":paths.bytes})
}

pub(crate) fn warm(root: &Path, cache: &Path, format: Format, label: &str) -> Result<Value> {
    let (mut db, bundle) = catalog::bundle_requested(root, cache, false, false, format, true)?;
    titles::prepare(&mut db, bundle)?;
    let (prepared_at, paths) = path_index::prepare(&mut db, bundle)?;
    db.execute_batch(SCHEMA)?;
    let tx = db.transaction()?;
    let revision: i64 = tx.query_row(
        "SELECT revision FROM bundles_v2 WHERE id=?",
        [bundle],
        |r| r.get(0),
    )?;
    ensure!(
        prepared_at == revision,
        "index changed during preparation, rerun with --warm"
    );
    if let Some((docs, terms, bytes)) = cached(&tx, bundle, revision)? {
        return Ok(report(label, revision, docs, terms, bytes, paths));
    }
    let snapshot = Snapshot::read(&tx, root, bundle, revision, "")?;
    let docs = snapshot.docs.len();
    let data = compile(&tx, &snapshot)?;
    drop(snapshot);
    tx.commit()?;
    // Never publish an accelerator if a watcher changed the path order.
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    ensure!(
        tx.query_row(
            "SELECT revision FROM bundles_v2 WHERE id=?",
            [bundle],
            |r| r.get::<_, i64>(0)
        )? == revision,
        "index changed during preparation, rerun with --warm"
    );
    tx.execute("DELETE FROM prepared_terms_v1 WHERE bundle=?", [bundle])?;
    let mut bytes = 0;
    {
        let mut put = tx.prepare(
            "INSERT INTO prepared_terms_v1(bundle,term,revision,packed) VALUES(?,?,?,?)",
        )?;
        for (word, payload) in &data {
            put.execute(params![bundle, word, revision, payload])?;
            bytes += payload.len();
        }
    }
    tx.execute(
        "INSERT OR REPLACE INTO prepared_ready_v1 VALUES(?,?,?,?)",
        params![bundle, revision, data.len() as i64, bytes as i64],
    )?;
    tx.commit()?;
    Ok(report(label, revision, docs, data.len(), bytes, paths))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn corrupted_cached_words_are_ignored_even_with_a_matching_checksum() {
        let check = |words: &[u16]| {
            let body = words
                .iter()
                .flat_map(|x| x.to_le_bytes())
                .collect::<Vec<_>>();
            let hash = hasher(3, 4, "term").update(&body).finalize();
            let raw = [hash.as_bytes().as_slice(), &body].concat();
            assert!(decode(&raw, hasher(3, 5, "term"), 80).is_none());
            decode(&raw, hasher(3, 4, "term"), 80).is_some()
        };
        assert!(check(&[2, 34, 42, 11 << 5 | 1]));
        for bad in [
            &[0u16][..],
            &[32],
            &[1, 2],
            &[80 << 5 | 1],
            &[0, 1, 0, 0, 0x7f80],
        ] {
            assert!(!check(bad));
        }
    }
}
