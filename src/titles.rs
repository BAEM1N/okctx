//! Lazy exact-title lookup for --focus. A title can be anywhere in a
//! query, including punctuation or non-ASCII text. Never decide uniqueness
//! from a BM25 top-k, an ASCII SQL collation or a digest alone.
use super::*;
use rusqlite::{Connection, params};
use std::collections::BTreeSet;

pub(crate) fn contains_phrase(query: &str, phrase: &str) -> bool {
    let phrase = phrase.trim().to_lowercase();
    if phrase.is_empty() {
        return false;
    }
    query.match_indices(&phrase).any(|(i, _)| {
        !query[..i].ends_with(char::is_alphanumeric)
            && !query[i + phrase.len()..].starts_with(char::is_alphanumeric)
    })
}

fn hash(s: &str) -> i64 {
    // Fixed-size cache keys. Every hit is checked against the original title.
    i64::from_le_bytes(
        blake3::hash(s.as_bytes()).as_bytes()[..8]
            .try_into()
            .unwrap(),
    )
}
pub(crate) fn key(title: &str) -> i64 {
    hash(&title.trim().to_lowercase())
}

fn probes(lower: &str) -> Result<BTreeSet<i64>> {
    // Pathological input uses the regular exhaustive path. Don't truncate
    // and turn an ambiguous title into a spurious match.
    ensure!(lower.len() <= 512, "long focus query");
    let mut out = BTreeSet::new();
    let mut attempts = 0;
    for (start, ch) in lower.char_indices() {
        if ch.is_whitespace() || lower[..start].ends_with(char::is_alphanumeric) {
            continue;
        }
        for (i, last) in lower[start..].char_indices() {
            let end = start + i + last.len_utf8();
            if last.is_whitespace() || lower[end..].starts_with(char::is_alphanumeric) {
                continue;
            }
            attempts += 1;
            ensure!(attempts <= 192, "many focus phrases");
            out.insert(hash(&lower[start..end]));
        }
    }
    Ok(out)
}

pub(crate) fn current(db: &Connection, bundle: i64, revision: i64) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM title_revisions_v1 WHERE bundle=? AND revision=?)",
        params![bundle, revision],
        |r| r.get(0),
    )?)
}

// Existing catalogs (also those maintained by an older binary) are filled
// once, on demand. No body reads, and no new rows for users of plain BM25.
fn prepare(db: &mut Connection, bundle: i64) -> Result<()> {
    let ready = |db: &Connection| -> Result<bool> {
        Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM bundles_v2 b JOIN title_revisions_v1 r ON r.bundle=b.id AND r.revision=b.revision WHERE b.id=?)",[bundle],|r|r.get(0))?)
    };
    if ready(db)? {
        return Ok(());
    }
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if ready(&tx)? {
        return Ok(());
    }
    tx.execute("DELETE FROM title_keys_v1 WHERE bundle=?", [bundle])?;
    {
        let mut scan=tx.prepare("SELECT id,json_extract(meta,'$.title') FROM docs_v2 WHERE bundle=? AND meta IS NOT NULL")?;
        // One SQL statement per block, without keeping a second copy of all
        // titles. The last partial block uses a single prepared row insert.
        const BLOCK: usize = 128;
        let values = std::iter::repeat_n("(?,?,?)", BLOCK)
            .collect::<Vec<_>>()
            .join(",");
        let mut bulk = tx.prepare(&format!(
            "INSERT INTO title_keys_v1(doc,bundle,digest) VALUES {values}"
        ))?;
        let mut entries = Vec::with_capacity(3 * BLOCK);
        let mut rows = scan.query([bundle])?;
        while let Some(row) = rows.next()? {
            entries.extend([
                row.get::<_, i64>(0)?,
                bundle,
                key(row.get_ref(1)?.as_str()?),
            ]);
            if entries.len() == 3 * BLOCK {
                bulk.execute(rusqlite::params_from_iter(&entries))?;
                entries.clear();
            }
        }
        let mut put = tx.prepare("INSERT INTO title_keys_v1(doc,bundle,digest) VALUES(?,?,?)")?;
        for triple in entries.chunks_exact(3) {
            put.execute(rusqlite::params_from_iter(triple))?;
        }
    }
    tx.execute(
        "INSERT OR REPLACE INTO title_revisions_v1 SELECT id,revision FROM bundles_v2 WHERE id=?",
        [bundle],
    )?;
    tx.commit()?;
    Ok(())
}

// Check a small path range before enumerating a common title across the
// whole repository. LIMIT makes this a bounded probe of the covering index.
fn small(db: &Connection, bundle: i64, folder: &str) -> Result<bool> {
    let Some(upper) = tree::upper(folder) else {
        return Ok(false);
    };
    let large: bool = db
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM docs_v2 INDEXED BY docs_path_lengths
         WHERE bundle=? AND meta IS NOT NULL AND path>=? AND path<? LIMIT 1 OFFSET 64)",
        )?
        .query_row(params![bundle, folder, upper], |row| row.get(0))?;
    Ok(!large)
}

pub(crate) fn unique(
    selection: postings::Selection<'_>,
    query: &str,
    explain: bool,
) -> Result<Option<String>> {
    let lower = query.to_lowercase();
    let keys = probes(&lower)?;
    let roots = selection.bundles()?;
    let lookup = || lookup(selection, &roots, &lower, &keys, explain, false);
    // The common path needs neither the schema setup nor a write connection.
    // End the first read transaction before reconciling or filling any cache.
    if let Ok(found) = lookup() {
        return Ok(found);
    }
    reconcile(selection, &roots, true)?;
    lookup()
}
fn reconcile(
    selection: postings::Selection<'_>,
    roots: &[(usize, PathBuf)],
    cached: bool,
) -> Result<()> {
    for (_, root) in roots {
        let (mut db, bundle) =
            catalog::bundle_index(root, selection.cache, cached, false, selection.format)?;
        if !small(&db, bundle, selection.folder())? {
            prepare(&mut db, bundle)?;
        }
    }
    Ok(())
}

pub(crate) fn warm(selection: postings::Selection<'_>) -> Result<()> {
    reconcile(selection, &selection.bundles()?, false)
}

// Hooks may use the last prepared catalog but never initiate a scan or
// database write. Their candidate is checked against the live file.
pub(crate) fn existing(selection: postings::Selection<'_>, query: &str) -> Result<Option<String>> {
    let lower = query.to_lowercase();
    lookup(
        selection,
        &selection.bundles()?,
        &lower,
        &probes(&lower)?,
        false,
        true,
    )
}
fn lookup(
    selection: postings::Selection<'_>,
    roots: &[(usize, PathBuf)],
    lower: &str,
    keys: &BTreeSet<i64>,
    explain: bool,
    existing_only: bool,
) -> Result<Option<String>> {
    let folder = selection.folder();
    let upper = tree::upper(folder);
    let mut db = store::reader(selection.cache)?;
    let tx = db.transaction()?;
    let mut state=tx.prepare_cached(
        "SELECT id,revision FROM bundles_v2 WHERE root=? AND (unixepoch()-checked BETWEEN 0 AND 59 OR ?)"
    )?;
    let mut found = None;
    let mut count = 0;
    for (slot, root) in roots {
        let (bundle, revision): (i64, i64) = state.query_row(
            params![
                selection.format.key(root).as_ref(),
                existing_only || store::validated(root)
            ],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if !existing_only {
            store::remember(root);
        }
        let prefix = postings::PREFIXES[*slot];
        let mut consider = |r: &rusqlite::Row<'_>, scan: bool| -> Result<bool> {
            let title = r.get_ref(1)?.as_str()?;
            if scan && !keys.contains(&key(title)) {
                return Ok(false);
            }
            count += 1;
            if !contains_phrase(lower, title) {
                return Ok(false);
            }
            if found.is_some() {
                if explain {
                    eprintln!("sqlite focus: ambiguous checked={count}");
                }
                return Ok(true);
            }
            found = Some(format!("{prefix}:{}", r.get_ref(0)?.as_str()?));
            Ok(false)
        };
        if small(&tx, bundle, folder)? {
            if explain {
                eprintln!("sqlite focus: bounded folder");
            }
            let mut stmt = tx.prepare_cached(
                "SELECT path,json_extract(meta,'$.title') FROM docs_v2
                 WHERE bundle=? AND meta IS NOT NULL AND path>=? AND path<?",
            )?;
            let mut rows = stmt.query(params![bundle, folder, upper])?;
            while let Some(r) = rows.next()? {
                if consider(r, true)? {
                    return Ok(None);
                }
            }
        } else {
            ensure!(current(&tx, bundle, revision)?, "stale title index");
            let mut stmt=tx.prepare_cached(
                "SELECT d.path,json_extract(d.meta,'$.title') FROM title_keys_v1 k INDEXED BY title_lookup_v1
                 CROSS JOIN docs_v2 d ON d.id=k.doc AND d.bundle=k.bundle
                 WHERE k.bundle=?1 AND k.digest=?2 AND d.path>=?3 AND d.path<coalesce(?4,x'')"
            )?;
            for h in keys {
                let mut rows = stmt.query(params![bundle, h, folder, upper])?;
                while let Some(r) = rows.next()? {
                    if consider(r, false)? {
                        return Ok(None);
                    }
                }
            }
        }
    }
    if explain {
        eprintln!("sqlite focus: probes={} checked={count}", keys.len());
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_titles_are_never_lost_to_candidate_generation() {
        for text in [
            "(C++) / 배포: 재시도",
            "Αθήνα Αθήνα",
            "!!! 中文",
            "über X-1 🧭",
            "A_a",
            "가 한글",
        ] {
            let q = text.to_lowercase();
            let probes = probes(&q).unwrap();
            for (start, _) in text.char_indices() {
                for (i, c) in text[start..].char_indices() {
                    let title = &text[start..start + i + c.len_utf8()];
                    if contains_phrase(&q, title) {
                        assert!(probes.contains(&key(title)), "{text} / {title}");
                    }
                }
            }
        }
        assert!(probes(&"!".repeat(100)).is_err());
        assert!(probes(&"x".repeat(513)).is_err());
    }
}
