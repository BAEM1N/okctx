use super::*;
pub(crate) mod hint;
pub(crate) mod mcp;
mod page;
pub(crate) mod paths;
mod snippets;
mod stream;
use clap::CommandFactory;
use serde_json::{Value, json};
#[derive(ValueEnum, Clone, Copy, PartialEq, Debug, Default)]
enum Via {
    #[default]
    Auto,
    Skip,
    Tree,
    Grep,
    /// Match a literal, case-sensitive substring of the relative file path
    Path,
    /// Seek a case-sensitive file path prefix relative to the selected folder
    Prefix,
    Search,
}
#[derive(ValueEnum, Clone, Copy, PartialEq, Debug)]
enum Evidence {
    /// Send the query and up to 1,200 characters of the leading body to Jev via LiteLLM
    Jev,
    /// Protect near ties. Only borderline semantic results send the query and up to 1,200 characters to Jev
    Gated,
    /// Use the same local safeguards as gated, without asking an evidence judge
    Cautious,
    First,
    Auto,
    All,
}

#[derive(clap::Args, Clone, Default)]
pub struct Request {
    /// Query, folder key, or scoped Markdown ID
    query: String,
    /// Search titles, headings and paths in this Markdown directory without writing OKF files. Local only.
    #[arg(long,value_name="DIR",conflicts_with_all=["inspect","handoffs"])]
    markdown: Option<PathBuf>,
    /// On an empty Markdown BM25 result, show one folder level as kind=tree
    #[arg(long,requires="markdown",conflicts_with_all=["focus","summary","evidence","exact","rerank","rrf","full","section"])]
    tree_on_miss: bool,
    /// After a Markdown BM25 miss, check the exact phrase in live bodies only for folders with at most N documents
    #[arg(long,requires="markdown",value_name="N",value_parser=clap::value_parser!(u16).range(1..),conflicts_with_all=["focus","rerank","rrf","exact","section","full","summary","evidence"])]
    grep_on_miss: Option<u16>,
    /// After a Markdown BM25 miss, retry locally only if the folder contains at most N indexed documents
    #[arg(long,requires="markdown",value_name="N",value_parser=clap::value_parser!(u16).range(1..),conflicts_with_all=["focus","rerank","rrf","exact","section","full","follow_links"])]
    semantic_on_miss: Option<u16>,
    /// Read JSON strings or scoped request objects from stdin. Use - as the query. See schema --context.
    #[arg(long)]
    stream: bool,
    /// For immutable bundles only. Skip periodic catalog checks after the first stream lookup.
    #[arg(long, requires = "stream", conflicts_with = "refresh")]
    stable_index: bool,
    /// Follow filesystem events in this stream. Do not start a separate service.
    #[arg(long,requires="stream",conflicts_with_all=["stable_index","refresh"])]
    watch: bool,
    /// While a live route is pending, encode a new query on an already warm local model.
    #[arg(long,requires="stream",conflicts_with_all=["mode","markdown","refresh","decision_cache_only","full","inspect","handoffs"])]
    overlap_routing: bool,
    #[arg(long, value_enum, default_value = "auto")]
    via: Via,
    /// Count matching document IDs only. Use with --via path or --via prefix and no offset.
    #[arg(long)]
    count: bool,
    /// Read ranked Markdown bodies in one call. Auto limits clear semantic matches.
    #[arg(long, value_enum, conflicts_with_all=["section","summary","focus"])]
    evidence: Option<Evidence>,
    /// Ask a judge only if a positive verdict could save this many budget units (bytes, or tokens with --tokenizer)
    #[arg(long,requires="evidence",value_name="N",value_parser=clap::value_parser!(u32).range(1..=1000000))]
    judge_min_savings: Option<u32>,
    /// Return revision, provenance, input state and outgoing links for an ID
    #[arg(long,conflicts_with_all=["summary","focus","section","evidence","full","handoffs","exact","mode"])]
    inspect: bool,
    /// Read the Markdown body for an ID, respecting budget and offset
    #[arg(long,conflicts_with_all=["summary","focus","section","evidence","handoffs","exact","mode"])]
    full: bool,
    /// List handoff IDs, goals and next actions under a scoped folder
    #[arg(long,conflicts_with_all=["summary","focus","section","evidence","exact","mode"])]
    handoffs: bool,
    /// Expand relative Markdown links from ranked results within the scope (requires --evidence all or gated)
    #[arg(long, value_parser=clap::value_parser!(u8).range(1..=2),requires="evidence")]
    follow_links: Option<u8>,
    /// Reserve one to three top-ranked documents as starting points for link expansion
    #[arg(long, value_parser=clap::value_parser!(u8).range(1..=3), requires="follow_links")]
    link_seeds: Option<u8>,
    /// Cap inserted link targets and fill remaining slots with ranked hits
    #[arg(long,value_parser=clap::value_parser!(u8).range(1..=100),requires="follow_links",value_name="N")]
    link_limit: Option<u8>,
    /// Return description and tags with a search hit, or metadata for an ID
    #[arg(long, conflicts_with = "section")]
    summary: bool,
    /// Quote one matching body line per ranked ID, or the best passage with --mode body. --cite includes the revision. Follow next for more IDs.
    #[arg(long,conflicts_with_all=["section","summary","focus","evidence","full","inspect","handoffs","line"])]
    snippets: bool,
    /// Another wording of the same question. Repeat up to four times to get one merged ranking. Requires --mode body.
    #[arg(long, value_name = "QUERY", conflicts_with_all=["section","focus","full","inspect","handoffs","line"])]
    also: Vec<String>,
    /// Shorten a quote this stream already returned to [id,line]
    #[arg(long, requires = "stream")]
    no_repeat: bool,
    /// Resolve a unique title and heading locally, or follow a confident single-document decision
    #[arg(long, conflicts_with_all=["section","summary"])]
    focus: bool,
    /// Score every vector in semantic or hybrid mode, bypassing HNSW and routing
    #[arg(long)]
    exact: bool,
    /// Read a numbered section of a scoped document
    #[arg(long)]
    section: Option<usize>,
    /// Read one source line, an inclusive range (18-22) or everything from a line (18-). Lines include the header in their numbering.
    #[arg(long,value_name="N[-[M]]",conflicts_with_all=["section","summary","focus","inspect","full","handoffs","evidence","exact","mode","tree_on_miss","semantic_on_miss","grep_on_miss"])]
    line: Option<page::Lines>,
    /// Include a document revision on ID responses and exact source line spans on reads
    #[arg(long)]
    cite: bool,
    /// Read only if this scoped ID still matches the revision returned by --cite
    #[arg(long, value_name = "HASH")]
    if_revision: Option<String>,
    #[arg(skip)]
    revision: Option<String>,
    #[arg(skip)]
    origin: Option<usize>,
    #[arg(skip)]
    include_id: bool,
    #[arg(long, value_enum, default_value = "both")]
    scope: Scope,
    #[arg(long)]
    under: Option<String>,
    #[arg(long,value_parser=clap::value_parser!(u32).range(1..=100))]
    limit: Option<u32>,
    /// Maximum output tokens, charged conservatively by UTF-8 byte unless --tokenizer is supplied
    #[arg(long,default_value_t=500,value_parser=clap::value_parser!(u32).range(32..=1000000))]
    budget: u32,
    /// Local Hugging Face tokenizer.json for exact accounting
    #[arg(long)]
    tokenizer: Option<PathBuf>,
    #[arg(skip)]
    budget_counter: std::rc::Rc<std::cell::RefCell<Option<BudgetCounter>>>,
    /// Row offset, or Unicode character offset for a section
    #[arg(long, default_value_t = 0)]
    offset: usize,
    #[arg(long)]
    refresh: bool,
    #[arg(long)]
    explain: bool,
    #[arg(long)]
    mode: Option<Mode>,
    /// Maximum lexical candidates sent to the embedding API. Requires --mode remote and at least --limit
    #[arg(long,value_parser=clap::value_parser!(u8).range(1..=32))]
    remote_candidates: Option<u8>,
    #[arg(long)]
    rrf: bool,
    #[arg(long)]
    rerank: bool,
    #[command(flatten)]
    routing: decision::Options,
}

// Shared only by copies of one context request. Reload after a file
// replacement and leave the stream usable if parsing a new file fails.
struct BudgetCounter {
    stamp: (u64, SystemTime),
    tokenizer: std::rc::Rc<tokenizers::Tokenizer>,
}

impl Request {
    fn counter(&self) -> Result<Option<std::rc::Rc<tokenizers::Tokenizer>>> {
        let Some(path) = &self.tokenizer else {
            return Ok(None);
        };
        let meta = fs::metadata(path)?;
        let stamp = (meta.len(), meta.modified()?);
        if let Some(counter) = self.budget_counter.borrow().as_ref()
            && counter.stamp == stamp
        {
            return Ok(Some(counter.tokenizer.clone()));
        }
        let mut t = native::load_tokenizer(path)?;
        t.with_truncation(None)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        t.with_padding(None);
        let t = std::rc::Rc::new(t);
        if self.explain {
            eprintln!("budget tokenizer loaded");
        }
        *self.budget_counter.borrow_mut() = Some(BudgetCounter {
            stamp,
            tokenizer: t.clone(),
        });
        Ok(Some(t))
    }
}

pub fn schema(context_only: bool) -> Result<()> {
    let context = json!({
        "next":"optional offset within this result set",
        "levels":["tree","summary","outline/inspect","read","full"],
        "rows":{"handoffs":["id","goal","next action","date"],"inspect":["revision, review, input, trust, lifecycle, source or link","values"],"evidence":["id","body or null if the page exceeds the budget"],"skip":[],"path":["id"],"count":["number of matching documents"],"tree":["key","count or title"],"grep":["id","line","preview"],
        "search":["id","title"],"snippets":["id","line or null","character offset or null","exact quote or null","revision if --cite"],"summary":["id","title","description","tags"],
        "outline":["section","depth","heading"]},
        "read":"text with id and section. With --cite or --line, lines is the inclusive one-based source range of this chunk. Resume with the same selector and --offset next.",
        "revision":"optional file digest on --cite. Pass --if-revision with a document ID to reject stale reads.",
        "stream":stream::protocol()
    });
    if context_only {
        println!("{context}");
        return Ok(());
    }
    let mut cmd = Cli::command();
    cmd.build();
    let commands: Vec<_> = cmd.get_subcommands().map(|c| {
        let args:Vec<_>=c.get_arguments().map(|a| {
            let choices=a.get_possible_values();
            json!({
                "id":a.get_id().as_str(), "flag":a.get_long(),
                "required":a.is_required_set(), "positional":a.is_positional(),
                "action":format!("{:?}",a.get_action()),
                "choices":choices.iter().map(|v|v.get_name()).collect::<Vec<_>>(),
                "defaults":a.get_default_values().iter().map(|v|v.to_string_lossy()).collect::<Vec<_>>(),
                "help":a.get_help().map(|v|v.to_string())
            })
        }).collect();
        json!({"command":c.get_name(),"about":c.get_about().map(|v|v.to_string()),"args":args})
    }).collect();
    println!(
        "{}",
        json!({"version":env!("CARGO_PKG_VERSION"),"commands":commands,"context":context})
    );
    Ok(())
}

fn route(q: &str) -> Via {
    let lower = q.to_lowercase();
    if matches!(
        lower.as_str(),
        "thanks" | "thank you" | "감사합니다" | "고마워" | "안녕" | "hello" | "hi"
    ) {
        return Via::Skip;
    }
    if matches!(
        lower.as_str(),
        "tree" | "list docs" | "문서 목록" | "전체 목록"
    ) {
        return Via::Tree;
    }
    if lower.ends_with(" 문서 뭐 있어?") || lower.ends_with(" 문서 목록") {
        return Via::Tree;
    }
    let word = q.split_whitespace().next().unwrap_or("");
    if (q.starts_with('"') && q.ends_with('"'))
        || word.rsplit_once('.').is_some_and(|(s, e)| {
            !s.is_empty()
                && matches!(
                    e,
                    "conf"
                        | "rs"
                        | "json"
                        | "toml"
                        | "yaml"
                        | "yml"
                        | "py"
                        | "js"
                        | "ts"
                        | "env"
                        | "ini"
                        | "log"
                        | "md"
                )
        })
    {
        return Via::Grep;
    }
    Via::Search
}

fn packet(r: &Request, kind: &str, rows: Vec<Value>, text: Option<&str>) -> Result<Value> {
    Ok(pack_rows(r, kind, rows, text, None)?.0)
}

// Return the size of the exact serialized line, including escaping, the
// continuation cursor and newline. The judge and CLI share this one packer.
fn pack_rows(
    r: &Request,
    kind: &str,
    mut rows: Vec<Value>,
    text: Option<&str>,
    total: Option<usize>,
) -> Result<(Value, usize)> {
    let tokenizer = r.counter()?;
    let mut used = 0;
    let mut fits = |v: &Value| -> Result<bool> {
        let s = format!("{v}\n");
        let n = if let Some(t) = &tokenizer {
            t.encode(s, false)
                .map_err(|e| anyhow::anyhow!("{e}"))?
                .len()
        } else {
            s.len()
        };
        used = n;
        Ok(n <= r.budget as usize)
    };
    let mut out = json!({"kind":kind});
    if r.include_id {
        out["id"] = json!(r.query.trim());
    }
    if let Some(revision) = &r.revision {
        out["revision"] = json!(revision);
    }
    if let Some(body) = text {
        page::fill(r, body, &mut out, tokenizer.is_some(), &mut fits)?;
    } else {
        let cap = r.limit.unwrap_or(100) as usize;
        let skip = if kind == "tree" || total.is_some() {
            0
        } else {
            r.offset
        };
        let has_more = rows.len().saturating_sub(skip) > cap;
        rows = rows.into_iter().skip(skip).take(cap).collect();
        let next = r.offset.saturating_add(rows.len());
        if has_more || total.is_some_and(|n| next < n) {
            out["next"] = json!(next);
        }
        out["rows"] = Value::Array(rows);
        while !fits(&out)? {
            let items = out["rows"].as_array_mut().unwrap();
            if kind == "snippets" && items.len() == 1 && snippets::shrink(&mut items[0], &r.query) {
                continue;
            }
            if kind == "evidence" && items.len() == 1 && !items[0][1].is_null() {
                items[0][1] = Value::Null;
                continue;
            }
            ensure!(items.len() > 1, "budget too small for one row");
            items.pop();
            let next = r.offset + items.len();
            out["next"] = json!(next);
        }
    }
    Ok((out, used))
}

fn summary(h: &Hit) -> Value {
    json!([h.id, h.meta.title, h.meta.description, h.meta.tags])
}
use titles::contains_phrase;

fn select_section(
    hs: &[(usize, usize, &str)],
    query: &str,
    title: &str,
    single: bool,
) -> Option<usize> {
    let title_lower = title.to_lowercase();
    let mut matched = hs.iter().enumerate().filter(|(_, (_, _, heading))| {
        heading.to_lowercase() != title_lower && contains_phrase(query, heading)
    });
    match (matched.next(), matched.next()) {
        (Some((i, _)), None) => Some(i),
        (None, None) if hs.len() == 1 && (single || title_lower == query) => Some(0),
        _ => None,
    }
}

fn focus(
    r: &mut Request,
    local: &Path,
    global: &Path,
    id: &str,
    single: bool,
) -> Result<Option<Value>> {
    let path = document_as(local, global, id, r.format())?;
    let raw = fs::read_to_string(path)?;
    let Some((meta, body)) = r.format().parse(&raw, id.split_once(':').unwrap().1)? else {
        return Ok(None);
    };
    let query = r.query.trim().to_lowercase();
    if !single && !contains_phrase(&query, &meta.title) {
        return Ok(None);
    }
    let hs = sections(body);
    let Some(selected) = select_section(&hs, &query, &meta.title, single) else {
        return Ok(None);
    };
    let (start, level, _) = hs[selected];
    let end = hs[selected + 1..]
        .iter()
        .find(|h| h.1 <= level)
        .map_or(body.len(), |h| h.0);
    if r.explain {
        eprintln!(
            "focus={} section={}",
            if single { "decision" } else { "local" },
            selected + 1
        )
    }
    r.query = id.to_owned();
    r.section = Some(selected + 1);
    r.revision = page::revision(r, &raw)?;
    if r.cite {
        r.origin = Some(page::at(body, start, page::first_line(&raw, body)));
    }
    packet(r, "read", vec![], Some(&body[start..end])).map(Some)
}

impl Request {
    fn format(&self) -> Format {
        if self.markdown.is_some() {
            Format::Markdown
        } else {
            Format::Okf
        }
    }
    pub(super) fn markdown(&self) -> bool {
        self.markdown.is_some()
    }
}
pub fn run(
    mut r: Request,
    home: &Path,
    mut local: PathBuf,
    global: PathBuf,
    cache: &Path,
) -> Result<()> {
    prepare(&mut r, &mut local)?;
    if !r.stream {
        println!("{}", one(r, home, local, global, cache)?);
        return Ok(());
    }
    stream::run(&r, home, &local, &global, cache)
}

fn prepare(r: &mut Request, local: &mut PathBuf) -> Result<()> {
    ensure!(
        !decision::cache_only() || r.evidence != Some(Evidence::Jev),
        "use --evidence gated with --decision-cache-only"
    );
    ensure!(
        r.remote_candidates.is_none() || r.mode == Some(Mode::Remote),
        "--remote-candidates requires --mode remote"
    );
    if let Some(dir) = &r.markdown {
        ensure!(dir.is_dir(), "--markdown expects a directory");
        ensure!(
            r.semantic_on_miss.is_none()
                || (matches!(r.via, Via::Auto | Via::Search)
                    && r.mode.is_none_or(|m| m == Mode::Bm25)),
            "--semantic-on-miss requires local BM25 search"
        );
        ensure!(
            !r.tree_on_miss
                || (matches!(r.via, Via::Auto | Via::Search)
                    && r.mode.is_none_or(|m| m == Mode::Bm25)),
            "--tree-on-miss requires local BM25 search"
        );
        ensure!(
            !matches!(r.scope, Scope::Global)
                && !r.under.as_deref().is_some_and(|b| b.starts_with("global:")),
            "--markdown is project-only"
        );
        ensure!(
            r.routing.decision.unwrap_or_default() == decision::Provider::Off
                && r.mode != Some(Mode::Remote)
                && !matches!(r.evidence, Some(Evidence::Gated | Evidence::Jev)),
            "--markdown supports local retrieval only"
        );
        ensure!(
            r.grep_on_miss.is_none()
                || (matches!(r.via, Via::Auto | Via::Search)
                    && r.mode.is_none_or(|m| m == Mode::Bm25)),
            "--grep-on-miss requires local BM25 search"
        );
        r.routing.decision = Some(decision::Provider::Off);
        r.scope = Scope::Project;
        *local = dir.canonicalize()?;
    }
    Ok(())
}
fn one(
    mut r: Request,
    home: &Path,
    local: PathBuf,
    global: PathBuf,
    cache: &Path,
) -> Result<Value> {
    let q = r.query.trim();
    ensure!(!q.is_empty(), "empty query");
    let scoped = q.starts_with("project:") || q.starts_with("global:");
    ensure!(
        !r.count || matches!(r.via, Via::Path | Via::Prefix),
        "--count requires --via path or --via prefix"
    );
    if r.line.is_some() || r.if_revision.is_some() {
        ensure!(
            scoped && q.ends_with(".md") && r.via == Via::Auto,
            "--line and --if-revision require a scoped document ID"
        );
    }
    if r.full || r.inspect || r.handoffs {
        ensure!(
            r.via == Via::Auto && scoped && r.handoffs != q.ends_with(".md"),
            "use a scoped document ID for --full or --inspect and a scoped folder for --handoffs"
        );
    }
    if r.judge_min_savings.is_some() {
        ensure!(
            matches!(r.evidence, Some(Evidence::Gated | Evidence::Jev)),
            "--judge-min-savings requires --evidence gated or jev"
        );
    }
    if r.follow_links.is_some() {
        ensure!(
            matches!(r.evidence, Some(Evidence::All | Evidence::Gated)),
            "--follow-links requires --evidence all or gated"
        );
    }
    if r.evidence.is_some() || r.exact || r.snippets || !r.also.is_empty() {
        ensure!(
            matches!(r.via, Via::Auto | Via::Search) && (!scoped || r.via == Via::Search),
            "--evidence, --snippets, --also and --exact require a search query"
        );
        ensure!(!r.focus, "--exact cannot be used with --focus");
        r.via = Via::Search;
    }
    let under = r.under.as_deref().map(tree::branch).transpose()?;
    if scoped && matches!(r.via, Via::Auto | Via::Tree) {
        ensure!(
            !(matches!(r.scope, Scope::Project) && q.starts_with("global:")
                || matches!(r.scope, Scope::Global) && q.starts_with("project:"))
                && under.as_ref().is_none_or(|u| q.starts_with(u)),
            "outside requested scope"
        );
        if r.via == Via::Auto && q.ends_with(".md") {
            let path = document_as(&local, &global, q, r.format())?;
            let raw = fs::read_to_string(path)?;
            r.revision = page::revision(&r, &raw)?;
            let (meta, body) = r
                .format()
                .parse(&raw, &q[q.find(':').unwrap() + 1..])?
                .context("not a concept")?;
            if r.inspect {
                return packet(
                    &r,
                    "inspect",
                    lifecycle::inspect(&local, q, &raw, &meta, body)?,
                    None,
                );
            }
            if r.full {
                if r.revision.is_some() {
                    r.origin = Some(page::first_line(&raw, body));
                }
                return packet(&r, "full", vec![], Some(body));
            }
            if r.summary {
                return packet(
                    &r,
                    "summary",
                    vec![summary(&Hit {
                        cosine: None,
                        id: q.into(),
                        meta,
                        record: None,
                    })],
                    None,
                );
            }
            let mut hs = sections(body);
            // A file without ATX headings is still addressable as one section.
            if r.markdown.is_some() && hs.is_empty() && !body.is_empty() {
                hs.push((0, 1, &meta.title));
            }
            if let Some(lines) = r.line {
                let base = page::first_line(&raw, body);
                let span = lines.range(body, base)?;
                r.origin = Some(page::at(body, span.start, base));
                // A multi-heading range has no single section to cite.
                let i = hs.partition_point(|h| h.0 <= span.start);
                if i > 0 && hs.get(i).is_none_or(|h| span.end <= h.0) {
                    r.section = Some(i);
                }
                return packet(&r, "read", vec![], Some(&body[span]));
            }
            if let Some(n) = r.section {
                let &(start, level, _) = hs.get(n.wrapping_sub(1)).context("invalid section")?;
                let end = hs[n..]
                    .iter()
                    .find(|h| h.1 <= level)
                    .map_or(body.len(), |h| h.0);
                if r.revision.is_some() {
                    r.origin = Some(page::at(body, start, page::first_line(&raw, body)));
                }
                return packet(&r, "read", vec![], Some(&body[start..end]));
            }
            return packet(
                &r,
                "outline",
                hs.iter()
                    .enumerate()
                    .map(|(i, (_, l, t))| json!([i + 1, l, t]))
                    .collect(),
                None,
            );
        }
    }
    ensure!(r.section.is_none(), "--section requires a scoped ID");
    let via = match r.via {
        Via::Auto if scoped => Via::Tree,
        Via::Auto if r.mode.is_some() || r.markdown.is_some() => Via::Search,
        Via::Auto => route(q),
        v => v,
    };
    if r.explain {
        eprintln!("route={via:?}")
    }
    let limit = r.limit.map(|n| n as usize);
    let mut branch = under.as_deref();
    ensure!(
        !r.summary || via == Via::Search,
        "--summary requires a search or document ID"
    );
    if matches!(via, Via::Path | Via::Prefix) {
        ensure!(
            !r.focus
                && r.mode.is_none()
                && !r.rerank
                && !r.rrf
                && !r.tree_on_miss
                && r.semantic_on_miss.is_none()
                && r.grep_on_miss.is_none(),
            "path lookup does not use ranking or fallback flags"
        );
        ensure!(!r.count || r.offset == 0, "--count does not take an offset");
        ensure!(
            !scoped
                && !q.contains(['\0', '\\', ':'])
                && !q.starts_with('/')
                && q.split('/').all(|s| s != "." && s != ".."),
            "use a relative path fragment with forward slashes and --under to set the folder"
        );
        return paths::find(
            &r,
            postings::Selection {
                roots: [&local, &global],
                scope: r.scope,
                cache,
                format: r.format(),
                branch,
            },
        );
    }
    if via == Via::Skip {
        return packet(&r, "skip", vec![], None);
    }
    if via == Via::Grep {
        let term = if r.via != Via::Auto {
            q
        } else if q.starts_with('"') {
            q.trim_matches('"')
        } else {
            q.split_whitespace().next().unwrap()
        };
        let rows = grep::run(
            local,
            global,
            r.scope,
            branch,
            cache,
            term,
            grep::Options {
                format: r.format(),
                limit: limit.unwrap_or(5),
                explain: r.explain,
                refresh: r.refresh,
                engine: grep::configured(home),
                threads: None,
                on_miss: None,
            },
        )?;
        return packet(
            &r,
            "grep",
            rows.into_iter().map(|v| json!(v)).collect(),
            None,
        );
    }
    if via == Via::Tree && scoped {
        ensure!(
            under.as_ref().is_none_or(|u| q.starts_with(u)),
            "outside folder"
        );
        branch = Some(q);
    }
    if via == Via::Tree && !r.handoffs && (r.via != Via::Auto || scoped) {
        return browse(&r, &local, &global, cache, branch);
    }
    let mut scan_titles = false;
    let search_settings = if via == Via::Search {
        let mut settings = Settings::resolve(
            home,
            r.mode.or_else(|| r.markdown.as_ref().map(|_| Mode::Bm25)),
            None,
            None,
            std::mem::take(&mut r.routing),
            false,
        )?;
        settings.set_remote_candidates(r.remote_candidates, limit)?;
        r.mode = settings.search_mode(r.mode, r.exact)?;
        ensure!(
            r.mode != Some(Mode::Remote) || !r.rrf,
            "remote does not support --rrf"
        );
        let selected = postings::Selection {
            roots: [&local, &global],
            scope: r.scope,
            cache,
            format: r.format(),
            branch,
        };
        ensure!(
            r.also.is_empty() || settings.mode == Mode::Body,
            "--also requires --mode body"
        );
        if settings.mode == Mode::Body {
            ensure!(
                !r.rrf && !r.rerank && !r.focus,
                "body ranking does not combine with --rrf, --rerank or --focus"
            );
            let mut queries = vec![q];
            queries.extend(r.also.iter().map(|s| s.trim()));
            let rows = body::merged(selected, &queries, limit.unwrap_or(5), r.refresh, r.explain)?;
            let (found, wording): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
            if r.snippets && !found.is_empty() {
                let passages = queries
                    .iter()
                    .map(|q| body::Passages::new(selected, q))
                    .collect::<Result<Vec<_>>>()?;
                let passages = wording.iter().map(|&n| &passages[n]).collect::<Vec<_>>();
                return snippets::show(&r, &found, &local, &global, Some(&passages));
            }
            return emit_hits(&r, &found, &local, &global, cache, None);
        }
        if !r.refresh
            && !r.exact
            && matches!(r.mode, Some(Mode::Cascade | Mode::Remote | Mode::Staged))
            && let Some(found) = rank::cached_cascade(
                selected,
                q,
                &settings,
                limit.unwrap_or(5),
                r.explain,
                r.rerank,
            )?
        {
            return emit_hits(&r, &found, &local, &global, cache, None);
        }
        if r.focus
            && r.offset == 0
            && r.mode.is_none_or(|m| m == Mode::Bm25)
            && !decision::comparison(q)
        {
            if r.refresh {
                scan_titles = true;
            } else {
                match titles::unique(selected, q, r.explain) {
                    Ok(Some(id)) => {
                        if let Some(out) = focus(&mut r.clone(), &local, &global, &id, false)? {
                            return Ok(out);
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        scan_titles = true;
                        if r.explain {
                            eprintln!("sqlite focus: scan ({e})");
                        }
                    }
                }
            }
        }
        if !scan_titles
            && !r.rerank
            && !r.refresh
            && settings.mode == Mode::Bm25
            && (r.mode.is_some() || settings.routing.provider == decision::Provider::Off)
            && let Ok(found) = selected.shortlist(q, limit.unwrap_or(5), r.explain)
        {
            return emit_hits(&r, &found, &local, &global, cache, Some(settings));
        }
        Some(settings)
    } else {
        None
    };
    let mut hits = if r.markdown.is_some() {
        let prefix = branch.map(tree::branch).transpose()?;
        let relative = prefix
            .as_deref()
            .and_then(|b| b.strip_prefix("project:"))
            .unwrap_or("");
        catalog::collect_as(
            &local,
            cache,
            !r.refresh,
            r.refresh,
            "project",
            relative,
            r.format(),
        )?
    } else {
        tree::collect(
            local.clone(),
            global.clone(),
            r.scope,
            branch,
            cache,
            !r.refresh,
            r.refresh,
        )?
    };
    if via == Via::Tree && r.via == Via::Auto && !scoped {
        if let Some(topic) = q
            .strip_suffix(" 문서 뭐 있어?")
            .or_else(|| q.strip_suffix(" 문서 목록"))
        {
            let topic = topic.trim().to_lowercase();
            hits.retain(|h| {
                [&h.id, &h.meta.title, &h.meta.description]
                    .into_iter()
                    .chain(&h.meta.tags)
                    .any(|s| s.to_lowercase().contains(&topic))
            });
        }
    }
    if r.handoffs {
        hits.retain(|h| h.meta.kind == "Handoff");
        hits.sort_by(|a, b| {
            b.meta
                .updated
                .cmp(&a.meta.updated)
                .then_with(|| a.id.cmp(&b.id))
        });
        return packet(
            &r,
            "handoffs",
            hits.into_iter()
                .map(|h| json!([h.id, h.meta.title, h.meta.description, h.meta.updated]))
                .collect(),
            None,
        );
    }
    if via == Via::Tree {
        let v = tree::show(hits, branch, r.offset, limit.unwrap_or(100) + 1)?;
        return emit_page(&r, v);
    }
    let settings = search_settings.unwrap();
    let q = q.to_owned();
    if scan_titles {
        let lower = q.to_lowercase();
        let mut matches = hits
            .iter()
            .filter(|h| contains_phrase(&lower, &h.meta.title));
        if let Some(hit) = matches.next()
            && matches.next().is_none()
            && let Some(out) = focus(&mut r, &local, &global, &hit.id, false)?
        {
            return Ok(out);
        }
    }
    let retry = r.semantic_on_miss.map(|_| settings.clone());
    let (found, single) = retrieve(
        hits,
        &q,
        cache,
        settings,
        Retrieval {
            mode: r.mode,
            explain: r.explain,
            limit,
            refresh: r.refresh,
            rrf: r.rrf,
            rerank: r.rerank,
            local_fast: true,
            overlap_routing: r.overlap_routing,
        },
    )?;
    if r.focus
        && single
        && r.offset == 0
        && let Some(hit) = found.first()
        && let Some(out) = focus(&mut r, &local, &global, &hit.id, true)?
    {
        return Ok(out);
    }
    emit_hits(&r, &found, &local, &global, cache, retry)
}
fn evidence_count(found: &[Hit], policy: Evidence, query: &str) -> usize {
    match policy {
        Evidence::First => found.len().min(1),
        Evidence::Auto if !decision::comparison(query) => {
            for (i, pair) in found.windows(2).enumerate() {
                if let (Some(a), Some(b)) = (pair[0].cosine, pair[1].cosine)
                    && a - b >= 0.04
                {
                    return i + 1;
                }
            }
            found.len()
        }
        _ => found.len(),
    }
}
// A positive single-passage verdict cannot separate near-tied candidates.
// The second number is the shortest prefix a live verdict may authorize.
#[derive(Clone, Copy, Debug, PartialEq)]
struct EvidencePlan {
    keep: usize,
    on_yes: Option<usize>,
}

impl EvidencePlan {
    fn local(keep: usize) -> Self {
        Self { keep, on_yes: None }
    }
    fn ask(keep: usize, on_yes: usize) -> Self {
        Self {
            keep,
            on_yes: Some(on_yes),
        }
    }
    fn accepted(self, policy: Evidence, stop: bool, confidence: f64) -> usize {
        if stop && (policy == Evidence::Jev || confidence >= 0.95) {
            self.on_yes.unwrap_or(self.keep)
        } else {
            self.keep
        }
    }
}

fn evidence_plan(found: &[Hit], policy: Evidence, query: &str, links: bool) -> EvidencePlan {
    let n = found.len();
    let all = EvidencePlan::local(n);
    if links || n < 2 || decision::comparison(query) && policy != Evidence::First {
        return all;
    }
    match policy {
        Evidence::Jev => return EvidencePlan::ask(n, 1),
        Evidence::Gated | Evidence::Cautious => {}
        _ => return EvidencePlan::local(evidence_count(found, policy, query)),
    }
    // BM25, link expansion, mixed scores and non-monotone rankings do not
    // establish a cosine margin. Do not transmit an excerpt in these cases.
    if !found.windows(2).all(|pair| {
        matches!((pair[0].cosine, pair[1].cosine),
        (Some(a), Some(b)) if a.is_finite() && b.is_finite() && a >= b)
    }) {
        return all;
    }
    let gap = |i: usize| found[i].cosine.unwrap() - found[i + 1].cosine.unwrap();
    let borderline = |keep, on_yes| match policy {
        Evidence::Gated => EvidencePlan::ask(keep, on_yes),
        _ => EvidencePlan::local(keep),
    };
    let first = gap(0);
    if first >= 0.06 {
        return EvidencePlan::local(1);
    }
    let second = (n > 2).then(|| gap(1));
    if first >= 0.04 {
        let fallback = if second.is_some_and(|x| x >= 0.04) {
            2
        } else {
            n
        };
        return borderline(fallback, 1);
    }
    match second {
        Some(x) if x >= 0.04 => EvidencePlan::local(2),
        Some(x) if x >= 0.02 && first + x >= 0.03 => borderline(n, 2),
        _ => all,
    }
}

// Linked documents are validated before entering the queue. Retain a small
// per-request window so expansion and disclosure can use the same read.
// Include allocation capacity in the bound, even if the header was large.
#[derive(Default)]
struct Passages {
    saved: BTreeMap<String, String>,
    bytes: usize,
    reused: usize,
}
impl Passages {
    const MAX_BYTES: usize = 128 * 1024;
    fn keep(&mut self, id: &str, body: String) {
        let bytes = body.capacity();
        if self.bytes.saturating_add(bytes) <= Self::MAX_BYTES {
            self.bytes += bytes;
            self.saved.insert(id.to_owned(), body);
        }
    }
    fn take(&mut self, format: Format, local: &Path, global: &Path, id: &str) -> Result<String> {
        if let Some(body) = self.saved.remove(id) {
            self.bytes -= body.capacity();
            self.reused += 1;
            return Ok(body);
        }
        let mut raw = fs::read_to_string(document_as(local, global, id, format)?)?;
        let (_, body) = format
            .parse(&raw, id.split_once(':').context("unscoped ID")?.1)?
            .context("not a concept")?;
        let prefix = raw.len() - body.len();
        raw.drain(..prefix);
        Ok(raw)
    }
}

fn expand(
    r: &Request,
    hits: &[Hit],
    local: &Path,
    global: &Path,
    depth: u8,
    passages: &mut Passages,
) -> Result<Vec<Hit>> {
    use pulldown_cmark::{Event, Parser, Tag};
    use std::collections::{BTreeSet, VecDeque};
    let limit = r.limit.unwrap_or(5) as usize;
    let branch = r.under.as_deref().map(tree::branch).transpose()?;
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let mut queue = VecDeque::new();
    for seed in hits
        .iter()
        .take(usize::from(r.link_seeds.unwrap_or(1)).min(limit))
    {
        if seen.insert(seed.id.clone()) {
            out.push(Hit {
                id: seed.id.clone(),
                ..Default::default()
            });
            queue.push_back((seed.id.clone(), 0));
        }
    }
    let expanded = r
        .link_limit
        .map_or(limit, |max| (out.len() + usize::from(max)).min(limit));
    while let Some((id, level)) = queue.pop_front() {
        if level >= depth || out.len() >= expanded {
            break;
        }
        let body = passages.take(r.format(), local, global, &id)?;
        for event in Parser::new(&body) {
            let Event::Start(Tag::Link { dest_url, .. }) = event else {
                continue;
            };
            let Some(next) = knowledge::target_as(&id, &dest_url, r.format()) else {
                continue;
            };
            if branch.as_ref().is_some_and(|b| !next.starts_with(b)) || !seen.insert(next.clone()) {
                continue;
            }
            let Ok(related) = passages.take(r.format(), local, global, &next) else {
                continue;
            };
            passages.keep(&next, related);
            if r.explain {
                eprintln!("link {id} -> {next}");
            }
            queue.push_back((next.clone(), level + 1));
            out.push(Hit {
                id: next,
                ..Default::default()
            });
            if out.len() == expanded {
                break;
            }
        }
        passages.keep(&id, body);
    }
    for h in hits {
        if out.len() == limit {
            break;
        }
        if seen.insert(h.id.clone()) {
            out.push(Hit {
                id: h.id.clone(),
                ..Default::default()
            });
        }
    }
    Ok(out)
}
fn browse(
    r: &Request,
    local: &Path,
    global: &Path,
    cache: &Path,
    branch: Option<&str>,
) -> Result<Value> {
    let v = tree::page(
        [local, global],
        r.scope,
        branch,
        cache,
        r.refresh,
        r.format(),
        (r.offset, r.limit.unwrap_or(100) as usize + 1),
    )?;
    emit_page(r, v)
}
fn emit_page(r: &Request, v: Value) -> Result<Value> {
    let rows = ["dirs", "docs"]
        .iter()
        .flat_map(|k| {
            v[*k]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| json!([k, v]))
        })
        .collect();
    packet(r, "tree", rows, None)
}
fn semantic_retry(
    r: &Request,
    local: &Path,
    cache: &Path,
    mut settings: Settings,
    cap: u16,
) -> Result<Vec<Hit>> {
    ensure!(
        r.markdown.is_some()
            && settings.mode == Mode::Bm25
            && settings.routing.provider == decision::Provider::Off,
        "invalid semantic fallback"
    );
    if settings.embeddings_disabled {
        if r.explain {
            eprintln!("semantic-on-miss skipped=disabled");
        }
        return Ok(vec![]);
    }
    let branch = r.under.as_deref().map(tree::branch).transpose()?;
    let relative = branch
        .as_deref()
        .map(|k| k.strip_prefix("project:").context("outside project"))
        .transpose()?
        .unwrap_or("");
    let Some(hits) = catalog::small_markdown(local, cache, relative, cap)? else {
        if r.explain {
            eprintln!("semantic-on-miss skipped=too_many cap={cap}");
        }
        return Ok(vec![]);
    };
    if r.explain {
        eprintln!("semantic-on-miss docs={} cap={cap}", hits.len());
    }
    if hits.is_empty() {
        return Ok(vec![]);
    }
    settings.mode = Mode::Semantic;
    settings.exact = true;
    rank::rank(
        hits,
        r.query.trim(),
        cache,
        settings,
        rank::Options {
            explain: r.explain,
            limit: r.limit.unwrap_or(5) as usize,
            refresh: r.refresh,
            auto: false,
            rrf: false,
            rerank: false,
        },
        None,
    )
}

fn emit_hits(
    r: &Request,
    found: &[Hit],
    local: &Path,
    global: &Path,
    cache: &Path,
    retry: Option<Settings>,
) -> Result<Value> {
    if found.is_empty()
        && let Some(cap) = r.grep_on_miss
    {
        let rows = grep::run(
            local.to_owned(),
            global.to_owned(),
            r.scope,
            r.under.as_deref(),
            cache,
            r.query.trim(),
            grep::Options {
                format: r.format(),
                limit: r.limit.unwrap_or(5) as usize,
                explain: r.explain,
                refresh: false,
                engine: grep::Engine::Rust,
                threads: None,
                on_miss: Some(cap),
            },
        )?;
        if !rows.is_empty() {
            return packet(
                r,
                "grep",
                rows.into_iter().map(|v| json!(v)).collect(),
                None,
            );
        }
    }
    let additional = if found.is_empty()
        && let (Some(cap), Some(settings)) = (r.semantic_on_miss, retry)
    {
        match semantic_retry(r, local, cache, settings, cap) {
            Ok(v) => Some(v),
            Err(e) => {
                eprintln!("Local retry unavailable ({e}), keeping the lexical miss");
                None
            }
        }
    } else {
        None
    };
    let found = additional.as_deref().unwrap_or(found);
    if r.tree_on_miss && found.is_empty() {
        let mut fallback = r.clone();
        fallback.limit = Some(r.limit.unwrap_or(5));
        // A miss already validated the catalog (including a requested refresh).
        fallback.refresh = false;
        return browse(&fallback, local, global, cache, r.under.as_deref());
    }
    if r.snippets {
        return snippets::show(r, found, local, global, None);
    }
    if let Some(policy) = r.evidence {
        let expanded;
        let mut passages = Passages::default();
        let found = if let Some(depth) = r.follow_links {
            expanded = expand(r, found, local, global, depth, &mut passages)?;
            &expanded[..]
        } else {
            found
        };
        if r.explain {
            for h in found {
                eprintln!("candidate={}", h.id);
            }
        }
        let remaining = found.get(r.offset..).unwrap_or_default();
        let plan = evidence_plan(remaining, policy, &r.query, r.follow_links.is_some());
        let count = plan.keep;
        if r.explain && policy == Evidence::Cautious {
            eprintln!("cautious keep={}", plan.keep);
        }
        if r.explain && policy == Evidence::Gated {
            eprintln!("gated keep={} on_yes={:?}", plan.keep, plan.on_yes);
        }
        let mut rows = Vec::new();
        // Unescaped IDs and bodies give a lower bound on the JSON size.
        // No later passage can survive trimming if even its empty row
        // cannot fit. An exact tokenizer has different bounds.
        let mut bytes = b"{\"kind\":\"evidence\",\"rows\":[]}\n".len();
        let row_bytes = |id: &str| id.len().saturating_add(br#"["",""]"#.len());
        for h in remaining.iter().take(plan.keep) {
            let body = passages.take(r.format(), local, global, &h.id)?;
            bytes = bytes
                .saturating_add(usize::from(!rows.is_empty()))
                .saturating_add(row_bytes(&h.id))
                .saturating_add(body.len());
            rows.push(Value::Array(vec![json!(h.id), Value::String(body)]));
            if rows.len() >= count {
                break;
            }
            if r.tokenizer.is_none()
                && bytes
                    .saturating_add(1)
                    .saturating_add(row_bytes(&remaining[rows.len()].id))
                    > r.budget as usize
            {
                break;
            }
        }
        if r.explain && r.follow_links.is_some() {
            eprintln!("link body reuses={}", passages.reused);
        }
        let Some(at) = plan.on_yes else {
            return Ok(pack_rows(r, "evidence", rows, None, Some(found.len()))?.0);
        };
        // Compare what would actually be delivered in each case. Do not
        // transmit a passage that cannot change the visible page.
        let (mut out, units) = pack_rows(r, "evidence", rows, None, Some(found.len()))?;
        let visible = out["rows"].as_array().context("missing evidence rows")?;
        if visible.len() <= at {
            if r.explain {
                let unit = if r.tokenizer.is_none() {
                    "byte"
                } else {
                    "token"
                };
                eprintln!("judge skipped={unit}_budget potential=0");
            }
        } else {
            let (smaller, reduced) = pack_rows(
                r,
                "evidence",
                visible[..at].to_vec(),
                None,
                Some(found.len()),
            )?;
            let potential = units.saturating_sub(reduced);
            let threshold = r.judge_min_savings.unwrap_or(1) as usize;
            if potential < threshold {
                if r.explain {
                    eprintln!(
                        "judge skipped=min_savings potential={potential} threshold={threshold}"
                    );
                }
            } else {
                if r.explain {
                    eprintln!("judge potential={potential} threshold={threshold}");
                }
                let started = std::time::Instant::now();
                match decision::sufficient(
                    &r.query,
                    visible[0][1].as_str().context("missing first body")?,
                    (policy == Evidence::Gated).then_some((cache, r.refresh)),
                ) {
                    Ok(None) => {
                        if r.explain {
                            eprintln!("judge skipped=cache_miss");
                        }
                    }
                    Ok(Some((stop, prob, reused))) => {
                        if r.explain {
                            eprintln!(
                                "jev sufficient={stop} confidence={prob:.3} ms={} reused={reused}",
                                started.elapsed().as_millis()
                            );
                        }
                        if plan.accepted(policy, stop, prob) == at {
                            out = smaller;
                        }
                    }
                    Err(e) => eprintln!("Jev evidence fallback: {e}"),
                }
            }
        }
        return Ok(out);
    }
    let rows = found
        .iter()
        .map(|h| {
            if r.summary {
                summary(h)
            } else {
                json!([h.id, h.meta.title])
            }
        })
        .collect();
    packet(r, if r.summary { "summary" } else { "search" }, rows, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn passages_release_capacity_and_skip_large_input() {
        let mut pages = Passages::default();
        let mut large = String::with_capacity(Passages::MAX_BYTES + 1);
        large.push('x');
        pages.keep("project:x.md", large);
        assert_eq!(pages.bytes, 0);
        pages.keep("project:y.md", "small".to_owned());
        let empty = Path::new("");
        assert_eq!(
            pages
                .take(Format::Okf, empty, empty, "project:y.md")
                .unwrap(),
            "small"
        );
        assert_eq!((pages.bytes, pages.reused), (0, 1));
    }
    #[test]
    fn guarded_evidence_preserves_close_hits() {
        let plan = |scores: &[f32], q: &str, follow| {
            let rows: Vec<_> = scores
                .iter()
                .map(|&s| Hit {
                    cosine: Some(s),
                    ..Default::default()
                })
                .collect();
            evidence_plan(&rows, Evidence::Gated, q, follow)
        };
        for scores in [
            &[0.8, 0.79, 0.78][..],
            &[0.77, 0.8, 0.7],
            &[0.8, f32::NAN, 0.6],
            &[0.80, 0.764, 0.763],
        ] {
            assert_eq!(plan(scores, "deploy", false), EvidencePlan::local(3));
        }
        assert_eq!(plan(&[0.80, 0.79], "deploy", false), EvidencePlan::local(2));
        assert_eq!(
            plan(&[0.80, 0.65, 0.60], "deploy", false),
            EvidencePlan::local(1)
        );
        assert_eq!(
            plan(&[0.80, 0.78, 0.70], "deploy", false),
            EvidencePlan::local(2)
        );
        assert_eq!(
            plan(&[0.80, 0.65, 0.60], "배포 비교", false),
            EvidencePlan::local(3)
        );
        assert_eq!(
            plan(&[0.80, 0.65, 0.60], "deploy", true),
            EvidencePlan::local(3)
        );
        assert_eq!(
            plan(&[0.80, 0.75, 0.67], "deploy", false),
            EvidencePlan::ask(2, 1)
        );
        let p = plan(&[0.80, 0.78, 0.75], "deploy", false);
        assert_eq!(p, EvidencePlan::ask(3, 2));
        assert_eq!(p.accepted(Evidence::Gated, true, 0.95), 2);
        assert_eq!(p.accepted(Evidence::Gated, true, 0.94), 3);
        assert_eq!(p.accepted(Evidence::Gated, false, 1.0), 3);
        let no_scores = [Hit::default(), Hit::default()];
        assert_eq!(
            evidence_plan(&no_scores, Evidence::Gated, "deploy", false),
            EvidencePlan::local(2)
        );
        assert_eq!(
            evidence_plan(&no_scores, Evidence::Jev, "deploy", false),
            EvidencePlan::ask(2, 1)
        );
    }
    #[test]
    fn cautious_is_the_no_judge_control_for_gated() {
        for a in [0.0_f32, 0.01, 0.03, 0.045, 0.075] {
            for b in [0.0_f32, 0.015, 0.025, 0.055, 0.1] {
                let hits = [0.8, 0.8 - a, 0.8 - a - b, 0.3].map(|score| Hit {
                    cosine: Some(score),
                    ..Default::default()
                });
                for n in 0..=hits.len() {
                    let control = evidence_plan(&hits[..n], Evidence::Cautious, "probe", false);
                    let gated = evidence_plan(&hits[..n], Evidence::Gated, "probe", false);
                    assert_eq!(control, EvidencePlan::local(gated.keep));
                    assert_eq!(control.accepted(Evidence::Cautious, true, 1.0), gated.keep);
                }
            }
        }
    }
    #[test]
    fn auto_evidence_preserves_ambiguous_hits() {
        let rows: Vec<_> = [0.72, 0.71, 0.6]
            .into_iter()
            .map(|v| Hit {
                cosine: Some(v),
                ..Default::default()
            })
            .collect();
        assert_eq!(evidence_count(&rows, Evidence::Auto, "restart"), 2);
        assert_eq!(evidence_count(&rows[1..], Evidence::Auto, "restart"), 1);
        assert_eq!(evidence_count(&rows, Evidence::Auto, "배포 비교"), 3);
        assert_eq!(evidence_count(&rows, Evidence::All, "restart"), 3);
        assert_eq!(evidence_count(&[], Evidence::First, "restart"), 0);
    }
}
