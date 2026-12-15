//! The machine type slots: placement `115020`, new `115190`, delete
//! `115220`, and the wake `115b10` and sleep `115c70` the device and machine
//! updates call (docs/engine/sim-objects/devices.md, "Slice 3"), as typed
//! kernels over [`MachineSlotHost`]. The device's own slots are
//! [`crate::device_slots`]. Every address is the Halo 2 Xbox XBE.
//!
//! | Slot | Args | Does |
//! |---|---|---|
//! | `115020` placement | `object` (stack 0), `placement` (stack 1, `ret 8`) | the placement's flags into the machine word, the pathfinding reference the policy asks for |
//! | `115190` new | `object` (stack 0; `ret 12`) | the elevator bit into the object flags, the door range emptied; the format marker |
//! | `115220` delete | `object` (stack 0, `ret 4`) | each door entry's bit set and word zeroed |
//! | `115b10` wake | `eax` object, `flag` (stack 0, `ret 4`) | the machine's rigid bodies placed (`flag` 0) or synced and placed (`flag` 1); word bit `0x40` |
//! | `115c70` sleep | `eax` object | the rigid bodies synced; word bit `0x40` cleared |
//!
//! **The format marker.** `machine_new` reads the format of the machine's
//! definition tag once and keeps its code in the machine word, bits 8 and 9
//! ([`FORMAT_SHIFT`], [`FORMAT_MASK`]): 0 for Halo 2's own tags (so a retail
//! machine's word is the one retail leaves), 1 and 2 the two other formats
//! (`tags::repo::TagFormat::code`). Nothing in the shared path reads it;
//! the rules that differ by format (slices 6 and 8) do. The guest reads no
//! bit above bit 6 of the word.

use crate::device_slots::{NONE, SlotHost};
use std::future::Future;

/// Offsets from the body.
pub mod at {
    /// The machine word: placement flags, the sleep bit, the format code.
    pub const WORD: u32 = 0x1cc;
    /// The pathfinding object reference's index, -1 for none.
    pub const PATH_REFERENCE: u32 = 0x1d4;
    /// The door's first entry (word) and how many (word).
    pub const DOOR_START: u32 = 0x1da;
    pub const DOOR_COUNT: u32 = 0x1dc;
    /// The physics component datum, all ones for none.
    pub const COMPONENT: u32 = 0xb4;
    /// The definition tag datum.
    pub const DEFINITION: u32 = 0x00;
    /// Object flags.
    pub const OBJECT_FLAGS: u32 = 0x04;
}

/// Bits of [`at::WORD`].
pub mod word {
    /// The machine's rigid bodies are awake (set by wake 0, cleared by wake
    /// 1 and by sleep).
    pub const AWAKE: u32 = 0x40;
}

/// The format code lives in bits 8 and 9 of the machine word.
pub const FORMAT_SHIFT: u32 = 8;
pub const FORMAT_MASK: u32 = 0x300;

/// The format code a machine word holds (0 Halo 2's, else
/// `TagFormat::code`).
pub fn format_code(word: u32) -> u8 {
    ((word & FORMAT_MASK) >> FORMAT_SHIFT) as u8
}

/// Object flags the slots set: the placement made a pathfinding reference
/// (`0x400000`) and finished placing (`0x800000`); the elevator pair
/// (`0x1000`, `0x2000`); bit 11 (`0x800`) set by new.
pub mod object_flags {
    pub const PATH_REFERENCED: u32 = 0x0040_0000;
    pub const PLACED: u32 = 0x0080_0000;
    pub const MACHINE: u32 = 0x800;
    pub const ELEVATOR_A: u32 = 0x1000;
    pub const ELEVATOR_B: u32 = 0x2000;
}

/// The definition's fields.
mod def {
    /// The machine flags word; bit 2 is the elevator bit.
    pub const FLAGS: u32 = 0x11e;
    /// The pathfinding policy word.
    pub const POLICY: u32 = 0x130;
}

/// Offsets from the placement.
mod placement {
    /// The machine flags (byte).
    pub const FLAGS: u32 = 0x3c;
    /// The pathfinding references block: count, then address; each entry
    /// is four bytes (the structure BSP word, the reference word).
    pub const REFERENCES_COUNT: u32 = 0x40;
    pub const REFERENCES: u32 = 0x44;
}

/// The placement flag bits and the machine word bits they set, in
/// retail's order.
const FLAG_MAP: [(u8, u32); 6] = [(0x01, 0x01), (0x20, 0x02), (0x02, 0x04), (0x10, 0x08), (0x04, 0x10), (0x08, 0x20)];

/// The physics component array's element size, and its fields.
const COMPONENT_SIZE: u32 = 0xa0;
const COMPONENT_BODIES: u32 = 0x70;
const COMPONENT_BODY_COUNT: u32 = 0x74;
/// A component's rigid body: stride, the body pointer, the node list.
const RIGID_SIZE: u32 = 0x60;
const RIGID_BODY: u32 = 0x40;
const RIGID_NODES: u32 = 0x48;
const RIGID_NODE_COUNT: u32 = 0x4c;
/// The rigid body type a machine's component holds bodies of.
const RIGID_TYPE: u32 = 6;
/// A model node: its size, and its parent word.
const NODE_SIZE: u32 = 0x90;
/// The node table's offset in the model tag data.
const MODEL_NODES: u32 = 0x3c;
/// A pose matrix's size.
const MATRIX_SIZE: u32 = 0x34;
/// What `20a9a0` leaves in its block: the matrix at `+8`, the model tag
/// data at `+0x48`, the matrix array at `+0x50`.
const POSE_MATRIX: u32 = 0x08;
const POSE_MODEL: u32 = 0x48;
const POSE_MATRICES: u32 = 0x50;

/// The tables the door delete walks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DoorTables {
    /// The word table mapping an entry to its bit (`[[4e0348] + 0x220] + 0xc`).
    pub indices: u32,
    /// The bit set's base (`[4f93a4]`).
    pub bits: u32,
    /// The word array's base (`[4ed288]`); the entry's word is at `+0x28`.
    pub words: u32,
}

/// What the machine slots need beyond [`SlotHost`].
pub trait MachineSlotHost: SlotHost {
    /// The current structure BSP index (the word at `0x4686c4`).
    fn current_bsp(&self) -> i16;
    /// The pathfinding data `1fa7f0` answers: the structure's block at
    /// `[4e0348] + 0xc8` when its count at `+0xc4` is above zero, else 0.
    fn pathfinding_data(&self) -> u32;
    fn door_tables(&self) -> DoorTables;
    /// The physics component array's data pointer (`[[51e9b8] + 0x44]`).
    fn components(&self) -> u32;
    /// The format code of a definition tag datum (`TagFormat::code`).
    fn format_code(&self, datum: u32) -> u8;

    /// `b8b70(esi: object) -> eax`: the object is marked for replication.
    fn mark(&mut self, object: u32) -> impl Future<Output = u32> + Send;
    /// `2101d0(eax: data, edx: object)`: the pathfinding reference the
    /// policy asks for, using the structure data the policy validated.
    fn path_link(&mut self, object: u32, data: u32) -> impl Future<Output = ()> + Send;
    /// `20a9a0(eax: object, esi: block) -> eax`: the pose block (`0x54`
    /// bytes) built in a frame; its `eax` and the block's address.
    fn pose_block(&mut self, object: u32) -> impl Future<Output = (u32, u32)> + Send;
    /// The rigid body's type: the virtual call at `+0x18` of the object at
    /// `[rigid + 0x3c]` (`ecx` that object).
    fn rigid_type(&mut self, rigid: u32) -> impl Future<Output = u32> + Send;
    /// `1d0dd0(eax: [4687a4], ecx: index, component)`.
    fn sync_a(&mut self, index: u32, component: u32) -> impl Future<Output = ()> + Send;
    /// `1d0e50(eax: index, ecx: [4687a4], component)`.
    fn sync_b(&mut self, index: u32, component: u32) -> impl Future<Output = ()> + Send;
    /// `1d0c20(eax: matrix, ecx: index, component)`.
    fn place(&mut self, matrix: u32, index: u32, component: u32) -> impl Future<Output = ()> + Send;
    /// `1d0ee0(eax: matrix, edi: index, esi: component)`: it reads the
    /// component (`[esi+4]`, `[esi+0x70]`) and the index from the caller's
    /// registers, as retail's wake leaves them.
    fn place_one(&mut self, matrix: u32, index: u32, component: u32) -> impl Future<Output = ()> + Send;
}

/// `115020 (object: stack 0, placement: stack 1)`; `ret 8`. Returns the
/// `eax` of the `b8b70` it ends in.
pub async fn machine_placement<H: MachineSlotHost>(h: &mut H, object: u32, placement: u32) -> u32 {
    let body = h.object_body(object);
    let flags = h.u8(placement + self::placement::FLAGS);
    for (bit, set) in FLAG_MAP {
        if flags & bit != 0 {
            let held = h.u32(body + at::WORD);
            h.set_u32(body + at::WORD, held | set);
        }
    }
    h.set_u16(body + at::PATH_REFERENCE, 0xffff);
    let held = h.u32(body + at::OBJECT_FLAGS);
    h.set_u32(body + at::OBJECT_FLAGS, held & !(object_flags::PATH_REFERENCED | object_flags::PLACED));

    // The policy word, mapped through retail's switch: 1 (sectors) links the
    // reference; 0 (discs) is the one policy that leaves the placement
    // unfinished; the others finish at once.
    let datum = h.u32(body + at::DEFINITION);
    let mapped = if datum == NONE {
        3
    } else {
        match h.u16(h.definition(datum) + def::POLICY) as i16 {
            0 => 2,
            1 => 1,
            2 => 0,
            _ => 3,
        }
    };
    match mapped {
        1 => link(h, object, body, placement).await,
        2 => return h.mark(object).await,
        _ => {}
    }
    finish(h, object, body).await
}

/// `115117`: the structure BSP's reference entry, when the loaded structure
/// has one with its flag set, becomes the machine's pathfinding reference.
async fn link<H: MachineSlotHost>(h: &mut H, object: u32, body: u32, placement: u32) {
    let bsp = h.current_bsp();
    if bsp < 0 {
        return;
    }
    let count = h.u32(placement + self::placement::REFERENCES_COUNT) as i32;
    if i32::from(bsp) >= count {
        return;
    }
    let entry = h.u32(placement + self::placement::REFERENCES).wrapping_add(u32::from(bsp as u16) * 4);
    let reference = h.u16(entry + 2);
    h.set_u16(body + at::PATH_REFERENCE, reference);
    if reference == 0xffff {
        return;
    }
    let flags = h.u32(body + at::OBJECT_FLAGS);
    h.set_u32(body + at::OBJECT_FLAGS, flags | object_flags::PATH_REFERENCED);
    let data = h.pathfinding_data();
    if data == 0 || (reference as i16) < 0 {
        return;
    }
    if i32::from(reference as i16) >= h.u32(data + 0x30) as i32 {
        return;
    }
    let table = h.u32(data + 0x34);
    if h.u8(table.wrapping_add(u32::from(reference) * 0x1c)) & 1 != 0 {
        h.path_link(object, data).await;
    }
}

/// `11517b`: placed, and the object marked.
async fn finish<H: MachineSlotHost>(h: &mut H, object: u32, body: u32) -> u32 {
    let flags = h.u32(body + at::OBJECT_FLAGS);
    h.set_u32(body + at::OBJECT_FLAGS, flags | object_flags::PLACED);
    h.mark(object).await
}

/// `115190 (object: stack 0, two more popped) -> al`; `ret 12`. The elevator
/// bit of the definition's flags sets or clears both elevator object flags,
/// the door range empties and the format marker is kept in the word.
pub fn machine_new<H: MachineSlotHost>(h: &mut H, object: u32) -> u32 {
    let body = h.object_body(object);
    let datum = h.u32(body + at::DEFINITION);
    let definition = h.definition(datum);
    let flags = h.u32(body + at::OBJECT_FLAGS);
    h.set_u32(body + at::OBJECT_FLAGS, flags | object_flags::MACHINE);
    for bit in [object_flags::ELEVATOR_A, object_flags::ELEVATOR_B] {
        let elevator = (h.u8(definition + def::FLAGS) >> 2) & 1 != 0;
        let flags = h.u32(body + at::OBJECT_FLAGS);
        h.set_u32(body + at::OBJECT_FLAGS, if elevator { flags | bit } else { flags & !bit });
    }
    h.set_u16(body + at::DOOR_START, 0xffff);
    h.set_u16(body + at::DOOR_COUNT, 0);
    // The marker, once, from the definition's format.
    let code = u32::from(h.format_code(datum));
    let held = h.u32(body + at::WORD);
    h.set_u32(body + at::WORD, (held & !FORMAT_MASK) | (code << FORMAT_SHIFT));
    (body & !0xff) | 1
}

/// `115220 (object: stack 0)`; `ret 4`. Each entry of the door's range gets
/// its bit set in the bit set and its word zeroed (the value `fistp` stores
/// of the zero retail keeps in its frame). Returns the `eax` retail leaves:
/// the index after the range, or the header offset when the range is empty.
pub fn machine_delete<H: MachineSlotHost>(h: &mut H, object: u32) -> u32 {
    let body = h.object_body(object);
    let count = h.u16(body + at::DOOR_COUNT) as i16;
    if count <= 0 {
        return (object & 0xffff) * 3;
    }
    let tables = h.door_tables();
    let start = i32::from(h.u16(body + at::DOOR_START) as i16);
    let mut i = start;
    let mut word_at = tables.words.wrapping_add(0x28).wrapping_add((start as u32).wrapping_mul(2));
    if i >= start + i32::from(count) {
        return i as u32;
    }
    loop {
        let slot = i32::from(h.u16(tables.indices.wrapping_add((i as u32 & 0xffff) * 2)) as i16);
        let bits_at = tables.bits.wrapping_add(((slot >> 5) as u32).wrapping_mul(4));
        let bits = h.u32(bits_at);
        h.set_u32(bits_at, bits | (1u32 << (slot & 0x1f)));
        h.set_u16(word_at, 0);
        i += 1;
        word_at = word_at.wrapping_add(2);
        let end = i32::from(h.u16(body + at::DOOR_COUNT) as i16) + i32::from(h.u16(body + at::DOOR_START) as i16);
        if i >= end {
            return i as u32;
        }
    }
}

/// The component element of a machine body, `None` for no component.
fn component<H: MachineSlotHost>(h: &H, body: u32) -> Option<u32> {
    let datum = h.u32(body + at::COMPONENT);
    (datum != NONE).then(|| h.components().wrapping_add((datum & 0xffff).wrapping_mul(COMPONENT_SIZE)))
}

/// The rigid body `i` of a component: its pointer (`[bodies + i * 0x60 +
/// 0x40]`) and where its record starts.
fn rigid<H: MachineSlotHost>(h: &H, component: u32, i: u32) -> (u32, u32) {
    let record = h.u32(component + COMPONENT_BODIES).wrapping_add(i.wrapping_mul(RIGID_SIZE));
    (h.u32(record + RIGID_BODY), record)
}

/// `115b10 (eax: object, flag: stack 0) -> eax`; `ret 4`. With `flag` set
/// the machine's rigid bodies (type 6) are synced and placed at their nodes'
/// pose matrices and the awake bit is cleared; with it clear they are only
/// placed and the bit is set. Returns the `eax` retail leaves: the object
/// when the machine has no component, the pose fetch's answer when it
/// failed, else the new word.
pub async fn machine_wake<H: MachineSlotHost>(h: &mut H, object: u32, flag: u32) -> u32 {
    let body = h.object_body(object);
    let Some(component) = component(h, body) else { return object };
    let (eax, block) = h.pose_block(object).await;
    if eax as u8 == 0 {
        return eax;
    }
    let sync = flag as u8 != 0;
    let mut i = 0u32;
    while (i as i32) < h.u32(component + COMPONENT_BODY_COUNT) as i32 {
        let (body_ptr, record) = rigid(h, component, i);
        if h.rigid_type(body_ptr).await == RIGID_TYPE && (h.u32(record + RIGID_NODE_COUNT) as i32) > 0 {
            let node = i32::from(h.u8(h.u32(record + RIGID_NODES)) as i8) as u32;
            let model = h.u32(block + POSE_MODEL);
            let node = node.wrapping_mul(NODE_SIZE).wrapping_add(h.u32(model + MODEL_NODES));
            let parent = h.u16(node) as i16;
            let matrix = if parent == -1 {
                block + POSE_MATRIX
            } else {
                (i32::from(parent) as u32).wrapping_mul(MATRIX_SIZE).wrapping_add(h.u32(block + POSE_MATRICES))
            };
            if sync {
                h.sync_a(i, component).await;
                h.sync_b(i, component).await;
                h.place(matrix, i, component).await;
            } else {
                h.place_one(matrix, i, component).await;
            }
        }
        i += 1;
    }
    let held = h.u32(body + at::WORD);
    let now = if sync { held & !word::AWAKE } else { held | word::AWAKE };
    h.set_u32(body + at::WORD, now);
    now
}

/// `115c70 (eax: object) -> eax`. Only a machine whose awake bit is set and
/// which has a component does anything: each rigid body of type 6 is synced
/// (`1d0dd0`, `1d0e50`) and the bit is cleared. Returns the `eax` retail
/// leaves: the header offset (`index * 3`) when the bit is clear, all ones
/// when there is no component, else the new word.
pub async fn machine_sleep<H: MachineSlotHost>(h: &mut H, object: u32) -> u32 {
    let body = h.object_body(object);
    if h.u32(body + at::WORD) & word::AWAKE == 0 {
        return (object & 0xffff) * 3;
    }
    let Some(component) = component(h, body) else { return NONE };
    let mut i = 0u32;
    while (i as i32) < h.u32(component + COMPONENT_BODY_COUNT) as i32 {
        let (body_ptr, _) = rigid(h, component, i);
        if h.rigid_type(body_ptr).await == RIGID_TYPE {
            h.sync_a(i, component).await;
            h.sync_b(i, component).await;
        }
        i += 1;
    }
    let now = h.u32(body + at::WORD) & !word::AWAKE;
    h.set_u32(body + at::WORD, now);
    now
}

#[cfg(test)]
mod tests;
