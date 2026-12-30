//! HNSW is only a candidate generator. SQLite's normalized f32 embeddings
//! remain the source for the final score, including both-model searches.
use super::*;
use rusqlite::{OptionalExtension, params};
use std::collections::{BTreeMap, BTreeSet};
use usearch::{Index, IndexOptions, MetricKind, ScalarKind};

fn digest(members: &[u8], graph: &[u8]) -> blake3::Hash {
    let mut h = blake3::Hasher::new();
    h.update(&members.len().to_le_bytes());
    h.update(members).update(graph).finalize()
}

fn create(width: usize) -> Result<Index> {
    Ok(Index::new(&IndexOptions {
        dimensions: width,
        metric: MetricKind::Cos,
        quantization: ScalarKind::I8,
        connectivity: 16,
        expansion_add: 96,
        expansion_search: 128,
        multi: false,
    })?)
}

fn select(
    index: &Index,
    docs: &BTreeMap<u64, usize>,
    q: &[f32],
    count: usize,
) -> Result<Vec<usize>> {
    ensure!(
        index.dimensions() == q.len() && index.size() == docs.len(),
        "incompatible graph"
    );
    // Restore query breadth explicitly after loading or viewing serialized graphs.
    index.change_expansion_search(count.saturating_mul(6).clamp(384, 1024));
    let matches = index.search(q, count)?;
    ensure!(matches.keys.len() == count, "incomplete graph search");
    matches
        .keys
        .iter()
        .map(|id| docs.get(id).copied().context("unknown graph key"))
        .collect()
}

// Keep owned bytes, never a pointer into a SQLite row or a live native view.
// Two local model families, with at most 2 MiB of packed graph data each.
const GRAPH_PAGE_BYTES: usize = 2 * 1024 * 1024;
pub(crate) struct GraphPage {
    key: blake3::Hash,
    members: Vec<u8>,
    bytes: Vec<u8>,
}
impl GraphPage {
    fn keep(self, cache: &Path, backend: usize) {
        if self
            .members
            .capacity()
            .saturating_add(self.bytes.capacity())
            <= GRAPH_PAGE_BYTES
        {
            store::put_graph(cache, backend, self);
        }
    }
}

pub struct Query<'a> {
    pub cache: &'a Path,
    pub stamp: blake3::Hash,
    pub query: &'a [f32],
    pub count: usize,
    pub refresh: bool,
    pub explain: bool,
}

impl Query<'_> {
    fn viewed(
        &self,
        docs: &BTreeMap<u64, usize>,
        bytes: &[u8],
        reused: bool,
    ) -> Result<Vec<usize>> {
        let index = create(self.query.len())?;
        // SAFETY: verified bytes remain borrowed and immutable until the
        // local index and all search results have been dropped.
        unsafe { index.view_from_buffer(bytes)? };
        if self.explain {
            eprintln!(
                "hnsw: hit candidates={} source={}",
                self.count,
                if reused { "stream" } else { "sqlite" }
            );
        }
        select(&index, docs, self.query, self.count)
    }

    pub fn search(
        &self,
        hits: &[Hit],
        mut vector: impl FnMut(usize) -> Result<Vec<f32>>,
    ) -> Result<Vec<usize>> {
        let mut docs = BTreeMap::new();
        let mut scopes = BTreeSet::new();
        for (i, hit) in hits.iter().enumerate() {
            let rec = hit.record.context("uncached bundle")?;
            ensure!(
                docs.insert(u64::try_from(rec.doc)?, i).is_none(),
                "overlapping bundles"
            );
            scopes.insert(rec.scope);
        }
        let mut hash = blake3::Hasher::new();
        hash.update(b"usearch-2.26.6-i8-cos-v1")
            .update(self.stamp.as_bytes());
        for scope in scopes {
            hash.update(&scope);
        }
        let key = hash.finalize();
        let slot = (key.as_bytes()[0] % 8) as i64 + if self.query.len() == 1024 { 8 } else { 0 };
        let ids: BTreeSet<_> = docs.keys().copied().collect();
        let packed: Vec<u8> = ids.iter().flat_map(|id| id.to_le_bytes()).collect();
        let backend = usize::from(self.query.len() == 1024);
        if let Some(page) = store::take_graph(self.cache, backend)
            && !self.refresh
            && page.key == key
            && page.members == packed
        {
            let result = self.viewed(&docs, &page.bytes, true)?;
            page.keep(self.cache, backend);
            return Ok(result);
        }
        let db = store::open(self.cache)?;
        let mut previous = BTreeSet::new();
        let mut graph = None;
        if !self.refresh {
            let saved = db
                .query_row(
                    "SELECT members,graph,checksum FROM graphs_v1 WHERE slot=? AND digest=?",
                    params![slot, key.as_bytes().as_slice()],
                    |r| {
                        Ok((
                            r.get::<_, Vec<u8>>(0)?,
                            r.get::<_, Vec<u8>>(1)?,
                            r.get::<_, Vec<u8>>(2)?,
                        ))
                    },
                )
                .optional()?;
            if let Some((members, bytes, sum)) = saved
                && members.len() % 8 == 0
                && digest(&members, &bytes).as_bytes().as_slice() == sum
            {
                if members == packed {
                    let result = self.viewed(&docs, &bytes, false)?;
                    GraphPage {
                        key,
                        members,
                        bytes,
                    }
                    .keep(self.cache, backend);
                    return Ok(result);
                }
                let index = create(self.query.len())?;
                let old: BTreeSet<_> = members
                    .chunks_exact(8)
                    .map(|v| u64::from_le_bytes(v.try_into().unwrap()))
                    .collect();
                if old.symmetric_difference(&ids).count() <= ids.len() / 4 {
                    index.load_from_buffer(&bytes)?;
                    ensure!(
                        index.dimensions() == self.query.len() && index.size() == old.len(),
                        "invalid graph"
                    );
                    for &id in old.difference(&ids) {
                        ensure!(index.remove(id)? == 1, "missing graph key");
                    }
                    previous = old;
                    graph = Some(index);
                }
            }
        }
        let index = match graph {
            Some(v) => v,
            None => create(self.query.len())?,
        };
        index.reserve_capacity_and_threads(ids.len().max(index.capacity()), 1)?;
        let mut added = 0;
        for &id in ids.difference(&previous) {
            let v = vector(docs[&id])?;
            ensure!(v.len() == self.query.len(), "vector width");
            index.add(id, v.as_slice())?;
            added += 1;
        }
        if self.explain {
            eprintln!(
                "hnsw: added={added} removed={} candidates={}",
                previous.difference(&ids).count(),
                self.count
            )
        }
        let results = select(&index, &docs, self.query, self.count)?;
        let mut bytes = vec![0; index.serialized_length()];
        index.save_to_buffer(&mut bytes)?;
        let sum = digest(&packed, &bytes);
        db.execute(
            "INSERT OR REPLACE INTO graphs_v1 VALUES(?,?,?,?,?)",
            params![
                slot,
                key.as_bytes().as_slice(),
                packed,
                bytes,
                sum.as_bytes().as_slice()
            ],
        )?;
        GraphPage {
            key,
            members: packed,
            bytes,
        }
        .keep(self.cache, backend);
        Ok(results)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn fixture(n: usize) -> Vec<Hit> {
        (0..n).map(|i|Hit{
            cosine:None,
            id:format!("project:{i}.md"),
            meta:serde_json::from_value(serde_json::json!({"type":"Topic","title":i.to_string(),"description":"","tags":[]})).unwrap(),
            record:Some(catalog::Record{bundle:1,revision:1,doc:i as i64+1,len:1,scope:[1;32]})
        }).collect()
    }
    fn vector(seed: usize, width: usize) -> Vec<f32> {
        let mut bytes = vec![0u8; width];
        blake3::Hasher::new()
            .update(&seed.to_le_bytes())
            .finalize_xof()
            .fill(&mut bytes);
        let mut v: Vec<_> = bytes.into_iter().map(|x| x as f32 - 127.5).collect();
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        for x in &mut v {
            *x /= norm
        }
        v
    }
    #[test]
    fn incremental_graph() -> Result<()> {
        let path = PathBuf::from(format!(
            "target/graph-{}-{:?}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)?
                .as_nanos()
        ));
        let mut hits = fixture(512);
        let q = vector(3, 64);
        let mut query = Query {
            cache: &path,
            stamp: blake3::hash(b"test"),
            query: &q,
            count: 64,
            refresh: false,
            explain: true,
        };
        let first = query.search(&hits, |i| Ok(vector(i, 64)))?;
        assert_eq!(first[0], 3);
        let warm = query.search(&hits, |_| panic!("unexpected rebuild"))?;
        assert_eq!(warm[0], 3);
        hits[3].record.as_mut().unwrap().doc = 800;
        let updated = vector(800, 64);
        query.query = &updated;
        let mut fetched = 0;
        let new = query.search(&hits, |i| {
            assert_eq!(i, 3);
            fetched += 1;
            Ok(updated.clone())
        })?;
        assert_eq!(fetched, 1);
        assert_eq!(new[0], 3);
        hits.remove(3);
        let after = query.search(&hits, |_| panic!("delete should need no embedding"))?;
        assert!(after.iter().all(|&i| i < hits.len()));
        let db = store::open(&path)?;
        db.execute("UPDATE graphs_v1 SET graph=x'01'", [])?;
        assert_eq!(query.search(&hits, |i| Ok(vector(i, 64)))?.len(), 64);
        Ok(())
    }

    #[test]
    fn only_stable_stream_reuses_a_matching_graph() -> Result<()> {
        let path = PathBuf::from(format!(
            "target/graph-stable-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)?
                .as_nanos()
        ));
        let mut hits = fixture(512);
        let q = vector(3, 64);
        let mut query = Query {
            cache: &path,
            stamp: blake3::hash(b"one"),
            query: &q,
            count: 64,
            refresh: false,
            explain: true,
        };
        let expected = query.search(&hits, |i| Ok(vector(i, 64)))?;
        let guard = store::stream(&path, false);
        assert_eq!(
            expected,
            query.search(&hits, |_| panic!("unexpected rebuild"))?
        );
        assert!(store::take_graph(&path, 0).is_none());
        drop(guard);
        let guard = store::stream(&path, true);
        assert_eq!(
            expected,
            query.search(&hits, |_| panic!("expected graph on disk"))?
        );
        assert!(store::take_graph(&path, 1).is_none());
        assert!(store::take_graph(&path.join("other"), 0).is_none());
        store::open(&path)?.execute("DELETE FROM graphs_v1", [])?;
        assert_eq!(
            expected,
            query.search(&hits, |_| panic!("expected warm graph"))?
        );
        hits.swap(3, 9);
        assert_eq!(
            9,
            query.search(&hits, |_| panic!("order is not membership"))?[0]
        );
        hits[7].record.as_mut().unwrap().doc = 800;
        let mut reads = 0;
        let _ = query.search(&hits, |i| {
            reads += 1;
            Ok(vector(i, 64))
        })?;
        assert_eq!(reads, 512);
        query.stamp = blake3::hash(b"two");
        reads = 0;
        let _ = query.search(&hits, |i| {
            reads += 1;
            Ok(vector(i, 64))
        })?;
        assert_eq!(reads, 512);
        query.refresh = true;
        reads = 0;
        let _ = query.search(&hits, |i| {
            reads += 1;
            Ok(vector(i, 64))
        })?;
        assert_eq!(reads, 512);
        GraphPage {
            key: query.stamp,
            members: vec![],
            bytes: vec![0; GRAPH_PAGE_BYTES + 1],
        }
        .keep(&path, 1);
        assert!(store::take_graph(&path, 1).is_none());
        drop(guard);
        assert!(store::take_graph(&path, 0).is_none());
        Ok(())
    }

    #[test]
    #[ignore = "synthetic cosine recall benchmark"]
    fn recall_probe() -> Result<()> {
        let path = PathBuf::from(format!("target/recall-{}", std::process::id()));
        let hits = fixture(4096);
        let vectors: Vec<_> = (0..hits.len()).map(|i| vector(i, 768)).collect();
        let mut total = 0;
        let mut times = Vec::new();
        for seed in 0..25 {
            let q = vector(seed + 10000, 768);
            let score = |i: usize| q.iter().zip(&vectors[i]).map(|(x, y)| x * y).sum::<f32>();
            let mut exact: Vec<_> = (0..hits.len()).map(|i| (i, score(i))).collect();
            exact.sort_by(|a, b| b.1.total_cmp(&a.1));
            let request = Query {
                cache: &path,
                stamp: blake3::hash(b"recall"),
                query: &q,
                count: 64,
                refresh: seed == 0,
                explain: false,
            };
            let start = Instant::now();
            let ids = request.search(&hits, |i| Ok(vectors[i].clone()))?;
            let mut candidates: Vec<_> = ids.into_iter().map(|i| (i, score(i))).collect();
            candidates.sort_by(|a, b| b.1.total_cmp(&a.1));
            if seed == 0 {
                continue;
            }
            times.push(start.elapsed().as_micros());
            total += exact[..8]
                .iter()
                .filter(|x| candidates[..8].contains(x))
                .count();
        }
        times.sort();
        eprintln!(
            "random 4096x768 recall@8={total}/192 median_us={} graph_bytes={}",
            times[12],
            store::open(&path)?.query_row("SELECT length(graph) FROM graphs_v1", [], |r| r
                .get::<_, i64>(0))?
        );
        Ok(())
    }
}
