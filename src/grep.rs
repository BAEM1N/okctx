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
    #[cfg(windows)]
    fn reader(
        &self,
        key: &str,
        format: Format,
    ) -> Result<Option<std::io::BufReader<std::io::Take<fs::File>>>> {
        use std::io::Read;
        use std::os::windows::fs::OpenOptionsExt;
        // Inspect the file handle we read from, avoiding a second open for
        // the leaf's metadata. Parent reparse points are still rejected.
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        let Some(path) = checked_path(&self.0, key, false, format) else {
            return Ok(None);
        };
        let file = match fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&path)
        {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound || path.is_dir() => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let meta = file.metadata()?;
        if !meta.is_file() || is_link(&meta) || meta.len() == 0 {
            return Ok(None);
        }
        let size = meta.len();
        Ok(Some(std::io::BufReader::with_capacity(
            size.min(8192) as usize,
            file.take(size),
        )))
    }

    #[cfg(not(windows))]
    fn reader(&self, key: &str, format: Format) -> Result<Option<std::io::BufReader<fs::File>>> {
        let Some(path) = safe_path(&self.0, key, format) else {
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
#[path = "trigram.rs"]
mod trigram;

// Resume from the last path using the partial (bundle,path,len) index.
// Branches end in '/', so the first nonmatching path ends the range.
fn paths(
    db: &rusqlite::Connection,
    bundle: i64,
    branch: &str,
    after: &str,
    limit: i64,
) -> Result<Vec<Candidate>> {
    let mut stmt = db.prepare_cached(
        "SELECT path FROM docs_v2 INDEXED BY docs_path_lengths
        WHERE bundle=?1 AND meta IS NOT NULL AND path>?2 ORDER BY path LIMIT ?3",
    )?;
    let mut rows = stmt.query(rusqlite::params![bundle, after, limit])?;
    let mut result = Vec::new();
    while let Some(r) = rows.next()? {
        let key: String = r.get(0)?;
        if !key.starts_with(branch) {
            break;
        }
        result.push((key, None));
    }
    Ok(result)
}
pub(super) fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}
fn safe_path(root: &Path, key: &str, format: Format) -> Option<PathBuf> {
    checked_path(root, key, true, format)
}
fn checked_path(root: &Path, key: &str, check_leaf: bool, format: Format) -> Option<PathBuf> {
    if !format.valid_key(key) {
        return None;
    }
    let mut path = root.to_owned();
    let mut parts = key.split('/').peekable();
    while let Some(component) = parts.next() {
        if component.is_empty() || component.starts_with('.') {
            return None;
        }
        path.push(component);
        if !check_leaf && parts.peek().is_none() {
            break;
        }
        let meta = path.symlink_metadata().ok()?;
        if is_link(&meta) || (parts.peek().is_none() && !meta.is_file()) {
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
    format: Format,
    needle: &'a str,
    literal: Option<memchr::memmem::Finder<'a>>,
}

impl<'a> Matcher<'a> {
    fn new(needle: &'a str, format: Format) -> Self {
        // For Hangul and digits a case conversion cannot introduce a match.
        let literal = needle
            .chars()
            .all(|c| matches!(c,'가'..='힣'|'0'..='9'|' '));
        Self {
            needle,
            format,
            literal: literal.then(|| memchr::memmem::Finder::new(needle.as_bytes())),
        }
    }
    fn search_line(&self, line: &str, number: usize, result: &mut Scan) {
        if result.filter.is_none()
            && self
                .literal
                .as_ref()
                .is_some_and(|f| f.find(line.as_bytes()).is_none())
        {
            return;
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
            result.hit = Some((number, snippet(line, &lower, pos)));
        }
    }

    // Keep only a possible header and the current line. Verify metadata before
    // reporting a hit. A bare Markdown horizontal rule is still body text.
    fn scan(
        &self,
        bundle: &Bundle,
        (key, missing): &Candidate,
        scratch: &mut String,
    ) -> Result<Scan> {
        use std::io::BufRead;
        let Some(mut reader) = bundle.reader(key, self.format)? else {
            return Ok(Scan::default());
        };
        let mut result = Scan::default();
        let mut number = 0;
        scratch.clear();
        let mut header = 0;
        if self.format == Format::Okf {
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
            header = scratch.len();
            if missing.is_some() && parse(scratch, key)?.is_none() {
                return Ok(result);
            }
        }
        if missing.is_some() {
            result.filter = Some(Box::new([0; BYTES]));
        }
        if self.format == Format::Markdown {
            let mut front = markdown::Header::default();
            let mut skip = false;
            loop {
                let start = scratch.len();
                if reader.read_line(scratch)? == 0 {
                    break;
                }
                number += 1;
                if let Some(has_header) = front.push(&scratch[start..]) {
                    skip = has_header;
                    break;
                }
            }
            if !skip {
                for (i, line) in scratch.trim_start_matches('\u{feff}').lines().enumerate() {
                    self.search_line(line, i + 1, &mut result);
                    if result.hit.is_some() && missing.is_none() {
                        return Ok(result);
                    }
                }
            }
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
            self.search_line(line, number, &mut result);
            if result.hit.is_some() && missing.is_none() {
                if self.format == Format::Okf && parse(&scratch[..header], key)?.is_none() {
                    result.hit = None;
                }
                break;
            }
        }
        Ok(result)
    }
}

pub struct Options {
    pub format: Format,
    pub limit: usize,
    pub explain: bool,
    pub refresh: bool,
    pub engine: Engine,
    pub threads: Option<u8>,
    // A small, explicitly scoped plain Markdown fallback. No eager trigram build.
    pub on_miss: Option<u16>,
}

pub fn run(
    local: PathBuf,
    global: PathBuf,
    scope: Scope,
    under: Option<&str>,
    cache: &Path,
    query: &str,
    options: Options,
) -> Result<Vec<(String, usize, String)>> {
    let Options {
        format,
        limit,
        explain,
        refresh,
        engine,
        threads,
        on_miss,
    } = options;
    if on_miss.is_some() {
        ensure!(
            format == Format::Markdown && matches!(scope, Scope::Project) && engine == Engine::Rust,
            "invalid grep retry scope"
        );
    }
    ensure!(
        !query.trim().is_empty() && !query.contains(['\r', '\n', '\0']) && query.len() <= 1024,
        "expected a single literal search term"
    );
    let branch = under.map(tree::branch).transpose()?;
    let needle = query.to_lowercase();
    let required: Vec<_> = grams(needle.as_bytes()).collect();
    let indexed = engine == Engine::Indexed && !required.is_empty();
    let matcher = Matcher::new(&needle, format);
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
        let paged = !indexed && engine != Engine::Rg;
        let mut page_size = if let Some(max) = on_miss {
            i64::from(max) + 1
        } else if !paged {
            -1
        } else if limit - rows.len() <= 32 {
            96
        } else {
            1024
        };
        // One-shot reads of fresh caches don't need DDL, a journal-mode
        // change or a writer. Streams already amortize initialization.
        let warm = (!refresh && !store::streaming())
            .then(|| {
                let db = store::reader(cache).ok()?;
                let id=db.query_row(
                "SELECT id FROM bundles_v2 WHERE root=? AND unixepoch()-checked BETWEEN 0 AND 59",
                [format.key(&root).as_ref()],|r|r.get::<_,i64>(0)
            ).ok()?;
                if indexed
                    && !db
                        .query_row(
                            "SELECT EXISTS(SELECT 1 FROM trigram_roots WHERE bundle=?)",
                            [id],
                            |r| r.get::<_, bool>(0),
                        )
                        .ok()?
                {
                    return None;
                }
                Some((db, id))
            })
            .flatten();
        let readonly = warm.is_some();
        let loaded = warm
            .map(Ok)
            .unwrap_or_else(|| catalog::bundle_index(&root, cache, !refresh, refresh, format))
            .and_then(|(mut db, id)| {
                let keys = if indexed {
                    trigram::lookup(&mut db, id, sub, &required, explain)?
                } else {
                    // Keep a single snapshot across pages, even if watch commits meanwhile.
                    if paged {
                        db.execute_batch("BEGIN DEFERRED")?;
                    }
                    let paths = paths(&db, id, sub, sub, page_size)?;
                    if paged && paths.is_empty() {
                        db.execute_batch("COMMIT")?;
                    }
                    paths
                };
                if readonly && indexed && keys.iter().any(|(_, pending)| pending.is_some()) {
                    db = store::open(cache)?;
                }
                Ok((Some((db, id)), keys))
            });
        let (mut db, mut keys) = match loaded {
            Ok(value) => value,
            Err(e) => {
                if explain {
                    eprintln!("grep index unavailable: {e}")
                }
                if on_miss.is_some() {
                    if explain {
                        eprintln!("grep-on-miss skipped=catalog");
                    }
                    return Ok(vec![]);
                }
                let hits = catalog::collect_as(
                    &root,
                    cache,
                    !refresh,
                    refresh,
                    &prefix[..prefix.len() - 1],
                    sub,
                    format,
                )?;
                (
                    None,
                    hits.into_iter()
                        .map(|h| (h.id[prefix.len()..].to_owned(), None))
                        .collect(),
                )
            }
        };
        if let Some(cap) = on_miss {
            if keys.len() > usize::from(cap) {
                if explain {
                    eprintln!("grep-on-miss skipped=too_many cap={cap}");
                }
                if let Some((conn, _)) = db.as_ref() {
                    conn.execute_batch("COMMIT")?;
                }
                return Ok(vec![]);
            }
            if explain {
                eprintln!("grep-on-miss docs={} cap={cap}", keys.len());
            }
        }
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
        let mut first_page = true;
        while rows.len() < limit || remaining > 0 {
            if start == keys.len() {
                if !paged || keys.len() != page_size as usize {
                    break;
                }
                let Some((conn, id)) = db.as_ref() else { break };
                page_size = 1024;
                keys = paths(conn, *id, sub, &keys.last().unwrap().0, page_size)?;
                if keys.is_empty() {
                    break;
                }
                selected += keys.len();
                start = 0;
                first_page = false;
            }
            // Probe the first paths sequentially. Expand in bounded windows
            // only for sparse matches, full scans or filter construction.
            let serial =
                first_page && !rg && remaining == 0 && limit - rows.len() <= 32 && start < 32;
            let width = if serial {
                1
            } else if first_page && start == 32 && !rg {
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
                    if safe_path(&root, key, format).is_none() {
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
                if let Some((conn, id)) = db.as_mut()
                    && let Err(e) = trigram::save(conn, *id, &pending)
                {
                    eprintln!("grep cache: {e}");
                    db = None;
                }
                pending.clear();
            }
        }
        if paged && let Some((conn, _)) = db.as_ref() {
            conn.execute_batch("COMMIT")?;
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
