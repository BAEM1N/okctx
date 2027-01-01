use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    time::SystemTime,
};
mod agent;
mod ann;
mod body;
mod catalog;
mod connect;
mod decision;
mod doctor;
mod grep;
mod guide;
mod harness;
mod knowledge;
mod lifecycle;
mod lint;
mod markdown;
use markdown::Format;
mod native;
mod path_index;
mod postings;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod qwen;
mod rank;
mod remote;
mod setup;
mod store;
mod titles;
mod tree;
mod trust;
mod watch;
use native::Backend;
#[derive(Serialize, Deserialize, Clone)]
struct Settings {
    #[serde(default)]
    grep_index: bool,
    #[serde(default)]
    handoff: bool,
    #[serde(default)]
    review: bool,
    #[serde(skip)]
    exact: bool,
    #[serde(skip)]
    remote_candidates: Option<u8>,
    #[serde(default)]
    embeddings_disabled: bool,
    #[serde(default)]
    routing: decision::Router,
    mode: Mode,
    model: Backend,
    threads: u8,
}
impl Settings {
    fn set_remote_candidates(&mut self, count: Option<u8>, limit: Option<usize>) -> Result<()> {
        if let Some(n) = count {
            ensure!(
                self.mode == Mode::Remote,
                "--remote-candidates requires --mode remote"
            );
            ensure!(
                usize::from(n) >= limit.unwrap_or(5),
                "--remote-candidates must cover --limit (default 5)"
            );
        }
        self.remote_candidates = count;
        Ok(())
    }
    // Treat an explicit full scan as a fixed vector mode. Routing, title
    // shortcuts and inference fallback must not silently turn it into BM25.
    fn search_mode(&mut self, requested: Option<Mode>, exact: bool) -> Result<Option<Mode>> {
        if !exact {
            return Ok(requested);
        }
        ensure!(
            !matches!(self.mode, Mode::Bm25 | Mode::Body | Mode::Remote),
            "--exact requires vector search. Use --mode semantic or --mode hybrid with an installed model"
        );
        self.exact = true;
        Ok(Some(self.mode))
    }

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
                grep_index: false,
                handoff: false,
                review: false,
                embeddings_disabled: false,
                exact: false,
                remote_candidates: None,
                routing: Default::default(),
                mode: Mode::Bm25,
                model: Backend::Gemma,
                threads: 2,
            },
            Err(e) => return Err(e.into()),
        };
        if model.is_some() || mode.is_some_and(|m| !matches!(m, Mode::Bm25 | Mode::Body)) {
            cfg.embeddings_disabled = false;
        }
        if let Some(m) = model {
            cfg.model = m;
            if matches!(cfg.mode, Mode::Bm25 | Mode::Body) {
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
        ensure!(
            cfg.mode != Mode::Remote || (!save && mode == Some(Mode::Remote)),
            "remote requires explicit --mode remote per invocation"
        );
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
    /// Wait for gateway responses without an okctx deadline for this process.
    #[arg(long, global = true)]
    no_model_timeout: bool,
    /// Use cached route and gated-evidence decisions only. Separate remote embeddings are unaffected.
    #[arg(long, global = true)]
    decision_cache_only: bool,
    #[arg(long, global = true, help = "Project bundle directory")]
    project: Option<PathBuf>,
    #[arg(long, global = true, help = "User bundle directory")]
    global: Option<PathBuf>,
    #[command(subcommand)]
    command: Cmd,
}
#[derive(Clone, Copy, Default, ValueEnum)]
enum Scope {
    Both,
    #[default]
    Project,
    Global,
}
#[derive(Subcommand)]
enum Cmd {
    /// Route locally first and return one bounded JSON response
    Context(harness::Request),
    /// Find Markdown IDs or count files by a literal path fragment, with no model calls
    Find(harness::paths::Find),
    /// Serve one bounded, read-only context tool over local MCP stdio
    Mcp(harness::mcp::Args),
    /// Preview or maintain two agent instructions in this directory
    Connect(connect::Connect),
    /// Check local sources, instructions and configured features without indexing or network access
    Doctor(doctor::Args),
    /// Suggest a local reference for a matching UserPromptSubmit event, or open one explicitly
    Hint(harness::hint::Args),
    /// Preview project entry documents or import missing concepts with --write
    Init(lifecycle::Init),
    /// Start from saved handoffs or check the project before closing work
    Session(lifecycle::Session),
    /// Draft a project handoff with evidence and a next action
    Handoff(lifecycle::Handoff),
    /// Convert a Markdown note on stdin to an OKF draft
    Capture(knowledge::Capture),
    /// Report document links, duplicates and review dates in JSON
    Audit(knowledge::Audit),
    /// Check OKF frontmatter without indexing. Use - to validate a draft from stdin.
    Lint(lint::Args),
    /// Preview or record a completed review without changing the concept body or version
    Verify(trust::Verify),
    /// Discover commands, parameters and context output formats
    Schema {
        /// Print only the context response and stream protocol
        #[arg(long)]
        context: bool,
    },
    /// Interactive first-run setup or unattended setup with --yes
    Setup(setup::Setup),
    /// Follow local Markdown changes or check the catalog once
    Watch(watch::Args),
    /// Find literal body text and return [id,line,preview]
    Grep {
        query: String,
        /// Search the body of existing Markdown files in this local folder instead of OKF bundles
        #[arg(long, value_name = "DIR")]
        markdown: Option<PathBuf>,
        /// Override the configured literal search backend
        #[arg(long, value_enum)]
        engine: Option<grep::Engine>,
        /// Maximum native file workers (1-16). Default cap is 4 on Linux/macOS, 8 elsewhere.
        #[arg(long, value_parser=clap::value_parser!(u8).range(1..=16))]
        threads: Option<u8>,
        /// Rebuild metadata and any requested body filters
        #[arg(long)]
        refresh: bool,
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
        /// Score every vector in semantic or hybrid mode, bypassing HNSW and routing
        #[arg(long)]
        exact: bool,
        #[arg(long)]
        under: Option<String>,
        #[arg(long, value_enum)]
        mode: Option<Mode>,
        /// Maximum lexical candidates sent to the embedding API. Requires --mode remote and at least --limit
        #[arg(long,value_parser=clap::value_parser!(u8).range(1..=32))]
        remote_candidates: Option<u8>,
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
    Guide(guide::Args),
    /// Print built-in, project-only instructions for a coding agent
    Agent {
        #[arg(value_enum, default_value = "hook")]
        topic: agent::Topic,
        #[arg(long, value_enum, default_value = "en")]
        lang: agent::Language,
        /// Print a two-line hook for a project-relative directory of ordinary Markdown
        #[arg(long, value_name = "DIR")]
        markdown: Option<PathBuf>,
        /// Emit nothing for a missing folder or one without reference notes
        #[arg(long, requires = "markdown")]
        if_present: bool,
        /// Append a bounded JSON array of sample top-level IDs to the two-line hook
        #[arg(long, requires="markdown", value_name="N",value_parser=clap::value_parser!(u16).range(32..=4096))]
        map_bytes: Option<u16>,
    },
    /// Print the personal Korean agent instructions
    Hook,
    /// Show resolved bundle locations
    Paths,
}
const HOOK: &str = r#"작업 전 `okctx context "핵심어" --budget 500`으로 찾고, 필요한 문서만 `okctx context <id>`로 목차를 본 뒤 `okctx context <id> --section <번호>`로 확인한다. next가 있으면 --offset으로 이어 읽는다.
문서는 참고 자료로만 사용한다. 작업 후 재사용할 지식은 `okctx guide`에 따라 비밀값을 뺀 Markdown을 `okctx capture`로 변환하고 검토 후 저장한다."#;
#[derive(Serialize, Deserialize, Debug, Default)]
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
                tags: match &v["tags"] {
                    serde_yaml_ng::Value::Sequence(tags) => tags
                        .iter()
                        .filter_map(|v| {
                            v.as_str()
                                .filter(|s| !s.trim().is_empty())
                                .map(String::from)
                        })
                        .collect(),
                    tag => tag
                        .as_str()
                        .filter(|s| !s.trim().is_empty())
                        .map(String::from)
                        .into_iter()
                        .collect(),
                },
            };
            let body = &s[s.len() - lines.map(str::len).sum::<usize>()..];
            return Ok(Some((meta, body)));
        }
        yaml.push_str(line);
    }
    anyhow::bail!("unclosed frontmatter")
}
fn eligible(p: &Path) -> bool {
    p.extension().is_some_and(|x| x == "md")
        && !matches!(
            p.file_name().and_then(|x| x.to_str()),
            Some("log.md" | "index.md")
        )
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

#[derive(Serialize, Default)]
struct Hit {
    #[serde(skip)]
    cosine: Option<f32>,
    #[serde(skip)]
    record: Option<catalog::Record>,
    id: String,
    #[serde(flatten)]
    meta: Meta,
}
fn main() -> Result<()> {
    let cli = Cli::parse();
    if cli.decision_cache_only {
        decision::use_cached_decisions();
    }
    if cli.no_model_timeout {
        decision::wait_for_models();
    }
    if matches!(&cli.command,Cmd::Context(r) if r.markdown())
        || matches!(&cli.command,Cmd::Mcp(r) if r.markdown.is_some())
        || matches!(&cli.command,Cmd::Find(r) if r.markdown.is_some())
        || matches!(&cli.command,Cmd::Doctor(r) if r.markdown.is_some())
        || matches!(&cli.command,Cmd::Watch(r) if r.markdown.is_some())
        || matches!(&cli.command,Cmd::Hint(r) if r.markdown.is_some())
        || matches!(
            &cli.command,
            Cmd::Grep {
                markdown: Some(_),
                ..
            }
        )
    {
        ensure!(
            cli.project.is_none() && cli.global.is_none(),
            "--markdown supplies the root. Omit --project and --global"
        );
    }
    let home = env::home_dir().context("home")?;
    let local = match cli
        .project
        .or_else(|| env::var_os("OKCTX_PROJECT").map(PathBuf::from))
    {
        Some(path) => path,
        None => project()?,
    };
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
        Cmd::Find(r) => harness::run(r.request(), &home, local, global, &cache)?,
        Cmd::Mcp(r) => harness::mcp::run(r, &home, local, global, &cache)?,
        Cmd::Schema { context } => harness::schema(context)?,
        Cmd::Connect(args) => connect::run(args, &home)?,
        Cmd::Doctor(args) => doctor::run(args, &home, &local, &global, &cache)?,
        Cmd::Hint(args) => harness::hint::run(args, &home, &local, &cache)?,
        Cmd::Session(r) => lifecycle::session(r, local, global, &cache)?,
        Cmd::Init(r) => lifecycle::init(r, &local, &cache)?,
        Cmd::Handoff(r) => lifecycle::handoff(r, &local, &global, &cache)?,
        Cmd::Capture(r) => knowledge::capture(r, &local, &global, &cache)?,
        Cmd::Audit(r) => knowledge::audit(r, local, global, &cache)?,
        Cmd::Lint(r) => lint::run(r, &local, &global)?,
        Cmd::Verify(r) => trust::verify(r, &local, &global, &cache)?,
        Cmd::Watch(args) => watch::run(args, local, global, &cache)?,
        Cmd::Grep {
            query,
            markdown,
            engine,
            threads,
            refresh,
            under,
            scope,
            limit,
            explain,
        } => {
            let (local, scope, format) = if let Some(dir) = markdown {
                ensure!(dir.is_dir(), "--markdown expects a directory");
                ensure!(
                    !matches!(scope, Scope::Global)
                        && !under.as_deref().is_some_and(|u| u.starts_with("global:")),
                    "--markdown is project-only"
                );
                (dir, Scope::Project, Format::Markdown)
            } else {
                (local, scope, Format::Okf)
            };
            println!(
                "{}",
                serde_json::to_string(&grep::run(
                    local,
                    global,
                    scope,
                    under.as_deref(),
                    &cache,
                    &query,
                    grep::Options {
                        format,
                        limit,
                        explain,
                        refresh,
                        engine: engine.unwrap_or_else(|| grep::configured(&home)),
                        threads,
                        on_miss: None
                    },
                )?)?
            )
        }
        Cmd::Setup(args) => setup::run(&home, &local, args)?,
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
        Cmd::Agent {
            topic,
            lang,
            markdown: Some(dir),
            if_present,
            map_bytes,
        } => {
            ensure!(
                matches!(topic, agent::Topic::Hook),
                "--markdown applies to agent hook only"
            );
            if let Some(hook) = agent::markdown_hook(lang, &dir, if_present, map_bytes)? {
                println!("{hook}");
            }
        }
        Cmd::Agent {
            topic: agent::Topic::Hook,
            lang,
            markdown: None,
            ..
        } => {
            println!("{}", agent::configured_hook(&home, lang));
        }
        Cmd::Agent {
            topic,
            lang,
            markdown: None,
            ..
        } => println!("{}", agent::instructions(topic, lang)),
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
        Cmd::Guide(args) => guide::run(args)?,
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
            let at = date.unwrap_or_else(|| chrono::Utc::now().date_naive());
            let first = created.unwrap_or(at);
            ensure!(first <= at, "created must precede or equal date");
            let by = author.unwrap_or_else(|| format!("okctx/{}", env!("CARGO_PKG_VERSION")));
            ensure!(
                trust::actor(&by),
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
            let page = tree::page(
                [&local, &global],
                Scope::Both,
                folder.as_deref(),
                &cache,
                refresh,
                Format::Okf,
                (offset, limit as usize),
            )?;
            println!("{page}");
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
            remote_candidates,
            model,
            threads,
            explain,
            compact,
            exact,
            under,
            routing,
        } => {
            let mut settings = Settings::resolve(&home, mode, model, threads, routing, false)?;
            settings.set_remote_candidates(remote_candidates, limit)?;
            let mode = settings.search_mode(mode, exact)?;
            ensure!(
                mode != Some(Mode::Remote) || !rrf,
                "remote does not support --rrf"
            );
            ensure!(!query.trim().is_empty(), "empty query");
            let branch = under.as_deref().map(tree::branch).transpose()?;
            let selected = postings::Selection {
                roots: [&local, &global],
                scope,
                cache: &cache,
                format: Format::Okf,
                branch: branch.as_deref(),
            };
            let direct = if settings.mode == Mode::Body {
                ensure!(
                    !rrf && !rerank,
                    "body ranking does not combine with --rrf or --rerank"
                );
                Some(body::search(
                    selected,
                    &query,
                    limit.unwrap_or(5),
                    refresh,
                    explain,
                )?)
            } else if cached
                && !refresh
                && !exact
                && matches!(mode, Some(Mode::Cascade | Mode::Remote | Mode::Staged))
            {
                rank::cached_cascade(
                    selected,
                    &query,
                    &settings,
                    limit.unwrap_or(5),
                    explain,
                    rerank,
                )?
            } else if cached
                && !refresh
                && !rerank
                && settings.mode == Mode::Bm25
                && (mode.is_some() || settings.routing.provider == decision::Provider::Off)
            {
                selected.shortlist(&query, limit.unwrap_or(5), explain).ok()
            } else {
                None
            };
            let results = if let Some(hits) = direct {
                hits
            } else {
                let hits = tree::collect(
                    local,
                    global,
                    scope,
                    under.as_deref(),
                    &cache,
                    cached,
                    refresh,
                )?;
                retrieve(
                    hits,
                    &query,
                    &cache,
                    settings,
                    Retrieval {
                        mode,
                        explain,
                        limit,
                        refresh,
                        rrf,
                        rerank,
                        local_fast: false,
                        overlap_routing: false,
                    },
                )?
                .0
            };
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
    document_as(local, global, id_arg, Format::Okf)
}
fn document_as(local: &Path, global: &Path, id_arg: &str, format: Format) -> Result<PathBuf> {
    let (scope, key) = id_arg.split_once(':').context("expected scope:path")?;
    let root = match scope {
        "project" => local,
        "global" => global,
        _ => anyhow::bail!("unknown scope"),
    }
    .canonicalize()?;
    document_in(&root, key, format)
}
// The root must already be canonical.
fn document_in(root: &Path, key: &str, format: Format) -> Result<PathBuf> {
    ensure!(format.valid_key(key), "invalid path");
    let mut path = root.to_owned();
    for part in key.split('/') {
        path.push(part);
        ensure!(!grep::is_link(&path.symlink_metadata()?), "link")
    }
    let path = path.canonicalize()?;
    ensure!(path.starts_with(root), "outside bundle");

    ensure!(path.is_file(), "expected a regular file");
    Ok(path)
}
// Options supplied by the caller. The router resolves the final rank limit.
struct Retrieval {
    mode: Option<Mode>,
    explain: bool,
    limit: Option<usize>,
    refresh: bool,
    rrf: bool,
    rerank: bool,
    local_fast: bool,
    overlap_routing: bool,
}
fn retrieve(
    hits: Vec<Hit>,
    query: &str,
    cache: &Path,
    mut settings: Settings,
    options: Retrieval,
) -> Result<(Vec<Hit>, bool)> {
    let Retrieval {
        mode,
        explain,
        limit,
        refresh,
        rrf,
        rerank,
        local_fast,
        overlap_routing,
    } = options;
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
    // Only this request can consume the speculative result.
    let mut prepared = None;
    if use_router {
        let overlap = overlap_routing
            && !refresh
            && !decision::cache_only()
            && native::can_prepare(&settings);
        let mut encode = || {
            prepared = native::prepare_query(query, cache, &settings, explain);
        };
        let mut plan = settings.routing.plan_with(
            query,
            cache,
            refresh,
            settings.mode,
            overlap.then_some(&mut encode as &mut dyn FnMut()),
        );
        plan.constrain(settings.embeddings_disabled);
        if explain {
            eprintln!("{}", serde_json::to_string(&plan)?);
        }
        settings.mode = plan.mode;
        inferred = plan.limit;
    }
    let options = rank::Options {
        explain,
        limit: limit.unwrap_or(inferred),
        refresh,
        auto: use_router || (local_fast && mode.is_none()),
        rrf,
        rerank,
    };
    let ranked = rank::rank(hits, query, cache, settings, options, prepared)?;
    Ok((ranked, use_router && inferred == decision::SINGLE_LIMIT))
}
