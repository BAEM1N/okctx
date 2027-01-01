//! Read-only JSON Lines requests. User-selected roots, network policy, model,
//! on-miss settings and tokenizer are fixed by the command line.
use super::*;
use std::io::{self, BufRead, Read, Write};

pub(super) const MAX_LINE: u64 = 1_048_576;

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum PathMatch {
    Contains,
    Prefix,
}
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum View {
    Outline,
    Summary,
    Inspect,
    Full,
    Tree,
    Handoffs,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Line {
    Number(usize),
    Range(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Turn {
    query: Option<String>,
    literal: Option<bool>,
    path: Option<PathMatch>,
    count: Option<bool>,
    snippets: Option<bool>,
    also: Option<Vec<String>>,
    focus: Option<bool>,
    id: Option<String>,
    view: Option<View>,
    section: Option<usize>,
    line: Option<Line>,
    offset: Option<usize>,
    limit: Option<u32>,
    budget: Option<u32>,
    under: Option<String>,
    cite: Option<bool>,
    if_revision: Option<String>,
}

fn decode(base: &Request, s: &str) -> Result<Request> {
    let mut r = base.clone();
    if !s.trim_start().starts_with('{') {
        r.query = serde_json::from_str::<String>(s).context("expected a JSON string or object")?;
        return Ok(r);
    }
    let turn: Turn = serde_json::from_str(s).context("invalid stream request")?;
    apply(r, turn)
}

// An MCP tool cannot inspect provenance or ask for handoffs. Only the
// documented local presentation options are available to the caller.
pub(super) fn tool(base: &Request, arguments: Value) -> Result<Request> {
    let fields = arguments.as_object().context("expected an object")?;
    ensure!(fields.values().all(|v| !v.is_null()), "omit unused fields");
    let turn: Turn = serde_json::from_value(arguments).context("invalid context arguments")?;
    ensure!(
        !matches!(turn.view, Some(View::Inspect | View::Handoffs)),
        "view unavailable to tools"
    );
    apply(base.clone(), turn)
}
fn apply(mut r: Request, turn: Turn) -> Result<Request> {
    ensure!(
        r.section.is_none()
            && r.line.is_none()
            && !r.inspect
            && !r.full
            && !r.handoffs
            && r.if_revision.is_none(),
        "use JSON strings when a document selector is fixed at startup"
    );
    if let Some(b) = turn.budget {
        ensure!(
            (32..=r.budget).contains(&b),
            "request exceeds the stream budget or is below 32"
        );
        r.budget = b;
    }
    if let Some(limit) = turn.limit {
        ensure!(
            (1..=r.limit.unwrap_or(100)).contains(&limit),
            "request limit outside stream bounds"
        );
        r.limit = Some(limit);
    }
    if let Some(offset) = turn.offset {
        r.offset = offset;
    }
    r.cite |= turn.cite.unwrap_or(false);
    match (turn.query, turn.id) {
        (Some(q), None) => {
            ensure!(
                turn.line.is_none()
                    && turn.section.is_none()
                    && turn.view.is_none()
                    && turn.if_revision.is_none(),
                "document selectors require id"
            );
            ensure!(
                !q.trim().starts_with("project:") && !q.trim().starts_with("global:"),
                "use id for a scoped key"
            );
            if let Some(folder) = turn.under {
                let branch = tree::branch(&folder)?;
                let allowed = r.under.as_deref().map(tree::branch).transpose()?;
                ensure!(
                    allowed.as_ref().is_none_or(|root| branch.starts_with(root))
                        && !(matches!(r.scope, Scope::Project) && branch.starts_with("global:"))
                        && !(matches!(r.scope, Scope::Global) && branch.starts_with("project:")),
                    "outside requested scope"
                );
                r.under = Some(branch);
            }
            // A default applies to ranked searches only. Path and literal
            // queries have their own rows.
            let ranked =
                turn.path.is_none() && turn.literal != Some(true) && turn.focus != Some(true);
            r.snippets = turn.snippets.unwrap_or(r.snippets && ranked);
            if let Some(also) = turn.also {
                r.also = also;
            }
            ensure!(
                r.also.len() <= 4 && r.also.iter().all(|s| !s.trim().is_empty()),
                "also takes up to four non-empty queries"
            );
            r.focus |= turn.focus.unwrap_or(false);
            ensure!(
                !(r.focus && r.snippets)
                    && (!(r.focus || r.snippets)
                        || (!r.summary
                            && r.evidence.is_none()
                            && matches!(r.via, Via::Auto | Via::Search)))
                    && !(r.focus
                        && (r.exact
                            || r.tree_on_miss
                            || r.grep_on_miss.is_some()
                            || r.semantic_on_miss.is_some())),
                "choose compatible query options"
            );
            if let Some(path) = turn.path {
                ensure!(
                    r.via == Via::Auto
                        && turn.literal != Some(true)
                        && !r.exact
                        && !r.focus
                        && !r.snippets
                        && !r.summary
                        && r.evidence.is_none()
                        && !r.rrf
                        && !r.rerank,
                    "choose only one query selector"
                );
                r.via = match path {
                    PathMatch::Contains => Via::Path,
                    PathMatch::Prefix => Via::Prefix,
                };
                r.count = turn.count.unwrap_or(false);
                r.mode = None;
                r.tree_on_miss = false;
                r.semantic_on_miss = None;
                r.grep_on_miss = None;
            } else {
                ensure!(turn.count.is_none(), "count requires a path selector");
            }
            if turn.literal == Some(true) {
                ensure!(
                    r.via == Via::Auto
                        && !r.exact
                        && !r.focus
                        && !r.snippets
                        && !r.summary
                        && r.evidence.is_none(),
                    "literal needs automatic routing without passage or summary flags"
                );
                r.via = Via::Grep;
                r.mode = None;
            }
            r.query = q;
        }
        (None, Some(id)) => {
            ensure!(
                turn.literal.is_none()
                    && turn.snippets.is_none()
                    && turn.also.is_none()
                    && turn.focus.is_none()
                    && turn.path.is_none()
                    && turn.count.is_none(),
                "literal, snippets, also, focus and path options require query"
            );
            ensure!(
                turn.under.is_none(),
                "under is for queries. Open an explicit folder ID instead"
            );
            let id = id.trim();
            ensure!(
                id.starts_with("project:") || id.starts_with("global:"),
                "expected a scoped id"
            );
            ensure!(
                r.via == Via::Auto,
                "use the default --via auto for ID requests"
            );
            // Only the ID or folder branch in one() may handle this request.
            // Never feed an ID into the search fallback or a remote route.
            let doc = id.ends_with(".md");
            let key = if doc {
                id.to_owned()
            } else {
                tree::branch(id)?
            };
            ensure!(
                usize::from(turn.view.is_some())
                    + usize::from(turn.section.is_some())
                    + usize::from(turn.line.is_some())
                    <= 1,
                "choose a single document selector"
            );
            ensure!(
                doc || (turn.section.is_none()
                    && turn.line.is_none()
                    && turn.if_revision.is_none()),
                "reading a passage requires a document id"
            );
            r.query = key;
            r.focus = false;
            r.snippets = false;
            r.also.clear();
            r.summary = false;
            r.mode = None;
            r.exact = false;
            r.evidence = None;
            r.follow_links = None;
            r.judge_min_savings = None;
            r.if_revision = turn.if_revision;
            if let Some(n) = turn.section {
                ensure!(n > 0, "expected a positive section number");
                r.section = Some(n);
            }
            if let Some(line) = turn.line {
                let value = match line {
                    Line::Number(n) => n.to_string(),
                    Line::Range(s) => s,
                };
                r.line = Some(value.parse().map_err(anyhow::Error::msg)?);
            }
            match turn.view {
                None => (),
                Some(View::Outline) if doc => (),
                Some(View::Summary) if doc => r.summary = true,
                Some(View::Inspect) if doc && !r.markdown() => r.inspect = true,
                Some(View::Full) if doc => r.full = true,
                Some(View::Tree) if !doc => (),
                Some(View::Handoffs) if !doc && !r.markdown() => r.handoffs = true,
                _ => anyhow::bail!("view unavailable for this id"),
            }
        }
        _ => anyhow::bail!("supply exactly one of query and id"),
    }
    Ok(r)
}

pub(super) fn protocol() -> Value {
    json!({
        "version":1,
        "input":"One JSON string or object per line. Specify query or id, never both.",
        "max_line_bytes":MAX_LINE,
        "shared":["offset","limit","budget","cite"],
        "query":["under","literal","snippets","also","focus","path","count"],
        "path":"contains or prefix, case-sensitive relative to under. count=true returns one total instead of IDs.",
        "id":["view","section","line","if_revision"],
        "document_views":["outline","summary","inspect","full"],
        "folder_views":["tree","handoffs"],
        "selectors":"Choose one of view, section, line. Markdown excludes inspect and handoffs. Use --via auto.",
        "bounds":"under may only narrow scope. budget and limit cannot exceed CLI bounds. Policy, paths and providers are fixed.",
        "errors":"One kind=error per bad request. Optional code. Details on stderr.",
        "examples":[{"query":"release"},{"query":"release","snippets":true,"cite":true},{"id":"project:"},{"id":"project:release.md","cite":true},{"id":"project:release.md","section":2,"offset":0},{"id":"project:release.md","line":"8-10"}]
    })
}

// A turn can narrow its search but cannot change the client's subscriptions.
pub(super) fn sync(
    live: &mut watch::Live,
    base: &Request,
    local: &Path,
    global: &Path,
    cache: &Path,
) -> Result<()> {
    if base.watch {
        live.sync(postings::Selection {
            roots: [local, global],
            scope: base.scope,
            cache,
            format: base.format(),
            branch: base.under.as_deref(),
        })?;
    }
    Ok(())
}

pub(super) fn run(
    r: &Request,
    home: &Path,
    local: &Path,
    global: &Path,
    cache: &Path,
) -> Result<()> {
    ensure!(
        r.query == "-",
        "use context - --stream with one JSON string or object per line"
    );
    native::start_stream();
    let _session = store::stream(cache, r.stable_index);
    let mut live = watch::Live::default();
    let mut shown = snippets::Shown::default();
    frames(|line| {
        let object = line.iter().find(|c| !c.is_ascii_whitespace()) == Some(&b'{');
        let req = (|| -> Result<Request> {
            ensure!(
                line.len() as u64 <= MAX_LINE,
                "stream request exceeds 1 MiB"
            );
            decode(r, std::str::from_utf8(line)?)
        })();
        let invalid = req.is_err();
        let cap = req.as_ref().map_or(r.budget, |q| q.budget);
        let outcome = req.and_then(|q| {
            sync(&mut live, r, local, global, cache)?;
            one(q, home, local.to_owned(), global.to_owned(), cache)
        });
        match outcome {
            Ok(mut v) => {
                if r.no_repeat {
                    shown.shorten(&mut v);
                }
                println!("{v}")
            }
            Err(e) => {
                eprintln!("stream query failed: {e}");
                let mut reply = json!({"kind":"error"});
                if object {
                    let code = if invalid {
                        "invalid"
                    } else if e.is::<page::Changed>() {
                        "stale"
                    } else if e
                        .downcast_ref::<io::Error>()
                        .is_some_and(|v| v.kind() == io::ErrorKind::NotFound)
                    {
                        "missing"
                    } else {
                        "failed"
                    };
                    let detail = json!({"kind":"error","code":code});
                    // A tokenizer might itself be unavailable. Use the same
                    // compact error as string requests for tokenized sessions.
                    if r.tokenizer.is_none() && detail.to_string().len() < cap as usize {
                        reply = detail;
                    }
                }
                println!("{reply}");
            }
        }
        Ok(())
    })
}

// Stdio transports share the same bounded input reader. Discard the rest of
// an oversized line before returning one error so the next frame is aligned.
pub(super) fn frames(mut handle: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
    let mut input = io::stdin().lock();
    let mut buffer = Vec::with_capacity(1024);
    loop {
        buffer.clear();
        if input
            .by_ref()
            .take(MAX_LINE + 2)
            .read_until(b'\n', &mut buffer)?
            == 0
        {
            break;
        }
        if !buffer.ends_with(b"\n") && buffer.len() as u64 > MAX_LINE {
            input.skip_until(b'\n')?;
        }
        let line = buffer.strip_suffix(b"\n").unwrap_or(&buffer);
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        handle(line)?;
        io::stdout().flush()?;
    }
    Ok(())
}
