//! The item update `10b4d0` as typed Rust (docs/engine/sim-world/sim-world-design.md,
//! slice K5; the guest contract is docs/engine/sim-objects/object-update-bodies-types.md,
//! "Slice 11 bodies"): the `item` descriptor's slot `+40`, which weapons,
//! equipment and garbage inherit (a weapon runs it before its own
//! `fdfb0`). [`update`] is `async` over [`ItemHost`], which answers the
//! reads of the game's data and makes each guest callee one awaited guest
//! call; the body is a working copy ([`ObjectRecord`]) the host writes out
//! before a call and reads back after.
//!
//! In order, for an object in the world (body `+04` bit 8):
//!
//! 1. Not woken by an early mover ([`LATCH`] bit 0), at entry or once the
//!    callees of step 2 have run: wake for post (`bba20`).
//! 2. Woken, and unless the definition's `+bc` bit 2: while [`FLAGS`] bit 5
//!    is set and its word [`SPECIAL`] is the image's, the ground test
//!    `184000` decides the fall (yes: only the result; no: the bit is
//!    cleared and the object falls by the scaled gravity vector); else with
//!    [`FLAGS`] bit 6, the holder `badc0` (none: clear the bit and fall)
//!    hands its node matrices (`b8bd0`), a transform (`142570`) and the
//!    attached move `10d710` ([`attached`]). Then [`FLAGS`] bit 4 scales the angular velocity
//!    change [`ANGULAR_VELOCITY`] by the image's constant and runs the spin
//!    `10d5f0` ([`spin`]).
//! 3. The garbage timer [`TIMER`], while positive, counts down; unless the
//!    network mode is 4, at zero the item deletes itself: `bc190`, then,
//!    when definition `+110` is set, an effect from the object's origin
//!    (`b9dd0`, `d6660`, `ba300`, `d6c80`), then `176780` and `b8540`.
//!
//! Then, with body `+c8` (in the world) or the parent (not) not none and
//! definition `+104` positive, `16eb20(&definition[104])`; and always
//! the follow `10b850(object)` ([`follow`]; it reads the early mover's record).
//! The result is the byte every one of the steps above sets, over the
//! follow's `eax`. The attached move, the spin and the follow are Rust
//! kernels the host runs at the `ESP` retail's call gives them (`10b624`:
//! the entry's less `0xc8`; `10b6dc`, `10b837`: less `0xc0`); the table's
//! other callees are guest calls.
//!
//! Float arithmetic is `f32` in retail's operand order (scalar SSE).
//!
//! | Callee | Registers in | Stack | Out |
//! |---|---|---|---|
//! | `184000` | `eax` [`GROUND_A`], `ecx` [`GROUND_B`] | | `al` |
//! | `badc0` | `eax` the holder, `edx` retained for the node | -1 | `eax` |
//! | `b8bd0` | `eax` the holder | the node | `eax` |
//! | `142570` | `eax` body `+140`, `edx` `&out` | the matrix | `edx` |
//! | `10d710` ([`attached`]) | `eax` the transform's `edx`, `edi` body `+158` | object, 0 | |
//! | `10cf80` | `eax` `&vector` | object, 0 | |
//! | `10d5f0` ([`spin`]) | `eax` object | | |
//! | `bba20` | `eax` object | | |
//! | `bc190` | `eax` object, `ecx` `&vector` | | the vector |
//! | `b9dd0` | `eax` object, `esi` `&origin` | | the origin |
//! | `d6660` | `edx` `&record` | the effect | |
//! | `ba300` | `eax` `&location`, `ecx` object | | |
//! | `d6c80` | | `&record`, -1 | |
//! | `176780` | `edx` object, `ebx` `&vector`, `xmm0` 0 | the effect, 0, 0, 0 | |
//! | `b8540` | | object | |
//! | `16eb20` | | `&definition[104]` | |
//! | `10b850` ([`follow`]) | | object | `eax` |

use guest_layout::{Datum, Off};
use sim_tags::generated::layout::Item;
use std::future::Future;

use crate::kind_part::in_body;
use crate::object_core::ObjectCore;
use crate::table::ObjectRecord;
use crate::vehicle::LATCH;

pub use part::ItemPart;

pub mod attached;
pub mod contact;
pub mod flags;
pub mod part;
pub mod push;
pub mod set_unit;
pub mod follow;
mod follow_hit;
mod follow_turn;
pub mod spin;
pub mod upright;

const NONE: u32 = u32::MAX;

/// The item base fields as body offsets ([`ItemPart`], from `+12c`).
pub const FLAGS: Off<u16> = in_body(ItemPart::FLAGS);
/// The flag word's low byte: bit 4 damps the velocity change, bit 5 and
/// bit 6 pick the fall.
pub const FLAG_BYTE: Off<u8> = Off::new(in_body(ItemPart::FLAGS).offset);
/// The garbage timer.
pub const TIMER: Off<u16> = in_body(ItemPart::TIMER);
/// Compared with the image's [`Constants::special`].
pub const SPECIAL: Off<u16> = in_body(ItemPart::SPECIAL);
/// The ground test's second argument.
pub const GROUND_B: Off<i16> = in_body(ItemPart::GROUND_B);
/// Bit 3 lets the ground test run.
pub const MODE: Off<u8> = in_body(ItemPart::MODE);
/// The ground test's first argument.
pub const GROUND_A: Off<u8> = in_body(ItemPart::GROUND_A);
/// The node the attached move reads.
pub const NODE: Off<u8> = in_body(ItemPart::NODE);
/// The object the item rests on.
pub const HOLDER: Off<u32> = in_body(ItemPart::RESTS_ON);
/// Body `+94..+a0`: the angular velocity the damping scales and the spin turns by.
pub const ANGULAR_VELOCITY: Off<[f32; 3]> = Off::new(0x94);
/// Body `+c8`: the handle the final definition call tests.
pub const FOLLOW: Off<u32> = Off::new(0xc8);
/// What the update reaches: `+158` is the attached move's `edi`.
pub const BODY_END: usize = 0x15c;
/// Body `+c1`: bit 0 says physics holds the item.
pub(crate) const HELD_BY_PHYSICS: Off<u8> = Off::new(0xc1);
/// A word of the body no record names (`+112`); the unwake test and the
/// follow need it not all ones.
pub(crate) const STAND_IN: Off<u16> = Off::new(0x112);

/// Image constants and the globals the update reads once.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Constants {
    /// The word `4686c4` body `+130` is compared with.
    pub special: u16,
    /// The game time's step (`+4`).
    pub step: f32,
    /// The `f32` the pointer at `51e9c4` names.
    pub fall_scale: f32,
    /// The vector at `4687bc`.
    pub fall_vector: [f32; 3],
    /// The damping factor `45dc84`.
    pub damping: f32,
}

/// The definition's fields the update reads.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Definition {
    /// The tag's address.
    pub address: u32,
    pub flags: u32,
    pub predicted_bitmap_count: i32,
    /// `+110`: the effect the item leaves, none for no effect.
    pub effect: u32,
    /// `+128`: what `176780` is handed.
    pub deleted: u32,
}

impl Definition {
    /// Read the item layer shared by weapons and equipment, in guest order.
    pub fn read(address: u32, word: impl Fn(u32) -> u32) -> Self {
        let item = Item::at(address);
        Self {
            address,
            flags: word(item.addr_of(Item::ITEM_FLAGS)),
            predicted_bitmap_count: word(item.addr_of(Item::PREDICTED_BITMAPS_COUNT)) as i32,
            effect: word(item.addr_of(Item::DETONATION_DAMAGE_EFFECT)),
            deleted: word(item.addr_of(Item::DETONATION_EFFECT)),
        }
    }
}

/// The reads and calls the update makes. Each callout is handed the body.
pub trait ItemHost {
    fn constants(&self) -> Constants;
    fn definition(&self, datum: Datum) -> Definition;
    /// The network mode byte (`[game globals + c]`).
    fn network_mode(&self) -> u8;
    fn ground_test(&mut self, body: &mut ObjectRecord, a: u8, b: i16) -> impl Future<Output = bool> + Send;
    /// `badc0(holder, -1)`. The caller retains EDX for the node argument.
    fn lookup(&mut self, body: &mut ObjectRecord, holder: u32, edx: u32) -> impl Future<Output = (u32, u32)> + Send;
    /// `b8bd0(holder, node)`: its `eax`.
    fn node_matrices(&mut self, body: &mut ObjectRecord, holder: u32, node: u32) -> impl Future<Output = u32> + Send;
    /// `142570(body + 140, &out, matrix)`: its `edx`.
    fn transform(&mut self, body: &mut ObjectRecord, matrix: u32) -> impl Future<Output = u32> + Send;
    /// The attached move `10d710(edx, body + 158, object, 0)` ([`attached::attached_move`]).
    fn attached_move(&mut self, body: &mut ObjectRecord, object: u32, edx: u32) -> impl Future<Output = ()> + Send;
    /// `10cf80(&vector, object, 0)`.
    fn fall(&mut self, body: &mut ObjectRecord, object: u32, vector: [f32; 3]) -> impl Future<Output = ()> + Send;
    /// The spin `10d5f0(object)` ([`spin::spin`]).
    fn damped(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
    fn wake_for_post(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
    /// `bc190(object, &vector)`: the vector.
    fn before_delete(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = [u32; 3]> + Send;
    /// `b9dd0(object, &origin)`, after the effect record's word `+7c` is
    /// set to none: the origin.
    fn origin(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = [u32; 3]> + Send;
    /// `d6660(&record, link)`.
    fn effect_record(&mut self, body: &mut ObjectRecord, link: u32) -> impl Future<Output = ()> + Send;
    /// The record's fields from the vector, 1.0 and the origin, and
    /// `ba300(&location, object)` between them.
    fn effect_place(
        &mut self,
        body: &mut ObjectRecord,
        object: u32,
        vector: [u32; 3],
        origin: [u32; 3],
    ) -> impl Future<Output = ()> + Send;
    /// `d6c80(&record, -1)`.
    fn effect_new(&mut self, body: &mut ObjectRecord) -> impl Future<Output = ()> + Send;
    /// `176780(deleted, 0, 0, 0)` with `edx` the object, `ebx` the vector
    /// `bc190` made and `xmm0` zero.
    fn delete_effect(&mut self, body: &mut ObjectRecord, object: u32, deleted: u32) -> impl Future<Output = ()> + Send;
    /// `b8540(object)`.
    fn delete(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = ()> + Send;
    /// `16eb20(&definition[104])`.
    fn definition_call(&mut self, body: &mut ObjectRecord, address: u32) -> impl Future<Output = ()> + Send;
    /// The follow `10b850(object)` ([`follow::follow`]): its `eax`.
    fn follow(&mut self, body: &mut ObjectRecord, object: u32) -> impl Future<Output = u32> + Send;
}

/// `10b593..10b5ce`: the gravity vector scaled by the step and the image's
/// scale.
fn fall_vector(k: &Constants) -> [f32; 3] {
    let scale = k.step * k.fall_scale;
    k.fall_vector.map(|v| v * scale)
}

/// `10b4d0 (object) -> al`, and `10b850`'s `eax` above it: the function's
/// `eax`.
pub async fn update<H: ItemHost>(host: &mut H, body: &mut ObjectRecord, object: u32) -> u32 {
    assert!(
        body.body.len() >= BODY_END,
        "item: a body of {} bytes is shorter than the item part's {BODY_END:#x}",
        body.body.len()
    );
    let def = host.definition(body.field(ObjectCore::DEFINITION));
    let mut k = host.constants();
    // A game's factor on the world's gravity for its definition (the
    // gravity seam; 1 for Halo 2's tags, which leaves the scale as it is).
    k.fall_scale = crate::gravity::scaled(k.fall_scale, body.field(ObjectCore::DEFINITION).raw());
    let mut result = false;
    let shifted_flags = body.field(ObjectCore::BODY_FLAGS) >> 8;
    let in_world = shifted_flags & 1 != 0;

    if in_world {
        if body.field(LATCH) & 1 != 0 {
            if def.flags >> 2 & 1 == 0 {
                result |= fall_or_follow(host, body, object, &k, shifted_flags).await;
            }
            if body.field(FLAGS) >> 4 & 1 != 0 {
                let damped = body.field(ANGULAR_VELOCITY).map(|x| x * k.damping);
                body.set_field(ANGULAR_VELOCITY, damped);
                host.damped(body, object).await;
                result = true;
            }
        }
        // `10b6e6`: the latch is read again after the callees above, which
        // can clear it (the first test, `10b524`, jumps straight to `10b6ef`).
        if body.field(LATCH) & 1 == 0 {
            host.wake_for_post(body, object).await;
            result = true;
        }
        let timer = body.field(TIMER);
        if (timer as i16) > 0 {
            let timer = timer - 1;
            body.set_field(TIMER, timer);
            if host.network_mode() != 4 && timer == 0 {
                delete(host, body, object, &def).await;
            }
            result = true;
        }
    }

    let follow = if in_world { body.field(FOLLOW) } else { body.field(ObjectCore::PARENT).raw() };
    if follow != NONE && def.predicted_bitmap_count > 0 {
        host.definition_call(body, Item::at(def.address).addr_of(Item::PREDICTED_BITMAPS_COUNT)).await;
    }
    let eax = host.follow(body, object).await;
    (eax & !0xff) | u32::from(result)
}

/// `10b532..10b629`: the ground test and the fall, or the holder's attached
/// move. Whether it set the result.
async fn fall_or_follow<H: ItemHost>(
    host: &mut H, body: &mut ObjectRecord, object: u32, k: &Constants, shifted_flags: u32,
) -> bool {
    let flags = body.field(FLAGS);
    // `10b554` writes only DX when checking the surface type.
    let mut edx = shifted_flags;
    let on_surface = flags & u16::from(ItemPart::RESTING_ON_SURFACE) != 0;
    if on_surface {
        edx = (edx & 0xffff_0000) | u32::from(body.field(SPECIAL));
    }
    if on_surface && edx as u16 == k.special {
        if body.field(MODE) & 8 == 0 {
            return false;
        }
        let (a, b) = (body.field(GROUND_A), body.field(GROUND_B));
        if host.ground_test(body, a, b).await {
            return true;
        }
        body.set_field(FLAGS, body.field(FLAGS) & !u16::from(ItemPart::RESTING_ON_SURFACE));
        host.fall(body, object, fall_vector(k)).await;
        return true;
    }
    if flags & u16::from(ItemPart::RESTING_ON_OBJECT) == 0 {
        return false;
    }
    let holder = body.field(HOLDER);
    let (found, edx) = host.lookup(body, holder, edx).await;
    if found == 0 {
        let vector = fall_vector(k);
        body.set_field(FLAGS, body.field(FLAGS) & !u16::from(ItemPart::RESTING_ON_OBJECT));
        host.fall(body, object, vector).await;
    } else {
        // `10b5f1` zero-extends the node into DX, then pushes all of EDX.
        let node = (edx & 0xffff_0000) | u32::from(body.field(NODE));
        let matrix = host.node_matrices(body, holder, node).await;
        let out = host.transform(body, matrix).await;
        host.attached_move(body, object, out).await;
    }
    true
}

/// `10b739..10b7ff`: the item deletes itself, leaving its effect.
async fn delete<H: ItemHost>(host: &mut H, body: &mut ObjectRecord, object: u32, def: &Definition) {
    let vector = host.before_delete(body, object).await;
    if def.effect != NONE {
        let origin = host.origin(body, object).await;
        host.effect_record(body, def.effect).await;
        host.effect_place(body, object, vector, origin).await;
        host.effect_new(body).await;
    }
    host.delete_effect(body, object, def.deleted).await;
    host.delete(body, object).await;
}

#[cfg(test)]
mod tests;
