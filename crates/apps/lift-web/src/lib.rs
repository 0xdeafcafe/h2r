//! The browser's lifter (docs/runtime/web-runtime/web-runtime.md, "In the page"):
//! `wasmgen::lift_xbe` over the visitor's `default.xbe`, with the image's
//! exposed entries, as recomp's analysis exposes them
//! (`guest_layout::points::image_entries`). The game worker
//! (`web/src/halo2/gameWorker.ts`) loads this crate built for
//! `wasm32-unknown-unknown` in a memory of its own, copies the XBE into a
//! block from `h2lift_alloc`, calls `h2lift_run`, and compiles the module
//! bytes it leaves in the result buffer. Owners the backend cannot lower
//! are stubs that stop with `H2SHIM_UNMODELLED` (`wasmgen::Options::lenient`).
//!
//! The module's one import is `env.h2lift_stage(n)`: the lift calls it as
//! each of its stages starts (`wasmgen::LiftStage`, 1 analyse, 2 lift,
//! 3 plan, 4 lower), inside `h2lift_run`, and the worker posts it to the
//! page as the build's stage.

use std::cell::RefCell;

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "env")]
unsafe extern "C" {
    /// The lift's stage `n` (1 to 4) has begun.
    fn h2lift_stage(n: u32);
}

/// Tell the page a stage has begun: `env.h2lift_stage` on wasm32, nothing
/// on the host.
fn stage(s: wasmgen::LiftStage) {
    #[cfg(target_arch = "wasm32")]
    {
        // SAFETY: the worker's import takes a number and returns nothing.
        unsafe { h2lift_stage(s.number()) }
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = s;
}

/// The lift of `xbe`: the module's bytes and a one-line report.
pub fn lift(xbe: &[u8]) -> Result<(Vec<u8>, String), String> {
    let opts = wasmgen::LiftOptions {
        module: wasmgen::Options { lenient: true, ..Default::default() },
        expose: guest_layout::points::image_entries().collect(),
        on_stage: Some(stage),
    };
    let (out, r) = wasmgen::lift_xbe(xbe, &opts)?;
    let report = format!(
        "functions={} lifted={} owners={} entries={} resumes={} stubbed={} bytes={} code={} registry={} largest={} peak_analyse={} peak_lift={} peak_plan={} peak_lower={}",
        r.functions,
        r.lifted,
        r.owners,
        out.registry.entries.len(),
        out.registry.resumes.len(),
        out.stubbed.len(),
        out.bytes.len(),
        out.sizes.code,
        out.sizes.registry,
        out.sizes.largest_body,
        r.analyze_peak_bytes,
        r.lift_peak_bytes,
        r.plan_peak_bytes,
        r.lower_peak_bytes
    );
    Ok((out.bytes, report))
}

thread_local! {
    static RESULT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static REPORT: RefCell<String> = const { RefCell::new(String::new()) };
}

/// A block of `len` bytes for the page to fill; free it with `h2lift_free`.
#[unsafe(no_mangle)]
pub extern "C" fn h2lift_alloc(len: u32) -> *mut u8 {
    Box::into_raw(vec![0u8; len as usize].into_boxed_slice()).cast::<u8>()
}

/// # Safety
/// `ptr` and `len` are a block `h2lift_alloc` returned, freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2lift_free(ptr: *mut u8, len: u32) {
    // SAFETY: the caller's contract; alloc made it as a boxed slice of `len`.
    drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len as usize)) });
}

/// Lift the XBE at `ptr..ptr+len`. Returns 0 with the module's bytes in
/// the result buffer and the report in the report buffer, or 1 with the
/// error in the result buffer.
///
/// # Safety
/// `ptr..ptr+len` is readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2lift_run(ptr: *const u8, len: u32) -> u32 {
    // SAFETY: the caller's contract.
    let xbe = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
    let (code, result, report) = match lift(xbe) {
        Ok((bytes, report)) => (0, bytes, report),
        Err(e) => (1, e.into_bytes(), String::new()),
    };
    RESULT.with(|r| *r.borrow_mut() = result);
    REPORT.with(|r| *r.borrow_mut() = report);
    code
}

#[unsafe(no_mangle)]
pub extern "C" fn h2lift_result_ptr() -> *const u8 {
    RESULT.with(|r| r.borrow().as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn h2lift_result_len() -> u32 {
    RESULT.with(|r| r.borrow().len() as u32)
}

/// Drop the result buffer once the page has copied the module out.
#[unsafe(no_mangle)]
pub extern "C" fn h2lift_result_free() {
    RESULT.with(|r| *r.borrow_mut() = Vec::new());
}

#[unsafe(no_mangle)]
pub extern "C" fn h2lift_report_ptr() -> *const u8 {
    REPORT.with(|r| r.borrow().as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn h2lift_report_len() -> u32 {
    REPORT.with(|r| r.borrow().len() as u32)
}

/// The lifted-module contract the modules this lifter makes follow
/// (`wasmgen_abi::VERSION`, through wasmgen).
#[unsafe(no_mangle)]
pub extern "C" fn h2lift_abi_version() -> u32 {
    wasmgen::ABI_VERSION
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_bad_xbe_is_an_error_not_a_panic() {
        assert!(super::lift(b"not an xbe").is_err());
        let msg = b"nope";
        // SAFETY: a readable four-byte slice.
        assert_eq!(unsafe { super::h2lift_run(msg.as_ptr(), msg.len() as u32) }, 1);
        assert!(super::h2lift_result_len() > 0);
        assert_eq!(super::h2lift_report_len(), 0);
    }
}
