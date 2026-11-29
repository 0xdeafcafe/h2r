//! The browser build's Rust half (docs/runtime/web-play.md).
//!
//! The page (`play/`) runs this module in a Web Worker. Files never leave
//! the browser: the page keeps each opened `File` under a handle number and
//! answers this module's reads synchronously with `FileReaderSync`, so the
//! format crates' `Read + Seek` readers work on a 7 GB disc image without
//! loading it. Every export answers with a JSON document in the result
//! buffer (`h2w_result_ptr`, `h2w_result_len`): `{"ok": ...}` or
//! `{"error": "..."}`.
//!
//! No wasm-bindgen: the imports and exports are plain functions, so the
//! build needs only the `wasm32-unknown-unknown` target.

pub mod report;

use serde::Serialize;
use std::io::{self, Read, Seek, SeekFrom};

#[cfg(target_arch = "wasm32")]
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

#[cfg(target_arch = "wasm32")]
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

#[cfg(target_arch = "wasm32")]
fn page_read(handle: u32, pos: u64, buf: &mut [u8]) -> io::Result<u32> {
    // SAFETY: `buf` is writable memory of our own, `buf.len()` bytes long.
    Ok(unsafe { read_at(handle, pos as f64, buf.as_mut_ptr(), buf.len() as u32) })
}

#[cfg(not(target_arch = "wasm32"))]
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
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
unsafe fn arg(ptr: *const u8, len: u32) -> String {
    // SAFETY: the caller's contract.
    String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(ptr, len as usize) }).into_owned()
}

#[cfg(target_arch = "wasm32")]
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
