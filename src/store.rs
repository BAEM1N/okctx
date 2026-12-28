//! Disposable storage only. Source documents remain in their OKF bundles.
use super::*;
use rusqlite::Connection;

pub fn open(cache: &Path) -> Result<Connection> {
    fs::create_dir_all(cache)?;
    let db = Connection::open(cache.join("search.sqlite3"))?;
    db.busy_timeout(std::time::Duration::from_millis(200))?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
        PRAGMA foreign_keys=ON;
        CREATE TABLE IF NOT EXISTS bundles_v2(id INTEGER PRIMARY KEY,root BLOB UNIQUE,checked INTEGER NOT NULL DEFAULT 0,revision INTEGER NOT NULL DEFAULT 0);
        CREATE TABLE IF NOT EXISTS docs_v2(id INTEGER PRIMARY KEY AUTOINCREMENT,bundle INTEGER NOT NULL,path TEXT NOT NULL,
            mtime INTEGER NOT NULL,size INTEGER NOT NULL,meta TEXT,len INTEGER NOT NULL,UNIQUE(bundle,path));
        CREATE TABLE IF NOT EXISTS terms_v2(bundle INTEGER NOT NULL,term TEXT NOT NULL,doc INTEGER NOT NULL REFERENCES docs_v2(id) ON DELETE CASCADE,
            tf REAL NOT NULL,PRIMARY KEY(bundle,term,doc)) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS docs_path_lengths ON docs_v2(bundle,path,len) WHERE meta IS NOT NULL;
        CREATE INDEX IF NOT EXISTS terms_by_doc ON terms_v2(doc);
        CREATE TABLE IF NOT EXISTS grep_v1(doc INTEGER PRIMARY KEY REFERENCES docs_v2(id) ON DELETE CASCADE, bits BLOB NOT NULL);
        CREATE TABLE IF NOT EXISTS trigram_roots(bundle INTEGER PRIMARY KEY REFERENCES bundles_v2(id) ON DELETE CASCADE);
        CREATE TABLE IF NOT EXISTS trigram_segments(id INTEGER PRIMARY KEY,bundle INTEGER NOT NULL,width INTEGER NOT NULL,planes BLOB NOT NULL);
        CREATE INDEX IF NOT EXISTS trigram_bundle ON trigram_segments(bundle);
        CREATE TABLE IF NOT EXISTS trigram_docs(doc INTEGER PRIMARY KEY REFERENCES docs_v2(id) ON DELETE CASCADE,bundle INTEGER NOT NULL,segment INTEGER,slot INTEGER);
        CREATE UNIQUE INDEX IF NOT EXISTS trigram_slot ON trigram_docs(bundle,segment,slot);
        CREATE TRIGGER IF NOT EXISTS trigram_add AFTER INSERT ON docs_v2 WHEN NEW.meta IS NOT NULL AND EXISTS(SELECT 1 FROM trigram_roots WHERE bundle=NEW.bundle)
        BEGIN INSERT INTO trigram_docs(doc,bundle) VALUES(NEW.id,NEW.bundle); END;
        CREATE TRIGGER IF NOT EXISTS trigram_prune AFTER DELETE ON trigram_docs WHEN OLD.segment IS NOT NULL AND NOT EXISTS(SELECT 1 FROM trigram_docs WHERE bundle=OLD.bundle AND segment=OLD.segment)
        BEGIN DELETE FROM trigram_segments WHERE id=OLD.segment; END;
        CREATE TABLE IF NOT EXISTS lengths_v1(bundle INTEGER PRIMARY KEY REFERENCES bundles_v2(id) ON DELETE CASCADE,revision INTEGER NOT NULL,packed BLOB NOT NULL);
        CREATE TABLE IF NOT EXISTS decisions_v2(digest BLOB PRIMARY KEY, created INTEGER NOT NULL, answer TEXT NOT NULL) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS decision_age ON decisions_v2(created DESC,digest);
        CREATE TABLE IF NOT EXISTS graphs_v1(slot INTEGER PRIMARY KEY, digest BLOB NOT NULL, members BLOB NOT NULL, graph BLOB NOT NULL, checksum BLOB NOT NULL);
        CREATE TABLE IF NOT EXISTS vectors_v1(model TEXT, slot TEXT, digest BLOB NOT NULL, vector BLOB NOT NULL,
            PRIMARY KEY(model,slot)) WITHOUT ROWID;")?;
    Ok(db)
}

pub fn config(home: &Path) -> PathBuf {
    env::var_os("OKCTX_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".okctx/settings.json"))
}
pub fn read_config(home: &Path) -> PathBuf {
    let path = config(home);
    let legacy = home.join(".config/okctx/settings.json");
    if env::var_os("OKCTX_CONFIG").is_none() && !path.exists() && legacy.is_file() {
        legacy
    } else {
        path
    }
}
