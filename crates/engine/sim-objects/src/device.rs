//! The device update `106790` (the `devi` descriptor's slot `+40`, which
//! machines, controls and light fixtures inherit; docs/engine/sim-objects/object-update.md,
//! "Slice 11: small types") as a typed system over [`DeviceHost`].
//!
//! `(object: stack 0) -> al`; `ret 4`. A device holds a position and a
//! power, each a value that either moves toward a target of its own
//! (flag bits 3 and 4) or follows a device group's value, and each tells
//! the guest when it changes (the notify `107520`, the triggers `107980`,
//! the animation calls). In retail order:
//!
//! 1. Flag bit 8 is cleared.
//! 2. The position half. With [`flags::POSITIONED`] the position steps toward its
//!    target (`107cc0`) until [`flags::POSITION_DONE`] latches, and the change
//!    rate is the step over the tick; without it the position follows the
//!    position group: the rate is limited by the definition's rates (mixed by
//!    the power), the delay counter counts ticks against the
//!    definition's delay, `11eed0` steps the value, and the triggers and
//!    animation calls follow the changes.
//! 3. The power half, the same shape over the power, its group and
//!    its own animation record, with the flag bits [`flags::POWERED`]
//!    and [`flags::POWER_DONE`].
//! 4. With [`flags::WAKE`] set and either the positioned bit or a position
//!    group, a machine is woken (`bd020`, `115b10`) and the bit clears when
//!    the object's sleep timer is zero.
//!
//! The result byte is the one retail keeps at `[esp+13]`: it first holds
//! "the rate is positive" as the position half limits the rate, and is set
//! to 1 wherever the device changed. The return is that byte over the
//! high bytes of the last `eax` retail left, so the kernel tracks them.
//!
//! The records are [`DeviceBody`] (the body's device fields),
//! [`DeviceDefinition`] and [`DeviceAnimation`]; the host answers what the
//! guest still owns, each a callout (`sim_bridge::sim_device`).

use std::future::Future;

pub mod import;

/// The device flag bits of [`DeviceBody::flags`].
pub mod flags {
    /// The position moves toward its own target (`107cc0`).
    pub const POSITIONED: u32 = 0x8;
    /// The power moves toward its own target.
    pub const POWERED: u32 = 0x10;
    /// The position's step is over (latched from `107cc0`'s result).
    pub const POSITION_DONE: u32 = 0x20;
    /// The power's step is over.
    pub const POWER_DONE: u32 = 0x40;
    /// The machine is to be woken.
    pub const WAKE: u32 = 0x80;
    /// Set when both limiting rates are positive; cleared at entry.
    pub const MOVING: u32 = 0x100;
}

/// Offsets from the body: the device record, the fields the callees
/// step, and the two animation records, `0x20` apart.
pub mod at {
    /// The start of [`DeviceBody`](super::DeviceBody).
    pub const DEVICE: u32 = 0x12c;
    pub const POWER: u32 = 0x134;
    pub const POWER_RATE: u32 = 0x138;
    pub const POSITION: u32 = 0x140;
    pub const POSITION_RATE: u32 = 0x144;
    pub const POSITION_ANIMATION: u32 = 0x18c;
    pub const POWER_ANIMATION: u32 = 0x1ac;
    /// The block `107cc0` takes beside the position's animation record.
    pub const POSITION_TARGET: u32 = 0x14c;
    /// The power's.
    pub const POWER_TARGET: u32 = 0x16c;
}

guest_layout::record! {
    /// The device part of a body, from `+12c` ([`at::DEVICE`]) to the
    /// delay counter.
    pub struct DeviceBody: 0x20, storage = bytes {
        /// The device flags ([`flags`]).
        flags @ 0x00: u32,
        /// The power group datum, all ones for none.
        power_group @ 0x04: u32,
        power @ 0x08: f32,
        /// The power's change per second.
        power_rate @ 0x0c: f32,
        /// The position group datum, all ones for none.
        position_group @ 0x10: u32,
        position @ 0x14: f32,
        /// The position's change per second.
        position_rate @ 0x18: f32,
        /// Ticks the position has rested at the group's value.
        delay @ 0x1c: u16,
    }
}

guest_layout::record! {
    /// The device definition's fields the update reads, from `+bc`.
    pub struct DeviceDefinition: 0x5c, storage = bytes {
        /// Bit 0: the stepping function clamps (`dl` of `11eed0`).
        clamp @ 0x00: u8,
        /// The power half's rate scale (`xmm5` of `11eed0`).
        power_scale @ 0x04: f32,
        /// The power half's limit argument.
        power_limit @ 0x08: f32,
        /// At power one: the rate limit (`+c8`), then the second limit
        /// the stepping function takes (`+cc`).
        rate_one @ 0x0c: f32,
        ease_one @ 0x10: f32,
        /// The same at power zero (`+d0`, `+d4`).
        rate_zero @ 0x14: f32,
        ease_zero @ 0x18: f32,
        /// The trigger answered when the rate turns upward through zero.
        turn_up @ 0x24: u32,
        /// The trigger answered when it turns downward.
        turn_down @ 0x2c: u32,
        /// The trigger answered when the step moved and the rate is up.
        moved_up @ 0x34: u32,
        /// The trigger answered when the step moved and it is not.
        moved_down @ 0x3c: u32,
        /// Seconds the position rests before the delay trigger.
        delay @ 0x50: f32,
        /// The trigger the delay answers.
        delay_trigger @ 0x58: u32,
    }
}

guest_layout::record! {
    /// What the update reads of a device animation record (`+18c`,
    /// `+1ac`): the animation graph's tag and the animation index.
    pub struct DeviceAnimation: 0x8, storage = bytes {
        /// The tag datum, all ones for none.
        tag @ 0x00: u32,
        /// The animation index, `0xffff` for none.
        index @ 0x06: u16,
    }
}

impl DeviceAnimation {
    /// Whether the record names an animation.
    pub fn named(&self) -> bool {
        self.tag() != NONE && self.index() != 0xffff
    }
}

const NONE: u32 = u32::MAX;
/// The binary32 constant `1.0` retail reads from `0x45dbc0` (and `0.0`
/// from `0x45dbd8`).
const ONE: f32 = 1.0;
/// The function pointer the animation play takes.
pub const CALLBACK: u32 = 0x000b_f600;

/// What `107cc0` answered: `al`, and the value it wrote through the
/// pointer it was given.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub moved: bool,
    pub value: f32,
}

/// The arguments of `11eed0`: `dl`, `esi` (the field it steps), `edi`
/// (the value it follows), `xmm5` and five stack words (`target`, `dt`,
/// `limit`, 0, 1.0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limited {
    pub clamp: bool,
    /// The field stepped, `esi`: the rate.
    pub step: u32,
    /// The value followed, `edi`.
    pub value: u32,
    pub scale: f32,
    pub target: f32,
    pub dt: f32,
    pub limit: f32,
}

/// The body fields and guest calls of `106790`, answered by the caller.
pub trait DeviceHost {
    /// The object datum.
    fn object(&self) -> u32;
    /// The body's address.
    fn body_address(&self) -> u32;
    /// The device fields as they are now.
    fn body(&self) -> DeviceBody;
    fn definition(&self) -> DeviceDefinition;
    /// A device animation record, as it is now.
    fn animation_record(&self, offset: u32) -> DeviceAnimation;
    /// The animation block's address when the body has one (the offset at
    /// `+12a` is not -1).
    fn animation(&self) -> Option<u32>;
    /// The tick's length in seconds.
    fn dt(&self) -> f32;
    /// The value (`+4`) of a device group's record.
    fn group_value(&self, group: u32) -> f32;
    /// The object's type byte (the header's `+3`).
    fn kind(&self) -> u8;
    /// The object table's data pointer, as it is now.
    fn data(&self) -> u32;
    /// The body address and sleep timer (`+b3`) the table now holds for
    /// the object.
    fn sleep(&self) -> (u32, u8);

    fn set_flags(&mut self, flags: u32);
    fn set_position(&mut self, v: f32);
    fn set_position_rate(&mut self, v: f32);
    fn set_delay(&mut self, v: u16);

    /// `107cc0(object, animation, &out; eax: body + 18c, ecx: body + 14c;
    /// xmm0: the position) -> al`, the position's step.
    fn step_position(&mut self, object: u32, animation: Option<u32>, position: f32) -> impl Future<Output = Step> + Send;
    /// `107cc0(object, animation, 0; eax: body + 1ac, ecx: body + 16c;
    /// xmm0: 0) -> al`, the power's step.
    fn step_power(&mut self, object: u32, animation: Option<u32>) -> impl Future<Output = bool> + Send;
    /// `107520(object)`.
    fn notify(&mut self, object: u32) -> impl Future<Output = ()> + Send;
    /// `107980(edx: object, eax: trigger)`.
    fn trigger(&mut self, object: u32, trigger: u32) -> impl Future<Output = ()> + Send;
    /// `1c6620(esi: record, value)`.
    fn animation_set(&mut self, record: u32, value: f32) -> impl Future<Output = ()> + Send;
    /// `1c6920(esi: record, value, animation, callback, object)`.
    fn animation_play(
        &mut self,
        record: u32,
        value: f32,
        animation: u32,
        object: u32,
    ) -> impl Future<Output = ()> + Send;
    /// `b6760(eax: record) -> al`.
    fn animation_valid(&mut self, record: u32) -> impl Future<Output = bool> + Send;
    /// `11eed0`, `al`: whether it moved.
    fn limited_step(&mut self, call: Limited) -> impl Future<Output = bool> + Send;
    /// `bd020(object)`.
    fn wake_machine(&mut self, object: u32) -> impl Future<Output = ()> + Send;
    /// `115b10(eax: object, 1)`; its `eax`.
    fn wake_path(&mut self, object: u32) -> impl Future<Output = u32> + Send;
}

/// `106790 (object: stack 0) -> al`; the whole `eax`, `ret 4`.
pub async fn update<H: DeviceHost>(h: &mut H) -> u32 {
    let object = h.object();
    let body = h.body_address();
    let animation = h.animation();
    let flag = h.body().flags() & !flags::MOVING;
    h.set_flags(flag);
    // The byte at `[esp+13]`.
    let mut result = false;

    if flag & flags::POSITIONED != 0 {
        if flag & flags::POSITION_DONE == 0 {
            let old = h.body().position();
            let step = h.step_position(object, animation, old).await;
            h.set_position(step.value);
            let rate = (step.value - old) / h.dt();
            h.set_position_rate(rate);
            let now = h.body().flags();
            h.set_flags(if step.moved { now | flags::POSITION_DONE } else { now & !flags::POSITION_DONE });
            h.notify(object).await;
            result = true;
        }
    } else {
        let group = h.body().position_group();
        if group != NONE && follows(h, group, flag).await {
            position_follow(h, object, body, animation, group, &mut result).await;
        }
    }
    power(h, object, body, animation, &mut result).await;
    finish(h, object, result).await
}

/// `1068a4`: whether the group-following position runs this tick. It does
/// when the group's value differs from the position, or the rate is not zero,
/// or the wake flag is up; otherwise the delay counter resets.
async fn follows<H: DeviceHost>(h: &mut H, group: u32, flag: u32) -> bool {
    let value = h.group_value(group);
    if value != h.body().position() || h.body().position_rate() != 0.0 || flag & flags::WAKE != 0 {
        return true;
    }
    h.set_delay(0);
    false
}

/// `10690b`: the animation, the limits, the delay, the rate clip, the
/// step and its triggers. It always leaves `result` set.
async fn position_follow<H: DeviceHost>(
    h: &mut H,
    object: u32,
    body: u32,
    animation: Option<u32>,
    group: u32,
    result: &mut bool,
) {
    if animation.is_some() && h.animation_record(at::POSITION_ANIMATION).named() {
        let position = h.body().position();
        h.animation_set(body + at::POSITION_ANIMATION, position).await;
    }
    let def = h.definition();
    let power = h.body().power();
    let inverse = ONE - power;
    // Both limits mix the definition's two ends by the power: `rate`
    // bounds the rate (and is `xmm5` of the step), `ease` is its third
    // argument.
    let rate_limit = def.rate_one() * power + def.rate_zero() * inverse;
    let ease = def.ease_one() * power + def.ease_zero() * inverse;
    // `[esp+0x13]` (`1069ad` to `1069b4`): 1 when the position rate (`+0x144`) is above zero (`comiss; ja`). It is a local of
    // `10690b`, read at `106a68` and `106ab0` for the direction, not the function's answer, which every path sets.
    let up = h.body().position_rate() > 0.0;
    let moving = ease > 0.0 && rate_limit > 0.0;
    let flag = h.body().flags();
    h.set_flags(if moving { flag | flags::MOVING } else { flag & !flags::MOVING });

    let delay = h.body().delay();
    let dt = h.dt();
    let rested = f32::from(delay as i16) * dt;
    let step = rested >= def.delay() || {
        let position = h.body().position();
        position != 0.0 || position > h.group_value(group)
    };
    if !step {
        let next = delay.wrapping_add(1);
        h.set_delay(next);
        if next == 1 {
            h.trigger(object, def.delay_trigger()).await;
        }
        *result = true;
        return;
    }

    // `106a46`.
    let rate_before = h.body().position_rate();
    let position_before = h.body().position();
    if rate_before.abs() > rate_limit {
        h.set_position_rate(if up { rate_limit } else { 0.0 - rate_limit });
    }
    let target = h.group_value(group);
    let moved = h
        .limited_step(Limited {
            clamp: def.clamp() & 1 != 0,
            step: body + at::POSITION_RATE,
            value: body + at::POSITION,
            scale: rate_limit,
            target,
            dt,
            limit: ease,
        })
        .await;
    if moved {
        h.trigger(object, if up { def.moved_up() } else { def.moved_down() }).await;
    } else {
        let rate = h.body().position_rate();
        // The rate changed sign (or stopped) as the step moved nothing.
        if rate != 0.0 && rate * rate_before <= 0.0 {
            h.trigger(object, if rate <= rate_before { def.turn_down() } else { def.turn_up() }).await;
        }
    }
    let now = h.body().position();
    if position_before != now || h.body().flags() & flags::WAKE != 0 {
        h.notify(object).await;
        if let Some(block) = animation {
            if h.animation_record(at::POSITION_ANIMATION).named() {
                let position = h.body().position();
                h.animation_play(body + at::POSITION_ANIMATION, position, block, object).await;
            }
        }
    }
    *result = true;
}

/// `106b75`: the power half.
async fn power<H: DeviceHost>(h: &mut H, object: u32, body: u32, animation: Option<u32>, result: &mut bool) {
    let flag = h.body().flags();
    if flag & flags::POWERED != 0 {
        if flag & flags::POWER_DONE == 0 {
            let moved = h.step_power(object, animation).await;
            let now = h.body().flags();
            h.set_flags(if moved { now | flags::POWER_DONE } else { now & !flags::POWER_DONE });
            h.notify(object).await;
            *result = true;
        }
        return;
    }
    if flag & flags::POSITIONED != 0 {
        return;
    }
    let group = h.body().power_group();
    if group == NONE {
        return;
    }
    let value = h.group_value(group);
    let state = h.body();
    if value == state.power() && state.power_rate() == 0.0 {
        return;
    }
    if animation.is_some() && h.animation_valid(body + at::POWER_ANIMATION).await {
        let power = h.body().power();
        h.animation_set(body + at::POWER_ANIMATION, power).await;
    }
    let def = h.definition();
    let before = h.body().power();
    let dt = h.dt();
    let target = h.group_value(group);
    h.limited_step(Limited {
        clamp: false,
        step: body + at::POWER_RATE,
        value: body + at::POWER,
        scale: def.power_scale(),
        target,
        dt,
        limit: def.power_limit(),
    })
    .await;
    if before != h.body().power() {
        h.notify(object).await;
        if let Some(block) = animation {
            if h.animation_valid(body + at::POWER_ANIMATION).await {
                let power = h.body().power();
                h.animation_play(body + at::POWER_ANIMATION, power, block, object).await;
            }
        }
    }
    *result = true;
}

/// The globals `107cc0` reads: `[440850]` (the distance under which the
/// value is at its target), `[45dc0c]` (2.0) and `[45dbc0]` (1.0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepConstants {
    pub near: f32,
    pub two: f32,
    pub one: f32,
}

/// Where `107cc0`'s constants are in the image.
pub const STEP_NEAR: u32 = 0x0044_0850;
pub const STEP_TWO: u32 = 0x0045_dc0c;
pub const STEP_ONE: u32 = 0x0045_dbc0;

/// What `107cc0` left in its block and answered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moved {
    /// `bl`: the value reached (or crossed) its target and was set to it.
    pub arrived: bool,
    /// The block's rate (`+4`), when the step wrote it.
    pub rate: Option<f32>,
    /// The block's value (`+0`) as stored, clamped to `0..=1`; also the
    /// value handed to the animation and written through the out pointer.
    pub value: f32,
}

/// The sign `107cc0` takes of a difference: 0 when equal (`ucomiss` with
/// ZF set and PF clear), else -1 when zero is above it, else 1 (a NaN
/// gives 1).
fn sign(v: f32) -> i32 {
    if v == 0.0 {
        0
    } else if 0.0 > v {
        -1
    } else {
        1
    }
}

/// `107cc0`'s arithmetic (`eax`: the animation record, `ecx`: the block of
/// seven floats: value, rate, a start, the target, two thresholds and an
/// acceleration). `named` is false when the record's datum is none or its
/// word `+6` is `0xffff`: the step then does nothing (`None`). The x87
/// differences are `f32` operations stored as `f32`.
#[allow(clippy::neg_cmp_op_on_partial_ord)]
pub fn step_toward(named: bool, block: &[f32; 7], dt: f32, c: &StepConstants) -> Option<Moved> {
    if !named {
        return None;
    }
    let [value, rate, start, target, near_travel, far_travel, accel] = *block;
    let delta = target - value;
    let travel = (value - start).abs();
    let reach = delta.abs();
    let mut rate_out = None;
    let mut rate_now = rate;
    let (power, arrived);
    if c.near > reach {
        power = target;
        arrived = true;
    } else {
        let mut t = travel;
        if near_travel > t {
            t = near_travel - t;
            if !(c.near > t.abs()) {
                let r = ((accel * accel - rate * rate) / (t * c.two)) * dt + rate;
                rate_now = r;
                rate_out = Some(r);
            }
        } else if t > far_travel {
            t = reach;
            if !(c.near > t.abs()) {
                let r = (0.0 - (rate * rate) / (t * c.two)) * dt + rate;
                rate_now = r;
                rate_out = Some(r);
            }
        } else {
            rate_now = accel;
            rate_out = Some(accel);
        }
        let next = rate_now * dt + value;
        let after = target - next;
        if sign(after) != sign(delta) {
            power = target;
            arrived = true;
        } else {
            power = next;
            arrived = false;
        }
    }
    let value = if 0.0 > power {
        0.0
    } else if power > c.one {
        c.one
    } else {
        power
    };
    Some(Moved { arrived, rate: rate_out, value })
}

/// The tag groups `107980` tells apart.
pub const GROUP_EFFECT: u32 = 0x6566_6665;
pub const GROUP_SOUND: u32 = 0x736e_6421;

/// What `107980` does for the group of the trigger's tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerKind {
    /// The tag is an effect: `176780` at the object's marker.
    Effect,
    /// A sound: `189060` on the object.
    Sound,
    /// Anything else: nothing.
    Nothing,
}

/// `107980`'s test of the trigger's tag group.
pub fn trigger_kind(group: u32) -> TriggerKind {
    match group {
        GROUP_EFFECT => TriggerKind::Effect,
        GROUP_SOUND => TriggerKind::Sound,
        _ => TriggerKind::Nothing,
    }
}

/// `106ce2`: the machine wake and the return.
async fn finish<H: DeviceHost>(h: &mut H, object: u32, result: bool) -> u32 {
    let state = h.body();
    let flag = state.flags();
    let eax = (flag & !0xff) | u32::from(result);
    if flag & flags::POSITIONED == 0 && state.position_group() == NONE {
        return eax;
    }
    if flag & flags::WAKE == 0 {
        return eax;
    }
    let mut last = h.data();
    // `1 << type` has bit 7: the type is a machine.
    if (1u32 << (h.kind() & 31)) & 0x80 != 0 {
        h.wake_machine(object).await;
        last = h.wake_path(object).await;
    }
    let asleep = if object == NONE {
        true
    } else {
        let (body, timer) = h.sleep();
        last = body;
        timer == 0
    };
    if asleep {
        let now = h.body().flags();
        h.set_flags(now & 0xffff_ff7f);
    }
    (last & !0xff) | 1
}

#[cfg(test)]
mod tests;
