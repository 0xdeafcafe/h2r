//! The device and machine type slots as typed Rust over typed guest
//! callouts (docs/engine/sim-objects/devices.md, "Slice 3"): device new
//! `106510`, delete `106680` and placement `1076e0`; machine placement
//! `115020`, new `115190`, delete `115220`, wake `115b10` and sleep
//! `115c70`.
//!
//! The kernels are `sim_objects::device_slots` and `machine_slots`,
//! `async` over [`SlotHost`] and [`MachineSlotHost`]. [`SlotCalls`] is the
//! live host: it reads and writes the body, the tables and the group array
//! through the entry's [`Cx`] and makes each callout one awaited guest
//! call ([`crate::callouts`]). The type slots' own register conventions
//! are `sim_objects::device_slots`'s and `machine_slots`'s tables.
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `16b840` datum new | `edx` the group array | `eax` |
//! | `16ba40` datum delete | `eax` the datum, `edx` the group array | `eax` |
//! | `1086e0` overlay select | `eax` `0x8000080`, stack: object | none |
//! | `1087c0` overlay select | `eax` `0x5000081`, stack: object | none |
//! | `b8b70` object mark | `esi` object | `eax` |
//! | `2101d0` pathfinding reference | `edx` object | none |
//! | `20a9a0` pose block | `eax` object, `esi` the block (`0x54` bytes in the frame) | `al` |
//! | the rigid body's type | `ecx` the object at `[rigid + 0x3c]`; the function at `+0x18` of its vtable | `eax` |
//! | `1d0dd0` body sync | `eax` `[4687a4]`, `ecx` index, stack: component | none |
//! | `1d0e50` body sync | `eax` index, `ecx` `[4687a4]`, stack: component | none |
//! | `1d0c20` body place | `eax` matrix, `ecx` index, stack: component | none |
//! | `1d0ee0` body place | `eax` matrix, `edi` index, `esi` component | none |
//!
//! The pathfinding data (`1fa7f0`) is a read, made here. The pose block
//! lives in a frame below the entry's `ESP` that every callout reserves, so
//! the matrix pointers the placing calls take stay valid.

use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::memory::MemFault;
use guest_layout::points;
use hooks::Builder;
use sim_objects::device_slots::{self, OVERLAY_A, OVERLAY_B, SlotHost};
use sim_objects::machine_slots::{self, DoorTables, MachineSlotHost};

use crate::callouts::{Scratch, call};
use crate::sim_device::DEVICE_GROUPS;
use crate::sim_machine::{DOOR_BITS, DOOR_WORDS, INDEX_OWNER};

/// The label of the entries.
pub const LABEL: &str = "device slots: typed";

const DATUM_NEW: u32 = 0x0016_b840;
const DATUM_FREE: u32 = 0x0016_ba40;
const OVERLAY_A_AT: u32 = 0x0010_86e0;
const OVERLAY_B_AT: u32 = 0x0010_87c0;
const MARK: u32 = 0x000b_8b70;
const PATH_LINK: u32 = 0x0021_01d0;
const POSE_BLOCK: u32 = 0x0020_a9a0;
const SYNC_A: u32 = 0x001d_0dd0;
const SYNC_B: u32 = 0x001d_0e50;
const PLACE: u32 = 0x001d_0c20;
const PLACE_ONE: u32 = 0x001d_0ee0;
/// The loaded structure BSP's index (a word), and the global `0x1d0dd0` and
/// `0x1d0e50` read for the sync.
const CURRENT_BSP: u32 = 0x0046_86c4;
const SYNC_GLOBAL: u32 = 0x0046_87a4;
/// The tag table's base.
const TAG_TABLE: u32 = 0x004e_3b44;
/// The block `20a9a0` fills.
const POSE_BYTES: u32 = 0x54;

/// The live host: the entry's `Cx`, and the frame the pose block lives in.
pub struct SlotCalls {
    cx: Cx,
    frame: Scratch,
}

impl SlotCalls {
    pub fn new(cx: Cx) -> Self {
        // The pose block plus a margin; every callout reserves it.
        let frame = Scratch::new(&cx, POSE_BYTES + 0x10);
        SlotCalls { cx, frame }
    }

    fn read<T>(&self, what: &str, addr: u32, f: impl FnOnce(&dyn guest_layout::memory::GuestMemory) -> Result<T, MemFault>) -> T {
        self.cx.read(f).unwrap_or_else(|e| panic!("device slots: read {what} {addr:#x}: {e:?}"))
    }

    fn write(&self, addr: u32, bytes: &[u8]) {
        self.cx.write(|m| m.write(addr, bytes)).unwrap_or_else(|e| panic!("device slots: write {addr:#x}: {e:?}"));
    }

    fn global(&self, addr: u32) -> u32 {
        self.u32(addr)
    }

    async fn go(&self, what: &str, g: GuestCall) -> u32 {
        call(&self.cx, what, self.frame.below(g)).await.eax
    }
}

impl SlotHost for SlotCalls {
    fn u8(&self, addr: u32) -> u8 {
        self.read("byte", addr, |m| m.u8(addr))
    }
    fn u16(&self, addr: u32) -> u16 {
        self.read("word", addr, |m| m.u16(addr))
    }
    fn u32(&self, addr: u32) -> u32 {
        self.read("dword", addr, |m| m.u32(addr))
    }
    fn set_u8(&mut self, addr: u32, v: u8) {
        self.write(addr, &[v]);
    }
    fn set_u16(&mut self, addr: u32, v: u16) {
        self.write(addr, &v.to_le_bytes());
    }
    fn set_u32(&mut self, addr: u32, v: u32) {
        self.write(addr, &v.to_le_bytes());
    }
    fn peek_u32(&self, addr: u32) -> u32 {
        self.cx.read(|m| m.u32(addr)).unwrap_or(0)
    }

    fn object_body(&self, object: u32) -> u32 {
        self.read("object body", object, |m| {
            let array = m.u32(points::OBJECTS.base)?;
            let data = m.u32(array.wrapping_add(DATA))?;
            m.u32(data.wrapping_add((object & 0xffff) * 12 + 8))
        })
    }

    fn definition(&self, datum: u32) -> u32 {
        self.read("definition", datum, |m| {
            let entries = m.u32(TAG_TABLE)?;
            m.u32(entries.wrapping_add((datum & 0xffff) << 4).wrapping_add(8))
        })
    }

    fn group_array(&self) -> u32 {
        self.global(DEVICE_GROUPS)
    }

    fn scenario_group_count(&self) -> i32 {
        let scenario = self.global(points::SCENARIO.base);
        self.u32(scenario.wrapping_add(0xa0)) as i32
    }

    async fn group_new(&mut self) -> u32 {
        let array = self.group_array();
        self.go("device group new 16b840", GuestCall::new(DATUM_NEW).edx(array)).await
    }

    async fn group_free(&mut self, datum: u32) -> u32 {
        let array = self.group_array();
        self.go("device group delete 16ba40", GuestCall::new(DATUM_FREE).eax(datum).edx(array)).await
    }

    async fn overlay_a(&mut self, object: u32) {
        self.go("device overlay select 1086e0", GuestCall::new(OVERLAY_A_AT).eax(OVERLAY_A).args([object])).await;
    }

    async fn overlay_b(&mut self, object: u32) {
        self.go("device overlay select 1087c0", GuestCall::new(OVERLAY_B_AT).eax(OVERLAY_B).args([object])).await;
    }
}

impl MachineSlotHost for SlotCalls {
    fn current_bsp(&self) -> i16 {
        self.u16(CURRENT_BSP) as i16
    }

    /// `1fa7f0`: the structure's block when its count is above zero.
    fn pathfinding_data(&self) -> u32 {
        let owner = self.global(INDEX_OWNER);
        if (self.u32(owner.wrapping_add(0xc4)) as i32) > 0 { self.u32(owner.wrapping_add(0xc8)) } else { 0 }
    }

    fn door_tables(&self) -> DoorTables {
        let owner = self.global(INDEX_OWNER);
        DoorTables {
            indices: self.u32(self.u32(owner.wrapping_add(0x220)).wrapping_add(0xc)),
            bits: self.global(DOOR_BITS),
            words: self.global(DOOR_WORDS),
        }
    }

    fn components(&self) -> u32 {
        self.u32(self.global(points::PHYSICS_COMPONENTS.base).wrapping_add(DATA))
    }

    fn format_code(&self, datum: u32) -> u8 {
        sim_tags::formats::of(datum).code()
    }

    async fn mark(&mut self, object: u32) -> u32 {
        self.go("device object mark b8b70", GuestCall::new(MARK).esi(object)).await
    }

    async fn path_link(&mut self, object: u32) {
        self.go("machine pathfinding reference 2101d0", GuestCall::new(PATH_LINK).edx(object)).await;
    }

    async fn pose_block(&mut self, object: u32) -> (u32, u32) {
        let block = self.frame.base;
        let eax = self.go("machine pose block 20a9a0", GuestCall::new(POSE_BLOCK).eax(object).esi(block)).await;
        (eax, block)
    }

    async fn rigid_type(&mut self, rigid: u32) -> u32 {
        // `mov ecx, [rigid + 3c]; mov eax, [ecx]; call [eax + 18]`.
        let this = self.u32(rigid.wrapping_add(0x3c));
        let target = self.u32(self.u32(this).wrapping_add(0x18));
        self.go("machine rigid body type", GuestCall::new(target).ecx(this)).await
    }

    async fn sync_a(&mut self, index: u32, component: u32) {
        let global = self.global(SYNC_GLOBAL);
        self.go("machine body sync 1d0dd0", GuestCall::new(SYNC_A).eax(global).ecx(index).args([component])).await;
    }

    async fn sync_b(&mut self, index: u32, component: u32) {
        let global = self.global(SYNC_GLOBAL);
        self.go("machine body sync 1d0e50", GuestCall::new(SYNC_B).eax(index).ecx(global).args([component])).await;
    }

    async fn place(&mut self, matrix: u32, index: u32, component: u32) {
        self.go("machine body place 1d0c20", GuestCall::new(PLACE).eax(matrix).ecx(index).args([component])).await;
    }

    async fn place_one(&mut self, matrix: u32, index: u32, component: u32) {
        self.go("machine body place 1d0ee0", GuestCall::new(PLACE_ONE).eax(matrix).edi(index).esi(component)).await;
    }
}

/// `106510 (object: stack 0, two more popped) -> al`; `ret 12`.
async fn device_new_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let eax = device_slots::device_new(&mut SlotCalls::new(cx), object);
    Ok(Ret::new(eax, 12))
}

/// `106680 (object: stack 0)`; `ret 4`.
async fn device_delete_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let eax = device_slots::device_delete(&mut SlotCalls::new(cx), object).await;
    Ok(Ret::new(eax, 4))
}

/// `1076e0 (object: stack 0, placement: stack 1)`; `ret 8`.
async fn device_placement_entry(cx: Cx) -> EntryResult {
    let (object, placement) = (cx.arg(0)?, cx.arg(1)?);
    let eax = device_slots::device_placement(&mut SlotCalls::new(cx), object, placement).await;
    Ok(Ret::new(eax, 8))
}

/// `115020 (object: stack 0, placement: stack 1)`; `ret 8`.
async fn machine_placement_entry(cx: Cx) -> EntryResult {
    let (object, placement) = (cx.arg(0)?, cx.arg(1)?);
    let eax = machine_slots::machine_placement(&mut SlotCalls::new(cx), object, placement).await;
    Ok(Ret::new(eax, 8))
}

/// `115190 (object: stack 0, two more popped) -> al`; `ret 12`.
async fn machine_new_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let eax = machine_slots::machine_new(&mut SlotCalls::new(cx), object);
    Ok(Ret::new(eax, 12))
}

/// `115220 (object: stack 0)`; `ret 4`.
async fn machine_delete_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let eax = machine_slots::machine_delete(&mut SlotCalls::new(cx), object);
    Ok(Ret::new(eax, 4))
}

/// `115b10 (eax: object, flag: stack 0) -> eax`; `ret 4`.
async fn machine_wake_entry(cx: Cx) -> EntryResult {
    let (object, flag) = (cx.entry().eax, cx.arg(0)?);
    let eax = machine_slots::machine_wake(&mut SlotCalls::new(cx), object, flag).await;
    Ok(Ret::new(eax, 4))
}

/// `115c70 (eax: object) -> eax`; `ret 0`.
async fn machine_sleep_entry(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let eax = machine_slots::machine_sleep(&mut SlotCalls::new(cx), object).await;
    Ok(Ret::new(eax, 0))
}

/// The points whose register-level bodies this replaces.
pub const REPLACED: [&points::Point; 8] = [
    &points::DEVICE_NEW,
    &points::DEVICE_DELETE,
    &points::DEVICE_PLACEMENT,
    &points::MACHINE_PLACEMENT,
    &points::MACHINE_NEW,
    &points::MACHINE_DELETE,
    &points::MACHINE_WAKE,
    &points::MACHINE_SLEEP,
];

/// The guest functions the entries call out to, declared so the lift keeps
/// them (docs/recompiler/emit/lift-pruning.md, "The replaced list"). The
/// rigid body's type function is reached through a vtable and is kept as
/// data the tables point at.
pub const GUEST_CALLS: &[u32] = &[
    DATUM_NEW,
    DATUM_FREE,
    OVERLAY_A_AT,
    OVERLAY_B_AT,
    MARK,
    PATH_LINK,
    POSE_BLOCK,
    SYNC_A,
    SYNC_B,
    PLACE,
    PLACE_ONE,
];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[GUEST_CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::DEVICE_NEW, LABEL, |cx| -> EntryFuture { Box::pin(device_new_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DEVICE_DELETE, LABEL, |cx| -> EntryFuture { Box::pin(device_delete_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DEVICE_PLACEMENT, LABEL, |cx| -> EntryFuture { Box::pin(device_placement_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::MACHINE_PLACEMENT, LABEL, |cx| -> EntryFuture { Box::pin(machine_placement_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::MACHINE_NEW, LABEL, |cx| -> EntryFuture { Box::pin(machine_new_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::MACHINE_DELETE, LABEL, |cx| -> EntryFuture { Box::pin(machine_delete_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::MACHINE_WAKE, LABEL, |cx| -> EntryFuture { Box::pin(machine_wake_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::MACHINE_SLEEP, LABEL, |cx| -> EntryFuture { Box::pin(machine_sleep_entry(cx)) }).replaces_guest();
}
