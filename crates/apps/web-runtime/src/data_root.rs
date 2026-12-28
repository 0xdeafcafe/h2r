//! The browser's data root kept between visits (docs/apps/web-runtime/web-content.md,
//! "The data root"): `hostfs`'s [`PackFs`] over two origin private files,
//! the pack and its index, which the game worker opened as sync access
//! handles before calling [`h2rt_data_open`](crate::exports) (`which` 0 is
//! the pack, 1 the index in `host::pack_*`). Without them (a browser with no
//! origin private file system, or another tab holding the files) the data
//! root stays in memory for the visit and the page says so.
//!
//! What lands in it is what the imports write under `/data`: Halo 2's shared
//! tags and the Halo 1 store ([`crate::halo2_tags`], [`crate::halo1`]).
//!
//! The game writes there too: game types from Live, the browser's filters,
//! campaign progress. The index has to be written after each, or the next
//! visit does not see it, so every change is counted (`counted`) and the
//! index is written once they stop (`settle`).

use hostfs::{Opened, Synced};

/// How long the data root is left alone after a change before its index is
/// written: a save is several.
#[cfg(any(test, all(target_arch = "wasm32", target_os = "unknown")))]
const QUIET_MS: f64 = 1000.0;

/// When the index is due.
#[cfg(any(test, all(target_arch = "wasm32", target_os = "unknown")))]
#[derive(Default)]
struct Settle {
    /// The changes counted at the last look, and when that count was new.
    seen: u64,
    since: f64,
    /// The changes the index has.
    written: u64,
}

#[cfg(any(test, all(target_arch = "wasm32", target_os = "unknown")))]
impl Settle {
    fn due(&mut self, changes: u64, now_ms: f64) -> bool {
        if changes != self.seen {
            self.seen = changes;
            self.since = now_ms;
        }
        self.seen != self.written && now_ms - self.since >= QUIET_MS
    }
}

/// A file system whose changes are counted: a file opened to write and its
/// last handle gone, a folder made, a name moved or removed.
#[cfg(any(test, all(target_arch = "wasm32", target_os = "unknown")))]
mod counted {
    use hostfs::{FileOps, Fs, OpenFlags, Stat};
    use std::io;
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[derive(Clone, Default)]
    pub struct Changes(Arc<AtomicU64>);

    impl Changes {
        pub fn count(&self) -> u64 {
            self.0.load(Ordering::Relaxed)
        }
        fn add(&self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub struct Counted {
        pub fs: Arc<dyn Fs>,
        pub changes: Changes,
    }

    impl Counted {
        fn changed<T>(&self, done: io::Result<T>) -> io::Result<T> {
            if done.is_ok() {
                self.changes.add();
            }
            done
        }
    }

    impl Fs for Counted {
        fn open(&self, path: &Path, flags: OpenFlags) -> io::Result<Box<dyn FileOps>> {
            let file = self.fs.open(path, flags)?;
            if !(flags.write || flags.append) {
                return Ok(file);
            }
            Ok(Box::new(Written { file, _end: End(self.changes.clone()) }))
        }
        fn stat(&self, path: &Path) -> io::Result<Stat> {
            self.fs.stat(path)
        }
        fn list(&self, path: &Path) -> io::Result<Vec<(String, Stat)>> {
            self.fs.list(path)
        }
        fn create_dir(&self, path: &Path) -> io::Result<()> {
            self.changed(self.fs.create_dir(path))
        }
        fn remove_file(&self, path: &Path) -> io::Result<()> {
            self.changed(self.fs.remove_file(path))
        }
        fn remove_dir(&self, path: &Path) -> io::Result<()> {
            self.changed(self.fs.remove_dir(path))
        }
        fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
            self.changed(self.fs.rename(from, to))
        }
    }

    /// A handle that may write. The pack has the file once its last handle is
    /// gone, so the change counts then: fields go in order, `_end` last.
    struct Written {
        file: Box<dyn FileOps>,
        _end: End,
    }

    struct End(Changes);

    impl Drop for End {
        fn drop(&mut self) {
            self.0.add();
        }
    }

    impl FileOps for Written {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.file.read(buf)
        }
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.file.write(buf)
        }
        fn seek(&mut self, pos: io::SeekFrom) -> io::Result<u64> {
            self.file.seek(pos)
        }
        fn len(&self) -> io::Result<u64> {
            self.file.len()
        }
        fn set_len(&mut self, len: u64) -> io::Result<()> {
            self.file.set_len(len)
        }
        fn duplicate(&self) -> io::Result<Box<dyn FileOps>> {
            Ok(Box::new(Written { file: self.file.duplicate()?, _end: End(self._end.0.clone()) }))
        }
    }
}

/// What a visit found in the kept data root, for the visitor.
pub fn describe_opened(o: &Opened) -> String {
    match o {
        Opened::Fresh => "Data kept in this browser: none yet, the first visit converts and keeps".into(),
        Opened::Restored { files, bytes, garbage } => format!(
            "Data kept in this browser: {files} files, {} MB ({} MB of the file is unused)",
            bytes >> 20,
            garbage >> 20
        ),
        Opened::Damaged(why) => format!("Data kept in this browser could not be read ({why}); starting again"),
    }
}

/// What a sync wrote, for the console.
pub fn describe_synced(s: &Synced) -> String {
    format!(
        "Data kept in this browser: {} files, {} MB in a {} MB file",
        s.files,
        s.bytes >> 20,
        s.pack >> 20
    )
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod page {
    use super::counted::{Changes, Counted};
    use super::*;
    use crate::host;
    use hostfs::{Backing, PackFs};
    use std::io;
    use std::sync::Arc;

    const PACK: u32 = 0;
    const INDEX: u32 = 1;

    /// The two sync access handles the worker holds.
    struct PageBacking;

    fn read_all(which: u32, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let mut at = 0usize;
        while at < buf.len() {
            // SAFETY: `buf[at..]` is writable for its length; the import
            // fills at most `len` bytes of it.
            let n = unsafe {
                host::pack_read(which, (offset + at as u64) as f64, buf[at..].as_mut_ptr(), (buf.len() - at) as u32)
            } as usize;
            if n == 0 {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "past the end of the kept data"));
            }
            at += n;
        }
        Ok(())
    }

    fn write_all(which: u32, offset: u64, buf: &[u8]) -> io::Result<()> {
        let mut at = 0usize;
        while at < buf.len() {
            // SAFETY: `buf[at..]` is readable for its length.
            let n = unsafe {
                host::pack_write(which, (offset + at as u64) as f64, buf[at..].as_ptr(), (buf.len() - at) as u32)
            } as usize;
            if n == 0 {
                return Err(io::Error::new(io::ErrorKind::WriteZero, "the browser took no more of the kept data (storage full?)"));
            }
            at += n;
        }
        Ok(())
    }

    impl Backing for PageBacking {
        fn size(&self) -> io::Result<u64> {
            // SAFETY: no pointers.
            Ok(unsafe { host::pack_size(PACK) } as u64)
        }
        fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
            read_all(PACK, offset, buf)
        }
        fn write_at(&self, offset: u64, buf: &[u8]) -> io::Result<()> {
            write_all(PACK, offset, buf)
        }
        fn read_index(&self) -> io::Result<Vec<u8>> {
            // SAFETY: no pointers.
            let len = unsafe { host::pack_size(INDEX) } as usize;
            let mut v = vec![0u8; len];
            read_all(INDEX, 0, &mut v)?;
            Ok(v)
        }
        fn write_index(&self, bytes: &[u8]) -> io::Result<()> {
            // SAFETY: no pointers.
            unsafe { host::pack_truncate(INDEX, 0.0) };
            write_all(INDEX, 0, bytes)
        }
        fn flush(&self) -> io::Result<()> {
            // SAFETY: no pointers.
            unsafe {
                host::pack_flush(PACK);
                host::pack_flush(INDEX);
            }
            Ok(())
        }
    }

    struct Kept {
        pack: Arc<PackFs>,
        changes: Changes,
        settle: Settle,
    }

    thread_local! {
        static KEPT: std::cell::RefCell<Option<Kept>> = const { std::cell::RefCell::new(None) };
    }

    /// Install the kept data root as `hostfs`'s file system and say what it held.
    pub fn open() -> Opened {
        let (fs, opened) = PackFs::open(Arc::new(PageBacking));
        let pack = Arc::new(fs);
        let changes = Changes::default();
        let fs: Arc<dyn hostfs::Fs> = Arc::<PackFs>::clone(&pack);
        hostfs::install(Arc::new(Counted { fs, changes: changes.clone() }));
        KEPT.with(|k| *k.borrow_mut() = Some(Kept { pack, changes, settle: Settle::default() }));
        opened
    }

    /// Write the data root's changes: its files, then its index.
    pub fn sync() -> Result<Option<Synced>, String> {
        KEPT.with(|k| {
            let mut k = k.borrow_mut();
            let Some(k) = k.as_mut() else { return Ok(None) };
            // One that fails is tried again after the next change, not at every step.
            k.settle.written = k.changes.count();
            k.pack.sync().map(Some).map_err(|e| format!("Data kept in this browser: not written: {e}"))
        })
    }

    /// Whether something was written that the index has not.
    pub fn changed() -> bool {
        KEPT.with(|k| k.borrow().as_ref().is_some_and(|k| k.changes.count() != k.settle.written))
    }

    /// Between steps: writes the index once what the game wrote is a second old.
    pub fn settle() {
        // SAFETY: no pointers.
        let now = unsafe { host::now_ms() };
        let due = KEPT.with(|k| k.borrow_mut().as_mut().is_some_and(|k| k.settle.due(k.changes.count(), now)));
        if due && let Err(why) = sync() {
            host::log_line(&why);
        }
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use page::{changed, open, settle, sync};

/// A host build keeps nothing: its data root is the machine's own files.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub fn sync() -> Result<Option<Synced>, String> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_names_what_a_visit_found() {
        assert!(describe_opened(&Opened::Fresh).contains("none yet"));
        let r = describe_opened(&Opened::Restored { files: 12, bytes: 5 << 20, garbage: 1 << 20 });
        assert_eq!(r, "Data kept in this browser: 12 files, 5 MB (1 MB of the file is unused)");
        let d = describe_opened(&Opened::Damaged("the index's checksum does not match".into()));
        assert!(d.contains("could not be read") && d.contains("starting again"), "{d}");
    }

    #[test]
    fn a_save_is_counted_when_its_file_is_closed() {
        let changes = counted::Changes::default();
        let fs = counted::Counted { fs: std::sync::Arc::new(hostfs::MemFs::new()), changes: changes.clone() };
        hostfs::scoped(std::sync::Arc::new(fs), || {
            use hostfs::portable as fs;
            use std::io::Write;
            fs::create_dir_all("/data").unwrap();
            let made = changes.count();
            let mut file = fs::File::create("/data/a").unwrap();
            file.write_all(b"x").unwrap();
            assert_eq!(changes.count(), made, "still open");
            drop(file);
            assert_eq!(changes.count(), made + 1);
            assert_eq!(fs::read("/data/a").unwrap(), b"x");
            assert_eq!(changes.count(), made + 1, "a read changes nothing");
            fs::rename("/data/a", "/data/b").unwrap();
            fs::remove_file("/data/b").unwrap();
            assert_eq!(changes.count(), made + 3);
        });
    }

    #[test]
    fn the_index_is_due_a_second_after_the_last_change() {
        let mut s = Settle::default();
        assert!(!s.due(0, 5000.0), "nothing changed");
        assert!(!s.due(1, 6000.0));
        assert!(!s.due(2, 6900.0), "still changing");
        assert!(!s.due(2, 7800.0));
        assert!(s.due(2, 7900.0));
        s.written = 2;
        assert!(!s.due(2, 9999.0), "it is written");
    }

    #[test]
    fn the_sync_line_gives_files_and_sizes() {
        let s = Synced { files: 3, bytes: 4 << 20, pack: 9 << 20, garbage: 0 };
        assert_eq!(describe_synced(&s), "Data kept in this browser: 3 files, 4 MB in a 9 MB file");
    }
}
