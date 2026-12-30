use super::*;

pub fn branch(s: &str) -> Result<String> {
    let (scope, key) = s
        .split_once(':')
        .context("use project: or global: followed by a folder")?;
    ensure!(matches!(scope, "project" | "global"), "invalid scope");
    let key = key.strip_suffix('/').unwrap_or(key);
    ensure!(
        !key.contains([':', '\\'])
            && (key.is_empty() || key.split('/').all(|c| !c.is_empty() && !c.starts_with('.'))),
        "invalid branch"
    );
    Ok(if key.is_empty() {
        format!("{scope}:")
    } else {
        format!("{scope}:{key}/")
    })
}

pub fn collect(
    local: PathBuf,
    global: PathBuf,
    scope: Scope,
    under: Option<&str>,
    cache: &Path,
    cached: bool,
    refresh: bool,
) -> Result<Vec<Hit>> {
    let mut hits = vec![];
    let mut found = false;
    let branch = under.map(branch).transpose()?;
    for (prefix, root, skip) in [
        ("project", local, matches!(scope, Scope::Global)),
        ("global", global, matches!(scope, Scope::Project)),
    ] {
        if skip
            || branch
                .as_ref()
                .is_some_and(|b| !b.starts_with(&format!("{prefix}:")))
            || !root.try_exists()?
        {
            continue;
        }
        ensure!(root.is_dir(), "invalid bundle");
        found = true;
        let under = branch
            .as_deref()
            .and_then(|key| key.split_once(':'))
            .map_or("", |v| v.1);
        hits.extend(catalog::collect(
            &root, cache, cached, refresh, prefix, under,
        )?);
    }
    if !found {
        eprintln!("No bundle found. Run okctx paths.")
    }
    Ok(hits)
}

// For a UTF-8 folder with its trailing slash, the first key outside the
// range replaces '/' with '0'. This is a binary SQLite range, not a LIKE
// pattern: %, _, case and non-ASCII names remain literal.
pub(crate) fn upper(folder: &str) -> Option<String> {
    folder.strip_suffix('/').map(|name| format!("{name}0"))
}

pub fn page(
    roots: [&Path; 2],
    scope: Scope,
    under: Option<&str>,
    cache: &Path,
    refresh: bool,
    format: Format,
    window: (usize, usize),
) -> Result<serde_json::Value> {
    let base = under.map(branch).transpose()?;
    let relative = base
        .as_deref()
        .and_then(|key| key.split_once(':'))
        .map_or("", |v| v.1);
    let mut bundles = vec![];
    for (scope_name, root, skip) in [
        ("global", roots[1], matches!(scope, Scope::Project)),
        ("project", roots[0], matches!(scope, Scope::Global)),
    ] {
        if skip
            || base
                .as_ref()
                .is_some_and(|b| !b.starts_with(&format!("{scope_name}:")))
            || !root.try_exists()?
        {
            continue;
        }
        ensure!(root.is_dir(), "invalid bundle");
        bundles.push((scope_name, root.canonicalize()?));
    }
    if bundles.is_empty() {
        eprintln!("No bundle found. Run okctx paths.");
        return show(vec![], under, window.0, window.1);
    }
    match snapshot(&bundles, cache, format, refresh, |db, keys, _| {
        page_in_snapshot(db, keys, relative, window)
    }) {
        Ok(v) => Ok(v),
        Err(e) => {
            eprintln!("indexed tree unavailable ({e}), collecting entries");
            let mut hits = vec![];
            for (name, root) in bundles {
                hits.extend(catalog::collect_as(
                    &root, cache, !refresh, refresh, name, relative, format,
                )?);
            }
            show(hits, under, window.0, window.1)
        }
    }
}

// Use a read-only connection on a prepared catalog. Reconcile every root
// before taking the multi-bundle snapshot, without holding a lock during I/O.
pub(crate) fn snapshot<T>(
    bundles: &[(&str, PathBuf)],
    cache: &Path,
    format: Format,
    refresh: bool,
    read: impl FnOnce(
        &rusqlite::Connection,
        &[(&str, i64)],
        Option<&mut path_index::DirectoryCache>,
    ) -> Result<T>,
) -> Result<T> {
    use rusqlite::{OptionalExtension, params};
    let mut db = if refresh {
        None
    } else {
        store::reader(cache).ok()
    };
    for pass in 0..=1 {
        if let Some(conn) = db.as_mut() {
            let (tx, paths) = conn.tree_read()?;
            let mut keys = Vec::with_capacity(bundles.len());
            {
                let mut state = tx.prepare_cached(
                    "SELECT id FROM bundles_v2 WHERE root=? AND (unixepoch()-checked BETWEEN 0 AND 59 OR ?)"
                )?;
                for (name, root) in bundles {
                    if let Some(id) = state
                        .query_row(
                            params![format.key(root).as_ref(), store::validated(root)],
                            |row| row.get(0),
                        )
                        .optional()?
                    {
                        keys.push((*name, id));
                    }
                }
            }
            if keys.len() == bundles.len() {
                let out = read(&tx, &keys, paths)?;
                tx.commit()?;
                for (_, root) in bundles {
                    store::remember(root);
                }
                return Ok(out);
            }
        }
        ensure!(pass == 0, "could not validate path catalog");
        for (_, root) in bundles {
            catalog::bundle_index(root, cache, !refresh, refresh, format)?;
        }
        db = Some(store::reader(cache)?);
    }
    unreachable!()
}

fn page_in_snapshot(
    db: &rusqlite::Connection,
    keys: &[(&str, i64)],
    relative: &str,
    (offset, limit): (usize, usize),
) -> Result<serde_json::Value> {
    use rusqlite::params;
    use serde_json::json;
    let mut dirs = serde_json::Map::new();
    let mut docs = serde_json::Map::new();
    let high = upper(relative);
    // Empty BLOB sorts above every TEXT value. A scoped root has no upper
    // text bound. Only visible rows need metadata or a descendant count.
    let mut paths = db.prepare_cached(
        "SELECT path FROM docs_v2 INDEXED BY docs_path_lengths
    WHERE bundle=?1 AND meta IS NOT NULL AND path>=?2 AND path<coalesce(?3,x'') ORDER BY path",
    )?;
    let mut count = db.prepare_cached(
        "SELECT COUNT(*) FROM docs_v2 INDEXED BY docs_path_lengths
    WHERE bundle=?1 AND meta IS NOT NULL AND path>=?2 AND path<?3",
    )?;
    let mut title = db.prepare_cached("SELECT meta FROM docs_v2 WHERE bundle=?1 AND path=?2")?;
    let mut skip = offset;
    let mut more = false;
    let mut direct = vec![];
    // Directory keys sort before all document keys, even across scopes.
    // Seek past a subtree instead of allocating its Hits. We revisit a scope
    // for titles only if it had documents at this exact level.
    'pages: for folders in [true, false] {
        for &(name, bundle) in keys {
            if !folders && !direct.contains(&name) {
                continue;
            }
            let mut start = relative.to_owned();
            'seek: loop {
                let mut rows = paths.query(params![bundle, start, high])?;
                while let Some(row) = rows.next()? {
                    let path = row.get_ref(0)?.as_str()?;
                    let child = path.strip_prefix(relative).context("path outside tree")?;
                    let folder = child.find('/').map(|end| &path[..relative.len() + end + 1]);
                    if folders && folder.is_none() {
                        if direct.last() != Some(&name) {
                            direct.push(name);
                        }
                        continue;
                    }
                    if folders == folder.is_some() {
                        if skip > 0 {
                            skip -= 1;
                        } else if dirs.len() + docs.len() == limit {
                            more = true;
                            break 'pages;
                        } else if let Some(dir) = folder {
                            let n: i64 =
                                count.query_row(params![bundle, dir, upper(dir)], |r| r.get(0))?;
                            dirs.insert(format!("{name}:{dir}"), json!(n));
                        } else {
                            let meta: String =
                                title.query_row(params![bundle, path], |r| r.get(0))?;
                            let meta: Meta = serde_json::from_str(&meta)?;
                            docs.insert(format!("{name}:{path}"), json!(meta.title));
                        }
                    }
                    if let Some(dir) = folder {
                        start = upper(dir).context("invalid folder range")?;
                        continue 'seek;
                    }
                }
                break;
            }
        }
    }
    let mut out = json!({"dirs":dirs,"docs":docs});
    if more {
        out["next"] = json!(offset.saturating_add(limit));
    }
    Ok(out)
}

// Return one directory level. The keys can be passed directly to tree or outline.
pub fn show(
    hits: Vec<Hit>,
    under: Option<&str>,
    offset: usize,
    limit: usize,
) -> Result<serde_json::Value> {
    let base = under.map(branch).transpose()?;
    let mut dirs = BTreeMap::<String, usize>::new();
    let mut docs = BTreeMap::new();
    for h in hits {
        let start = base
            .as_ref()
            .map_or_else(|| h.id.find(':').unwrap() + 1, String::len);
        if let Some(end) = h.id[start..].find('/') {
            *dirs.entry(h.id[..start + end + 1].to_owned()).or_default() += 1;
        } else {
            docs.insert(h.id, h.meta.title);
        }
    }
    let total = dirs.len() + docs.len();
    let visible_dirs = dirs
        .iter()
        .skip(offset)
        .take(limit)
        .collect::<BTreeMap<_, _>>();
    let visible_docs = docs
        .iter()
        .skip(offset.saturating_sub(dirs.len()))
        .take(limit - visible_dirs.len())
        .collect::<BTreeMap<_, _>>();
    let mut out = serde_json::json!({"dirs":visible_dirs,"docs":visible_docs});
    if offset.saturating_add(limit) < total {
        out["next"] = serde_json::json!(offset + limit);
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped() {
        assert_eq!(branch("global:dev").unwrap(), "global:dev/");
        assert!(branch("global:../private").is_err());
    }
    #[test]
    fn indexed_tree_matches_full_walk_across_scope_and_utf8_boundaries() -> Result<()> {
        let db = rusqlite::Connection::open_in_memory()?;
        db.execute_batch("CREATE TABLE docs_v2(bundle INTEGER,path TEXT,meta TEXT,len INTEGER,UNIQUE(bundle,path)); CREATE INDEX docs_path_lengths ON docs_v2(bundle,path,len) WHERE meta IS NOT NULL;")?;
        let all = [("global", 3_i64), ("project", 7_i64)];
        let paths = [
            "root.md",
            "a.md",
            "a/a.md",
            "a/deep/a.md",
            "a/deep/y.md",
            "a0/other.md",
            "a/💡.md",
            "X%_/k.md",
            "XY_/a.md",
            "영/설정.md",
            "영/요금/계산.md",
            "영0/b.md",
            "영2/또.md",
            "🦀.md",
        ];
        for (name, id) in all {
            for p in paths {
                let meta = serde_json::to_string(&Meta {
                    title: format!("{name}-{p}"),
                    ..Default::default()
                })?;
                db.execute(
                    "INSERT INTO docs_v2 VALUES(?,?,?,1)",
                    rusqlite::params![id, p, meta],
                )?;
            }
            db.execute(
                "INSERT INTO docs_v2 VALUES(?,'absent/invalid.md',NULL,0)",
                [id],
            )?;
        }
        for (keys, prefix) in [
            (&all[..], ""),
            (&all[..1], ""),
            (&all[1..], "영/"),
            (&all[1..], "a/"),
            (&all[1..], "X%_/"),
            (&all[..1], "absent/"),
            (&all[1..], "a/deep/"),
        ] {
            let branch = (!prefix.is_empty()).then(|| format!("{}:{prefix}", keys[0].0));
            for offset in [0, 1, 3, 7, 12, 16, 19, 50, usize::MAX] {
                for limit in [1, 4, 500] {
                    let mut hits = Vec::new();
                    for (name, _) in keys {
                        for p in paths.iter().filter(|s| s.starts_with(prefix)) {
                            hits.push(Hit {
                                cosine: None,
                                id: format!("{name}:{p}"),
                                meta: Meta {
                                    title: format!("{name}-{p}"),
                                    ..Default::default()
                                },
                                record: None,
                            });
                        }
                    }
                    assert_eq!(
                        page_in_snapshot(&db, keys, prefix, (offset, limit))?,
                        show(hits, branch.as_deref(), offset, limit)?,
                        "{prefix:?} offset={offset}, limit={limit}"
                    );
                }
            }
        }
        Ok(())
    }
}
