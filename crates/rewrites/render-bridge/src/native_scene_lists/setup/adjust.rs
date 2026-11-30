//! A unit's node adjustments: the pose tail `0x000bd934` of the pose
//! request `0x000bd610`, which calls `0x001132f0` once `0x00113260` holds
//! (`palette::adjusts_unit_nodes`; docs/rewrites/native-render/objects/native-objects.md,
//! "Object setup").
//!
//! The tail turns up to two of the unit's nodes (the node bytes at body
//! `+0x1f6` and `+0x1f7`) towards a point: a scripted look target stored
//! in the body (`+0x1a4`, when body `+0x148` bit 15 is set, as cutscenes
//! do) or the first local player's point (`0x0014dde0`, `0x0016f3a0`).
//!
//! | Step | Retail | Here |
//! |---|---|---|
//! | the unit's marker `0x4000095` | `0x000b8d30` (`0x000b8ca0`, `0x0010cf50`, `0x001d8f00`, `0x001d8f50`) | [`marker`] |
//! | the target point | `0x0014dde0`, `0x0016f3a0` | [`target`] |
//! | one node | `0x00112e20` | [`adjust`] |
//! | the frame from the marker | `0x001420f0` | [`adjust`] |
//! | the angle matrix | `0x00141ce0` | [`angles`] |
//! | the product | `0x00142a60` | `sim_anim::skeleton::compose` |
//!
//! `0x00112e20` builds a frame from the marker's world forward and up
//! axes at the node's position, takes the direction to the target in it,
//! turns it into a yaw and a pitch, clamps both to the limits at
//! `[0x45dcd4]` and `[0x45dcdc]`, and replaces the node's matrix with the
//! frame composed with the angles' matrix (the node keeps its scale).
//! The SSE arithmetic goes through [`Fp`] lane for lane. The x87 steps
//! (`fsin`, `fcos`, `fpatan`, `fsqrt`) are computed in binary64 and
//! rounded once to the binary32 the guest stores; the guest rounds the
//! extended result instead, which differs only when both roundings land
//! on opposite sides of a binary32 tie.
//!
//! Retail writes the matrices in the sim's pose. The drawn pose is a copy
//! at [`overlay::MATRICES`] (the speaking unit's copy, or one made here),
//! so the sim's matrices are never written.
//!
//! The marker's lookup, the frame and the target are pure reads, and the
//! node tests need no marker, so they run first: a unit with no node to
//! adjust costs nothing.

use std::cmp::Ordering;

use ::sim_anim::markers::{self, Constants, Marker};
use ::sim_anim::skeleton::compose;
use engine::sim_anim::facial::MXCSR;
use sim_core::det::{self, Fp};
use sim_core::math::{NodeMatrix, Vec3};

use super::overlay;
use super::staged::Staged;
use super::*;

/// The marker group the pose tail looks up (`0x001133b?`: `push 4000095h`).
const MARKER_NAME: u32 = 0x0400_0095;
/// `[0x45dcd4]` and `[0x45dcdc]`: the yaw and pitch limits.
const YAW_LIMIT: u32 = 0x0045_dcd4;
const PITCH_LIMIT: u32 = 0x0045_dcdc;
/// `[0x45dbdc]` and `[0x45dc0c]`: the basis leaf's cutoff and dividend.
const BASIS_CUTOFF: u32 = 0x0045_dbdc;
const BASIS_DIVIDEND: u32 = 0x0045_dc0c;
/// `[0x4e8c20] + 0xc`: the four local player slots (`0x0014dde0`).
const LOCAL_PLAYERS: u32 = 0x004e_8c20;
/// `[0x4686c4]` (a word): `0x0016f3a0` returns nothing while it is -1.
const PLAYER_READY: u32 = 0x0046_86c4;
/// The player records `0x0016f3a0` indexes: `0x358` bytes each.
const PLAYER_RECORDS: u32 = 0x004e_9c8c;
const PLAYER_RECORD_SIZE: u32 = 0x358;
/// One node matrix, `0x34` bytes.
const NODE_MATRIX_SIZE: usize = 0x34;
/// The parent chain's bound (retail loops until a parentless object).
const CHAIN: usize = 64;
/// The most instances the lookup gathers, as `engine::sim_anim::markers`.
const INSTANCES_MAX: i32 = 4096;
/// The most groups the lookup scans.
const GROUPS_MAX: i32 = 256;

fn refuse<T>(why: PaletteRefusal) -> Result<T> {
    Err(Refusal::Palette(why))
}

/// `0x001132f0` for the unit `handle` (body `body`, model tag `hlmt`,
/// `nodes` the model's node count): the pose whose matrices are drawn,
/// `pose` itself when no node is adjusted.
pub(super) fn apply(
    m: &mut Staged<'_>,
    tags: u32,
    objects: Pool,
    handle: u32,
    body: u32,
    hlmt: u32,
    nodes: u32,
    pose: u32,
) -> Result<u32> {
    // The node tests: a signed byte per node, below the body's node count
    // (`i16 [+0x110] >> 5`, as the overlay reads it) and set in the
    // model's node mask (`hlmt + 0xa4`, 256 bits). A failed test skips
    // only that node.
    let size = m.u16(at(body, 0x110)?)? as i16;
    let count = (i32::from(size) as u32) >> 5;
    let mask = at(hlmt, 0xa4)?;
    let mut picks = Vec::with_capacity(2);
    for field in [0x1f6, 0x1f7] {
        let index = m.u8(at(body, field)?)? as i8;
        if index < 0 || i64::from(index) >= i64::from(count) {
            continue;
        }
        let word = m.u32(at(mask, (index as u32 / 32) * 4)?)?;
        if word & (1 << (index as u32 % 32)) != 0 {
            picks.push(index as u32);
        }
    }
    if picks.is_empty() {
        return Ok(pose);
    }
    let Some(target) = target(m, body)? else {
        return Ok(pose);
    };
    let Some(marker) = marker(m, tags, objects, handle)? else {
        return Ok(pose);
    };

    // The drawn copy: the matrices of the body's node block, at a scratch
    // retail's speaking copy uses.
    if count == 0
        || count < nodes
        || count * NODE_MATRIX_SIZE as u32 > overlay::RECORDS - overlay::MATRICES
    {
        return refuse(PaletteRefusal::OverlayRecords { size, nodes });
    }
    if pose != overlay::MATRICES {
        let bytes = m.bytes(pose, NODE_MATRIX_SIZE * count as usize)?;
        m.write(overlay::MATRICES, &bytes)?;
    }

    let limits = Limits {
        one: m.u32(ONE)?,
        yaw: m.u32(YAW_LIMIT)?,
        pitch: m.u32(PITCH_LIMIT)?,
    };
    let target = [m.u32(target)?, m.u32(at(target, 4)?)?, m.u32(at(target, 8)?)?];
    let mut fp = Fp::guest(MXCSR);
    for index in picks {
        let addr = at(overlay::MATRICES, index * NODE_MATRIX_SIZE as u32)?;
        let bytes: [u8; NODE_MATRIX_SIZE] = m
            .bytes(addr, NODE_MATRIX_SIZE)?
            .try_into()
            .map_err(|_| Refusal::Layout)?;
        let node = NodeMatrix::from_bytes(&bytes);
        let adjusted = adjust(&mut fp, &limits, &marker.world, target, &node);
        m.write(addr, &adjusted.to_bytes())?;
    }
    if !fp.exact() {
        return refuse(PaletteRefusal::UnitNodeAdjustments);
    }
    Ok(overlay::MATRICES)
}

/// The point the unit turns towards (`0x001132f0..0x00113352`): the body's
/// own look target when body `+0x148` bit 15 is set; else, when body
/// `+0x137` bit 0 is set, the first local player's record (`0x0014dde0`,
/// `0x0016f3a0`). `None` is retail's early exit.
fn target(m: &dyn GuestMemory, body: u32) -> Result<Option<u32>> {
    if m.u32(at(body, 0x148)?)? & 0x8000 != 0 {
        return Ok(Some(at(body, 0x1a4)?));
    }
    if m.u8(at(body, 0x137)?)? & 1 == 0 {
        return Ok(None);
    }
    let slots = at(m.u32(LOCAL_PLAYERS)?, 0xc)?;
    let mut local = None;
    for i in 0..4 {
        if m.u32(at(slots, i * 4)?)? != NONE {
            local = Some(i);
            break;
        }
    }
    let Some(local) = local else {
        return Ok(None);
    };
    if m.u16(PLAYER_READY)? == u16::MAX {
        return Ok(None);
    }
    Ok(Some(at(PLAYER_RECORDS, local * PLAYER_RECORD_SIZE)?))
}

/// An object's body by the handle's index alone, as the guest reads it.
fn body_of(m: &dyn GuestMemory, objects: Pool, handle: u32) -> Result<u32> {
    let slot = at(objects.data, (handle & 0xffff) * objects.stride)?;
    ptr(m, at(slot, 8)?)
}

/// `0x000b8ca0`: the object whose model holds the markers. A child whose
/// definition inherits (definition `+2` bit 4) hands the lookup to its
/// parent (body `+0x14`); an attached object (body `+4` bit 0, kind byte
/// `+0xaa` of 2 to 4, `0x0010cf50`) to the object at `+0x154`.
fn marker_owner(m: &dyn GuestMemory, tags: u32, objects: Pool, mut handle: u32) -> Result<u32> {
    for _ in 0..CHAIN {
        let body = body_of(m, objects, handle)?;
        let parent = m.u32(at(body, 0x14)?)?;
        if parent != NONE {
            let definition = tag(m, tags, m.u32(body)?)?;
            if m.u8(at(definition, 2)?)? >> 4 & 1 != 0 {
                handle = parent;
                continue;
            }
        }
        if m.u8(at(body, 4)?)? & 1 != 0 {
            let kind = m.u8(at(body, 0xaa)?)? & 31;
            if (1u32 << kind) as u8 & 0x1c != 0 && attached(m, objects, handle)? {
                return Ok(m.u32(at(body, 0x154)?)?);
            }
        }
        return Ok(handle);
    }
    Err(Refusal::Layout)
}

/// `0x0010cf50`: body `+0x12c` bit 0 set and bit 1 clear.
fn attached(m: &dyn GuestMemory, objects: Pool, handle: u32) -> Result<bool> {
    let flags = m.u8(at(body_of(m, objects, handle)?, 0x12c)?)?;
    Ok(flags & 1 != 0 && flags >> 1 & 1 == 0)
}

/// `0x000b8d30` with the mirror flag clear, the name [`MARKER_NAME`] and
/// room for one record: the unit's first such marker, or `None` where
/// retail's count is 0 (no owner, no render model, no group, no instance
/// the node filter passes).
fn marker(m: &dyn GuestMemory, tags: u32, objects: Pool, handle: u32) -> Result<Option<Marker>> {
    let owner = marker_owner(m, tags, objects, handle)?;
    if owner == NONE {
        return Ok(None);
    }
    let body = body_of(m, objects, owner)?;
    let definition = tag(m, tags, m.u32(body)?)?;
    let model = m.u32(at(definition, 0x38)?)?;
    if model == NONE {
        return Ok(None);
    }
    let nodes_at = at(body, m.u16(at(body, 0x11a)?)? as i16 as i32 as u32)?;
    let matrices_at = at(body, m.u16(at(body, 0x116)?)? as i16 as i32 as u32)?;
    let mirror = m.u32(at(body, 4)?)? >> 10 & 1 != 0;
    let hlmt = tag(m, tags, model)?;

    // `0x001d8f00`: the render model's group table.
    let render = m.u32(at(hlmt, 4)?)?;
    if render == NONE {
        return Ok(None);
    }
    let data = m.u32(at(at(tags, (render & 0xffff) * 16)?, 8)?)?;
    if data == NONE {
        return Ok(None);
    }
    let groups = m.i32(at(data, 0x58)?)?;
    if groups <= 0 {
        return Ok(None);
    }
    let array = m.u32(at(data, 0x5c)?)?;
    let scan = groups.min(GROUPS_MAX) as u32;
    let mut names = Vec::with_capacity(scan as usize);
    for i in 0..scan {
        names.push(m.u32(at(array, i * 12)?)?);
    }
    let Some(index) = markers::find_group(&names, MARKER_NAME) else {
        if groups > GROUPS_MAX {
            return refuse(PaletteRefusal::UnitNodeAdjustments);
        }
        return Ok(None);
    };
    let group = at(array, index as u32 * 12)?;
    let count = m.i32(at(group, 4)?)?;
    if count > INSTANCES_MAX {
        return refuse(PaletteRefusal::UnitNodeAdjustments);
    }
    if count <= 0 {
        return Ok(None);
    }
    let instances = m.bytes(m.u32(at(group, 8)?)?, count as usize * markers::INSTANCE_BYTES)?;
    // The name filter reads a signed byte off the node array.
    let window: [u8; 256] = m
        .bytes(nodes_at.wrapping_sub(128), 256)?
        .try_into()
        .map_err(|_| Refusal::Layout)?;
    let selected = markers::select(&instances, Some(&window), 1);
    let Some(first) = selected.first() else {
        return Ok(None);
    };
    let bytes = m.bytes(matrices_at, NODE_MATRIX_SIZE * (usize::from(first.node) + 1))?;
    let matrices: Vec<NodeMatrix> = bytes
        .chunks_exact(NODE_MATRIX_SIZE)
        .map(|b| NodeMatrix::from_bytes(b.try_into().unwrap()))
        .collect();
    let k = Constants {
        one: m.u32(ONE)?,
        small: m.u32(BASIS_CUTOFF)?,
        two: m.u32(BASIS_DIVIDEND)?,
    };
    let (records, _) = markers::model_markers_guest(MXCSR, &k, &instances, &selected, &matrices, mirror)
        .map_err(|_| Refusal::Palette(PaletteRefusal::UnitNodeAdjustments))?;
    Ok(records.into_iter().next())
}

struct Limits {
    one: u32,
    yaw: u32,
    pitch: u32,
}

/// `0x00141ce0`'s sine and cosine of an angle held as binary32: the guest
/// stores each x87 result as a binary32.
fn sincos(angle: u32) -> (u32, u32) {
    let angle = f64::from(f32::from_bits(angle));
    ((angle.sin() as f32).to_bits(), (angle.cos() as f32).to_bits())
}

/// `0x00141ce0 (out, yaw, pitch, roll)`: the matrix of three angles, the
/// scale 1 and a zero position.
fn angles(fp: &mut Fp, one: u32, yaw: u32, pitch: u32, roll: u32) -> NodeMatrix {
    let (sr, cr) = sincos(roll);
    let (sp, cp) = sincos(pitch);
    let (sy, cy) = sincos(yaw);
    let sp_sr = fp.mul(sp, sr);
    let sp_cr = fp.mul(sp, cr);
    let skew = fp.mul(sp_sr, cy);
    let fx = fp.mul(cy, cp);
    let sy_cr = fp.mul(sy, cr);
    let fy = fp.sub(sy_cr, skew);
    let a = fp.mul(sp_cr, cy);
    let b = fp.mul(sy, sr);
    let fz = fp.add(a, b);
    // `fchs` of the x87 product, which the guest rounds once to binary32.
    let lx = fp.mul(sy, cp) ^ 0x8000_0000;
    let a = fp.mul(sp_sr, sy);
    let b = fp.mul(cy, cr);
    let ly = fp.add(a, b);
    let a = fp.mul(cy, sr);
    let b = fp.mul(sp_cr, sy);
    let lz = fp.sub(a, b);
    let ux = fp.sub(0, sp);
    let cp_sr = fp.mul(cp, sr);
    let uy = fp.sub(0, cp_sr);
    let uz = fp.mul(cp, cr);
    NodeMatrix {
        scale: one,
        forward: Vec3([fx, fy, fz]),
        left: Vec3([lx, ly, lz]),
        up: Vec3([ux, uy, uz]),
        position: Vec3([0; 3]),
    }
}

/// A yaw or pitch held to `[-limit, limit]` (`comiss` pairs, so an
/// unordered value passes).
fn clamp(fp: &mut Fp, value: u32, limit: u32) -> u32 {
    let low = fp.sub(0, limit);
    if fp.comiss(low, value) == Some(Ordering::Greater) {
        low
    } else if fp.comiss(value, limit) == Some(Ordering::Greater) {
        limit
    } else {
        value
    }
}

/// `0x00112e20 (marker world: ecx, target: ebx, node: edi)`: the node's
/// matrix turned towards `target`.
fn adjust(
    fp: &mut Fp,
    limits: &Limits,
    world: &NodeMatrix,
    target: [u32; 3],
    node: &NodeMatrix,
) -> NodeMatrix {
    // `0x001420f0`: the marker's forward and up axes, the left axis their
    // cross product, at the node's position.
    let (f, u) = (world.forward.0, world.up.0);
    let a = fp.mul(f[2], u[1]);
    let b = fp.mul(u[2], f[1]);
    let left_x = fp.sub(a, b);
    let a = fp.mul(u[2], f[0]);
    let b = fp.mul(f[2], u[0]);
    let left_y = fp.sub(a, b);
    let a = fp.mul(f[1], u[0]);
    let b = fp.mul(f[0], u[1]);
    let left_z = fp.sub(a, b);
    let frame = NodeMatrix {
        scale: limits.one,
        forward: world.forward,
        left: Vec3([left_x, left_y, left_z]),
        up: world.up,
        position: node.position,
    };
    // The frame's scale is the constant the guest compares it to
    // (`ucomiss` with 0 and with 1.0), so the divide it guards is dead.

    // The direction to the target in the frame: dot products summed z, y,
    // then x.
    let p = frame.position.0;
    let dx = fp.sub(target[0], p[0]);
    let dy = fp.sub(target[1], p[1]);
    let dz = fp.sub(target[2], p[2]);
    let mut dot = |axis: Vec3| {
        let a = fp.mul(axis.0[2], dz);
        let b = fp.mul(axis.0[1], dy);
        let sum = fp.add(a, b);
        let c = fp.mul(axis.0[0], dx);
        fp.add(sum, c)
    };
    let (ahead, left, up) = (dot(frame.forward), dot(frame.left), dot(frame.up));

    let c2 = fp.mul(up, up);
    let b2 = fp.mul(left, left);
    let sum = fp.add(c2, b2);
    let a2 = fp.mul(ahead, ahead);
    let length2 = fp.add(sum, a2);
    // `rsqrtss`, the estimate and no refinement.
    let (a, b, c) = if fp.ucomiss(length2, 0) == Some(Ordering::Equal) {
        (ahead, left, up)
    } else {
        let r = det::rsqrt(length2);
        (fp.mul(r, ahead), fp.mul(left, r), fp.mul(up, r))
    };

    let (a64, b64, c64) = (
        f64::from(f32::from_bits(a)),
        f64::from(f32::from_bits(b)),
        f64::from(f32::from_bits(c)),
    );
    let yaw = (b64.atan2(a64) as f32).to_bits();
    let pitch = (c64.atan2((b64 * b64 + a64 * a64).sqrt()) as f32).to_bits();
    let yaw = clamp(fp, yaw, limits.yaw);
    let pitch = clamp(fp, pitch, limits.pitch);

    let turn = angles(fp, limits.one, yaw, pitch, 0);
    let (mut out, _) = compose(fp, &frame, &turn);
    out.scale = node.scale;
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;

    const BASE: u32 = 0x1000;
    const TAGS: u32 = 0x2000;
    const POOL: u32 = 0x3000;
    const CHILD_BODY: u32 = 0x4000;
    const DEFINITION: u32 = 0x5000;
    const HLMT: u32 = 0x5800;
    const MODEL: u32 = 0x6000;
    const GROUPS: u32 = 0x6400;
    const INSTANCES: u32 = 0x6800;
    const HOLDER_BODY: u32 = 0x7000;
    const SPEAKER_BODY: u32 = CHILD_BODY;

    fn put(m: &mut FlatMemory, addr: u32, bytes: &[u8]) {
        m.write(addr, bytes).unwrap();
    }

    fn constants(m: &mut FlatMemory) {
        for (addr, value) in [
            (ONE, 1.0f32),
            (YAW_LIMIT, 1.0),
            (PITCH_LIMIT, 0.5),
            (BASIS_CUTOFF, 1e-4),
            (BASIS_DIVIDEND, 2.0),
        ] {
            m.write(addr, &value.to_le_bytes()).unwrap();
        }
    }

    fn matrix(position: [f32; 3]) -> NodeMatrix {
        NodeMatrix {
            scale: 1.0f32.to_bits(),
            forward: Vec3::from_f32([1.0, 0.0, 0.0]),
            left: Vec3::from_f32([0.0, 1.0, 0.0]),
            up: Vec3::from_f32([0.0, 0.0, 1.0]),
            position: Vec3::from_f32(position),
        }
    }

    fn identity_world() -> NodeMatrix {
        matrix([0.0; 3])
    }

    fn floats(matrix: &NodeMatrix) -> [f32; 13] {
        let b = matrix.to_bytes();
        std::array::from_fn(|i| f32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap()))
    }

    fn limits() -> Limits {
        Limits {
            one: 1.0f32.to_bits(),
            yaw: 1.0f32.to_bits(),
            pitch: 0.5f32.to_bits(),
        }
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 2e-3
    }

    #[test]
    fn a_target_ahead_keeps_the_frame_and_the_node_keeps_its_scale() {
        let mut fp = Fp::guest(MXCSR);
        let mut node = matrix([2.0, 3.0, 4.0]);
        node.scale = 2.0f32.to_bits();
        let target = [12.0f32, 3.0, 4.0].map(f32::to_bits);
        let out = adjust(&mut fp, &limits(), &identity_world(), target, &node);
        let v = floats(&out);
        assert_eq!(v[0], 2.0);
        for (got, want) in v[1..].iter().zip([
            1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 4.0,
        ]) {
            assert!(close(*got, want), "{v:?}");
        }
        assert!(fp.exact());
    }

    #[test]
    fn a_target_to_the_side_turns_the_forward_axis_by_the_yaw() {
        let mut fp = Fp::guest(MXCSR);
        let node = matrix([0.0; 3]);
        // 0.5 rad of yaw: the direction (cos .5, sin .5, 0), inside the limit.
        let target = [0.5f32.cos() * 10.0, 0.5f32.sin() * 10.0, 0.0].map(f32::to_bits);
        let v = floats(&adjust(&mut fp, &limits(), &identity_world(), target, &node));
        assert!(close(v[1], 0.5f32.cos()) && close(v[2], 0.5f32.sin()) && close(v[3], 0.0), "{v:?}");
        // The left axis is the forward axis turned a quarter more.
        assert!(close(v[4], -0.5f32.sin()) && close(v[5], 0.5f32.cos()), "{v:?}");
    }

    #[test]
    fn the_yaw_and_the_pitch_stop_at_their_limits() {
        let mut fp = Fp::guest(MXCSR);
        let node = matrix([0.0; 3]);
        // Straight left: a yaw of pi/2, held to 1.0.
        let left = [0.0f32, 10.0, 0.0].map(f32::to_bits);
        let v = floats(&adjust(&mut fp, &limits(), &identity_world(), left, &node));
        assert!(close(v[1], 1.0f32.cos()) && close(v[2], 1.0f32.sin()), "{v:?}");
        // Straight up: a pitch of pi/2, held to 0.5; `forward.z = sin p cos y`.
        let up = [0.0f32, 0.0, 10.0].map(f32::to_bits);
        let v = floats(&adjust(&mut fp, &limits(), &identity_world(), up, &node));
        assert!(close(v[1], 0.5f32.cos()) && close(v[3], 0.5f32.sin()), "{v:?}");
        // The left clamp is symmetric.
        let right = [0.0f32, -10.0, 0.0].map(f32::to_bits);
        let v = floats(&adjust(&mut fp, &limits(), &identity_world(), right, &node));
        assert!(close(v[2], -1.0f32.sin()), "{v:?}");
    }

    #[test]
    fn the_frame_is_the_markers_axes_at_the_nodes_position() {
        let mut fp = Fp::guest(MXCSR);
        // A marker turned a quarter: forward +y, up +z.
        let mut world = identity_world();
        world.forward = Vec3::from_f32([0.0, 1.0, 0.0]);
        let node = matrix([5.0, 0.0, 0.0]);
        // Straight along the marker's forward axis from the node.
        let target = [5.0f32, 10.0, 0.0].map(f32::to_bits);
        let v = floats(&adjust(&mut fp, &limits(), &world, target, &node));
        assert!(close(v[1], 0.0) && close(v[2], 1.0) && close(v[3], 0.0), "{v:?}");
        assert_eq!([v[10], v[11], v[12]], [5.0, 0.0, 0.0]);
    }

    /// One unit (the speaker) with a marker on its holder's model.
    struct Fixture {
        mem: FlatMemory,
        pool: Pool,
    }

    const HANDLE: u32 = 0x7100_0001;
    const HOLDER: u32 = 0x7100_0000;

    fn fixture() -> Fixture {
        let mut m = FlatMemory::new(BASE, 0x004f_0000);
        constants(&mut m);
        // Objects 0 (the holder) and 1 (the unit): 12-byte slots, body at +8.
        put(&mut m, POOL, &0x7100u16.to_le_bytes());
        put(&mut m, POOL + 8, &HOLDER_BODY.to_le_bytes());
        put(&mut m, POOL + 12, &0x7100u16.to_le_bytes());
        put(&mut m, POOL + 12 + 8, &SPEAKER_BODY.to_le_bytes());
        // Definition and model tags.
        let definition = 0x4141_0001u32;
        let hlmt = 0x4141_0002u32;
        let render = 0x4141_0003u32;
        for (datum, addr) in [(definition, DEFINITION), (hlmt, HLMT), (render, MODEL)] {
            let entry = TAGS + (datum & 0xffff) * 16;
            put(&mut m, entry + 4, &datum.to_le_bytes());
            put(&mut m, entry + 8, &addr.to_le_bytes());
        }
        put(&mut m, DEFINITION + 0x38, &hlmt.to_le_bytes());
        put(&mut m, HLMT + 4, &render.to_le_bytes());
        // The render model: one group named by the marker, one instance on
        // node 1 with the identity rotation and a translation.
        put(&mut m, MODEL + 0x58, &1u32.to_le_bytes());
        put(&mut m, MODEL + 0x5c, &GROUPS.to_le_bytes());
        put(&mut m, GROUPS, &MARKER_NAME.to_le_bytes());
        put(&mut m, GROUPS + 4, &1u32.to_le_bytes());
        put(&mut m, GROUPS + 8, &INSTANCES.to_le_bytes());
        let mut instance = [0u8; markers::INSTANCE_BYTES];
        instance[0] = 1; // node
        instance[1] = 7; // name byte the node array must hold
        instance[2] = 1; // output node
        instance[4..8].copy_from_slice(&0.5f32.to_le_bytes());
        instance[0x1c..0x20].copy_from_slice(&1.0f32.to_le_bytes()); // q3
        put(&mut m, INSTANCES, &instance);
        // Both bodies use the one definition; no parent.
        for body in [HOLDER_BODY, SPEAKER_BODY] {
            put(&mut m, body, &definition.to_le_bytes());
            put(&mut m, body + 0x14, &NONE.to_le_bytes());
            // Node names at +0x200 (offset 0x11a), matrices at +0x300 (0x116).
            put(&mut m, body + 0x11a, &0x200u16.to_le_bytes());
            put(&mut m, body + 0x116, &0x300u16.to_le_bytes());
            put(&mut m, body + 0x200 + 1, &[7]);
        }
        Fixture {
            mem: m,
            pool: Pool { data: POOL, end: 2, stride: 12 },
        }
    }

    fn write_pose(m: &mut FlatMemory, body: u32, nodes: &[NodeMatrix]) {
        for (i, node) in nodes.iter().enumerate() {
            put(m, body + 0x300 + 0x34 * i as u32, &node.to_bytes());
        }
    }

    #[test]
    fn the_marker_is_the_first_instance_the_node_filter_passes() {
        let mut f = fixture();
        write_pose(&mut f.mem, SPEAKER_BODY, &[matrix([0.0; 3]), matrix([1.0, 2.0, 3.0])]);
        let marker = marker(&f.mem, TAGS, f.pool, HANDLE).unwrap().unwrap();
        assert_eq!(marker.node, 1);
        // The node's matrix composed with the instance: position (1.5, 2, 3).
        let v = floats(&marker.world);
        assert_eq!([v[10], v[11], v[12]], [1.5, 2.0, 3.0]);
        // A node array that does not carry the instance's name byte skips it.
        put(&mut f.mem, SPEAKER_BODY + 0x200 + 1, &[8]);
        assert!(marker_none(&f, HANDLE));
        // No group of the name: nothing.
        put(&mut f.mem, SPEAKER_BODY + 0x200 + 1, &[7]);
        put(&mut f.mem, GROUPS, &(MARKER_NAME + 1).to_le_bytes());
        assert!(marker_none(&f, HANDLE));
    }

    fn marker_none(f: &Fixture, handle: u32) -> bool {
        marker(&f.mem, TAGS, f.pool, handle).unwrap().is_none()
    }

    #[test]
    fn an_inheriting_child_looks_up_its_parents_markers() {
        let mut f = fixture();
        // The unit is a child of the holder; its definition inherits.
        put(&mut f.mem, DEFINITION + 2, &[0x10]);
        put(&mut f.mem, SPEAKER_BODY + 0x14, &HOLDER.to_le_bytes());
        write_pose(&mut f.mem, HOLDER_BODY, &[matrix([0.0; 3]), matrix([9.0, 0.0, 0.0])]);
        // The holder's definition inherits too, with no parent: the chain stops.
        let marker = marker(&f.mem, TAGS, f.pool, HANDLE).unwrap().unwrap();
        let v = floats(&marker.world);
        assert_eq!([v[10], v[11], v[12]], [9.5, 0.0, 0.0]);
    }

    #[test]
    fn the_target_is_the_scripted_point_or_the_first_local_player() {
        let mut f = fixture();
        let body = SPEAKER_BODY;
        put(&mut f.mem, body + 0x148, &0x8000u32.to_le_bytes());
        assert_eq!(target(&f.mem, body).unwrap(), Some(body + 0x1a4));
        // Without the script bit, bit 0 of +0x137 asks for a player.
        put(&mut f.mem, body + 0x148, &0u32.to_le_bytes());
        assert_eq!(target(&f.mem, body).unwrap(), None);
        put(&mut f.mem, body + 0x137, &[1]);
        let slots = 0x2400u32;
        put(&mut f.mem, LOCAL_PLAYERS, &slots.to_le_bytes());
        for i in 0..4u32 {
            put(&mut f.mem, slots + 0xc + 4 * i, &NONE.to_le_bytes());
        }
        put(&mut f.mem, PLAYER_READY, &0u16.to_le_bytes());
        // No local player: nothing.
        assert_eq!(target(&f.mem, body).unwrap(), None);
        put(&mut f.mem, slots + 0xc + 8, &3u32.to_le_bytes());
        assert_eq!(
            target(&f.mem, body).unwrap(),
            Some(PLAYER_RECORDS + 2 * PLAYER_RECORD_SIZE)
        );
        // Before the player table is up, nothing.
        put(&mut f.mem, PLAYER_READY, &u16::MAX.to_le_bytes());
        assert_eq!(target(&f.mem, body).unwrap(), None);
    }

    /// The whole call on a body: node tests, marker, target, the drawn copy.
    #[test]
    fn apply_turns_the_masked_nodes_in_a_copy_and_leaves_the_sim_pose() {
        let mut f = fixture();
        let mask = HLMT + 0xa4;
        put(&mut f.mem, mask, &0b110u32.to_le_bytes());
        let body = SPEAKER_BODY;
        // Nodes 1 and 2 are named and set in the mask; node 0 is neither.
        put(&mut f.mem, body + 0x1f6, &[1, 2]);
        put(&mut f.mem, body + 0x110, &((3 * 32) as u16).to_le_bytes());
        // The scripted target: left of node 1.
        put(&mut f.mem, body + 0x148, &0x8000u32.to_le_bytes());
        put(&mut f.mem, body + 0x1a4, &0.0f32.to_le_bytes());
        put(&mut f.mem, body + 0x1a8, &10.0f32.to_le_bytes());
        put(&mut f.mem, body + 0x1ac, &0.0f32.to_le_bytes());
        write_pose(
            &mut f.mem,
            body,
            &[matrix([0.0; 3]), matrix([0.0; 3]), matrix([4.0, 0.0, 0.0])],
        );
        let pose = body + 0x300;
        let mut staged = Staged::new(&f.mem);
        let drawn = apply(&mut staged, TAGS, f.pool, HANDLE, body, HLMT, 3, pose).unwrap();
        assert_eq!(drawn, overlay::MATRICES);
        // Node 1 turned (yaw held to 1.0); node 2 too, keeping its position;
        // node 0 is copied as it was.
        let read = |m: &Staged<'_>, i: u32| {
            let b = m.bytes(overlay::MATRICES + 0x34 * i, 0x34).unwrap();
            floats(&NodeMatrix::from_bytes(&b.try_into().unwrap()))
        };
        let v = read(&staged, 1);
        assert!(close(v[1], 1.0f32.cos()) && close(v[2], 1.0f32.sin()), "{v:?}");
        assert_eq!(read(&staged, 0), floats(&matrix([0.0; 3])));
        assert_eq!(&read(&staged, 2)[10..], &[4.0, 0.0, 0.0]);
        // The sim's pose is untouched.
        let out = staged.finish();
        for write in &out.writes {
            let end = write.addr + write.bytes.slice().len() as u32;
            assert!(end <= pose || write.addr >= pose + 3 * 0x34, "wrote the sim pose");
        }
    }

    #[test]
    fn no_node_to_adjust_costs_nothing() {
        let mut f = fixture();
        let body = SPEAKER_BODY;
        // Node bytes name nodes beyond the body's count of 0, and a negative one.
        put(&mut f.mem, body + 0x1f6, &[0, 0xff]);
        let mut staged = Staged::new(&f.mem);
        let pose = body + 0x300;
        assert_eq!(apply(&mut staged, TAGS, f.pool, HANDLE, body, HLMT, 1, pose).unwrap(), pose);
        assert!(staged.finish().writes.is_empty());
    }
}
