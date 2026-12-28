//! The page'Ok(s) => s.lines().filter(|stem| !stem.is_empty()).map(str::to_owned).collect::<Vec<_>>(), entry points (wasm32 only). The game worker
//! (`web/src/halo2/gameWorker.ts`):
//!
//! 1. instantiates this module with the `h2rt` imports (src/host.rs); a
//!    `draw` build through its wasm-bindgen glue, then, with WebGPU, gives
//!    it the canvas with `h2rt_gpu` (src/page_gpu.rs);
//! 2. reads the disc's `default.xbe` with `h2rt_disc_xbe` and has the
//!    browser's lifter make the module from it;
//! 3. instantiates that module with this module's `memory` as `h2.memory`
//!    and, for function import `i` (`wasmgen_abi::IMPORTS[i]`), the
//!    function at table index `h2rt_imports()[i]` of this module's
//!    `__indirect_function_table`; checks its `h2w_abi_version` against
//!    `h2rt_abi_version`;
//! 4. grows this module's table by the module's `h2w_table` length and
//!    copies the handlers in at the old length, the base;
//! 5. hands the kept settings text to `h2rt_settings_load` (feature
//!    `services`), copies the `h2w.registry` and `h2w.strings` sections,
//!    the options string and the kept hard disk into blocks from
//!    `h2rt_alloc`, and calls `h2rt_init`, which sets the canvas's
//!    presenter when `h2rt_gpu` gave a device;
//! 6. calls `h2rt_step()` once per animation frame while it returns a
//!    runnable code ([`crate::frame::StepOutcome::code`]), reading
//!    `h2rt_frames()` (presents so far) and, when `h2rt_saves()` is
//!    nonzero, the saved hard disk from the result buffer
//!    (`h2rt_result_ptr/len`), then `h2rt_settings()` for changed
//!    settings, and keeps both in the origin private file system
//!    (`web/src/halo2/gameKeep.ts`). The step that ends the machine puts
//!    its report after the saves (one UTF-8 line).
//!
//! Errors are a nonzero return with the message in the result buffer and
//! on the console (`h2rt.log`).

use crate::clock::PageClock;
use crate::disc::PageDisc;
use crate::lifted::{Lifted, TableHandlers, import_table};
use crate::machine::WebMachine;
use crate::options::Options;
use std::cell::RefCell;
use std::sync::Arc;

thread_local! {
    static MACHINE: RefCell<Option<WebMachine>> = const { RefCell::new(None) };
    static RESULT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static IMPORTS: [u32; wasmgen_abi::IMPORTS.len()] = import_table().map(|(_, f)| f as u32);
}

use crate::host::log_line as log;

pub(crate) fn set_result(bytes: Vec<u8>) {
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

/// The helpers' function table indices, in `wasmgen_abi::IMPORTS` order.
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_imports() -> *const u32 {
    IMPORTS.with(|t| t.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn h2rt_import_count() -> u32 {
    wasmgen_abi::IMPORTS.len() as u32
}

/// The lifted-module contract this runtime implements
/// (`wasmgen_abi::VERSION`), which the module's `h2w_abi_version` must equal.
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_abi_version() -> u32 {
    wasmgen_abi::VERSION
}

/// The disc's `default.xbe` into the result buffer, for the lifter.
/// Returns 0, or 1 with the error in the result buffer.
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_disc_xbe(disc: u32) -> u32 {
    let xbe = crate::storage::open_disc(PageDisc::new(disc)).and_then(|mut d| crate::storage::read_file(&mut d, "default.xbe"));
    match xbe {
        Ok(bytes) => {
            set_result(bytes);
            0
        }
        Err(e) => fail(e),
    }
}

/// The page's file for another disc is held, for the next `h2rt_init`
/// (`crate::extra`): `kind` 0 the Multiplayer Map Pack, 1 Halo 1, 2 Halo 3;
/// its file handle is `2 + kind` (`gameWorker.ts`). Returns 0, or 1 for a
/// kind the runtime does not know.
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_extra_disc(kind: u32) -> u32 {
    match crate::extra::Kind::from_code(kind) {
        Some(k) => {
            crate::extra::give(k);
            0
        }
        None => 1,
    }
}

/// The page's file `handle` is the whole map file of the level option `play`
/// names (`crate::play`): a level with unsaved edits or one made on the page,
/// for the next `h2rt_init`. Left out, that level is the disc's own. Returns
/// 0, or 1 with the reason in the result buffer for an empty file.
#[cfg(feature = "services")]
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_play_map(handle: u32) -> u32 {
    let file = vfs::StreamFile::whole(Arc::new(crate::storage::SharedDisc::new(PageDisc::new(handle))));
    if file.is_empty() {
        return fail("play: the level's file is empty".into());
    }
    crate::play::give(file);
    0
}

/// The page's file `handle` (16 on; `host::read_at`, `file_size`) is the file
/// at `path` ('/'-separated, from the picked folder: `h1pc/dangercanyon.map`)
/// of a loose folder of `kind`: 0 a Halo 1 PC or Custom Edition map folder,
/// the only kind. Once per file, before `h2rt_data_open`; `h2rt_import`'s
/// Halo 1 step reads the folders at `/sources/<folder>`
/// (`crate::sources`). Returns 0, or 1 with the reason in the result buffer
/// for an unknown kind or a path that is not a file inside a folder.
///
/// # Safety
/// `path_ptr..path_ptr+path_len` is readable.
#[cfg(feature = "halo1")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2rt_source_file(handle: u32, kind: u32, path_ptr: *const u8, path_len: u32) -> u32 {
    let Some(kind) = crate::sources::Kind::from_code(kind) else {
        return fail(format!("loose folder file: kind {kind} is not one the runtime knows"));
    };
    // SAFETY: the caller's contract.
    let path = match std::str::from_utf8(unsafe { bytes(path_ptr, path_len) }) {
        Ok(p) => p,
        Err(_) => return fail("loose folder file: the path is not UTF-8".into()),
    };
    match crate::sources::give_page(handle, kind, path) {
        Ok(()) => 0,
        Err(e) => fail(format!("loose folder file: {e}")),
    }
}

/// The kept data root: the worker has opened the pack (`which` 0) and its
/// index (1) as sync access handles (`host::pack_*`); the module installs the
/// file system over them as `hostfs`'s. Before `h2rt_import` and `h2rt_init`. Returns 0
/// with what the visit found in the result buffer (one line for the visitor).
#[cfg(feature = "halo1")]
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_data_open() -> u32 {
    let line = crate::data_root::describe_opened(&crate::data_root::open());
    log(&line);
    set_result(line.into_bytes());
    0
}

/// Write the data root's changes to the kept files, if there are any: the
/// page hides, and its steps stop. Returns 0, with the console line in the
/// result buffer when it wrote, or 1 with the named error.
#[cfg(feature = "halo1")]
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_data_sync() -> u32 {
    if !crate::data_root::changed() {
        return 0;
    }
    match crate::data_root::sync() {
        Ok(Some(s)) => {
            let line = crate::data_root::describe_synced(&s);
            log(&line);
            set_result(line.into_bytes());
            0
        }
        Ok(None) => 0,
        Err(e) => fail(e),
    }
}

/// What the boot said listing the imported levels (`crate::halo1::at_boot`,
/// which converts nothing: `h2rt_import` did), after `h2rt_init`. Returns 0
/// with a line in the result buffer, 2 when there was nothing to say, or 1
/// with the named error in the result buffer: the page shows it to the
/// visitor.
#[cfg(feature = "halo1")]
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_halo1_import() -> u32 {
    match crate::halo1::take_outcome() {
        Some(Ok(line)) => {
            set_result(line.into_bytes());
            0
        }
        Some(Err(e)) => fail(e),
        None => 2,
    }
}

/// Run import step `step` (`crate::imports::Step`): 0 Halo 2's tags (which
/// 2 and 3 need), 1 the Map Pack (refused: the boot installs it), 2 Halo 1
/// (its disc and the loose map folders), 3 Halo 3. After `h2rt_extra_disc`,
/// `h2rt_source_file` and `h2rt_data_open`, before `h2rt_init`, once per step
/// the visitor chose, in that order. `only` (UTF-8, may be empty) has the stems
/// of the maps to convert, one a line: a direct launch's (`a10` of
/// `level=halo1/a10`), or those ticked in Studio. Each map as it starts goes
/// to `h2rt.import_progress`; the data root is synced after. Returns 0 with the
/// outcome line in the result buffer, 1 with the named error, 2 when the page
/// gave no input for the step.
///
/// # Safety
/// `only_ptr..only_ptr+only_len` is readable.
#[cfg(feature = "halo1")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2rt_import(step: u32, only_ptr: *const u8, only_len: u32) -> u32 {
    let Some(step) = crate::imports::Step::from_code(step) else {
        return fail(format!("import: step {step} is not one the runtime knows"));
    };
    // SAFETY: the caller's contract.
    let only = match std::str::from_utf8(unsafe { bytes(only_ptr, only_len) }) {
        Ok(s) => s.lines().filter(|stem| !stem.is_empty()).map(str::to_owned).collect::<Vec<_>>(),
        Err(_) => return fail("import: the map name is not UTF-8".into()),
    };
    match crate::imports::run_page(step, &only) {
        crate::imports::Outcome::Done(line) => {
            log(&line);
            set_result(line.into_bytes());
            0
        }
        crate::imports::Outcome::Failed(e) => fail(e),
        crate::imports::Outcome::Nothing => 2,
    }
}

/// An answer of the shelf: 0 with it in the result buffer, or 1 with why not.
#[cfg(feature = "services")]
fn answer(got: Result<Vec<u8>, String>) -> u32 {
    match got {
        Ok(bytes) => {
            set_result(bytes);
            0
        }
        Err(why) => fail(why),
    }
}

/// The levels of the `kind` disc the page gave (`h2rt_extra_disc`: 1 Halo 1,
/// with its loose map folders, 2 Halo 3), as JSON
/// (`crate::shelf::OnDisc`). For Studio, which runs no machine.
#[cfg(feature = "services")]
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_disc_levels(kind: u32) -> u32 {
    match crate::extra::Kind::from_code(kind) {
        Some(kind) => answer(crate::shelf::page::disc(kind)),
        None => fail(format!("disc levels: kind {kind} is not one the runtime knows")),
    }
}

/// The converted levels of the data root, and those that did not convert, as
/// JSON (`crate::shelf::Row`). After `h2rt_data_open`.
#[cfg(feature = "services")]
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_store_levels() -> u32 {
    answer(crate::shelf::page::list())
}

/// Open the converted level called `name` (`halo1_a10`, UTF-8) as the map file
/// the game would load, built when it is not there yet: `{bytes, hash}` as
/// JSON. [`h2rt_level_read`] reads it.
///
/// # Safety
/// `name_ptr..name_ptr+name_len` is readable.
#[cfg(feature = "services")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2rt_level_open(name_ptr: *const u8, name_len: u32) -> u32 {
    // SAFETY: the caller's contract.
    match std::str::from_utf8(unsafe { bytes(name_ptr, name_len) }) {
        Ok(name) => answer(crate::shelf::page::open(name)),
        Err(_) => fail("open a level: its name is not UTF-8".into()),
    }
}

/// `len` bytes of that level at `offset`, fewer at its end.
#[cfg(feature = "services")]
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_level_read(offset: f64, len: u32) -> u32 {
    answer(crate::shelf::page::read(offset as u64, len as usize))
}

/// The player's map variants and prefabs, as the page kept them (JSON, text by
/// path from the data root on; `crate::forge::put_files`): the only ones the
/// next boot has. After `h2rt_data_open`, before `h2rt_init`. Returns 0, or 1 with
/// the reason in the result buffer.
///
/// # Safety
/// `ptr..ptr+len` is readable.
#[cfg(feature = "services")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2rt_forge_put(ptr: *const u8, len: u32) -> u32 {
    // SAFETY: the caller's contract.
    let files = std::str::from_utf8(unsafe { bytes(ptr, len) }).map_err(|_| "the kept Forge files are not UTF-8".to_owned());
    answer(files.and_then(|files| crate::forge::put_files(&content::store::default_data_root(), files)).map(|()| Vec::new()))
}

/// Between steps: those files in the result buffer when the game wrote or
/// removed one since the last call; their length, or 0.
#[cfg(feature = "services")]
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_forge_files() -> u32 {
    give(crate::forge::changed_files(&content::store::default_data_root()))
}

/// Ask for the Forge kit of the disc's map called `name` before
/// `h2rt_init` starts a level in Forge (option `forge`): the page answers each
/// `h2rt_forge_ask` until there is none.
///
/// # Safety
/// `ptr..ptr+len` is readable.
#[cfg(feature = "services")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2rt_forge_prepare(ptr: *const u8, len: u32) -> u32 {
    PageClock::install_host_clock();
    // SAFETY: the caller's contract.
    match std::str::from_utf8(unsafe { bytes(ptr, len) }) {
        Ok(name) => {
            crate::forge::prepare(&content::store::default_data_root(), name);
            0
        }
        Err(_) => fail("Forge: the map's name is not UTF-8".into()),
    }
}

/// The game that `h2rt_init` starts in Forge opens with this map variant, what
/// its file holds (`crate::forge::open`). Returns 0, or 1 with the reason in the
/// result buffer.
///
/// # Safety
/// `ptr..ptr+len` is readable.
#[cfg(feature = "services")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2rt_forge_open(ptr: *const u8, len: u32) -> u32 {
    // SAFETY: the caller's contract.
    let text = std::str::from_utf8(unsafe { bytes(ptr, len) }).map_err(|_| "the map variant is not UTF-8".to_owned());
    answer(text.and_then(crate::forge::open).map(|()| Vec::new()))
}

/// What Forge or Firefight asks of the page's worker next (JSON,
/// `crate::forge`, `crate::firefight`), in the result buffer: its length, or 0
/// for nothing. Between steps.
#[cfg(feature = "services")]
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_forge_ask() -> u32 {
    give(crate::forge::take_ask().or_else(|| crate::firefight::take_ask(&content::store::default_data_root())))
}

/// The worker's answer (JSON) with the page's file `handle`, which has a built
/// map's files one after another. For the map a session's build made, the page
/// keeps the file as long as `h2rt_forge_keeps`. Between steps. Returns 0, or 1 with the
/// reason in the result buffer.
///
/// # Safety
/// `ptr..ptr+len` is readable.
#[cfg(feature = "services")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2rt_forge_answer(ptr: *const u8, len: u32, handle: u32) -> u32 {
    use crate::disc::DiscSource;
    // SAFETY: the caller's contract.
    let text = std::str::from_utf8(unsafe { bytes(ptr, len) }).map_err(|_| "Forge: an answer is not UTF-8".to_owned());
    let mut file = PageDisc::new(handle);
    let whole = || vfs::StreamFile::whole(Arc::new(crate::storage::SharedDisc::new(PageDisc::new(handle))));
    let done = text.and_then(|text| crate::forge::answer(&content::store::default_data_root(), text, handle, &whole, &mut |at, buf| file.read_at(at, buf)));
    answer(done.map(|()| Vec::new()))
}

/// Whether the game may still read the page's file `handle`, which came with
/// an answer (`crate::forge_copy`): 1 while it may.
#[cfg(feature = "services")]
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_forge_keeps(handle: u32) -> u32 {
    u32::from(crate::forge_copy::keeps(handle))
}

/// `text` in the result buffer, and its length; 0, the buffer untouched, for none.
#[cfg(feature = "services")]
fn give(text: Option<String>) -> u32 {
    let Some(text) = text else { return 0 };
    let len = text.len() as u32;
    set_result(text.into_bytes());
    len
}

/// Boot from the page's file `disc` with the lifted module: its
/// `h2w_abi_version()`, its two sections, and where its `count` handlers
/// are in this module's function table (`base`). Returns 0, or 1 with the
/// error in the result buffer.
///
/// # Safety
/// Each pointer and length is a readable block; this module's function
/// table holds the module's handlers, in order, at `[base, base + count)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2rt_init(
    disc: u32,
    version: u32,
    registry: *const u8,
    registry_len: u32,
    strings: *const u8,
    strings_len: u32,
    base: u32,
    count: u32,
    options: *const u8,
    options_len: u32,
    saves: *const u8,
    saves_len: u32,
) -> u32 {
    // SAFETY: the caller's contract, for each block.
    let (registry, strings, options, saves) = unsafe {
        (
            bytes(registry, registry_len),
            bytes(strings, strings_len),
            bytes(options, options_len),
            bytes(saves, saves_len),
        )
    };
    // Every panic from here on is logged before its trap, with WebGPU or
    // without (a worker with none never calls `h2rt_gpu`).
    crate::host::log_panics();
    // The tag definitions the game's HUD and rules read.
    #[cfg(feature = "services")]
    tags::defs::install(tag_defs_data::FILES);
    // The games, before any sandbox parses (`content::register_games`).
    #[cfg(feature = "services")]
    crate::content::register_games();
    // A background job slow enough to cost the page a frame is named in
    // the log; a quick one costs no line (the panic hook names the job a
    // panic came from, `background::running`).
    background::on_slow(|name, took| log(&format!("background: {name} took {:.1} ms", took.as_secs_f64() * 1e3)));
    let lifted = match Lifted::parse(version, registry, strings) {
        Ok(l) => l,
        Err(e) => return fail(e),
    };
    if lifted.registry.owners.len() as u64 != u64::from(count) {
        return fail(format!(
            "lifted module: {count} handlers in the table, {} owners in h2w.registry",
            lifted.registry.owners.len()
        ));
    }
    let options = match std::str::from_utf8(options).map_err(|_| "options: not UTF-8".to_owned()).and_then(Options::parse) {
        Ok(o) => o,
        Err(e) => return fail(e),
    };
    // A kept hard disk the store codec cannot read boots with an empty
    // one rather than not at all: the page would hand it back each visit.
    let saves = (!saves.is_empty()).then_some(saves).filter(|s| match crate::store::decode(s) {
        Ok(_) => true,
        Err(e) => {
            log(&format!("saves: {e}; starting with an empty hard disk"));
            false
        }
    });
    // The agent API in the plan, when the page asked (the dev server on
    // localhost; src/agent.rs).
    crate::services::want_agent(options.agent);
    // SAFETY: the caller's contract for the table.
    let handlers = Arc::new(unsafe { TableHandlers::new(base, count, options.fast_memory) });
    // The sim's host clock is the page's, as the machine's is.
    PageClock::install_host_clock();
    match WebMachine::init(PageDisc::new(disc), &lifted, handlers, &options, Box::new(PageClock), saves) {
        Ok(m) => {
            // The canvas's presenter, when `h2rt_gpu` gave the device
            // (src/page_gpu.rs): each step that sees a `Swap` draws on it.
            #[cfg(feature = "draw")]
            let m = {
                let mut m = m;
                if let Some(draw) = crate::services::draw::take() {
                    m.set_presenter(Box::new(draw));
                }
                m
            };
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
    // What the game wrote under the data root is there at the next visit.
    #[cfg(feature = "halo1")]
    if report.outcome.runnable() {
        crate::data_root::settle();
    } else if let Err(why) = crate::data_root::sync() {
        log(&why);
    }
    SAVES.with(|s| s.set(saves.as_ref().map_or(0, |b| b.len() as u32)));
    let mut out = saves.unwrap_or_default();
    // The report line only when the machine ended: a runnable step's page
    // reads what it needs from `h2rt_frames` and `h2rt_ticks`.
    if !report.outcome.runnable() {
        let line = format!(
            "outcome={:?} slices={} ticks={} frames={} skipped={} detail={}",
            report.outcome, report.slices, report.logical_ticks, report.frames, report.skipped, report.detail
        );
        out.extend_from_slice(line.as_bytes());
    }
    set_result(out);
    report.outcome.code()
}

/// 1 when a step is due now (`WebMachine::due`: logical time has not run
/// ahead of the page's wall clock), else 0; 0 before init.
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_due() -> u32 {
    MACHINE.with(|cell| cell.borrow_mut().as_mut().is_some_and(WebMachine::due) as u32)
}

/// An animation frame with no step that presented: the frame between the
/// last two ticks that is due drawn on the canvas (`WebMachine::draw_between`,
/// the native frame owner's display frames). 1 when one was drawn, else 0.
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_draw() -> u32 {
    MACHINE.with(|cell| cell.borrow_mut().as_mut().is_some_and(WebMachine::draw_between) as u32)
}

/// The kernel's logical clock in 100 ns ticks (0 before init).
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_ticks() -> f64 {
    MACHINE.with(|cell| cell.borrow().as_ref().map_or(0.0, |m| m.kernel().clock().counter() as f64))
}

/// Host nanoseconds every step so far spent in phase `which`
/// ([`crate::machine::Phases::get`]: 0 background work, 1 guest slices,
/// 2 the present's draw); -1 for another `which` or before init.
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_phase_ns(which: u32) -> f64 {
    MACHINE.with(|cell| cell.borrow().as_ref().and_then(|m| m.spent().get(which)).map_or(-1.0, |ns| ns as f64))
}

/// The disc reader's counts so far (`disc::totals`): 0 reads asked of
/// its block cache, 1 their bytes, 2 reads of the page's `read_at`, 3
/// their bytes; -1 for another `which`.
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_disc_stats(which: u32) -> f64 {
    crate::disc::totals(which as usize).map_or(-1.0, |n| n as f64)
}

/// The runner's trip counts so far (`runtime::trips::NAMES` order: the
/// trips by why control came back to the runner, then `direct`, `thunk`,
/// `preempt`, `limit`, `callout`); -1 for another `which` or before init. The `pace:`
/// line's `trips:` part.
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_trip_stats(which: u32) -> f64 {
    MACHINE.with(|cell| {
        cell.borrow().as_ref().and_then(|m| m.runtime().trips().get(which as usize).copied()).map_or(-1.0, |n| n as f64)
    })
}

/// Keep the target of every runner trip from now on (`on` 1; clears what
/// was kept), or stop (0); 1 when there is a machine.
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_trip_targets(on: u32) -> u32 {
    MACHINE.with(|cell| cell.borrow().as_ref().map(|m| m.runtime().record_trip_targets(on != 0)).is_some() as u32)
}

/// The `n` busiest (trip, target) pairs kept since `h2rt_trip_targets(1)`,
/// one per line, `count trip target`, as text in the result buffer
/// (`h2rt_result_ptr/len`); its length.
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_trip_top(n: u32) -> u32 {
    let text = MACHINE.with(|cell| {
        cell.borrow().as_ref().map_or(String::new(), |m| trip_lines(&m.runtime().trip_targets(n as usize)))
    });
    let len = text.len() as u32;
    set_result(text.into_bytes());
    len
}

/// `count trip target` per line.
fn trip_lines(top: &[(runtime::trips::Trip, u32, u64)]) -> String {
    top.iter().map(|(trip, target, count)| format!("{count} {} {target:#010x}\n", trip.name())).collect()
}

/// How many times the guest has presented so far (0 before init).
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_frames() -> u32 {
    MACHINE.with(|cell| cell.borrow().as_ref().map_or(0, |m| m.presents() as u32))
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

/// The page's kept `settings.toml` text (UTF-8 TOML at `ptr`, `len`
/// bytes; 0 for none), for the next `h2rt_init`'s settings store
/// (`crate::page_settings`). Returns 0, or 1 when it is not UTF-8.
///
/// # Safety
/// `ptr..ptr+len` is readable (or `len` is 0).
#[cfg(feature = "services")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2rt_settings_load(ptr: *const u8, len: u32) -> u32 {
    // SAFETY: the caller's contract.
    match std::str::from_utf8(unsafe { bytes(ptr, len) }) {
        Ok(text) => {
            crate::page_settings::set_text(text.to_owned());
            0
        }
        Err(_) => 1,
    }
}

/// Between steps, after the step's result is read: the settings text into
/// the result buffer when a save changed it since the last call, for the
/// page to keep; returns its length, or 0 (the buffer untouched) when
/// nothing changed.
#[cfg(feature = "services")]
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_settings() -> u32 {
    match crate::page_settings::changed() {
        Some(text) => {
            let len = text.len() as u32;
            set_result(text.into_bytes());
            len
        }
        None => 0,
    }
}

/// Between steps, after the step's result is read: the Live accounts made
/// or recovered in game since the last call (`crate::page_accounts::take`),
/// as an accounts file (a JSON array of entries, each with its private
/// key) into the result buffer, for the page to keep as its signed-in
/// account; returns its length, or 0 (the buffer untouched) when there are
/// none.
#[cfg(feature = "services")]
#[unsafe(no_mangle)]
pub extern "C" fn h2rt_live_account() -> u32 {
    match crate::page_accounts::take() {
        Some(text) => {
            let len = text.len() as u32;
            set_result(text.into_bytes());
            len
        }
        None => 0,
    }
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
