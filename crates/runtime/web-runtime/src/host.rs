//! What the page gives the module: the `h2rt` imports. No wasm-bindgen:
//! plain functions, as `h2-web`'s `h2w` imports are, and `read_at` and
//! `file_size` have `h2w`'s shapes so the worker answers both the same way
//! (`FileReaderSync` over the visitor's `File`).

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[link(wasm_import_module = "h2rt")]
unsafe extern "C" {
    /// Copy up to `len` bytes at `offset` of the file `handle` to `ptr`;
    /// returns how many were copied (0 at the end).
    pub(crate) fn read_at(handle: u32, offset: f64, ptr: *mut u8, len: u32) -> u32;
    /// The size of the file `handle` in bytes.
    pub(crate) fn file_size(handle: u32) -> f64;
    /// `performance.now()`: milliseconds, monotonic.
    pub(crate) fn now_ms() -> f64;
    /// `Date.now()`: milliseconds since the Unix epoch.
    pub(crate) fn wall_ms() -> f64;
    /// One line of UTF-8 for the console.
    #[cfg_attr(not(feature = "machine"), allow(dead_code))]
    pub(crate) fn log(ptr: *const u8, len: u32);
}
