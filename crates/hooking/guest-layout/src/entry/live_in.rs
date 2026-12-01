//! The live-in check (docs/recompiler/locate/locate.md, "Live-in check"):
//! a Rust call into a lifted guest function must set every register the
//! callee reads at entry.
//!
//! A [`GuestCall`] leaves a register it does not set as the CPU holds it:
//! whatever the last guest code left there. An LTCG-compiled callee may
//! take an argument in any register, so a port that misses one hands the
//! callee a stale pointer, and the fault comes ticks later somewhere else.
//!
//! [`TABLE`](table::TABLE) is the location analysis's live in of every
//! guest function the boot plans' Rust calls, for the registers a
//! `GuestCall` sets (EAX, ECX, EDX, EBX, ESI, EDI), in three masks: what
//! the callee's own instructions read; that and what it passes on to a
//! callee whose own instructions read it (`deep`); and every register the
//! analysis lists at all, callees' exit values and unresolved callees
//! included (`all`).
//! [`NOT_NEEDED`](allow::NOT_NEEDED) lists registers a function is known
//! not to read, each with its reason; the generator feeds those to the
//! analysis, so they reach no caller's row through that function either.
//!
//! In a debug build [`Cx::call`](super::Cx::call) checks every call; a
//! release build checks nothing. What it does with an unset register is
//! `H2_GUEST_LIVE_IN`:
//!
//! - unset or `own`: panic on a register of `own`; count the rest
//!   ([`flagged`]).
//! - `deep`: panic on a register of `deep`; count the rest.
//! - `strict`: panic on a register of `all`.
//! - `warn`: print every one on stderr, count it, go on.
//! - `log:<path>`: append every one to the file, count it, go on.
//! - `off`: nothing.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use super::GuestCall;

mod allow;
mod table;

pub use allow::NotNeeded;

/// Register bits of a mask, in [`GuestCall`]'s order.
pub const EAX: u8 = 1 << 0;
pub const ECX: u8 = 1 << 1;
pub const EDX: u8 = 1 << 2;
pub const EBX: u8 = 1 << 3;
pub const ESI: u8 = 1 << 4;
pub const EDI: u8 = 1 << 5;

const NAMES: [(u8, &str); 6] = [(EAX, "eax"), (ECX, "ecx"), (EDX, "edx"), (EBX, "ebx"), (ESI, "esi"), (EDI, "edi")];

/// The registers of `mask`, lower case, space separated.
pub fn names(mask: u8) -> String {
    NAMES.iter().filter(|(b, _)| mask & b != 0).map(|(_, n)| *n).collect::<Vec<_>>().join(" ")
}

/// The registers `call` sets.
pub fn set_by(call: &GuestCall) -> u8 {
    [call.eax, call.ecx, call.edx, call.ebx, call.esi, call.edi]
        .iter()
        .zip(NAMES)
        .filter(|(v, _)| v.is_some())
        .fold(0, |m, (_, (b, _))| m | b)
}

/// A callee's row of the table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LiveIn {
    /// Read by the callee's own instructions before it writes them.
    pub own: u8,
    /// `own`, and those it passes on, unchanged, to a callee whose own
    /// instructions (or its callees' in turn) read them.
    pub deep: u8,
    /// Every register the analysis lists: `deep`, those a callee's exit
    /// value or other use depends on, and those that may reach an
    /// unresolved callee or a restore the analysis lost.
    pub all: u8,
}

/// The row of `target`, less the allow-list. `None` for a function the
/// table does not list.
pub fn live_in(target: u32) -> Option<LiveIn> {
    let t = table::TABLE;
    let i = t.binary_search_by_key(&target, |r| r.0).ok()?;
    let not = not_needed(target);
    Some(LiveIn { own: t[i].1 & !not, deep: t[i].2 & !not, all: t[i].3 & !not })
}

/// The registers of `target` the allow-list says are not read.
pub fn not_needed(target: u32) -> u8 {
    allow::NOT_NEEDED.iter().filter(|n| n.callee == target).fold(0, |m, n| m | n.regs)
}

/// Every allow-list entry.
pub fn allow_list() -> &'static [NotNeeded] {
    allow::NOT_NEEDED
}

/// What a call to `target` that sets `set` leaves unset of the callee's
/// live in, mask by mask.
pub fn missing(target: u32, set: u8) -> LiveIn {
    let Some(l) = live_in(target) else { return LiveIn::default() };
    LiveIn { own: l.own & !set, deep: l.deep & !set, all: l.all & !set }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Mode {
    Own,
    Deep,
    Strict,
    Warn,
    Log(String),
    Off,
}

fn mode() -> &'static Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    MODE.get_or_init(|| match std::env::var("H2_GUEST_LIVE_IN").as_deref() {
        Ok("off") => Mode::Off,
        Ok("deep") => Mode::Deep,
        Ok("strict") => Mode::Strict,
        Ok("warn") => Mode::Warn,
        Ok(v) if v.starts_with("log:") => Mode::Log(v["log:".len()..].to_string()),
        _ => Mode::Own,
    })
}

static FLAGGED: AtomicU64 = AtomicU64::new(0);

/// Calls with an unset live-in register a debug build has let through.
pub fn flagged() -> u64 {
    FLAGGED.load(Ordering::Relaxed)
}

/// What the check says about a call from `port` to `target` that sets
/// `set` and leaves `missing` unset.
pub fn message(port: &str, target: u32, set: u8, missing: u8) -> String {
    let l = live_in(target).unwrap_or_default();
    let how = |m: u8| {
        if m & l.own != 0 {
            "reads"
        } else if m & l.deep != 0 {
            "passes it to a callee that reads it"
        } else {
            "may read"
        }
    };
    let regs: Vec<String> = NAMES
        .iter()
        .filter(|(b, _)| missing & b != 0)
        .map(|(b, n)| format!("{n} ({})", how(*b)))
        .collect();
    format!(
        "guest live-in: {port} calls {target:#010x} with {} unset (it sets: {}). The callee reads the \
         register at entry, so it gets whatever the last guest code left. Pass it as retail's caller \
         does, or list it in crates/hooking/guest-layout/src/entry/live_in/allow.rs with the reason \
         (docs/recompiler/locate/locate.md, \"Live-in check\")",
        regs.join(", "),
        if set == 0 { "none".into() } else { names(set) },
    )
}

/// The check for a call from `port` to `target` that sets `set`. Nothing
/// in a release build.
pub fn check(port: &str, target: u32, set: u8) {
    if !cfg!(debug_assertions) {
        return;
    }
    let m = missing(target, set);
    let any = m.all;
    if any == 0 {
        return;
    }
    match mode() {
        Mode::Off => {}
        Mode::Own if m.own != 0 => panic!("{}", message(port, target, set, m.own)),
        Mode::Deep if m.deep != 0 => panic!("{}", message(port, target, set, m.deep)),
        Mode::Strict => panic!("{}", message(port, target, set, any)),
        Mode::Own | Mode::Deep => {
            FLAGGED.fetch_add(1, Ordering::Relaxed);
        }
        Mode::Warn => {
            FLAGGED.fetch_add(1, Ordering::Relaxed);
            eprintln!("{}", message(port, target, set, any));
        }
        Mode::Log(path) => {
            FLAGGED.fetch_add(1, Ordering::Relaxed);
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                let _ = writeln!(f, "{}", message(port, target, set, any));
            }
        }
    }
}

/// The table's source for `rows` (callee, its masks, who calls it), as the generator writes it (`crates/apps/boot/tests/guest_call_live_in.rs`).
pub fn render_table(rows: &[(u32, LiveIn, String)]) -> String {
    let mut s = String::from(
        "//! @generated by `H2_UPDATE_LIVE_IN=1 cargo xtask test -p boot --disc -E 'binary(guest_call_live_in)'`\n\
         //! from the location analysis of the XBE (docs/recompiler/locate/locate.md, \"Live-in check\").\n\
         //! Do not edit: mark a register a function does not read in `allow.rs` and generate again.\n\
         \n\
         #[allow(unused_imports)]\n\
         use super::{EAX, EBX, ECX, EDI, EDX, ESI};\n\
         \n\
         /// (callee, own, deep, all: see `LiveIn`), by callee.\n\
         #[rustfmt::skip]\n\
         pub(super) const TABLE: &[(u32, u8, u8, u8)] = &[\n",
    );
    let bits = |m: u8| -> String {
        if m == 0 {
            return "0".into();
        }
        NAMES.iter().filter(|(b, _)| m & b != 0).map(|(_, n)| n.to_uppercase()).collect::<Vec<_>>().join(" | ")
    };
    for (callee, l, who) in rows {
        s.push_str(&format!("    ({callee:#010x}, {}, {}, {}), // {who}\n", bits(l.own), bits(l.deep), bits(l.all)));
    }
    s.push_str("];\n");
    s
}

#[cfg(test)]
mod tests;
