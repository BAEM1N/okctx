//! Install a two-line hook in one instruction file. The marker and its
//! checksum cover only our two lines, never a user's surrounding prose.
use super::*;
use serde_json::json;
use std::io::ErrorKind;

#[derive(Clone, Copy, ValueEnum)]
enum Target {
    #[value(alias = "AGENTS.md")]
    Agents,
    #[value(alias = "AGENT.md")]
    Agent,
    #[value(alias = "CLAUDE.md")]
    Claude,
    #[value(alias = "GEMINI.md")]
    Gemini,
}
impl Target {
    fn file(self) -> &'static str {
        match self {
            Self::Agents => "AGENTS.md",
            Self::Agent => "AGENT.md",
            Self::Claude => "CLAUDE.md",
            Self::Gemini => "GEMINI.md",
        }
    }
}

#[derive(clap::Args)]
pub struct Connect {
    /// Choose the instruction file. Auto-detect a single existing file, otherwise default to AGENTS.md.
    #[arg(long, value_enum, ignore_case = true)]
    target: Option<Target>,
    /// Use a project-relative directory of ordinary Markdown instead of the OKF bundle
    #[arg(long, value_name = "DIR", conflicts_with = "remove")]
    markdown: Option<PathBuf>,
    /// Include a bounded sample of top-level document IDs
    #[arg(long,requires="markdown",value_name="N",value_parser=clap::value_parser!(u16).range(32..=4096))]
    map_bytes: Option<u16>,
    #[arg(long, value_enum, default_value = "en")]
    lang: agent::Language,
    /// Remove just the two managed lines. Never delete the file.
    #[arg(long)]
    remove: bool,
    /// Apply this plan. Without --write, print JSON only.
    #[arg(long)]
    write: bool,
    /// Apply only the exact preview, including the original file and the proposed change
    #[arg(long, requires = "write", value_name = "PLAN")]
    expect: Option<String>,
    /// Return a failing status if the requested state is not already present
    #[arg(long, conflicts_with = "write")]
    check: bool,
}

fn target(dir: &Path, arg: Option<Target>) -> Result<&'static str> {
    if let Some(t) = arg {
        return Ok(t.file());
    }
    let mut found = None;
    for t in Target::value_variants() {
        match dir.join(t.file()).symlink_metadata() {
            Ok(_) => {
                ensure!(
                    found.is_none(),
                    "multiple instruction files, choose --target agents, agent, claude or gemini"
                );
                found = Some(t.file());
            }
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(found.unwrap_or("AGENTS.md"))
}

const MARKER: &str = "<!-- okctx:";
const EDITED: &str =
    "okctx block was edited or is incomplete. Review the two lines and marker manually";
struct Block {
    // Byte range of the two lines including our separator and final newline.
    start: usize,
    end: usize,
    pad: usize,
    hook: String,
}
fn checksum(pad: usize, hook: &str) -> String {
    lifecycle::digest(format!("v1:{pad}:{hook}").as_bytes())[..20].to_owned()
}
fn existing(body: &str) -> Result<Option<Block>> {
    let Some((pos, _)) = body.match_indices(MARKER).next() else {
        return Ok(None);
    };
    ensure!(
        !body[pos + MARKER.len()..].contains(MARKER),
        "multiple okctx blocks, review manually"
    );
    let end = body[pos..].find('\n').map_or(body.len(), |n| pos + n + 1);
    let tag = body[pos + MARKER.len()..end]
        .trim_end()
        .strip_prefix("v1:")
        .and_then(|s| s.strip_suffix(" -->"))
        .context(EDITED)?;
    let (pad, sum) = tag.split_once(':').context(EDITED)?;
    let pad: usize = pad.parse().context(EDITED)?;
    ensure!(pad <= 2, EDITED);
    let before = body[..pos].strip_suffix(' ').context(EDITED)?;
    let (first, second) = before.rsplit_once('\n').context(EDITED)?;
    let offset = first.rfind('\n').map_or(0, |i| i + 1);
    let hook = format!("{}\n{}", first[offset..].trim_end_matches('\r'), second);
    ensure!(checksum(pad, &hook) == sum, EDITED);
    let mut prefix = &body[..offset];
    for _ in 0..pad {
        prefix = prefix
            .strip_suffix("\r\n")
            .or_else(|| prefix.strip_suffix('\n'))
            .context(EDITED)?;
    }
    // A separator must not eat any user text on either side.
    Ok(Some(Block {
        start: prefix.len(),
        end,
        pad,
        hook,
    }))
}

fn edit(raw: &str, requested: Option<&str>) -> Result<(&'static str, String)> {
    let (bom, body) = match raw.strip_prefix('\u{feff}') {
        Some(s) => ("\u{feff}", s),
        None => ("", raw),
    };
    let block = existing(body)?;
    let newline = if body
        .split_once('\n')
        .is_some_and(|(s, _)| s.ends_with('\r'))
    {
        "\r\n"
    } else {
        "\n"
    };
    let Some(hook) = requested else {
        let Some(b) = block else {
            return Ok(("absent", raw.into()));
        };
        let left = &body[..b.start];
        let right = &body[b.end..];
        let join = if !right.is_empty() && !left.is_empty() && !left.ends_with('\n') {
            newline
        } else {
            ""
        };
        return Ok(("remove", format!("{bom}{left}{join}{right}")));
    };
    let (first, second) = hook.split_once('\n').context("expected two hook lines")?;
    ensure!(
        !second.contains('\n') && !hook.contains(MARKER),
        "invalid hook"
    );
    let (action, left, right, pad) = if let Some(b) = block {
        if b.hook == hook {
            return Ok(("current", raw.into()));
        }
        ("update", &body[..b.start], &body[b.end..], b.pad)
    } else {
        // Do not claim ownership of a hook the user pasted manually.
        if body
            .lines()
            .zip(body.lines().skip(1))
            .any(|(a, b)| a == first && b == second)
        {
            return Ok(("manual", raw.into()));
        }
        let pad = if body.is_empty() || body.ends_with("\n\n") || body.ends_with("\n\r\n") {
            0
        } else if body.ends_with('\n') {
            1
        } else {
            2
        };
        ("append", body, "", pad)
    };
    let checksum = checksum(pad, hook);
    let join = newline.repeat(pad);
    Ok((
        action,
        format!(
            "{bom}{left}{join}{first}{newline}{second} {MARKER}v1:{pad}:{checksum} -->{newline}{right}"
        ),
    ))
}

// Show only fixed names and states. An existing instruction might be private.
pub(crate) fn inspect(dir: &Path) -> serde_json::Value {
    use std::io::Read;
    let mut result = json!({});
    for t in Target::value_variants() {
        let path = dir.join(t.file());
        let status = match path.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(_) => "unreadable",
            Ok(m) if !m.is_file() || grep::is_link(&m) => "unsafe",
            Ok(m) if m.len() > 1_048_576 => "large",
            Ok(_) => {
                let mut raw = String::new();
                match fs::File::open(path).and_then(|f| f.take(1_048_577).read_to_string(&mut raw))
                {
                    Err(_) => "unreadable",
                    Ok(n) if n > 1_048_576 => "large",
                    Ok(_) => match existing(raw.trim_start_matches('\u{feff}')) {
                        Err(_) => "edited",
                        Ok(Some(_)) => "managed",
                        Ok(None) if raw.contains("okctx context") || raw.contains("okctx mcp") => {
                            "mentions_okctx"
                        }
                        Ok(None) => "unmanaged",
                    },
                }
            }
        };
        result[t.file()] = json!(status);
    }
    result
}

pub fn run(args: Connect, home: &Path) -> Result<()> {
    let dir = env::current_dir()?.canonicalize()?;
    let file = target(&dir, args.target)?;
    let path = dir.join(file);
    let original = match path.symlink_metadata() {
        Ok(m) => {
            ensure!(
                m.is_file() && !grep::is_link(&m),
                "expected an unlinked regular instruction file"
            );
            Some(fs::read_to_string(&path).context("read UTF-8 instructions")?)
        }
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let raw = original.as_deref().unwrap_or("");
    let desired = if args.remove {
        None
    } else if let Some(md) = &args.markdown {
        agent::markdown_hook(args.lang, md, true, args.map_bytes)?
    } else {
        Some(agent::configured_hook(home, args.lang))
    };
    if !args.remove && desired.is_none() {
        ensure!(args.expect.is_none(), "connect plan changed, preview again");
        println!(
            "{}",
            json!({"path":file,"action":"no_docs","written":false,"lines":[]})
        );
        ensure!(!args.check, "no reference Markdown in the requested folder");
        return Ok(());
    }
    let (mut action, draft) = edit(raw, desired.as_deref())?;
    if action == "append" && original.is_none() {
        action = "create";
    }
    let revision = original.as_ref().map(|s| lifecycle::digest(s.as_bytes()));
    let plan = lifecycle::digest(&serde_json::to_vec(&(file, &revision, action, &draft))?);
    if let Some(expected) = args.expect {
        ensure!(expected == plan, "connect plan changed, preview again");
    }
    let changed = draft != raw;
    if args.write && changed {
        lifecycle::write_reviewed(&path, &draft, revision.as_deref())?;
    }
    let lines: Vec<_> = desired.as_deref().unwrap_or("").lines().collect();
    println!(
        "{}",
        json!({"path":file,"action":action,"plan":plan,"lines":lines,"written":args.write&&changed})
    );
    ensure!(
        !args.check || !changed,
        "instructions differ from the requested state"
    );
    Ok(())
}
