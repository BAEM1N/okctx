use super::*;
use std::io::{self, IsTerminal, Write};
#[derive(Clone, Copy, ValueEnum, PartialEq)]
enum Embedding {
    Off,
    Gemma,
    Qwen,
    Both,
}
#[derive(clap::Args)]
pub struct Setup {
    /// Save without prompting. Only downloads a model when explicitly enabled.
    #[arg(long)]
    yes: bool,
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
pub fn run(home: &Path, mut args: Setup) -> Result<()> {
    let mut cfg = Settings::resolve(home, None, None, None, Default::default(), false)?;
    let current = match (cfg.mode, cfg.model) {
        (Mode::Bm25, _) => Embedding::Off,
        (_, Backend::Gemma) => Embedding::Gemma,
        (_, Backend::Qwen) => Embedding::Qwen,
        (_, Backend::Both) => Embedding::Both,
    };
    if !args.yes {
        ensure!(
            io::stdin().is_terminal(),
            "noninteractive: use setup --yes --embedding off --decision off"
        );
        eprintln!(
            "okctx 설정  |  Enter로 현재 값 유지\nBM25는 기본 제공됩니다. 모델이 없으면 선택한 파일을 받습니다. Gemma 약 346 MB, Qwen 약 625 MB, 둘 다 약 971 MB."
        );
        if args.embedding.is_none() {
            args.embedding = Some(pick("임베딩", current)?)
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
            args.routing.decision = Some(pick("Decision", cfg.routing.provider)?)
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
            prepare(cfg.model)?;
        }
    }
    cfg.save(home)?;
    println!("{}", serde_json::to_string_pretty(&cfg)?);
    Ok(())
}
