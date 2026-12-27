//! ripgrep prefilter; return only one matching body line per indexed concept.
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
) -> Result<Vec<(String, usize, String)>> {
    ensure!(
        !query.trim().is_empty() && !query.contains(['\r', '\n']) && query.len() <= 1024,
        "expected a single literal search term"
    );
    let hits = tree::collect(
        local.clone(),
        global.clone(),
        scope,
        under,
        cache,
        !refresh,
        refresh,
    )?;
    let needle = query.to_lowercase();
    let mut rows = vec![];
    let mut used = false;
    let mut fallback = false;
    for (prefix, root) in [("project:", local), ("global:", global)] {
        if rows.len() >= limit {
            break;
        }
        let keys: Vec<_> = hits
            .iter()
            .filter_map(|h| h.id.strip_prefix(prefix))
            .collect();
        if keys.is_empty() {
            continue;
        }
        let root = root.canonicalize()?;
        let mut keys = keys.into_iter().peekable();
        while keys.peek().is_some() && rows.len() < limit {
            let mut paths = Vec::new();
            let mut len = 0;
            while let Some(key) = keys.next() {
                let path = root.join(key);
                if !path
                    .canonicalize()
                    .is_ok_and(|p| p.starts_with(&root) && p.is_file())
                {
                    continue;
                }
                len += key.len() + 4;
                paths.push(key);
                if len >= 12000 || paths.len() >= 256 {
                    break;
                }
            }
            if paths.is_empty() {
                continue;
            }
            let matched = candidates(&root, &paths, query)?;
            used |= matched.is_some();
            fallback |= matched.is_none();
            for key in paths {
                if matched.as_ref().is_some_and(|set| !set.contains(key)) {
                    continue;
                }
                let s = fs::read_to_string(root.join(key))?;
                let Some((_, body)) = parse(&s, key)? else {
                    continue;
                };
                if let Some((i, line)) = body
                    .lines()
                    .enumerate()
                    .find_map(|(i, l)| snippet(l, &needle).map(|v| (i, v)))
                {
                    let first = s[..s.len() - body.len()].lines().count() + 1;
                    rows.push((format!("{prefix}{key}"), first + i, line));
                    if rows.len() == limit {
                        break;
                    }
                }
            }
        }
    }
    if explain {
        eprintln!("ripgrep={used} rust_fallback={fallback}")
    }
    Ok(rows)
}
