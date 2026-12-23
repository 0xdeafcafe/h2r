//! `ca0b0 (object: stack 0, report: stack 1); ret 8`: a unit's answer to a
//! damage report, as a typed kernel over a [`Callout`] host, transcribed
//! from `h2 disasm` (docs/engine/sim-bridge/lifted-to-rust-map.md, "Unit
//! callouts"). The damage report calls it for a unit
//! (`sim_damage_appliers::report` in the bridge); every callee is one guest call, in
//! retail's order.
//!
//! `E` is the entry `ESP`, `S = E - 0xc8` the `ESP` after the prologue
//! (`sub esp, b8`, four pushes); retail's locals are at `S+10`..`S+c8` and
//! the kernel keeps them there, so a word retail reads wider than it wrote
//! (the flag byte `S+20` passed as a dword, the owner's team word `S+30`
//! copied as one) carries the same stack bytes. With `R` the report and
//! `D` the definition of its tag (`R+8`):
//!
//! 1. `S+18` is `R+48 + R+44`, the amount. With bit 7 of `R+4`: body
//!    `+134` gets bit 27; in the campaign (`[[4e6948]+8]` 1) with the byte
//!    `[4f55dd]` set, the globals' effect (`+20` of the block `+104` of
//!    `[4e034c]`, `[20]` with none) is played on the unit: the damage owner
//!    triple (body `+c4`, `+c8`, the word `+c2`) to `S+28`; with its
//!    definition's `+110` effect not none, `b9dd0`, `d6660`, `ba300` and
//!    `d6c80` build and apply its area notice at `S+40`; then `176780`.
//! 2. `badc0(object; 3)` with a player (`+13c`) whose local index (`+28` of
//!    its record) is not none: `153d10`.
//! 3. With the body's `+fc + +100` above zero, the injury notice: body
//!    `+2c8` the word `D+12`, `+2ca` the tick rate times `[43ff08]`
//!    rounded, `+2cc` the larger amount, `+2d0` the report's `+10`.
//! 4. The hit's callees in order: `d0e60`, `c98a0`, `15cbf0`, `ca700`,
//!    `1147e0`, `c86e0`, then `1c95d0` or `1c9c80` (the AI's or the
//!    injury's notice), `1c9e10`, the timed value's clamp (body `+2e4`,
//!    `+2e8`) and `caa60`, each behind the report's gates.

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, Off};
use sim_tags::generated::layout::{Item, Jpt};

use super::fistp;
use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::sse::Sse;
use crate::unit_part::UnitPart;

/// The entry `ESP` to `S`.
pub const FRAME_BYTES: u32 = 0xc8;

/// The guest functions.
pub mod callee {
    /// `eax` object, `esi` out: the object's position.
    pub const POSITION: u32 = 0x000b_9dd0;
    /// `edx` the notice; `(effect)`; `ret 4`.
    pub const NOTICE_BUILD: u32 = 0x000d_6660;
    /// `eax` the location out, `ecx` the object.
    pub const LOCATION: u32 = 0x000b_a300;
    /// `(notice, none)`; `ret 8`.
    pub const AREA: u32 = 0x000d_6c80;
    /// `edx` object, `ebx` the owner triple, `xmm0`; `(effect, 0, 0, 0)`.
    pub const EFFECT: u32 = 0x0017_6780;
    /// `eax` handle; `(mask)`; `ret 4`.
    pub const LOOKUP: u32 = 0x000b_adc0;
    pub const PLAYER_HIT: u32 = 0x0015_3d10;
    pub const HOLDER_NOTICE: u32 = 0x000d_0e60;
    pub const C98A0: u32 = 0x000c_98a0;
    pub const OWNER_HIT: u32 = 0x0015_cbf0;
    pub const CA700: u32 = 0x000c_a700;
    pub const HIT_SOUND: u32 = 0x0011_47e0;
    pub const TRIGGER_NOTICE: u32 = 0x000c_86e0;
    pub const AI_NOTICE: u32 = 0x001c_95d0;
    pub const INJURY: u32 = 0x001c_9c80;
    pub const AI_DAMAGE: u32 = 0x001c_9e10;
    pub const CAA60: u32 = 0x000c_aa60;
}
use callee::*;

/// Every guest function it calls.
pub const GUEST_CALLS: &[u32] = &[
    POSITION, NOTICE_BUILD, LOCATION, AREA, EFFECT, LOOKUP, PLAYER_HIT, HOLDER_NOTICE, C98A0, OWNER_HIT, CA700, HIT_SOUND,
    TRIGGER_NOTICE, AI_NOTICE, INJURY, AI_DAMAGE, CAA60,
];

/// The globals and constants it reads.
const TAGS: u32 = 0x004e_3b44;
const MODE_RECORD: u32 = 0x004e_6948;
const EFFECT_GATE: u32 = 0x004f_55dd;
const GLOBALS: u32 = 0x004e_034c;
const PLAYERS: u32 = 0x004e_8c24;
/// The player globals' pointer, and its four local users' player handles (`14dde0` reads them).
const PLAYER_GLOBALS: u32 = 0x004e_8c20;
const LOCAL_USERS: u32 = 0xc;
const USERS: u32 = 4;
const TIME: u32 = 0x0051_0c54;
const ONE: u32 = 0x0045_dbc0;
const SMALL: u32 = 0x0045_dbdc;
const TICK_SCALE: u32 = 0x0043_ff08;
/// The report kinds `1d..=26` whose jump (`ca4cb`, table bytes at `ca6e8`:
/// `00 00 00 00 00 01 00 01 00 00`) goes to the top-bits test; `22` and
/// `24` skip it.
fn kind_tests_top(k: u32) -> bool {
    k <= 9 && k != 5 && k != 7
}
const NONE: u32 = u32::MAX;

/// `(flags >> n) & ffffff01`: the bit pushed with the shifted word's high
/// bits kept, as retail pushes it.
fn bit_word(flags: u32, n: u32) -> u32 {
    (flags >> n) & 0xffff_ff01
}

guest_layout::layout! {
    /// The damage report (`R`) the answer takes.
    pub struct Report: 0x54 {
        /// The report's kind: the low six bits, and `c0` the top bits' test.
        KIND kind @ 0x00: u8,
        /// The flags: bit 0 the AI's, bit 2, bit 7 the globals' effect.
        FLAGS flags @ 0x04: u8,
        /// The flags as a word.
        FLAGS_WORD flags_word @ 0x04: u32,
        /// The damage effect's tag (`Jpt`).
        TAG tag @ 0x08: u32,
        /// The damage owner, none without one.
        OWNER owner @ 0x0c: u32,
        /// The damage's source object, none without one.
        SOURCE source @ 0x10: u32,
        /// A half word the damage-owner notice takes.
        HALF half @ 0x14: u16,
        /// The record handed to the callees by address.
        RECORD record @ 0x18: [u32; 3],
        /// The hit's scale.
        SCALE scale @ 0x34: f32,
        /// A word the player's hit takes.
        WORD_38 word_38 @ 0x38: u32,
        /// A half word the AI notices take.
        HALF_3C half_3c @ 0x3c: u16,
        /// A signed half word the sound's trigger takes.
        HALF_40 half_40 @ 0x40: u16,
        /// The first amount.
        AMOUNT_A amount_a @ 0x44: f32,
        /// The second amount.
        AMOUNT_B amount_b @ 0x48: f32,
        /// The distance of the hit.
        NEAR near @ 0x4c: f32,
        /// A count: positive asks `c98a0`.
        COUNT count @ 0x50: u32,
    }
}

guest_layout::layout! {
    /// `ca0b0`'s frame at `S`.
    pub struct Frame: 0xc8 {
        /// The report's definition (`Jpt`).
        DEFINITION definition @ 0x10: u32,
        /// A scratch word: the rounded tick rate.
        SCRATCH scratch @ 0x14: u32,
        SCRATCH_HALF scratch_half @ 0x14: u16,
        /// The amount (both of the report's amounts summed).
        AMOUNT amount @ 0x18: f32,
        /// The timed value's ceiling, in ticks.
        CEILING ceiling @ 0x18: u32,
        CEILING_HALF ceiling_half @ 0x18: u16,
        /// The unit's body.
        BODY body @ 0x1c: u32,
        /// The timed value's step, in ticks.
        STEP step @ 0x1c: u32,
        STEP_HALF step_half @ 0x1c: u16,
        /// The report's flag bit 0, a byte (read wider by two callees).
        FLAG flag @ 0x20: u8,
        FLAG_WORD flag_word @ 0x20: u32,
        /// The tick rate times [`TICK_SCALE`], spilled to round.
        SPILL spill @ 0x24: f32,
        /// The timed value's floor, in ticks.
        FLOOR floor @ 0x24: u32,
        FLOOR_HALF floor_half @ 0x24: u16,
        /// The damage owner's player, object and team (as `eax`, `ebx`
        /// and a word).
        OWNER_PLAYER owner_player @ 0x28: u32,
        OWNER_OBJECT owner_object @ 0x2c: u32,
        OWNER_TEAM owner_team @ 0x30: u16,
        OWNER_TEAM_WORD owner_team_word @ 0x30: u32,
        /// The unit's position.
        POSITION position @ 0x34: [u32; 3],
        /// The area notice ([`Notice`]).
        NOTICE notice @ 0x40: [u32; 34],
    }
}

guest_layout::layout! {
    /// The area notice in [`Frame`] `d6660` starts and `d6c80` applies.
    pub struct Notice: 0x88 {
        /// The damage owner's player, object and team, copied.
        PLAYER player @ 0x08: u32,
        OBJECT object @ 0x0c: u32,
        TEAM team @ 0x10: u32,
        /// The location record `ba300` fills.
        LOCATION location @ 0x1c: [u32; 3],
        /// The position, twice.
        POSITION_A position_a @ 0x24: [u32; 3],
        POSITION_B position_b @ 0x30: [u32; 3],
        /// `1.0`.
        ONE one @ 0x54: u32,
        /// A word set to all ones.
        MARK mark @ 0x7c: u16,
        /// A byte set to 4.
        KIND kind @ 0x84: u8,
    }
}

guest_layout::layout! {
    /// The game globals' pieces the answer reads.
    pub struct Globals: 0x138 {
        /// Non-zero when the effect block follows.
        EFFECT_COUNT effect_count @ 0x100: u32,
        /// The effect block, an element `0x2c` in.
        EFFECT_BLOCK effect_block @ 0x104: u32,
        /// The timed value's limits ([`TimedLimits`]).
        TIMED timed @ 0x134: u32,
    }
}

guest_layout::layout! {
    /// An element of the globals' effect block.
    pub struct EffectElement: 0x24 {
        /// The item tag the effect plays.
        ITEM item @ 0x20: u32,
    }
}

guest_layout::layout! {
    /// The timed value's limits in the globals.
    pub struct TimedLimits: 0x8c {
        /// The least ticks the timed value waits.
        LOW low @ 0x84: f32,
        /// The most ticks the timed value waits.
        HIGH high @ 0x88: f32,
    }
}

guest_layout::layout! {
    /// The game-mode record.
    pub struct Mode: 0xd {
        /// 1 in the campaign, 2 elsewhere.
        MODE mode @ 0x08: u32,
        /// 4 stops the AI's damage notice.
        KIND kind @ 0x0c: u8,
    }
}

guest_layout::layout! {
    /// The tick record.
    pub struct Time: 0x4 {
        /// Ticks a second.
        TICKS_A_SECOND ticks_a_second @ 0x02: i16,
    }
}

guest_layout::layout! {
    /// A row of the players table.
    pub struct PlayerRow: 0x21c {
        /// The player's local index, signed, none when remote.
        LOCAL local @ 0x28: i16,
    }
}

/// The first local user with a player (`14dde0`), none when no one is playing.
fn first_local_user<H: Callout>(h: &H) -> u32 {
    let users = h.read_u32(PLAYER_GLOBALS).wrapping_add(LOCAL_USERS);
    (0..USERS).find(|user| h.read_u32(users.wrapping_add(4 * user)) != NONE).unwrap_or(NONE)
}

/// `ca0b0`. `s` is `S`, the lowest address of retail's frame.
pub async fn damage_response<H: Callout>(h: &mut H, s: u32, object: Datum, report: u32) {
    h.enter(s);
    let o = object.raw();
    let mut x = Sse::new();
    let zero = 0.0f32;

    let amount = x.add(h.field(report, Report::AMOUNT_B), h.field(report, Report::AMOUNT_A));
    let body = h.body(object);
    let part = kind_part(body);
    let def = h.definition(h.field(report, Report::TAG));
    h.set_field(s, Frame::DEFINITION, def);
    let flags = h.field(report, Report::FLAGS);
    h.set_field(s, Frame::FLAG, flags & 1);
    h.set_field(s, Frame::BODY, body);
    h.set_field(s, Frame::AMOUNT, amount);
    let notice = Frame::NOTICE.at(s);
    // `edi` until `ca485`: the tag table, then the effect's definition.
    let mut edi = h.read_u32(TAGS);

    if flags & 0x80 != 0 {
        let f = h.field(part, UnitPart::FLAGS);
        h.set_field(part, UnitPart::FLAGS, f | 0x0800_0000);
        let mode = h.read_u32(MODE_RECORD);
        if h.field(mode, Mode::MODE) == 1 && h.read_u8(EFFECT_GATE) != 0 {
            let globals = h.read_u32(GLOBALS);
            let block = if h.field(globals, Globals::EFFECT_COUNT) != 0 {
                h.field(globals, Globals::EFFECT_BLOCK).wrapping_add(0x2c)
            } else {
                0
            };
            let tag = h.field(block, EffectElement::ITEM);
            let b = h.body(object);
            let player = h.field(b, ObjectCore::DAMAGE_OWNER_PLAYER).0;
            edi = h.definition(tag);
            let owner = h.field(b, ObjectCore::DAMAGE_OWNER_OBJECT).0;
            let effect = h.field(edi, Item::DETONATION_DAMAGE_EFFECT).0;
            h.set_field(s, Frame::OWNER_OBJECT, owner);
            let team = h.field(b, ObjectCore::DAMAGE_OWNER_TEAM) as u16;
            h.set_field(s, Frame::OWNER_PLAYER, player);
            h.set_field(s, Frame::OWNER_TEAM, team);
            if effect != NONE {
                h.set_field(notice, Notice::MARK, 0xffff);
                h.call("unit damage position b9dd0", GuestCall::new(POSITION).eax(o).esi(Frame::POSITION.at(s))).await;
                h.call("unit damage notice d6660", GuestCall::new(NOTICE_BUILD).edx(notice).args([effect])).await;
                let (a, c, d) = (h.field(s, Frame::OWNER_PLAYER), h.field(s, Frame::OWNER_OBJECT), h.field(s, Frame::OWNER_TEAM_WORD));
                h.set_field(notice, Notice::PLAYER, a);
                h.set_field(notice, Notice::OBJECT, c);
                h.set_field(notice, Notice::KIND, 4);
                h.set_field(notice, Notice::TEAM, d);
                let one = h.read_u32(ONE);
                h.set_field(notice, Notice::ONE, one);
                h.call("unit damage location ba300", GuestCall::new(LOCATION).eax(Notice::LOCATION.at(notice)).ecx(o)).await;
                let (px, py, pz) = (h.element(s, Frame::POSITION, 0), h.element(s, Frame::POSITION, 1), h.element(s, Frame::POSITION, 2));
                h.set_element(notice, Notice::POSITION_B, 0, px);
                h.set_element(notice, Notice::POSITION_A, 0, px);
                h.set_element(notice, Notice::POSITION_B, 1, py);
                h.set_element(notice, Notice::POSITION_B, 2, pz);
                h.set_element(notice, Notice::POSITION_A, 1, py);
                h.set_element(notice, Notice::POSITION_A, 2, pz);
                let c = GuestCall::new(AREA).eax(notice).args([notice, NONE]);
                h.call("unit damage area d6c80", c).await;
            }
            let tag = h.field(edi, Item::DETONATION_EFFECT).0;
            let c = GuestCall::new(EFFECT).ecx(tag).edx(o).ebx(Frame::OWNER_PLAYER.at(s)).esi(body).edi(edi).xmm0(0).args([tag, 0, 0, 0]);
            h.call("unit damage effect 176780", c).await;
        }
    }

    let unit = h.call("unit damage lookup badc0", GuestCall::new(LOOKUP).eax(o).args([3])).await.eax;
    let mut local = NONE;
    if unit != 0 && h.field(kind_part(unit), UnitPart::PLAYER).0 != NONE {
        let unit = h.call("unit damage lookup badc0", GuestCall::new(LOOKUP).eax(o).args([3])).await.eax;
        let player = if unit != 0 { h.field(kind_part(unit), UnitPart::PLAYER).0 } else { NONE };
        let players = h.read_u32(h.read_u32(PLAYERS).wrapping_add(0x44));
        let row = (player & 0xffff).wrapping_mul(PlayerRow::SIZE).wrapping_add(players);
        local = i32::from(h.field(row, PlayerRow::LOCAL)) as u32;
    }
    // The reflexive-damage cheat (the original's): a hit on a unit no local user owns shows on the
    // first local user's screen as that user's own would.
    if local == NONE && h.damage_cheats().reflexive {
        local = first_local_user(&*h);
    }
    if local != NONE {
        let bit = bit_word(h.field(report, Report::FLAGS_WORD), 3);
        let (b, a, t) = (h.field(report, Report::WORD_38), h.field(report, Report::SCALE).to_bits(), h.field(report, Report::TAG));
        let c = GuestCall::new(PLAYER_HIT)
            .eax(local)
            .ecx(Report::OWNER.at(report))
            .edx(t)
            .ebx(o)
            .esi(body)
            .edi(edi)
            .args([local, t, Report::OWNER.at(report), Report::RECORD.at(report), a, b, bit]);
        h.call("unit damage player hit 153d10", c).await;
    }

    let health = x.add(h.field(body, ObjectCore::DAMAGE_B), h.field(body, ObjectCore::DAMAGE_A));
    if x.above(health, zero) {
        let word = h.field(def, Jpt::CATEGORY);
        let time = h.read_u32(TIME);
        h.set_field(part, UnitPart::INJURY_WORD, word);
        let rate = i32::from(h.field(time, Time::TICKS_A_SECOND)) as f32;
        let t = x.mul(rate, h.f32_at(TICK_SCALE));
        h.set_field(s, Frame::SPILL, t);
        h.set_field(s, Frame::SCRATCH, fistp(t) as u32);
        let ticks = h.field(s, Frame::SCRATCH_HALF);
        let kept = f32::from_bits(h.field(part, UnitPart::INJURY_AMOUNT));
        h.set_field(part, UnitPart::INJURY_TICKS, ticks as i16);
        let larger = if x.above(kept, health) { kept } else { health };
        h.set_field(part, UnitPart::INJURY_AMOUNT, larger.to_bits());
        let source = h.field(report, Report::SOURCE);
        if source != NONE {
            h.set_field(part, UnitPart::INJURY_SOURCE, Datum(source));
        }
    }

    let hurt = |h: &H, x: &mut Sse| x.above(h.field(report, Report::AMOUNT_A), zero) || x.above(h.field(report, Report::AMOUNT_B), zero);
    if hurt(&*h, &mut x) {
        let a = h.field(def, Jpt::ACTIVE_CAMOUFLAGE_DAMAGE).to_bits();
        let c = GuestCall::new(HOLDER_NOTICE).eax(o).ebx(o).esi(body).edi(edi).args([a, 0]);
        h.call("unit damage holder notice d0e60", c).await;
    }
    let count = h.field(report, Report::COUNT);
    if (count as i32) > 0 {
        let w = u32::from(h.field(report, Report::HALF_3C));
        let c = GuestCall::new(C98A0).eax(count).ecx(Report::RECORD.at(report)).edx(w).ebx(o).esi(body).edi(edi).args([o, count, w]);
        h.call("unit damage c98a0", c).await;
    }
    let owner = h.field(report, Report::OWNER);
    let player = h.field(part, UnitPart::PLAYER).0;
    if owner != NONE && player != NONE {
        let total = x.add(h.field(report, Report::AMOUNT_B), h.field(report, Report::AMOUNT_A));
        if x.above(total, h.f32_at(SMALL)) {
            let bit = bit_word(h.field(report, Report::FLAGS_WORD), 4);
            let c = GuestCall::new(OWNER_HIT).eax(player).ecx(owner).edx(bit).ebx(o).esi(body).edi(edi).args([bit]);
            h.call("unit damage owner hit 15cbf0", c).await;
        }
    }
    let owner = h.field(report, Report::OWNER);
    if owner != NONE || h.field(report, Report::SOURCE) != NONE {
        let source = h.field(report, Report::SOURCE);
        let kind = u32::from(h.field(report, Report::KIND));
        let w14 = u32::from(h.field(report, Report::HALF));
        let flag = h.field(s, Frame::FLAG_WORD);
        let w12 = u32::from(h.field(def, Jpt::CATEGORY));
        let c = GuestCall::new(CA700)
            .eax(o)
            .ecx(w12)
            .edx(flag)
            .ebx(o)
            .esi(body)
            .edi(edi)
            .xmm0(u128::from(amount.to_bits()))
            .args([w12, flag, owner, w14, source, kind]);
        h.call("unit damage ca700", c).await;
    }
    let f = h.field(report, Report::FLAGS_WORD);
    let sound = f & 0x20 == 0 && (f & 1 != 0 || hurt(&*h, &mut x));
    if sound {
        let (f4, f8) = (h.field(body, ObjectCore::RECENT_BODY_DAMAGE).to_bits(), h.field(body, ObjectCore::RECENT_SHIELD_DAMAGE).to_bits());
        let shifted = bit_word(f, 6);
        let eax = (shifted & 0xffff_ff00) | u32::from(h.field(s, Frame::FLAG));
        let tag = h.field(report, Report::TAG);
        let c = GuestCall::new(HIT_SOUND).eax(eax).ecx(tag).edx(f4).ebx(o).esi(body).edi(edi).args([o, shifted, f8, f4]);
        h.call("unit damage hit sound 1147e0", c).await;
    }
    if hurt(&*h, &mut x) {
        let c = GuestCall::new(TRIGGER_NOTICE).eax(o).ebx(o).esi(body).edi(edi).args([0]);
        h.call("unit damage trigger notice c86e0", c).await;
    }

    let source = h.field(report, Report::SOURCE);
    let found = h.call("unit damage lookup badc0", GuestCall::new(LOOKUP).eax(source).args([3])).await.eax;
    // `edi` from here: the source, then what `1c9e10` was given, then the
    // tick rate the timed value loads; `caa60` is called with it.
    let mut late_edi = source;
    let actor = h.field(part, UnitPart::ACTOR).0;
    if actor != NONE || (found != 0 && h.field(kind_part(found), UnitPart::ACTOR).0 != NONE) {
        let mut state = 0xffff_0000 | u32::from(h.field(def, Jpt::CATEGORY));
        let kind = h.field(report, Report::KIND);
        let k = u32::from(kind & 0x3f).wrapping_sub(0x1d);
        if kind_tests_top(k) && kind & 0xc0 == 0xc0 {
            state = 9;
        }
        if h.field(s, Frame::FLAG) != 0 {
            let total = amount.to_bits();
            let c = GuestCall::new(AI_NOTICE).eax(total).ecx(state).ebx(o).esi(body).edi(source).args([o, source, state, total]);
            h.call("unit damage ai notice 1c95d0", c).await;
        } else if (h.field(body, ObjectCore::DAMAGE_FLAGS) >> 2) & 1 == 0 {
            let total = amount.to_bits();
            let c = GuestCall::new(INJURY)
                .eax(o)
                .ecx(state)
                .edx(source)
                .ebx(o)
                .esi(body)
                .edi(source)
                .args([state, total, Report::RECORD.at(report), 0]);
            h.call("unit damage injury 1c9c80", c).await;
        }
    }

    let mode = h.read_u32(MODE_RECORD);
    if h.field(mode, Mode::KIND) != 4 && h.field(part, UnitPart::ACTOR).0 != NONE && h.field(report, Report::FLAGS) & 4 != 0 {
        let reach = h.field(def, Jpt::AI_STUN_RADIUS);
        let near = h.field(report, Report::NEAR);
        if x.above(reach, near) {
            let v = x.sub(h.field(def, Jpt::AI_STUN_RADIUS), near);
            let v = x.div(v, h.field(def, Jpt::AI_STUN_RADIUS));
            let span = x.sub(h.element(def, Jpt::AI_STUN_BOUNDS, 1), h.element(def, Jpt::AI_STUN_BOUNDS, 0));
            let v = x.mul(v, span);
            let v = x.add(v, h.element(def, Jpt::AI_STUN_BOUNDS, 0));
            let c = GuestCall::new(AI_DAMAGE).eax(o).ebx(o).esi(body).edi(Report::RECORD.at(report)).xmm0(u128::from(v.to_bits()));
            h.call("unit damage ai damage 1c9e10", c).await;
            late_edi = Report::RECORD.at(report);
        }
    }

    if h.field(part, UnitPart::PLAYER).0 != NONE {
        let k34 = h.field(def, Jpt::STUN);
        if x.above(k34, zero) && h.field(h.read_u32(MODE_RECORD), Mode::MODE) == 2 {
            let block = h.field(h.read_u32(GLOBALS), Globals::TIMED);
            let scale = h.field(report, Report::SCALE);
            let mut rise = x.mul(k34, scale);
            let mut cap = x.mul(h.field(def, Jpt::MAXIMUM_STUN), scale);
            if x.above(zero, rise) {
                rise = zero;
            }
            if x.above(zero, cap) {
                cap = zero;
            } else {
                let one = h.f32_at(ONE);
                if !x.below(cap, one) {
                    cap = one;
                }
            }
            let timed = |h: &H| f32::from_bits(h.field(part, UnitPart::TIMED_VALUE));
            if x.above(cap, timed(&*h)) {
                let v = x.add(timed(&*h), rise);
                h.set_field(part, UnitPart::TIMED_VALUE, v.to_bits());
                if x.above(v, cap) {
                    h.set_field(part, UnitPart::TIMED_VALUE, cap.to_bits());
                }
            }
            let time = h.read_u32(TIME);
            late_edi = i32::from(h.field(time, Time::TICKS_A_SECOND)) as u32;
            let ticks = |h: &mut H, x: &mut Sse, scale: f32, slot: Off<u32>| {
                let rate = i32::from(h.field(time, Time::TICKS_A_SECOND)) as f32;
                let v = x.mul(rate, scale);
                h.set_field(s, Frame::SCRATCH, v.to_bits());
                h.set_field(s, slot, fistp(v) as u32);
            };
            let step = h.field(def, Jpt::STUN_TIME);
            ticks(h, &mut x, step, Frame::STEP);
            let low = h.field(block, TimedLimits::LOW);
            ticks(h, &mut x, low, Frame::FLOOR);
            let high = h.field(block, TimedLimits::HIGH);
            ticks(h, &mut x, high, Frame::CEILING);
            let floor = h.field(s, Frame::FLOOR_HALF) as i16;
            if h.field(part, UnitPart::TIMED_TICKS) < floor {
                h.set_field(part, UnitPart::TIMED_TICKS, floor);
            }
            let add = h.field(s, Frame::STEP_HALF);
            let v = (h.field(part, UnitPart::TIMED_TICKS) as u16).wrapping_add(add);
            h.set_field(part, UnitPart::TIMED_TICKS, v as i16);
            let ceiling = h.field(s, Frame::CEILING_HALF) as i16;
            if h.field(part, UnitPart::TIMED_TICKS) > ceiling {
                h.set_field(part, UnitPart::TIMED_TICKS, ceiling);
            }
        }
    }

    if h.field(s, Frame::FLAG) != 0 {
        let bit = bit_word(h.field(report, Report::FLAGS_WORD), 10);
        let w40 = i32::from(h.field(report, Report::HALF_40) as i16) as u32;
        let c = GuestCall::new(CAA60).eax(bit).ecx(Report::RECORD.at(report)).edx(w40).ebx(o).esi(body).edi(late_edi).args([o, w40, Report::RECORD.at(report), 0, bit]);
        h.call("unit damage caa60", c).await;
    }
}

#[cfg(test)]
mod tests {
    use guest_layout::entry::Regs;

    use super::*;
    use crate::callout::DamageCheats;
    use crate::damage::guest::GuestMem;
    use crate::damage::guest::fake::{Mem, delegate_guest_mem};
    use crate::lights::block_on;

    const REPORT: u32 = 0x6000;
    const USERS_AT: u32 = 0x7000;
    const PLAYER_ROWS: u32 = 0x8000;
    const PLAYERS_AT: u32 = 0x7800;
    const STACK: u32 = 0x9_0000;

    struct S {
        m: Mem,
        unit: u32,
        cheats: DamageCheats,
        /// The `153d10` calls: the local user each was handed.
        hits: Vec<u32>,
    }

    delegate_guest_mem!(S, m);

    impl Callout for S {
        async fn call(&mut self, _: &'static str, c: GuestCall) -> Regs {
            if c.target == PLAYER_HIT {
                self.hits.push(c.eax.expect("the hit takes its user in eax"));
            }
            Regs { eax: if c.target == LOOKUP { self.unit } else { 0 }, ..Regs::default() }
        }

        fn damage_cheats(&self) -> DamageCheats {
            self.cheats
        }
    }

    /// A hit of nothing on a unit with no player behind it, the report naming no owner and no source.
    fn world(cheats: DamageCheats) -> (S, Datum) {
        let mut m = Mem::new();
        let object = m.object(1, 0, 5);
        let unit = Mem::slot_body(1);
        m.set_field(kind_part(unit), UnitPart::PLAYER, Datum(NONE));
        m.set_field(kind_part(unit), UnitPart::ACTOR, Datum(NONE));
        m.set_field(REPORT, Report::OWNER, NONE);
        m.set_field(REPORT, Report::SOURCE, NONE);
        // No local user has a player.
        m.write_u32(PLAYER_GLOBALS, USERS_AT - LOCAL_USERS);
        for user in 0..USERS {
            m.write_u32(USERS_AT + 4 * user, NONE);
        }
        m.write_u32(PLAYERS, PLAYERS_AT);
        m.write_u32(PLAYERS_AT + 0x44, PLAYER_ROWS);
        (S { m, unit, cheats, hits: vec![] }, object)
    }

    fn run(s: &mut S, object: Datum) {
        block_on(damage_response(s, STACK, object, REPORT));
    }

    const REFLEXIVE: DamageCheats = DamageCheats { chevy: false, valhalla: false, reflexive: true };

    #[test]
    fn a_hit_on_a_unit_no_local_user_owns_shows_nowhere_in_retail() {
        let (mut s, o) = world(DamageCheats::default());
        s.m.write_u32(USERS_AT, 0xe300_0000);
        run(&mut s, o);
        assert!(s.hits.is_empty());
    }

    #[test]
    fn the_reflexive_cheat_shows_it_to_the_first_local_user() {
        let (mut s, o) = world(REFLEXIVE);
        s.m.write_u32(USERS_AT + 8, 0xe300_0000);
        s.m.write_u32(USERS_AT + 12, 0xe300_0001);
        run(&mut s, o);
        assert_eq!(s.hits, [2]);
    }

    #[test]
    fn the_reflexive_cheat_shows_nothing_when_no_local_user_has_a_player() {
        let (mut s, o) = world(REFLEXIVE);
        run(&mut s, o);
        assert!(s.hits.is_empty());
    }

    #[test]
    fn a_unit_a_remote_player_owns_is_a_unit_no_local_user_owns() {
        let (mut s, o) = world(REFLEXIVE);
        let unit = s.unit;
        s.m.set_field(kind_part(unit), UnitPart::PLAYER, Datum(0xe300_0001));
        s.m.write_u16(PlayerRow::LOCAL.at(PLAYER_ROWS + PlayerRow::SIZE), 0xffff);
        s.m.write_u32(USERS_AT + 4, 0xe300_0002);
        run(&mut s, o);
        assert_eq!(s.hits, [1]);
        let (mut s, o) = world(DamageCheats::default());
        let unit = s.unit;
        s.m.set_field(kind_part(unit), UnitPart::PLAYER, Datum(0xe300_0001));
        s.m.write_u16(PlayerRow::LOCAL.at(PLAYER_ROWS + PlayerRow::SIZE), 0xffff);
        s.m.write_u32(USERS_AT + 4, 0xe300_0002);
        run(&mut s, o);
        assert!(s.hits.is_empty());
    }

    #[test]
    fn a_local_users_own_unit_shows_it_to_that_user_with_the_cheat_on_or_off() {
        for cheats in [DamageCheats::default(), REFLEXIVE] {
            let (mut s, o) = world(cheats);
            let unit = s.unit;
            s.m.set_field(kind_part(unit), UnitPart::PLAYER, Datum(0xe300_0001));
            s.m.write_u16(PlayerRow::LOCAL.at(PLAYER_ROWS + PlayerRow::SIZE), 3);
            s.m.write_u32(USERS_AT, 0xe300_0000);
            run(&mut s, o);
            assert_eq!(s.hits, [3]);
        }
    }
}
