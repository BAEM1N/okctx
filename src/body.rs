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

// Runs of letters and digits, as split(!is_alphanumeric) gives them. Bytes
// decide for ASCII, which is much faster on long pages.
fn runs(text: &str) -> impl Iterator<Item = &str> {
    let bytes = text.as_bytes();
    let mut at = 0;
    // The width of the character at a position, and whether it joins a word.
    let step = move |at: usize| {
        let b = bytes[at];
        if b.is_ascii() {
            (1, b.is_ascii_alphanumeric())
        } else {
            let c = text[at..].chars().next().unwrap();
            (c.len_utf8(), c.is_alphanumeric())
        }
    };
    std::iter::from_fn(move || {
        while at < bytes.len() {
            let (width, inside) = step(at);
            if inside {
                break;
            }
            at += width;
        }
        let start = at;
        while at < bytes.len() {
            let (width, inside) = step(at);
            if !inside {
                break;
            }
            at += width;
        }
        (start < at).then(|| &text[start..at])
    })
}

// Query terms in each spelling met so far. Pages share most of their words,
// so a run over many pages stems a spelling only once.
type Known = HashMap<String, Vec<usize>>;

// Pairs of nearby query words, weighted by how rare both words are.
struct Pairs {
    terms: HashMap<String, usize>,
    // First two bytes of the ASCII terms. See may_match.
    starts: Vec<bool>,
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
        let mut starts = vec![false; 128 * 128];
        for term in terms.keys().filter(|w| w.is_ascii()) {
            let row = term.as_bytes()[0] as usize * 128;
            match term.as_bytes().get(1) {
                Some(&b) => starts[row + b as usize] = true,
                None => starts[row..row + 128].fill(true),
            }
        }
        Ok(Self {
            terms,
            starts,
            partners,
            weights,
            total,
        })
    }
    // Most words on a page cannot match, and their first two letters show it.
    // Lowercasing and stemming keep those letters in an ASCII word, except
    // that the stemmer turns dying, lying and tying into die, lie and tie.
    fn may_match(&self, word: &str) -> bool {
        let bytes = word.as_bytes();
        match (bytes[0], bytes.get(1)) {
            (a, Some(&b)) if a < 128 && b < 128 => {
                let row = a.to_ascii_lowercase() as usize * 128;
                let b = b.to_ascii_lowercase();
                self.starts[row + b as usize]
                    || b == b'y' && self.starts[row + b'i' as usize]
                    || !word.is_ascii()
            }
            _ => true,
        }
    }
    fn terms_in<'a>(&self, word: &str, known: &'a mut Known) -> &'a [usize] {
        if !self.may_match(word) {
            return &[];
        }
        if !known.contains_key(word) {
            let hits = words(word)
                .iter()
                .filter_map(|w| self.terms.get(w).copied())
                .collect();
            known.insert(word.to_owned(), hits);
        }
        &known[word]
    }
    // The share of pair weight found within PAGE_REACH words, from 0 to 1.
    fn score(&self, text: &str, known: &mut Known) -> f32 {
        let mut last = vec![None::<usize>; self.terms.len()];
        let mut met = vec![false; self.weights.len()];
        for (at, word) in runs(text).enumerate() {
            let hits = self.terms_in(word, known);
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

// Finds the part of a page that best answers the query. Rare words and
// nearby query pairs count most, the same signals that ranked the page.
pub(crate) struct Passages {
    pairs: Pairs,
    rarity: Vec<f32>,
}
impl Passages {
    pub(crate) fn new(selection: postings::Selection<'_>, query: &str) -> Result<Self> {
        let mut indexes = Vec::new();
        for (_, root) in selection.bundles()? {
            let (index, fields) = open(&location(&selection, &root))?;
            indexes.push((index.reader()?.searcher(), fields.text));
        }
        Self::weigh(&query_words(query), |w| {
            let (mut size, mut df) = (0, 0);
            for (searcher, field) in &indexes {
                size += searcher.num_docs();
                df += searcher.doc_freq(&Term::from_field_text(*field, w))?;
            }
            Ok(rarity(size as f32, df as f32))
        })
    }
    fn weigh(query: &[Vec<String>], mut idf: impl FnMut(&str) -> Result<f32>) -> Result<Self> {
        let pairs = Pairs::new(query, &mut idf)?;
        let mut rarity = vec![0.; pairs.terms.len()];
        for (word, &n) in &pairs.terms {
            rarity[n] = idf(word)?;
        }
        Ok(Self { pairs, rarity })
    }

    // Byte range of the best run of sentences that fits in max bytes.
    pub(crate) fn find(&self, body: &str, max: usize) -> Option<std::ops::Range<usize>> {
        let pieces = pieces(body, max / 2);
        let mut known = Known::new();
        // Word position and query term of every match, grouped by piece.
        let mut at = 0;
        let hits: Vec<Vec<(usize, usize)>> = pieces
            .iter()
            .map(|p| {
                let mut row = Vec::new();
                for word in runs(&body[p.clone()]) {
                    row.extend(
                        self.pairs
                            .terms_in(word, &mut known)
                            .iter()
                            .map(|&n| (at, n)),
                    );
                    at += 1;
                }
                row
            })
            .collect();
        let mut best = None::<std::ops::Range<usize>>;
        let mut top = 0.;
        for (i, first) in pieces.iter().enumerate() {
            if hits[i].is_empty() {
                continue;
            }
            let mut last = vec![None::<usize>; self.rarity.len()];
            let mut met = vec![false; self.pairs.weights.len()];
            let mut score = 0.;
            let mut end = first.end;
            for (piece, row) in pieces[i..].iter().zip(&hits[i..]) {
                if piece.end - first.start > max {
                    break;
                }
                end = piece.end;
                for &(at, x) in row {
                    if last[x].is_none() {
                        score += self.rarity[x];
                    }
                    for &(y, pair) in &self.pairs.partners[x] {
                        if !met[pair] && last[y].is_some_and(|p| at - p <= PAGE_REACH) {
                            met[pair] = true;
                            score += self.pairs.weights[pair] / 2.;
                        }
                    }
                    last[x] = Some(at);
                }
            }
            // On a tie inside the current passage, drop the weaker opening
            // and show more of what follows the match.
            let tighter = score == top && best.as_ref().is_some_and(|b| b.contains(&first.start));
            if score > top || tighter {
                top = score;
                best = Some(first.start..end);
            }
        }
        best
    }
}

// Sentences and lines without surrounding space. A longer one is cut at
// spaces, so every piece fits in max bytes.
fn pieces(body: &str, max: usize) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut push = |start: usize, end: usize| {
        let text = &body[start..end];
        let mut start = start + text.len() - text.trim_start().len();
        let end = start + text.trim().len();
        while end - start > max {
            let mut cut = start + max;
            while !body.is_char_boundary(cut) {
                cut -= 1;
            }
            if let Some(space) = body[start..cut].rfind(char::is_whitespace) {
                cut = start + space;
            }
            out.push(start..cut);
            let rest = &body[cut..end];
            start = cut + rest.len() - rest.trim_start().len();
        }
        if start < end {
            out.push(start..end);
        }
    };
    let mut start = 0;
    let mut stop = false;
    for (i, c) in body.char_indices() {
        if c == '\n' || stop && c.is_whitespace() {
            push(start, i);
            start = i;
        }
        stop = matches!(c, '.' | '!' | '?' | '。');
    }
    push(start, body.len());
    out
}

fn rarity(size: f32, df: f32) -> f32 {
    (1. + (size - df + 0.5).max(0.) / (df + 0.5)).ln()
}

fn location(selection: &postings::Selection<'_>, root: &Path) -> std::path::PathBuf {
    let name = blake3::hash(selection.format.key(root).as_ref()).to_hex();
    selection.cache.join("body-v1").join(&name[..16])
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
        let (index, fields) = open(&location(&selection, &root))?;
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
            Ok(rarity(size, df))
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
            found[first..]
                .par_iter_mut()
                .for_each_init(Known::new, |known, (_, close, hit)| {
                    let key = hit.id.split_once(':').unwrap().1;
                    let raw = document_in(&root, key, selection.format)
                        .and_then(|p| Ok(fs::read_to_string(p)?));
                    // An unreadable page keeps its term score only. The catalog
                    // already holds the title, so the YAML is not parsed again.
                    if let Ok(raw) = raw {
                        let text = format!("{}\n{}", hit.meta.title, markdown::body(&raw));
                        *close = pairs.score(&text, known);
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

// Agents word one need in several ways. Fuse the rankings by reciprocal rank
// so a page found by more than one wording rises and appears only once. The
// number names the query that ranked the page best, for quoting.
const WORDINGS: usize = 50;
const SMOOTH: f32 = 60.;
pub(crate) fn merged(
    selection: postings::Selection<'_>,
    queries: &[&str],
    limit: usize,
    refresh: bool,
    explain: bool,
) -> Result<Vec<(Hit, usize)>> {
    let depth = if queries.len() > 1 {
        limit.max(WORDINGS)
    } else {
        limit
    };
    let mut order = HashMap::new();
    let mut out: Vec<(f32, usize, usize, Hit)> = Vec::new();
    for (n, query) in queries.iter().enumerate() {
        let found = search(selection, query, depth, refresh && n == 0, explain)?;
        for (rank, hit) in found.into_iter().enumerate() {
            let score = 1. / (SMOOTH + rank as f32);
            let at = *order.entry(hit.id.clone()).or_insert(out.len());
            if at == out.len() {
                out.push((score, rank, n, hit));
                continue;
            }
            let row = &mut out[at];
            row.0 += score;
            if rank < row.1 {
                (row.1, row.2) = (rank, n);
            }
        }
    }
    // Stable, so equal scores keep the order of the first query.
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.truncate(limit);
    Ok(out.into_iter().map(|x| (x.3, x.2)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn skipping_words_never_changes_a_match() {
        let text = "Dying dye, LYING lies lye; tying ties tyre a A1 x-ray Yes yes's skies sky \
            news early only ugly Ångström naïve e\u{301}tude 배포Deploy deploys 서버배포를 ½ ² Straße \
            K8s İstanbul ﬁle generously arsenal 🙂ok _under_score_ being by Byes 42nd 3.14";
        let plain = || {
            text.split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
        };
        assert!(runs(text).eq(plain()));
        assert_eq!(runs("").count() + runs(" .🙂").count(), 0);
        for query in plain().chain(["die", "lie", "tie", "a", "배포", "deploy"]) {
            let pairs = Pairs::new(&query_words(query), |_| Ok(1.)).unwrap();
            for word in plain() {
                let want: Vec<_> = words(word)
                    .iter()
                    .filter_map(|w| pairs.terms.get(w).copied())
                    .collect();
                assert_eq!(
                    pairs.terms_in(word, &mut Known::new()),
                    want,
                    "{query} {word}"
                );
            }
        }
    }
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
    fn passages_are_short_exact_and_centered_on_the_answer() {
        let find = |query: &str, body: &str, max| {
            Passages::weigh(&query_words(query), |_| Ok(1.))
                .unwrap()
                .find(body, max)
        };
        let filler = "Other tenants wait. ".repeat(40);
        let body = format!("# Keys\n\n{filler}\nTenant keys rotate every 90 days.\n\n{filler}");
        let text = &body[find("how often do tenant keys rotate", &body, 120).unwrap()];
        assert!(
            text.starts_with("Tenant keys rotate every 90 days."),
            "{text}"
        );
        assert!(text.len() <= 120);
        assert!(find("absent", &body, 120).is_none());
        // No spaces or sentence ends, multibyte text, and a tiny limit.
        for body in [
            "가".repeat(500) + "배포확인" + &"나".repeat(500),
            "🙂 ".repeat(300) + "배포확인",
        ] {
            for max in [16, 33, 300] {
                let range = find("배포확인", &body, max).unwrap();
                assert!(range.len() <= max && !body[range].trim().is_empty());
            }
        }
        for body in ["", "\n\n", " . ! ? "] {
            assert!(find("keys", body, 300).is_none());
        }
    }
    #[test]
    fn nearby_pairs_outscore_scattered_words() {
        let query = query_words("tenant key rotation");
        let pairs = Pairs::new(&query, |_| Ok(1.)).unwrap();
        let close = pairs.score(
            "Rotation of every tenant key is automatic.",
            &mut Known::new(),
        );
        let scattered = pairs.score(
            &format!(
                "tenant {} key {} rotation",
                "filler ".repeat(20),
                "filler ".repeat(20)
            ),
            &mut Known::new(),
        );
        assert_eq!(close, 1.);
        assert_eq!(scattered, 0.);
        // Hangul pairs compare words, not their syllable tokens.
        let pairs = Pairs::new(&query_words("배포 확인"), |_| Ok(1.)).unwrap();
        assert_eq!(pairs.score("서버배포를 확인합니다", &mut Known::new()), 1.);
        // One word has no neighbour to compare.
        let single = Pairs::new(&query_words("rotation"), |_| Ok(1.)).unwrap();
        assert!(single.weights.is_empty());
    }
}
