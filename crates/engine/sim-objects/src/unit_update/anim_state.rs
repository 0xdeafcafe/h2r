//! `1103a0 (unit, name, byte: stack) -> al`, `ret 0xc`: whether the unit
//! may start the animation `name`, from its overlay (the animation block's
//! `A+7c`) and its channel name (`C+a4`), as a kernel over a [`Callout`]
//! host, transcribed from `h2 disasm` (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Unit callouts"). `C` is the unit's channels block (body plus the word
//! at `+33e`), `A` its animation block (body plus the word at `+12a`).
//!
//! Its callers are the unit animation state `111650` (typed, runs the
//! kernel directly) and `10ff40` (lifted, a guest call to the entry). Both
//! read `al` only; the kernel answers retail's whole `eax`, the channel
//! name with `al` replaced. Its one guest call is `c7070 (ecx unit) -> al`
//! at `E-1c`, given `eax` as retail leaves it (`c7070` keeps its upper
//! bytes); the kernel tests its `al`, and the rest is dead after.
//!
//! No float work.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use guest_layout::Off;

use super::anim_leaves::{anim_block, callee, channels};
use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::scenery::block_tail;
use crate::unit_part::UnitPart;

const NONE: u32 = u32::MAX;

/// Animation block `+14`: bit 4 is the held flag.
const BLOCK_HELD: Off<u8> = Off::new(0x14);
/// Channels block `+a4`: the channel name.
const CHANNEL_NAME: Off<u32> = Off::new(0xa4);
/// Channels block `+b0`: bit 4 is the held flag.
const CHANNEL_HELD_FLAGS: Off<u8> = Off::new(0xb0);
/// A held weapon's body `+17c`: a signed word; above 0 clears the seat flag.
const WEAPON_WORD: Off<i16> = Off::new(0x17c);

/// `1103a0`'s frame (`sub esp, 0ch` and four pushes): its call to `c7070`
/// is made this far below the entry `ESP`.
pub const FRAME: u32 = 0x1c;

/// What the overlay name makes of the answer before the channel test: the
/// targets of `1103a0`'s switch on `A+7c` (`11053a`, `110496`, `11083a`,
/// `110863`, `1107a5`, `1105bb`, `110625`, `1106a3`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Overlay {
    /// 1 (the argument slot's byte, set to 1 on entry).
    Yes,
    /// The held flag.
    Held,
    /// 1 for the name `600008c`, else the held flag.
    Held8c,
    /// The seat flag.
    Seat,
    /// 0.
    No,
    /// 1 for a name in [`STEP_NAMES`], else the held flag.
    Step,
    /// 1 for `c000043` or `d000042`, else the held flag.
    Turn,
    /// The byte argument for the name `400000c`, else 1.
    Arg,
}

/// The names [`Overlay::Step`] answers 1 for.
const STEP_NAMES: [u32; 7] = [0x0600_008d, 0x0600_008e, 0x0900_001f, 0x0900_0020, 0x0900_06b2, 0x0c00_0043, 0x0d00_0042];

/// The overlay's rule: the compare tree at `1104a1` and the byte table at
/// `110a70` (names `a000010`..`a000040`). The jumps compare signed; the
/// sets are exact.
fn overlay_rule(name: u32) -> Overlay {
    use Overlay::*;
    match name {
        0x0400_076c | 0x0400_076d | 0x0500_0768..=0x0500_076b | 0x0600_005f | 0x0700_002c | 0x0700_0543 | 0x0700_076e
        | 0x0800_076f | 0x0a00_003e | 0x0a00_022d | 0x0a00_0767 | 0x0b00_022e | 0x0d00_0021 | 0x0d00_002b | 0x0d00_022c
        | 0x0e00_002a | 0x0e00_00c3 | 0x1000_006c => Held8c,
        0x0500_000a | 0x0500_0024 | 0x0a00_0040 | 0x0a00_05b9 | 0x0b00_05b2 | 0x0c00_0073 | 0x0c00_0075 | 0x0c00_0077
        | 0x0c00_06b3 | 0x0c00_06cd | 0x0e00_0038 | 0x0e00_067d | 0x1100_0074 | 0x1100_0076 | 0x1400_05b3 => Seat,
        0x0400_004a | 0x0500_00c3 | 0x0600_00cc | 0x0600_00cd | 0x0600_06ac | 0x0800_00c4 | 0x0900_0011 | 0x0900_0012
        | 0x0900_06b2 | 0x0a00_0010 | 0x0a00_0013 | 0x0a00_002d | 0x0b00_002e | 0x0e00_00c2 => Held,
        0x0800_001c | 0x0a00_001d | 0x0b00_05b8 | 0x0c00_05b7 | 0x0e00_003b | 0x0f00_003a => No,
        0x0600_008c => Step,
        0x0600_008d | 0x0600_008e | 0x0c00_0043 | 0x0d00_0042 => Turn,
        0x0700_005c | 0x0700_005d | 0x0800_061e | 0x0900_000e | 0x0a00_000f => Arg,
        _ => Yes,
    }
}

/// The channel names after which the name set [`LAST_NAMES`] answers 1,
/// and the rest the held flag of the channels block (`11090d`).
const CHANNEL_HELD: [u32; 3] = [0x0a00_022d, 0x0b00_022e, 0x0d00_022c];
/// The channel names after which [`LAST_NAMES`] answers 1 and the rest
/// the seat flag (`1109c2`).
const CHANNEL_SEAT: [u32; 16] = [
    0x0500_000a, 0x0a00_0040, 0x0a00_05b9, 0x0b00_05b2, 0x0c00_0073, 0x0c00_0075, 0x0c00_0077, 0x0c00_06b3, 0x0c00_06cd,
    0x0d00_0021, 0x0e00_0038, 0x0e00_067d, 0x1000_006c, 0x1100_0074, 0x1100_0076, 0x1400_05b3,
];
/// The names both channel tests answer 1 for.
const LAST_NAMES: [u32; 11] = [
    0x0400_000c, 0x0600_008c, 0x0900_000e, 0x0900_0015, 0x0900_0016, 0x0900_001f, 0x0900_0020, 0x0900_06b2, 0x0a00_000f,
    0x0a00_0014, 0x0a00_0017,
];

/// What a seat byte of the body names.
enum Seat {
    /// The byte is `ff`.
    NoByte,
    /// The word it picks is none.
    NoWord,
    /// The word and its object's body.
    Object { word: u32, body: u32 },
}

/// A held weapon of the body: the signed index byte `slot` picks one of the
/// unit's weapons.
fn seat_object<H: Callout>(h: &H, body: u32, slot: Off<i8>) -> Seat {
    let i = h.field(kind_part(body), slot);
    if i == -1 {
        return Seat::NoByte;
    }
    let word = h.element(kind_part(body), UnitPart::WEAPONS, i32::from(i) as u32).0;
    if word == NONE {
        return Seat::NoWord;
    }
    Seat::Object { word, body: h.body(Datum(word)) }
}

/// The signed word `+17c` of a body is above 0.
fn positive<H: Callout>(h: &H, body: u32) -> bool {
    h.field(body, WEAPON_WORD) > 0
}

/// `1103a0`. With the word `+13c` not none, the seat flag is set when the
/// object of the seat byte `+212` has its word `+17c` at most 0, and
/// cleared when the object of `+213` has it above 0; the held flag is bit
/// 4 of `A+14`. `c7070` answering 1 makes the first answer the held flag,
/// else the overlay's rule (`overlay_rule`) does (its byte argument
/// passes whole, not as 0 or 1). Then the channel name
/// `C+a4`: in `CHANNEL_HELD` the answer is 1 for a name in
/// `LAST_NAMES` and otherwise bit 4 of `C+b0` (with `+13c` not none); in
/// `CHANNEL_SEAT` 1 for those names and otherwise the seat flag; any
/// other keeps the first answer. `eax` is the channel name with `al` the
/// answer.
///
/// `entry` is the entry `ESP` of a guest call: retail keeps its locals in
/// its frame (`+13c` at `E-4`, `C` at `E-8`, a zero byte at `E-9`, the
/// seat flag at `E-a`) and its answer of 1 in the argument slot's low byte
/// `E+4`, and the kernel writes them all.
pub async fn name_allowed<H: Callout>(h: &mut H, entry: Option<u32>, unit: Datum, name: u32, byte: u8) -> u32 {
    let body = h.body(unit);
    let c = channels(h, body);
    let a = anim_block(h, body);
    let seat_word = h.field(kind_part(body), UnitPart::PLAYER).0;
    let (mut held, mut seat) = (false, false);
    // `eax` as retail leaves it at its call to `c7070` (which keeps its
    // upper bytes): the last word the seat reads loaded.
    let mut eax = seat_word;
    if seat_word != NONE {
        eax = match seat_object(h, body, UnitPart::WEAPON_INDEX) {
            Seat::NoByte => body,
            Seat::NoWord => NONE,
            Seat::Object { word: _, body: o } => {
                seat = !positive(h, o);
                o
            }
        };
        eax = match seat_object(h, body, UnitPart::LEFT_WEAPON_INDEX) {
            Seat::NoByte => (eax & 0xffff_0000) | 0xffff,
            Seat::NoWord => NONE,
            Seat::Object { word, body: o } => {
                if positive(h, o) {
                    seat = false;
                }
                word & 0xffff
            }
        };
        held = h.field(a, BLOCK_HELD) & 0x10 != 0;
    }
    if let Some(e) = entry {
        h.place(e.wrapping_sub(FRAME));
        h.write_u8(e.wrapping_add(4), 1);
        h.write_u32(e.wrapping_sub(4), seat_word);
        h.write_u32(e.wrapping_sub(8), c);
        h.write_u8(e.wrapping_sub(9), 0);
        h.write_u8(e.wrapping_sub(0xa), u8::from(seat));
    }
    let linked = h.call("unit overlay link c7070", GuestCall::new(callee::OVERLAY_LINK).eax(eax).ecx(unit.raw())).await;
    // `dl`: the flags are 0 or 1, the byte argument is passed whole.
    let either = |yes: bool| if yes { 1 } else { u8::from(held) };
    let first = if linked.eax as u8 != 0 {
        u8::from(held)
    } else {
        match overlay_rule(h.field(a, block_tail::OVERLAY_NAME)) {
            Overlay::Yes => 1,
            Overlay::Held => u8::from(held),
            Overlay::Held8c => either(name == 0x0600_008c),
            Overlay::Seat => u8::from(seat),
            Overlay::No => 0,
            Overlay::Step => either(STEP_NAMES.contains(&name)),
            Overlay::Turn => either(name == 0x0c00_0043 || name == 0x0d00_0042),
            Overlay::Arg if name == 0x0400_000c => byte,
            Overlay::Arg => 1,
        }
    };
    // The channel test at `110542`.
    let channel = h.field(c, CHANNEL_NAME);
    let last = LAST_NAMES.contains(&name);
    let answer = if CHANNEL_HELD.contains(&channel) {
        u8::from(last || (seat_word != NONE && h.field(c, CHANNEL_HELD_FLAGS) & 0x10 != 0))
    } else if CHANNEL_SEAT.contains(&channel) {
        u8::from(last || seat)
    } else {
        first
    };
    (channel & !0xff) | u32::from(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_sets_are_sorted_and_apart() {
        for set in [&STEP_NAMES[..], &CHANNEL_HELD[..], &CHANNEL_SEAT[..], &LAST_NAMES[..]] {
            assert!(set.windows(2).all(|w| w[0] < w[1]));
        }
        assert!(CHANNEL_HELD.iter().all(|n| !CHANNEL_SEAT.contains(n)));
    }

    #[test]
    fn the_byte_table_names_take_their_rules() {
        // `110a70`'s bytes: 0 `11074e`, 1 `1107a5`, 2 `11083a`, 3 `110863`,
        // 4 the default.
        let rules = [
            (0x10, Overlay::Held),
            (0x13, Overlay::Held),
            (0x1d, Overlay::No),
            (0x2d, Overlay::Held),
            (0x3e, Overlay::Held8c),
            (0x40, Overlay::Seat),
        ];
        for k in 0x10..=0x40u32 {
            let want = rules.iter().find(|r| r.0 == k).map_or(Overlay::Yes, |r| r.1);
            assert_eq!(overlay_rule(0x0a00_0000 + k), want, "a0000{k:02x}");
        }
    }
}
