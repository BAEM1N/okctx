//! Resolve literal path fragments directly in the existing SQLite catalog.
use super::*;
use rusqlite::{Connection, params};

// Compute a binary upper bound without LIKE, wildcards or a case-folding collation.
// UTF-8 binary order agrees with Unicode scalar order for valid paths.
fn upper(prefix: &str) -> Option<String> {
    for (at, c) in prefix.char_indices().rev() {
        let n = c as u32 + 1;
        if let Some(next) = char::from_u32(if n == 0xd800 { 0xe000 } else { n }) {
            let mut key = prefix[..at].to_owned();
            key.push(next);
            return Some(key);
        }
    }
    None
}

struct Filter<'a> {
    low: String,
    high: Option<String>,
    contains: Option<&'a str>,
}

impl<'a> Filter<'a> {
    fn new(folder: &str, q: &'a str, prefix: bool) -> Self {
        let low = if prefix {
            format!("{folder}{q}")
        } else {
            folder.to_owned()
        };
        Self {
            high: upper(&low),
            low,
            contains: (!prefix).then_some(q),
        }
    }
    fn packed(
        &self,
        r: &Request,
        db: &Connection,
        keys: &[(&str, i64)],
    ) -> Result<Option<Vec<Value>>> {
        let Some(needle) = self.contains else {
            return Ok(None);
        };
        let max = r.limit.unwrap_or(5) as usize + 1;
        let mut skip = r.offset;
        let mut report = path_index::Scan::default();
        let mut out = Vec::new();
        for &(scope, bundle) in keys {
            let Some(scan) = path_index::scan(
                db,
                bundle,
                &self.low,
                self.high.as_deref(),
                needle,
                r.count,
                |path| {
                    if skip > 0 {
                        skip -= 1;
                    } else {
                        out.push(json!([format!("{scope}:{path}")]));
                    }
                    out.len() < max
                },
            )?
            else {
                return Ok(None);
            };
            report.matches = report
                .matches
                .checked_add(scan.matches)
                .context("catalog too large")?;
            report.skipped += scan.skipped;
            report.reused += scan.reused;
            report.loaded += scan.loaded;
            if out.len() >= max {
                break;
            }
        }
        if r.explain {
            eprintln!(
                "sqlite paths: packed pages loaded={} skipped={} reused={}",
                report.loaded, report.skipped, report.reused
            );
        }
        if r.count {
            out.push(json!([report.matches]));
        }
        Ok(Some(out))
    }
    fn page(&self, r: &Request, db: &Connection, keys: &[(&str, i64)]) -> Result<Vec<Value>> {
        ensure!(i64::try_from(r.offset).is_ok(), "offset too large");
        if let Ok(Some(page)) = self.packed(r, db, keys) {
            return Ok(page);
        }
        // The index covers path, bundle and the live-document predicate.
        // The count query requests no path rows. The other query stops after
        // one extra ID, even when a folder has millions of matches.
        const COND:&str=" FROM docs_v2 INDEXED BY docs_path_lengths
         WHERE bundle=?1 AND meta IS NOT NULL AND path>=?2 AND path<coalesce(?3,x'')
         AND (?4 IS NULL OR instr(CASE WHEN ?2='' THEN path ELSE substr(path,length(?2)+1) END,?4)>0)";
        let count = |id: i64| -> Result<i64> {
            Ok(db
                .prepare_cached(&format!("SELECT count(*){COND}"))?
                .query_row(params![id, self.low, self.high, self.contains], |row| {
                    row.get(0)
                })?)
        };
        if r.count {
            let mut total = 0i64;
            for &(_, id) in keys {
                total = total.checked_add(count(id)?).context("catalog too large")?;
            }
            return Ok(vec![json!([total])]);
        }
        let max = r.limit.unwrap_or(5) as usize + 1;
        let mut skip = i64::try_from(r.offset).context("offset too large")?;
        let mut out = Vec::with_capacity(max);
        let mut take = db.prepare_cached(&format!(
            "SELECT path{COND} ORDER BY path LIMIT ?5 OFFSET ?6"
        ))?;
        for (i, &(name, id)) in keys.iter().enumerate() {
            let start = out.len();
            let mut rows = take.query(params![
                id,
                self.low,
                self.high,
                self.contains,
                (max - start) as i64,
                skip
            ])?;
            while let Some(row) = rows.next()? {
                let path = row.get_ref(0)?.as_str()?;
                out.push(json!([format!("{name}:{path}")]));
            }
            if out.len() == max {
                break;
            }
            skip = if skip > 0 && out.len() == start && i + 1 < keys.len() {
                skip.saturating_sub(count(id)?).max(0)
            } else {
                0
            };
        }
        Ok(out)
    }
}

pub(super) fn find(r: &Request, selection: postings::Selection<'_>) -> Result<Value> {
    let filter = Filter::new(selection.folder(), r.query.trim(), r.via == Via::Prefix);
    let roots = selection
        .bundles()?
        .into_iter()
        .map(|(i, p)| (postings::PREFIXES[i], p))
        .collect::<Vec<_>>();
    let rows = tree::snapshot(
        &roots,
        selection.cache,
        selection.format,
        r.refresh,
        |db, keys| filter.page(r, db, keys),
    )?;
    if r.explain {
        eprintln!(
            "sqlite paths: filter={} projection={}",
            if r.via == Via::Prefix {
                "prefix"
            } else {
                "contains"
            },
            if r.count { "count" } else { "id" }
        );
    }
    if r.count {
        return packet(r, "count", rows, None);
    }
    let mut page = r.clone();
    page.limit.get_or_insert(5);
    let end = r.offset.saturating_add(rows.len());
    Ok(pack_rows(&page, "path", rows, None, Some(end))?.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prefix_bounds_cover_non_ascii_and_unicode_gaps() {
        for (s, t) in [
            ("배포", "배폭"),
            ("a/", "a0"),
            ("x\u{d7ff}", "x\u{e000}"),
            ("a\u{10ffff}", "b"),
        ] {
            assert_eq!(upper(s).as_deref(), Some(t));
        }
        assert_eq!(upper(""), None);
        assert_eq!(upper("\u{10ffff}"), None);
    }
}
