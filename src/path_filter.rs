//! Lossless page rejection for UTF-8 path substrings. Collisions can only
//! cause extra reads. A damaged, missing or stale filter admits the page.
use super::*;

const SHORT: usize = 512;
const LONG: usize = 2048;
const BYTES: usize = SHORT + LONG;
const SAMPLES: usize = 12;
const STORED: usize = 32 + BYTES + 4;
pub(super) const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS path_masks_v1(
        bundle INTEGER NOT NULL, tail TEXT NOT NULL, bits BLOB NOT NULL,
        PRIMARY KEY(bundle,tail),
        FOREIGN KEY(bundle,tail) REFERENCES path_chunks_v1(bundle,tail) ON DELETE CASCADE);";

#[inline]
fn bit<const WIDTH: usize>(g: &[u8]) -> usize {
    let mut key = 0u64;
    for &b in &g[..WIDTH] {
        key = (key << 8) | u64::from(b);
    }
    let h = key.wrapping_mul(0x9e3779b97f4a7c15);
    if WIDTH == 3 {
        (h >> 52) as usize
    } else {
        SHORT * 8 + (h >> 50) as usize
    }
}

fn checksum(tag: &[u8], bits: &[u8]) -> blake3::Hash {
    blake3::Hasher::new().update(tag).update(bits).finalize()
}
fn build(tag: &[u8], data: &[u8]) -> [u8; STORED] {
    let mut stored = [0u8; STORED];
    let (stamp, bits) = stored.split_at_mut(32);
    // Computing windows across separators may add false positives but
    // cannot exclude a real path. No per-path heap allocations.
    for g in data.windows(3) {
        let i = bit::<3>(g);
        bits[i / 8] |= 1 << (i % 8);
    }
    for g in data.windows(5) {
        let i = bit::<5>(g);
        bits[i / 8] |= 1 << (i % 8);
    }
    let entries = memchr::memchr_iter(0, data).count() as u32;
    bits[BYTES..].copy_from_slice(&entries.to_le_bytes());
    stamp.copy_from_slice(checksum(tag, bits).as_bytes());
    stored
}
pub(super) const SIZE: usize = BYTES;

// A session stores only the payload of a validated mask. A failed check
// means the page stays eligible and any count falls back to SQLite.
pub(super) struct Verified {
    data: Box<[u8]>,
    pub count: i64,
}
impl Verified {
    pub fn read(tag: &[u8], stored: &[u8]) -> Option<Self> {
        let count = cardinality(tag, stored)?;
        Some(Self {
            data: stored[32..32 + BYTES].into(),
            count,
        })
    }
}
pub(super) fn cardinality(tag: &[u8], stored: &[u8]) -> Option<i64> {
    if stored.len() != STORED || tag.len() != 32 {
        return None;
    }
    let (stamp, body) = stored.split_at(32);
    if stamp != checksum(tag, body).as_bytes() {
        return None;
    }
    Some(i64::from(u32::from_le_bytes(
        body[BYTES..].try_into().ok()?,
    )))
}

pub(super) fn write(
    db: &Connection,
    bundle: i64,
    tail: &str,
    tag: &[u8],
    data: &[u8],
) -> Result<()> {
    db.prepare_cached("INSERT OR REPLACE INTO path_masks_v1(bundle,tail,bits) VALUES(?,?,?)")?
        .execute(params![bundle, tail, &build(tag, data)[..]])?;
    Ok(())
}

// Older binaries can leave warm path pages with no mask. Fill just those
// pages on explicit preparation. Loading an old catalog stays read-only.
pub(super) fn backfill(db: &Connection, bundle: i64) -> Result<()> {
    let mut read = db.prepare(
        "SELECT tail,stamp,data FROM path_chunks_v1 p WHERE bundle=? AND NOT EXISTS(
         SELECT 1 FROM path_masks_v1 m WHERE m.bundle=p.bundle AND m.tail=p.tail AND length(m.bits)=?2)",
    )?;
    let mut rows = read.query(params![bundle, STORED as i64])?;
    while let Some(row) = rows.next()? {
        let tail = row.get_ref(0)?.as_str()?;
        let tag = row.get_ref(1)?.as_blob()?;
        let bytes = row.get_ref(2)?.as_blob()?;
        if tag == stamp(bundle, tail, bytes).as_bytes() {
            write(db, bundle, tail, tag, bytes)?;
        }
    }
    Ok(())
}

pub(super) struct Probe {
    bits: [usize; SAMPLES],
    len: usize,
}
impl Probe {
    pub(super) fn new(q: &[u8]) -> Self {
        let mut bits = [0; SAMPLES];
        let width = if q.len() >= 5 { 5 } else { 3 };
        let n = q.len().saturating_sub(width - 1);
        let len = n.min(SAMPLES);
        // Include both ends of long filenames. Sampling affects efficiency only.
        for (i, slot) in bits.iter_mut().enumerate().take(len) {
            let start = if n <= SAMPLES {
                i
            } else {
                i * (n - 1) / (SAMPLES - 1)
            };
            *slot = if width == 5 {
                bit::<5>(&q[start..])
            } else {
                bit::<3>(&q[start..])
            };
        }
        Self { bits, len }
    }
    pub(super) fn excludes(&self, tag: &[u8], stored: &[u8]) -> bool {
        if self.len == 0 || stored.len() != STORED {
            return false;
        }
        let (stamp, bits) = stored.split_at(32);
        self.missing(bits) && stamp == checksum(tag, bits).as_bytes()
    }
    fn missing(&self, bits: &[u8]) -> bool {
        self.bits[..self.len]
            .iter()
            .any(|&i| bits[i / 8] & (1 << (i % 8)) == 0)
    }
    pub(super) fn rejects(&self, mask: &Verified) -> bool {
        self.missing(&mask.data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_substring_can_be_pruned_and_corruption_cannot_hide_a_match() {
        let tag = [1; 32];
        let path = "절차/ops/0%/가장_긴_문서명_v1-admin-deploy-2026_12_30.md".as_bytes();
        let mask = build(&tag, path);
        for i in 0..path.len() {
            for j in i + 1..=path.len() {
                assert!(!Probe::new(&path[i..j]).excludes(&tag, &mask));
            }
        }
        let impossible = Probe::new(b"missing-script");
        assert!(impossible.excludes(&tag, &mask));
        assert!(!impossible.excludes(&[2; 32], &mask));
        assert!(!impossible.excludes(&tag, &mask[..mask.len() - 1]));
        let mut broken = mask;
        broken[32..].fill(0);
        assert!(!Probe::new(path).excludes(&tag, &broken));
    }
}
