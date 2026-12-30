//! Compact, lazy path headers for one read-only SQLite connection.
//! Bound allocations independently of the number of documents and keep at
//! most two bundles (project and user). Payload bytes have a separate limit.
use super::*;

const MAX_BYTES: usize = 512 * 1024;
const MAX_BUNDLES: usize = 2;
const HEADERS: &str = "SELECT p.tail,p.stamp,length(p.data),m.bits FROM path_chunks_v1 p
         LEFT JOIN path_masks_v1 m ON p.bundle=m.bundle AND p.tail=m.tail
         WHERE p.bundle=? AND p.tail>=? ORDER BY p.tail";

struct Header {
    tail: Box<str>,
    tag: [u8; 32],
    mask: Option<filter::Verified>,
}
struct Directory {
    bundle: i64,
    entries: Vec<Header>,
}
#[derive(Default)]
pub(crate) struct DirectoryCache {
    version: Option<i64>,
    bundles: Vec<Directory>,
}
impl DirectoryCache {
    fn attach(&mut self, db: &Connection) -> Result<()> {
        let version = db
            .prepare_cached("PRAGMA main.data_version")?
            .query_row([], |row| row.get(0))?;
        if self.version != Some(version) {
            self.bundles.clear();
            self.version = Some(version);
        }
        Ok(())
    }
    fn load(&mut self, db: &Connection, bundle: i64, stats: Stats) -> Result<Option<&[Header]>> {
        if let Some(i) = self.bundles.iter().position(|d| d.bundle == bundle) {
            return Ok(Some(&self.bundles[i].entries));
        }
        let width = std::mem::size_of::<Header>() + filter::SIZE;
        let n = usize::try_from(stats.pages)?;
        if n == 0 || n > MAX_BYTES / width {
            return Ok(None);
        }
        let mut remaining = MAX_BYTES - n * width;
        let mut entries = Vec::with_capacity(n);
        let mut bytes = 0_i64;
        let mut stmt = db.prepare_cached(HEADERS)?;
        let mut rows = stmt.query(params![bundle, ""])?;
        while let Some(row) = rows.next()? {
            let tail = row.get_ref(0)?.as_str()?;
            ensure!(entries.len() < n, "too many path headers");
            if tail.len() > remaining {
                return Ok(None);
            }
            remaining -= tail.len();
            let tag: &[u8; 32] = row
                .get_ref(1)?
                .as_blob()?
                .try_into()
                .context("invalid path tag")?;
            bytes = bytes
                .checked_add(row.get::<_, i64>(2)?)
                .context("oversized path directory")?;
            let mask = row
                .get_ref(3)?
                .as_blob()
                .ok()
                .and_then(|v| filter::Verified::read(tag, v));
            entries.push(Header {
                tail: tail.into(),
                tag: *tag,
                mask,
            });
        }
        ensure!(
            (entries.len(), bytes) == (n, stats.bytes),
            "incomplete path directory"
        );
        if self.bundles.len() == MAX_BUNDLES {
            self.bundles.remove(0);
        }
        self.bundles.push(Directory { bundle, entries });
        Ok(Some(&self.bundles.last().unwrap().entries))
    }
}

pub(crate) struct Reader<'a> {
    pub(super) db: &'a Connection,
    cache: Option<&'a mut DirectoryCache>,
}
impl<'a> Reader<'a> {
    pub(crate) fn new(db: &'a Connection, cache: Option<&'a mut DirectoryCache>) -> Self {
        Self { db, cache }
    }
    pub(super) fn headers(
        &mut self,
        bundle: i64,
        stats: Stats,
        low: &str,
        high: Option<&str>,
        mut visit: impl FnMut(&str, &[u8; 32], Mask<'_>) -> Result<bool>,
    ) -> Result<()> {
        // tree::snapshot has acquired a read snapshot. A busy or unsupported
        // pragma only disables reuse for this request.
        if let Some(cache) = self.cache.as_deref_mut()
            && cache.attach(self.db).is_ok()
            && let Some(headers) = cache.load(self.db, bundle, stats)?
        {
            let start = headers.partition_point(|entry| &*entry.tail < low);
            for h in &headers[start..] {
                if !visit(&h.tail, &h.tag, Mask::Checked(h.mask.as_ref()))?
                    || high.is_some_and(|upper| &*h.tail >= upper)
                {
                    break;
                }
            }
            return Ok(());
        }
        // Single invocations and very large bundles stream the header rows
        // without materializing a directory.
        let mut stmt = self.db.prepare_cached(HEADERS)?;
        let mut rows = stmt.query(params![bundle, low])?;
        let (mut seen, mut size) = (0, 0_i64);
        while let Some(row) = rows.next()? {
            let tail = row.get_ref(0)?.as_str()?;
            let tag: &[u8; 32] = row
                .get_ref(1)?
                .as_blob()?
                .try_into()
                .context("invalid path tag")?;
            seen += 1;
            size = size
                .checked_add(row.get::<_, i64>(2)?)
                .context("oversized path directory")?;
            let raw = row.get_ref(3)?.as_blob().ok();
            if !visit(tail, tag, Mask::Raw(tag, raw))? || high.is_some_and(|upper| tail >= upper) {
                return Ok(());
            }
        }
        ensure!(
            !low.is_empty() || (seen, size) == (stats.pages, stats.bytes),
            "incomplete path directory"
        );
        Ok(())
    }
}
pub(super) enum Mask<'a> {
    Checked(Option<&'a filter::Verified>),
    Raw(&'a [u8], Option<&'a [u8]>),
}
impl Mask<'_> {
    pub(super) fn count(&self) -> Option<i64> {
        match self {
            Self::Checked(mask) => mask.map(|m| m.count),
            Self::Raw(tag, bits) => filter::cardinality(tag, (*bits)?),
        }
    }
    pub(super) fn excludes(&self, probe: &filter::Probe) -> bool {
        match self {
            Self::Checked(mask) => mask.is_some_and(|m| probe.rejects(m)),
            Self::Raw(tag, bits) => bits.is_some_and(|b| probe.excludes(tag, b)),
        }
    }
}
