//! The weapon update `fdfb0` as typed Rust (docs/engine/sim-world/sim-world-design.md,
//! slice K5; the guest contract is docs/engine/sim-objects/object-update-bodies-types.md,
//! "Slice 9 body"): the `weap` descriptor's slot `+40`, which the type
//! dispatcher runs after the item update ([`crate::item`]). [`update`] is
//! `async` over [`WeaponHost`], which answers the reads of the game's data
//! and makes each guest callee one awaited guest call; the body is a working
//! copy ([`ObjectRecord`]) the host writes out before a call and reads back
//! after.
//!
//! One kernel, three groups in the order retail runs them:
//!
//! - [`state`] (`fdfb0..fe5ff`): the weapon-wide state, the animation
//!   block, the timers and charge, the heat and its overheat, the effect,
//!   and the definition's `+2c0` entries (`fdd50` each).
//! - [`triggers`] (`fe5ff..fefee`): the definition's triggers, a state
//!   machine of eight states over body state of `0c` bytes at `+20c`.
//! - [`barrels`] (`fefee..ff576`): the definition's barrels, body state of
//!   `34` bytes at `+1a4`, four states, the heat and the spin.
//!
//! **Frame.** Retail keeps the flag bytes the groups pass on, and the out
//! bytes and words its callees fill, in its stack frame, and hands the
//! callees their addresses: a [`Frame`] at retail's offsets (relative to the
//! `esp` after the prologue, `S`), which the host copies to guest memory
//! around each call that takes a pointer into it. `[S+13]` is the result
//! byte, `[S+14]` and `[S+15]` a trigger's or barrel's down and held inputs,
//! `[S+16]` not ready, `[S+17..+1b]` out bytes, `[S+1c..+22]` the body's
//! `+16e` bits the triggers choose their inputs from, and `[S+3c..+48]` out
//! words.
//!
//! The float arithmetic is `f32` in retail's operand order (scalar SSE);
//! the barrel heat's `_ftol2` sequence and the spin's clamp are x87 and
//! are the host's ([`WeaponHost::heat_byte`], [`WeaponHost::spin_clamp`]).

use guest_layout::{Datum, Off};
use std::future::Future;

use crate::object_core::ObjectCore;
use crate::table::ObjectRecord;

pub mod barrels;
pub mod import;
pub mod leaves;
pub mod part;
pub mod registered;
pub mod state;
pub mod triggers;
pub mod writers;

pub(crate) const NONE: u32 = u32::MAX;

/// Body offsets the groups read, from [`WeaponPart`] (and the core's), in
/// the order the update's own names give them.
pub mod body {
    use super::part::WeaponPart;
    use crate::kind_part::in_body;
    use crate::object_core::ObjectCore;

    /// The animation block's offset into the body, none for `ffff`.
    pub const ANIMATION: u32 = ObjectCore::ANIMATION_MANAGER.offset;
    /// The weapon's flags: bit 0 in a holder's hand, bit 1 the effect's
    /// source ([`EFFECT`]), bit 3 the magazines report.
    pub const FLAGS: u32 = in_body(WeaponPart::FLAGS).offset;
    /// The handle `d1490` is given when [`FLAGS`] bit 0 is set: the holder.
    pub const HOLDER: u32 = in_body(WeaponPart::HOLDER).offset;
    /// The flags the state group keeps: bit 1 overheated or not ready, bit 3
    /// cleared by the overheat, bit 4 the value's effect started, bit 5 the
    /// countdown has run out.
    pub const STATE_FLAGS: u32 = in_body(WeaponPart::FIRED_FLAGS).offset;
    /// The shot flags: bit 0 toggles the value's goal, bit 5 not ready, bit 7
    /// calls `105840`.
    pub const SHOT_FLAGS: u32 = in_body(WeaponPart::SHOT_FLAGS).offset;
    /// The ticks the input has been held, cleared when the weapon is not ready.
    pub const INPUT_COUNT: u32 = in_body(WeaponPart::INPUT_COUNT).offset;
    /// Ticks counted down each update.
    pub const BUSY_TICKS: u32 = in_body(WeaponPart::BUSY_TICKS).offset;
    pub const HEAT: u32 = in_body(WeaponPart::HEAT).offset;
    pub const AGE: u32 = in_body(WeaponPart::AGE).offset;
    pub const HEAT_HOLD: u32 = in_body(WeaponPart::HEAT_HOLD).offset;
    pub const VALUE: u32 = in_body(WeaponPart::VALUE).offset;
    pub const VALUE_GOAL: u32 = in_body(WeaponPart::VALUE_GOAL).offset;
    /// The object the weapon's shots aim at, none when it no longer resolves.
    pub const LINK: u32 = in_body(WeaponPart::TARGET).offset;
    pub const COUNTDOWN: u32 = in_body(WeaponPart::COUNTDOWN).offset;
    pub const EFFECT: u32 = in_body(WeaponPart::EFFECT).offset;
}

/// The frame's size and offsets (`S` the `esp` after the prologue).
pub const FRAME_LEN: usize = 0x50;

/// A weapon's stack frame at retail's offsets from `S`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame(pub [u8; FRAME_LEN]);

impl Default for Frame {
    fn default() -> Self {
        Frame([0; FRAME_LEN])
    }
}

impl Frame {
    /// `[S+13]`: the result byte.
    pub const RESULT: usize = 0x13;
    /// `[S+14]`, `[S+15]`: the input down and held.
    pub const DOWN: usize = 0x14;
    pub const HELD: usize = 0x15;
    /// `[S+16]`: not ready.
    pub const NOT_READY: usize = 0x16;
    /// `[S+1c..+22]`: one byte per input kind (the trigger definition's
    /// `input`), set from the shot flags' bits by the state group.
    pub const INPUTS: usize = 0x1c;

    pub fn get(&self, at: usize) -> u8 {
        self.0[at]
    }
    pub fn set(&mut self, at: usize, v: u8) {
        self.0[at] = v;
    }
    /// The little-endian word at `at`.
    pub fn word(&self, at: usize) -> u32 {
        u32::from_le_bytes([self.0[at], self.0[at + 1], self.0[at + 2], self.0[at + 3]])
    }
    pub fn set_word(&mut self, at: usize, v: u32) {
        self.0[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
}

/// The reads of a body at retail's offsets.
pub(crate) trait Raw {
    fn b8(&self, at: u32) -> u8;
    fn b16(&self, at: u32) -> u16;
    fn b32(&self, at: u32) -> u32;
    fn bf(&self, at: u32) -> f32;
    fn put8(&mut self, at: u32, v: u8);
    fn put16(&mut self, at: u32, v: u16);
    fn put32(&mut self, at: u32, v: u32);
    fn putf(&mut self, at: u32, v: f32);
}

impl Raw for ObjectRecord {
    fn b8(&self, at: u32) -> u8 {
        self.field(Off::<u8>::new(at))
    }
    fn b16(&self, at: u32) -> u16 {
        self.field(Off::<u16>::new(at))
    }
    fn b32(&self, at: u32) -> u32 {
        self.field(Off::<u32>::new(at))
    }
    fn bf(&self, at: u32) -> f32 {
        self.field(Off::<f32>::new(at))
    }
    fn put8(&mut self, at: u32, v: u8) {
        self.set_field(Off::<u8>::new(at), v);
    }
    fn put16(&mut self, at: u32, v: u16) {
        self.set_field(Off::<u16>::new(at), v);
    }
    fn put32(&mut self, at: u32, v: u32) {
        self.set_field(Off::<u32>::new(at), v);
    }
    fn putf(&mut self, at: u32, v: f32) {
        self.set_field(Off::<f32>::new(at), v);
    }
}

/// The smallest body the update reaches before its trigger and barrel
/// state (which it reads at their own offsets).
pub const BODY_MIN: usize = ObjectCore::SIZE + part::WeaponPart::SIZE as usize;

/// Image constants and the globals the update reads once.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Constants {
    /// The game time's step (`+4`): a tick's length.
    pub tick: f32,
    /// `45dbb4`: the barrel heat's byte, scaled.
    pub heat_scale: f32,
    /// `43fde4`: the heat, weighed.
    pub heat_weight: f32,
    /// The binary64 bounds of the spin: `45dcc0` above, `45dbe0` below.
    pub spin_max: f64,
    pub spin_min: f64,
}

/// The weapon definition's fields the update reads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Definition {
    /// The tag's address.
    pub address: u32,
    /// `+12c`: bit 1 the owner has the effect, bit 10 and bit 27 the
    /// charge and the item hand.
    pub flags_12c: u32,
    /// `+150`: the heat the overheat ends at.
    pub heat_floor: f32,
    /// `+154`: the heat the overheat starts at.
    pub heat_limit: f32,
    /// `+160`, `+168`: the cooling rates, normal and overheated.
    pub cool: f32,
    pub cool_overheated: f32,
    /// `+170`: the effect the weapon makes, none for no effect.
    pub effect: u32,
    /// `+248`, `+250`: what the value rising and falling starts (none).
    pub value_up_start: u32,
    pub value_down_start: u32,
    /// `+254`: how the heat bonus slows the cooling.
    pub cool_scale: f32,
    /// `+292`: the kind, 3 for the one whose overheat the bit `+16c.3`
    /// skips.
    pub kind: u16,
    /// `+2c0`: the entries `fdd50` runs for.
    pub entries: i32,
    /// `+2d8`, `+2dc`: the value's rates, rising and falling.
    pub value_rise: f32,
    pub value_fall: f32,
    /// `+2c8`: the trigger count, and the records (`40` bytes at `+2cc`),
    /// one for each of a positive count.
    pub trigger_count: i32,
    pub triggers: Vec<triggers::Trigger>,
    /// `+38`: a link the overheat effect's owner reads (none for none).
    pub link_38: u32,
    /// `+2d0`: the barrel count, and the records (`ec` bytes at `+2d4`),
    /// one for each of a positive count.
    pub barrel_count: i32,
    pub barrels: Vec<barrels::Barrel>,
}

/// The reads and calls the update makes. Each callout is handed the body;
/// the ones that take pointers into the frame are handed it too.
pub trait WeaponHost {
    fn constants(&self) -> Constants;
    fn definition(&self, datum: Datum) -> Definition;
    /// The word at `address`: the graph's state the animation reads.
    fn read16(&self, address: u32) -> u16;
    /// Body `+13c` of the object `handle` names.
    fn holder_of(&self, handle: u32) -> u32;

    /// `101690(object)`: its `al`.
    fn first(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = u8> + Send;
    /// `d1490(eax: handle, esi: object)`: the `xmm0` it answers.
    fn charge(&mut self, body: &mut ObjectRecord, handle: u32, object: u32) -> impl Future<Output = f32> + Send;
    /// `101fb0(eax: object)`: its `eax`, the owner or none.
    fn owner(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = u32> + Send;
    /// `badc0(eax: handle, -1)`: its `eax`.
    fn lookup(&mut self, body: &mut ObjectRecord, handle: u32) -> impl Future<Output = u32> + Send;
    /// `105e80(object)`: its `al`.
    fn ready(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = u8> + Send;
    /// `1daea0(edx: the definition of the datum's tag, arg)`: its `eax`.
    fn graph(&mut self, body: &mut ObjectRecord, datum: u32, arg: u32) -> impl Future<Output = u32> + Send;
    /// `1cb710(esi: the animation block; bf600, object, 0, 0, 0)`. The
    /// block is `block` bytes into the body (`fe0cf`: `movsx esi, [ebp+12a]`,
    /// `add esi, ebp`); the host adds the body's guest address.
    fn animate(&mut self, body: &mut ObjectRecord, object: u32, block: u32) -> impl Future<Output = ()> + Send;
    /// `105740(eax: object)`.
    fn playing(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
    /// `105800(ecx: object)`.
    fn stopped(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
    /// `10d4e0(edx: object)`.
    fn detached(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
    /// `105840(ecx: object)`.
    fn flagged(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
    /// `1039a0(eax: start, ecx: object; -1, 0, 0)`: `start` is the
    /// definition's `+248` or `+250`, the effect or sound it plays.
    fn value_started(&mut self, body: &mut ObjectRecord, start: u32, object: u32)
    -> impl Future<Output = ()> + Send;
    /// `101f20(eax: object)`: its `eax`.
    fn overheat_owner(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = u32> + Send;
    /// `c86e0(eax: handle; 0)`.
    fn overheat_notify(&mut self, body: &mut ObjectRecord, handle: u32) -> impl Future<Output = ()> + Send;
    /// `105fa0(ebx: object; state)`: 0e starts the overheat, 0f ends it.
    fn overheat_state(&mut self, body: &mut ObjectRecord, object: u32, state: u32) -> impl Future<Output = ()> + Send;
    /// `1685a6(ecx: object; 8000071, 1)`: its `eax`.
    fn overheat_ticks(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = u32> + Send;
    /// `103a60(eax: object, esi: effect)`: its `eax`, the effect; `esi` is the definition effect handle (`+170`), which the update holds there.
    fn effect_new(&mut self, body: &mut ObjectRecord, object: u32, effect: u32) -> impl Future<Output = u32> + Send;
    /// A clang effect at the point two melee blows met (`175fa0`, the effect
    /// spawn, from a descriptor the host builds: the chain point `1763a0`
    /// made from `position` and `forward`, the effect, no object or marker).
    /// A host that cannot call the guest plays nothing.
    fn step_effect_at(
        &mut self,
        body: &mut ObjectRecord,
        effect: u32,
        position: [f32; 3],
        forward: [f32; 3],
    ) -> impl Future<Output = ()> + Send {
        async move {
            let _ = (body, effect, position, forward);
        }
    }
    /// A melee blow's area damage ([`crate::melee_hook::PendingArea`]): the
    /// damage data init `d6660` on a record, the owner, position and
    /// direction written over it, then the area damage `d6c80(record,
    /// except)`, the call a grenade's burst makes. A host that cannot call
    /// the guest lands nothing.
    fn step_area_damage(
        &mut self,
        body: &mut ObjectRecord,
        area: crate::melee_hook::PendingArea,
    ) -> impl Future<Output = ()> + Send {
        async move {
            let _ = (body, area);
        }
    }
    /// `177610(eax: effect)`.
    fn effect_stop(&mut self, body: &mut ObjectRecord, effect: u32) -> impl Future<Output = ()> + Send;
    /// `177260(edi: effect; 1)`.
    fn effect_end(&mut self, body: &mut ObjectRecord, effect: u32) -> impl Future<Output = ()> + Send;
    /// `fdd50(object, index)`: its `al`.
    fn entry(&mut self, body: &mut ObjectRecord, object: u32, index: u32) -> impl Future<Output = u8> + Send;

    /// `102540(object, barrel, 0)`: its `al`.
    fn start(&mut self, body: &mut ObjectRecord, object: u32, barrel: u32) -> impl Future<Output = bool> + Send;
    /// `102f70(eax: object, ecx: barrel)`.
    fn stop(&mut self, body: &mut ObjectRecord, object: u32, barrel: u16) -> impl Future<Output = ()> + Send;
    /// `103a90(eax: object, trigger)`: its `al`.
    fn can_fire(&mut self, body: &mut ObjectRecord, object: u32, trigger: u32) -> impl Future<Output = bool> + Send;
    /// `103ce0(ecx: object, trigger)`.
    fn fire(&mut self, body: &mut ObjectRecord, object: u32, trigger: u32) -> impl Future<Output = ()> + Send;
    /// `103b10(eax: object, trigger)`.
    fn owner_fire(&mut self, body: &mut ObjectRecord, object: u32, trigger: u32) -> impl Future<Output = ()> + Send;
    /// `103bd0(eax: object, trigger)`.
    fn owner_spare(&mut self, body: &mut ObjectRecord, object: u32, trigger: u32) -> impl Future<Output = ()> + Send;
    /// `103c40(eax: object, trigger)`.
    fn owner_set(&mut self, body: &mut ObjectRecord, object: u32, trigger: u32) -> impl Future<Output = ()> + Send;
    /// `103b70(eax: object, trigger)`.
    fn weapon_trigger_begin_safe_tracking(&mut self, body: &mut ObjectRecord, object: u32, trigger: u32) -> impl Future<Output = ()> + Send;
    /// `106280(eax: object, &frame[word], &frame[byte])`: its `al`; the
    /// callee fills the frame's word and byte.
    fn owner_test(
        &mut self,
        body: &mut ObjectRecord,
        frame: &mut Frame,
        object: u32,
        word: usize,
        byte: usize,
    ) -> impl Future<Output = bool> + Send;
    /// `1061c0(eax: handle, &frame[40], &frame[1b])`: its `al`.
    fn owner_link(&mut self, body: &mut ObjectRecord, frame: &mut Frame, handle: u32) -> impl Future<Output = bool> + Send;
    /// `1027b0(eax: trigger, ecx: object, &frame[18], &frame[19], &frame[1a])`.
    fn inputs(&mut self, body: &mut ObjectRecord, frame: &mut Frame, object: u32, trigger: u32) -> impl Future<Output = ()> + Send;
    /// `102d60(eax: object, ecx: trigger)`.
    fn weapon_trigger_fully_charged(&mut self, body: &mut ObjectRecord, object: u32, trigger: u32) -> impl Future<Output = ()> + Send;
    /// `102e10(eax: object, edx: trigger)`.
    fn weapon_trigger_release_charge(&mut self, body: &mut ObjectRecord, object: u32, trigger: u32) -> impl Future<Output = ()> + Send;
    /// `102f10(eax: object, edx: trigger)`.
    fn weapon_trigger_overcharged(&mut self, body: &mut ObjectRecord, object: u32, trigger: u32) -> impl Future<Output = ()> + Send;

    /// `1023d0(eax: barrel; object)`: its `al`. The barrel indexes the
    /// definition's `ec`-byte records at `+2d4` (`imul eax, 0ec` at `1023d7`).
    fn weapon_barrel_check_for_reload(&mut self, body: &mut ObjectRecord, object: u32, barrel: u32) -> impl Future<Output = u8> + Send;
    /// `102100(eax: barrel; object, &frame[14], &frame[17])`: its `al`.
    fn weapon_barrel_can_fire_this_tick(
        &mut self,
        body: &mut ObjectRecord,
        frame: &mut Frame,
        object: u32,
        barrel: u32,
    ) -> impl Future<Output = bool> + Send;
    /// `102fb0(object, barrel)`.
    fn weapon_barrel_fire(&mut self, body: &mut ObjectRecord, object: u32, barrel: u32) -> impl Future<Output = ()> + Send;
    /// `103f60(object, barrel)`.
    fn weapon_barrel_finish_recover(&mut self, body: &mut ObjectRecord, object: u32, barrel: u32) -> impl Future<Output = ()> + Send;
    /// `103dd0(eax: object, barrel)`.
    fn weapon_barrel_idle(&mut self, body: &mut ObjectRecord, object: u32, barrel: u32) -> impl Future<Output = ()> + Send;
    /// `103e60(eax: object, barrel)`.
    fn weapon_barrel_recover(&mut self, body: &mut ObjectRecord, object: u32, barrel: u32) -> impl Future<Output = ()> + Send;
    /// `ba7f0(owner, args[0], args[1], args[2])`: the overheat effect.
    fn overheat_effect(
        &mut self,
        body: &mut ObjectRecord,
        owner: u32,
        args: [u32; 3],
    ) -> impl Future<Output = ()> + Send;
    /// The x87 sequence `(weighted + scaled) × [45dc38]` truncated by
    /// `_ftol2` (`322b0c`): its low byte.
    fn heat_byte(&mut self, body: &mut ObjectRecord, weighted: f32, scaled: f32) -> impl Future<Output = u8> + Send;

    /// The weapon steps games registered ([`crate::weapon_steps`]); the
    /// process's registry unless a host holds its own.
    fn weapon_steps(&self) -> std::sync::Arc<crate::weapon_steps::WeaponSteps> {
        crate::weapon_steps::registered()
    }

    /// The match's movement model, which enables a registered step; the
    /// first call of a match seals it against a rules override
    /// ([`crate::movement`]).
    fn movement_model(&mut self) -> crate::movement::MovementModel {
        crate::movement::resolve()
    }

    /// The format of the definition `datum` (the loaded map's format table,
    /// `sim_tags::formats`).
    fn format_of(&self, datum: u32) -> sim_tags::formats::TagFormat {
        sim_tags::formats::of(datum)
    }

    /// The game store of section `kind` in the host's world, for a
    /// registered step ([`crate::weapon_steps::WeaponStepHost::store`]).
    fn step_store(&mut self, kind: u16) -> Option<&mut dyn sim_world::Store> {
        let _ = kind;
        None
    }

    /// Whether an AI holds the fire of the weapon `body` (`object`): the
    /// unit that holds it is an AI in a seat that disallows AI shooting
    /// ([`crate::seat_ext::disallows_ai_shooting`]). Halo 2's seats disallow
    /// none, so the default is no.
    fn ai_fire_held(&mut self, body: &ObjectRecord, object: u32) -> bool {
        let _ = (body, object);
        false
    }

    /// The `weap` record of `object`'s definition for a registered step.
    fn step_weapon(&mut self, object: u32) -> Option<std::sync::Arc<sim_tags::generated::Weap>> {
        let _ = object;
        None
    }
}

/// `fdfb0 (object) -> al`, and the barrel loop's index above it: the
/// function's `eax`.
pub async fn update<H: WeaponHost>(host: &mut H, body: &mut ObjectRecord, object: u32) -> u32 {
    assert!(
        body.body.len() >= BODY_MIN,
        "weapon: a body of {} bytes is shorter than the weapon part's {BODY_MIN:#x}",
        body.body.len()
    );
    let def = host.definition(body.field(ObjectCore::DEFINITION));
    let k = host.constants();
    // The clang effects the melee hook queued play here, where a guest call
    // can be made ([`crate::melee_hook::queue_effect`]).
    for e in crate::melee_hook::take_effects() {
        host.step_effect_at(body, e.effect, e.position, e.forward).await;
    }
    for a in crate::melee_hook::take_areas() {
        host.step_area_damage(body, a).await;
    }
    let mut frame = Frame::default();
    let run = state::run(host, body, &mut frame, object, &def, &k).await;
    triggers::run(host, body, &mut frame, object, run.holder, &def).await;
    barrels::run(host, body, &mut frame, object, &def, &k, run.blend).await
}

/// `comiss a, b; jb`: below, or unordered.
pub(crate) fn below(a: f32, b: f32) -> bool {
    !(a >= b)
}

/// `comiss a, b; jbe`: below, equal, or unordered.
pub(crate) fn below_or_equal(a: f32, b: f32) -> bool {
    !(a > b)
}

#[cfg(test)]
mod tests;
