//! The device type slots: new `106510`, delete `106680` (the slot at
//! `106780` jumps to it), placement `1076e0`, the group lookup `1070d0` and
//! the placement's overlay selects `1086e0` and `1087c0`
//! (docs/engine/sim-objects/devices.md, "Slice 3"), as typed kernels over
//! [`SlotHost`]. The machine's slots are [`crate::machine_slots`].
//!
//! Every address is the Halo 2 Xbox XBE. The body fields they write are
//! named by what the placement gives them: the first group of a device
//! placement is its power group, the second its position group
//! ([`crate::device::DeviceBody`] and [`crate::machine::MachineState`] name
//! the same bytes the same way).
//!
//! | Slot | Args | Does |
//! |---|---|---|
//! | `106510` new | `object` (stack 0; two more are popped, `ret 12`) | the device fields to their empty state; `al` 1 |
//! | `106680` delete | `object` (stack 0, `ret 4`) | the groups the device made are freed, the fields emptied |
//! | `1076e0` placement | `object` (stack 0), `placement` (stack 1, `ret 8`) | the groups looked up or made, the values copied, flags, the overlay selects |
//! | `1070d0` lookup | `ax` the scenario group index | `eax` the group's datum, or -1 |
//! | `1086e0`, `1087c0` overlay select | `eax` name; stack: object (`ret 4`) | the channel record (body `+18c`, `+1ac`) keeps or starts the overlay; `al` 1 when it did ([`overlay_select`]) |
//!
//! The device system is shared by every game's devices and reads no format
//! marker here: the marker is read once, by the machine's new
//! ([`crate::machine_slots::machine_new`]).

use std::future::Future;

/// The datum for none.
pub const NONE: u32 = u32::MAX;
/// `1.0`, the binary32 at `0x45dbc0`.
const ONE: u32 = 0x3f80_0000;

/// Offsets from the body.
pub mod at {
    /// Object flags (the body's `+4`).
    pub const OBJECT_FLAGS: u32 = 0x04;
    /// The device flag word: bit 0 and 1 from the placement's bits 3 and 4,
    /// bit 7 "wake".
    pub const FLAGS: u32 = 0x12c;
    /// The power group datum, and the power it takes from the group.
    pub const POWER_GROUP: u32 = 0x130;
    pub const POWER: u32 = 0x134;
    /// The position group datum, and the position it takes from the group.
    pub const POSITION_GROUP: u32 = 0x13c;
    pub const POSITION: u32 = 0x140;
}

/// Offsets from the placement the scenario gives.
pub mod placement {
    /// The power group's index in the scenario, -1 for none.
    pub const POWER_GROUP: u32 = 0x34;
    pub const POSITION_GROUP: u32 = 0x36;
    /// The device placement flags: bit 0 initially open, bit 1 initially
    /// off, bit 2 can change only once, bit 3 position reversed, bit 4 not
    /// usable from any side.
    pub const FLAGS: u32 = 0x38;
}

/// A group record is `0xc` bytes: salt (word), flags (word), the value
/// (`+4`), the second float (`+8`).
const GROUP_SIZE: u32 = 12;
/// Group flag bit 2: made by a device's placement, so freed by its delete.
pub const GROUP_PRIVATE: u16 = 4;
/// Group flag bit 0 of a made position group: the placement's "can change
/// only once".
const GROUP_ONCE: u16 = 1;

/// The datum-array header's fields (`guest_layout::datum::layout`).
const ELEMENT_SIZE: u32 = 0x24;
const DATA: u32 = 0x44;

/// The selectors the two overlay selects take in `eax`.
pub const OVERLAY_A: u32 = 0x0800_0080;
pub const OVERLAY_B: u32 = 0x0500_0081;

/// The body floats `new` and `delete` set to zero, in retail's order.
const ZEROED: [u32; 14] = [0x14c, 0x150, 0x154, 0x158, 0x164, 0x15c, 0x160, 0x16c, 0x170, 0x174, 0x178, 0x184, 0x17c, 0x180];

/// What the type slots need of the guest: its memory, the tables the
/// slots index and the guest functions they call. Answered by
/// `sim_bridge::sim_device_slots`.
pub trait SlotHost {
    fn u8(&self, addr: u32) -> u8;
    fn u16(&self, addr: u32) -> u16;
    fn u32(&self, addr: u32) -> u32;
    fn set_u8(&mut self, addr: u32, v: u8);
    fn set_u16(&mut self, addr: u32, v: u16);
    fn set_u32(&mut self, addr: u32, v: u32);
    /// A read retail makes without checking its address (a lookup that
    /// found no group still reads the table at its index): the word, or 0
    /// where nothing is mapped.
    fn peek_u32(&self, addr: u32) -> u32;

    /// The body of an object: the object table's data pointer, the
    /// header at `(datum & 0xffff) * 12`, its pointer at `+8`.
    fn object_body(&self, object: u32) -> u32;
    /// The definition tag's data for a tag datum (the tag table's entry at
    /// `(datum & 0xffff) << 4`, `+8`).
    fn definition(&self, datum: u32) -> u32;
    /// The device group datum array (`[4e0328]`).
    fn group_array(&self) -> u32;
    /// How many device groups the scenario holds (the block count at
    /// `[4e0350] + 0xa0`).
    fn scenario_group_count(&self) -> i32;

    /// `16b840(edx: the group array) -> eax`: a new group datum, -1 when
    /// the array is full.
    fn group_new(&mut self) -> impl Future<Output = u32> + Send;
    /// `16ba40(eax: datum, edx: the group array) -> eax`.
    fn group_free(&mut self, datum: u32) -> impl Future<Output = u32> + Send;
    /// `1086e0(eax: 0x8000080, object)`: the live host runs
    /// [`overlay_select`] over the position channel.
    fn overlay_a(&mut self, object: u32) -> impl Future<Output = ()> + Send;
    /// `1087c0(eax: 0x5000081, object)`: [`overlay_select`] over the power
    /// channel.
    fn overlay_b(&mut self, object: u32) -> impl Future<Output = ()> + Send;

    /// The word of guest stack the overlay select hands the find
    /// (retail's `push ecx`, the 4 bytes under its return address).
    fn overlay_slot(&self) -> u32;
    /// `1cb4c0(esi: the animation block, edi: name; record, 0x40) -> al`;
    /// `ret 8`: nonzero when the channel record takes the name as it is.
    fn overlay_held(&mut self, anim: u32, name: u32, record: u32) -> impl Future<Output = u8> + Send;
    /// `1dbc80(eax: name, esi: the animation block, edi: name; the graph's
    /// definition, the slot, the block's `+70`, `+74`, `+78`, 0, 0, 0)`;
    /// `ret 32`: the overlay found is written to the slot (its high word
    /// none for none).
    fn overlay_find(&mut self, name: u32, anim: u32, args: [u32; 8]) -> impl Future<Output = ()> + Send;
    /// `1c6470(eax: record, ecx: the graph tag, edx: 0x40; the slot's word,
    /// name, -1, -1, 1) -> al`; `ret 20`: the channel starts the overlay.
    fn overlay_start(&mut self, record: u32, graph: u32, args: [u32; 5]) -> impl Future<Output = u8> + Send;
    /// `b7360(eax: object) -> eax`: the object and its parents are marked.
    fn mark_chain(&mut self, object: u32) -> impl Future<Output = u32> + Send;
}

/// The `eax` of a type slot that ends `mov al, 1`: the body pointer it
/// last held, with the low byte 1.
fn al_one(body: u32) -> u32 {
    (body & !0xff) | 1
}

/// `106510 (object: stack 0, two more popped) -> al`; `ret 12`. The device
/// fields go to the state of a device with no groups, no animation and no
/// overlay.
pub fn device_new<H: SlotHost>(h: &mut H, object: u32) -> u32 {
    let body = h.object_body(object);
    let w32 = |h: &mut H, at: u32, v: u32| h.set_u32(body + at, v);
    let w16 = |h: &mut H, at: u32, v: u16| h.set_u16(body + at, v);
    let w8 = |h: &mut H, at: u32, v: u8| h.set_u8(body + at, v);
    w32(h, at::POSITION_GROUP, NONE);
    w32(h, at::POWER_GROUP, NONE);
    w32(h, 0x18c, NONE);
    w16(h, 0x190, 0xffff);
    w16(h, 0x192, 0xffff);
    w32(h, 0x1a8, 0);
    w32(h, 0x1a4, ONE);
    w32(h, 0x194, NONE);
    w16(h, 0x19a, 0xffff);
    w8(h, 0x198, 0xff);
    w8(h, 0x199, 0xff);
    w8(h, 0x19c, 0);
    w8(h, 0x19d, 0);
    w16(h, 0x19e, 0);
    w16(h, 0x1a0, 0);
    w16(h, 0x1a2, 0);
    w32(h, 0x1ac, NONE);
    w16(h, 0x1b0, 0xffff);
    w16(h, 0x1b2, 0xffff);
    w32(h, 0x1c8, 0);
    w8(h, 0x1bc, 0);
    w8(h, 0x1bd, 0);
    w16(h, 0x1be, 0);
    w32(h, 0x1c4, ONE);
    w16(h, 0x1c0, 0);
    w16(h, 0x1c2, 0);
    w32(h, 0x1b4, NONE);
    w16(h, 0x1ba, 0xffff);
    w8(h, 0x1b8, 0xff);
    w8(h, 0x1b9, 0xff);
    for at in ZEROED {
        w32(h, at, 0);
    }
    al_one(body)
}

/// Whether the group `datum` is one a device made (flag bit 2 of its
/// record's flag word).
fn private<H: SlotHost>(h: &H, datum: u32) -> bool {
    let data = h.u32(h.group_array() + DATA);
    h.u8(data.wrapping_add((datum & 0xffff).wrapping_mul(GROUP_SIZE)).wrapping_add(2)) & GROUP_PRIVATE as u8 != 0
}

/// `106680 (object: stack 0)`; `ret 4`. Frees the groups the placement
/// made (the private ones), forgets the group data and returns the `eax`
/// retail leaves: the position group's datum, or `16ba40`'s answer when it
/// freed that one.
pub async fn device_delete<H: SlotHost>(h: &mut H, object: u32) -> u32 {
    let body = h.object_body(object);
    let power = h.u32(body + at::POWER_GROUP);
    if power != NONE && private(h, power) {
        h.group_free(power).await;
    }
    let position = h.u32(body + at::POSITION_GROUP);
    h.set_u32(body + at::POWER_GROUP, NONE);
    let mut eax = position;
    if position != NONE && private(h, position) {
        eax = h.group_free(position).await;
    }
    h.set_u32(body + at::POSITION_GROUP, NONE);
    for at in ZEROED {
        h.set_u32(body + at, 0);
    }
    eax
}

/// `1070d0 (ax: scenario group index) -> eax`: the datum of the scenario's
/// device group `index`, with the group array's salt; -1 for an index
/// outside the scenario's blocks and for a group a device made.
pub fn group_lookup<H: SlotHost>(h: &H, index: i16) -> u32 {
    let count = h.scenario_group_count();
    // `edx` is the index clamped to `0..count - 1` (zero for a negative
    // one); only an unchanged index passes.
    let clamped = if index < 0 { 0 } else { i32::from(index).min(count.wrapping_sub(1)) };
    if clamped != i32::from(index) {
        return NONE;
    }
    let array = h.group_array();
    let data = h.u32(array + DATA);
    let size = h.u32(array + ELEMENT_SIZE);
    let slot = u32::from(index as u16);
    let salt = h.u16(data.wrapping_add(size.wrapping_mul(slot))) as i16 as i32;
    let datum = ((salt << 16) as u32) | slot;
    if private(h, datum) { NONE } else { datum }
}

/// `1076e0 (object: stack 0, placement: stack 1)`; `ret 8`. Takes the
/// device's power and position groups from the scenario (a placement with
/// no group makes its own, private to the device), copies their values,
/// sets the flag word and has the two overlays selected. Returns the flag
/// word retail leaves in `eax`.
pub async fn device_placement<H: SlotHost>(h: &mut H, object: u32, placement: u32) -> u32 {
    let body = h.object_body(object);
    let flags = h.u32(placement + self::placement::FLAGS);

    // The power group: a made one starts at 1.0, or 0.0 for "initially off".
    let index = h.u16(placement + self::placement::POWER_GROUP);
    let datum = if index == 0xffff {
        let value = if flags & 2 != 0 { 0 } else { ONE };
        made(h, value, GROUP_PRIVATE).await
    } else {
        group_lookup(h, index as i16)
    };
    h.set_u32(body + at::POWER_GROUP, datum);

    // The position group: 1.0 for "initially open"; "can change only once"
    // rides in the group's flag word.
    let index = h.u16(placement + self::placement::POSITION_GROUP);
    let datum = if index == 0xffff {
        let value = if flags & 1 != 0 { ONE } else { 0 };
        let once = if flags & 4 != 0 { GROUP_ONCE } else { 0 };
        made(h, value, GROUP_PRIVATE | once).await
    } else {
        group_lookup(h, index as i16)
    };
    h.set_u32(body + at::POSITION_GROUP, datum);

    for (group, value) in [(at::POWER_GROUP, at::POWER), (at::POSITION_GROUP, at::POSITION)] {
        let datum = h.u32(body + group);
        let data = h.u32(h.group_array() + DATA);
        let v = h.peek_u32(data.wrapping_add((datum & 0xffff).wrapping_mul(GROUP_SIZE)).wrapping_add(4));
        h.set_u32(body + value, v);
    }

    if flags & 8 != 0 {
        let word = h.u32(body + at::FLAGS);
        h.set_u32(body + at::FLAGS, word | 1);
    }
    if flags & 0x10 != 0 {
        let word = h.u32(body + at::FLAGS);
        h.set_u32(body + at::FLAGS, word | 2);
    }
    h.overlay_a(object).await;
    h.overlay_b(object).await;
    let word = h.u32(body + at::FLAGS) | 0x80;
    h.set_u32(body + at::FLAGS, word);
    word
}

/// A new group of `16b840` with both its floats `value` and the flag word
/// `flags`; the datum, -1 when the array is full (the record is then left
/// alone).
async fn made<H: SlotHost>(h: &mut H, value: u32, flags: u16) -> u32 {
    let datum = h.group_new().await;
    if datum != NONE {
        let data = h.u32(h.group_array() + DATA);
        let at = data.wrapping_add((datum & 0xffff).wrapping_mul(GROUP_SIZE));
        h.set_u32(at.wrapping_add(4), value);
        h.set_u32(at.wrapping_add(8), value);
        h.set_u16(at.wrapping_add(2), flags);
    }
    datum
}

/// The channel records the two overlay selects drive: `1086e0`'s (the
/// position's animation record) and `1087c0`'s (the power's).
pub const POSITION_CHANNEL: u32 = 0x18c;
pub const POWER_CHANNEL: u32 = 0x1ac;
/// The body's signed offset of its animation block, none `0xffff`.
const ANIMATION_MANAGER: u32 = 0x12a;
/// The animation block's graph tag and the three words the find takes.
const GRAPH: u32 = 0x68;
const GRAPH_WORDS: [u32; 3] = [0x70, 0x74, 0x78];
/// The channel mask both calls take.
const CHANNEL_MASK: u32 = 0x40;

/// `1086e0` and `1087c0 (eax: name; object: stack 0) -> al`; `ret 4`, the
/// two the same but for the channel record (`channel`: body `+18c` or
/// `+1ac`). No object, or a body with no animation block, answers 0 at
/// once with the name's upper bytes. Otherwise the channel keeps the name
/// when `1cb4c0` says so (its answer); else, with a graph (block `+68`),
/// the find `1dbc80` writes the overlay into the frame's slot, and one
/// found (its high word not none) with the graph still there is started
/// (`1c6470`), which answers 1 when it starts. Every path past the first
/// two marks the object (`b7360`), whose `eax` lies above the answer.
pub async fn overlay_select<H: SlotHost>(h: &mut H, channel: u32, name: u32, object: u32) -> u32 {
    if object == NONE {
        return name & !0xff;
    }
    let body = h.object_body(object);
    let manager = h.u16(body.wrapping_add(ANIMATION_MANAGER));
    if manager == 0xffff {
        return name & !0xff;
    }
    let anim = body.wrapping_add(manager as i16 as i32 as u32);
    let record = body.wrapping_add(channel);
    let mut answer = h.overlay_held(anim, name, record).await;
    if answer == 0 {
        let graph = h.u32(anim.wrapping_add(GRAPH));
        let [w70, w74, w78] = GRAPH_WORDS.map(|off| anim.wrapping_add(off));
        let (b, c) = (h.u32(w74), h.u32(w78));
        if graph != NONE {
            let a = h.u32(w70);
            let definition = h.definition(graph);
            let slot = h.overlay_slot();
            h.overlay_find(name, anim, [definition, slot, a, b, c, 0, 0, 0]).await;
            if h.u16(slot.wrapping_add(2)) != 0xffff {
                let graph = h.u32(anim.wrapping_add(GRAPH));
                if graph != NONE {
                    let found = h.u32(slot);
                    if h.overlay_start(record, graph, [found, name, NONE, NONE, 1]).await != 0 {
                        answer = 1;
                    }
                }
            }
        }
    }
    let eax = h.mark_chain(object).await;
    (eax & !0xff) | u32::from(answer)
}

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;
