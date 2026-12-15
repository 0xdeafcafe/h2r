//! The vehicle update `efde0`, its gate `f1320` and its contact reset
//! `f06c0` as typed entries (docs/engine/sim-objects/object-update.md, "Typed guest
//! callouts"; slice K4 of docs/engine/sim-world/sim-world-design.md), replacing the
//! register-level bodies of `engine::sim_objects::vehicle`, the pose
//! channels `f0760` and `f06e0` ([`pose`]), and the vehicle physics types
//! `f1cd0` and `f1f80` with the contact solver `2056e0`
//! (`sim_objects::vehicle_physics::{f1cd0, f1f80, solve}`, which the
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
//! | material effect | a point that starts to slide: the definition's material effects (`obje +58`), kind 14 (a sliding contact's) at the global material `11c120` finds under the point (else the step's material by name), through `188180`; a rolling point plays nothing |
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
const B7740: u32 = 0x000b_7740;
const B1C4B00: u32 = 0x001c_4b00;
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
const BA7F0: u32 = 0x000b_a7f0;
const POST_STATE: u32 = 0x0011_3e40;
const UNIT_ANIMATION: u32 = 0x0011_1650;
/// `b9dd0` (`eax` the object, `esi` the out words): the position `b9ef0` answers when the root has no model node.
const B9DD0: u32 = 0x000b_9dd0;

/// A registered step's events and markers (`VehicleHost::step_*`): the
/// vehicle definition's suspension sound (`+288`, the one `f6670` reads),
/// crash sound (`+290`) and effect (`+2a0`, the one `f6060` reads), as tag
/// datums.
const DEF_SUSPENSION_SOUND: u32 = 0x288;
const DEF_CRASH_SOUND: u32 = 0x290;
const DEF_EFFECT: u32 = 0x2a0;
/// The object definition's material effects (`obje +58`, a `foot` datum;
/// the one Halo 2's contact effects `2284c0` test) and its effect size
/// class (`obje +1a`, a byte: small, medium, large; the activity entry's
/// `+0b`).
const DEF_MATERIAL_EFFECTS: u32 = 0x58;
const DEF_EFFECT_SIZE: u32 = 0x1a;
/// The material effect kind of a sliding contact: `228f30` sets an
/// activity entry's kind 2 for a contact sliding past its threshold and
/// `2285d0` asks `1883e0` for kind 14 (`0xe`) for it (kind 3, rolling,
/// is 13; an impact is 10 plus the size class).
const SLIDING: u32 = 14;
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
    B7740,
    B1C4B00,
    NODE_MATRIX,
    MOVER_APPLY,
    vehicle_contact_sound::addr::ITERATOR,
    vehicle_contact_sound::addr::SHAPE,
    vehicle_contact_sound::addr::PROBE,
    vehicle_contact_sound::addr::QUANTISE,
    vehicle_contact_sound::addr::SOUND,
    ROOT_VELOCITY,
    vehicle_gather::addr::ROW_PREPARE,
    vehicle_gather::addr::ROW_VALUE,
    vehicle_gather::addr::NORMALIZE,
    vehicle_gather::addr::ROW_FINISH,
    vehicle_gather::addr::ROW_PLACE,
    vehicle_physics::f1cd0::addr::ENGINE_LOAD,
    vehicle_physics::f1cd0::addr::ENGINE,
    vehicle_physics::f1cd0::addr::GEAR_POWER,
    vehicle_physics::f1cd0::addr::FRACTION,
    vehicle_physics::f1cd0::addr::CONTACTS,
    vehicle_physics::f1cd0::addr::AFTER,
    vehicle_physics::f1cd0::addr::FMOD,
    vehicle_physics::f1f80::addr::BEFORE,
    vehicle_physics::f1f80::addr::MATRIX,
    vehicle_physics::f1f80::addr::COMPOSE,
    vehicle_physics::f2360::addr::UNIT_SCALE,
    vehicle_physics::f2360::addr::INVERT,
    vehicle_physics::f2360::addr::MULTIPLY,
    vehicle_physics::f2360::addr::TRACE,
    vehicle_physics::f2360::addr::ORIENT,
    vehicle_physics::f4800::addr::TRICK_START,
    vehicle_physics::f4800::addr::A9120,
    vehicle_physics::f4800::addr::TRICK_STEP,
    vehicle_physics::f4800::addr::DIFFERENCE,
    vehicle_physics::f4800::addr::TIMER_TEST,
    vehicle_physics::f4800::addr::FRACTION,
    vehicle_physics::f4800::addr::PRODUCT,
    vehicle_physics::solve::addr::PRODUCT,
    vehicle_physics::solve::addr::TRANSPOSE,
    vehicle_physics::solve::addr::IMPULSE,
    vehicle_effects::addr::MARKERS,
    vehicle_effects::addr::SWEEP,
    vehicle_effects::addr::CONE,
    vehicle_effects::addr::FACE,
    vehicle_effects::addr::CHAIN_POINT,
    vehicle_effects::addr::SPAWN,
    impact::addr::EFFECTS,
    impact::addr::LEAF,
    POW,
    CHILD_APPLY,
    BA7F0,
    POST_STATE,
    points::OBJECT_WAKE_FOR_POST.base,
    points::UNIT_ACTIONS_UPDATE.base,
    UNIT_ANIMATION,
    B9DD0,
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
    let call = GuestCall::new(vehicle_effects::addr::CHAIN_POINT).eax(chain).ecx(vectors).edx(vectors + 12).args([vectors + 24]);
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
        let lift = self.f32_at(impact::addr::K_LIFT);
        let raised = [position[0], position[1], position[2] + lift];
        self.put(scratch, &raised.map(f32::to_bits));
        self.put(scratch + 0x10, &[u32::from(u16::MAX)]);
        let call = GuestCall::new(impact::addr::LEAF).ecx(location).edi(scratch).args([scratch + 0x10]);
        let hit = self.on(body, "step material leaf 11c120", call).await.eax & 0xff != 0;
        let word = self.u32_at(scratch + 0x10) & 0xffff;
        (hit && word != u32::from(u16::MAX)).then_some(word)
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

    async fn ef870(&mut self, body: &mut ObjectRecord, object: u32) -> bool {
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

    async fn efb60(&mut self, body: &mut ObjectRecord, _object: u32) -> bool {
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

    async fn f6670(&mut self, body: &mut ObjectRecord, object: u32, flag: u32) {
        // `f6670`: the kernel over guest memory
        // (`sim_objects::vehicle_contact_sound`), the body flushed before
        // and read again after; its guest callees go below the scratch.
        self.flush(body);
        let entry = self.scratch.base;
        let mut rt = Rt::new(&self.cx, entry);
        vehicle_contact_sound::contact_sound(&mut rt, entry, object, flag).await;
        self.reload(body);
    }

    async fn ba3d0(&mut self, body: &mut ObjectRecord, object: u32) {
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
                vehicle_physics::f1cd0::f1cd0(&mut rt, entry, object, buffer).await;
            }
            0xf0090 => {
                let entry = push(&*self, &[object, buffer]);
                let mut rt = Rt::new(&self.cx, entry);
                vehicle_physics::f1f80::f1f80(&mut rt, entry, object, buffer).await;
            }
            0xf00a0 => {
                let mut rt = Rt::new(&self.cx, base);
                vehicle_physics::f2360::f2360(&mut rt, base, object, buffer).await;
            }
            0xf00b0 => {
                let mut rt = Rt::new(&self.cx, base);
                vehicle_physics::f3010::f3010(&mut rt, base, object, buffer, cell.to_bits()).await;
            }
            0xf00c5 => {
                let mut rt = Rt::new(&self.cx, base);
                vehicle_physics::f4800::f4800(&mut rt, base, object, buffer).await;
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

    async fn f6010(&mut self, body: &mut ObjectRecord, object: u32) {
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

    async fn f6bd0(&mut self, body: &mut ObjectRecord, _object: u32) {
        // `f6bd0`: the kernel over the working copy and the contact buffer;
        // no guest call.
        let d = self.definition_address(body.field(ObjectCore::DEFINITION).raw());
        let kind = self.u16_at(d + 0x1f0) as i16;
        let counts = (self.u32_at(d + 0x2e8) as i32, self.u32_at(d + 0x2f0) as i32);
        let k = self.f32_at(K_CONTACT_LIMIT);
        let contacts = GuestContacts { host: self, base: self.s(CONTACTS) };
        vehicle_leaves::contact_counters(body, kind, counts, k, &contacts);
    }

    async fn cc380(&mut self, body: &mut ObjectRecord, _object: u32) -> bool {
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
        // Body `+348` bit 4: boosting (`f2360` scales its speeds by it).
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
        // (crate::step_structure); the step borrows them for the call.
        self.cx.read(|m| crate::step_structure::lend(m, f))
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
        let call = GuestCall::new(vehicle_contact_sound::addr::SOUND)
            .eax(self.u32_at(vehicle_contact_sound::addr::SOUND_EAX))
            .ecx(self.u32_at(vehicle_contact_sound::addr::SOUND_ECX))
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
        material: Option<&'static str>,
        position: [f32; 3],
        direction: [f32; 3],
        scale: f32,
        _metal: bool,
        rolling: bool,
    ) {
        // Halo 2 plays a vehicle's ground contacts through its contact
        // holds: the friction points' contacts (the type physics' tail
        // `206090`, through `2078f0`) and the hull's Havok contacts each
        // keep an activity entry that `228f30` sorts every tick into
        // rolling (kind 3) or sliding (kind 2) and `2294a0` plays: on a
        // slide's start `2284c0`/`2285d0` look up the definition's material
        // effects (`obje +58`) for kind 14 at the contact's global material
        // (`1883e0`), spawn the effects and start the sounds as loops owned
        // by the entry (`18a6c0`), which `22a060` stops when the slide ends.
        // A rolling entry spawns nothing and loops the material's rolling
        // sound.
        //
        // A stepped vehicle runs neither, so a sliding point takes the
        // one-shot spawner over the same lookup, `188180` (the biped's
        // landing, `sim_objects::biped::impact`), once when the vehicle
        // starts to slide: the effects and sounds of kind 14 for the
        // surface's material, the definition's size class, at the point,
        // along the direction. The held loop and a rolling tyre's loop are
        // named gaps. A definition with no material effects plays none, as
        // `2284c0`. Halo 2's kind 14 is one for every contact, so `metal`
        // has nothing to choose.
        if rolling {
            return logging::gap!(
                (),
                "vehicle: a registered step's rolling tyre plays no rolling loop (Halo 2's contact hold kind 3, 2294a0)"
            );
        }
        let def = self.definition_address(body.field(ObjectCore::DEFINITION).raw());
        let effects = self.u32_at(def + DEF_MATERIAL_EFFECTS);
        if effects == NONE || !slide_starts(object, self.clock().tick) {
            return;
        }
        let vectors = self.s(STEP_VECTORS);
        self.put(vectors, &position.map(f32::to_bits));
        self.put(vectors + 0x10, &direction.map(f32::to_bits));
        let location = self.body_addr + OBJECT_LOCATION;
        let index = match self.surface_material(body, location, position, vectors + 0x20).await {
            Some(i) => i,
            None => match material {
                // The surface under the point has no material word: the
                // one the step names, as `2285d0` takes the contact's.
                None => NO_MATERIAL,
                Some(name) => match self.cx.read(|m| crate::step_structure::global_material_index(m, name)) {
                    Some(Some(i)) => u32::from(i),
                    found => {
                        return logging::gap!(
                            (),
                            "vehicle: a registered step's material effect names {name}, which the loaded globals {}; it plays none",
                            if found.is_none() { "cannot be read for" } else { "do not hold" }
                        );
                    }
                },
            },
        };
        let size = u32::from(self.u8_at(def + DEF_EFFECT_SIZE));
        let forward = self.u32_at(impact::addr::FORWARD_VECTOR);
        let call = GuestCall::new(impact::addr::EFFECTS)
            .eax(vectors)
            .ecx(vectors + 0x10)
            .args([effects, object, SLIDING, size, index, forward, location, scale.to_bits()]);
        self.on(body, "step material effect 188180", call).await;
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
        let call = GuestCall::new(vehicle_effects::addr::SPAWN).args([descriptor]);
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

    async fn ba7f0(&mut self, body: &mut ObjectRecord, object: u32, mask: u32) {
        self.on(body, "vehicle ba7f0", GuestCall::new(BA7F0).args([object, NONE, 0, mask])).await;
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

    async fn b9ef0(&mut self, body: &mut ObjectRecord, object: u32) -> u32 {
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
                self.on(body, "vehicle position b9dd0", GuestCall::new(B9DD0).eax(object).esi(at)).await;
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

    async fn f42f0(&mut self, body: &mut ObjectRecord, _object: u32) -> bool {
        // `f42f0`: the kernel over the working copy; no guest call.
        let t = self.u32_at(points::GAME_TIME.base);
        vehicle_leaves::trick_running(body, self.f32_at(t + 4), self.f32_at(K_TRICK_SHORT), self.f32_at(K_TRICK_LONG))
    }

    async fn eec90(&mut self, body: &mut ObjectRecord, _object: u32) {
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

    async fn ef070(&mut self, body: &mut ObjectRecord, _object: u32) {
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

    async fn b7740(&mut self, body: &mut ObjectRecord, object: u32, first: u32, second: u32) {
        self.on(body, "impulse b7740", GuestCall::new(B7740).eax(object).ecx(first).edi(second).args([0])).await;
    }

    async fn b1c4b00(&mut self, body: &mut ObjectRecord, object: u32, first: u32, second: u32) {
        self.on(body, "impulse 1c4b00", GuestCall::new(B1C4B00).eax(object).ebx(first).args([second, 1])).await;
    }

    async fn b9b90(&mut self, body: &mut ObjectRecord, object: u32) {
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
/// `vehicle_physics::f1cd0` over guest memory, its guest callees below its
/// frame.
pub async fn tread_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let buffer = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp);
    let eax = vehicle_physics::f1cd0::f1cd0(&mut rt, e.esp, e.ebx, buffer).await;
    Ok(Ret::new(eax, 4))
}

/// `f1f80 (object: stack 0, contacts: stack 1)`; `ret 8`: the kernel
/// `vehicle_physics::f1f80`.
pub async fn wheel_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, buffer) = (cx.arg(0)?, cx.arg(1)?);
    let mut rt = Rt::new(&cx, e.esp);
    let eax = vehicle_physics::f1f80::f1f80(&mut rt, e.esp, object, buffer).await;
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

/// The points whose register-level bodies this replaces, and the vehicle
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

/// The tick each stepped vehicle last slid on, for the map epoch it slid
/// in: a slide starts on a tick when the vehicle did not slide on the one
/// before ([`VehicleCalls::step_material_effect`]).
static SLIDES: std::sync::Mutex<Option<(u64, std::collections::HashMap<u32, u32>)>> = std::sync::Mutex::new(None);

/// Whether `object`'s slide starts at `tick`: true on the first sliding
/// tick after one without, false on any later point or tick of the same
/// slide.
fn slide_starts(object: u32, tick: u32) -> bool {
    let epoch = sim_world::map_epoch();
    let mut held = SLIDES.lock().unwrap_or_else(|e| e.into_inner());
    if !matches!(&*held, Some((e, _)) if *e == epoch) {
        *held = Some((epoch, std::collections::HashMap::new()));
    }
    let slides = &mut held.as_mut().expect("set above").1;
    let last = slides.insert(object, tick);
    !matches!(last, Some(t) if t == tick || t.wrapping_add(1) == tick)
}
