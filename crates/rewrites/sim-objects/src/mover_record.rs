//! The early-mover record `109660` (docs/rewrites/sim-objects/object-update-bodies-core.md,
//! "What `109660` writes") as a typed system over [`MoverHost`].
//!
//! `(index: ecx, mover: eax)`; `ret`; no result. It fills the record of
//! list index `index` (`[5107f0] + index * e8`, [`MoverRecord`]) for the
//! mover's physics component. In retail order:
//!
//! 1. No component (body `+b4` none), or no shape definition behind the
//!    mover's physics model: `+e5` and `+e4` are cleared.
//! 2. The rigid body is the component's default (`+18`, a signed byte, when
//!    it is below the count at `+74`) until the pick loop finds the first
//!    rigid body whose shape list holds a shape with flag bit 4 (`+18` of
//!    the shape, 0x90 bytes apiece). None found and no default: step 1's
//!    clearing.
//! 3. With `+e5` set, the current block becomes the previous one: the
//!    transform `+7c` to `+48`, the vectors `+24`, `+3c`, `+0c` to `+18`,
//!    `+30`, `+00`; `+e4` is set. The body transform `1d08e0` then fills
//!    `+7c` ([`MoverHost::body_transform`]).
//! 4. The two velocity vectors (`+24`, `+3c`: the state's `+40` and `+50`,
//!    or the zero vector for a static body, the byte `+40`) and the
//!    vector `+0c` (the state's `+70`); `+e5` is set. Without `+e4` the
//!    body ends here, `eax` the state's first word with its low byte
//!    cleared.
//! 5. With `+e4`: the inverse of the previous transform `141590` into a
//!    temporary, the product `142a60` of that and the current transform
//!    into `+b0`, then the basis is orthonormalised: `+b4`, `+c0` and `+cc`
//!    are normalised (`30bf0`), the up vector `+cc` loses its component
//!    along forward `+b4`, is normalised again, `+c0` becomes up x forward
//!    and is normalised. `eax` is the last normalise's.
//!
//! The vector arithmetic is `f32` in retail's operation order (SSE scalar
//! single precision). The guest keeps what `1d08e0`, `141590`, `142a60` and
//! `30bf0` do; they write the record in guest memory, so the kernel stores
//! its record before each call and loads it after
//! ([`MoverHost::store`], [`MoverHost::record`]).

use std::future::Future;

/// Offsets from the record the callouts are given.
pub mod at {
    /// The previous transform (13 words).
    pub const PREVIOUS_TRANSFORM: u32 = 0x48;
    /// The current transform (13 words), written by `1d08e0`.
    pub const TRANSFORM: u32 = 0x7c;
    /// The delta transform previous^-1 x current, written by `142a60`.
    pub const DELTA: u32 = 0xb0;
    /// The delta's forward vector.
    pub const FORWARD: u32 = 0xb4;
    /// The delta's left vector.
    pub const LEFT: u32 = 0xc0;
    /// The delta's up vector.
    pub const UP: u32 = 0xcc;
}

/// Flag bits of the shape definition's byte `+18`.
pub const SHAPE_FLAGGED: u8 = 0x10;

const NONE: u32 = u32::MAX;

guest_layout::record! {
    /// One early-mover record: the previous block (`+00..+7c`), the current
    /// block (`+0c..+af`), the delta transform and the two state bytes.
    pub struct MoverRecord: 0xe8, storage = bytes {
        /// The previous vector from the state's `+70` (`+00`).
        previous_centre @ 0x00: [f32; 3],
        /// The vector from the state's `+70` (`+0c`).
        centre @ 0x0c: [f32; 3],
        /// The previous `linear` (`+18`).
        previous_linear @ 0x18: [f32; 3],
        /// The vector from the state's `+40` (`+24`), zero for a static body.
        linear @ 0x24: [f32; 3],
        /// The previous `angular` (`+30`).
        previous_angular @ 0x30: [f32; 3],
        /// The vector from the state's `+50` (`+3c`), zero for a static body.
        angular @ 0x3c: [f32; 3],
        /// The previous transform (`+48`): scale, nine rotation words, position.
        previous_transform @ 0x48: [f32; 13],
        /// The current transform (`+7c`), written by `1d08e0`.
        transform @ 0x7c: [f32; 13],
        /// The delta transform's scale (`+b0`).
        delta_scale @ 0xb0: f32,
        /// The delta's forward row (`+b4`).
        forward @ 0xb4: [f32; 3],
        /// The delta's left row (`+c0`).
        left @ 0xc0: [f32; 3],
        /// The delta's up row (`+cc`).
        up @ 0xcc: [f32; 3],
        /// The delta's position (`+d8`).
        delta_position @ 0xd8: [f32; 3],
        /// A previous block exists (`+e4`).
        previous_valid @ 0xe4: u8,
        /// The current block is written (`+e5`).
        written @ 0xe5: u8,
    }
}

guest_layout::record! {
    /// The physics component's fields the record reads (`0xa0` bytes apiece
    /// in the components' data array).
    pub struct MoverComponent: 0x78, storage = bytes {
        /// The default rigid body, a signed byte, negative for none.
        default_body @ 0x18: u8,
        /// The rigid bodies' array, `0x60` bytes apiece.
        rigid @ 0x70: u32,
        /// How many rigid bodies.
        count @ 0x74: i32,
    }
}

guest_layout::record! {
    /// One entry of a component's rigid-body array.
    pub struct MoverRigid: 0x50, storage = bytes {
        /// The rigid body object.
        body @ 0x40: u32,
        /// The shape list: one signed byte per shape.
        shapes @ 0x48: u32,
        /// How many shapes.
        shape_count @ 0x4c: i32,
    }
}

guest_layout::record! {
    /// A rigid body object.
    pub struct MoverBody: 0x41, storage = bytes {
        /// The body's state.
        state @ 0x3c: u32,
        /// Nonzero for a static body: its velocities are the zero vector.
        fixed @ 0x40: u8,
    }
}

guest_layout::record! {
    /// A rigid body's state: the words the record copies.
    pub struct MoverState: 0x7c, storage = bytes {
        linear @ 0x40: [f32; 3],
        angular @ 0x50: [f32; 3],
        centre @ 0x70: [f32; 3],
    }
}

/// The object's, the tables' and the record's data, and the guest calls of
/// `109660`, answered by the caller.
pub trait MoverHost {
    /// The mover's physics component's address, none when body `+b4` is none.
    fn component(&self) -> Option<u32>;
    /// The shape definition behind the mover's physics model, none when the
    /// model names no shapes.
    fn shapes(&self) -> Option<u32>;
    fn component_record(&self, component: u32) -> MoverComponent;
    /// The component's rigid body `index`.
    fn rigid(&self, component: &MoverComponent, index: u32) -> MoverRigid;
    /// The signed shape byte `index` of a rigid body's list.
    fn shape(&self, rigid: &MoverRigid, index: i32) -> i8;
    /// The flag byte (`+18`) of shape `shape` of the definition `shapes`.
    fn shape_flags(&self, shapes: u32, shape: i8) -> u8;
    fn body(&self, rigid: &MoverRigid) -> MoverBody;
    fn state(&self, body: &MoverBody) -> MoverState;
    /// The vector the static body's velocities copy (`[4687a4]` points at it).
    fn zero(&self) -> [f32; 3];
    /// The record as guest memory holds it.
    fn record(&self) -> MoverRecord;
    /// Writes the record to guest memory.
    fn store(&mut self, record: &MoverRecord);
    /// Clears the record's `+e5` and `+e4`.
    fn clear(&mut self);

    /// `1d08e0(esi: record + 7c, ecx: component, eax: rigid body index)`: the
    /// index is the one the search picked (frame `+1c` in retail).
    fn body_transform(&mut self, component: u32, rigid: u32) -> impl Future<Output = ()> + Send;
    /// `141590(ecx: record + 48, eax: temporary)`.
    fn inverse(&mut self) -> impl Future<Output = ()> + Send;
    /// `142a60(edx: temporary, ecx: record + 7c, stack: record + b0)`.
    fn product(&mut self) -> impl Future<Output = ()> + Send;
    /// `30bf0(eax: record + offset)`; its `eax`.
    fn normalise(&mut self, offset: u32) -> impl Future<Output = u32> + Send;
}

/// `109660`: the `eax` retail returns.
pub async fn update<H: MoverHost>(h: &mut H) -> u32 {
    let Some(component) = h.component() else { return none(h) };
    let Some(shapes) = h.shapes() else { return none(h) };
    let record = h.component_record(component);
    let count = record.count();

    // The default rigid body, when it is in range; then the first with a
    // flagged shape.
    let first = record.default_body() as i8;
    let mut picked = if first >= 0 && i32::from(first) < count { i32::from(first) as u32 } else { NONE };
    if count > 0 {
        let mut index = 0u32;
        'rigids: loop {
            let rigid = h.rigid(&record, index);
            for shape in 0..rigid.shape_count().max(0) {
                if h.shape_flags(shapes, h.shape(&rigid, shape)) & SHAPE_FLAGGED != 0 {
                    picked = index;
                    break 'rigids;
                }
            }
            index += 1;
            if index as i32 >= count {
                break;
            }
        }
    }
    if picked == NONE {
        return none(h);
    }

    // The current block becomes the previous one.
    let mut r = h.record();
    if r.written() != 0 {
        r.set_previous_transform(r.transform());
        r.set_previous_linear(r.linear());
        r.set_previous_angular(r.angular());
        r.set_previous_centre(r.centre());
        r.set_previous_valid(1);
    }
    h.store(&r);
    h.body_transform(component, picked).await;

    // The velocities and the vector from the body's state.
    let rigid = h.rigid(&record, picked);
    let body = h.body(&rigid);
    let state = h.state(&body);
    let (linear, angular) = if body.fixed() == 0 {
        (state.linear(), state.angular())
    } else {
        let zero = h.zero();
        (zero, zero)
    };
    let mut r = h.record();
    r.set_linear(linear);
    r.set_angular(angular);
    r.set_centre(state.centre());
    r.set_written(1);
    h.store(&r);
    if r.previous_valid() == 0 {
        return state.centre()[0].to_bits() & !0xff;
    }

    // The delta transform and its basis.
    h.inverse().await;
    h.product().await;
    h.normalise(at::FORWARD).await;
    h.normalise(at::LEFT).await;
    h.normalise(at::UP).await;
    let mut r = h.record();
    r.set_up(orthogonalise(r.up(), r.forward()));
    h.store(&r);
    h.normalise(at::UP).await;
    let mut r = h.record();
    r.set_left(cross(r.up(), r.forward()));
    h.store(&r);
    h.normalise(at::LEFT).await
}

/// `1099e7`: no component, no shape definition or no rigid body.
fn none<H: MoverHost>(h: &mut H) -> u32 {
    h.clear();
    NONE
}

/// `up - forward * (up . forward)`, retail's order: the dot product is
/// `((up.z * fwd.z) + (up.y * fwd.y)) + (fwd.x * up.x)`.
pub fn orthogonalise(up: [f32; 3], forward: [f32; 3]) -> [f32; 3] {
    let dot = up[2] * forward[2] + up[1] * forward[1] + forward[0] * up[0];
    [up[0] - forward[0] * dot, up[1] - forward[1] * dot, up[2] - forward[2] * dot]
}

/// `up x forward`, retail's order: each row is a difference of two products.
pub fn cross(up: [f32; 3], forward: [f32; 3]) -> [f32; 3] {
    [
        up[1] * forward[2] - up[2] * forward[1],
        forward[0] * up[2] - forward[2] * up[0],
        forward[1] * up[0] - forward[0] * up[1],
    ]
}

#[cfg(test)]
mod tests;
