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
        let mut put = tx.prepare("INSERT INTO title_keys_v1(doc,bundle,digest) VALUES (?,?,?)")?;
        let mut rows = scan.query([bundle])?;
        while let Some(row) = rows.next()? {
            put.execute(params![
                row.get::<_, i64>(0)?,
                bundle,
                key(row.get_ref(1)?.as_str()?)
            ])?;
        }
    }
    tx.execute(
        "INSERT OR REPLACE INTO title_revisions_v1 SELECT id,revision FROM bundles_v2 WHERE id=?",
        [bundle],
    )?;
    tx.commit()?;
    Ok(())
}

pub(crate) fn unique(
    selection: postings::Selection<'_>,
    query: &str,
    explain: bool,
) -> Result<Option<String>> {
    let lower = query.to_lowercase();
    let keys = probes(&lower)?;
    let mut sources = vec![];
    for (slot, root) in selection.bundles()? {
        let (mut db, bundle) =
            catalog::bundle_index(&root, selection.cache, true, false, selection.format)?;
        prepare(&mut db, bundle)?;
        sources.push((postings::PREFIXES[slot], bundle));
    }
    let folder = selection.folder();
    let upper = tree::upper(folder);
    let mut db = store::reader(selection.cache)?;
    let tx = db.transaction()?;
    let mut stmt = tx.prepare_cached(
        "SELECT d.path,json_extract(d.meta,'$.title') FROM title_keys_v1 k INDEXED BY title_lookup_v1
        CROSS JOIN docs_v2 d ON d.id=k.doc AND d.bundle=k.bundle
        WHERE k.bundle=?1 AND k.digest=?2 AND d.path>=?3 AND d.path<coalesce(?4,x'')",
    )?;
    let mut found = None;
    let mut count = 0;
    for (prefix, bundle) in sources {
        let revision: i64 = tx.query_row(
            "SELECT revision FROM bundles_v2 WHERE id=?",
            [bundle],
            |r| r.get(0),
        )?;
        ensure!(current(&tx, bundle, revision)?, "stale title index");
        for h in &keys {
            let mut rows = stmt.query(params![bundle, h, folder, upper])?;
            while let Some(r) = rows.next()? {
                count += 1;
                if !contains_phrase(&lower, r.get_ref(1)?.as_str()?) {
                    continue;
                }
                if found.is_some() {
                    if explain {
                        eprintln!("sqlite focus: ambiguous checked={count}");
                    }
                    return Ok(None);
                }
                found = Some(format!("{prefix}:{}", r.get_ref(0)?.as_str()?));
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
