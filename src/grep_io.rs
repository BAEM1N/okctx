//! Resolve cached paths relative to one open bundle directory. Never follow
//! links from a stale catalog, including links in intermediate components.
use super::*;
use rustix::fs::{Mode, OFlags, openat};
use rustix::io::Errno;
use std::fs::File;
use std::io::{BufReader, Read, Take};
use std::os::fd::OwnedFd;

pub(super) struct Bundle(OwnedFd);

const READ: OFlags = OFlags::RDONLY
    .union(OFlags::CLOEXEC)
    .union(OFlags::NONBLOCK)
    .union(OFlags::NOCTTY);
const DIR: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::CLOEXEC)
    .union(OFlags::NOFOLLOW);

impl Bundle {
    pub(super) fn new(root: &Path) -> Result<Self> {
        Ok(Self(rustix::fs::open(root, DIR, Mode::empty())?))
    }

    fn resolve(&self, key: &str) -> rustix::io::Result<OwnedFd> {
        if !key.contains('/') {
            return openat(&self.0, key, READ | OFlags::NOFOLLOW, Mode::empty());
        }
        #[cfg(target_os = "linux")]
        let result = {
            use rustix::fs::{ResolveFlags, openat2};
            openat2(
                &self.0,
                key,
                READ,
                Mode::empty(),
                ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS,
            )
        };
        #[cfg(target_os = "macos")]
        let result = openat(
            &self.0,
            key,
            READ | OFlags::from_bits_retain(libc::O_NOFOLLOW_ANY as _),
            Mode::empty(),
        );
        match result {
            Err(Errno::NOSYS | Errno::INVAL | Errno::PERM | Errno::NOTSUP) => self.walk(key),
            other => other,
        }
    }

    // Older kernels and restricted environments may lack the single-call form.
    fn walk(&self, key: &str) -> rustix::io::Result<OwnedFd> {
        let mut dir = None;
        let mut rest = key;
        while let Some((part, tail)) = rest.split_once('/') {
            dir = Some(openat(
                dir.as_ref().unwrap_or(&self.0),
                part,
                DIR,
                Mode::empty(),
            )?);
            rest = tail;
        }
        openat(
            dir.as_ref().unwrap_or(&self.0),
            rest,
            READ | OFlags::NOFOLLOW,
            Mode::empty(),
        )
    }

    pub(super) fn reader(&self, key: &str) -> Result<Option<BufReader<Take<File>>>> {
        if !eligible(Path::new(key))
            || key.contains([':', '\\', '\0'])
            || key.split('/').any(|s| s.is_empty() || s.starts_with('.'))
        {
            return Ok(None);
        }
        let file = match self.resolve(key) {
            Ok(fd) => File::from(fd),
            Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP | Errno::NXIO) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let meta = file.metadata()?;
        if !meta.is_file() || meta.len() == 0 {
            return Ok(None);
        }
        // Limit reads to the observed size so small files need no EOF syscall.
        let size = meta.len();
        Ok(Some(BufReader::with_capacity(
            size.min(8192) as usize,
            file.take(size),
        )))
    }
}
