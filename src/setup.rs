use super::*;
use std::io::{self, IsTerminal, Write};
#[derive(Clone, Copy, ValueEnum, PartialEq)]
enum Embedding {
    Off,
    Gemma,
    Qwen,
    Both,
}
#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum Toggle {
    On,
    Off,
}
#[derive(clap::Args)]
pub struct Setup {
    /// Save without prompting. Only downloads a model when explicitly enabled.
    #[arg(long)]
    yes: bool,
    /// Preview recommendations and apply arguments as JSON. No writes or downloads.
    #[arg(long, conflicts_with = "yes")]
    plan: bool,
    /// Cache compact body filters for repeated grep queries
    #[arg(long, value_enum)]
    grep_index: Option<Toggle>,
    /// Include start-of-session handoffs in agent hook
    #[arg(long, value_enum)]
    handoff: Option<Toggle>,
    /// Include end-of-session knowledge review in agent hook
    #[arg(long, value_enum)]
    review: Option<Toggle>,
    #[arg(long, value_enum)]
    embedding: Option<Embedding>,
    #[arg(long,value_parser=clap::value_parser!(u8).range(1..=16))]
    threads: Option<u8>,
    #[command(flatten)]
    routing: decision::Options,
}

fn ask(label: &str, default: &str) -> Result<String> {
    eprint!("{label} [{default}] > ");
    io::stderr().flush()?;
    let mut input = String::new();
    ensure!(io::stdin().read_line(&mut input)? > 0, "setup cancelled");
    Ok(if input.trim().is_empty() {
        default.into()
    } else {
        input.trim().into()
    })
}
fn pick<T: ValueEnum + Copy>(label: &str, default: T) -> Result<T> {
    let names = T::value_variants()
        .iter()
        .enumerate()
        .map(|(i, v)| format!("{} {}", i, v.to_possible_value().unwrap().get_name()))
        .collect::<Vec<_>>();
    loop {
        let a = ask(
            &format!("{label} ({})", names.join(" / ")),
            default.to_possible_value().unwrap().get_name(),
        )?;
        if let Some(v) = a
            .parse::<usize>()
            .ok()
            .and_then(|i| T::value_variants().get(i))
        {
            return Ok(*v);
        }
        if let Ok(v) = T::from_str(&a, true) {
            return Ok(v);
        }
        eprintln!("목록에서 번호 또는 이름을 선택하세요.");
    }
}
fn toggle_numbers(input: &str, enabled: &mut [bool; 5], fixed: [bool; 5]) -> bool {
    let mut next = *enabled;
    let mut seen = [false; 5];
    for key in input
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
    {
        let Ok(n @ 1..=5) = key.parse::<usize>() else {
            return false;
        };
        if fixed[n - 1] || seen[n - 1] {
            return false;
        }
        seen[n - 1] = true;
        next[n - 1] = !next[n - 1];
    }
    *enabled = next;
    true
}

fn checklist(args: &mut Setup, cfg: &Settings, current: Embedding) -> Result<()> {
    let fixed = [
        args.embedding.is_some(),
        args.routing.decision.is_some(),
        args.handoff.is_some(),
        args.review.is_some(),
        args.grep_index.is_some(),
    ];
    let mut enabled = [
        args.embedding.unwrap_or(current) != Embedding::Off,
        args.routing.decision.unwrap_or(cfg.routing.provider) != decision::Provider::Off,
        args.handoff.map_or(cfg.handoff, |v| v == Toggle::On),
        args.review.map_or(cfg.review, |v| v == Toggle::On),
        args.grep_index.map_or(cfg.grep_index, |v| v == Toggle::On),
    ];
    while !fixed.iter().all(|v| *v) {
        eprintln!("\nOKF · BM25 · 단계적 읽기 / Always available");
        for (i, label) in [
            "로컬 임베딩 / Local embeddings",
            "원격 판단 / Decision (sends queries to LiteLLM)",
            "시작 시 인수인계 / Resume handoffs",
            "종료 시 문서 점검 / Review on finish",
            "반복 본문 검색 / Trigram index (~512 B/document + SQLite overhead)",
        ]
        .iter()
        .enumerate()
        {
            eprintln!(
                "  {} [{}] {label}{}",
                i + 1,
                if enabled[i] { "x" } else { " " },
                if fixed[i] { " (CLI)" } else { "" }
            );
        }
        let input = ask(
            "변경할 번호 / Toggle numbers (e.g. 1,3) · Enter to continue",
            "",
        )?;
        if input.is_empty() {
            break;
        }
        if !toggle_numbers(&input, &mut enabled, fixed) {
            eprintln!("Choose unlocked numbers 1–5 once each.");
        }
    }
    if !enabled[0] {
        args.embedding = Some(Embedding::Off);
    }
    if !enabled[1] {
        args.routing.decision = Some(decision::Provider::Off);
    }
    args.handoff = Some(if enabled[2] { Toggle::On } else { Toggle::Off });
    args.grep_index = Some(if enabled[4] { Toggle::On } else { Toggle::Off });
    args.review = Some(if enabled[3] { Toggle::On } else { Toggle::Off });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checkbox_selection_is_atomic() {
        let mut bits = [false; 5];
        let fixed = [false, true, false, false, false];
        assert!(toggle_numbers("1,3 4", &mut bits, fixed));
        assert_eq!(bits, [true, false, true, true, false]);
        for invalid in ["1,2", "1,0", "4,4", "1,a", "6"] {
            assert!(!toggle_numbers(invalid, &mut bits, fixed));
            assert_eq!(bits, [true, false, true, true, false]);
        }
    }
}
fn prepare(backend: Backend) -> Result<()> {
    let exe = env::current_exe()?;
    let runtime = exe.with_file_name("okctx-runtime").join(format!(
        "{}onnxruntime{}",
        env::consts::DLL_PREFIX,
        env::consts::DLL_SUFFIX
    ));
    ensure!(runtime.is_file(), "missing runtime: {}", runtime.display());
    let root = native::model_dir()?;
    let targets = match backend {
        Backend::Gemma => vec!["gemma"],
        Backend::Qwen => vec!["qwen"],
        Backend::Both => vec!["gemma", "qwen"],
    };
    let ready = || {
        targets.iter().all(|m| {
            let path = root.join(m);
            let has = |file: &str| path.join(file).metadata().is_ok_and(|v| v.len() > 0);
            has("model_quantized.onnx")
                && has("tokenizer.json")
                && (*m != "gemma" || has("model_quantized.onnx_data"))
        })
    };
    if ready() {
        return Ok(());
    }
    let win = cfg!(windows);
    let script = exe.with_file_name(if win {
        "install-models.ps1"
    } else {
        "install-models.sh"
    });
    ensure!(
        script.is_file(),
        "place selected models under {}",
        root.display()
    );
    let mut command = std::process::Command::new(if win { "powershell.exe" } else { "/bin/sh" });
    if win {
        command.args(["-NoProfile", "-NonInteractive", "-File"]);
    }
    let status = command
        .env("OKCTX_MODELS", &root)
        .arg(script)
        .arg(backend.to_possible_value().unwrap().get_name())
        .stdout(std::process::Stdio::null())
        .status()?;
    ensure!(
        status.success() && ready(),
        "model installation failed; settings unchanged"
    );
    Ok(())
}
pub fn run(home: &Path, local: &Path, mut args: Setup) -> Result<()> {
    let mut cfg = Settings::resolve(home, None, None, None, Default::default(), false)?;
    let current = match (cfg.mode, cfg.model) {
        (Mode::Bm25, _) => Embedding::Off,
        (_, Backend::Gemma) => Embedding::Gemma,
        (_, Backend::Qwen) => Embedding::Qwen,
        (_, Backend::Both) => Embedding::Both,
    };
    let first = !store::read_config(home).exists();
    let parent = local.parent().unwrap_or(Path::new("."));
    let project = if local.ends_with("docs/okf") {
        parent.parent().unwrap_or(parent)
    } else {
        parent
    };
    let agents: Vec<_> = ["AGENTS.md", "CLAUDE.md"]
        .into_iter()
        .filter(|f| project.join(f).is_file())
        .collect();
    if args.plan {
        return plan(&cfg, current, &args, first, &agents, local);
    }
    if !args.yes && first && !agents.is_empty() && args.handoff.is_none() {
        cfg.handoff = true;
        eprintln!(
            "에이전트 지침 발견 / Recommended handoffs for {}",
            agents.join(", ")
        );
    }
    if !args.yes {
        ensure!(
            io::stdin().is_terminal(),
            "noninteractive: use setup --yes --embedding off --decision off"
        );
        eprintln!(
            "okctx 설정  |  Enter로 현재 값 유지\nBM25는 기본 제공됩니다. 모델이 없으면 선택한 파일을 받습니다. Gemma 약 346 MB, Qwen 약 625 MB, 둘 다 약 971 MB."
        );
        checklist(&mut args, &cfg, current)?;
        if args.embedding.is_none() {
            args.embedding = Some(pick(
                "임베딩 / Model",
                if current == Embedding::Off {
                    Embedding::Gemma
                } else {
                    current
                },
            )?)
        }
        if args.embedding != Some(Embedding::Off) && args.threads.is_none() {
            loop {
                if let Ok(t) = ask("CPU 스레드 1~16", &cfg.threads.to_string())?.parse::<u8>()
                    && (1..=16).contains(&t)
                {
                    args.threads = Some(t);
                    break;
                }
            }
        }
        eprintln!(
            "Decision을 켜면 검색어가 설정한 LiteLLM 및 해당 제공자에 전달됩니다. 비공개 질의에는 off를 사용하세요."
        );
        if args.routing.decision.is_none() {
            args.routing.decision = Some(pick(
                "Decision",
                if cfg.routing.provider == decision::Provider::Off {
                    decision::Provider::Jev
                } else {
                    cfg.routing.provider
                },
            )?)
        }
        if args.routing.decision == Some(decision::Provider::Custom)
            && args.routing.decision_model.is_none()
        {
            args.routing.decision_model = Some(ask(
                "LiteLLM 모델 별칭",
                if cfg.routing.provider == decision::Provider::Custom {
                    cfg.routing.alias()
                } else {
                    ""
                },
            )?);
        }
    }
    if let Some(v) = args.handoff {
        cfg.handoff = v == Toggle::On;
    }
    if let Some(v) = args.review {
        cfg.review = v == Toggle::On;
    }
    if let Some(v) = args.grep_index {
        cfg.grep_index = v == Toggle::On;
    }
    cfg.routing.update(args.routing)?;
    if let Some(t) = args.threads {
        cfg.threads = t;
    }
    if let Some(embedding) = args.embedding {
        cfg.embeddings_disabled = embedding == Embedding::Off;
        if cfg.embeddings_disabled {
            cfg.mode = Mode::Bm25
        } else {
            cfg.model = match embedding {
                Embedding::Gemma => Backend::Gemma,
                Embedding::Qwen => Backend::Qwen,
                Embedding::Both => Backend::Both,
                _ => unreachable!(),
            };
            if cfg.mode == Mode::Bm25 {
                cfg.mode = Mode::Semantic
            }
        }
    }
    if !args.yes {
        eprintln!(
            "적용 전 확인 / Review settings\n{}",
            serde_json::to_string_pretty(&cfg)?
        );
        if !matches!(
            ask(
                "저장 및 필요한 모델 다운로드 / Apply and download selected models? y/N",
                "n"
            )?
            .to_lowercase()
            .as_str(),
            "yes" | "y"
        ) {
            eprintln!("Cancelled. No settings or models changed.");
            return Ok(());
        }
    }
    if args.embedding.is_some_and(|e| e != Embedding::Off) {
        prepare(cfg.model)?;
    }
    cfg.save(home)?;
    if !args.yes {
        eprintln!("Run okctx agent hook and copy its two lines to AGENTS.md or CLAUDE.md.");
    }
    println!("{}", serde_json::to_string_pretty(&cfg)?);
    Ok(())
}

fn name<T: ValueEnum>(value: T) -> String {
    value.to_possible_value().unwrap().get_name().to_owned()
}
fn plan(
    cfg: &Settings,
    current: Embedding,
    args: &Setup,
    first: bool,
    agents: &[&str],
    local: &Path,
) -> Result<()> {
    use serde_json::json;
    let mut routing = cfg.routing.clone();
    routing.update(args.routing.clone())?;
    let handoff = args
        .handoff
        .map_or(cfg.handoff || (first && !agents.is_empty()), |v| {
            v == Toggle::On
        });
    let review = args.review.map_or(cfg.review, |v| v == Toggle::On);
    let index = args.grep_index.map_or(cfg.grep_index, |v| v == Toggle::On);
    let embedding = args.embedding.unwrap_or(current);
    let threads = args.threads.unwrap_or(cfg.threads);
    let on = |v: bool| if v { "on" } else { "off" };
    let mut argv = vec![
        "okctx".to_string(),
        "setup".into(),
        "--yes".into(),
        "--embedding".into(),
        name(embedding),
        "--threads".into(),
        threads.to_string(),
        "--decision".into(),
        name(routing.provider),
        "--handoff".into(),
        on(handoff).into(),
        "--review".into(),
        on(review).into(),
        "--grep-index".into(),
        on(index).into(),
    ];
    let mut add = |flag: &str, val: String| {
        argv.push(flag.into());
        argv.push(val);
    };
    if let Some(alias) = &args.routing.decision_model {
        add("--decision-model", alias.clone());
    }
    if let Some(ms) = args.routing.decision_timeout_ms {
        add("--decision-timeout-ms", ms.to_string());
    }
    if let Some(p) = args.routing.decision_threshold {
        add("--decision-threshold", p.to_string());
    }
    let root = native::model_dir()?;
    let mut download = 0;
    let mut present = vec![];
    for (backend, size, selected) in [
        (
            "gemma",
            346,
            matches!(embedding, Embedding::Gemma | Embedding::Both),
        ),
        (
            "qwen",
            625,
            matches!(embedding, Embedding::Qwen | Embedding::Both),
        ),
    ] {
        let has = |file: &str| {
            root.join(backend)
                .join(file)
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() > 0)
        };
        if has("model_quantized.onnx")
            && has("tokenizer.json")
            && (backend == "qwen" || has("model_quantized.onnx_data"))
        {
            present.push(backend);
        } else if selected {
            download += size;
        }
    }
    let runtime = env::current_exe()?
        .with_file_name("okctx-runtime")
        .join(format!(
            "{}onnxruntime{}",
            env::consts::DLL_PREFIX,
            env::consts::DLL_SUFFIX
        ))
        .is_file();
    let rg = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .any(|dir| dir.join(format!("rg{}", env::consts::EXE_SUFFIX)).is_file());
    let gateway = ["LITELLM_BASE_URL", "LITELLM_API_KEY"]
        .iter()
        .all(|key| env::var_os(key).is_some_and(|s| !s.is_empty()));
    let mut warnings = vec![];
    if embedding != Embedding::Off && !runtime {
        warnings.push("Install the CPU runtime beside okctx before preparing models.");
    }
    if routing.provider != decision::Provider::Off && !gateway {
        warnings.push(
            "Configure a trusted LiteLLM endpoint and key through the environment before routing.",
        );
    }
    if index {
        warnings.push("Hashed trigram filters use about 512 bytes per document plus SQLite overhead. Use watch for external edits or --refresh for a full rebuild.");
    }
    let result = json!({
        "schema":1,"kind":"setup_plan","first_install":first,
        "environment":{"os":env::consts::OS,"arch":env::consts::ARCH,"logical_cpus":std::thread::available_parallelism().map_or(1,usize::from),
            "project_bundle":local.is_dir(),"agent_files":agents,"ripgrep_on_path":rg,"runtime_present":runtime,"models_present":present,"gateway_env_present":gateway},
        "current":{"embedding":name(current),"threads":cfg.threads,"decision":name(cfg.routing.provider),"handoff":cfg.handoff,"review":cfg.review,"grep_index":cfg.grep_index},
        "proposed":{"embedding":name(embedding),"threads":threads,"decision":name(routing.provider),"handoff":handoff,"review":review,"grep_index":index},
        "basis":if first{if agents.is_empty(){"Local keyword search without a model or external gateway by default."}else{"Existing agent instructions suggest session handoffs. Local search is sufficient to start."}}else{"Preserve saved settings unless overridden."},
        "effects":{"model_download_mb_estimate":download,"remote_query_routing":routing.provider!=decision::Provider::Off,"edits_agent_files":false},
        "questions":[
            ["embedding","Do you need offline paraphrase search? Choose off, Gemma (~346 MB), Qwen (~625 MB) or both."],
            ["decision","May queries go to a trusted LiteLLM gateway? Leave off without permission."],
            ["handoff","Should agents check previous work when starting?"],
            ["review","Should agents scan project knowledge for drift and duplicates before finishing?"],
            ["grep_index","Do you repeat literal searches across a large bundle and accept a derived local filter cache?"]
        ],
        "warnings":warnings,"apply_argv":argv,
        "next":"Review choices with the user. Run the argument array only after agreement, then verify config and preview agent hook."
    });
    println!("{}", serde_json::to_string_pretty(&result)?);
    Ok(())
}
