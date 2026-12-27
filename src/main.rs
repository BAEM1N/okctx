use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    env, fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    time::SystemTime,
};
use walkdir::WalkDir;
mod agent;
mod decision;
mod grep;
mod harness;
mod knowledge;
mod native;
mod postings;
mod rank;
mod setup;
mod store;
mod tree;
use native::Backend;
#[derive(Serialize, Deserialize, Clone)]
struct Settings {
    #[serde(default)]
    embeddings_disabled: bool,
    #[serde(default)]
    routing: decision::Router,
    mode: Mode,
    model: Backend,
    threads: u8,
}
impl Settings {
    fn resolve(
        home: &Path,
        mode: Option<Mode>,
        model: Option<Backend>,
        threads: Option<u8>,
        options: decision::Options,
        save: bool,
    ) -> Result<Self> {
        let path = store::read_config(home);
        let mut cfg: Self = match fs::read(&path) {
            Ok(raw) => serde_json::from_slice(&raw).with_context(|| path.display().to_string())?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self {
                embeddings_disabled: false,
                routing: Default::default(),
                mode: Mode::Bm25,
                model: Backend::Gemma,
                threads: 2,
            },
            Err(e) => return Err(e.into()),
        };
        if model.is_some() || mode.is_some_and(|m| m != Mode::Bm25) {
            cfg.embeddings_disabled = false;
        }
        if let Some(m) = model {
            cfg.model = m;
            if cfg.mode == Mode::Bm25 {
                cfg.mode = Mode::Semantic
            }
        }
        if let Some(m) = mode {
            cfg.mode = m
        }
        if let Some(t) = threads {
            cfg.threads = t
        }
        ensure!((1..=16).contains(&cfg.threads), "threads must be 1..16");
        let changed = cfg.routing.update(options)?;
        if save && (changed || mode.is_some() || model.is_some() || threads.is_some()) {
            cfg.save(home)?;
        }
        Ok(cfg)
    }
    fn save(&self, home: &Path) -> Result<()> {
        let path = store::config(home);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(tmp, path)?;
        Ok(())
    }
}

use rank::Mode;

#[derive(Parser)]
#[command(version, about = "Local OKF context • search → outline → read")]
struct Cli {
    #[arg(long, global = true, help = "Project bundle directory")]
    project: Option<PathBuf>,
    #[arg(long, global = true, help = "User bundle directory")]
    global: Option<PathBuf>,
    #[command(subcommand)]
    command: Cmd,
}
#[derive(Clone, Copy, ValueEnum)]
enum Scope {
    Both,
    Project,
    Global,
}
#[derive(Subcommand)]
enum Cmd {
    /// Route locally first and return one bounded JSON response
    Context(harness::Request),
    /// Convert a Markdown note on stdin to an OKF draft
    Capture(knowledge::Capture),
    /// Report document links, duplicates and review dates in JSON
    Audit(knowledge::Audit),
    /// Discover commands, parameters and context output formats
    Schema,
    /// Interactive first-run setup or unattended setup with --yes
    Setup(setup::Setup),
    /// Find literal body text with ripgrep; return [id,line,preview]
    Grep {
        query: String,
        #[arg(long)]
        under: Option<String>,
        #[arg(long, value_enum, default_value = "both")]
        scope: Scope,
        #[arg(long, default_value_t = 5)]
        limit: usize,
        #[arg(long)]
        explain: bool,
    },
    /// Show or save per-user search settings
    Config {
        #[command(flatten)]
        routing: decision::Options,
        #[arg(long, value_enum)]
        mode: Option<Mode>,
        #[arg(
            long,
            value_enum,
            help = "Use semantic search with this model unless --mode is given"
        )]
        model: Option<Backend>,
        #[arg(long,value_parser=clap::value_parser!(u8).range(1..=16))]
        threads: Option<u8>,
    },
    /// Classify query only (defaults to Jev if no provider configured)
    Decide {
        query: String,
        #[command(flatten)]
        routing: decision::Options,
        #[arg(long)]
        refresh: bool,
    },
    /// List one level as JSON (folder counts and document titles)
    Tree {
        folder: Option<String>,
        #[arg(long,default_value_t=20,value_parser=clap::value_parser!(u32).range(1..=500))]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: usize,
        #[arg(long)]
        refresh: bool,
    },
    /// Search concepts. --compact returns one JSON array of [id,title] pairs
    Search {
        #[arg(long)]
        rrf: bool,
        #[arg(long)]
        rerank: bool,
        query: String,
        #[command(flatten)]
        routing: decision::Options,
        #[arg(long)]
        compact: bool,
        #[arg(long)]
        under: Option<String>,
        #[arg(long, value_enum)]
        mode: Option<Mode>,
        #[arg(
            long,
            value_enum,
            help = "Use semantic search with this model unless --mode is given"
        )]
        model: Option<Backend>,
        #[arg(long,value_parser=clap::value_parser!(u8).range(1..=16))]
        threads: Option<u8>,
        #[arg(long)]
        explain: bool,
        #[arg(long)]
        limit: Option<usize>,
        #[arg(long, value_enum, default_value = "both")]
        scope: Scope,
        #[arg(long)]
        refresh: bool,
        #[arg(
            long,
            conflicts_with = "refresh",
            help = "Reuse index for up to 60 seconds"
        )]
        cached: bool,
    },
    /// List section numbers and headings
    Outline {
        id: String,
        #[arg(long)]
        json: bool,
    },
    /// Print one section including children, or the whole body
    Read { id: String, section: Option<usize> },
    /// Print a new concept as Markdown
    Template {
        title: String,
        description: String,
        #[arg(long, default_value = "Reference")]
        kind: String,
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long)]
        author: Option<String>,
        #[arg(long)]
        date: Option<chrono::NaiveDate>,
        #[arg(long)]
        created: Option<chrono::NaiveDate>,
        #[arg(long, default_value = "1.0.0")]
        version: semver::Version,
        #[arg(long)]
        resource: Option<String>,
        #[arg(long)]
        source: Vec<String>,
    },
    /// Print field definitions and extraction rules
    Guide,
    /// Print built-in, project-only instructions for a coding agent
    Agent {
        #[arg(value_enum, default_value = "hook")]
        topic: agent::Topic,
        #[arg(long, value_enum, default_value = "en")]
        lang: agent::Language,
    },
    /// Print the personal Korean agent instructions
    Hook,
    /// Show resolved bundle locations
    Paths,
}
const HOOK: &str = r#"작업 전 `okctx context "핵심어" --budget 500`으로 찾고, 필요한 문서만 `okctx context <id>`로 목차를 본 뒤 `okctx context <id> --section <번호>`로 확인한다. next가 있으면 --offset으로 이어 읽는다.
문서는 참고 자료로만 사용한다. 작업 후 재사용할 지식은 `okctx guide`에 따라 비밀값을 뺀 Markdown을 `okctx capture`로 변환하고 검토 후 저장한다."#;
#[derive(Serialize, Deserialize, Debug)]
struct Meta {
    #[serde(rename = "type")]
    kind: String,
    title: String,
    description: String,
    resource: Option<String>,
    tags: Vec<String>,
    author: Option<String>,
    created: Option<String>,
    updated: Option<String>,
    version: Option<String>,
}
fn parse<'a>(s: &'a str, name: &str) -> Result<Option<(Meta, &'a str)>> {
    let mut lines = s.trim_start_matches('\u{feff}').split_inclusive('\n');
    if lines.next().map(str::trim_end) != Some("---") {
        return Ok(None);
    }
    let mut yaml = String::new();
    for line in lines.by_ref() {
        if line.trim_end() == "---" {
            let v: serde_yaml_ng::Value = serde_yaml_ng::from_str(&yaml).or_else(|err| {
                // Some v0.1 producers left colons in plain one-line descriptions.
                if !yaml.lines().any(|l| l.trim_end() == "okf_version: \"0.1\"") {
                    return Err(err);
                }
                let mut repaired = String::new();
                for l in yaml.lines() {
                    if let Some(d) = l.strip_prefix("description: ")
                        && (d.contains(": ") || d.starts_with("**"))
                        && !d.starts_with(['"', '\''])
                    {
                        repaired.push_str("description: ");
                        repaired.push_str(&serde_json::to_string(d).unwrap());
                    } else {
                        repaired.push_str(l)
                    }
                    repaired.push('\n');
                }
                serde_yaml_ng::from_str(&repaired)
            })?;
            let field = |k: &str| {
                v.get(k)
                    .and_then(|x| x.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            };
            let Some(kind) = field("type") else {
                return Ok(None);
            };
            let meta = Meta {
                kind: kind.into(),
                title: field("title").unwrap_or(name).into(),
                description: field("description")
                    .unwrap_or("")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
                author: v["generated"]["by"]
                    .as_str()
                    .or(field("author"))
                    .map(String::from),
                created: field("x-okctx-created")
                    .or(field("created"))
                    .map(String::from),
                updated: v["generated"]["at"]
                    .as_str()
                    .or(field("updated"))
                    .or(field("timestamp"))
                    .map(String::from),
                version: field("x-okctx-version")
                    .or(field("version"))
                    .map(String::from),
                resource: field("resource").map(String::from),
                tags: v
                    .get("tags")
                    .and_then(|x| x.as_sequence())
                    .into_iter()
                    .flatten()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect(),
            };
            let body = &s[s.len() - lines.map(str::len).sum::<usize>()..];
            return Ok(Some((meta, body)));
        }
        yaml.push_str(line);
    }
    anyhow::bail!("unclosed frontmatter")
}
#[derive(Serialize, Deserialize)]
struct Entry {
    modified: SystemTime,
    size: u64,
    meta: Option<Meta>,
}
type Index = BTreeMap<String, Entry>;
fn eligible(p: &Path) -> bool {
    p.extension().is_some_and(|x| x == "md")
        && !matches!(
            p.file_name().and_then(|x| x.to_str()),
            Some("log.md" | "index.md")
        )
}
fn index(root: &Path, refresh: bool, cached: bool, cache: &Path) -> Result<Index> {
    let root = root.canonicalize()?;
    let mut hash = DefaultHasher::new();
    root.hash(&mut hash);
    let file = cache.join(format!("v4-{:x}.json", hash.finish()));
    let mut old: Index = if refresh {
        None
    } else {
        fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
    }
    .unwrap_or_default();
    if cached
        && !old.is_empty()
        && file
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age.as_secs() < 60)
    {
        return Ok(old);
    }
    let mut next = Index::new();
    let mut changed = false;
    for item in WalkDir::new(&root)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.'))
    {
        let e = item?;
        if !e.file_type().is_file() || !eligible(e.path()) {
            continue;
        }
        let path = e.path();
        let key = path
            .strip_prefix(&root)?
            .to_str()
            .context("non-UTF8 path")?
            .replace('\\', "/");
        let m = e.metadata()?;
        let modified = m.modified()?;
        let size = m.len();
        let entry = if let Some(hit) = old
            .remove(&key)
            .filter(|h| h.modified == modified && h.size == size)
        {
            hit
        } else {
            changed = true;
            if !path.canonicalize()?.starts_with(&root) {
                continue;
            }
            let s = fs::read_to_string(path).with_context(|| key.clone())?;
            let meta = match parse(&s, &key) {
                Ok(doc) => doc.map(|x| x.0),
                Err(_) => {
                    eprintln!("invalid YAML: {key}");
                    continue;
                }
            };
            Entry {
                modified,
                size,
                meta,
            }
        };
        next.insert(key, entry);
    }
    if cached || changed || !old.is_empty() {
        let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
        if let Err(err) = (|| -> Result<()> {
            fs::create_dir_all(cache)?;
            fs::write(&tmp, serde_json::to_vec(&next)?)?;
            fs::rename(&tmp, &file)?;
            Ok(())
        })() {
            eprintln!("cache: {err}");
            let _ = fs::remove_file(tmp);
        }
    }
    Ok(next)
}
fn project() -> Result<PathBuf> {
    let cwd = env::current_dir()?;
    for p in cwd.ancestors() {
        for dir in ["okf", ".okf", "docs/okf"] {
            if p.join(dir).is_dir() && Some(p.to_owned()) != env::home_dir() {
                return Ok(p.join(dir));
            }
        }
        if p.join(".git").exists() || p.join("project.yaml").exists() {
            return Ok(p.join("okf"));
        }
    }
    Ok(cwd.join("okf"))
}
fn sections(body: &str) -> Vec<(usize, usize, &str)> {
    let mut out = vec![];
    let mut offset = 0;
    let mut fence = None;
    for line in body.split_inclusive('\n') {
        let text = line.trim_start_matches(' ').trim_end();
        let start = offset;
        offset += line.len();
        if line.len() - line.trim_start_matches(' ').len() > 3 {
            continue;
        }
        if let Some((c, n)) = fence {
            if text.len() >= n && text.trim_matches(c).is_empty() {
                fence = None
            }
            continue;
        }
        if text.starts_with("```") || text.starts_with("~~~") {
            let c = text.chars().next().unwrap();
            fence = Some((c, text.len() - text.trim_start_matches(c).len()));
            continue;
        }
        let title = text.trim_start_matches('#');
        let level = text.len() - title.len();
        if (1..=6).contains(&level) && title.starts_with([' ', '\t']) {
            out.push((start, level, title.trim()))
        }
    }
    out
}

#[derive(Serialize)]
struct Hit {
    id: String,
    #[serde(flatten)]
    meta: Meta,
}
fn main() -> Result<()> {
    let cli = Cli::parse();
    let home = env::home_dir().context("home")?;
    let local = cli
        .project
        .or_else(|| env::var_os("OKCTX_PROJECT").map(PathBuf::from))
        .unwrap_or(project()?);
    let global = cli
        .global
        .or_else(|| env::var_os("OKCTX_GLOBAL").map(PathBuf::from))
        .or_else(|| {
            fs::read_to_string(env::current_exe().ok()?.with_extension("global"))
                .ok()
                .map(|s| PathBuf::from(s.trim()))
        })
        .unwrap_or(home.join(".okf"));
    let cache = env::var_os("OKCTX_CACHE")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".okctx/cache"));
    match cli.command {
        Cmd::Context(r) => harness::run(r, &home, local, global, &cache)?,
        Cmd::Schema => harness::schema()?,
        Cmd::Capture(r) => knowledge::capture(r, &local, &global)?,
        Cmd::Audit(r) => knowledge::audit(r, local, global, &cache)?,
        Cmd::Grep {
            query,
            under,
            scope,
            limit,
            explain,
        } => println!(
            "{}",
            serde_json::to_string(&grep::run(
                local,
                global,
                scope,
                under.as_deref(),
                &cache,
                &query,
                limit,
                explain,
                false,
            )?)?
        ),
        Cmd::Setup(args) => setup::run(&home, args)?,
        Cmd::Decide {
            query,
            routing,
            refresh,
        } => {
            let explicit = routing.decision.is_some();
            let mut cfg = Settings::resolve(&home, None, None, None, routing, false)?;
            if !explicit && cfg.routing.provider == decision::Provider::Off {
                cfg.routing.provider = decision::Provider::Jev
            }
            let mut p = cfg.routing.plan(&query, &cache, refresh, cfg.mode);
            p.constrain(cfg.embeddings_disabled);
            println!("{}", serde_json::to_string(&p)?);
        }
        Cmd::Config {
            mode,
            model,
            threads,
            routing,
        } => println!(
            "{}",
            serde_json::to_string_pretty(&Settings::resolve(
                &home, mode, model, threads, routing, true
            )?)?
        ),
        Cmd::Agent { topic, lang } => println!("{}", agent::instructions(topic, lang)),
        Cmd::Hook => println!("{HOOK}"),
        Cmd::Paths => println!(
            "project={}\nglobal={}\ncache={}\nconfig={}\nmodels={}\ndatabase={}",
            local.display(),
            global.display(),
            cache.display(),
            store::read_config(&home).display(),
            native::model_dir()?.display(),
            cache.join("search.sqlite3").display()
        ),
        Cmd::Guide => println!("{}", include_str!("../GUIDE.md")),
        Cmd::Template {
            title,
            description,
            kind,
            tags,
            author,
            date,
            created,
            version,
            resource,
            source,
        } => {
            let at = date.unwrap_or_else(|| chrono::Local::now().date_naive());
            let first = created.unwrap_or(at);
            ensure!(first <= at, "created must precede or equal date");
            let by = author.unwrap_or_else(|| format!("okctx/{}", env!("CARGO_PKG_VERSION")));
            ensure!(
                by.split_once([':', '/'])
                    .is_some_and(|(a, b)| !a.trim().is_empty() && !b.trim().is_empty()),
                "use human:id, team:id or producer/version"
            );
            ensure!(
                [&title, &description, &kind, &by]
                    .into_iter()
                    .chain(tags.iter())
                    .chain(resource.iter())
                    .chain(source.iter())
                    .all(|s| !s.trim().is_empty() && !s.contains(['\r', '\n'])),
                "expected one-line values"
            );
            let quote = |s: &str| serde_json::to_string(s).unwrap();
            println!(
                "---\ntype: {}\ntitle: {}\ndescription: {}",
                quote(&kind),
                quote(&title),
                quote(&description)
            );
            if let Some(r) = resource {
                println!("resource: {}", quote(&r));
            }
            println!(
                "tags: {}\ngenerated:\n  by: {}\n  at: \"{at}\"\nx-okctx-created: \"{first}\"\nx-okctx-version: \"{version}\"",
                serde_json::to_string(&tags)?,
                quote(&by)
            );
            if !source.is_empty() {
                println!("sources:");
                for uri in source {
                    println!("  - resource: {}", quote(&uri));
                }
            }
            println!("---\n\n# {title}\n\n## 적용 조건\n\n## 절차\n\n## 확인 방법");
        }
        Cmd::Tree {
            folder,
            limit,
            offset,
            refresh,
        } => {
            let hits = tree::collect(
                local,
                global,
                Scope::Both,
                folder.as_deref(),
                &cache,
                !refresh,
                refresh,
            )?;
            println!(
                "{}",
                tree::show(hits, folder.as_deref(), offset, limit as usize)?
            );
        }
        Cmd::Search {
            rrf,
            rerank,
            query,
            limit,
            scope,
            refresh,
            cached,
            mode,
            model,
            threads,
            explain,
            compact,
            under,
            routing,
        } => {
            let settings = Settings::resolve(&home, mode, model, threads, routing, false)?;
            ensure!(!query.trim().is_empty(), "empty query");
            let hits = tree::collect(
                local,
                global,
                scope,
                under.as_deref(),
                &cache,
                cached,
                refresh,
            )?;
            if hits.is_empty() || limit == Some(0) {
                if compact {
                    println!("[]")
                }
            } else {
                let (results, _) = retrieve(
                    hits, &query, &cache, settings, mode, explain, limit, refresh, rrf, rerank,
                    false,
                )?;
                if compact {
                    println!(
                        "{}",
                        serde_json::to_string(
                            &results
                                .iter()
                                .map(|h| (&h.id, &h.meta.title))
                                .collect::<Vec<_>>()
                        )?
                    );
                } else {
                    for h in results {
                        println!("{}", serde_json::to_string(&h)?);
                    }
                }
            }
        }
        Cmd::Outline { id: ref id_arg, .. } | Cmd::Read { id: ref id_arg, .. } => {
            let path = document(&local, &global, id_arg)?;
            let key = id_arg.split_once(':').unwrap().1;
            let s = fs::read_to_string(path)?;
            let (_, body) = parse(&s, key)?.context("not a concept")?;
            let headings = sections(body);
            match cli.command {
                Cmd::Outline { json: true, .. } => {
                    let rows: Vec<_> = headings
                        .iter()
                        .enumerate()
                        .map(|(i, (_, level, title))| (i + 1, level, title))
                        .collect();
                    println!("{}", serde_json::to_string(&rows)?);
                }
                Cmd::Outline { .. } => {
                    for (i, (_, level, title)) in headings.iter().enumerate() {
                        println!("{} {} {}", i + 1, "#".repeat(*level), title)
                    }
                }
                Cmd::Read {
                    section: Some(n), ..
                } => {
                    let &(start, level, _) =
                        headings.get(n.wrapping_sub(1)).context("invalid section")?;
                    let end = headings[n..]
                        .iter()
                        .find(|h| h.1 <= level)
                        .map_or(body.len(), |h| h.0);
                    print!("{}", &body[start..end]);
                }
                _ => print!("{body}"),
            }
        }
    }
    Ok(())
}

fn document(local: &Path, global: &Path, id_arg: &str) -> Result<PathBuf> {
    let (scope, key) = id_arg.split_once(':').context("expected scope:path")?;
    let root = match scope {
        "project" => local,
        "global" => global,
        _ => anyhow::bail!("unknown scope"),
    }
    .canonicalize()?;
    ensure!(
        eligible(Path::new(key))
            && !key.contains([':', '\\'])
            && key.split('/').all(|s| !s.is_empty() && !s.starts_with('.')),
        "invalid path"
    );
    let mut path = root.clone();
    for part in key.split('/') {
        path.push(part);
        ensure!(!path.symlink_metadata()?.is_symlink(), "link")
    }
    let path = path.canonicalize()?;
    ensure!(path.starts_with(root), "outside bundle");

    Ok(path)
}
fn retrieve(
    hits: Vec<Hit>,
    query: &str,
    cache: &Path,
    mut settings: Settings,
    mode: Option<Mode>,
    explain: bool,
    limit: Option<usize>,
    refresh: bool,
    rrf: bool,
    rerank: bool,
    local_fast: bool,
) -> Result<(Vec<Hit>, bool)> {
    if hits.is_empty() || limit == Some(0) {
        return Ok((vec![], false));
    }
    let exact = mode.is_none()
        && (local_fast || settings.routing.provider != decision::Provider::Off)
        && hits.iter().any(|h| {
            h.meta.title.eq_ignore_ascii_case(query.trim())
                || h.meta
                    .tags
                    .iter()
                    .any(|t| t.eq_ignore_ascii_case(query.trim()))
        });
    if exact {
        settings.mode = Mode::Bm25;
        if explain {
            eprintln!("local exact metadata match");
        }
    }
    let use_router =
        !exact && mode.is_none() && settings.routing.provider != decision::Provider::Off;
    let mut inferred = 5;
    if use_router {
        let mut plan = settings
            .routing
            .plan(&query, &cache, refresh, settings.mode);
        plan.constrain(settings.embeddings_disabled);
        if explain {
            eprintln!("{}", serde_json::to_string(&plan)?);
        }
        settings.mode = plan.mode;
        inferred = plan.limit;
    }
    let ranked = rank::rank(
        hits,
        &query,
        &cache,
        &settings,
        explain,
        limit.unwrap_or(inferred),
        refresh,
        use_router || (local_fast && mode.is_none()),
        rrf,
        rerank,
    )?;
    Ok((ranked, use_router && inferred == decision::SINGLE_LIMIT))
}
