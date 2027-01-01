//! A bounded preflight for a human or an installer. Never open a SQLite
//! connection, run a child process, load a model, or contact a provider.
use super::*;
use serde_json::{Value, json};
use std::io::{ErrorKind, Read};

#[derive(clap::Args)]
pub(crate) struct Args {
    /// Check an existing local Markdown directory instead of a project OKF bundle
    #[arg(long, value_name = "DIR")]
    pub(crate) markdown: Option<PathBuf>,
    /// Check only the selected source(s). Defaults to the project.
    #[arg(long, value_enum, default_value = "project")]
    scope: Scope,
    /// Exit unsuccessfully after printing JSON if a requested capability needs attention
    #[arg(long)]
    check: bool,
}

pub(crate) struct Inventory {
    pub runtime: bool,
    pub models: Vec<&'static str>,
    pub rg: bool,
    pub gateway: bool,
}

fn present(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0)
}

pub(crate) fn inventory() -> Result<Inventory> {
    let dir = native::model_dir()?;
    let models = ["gemma", "qwen"]
        .into_iter()
        .filter(|name| {
            let folder = dir.join(name);
            present(&folder.join("model_quantized.onnx"))
                && present(&folder.join("tokenizer.json"))
                && (*name == "qwen" || present(&folder.join("model_quantized.onnx_data")))
        })
        .collect();
    let runtime = present(&native::runtime_path()?);
    let rg = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .any(|dir| dir.join(format!("rg{}", env::consts::EXE_SUFFIX)).is_file());
    let gateway = env::var("LITELLM_BASE_URL").is_ok_and(|v| {
        decision::validate_base(v.trim().trim_end_matches('/').trim_end_matches("/v1")).is_ok()
    }) && env::var("LITELLM_API_KEY").is_ok_and(|s| !s.trim().is_empty());
    Ok(Inventory {
        runtime,
        models,
        rg,
        gateway,
    })
}

fn source(root: &Path, format: Format) -> Result<&'static str> {
    if !root.try_exists()? {
        return Ok("missing");
    }
    if !root.is_dir() {
        return Ok("not_directory");
    }
    let root = root.canonicalize()?;
    let mut files = 0;
    let mut incomplete = false;
    // Stop at the first plausible source. A large or unreadable prefix must
    // never be described as an empty bundle.
    for (n, entry) in catalog::entries(&root, format).enumerate() {
        if n >= 512 {
            return Ok("unverified");
        }
        let e = entry?;
        if !e.file_type().is_file() || grep::is_link(&e.path().symlink_metadata()?) {
            continue;
        }
        let Some(name) = e.path().strip_prefix(&root)?.to_str() else {
            continue;
        };
        #[cfg(windows)]
        let name = &name.replace('\\', "/");
        if !format.valid_key(name) || e.metadata()?.len() == 0 {
            continue;
        }
        if format == Format::Markdown {
            if !catalog::agent_instructions(&e.file_name().to_string_lossy()) {
                return Ok("detected");
            }
            continue;
        }
        files += 1;
        if files > 32 {
            return Ok("unverified");
        }
        let mut data = Vec::new();
        fs::File::open(e.path())?
            .take(65536)
            .read_to_end(&mut data)?;
        let header = String::from_utf8_lossy(&data);
        if matches!(format.parse(&header, name), Ok(Some(_))) {
            return Ok("detected");
        }
        incomplete |= data.len() == 65536;
    }
    Ok(if incomplete {
        "unverified"
    } else if files == 0 {
        "empty"
    } else {
        "no_okf"
    })
}

fn cache_status(dir: &Path) -> Result<&'static str> {
    if !dir.try_exists()? {
        return Ok("absent");
    }
    if !dir.is_dir() {
        return Ok("not_directory");
    }
    let path = dir.join("search.sqlite3");
    match path.metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok("empty"),
        Err(e) => return Err(e.into()),
        Ok(m) if !m.is_file() => return Ok("not_file"),
        Ok(m) if m.len() == 0 => return Ok("empty"),
        _ => (),
    }
    let mut header = [0; 16];
    fs::File::open(path)?.read_exact(&mut header)?;
    Ok(if &header == b"SQLite format 3\0" {
        "present"
    } else {
        "invalid_header"
    })
}

pub(crate) fn run(
    args: Args,
    home: &Path,
    local: &Path,
    global: &Path,
    cache: &Path,
) -> Result<()> {
    let md = args.markdown.as_deref();
    ensure!(
        md.is_none() || matches!(args.scope, Scope::Project),
        "--markdown is project-only"
    );
    let mut issues = Vec::<Value>::new();
    let mut add = |level: &str, code: &str, hint: &str| {
        issues.push(json!({"level":level,"code":code,"hint":hint}));
    };
    let inv = inventory()?;
    let cfg_path = store::read_config(home);
    let config = match Settings::resolve(home, None, None, None, Default::default(), false) {
        Ok(cfg) => {
            let provider = cfg.routing.provider;
            if md.is_none() && provider != decision::Provider::Off && !inv.gateway {
                add(
                    "warning",
                    "gateway",
                    "Set the trusted LiteLLM URL and key in the environment or use --decision off.",
                );
            }
            if md.is_none() && !matches!(cfg.mode, Mode::Bm25 | Mode::Body) {
                let selected: &[&str] = match cfg.model {
                    Backend::Gemma => &["gemma"],
                    Backend::Qwen => &["qwen"],
                    Backend::Both => &["gemma", "qwen"],
                };
                if !inv.runtime || !selected.iter().all(|m| inv.models.contains(m)) {
                    add(
                        "warning",
                        "embedding",
                        "Check the CPU runtime and model files with okctx setup --plan or use --mode bm25.",
                    );
                }
            }
            let origin = if !cfg_path.exists() {
                "defaults"
            } else if env::var_os("OKCTX_CONFIG").is_some() {
                "override"
            } else if cfg_path != store::config(home) {
                "legacy"
            } else {
                "user"
            };
            json!({"status":"valid","origin":origin,"mode":cfg.mode,"backend":cfg.model,
                "threads":cfg.threads,"decision":provider,"grep_index":cfg.grep_index})
        }
        Err(_) => {
            add(
                "error",
                "config",
                "Check settings.json or the OKCTX_CONFIG override for valid JSON and supported options.",
            );
            json!({"status":"invalid"})
        }
    };
    let mut sources = json!({});
    let mut usable = false;
    for (label, root, format, skip) in [
        (
            "project",
            md.unwrap_or(local),
            if md.is_some() {
                Format::Markdown
            } else {
                Format::Okf
            },
            matches!(args.scope, Scope::Global),
        ),
        (
            "global",
            global,
            Format::Okf,
            matches!(args.scope, Scope::Project),
        ),
    ] {
        if skip {
            continue;
        }
        let status = source(root, format).unwrap_or("unreadable");
        usable |= status == "detected";
        sources[label] = json!(status);
    }
    if !usable {
        if sources["project"] == "unverified" || sources["global"] == "unverified" {
            add(
                "warning",
                "unverified",
                "The bounded probe was inconclusive. Inspect a folder with okctx context or run an audit.",
            );
        } else if md.is_some() {
            add(
                "error",
                "source",
                "Choose a readable directory containing reference .md files.",
            );
        } else if matches!(args.scope, Scope::Global) {
            add(
                "error",
                "source",
                "Use okctx paths to locate the user bundle. Check its OKF type fields.",
            );
        } else {
            add(
                "error",
                "source",
                "Check okctx paths. For ordinary Markdown, try okctx doctor --markdown docs. For a new bundle, preview okctx init.",
            );
        }
    } else if matches!(args.scope, Scope::Both)
        && sources
            .as_object()
            .unwrap()
            .values()
            .any(|v| v != "detected" && v != "missing")
    {
        add(
            "warning",
            "partial",
            "Only one bundle could be verified. Inspect each scope separately.",
        );
    }
    let cache = cache_status(cache).unwrap_or("unreadable");
    if !matches!(cache, "absent" | "empty" | "present") {
        add(
            "warning",
            "cache",
            "Check the local cache directory and OKCTX_CACHE. Use a separate empty directory to retry.",
        );
    }
    let instructions = connect::inspect(&env::current_dir()?);
    if instructions.as_object().unwrap().values().any(|v| {
        matches!(
            v.as_str(),
            Some("edited" | "unsafe" | "unreadable" | "large")
        )
    }) {
        add(
            "warning",
            "instructions",
            "Review the indicated instruction file manually before using okctx connect.",
        );
    }
    let status = if issues.iter().any(|i| i["level"] == "error") {
        "blocked"
    } else if issues.is_empty() {
        "ready"
    } else {
        "attention"
    };
    let result = json!({
        "kind":"doctor","schema":1,"version":env!("CARGO_PKG_VERSION"),"status":status,
        "format":if md.is_some(){"markdown"}else{"okf"},"sources":sources,"cache":cache,
        "config":config,"instructions":instructions,"issues":issues,
        "environment":{"runtime_present":inv.runtime,"models_present":inv.models,"ripgrep_on_path":inv.rg,
            "gateway_env_present":inv.gateway}
    });
    println!("{result}");
    ensure!(
        !args.check || status == "ready",
        "preflight needs attention"
    );
    Ok(())
}
