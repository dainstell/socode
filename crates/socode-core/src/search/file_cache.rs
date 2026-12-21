//! The text of the files a content search reads, kept in memory so the next
//! search does not open them again.
//!
//! Opening a file is what a project search spends its time on: on a Mac with
//! an endpoint security agent every `open` of a program that is not part of
//! the system waits for the agent, about a tenth of a millisecond each and
//! one at a time, so 17,000 files take two seconds however many threads read
//! them, while searching their 300 MB takes a tenth of one. Kept here, a file
//! is searched without being opened.
//!
//! An entry is used only while the file's size and modification time are
//! those it was read with; the walk reads both anyway, so an edited file is
//! read again and never searched stale. Files up to [`MAX_CACHED_FILE`] are
//! kept, compressed, up to [`MAX_CACHE_BYTES`] in all; larger ones are few and
//! are read each time. A binary file is remembered as binary, without its
//! bytes. When the cache is full, the files no search has read for the
//! longest make room: those of a project that was closed, or files that were
//! deleted, go first.
use std::{
    collections::HashMap,
    fs::Metadata,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        LazyLock, RwLock,
    },
    time::SystemTime,
};

/// Larger files are read from disk on every search.
const MAX_CACHED_FILE: u64 = 1024 * 1024;
/// The most compressed bytes kept for all projects together.
const MAX_CACHE_BYTES: usize = 256 * 1024 * 1024;
/// What a full cache is brought down to, so that it does not look for room
/// again on every file that follows.
const ROOM_AFTER_FULL: usize = MAX_CACHE_BYTES / 8 * 7;
/// What an entry costs besides its bytes: its path and its place in the map.
const ENTRY_OVERHEAD: usize = 160;
/// zstd's fastest level: text still shrinks to a fifth or so.
const LEVEL: i32 = 1;

/// A file as a search sees it.
pub(crate) enum Contents {
    Text(Vec<u8>),
    /// Holds a NUL byte; never searched.
    Binary,
}

enum Stored {
    Binary,
    Text { packed: Box<[u8]>, len: usize },
}

struct Entry {
    len: u64,
    modified: Option<SystemTime>,
    stored: Stored,
    /// When a search last read it, as a count of reads ([`Cache::clock`]).
    used: AtomicU64,
}

impl Entry {
    fn cost(&self) -> usize {
        ENTRY_OVERHEAD
            + match &self.stored {
                Stored::Binary => 0,
                Stored::Text { packed, .. } => packed.len(),
            }
    }
}

#[derive(Default)]
struct Cache {
    entries: HashMap<PathBuf, Entry>,
    bytes: usize,
    /// Counts the reads, to tell which entries were used last.
    clock: AtomicU64,
}

impl Cache {
    fn tick(&self) -> u64 {
        self.clock.fetch_add(1, Ordering::Relaxed)
    }

    /// The entry of `path` when the file is still the one it was read from,
    /// marked as used now.
    fn fresh(&self, path: &Path, len: u64, modified: Option<SystemTime>) -> Option<&Entry> {
        let entry = self.entries.get(path)?;
        if entry.len != len || entry.modified != modified {
            return None;
        }
        entry.used.store(self.tick(), Ordering::Relaxed);
        Some(entry)
    }

    /// Keeps `entry`, within `budget` bytes for all entries and `room` after
    /// making room: the entries read longest ago are dropped first.
    fn keep(&mut self, path: &Path, entry: Entry, budget: usize, room: usize) {
        if let Some(old) = self.entries.remove(path) {
            self.bytes -= old.cost();
        }
        let cost = entry.cost();
        if cost > room {
            return;
        }
        if self.bytes + cost > budget {
            let mut by_use: Vec<(u64, PathBuf)> = (self.entries.iter())
                .map(|(path, entry)| (entry.used.load(Ordering::Relaxed), path.clone()))
                .collect();
            by_use.sort_unstable();
            for (_, stale) in by_use {
                if self.bytes + cost <= room {
                    break;
                }
                if let Some(dropped) = self.entries.remove(&stale) {
                    self.bytes -= dropped.cost();
                }
            }
        }
        entry.used.store(self.tick(), Ordering::Relaxed);
        self.bytes += cost;
        self.entries.insert(path.to_path_buf(), entry);
    }
}

static CACHE: LazyLock<RwLock<Cache>> = LazyLock::new(Default::default);

/// The contents of `path`, whose metadata the walk has just read: from
/// memory when the file is unchanged since it was kept, else from disk (and
/// kept). None when the file cannot be read.
pub(crate) fn read(path: &Path, metadata: &Metadata) -> Option<Contents> {
    let len = metadata.len();
    let modified = metadata.modified().ok();
    {
        let cache = CACHE.read().unwrap_or_else(|p| p.into_inner());
        if let Some(entry) = cache.fresh(path, len, modified) {
            match &entry.stored {
                Stored::Binary => return Some(Contents::Binary),
                Stored::Text { packed, len } => {
                    if let Ok(text) = zstd::bulk::decompress(packed, *len) {
                        return Some(Contents::Text(text));
                    }
                }
            }
        }
    }
    let bytes = std::fs::read(path).ok()?;
    let binary = bytes.contains(&0);
    if bytes.len() as u64 <= MAX_CACHED_FILE {
        let stored = if binary {
            Some(Stored::Binary)
        } else {
            zstd::bulk::compress(&bytes, LEVEL)
                .ok()
                .map(|packed| Stored::Text {
                    packed: packed.into_boxed_slice(),
                    len: bytes.len(),
                })
        };
        if let Some(stored) = stored {
            let entry = Entry {
                len,
                modified,
                stored,
                used: AtomicU64::new(0),
            };
            CACHE.write().unwrap_or_else(|p| p.into_inner()).keep(
                path,
                entry,
                MAX_CACHE_BYTES,
                ROOM_AFTER_FULL,
            );
        }
    }
    Some(if binary {
        Contents::Binary
    } else {
        Contents::Text(bytes)
    })
}

#[cfg(test)]
pub(crate) fn kept(path: &Path) -> bool {
    CACHE
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .entries
        .contains_key(path)
}

/// Drops a cached entry after writing the file so the next search reads the
/// updated bytes even if the file length and timestamp match.
pub(crate) fn invalidate(path: &Path) {
    let mut cache = CACHE.write().unwrap_or_else(|p| p.into_inner());
    if let Some(removed) = cache.entries.remove(path) {
        cache.bytes -= removed.cost();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(contents: Option<Contents>) -> Option<String> {
        match contents? {
            Contents::Text(bytes) => Some(String::from_utf8(bytes).unwrap()),
            Contents::Binary => None,
        }
    }

    #[test]
    fn a_kept_file_is_read_again_once_it_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, "first version\n").unwrap();
        let meta = std::fs::metadata(&path).unwrap();
        assert_eq!(text(read(&path, &meta)).as_deref(), Some("first version\n"));
        assert!(kept(&path));
        // From memory: the file is gone from disk, its metadata unchanged.
        std::fs::remove_file(&path).unwrap();
        assert_eq!(text(read(&path, &meta)).as_deref(), Some("first version\n"));
        // A different size or time is a different file.
        std::fs::write(&path, "second, longer version\n").unwrap();
        let meta = std::fs::metadata(&path).unwrap();
        assert_eq!(
            text(read(&path, &meta)).as_deref(),
            Some("second, longer version\n")
        );
    }

    #[test]
    fn a_full_cache_drops_the_files_read_longest_ago() {
        let text = |bytes: usize| Entry {
            len: bytes as u64,
            modified: None,
            stored: Stored::Text {
                packed: vec![0; bytes].into_boxed_slice(),
                len: bytes,
            },
            used: AtomicU64::new(0),
        };
        let each = text(1000).cost();
        // Room for four entries; three are left after making room.
        let (budget, room) = (each * 4, each * 3);
        let mut cache = Cache::default();
        let path = |name: &str| PathBuf::from(format!("/project/{name}"));
        for name in ["a", "b", "c", "d"] {
            cache.keep(&path(name), text(1000), budget, room);
        }
        assert_eq!((cache.entries.len(), cache.bytes), (4, each * 4));
        // A search reads `a` and `c` again; `b` and `d` were read longest ago.
        assert!(cache.fresh(&path("a"), 1000, None).is_some());
        assert!(cache.fresh(&path("c"), 1000, None).is_some());
        // A changed file is not served, and that is no use of it.
        assert!(cache.fresh(&path("b"), 1001, None).is_none());
        cache.keep(&path("e"), text(1000), budget, room);
        let mut kept: Vec<_> = cache.entries.keys().cloned().collect();
        kept.sort();
        assert_eq!(kept, [path("a"), path("c"), path("e")]);
        assert_eq!(cache.bytes, each * 3);
        // Keeping a file again replaces its entry instead of counting twice.
        cache.keep(&path("a"), text(10), budget, room);
        assert_eq!(cache.entries.len(), 3);
        assert_eq!(cache.bytes, each * 2 + text(10).cost());
        // A binary file costs its entry too, so they cannot pile up for ever.
        let binary = Entry {
            len: 9,
            modified: None,
            stored: Stored::Binary,
            used: AtomicU64::new(0),
        };
        assert_eq!(binary.cost(), ENTRY_OVERHEAD);
        // What could never fit is not kept, and takes nothing out.
        cache.keep(&path("huge"), text(room), budget, room);
        assert!(!cache.entries.contains_key(&path("huge")));
        assert_eq!(cache.entries.len(), 3);
    }

    #[test]
    fn a_binary_file_is_kept_as_binary() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b.bin");
        std::fs::write(&path, b"text\0more").unwrap();
        let meta = std::fs::metadata(&path).unwrap();
        assert!(matches!(read(&path, &meta), Some(Contents::Binary)));
        assert!(kept(&path));
    }
}
