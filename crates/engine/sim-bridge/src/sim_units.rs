//! The unit update as typed Rust over typed guest callouts
//! (docs/engine/sim-world/sim-world-design.md, slice K1): `c6b30` and everything
//! under it that is typed (`sim_objects::unit_update`), replacing the
//! register-level bodies of `engine::sim_objects::{unit,
//! unit_state::seats}` that only `c6b30` called, and (`anim`, slice K2) the
//! unit animation state `111650` that replaces `unit_anim`.
//!
//! The kernel is `unit_update::update`, `async` over [`UnitHost`].
//! [`UnitCalls`] is the live host. The object table it works on is the one
//! the last entry left when it still stands for the arena, else imported
//! from the arena at the entry; before a callout the slots the kernel
//! changed are written back ([`ObjectTable::scatter_slots`]) and after it
//! the slots the update reads (the unit's object tree) are read again, or
//! the whole table when the callee changed the allocation. The entry
//! writes the changed slots back once more at its end.
//!
//! The guest functions the kernel still needs, with the registers each
//! reads (all others dead):
//!
//! | Callee | In | Out |
//! |---|---|---|
//! | `bba20` | `eax` unit | |
//! | `a94b0` | `eax` unit | |
//! | `a9440` | `eax` unit, `esi` the player | |
//! | `a7bc0` | `edx` unit | |
//! | `a9500` | `edi` unit, `ebx` the slot | |
//! | `d0080` | `eax` unit, `esi` the unit's `desired_facing` | |
//! | `1daea0` | `edx` the graph's tag data, stack: the element | `eax` the entry |
//! | `1c9c80` | `eax` unit, `edx` source, stack: word, amount, 0, 1 | |
//! | `d6660` | `edx` the notice out, stack: the effect | |
//! | `d7b80` | stack: `&notice`, unit, none, none, none, 0 | |
//! | `100880` | `eax` weapon, `ebx` none | `al` |
//! | `bfe60` | `edx` team + 0x10, stack: the local player's team record | `al` |
//! | `b58c0` | stack: entity, flags | |
//! | `c5890` | `ax` state, `edi` the body | |
//! | `c5740` | `eax` unit, stack: on | |
//! | `20b140` | `eax` speaker, stack: the block's record, 0 | |
//! | `1891d0` | `eax` the image's immediate, `esi` unit, stack: `&{_, flags, speaker, 1.0}` | `eax` handle |
//! | `20d220` | `eax` sound, stack: unit, line, the block's sound record | |
//! | `20d570` | `eax` sound, `dx` line, stack: unit, the block's sound record | |
//! | `20fd50` | `eax` unit, `ecx` sound | |
//! | `e69c0` | `ecx` unit, `edi` state | |
//! | `e6900` | `eax` unit, `edi` `&{state, link, seat, flag, 1}` | |
//! | `e68c0` | `ecx` state, stack: unit | |
//! | `b9dd0` | `eax` object, `esi` out | the position |
//! | `b8d30` | `ebx` out, `cl` 0, stack: parent, marker, 1 | `ax`; the frame at out `+0x38` |
//! | `1d9240` | `ecx` the unit's channels block + `0x88`, `bl` up, stack: the half | |
//! | `110ab0` | stack: unit | `al` |
//! | `189210` | `eax` the image's immediate, `esi` unit, `edi` `&{none, line, fraction, 0}` | |
//! | `100430` | stack: weapon, flags, value | |
//! | `138880` | none | `al` |
//!
//! The frame and turn leaves `b9fc0`, `1420f0`, `11d000`, `11f0d0`, `11ce20`
//! and `1201a0` are typed (`sim_objects::unit_update::world`); the host
//! answers the image's constants and the parent's node matrix. Their guest
//! bodies stay in the lift for their many callers outside this update.
//!
//! The leaves `c4970` (with `c48f0`), `cc380`, `10f5f0`, `c7070`, `f42f0`,
//! `e4050`, `e6fe0`, `113da0`, `113df0`, `cbec0` and `b7360` are typed
//! methods of the kinds' records (`sim_objects::kinds::{unit, biped}`), and
//! `10f720`, `1143d0`, `113d20`, `113d60`, `d1540` and `cffc0` typed
//! functions of `sim_objects::unit_update::leaves`; the host answers only
//! the tag data and image constants they read, and the three guest
//! functions behind them (`1daea0`, `1d9240`, `d6660` with `d7b80`).
//!
//! The lifted C is `/Volumes/Builds/h2recomp/image/src/shard_*.c`.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::{Datum, points};
use hooks::Builder;
use sim_objects::unit_update::{self, IdleLines, UnitHost};
use sim_tags::generated::{Unit, Vehi, VehiSeats, Weap};
use sim_objects::{ObjectCore, ObjectRecord, ObjectTable, UnitPart};

use crate::callouts::{Scratch, call};

pub mod after_root;
pub mod anim;
pub mod leaves;

/// The label of the entry.
pub const LABEL: &str = "units: typed";

/// The points whose register-level bodies this replaces: `c6b30` and the
/// children only it called (`c6740`, `c6810`, `c6990`, `114c60`, `c50a0`,
/// `c5eb0`, `ce0c0`), which the kernel runs typed, the movement `c60c0` and
/// the animation state `111650`. The clamp `cba50` stays a body: the
/// biped's look calls it. All are marked replaced for the prune report.
pub const REPLACED: [&points::Point; 5] = [
    &points::UNIT_UPDATE,
    &points::UNIT_UPDATE_CONTROL,
    &points::UNIT_UPDATE_STATE,
    &points::UNIT_MOVEMENT,
    &points::UNIT_ANIMATION_STATE,
];

/// The typed leaves whose last lifted caller was the unit update's tree
/// (`c49b0`, `c58f0`, `c60c0`, `c6740`), so their guest bodies leave the
/// lift: `c4970` and `c48f0` (the clamp's tests), `1143d0`, `113d20`,
/// `113d60`, `113df0`, `cbec0`, `d1540` and `cffc0`. The other typed
/// leaves (`10f720`, `10f5f0`, `c7070`, `f42f0`, `cc380`, `e4050`,
/// `e6fe0`, `113da0`) keep callers outside it (the vehicle's and the
/// biped's trees, the weapons) and stay in the lift.
pub const REPLACED_LEAVES: [(u32, &str); 9] = [
    (0x000c_4970, "unit_clamp_runs"),
    (0x000c_48f0, "unit_seat_unclamped"),
    (0x0011_43d0, "unit_stance_ok"),
    (0x0011_3d20, "unit_gate_step_down"),
    (0x0011_3d60, "unit_gate_step_up"),
    (0x0011_3df0, "unit_gate_set"),
    (0x000c_bec0, "unit_grenade_pick"),
    (0x000d_1540, "unit_finish"),
    (0x000c_ffc0, "unit_delay_ended"),
];

const AIM_TAU: u32 = 0x0043_f17c;
const AIM_WRAP_SPAN: u32 = 0x0045_ddfc;
const AIM_ONE: u32 = 0x0045_dbc0;
const AIM_NEG_ONE: u32 = 0x0045_dbcc;
const AIM_HI: u32 = 0x0045_dddc;
const AIM_LO: u32 = 0x0045_df50;
const AIM_HALF: u32 = 0x0045_dbbc;
const AIM_TWO: u32 = 0x0045_dc0c;
const AIM_C10: u32 = 0x0045_dc10;
const AIM_TINY: u32 = 0x0045_dc70;
const WAKE_FOR_POST: u32 = 0x000b_ba20;
const VECTOR_88: u32 = 0x0046_8788;
const VECTOR_B0: u32 = 0x0046_87b0;
/// The image's `pi` the angle folds a negative dot with, and the factor of
/// the world turn's reach test.
const PI: u32 = 0x0054_76c4;
const TURN_FACTOR: u32 = 0x0045_dbf0;
const CLAMP_THRESHOLD: u32 = 0x0045_dbd8;
const BYTE_SCALE: u32 = 0x0045_dc38;
/// The five names `c7070` compares an animation overlay with.
const LINK_NAMES: u32 = 0x0046_7430;
/// The ramp limits `f42f0` picks by the ramp's kind.
const RAMP_SHORT: u32 = 0x0046_78c0;
const RAMP_LONG: u32 = 0x0046_78bc;
/// The landing delay `e4050` waits for, in seconds.
const LANDING_SECONDS: u32 = 0x0045_df20;
const INJURY: u32 = 0x001c_9c80;
/// `1daea0`: resolves an animation graph's element to its entry.
const GRAPH_ELEMENT: u32 = 0x001d_aea0;
/// `1d9240`: the animation step over a channels block.
const CHANNEL_STEP: u32 = 0x001d_9240;
/// `d6660` and `d7b80`: the delay's notice, built and run.
const NOTICE_BUILD: u32 = 0x000d_6660;
const NOTICE_RUN: u32 = 0x000d_7b80;
/// The scales `10f720` multiplies the channel's time by.
const PHASE_TIME: u32 = 0x0045_dc6c;
const PHASE_RATE: u32 = 0x0045_dcfc;
/// The `imm32`s of the two overlay names `1143d0` compares (`11440e`,
/// `114422`).
const STANCE_NAMES: (u32, u32) = (0x0011_4410, 0x0011_4424);
/// The delay's effect: `[[[4e034c] + 0x144] + 0x48]`.
const DELAY_GLOBAL: u32 = 0x004e_034c;
const WEAPON_TEST: u32 = 0x0010_0880;
const FRIENDLY: u32 = 0x000b_fe60;
const ENTITY_EVENT: u32 = 0x000b_58c0;
const LIGHT_STATE: u32 = 0x000c_5890;
const CAMO_SET: u32 = 0x000c_5740;
const VOICE: u32 = 0x0020_b140;
const START: u32 = 0x0018_91d0;
const SOUND_BEGIN: u32 = 0x0020_d220;
const SOUND_STEP: u32 = 0x0020_d570;
const SOUND_END: u32 = 0x0020_fd50;
/// The controller binding calls of `d0d20`, the state calls of `d0c10`, and
/// the frame calls of `d1080`.
const CONTROL_RELEASE: u32 = 0x000a_94b0;
const CONTROL_ATTACH: u32 = 0x000a_9440;
const CONTROL_FREE: u32 = 0x000a_7bc0;
const CONTROL_BIND: u32 = 0x000a_9500;
const STATE_CLEAR: u32 = 0x000e_69c0;
/// The turret detach's calls (`agent::sim::calls`, "Give"): the seat exit,
/// `object_delete`, `placement_data_new` (ESI the `0xc4`-byte placement,
/// stdcall `(definition, owner, 0)`), `object_new` (stdcall `(placement)`, the
/// datum in EAX, -1 on failure) and `unit_add_weapon` (stdcall `(unit,
/// weapon, mode)`, AL 0 refused; mode 2 empties the unit's weapon slots first
/// and readies the new one).
const SEAT_EXIT: u32 = 0x000e_3700;
const OBJECT_DELETE: u32 = 0x000b_8540;
const PLACEMENT_NEW: u32 = 0x000b_7930;
const OBJECT_NEW: u32 = 0x000b_7b40;
const UNIT_ADD_WEAPON: u32 = 0x000c_d0c0;
const PLACEMENT_SIZE: u32 = 0xc4;
const ADD_REPLACE: u32 = 2;
const STATE_APPLY: u32 = 0x000e_6900;
const OBJECT_POSITION: u32 = 0x000b_9dd0;
const MARKER_MATRIX: u32 = 0x000b_8d30;
/// The players' datum array (`16bae0`'s `esi`).
const PLAYER_ARRAY: u32 = 0x004e_8c24;
const STATE_SET: u32 = 0x000e_68c0;
/// `e68c0`'s action that takes a unit out of its vehicle.
const EXIT_VEHICLE: u32 = 0x1e;
const VIEW_TEST: u32 = 0x0013_8880;
const SEAT_FACING: u32 = 0x000d_0080;
const VECTOR_A4: u32 = 0x0046_87a4;
const VECTOR_A8: u32 = 0x0046_87a8;
const RATE_SCALE: u32 = 0x0045_dc20;
const SMALL: u32 = 0x0045_dbdc;
const PLAYER_GLOBALS: u32 = points::PLAYER_GLOBALS.base;
/// The `imm32`s of the name tests (`c4cf4`, `c4cfc`, `c4dfc`, `c4e04`).
const DRIVER_NAMES: (u32, u32) = (0x000c_4cf5, 0x000c_4cfd);
const GUNNER_NAMES: (u32, u32) = (0x000c_4dfd, 0x000c_4e05);
const WEAPON_READY: u32 = 0x0011_0ab0;
const IDLE_START: u32 = 0x0018_9210;
const WEAPON_FLAGS: u32 = 0x0010_0430;
/// The `imm32`s of the half the two `113d..` steps get (`c59e1`, `c59fa`)
/// and of the idle line's name (`c5c03`).
const HALF_A: u32 = 0x000c_59e2;
const HALF_B: u32 = 0x000c_59fb;
const IDLE_NAME: u32 = 0x000c_5c04;

/// The globals and constants the kernel reads.
const TIME: u32 = points::GAME_TIME.base;
const GAME: u32 = points::GAME_GLOBALS.base;
const PLAYERS: u32 = points::PLAYERS.base;
const ACTORS: u32 = points::ACTORS.base;
const GLOBALS_TAG: u32 = points::GLOBALS_TAG.base;
const TAGS: u32 = points::TAG_ENTRIES.base;
/// The skull bytes: Envy at `+0`, Assassins at `+2`.
const SKULLS: u32 = points::SKULLS.base;
/// Holds the player's record (`+0xc4` the team record `bfe60` compares).
const LOCAL_PLAYER: u32 = 0x004f_55ec;
/// Holds a pointer to a byte that is set when the game is paused.
const PAUSED: u32 = 0x0051_07e8;
const ONE: u32 = 0x0045_dbc0;
const CAMO_BLEND_RATE: u32 = 0x0045_dc64;
/// The `imm32` of `push imm` at `c6918`.
const CAMO_EVENT_FLAGS: u32 = 0x000c_6919;
const LIGHT_TIMER: u32 = 0x0045_dc10;
const LIGHT_ON: u32 = 0x0045_dc5c;
const LIGHT_OFF: u32 = 0x0044_ae88;
const DIALOGUE_SCALE: u32 = 0x0043_ff08;
const STEP_LOW: u32 = 0x0044_5630;
const STEP_HIGH: u32 = 0x0045_dc68;
/// The `imm32` of `mov eax, imm` at `114d43`.
const DIALOGUE_IMM: u32 = 0x0011_4d44;
/// The blend weights of the control refresh, and the pair after a reset.
const BLEND: (u32, u32) = (0x0045_dd1c, 0x0044_ae90);
const BLEND_RESET: (u32, u32) = (0x0045_ddac, 0x0045_dc1c);
/// The skull the camouflage reads.
const ASSASSINS: u8 = points::skull_gates::ASSASSINS;

/// The live host: the arena's objects imported into a table, guest calls
/// through the entry's `Cx`.
pub struct UnitCalls {
    cx: Cx,
    table: ObjectTable,
    /// The unit being updated: the callouts read the objects around it
    /// again.
    unit: Datum,
    /// The game stores a registered grenade step reads, taken from the
    /// process the first time the step asks ([`GrenadeStepHost::store`]) and
    /// given back at the entry's end.
    stores: Option<sim_objects::steps::HeldStores>,
    /// The globals' grenade table, read the first time a step asks; the
    /// outer `None` is not asked yet.
    grenades: Option<Option<std::sync::Arc<sim_tags::grenade::Grenades>>>,
    /// The source format of the match's globals ([`UnitHost::grenade_format`]).
    format: std::sync::OnceLock<sim_tags::formats::TagFormat>,
}

/// A handle with no object.
const NONE: u32 = u32::MAX;

/// The table the last unit entry worked on, for the next one
/// ([`UnitCalls::new`]). An entry takes it and puts its own back at its
/// end, so an entry that runs inside another's callout imports its own.
static HELD: std::sync::Mutex<Option<ObjectTable>> = std::sync::Mutex::new(None);

impl UnitCalls {
    /// The host for one entry. The table is the one the last entry left
    /// ([`HELD`]) when it still stands for the arena: the allocation state
    /// agrees and the unit's object tree, the slots the update reads, reads
    /// again ([`ObjectTable::resync_tree`], what a callout's return does).
    /// Otherwise the arena is imported in whole. An import per entry costs
    /// the whole object heap for every unit, every tick.
    pub fn new(cx: Cx, unit: Datum) -> Self {
        let held = HELD.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(mut table) = held {
            if cx.read(|m| table.resync_tree(m, unit.raw())).unwrap_or(false) {
                // A read again is not a change to write back.
                table.clear_dirty();
                return Self::with(cx, table, unit);
            }
        }
        let table = cx
            .read(|m| ObjectTable::import(m))
            .unwrap_or_else(|e| panic!("units: the objects array does not import: {e:?}"))
            .unwrap_or_else(|| panic!("units: the update ran with no objects array"));
        Self::with(cx, table, unit)
    }

    fn with(cx: Cx, table: ObjectTable, unit: Datum) -> Self {
        Self { cx, table, unit, stores: None, grenades: None, format: std::sync::OnceLock::new() }
    }

    /// The root of the match's globals tag (`[0x4e034c]`, the global the
    /// delay effect and the biped's matg reads go through), or `0` with none.
    fn globals_at(&self) -> u32 {
        self.u32_at(points::GLOBALS_TAG.base)
    }

    /// The entry's end: the changed slots go back to the arena and the
    /// table is kept for the next entry.
    pub fn finish(mut self) {
        self.flush();
        if let Some(stores) = self.stores.take() {
            sim_objects::steps::put_stores(stores);
        }
        *HELD.lock().unwrap_or_else(|e| e.into_inner()) = Some(self.table);
    }

    /// The changed slots go back to the arena.
    pub fn flush(&mut self) {
        let dirty = self.table.dirty_slots();
        if dirty.is_empty() {
            return;
        }
        self.cx
            .write(|m| self.table.scatter_slots_at(m, &dirty, "sim_units flush"))
            .unwrap_or_else(|e| panic!("units: the changed slots do not scatter: {e:?}"));
        self.table.clear_dirty();
    }

    /// The table, as the arena has it after a callee wrote. A callee that
    /// allocated or freed leaves the arena's allocation state apart from the
    /// table's, and the table is imported again. Otherwise only the slots
    /// the update reads are read again: the unit's object tree, from the
    /// root it rides in down through every child (the seats' occupants, the
    /// held weapons, the siblings the team walk visits).
    fn reload(&mut self) {
        let agrees = self
            .cx
            .read(|m| self.table.agrees_with(m))
            .unwrap_or_else(|e| panic!("units: the objects array is unreadable after a callout: {e:?}"));
        if !agrees {
            self.table = self
                .cx
                .read(|m| ObjectTable::import(m))
                .unwrap_or_else(|e| panic!("units: the objects array does not import after a callout: {e:?}"))
                .unwrap_or_else(|| panic!("units: a callout removed the objects array"));
            return;
        }
        let cap = self.table.capacity();
        let mut root = self.unit.raw();
        for _ in 0..cap {
            self.refresh_one(root);
            let parent = self.link(root, ObjectCore::PARENT);
            if parent == NONE {
                break;
            }
            root = parent;
        }
        let mut stack = vec![root];
        let mut seen = 0;
        while let Some(o) = stack.pop() {
            seen += 1;
            assert!(seen <= cap, "units: the object tree of {:?} loops", self.unit);
            let mut child = self.link(o, ObjectCore::FIRST_CHILD);
            while child != NONE {
                self.refresh_one(child);
                stack.push(child);
                child = self.link(child, ObjectCore::NEXT_SIBLING);
                seen += 1;
                assert!(seen <= cap, "units: the siblings of {:?} loop", self.unit);
            }
        }
        // A read again is not a change to write back.
        self.table.clear_dirty();
    }

    /// Object `raw`'s slot read again from the arena; nothing when the
    /// table holds no live object in it.
    fn refresh_one(&mut self, raw: u32) {
        let Some(h) = self.table.handle_at(raw as u16) else { return };
        self.cx
            .read(|m| self.table.refresh(m, h))
            .unwrap_or_else(|e| panic!("units: the slot of {raw:08x} is unreadable after a callout: {e:?}"));
    }

    /// A link of object `raw`, none when the table holds no such object.
    fn link(&self, raw: u32, field: guest_layout::Off<Datum>) -> u32 {
        self.table.at_slot_of(raw).map_or(NONE, |(_, r)| r.field(field).raw())
    }

    /// The guest body of `point` for the unit, through its hook chain, when a
    /// feature kept it ([`keep_guest_body`]); false when none did.
    async fn guest_body(&mut self, point: &'static points::Point, what: &str, unit: Datum) -> bool {
        let kept = body_bit(point).is_some_and(|bit| GUEST_BODIES.load(std::sync::atomic::Ordering::Relaxed) & bit != 0);
        if kept {
            self.callout(what, GuestCall::new(point.base).eax(unit.raw())).await;
        }
        kept
    }

    /// One awaited guest call: the table goes out before it and comes back
    /// after it.
    async fn callout(&mut self, what: &str, g: GuestCall) -> guest_layout::entry::Regs {
        self.flush();
        // The stores go back before the callee runs: a throw or a pickup the
        // callee makes (`sim_grenade`) takes them itself.
        if let Some(stores) = self.stores.take() {
            sim_objects::steps::put_stores(stores);
        }
        let regs = call(&self.cx, what, g).await;
        self.reload();
        regs
    }

    fn u32_at(&self, addr: u32) -> u32 {
        self.cx.read(|m| m.u32(addr)).unwrap_or_else(|e| panic!("units: read {addr:#x}: {e:?}"))
    }

    fn u16_at(&self, addr: u32) -> u16 {
        self.cx.read(|m| m.u16(addr)).unwrap_or_else(|e| panic!("units: read {addr:#x}: {e:?}"))
    }

    fn u8_at(&self, addr: u32) -> u8 {
        self.cx.read(|m| m.u8(addr)).unwrap_or_else(|e| panic!("units: read {addr:#x}: {e:?}"))
    }

    fn f32_at(&self, addr: u32) -> f32 {
        f32::from_bits(self.u32_at(addr))
    }

    /// `[[global] + 0x44]`: the data of the datum array `global` points at.
    fn array_data(&self, global: u32) -> u32 {
        self.u32_at(self.u32_at(global).wrapping_add(0x44))
    }

    /// A tag's data (`[tags + (datum & ffff) * 16 + 8]`).
    fn tag_data(&self, datum: Datum) -> u32 {
        self.u32_at(self.u32_at(TAGS).wrapping_add((datum.raw() & 0xffff) << 4).wrapping_add(8))
    }

    /// The `T` record of definition `tag` from the typed tag store
    /// (docs/engine/sim-tags/tag-store.md). A tag that is not a `T` stops by name.
    fn record<T: sim_tags::Record>(&self, tag: Datum) -> std::sync::Arc<T> {
        crate::tag_store::record::<T>(&self.cx, tag)
            .unwrap_or_else(|| panic!("units: {:#010x} is not a {} tag", tag.raw(), std::any::type_name::<T>()))
    }

    /// Seat `seat` of the vehicle definition `vehicle`.
    fn vehicle_seat(&self, vehicle: Datum, seat: i16) -> VehiSeats {
        let v = self.record::<Vehi>(vehicle);
        usize::try_from(seat)
            .ok()
            .and_then(|i| v.seats.get(i))
            .cloned()
            .unwrap_or_else(|| panic!("units: vehicle {:#010x} has no seat {seat}", vehicle.raw()))
    }

    /// The three floats the pointer at `global` points at.
    fn vector(&self, global: u32) -> [f32; 3] {
        let at = self.u32_at(global);
        [0, 4, 8].map(|o| self.f32_at(at.wrapping_add(o)))
    }

    /// The unit's body in guest memory.
    fn body(&self, unit: Datum) -> u32 {
        let r: &ObjectRecord = self
            .table
            .at_slot_of(unit.raw())
            .unwrap_or_else(|| panic!("units: a callout names {unit:?}, which no object holds"))
            .1;
        r.body_addr
    }
}

/// Which guest bodies a game's hooks sit on ([`keep_guest_body`]).
static GUEST_BODIES: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// The bit of `point` in [`GUEST_BODIES`]: the two child bodies of the unit
/// update that a hook can still ask to keep.
fn body_bit(point: &points::Point) -> Option<u8> {
    [&points::UNIT_DIALOGUE_UPDATE, &points::UNIT_LIGHT_UPDATE]
        .iter()
        .position(|p| p.base == point.base)
        .map(|i| 1 << i)
}

/// Keeps the guest body of `point` (`UNIT_DIALOGUE_UPDATE` `114c60` or
/// `UNIT_LIGHT_UPDATE` `c50a0`) for a feature whose hook sits on it. The
/// typed unit update runs both children as Rust and never reaches their
/// guest bodies, so the lift prunes them and a hook on one has no original
/// to wrap. A feature that hooks one calls this in its `build`: the lift
/// keeps the body (`calls_guest`), and the typed update runs the guest
/// body through the hook chain instead of its kernel once a feature has
/// asked (the kernel is the port of that body, so a run with no hook on it
/// answers the same either way).
pub fn keep_guest_body(b: &mut Builder, point: &'static points::Point) -> Result<(), hooks::BuildError> {
    let Some(bit) = body_bit(point) else {
        return Err(hooks::BuildError(format!(
            "units: {} is not a guest body the typed unit update can keep for a hook",
            point.name
        )));
    };
    b.calls_guest(point);
    GUEST_BODIES.fetch_or(bit, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

/// The parameter block `114c60` hands `1891d0`: the flags (`[body+8]`), the
/// speaker (`[body+0x10]`), `1.0`, and the address of the dialogue record
/// (`body+0x18`). `0x1890c0` reads `+8` as the scale and `+0xc` as the
/// pointer it stores in the sound record's `+0x54`, which `189fe0` follows.
fn dialogue_block(flags: u32, speaker: u32, one: u32, record: u32) -> [u32; 4] {
    [flags, speaker, one, record]
}

/// What a registered grenade step reaches: the game's store, and the
/// globals' grenade table ([`sim_tags::grenade::Grenades`]) read from the
/// loaded map's tag index.
impl sim_objects::grenade_steps::GrenadeStepHost for UnitCalls {
    fn store(&mut self, kind: u16) -> Option<&mut dyn sim_world::Store> {
        self.stores.get_or_insert_with(sim_objects::steps::take_stores).get(kind)
    }

    fn grenades(&mut self) -> Option<std::sync::Arc<sim_tags::grenade::Grenades>> {
        if self.grenades.is_none() {
            let at = self.globals_at();
            let read = sim_tags::grenade::Grenades::read(&crate::tag_store::CxTags(self.cx.clone()), at);
            self.grenades = Some(match read {
                Ok(g) => g.map(std::sync::Arc::new),
                Err(e) => logging::gap!(None, "grenades: the globals' grenade table does not read: {e:?}"),
            });
        }
        self.grenades.clone().flatten()
    }
}

impl UnitHost for UnitCalls {
    fn table(&self) -> &ObjectTable {
        &self.table
    }
    fn table_mut(&mut self) -> &mut ObjectTable {
        &mut self.table
    }

    fn grenade_format(&self) -> sim_tags::formats::TagFormat {
        use sim_tags::formats::TagFormat;
        *self.format.get_or_init(|| {
            // With no grenade step registered every match is Halo 2's: the
            // tag index is not walked for a format nobody claims.
            let at = self.globals_at();
            if at == 0 || sim_objects::grenade_steps::registered().is_empty() {
                return TagFormat::Halo2;
            }
            sim_tags::TagBytes::format_at(&crate::tag_store::CxTags(self.cx.clone()), at)
        })
    }
    fn grenade_host(&mut self) -> Option<&mut dyn sim_objects::grenade_steps::GrenadeStepHost> {
        Some(self)
    }
    async fn dialogue_guest(&mut self, unit: Datum) -> bool {
        self.guest_body(&points::UNIT_DIALOGUE_UPDATE, "dialogue update 114c60", unit).await
    }
    async fn light_guest(&mut self, unit: Datum) -> bool {
        self.guest_body(&points::UNIT_LIGHT_UPDATE, "integrated light c50a0", unit).await
    }
    async fn equipment_use(&mut self, unit: Datum) {
        if sim_objects::equipment_steps::registered().is_empty() {
            return;
        }
        // The arena and the stores go back before the guest makes the item.
        self.flush();
        if let Some(stores) = self.stores.take() {
            sim_objects::steps::put_stores(stores);
        }
        crate::sim_equipment::use_held(&self.cx, unit.raw(), 0).await;
        self.reload();
    }

    fn tick_seconds(&self) -> f32 {
        self.f32_at(self.u32_at(TIME).wrapping_add(4))
    }
    fn tick_rate(&self) -> i16 {
        self.u16_at(self.u32_at(TIME).wrapping_add(2)) as i16
    }
    fn assassins(&self) -> bool {
        // The campaign, or the gate a Firefight host answers for the skull,
        // and the skull's byte on.
        engine::skull_gate::passes(self.u32_at(self.u32_at(GAME).wrapping_add(8)), ASSASSINS)
            && self.u8_at(SKULLS + 2) != 0
    }
    fn player_team(&self, player: Datum) -> i16 {
        let at = self.array_data(PLAYERS).wrapping_add((player.raw() & 0xffff).wrapping_mul(0x21c));
        i16::from(self.u8_at(at.wrapping_add(0xc0)) as i8)
    }
    fn actor_team(&self, actor: Datum) -> i16 {
        let at = self.array_data(ACTORS).wrapping_add((actor.raw() & 0xffff).wrapping_mul(0x888));
        self.u16_at(at.wrapping_add(0x24)) as i16
    }
    fn seat_is_primary(&self, vehicle: Datum, seat: i16) -> bool {
        (self.seat_flags(vehicle, seat) >> 0xb) & 1 != 0
    }
    fn seat_flags(&self, vehicle: Datum, seat: i16) -> u32 {
        self.vehicle_seat(vehicle, seat).flags
    }
    fn link_names(&self) -> [u32; 5] {
        std::array::from_fn(|n| self.u32_at(LINK_NAMES + 4 * n as u32))
    }
    fn ramp_limits(&self) -> (f32, f32) {
        (self.f32_at(RAMP_SHORT), self.f32_at(RAMP_LONG))
    }
    fn landing_seconds(&self) -> f32 {
        self.f32_at(LANDING_SECONDS)
    }
    fn link_phase_scales(&self) -> (f32, f32) {
        (self.f32_at(PHASE_TIME), self.f32_at(PHASE_RATE))
    }
    fn stance_names(&self) -> (u32, u32) {
        (self.u32_at(STANCE_NAMES.0), self.u32_at(STANCE_NAMES.1))
    }
    fn weapon_def_flags(&self, def: Datum) -> u32 {
        self.record::<Weap>(def).weapon_flags
    }
    fn delay_effect(&self) -> Datum {
        let record = self.u32_at(self.u32_at(DELAY_GLOBAL).wrapping_add(0x144));
        if record == 0 {
            return Datum::NONE;
        }
        Datum(self.u32_at(record.wrapping_add(0x48)))
    }
    fn camo_blend_rate(&self) -> f32 {
        self.f32_at(CAMO_BLEND_RATE)
    }
    fn camo_event_flags(&self) -> u32 {
        self.u32_at(CAMO_EVENT_FLAGS)
    }
    fn campaign(&self) -> bool {
        self.game_mode() == 1
    }
    fn tag_path(&self, def: Datum) -> Option<String> {
        crate::tag_names::path_of(def.raw())
    }
    fn turret_ammo(&self, vehicle: Datum) -> sim_objects::detach_rules::Ammo {
        // The turret's first weapon: the first magazine's rounds are the
        // words at body `+0x22c` (loaded) and `+0x22a` (reserve), the weapon
        // part's `0x100` and `0xfe`.
        let weapon = self
            .table
            .at_slot_of(vehicle.raw())
            .map_or(Datum::NONE, |(_, r)| r.unit_field(UnitPart::WEAPONS)[0]);
        self.table.at_slot_of(weapon.raw()).map_or_else(Default::default, |(_, r)| sim_objects::detach_rules::Ammo {
            loaded: r.weapon_at::<u16>(0x100),
            reserve: r.weapon_at::<u16>(0xfe),
        })
    }
    async fn exit_request(&mut self, unit: Datum) {
        self.callout("unit exit request e68c0", GuestCall::new(STATE_SET).ecx(EXIT_VEHICLE).args([unit.raw()])).await;
    }
    async fn detach_apply(&mut self, unit: Datum, vehicle: Datum, detach: &sim_objects::detach_rules::Detach) {
        // The same calls `sim.give` and `world.object.delete` make
        // (`agent::sim::calls`, "Give"): the weapon's tag first, so a map
        // without it leaves the player in the turret, named.
        let Some(tag) = crate::tag_names::datum_of(&detach.weapon, *b"weap") else {
            logging::gap!((), "detach: the map has no weapon {} to give for the turret {vehicle:?}", detach.weapon);
            return;
        };
        self.callout("unit seat exit e3700", GuestCall::new(SEAT_EXIT).eax(unit.raw())).await;
        self.callout("object delete b8540", GuestCall::new(OBJECT_DELETE).args([vehicle.raw()])).await;
        let s = Scratch::new(&self.cx, PLACEMENT_SIZE);
        let place = s.below(GuestCall::new(PLACEMENT_NEW).esi(s.at(0)).args([tag, unit.raw(), 0]));
        self.callout("placement_data_new b7930", place).await;
        let made = self
            .callout("object_new b7b40", s.below(GuestCall::new(OBJECT_NEW).args([s.at(0)])))
            .await
            .eax;
        if made == NONE {
            logging::gap!((), "detach: object_new refused the weapon {}", detach.weapon);
            return;
        }
        let added = self
            .callout("unit_add_weapon cd0c0", GuestCall::new(UNIT_ADD_WEAPON).args([unit.raw(), made, ADD_REPLACE]))
            .await
            .eax
            & 0xff;
        if added == 0 {
            self.callout("object delete b8540", GuestCall::new(OBJECT_DELETE).args([made])).await;
            logging::gap!((), "detach: unit_add_weapon refused the weapon {}", detach.weapon);
            return;
        }
        // The turret's rounds into the new weapon's first magazine.
        if let Some(h) = self.table.handle_at(made as u16) {
            if let Some(r) = self.table.get_mut(h) {
                r.set_weapon_at::<u16>(0x100, detach.ammo.loaded);
                r.set_weapon_at::<u16>(0xfe, detach.ammo.reserve);
            }
        }
        self.flush();
    }
    fn player_flag(&self, player: Datum) -> bool {
        let at = self.array_data(PLAYERS).wrapping_add((player.raw() & 0xffff).wrapping_mul(0x21c));
        self.u8_at(at.wrapping_add(0x88)) == 1
    }
    fn envy(&self) -> bool {
        self.u8_at(SKULLS) != 0
    }
    fn paused(&self) -> bool {
        self.u8_at(self.u32_at(PAUSED)) != 0
    }
    fn light_timer(&self) -> f32 {
        self.f32_at(LIGHT_TIMER)
    }
    fn light_on_scale(&self) -> f32 {
        self.f32_at(LIGHT_ON)
    }
    fn light_off_scale(&self) -> f32 {
        self.f32_at(LIGHT_OFF)
    }
    fn dialogue_scale(&self) -> f32 {
        self.f32_at(DIALOGUE_SCALE)
    }
    fn dialogue_step(&self) -> (f32, f32) {
        (self.f32_at(STEP_LOW), self.f32_at(STEP_HIGH))
    }
    fn unit_unpowered(&self, def: Datum) -> bool {
        (self.record::<Unit>(def).flags >> 0xb) & 1 != 0
    }
    fn powered_seats(&self, def: Datum) -> Vec<f32> {
        self.record::<Unit>(def).powered_seats.iter().map(|s| s.driver_power_rise_time).collect()
    }
    fn game_mode(&self) -> u32 {
        self.u32_at(self.u32_at(GAME).wrapping_add(8))
    }
    fn game_phase(&self) -> u8 {
        self.u8_at(self.u32_at(GAME).wrapping_add(0xc))
    }
    fn vector_a4(&self) -> [f32; 3] {
        self.vector(VECTOR_A4)
    }
    fn vector_a8(&self) -> [f32; 3] {
        self.vector(VECTOR_A8)
    }
    fn rate_scale(&self) -> f32 {
        self.f32_at(RATE_SCALE)
    }
    fn small(&self) -> f32 {
        self.f32_at(SMALL)
    }
    fn player_globals_flag(&self) -> bool {
        self.u8_at(self.u32_at(PLAYER_GLOBALS).wrapping_add(6)) != 0
    }
    fn driver_names(&self) -> (u32, u32) {
        (self.u32_at(DRIVER_NAMES.0), self.u32_at(DRIVER_NAMES.1))
    }
    fn gunner_names(&self) -> (u32, u32) {
        (self.u32_at(GUNNER_NAMES.0), self.u32_at(GUNNER_NAMES.1))
    }
    fn unit_ramp(&self, def: Datum) -> [f32; 4] {
        let data = self.tag_data(def);
        [0x1d4, 0x1d8, 0x1dc, 0x1e0].map(|o| self.f32_at(data.wrapping_add(o)))
    }
    fn node_matrix(&self, parent: Datum, node: i8) -> [f32; 9] {
        // `c4ac2`'s `movsx` sums leave the parent's body, so the floats
        // come from the guest at the address retail computes.
        let p = self
            .table
            .at_slot_of(parent.raw())
            .unwrap_or_else(|| panic!("unit_update::control: handle {:08x} names no live object", parent.raw()))
            .1;
        let at = p
            .body_addr
            .wrapping_add(i32::from(p.field(ObjectCore::NODES_OFFSET)) as u32)
            .wrapping_add((i32::from(node) * 0x34) as u32)
            .wrapping_add(4);
        (0..9).map(|k| self.f32_at(at.wrapping_add(4 * k))).collect::<Vec<_>>().try_into().expect("nine")
    }
    fn game_time(&self) -> u32 {
        self.u32_at(self.u32_at(TIME).wrapping_add(8))
    }
    fn unit_def_flags(&self, def: Datum) -> u32 {
        self.record::<Unit>(def).flags
    }
    fn weapon_idle_lines(&self, def: Datum) -> IdleLines {
        let data = self.tag_data(def);
        IdleLines {
            count: i32::from(self.u16_at(data.wrapping_add(0x1fe)) as i16),
            begin: self.u32_at(data.wrapping_add(0x270)),
            end: self.u32_at(data.wrapping_add(0x278)),
        }
    }
    fn globals_idle_lines(&self) -> IdleLines {
        let block = self.u32_at(self.u32_at(GLOBALS_TAG).wrapping_add(0x134));
        IdleLines {
            count: self.u32_at(block.wrapping_add(0xb8)) as i32,
            begin: self.u32_at(block.wrapping_add(0xc8)),
            end: self.u32_at(block.wrapping_add(0xd0)),
        }
    }
    fn blend_weights(&self, reset: bool) -> (f32, f32) {
        let (a, b) = if reset { BLEND_RESET } else { BLEND };
        (self.f32_at(a), self.f32_at(b))
    }

    async fn injury(&mut self, unit: Datum, word: u16, amount: u32, source: Datum) {
        let g = GuestCall::new(INJURY).eax(unit.raw()).edx(source.raw()).args([u32::from(word), amount, 0, 1]);
        self.callout("unit injury 1c9c80", g).await;
    }
    async fn delay_notice(&mut self, unit: Datum, effect: Datum) {
        // `d6660` fills a 0x80-byte notice (its word at `+0x7c` is all ones
        // first), which `d7b80` runs on the unit.
        let s = Scratch::new(&self.cx, 0x90);
        self.cx
            .write(|m| m.write(s.at(0x7c), &0xffffu16.to_le_bytes()))
            .unwrap_or_else(|e| panic!("units: the notice does not write: {e:?}"));
        let build = s.below(GuestCall::new(NOTICE_BUILD).edx(s.at(0)).args([effect.raw()]));
        self.callout("delay notice build d6660", build).await;
        let run = s.below(GuestCall::new(NOTICE_RUN).args([s.at(0), unit.raw(), NONE, NONE, NONE, 0]));
        self.callout("delay notice run d7b80", run).await;
    }
    async fn weapon_test(&mut self, weapon: Datum) -> bool {
        let r = self.callout("weapon idle test 100880", GuestCall::new(WEAPON_TEST).eax(weapon.raw()).ebx(u32::MAX)).await;
        r.eax as u8 != 0
    }
    async fn friendly_to_player(&mut self, team: i16) -> bool {
        let record = self.u32_at(LOCAL_PLAYER).wrapping_add(0xc4);
        let g = GuestCall::new(FRIENDLY).edx((i32::from(team) as u32).wrapping_add(0x10)).args([record]);
        self.callout("team friendly bfe60", g).await.eax as u8 != 0
    }
    async fn entity_event(&mut self, entity: u32, flags: u32) {
        self.callout("entity event b58c0", GuestCall::new(ENTITY_EVENT).args([entity, flags])).await;
    }
    async fn light_state(&mut self, unit: Datum, state: u16) {
        let body = self.body(unit);
        self.callout("unit state c5890", light_state_call(unit, state, body)).await;
    }
    async fn camo_set(&mut self, unit: Datum, on: bool) {
        self.callout("unit camouflage c5740", GuestCall::new(CAMO_SET).eax(unit.raw()).args([u32::from(on)])).await;
    }
    async fn dialogue_voice(&mut self, unit: Datum, speaker: Datum, at: usize) {
        let record = self.body(unit).wrapping_add(at as u32);
        self.callout("dialogue voice 20b140", GuestCall::new(VOICE).eax(speaker.raw()).args([record, 0])).await;
    }
    async fn dialogue_start(&mut self, unit: Datum, flags: u32, speaker: Datum, at: usize) -> u32 {
        let imm = self.u32_at(DIALOGUE_IMM);
        let one = self.u32_at(ONE);
        let record = self.body(unit).wrapping_add(at as u32);
        let s = Scratch::new(&self.cx, 16);
        self.cx
            .write(|m| {
                let words: Vec<u8> = dialogue_block(flags, speaker.raw(), one, record).iter().flat_map(|w| w.to_le_bytes()).collect();
                m.write(s.at(0), &words)
            })
            .unwrap_or_else(|e| panic!("units: the dialogue record does not write: {e:?}"));
        let g = s.below(GuestCall::new(START).eax(imm).esi(unit.raw()).args([s.at(0)]));
        self.callout("dialogue start 1891d0", g).await.eax
    }
    async fn dialogue_sound_begin(&mut self, unit: Datum, sound: u32, line: u16, at: usize) {
        let record = self.body(unit).wrapping_add(at as u32);
        let g = GuestCall::new(SOUND_BEGIN).eax(sound).args([unit.raw(), u32::from(line), record]);
        self.callout("dialogue sound begin 20d220", g).await;
    }
    async fn dialogue_sound_step(&mut self, unit: Datum, sound: u32, line: u16, at: usize) {
        let record = self.body(unit).wrapping_add(at as u32);
        let g = GuestCall::new(SOUND_STEP).eax(sound).edx(u32::from(line)).args([unit.raw(), record]);
        self.callout("dialogue sound step 20d570", g).await;
    }
    async fn dialogue_sound_end(&mut self, unit: Datum, sound: u32) {
        self.callout("dialogue sound end 20fd50", GuestCall::new(SOUND_END).eax(unit.raw()).ecx(sound)).await;
    }
    async fn state_set(&mut self, unit: Datum, n: u32) {
        self.callout("unit state set e68c0", GuestCall::new(STATE_SET).ecx(n).args([unit.raw()])).await;
    }
    async fn view_test(&mut self, _: Datum) -> bool {
        self.callout("unit view test 138880", GuestCall::new(VIEW_TEST)).await.eax as u8 != 0
    }
    async fn control_call(&mut self, call: unit_update::leaves::ControlCall, unit: Datum, datum: Datum) {
        use unit_update::leaves::ControlCall::{Attach, Bind, Free, Release};
        let (what, g) = match call {
            Release => ("controller release a94b0", GuestCall::new(CONTROL_RELEASE).eax(unit.raw())),
            Attach => ("controller attach a9440", GuestCall::new(CONTROL_ATTACH).eax(unit.raw()).esi(datum.raw())),
            Free => ("controller free a7bc0", GuestCall::new(CONTROL_FREE).edx(unit.raw())),
            Bind => ("controller bind a9500", GuestCall::new(CONTROL_BIND).edi(unit.raw()).ebx(datum.raw())),
        };
        self.callout(what, g).await;
    }
    fn player_datum_valid(&self, datum: Datum) -> bool {
        // `16bae0`: the datum's slot is inside the array, and its salt
        // (the word at the slot, not zero) is the datum's high half.
        let array = self.u32_at(PLAYER_ARRAY);
        let index = datum.raw() & 0xffff;
        if (index as i32) >= self.u32_at(array.wrapping_add(0x38)) as i32 {
            return false;
        }
        let at = self.u32_at(array.wrapping_add(0x24)).wrapping_mul(index).wrapping_add(self.u32_at(array.wrapping_add(0x44)));
        let salt = self.u16_at(at) as i16;
        salt != 0 && i32::from(salt) == (datum.raw() as i32) >> 16
    }
    async fn state_clear(&mut self, unit: Datum, n: u32) {
        self.callout("unit state clear e69c0", GuestCall::new(STATE_CLEAR).ecx(unit.raw()).edi(n)).await;
    }
    async fn state_apply(&mut self, unit: Datum, state: u32, link: u32, seat: u16, flag: bool) {
        let s = Scratch::new(&self.cx, 16);
        let mut bytes = [0u8; 16];
        bytes[0..4].copy_from_slice(&state.to_le_bytes());
        bytes[4..8].copy_from_slice(&link.to_le_bytes());
        bytes[8..10].copy_from_slice(&seat.to_le_bytes());
        bytes[10] = u8::from(flag);
        bytes[11] = 1;
        self.cx
            .write(|m| m.write(s.at(0), &bytes))
            .unwrap_or_else(|e| panic!("units: the state record does not write: {e:?}"));
        let g = s.below(GuestCall::new(STATE_APPLY).eax(unit.raw()).edi(s.at(0)));
        self.callout("unit state apply e6900", g).await;
    }
    async fn object_position(&mut self, object: Datum) -> [f32; 3] {
        let s = Scratch::new(&self.cx, 16);
        let g = s.below(GuestCall::new(OBJECT_POSITION).eax(object.raw()).esi(s.at(0)));
        self.callout("object position b9dd0", g).await;
        std::array::from_fn(|k| self.f32_at(s.at(4 * k as u32)))
    }
    async fn marker_matrix(&mut self, parent: Datum, marker: u32) -> Option<[f32; 13]> {
        // `b8d30` writes the frame at `+0x38` of the block `ebx` points at.
        let s = Scratch::new(&self.cx, 0x80);
        let g = s.below(GuestCall::new(MARKER_MATRIX).ecx(0).ebx(s.at(0)).args([parent.raw(), marker, 1]));
        let found = self.callout("marker matrix b8d30", g).await.eax as u16 != 0;
        found.then(|| std::array::from_fn(|k| self.f32_at(s.at(0x38 + 4 * k as u32))))
    }
    fn control_gains(&self, def: Datum) -> [f32; 5] {
        let u = self.record::<Unit>(def);
        let [a, b, c] = u.acceleration_range;
        [a, b, c, u.action_acceleration_scale, u.attachment_acceleration_scale]
    }
    fn seat_control(&self, vehicle: Datum, seat: i16) -> (u32, [f32; 5]) {
        let s = self.vehicle_seat(vehicle, seat);
        let [a, b, c] = s.acceleration_range;
        (s.seat_marker_name.0, [a, b, c, s.seat_action_acceleration_scale, s.seat_attachment_acceleration_scale])
    }
    async fn seat_facing(&mut self, unit: Datum) {
        // `esi` points at the unit's `desired_facing` in its body.
        let at = self.body(unit).wrapping_add((sim_objects::ObjectCore::SIZE as u32) + UnitPart::DESIRED_FACING.offset);
        self.callout("unit seat facing d0080", GuestCall::new(SEAT_FACING).eax(unit.raw()).esi(at)).await;
    }
    async fn animation_marker(&mut self, graph: Datum, packed: u32, flag: bool) -> i16 {
        let data = self.tag_data(graph);
        let g = GuestCall::new(GRAPH_ELEMENT).edx(data).args([packed]);
        let entry = self.callout("animation element 1daea0", g).await.eax;
        // `1dae20` (kind 0) and `1dae50` (kind 1): the first word of the
        // entry's list (`+0x50`, `+0x4c` of them, four bytes each) that
        // has the kind answers its second half; the end answers -1.
        let kind = if flag { 0 } else { 1 };
        let count = self.u32_at(entry.wrapping_add(0x4c)) as i32;
        let list = self.u32_at(entry.wrapping_add(0x50));
        (0..count.max(0) as u32)
            .map(|n| list.wrapping_add(4 * n))
            .find(|at| self.u16_at(*at) == kind)
            .map_or(-1, |at| self.u16_at(at.wrapping_add(2)) as i16)
    }
    async fn channel_step(&mut self, unit: Datum, up: bool) {
        let r: &ObjectRecord = self
            .table
            .at_slot_of(unit.raw())
            .unwrap_or_else(|| panic!("units: the channel step names {unit:?}, which no object holds"))
            .1;
        let block = r
            .body_addr
            .wrapping_add(i32::from(r.unit_field(UnitPart::CHANNELS_OFFSET)) as u32)
            .wrapping_add(0x88);
        let half = self.u32_at(if up { HALF_B } else { HALF_A });
        let g = GuestCall::new(CHANNEL_STEP).ecx(block).ebx(u32::from(up)).args([half]);
        self.callout(if up { "channel step up 113d60" } else { "channel step down 113d20" }, g).await;
    }
    async fn weapon_ready(&mut self, unit: Datum) -> bool {
        self.callout("unit weapon ready 110ab0", GuestCall::new(WEAPON_READY).args([unit.raw()])).await.eax as u8 != 0
    }
    async fn idle_pose_start(&mut self, unit: Datum, line: u32, fraction: f32) {
        let name = self.u32_at(IDLE_NAME);
        let s = Scratch::new(&self.cx, 16);
        self.cx
            .write(|m| {
                let words: Vec<u8> =
                    [u32::MAX, line, fraction.to_bits(), 0].iter().flat_map(|w| w.to_le_bytes()).collect();
                m.write(s.at(0), &words)
            })
            .unwrap_or_else(|e| panic!("units: the idle record does not write: {e:?}"));
        let g = s.below(GuestCall::new(IDLE_START).eax(name).esi(unit.raw()).edi(s.at(0)));
        self.callout("unit idle pose 189210", g).await;
    }
    async fn weapon_flags(&mut self, weapon: Datum, flags: u16, value: f32) {
        let g = GuestCall::new(WEAPON_FLAGS).args([weapon.raw(), u32::from(flags), value.to_bits()]);
        self.callout("weapon flags 100430", g).await;
    }

    fn aim_rates(&self, def: Datum) -> [f32; 5] {
        let u = self.record::<Unit>(def);
        [
            u.aiming_velocity_maximum,
            u.aiming_acceleration_maximum,
            u.casual_aiming_modifier,
            u.look_speed_limit,
            u.look_acceleration_limit,
        ]
    }
    fn vector_88(&self) -> [f32; 3] {
        self.vector(VECTOR_88)
    }
    fn vector_b0(&self) -> [f32; 3] {
        self.vector(VECTOR_B0)
    }
    fn pi(&self) -> f32 {
        self.f32_at(PI)
    }
    fn turn_factor(&self) -> f32 {
        self.f32_at(TURN_FACTOR)
    }
    fn clamp_threshold(&self) -> f32 {
        self.f32_at(CLAMP_THRESHOLD)
    }
    fn byte_scale(&self) -> f32 {
        self.f32_at(BYTE_SCALE)
    }
    fn aim_constants(&self) -> unit_update::AimConstants {
        unit_update::AimConstants {
            tau: self.f32_at(AIM_TAU),
            wrap_span: self.f32_at(AIM_WRAP_SPAN),
            one: self.f32_at(AIM_ONE),
            neg_one: self.f32_at(AIM_NEG_ONE),
            small: self.f32_at(SMALL),
            hi: self.f32_at(AIM_HI),
            lo: self.f32_at(AIM_LO),
            half: self.f32_at(AIM_HALF),
            two: self.f32_at(AIM_TWO),
            c10: self.f32_at(AIM_C10),
            tiny: self.f32_at(AIM_TINY),
        }
    }
    async fn wake_for_post(&mut self, unit: Datum) {
        self.callout("unit wake for post bba20", GuestCall::new(WAKE_FOR_POST).eax(unit.raw())).await;
    }
}

/// `c6b30 (unit: stack 0) -> al`; `ret 4`.
pub async fn update_entry(cx: Cx) -> EntryResult {
    let unit = Datum(cx.arg(0)?);
    let mut host = UnitCalls::new(cx, unit);
    let did = unit_update::update(&mut host, unit).await;
    host.finish();
    Ok(Ret::new(u32::from(did), 4))
}

/// `c49b0 (unit: stack 0) -> al`; `ret 4`: the control update alone, for the
/// guest callers that remain.
pub async fn control_update_entry(cx: Cx) -> EntryResult {
    let unit = Datum(cx.arg(0)?);
    let mut host = UnitCalls::new(cx, unit);
    let did = unit_update::control(&mut host, unit).await;
    host.finish();
    Ok(Ret::new(u32::from(did), 4))
}

/// `c58f0 (unit: stack 0) -> al`; `ret 4`: the state update alone.
pub async fn state_update_entry(cx: Cx) -> EntryResult {
    let unit = Datum(cx.arg(0)?);
    let mut host = UnitCalls::new(cx, unit);
    let did = unit_update::state(&mut host, unit).await;
    host.finish();
    Ok(Ret::new(u32::from(did), 4))
}

/// `c60c0 (unit: stack 0) -> al`; `ret 4`: the movement alone, for the
/// guest callers that remain.
pub async fn movement_entry(cx: Cx) -> EntryResult {
    let unit = Datum(cx.arg(0)?);
    let mut host = UnitCalls::new(cx, unit);
    let did = unit_update::movement(&mut host, unit).await;
    host.finish();
    Ok(Ret::new(u32::from(did), 4))
}

/// The guest functions the typed update calls out to: the wake, the graph's
/// element, the animation step and the delay's notice. (The other
/// callouts' targets are declared by the engine's lists.)
pub const GUEST_CALLS: &[u32] = &[
    WAKE_FOR_POST,
    GRAPH_ELEMENT,
    CHANNEL_STEP,
    NOTICE_BUILD,
    NOTICE_RUN,
    CONTROL_RELEASE,
    CONTROL_ATTACH,
    CONTROL_FREE,
    CONTROL_BIND,
    STATE_CLEAR,
    STATE_APPLY,
    OBJECT_POSITION,
    MARKER_MATRIX,
    SEAT_FACING,
    STATE_SET,
    WEAPON_READY,
    WEAPON_FLAGS,
    IDLE_START,
    INJURY,
    WEAPON_TEST,
    FRIENDLY,
    ENTITY_EVENT,
    LIGHT_STATE,
    CAMO_SET,
    VOICE,
    START,
    SOUND_BEGIN,
    SOUND_STEP,
    SOUND_END,
    VIEW_TEST,
    SEAT_EXIT,
    OBJECT_DELETE,
    PLACEMENT_NEW,
    OBJECT_NEW,
    UNIT_ADD_WEAPON,
];

/// Both entries run no guest body, whatever a case: [`REPLACED`]'s guest
/// code is left out of the lift (docs/recompiler/emit/lift-pruning.md).
pub(crate) fn install(b: &mut Builder) {
    b.calls_guest_slice(GUEST_CALLS);
    b.raw()
        .implement_async(&points::UNIT_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(update_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::UNIT_UPDATE_CONTROL, LABEL, |cx| -> EntryFuture { Box::pin(control_update_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::UNIT_UPDATE_STATE, LABEL, |cx| -> EntryFuture { Box::pin(state_update_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::UNIT_MOVEMENT, LABEL, |cx| -> EntryFuture { Box::pin(movement_entry(cx)) })
        .replaces_guest();
    for (addr, name) in REPLACED_LEAVES {
        b.replaces_guest_at(addr, name);
    }
    anim::install(b);
    leaves::install(b);
}

/// `c5890`'s registers: its callers (`c50a0`, `c57a0`) hold the unit in
/// `esi` and its body in `edi`, and it passes both on to `189210`, whose
/// marker lookup `b8d30` reads `esi` as the object.
fn light_state_call(unit: Datum, state: u16, body: u32) -> GuestCall {
    GuestCall::new(LIGHT_STATE).eax(u32::from(state)).esi(unit.raw()).edi(body)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod keep_tests {
    use super::*;

    /// Only the two child bodies a hook can ask to keep have a bit, each its
    /// own; any other point is refused by name.
    #[test]
    fn only_the_dialogue_and_light_bodies_can_be_kept() {
        let dialogue = body_bit(&points::UNIT_DIALOGUE_UPDATE).expect("dialogue");
        let light = body_bit(&points::UNIT_LIGHT_UPDATE).expect("light");
        assert_ne!(dialogue, light);
        assert!(body_bit(&points::UNIT_UPDATE).is_none());
    }
}
