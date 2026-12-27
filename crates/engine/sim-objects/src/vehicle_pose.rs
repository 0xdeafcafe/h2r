//! The vehicle pose's channels `f0760` and their callback `f06e0` as typed
//! Rust (docs/engine/sim-world/sim-world-design.md, slice K4; the guest contract is
//! docs/engine/sim-objects/object-update-entries.md, "Slot pose callees"). [`channels`] is
//! `f0760 (object, callback, frame)`, which the vehicle pose slot `f0f50`
//! calls with the per-channel callback; [`sample`] is `f06e0`.
//!
//! **`f0760`.** Reads the vehicle's definition, model and animation graph
//! ([`Facts`]) and the body's root velocity (`ba1d0`). With no graph or no
//! animation manager (body `+12a`) it returns. Otherwise it initialises the
//! channel record (`1c62f0`); when the manager's animation (`+68`) differs
//! from [`VehiclePart::ANIMATION`] and its `+74` and `+78` are set, it
//! stores it, finds six named channels (`1cb9d0`) into
//! [`VehiclePart::CHANNELS`] and three indexed ones (`1cc1a0`) into
//! [`VehiclePart::INDEXED`]. Each of the six named channels whose record's
//! word `+2` is not none binds (`1c6470`) and, when it binds, calls the
//! callback with its weight: [`VehiclePart::STEER`]; the velocity's
//! projection on the body's basis over the definition's `+1f4`, scaled
//! into 0..1; the speed or the forward speed over `+1f4` or `+1f8`
//! clamped to 0..1 ([`ratio`]); and [`VehiclePart::FRONT_WHEEL_TRAVEL`],
//! [`VehiclePart::BACK_WHEEL_TRAVEL`] over `+20c`. Then it walks the graph's channel
//! list (`1dceb0`), binding and calling back each entry with a weight
//! from the analog byte at body `+398` plus the entry's channel (a byte
//! over 255, or 1.0 for `ff`), and the three indexed channels with their
//! weight at body `+288`, scaled into 0..1.
//!
//! **`f06e0`.** With the record's word `+6` not none it resolves the
//! record's animation (`1daea0`); the animation's byte `+12` (read at
//! guest address `0x12` when the record names none) picks the sample
//! `1c7100` or, for `ff`, `1c7200`.
//!
//! Float arithmetic is `f32` in retail's operand order (scalar SSE). Each
//! comparison is the `comiss` and its branch: `jbe` is "not greater", so a
//! NaN takes it.
//!
//! | Callee | Registers in | Stack | Out |
//! |---|---|---|---|
//! | `ba1d0` | `eax` object, `ecx` `&vector` | 0 | the vector |
//! | `1c62f0` | `ecx` `&record` | | |
//! | `1cb9d0` | `eax` block, `edx` kind, `edi` id, `ebx` `&out` | kind | `eax` `&out` |
//! | `1cc1a0` | `eax` block, `edx` index, `esi` `&out` | | `eax` `&out` |
//! | `1c6470` | `eax` `&record`, `ecx` graph datum, `edx` 0 | animation, -1 x4 | `al` |
//! | `1dceb0` | `eax` `&iterator`, `edx` the animation's definition | | `al` |
//! | callback | | object, graph, `&record`, weight, 0, 1.0, frame | |
//! | `1daea0` | `edx` the record's definition | its word `+4` | `eax` |
//! | `1c7100` | `eax` weight, `ebx` -1, `ecx` scale, `edx` a | weight, a, scale, frame `[2]`, `[0]`, `[1]` | |
//! | `1c7200` | `eax` frame, `ebx` record, `ecx` scale, `edx` frame `[2]` | weight, scale, frame `[0]`, `[1]` | |

use guest_layout::Datum;
use std::future::Future;

use crate::object_core::ObjectCore;
use crate::sse::Sse;
use crate::table::ObjectRecord;
use crate::vehicle::{BODY_END, VehiclePart};

const NONE: u32 = u32::MAX;
/// Body `+398`: the analog weights the graph's list entries pick from.
const ANALOG: u32 = 0x398;
/// Body `+288`: the indexed channels' weights.
const TAIL: usize = 0x288;
/// The binary32 1.0 every callback call is handed as its scale.
pub const CALLBACK_SCALE: u32 = 0x3f80_0000;
/// The kind of the overlay animations `1c7200` samples.
const OVERLAY: u8 = 0xff;

/// The ids `f0760` finds its six named channels by, and the kind it finds
/// them in.
pub const FIND_IDS: [u32; 6] = [0x0800_0078, 0x0400_0079, 0x0800_007a, 0x0800_007b, 0x0c00_007d, 0x1100_05c9];
pub const FIND_KIND: u32 = 0x0700_0101;

/// Image constants: `1/255` (`45dbb4`), the half (`45dbbc`) and 1.0
/// (`45dbc0`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Constants {
    pub scale255: f32,
    pub half: f32,
    pub one: f32,
}

/// What the entry reads of the tags: the animation graph's definition
/// address (the vehicle's definition's model's graph; 0 when none), and
/// the vehicle definition's floats `+1f4`, `+1f8` and `+20c`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Facts {
    pub graph: u32,
    pub forward: f32,
    pub reverse: f32,
    pub rate: f32,
}

/// Which of the frame's two channel records a call is on: the one the
/// named and indexed channels bind, or the graph list's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Main,
    List,
}

/// The reads and calls `f0760` makes. Each callout is handed the body: the
/// live host writes it out before the call and reads it back after.
pub trait PoseHost {
    fn pose_constants(&self) -> Constants;
    /// The facts of the vehicle definition `datum` names.
    fn facts(&self, datum: Datum) -> Facts;
    /// `ba1d0(object, &vector, 0)`: the root's velocity change.
    fn pose_velocity(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = [f32; 3]> + Send;
    /// `1c62f0` over the main record.
    fn record_init(&mut self, body: &mut ObjectRecord) -> impl Future<Output = ()> + Send;
    /// `1cb9d0` for the named channel `which` (0 to 5, [`FIND_IDS`]): the
    /// word at the address it answers.
    fn find(&mut self, body: &mut ObjectRecord, block: u32, which: usize) -> impl Future<Output = u32> + Send;
    /// `1cc1a0` for the indexed channel `index`: the word at the address
    /// it answers.
    fn indexed(&mut self, body: &mut ObjectRecord, block: u32, index: u32) -> impl Future<Output = u32> + Send;
    /// `1c6470` over `slot`'s record with the manager's graph datum in ECX.
    fn bind(
        &mut self,
        body: &mut ObjectRecord,
        slot: Slot,
        graph_datum: u32,
        animation: u32,
    ) -> impl Future<Output = bool> + Send;
    /// The callback with `(object, graph, &record, weight, 0, 1.0, frame)`.
    fn weigh(
        &mut self,
        body: &mut ObjectRecord,
        object: u32,
        graph: u32,
        slot: Slot,
        weight: u32,
        frame: u32,
    ) -> impl Future<Output = ()> + Send;
    /// The list iterator's start over the animation's definition: `1dceb0`,
    /// after the record and the iterator are initialised.
    fn list_begin(&mut self, body: &mut ObjectRecord, animation: u32) -> impl Future<Output = bool> + Send;
    /// `1dceb0` for the next entry.
    fn list_next(&mut self, body: &mut ObjectRecord, animation: u32) -> impl Future<Output = bool> + Send;
    /// The animation the iterator's entry names.
    fn list_animation(&self) -> u32;
    /// The channel the iterator's entry names (an index into the analog
    /// bytes).
    fn list_channel(&self) -> u32;
}

/// One animation manager's fields: `+68`, `+74`, `+78`.
#[derive(Clone, Copy)]
struct Block {
    animation: u32,
    first: u32,
    second: u32,
}

fn word(body: &ObjectRecord, at: usize) -> u32 {
    let bytes = body.body.get(at..at + 4).unwrap_or_else(|| {
        unimplemented!("vehicle pose: the read at body +{at:#x} is outside the {}-byte body", body.body.len())
    });
    u32::from_le_bytes(bytes.try_into().expect("four bytes"))
}

fn float(body: &ObjectRecord, at: usize) -> f32 {
    f32::from_bits(word(body, at))
}

/// Where the animation manager is in the body.
fn manager(body: &ObjectRecord, offset: i16) -> usize {
    usize::try_from(offset).ok().filter(|&at| at + 0x7c <= body.body.len()).unwrap_or_else(|| {
        unimplemented!(
            "vehicle pose: the animation manager offset {offset:#x} is not inside the {}-byte body",
            body.body.len()
        )
    })
}

fn block(body: &ObjectRecord, at: usize) -> Block {
    Block { animation: word(body, at + 0x68), first: word(body, at + 0x74), second: word(body, at + 0x78) }
}

#[allow(clippy::neg_cmp_op_on_partial_ord)]
/// `f0aed..f0b34` (and `f0bda..f0c21`): `value` over the definition's
/// `+1f4` (when positive) or `+1f8`, `x * h + h` clamped to 0..1; a divisor
/// not above 0 answers the half.
fn ratio(value: f32, forward: f32, reverse: f32, k: &Constants) -> f32 {
    let divisor = if value > 0.0 { forward } else { reverse };
    if !(divisor > 0.0) {
        return k.half;
    }
    let r = value / divisor * k.half + k.half;
    if 0.0 > r {
        0.0
    } else if r > k.one {
        k.one
    } else {
        r
    }
}

/// The weight of named channel `i`, once it bound.
fn named_weight(i: usize, body: &ObjectRecord, facts: &Facts, k: &Constants, v: [f32; 3]) -> u32 {
    match i {
        0 => body.part_field(VehiclePart::STEER).to_bits(),
        1 => {
            // The velocity's projection on `up x forward`, then over the
            // definition's `+1f4`, `(x / d + 1) * h`.
            let f = body.field(ObjectCore::FORWARD);
            let u = body.field(ObjectCore::UP);
            // The callback sees the exact SSE bits, including the indefinite
            // NaN when a stationary vehicle has a zero forward limit.
            let mut s = Sse::new();
            let mut difference = |a, b, c, d| {
                let left = s.mul(a, b);
                let right = s.mul(c, d);
                s.sub(left, right)
            };
            let across = difference(u[1], f[2], u[2], f[1]);
            let along = difference(f[0], u[2], u[0], f[2]);
            let lift = difference(u[0], f[1], f[0], u[1]);
            let x = s.mul(v[0], across);
            let y = s.mul(along, v[1]);
            let z = s.mul(v[2], lift);
            let xy = s.add(x, y);
            let sum = s.add(xy, z);
            let ratio = s.div(sum, facts.forward);
            let shifted = s.add(ratio, k.one);
            s.mul(shifted, k.half).to_bits()
        }
        2 => ratio(body.part_field(VehiclePart::SPEED), facts.forward, facts.reverse, k).to_bits(),
        3 => {
            let f = body.field(ObjectCore::FORWARD);
            let speed = f[2] * v[2] + f[1] * v[1] + v[0] * f[0];
            ratio(speed, facts.forward, facts.reverse, k).to_bits()
        }
        _ => {
            let numerator =
                if i == 4 { body.part_field(VehiclePart::FRONT_WHEEL_TRAVEL) } else { body.part_field(VehiclePart::BACK_WHEEL_TRAVEL) };
            let weight = if facts.rate > 0.0 { numerator / facts.rate } else { 0.0 };
            weight.to_bits()
        }
    }
}

/// `f0760 (object, callback, frame)`; `ret c`. The callback is the host's.
pub async fn channels<H: PoseHost>(host: &mut H, body: &mut ObjectRecord, object: u32, frame: u32) {
    assert!(
        body.body.len() >= BODY_END,
        "vehicle pose: a body of {} bytes is shorter than a vehicle's {BODY_END:#x}",
        body.body.len()
    );
    let k = host.pose_constants();
    let facts = host.facts(body.field(ObjectCore::DEFINITION));
    let velocity = host.pose_velocity(body, object).await;
    if facts.graph == 0 {
        return;
    }
    let offset = body.field(ObjectCore::ANIMATION_MANAGER);
    if offset == -1 {
        return;
    }
    let at = manager(body, offset);
    let address = body.body_addr.wrapping_add(at as u32);
    host.record_init(body).await;

    let first = block(body, at);
    if first.animation != body.part_field(VehiclePart::ANIMATION) && first.first != NONE && first.second != NONE {
        body.set_part_field(VehiclePart::ANIMATION, first.animation);
        for which in 0..FIND_IDS.len() {
            let found = host.find(body, address, which).await;
            let mut named = body.part_field(VehiclePart::CHANNELS);
            named[which] = found;
            body.set_part_field(VehiclePart::CHANNELS, named);
        }
        for index in 0..3usize {
            let found = host.indexed(body, address, index as u32).await;
            let mut indexed = body.part_field(VehiclePart::INDEXED);
            indexed[index] = found;
            body.set_part_field(VehiclePart::INDEXED, indexed);
        }
    }

    // The six named channels.
    for i in 0..FIND_IDS.len() {
        let animation = body.part_field(VehiclePart::CHANNELS)[i];
        if animation >> 16 == 0xffff {
            continue;
        }
        let graph_datum = block(body, at).animation;
        if graph_datum == NONE {
            continue;
        }
        if !host.bind(body, Slot::Main, graph_datum, animation).await {
            continue;
        }
        let weight = named_weight(i, body, &facts, &k, velocity);
        host.weigh(body, object, facts.graph, Slot::Main, weight, frame).await;
    }

    // The graph's channel list.
    let mut more = host.list_begin(body, block(body, at).animation).await;
    while more {
        let graph_datum = block(body, at).animation;
        if graph_datum != NONE {
            let entry = host.list_animation();
            if host.bind(body, Slot::List, graph_datum, entry).await {
                let index = ANALOG.wrapping_add(host.list_channel()) as usize;
                let analog = *body.body.get(index).unwrap_or_else(|| {
                    unimplemented!(
                        "vehicle pose: the analog byte at body +{index:#x} is outside the {}-byte body",
                        body.body.len()
                    )
                });
                let weight = if analog == 0xff { k.one } else { f32::from(analog) * k.scale255 };
                host.weigh(body, object, facts.graph, Slot::List, weight.to_bits(), frame).await;
            }
        }
        more = host.list_next(body, block(body, at).animation).await;
    }

    // The three indexed channels.
    for i in 0..3usize {
        let animation = body.part_field(VehiclePart::INDEXED)[i];
        if animation >> 16 == 0xffff {
            continue;
        }
        let w = float(body, TAIL + 4 * i) * k.half + k.half;
        let weight = if 0.0 > w {
            0.0
        } else if w > k.one {
            k.one
        } else {
            w
        };
        let graph_datum = block(body, at).animation;
        if graph_datum == NONE {
            continue;
        }
        if host.bind(body, Slot::Main, graph_datum, animation).await {
            host.weigh(body, object, facts.graph, Slot::Main, weight.to_bits(), frame).await;
        }
    }
}

/// The reads and calls `f06e0` makes.
pub trait SampleHost {
    /// Whether the record's word `+6` names an animation.
    fn named(&self, record: u32) -> bool;
    /// `1daea0` over the record's tag and its word `+4`: the animation.
    fn animation(&mut self, record: u32) -> impl Future<Output = u32> + Send;
    /// The animation's byte `+12`.
    fn kind(&self, animation: u32) -> u8;
    /// The frame's three words.
    fn frame(&self, frame: u32) -> [u32; 3];
    /// `1c7100`, the record in `esi`: it reads the record's graph, clip
    /// and flags from there.
    fn sample(&mut self, record: u32, weight: u32, a: u32, scale: u32, words: [u32; 3]) -> impl Future<Output = ()> + Send;
    /// `1c7200`.
    fn overlay(
        &mut self,
        record: u32,
        weight: u32,
        scale: u32,
        frame: u32,
        words: [u32; 3],
    ) -> impl Future<Output = ()> + Send;
}

/// `f06e0 (object, graph, record, weight, a, scale, frame)`; `ret 1c`.
pub async fn sample<H: SampleHost>(host: &mut H, record: u32, weight: u32, a: u32, scale: u32, frame: u32) {
    let animation = if host.named(record) { host.animation(record).await } else { 0 };
    // `1daea0` answers 0 for an unnamed record or a clip it cannot find;
    // retail then reads the byte at `+12` of the low page, a zero here.
    let kind = if animation == 0 { 0 } else { host.kind(animation) };
    let words = host.frame(frame);
    if kind == OVERLAY {
        host.overlay(record, weight, scale, frame, words).await;
    } else {
        host.sample(record, weight, a, scale, words).await;
    }
}

#[cfg(test)]
mod tests;
