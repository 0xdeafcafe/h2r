//! Carrying on past a guest access to unmapped memory
//! (docs/runtime/switches.md, `H2_GAPS`).
//!
//! An access that faults on an unmapped address (a null object body plus a
//! field offset, most often) logs one error per faulting PC (per faulting address for a callback
//! continuation, whose PC is a fresh token each call), target `gap`,
//! and then succeeds: a read yields zeros and a write is dropped.
//! `H2_GAPS=panic` keeps the stop. Only `Unmapped` reads and writes carry
//! on: protection faults, access traps, MMIO and bad helper calls still
//! stop. Two paths reach it:
//!
//! - **Generated code**: `h2abi_v1_read`/`write` return 0, so the code goes
//!   on to the next instruction. Both tiers (clang and Cranelift) and the
//!   flat window's fixup landings reach memory faults through them. The PC
//!   is the instruction's.
//! - **Rust handlers** (ported sim bodies, HLE): `handler.rs` marks the
//!   thread with the handler's PC ([`RustScope`]) while one runs, and
//!   `Guest`'s accessors complete an unmapped access the same way instead
//!   of returning the fault, so the body goes on from its next statement.
//!   The PC is the handler's (its entry or resume site). A callback
//!   continuation's PC is a token, so its report also names the
//!   continuation's maker and the guest call it resumed after. Other threads
//!   (render, telemetry) are never marked and keep getting the fault.

use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};

use crate::GuestFault;
use crate::guest::{Access, FaultReason};

/// 0 follows `H2_GAPS`; 1 carries on; 2 stops.
static MODE: AtomicU8 = AtomicU8::new(0);

/// Overrides `H2_GAPS` for this process's unmapped accesses: `Some(true)`
/// carries on, `Some(false)` stops, `None` follows the switch again. For a
/// test binary that proves the carry-on path while xtask sets
/// `H2_GAPS=panic`.
#[doc(hidden)]
pub fn set_carry_on(mode: Option<bool>) {
    MODE.store(
        match mode {
            None => 0,
            Some(true) => 1,
            Some(false) => 2,
        },
        Ordering::Relaxed,
    );
}

fn carries_on() -> bool {
    match MODE.load(Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => !logging::gap::panics(),
    }
}

/// The Rust code a callback continuation stands for: the name its maker
/// gave it (`ExecCtx::call_guest_named`, else the closure's type name) and
/// the guest function whose return it resumes after.
pub(crate) type ContinuationSite = (&'static str, u32);

type Mark = Option<(u32, Option<ContinuationSite>)>;

thread_local! {
    /// The PC of the Rust handler running on this thread, if any, and for a
    /// callback continuation, whose PC is only a token, what it is.
    static RUST_PC: Cell<Mark> = const { Cell::new(None) };
}

/// Marks the thread as running the Rust handler at `pc` until dropped,
/// then restores the mark it found (a nested run's handler).
pub(crate) struct RustScope(Mark);

impl RustScope {
    pub(crate) fn enter(pc: u32, site: Option<ContinuationSite>) -> Self {
        Self(RUST_PC.with(|c| c.replace(Some((pc, site)))))
    }
}

impl Drop for RustScope {
    fn drop(&mut self) {
        RUST_PC.with(|c| c.set(self.0));
    }
}

/// [`skip`] for a `Guest` accessor: only inside a Rust handler, at its PC.
pub(crate) fn skip_in_rust(fault: &GuestFault) -> bool {
    RUST_PC
        .with(Cell::get)
        .is_some_and(|(pc, site)| skip_at(pc, site, fault, true))
}

/// The Rust function and file:line that made the access: the first frame of
/// a backtrace captured here that is not memory/ffi plumbing (std, logging,
/// `runtime::guest`, `runtime::ffi`, `runtime::memory`, any `GuestMemory`
/// impl such as `SimOwned::read`, and the `guest_layout` read helpers), then
/// ` via <the first plumbing frame that did the read>`. The file:line is
/// there when the build has line tables; without them (dev and `play`, which
/// inherits release, build no debug info) only the function name is, from the
/// symbol table. Captured and symbolised when the line is formatted, which
/// `log_once!` does only for the first hit of a site.
struct RustCaller;

impl std::fmt::Display for RustCaller {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let trace = std::backtrace::Backtrace::force_capture().to_string();
        let Some((func, at, via)) = first_caller(&trace) else { return Ok(()) };
        write!(f, " (Rust: {func}")?;
        if let Some(at) = at {
            write!(f, " {at}")?;
        }
        if let Some(via) = via {
            write!(f, " via {via}")?;
        }
        f.write_str(")")
    }
}

fn is_plumbing(func: &str) -> bool {
    let f = func.trim_start_matches('<');
    if f.contains("::tests::") {
        return false;
    }
    if is_memory_plumbing(f) {
        return true;
    }
    [
        "std::", "core::", "alloc::", "backtrace::", "logging::", "tracing", "runtime::guest::",
        "runtime::ffi::", "runtime::memory::", "runtime::handler::",
    ]
    .iter()
    .any(|p| f.starts_with(p))
}

/// A `GuestMemory` impl or guest-layout read helper: the frame that did the
/// read, which the line keeps as `via` after the caller that asked for it.
fn is_memory_plumbing(f: &str) -> bool {
    f.contains("guest_layout::memory::GuestMemory>::")
        || f.starts_with("render_bridge::sim_view::SimOwned::")
        || f.starts_with("guest_layout::")
}

/// The first non-plumbing frame of a `Backtrace`'s text: its function (the
/// symbol hash dropped), its `file:line` if the frame has one, and the first
/// memory plumbing frame above it (the `GuestMemory` read that faulted).
fn first_caller(trace: &str) -> Option<(String, Option<String>, Option<String>)> {
    let mut via = None;
    let mut lines = trace.lines().peekable();
    while let Some(line) = lines.next() {
        let Some((n, func)) = line.trim().split_once(": ") else { continue };
        if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let func = match func.rsplit_once("::h") {
            Some((head, h)) if h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()) => head,
            _ => func,
        };
        if is_plumbing(func) {
            if via.is_none() && is_memory_plumbing(func.trim_start_matches('<')) {
                via = Some(func.to_string());
            }
            continue;
        }
        let at = lines.peek().and_then(|l| l.trim().strip_prefix("at ")).map(|a| {
            // `path:line:col` to `path:line`.
            let mut parts = a.rsplitn(3, ':');
            match (parts.next(), parts.next(), parts.next()) {
                (Some(_col), Some(line), Some(path)) => format!("{path}:{line}"),
                _ => a.to_string(),
            }
        });
        return Some((func.to_string(), at, via));
    }
    None
}

/// [`RustCaller`] when `.0`, nothing otherwise.
struct Caller(bool);

impl std::fmt::Display for Caller {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0 { RustCaller.fmt(f) } else { Ok(()) }
    }
}

/// The key a gap logs once under, and the words that say where it ran. A
/// token PC names nothing (a fresh one per call, in the control-only range
/// 0xb0000000..0xf0000000, not host or guest code), so a continuation is
/// told by its maker and the guest call it resumes after; a Rust handler or
/// generated access by its PC.
pub(crate) fn describe(
    pc: u32,
    site: Option<ContinuationSite>,
    addr: u32,
    what: &str,
) -> (String, String) {
    let token = (crate::continuation::BASE..crate::continuation::END).contains(&pc);
    match site {
        Some((origin, target)) => (
            format!("continuation {origin} {target:#x} {addr:#x} {what}"),
            format!(
                "pc {pc:#010x} (a callback token, not code): Rust continuation {origin}, \
                 resuming after guest call to {target:#010x}"
            ),
        ),
        None if token => (
            format!("continuation {addr:#x} {what}"),
            format!("pc {pc:#010x} (a callback token, not code)"),
        ),
        None => (format!("{pc:#x} {what}"), format!("pc {pc:#010x}")),
    }
}

/// Whether the fault at `pc` is one that carries on; logs it the first
/// time `pc` faults with that access. The caller then completes the access
/// as a no-op (zeros for a read).
pub(crate) fn skip(pc: u32, site: Option<ContinuationSite>, fault: &GuestFault) -> bool {
    skip_at(pc, site, fault, false)
}

/// [`skip`]; `rust` is set when a Rust body made the access, and the line
/// then ends with the Rust caller (`RustCaller`).
fn skip_at(pc: u32, site: Option<ContinuationSite>, fault: &GuestFault, rust: bool) -> bool {
    if fault.reason != FaultReason::Unmapped
        || !matches!(fault.access, Access::Read | Access::Write)
        || !carries_on()
    {
        return false;
    }
    let (what, then) = match fault.access {
        Access::Read => ("read", "read as 0"),
        _ => ("write", "write dropped"),
    };
    let (key, place) = describe(pc, site, fault.addr, what);
    logging::log_once!(
        error,
        target: "gap",
        key: format_args!("unmapped-access {key}"),
        "unmapped guest {what} at {place}: {len} bytes at {addr:#010x}; {then}, carrying on \
         (H2_GAPS=panic stops here){caller}",
        len = fault.len,
        addr = fault.addr,
        caller = Caller(rust),
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_continuation_gap_names_its_maker_and_guest_call() {
        let (key, place) = describe(0xb000_9201, Some(("scenario_load", 0x1234)), 0x88, "read");
        assert!(place.contains("scenario_load"), "{place}");
        assert!(place.contains("0x00001234"), "{place}");
        assert!(key.contains("scenario_load") && key.contains("0x88"), "{key}");
        // Another resume of the same maker shares the key; another address does not.
        let (again, _) = describe(0xb000_a301, Some(("scenario_load", 0x1234)), 0x88, "read");
        assert_eq!(key, again);
        let (other, _) = describe(0xb000_9201, Some(("scenario_load", 0x1234)), 0x80, "read");
        assert_ne!(key, other);
    }

    #[inline(never)]
    fn forced_unmapped_read_site() -> String {
        // What the gap line appends for an unmapped read made here.
        Caller(true).to_string()
    }

    #[test]
    #[cfg_attr(
        windows,
        ignore = "MSVC backtraces resolve a neighbouring symbol for the inlined read site (CI: Dense::default)"
    )]
    fn a_rust_gap_names_the_function_that_read() {
        let tail = forced_unmapped_read_site();
        assert!(tail.starts_with(" (Rust: "), "{tail}");
        assert!(tail.contains("forced_unmapped_read_site"), "{tail}");
        assert!(Caller(false).to_string().is_empty());
    }

    #[test]
    fn the_first_non_plumbing_frame_is_named_with_its_line() {
        let trace = "   0: std::backtrace::Backtrace::force_capture\n   \
            1: runtime::guest::Guest::read_u32\n             at /src/guest.rs:1774:13\n   \
            2: engine::ports::foo::bar::h0123456789abcdef\n             at /src/foo.rs:42:9\n   \
            3: main\n";
        assert_eq!(
            first_caller(trace),
            Some(("engine::ports::foo::bar".into(), Some("/src/foo.rs:42".into()), None))
        );
        let bare = "   0: runtime::ffi::unmapped::skip\n   1: engine::baz\n";
        assert_eq!(first_caller(bare), Some(("engine::baz".into(), None, None)));
    }

    #[test]
    fn guest_memory_frames_are_skipped_but_kept_as_via() {
        let trace = "   0: runtime::ffi::unmapped::skip\n   \
            1: <render_bridge::sim_view::SimOwned as guest_layout::memory::GuestMemory>::read\n   \
            2: guest_layout::memory::read_u32\n   \
            3: guest_layout::datum::DatumArray::next_index\n   \
            4: render_bridge::run_view::h0123456789abcdef\n             at /src/rv.rs:7:3\n";
        assert_eq!(
            first_caller(trace),
            Some((
                "render_bridge::run_view".into(),
                Some("/src/rv.rs:7".into()),
                Some("<render_bridge::sim_view::SimOwned as guest_layout::memory::GuestMemory>::read".into())
            ))
        );
    }

    #[test]
    fn plain_pcs_keep_their_own_key() {
        let (key, place) = describe(0x2_1000, None, 0x88, "write");
        assert_eq!(place, "pc 0x00021000");
        assert!(key.starts_with("0x21000"));
        let (_, token) = describe(0xb000_0401, None, 0x88, "read");
        assert!(token.contains("callback token"));
    }
}
