//! Store raw term frequencies. Recompute IDF and length normalization over
//! exactly the requested scope so an edit never rewrites unrelated postings.
use super::*;
use rusqlite::params;
use std::collections::{BTreeSet, HashMap};

fn lookup(hits: &[Hit], terms: &BTreeSet<String>, cache: &Path) -> Result<Vec<f32>> {
    let mut db = store::open(cache)?;
    let tx = db.transaction()?;
    let mut ids = HashMap::<i64, Vec<usize>>::new();
    let mut bundles = BTreeSet::new();
    let mut lengths = Vec::with_capacity(hits.len());
    for (i, h) in hits.iter().enumerate() {
        let r = h.record.context("uncached document")?;
        bundles.insert((r.bundle, r.revision));
        ids.entry(r.doc).or_default().push(i);
        lengths.push(r.len);
    }
    for &(id, rev) in &bundles {
        let now: i64 = tx.query_row("SELECT revision FROM bundles_v2 WHERE id=?", [id], |r| {
            r.get(0)
        })?;
        ensure!(now == rev, "bundle changed");
    }
    let n = hits.len() as f32;
    let avg = (lengths.iter().sum::<usize>() as f32 / n).max(1.);
    let mut scores = vec![0.; hits.len()];
    let mut get = tx.prepare_cached("SELECT doc,tf FROM terms_v2 WHERE bundle=? AND term=?")?;
    let mut matches = Vec::new();
    for word in terms {
        matches.clear();
        for &(bundle, _) in &bundles {
            let mut rows = get.query(params![bundle, word])?;
            while let Some(row) = rows.next()? {
                if let Some(indices) = ids.get(&row.get::<_, i64>(0)?) {
                    let f: f32 = row.get(1)?;
                    for &i in indices {
                        matches.push((i, f))
                    }
                }
            }
        }
        let df = matches.len() as f32;
        for &(i, f) in &matches {
            scores[i] += rank::weight(n, df, avg, lengths[i], f);
        }
    }
    Ok(scores)
}
pub fn scores(
    hits: &[Hit],
    terms: &BTreeSet<String>,
    cache: &Path,
    explain: bool,
) -> Option<Vec<f32>> {
    if hits.len() < 256 {
        return None;
    }
    match lookup(hits, terms, cache) {
        Ok(scores) => {
            if explain {
                eprintln!("sqlite bm25: hit")
            }
            Some(scores)
        }
        Err(e) => {
            if explain {
                eprintln!("sqlite bm25: scan fallback ({e})")
            }
            None
        }
    }
}

// Keep one length table per stream scope. A table is checked out while a
// read transaction is active and returned only after all scores are cleared.
// Errors discard the dirty table. Revisions from the watcher remain visible.
pub(crate) struct Snapshot {
    prepared: bool,
    root: PathBuf,
    folder: String,
    bundle: i64,
    revision: i64,
    total: u64,
    docs: Vec<Document>,
    ids: Positions,
    frequencies: HashMap<String, Common>,
}
struct Document {
    id: i64,
    len: u32,
    score: f32,
}

// Retain only repeated, expensive posting lists in a foreground stream.
// One entry is usually two bytes. Zero escapes preserve arbitrary ordinals
// and f32 bits for sparse IDs, reordering, and uncommon term weights.
pub(crate) mod prepared;
const WINDOW_WORDS: usize = (4 * 1024 * 1024) / size_of::<u16>();

struct Common {
    count: usize,
    reads: usize,
    packed: Option<Box<[u16]>>,
}

fn encode_list(rows: &[(u32, u32, f32)]) -> Option<Box<[u16]>> {
    if rows.len() > WINDOW_WORDS {
        return None;
    }
    let mut buf = Vec::with_capacity(rows.len());
    let mut prev = 0;
    for &(_, i, tf) in rows {
        let delta = i.checked_sub(prev).unwrap_or(u32::MAX);
        let units = (tf * 2.) as u16;
        // 11 bits store a forward delta. Five bits store twice the TF,
        // covering half-point path weights without rounding.
        if delta < 2048 && (1..32).contains(&units) && f32::from(units) * 0.5 == tf {
            buf.push((delta as u16) << 5 | units);
        } else {
            let bits = tf.to_bits();
            buf.extend([
                0,
                i as u16,
                (i >> 16) as u16,
                bits as u16,
                (bits >> 16) as u16,
            ]);
        }
        if buf.len() > WINDOW_WORDS {
            return None;
        }
        prev = i;
    }
    Some(buf.into_boxed_slice())
}

fn visit_list(mut data: &[u16], mut visit: impl FnMut(u32, f32)) {
    let mut i = 0u32;
    while let Some((&next, rest)) = data.split_first() {
        data = rest;
        if next != 0 {
            i += u32::from(next >> 5);
            visit(i, f32::from(next & 31) * 0.5);
        } else {
            let wide = |a: u16, b: u16| u32::from(a) | (u32::from(b) << 16);
            i = wide(data[0], data[1]);
            visit(i, f32::from_bits(wide(data[2], data[3])));
            data = &data[4..];
        }
    }
}

fn remember_list(
    stats: &mut HashMap<String, Common>,
    word: &str,
    rows: &[(u32, u32, f32)],
    cache: bool,
) {
    let key = stats.entry(word.to_owned()).or_insert(Common {
        count: rows.len(),
        reads: 0,
        packed: None,
    });
    key.reads = key.reads.saturating_add(1);
    if !cache || key.reads < 2 || key.packed.is_some() || rows.len() > WINDOW_WORDS {
        return;
    }
    let reads = key.reads;
    // Keep equally or more frequently used entries. New observations
    // must earn their space rather than evicting the window on one read.
    let pinned: usize = stats
        .values()
        .filter(|s| s.reads >= reads)
        .filter_map(|s| s.packed.as_deref())
        .map(<[u16]>::len)
        .sum();
    if pinned + rows.len() > WINDOW_WORDS {
        return;
    }
    let Some(data) = encode_list(rows) else {
        return;
    };
    if pinned + data.len() > WINDOW_WORDS {
        return;
    }
    let mut used: usize = stats
        .values()
        .filter_map(|s| s.packed.as_deref())
        .map(<[u16]>::len)
        .sum();
    while used + data.len() > WINDOW_WORDS {
        let old = stats
            .iter_mut()
            .filter(|(_, s)| s.packed.is_some() && s.reads < reads)
            .min_by(|a, b| a.1.reads.cmp(&b.1.reads).then_with(|| a.0.cmp(b.0)))
            .unwrap()
            .1;
        used -= old.packed.take().unwrap().len();
    }
    stats.get_mut(word).unwrap().packed = Some(data);
}

// After incremental editing, row IDs can span a range much larger than
// the live corpus. Never size the dense table solely by the highest ID.
enum Positions {
    Dense(i64, Vec<u32>),
    Sparse(HashMap<i64, u32>),
}
impl Positions {
    fn build(docs: &[Document], min: i64, max: i64) -> Self {
        if let Some(span) = max.checked_sub(min).and_then(|d| usize::try_from(d).ok())
            && span < docs.len().saturating_mul(3)
        {
            let mut ids = vec![u32::MAX; span + 1];
            for (i, d) in docs.iter().enumerate() {
                ids[(d.id - min) as usize] = i as u32;
            }
            Self::Dense(min, ids)
        } else {
            Self::Sparse(
                docs.iter()
                    .enumerate()
                    .map(|(i, d)| (d.id, i as u32))
                    .collect(),
            )
        }
    }
    fn get(&self, id: i64) -> Option<u32> {
        match self {
            Self::Dense(min, table) => table
                .get(usize::try_from(id.checked_sub(*min)?).ok()?)
                .copied()
                .filter(|&i| i != u32::MAX),
            Self::Sparse(table) => table.get(&id).copied(),
        }
    }
}

impl Snapshot {
    fn read(
        tx: &rusqlite::Transaction<'_>,
        root: &Path,
        bundle: i64,
        revision: i64,
        folder: &str,
    ) -> Result<Self> {
        let mut docs;
        let (mut min, mut max) = (i64::MAX, i64::MIN);
        let mut total = 0u64;
        if let Some(upper) = tree::upper(folder) {
            // Covering index. No metadata, path allocation or siblings.
            let mut stmt = tx.prepare_cached(
                "SELECT id,len FROM docs_v2 INDEXED BY docs_path_lengths
                 WHERE bundle=? AND meta IS NOT NULL AND path>=? AND path<? ORDER BY path",
            )?;
            let mut rows = stmt.query(params![bundle, folder, upper])?;
            docs = Vec::new();
            while let Some(entry) = rows.next()? {
                let id: i64 = entry.get(0)?;
                let len: u32 = entry.get(1)?;
                min = min.min(id);
                max = max.max(id);
                total += u64::from(len);
                docs.push(Document { id, len, score: 0. });
            }
            ensure!(docs.len() < u32::MAX as usize, "too many documents");
        } else {
            ensure!(folder.is_empty(), "unnormalized folder");
            let mut stmt =
                tx.prepare_cached("SELECT packed FROM lengths_v1 WHERE bundle=? AND revision=?")?;
            let mut rows = stmt.query(params![bundle, revision])?;
            let packed = rows
                .next()?
                .context("missing length snapshot")?
                .get_ref(0)?
                .as_blob()?;
            ensure!(
                packed.len() % 12 == 0 && packed.len() / 12 < u32::MAX as usize,
                "invalid length snapshot"
            );
            docs = Vec::with_capacity(packed.len() / 12);
            for entry in packed.chunks_exact(12) {
                let id = i64::from_le_bytes(entry[..8].try_into()?);
                let len = u32::from_le_bytes(entry[8..].try_into()?);
                total += u64::from(len);
                min = min.min(id);
                max = max.max(id);
                docs.push(Document { id, len, score: 0. });
            }
        }
        let ids = Positions::build(&docs, min, max);
        Ok(Self {
            prepared: prepared::available(tx, folder, docs.len()),
            root: root.to_owned(),
            folder: folder.to_owned(),
            bundle,
            revision,
            total,
            docs,
            ids,
            frequencies: HashMap::new(),
        })
    }
}

pub(crate) const PREFIXES: [&str; 2] = ["project", "global"];

// The folder is normalized once. It determines the set of roots, corpus
// statistics, in-memory positions, and cached postings, not a post-filter.
#[derive(Clone, Copy)]
pub(crate) struct Selection<'a> {
    pub roots: [&'a Path; 2],
    pub scope: Scope,
    pub cache: &'a Path,
    pub format: Format,
    pub branch: Option<&'a str>,
}

impl Selection<'_> {
    pub(crate) fn bundles(&self) -> Result<Vec<(usize, PathBuf)>> {
        let mut roots = vec![];
        for (slot, root) in self.roots.iter().enumerate() {
            if matches!((slot, self.scope), (0, Scope::Global) | (1, Scope::Project))
                || self
                    .branch
                    .is_some_and(|key| key.split_once(':').map(|x| x.0) != Some(PREFIXES[slot]))
                || !root.try_exists()?
            {
                continue;
            }
            ensure!(root.is_dir(), "invalid bundle");
            roots.push((slot, root.canonicalize()?));
        }
        ensure!(!roots.is_empty(), "no bundle");
        Ok(roots)
    }
    pub(crate) fn folder(&self) -> &str {
        self.branch
            .and_then(|b| b.split_once(':'))
            .map_or("", |x| x.1)
    }
    pub(crate) fn shortlist(&self, query: &str, limit: usize, explain: bool) -> Result<Vec<Hit>> {
        let terms: BTreeSet<_> = rank::tokens(query).into_iter().collect();
        ensure!(!terms.is_empty(), "no searchable terms");
        let roots = self.bundles()?;
        let cache = self.cache;
        let format = self.format;
        let folder = self.folder();
        let mut db = store::reader(cache)?;
        // If validation is due, release the reader before reconciling the
        // catalog. Reopen a snapshot rather than deserializing the whole wiki.
        for pass in 0..2 {
            let tx = db.transaction()?;
            let mut revisions = vec![];
            for (slot, root) in &roots {
                use rusqlite::OptionalExtension;
                let state: Option<(i64,i64)>=tx.prepare_cached(
                "SELECT b.id,b.revision FROM bundles_v2 b JOIN lengths_v1 l ON l.bundle=b.id AND l.revision=b.revision WHERE b.root=? AND (unixepoch()-b.checked BETWEEN 0 AND 59 OR ?)"
            )?.query_row(params![format.key(root).as_ref(),store::validated(root)],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
                if let Some((bundle, rev)) = state {
                    revisions.push((*slot, root, bundle, rev));
                }
            }
            if revisions.len() != roots.len() {
                drop(tx);
                ensure!(pass == 0, "unavailable length snapshot");
                for (_, root) in &roots {
                    catalog::bundle_index(root, cache, true, false, format)?;
                }
                continue;
            }
            let mut bundles = Vec::with_capacity(roots.len());
            let mut reused = 0;
            for (slot, root, bundle, rev) in revisions {
                let memo = store::take_snapshot(cache, slot);
                let data = match memo {
                    Some(s)
                        if s.root == *root
                            && s.folder == folder
                            && (s.bundle, s.revision) == (bundle, rev) =>
                    {
                        reused += 1;
                        s
                    }
                    _ => Snapshot::read(&tx, root, bundle, rev, folder)?,
                };
                store::remember(root);
                bundles.push((slot, data));
            }
            let out = score_shortlist(&tx, &mut bundles, terms, limit, explain, reused)?;
            for (slot, data) in bundles {
                store::return_snapshot(cache, slot, data);
            }
            return Ok(out);
        }
        unreachable!()
    }
}

// Large postings for common terms often cannot change the leaders. Bound
// the maximum score still available, then rescore the contenders in the
// original term order. A loose bound or too many probes uses the full scan.
fn complete_candidates(
    tx: &rusqlite::Transaction<'_>,
    b: &mut Snapshot,
    terms: &[(&str, usize)],
    touched: &mut Vec<(u32, u32)>,
    limit: usize,
    avg: f32,
    deferred: (f32, usize),
) -> Result<bool> {
    use rusqlite::OptionalExtension;
    if touched.len() < limit || limit == 0 {
        return Ok(false);
    }
    let (remaining, rows) = deferred;
    let score = |i: u32| b.docs[i as usize].score;
    touched.select_nth_unstable_by(limit - 1, |a, b| score(b.1).total_cmp(&score(a.1)));
    let kth = score(touched[limit - 1].1);
    // All contributions are nonnegative, so the k-th partial score is a
    // lower bound. Leave ample f32 headroom for at most 64 additions,
    // including the rounding of the maximum per-term contribution.
    let threshold = kth * 0.999 - remaining;
    if threshold <= 0. || !threshold.is_finite() {
        return Ok(false);
    }
    let cap = (rows / 40).min(4096) / terms.len();
    if cap < limit
        || touched
            .iter()
            .filter(|&&(_, i)| score(i) >= threshold)
            .take(cap + 1)
            .count()
            > cap
    {
        return Ok(false);
    }
    touched.retain(|&(_, i)| {
        let doc = &mut b.docs[i as usize];
        let keep = doc.score >= threshold;
        doc.score = 0.;
        keep
    });
    let n = b.docs.len() as f32;
    let mut get =
        tx.prepare_cached("SELECT tf FROM terms_v2 WHERE bundle=? AND term=? AND doc=?")?;
    for &(word, df) in terms {
        if df == 0 {
            continue;
        }
        let factor = rank::weight_factor(n, df as f32);
        for &(_, i) in touched.iter() {
            let d = &mut b.docs[i as usize];
            if let Some(tf) = get
                .query_row(params![b.bundle, word, d.id], |r| r.get::<_, f32>(0))
                .optional()?
            {
                d.score += rank::weighted_tf(factor, avg, d.len as usize, tf);
            }
        }
    }
    Ok(true)
}

fn score_shortlist(
    tx: &rusqlite::Transaction<'_>,
    bundles: &mut [(usize, Snapshot)],
    terms: BTreeSet<String>,
    limit: usize,
    explain: bool,
    reused: usize,
) -> Result<Vec<Hit>> {
    let size = bundles.iter().map(|(_, b)| b.docs.len()).sum::<usize>();
    if size == 0 {
        return Ok(vec![]);
    }
    let n = size as f32;
    let avg = (bundles.iter().map(|(_, b)| b.total).sum::<u64>() as f32 / n).max(1.);
    let mut retained = 0;
    let single = bundles.len() == 1;
    let mut matches = Vec::new();
    let mut touched = Vec::new();
    let mut stmt = tx.prepare_cached("SELECT doc,tf FROM terms_v2 WHERE bundle=? AND term=?")?;
    let mut small = None;
    // For tiny folders, one indexed intersection per in-scope document
    // beats walking a corpus-wide posting for a very common term.
    if single && !bundles[0].1.folder.is_empty() && size <= 64 {
        small = Some(tx.prepare_cached(
            "SELECT d.id,t.tf FROM docs_v2 d INDEXED BY docs_path_lengths
             CROSS JOIN terms_v2 t ON t.bundle=?1 AND t.term=?2 AND t.doc=d.id
             WHERE d.bundle=?1 AND d.meta IS NOT NULL AND d.path>=?3 AND d.path<?4",
        )?);
    }
    let mut pruning = bundles.len() == 1
        && size >= 50_000
        && limit <= 32
        && (2..=64).contains(&terms.len())
        && !bundles[0].1.frequencies.is_empty();
    loop {
        let mut rest = 0.;
        let mut skipped = 0;
        let mut counts = Vec::new();
        for word in &terms {
            // Learn broad posting lists during normal reads. A COUNT scan
            // for every term slows short queries and wide reranking pools.
            if single {
                let b = &mut bundles[0].1;
                if prepared::load(tx, b, word) && explain {
                    eprintln!("sqlite bm25: prepared posting");
                }
                if let Some(list) = b.frequencies.get_mut(word) {
                    if pruning {
                        counts.push((word.as_str(), list.count));
                    }
                    let factor = rank::weight_factor(n, list.count as f32);
                    if let Some(data) = &list.packed {
                        list.reads = list.reads.saturating_add(1);
                        retained += list.count;
                        visit_list(data, |i, f| {
                            let d = &mut b.docs[i as usize];
                            if d.score == 0. {
                                touched.push((0, i));
                            }
                            d.score += rank::weighted_tf(factor, avg, d.len as usize, f);
                        });
                        continue;
                    }
                    if pruning {
                        rest += factor;
                        skipped += list.count;
                        continue;
                    }
                }
            }
            matches.clear();
            for (idx, (_, b)) in bundles.iter().enumerate() {
                let mut rows = if let Some(get) = small.as_mut() {
                    get.query(params![b.bundle, word, b.folder, tree::upper(&b.folder)])?
                } else {
                    stmt.query(params![b.bundle, word])?
                };
                while let Some(r) = rows.next()? {
                    let id: i64 = r.get(0)?;
                    let Some(i) = b.ids.get(id) else {
                        ensure!(!b.folder.is_empty(), "missing document");
                        continue;
                    };
                    matches.push((idx as u32, i, r.get::<_, f32>(1)?));
                }
            }
            if pruning {
                counts.push((word.as_str(), matches.len()));
            }
            if bundles.len() == 1
                && matches.len() >= (size / 32).max(256)
                && store::streaming()
                && word.len() <= 64
                && (bundles[0].1.frequencies.len() < 256
                    || bundles[0].1.frequencies.contains_key(word))
            {
                remember_list(&mut bundles[0].1.frequencies, word, &matches, true);
            }
            let factor = rank::weight_factor(n, matches.len() as f32);
            for &(idx, i, f) in &matches {
                let d = &mut bundles[idx as usize].1.docs[i as usize];
                if d.score == 0. {
                    touched.push((idx, i));
                }
                d.score += rank::weighted_tf(factor, avg, d.len as usize, f);
            }
        }
        if skipped == 0 {
            break;
        }
        if complete_candidates(
            tx,
            &mut bundles[0].1,
            &counts,
            &mut touched,
            limit,
            avg,
            (rest, skipped),
        )? {
            if explain {
                eprintln!(
                    "sqlite bm25: deferred={skipped} contenders={}",
                    touched.len()
                );
            }
            break;
        }
        for (_, i) in touched.drain(..) {
            bundles[0].1.docs[i as usize].score = 0.;
        }
        pruning = false;
    }
    // The path ordinal in the packed snapshot breaks ties, never insertion ID.
    let score = |&(b, i): &(u32, u32)| bundles[b as usize].1.docs[i as usize].score;
    let compare = |a: &(u32, u32), b: &(u32, u32)| score(b).total_cmp(&score(a)).then(a.cmp(b));
    if touched.len() > limit {
        touched.select_nth_unstable_by(limit, compare);
    }
    let count = limit.min(touched.len());
    touched[..count].sort_unstable_by(compare);
    let mut get = tx.prepare_cached("SELECT path,meta FROM docs_v2 WHERE id=? AND bundle=?")?;
    if explain {
        eprintln!(
            "sqlite bm25: shortlist packed={size} reused={reused} touched={} retained={retained}",
            touched.len()
        );
    }
    let mut out = Vec::with_capacity(count);
    for &(idx, i) in &touched[..count] {
        let (slot, b) = &bundles[idx as usize];
        let d = &b.docs[i as usize];
        let (path, raw): (String, String) =
            get.query_row(params![d.id, b.bundle], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let id = format!("{}:{path}", PREFIXES[*slot]);
        let score = d.score;
        if explain {
            eprintln!("{id} bm25={score:.3} cosine=0.0000 score={score:.3}");
        }
        out.push(Hit {
            cosine: None,
            id,
            record: None,
            meta: serde_json::from_str(&raw)?,
        });
    }
    for (idx, i) in touched {
        bundles[idx as usize].1.docs[i as usize].score = 0.;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compact_lists_roundtrip_and_bound_space() {
        let rows = vec![
            (0, 0, 1.),
            (0, 2047, 1.5),
            (0, 2048, 15.5),
            (0, 4096, 16.),
            (0, 1, 17.25),
            (0, 5, 0.3),
            (0, u32::MAX - 2, 9.),
            (0, 4, 3.5),
        ];
        let encoded = encode_list(&rows).unwrap();
        let mut seen = Vec::new();
        visit_list(&encoded, |i, f| seen.push((0, i, f)));
        assert_eq!(seen, rows);
        let mut stats = HashMap::new();
        remember_list(&mut stats, "topic", &rows, true);
        assert!(stats["topic"].packed.is_none());
        remember_list(&mut stats, "topic", &rows, true);
        assert_eq!(stats["topic"].packed.as_ref(), Some(&encoded));
        let count = WINDOW_WORDS - encoded.len();
        stats.insert(
            "large".into(),
            Common {
                count,
                reads: 3,
                packed: Some(vec![1; count].into_boxed_slice()),
            },
        );
        remember_list(&mut stats, "new", &rows, true);
        remember_list(&mut stats, "new", &rows, true);
        assert!(stats["new"].packed.is_none());
        remember_list(&mut stats, "new", &rows, true);
        assert!(stats["topic"].packed.is_none());
        assert!(stats["new"].packed.is_some());
        assert_eq!(
            stats
                .values()
                .filter_map(|s| s.packed.as_ref())
                .map(|v| v.len())
                .sum::<usize>(),
            WINDOW_WORDS
        );
    }

    #[test]
    fn broad_terms_match_exhaustive_scores_and_ties() -> Result<()> {
        // A broad posting with positive weight must still affect ordering.
        // Path order is the opposite of insertion ID to exercise tie breaks.
        let mut db = rusqlite::Connection::open_in_memory()?;
        let tx = db.transaction()?;
        tx.execute_batch("CREATE TABLE docs_v2(id INTEGER PRIMARY KEY, bundle INTEGER, path TEXT, meta TEXT);
            CREATE TABLE terms_v2(bundle INTEGER,term TEXT,doc INTEGER,tf REAL,
                       PRIMARY KEY(bundle,term,doc)) WITHOUT ROWID;
            CREATE TABLE lengths_v1(bundle INTEGER, revision INTEGER, packed BLOB);
            WITH RECURSIVE seq(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM seq WHERE i<50000)
            INSERT INTO terms_v2 SELECT 1,'common',i,(i%7)+1 FROM seq;
            INSERT INTO terms_v2 SELECT 1,'rare',doc,2 FROM terms_v2 WHERE term='common' AND doc<=18;
            INSERT INTO terms_v2 SELECT 1,'other',doc,2 FROM terms_v2 WHERE term='common' AND doc BETWEEN 10 AND 32;")?;
        let meta = serde_json::to_string(&Meta::default())?;
        tx.execute("INSERT INTO docs_v2 SELECT doc,1,printf('%05d.md',50000-doc),? FROM terms_v2 WHERE term='common'",[meta])?;
        let mut packed = Vec::new();
        for id in (1..=50_000i64).rev() {
            packed.extend(id.to_le_bytes());
            packed.extend(55u32.to_le_bytes());
        }
        tx.execute("INSERT INTO lengths_v1 VALUES (1,1,?)", [packed])?;
        let _session = store::stream(Path::new("test"), true);
        let mut tables = [(0, Snapshot::read(&tx, Path::new("a"), 1, 1, "")?)];
        for words in [
            "rare common",
            "common rare other",
            "common missing",
            "rare other",
            "common",
            "other common rare",
        ] {
            for limit in [1, 3, 8, 32] {
                tables[0].1.frequencies.clear();
                let mut ask = || -> Result<Vec<String>> {
                    let terms = rank::tokens(words).into_iter().collect();
                    Ok(score_shortlist(&tx, &mut tables, terms, limit, false, 0)?
                        .into_iter()
                        .map(|h| h.id)
                        .collect())
                };
                let expected = ask()?;
                assert_eq!(expected, ask()?, "{words} {limit}");
                assert_eq!(expected, ask()?, "{words} {limit}");
                assert!(tables[0].1.docs.iter().all(|d| d.score == 0.));
                if words == "common" {
                    assert!(tables[0].1.frequencies["common"].packed.is_some());
                }
            }
        }
        Ok(())
    }
    #[test]
    fn dense_and_sparse_lookup_preserve_path_order() {
        for high in [6, 5_000_000] {
            let docs = [high, 4].map(|id| Document {
                id,
                len: 1,
                score: 0.,
            });
            let ids = Positions::build(&docs, 4, high);
            assert_eq!(ids.get(2), None);
            assert_eq!(ids.get(5), None);
            assert_eq!(ids.get(high), Some(0));
            assert_eq!(ids.get(4), Some(1));
        }
    }
}
