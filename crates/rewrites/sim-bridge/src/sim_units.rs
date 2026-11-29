//! The unit update as typed Rust over typed guest callouts
//! (docs/engine/sim-world-design.md, slice K1): `c6b30` and everything
//! under it that is typed (`sim_objects::unit_update`), replacing the
//! register-level bodies of `engine::sim_objects::{unit, unit_rest,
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
//! | `b9fc0` | `eax` unit, `esi` forward out, `edi` up out | |
//! | `1420f0` | `eax` up, `ecx` forward, `edx` matrix out, `esi` the constant vector | |
//! | `11d000` | `eax` out, `ecx` forward | |
//! | `11f0d0` | `esi` aim, `edi` desired, `ebx` velocity, stack: tick, yaw rate, pitch rate | |
//! | `11ce20` | `ecx`, `edx` the vectors | `xmm0` the angle |
//! | `1201a0` | `eax` the vector, `ecx` the axis | the vector in place |
//! | `bba20` | `eax` unit | |
//! | `d0d20` | `eax` unit | |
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
//! | `d0c10` | `ebx` unit | |
//! | `e68c0` | `ecx` state, stack: unit | |
//! | `d1080` | `eax` unit, stack: `&frame`, `&gains` | `al`; the frame |
//! | `1d9240` | `ecx` the unit's channels block + `0x88`, `bl` up, stack: the half | |
//! | `110ab0` | stack: unit | `al` |
//! | `189210` | `eax` the image's immediate, `esi` unit, `edi` `&{none, line, fraction, 0}` | |
//! | `100430` | stack: weapon, flags, value | |
//! | `138880` | none | `al` |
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
use sim_objects::unit_update::{self, ControlFrame, IdleLines, UnitHost};
use sim_objects::{ObjectCore, ObjectRecord, ObjectTable, UnitPart};

use crate::callouts::{Scratch, call};

pub mod anim;

/// The label of the entry.
pub const LABEL: &str = "units: typed";

/// The points whose register-level bodies this replaces: `c6b30` and the
/// children only it called (`c6740`, `c6810`, `c6990`, `114c60`, `c50a0`,
/// `c5eb0`, `ce0c0`), which the kernel runs typed, the movement `c60c0` and
/// the animation state `111650`. The clamp `cba50` stays a body: the
/// biped's look calls it. All are marked replaced for the prune report.
pub const REPLACED: [&points::Point; 3] =
    [&points::UNIT_UPDATE, &points::UNIT_MOVEMENT, &points::UNIT_ANIMATION_STATE];

const UNIT_FRAME: u32 = 0x000b_9fc0;
const FRAME_MATRIX: u32 = 0x0014_20f0;
const PERPENDICULAR: u32 = 0x0011_d000;
const TURN: u32 = 0x0011_f0d0;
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
const ANGLE: u32 = 0x0011_ce20;
const PROJECT: u32 = 0x0012_01a0;
const WAKE_FOR_POST: u32 = 0x000b_ba20;
const VECTOR_88: u32 = 0x0046_8788;
const VECTOR_B0: u32 = 0x0046_87b0;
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
const CONTROL_BEGIN: u32 = 0x000d_0c10;
const STATE_SET: u32 = 0x000e_68c0;
const CONTROL_FRAME: u32 = 0x000d_1080;
const VIEW_TEST: u32 = 0x0013_8880;
const CONTROL_READ: u32 = 0x000d_0d20;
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
                return Self { cx, table, unit };
            }
        }
        let table = cx
            .read(|m| ObjectTable::import(m))
            .unwrap_or_else(|e| panic!("units: the objects array does not import: {e:?}"))
            .unwrap_or_else(|| panic!("units: the update ran with no objects array"));
        Self { cx, table, unit }
    }

    /// The entry's end: the changed slots go back to the arena and the
    /// table is kept for the next entry.
    pub fn finish(mut self) {
        self.flush();
        *HELD.lock().unwrap_or_else(|e| e.into_inner()) = Some(self.table);
    }

    /// The changed slots go back to the arena.
    pub fn flush(&mut self) {
        let dirty = self.table.dirty_slots();
        if dirty.is_empty() {
            return;
        }
        self.cx
            .write(|m| self.table.scatter_slots(m, &dirty))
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

    /// One awaited guest call: the table goes out before it and comes back
    /// after it.
    async fn callout(&mut self, what: &str, g: GuestCall) -> guest_layout::entry::Regs {
        self.flush();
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

    /// The three floats the pointer at `global` points at.
    fn vector(&self, global: u32) -> [f32; 3] {
        let at = self.u32_at(global);
        [0, 4, 8].map(|o| self.f32_at(at.wrapping_add(o)))
    }

    /// Three floats at `addr`.
    fn floats(&self, addr: u32) -> [f32; 3] {
        [0, 4, 8].map(|o| self.f32_at(addr.wrapping_add(o)))
    }

    /// Writes the floats `v` at `addr` (a scratch block).
    fn put(&mut self, addr: u32, v: &[f32]) {
        let bytes: Vec<u8> = v.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.cx
            .write(|m| m.write(addr, &bytes))
            .unwrap_or_else(|e| panic!("units: the scratch vector at {addr:#x} does not write: {e:?}"));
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

/// The parameter block `114c60` hands `1891d0`: the flags (`[body+8]`), the
/// speaker (`[body+0x10]`), `1.0`, and the address of the dialogue record
/// (`body+0x18`). `0x1890c0` reads `+8` as the scale and `+0xc` as the
/// pointer it stores in the sound record's `+0x54`, which `189fe0` follows.
fn dialogue_block(flags: u32, speaker: u32, one: u32, record: u32) -> [u32; 4] {
    [flags, speaker, one, record]
}

impl UnitHost for UnitCalls {
    fn table(&self) -> &ObjectTable {
        &self.table
    }
    fn table_mut(&mut self) -> &mut ObjectTable {
        &mut self.table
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
        let seats = self.u32_at(self.tag_data(vehicle).wrapping_add(0x1cc));
        let at = seats.wrapping_add((i32::from(seat) as u32).wrapping_mul(0xb0));
        self.u32_at(at)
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
        self.u32_at(self.tag_data(def).wrapping_add(0x12c))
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
        (self.u32_at(self.tag_data(def).wrapping_add(0xbc)) >> 0xb) & 1 != 0
    }
    fn powered_seats(&self, def: Datum) -> Vec<f32> {
        let data = self.tag_data(def);
        let count = self.u32_at(data.wrapping_add(0x1b8)) as i32;
        let at = self.u32_at(data.wrapping_add(0x1bc));
        (0..count.max(0) as u32).map(|n| self.f32_at(at.wrapping_add(n * 8))).collect()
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
        self.u32_at(self.tag_data(def).wrapping_add(0xbc))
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
    async fn control_begin(&mut self, unit: Datum) {
        self.callout("unit control d0c10", GuestCall::new(CONTROL_BEGIN).ebx(unit.raw())).await;
    }
    async fn state_set(&mut self, unit: Datum, n: u32) {
        self.callout("unit state set e68c0", GuestCall::new(STATE_SET).ecx(n).args([unit.raw()])).await;
    }
    async fn control_frame(&mut self, unit: Datum) -> Option<ControlFrame> {
        // `d1080` fills the gains and limits (five floats) and, right
        // after them, the frame (thirteen), as the retail frame has them.
        let s = Scratch::new(&self.cx, 0x50);
        let (gains, frame) = (s.at(0), s.at(0x14));
        let g = s.below(GuestCall::new(CONTROL_FRAME).eax(unit.raw()).args([frame, gains]));
        let found = self.callout("unit control frame d1080", g).await.eax as u8 != 0;
        if !found {
            return None;
        }
        let f = |at: u32| self.f32_at(at);
        let vec = |at: u32| [f(at), f(at + 4), f(at + 8)];
        Some(ControlFrame {
            scale: f(frame),
            axes: [vec(frame + 4), vec(frame + 0x10), vec(frame + 0x1c)],
            position: vec(frame + 0x28),
            gains: vec(gains),
            limits: [f(gains + 0xc), f(gains + 0x10)],
        })
    }
    async fn view_test(&mut self, _: Datum) -> bool {
        self.callout("unit view test 138880", GuestCall::new(VIEW_TEST)).await.eax as u8 != 0
    }
    async fn control_read(&mut self, unit: Datum) {
        self.callout("unit control read d0d20", GuestCall::new(CONTROL_READ).eax(unit.raw())).await;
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
        let at = self.tag_data(def);
        [0x144, 0x148, 0x14c, 0x150, 0x154].map(|o| self.f32_at(at.wrapping_add(o)))
    }
    fn vector_88(&self) -> [f32; 3] {
        self.vector(VECTOR_88)
    }
    fn clamp_threshold(&self) -> f32 {
        self.f32_at(CLAMP_THRESHOLD)
    }
    fn byte_scale(&self) -> f32 {
        self.f32_at(BYTE_SCALE)
    }
    async fn unit_frame(&mut self, unit: Datum) -> ([f32; 3], [f32; 3]) {
        let s = Scratch::new(&self.cx, 32);
        let g = s.below(GuestCall::new(UNIT_FRAME).eax(unit.raw()).esi(s.at(0)).edi(s.at(16)));
        self.callout("unit frame b9fc0", g).await;
        (self.floats(s.at(0)), self.floats(s.at(16)))
    }
    async fn frame_matrix(&mut self, up: [f32; 3], forward: [f32; 3]) -> [f32; 13] {
        let s = Scratch::new(&self.cx, 0x60);
        self.put(s.at(0), &up);
        self.put(s.at(16), &forward);
        let constant = self.u32_at(VECTOR_88);
        let g = s.below(GuestCall::new(FRAME_MATRIX).eax(s.at(0)).ecx(s.at(16)).edx(s.at(32)).esi(constant));
        self.callout("unit frame matrix 1420f0", g).await;
        let mut m = [0.0f32; 13];
        for (i, w) in m.iter_mut().enumerate() {
            *w = self.f32_at(s.at(32 + 4 * i as u32));
        }
        m
    }
    async fn perpendicular(&mut self, forward: [f32; 3]) -> [f32; 3] {
        let s = Scratch::new(&self.cx, 32);
        self.put(s.at(0), &forward);
        let g = s.below(GuestCall::new(PERPENDICULAR).eax(s.at(16)).ecx(s.at(0)));
        self.callout("unit perpendicular 11d000", g).await;
        self.floats(s.at(16))
    }
    async fn turn(&mut self, unit: Datum, look: bool, tick: f32, yaw: f32, pitch: f32) {
        let body = self.body(unit);
        let (desired, current, velocity) = if look { (0x180, 0x18c, 0x198) } else { (0x15c, 0x168, 0x174) };
        let g = GuestCall::new(TURN)
            .esi(body.wrapping_add(current))
            .edi(body.wrapping_add(desired))
            .ebx(body.wrapping_add(velocity))
            .args([tick.to_bits(), yaw.to_bits(), pitch.to_bits()]);
        self.callout("unit turn 11f0d0", g).await;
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
    async fn angle(&mut self, a: [f32; 3], b: [f32; 3]) -> f32 {
        let s = Scratch::new(&self.cx, 32);
        self.put(s.at(0), &a);
        self.put(s.at(16), &b);
        let g = s.below(GuestCall::new(ANGLE).ecx(s.at(0)).edx(s.at(16)));
        f32::from_bits(self.callout("unit angle 11ce20", g).await.xmm0 as u32)
    }
    async fn project(&mut self, v: [f32; 3]) -> [f32; 3] {
        let s = Scratch::new(&self.cx, 16);
        self.put(s.at(0), &v);
        let axis = self.u32_at(VECTOR_B0);
        let g = s.below(GuestCall::new(PROJECT).eax(s.at(0)).ecx(axis));
        let regs = self.callout("unit projection 1201a0", g).await;
        assert_eq!(regs.eax, s.at(0), "units: 1201a0 answered a vector other than the one it projects in place");
        self.floats(s.at(0))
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

/// `c60c0 (unit: stack 0) -> al`; `ret 4`: the movement alone, for the
/// guest callers that remain.
pub async fn movement_entry(cx: Cx) -> EntryResult {
    let unit = Datum(cx.arg(0)?);
    let mut host = UnitCalls::new(cx, unit);
    let did = unit_update::movement(&mut host, unit).await;
    host.finish();
    Ok(Ret::new(u32::from(did), 4))
}

/// The guest functions the typed movement calls out to: the unit's frame, the matrix, the perpendicular, the world turn, the
/// angle, the projection and the wake. (The other callouts' targets are
/// declared by the engine's lists.)
pub const GUEST_CALLS: &[u32] = &[
    GRAPH_ELEMENT,
    CHANNEL_STEP,
    NOTICE_BUILD,
    NOTICE_RUN,
    UNIT_FRAME,
    FRAME_MATRIX,
    PERPENDICULAR,
    TURN,
    ANGLE,
    PROJECT,
    WAKE_FOR_POST,
];

/// Both entries run no guest body, whatever a case: [`REPLACED`]'s guest
/// code is left out of the lift (docs/lifter/lift-pruning.md).
pub(crate) fn install(b: &mut Builder) {
    b.calls_guest_slice(GUEST_CALLS);
    b.raw()
        .implement_async(&points::UNIT_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(update_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::UNIT_MOVEMENT, LABEL, |cx| -> EntryFuture { Box::pin(movement_entry(cx)) })
        .replaces_guest();
    anim::install(b);
}

/// `c5890`'s registers: its callers (`c50a0`, `c57a0`) hold the unit in
/// `esi` and its body in `edi`, and it passes both on to `189210`, whose
/// marker lookup `b8d30` reads `esi` as the object.
fn light_state_call(unit: Datum, state: u16, body: u32) -> GuestCall {
    GuestCall::new(LIGHT_STATE).eax(u32::from(state)).esi(unit.raw()).edi(body)
}

#[cfg(test)]
mod tests;
