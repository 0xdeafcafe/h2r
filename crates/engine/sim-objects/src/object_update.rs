//! The per-object updates `bc470` (pre-physics) and `bc820` (post-physics)
//! and the type dispatchers `108cd0` (slot `+44`), `109050` (`+6c`) and
//! `1090d0` (`+70`), as typed kernels over an [`UpdateHost`]
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Per-object updates and
//! type dispatchers").
//!
//! Each transcribes its retail body: the same reads and writes in the same
//! order, every callee a guest call made with retail's registers at
//! retail's `ESP`. `E` is a kernel's entry `ESP` (the return address); a
//! call is made with `ESP` at `low` before its arguments, so `low` is `E`
//! less the bytes retail pushed (its frame). The two updates recurse into
//! the children (body `+10`, then each child's next sibling `+c`) as Rust,
//! at the child's retail `E`; `bc820` runs `108cd0` as Rust the same way.
//! A type slot is the indirect call through the level's descriptor, or,
//! where the object's [`Kind`] has a typed kernel for that level's slot
//! in this crate and the descriptor holds retail's function there, that
//! kernel run as Rust at the `ESP` retail's call gives the callee
//! ([`rust_slot`], [`RustSlot`]).
//!
//! The caller-saved registers retail passes a callee are tracked in
//! [`Scratch`]: `eax` always (each callee answers one), `ecx` and `edx`
//! until a guest callee leaves its own in them, after which a call leaves
//! them unset (the CPU then holds the callee's, as retail's would).
//!
//! | Kernel | Retail | Frame | Guest calls |
//! |---|---|---|---|
//! | [`pre`] | `(object: stack 0) -> al`; `ret 4` | `10` | `bba20`, `a9570`, `1cd4e0`, `108c60`, `d5de0`, `be8e0`, `1ced00` |
//! | [`post`] | `(object: stack 0)`; `ret 4` | `2c` (`30` at `1d3920`) | `bc5e0`, `bd090`, `1d3920`, `bdef0`, `bef30`, `be1d0` |
//! | [`type_post_update`] | `(object: edi)`; `ret` | `4` | slot `+44 (object)`; as Rust: `dd990` (biped), `118b80` (creature) |
//! | [`type_pose`] | `(object: ebx, s0, s1, s2)`; `ret c` | `c` | slot `+6c (object, s0, s1, s2)`; as Rust: `112070` (biped, vehicle), `f0f50` (vehicle), `107000` (machine, control, light fixture) |
//! | [`type_after_root`] | `(object: ebx, matrix)`; `ret 4` | `c` | slot `+70 (object, matrix)`; as Rust: `112dc0` (biped, vehicle), `10a390` (scenery) |

use std::future::Future;
use std::pin::Pin;

use guest_layout::{Datum, DatumArray, ObjectHeader};
use guest_layout::tags::entry_layout;
use guest_layout::entry::{GuestCall, Regs};
use guest_layout::points;

use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::kind_state::{Kind, Level};
use crate::object_callouts::{GameGlobals, TypeDescriptor};
use crate::object_core::{ObjectCore, header_address, header_offset};
use crate::object_walks::DESCRIPTORS;
use crate::poses_crate::{self, DEVICE_FRAME, SCENERY_FRAME, SlotHost, VEHICLE_FRAME};
use crate::unit_slots::{self, UNIT_AFTER_ROOT_FRAME, UNIT_POSE_FRAME};

/// `bba20 (eax object)`: wake the object's root for the post walk.
pub const WAKE_FOR_POST: u32 = points::OBJECT_WAKE_FOR_POST.base;
/// `a9570 (eax object)`: the replicated transform.
pub const REPLICATED_TRANSFORM: u32 = points::OBJECT_REPLICATED_TRANSFORM.base;
/// `1cd4e0 (esi block) -> al`: the animation block's timers.
pub const ANIMATION_TICK: u32 = points::OBJECT_ANIMATION_TICK.base;
/// `108c60 (object) -> al`; `ret 4`: the type update dispatcher.
pub const TYPE_UPDATE: u32 = points::OBJECT_TYPE_UPDATE.base;
/// `d5de0 (object) -> al`; `ret 4`: the damage update.
pub const DAMAGE_UPDATE: u32 = points::OBJECT_DAMAGE_UPDATE.base;
/// `be8e0 (object) -> al`; `ret 4`: the change colours.
pub const CHANGE_COLORS: u32 = points::OBJECT_CHANGE_COLORS.base;
/// `1ced00 (edi record)`: the physics component's pre-physics step.
pub const COMPONENT_PRE_UPDATE: u32 = points::PHYSICS_COMPONENT_PRE_UPDATE.base;
/// `bc5e0 (object)`; `ret 4`: the component's transform into the object.
pub const COMPONENT_TRANSFORM: u32 = points::OBJECT_COMPONENT_TRANSFORM.base;
/// `bd090 (object)`; `ret 4`: the node matrices.
pub const NODE_MATRICES: u32 = points::OBJECT_NODE_MATRICES.base;
/// `1d3920 (record, mask, 0)`; `ret c`: the component's nodes.
pub const COMPONENT_NODES: u32 = points::PHYSICS_COMPONENT_NODES.base;
/// `bdef0 (object) -> al`; `ret 4`: the bounds.
pub const BOUNDS: u32 = points::OBJECT_BOUNDS.base;
/// `bef30 (object, 1, 1, 0, 0)`; `ret 14`: the attachments.
pub const ATTACHMENTS: u32 = points::OBJECT_ATTACHMENTS.base;
/// `be1d0 (eax object)`: the node matrices' notify.
pub const NODES_NOTIFY: u32 = points::OBJECT_NODES_NOTIFY.base;

/// Every guest function the kernels call by address; the type slots are
/// indirect, through the descriptors.
pub const GUEST_CALLS: [u32; 13] = [
    WAKE_FOR_POST,
    REPLICATED_TRANSFORM,
    ANIMATION_TICK,
    TYPE_UPDATE,
    DAMAGE_UPDATE,
    CHANGE_COLORS,
    COMPONENT_PRE_UPDATE,
    COMPONENT_TRANSFORM,
    NODE_MATRICES,
    COMPONENT_NODES,
    BOUNDS,
    ATTACHMENTS,
    NODES_NOTIFY,
];

/// `bc470`'s frame below `E`: `ebx`, `esi`, `edi`, `ebp` saved.
pub const PRE_FRAME: u32 = 0x10;
/// `bc820`'s: `sub esp, 20` (the node mask), then `ebp`, `esi`, `edi`.
pub const POST_FRAME: u32 = 0x2c;
/// `bc820`'s at `1d3920`: `ebx` saved too.
pub const POST_COMPONENT_FRAME: u32 = 0x30;
/// `bc820`'s node mask: `E-20`, eight dwords.
pub const POST_MASK: u32 = 0x20;
/// `108cd0`'s: `esi` saved (only when the list is not empty).
pub const TYPE_POST_FRAME: u32 = 4;
/// `109050`'s and `1090d0`'s: `ebp`, `esi`, `edi` saved.
pub const DISPATCH_FRAME: u32 = 0xc;

const NONE: u32 = u32::MAX;
/// The objects' and the physics components' data pointer.
const DATA: u32 = DatumArray::DATA.offset;
#[cfg(test)]
const HEADER_BYTES: u32 = ObjectHeader::SIZE;
const HEADER_FLAGS: u32 = ObjectHeader::FLAGS.offset;
/// Header flag bits: the object takes part in the update walks.
const HEADER_ACTIVE: u8 = 2;
/// Set when something woke the object since the pre update last ran; with
/// it clear and nothing changed, the pre update puts the object to sleep.
const HEADER_WOKEN: u8 = 4;
/// The object is attached to a parent and is updated through it.
const HEADER_ATTACHED: u8 = 0x20;
const HEADER_KIND: u32 = ObjectHeader::KIND.offset;
const HEADER_BODY: u32 = ObjectHeader::BODY.offset;
const NEXT_SIBLING: u32 = ObjectCore::NEXT_SIBLING.offset;
const FIRST_CHILD: u32 = ObjectCore::FIRST_CHILD.offset;
const BODY_KIND: u32 = ObjectCore::BODY_KIND.offset;
/// The stun timer.
const TIMER: u32 = ObjectCore::SLEEP_TIMER.offset;
const COMPONENT: u32 = ObjectCore::PHYSICS.offset;
const PHYSICS_FLAGS: u32 = ObjectCore::PHYSICS_FLAGS.offset;
const REPLICATED: u32 = ObjectCore::REPLICATION.offset;
const NODE_BYTES: u32 = ObjectCore::NODES_SIZE.offset;
const ANIMATION: u32 = ObjectCore::ANIMATION_MANAGER.offset;
/// The animation block's word `bc470` tests before `1cd4e0`.
const ANIMATION_STATE: u32 = 0x68;
const COMPONENT_BYTES: u32 = 0xa0;
const COMPONENT_FLAGS: u32 = 4;
/// The game globals' network mode byte (`[[4e6948]+c]`).
const MODE: u32 = GameGlobals::ROLE.offset;
/// A descriptor's ancestry list (descriptor pointers, null-terminated).
const ANCESTRY: u32 = TypeDescriptor::ANCESTRY.offset;
const POST_SLOT: u32 = 0x44;
const POSE_SLOT: u32 = 0x6c;
const AFTER_ROOT_SLOT: u32 = 0x70;
/// One node matrix record, the unit of `bc820`'s node mask.
const NODE_RECORD: u32 = 52;

/// Guest memory and guest calls.
pub trait UpdateHost: Send {
    fn read_u8(&self, at: u32) -> u8;
    fn read_u16(&self, at: u32) -> u16;
    fn read_u32(&self, at: u32) -> u32;
    fn write_u8(&mut self, at: u32, v: u8);
    fn write_u32(&mut self, at: u32, v: u32);
    /// Calls the guest function `c.target` with `ESP` at `low` before the
    /// call's arguments are pushed; the registers it answers in.
    fn call(&mut self, what: &'static str, low: u32, c: GuestCall) -> impl Future<Output = Regs> + Send;

    /// Sets the two bytes at `at`, low byte first.
    fn write_u16(&mut self, at: u32, v: u16) {
        let [lo, hi] = v.to_le_bytes();
        self.write_u8(at, lo);
        self.write_u8(at.wrapping_add(1), hi);
    }

    /// `142a60 (ecx parent, edx matrix; out matrix)` as Rust, for the
    /// scenery after-root `10a390`: the node matrix at `matrix` composed
    /// after the one at `parent`, written back over `matrix`.
    fn compose(&mut self, parent: u32, matrix: u32);

    /// The creature's post update `118b80` (`crate::creature::post_update`)
    /// as Rust, entered at `entry` (its return address; `object` at
    /// `entry+4`): its guest calls go below `entry` less its frame
    /// (`crate::creature::POST_FRAME`).
    fn creature_post_update(&mut self, entry: u32, object: u32) -> impl Future<Output = ()> + Send;

    /// The biped's post update `dd990` (`crate::biped::post::update`) as
    /// Rust, entered at `entry` (its return address; `object` at
    /// `entry+4`): its frames and guest calls go below `entry`.
    fn biped_post_update(&mut self, entry: u32, object: u32) -> impl Future<Output = ()> + Send;
}

/// A type slot's function that runs as Rust in the dispatchers: a typed
/// kernel of this crate, taken only when the descriptor's slot holds its
/// retail address ([`RustSlot::address`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RustSlot {
    /// `f0f50`, `vehi` slot `+6c`: [`poses_crate::vehicle_pose`].
    VehiclePose,
    /// `107000`, `devi` slot `+6c`: [`poses_crate::device_pose`].
    DevicePose,
    /// `10a390`, `scen` slot `+70`: [`poses_crate::scenery_after_root`].
    SceneryAfterRoot,
    /// `118b80`, `crea` slot `+44`: `crate::creature::post_update`, through
    /// [`UpdateHost::creature_post_update`].
    CreaturePostUpdate,
    /// `dd990`, `bipd` slot `+44`: `crate::biped::post::update`, through
    /// [`UpdateHost::biped_post_update`].
    BipedPostUpdate,
    /// `112070`, `unit` slot `+6c`: [`unit_slots::unit_pose`].
    UnitPose,
    /// `112dc0`, `unit` slot `+70`: [`unit_slots::unit_after_root`].
    UnitAfterRoot,
}

impl RustSlot {
    /// The retail function the kernel replaces.
    pub const fn address(self) -> u32 {
        match self {
            RustSlot::VehiclePose => points::VEHICLE_POSE.base,
            RustSlot::DevicePose => points::DEVICE_POSE.base,
            RustSlot::SceneryAfterRoot => points::SCENERY_AFTER_ROOT.base,
            RustSlot::CreaturePostUpdate => points::CREATURE_POST_UPDATE.base,
            RustSlot::BipedPostUpdate => points::BIPED_POST_UPDATE.base,
            RustSlot::UnitPose => points::SIM_UNIT_POSE.base,
            RustSlot::UnitAfterRoot => points::UNIT_AFTER_ROOT.base,
        }
    }

    /// The stack words retail's slot call pushes (the object first).
    pub const fn args(self) -> u32 {
        match self {
            RustSlot::VehiclePose | RustSlot::DevicePose | RustSlot::UnitPose => 4,
            RustSlot::SceneryAfterRoot | RustSlot::UnitAfterRoot => 2,
            RustSlot::CreaturePostUpdate | RustSlot::BipedPostUpdate => 1,
        }
    }
}

/// Retail's type slots in the three dispatchers' offsets (`+44`, `+6c`,
/// `+70`): the level, the offset, the function, and the kernel that runs
/// it as Rust (`None`: a guest call, whose function may itself be a typed
/// entry). A level and offset not listed holds no slot in retail.
pub const RETAIL_SLOTS: [(Level, u32, u32, Option<RustSlot>); 7] = [
    (Level::Biped, POST_SLOT, points::BIPED_POST_UPDATE.base, Some(RustSlot::BipedPostUpdate)),
    (Level::Creature, POST_SLOT, points::CREATURE_POST_UPDATE.base, Some(RustSlot::CreaturePostUpdate)),
    (Level::Unit, POSE_SLOT, points::SIM_UNIT_POSE.base, Some(RustSlot::UnitPose)),
    (Level::Vehicle, POSE_SLOT, points::VEHICLE_POSE.base, Some(RustSlot::VehiclePose)),
    (Level::Device, POSE_SLOT, points::DEVICE_POSE.base, Some(RustSlot::DevicePose)),
    (Level::Unit, AFTER_ROOT_SLOT, points::UNIT_AFTER_ROOT.base, Some(RustSlot::UnitAfterRoot)),
    (Level::Scenery, AFTER_ROOT_SLOT, points::SCENERY_AFTER_ROOT.base, Some(RustSlot::SceneryAfterRoot)),
];

/// The kernel that runs the slot at `off` of level `n` of the object's
/// ancestry as Rust: a `match` on the object's kind and that level, then
/// the slot's address held to the kernel's retail one, so a descriptor a
/// mod changed reaches its own function as a guest call. `None` for a type
/// byte past the table.
pub fn rust_slot(kind: Option<Kind>, n: u32, off: u32, slot: u32) -> Option<RustSlot> {
    let kind = kind?;
    let rust = match (kind, kind.level(n)?, off) {
        (Kind::Biped, Level::Biped, POST_SLOT) => RustSlot::BipedPostUpdate,
        (Kind::Creature, Level::Creature, POST_SLOT) => RustSlot::CreaturePostUpdate,
        (Kind::Biped | Kind::Vehicle, Level::Unit, POSE_SLOT) => RustSlot::UnitPose,
        (Kind::Vehicle, Level::Vehicle, POSE_SLOT) => RustSlot::VehiclePose,
        (Kind::Machine | Kind::Control | Kind::LightFixture, Level::Device, POSE_SLOT) => RustSlot::DevicePose,
        (Kind::Biped | Kind::Vehicle, Level::Unit, AFTER_ROOT_SLOT) => RustSlot::UnitAfterRoot,
        (Kind::Scenery, Level::Scenery, AFTER_ROOT_SLOT) => RustSlot::SceneryAfterRoot,
        // Weapon, equipment, garbage, projectile, sound scenery, crate:
        // every slot a guest call.
        _ => return None,
    };
    (slot == rust.address()).then_some(rust)
}

/// Guest memory and guest calls for a slot kernel run as Rust: each call
/// goes below `low` (the kernel's entry less its frame), through the
/// dispatcher's host.
struct SlotCalls<'a, H> {
    h: &'a mut H,
    low: u32,
}

impl<H: UpdateHost> GuestMem for SlotCalls<'_, H> {
    fn read_u8(&self, at: u32) -> u8 {
        self.h.read_u8(at)
    }
    fn read_u16(&self, at: u32) -> u16 {
        self.h.read_u16(at)
    }
    fn read_u32(&self, at: u32) -> u32 {
        self.h.read_u32(at)
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        self.h.write_u8(at, v)
    }
    fn write_u16(&mut self, at: u32, v: u16) {
        self.h.write_u16(at, v)
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        self.h.write_u32(at, v)
    }
    fn header(&self, h: Datum) -> u32 {
        let data = self.h.read_u32(self.h.read_u32(points::OBJECTS.base).wrapping_add(DATA));
        header_address(data, h.raw())
    }
    fn definition(&self, tag: u32) -> u32 {
        let tags = self.h.read_u32(points::TAG_ENTRIES.base);
        self.h.read_u32(entry_layout::data_field(tags, tag))
    }
    fn info(&mut self, h: Datum) -> u32 {
        logging::gap!(0, "type dispatcher: no slot kernel here asks d5b60 (object {:#x})", h.raw())
    }
    fn enter(&mut self, lowest: u32) {
        self.low = self.low.min(lowest);
    }
}

impl<H: UpdateHost> Callout for SlotCalls<'_, H> {
    async fn call(&mut self, what: &'static str, c: GuestCall) -> Regs {
        self.h.call(what, self.low, c).await
    }
}

impl<H: UpdateHost> SlotHost for SlotCalls<'_, H> {
    fn compose(&mut self, parent: u32, matrix: u32) {
        self.h.compose(parent, matrix)
    }
}

/// Runs `rust` as retail's slot call would enter it: `ESP` at `entry`
/// (`low` less the pushed arguments and the return address), the
/// arguments (`object`, then `rest`) at `entry+4` as retail pushed them.
/// The return address word is not written; no kernel reads it.
async fn run_slot<H: UpdateHost>(h: &mut H, rust: RustSlot, low: u32, object: u32, rest: [u32; 3]) {
    let entry = low.wrapping_sub(4 * (rust.args() + 1));
    h.write_u32(entry.wrapping_add(4), object);
    for (i, &v) in rest.iter().take(rust.args() as usize - 1).enumerate() {
        h.write_u32(entry.wrapping_add(8 + 4 * i as u32), v);
    }
    match rust {
        RustSlot::VehiclePose => {
            let mut s = SlotCalls { h, low: entry.wrapping_sub(VEHICLE_FRAME) };
            poses_crate::vehicle_pose(&mut s, entry, object, rest).await;
        }
        RustSlot::DevicePose => {
            let mut s = SlotCalls { h, low: entry.wrapping_sub(DEVICE_FRAME) };
            poses_crate::device_pose(&mut s, entry, object, rest).await;
        }
        RustSlot::SceneryAfterRoot => {
            let mut s = SlotCalls { h, low: entry.wrapping_sub(SCENERY_FRAME) };
            poses_crate::scenery_after_root(&mut s, object, rest[0]).await;
        }
        RustSlot::CreaturePostUpdate => h.creature_post_update(entry, object).await,
        RustSlot::BipedPostUpdate => h.biped_post_update(entry, object).await,
        RustSlot::UnitPose => {
            let mut s = SlotCalls { h, low: entry.wrapping_sub(UNIT_POSE_FRAME) };
            unit_slots::unit_pose(&mut s, entry, object, rest).await;
        }
        RustSlot::UnitAfterRoot => {
            let mut s = SlotCalls { h, low: entry.wrapping_sub(UNIT_AFTER_ROOT_FRAME) };
            unit_slots::unit_after_root(&mut s, object, rest[0]).await;
        }
    }
}

/// The caller-saved registers as retail holds them; `None` is a register
/// a guest callee left its own value in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scratch {
    pub eax: u32,
    pub ecx: Option<u32>,
    pub edx: Option<u32>,
}

impl Scratch {
    /// After a guest call: its `eax`, and leftovers in `ecx` and `edx`.
    fn after(r: Regs) -> Self {
        Scratch { eax: r.eax, ecx: None, edx: None }
    }

    /// `c` with `eax`, and `ecx` and `edx` where known.
    fn on(&self, c: GuestCall) -> GuestCall {
        let c = c.eax(self.eax);
        let c = match self.ecx {
            Some(v) => c.ecx(v),
            None => c,
        };
        match self.edx {
            Some(v) => c.edx(v),
            None => c,
        }
    }
}

/// `r` with its low byte `v`.
fn low_byte(r: u32, v: u8) -> u32 {
    (r & !0xff) | u32::from(v)
}

/// An optional register with its low byte `v` (a leftover stays one).
fn low_byte_of(r: Option<u32>, v: u8) -> Option<u32> {
    r.map(|r| low_byte(r, v))
}

type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// `bc470 (object) -> al`; `ret 4`, entered at `esp` with `ebx` and `edx`
/// as its caller left them (`bl` and `dl` are rewritten; the rest reaches
/// `bba20` and `a9570`). Answers the registers retail returns with.
///
/// Writes the header's address over its argument slot (`E+4`) and reads it
/// back at the end. An inactive header (flags bit 1 clear) answers 0, an
/// attached one (bit 5) 1. Otherwise: clears header bit 2; wakes the root
/// (body `+c0` bit 2); the replicated transform (modes 4 and 5, body `+d8`
/// bit 0); the animation block's timers (`+12a` not none and the block's
/// `+68` not none); the type update, damage update and change colours; the
/// children; the component's step (`+b4` not none, `+c0` bit 6); then the
/// stun timer (`+b3`) counts down and answers 1, or with nothing changed
/// (`al` of every callee 0) header bit 1 is cleared unless bit 2 is set.
pub fn pre<H: UpdateHost>(h: &mut H, esp: u32, ebx: u32, edx: Option<u32>, object: u32) -> Boxed<'_, Scratch> {
    Box::pin(async move {
        let low = esp.wrapping_sub(PRE_FRAME);
        let scaled = header_offset(object);
        let array = h.read_u32(points::OBJECTS.base);
        let header = h.read_u32(array.wrapping_add(DATA)).wrapping_add(scaled);
        let flags = h.read_u8(header.wrapping_add(HEADER_FLAGS));
        let ebx = ebx & !0xff;
        h.write_u32(esp.wrapping_add(4), header);
        if flags & HEADER_ACTIVE == 0 {
            return Scratch { eax: low_byte(array, 0), ecx: Some(header), edx };
        }
        if flags & HEADER_ATTACHED != 0 {
            return Scratch { eax: low_byte(array, 1), ecx: Some(header), edx };
        }
        let cleared = flags & !HEADER_WOKEN;
        let body = h.read_u32(header.wrapping_add(HEADER_BODY));
        h.write_u8(header.wrapping_add(HEADER_FLAGS), cleared);
        let bits = h.read_u8(body.wrapping_add(PHYSICS_FLAGS)) >> 2;
        let mut s = Scratch { eax: low_byte(array, cleared), ecx: Some(header), edx: low_byte_of(edx, bits) };
        let mut esi = scaled;
        if bits & 1 != 0 {
            s.eax = object;
            let c = s.on(GuestCall::new(WAKE_FOR_POST)).ebx(ebx).esi(esi).edi(object);
            s = Scratch::after(h.call("object pre update wake bba20", low, c).await);
        }
        let globals = h.read_u32(points::GAME_GLOBALS.base);
        s.eax = h.read_u8(globals.wrapping_add(MODE)) as i8 as i32 as u32;
        if matches!(s.eax, 4 | 5) && h.read_u8(body.wrapping_add(REPLICATED)) & 1 != 0 {
            s.eax = object;
            let c = s.on(GuestCall::new(REPLICATED_TRANSFORM)).ebx(ebx).esi(esi).edi(object);
            h.call("object pre update replicated transform a9570", low, c).await;
        }
        let data = h.read_u32(h.read_u32(points::OBJECTS.base).wrapping_add(DATA));
        let again = h.read_u32(data.wrapping_add(esi).wrapping_add(HEADER_BODY));
        s = Scratch { eax: NONE, ecx: Some(again), edx: Some(data) };
        let mut bl = 0u8;
        if h.read_u16(again.wrapping_add(ANIMATION)) != 0xffff {
            let offset = h.read_u16(body.wrapping_add(ANIMATION)) as i16 as i32 as u32;
            esi = body.wrapping_add(offset);
            let state = h.read_u32(esi.wrapping_add(ANIMATION_STATE));
            s.ecx = Some(state);
            if state != NONE {
                let c = s.on(GuestCall::new(ANIMATION_TICK)).ebx(ebx).esi(esi).edi(object);
                s = Scratch::after(h.call("object pre update animation tick 1cd4e0", low, c).await);
                bl = s.eax as u8;
            }
        }
        for (target, what) in [
            (TYPE_UPDATE, "object pre update type update 108c60"),
            (DAMAGE_UPDATE, "object pre update damage update d5de0"),
            (CHANGE_COLORS, "object pre update change colors be8e0"),
        ] {
            let c = s.on(GuestCall::new(target)).ebx(low_byte(ebx, bl)).esi(esi).edi(object).args([object]);
            s = Scratch::after(h.call(what, low, c).await);
            bl |= s.eax as u8;
        }
        esi = h.read_u32(body.wrapping_add(FIRST_CHILD));
        while esi != NONE {
            // `push esi; call bc470`: the child's argument and return address.
            let child_esp = low.wrapping_sub(8);
            h.write_u32(child_esp.wrapping_add(4), esi);
            s = pre(&mut *h, child_esp, low_byte(ebx, bl), s.edx, esi).await;
            bl |= s.eax as u8;
            let array = h.read_u32(points::OBJECTS.base);
            let data = h.read_u32(array.wrapping_add(DATA));
            let child_body = h.read_u32(header_address(data, esi).wrapping_add(HEADER_BODY));
            esi = h.read_u32(child_body.wrapping_add(NEXT_SIBLING));
            s = Scratch { eax: array, ecx: Some(data), edx: Some(child_body) };
        }
        let component = h.read_u32(body.wrapping_add(COMPONENT));
        s.eax = component;
        if component != NONE {
            let f = h.read_u8(body.wrapping_add(PHYSICS_FLAGS)) >> 6;
            s.ecx = low_byte_of(s.ecx, f);
            if f & 1 != 0 {
                let components = h.read_u32(points::PHYSICS_COMPONENTS.base);
                let data = h.read_u32(components.wrapping_add(DATA));
                let record = (component & 0xffff).wrapping_mul(COMPONENT_BYTES).wrapping_add(data);
                s.eax = data;
                s.edx = Some(components);
                let c = s.on(GuestCall::new(COMPONENT_PRE_UPDATE)).ebx(low_byte(ebx, bl)).esi(esi).edi(record);
                s = Scratch::after(h.call("object pre update component 1ced00", low, c).await);
            }
        }
        let timer = h.read_u8(body.wrapping_add(TIMER));
        if timer != 0 {
            h.write_u8(body.wrapping_add(TIMER), timer - 1);
            return Scratch { eax: low_byte(s.eax, 1), ..s };
        }
        if bl == 0 {
            let header = h.read_u32(esp.wrapping_add(4));
            s.ecx = Some(header);
            let flags = h.read_u8(header.wrapping_add(HEADER_FLAGS));
            if flags & HEADER_WOKEN == 0 {
                h.write_u8(header.wrapping_add(HEADER_FLAGS), flags & !HEADER_ACTIVE);
            }
        }
        Scratch { eax: low_byte(s.eax, bl), ..s }
    })
}

/// `bc820 (object)`; `ret 4`, entered at `esp` with the caller's `ebx`.
/// Answers the registers retail returns with (`eax` is `be1d0`'s).
///
/// With a physics component (`+b4`), its transform; then the node matrices,
/// or for a type 7 header (machine) with a component whose `+c0` bit 6 is
/// set and whose record's `+4` bit 15 is set, the component's nodes into
/// the node mask at `E-20`; the type post update (`108cd0`, as Rust);
/// `+c0` bit 1 takes bit 2 and bit 2 is cleared; the bounds; with header
/// bit 6 and the bounds' `al` 0, the attachments; the children; the notify.
pub fn post<H: UpdateHost>(h: &mut H, esp: u32, ebx: u32, object: u32) -> Boxed<'_, Scratch> {
    Box::pin(async move {
        let low = esp.wrapping_sub(POST_FRAME);
        let array = h.read_u32(points::OBJECTS.base);
        let data = h.read_u32(array.wrapping_add(DATA));
        let mut s = Scratch { eax: (object & 0xffff).wrapping_mul(3), ecx: Some(array), edx: Some(data) };
        let header = data.wrapping_add(s.eax.wrapping_mul(4));
        let body = h.read_u32(header.wrapping_add(HEADER_BODY));
        let mut edi = object;
        if h.read_u32(body.wrapping_add(COMPONENT)) != NONE {
            let c = s.on(GuestCall::new(COMPONENT_TRANSFORM)).ebx(ebx).esi(body).edi(edi).args([edi]);
            s = Scratch::after(h.call("object post update component transform bc5e0", low, c).await);
        }
        let kind = h.read_u8(header.wrapping_add(HEADER_KIND));
        s.ecx = low_byte_of(s.ecx, kind);
        s.eax = 1u32 << (kind & 31);
        if s.eax & 0x80 == 0 {
            let c = s.on(GuestCall::new(NODE_MATRICES)).ebx(ebx).esi(body).edi(edi).args([edi]);
            h.call("object post update node matrices bd090", low, c).await;
        } else {
            let component = h.read_u32(body.wrapping_add(COMPONENT));
            s.eax = component;
            if component != NONE {
                let f = h.read_u8(body.wrapping_add(PHYSICS_FLAGS)) >> 6;
                s.ecx = low_byte_of(s.ecx, f);
                if f & 1 != 0 {
                    let components = h.read_u32(points::PHYSICS_COMPONENTS.base);
                    s.edx = Some(components);
                    let record = h.read_u32(components.wrapping_add(DATA)).wrapping_add((component & 0xffff).wrapping_mul(COMPONENT_BYTES));
                    s.eax = h.read_u32(record.wrapping_add(COMPONENT_FLAGS)) >> 15;
                    if s.eax & 1 != 0 {
                        component_nodes(h, esp, body, record).await;
                    }
                    edi = h.read_u32(esp.wrapping_add(4));
                }
            }
        }
        s = type_post_update(&mut *h, low.wrapping_sub(4), ebx, edi).await;
        let old = h.read_u8(body.wrapping_add(PHYSICS_FLAGS));
        s.ecx = low_byte_of(s.ecx, old >> 2);
        let moved = (old & !2) | ((old & 4) >> 1);
        h.write_u8(body.wrapping_add(PHYSICS_FLAGS), moved & !4);
        let c = s.on(GuestCall::new(BOUNDS)).ebx(ebx).esi(body).edi(edi).args([edi]);
        s = Scratch::after(h.call("object post update bounds bdef0", low, c).await);
        if h.read_u8(header.wrapping_add(HEADER_FLAGS)) & 0x40 != 0 && s.eax as u8 == 0 {
            let c = s.on(GuestCall::new(ATTACHMENTS)).ebx(ebx).esi(body).edi(edi).args([edi, 1, 1, 0, 0]);
            s = Scratch::after(h.call("object post update attachments bef30", low, c).await);
        }
        let mut esi = h.read_u32(body.wrapping_add(FIRST_CHILD));
        while esi != NONE {
            // `push esi; call bc820`: the child's argument and return address.
            let child_esp = low.wrapping_sub(8);
            h.write_u32(child_esp.wrapping_add(4), esi);
            post(&mut *h, child_esp, ebx, esi).await;
            let array = h.read_u32(points::OBJECTS.base);
            let data = h.read_u32(array.wrapping_add(DATA));
            let child_body = h.read_u32(header_address(data, esi).wrapping_add(HEADER_BODY));
            esi = h.read_u32(child_body.wrapping_add(NEXT_SIBLING));
            s = Scratch { eax: array, ecx: Some(data), edx: Some(child_body) };
        }
        s.eax = edi;
        let c = s.on(GuestCall::new(NODES_NOTIFY)).ebx(ebx).esi(esi).edi(edi);
        Scratch::after(h.call("object post update nodes notify be1d0", low, c).await)
    })
}

/// `bc820`'s component branch: the node mask at `E-20` cleared for the
/// component's node count (body `+114` bytes, one bit per 52-byte record,
/// rounded up to dwords; `rep stosd`), then `1d3920(record, mask, 0)`.
async fn component_nodes<H: UpdateHost>(h: &mut H, esp: u32, body: u32, record: u32) -> Scratch {
    let bytes = h.read_u16(body.wrapping_add(NODE_BYTES)) as i16 as i32 as u32;
    let mut words = (bytes / NODE_RECORD).div_ceil(32);
    if words > POST_MASK / 4 {
        // Retail's `rep stosd` would run past the mask into its own frame.
        words = logging::gap!(
            POST_MASK / 4,
            "object post update: {words} mask dwords for {bytes:#x} node bytes (body {body:#x}) overrun the 8-dword mask; cleared 8"
        );
    }
    let mask = esp.wrapping_sub(POST_MASK);
    for i in 0..words {
        h.write_u32(mask.wrapping_add(4 * i), 0);
    }
    let c = GuestCall::new(COMPONENT_NODES)
        .eax(mask)
        .ecx(0)
        .edx(words * 4)
        .ebx(record)
        .esi(body)
        .edi(mask.wrapping_add(4 * words))
        .args([record, mask, 0]);
    Scratch::after(h.call("object post update component nodes 1d3920", esp.wrapping_sub(POST_COMPONENT_FRAME), c).await)
}

/// The descriptor of `object`'s type (`[468630 + 4 * (i8) body[+aa]]`),
/// the objects' data pointer the lookup leaves in `edx`, and the type as a
/// [`Kind`] (`None` past the table, which retail indexes all the same).
fn descriptor<H: UpdateHost>(h: &H, object: u32) -> (u32, u32, Option<Kind>) {
    let data = h.read_u32(h.read_u32(points::OBJECTS.base).wrapping_add(DATA));
    let body = h.read_u32(header_address(data, object).wrapping_add(HEADER_BODY));
    let byte = h.read_u8(body.wrapping_add(BODY_KIND));
    let kind = byte as i8 as i32 as u32;
    (h.read_u32(DESCRIPTORS.wrapping_add(kind.wrapping_mul(4))), data, Kind::from_type(byte))
}

/// `108cd0 (object: edi)`; `ret`, entered at `esp` with the caller's
/// `ebx`: slot `+44` of each level, called `(object)` with `ecx` the level,
/// `esi` the address of its entry, or run as Rust ([`rust_slot`]). `eax`
/// at return is the address of the list's terminating entry, `ecx` 0.
pub async fn type_post_update<H: UpdateHost>(h: &mut H, esp: u32, ebx: u32, object: u32) -> Scratch {
    let (desc, data, kind) = descriptor(h, object);
    let mut at = desc.wrapping_add(ANCESTRY);
    let mut level = h.read_u32(at);
    let mut edx = Some(data);
    let low = esp.wrapping_sub(TYPE_POST_FRAME);
    let mut n = 0u32;
    while level != 0 {
        let slot = h.read_u32(level.wrapping_add(POST_SLOT));
        if slot != 0 {
            if let Some(rust) = rust_slot(kind, n, POST_SLOT, slot) {
                run_slot(&mut *h, rust, low, object, [0; 3]).await;
            } else {
                let s = Scratch { eax: slot, ecx: Some(level), edx };
                let c = s.on(GuestCall::new(slot)).ebx(ebx).esi(at).edi(object).args([object]);
                h.call("object type post update slot", low, c).await;
            }
            // Either way the callee's `edx` is the CPU's now.
            edx = None;
        }
        n = n.wrapping_add(1);
        level = h.read_u32(at.wrapping_add(4));
        at = at.wrapping_add(4);
    }
    Scratch { eax: at, ecx: Some(0), edx }
}

/// The address of level `n`'s entry (`movsx edx, n16`), and `edx`.
fn level_at(desc: u32, n: u32) -> (u32, u32) {
    let edx = n as u16 as i16 as i32 as u32;
    (desc.wrapping_add(ANCESTRY).wrapping_add(edx.wrapping_mul(4)), edx)
}

/// `109050 (object: ebx, s0, s1, s2)`; `ret c`, entered at `esp`: slot
/// `+6c` of each level, called `(object, s0, s1, s2)` with `ecx` `s0` and
/// `edx` `s1` (read from the argument slots before each call), `esi` the
/// descriptor and `edi` the level's number, or run as Rust
/// ([`rust_slot`]). `eax` at return is the address of the list's
/// terminating entry.
pub async fn type_pose<H: UpdateHost>(h: &mut H, esp: u32, object: u32) -> Scratch {
    let (desc, data, kind) = descriptor(h, object);
    let s2 = h.read_u32(esp.wrapping_add(0xc));
    let low = esp.wrapping_sub(DISPATCH_FRAME);
    let (mut at, mut edx) = (desc.wrapping_add(ANCESTRY), data);
    let mut level = h.read_u32(at);
    let mut n = 0u32;
    while level != 0 {
        let slot = h.read_u32(level.wrapping_add(POSE_SLOT));
        if slot != 0 {
            let s1 = h.read_u32(esp.wrapping_add(8));
            let s0 = h.read_u32(esp.wrapping_add(4));
            if let Some(rust) = rust_slot(kind, n, POSE_SLOT, slot) {
                run_slot(&mut *h, rust, low, object, [s0, s1, s2]).await;
            } else {
                let c = GuestCall::new(slot).eax(slot).ecx(s0).edx(s1).ebx(object).esi(desc).edi(n).args([object, s0, s1, s2]);
                h.call("object type pose slot", low, c).await;
            }
        }
        n = n.wrapping_add(1);
        (at, edx) = level_at(desc, n);
        level = h.read_u32(at);
    }
    Scratch { eax: at, ecx: Some(0), edx: Some(edx) }
}

/// `1090d0 (object: ebx, matrix)`; `ret 4`, entered at `esp`: slot `+70`
/// of each level, called `(object, matrix)` with `ecx` the level, `edx`
/// the objects' data at level 0 and the level's number after, `esi` the
/// number and `edi` the descriptor, or run as Rust ([`rust_slot`]). `eax`
/// at return is the address of the list's terminating entry.
pub async fn type_after_root<H: UpdateHost>(h: &mut H, esp: u32, object: u32) -> Scratch {
    let (desc, data, kind) = descriptor(h, object);
    let matrix = h.read_u32(esp.wrapping_add(4));
    let low = esp.wrapping_sub(DISPATCH_FRAME);
    let (mut at, mut edx) = (desc.wrapping_add(ANCESTRY), data);
    let mut level = h.read_u32(at);
    let mut n = 0u32;
    while level != 0 {
        let slot = h.read_u32(level.wrapping_add(AFTER_ROOT_SLOT));
        if slot != 0 {
            if let Some(rust) = rust_slot(kind, n, AFTER_ROOT_SLOT, slot) {
                run_slot(&mut *h, rust, low, object, [matrix, 0, 0]).await;
            } else {
                let c = GuestCall::new(slot).eax(slot).ecx(level).edx(edx).ebx(object).esi(n).edi(desc).args([object, matrix]);
                h.call("object type after root slot", low, c).await;
            }
        }
        n = n.wrapping_add(1);
        (at, edx) = level_at(desc, n);
        level = h.read_u32(at);
    }
    Scratch { eax: at, ecx: Some(0), edx: Some(edx) }
}

#[cfg(test)]
mod tests;
