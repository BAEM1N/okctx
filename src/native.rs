use super::*;
use ort::{
    session::{OutputSelector, RunOptions, Session, SessionInputValue},
    value::Tensor,
};
use std::time::Instant;
use tokenizers::{Tokenizer, TruncationParams};

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    Gemma,
    Qwen,
    Both,
}
impl Backend {
    fn models(self) -> &'static [Model] {
        match self {
            Self::Gemma => &[Model::Gemma],
            Self::Qwen => &[Model::Qwen],
            Self::Both => &[Model::Gemma, Model::Qwen],
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Model {
    Gemma,
    Qwen,
}
impl Model {
    fn name(self) -> &'static str {
        match self {
            Self::Gemma => "gemma",
            Self::Qwen => "qwen",
        }
    }
    fn width(self) -> usize {
        match self {
            Self::Gemma => 768,
            Self::Qwen => 1024,
        }
    }
    fn input(self, body: &str, title: Option<&str>) -> String {
        match (self, title) {
            (Self::Gemma, None) => format!("task: search result | query: {body}"),
            (Self::Gemma, Some(t)) => format!("title: {t} | text: {body}"),
            (Self::Qwen, None) => format!(
                "Instruct: Given a web search query, retrieve relevant passages that answer the query\nQuery:{body}"
            ),
            (Self::Qwen, Some(t)) => format!("{t}\n{body}"),
        }
    }
}

// A stream owns one bounded slot per backend. Never share sessions across threads.
struct Warm {
    fingerprint: blake3::Hash,
    threads: u8,
    encoder: Encoder,
}
thread_local! {
    static STREAM: std::cell::RefCell<Option<[Option<Warm>;2]>> = const { std::cell::RefCell::new(None) };
}
pub fn start_stream() {
    STREAM.with(|s| *s.borrow_mut() = Some([None, None]));
}

struct Encoder {
    session: Session,
    tokenizer: Tokenizer,
    model: Model,
}
impl Encoder {
    fn load(
        runtime: &mut Option<ort::environment::Environment>,
        model: Model,
        folder: &Path,
        threads: usize,
    ) -> Result<Self> {
        let path = env::current_exe()?
            .with_file_name("okctx-runtime")
            .join(format!(
                "{}onnxruntime{}",
                env::consts::DLL_PREFIX,
                env::consts::DLL_SUFFIX
            ));
        if runtime.is_none() {
            *runtime = Some(
                ort::init_from(&path)
                    .map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?
                    .build()?,
            );
        }
        let env = runtime.as_ref().unwrap();
        // The tokenizer and CPU session only depend on immutable model files.
        let (tokenizer, session) = std::thread::scope(|scope| -> Result<_> {
            let task = scope.spawn(|| -> Result<Tokenizer> {
                let mut tokenizer = Tokenizer::from_file(folder.join("tokenizer.json"))
                    .map_err(anyhow::Error::from_boxed)?;
                tokenizer
                    .with_truncation(Some(TruncationParams {
                        max_length: 256,
                        ..Default::default()
                    }))
                    .map_err(anyhow::Error::from_boxed)?;
                Ok(tokenizer)
            });
            // The default efficiency policy can select Core ML, which rejects
            // Gemma's empty text-only audio/video/image feature tensors.
            let session = Session::builder(env)?
                .with_auto_device(ort::session::builder::AutoDevicePolicy::PreferCPU)
                .and_then(|s| {
                    s.with_devices(
                        env.devices()
                            .filter(|d| d.ep().ok() == Some("CPUExecutionProvider")),
                        None,
                    )
                })
                .and_then(|s| s.with_intra_threads(threads))
                .and_then(|s| s.with_inter_threads(1))
                .and_then(|s| s.with_intra_op_spinning(false))
                .and_then(|s| s.with_inter_op_spinning(false))
                .and_then(|s| s.with_prepacking(false))
                .map_err(|e| anyhow::anyhow!("{e}"))?
                .commit_from_file(folder.join("model_quantized.onnx"))?;
            let tokenizer = task
                .join()
                .map_err(|_| anyhow::anyhow!("tokenizer worker stopped"))??;
            Ok((tokenizer, session))
        })?;
        Ok(Self {
            session,
            tokenizer,
            model,
        })
    }
    fn encode(&mut self, text: &str) -> Result<Vec<f32>> {
        let encoding = self
            .tokenizer
            .encode(text, true)
            .map_err(anyhow::Error::from_boxed)?;
        let ids: Vec<i64> = encoding.get_ids().iter().map(|&i| i.into()).collect();
        let n = ids.len();
        ensure!(n > 0, "empty token sequence");
        let mut inputs: Vec<(String, SessionInputValue<'_>)> = vec![
            (
                "input_ids".into(),
                Tensor::from_array(([1, n], ids))?.into(),
            ),
            (
                "attention_mask".into(),
                Tensor::from_array(([1, n], vec![1_i64; n]))?.into(),
            ),
        ];
        let output = match self.model {
            Model::Gemma => {
                for kind in ["image", "video", "audio"] {
                    inputs.push((
                        format!("{kind}_features"),
                        Tensor::from_array(([0usize, 512], Vec::<f32>::new()))?.into(),
                    ));
                }
                "sentence_embedding"
            }
            Model::Qwen => {
                inputs.push((
                    "position_ids".into(),
                    Tensor::from_array(([1, n], (0..n as i64).collect::<Vec<_>>()))?.into(),
                ));
                for i in 0..28 {
                    for key in ["key", "value"] {
                        inputs.push((
                            format!("past_key_values.{i}.{key}"),
                            Tensor::from_array(([1usize, 8, 0, 128], Vec::<f32>::new()))?.into(),
                        ));
                    }
                }
                "last_hidden_state"
            }
        };
        let opts = RunOptions::new()?.with_outputs(OutputSelector::no_default().with(output));
        let outputs = self.session.run_with_options(inputs, &opts)?;
        let (_, flat) = outputs[0].try_extract_tensor::<f32>()?;
        let width = self.model.width();
        ensure!(
            flat.len()
                == if self.model == Model::Gemma {
                    width
                } else {
                    width * n
                },
            "unexpected output shape"
        );
        let vector = &flat[flat.len() - width..];
        let norm = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
        ensure!(norm.is_finite() && norm > 0., "bad embedding norm");
        Ok(vector.iter().map(|x| x / norm).collect())
    }
}

pub fn model_dir() -> Result<PathBuf> {
    if let Some(path) = env::var_os("OKCTX_MODELS") {
        return Ok(path.into());
    }
    let home = env::home_dir().context("home")?;
    let path = home.join(".okctx/models");
    let old = home.join(".cache/okctx");
    if !path.exists()
        && ["gemma", "qwen"]
            .iter()
            .any(|name| old.join(name).join("model_quantized.onnx").is_file())
    {
        return Ok(old);
    }
    Ok(path)
}

fn read_vector(
    db: &rusqlite::Connection,
    model: Model,
    slot: &str,
    key: &blake3::Hash,
) -> Option<Vec<f32>> {
    let mut stmt = db
        .prepare_cached("SELECT vector FROM vectors_v1 WHERE model=? AND slot=? AND digest=?")
        .ok()?;
    // Decode directly from SQLite's borrowed BLOB while its row is alive.
    let mut rows = stmt
        .query(rusqlite::params![
            model.name(),
            slot,
            key.as_bytes().as_slice()
        ])
        .ok()?;
    let buf = rows.next().ok()??.get_ref(0).ok()?.as_blob().ok()?;
    if buf.len() != 4 * model.width() {
        return None;
    }
    let v: Vec<f32> = buf
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
        .collect();
    let norm = v.iter().map(|x| x * x).sum::<f32>();
    ((norm - 1.).abs() < 0.001).then_some(v)
}

fn write_vector(
    db: &rusqlite::Connection,
    model: Model,
    slot: &str,
    key: &blake3::Hash,
    v: &[f32],
) -> Result<()> {
    let mut buf = Vec::with_capacity(4 * v.len());
    for x in v {
        buf.extend(x.to_le_bytes())
    }
    db.prepare_cached("INSERT OR REPLACE INTO vectors_v1 VALUES(?,?,?,?)")?
        .execute(rusqlite::params![
            model.name(),
            slot,
            key.as_bytes().as_slice(),
            buf
        ])?;
    Ok(())
}

enum Work<'a> {
    Select(usize, &'a mut std::collections::BTreeSet<usize>),
    Score(&'a mut [f32], Option<&'a std::collections::BTreeSet<usize>>),
}
fn model_pass(
    runtime: &mut Option<ort::environment::Environment>,
    work: Work,
    hits: &[Hit],
    query: &str,
    cache: &Path,
    model: Model,
    settings: &Settings,
    refresh: bool,
    explain: bool,
) -> Result<()> {
    let start = Instant::now();
    let folder = model_dir()?.join(model.name());
    let mut stamp = blake3::Hasher::new();
    stamp.update(b"okctx-onnx-v1");
    for file in [
        "model_quantized.onnx",
        "tokenizer.json",
        "model_quantized.onnx_data",
    ] {
        if model == Model::Qwen && file.ends_with("_data") {
            continue;
        }
        let p = folder.join(file);
        let m = fs::metadata(&p).with_context(|| {
            format!(
                "Missing {}. Install this model or select --mode bm25",
                p.display()
            )
        })?;
        stamp.update(&m.len().to_le_bytes());
        stamp.update(
            &m.modified()?
                .duration_since(SystemTime::UNIX_EPOCH)?
                .as_nanos()
                .to_le_bytes(),
        );
    }
    let db = store::open(cache)
        .map_err(|err| eprintln!("vector cache: {err}"))
        .ok();
    // Reuse one read snapshot for consecutive hits. Drop before inference/writes.
    let mut snapshot = None;
    let fingerprint = stamp.finalize();
    let index = usize::from(model == Model::Qwen);
    let mut encoder = STREAM
        .with(|s| s.borrow_mut().as_mut()?.get_mut(index)?.take())
        .filter(|w| w.fingerprint == fingerprint && w.threads == settings.threads)
        .map(|w| w.encoder);
    if explain && encoder.is_some() {
        eprintln!("{} session=reused", model.name());
    }
    let mut misses = 0usize;
    let mut calls = 0;
    let mut get = |body: &str, title: Option<&str>| -> Result<Vec<f32>> {
        calls += 1;
        let text = model.input(body, title);
        let key = stamp.clone().update(text.as_bytes()).finalize();
        let slot = if title.is_none() {
            format!("q-{}", key.as_bytes()[0] % 128)
        } else {
            key.to_hex().to_string()
        };
        if !refresh && let Some(db) = &db {
            if snapshot.is_none() {
                snapshot = db.unchecked_transaction().ok();
            }
            if let Some(v) = read_vector(db, model, &slot, &key) {
                return Ok(v);
            }
            snapshot = None;
        }
        if encoder.is_none() {
            let loading = Instant::now();
            encoder = Some(Encoder::load(
                runtime,
                model,
                &folder,
                settings.threads as usize,
            )?);
            if explain {
                eprintln!("{} load_ms={}", model.name(), loading.elapsed().as_millis());
            }
        }
        let v = encoder.as_mut().unwrap().encode(&text)?;
        misses += 1;
        if let Some(db) = &db
            && let Err(err) = write_vector(db, model, &slot, &key, &v)
        {
            eprintln!("vector cache: {err}");
        }
        Ok(v)
    };
    let q = get(query, None)?;
    let mut fetch = |i: usize| {
        let m = &hits[i].meta;
        get(&m.description, Some(&m.title))
    };
    match work {
        Work::Select(count, set) => {
            let request = ann::Query {
                cache,
                stamp: stamp.finalize(),
                query: &q,
                count,
                refresh,
                explain,
            };
            set.extend(request.search(hits, fetch)?);
        }
        Work::Score(scores, selected) => {
            let mut score = |i: usize| -> Result<()> {
                let d = fetch(i)?;
                scores[i] += q.iter().zip(d).map(|(x, y)| x * y).sum::<f32>();
                Ok(())
            };
            if let Some(set) = selected {
                for &i in set {
                    score(i)?
                }
            } else {
                for i in 0..hits.len() {
                    score(i)?
                }
            }
        }
    }
    if let Some(encoder) = encoder {
        STREAM.with(|s| {
            if let Some(slots) = s.borrow_mut().as_mut() {
                slots[index] = Some(Warm {
                    fingerprint,
                    threads: settings.threads,
                    encoder,
                });
            }
        });
    }
    if explain {
        eprintln!(
            "{} encoded={} reused={} elapsed_ms={}",
            model.name(),
            misses,
            calls - misses,
            start.elapsed().as_millis()
        )
    }
    Ok(())
}
pub fn similarities(
    hits: &[Hit],
    query: &str,
    cache: &Path,
    settings: &Settings,
    refresh: bool,
    explain: bool,
    limit: usize,
    lexical: &[f32],
) -> Result<Vec<f32>> {
    let models = settings.model.models();
    let mut runtime = None;
    let mut scores = vec![0.; hits.len()];
    let count = limit.saturating_mul(8).max(64);
    let mut candidates = std::collections::BTreeSet::new();
    let mut indexed = !settings.exact
        && hits.len() >= 512
        && count < hits.len() / 2
        && hits.iter().all(|h| h.record.is_some());
    if indexed {
        for &model in models {
            if let Err(e) = model_pass(
                &mut runtime,
                Work::Select(count, &mut candidates),
                hits,
                query,
                cache,
                model,
                settings,
                refresh,
                explain,
            ) {
                if explain {
                    eprintln!("hnsw: exact fallback ({e})")
                }
                indexed = false;
                break;
            }
        }
    }
    if indexed {
        if settings.mode == Mode::Hybrid {
            let mut top: Vec<_> = (0..lexical.len()).filter(|&i| lexical[i] > 0.).collect();
            top.sort_by(|&i, &j| lexical[j].total_cmp(&lexical[i]));
            candidates.extend(top.into_iter().take(count));
        }
        if explain {
            eprintln!("vector candidates={}/{}", candidates.len(), hits.len())
        }
    } else if explain {
        eprintln!("vector exact={}", hits.len())
    }
    for &model in models {
        model_pass(
            &mut runtime,
            Work::Score(&mut scores, indexed.then_some(&candidates)),
            hits,
            query,
            cache,
            model,
            settings,
            refresh && !indexed,
            explain,
        )
        .with_context(|| format!("{} inference", model.name()))?;
    }
    for s in &mut scores {
        *s /= models.len() as f32;
    }
    Ok(scores)
}
