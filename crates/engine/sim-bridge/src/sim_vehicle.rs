//! The vehicle update `efde0`, its gate `f1320` and its contact reset
//! `f06c0` as typed entries (docs/engine/sim-objects/object-update.md, "Typed guest
//! callouts"; slice K4 of docs/engine/sim-world/sim-world-design.md), with the pose
//! channels `f0760` and `f06e0` ([`pose`]) and the vehicle physics types
//! `f1cd0` and `f1f80` with the contact solver `2056e0`
//! (`sim_objects::vehicle_physics::{human_tank, human_jeep, solve}`, which the
//! update's kernels also call directly). The solver calls the contact
//! forces kernel `vehicle_physics::forces` directly, so its callees
//! (`crate::sim_vehicle_forces::GUEST_CALLS`) are this row's too.
//!
//! The kernels are `sim_objects::vehicle::{update, gate, reset_contacts}`;
//! [`VehicleCalls`] is the live host. The object walk runs against the guest
//! array between the tick's publish and import: the host reads the
//! object's header and body into an [`ObjectRecord`], writes the bytes the
//! kernel changed before each callout and reads the whole body again after
//! it (a callee writes the body too).
//!
//! The frame the retail function made below its `ESP` (`1984` bytes) is a
//! [`Scratch`]: the cell `ef4f0` writes at `+14`, the vector at `+20`, the
//! node matrix at `+48`, the damage record (`d6660`'s bytes, written in Rust) at `+7c`
//! and the contact buffer at `+104`, at the retail offsets. Every call
//! reserves it, so the callee's frame lies beneath. The callees' registers
//! are the table in `sim_objects::vehicle`'s docs.
//!
//! A registered movement step's events reach Halo 2's own services here
//! (`sim_objects::steps::StepEvent`; docs/games/h1/physics.md, "Outputs to
//! animation and effects"):
//!
//! | Event | Service |
//! |---|---|
//! | sound | the definition's `+288` or `+290` through `189060` |
//! | collision damage | the falling damage block's `+2c` through `d6660` and `d7b80`, the scale at `+54` |
//! | effect | the definition's `+2a0` through `1763a0` and `175fa0`, `f6060`'s descriptor |
//! | markers | `b8d30` in Rust (`engine::sim_native::marker::lookup`), the name's string ID from the map's strings (`step_structure::string_id`) |
//! | material effect | a wheel's friction point (the definition's `+2f0` at the wheel's ordinal; a hull point plays none) sorted as `228f30` sorts it (14 rolling, 13 skidding, [`sort_point`]); a hold per point for its effects and one per tyre and ground material pair for its sounds ([`sort_pair`]), as `2294a0` keeps a friction point's two entries: once a kind has held 3 ticks, `1883e0` with no object material effects for the tyre's material (`+40`) on the ground's (`11c120` under the point, else the step's material by name); the pair's sounds loops owned by the vehicle (`188f90`, the level at `+8`, a skidding pair's the alternate), the point's effects spawned at it (`175fa0`) and moved with it (`17b030`); the loops stopped and the effects destroyed (`177260`) the first tick it asks for none |
//!
//! They work in the contact buffer's part of the frame, which a stepped
//! vehicle does not gather.

use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret, f80_from_f32};
use guest_layout::points;
use hooks::Builder;
use sim_effects::damage;
use sim_objects::vehicle::{
    self, Block, Child, Clock, Constants, Definition, Matg, Structure, VehicleHost, MEAN_FIRST, MEAN_STRIDE,
};
use sim_objects::vehicle_leaves::{
    self, AttachHost, AttachInputs, ContactFlags, Ef870Inputs, ImpulseHost, VecRef,
};
use sim_objects::biped::impact;
use sim_objects::vehicle_contact_sound;
use sim_objects::vehicle_effects;
use sim_objects::vehicle_follow::{self, FollowHost};
use sim_objects::vehicle_gather;
use sim_objects::vehicle_physics;
use sim_objects::vehicle_behaviour;
use sim_objects::vehicle_steer;
use sim_objects::x80::{f32_from_f80, f80_from_f64};
use sim_objects::steps::{Marker, StepSound};
use sim_objects::{ObjectCore, ObjectRecord};
use guest_layout::memory::GuestMemory;
use guest_layout::{Datum, Off};
use runtime::GuestFault;
use runtime::guest::{Access, FaultReason};

use crate::callouts::{Scratch, call};
use crate::sim_damage_appliers::callees::Rt;

/// The label of the entries.
pub const LABEL: &str = "vehicle: typed";

pub(crate) const NONE: u32 = u32::MAX;
/// `efde0`'s frame, and where its slots sit in it.
const FRAME: u32 = 0x1984;
const CELL: u32 = 0x14;
const VECTOR: u32 = 0x20;
const MATRIX: u32 = 0x48;
const RECORD: u32 = 0x7c;
const CONTACTS: u32 = 0x104;

/// The active structure, and the globals' addresses of the image.
const ACTIVE_STRUCTURE: u32 = 0x004e_0348;
pub(crate) const K_ONE: u32 = 0x0045_dbc0;
const K_RATE_FLOOR: u32 = 0x0045_dbd8;
const K_STEP_SCALE: u32 = 0x0045_dbfc;
const K_POW_BASE: u32 = 0x0045_e610;
/// Halo 2's gravity, world units a second squared (a vehicle's own
/// gravity scale is not applied).
const GRAVITY: f32 = 4.1712;

/// `efc30`'s rate and floor ([`vehicle::decay_inputs`]).
const K_DECAY_RATE: u32 = 0x0045_dc00;
const K_INPUT_FLOOR: u32 = 0x0045_dc1c;
/// The instruction words the update compares and stores (`f0619`, `f0640`).
const IDLE_NAME: u32 = 0x000f_061c;
const PAIR: u32 = 0x000f_0641;
/// The jump table over definition `+1f0`.
const JUMP_TABLE: u32 = 0x000f_069c;

const COMPONENT_RATE: u32 = 0x001d_24a0;
const COMPONENT_COMMIT: u32 = 0x001d_2460;
const REATTACH: u32 = 0x000b_9b90;
/// `f42f0`'s limits: modes 1 and 2, then mode 3.
const K_TRICK_SHORT: u32 = 0x0046_78c0;
const K_TRICK_LONG: u32 = 0x0046_78bc;
/// `ef070`'s default direction: the pointer to two floats.
const G_DEFAULT_DIRECTION: u32 = 0x0046_8778;
const K_ATTACH_LIMIT: u32 = 0x0046_78d4;
const G_VECTOR_A: u32 = 0x0046_87a8;
const G_VECTOR_B: u32 = 0x0046_87ac;
const G_VECTOR_C: u32 = 0x0046_87b8;
const OBJECT_SET_VELOCITIES_INTERNAL: u32 = 0x000b_7740;
const HAVOK_OBJECT_SET_VELOCITIES: u32 = 0x001c_4b00;
const K_LIMIT_SCALE: u32 = 0x0045_dc0c;
const K_HEIGHT: u32 = 0x0045_dc84;
const K_RATIO: u32 = 0x0045_df10;
const K_WAKE: u32 = 0x0045_dbdc;
const K_CONTACT_LIMIT: u32 = 0x0045_df14;
const K_SPIN: u32 = 0x0045_e168;
const K_SLIDE: u32 = 0x0045_e368;
const NODE_MATRIX: u32 = 0x000b_a160;
const MOVER_APPLY: u32 = 0x001c_fb90;
const ROOT_VELOCITY: u32 = points::OBJECT_ROOT_VELOCITY.base;
const POW: u32 = 0x0037_2d48;
const CHILD_APPLY: u32 = 0x000d_7b80;
const OBJECT_SET_MODEL_STATE_PROPERTY_PER_REGION: u32 = 0x000b_a7f0;
const POST_STATE: u32 = 0x0011_3e40;
const UNIT_ANIMATION: u32 = 0x0011_1650;
/// `b9dd0` (`eax` the object, `esi` the out words): the position `b9ef0` answers when the root has no model node.
const OBJECT_GET_ORIGIN: u32 = 0x000b_9dd0;

/// A registered step's events and markers (`VehicleHost::step_*`): the
/// vehicle definition's suspension sound (`+288`, the one `f6670` reads),
/// crash sound (`+290`) and effect (`+2a0`, the one `f6060` reads), as tag
/// datums.
const DEF_SUSPENSION_SOUND: u32 = 0x288;
const DEF_CRASH_SOUND: u32 = 0x290;
const DEF_EFFECT: u32 = 0x2a0;
/// The object definition's effect size class (`obje +1a`, a byte: small,
/// medium, large; the activity entry's `+0b`). Its material effects
/// (`obje +58`) are a body contact's (`2285d0` with no point), never a
/// friction point's.
const DEF_EFFECT_SIZE: u32 = 0x1a;
/// The material effect kinds of a contact: `228f30` sets an activity
/// entry's kind 2 for a friction point moving without slipping and 3 for
/// one slipping past its slip velocity ([`sort_point`]), and `2285d0` asks
/// `1883e0` for kind 14 (`0xe`) and 13 for them (an impact is 10 plus the
/// size class). `1883e0` looks the sounds of both up as 14; a 13 hold's
/// loops are the alternate (flag bit 4, `229bbe`).
const ROLLING: u32 = 14;
const SKIDDING: u32 = 13;
/// The vehicle definition's friction points (`+0x2f0`, `0x4c`-byte
/// elements): each one's slip velocity difference (`+0x18`, the slip the
/// friction loop subtracts, `0x207196`) and collision material (`+0x40`,
/// the global material `2078f0`'s record carries at `+0xc` and `2285d0`
/// hands `1883e0` as its own material).
const DEF_FRICTION_POINTS: u32 = 0x2f0;
const FRICTION_POINT: u32 = 0x4c;
const FRICTION_SLIP: u32 = 0x18;
const FRICTION_MATERIAL: u32 = 0x40;
/// The unit definition's vehicle material effects (`+294`, a `foot`
/// reference; its datum at `+298`): null on every retail Halo 2 vehicle
/// (`tag-defs-data/defs/unit.txt`); a converted Halo 1 vehicle's holds
/// Halo 1's (`vehi +3d0`), whose slide and metal kinds 9 and 10 it keeps
/// at [`FOOT_SLIDE`] and [`FOOT_METAL`] (`h1_objects::rebuild::FOOT_KINDS`,
/// the kinds Halo 2's own vehicle feet fill with skids and impacts).
const DEF_VEHICLE_MATERIAL_EFFECTS: u32 = 0x298;
const FOOT_SLIDE: u32 = 11;
const FOOT_METAL: u32 = 12;

/// How a stepped vehicle's sliding point plays ([`point_contact`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PointContact {
    /// As Halo 2's friction point of this index.
    Friction(u32),
    /// As Halo 1's `0x37330`: the vehicle material effects `foot`, kind
    /// `kind`.
    Foot { foot: u32, kind: u32 },
    /// Nothing: no friction point and no vehicle material effects.
    None,
}

/// How a sliding point whose wheel ordinal is `wheel` plays on a
/// definition with `friction_points` friction points and vehicle material
/// effects `foot` (a datum, -1 for none): a wheel within the friction
/// points as Halo 2's friction point; any other point (a hull point, or a
/// wheel of a definition with fewer friction points than wheels, as a
/// converted Halo 1 vehicle's) as Halo 1 plays every sliding point, the
/// vehicle material effects' slide kind or, for a `metallic` point, the
/// metal kind (`0x37330`: kind 10 with the mass point's metallic bit,
/// else 9); with no vehicle material effects, nothing (Halo 1's `0x37330`
/// runs only with `vehi +3dc`, and a hull point has no friction point).
pub(crate) fn point_contact(wheel: Option<u8>, friction_points: u32, foot: u32, metallic: bool) -> PointContact {
    match wheel.map(u32::from) {
        Some(w) if w < friction_points => PointContact::Friction(w),
        _ if foot != NONE => PointContact::Foot { foot, kind: if metallic { FOOT_METAL } else { FOOT_SLIDE } },
        _ => PointContact::None,
    }
}
/// A contact's calls: `188f90` (a loop row owned by an object), `17b030`
/// (an effect moved), `177260` (an effect destroyed).
const OBJECT_LOOP: u32 = 0x0018_8f90;
const EFFECT_UPDATE: u32 = 0x0017_b030;
const EFFECT_DESTROY: u32 = 0x0017_7260;
/// The loop rows (`[4ed28c]`, `0x18` bytes: flags `+4`, level `+8`, sound
/// `+c`, owner `+10`), the effects (`[4ea93c]`, their location lists at
/// `+7c`) and the effect locations (`[4ea938]`, `0x3c` bytes, the
/// thirteen words `17b030` writes at `+8`).
const LOOP_TABLE: u32 = 0x004e_d28c;
const LOOP_ROW: u32 = 0x18;
const EFFECT_TABLE: u32 = 0x004e_a93c;
const EFFECT_LOCATIONS: u32 = 0x7c;
const LOCATION_TABLE: u32 = 0x004e_a938;
const LOCATION_ROW: u32 = 0x3c;
const DATUM_DATA: u32 = DATA;
const DATUM_SIZE: u32 = guest_layout::datum::layout::ELEMENT_SIZE;
/// The location name of `2294a0`'s chain block (`+d4`).
const CONTACT_LOCATION_NAME: u32 = 0x0600_022b;
/// The `i16` `1883e0` reads as no global material.
const NO_MATERIAL: u32 = 0xffff;
/// The object's location (`+28`), whose first two words `188180` copies
/// into its sound block.
const OBJECT_LOCATION: u32 = 0x28;
/// The falling damage block's vehicle environment collision damage datum
/// (the reference at `+2c`; `tag-defs-data/defs/matg.txt`, `block_140`).
const FALLING_VEHICLE_COLLISION: u32 = 0x30;
/// Where a registered step's effect and marker lookups work in the frame:
/// the contact buffer's bytes ([`CONTACTS`]), which a stepped vehicle does
/// not gather. The lookup writes 32 bytes below its stack and 16 above.
const STEP_CHAIN: u32 = 0x200;
const STEP_VECTORS: u32 = 0x300;
const STEP_DESCRIPTOR: u32 = 0x380;
const STEP_MARKERS: u32 = 0x400;
/// A contact's scratch, the markers' bytes (the two never run at once):
/// the point, the leaf lookup's point and word, `1883e0`'s four outputs,
/// the chain block, the effect request and the location block.
const STEP_CONTACT: u32 = STEP_MARKERS;
const CONTACT_POSITION: u32 = 0x00;
const CONTACT_LEAF: u32 = 0x10;
const CONTACT_OUTS: u32 = 0x30;
const CONTACT_CHAIN: u32 = 0x40;
const CONTACT_DESCRIPTOR: u32 = 0x60;
const CONTACT_BLOCK: u32 = 0xc0;
const _: () = assert!(STEP_CONTACT + CONTACT_BLOCK + 0x34 <= STEP_MARKER_STACK);
const STEP_MARKER_STACK: u32 = 0xc80;
/// The markers one lookup answers at most (`f6060`'s block holds 16).
const MARKERS: u32 = 16;
const _: () = assert!(STEP_MARKERS + 0x70 * MARKERS + 0x20 <= STEP_MARKER_STACK);
const _: () = assert!(STEP_MARKER_STACK + 0x10 <= FRAME);
/// The MXCSR the guest runs the lookup under (`engine::hs_runtime::host::eye`'s).
const MARKER_MXCSR: u32 = 0x1f80;

/// Guest memory as the marker port reads and writes it.
struct GuestBus<'a>(&'a mut dyn GuestMemory);

fn bus_fault(f: guest_layout::memory::MemFault, access: Access) -> GuestFault {
    GuestFault { addr: f.addr, len: f.len as usize, access, reason: FaultReason::Unmapped }
}

impl engine::sim_native::Memory for GuestBus<'_> {
    fn read_bytes(&self, addr: u32, dst: &mut [u8], _alignment: u32) -> Result<(), GuestFault> {
        self.0.read(addr, dst).map_err(|f| bus_fault(f, Access::Read))
    }
    fn write_bytes(&mut self, addr: u32, src: &[u8], _alignment: u32) -> Result<(), GuestFault> {
        self.0.write(addr, src).map_err(|f| bus_fault(f, Access::Write))
    }
}

/// Every guest function the typed entries call.
pub const GUEST_CALLS: &[u32] = &[
    COMPONENT_RATE,
    COMPONENT_COMMIT,
    REATTACH,
    OBJECT_SET_VELOCITIES_INTERNAL,
    HAVOK_OBJECT_SET_VELOCITIES,
    NODE_MATRIX,
    MOVER_APPLY,
    vehicle_contact_sound::callee::NEXT_CONTACT,
    vehicle_contact_sound::callee::SHAPE_TEST,
    vehicle_contact_sound::callee::GROUND_PROBE,
    vehicle_contact_sound::callee::QUANTISE,
    vehicle_contact_sound::callee::PLAY_SOUND,
    ROOT_VELOCITY,
    vehicle_gather::callee::ROW_PREPARE,
    vehicle_gather::callee::ROW_VALUE,
    vehicle_gather::callee::NORMALIZE,
    vehicle_gather::callee::ROW_FINISH,
    vehicle_gather::callee::ROW_PLACE,
    vehicle_physics::human_tank::callee::ENGINE_LOAD,
    vehicle_physics::human_tank::callee::ENGINE_GEARS,
    vehicle_physics::human_tank::callee::GEAR_POWER,
    vehicle_physics::human_tank::callee::SOLVER_FRACTION,
    vehicle_physics::human_tank::callee::CONTACT_SUMMARY,
    vehicle_physics::human_tank::callee::AFTER_STEP,
    vehicle_physics::human_tank::callee::FMOD,
    vehicle_physics::human_jeep::callee::PRE_STEP,
    vehicle_physics::human_jeep::callee::QUATERNION_TO_MATRIX,
    vehicle_physics::human_jeep::callee::MATRIX_MULTIPLY,
    vehicle_physics::human_plane::callee::IMPORT_FRACTION,
    vehicle_physics::human_plane::callee::MATRIX_INVERT,
    vehicle_physics::human_plane::callee::MATRIX_MULTIPLY,
    vehicle_physics::human_plane::callee::MATRIX_TO_QUATERNION,
    vehicle_physics::human_plane::callee::QUATERNION_TO_AXIS_ANGLE,
    vehicle_physics::alien_fighter::callee::TRICK_START,
    vehicle_physics::alien_fighter::callee::TRICK_STARTED,
    vehicle_physics::alien_fighter::callee::TRICK_STEP,
    vehicle_physics::alien_fighter::callee::ACCELERATION_TOWARD,
    vehicle_physics::alien_fighter::callee::TRICK_TEST,
    vehicle_physics::alien_fighter::callee::TRICK_FRACTION,
    vehicle_physics::alien_fighter::callee::MATRIX_PRODUCT,
    vehicle_physics::solve::callee::MATRIX_PRODUCT,
    vehicle_physics::solve::callee::MATRIX_TRANSPOSE,
    vehicle_physics::solve::callee::APPLY_IMPULSE,
    vehicle_effects::callee::FIND_MARKERS,
    vehicle_effects::callee::SWEEP,
    vehicle_effects::callee::CONE,
    vehicle_effects::callee::NORMALISE,
    vehicle_effects::callee::CHAIN_POINT,
    vehicle_effects::callee::SPAWN,
    impact::callee::EFFECT_HANDLES,
    impact::callee::LEAF,
    OBJECT_LOOP,
    EFFECT_UPDATE,
    EFFECT_DESTROY,
    POW,
    CHILD_APPLY,
    OBJECT_SET_MODEL_STATE_PROPERTY_PER_REGION,
    POST_STATE,
    points::OBJECT_WAKE_FOR_POST.base,
    points::UNIT_ACTIONS_UPDATE.base,
    UNIT_ANIMATION,
    OBJECT_GET_ORIGIN,
];

/// The live host: the object's body read and written through the entry's
/// `Cx`, each callee one awaited guest call.
pub struct VehicleCalls {
    pub(crate) cx: Cx,
    pub(crate) scratch: Scratch,
    /// Where the object's body is in guest memory.
    pub(crate) body_addr: u32,
    /// The body as the guest holds it: what the kernel's copy is compared
    /// with, so only its changes are written.
    pub(crate) synced: Vec<u8>,
    /// `d6660`'s `edx`, the record `d7b80` is handed.
    pub(crate) record: u32,
}

pub(crate) fn fault<T>(what: &str, at: u32, r: Result<T, guest_layout::memory::MemFault>) -> T {
    r.unwrap_or_else(|e| panic!("vehicle: {what} at {at:#x}: {e:?}"))
}

/// The six effect locations built by 0x1763a0. Its stack argument is a
/// required pointer to the normal, read at 0x176459 and again at 0x17658a.
/// Keep the three input vectors together in the caller's guest scratch.
pub(crate) fn effect_chain(
    chain: u32,
    vectors: u32,
    position: [f32; 3],
    forward: [f32; 3],
    normal: [f32; 3],
) -> ([[u32; 3]; 3], GuestCall) {
    let words = [position, forward, normal].map(|v| v.map(f32::to_bits));
    let call = GuestCall::new(vehicle_effects::callee::CHAIN_POINT).eax(chain).ecx(vectors).edx(vectors + 12).args([vectors + 24]);
    (words, call)
}

/// Skip equal blocks but write exactly the maximal runs the scalar
/// comparison would write. Adjacent clean bytes may belong to a callee.
fn changed_runs(body: &[u8], synced: &[u8], mut write: impl FnMut(usize, &[u8])) {
    let mut at = 0;
    while at < body.len() {
        let stop = (at + 32).min(body.len());
        if body[at..stop] == synced[at..stop] {
            at = stop;
            continue;
        }
        while at < stop {
            if body[at] == synced[at] {
                at += 1;
                continue;
            }
            let start = at;
            while at < body.len() && body[at] != synced[at] {
                at += 1;
            }
            write(start, &body[start..at]);
        }
    }
}

impl VehicleCalls {
    pub(crate) fn u32_at(&self, at: u32) -> u32 {
        fault("read", at, self.cx.read(|m| m.u32(at)))
    }
    pub(crate) fn u16_at(&self, at: u32) -> u16 {
        fault("read", at, self.cx.read(|m| m.u16(at)))
    }
    pub(crate) fn u8_at(&self, at: u32) -> u8 {
        fault("read", at, self.cx.read(|m| m.u8(at)))
    }
    pub(crate) fn f32_at(&self, at: u32) -> f32 {
        f32::from_bits(self.u32_at(at))
    }
    pub(crate) fn put(&self, at: u32, words: &[u32]) {
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        fault("write", at, self.cx.write(|m| m.write(at, &bytes)));
    }
    pub(crate) fn put16(&self, at: u32, v: u16) {
        fault("write", at, self.cx.write(|m| m.write(at, &v.to_le_bytes())));
    }
    pub(crate) fn put8(&self, at: u32, v: u8) {
        fault("write", at, self.cx.write(|m| m.write(at, &[v])));
    }
    pub(crate) fn vector_at(&self, at: u32) -> [f32; 3] {
        [0, 4, 8].map(|o| self.f32_at(at + o))
    }
    pub(crate) fn f64_at(&self, at: u32) -> f64 {
        f64::from_bits(u64::from(self.u32_at(at)) | u64::from(self.u32_at(at + 4)) << 32)
    }
    pub(crate) fn s(&self, offset: u32) -> u32 {
        self.scratch.at(offset)
    }

    /// The header of the live object `handle` names: its address.
    pub(crate) fn header(&self, handle: u32) -> u32 {
        let array = self.u32_at(points::OBJECTS.base);
        let data = self.u32_at(array.wrapping_add(DATA));
        data.wrapping_add((handle & 0xffff) * 12)
    }

    /// The object `handle` names, header and body.
    pub fn record(cx: &Cx, handle: u32) -> (u32, ObjectRecord) {
        cx.read(|m| {
            let read = |at| fault("read", at, m.u32(at));
            let array = read(points::OBJECTS.base);
            let data = read(array.wrapping_add(DATA));
            let header = data.wrapping_add((handle & 0xffff) * 12);
            let flags = fault("read", header + 2, m.u8(header + 2));
            let kind = fault("read", header + 3, m.u8(header + 3));
            let cluster = fault("read", header + 4, m.u16(header + 4));
            let body_size = fault("read", header + 6, m.u16(header + 6));
            let body_addr = read(header + 8);
            let mut body = vec![0u8; usize::from(body_size)];
            fault("read", body_addr, m.read(body_addr, &mut body));
            (body_addr, ObjectRecord { flags, kind, cluster, body_size, body_addr, body })
        })
    }

    pub(crate) fn new(cx: Cx, body_addr: u32, body: &ObjectRecord) -> Self {
        let scratch = Scratch::new(&cx, FRAME);
        VehicleCalls { cx, scratch, body_addr, synced: body.body.clone(), record: 0 }
    }

    /// Writes the bytes the kernel changed since the guest's copy.
    pub(crate) fn flush(&mut self, body: &ObjectRecord) {
        if body.body == self.synced {
            return;
        }
        let addr = self.body_addr;
        self.cx.write(|m| {
            changed_runs(&body.body, &self.synced, |offset, bytes| {
                let at = addr + offset as u32;
                fault("write", at, m.write(at, bytes));
            });
        });
        self.synced.clone_from(&body.body);
    }

    /// Reads the whole body again: the callee may have written any of it.
    pub(crate) fn reload(&mut self, body: &mut ObjectRecord) {
        let addr = self.body_addr;
        fault("read", addr, self.cx.read(|m| m.read(addr, &mut body.body)));
        self.synced.clone_from(&body.body);
    }

    /// One call with the body flushed before and reloaded after.
    pub(crate) async fn on(&mut self, body: &mut ObjectRecord, what: &str, c: GuestCall) -> guest_layout::entry::Regs {
        self.flush(body);
        let r = call(&self.cx, what, self.scratch.below(c)).await;
        self.reload(body);
        r
    }

    /// One call that touches no body of this object's.
    pub(crate) async fn off(&mut self, what: &str, c: GuestCall) -> guest_layout::entry::Regs {
        call(&self.cx, what, self.scratch.below(c)).await
    }

    pub(crate) fn definition_address(&self, datum: u32) -> u32 {
        let tags = self.u32_at(points::TAG_ENTRIES.base);
        self.u32_at(tags.wrapping_add((datum & 0xffff) << 4).wrapping_add(8))
    }

    /// The global material under `position` as Halo 2 finds a surface's
    /// (`11c120`, the leaf lookup the biped's landing and `2285d0` use,
    /// over the object's location `+28`, the point raised by `[47f05c]`):
    /// `None` when it finds none. `scratch` holds the point and the word.
    async fn surface_material(&mut self, body: &mut ObjectRecord, location: u32, position: [f32; 3], scratch: u32) -> Option<u32> {
        let lift = self.f32_at(impact::global::K_LIFT);
        let raised = [position[0], position[1], position[2] + lift];
        self.put(scratch, &raised.map(f32::to_bits));
        self.put(scratch + 0x10, &[u32::from(u16::MAX)]);
        let call = GuestCall::new(impact::callee::LEAF).ecx(location).edi(scratch).args([scratch + 0x10]);
        let hit = self.on(body, "step material leaf 11c120", call).await.eax & 0xff != 0;
        let word = self.u32_at(scratch + 0x10) & 0xffff;
        (hit && word != u32::from(u16::MAX)).then_some(word)
    }

    /// The global material of a contact at `position`: the one Halo 2
    /// finds under the point ([`Self::surface_material`]), else the one
    /// the step names (`step_structure::global_material_index`), else none.
    /// A name the loaded globals lack is a named gap and plays nothing.
    async fn contact_material(&mut self, body: &mut ObjectRecord, position: [f32; 3], material: Option<&'static str>) -> Option<u32> {
        let at = self.s(STEP_CONTACT);
        let location = self.body_addr + OBJECT_LOCATION;
        if let Some(i) = self.surface_material(body, location, position, at + CONTACT_LEAF).await {
            return Some(i);
        }
        let Some(name) = material else {
            return Some(NO_MATERIAL);
        };
        match self.cx.read(|m| crate::step_structure::global_material_index(m, name)) {
            Some(Some(i)) => Some(u32::from(i)),
            found => logging::gap!(
                None,
                "vehicle: a registered step's contact names {name}, which the loaded globals {}; it plays none",
                if found.is_none() { "cannot be read for" } else { "do not hold" }
            ),
        }
    }

    /// A contact's hold made, as `2294a0`'s follow makes one for a new
    /// kind: `1883e0` for the sounds and effects of `kind` of the own
    /// material `own` on the ground's `index`, the first two pairs
    /// (`follow` hands it no third). A friction point's contact names no
    /// object material effects (`foot` -1: `2285d0` keeps `ebx` -1 for an
    /// entry with a point, `0x2286be`), so `1883e0` takes the own
    /// material's, walking its parents (`1882d0`, the global material's
    /// `+0xb0`); a point with none names the definition's vehicle material
    /// effects in `ebx` and no own material ([`Self::step_foot_contact`]).
    /// With `sounds` each sound a loop owned by `object` at `level` (the
    /// material pair's hold); with `effects` each effect spawned at the
    /// point (the point's).
    #[allow(clippy::too_many_arguments)]
    async fn contact_start(
        &mut self,
        object: u32,
        own: u32,
        foot: u32,
        size: u32,
        index: u32,
        kind: u32,
        position: [f32; 3],
        direction: [f32; 3],
        level: f32,
        sounds: bool,
        effects: bool,
        c: &mut Contact,
    ) {
        let at = self.s(STEP_CONTACT);
        let outs = at + CONTACT_OUTS;
        self.put(at + CONTACT_POSITION, &position.map(f32::to_bits));
        self.put(outs, &[NONE; 4]);
        let call = GuestCall::new(impact::callee::EFFECT_HANDLES).ebx(foot).args([
            0,
            at + CONTACT_POSITION,
            own,
            index,
            kind,
            size,
            outs,
            outs + 4,
            outs + 8,
            outs + 12,
            0,
            0,
        ]);
        self.off("step contact handles 1883e0", call).await;
        let [sound_a, effect_a, sound_b, effect_b] = [0, 4, 8, 12].map(|o| self.u32_at(outs + o));
        logging::log_once!(
            info,
            target: "vehicle",
            key: format_args!("step contact {own} {index} {kind}"),
            "vehicle: a stepped vehicle's contact of kind {kind} at global material {index} (tyre material {own}, foot {foot:#x}): sounds {sound_a:#x} {sound_b:#x}, effects {effect_a:#x} {effect_b:#x}"
        );
        c.kind = kind;
        c.material = index;
        for (slot, sound) in [sound_a, sound_b].into_iter().enumerate() {
            if !sounds || sound == NONE {
                continue;
            }
            // `188f90`: `esi` the sound, `edi` the owner object, the node
            // word (`+6`, none) and the scale function (`+14`, none).
            let call = GuestCall::new(OBJECT_LOOP).esi(sound).edi(object).args([0xffff, NONE]);
            let row = self.off("step contact loop 188f90", call).await.eax;
            if let Some(at) = self.loop_row(row) {
                // Flag bit 0: the level is `+8`; bit 4: the alternate, for
                // a skidding hold (`229bbe`: kind 3, `18a720`).
                let flags = self.u8_at(at + 4) | 1 | if kind == SKIDDING { 0x10 } else { 0 };
                self.put8(at + 4, flags);
                self.put(at + 8, &[level.to_bits()]);
                c.rows[slot] = row;
            }
        }
        for (slot, effect) in [effect_a, effect_b].into_iter().enumerate() {
            if !effects || effect == NONE {
                continue;
            }
            // `2294a0`'s request (`build_request` in
            // `sim_havok::halo::activity_hold`): flags 0, the effect, no
            // object, marker or node, the seven-word chain block (the
            // point, the direction, the location name `0600022b`) at
            // `+1c`, 1 at `+20`, the level at `+40` and `+44`, the colours.
            let (chain, descriptor) = (at + CONTACT_CHAIN, at + CONTACT_DESCRIPTOR);
            let mut block = [0u32; 7];
            block[..3].copy_from_slice(&position.map(f32::to_bits));
            block[3..6].copy_from_slice(&direction.map(f32::to_bits));
            block[6] = CONTACT_LOCATION_NAME;
            self.put(chain, &block);
            let mut d = [0u32; 0x18];
            d[1] = effect;
            d[2] = NONE;
            d[3] = NONE;
            d[4] = NONE;
            d[5] = 0x0000_ffff;
            d[6] = 0x0000_ffff;
            d[7] = chain;
            d[8] = 1;
            d[0x10] = level.to_bits();
            d[0x11] = level.to_bits();
            d[0x15] = 0xff80_8080;
            d[0x16] = 0xff80_8080;
            self.put(descriptor, &d);
            let call = GuestCall::new(vehicle_effects::callee::SPAWN).args([descriptor]);
            c.effects[slot] = self.off("step contact effect 175fa0", call).await.eax;
        }
    }

    /// A contact's tick of `kind`, as `2294a0` keeps an entry: the ticks
    /// in a row counted (`+0x91`, at most `0x7e`); the same kind on the
    /// same ground followed ([`Self::contact_follow`]); another made, once
    /// the count passes 2, in place of what was made before.
    async fn contact_hold(&mut self, h: Hold, position: [f32; 3], direction: [f32; 3]) {
        let tick = self.clock().tick;
        let mut c = contacts::take(h.key).unwrap_or_else(|| Contact::pending(tick));
        c.tick = tick;
        c.ticks = c.ticks.saturating_add(1).min(0x7e);
        if c.kind == h.kind && c.material == h.ground {
            self.contact_follow(&mut c, position, h.level).await;
        } else if c.ticks > 2 {
            let ticks = c.ticks;
            if c.kind != 0 {
                self.contact_release(c).await;
            }
            c = Contact { ticks, ..Contact::pending(tick) };
            self.contact_start(h.object, h.tyre, h.foot, h.size, h.ground, h.kind, position, direction, h.level, h.sounds, h.effects, &mut c)
                .await;
        }
        contacts::put(h.key, c);
    }

    /// A sliding point with no friction point, played as Halo 1's
    /// `0x37330` plays every sliding point: the definition's vehicle
    /// material effects `foot` (`unit +294`, which a converted Halo 1
    /// vehicle carries and every retail Halo 2 vehicle leaves null), of
    /// kind `kind`, on the ground's global material, at the step's `scale`.
    /// The point's own hold makes both its sounds and its effects (no
    /// tyre material: no material pair), and lets them go the first tick
    /// the point asks for none ([`Self::step_contacts_end`]).
    #[allow(clippy::too_many_arguments)]
    async fn step_foot_contact(
        &mut self,
        body: &mut ObjectRecord,
        object: u32,
        def: u32,
        point: u8,
        material: Option<&'static str>,
        position: [f32; 3],
        direction: [f32; 3],
        scale: f32,
        foot: u32,
        kind: u32,
    ) {
        let Some(ground) = self.contact_material(body, position, material).await else {
            return;
        };
        let size = u32::from(self.u8_at(def + DEF_EFFECT_SIZE));
        let key = (object, u32::from(point));
        let hold = Hold { object, key, tyre: NO_MATERIAL, foot, ground, kind, level: scale, size, sounds: true, effects: true };
        self.contact_hold(hold, position, direction).await;
    }

    /// A held contact's tick: its loops at `level`, its effects moved to
    /// the point (`17b030`, as `2294a0`'s finish moves them: the effect's
    /// first location with its position replaced, written to each of its
    /// locations). An effect that answers it has ended is let go.
    async fn contact_follow(&mut self, c: &mut Contact, position: [f32; 3], level: f32) {
        for row in c.rows {
            if let Some(at) = self.loop_row(row) {
                self.put(at + 8, &[level.to_bits()]);
            }
        }
        let block = self.s(STEP_CONTACT) + CONTACT_BLOCK;
        for slot in 0..2 {
            let effect = c.effects[slot];
            if effect == NONE {
                continue;
            }
            let location = self.effect_location(effect);
            let arg = match location {
                Some(record) => {
                    let mut words: Vec<u32> = (0..13).map(|i| self.u32_at(record + 8 + 4 * i)).collect();
                    words[1..4].copy_from_slice(&position.map(f32::to_bits));
                    self.put(block, &words);
                    block
                }
                None => 0,
            };
            let call = GuestCall::new(EFFECT_UPDATE).ecx(effect).eax(0).xmm0(u128::from(level.to_bits())).args([0, arg, 0]);
            if self.off("step contact effect 17b030", call).await.eax & 0xff == 0 {
                c.effects[slot] = NONE;
            }
        }
    }

    /// `22a060` for a contact: its loops stopped (flag bit 1), its effects
    /// destroyed (`177260`).
    async fn contact_release(&mut self, c: Contact) {
        for row in c.rows {
            if let Some(at) = self.loop_row(row) {
                let flags = self.u8_at(at + 4);
                self.put8(at + 4, flags | 2);
            }
        }
        for effect in c.effects {
            if effect != NONE {
                self.off("step contact effect 177260", GuestCall::new(EFFECT_DESTROY).edi(effect).args([1])).await;
            }
        }
    }

    /// The row of `[4ed28c]` the handle `row` names, while it is that
    /// row (its salt still the handle's).
    fn loop_row(&self, row: u32) -> Option<u32> {
        if row == NONE {
            return None;
        }
        let table = self.u32_at(LOOP_TABLE);
        let at = self.u32_at(table + DATUM_DATA) + (row & 0xffff) * LOOP_ROW;
        (u32::from(self.u16_at(at)) == row >> 16).then_some(at)
    }

    /// The first location record of the effect `effect` (`[4ea93c]`, its
    /// `+7c` list; the record in `[4ea938]`), while the effect lives.
    fn effect_location(&self, effect: u32) -> Option<u32> {
        let table = self.u32_at(EFFECT_TABLE);
        let size = self.u32_at(table + DATUM_SIZE);
        let at = self.u32_at(table + DATUM_DATA) + (effect & 0xffff) * size;
        if u32::from(self.u16_at(at)) != effect >> 16 {
            return None;
        }
        let first = self.u32_at(at + EFFECT_LOCATIONS);
        if first == NONE {
            return None;
        }
        let locations = self.u32_at(LOCATION_TABLE);
        Some(self.u32_at(locations + DATUM_DATA) + (first & 0xffff) * LOCATION_ROW)
    }
}

impl VehicleHost for VehicleCalls {
    fn constants(&self) -> Constants {
        let base = u64::from(self.u32_at(K_POW_BASE)) | u64::from(self.u32_at(K_POW_BASE + 4)) << 32;
        Constants {
            one: self.f32_at(K_ONE),
            rate_floor: self.f32_at(K_RATE_FLOOR),
            step_scale: self.f32_at(K_STEP_SCALE),
            pow_base: f64::from_bits(base),
            decay_rate: self.f32_at(K_DECAY_RATE),
            input_floor: self.f32_at(K_INPUT_FLOOR),
            idle_name: self.u32_at(IDLE_NAME),
            pair: self.u32_at(PAIR),
        }
    }

    fn definition(&self, datum: Datum) -> Definition {
        let d = self.definition_address(datum.raw());
        let count = self.u32_at(d + 0x2f0) as i32;
        let block = self.u32_at(d + 0x2f4);
        let blocks = (0..count.max(0) as u32)
            .map(|i| Block { flags: self.u32_at(block + 0x4c * i + 4), id: self.u32_at(block + 0x4c * i + 0x48) })
            .collect();
        Definition {
            address: d,
            kind: self.u16_at(d + 0x1f0) as i16,
            flags_1ec: self.u32_at(d + 0x1ec),
            speed: self.f32_at(d + 0x214),
            flier: self.u16_at(d + 0x218),
            ramp_rate: self.f32_at(d + 0x25c),
            flags_2ac: self.u8_at(d + 0x2ac),
            contacts: self.u32_at(d + 0x2e8) as i32,
            engine_top: self.f32_at(d + 0x264),
            blocks,
            body: sim_objects::vehicle_body::Halo2Body::read(|a| self.cx.read(|m| m.u32(a)).ok(), d).unwrap_or_default(),
        }
    }

    fn clock(&self) -> Clock {
        let t = self.u32_at(points::GAME_TIME.base);
        Clock { tick: self.u32_at(t + 8), step: self.f32_at(t + 4) }
    }

    fn network_mode(&self) -> u8 {
        let g = self.u32_at(points::GAME_GLOBALS.base);
        self.u8_at(g + 0xc)
    }

    fn structure(&self) -> Structure {
        let s = self.u32_at(ACTIVE_STRUCTURE);
        Structure {
            top: self.f32_at(s + 0x1c),
            bottom: self.f32_at(s + 0x20),
            radius: self.f32_at(s + 0x1c0),
            point: self.vector_at(s + 0x1c4),
        }
    }

    fn matg(&self) -> Matg {
        let tag = self.u32_at(points::GLOBALS_TAG.base);
        let m = self.u32_at(tag + 0x144);
        Matg { link: self.u32_at(m + 0x28), floor: self.f32_at(m + 0x5c) }
    }

    fn component(&self, index: u32) -> u32 {
        let array = self.u32_at(points::PHYSICS_COMPONENTS.base);
        self.u32_at(array + 0x44).wrapping_add(index * 0xa0)
    }

    fn child(&self, handle: Datum) -> Child {
        let body = self.u32_at(self.header(handle.raw()) + 8);
        Child { kind: self.u8_at(body + 0xaa), damage: self.u16_at(body + 0x10a), next: Datum(self.u32_at(body + 0xc)) }
    }

    fn contact_floats(&self, count: usize) -> Vec<f32> {
        (0..count as u32).map(|i| self.f32_at(self.s(CONTACTS + MEAN_FIRST + MEAN_STRIDE * i))).collect()
    }

    fn contacts_reset(&mut self) {
        let buffer = self.s(CONTACTS);
        self.cx
            .write(|m| vehicle::reset_contacts(m, buffer))
            .unwrap_or_else(|e| panic!("vehicle: reset the contacts at {buffer:#x}: {e:?}"));
    }

    async fn component_rate(&mut self, component: u32, rate: f32) {
        self.off("component rate 1d24a0", GuestCall::new(COMPONENT_RATE).args([component, rate.to_bits()])).await;
    }

    async fn component_commit(&mut self, component: u32) {
        self.off("component commit 1d2460", GuestCall::new(COMPONENT_COMMIT).ecx(component)).await;
    }

    async fn gated(&mut self, body: &mut ObjectRecord, _object: u32) {
        // `efc30`: the kernel over the working copy; the next callout
        // writes it out.
        let (rate, floor) = (self.f32_at(K_DECAY_RATE), self.f32_at(K_INPUT_FLOOR));
        vehicle::decay_inputs(body, self.clock().step, rate, floor);
    }

    async fn reattach(&mut self, body: &mut ObjectRecord, object: u32) {
        self.on(body, "reattach b9b90", GuestCall::new(REATTACH).edx(1).args([object])).await;
    }

    async fn attach(&mut self, body: &mut ObjectRecord, object: u32, cell: &mut f32) {
        // `ef4f0`: the kernel over the working copy; `eec90` and `ef070`
        // (the type calls) are the guest calls; `f42f0` and `2053c0` are kernels.
        let t = self.u32_at(points::GAME_TIME.base);
        let d = self.definition_address(body.field(ObjectCore::DEFINITION).raw());
        let vector = |host: &Self, global: u32| {
            let at = host.u32_at(global);
            [0, 4, 8].map(|o| host.u32_at(at + o))
        };
        let inputs = AttachInputs {
            kind: self.u16_at(d + 0x1f0) as i16,
            style: self.u16_at(d + 0x1f2) as i16,
            flags_1ec: self.u32_at(d + 0x1ec),
            flags_bc: self.u32_at(d + 0xbc),
            d22c: self.f32_at(d + 0x22c),
            d230: self.f32_at(d + 0x230),
            d1f4: self.f32_at(d + 0x1f4),
            d1f8: self.f32_at(d + 0x1f8),
            step: self.f32_at(t + 4),
            k_limit: self.f32_at(K_ATTACH_LIMIT),
            vector_a: vector(self, G_VECTOR_A),
            vector_b: vector(self, G_VECTOR_B),
            vector_c: vector(self, G_VECTOR_C),
        };
        self.put(self.s(CELL), &[cell.to_bits()]);
        vehicle_leaves::attach(self, body, object, &inputs).await;
        *cell = self.f32_at(self.s(CELL));
    }

    async fn vehicle_update_flipping(&mut self, body: &mut ObjectRecord, object: u32) -> bool {
        // `ef870`: the kernel over the working copy, its callees `ba1d0`
        // and `b77d0`'s (`ImpulseHost`) the guest calls.
        let t = self.u32_at(points::GAME_TIME.base);
        let d = self.definition_address(body.field(ObjectCore::DEFINITION).raw());
        let inputs = Ef870Inputs {
            tick_rate: self.u16_at(t + 2) as i16,
            step: self.f32_at(t + 4),
            kind: self.u16_at(d + 0x1f0) as i16,
            low: self.f32_at(d + 0x23c),
            high: self.f32_at(d + 0x240),
            k_limit_scale: self.f32_at(K_LIMIT_SCALE),
            k_height: self.f32_at(K_HEIGHT),
            k_ratio: self.f32_at(K_RATIO),
            k_spin: self.f64_at(K_SPIN) as f32,
            k_slide: self.f64_at(K_SLIDE) as f32,
            k_wake: self.f32_at(K_WAKE),
        };
        let first = self.s(VECTOR);
        vehicle_leaves::impulse_tick(self, body, object, &inputs, first).await
    }

    async fn vehicle_should_override_deactivation(&mut self, body: &mut ObjectRecord, _object: u32) -> bool {
        // `efb60`: the kernel over the working copy; no guest call.
        let d = self.definition_address(body.field(ObjectCore::DEFINITION).raw());
        vehicle_leaves::inputs_live(body, self.u32_at(d + 0x1ec))
    }

    async fn mover(&mut self, _body: &mut ObjectRecord, _component: u32, definition: u32, vector: &mut [f32; 3]) -> bool {
        // `205510`: the kernel over the definition's record; the six words
        // it copies land in the frame's vector block as retail's do.
        let words = vehicle_leaves::early_mover(|a| self.u32_at(a), |a| self.u8_at(a), definition);
        let Some(words) = words else { return false };
        self.put(self.s(VECTOR), &words);
        *vector = [f32::from_bits(words[0]), f32::from_bits(words[1]), f32::from_bits(words[2])];
        true
    }

    async fn node_matrix(&mut self, body: &mut ObjectRecord, object: u32) -> [u32; 13] {
        self.on(body, "node matrix ba160", GuestCall::new(NODE_MATRIX).eax(object).args([self.s(MATRIX)])).await;
        let at = self.s(MATRIX);
        let mut matrix = [0u32; 13];
        for (i, word) in matrix.iter_mut().enumerate() {
            *word = self.u32_at(at + 4 * i as u32);
        }
        matrix
    }

    async fn mover_apply(&mut self, body: &mut ObjectRecord, record: u32, vector: &[f32; 3], matrix: &[u32; 13]) {
        self.put(self.s(VECTOR), &vector.map(f32::to_bits));
        self.put(self.s(MATRIX), matrix);
        self.on(body, "mover apply 1cfb90", GuestCall::new(MOVER_APPLY).eax(self.s(VECTOR)).ecx(self.s(MATRIX)).esi(record)).await;
    }

    async fn update_suspension(&mut self, body: &mut ObjectRecord, object: u32, flag: u32) {
        // `f6670`: the kernel over guest memory
        // (`sim_objects::vehicle_contact_sound`), the body flushed before
        // and read again after; its guest callees go below the scratch.
        self.flush(body);
        let entry = self.scratch.base;
        let mut rt = Rt::new(&self.cx, entry);
        vehicle_contact_sound::contact_sound(&mut rt, entry, object, flag).await;
        self.reload(body);
    }

    async fn object_reset_interpolation(&mut self, body: &mut ObjectRecord, object: u32) {
        // `ba3d0`: three marks cleared, then the wake `b7360` (the guest
        // call is a tail call there).
        vehicle_leaves::clear_marks(self, body, object).await;
    }

    async fn root_velocity(&mut self, body: &mut ObjectRecord, object: u32, vector: &mut [f32; 3]) {
        self.on(
            body,
            "root velocity ba1d0",
            GuestCall::new(ROOT_VELOCITY).eax(object).ecx(self.s(VECTOR)).args([0]),
        )
        .await;
        *vector = self.vector_at(self.s(VECTOR));
    }

    async fn gather(&mut self, body: &mut ObjectRecord, object: u32) -> bool {
        // `205be0`: the kernel over guest memory
        // (`sim_objects::vehicle_gather`), the body flushed before and read
        // again after; it fills the contact buffer.
        self.flush(body);
        let entry = self.scratch.base;
        let mut rt = Rt::new(&self.cx, entry);
        let al = vehicle_gather::gather(&mut rt, entry, self.s(CONTACTS), object).await;
        self.reload(body);
        al != 0
    }

    async fn physics(&mut self, body: &mut ObjectRecord, object: u32, kind: u16, cell: f32) {
        // Each type is a kernel over guest memory
        // (`sim_objects::vehicle_physics`), the body flushed before and read
        // again after; its guest callees go below the scratch frame, and
        // each ends in the contact solver `2056e0`, a kernel it calls
        // directly. A kernel that writes its stack arguments' slots (`f1cd0`,
        // `f1f80`, the solver) enters below the words retail's call would
        // push, written there first, so the update's frame keeps its bytes.
        let buffer = self.s(CONTACTS);
        let target = self.u32_at(JUMP_TABLE + 4 * u32::from(kind));
        if target == 0xf00e9 {
            // Type 2: no physics of its own.
            return;
        }
        let base = self.scratch.base;
        let push = |host: &Self, words: &[u32]| {
            let entry = base.wrapping_sub(4 * words.len() as u32 + 4);
            host.put(entry.wrapping_add(4), words);
            entry
        };
        self.flush(body);
        match target {
            0xf007f => {
                let entry = push(&*self, &[buffer]);
                let mut rt = Rt::new(&self.cx, entry);
                vehicle_physics::human_tank::human_tank(&mut rt, entry, object, buffer).await;
            }
            0xf0090 => {
                let entry = push(&*self, &[object, buffer]);
                let mut rt = Rt::new(&self.cx, entry);
                vehicle_physics::human_jeep::human_jeep(&mut rt, entry, object, buffer).await;
            }
            0xf00a0 => {
                let mut rt = Rt::new(&self.cx, base);
                vehicle_physics::human_plane::human_plane(&mut rt, base, object, buffer).await;
            }
            0xf00b0 => {
                let mut rt = Rt::new(&self.cx, base);
                vehicle_physics::alien_scout::alien_scout(&mut rt, base, object, buffer, cell.to_bits()).await;
            }
            0xf00c5 => {
                let mut rt = Rt::new(&self.cx, base);
                vehicle_physics::alien_fighter::alien_fighter(&mut rt, base, object, buffer).await;
            }
            0xf00d5 => {
                let entry = base.wrapping_sub(0x18);
                let mut rt = Rt::new(&self.cx, entry);
                vehicle_physics::solve::pushed(&mut rt, entry, [object, buffer, 0, 0, 0]).await;
            }
            other => unimplemented!("vehicle: type {kind}'s jump table entry {other:#x} is none of the cases of efde0"),
        }
        self.reload(body);
    }

    async fn create_vehicle_specific_effects(&mut self, body: &mut ObjectRecord, object: u32) {
        // `f6010`: the definition's type picks the callee, which takes the
        // object on the stack alone (type 3 `f6060`, type 4 `f62f0`, any
        // other nothing). Both are kernels over guest memory
        // (`sim_objects::vehicle_effects`): the body is flushed before and
        // read again after, as for a guest call, and their guest callees
        // go below the scratch frame.
        let d = self.definition_address(body.field(ObjectCore::DEFINITION).raw());
        let kind = self.u16_at(d + 0x1f0) as i16;
        if kind != 3 && kind != 4 {
            return;
        }
        self.flush(body);
        let entry = self.scratch.base;
        let mut rt = Rt::new(&self.cx, entry);
        if kind == 3 {
            vehicle_effects::type3(&mut rt, entry, object).await;
        } else {
            vehicle_effects::type4(&mut rt, entry, object).await;
        }
        self.reload(body);
    }

    async fn compute_airborne_ticks(&mut self, body: &mut ObjectRecord, _object: u32) {
        // `f6bd0`: the kernel over the working copy and the contact buffer;
        // no guest call.
        let d = self.definition_address(body.field(ObjectCore::DEFINITION).raw());
        let kind = self.u16_at(d + 0x1f0) as i16;
        let counts = (self.u32_at(d + 0x2e8) as i32, self.u32_at(d + 0x2f0) as i32);
        let k = self.f32_at(K_CONTACT_LIMIT);
        let contacts = GuestContacts { host: self, base: self.s(CONTACTS) };
        vehicle_leaves::contact_counters(body, kind, counts, k, &contacts);
    }

    async fn unit_driven_by_ai(&mut self, body: &mut ObjectRecord, _object: u32) -> bool {
        vehicle::carrier_word_set(body, |carrier| {
            let target = self.u32_at(self.header(carrier.raw()) + 8);
            self.u32_at(target + 0x12c)
        })
    }

    async fn pow(&mut self, base: f64, exponent: f32) -> f32 {
        let r = self
            .off("pow 372d48", GuestCall::new(POW).st(f80_from_f64(base)).st(f80_from_f32(exponent)))
            .await;
        f32_from_f80(r.st0.unwrap_or_else(|| panic!("vehicle: pow 372d48 left nothing in st(0)")))
    }

    async fn pull(&mut self, body: &mut ObjectRecord, object: u32, vector: &[f32; 3]) {
        // `b77d0` with no second vector.
        let first = VecRef { addr: self.s(VECTOR), v: *vector };
        let threshold = self.f32_at(K_WAKE);
        vehicle_leaves::impulse(self, body, object, Some(first), None, threshold).await;
    }

    async fn game_behaviour(
        &mut self,
        body: &mut ObjectRecord,
        object: u32,
        def: &Definition,
        game: sim_objects::movement::MovementModel,
    ) {
        // Only the vehicle's game's behaviour, for a definition it claims
        // (the loaded map's format table), runs; past a retail root lies
        // whatever follows it (docs/games/h3/vehicles.md).
        let format = sim_tags::formats::of(body.field(ObjectCore::DEFINITION).raw());
        let behaviours = vehicle_behaviour::registered();
        let Some(behaviour) = behaviours.for_vehicle(game, format) else {
            return;
        };
        // The definition's words, read through a handle of its own: the guest
        // calls below borrow the host.
        let cx = self.cx.clone();
        let address = def.address;
        let word = move |at: u32| cx.read(|m| m.u32(address.wrapping_add(at))).unwrap_or(0);
        if !behaviour.applies(&word) {
            return;
        }
        // `ba1d0(object, &linear, &angular)`, then `b77d0` with both.
        let (linear, angular) = (self.s(VECTOR), self.s(VECTOR + 0x18));
        self.on(body, "root velocity ba1d0", GuestCall::new(ROOT_VELOCITY).eax(object).ecx(linear).args([angular]))
            .await;
        let before = vehicle_behaviour::Motion {
            linear: self.vector_at(linear),
            angular: self.vector_at(angular),
            forward: body.field(ObjectCore::FORWARD),
            up: body.field(ObjectCore::UP),
        };
        // Body `+348` bit 4: boosting (the human plane `f2360` scales its speeds by it).
        let boosting = body.part_field(sim_objects::vehicle::VehiclePart::STATE) >> 4 & 1 != 0;
        // The pilot's lift input (`body +1b8`, the third axis `ef070` reads)
        // and the root's height, for a behaviour that holds a rise target.
        let rise = vehicle_behaviour::Rise {
            input: body.field(Off::<f32>::new(0x1b8)).clamp(-1.0, 1.0),
            height: body.field(ObjectCore::POSITION)[2],
            gravity: -GRAVITY,
        };
        let tick = vehicle_behaviour::Tick {
            dt: self.clock().step,
            power: 1.0,
            boost: boosting.then_some(1.0),
            rise: Some(rise),
            object,
            // The unit's desired aim: a vehicle body carries the unit part.
            aim: (body.body.len() >= sim_objects::unit_part::BODY_OFFSET + sim_objects::UnitPart::SIZE)
                .then(|| body.unit_field(sim_objects::UnitPart::DESIRED_AIM))
                .and_then(|aim| vehicle_behaviour::aim_error(aim, before.forward, before.up)),
        };
        let after = behaviour.step(&word, before, tick);
        if after == before {
            return;
        }
        let threshold = self.f32_at(K_WAKE);
        let first = VecRef { addr: linear, v: after.linear };
        let second = VecRef { addr: angular, v: after.angular };
        vehicle_leaves::impulse(self, body, object, Some(first), Some(second), threshold).await;
    }

    fn step_tags(&mut self, f: &mut dyn FnMut(&dyn sim_tags::TagBytes)) -> bool {
        // The loaded map's tags over guest memory, as the tag store reads them.
        self.cx.read(|m| f(&sim_objects::defs::GuestTags(m)));
        true
    }

    fn step_structure(&mut self, f: &mut dyn FnMut(&sim_objects::steps::StructureView<'_>)) -> bool {
        // The active structure, its tables read once per structure
        // (crate::step_structure); the step borrows them for the call. The
        // water is taken before the memory is, so neither lock waits on the
        // other.
        let waves = crate::level_water::current().filter(|w| !w.is_empty());
        let tick = self.clock().tick;
        self.cx.read(|m| crate::step_structure::lend_with(m, waves.as_deref().map(|w| (w, tick)), f))
    }

    async fn step_velocity(&mut self, body: &mut ObjectRecord, object: u32, linear: [f32; 3], angular: [f32; 3]) {
        // `b77d0` with both vectors, as a game behaviour hands its motion
        // back (docs/games/h1/physics.md, "Havok interplay").
        let threshold = self.f32_at(K_WAKE);
        let first = VecRef { addr: self.s(VECTOR), v: linear };
        let second = VecRef { addr: self.s(VECTOR + 0x18), v: angular };
        vehicle_leaves::impulse(self, body, object, Some(first), Some(second), threshold).await;
    }

    async fn step_sound(&mut self, body: &mut ObjectRecord, object: u32, sound: StepSound, scale: f32) {
        // The definition's sound, started on the object by `189060` with
        // the registers `f6670` hands it for the suspension sound (the
        // globals `[4687a8]`, `[468788]`) and the tag in `ebx`, the object
        // in `edx` (`sim_device`'s trigger sound): stack object, no node,
        // the scale. A definition with no such sound plays none, as `f6670`.
        let def = self.definition_address(body.field(ObjectCore::DEFINITION).raw());
        let tag = self.u32_at(def + if sound == StepSound::Suspension { DEF_SUSPENSION_SOUND } else { DEF_CRASH_SOUND });
        if tag == NONE {
            return;
        }
        let call = GuestCall::new(vehicle_contact_sound::callee::PLAY_SOUND)
            .eax(self.u32_at(vehicle_contact_sound::global::SOUND_EAX))
            .ecx(self.u32_at(vehicle_contact_sound::global::SOUND_ECX))
            .ebx(tag)
            .edx(object)
            .args([object, NONE, scale.to_bits()]);
        self.on(body, "step sound 189060", call).await;
    }

    async fn step_collision_damage(&mut self, body: &mut ObjectRecord, object: u32, scale: f32) {
        // The falling damage block's vehicle environment collision damage
        // (`[[4e034c] + 144] + 2c`, its datum at `+30`; the riders' is the
        // block's `+24`, `matg`): `d6660`'s record, its scale at `+54` (as the
        // damage part's arm writes it, `sim_effects::damage::record`), then
        // `d7b80` on the vehicle itself.
        let globals = self.u32_at(points::GLOBALS_TAG.base);
        let effect = self.u32_at(self.u32_at(globals + 0x144) + FALLING_VEHICLE_COLLISION);
        if effect == NONE {
            return;
        }
        self.child_record(body, effect).await;
        self.put(self.record + 0x54, &[scale.to_bits()]);
        self.child_apply(body, Datum(object)).await;
    }

    async fn step_material_effect(
        &mut self,
        body: &mut ObjectRecord,
        object: u32,
        point: u8,
        material: Option<&'static str>,
        position: [f32; 3],
        direction: [f32; 3],
        scale: f32,
        wheel: Option<u8>,
        slip: f32,
        speed: f32,
        metallic: bool,
    ) {
        // Halo 2 plays a vehicle's ground contacts through its friction
        // points' activity entries (`2078f0` from the friction loop,
        // `0x20738c` and `0x2073c5`): each point keeps its own entry and
        // each pair of tyre and ground materials one more. `228f30` sorts
        // them each tick ([`sort_point`], [`sort_pair`]); `2294a0` makes a
        // point's effects (kind 14 rolling, 13 skidding, `1883e0` on the
        // tyre's material and the ground's, `175fa0`) and a pair's sounds
        // (loops, `18a6c0`; a skidding pair's the alternate), once the kind
        // has held for 3 ticks (`+0x91`), moves the effects each tick
        // (`17b030`) and stops the loops and destroys the effects
        // (`22a060`, `177260`) when the contact ends.
        //
        // A stepped vehicle has no activity entries, so this host keeps
        // the holds itself ([`Contact`]): a point's here, its pair's in
        // [`Self::step_contacts_end`] once every point has sorted. The loops
        // are owned by the vehicle (`188f90`, owner type 1, flag bit 0 with
        // the level at `+8`, which the sound pass reads instead of the
        // object's function; a row whose object is gone the pass stops
        // itself, `18c19c`).
        //
        // A point the definition gives no friction point (a hull point, or
        // any point of a vehicle whose definition has none: a converted
        // Halo 1 vehicle Halo 1's step drives) plays as Halo 1 plays every
        // sliding point (`0x37330`): the definition's vehicle material
        // effects ([`point_contact`]).
        let def = self.definition_address(body.field(ObjectCore::DEFINITION).raw());
        let count = self.u32_at(def + DEF_FRICTION_POINTS);
        let foot = self.u32_at(def + DEF_VEHICLE_MATERIAL_EFFECTS);
        let wheel = match point_contact(wheel, count, foot, metallic) {
            PointContact::Friction(wheel) => wheel,
            PointContact::Foot { foot, kind } => {
                return self.step_foot_contact(body, object, def, point, material, position, direction, scale, foot, kind).await;
            }
            // A hull point with neither holds nothing, as Halo 2's.
            PointContact::None if wheel.is_none() => return,
            PointContact::None => {
                return logging::gap!(
                    (),
                    "vehicle: a stepped vehicle's wheel {wheel:?} has no friction point (the definition has {count}) and the definition names no vehicle material effects; it plays none"
                );
            }
        };
        let at = self.u32_at(def + DEF_FRICTION_POINTS + 4) + wheel * FRICTION_POINT;
        let tyre = u32::from(self.u16_at(at + FRICTION_MATERIAL));
        let difference = f32::from_bits(self.u32_at(at + FRICTION_SLIP));
        let Some(ground) = self.contact_material(body, position, material).await else {
            return;
        };
        // `0x207196`: the slip past the difference, none below it.
        let excess = slip - difference;
        let excess = if 0.0 > excess { 0.0 } else { excess };
        let kind = sort_point(speed, excess);
        contacts::note(object, Sorted { tyre, ground, kind, position });
        let key = (object, u32::from(point));
        match kind {
            Some((kind, level)) => {
                let size = u32::from(self.u8_at(def + DEF_EFFECT_SIZE));
                let hold = Hold { object, key, tyre, foot: NONE, ground, kind, level, size, sounds: false, effects: true };
                self.contact_hold(hold, position, direction).await;
            }
            None => {
                if let Some(c) = contacts::take(key) {
                    self.contact_release(c).await;
                }
            }
        }
    }

    async fn step_contacts_end(&mut self, body: &mut ObjectRecord, object: u32) {
        // Each material pair's sound hold from the points' sorts of the
        // tick ([`sort_pair`]), then `22a060` for every contact of this
        // vehicle no point or pair asked for this tick, and for any
        // vehicle's that has not stepped for two ticks (gone, or no longer
        // stepped).
        let mut pairs: Vec<(u32, u32, [f32; 3], Vec<(u32, f32)>)> = Vec::new();
        for s in contacts::drain(object) {
            let i = match pairs.iter().position(|p| p.0 == s.tyre && p.1 == s.ground) {
                Some(i) => i,
                None => {
                    pairs.push((s.tyre, s.ground, s.position, Vec::new()));
                    pairs.len() - 1
                }
            };
            pairs[i].3.extend(s.kind);
        }
        if !pairs.is_empty() {
            let def = self.definition_address(body.field(ObjectCore::DEFINITION).raw());
            let size = u32::from(self.u8_at(def + DEF_EFFECT_SIZE));
            for (tyre, ground, position, kinds) in pairs {
                let Some((kind, level)) = sort_pair(&kinds) else {
                    continue;
                };
                let key = (object, pair_key(tyre, ground));
                let hold = Hold { object, key, tyre, foot: NONE, ground, kind, level, size, sounds: true, effects: false };
                self.contact_hold(hold, position, [0.0, 0.0, 1.0]).await;
            }
        }
        let tick = self.clock().tick;
        for c in contacts::ended(object, tick) {
            self.contact_release(c).await;
        }
    }

    async fn step_effect(&mut self, body: &mut ObjectRecord, _object: u32, position: [f32; 3], forward: [f32; 3], normal: [f32; 3], scale: f32) {
        // `f6060`'s spawn at a hit (`vehicle_effects::type3`): the chain
        // point `1763a0` from the hit, ray and surface normal, then the
        // `0x60`-byte descriptor `175fa0` spawns: flags 4, the definition's
        // effect `+2a0` at `+4`, no object, marker or node, the chain point
        // at `+1c`, 6 at `+20`, the intensity at `+40` and `+44`, the two
        // colours. The scratch is the contact buffer's, which a stepped
        // vehicle does not gather.
        let def = self.definition_address(body.field(ObjectCore::DEFINITION).raw());
        let effect = self.u32_at(def + DEF_EFFECT);
        if effect == NONE {
            return;
        }
        let (chain, vectors, descriptor) = (self.s(STEP_CHAIN), self.s(STEP_VECTORS), self.s(STEP_DESCRIPTOR));
        let (words, call) = effect_chain(chain, vectors, position, forward, normal);
        self.put(vectors, words.as_flattened());
        self.on(body, "step effect chain point 1763a0", call).await;
        let mut d = [0u32; 0x18];
        d[0] = 4;
        d[1] = effect;
        d[2] = NONE;
        d[3] = NONE;
        d[4] = NONE;
        d[5] = 0x0000_ffff;
        d[6] = 0x0000_ffff;
        d[7] = chain;
        d[8] = 6;
        d[0x10] = scale.to_bits();
        d[0x11] = scale.to_bits();
        d[0x15] = 0xff80_8080;
        d[0x16] = 0xff80_8080;
        self.put(descriptor, &d);
        let call = GuestCall::new(vehicle_effects::callee::SPAWN).args([descriptor]);
        self.on(body, "step effect 175fa0", call).await;
    }

    fn step_markers(&mut self, body: &mut ObjectRecord, object: u32, name: &str) -> Option<Vec<Marker>> {
        // `b8d30(object, name, capacity)` with `cl` clear, run in Rust
        // (`engine::sim_native::marker::lookup`, docs/engine/engine/markers.md)
        // over the body as the kernel holds it: the records (`0x70` bytes,
        // the world forward at `+3c`, the position at `+60`) go to the
        // scratch. A name the map's strings do not hold names no marker.
        let id = self.cx.read(|m| crate::step_structure::string_id(m, name))?;
        let Some(id) = id else {
            return Some(Vec::new());
        };
        self.flush(body);
        let (out, stack) = (self.s(STEP_MARKERS), self.s(STEP_MARKER_STACK));
        let answer = self.cx.write(|m| {
            engine::sim_native::marker::lookup(&mut GuestBus(m), MARKER_MXCSR, stack, object, id, MARKERS, out)
        });
        let eax = answer.unwrap_or_else(|e| panic!("vehicle: the marker lookup b8d30 for {name} faulted: {e:?}"));
        // `ax` is the count; none found leaves the root frame and 0.
        let count = (eax as u16 as i16).clamp(0, MARKERS as i16) as u32;
        Some(
            (0..count)
                .map(|i| {
                    let record = out + 0x70 * i;
                    Marker { position: self.vector_at(record + 0x60), forward: self.vector_at(record + 0x3c) }
                })
                .collect(),
        )
    }

    async fn child_record(&mut self, _body: &mut ObjectRecord, link: u32) {
        // `d6660`: the damage record's initial bytes in the frame's slot.
        let record = damage::initial_record(
            link,
            self.u16_at(damage::INIT_WORD_7C),
            self.u16_at(damage::INIT_WORD_22),
            self.u32_at(damage::INIT_ONE),
        );
        let at = self.s(RECORD);
        fault("write", at, self.cx.write(|m| m.write(at, &record)));
        self.record = at;
    }

    async fn child_apply(&mut self, body: &mut ObjectRecord, child: Datum) {
        let record = self.record;
        self.on(body, "child apply d7b80", GuestCall::new(CHILD_APPLY).args([record, child.raw(), NONE, NONE, NONE, 0]))
            .await;
    }

    async fn object_set_model_state_property_per_region(&mut self, body: &mut ObjectRecord, object: u32, mask: u32) {
        self.on(body, "vehicle ba7f0", GuestCall::new(OBJECT_SET_MODEL_STATE_PROPERTY_PER_REGION).args([object, NONE, 0, mask])).await;
    }

    async fn post_state(&mut self, body: &mut ObjectRecord, object: u32) -> bool {
        self.on(body, "post state 113e40", GuestCall::new(POST_STATE).eax(object)).await.eax as u8 != 0
    }

    async fn wake_for_post(&mut self, body: &mut ObjectRecord, object: u32) {
        self.on(body, "wake for post bba20", GuestCall::new(points::OBJECT_WAKE_FOR_POST.base).eax(object)).await;
    }

    async fn unit_actions(&mut self, body: &mut ObjectRecord, object: u32) -> bool {
        self.on(body, "unit actions e6830", GuestCall::new(points::UNIT_ACTIONS_UPDATE.base).args([object]))
            .await
            .eax as u8
            != 0
    }

    async fn unit_animation(&mut self, body: &mut ObjectRecord, object: u32, words: [u32; 3]) -> bool {
        self.put(self.s(VECTOR), &words);
        self.on(body, "unit animation state 111650", GuestCall::new(UNIT_ANIMATION).args([object, self.s(VECTOR)]))
            .await
            .eax as u8
            != 0
    }

    async fn object_get_center_of_mass(&mut self, body: &mut ObjectRecord, object: u32) -> u32 {
        // `b9ef0` is `root_position` over the guest's memory; a root with no
        // node falls to `b9dd0`. Either way `eax` is the out block.
        let at = self.body_addr + 0x3d0;
        self.flush(body);
        let position =
            fault("object position", object, self.cx.read(|m| sim_objects::object_position::root_position(m, object)));
        match position {
            Some(words) => {
                self.put(at, &words);
                self.reload(body);
            }
            None => {
                self.on(body, "vehicle position b9dd0", GuestCall::new(OBJECT_GET_ORIGIN).eax(object).esi(at)).await;
            }
        }
        at
    }
}

/// `f6bd0`'s view of the contact buffer and the physics components.
struct GuestContacts<'a> {
    host: &'a VehicleCalls,
    base: u32,
}

impl ContactFlags for GuestContacts<'_> {
    fn first_flag(&self, i: u32) -> u8 {
        self.host.u8_at(self.base + 0x110 + 0xa8 * i)
    }
    fn second_flag(&self, i: u32) -> u8 {
        self.host.u8_at(self.base + 0xb90 + 0xd8 * i)
    }
    fn component_word(&self, component: u32) -> u32 {
        self.host.u32_at(VehicleHost::component(self.host, component & 0xffff) + 0x8c)
    }
}

impl AttachHost for VehicleCalls {
    fn cell(&mut self, v: f32) {
        self.put(self.s(CELL), &[v.to_bits()]);
    }

    async fn vehicle_is_running_trick(&mut self, body: &mut ObjectRecord, _object: u32) -> bool {
        // `f42f0`: the kernel over the working copy; no guest call.
        let t = self.u32_at(points::GAME_TIME.base);
        vehicle_leaves::trick_running(body, self.f32_at(t + 4), self.f32_at(K_TRICK_SHORT), self.f32_at(K_TRICK_LONG))
    }

    async fn vehicle_update_control_classic(&mut self, body: &mut ObjectRecord, _object: u32) {
        // `eec90`: the kernel over the working copy; the CRT's `pow` is its
        // one guest call. The follow value goes to the cell.
        let t = self.u32_at(points::GAME_TIME.base);
        let d = self.definition_address(body.field(ObjectCore::DEFINITION).raw());
        let k = vehicle_follow::FollowK {
            one: self.f32_at(K_ONE),
            minus_one: self.f32_at(0x0045_dbcc),
            scale: self.f32_at(0x0045_dc54),
            low: self.f32_at(0x0045_df50),
            high: self.f32_at(0x0045_dddc),
            zero_value: self.f64_at(0x0045_dcc0).to_bits(),
            factor: self.f64_at(0x0045_e0a0).to_bits(),
            trick_short: self.f32_at(K_TRICK_SHORT),
            trick_long: self.f32_at(K_TRICK_LONG),
        };
        let floats = |host: &Self, at: u32| [0, 4, 8, 12].map(|o| host.f32_at(at + o));
        let i = vehicle_follow::FollowInputs {
            k,
            step: self.f32_at(t + 4),
            ramp: floats(self, d + 0x1d4),
            rates_a: floats(self, d + 0x1f4),
            rates_b: floats(self, d + 0x22c),
            d204: self.f32_at(d + 0x204),
            d208: self.f32_at(d + 0x208),
            d210: self.f32_at(d + 0x210),
            d250: self.f32_at(d + 0x250),
            d254: self.f32_at(d + 0x254),
        };
        let value = vehicle_follow::follow(self, body, &i).await;
        self.put(self.s(CELL), &[value.to_bits()]);
    }

    async fn vehicle_update_control_tank(&mut self, body: &mut ObjectRecord, _object: u32) {
        // `ef070`: the kernel over the working copy; no guest call.
        let d = self.definition_address(body.field(ObjectCore::DEFINITION).raw());
        let t = self.u32_at(points::GAME_TIME.base);
        let dir = self.u32_at(G_DEFAULT_DIRECTION);
        let k = vehicle_steer::SteerK {
            one: self.f32_at(K_ONE),
            epsilon: self.f32_at(K_WAKE),
            wide: self.f32_at(0x0045_e098),
            turn_pos: self.f32_at(0x0045_df50),
            turn_neg: self.f32_at(0x0045_dddc),
            low: self.f32_at(0x0045_dfe0),
            high: self.f32_at(0x0045_e01c),
            scale: self.f32_at(0x0045_e094),
            fast: self.f32_at(0x0045_df88),
        };
        let i = vehicle_steer::SteerInputs {
            k,
            default_dir: [self.f32_at(dir), self.f32_at(dir + 4)],
            d220: self.f32_at(d + 0x220),
            rates: [0, 4, 8, 12].map(|o| self.f32_at(d + 0x22c + o)),
            step: self.f32_at(t + 4),
        };
        vehicle_steer::steer(body, &i);
    }

    async fn slide(&mut self, body: &mut ObjectRecord, direction: f32, step: f32) {
        // `2053c0`: the kernel over the lean in the working copy.
        let d = self.definition_address(body.field(ObjectCore::DEFINITION).raw());
        let rates = [0, 4, 8, 12].map(|o| self.f32_at(d + 0x1f4 + o));
        let lean = Off::<f32>::new(0x3dc);
        let next = vehicle_leaves::slide(body.field(lean), rates, self.f32_at(K_ONE), direction, step);
        body.set_field(lean, next);
    }
}

impl FollowHost for VehicleCalls {
    async fn pow_st0(&mut self, base: f64, exponent: f32) -> [u8; 10] {
        let r = self
            .off("pow 372d48", GuestCall::new(POW).st(f80_from_f64(base)).st(f80_from_f32(exponent)))
            .await;
        r.st0.unwrap_or_else(|| panic!("vehicle: pow 372d48 left nothing in st(0)"))
    }
}

impl ImpulseHost for VehicleCalls {
    fn place(&mut self, first: Option<&VecRef>, second: Option<&VecRef>) {
        for v in first.into_iter().chain(second) {
            self.put(v.addr, &v.v.map(f32::to_bits));
        }
    }

    async fn object_set_velocities_internal(&mut self, body: &mut ObjectRecord, object: u32, first: u32, second: u32) {
        self.on(body, "impulse b7740", GuestCall::new(OBJECT_SET_VELOCITIES_INTERNAL).eax(object).ecx(first).edi(second).args([0])).await;
    }

    async fn havok_object_set_velocities(&mut self, body: &mut ObjectRecord, object: u32, first: u32, second: u32) {
        self.on(body, "impulse 1c4b00", GuestCall::new(HAVOK_OBJECT_SET_VELOCITIES).eax(object).ebx(first).args([second, 1])).await;
    }

    async fn object_set_at_rest(&mut self, body: &mut ObjectRecord, object: u32) {
        self.on(body, "impulse b9b90", GuestCall::new(REATTACH).edx(0).args([object])).await;
    }

    async fn wake(&mut self, body: &mut ObjectRecord, object: u32) {
        self.on(body, "impulse wake b7360", GuestCall::new(points::OBJECT_WAKE.base).eax(object)).await;
    }

    async fn wake_for_post(&mut self, body: &mut ObjectRecord, object: u32) {
        self.on(body, "impulse wake for post bba20", GuestCall::new(points::OBJECT_WAKE_FOR_POST.base).eax(object))
            .await;
    }

    async fn velocity(&mut self, body: &mut ObjectRecord, object: u32) -> [f32; 3] {
        let (linear, angular) = (self.s(VECTOR), self.s(VECTOR + 0x18));
        self.on(body, "root velocity ba1d0", GuestCall::new(ROOT_VELOCITY).eax(object).ecx(linear).args([angular]))
            .await;
        self.vector_at(linear)
    }
}

/// `efde0 (object: stack 0) -> al`; `ret 4`.
pub async fn update_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let (body_addr, mut body) = VehicleCalls::record(&cx, object);
    assert!(
        body.body.len() >= vehicle::BODY_END,
        "vehicle: the object {object:#x}'s body of {} bytes is shorter than a vehicle's {:#x}",
        body.body.len(),
        vehicle::BODY_END
    );
    let mut host = VehicleCalls::new(cx, body_addr, &body);
    let eax = vehicle::update(&mut host, &mut body, object).await;
    host.flush(&body);
    Ok(Ret::new(eax, 4))
}

/// `f1320 (object: eax) -> al`; `ret`. Exit `eax`: the tag offset with `al`
/// the answer.
pub async fn gate_entry(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let (body_addr, body) = VehicleCalls::record(&cx, object);
    let host = VehicleCalls::new(cx, body_addr, &body);
    let datum = body.field(ObjectCore::DEFINITION);
    let def = host.definition(datum);
    let al = vehicle::gate(body.field(ObjectCore::DAMAGE_FLAGS), &def);
    Ok(Ret::new(((datum.raw() & 0xffff) << 4 & !0xff) | u32::from(al), 0))
}

/// `f06c0 (buffer: eax)`; `ret`.
pub async fn reset_entry(cx: Cx) -> EntryResult {
    let buffer = cx.entry().eax;
    cx.write(|m| vehicle::reset_contacts(m, buffer))
        .unwrap_or_else(|e| panic!("vehicle: reset the contacts at {buffer:#x}: {e:?}"));
    Ok(Ret::new(buffer, 0))
}

/// `f1cd0 (object: ebx; contacts: stack 0)`; `ret 4`: the kernel
/// `vehicle_physics::human_tank` over guest memory, its guest callees below its
/// frame.
pub async fn tread_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let buffer = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp);
    let eax = vehicle_physics::human_tank::human_tank(&mut rt, e.esp, e.ebx, buffer).await;
    Ok(Ret::new(eax, 4))
}

/// `f1f80 (object: stack 0, contacts: stack 1)`; `ret 8`: the kernel
/// `vehicle_physics::human_jeep`.
pub async fn wheel_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, buffer) = (cx.arg(0)?, cx.arg(1)?);
    let mut rt = Rt::new(&cx, e.esp);
    let eax = vehicle_physics::human_jeep::human_jeep(&mut rt, e.esp, object, buffer).await;
    Ok(Ret::new(eax, 8))
}

/// `2056e0 (object, contacts, fraction, force, torque: stack 0 to 4)`;
/// `ret 14h`: the kernel `vehicle_physics::solve`.
pub async fn solve_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let args = [cx.arg(0)?, cx.arg(1)?, cx.arg(2)?, cx.arg(3)?, cx.arg(4)?];
    let [object, buffer, fraction, force, torque] = args;
    let mut rt = Rt::new(&cx, e.esp);
    let eax = vehicle_physics::solve::solve(&mut rt, e.esp, object, buffer, fraction, force, torque).await;
    Ok(Ret::new(eax, 0x14))
}

/// The points this replaces, and the vehicle
/// physics functions the update's kernels call directly.
pub const REPLACED: [&points::Point; 8] = [
    &points::VEHICLE_UPDATE,
    &points::VEHICLE_UPDATE_GATE,
    &points::VEHICLE_CONTACTS_RESET,
    &points::VEHICLE_POSE_CHANNELS,
    &points::VEHICLE_POSE_CALLBACK,
    &points::VEHICLE_TREAD_UPDATE,
    &points::VEHICLE_WHEEL_UPDATE,
    &points::VEHICLE_CONTACT_SOLVE,
];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[GUEST_CALLS, pose::GUEST_CALLS, crate::sim_vehicle_forces::GUEST_CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    // No arm of any of them runs its guest body: a case a kernel cannot
    // make panics by name, and the callees are declared in [`TYPED`].
    b.raw()
        .implement_async(&points::VEHICLE_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(update_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::VEHICLE_UPDATE_GATE, LABEL, |cx| -> EntryFuture { Box::pin(gate_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::VEHICLE_CONTACTS_RESET, LABEL, |cx| -> EntryFuture {
            Box::pin(reset_entry(cx))
        })
        .replaces_guest();
    b.raw()
        .implement_async(&points::VEHICLE_POSE_CHANNELS, LABEL, |cx| -> EntryFuture {
            Box::pin(pose::channels_entry(cx))
        })
        .replaces_guest();
    b.raw()
        .implement_async(&points::VEHICLE_POSE_CALLBACK, LABEL, |cx| -> EntryFuture {
            Box::pin(pose::callback_entry(cx))
        })
        .replaces_guest();
    b.raw()
        .implement_async(&points::VEHICLE_TREAD_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(tread_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::VEHICLE_WHEEL_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(wheel_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::VEHICLE_CONTACT_SOLVE, LABEL, |cx| -> EntryFuture { Box::pin(solve_entry(cx)) })
        .replaces_guest();
}

mod pose;
pub(crate) mod water;

#[cfg(test)]
mod leaf_tests;
#[cfg(test)]
mod body_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod effect_tests;
#[cfg(test)]
mod sound_tests;
#[cfg(test)]
mod gather_tests;
#[cfg(test)]
mod physics_tests;
#[cfg(test)]
mod delete_tests;
#[cfg(test)]
mod type_tests;
#[cfg(test)]
mod solve_tests;
#[cfg(test)]
mod forces_tests;

/// A stepped vehicle's contact hold, as one of `2294a0`'s activity
/// entries ([`VehicleCalls::step_material_effect`]): the kind its
/// sounds and effects were made for (14 rolling, 13 skidding, 0 none made
/// yet), its ground's global material, its two loop rows and two effects
/// (each a handle or none), the tick it was last asked for, and the ticks
/// in a row it has rolled or skidded (the entry's `+0x91`, which must pass
/// 2 before `2294a0` makes anything).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Contact {
    pub(crate) kind: u32,
    pub(crate) material: u32,
    pub(crate) rows: [u32; 2],
    pub(crate) effects: [u32; 2],
    pub(crate) tick: u32,
    pub(crate) ticks: u8,
}

impl Contact {
    /// A contact nothing has been made for yet.
    pub(crate) fn pending(tick: u32) -> Self {
        Contact { kind: 0, material: NO_MATERIAL, rows: [NONE; 2], effects: [NONE; 2], tick, ticks: 0 }
    }
}

/// What a contact's tick asks of its hold ([`VehicleCalls::contact_hold`]):
/// the vehicle, the hold's key, the tyre's global material, the object
/// material effects `1883e0` is handed (`ebx`, -1 for a friction point's),
/// the ground's global material, the kind and level, the definition's
/// size class, and which of the sounds (a material pair's) and effects (a
/// point's) it makes.
#[derive(Clone, Copy, Debug)]
struct Hold {
    object: u32,
    key: (u32, u32),
    tyre: u32,
    foot: u32,
    ground: u32,
    kind: u32,
    level: f32,
    size: u32,
    sounds: bool,
    effects: bool,
}

/// A friction point's sort this tick, kept for its material pair's sound
/// hold ([`sort_pair`]): the tyre's and the ground's global materials,
/// the kind and level ([`sort_point`]) and the point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sorted {
    pub(crate) tyre: u32,
    pub(crate) ground: u32,
    pub(crate) kind: Option<(u32, f32)>,
    pub(crate) position: [f32; 3],
}

/// `0x45dc1c`: the speed past which a contact rolls or skids (0.05).
const SORT_MOVING: f32 = f32::from_bits(0x3d4c_cccd);
/// `0x45dc70`: the slip under which a moving friction point rolls (0.001).
const SORT_NO_SLIP: f32 = f32::from_bits(0x3a83_126f);
/// `0x45dc18`: the speed over slip past which a friction point still rolls (8).
const SORT_RATIO: f32 = f32::from_bits(0x4100_0000);
/// `0x45dda8`: the speed of a friction point's full rolling level (7).
const SORT_ROLL_TOP: f32 = f32::from_bits(0x40e0_0000);
/// `0x45dc10`: the slip of a full skidding level (4).
const SORT_SKID_TOP: f32 = f32::from_bits(0x4080_0000);
/// `0x45e294`: the skidding level's scale (`1 / (4 - 0.05)`).
const SORT_SKID_SCALE: f32 = f32::from_bits(0x3e81_9ec9);

/// `228f30` for a friction point's own entry (`+0x0d` the point, `+0x0e`
/// clear): `speed` the body's linear speed (its rigid body's `+0x40`, less
/// the other body's at the point, none on the structure) and `excess` the
/// point's slip past its friction point's slip velocity difference (the
/// entry's `+0x44`, `0x207196`; the friction loop's slip `+0x90`, the
/// contact's velocity less what the wheel's roll explains). Moving past
/// 0.05 with no slip, or with the speed more than 8 times the slip, it
/// rolls (kind 2, `1883e0` kind 14) at the speed's share of 0.05 to 7;
/// otherwise slipping past 0.05 it skids (kind 3, kind 13) at the slip's
/// share of 0.05 to 4; otherwise neither (kind 1). A braking point
/// (`+0x0f`, the friction state's `+0x82`/`+0x83`) never rolls; a
/// stepped vehicle has none.
pub(crate) fn sort_point(speed: f32, excess: f32) -> Option<(u32, f32)> {
    if speed > SORT_MOVING && (SORT_NO_SLIP > excess || speed / excess > SORT_RATIO) {
        let s = if speed > SORT_ROLL_TOP { SORT_ROLL_TOP } else { speed };
        return Some((ROLLING, (s - SORT_MOVING) / (SORT_ROLL_TOP - SORT_MOVING)));
    }
    if excess > SORT_MOVING {
        let e = if excess > SORT_SKID_TOP { SORT_SKID_TOP } else { excess };
        return Some((SKIDDING, (e - SORT_MOVING) * SORT_SKID_SCALE));
    }
    None
}

/// `228f30` for a material pair's sound entry (`+0x0e` set, `0x2290c8`):
/// over the vehicle's friction point entries of the same tyre and ground
/// materials, it skids when as many or more skid than roll, at their mean
/// level; else it rolls when any roll, at theirs; else neither.
pub(crate) fn sort_pair(kinds: &[(u32, f32)]) -> Option<(u32, f32)> {
    let (mut rolls, mut roll) = (0u32, 0f32);
    let (mut skids, mut skid) = (0u32, 0f32);
    for &(kind, level) in kinds {
        if kind == SKIDDING {
            skids += 1;
            skid += level;
        } else if kind == ROLLING {
            rolls += 1;
            roll += level;
        }
    }
    if skids > 0 && skids >= rolls {
        Some((SKIDDING, skid / skids as f32))
    } else if rolls > 0 {
        Some((ROLLING, roll / rolls as f32))
    } else {
        None
    }
}

/// The key of a material pair's sound hold: past every mass point's.
pub(crate) fn pair_key(tyre: u32, ground: u32) -> u32 {
    0x8000_0000 | (tyre & 0x7fff) << 16 | (ground & 0xffff)
}

/// The contacts held, by object and mass point (or material pair,
/// [`pair_key`]), and each object's friction point sorts of the tick, for
/// the map epoch they were made in: a new map's tables hold none of the
/// old map's rows or effects, so a new epoch drops them all unreleased.
pub(crate) mod contacts {
    use super::{Contact, Sorted};
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Held {
        holds: HashMap<(u32, u32), Contact>,
        sorted: HashMap<u32, Vec<Sorted>>,
    }

    static HELD: Mutex<Option<(u64, Held)>> = Mutex::new(None);

    /// The ticks a contact outlives its vehicle's last step: a vehicle
    /// that has not stepped for longer is gone or no longer stepped.
    pub(crate) const STALE: u32 = 2;

    fn with<T>(f: impl FnOnce(&mut Held) -> T) -> T {
        let epoch = sim_world::map_epoch();
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        if !matches!(&*held, Some((e, _)) if *e == epoch) {
            *held = Some((epoch, Held::default()));
        }
        f(&mut held.as_mut().expect("set above").1)
    }

    /// The contact of `key`, taken out.
    pub(crate) fn take(key: (u32, u32)) -> Option<Contact> {
        with(|h| h.holds.remove(&key))
    }

    pub(crate) fn put(key: (u32, u32), c: Contact) {
        with(|h| h.holds.insert(key, c));
    }

    /// A friction point's sort of `object`'s tick, kept for its pair.
    pub(crate) fn note(object: u32, s: Sorted) {
        with(|h| h.sorted.entry(object).or_default().push(s));
    }

    /// `object`'s sorts of the tick, taken out.
    pub(crate) fn drain(object: u32) -> Vec<Sorted> {
        with(|h| h.sorted.remove(&object).unwrap_or_default())
    }

    /// The contacts that end after `object`'s step at `tick`, taken out:
    /// its own not asked for at `tick`, and any whose last tick is more
    /// than [`STALE`] ticks back.
    pub(crate) fn ended(object: u32, tick: u32) -> Vec<Contact> {
        with(|h| {
            let gone: Vec<(u32, u32)> = h
                .holds
                .iter()
                .filter(|((o, _), c)| (*o == object && c.tick != tick) || tick.wrapping_sub(c.tick) > STALE)
                .map(|(k, _)| *k)
                .collect();
            gone.into_iter().filter_map(|k| h.holds.remove(&k)).collect()
        })
    }
}
