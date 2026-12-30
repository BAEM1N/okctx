//! Check candidate files directly, including concepts the search catalog skips.
//! Diagnostics contain field names and fixed messages, never YAML values.
use super::*;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read};

const HEADER_BYTES: usize = 128 * 1024;
#[derive(Clone, Copy, Default, ValueEnum, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Profile {
    /// Accept a concept with a single nonempty type and allow custom fields
    #[default]
    Okf,
    /// Also recommend retrieval, authorship, creation and document version fields
    Okctx,
}
#[derive(clap::Args)]
pub(crate) struct Args {
    /// A scoped .md ID, or - to read a draft from stdin. Omit to check the project.
    input: Option<String>,
    #[arg(long, conflicts_with = "input", value_enum)]
    scope: Option<Scope>,
    #[arg(long, default_value = "okf", value_enum)]
    profile: Profile,
    /// Finish with a nonzero exit code for errors or an empty concept set
    #[arg(long)]
    check: bool,
    /// Treat warnings as failures too
    #[arg(long)]
    strict: bool,
    /// Number of issue rows. Totals always cover the complete input.
    #[arg(long,default_value_t=10,value_parser=clap::value_parser!(u32).range(1..=100))]
    limit: u32,
    #[arg(long, default_value_t = 0)]
    offset: usize,
}
#[derive(Default)]
struct Report {
    files: usize,
    concepts: usize,
    errors: usize,
    warnings: usize,
    rows: Vec<Value>,
}
struct File<'a> {
    args: &'a Args,
    totals: &'a mut Report,
    id: &'a str,
}

fn text(v: &Value) -> Option<&str> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty())
}

impl File<'_> {
    fn issue(&mut self, err: bool, field: &str, code: &str, hint: &str, line: Option<usize>) {
        let t = &mut self.totals;
        let i = t.errors + t.warnings;
        if err {
            t.errors += 1
        } else {
            t.warnings += 1
        }
        if i >= self.args.offset && t.rows.len() < (self.args.limit as usize) {
            t.rows.push(json!([
                self.id,
                if err { "error" } else { "warning" },
                field,
                code,
                hint,
                line
            ]));
        }
    }
    fn warn(&mut self, field: &str, code: &str, hint: &str) {
        self.issue(false, field, code, hint, None);
    }
    fn header(&mut self, r: impl Read) -> std::io::Result<()> {
        let mut input = BufReader::new(r.take(HEADER_BYTES as u64 + 1));
        let mut raw = vec![];
        loop {
            let start = raw.len();
            let n = input.read_until(b'\n', &mut raw)?;
            if raw.len() > HEADER_BYTES {
                self.issue(
                    true,
                    "frontmatter",
                    "large",
                    "Keep the YAML header within 128 KiB.",
                    None,
                );
                return Ok(());
            }
            if n == 0 && start > 0 {
                self.issue(
                    true,
                    "frontmatter",
                    "unclosed",
                    "Close the header on a line containing ---.",
                    None,
                );
                return Ok(());
            }
            let line = &raw[start..];
            let end = line.strip_suffix(b"\n").unwrap_or(line);
            let end = end.strip_suffix(b"\r").unwrap_or(end);
            if start == 0 {
                if end.strip_prefix(b"\xef\xbb\xbf").unwrap_or(end) != b"---" {
                    self.issue(
                        false,
                        "frontmatter",
                        "not_concept",
                        "A concept starts with --- and a type.",
                        Some(1),
                    );
                    return Ok(());
                }
            } else if end == b"---" {
                let first = raw.iter().position(|b| *b == b'\n').unwrap_or(0) + 1;
                let yaml = &raw[first..start];
                match serde_yaml_ng::from_slice::<serde_yaml_ng::Value>(yaml) {
                    Err(e) => self.issue(
                        true,
                        "frontmatter",
                        "yaml",
                        "Check indentation, quoting and duplicate keys.",
                        e.location().map(|loc| loc.line() + 1),
                    ),
                    Ok(map) if !map.is_mapping() => self.issue(
                        true,
                        "frontmatter",
                        "mapping",
                        "Use a YAML mapping of field names to values.",
                        Some(2),
                    ),
                    Ok(map) => {
                        // Ignore extension keys, including their value shapes.
                        let mut v = json!({});
                        for key in [
                            "type",
                            "title",
                            "description",
                            "resource",
                            "tags",
                            "generated",
                            "verified",
                            "sources",
                            "status",
                            "superseded_by",
                            "stale_after",
                            "x-okctx-created",
                            "x-okctx-version",
                            "x-okctx-inputs",
                        ] {
                            if let Some(field) = map.get(key) {
                                v[key] = serde_json::to_value(field).unwrap_or(Value::Null);
                            }
                        }
                        self.fields(&v);
                    }
                }
                return Ok(());
            }
        }
    }
    fn fields(&mut self, v: &Value) {
        if !v.as_object().is_some_and(|m| m.contains_key("type")) {
            self.warn(
                "type",
                "not_concept",
                "Add a type to make this file searchable as a concept.",
            );
            return;
        }
        if text(&v["type"]).is_none() {
            self.issue(
                true,
                "type",
                "type",
                "Use a nonempty type string, such as Playbook.",
                None,
            );
            return;
        }
        self.totals.concepts += 1;
        let profile = self.args.profile == Profile::Okctx;
        if profile {
            for (key, tip) in [
                ("title", "Name the subject and action."),
                (
                    "description",
                    "Summarize the conditions and expected outcome in one sentence.",
                ),
                (
                    "generated",
                    "Record the actual author and revision time when known.",
                ),
                (
                    "x-okctx-created",
                    "Keep the original creation date when known.",
                ),
                (
                    "x-okctx-version",
                    "Use a quoted semantic version for the document.",
                ),
            ] {
                if trust::absent(&v[key]) {
                    self.warn(key, "recommended", tip)
                }
            }
            if v.get("tags").is_none() {
                self.warn(
                    "tags",
                    "recommended",
                    "Use searchable aliases or an empty array.",
                )
            }
        }
        for key in ["title", "description", "resource", "superseded_by"] {
            if !trust::absent(&v[key]) && text(&v[key]).is_none() {
                self.warn(key, "text", "Use a string or omit this optional field.")
            }
        }
        if knowledge::items(&v["tags"])
            .iter()
            .any(|t| text(t).is_none())
        {
            self.warn(
                "tags",
                "tags",
                "Use nonempty strings. One scalar is one tag.",
            )
        }
        for key in ["generated", "verified"] {
            let values = if key == "generated" && !trust::absent(&v[key]) {
                std::slice::from_ref(&v[key])
            } else {
                knowledge::items(&v[key])
            };
            for (i, item) in values.iter().enumerate() {
                let base = if key == "verified" {
                    format!("verified[{i}]")
                } else {
                    key.to_owned()
                };
                if !item["by"].as_str().is_some_and(trust::actor) {
                    self.warn(
                        &format!("{base}.by"),
                        "actor",
                        "Supply a real actor as scheme:id or tool/version.",
                    )
                }
                if item["at"].as_str().and_then(trust::instant).is_none() {
                    self.warn(
                        &format!("{base}.at"),
                        "timestamp",
                        "Use YYYY-MM-DD or RFC 3339 with a UTC offset.",
                    )
                }
            }
        }
        for (i, src) in knowledge::items(&v["sources"]).iter().enumerate() {
            if text(&src["resource"]).is_none() {
                self.warn(
                    &format!("sources[{i}].resource"),
                    "resource",
                    "Identify the actual source or population.",
                )
            }
            if !trust::absent(&src["last_modified"])
                && src["last_modified"]
                    .as_str()
                    .and_then(trust::instant)
                    .is_none()
            {
                self.warn(
                    &format!("sources[{i}].last_modified"),
                    "timestamp",
                    "Use YYYY-MM-DD or RFC 3339 with a UTC offset.",
                )
            }
            if !trust::absent(&src["author"]) && !src["author"].as_str().is_some_and(trust::actor) {
                self.warn(
                    &format!("sources[{i}].author"),
                    "actor",
                    "Record the source's actual author.",
                )
            }
        }
        if !trust::absent(&v["status"])
            && !matches!(
                v["status"].as_str(),
                Some("stable" | "draft" | "deprecated")
            )
        {
            self.warn(
                "status",
                "status",
                "An unknown lifecycle state is not stable.",
            )
        }
        if !trust::absent(&v["superseded_by"]) && v["status"] != "deprecated" {
            self.warn(
                "superseded_by",
                "lifecycle",
                "Only deprecated concepts have a replacement.",
            )
        }
        if !trust::absent(&v["stale_after"])
            && v["stale_after"].as_str().and_then(trust::instant).is_none()
        {
            self.warn(
                "stale_after",
                "timestamp",
                "A malformed deadline cannot be treated as fresh.",
            )
        }
        if !trust::absent(&v["x-okctx-created"]) {
            match v["x-okctx-created"]
                .as_str()
                .filter(|s| s.len() == 10)
                .and_then(trust::instant)
            {
                None => self.warn(
                    "x-okctx-created",
                    "date",
                    "Use the original creation date as YYYY-MM-DD.",
                ),
                Some(day)
                    if v["generated"]["at"]
                        .as_str()
                        .and_then(trust::instant)
                        .is_some_and(|at| at < day) =>
                {
                    self.warn(
                        "x-okctx-created",
                        "chronology",
                        "Creation must not follow the recorded revision.",
                    )
                }
                _ => (),
            }
        }
        if !trust::absent(&v["x-okctx-version"])
            && !v["x-okctx-version"]
                .as_str()
                .is_some_and(|s| semver::Version::parse(s).is_ok())
        {
            self.warn(
                "x-okctx-version",
                "semver",
                "Use a quoted semantic version such as 1.0.0.",
            )
        }
        if !trust::absent(&v["x-okctx-inputs"]) && !v["x-okctx-inputs"].is_object() {
            self.warn(
                "x-okctx-inputs",
                "mapping",
                "Use capture --track for project input digests.",
            )
        }
    }
}

pub(crate) fn run(args: Args, local: &Path, global: &Path) -> Result<()> {
    let mut totals = Report::default();
    let mut visit = |id: &str, input: Option<&Path>| -> Result<()> {
        totals.files += 1;
        let mut file = File {
            args: &args,
            totals: &mut totals,
            id,
        };
        if let Some(path) = input {
            if fs::File::open(path).and_then(|f| file.header(f)).is_err() {
                file.issue(
                    true,
                    "file",
                    "unreadable",
                    "Check permissions and retry.",
                    None,
                );
            }
        } else {
            let mut stdin = std::io::stdin().lock();
            file.header(&mut stdin)?;
            // Consume the remainder of a pipe without retaining any body text.
            std::io::copy(&mut stdin, &mut std::io::sink())?;
        }
        Ok(())
    };
    match args.input.as_deref() {
        Some("-") => visit("-", None)?,
        Some(id) => visit(id, Some(&document(local, global, id)?))?,
        None => {
            let scope = args.scope.unwrap_or_default();
            for (label, root, skip) in [
                ("project", local, matches!(scope, Scope::Global)),
                ("global", global, matches!(scope, Scope::Project)),
            ] {
                if skip || !root.try_exists()? {
                    continue;
                }
                let root = root.canonicalize()?;
                ensure!(root.is_dir(), "expected bundle directory");
                let all = walkdir::WalkDir::new(&root)
                    .sort_by_file_name()
                    .into_iter()
                    .filter_entry(|e| {
                        e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.')
                    });
                for entry in all {
                    let entry = entry?;
                    if !entry.file_type().is_file()
                        || !eligible(entry.path())
                        || grep::is_link(&entry.path().symlink_metadata()?)
                    {
                        continue;
                    }
                    let key = entry
                        .path()
                        .strip_prefix(&root)?
                        .to_str()
                        .context("expected UTF-8 path")?;
                    let key = if cfg!(windows) {
                        key.replace('\\', "/")
                    } else {
                        key.to_owned()
                    };
                    if !Format::Okf.valid_key(&key) {
                        continue;
                    }
                    let id = format!("{label}:{key}");
                    let path = document(local, global, &id)?;
                    visit(&id, Some(&path))?;
                }
            }
        }
    }
    let t = totals;
    let next = args.offset.saturating_add(t.rows.len());
    let mut report = json!({"kind":"lint","schema":1,"profile":args.profile,"files":t.files,"concepts":t.concepts,"errors":t.errors,"warnings":t.warnings,"rows":t.rows});
    if next < t.errors + t.warnings {
        report["next"] = json!(next)
    }
    println!("{report}");
    ensure!(
        !(args.strict || args.check)
            || (t.errors == 0 && t.concepts > 0 && (!args.strict || t.warnings == 0)),
        "frontmatter validation needs attention"
    );
    Ok(())
}
