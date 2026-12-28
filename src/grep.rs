//! Literal body search. Filters only prune candidates. Always verify the live Markdown.
use super::*;
use std::{collections::HashSet, process::Command};

fn candidates(root: &Path, paths: &[&str], query: &str) -> Result<Option<HashSet<String>>> {
    let mut cmd = Command::new("rg");
    cmd.current_dir(root)
        .args([
            "--no-config",
            "--threads",
            "1",
            "--no-messages",
            "--files-with-matches",
            "--null",
            "--ignore-case",
            "--fixed-strings",
            "-e",
            query,
            "--",
        ])
        .args(paths);
    let result = match cmd.output() {
        Ok(r) => r,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if !matches!(result.status.code(), Some(0 | 1)) {
        return Ok(None);
    }
    Ok(Some(
        String::from_utf8(result.stdout)?
            .split('\0')
            .filter(|s| !s.is_empty())
            .map(|s| s.replace('\\', "/"))
            .collect(),
    ))
}
fn snippet(s: &str, needle: &str) -> Option<String> {
    let lower = s.to_lowercase();
    let pos = lower.find(needle)?;
    let offset = lower[..pos].chars().count().saturating_sub(36);
    let mut chars = s.chars().skip(offset);
    let mut preview = chars.by_ref().take(120).collect::<String>();
    if offset > 0 {
        preview.insert(0, '…')
    }
    if chars.next().is_some() {
        preview.push('…')
    }
    Some(preview)
}

#[derive(clap::ValueEnum, Clone, Copy, PartialEq, Debug)]
pub enum Engine {
    Auto,
    Rust,
    Rg,
    Indexed,
}

pub fn configured(home: &Path) -> Engine {
    if Settings::resolve(home, None, None, None, Default::default(), false)
        .is_ok_and(|c| c.grep_index)
    {
        Engine::Indexed
    } else {
        Engine::Auto
    }
}

// One bit per hashed UTF-8 byte trigram, 512 bytes per concept. A collision
// only costs a file read. Never use this as a positive match.
const BYTES: usize = 512;
fn grams(bytes: &[u8]) -> impl Iterator<Item = usize> + '_ {
    bytes.windows(3).map(|w| {
        let x = u32::from_le_bytes([w[0], w[1], w[2], 0]);
        (x.wrapping_mul(0x9e3779b1) >> 20) as usize
    })
}
fn signature(body: &str) -> [u8; BYTES] {
    let mut bits = [0; BYTES];
    for line in body.lines() {
        for i in grams(line.to_lowercase().as_bytes()) {
            bits[i >> 3] |= 1 << (i & 7)
        }
    }
    bits
}
fn possible(bits: &[u8], required: &[usize]) -> bool {
    bits.len() != BYTES || required.iter().all(|&i| bits[i >> 3] & (1 << (i & 7)) != 0)
}

type Candidate = (String, Option<i64>);
fn paths(
    db: &rusqlite::Connection,
    bundle: i64,
    branch: &str,
    indexed: bool,
    required: &[usize],
) -> Result<Vec<Candidate>> {
    let mut stmt=db.prepare(if indexed{
        "SELECT d.path,d.id,g.bits FROM docs_v2 d LEFT JOIN grep_v1 g ON g.doc=d.id
        WHERE d.bundle=?1 AND d.meta IS NOT NULL AND substr(d.path,1,length(?2))=?2 ORDER BY d.path"
    }else{
        "SELECT path FROM docs_v2 WHERE bundle=?1 AND meta IS NOT NULL AND substr(path,1,length(?2))=?2 ORDER BY path"
    })?;
    let mut rows = stmt.query(rusqlite::params![bundle, branch])?;
    let mut out = vec![];
    while let Some(r) = rows.next()? {
        let mut pending = None;
        if indexed {
            if let rusqlite::types::ValueRef::Blob(bytes) = r.get_ref(2)? {
                if !possible(bytes, required) {
                    continue;
                }
            } else {
                pending = Some(r.get(1)?);
            }
        }
        out.push((r.get(0)?, pending));
    }
    Ok(out)
}
fn save(db: &mut rusqlite::Connection, batch: &[(i64, [u8; BYTES])]) -> Result<()> {
    let tx = db.transaction()?;
    {
        let mut stmt = tx.prepare(
            "INSERT OR IGNORE INTO grep_v1(doc,bits) SELECT id,?2 FROM docs_v2 WHERE id=?1",
        )?;
        for (id, bits) in batch {
            stmt.execute(rusqlite::params![id, &bits[..]])?;
        }
    }
    tx.commit()?;
    Ok(())
}
fn safe_path(root: &Path, key: &str) -> Option<PathBuf> {
    if !eligible(Path::new(key)) || key.contains([':', '\\']) {
        return None;
    }
    let mut path = root.to_owned();
    let mut parts = key.split('/').peekable();
    while let Some(component) = parts.next() {
        if component.is_empty() || component.starts_with('.') {
            return None;
        }
        path.push(component);
        let meta = path.symlink_metadata().ok()?;
        if meta.is_symlink() || (parts.peek().is_none() && !meta.is_file()) {
            return None;
        }
    }
    Some(path)
}
pub fn run(
    local: PathBuf,
    global: PathBuf,
    scope: Scope,
    under: Option<&str>,
    cache: &Path,
    query: &str,
    limit: usize,
    explain: bool,
    refresh: bool,
    engine: Engine,
) -> Result<Vec<(String, usize, String)>> {
    ensure!(
        !query.trim().is_empty() && !query.contains(['\r', '\n', '\0']) && query.len() <= 1024,
        "expected a single literal search term"
    );
    let branch = under.map(tree::branch).transpose()?;
    let needle = query.to_lowercase();
    let required: Vec<_> = grams(needle.as_bytes()).collect();
    let indexed = engine == Engine::Indexed && !required.is_empty();
    // For Hangul and digits a case conversion cannot introduce a match.
    let literal = needle
        .chars()
        .all(|c| matches!(c,'가'..='힣'|'0'..='9'|' '));
    let finder = memchr::memmem::Finder::new(needle.as_bytes());
    let mut rows = Vec::new();
    let (mut used, mut fallback, mut built, mut selected) = (false, false, 0, 0);
    for (prefix, root, skip) in [
        ("project:", local, matches!(scope, Scope::Global)),
        ("global:", global, matches!(scope, Scope::Project)),
    ] {
        if rows.len() >= limit {
            break;
        }
        if skip || branch.as_ref().is_some_and(|b| !b.starts_with(prefix)) || !root.try_exists()? {
            continue;
        }
        let root = root.canonicalize()?;
        ensure!(root.is_dir(), "invalid bundle");
        let sub = branch
            .as_deref()
            .and_then(|b| b.strip_prefix(prefix))
            .unwrap_or("");
        let loaded = catalog::bundle_db(&root, cache, !refresh, refresh).and_then(|(db, id)| {
            let keys = paths(&db, id, sub, indexed, &required)?;
            Ok((Some(db), keys))
        });
        let (mut db, keys) = match loaded {
            Ok(value) => value,
            Err(e) => {
                if explain {
                    eprintln!("grep index unavailable: {e}")
                }
                let hits = catalog::collect(
                    &root,
                    cache,
                    !refresh,
                    refresh,
                    &prefix[..prefix.len() - 1],
                    sub,
                )?;
                (
                    None,
                    hits.into_iter()
                        .map(|h| (h.id[prefix.len()..].to_owned(), None))
                        .collect(),
                )
            }
        };
        selected += keys.len();
        let mut pending = Vec::new();
        let mut remaining = keys.iter().filter(|v| v.1.is_some()).count();
        // Bounded queries can stop before the first rg path batch finishes.
        let mut rg = engine == Engine::Rg;
        let mut it = keys.iter().peekable();
        while it.peek().is_some() && (rows.len() < limit || remaining > 0) {
            let mut batch = Vec::new();
            let mut len = 0;
            while let Some((key, missing)) = it.next() {
                if missing.is_some() {
                    remaining -= 1
                }
                if rows.len() >= limit && missing.is_none() {
                    continue;
                }
                let Some(path) = safe_path(&root, key) else {
                    continue;
                };
                len += key.len() + 4;
                batch.push((key.as_str(), path, *missing));
                if !rg || len >= 12000 || batch.len() >= 256 {
                    break;
                }
            }
            if batch.is_empty() {
                continue;
            }
            let matched = if rg {
                let names = batch.iter().map(|entry| entry.0).collect::<Vec<_>>();
                let result = candidates(&root, &names, query)?;
                used |= result.is_some();
                if result.is_none() {
                    fallback = true;
                    rg = false
                }
                result
            } else {
                None
            };
            for (key, path, missing) in batch {
                if matched.as_ref().is_some_and(|m| !m.contains(key)) {
                    continue;
                }
                let raw = fs::read_to_string(path)?;
                if missing.is_none() && literal && finder.find(raw.as_bytes()).is_none() {
                    continue;
                }
                let Some((_, body)) = parse(&raw, key)? else {
                    continue;
                };
                if let Some(doc) = missing {
                    let bits = signature(body);
                    let check = possible(&bits, &required);
                    pending.push((doc, bits));
                    built += 1;
                    if pending.len() == 256 {
                        if let Some(conn) = db.as_mut()
                            && let Err(e) = save(conn, &pending)
                        {
                            eprintln!("grep cache: {e}");
                            db = None;
                        }
                        pending.clear();
                    }
                    if !check || rows.len() >= limit {
                        continue;
                    }
                }
                if let Some((i, line)) = body
                    .lines()
                    .enumerate()
                    .find_map(|(i, l)| snippet(l, &needle).map(|v| (i, v)))
                {
                    let first = raw[..raw.len() - body.len()].lines().count() + 1;
                    rows.push((format!("{prefix}{key}"), first + i, line));
                    if rows.len() == limit {
                        break;
                    }
                }
            }
        }
        if !pending.is_empty()
            && let Some(conn) = db.as_mut()
            && let Err(e) = save(conn, &pending)
        {
            eprintln!("grep cache: {e}");
        }
    }
    if explain {
        eprintln!(
            "ripgrep={used} rust_fallback={fallback} engine={engine:?} candidates={selected} indexed={built}"
        )
    }
    Ok(rows)
}
