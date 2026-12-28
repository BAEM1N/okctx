//! Literal body search. Filters only prune candidates. Always verify the live Markdown.
use super::*;
use std::{collections::HashSet, process::Command};

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[path = "grep_io.rs"]
mod grep_io;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use grep_io::Bundle;

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
struct Bundle(PathBuf);
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
impl Bundle {
    fn new(root: &Path) -> Result<Self> {
        Ok(Self(root.to_owned()))
    }
    fn reader(&self, key: &str) -> Result<Option<std::io::BufReader<fs::File>>> {
        let Some(path) = safe_path(&self.0, key) else {
            return Ok(None);
        };
        Ok(Some(std::io::BufReader::new(fs::File::open(path)?)))
    }
}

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
fn snippet(s: &str, lower: &str, pos: usize) -> String {
    let offset = lower[..pos].chars().count().saturating_sub(36);
    let mut chars = s.chars().skip(offset);
    let mut preview = chars.by_ref().take(120).collect::<String>();
    if offset > 0 {
        preview.insert(0, '…')
    }
    if chars.next().is_some() {
        preview.push('…')
    }
    preview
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

#[derive(Default)]
struct Scan {
    hit: Option<(usize, String)>,
    filter: Option<Box<[u8; BYTES]>>,
}

struct Matcher<'a> {
    needle: &'a str,
    literal: Option<memchr::memmem::Finder<'a>>,
}

impl Matcher<'_> {
    // Keep only the header and the current body line. Verify metadata before
    // reporting a hit, and only read to EOF when building a new filter.
    fn scan(
        &self,
        bundle: &Bundle,
        (key, missing): &Candidate,
        scratch: &mut String,
    ) -> Result<Scan> {
        use std::io::BufRead;
        let Some(mut reader) = bundle.reader(key)? else {
            return Ok(Scan::default());
        };
        scratch.clear();
        let mut number = 0;
        loop {
            let start = scratch.len();
            if reader.read_line(scratch)? == 0 {
                return Ok(Scan::default());
            }
            number += 1;
            let line = scratch[start..].trim_end();
            if number == 1 {
                if line.trim_start_matches('\u{feff}') != "---" {
                    return Ok(Scan::default());
                }
            } else if line == "---" {
                break;
            }
        }
        let header = scratch.len();
        let mut result = Scan::default();
        if missing.is_some() {
            if parse(scratch, key)?.is_none() {
                return Ok(result);
            }
            result.filter = Some(Box::new([0; BYTES]));
        }
        loop {
            scratch.truncate(header);
            if reader.read_line(scratch)? == 0 {
                break;
            }
            number += 1;
            let raw = &scratch[header..];
            let line = raw
                .strip_suffix('\n')
                .map_or(raw, |s| s.strip_suffix('\r').unwrap_or(s));
            if result.filter.is_none()
                && self
                    .literal
                    .as_ref()
                    .is_some_and(|f| f.find(line.as_bytes()).is_none())
            {
                continue;
            }
            let lower = line.to_lowercase();
            if let Some(bits) = result.filter.as_mut() {
                for i in grams(lower.as_bytes()) {
                    bits[i >> 3] |= 1 << (i & 7);
                }
            }
            if result.hit.is_none()
                && let Some(pos) = lower.find(self.needle)
            {
                if missing.is_none() && parse(&scratch[..header], key)?.is_none() {
                    break;
                }
                result.hit = Some((number, snippet(line, &lower, pos)));
                if missing.is_none() {
                    break;
                }
            }
        }
        Ok(result)
    }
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
    threads: Option<u8>,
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
    let matcher = Matcher {
        needle: &needle,
        literal: literal.then(|| memchr::memmem::Finder::new(needle.as_bytes())),
    };
    // More concurrent file opens can increase filesystem contention.
    let cap = if cfg!(any(target_os = "macos", target_os = "linux")) {
        4
    } else {
        8
    };
    let workers = threads
        .map(usize::from)
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get().min(cap)));
    let mut pool = None;
    let mut parallel = false;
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
        if keys.is_empty() {
            continue;
        }
        let bundle = Bundle::new(&root)?;
        let mut pending = Vec::new();
        let mut remaining = keys.iter().filter(|v| v.1.is_some()).count();
        let mut rg = engine == Engine::Rg;
        let mut start = 0;
        let mut scratch = String::new();
        while start < keys.len() && (rows.len() < limit || remaining > 0) {
            // Probe the first paths sequentially. Expand in bounded windows
            // only for sparse matches, full scans or filter construction.
            let serial = !rg && remaining == 0 && limit - rows.len() <= 32 && start < 32;
            let width = if serial {
                1
            } else if start == 32 && !rg {
                64
            } else {
                256
            };
            let mut end = (start + width).min(keys.len());
            let mut matched = None;
            if rg {
                let mut len = 0;
                let mut names = Vec::new();
                for (i, (key, _)) in keys[start..end].iter().enumerate() {
                    if safe_path(&root, key).is_none() {
                        continue;
                    }
                    len += key.len() + 4;
                    names.push(key.as_str());
                    if len >= 12000 {
                        end = start + i + 1;
                        break;
                    }
                }
                if names.is_empty() {
                    start = end;
                    continue;
                }
                matched = candidates(&root, &names, query)?;
                used |= matched.is_some();
                if matched.is_none() {
                    fallback = true;
                    rg = false
                }
            }
            let batch = &keys[start..end];
            let scan = |buf: &mut String, entry: &Candidate| {
                if matched.as_ref().is_some_and(|m| !m.contains(&entry.0))
                    || (rows.len() >= limit && entry.1.is_none())
                {
                    Ok(Scan::default())
                } else {
                    matcher.scan(&bundle, entry, buf)
                }
            };
            // Indexed parallel iterators collect in input order. Keep SQLite
            // writes and the limit on the caller thread, never on the workers.
            let results: Vec<Result<Scan>> = if !rg && batch.len() >= 32 && workers > 1 {
                use rayon::prelude::*;
                let pool = pool.get_or_insert_with(|| {
                    rayon::ThreadPoolBuilder::new()
                        .num_threads(workers)
                        .build()
                        .ok()
                });
                if let Some(pool) = pool {
                    parallel = true;
                    pool.install(|| {
                        batch
                            .par_iter()
                            .with_min_len(4)
                            .map_init(String::new, scan)
                            .collect()
                    })
                } else {
                    batch
                        .iter()
                        .map(|entry| scan(&mut scratch, entry))
                        .collect()
                }
            } else {
                batch
                    .iter()
                    .map(|entry| scan(&mut scratch, entry))
                    .collect()
            };
            for ((key, missing), result) in batch.iter().zip(results) {
                if rows.len() >= limit && remaining == 0 {
                    break;
                }
                let result = result?;
                if let Some(doc) = missing {
                    remaining -= 1;
                    if let Some(bits) = result.filter {
                        pending.push((*doc, *bits));
                        built += 1;
                    }
                }
                if rows.len() < limit
                    && let Some((line, preview)) = result.hit
                {
                    rows.push((format!("{prefix}{key}"), line, preview));
                }
            }
            start = end;
            if (pending.len() >= 256 || remaining == 0) && !pending.is_empty() {
                if let Some(conn) = db.as_mut()
                    && let Err(e) = save(conn, &pending)
                {
                    eprintln!("grep cache: {e}");
                    db = None;
                }
                pending.clear();
            }
        }
    }
    if explain {
        eprintln!(
            "ripgrep={used} rust_fallback={fallback} engine={engine:?} candidates={selected} indexed={built} workers={}",
            if parallel { workers } else { 1 }
        )
    }
    Ok(rows)
}
