//! What the page gives the module: the `h2rt` imports. Plain functions, as
//! `h2-web`'s `h2w` imports are, and `read_at` and `file_size` have `h2w`'s
//! shapes so the worker answers both the same way (`FileReaderSync` over
//! the visitor's `File`).
//!
//! A build without feature `draw` takes them as the raw import module
//! `h2rt`, which the worker passes to `WebAssembly.instantiate`. A `draw`
//! build is a wasm-bindgen module (wgpu's WebGPU backend needs the glue),
//! so the same five functions are wasm-bindgen imports of the worker's
//! global `h2rt` object (`self.h2rt`), with the same names and arguments:
//! a pointer is a plain number into the module's memory either way.

#[cfg(all(target_arch = "wasm32", target_os = "unknown", not(feature = "draw")))]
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

#[cfg(all(target_arch = "wasm32", target_os = "unknown", feature = "draw"))]
pub(crate) use bindgen::{file_size, log, now_ms, read_at, wall_ms};

/// The `h2rt` imports through wasm-bindgen (feature `draw`), wrapped in
/// the raw imports' signatures so their callers are the same.
#[cfg(all(target_arch = "wasm32", target_os = "unknown", feature = "draw"))]
mod bindgen {
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_namespace = h2rt, js_name = read_at)]
        fn page_read_at(handle: u32, offset: f64, ptr: u32, len: u32) -> u32;
        #[wasm_bindgen(js_namespace = h2rt, js_name = file_size)]
        fn page_file_size(handle: u32) -> f64;
        #[wasm_bindgen(js_namespace = h2rt, js_name = now_ms)]
        fn page_now_ms() -> f64;
        #[wasm_bindgen(js_namespace = h2rt, js_name = wall_ms)]
        fn page_wall_ms() -> f64;
        #[wasm_bindgen(js_namespace = h2rt, js_name = log)]
        fn page_log(ptr: u32, len: u32);
    }

    /// Copy up to `len` bytes at `offset` of the file `handle` to `ptr`;
    /// returns how many were copied (0 at the end).
    ///
    /// # Safety
    /// `ptr..ptr+len` is writable.
    pub(crate) unsafe fn read_at(handle: u32, offset: f64, ptr: *mut u8, len: u32) -> u32 {
        page_read_at(handle, offset, ptr as u32, len)
    }

    /// The size of the file `handle` in bytes.
    ///
    /// # Safety
    /// None; `unsafe` for the raw import's callers.
    pub(crate) unsafe fn file_size(handle: u32) -> f64 {
        page_file_size(handle)
    }

    /// `performance.now()`: milliseconds, monotonic.
    ///
    /// # Safety
    /// None; `unsafe` for the raw import's callers.
    pub(crate) unsafe fn now_ms() -> f64 {
        page_now_ms()
    }

    /// `Date.now()`: milliseconds since the Unix epoch.
    ///
    /// # Safety
    /// None; `unsafe` for the raw import's callers.
    pub(crate) unsafe fn wall_ms() -> f64 {
        page_wall_ms()
    }

    /// One line of UTF-8 for the console.
    ///
    /// # Safety
    /// `ptr..ptr+len` is readable UTF-8.
    pub(crate) unsafe fn log(ptr: *const u8, len: u32) {
        page_log(ptr as u32, len)
    }
}
