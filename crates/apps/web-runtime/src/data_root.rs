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

use hostfs::{Opened, Synced};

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

    thread_local! {
        static KEPT: std::cell::RefCell<Option<Arc<PackFs>>> = const { std::cell::RefCell::new(None) };
    }

    /// Install the kept data root as `hostfs`'s file system and say what it held.
    pub fn open() -> Opened {
        let (fs, opened) = PackFs::open(Arc::new(PageBacking));
        let fs = Arc::new(fs);
        KEPT.with(|k| *k.borrow_mut() = Some(Arc::clone(&fs)));
        hostfs::install(fs);
        opened
    }

    /// Write the data root's changes: its files, then its index.
    pub fn sync() -> Result<Option<Synced>, String> {
        KEPT.with(|k| match k.borrow().as_ref() {
            None => Ok(None),
            Some(fs) => fs.sync().map(Some).map_err(|e| format!("Data kept in this browser: not written: {e}")),
        })
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use page::{open, sync};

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
    fn the_sync_line_gives_files_and_sizes() {
        let s = Synced { files: 3, bytes: 4 << 20, pack: 9 << 20, garbage: 0 };
        assert_eq!(describe_synced(&s), "Data kept in this browser: 3 files, 4 MB in a 9 MB file");
    }
}
