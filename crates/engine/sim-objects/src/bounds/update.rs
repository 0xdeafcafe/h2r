//! The bounds update `bdef0 (object: stack 0) -> al`, `ret 4`, as a typed
//! kernel over [`TransformHost`] (docs/engine/sim-objects/object-update.md,
//! "Slice 4 bodies"): the object's two bounding spheres from its root node
//! matrix and definition, and its place in the spatial partition.
//!
//! A crate (`bloc`, type 11) with a physics component (`+b4`) whose body
//! flags `+c0` bit 6 is set asks `1d44f0` for the first sphere
//! (`(component record, &body+30, &body+3c)`); when it answers, the sphere
//! is the component's. Otherwise the centre is the definition's offset
//! (`+08..+10`, scaled when the root matrix scale is not 1) through the
//! root node matrix, and the radius body `+a0` × definition `+04`. The
//! second sphere is the centre plus definition `+24..+2c` with radius `+a0`
//! × `+20` when `+20` is above zero (`comiss`, `jbe`), else a copy of the
//! first. Definition flags (`+02`) bit 12 picks the sphere the partition
//! registers (`+40`, `+4c`).
//!
//! In the partition (body `+04` bit 8, read at the entry): when the
//! registered centre moved by more than `[45e02c]` (squared distance,
//! `comiss`, `ja`) or the radius changed (`ucomiss`), `b87b0(object)`,
//! the new sphere stored, `b8600(object, 0)` and true; else false and
//! nothing more stored. Not in the partition: stored, true. The callouts
//! stay guest calls for the reasons [`crate::transforms`] gives: `1d44f0`
//! is the physics world's (H1), `b87b0` and `b8600` the partition's (W1).
//!
//! The float operations are retail's scalar SSE in retail's order on
//! [`Sse`]; [`super::spheres`] and [`super::relink`] are the same
//! arithmetic as a pure kernel for a speculated pass.

use guest_layout::datum::layout::DATA;
use guest_layout::{Off, points};

use crate::object_core::ObjectCore;
use crate::sse::Sse;
use crate::transforms::{self, NONE, TransformHost, addr::COMPONENTS};

/// `1d44f0 (record, &centre, &radius) -> al`, `ret 0c`.
pub const COMPONENT_SPHERE: u32 = 0x001d_44f0;
/// The guest functions [`update`] calls.
pub const GUEST_CALLS: &[u32] = &[COMPONENT_SPHERE, transforms::addr::DISCONNECT, transforms::addr::CONNECT];
/// `[45dbd8]`: the 0.0 the second radius scale is compared with.
pub const ZERO: u32 = 0x0045_dbd8;
/// `[45e02c]`: the squared distance a registered centre may move.
pub const MOVED: u32 = 0x0045_e02c;
/// `1 << type` of a crate (`bloc`, type 11).
const CRATE_BIT: u32 = 0x800;

const fn words(f: Off<[f32; 3]>) -> Off<[u32; 3]> {
    Off::new(f.offset)
}
const fn word(f: Off<f32>) -> Off<u32> {
    Off::new(f.offset)
}

const CENTRE: Off<[u32; 3]> = words(ObjectCore::BOUND_CENTER);
const RADIUS: Off<u32> = word(ObjectCore::BOUND_RADIUS);
const SECOND_CENTRE: Off<[u32; 3]> = words(ObjectCore::DYNAMIC_CENTER);
const SECOND_RADIUS: Off<u32> = word(ObjectCore::DYNAMIC_RADIUS);
const REGISTERED_CENTRE: Off<[u32; 3]> = words(ObjectCore::PARTITION_CENTER);
const REGISTERED_RADIUS: Off<u32> = word(ObjectCore::PARTITION_RADIUS);
const SCALE: Off<u32> = word(ObjectCore::SCALE);

fn f(w: u32) -> f32 {
    f32::from_bits(w)
}

/// `bdef0`: true when the spheres were registered anew (or the object is
/// not in the partition), false when the partition's sphere still holds.
pub async fn update<H: TransformHost>(h: &mut H, object: u32) -> bool {
    let tag = h.field(object, ObjectCore::DEFINITION).raw();
    let tags = h.read32(points::TAG_ENTRIES.base);
    let def = h.read32(tags.wrapping_add((tag & 0xffff) << 4).wrapping_add(8));
    let in_partition = (h.field(object, ObjectCore::BODY_FLAGS) >> 8) & 1 != 0;

    let mut from_component = false;
    let component = h.field(object, ObjectCore::PHYSICS);
    if component != NONE
        && (1u32.wrapping_shl(u32::from(h.field(object, ObjectCore::BODY_KIND)) & 31)) & CRATE_BIT != 0
        && (h.field(object, ObjectCore::PHYSICS_FLAGS) >> 6) & 1 != 0
    {
        let data = h.read32(h.read32(COMPONENTS).wrapping_add(DATA));
        let record = data.wrapping_add((component & 0xffff).wrapping_mul(0xa0));
        let body = h.body_addr(object);
        from_component = h.component_sphere(record, body.wrapping_add(CENTRE.offset), body.wrapping_add(RADIUS.offset)).await;
    }

    if !from_component {
        let m = h.node_matrix(object, 0);
        let offset = h.vector(def.wrapping_add(8));
        let mut s = Sse::new();
        let v = transforms::scaled(&mut s, &m, offset, h.read32(transforms::addr::ONE));
        let centre = transforms::rows(&mut s, &m, v, true);
        h.set_field(object, CENTRE, centre);
        let radius = s.mul(f(h.field(object, SCALE)), f(h.read32(def.wrapping_add(4))));
        h.set_field(object, RADIUS, radius.to_bits());
    }

    let mut s = Sse::new();
    let dynamic = h.read32(def.wrapping_add(0x20));
    let centre = h.field(object, CENTRE);
    if s.at_most(f(dynamic), f(h.read32(ZERO))) {
        // A copy of the first sphere.
        h.set_field(object, SECOND_CENTRE, centre);
        let radius = h.field(object, RADIUS);
        h.set_field(object, SECOND_RADIUS, radius);
    } else {
        let d = h.vector(def.wrapping_add(0x24));
        let second: [u32; 3] = std::array::from_fn(|i| s.add(f(centre[i]), f(d[i])).to_bits());
        h.set_field(object, SECOND_CENTRE, second);
        let radius = s.mul(f(h.field(object, SCALE)), f(h.read32(def.wrapping_add(0x20))));
        h.set_field(object, SECOND_RADIUS, radius.to_bits());
    }

    let (centre, radius) = if (h.read16(def.wrapping_add(2)) >> 12) & 1 != 0 {
        (h.field(object, SECOND_CENTRE), h.field(object, SECOND_RADIUS))
    } else {
        (h.field(object, CENTRE), h.field(object, RADIUS))
    };

    if in_partition {
        let registered = h.field(object, REGISTERED_CENTRE);
        let dz = s.sub(f(centre[2]), f(registered[2]));
        let dx = s.sub(f(centre[0]), f(registered[0]));
        let dy = s.sub(f(centre[1]), f(registered[1]));
        let zz = s.mul(dz, dz);
        let xx = s.mul(dx, dx);
        let zx = s.add(zz, xx);
        let yy = s.mul(dy, dy);
        let squared = s.add(zx, yy);
        let moved = s.above(squared, f(h.read32(MOVED)));
        if !moved && !s.differs(f(h.field(object, REGISTERED_RADIUS)), f(radius)) {
            return false;
        }
        h.disconnect(object).await;
    }
    h.set_field(object, REGISTERED_CENTRE, centre);
    h.set_field(object, REGISTERED_RADIUS, radius);
    if in_partition {
        h.connect(object, 0).await;
    }
    true
}
