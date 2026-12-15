//! A named gap: code the port has not reached yet
//! (docs/runtime/switches.md, `H2_GAPS`).
//!
//! A gap logs one error per message and the caller carries on with the
//! value it names (a skipped call, a default answer), so one missing piece
//! does not stop a run from testing the rest. It never falls back to the
//! lifted code. `H2_GAPS=panic` makes every gap a panic again; xtask sets it
//! for every test run, so a gap never passes a test.
//!
//! A gap is something not yet ported. A broken invariant is a bug, and
//! stays a panic. A generated access to unmapped guest memory logs and
//! carries on the same way, in generated code and Rust handlers
//! (`runtime`'s `ffi/unmapped.rs`).

use std::sync::OnceLock;

/// Whether gaps panic (`H2_GAPS=panic`), read once.
pub fn panics() -> bool {
    static PANICS: OnceLock<bool> = OnceLock::new();
    *PANICS.get_or_init(|| std::env::var("H2_GAPS").is_ok_and(|v| v.trim().eq_ignore_ascii_case("panic")))
}

/// Logs the gap once (target `gap`) and evaluates to `$default`; panics
/// with the same text under `H2_GAPS=panic`.
///
/// `let answer = logging::gap!(Cell::ZERO, "hs builtin gap: `{name}`");`
#[macro_export]
macro_rules! gap {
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
