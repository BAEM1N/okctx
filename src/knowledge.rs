use super::*;
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(clap::Args)]
pub struct Capture {
    #[arg(long)]
    description: Option<String>,
    #[arg(long)]
    kind: Option<String>,
    #[arg(long)]
    author: Option<String>,
    #[arg(long = "tag")]
    tags: Vec<String>,
    #[arg(long)]
    source: Vec<String>,
    /// Revise existing metadata, preserving creation date and unknown fields
    #[arg(long)]
    update: Option<String>,
    /// New revision number (defaults to patch increment)
    #[arg(long)]
    version: Option<semver::Version>,
    /// Create a new file in the project root without replacing existing files
    #[arg(long, conflicts_with = "update")]
    save: Option<String>,
}
fn front(raw: &str) -> Result<Value> {
    let yaml = raw
        .trim_start_matches('\u{feff}')
        .lines()
        .skip(1)
        .take_while(|l| l.trim_end() != "---")
        .collect::<Vec<_>>()
        .join("\n");
    Ok(serde_yaml_ng::from_str(&yaml)?)
}
pub fn capture(c: Capture, local: &Path, global: &Path) -> Result<()> {
    use std::io::{Read, Write};
    let mut raw = String::new();
    std::io::stdin().take(1_048_577).read_to_string(&mut raw)?;
    ensure!(raw.len() <= 1_048_576, "note exceeds 1 MiB");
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
        by.split_once([':', '/'])
            .is_some_and(|(a, b)| !a.trim().is_empty() && !b.trim().is_empty()),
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
    let today = chrono::Local::now().date_naive().to_string();
    let mut meta = json!({"type":"Reference","tags":[],"x-okctx-created":today});
    let mut version = semver::Version::new(1, 0, 0);
    if let Some(id) = &c.update {
        let prior = fs::read_to_string(document(local, global, id)?)?;
        let (old, _) = parse(&prior, id)?.context("not a concept")?;
        meta = front(&prior)?;
        if let Some(last) = old.updated {
            ensure!(
                last.get(..10).is_none_or(|s| s <= today.as_str()),
                "future revision"
            )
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
        meta.as_object_mut()
            .context("invalid metadata")?
            .remove("verified");
    }
    meta["title"] = json!(title);
    meta["description"] = json!(desc);
    if let Some(k) = c.kind {
        meta["type"] = json!(k)
    }
    meta["generated"] = json!({"by":by,"at":today});
    meta["x-okctx-version"] = json!(c.version.unwrap_or(version).to_string());
    for t in c.tags {
        let tags = meta["tags"].as_array_mut().context("expected tags array")?;
        if !tags.iter().any(|v| v == &t) {
            tags.push(json!(t));
        }
    }
    for s in c.source {
        if meta["sources"].is_null() {
            meta["sources"] = json!([])
        }
        let sources = meta["sources"]
            .as_array_mut()
            .context("expected sources array")?;
        if !sources.iter().any(|v| v["resource"] == s) {
            sources.push(json!({"resource":s}))
        }
    }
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
            if key == "generated" {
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
    let draft = format!("---\n{}---\n\n{body}\n", header);
    ensure!(parse(&draft, title)?.is_some(), "invalid draft");
    if let Some(name) = c.save {
        ensure!(
            eligible(Path::new(&name))
                && !name.starts_with('.')
                && !name.contains(['/', ':', '\\'])
                && !matches!(name.to_ascii_lowercase().as_str(), "index.md" | "log.md"),
            "expected a new concept filename e.g. deploy.md"
        );
        fs::create_dir_all(local)?;
        let mut file = fs::File::create_new(local.join(&name))?;
        file.write_all(draft.as_bytes())?;
        println!("{}", json!({"id":format!("project:{name}")}));
    } else {
        print!("{draft}")
    }
    Ok(())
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

pub(super) fn target(id: &str, url: &str) -> Option<String> {
    let path = url.split(['#', '?']).next()?;
    if !path.ends_with(".md") || path.starts_with('/') || path.contains([':', '\\']) {
        return None;
    }
    let (scope, key) = id.split_once(':')?;
    let mut parts = key.split('/').collect::<Vec<_>>();
    parts.pop();
    for p in path.split('/') {
        match p {
            "" | "." => (),
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(p),
        }
    }
    Some(format!("{scope}:{}", parts.join("/")))
}

pub fn audit(a: Audit, local: PathBuf, global: PathBuf, cache: &Path) -> Result<()> {
    use pulldown_cmark::{Event, Parser, Tag};
    let hits = tree::collect(
        local.clone(),
        global.clone(),
        a.scope,
        None,
        cache,
        false,
        true,
    )?;
    let today = chrono::Local::now().date_naive();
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
            .as_ref()
            .or(h.meta.created.as_ref())
            .and_then(|d| d.get(..10)?.parse::<chrono::NaiveDate>().ok());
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
        let mut add = |url: &str| {
            if let Some(to) = target(&h.id, url) {
                edges.insert((&h.id, to));
            }
        };
        for event in Parser::new(body) {
            if let Event::Start(Tag::Link { dest_url, .. }) = event {
                add(&dest_url)
            }
        }
        for s in meta["sources"].as_array().into_iter().flatten() {
            if let Some(u) = s["resource"].as_str() {
                add(u)
            }
        }
    }
    for (from, to) in edges {
        let field = if let Some(node) = nodes.get_mut(&to) {
            node["backlinks"].as_array_mut().unwrap().push(json!(from));
            "links"
        } else {
            "missing"
        };
        nodes.get_mut(from).unwrap()[field]
            .as_array_mut()
            .unwrap()
            .push(json!(to));
    }
    if let Some(id) = &a.id {
        ensure!(nodes.contains_key(id), "unknown document in scope");
        nodes.retain(|k, _| *k == id);
    }
    groups.retain(|_, ids| {
        ids.len() > 1 && a.id.as_ref().is_none_or(|id| ids.contains(&id.as_str()))
    });
    println!("{}", json!({"documents":nodes,"duplicates":groups}));
    Ok(())
}
