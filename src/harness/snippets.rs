//! Optional source quotes for the first few ranked documents. Keep the
//! original rank and a reversible line/character address, never a paraphrase.
use super::*;
use std::io::Read;

const FILE_BYTES: u64 = 1024 * 1024;
const PAGE: usize = 3;
const QUOTE: usize = 192;
const PASSAGE: usize = 300;
struct Needle {
    phrase: String,
    words: Vec<String>,
}

impl Needle {
    fn new(text: &str) -> Self {
        let phrase = text
            .trim()
            .chars()
            .take(512)
            .collect::<String>()
            .to_lowercase();
        let mut words = Vec::new();
        for token in rank::tokens(&phrase) {
            if words.len() == 16 {
                break;
            }
            if !words.contains(&token) {
                words.push(token);
            }
        }
        Self { phrase, words }
    }

    // Look at one original line at a time. Prefer exact phrases, then
    // distinct term coverage and prose. Resolve remaining ties by line order.
    fn find<'a>(&self, body: &'a str) -> Option<(usize, &'a str, usize)> {
        let mut best = None;
        let mut quality = (false, 0usize, false);
        for (n, line) in body.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let lower = line.to_lowercase();
            let exact = lower.find(&self.phrase);
            let mut first = None;
            let mut matched = 0;
            for word in &self.words {
                if let Some(at) = lower.find(word) {
                    first = Some(first.map_or(at, |i: usize| i.min(at)));
                    matched += 1;
                }
            }
            let Some(at) = exact.or(first) else {
                continue;
            };
            let score = (
                exact.is_some(),
                matched,
                !line.trim_start().starts_with('#'),
            );
            if score > quality {
                quality = score;
                best = Some((n, line, at));
                if score == (true, self.words.len(), true) {
                    break;
                }
            }
        }
        let (n, line, lower_at) = best?;
        // Unicode case folding can change byte lengths before the match.
        let mut pos = 0;
        let mut anchor = 0;
        for (i, ch) in line.char_indices() {
            anchor = i;
            pos += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
            if pos > lower_at {
                break;
            }
        }
        Some((n, line, anchor))
    }
}

fn clip(line: &str, anchor: usize, max: usize) -> (usize, &str) {
    if line.len() <= max {
        return (0, line);
    }
    let mut start = anchor
        .saturating_sub((max / 4).min(36))
        .min(line.len() - max);
    while !line.is_char_boundary(start) {
        start += 1;
    }
    let mut end = (start + max).min(line.len());
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    (line[..start].chars().count(), &line[start..end])
}

fn row(
    r: &Request,
    id: &str,
    raw: Option<&str>,
    needle: &Needle,
    passages: Option<&body::Passages>,
) -> Result<Value> {
    let mut out = json!([id, null, null, null]);
    if r.cite {
        out.as_array_mut().unwrap().push(Value::Null);
    }
    let Some(raw) = raw else {
        return Ok(out);
    };
    let Some((_, body)) = r.format().parse(raw, id.split_once(':').unwrap().1)? else {
        return Ok(out);
    };
    if r.cite {
        out[4] = json!(lifecycle::digest(raw.as_bytes()));
    }
    if let Some(passages) = passages {
        if let Some(range) = passages.find(body, PASSAGE) {
            let line = body[..range.start].rfind('\n').map_or(0, |i| i + 1);
            out[1] = json!(page::at(body, range.start, page::first_line(raw, body)));
            out[2] = json!(body[line..range.start].chars().count());
            out[3] = json!(&body[range]);
        }
    } else if let Some((n, line, anchor)) = needle.find(body) {
        let (offset, text) = clip(line, anchor, QUOTE);
        out[1] = json!(page::first_line(raw, body) + n);
        out[2] = json!(offset);
        out[3] = json!(text);
    }
    Ok(out)
}

// An agent that searches again meets many of the same passages. Keep their
// place in the ranking, but do not send the same text twice on a connection.
#[derive(Default)]
pub(super) struct Shown(std::collections::HashSet<[u8; 32]>);
impl Shown {
    pub(super) fn shorten(&mut self, packet: &mut Value) {
        if packet["kind"] != "snippets" {
            return;
        }
        for row in packet["rows"].as_array_mut().into_iter().flatten() {
            let Some(row) = row.as_array_mut().filter(|r| r[3].is_string()) else {
                continue;
            };
            // Includes the revision with cite, so an edited page is new again.
            let text = Value::Array(row.clone()).to_string();
            if !self.0.insert(*blake3::hash(text.as_bytes()).as_bytes()) {
                row.truncate(2);
            }
        }
    }
}

// Called only when a single quote will not fit. Recenter on the visible
// match and preserve its absolute character offset in the original line.
pub(super) fn shrink(item: &mut Value, query: &str) -> bool {
    let Some(s) = item[3].as_str() else {
        return false;
    };
    let max = s.len() * 2 / 3;
    let Some((n, line, anchor)) = Needle::new(query).find(s).filter(|_| max >= 16) else {
        item[3] = Value::Null;
        return true;
    };
    let (offset, text) = clip(line, anchor, max);
    let quoted = json!(text);
    // A passage can span lines. Only its first one starts mid-line.
    let before = item[2].as_u64().filter(|_| n == 0).unwrap_or(0);
    item[1] = json!(item[1].as_u64().unwrap_or(0) + n as u64);
    item[2] = json!(before + offset as u64);
    item[3] = quoted;
    true
}

pub(super) fn show(
    r: &Request,
    found: &[Hit],
    local: &Path,
    global: &Path,
    passages: Option<&[&body::Passages]>,
) -> Result<Value> {
    // Body ranking already opened these files, so a full page is cheap.
    let page = if passages.is_some() {
        found.len()
    } else {
        PAGE
    };
    let needle = Needle::new(&r.query);
    let mut rows = Vec::new();
    for (n, hit) in found.iter().enumerate().skip(r.offset).take(page) {
        let path = document_as(local, global, &hit.id, r.format())?;
        let mut bytes = Vec::new();
        let file = fs::File::open(path)?;
        if file.metadata()?.len() <= FILE_BYTES {
            file.take(FILE_BYTES + 1).read_to_end(&mut bytes)?;
        }
        let raw = if bytes.is_empty() || bytes.len() as u64 > FILE_BYTES {
            None
        } else {
            Some(std::str::from_utf8(&bytes)?)
        };
        rows.push(row(r, &hit.id, raw, &needle, passages.map(|p| p[n]))?);
        if r.tokenizer.is_none() && serde_json::to_vec(&rows)?.len() >= r.budget as usize {
            break;
        }
    }
    Ok(pack_rows(r, "snippets", rows, None, Some(found.len()))?.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clipping_keeps_the_exact_utf8_location() {
        for prefix in ["abc ", "🙂 ", "İ ", "강의자료 "] {
            let line = format!("{}NEEDLE here{}", prefix.repeat(128), prefix.repeat(16));
            let (_, _, at) = Needle::new("needle").find(&line).unwrap();
            assert_eq!(&line[at..at + 6], "NEEDLE");
            for cap in 16..=QUOTE {
                let (i, s) = clip(&line, at, cap);
                assert!(s.contains("NEEDLE") && s.len() <= cap);
                assert!(line.chars().skip(i).collect::<String>().starts_with(s));
            }
        }
    }
}
