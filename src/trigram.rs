//! Transpose the existing 4096-bit document filters into hashed trigram postings.
//! A segment contains up to 512 documents. Read only the query planes, then
//! verify candidates in live Markdown. Keep small deltas in the original layout.
use super::*;
use rusqlite::{Connection, Transaction, params};

const MAX: usize = 512;
const MIN: usize = 128;

fn pack(tx: &Transaction, bundle: i64) -> Result<()> {
    let mut read = tx.prepare(
        "SELECT t.doc,g.bits FROM trigram_docs t JOIN grep_v1 g ON g.doc=t.doc
         WHERE t.bundle=? AND t.segment IS NULL LIMIT 512",
    )?;
    let mut assign = tx.prepare("UPDATE trigram_docs SET segment=?,slot=? WHERE doc=?")?;
    let mut remove = tx.prepare("DELETE FROM grep_v1 WHERE doc=?")?;
    loop {
        let mut docs = Vec::new();
        let mut planes = Vec::new();
        {
            let mut rows = read.query([bundle])?;
            while let Some(row) = rows.next()? {
                if planes.is_empty() {
                    planes.resize(MAX * BYTES, 0u8);
                }
                let bits = row.get_ref(1)?.as_blob()?;
                ensure!(bits.len() == BYTES, "invalid filter");
                let slot = docs.len();
                for (i, &byte) in bits.iter().enumerate() {
                    let mut b = byte;
                    while b != 0 {
                        let gram = i * 8 + b.trailing_zeros() as usize;
                        planes[gram * (MAX / 8) + slot / 8] |= 1 << (slot % 8);
                        b &= b - 1;
                    }
                }
                docs.push(row.get::<_, i64>(0)?);
            }
        }
        if docs.len() < MIN {
            break;
        }
        let width = docs.len().div_ceil(8);
        if width < MAX / 8 {
            for i in 1..BYTES * 8 {
                let start = i * (MAX / 8);
                planes.copy_within(start..start + width, i * width);
            }
            planes.truncate(width * BYTES * 8);
        }
        tx.execute(
            "INSERT INTO trigram_segments(bundle,width,planes) VALUES(?,?,?)",
            params![bundle, width as i64, planes],
        )?;
        let segment = tx.last_insert_rowid();
        for (slot, doc) in docs.into_iter().enumerate() {
            assign.execute(params![segment, slot as i64, doc])?;
            remove.execute([doc])?;
        }
    }
    Ok(())
}

pub(super) fn save(db: &mut Connection, bundle: i64, batch: &[(i64, [u8; BYTES])]) -> Result<()> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    {
        let mut stmt = tx.prepare(
            "INSERT OR IGNORE INTO grep_v1(doc,bits)
            SELECT doc,?2 FROM trigram_docs WHERE doc=?1 AND segment IS NULL",
        )?;
        for (doc, bits) in batch {
            stmt.execute(params![doc, &bits[..]])?;
        }
    }
    pack(&tx, bundle)?;
    tx.commit()?;
    Ok(())
}

fn enable(db: &mut Connection, bundle: i64) -> Result<()> {
    if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM trigram_roots WHERE bundle=?)",
        [bundle],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(());
    }
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if tx.execute("INSERT OR IGNORE INTO trigram_roots VALUES(?)", [bundle])? != 0 {
        tx.execute("INSERT INTO trigram_docs(doc,bundle) SELECT id,bundle FROM docs_v2 WHERE bundle=? AND meta IS NOT NULL",[bundle])?;
        pack(&tx, bundle)?;
    }
    tx.commit()?;
    Ok(())
}

pub(super) fn lookup(
    db: &mut Connection,
    bundle: i64,
    branch: &str,
    required: &[usize],
    explain: bool,
) -> Result<Vec<Candidate>> {
    enable(db, bundle)?;
    let tx = db.transaction()?;
    let mut out = Vec::new();
    let mut count = 0;
    let mut bytes = 0;
    let mut grams = required.to_vec();
    grams.sort_unstable();
    grams.dedup();
    {
        let mut segments =
            tx.prepare_cached("SELECT id,width FROM trigram_segments WHERE bundle=?")?;
        let mut rows = segments.query([bundle])?;
        let mut path = tx.prepare_cached(
            "SELECT d.path FROM trigram_docs t JOIN docs_v2 d ON d.id=t.doc
            WHERE t.bundle=? AND t.segment=? AND t.slot=?",
        )?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let width = usize::try_from(r.get::<_, i64>(1)?)?;
            let blob = tx.blob_open("main", "trigram_segments", "planes", id, true)?;
            ensure!(
                (1..=MAX / 8).contains(&width) && blob.len() == width * BYTES * 8,
                "invalid posting size"
            );
            let mut matches = [0xffu8; MAX / 8];
            let mut plane = [0u8; MAX / 8];
            count += 1;
            for &gram in &grams {
                blob.read_at_exact(&mut plane[..width], gram * width)?;
                bytes += width;
                for i in 0..width {
                    matches[i] &= plane[i];
                }
                if matches[..width].iter().all(|&v| v == 0) {
                    break;
                }
            }
            for (i, &byte) in matches[..width].iter().enumerate() {
                let mut b = byte;
                while b != 0 {
                    let slot = i * 8 + b.trailing_zeros() as usize;
                    // Deleted slots have no membership row.
                    if let Some(row) = path.query(params![bundle, id, slot as i64])?.next()? {
                        let key: String = row.get(0)?;
                        if key.starts_with(branch) {
                            out.push((key, None));
                        }
                    }
                    b &= b - 1;
                }
            }
        }
        let mut stmt = tx.prepare_cached(
            "SELECT d.path,t.doc,g.bits FROM trigram_docs t JOIN docs_v2 d ON d.id=t.doc
          LEFT JOIN grep_v1 g ON g.doc=t.doc WHERE t.bundle=? AND t.segment IS NULL",
        )?;
        let mut rows = stmt.query([bundle])?;
        while let Some(r) = rows.next()? {
            let key: String = r.get(0)?;
            if !key.starts_with(branch) {
                continue;
            }
            if let rusqlite::types::ValueRef::Blob(bits) = r.get_ref(2)? {
                if possible(bits, required) {
                    out.push((key, None));
                }
            } else {
                out.push((key, Some(r.get(1)?)));
            }
        }
    }
    tx.commit()?;
    out.sort_unstable();
    if explain {
        eprintln!("trigram_segments={count} posting_bytes={bytes}");
    }
    Ok(out)
}
