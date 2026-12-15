//! A damaged object's section states as typed kernels
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Section states"),
//! transcribed from `h2 disasm`: the state check `d9f70`, the state change
//! `da110`, the amount `daaa0` and the effect `dae60`. Every callee they
//! still make is one [`Callout`] with the registers and stack arguments
//! retail sets; `da110` runs inside `daaa0` and `dae60`, `d9f70` inside
//! `daaa0`, and `d9e70`, `d9ff0` and `da860` ([`state_tail`]) inside
//! `da110`, as Rust, at the entry `ESP` the call would have given them.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `d9f70` | `eax` section, `ecx` state, `edx` information; stack: object; `ret 4` | `al` |
//! | `da110` | `eax` state; stack: information, object, owner, section, frame; `ret 14` | none |
//! | `daaa0` | stack: information, object, owner, section, amount (`f32`), frame; `ret 18` | none |
//! | `dae60` | stack: information, object, owner, section, frame; `ret 14` | none |
//!
//! The information's sections are `0x38` bytes at `+c0`; a section's
//! states are `0x50` bytes at its `+10`, `+0c` many. The body keeps one
//! eight-byte record per section at `+122` (a signed offset): `+0` the
//! word of states taken (bit per state), `+2` the level byte, `+4` the
//! pending word (the state in its low three bits, the ticks above them)
//! and `+6` a timer word. The owner is a pointer to the damage owner block;
//! the frame is the caller's `0x34`-byte record (`+2c`, `+2e` the region
//! masks, `+30` the flags).
//!
//! A state entry (`e+`):
//!
//! | `e+` | Holds |
//! |---|---|
//! | `02` | the region case (`da110`'s jump table `0xda848`, words 0 to 4) |
//! | `04` | flags: bits 1 to 4 the body's `+19` bits, 5 and 6 the barrel mark, 8 and 9 the barrel clear, 0 and 16 the depletion, 7 the kill, 10 to 15 the vehicle's `+352` bits, 17 the detach, 19 the children's depletion, 20 the effect's byte, 21 the amount's side, 22 the frame's `0x400`, 23 and 24 the frame's blocks |
//! | `08` | the threshold the amount pass groups states by |
//! | `10`, `24` | the effect `d9d60` starts on taking the state |
//! | `18`, `28` | what `d9e70` spawns |
//! | `20`, `22` | the region and its state (`ba6f0`), and the seat test's region |
//! | `2c` | the delay in seconds before the state is taken (`> 0` pends it) |
//! | `34`, `38` | the effect a pended state starts |
//! | `3c` | the region key the frame's masks are set by |
//! | `40` | the seat key (definition `+1c8` rows of `0xb0`) |
//! | `44` | the chance the state is skipped (a draw of the shared stream) |
//! | `48` | what `d9ff0` ends with |
//! | `4c` | the amount the state's side flag is read against |
//!
//! The draws are `[[0x4e7408]]`, `x * 0x19660d + 0x3c6ef35f`, its high
//! half scaled by `[0x45dc50]` on the x87 at 53 bits (exact in `f64`);
//! the delays are rounded by `fistp` to nearest even, the level by
//! `cvttss2si`, each to the integer indefinite out of range.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::guest::{MODE_RECORD, MODE_SILENT, ONE};
use super::scale::{RANDOM, RANGE_SCALE};
use super::state_tail;
use crate::callout::Callout;

/// The game-time record's pointer; its word `+2` is the ticks per second.
pub const GAME_TIME: u32 = 0x0051_0c54;
/// `[0x45dbb4]`: the smallest span the amount is divided by.
pub const SPAN_FLOOR: u32 = 0x0045_dbb4;
/// `[0x45dc38]`: the level byte's scale.
pub const LEVEL_SCALE: u32 = 0x0045_dc38;
/// The seat callback table's pointer: `da110` calls the function its
/// first word names (the image's table `0x467644` holds `0xeaea0`).
pub const SEAT_TABLE: u32 = 0x0046_7840;
/// The players' array pointer and the requests' base.
pub const PLAYERS: u32 = 0x004e_8c24;
pub const REQUESTS: u32 = 0x0051_e9c0;

pub const REGIONS: u32 = 0x000b_a690;
pub const STATE_NOTICE: u32 = 0x000a_8360;
pub const ATTACH: u32 = 0x000b_58c0;
pub const REPLICA_SETTLE: u32 = 0x000b_9b90;
pub const REGION_STATE: u32 = 0x000b_a6f0;
pub const NEXT_CHILD: u32 = 0x000d_05c0;
pub const CHILD_RELEASE: u32 = 0x000b_9c60;
pub const STATE_EFFECT: u32 = 0x000d_9d60;
pub const STATE_SPAWN: u32 = 0x000d_9e70;
pub const BARREL_MARK: u32 = 0x0010_0390;
pub const BARREL_CLEAR: u32 = 0x0010_03e0;
pub const DETACHED: u32 = 0x0010_d4e0;
pub const DETONATE: u32 = 0x000f_c330;
pub const OBJECT_TEST: u32 = 0x000d_b110;
pub const DEPLETE: u32 = 0x000d_6800;
pub const ROOT_FLAG: u32 = 0x000b_9d20;
pub const WAKE: u32 = 0x000b_ef30;
pub const ANNOUNCE: u32 = 0x000b_8b70;
pub const STATE_REGIONS: u32 = 0x000d_a860;
pub const PARENT_NOTICE: u32 = 0x000b_7360;
pub const SEAT_CALLBACK: u32 = 0x000e_aea0;
pub const REQUEST: u32 = 0x001e_6980;
pub const STATE_END: u32 = 0x000d_9ff0;

/// The guest functions the four kernels call, for the lift's keep list.
pub const CALLS: &[u32] = &[
    REGIONS,
    STATE_NOTICE,
    ATTACH,
    REPLICA_SETTLE,
    REGION_STATE,
    NEXT_CHILD,
    CHILD_RELEASE,
    STATE_EFFECT,
    BARREL_MARK,
    BARREL_CLEAR,
    DETACHED,
    DETONATE,
    OBJECT_TEST,
    DEPLETE,
    ROOT_FLAG,
    WAKE,
    ANNOUNCE,
    PARENT_NOTICE,
    SEAT_CALLBACK,
    REQUEST,
];

/// `da110`'s frame below its entry `ESP` (`sub esp, 38` and four pushes),
/// and the two blocks in it a callee is handed: the child iterator
/// (`d05c0`) and the seat callback's `0x20`-byte block.
pub const STATE_FRAME: u32 = 0x48;
const ITERATOR: u32 = 0x30;
const SEAT_BLOCK: u32 = 0x20;
/// `daaa0`'s and `dae60`'s frames (`sub esp, 20` / `14` and four pushes).
pub const AMOUNT_FRAME: u32 = 0x30;
pub const EFFECT_FRAME: u32 = 0x24;
/// Sizes in the information and the section.
const SECTION: u32 = 0x38;
const STATE: u32 = 0x50;

/// `1 << (n mod 32)`, as `shl` takes `cl`.
fn shl(n: u32) -> u32 {
    1u32 << (n & 31)
}

/// Where a call with `args` stack arguments made at `low` enters: below
/// them and the return address.
fn below(low: u32, args: u32) -> u32 {
    low.wrapping_sub(4 * args + 4)
}

/// A word sign-extended (`movsx`).
fn sx16(v: u16) -> u32 {
    v as i16 as i32 as u32
}

/// `fld dword; fistp dword` to nearest even; the integer indefinite out of
/// range.
fn fistp(v: f32) -> i32 {
    let r = v.round_ties_even();
    if (-2_147_483_648.0..2_147_483_648.0).contains(&r) { r as i32 } else { i32::MIN }
}

/// `cvttss2si`: toward zero; the integer indefinite out of range.
fn cvtt(v: f32) -> i32 {
    let r = v.trunc();
    if (-2_147_483_648.0..2_147_483_648.0).contains(&r) { r as i32 } else { i32::MIN }
}

/// One draw of the shared stream, as the x87 holds it.
pub(super) fn draw<H: Callout>(h: &mut H) -> f64 {
    let seed_at = h.read_u32(RANDOM);
    let seed = h.read_u32(seed_at).wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    h.write_u32(seed_at, seed);
    f64::from(seed >> 16) * f64::from(h.f32_at(RANGE_SCALE))
}

/// `sx(word [[0x510c54] + 2]) * v`, rounded by `fistp`.
pub(super) fn ticks<H: Callout>(h: &H, v: f32) -> i32 {
    let rate = sx16(h.read_u16(h.read_u32(GAME_TIME).wrapping_add(2))) as i32 as f32;
    fistp(rate * v)
}

fn or_u32<H: Callout>(h: &mut H, at: u32, bits: u32) {
    let v = h.read_u32(at) | bits;
    h.write_u32(at, v);
}

fn or_u16<H: Callout>(h: &mut H, at: u32, bits: u16) {
    let v = h.read_u16(at) | bits;
    h.write_u16(at, v);
}

fn or_u8<H: Callout>(h: &mut H, at: u32, bits: u8) {
    let v = h.read_u8(at) | bits;
    h.write_u8(at, v);
}

/// The section `index`'s record in the body.
fn record_of<H: Callout>(h: &H, body: u32, index: u32) -> u32 {
    body.wrapping_add(sx16(h.read_u16(body.wrapping_add(0x122)))).wrapping_add(index.wrapping_mul(8))
}

/// The state `state`'s entry of the information's section `index`.
fn entry_of<H: Callout>(h: &H, info: u32, index: u32, state: u32) -> u32 {
    let sections = h.read_u32(info.wrapping_add(0xc0));
    let states = h.read_u32(index.wrapping_mul(SECTION).wrapping_add(sections).wrapping_add(0x10));
    state.wrapping_mul(STATE).wrapping_add(states)
}

/// `d9d60(eax: flags >> 20 with `al` its bit 0, ecx, edx: object; stack:
/// effect, owner)`.
async fn state_effect<H: Callout + Send>(h: &mut H, flags: u32, ecx: u32, object: u32, effect: u32, owner: u32) {
    let s = flags >> 20;
    let c = GuestCall::new(STATE_EFFECT).eax((s & !0xff) | (s & 1)).ecx(ecx).edx(object).args([effect, owner]);
    h.call("damage state effect d9d60", c).await;
}

/// `db110(object, a, 0)`: `al`.
async fn object_test<H: Callout + Send>(h: &mut H, object: u32, a: u32) -> bool {
    h.call("damage state object test db110", GuestCall::new(OBJECT_TEST).args([object, a, 0])).await.eax & 0xff != 0
}

/// `d05c0(esi: iterator)`: whether it stepped to a child.
async fn next_child<H: Callout + Send>(h: &mut H, iterator: u32) -> bool {
    h.call("damage state next child d05c0", GuestCall::new(NEXT_CHILD).esi(iterator)).await.eax != 0
}

/// `d9f70 (eax: section, ecx: state, edx: information; stack: object) ->
/// al`, entered at `e`. `ba690` fills the count over the object's argument
/// slot and the list (`8` bytes a region) below the frame; the state
/// passes when its region (`+22`) is negative, past the count, or holds a
/// byte `+1` under the state's `+20`.
pub async fn state_check<H: Callout + Send>(h: &mut H, e: u32, index: u32, state: u32, info: u32, object: u32) -> bool {
    h.enter(e.wrapping_sub(0x20));
    h.write_u32(e.wrapping_add(4), object);
    let entry = entry_of(h, info, index, state);
    let c = GuestCall::new(REGIONS)
        .eax(object)
        .ebx(e.wrapping_sub(8))
        .edi(e.wrapping_sub(4))
        .esi(e.wrapping_add(4))
        .args([e.wrapping_sub(0xc)]);
    h.call("damage state regions ba690", c).await;
    let region = h.read_u16(entry.wrapping_add(0x22)) as i16;
    if region < 0 || i32::from(region) >= h.read_u32(e.wrapping_add(4)) as i32 {
        return true;
    }
    let list = h.read_u32(e.wrapping_sub(0xc));
    let level = h.read_u8(list.wrapping_add((i32::from(region) as u32).wrapping_mul(8)).wrapping_add(1)) as i8;
    i16::from(level) < h.read_u16(entry.wrapping_add(0x20)) as i16
}

/// `da110 (eax: state; information, object, owner, section, frame)`,
/// entered at `e`: the state is taken.
#[allow(clippy::too_many_arguments)]
pub async fn state<H: Callout + Send>(
    h: &mut H,
    e: u32,
    state: u32,
    info: u32,
    object: u32,
    owner: u32,
    index: u32,
    frame: u32,
) {
    h.enter(e.wrapping_sub(STATE_FRAME));
    let iterator = e.wrapping_sub(ITERATOR);
    let block = e.wrapping_sub(SEAT_BLOCK);
    let o = Datum(object);
    let body = h.body(o);
    let entry = entry_of(h, info, index, state);
    let flags_at = entry.wrapping_add(4);

    // `da167`: the notice and the two attachment marks.
    if h.mode() != MODE_SILENT {
        h.call("damage state notice a8360", GuestCall::new(STATE_NOTICE).esi(object).args([index, state, 0])).await;
        for bits in [0x100, 0x200] {
            let word = h.read_u32(h.body(o).wrapping_add(0xd4));
            if word != u32::MAX {
                h.call("damage state attach b58c0", GuestCall::new(ATTACH).args([word, bits])).await;
            }
        }
    }
    let taken = record_of(h, body, index);
    or_u16(h, taken, shl(state) as u16);

    // `da1ec`: the region's state, and the seats a unit's region frees.
    if h.read_u16(entry.wrapping_add(0x22)) != 0xffff && h.read_u16(entry.wrapping_add(0x20)) != 0xffff {
        // `xor dl, dl` with `edx` the body.
        h.call("damage state replica settle b9b90", GuestCall::new(REPLICA_SETTLE).edx(body & !0xff).args([object])).await;
        let (w20, w22) = (sx16(h.read_u16(entry.wrapping_add(0x20))), sx16(h.read_u16(entry.wrapping_add(0x22))));
        h.call("damage state region ba6f0", GuestCall::new(REGION_STATE).args([object, w22, w20, 0])).await;
        if shl(h.read_u8(body.wrapping_add(0xaa)).into()) & 3 != 0 && h.read_u16(entry.wrapping_add(0x20)) as i16 >= 3 {
            let def = h.definition(h.read_u32(body));
            // `d0590`, the iterator's start, inline.
            let first = h.read_u32(h.body(o).wrapping_add(0x10));
            h.write_u32(iterator, object);
            h.write_u32(iterator.wrapping_add(4), u32::MAX);
            h.write_u16(iterator.wrapping_add(8), 0xffff);
            h.write_u32(iterator.wrapping_add(0xc), first);
            while next_child(h, iterator).await {
                let word = h.read_u16(iterator.wrapping_add(8));
                if word == 0xffff {
                    continue;
                }
                let row = sx16(word).wrapping_mul(0xb0).wrapping_add(h.read_u32(def.wrapping_add(0x1cc)));
                if (h.read_u32(row) >> 19) & 1 != 0 && h.read_u32(row.wrapping_add(0xac)) == sx16(h.read_u16(entry.wrapping_add(0x22))) {
                    let child = h.read_u32(iterator.wrapping_add(4));
                    h.call("damage state child release b9c60", GuestCall::new(CHILD_RELEASE).eax(child).args([0])).await;
                }
            }
        }
    }

    // `da2cd`: the effect and the spawn.
    let effect = h.read_u32(entry.wrapping_add(0x10));
    if effect != u32::MAX {
        let (flags, ecx) = (h.read_u32(flags_at), h.read_u32(entry.wrapping_add(0x24)));
        state_effect(h, flags, ecx, object, effect, owner).await;
    }
    if h.mode() != MODE_SILENT {
        let spawn = h.read_u32(entry.wrapping_add(0x18));
        if spawn != u32::MAX {
            // The byte goes in the section's argument slot, which holds 1.
            let byte = h.read_u8(info.wrapping_add(0x11)) & 0x3f;
            let second = h.read_u32(entry.wrapping_add(0x28));
            // `d9e70` runs as Rust, entered below the frame and its three
            // arguments; `ecx` is the slot's word.
            let at = below(e.wrapping_sub(STATE_FRAME), 3);
            state_tail::spawn(h, at, owner, object, u32::from(byte), spawn, second, byte).await;
        }
    }

    // `da333`: the body's bits and the frame's.
    for (bit, v) in [(2u8, 1u8), (4, 2), (8, 4), (0x10, 8)] {
        if h.read_u8(flags_at) & bit != 0 {
            or_u8(h, body.wrapping_add(0x19), v);
        }
    }
    if h.read_u32(flags_at) & 0x40_0000 != 0 {
        or_u32(h, frame.wrapping_add(0x30), 0x400);
    }
    let flags = h.read_u32(flags_at);
    if flags & 0x60 != 0 {
        barrel(h, object, !(flags >> 5) & 1, BARREL_MARK, "damage state barrel mark 100390").await;
    }
    let flags = h.read_u32(flags_at);
    if flags & 0x300 != 0 {
        barrel(h, object, !(flags >> 8) & 1, BARREL_CLEAR, "damage state barrel clear 1003e0").await;
    }
    if h.read_u32(flags_at) & 0x2_0000 != 0 {
        let t = shl(h.read_u8(h.header(o).wrapping_add(3)).into());
        if t & 0x1c != 0 {
            h.call("damage state detached 10d4e0", GuestCall::new(DETACHED).edx(object)).await;
        } else if t & 0x20 != 0 {
            h.call("damage state detonate fc330", GuestCall::new(DETONATE).args([object, 0, 0])).await;
        }
    }
    let header = h.header(o);
    if shl(h.read_u8(header.wrapping_add(3)).into()) & 2 != 0 {
        let at = h.read_u32(header.wrapping_add(8)).wrapping_add(0x352);
        if h.read_u32(flags_at) & 0x400 != 0 {
            or_u16(h, at, 1);
        }
        for (bit, v) in [(0x800u32, 2u8), (0x1000, 4), (0x2000, 8), (0x4000, 0x10), (0x8000, 0x20)] {
            if h.read_u32(flags_at) & bit != 0 {
                or_u8(h, at, v);
            }
        }
    }

    // `da4df`: the depletion.
    let flags = h.read_u32(flags_at);
    let deplete = if flags & 1 != 0 {
        !object_test(h, object, 0).await
    } else if flags & 0x1_0000 != 0 {
        h.read_u32(h.read_u32(MODE_RECORD).wrapping_add(8)) != 1 || !object_test(h, object, 1).await
    } else {
        false
    };
    if deplete {
        h.put_f32(body.wrapping_add(0xec), 0.0);
        h.call("damage state deplete d6800", GuestCall::new(DEPLETE).args([object, owner, 1, 0])).await;
        or_u32(h, frame.wrapping_add(0x30), 1);
    }

    // `da532`: the kill.
    if h.read_u8(flags_at) & 0x80 != 0 {
        if h.mode() == MODE_SILENT {
            let b = h.body(o);
            if h.read_u8(b.wrapping_add(4)) & 1 == 0 {
                if h.call("damage state root flag b9d20", GuestCall::new(ROOT_FLAG).eax(object)).await.eax & 0xff != 0 {
                    h.call("damage state wake bef30", GuestCall::new(WAKE).args([object, 1, 0, 0, 0])).await;
                }
                or_u32(h, b.wrapping_add(4), 1);
                h.call("damage state announce b8b70", GuestCall::new(ANNOUNCE).esi(object)).await;
            }
        } else {
            or_u32(h, frame.wrapping_add(0x30), 4);
        }
    }

    // `da594`: the children's depletion.
    if h.read_u32(flags_at) & 0x8_0000 != 0 {
        let mut child = h.read_u32(body.wrapping_add(0x10));
        while child != u32::MAX {
            let cb = h.body(Datum(child));
            if (h.read_u32(cb.wrapping_add(4)) >> 26) & 1 != 0 {
                h.call("damage state deplete d6800", GuestCall::new(DEPLETE).args([child, owner, 1, 0])).await;
            }
            child = h.read_u32(cb.wrapping_add(0x0c));
        }
    }

    regions(h, e, info, entry, body, frame);
    seats(h, entry, body, object, iterator, block, frame).await;

    // `da811`: the end.
    let end = h.read_u32(entry.wrapping_add(0x48));
    if end != u32::MAX && end != 0 {
        state_tail::end(h, below(e.wrapping_sub(STATE_FRAME), 1), object, end).await;
    }
}

/// `100390` / `1003e0 (eax: weapon, ecx: flag)` on the unit's weapon in
/// hand (`+212` a signed byte into `+218`), or on a weapon itself.
async fn barrel<H: Callout + Send>(h: &mut H, object: u32, flag: u32, target: u32, what: &'static str) {
    let header = h.header(Datum(object));
    let t = shl(h.read_u8(header.wrapping_add(3)).into());
    let weapon = if t & 3 != 0 {
        let b = h.read_u32(header.wrapping_add(8));
        let slot = h.read_u8(b.wrapping_add(0x212)) as i8;
        if slot == -1 {
            return;
        }
        let w = h.read_u32(b.wrapping_add((i32::from(slot) as u32).wrapping_mul(4)).wrapping_add(0x218));
        if w == u32::MAX {
            return;
        }
        w
    } else if t & 4 != 0 {
        object
    } else {
        return;
    };
    h.call(what, GuestCall::new(target).eax(weapon).ecx(flag)).await;
}

/// `da5e8`: the frame's region masks by the state's key `+3c`: the bit of
/// the information's region (`+e0` many of `0x14` bytes at `+e4`, key at
/// `+4`) when one has it, else the jump table `0xda848` on the case `+2`.
fn regions<H: Callout>(h: &mut H, e: u32, info: u32, entry: u32, body: u32, frame: u32) {
    let key = h.read_u32(entry.wrapping_add(0x3c));
    if key == 0 || key == u32::MAX {
        return;
    }
    let n = h.read_u32(info.wrapping_add(0xe0)) as i32;
    let mut found = None;
    if n > 0 {
        let list = h.read_u32(info.wrapping_add(0xe4));
        found = (0..n).find(|&i| h.read_u32(list.wrapping_add(i as u32 * 0x14).wrapping_add(4)) == key);
    }
    let (low, high) = (frame.wrapping_add(0x2c), frame.wrapping_add(0x2e));
    if let Some(i) = found {
        let case = h.read_u16(entry.wrapping_add(2));
        if case != 0 {
            or_u16(h, if case > 2 { high } else { low }, shl(i as u32) as u16);
        }
        return;
    }
    let case = h.read_u16(entry.wrapping_add(2));
    match case {
        0 => {}
        1 | 3 => {
            let (word, at) = if case == 1 { (0xe0, low) } else { (0xe2, high) };
            let word = u32::from(h.read_u16(body.wrapping_add(word)));
            state_tail::regions(h, below(e.wrapping_sub(STATE_FRAME), 4), info, entry, word, at);
        }
        2 | 4 => {
            let (word, at) = if case == 2 { (0xe0, low) } else { (0xe2, high) };
            let word = h.read_u16(body.wrapping_add(word));
            mask(h, info, entry, word, at);
        }
        _ => logging::gap!((), "damage state da110: region case {case} is past the jump table 0xda848 (retail jumps into its padding)"),
    }
}

/// `daa50 (eax: information, esi: mask, di: word; stack: entry)`, inline:
/// each region whose key (`+8`) is the state's `+3c` and whose bit the
/// word does not hold sets its bit in the mask.
fn mask<H: Callout>(h: &mut H, info: u32, entry: u32, word: u16, at: u32) {
    let mut i = 0u32;
    while (i as i32) < h.read_u32(info.wrapping_add(0xe0)) as i32 {
        let list = h.read_u32(info.wrapping_add(0xe4));
        if h.read_u32(list.wrapping_add(i.wrapping_mul(0x14)).wrapping_add(8)) == h.read_u32(entry.wrapping_add(0x3c))
            && u32::from(word) & shl(i) == 0
        {
            or_u16(h, at, shl(i) as u16);
        }
        i += 1;
    }
}

/// `da69a`: a unit's seats under the state's seat key `+40`: each child
/// in the seat the definition's rows name is told (`b7360`), handed to the
/// seat callback with a block whose first word is `0x1e`, and its player's
/// request (`1e6980`) gets the block's first word and the frame's word
/// with the callback's `al` in its low byte.
#[allow(clippy::too_many_arguments)]
async fn seats<H: Callout + Send>(h: &mut H, entry: u32, body: u32, object: u32, iterator: u32, block: u32, frame: u32) {
    let key = h.read_u32(entry.wrapping_add(0x40));
    if key == 0 || key == u32::MAX || shl(h.read_u8(body.wrapping_add(0xaa)).into()) & 3 == 0 {
        return;
    }
    let def = h.definition(h.read_u32(body));
    let n = h.read_u32(def.wrapping_add(0x1c8)) as i32;
    let mut seat = 0i32;
    if n > 0 {
        let rows = h.read_u32(def.wrapping_add(0x1cc));
        while seat < n && h.read_u32(rows.wrapping_add((seat as u32).wrapping_mul(0xb0)).wrapping_add(4)) != key {
            seat += 1;
        }
    }
    if seat == n {
        return;
    }
    h.write_u32(iterator.wrapping_add(4), u32::MAX);
    h.write_u16(iterator.wrapping_add(8), 0xffff);
    h.write_u32(iterator, object);
    let first = h.read_u32(h.body(Datum(object)).wrapping_add(0x10));
    h.write_u32(iterator.wrapping_add(0xc), first);
    // The frame's argument slot, whose low byte the callback's `al` takes.
    let mut slot = frame;
    while next_child(h, iterator).await {
        if i32::from(h.read_u16(iterator.wrapping_add(8)) as i16) != seat {
            continue;
        }
        let child = h.read_u32(iterator.wrapping_add(4));
        let table = h.read_u32(SEAT_TABLE);
        for k in 0..8 {
            h.write_u32(block.wrapping_add(4 * k), 0);
        }
        h.write_u32(block, 0x1e);
        h.call("damage state parent notice b7360", GuestCall::new(PARENT_NOTICE).eax(child)).await;
        let target = h.read_u32(table);
        let al = h.call("damage state seat callback", GuestCall::new(target).args([child, block])).await.eax & 0xff;
        slot = (slot & !0xff) | al;
        if child == u32::MAX {
            continue;
        }
        let player = h.read_u32(h.body(Datum(child)).wrapping_add(0x13c));
        if player == u32::MAX {
            continue;
        }
        let row = h.read_u32(h.read_u32(PLAYERS).wrapping_add(0x44)).wrapping_add((player & 0xffff).wrapping_mul(0x21c));
        let word = h.read_u16(row.wrapping_add(0x28));
        if word == 0xffff {
            continue;
        }
        let request = sx16(word).wrapping_mul(0x1b0).wrapping_add(h.read_u32(REQUESTS)).wrapping_add(0x150);
        let first = h.read_u32(block);
        h.call("damage state request 1e6980", GuestCall::new(REQUEST).eax(request).args([first, slot])).await;
    }
}

/// `dafa0` / `dad4a`: a state with a delay is pended: a state already
/// pending (and not this one) is taken first, then the word holds this
/// one and its ticks, and its effect starts.
#[allow(clippy::too_many_arguments)]
async fn pend<H: Callout + Send>(
    h: &mut H,
    e_state: u32,
    record: u32,
    entry: u32,
    i: u32,
    info: u32,
    object: u32,
    owner: u32,
    index: u32,
    frame: u32,
) {
    let word = u32::from(h.read_u16(record.wrapping_add(4)));
    if word & 0xfff8 != 0 && word & 7 != i {
        state(h, e_state, word & 7, info, object, owner, index, frame).await;
    }
    let x = (u32::from(h.read_u8(record.wrapping_add(4))) ^ i) & 7;
    let v = h.read_u16(record.wrapping_add(4)) ^ x as u16;
    h.write_u16(record.wrapping_add(4), v);
    let delay = h.f32_at(entry.wrapping_add(0x2c));
    let n = ticks(h, delay);
    let low = u32::from(h.read_u8(record.wrapping_add(4))) & 7;
    h.write_u16(record.wrapping_add(4), (low | (n as u32) << 3) as u16);
    let effect = h.read_u32(entry.wrapping_add(0x34));
    if effect != u32::MAX {
        let (flags, ecx) = (h.read_u32(entry.wrapping_add(4)), h.read_u32(entry.wrapping_add(0x38)));
        state_effect(h, flags, ecx, object, effect, owner).await;
        h.call("damage state notice a8360", GuestCall::new(STATE_NOTICE).esi(object).args([index, i, 1])).await;
    }
}

/// `daaa0 (information, object, owner, section, amount, frame)`, entered
/// at `e`: the amount over the span between the last state taken and the
/// next raises the level byte; at 255 the open states that share the
/// first one's threshold are each taken, pended, or marked taken.
#[allow(clippy::too_many_arguments)]
pub async fn amount<H: Callout + Send>(
    h: &mut H,
    e: u32,
    info: u32,
    object: u32,
    owner: u32,
    index: u32,
    amount: f32,
    frame: u32,
) {
    h.enter(e.wrapping_sub(AMOUNT_FRAME));
    let body = h.body(Datum(object));
    let section = index.wrapping_mul(SECTION).wrapping_add(h.read_u32(info.wrapping_add(0xc0)));
    if (index as i32) < 0 || index as i32 >= (sx16(h.read_u16(body.wrapping_add(0x120))) >> 3) as i32 {
        return;
    }
    let record = record_of(h, body, index);
    let count = h.read_u32(section.wrapping_add(0x0c)) as i32;
    let (mut top, mut next) = (h.f32_at(ONE), 0.0f32);
    // `[esp+13h]`: every state is taken, or the first open one is at 0.
    let mut open = true;
    if count > 0 {
        let taken = u32::from(h.read_u16(record));
        let states = h.read_u32(section.wrapping_add(0x10));
        for i in 0..count as u32 {
            let at = states.wrapping_add(i * STATE).wrapping_add(8);
            if taken & shl(i) == 0 {
                next = h.f32_at(at);
                open = next == 0.0;
                break;
            }
            top = h.f32_at(at);
        }
    }
    let span = top - next;
    let floor = h.f32_at(SPAN_FLOOR);
    let q = amount / if span > floor { span } else { floor };
    if q > 0.0 {
        let level = cvtt(q * h.f32_at(LEVEL_SCALE) + f32::from(h.read_u8(record.wrapping_add(2))));
        h.write_u8(record.wrapping_add(2), level.clamp(0, 255) as u8);
        let timer = h.f32_at(section.wrapping_add(0x24));
        let n = ticks(h, timer);
        h.write_u16(record.wrapping_add(6), n as u16);
    }
    if h.read_u8(record.wrapping_add(2)) != 0xff {
        return;
    }
    h.write_u8(record.wrapping_add(2), 0);
    if h.read_u32(section.wrapping_add(0x0c)) as i32 <= 0 {
        return;
    }
    let mut first: Option<f32> = None;
    let mut i = 0u32;
    loop {
        if u32::from(h.read_u16(record)) & shl(i) == 0 {
            let entry = h.read_u32(section.wrapping_add(0x10)).wrapping_add(i.wrapping_mul(STATE));
            let threshold = h.f32_at(entry.wrapping_add(8));
            match first {
                None => first = Some(threshold),
                Some(f) if !(threshold == f) => return,
                Some(_) => {}
            }
            let mut go = true;
            let mut mark = false;
            if open && h.read_u8(section.wrapping_add(4)) & 4 != 0 && object_test(h, object, 0).await {
                go = false;
            }
            if !state_check(h, e.wrapping_sub(0x38), index, i, info, object).await {
                go = false;
                mark = true;
            }
            let side = amount > h.f32_at(entry.wrapping_add(0x4c));
            let flags = h.read_u32(entry.wrapping_add(4));
            if side == (flags & 0x20_0000 != 0) {
                go = false;
                mark = true;
            }
            let blocked = if h.read_u32(frame.wrapping_add(0x30)) & 0x400 != 0 { 0x100_0000 } else { 0x80_0000 };
            if flags & blocked != 0 {
                go = false;
                mark = true;
            }
            let skipped = !(h.f32_at(entry.wrapping_add(0x44)) == 0.0) && {
                let d = draw(h);
                f64::from(h.f32_at(entry.wrapping_add(0x44))) > d
            };
            if skipped || (!go && mark) {
                or_u16(h, record, shl(i) as u16);
            } else if go {
                let e_state = e.wrapping_sub(0x48);
                if h.f32_at(entry.wrapping_add(0x2c)) > 0.0 {
                    pend(h, e_state, record, entry, i, info, object, owner, index, frame).await;
                } else {
                    state(h, e_state, i, info, object, owner, index, frame).await;
                }
            }
        }
        i += 1;
        if i as i32 >= h.read_u32(section.wrapping_add(0x0c)) as i32 {
            return;
        }
    }
}

/// `dae60 (information, object, owner, section, frame)`, entered at `e`:
/// each open state of the section at threshold 0 that the draw keeps and
/// its side and frame flags allow is taken or pended; the level byte ends
/// at 255.
pub async fn effect<H: Callout + Send>(h: &mut H, e: u32, info: u32, object: u32, owner: u32, index: u32, frame: u32) {
    h.enter(e.wrapping_sub(EFFECT_FRAME));
    let body = h.body(Datum(object));
    let section = index.wrapping_mul(SECTION).wrapping_add(h.read_u32(info.wrapping_add(0xc0)));
    let record = record_of(h, body, index);
    let mut i = 0u32;
    while (i as i32) < h.read_u32(section.wrapping_add(0x0c)) as i32 {
        'state: {
            if u32::from(h.read_u16(record)) & shl(i) != 0 {
                break 'state;
            }
            let entry = h.read_u32(section.wrapping_add(0x10)).wrapping_add(i.wrapping_mul(STATE));
            if !(h.f32_at(entry.wrapping_add(8)) == 0.0) {
                break 'state;
            }
            if !(h.f32_at(entry.wrapping_add(0x44)) == 0.0) {
                let d = draw(h);
                if f64::from(h.f32_at(entry.wrapping_add(0x44))) > d {
                    break 'state;
                }
            }
            let one = h.f32_at(ONE);
            let side = h.f32_at(entry.wrapping_add(0x4c));
            let flags = h.read_u32(entry.wrapping_add(4));
            if one > side && flags & 0x20_0000 != 0 {
                break 'state;
            }
            if h.f32_at(entry.wrapping_add(0x4c)) > one && h.read_u32(entry.wrapping_add(4)) & 0x20_0000 == 0 {
                break 'state;
            }
            let blocked = if h.read_u32(frame.wrapping_add(0x30)) & 0x400 != 0 {
                h.read_u8(entry.wrapping_add(7)) & 1 != 0
            } else {
                h.read_u32(entry.wrapping_add(4)) & 0x80_0000 != 0
            };
            if blocked {
                break 'state;
            }
            let e_state = e.wrapping_sub(0x3c);
            if h.f32_at(entry.wrapping_add(0x2c)) > 0.0 {
                pend(h, e_state, record, entry, i, info, object, owner, index, frame).await;
            } else {
                state(h, e_state, i, info, object, owner, index, frame).await;
            }
        }
        i += 1;
    }
    h.write_u8(record.wrapping_add(2), 0xff);
}

