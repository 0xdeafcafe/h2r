//! A unit's grenades as typed Rust over typed guest callouts
//! (docs/games/h3/weapon-sim.md, "Grenade slots"): the throw's start `e7730`
//! and the pickup `ccba0`, the two places the guest indexes the unit's
//! count bytes by the grenade slot. Halo 3 has four slots and the body only
//! two count bytes (`+0x23e`, `+0x23f`; `+0x240` is a weapon index), so a
//! match whose globals a registered [`sim_objects::grenade_steps::GrenadeStep`]
//! claims runs both through the step, and every other match runs Halo 2's own
//! logic, ported here from the guest.
//!
//! Halo 2 makes the grenade object when the throw starts (it rides the hand
//! marker) and takes the count then; `e7900`, the release, detaches it and
//! sets it flying ([`release`], where a registered
//! [`sim_objects::grenade_steps::LaunchStep`] places and launches it). The
//! step takes the count at its own release, so
//! [`sim_objects::grenade_steps::begin`] runs its start and release together
//! here, and the projectile it names is the one made (slots 2 and 3 have no
//! row in Halo 2's two-row grenade block).
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `a7a30` | `eax` unit, stack: `0x400000` | none |
//! | `a8950` | `ecx` unit, `edx` the item's definition | none |
//! | `badc0` | `eax` unit, stack: 3 | `eax` a body |
//! | `14de90` | `eax` unit | `eax` the player |
//! | `f8110` | `eax` the item | none |
//! | `1e9070` | `eax` a datum | none |
//! | `b8540` | stack: object | none |
//! | `b8d30` | `ecx` 0, `ebx` the block, stack: unit, `0x9000100`, 1 | `ax`; the block's `+0x60` is the marker's position |
//! | `b7930` | `esi` the placement block, stack: projectile, unit, owner | none |
//! | `11d000` | `eax` out, `ecx` vector | `eax` |
//! | `30bf0` | `eax` the vector | none |
//! | `b7b40` | stack: the placement block | `eax` the object |
//! | `b93b0` | stack: unit, object, the marker's node | none |
//!
//! The spawn loadout `cce00` (the starting profile) is ported whole: its
//! weapons, shield and counts are Halo 2's; for a match a step serves, the
//! profile's two counts go through the step's `loadout` instead of the body's
//! two bytes (a fresh unit resets slots 2 and 3 and the throw in flight, so a
//! reused datum inherits nothing). The death drop is [`destroyed`], which
//! `e6460` (the unit's destruction, `sim_damage_appliers`) calls: the step's
//! `drops` names the items, each is made at the unit's position, and the
//! step's `forget` follows. Halo 2 has no such drop; it runs nothing there.
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `ccff0` | stack: unit | none |
//! | `ccd60` | `ebx` the profile's weapon row; stack: unit, mode | `eax` the weapon, all ones for none |
//! | `cd0c0` | stack: unit, weapon, 1 | `al` taken |
//!
//! Open: a unit deleted by a path that does not reach `e6460` (the corpse's
//! own delete, `b8540` called directly) neither drops nor forgets; a pickup
//! refused by a full slot skips `1e9070` where Halo 2 calls it first. The
//! profile's counts add to the body's, and a step's `loadout` sets a slot, so a
//! top-up (not a fresh unit) calls it once per slot with the sum.

use std::sync::Arc;

use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::memory::MemFault;
use guest_layout::points;
use hooks::Builder;
use sim_objects::grenade_steps::{self, Begin, GrenadeStepHost, GrenadeSteps, Held, Loadout, Slots, ThrowCtx};
use sim_objects::movement::MovementModel;

use crate::callouts::{Scratch, call};

mod release;
#[cfg(test)]
mod tests;

/// The label of the entries.
pub const LABEL: &str = "unit grenades: typed";

const FLAG_MARK: u32 = 0x000a_7a30;
const PICKUP_NOTICE: u32 = 0x000a_8950;
const UNIT_OF: u32 = 0x000b_adc0;
const PLAYER_OF: u32 = 0x0014_de90;
const PLAYER_FLASH: u32 = 0x000f_8110;
const PICKUP_SEAT: u32 = 0x001e_9070;
const OBJECT_DELETE: u32 = points::OBJECT_DELETE.base;
const MARKER_GET: u32 = 0x000b_8d30;
const PLACEMENT_NEW: u32 = 0x000b_7930;
const PERPENDICULAR: u32 = 0x0011_d000;
const NORMALISE: u32 = 0x0003_0bf0;
const OBJECT_MAKE: u32 = 0x000b_7b40;
const ATTACH: u32 = 0x000b_93b0;
const CLEAR_WEAPONS: u32 = 0x000c_cff0;
const PROFILE_WEAPON: u32 = 0x000c_cd60;
const ADD_WEAPON: u32 = 0x000c_d0c0;

/// Every guest function the entries call: the lift keeps them although the
/// replaced bodies were their callers (docs/recompiler/emit/lift-pruning.md).
pub const GUEST_CALLS: &[u32] = &[
    FLAG_MARK,
    PICKUP_NOTICE,
    UNIT_OF,
    PLAYER_OF,
    PLAYER_FLASH,
    PICKUP_SEAT,
    OBJECT_DELETE,
    MARKER_GET,
    PLACEMENT_NEW,
    PERPENDICULAR,
    NORMALISE,
    OBJECT_MAKE,
    ATTACH,
    CLEAR_WEAPONS,
    PROFILE_WEAPON,
    ADD_WEAPON,
];

/// The tag table's base, the players' datum array and the match's globals.
const TAG_TABLE: u32 = 0x004e_3b44;
const PLAYER_ARRAY: u32 = 0x004e_8c24;
const GLOBALS: u32 = points::GLOBALS_TAG.base;
/// A pointer to the game's engine record; its byte `+0xc` is 4 when no
/// pickup may happen (`ccc33`).
const ENGINE_MODE: u32 = 0x004e_6948;

/// The starting profile's block: the globals' pointer, the block's address
/// field and the row's fields (shield values, two weapon rows, two counts).
const PROFILE_GLOBALS: u32 = 0x004e_0350;
const PROFILE_BLOCK: u32 = 0xfc;
const PROFILE_ROW: u32 = 0x44;
const PROFILE_SHIELD_A: u32 = 0x20;
const PROFILE_SHIELD_B: u32 = 0x24;
const PROFILE_WEAPONS: u32 = 0x28;
const PROFILE_WEAPON_ROW: u32 = 0xc;
const PROFILE_WEAPON_DEF: u32 = 4;
const PROFILE_COUNTS: u32 = 0x40;
/// The body's two floats a profile resets to one and then reduces, and the
/// float `1.0` the reset reads.
const BODY_VALUE_A: u32 = 0xec;
const BODY_VALUE_B: u32 = 0xf0;
const FLOAT_ONE: u32 = 0x0045_dbc0;
/// The object body's position.
const BODY_POSITION: u32 = 0x64;

/// The unit body's fields.
const PARENT_KIND: u32 = 0x12c;
const OWNER_WORD: u32 = 0x138;
const OWNER_DWORD: u32 = 0x13c;
const AIM: u32 = 0x168;
const WEAPON_MODE: u32 = 0x166;
const SELECTED: u32 = 0x23c;
const WANTED: u32 = 0x23d;
const COUNTS: u32 = 0x23e;
const STATE_OFFSET: u32 = 0x346;
/// The throw state record: byte `+0xc` (2 made, 3 refused), `+0xd` (the
/// byte that stops a count falling), the object `+0x10` and the key `+0x14`.
const STATE_PHASE: u32 = 0xc;
const STATE_BLOCKS_COUNT: u32 = 0xd;
const STATE_OBJECT: u32 = 0x10;
const STATE_KEY: u32 = 0x14;
/// The net word of the counts: the change mark `a7a30` takes.
const COUNTS_DIRTY: u32 = 0x40_0000;
/// The hand marker of the grenade (`b8d30`'s name).
const HAND_MARKER: u32 = 0x0900_0100;
/// The globals' grenade block (`+0x100` count, `+0x104` address), its row
/// size, and the row's projectile.
const MATG_ROWS: u32 = 0x100;
const ROW: u32 = 0x2c;
const ROW_PROJECTILE: u32 = 0x28;
/// The equipment definition's grenade type word.
const EQUIPMENT_SLOT: u32 = 0x12e;
/// Halo 2's slots; a unit's body holds no more counts.
const BODY_SLOTS: i8 = 2;

/// The frame the callees' blocks live in: the owner (12 bytes), the
/// placement block (`0xc4`) and the marker's block (`0x70`).
const FRAME: u32 = 0x170;
const OWNER_AT: u32 = 0x00;
const BLOCK_AT: u32 = 0x10;
const MARKER_AT: u32 = 0xe0;
/// The placement block's fields: flags, position, vector, perpendicular.
const BLOCK_FLAGS: u32 = 0x18;
const BLOCK_POSITION: u32 = 0x1c;
const BLOCK_VECTOR: u32 = 0x28;
const BLOCK_PERPENDICULAR: u32 = 0x34;
const BLOCK_MAKE_HELD: u32 = 4;
/// The marker block's position (its first dword is the node).
const MARKER_POSITION: u32 = 0x60;

/// Guest memory, read and written through the entry's `Cx`.
struct Mem(Cx);

impl Mem {
    fn new(cx: &Cx) -> Self {
        Mem(cx.clone())
    }

    fn read<T>(
        &self,
        what: &str,
        addr: u32,
        f: impl FnOnce(&dyn guest_layout::memory::GuestMemory) -> Result<T, MemFault>,
    ) -> T {
        self.0.read(f).unwrap_or_else(|e| panic!("unit grenades: read {what} {addr:#x}: {e:?}"))
    }
    fn u8(&self, a: u32) -> u8 {
        self.read("byte", a, |m| m.u8(a))
    }
    fn u16(&self, a: u32) -> u16 {
        self.read("word", a, |m| m.u16(a))
    }
    fn u32(&self, a: u32) -> u32 {
        self.read("dword", a, |m| m.u32(a))
    }
    fn set(&self, a: u32, bytes: &[u8]) {
        self.0.write(|m| m.write(a, bytes)).unwrap_or_else(|e| panic!("unit grenades: write {a:#x}: {e:?}"));
    }
    fn set_u8(&self, a: u32, v: u8) {
        self.set(a, &[v]);
    }
    fn set_u16(&self, a: u32, v: u16) {
        self.set(a, &v.to_le_bytes());
    }
    fn set_u32(&self, a: u32, v: u32) {
        self.set(a, &v.to_le_bytes());
    }

    /// An object's body (`[[[objects] + 0x44] + (datum & ffff) * 12 + 8]`).
    fn body(&self, object: u32) -> u32 {
        self.read("object body", object, |m| {
            let array = m.u32(points::OBJECTS.base)?;
            let data = m.u32(array.wrapping_add(DATA))?;
            m.u32(data.wrapping_add((object & 0xffff) * 12 + 8))
        })
    }

    /// A tag's data (`[tags + (datum & ffff) * 16 + 8]`).
    fn tag(&self, datum: u32) -> u32 {
        self.read("tag", datum, |m| {
            let entries = m.u32(TAG_TABLE)?;
            m.u32(entries.wrapping_add((datum & 0xffff) << 4).wrapping_add(8))
        })
    }

    /// The unit's held state: the selected and wanted slots, the body's counts.
    fn held(&self, body: u32) -> Held {
        Held {
            selected: self.u8(body + SELECTED) as i8,
            wanted: self.u8(body + WANTED) as i8,
            low: [self.u8(body + COUNTS) as i8, self.u8(body + COUNTS + 1) as i8],
        }
    }

    /// The body's four bytes after a step.
    fn put_held(&self, body: u32, s: &Slots) {
        self.set_u8(body + SELECTED, s.selected as u8);
        self.set_u8(body + WANTED, s.wanted as u8);
        self.set_u8(body + COUNTS, s.counts[0] as u8);
        self.set_u8(body + COUNTS + 1, s.counts[1] as u8);
    }
}

/// What a registered step needs of the process: its store and the globals'
/// grenade table. The stores are held only while the host lives, so a
/// callout made after it (a nested entry) finds them again.
struct StepHost {
    cx: Cx,
    stores: Option<sim_objects::steps::HeldStores>,
    grenades: Option<Option<Arc<sim_tags::grenade::Grenades>>>,
}

impl StepHost {
    fn new(cx: &Cx) -> Self {
        StepHost { cx: cx.clone(), stores: None, grenades: None }
    }
}

impl Drop for StepHost {
    fn drop(&mut self) {
        if let Some(stores) = self.stores.take() {
            sim_objects::steps::put_stores(stores);
        }
    }
}

impl GrenadeStepHost for StepHost {
    fn store(&mut self, kind: u16) -> Option<&mut dyn sim_world::Store> {
        self.stores.get_or_insert_with(sim_objects::steps::take_stores).get(kind)
    }

    fn grenades(&mut self) -> Option<Arc<sim_tags::grenade::Grenades>> {
        if self.grenades.is_none() {
            let at = Mem::new(&self.cx).u32(GLOBALS);
            let read = sim_tags::grenade::Grenades::read(&crate::tag_store::CxTags(self.cx.clone()), at);
            self.grenades = Some(match read {
                Ok(g) => g.map(Arc::new),
                Err(e) => logging::gap!(None, "grenades: the globals' grenade table does not read: {e:?}"),
            });
        }
        self.grenades.clone().flatten()
    }
}

/// The registered step that serves this match, `None` when Halo 2's slots
/// do: no step claims the globals, or the match's movement model does not
/// enable the one that does (a named gap).
fn serving(cx: &Cx) -> Option<(MovementModel, Arc<GrenadeSteps>)> {
    use grenade_steps::Route;
    let steps = grenade_steps::registered();
    if steps.is_empty() {
        return None;
    }
    let at = Mem::new(cx).u32(GLOBALS);
    if at == 0 {
        return None;
    }
    let format = sim_tags::TagBytes::format_at(&crate::tag_store::CxTags(cx.clone()), at);
    if !steps.claims_any(format) {
        return None;
    }
    match steps.route(sim_objects::movement::resolve(), format) {
        Route::Registered(model) => Some((model, steps)),
        Route::Gap(_) => {
            logging::gap!(None, "grenades: the match has another game's grenade table and its movement model does not enable it")
        }
        Route::Halo2 => None,
    }
}

/// What the start decided, before any callout.
struct Started {
    refused: bool,
    projectile: u32,
    /// The counts changed: the net word is marked.
    mark: bool,
}

/// `e7730`'s decision: the count and the projectile.
fn decide(cx: &Cx, unit: u32, body: u32, state: u32, key: i8) -> Started {
    let m = Mem::new(cx);
    let applies = m.u32(body + PARENT_KIND) == u32::MAX && m.u8(state + STATE_BLOCKS_COUNT) == 0;
    let held = m.held(body);
    let ctx = ThrowCtx::of_match(m.u16(body + WEAPON_MODE) as i16, false, false);
    let served = serving(cx);
    let mut host = StepHost::new(cx);
    let step = served.as_ref().and_then(|(model, steps)| steps.for_model(*model).map(|s| (*model, s)));
    match grenade_steps::begin(step, unit, ctx, held, applies, &mut host) {
        Begin::Refused => Started { refused: true, projectile: u32::MAX, mark: false },
        Begin::Made { projectile, slots } => {
            if let Some(s) = &slots {
                m.put_held(body, s);
            }
            Started { refused: false, projectile, mark: slots.is_some() }
        }
        Begin::Halo2 => {
            if !(0..BODY_SLOTS).contains(&key) {
                // The body has no count for this slot and no step answers.
                return Started { refused: true, projectile: u32::MAX, mark: false };
            }
            let matg = m.u32(GLOBALS);
            let row =
                if m.u32(matg + MATG_ROWS) != 0 { m.u32(matg + MATG_ROWS + 4).wrapping_add(key as u32 * ROW) } else { 0 };
            let at = body + COUNTS + key as u32;
            let (mut ok, mut mark) = (true, false);
            if applies {
                let count = m.u8(at) as i8;
                if count > 0 {
                    m.set_u8(at, (count - 1) as u8);
                    mark = true;
                } else {
                    ok = false;
                }
            }
            if row == 0 || !ok {
                return Started { refused: true, projectile: u32::MAX, mark };
            }
            Started { refused: false, projectile: m.u32(row + ROW_PROJECTILE), mark }
        }
    }
}

/// `e7730`: the throw starts.
async fn start(cx: Cx, unit: u32) {
    let cx = &cx;
    let m = Mem::new(cx);
    let body = m.body(unit);
    let state = body.wrapping_add(m.u16(body + STATE_OFFSET) as i16 as i32 as u32);
    let key = m.u8(body + SELECTED) as i8;
    if key == -1 {
        m.set_u8(state + STATE_PHASE, 3);
        return;
    }
    let started = decide(cx, unit, body, state, key);
    if started.mark {
        call(cx, "unit grenades mark a7a30", GuestCall::new(FLAG_MARK).eax(unit).args([COUNTS_DIRTY])).await;
    }
    if started.refused {
        m.set_u8(state + STATE_PHASE, 3);
        return;
    }

    let frame = Scratch::new(cx, FRAME);
    let (owner, block, marker) = (frame.at(OWNER_AT), frame.at(BLOCK_AT), frame.at(MARKER_AT));
    call(
        cx,
        "unit grenades marker b8d30",
        frame.below(GuestCall::new(MARKER_GET).ecx(0).ebx(marker).args([unit, HAND_MARKER, 1])),
    )
    .await;
    // The owner record: the unit's `+0x13c`, the unit, the unit's `+0x138`.
    m.set_u32(owner, m.u32(body + OWNER_DWORD));
    m.set_u32(owner + 4, unit);
    m.set_u32(owner + 8, u32::from(m.u16(body + OWNER_WORD)));
    call(
        cx,
        "unit grenades placement b7930",
        frame.below(GuestCall::new(PLACEMENT_NEW).esi(block).args([started.projectile, unit, owner])),
    )
    .await;
    m.set_u32(block + BLOCK_FLAGS, m.u32(block + BLOCK_FLAGS) | BLOCK_MAKE_HELD);
    for i in [0, 4, 8] {
        m.set_u32(block + BLOCK_VECTOR + i, m.u32(body + AIM + i));
    }
    call(
        cx,
        "unit grenades perpendicular 11d000",
        frame.below(GuestCall::new(PERPENDICULAR).eax(block + BLOCK_PERPENDICULAR).ecx(block + BLOCK_VECTOR)),
    )
    .await;
    call(cx, "unit grenades normalise 30bf0", frame.below(GuestCall::new(NORMALISE).eax(block + BLOCK_PERPENDICULAR)))
        .await;
    for i in [0, 4, 8] {
        m.set_u32(block + BLOCK_POSITION + i, m.u32(marker + MARKER_POSITION + i));
    }
    let object = call(cx, "unit grenades make b7b40", frame.below(GuestCall::new(OBJECT_MAKE).args([block]))).await.eax;
    if object == u32::MAX {
        m.set_u8(state + STATE_PHASE, 3);
        return;
    }
    let node = m.u32(marker);
    call(cx, "unit grenades attach b93b0", frame.below(GuestCall::new(ATTACH).args([unit, object, node]))).await;
    m.set_u32(state + STATE_OBJECT, object);
    m.set_u16(state + STATE_KEY, i16::from(key) as u16);
    m.set_u8(state + STATE_PHASE, 2);
}

/// `ccba0`'s decision up to the count: whether the slot took the grenade
/// (the counts are written when it did).
fn take(cx: &Cx, unit: u32, ubody: u32, def_datum: u32) -> bool {
    let m = Mem::new(cx);
    let matg = m.u32(GLOBALS);
    if m.u32(matg + MATG_ROWS) == 0 {
        return false;
    }
    let mode_blocks = m.u8(m.u32(ENGINE_MODE) + 0xc) == 4;
    let served = serving(cx);
    if let Some((model, steps)) = &served {
        if let Some(step) = steps.for_model(*model) {
            if mode_blocks {
                return false;
            }
            let mut host = StepHost::new(cx);
            let answer = step.pickup(unit, def_datum, m.held(ubody), &mut host);
            if let Some(answer) = grenade_steps::ran(answer, *model) {
                return match answer {
                    Some(p) => {
                        m.put_held(ubody, &p.slots);
                        true
                    }
                    None => false,
                };
            }
        }
    }
    // Halo 2's own: the slot by the equipment, refused at the row's maximum.
    let def = m.tag(def_datum);
    let slot = m.u16(def + EQUIPMENT_SLOT) as i16;
    if !(0..i16::from(BODY_SLOTS)).contains(&slot) {
        return false;
    }
    let row = m.u32(matg + MATG_ROWS + 4).wrapping_add(slot as u32 * ROW);
    let at = ubody + COUNTS + slot as u32;
    let count = m.u8(at) as i8;
    if i16::from(count) >= m.u16(row) as i16 || mode_blocks {
        return false;
    }
    m.set_u8(at, count.wrapping_add(1) as u8);
    true
}

/// `ccba0`: the unit picks the grenade item up.
async fn pickup(cx: Cx, item: u32, unit: u32) -> bool {
    let cx = &cx;
    let m = Mem::new(cx);
    let (ibody, ubody) = (m.body(item), m.body(unit));
    let def_datum = m.u32(ibody);
    // A deployable goes into the unit's equipment slot, not a grenade slot.
    if let Some(taken) = crate::sim_equipment::pickup(cx, unit, def_datum) {
        if taken {
            call(cx, "unit equipment delete b8540", GuestCall::new(OBJECT_DELETE).args([item])).await;
        }
        return taken;
    }
    if !take(cx, unit, ubody, def_datum) {
        return false;
    }
    let owner = m.u32(ubody + OWNER_DWORD);
    if owner != u32::MAX {
        call(cx, "unit grenades seat 1e9070", GuestCall::new(PICKUP_SEAT).eax(owner)).await;
    }
    call(cx, "unit grenades mark a7a30", GuestCall::new(FLAG_MARK).eax(unit).args([COUNTS_DIRTY])).await;
    call(cx, "unit grenades notice a8950", GuestCall::new(PICKUP_NOTICE).ecx(unit).edx(def_datum)).await;
    let parent = call(cx, "unit grenades unit badc0", GuestCall::new(UNIT_OF).eax(unit).args([3])).await.eax;
    if parent != 0 && m.u32(parent + OWNER_DWORD) != u32::MAX {
        let player = call(cx, "unit grenades player 14de90", GuestCall::new(PLAYER_OF).eax(unit)).await.eax;
        let record = m.u32(m.u32(PLAYER_ARRAY) + DATA).wrapping_add((player & 0xffff).wrapping_mul(0x21c));
        if m.u16(record + 0x28) as i16 != -1 {
            call(cx, "unit grenades flash f8110", GuestCall::new(PLAYER_FLASH).eax(item)).await;
        }
    }
    call(cx, "unit grenades delete b8540", GuestCall::new(OBJECT_DELETE).args([item])).await;
    true
}

/// `e7730 (unit: stack 0)`; `ret 4`.
async fn start_entry(cx: Cx) -> EntryResult {
    let unit = cx.arg(0)?;
    start(cx, unit).await;
    Ok(Ret::new(0, 4))
}

/// `ccba0 (esi: unit; item: stack 0) -> al`; `ret 4`.
async fn pickup_entry(cx: Cx) -> EntryResult {
    let (unit, item) = (cx.entry().esi, cx.arg(0)?);
    let taken = pickup(cx, item, unit).await;
    Ok(Ret::new(u32::from(taken), 4))
}


/// A float read from guest memory.
fn f32_at(m: &Mem, a: u32) -> f32 {
    f32::from_bits(m.u32(a))
}

/// `cce00`'s counts: what the profile's two counts do to the unit.
async fn profile_counts(cx: &Cx, unit: u32, body: u32, row: u32, fresh: bool) {
    let m = Mem::new(cx);
    let add = [m.u8(row + PROFILE_COUNTS), m.u8(row + PROFILE_COUNTS + 1)];
    let served = serving(cx);
    let step = served.as_ref().and_then(|(model, steps)| steps.for_model(*model).map(|s| (*model, s)));
    if let Some((model, step)) = step {
        let mut host = StepHost::new(cx);
        let mut held = m.held(body);
        let mut next = None;
        if fresh {
            // A new unit: every slot is the profile's, so slots 2 and 3 and
            // the throw in flight start empty.
            let load = Loadout { kind: -1, count: 0, variant: Some([add[0] as i8, add[1] as i8, 0, 0]) };
            next = grenade_steps::ran(step.loadout(unit, load, held, &mut host), model);
        } else {
            // A top-up adds to what the body holds, one slot at a time.
            for slot in 0..2usize {
                let sum = i16::from(held.low[slot]) + i16::from(add[slot] as i8);
                let load = Loadout { kind: slot as i16, count: sum, variant: None };
                match grenade_steps::ran(step.loadout(unit, load, held, &mut host), model) {
                    Some(s) => {
                        held = s.held();
                        next = Some(s);
                    }
                    None => {
                        next = None;
                        break;
                    }
                }
            }
        }
        if let Some(s) = next {
            m.put_held(body, &s);
            return;
        }
    }
    // Halo 2's own: the bytes add.
    for (i, a) in add.iter().enumerate() {
        let at = body + COUNTS + i as u32;
        m.set_u8(at, m.u8(at).wrapping_add(*a));
    }
}

/// `cce00 (ax: profile; unit: stack 0, fresh: stack 1, mode: stack 2)`;
/// `ret 12`: the starting profile applied to the unit.
async fn profile_apply(cx: Cx, profile: i16, unit: u32, fresh: bool, mode: u32) {
    let cx = &cx;
    let m = Mem::new(cx);
    if unit == u32::MAX || profile == -1 {
        return;
    }
    let row = m.u32(m.u32(PROFILE_GLOBALS) + PROFILE_BLOCK).wrapping_add((profile as i32 as u32).wrapping_mul(PROFILE_ROW));
    if fresh {
        let body = m.body(unit);
        call(cx, "unit profile clear ccff0", GuestCall::new(CLEAR_WEAPONS).args([unit])).await;
        let one = m.u32(FLOAT_ONE);
        m.set_u32(body + BODY_VALUE_B, one);
        m.set_u32(body + BODY_VALUE_A, one);
        m.set(body + COUNTS, &[0, 0]);
    }
    for i in 0..2 {
        let weapon_row = row + PROFILE_WEAPONS + i * PROFILE_WEAPON_ROW;
        if m.u32(weapon_row + PROFILE_WEAPON_DEF) == u32::MAX {
            continue;
        }
        let weapon =
            call(cx, "unit profile weapon ccd60", GuestCall::new(PROFILE_WEAPON).ebx(weapon_row).args([unit, mode])).await.eax;
        if weapon == u32::MAX {
            continue;
        }
        let taken = call(cx, "unit profile add cd0c0", GuestCall::new(ADD_WEAPON).args([unit, weapon, 1])).await.eax as u8;
        if taken == 0 {
            call(cx, "unit profile delete b8540", GuestCall::new(OBJECT_DELETE).args([weapon])).await;
        }
    }
    // The body is read again after the calls, as retail does.
    let body = m.body(unit);
    m.set_u32(body + BODY_VALUE_B, (f32_at(&m, body + BODY_VALUE_B) - f32_at(&m, row + PROFILE_SHIELD_B)).to_bits());
    m.set_u32(body + BODY_VALUE_A, (f32_at(&m, body + BODY_VALUE_A) - f32_at(&m, row + PROFILE_SHIELD_A)).to_bits());
    profile_counts(cx, unit, body, row, fresh).await;
}

/// `cce00`'s entry.
async fn profile_entry(cx: Cx) -> EntryResult {
    let profile = cx.entry().eax as u16 as i16;
    let (unit, fresh, mode) = (cx.arg(0)?, cx.arg(1)? as u8 != 0, cx.arg(2)?);
    profile_apply(cx.clone(), profile, unit, fresh, mode).await;
    Ok(Ret::new(cx.entry().eax, 12))
}

/// A unit's destruction: the step's drops become items at the unit's
/// position, then the step forgets the unit. A match no step serves (Halo 2)
/// does nothing here. `held` is the bytes of the caller's guest frame the
/// drops' frames must stay below.
pub async fn destroyed(cx: &Cx, unit: u32, held: u32) {
    crate::sim_equipment::forget_unit(cx, unit);
    let m = Mem::new(cx);
    let Some((model, steps)) = serving(cx) else { return };
    let Some(step) = steps.for_model(model) else { return };
    let body = m.body(unit);
    let mut host = StepHost::new(cx);
    let answer = grenade_steps::ran(step.drops(unit, m.held(body), &mut host), model);
    if let Some((items, next)) = answer {
        m.put_held(body, &next);
        if !items.is_empty() {
            call(cx, "unit grenades mark a7a30", GuestCall::new(FLAG_MARK).eax(unit).args([COUNTS_DIRTY])).await;
        }
        for item in items {
            drop_item(cx, unit, body, item.equipment, held).await;
        }
    }
    step.forget(unit, &mut host);
}

/// One dropped item: made from its definition at the unit's position.
async fn drop_item(cx: &Cx, unit: u32, body: u32, definition: u32, held: u32) {
    let m = Mem::new(cx);
    let frame = Scratch::new(cx, held + FRAME);
    let block = frame.at(BLOCK_AT);
    call(
        cx,
        "unit grenades drop placement b7930",
        frame.below(GuestCall::new(PLACEMENT_NEW).esi(block).args([definition, unit, 0])),
    )
    .await;
    for i in [0, 4, 8] {
        m.set_u32(block + BLOCK_POSITION + i, m.u32(body + BODY_POSITION + i));
    }
    let object = call(cx, "unit grenades drop make b7b40", frame.below(GuestCall::new(OBJECT_MAKE).args([block]))).await.eax;
    if object == u32::MAX {
        logging::gap!((), "unit grenades: a dropped item {definition:#x} was not made");
    }
}

/// The points whose register-level bodies this replaces.
pub const REPLACED: [&points::Point; 4] = [
    &points::UNIT_GRENADE_START,
    &points::UNIT_GRENADE_PICKUP,
    &points::UNIT_PROFILE_APPLY,
    &points::UNIT_GRENADE_RELEASE,
];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[GUEST_CALLS, &release::CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::UNIT_GRENADE_START, LABEL, |cx| -> EntryFuture { Box::pin(start_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::UNIT_GRENADE_PICKUP, LABEL, |cx| -> EntryFuture { Box::pin(pickup_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::UNIT_GRENADE_RELEASE, LABEL, |cx| -> EntryFuture { Box::pin(release::release_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::UNIT_PROFILE_APPLY, LABEL, |cx| -> EntryFuture { Box::pin(profile_entry(cx)) })
        .replaces_guest();
}
