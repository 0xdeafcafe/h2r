//! The machine update `1152e0` (the `mach` descriptor's slot `+40`;
//! docs/engine/sim-objects/object-update-entries.md, "Slice 11: small types") as a typed
//! system over [`MachineHost`].
//!
//! `(object: stack 0) -> al`; `ret 4`. A machine is a device whose position
//! drives one of two behaviours (the definition's kind word), then
//! answers its wake flags. In retail order:
//!
//! 1. Config bit 12 (the physics component follows the machine): when the
//!    power is not near zero, or config bit 10 is set, and the body has
//!    a component, the component is updated to the power, at least one
//!    with bit 10 and zero without (`1d24a0`). The result becomes 1.
//! 2. With an animation (`+12a` an offset, the record at `+18c` named) the
//!    driver is the body at that offset.
//! 3. Kind 2, a cycling machine: the position rate is `(1 - power) *
//!    rate_zero + rate_one * power`, an x87 sum the host evaluates
//!    ([`MachineHost::cycle_rate`]); `+144` is zeroed; when the rate is
//!    above the threshold the position advances by rate times the tick,
//!    wrapping at one (the driver is played and reset on the wrap), the
//!    attached effect is told, the guest is notified, the driver plays the
//!    position and the machine's device group takes it. The result becomes 1.
//! 4. Kind 0, a door, unless door flag bit 0: the result becomes 1; every
//!    fourth tick (staggered by the object) outside network mode 4 a
//!    spatial visit around the machine collects the objects near it, and
//!    each one that blocks ([`blocks`]) sets the blocked bit; a blocked
//!    door raises its group to one and sets its timer to -3. Then each
//!    entry of the door's range gets its bit set or cleared by the position
//!    state (the position is not zero) and its word set to `clamp(position) * scale`
//!    ([`MachineHost::door_entry`]); a fully open door counts its timer up
//!    and at the definition's timeout drops its group to zero.
//! 5. Flag bit 2 (`+12c`): the object is reset (`bd020`) and the bit
//!    cleared. When it was set, or an ancestor is a POST object, the
//!    machine is woken (`115b10`, `bba20`) and the result is 1 over the
//!    high bytes of the wake's `eax`; otherwise `115c70` answers and the
//!    result byte is the one the steps above built.
//!
//! The retail body also leaves the x87 stack as it found it and
//! ends with `ebx`, `esi`, `edi` and `ebp` restored, so the typed entry
//! tracks neither. The guest still owns what each callout does; the
//! records are [`MachineState`], [`MachineDoor`] and [`MachineDefinition`].

use std::future::Future;

use crate::device::DeviceAnimation;

pub mod import;

/// Offsets from the body: the records and the animation record.
pub mod at {
    /// The start of [`MachineState`](super::MachineState).
    pub const STATE: u32 = 0x12c;
    /// The start of [`MachineDoor`](super::MachineDoor).
    pub const DOOR: u32 = 0x1cc;
    /// The animation record the driver steps (`+18c`).
    pub const ANIMATION: u32 = 0x18c;
    /// The definition's fields the update reads start here.
    pub const DEFINITION: u32 = 0xc8;
}

/// Flag bits of [`MachineState::flags`].
pub mod flags {
    /// The machine is to be reset and woken.
    pub const WAKE: u32 = 0x4;
    /// The door's group value counts as open (the device flag `0x100`, moving).
    pub const GROUP_POSITION: u32 = 0x100;
}

guest_layout::record! {
    /// The machine part of a body, from `+12c` ([`at::STATE`]) to `+144`.
    pub struct MachineState: 0x1c, storage = bytes {
        /// The machine flags ([`flags`]).
        flags @ 0x00: u32,
        power @ 0x08: f32,
        /// The device group datum, all ones for none.
        group @ 0x10: u32,
        position @ 0x14: f32,
        /// Zeroed by the cycling machine.
        position_rate @ 0x18: f32,
    }
}

guest_layout::record! {
    /// The door part of a body, from `+1cc` ([`at::DOOR`]).
    pub struct MachineDoor: 0x12, storage = bytes {
        /// Bit 0: no spatial visit; bit 1: the timer stays zero; bit 2 and
        /// bit 3: what blocks.
        flags @ 0x00: u32,
        /// Ticks the door has stood open; -3 after something blocked it.
        timer @ 0x04: i32,
        /// The first entry of the door's range.
        range_start @ 0x0e: i16,
        /// How many entries.
        range_count @ 0x10: i16,
    }
}

guest_layout::record! {
    /// The machine definition's fields the update reads, from `+c8`.
    pub struct MachineDefinition: 0x64, storage = bytes {
        /// The position rate at power one (`+c8`).
        rate_one @ 0x00: f32,
        /// The position rate at power zero (`+d0`).
        rate_zero @ 0x08: f32,
        /// The spatial visit's radius (`+118`).
        radius @ 0x50: f32,
        /// 0 a door, 2 a cycling machine.
        kind @ 0x54: u16,
        /// Seconds an open door waits before its group drops.
        timeout @ 0x58: f32,
        /// The word scale at position zero (`+124`).
        scale_low @ 0x5c: f32,
        /// The word scale at position one (`+128`).
        scale_high @ 0x60: f32,
    }
}

const NONE: u32 = u32::MAX;
const ONE: f32 = 1.0;
pub use crate::device::CALLBACK;

/// The cycling machine's rate: the `f32` the x87 sum stored, and whether
/// its extended-precision magnitude was above the threshold.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CycleRate {
    pub value: f32,
    pub above: bool,
}

/// What a visited object is: the fields the door's test reads.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Candidate {
    /// The header's type byte.
    pub kind: u8,
    /// The definition's `+1ec` bit 20.
    pub definition_bit_20: bool,
    /// The body's `+10a` bit 2.
    pub body_bit_2: bool,
    /// The definition's `+bc` bit 14.
    pub definition_bit_14: bool,
    /// The body's `+13c`, all ones for none.
    pub group: u32,
    /// The body's `+30`, `+34`, `+38`.
    pub position: [f32; 3],
}

/// The direction `door_forward` leaves: the marker's or the basis'
/// forward, and the centre the position is measured from (the frame's
/// copy of the machine's own, which a found marker leaves as it was).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Facing {
    pub forward: [f32; 3],
    pub centre: [f32; 3],
}

/// One step up the parent chain: whether the header marks a POST
/// object, and the parent of that object's body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ancestor {
    pub post: bool,
    pub parent: u32,
}

/// The body fields, tables and guest calls of `1152e0`, answered by the
/// caller.
pub trait MachineHost {
    /// The object datum.
    fn object(&self) -> u32;
    /// The body's address.
    fn body_address(&self) -> u32;
    fn state(&self) -> MachineState;
    fn door(&self) -> MachineDoor;
    fn definition(&self) -> MachineDefinition;
    /// The word at `+c0`.
    fn config(&self) -> u16;
    /// The physics component index at `+b4`, all ones for none.
    fn component(&self) -> u32;
    /// The attached effect at `+d4`, all ones for none.
    fn effect(&self) -> u32;
    /// The animation record at `+18c`.
    fn animation_record(&self) -> DeviceAnimation;
    /// The driver: the body plus the offset at `+12a`, when it is not -1.
    fn driver(&self) -> Option<u32>;
    /// The tick's length in seconds.
    fn dt(&self) -> f32;
    /// The game tick counter (`[game time + 8]`).
    fn tick(&self) -> u32;
    /// The network mode byte (`[game globals + 0xc]`).
    fn network_mode(&self) -> u8;
    /// The threshold below which a position or rate counts as zero.
    fn epsilon(&self) -> f32;
    /// The scale of the words the door writes.
    fn word_scale(&self) -> f32;
    /// The value (`+4`) of a device group's record.
    fn group_value(&self, group: u32) -> f32;
    /// The body's `+14`, the parent datum.
    fn parent(&self) -> u32;
    /// The body's `+3c`, the radius a definition without one falls back to.
    fn fallback_radius(&self) -> f32;
    fn candidate(&self, datum: u32) -> Candidate;
    /// The header's flag byte and the body's `+14` of a parent.
    fn ancestor(&self, datum: u32) -> Ancestor;
    /// `(1 - power) * rate_zero + rate_one * power` summed in x87
    /// extended precision, stored to `f32`, and whether its magnitude is
    /// above [`epsilon`](Self::epsilon).
    fn cycle_rate(&self, power: f32, definition: &MachineDefinition) -> CycleRate;
    /// One entry of the door's range: its bit is set or cleared, and its
    /// word is `scaled` through `fistp`.
    fn door_entry(&mut self, index: i32, set: bool, scaled: f32);

    fn set_flags(&mut self, flags: u32);
    fn set_position(&mut self, v: f32);
    fn set_position_rate(&mut self, v: f32);
    fn set_timer(&mut self, v: i32);
    fn set_group_value(&mut self, group: u32, v: f32);

    /// `1d24a0(component, value)`.
    fn component_update(&mut self, component: u32, value: f32) -> impl Future<Output = ()> + Send;
    /// `1c6620(esi: record, value)`.
    fn driver_reset(&mut self, record: u32, value: f32) -> impl Future<Output = ()> + Send;
    /// `1c6920(esi: record, value, driver, callback, object)`.
    fn driver_play(&mut self, record: u32, value: f32, driver: u32, object: u32) -> impl Future<Output = ()> + Send;
    /// `b58c0(effect, 0x400)`.
    fn attach_effect(&mut self, effect: u32) -> impl Future<Output = ()> + Send;
    /// `107520(object)`.
    fn notify(&mut self, object: u32) -> impl Future<Output = ()> + Send;
    /// `bb050(1, 3, location, centre, radius, buffer, 16)`: the datums
    /// of the objects near the machine.
    fn spatial_visit(&mut self, radius: f32) -> impl Future<Output = Vec<u32>> + Send;
    /// `b8d30` for the marker, then `b9fc0` for the basis when no marker
    /// was found: the forward the door tests against.
    fn door_forward(&mut self, object: u32) -> impl Future<Output = Facing> + Send;
    /// `1071e0(group, value)`.
    fn group_set(&mut self, group: u32, value: f32) -> impl Future<Output = ()> + Send;
    /// `bd020(object)`.
    fn reset(&mut self, object: u32) -> impl Future<Output = ()> + Send;
    /// `115b10(eax: object, 0)`.
    fn awake(&mut self, object: u32) -> impl Future<Output = ()> + Send;
    /// `bba20(eax: object)`: its `eax`.
    fn wake_post(&mut self, object: u32) -> impl Future<Output = u32> + Send;
    /// `115c70(eax: object)`: its `eax`.
    fn asleep(&mut self, object: u32) -> impl Future<Output = u32> + Send;
}

/// `1152e0`: the `eax` retail returns.
pub async fn update<H: MachineHost>(h: &mut H) -> u32 {
    let object = h.object();
    let body = h.body_address();
    let definition = h.definition();
    let mut result = false;

    // The component follows the machine's power.
    let config = h.config();
    let floor = config >> 10 & 1 != 0;
    let near_zero = h.state().power().abs() < h.epsilon();
    if config >> 12 & 1 != 0 && (!near_zero || floor) {
        let component = h.component();
        if component != NONE {
            let base = if floor { ONE } else { 0.0 };
            let power = h.state().power();
            let value = if power > base { power } else { base };
            h.component_update(component, value).await;
            result = true;
        }
    }

    let driver = if h.animation_record().named() { h.driver() } else { None };
    let record = body + at::ANIMATION;
    let kind = definition.kind();
    if kind == 2 {
        cycle(h, &definition, driver, record, object, &mut result).await;
    }
    if kind == 0 {
        door(h, &definition, object, &mut result).await;
    }

    // `11599b`: the wake.
    let wake = h.state().flags() & flags::WAKE != 0;
    if wake {
        h.reset(object).await;
        let now = h.state().flags();
        h.set_flags(now & !flags::WAKE);
    }
    let mut post = wake;
    let mut at = h.parent();
    while !post && at != NONE {
        let step = h.ancestor(at);
        post = step.post;
        at = step.parent;
    }
    if post {
        h.awake(object).await;
        let eax = h.wake_post(object).await;
        (eax & !0xff) | 1
    } else {
        let eax = h.asleep(object).await;
        (eax & !0xff) | u32::from(result)
    }
}

/// `11541a`: the cycling machine.
async fn cycle<H: MachineHost>(
    h: &mut H,
    definition: &MachineDefinition,
    driver: Option<u32>,
    record: u32,
    object: u32,
    result: &mut bool,
) {
    if driver.is_some() {
        let position = h.state().position();
        h.driver_reset(record, position).await;
    }
    let power = h.state().power();
    h.set_position_rate(0.0);
    let rate = h.cycle_rate(power, definition);
    if !rate.above {
        return;
    }
    let mut next = h.dt() * rate.value + h.state().position();
    h.set_position(next);
    if next >= ONE {
        next -= ONE;
        h.set_position(next);
        if let Some(driver) = driver {
            h.driver_play(record, ONE, driver, object).await;
            h.driver_reset(record, 0.0).await;
        }
    }
    let effect = h.effect();
    if effect != NONE {
        h.attach_effect(effect).await;
    }
    h.notify(object).await;
    if let Some(driver) = driver {
        let position = h.state().position();
        h.driver_play(record, position, driver, object).await;
    }
    let state = h.state();
    if state.group() != NONE {
        h.set_group_value(state.group(), state.position());
    }
    *result = true;
}

/// `115571`: the door.
async fn door<H: MachineHost>(h: &mut H, definition: &MachineDefinition, object: u32, result: &mut bool) {
    let flags = h.door().flags();
    if flags & 1 == 0 {
        *result = true;
        if h.tick().wrapping_add(object) & 3 == 0 && h.network_mode() != 4 {
            let radius = definition.radius();
            let radius = if h.epsilon() > radius { h.fallback_radius() } else { radius };
            let near = h.spatial_visit(radius).await;
            let mut blocked = false;
            for datum in near {
                blocked |= blocks(h, object, datum, flags).await;
            }
            if blocked {
                let group = h.state().group();
                if group != NONE {
                    h.group_set(group, ONE).await;
                }
                h.set_timer(-3);
            }
        }
    }

    // `1157e4`: the words.
    let state = h.state();
    let group = state.group();
    let set = if group == NONE {
        false
    } else if state.flags() & flags::GROUP_POSITION != 0 && h.group_value(group) != 0.0 {
        true
    } else {
        state.position() != 0.0
    };
    let start = i32::from(h.door().range_start());
    let end = i32::from(h.door().range_count()).wrapping_add(start);
    if start < end {
        let (low, high) = (definition.scale_low(), definition.scale_high());
        let scale = h.word_scale();
        for index in start..end {
            let value = (high - low) * h.state().position() + low;
            // `clamp` keeps a NaN, as the compares do.
            let value = value.clamp(0.0, ONE);
            h.door_entry(index, set, value * scale);
        }
    }

    // `11592d`: the timer.
    let position = h.state().position();
    if position != ONE || h.door().flags() & 2 != 0 || h.network_mode() == 4 {
        h.set_timer(0);
        return;
    }
    let timer = h.door().timer().wrapping_add(1);
    h.set_timer(timer);
    if timer as f32 * h.dt() > definition.timeout() {
        let group = h.state().group();
        if group != NONE {
            h.group_set(group, 0.0).await;
        }
    }
    *result = true;
}

/// `115620`: whether a visited object blocks the door.
async fn blocks<H: MachineHost>(h: &mut H, object: u32, datum: u32, door_flags: u32) -> bool {
    let c = h.candidate(datum);
    // A type-1 object the definition does not mark with bit 20 never
    // blocks and skips the body's bit 2; every other type is skipped by it.
    let gated = (1u32 << (c.kind & 31)) & 2 != 0 && !c.definition_bit_20;
    if !gated && c.body_bit_2 {
        return false;
    }
    if c.definition_bit_14 || gated {
        return false;
    }
    if door_flags & 4 == 0 && (door_flags & 8 == 0 || c.group == NONE) {
        return true;
    }
    // `1156cc`: an open door blocks without looking; a closed one blocks
    // what is behind it.
    if h.state().position() != 0.0 {
        return true;
    }
    let f = h.door_forward(object).await;
    let dx = c.position[0] - f.centre[0];
    let dy = c.position[1] - f.centre[1];
    let dz = c.position[2] - f.centre[2];
    let dot = f.forward[0] * dx + f.forward[2] * dz + f.forward[1] * dy;
    let ahead = dot > 0.0;
    !ahead
}

#[cfg(test)]
mod tests;
