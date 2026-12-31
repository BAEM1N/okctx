//! Markdown is authoritative. Validate files outside the write transaction,
//! then apply the delta only if the scanned revision is still current.
use super::*;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use walkdir::WalkDir;

#[derive(Clone, Copy)]
pub struct Record {
    pub scope: [u8; 32],
    pub bundle: i64,
    pub revision: i64,
    pub doc: i64,
    pub len: usize,
}

struct Change {
    path: String,
    modified: i64,
    size: i64,
    meta: Option<Meta>,
}

/// Connection settings for filling an empty cache. Every posting refers to a
/// document inserted in the same transaction, so per-row foreign key lookups add
/// only cost. SQLite ignores this pragma inside a transaction.
struct BulkSettings<'a>(&'a Connection);

impl<'a> BulkSettings<'a> {
    fn new(db: &'a Connection) -> Result<Self> {
        let threads = std::thread::available_parallelism().map_or(0, |n| n.get().min(4) - 1);
        let guard = Self(db);
        db.execute_batch(&format!(
            "PRAGMA foreign_keys=OFF; PRAGMA cache_size=-16384; PRAGMA threads={threads};"
        ))?;
        Ok(guard)
    }
}

impl Drop for BulkSettings<'_> {
    fn drop(&mut self) {
        let _ = self
            .0
            .execute_batch("PRAGMA foreign_keys=ON; PRAGMA cache_size=-2000; PRAGMA threads=0;");
    }
}

/// A changed document with its row and term frequencies ready to insert.
struct Prepared {
    path: String,
    modified: i64,
    size: i64,
    meta: Option<String>,
    len: usize,
    digest: Option<i64>,
    terms: Vec<(String, f32)>,
}

fn prepare_one(change: Change, titled: bool) -> Result<Prepared> {
    let mut out = Prepared {
        path: change.path,
        modified: change.modified,
        size: change.size,
        meta: None,
        len: 0,
        digest: None,
        terms: Vec::new(),
    };
    if let Some(meta) = change.meta {
        out.meta = Some(serde_json::to_string(&meta)?);
        out.digest = titled.then(|| titles::key(&meta.title));
        let hit = Hit {
            cosine: None,
            id: format!("project:{}", out.path),
            meta,
            record: None,
        };
        let mut tf = HashMap::new();
        out.len = rank::visit(&hit, |word, w| *tf.entry(word).or_insert(0f32) += w);
        out.terms = tf.into_iter().collect();
    }
    Ok(out)
}

/// Tokenize off the writer thread and hand documents to `sink` in input order.
/// Each worker owns every nth batch, and bounded channels cap prepared rows.
fn prepare(
    changes: Vec<Change>,
    titled: bool,
    mut sink: impl FnMut(Prepared) -> Result<()>,
) -> Result<()> {
    const BATCH: usize = 256;
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(5)) - 1;
    if workers == 0 || changes.len() < BATCH * 4 {
        return changes
            .into_iter()
            .try_for_each(|c| sink(prepare_one(c, titled)?));
    }
    let mut queues: Vec<Vec<Vec<Change>>> = (0..workers).map(|_| Vec::new()).collect();
    let mut changes = changes.into_iter();
    let mut batches = 0;
    loop {
        let batch: Vec<_> = changes.by_ref().take(BATCH).collect();
        if batch.is_empty() {
            break;
        }
        queues[batches % workers].push(batch);
        batches += 1;
    }
    std::thread::scope(|s| {
        // Dropping the receivers on an early error releases blocked workers.
        let ready: Vec<_> = queues
            .into_iter()
            .map(|queue| {
                let (send, receive) = std::sync::mpsc::sync_channel(2);
                s.spawn(move || {
                    for batch in queue {
                        let rows: Result<Vec<_>> =
                            batch.into_iter().map(|c| prepare_one(c, titled)).collect();
                        if send.send(rows).is_err() {
                            return;
                        }
                    }
                });
                receive
            })
            .collect();
        for i in 0..batches {
            let rows = ready[i % workers]
                .recv()
                .context("index worker stopped")??;
            rows.into_iter().try_for_each(&mut sink)?;
        }
        Ok(())
    })
}

pub(crate) fn entries(
    root: &Path,
    format: Format,
) -> impl Iterator<Item = walkdir::Result<walkdir::DirEntry>> {
    WalkDir::new(root).into_iter().filter_entry(move |e| {
        e.depth() == 0
            || (!e.file_name().to_string_lossy().starts_with('.')
                && !format.generated(e.file_name()))
    })
}

pub(crate) fn agent_instructions(name: &str) -> bool {
    ["AGENT.md", "AGENTS.md", "CLAUDE.md", "GEMINI.md"]
        .iter()
        .any(|s| name.eq_ignore_ascii_case(s))
}

// The hook is generated before an agent starts. Stop at the first
// reference, without reading content, building a cache or loading a model.
pub(crate) fn has_markdown_reference(root: &Path) -> Result<bool> {
    for item in entries(root, Format::Markdown) {
        let e = item?;
        if !e.file_type().is_file() || !Format::Markdown.eligible(e.path()) {
            continue;
        }
        let name = e.file_name().to_string_lossy();
        if agent_instructions(&name) {
            continue;
        }
        let key = e
            .path()
            .strip_prefix(root)?
            .to_str()
            .context("non-UTF8 path")?;
        if key.contains(':') || cfg!(unix) && key.contains('\\') {
            continue;
        }
        if e.metadata()?.len() > 0 && e.path().canonicalize()?.starts_with(root) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A small optional directory snapshot for the hook. No Markdown bodies,
/// titles, shell fragments, cache files or model calls are needed here.
/// Only retain the lexically first IDs that could fit. Directories come first.
pub(crate) fn hook_map(root: &Path, budget: usize) -> Result<Option<String>> {
    use std::collections::BTreeSet;
    // Even the smallest quoted ID with comma costs at least 12 bytes.
    let keep = budget / 12 + 1;
    let mut names: BTreeSet<(bool, String)> = BTreeSet::new();
    for item in fs::read_dir(root)? {
        let entry = item?;
        let name = entry.file_name();
        let Some(text) = name.to_str() else { continue };
        if text.len() > 96
            || text.starts_with(['.', '-'])
            || text.contains("..")
            || !text
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-'))
        {
            continue;
        }
        let ty = entry.file_type()?;
        if ty.is_symlink() || !(ty.is_dir() || ty.is_file()) {
            continue;
        }
        let path = entry.path();
        if ty.is_dir() {
            if Format::Markdown.generated(&name) {
                continue;
            }
        } else if !Format::Markdown.eligible(&path) || agent_instructions(text) {
            continue;
        }
        let id = format!("project:{text}{}", if ty.is_dir() { "/" } else { "" });
        // Reserve two brackets and two quotes. Paths need no JSON escapes.
        if id.len() + 4 > budget {
            continue;
        }
        let row = (ty.is_file(), id);
        if names.len() == keep && names.last().is_some_and(|last| last <= &row) {
            continue;
        }
        let resolved = path.canonicalize()?;
        if !resolved.starts_with(root) {
            continue;
        }
        if ty.is_dir() {
            if !has_markdown_reference(&resolved)? {
                continue;
            }
        } else if entry.metadata()?.len() == 0 {
            continue;
        }
        names.insert(row);
        if names.len() > keep {
            names.pop_last();
        }
    }
    let mut ids = Vec::new();
    let mut used = 2;
    for (_, id) in names {
        let extra = id.len() + 2 + usize::from(!ids.is_empty());
        if used + extra > budget {
            break;
        }
        used += extra;
        ids.push(id);
    }
    if ids.is_empty() {
        return Ok(None);
    }
    let out = serde_json::to_string(&ids)?;
    debug_assert_eq!(out.len(), used);
    Ok(Some(out))
}

// Use the same key validation on a full scan, a watcher event and a
// direct read. Only Windows uses backslash as a directory separator.
fn relative_key(path: &Path, format: Format) -> Result<Option<String>> {
    let key = path.to_str().context("non-UTF8 path")?;
    #[cfg(windows)]
    let key = &key.replace('\\', "/");
    Ok(format.valid_key(key).then(|| key.to_owned()))
}

fn scan(
    root: &Path,
    old: &mut HashMap<String, (i64, i64)>,
    refresh: bool,
    format: Format,
) -> Result<Vec<Change>> {
    let mut stale = Vec::new();
    for entry in entries(root, format) {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type().is_file() || !format.eligible(path) {
            continue;
        }
        let Some(key) = relative_key(path.strip_prefix(root)?, format)? else {
            continue;
        };
        let m = entry.metadata()?;
        let modified = m
            .modified()?
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|t| t.as_nanos() as i64)
            .unwrap_or(i64::MIN);
        let size = i64::try_from(m.len())?;
        let previous = old.remove(&key);
        if !refresh && modified != i64::MIN && previous == Some((modified, size)) {
            continue;
        }
        stale.push((path.to_owned(), key, modified, size));
    }
    // Opening a file can wait on a cold disk or an antivirus scan. Overlap those
    // waits, then merge in walk order so results and errors match a serial scan.
    let cap = if cfg!(windows) { 8 } else { 4 };
    let workers = if stale.len() < 64 {
        1
    } else {
        std::thread::available_parallelism().map_or(1, |n| n.get().min(cap))
    };
    let mut changed = Vec::with_capacity(stale.len());
    for batch in stale.chunks(workers * 64) {
        let read = |(path, key, modified, size): &(PathBuf, String, i64, i64)| {
            if !path.canonicalize()?.starts_with(root) {
                return Ok(None);
            }
            read_document(path, key.clone(), *modified, *size, format).map(Some)
        };
        let next = AtomicUsize::new(0);
        let mut done = std::thread::scope(|s| {
            let work = || {
                let mut out = Vec::new();
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = batch.get(i) else {
                        return out;
                    };
                    out.push((i, read(item)));
                }
            };
            let others = (1..workers).map(|_| s.spawn(work)).collect::<Vec<_>>();
            let mut all = work();
            for handle in others {
                all.extend(handle.join().expect("index reader panicked"));
            }
            all
        });
        done.sort_unstable_by_key(|r: &(usize, Result<_>)| r.0);
        for (i, result) in done {
            match result? {
                Some((change, valid)) => changed.push(report_yaml(change, valid)),
                None => {
                    old.insert(batch[i].1.clone(), (0, 0));
                }
            }
        }
    }
    Ok(changed)
}

fn report_yaml(change: Change, valid: bool) -> Change {
    if !valid {
        eprintln!("invalid YAML: {}", change.path);
    }
    change
}

fn read_document(
    path: &Path,
    key: String,
    modified: i64,
    size: i64,
    format: Format,
) -> Result<(Change, bool)> {
    let raw = fs::read_to_string(path).with_context(|| key.clone())?;
    let (meta, valid) = match format.parse(&raw, &key) {
        Ok(doc) => (doc.map(|d| d.0), true),
        Err(_) => (None, false),
    };
    let change = Change {
        path: key,
        modified,
        size,
        meta,
    };
    Ok((change, valid))
}

fn read_change(
    path: &Path,
    key: String,
    modified: i64,
    size: i64,
    format: Format,
) -> Result<Change> {
    let (change, valid) = read_document(path, key, modified, size, format)?;
    Ok(report_yaml(change, valid))
}

// Events force a re-read even when a tool preserved mtime and file size.
// Partial updates never postpone the normal full reconciliation deadline.
pub(crate) fn delta(
    root: &Path,
    cache: &Path,
    paths: &std::collections::BTreeSet<PathBuf>,
    format: Format,
) -> Result<usize> {
    let mut db = store::open(cache)?;
    let (bundle, revision): (i64, i64) = db.query_row(
        "SELECT id,revision FROM bundles_v2 WHERE root=?",
        [format.key(root).as_ref()],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let mut changes = Vec::new();
    let mut deleted = Vec::new();
    for path in paths {
        let relative = path.strip_prefix(root)?;
        let visible = relative.components().all(|c| {
            matches!(c,std::path::Component::Normal(n) if !n.to_string_lossy().starts_with('.'))
        });
        if !format.eligible(relative) || !visible {
            continue;
        }
        let Some(key) = relative_key(relative, format)? else {
            continue;
        };
        let mut current = root.to_owned();
        let mut valid = true;
        for component in relative.components() {
            current.push(component);
            match current.symlink_metadata() {
                Ok(m) if grep::is_link(&m) => {
                    valid = false;
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    valid = false;
                    break;
                }
                Err(e) => return Err(e.into()),
                Ok(m) if current == *path && !m.is_file() => {
                    valid = false;
                    break;
                }
                _ => {}
            }
        }
        if !valid {
            deleted.push(key);
            continue;
        }
        if !path.canonicalize()?.starts_with(root) {
            deleted.push(key);
            continue;
        }
        let m = path.metadata()?;
        let modified = m
            .modified()?
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|t| t.as_nanos() as i64)
            .unwrap_or(i64::MIN);
        changes.push(read_change(
            path,
            key,
            modified,
            i64::try_from(m.len())?,
            format,
        )?);
    }
    let n = changes.len() + deleted.len();
    if n > 0 {
        apply(&mut db, bundle, revision, changes, deleted, false)?;
    }
    Ok(n)
}

fn update(
    db: &mut Connection,
    root: &Path,
    bundle: i64,
    revision: i64,
    refresh: bool,
    format: Format,
) -> Result<()> {
    let mut old: HashMap<_, _> = db
        .prepare("SELECT path,mtime,size FROM docs_v2 WHERE bundle=?")?
        .query_map([bundle], |r| {
            Ok((
                r.get::<_, String>(0)?,
                (r.get::<_, i64>(1)?, r.get::<_, i64>(2)?),
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let changes = scan(root, &mut old, refresh, format)?;
    apply(
        db,
        bundle,
        revision,
        changes,
        old.into_keys().collect(),
        true,
    )
}
fn apply(
    db: &mut Connection,
    bundle: i64,
    revision: i64,
    changes: Vec<Change>,
    deleted: Vec<String>,
    full: bool,
) -> Result<()> {
    // On a new cache, stream postings into a sequential staging table.
    // Build each B-tree in key order. Updates never drop an existing index.
    let db: &Connection = db;
    let begin =
        || rusqlite::Transaction::new_unchecked(db, rusqlite::TransactionBehavior::Immediate);
    let vacant = |db: &Connection| {
        db.query_row("SELECT NOT EXISTS(SELECT 1 FROM docs_v2)", [], |r| {
            r.get::<_, bool>(0)
        })
    };
    let mut bulk = full && changes.len() >= 8192 && deleted.is_empty() && vacant(db)?;
    // Declared before the transaction so that it is dropped after it ends.
    let mut settings = if bulk {
        Some(BulkSettings::new(db)?)
    } else {
        None
    };
    let mut tx = begin()?;
    if bulk && !vacant(&tx)? {
        // Another process filled the cache first. Updates rely on cascades.
        drop(tx);
        settings.take();
        bulk = false;
        tx = begin()?;
    }
    let dirty = !changes.is_empty() || !deleted.is_empty();
    let paths = path_index::Changes::begin(
        &tx,
        bundle,
        revision,
        changes.len() + deleted.len(),
        changes
            .iter()
            .map(|c| (c.path.as_str(), c.meta.is_some()))
            .chain(deleted.iter().map(|p| (p.as_str(), false))),
    )?;
    ensure!(tx.execute("UPDATE bundles_v2 SET checked=CASE WHEN ? THEN unixepoch() ELSE checked END, revision=revision+? WHERE id=? AND revision=?",params![full,dirty,bundle,revision])?==1,"concurrent index change");
    if bulk {
        tx.execute_batch(
            "DROP INDEX IF EXISTS terms_by_doc;
          CREATE TEMP TABLE new_terms(term TEXT NOT NULL,doc INTEGER NOT NULL,tf REAL NOT NULL);",
        )?;
    }
    {
        let mut titles =
            titles::Update::begin(&tx, bundle, revision, changes.len() + deleted.len())?;
        let mut del = tx.prepare("DELETE FROM docs_v2 WHERE bundle=? AND path=?")?;
        let mut put =
            tx.prepare("INSERT INTO docs_v2(bundle,path,mtime,size,meta,len) VALUES(?,?,?,?,?,?)")?;
        let mut term = tx.prepare(if bulk {
            "INSERT INTO temp.new_terms(term,doc,tf) VALUES(?2,?3,?4)"
        } else {
            "INSERT INTO terms_v2(bundle,term,doc,tf) VALUES(?,?,?,?)"
        })?;
        for path in deleted {
            if let Some(t) = &mut titles {
                t.remove(&path)?;
            }
            del.execute(params![bundle, path])?;
        }
        let titled = titles.is_some();
        prepare(changes, titled, |change| {
            if !bulk {
                if let Some(t) = &mut titles {
                    t.remove(&change.path)?;
                }
                del.execute(params![bundle, change.path])?;
            }
            let id = put.insert(params![
                bundle,
                change.path,
                change.modified,
                change.size,
                change.meta,
                change.len as i64
            ])?;
            if let (Some(index), Some(digest)) = (&mut titles, change.digest) {
                index.insert(id, digest)?;
            }
            for (word, f) in change.terms {
                term.execute(params![bundle, word, id, f])?;
            }
            Ok(())
        })?;
        if let Some(index) = titles {
            index.finish()?;
        }
    }
    if bulk {
        tx.execute("INSERT INTO terms_v2(bundle,term,doc,tf) SELECT ?1,term,doc,tf FROM temp.new_terms ORDER BY term,doc", [bundle])?;
        tx.execute_batch("DROP TABLE temp.new_terms; CREATE INDEX terms_by_doc ON terms_v2(doc);")?;
    }
    // Keep corpus statistics in the same revision as the postings. Older
    // databases acquire statistics on their next normal catalog check.
    let rev = revision + i64::from(dirty);
    if dirty
        || !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM lengths_v1 WHERE bundle=? AND revision=?)",
            params![bundle, rev],
            |r| r.get::<_, bool>(0),
        )?
    {
        // Twelve bytes per document in stable path order. A compact snapshot
        // avoids joining each frequent term to full metadata at query time.
        let mut select=tx.prepare("SELECT id,len FROM docs_v2 INDEXED BY docs_path_lengths WHERE bundle=? AND meta IS NOT NULL ORDER BY path")?;
        let mut rows = select.query([bundle])?;
        let mut packed = Vec::new();
        while let Some(row) = rows.next()? {
            packed.extend_from_slice(&row.get::<_, i64>(0)?.to_le_bytes());
            packed.extend_from_slice(&row.get::<_, u32>(1)?.to_le_bytes());
        }
        tx.execute(
            "INSERT OR REPLACE INTO lengths_v1 VALUES(?,?,?)",
            params![bundle, rev, packed],
        )?;
    }
    if let Some(update) = paths {
        update.finish(&tx, bundle, rev)?;
    }
    tx.commit()?;
    Ok(())
}

pub(crate) fn bundle_index(
    root: &Path,
    cache: &Path,
    cached: bool,
    refresh: bool,
    format: Format,
) -> Result<(store::Database, i64)> {
    bundle_requested(root, cache, cached, refresh, format, false)
}
pub(crate) fn bundle_requested(
    root: &Path,
    cache: &Path,
    cached: bool,
    refresh: bool,
    format: Format,
    titles: bool,
) -> Result<(store::Database, i64)> {
    let mut db = store::open(cache)?;
    let key_bytes = format.key(root);
    let key = key_bytes.as_ref();
    let state = |db: &Connection| {
        db.query_row(
            "SELECT id,revision,unixepoch()-checked FROM bundles_v2 WHERE root=?",
            [key],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            },
        )
        .optional()
    };
    let (bundle, revision, age) = if let Some(row) = state(&db)? {
        row
    } else {
        db.execute("INSERT OR IGNORE INTO bundles_v2(root) VALUES(?)", [key])?;
        state(&db)?.context("missing bundle")?
    };
    // An empty bundle can build the optional title index as metadata is
    // parsed for the first time, without a second full table scan.
    if titles && revision == 0 {
        db.execute("INSERT OR IGNORE INTO title_revisions_v2(bundle,revision) SELECT id,revision FROM bundles_v2
            WHERE id=?1 AND revision=0 AND NOT EXISTS(SELECT 1 FROM docs_v2 WHERE bundle=?1)",[bundle])?;
    }
    if refresh || !cached || (!(0..60).contains(&age) && !store::validated(root)) {
        update(&mut db, root, bundle, revision, refresh, format)?;
    }
    store::remember(root);
    Ok((db, bundle))
}

fn load(
    root: &Path,
    cache: &Path,
    cached: bool,
    refresh: bool,
    prefix: &str,
    branch: &str,
    format: Format,
) -> Result<Vec<Hit>> {
    let (db, bundle) = bundle_index(root, cache, cached, refresh, format)?;
    let key_bytes = format.key(root);
    let key = key_bytes.as_ref();
    load_rows(&db, bundle, key, prefix, branch)
}

fn load_rows(
    db: &Connection,
    bundle: i64,
    key: &[u8],
    prefix: &str,
    branch: &str,
) -> Result<Vec<Hit>> {
    let mut stmt=db.prepare("SELECT d.id,d.path,d.meta,d.len,b.revision FROM docs_v2 d JOIN bundles_v2 b ON d.bundle=b.id
        WHERE d.bundle=?1 AND d.meta IS NOT NULL AND d.path>=?2 AND d.path<coalesce(?3,x'')
        AND substr(d.path,1,length(?2))=?2 ORDER BY d.path")?;
    let mut rows = stmt.query(params![bundle, branch, tree::upper(branch)])?;
    let scope = *blake3::Hasher::new()
        .update(key)
        .update(&[0])
        .update(branch.as_bytes())
        .finalize()
        .as_bytes();
    let mut hits = Vec::new();
    while let Some(r) = rows.next()? {
        hits.push(Hit {
            cosine: None,
            id: format!("{prefix}:{}", r.get::<_, String>(1)?),
            meta: serde_json::from_slice(r.get_ref(2)?.as_bytes()?)?,
            record: Some(Record {
                scope,
                bundle,
                revision: r.get(4)?,
                doc: r.get(0)?,
                len: usize::try_from(r.get::<_, i64>(3)?)?,
            }),
        });
    }
    Ok(hits)
}

// Unranked lexical misses can request a bounded local scan. The probe and
// read share a snapshot, so a concurrent import cannot defeat the limit.
// Never deserialize a large bundle merely to decide whether to use a model.
pub(crate) fn small_markdown(
    root: &Path,
    cache: &Path,
    branch: &str,
    cap: u16,
) -> Result<Option<Vec<Hit>>> {
    ensure!(
        cap > 0 && (branch.is_empty() || branch.ends_with('/')),
        "invalid fallback scope"
    );
    let format = Format::Markdown;
    let (mut db, bundle) = bundle_index(root, cache, true, false, format)?;
    let tx = db.transaction()?;
    let over:bool=tx.query_row(
      "SELECT EXISTS(SELECT 1 FROM docs_v2 INDEXED BY docs_path_lengths
       WHERE bundle=?1 AND meta IS NOT NULL AND path>=?2 AND path<coalesce(?3,x'') LIMIT 1 OFFSET ?4)",
      params![bundle,branch,tree::upper(branch),cap],|r|r.get(0))?;
    if over {
        return Ok(None);
    }
    let hits = load_rows(&tx, bundle, &format.key(root), "project", branch)?;
    ensure!(hits.len() <= usize::from(cap), "fallback limit exceeded");
    tx.commit()?;
    Ok(Some(hits))
}

pub fn collect(
    root: &Path,
    cache: &Path,
    cached: bool,
    refresh: bool,
    prefix: &str,
    branch: &str,
) -> Result<Vec<Hit>> {
    collect_as(root, cache, cached, refresh, prefix, branch, Format::Okf)
}
pub(crate) fn collect_as(
    root: &Path,
    cache: &Path,
    cached: bool,
    refresh: bool,
    prefix: &str,
    branch: &str,
    format: Format,
) -> Result<Vec<Hit>> {
    let root = root.canonicalize()?;
    match load(&root, cache, cached, refresh, prefix, branch, format) {
        Ok(hits) => Ok(hits),
        Err(e) => {
            eprintln!("catalog unavailable ({e}), reading Markdown");
            let mut hits: Vec<_> = scan(&root, &mut HashMap::new(), true, format)?
                .into_iter()
                .filter(|row| row.path.starts_with(branch))
                .filter_map(|row| {
                    Some(Hit {
                        cosine: None,
                        id: format!("{prefix}:{}", row.path),
                        meta: row.meta?,
                        record: None,
                    })
                })
                .collect();
            hits.sort_by(|a, b| a.id.cmp(&b.id));
            Ok(hits)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bulk_build_retains_delete_index_and_rolls_back_on_failure() -> Result<()> {
        let dir = PathBuf::from(format!(
            "target/bulk-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::create_dir_all(&dir)?;
        let mut db = store::open(&dir)?;
        db.execute(
            "INSERT INTO bundles_v2(root) VALUES (?)",
            [b"test".as_slice()],
        )?;
        let id = db.last_insert_rowid();
        let batch = |duplicate: bool| {
            (0..8192)
                .map(|i| Change {
                    path: format!("{}.md", if duplicate && i == 1 { 0 } else { i }),
                    modified: 1,
                    size: 1,
                    meta: Some(Meta {
                        title: "release".into(),
                        ..Default::default()
                    }),
                })
                .collect()
        };
        assert!(apply(&mut db, id, 0, batch(true), vec![], true).is_err());
        let count = |db: &Connection| {
            db.query_row(
                "SELECT count(*) FROM terms_v2 INDEXED BY terms_by_doc",
                [],
                |r| r.get::<_, i64>(0),
            )
        };
        assert_eq!(count(&db)?, 0);
        // Later deletes need cascades, so both outcomes must restore them.
        let settings = |db: &Connection| -> rusqlite::Result<(i64, i64, i64)> {
            Ok((
                db.pragma_query_value(None, "foreign_keys", |r| r.get(0))?,
                db.pragma_query_value(None, "cache_size", |r| r.get(0))?,
                db.pragma_query_value(None, "threads", |r| r.get(0))?,
            ))
        };
        assert_eq!(settings(&db)?, (1, -2000, 0));
        apply(&mut db, id, 0, batch(false), vec![], true)?;
        assert_eq!(settings(&db)?, (1, -2000, 0));
        assert!(!db.prepare("PRAGMA foreign_key_check")?.exists([])?);
        let total = count(&db)?;
        assert!(total >= 8192);
        apply(&mut db, id, 1, vec![], vec!["0.md".into()], false)?;
        assert_eq!(count(&db)?, total - total / 8192);
        assert_eq!(
            db.query_row(
                "SELECT length(packed) FROM lengths_v1 WHERE bundle=?",
                [id],
                |r| r.get::<_, i64>(0)
            )?,
            8191 * 12
        );
        drop(db);
        fs::remove_dir_all(dir)?;
        Ok(())
    }
    #[test]
    fn scope_and_delta_match_fresh_scan() -> Result<()> {
        let dir = PathBuf::from(format!(
            "target/catalog-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)?
                .as_nanos()
        ));
        let cache = dir.join("cache");
        let root = dir.join("docs");
        fs::create_dir_all(root.join("sub"))?;
        fs::write(
            root.join("other.md"),
            "---\ntype: Topic\ntitle: rollback\n---\n",
        )?;
        for i in 0..260 {
            fs::write(
                root.join(format!("sub/{i}.md")),
                format!(
                    "---\ntype: Topic\ntitle: 배포 {i}\ndescription: rollback {i}\ntags: [deploy]\n---\n"
                ),
            )?;
        }
        let terms = rank::tokens("배포 rollback deploy 1 new")
            .into_iter()
            .collect();
        let check = |hits: &[Hit]| {
            assert_eq!(
                postings::scores(hits, &terms, &cache, false).unwrap(),
                rank::scan(hits, &terms)
            );
        };
        let all = collect(&root, &cache, false, false, "project", "")?;
        assert_eq!(all.len(), 261);
        check(&all);
        let direct = postings::Selection {
            roots: [&root, &root],
            scope: Scope::Project,
            cache: &cache,
            format: Format::Okf,
            branch: None,
        }
        .shortlist("배포 rollback deploy 1 new", 8, false)?;
        let scores = rank::scan(&all, &terms);
        let mut ordered: Vec<_> = (0..all.len()).collect();
        ordered.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]));
        assert_eq!(
            direct.iter().map(|h| &h.id).collect::<Vec<_>>(),
            ordered
                .iter()
                .take(8)
                .map(|&i| &all[i].id)
                .collect::<Vec<_>>()
        );
        let scoped = collect(&root, &cache, true, false, "global", "sub/")?;
        assert_eq!(scoped.len(), 260);
        check(&scoped);
        let stable_id = scoped[0].record.unwrap().doc;
        fs::remove_file(root.join("sub/10.md"))?;
        fs::write(
            root.join("sub/11.md"),
            "---\ntype: Topic\ntitle: new\n---\n",
        )?;
        fs::rename(root.join("sub/12.md"), root.join("sub/moved.md"))?;
        let next = collect(&root, &cache, false, false, "project", "sub/")?;
        assert_eq!(next.len(), 259);
        assert_eq!(next[0].record.unwrap().doc, stable_id);
        assert!(next.iter().any(|h| h.meta.title == "new"));
        assert!(next.iter().any(|h| h.id == "project:sub/moved.md"));
        assert!(postings::scores(&all, &terms, &cache, false).is_none());
        check(&next);
        let db = store::open(&cache)?;
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM terms_v2 WHERE doc NOT IN (SELECT id FROM docs_v2)",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            0
        );
        assert_eq!(
            db.query_row("SELECT max(id) FROM docs_v2", [], |r| r.get::<_, i64>(0))?,
            263
        );
        let fallback = collect(
            &root,
            &cache.join("search.sqlite3"),
            false,
            false,
            "project",
            "sub/",
        )?;
        assert_eq!(fallback.len(), next.len());
        assert!(fallback.iter().all(|h| h.record.is_none()));
        Ok(())
    }

    #[test]
    fn markdown_events_force_same_size_rereads_rename_and_delete() -> Result<()> {
        let dir = PathBuf::from(format!(
            "target/delta-md-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)?
                .as_nanos()
        ));
        let root = dir.join("docs");
        fs::create_dir_all(root.join("target"))?;
        let root = root.canonicalize()?;
        let cache = dir.join("cache");
        let file = root.join("index.md");
        let other = root.join("moved.md");
        let ignore = root.join("target/temp.md");
        let md = Format::Markdown;
        let query = |text: &str| {
            postings::Selection {
                roots: [&root, &root],
                scope: Scope::Project,
                cache: &cache,
                branch: None,
                format: md,
            }
            .shortlist(text, 3, false)
        };
        fs::write(&file, "# alpha\n")?;
        let saved = file.metadata()?.modified()?;
        bundle_index(&root, &cache, false, false, md)?;
        assert_eq!(query("alpha")?.len(), 1);
        fs::write(&file, "# bravo\n")?;
        fs::File::options()
            .write(true)
            .open(&file)?
            .set_modified(saved)?;
        fs::write(&ignore, "# ignore\n")?;
        assert_eq!(
            delta(
                &root,
                &cache,
                &[file.clone(), ignore.clone()].into_iter().collect(),
                md
            )?,
            1
        );
        assert_eq!(query("bravo")?[0].id, "project:index.md");
        assert!(query("alpha")?.is_empty() && query("ignore")?.is_empty());
        fs::rename(&file, &other)?;
        assert_eq!(
            delta(
                &root,
                &cache,
                &[file, other.clone()].into_iter().collect(),
                md
            )?,
            2
        );
        assert_eq!(query("bravo")?[0].id, "project:moved.md");
        fs::remove_file(&other)?;
        delta(&root, &cache, &[other].into_iter().collect(), md)?;
        assert!(query("bravo")?.is_empty());
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
