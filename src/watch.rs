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
    /// Check timestamps and sizes once, then exit
    #[arg(long)]
    once: bool,
    /// Prepare path pages, title keys and up to 4 MiB of frequent BM25 postings. Use with --once.
    #[arg(long, requires = "once")]
    warm: bool,
    #[arg(long, value_enum, default_value = "project")]
    scope: Scope,
    /// Coalesce editor events in a bounded window
    #[arg(long,default_value_t=150,value_parser=clap::value_parser!(u64).range(10..=5000))]
    debounce_ms: u64,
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
    for (label, root) in &roots {
        check(root, cache, label, "ready", format)?;
    }
    loop {
        let mut next = rx.recv()?;
        let start = Instant::now();
        let mut touched = BTreeSet::new();
        let mut full = false;
        loop {
            match next {
                Ok(event) if !event.need_rescan() && !event.paths.is_empty() => {
                    for path in event.paths {
                        if !roots.iter().any(|(_, root)| {
                            path.strip_prefix(root).is_ok_and(|relative| {
                                relative.components().all(|c| {
                                    matches!(c,std::path::Component::Normal(name)
                            if !name.to_string_lossy().starts_with('.') && !format.generated(name))
                                })
                            })
                        }) {
                            continue;
                        }
                        if path.parent() == Some(cache_root.as_path())
                            && path
                                .file_name()
                                .is_some_and(|s| s.to_string_lossy().starts_with("search.sqlite3"))
                            && !format.eligible(&path)
                        {
                            continue;
                        }
                        if path.is_dir() || (!format.eligible(&path) && !path.exists()) {
                            full = true
                        } else if format.eligible(&path) {
                            touched.insert(path);
                        }
                    }
                }
                _ => full = true,
            }
            if touched.len() > 1024 {
                full = true;
                break;
            }
            let Some(wait) = Duration::from_millis(args.debounce_ms).checked_sub(start.elapsed())
            else {
                break;
            };
            match rx.recv_timeout(wait) {
                Ok(event) => next = event,
                Err(_) => break,
            }
        }
        full |= overflow.swap(false, Ordering::AcqRel);
        for (label, root) in &roots {
            let paths = touched
                .iter()
                .filter(|p| p.starts_with(root))
                .cloned()
                .collect::<BTreeSet<_>>();
            if !paths.is_empty() {
                match catalog::delta(root, cache, &paths, format) {
                    Ok(n) if n > 0 => report(root, cache, label, "delta", Some(n), format)?,
                    Ok(_) => {}
                    Err(e) => {
                        eprintln!("watch: {e}");
                        full = true;
                    }
                }
            }
            if full {
                check(root, cache, label, "reconciled", format)?;
            }
        }
    }
}
