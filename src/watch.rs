//! Foreground watcher. The on-disk catalog stays authoritative across CLI processes.
use super::*;
use notify::{
    Config, Event, EventKind, RecursiveMode, Watcher,
    event::{AccessKind, AccessMode},
};
use std::{
    collections::BTreeSet,
    io::Write,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(clap::Args)]
pub struct Args {
    /// Monitor an ordinary Markdown directory, including index.md, in a separate project catalog
    #[arg(long, value_name = "DIR")]
    pub(crate) markdown: Option<PathBuf>,
    /// Inspect the last indexed revision and prepared sizes without scanning source files
    #[arg(long,conflicts_with_all=["once","warm","debounce_ms"])]
    status: bool,
    /// Check timestamps and sizes once, then exit
    #[arg(long)]
    once: bool,
    /// At startup prepare path pages, title keys and up to 4 MiB of frequent BM25 postings.
    #[arg(long)]
    warm: bool,
    #[arg(long, value_enum, default_value = "project")]
    scope: Scope,
    /// Coalesce editor events in a bounded window
    #[arg(long,default_value_t=150,value_parser=clap::value_parser!(u64).range(10..=5000))]
    debounce_ms: u64,
}

// Read revision markers without opening a writer or traversing the bundle.
// These are recorded sizes, not an assertion that the filesystem is current.
fn status(root: &Path, cache: &Path, label: &str, format: Format) -> Result<serde_json::Value> {
    use rusqlite::{OptionalExtension, params};
    use serde_json::json;
    let missing = || json!({"kind":"status","scope":label,"indexed":false});
    if !cache.join("search.sqlite3").try_exists()? {
        return Ok(missing());
    }
    let mut db = store::reader(cache)?;
    let tx = db.transaction()?;
    let table = |name: &str| -> Result<bool> {
        Ok(tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?)",
            [name],
            |r| r.get(0),
        )?)
    };
    if !table("bundles_v2")? || !table("lengths_v1")? {
        return Ok(missing());
    }
    let row = tx
        .query_row(
            "SELECT b.id,b.revision,b.checked,length(l.packed)/12 FROM bundles_v2 b
         JOIN lengths_v1 l ON b.id=l.bundle AND b.revision=l.revision WHERE b.root=?",
            [format.key(root).as_ref()],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((bundle, revision, checked, docs)) = row else {
        return Ok(missing());
    };
    let titles = table("title_revisions_v2")? && titles::current(&tx, bundle, revision)?;
    let paths = path_index::current(&tx, bundle, revision)?.unwrap_or_default();
    let filters: i64 = if paths.pages > 0 && table("path_masks_v1")? {
        tx.query_row(
            "SELECT coalesce(sum(length(bits)),0) FROM path_masks_v1 WHERE bundle=?",
            [bundle],
            |r| r.get(0),
        )?
    } else {
        0
    };
    let prepared = if table("prepared_ready_v1")? && table("prepared_terms_v1")? {
        tx.query_row(
            "SELECT terms,bytes FROM prepared_ready_v1 WHERE bundle=? AND revision=?",
            params![bundle, revision],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        )
        .optional()?
    } else {
        None
    };
    let (terms, bytes) = prepared.unwrap_or_default();
    Ok(
        json!({"kind":"status","scope":label,"indexed":true,"revision":revision,"checked_unix":checked,
        "documents":docs,"titles_current":titles,"posting_revision_current":prepared.is_some(),
        "terms":terms,"posting_bytes":bytes,"path_pages":paths.pages,"path_bytes":paths.bytes,"path_filter_bytes":filters}),
    )
}

fn report(
    root: &Path,
    cache: &Path,
    label: &str,
    kind: &str,
    paths: Option<usize>,
    format: Format,
) -> Result<()> {
    let db = store::open(cache)?;
    let rev: i64 = db.query_row(
        "SELECT revision FROM bundles_v2 WHERE root=?",
        [format.key(root).as_ref()],
        |r| r.get(0),
    )?;
    let mut out = std::io::stdout().lock();
    writeln!(
        out,
        "{}",
        serde_json::json!({"kind":kind,"scope":label,"revision":rev,"paths":paths})
    )?;
    out.flush()?;
    Ok(())
}
fn check(root: &Path, cache: &Path, label: &str, kind: &str, format: Format) -> Result<()> {
    catalog::bundle_index(root, cache, false, false, format)?;
    report(root, cache, label, kind, None, format)
}

pub fn run(args: Args, local: PathBuf, global: PathBuf, cache: &Path) -> Result<()> {
    let (local, format) = if let Some(md) = args.markdown {
        ensure!(
            matches!(args.scope, Scope::Project),
            "--markdown is project-only"
        );
        (md, Format::Markdown)
    } else {
        (local, Format::Okf)
    };
    let mut roots = Vec::new();
    for (label, path, skip) in [
        ("project", local, matches!(args.scope, Scope::Global)),
        ("global", global, matches!(args.scope, Scope::Project)),
    ] {
        if skip || (matches!(args.scope, Scope::Both) && !path.exists()) {
            continue;
        }
        let root = path
            .canonicalize()
            .with_context(|| format!("missing {label} bundle"))?;
        ensure!(root.is_dir(), "invalid {label} bundle");
        if !roots.iter().any(|(_, p)| p == &root) {
            roots.push((label, root));
        }
    }
    ensure!(!roots.is_empty(), "no existing bundles");
    if args.status {
        for (label, root) in &roots {
            println!("{}", status(root, cache, label, format)?);
        }
        return Ok(());
    }
    if args.once {
        for (label, root) in &roots {
            if args.warm {
                println!("{}", postings::prepared::warm(root, cache, format, label)?);
            } else {
                check(root, cache, label, "checked", format)?;
            }
        }
        return Ok(());
    }
    let monitor = Monitor::open(roots, cache, format)?;
    for (label, root) in &monitor.roots {
        if args.warm {
            let mut info = postings::prepared::warm(root, cache, format, label)?;
            info["kind"] = serde_json::json!("ready");
            let mut out = std::io::stdout().lock();
            writeln!(out, "{info}")?;
            out.flush()?;
        } else {
            check(root, cache, label, "ready", format)?;
        }
    }
    loop {
        let batch = monitor.changes(Some(Duration::from_millis(args.debounce_ms)))?;
        monitor.apply(cache, batch, true)?;
    }
}

// Both front ends use the same bounded queue. The foreground command
// coalesces editor saves. A stdio client only drains notifications already
// received, so a request never sleeps through the debounce window.
struct Monitor {
    _watcher: notify::RecommendedWatcher,
    rx: mpsc::Receiver<notify::Result<Event>>,
    overflow: Arc<AtomicBool>,
    roots: Vec<(&'static str, PathBuf)>,
    cache_root: PathBuf,
    format: Format,
}
#[derive(Default)]
struct Batch {
    touched: BTreeSet<PathBuf>,
    full: bool,
    force: bool,
}
impl Monitor {
    fn open(roots: Vec<(&'static str, PathBuf)>, cache: &Path, format: Format) -> Result<Self> {
        // A custom cache can be inside the bundle. Never react to our own WAL writes.
        fs::create_dir_all(cache)?;
        let cache_root = cache.canonicalize()?;
        let (tx, rx) = mpsc::sync_channel(1024);
        let overflow = Arc::new(AtomicBool::new(false));
        let lost = overflow.clone();
        let mut watcher = notify::RecommendedWatcher::new(
            move |e: notify::Result<Event>| {
                if let Ok(event) = &e
                    && matches!(event.kind, EventKind::Access(_))
                    && !matches!(
                        event.kind,
                        EventKind::Access(AccessKind::Close(AccessMode::Write))
                    )
                {
                    return;
                }
                if tx.try_send(e).is_err() {
                    lost.store(true, Ordering::Release)
                }
            },
            Config::default().with_follow_symlinks(false),
        )?;
        for (_, root) in &roots {
            watcher.watch(root, RecursiveMode::Recursive)?;
        }

        Ok(Self {
            _watcher: watcher,
            rx,
            overflow,
            roots,
            cache_root,
            format,
        })
    }

    fn pending(&self) -> Result<Option<notify::Result<Event>>> {
        match self.rx.try_recv() {
            Ok(event) => Ok(Some(event)),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => anyhow::bail!("watcher disconnected"),
        }
    }
    fn changes(&self, debounce: Option<Duration>) -> Result<Batch> {
        let mut next = if debounce.is_some() {
            Some(self.rx.recv()?)
        } else {
            self.pending()?
        };
        let start = Instant::now();
        let mut set = Batch::default();
        let mut seen = 0;
        while let Some(message) = next {
            if let Ok(event) = message
                && !event.need_rescan()
                && !event.paths.is_empty()
            {
                let removed_directory = matches!(
                    event.kind,
                    EventKind::Remove(notify::event::RemoveKind::Folder)
                );
                for path in event.paths {
                    if !self.roots.iter().any(|(_,root)|path.strip_prefix(root).is_ok_and(|relative|
                       relative.components().all(|c|matches!(c,std::path::Component::Normal(name)
                           if !name.to_string_lossy().starts_with('.') && !self.format.generated(name))))) {continue}
                    let eligible = self.format.eligible(&path);
                    if !eligible
                        && path.parent() == Some(self.cache_root.as_path())
                        && path.file_name().is_some_and(|s| {
                            let n = s.to_string_lossy();
                            n.starts_with("search.sqlite3") || n.starts_with("remote.sqlite3")
                        })
                    {
                        continue;
                    }
                    if removed_directory || path.is_dir() || (!eligible && !path.exists()) {
                        set.full = true;
                    } else if eligible {
                        set.touched.insert(path);
                        if set.touched.len() > 1024 {
                            set.full = true;
                            set.force = true;
                            break;
                        }
                    }
                }
            } else {
                set.full = true;
                set.force = true;
            }
            seen += 1;
            if seen == 1024 || set.touched.len() > 1024 {
                set.full = true;
                break;
            }
            next = match debounce {
                Some(limit) => limit
                    .checked_sub(start.elapsed())
                    .and_then(|t| self.rx.recv_timeout(t).ok()),
                None => self.pending()?,
            };
        }
        set.force |= self.overflow.swap(false, Ordering::AcqRel);
        set.full |= set.force;
        Ok(set)
    }

    fn apply(&self, cache: &Path, batch: Batch, output: bool) -> Result<bool> {
        let mut full = batch.full;
        for (label, root) in &self.roots {
            let paths = batch
                .touched
                .iter()
                .filter(|p| p.starts_with(root))
                .cloned()
                .collect::<BTreeSet<_>>();
            if !batch.force && !paths.is_empty() {
                match catalog::delta(root, cache, &paths, self.format) {
                    Ok(n) if output && n > 0 => {
                        report(root, cache, label, "delta", Some(n), self.format)?
                    }
                    Ok(_) => {}
                    Err(e) => {
                        eprintln!("watch: {e}");
                        full = true;
                    }
                }
            }
            if full {
                catalog::bundle_index(root, cache, false, batch.force, self.format)?;
                if output {
                    report(root, cache, label, "reconciled", None, self.format)?;
                }
            }
        }
        Ok(full)
    }
}

// Lazily subscribe on the first request. The OS watcher is dropped at EOF.
// Do not use stable-index model or graph caches on a changing filesystem.
#[derive(Default)]
pub(crate) struct Live(Option<(Monitor, Instant)>);
impl Live {
    pub(crate) fn sync(&mut self, selection: postings::Selection<'_>) -> Result<()> {
        let cache = selection.cache;
        if self.0.is_none() {
            let mut roots = Vec::new();
            for (slot, dir) in selection.bundles()? {
                if !roots.iter().any(|(_, p)| p == &dir) {
                    roots.push((postings::PREFIXES[slot], dir));
                }
            }
            let monitor = Monitor::open(roots, cache, selection.format)?;
            // Subscribe before reconciling so events during startup are retained.
            monitor.apply(
                cache,
                Batch {
                    full: true,
                    ..Batch::default()
                },
                false,
            )?;
            store::observe(monitor.roots.iter().map(|(_, dir)| dir.clone()).collect());
            self.0 = Some((monitor, Instant::now()));
        }
        let (monitor, last) = self.0.as_mut().unwrap();
        let poll = || -> Result<bool> {
            let mut batch = monitor.changes(None)?;
            // A safety check for network filesystems and silent notifier failures.
            // Idle sessions perform no polling and keep no read transaction.
            batch.full |= last.elapsed() >= Duration::from_secs(300);
            if !batch.full && batch.touched.is_empty() {
                return Ok(false);
            }
            monitor.apply(cache, batch, false)
        };
        match poll() {
            Ok(true) => *last = Instant::now(),
            Ok(false) => {}
            Err(e) => {
                store::observe(Vec::new());
                self.0 = None;
                return Err(e);
            }
        }
        Ok(())
    }
}
