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
pub(crate) enum Model {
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
    pub(crate) fn width(self) -> usize {
        match self {
            Self::Gemma => 768,
            Self::Qwen => 1024,
        }
    }
    pub(crate) fn input(self, body: &str, title: Option<&str>) -> String {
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

// Both bundled BPEs have large merge tables. Deserializing into the typed
// tokenizer avoids constructing an intermediate generic JSON model. All
// preprocessing, added tokens and merges still use the tokenizers crate.
type BpePipeline = tokenizers::TokenizerImpl<
    tokenizers::models::bpe::BPE,
    tokenizers::normalizers::NormalizerWrapper,
    tokenizers::pre_tokenizers::PreTokenizerWrapper,
    tokenizers::processors::PostProcessorWrapper,
    tokenizers::decoders::DecoderWrapper,
>;

fn parse_tokenizer(json: &str) -> Result<Tokenizer> {
    serde_json::from_str::<BpePipeline>(json)
        .map(Tokenizer::from)
        .or_else(|_| serde_json::from_str::<Tokenizer>(json))
        .context("invalid tokenizer JSON")
}

pub(super) fn load_tokenizer(path: &Path) -> Result<Tokenizer> {
    parse_tokenizer(&fs::read_to_string(path)?)
}

struct Encoder {
    session: Session,
    tokenizer: Tokenizer,
    model: Model,
    offsets: bool,
}
impl Encoder {
    fn load(
        runtime: &mut Option<ort::environment::Environment>,
        model: Model,
        folder: &Path,
        threads: usize,
    ) -> Result<Self> {
        let path = runtime_path()?;
        if runtime.is_none() {
            *runtime = Some(
                ort::init_from(&path)
                    .map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?
                    .build()?,
            );
        }
        let env = runtime.as_ref().unwrap();
        // The tokenizer and CPU session only depend on immutable model files.
        let (tokenizer, session, offsets) = std::thread::scope(|scope| -> Result<_> {
            let task = scope.spawn(|| -> Result<Tokenizer> {
                let mut tokenizer = load_tokenizer(&folder.join("tokenizer.json"))?;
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
            let mut builder = Session::builder(env)?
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
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
            let selected = if model == Model::Qwen {
                qwen::open(&builder, folder)
            } else {
                None
            };
            #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
            let selected: Option<Session> = None;
            let (session, offsets) = match selected {
                Some(s) => (s, true),
                None => (
                    builder.commit_from_file(folder.join("model_quantized.onnx"))?,
                    false,
                ),
            };
            let tokenizer = task
                .join()
                .map_err(|_| anyhow::anyhow!("tokenizer worker stopped"))??;
            Ok((tokenizer, session, offsets))
        })?;
        Ok(Self {
            session,
            tokenizer,
            model,
            offsets,
        })
    }
    fn encode(&mut self, texts: &[&str]) -> Result<Vec<Vec<f32>>> {
        let inputs = texts
            .iter()
            .map(|text| {
                let t = self
                    .tokenizer
                    .encode(*text, true)
                    .map_err(anyhow::Error::from_boxed)?;
                ensure!(!t.is_empty(), "empty token sequence");
                Ok(t)
            })
            .collect::<Result<Vec<_>>>()?;
        let mut result = vec![Vec::new(); texts.len()];
        let mut order: Vec<_> = (0..texts.len()).collect();
        order.sort_unstable_by_key(|&i| inputs[i].len());
        let mut at = 0;
        while at < order.len() {
            let first = inputs[order[at]].len();
            let mut end = at + 1;
            // Bound padding and CPU activation memory. Qwen uses a different
            // last-token readout and always retains its single-row path.
            while self.model == Model::Gemma && end < order.len() && end - at < 4 {
                let width = inputs[order[end]].len();
                if width * (end - at + 1) > 512 || width * 4 > first * 5 {
                    break;
                }
                end += 1;
            }
            let group = &order[at..end];
            let rows: Vec<_> = group.iter().map(|&i| inputs[i].get_ids()).collect();
            match self.forward(&rows) {
                Ok(vectors) => {
                    for (&i, v) in group.iter().zip(vectors) {
                        result[i] = v;
                    }
                }
                // Some locally supplied graphs only accept batch size one.
                Err(_) if group.len() > 1 => {
                    for &i in group {
                        result[i] = self.forward(&[inputs[i].get_ids()])?.remove(0);
                    }
                }
                Err(err) => return Err(err),
            }
            at = end;
        }
        Ok(result)
    }

    fn forward(&mut self, rows: &[&[u32]]) -> Result<Vec<Vec<f32>>> {
        let n = rows
            .iter()
            .map(|row| row.len())
            .max()
            .context("empty batch")?;
        let batch = rows.len();
        let mut ids = vec![0i64; batch * n];
        let mut mask = vec![0i64; batch * n];
        for (i, row) in rows.iter().enumerate() {
            for (j, &token) in row.iter().enumerate() {
                ids[i * n + j] = token.into();
                mask[i * n + j] = 1;
            }
        }
        let mut inputs: Vec<(String, SessionInputValue<'_>)> = vec![
            (
                "input_ids".into(),
                Tensor::from_array(([batch, n], ids))?.into(),
            ),
            (
                "attention_mask".into(),
                Tensor::from_array(([batch, n], mask))?.into(),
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
                    width * batch
                } else {
                    width * n
                },
            "unexpected output shape"
        );
        flat[flat.len() - batch * width..]
            .chunks_exact(width)
            .map(|v| {
                let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
                ensure!(norm.is_finite() && norm > 0., "bad embedding norm");
                Ok(v.iter().map(|x| x / norm).collect())
            })
            .collect()
    }
}

pub(crate) fn runtime_path() -> Result<PathBuf> {
    Ok(env::current_exe()?
        .with_file_name("okctx-runtime")
        .join(format!(
            "{}onnxruntime{}",
            env::consts::DLL_PREFIX,
            env::consts::DLL_SUFFIX
        )))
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

// Preserve the 128-slot per-model disk bound and legacy slot names.
// Probe up to eight distinct slots so an unrelated query need not evict a
// reusable embedding. When full, look for overflow hits and free slots
// before replacing the oldest of the eight. Hits are read-only. Old rows sort
// first. Validate the full digest even when --refresh forces encoding.
fn query_slot(db: Option<&rusqlite::Connection>, model: Model, key: &blake3::Hash) -> String {
    let bytes = key.as_bytes();
    let primary = bytes[0] & 127;
    let step = bytes[1] | 1;
    let slot = |n: u8| format!("q-{}", primary.wrapping_add(step.wrapping_mul(n)) & 127);
    let Some(db) = db else { return slot(0) };
    let choices: [String; 8] = std::array::from_fn(|i| slot(i as u8));
    let select = || -> Result<(usize, bool)> {
        let mut query = db.prepare_cached(
            "SELECT v.slot, v.digest, COALESCE(q.seq,0) FROM vectors_v1 AS v
             LEFT JOIN query_order_v1 AS q USING(model,slot)
             WHERE v.model=? AND v.slot IN (?,?,?,?,?,?,?,?)",
        )?;
        let args = std::iter::once(model.name()).chain(choices.iter().map(String::as_str));
        let mut rows = query.query(rusqlite::params_from_iter(args))?;
        let mut age = [None; 8];
        while let Some(row) = rows.next()? {
            let s = row.get_ref(0)?.as_str()?;
            if let Some(i) = choices.iter().position(|v| v == s) {
                if row.get_ref(1)?.as_blob()? == key.as_bytes() {
                    return Ok((i, false));
                }
                age[i] = Some(row.get::<_, i64>(2)?);
            }
        }
        // None (unoccupied) comes before all insertion numbers.
        let index = (0..age.len()).min_by_key(|&i| age[i]).unwrap_or(0);
        Ok((index, age[index].is_some()))
    };
    let (i, full) = select().unwrap_or((0, false));
    if full && let Ok(Some(n)) = overflow_slot(db, model, key) {
        return format!("q-{n}");
    }
    choices.into_iter().nth(i).unwrap()
}

// When every fast probe is occupied, look only inside this model's
// 128 query slots. The keys sort between q-0 and q-: on the existing
// (model, slot) primary key. No document vector is fetched. An overflow
// entry remains reachable because replacement never opens a hole.
fn overflow_slot(
    db: &rusqlite::Connection,
    model: Model,
    key: &blake3::Hash,
) -> Result<Option<u8>> {
    let mut read = db.prepare_cached(
        "SELECT slot,digest FROM vectors_v1 WHERE model=? AND slot>='q-0' AND slot<'q-:' LIMIT 128",
    )?;
    let mut rows = read.query([model.name()])?;
    let mut occupied = [false; 128];
    while let Some(row) = rows.next()? {
        let part = row
            .get_ref(0)?
            .as_str()?
            .strip_prefix("q-")
            .context("unknown query slot")?;
        let index: u8 = part.parse()?;
        ensure!(
            index < 128 && (part == "0" || !part.starts_with('0')),
            "invalid query slot"
        );
        if row.get_ref(1)?.as_blob()? == key.as_bytes() {
            return Ok(Some(index));
        }
        occupied[usize::from(index)] = true;
    }
    let bytes = key.as_bytes();
    let start = bytes[0] & 127;
    let step = bytes[1] | 1;
    Ok((8u8..128)
        .map(|i| start.wrapping_add(step.wrapping_mul(i)) & 127)
        .find(|&idx| !occupied[usize::from(idx)]))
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
    if slot.starts_with("q-") {
        // This insert shares the vector transaction. At most 128 short
        // rows per model and no timestamp writes on a query cache hit.
        db.prepare_cached(
            "INSERT OR REPLACE INTO query_order_v1(model,slot,seq)
             SELECT ?1,?2,COALESCE(MAX(seq),0)+1 FROM query_order_v1 WHERE model=?1",
        )?
        .execute(rusqlite::params![model.name(), slot])?;
    }
    Ok(())
}

// Only the validated document f32 values are memoized. Use the same full
// digest as SQLite, including model assets and the formatted document.
const MAX_HOT_VECTORS: usize = 1024;
#[derive(Default)]
pub(crate) struct Vectors(std::collections::HashMap<blake3::Hash, Box<[f32]>>);
impl Vectors {
    fn insert(&mut self, key: blake3::Hash, values: &[f32]) {
        if self.0.len() < MAX_HOT_VECTORS && values.len() <= 1024 {
            self.0.insert(key, values.into());
        }
    }
}

enum Work<'a> {
    Select(usize, &'a mut std::collections::BTreeSet<usize>),
    Score(&'a mut [f32], Option<&'a std::collections::BTreeSet<usize>>),
}
fn model_stamp(model: Model, folder: &Path) -> Result<blake3::Hasher> {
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
    Ok(stamp)
}

// One query, one model, one request. Never commit a speculative vector on
// its own. Only a normal cache miss in the selected ranker can consume it.
pub(crate) struct PreparedQuery {
    model: Model,
    key: blake3::Hash,
    value: Option<Vec<f32>>,
    elapsed: u128,
    explain: bool,
}
impl PreparedQuery {
    fn take(&mut self, model: Model, key: &blake3::Hash) -> Option<Vec<f32>> {
        if self.model == model && self.key == *key {
            self.value.take()
        } else {
            None
        }
    }
}
impl Drop for PreparedQuery {
    fn drop(&mut self) {
        if self.explain {
            let outcome = if self.value.is_none() {
                "used"
            } else {
                "discarded"
            };
            eprintln!(
                "{} overlap={outcome} query_ms={}",
                self.model.name(),
                self.elapsed
            );
        }
    }
}

pub(crate) fn can_prepare(settings: &Settings) -> bool {
    if settings.embeddings_disabled
        || settings.model == Backend::Both
        || !matches!(
            settings.mode,
            Mode::Adaptive | Mode::Hybrid | Mode::Semantic
        )
    {
        return false;
    }
    let index = usize::from(settings.model == Backend::Qwen);
    STREAM.with(|s| {
        s.borrow().as_ref().is_some_and(|slots| {
            slots[index]
                .as_ref()
                .is_some_and(|w| w.threads == settings.threads)
        })
    })
}

pub(crate) fn prepare_query(
    query: &str,
    cache: &Path,
    settings: &Settings,
    explain: bool,
) -> Option<PreparedQuery> {
    let &[model] = settings.model.models() else {
        return None;
    };
    let index = usize::from(model == Model::Qwen);
    STREAM.with(|s| {
        let mut lock = s.borrow_mut();
        let warm = lock.as_mut()?[index].as_mut()?;
        let mut stamp = model_stamp(model, &model_dir().ok()?.join(model.name())).ok()?;
        if warm.threads != settings.threads || warm.fingerprint != stamp.finalize() {
            return None;
        }
        let text = model.input(query, None);
        let key = stamp.update(text.as_bytes()).finalize();
        {
            let db = store::open(cache).ok()?;
            let slot = query_slot(Some(&db), model, &key);
            if read_vector(&db, model, &slot, &key).is_some() {
                return None;
            }
        }
        let start = Instant::now();
        let value = warm.encoder.encode(&[text.as_str()]).ok()?.pop()?;
        Some(PreparedQuery {
            model,
            key,
            value: Some(value),
            elapsed: start.elapsed().as_millis(),
            explain,
        })
    })
}

#[derive(Clone, Copy)]
struct ModelInputs<'a> {
    hits: &'a [Hit],
    query: &'a str,
    cache: &'a Path,
    settings: &'a Settings,
    explain: bool,
}
fn model_pass(
    runtime: &mut Option<ort::environment::Environment>,
    work: Work,
    inputs: ModelInputs<'_>,
    model: Model,
    refresh: bool,
    mut prepared: Option<&mut PreparedQuery>,
) -> Result<()> {
    let ModelInputs {
        hits,
        query,
        cache,
        settings,
        explain,
    } = inputs;
    let start = Instant::now();
    let folder = model_dir()?.join(model.name());
    let stamp = model_stamp(model, &folder)?;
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
    let mut hot = (!refresh
        && matches!(&work, Work::Score(..))
        && hits.len().saturating_mul(settings.model.models().len()) <= MAX_HOT_VECTORS)
        .then(|| store::take_vectors(cache))
        .flatten();
    let mut in_memory = 0usize;
    let mut get = |items: &[(&str, Option<&str>)]| -> Result<Vec<Vec<f32>>> {
        let mut output = vec![Vec::new(); items.len()];
        let mut pending: Vec<(usize, String, blake3::Hash, String)> = Vec::new();
        let mut duplicates = Vec::new();
        for (i, &(body, title)) in items.iter().enumerate() {
            calls += 1;
            let text = model.input(body, title);
            let key = stamp.clone().update(text.as_bytes()).finalize();
            if title.is_some()
                && let Some(v) = hot.as_ref().and_then(|h| h.0.get(&key))
                && v.len() == model.width()
            {
                in_memory += 1;
                output[i] = v.to_vec();
                continue;
            }
            let slot = if title.is_none() {
                query_slot(db.as_deref(), model, &key)
            } else {
                key.to_hex().to_string()
            };
            if !refresh && let Some(db) = &db {
                if snapshot.is_none() {
                    snapshot = db.unchecked_transaction().ok();
                }
                if let Some(v) = read_vector(db, model, &slot, &key) {
                    if title.is_some()
                        && let Some(h) = hot.as_mut()
                    {
                        h.insert(key, &v);
                    }
                    output[i] = v;
                    continue;
                }
            }
            if let Some((first, ..)) = pending.iter().find(|(_, _, k, _)| *k == key) {
                duplicates.push((i, *first));
            } else {
                pending.push((i, text, key, slot));
            }
        }
        if pending.is_empty() {
            return Ok(output);
        }
        snapshot = None;
        if encoder.is_none() {
            let loading = Instant::now();
            encoder = Some(Encoder::load(
                runtime,
                model,
                &folder,
                settings.threads as usize,
            )?);
            if explain {
                let path = if encoder.as_ref().is_some_and(|e| e.offsets) {
                    "offsets"
                } else {
                    "file"
                };
                eprintln!(
                    "{} load_ms={} source={path}",
                    model.name(),
                    loading.elapsed().as_millis()
                );
            }
        }
        let texts: Vec<_> = pending.iter().map(|(_, s, ..)| s.as_str()).collect();
        let vectors = if !refresh
            && matches!(items, [(_, None)])
            && let Some(value) = prepared
                .as_deref_mut()
                .and_then(|p| p.take(model, &pending[0].2))
        {
            vec![value]
        } else {
            encoder.as_mut().unwrap().encode(&texts)?
        };
        misses += pending.len();
        if let Some(db) = &db {
            let save = || -> Result<()> {
                let tx = db.unchecked_transaction()?;
                for ((_, _, key, slot), v) in pending.iter().zip(&vectors) {
                    write_vector(&tx, model, slot, key, v)?;
                }
                tx.commit()?;
                Ok(())
            };
            if let Err(err) = save() {
                eprintln!("vector cache: {err}");
            }
        }
        for ((i, ..), vector) in pending.into_iter().zip(vectors) {
            output[i] = vector;
        }
        for (i, first) in duplicates {
            output[i] = output[first].clone();
        }
        Ok(output)
    };
    let q = get(&[(query, None)])?.remove(0);
    let input = |i: usize| {
        let m = &hits[i].meta;
        (m.description.as_str(), Some(m.title.as_str()))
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
            set.extend(request.search(hits, |i| Ok(get(&[input(i)])?.remove(0)))?);
        }
        Work::Score(scores, selected) => {
            let mut batch = Vec::with_capacity(8);
            let mut score = |indices: &[usize]| -> Result<()> {
                let fields: Vec<_> = indices.iter().map(|&i| input(i)).collect();
                let vectors = get(&fields)?;
                for (&i, v) in indices.iter().zip(vectors) {
                    scores[i] += q.iter().zip(v).map(|(x, y)| x * y).sum::<f32>();
                }
                Ok(())
            };
            let all = 0..hits.len();
            let iter: Box<dyn Iterator<Item = usize> + '_> = match selected {
                Some(set) => Box::new(set.iter().copied()),
                None => Box::new(all),
            };
            for i in iter {
                batch.push(i);
                if batch.len() == 8 {
                    score(&batch)?;
                    batch.clear();
                }
            }
            if !batch.is_empty() {
                score(&batch)?;
            }
        }
    }
    if let Some(v) = hot {
        if explain {
            eprintln!("vectors memory={in_memory} stored={}", v.0.len());
        }
        store::put_vectors(cache, v);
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
    options: rank::Options,
    lexical: &[f32],
    mut prepared: Option<PreparedQuery>,
) -> Result<Vec<f32>> {
    let rank::Options {
        explain,
        refresh,
        limit,
        ..
    } = options;
    let inputs = ModelInputs {
        hits,
        query,
        cache,
        settings,
        explain,
    };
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
                inputs,
                model,
                refresh,
                prepared.as_mut(),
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
            inputs,
            model,
            refresh && !indexed,
            prepared.as_mut(),
        )
        .with_context(|| format!("{} inference", model.name()))?;
    }
    for s in &mut scores {
        *s /= models.len() as f32;
    }
    Ok(scores)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speculative_vectors_are_single_use_and_bound_to_model_and_input() {
        let key = blake3::hash(b"one");
        let mut one = PreparedQuery {
            model: Model::Gemma,
            key,
            value: Some(vec![1.0, 0.0]),
            elapsed: 0,
            explain: false,
        };
        assert!(one.take(Model::Qwen, &key).is_none());
        assert!(one.take(Model::Gemma, &blake3::hash(b"two")).is_none());
        assert_eq!(one.take(Model::Gemma, &key), Some(vec![1.0, 0.0]));
        assert!(one.take(Model::Gemma, &key).is_none());
    }

    #[test]
    fn vector_pages_stay_in_their_stable_stream_and_never_grow_unbounded() {
        let cache = Path::new("stable");
        assert!(store::take_vectors(cache).is_none());
        let ordinary = store::stream(cache, false);
        assert!(store::take_vectors(cache).is_none());
        drop(ordinary);
        let guard = store::stream(cache, true);
        assert!(store::take_vectors(Path::new("another")).is_none());
        // Simulate an interrupted pass. It must not disable future memoization.
        drop(store::take_vectors(cache).unwrap());
        let mut v = store::take_vectors(cache).unwrap();
        let key = blake3::hash(b"document A");
        v.insert(key, &[0.; 1025]);
        assert!(v.0.is_empty());
        v.insert(key, &[1., 0.]);
        for i in 0..2048u32 {
            v.insert(blake3::hash(&i.to_le_bytes()), &[0., 1.]);
        }
        assert_eq!(v.0.len(), MAX_HOT_VECTORS);
        store::put_vectors(cache, v);
        let mut v = store::take_vectors(cache).unwrap();
        assert_eq!(v.0.remove(&key).unwrap().as_ref(), [1., 0.]);
        assert!(!v.0.contains_key(&blake3::hash(b"document B")));
        store::put_vectors(cache, v);
        drop(guard);
        let _again = store::stream(cache, true);
        assert!(store::take_vectors(cache).unwrap().0.is_empty());
    }

    #[test]
    fn query_collisions_use_bounded_slots_and_full_digests() -> Result<()> {
        let conn = rusqlite::Connection::open_in_memory()?;
        conn.execute_batch("CREATE TABLE vectors_v1(model TEXT, slot TEXT, digest BLOB NOT NULL, vector BLOB NOT NULL, PRIMARY KEY(model,slot)) WITHOUT ROWID;
          CREATE TABLE query_order_v1(model TEXT, slot TEXT, seq INTEGER NOT NULL, PRIMARY KEY(model,slot)) WITHOUT ROWID;")?;
        let mut unit = vec![0.; Model::Gemma.width()];
        unit[0] = 1.;
        let mut keys = Vec::new();
        for i in 0..18 {
            let mut bytes = [0; 32];
            bytes[0] = 127;
            bytes[1] = 252;
            bytes[2] = i;
            let k = blake3::Hash::from_bytes(bytes);
            let slot = query_slot(Some(&conn), Model::Gemma, &k);
            assert!(read_vector(&conn, Model::Gemma, &slot, &k).is_none());
            write_vector(&conn, Model::Gemma, &slot, &k, &unit)?;
            keys.push(k);
            for j in keys.iter().rev() {
                let s = query_slot(Some(&conn), Model::Gemma, j);
                assert_eq!(read_vector(&conn, Model::Gemma, &s, j).unwrap(), unit);
            }
        }
        assert_eq!(query_slot(Some(&conn), Model::Qwen, &keys[1]), "q-127");
        assert_eq!(
            conn.query_row("SELECT count(*) FROM vectors_v1", [], |row| row
                .get::<_, u32>(0))?,
            18
        );
        for i in 0..768u32 {
            let k = blake3::hash(&i.to_le_bytes());
            let slot = query_slot(Some(&conn), Model::Gemma, &k);
            write_vector(&conn, Model::Gemma, &slot, &k, &unit)?;
        }
        let n: u32 = conn.query_row("SELECT count(*) FROM vectors_v1", [], |row| row.get(0))?;
        assert!(n <= 128);
        let order = || {
            conn.query_row("SELECT count(*),max(seq) FROM query_order_v1", [], |row| {
                Ok((row.get::<_, u32>(0)?, row.get::<_, u32>(1)?))
            })
        };
        assert_eq!(order()?, (n, 786));
        let key = blake3::hash(&767u32.to_le_bytes());
        let slot = query_slot(Some(&conn), Model::Gemma, &key);
        assert_eq!(read_vector(&conn, Model::Gemma, &slot, &key).unwrap(), unit);
        assert_eq!(order()?, (n, 786));
        conn.execute("DELETE FROM query_order_v1", [])?;
        assert_eq!(query_slot(Some(&conn), Model::Gemma, &key), slot);
        Ok(())
    }

    #[test]
    fn overflow_uses_spare_slots_before_eviction() -> Result<()> {
        let conn = rusqlite::Connection::open_in_memory()?;
        conn.execute_batch("CREATE TABLE vectors_v1(model TEXT,slot TEXT,digest BLOB NOT NULL,vector BLOB NOT NULL,PRIMARY KEY(model,slot)) WITHOUT ROWID;
        CREATE TABLE query_order_v1(model TEXT,slot TEXT,seq INTEGER NOT NULL,PRIMARY KEY(model,slot)) WITHOUT ROWID;")?;
        let key = |i: u8| {
            let mut data = [0; 32];
            data[0] = 137;
            data[1] = 76;
            data[2] = i;
            blake3::Hash::from_bytes(data)
        };
        let mut unit = vec![0.; Model::Gemma.width()];
        unit[0] = 1.;
        for i in 0..128 {
            let id = query_slot(Some(&conn), Model::Gemma, &key(i));
            write_vector(&conn, Model::Gemma, &id, &key(i), &unit)?;
        }
        for i in 0..128 {
            let id = query_slot(Some(&conn), Model::Gemma, &key(i));
            assert_eq!(
                read_vector(&conn, Model::Gemma, &id, &key(i)).unwrap(),
                unit
            );
        }
        let next = query_slot(Some(&conn), Model::Gemma, &key(128));
        assert_eq!(next, query_slot(Some(&conn), Model::Gemma, &key(0)));
        write_vector(&conn, Model::Gemma, &next, &key(128), &unit)?;
        assert!(read_vector(&conn, Model::Gemma, &next, &key(0)).is_none());
        let n: i64 = conn.query_row("SELECT count(*) FROM query_order_v1", [], |r| r.get(0))?;
        assert_eq!(n, 128);
        Ok(())
    }
    #[test]
    fn typed_bpe_and_generic_fallback_match_the_reference() -> Result<()> {
        let bpe = r#"{"version":"1.0","added_tokens":[{"id":3,"content":"<end>","single_word":false,"lstrip":false,"rstrip":false,"normalized":false,"special":true}],"normalizer":{"type":"Lowercase"},"model":{"type":"BPE","vocab":{"a":0,"한":1,"a한":2},"merges":[["a","한"]]}}"#;
        let word = r#"{"version":"1.0","model":{"type":"WordLevel","vocab":{"<unk>":0,"A한":1},"unk_token":"<unk>"}}"#;
        assert!(serde_json::from_str::<BpePipeline>(bpe).is_ok());
        assert!(serde_json::from_str::<BpePipeline>(word).is_err());
        for json in [bpe, word] {
            let reference: Tokenizer = serde_json::from_str(json)?;
            let loaded = parse_tokenizer(json)?;
            for text in ["", "A한", "한a한", "a한<end>", "A한 a", "a한🚀"] {
                for specials in [false, true] {
                    let encode = |t: &Tokenizer| {
                        t.encode(text, specials)
                            .map(|e| e.get_ids().to_vec())
                            .map_err(anyhow::Error::from_boxed)
                    };
                    assert_eq!(encode(&reference)?, encode(&loaded)?);
                }
            }
        }
        assert!(parse_tokenizer("{").is_err());
        Ok(())
    }
}
