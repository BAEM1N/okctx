//! Markdown is authoritative. Validate files outside the write transaction,
//! then apply the delta only if the scanned revision is still current.
use super::*;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashMap;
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

fn scan(root: &Path, old: &mut HashMap<String, (i64, i64)>, refresh: bool) -> Result<Vec<Change>> {
    let mut changed = Vec::new();
    for entry in WalkDir::new(root)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.'))
    {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type().is_file() || !eligible(path) {
            continue;
        }
        let key = path
            .strip_prefix(root)?
            .to_str()
            .context("non-UTF8 path")?
            .replace('\\', "/");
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
        if !path.canonicalize()?.starts_with(root) {
            old.insert(key, (0, 0));
            continue;
        }
        changed.push(read_change(path, key, modified, size)?);
    }
    Ok(changed)
}

fn read_change(path: &Path, key: String, modified: i64, size: i64) -> Result<Change> {
    let raw = fs::read_to_string(path).with_context(|| key.clone())?;
    let meta = match parse(&raw, &key) {
        Ok(doc) => doc.map(|d| d.0),
        Err(_) => {
            eprintln!("invalid YAML: {key}");
            None
        }
    };
    Ok(Change {
        path: key,
        modified,
        size,
        meta,
    })
}

// Events force a re-read even when a tool preserved mtime and file size.
// Partial updates never postpone the normal full reconciliation deadline.
pub(crate) fn delta(
    root: &Path,
    cache: &Path,
    paths: &std::collections::BTreeSet<PathBuf>,
) -> Result<usize> {
    let mut db = store::open(cache)?;
    let (bundle, revision): (i64, i64) = db.query_row(
        "SELECT id,revision FROM bundles_v2 WHERE root=?",
        [root.as_os_str().as_encoded_bytes()],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let mut changes = Vec::new();
    let mut deleted = Vec::new();
    for path in paths {
        let relative = path.strip_prefix(root)?;
        let visible = relative.components().all(|c| {
            matches!(c,std::path::Component::Normal(n) if !n.to_string_lossy().starts_with('.'))
        });
        if !eligible(relative) || !visible {
            continue;
        }
        let key = relative
            .to_str()
            .context("non-UTF8 path")?
            .replace('\\', "/");
        let mut current = root.to_owned();
        let mut valid = true;
        for component in relative.components() {
            current.push(component);
            match current.symlink_metadata() {
                Ok(m) if m.is_symlink() => {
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
        changes.push(read_change(path, key, modified, i64::try_from(m.len())?)?);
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
    let changes = scan(root, &mut old, refresh)?;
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
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let dirty = !changes.is_empty() || !deleted.is_empty();
    ensure!(tx.execute("UPDATE bundles_v2 SET checked=CASE WHEN ? THEN unixepoch() ELSE checked END, revision=revision+? WHERE id=? AND revision=?",params![full,dirty,bundle,revision])?==1,"concurrent index change");
    {
        let mut del = tx.prepare("DELETE FROM docs_v2 WHERE bundle=? AND path=?")?;
        let mut put =
            tx.prepare("INSERT INTO docs_v2(bundle,path,mtime,size,meta,len) VALUES(?,?,?,?,?,?)")?;
        let mut term = tx.prepare("INSERT INTO terms_v2(bundle,term,doc,tf) VALUES(?,?,?,?)")?;
        for path in deleted {
            del.execute(params![bundle, path])?;
        }
        for change in changes {
            let mut tf = HashMap::new();
            let (meta, len) = if let Some(meta) = change.meta {
                let encoded = serde_json::to_string(&meta)?;
                let hit = Hit {
                    cosine: None,
                    id: format!("project:{}", change.path),
                    meta,
                    record: None,
                };
                let len = rank::visit(&hit, |word, w| *tf.entry(word).or_insert(0f32) += w);
                (Some(encoded), len)
            } else {
                (None, 0)
            };
            del.execute(params![bundle, change.path])?;
            let id = put.insert(params![
                bundle,
                change.path,
                change.modified,
                change.size,
                meta,
                len as i64
            ])?;
            for (word, f) in tf {
                term.execute(params![bundle, word, id, f])?;
            }
        }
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
    tx.commit()?;
    Ok(())
}

pub(crate) fn bundle_db(
    root: &Path,
    cache: &Path,
    cached: bool,
    refresh: bool,
) -> Result<(Connection, i64)> {
    let mut db = store::open(cache)?;
    let key = root.as_os_str().as_encoded_bytes();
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
    if refresh || !cached || !(0..60).contains(&age) {
        update(&mut db, root, bundle, revision, refresh)?;
    }
    Ok((db, bundle))
}

fn load(
    root: &Path,
    cache: &Path,
    cached: bool,
    refresh: bool,
    prefix: &str,
    branch: &str,
) -> Result<Vec<Hit>> {
    let (db, bundle) = bundle_db(root, cache, cached, refresh)?;
    let key = root.as_os_str().as_encoded_bytes();
    let mut stmt=db.prepare("SELECT d.id,d.path,d.meta,d.len,b.revision FROM docs_v2 d JOIN bundles_v2 b ON d.bundle=b.id WHERE d.bundle=? AND d.meta IS NOT NULL AND substr(d.path,1,length(?2))=?2 ORDER BY d.path")?;
    let mut rows = stmt.query(params![bundle, branch])?;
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

pub fn collect(
    root: &Path,
    cache: &Path,
    cached: bool,
    refresh: bool,
    prefix: &str,
    branch: &str,
) -> Result<Vec<Hit>> {
    let root = root.canonicalize()?;
    match load(&root, cache, cached, refresh, prefix, branch) {
        Ok(hits) => Ok(hits),
        Err(e) => {
            eprintln!("catalog unavailable ({e}), reading Markdown");
            let mut hits: Vec<_> = scan(&root, &mut HashMap::new(), true)?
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
        let direct = postings::shortlist(
            &root,
            &root,
            Scope::Project,
            &cache,
            "배포 rollback deploy 1 new",
            8,
            false,
        )?;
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
}
