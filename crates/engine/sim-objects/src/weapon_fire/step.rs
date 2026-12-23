//! The barrel's trigger step `102fb0` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon update callees"), read at
//! its address with `h2 disasm`.
//!
//! `102fb0 (stack: object, barrel word)`; `ret 8`. The frame is `0x1c60`
//! bytes (`_chkstk`), so `S = entry esp - 0x1c70` is the `esp` the body keeps
//! once its four registers are pushed; its locals are [`Frame`]'s (the
//! marker records from `S + 0x70`).
//!
//! The barrel's state is a [`BarrelState`] in the weapon's body, its
//! definition record the definition's [`WeapBarrels`] element (`rec`).
//!
//! 1. Marks the object changed. Owed rounds of one or more are floored and
//!    truncated to a whole `count`, and the record's rounds per shot scaled
//!    by `count + 1`.
//! 2. Decides whether the barrel `fired` (the magazine's loaded rounds
//!    against the rounds per shot and the minimum loaded, the age, the mode
//!    gate `106030`, the holder's import fraction, the state's hold bit; a
//!    magazine that runs dry with its flag bit 1 installs selector 5 through
//!    `105a80`); a fired barrel marks the object again (`a7cd0`).
//! 3. A record with firing effects draws the next free entry of the state's
//!    mask (from a random start under `rec` flag 1) and a shot count between
//!    the entry's bounds, then picks the entry's effect and damage effect:
//!    empty for an unfired barrel (which sets the state's flags `0xc0`),
//!    misfire when the age past the misfire start rolls it, firing
//!    otherwise; with the effect's scale and the heat fraction.
//! 4. A fired barrel spends `count` from the state, notifies the feedback
//!    `105fa0`, heats and ages the weapon, runs the owner, holder and
//!    player notices, sets the weapon state `1058b0`, and plays its effect:
//!    the marker `b8d30`'s record (`rec` flag 12) through `176970`, otherwise
//!    the effect instance `1039a0`. Whatever the barrel did, a weapon past
//!    its heat detonation threshold may roll `104030`.
//!
//! The `x87` sequences are `f64` arithmetic under the game's 53-bit control
//! word. `eax` leaves as the last callee's, which no caller reads.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use sim_tags::generated::layout::{Weap, WeapBarrels, WeapBarrelsFiringEffects, WeapMagazines};

use super::barrel::{MarkerRecord, words};
use super::callee as shared;
use super::detach::global::{DRAW_SCALE, RNG};
use super::fp::{floor, ftol};
use super::NONE;
use crate::callout::Callout;
use crate::damage::guest::{GAME_MODE_RECORD, GuestMem, IMAGE_ONE};
use crate::fields::{Fields, kind_part};
use crate::unit_part::UnitPart;
use crate::weapon::part::{BarrelState, MagazineState, WeaponPart, barrel_state, magazine_state};

/// The entry's pushes and locals down to `S` (`esp - 0x1c70`).
pub const FRAME: u32 = 0x1c70;
/// Where the marker buffer starts in the frame.
pub const MARKERS_AT: u32 = 0x70;
/// The marker buffer's capacity.
pub const MARKER_CAPACITY: u32 = 0x40;

/// The guest globals the step reads.
pub mod global {
    /// `[510c54]`: the clock record; its dword `+8` is the game time.
    pub const CLOCK: u32 = 0x0051_0c54;
    /// `[4e8c24]`: the players' datum array; the data pointer is its `+0x44`,
    /// rows of [`super::PLAYER_SIZE`] bytes.
    pub const PLAYERS: u32 = 0x004e_8c24;
}

/// The guest functions the step calls.
pub mod callee {
    /// `(eax: object, ebx: source) -> al`, the game-mode gate (typed, `WEAPON_SOURCE_TEST`).
    pub const MODE_GATE: u32 = 0x0010_6030;
    /// `(eax: unit) -> xmm0`, the unit's import fraction (typed, `UNIT_IMPORT_FRACTION`).
    pub const IMPORT_FRACTION: u32 = 0x000d_1210;
    /// `(eax: selector; stack: object, slot); ret 8`, the slot installer (typed, `WEAPON_SLOT_INSTALL`).
    pub const SLOT_INSTALL: u32 = 0x0010_5a80;
    /// `(eax: object)`, marks the object's data changed.
    pub const MARK: u32 = 0x000a_7cd0;
    /// `(ebx: object; stack: code); ret 4`, the feedback (typed, `WEAPON_FEEDBACK`).
    pub const FEEDBACK: u32 = 0x0010_5fa0;
    /// `(eax: weapon) -> eax`, the owner (typed, `WEAPON_OWNER`).
    pub const OWNER: u32 = 0x0010_1fb0;
    /// `(eax: player, cl: 1)`, the owner's player's notice.
    pub const OWNER_NOTICE: u32 = 0x0016_28f0;
    /// `(eax: holder; stack: camo ding, camo regrowth rate); ret 8`, the holder's notice.
    pub const HOLDER_NOTICE: u32 = 0x000d_0e60;
    /// `(ebx: object, xmm0: the record's age per round)`, ages the weapon.
    pub const HEAT_CUE: u32 = 0x0010_1db0;
    /// `(stack: weapon, state, force) -> al; ret 0c`, the weapon state (typed, `WEAPON_SET_STATE`).
    pub const SET_STATE: u32 = 0x0010_58b0;
    /// `(eax: firing noise, ecx: holder; stack: flag); ret 4`, the holder's cue.
    pub const HOLDER_CUE: u32 = 0x000b_fc30;
    /// `(ecx: holder) -> eax`, the holder's unit.
    pub const HOLDER_UNIT: u32 = 0x000c_7100;
    /// `(edi: unit; stack: damage effect); ret 4`, the unit's effect.
    pub const UNIT_EFFECT: u32 = 0x000d_03e0;
    /// `(eax: word, xmm0: float) -> xmm0`, the fade curve.
    pub const FADE_CURVE: u32 = 0x0017_ca10;
    /// `(eax: player slot, ebx: object; stack: 0, float); ret 8`, the player's script look. The
    /// callee only saves and restores `ebx` (`push` at `1875bd`, reloaded at `1875be`), but the
    /// live-in table lists it. 1037be loads the selector into ebx and 10380a copies it to eax.
    pub const PLAYER_LOOK: u32 = 0x0018_7510;
    /// `(eax: holder; stack: 1); ret 4`, the holder's trigger notice.
    pub const TRIGGER_NOTICE: u32 = 0x000c_86e0;
    /// `(esi: object)`, destroys the weapon (`triggers::destroy`): a weapon
    /// past its heat detonation threshold runs it when the draw is below its
    /// detonation fraction.
    pub const DESTROY: u32 = 0x0010_4030;
    /// `(ecx: barrel, edx: weapon) -> eax`, the barrel's effect (typed, `WEAPON_BARREL_EFFECT`).
    pub const BARREL_EFFECT: u32 = 0x0010_1b10;
    /// `(eax: weapon) -> eax`, the weapon's holder effect (typed).
    pub const HOLDER_EFFECT: u32 = 0x0010_1ec0;
    /// `(cl: 0, ebx: out; stack: holder, record, 0x40) -> ax; ret 0c`, the marker transforms.
    pub const MARKERS: u32 = 0x000b_8d30;
    /// `(edx: 0, xmm0: scale; stack: 9 words); ret 24`, the effect spawn on a marker.
    pub const MARKER_EFFECT: u32 = 0x0017_6970;
    /// `(ecx: weapon, eax: effect; stack: instance, scale, extra) -> eax; ret 0c`, the effect instance (typed).
    pub const EFFECT_INSTANCE: u32 = 0x0010_39a0;
}

use callee::*;
use global::*;

/// A player record's size in [`global::PLAYERS`].
pub const PLAYER_SIZE: u32 = 0x21c;
/// A player record's script look selector word, `-1` for none.
const PLAYER_LOOK_SELECTOR: u32 = 0x28;
/// The weapon body's game time of its last shot (past [`WeaponPart`]'s end).
const LAST_FIRED: u32 = 0x248;

/// [`Weap::WEAPON_FLAGS`] bits the step tests.
mod weapon_flag {
    /// A weapon whose age reaches one does not fire.
    pub const AGE_STOPS: u32 = 1 << 11;
    /// A weapon whose holder has an import fraction does not fire.
    pub const IMPORT_STOPS: u32 = 1 << 19;
    /// The weapon does not age.
    pub const NO_AGE: u32 = 1 << 26;
}

/// [`WeapBarrels::FLAGS`] bits the step tests.
mod record_flag {
    /// The firing effects start from a random entry.
    pub const RANDOM_EFFECT: u32 = 1 << 1;
    /// The barrel fires with fewer rounds loaded than a shot takes.
    pub const FIRES_SHORT: u32 = 1 << 2;
    /// No ejection port fraction.
    pub const NO_EJECTION: u32 = 1 << 4;
    /// The effect plays on one of the barrel's markers.
    pub const ONE_MARKER: u32 = 1 << 12;
}

guest_layout::layout! {
    /// The trigger step's frame (`S`).
    pub struct Frame: 0x1c70 {
        /// The record's offset in the barrels' block (`0xec * barrel`),
        /// then the heat detonation draw.
        RECORD_OFFSET record_offset @ 0x40: u32,
        DETONATION_DRAW detonation_draw @ 0x40: u32,
        /// The player's look blend handed to `187510`.
        LOOK_BLEND look_blend @ 0x44: f32,
        /// The barrel index (sign-extended).
        BARREL barrel @ 0x48: u32,
        /// The object's slot times twelve, its header's offset.
        SLOT_BYTES slot_bytes @ 0x4c: u32,
        /// The barrel's definition record.
        RECORD record @ 0x50: u32,
        /// The marker's point and direction, and the marker name, handed to
        /// `176970`.
        EFFECT_POINT effect_point @ 0x54: [f32; 3],
        EFFECT_DIRECTION effect_direction @ 0x60: [f32; 3],
        MARKER_NAME marker_name @ 0x6c: u32,
    }
}

fn draw<H: GuestMem + ?Sized>(h: &mut H) -> u32 {
    let cell = h.read_u32(RNG);
    let state = h.read_u32(cell).wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    h.write_u32(cell, state);
    state >> 16
}

/// `102fb0`.
pub async fn step<H: Callout>(h: &mut H, entry_esp: u32, object: u32, barrel_arg: u32) {
    let s = entry_esp.wrapping_sub(FRAME);
    h.enter(s);
    let barrel_w = barrel_arg as u16;
    let barrel = i32::from(barrel_w as i16) as u32;
    let body = h.body(Datum(object));
    let weapon = kind_part(body);
    let tag = h.read_u32(body);
    let record_offset = barrel.wrapping_mul(WeapBarrels::SIZE);
    let def = h.definition(tag);
    let rec = h.field(def, Weap::BARRELS).wrapping_add(record_offset);
    // 102fe6..10302b spills these locals before any branch. The marker
    // path later reuses the first slot. The first spill precedes two pushes.
    h.set_field(s, Frame::SLOT_BYTES, (object & 0xffff) * 12);
    h.set_field(s, Frame::BARREL, barrel);
    h.set_field(s, Frame::RECORD_OFFSET, record_offset);
    h.set_field(s, Frame::RECORD, rec);
    let state = barrel_state(body, barrel);
    let holder = if h.read_u8(WeaponPart::FLAGS.at(weapon)) & 1 != 0 { h.field(weapon, WeaponPart::HOLDER) } else { NONE };
    let mut rounds = i32::from(h.field(rec, WeapBarrels::ROUNDS_PER_SHOT));
    let mut count: i32 = 0;
    let mut fired = false;
    let mut misfire = false;
    let (mut effect, mut damage) = (NONE, NONE);
    let (mut heat_fraction, mut effect_scale) = (0.0f32, 0.0f32);
    let one = h.f32_at(IMAGE_ONE);
    h.call("barrel step mark b7360", GuestCall::new(shared::MARK_CHANGED).eax(object)).await;
    let owed = h.field(state, BarrelState::ROUNDS_OWED);
    // `comiss; jb`: below one, or unordered, skips.
    if owed >= one {
        count = ftol(floor(f64::from(owed))) as i32;
        rounds = count.wrapping_add(1).wrapping_mul(rounds);
    }
    'decide: {
        let magazine = h.field(rec, WeapBarrels::MAGAZINE_INDEX) as u16;
        let aged_out = |h: &H| h.field(def, Weap::WEAPON_FLAGS) & weapon_flag::AGE_STOPS != 0 && h.field(weapon, WeaponPart::AGE) >= one;
        if magazine == 0xffff {
            if aged_out(h) {
                break 'decide;
            }
        } else {
            let index = i32::from(magazine as i16) as u32;
            let magazines = h.field(def, Weap::MAGAZINES);
            let slot = magazine_state(body, index);
            let loaded = h.field(slot, MagazineState::ROUNDS_LOADED);
            let magazine_def = index.wrapping_mul(WeapMagazines::SIZE).wrapping_add(magazines);
            let loaded_rounds = i32::from(loaded as i16);
            if loaded_rounds < rounds {
                let per_shot = h.field(rec, WeapBarrels::ROUNDS_PER_SHOT);
                if !((loaded as i16) < per_shot) {
                    count = 0;
                    rounds = i32::from(per_shot);
                }
            }
            if loaded_rounds < rounds && h.field(rec, WeapBarrels::FLAGS) & record_flag::FIRES_SHORT == 0 {
                break 'decide;
            }
            if aged_out(h) && h.call("barrel step mode gate 106030", GuestCall::new(MODE_GATE).eax(object)).await.eax as u8 == 0 {
                break 'decide;
            }
            let held = u32::from(h.field(slot, MagazineState::ROUNDS_LOADED));
            if (held as u16 as i16) < h.field(rec, WeapBarrels::MINIMUM_ROUNDS_LOADED) {
                break 'decide;
            }
            if h.field(def, Weap::WEAPON_FLAGS) & weapon_flag::IMPORT_STOPS != 0 && holder != NONE {
                let kind = h.read_u8(h.header(Datum(holder)).wrapping_add(3));
                if (1u32 << (kind & 31)) & 2 != 0 {
                    let r = h.call("barrel step import fraction d1210", GuestCall::new(IMPORT_FRACTION).eax(holder)).await;
                    if f32::from_bits(r.xmm0 as u32) > 0.0 {
                        break 'decide;
                    }
                }
            }
            if h.field(state, BarrelState::FLAGS) & 4 != 0 {
                break 'decide;
            }
            if (h.read_u8(WeaponPart::FLAGS.at(weapon)) >> 3) & 1 != 0 {
                h.set_field(slot, MagazineState::ROUNDS_LOADED, (held as i32).wrapping_sub(rounds) as u16);
            }
            if (h.field(slot, MagazineState::ROUNDS_LOADED) as i16) <= 0 {
                h.set_field(slot, MagazineState::ROUNDS_LOADED, 0);
            } else if h.read_u8(WeapMagazines::FLAGS.at(magazine_def)) & 2 != 0 {
                let word = u32::from(h.field(rec, WeapBarrels::MAGAZINE_INDEX) as u16);
                h.call("barrel step slot install 105a80", GuestCall::new(SLOT_INSTALL).eax(5).ecx(word).args([object, word])).await;
            }
        }
        fired = true;
        h.call("barrel step mark a7cd0", GuestCall::new(MARK).eax(object)).await;
    }

    if h.field(rec, WeapBarrels::FIRING_EFFECTS_COUNT) > 0 {
        if h.field(state, BarrelState::EFFECT_SHOTS) <= 0 {
            draw_effect(h, rec, state);
        }
        let at = i32::from(h.field(state, BarrelState::EFFECT_CURSOR) as i16) as u32;
        let shots = h.field(state, BarrelState::EFFECT_SHOTS);
        h.set_field(state, BarrelState::EFFECT_SHOTS, (shots as u16).wrapping_sub(1) as i16);
        let entry = h.field(rec, WeapBarrels::FIRING_EFFECTS).wrapping_add(at.wrapping_mul(WeapBarrelsFiringEffects::SIZE));
        let misfire_start = h.field(def, Weap::AGE_MISFIRE_START);
        if misfire_start > 0.0 && one > misfire_start && h.field(weapon, WeaponPart::AGE) > misfire_start {
            let age = h.field(weapon, WeaponPart::AGE);
            let r = draw(h);
            let a = (f64::from(age) - f64::from(misfire_start)) * f64::from(h.field(def, Weap::AGE_MISFIRE_CHANCE));
            let a = a / (f64::from(one) - f64::from(misfire_start));
            let b = f64::from(r) * f64::from(h.f32_at(DRAW_SCALE));
            if a > b {
                misfire = true;
            }
        }
        // The entry's effect and damage pairs: firing, misfire, empty.
        let kind: u32;
        if !fired {
            let flags = h.field(state, BarrelState::FLAGS);
            h.set_field(state, BarrelState::FLAGS, flags | 0xc0);
            kind = 2;
            effect_scale = one;
            heat_fraction = 0.0;
        } else {
            effect_scale = h.field(state, BarrelState::FIRING);
            if misfire {
                kind = 1;
                heat_fraction = 0.0;
            } else {
                kind = 0;
                let d = h.field(def, Weap::OVERHEATED_THRESHOLD);
                heat_fraction = if d == 0.0 { 0.0 } else { h.field(weapon, WeaponPart::HEAT) / d };
            }
        }
        effect = h.read_u32(WeapBarrelsFiringEffects::FIRING_EFFECT.at(entry).wrapping_add(kind * 8));
        damage = h.read_u32(WeapBarrelsFiringEffects::FIRING_DAMAGE.at(entry).wrapping_add(kind * 8));
    }

    if fired {
        fire(h, s, object, barrel, body, def, rec, state, holder, count, misfire, damage).await;
    }

    if h.field(weapon, WeaponPart::HEAT) > h.field(def, Weap::HEAT_DETONATION_THRESHOLD) {
        let r = draw(h);
        h.set_field(s, Frame::DETONATION_DRAW, r);
        let b = f64::from(r) * f64::from(h.f32_at(DRAW_SCALE));
        if f64::from(h.field(def, Weap::HEAT_DETONATION_FRACTION)) > b {
            h.call("barrel step cool 104030", GuestCall::new(DESTROY).esi(object)).await;
        }
    }
    h.set_field(state, BarrelState::LATCH, 0);
    if h.field(rec, WeapBarrels::FLAGS) & record_flag::ONE_MARKER != 0 {
        marker_effect(h, s, object, barrel, state, effect, effect_scale, heat_fraction).await;
    } else {
        let instance = h.field(state, BarrelState::EFFECT_INSTANCE);
        let call = GuestCall::new(EFFECT_INSTANCE).eax(effect).ecx(object).args([instance, effect_scale.to_bits(), heat_fraction.to_bits()]);
        let r = h.call("barrel step effect instance 1039a0", call).await;
        h.set_field(state, BarrelState::EFFECT_INSTANCE, r.eax);
    }
}

/// Draws the next free firing effect entry of the state's mask and its shot
/// count.
fn draw_effect<H: Callout>(h: &mut H, rec: u32, state: u32) {
    let start = u32::from(h.field(state, BarrelState::EFFECT_CURSOR));
    let mut cursor = start;
    if h.field(rec, WeapBarrels::FLAGS) & record_flag::RANDOM_EFFECT != 0 {
        let r = draw(h);
        cursor = ((r as i32) % h.field(rec, WeapBarrels::FIRING_EFFECTS_COUNT)) as u32;
    }
    let mut rounds_taken = 0u32;
    loop {
        let n = h.field(rec, WeapBarrels::FIRING_EFFECTS_COUNT) as u32;
        let full = (1u32 << (n & 31)).wrapping_sub(1);
        if u32::from(h.field(state, BarrelState::EFFECT_MASK)) == full {
            h.set_field(state, BarrelState::EFFECT_MASK, 0);
        }
        let mask = u32::from(h.field(state, BarrelState::EFFECT_MASK));
        let mut steps = 0u32;
        loop {
            let n = h.field(rec, WeapBarrels::FIRING_EFFECTS_COUNT);
            cursor = cursor.wrapping_add(1);
            if (cursor as u16 as i16 as i32) >= n {
                cursor = 0;
            }
            if mask & (1u32 << (cursor & 31)) == 0 {
                break;
            }
            steps += 1;
            assert!(steps < 0x1_0000, "barrel step 102fb0: every cursor of the mask {mask:#x} is taken (retail spins)");
        }
        let table = h.field(rec, WeapBarrels::FIRING_EFFECTS);
        let signed = cursor as u16 as i16 as i32 as u32;
        let entry = table.wrapping_add(signed.wrapping_mul(WeapBarrelsFiringEffects::SIZE));
        let bit = 1u32 << (signed & 31);
        let old = u32::from(h.field(state, BarrelState::EFFECT_MASK));
        h.set_field(state, BarrelState::EFFECT_CURSOR, cursor as u16);
        h.set_field(state, BarrelState::EFFECT_MASK, (bit | old) as u16);
        let low = h.field(entry, WeapBarrelsFiringEffects::SHOT_COUNT_LOWER_BOUND) as u16;
        let high = h.field(entry, WeapBarrelsFiringEffects::SHOT_COUNT_UPPER_BOUND) as u16;
        if low == high {
            h.set_field(state, BarrelState::EFFECT_SHOTS, low as i16);
        } else {
            let r = draw(h);
            let span = i32::from(high as i16).wrapping_sub(i32::from(low as i16));
            let v = ((span.wrapping_mul(r as i32)) as u32 >> 16).wrapping_add(u32::from(low));
            h.set_field(state, BarrelState::EFFECT_SHOTS, v as u16 as i16);
        }
        if h.field(state, BarrelState::EFFECT_SHOTS) > 0 || cursor as u16 == start as u16 {
            break;
        }
        rounds_taken += 1;
        assert!(rounds_taken < 0x1_0000, "barrel step 102fb0: the pattern's counters stay at zero (retail spins)");
    }
}

/// A fired barrel: the rounds spent, the feedback, heat and age, the
/// notices and the weapon state.
#[allow(clippy::too_many_arguments)]
async fn fire<H: Callout>(
    h: &mut H,
    s: u32,
    object: u32,
    barrel: u32,
    body: u32,
    def: u32,
    rec: u32,
    state: u32,
    holder: u32,
    count: i32,
    misfire: bool,
    damage: u32,
) {
    let barrel_w = barrel as u16;
    let weapon = kind_part(body);
    if count != 0 {
        let v = h.field(state, BarrelState::ROUNDS_OWED) - count as f32;
        h.set_field(state, BarrelState::ROUNDS_OWED, v);
    }
    h.set_field(state, BarrelState::EXTRA_SHOTS, count as u16);
    let fired = h.field(state, BarrelState::ROUNDS_FIRED);
    h.set_field(state, BarrelState::ROUNDS_FIRED, fired.wrapping_add(count.wrapping_add(1) as u16));
    let pick = h.field(state, BarrelState::MARKER_PICK);
    h.set_field(state, BarrelState::MARKER_PICK, pick.wrapping_add(1));
    let clock = h.read_u32(CLOCK);
    h.write_u32(body.wrapping_add(LAST_FIRED), h.read_u32(clock.wrapping_add(8)));
    let code = (if misfire { 3 } else { 1 }) + u32::from(barrel_w != 0);
    h.call("barrel step feedback 105fa0", GuestCall::new(FEEDBACK).ebx(object).args([code])).await;
    // The feedback may have moved the body: read it and the record again.
    let body2 = h.body(Datum(object));
    let def2 = h.definition(h.read_u32(body2));
    let rec2 = h.field(def2, Weap::BARRELS).wrapping_add(barrel.wrapping_mul(WeapBarrels::SIZE));
    let one2 = h.f32_at(IMAGE_ONE);
    if h.field(rec2, WeapBarrels::EJECTION_PORT_RECOVERY_TIME) > 0.0 && h.field(rec2, WeapBarrels::FLAGS) & record_flag::NO_EJECTION == 0 {
        h.set_field(barrel_state(body2, barrel), BarrelState::EJECTION, one2);
    }
    if h.field(rec, WeapBarrels::ILLUMINATION_RECOVERY_TIME) > 0.0 {
        h.set_field(barrel_state(body, barrel), BarrelState::ILLUMINATION, one2);
    }
    let mode_record = h.read_u32(GAME_MODE_RECORD);
    if h.read_u32(mode_record.wrapping_add(8)) == 2 {
        let owner = h.call("barrel step owner 101fb0", GuestCall::new(OWNER).eax(object)).await.eax;
        if owner != NONE {
            let player = h.field(kind_part(h.body(Datum(owner))), UnitPart::PLAYER).0;
            if player != NONE {
                let call = GuestCall::new(OWNER_NOTICE).eax(player).ecx((mode_record & !0xff) | 1);
                h.call("barrel step owner notice 1628f0", call).await;
            }
        }
    }
    if holder != NONE && !h.field(kind_part(h.body(Datum(holder))), UnitPart::PLAYER).is_none() {
        let (a, b) = (h.read_u32(Weap::ACTIVE_CAMO_DING.at(def)), h.read_u32(Weap::ACTIVE_CAMO_REGROWTH_RATE.at(def)));
        h.call("barrel step holder notice d0e60", GuestCall::new(HOLDER_NOTICE).eax(holder).args([a, b])).await;
    }
    let one3 = h.f32_at(IMAGE_ONE);
    let heat = h.field(rec, WeapBarrels::HEAT_GENERATED_PER_ROUND) + h.field(weapon, WeaponPart::HEAT);
    let uncapped = (h.read_u8(WeaponPart::FLAGS.at(weapon)) >> 3) & 1 != 0;
    h.set_field(weapon, WeaponPart::HEAT, heat);
    let mut check_one = true;
    if !uncapped {
        let cap = h.read_u32(Weap::OVERHEATED_THRESHOLD.at(def));
        if heat > f32::from_bits(cap) {
            h.write_u32(WeaponPart::HEAT.at(weapon), cap);
            check_one = false;
        }
    }
    if check_one && heat > one3 {
        h.set_field(weapon, WeaponPart::HEAT, one3);
    }
    if h.field(def, Weap::WEAPON_FLAGS) & weapon_flag::NO_AGE == 0 {
        let age = h.read_u32(WeapBarrels::AGE_GENERATED_PER_ROUND.at(rec));
        h.call("barrel step heat cue 101db0", GuestCall::new(HEAT_CUE).ebx(object).xmm0(u128::from(age))).await;
    }
    let weapon_state = 1 + u32::from(barrel_w != 0);
    h.call("barrel step set state 1058b0", GuestCall::new(SET_STATE).args([object, weapon_state, 0])).await;
    if !misfire {
        let flags = h.field(state, BarrelState::FLAGS);
        h.set_field(state, BarrelState::FLAGS, flags | 2);
        let fired_flags = h.field(weapon, WeaponPart::FIRED_FLAGS);
        h.set_field(weapon, WeaponPart::FIRED_FLAGS, fired_flags | 1);
        let noise = i32::from(h.field(rec, WeapBarrels::FIRING_NOISE)) as u32;
        h.call("barrel step holder cue bfc30", GuestCall::new(HOLDER_CUE).eax(noise).ecx(holder).args([1])).await;
    }
    if holder != NONE && damage != NONE {
        let unit = h.call("barrel step holder unit c7100", GuestCall::new(HOLDER_UNIT).ecx(holder)).await.eax;
        let target = if unit != NONE { unit } else { holder };
        h.call("barrel step unit effect d03e0", GuestCall::new(UNIT_EFFECT).edi(target).args([damage])).await;
    }
    if h.field(def, Weap::WEAPON_TYPE) == 3 && barrel_w == 1 {
        let fired_flags = h.field(weapon, WeaponPart::FIRED_FLAGS);
        h.set_field(weapon, WeaponPart::FIRED_FLAGS, fired_flags | 8);
    }
    if holder != NONE {
        player_look(h, s, rec, state, holder).await;
        h.call("barrel step trigger notice c86e0", GuestCall::new(TRIGGER_NOTICE).eax(holder).args([1])).await;
    }
}

/// The holder's player's script look: the angle change fraction through
/// the record's function, between the record's angle change bounds.
async fn player_look<H: Callout>(h: &mut H, s: u32, rec: u32, state: u32, holder: u32) {
    let unit_body = h.call("barrel step typed lookup badc0", GuestCall::new(shared::GET_TYPED).eax(holder).args([3])).await.eax;
    if unit_body == 0 || h.field(kind_part(unit_body), UnitPart::PLAYER).is_none() {
        return;
    }
    let second = h.call("barrel step typed lookup badc0", GuestCall::new(shared::GET_TYPED).eax(holder).args([3])).await.eax;
    let player = if second == 0 { NONE } else { h.field(kind_part(second), UnitPart::PLAYER).0 };
    let players = h.read_u32(PLAYERS);
    let array = h.read_u32(players.wrapping_add(0x44));
    let record = array.wrapping_add((player & 0xffff).wrapping_mul(PLAYER_SIZE));
    let selector = i32::from(h.read_u16(record.wrapping_add(PLAYER_LOOK_SELECTOR)) as i16);
    if selector == -1 {
        return;
    }
    let curve = h.field(state, BarrelState::ANGLE_CHANGE);
    let function = u32::from(h.field(rec, WeapBarrels::ANGLE_CHANGE_FUNCTION));
    let call = GuestCall::new(FADE_CURVE).eax((array & 0xffff_0000) | function).xmm0(u128::from(curve.to_bits()));
    let x = f32::from_bits(h.call("barrel step fade curve 17ca10", call).await.xmm0 as u32);
    let [from, to] = h.field(rec, WeapBarrels::ANGLE_CHANGE_PER_SHOT);
    let v = (to - from) * x + from;
    h.set_field(s, Frame::LOOK_BLEND, v);
    let call = GuestCall::new(PLAYER_LOOK).eax(selector as u32).ebx(selector as u32).args([0, v.to_bits()]);
    h.call("barrel step player look 187510", call).await;
}

/// The effect on one of the barrel's markers: the shot counter modulo the
/// markers the lookup finds.
#[allow(clippy::too_many_arguments)]
async fn marker_effect<H: Callout>(h: &mut H, s: u32, object: u32, barrel: u32, state: u32, effect: u32, scale: f32, heat: f32) {
    let name = h.call("barrel step barrel effect 101b10", GuestCall::new(BARREL_EFFECT).ecx(barrel).edx(object)).await.eax;
    let first = h.call("barrel step holder effect 101ec0", GuestCall::new(HOLDER_EFFECT).eax(object)).await.eax;
    let buffer = s.wrapping_add(MARKERS_AT);
    let call = GuestCall::new(MARKERS).ecx(0).ebx(buffer).args([first, name, MARKER_CAPACITY]);
    let found = h.call("barrel step markers b8d30", call).await.eax as u16 as i16;
    if found < 1 {
        return;
    }
    let k = u32::from(h.field(state, BarrelState::MARKER_PICK)) % (found as u32);
    let second = h.call("barrel step holder effect 101ec0", GuestCall::new(HOLDER_EFFECT).eax(object)).await.eax;
    h.set_field(s, Frame::MARKER_NAME, name);
    let marker = buffer.wrapping_add(k.wrapping_mul(MarkerRecord::SIZE));
    let point = h.field(marker, words(MarkerRecord::POINT));
    h.set_field(s, words(Frame::EFFECT_POINT), point);
    let node = i32::from(h.field(marker, MarkerRecord::NODE) as i16) as u32;
    let direction = h.field(marker, words(MarkerRecord::DIRECTION));
    h.set_field(s, words(Frame::EFFECT_DIRECTION), direction);
    let call = GuestCall::new(MARKER_EFFECT)
        .edx(0)
        .xmm0(u128::from(scale.to_bits()))
        .args([effect, second, node, 1, Frame::EFFECT_POINT.at(s), heat.to_bits(), 0, 0, 0]);
    h.call("barrel step marker effect 176970", call).await;
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use guest_layout::Datum;
    use guest_layout::entry::{GuestCall, Regs};

    use super::*;
    use crate::damage::guest::GuestMem;

    const ENTRY: u32 = 0x0200_0000;
    const HEADERS: u32 = 0x0010_0000;
    const BODY: u32 = 0x0011_0000;
    const HOLDER_BODY: u32 = 0x0011_8000;
    const DEF: u32 = 0x0012_0000;
    const REC: u32 = 0x0013_0000;
    const TABLE: u32 = 0x0014_0000;
    const PLAYER_DATA: u32 = 0x0015_0000;
    const PLAYER_ARRAY: u32 = 0x0016_0000;
    const TYPED: u32 = 0x0017_0000;
    const OBJECT: u32 = 0xe100_0001;
    const HOLDER: u32 = 0xe100_0002;

    struct Scripted {
        bytes: HashMap<u32, u8>,
        calls: Vec<GuestCall>,
    }

    impl GuestMem for Scripted {
        fn read_u8(&self, at: u32) -> u8 {
            self.bytes.get(&at).copied().unwrap_or(0)
        }
        fn read_u16(&self, at: u32) -> u16 {
            u16::from_le_bytes([self.read_u8(at), self.read_u8(at + 1)])
        }
        fn read_u32(&self, at: u32) -> u32 {
            u32::from(self.read_u16(at)) | u32::from(self.read_u16(at + 2)) << 16
        }
        fn write_u8(&mut self, at: u32, v: u8) {
            self.bytes.insert(at, v);
        }
        fn write_u16(&mut self, at: u32, v: u16) {
            for (i, b) in v.to_le_bytes().into_iter().enumerate() {
                self.bytes.insert(at + i as u32, b);
            }
        }
        fn write_u32(&mut self, at: u32, v: u32) {
            for (i, b) in v.to_le_bytes().into_iter().enumerate() {
                self.bytes.insert(at + i as u32, b);
            }
        }
        fn header(&self, h: Datum) -> u32 {
            HEADERS + (h.0 & 0xffff) * 12
        }
        fn definition(&self, _: u32) -> u32 {
            DEF
        }
        fn info(&mut self, _: Datum) -> u32 {
            0
        }
        fn enter(&mut self, _: u32) {}
    }

    impl Callout for Scripted {
        async fn call(&mut self, _: &'static str, c: GuestCall) -> Regs {
            let eax = if c.target == shared::GET_TYPED { TYPED } else { 0 };
            self.calls.push(c);
            Regs { eax, ..Regs::default() }
        }
    }

    /// A barrel that fires (magazine word `0xffff`, no gates) with a one-entry
    /// pattern whose effect pair is set, held by a unit whose player has a
    /// script look selector of 3 and a look blend from 2.0 to 6.0.
    fn fired_barrel() -> Scripted {
        let mut s = Scripted { bytes: HashMap::new(), calls: Vec::new() };
        s.write_u32(HEADERS + 12 + 8, BODY);
        s.write_u32(HEADERS + 24 + 8, HOLDER_BODY);
        s.write_u8(BODY + 0x12c, 1);
        s.write_u32(BODY + 0x154, HOLDER);
        s.write_u32(DEF + 0x2d4, REC);
        s.write_u16(REC + 0x28, 0xffff);
        s.write_u32(REC + 0xe4, 1);
        s.write_u32(REC + 0xe8, TABLE);
        s.write_u32(TABLE + 0x20, 0x1234);
        s.put_f32(REC + 0xb0, 2.0);
        s.put_f32(REC + 0xb4, 6.0);
        s.put_f32(IMAGE_ONE, 1.0);
        s.write_u32(PLAYERS, PLAYER_DATA);
        s.write_u32(PLAYER_DATA + 0x44, PLAYER_ARRAY);
        s.write_u16(PLAYER_ARRAY + 0x28, 3);
        s
    }

    fn run(s: &mut Scripted) {
        let mut f = std::pin::pin!(step(s, ENTRY, OBJECT, 0));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(f.as_mut().poll(&mut cx).is_ready(), "a scripted host answers at once");
    }

    #[test]
    fn the_player_look_call_carries_the_selector_in_both_registers_and_the_blend() {
        let mut s = fired_barrel();
        run(&mut s);
        let look: Vec<&GuestCall> = s.calls.iter().filter(|c| c.target == PLAYER_LOOK).collect();
        assert_eq!(look.len(), 1, "one look call");
        let c = look[0];
        // The fade curve answers 0.0, so the blend is the record's first float.
        assert_eq!((c.eax, c.ebx), (Some(3), Some(3)));
        assert_eq!(c.args.as_slice(), [0, 2.0f32.to_bits()].as_slice());
    }
}
