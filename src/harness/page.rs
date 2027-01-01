//! Source-relative locations and bounded pieces of the original UTF-8 text.
use super::*;
use std::str::FromStr;

#[derive(Debug, Clone, Copy)]
pub(super) struct Lines {
    first: usize,
    last: usize,
}
impl FromStr for Lines {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        let (a, b) = s.split_once('-').unwrap_or((s, s));
        let parse = |v: &str| {
            v.parse::<usize>()
                .ok()
                .filter(|_| v.bytes().all(|c| c.is_ascii_digit()))
        };
        // "18-" reads on from line 18 until the budget or the page ends.
        let last = if b.is_empty() {
            Some(usize::MAX)
        } else {
            parse(b)
        };
        match (parse(a), last) {
            (Some(first), Some(last)) if first > 0 && last >= first => Ok(Self { first, last }),
            _ => Err("expected a one-based source line or a range such as 18-22 or 18-".into()),
        }
    }
}

fn breaks(s: &str) -> usize {
    memchr::memchr_iter(b'\n', s.as_bytes()).count()
}
pub(super) fn first_line(raw: &str, body: &str) -> usize {
    1 + breaks(&raw[..raw.len() - body.len()])
}
impl Lines {
    // Convert source lines to one byte range of the live *body*. The caller
    // can report the containing heading, but no header can be read this way.
    pub(super) fn range(mut self, body: &str, first_line: usize) -> Result<std::ops::Range<usize>> {
        // "1-" means from the top. Start after the header, which stays private.
        if self.last == usize::MAX {
            self.first = self.first.max(first_line);
        }
        ensure!(
            self.first >= first_line,
            "requested line is outside the Markdown body"
        );
        let mut rows = body.split_inclusive('\n');
        let mut begin = 0;
        for row in rows.by_ref().take(self.first - first_line) {
            begin += row.len();
        }
        if self.last == usize::MAX {
            ensure!(begin < body.len(), "source line out of range");
            return Ok(begin..body.len());
        }
        let mut end = begin;
        for _ in self.first..=self.last {
            end += rows.next().context("source line out of range")?.len();
        }
        Ok(begin..end)
    }
}
#[derive(Debug)]
pub(super) struct Changed;
impl std::fmt::Display for Changed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("document revision changed, read the outline again")
    }
}
impl std::error::Error for Changed {}
pub(super) fn revision(r: &Request, raw: &str) -> Result<Option<String>> {
    if !r.cite && r.if_revision.is_none() {
        return Ok(None);
    }
    let current = lifecycle::digest(raw.as_bytes());
    ensure!(
        r.if_revision.as_ref().is_none_or(|id| *id == current),
        Changed
    );
    Ok(Some(current))
}
pub(super) fn at(body: &str, start: usize, base: usize) -> usize {
    base + breaks(&body[..start])
}
fn digits(n: usize) -> usize {
    n.max(1).ilog10() as usize + 1
}
fn escaped(c: char) -> usize {
    match c {
        '"' | '\\' | '\u{8}' | '\t' | '\n' | '\u{c}' | '\r' => 2,
        '\0'..='\u{1f}' => 6,
        _ => c.len_utf8(),
    }
}

// Find the longest complete Unicode prefix under a byte cap, without allocating
// trial strings. Test a final response separately: dropping "next" can allow
// several extra characters even if an earlier non-final prefix would not fit.
fn bytes(
    out: &mut Value,
    rest: &str,
    offset: usize,
    first: Option<usize>,
    budget: usize,
) -> Result<()> {
    out["text"] = json!("");
    if let Some(n) = first {
        out["lines"] = json!([n, n]);
    }
    let mut size = serde_json::to_vec(&out)?.len() + 1;
    let mut fit = None;
    let mut line = first.unwrap_or(1);
    let mut newline = false;
    for (i, (pos, c)) in rest.char_indices().enumerate() {
        if first.is_some() && newline {
            size += digits(line + 1) - digits(line);
            line += 1;
        }
        newline = c == '\n';
        size += escaped(c);
        if size > budget {
            break;
        }
        let end = pos + c.len_utf8();
        let next = offset + i + 1;
        if end == rest.len() || size + ",\"next\":".len() + digits(next) <= budget {
            fit = Some((end, next, line));
        }
    }
    let (end, next, last) = fit.context("budget too small for section envelope")?;
    out["text"] = json!(&rest[..end]);
    if first.is_some() {
        out["lines"][1] = json!(last);
    }
    if end < rest.len() {
        out["next"] = json!(next);
    }
    Ok(())
}

pub(super) fn fill(
    r: &Request,
    body: &str,
    out: &mut Value,
    tokenized: bool,
    mut fits: impl FnMut(&Value) -> Result<bool>,
) -> Result<()> {
    out["id"] = json!(r.query.trim());
    out["section"] = json!(r.section);
    let start = body
        .char_indices()
        .nth(r.offset)
        .context("section offset out of range")?
        .0;
    let first = r.origin.map(|line| at(body, start, line));
    let rest = &body[start..];
    if !tokenized {
        bytes(out, rest, r.offset, first, r.budget as usize)?;
        ensure!(fits(out)?, "section envelope exceeds byte budget");
        return Ok(());
    }
    // Token counts need not be monotonic in the prefix length. Check the
    // exact rendered response including source coordinates and continuation.
    let mut n = rest.chars().take(r.budget as usize * 8).count();
    loop {
        let end = rest.char_indices().nth(n).map_or(rest.len(), |v| v.0);
        let chunk = &rest[..end];
        out["text"] = json!(chunk);
        if let Some(base) = first {
            let last = base + breaks(chunk.strip_suffix('\n').unwrap_or(chunk));
            out["lines"] = json!([base, last]);
        }
        if end < rest.len() {
            out["next"] = json!(r.offset + n);
        }
        if fits(out)? {
            return Ok(());
        }
        ensure!(n > 1, "budget too small for section envelope");
        n = n * 3 / 4;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_envelope_accounts_for_cursor_digits_escapes_and_unicode() {
        let input = "ab\0\n\"\t\r\\\u{1b}\u{8}\u{c} 한🙂\n\n다음\n".repeat(2);
        let skeleton = json!({"kind":"read","section":123,"id":"project:한.md"});
        for base in [None, Some(9), Some(99)] {
            let pages: Vec<_> = input
                .char_indices()
                .enumerate()
                .map(|(i, (pos, c))| {
                    let prefix = &input[..pos + c.len_utf8()];
                    let mut v = skeleton.clone();
                    v["text"] = json!(prefix);
                    if prefix.len() < input.len() {
                        v["next"] = json!(98 + i + 1);
                    }
                    if let Some(first) = base {
                        v["lines"] = json!([
                            first,
                            first + breaks(prefix.strip_suffix('\n').unwrap_or(prefix))
                        ]);
                    }
                    (serde_json::to_vec(&v).unwrap().len() + 1, v)
                })
                .collect();
            for cap in 32..300 {
                let mut v = skeleton.clone();
                let res = bytes(&mut v, &input, 98, base, cap);
                match pages.iter().rfind(|(size, _)| *size <= cap) {
                    None => assert!(res.is_err()),
                    Some((_, expected)) => {
                        res.unwrap();
                        assert_eq!(&v, expected, "budget {cap}")
                    }
                }
            }
        }
    }
}
