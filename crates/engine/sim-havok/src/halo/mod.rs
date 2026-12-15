//! Halo's contact callback chain (docs/engine/sim-havok/havok-convex.md, "Halo's
//! contact callback"): the world's contact listener `0x00277a00` and the
//! callback `0x00277b80` it calls, with the object code under it, as Rust
//! on a [`Journal`]. It is what the contact commit's listener walk
//! (`commit::Calls::listener`) and the manager's add and removal
//! (`manifold::PointCalls`) run.
//!
//! | Module | Code |
//! |---|---|
//! | [`callback`] | `0x00277a00`, `0x00277b80`, `0x00277ec0` and the shape and body reads they make |
//! | [`contact_filter`] | not Halo's code: the seam a game registers a filter on, which the listener asks to reject a contact |
//! | [`object_contacts`] | a component's contact array: append `0x001d0400`, remove `0x001d06c0`, the entry fill `0x001cf400`, the contact response `0x001d87b0` |
//! | [`process`] | the contact manager’s point refresh `0x00318fb0` and Halo’s listener `0x00278100` |
//! | [`contact_effects`] | `0x001cf520` (the entry's response numbers and the impulse), `0x002055f0`, `0x00205680` |
//! | [`datum`] | `datum_new` `0x0016b840`, `datum_delete` `0x0016ba40` |
//! | [`activity_pool`] | the pool's creation and release: `0x002264a0`, `0x001d5500`, `0x002266a0`, `0x00227390` |
//! | [`activity_hold`] | the pool's holds and lookups: `0x002294a0`, `0x002277b0` and their callees, `0x001d5460`, `0x002276d0` |
//! | [`resume`] | the listener and the manager's removal resumed across their guest calls (`commit::Step::Guest`) |
//!
//! Every function here is one guest function: the same loads and stores
//! in the same order, x87 under the control word and packed or scalar SSE
//! under the MXCSR ([`Fpu`]). Memory is the journal's; a word that is
//! unmapped or unaligned is [`Fallback::Memory`], a float exception the
//! model does not take is [`Fallback::Float`]. Stores to the dead stack
//! are not modelled; a store through a pointer the caller passed is.
use crate::jacobian::{put_vector, vector};
use crate::mem::Journal;

pub mod activity_hold;
pub mod activity_pool;
pub mod callback;
pub mod calls;
pub mod contact_filter;
pub mod contact_effects;
pub mod datum;
pub mod object_contacts;
pub mod process;
pub mod removal;
pub mod resume;

pub use crate::jacobian::Fpu;

/// Why a call is not answered in Rust.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// A word is unmapped or unaligned, a vector is not 16-byte aligned, a
    /// store is not plain writable memory, or a chain is longer than the
    /// game builds.
    Memory,
    /// An unmasked float exception, or a non-finite float the x87 code
    /// would load.
    Float,
    /// A virtual call whose target is not one the model transcribes: the
    /// slot's value is in the payload.
    Virtual(u32),
}

static GAPS: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());

/// Note a named gap: a step a port here cannot reproduce, which it
/// refuses (never panics). Each name is kept once; true the first time,
/// for a caller that logs it.
pub fn gap(name: &'static str) -> bool {
    let mut seen = GAPS.lock().unwrap_or_else(|e| e.into_inner());
    if seen.contains(&name) {
        return false;
    }
    seen.push(name);
    true
}

/// The gaps noted since start, first seen first.
pub fn gaps() -> Vec<&'static str> {
    GAPS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub(crate) fn word(j: &Journal, at: u32) -> Result<u32, Fallback> {
    j.get(at).ok_or(Fallback::Memory)
}

pub(crate) fn put_word(j: &mut Journal, at: u32, v: u32) -> Result<(), Fallback> {
    j.put(at, v).ok_or(Fallback::Memory)
}

/// A 16-bit load: little-endian, `at` two-aligned.
pub(crate) fn half(j: &Journal, at: u32) -> Result<u16, Fallback> {
    if at & 1 != 0 {
        return Err(Fallback::Memory);
    }
    Ok((word(j, at & !3)? >> (8 * (at & 2))) as u16)
}

/// A 16-bit store: the word's other half kept.
pub(crate) fn put_half(j: &mut Journal, at: u32, v: u16) -> Result<(), Fallback> {
    if at & 1 != 0 {
        return Err(Fallback::Memory);
    }
    let base = at & !3;
    let shift = 8 * (at & 2);
    let old = word(j, base)?;
    put_word(j, base, (old & !(0xffff << shift)) | (u32::from(v) << shift))
}

pub(crate) fn byte(j: &Journal, at: u32) -> Result<u8, Fallback> {
    j.byte(at).ok_or(Fallback::Memory)
}

/// A byte store: the word's other bytes kept.
pub(crate) fn put_byte(j: &mut Journal, at: u32, v: u8) -> Result<(), Fallback> {
    let base = at & !3;
    let shift = 8 * (at & 3);
    let old = word(j, base)?;
    put_word(j, base, (old & !(0xff << shift)) | (u32::from(v) << shift))
}

/// A `movaps` load: 16-byte aligned.
pub(crate) fn vec(j: &Journal, at: u32) -> Result<u128, Fallback> {
    vector(j, at).ok_or(Fallback::Memory)
}

/// A `movaps` store: 16-byte aligned.
pub(crate) fn put_vec(j: &mut Journal, at: u32, v: u128) -> Result<(), Fallback> {
    put_vector(j, at, v).ok_or(Fallback::Memory)
}

/// The datum table whose header pointer is the word at `table`: its data
/// pointer is the header's `+0x44`; the address of element `handle &
/// 0xffff` of `size` bytes.
pub(crate) fn datum(j: &Journal, table: u32, handle: u32, size: u32) -> Result<u32, Fallback> {
    let header = word(j, table)?;
    let data = word(j, header.wrapping_add(0x44))?;
    Ok(data.wrapping_add((handle & 0xffff).wrapping_mul(size)))
}

/// The physics component table (`[0x0051e9b8]`, `0xa0`-byte elements).
pub const COMPONENTS: u32 = 0x0051_e9b8;
/// The physics activity pool (`[0x0051ebfc]`, `0xa0`-byte elements).
pub const ACTIVITY: u32 = 0x0051_ebfc;
/// The object header table (`[0x004e0300]`, `0x0c`-byte elements; the
/// object's type is the byte at `+3`).
pub const OBJECT_HEADERS: u32 = 0x004e_0300;
/// The game time (`[0x00510c54]`: the clock's `+2` is the tick rate, `+8`
/// the tick).
pub const CLOCK: u32 = 0x0051_0c54;
