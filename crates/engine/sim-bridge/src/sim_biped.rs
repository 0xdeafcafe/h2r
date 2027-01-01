//! The biped update's typed systems as entries (docs/engine/
//! sim-world-design.md, slice K3): the live [`BipedCalls`] host over the
//! entry's `Cx` and one entry per replaced point. The kernels are in
//! `sim_objects::biped`; each reads and writes the guest's memory in place
//! and awaits the guest functions it still needs, which the tables below
//! state with the registers each reads (all others dead).
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `e6830` | stack: object, `ret 4` | `al` did something |
//! | `e68c0` | `ecx` action, stack: object, `ret 4` | |
//! | `e2d80` | stack: object, `ret 4` | `al` |
//! | `e45e0` | `esi` object | |
//! | `e4c50` | `edi` object | |
//! | `de190` | `eax` object | |
//! | `dd990` | stack: object, `ret 4` | |
//! | `dd360` | stack: object, `ret 4` | `al` |
//!
//! `dd990` keeps its locals (the output block, the physics record) in guest
//! frames below the entry's `ESP` ([`BipedHost::frame`]), or, when the type
//! post update `108cd0` runs it as Rust, below the `ESP` that dispatcher's
//! call gives it ([`BipedCalls::nested`]); every call it makes lies below
//! them. Its landing update takes the speed in `xmm2`,
//! which no entry sees: only the post update calls it, so the kernel is
//! called with the float the post update holds.
//!
//! | Callee | In | Out |
//! |---|---|---|
//! | an action callback | `eax` callback, `ecx` object, stack: object, index | `al` |
//! | an action handler | stack: object, `&request` (eight words) | `al`; the request |
//! | `1e54d0` | `edi` the body's `+3dc`, stack: state | |
//! | `10f430` | `eax` 2, stack: object, four names, 0, 0 | |
//! | `bfa40` | `eax` object, stack: 0 | |
//! | `ba1d0` | `eax` object, `ecx` `&frame`, stack: 0 | the frame |
//! | `1c6d00` | `ecx` channel, `edi` `&out`, stack: `&yaw` | the out vector |
//! | `e4d90` | `edx` 2 (a registered step's contact point for its contact effect), stack: object, kind, float | |  (a kernel, [`sim_objects::biped::impact`]; its `188180` too)
//! | the marker transforms | `eax` body, `ebx` `&buffer`, `cl` 0, `esi` matrices, stack: object, name, 1 | `ax`; the buffer |
//! | `cba50` | `eax` object, stack: `&aim`, 0 | the aim |
//! | `25aad0` | `eax` actor, `edx` actors' data, `ecx` `&rate`, stack: `&rate` | the rate |
//! | `e4770` | `edi` object, `esi` body, stack: object | `al` |
//! | `badc0` | `eax` contact, stack: -1 | `eax` |
//! | `1c9c00` | `eax` contact | |
//! | `1fb6f0` | stack: object | `al` |
//! | `14cad0` | `ebx` the new unit, stack: player (bump possession only) | |
//! | `baf80` | `ecx` object | `eax` the root |
//! | `1ec500` | `edi`, `esi` object | `al` |
//! | `d6660` | `edx` `&packet`, stack: effect | the packet |
//! | `d66d0` | stack: object, `&packet + 8` | |
//! | `d7b80` | `eax` packet, `ecx` from packet setup, `esi` object (caller `dda82`), stack: `&packet`, object, -1, -1, -1, 0 | |
//! | `b7740` | `eax` object, `ecx` `&linear`, `edi` 0, stack: 0 | |
//! | `1c4b00` | `eax` object, `ebx` `&velocity`, stack: 0, 1 | the velocity |
//! | `b9b90` | `edx` 0, stack: object | |
//! | `b7360` | `eax` object | |
//! | `bba20` | `eax` object | |
//! | `1d1c10` | `esi` component, `edi` object | `al` |
//! | `b9dd0` | `eax` object, `esi` `&out` | the out words |
//! | `1e5a60` | `eax` `&record`, `ecx` `&out`, `ebx` `&body[+3dc]` | the out block |
//! | `1efb40` | `esi` `&buffer`, `edi` key, stack: object | `al` |
//! | `1efd80` | stack: `&buffer`, key | `eax` the shape |
//! | `1cfdf0` | `edx`, `esi` component, `xmm2` speed | `al` |
//! | `1201a0` | `eax` `&vector`, `ecx` basis | the vector |
//! | `1e20b0` | `eax` actor | `xmm0` |
//! | `1697c0` | stack: flags, `&start`, `&delta`, -1, -1, `&out` | `al`; the record |
//! | `114b60` | `eax` -1, `edx` e, stack: object, d, 0 | |
//! | `ba160` | `eax` object, stack: `&out` | the out block |
//! | `1e68a0` | `eax` `&record`, `ecx` `&body[+3dc]`, `bl`, ten stack words | the record |
//! | `1d0870` | `eax` index, `ecx` component record, `edi` `&out` | the out words |
//! | `e3380`, `e3700` | kernels: `sim_objects::biped::seat`, their callees in `callees` | |
//! | `b8540` | stack: object (a registered step's removal) | |
//! | `30bf0` | `eax` `&vector` | the vector, `xmm0` its length |
//! | `e01d0` | stack: object, `&record` | `al` |
//! | `dc5c0` | stack: object, `&out` | the out block |
//! | `1e5af0` | `eax` `&out`, `ecx` up, `edx` state, stack: forward | the out block |
//! | `1cd6c0` | `eax` object, `ebx` part, `esi` `&vector`, stack: `&rate` | the vector and the yaw rate |
//! | `e0ef0` | stack: object | `al` |
//! | `1cd070` | `eax` name, `ecx` block, stack: three request words, flags, `3f` | `al` |
//! | `113740` | `eax` object | |
//! | `1cc0a0` | `esi` block | `al` |
//! | `ba350` | `esi` object, stack: rate | |
//! | `113410` | stack: object | |
//! | `e3910` | a kernel: `sim_objects::biped::turn` | |
//! | `10f340` | `eax` object, stack: request, name | `al` |
//! | `113e40` | a kernel: `sim_objects::biped::queries::post_state` | `al` |
//! | `b58c0` | stack: entity, flags | |
//! | `111650` | stack: object, `&record` | `al` |
//!
//! `dd360` keeps its record (three words) and its movement output block in a
//! guest frame at retail's offsets ([`BipedHost::frame`]).

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Regs, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::biped::impact;
use sim_objects::biped::{queries, seat, turn};
use sim_objects::biped::state3_step;
use sim_objects::biped::local_pose::{self, Frame, FrameHost, RootArgs};
use sim_objects::biped::{self, BipedHost};
use sim_objects::{BipedPart, ObjectCore, ObjectTable, UnitPart};

use crate::callouts::{Scratch, call};
use crate::object_writes::UpdateObjects;
use crate::sim_damage_appliers::callees::Rt;

mod callees;
#[cfg(test)]
mod callees_tests;
#[cfg(test)]
mod movement_callees_tests;
#[cfg(test)]
mod state1_tests;
#[cfg(test)]
mod impact_tests;
#[cfg(test)]
mod state3_step_tests;
#[cfg(test)]
mod local_pose_tests;
#[cfg(test)]
mod bump_tests;

/// The label of the entries.
pub const LABEL: &str = "biped: typed";

/// The points these replace.
pub const REPLACED: [&points::Point; 9] = [
    &points::UNIT_ACTIONS_UPDATE,
    &points::BIPED_ACTION,
    &points::BIPED_TIMER_UPDATE,
    &points::BIPED_FALL_UPDATE,
    &points::BIPED_ANIMATION_STATE_UPDATE,
    &points::BIPED_LOOK_UPDATE,
    &points::BIPED_POST_UPDATE,
    &points::BIPED_JUMP,
    &points::BIPED_UPDATE,
];

const ENTER_STATE: u32 = 0x001e_54d0;
const ANIMATION_START: u32 = 0x001c_d070;
const CHANNELS_RESET: u32 = 0x0011_3740;
const BLOCK_BUSY: u32 = 0x001c_c0a0;
const ROOT_MOTION: u32 = 0x001c_6d00;
/// `[45dcfc]`: the 30 the guest scales a frame's movement by.
const MOTION_SCALE: u32 = 0x0045_dcfc;
/// A channel's playback rate, `f32`.
const CHANNEL_RATE: u32 = 0x18;
const OBJECT_RATE: u32 = 0x000b_a350;
const CHANNELS_UPDATE: u32 = 0x0011_3410;
const ROOT_FRAME: u32 = 0x000b_dc40;
const INVERT_FRAME: u32 = 0x0014_1590;
const COMPOSE_FRAME: u32 = 0x0014_2a60;
const CROUCH_RATE: u32 = 0x0025_aad0;
const SUPPORT_VELOCITY: u32 = 0x0010_9e00;
const OBJECT_SET_POSITION: u32 = 0x000b_75a0;
const ACTOR_JUMP: u32 = 0x001f_5560;
const CONTACT_ACCEPTS: u32 = 0x000b_adc0;
const CONTACT_NOTICE: u32 = 0x001c_9c00;
const CONTACT_TARGET: u32 = 0x001f_b6f0;
/// `player_set_unit_index`: stdcall `(player)`, `ebx` the new unit, `ret 4` (the bump possession
/// cheat, [`BipedHost::contact_bumped`]).
const PLAYER_SET_UNIT_INDEX: u32 = 0x0014_cad0;
const AI_HOOK: u32 = 0x001e_c500;
const DAMAGE_APPLY: u32 = 0x000d_66d0;
const DAMAGE_SEND: u32 = 0x000d_7b80;
const CLAMP_VELOCITY: u32 = 0x001c_4b00;
/// `1c3770 (object, 0)`: the object's physics body is built again.
const SHAPE_REBUILD: u32 = 0x001c_3770;
const COMPONENT_UPDATE: u32 = 0x001d_1c10;
const PHYSICS_STEP: u32 = 0x001e_5a60;
const SHAPE_FIND: u32 = 0x001e_fb40;
const SHAPE_OF: u32 = 0x001e_fd80;
const LANDING_GATE: u32 = 0x001c_fdf0;
const CONTACT_ORIENT: u32 = 0x0012_01a0;
const ACTOR_SPEED: u32 = 0x001e_20b0;
const STUCK_REPORT: u32 = 0x0011_4b60;
const WORLD_MATRIX: u32 = 0x000b_a160;
const PHYSICS_PREPARE: u32 = 0x001e_68a0;
const BODY_VELOCITY: u32 = 0x001d_0870;
const MOVE_VECTORS: u32 = 0x001e_5af0;
const ANIMATION_READY: u32 = 0x0010_f340;
const ENTITY_EVENT: u32 = 0x000b_58c0;
const NORMALIZE: u32 = 0x0003_0bf0;
const NONE: u32 = u32::MAX;
/// The game globals' falling damage elements (`matg +144`; the block is
/// `+140`), and in an element the datums of the falling damage effect
/// (`+14`, which `dbfb0` reads) and the distance damage effect (`+28`,
/// which `dd990` and `e3700` read): the references at `+10` and `+24`
/// (`tag-defs-data/defs/matg.txt`, `block_140`).
const MATG_FALLING: u32 = 0x144;
const FALLING_DAMAGE: u32 = 0x14;
const DISTANCE_DAMAGE: u32 = 0x28;
/// A damage packet's share (`+54`), which `d6660` sets to 1 and `d9b60`
/// weighs the damage's range against its lower bound by.
const PACKET_SHARE: u32 = 0x54;
/// The unit action (`e68c0`) that takes a unit out of its vehicle, as the
/// biped update's seat timer raises it.
const EXIT_VEHICLE: u32 = 0x1e;
/// The first float of the record `[0x51e9c4]` points to: the world's gravity,
/// in world units a second squared (4.1712594 standard).
const GRAVITY: u32 = 0x0051_e9c4;
/// A player record's movement multiplier (`+0x19c`): Halo 2's per-player
/// speed, which the game variant's speed option scales.
const PLAYER_SPEED: u32 = 0x19c;
/// The game globals' difficulty short.
const GAME_DIFFICULTY: u32 = 0x132;
/// Halo 2's `player_control` block of the `matg` (`+0xf0`: a count and the
/// elements' address) and its `full_speed_multiplier` (`+0x2c` of an
/// element).
const MATG_PLAYER_CONTROL: u32 = 0xf0;
const PLAYER_CONTROL_FULL_SPEED: u32 = 0x2c;
/// The `imm32` of the `push` at `e323d`: the flags of the collision query
/// the ground probe `e30c0` makes down from a biped.
const RAY_FLAGS: u32 = 0x000e_323e;

/// The live host: the World's objects through [`UpdateObjects`], the guest's
/// other memory and guest calls through the entry's `Cx`.
pub struct BipedCalls {
    cx: Cx,
    /// The `ESP` the kernel's frames hang below: the entry's, or for a
    /// kernel run as Rust inside another entry ([`BipedCalls::nested`]) the
    /// `ESP` retail's call gives it.
    top: u32,
    /// The bytes of guest stack the kernel's frames hold below `top`
    /// ([`BipedHost::frame`]).
    held: u32,
    table: UpdateObjects,
    /// The object being updated.
    object: u32,
    /// The game stores a registered step reads, taken from the process the
    /// first time the step asks ([`BipedHost::step_store`]) and given back
    /// before the next callout or at the entry's end.
    stores: Option<sim_objects::steps::HeldStores>,
    /// Whether the collision queries take the objects a placed biped must
    /// not pass ([`BipedHost::step_solid_objects`]).
    solid: bool,
    /// The faces round the biped's spheres, for as long as its step runs.
    gathered: Vec<faces::Gathered>,
}

/// How far past a sphere the faces round it are listed: the rounds of its
/// sweep and the pill's moves in a tick stay inside.
const GATHER_ROOM: f32 = 0.15;
/// The two coordinates a face's corners are laid on, by its axis and side:
/// three words a row, the first two read.
const FACE_AXES: u32 = 0x0044_0b94;

/// The query bit that rejects an object whose body state bit 22 is clear
/// (`0x16b500`'s mask, `sim_collision` `accepts`): bipeds, machines and the
/// like carry it, a vehicle or a crate does not.
const ONLY_IN_WORLD: u32 = 1 << 18;
/// The object types a placed biped is stopped by, as the query's type bits
/// (`1 << (4 + type)`): biped 0, vehicle 1, scenery 6, machine 7, control 8,
/// crate 11, creature 12. Scenery has no Havok body and the step's move is over the structure
/// alone, so a tree or a rock the level's collision does not hold is met
/// here, by its own collision model (as Halo 1's biped is stopped by it).
const SOLID_TYPES: u32 = (1 << 4) | (1 << 5) | (1 << 10) | (1 << 11) | (1 << 12) | (1 << 15) | (1 << 16);

/// Both the ray (1697c0) and volume (16a440) search the base BSP with
/// bit 0, its instances with bit 2 and object lists with bit 3.
const STRUCTURE_AND_INSTANCES: u32 = 1 | 4;
const OBJECT_LISTS: u32 = 8;

/// The ground probe's in-world bit also excludes structure instances
/// without a pathfinding reference (1689b0). A pill must still hit those
/// surfaces, including steep rocks that have no walkable sector. Only
/// the separate object clip adds the placed biped's solid object types.
fn movement_flags(probe: u32, object_clip: bool) -> u32 {
    let flags = probe & !ONLY_IN_WORLD;
    if object_clip {
        // The movement step already placed the pill against the level
        // and static instances. Mixing them into this second sweep both
        // repeats their contacts and can hide the object behind a floor hit.
        (flags & !STRUCTURE_AND_INSTANCES) | OBJECT_LISTS | SOLID_TYPES
    } else {
        flags
    }
}

/// The call at `0xdda82` uses the packet address loaded into EAX at
/// `0xdda7d` and the unit in ESI. ECX carries through from packet setup.
fn damage_send(packet: u32, object: u32, setup_ecx: u32) -> GuestCall {
    GuestCall::new(DAMAGE_SEND).eax(packet).ecx(setup_ecx).esi(object).args([packet, object, NONE, NONE, NONE, 0])
}

/// Each vector occupies a 16-byte slot. Zero the padding and any output
/// record in the same write, before the guest can observe the frame.
fn vector_frame<const BYTES: usize>(vectors: &[[f32; 3]]) -> [u8; BYTES] {
    let mut bytes = [0; BYTES];
    for (i, vector) in vectors.iter().enumerate() {
        let slot = &mut bytes[i * 16..][..16];
        for (word, value) in slot.chunks_exact_mut(4).zip(vector) {
            word.copy_from_slice(&value.to_le_bytes());
        }
    }
    bytes
}

impl BipedCalls {
    /// Derive physical step queries from the ground probe at `e30c0`.
    fn ray_flags(&self) -> u32 {
        movement_flags(self.read32(RAY_FLAGS), self.solid)
    }

    pub fn new(cx: Cx, object: u32) -> Self {
        let top = cx.entry().esp;
        Self::nested(cx, top, object)
    }

    /// A host for a kernel run as Rust inside another entry (the type post
    /// update `108cd0` runs `dd990` so, `sim_object_update`): its frames
    /// below `entry`, the `ESP` retail's call gives it, which lies below the
    /// outer entry's. Every guest call it makes reserves the bytes between
    /// the outer entry's `ESP` and its own frames.
    pub fn nested(cx: Cx, entry: u32, object: u32) -> Self {
        let table = UpdateObjects::new(&cx);
        Self { cx, top: entry, held: 0, table, object, stores: None, solid: false, gathered: Vec::new() }
    }

    /// The lowest byte of the frames this host holds.
    fn base(&self) -> u32 {
        self.top.wrapping_sub(self.held)
    }

    /// The bytes between the entry's `ESP` and `top`: 0 for an entry's own
    /// host, the outer frames for a nested one.
    fn depth(&self) -> u32 {
        self.cx.entry().esp.wrapping_sub(self.top)
    }

    pub fn finish(mut self) {
        self.publish();
    }

    /// A guest call made as the host's own callouts are: the table out
    /// before, back after, below the frames this host holds. The outer
    /// `dd360` differential stubs the kernels this host runs in place
    /// (`e3380`, `e3700`, `e3910`, `113e40`) with it.
    pub async fn guest(&mut self, what: &str, g: GuestCall) -> Regs {
        self.go(what, g).await
    }

    /// A nested damage update needs the movement stores even when the
    /// biped has no dirty slots.
    fn publish(&mut self) {
        if let Some(stores) = self.stores.take() {
            sim_objects::steps::put_stores(stores);
        }
        self.table.publish(&self.cx);
    }

    fn reload(&mut self) {
        self.table.resume(&self.cx);
    }

    /// Run the same collision query for both the contact plane and the
    /// hit source. The result is scratch, read before the next callout.
    async fn cast_step_ray(&mut self, start: [f32; 3], delta: [f32; 3], label: &str) -> Option<u32> {
        let s = self.scratch(0x80);
        self.put(s.at(0), &vector_frame::<0x80>(&[start, delta]));
        let hit = s.at(0x20);
        let args = [self.ray_flags(), s.at(0), s.at(0x10), self.object, self.held_child(), hit];
        let g = s.below(GuestCall::new(points::SIM_COLLISION_QUERY.base).args(args));
        (self.go(label, g).await.eax as u8 != 0).then_some(hit)
    }

    /// The nearest surface from the faces listed once round the biped
    /// ([`faces`]), the list kept for its other spheres and rounds. The outer
    /// `None` when the level has more faces there than the query lists.
    async fn nearest_face(&mut self, center: [f32; 3], reach: f32, direction: [f32; 3]) -> Option<Option<[f32; 3]>> {
        let flags = self.ray_flags();
        let at = match self.gathered.iter().position(|g| g.covers(flags, center, reach)) {
            Some(at) => at,
            None => {
                let mut gathered = self.gather(flags, center, reach + GATHER_ROOM).await;
                if gathered.faces.is_none() {
                    gathered = self.gather(flags, center, reach).await;
                }
                self.gathered.push(gathered);
                self.gathered.len() - 1
            }
        };
        let faces = self.gathered[at].faces.as_deref()?;
        Some(faces::nearest(faces, center, reach, direction))
    }

    /// The volume query `16a440` round a ball: flags, the centre, the
    /// radius, two words it does not use here, the two objects it ignores and
    /// its block.
    async fn gather(&mut self, flags: u32, center: [f32; 3], radius: f32) -> faces::Gathered {
        let s = self.scratch(0x20 + faces::BLOCK);
        let block = s.at(0x20);
        self.put(s.at(0), &vector_frame::<0x20>(&[center]));
        self.put(block, &[0; 2 * faces::COUNTS]);
        let args = [flags, s.at(0), radius.to_bits(), 0, 0, self.object, self.held_child(), block];
        let g = s.below(GuestCall::new(points::COLLISION_VOLUME_QUERY.base).ebx(0).esi(0).edi(0).args(args));
        self.go("biped step faces 16a440", g).await;
        let counts: [usize; faces::COUNTS] = [0, 2, 4].map(|o| usize::from(self.read16(block + o)));
        let object = self.object;
        logging::trace!(target: "biped_faces", "{object:#x}: {counts:?} within {radius} of {center:?}");
        // Its corners and edges are lists of their own, and not read.
        let full = counts[2] >= faces::MOST;
        let read = (!full).then(|| {
            let at = block + faces::FACES_AT;
            let records = self.cx.read(|m| m.bytes(at, counts[2] * faces::FACE));
            records.unwrap_or_else(|e| panic!("biped: read faces at {at:#x}: {e:?}"))
        });
        let axes = |axis: u16, side: u8| {
            let row = FACE_AXES.wrapping_add((u32::from(axis) * 2 + u32::from(side)) * 6);
            (axis < 3 && side < 2).then(|| [row, row + 2].map(|a| usize::from(self.read16(a))))
        };
        let faces = read.map(|r| r.chunks_exact(faces::FACE).filter_map(|r| faces::Face::of(r, axes)).collect());
        faces::Gathered { flags, center, radius, faces }
    }

    /// A link of object `raw`, none when the table holds no such object.
    fn link(&self, raw: u32, field: guest_layout::Off<guest_layout::Datum>) -> u32 {
        self.table.at_slot_of(raw).map_or(NONE, |(_, r)| r.field(field).raw())
    }

    /// The biped's first attached child (the weapon in its hand, which
    /// keeps its collision model), the second object the step's collision
    /// queries ignore (`1697c0` and `16a8e0` take two). A biped's step that
    /// met its own weapon at its side stopped every move into it, so the
    /// biped could not walk.
    fn held_child(&self) -> u32 {
        self.link(self.object, ObjectCore::FIRST_CHILD)
    }

    /// A callout with its frame below the kernel's own frames: the table
    /// goes out before it and comes back after it.
    async fn go(&mut self, what: &str, g: GuestCall) -> Regs {
        self.publish();
        let reserve = g.reserve.max(self.depth().wrapping_add(self.held));
        let regs = call(&self.cx, what, g.reserve(reserve)).await;
        self.reload();
        regs
    }

    /// A kernel over guest memory run in place of a callout: the table goes
    /// out, and the kernel's frame and guest calls go below the frames this
    /// host holds. The caller reloads the table after the kernel.
    fn kernel_rt(&mut self) -> (Rt, u32) {
        self.publish();
        let entry = self.base().wrapping_sub(16);
        (Rt::new(&self.cx, entry), entry)
    }

    /// A block for one callout's pointers, below the kernel's frames.
    fn scratch(&self, bytes: u32) -> Scratch {
        let bytes = bytes.next_multiple_of(16);
        Scratch { base: self.base().wrapping_sub(bytes), bytes: self.depth() + self.held + bytes }
    }

    fn put(&mut self, addr: u32, bytes: &[u8]) {
        self.cx.write(|m| m.write(addr, bytes)).unwrap_or_else(|e| panic!("biped: write {addr:#x}: {e:?}"));
    }

    /// `e4d90` at the definition's marker `slot`: the kernel over guest
    /// memory (`sim_objects::biped::impact`); the table goes out before it
    /// and comes back after it, as for a guest call, and its guest callees
    /// go below the kernel's frames.
    async fn impact(&mut self, slot: u32, object: u32, kind: u32, weight: u32) {
        self.publish();
        let entry = self.base().wrapping_sub(16);
        let mut rt = Rt::new(&self.cx, entry);
        impact::fall_impact(&mut rt, entry, slot, object, kind, weight).await;
        self.reload();
    }

    /// Finish the packet initialized by `d6660`. A scaled landing only
    /// changes the share that `d9b60` applies to the damage range. Keep
    /// the unowned packet and leave its flags clear. On a terminal fall
    /// `dd990` and `e3700` set bit 2, which makes `d7b80` deplete the
    /// victim before applying the damage, and fill the owner via `d66d0`.
    fn prepare_damage(&mut self, s: Scratch, object: u32, share: Option<f32>) -> Option<GuestCall> {
        if let Some(share) = share {
            self.put(s.at(PACKET_SHARE), &share.to_le_bytes());
            return None;
        }
        let word = self.read32(s.at(4)) | 4;
        self.put(s.at(4), &word.to_le_bytes());
        self.put(s.at(0x84), &[1]);
        Some(s.below(GuestCall::new(DAMAGE_APPLY).args([object, s.at(8)])))
    }

    /// Send a scaled landing or the terminal packet of [`BipedHost::damage_packet`].
    async fn damage(&mut self, object: u32, effect: u32, share: Option<f32>) {
        let s = self.scratch(0x88);
        self.put(s.at(0x7c), &0xffffu16.to_le_bytes());
        let g = s.below(GuestCall::new(points::DAMAGE_DATA_INIT.base).edx(s.at(0)).args([effect]));
        let mut regs = self.go("biped damage init d6660", g).await;
        if let Some(g) = self.prepare_damage(s, object, share) {
            regs = self.go("biped damage d66d0", g).await;
        }
        let g = s.below(damage_send(s.at(0), object, regs.ecx));
        self.go("biped damage send d7b80", g).await;
    }

    /// The damage effect at `field` of the game globals' falling damage
    /// element (`[[matg] + 144]`); `None` when the globals have no element
    /// or it names none.
    fn falling_effect(&self, field: u32) -> Option<u32> {
        let matg = self.read32(points::GLOBALS_TAG.base);
        let element = self.read32(matg.wrapping_add(MATG_FALLING));
        if element == 0 {
            return None;
        }
        Some(self.read32(element.wrapping_add(field))).filter(|e| *e != NONE)
    }

    /// Network mode 4 (`[game globals + c]`), where Halo 2 sends no fall
    /// damage, deletes no fallen biped and runs no seat exit (`dd990`; the
    /// biped update's `e3700` and seat timer).
    fn network_mode_4(&self) -> bool {
        self.read8(self.read32(points::GAME_GLOBALS.base).wrapping_add(0xc)) == 4
    }
}

impl BipedCalls {
    /// The thirteen words at guest address `at`.
    fn frame_words(&self, at: u32) -> Frame {
        std::array::from_fn(|i| self.read32(at + 4 * i as u32))
    }

    fn put_frame(&mut self, at: u32, frame: &Frame) {
        let bytes: Vec<u8> = frame.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.put(at, &bytes);
    }
}

impl FrameHost for BipedCalls {
    async fn root_frame(&mut self, a: RootArgs) -> Frame {
        let body = self.body_addr(a.object);
        let s = self.scratch(0x34);
        let g = s.below(
            GuestCall::new(ROOT_FRAME)
                .eax(body.wrapping_add(0x7c))
                .ecx(body.wrapping_add(0x70))
                .ebx(u32::from(a.parent_mirrored))
                .args([body.wrapping_add(0x64), a.scale, a.flags, a.parent, s.at(0)]),
        );
        self.go("biped root frame bdc40", g).await;
        self.frame_words(s.at(0))
    }

    async fn invert_frame(&mut self, m: Frame) -> Frame {
        let s = self.scratch(0x68);
        self.put_frame(s.at(0), &m);
        let g = s.below(GuestCall::new(INVERT_FRAME).ecx(s.at(0)).eax(s.at(0x34)));
        self.go("biped frame inverse 141590", g).await;
        self.frame_words(s.at(0x34))
    }

    async fn compose_frame(&mut self, parent: Frame, child: Frame) -> Frame {
        let s = self.scratch(0x9c);
        self.put_frame(s.at(0), &parent);
        self.put_frame(s.at(0x34), &child);
        let g = s.below(GuestCall::new(COMPOSE_FRAME).ecx(s.at(0)).edx(s.at(0x34)).args([s.at(0x68)]));
        self.go("biped frame compose 142a60", g).await;
        self.frame_words(s.at(0x68))
    }
}

mod faces;
mod surface;

impl BipedHost for BipedCalls {
    fn table(&self) -> &ObjectTable {
        &self.table
    }
    fn table_mut(&mut self) -> &mut ObjectTable {
        &mut self.table
    }
    fn read8(&self, addr: u32) -> u8 {
        self.cx.read(|m| m.u8(addr)).unwrap_or_else(|e| panic!("biped: read {addr:#x}: {e:?}"))
    }
    fn read16(&self, addr: u32) -> u16 {
        self.cx.read(|m| m.u16(addr)).unwrap_or_else(|e| panic!("biped: read {addr:#x}: {e:?}"))
    }
    fn read32(&self, addr: u32) -> u32 {
        self.cx.read(|m| m.u32(addr)).unwrap_or_else(|e| panic!("biped: read {addr:#x}: {e:?}"))
    }
    fn write8(&mut self, addr: u32, v: u8) {
        self.put(addr, &[v]);
    }
    fn write16(&mut self, addr: u32, v: u16) {
        self.put(addr, &v.to_le_bytes());
    }
    fn write32(&mut self, addr: u32, v: u32) {
        self.put(addr, &v.to_le_bytes());
    }

    async fn action_callback(&mut self, callback: u32, object: u32, index: u32) -> bool {
        let g = GuestCall::new(callback).eax(callback).ecx(object).args([object, index]);
        self.go("biped action callback", g).await.eax as u8 != 0
    }
    async fn request_handler(&mut self, handler: u32, object: u32, request: [u32; 8]) -> (u8, u32) {
        let s = self.scratch(32);
        let bytes: Vec<u8> = request.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.put(s.at(0), &bytes);
        let g = s.below(GuestCall::new(handler).args([object, s.at(0)]));
        let regs = self.go("biped action request handler", g).await;
        (regs.eax as u8, self.read32(s.at(0)))
    }
    async fn enter_state(&mut self, object: u32, state: u32) {
        let body = self.body_addr(object).wrapping_add(0x3dc);
        self.go("biped state 1e54d0", GuestCall::new(ENTER_STATE).edi(body).args([state])).await;
    }
    async fn animation_start(&mut self, block: u32, name: u32, args: [u32; 5]) -> u8 {
        self.go("biped animation start 1cd070", GuestCall::new(ANIMATION_START).eax(name).ecx(block).args(args)).await.eax as u8
    }
    async fn channels_reset(&mut self, object: u32) {
        self.go("biped channels reset 113740", GuestCall::new(CHANNELS_RESET).eax(object)).await;
    }
    async fn block_busy(&mut self, block: u32) -> bool {
        self.go("biped block busy 1cc0a0", GuestCall::new(BLOCK_BUSY).esi(block)).await.eax as u8 != 0
    }
    async fn object_rate(&mut self, object: u32, rate: u32) {
        self.go("biped object rate ba350", GuestCall::new(OBJECT_RATE).esi(object).args([rate])).await;
    }
    async fn channels_update(&mut self, object: u32) {
        self.go("biped channels update 113410", GuestCall::new(CHANNELS_UPDATE).args([object])).await;
    }
    async fn timer_unwake(&mut self, object: u32) {
        // `bfa40`: the typed pose unwake; no mask.
        local_pose::local_pose(self, object, 0).await;
    }
    async fn root_velocity(&mut self, object: u32) -> [u32; 3] {
        let s = self.scratch(12);
        self.put(s.at(0), &[0; 12]);
        let g = s.below(GuestCall::new(points::OBJECT_ROOT_VELOCITY.base).eax(object).ecx(s.at(0)).args([0]));
        self.go("biped root velocity ba1d0", g).await;
        [self.read32(s.at(0)), self.read32(s.at(4)), self.read32(s.at(8))]
    }
    async fn fall_impact(&mut self, object: u32, kind: u32, weight: u32) {
        self.impact(2, object, kind, weight).await;
    }
    async fn look_marker(&mut self, object: u32, body: u32, matrices: u32, name: u32, position: [u32; 3]) -> (bool, [u32; 3]) {
        let s = self.scratch(0x70);
        let mut buffer = [0u8; 0x70];
        for (i, w) in position.iter().enumerate() {
            buffer[0x60 + 4 * i..0x64 + 4 * i].copy_from_slice(&w.to_le_bytes());
        }
        self.put(s.at(0), &buffer);
        let g = s.below(
            GuestCall::new(points::SIM_MARKER_TRANSFORMS.base).eax(body).ebx(s.at(0)).ecx(0).esi(matrices).args([object, name, 1]),
        );
        let regs = self.go("biped look marker", g).await;
        let found = regs.eax & 0xffff != 0;
        (found, [self.read32(s.at(0x60)), self.read32(s.at(0x64)), self.read32(s.at(0x68))])
    }
    async fn look_clamp(&mut self, object: u32, aim: [u32; 3]) -> [u32; 3] {
        let s = self.scratch(12);
        let bytes: Vec<u8> = aim.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.put(s.at(0), &bytes);
        let g = s.below(GuestCall::new(points::UNIT_CLAMP_DIRECTION.base).eax(object).args([s.at(0), 0]));
        self.go("biped look clamp cba50", g).await;
        [self.read32(s.at(0)), self.read32(s.at(4)), self.read32(s.at(8))]
    }
    async fn crouch_rate(&mut self, actor: u32, actors: u32, rate: u32) -> u32 {
        let s = self.scratch(4);
        self.put(s.at(0), &rate.to_le_bytes());
        let g = s.below(GuestCall::new(CROUCH_RATE).eax(actor).edx(actors).ecx(s.at(0)).args([s.at(0)]));
        self.go("biped crouch rate 25aad0", g).await;
        self.read32(s.at(0))
    }
    async fn jump(&mut self, object: u32, body: u32) -> bool {
        let g = GuestCall::new(points::BIPED_JUMP.base).edi(object).esi(body).args([object]);
        self.go("biped jump e4770", g).await.eax as u8 != 0
    }
    async fn contact_accepts(&mut self, contact: u32) -> u32 {
        self.go("biped contact test badc0", GuestCall::new(CONTACT_ACCEPTS).eax(contact).args([u32::MAX])).await.eax
    }
    async fn contact_notice(&mut self, object: u32, contact: u32) {
        self.go("biped contact notice 1c9c00", GuestCall::new(CONTACT_NOTICE).eax(contact).edi(object)).await;
    }
    async fn contact_target(&mut self, object: u32) -> bool {
        self.go("biped contact target 1fb6f0", GuestCall::new(CONTACT_TARGET).args([object])).await.eax as u8 != 0
    }
    /// Bump possession (`sim_game::cheats`), as the original's debug build did at `e2fa0`'s bump:
    /// a contact that is a unit (`1 << type & 3`: a biped or a vehicle) no player holds goes to
    /// the bumping biped's player (`14cad0`), and a biped so taken has its own counter set back
    /// as the bumper's is, so it does not bump at once. A bumper no player holds (an actor whose
    /// `1fb6f0` let it count) has no player to give the contact to.
    async fn contact_bumped(&mut self, object: u32, contact: u32, counter: u8) {
        if !sim_game::cheats::active().bump_possession {
            return;
        }
        let player = self.rec(object).unit_field(UnitPart::PLAYER).raw();
        if player == NONE {
            return;
        }
        let Some(kind) = self.table.by_raw(contact).map(|r| r.kind) else { return };
        let is_unit = 1u32.checked_shl(u32::from(kind)).is_some_and(|b| b & 3 != 0);
        if !is_unit || self.rec(contact).unit_field(UnitPart::PLAYER).raw() != NONE {
            return;
        }
        let g = GuestCall::new(PLAYER_SET_UNIT_INDEX).ebx(contact).args([player]);
        self.go("biped bump possession 14cad0", g).await;
        if kind == guest_layout::view::objects::BIPED && self.table.by_raw(contact).is_some() {
            self.rec_mut(contact).set_part_field(BipedPart::CONTACT_COUNTER, counter);
        }
    }
    /// The jetpack and super jump of the tick this update runs in
    /// (`sim_game::cheats`): off outside a cheating tick.
    fn jetpack(&self) -> bool {
        sim_game::cheats::active().jetpack
    }
    fn super_jump(&self) -> bool {
        sim_game::cheats::active().super_jump
    }

    fn frame(&mut self, bytes: u32) -> u32 {
        self.held += bytes.next_multiple_of(16);
        self.base()
    }
    async fn root(&mut self, object: u32) -> u32 {
        self.go("biped root baf80", GuestCall::new(points::OBJECT_ROOT.base).ecx(object)).await.eax
    }
    async fn ai_hook(&mut self, object: u32) -> bool {
        self.go("biped ai hook 1ec500", GuestCall::new(AI_HOOK).edi(object).esi(object)).await.eax as u8 != 0
    }
    async fn damage_packet(&mut self, object: u32, effect: u32) {
        self.damage(object, effect, None).await;
    }
    async fn velocity_at(&mut self, object: u32, out: u32) {
        let g = GuestCall::new(points::OBJECT_ROOT_VELOCITY.base).eax(object).ecx(out).args([0]);
        self.go("biped root velocity ba1d0", g).await;
    }
    async fn set_velocity(&mut self, object: u32, linear: u32) {
        let g = GuestCall::new(points::OBJECT_SET_VELOCITY.base).eax(object).ecx(linear).edi(0).args([0]);
        self.go("biped set velocity b7740", g).await;
    }
    async fn clamp_velocity(&mut self, object: u32, velocity: u32) {
        let g = GuestCall::new(CLAMP_VELOCITY).eax(object).ebx(velocity).args([0, 1]);
        self.go("biped velocity 1c4b00", g).await;
    }
    async fn settle(&mut self, object: u32) {
        let g = GuestCall::new(points::CREATURE_PROBE_REPLICA_PHYSICS.base).edx(0).args([object]);
        self.go("biped settle b9b90", g).await;
    }
    async fn wake(&mut self, object: u32) {
        self.go("biped wake b7360", GuestCall::new(points::OBJECT_WAKE.base).eax(object)).await;
    }
    async fn wake_for_post(&mut self, object: u32) {
        self.go("biped wake for post bba20", GuestCall::new(points::OBJECT_WAKE_FOR_POST.base).eax(object)).await;
    }
    async fn component_update(&mut self, component: u32, object: u32) -> bool {
        let g = GuestCall::new(COMPONENT_UPDATE).esi(component).edi(object);
        self.go("biped component 1d1c10", g).await.eax as u8 != 0
    }
    async fn world_position(&mut self, object: u32, out: u32) {
        let g = GuestCall::new(points::OBJECT_WORLD_POSITION.base).eax(object).esi(out);
        self.go("biped world position b9dd0", g).await;
    }
    async fn physics_step(&mut self, record: u32, out: u32, state: u32) {
        let g = GuestCall::new(PHYSICS_STEP).eax(record).ecx(out).ebx(state);
        self.go("biped physics step 1e5a60", g).await;
    }
    async fn contact_shape(&mut self, object: u32, key: u32) -> Option<u32> {
        let s = self.scratch(0x20);
        let g = s.below(GuestCall::new(SHAPE_FIND).esi(s.at(0)).edi(key).args([object]));
        if self.go("biped contact shape 1efb40", g).await.eax as u8 == 0 {
            return None;
        }
        let g = s.below(GuestCall::new(SHAPE_OF).args([s.at(0), key]));
        Some(self.go("biped contact shape 1efd80", g).await.eax)
    }
    async fn landing_gate(&mut self, component: u32, speed: u32) -> bool {
        let g = GuestCall::new(LANDING_GATE).edx(component).esi(component).xmm2(u128::from(speed));
        self.go("biped landing gate 1cfdf0", g).await.eax as u8 != 0
    }
    async fn contact_orient(&mut self, vector: u32, basis: u32) {
        let g = GuestCall::new(CONTACT_ORIENT).eax(vector).ecx(basis);
        self.go("biped contact orient 1201a0", g).await;
    }
    async fn actor_speed(&mut self, actor: u32) -> u32 {
        self.go("biped actor speed 1e20b0", GuestCall::new(ACTOR_SPEED).eax(actor)).await.xmm0 as u32
    }
    async fn collision_query(&mut self, flags: u32, start: u32, delta: u32, out: u32) -> bool {
        let g = GuestCall::new(points::SIM_COLLISION_QUERY.base).args([flags, start, delta, NONE, NONE, out]);
        self.go("biped collision query 1697c0", g).await.eax as u8 != 0
    }
    async fn stuck_report(&mut self, object: u32) {
        let g = GuestCall::new(STUCK_REPORT).eax(NONE).edx(0xe).args([object, 0xd, 0]);
        self.go("biped stuck report 114b60", g).await;
    }
    async fn world_matrix(&mut self, object: u32, out: u32) {
        self.go("biped world matrix ba160", GuestCall::new(WORLD_MATRIX).eax(object).args([out])).await;
    }
    async fn physics_prepare(&mut self, record: u32, state: u32, supported: bool, args: [u32; 10]) {
        let g = GuestCall::new(PHYSICS_PREPARE).eax(record).ecx(state).ebx(u32::from(supported)).args(args);
        self.go("biped physics prepare 1e68a0", g).await;
    }
    async fn body_velocity(&mut self, index: u32, component: u32, out: u32) {
        let g = GuestCall::new(BODY_VELOCITY).eax(index).ecx(component).edi(out);
        self.go("biped body velocity 1d0870", g).await;
    }

    async fn seat_update(&mut self, object: u32) {
        // `e3380`: the kernel over guest memory (`sim_objects::biped::seat`),
        // the table out before and back after, as `e01d0` below.
        let (mut rt, entry) = self.kernel_rt();
        seat::seat_update(&mut rt, entry, object).await;
        self.reload();
    }
    async fn seat_exit(&mut self, object: u32) {
        // `e3700`, as `e3380` above.
        let jetpack = self.jetpack();
        let (mut rt, entry) = self.kernel_rt();
        seat::seat_exit(&mut rt, entry, object, jetpack).await;
        self.reload();
    }
    async fn normalize(&mut self, vector: u32) -> u32 {
        self.go("biped normalize 30bf0", GuestCall::new(NORMALIZE).eax(vector)).await.xmm0 as u32
    }
    async fn facing_update(&mut self, object: u32, record: u32) -> bool {
        // `e01d0`: the kernel over guest memory
        // (`sim_objects::biped::facing_update`), as `e0ef0` below.
        self.publish();
        let entry = self.base().wrapping_sub(16);
        let mut rt = Rt::new(&self.cx, entry);
        let al = sim_objects::biped::facing_update::facing_update(&mut rt, entry, object, record).await;
        self.reload();
        al != 0
    }
    async fn movement_input(&mut self, object: u32, out: u32) {
        // `dc5c0`: the kernel over guest memory
        // (`sim_objects::biped::movement_input`), as `e01d0` above.
        self.publish();
        let entry = self.base().wrapping_sub(16);
        let mut rt = Rt::new(&self.cx, entry);
        sim_objects::biped::movement_input::movement_input(&mut rt, entry, object, out).await;
        self.reload();
    }
    async fn move_vectors(&mut self, out: u32, up: u32, state: u32, forward: u32) {
        let g = GuestCall::new(MOVE_VECTORS).eax(out).ecx(up).edx(state).args([forward]);
        self.go("biped movement vectors 1e5af0", g).await;
    }
    async fn movement_step(&mut self, object: u32, record: u32, out: u32, ids: &sim_objects::biped_leaves::KindIds) -> bool {
        // `e24f0`: the kernel over guest memory
        // (`sim_objects::biped::movement_step`), as `dc5c0` above.
        self.publish();
        let entry = self.base().wrapping_sub(16);
        let mut rt = Rt::new(&self.cx, entry);
        let al = sim_objects::biped::movement_step::movement_step(&mut rt, entry, object, record, out, ids).await;
        self.reload();
        al != 0
    }
    async fn animation_request(&mut self, object: u32, record: u32, out: u32) {
        // The request half of `e24f0`
        // (`sim_objects::biped::movement_step::animation_request`), over
        // guest memory as the kernels above.
        self.publish();
        let entry = self.base().wrapping_sub(16);
        let mut rt = Rt::new(&self.cx, entry);
        sim_objects::biped::movement_step::animation_request(&mut rt, entry, object, record, out).await;
        self.reload();
    }
    async fn state3_step(&mut self, object: u32) -> bool {
        // `e0ef0`: the kernel over guest memory
        // (`sim_objects::biped::state3_step`), the table out before and back
        // after, its guest callees below its frames.
        self.publish();
        let entry = self.base().wrapping_sub(16);
        let mut rt = Rt::new(&self.cx, entry);
        // dd378 loads the object into EDI and dd6b8 pushes that same register.
        let al = state3_step::state3_step(&mut rt, entry, object, object).await;
        self.reload();
        al != 0
    }
    async fn state3_turn(&mut self, object: u32) {
        // `e3910` (`sim_objects::biped::turn`), as `e3380` above.
        let (mut rt, entry) = self.kernel_rt();
        turn::state3_turn(&mut rt, entry, object).await;
        self.reload();
    }
    async fn animation_ready(&mut self, object: u32, request: u32, name: u32) -> bool {
        self.go("biped animation ready 10f340", GuestCall::new(ANIMATION_READY).eax(object).args([request, name])).await.eax as u8 != 0
    }
    async fn post_state(&mut self, object: u32) -> bool {
        // `113e40` (`sim_objects::biped::queries`), as `e3380` above.
        let (mut rt, _) = self.kernel_rt();
        let answer = queries::post_state(&mut rt, object).await;
        self.reload();
        answer
    }
    async fn entity_event(&mut self, entity: u32, flags: u32) {
        self.go("biped entity event b58c0", GuestCall::new(ENTITY_EVENT).args([entity, flags])).await;
    }
    async fn unit_animation(&mut self, object: u32, request: u32) -> bool {
        let g = GuestCall::new(points::UNIT_ANIMATION_STATE.base).args([object, request]);
        self.go("biped unit animation 111650", g).await.eax as u8 != 0
    }

    fn step_store(&mut self, kind: u16) -> Option<&mut dyn sim_world::Store> {
        self.stores.get_or_insert_with(sim_objects::steps::take_stores).get(kind)
    }

    fn step_match_movement(
        &self,
        claims: &dyn Fn(sim_tags::formats::TagFormat) -> bool,
    ) -> Option<sim_objects::steps::MovementTable> {
        sim_objects::movement::table(claims)
    }

    fn step_biped(&mut self, object: u32) -> Option<std::sync::Arc<sim_tags::generated::Bipd>> {
        let definition = self.table.at_slot_of(object)?.1.field(ObjectCore::DEFINITION);
        crate::tag_store::record::<sim_tags::generated::Bipd>(&self.cx, definition)
    }

    fn step_tags(&mut self, f: &mut dyn FnMut(&dyn sim_tags::TagBytes)) -> bool {
        // The loaded map's tags over guest memory, as the vehicle host lends
        // them (`sim_vehicle`).
        self.cx.read(|m| f(&sim_objects::defs::GuestTags(m)));
        true
    }

    fn step_structure(&mut self, f: &mut dyn FnMut(&sim_objects::steps::StructureView<'_>)) -> bool {
        // The active structure, its tables read once per structure
        // (crate::step_structure), as the vehicle host lends it.
        self.cx.read(|m| crate::step_structure::lend(m, f))
    }

    fn step_collides(&self) -> bool {
        // The neutral numbers are named where they matter: a `matg` with no
        // player information (`step_player_info`) and a full-speed
        // multiplier the ramp's timing would change (`ramp_timing_matters`).
        true
    }

    async fn step_ray(&mut self, start: [f32; 3], delta: [f32; 3]) -> Option<biped::step_host::RayHit> {
        // The query `1697c0` over the structure, the objects and the hulls:
        // start and delta at `+0` and `+10`, the hit record (`+4` the
        // fraction, `+28` the plane) at `+20`. The biped is the object it
        // ignores.
        let at = self.cast_step_ray(start, delta, "biped step ray 1697c0").await?;
        let (fraction, normal) = self.cx.read(|m| (m.f32(at + 4), m.vec3(at + 0x28)));
        Some(biped::step_host::RayHit {
            fraction: fraction.unwrap_or_else(|e| panic!("biped: read hit fraction at {at:#x}: {e:?}")),
            normal: normal.unwrap_or_else(|e| panic!("biped: read hit normal at {at:#x}: {e:?}")),
        })
    }

    async fn step_source(&mut self, start: [f32; 3], delta: [f32; 3]) -> Option<biped::step_host::HitSource> {
        // `1697c0` as `step_ray`; the record's word `+0` is 1 for a structure
        // hit and 4 for an object's, whose handle is at `+40`.
        let at = self.cast_step_ray(start, delta, "biped step source 1697c0").await?;
        Some(match self.read32(at) {
            4 => biped::step_host::HitSource::Object(self.read32(at + 0x40)),
            _ => biped::step_host::HitSource::Structure,
        })
    }

    fn step_sweeps(&self) -> bool {
        true
    }

    fn step_solid_objects(&mut self, on: bool) {
        self.solid = on;
    }

    async fn step_surface_near(&mut self, center: [f32; 3], radius: f32, ray_reach: f32, direction: [f32; 3]) -> Option<[f32; 3]> {
        if let Some(found) = self.nearest_face(center, radius, direction).await {
            return found;
        }
        // The sphere contact query `16a8e0` (a guest callout, as the light
        // link's: `entry/live_in/table.rs` has it): flags, the centre, the
        // radius, the object it ignores, none, a point out at `+10` and a
        // distance out at `+1c`. The biped is the object it ignores; the
        // ray's flags are the structure's and the objects'.
        //
        // The point out is not the nearest surface point: it is the mean of
        // the pushed-out centres of the surfaces the volume query found (one
        // a surface the sphere does not reach adds the centre itself,
        // `16b2ff`), so it only says which way the surfaces push. Read as
        // the nearest point, a floor under a sphere read as a ceiling above
        // it and every biped under the Halo 3 model fell through the floor
        // until its top sphere met it (riverworld, lockout). The surface is
        // found by a ray (`1697c0`) from the centre against that push.
        let s = self.scratch(0x20);
        self.put(s.at(0), &vector_frame::<0x20>(&[center]));
        let flags = self.ray_flags();
        let ignore = self.object;
        let held = self.held_child();
        // `16a8e0` saves and restores ebx, esi and edi (sphere_contact.rs):
        // they carry nothing in, and are set so the live-in check sees that.
        let g = s.below(GuestCall::new(points::COLLISION_SPHERE_CONTACT.base).ebx(0).esi(0).edi(0).args([flags, s.at(0), radius.to_bits(), ignore, held, s.at(0x10), s.at(0x1c)]));
        if self.go("biped step sphere 16a8e0", g).await.eax as u8 == 0 {
            return None;
        }
        let at = s.at(0x10);
        let mean = self.cx.read(|m| m.vec3(at)).unwrap_or_else(|e| panic!("biped: read sphere push at {at:#x}: {e:?}"));
        let push = [mean[0] - center[0], mean[1] - center[1], mean[2] - center[2]];
        surface::nearest(center, push, ray_reach, direction, self).await
    }

    async fn step_root_motion(&mut self, object: u32) -> Option<[f32; 3]> {
        // The playing channels' movement data (`1c6d00`); `None`
        // (no animation plays) leaves the step on `WALK_SPEED`.
        biped::step_host::animation_root_motion(self, object).await
    }

    async fn root_sample(&mut self, channel: u32) -> Option<[u32; 3]> {
        // `1c6d00`: the movement data of the channel's clip at its frame,
        // times the channel's rate times 30 (a velocity). `1cbfd0`, the
        // pose's root node difference, does not read it: a converted Halo 3
        // clip keeps its walk in the movement data and its root node in
        // place.
        let s = self.scratch(16);
        self.put(s.at(0), &[0; 16]);
        let g = s.below(GuestCall::new(ROOT_MOTION).ecx(channel).edi(s.at(0)).args([s.at(12)]));
        self.go("biped root motion 1c6d00", g).await;
        let scale = f32::from_bits(self.read32(MOTION_SCALE)) * f32::from_bits(self.read32(channel + CHANNEL_RATE));
        let v = [0, 4, 8].map(|o| f32::from_bits(self.read32(s.at(o))));
        // A paused channel (rate 0) carries no motion.
        Some(v.map(|x| if scale.abs() > 1e-6 { x / scale } else { 0.0 }.to_bits()))
    }

    fn step_gravity(&self) -> Option<f32> {
        Some(f32::from_bits(self.read32(self.read32(GRAVITY))))
    }

    fn step_player_info(&self) -> Option<sim_objects::player_traits::PlayerInfo> {
        let model = sim_objects::movement::physics();
        let layout = sim_objects::steps::registered().for_model(model)?.globals()?;
        let Some(matg) = self.cx.read(|m| crate::tag_store::globals(&sim_objects::defs::GuestTags(m), layout.format)) else {
            logging::gap!(
                (),
                "a registered movement step runs on neutral numbers: the map has no {model} `matg` with player information"
            );
            return None;
        };
        let f = |off: u32| f32::from_bits(self.read32(matg + off));
        let info = sim_objects::player_traits::PlayerInfo {
            run_forward: f(layout.run_forward),
            airborne_acceleration: f(layout.airborne_acceleration),
            stun_movement_penalty: f(layout.stun_movement_penalty),
            stun_jumping_penalty: f(layout.stun_jumping_penalty),
            // Halo 2's `player_control` block (count at `+0xf0`, elements
            // at the word after); its first element's multiplier, retail 1.
            full_speed_multiplier: {
                let (count, block) = (self.read32(matg + MATG_PLAYER_CONTROL), self.read32(matg + MATG_PLAYER_CONTROL + 4));
                let multiplier = (count != 0 && block != 0).then(|| f32::from_bits(self.read32(block + PLAYER_CONTROL_FULL_SPEED)));
                multiplier.filter(|m| m.is_finite() && *m > 0.0).unwrap_or(1.0)
            },
        };
        if ramp_timing_matters(info.full_speed_multiplier) {
            logging::gap!(
                (),
                "the full-speed ramp's timing is not read: a full-speed multiplier of {} is taken as reached (docs/games/h3/bipeds.md, \"The engine host\")",
                info.full_speed_multiplier
            );
        }
        Some(info)
    }

    fn step_difficulty(&self) -> Option<i16> {
        // The game globals' difficulty short `+0x132` (the script
        // builtins' `game_difficulty` reads it, `sim_script::natives::game`).
        let globals = self.read32(points::GAME_GLOBALS.base);
        (globals != 0).then(|| self.read16(globals.wrapping_add(GAME_DIFFICULTY)) as i16).filter(|d| (0..=3).contains(d))
    }

    fn step_tick(&self) -> Option<u32> {
        // The game time record's tick (`+8`), as `sim_melee` reads it.
        let time = self.read32(points::GAME_TIME.base);
        (time != 0).then(|| self.read32(time.wrapping_add(8)))
    }

    fn step_player_traits(&self, player: u32) -> sim_objects::player_traits::PlayerTraits {
        // The game variant's damage, shield and health options through the
        // registered source, and Halo 2's own speed multiplier (the player
        // record's `+0x19c`, which the variant's speed already scales).
        // Gravity is the world's, which the variant already scales.
        let mut traits = self.cx.read(|m| sim_objects::player_traits::variant(m));
        let speed = self.cx.read(|m| -> Option<f32> {
            let array = guest_layout::global::PLAYERS.pointer(m).ok().flatten()?;
            let data = guest_layout::DatumArray::at(array).data(m).ok()?;
            let at = data.wrapping_add((player & 0xffff).wrapping_mul(sim_players::PLAYER_SIZE)).wrapping_add(PLAYER_SPEED);
            m.u32(at).ok().map(f32::from_bits)
        });
        traits.speed = speed.filter(|s| s.is_finite() && *s > 0.0).unwrap_or(1.0);
        traits.gravity = 1.0;
        traits
    }

    async fn step_ground_velocity(&mut self, object: u32) -> Option<[f32; 3]> {
        // Halo 2's support velocity `109e00` (the one the jump reads): the
        // velocity of the object under the feet, when there is one.
        let s = self.scratch(12);
        self.put(s.at(0), &[0; 12]);
        let g = s.below(GuestCall::new(SUPPORT_VELOCITY).args([object, s.at(0), 0]));
        if self.go("biped step ground velocity 109e00", g).await.eax as u8 == 0 {
            return None;
        }
        Some([0, 4, 8].map(|o| f32::from_bits(self.read32(s.at(o)))))
    }

    async fn step_shape_changed(&mut self, object: u32) {
        self.go("biped shape 1c3770", GuestCall::new(SHAPE_REBUILD).args([object, 0])).await;
    }

    async fn step_place(&mut self, object: u32, position: [f32; 3], forward: [f32; 3], up: [f32; 3]) {
        // `object_set_position` `b75a0` (eax the position, ecx the forward,
        // edx the up; stdcall `(object, 0, 0)`), as the teleport calls it: it
        // tells the character physics component of the move.
        let s = self.scratch(0x30);
        self.put(s.at(0), &vector_frame::<0x30>(&[position, forward, up]));
        let g = s.below(GuestCall::new(OBJECT_SET_POSITION).eax(s.at(0)).ecx(s.at(0x10)).edx(s.at(0x20)).args([object, 0, 0]));
        self.go("biped place b75a0", g).await;
    }

    async fn step_request(&mut self, object: u32, request: sim_objects::steps::Request) {
        // Halo 2's own routine for each (docs/games/h3/bipeds.md, "The
        // engine host").
        use sim_objects::steps::Request;
        match request {
            Request::ContactEffect { effect, contact } => {
                // `e4d90`: the foot kind `effect` of the definition's
                // material effects at its marker `contact`, whole.
                self.impact(u32::from(contact), object, u32::from(effect), 1.0f32.to_bits()).await;
            }
            Request::ExitSeat | Request::Eject => {
                if !self.network_mode_4() {
                    let _ = biped::state::action(self, object, EXIT_VEHICLE).await;
                }
            }
            Request::Remove => {
                // `object_delete` marks the object and unlinks it; its slot
                // stays live until the deleted objects are freed, so the
                // rest of the update reads it as retail's `e3700` does (and,
                // as there, not in network mode 4).
                if !self.network_mode_4() {
                    self.go("biped step remove b8540", GuestCall::new(points::OBJECT_DELETE.base).args([object])).await;
                }
            }
            Request::FallingDamage { scale } => {
                if let Some(effect) = self.falling_effect(FALLING_DAMAGE).filter(|_| !self.network_mode_4()) {
                    self.damage(object, effect, Some(scale)).await;
                }
            }
            Request::CheckTerminalFall => {
                // Registered movement replaces airborne_move. Its e3700
                // call checks the final velocity and the unit's immunity.
                if !self.network_mode_4() {
                    self.seat_exit(object).await;
                }
            }
            Request::TerminalDamage => {
                if let Some(effect) = self.falling_effect(DISTANCE_DAMAGE).filter(|_| !self.network_mode_4()) {
                    self.damage(object, effect, None).await;
                }
            }
        }
    }
}

impl biped::jump::JumpHost for BipedCalls {
    async fn support_velocity(&mut self, object: u32, out: u32) -> bool {
        self.go("biped support velocity 109e00", GuestCall::new(SUPPORT_VELOCITY).args([object, out, 0])).await.eax as u8 != 0
    }

    async fn actor_jump(&mut self, actor: u32, velocity: u32) -> bool {
        self.go("biped actor jump 1f5560", GuestCall::new(ACTOR_JUMP).eax(actor).ecx(velocity)).await.eax as u8 != 0
    }
}

/// `e4770 (object: stack 0) -> al`; `ret 4`.
pub async fn jump(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let mut host = BipedCalls::new(cx, object);
    let did = biped::jump::launch(&mut host, object).await;
    host.finish();
    Ok(Ret::new(u32::from(did), 4))
}

/// `e6830 (object: stack 0) -> al`; `ret 4`.
pub async fn actions_update(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let mut host = BipedCalls::new(cx, object);
    let did = biped::actions::actions_update(&mut host, object).await;
    host.finish();
    Ok(Ret::new(u32::from(did), 4))
}

/// `e68c0 (action: ecx, object: stack 0)`; `ret 4`.
pub async fn action(cx: Cx) -> EntryResult {
    let (action, object) = (cx.entry().ecx, cx.arg(0)?);
    let mut host = BipedCalls::new(cx, object);
    let answer = biped::state::action(&mut host, object, action).await;
    host.finish();
    // `e68c0` ends `call e6900; ret 4`: `al` is the handler's answer.
    Ok(Ret::new(u32::from(answer), 4))
}

/// `e2d80 (object: stack 0) -> al`; `ret 4`.
pub async fn timer_update(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let mut host = BipedCalls::new(cx, object);
    let did = biped::state::timer_update(&mut host, object).await;
    host.finish();
    Ok(Ret::new(u32::from(did), 4))
}

/// `e45e0 (object: esi)`.
pub async fn fall_update(cx: Cx) -> EntryResult {
    let object = cx.entry().esi;
    let mut host = BipedCalls::new(cx, object);
    biped::state::fall_update(&mut host, object).await;
    host.finish();
    Ok(Ret::new(0, 0))
}

/// `e4c50 (object: edi)`.
pub async fn animation_state(cx: Cx) -> EntryResult {
    let object = cx.entry().edi;
    let mut host = BipedCalls::new(cx, object);
    biped::state::animation_state(&mut host, object).await;
    host.finish();
    Ok(Ret::new(0, 0))
}

/// The guest functions the kernels call, declared so the lift keeps them.
pub(crate) const CALLS: &[u32] = &[
    ENTER_STATE,
    ANIMATION_START,
    CHANNELS_RESET,
    BLOCK_BUSY,
    ROOT_MOTION,
    OBJECT_RATE,
    CHANNELS_UPDATE,
    ROOT_FRAME,
    INVERT_FRAME,
    COMPOSE_FRAME,
    impact::callee::MARKER,
    impact::callee::WORLD_POSITION,
    impact::callee::ROOT,
    impact::callee::LEAF,
    impact::callee::SWEEP,
    impact::callee::EFFECT_HANDLES,
    impact::callee::CHAIN_POINT,
    impact::callee::SOUND_SCALE,
    impact::callee::SOUND,
    points::OBJECT_ROOT_VELOCITY.base,
    points::SIM_MARKER_TRANSFORMS.base,
    points::UNIT_CLAMP_DIRECTION.base,
    CROUCH_RATE,
    ACTOR_JUMP,
    CONTACT_ACCEPTS,
    CONTACT_NOTICE,
    CONTACT_TARGET,
    PLAYER_SET_UNIT_INDEX,
    points::OBJECT_ROOT.base,
    AI_HOOK,
    points::DAMAGE_DATA_INIT.base,
    DAMAGE_APPLY,
    DAMAGE_SEND,
    points::OBJECT_SET_VELOCITY.base,
    CLAMP_VELOCITY,
    points::CREATURE_PROBE_REPLICA_PHYSICS.base,
    points::OBJECT_WAKE.base,
    points::OBJECT_WAKE_FOR_POST.base,
    COMPONENT_UPDATE,
    points::OBJECT_WORLD_POSITION.base,
    PHYSICS_STEP,
    SHAPE_FIND,
    SHAPE_OF,
    LANDING_GATE,
    CONTACT_ORIENT,
    ACTOR_SPEED,
    points::SIM_COLLISION_QUERY.base,
    points::COLLISION_SPHERE_CONTACT.base,
    points::COLLISION_VOLUME_QUERY.base,
    STUCK_REPORT,
    WORLD_MATRIX,
    PHYSICS_PREPARE,
    BODY_VELOCITY,
    NORMALIZE,
    sim_objects::biped::facing_update::callee::NORMALIZE_FLAT,
    sim_objects::biped::facing_update::callee::NODE_TURN_GATE,
    sim_objects::biped::facing_update::callee::SLOT_WEAPON,
    sim_objects::biped::facing_update::callee::SIGHT_FRAME,
    sim_objects::biped::facing_update::callee::SEAT_AIM_TEST,
    sim_objects::biped::facing_update::callee::WEAPON_AIM_BYTE,
    sim_objects::biped::facing_update::callee::REFERENCE,
    sim_objects::biped::facing_update::callee::NODE_APPLY,
    sim_objects::biped::facing_update::callee::TURN_MATRIX,
    sim_objects::biped::facing_update::callee::MATRIX_ORIENTATION,
    sim_objects::biped::facing_update::callee::STATE2_FACING,
    sim_objects::biped::movement_input::callee::IMPORT_FRACTION,
    sim_objects::biped::movement_input::callee::IN_SIGHT,
    sim_objects::biped::movement_input::callee::SEAT_AIM,
    sim_objects::biped::movement_input::callee::SEAT_CLEARANCE,
    sim_objects::biped::movement_input::callee::COMPONENT,
    sim_objects::biped::movement_block::callee::ROOT_MOTION,
    sim_objects::biped::movement_input::callee::DIFFICULTY_SCALE,
    MOVE_VECTORS,
    sim_objects::biped::movement_step::callee::PHYSICS,
    sim_objects::biped::movement_step::callee::BLOCK_VECTOR,
    sim_objects::biped::movement_step::callee::ANIMATION_FIND,
    sim_objects::biped::movement_step::callee::ANIMATION_START,
    sim_objects::biped::movement_step::callee::AIM_CROSS,
    sim_objects::biped::movement_step::callee::AIM_BASIS,
    sim_objects::biped::movement_step::callee::AIM_APPLY,
    sim_objects::biped::movement_step::callee::PART_APPLY,
    sim_objects::biped::movement_step::callee::STATE4_FINISH,
    sim_objects::biped::movement_step::callee::STATE_TIMER,
    sim_objects::biped::movement_step::callee::CROUCH_RATE,
    sim_objects::biped::movement_step::callee::POSE_CHECK,
    sim_objects::biped::movement_step::callee::ROOT_UPDATE,
    sim_objects::biped::movement_step::callee::ROOT_SETTLE,
    state3_step::callee::UNIT_GATE,
    state3_step::callee::STATE_GATE,
    state3_step::callee::ANIMATION_READY,
    state3_step::callee::SETTLE,
    state3_step::callee::CLUSTER,
    state3_step::callee::CLUSTER_OBJECT,
    state3_step::callee::RANDOM_RANGE,
    state3_step::callee::RECORD_WEIGHT,
    state3_step::callee::IMPULSE,
    state3_step::callee::RECORD_INDEX,
    state3_step::callee::FALLBACK,
    state3_step::callee::WAKE,
    state3_step::callee::REQUEST,
    ANIMATION_READY,
    ENTITY_EVENT,
    points::UNIT_ANIMATION_STATE.base,
];

/// `de190 (object: eax)`.
pub async fn look_update(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let mut host = BipedCalls::new(cx, object);
    biped::look::look_update(&mut host, object).await;
    host.finish();
    Ok(Ret::new(0, 0))
}

/// `dd360 (object: stack 0) -> al`; `ret 4`.
pub async fn update(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let mut host = BipedCalls::new(cx, object);
    let did = biped::update::update(&mut host, object).await;
    host.finish();
    Ok(Ret::new(u32::from(did), 4))
}

/// `dd990 (object: stack 0)`; `ret 4`.
pub async fn post_update(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let mut host = BipedCalls::new(cx, object);
    biped::post::update::post_update(&mut host, object).await;
    host.finish();
    Ok(Ret::new(0, 4))
}

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED), (callees::LABEL, &callees::REPLACED)],
    calls: &[CALLS, callees::CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::UNIT_ACTIONS_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(actions_update(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::BIPED_ACTION, LABEL, |cx| -> EntryFuture { Box::pin(action(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_TIMER_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(timer_update(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_FALL_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(fall_update(cx)) }).replaces_guest();
    b.raw()
        .implement_async(&points::BIPED_ANIMATION_STATE_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(animation_state(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::BIPED_LOOK_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(look_update(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_JUMP, LABEL, |cx| -> EntryFuture { Box::pin(jump(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_POST_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(post_update(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(update(cx)) }).replaces_guest();
    callees::install(b);
}
/// Whether the full-speed ramp's timing changes the speed: the factor is
/// `(multiplier - 1) * ramp + traits` (`h3_sim::ground::full_speed`), so a
/// multiplier of 1 (retail's) makes the ramp, taken as reached, exact.
fn ramp_timing_matters(multiplier: f32) -> bool {
    multiplier != 1.0
}

#[test]
fn scaled_landing_does_not_force_depletion_even_at_full_share() {
    use runtime::guest::{Guest, Permissions};
    use std::sync::Mutex;

    let mut guest = Guest::new();
    let s = Scratch { base: 0x700000, bytes: 0x90 };
    guest.map(s.base, 0x1000, 0x10_0000, Permissions::RW).unwrap();
    let mut host = BipedCalls {
        cx: Cx::new(Mutex::new(guest), Regs::default()),
        top: 0,
        held: 0,
        table: UpdateObjects::empty(),
        object: 1,
        stores: None,
        solid: false,
        gathered: Vec::new(),
    };
    // The initialized packet has no owner, a full share and zero flags.
    host.put(s.at(8), &NONE.to_le_bytes());
    for scale in [0.0f32, 0.125, 1.0] {
        host.put(s.at(PACKET_SHARE), &1.0f32.to_le_bytes());
        assert!(host.prepare_damage(s, 1, Some(scale)).is_none());
        assert_eq!(host.read32(s.at(PACKET_SHARE)), scale.to_bits());
        assert_eq!(host.read32(s.at(4)), 0);
        assert_eq!(host.read32(s.at(8)), NONE);
        assert_eq!(host.read32(s.at(0x84)), 0);
    }
    let owner = host.prepare_damage(s, 1, None).expect("terminal fall takes the victim as owner");
    assert_eq!(owner.target, DAMAGE_APPLY);
    assert_eq!(owner.args, [1, s.at(8)]);
    assert_eq!(host.read32(s.at(4)), 4);
    assert_eq!(host.read32(s.at(0x84)), 1);
    assert_eq!(host.read32(s.at(PACKET_SHARE)), 1.0f32.to_bits());
}

#[test]
fn a_nested_damage_call_releases_the_movement_stores_even_with_a_clean_table() {
    use std::future::Future;
    use std::sync::Mutex;
    use std::task::{Context, Waker};

    let mut host = BipedCalls {
        cx: Cx::new(Mutex::new(runtime::guest::Guest::new()), Regs::default()),
        top: 0,
        held: 0,
        table: UpdateObjects::empty(),
        object: 1,
        stores: Some(Default::default()),
        solid: false,
        gathered: Vec::new(),
    };
    // Suspend at the guest boundary, before the damage host takes the stores.
    {
        let call = damage_send(0x1000, host.object, 0x1008);
        let mut send = std::pin::pin!(host.go("biped damage send d7b80", call));
        assert!(send.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_pending());
    }
    assert!(host.stores.is_none());
}

#[cfg(test)]
mod ramp_gap_tests {
    use super::ramp_timing_matters;

    /// Retail's multiplier of 1 leaves nothing for the ramp's timing to
    /// change, so no gap is named; another one does.
    #[test]
    fn the_ramp_timing_gap_is_named_only_where_it_changes_the_speed() {
        assert!(!ramp_timing_matters(1.0));
        assert!(ramp_timing_matters(1.25));
    }
}

#[cfg(test)]
mod solid_type_tests {
    use super::{ONLY_IN_WORLD, SOLID_TYPES, movement_flags};

    #[test]
    fn step_call_frames_keep_vector_bits_padding_and_clear_results() {
        let vectors = [[-0.0, 1.0, -2.5], [3.0, f32::from_bits(0x7fc0_0007), 0.25], [0.0, 0.0, 1.0]];
        let check = |bytes: &[u8], n| {
            let mut expected = Vec::new();
            for v in &vectors[..n] {
                for f in v {
                    expected.extend_from_slice(&f.to_le_bytes());
                }
                expected.extend_from_slice(&[0; 4]);
            }
            expected.resize(bytes.len(), 0);
            assert_eq!(bytes, expected);
        };
        check(&super::vector_frame::<0x80>(&vectors[..2]), 2);
        check(&super::vector_frame::<0x20>(&vectors[..1]), 1);
        check(&super::vector_frame::<0x30>(&vectors), 3);
    }

    /// A query's type bit for an object type (`1 << (4 + type)`).
    const fn bit(object_type: u32) -> u32 {
        1 << (4 + object_type)
    }

    #[test]
    fn a_placed_biped_is_stopped_by_every_solid_type_of_object() {
        for (name, ty) in
            [("biped", 0), ("vehicle", 1), ("scenery", 6), ("machine", 7), ("control", 8), ("crate", 11), ("creature", 12)]
        {
            assert_ne!(SOLID_TYPES & bit(ty), 0, "{name} is solid");
            assert_ne!(movement_flags(0, true) & bit(ty), 0, "{name} is named whatever the probe asked");
        }
        // Weapons, equipment, projectiles and garbage are walked over.
        for ty in [2, 3, 4, 5] {
            assert_eq!(movement_flags(0, true) & bit(ty), 0, "type {ty} stays out");
        }
    }

    #[test]
    fn object_clip_excludes_level_surfaces_but_keeps_the_object_list() {
        let solid = movement_flags(0x0084_000d, true);
        assert_eq!(solid, 0x0080_0008 | SOLID_TYPES);
        assert_eq!(movement_flags(0, true), 8 | SOLID_TYPES);
        // A step that delegates placement still needs the entire level.
        assert_eq!(movement_flags(0x0084_000d, false), 0x0080_000d);
    }

    #[test]
    fn pill_slide_keeps_collision_only_instances_without_changing_object_types() {
        // Probe immediate at e323e. The ray also has to see static
        // instances that the sphere contact query does not visit.
        assert_eq!(movement_flags(0x0084_000d, false), 0x0080_000d);
        assert_eq!(movement_flags(bit(7) | ONLY_IN_WORLD, false), bit(7));
    }

    #[test]
    fn the_solid_query_drops_the_in_world_test_and_keeps_the_probes_other_bits() {
        let probe = ONLY_IN_WORLD | (1 << 19) | bit(9);
        let solid = movement_flags(probe, true);
        assert_eq!(solid & ONLY_IN_WORLD, 0);
        assert_ne!(solid & (1 << 19), 0);
        assert_ne!(solid & bit(9), 0);
    }
}

#[cfg(test)]
mod facing_update_tests;
#[cfg(test)]
mod movement_input_tests;
#[cfg(test)]
mod movement_step_tests;
