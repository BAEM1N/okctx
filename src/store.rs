//! Disposable storage only. Source documents remain in their OKF bundles.
use super::*;
use rusqlite::Connection;

// Only a foreground context stream keeps connections alive. Transactions and
// result sets are per request so external watch updates stay visible.
thread_local! {
    static SESSION: std::cell::RefCell<Option<Session>> = const { std::cell::RefCell::new(None) };
}
struct Session {
    cache: PathBuf,
    idle: [Option<Pooled>; 3],
    snapshots: [Option<postings::Snapshot>; 2],
    vectors: Option<native::Vectors>,
    graph_pages: Option<[Option<ann::GraphPage>; 2]>,
    validated: Option<std::collections::HashSet<PathBuf>>,
    observed: Vec<PathBuf>,
    pages: Pages,
}

// Keep a small window of verified path bytes for one foreground session.
// The tag binds bundle, high key and bytes. The current transaction still
// selects the eligible tags on every call, including after a rename.
type Tag = [u8; 32];
type Entry = std::rc::Rc<[u8]>;

#[derive(Default)]
struct Pages {
    data: std::collections::HashMap<Tag, Entry>,
    order: std::collections::VecDeque<Tag>,
    used: usize,
}
impl Pages {
    const LIMIT: usize = 2 * 1024 * 1024;
    fn push(&mut self, tag: Tag, page: &[u8]) {
        if page.len() > Self::LIMIT || self.data.contains_key(&tag) {
            return;
        }
        while self.used + page.len() > Self::LIMIT || self.data.len() >= 128 {
            let Some(key) = self.order.pop_front() else {
                return;
            };
            if let Some(old) = self.data.remove(&key) {
                self.used -= old.len()
            }
        }
        self.data.insert(tag, Entry::from(page));
        self.order.push_back(tag);
        self.used += page.len();
    }
}
pub(crate) fn path_page(tag: &Tag) -> Option<Entry> {
    SESSION.with(|s| s.borrow().as_ref()?.pages.data.get(tag).cloned())
}
pub(crate) fn save_page(tag: Tag, bytes: &[u8]) {
    SESSION.with(|s| {
        if let Some(session) = s.borrow_mut().as_mut() {
            session.pages.push(tag, bytes)
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pages_have_a_session_wide_byte_and_entry_limit() {
        let mut pages = Pages::default();
        let data = vec![3; 32 * 1024];
        for n in 0..100u8 {
            pages.push([n; 32], &data);
        }
        assert_eq!(pages.used, Pages::LIMIT);
        assert_eq!(pages.data.len(), 64);
        assert!(!pages.data.contains_key(&[0; 32]));
        for n in 100..255u8 {
            pages.push([n; 32], &[1]);
        }
        assert_eq!(pages.data.len(), 128);
        assert_eq!(pages.order.len(), 128);
        assert_eq!(pages.used, 128);
    }
}

pub(crate) fn take_snapshot(cache: &Path, slot: usize) -> Option<postings::Snapshot> {
    SESSION.with(|s| {
        let mut session = s.borrow_mut();
        let active = session.as_mut().filter(|x| x.cache == cache)?;
        active.snapshots[slot].take()
    })
}
pub(crate) fn return_snapshot(cache: &Path, slot: usize, data: postings::Snapshot) {
    SESSION.with(|s| {
        if let Some(active) = s.borrow_mut().as_mut().filter(|x| x.cache == cache) {
            active.snapshots[slot] = Some(data);
        }
    });
}

// The caller promises an immutable catalog only with --stable-index.
// Returning the bytes to their stream releases them with the stream guard.
pub(crate) fn take_graph(cache: &Path, backend: usize) -> Option<ann::GraphPage> {
    SESSION.with(|s| {
        let mut guard = s.borrow_mut();
        let active = guard.as_mut().filter(|v| v.cache == cache)?;
        active.graph_pages.as_mut()?[backend].take()
    })
}
pub(crate) fn put_graph(cache: &Path, backend: usize, page: ann::GraphPage) {
    SESSION.with(|s| {
        if let Some(active) = s.borrow_mut().as_mut().filter(|v| v.cache == cache)
            && let Some(pages) = &mut active.graph_pages
        {
            pages[backend] = Some(page);
        }
    })
}

pub(crate) fn take_vectors(cache: &Path) -> Option<native::Vectors> {
    SESSION.with(|s| {
        s.borrow_mut()
            .as_mut()
            .filter(|active| active.cache == cache)?
            .vectors
            .as_mut()
            .map(std::mem::take)
    })
}
pub(crate) fn put_vectors(cache: &Path, v: native::Vectors) {
    SESSION.with(|s| {
        if let Some(active) = s
            .borrow_mut()
            .as_mut()
            .filter(|a| a.cache == cache && a.validated.is_some())
        {
            active.vectors = Some(v);
        }
    });
}
pub fn streaming() -> bool {
    SESSION.with(|s| s.borrow().is_some())
}
pub struct StreamGuard;
pub(crate) fn observe(roots: Vec<PathBuf>) {
    SESSION.with(|s| {
        if let Some(session) = s.borrow_mut().as_mut() {
            session.observed = roots;
        }
    });
}
pub fn validated(root: &Path) -> bool {
    SESSION.with(|s| {
        s.borrow().as_ref().is_some_and(|session| {
            session.observed.iter().any(|p| p == root)
                || session
                    .validated
                    .as_ref()
                    .is_some_and(|roots| roots.contains(root))
        })
    })
}
pub fn remember(root: &Path) {
    SESSION.with(|s| {
        if let Some(roots) = s.borrow_mut().as_mut().and_then(|x| x.validated.as_mut())
            && !roots.contains(root)
        {
            roots.insert(root.to_owned());
        }
    });
}
pub fn stream(cache: &Path, stable: bool) -> StreamGuard {
    SESSION.with(|s| {
        *s.borrow_mut() = Some(Session {
            cache: cache.to_owned(),
            idle: [None, None, None],
            snapshots: [None, None],
            vectors: stable.then(native::Vectors::default),
            graph_pages: stable.then_some([None, None]),
            validated: stable.then(std::collections::HashSet::new),
            observed: Vec::new(),
            pages: Pages::default(),
        })
    });
    StreamGuard
}
impl Drop for StreamGuard {
    fn drop(&mut self) {
        SESSION.with(|s| *s.borrow_mut() = None);
    }
}

// A data_version is meaningful on one SQLite connection only. Keep the
// directory with its read-only connection even while it is checked out.
struct Pooled {
    db: Connection,
    paths: Option<Box<path_index::DirectoryCache>>,
}
pub struct Database {
    conn: Option<Pooled>,
    slot: Option<usize>,
}
impl Database {
    pub(crate) fn tree_read(
        &mut self,
    ) -> Result<(
        rusqlite::Transaction<'_>,
        Option<&mut path_index::DirectoryCache>,
    )> {
        let pooled = self.conn.as_mut().unwrap();
        let paths = (self.slot == Some(0))
            .then(|| pooled.paths.get_or_insert_with(Default::default).as_mut());
        Ok((pooled.db.transaction()?, paths))
    }
}
impl std::ops::Deref for Database {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        &self.conn.as_ref().unwrap().db
    }
}
impl std::ops::DerefMut for Database {
    fn deref_mut(&mut self) -> &mut Connection {
        &mut self.conn.as_mut().unwrap().db
    }
}
impl Drop for Database {
    fn drop(&mut self) {
        if let Some(slot) = self.slot
            && self.is_autocommit()
        {
            SESSION.with(|s| {
                if let Some(session) = s.borrow_mut().as_mut() {
                    session.idle[slot] = self.conn.take();
                }
            });
        }
    }
}

fn checkout(
    cache: &Path,
    slot: usize,
    create: impl FnOnce() -> Result<Connection>,
) -> Result<Database> {
    let cached = SESSION.with(|s| {
        let mut session = s.borrow_mut();
        let session = session.as_mut().filter(|v| v.cache == cache)?;
        Some(session.idle[slot].take())
    });
    let slot = cached.as_ref().map(|_| slot);
    let conn = match cached.flatten() {
        Some(c) => c,
        None => Pooled {
            db: create()?,
            paths: None,
        },
    };
    Ok(Database {
        conn: Some(conn),
        slot,
    })
}

pub fn reader(cache: &Path) -> Result<Database> {
    checkout(cache, 0, || {
        let db = Connection::open_with_flags(
            cache.join("search.sqlite3"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        db.busy_timeout(std::time::Duration::from_millis(200))?;
        db.pragma_update(None, "trusted_schema", false)?;
        db.pragma_update(None, "mmap_size", 64 * 1024 * 1024)?;
        Ok(db)
    })
}

pub(crate) fn remote(cache: &Path) -> Result<Database> {
    checkout(cache, 2, || {
        fs::create_dir_all(cache)?;
        let db = Connection::open(cache.join("remote.sqlite3"))?;
        db.busy_timeout(std::time::Duration::from_millis(200))?;
        // These are disposable vectors. As with search.sqlite3, keep
        // transactions short and avoid a journal file and fsync per batch.
        db.execute_batch(
            "PRAGMA trusted_schema=OFF;
            PRAGMA journal_mode=WAL;
            PRAGMA synchronous=NORMAL;
            CREATE TABLE IF NOT EXISTS vectors(
                digest BLOB PRIMARY KEY, vector BLOB NOT NULL
            ) WITHOUT ROWID;",
        )?;
        Ok(db)
    })
}

pub fn open(cache: &Path) -> Result<Database> {
    checkout(cache, 1, || initialize(cache))
}

fn initialize(cache: &Path) -> Result<Connection> {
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
        CREATE TABLE IF NOT EXISTS title_revisions_v2(bundle INTEGER PRIMARY KEY REFERENCES bundles_v2(id) ON DELETE CASCADE,revision INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS title_pages_v2(bundle INTEGER NOT NULL REFERENCES bundles_v2(id) ON DELETE CASCADE,part INTEGER NOT NULL,data BLOB NOT NULL,PRIMARY KEY(bundle,part)) WITHOUT ROWID;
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
        CREATE TABLE IF NOT EXISTS query_order_v1(model TEXT, slot TEXT, seq INTEGER NOT NULL, PRIMARY KEY(model,slot)) WITHOUT ROWID;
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
