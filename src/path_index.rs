//! Optional path pages for fast substring lookups. Prefix searches keep using
//! the existing covering B-tree. No process, socket or separate file is needed.
use super::*;
use memchr::{memchr, memmem::Finder, memrchr};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeSet;

const PAGE: usize = 32 * 1024;
const MIN_PATHS: i64 = 1024;
const MAX_EDITS: usize = 1024;
const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS path_chunks_v1(
    bundle INTEGER NOT NULL REFERENCES bundles_v2(id) ON DELETE CASCADE,
    tail TEXT NOT NULL, stamp BLOB NOT NULL, data BLOB NOT NULL,
    PRIMARY KEY(bundle,tail)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS path_ready_v1(
    bundle INTEGER PRIMARY KEY REFERENCES bundles_v2(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL,pages INTEGER NOT NULL,bytes INTEGER NOT NULL);
CREATE TRIGGER IF NOT EXISTS invalidate_path_insert AFTER INSERT ON path_chunks_v1
    BEGIN DELETE FROM path_ready_v1 WHERE bundle=NEW.bundle; END;
CREATE TRIGGER IF NOT EXISTS invalidate_path_delete AFTER DELETE ON path_chunks_v1
    BEGIN DELETE FROM path_ready_v1 WHERE bundle=OLD.bundle; END;
CREATE TRIGGER IF NOT EXISTS invalidate_path_update AFTER UPDATE ON path_chunks_v1
    BEGIN DELETE FROM path_ready_v1 WHERE bundle=OLD.bundle OR bundle=NEW.bundle; END;";

#[derive(Clone, Copy, Default)]
pub(crate) struct Stats {
    pub pages: i64,
    pub bytes: i64,
}

fn current(db: &Connection, bundle: i64, revision: i64) -> Result<Option<Stats>> {
    if !db.prepare_cached("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='path_ready_v1' AND type='table')")?
        .query_row([],|r|r.get::<_,bool>(0))? {return Ok(None)}
    Ok(db
        .prepare_cached("SELECT pages,bytes FROM path_ready_v1 WHERE bundle=? AND revision=?")?
        .query_row(params![bundle, revision], |r| {
            Ok(Stats {
                pages: r.get(0)?,
                bytes: r.get(1)?,
            })
        })
        .optional()?)
}

fn stamp(bundle: i64, tail: &str, data: &[u8]) -> blake3::Hash {
    blake3::Hasher::new()
        .update(&bundle.to_le_bytes())
        .update(tail.as_bytes())
        .update(&[0])
        .update(data)
        .finalize()
}

// Read keys directly from the covering index, in binary path order. Keep a
// page's last path as its high key. NUL is impossible in a file name.
fn write_range(db: &Connection, bundle: i64, after: &str, through: Option<&str>) -> Result<()> {
    let mut keys = db.prepare_cached(
        "SELECT path FROM docs_v2 INDEXED BY docs_path_lengths
       WHERE bundle=?1 AND meta IS NOT NULL AND path>?2 AND path<=coalesce(?3,x'') ORDER BY path",
    )?;
    let mut insert =
        db.prepare_cached("INSERT INTO path_chunks_v1(bundle,tail,stamp,data) VALUES(?,?,?,?)")?;
    let mut rows = keys.query(params![bundle, after, through])?;
    let mut put = |data: &[u8]| -> Result<()> {
        let keys = data.strip_suffix(&[0]).context("missing path terminator")?;
        let tail = std::str::from_utf8(&keys[memrchr(0, keys).map_or(0, |i| i + 1)..])?;
        insert.execute(params![
            bundle,
            tail,
            stamp(bundle, tail, data).as_bytes(),
            data
        ])?;
        Ok(())
    };
    let mut page = Vec::with_capacity(PAGE);
    while let Some(r) = rows.next()? {
        let key = r.get_ref(0)?.as_str()?.as_bytes();
        if !page.is_empty() && page.len() + key.len() + 1 > PAGE {
            put(&page)?;
            page.clear();
        }
        page.extend_from_slice(key);
        page.push(0);
    }
    if !page.is_empty() {
        put(&page)?;
    }
    Ok(())
}

fn publish(db: &Connection, bundle: i64, revision: i64) -> Result<Stats> {
    let stats = db.query_row(
        "SELECT count(*),coalesce(sum(length(data)),0) FROM path_chunks_v1 WHERE bundle=?",
        [bundle],
        |r| {
            Ok(Stats {
                pages: r.get(0)?,
                bytes: r.get(1)?,
            })
        },
    )?;
    db.execute(
        "INSERT OR REPLACE INTO path_ready_v1 VALUES(?,?,?,?)",
        params![bundle, revision, stats.pages, stats.bytes],
    )?;
    Ok(stats)
}

fn large(db: &Connection, bundle: i64, revision: i64) -> Result<bool> {
    Ok(db.query_row(
        "SELECT length(packed)>=? FROM lengths_v1 WHERE bundle=? AND revision=?",
        params![12 * MIN_PATHS, bundle, revision],
        |r| r.get(0),
    )?)
}

fn rebuild(db: &Connection, bundle: i64, revision: i64) -> Result<Stats> {
    db.execute("DELETE FROM path_chunks_v1 WHERE bundle=?", [bundle])?;
    if large(db, bundle, revision)? {
        write_range(db, bundle, "", None)?;
    }
    publish(db, bundle, revision)
}

pub(crate) fn prepare(db: &mut Connection, bundle: i64) -> Result<(i64, Stats)> {
    db.execute_batch(SCHEMA)?;
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let rev = tx.query_row(
        "SELECT revision FROM bundles_v2 WHERE id=?",
        [bundle],
        |r| r.get(0),
    )?;
    let stats = match current(&tx, bundle, rev)? {
        Some(s) => s,
        None => rebuild(&tx, bundle, rev)?,
    };
    tx.commit()?;
    Ok((rev, stats))
}

// Gather affected page boundaries before changing any document. A content
// edit with unchanged visibility only advances the marker. Rebuilding a
// page from SQLite avoids keeping a second mutable directory in memory.
pub(crate) struct Changes {
    stats: Stats,
    rebuild: bool,
    tails: BTreeSet<String>,
}
impl Changes {
    pub(crate) fn begin<'a>(
        db: &Connection,
        bundle: i64,
        revision: i64,
        edits: usize,
        paths: impl Iterator<Item = (&'a str, bool)>,
    ) -> Result<Option<Self>> {
        if edits == 0 {
            return Ok(None);
        }
        let Some(stats) = current(db, bundle, revision)? else {
            return Ok(None);
        };
        let mut result = Self {
            stats,
            rebuild: edits > MAX_EDITS,
            tails: BTreeSet::new(),
        };
        if !result.rebuild && stats.pages > 0 {
            let mut previous=db.prepare_cached("SELECT EXISTS(SELECT 1 FROM docs_v2 WHERE bundle=? AND path=? AND meta IS NOT NULL)")?;
            let mut tail = db.prepare_cached(
                "SELECT coalesce(
               (SELECT tail FROM path_chunks_v1 WHERE bundle=?1 AND tail>=?2 ORDER BY tail LIMIT 1),
               (SELECT max(tail) FROM path_chunks_v1 WHERE bundle=?1))",
            )?;
            for (key, visible) in paths {
                if previous.query_row(params![bundle, key], |r| r.get::<_, bool>(0))? != visible {
                    result
                        .tails
                        .insert(tail.query_row(params![bundle, key], |r| r.get(0))?);
                }
            }
        }
        Ok(Some(result))
    }

    pub(crate) fn finish(self, db: &Connection, bundle: i64, revision: i64) -> Result<()> {
        if self.rebuild || (self.stats.pages > 0) != large(db, bundle, revision)? {
            rebuild(db, bundle, revision)?;
        } else if self.tails.is_empty() {
            db.execute(
                "UPDATE path_ready_v1 SET revision=? WHERE bundle=?",
                params![revision, bundle],
            )?;
        } else {
            let last: String = db.query_row(
                "SELECT max(tail) FROM path_chunks_v1 WHERE bundle=?",
                [bundle],
                |r| r.get(0),
            )?;
            let mut low = db.prepare_cached(
                "SELECT coalesce(max(tail),'') FROM path_chunks_v1 WHERE bundle=? AND tail<?",
            )?;
            for tail in self.tails {
                let after: String = low.query_row(params![bundle, tail], |r| r.get(0))?;
                db.execute(
                    "DELETE FROM path_chunks_v1 WHERE bundle=? AND tail=?",
                    params![bundle, tail],
                )?;
                write_range(db, bundle, &after, (tail != last).then_some(tail.as_str()))?;
            }
            publish(db, bundle, revision)?;
        }
        Ok(())
    }
}

// A literal needle cannot cross the NUL separator. Find the bytes first,
// then recover just the enclosing path. Advance past it to avoid duplicates.
// Under a folder, a match in the parent itself is never sufficient.
fn visit(
    data: &[u8],
    finder: &Finder<'_>,
    folder: &[u8],
    emit: &mut impl FnMut(&str) -> bool,
) -> Result<bool> {
    let mut rest = data;
    while let Some(at) = finder.find(rest) {
        let start = memrchr(0, &rest[..at]).map_or(0, |i| i + 1);
        let end = at + memchr(0, &rest[at..]).context("missing path terminator")?;
        let path = &rest[start..end];
        if let Some(relative) = path.strip_prefix(folder)
            && (at - start >= folder.len() || finder.find(relative).is_some())
            && !emit(std::str::from_utf8(path)?)
        {
            return Ok(false);
        }
        rest = &rest[end + 1..];
    }
    Ok(true)
}

// Always called in the same read transaction as scope and cache validation.
// A miss, invalidated page or interrupted migration discards the entire
// attempted projection. The caller retries using the normal covering index.
pub(crate) fn scan(
    db: &Connection,
    bundle: i64,
    folder: &str,
    high: Option<&str>,
    needle: &str,
    mut emit: impl FnMut(&str) -> bool,
) -> Result<bool> {
    ensure!(
        !needle.is_empty() && !needle.contains('\0'),
        "invalid path fragment"
    );
    let revision = db
        .prepare_cached("SELECT revision FROM bundles_v2 WHERE id=?")?
        .query_row([bundle], |r| r.get(0))?;
    let Some(stats) = current(db, bundle, revision)? else {
        return Ok(false);
    };
    if stats.pages <= 0 || stats.bytes <= 0 {
        return Ok(false);
    }
    let finder = Finder::new(needle);
    let mut select = db.prepare_cached(
        "SELECT tail,stamp,data FROM path_chunks_v1 WHERE bundle=? AND tail>=? ORDER BY tail",
    )?;
    let mut rows = select.query(params![bundle, folder])?;
    let (mut seen, mut size) = (0, 0);
    while let Some(row) = rows.next()? {
        let tail = row.get_ref(0)?.as_str()?;
        let bytes = row.get_ref(2)?.as_blob()?;
        ensure!(
            row.get_ref(1)?.as_blob()? == stamp(bundle, tail, bytes).as_bytes(),
            "invalid path page"
        );
        seen += 1;
        size += bytes.len() as i64;
        if !visit(bytes, &finder, folder.as_bytes(), &mut emit)?
            || high.is_some_and(|end| tail >= end)
        {
            return Ok(true);
        }
    }
    Ok(!folder.is_empty() || (seen, size) == (stats.pages, stats.bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_matches_agree_with_relative_substring_search() {
        let paths = [
            "a/abc.md",
            "aa/b.md",
            "aa/aa/aa.md",
            "aa/톱%.md",
            "abc/포럼.md",
            "배포/일지.md",
            "배포/배포배포.md",
        ];
        let all = paths.join("\0") + "\0";
        for folder in ["", "a/", "aa/", "aa/aa/", "배포/", "x/"] {
            for q in [
                "a", "aa/", "aa", "배포", "배포/", "포", "%", "톱", "abc", "md", "mdabc", "aa/a",
            ] {
                let expected = paths
                    .iter()
                    .filter(|p| p.strip_prefix(folder).is_some_and(|x| x.contains(q)))
                    .copied()
                    .collect::<Vec<_>>();
                let mut got = vec![];
                assert!(
                    visit(
                        all.as_bytes(),
                        &Finder::new(q),
                        folder.as_bytes(),
                        &mut |s| {
                            got.push(s.to_owned());
                            true
                        }
                    )
                    .unwrap()
                );
                assert_eq!(got, expected, "{folder:?} {q:?}");
            }
        }
    }
}
