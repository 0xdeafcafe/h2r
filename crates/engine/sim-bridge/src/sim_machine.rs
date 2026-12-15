//! The machine update `1152e0` as typed Rust over typed guest callouts
//! (docs/engine/sim-objects/object-update.md, "Typed guest callouts"), replacing the
//! register-level body that was `engine::sim_objects::machine`.
//!
//! The kernel is `sim_objects::machine::update`, `async` over
//! [`MachineHost`]. [`MachineCalls`] is the live host: it reads the body,
//! the definition, the object table and the door tables through the
//! entry's [`Cx`] and makes each callout one awaited guest call
//! ([`crate::callouts`]). The two x87 sequences (the cycling rate and the
//! door's `fistp` word) run on the `x87` crate's state at the control word
//! `0x027f`, the one the guest runs under; the typed entry leaves the
//! guest's x87 stack and registers as it found them.
//!
//! The retail frame is `0xd8` bytes under the entry's `ESP` (`sub esp, c8`
//! and four pushes); the callees that write through a pointer are given
//! the addresses retail's frame had: the marker block at `+28`, the basis
//! at `+64`, the centre copy at `+88` and the visit's `16`-word result
//! buffer at `+98`.
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `1d24a0` component update | `ecx` the component, stack: component, value | none |
//! | `1c6620` driver reset | `esi` the record, stack: value | none |
//! | `1c6920` driver play | `esi` the record, stack: value, driver, `0xbf600`, object | none |
//! | `b58c0` attach effect | stack: effect, `0x400` | none |
//! | `107520` notify | stack: object | none |
//! | `bb050` spatial visit | stack: 1, 3, location, centre, radius, buffer, 16 | `ax` the count |
//! | `b8d30` marker | `ebx` the marker block, stack: object, the marker name, 1 | `ax` |
//! | `b9fc0` basis | `eax` object, `esi` the basis block | none |
//! | `1071e0` group set | stack: group, value | none ([`Leaves::Guest`] only) |
//! | `bd020` object reset | stack: object | none |
//! | `115b10` machine awake | `eax` object, stack: 0 | none |
//! | `bba20` wake for post | `eax` object | `eax` |
//! | `115c70` machine asleep | `eax` object | `eax` |
//!
//! The group set is Rust, `sim_objects::device_use::group_set` over
//! [`UseCalls::below`] (its frame under the machine's), unless the host
//! is built with [`Leaves::Guest`]: the differential against the lifted
//! update keeps it a seeded guest call on both sides.
//!
//! The lifted C is `/Volumes/Builds/h2recomp/image/src/shard_00115.c`.

use guest_layout::RecordImage;
use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::memory::MemFault;
use guest_layout::points;
use hooks::Builder;
use sim_objects::device::DeviceAnimation;
use sim_objects::machine::{
    self, Ancestor, CALLBACK, Candidate, CycleRate, Facing, MachineDefinition, MachineDoor, MachineHost,
    MachineState, at,
};
use x87::abi::{self as fp, arith_op, src_kind};

use crate::callouts::{Scratch, call};
use crate::sim_device::DEVICE_GROUPS;
use crate::sim_device_use::{Leaves, UseCalls};

/// The label of the entry.
pub const LABEL: &str = "machine: typed";

/// The structure whose `+220` holds the entry word table (`+c`).
pub(crate) const INDEX_OWNER: u32 = 0x004e_0348;
/// The word array the door writes per entry (base `+28`).
pub(crate) const DOOR_WORDS: u32 = 0x004e_d288;
/// The bit set the door sets or clears per entry.
pub(crate) const DOOR_BITS: u32 = 0x004f_93a4;
/// The threshold below which a position or rate counts as zero.
const EPSILON: u32 = 0x0045_dbdc;
/// The scale of the words the door writes.
const WORD_SCALE: u32 = 0x0045_dca4;
/// The marker name `b8d30` looks up.
const MARKER: u32 = 0x0700_0686;
/// The x87 control word the guest runs under.
const CONTROL: u16 = 0x027f;

const COMPONENT_UPDATE: u32 = 0x001d_24a0;
const DRIVER_RESET: u32 = 0x001c_6620;
const DRIVER_PLAY: u32 = 0x001c_6920;
const ATTACH_EFFECT: u32 = 0x000b_58c0;
const NOTIFY: u32 = 0x0010_7520;
const MARKER_GET: u32 = 0x000b_8d30;
const BASIS: u32 = 0x000b_9fc0;
const GROUP_SET: u32 = 0x0010_71e0;
const OBJECT_RESET: u32 = 0x000b_d020;
const AWAKE: u32 = 0x0011_5b10;
const ASLEEP: u32 = 0x0011_5c70;

/// Every guest function the entry calls: the lift keeps them although the
/// replaced body was their caller (docs/recompiler/emit/lift-pruning.md).
pub const GUEST_CALLS: &[u32] = &[
    COMPONENT_UPDATE, DRIVER_RESET, DRIVER_PLAY, ATTACH_EFFECT, NOTIFY, MARKER_GET, BASIS, OBJECT_RESET,
    AWAKE, ASLEEP,
];

/// Retail's frame under the entry's `ESP`, and where it keeps what the
/// callees fill.
const FRAME: u32 = 0xd8;
const MARKER_BLOCK: u32 = 0x28;
const BASIS_BLOCK: u32 = 0x64;
const CENTRE_COPY: u32 = 0x88;
const VISIT_BUFFER: u32 = 0x98;
/// The visit's capacity, in words.
const VISIT_CAPACITY: u32 = 16;

/// The live host: the object, and its body, read through the entry's
/// `Cx`; whether the ported leaves run as Rust or as guest calls.
pub struct MachineCalls {
    pub cx: Cx,
    pub object: u32,
    pub body: u32,
    pub leaves: Leaves,
}

impl MachineCalls {
    fn u32_at(&self, addr: u32) -> u32 {
        self.cx.read(|m| m.u32(addr)).unwrap_or_else(|e| panic!("machine: read {addr:#x}: {e:?}"))
    }

    fn u16_at(&self, addr: u32) -> u16 {
        self.cx.read(|m| m.u16(addr)).unwrap_or_else(|e| panic!("machine: read {addr:#x}: {e:?}"))
    }

    fn u8_at(&self, addr: u32) -> u8 {
        self.cx.read(|m| m.u8(addr)).unwrap_or_else(|e| panic!("machine: read {addr:#x}: {e:?}"))
    }

    fn f32_at(&self, addr: u32) -> f32 {
        f32::from_bits(self.u32_at(addr))
    }

    fn bytes_at(&self, addr: u32, len: usize) -> Vec<u8> {
        self.cx.read(|m| m.bytes(addr, len)).unwrap_or_else(|e| panic!("machine: read {addr:#x}+{len:#x}: {e:?}"))
    }

    fn put(&self, addr: u32, bytes: &[u8]) {
        self.cx.write(|m| m.write(addr, bytes)).unwrap_or_else(|e| panic!("machine: write {addr:#x}: {e:?}"));
    }

    /// The object table's data pointer.
    fn table(&self) -> u32 {
        self.cx
            .read(|m| -> Result<u32, MemFault> {
                let array = m.u32(points::OBJECTS.base)?;
                m.u32(array.wrapping_add(DATA))
            })
            .unwrap_or_else(|e| panic!("machine: the object table: {e:?}"))
    }

    /// The header of a datum (`slot * 0xc` into the table).
    fn header(&self, datum: u32) -> u32 {
        self.table().wrapping_add((datum & 0xffff) * 12)
    }

    /// The definition of the body at `body`: the tag entry of its datum.
    fn definition_of(&self, body: u32) -> u32 {
        let datum = self.u32_at(body);
        let entries = self.u32_at(points::TAG_ENTRIES.base);
        self.u32_at(entries.wrapping_add((datum & 0xffff) << 4).wrapping_add(8))
    }

    /// Retail's frame, the block the callees' pointers lie in.
    fn frame(&self) -> Scratch {
        Scratch { base: self.cx.entry().esp.wrapping_sub(FRAME), bytes: FRAME }
    }

    fn time(&self) -> u32 {
        self.u32_at(points::GAME_TIME.base)
    }
}

/// The x87 state a sequence starts from: empty, under the guest's control
/// word.
fn fpu() -> fp::X87Abi {
    fp::X87Abi { control: CONTROL, ..Default::default() }
}

impl MachineHost for MachineCalls {
    fn object(&self) -> u32 {
        self.object
    }

    fn body_address(&self) -> u32 {
        self.body
    }

    fn state(&self) -> MachineState {
        MachineState::from_retail(&self.bytes_at(self.body + at::STATE, MachineState::SIZE))
    }

    fn door(&self) -> MachineDoor {
        MachineDoor::from_retail(&self.bytes_at(self.body + at::DOOR, MachineDoor::SIZE))
    }

    fn definition(&self) -> MachineDefinition {
        let def = self.definition_of(self.body);
        MachineDefinition::from_retail(&self.bytes_at(def + at::DEFINITION, MachineDefinition::SIZE))
    }

    fn config(&self) -> u16 {
        self.u16_at(self.body + 0xc0)
    }

    fn component(&self) -> u32 {
        self.u32_at(self.body + 0xb4)
    }

    fn effect(&self) -> u32 {
        self.u32_at(self.body + 0xd4)
    }

    fn animation_record(&self) -> DeviceAnimation {
        DeviceAnimation::from_retail(&self.bytes_at(self.body + at::ANIMATION, DeviceAnimation::SIZE))
    }

    fn driver(&self) -> Option<u32> {
        let manager = self.u16_at(self.body + 0x12a);
        (manager != 0xffff).then(|| self.body.wrapping_add(manager as i16 as i32 as u32))
    }

    fn dt(&self) -> f32 {
        self.f32_at(self.time().wrapping_add(4))
    }

    fn tick(&self) -> u32 {
        self.u32_at(self.time().wrapping_add(8))
    }

    fn network_mode(&self) -> u8 {
        self.u8_at(self.u32_at(points::GAME_GLOBALS.base).wrapping_add(0xc))
    }

    fn epsilon(&self) -> f32 {
        self.f32_at(EPSILON)
    }

    fn word_scale(&self) -> f32 {
        self.f32_at(WORD_SCALE)
    }

    fn group_value(&self, group: u32) -> f32 {
        let array = self.u32_at(DEVICE_GROUPS);
        let data = self.u32_at(array.wrapping_add(DATA));
        self.f32_at(data.wrapping_add((group & 0xffff) * 12 + 4))
    }

    fn parent(&self) -> u32 {
        self.u32_at(self.body + 0x14)
    }

    fn fallback_radius(&self) -> f32 {
        self.f32_at(self.body + 0x3c)
    }

    fn candidate(&self, datum: u32) -> Candidate {
        let header = self.header(datum);
        let body = self.u32_at(header + 8);
        let def = self.definition_of(body);
        Candidate {
            kind: self.u8_at(header + 3),
            definition_bit_20: self.u32_at(def + 0x1ec) >> 20 & 1 != 0,
            body_bit_2: self.u8_at(body + 0x10a) >> 2 & 1 != 0,
            definition_bit_14: self.u32_at(def + 0xbc) >> 14 & 1 != 0,
            group: self.u32_at(body + 0x13c),
            position: [self.f32_at(body + 0x30), self.f32_at(body + 0x34), self.f32_at(body + 0x38)],
        }
    }

    fn ancestor(&self, datum: u32) -> Ancestor {
        let header = self.header(datum);
        let body = self.u32_at(header + 8);
        Ancestor { post: self.u8_at(header + 2) & 4 != 0, parent: self.u32_at(body + 0x14) }
    }

    /// `fld 1; fsub power; fmul rate_zero; fld rate_one; fmul power;
    /// faddp; fst`, then `fabs` and the compare against the threshold on
    /// the extended value, not the stored one.
    fn cycle_rate(&self, power: f32, definition: &MachineDefinition) -> CycleRate {
        let mut x = fpu();
        fp::ld_f32(&mut x, 1.0f32.to_bits());
        fp::arith(&mut x, arith_op::SUB, 0, src_kind::F32, power.to_bits().into());
        fp::arith(&mut x, arith_op::MUL, 0, src_kind::F32, definition.rate_zero().to_bits().into());
        fp::ld_f32(&mut x, definition.rate_one().to_bits());
        fp::arith(&mut x, arith_op::MUL, 0, src_kind::F32, power.to_bits().into());
        fp::arith(&mut x, arith_op::ADD | fp::ARITH_POP, 1, src_kind::ST, 0);
        let (_, stored) = fp::st_f32(&x, 0);
        let value = f32::from_bits(stored.value);
        fp::store_commit(&mut x, stored.status, false);
        fp::unary(&mut x, fp::unary_op::ABS);
        fp::ld_f32(&mut x, self.u32_at(EPSILON));
        fp::xch(&mut x, 1);
        // `fcomip`: below or equal (CF or ZF) is "not above".
        let flags = fp::cmp(&mut x, 0, src_kind::ST, 1, 1, true);
        fp::st_st(&mut x, 0, true);
        CycleRate { value, above: flags & 0x41 == 0 }
    }

    fn door_entry(&mut self, index: i32, set: bool, scaled: f32) {
        let owner = self.u32_at(INDEX_OWNER);
        let table = self.u32_at(self.u32_at(owner + 0x220) + 0xc);
        let slot = self.u16_at(table.wrapping_add((index as u32 & 0xffff) * 2)) as i16 as i32;
        let word = self.u32_at(DOOR_BITS).wrapping_add(((slot >> 5) as u32).wrapping_mul(4));
        let mask = 1u32 << (slot & 0x1f);
        let bits = self.u32_at(word);
        self.put(word, &(if set { bits | mask } else { bits & !mask }).to_le_bytes());
        // `fld scaled; fistp`: the low word of the rounded integer.
        let mut x = fpu();
        fp::ld_f32(&mut x, scaled.to_bits());
        let (_, stored) = fp::st_i32(&x, 0);
        let at = self.u32_at(DOOR_WORDS).wrapping_add((index as u32).wrapping_mul(2)).wrapping_add(0x28);
        self.put(at, &(stored.value as u16).to_le_bytes());
    }

    fn set_flags(&mut self, flags: u32) {
        self.put(self.body + at::STATE, &flags.to_le_bytes());
    }

    fn set_position(&mut self, v: f32) {
        self.put(self.body + 0x140, &v.to_bits().to_le_bytes());
    }

    fn set_position_rate(&mut self, v: f32) {
        self.put(self.body + 0x144, &v.to_bits().to_le_bytes());
    }

    fn set_timer(&mut self, v: i32) {
        self.put(self.body + at::DOOR + 4, &v.to_le_bytes());
    }

    fn set_group_value(&mut self, group: u32, v: f32) {
        let array = self.u32_at(DEVICE_GROUPS);
        let data = self.u32_at(array.wrapping_add(DATA));
        self.put(data.wrapping_add((group & 0xffff) * 12 + 4), &v.to_bits().to_le_bytes());
    }

    async fn component_update(&mut self, component: u32, value: f32) {
        let components = self.u32_at(points::PHYSICS_COMPONENTS.base);
        let at = self.u32_at(components.wrapping_add(DATA)).wrapping_add((component & 0xffff) * 160);
        call(
            &self.cx,
            "machine component update 1d24a0",
            GuestCall::new(COMPONENT_UPDATE).ecx(at).args([at, value.to_bits()]),
        )
        .await;
    }

    async fn driver_reset(&mut self, record: u32, value: f32) {
        call(
            &self.cx,
            "machine driver reset 1c6620",
            GuestCall::new(DRIVER_RESET).esi(record).args([value.to_bits()]),
        )
        .await;
    }

    async fn driver_play(&mut self, record: u32, value: f32, driver: u32, object: u32) {
        call(
            &self.cx,
            "machine driver play 1c6920",
            GuestCall::new(DRIVER_PLAY).esi(record).args([value.to_bits(), driver, CALLBACK, object]),
        )
        .await;
    }

    async fn attach_effect(&mut self, effect: u32) {
        call(&self.cx, "machine attach effect b58c0", GuestCall::new(ATTACH_EFFECT).args([effect, 0x400])).await;
    }

    async fn notify(&mut self, object: u32) {
        call(&self.cx, "machine notify 107520", GuestCall::new(NOTIFY).args([object])).await;
    }

    async fn spatial_visit(&mut self, radius: f32) -> Vec<u32> {
        let frame = self.frame();
        let r = call(
            &self.cx,
            "machine spatial visit bb050",
            frame.below(GuestCall::new(points::OBJECT_SPATIAL_VISIT.base).args([
                1,
                3,
                self.body + 0x28,
                self.body + 0x30,
                radius.to_bits(),
                frame.at(VISIT_BUFFER),
                VISIT_CAPACITY,
            ])),
        )
        .await;
        let count = (r.eax as u16 as i16 as i32).clamp(0, VISIT_CAPACITY as i32) as usize;
        let bytes = self.bytes_at(frame.at(VISIT_BUFFER), count * 4);
        bytes.chunks_exact(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect()
    }

    async fn door_forward(&mut self, object: u32) -> Facing {
        let frame = self.frame();
        let marker = call(
            &self.cx,
            "machine marker b8d30",
            // `1156f4 xor cl,cl`: `b8d30` skips its `b8ca0` call on a set
            // `cl`, and ecx is zero above it (`115654 mov ecx,1`).
            frame.below(GuestCall::new(MARKER_GET).ecx(0).ebx(frame.at(MARKER_BLOCK)).args([object, MARKER, 1])),
        )
        .await;
        if (marker.eax as u16 as i16) <= 0 {
            let centre = self.bytes_at(self.body + 0x30, 12);
            self.put(frame.at(CENTRE_COPY), &centre);
            call(
                &self.cx,
                "machine basis b9fc0",
                // `11571d xor edi,edi`: `b9fc0` writes the up vector through
                // a non-zero edi.
                frame.below(GuestCall::new(BASIS).eax(object).esi(frame.at(BASIS_BLOCK)).edi(0)),
            )
            .await;
        }
        let at = |base: u32| [0, 4, 8].map(|i| self.f32_at(frame.at(base + i)));
        Facing { forward: at(BASIS_BLOCK), centre: at(CENTRE_COPY) }
    }

    async fn group_set(&mut self, group: u32, value: f32) {
        match self.leaves {
            Leaves::Rust => {
                sim_objects::device_use::group_set(&mut UseCalls::below(self.cx.clone(), FRAME), group, value).await;
            }
            Leaves::Guest => {
                let g = GuestCall::new(GROUP_SET).args([group, value.to_bits()]);
                call(&self.cx, "machine group set 1071e0", g).await;
            }
        }
    }

    async fn reset(&mut self, object: u32) {
        call(&self.cx, "machine object reset bd020", GuestCall::new(OBJECT_RESET).args([object])).await;
    }

    async fn awake(&mut self, object: u32) {
        call(&self.cx, "machine awake 115b10", GuestCall::new(AWAKE).eax(object).args([0])).await;
    }

    async fn wake_post(&mut self, object: u32) -> u32 {
        call(&self.cx, "machine wake for post bba20", GuestCall::new(points::OBJECT_WAKE_FOR_POST.base).eax(object))
            .await
            .eax
    }

    async fn asleep(&mut self, object: u32) -> u32 {
        call(&self.cx, "machine asleep 115c70", GuestCall::new(ASLEEP).eax(object)).await.eax
    }
}

/// `1152e0 (object: stack 0) -> al`; `ret 4`.
pub async fn update_entry(cx: Cx) -> EntryResult {
    update_entry_with(cx, Leaves::Rust).await
}

/// [`update_entry`] with the ported leaves as `leaves` says.
pub async fn update_entry_with(cx: Cx, leaves: Leaves) -> EntryResult {
    let object = cx.arg(0)?;
    let body = cx.read(|m| -> Result<u32, MemFault> {
        let array = m.u32(points::OBJECTS.base)?;
        let data = m.u32(array.wrapping_add(DATA))?;
        m.u32(data.wrapping_add((object & 0xffff) * 12 + 8))
    })?;
    let mut host = MachineCalls { cx: cx.clone(), object, body, leaves };
    let eax = machine::update(&mut host).await;
    Ok(Ret::new(eax, 4))
}

/// The points whose register-level bodies this replaces.
pub const REPLACED: [&points::Point; 1] = [&points::MACHINE_UPDATE];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[GUEST_CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    // The entry never transfers to the guest body (docs/recompiler/emit/lift-pruning.md,
    // "The replaced list").
    b.raw()
        .implement_async(&points::MACHINE_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(update_entry(cx)) })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
