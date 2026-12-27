//! A damaged object's section states as typed kernels
//! (docs/engine/sim-bridge/object-callouts.md, "Section states"),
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

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, Off};
use sim_tags::generated::layout::{
    HlmtNewDamageInfo as Information, HlmtNewDamageInfoDamageConstraints as Constraint,
    HlmtNewDamageInfoDamageSections as Section, HlmtNewDamageInfoDamageSectionsInstantResponses as State, Vehi, VehiSeats,
};

use super::guest::{GAME_MODE_RECORD, IMAGE_ONE, MODE_SILENT, TICK_RECORD, TICKS_PER_SECOND};
use super::owner_chain::Header;
use super::record::{ChildIterator, InstanceFrame};
use super::scale::{RANDOM, RANGE_SCALE};
use super::state_tail;
use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::unit_part::UnitPart;
use crate::vehicle::VehiclePart;

/// The guest functions the kernels call.
pub mod callee {
    /// `ba690`: the object's regions: a count and a list of 8-byte rows.
    pub const REGIONS: u32 = 0x000b_a690;
    /// `a8360`: the state's notice.
    pub const STATE_NOTICE: u32 = 0x000a_8360;
    /// `b58c0`: marks the entity for replication.
    pub const ATTACH: u32 = 0x000b_58c0;
    /// `b9b90`: settles the object's replica.
    pub const REPLICA_SETTLE: u32 = 0x000b_9b90;
    /// `ba6f0`: sets a region's state.
    pub const REGION_STATE: u32 = 0x000b_a6f0;
    /// `d05c0`: steps a child iterator.
    pub const NEXT_CHILD: u32 = 0x000d_05c0;
    /// `b9c60`: releases a child from its parent.
    pub const CHILD_RELEASE: u32 = 0x000b_9c60;
    /// `d9d60`: starts a state's effect.
    pub const STATE_EFFECT: u32 = 0x000d_9d60;
    /// `d9e70`: spawns what a state names (run as Rust, [`state_tail::spawn`]).
    pub const STATE_SPAWN: u32 = 0x000d_9e70;
    /// `100390`: marks a weapon's barrel.
    pub const BARREL_MARK: u32 = 0x0010_0390;
    /// `1003e0`: clears a weapon's barrel mark.
    pub const BARREL_CLEAR: u32 = 0x0010_03e0;
    /// `10d4e0`: detaches an object.
    pub const DETACHED: u32 = 0x0010_d4e0;
    /// `fc330`: detonates an object.
    pub const DETONATE: u32 = 0x000f_c330;
    /// `db110`: the object test.
    pub const OBJECT_TEST: u32 = 0x000d_b110;
    /// `d6800`: the depletion.
    pub const DEPLETE: u32 = 0x000d_6800;
    /// `b9d20`: whether the object is a root.
    pub const ROOT_FLAG: u32 = 0x000b_9d20;
    /// `bef30`: wakes the object.
    pub const WAKE: u32 = 0x000b_ef30;
    /// `b8b70`: announces the object.
    pub const ANNOUNCE: u32 = 0x000b_8b70;
    /// `da860`: the state's regions (run as Rust, [`state_tail::regions`]).
    pub const STATE_REGIONS: u32 = 0x000d_a860;
    /// `b7360`: tells the parent.
    pub const PARENT_NOTICE: u32 = 0x000b_7360;
    /// The seat callback `0xeaea0` the table's first word names.
    pub const SEAT_CALLBACK: u32 = 0x000e_aea0;
    /// `1e6980`: a player's request.
    pub const REQUEST: u32 = 0x001e_6980;
    /// `d9ff0`: ends a state (run as Rust, [`state_tail::end`]).
    pub const STATE_END: u32 = 0x000d_9ff0;
}

/// The guest globals the kernels read.
pub mod global {
    /// The game-time record's pointer; its word `+2` is the ticks per second.
    pub const GAME_TIME: u32 = super::TICK_RECORD;
    /// `[0x45dbb4]`: the smallest span the amount is divided by.
    pub const SPAN_FLOOR: u32 = 0x0045_dbb4;
    /// `[0x45dc38]`: the level byte's scale.
    pub const LEVEL_SCALE: u32 = 0x0045_dc38;
    /// The seat callback table's pointer: `da110` calls the function its
    /// first word names (the image's table `0x467644` holds `0xeaea0`).
    pub const SEAT_TABLE: u32 = 0x0046_7840;
    /// The players' array pointer.
    pub const PLAYERS: u32 = 0x004e_8c24;
    /// The requests' base.
    pub const REQUESTS: u32 = 0x0051_e9c0;
}

pub use callee::*;
pub use global::*;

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
/// Where `daaa0` enters `d9f70` and `da110` below its frame, and where
/// `dae60` enters `da110`.
const CHECK_DEPTH: u32 = 0x38;
const AMOUNT_STATE_DEPTH: u32 = 0x48;
const EFFECT_STATE_DEPTH: u32 = 0x3c;
/// `d9f70`'s frame below its entry `ESP`, and the slots of the call it makes.
const CHECK_FRAME: u32 = 0x20;
const REGION_COUNT_AT: u32 = 4;
const REGION_LIST_AT: u32 = 0xc;
const REGION_FIRST_AT: u32 = 8;
const REGION_SECOND_AT: u32 = 4;

/// The state flags ([`State::FLAGS`]).
mod flag {
    /// The state depletes the object unless the object test refuses.
    pub const DEPLETES: u32 = 1 << 0;
    /// Bits 1 to 4, which or bits 0 to 3 into the body's gate flags.
    pub const GATE_BITS: [(u32, u8); 4] = [(1 << 1, 1), (1 << 2, 2), (1 << 3, 4), (1 << 4, 8)];
    /// Bits 5 and 6 mark the barrel (bit 5 clear passes the flag).
    pub const BARREL_MARK: u32 = 0x60;
    pub const BARREL_MARK_OFF: u32 = 1 << 5;
    /// Bit 7: the kill.
    pub const KILL: u32 = 1 << 7;
    /// Bits 8 and 9 clear the barrel (bit 8 clear passes the flag).
    pub const BARREL_CLEAR: u32 = 0x300;
    pub const BARREL_CLEAR_OFF: u32 = 1 << 8;
    /// Bit 10 and bits 11 to 15, which or into a vehicle's state bits.
    pub const VEHICLE_FIRST: u32 = 1 << 10;
    pub const VEHICLE_BITS: [(u32, u8); 5] =
        [(1 << 11, 2), (1 << 12, 4), (1 << 13, 8), (1 << 14, 0x10), (1 << 15, 0x20)];
    /// Bit 16: the state depletes when the game type allows and the object test passes.
    pub const DEPLETES_IN_MODE: u32 = 1 << 16;
    /// Bit 17: the state detaches or detonates the object.
    pub const DETACHES: u32 = 1 << 17;
    /// Bit 19: the state depletes the children.
    pub const DEPLETES_CHILDREN: u32 = 1 << 19;
    /// Bit 20: the effect's byte.
    pub const EFFECT_SHIFT: u32 = 20;
    /// Bit 21: which side of the amount the state is for.
    pub const SIDE: u32 = 1 << 21;
    /// Bit 22: sets the frame's `0x400`.
    pub const SETS_FRAME_BLOCK: u32 = 1 << 22;
    /// Bits 23 and 24: the states a frame with and without `0x400` blocks.
    pub const BLOCKED_PLAIN: u32 = 1 << 23;
    pub const BLOCKED_FRAMED: u32 = 1 << 24;
}

/// The frame's `0x400`: set by a state with [`flag::SETS_FRAME_BLOCK`].
const FRAME_BLOCK: u32 = 0x400;
/// The frame flags a depletion sets (`1`) and a kill outside mode 4 (`4`).
const FRAME_DEPLETED: u32 = 1;
const FRAME_KILLED: u32 = 4;
/// The entity marks `da110` tells the replica.
const ENTITY_MARKS: [u32; 2] = [0x100, 0x200];
/// The body flags bit 0 a kill outside the game sets.
const KILLED: u32 = 1;
/// The body flags bit 26 a child needs for the children's depletion.
const TAKES_PARENT_DAMAGE: u32 = 1 << 26;
/// The seat row's flags bit 19.
const SEAT_RELEASES: u32 = 1 << 19;
/// The section flags bit 2 (`+4`): an open section is tested by the object test.
const SECTION_TESTED: u8 = 4;
const SECTION_FLAG_BYTE: Off<u8> = Off::new(4);
/// The game type in which the game-type depletion applies.
const RULED_GAME_TYPE: u32 = 1;
const GAME_TYPE: Off<u32> = Off::new(8);

/// The players table's data pointer, its rows and the row's word.
const PLAYER_DATA: Off<u32> = Off::new(0x44);
guest_layout::layout! {
    /// A row of the players table.
    struct PlayerRow: 0x21c {
        /// The word the request is looked up by, all ones for none.
        REQUEST_WORD request_word @ 0x28: u16,
    }
}
/// A row of the requests table.
const REQUEST_SIZE: u32 = 0x1b0;
const REQUEST_ROW: u32 = 0x150;

guest_layout::layout! {
    /// A body's record of one damage section.
    struct SectionState: 8 {
        /// A bit per state taken.
        TAKEN taken @ 0x00: u16,
        /// The level byte, 255 when the section's states open.
        LEVEL level @ 0x02: u8,
        /// The pending word: the state in its low three bits, the ticks above.
        PENDING pending @ 0x04: u16,
        PENDING_BYTE pending_byte @ 0x04: u8,
        /// Ticks until the level may rise.
        TIMER timer @ 0x06: u16,
    }
}

guest_layout::layout! {
    /// A row `ba690` lists for each region.
    struct RegionRow: 8 {
        /// The region's level byte.
        LEVEL level @ 0x01: u8,
    }
}

/// The body's two region masks the states or into (`+e0`, `+e2`).
pub(super) const BODY_MASK_LOW: Off<u16> = Off::new(0xe0);
pub(super) const BODY_MASK_HIGH: Off<u16> = Off::new(0xe2);
/// The frame's two region masks.
const FRAME_MASK_LOW: Off<u16> = InstanceFrame::WORD_A;
const FRAME_MASK_HIGH: Off<u16> = InstanceFrame::WORD_B;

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
    let rate = f32::from(h.field(h.read_u32(GAME_TIME), TICKS_PER_SECOND));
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
    let offset = i32::from(h.field(body, ObjectCore::DAMAGE_SECTIONS_OFFSET)) as u32;
    body.wrapping_add(offset).wrapping_add(index.wrapping_mul(SectionState::SIZE))
}

/// The information's section `index`.
fn section_of<H: Callout>(h: &H, info: u32, index: u32) -> u32 {
    index.wrapping_mul(Section::SIZE).wrapping_add(h.field(info, Information::DAMAGE_SECTIONS))
}

/// The state `state`'s entry of the information's section `index`.
fn entry_of<H: Callout>(h: &H, info: u32, index: u32, state: u32) -> u32 {
    let states = h.field(section_of(h, info, index), Section::INSTANT_RESPONSES);
    state.wrapping_mul(State::SIZE).wrapping_add(states)
}

/// `d9d60(eax: flags >> 20 with `al` its bit 0, ecx, edx: object; stack:
/// effect, owner)`.
async fn state_effect<H: Callout + Send>(h: &mut H, flags: u32, ecx: u32, object: u32, effect: u32, owner: u32) {
    let s = flags >> flag::EFFECT_SHIFT;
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

/// `d0590`, the iterator's start, inline: over the children of `object`
/// whose first is `first`.
fn start_children<H: Callout>(h: &mut H, iterator: u32, object: u32, first: u32) {
    h.set_field(iterator, ChildIterator::OBJECT, object);
    h.set_field(iterator, ChildIterator::CHILD, u32::MAX);
    h.set_field(iterator, ChildIterator::WORD, 0xffff);
    h.set_field(iterator, ChildIterator::NEXT, first);
}

/// `d9f70 (eax: section, ecx: state, edx: information; stack: object) ->
/// al`, entered at `e`. `ba690` fills the count over the object's argument
/// slot and the list (`8` bytes a region) below the frame; the state
/// passes when its region is negative, past the count, or holds a byte
/// `+1` under the state's new state.
pub async fn state_check<H: Callout + Send>(h: &mut H, e: u32, index: u32, state: u32, info: u32, object: u32) -> bool {
    h.enter(e.wrapping_sub(CHECK_FRAME));
    h.write_u32(e.wrapping_add(REGION_COUNT_AT), object);
    let entry = entry_of(h, info, index, state);
    let c = GuestCall::new(REGIONS)
        .eax(object)
        .ebx(e.wrapping_sub(REGION_FIRST_AT))
        .edi(e.wrapping_sub(REGION_SECOND_AT))
        .esi(e.wrapping_add(REGION_COUNT_AT))
        .args([e.wrapping_sub(REGION_LIST_AT)]);
    h.call("damage state regions ba690", c).await;
    let region = h.field(entry, State::RUNTIME_REGION_INDEX);
    if region < 0 || i32::from(region) >= h.read_u32(e.wrapping_add(REGION_COUNT_AT)) as i32 {
        return true;
    }
    let list = h.read_u32(e.wrapping_sub(REGION_LIST_AT));
    let level = h.field(list.wrapping_add((i32::from(region) as u32).wrapping_mul(RegionRow::SIZE)), RegionRow::LEVEL) as i8;
    i16::from(level) < h.field(entry, State::NEW_STATE) as i16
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
    let flags_at = State::FLAGS.at(entry);

    // `da167`: the notice and the two attachment marks.
    if h.mode() != MODE_SILENT {
        h.call("damage state notice a8360", GuestCall::new(STATE_NOTICE).esi(object).args([index, state, 0])).await;
        for bits in ENTITY_MARKS {
            let word = h.field(h.body(o), ObjectCore::ENTITY);
            if word != u32::MAX {
                h.call("damage state attach b58c0", GuestCall::new(ATTACH).args([word, bits])).await;
            }
        }
    }
    let taken = record_of(h, body, index);
    or_u16(h, SectionState::TAKEN.at(taken), shl(state) as u16);

    // `da1ec`: the region's state, and the seats a unit's region frees.
    if h.field(entry, State::RUNTIME_REGION_INDEX) as u16 != 0xffff && h.field(entry, State::NEW_STATE) != 0xffff {
        // `xor dl, dl` with `edx` the body.
        h.call("damage state replica settle b9b90", GuestCall::new(REPLICA_SETTLE).edx(body & !0xff).args([object])).await;
        let (new_state, region) = (
            i32::from(h.field(entry, State::NEW_STATE) as i16) as u32,
            i32::from(h.field(entry, State::RUNTIME_REGION_INDEX)) as u32,
        );
        h.call("damage state region ba6f0", GuestCall::new(REGION_STATE).args([object, region, new_state, 0])).await;
        if shl(h.field(body, ObjectCore::BODY_KIND).into()) & 3 != 0 && h.field(entry, State::NEW_STATE) as i16 >= 3 {
            let def = h.definition(h.field(body, ObjectCore::DEFINITION).0);
            let first = h.field(h.body(o), ObjectCore::FIRST_CHILD).0;
            start_children(h, iterator, object, first);
            while next_child(h, iterator).await {
                let word = h.field(iterator, ChildIterator::WORD);
                if word == 0xffff {
                    continue;
                }
                let row = sx16(word).wrapping_mul(VehiSeats::SIZE).wrapping_add(h.field(def, Vehi::SEATS));
                if h.field(row, VehiSeats::FLAGS) & SEAT_RELEASES != 0
                    && h.field(row, VehiSeats::INVISIBLE_SEAT_REGION_INDEX) as u32
                        == sx16(h.field(entry, State::RUNTIME_REGION_INDEX) as u16)
                {
                    let child = h.field(iterator, ChildIterator::CHILD);
                    h.call("damage state child release b9c60", GuestCall::new(CHILD_RELEASE).eax(child).args([0])).await;
                }
            }
        }
    }

    // `da2cd`: the effect and the spawn.
    let effect = h.field(entry, State::TRANSITION_EFFECT).0;
    if effect != u32::MAX {
        let (flags, ecx) = (h.read_u32(flags_at), h.field(entry, State::EFFECT_MARKER_NAME));
        state_effect(h, flags, ecx, object, effect, owner).await;
    }
    if h.mode() != MODE_SILENT {
        let spawn = h.field(entry, State::TRANSITION_DAMAGE_EFFECT).0;
        if spawn != u32::MAX {
            // The byte goes in the section's argument slot, which holds 1.
            let byte = h.field(info, Information::RESPONSE_DAMAGE_REPORTING_TYPE) & 0x3f;
            let second = h.field(entry, State::DAMAGE_EFFECT_MARKER_NAME);
            // `d9e70` runs as Rust, entered below the frame and its three
            // arguments; `ecx` is the slot's word.
            let at = below(e.wrapping_sub(STATE_FRAME), 3);
            state_tail::spawn(h, at, owner, object, u32::from(byte), spawn, second, byte).await;
        }
    }

    // `da333`: the body's bits and the frame's.
    for (bit, v) in flag::GATE_BITS {
        if h.read_u8(flags_at) as u32 & bit != 0 {
            or_u8(h, ObjectCore::GATE_FLAGS.at(body), v);
        }
    }
    if h.read_u32(flags_at) & flag::SETS_FRAME_BLOCK != 0 {
        or_u32(h, InstanceFrame::FLAGS.at(frame), FRAME_BLOCK);
    }
    let flags = h.read_u32(flags_at);
    // da374 loads the table before either barrel call. The detonation
    // below sees that same pointer even if a call changed the global.
    let objects = h.read_u32(super::owner_chain::global::OBJECTS);
    if flags & flag::BARREL_MARK != 0 {
        let pass = u32::from(flags & flag::BARREL_MARK_OFF == 0);
        barrel(h, object, pass, BARREL_MARK, "damage state barrel mark 100390").await;
    }
    let flags = h.read_u32(flags_at);
    if flags & flag::BARREL_CLEAR != 0 {
        let pass = u32::from(flags & flag::BARREL_CLEAR_OFF == 0);
        barrel(h, object, pass, BARREL_CLEAR, "damage state barrel clear 1003e0").await;
    }
    if h.read_u32(flags_at) & flag::DETACHES != 0 {
        let t = shl(h.field(h.header(o), Header::KIND).into());
        if t & 0x1c != 0 {
            h.call("damage state detached 10d4e0", GuestCall::new(DETACHED).edx(object)).await;
        } else if t & 0x20 != 0 {
            let c = GuestCall::new(DETONATE)
                .ebx(entry)
                .esi((object & 0xffff).wrapping_mul(Header::SIZE))
                .edi(objects)
                .args([object, 0, 0]);
            h.call("damage state detonate fc330", c).await;
        }
    }
    let header = h.header(o);
    if shl(h.field(header, Header::KIND).into()) & 2 != 0 {
        let at = VehiclePart::DAMAGE_STATE_BITS.at(kind_part(h.field(header, Header::BODY)));
        if h.read_u32(flags_at) & flag::VEHICLE_FIRST != 0 {
            or_u16(h, at, 1);
        }
        for (bit, v) in flag::VEHICLE_BITS {
            if h.read_u32(flags_at) & bit != 0 {
                or_u8(h, at, v);
            }
        }
    }

    // `da4df`: the depletion.
    let flags = h.read_u32(flags_at);
    let deplete = if flags & flag::DEPLETES != 0 {
        !object_test(h, object, 0).await
    } else if flags & flag::DEPLETES_IN_MODE != 0 {
        h.field(h.read_u32(GAME_MODE_RECORD), GAME_TYPE) != RULED_GAME_TYPE || !object_test(h, object, 1).await
    } else {
        false
    };
    if deplete {
        h.set_field(body, ObjectCore::HEALTH, 0.0);
        h.call("damage state deplete d6800", GuestCall::new(DEPLETE).args([object, owner, 1, 0])).await;
        or_u32(h, InstanceFrame::FLAGS.at(frame), FRAME_DEPLETED);
    }

    // `da532`: the kill.
    if h.read_u8(flags_at) as u32 & flag::KILL != 0 {
        if h.mode() == MODE_SILENT {
            let b = h.body(o);
            if h.field(b, ObjectCore::BODY_FLAGS) & KILLED == 0 {
                if h.call("damage state root flag b9d20", GuestCall::new(ROOT_FLAG).eax(object)).await.eax & 0xff != 0 {
                    h.call("damage state wake bef30", GuestCall::new(WAKE).ebx(entry).args([object, 1, 0, 0, 0])).await;
                }
                or_u32(h, ObjectCore::BODY_FLAGS.at(b), KILLED);
                h.call("damage state announce b8b70", GuestCall::new(ANNOUNCE).esi(object)).await;
            }
        } else {
            or_u32(h, InstanceFrame::FLAGS.at(frame), FRAME_KILLED);
        }
    }

    // `da594`: the children's depletion.
    if h.read_u32(flags_at) & flag::DEPLETES_CHILDREN != 0 {
        let mut child = h.field(body, ObjectCore::FIRST_CHILD).0;
        while child != u32::MAX {
            let cb = h.body(Datum(child));
            if h.field(cb, ObjectCore::BODY_FLAGS) & TAKES_PARENT_DAMAGE != 0 {
                h.call("damage state deplete d6800", GuestCall::new(DEPLETE).args([child, owner, 1, 0])).await;
            }
            child = h.field(cb, ObjectCore::NEXT_SIBLING).0;
        }
    }

    regions(h, e, info, entry, body, frame);
    seats(h, entry, body, object, iterator, block, frame).await;

    // `da811`: the end.
    let end = h.field(entry, State::DESTROYED_CHILD_OBJECT_MARKER_NAME);
    if end != u32::MAX && end != 0 {
        state_tail::end(h, below(e.wrapping_sub(STATE_FRAME), 1), object, end).await;
    }
}

/// `100390` / `1003e0 (eax: weapon, ecx: flag)` on the unit's weapon in
/// hand (`UnitPart::WEAPON_INDEX` into `UnitPart::WEAPONS`), or on a weapon
/// itself.
async fn barrel<H: Callout + Send>(h: &mut H, object: u32, flag: u32, target: u32, what: &'static str) {
    let header = h.header(Datum(object));
    let t = shl(h.field(header, Header::KIND).into());
    let weapon = if t & 3 != 0 {
        let b = kind_part(h.field(header, Header::BODY));
        let slot = h.field(b, UnitPart::WEAPON_INDEX);
        if slot == -1 {
            return;
        }
        let w = h.element(b, UnitPart::WEAPONS, i32::from(slot) as u32);
        if w.0 == u32::MAX {
            return;
        }
        w.0
    } else if t & 4 != 0 {
        object
    } else {
        return;
    };
    h.call(what, GuestCall::new(target).eax(weapon).ecx(flag)).await;
}

/// `da5e8`: the frame's region masks by the state's key `+3c`: the bit of
/// the information's constraint (a group) when one has it, else the jump
/// table `0xda848` on the case `+2`.
fn regions<H: Callout>(h: &mut H, e: u32, info: u32, entry: u32, body: u32, frame: u32) {
    let key = h.field(entry, State::CONSTRAINT_GROUP_NAME);
    if key == 0 || key == u32::MAX {
        return;
    }
    let n = h.field(info, Information::DAMAGE_CONSTRAINTS_COUNT);
    let mut found = None;
    if n > 0 {
        let list = h.field(info, Information::DAMAGE_CONSTRAINTS);
        found = (0..n).find(|&i| h.field(list.wrapping_add(i as u32 * Constraint::SIZE), Constraint::DAMAGE_CONSTRAINT_NAME) == key);
    }
    let (low, high) = (FRAME_MASK_LOW.at(frame), FRAME_MASK_HIGH.at(frame));
    if let Some(i) = found {
        let case = h.field(entry, State::CONSTRAINT_DAMAGE_TYPE);
        if case != 0 {
            or_u16(h, if case > 2 { high } else { low }, shl(i as u32) as u16);
        }
        return;
    }
    let case = h.field(entry, State::CONSTRAINT_DAMAGE_TYPE);
    match case {
        0 => {}
        1 | 3 => {
            let (word, at) = if case == 1 { (BODY_MASK_LOW, low) } else { (BODY_MASK_HIGH, high) };
            let word = u32::from(h.field(body, word));
            state_tail::regions(h, below(e.wrapping_sub(STATE_FRAME), 4), info, entry, word, at);
        }
        2 | 4 => {
            let (word, at) = if case == 2 { (BODY_MASK_LOW, low) } else { (BODY_MASK_HIGH, high) };
            let word = h.field(body, word);
            mask(h, info, entry, word, at);
        }
        _ => logging::gap!((), "damage state da110: region case {case} is past the jump table 0xda848 (retail jumps into its padding)"),
    }
}

/// `daa50 (eax: information, esi: mask, di: word; stack: entry)`, inline:
/// each constraint whose group is the state's and whose bit the word does
/// not hold sets its bit in the mask.
fn mask<H: Callout>(h: &mut H, info: u32, entry: u32, word: u16, at: u32) {
    let mut i = 0u32;
    while (i as i32) < h.field(info, Information::DAMAGE_CONSTRAINTS_COUNT) {
        let list = h.field(info, Information::DAMAGE_CONSTRAINTS);
        let row = list.wrapping_add(i.wrapping_mul(Constraint::SIZE));
        if h.field(row, Constraint::DAMAGE_CONSTRAINT_GROUP_NAME) == h.field(entry, State::CONSTRAINT_GROUP_NAME)
            && u32::from(word) & shl(i) == 0
        {
            or_u16(h, at, shl(i) as u16);
        }
        i += 1;
    }
}

/// `da69a`: a unit's seats under the state's ejecting seat label: each
/// child in the seat the definition's rows name is told (`b7360`), handed
/// to the seat callback with a block whose first word is `0x1e`, and its
/// player's request (`1e6980`) gets the block's first word and the frame's
/// word with the callback's `al` in its low byte.
#[allow(clippy::too_many_arguments)]
async fn seats<H: Callout + Send>(h: &mut H, entry: u32, body: u32, object: u32, iterator: u32, block: u32, frame: u32) {
    let key = h.field(entry, State::EJECTING_SEAT_LABEL);
    if key == 0 || key == u32::MAX || shl(h.field(body, ObjectCore::BODY_KIND).into()) & 3 == 0 {
        return;
    }
    let def = h.definition(h.field(body, ObjectCore::DEFINITION).0);
    let n = h.field(def, Vehi::SEATS_COUNT);
    let mut seat = 0i32;
    if n > 0 {
        let rows = h.field(def, Vehi::SEATS);
        while seat < n && h.field((seat as u32).wrapping_mul(VehiSeats::SIZE).wrapping_add(rows), VehiSeats::LABEL) != key {
            seat += 1;
        }
    }
    if seat == n {
        return;
    }
    h.set_field(iterator, ChildIterator::CHILD, u32::MAX);
    h.set_field(iterator, ChildIterator::WORD, 0xffff);
    h.set_field(iterator, ChildIterator::OBJECT, object);
    let first = h.field(h.body(Datum(object)), ObjectCore::FIRST_CHILD).0;
    h.set_field(iterator, ChildIterator::NEXT, first);
    // The frame's argument slot, whose low byte the callback's `al` takes.
    let mut slot = frame;
    while next_child(h, iterator).await {
        if i32::from(h.field(iterator, ChildIterator::WORD) as i16) != seat {
            continue;
        }
        let child = h.field(iterator, ChildIterator::CHILD);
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
        let player = h.field(kind_part(h.body(Datum(child))), UnitPart::PLAYER).0;
        if player == u32::MAX {
            continue;
        }
        let row = h.field(h.read_u32(PLAYERS), PLAYER_DATA).wrapping_add((player & 0xffff).wrapping_mul(PlayerRow::SIZE));
        let word = h.field(row, PlayerRow::REQUEST_WORD);
        if word == 0xffff {
            continue;
        }
        let request = sx16(word).wrapping_mul(REQUEST_SIZE).wrapping_add(h.read_u32(REQUESTS)).wrapping_add(REQUEST_ROW);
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
    let word = u32::from(h.field(record, SectionState::PENDING));
    if word & 0xfff8 != 0 && word & 7 != i {
        state(h, e_state, word & 7, info, object, owner, index, frame).await;
    }
    let x = (u32::from(h.field(record, SectionState::PENDING_BYTE)) ^ i) & 7;
    let v = h.field(record, SectionState::PENDING) ^ x as u16;
    h.set_field(record, SectionState::PENDING, v);
    let delay = h.field(entry, State::RESPONSE_DELAY);
    let n = ticks(h, delay);
    let low = u32::from(h.field(record, SectionState::PENDING_BYTE)) & 7;
    h.set_field(record, SectionState::PENDING, (low | (n as u32) << 3) as u16);
    let effect = h.field(entry, State::DELAY_EFFECT).0;
    if effect != u32::MAX {
        let (flags, ecx) = (h.field(entry, State::FLAGS), h.field(entry, State::DELAY_EFFECT_MARKER_NAME));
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
    let section = section_of(h, info, index);
    if (index as i32) < 0 || index as i32 >= (sx16(h.field(body, ObjectCore::DAMAGE_SECTIONS_SIZE)) >> 3) as i32 {
        return;
    }
    let record = record_of(h, body, index);
    let count = h.field(section, Section::INSTANT_RESPONSES_COUNT);
    let (mut top, mut next) = (h.f32_at(IMAGE_ONE), 0.0f32);
    // `[esp+13h]`: every state is taken, or the first open one is at 0.
    let mut open = true;
    if count > 0 {
        let taken = u32::from(h.field(record, SectionState::TAKEN));
        let states = h.field(section, Section::INSTANT_RESPONSES);
        for i in 0..count as u32 {
            let at = states.wrapping_add(i * State::SIZE);
            if taken & shl(i) == 0 {
                next = h.field(at, State::DAMAGE_THRESHOLD);
                open = next == 0.0;
                break;
            }
            top = h.field(at, State::DAMAGE_THRESHOLD);
        }
    }
    let span = top - next;
    let floor = h.f32_at(SPAN_FLOOR);
    let q = amount / if span > floor { span } else { floor };
    if q > 0.0 {
        let level = cvtt(q * h.f32_at(LEVEL_SCALE) + f32::from(h.field(record, SectionState::LEVEL)));
        h.set_field(record, SectionState::LEVEL, level.clamp(0, 255) as u8);
        let timer = h.field(section, Section::STUN_TIME);
        let n = ticks(h, timer);
        h.set_field(record, SectionState::TIMER, n as u16);
    }
    if h.field(record, SectionState::LEVEL) != 0xff {
        return;
    }
    h.set_field(record, SectionState::LEVEL, 0);
    if h.field(section, Section::INSTANT_RESPONSES_COUNT) <= 0 {
        return;
    }
    let mut first: Option<f32> = None;
    let mut i = 0u32;
    loop {
        if u32::from(h.field(record, SectionState::TAKEN)) & shl(i) == 0 {
            let entry = h.field(section, Section::INSTANT_RESPONSES).wrapping_add(i.wrapping_mul(State::SIZE));
            let threshold = h.field(entry, State::DAMAGE_THRESHOLD);
            match first {
                None => first = Some(threshold),
                Some(f) if !(threshold == f) => return,
                Some(_) => {}
            }
            let mut go = true;
            let mut mark = false;
            if open && h.field(section, SECTION_FLAG_BYTE) & SECTION_TESTED != 0 && object_test(h, object, 0).await {
                go = false;
            }
            if !state_check(h, e.wrapping_sub(CHECK_DEPTH), index, i, info, object).await {
                go = false;
                mark = true;
            }
            let side = amount > h.field(entry, State::TOTAL_DAMAGE_THRESHOLD);
            let flags = h.field(entry, State::FLAGS);
            if side == (flags & flag::SIDE != 0) {
                go = false;
                mark = true;
            }
            let blocked =
                if h.field(frame, InstanceFrame::FLAGS) & FRAME_BLOCK != 0 { flag::BLOCKED_FRAMED } else { flag::BLOCKED_PLAIN };
            if flags & blocked != 0 {
                go = false;
                mark = true;
            }
            let skipped = !(h.field(entry, State::SKIP_FRACTION) == 0.0) && {
                let d = draw(h);
                f64::from(h.field(entry, State::SKIP_FRACTION)) > d
            };
            if skipped || (!go && mark) {
                or_u16(h, SectionState::TAKEN.at(record), shl(i) as u16);
            } else if go {
                let e_state = e.wrapping_sub(AMOUNT_STATE_DEPTH);
                if h.field(entry, State::RESPONSE_DELAY) > 0.0 {
                    pend(h, e_state, record, entry, i, info, object, owner, index, frame).await;
                } else {
                    state(h, e_state, i, info, object, owner, index, frame).await;
                }
            }
        }
        i += 1;
        if i as i32 >= h.field(section, Section::INSTANT_RESPONSES_COUNT) {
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
    let section = section_of(h, info, index);
    let record = record_of(h, body, index);
    let mut i = 0u32;
    while (i as i32) < h.field(section, Section::INSTANT_RESPONSES_COUNT) {
        'state: {
            if u32::from(h.field(record, SectionState::TAKEN)) & shl(i) != 0 {
                break 'state;
            }
            let entry = h.field(section, Section::INSTANT_RESPONSES).wrapping_add(i.wrapping_mul(State::SIZE));
            if !(h.field(entry, State::DAMAGE_THRESHOLD) == 0.0) {
                break 'state;
            }
            if !(h.field(entry, State::SKIP_FRACTION) == 0.0) {
                let d = draw(h);
                if f64::from(h.field(entry, State::SKIP_FRACTION)) > d {
                    break 'state;
                }
            }
            let one = h.f32_at(IMAGE_ONE);
            let side = h.field(entry, State::TOTAL_DAMAGE_THRESHOLD);
            let flags = h.field(entry, State::FLAGS);
            if one > side && flags & flag::SIDE != 0 {
                break 'state;
            }
            if h.field(entry, State::TOTAL_DAMAGE_THRESHOLD) > one && h.field(entry, State::FLAGS) & flag::SIDE == 0 {
                break 'state;
            }
            let blocked = if h.field(frame, InstanceFrame::FLAGS) & FRAME_BLOCK != 0 {
                h.read_u8(State::FLAGS.at(entry).wrapping_add(3)) & 1 != 0
            } else {
                h.field(entry, State::FLAGS) & flag::BLOCKED_PLAIN != 0
            };
            if blocked {
                break 'state;
            }
            let e_state = e.wrapping_sub(EFFECT_STATE_DEPTH);
            if h.field(entry, State::RESPONSE_DELAY) > 0.0 {
                pend(h, e_state, record, entry, i, info, object, owner, index, frame).await;
            } else {
                state(h, e_state, i, info, object, owner, index, frame).await;
            }
        }
        i += 1;
    }
    h.set_field(record, SectionState::LEVEL, 0xff);
}
