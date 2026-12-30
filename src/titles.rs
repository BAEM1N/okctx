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
        "SELECT EXISTS(SELECT 1 FROM title_revisions_v2 WHERE bundle=? AND revision=?)",
        params![bundle, revision],
        |r| r.get(0),
    )?)
}

// Cache compact 16-byte (digest, document) pairs in small hash partitions.
// A cold fill writes a few sequential pages rather than two B-trees per
// document. A watcher edit only rewrites the affected partitions.
const PARTS: i64 = 1024;
const PAIR: usize = 16;
const BUFFER: usize = 2 * 1024 * 1024;

struct Pages<'a> {
    tx: &'a Connection,
    bundle: i64,
    pages: BTreeMap<i64, Vec<u8>>,
    buffered: usize,
    append: bool,
}
impl<'a> Pages<'a> {
    fn new(tx: &'a Connection, bundle: i64, append: bool) -> Self {
        Self {
            tx,
            bundle,
            pages: BTreeMap::new(),
            buffered: 0,
            append,
        }
    }
    fn page(&mut self, digest: i64) -> Result<&mut Vec<u8>> {
        use rusqlite::OptionalExtension;
        use std::collections::btree_map::Entry;
        let part = digest & (PARTS - 1);
        if self.buffered >= BUFFER && (self.append || !self.pages.contains_key(&part)) {
            self.flush()?;
        }
        Ok(match self.pages.entry(part) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(v) => {
                let bytes: Vec<u8> = if self.append {
                    Vec::new()
                } else {
                    self.tx
                        .prepare_cached(
                            "SELECT data FROM title_pages_v2 WHERE bundle=? AND part=?",
                        )?
                        .query_row(params![self.bundle, part], |r| r.get(0))
                        .optional()?
                        .unwrap_or_default()
                };
                ensure!(bytes.len() % PAIR == 0, "invalid title partition");
                self.buffered += bytes.len();
                v.insert(bytes)
            }
        })
    }
    fn add(&mut self, doc: i64, digest: i64) -> Result<()> {
        let page = self.page(digest)?;
        page.extend_from_slice(&digest.to_le_bytes());
        page.extend_from_slice(&doc.to_le_bytes());
        self.buffered += PAIR;
        Ok(())
    }
    fn flush(&mut self) -> Result<()> {
        let mut put = self.tx.prepare_cached(if self.append {
            "INSERT INTO title_pages_v2(bundle,part,data) VALUES(?,?,?) ON CONFLICT(bundle,part)
             DO UPDATE SET data=CAST(data||excluded.data AS BLOB)"
        } else {
            "INSERT OR REPLACE INTO title_pages_v2(bundle,part,data) VALUES(?,?,?)"
        })?;
        for (part, data) in std::mem::take(&mut self.pages) {
            put.execute(params![self.bundle, part, data])?;
        }
        self.buffered = 0;
        Ok(())
    }
}

fn refill(tx: &Connection, bundle: i64) -> Result<()> {
    tx.execute("DELETE FROM title_pages_v2 WHERE bundle=?", [bundle])?;
    let mut scan = tx.prepare(
        "SELECT id,json_extract(meta,'$.title') FROM docs_v2 WHERE bundle=? AND meta IS NOT NULL",
    )?;
    let mut rows = scan.query([bundle])?;
    let mut pages = Pages::new(tx, bundle, true);
    while let Some(row) = rows.next()? {
        pages.add(row.get(0)?, key(row.get_ref(1)?.as_str()?))?;
    }
    pages.flush()
}

pub(crate) struct Update<'a> {
    pages: Pages<'a>,
    empty: bool,
    rebuild: bool,
}
impl<'a> Update<'a> {
    pub(crate) fn begin(
        tx: &'a Connection,
        bundle: i64,
        revision: i64,
        edits: usize,
    ) -> Result<Option<Self>> {
        if edits == 0 || !current(tx, bundle, revision)? {
            return Ok(None);
        }
        Ok(Some(Self {
            pages: Pages::new(tx, bundle, revision == 0),
            empty: revision == 0,
            rebuild: revision != 0 && edits > 1024,
        }))
    }
    pub(crate) fn remove(&mut self, path: &str) -> Result<()> {
        use rusqlite::OptionalExtension;
        if self.empty || self.rebuild {
            return Ok(());
        }
        let Some((doc,title))=self.pages.tx.prepare_cached("SELECT id,json_extract(meta,'$.title') FROM docs_v2 WHERE bundle=? AND path=? AND meta IS NOT NULL")?
            .query_row(params![self.pages.bundle,path],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).optional()? else{return Ok(());};
        let page = self.pages.page(key(&title))?;
        if let Some(i) = page
            .chunks_exact(PAIR)
            .position(|s| s[8..] == doc.to_le_bytes())
        {
            let last = page.len() - PAIR;
            page.copy_within(last.., i * PAIR);
            page.truncate(last);
        } else {
            // A damaged optional accelerator must not stop an ordinary edit.
            self.rebuild = true;
        }
        Ok(())
    }
    pub(crate) fn insert(&mut self, doc: i64, digest: i64) -> Result<()> {
        if !self.rebuild {
            self.pages.add(doc, digest)?;
        }
        Ok(())
    }
    pub(crate) fn finish(mut self) -> Result<()> {
        let (tx, bundle) = (self.pages.tx, self.pages.bundle);
        if self.rebuild {
            drop(self.pages);
            refill(tx, bundle)?;
        } else {
            self.pages.flush()?;
        }
        tx.execute(
            "UPDATE title_revisions_v2 SET revision=revision+1 WHERE bundle=?",
            [bundle],
        )?;
        Ok(())
    }
}

// Existing catalogs are filled only on demand. A cache written by an
// older binary has no current marker and is rebuilt from metadata.
pub(crate) fn prepare(db: &mut Connection, bundle: i64) -> Result<()> {
    let ready = |db: &Connection| -> Result<bool> {
        Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM bundles_v2 b JOIN title_revisions_v2 r ON r.bundle=b.id AND r.revision=b.revision WHERE b.id=?)",[bundle],|r|r.get(0))?)
    };
    if ready(db)? {
        return Ok(());
    }
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if ready(&tx)? {
        return Ok(());
    }
    refill(&tx, bundle)?;
    tx.execute(
        "INSERT OR REPLACE INTO title_revisions_v2 SELECT id,revision FROM bundles_v2 WHERE id=?",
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
        let (mut db, bundle) = catalog::bundle_requested(
            root,
            selection.cache,
            cached,
            false,
            selection.format,
            selection.folder().is_empty(),
        )?;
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
            let mut page =
                tx.prepare_cached("SELECT data FROM title_pages_v2 WHERE bundle=? AND part=?")?;
            let mut document=tx.prepare_cached(
                "SELECT path,json_extract(meta,'$.title') FROM docs_v2
                 WHERE id=?1 AND bundle=?2 AND path>=?3 AND path<coalesce(?4,x'') AND meta IS NOT NULL"
            )?;
            for &h in keys {
                let mut rows = page.query(params![bundle, h & (PARTS - 1)])?;
                let Some(row) = rows.next()? else {
                    continue;
                };
                let data = row.get_ref(0)?.as_blob()?;
                ensure!(data.len() % PAIR == 0, "invalid title partition");
                for pair in data.chunks_exact(PAIR) {
                    if pair[..8] != h.to_le_bytes() {
                        continue;
                    }
                    let doc = i64::from_le_bytes(pair[8..].try_into()?);
                    let mut selected = document.query(params![doc, bundle, folder, upper])?;
                    if let Some(r) = selected.next()?
                        && consider(r, false)?
                    {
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
    fn appends_are_binary_and_keep_the_pair_boundaries() -> Result<()> {
        let db = Connection::open_in_memory()?;
        db.execute_batch("CREATE TABLE title_pages_v2(bundle INTEGER,part INTEGER,data BLOB,PRIMARY KEY(bundle,part)) WITHOUT ROWID;")?;
        let mut pages = Pages::new(&db, 7, true);
        for id in 0..=BUFFER / PAIR {
            pages.add(id as i64, 0)?;
        }
        pages.flush()?;
        let packed: Vec<u8> = db.query_row(
            "SELECT data FROM title_pages_v2 WHERE bundle=7 AND part=0",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(packed.len(), BUFFER + PAIR);
        for (idx, pair) in packed.chunks_exact(PAIR).enumerate() {
            assert_eq!(pair[8..], (idx as i64).to_le_bytes());
        }
        Ok(())
    }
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
