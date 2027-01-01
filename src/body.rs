//! Optional full-text ranking for `--mode body`. Tantivy stores only the
//! catalog row ID and an inverted index. Markdown stays authoritative: a
//! changed file gets a new row ID, so the difference between two ID sets is
//! the whole update.
use super::*;
use rayon::prelude::*;
use rusqlite::{OptionalExtension, params};
use rust_stemmers::{Algorithm, Stemmer};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::{Duration, Instant};
use tantivy::collector::{FilterCollector, TopDocs};
use tantivy::query::{BooleanQuery, Occur, Query, TermQuery};
use tantivy::schema::{
    FAST, Field, INDEXED, IndexRecordOption, Schema, TextFieldIndexing, TextOptions,
};
use tantivy::tokenizer::{Token, TokenStream, Tokenizer};
use tantivy::{Index, IndexWriter, TantivyDocument, Term};

// A single field keeps every clause a plain term scorer, which lets
// Tantivy skip blocks that cannot reach the top results.
const TITLE_WEIGHT: usize = 3;
const LONGEST: usize = 64;
// Term counts alone place long pages above the paragraph that answers the
// question. Reread this many candidates and look for query words that are
// close to each other in both places.
const POOL: usize = 100;
const QUERY_REACH: usize = 2;
const PAGE_REACH: usize = 4;
const COMMON: &[&str] = &[
    "a", "about", "an", "and", "any", "are", "as", "at", "be", "been", "by", "can", "did", "do",
    "does", "for", "from", "had", "has", "have", "how", "if", "in", "into", "is", "it", "its",
    "not", "of", "on", "or", "our", "should", "than", "that", "the", "their", "then", "there",
    "these", "this", "those", "to", "was", "we", "were", "what", "when", "where", "which", "who",
    "why", "will", "with",
];

fn words(text: &str) -> Vec<String> {
    let stemmer = Stemmer::create(Algorithm::English);
    rank::tokens(text)
        .into_iter()
        .filter(|w| w.len() <= LONGEST)
        .map(|w| {
            if w.bytes().all(|b| b.is_ascii_lowercase()) {
                stemmer.stem(&w).into_owned()
            } else {
                w
            }
        })
        .collect()
}

// Words in query order. Tokens of one Hangul word share a position.
fn query_words(query: &str) -> Vec<Vec<String>> {
    let split = |keep: &dyn Fn(&str) -> bool| -> Vec<Vec<String>> {
        query
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty() && keep(w))
            .map(words)
            .filter(|w| !w.is_empty())
            .collect()
    };
    let found = split(&|w| !COMMON.contains(&w.to_lowercase().as_str()));
    // A question made only of common words still deserves an answer.
    if found.is_empty() {
        split(&|_| true)
    } else {
        found
    }
}

// Pairs of nearby query words, weighted by how rare both words are.
struct Pairs {
    terms: HashMap<String, usize>,
    partners: Vec<Vec<(usize, usize)>>,
    weights: Vec<f32>,
    total: f32,
}
impl Pairs {
    fn new(query: &[Vec<String>], mut idf: impl FnMut(&str) -> Result<f32>) -> Result<Self> {
        let mut terms = HashMap::new();
        for w in query.iter().flatten() {
            let n = terms.len();
            terms.entry(w.clone()).or_insert(n);
        }
        let mut seen = HashSet::new();
        let mut partners = vec![Vec::new(); terms.len()];
        let mut weights = Vec::new();
        for (i, left) in query.iter().enumerate() {
            for right in query.iter().skip(i + 1).take(QUERY_REACH) {
                for a in left {
                    for b in right {
                        let (x, y) = (terms[a], terms[b]);
                        if x == y || !seen.insert((x.min(y), x.max(y))) {
                            continue;
                        }
                        partners[x].push((y, weights.len()));
                        partners[y].push((x, weights.len()));
                        weights.push(idf(a)? + idf(b)?);
                    }
                }
            }
        }
        let total = weights.iter().sum();
        Ok(Self {
            terms,
            partners,
            weights,
            total,
        })
    }
    // The share of pair weight found within PAGE_REACH words, from 0 to 1.
    fn score(&self, text: &str) -> f32 {
        let mut last = vec![None::<usize>; self.terms.len()];
        let mut met = vec![false; self.weights.len()];
        let split = text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty());
        // Pages repeat most of their words, so stem each spelling once.
        let mut known: HashMap<&str, Vec<usize>> = HashMap::new();
        for (at, word) in split.enumerate() {
            let hits = known.entry(word).or_insert_with(|| {
                words(word)
                    .iter()
                    .filter_map(|w| self.terms.get(w).copied())
                    .collect()
            });
            for &x in hits.iter() {
                for &(y, pair) in &self.partners[x] {
                    if last[y].is_some_and(|p| at - p <= PAGE_REACH) {
                        met[pair] = true;
                    }
                }
            }
            for &x in hits.iter() {
                last[x] = Some(at);
            }
        }
        let sum: f32 = self
            .weights
            .iter()
            .zip(met)
            .filter_map(|(w, m)| m.then_some(*w))
            .sum();
        sum / self.total
    }
}

#[derive(Clone)]
struct Words;
struct Stream {
    words: std::vec::IntoIter<String>,
    token: Token,
}
impl Tokenizer for Words {
    type TokenStream<'a> = Stream;
    fn token_stream<'a>(&'a mut self, text: &'a str) -> Stream {
        Stream {
            words: words(text).into_iter(),
            token: Token::default(),
        }
    }
}
impl TokenStream for Stream {
    fn advance(&mut self) -> bool {
        let Some(word) = self.words.next() else {
            return false;
        };
        self.token.text = word;
        self.token.position = self.token.position.wrapping_add(1);
        true
    }
    fn token(&self) -> &Token {
        &self.token
    }
    fn token_mut(&mut self) -> &mut Token {
        &mut self.token
    }
}

struct Fields {
    id: Field,
    text: Field,
}

fn open(dir: &Path) -> Result<(Index, Fields)> {
    let mut schema = Schema::builder();
    let id = schema.add_u64_field("id", INDEXED | FAST);
    let text = schema.add_text_field(
        "text",
        TextOptions::default().set_indexing_options(
            TextFieldIndexing::default()
                .set_tokenizer("okctx")
                .set_index_option(IndexRecordOption::WithFreqs),
        ),
    );
    let schema = schema.build();
    fs::create_dir_all(dir)?;
    let attempt = || -> Result<Index> {
        Ok(Index::open_or_create(
            tantivy::directory::MmapDirectory::open(dir)?,
            schema.clone(),
        )?)
    };
    let index = attempt().with_context(|| {
        format!(
            "cannot open the body index. Delete {} to rebuild it",
            dir.display()
        )
    })?;
    index.tokenizers().register("okctx", Words);
    Ok((index, Fields { id, text }))
}

fn text(meta: &Meta, key: &str, body: &str) -> String {
    let mut out = String::with_capacity(body.len() + 512);
    for _ in 0..TITLE_WEIGHT {
        out.push_str(&meta.title);
        out.push('\n');
    }
    for part in meta.tags.iter().map(String::as_str).chain([
        key,
        meta.description.as_str(),
        meta.kind.as_str(),
        body,
    ]) {
        out.push_str(part);
        out.push('\n');
    }
    out
}

fn indexed(index: &Index) -> Result<HashSet<u64>> {
    let searcher = index.reader()?.searcher();
    let mut ids = HashSet::with_capacity(searcher.num_docs() as usize);
    for segment in searcher.segment_readers() {
        let column = segment.fast_fields().u64("id")?;
        ids.extend(segment.doc_ids_alive().filter_map(|doc| column.first(doc)));
    }
    Ok(ids)
}

// The payload is committed together with the postings. It names both the
// catalog database and its revision, so a deleted or replaced catalog can
// never be paired with row IDs from an older one.
fn current(index: &Index, stamp: &str) -> Result<bool> {
    Ok(index.load_metas()?.payload.as_deref() == Some(stamp))
}

fn sync(
    index: &Index,
    fields: &Fields,
    db: &rusqlite::Connection,
    (root, bundle, format): (&Path, i64, Format),
    stamp: &str,
    explain: bool,
) -> Result<()> {
    if current(index, stamp)? {
        return Ok(());
    }
    let started = Instant::now();
    let catalog = stamp.split_once(':').map_or("", |s| s.0);
    let live: Vec<(u64, String)> = db
        .prepare("SELECT id,path FROM docs_v2 WHERE bundle=? AND meta IS NOT NULL")?
        .query_map([bundle], |r| Ok((r.get::<_, i64>(0)? as u64, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let bulk = live.len() >= 1024;
    let threads = if bulk {
        std::thread::available_parallelism().map_or(1, |n| n.get().min(4))
    } else {
        1
    };
    let heap = threads * if bulk { 64 } else { 16 } * 1024 * 1024;
    let mut writer: IndexWriter = loop {
        match index.writer_with_num_threads(threads, heap) {
            Ok(w) => break w,
            Err(tantivy::TantivyError::LockFailure(..)) => {
                // Another process is applying the same change.
                ensure!(
                    started.elapsed() < Duration::from_secs(10),
                    "another process is building the body index. Retry when it finishes"
                );
                std::thread::sleep(Duration::from_millis(50));
                if current(index, stamp)? {
                    return Ok(());
                }
            }
            Err(e) => return Err(e.into()),
        }
    };
    // Row IDs are comparable only within the same catalog database.
    let same = index
        .load_metas()?
        .payload
        .is_some_and(|p| p.split_once(':').is_some_and(|s| s.0 == catalog));
    let mut old = if same {
        indexed(index)?
    } else {
        writer.delete_all_documents()?;
        HashSet::new()
    };
    let added: Vec<_> = live.into_iter().filter(|(id, _)| !old.remove(id)).collect();
    for &id in &old {
        writer.delete_term(Term::from_field_u64(fields.id, id));
    }
    let adder = &writer;
    for part in added.chunks(2048) {
        part.par_iter().try_for_each(|(id, key)| -> Result<()> {
            // A file that vanished or broke after the catalog check leaves
            // the next check with a new revision, which retries it.
            let Ok(raw) = document_in(root, key, format).and_then(|p| Ok(fs::read_to_string(p)?))
            else {
                return Ok(());
            };
            if let Ok(Some((meta, body))) = format.parse(&raw, key) {
                let mut doc = TantivyDocument::default();
                doc.add_u64(fields.id, *id);
                doc.add_text(fields.text, text(&meta, key, body));
                adder.add_document(doc)?;
            }
            Ok(())
        })?;
    }
    let mut commit = writer.prepare_commit()?;
    commit.set_payload(stamp);
    commit.commit()?;
    writer.wait_merging_threads()?;
    if explain {
        eprintln!(
            "body index: added={} removed={} ms={}",
            added.len(),
            old.len(),
            started.elapsed().as_millis()
        );
    }
    Ok(())
}

pub(crate) fn search(
    selection: postings::Selection<'_>,
    query: &str,
    limit: usize,
    refresh: bool,
    explain: bool,
) -> Result<Vec<Hit>> {
    let sequence = query_words(query);
    let terms: BTreeSet<&String> = sequence.iter().flatten().collect();
    ensure!(!terms.is_empty(), "no searchable terms");
    let folder = selection.folder();
    let mut found: Vec<(f32, f32, Hit)> = Vec::new();
    for (slot, root) in selection.bundles()? {
        let (mut db, bundle) =
            catalog::bundle_index(&root, selection.cache, !refresh, refresh, selection.format)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS body_v1(bundle INTEGER PRIMARY KEY REFERENCES bundles_v2(id) ON DELETE CASCADE,stamp TEXT NOT NULL);",
        )?;
        db.execute(
            "INSERT OR IGNORE INTO body_v1 VALUES(?,lower(hex(randomblob(16))))",
            [bundle],
        )?;
        let tx = db.transaction()?;
        let stamp: String = tx.query_row(
            "SELECT s.stamp||':'||b.revision FROM body_v1 s JOIN bundles_v2 b ON b.id=s.bundle WHERE b.id=?",
            [bundle],
            |r| r.get(0),
        )?;
        let name = blake3::hash(selection.format.key(&root).as_ref()).to_hex();
        let (index, fields) = open(&selection.cache.join("body-v1").join(&name[..16]))?;
        sync(
            &index,
            &fields,
            &tx,
            (&root, bundle, selection.format),
            &stamp,
            explain,
        )?;
        if limit == 0 {
            continue;
        }
        let searcher = index.reader()?.searcher();
        let clauses = terms
            .iter()
            .map(|w| {
                let term = Term::from_field_text(fields.text, w);
                let query: Box<dyn Query> =
                    Box::new(TermQuery::new(term, IndexRecordOption::WithFreqs));
                (Occur::Should, query)
            })
            .collect::<Vec<_>>();
        let clauses = BooleanQuery::new(clauses);
        let size = searcher.num_docs() as f32;
        let pairs = Pairs::new(&sequence, |w| {
            let df = searcher.doc_freq(&Term::from_field_text(fields.text, w))? as f32;
            Ok((1. + (size - df + 0.5).max(0.) / (df + 0.5)).ln())
        })?;
        let near = !pairs.weights.is_empty() && pairs.total > 0.;
        let top = TopDocs::with_limit(if near { limit.max(POOL) } else { limit }).order_by_score();
        let rows = if folder.is_empty() {
            searcher.search(&clauses, &top)?
        } else {
            let upper = tree::upper(folder).context("unnormalized folder")?;
            let inside: HashSet<u64> = tx
                .prepare("SELECT id FROM docs_v2 WHERE bundle=? AND meta IS NOT NULL AND path>=? AND path<?")?
                .query_map(params![bundle, folder, upper], |r| {
                    r.get::<_, i64>(0).map(|n| n as u64)
                })?
                .collect::<rusqlite::Result<_>>()?;
            searcher.search(
                &clauses,
                &FilterCollector::new("id".into(), move |id: u64| inside.contains(&id), top),
            )?
        };
        let mut get = tx.prepare("SELECT path,meta FROM docs_v2 WHERE id=? AND bundle=?")?;
        let first = found.len();
        for (score, at) in rows {
            let id = searcher
                .segment_reader(at.segment_ord)
                .fast_fields()
                .u64("id")?
                .first(at.doc_id)
                .context("missing document ID")?;
            let Some((path, meta)) = get
                .query_row(params![id as i64, bundle], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })
                .optional()?
            else {
                continue;
            };
            found.push((
                score,
                0.,
                Hit {
                    cosine: None,
                    id: format!("{}:{path}", postings::PREFIXES[slot]),
                    meta: serde_json::from_str(&meta)?,
                    record: None,
                },
            ));
        }
        if near {
            found[first..].par_iter_mut().for_each(|(_, close, hit)| {
                let key = hit.id.split_once(':').unwrap().1;
                let raw = document_in(&root, key, selection.format)
                    .and_then(|p| Ok(fs::read_to_string(p)?));
                // An unreadable page keeps its term score only.
                if let Ok(raw) = raw
                    && let Ok(Some((meta, body))) = selection.format.parse(&raw, key)
                {
                    *close = pairs.score(&format!("{}\n{body}", meta.title));
                }
            });
        }
    }
    let best = found.iter().map(|x| x.0).fold(f32::MIN_POSITIVE, f32::max);
    let score = |x: &(f32, f32, Hit)| x.0 / best + x.1;
    found.sort_by(|a, b| {
        score(b)
            .total_cmp(&score(a))
            .then_with(|| a.2.id.cmp(&b.2.id))
    });
    found.truncate(limit);
    if explain {
        for x in &found {
            eprintln!("{} body={:.3} near={:.3}", x.2.id, x.0, x.1);
        }
    }
    Ok(found.into_iter().map(|x| x.2).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn words_match_inflections_and_korean_pairs() {
        assert_eq!(words("Rotations"), words("rotation"));
        assert!(words("서버배포를").contains(&"배포".to_owned()));
        assert!(words(&"x".repeat(100)).is_empty());
        // Identifiers keep their spelling.
        assert!(words("E0425 rw70b").contains(&"rw70b".to_owned()));
    }
    #[test]
    fn common_words_are_dropped_unless_nothing_else_remains() {
        let found = query_words("What is the rotation interval?");
        assert_eq!(found.len(), 2);
        assert!(!query_words("what is this").is_empty());
    }
    #[test]
    fn nearby_pairs_outscore_scattered_words() {
        let query = query_words("tenant key rotation");
        let pairs = Pairs::new(&query, |_| Ok(1.)).unwrap();
        let close = pairs.score("Rotation of every tenant key is automatic.");
        let scattered = pairs.score(&format!(
            "tenant {} key {} rotation",
            "filler ".repeat(20),
            "filler ".repeat(20)
        ));
        assert_eq!(close, 1.);
        assert_eq!(scattered, 0.);
        // Hangul pairs compare words, not their syllable tokens.
        let pairs = Pairs::new(&query_words("배포 확인"), |_| Ok(1.)).unwrap();
        assert_eq!(pairs.score("서버배포를 확인합니다"), 1.);
        // One word has no neighbour to compare.
        let single = Pairs::new(&query_words("rotation"), |_| Ok(1.)).unwrap();
        assert!(single.weights.is_empty());
    }
}
