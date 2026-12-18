//! A named gap: code the port has not reached yet
//! (docs/runtime/switches.md, `H2_GAPS`).
//!
//! A gap logs one error per message and the caller carries on with the
//! value it names (a skipped call, a default answer), so one missing piece
//! does not stop a run from testing the rest. It never falls back to the
//! lifted code. `H2_GAPS=panic` makes every gap a panic again; xtask sets it
//! for every test run, so a gap never passes a test outside [`carry_on`].
//!
//! A gap is something not yet ported. A broken invariant is a bug, and
//! stays a panic. A generated access to unmapped guest memory logs and
//! carries on the same way, in generated code and Rust handlers
//! (`runtime`'s `ffi/unmapped.rs`).

use std::cell::Cell;
use std::sync::OnceLock;

thread_local! {
    /// Set inside [`carry_on`]: this thread's gaps log, whatever `H2_GAPS` says.
    static CARRYING_ON: Cell<bool> = const { Cell::new(false) };
}

/// Whether gaps panic (`H2_GAPS=panic`, read once), outside [`carry_on`].
pub fn panics() -> bool {
    static PANICS: OnceLock<bool> = OnceLock::new();
    !CARRYING_ON.with(Cell::get)
        && *PANICS.get_or_init(|| std::env::var("H2_GAPS").is_ok_and(|v| v.trim().eq_ignore_ascii_case("panic")))
}

/// Runs `f` with this thread's gaps logged and carried on from, as in play, whatever `H2_GAPS`
/// says: for a test of what a caller does after a gap. Every gap outside it still panics under
/// `H2_GAPS=panic`.
pub fn carry_on<R>(f: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            CARRYING_ON.with(|c| c.set(self.0));
        }
    }
    let _restore = Restore(CARRYING_ON.with(|c| c.replace(true)));
    f()
}

/// Logs the gap once (target `gap`) and evaluates to `$default`; panics
/// with the same text under `H2_GAPS=panic`.
///
/// `let answer = logging::gap!(Cell::ZERO, "hs builtin gap: `{name}`");`
///
/// With `key:`, the line logs once per key rather than once per message,
/// for a gap whose message names a per-call detail (an address) that would
/// otherwise log a line for every one:
/// `logging::gap!(false, key: reason, "... ({reason}): the island {island:#x} ...")`.
#[macro_export]
macro_rules! gap {
    ($default:expr, key: $k:expr, $($arg:tt)+) => {{
        if $crate::gap::panics() {
            panic!($($arg)+);
        }
        $crate::log_once!(error, target: "gap", key: $k, $($arg)+);
        $default
    }};
    ($default:expr, $($arg:tt)+) => {{
        if $crate::gap::panics() {
            panic!($($arg)+);
        }
        $crate::log_once!(error, target: "gap", $($arg)+);
        $default
    }};
}

/// For a test of a gap site: runs `f`. Under `H2_GAPS=panic` (every
/// `cargo xtask test` run) the gap must panic, and the answer is `None`;
/// otherwise the gap carries on and the answer is `Some(value)`.
pub fn probe<T>(f: impl FnOnce() -> T) -> Option<T> {
    if panics() {
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).is_err(), "the gap did not panic under H2_GAPS=panic");
        None
    } else {
        Some(f())
    }
}
