//! The object damage update `d5de0` (docs/rewrites/sim-objects/object-update.md, "Slice
//! 8 body") as a typed system over [`DamageHost`]. The event readers of
//! the same slice are `crate::damage`.
//!
//! `(object: stack 0) -> al`; `ret 4`. It runs once per awake object from
//! the pre-update `bc470`. In retail order:
//!
//! 1. The damage information `d5b60` of the object; none ends the update
//!    with 0. A unit (type 0 or 1) in the campaign under the Black Eye
//!    skull, with a player, has its shield stun set to ten ticks.
//! 2. The damage sections: each section's countdown word (`+4`, the count
//!    in bits 3 and up, a kind in bits 0 to 2) falls by one; when it
//!    reaches zero the section is checked (`d9f70`), its damage applied
//!    (`da110`, through retail's `0x34`-byte record), its effects started
//!    (`dbc80`) and, if it was destroyed, told (`d6bc0`).
//! 3. A unit with an actor takes the actor's record (`1e4a10`).
//! 4. A pending kill (flag bit 13): the damage owner `d66d0`, the
//!    depletion `d6800`, the bit cleared.
//! 5. Pending damage (flag bits 5, 6 and 10) outside network mode 4 goes
//!    to `dbfb0`; the three bits are cleared either way.
//! 6. The shield's ceiling is one, or a player's rate (`1588b0`) in game
//!    mode 2.
//! 7. The shield runs while its vitality is above the threshold and the
//!    body is not depleted: the overshield charges to its cap (flag bit
//!    4), or drains toward the ceiling in game mode 2 (`14de90`,
//!    `13a6e8`, replicated with `0x80`).
//! 8. Otherwise a shield below its ceiling recharges once its stun runs out: the
//!    rate (the actor's or the information's) times the tick, times a
//!    unit's team rate (`1e9720`), the shield effect `ba7f0` and the
//!    recharge effect `176780` started once, replicated with `0x80`; a
//!    stun that has not run out counts down unless the stun timers hold
//!    (`138880`).
//! 9. The body (while it lives, is not depleted and is below its
//!    ceiling): the same shape over the vitality, replicated with `0x40`.
//! 10. Section damage decays: each live section's countdown or level falls
//!     by the definition's rate times the tick times a scale, rounded by
//!     an x87 `fistp` ([`DamageHost::round`]).
//! 11. The two recent-damage accumulators (`d8b50`), body then, unless
//!     flag bit 11, shield; with bit 11 the shield's accumulator folds
//!     into its running sum.
//!
//! The result is the one retail returns: `al` is whether anything changed
//! (or the last accumulator's own answer), and the high bytes are what the
//! last `eax` left, so the kernel tracks them. Retail also builds two
//! arguments out of frame leftovers (`dbfb0`'s flag words and `d8b50`'s
//! flag dword, whose callees read a byte); the kernel keeps the same
//! leftovers so the differential sees equal calls.
//!
//! The records are [`DamageBody`], [`DamageInfo`], [`ActorRecord`],
//! [`DamageSection`] and [`SectionDefinition`]; the host answers what the guest
//! still owns, each a callout (`sim_bridge::sim_damage_update`).

use std::future::Future;
use std::sync::Arc;

use sim_tags::TagBytes;
use sim_tags::formats::TagFormat;

use crate::damage_steps::{self, Branch, DamageSteps, Phase, Scales, Tick, Vitals};
use crate::movement::{Kind, MovementModel};

/// Offsets from the body.
pub mod at {
    /// The type byte.
    pub const KIND: u32 = 0xaa;
    /// The start of [`DamageBody`](super::DamageBody).
    pub const BODY: u32 = 0xe4;
    /// The block `da110` reads: a word at `+c4`, a word at `+c8` and a
    /// half-word at `+c2`.
    pub const BLOCK: [u32; 3] = [0xc4, 0xc8, 0xc2];
    /// The two recent-damage accumulators' bytes and floats: the body's
    /// (`+109`, `+100`, `+f8`) and the shield's (`+108`, `+fc`, `+f4`).
    pub const BODY_RECENT: [u32; 3] = [0x109, 0x100, 0xf8];
    pub const SHIELD_RECENT: [u32; 3] = [0x108, 0xfc, 0xf4];
}

/// Offsets from the damage information `d5b60` returns.
pub mod info {
    /// The start of [`DamageInfo`](super::DamageInfo).
    pub const RECORD: u32 = 0x38;
}

/// Offsets from the actor's record.
pub mod actor {
    /// The start of [`ActorRecord`](super::ActorRecord).
    pub const RECORD: u32 = 0x14;
    /// The word of an actor's table entry (`0x888` bytes apiece) that
    /// `1e4a10` takes.
    pub const SLOT: u32 = 0x54;
    /// The entries' size.
    pub const SIZE: u32 = 0x888;
}

/// Flag bits of [`DamageBody::flags`].
pub mod flags {
    /// The shield is still charging (cleared when it reaches its ceiling).
    pub const SHIELD_CHARGING: u16 = 0x2;
    /// The body is depleted.
    pub const DEPLETED: u16 = 0x4;
    /// The shield effect is to be started.
    pub const SHIELD_EFFECT: u16 = 0x8;
    /// The overshield is charging.
    pub const OVERSHIELD: u16 = 0x10;
    /// Pending damage of the first kind.
    pub const PENDING_A: u16 = 0x20;
    /// Pending damage of the second kind.
    pub const PENDING_B: u16 = 0x40;
    /// The body is regenerating (the effect is on).
    pub const BODY_RECHARGING: u16 = 0x100;
    /// The shield's recharge effect is on.
    pub const RECHARGE_EFFECT: u16 = 0x200;
    /// Pending damage of the third kind.
    pub const PENDING_C: u16 = 0x400;
    /// The shield's accumulator is not run through `d8b50`.
    pub const SHIELD_SUMS: u16 = 0x800;
    /// A kill is pending.
    pub const PENDING_KILL: u16 = 0x2000;
}

guest_layout::record! {
    /// The body's damage fields, from `+e4` ([`at::BODY`]) to the player.
    pub struct DamageBody: 0x5c, storage = bytes {
        /// The body's health (`+e4`).
        health @ 0x00: f32,
        /// The shield's vitality (`+e8`): the shield runs while it is
        /// above the threshold.
        shield_vitality @ 0x04: f32,
        /// The body's vitality (`+ec`).
        vitality @ 0x08: f32,
        /// The shield (`+f0`).
        shield @ 0x0c: f32,
        /// The shield's accumulator, its running sum (`+f4`) and pending
        /// value (`+fc`), and the body's (`+f8`, `+100`).
        shield_sum @ 0x10: f32,
        body_sum @ 0x14: f32,
        shield_pending @ 0x18: f32,
        body_pending @ 0x1c: f32,
        /// The shield's stun in ticks (`+104`).
        stun @ 0x20: u16,
        /// The body's regeneration stun (`+106`).
        regen_stun @ 0x22: u16,
        /// The shield accumulator's count (`+108`).
        shield_count @ 0x24: u8,
        /// The body accumulator's count (`+109`).
        body_count @ 0x25: u8,
        /// The flags ([`flags`], `+10a`).
        flags @ 0x26: u16,
        /// The sections' count in eighths (`+120`) and their offset from
        /// the body (`+122`), both signed.
        sections_size @ 0x3c: u16,
        sections_offset @ 0x3e: u16,
        /// The actor datum, all ones for none (`+12c`).
        actor @ 0x48: u32,
        /// The team (`+138`).
        team @ 0x54: u16,
        /// The player datum, all ones for none (`+13c`).
        player @ 0x58: u32,
    }
}

guest_layout::record! {
    /// The damage information's fields, from `+38` ([`info::RECORD`]).
    pub struct DamageInfo: 0xa0, storage = bytes {
        /// The body vitality's ceiling when there is no actor (`+38`).
        vitality_ceiling @ 0x00: f32,
        /// The recharge effect (`+b8`).
        effect @ 0x80: u32,
        /// How many section definitions (`+bc`).
        count @ 0x84: i32,
        /// The section definitions (`+c0`).
        sections @ 0x88: u32,
        /// The shield's recharge rate when there is no actor (`+d0`).
        shield_rate @ 0x98: f32,
        /// The vitality's regeneration rate when there is no actor (`+d4`).
        vitality_rate @ 0x9c: f32,
    }
}

guest_layout::record! {
    /// The actor's fields, from `+14` ([`actor::RECORD`]).
    pub struct ActorRecord: 0x5c, storage = bytes {
        /// The vitality's ceiling (`+14`).
        vitality_ceiling @ 0x00: f32,
        /// The vitality's regeneration rate (`+68`).
        vitality_rate @ 0x54: f32,
        /// The shield's recharge rate (`+6c`).
        shield_rate @ 0x58: f32,
    }
}

guest_layout::record! {
    /// One damage section of the body, `8` bytes apiece.
    pub struct DamageSection: 0x8, storage = bytes {
        /// The damage level (`+2`).
        level @ 0x02: u8,
        /// The countdown word: the count in bits 3 and up, a kind in bits
        /// 0 to 2 (`+4`).
        word @ 0x04: u16,
        /// The decay's countdown (`+6`).
        timer @ 0x06: u16,
    }
}

guest_layout::record! {
    /// A section definition (`0x38` bytes apiece): the decay rate.
    pub struct SectionDefinition: 0x30, storage = bytes {
        /// Level per second (`+2c`).
        rate @ 0x2c: f32,
    }
}

const NONE: u32 = u32::MAX;
/// The stun the Black Eye skull gives a player's shield.
const BLACK_EYE_STUN: u16 = 0xa;
/// The replicate bits: the shield's and the body's.
const SHIELD_BITS: u32 = 0x80;
const BODY_BITS: u32 = 0x40;
/// The stun's cap: it stops counting here.
const STUN_CAP: u16 = 0x7fff;

/// The constants retail reads from the image.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Constants {
    /// `1.0` (`0x45dbc0`): the shield's ceiling.
    pub one: f32,
    /// `0.0` (`0x45dbd8`): the overshield's gate.
    pub threshold: f32,
    /// The overshield's rate scale (`0x45dc0c`).
    pub rate_scale: f32,
    /// The overshield's cap (`0x45dbd4`).
    pub max_overshield: f32,
    /// The overshield's drain scale (`0x45e320`).
    pub drain_scale: f32,
    /// The section decay's scale (`0x45dc38`).
    pub byte_scale: f32,
}

/// What `da110` leaves in its record: the effect words and the flags
/// byte.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SectionOut {
    /// The word at record `+2c`: two half-word effects.
    pub effects: u32,
    /// The word at `+2e`: the second effect, then the flags byte and the
    /// byte after it.
    pub tail: u32,
    /// The byte at `+30`: bit 2 is "destroyed".
    pub flags: u8,
}

/// Where the damage owner `d66d0` writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// For a pending kill, passed on to `d6800`.
    Kill,
    /// For the shield's recharge effect, passed to `176780` in `ebx`.
    Recharge,
}

/// The arguments of one `d8b50` call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recent {
    /// The actor's record, 0 for none (`edx`).
    pub actor: u32,
    /// `al`.
    pub flag: u8,
    /// The stack word: the flag byte over what retail's frame held.
    pub word: u32,
    /// The accumulator's addresses: the count byte (`esi`), the pending
    /// float (`ebx`) and the running sum (`edi`).
    pub count: u32,
    pub pending: u32,
    pub sum: u32,
}

/// The body, the information and the guest calls of `d5de0`, answered by
/// the caller.
pub trait DamageHost {
    /// The object datum.
    fn object(&self) -> u32;
    /// The body's address.
    fn body_address(&self) -> u32;
    /// The type byte.
    fn kind(&self) -> u8;
    /// The damage fields as they are now.
    fn body(&self) -> DamageBody;
    fn info_record(&self, info: u32) -> DamageInfo;
    fn actor_record(&self, actor: u32) -> ActorRecord;
    /// The word `1e4a10` takes for an actor datum.
    fn actor_slot(&self, datum: u32) -> u32;
    /// Section `index` of the body, as it is now.
    fn section(&self, index: i32) -> DamageSection;
    /// Definition `index` of the definitions at `sections`.
    fn definition(&self, sections: u32, index: u32) -> SectionDefinition;
    /// The game mode (`[globals + 8]`).
    fn game_mode(&self) -> u32;
    /// The network mode (`[globals + c]`).
    fn network_mode(&self) -> u8;
    /// The Black Eye skull's byte.
    fn black_eye(&self) -> bool;
    fn constants(&self) -> Constants;
    /// The game time's ticks per second, signed.
    fn ticks(&self) -> i16;
    /// The tick's length in seconds.
    fn dt(&self) -> f32;
    /// The word retail's frame holds at `+24` when the entry starts: the
    /// leftover of an earlier call under the same stack, whose high bytes
    /// reach `d8b50`'s stack argument whenever this run writes only the
    /// slot's low byte (`d65a1`, `d661d`).
    fn frame_word(&self) -> u32;
    /// `fld; fistp`: a float rounded by the x87 under the guest's control
    /// word.
    fn round(&self, v: f32) -> i32;

    fn set_stun(&mut self, v: u16);
    fn set_regen_stun(&mut self, v: u16);
    fn set_flags(&mut self, v: u16);
    fn set_shield(&mut self, v: f32);
    fn set_vitality(&mut self, v: f32);
    fn set_shield_sum(&mut self, v: f32);
    fn set_shield_count(&mut self, v: u8);
    fn set_section(&mut self, index: i32, section: &DamageSection);

    /// `d5b60(ecx: object) -> eax`.
    fn damage_info(&mut self, object: u32) -> impl Future<Output = u32> + Send;
    /// `d9f70(eax: index, ecx: kind, edx: info; object) -> al`.
    fn section_check(&mut self, object: u32, info: u32, index: u32, kind: u32) -> impl Future<Output = bool> + Send;
    /// `da110(eax: kind; info, object, block, index, record)`: the host
    /// copies the body's block to retail's frame and zeroes the record.
    fn section_damage(
        &mut self,
        object: u32,
        info: u32,
        index: u32,
        kind: u32,
    ) -> impl Future<Output = SectionOut> + Send;
    /// `dbc80(object, effects, tail)`.
    fn section_effects(&mut self, object: u32, out: &SectionOut) -> impl Future<Output = ()> + Send;
    /// `d6bc0(object)`.
    fn section_destroyed(&mut self, object: u32) -> impl Future<Output = ()> + Send;
    /// `1e4a10(ecx: slot) -> eax`, the actor's record.
    fn actor(&mut self, slot: u32) -> impl Future<Output = u32> + Send;
    /// `d66d0(object, block)`.
    fn owner(&mut self, object: u32, owner: Owner) -> impl Future<Output = ()> + Send;
    /// `d6800(object, block, 1, 0)`; its `eax`.
    fn deplete(&mut self, object: u32) -> impl Future<Output = u32> + Send;
    /// `dbfb0(edi: object, esi: 0; a, b, 0)`.
    fn pending(&mut self, object: u32, a: u32, b: u32) -> impl Future<Output = ()> + Send;
    /// `1588b0(ecx: player; mode) -> xmm0`.
    fn player_rate(&mut self, player: u32, mode: u32) -> impl Future<Output = f32> + Send;
    /// `14de90(eax: object) -> eax`.
    fn overshield_owner(&mut self, object: u32) -> impl Future<Output = u32> + Send;
    /// `13a6e8(eax: owner; amount)`.
    fn overshield_drain(&mut self, owner: u32, amount: f32) -> impl Future<Output = ()> + Send;
    /// `a7a30(eax: object; bits)`.
    fn replicate(&mut self, object: u32, bits: u32) -> impl Future<Output = ()> + Send;
    /// `1e9720(eax: 3, ecx: team) -> xmm0`.
    fn team_rate(&mut self, team: u16) -> impl Future<Output = f32> + Send;
    /// `ba7f0(object, -1, 2, 0)`.
    fn shield_effect(&mut self, object: u32) -> impl Future<Output = ()> + Send;
    /// `176780(edx: object, ebx: the owner block, xmm0: 0; effect, 0, 0, 0)`.
    fn recharge_effect(&mut self, object: u32, effect: u32) -> impl Future<Output = ()> + Send;
    /// `138880() -> al`: whether the stun timers hold.
    fn stun_holds(&mut self) -> impl Future<Output = bool> + Send;
    /// `d8b50(eax: al, edx: actor, esi, ebx, edi; word)`; its `eax`.
    fn recent_damage(&mut self, call: Recent) -> impl Future<Output = u32> + Send;

    /// The damage steps games registered ([`crate::damage_steps`]); the
    /// process's registry unless a host holds its own.
    fn recharge_steps(&self) -> Arc<DamageSteps> {
        damage_steps::registered()
    }
    /// The match's movement model ([`crate::movement`]).
    fn recharge_model(&mut self) -> MovementModel {
        crate::movement::resolve()
    }
    /// The object's definition datum, all ones for none: a host that does
    /// not say runs Halo 2's recharge.
    fn recharge_definition(&self) -> u32 {
        u32::MAX
    }
    /// The format of the definition `datum` (the loaded map's format table).
    fn recharge_format(&self, datum: u32) -> TagFormat {
        sim_tags::formats::of(datum)
    }
    /// The tag bytes a registered step reads its numbers from; none when
    /// the host has no source, and Halo 2's recharge runs after a named gap.
    fn recharge_tags(&self) -> Option<&dyn TagBytes> {
        None
    }
    /// The `h3_damage_flags` of the object's model ([`Tick::h3_flags`]); 0
    /// for none.
    fn recharge_h3_flags(&self) -> u32 {
        0
    }
    /// The traits and the difficulty a registered step scales its recharge
    /// by; neutral unless the host sets them.
    fn recharge_scales(&mut self) -> Scales {
        Scales::default()
    }
    /// Ticks per second, for a registered step's overshield decay.
    fn tick_rate(&self) -> f32 {
        30.0
    }
}

fn sx16(v: u16) -> u32 {
    v as i16 as i32 as u32
}

/// `d5de0 (object: stack 0) -> al`; the whole `eax`, `ret 4`.
pub async fn update<H: DamageHost>(h: &mut H) -> u32 {
    let object = h.object();
    let body = h.body_address();
    let c = h.constants();
    // Types 0 and 1: the units.
    let unit = (1u32 << (h.kind() & 31)) & 3 != 0;

    let info = h.damage_info(object).await;
    if unit && h.game_mode() == 1 && h.black_eye() && h.body().player() != NONE {
        h.set_stun(BLACK_EYE_STUN);
    }
    if info == 0 {
        return 0;
    }
    let di = h.info_record(info);
    // The frame word at `[S+24]`, whose low byte retail overwrites with a
    // flag before it passes the dword to `d8b50`: it starts as the stack's
    // leftover, not zero, so its high bytes carry through as retail's do.
    let mut slot24 = h.frame_word();
    // The byte at `[S+13]`.
    let mut changed = 0u8;

    if di.count() > 0 {
        let size = h.body().sections_size();
        let n = sx16(size) >> 3;
        slot24 = n;
        if n as i32 > 0 {
            sections(h, object, info, n as i32, &mut changed).await;
        }
    }

    let mut actor = 0;
    if unit {
        let datum = h.body().actor();
        if datum != NONE {
            let slot = h.actor_slot(datum);
            actor = h.actor(slot).await;
        }
    }

    // The high bytes retail's `eax` holds when it builds `dbfb0`'s words.
    let mut high = 0u32;
    if h.body().flags() & flags::PENDING_KILL != 0 {
        h.owner(object, Owner::Kill).await;
        high = h.deplete(object).await & 0xffff_0000;
        let now = h.body().flags();
        h.set_flags(now & !flags::PENDING_KILL);
    }

    let word = h.body().flags();
    if word & (flags::PENDING_A | flags::PENDING_B | flags::PENDING_C) != 0 {
        if h.network_mode() != 4 {
            let eax = high | u32::from(word);
            let a = ((eax & !0xff) | u32::from((word as u8) >> 6)) & 0xffff_ff01;
            let b = (eax >> 10) & 0xffff_ff01;
            h.pending(object, a, b).await;
        }
        let now = h.body().flags();
        h.set_flags(now & !(flags::PENDING_A | flags::PENDING_B | flags::PENDING_C));
    }

    // The shield's ceiling.
    let mode = h.game_mode();
    let mut ceiling = c.one;
    if mode == 2 && unit {
        let player = h.body().player();
        if player != NONE {
            ceiling = h.player_rate(player, mode).await;
        }
    }

    if !stepped(h, &di, info, object, &mut changed).await {
        shield(h, &c, &di, object, actor, unit, mode, ceiling, &mut changed, &mut slot24).await;
        body_regeneration(h, &di, object, actor, unit, &mut changed).await;
    }
    decay(h, &c, info, &mut changed, &mut slot24).await;

    // The recent-damage accumulators.
    let flag = (h.body().flags() as u8 >> 2) & 1;
    slot24 = (slot24 & !0xff) | u32::from(flag);
    let first = h
        .recent_damage(Recent {
            actor,
            flag,
            word: slot24,
            count: body + at::BODY_RECENT[0],
            pending: body + at::BODY_RECENT[1],
            sum: body + at::BODY_RECENT[2],
        })
        .await;
    changed |= first as u8;
    let word = h.body().flags();
    if word & flags::SHIELD_SUMS == 0 {
        let flag = (word as u8 >> 3) & 1;
        slot24 = (slot24 & !0xff) | u32::from(flag);
        let last = h
            .recent_damage(Recent {
                actor,
                flag,
                word: slot24,
                count: body + at::SHIELD_RECENT[0],
                pending: body + at::SHIELD_RECENT[1],
                sum: body + at::SHIELD_RECENT[2],
            })
            .await;
        return (last & !0xff) | u32::from(changed | last as u8);
    }
    let body_state = h.body();
    let count = body_state.shield_count();
    if count as i8 > 0 {
        let sum = body_state.shield_pending() + body_state.shield_sum();
        h.set_shield_count(count.wrapping_sub(1));
        h.set_shield_sum(sum);
    }
    (u32::from(word) & 0xff00) | 1
}

/// The registered step that recharges this object, when the match's model
/// has one for a biped whose definition carries its data; a biped that lacks
/// the data is a named gap, and Halo 2's recharge runs.
fn step_route<H: DamageHost>(h: &mut H) -> Option<(Arc<DamageSteps>, MovementModel, u32)> {
    if h.kind() != 0 {
        return None;
    }
    let model = h.recharge_model();
    if matches!(model, MovementModel::Halo1 | MovementModel::Halo2) {
        return None;
    }
    let steps = h.recharge_steps();
    let tag = h.recharge_definition();
    match damage_steps::branch(model, steps.claim(model, Kind::Biped, h.recharge_format(tag))) {
        Branch::Step(model) => Some((steps, model, tag)),
        Branch::Gap(model) => {
            crate::movement::note_gap(model, Kind::Biped, tag);
            None
        }
        Branch::Halo2 => None,
    }
}

/// Steps 7 to 9 of the update through a registered step, when the object
/// has one: the stun countdowns and the recharge of the shield and the body
/// are the step's, and what Halo 2's update keeps around them (the flags,
/// the effects, the replication) is kept here. `false` when Halo 2's runs.
async fn stepped<H: DamageHost>(h: &mut H, di: &DamageInfo, info: u32, object: u32, changed: &mut u8) -> bool {
    let Some((steps, model, tag)) = step_route(h) else { return false };
    let Some(step) = steps.for_model(model) else { return false };
    let b = h.body();
    let vitals = Vitals { body: b.vitality(), shield: b.shield(), body_stun: b.regen_stun(), shield_stun: b.stun() };
    let was = b.flags();
    let holds = if vitals.shield_stun != 0 || vitals.body_stun != 0 { h.stun_holds().await } else { false };
    let tick = Tick {
        info,
        h3_flags: h.recharge_h3_flags(),
        dt: h.dt(),
        ticks: h.tick_rate(),
        scales: h.recharge_scales(),
        stun_holds: holds,
        dead: was & flags::DEPLETED != 0,
        locked: false,
        overshield: was & flags::SHIELD_CHARGING != 0,
        charging: was & flags::RECHARGE_EFFECT != 0,
        body_charging: was & flags::BODY_RECHARGING != 0,
        hold_charge: false,
        mode2: h.game_mode() == 2,
    };
    let answer = match h.recharge_tags() {
        Some(tags) => step.recharge(tags, &tick, vitals),
        None => Err("the host has no tag source for the step"),
    };
    let Some(r) = damage_steps::ran(answer, model, tag) else { return false };
    h.set_stun(r.vitals.shield_stun);
    h.set_regen_stun(r.vitals.body_stun);
    h.set_shield(r.vitals.shield);
    h.set_vitality(r.vitals.body);

    // The three state bits the step owns, as it returns them.
    let owned = flags::SHIELD_CHARGING | flags::RECHARGE_EFFECT | flags::BODY_RECHARGING;
    let mut state = 0;
    if r.overshield {
        state |= flags::SHIELD_CHARGING;
    }
    if r.charging {
        state |= flags::RECHARGE_EFFECT;
    }
    if r.body_charging {
        state |= flags::BODY_RECHARGING;
    }
    let now = h.body().flags();
    h.set_flags((now & !owned) | state);

    match r.shield {
        Phase::Idle | Phase::Overcharging => {}
        Phase::Stunned | Phase::Draining => {
            *changed = 1;
            h.replicate(object, SHIELD_BITS).await;
        }
        Phase::Charging => {
            if h.body().flags() & flags::SHIELD_EFFECT != 0 {
                let now = h.body().flags();
                h.set_flags(now & !flags::SHIELD_EFFECT);
                h.shield_effect(object).await;
            }
            if r.recharge_effect {
                h.owner(object, Owner::Recharge).await;
                h.recharge_effect(object, di.effect()).await;
            }
            *changed = 1;
            h.replicate(object, SHIELD_BITS).await;
        }
        Phase::Done => {
            h.replicate(object, SHIELD_BITS).await;
        }
    }
    match r.body {
        Phase::Idle | Phase::Overcharging => {}
        Phase::Stunned | Phase::Charging | Phase::Draining => {
            *changed = 1;
            h.replicate(object, BODY_BITS).await;
        }
        Phase::Done => {
            h.replicate(object, BODY_BITS).await;
        }
    }
    true
}

/// `d5ea0`: each section's countdown, and the ones that reach zero.
async fn sections<H: DamageHost>(h: &mut H, object: u32, info: u32, n: i32, changed: &mut u8) {
    for index in 0..n {
        let mut section = h.section(index);
        let word = section.word();
        let count = word >> 3;
        if count == 0 {
            continue;
        }
        let kind = u32::from(word & 7);
        let next = (u32::from(count) * 8).wrapping_sub(8) | kind;
        *changed = 1;
        section.set_word(next as u16);
        h.set_section(index, &section);
        if next & 0xfff8 != 0 {
            continue;
        }
        if !h.section_check(object, info, index as u32, kind).await {
            continue;
        }
        let out = h.section_damage(object, info, index as u32, kind).await;
        if out.effects & 0xffff != 0 || out.tail & 0xffff != 0 {
            h.section_effects(object, &out).await;
        }
        if out.flags & 4 != 0 {
            h.section_destroyed(object).await;
        }
    }
}

/// `d6089` to `d6256`: the overshield, then the shield's recharge.
#[allow(clippy::too_many_arguments)]
async fn shield<H: DamageHost>(
    h: &mut H,
    c: &Constants,
    di: &DamageInfo,
    object: u32,
    actor: u32,
    unit: bool,
    mode: u32,
    ceiling: f32,
    changed: &mut u8,
    slot24: &mut u32,
) {
    let flags_now = h.body().flags();
    if flags_now & flags::DEPLETED != 0 || !(h.body().shield_vitality() > c.threshold) {
        return;
    }
    if flags_now & flags::OVERSHIELD != 0 {
        // Charging toward the cap.
        let step = c.rate_scale / (f32::from(h.ticks()) * c.rate_scale);
        let v = step + h.body().shield();
        h.set_shield(v);
        if !(v >= c.max_overshield) {
            let now = h.body().flags();
            h.set_flags(now | flags::RECHARGE_EFFECT);
            *changed = 1;
        } else {
            h.set_shield(c.max_overshield);
            let now = h.body().flags();
            h.set_flags(now & !(flags::OVERSHIELD | flags::RECHARGE_EFFECT));
        }
        return;
    }

    // Not charging: drain above the ceiling in game mode 2.
    let shield_now = h.body().shield();
    if shield_now > ceiling && mode == 2 {
        let owner = h.overshield_owner(object).await;
        let rate = c.rate_scale / (f32::from(h.ticks()) * c.drain_scale);
        let shield_now = h.body().shield();
        let now = h.body().flags();
        h.set_flags(now & !flags::RECHARGE_EFFECT);
        let over = shield_now - c.one;
        *slot24 = over.to_bits();
        let amount = if !(rate > over) {
            h.set_shield(shield_now - rate);
            rate
        } else {
            h.set_shield(ceiling);
            over
        };
        if owner != NONE {
            h.overshield_drain(owner, amount).await;
        }
        h.replicate(object, SHIELD_BITS).await;
        *changed = 1;
        return;
    }

    if !(ceiling > h.body().shield()) {
        let now = h.body().flags();
        h.set_flags(now & !flags::RECHARGE_EFFECT);
        return;
    }
    let stun = h.body().stun();
    if stun != 0 {
        if !h.stun_holds().await && stun != STUN_CAP {
            h.set_stun(stun.wrapping_sub(1));
            *changed = 1;
        }
        let now = h.body().flags();
        h.set_flags(now & !flags::RECHARGE_EFFECT);
        h.replicate(object, SHIELD_BITS).await;
        return;
    }

    let rate = if actor != 0 { h.actor_record(actor).shield_rate() } else { di.shield_rate() };
    let mut step = h.dt() * rate;
    if unit {
        let team = h.body().team();
        step *= h.team_rate(team).await;
    }
    let word = h.body().flags();
    if word & flags::SHIELD_EFFECT != 0 {
        h.set_flags(word & !flags::SHIELD_EFFECT);
        h.shield_effect(object).await;
    }
    if h.body().flags() & flags::RECHARGE_EFFECT == 0 {
        h.owner(object, Owner::Recharge).await;
        h.recharge_effect(object, di.effect()).await;
    }
    let now = h.body().flags();
    h.set_flags(now | flags::RECHARGE_EFFECT);
    let v = h.body().shield() + step;
    h.set_shield(v);
    if !(v > ceiling) {
        *changed = 1;
    } else {
        h.set_shield(ceiling);
        let now = h.body().flags();
        h.set_flags(now & !(flags::RECHARGE_EFFECT | flags::SHIELD_CHARGING));
    }
    h.replicate(object, SHIELD_BITS).await;
}

/// `d6151` to `d64b5`: the body's regeneration.
async fn body_regeneration<H: DamageHost>(
    h: &mut H,
    di: &DamageInfo,
    object: u32,
    actor: u32,
    unit: bool,
    changed: &mut u8,
) {
    if !(h.body().health() > 0.0) || h.body().flags() & flags::DEPLETED != 0 {
        return;
    }
    let (ceiling, rate) = if actor != 0 {
        let a = h.actor_record(actor);
        (a.vitality_ceiling(), a.vitality_rate())
    } else {
        (di.vitality_ceiling(), di.vitality_rate())
    };
    if !(ceiling > h.body().vitality() && rate > 0.0) {
        return;
    }
    let stun = h.body().regen_stun();
    if stun != 0 {
        if !h.stun_holds().await {
            h.set_regen_stun(stun.wrapping_sub(1));
            *changed = 1;
        }
    } else {
        let mut step = h.dt() * rate;
        if unit {
            let team = h.body().team();
            step *= h.team_rate(team).await;
        }
        let now = h.body().flags();
        h.set_flags(now | flags::BODY_RECHARGING);
        let v = h.body().vitality() + step;
        h.set_vitality(v);
        if v > ceiling {
            h.set_vitality(ceiling);
            let now = h.body().flags();
            h.set_flags(now & !flags::BODY_RECHARGING);
        } else {
            *changed = 1;
        }
    }
    h.replicate(object, BODY_BITS).await;
}

/// `d64b8`: each section's damage decays while the body lives.
async fn decay<H: DamageHost>(h: &mut H, c: &Constants, info: u32, changed: &mut u8, slot24: &mut u32) {
    if !(h.body().health() > 0.0) || h.body().flags() & flags::DEPLETED != 0 {
        return;
    }
    let n = sx16(h.body().sections_size()) >> 3;
    if n as i32 <= 0 {
        return;
    }
    for index in 0..n as i32 {
        let mut section = h.section(index);
        if section.level() != 0 {
            let timer = section.timer();
            if timer != 0 || h.info_record(info).count() <= index {
                section.set_timer(timer.wrapping_sub(1));
                h.set_section(index, &section);
                *changed = 1;
            } else {
                let sections = h.info_record(info).sections();
                let rate = h.definition(sections, index as u32).rate();
                if rate > 0.0 {
                    let scaled = h.dt() * rate * c.byte_scale;
                    *slot24 = scaled.to_bits();
                    let amount = h.round(scaled);
                    let level = section.level();
                    if i32::from(level) <= amount {
                        section.set_level(0);
                    } else {
                        section.set_level(level.wrapping_sub(amount as u8));
                        *changed = 1;
                    }
                    h.set_section(index, &section);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
