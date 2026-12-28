//! The browser build's Rust half (docs/apps/h2-web/web-play.md).
//!
//! The page (`web/src/halo2/`) runs this module in a Web Worker. Files never leave
//! the browser: the page keeps each opened `File` under a handle number and
//! answers this module's reads synchronously with `FileReaderSync`, so the
//! format crates' `Read + Seek` readers work on a 7 GB disc image without
//! loading it. Every export answers with a JSON document in the result
//! buffer (`h2w_result_ptr`, `h2w_result_len`): `{"ok": ...}` or
//! `{"error": "..."}`.
//!
//! No wasm-bindgen: the imports and exports are plain functions, so the
//! build needs only the `wasm32-unknown-unknown` target. The page imports
//! and the exports that use them are the `module` feature (on by default);
//! Studio's web build takes [`doc`] and [`api`] without them.
//!
//! For Studio in the browser (docs/apps/studio-web/web-editor.md) this module is the
//! disc reader: `h2w_doc_open` loads a map's document and hands the page
//! the byte ranges it read ([`ranges`]), which Studio loads the same
//! document from, and `h2w_doc_save` writes the patched map from the disc
//! with Studio's edits.
//!
//! For a level's scenario document `h2w_scenario_open` does the same with
//! the map and the shared caches beside it ([`scenario`]). What a picture,
//! a model or a sound needs beside those comes by `h2w_files_read` when a
//! screen shows it ([`on_demand`]).
//!
//! The buildings a level has (`buildings`, feature `buildings`, on by
//! default) are cut out of it for Studio's Building tool.
//! The ready-made structures of a level (`structures`, feature `maps`) are cut
//! the same way for its Library.
//!
//! A map of the visitor's own (`made_maps`, feature `maps`, on by default) is
//! built over the disc for Studio's New scenario, and built again as it is
//! changed. A package (`package_build`, the same feature) is built on one level
//! of the disc at a time.
//!
//! For Studio's Index of every level `h2w_tag_list` reads what tags one map
//! holds and which of them each names ([`tag_lists`]).
//!
//! The boot load (`boot`, feature `boot`, on by default) runs the game's
//! asset loads for the main menu over the page's files, one step per
//! `h2w_boot_step`.
//!
//! The intro movie ([`movie`], feature `movie`, on by default) decodes the
//! disc's own Bink file one frame per `h2w_movie_next`, for the page to play
//! on the room's TV while the game comes up.

pub mod api;
#[cfg(all(target_arch = "wasm32", feature = "module", feature = "buildings"))]
mod buildings;
#[cfg(feature = "boot")]
pub mod boot;
pub mod doc;
#[cfg(feature = "maps")]
mod level_glb;
#[cfg(feature = "maps")]
pub mod firefight_maps;
#[cfg(feature = "maps")]
pub mod forge_jobs;
#[cfg(feature = "maps")]
pub mod forge_maps;
#[cfg(feature = "maps")]
pub mod made_maps;
#[cfg(feature = "maps")]
pub mod forge_variant;
#[cfg(all(target_arch = "wasm32", feature = "module", feature = "maps"))]
mod map_exports;
#[cfg(feature = "maps")]
pub mod package_build;
#[cfg(all(target_arch = "wasm32", feature = "module", feature = "maps"))]
mod palettes;
#[cfg(feature = "maps")]
pub mod pictures;
#[cfg(feature = "movie")]
pub mod movie;
#[cfg(feature = "module")]
pub mod music;
#[cfg(feature = "scenario")]
pub mod on_demand;
pub mod ranges;
pub mod report;
#[cfg(feature = "scenario")]
pub mod scenario;
pub mod tag_lists;
#[cfg(all(target_arch = "wasm32", feature = "module", feature = "maps"))]
mod structures;
#[cfg(feature = "maps")]
pub mod values;
#[cfg(feature = "maps")]
pub mod xbox;

// The page calls the module's own installer; a test binary needs one too.
#[cfg(test)]
tag_defs_data::install_for_tests!();

use serde::Serialize;
use std::io::{self, Read, Seek, SeekFrom};

#[cfg(all(target_arch = "wasm32", feature = "module"))]
#[link(wasm_import_module = "h2w")]
unsafe extern "C" {
    /// Copy up to `len` bytes at `offset` of the file `handle` to `ptr`;
    /// returns how many were copied (0 at the end).
    fn read_at(handle: u32, offset: f64, ptr: *mut u8, len: u32) -> u32;
    /// The size of the file `handle` in bytes.
    fn file_size(handle: u32) -> f64;
}

/// A file the page holds, read through the page.
#[derive(Clone, Copy)]
pub struct PageFile {
    handle: u32,
    pos: u64,
    len: u64,
}

#[cfg(all(target_arch = "wasm32", feature = "module"))]
impl PageFile {
    fn new(handle: u32) -> Self {
        // SAFETY: a plain import with no pointers.
        let len = unsafe { file_size(handle) } as u64;
        Self { handle, pos: 0, len }
    }
}

impl Read for PageFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len || buf.is_empty() {
            return Ok(0);
        }
        let want = buf.len().min((self.len - self.pos) as usize).min(u32::MAX as usize);
        let got = page_read(self.handle, self.pos, &mut buf[..want])?;
        self.pos += u64::from(got);
        Ok(got as usize)
    }
}

#[cfg(all(target_arch = "wasm32", feature = "module"))]
fn page_read(handle: u32, pos: u64, buf: &mut [u8]) -> io::Result<u32> {
    // SAFETY: `buf` is writable memory of our own, `buf.len()` bytes long.
    Ok(unsafe { read_at(handle, pos as f64, buf.as_mut_ptr(), buf.len() as u32) })
}

#[cfg(not(all(target_arch = "wasm32", feature = "module")))]
fn page_read(_handle: u32, _pos: u64, _buf: &mut [u8]) -> io::Result<u32> {
    Err(io::Error::other("page files exist only in the browser"))
}

impl Seek for PageFile {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let next = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => self.len.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = next.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek before the start"))?;
        Ok(self.pos)
    }
}

static mut RESULT: Vec<u8> = Vec::new();

/// `{"ok": value}` or `{"error": message}` into the result buffer.
#[cfg_attr(not(all(target_arch = "wasm32", feature = "module")), allow(dead_code))]
fn answer<T: Serialize>(r: Result<T, String>) -> u32 {
    #[derive(Serialize)]
    #[serde(rename_all = "lowercase")]
    enum Answer<T> {
        Ok(T),
        Error(String),
    }
    let (doc, code) = match r {
        Ok(v) => (Answer::Ok(v), 0),
        Err(e) => (Answer::Error(e), 1),
    };
    let bytes = serde_json::to_vec(&doc).unwrap_or_else(|e| format!("{{\"error\":\"json: {e}\"}}").into_bytes());
    // SAFETY: the module runs on one thread, and the page copies the result
    // out before it calls again.
    unsafe { *std::ptr::addr_of_mut!(RESULT) = bytes };
    code
}

#[unsafe(no_mangle)]
pub extern "C" fn h2w_result_ptr() -> *const u8 {
    // SAFETY: as in `answer`.
    unsafe { (*std::ptr::addr_of!(RESULT)).as_ptr() }
}

#[unsafe(no_mangle)]
pub extern "C" fn h2w_result_len() -> u32 {
    // SAFETY: as in `answer`.
    unsafe { (*std::ptr::addr_of!(RESULT)).len() as u32 }
}

/// Allocate `len` bytes for the page to write a string into.
#[unsafe(no_mangle)]
pub extern "C" fn h2w_alloc(len: u32) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len as usize);
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// Free what `h2w_alloc(len)` returned.
///
/// # Safety
/// `ptr` came from `h2w_alloc(len)` and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2w_free(ptr: *mut u8, len: u32) {
    // SAFETY: the caller's contract.
    drop(unsafe { Vec::from_raw_parts(ptr, 0, len as usize) });
}

/// # Safety
/// `ptr..ptr+len` is memory from `h2w_alloc`, holding UTF-8.
#[cfg_attr(not(all(target_arch = "wasm32", feature = "module")), allow(dead_code))]
unsafe fn arg(ptr: *const u8, len: u32) -> String {
    // SAFETY: the caller's contract.
    String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(ptr, len as usize) }).into_owned()
}

/// The field registry, with the tag definitions installed: this module is
/// its own binary, so it hands them over (`tags::defs::install`).
pub fn registry() -> &'static tags::registry::Registry {
    tags::defs::install(tag_defs_data::FILES);
    tags::registry::Registry::builtin()
}

/// The web editor's document for the map in `reader` at `base`, `len`
/// bytes long, through the built-in field registry.
pub fn doc_open<R: Read + Seek>(reader: R, base: u64, len: u64) -> Result<doc::WebDoc, String> {
    let mut map = map::Map::from_region(reader, base, len).map_err(|e| e.to_string())?;
    doc::WebDoc::load(&mut map, registry()).map_err(|e| e.to_string())
}

#[cfg(all(target_arch = "wasm32", feature = "module"))]
mod editor {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        /// Binary result (a map's ranges, a saved map, an extracted cue),
        /// until the page copies it.
        static SAVED: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    }

    /// The region of the map: the loose map `handle` when `path` is
    /// empty, otherwise the map at `path` inside the disc image `handle`.
    fn region(handle: u32, path: &str) -> Result<(u64, u64), String> {
        let f = PageFile::new(handle);
        if path.is_empty() { Ok((0, f.len)) } else { report::iso_file(f, path) }
    }

    /// The string at `ptr..+len` from `h2w_alloc`, or "" when `len` is 0.
    ///
    /// # Safety
    /// As `arg`'s, when `len` is not 0.
    pub(super) unsafe fn path_arg(ptr: *const u8, len: u32) -> String {
        // SAFETY: the caller's contract.
        if len == 0 { String::new() } else { unsafe { arg(ptr, len) } }
    }

    /// Open a map for Studio (docs/apps/studio-web/web-editor.md, "How files get
    /// in"): load its document here over a recorder and put the ranges it
    /// read in the binary result (`ranges::Ranges::encode`), which the
    /// page hands to Studio. Answers `{name, scenario, tags, held, map}`.
    /// Nothing is kept here.
    ///
    /// # Safety
    /// `path_ptr..+path_len` is from `h2w_alloc` (or `path_len` is 0).
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn h2w_doc_open(handle: u32, path_ptr: *const u8, path_len: u32) -> u32 {
        // SAFETY: the caller's contract.
        let path = unsafe { path_arg(path_ptr, path_len) };
        answer((|| -> Result<serde_json::Value, String> {
            let (base, len) = region(handle, &path)?;
            let (doc, ranges) =
                ranges::record(PageFile::new(handle), base, len, registry())?;
            let held = ranges.held();
            SAVED.with_borrow_mut(|s| *s = ranges.encode());
            Ok(serde_json::json!({
                "name": doc.name,
                "scenario": doc.scenario_path,
                "tags": doc.tags().len(),
                "held": held,
                "map": len,
            }))
        })())
    }

    /// What the list of a map's tags is kept under (`tag_lists::key`): the
    /// map as `h2w_doc_open` names it. Answers the key.
    ///
    /// # Safety
    /// `path_ptr..+path_len` is from `h2w_alloc` (or `path_len` is 0).
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn h2w_tag_list_key(handle: u32, path_ptr: *const u8, path_len: u32) -> u32 {
        // SAFETY: the caller's contract.
        let path = unsafe { path_arg(path_ptr, path_len) };
        answer(region(handle, &path).and_then(|(base, len)| tag_lists::key(PageFile::new(handle), base, len)))
    }

    /// The tags of a map and what each names (`tag_lists::MapTags::encode`)
    /// into the binary result: the map as `h2w_doc_open` names it. Answers
    /// how many there are.
    ///
    /// # Safety
    /// `path_ptr..+path_len` is from `h2w_alloc` (or `path_len` is 0).
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn h2w_tag_list(handle: u32, path_ptr: *const u8, path_len: u32) -> u32 {
        // SAFETY: the caller's contract.
        let path = unsafe { path_arg(path_ptr, path_len) };
        answer((|| -> Result<usize, String> {
            let (base, len) = region(handle, &path)?;
            let mut map = map::Map::from_region(PageFile::new(handle), base, len).map_err(|e| e.to_string())?;
            let list = tag_lists::read(&mut map, registry()).map_err(|e| e.to_string())?;
            SAVED.with_borrow_mut(|s| *s = list.encode());
            Ok(list.tags.len())
        })())
    }

    /// One file of a level: its name, and where it is as `region` takes it.
    #[cfg(feature = "scenario")]
    #[derive(serde::Deserialize)]
    pub(super) struct LevelFile {
        pub(super) name: String,
        handle: u32,
        #[serde(default)]
        inside: String,
    }

    /// A region of a page file, as a file of its own.
    #[cfg(feature = "scenario")]
    pub(super) struct PageRegion {
        handle: u32,
        base: u64,
        len: u64,
    }

    #[cfg(feature = "scenario")]
    impl PageRegion {
        /// Where it starts in the page's file.
        #[cfg(feature = "maps")]
        pub(super) fn begins(&self) -> u64 {
            self.base
        }
    }

    #[cfg(feature = "scenario")]
    impl hostfs::ReadOnly for PageRegion {
        fn size(&self) -> u64 {
            self.len
        }
        fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            let want = self.len.saturating_sub(offset).min(buf.len() as u64) as usize;
            if want == 0 {
                return Ok(0);
            }
            page_read(self.handle, self.base + offset, &mut buf[..want]).map(|n| n as usize)
        }
    }

    /// The bytes of `f`.
    #[cfg(feature = "scenario")]
    pub(super) fn page_region(f: &LevelFile) -> Result<PageRegion, String> {
        let (base, len) = region(f.handle, &f.inside)?;
        Ok(PageRegion { handle: f.handle, base, len })
    }

    /// `tag_lists::key` of the map as `h2w_doc_open` names it.
    #[cfg(feature = "maps")]
    pub(super) fn page_region_key(handle: u32, path: &str) -> Result<String, String> {
        region(handle, path).and_then(|(base, len)| tag_lists::key(PageFile::new(handle), base, len))
    }

    /// The map as `h2w_doc_open` names it, to be read.
    #[cfg(feature = "maps")]
    pub(super) fn page_map(handle: u32, path: &str) -> Result<map::Map<PageFile>, String> {
        let (base, len) = region(handle, path)?;
        map::Map::from_region(PageFile::new(handle), base, len).map_err(|e| e.to_string())
    }

    /// Makes `bytes` the binary result.
    #[cfg(feature = "buildings")]
    pub(super) fn save(bytes: Vec<u8>) {
        SAVED.with_borrow_mut(|s| *s = bytes);
    }

    /// Open a level's scenario document for Studio: `files` is a JSON list
    /// of `{name, handle, inside?}`, the level first and then the shared
    /// caches of its disc. What was read of each goes in the binary result
    /// (`scenario::encode`); answers `{placements, triangles, held}`.
    /// Nothing is kept here.
    ///
    /// # Safety
    /// `files_ptr..+files_len` is from `h2w_alloc`.
    #[cfg(feature = "scenario")]
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn h2w_scenario_open(files_ptr: *const u8, files_len: u32) -> u32 {
        // SAFETY: the caller's contract.
        let files = unsafe { path_arg(files_ptr, files_len) };
        answer((|| -> Result<scenario::Summary, String> {
            let files: Vec<LevelFile> = serde_json::from_str(&files).map_err(|e| e.to_string())?;
            let mut open = Vec::new();
            for f in files {
                let file: std::sync::Arc<dyn hostfs::ReadOnly> = std::sync::Arc::new(page_region(&f)?);
                open.push((f.name, file));
            }
            let (summary, ranges) = scenario::record(open, registry())?;
            SAVED.with_borrow_mut(|s| *s = scenario::encode(&ranges));
            Ok(summary)
        })())
    }

    /// Parts of a level's files for Studio: `files` is a JSON list of
    /// `{name, handle, inside?, runs}`, each run an offset and a length.
    /// Their bytes go in the binary result (`on_demand::read_parts`);
    /// answers how many the buffer has. Nothing is kept here.
    ///
    /// # Safety
    /// `files_ptr..+files_len` is from `h2w_alloc`.
    #[cfg(feature = "scenario")]
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn h2w_files_read(files_ptr: *const u8, files_len: u32) -> u32 {
        #[derive(serde::Deserialize)]
        struct Part {
            #[serde(flatten)]
            file: LevelFile,
            runs: Vec<(u64, u64)>,
        }
        // SAFETY: the caller's contract.
        let files = unsafe { path_arg(files_ptr, files_len) };
        answer((|| -> Result<usize, String> {
            let files: Vec<Part> = serde_json::from_str(&files).map_err(|e| e.to_string())?;
            let mut open = Vec::new();
            for Part { file: f, runs } in files {
                let file: std::sync::Arc<dyn hostfs::ReadOnly> = std::sync::Arc::new(page_region(&f)?);
                open.push((f.name, file, runs));
            }
            let bytes = on_demand::read_parts(open)?;
            let held = bytes.len();
            SAVED.with_borrow_mut(|s| *s = bytes);
            Ok(held)
        })())
    }

    /// Read the retail ASF for one cue into the binary result buffer. The
    /// handle is either mainmenu.map itself or the ISO containing it.
    #[unsafe(no_mangle)]
    pub extern "C" fn h2w_menu_music(handle: u32, iso: u32, looping: u32, permutation: u32) -> u32 {
        answer((|| -> Result<(), String> {
            let file = PageFile::new(handle);
            let (base, length) = if iso == 0 {
                (0, file.len)
            } else {
                report::iso_file(file, "/maps/mainmenu.map")?
            };
            let bytes = music::encoded(file, base, length, looping != 0, permutation as usize)?;
            SAVED.with_borrow_mut(|s| *s = bytes);
            Ok(())
        })())
    }

    /// Write the map `h2w_doc_open` named, with Studio's changes (a level's,
    /// `scenario::save_carried`, or `ranges::encode_patches`) written into
    /// it, into the binary result; answers `{bytes}`. The source is read again
    /// through the page; nothing else changes.
    ///
    /// # Safety
    /// `path_ptr..+path_len` (or `path_len` 0) and `patch_ptr..+patch_len`
    /// are from `h2w_alloc`.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn h2w_doc_save(
        handle: u32,
        path_ptr: *const u8,
        path_len: u32,
        patch_ptr: *const u8,
        patch_len: u32,
    ) -> u32 {
        // SAFETY: the caller's contract.
        let path = unsafe { path_arg(path_ptr, path_len) };
        // SAFETY: the caller's contract.
        let patches = unsafe { std::slice::from_raw_parts(patch_ptr, patch_len as usize) };
        answer((|| -> Result<serde_json::Value, String> {
            let (base, len) = region(handle, &path)?;
            let mut map = map::Map::from_region(PageFile::new(handle), base, len).map_err(|e| e.to_string())?;
            let mut out = std::io::Cursor::new(Vec::new());
            // A level's changes, or the tag editor's alone.
            #[cfg(feature = "scenario")]
            let carried = scenario::save_carried(&mut map, patches, &mut out);
            #[cfg(not(feature = "scenario"))]
            let carried: Option<Result<u64, String>> = None;
            let n = match carried {
                Some(written) => written?,
                None => ranges::save_patched(&mut map, &ranges::decode_patches(patches)?, &mut out)?,
            };
            #[cfg(feature = "maps")]
            content::disc_mark::check(
                std::path::Path::new(&path).file_name().and_then(|name| name.to_str()).unwrap_or("The map"),
                out.get_ref(),
                content::disc_mark::Way::Export,
            ).map_err(|why| why.to_string())?;
            SAVED.with_borrow_mut(|s| *s = out.into_inner());
            Ok(serde_json::json!({ "bytes": n }))
        })())
    }

    /// The whole map at `path` of the file `handle` (`region`).
    #[cfg(feature = "scenario")]
    fn whole(handle: u32, path: &str) -> Result<Vec<u8>, String> {
        let (base, len) = region(handle, path)?;
        let mut map = vec![0; len as usize];
        let mut at = 0;
        while at < map.len() {
            match page_read(handle, base + at as u64, &mut map[at..]).map_err(|e| e.to_string())? {
                0 => return Err("the map is cut short".into()),
                n => at += n as usize,
            }
        }
        Ok(map)
    }

    /// The map `h2w_doc_open` named with a package's patch of it laid over
    /// it (`scenario::lay`), into the binary result, for the page to hold as
    /// a file of its own and open in the map's place. `sum` is the SHA-256
    /// the package has of the map. Answers `{bytes}`.
    ///
    /// # Safety
    /// Each pointer and length is from `h2w_alloc`, or the length is 0.
    #[cfg(feature = "scenario")]
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn h2w_doc_lay(
        handle: u32,
        path_ptr: *const u8,
        path_len: u32,
        sum_ptr: *const u8,
        sum_len: u32,
        patch_ptr: *const u8,
        patch_len: u32,
    ) -> u32 {
        // SAFETY: the caller's contract.
        let (path, sum) = unsafe { (path_arg(path_ptr, path_len), path_arg(sum_ptr, sum_len)) };
        // SAFETY: the caller's contract.
        let patch = unsafe { std::slice::from_raw_parts(patch_ptr, patch_len as usize) };
        answer((|| -> Result<serde_json::Value, String> {
            let laid = scenario::lay(whole(handle, &path)?, &sum, patch)?;
            let bytes = laid.len();
            SAVED.with_borrow_mut(|s| *s = laid);
            Ok(serde_json::json!({ "bytes": bytes }))
        })())
    }

    /// The patch from the map `h2w_doc_open` named to itself with Studio's
    /// changes in it (`scenario::patch`), into the binary result. `over` is
    /// the file the changes were made to when a patch was laid over the map
    /// (`h2w_doc_lay`), and 0 when none was. `text` is the patch's
    /// description. Answers `{sha256, bytes}`. The map is read whole here,
    /// and given up with the answer.
    ///
    /// # Safety
    /// Each pointer and length is from `h2w_alloc`, or the length is 0.
    #[cfg(feature = "scenario")]
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn h2w_doc_patch(
        handle: u32,
        path_ptr: *const u8,
        path_len: u32,
        over: u32,
        text_ptr: *const u8,
        text_len: u32,
        changes_ptr: *const u8,
        changes_len: u32,
    ) -> u32 {
        // SAFETY: the caller's contract.
        let (path, text) = unsafe { (path_arg(path_ptr, path_len), path_arg(text_ptr, text_len)) };
        // SAFETY: the caller's contract.
        let changes = unsafe { std::slice::from_raw_parts(changes_ptr, changes_len as usize) };
        answer((|| -> Result<scenario::Patched, String> {
            let (map, edited) = if over == 0 {
                let map = whole(handle, &path)?;
                let edited = scenario::edited(&map, changes)?;
                (map, edited)
            } else {
                // The laid one is given up before the disc's is read.
                let edited = scenario::edited(&whole(over, "")?, changes)?;
                (whole(handle, &path)?, edited)
            };
            let (patched, patch) = scenario::patch(&map, &edited, &text);
            SAVED.with_borrow_mut(|s| *s = patch);
            Ok(patched)
        })())
    }

    /// The SHA-256 of the map `h2w_doc_open` named (`scenario::sum`).
    /// Answers `{sha256}`. The map is read whole here, and given up with the
    /// answer.
    ///
    /// # Safety
    /// The pointer and length are from `h2w_alloc`, or the length is 0.
    #[cfg(feature = "scenario")]
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn h2w_doc_sum(handle: u32, path_ptr: *const u8, path_len: u32) -> u32 {
        // SAFETY: the caller's contract.
        let path = unsafe { path_arg(path_ptr, path_len) };
        answer(whole(handle, &path).map(|map| scenario::sum(&map)))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn h2w_saved_ptr() -> *const u8 {
        SAVED.with_borrow(|s| s.as_ptr())
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn h2w_saved_len() -> u32 {
        SAVED.with_borrow(|s| s.len() as u32)
    }

    /// Drop the binary result once the page has it.
    #[unsafe(no_mangle)]
    pub extern "C" fn h2w_saved_free() {
        SAVED.with_borrow_mut(|s| *s = Vec::new());
    }
}

#[cfg(all(target_arch = "wasm32", feature = "module"))]
mod exports {
    use super::*;

    /// The report on the disc image `handle`.
    #[unsafe(no_mangle)]
    pub extern "C" fn h2w_inspect_iso(handle: u32) -> u32 {
        answer(report::iso(|| PageFile::new(handle)))
    }

    /// The disc image `handle`'s files, executable and maps still to read.
    #[unsafe(no_mangle)]
    pub extern "C" fn h2w_iso_list(handle: u32) -> u32 {
        answer(report::iso_list(PageFile::new(handle)))
    }

    /// What the disc image `handle` is (`report::IsoLayout`).
    #[unsafe(no_mangle)]
    pub extern "C" fn h2w_iso_identify(handle: u32) -> u32 {
        answer(Ok::<_, String>(report::iso_identify(PageFile::new(handle))))
    }

    /// The map at `path` inside the disc image `handle`.
    ///
    /// # Safety
    /// `path_ptr..+path_len` is from `h2w_alloc`.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn h2w_iso_map(handle: u32, path_ptr: *const u8, path_len: u32) -> u32 {
        // SAFETY: the caller's contract.
        let path = unsafe { arg(path_ptr, path_len) };
        answer(report::iso_map(|| PageFile::new(handle), &path))
    }

    /// The report on the loose XBE `handle`, named `path`.
    ///
    /// # Safety
    /// `path_ptr..+path_len` is from `h2w_alloc`.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn h2w_inspect_xbe(handle: u32, path_ptr: *const u8, path_len: u32) -> u32 {
        // SAFETY: the caller's contract.
        let path = unsafe { arg(path_ptr, path_len) };
        let mut f = PageFile::new(handle);
        let mut data = Vec::new();
        answer(f.read_to_end(&mut data).map_err(|e| e.to_string()).and_then(|_| report::xbe(&path, &data)))
    }

    /// The report on the loose map `handle`, named `path`.
    ///
    /// # Safety
    /// `path_ptr..+path_len` is from `h2w_alloc`.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn h2w_inspect_map(handle: u32, path_ptr: *const u8, path_len: u32) -> u32 {
        // SAFETY: the caller's contract.
        let path = unsafe { arg(path_ptr, path_len) };
        let f = PageFile::new(handle);
        answer(report::map(&path, f, 0, f.len))
    }

    /// Every tag of a map: the loose map `handle` when `path_len` is 0,
    /// otherwise the map at `path` inside the disc image `handle`.
    ///
    /// # Safety
    /// `path_ptr..+path_len` is from `h2w_alloc` (or `path_len` is 0).
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn h2w_map_tags(handle: u32, path_ptr: *const u8, path_len: u32) -> u32 {
        let f = PageFile::new(handle);
        if path_len == 0 {
            return answer(report::map_tags(f, 0, f.len));
        }
        // SAFETY: the caller's contract.
        let path = unsafe { arg(path_ptr, path_len) };
        answer(report::iso_file(f, &path).and_then(|(base, len)| report::map_tags(PageFile::new(handle), base, len)))
    }
}

/// The boot load's exports (docs/apps/h2-web/web-play.md, "The boot load"): begin
/// over the page's files, then one stage's unit of work per step.
#[cfg(all(target_arch = "wasm32", feature = "module", feature = "boot"))]
mod boot_exports {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static BOOT: RefCell<Option<boot::Boot<PageFile>>> = const { RefCell::new(None) };
    }

    /// A file the page holds, as the load reads it: the loose file, or the
    /// entry at `inside` of the disc image.
    fn part(p: &boot::Place, fallback: &str) -> Result<boot::Part<PageFile>, String> {
        let f = PageFile::new(p.handle);
        let (base, length) = match p.inside.as_deref() {
            Some(path) if !path.is_empty() => report::iso_file(f, path)?,
            _ => (0, f.len),
        };
        let name = match p.name.is_empty() {
            false => p.name.clone(),
            true => p.inside.as_deref().and_then(|s| s.rsplit('/').next()).unwrap_or(fallback).to_owned(),
        };
        Ok(boot::Part { name, reader: PageFile::new(p.handle), base, length })
    }

    /// What `h2w_boot_begin` answers: the stages it will run and what it
    /// was given.
    #[derive(Serialize)]
    struct Plan {
        stages: Vec<boot::Stage>,
        shared: bool,
        single_player_shared: bool,
        fonts: Vec<String>,
    }

    /// Begin a boot load: `{"mainmenu", "shared", "single_player_shared",
    /// "fonts", "fonts_in"}` (`boot::Spec`). Drops a load begun before. An
    /// optional map that is not found is left out; its step says so.
    ///
    /// # Safety
    /// `ptr..+len` is from `h2w_alloc`.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn h2w_boot_begin(ptr: *const u8, len: u32) -> u32 {
        // SAFETY: the caller's contract.
        let text = unsafe { arg(ptr, len) };
        BOOT.with_borrow_mut(|b| *b = None);
        answer((|| -> Result<Plan, String> {
            let spec: boot::Spec = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            let mainmenu = part(&spec.mainmenu, "mainmenu.map")?;
            let optional = |p: &Option<boot::Place>, n: &str| p.as_ref().and_then(|p| part(p, n).ok());
            let shared = optional(&spec.shared, "shared.map");
            let single_player_shared = optional(&spec.single_player_shared, "single_player_shared.map");
            let mut fonts = spec.fonts.iter().map(|p| part(p, "font")).collect::<Result<Vec<_>, _>>()?;
            if let Some(image) = spec.fonts_in {
                fonts.extend(boot::image_fonts(PageFile::new(image))?);
            }
            let plan = Plan {
                stages: boot::STAGES.to_vec(),
                shared: shared.is_some(),
                single_player_shared: single_player_shared.is_some(),
                fonts: fonts.iter().map(|f| f.name.clone()).collect(),
            };
            let sources = boot::Sources { mainmenu, shared, single_player_shared, fonts };
            BOOT.with_borrow_mut(|b| *b = Some(boot::Boot::new(sources)));
            Ok(plan)
        })())
    }

    /// One unit of the boot load: `boot::Progress`.
    #[unsafe(no_mangle)]
    pub extern "C" fn h2w_boot_step() -> u32 {
        answer(BOOT.with_borrow_mut(|b| b.as_mut().ok_or_else(|| "no boot load begun".to_owned())?.step()))
    }

    /// What the boot load has read so far: `boot::Summary`.
    #[unsafe(no_mangle)]
    pub extern "C" fn h2w_boot_summary() -> u32 {
        answer(BOOT.with_borrow(|b| b.as_ref().map(boot::Boot::summary).ok_or_else(|| "no boot load begun".to_owned())))
    }

    /// Drop the boot load and what it holds.
    #[unsafe(no_mangle)]
    pub extern "C" fn h2w_boot_end() -> u32 {
        BOOT.with_borrow_mut(|b| *b = None);
        answer::<()>(Ok(()))
    }
}

/// The intro movie's exports (docs/apps/h2-web/web-play.md, "The intro movie"):
/// open a Bink file the page holds, then one decoded frame per call, its
/// picture and sound left in buffers the page copies out of.
#[cfg(all(target_arch = "wasm32", feature = "module", feature = "movie"))]
mod movie_exports {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static MOVIE: RefCell<Option<movie::Movie<movie::Region<PageFile>>>> = const { RefCell::new(None) };
    }

    /// Open a movie: the loose file `handle` when `path_len` is 0, otherwise
    /// the file at `path` inside the disc image `handle`. Answers
    /// `movie::Info`. Drops the movie open before.
    ///
    /// # Safety
    /// `path_ptr..+path_len` is from `h2w_alloc` (or `path_len` is 0).
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn h2w_movie_open(handle: u32, path_ptr: *const u8, path_len: u32) -> u32 {
        MOVIE.with_borrow_mut(|m| *m = None);
        let f = PageFile::new(handle);
        let opened = if path_len == 0 {
            movie::Movie::open(movie::Region::new(f, 0, f.len), "movie")
        } else {
            // SAFETY: the caller's contract.
            let path = unsafe { arg(path_ptr, path_len) };
            movie::open_in_iso(f, &path)
        };
        answer(opened.map(|m| {
            let info = m.info().clone();
            MOVIE.with_borrow_mut(|o| *o = Some(m));
            info
        }))
    }

    /// Decode the open movie's next frame: answers true with its picture
    /// (`h2w_movie_pixels_*`, RGBA8) and sound (`h2w_movie_audio_*`,
    /// interleaved i16 samples) in the buffers, false once it has ended.
    #[unsafe(no_mangle)]
    pub extern "C" fn h2w_movie_next() -> u32 {
        answer(MOVIE.with_borrow_mut(|m| m.as_mut().ok_or_else(|| "no movie is open".to_owned())?.step()))
    }

    fn with<T>(f: impl FnOnce(&movie::Movie<movie::Region<PageFile>>) -> T, none: T) -> T {
        MOVIE.with_borrow(|m| m.as_ref().map_or(none, f))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn h2w_movie_pixels_ptr() -> *const u8 {
        with(|m| m.pixels().as_ptr(), std::ptr::null())
    }

    /// Bytes.
    #[unsafe(no_mangle)]
    pub extern "C" fn h2w_movie_pixels_len() -> u32 {
        with(|m| m.pixels().len() as u32, 0)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn h2w_movie_audio_ptr() -> *const i16 {
        with(|m| m.audio().as_ptr(), std::ptr::null())
    }

    /// Samples (all channels'), not bytes.
    #[unsafe(no_mangle)]
    pub extern "C" fn h2w_movie_audio_len() -> u32 {
        with(|m| m.audio().len() as u32, 0)
    }

    /// Drop the open movie and its buffers.
    #[unsafe(no_mangle)]
    pub extern "C" fn h2w_movie_close() -> u32 {
        MOVIE.with_borrow_mut(|m| *m = None);
        answer::<()>(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_tagged_json() {
        answer::<u32>(Ok(7));
        let ok = unsafe { std::slice::from_raw_parts(h2w_result_ptr(), h2w_result_len() as usize) };
        assert_eq!(ok, br#"{"ok":7}"#);
        answer::<u32>(Err("no".into()));
        let err = unsafe { std::slice::from_raw_parts(h2w_result_ptr(), h2w_result_len() as usize) };
        assert_eq!(err, br#"{"error":"no"}"#);
    }

    #[test]
    fn page_files_seek_within_bounds() {
        let mut f = PageFile { handle: 0, pos: 0, len: 10 };
        assert_eq!(f.seek(SeekFrom::End(-2)).unwrap(), 8);
        assert_eq!(f.seek(SeekFrom::Current(1)).unwrap(), 9);
        assert!(f.seek(SeekFrom::Current(-20)).is_err());
    }
}
