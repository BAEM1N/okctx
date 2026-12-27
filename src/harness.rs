use super::*;
use clap::CommandFactory;
use serde_json::{Value, json};
#[derive(ValueEnum, Clone, Copy, PartialEq, Debug)]
enum Via {
    Auto,
    Skip,
    Tree,
    Grep,
    Search,
}
#[derive(ValueEnum, Clone, Copy, PartialEq, Debug)]
enum Evidence {
    First,
    Auto,
    All,
}

#[derive(clap::Args)]
pub struct Request {
    /// Query, folder key, or scoped Markdown ID
    query: String,
    #[arg(long, value_enum, default_value = "auto")]
    via: Via,
    /// Read ranked Markdown bodies in one call. Auto limits clear semantic matches.
    #[arg(long, value_enum, conflicts_with_all=["section","summary","focus"])]
    evidence: Option<Evidence>,
    /// Return description and tags with a search hit, or metadata for an ID
    #[arg(long, conflicts_with = "section")]
    summary: bool,
    /// Resolve a unique title and heading locally, or follow a confident single-document decision
    #[arg(long, conflicts_with_all=["section","summary"])]
    focus: bool,
    /// Score every vector in semantic or hybrid mode, bypassing HNSW and routing
    #[arg(long)]
    exact: bool,
    /// Read a numbered section of a scoped document
    #[arg(long)]
    section: Option<usize>,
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
    /// Row offset, or Unicode character offset for a section
    #[arg(long, default_value_t = 0)]
    offset: usize,
    #[arg(long)]
    refresh: bool,
    #[arg(long)]
    explain: bool,
    #[arg(long)]
    mode: Option<Mode>,
    #[arg(long)]
    rrf: bool,
    #[arg(long)]
    rerank: bool,
    #[command(flatten)]
    routing: decision::Options,
}

pub fn schema() -> Result<()> {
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
        json!({
            "version":env!("CARGO_PKG_VERSION"),"commands":commands,
            "context":{"next":"optional offset within this result set",
                "rows":{"evidence":["id","body or null if the page exceeds the budget"],"skip":[],"tree":["key","count or title"],"grep":["id","line","preview"],
                "search":["id","title"],"summary":["id","title","description","tags"],
                "outline":["section","depth","heading"]},"read":"text with id and section"}
        })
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

fn emit(r: &Request, kind: &str, rows: Vec<Value>, text: Option<&str>) -> Result<()> {
    emit_rows(r, kind, rows, text, None)
}
fn emit_rows(
    r: &Request,
    kind: &str,
    mut rows: Vec<Value>,
    text: Option<&str>,
    total: Option<usize>,
) -> Result<()> {
    let tokenizer = r
        .tokenizer
        .as_ref()
        .map(|path| {
            let mut t =
                tokenizers::Tokenizer::from_file(path).map_err(|e| anyhow::anyhow!("{e}"))?;
            t.with_truncation(None)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            t.with_padding(None);
            Ok::<_, anyhow::Error>(t)
        })
        .transpose()?;
    let fits = |v: &Value| -> Result<bool> {
        let s = format!("{v}\n");
        let n = if let Some(t) = &tokenizer {
            t.encode(s, false)
                .map_err(|e| anyhow::anyhow!("{e}"))?
                .len()
        } else {
            s.len()
        };
        Ok(n <= r.budget as usize)
    };
    let mut out = json!({"kind":kind});
    if let Some(body) = text {
        out["id"] = json!(r.query.trim());
        out["section"] = json!(r.section);
        let mut it = body.chars().skip(r.offset);
        let max = (r.budget as usize) * 8;
        let chunk: String = it.by_ref().take(max).collect();
        let more = it.next().is_some();
        let mut n = chunk.chars().count();
        ensure!(n > 0, "section offset out of range");
        loop {
            let prefix: String = chunk.chars().take(n).collect();
            out["text"] = json!(prefix);
            if more || prefix.len() < chunk.len() {
                out["next"] = json!(r.offset + n);
            }
            if fits(&out)? {
                break;
            }
            ensure!(n > 1, "budget too small for section envelope");
            n = n * 3 / 4;
        }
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
    println!("{out}");
    Ok(())
}

fn summary(h: &Hit) -> Value {
    json!([h.id, h.meta.title, h.meta.description, h.meta.tags])
}
fn contains_phrase(query: &str, phrase: &str) -> bool {
    let phrase = phrase.trim().to_lowercase();
    if phrase.is_empty() {
        return false;
    }
    query.match_indices(&phrase).any(|(i, _)| {
        !query[..i].ends_with(char::is_alphanumeric)
            && !query[i + phrase.len()..].starts_with(char::is_alphanumeric)
    })
}

fn focus(r: &mut Request, local: &Path, global: &Path, id: &str, single: bool) -> Result<bool> {
    let path = document(local, global, id)?;
    let raw = fs::read_to_string(path)?;
    let Some((meta, body)) = parse(&raw, id.split_once(':').unwrap().1)? else {
        return Ok(false);
    };
    let query = r.query.trim().to_lowercase();
    if !single && !contains_phrase(&query, &meta.title) {
        return Ok(false);
    }
    let title_lower = meta.title.to_lowercase();
    let hs = sections(body);
    let mut matched = hs.iter().enumerate().filter(|(_, (_, _, title))| {
        title.to_lowercase() != title_lower && contains_phrase(&query, title)
    });
    let selected = match (matched.next(), matched.next()) {
        (Some((i, _)), None) => i,
        (None, None) if hs.len() == 1 && (single || meta.title.to_lowercase() == query) => 0,
        _ => return Ok(false),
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
    emit(r, "read", vec![], Some(&body[start..end]))?;
    Ok(true)
}

pub fn run(
    mut r: Request,
    home: &Path,
    local: PathBuf,
    global: PathBuf,
    cache: &Path,
) -> Result<()> {
    let q = r.query.trim();
    ensure!(!q.is_empty(), "empty query");
    let scoped = q.starts_with("project:") || q.starts_with("global:");
    if r.evidence.is_some() || r.exact {
        ensure!(
            matches!(r.via, Via::Auto | Via::Search) && (!scoped || r.via == Via::Search),
            "--evidence and --exact require a search query"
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
            let path = document(&local, &global, q)?;
            let raw = fs::read_to_string(path)?;
            let (meta, body) =
                parse(&raw, &q[q.find(':').unwrap() + 1..])?.context("not a concept")?;
            if r.summary {
                return emit(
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
            let hs = sections(body);
            if let Some(n) = r.section {
                let &(start, level, _) = hs.get(n.wrapping_sub(1)).context("invalid section")?;
                let end = hs[n..]
                    .iter()
                    .find(|h| h.1 <= level)
                    .map_or(body.len(), |h| h.0);
                return emit(&r, "read", vec![], Some(&body[start..end]));
            }
            return emit(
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
        Via::Auto if r.mode.is_some() => Via::Search,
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
    if via == Via::Skip {
        return emit(&r, "skip", vec![], None);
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
            limit.unwrap_or(5),
            r.explain,
            r.refresh,
        )?;
        return emit(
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
    let search_settings = if via == Via::Search {
        let mut settings = Settings::resolve(
            home,
            r.mode,
            None,
            None,
            std::mem::take(&mut r.routing),
            false,
        )?;
        r.mode = settings.search_mode(r.mode, r.exact)?;
        if !r.focus
            && !r.rerank
            && !r.refresh
            && branch.is_none()
            && settings.mode == Mode::Bm25
            && (r.mode.is_some() || settings.routing.provider == decision::Provider::Off)
            && let Ok(found) = postings::shortlist(
                &local,
                &global,
                r.scope,
                cache,
                q,
                limit.unwrap_or(5),
                r.explain,
            )
        {
            return emit_hits(&r, &found, &local, &global);
        }
        Some(settings)
    } else {
        None
    };
    let mut hits = tree::collect(
        local.clone(),
        global.clone(),
        r.scope,
        branch,
        cache,
        !r.refresh,
        r.refresh,
    )?;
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
    if via == Via::Tree {
        let v = tree::show(hits, branch, r.offset, limit.unwrap_or(100) + 1)?;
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
        return emit(&r, "tree", rows, None);
    }
    let settings = search_settings.unwrap();
    let q = q.to_owned();
    if r.focus
        && !decision::comparison(&q)
        && r.offset == 0
        && r.mode.is_none_or(|m| m == Mode::Bm25)
    {
        let lower = q.to_lowercase();
        let mut matches = hits
            .iter()
            .filter(|h| contains_phrase(&lower, &h.meta.title));
        if let Some(hit) = matches.next()
            && matches.next().is_none()
            && focus(&mut r, &local, &global, &hit.id, false)?
        {
            return Ok(());
        }
    }
    let (found, single) = retrieve(
        hits, &q, cache, settings, r.mode, r.explain, limit, r.refresh, r.rrf, r.rerank, true,
    )?;
    if r.focus
        && single
        && r.offset == 0
        && let Some(hit) = found.first()
        && focus(&mut r, &local, &global, &hit.id, true)?
    {
        return Ok(());
    }
    emit_hits(&r, &found, &local, &global)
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
fn emit_hits(r: &Request, found: &[Hit], local: &Path, global: &Path) -> Result<()> {
    if let Some(policy) = r.evidence {
        if r.explain {
            for h in found {
                eprintln!("candidate={}", h.id);
            }
        }
        let remaining = found.get(r.offset..).unwrap_or_default();
        let count = evidence_count(remaining, policy, &r.query);
        let mut rows = Vec::new();
        // Avoid loading more pages when even unescaped bodies exhaust the byte budget.
        let mut bytes = 0usize;
        for h in remaining.iter().take(count) {
            let raw = fs::read_to_string(document(local, global, &h.id)?)?;
            let (_, body) =
                parse(&raw, h.id.split_once(':').unwrap().1)?.context("not a concept")?;
            bytes = bytes.saturating_add(body.len());
            rows.push(json!([h.id, body]));
            if r.tokenizer.is_none() && bytes > r.budget as usize {
                break;
            }
        }
        return emit_rows(r, "evidence", rows, None, Some(found.len()));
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
    emit(r, if r.summary { "summary" } else { "search" }, rows, None)
}

#[cfg(test)]
mod tests {
    use super::*;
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
