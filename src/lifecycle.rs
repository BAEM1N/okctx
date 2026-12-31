//! Model-free project ingestion, source snapshots and reviewed writes.
use super::*;
use serde_json::{Value, json};
use std::io::{Read, Write};

#[derive(clap::Args)]
pub struct Init {
    /// Import these project-relative Markdown files instead of standard entry documents
    #[arg(long)]
    from: Vec<String>,
    /// Create missing concepts after inspecting the dry run
    #[arg(long)]
    write: bool,
}

#[derive(clap::Args)]
pub struct Handoff {
    /// New project filename, for example release-handoff.md
    name: String,
    #[arg(long)]
    goal: String,
    #[arg(long)]
    done: String,
    #[arg(long)]
    next: String,
    /// Checks actually performed and their results, or "not tested"
    #[arg(long)]
    check: String,
    #[arg(long)]
    blocked: Option<String>,
    #[arg(long)]
    author: Option<String>,
    #[arg(long)]
    track: Vec<String>,
    /// Related project concept ID
    #[arg(long)]
    related: Vec<String>,
    /// Without this flag print a draft
    #[arg(long)]
    save: bool,
}

fn source(local: &Path, key: &str) -> Result<Vec<u8>> {
    ensure!(
        !key.contains([':', '\\', '\0', '\n', '\r'])
            && key.split('/').all(|s| !s.is_empty() && !s.starts_with('.')),
        "expected a visible project-relative path"
    );
    let abs = std::path::absolute(local)?;
    let mut root = abs.parent().context("missing project root")?.to_path_buf();
    if abs.ends_with("docs/okf") {
        root.pop();
    }
    let root = root.canonicalize()?;
    let mut path = root.clone();
    for part in key.split('/') {
        path.push(part);
        ensure!(!path.symlink_metadata()?.is_symlink(), "source link");
    }
    ensure!(
        path.is_file() && path.canonicalize()?.starts_with(root),
        "invalid source"
    );
    let mut data = vec![];
    fs::File::open(path)?
        .take(1_048_577)
        .read_to_end(&mut data)?;
    ensure!(data.len() <= 1_048_576, "source exceeds 1 MiB");
    Ok(data)
}
pub fn digest(raw: &[u8]) -> String {
    blake3::hash(raw).to_hex().to_string()
}

pub fn track(meta: &mut Value, local: &Path, files: &[String]) -> Result<()> {
    ensure!(
        files.is_empty() || meta["x-okctx-inputs"].is_null() || meta["x-okctx-inputs"].is_object(),
        "invalid x-okctx-inputs map"
    );
    for key in files {
        let raw = source(local, key).with_context(|| format!("cannot track {key}"))?;
        meta["x-okctx-inputs"][key] = json!(digest(&raw));
    }
    Ok(())
}

pub fn checks(meta: &Value, local: &Path) -> Vec<Value> {
    meta["x-okctx-inputs"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, hash)| {
            let state = match source(local, key) {
                Ok(bytes) if hash.as_str() == Some(&digest(&bytes)) => "unchanged",
                Ok(_) => "changed",
                Err(_) => "unavailable",
            };
            json!([key, state])
        })
        .collect()
}

pub fn inspect(local: &Path, id: &str, raw: &str, meta: &Meta, body: &str) -> Result<Vec<Value>> {
    let v = knowledge::front(raw)?;
    let mut rows = vec![json!([
        "revision",
        digest(raw.as_bytes()),
        meta.version,
        meta.author,
        meta.updated
    ])];
    let state = trust::evaluate(id, &v, chrono::Utc::now());
    let mut reviews = state.reviews.into_iter();
    rows.push(
        reviews
            .next()
            .unwrap_or_else(|| json!(["review", null, null])),
    );
    if id.starts_with("project:") {
        for pair in checks(&v, local) {
            rows.push(json!(["input", pair[0], pair[1]]));
        }
    }
    rows.push(json!([
        "trust",
        state.tier,
        state.current,
        state.prior,
        state.invalid
    ]));
    rows.push(json!([
        "lifecycle",
        state.status,
        state.expiry,
        v["stale_after"],
        state.replacement
    ]));
    for s in knowledge::items(&v["sources"]) {
        if let Some(url) = s["resource"].as_str() {
            rows.push(json!(["source", url]));
        }
    }
    for target in knowledge::links(id, body) {
        rows.push(json!(["link", target]));
    }
    rows.extend(reviews);
    Ok(rows)
}

// A sibling staging file doubles as the writer lock. Never unlink another writer's file.
pub fn publish(
    local: &Path,
    path: &Path,
    draft: &str,
    expect: Option<&str>,
    cache: &Path,
) -> Result<()> {
    fs::create_dir_all(local)?;
    ensure!(
        !local.symlink_metadata()?.is_symlink(),
        "refuse linked bundle"
    );
    write_reviewed(path, draft, expect)?;
    invalidate(local, cache)
}

pub(crate) fn write_reviewed(path: &Path, draft: &str, expect: Option<&str>) -> Result<()> {
    let stage = path.with_extension("md.okctx-tmp");
    let mut pending =
        fs::File::create_new(&stage).context("staging file exists or cannot be created")?;
    let outcome = (|| -> Result<()> {
        if expect.is_some() {
            let meta = path.symlink_metadata()?;
            ensure!(
                meta.is_file() && !grep::is_link(&meta) && !meta.permissions().readonly(),
                "expected writable regular file"
            );
            #[cfg(unix)]
            pending
                .set_permissions(meta.permissions())
                .context("preserve permissions")?;
        }
        pending.write_all(draft.as_bytes())?;
        pending.sync_all()?;
        drop(pending);
        if let Some(expected) = expect {
            // A Windows scanner can temporarily deny replacement. Recheck the
            // revision on every attempt and never remove the original first.
            let mut attempts = 0;
            loop {
                ensure!(
                    path.symlink_metadata()
                        .is_ok_and(|m| m.is_file() && !grep::is_link(&m))
                        && digest(&fs::read(path)?) == expected,
                    "revision changed, review again"
                );
                match fs::rename(&stage, path) {
                    Ok(()) => break,
                    Err(e)
                        if cfg!(windows)
                            && matches!(e.raw_os_error(), Some(5 | 32 | 33))
                            && attempts < 5 =>
                    {
                        std::thread::sleep(std::time::Duration::from_millis(15 << attempts));
                        attempts += 1;
                    }
                    Err(e) => return Err(e).context("replace reviewed document"),
                }
            }
        } else {
            fs::hard_link(&stage, path).context("create new file without overwriting")?;
        }
        Ok(())
    })();
    // A successful rename released the staging name. Another writer could own it.
    if expect.is_none() || outcome.is_err() {
        let _ = fs::remove_file(&stage);
    }
    outcome
}

fn invalidate(local: &Path, cache: &Path) -> Result<()> {
    // Cached search must see new notes before the normal 60-second scan.
    if cache.join("search.sqlite3").is_file() {
        let invalidated = store::open(cache).and_then(|db| {
            db.execute(
                "UPDATE bundles_v2 SET checked=0,revision=revision+1 WHERE root=?",
                [local.canonicalize()?.as_os_str().as_encoded_bytes()],
            )?;
            Ok(())
        });
        if invalidated.is_err() {
            eprintln!("saved, use --refresh for the next lookup");
        }
    }
    Ok(())
}

pub fn init(args: Init, local: &Path, cache: &Path) -> Result<()> {
    let defaults = args.from.is_empty();
    let inputs = if defaults {
        ["README.md", "CONTRIBUTING.md", "AGENTS.md", "CLAUDE.md"]
            .map(String::from)
            .to_vec()
    } else {
        args.from
    };
    let mut plan = Vec::new();
    let mut drafts = BTreeMap::new();
    for key in inputs {
        ensure!(key.ends_with(".md"), "expected Markdown input");
        let raw = match source(local, &key) {
            Ok(raw) => raw,
            Err(e)
                if defaults
                    && e.downcast_ref::<std::io::Error>()
                        .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
            {
                continue;
            }
            Err(e) => return Err(e.context(key)),
        };
        let body = std::str::from_utf8(&raw)?
            .trim_start_matches('\u{feff}')
            .trim();
        ensure!(!body.is_empty(), "empty input {key}");
        let name = format!("import-{}", key.replace('/', "-").to_lowercase());
        let path = local.join(&name);
        let title = sections(body)
            .into_iter()
            .find(|h| h.1 == 1 && !h.2.is_empty())
            .map(|h| h.2)
            .unwrap_or(&key);
        let lead = body
            .lines()
            .map(str::trim)
            .find(|s| s.starts_with(char::is_alphanumeric))
            .unwrap_or(title);
        // Date-only fields mean midnight UTC. A local date can be a future event.
        let date = chrono::Utc::now().date_naive().to_string();
        let hash = digest(&raw);
        let meta = json!({"type":"Reference","title":title,"description":lead.chars().take(180).collect::<String>(),"tags":["import"],"generated":{"by":concat!("okctx/",env!("CARGO_PKG_VERSION")),"at":date},"x-okctx-created":date,"x-okctx-version":"1.0.0","x-okctx-inputs":{(key.clone()):hash}});
        let state = if path.try_exists()? {
            let doc = document(local, local, &format!("project:{name}"))?;
            let old = knowledge::front(&fs::read_to_string(doc)?)?;
            match old["x-okctx-inputs"].get(&key) {
                Some(v) if v == &hash => "unchanged",
                Some(_) => "review",
                None => "conflict",
            }
        } else {
            let draft = knowledge::render(meta, body)?;
            ensure!(
                drafts.insert(path, draft).is_none(),
                "duplicate destination"
            );
            if args.write { "created" } else { "planned" }
        };
        plan.push(json!({"source":key,"id":format!("project:{name}"),"status":state}));
    }
    if args.write {
        fs::create_dir_all(local)?;
        ensure!(
            !local.symlink_metadata()?.is_symlink(),
            "refuse linked bundle"
        );
        for (path, draft) in drafts {
            publish(local, &path, &draft, None, cache)?;
        }
    }
    println!("{}", json!({"imports":plan,"hook":"okctx agent hook"}));
    Ok(())
}

pub fn handoff(a: Handoff, local: &Path, global: &Path, cache: &Path) -> Result<()> {
    for value in [&a.goal, &a.done, &a.next, &a.check]
        .into_iter()
        .chain(a.blocked.iter())
    {
        ensure!(
            !value.trim().is_empty() && !value.contains(['\r', '\n', '\0']),
            "use nonempty single-line handoff fields"
        );
    }
    let mut body = format!(
        "# {}\n\n{}\n\n## Done\n{}\n\n## Checks\n{}\n\n## Blockers\n{}\n\n## Next\n{}\n",
        a.goal,
        a.next,
        a.done,
        a.check,
        a.blocked.as_deref().unwrap_or("None reported"),
        a.next
    );
    for id in a.related {
        let key = id.strip_prefix("project:").context("expected project ID")?;
        ensure!(
            !key.contains(['<', '>', '\n', '\r', '#', '?']),
            "invalid related path"
        );
        document(local, global, &id)?;
        body.push_str(&format!("\n[Related](<{key}>)\n"));
    }
    knowledge::note(
        knowledge::Capture {
            kind: Some("Handoff".into()),
            description: Some(a.next),
            author: a.author,
            track: a.track,
            save: a.save.then_some(a.name),
            ..Default::default()
        },
        &body,
        local,
        global,
        cache,
    )
}

#[derive(clap::ValueEnum, Clone, Copy)]
enum Phase {
    Start,
    Finish,
}
#[derive(clap::Args)]
pub struct Session {
    #[arg(value_enum)]
    phase: Phase,
    /// Respect setup toggles when invoked from generated agent instructions
    #[arg(long)]
    configured: bool,
    #[arg(long, default_value_t = 0)]
    offset: usize,
    #[arg(long,default_value_t=5,value_parser=clap::value_parser!(u32).range(1..=100))]
    limit: u32,
    #[arg(long,default_value_t=1024,value_parser=clap::value_parser!(u32).range(64..=1000000))]
    budget: u32,
}

pub fn session(a: Session, local: PathBuf, global: PathBuf, cache: &Path) -> Result<()> {
    if a.configured {
        let cfg = Settings::resolve(
            &env::home_dir().context("home")?,
            None,
            None,
            None,
            Default::default(),
            false,
        )?;
        if !match a.phase {
            Phase::Start => cfg.handoff,
            Phase::Finish => cfg.review,
        } {
            println!("{}", json!({"kind":"skip","rows":[]}));
            return Ok(());
        }
    }
    let mut rows = vec![];
    let kind = match a.phase {
        Phase::Start => {
            let mut hits = tree::collect(
                local.clone(),
                global.clone(),
                Scope::Project,
                None,
                cache,
                true,
                false,
            )?;
            hits.retain(|h| h.meta.kind == "Handoff");
            hits.sort_by(|a, b| {
                b.meta
                    .updated
                    .cmp(&a.meta.updated)
                    .then_with(|| a.id.cmp(&b.id))
            });
            for h in hits {
                rows.push(json!([
                    h.id,
                    h.meta.updated,
                    h.meta.title,
                    h.meta.description
                ]));
            }
            "resume"
        }
        Phase::Finish => {
            let report = knowledge::review(local, global, cache)?;
            for (id, node) in report["documents"].as_object().unwrap() {
                if node["needs_review"] == true {
                    let reason = if node["inputs"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|v| v[1] != "unchanged")
                    {
                        "input"
                    } else if node["missing"] != json!([]) {
                        "missing"
                    } else if let Some(issue) = node["review_reason"].as_str() {
                        issue
                    } else if node["status"] != "current" {
                        node["status"].as_str().unwrap()
                    } else {
                        "related"
                    };
                    rows.push(json!([id, reason]));
                }
            }
            for (k, ids) in report["duplicates"].as_object().unwrap() {
                let reason = if k.starts_with("body:") {
                    "duplicate_body"
                } else {
                    "duplicate_title"
                };
                for id in &ids.as_array().unwrap()[1..] {
                    rows.push(json!([id, reason, ids[0]]));
                }
            }
            "review"
        }
    };
    let mut data = json!({"kind":kind,"total":rows.len(),"rows":[]});
    let mut pos = a.offset;
    for row in rows.iter().skip(a.offset).take(a.limit as usize) {
        let mut next = data.clone();
        next["rows"].as_array_mut().unwrap().push(row.clone());
        if pos + 1 < rows.len() {
            next["next"] = json!(pos + 1);
        } else {
            next.as_object_mut().unwrap().remove("next");
        }
        if next.to_string().len() >= a.budget as usize {
            if pos != a.offset {
                break;
            }
            next["rows"] = json!([[row[0], null]]);
            ensure!(
                next.to_string().len() < a.budget as usize,
                "budget too small for one ID"
            );
        }
        data = next;
        pos += 1;
    }
    println!("{data}");
    Ok(())
}
