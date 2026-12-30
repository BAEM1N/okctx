//! Explicit, bounded remote reranking. Only derived vectors and hashes are stored.
use super::*;
use native::Model;
use rusqlite::params;
use serde_json::json;

fn unit(mut values: Vec<f32>, width: usize) -> Result<Vec<f32>> {
    let norm = values.iter().map(|x| x * x).sum::<f32>().sqrt();
    ensure!(
        values.len() == width && norm.is_finite() && norm > 0.,
        "invalid embedding"
    );
    for x in &mut values {
        *x /= norm;
    }
    Ok(values)
}

// Deserialize into the final row shape. A batch can have 16,384
// coefficients. Materializing a serde_json::Value for every dimension
// first costs more memory than the vectors themselves.
#[derive(Deserialize)]
struct Embeddings {
    data: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    index: usize,
    embedding: Vec<f32>,
}
fn unpack(mut rows: Vec<Row>, n: usize, width: usize) -> Result<Vec<Vec<f32>>> {
    ensure!(rows.len() == n, "wrong embedding count");
    rows.sort_unstable_by_key(|x| x.index);
    rows.into_iter()
        .enumerate()
        .map(|(i, r)| {
            ensure!(r.index == i, "bad embedding index");
            unit(r.embedding, width)
        })
        .collect()
}

pub(super) fn rerank(
    mut hits: Vec<Hit>,
    query: &str,
    cache: &Path,
    limit: usize,
    cap: Option<u8>,
    explain: bool,
    refresh: bool,
) -> Result<Vec<Hit>> {
    // Recheck the operator's disclosure bound at the network boundary.
    let allowed = usize::from(cap.unwrap_or(32));
    ensure!(
        allowed <= 32 && hits.len() <= allowed && limit <= allowed,
        "remote candidate limit exceeded"
    );
    let base =
        env::var("OKCTX_EMBEDDING_URL").context("set OKCTX_EMBEDDING_URL for --mode remote")?;
    let base = base.trim().trim_end_matches('/').trim_end_matches("/v1");
    decision::validate_base(base)?;
    let url = format!("{base}/v1/embeddings");
    let alias = env::var("OKCTX_EMBEDDING_MODEL").unwrap_or_else(|_| "embeddinggemma-2".into());
    let model = match alias.as_str() {
        "embeddinggemma-2" => Model::Gemma,
        "qwen3-embedding-0.6b" => Model::Qwen,
        _ => anyhow::bail!("unsupported embedding model"),
    };
    let mut texts = vec![model.input(query.trim(), None)];
    texts.extend(
        hits.iter()
            .map(|h| model.input(&h.meta.description, Some(&h.meta.title))),
    );
    ensure!(
        texts.iter().all(|s| s.len() <= 16384),
        "remote input exceeds 16 KiB"
    );
    let keys: Vec<_> = texts
        .iter()
        .map(|t| blake3::hash(format!("{url}\0{alias}\0{t}").as_bytes()))
        .collect();
    let mut db = store::remote(cache)?;
    let mut vectors = vec![Vec::new(); keys.len()];
    let mut missing = Vec::new();
    let mut duplicates = Vec::new();
    {
        let snapshot = db.transaction()?;
        let mut get = snapshot
            .prepare_cached("SELECT vector FROM vectors WHERE digest=? AND length(vector)=?")?;
        let mut unique = std::collections::HashMap::new();
        for (i, k) in keys.iter().enumerate() {
            if !refresh
                && let Some(row) = get
                    .query(params![k.as_bytes().as_slice(), (model.width() * 4) as i64])?
                    .next()?
            {
                // Decode while SQLite owns the BLOB. Never hold a row across a network call.
                let v = row
                    .get_ref(0)?
                    .as_blob()?
                    .chunks_exact(4)
                    .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
                    .collect();
                if let Ok(v) = unit(v, model.width()) {
                    vectors[i] = v;
                    continue;
                }
            }
            if let Some(&first) = unique.get(k) {
                duplicates.push((i, first));
            } else {
                unique.insert(k, i);
                missing.push(i);
            }
        }
    }
    if explain {
        eprintln!(
            "remote model={alias} misses={} hits={} shared={}",
            missing.len(),
            texts.len() - missing.len() - duplicates.len(),
            duplicates.len()
        );
    }
    for chunk in missing.chunks(16) {
        let key = env::var("OKCTX_EMBEDDING_KEY").context("missing OKCTX_EMBEDDING_KEY")?;
        ensure!(!key.trim().is_empty(), "empty embedding key");
        let input: Vec<_> = chunk.iter().map(|&i| &texts[i]).collect();
        let reply: Embeddings = decision::post_limited(
            &url,
            &key,
            &json!({"model":alias,"input":input}),
            30000,
            2_097_152,
        )?;
        let batch = unpack(reply.data, chunk.len(), model.width())?;
        let tx = db.transaction()?;
        for (&i, v) in chunk.iter().zip(batch) {
            let bytes: Vec<_> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
            tx.execute(
                "INSERT OR REPLACE INTO vectors VALUES(?,?)",
                params![keys[i].as_bytes().as_slice(), bytes],
            )?;
            vectors[i] = v;
        }
        tx.commit()?;
    }
    for (i, first) in duplicates {
        vectors[i] = vectors[first].clone();
    }
    for (h, v) in hits.iter_mut().zip(&vectors[1..]) {
        h.cosine = Some(vectors[0].iter().zip(v).map(|(a, b)| a * b).sum());
    }
    hits.sort_by(|a, b| b.cosine.unwrap().total_cmp(&a.cosine.unwrap()));
    hits.truncate(limit);
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_batches_preserve_order_and_normalized_bits() -> Result<()> {
        for width in [768, 1024] {
            let raw = serde_json::to_vec(&json!({
                "model": "test", "usage": {"total_tokens": 200},
                "data": (0..16).rev().map(|index| {
                    let v: Vec<_>=(0..width).map(|i| {
                        (((i+1)*(index+1)) as f64).sin() * 0.037
                    }).collect();
                    json!({"index":index, "embedding":v, "object":"embedding"})
                }).collect::<Vec<_>>()
            }))?;
            let typed: Embeddings = serde_json::from_slice(&raw)?;
            let mut old: serde_json::Value = serde_json::from_slice(&raw)?;
            let rows = serde_json::from_value(old["data"].take())?;
            let a = unpack(typed.data, 16, width)?;
            let b = unpack(rows, 16, width)?;
            assert!(
                a.iter()
                    .flatten()
                    .zip(b.iter().flatten())
                    .all(|(x, y)| x.to_bits() == y.to_bits())
            );
        }
        for raw in [
            r#"{}"#,
            r#"{"data":null}"#,
            r#"{"data":[{"embedding":"bad","index":1}]}"#,
            r#"{"data":[],"data":[]}"#,
        ] {
            assert!(serde_json::from_str::<Embeddings>(raw).is_err());
        }
        Ok(())
    }
    #[test]
    fn validate_vectors() {
        let row = |index| Row {
            index,
            embedding: vec![index as f32, 1.],
        };
        assert!(unpack(vec![row(0), row(0)], 2, 2).is_err());
        assert!(unpack(vec![row(0)], 2, 2).is_err());
        assert_eq!(unpack(vec![row(1), row(0)], 2, 2).unwrap()[0], vec![0., 1.]);
        for x in [vec![0., 0.], vec![f32::NAN, 1.], vec![1.]] {
            assert!(unit(x, 2).is_err())
        }
    }
}
