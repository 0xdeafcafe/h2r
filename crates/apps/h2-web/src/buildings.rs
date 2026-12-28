//! A level's own buildings, cut out and closed for Studio's Building tool
//! (docs/apps/studio-web/web-editor.md, "Buildings"): what
//! `level_read::chunks` keeps in its cache folder on a computer, one level at
//! a time. The page runs these in a worker of their own, since a level takes
//! minutes, and keeps what comes out in the browser's own storage. It is the
//! visitor's game's geometry, and goes nowhere else.

use std::collections::VecDeque;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

use editor_core::MapSource;
use hostfs::{MemFs, Overlay, ReadOnly};
use level_read::chunks;

use super::answer;
use super::editor::{LevelFile, page_region, path_arg, save};

#[link(wasm_import_module = "h2w")]
unsafe extern "C" {
    /// What the job is at (UTF-8), and how many of how many are done: 0 of 0
    /// while that is not known.
    fn heard(ptr: *const u8, len: u32, done: u32, of: u32);
}

/// Tells the page what the job is at.
pub(super) fn says(doing: &str, done: usize, of: usize) {
    // SAFETY: `doing` is `doing.len()` bytes that the page only reads.
    unsafe { heard(doing.as_ptr(), doing.len() as u32, done as u32, of as u32) }
}

/// The folder the disc's maps are in while a level is cut or a map built.
pub(super) const MAPS: &str = "/maps";

/// The bytes of a read of the page, and how many reads are held. A level is
/// read by small steps, and each ask of the page takes a while of its own.
const BLOCK: u64 = 256 << 10;
const HELD: usize = 64;

/// A file read by whole blocks, the last ones held.
pub(super) struct Blocks {
    file: Box<dyn ReadOnly>,
    held: Mutex<VecDeque<(u64, Vec<u8>)>>,
}

impl Blocks {
    pub(super) fn of(file: impl ReadOnly + 'static) -> Arc<Blocks> {
        Arc::new(Blocks { file: Box::new(file), held: Mutex::default() })
    }
}

impl ReadOnly for Blocks {
    fn size(&self) -> u64 {
        self.file.size()
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let (block, from) = (offset / BLOCK, (offset % BLOCK) as usize);
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        let one = match held.iter().position(|(n, _)| *n == block).and_then(|at| held.remove(at)) {
            Some(one) => one,
            None => {
                let mut bytes = vec![0; BLOCK as usize];
                let mut has = 0;
                while has < bytes.len() {
                    match self.file.read_at(block * BLOCK + has as u64, &mut bytes[has..])? {
                        0 => break,
                        n => has += n,
                    }
                }
                bytes.truncate(has);
                held.truncate(HELD - 1);
                (block, bytes)
            }
        };
        let rest = one.1.get(from..).unwrap_or_default();
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        held.push_front(one);
        Ok(n)
    }
}

/// Runs `job` with the disc whose `files` (a JSON list of `{name, handle,
/// inside?}`) a level is read from: its map and the shared caches.
pub(super) fn with_disc<T>(files: &str, job: impl FnOnce(&MapSource) -> Result<T, String>) -> Result<T, String> {
    let files: Vec<LevelFile> = serde_json::from_str(files).map_err(|e| e.to_string())?;
    let mut disc = Overlay::new(Arc::new(MemFs::new()));
    for f in files {
        disc.add(&Path::new(MAPS).join(&f.name), Blocks::of(page_region(&f)?)).map_err(|e| e.to_string())?;
    }
    hostfs::scoped(Arc::new(disc), || job(&MapSource::Folder(MAPS.into())))
}

/// What the buildings of `level` are kept under (`chunks::cut_key`): `files`
/// is a JSON list of `{name, handle, inside?}` with its map in it. Answers
/// the key.
///
/// # Safety
/// Each pointer and length is from `h2w_alloc`, or the length is 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2w_buildings_key(files_ptr: *const u8, files_len: u32, level_ptr: *const u8, level_len: u32) -> u32 {
    // SAFETY: the caller's contract.
    let (files, level) = unsafe { (path_arg(files_ptr, files_len), path_arg(level_ptr, level_len)) };
    answer(with_disc(&files, |disc| chunks::cut_key(disc, &level).map_err(|e| format!("{e:#}"))))
}

/// Cuts the buildings of `level` out of `files`, as [`h2w_buildings_key`]
/// takes them, into the binary result (`building_chunks::Stock::to_bytes`).
/// `h2w.heard` hears how far it is. Answers `{bytes, buildings}`.
///
/// # Safety
/// Each pointer and length is from `h2w_alloc`, or the length is 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2w_buildings_cut(files_ptr: *const u8, files_len: u32, level_ptr: *const u8, level_len: u32) -> u32 {
    // SAFETY: the caller's contract.
    let (files, level) = unsafe { (path_arg(files_ptr, files_len), path_arg(level_ptr, level_len)) };
    let _ = super::registry();
    answer(with_disc(&files, |disc| {
        let stock = chunks::cut(disc, &level, &|doing, done, of| says(doing, done, of));
        let stock = stock.map_err(|e| format!("{e:#}"))?;
        let bytes = stock.to_bytes().ok_or("the buildings do not write")?;
        let says = serde_json::json!({ "bytes": bytes.len(), "buildings": stock.sources.len() });
        save(bytes);
        Ok(says)
    }))
}
