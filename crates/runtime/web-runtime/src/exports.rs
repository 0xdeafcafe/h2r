//! The page's entry points (wasm32 only). The worker:
//!
//! 1. instantiates this module with the `h2rt` imports (src/host.rs);
//! 2. reads `h2rt_imports()` (`h2rt_import_count()` `u32` table indices,
//!    in [`crate::abi`] slot order) and instantiates the lifted module
//!    against this module's memory and function table with them, putting
//!    the lifted handlers in the table (grown);
//! 3. copies the module table, the options string and any saved hard disk
//!    into blocks from `h2rt_alloc`, and calls `h2rt_init`;
//! 4. calls `h2rt_step()` once per animation frame while it returns a
//!    runnable code ([`crate::frame::StepOutcome::code`]), reading
//!    `h2rt_result_ptr/len` (one UTF-8 line: the step report) and, when
//!    `h2rt_saves()` is nonzero, the saved hard disk from the same result
//!    buffer, to keep in OPFS.
//!
//! Errors are a nonzero return with the message in the result buffer and
//! on the console (`h2rt.log`).

use crate::clock::PageClock;
use crate::disc::PageDisc;
use crate::machine::{WebMachine, import_table};
use crate::options::Options;
use crate::table::ModuleTable;
use std::cell::RefCell;

thread_local! {
    static MACHINE: RefCell<Option<WebMachine>> = const { RefCell::new(None) };
    static RESULT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static IMPORTS: [u32; crate::abi::SLOTS] = import_table().map(|f| f as u32);
}

fn log(line: &str) {
    // SAFETY: a readable UTF-8 slice for the call.
    unsafe { crate::host::log(line.as_ptr(), line.len() as u32) };
}

fn set_result(bytes: Vec<u8>) {
    RESULT.with(|r| *r.borrow_mut() = bytes);
}

fn fail(message: String) -> u32 {
    log(&message);
    set_result(message.into_bytes());
    1
}

/// # Safety
/// `ptr..ptr+len` is readable (or `len` is 0).
unsafe fn bytes<'a>(ptr: *const u8, len: u32) -> &'a [u8] {
    if len == 0 {
        &[]
    } else {
        // SAFETY: the caller's contract.
        unsafe { std::slice::from_raw_parts(ptr, len as usize) }
    }
}

/// A block of `len` bytes for the page to fill; free it with `h2rt_free`.
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_alloc(len: u32) -> *mut u8 {
    Box::into_raw(vec![0u8; len as usize].into_boxed_slice()).cast::<u8>()
}

/// # Safety
/// `ptr` and `len` are a block `h2rt_alloc` returned, freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2rt_free(ptr: *mut u8, len: u32) {
    // SAFETY: the caller's contract; alloc made it as a boxed slice of `len`.
    drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len as usize)) });
}

/// The helpers' function table indices, in slot order.
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_imports() -> *const u32 {
    IMPORTS.with(|t| t.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn h2rt_import_count() -> u32 {
    crate::abi::SLOTS as u32
}

/// Boot from the page's file `disc`. Returns 0, or 1 with the error in
/// the result buffer.
///
/// # Safety
/// Each pointer and length is a readable block; the module table's
/// functions are loaded handlers in this module's function table.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2rt_init(
    disc: u32,
    table: *const u8,
    table_len: u32,
    options: *const u8,
    options_len: u32,
    saves: *const u8,
    saves_len: u32,
) -> u32 {
    // SAFETY: the caller's contract, for each block.
    let (table, options, saves) = unsafe { (bytes(table, table_len), bytes(options, options_len), bytes(saves, saves_len)) };
    let table = match ModuleTable::parse(table) {
        Ok(t) => t,
        Err(e) => return fail(e),
    };
    let options = match std::str::from_utf8(options).map_err(|_| "options: not UTF-8".to_owned()).and_then(Options::parse) {
        Ok(o) => o,
        Err(e) => return fail(e),
    };
    let saves = (!saves.is_empty()).then_some(saves);
    // SAFETY: the caller's contract for the module table.
    match unsafe { WebMachine::init(PageDisc::new(disc), &table, &options, Box::new(PageClock), saves) } {
        Ok(m) => {
            MACHINE.with(|cell| *cell.borrow_mut() = Some(m));
            set_result(Vec::new());
            0
        }
        Err(e) => fail(e),
    }
}

/// One step. Returns the outcome's code; the result buffer holds the
/// report, and the saved hard disk when `h2rt_saves` says so.
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_step() -> u32 {
    let step = MACHINE.with(|cell| {
        let mut cell = cell.borrow_mut();
        let m = cell.as_mut()?;
        let report = m.step();
        Some((report, m.changed_saves()))
    });
    let Some((report, saves)) = step else {
        return fail("h2rt_step before h2rt_init".into());
    };
    if !report.outcome.runnable() {
        log(&format!("h2rt: {:?}: {}", report.outcome, report.detail));
    }
    SAVES.with(|s| s.set(saves.as_ref().map_or(0, |b| b.len() as u32)));
    let line = format!(
        "outcome={:?} slices={} ticks={} frames={} skipped={} detail={}",
        report.outcome, report.slices, report.logical_ticks, report.frames, report.skipped, report.detail
    );
    let mut out = saves.unwrap_or_default();
    out.extend_from_slice(line.as_bytes());
    set_result(out);
    report.outcome.code()
}

thread_local! {
    static SAVES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// After a step: how many bytes at the start of the result buffer are the
/// saved hard disk (0: the guest did not change it). The report follows.
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_saves() -> u32 {
    SAVES.with(|s| s.get())
}

#[unsafe(no_mangle)]
pub extern "C" fn h2rt_result_ptr() -> *const u8 {
    RESULT.with(|r| r.borrow().as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn h2rt_result_len() -> u32 {
    RESULT.with(|r| r.borrow().len() as u32)
}

/// Guest physical RAM's offset in this module's memory (0 before init).
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_ram_base() -> u32 {
    MACHINE.with(|cell| cell.borrow().as_ref().map_or(0, |m| m.ram_region().0 as u32))
}

#[unsafe(no_mangle)]
pub extern "C" fn h2rt_ram_len() -> u32 {
    MACHINE.with(|cell| cell.borrow().as_ref().map_or(0, |m| m.ram_region().1 as u32))
}
