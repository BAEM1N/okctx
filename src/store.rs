//! Disposable storage only. Source documents remain in their OKF bundles.
use super::*;
use rusqlite::Connection;

pub fn open(cache: &Path) -> Result<Connection> {
    fs::create_dir_all(cache)?;
    let db = Connection::open(cache.join("search.sqlite3"))?;
    db.busy_timeout(std::time::Duration::from_millis(200))?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
        CREATE TABLE IF NOT EXISTS snapshots_v1(slot INTEGER PRIMARY KEY, digest BLOB NOT NULL);
        CREATE TABLE IF NOT EXISTS postings_v1(slot INTEGER, term TEXT, scores BLOB NOT NULL,
            PRIMARY KEY(slot,term)) WITHOUT ROWID;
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
