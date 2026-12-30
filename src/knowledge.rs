use super::*;
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(clap::Args, Default)]
pub struct Capture {
    #[arg(long)]
    pub(crate) description: Option<String>,
    #[arg(long)]
    pub(crate) kind: Option<String>,
    #[arg(long)]
    pub(crate) author: Option<String>,
    #[arg(long = "tag")]
    pub(crate) tags: Vec<String>,
    #[arg(long)]
    pub(crate) source: Vec<String>,
    /// Revise existing metadata, preserving creation date and unknown fields
    #[arg(long)]
    pub(crate) update: Option<String>,
    /// New revision number (defaults to patch increment)
    #[arg(long)]
    pub(crate) version: Option<semver::Version>,
    /// Create a new file in the project root without replacing existing files
    #[arg(long, conflicts_with = "update")]
    pub(crate) save: Option<String>,
    /// Record or refresh the digest of a project-relative input (repeatable)
    #[arg(long)]
    pub(crate) track: Vec<String>,
    /// Record an actual review completed today, with an explicit reviewer identity
    #[arg(long)]
    pub(crate) verified_by: Option<String>,
    /// Commit a reviewed project revision, requiring --expect
    #[arg(long,requires_all=["update","expect"])]
    pub(crate) apply: bool,
    /// Current revision digest from context ID --inspect
    #[arg(long, requires = "apply")]
    pub(crate) expect: Option<String>,
}
pub(crate) fn front(raw: &str) -> Result<Value> {
    let yaml = raw
        .trim_start_matches('\u{feff}')
        .lines()
        .skip(1)
        .take_while(|l| l.trim_end() != "---")
        .collect::<Vec<_>>()
        .join("\n");
    Ok(serde_yaml_ng::from_str(&yaml)?)
}
pub fn capture(c: Capture, local: &Path, global: &Path, cache: &Path) -> Result<()> {
    use std::io::Read;
    let mut raw = String::new();
    std::io::stdin().take(1_048_577).read_to_string(&mut raw)?;
    ensure!(raw.len() <= 1_048_576, "note exceeds 1 MiB");
    note(c, &raw, local, global, cache)
}
pub(crate) fn note(c: Capture, raw: &str, local: &Path, global: &Path, cache: &Path) -> Result<()> {
    let body = raw.trim_start_matches('\u{feff}').trim();
    let mut lines = body.lines();
    let title = lines
        .next()
        .and_then(|s| s.strip_prefix("# "))
        .context("start the note with # Title")?
        .trim();
    ensure!(
        sections(body).iter().filter(|s| s.1 == 1).count() == 1,
        "expected one note per capture"
    );
    let intro = lines
        .find(|l| !l.trim().is_empty())
        .map(str::trim)
        .filter(|s| !s.starts_with(['#', '`', '~', '>', '|', '-', '*', '<']));
    let desc = c
        .description
        .as_deref()
        .or(intro)
        .context("provide --description or a lead sentence")?;
    let by = c
        .author
        .unwrap_or_else(|| format!("okctx/{}", env!("CARGO_PKG_VERSION")));
    ensure!(
        trust::actor(&by),
        "expected human:id, team:id or tool/version"
    );
    ensure!(
        [title, desc, &by]
            .into_iter()
            .chain(
                c.kind
                    .iter()
                    .chain(&c.tags)
                    .chain(&c.source)
                    .map(String::as_str)
            )
            .all(|s| !s.trim().is_empty() && !s.contains(['\r', '\n', '\0'])),
        "expected single-line fields"
    );
    let now = chrono::Utc::now();
    let today = now.date_naive().to_string();
    let mut meta = json!({"type":"Reference","tags":[],"x-okctx-created":today});
    let mut version = semver::Version::new(1, 0, 0);
    if let Some(id) = &c.update {
        ensure!(
            id.starts_with("project:") || (!c.apply && c.track.is_empty()),
            "apply and track require project scope"
        );
        let prior = fs::read_to_string(document(local, global, id)?)?;
        let (old, _) = parse(&prior, id)?.context("not a concept")?;
        meta = front(&prior)?;
        if let Some(last) = old.updated.as_deref().and_then(trust::instant) {
            ensure!(last <= now, "future revision");
        }
        if let Some(v) = old.version {
            let prev = semver::Version::parse(&v)?;
            if let Some(ref next) = c.version {
                ensure!(next.cmp_precedence(&prev).is_gt(), "version must increase");
            } else {
                version = semver::Version::new(
                    prev.major,
                    prev.minor,
                    prev.patch.checked_add(1).context("version overflow")?,
                );
            }
        }
    }
    meta["title"] = json!(title);
    meta["description"] = json!(desc);
    if let Some(k) = c.kind {
        meta["type"] = json!(k)
    }
    let generated = trust::generation(&meta, now)?;
    if items(&meta["generated"]).is_empty() {
        meta["generated"] = json!({});
    }
    ensure!(meta["generated"].is_object(), "invalid generated metadata");
    meta["generated"]["by"] = json!(by);
    meta["generated"]["at"] = json!(generated);
    meta["x-okctx-version"] = json!(c.version.unwrap_or(version).to_string());
    for t in c.tags {
        let tags = trust::list(&mut meta, "tags")?;
        if !tags.iter().any(|v| v == &t) {
            tags.push(json!(t));
        }
    }
    for s in c.source {
        let sources = trust::list(&mut meta, "sources")?;
        if !sources.iter().any(|v| v["resource"] == s) {
            sources.push(json!({"resource":s}))
        }
    }
    lifecycle::track(&mut meta, local, &c.track)?;
    if let Some(reviewer) = c.verified_by {
        trust::add(&mut meta, local, &reviewer, &generated)?;
    }
    let draft = render(meta, body)?;
    if let Some(expected) = c.expect {
        let id = c.update.context("missing project ID")?;
        let path = document(local, global, &id)?;
        lifecycle::publish(local, &path, &draft, Some(&expected), cache)?;
        println!(
            "{}",
            json!({"id":id,"revision":lifecycle::digest(draft.as_bytes())})
        );
        return Ok(());
    }
    if let Some(name) = c.save {
        ensure!(
            eligible(Path::new(&name))
                && !name.starts_with('.')
                && !name.contains(['/', ':', '\\'])
                && !matches!(name.to_ascii_lowercase().as_str(), "index.md" | "log.md"),
            "expected a new concept filename e.g. deploy.md"
        );
        lifecycle::publish(local, &local.join(&name), &draft, None, cache)?;
        println!("{}", json!({"id":format!("project:{name}")}));
    } else {
        print!("{draft}")
    }
    Ok(())
}
pub(crate) fn render(meta: Value, body: &str) -> Result<String> {
    assemble(meta, "", &format!("\n{body}\n"))
}

// A verification-only edit preserves the exact body, BOM and header line ending.
pub(crate) fn assemble(mut meta: Value, original: &str, body: &str) -> Result<String> {
    let mut header = String::new();
    let fields = meta.as_object_mut().context("invalid metadata")?;
    for key in [
        "type",
        "title",
        "description",
        "resource",
        "tags",
        "generated",
        "x-okctx-created",
        "x-okctx-version",
        "sources",
    ] {
        if let Some(v) = fields.remove(key) {
            if key == "generated"
                && v.as_object()
                    .is_some_and(|m| m.len() == 2 && m.contains_key("at") && m.contains_key("by"))
            {
                header.push_str(&format!(
                    "generated:\n  by: {}\n  at: {}\n",
                    v["by"], v["at"]
                ));
            } else {
                header.push_str(&format!("{key}: {v}\n"));
            }
        }
    }
    for (key, val) in fields {
        header.push_str(&format!("{}: {val}\n", json!(key)));
    }
    let bom = if original.starts_with('\u{feff}') {
        "\u{feff}"
    } else {
        ""
    };
    let mut head = format!("{bom}---\n{header}---\n");
    if original
        .split_once('\n')
        .is_some_and(|(first, _)| first.ends_with('\r'))
    {
        head = head.replace('\n', "\r\n");
    }
    let draft = format!("{head}{body}");
    ensure!(parse(&draft, "draft")?.is_some(), "invalid draft");
    Ok(draft)
}

pub(crate) fn links(id: &str, body: &str) -> BTreeSet<String> {
    use pulldown_cmark::{Event, Parser, Tag};
    Parser::new(body)
        .filter_map(|e| match e {
            Event::Start(Tag::Link { dest_url, .. }) => target(id, &dest_url),
            _ => None,
        })
        .collect()
}
#[derive(clap::Args)]
pub struct Audit {
    #[arg(long, value_enum, default_value = "project")]
    scope: Scope,
    #[arg(long, default_value_t = 180)]
    days: u32,
    #[arg(long)]
    id: Option<String>,
}

/// Resolve an OKF path without consulting the filesystem. Split URI segments
/// before decoding so an escaped separator cannot change the selected scope.
pub(super) fn target(id: &str, url: &str) -> Option<String> {
    target_as(id, url, Format::Okf)
}

pub(super) fn target_as(id: &str, url: &str, format: Format) -> Option<String> {
    let path = url.split(['#', '?']).next()?;
    if path.is_empty() || path.starts_with("//") || path.contains([':', '\\']) {
        return None;
    }
    let (scope, key) = id.split_once(':')?;
    let mut parts = if path.starts_with('/') {
        vec![]
    } else {
        let mut base = key
            .split('/')
            .map(std::borrow::Cow::Borrowed)
            .collect::<Vec<_>>();
        base.pop();
        base
    };
    let mut encoded = path.strip_prefix('/').unwrap_or(path).split('/').peekable();
    while let Some(part) = encoded.next() {
        match part {
            "" => return None,
            "." if encoded.peek().is_some() => continue,
            ".." if encoded.peek().is_some() => {
                parts.pop()?;
                continue;
            }
            _ => {}
        }
        let segment = percent_encoding::percent_decode_str(part)
            .decode_utf8()
            .ok()?;
        if segment.starts_with('.')
            || segment.contains(['/', '\\', ':'])
            || segment.contains(char::is_control)
        {
            return None;
        }
        parts.push(segment);
    }
    let doc = parts.join("/");
    format.valid_key(&doc).then(|| format!("{scope}:{doc}"))
}

// OKF v0.3 allows a single item in each of its list fields.
pub(crate) fn items(v: &Value) -> &[Value] {
    match v {
        Value::Null => &[],
        Value::String(s) if s.trim().is_empty() => &[],
        Value::Array(entries) => entries,
        entry => std::slice::from_ref(entry),
    }
}

fn provenance(id: &str, v: &Value) -> BTreeSet<String> {
    let paths = [
        &v["resource"],
        &v["computation"],
        &v["executor"]["resource"],
        &v["attester"]["resource"],
    ];
    paths
        .into_iter()
        .chain((v["status"] == "deprecated").then_some(&v["superseded_by"]))
        .chain(items(&v["sources"]).iter().map(|s| &s["resource"]))
        .filter_map(|p| target(id, p.as_str()?))
        .collect()
}

pub fn audit(a: Audit, local: PathBuf, global: PathBuf, cache: &Path) -> Result<()> {
    println!("{}", report(a, local, global, cache)?);
    Ok(())
}
pub(crate) fn review(local: PathBuf, global: PathBuf, cache: &Path) -> Result<Value> {
    report(
        Audit {
            scope: Scope::Project,
            days: 180,
            id: None,
        },
        local,
        global,
        cache,
    )
}
fn report(a: Audit, local: PathBuf, global: PathBuf, cache: &Path) -> Result<Value> {
    let hits = tree::collect(
        local.clone(),
        global.clone(),
        a.scope,
        None,
        cache,
        false,
        true,
    )?;
    let now = chrono::Utc::now();
    let today = now.date_naive();
    let mut nodes = BTreeMap::new();
    let mut groups = BTreeMap::<String, Vec<&str>>::new();
    let mut edges = BTreeSet::new();
    for h in &hits {
        let raw = fs::read_to_string(document(&local, &global, &h.id)?)?;
        let (_, body) = parse(&raw, &h.id)?.context("not a concept")?;
        let meta = front(&raw)?;
        let date = h
            .meta
            .updated
            .as_deref()
            .or(h.meta.created.as_deref())
            .and_then(trust::instant)
            .map(|d| d.date_naive());
        let age = date.map(|d| (today - d).num_days());
        let status = match age {
            None => "undated",
            Some(n) if n < 0 => "future",
            Some(n) if n >= a.days as i64 => "stale",
            _ => "current",
        };
        nodes.insert(
            &h.id,
            json!({"status":status,"age_days":age,"links":[],"backlinks":[],"missing":[]}),
        );
        let text = body.split_whitespace().collect::<Vec<_>>().join(" ");
        if !text.is_empty() {
            groups
                .entry(format!("body:{}", blake3::hash(text.as_bytes())))
                .or_default()
                .push(&h.id);
        }
        groups
            .entry(format!("title:{}", h.meta.title.to_lowercase()))
            .or_default()
            .push(&h.id);
        let inputs = if h.id.starts_with("project:") {
            lifecycle::checks(&meta, &local)
        } else {
            vec![]
        };
        let trust = trust::evaluate(&h.id, &meta, now);
        let review = status != "current"
            || trust.reason.is_some()
            || inputs.iter().any(|v| v[1] != "unchanged");
        let node = nodes.get_mut(&h.id).unwrap();
        node["inputs"] = json!(inputs);
        node["needs_review"] = json!(review);
        node["revision"] = json!(lifecycle::digest(raw.as_bytes()));
        node["verification_recorded"] = json!(!trust.reviews.is_empty());
        node["trust"] = json!({"tier":trust.tier,"current":trust.current,"prior":trust.prior,"invalid":trust.invalid});
        node["lifecycle"] = json!({"status":trust.status,"expiry":trust.expiry,"stale_after":meta["stale_after"],"replacement":trust.replacement});
        node["review_reason"] = json!(trust.reason);
        for to in links(&h.id, body) {
            edges.insert((&h.id, to));
        }
        for to in provenance(&h.id, &meta) {
            edges.insert((&h.id, to));
        }
    }
    for (from, to) in edges {
        let field = if let Some(node) = nodes.get_mut(&to) {
            node["backlinks"].as_array_mut().unwrap().push(json!(from));
            "links"
        } else {
            nodes.get_mut(from).unwrap()["needs_review"] = json!(true);
            "missing"
        };
        nodes.get_mut(from).unwrap()[field]
            .as_array_mut()
            .unwrap()
            .push(json!(to));
    }
    // One hop of impact. Preserve direct reasons separately.
    let affected: Vec<_> = nodes
        .iter()
        .filter(|(_, n)| n["needs_review"] == true)
        .flat_map(|(id, n)| {
            n["backlinks"]
                .as_array()
                .unwrap()
                .iter()
                .map(move |other| (other.as_str().unwrap().to_owned(), (*id).clone()))
        })
        .collect();
    for (other, id) in affected {
        if let Some(node) = nodes.get_mut(&other) {
            node["needs_review"] = json!(true);
            if node["review_links"].is_null() {
                node["review_links"] = json!([])
            }
            node["review_links"].as_array_mut().unwrap().push(json!(id));
        }
    }
    if let Some(id) = &a.id {
        ensure!(nodes.contains_key(id), "unknown document in scope");
        nodes.retain(|k, _| *k == id);
    }
    groups.retain(|_, ids| {
        ids.len() > 1 && a.id.as_ref().is_none_or(|id| ids.contains(&id.as_str()))
    });
    Ok(json!({"documents":nodes,"duplicates":groups}))
}
