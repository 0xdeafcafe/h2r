//! The damage instance's body step `d8cb0` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Damage effect
//! callouts"), transcribed from `h2 disasm`, with its two callees inline:
//! the amount taken `d9020` and the section share `db090`, which only
//! `d8cb0` calls. The section amount `daaa0` they reach is the Rust
//! [`section::amount`]; the other callees are [`Callout`]s.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `d8cb0` | `edi` the instance's `0x34`-byte frame; stack: object, damage definition, record; `ret 0c` | none (`eax` unread) |
//! | `d9020` | `eax` object, `ecx` frame, `ebx` damage definition; stack: record; `ret 4` | `xmm0` |
//! | `db090` | `ecx` information, `edx` the frame's `+0`; stack: object, owner, amount, scale, frame; `ret 14` | `xmm0` |
//!
//! The frame: `+0` a pointer whose word `+6` names a section, `+4` the
//! damage information, `+1c` the amount left, `+28` the body's share,
//! `+30` flags. The body: `+e4` the maximum vitality, `+ec` the vitality,
//! `+106` the stun ticks, `+10a` flags.
//!
//! `d8cb0`'s frame is `0x18` bytes below the entry `ESP` (`e`); it hands
//! `d5d20` the dword at `e-8` with its low byte set, the high bytes what
//! the stack held there, and leaves the stun time's product in the
//! definition's argument slot (`e+8`). Its callees are made below the lowest frame
//! entered: `d5bc0` below `d8cb0`'s frame (retail's `d9020` frame is
//! `0xc` deeper), and the calls after `daaa0` below `daaa0`'s.

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, Off};
use sim_tags::generated::layout::{
    Bipd, HlmtMaterials, HlmtNewDamageInfo as Information, HlmtNewDamageInfoDamageSections as Section, Jpt,
};

use super::guest::{GAME_MODE_RECORD, IMAGE_ONE, IMAGE_EPSILON, IMAGE_ZERO, TICK_RECORD, TICKS_PER_SECOND, unit_kind};
use super::record::{BLOCK_OFFSET, DamageRecord, InstanceFrame, MATERIALS, MaterialRow, MaterialTable};
use super::section;
use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::sse::Sse;
use crate::unit_part::UnitPart;

/// The guest functions the kernel calls.
pub mod callee {
    /// `d5d20(eax: object; stack: word)`: the object's norm (`xmm0`).
    pub const NORM: u32 = 0x000d_5d20;
    /// `d5bc0(ecx, edx; stack: a, b)`: the effect scale (`xmm0`).
    pub const EFFECT_SCALE: u32 = 0x000d_5bc0;
    /// `b58c0(stack: entity, flags)`: marks the entity for replication.
    pub const ATTACH: u32 = 0x000b_58c0;
    /// `1e9720(eax: 1, ecx: team)`: the team's rate (`xmm0`).
    pub const TEAM_RATE: u32 = 0x001e_9720;
    /// `db110(stack: object, 0, 0)`: the object test (`al`).
    pub const OBJECT_TEST: u32 = 0x000d_b110;
    /// `d6800(stack: object, owner, notify, flags)`: the depletion.
    pub const DEPLETE: u32 = 0x000d_6800;
    /// `1e4a10(ecx: character)`: the character's definition.
    pub const ACTOR_DEFINITION: u32 = 0x001e_4a10;
    /// `176780(edx: object, ebx: owner, xmm0: 0; effect, 0, 0, 0)`: the effect start.
    pub const RECHARGE_EFFECT: u32 = 0x0017_6780;
}

/// The guest globals the kernel reads.
pub mod global {
    /// The globals tag's pointer: `+150` the count and `+154` the rows
    /// (`0xb4` bytes) the record's material names.
    pub const GLOBALS: u32 = super::MATERIALS;
    /// The actor table's pointer (`+44` its data, `0x888`-byte actors).
    pub const ACTORS: u32 = 0x004f_55f0;
    /// `[0x45dc00]`: the amount above which an unshielded biped's effect
    /// starts.
    pub const EFFECT_FLOOR: u32 = 0x0045_dc00;
}

use callee::*;
use global::*;

/// The guest functions the kernel calls (with `daaa0`'s), for the lift's
/// keep list.
pub const CALLS: &[u32] = &[NORM, EFFECT_SCALE, ATTACH, TEAM_RATE, OBJECT_TEST, DEPLETE, ACTOR_DEFINITION, RECHARGE_EFFECT];

/// The frame below the entry `ESP`: `sub esp, 0c` and three pushes.
pub const BODY_FRAME: u32 = 0x18;
/// Where `db090` (`share`) enters below `d8cb0`'s frame.
const SHARE_DEPTH: u32 = 0x18;
/// Where `daaa0` enters below `db090`'s frame.
const SECTION_DEPTH: u32 = 0x20;
/// The slot `d5d20`'s word sits in, below `d8cb0`'s frame.
const NORM_WORD: u32 = 0x10;
/// The slot the definition's argument sits in, above the entry `ESP`.
const ARGUMENT: u32 = 8;

/// The actor table's data pointer.
pub(super) const ACTOR_DATA: Off<u32> = Off::new(0x44);

guest_layout::layout! {
    /// A slot of the actor table ([`guest_layout::actor::Actor`]).
    pub(super) struct ActorSlot: 0x888 {
        /// The actor's character tag datum.
        CHARACTER character @ 0x54: u32,
    }
}

/// A character definition's stun time: `d8cb0` takes it for the stun when
/// the victim is a unit with an actor.
const CHARACTER_STUN_TIME: Off<f32> = Off::new(0x40);

/// The record flags bit 0: the damage is for the victim alone (the area
/// pass sets it).
const ALONE: u8 = 1;
/// The record's team byte: the bits the team test leaves, then the marker
/// bit a spared body sets.
const TEAM_BITS: u8 = 0x3f;
const SPARED_BIT: u8 = 0x40;
/// The frame flags a spared body takes: bits 6, 7 and 8.
const SPARED_FLAGS: u32 = 0x1c0;
/// The frame flags bit 0 a depletion sets.
const DEPLETED: u32 = 1;
/// The frame flags bits 0 and 6.
const DEPLETED_OR_STARTED: u8 = 0x41;
/// The damage flags (`+10a`) bit 2: the body is depleted.
const DEPLETED_BODY: u16 = 1 << 2;
/// The damage flags bit 7: the body takes no damage.
const NO_DAMAGE: u16 = 1 << 7;
/// The damage flags bit 14: the body cannot die.
const CANNOT_DIE: u16 = 1 << 14;
/// The damage flags bit 12: set when the object test refuses.
const OBJECT_TEST_REFUSED: u16 = 1 << 12;
/// The information flags bit 7: the vitality never reaches zero.
const INFORMATION_SURVIVES: u32 = 1 << 7;
/// The information flags bit 5, which the damage definition's flag bit 5
/// has to match.
const INFORMATION_NEEDS_DEFINITION: u32 = 1 << 5;
/// [`Jpt::DAMAGE_FLAGS`] bit 5.
const DEFINITION_ALLOWS: u32 = 1 << 5;
/// [`Jpt::DAMAGE_FLAGS`] bit 1: the damage spares a headshotable section.
const SPARES_HEAD: u32 = 1 << 1;
/// The section's flags bit 7 (`HlmtNewDamageInfoDamageSections::FLAGS`).
const SECTION_HEAD: u8 = 0x80;
/// The section's flags byte.
const SECTION_FLAG_BYTE: Off<u8> = Off::new(4);
/// The section's flags bit 0: the section does not pass its amount on.
const SECTION_ABSORBS: u8 = 1;
/// The `b58c0` flags the entity is marked with.
const ENTITY_DIRTY: u32 = 0x40;
/// [`Jpt::DAMAGE_FLAGS`] bit 11: the damage the original's valhalla cheat leaves alone.
const LEAVES_VALHALLA: u32 = 1 << 11;
/// The game type in which the player's biped is not spared.
const PLAYER_GAME_TYPE: u32 = 1;
/// The game-mode record's game type word.
const GAME_TYPE: Off<u32> = Off::new(8);

/// `d8cb0 (edi: frame; stack: object, definition, record)`, entered at
/// `e`.
pub async fn body_damage<H: Callout + Send>(h: &mut H, e: u32, frame: u32, object: u32, def: u32, record: u32) {
    let s = e.wrapping_sub(BODY_FRAME);
    h.enter(s);
    let mut sse = Sse::new();
    let jpt = def.wrapping_sub(BLOCK_OFFSET);
    let info = h.field(frame, InstanceFrame::INFO);
    if info == 0 {
        // Retail reads addresses 0 and 8 here, which the guest image does not
        // define for us; the effect is skipped.
        return logging::gap!((), "damage body d8cb0: the frame has no damage information (object {object:#x}); effect skipped");
    }
    let body = h.body(Datum(object));
    let mut amount = taken(h, frame, object, def, record).await;
    if amount > h.f32_at(IMAGE_ZERO) {
        let byte = u8::from(h.field(jpt, Jpt::CATEGORY) == 1);
        let word = (h.read_u32(s.wrapping_add(NORM_WORD)) & !0xff) | u32::from(byte);
        let norm = f32::from_bits(h.call("damage body norm d5d20", GuestCall::new(NORM).eax(object).args([word])).await.xmm0 as u32);
        let scale = if norm > 0.0 { sse.div(h.f32_at(IMAGE_ONE), norm) } else { 0.0 };
        if spared(h, frame, info, object, body, def) {
            let b = (h.field(record, DamageRecord::TEAM_BYTE) & TEAM_BITS) | SPARED_BIT;
            h.set_field(record, DamageRecord::TEAM_BYTE, b);
            h.set_field(body, ObjectCore::HEALTH, 0.0);
            let f = h.field(frame, InstanceFrame::FLAGS) | SPARED_FLAGS;
            h.set_field(frame, InstanceFrame::FLAGS, f);
        }
        let first = h.field(frame, InstanceFrame::MATERIAL);
        let e1 = s.wrapping_sub(SHARE_DEPTH);
        amount = share(h, e1, info, first, object, DamageRecord::OWNER_PLAYER.at(record), amount, scale, frame).await;
        let part = sse.mul(scale, amount);
        let v = sse.sub(h.field(body, ObjectCore::HEALTH), part);
        h.set_field(body, ObjectCore::HEALTH, v);
        if h.field(info, Information::FLAGS) & INFORMATION_SURVIVES != 0 || h.field(body, ObjectCore::DAMAGE_FLAGS) & CANNOT_DIE != 0 {
            let small = h.f32_at(IMAGE_EPSILON);
            if small > v {
                h.set_field(body, ObjectCore::HEALTH, small);
            }
        }
        let attached = h.field(h.body(Datum(object)), ObjectCore::ENTITY);
        if attached != u32::MAX {
            h.call("damage body attach b58c0", GuestCall::new(ATTACH).args([attached, ENTITY_DIRTY])).await;
        }
        h.set_field(frame, InstanceFrame::BODY_TAKEN, part);
    }
    // The valhalla cheat (the original's, tested here between the body's hit and the vitality read):
    // a biped or a vehicle is put back at full vitality, unless the damage is one it leaves alone.
    if h.damage_cheats().valhalla && h.field(jpt, Jpt::DAMAGE_FLAGS) & LEAVES_VALHALLA == 0 {
        let at = h.body(Datum(object));
        if unit_kind(h.field(at, ObjectCore::BODY_KIND)) {
            let full = h.f32_at(IMAGE_ONE);
            h.set_field(at, ObjectCore::HEALTH, full);
        }
    }
    let now = h.body(Datum(object));
    let kind = h.field(now, ObjectCore::BODY_KIND);
    let vitality = h.field(now, ObjectCore::HEALTH);
    let mut x = h.field(now, ObjectCore::MAX_HEALTH);
    if unit_kind(kind) {
        let team = i32::from(h.field(kind_part(now), UnitPart::TEAM)) as u32;
        let r = h.call("damage body team rate 1e9720", GuestCall::new(TEAM_RATE).eax(1).ecx(team)).await;
        x = sse.mul(f32::from_bits(r.xmm0 as u32), x);
    }
    // Retail keeps it in the definition's argument slot.
    h.put_f32(e.wrapping_add(ARGUMENT), x);
    x = sse.mul(x, vitality);
    if x <= 0.0 {
        let c = GuestCall::new(OBJECT_TEST).args([object, 0, 0]);
        if h.call("damage body object test db110", c).await.eax & 0xff != 0 {
            // A byte write of the high flag byte, as retail does.
            let at = ObjectCore::DAMAGE_FLAGS.at(body).wrapping_add(1);
            let b = h.read_u8(at) | (OBJECT_TEST_REFUSED >> 8) as u8;
            h.write_u8(at, b);
        } else if h.field(body, ObjectCore::DAMAGE_FLAGS) & DEPLETED_BODY == 0 {
            let flags = (h.field(frame, InstanceFrame::FLAGS) >> 10) & 0xffff_ff01;
            let c = GuestCall::new(DEPLETE).args([object, DamageRecord::OWNER_PLAYER.at(record), 1, flags]);
            h.call("damage body deplete d6800", c).await;
            let f = h.field(frame, InstanceFrame::FLAGS) | DEPLETED;
            h.set_field(frame, InstanceFrame::FLAGS, f);
        }
    }
    let info = h.field(frame, InstanceFrame::INFO);
    if amount > h.field(info, Information::MINIMUM_STUN_DAMAGE) {
        let mut t = h.field(info, Information::STUN_TIME);
        if unit_kind(h.field(body, ObjectCore::BODY_KIND)) {
            let actor = h.field(kind_part(body), UnitPart::ACTOR).0;
            if actor != u32::MAX {
                let data = h.field(h.read_u32(ACTORS), ACTOR_DATA);
                let slot = (actor & 0xffff).wrapping_mul(ActorSlot::SIZE).wrapping_add(data);
                let ecx = h.field(slot, ActorSlot::CHARACTER);
                let found = h.call("damage body actor definition 1e4a10", GuestCall::new(ACTOR_DEFINITION).ecx(ecx)).await.eax;
                if found != 0 {
                    t = h.field(found, CHARACTER_STUN_TIME);
                }
            }
        }
        let rate = f32::from(h.field(h.read_u32(TICK_RECORD), TICKS_PER_SECOND));
        h.put_f32(e.wrapping_add(ARGUMENT), sse.mul(rate, t));
        let n = section::ticks(h, t);
        h.set_field(body, ObjectCore::BODY_STUN, n as u16);
    }
    if h.field(record, DamageRecord::FLAG_BYTE) & ALONE != 0 && h.field(body, ObjectCore::BODY_KIND) == 0 {
        let effect = h.field(h.definition(h.field(body, ObjectCore::DEFINITION).0), Bipd::AREA_DAMAGE_EFFECT);
        if effect.0 != u32::MAX {
            let quick = h.field(body, ObjectCore::DAMAGE_FLAGS) & DEPLETED_BODY == 0 && amount > h.f32_at(EFFECT_FLOOR);
            if quick || h.field(frame, InstanceFrame::FLAG_BYTE) & DEPLETED_OR_STARTED != 0 {
                let c = GuestCall::new(RECHARGE_EFFECT).edx(object).ebx(DamageRecord::OWNER_PLAYER.at(record)).xmm0(0).args([effect.0, 0, 0, 0]);
                h.call("damage body effect 176780", c).await;
            }
        }
    }
    let left = sse.sub(h.field(frame, InstanceFrame::SCALE), amount);
    h.set_field(frame, InstanceFrame::SCALE, left);
}

/// Whether the body is spared the hit's vitality (`d8d3e..d8da7`): the
/// frame's section (its material's section, under the information's count)
/// is a head, the definition spares heads, and not a player's biped in
/// game type 1.
fn spared<H: Callout>(h: &H, frame: u32, info: u32, object: u32, body: u32, def: u32) -> bool {
    let first = h.field(frame, InstanceFrame::MATERIAL);
    if info == 0 || first == 0 {
        return false;
    }
    let index = i32::from(h.field(first, HlmtMaterials::DAMAGE_SECTION));
    if index < 0 || index >= h.field(info, Information::DAMAGE_SECTIONS_COUNT) {
        return false;
    }
    let sections = h.field(info, Information::DAMAGE_SECTIONS);
    if h.field((index as u32).wrapping_mul(Section::SIZE).wrapping_add(sections), SECTION_FLAG_BYTE) & SECTION_HEAD == 0 {
        return false;
    }
    if h.field(def.wrapping_sub(BLOCK_OFFSET), Jpt::DAMAGE_FLAGS) & SPARES_HEAD == 0 {
        return false;
    }
    let game_type = h.field(h.read_u32(GAME_MODE_RECORD), GAME_TYPE);
    if game_type == PLAYER_GAME_TYPE && h.field(body, ObjectCore::BODY_KIND) == 0 {
        return h.field(kind_part(h.body(Datum(object))), UnitPart::PLAYER).0 == u32::MAX;
    }
    true
}

/// `d9020 (eax: object, ecx: frame, ebx: definition; stack: record) ->
/// xmm0`: the frame's scale, 0 for a body with bit 7 of its damage flags
/// or an information with bit 5 the definition lacks; times
/// `d5bc0(definition's general and specific damage; row +10, +14)` when
/// the record's material names a globals row.
async fn taken<H: Callout + Send>(h: &mut H, frame: u32, object: u32, def: u32, record: u32) -> f32 {
    let mut x = h.field(frame, InstanceFrame::SCALE);
    let body = h.body(Datum(object));
    if h.field(body, ObjectCore::DAMAGE_FLAGS) & NO_DAMAGE != 0 {
        x = 0.0;
    }
    let jpt = def.wrapping_sub(BLOCK_OFFSET);
    let info = h.field(frame, InstanceFrame::INFO);
    if h.field(info, Information::FLAGS) & INFORMATION_NEEDS_DEFINITION != 0
        && h.field(jpt, Jpt::DAMAGE_FLAGS) & DEFINITION_ALLOWS == 0
    {
        x = 0.0;
    }
    let row = h.field(record, DamageRecord::MATERIAL) as i16;
    if row < 0 {
        return x;
    }
    let globals = h.read_u32(GLOBALS);
    if i32::from(row) >= h.field(globals, MaterialTable::COUNT) {
        return x;
    }
    let at = h.field(globals, MaterialTable::ROWS).wrapping_add((row as u32).wrapping_mul(MaterialRow::SIZE));
    if at == 0 {
        return x;
    }
    let (a, b) = (h.field(at, MaterialRow::FIRST), h.field(at, MaterialRow::SECOND));
    let (ecx, edx) = (h.field(jpt, Jpt::GENERAL_DAMAGE), h.field(jpt, Jpt::SPECIFIC_DAMAGE));
    let r = h.call("damage body effect scale d5bc0", GuestCall::new(EFFECT_SCALE).ecx(ecx).edx(edx).args([a, b])).await;
    Sse::new().mul(f32::from_bits(r.xmm0 as u32), x)
}

/// `db090 (ecx: information, edx: first; stack: object, owner, amount,
/// scale, frame) -> xmm0`, entered at `e1`: the section the information's
/// indirect section (or `first`'s material's), when under the count, takes
/// `amount * scale` over its vitality through `daaa0` when that is above 0;
/// the answer is `amount`, or 0 for a section that absorbs.
#[allow(clippy::too_many_arguments)]
async fn share<H: Callout + Send>(h: &mut H, e1: u32, info: u32, first: u32, object: u32, owner: u32, amount: f32, scale: f32, frame: u32) -> f32 {
    let mut index = i32::from(h.field(info, Information::INDIRECT_DAMAGE_SECTION_INDEX));
    if first != 0 {
        index = i32::from(h.field(first, HlmtMaterials::DAMAGE_SECTION));
    }
    if index < 0 || index >= h.field(info, Information::DAMAGE_SECTIONS_COUNT) {
        return amount;
    }
    let section = (index as u32).wrapping_mul(Section::SIZE).wrapping_add(h.field(info, Information::DAMAGE_SECTIONS));
    let level = h.field(section, Section::VITALITY_PERCENTAGE);
    if level > h.f32_at(IMAGE_ZERO) {
        let mut sse = Sse::new();
        let a = sse.mul(amount, scale);
        let a = sse.div(a, level);
        section::amount(h, e1.wrapping_sub(SECTION_DEPTH), info, object, owner, index as u32, a, frame).await;
    }
    if h.field(section, SECTION_FLAG_BYTE) & SECTION_ABSORBS != 0 { 0.0 } else { amount }
}

#[cfg(test)]
mod tests {
    use guest_layout::entry::Regs;

    use super::*;
    use crate::callout::DamageCheats;
    use crate::damage::guest::GuestMem;
    use crate::damage::guest::fake::{Mem, delegate_guest_mem};
    use crate::lights::block_on;

    struct S {
        m: Mem,
        calls: usize,
        cheats: DamageCheats,
    }

    delegate_guest_mem!(S, m);

    impl Callout for S {
        async fn call(&mut self, _: &'static str, _: GuestCall) -> Regs {
            self.calls += 1;
            Regs::default()
        }

        fn damage_cheats(&self) -> DamageCheats {
            self.cheats
        }
    }

    /// A frame whose information pointer is 0 (retail reads addresses 0
    /// and 8 there) is a gap that skips the effect: no guest call, and the
    /// frame's amount is left as it was.
    #[test]
    fn a_frame_without_information_is_a_gap_not_a_fault() {
        let mut m = Mem::new();
        let object = m.object(1, 0, 5);
        let (frame, record, def) = (0x8000u32, 0x8100u32, 0x8200u32);
        m.put_f32(frame + 0x1c, 2.0);
        m.write_u32(frame + 4, 0);
        let mut s = S { m, calls: 0, cheats: DamageCheats::default() };
        let done = logging::gap::probe(|| block_on(body_damage(&mut s, 0x9_0000, frame, object.raw(), def, record)));
        if done.is_some() {
            assert_eq!(s.calls, 0);
            assert_eq!(s.m.f32_at(frame + 0x1c), 2.0);
        }
    }

    const FRAME: u32 = 0x8000;
    const RECORD: u32 = 0x8100;
    const DEF: u32 = 0x8200;
    const INFO: u32 = 0x8300;
    const QUARTER: f32 = 0.25;

    /// A hit of nothing on an object of `kind` with a quarter of its vitality left, under the
    /// information at `INFO`; the vitality the body is left with.
    fn after_a_hit(kind: u8, cheats: DamageCheats, def_flags: u32) -> f32 {
        let mut m = Mem::new();
        let object = m.object(1, kind, 5);
        m.write_u32(FRAME + 4, INFO);
        m.write_u32(DEF + 4, def_flags);
        let body = Mem::slot_body(1);
        m.put_f32(ObjectCore::MAX_HEALTH.at(body), 1.0);
        m.put_f32(ObjectCore::HEALTH.at(body), QUARTER);
        let mut s = S { m, calls: 0, cheats };
        block_on(body_damage(&mut s, 0x9_0000, FRAME, object.raw(), DEF, RECORD));
        s.m.f32_at(ObjectCore::HEALTH.at(body))
    }

    const VALHALLA: DamageCheats = DamageCheats { chevy: false, valhalla: true, reflexive: false };

    /// Retail with the cheat off: the vitality is not touched by a hit of nothing.
    #[test]
    fn without_the_valhalla_cheat_the_vitality_is_left_as_it_is() {
        assert_eq!(after_a_hit(0, DamageCheats::default(), 0), QUARTER);
        assert_eq!(after_a_hit(1, DamageCheats { chevy: true, ..DamageCheats::default() }, 0), QUARTER);
    }

    #[test]
    fn the_valhalla_cheat_puts_a_biped_and_a_vehicle_back_at_full_vitality() {
        assert_eq!(after_a_hit(0, VALHALLA, 0), 1.0);
        assert_eq!(after_a_hit(1, VALHALLA, 0), 1.0);
    }

    #[test]
    fn the_valhalla_cheat_leaves_other_kinds_alone() {
        assert_eq!(after_a_hit(3, VALHALLA, 0), QUARTER);
    }

    #[test]
    fn the_valhalla_cheat_leaves_the_damage_the_definition_flags_alone() {
        assert_eq!(after_a_hit(0, VALHALLA, LEAVES_VALHALLA), QUARTER);
        assert_eq!(after_a_hit(0, VALHALLA, !LEAVES_VALHALLA), 1.0);
    }
}
