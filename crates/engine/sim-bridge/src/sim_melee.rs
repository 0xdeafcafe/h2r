//! A unit's melee hit with a game's weapon blows (docs/games/h3/weapon-sim.md,
//! "Melee"). Halo 2's hit test `0xcf3d0` (`unit: stack 0`, `kind: stack 1`,
//! two more stack arguments, `ret 0x10`) stays guest code: it casts the held
//! weapon's reach, finds the target, picks the damage effect for the strike's
//! kind (the definition's `player_melee_damage`/`_response`, `+0x190`/`+0x198`,
//! unless a kind-specific block `+0x1bc`..`+0x1ec` names one) and applies it.
//!
//! One hook, at the point after the effect is chosen (`0xcf954`, an
//! instruction entry of the lift; [`points::UNIT_MELEE_TARGET`]): `ebp` holds
//! the damage effect, `[esp+0x1c]` its response, `ecx` the target object
//! (`-1` none), `[esp+0x190]` the unit and `[esp+0x194]` the kind. The hook
//! asks [`sim_objects::melee_hook::decide`] for the unit's held weapon with
//! what is known there:
//!
//! | Fact | Read from |
//! |---|---|
//! | `lunging` | the kind is a lunge's (`0xb0005b2`, `0x140005b3`, the `+0x1ec` block) |
//! | `combo` | the kind picks the `+0x1bc` (1), `+0x1cc` (2) or `+0x1dc` (3) block; the first also answers the plain kinds |
//! | `empty` | the held weapon's magazine 0 holds no rounds |
//! | `struck_in_melee` | the target is a biped in the melee physics mode ([`MODE_MELEE`], likely), or hit this unit within [`WINDOW`] ticks |
//!
//! For a weapon no registered step runs (every Halo 2 weapon, and every
//! weapon in a match whose model does not enable the step) nothing happens
//! and Halo 2's code runs. Otherwise:
//!
//! | Decision | The hook |
//! |---|---|
//! | [`Hook::Blow`] | writes the blow's two datums to `ebp` and `[esp+0x1c]` |
//! | [`Hook::Cancel`] | sets the target to none, so no hit lands |
//! | [`Hook::Clang`] | the same, when the struck unit's own weapon clangs too |
//!
//! A clang is remembered: when the struck unit's own hit test reaches its
//! target within [`WINDOW`] ticks and that target is the first unit, it is
//! cancelled too, so neither blow lands. Halo 2 runs the two hit tests in
//! object order; when neither unit is known to be meleeing at the first
//! test, that first blow lands (docs/games/h3/notes/2026-12-07-h3-weapons-melee.md).
//!
//! The clang effect is queued, not played here: an instruction entry cannot
//! make a guest call. The hook queues it with the point halfway between the
//! two units ([`meeting_point`], [`melee_hook::queue_effect`]) and the next
//! weapon update plays it through Halo 2's effect spawn `0x175fa0`
//! (`WeaponHost::step_effect_at`, `sim_weapon`). The one new instruction
//! entry is [`points::UNIT_MELEE_TARGET`].

use std::sync::{Arc, Mutex};

use guest_layout::Datum;
use guest_layout::memory::GuestMemory;
use guest_layout::points;
use guest_layout::unit::MODE_MELEE;
use hooks::{Builder, Flow};
use sim_objects::melee_hook::{self, Hook, PendingArea, PendingEffect};
use sim_objects::weapon_steps::{self, LungeIn, MeleeIn, WeaponStepHost};
use sim_tags::generated::{Jpt, Weap};
use sim_world::Store;

/// The label of the hook.
pub const LABEL: &str = "unit melee: weapon blows";

/// The object datum array's pointer, whose `+0x44` is the first record and
/// whose records are 12 bytes, the object's address at `+8`.
pub(crate) const OBJECTS: u32 = 0x004e_0300;

/// Unit body: the held weapon's slot (`i8`, -1 none) and the slots' handles.
const UNIT_SLOT: u32 = 0x212;
const UNIT_WEAPONS: u32 = 0x218;
/// Object body: the object type (`u8`, 0 biped, 1 vehicle).
const OBJECT_TYPE: u32 = 0xaa;
/// Object body: the position (three `f32`, `guest_layout::object`).
const OBJECT_POSITION: u32 = 0x64;
/// Object body: the velocity (three `f32`, `guest_layout::object`).
const OBJECT_VELOCITY: u32 = 0x88;
/// Biped body: the physics mode (`u8`).
const BIPED_MODE: u32 = 0x3dc;
/// Weapon body: magazine 0's rounds (`i16`, magazines `0x10` apart).
const WEAPON_MAGAZINE: u32 = 0x22c;

/// The hit test's frame at the target point, from `esp`: the response datum
/// (`dword`), the clang word the no-target test reads (`word`), the unit and
/// the kind (the hit test's first two stack arguments).
const FRAME_RESPONSE: u32 = 0x1c;
const FRAME_TARGET_WORD: u32 = 0x2c;
const FRAME_UNIT: u32 = 0x190;
const FRAME_KIND: u32 = 0x194;

/// Ticks a hit or a clang is remembered: two swings that meet land within
/// this of each other.
pub(crate) const WINDOW: u32 = 3;

/// What the hit test is told about the unit's weapon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Held {
    /// The weapon's object handle and its definition datum.
    pub weapon: u32,
    pub definition: u32,
    /// Magazine 0 holds no rounds.
    pub empty: bool,
}

/// The address of the object `handle` names, or `None` for none or a
/// handle past what the memory holds.
pub(crate) fn object_at(m: &dyn GuestMemory, handle: u32) -> Option<u32> {
    if handle == u32::MAX {
        return None;
    }
    let array = m.u32(OBJECTS).ok()?;
    let records = m.u32(array.wrapping_add(0x44)).ok()?;
    let at = records.wrapping_add((handle & 0xffff).wrapping_mul(12)).wrapping_add(8);
    m.u32(at).ok().filter(|&p| p != 0)
}

/// The unit's held weapon, `None` when it holds none.
pub(crate) fn held(m: &dyn GuestMemory, unit: u32) -> Option<Held> {
    let body = object_at(m, unit)?;
    let slot = m.u8(body.wrapping_add(UNIT_SLOT)).ok()? as i8;
    if slot < 0 {
        return None;
    }
    let weapon = m.u32(body.wrapping_add(UNIT_WEAPONS + 4 * slot as u32)).ok()?;
    let at = object_at(m, weapon)?;
    let definition = m.u32(at).ok()?;
    let empty = m.u16(at.wrapping_add(WEAPON_MAGAZINE)).ok()? as i16 == 0;
    Some(Held { weapon, definition, empty })
}

/// Whether `unit` is a biped in the melee physics mode (a lunge).
fn in_melee_mode(m: &dyn GuestMemory, unit: u32) -> bool {
    let Some(body) = object_at(m, unit) else { return false };
    m.u8(body.wrapping_add(OBJECT_TYPE)).ok() == Some(0) && m.u8(body.wrapping_add(BIPED_MODE)).ok() == Some(MODE_MELEE)
}

/// What the strike's kind says (the table at `0xcf808`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Kind {
    pub lunging: bool,
    /// 1 to 3 for the combo hit the kind picks, 0 for none.
    pub combo: u8,
}

pub(crate) fn kind_of(kind: u32) -> Kind {
    match kind {
        0x0b00_05b2 | 0x1400_05b3 => Kind { lunging: true, combo: 0 },
        0x0c00_0075 => Kind { lunging: false, combo: 2 },
        0x0c00_0077 => Kind { lunging: false, combo: 3 },
        0x0c00_0073 | 0x0500_000a | 0x0e00_0607..=0x0e00_060a => Kind { lunging: false, combo: 1 },
        _ => Kind::default(),
    }
}

/// The step's view of the weapon's tag.
struct View(Arc<Weap>);

impl WeaponStepHost for View {
    fn store(&mut self, _: u16) -> Option<&mut dyn Store> {
        None
    }
    fn weapon(&mut self, _: u32) -> Option<Arc<Weap>> {
        Some(Arc::clone(&self.0))
    }
}

/// The hit's decision for a unit's `held` weapon, `None` when no registered
/// step runs it.
fn ask(m: &dyn GuestMemory, held: &Held, strike: &MeleeIn) -> Option<Hook> {
    let steps = weapon_steps::registered();
    let data = sim_objects::bridge::model_of(sim_objects::bridge::Capability::WeaponFire, held.definition);
    let model = sim_objects::movement::resolve();
    weapon_steps::step_for(&steps, model, data, held.definition)?;
    let weap = crate::tag_store::record_in::<Weap>(m, Datum(held.definition))?;
    Some(melee_hook::decide(
        &steps,
        model,
        data,
        held.weapon,
        held.definition,
        strike,
        &mut View(weap),
    ))
}

/// The dash for a unit's strike that lands (`unit` of `kind` on `target`): the
/// velocity the weapon's step gives the striker toward the target, `None`
/// when the strike has no target or striker, the striker is not a biped, or
/// the step does not dash (Halo 2's lunge runs as it is). `ask` answers the
/// weapon's step ([`ask_lunge`] in the game).
pub(crate) fn dash_at(
    m: &dyn GuestMemory,
    (unit, kind, target): (u32, u32, u32),
    ask: &mut dyn FnMut(&Held, &LungeIn) -> Option<[f32; 3]>,
) -> Option<[f32; 3]> {
    if target == u32::MAX || unit == target {
        return None;
    }
    let (body, foe) = (object_at(m, unit)?, object_at(m, target)?);
    if m.u8(body.wrapping_add(OBJECT_TYPE)).ok()? != 0 {
        return None;
    }
    let read = |at: u32| -> Option<[f32; 3]> {
        let mut v = [0.0f32; 3];
        for (i, c) in v.iter_mut().enumerate() {
            *c = f32::from_bits(m.u32(at.wrapping_add(4 * i as u32)).ok()?);
        }
        Some(v)
    };
    let (mine, theirs) = (read(body.wrapping_add(OBJECT_POSITION))?, read(foe.wrapping_add(OBJECT_POSITION))?);
    let strike = LungeIn {
        lunging: kind_of(kind).lunging,
        offset: [theirs[0] - mine[0], theirs[1] - mine[1], theirs[2] - mine[2]],
        velocity: read(body.wrapping_add(OBJECT_VELOCITY))?,
    };
    ask(&held(m, unit)?, &strike)
}

/// The dash for a unit's `held` weapon, `None` when no registered step runs
/// it or the step does not dash.
fn ask_lunge(m: &dyn GuestMemory, held: &Held, strike: &LungeIn) -> Option<[f32; 3]> {
    let steps = weapon_steps::registered();
    let data = sim_objects::bridge::model_of(sim_objects::bridge::Capability::WeaponFire, held.definition);
    let model = sim_objects::movement::resolve();
    weapon_steps::step_for(&steps, model, data, held.definition)?;
    let weap = crate::tag_store::record_in::<Weap>(m, Datum(held.definition))?;
    melee_hook::lunge(&steps, model, data, held.weapon, held.definition, strike, &mut View(weap))
}

/// One remembered hit or clang: `from` struck `to` at `tick`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub from: u32,
    pub to: u32,
    pub tick: u32,
    pub clang: bool,
}

/// The hits and clangs of the last [`WINDOW`] ticks.
#[derive(Default)]
pub(crate) struct Ledger(Vec<Entry>);

impl Ledger {
    fn forget(&mut self, now: u32) {
        self.0.retain(|e| now.wrapping_sub(e.tick) <= WINDOW);
        let excess = self.0.len().saturating_sub(32);
        self.0.drain(..excess);
    }

    pub(crate) fn push(&mut self, now: u32, from: u32, to: u32, clang: bool) {
        self.forget(now);
        self.0.push(Entry { from, to, tick: now, clang });
    }

    /// Whether `from` struck `to` lately.
    pub(crate) fn struck(&mut self, now: u32, from: u32, to: u32) -> bool {
        self.forget(now);
        self.0.iter().any(|e| e.from == from && e.to == to)
    }

    /// Takes the clang `from` left against `to`, if one is remembered.
    pub(crate) fn take_clang(&mut self, now: u32, from: u32, to: u32) -> bool {
        self.forget(now);
        match self.0.iter().position(|e| e.clang && e.from == from && e.to == to) {
            Some(i) => {
                self.0.remove(i);
                true
            }
            None => false,
        }
    }
}

static LEDGER: Mutex<Option<Ledger>> = Mutex::new(None);

fn ledger() -> std::sync::MutexGuard<'static, Option<Ledger>> {
    LEDGER.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the hook does at the target point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edit {
    /// Halo 2's hit runs unchanged.
    None,
    /// The hit lands this blow's datums.
    Blow { damage: u32, response: u32 },
    /// No hit lands. `effect` is the clang effect to play, if one.
    Cancel { effect: Option<u32> },
}

/// The decision at the target point for `unit`'s strike of `kind` on
/// `target`, whose chosen damage effect is `current` (damage, response).
/// `ask` answers a weapon's hook ([`ask`] in the game).
pub(crate) fn at_target(
    m: &dyn GuestMemory,
    ledger: &mut Ledger,
    now: u32,
    (unit, kind, target): (u32, u32, u32),
    current: (u32, u32),
    ask: &mut dyn FnMut(&Held, &MeleeIn) -> Option<Hook>,
) -> Edit {
    if target == u32::MAX || object_at(m, target).is_none() {
        return Edit::None;
    }
    let Some(mine) = held(m, unit) else { return Edit::None };
    let theirs = held(m, target);
    // The other half of a clang already played: nothing lands from this one.
    if ledger.take_clang(now, target, unit) {
        return Edit::Cancel { effect: None };
    }
    let kind = kind_of(kind);
    let mut strike = MeleeIn { lunging: kind.lunging, empty: mine.empty, struck_in_melee: false, combo: kind.combo };
    // The struck unit is meleeing when it is in the melee mode or has just
    // struck this unit, and its weapon is one a step runs.
    let meleeing = in_melee_mode(m, target) || ledger.struck(now, target, unit);
    if meleeing && theirs.as_ref().is_some_and(|t| ask(t, &MeleeIn::default()).is_some()) {
        strike.struck_in_melee = true;
    }
    let mut hook = match ask(&mine, &strike) {
        Some(h) => h,
        None => return Edit::None,
    };
    if let Hook::Clang { effect } = hook {
        // Two weapons clang only when both name a clang blow.
        let other = theirs.and_then(|t| ask(&t, &MeleeIn { struck_in_melee: true, empty: t.empty, ..MeleeIn::default() }));
        if matches!(other, Some(Hook::Clang { .. })) {
            ledger.push(now, unit, target, true);
            return Edit::Cancel { effect };
        }
        strike.struck_in_melee = false;
        hook = match ask(&mine, &strike) {
            Some(h) => h,
            None => return Edit::None,
        };
    }
    match hook {
        Hook::Halo2 => Edit::None,
        Hook::Cancel | Hook::Clang { .. } => Edit::Cancel { effect: None },
        Hook::Blow(blow) => {
            ledger.push(now, unit, target, false);
            match melee_hook::swap(current, blow) {
                Some((damage, response)) => Edit::Blow { damage, response },
                None => Edit::None,
            }
        }
    }
}

/// Where two blows meet: halfway between the two units' positions (the hit
/// test's own contact point is not read here), the direction from `unit` to
/// `target` as the effect's forward (up when they share a position). `None`
/// when either object is not in the table.
pub(crate) fn meeting_point(m: &dyn GuestMemory, unit: u32, target: u32, effect: u32) -> Option<PendingEffect> {
    let position = |handle: u32| -> Option<[f32; 3]> {
        let body = object_at(m, handle)?;
        let mut v = [0.0f32; 3];
        for (i, c) in v.iter_mut().enumerate() {
            *c = f32::from_bits(m.u32(body.wrapping_add(OBJECT_POSITION + 4 * i as u32)).ok()?);
        }
        Some(v)
    };
    let (a, b) = (position(unit)?, position(target)?);
    let between = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let length = (between[0] * between[0] + between[1] * between[1] + between[2] * between[2]).sqrt();
    let forward = if length > 1e-6 { between.map(|c| c / length) } else { [0.0, 0.0, 1.0] };
    Some(PendingEffect { effect, position: [0, 1, 2].map(|i| (a[i] + b[i]) * 0.5), forward })
}

/// The unit's damage owner words, as a projectile keeps its shooter's: the
/// object body's `+0xc4`, `+0xc8` and `+0xc2` (the words the burst's
/// damage record copies from its projectile, `projectile_detonate`). A unit
/// that names no owner there owns its own blow.
const OBJECT_OWNER: [u32; 3] = [0xc4, 0xc8, 0xc2];

/// The area blow for a strike of `unit` on `target` whose damage effect has
/// the area radius `radius` (the effect's `jpt!` radius upper bound): the
/// effect lands as an area damage at the target, the direction from the unit
/// to it, on everything in the radius but the target. `None` for no radius
/// (an ordinary blow) or an object not in the table.
pub(crate) fn strike_area(m: &dyn GuestMemory, unit: u32, target: u32, damage: u32, radius: f32) -> Option<PendingArea> {
    if !(radius > 0.0) {
        return None;
    }
    let at = meeting_point(m, unit, target, damage)?;
    let body = object_at(m, unit)?;
    let mut owner = [
        m.u32(body.wrapping_add(OBJECT_OWNER[0])).ok()?,
        m.u32(body.wrapping_add(OBJECT_OWNER[1])).ok()?,
        u32::from(m.u16(body.wrapping_add(OBJECT_OWNER[2])).ok()?),
    ];
    if owner[0] == u32::MAX && owner[1] == u32::MAX {
        owner[1] = unit;
    }
    // The strike point is the target's own position, not the midpoint.
    let tb = object_at(m, target)?;
    let mut position = [0.0f32; 3];
    for (i, c) in position.iter_mut().enumerate() {
        *c = f32::from_bits(m.u32(tb.wrapping_add(OBJECT_POSITION + 4 * i as u32)).ok()?);
    }
    Some(PendingArea { damage, owner, except: target, position, direction: at.forward })
}

/// The damage effect's area radius: the upper bound of the `jpt!`'s radius
/// range (Halo 3's hammer data is a melee `jpt!` with a radius; a Halo 2
/// melee effect has none), `0` when the tag does not decode.
fn radius_of(m: &dyn GuestMemory, damage: u32) -> f32 {
    crate::tag_store::record_in::<Jpt>(m, Datum(damage)).map_or(0.0, |j| j.radius[1])
}

/// The game's tick: the game time record's word at `+8`.
fn now(m: &dyn GuestMemory) -> Option<u32> {
    let time = m.u32(points::GAME_TIME.base).ok()?;
    m.u32(time.wrapping_add(8)).ok()
}

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[],
    calls: &[],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw().before(&points::UNIT_MELEE_TARGET, LABEL, |c| {
        let rt = Arc::clone(c.ctx.runtime());
        let mut mem = rt.memory();
        let esp = c.cpu.esp;
        let (Some(unit), Some(kind), Some(response)) = (
            mem.u32(esp.wrapping_add(FRAME_UNIT)).ok(),
            mem.u32(esp.wrapping_add(FRAME_KIND)).ok(),
            mem.u32(esp.wrapping_add(FRAME_RESPONSE)).ok(),
        ) else {
            return Ok(Flow::Continue);
        };
        let now = now(&*mem).unwrap_or(0);
        let target = c.cpu.ecx;
        let ebp = c.cpu.ebp;
        let edit = {
            let mut guard = ledger();
            let led = guard.get_or_insert_with(Ledger::default);
            let m: &dyn GuestMemory = &*mem;
            at_target(m, led, now, (unit, kind, c.cpu.ecx), (c.cpu.ebp, response), &mut |h, s| ask(m, h, s))
        };
        // A blow a step runs, whose damage effect has a radius (the gravity
        // hammer's), also lands as an area damage at the target on the next
        // weapon update (`WeaponHost::step_area_damage`).
        let landed = match edit {
            Edit::Blow { damage, .. } => Some(damage),
            Edit::None => Some(ebp),
            Edit::Cancel { .. } => None,
        };
        if let (Some(damage), Some(mine)) = (landed, held(&*mem, unit)) {
            if target != u32::MAX && damage != u32::MAX && ask(&*mem, &mine, &MeleeIn::default()).is_some() {
                if let Some(area) = strike_area(&*mem, unit, target, damage, radius_of(&*mem, damage)) {
                    melee_hook::queue_area(area);
                }
            }
        }
        // A strike that lands on a rider whose seat is melee instant killable
        // (Halo 3's flag, `sim_objects::seat_ext`) kills it: the rider's
        // damage body takes a pending kill, which its next damage update
        // depletes.
        if target != u32::MAX && target != unit && !matches!(edit, Edit::Cancel { .. }) {
            let m: &mut dyn GuestMemory = &mut *mem;
            // The lookup reads the same memory the kill writes: a copy of
            // the seat flags first, then the write.
            let flags = crate::sim_seat::rider_flags(&*m, target, &crate::sim_seat::tag_seat_flags(&*m));
            if flags.is_some_and(sim_objects::seat_ext::melee_kills) {
                crate::sim_seat::kill_on_melee(m, target, &|_, _| flags);
            }
        }
        // A strike that lands dashes its striker at the target when the
        // weapon's step has a dash (Halo 3's lunge): the striker's velocity
        // is set, which the biped step reads next tick.
        if !matches!(edit, Edit::Cancel { .. }) {
            let dash = {
                let m: &dyn GuestMemory = &*mem;
                dash_at(m, (unit, kind, target), &mut |h, s| ask_lunge(m, h, s)).zip(object_at(m, unit))
            };
            if let Some((v, body)) = dash {
                for (i, c) in v.iter().enumerate() {
                    let _ = mem.write(body.wrapping_add(OBJECT_VELOCITY + 4 * i as u32), c.to_bits().to_le_bytes());
                }
            }
        }
        match edit {
            Edit::None => {}
            Edit::Blow { damage, response } => {
                c.cpu.ebp = damage;
                let _ = mem.write(esp.wrapping_add(FRAME_RESPONSE), response.to_le_bytes());
            }
            Edit::Cancel { effect } => {
                // No target: the test at `0xcf954` finds `ecx` and the word
                // at `[esp+0x2c]` both `-1` and skips the damage.
                c.cpu.ecx = u32::MAX;
                let _ = mem.write(esp.wrapping_add(FRAME_TARGET_WORD), 0xffffu16.to_le_bytes());
                // The clang effect plays at the next weapon update, where a
                // guest call can be made (`WeaponHost::step_effect_at`).
                if let Some(effect) = effect {
                    if let Some(at) = meeting_point(&*mem, unit, target, effect) {
                        melee_hook::queue_effect(at);
                    }
                }
            }
        }
        Ok(Flow::Continue)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;
    use sim_objects::weapon_steps::Blow;

    const BASE: u32 = 0x0040_0000;
    const ARRAY: u32 = BASE + 0x1000;
    const RECORDS: u32 = BASE + 0x2000;
    const UNIT: u32 = BASE + 0x4000;
    const WEAPON: u32 = BASE + 0x5000;
    const FOE: u32 = BASE + 0x6000;
    const FOE_WEAPON: u32 = BASE + 0x7000;

    /// Handles: unit 1 holds weapon 2 (definition 5); unit 3 holds weapon 4
    /// (definition 6).
    const A: u32 = 1;
    const B: u32 = 3;

    fn put(m: &mut FlatMemory, at: u32, v: u32) {
        m.write(at, &v.to_le_bytes()).unwrap();
    }

    fn world(slot: i8, rounds: i16) -> FlatMemory {
        let mut m = FlatMemory::new(BASE, (OBJECTS - BASE + 0x10) as usize);
        put(&mut m, OBJECTS, ARRAY);
        put(&mut m, ARRAY + 0x44, RECORDS);
        put(&mut m, RECORDS + 12 + 8, UNIT);
        put(&mut m, RECORDS + 24 + 8, WEAPON);
        put(&mut m, RECORDS + 36 + 8, FOE);
        put(&mut m, RECORDS + 48 + 8, FOE_WEAPON);
        m.write(UNIT + UNIT_SLOT, &[slot as u8]).unwrap();
        put(&mut m, UNIT + UNIT_WEAPONS, 0xe1e1_0002);
        put(&mut m, WEAPON, 5);
        m.write(WEAPON + WEAPON_MAGAZINE, &rounds.to_le_bytes()).unwrap();
        // The foe: a biped, weapon 4 in slot 0.
        m.write(FOE + UNIT_SLOT, &[0]).unwrap();
        put(&mut m, FOE + UNIT_WEAPONS, 0xe1e1_0004);
        put(&mut m, FOE_WEAPON, 6);
        m.write(FOE + OBJECT_TYPE, &[0]).unwrap();
        m
    }

    #[test]
    fn the_held_weapon_is_found_through_the_slot() {
        let m = world(0, 3);
        let h = held(&m, A).unwrap();
        assert_eq!((h.weapon, h.definition, h.empty), (0xe1e1_0002, 5, false));
    }

    #[test]
    fn two_blows_meet_halfway_with_the_direction_between_the_units() {
        let mut m = world(0, 3);
        for (body, p) in [(UNIT, [0.0f32, 0.0, 1.0]), (FOE, [4.0, 0.0, 1.0])] {
            for (i, c) in p.iter().enumerate() {
                put(&mut m, body + OBJECT_POSITION + 4 * i as u32, c.to_bits());
            }
        }
        let at = meeting_point(&m, A, B, 0x33).unwrap();
        assert_eq!((at.effect, at.position, at.forward), (0x33, [2.0, 0.0, 1.0], [1.0, 0.0, 0.0]));
        // Units on the same spot: up.
        for (i, c) in [0.0f32, 0.0, 1.0].iter().enumerate() {
            put(&mut m, FOE + OBJECT_POSITION + 4 * i as u32, c.to_bits());
        }
        assert_eq!(meeting_point(&m, A, B, 0x33).unwrap().forward, [0.0, 0.0, 1.0]);
        assert_eq!(meeting_point(&m, A, u32::MAX, 0x33), None);
    }

    #[test]
    fn an_area_blow_lands_at_the_target_except_the_target() {
        let mut m = world(0, 3);
        for (body, p) in [(UNIT, [0.0f32, 0.0, 1.0]), (FOE, [4.0, 0.0, 1.0])] {
            for (i, c) in p.iter().enumerate() {
                put(&mut m, body + OBJECT_POSITION + 4 * i as u32, c.to_bits());
            }
        }
        put(&mut m, UNIT + OBJECT_OWNER[0], 0x11);
        put(&mut m, UNIT + OBJECT_OWNER[1], 0x22);
        let a = strike_area(&m, A, B, 0x77, 3.0).unwrap();
        assert_eq!(
            (a.damage, a.owner, a.except, a.position, a.direction),
            (0x77, [0x11, 0x22, 0], B, [4.0, 0.0, 1.0], [1.0, 0.0, 0.0])
        );
        // No radius, no area; an unknown target, none.
        assert_eq!(strike_area(&m, A, B, 0x77, 0.0), None);
        assert_eq!(strike_area(&m, A, u32::MAX, 0x77, 3.0), None);
    }

    #[test]
    fn a_unit_with_no_owner_owns_its_area_blow() {
        let mut m = world(0, 3);
        put(&mut m, UNIT + OBJECT_OWNER[0], u32::MAX);
        put(&mut m, UNIT + OBJECT_OWNER[1], u32::MAX);
        assert_eq!(strike_area(&m, A, B, 1, 1.0).unwrap().owner, [u32::MAX, A, 0]);
    }

    #[test]
    fn a_magazine_with_no_rounds_is_empty() {
        assert!(held(&world(0, 0), A).unwrap().empty);
    }

    #[test]
    fn a_unit_with_no_held_weapon_asks_nothing() {
        assert_eq!(held(&world(-1, 3), A), None);
        assert_eq!(held(&world(0, 3), u32::MAX), None);
    }

    #[test]
    fn a_landed_strike_asks_the_step_for_a_dash_with_the_offset_and_the_kind() {
        let mut m = world(0, 3);
        for (body, p) in [(UNIT, [0.0f32, 0.0, 1.0]), (FOE, [4.0, 1.0, 1.0])] {
            for (i, c) in p.iter().enumerate() {
                put(&mut m, body + OBJECT_POSITION + 4 * i as u32, c.to_bits());
            }
        }
        m.write(UNIT + OBJECT_TYPE, &[0]).unwrap();
        let mut seen = None;
        let v = dash_at(&m, (A, 0x0b00_05b2, B), &mut |h, s| {
            seen = Some((h.weapon, *s));
            Some([9.0, 0.0, 0.0])
        });
        assert_eq!(v, Some([9.0, 0.0, 0.0]));
        let (weapon, s) = seen.unwrap();
        assert_eq!(weapon, 0xe1e1_0002);
        assert!(s.lunging);
        assert_eq!(s.offset, [4.0, 1.0, 0.0]);
        // No target, itself, a vehicle striker or a step with no dash: none.
        assert_eq!(dash_at(&m, (A, 0, u32::MAX), &mut |_, _| Some([1.0; 3])), None);
        assert_eq!(dash_at(&m, (A, 0, A), &mut |_, _| Some([1.0; 3])), None);
        assert_eq!(dash_at(&m, (A, 0, B), &mut |_, _| None), None);
        m.write(UNIT + OBJECT_TYPE, &[1]).unwrap();
        assert_eq!(dash_at(&m, (A, 0, B), &mut |_, _| Some([1.0; 3])), None);
    }

    #[test]
    fn the_kind_says_lunge_and_combo_hit() {
        assert_eq!(kind_of(0x0b00_05b2), Kind { lunging: true, combo: 0 });
        assert_eq!(kind_of(0x1400_05b3), Kind { lunging: true, combo: 0 });
        assert_eq!(kind_of(0x0c00_0073).combo, 1);
        assert_eq!(kind_of(0x0e00_0608).combo, 1);
        assert_eq!(kind_of(0x0c00_0075).combo, 2);
        assert_eq!(kind_of(0x0c00_0077).combo, 3);
        assert_eq!(kind_of(0x1234_5678), Kind::default());
    }

    #[test]
    fn only_a_biped_in_the_melee_mode_is_meleeing() {
        let mut m = world(0, 3);
        assert!(!in_melee_mode(&m, B));
        m.write(FOE + BIPED_MODE, &[MODE_MELEE]).unwrap();
        assert!(in_melee_mode(&m, B));
        m.write(FOE + OBJECT_TYPE, &[1]).unwrap();
        assert!(!in_melee_mode(&m, B), "a vehicle's word is not a mode");
    }

    #[test]
    fn the_ledger_remembers_a_window_and_a_clang_once() {
        let mut l = Ledger::default();
        l.push(10, A, B, false);
        assert!(l.struck(10 + WINDOW, A, B));
        assert!(!l.struck(10 + WINDOW + 1, A, B), "forgotten");
        assert!(!l.struck(10 + WINDOW + 1, B, A));
        l.push(20, A, B, true);
        assert!(!l.take_clang(20, B, A), "the other way round is another clang");
        assert!(l.take_clang(21, A, B));
        assert!(!l.take_clang(21, A, B), "taken once");
    }

    const PLAYER: Blow = Blow { damage: 1, response: 2 };
    const KIND_PLAIN: u32 = 0x1234_5678;

    /// A fake step: weapons 5 and 6 are claimed; each strike lands `PLAYER`
    /// unless struck in melee, when `clangs` says what happens.
    fn answer(clangs: [bool; 2]) -> impl FnMut(&Held, &MeleeIn) -> Option<Hook> {
        move |h, s| {
            let side = match h.definition {
                5 => 0,
                6 => 1,
                _ => return None,
            };
            Some(if s.struck_in_melee && clangs[side] { Hook::Clang { effect: Some(9) } } else { Hook::Blow(PLAYER) })
        }
    }

    #[test]
    fn a_blow_replaces_the_chosen_effect_only_when_it_differs() {
        let m = world(0, 3);
        let mut l = Ledger::default();
        let mut ask = answer([true, true]);
        let hit = |l: &mut Ledger, cur, ask: &mut dyn FnMut(&Held, &MeleeIn) -> Option<Hook>| {
            at_target(&m, l, 10, (A, KIND_PLAIN, B), cur, ask)
        };
        assert_eq!(hit(&mut l, (7, 8), &mut ask), Edit::Blow { damage: 1, response: 2 });
        assert_eq!(hit(&mut l, (1, 2), &mut ask), Edit::None);
    }

    #[test]
    fn no_target_or_an_unclaimed_weapon_leaves_halo_2s_hit() {
        let m = world(0, 3);
        let mut l = Ledger::default();
        let mut ask = answer([true, true]);
        assert_eq!(at_target(&m, &mut l, 10, (A, KIND_PLAIN, u32::MAX), (7, 8), &mut ask), Edit::None);
        let mut none = |_: &Held, _: &MeleeIn| None;
        assert_eq!(at_target(&m, &mut l, 10, (A, KIND_PLAIN, B), (7, 8), &mut none), Edit::None);
        let m = world(-1, 3);
        assert_eq!(at_target(&m, &mut l, 10, (A, KIND_PLAIN, B), (7, 8), &mut ask), Edit::None);
    }

    #[test]
    fn two_meleeing_clang_weapons_cancel_both_blows() {
        let mut m = world(0, 3);
        m.write(FOE + BIPED_MODE, &[MODE_MELEE]).unwrap();
        let mut l = Ledger::default();
        let mut ask = answer([true, true]);
        assert_eq!(at_target(&m, &mut l, 10, (A, KIND_PLAIN, B), (7, 8), &mut ask), Edit::Cancel { effect: Some(9) });
        // The other unit's own hit test, a tick later, meets the clang.
        assert_eq!(at_target(&m, &mut l, 11, (B, KIND_PLAIN, A), (7, 8), &mut ask), Edit::Cancel { effect: None });
        // Remembered once.
        assert_eq!(at_target(&m, &mut l, 11, (B, KIND_PLAIN, A), (7, 8), &mut ask), Edit::Blow { damage: 1, response: 2 });
    }

    #[test]
    fn a_struck_unit_that_has_no_clang_blow_trades_normally() {
        let mut m = world(0, 3);
        m.write(FOE + BIPED_MODE, &[MODE_MELEE]).unwrap();
        let mut l = Ledger::default();
        let mut ask = answer([true, false]);
        assert_eq!(at_target(&m, &mut l, 10, (A, KIND_PLAIN, B), (7, 8), &mut ask), Edit::Blow { damage: 1, response: 2 });
    }

    #[test]
    fn a_unit_that_just_struck_makes_the_reply_a_clang() {
        let m = world(0, 3);
        let mut l = Ledger::default();
        let mut ask = answer([true, true]);
        // B struck A a tick ago (a landed blow, not a clang).
        l.push(9, B, A, false);
        assert_eq!(at_target(&m, &mut l, 10, (A, KIND_PLAIN, B), (7, 8), &mut ask), Edit::Cancel { effect: Some(9) });
    }

    #[test]
    fn a_target_not_meleeing_takes_the_blow() {
        let m = world(0, 3);
        let mut l = Ledger::default();
        let mut ask = answer([true, true]);
        assert_eq!(at_target(&m, &mut l, 10, (A, KIND_PLAIN, B), (7, 8), &mut ask), Edit::Blow { damage: 1, response: 2 });
    }
}
