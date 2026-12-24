//! What the page gives the module: the `h2rt` imports. Plain functions, as
//! `h2-web`'s `h2w` imports are, and `read_at` and `file_size` have `h2w`'s
//! shapes so the worker answers both the same way (`FileReaderSync` over
//! the visitor's `File`).
//!
//! A build without feature `draw` takes them as the raw import module
//! `h2rt`, which the worker passes to `WebAssembly.instantiate`. A `draw`
//! build is a wasm-bindgen module (wgpu's WebGPU backend needs the glue),
//! so the same functions are wasm-bindgen imports of the worker's global
//! `h2rt` object (`self.h2rt`), with the same names and arguments: a
//! pointer is a plain number into the module's memory either way. With
//! feature `services` the network's five (`net_*`, `crate::net`) join
//! them; `web/src/halo2/liveNet.ts` answers those.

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

/// The kept data root's two files, each a sync access handle on an origin
/// private file the worker opened before the module asked (`which` 0 is the
/// pack, 1 its index; `crate::data_root`).
#[cfg(all(target_arch = "wasm32", target_os = "unknown", feature = "halo1", not(feature = "draw")))]
#[link(wasm_import_module = "h2rt")]
unsafe extern "C" {
    /// Copy up to `len` bytes at `offset` of file `which` to `ptr`; how many.
    pub(crate) fn pack_read(which: u32, offset: f64, ptr: *mut u8, len: u32) -> u32;
    /// Write `len` bytes at `ptr` to file `which` at `offset`; how many.
    pub(crate) fn pack_write(which: u32, offset: f64, ptr: *const u8, len: u32) -> u32;
    /// File `which`'s size in bytes.
    pub(crate) fn pack_size(which: u32) -> f64;
    /// Cut file `which` to `size` bytes.
    pub(crate) fn pack_truncate(which: u32, size: f64);
    /// Make file `which`'s writes durable.
    pub(crate) fn pack_flush(which: u32);
    /// Import step `step` (`crate::imports::Step`) starts map `done` of
    /// `total` (0 when not known), named by the UTF-8 at `name_ptr`.
    pub(crate) fn import_progress(step: u32, done: u32, total: u32, name_ptr: *const u8, name_len: u32);
}

/// The network's imports (feature `services`, `crate::net`): a request on
/// the module's wire at `ptr` sent with the worker's synchronous
/// `XMLHttpRequest`, its answer's length returned and the answer copied out
/// by `net_http_take`; and the worker's WebSockets by the module's id,
/// whose events come back through `h2rt_net_event` between steps.
#[cfg(all(target_arch = "wasm32", target_os = "unknown", feature = "services", not(feature = "draw")))]
#[link(wasm_import_module = "h2rt")]
unsafe extern "C" {
    /// Send the request at `ptr`; the length of its answer.
    pub(crate) fn net_http(ptr: *const u8, len: u32) -> u32;
    /// Copy the last answer (`len` bytes, as `net_http` said) to `ptr`.
    pub(crate) fn net_http_take(ptr: *mut u8, len: u32);
    /// Open socket `id` to the URL at `ptr`; 0, or 1 when the page refused.
    pub(crate) fn net_ws_open(id: u32, ptr: *const u8, len: u32) -> u32;
    /// Send a message (`kind` 1 binary, 2 text) on `id`; 0, or 1 when the
    /// page's socket refused it.
    pub(crate) fn net_ws_send(id: u32, kind: u32, ptr: *const u8, len: u32) -> u32;
    /// Close socket `id`; the page sends no more of its events.
    pub(crate) fn net_ws_close(id: u32);
    /// Open a WebRTC link `id` with the JSON config at `ptr` (role and ICE
    /// servers); 0, or 1 when the page refused. It is a socket like the
    /// others: `net_ws_send` and `net_ws_close` take it, its events come
    /// through `h2rt_net_event` (docs/live/live-hle/webrtc-peers.md).
    pub(crate) fn net_rtc_open(id: u32, ptr: *const u8, len: u32) -> u32;
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown", feature = "draw"))]
pub(crate) use bindgen::{file_size, log, now_ms, read_at, wall_ms};
#[cfg(all(target_arch = "wasm32", target_os = "unknown", feature = "draw", feature = "halo1"))]
pub(crate) use bindgen::{import_progress, pack_flush, pack_read, pack_size, pack_truncate, pack_write};
#[cfg(all(target_arch = "wasm32", target_os = "unknown", feature = "draw"))]
pub(crate) use bindgen::{net_http, net_http_take, net_rtc_open, net_ws_close, net_ws_open, net_ws_send};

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
        #[cfg(feature = "halo1")]
        #[wasm_bindgen(js_namespace = h2rt, js_name = pack_read)]
        fn page_pack_read(which: u32, offset: f64, ptr: u32, len: u32) -> u32;
        #[cfg(feature = "halo1")]
        #[wasm_bindgen(js_namespace = h2rt, js_name = pack_write)]
        fn page_pack_write(which: u32, offset: f64, ptr: u32, len: u32) -> u32;
        #[cfg(feature = "halo1")]
        #[wasm_bindgen(js_namespace = h2rt, js_name = pack_size)]
        fn page_pack_size(which: u32) -> f64;
        #[cfg(feature = "halo1")]
        #[wasm_bindgen(js_namespace = h2rt, js_name = pack_truncate)]
        fn page_pack_truncate(which: u32, size: f64);
        #[cfg(feature = "halo1")]
        #[wasm_bindgen(js_namespace = h2rt, js_name = pack_flush)]
        fn page_pack_flush(which: u32);
        #[cfg(feature = "halo1")]
        #[wasm_bindgen(js_namespace = h2rt, js_name = import_progress)]
        fn page_import_progress(step: u32, done: u32, total: u32, name_ptr: u32, name_len: u32);
        #[wasm_bindgen(js_namespace = h2rt, js_name = net_http)]
        fn page_net_http(ptr: u32, len: u32) -> u32;
        #[wasm_bindgen(js_namespace = h2rt, js_name = net_http_take)]
        fn page_net_http_take(ptr: u32, len: u32);
        #[wasm_bindgen(js_namespace = h2rt, js_name = net_ws_open)]
        fn page_net_ws_open(id: u32, ptr: u32, len: u32) -> u32;
        #[wasm_bindgen(js_namespace = h2rt, js_name = net_ws_send)]
        fn page_net_ws_send(id: u32, kind: u32, ptr: u32, len: u32) -> u32;
        #[wasm_bindgen(js_namespace = h2rt, js_name = net_ws_close)]
        fn page_net_ws_close(id: u32);
        #[wasm_bindgen(js_namespace = h2rt, js_name = net_rtc_open)]
        fn page_net_rtc_open(id: u32, ptr: u32, len: u32) -> u32;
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

    /// Copy up to `len` bytes at `offset` of data file `which` to `ptr`.
    ///
    /// # Safety
    /// `ptr..ptr+len` is writable.
    #[cfg(feature = "halo1")]
    pub(crate) unsafe fn pack_read(which: u32, offset: f64, ptr: *mut u8, len: u32) -> u32 {
        page_pack_read(which, offset, ptr as u32, len)
    }

    /// Write `len` bytes at `ptr` to data file `which` at `offset`.
    ///
    /// # Safety
    /// `ptr..ptr+len` is readable.
    #[cfg(feature = "halo1")]
    pub(crate) unsafe fn pack_write(which: u32, offset: f64, ptr: *const u8, len: u32) -> u32 {
        page_pack_write(which, offset, ptr as u32, len)
    }

    /// Data file `which`'s size.
    ///
    /// # Safety
    /// None; `unsafe` for the raw import's callers.
    #[cfg(feature = "halo1")]
    pub(crate) unsafe fn pack_size(which: u32) -> f64 {
        page_pack_size(which)
    }

    /// Cut data file `which` to `size` bytes.
    ///
    /// # Safety
    /// None; `unsafe` for the raw import's callers.
    #[cfg(feature = "halo1")]
    pub(crate) unsafe fn pack_truncate(which: u32, size: f64) {
        page_pack_truncate(which, size)
    }

    /// Make data file `which`'s writes durable.
    ///
    /// # Safety
    /// None; `unsafe` for the raw import's callers.
    #[cfg(feature = "halo1")]
    pub(crate) unsafe fn pack_flush(which: u32) {
        page_pack_flush(which)
    }

    /// Import step `step` starts map `done` of `total`.
    ///
    /// # Safety
    /// `name_ptr..name_ptr+name_len` is readable UTF-8.
    #[cfg(feature = "halo1")]
    pub(crate) unsafe fn import_progress(step: u32, done: u32, total: u32, name_ptr: *const u8, name_len: u32) {
        page_import_progress(step, done, total, name_ptr as u32, name_len)
    }

    /// Send the request at `ptr`; the length of its answer.
    ///
    /// # Safety
    /// `ptr..ptr+len` is readable.
    pub(crate) unsafe fn net_http(ptr: *const u8, len: u32) -> u32 {
        page_net_http(ptr as u32, len)
    }

    /// Copy the last answer to `ptr`.
    ///
    /// # Safety
    /// `ptr..ptr+len` is writable.
    pub(crate) unsafe fn net_http_take(ptr: *mut u8, len: u32) {
        page_net_http_take(ptr as u32, len)
    }

    /// Open socket `id` to the URL at `ptr`; 0, or 1 when the page refused.
    ///
    /// # Safety
    /// `ptr..ptr+len` is readable UTF-8.
    pub(crate) unsafe fn net_ws_open(id: u32, ptr: *const u8, len: u32) -> u32 {
        page_net_ws_open(id, ptr as u32, len)
    }

    /// Send a message on `id`; 0, or 1 when the page's socket refused it.
    ///
    /// # Safety
    /// `ptr..ptr+len` is readable.
    pub(crate) unsafe fn net_ws_send(id: u32, kind: u32, ptr: *const u8, len: u32) -> u32 {
        page_net_ws_send(id, kind, ptr as u32, len)
    }

    /// Close socket `id`.
    ///
    /// # Safety
    /// None; `unsafe` for the raw import's callers.
    pub(crate) unsafe fn net_ws_close(id: u32) {
        page_net_ws_close(id)
    }

    /// Open WebRTC link `id` with the JSON config at `ptr`; 0, or 1 when
    /// the page refused.
    ///
    /// # Safety
    /// `ptr..ptr+len` is readable UTF-8.
    pub(crate) unsafe fn net_rtc_open(id: u32, ptr: *const u8, len: u32) -> u32 {
        page_net_rtc_open(id, ptr as u32, len)
    }
}

/// One line of UTF-8 for the console through `log` (the raw import, or the
/// bindgen one in a `draw` build): what every export logs with.
#[cfg(all(target_arch = "wasm32", target_os = "unknown", feature = "machine"))]
pub(crate) fn log_line(line: &str) {
    // SAFETY: a readable UTF-8 slice for the call.
    unsafe { log(line.as_ptr(), line.len() as u32) };
}

/// Import step `step` starts map `done` of `total`, `name` (`import_progress`).
#[cfg(all(target_arch = "wasm32", target_os = "unknown", feature = "halo1"))]
pub(crate) fn progress(step: u32, done: u32, total: u32, name: &str) {
    // SAFETY: a readable UTF-8 slice for the call.
    unsafe { import_progress(step, done, total, name.as_ptr(), name.len() as u32) };
}

/// Each panic's message to the console as `panic: …` before its trap,
/// which says only "unreachable", with the background job it came from
/// when one was running (`background::running`). The page's first entry
/// sets it: `h2rt_gpu` (src/page_gpu.rs) with WebGPU, `h2rt_init`
/// (src/exports.rs) in every worker; the second call replaces it with the
/// same hook.
#[cfg(all(target_arch = "wasm32", target_os = "unknown", feature = "machine"))]
pub(crate) fn log_panics() {
    std::panic::set_hook(Box::new(|info| match background::running() {
        Some(job) => log_line(&format!("panic in background job {job}: {info}")),
        None => log_line(&format!("panic: {info}")),
    }));
}
