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
        for (key, e) in index(&root, refresh, cached, cache)? {
            let id = format!("{prefix}:{key}");
            if branch.as_ref().is_some_and(|b| !id.starts_with(b)) {
                continue;
            }
            if let Some(meta) = e.meta {
                hits.push(Hit { id, meta })
            }
        }
    }
    if !found {
        eprintln!("No bundle found. Run okctx paths.")
    }
    Ok(hits)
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
}
