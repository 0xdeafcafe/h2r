//! Ground movement hints: the vault, mount and hoist markers on an object's model, which hint flags ask for
//! them, the height bands the AI globals allow for each, and the pickers that choose the marker an actor moves
//! to (docs/engine/sim-ai/ai-boundary.md, "Lanes for B", row 12).
//!
//! | Guest | Here | What it does |
//! |---|---|---|
//! | `26f2d0`, `26f360` | [`hoist_range_valid`], [`vault_range_valid`] | whether a rise lies in a flagged height's band |
//! | `26f8f0` | [`HintMarker::faces_up`] | whether a marker's surface faces up |
//! | `26f930`, `26fbf0`, `26fe20` | [`gather`] | an object's markers of one family, for the heights the flags name |
//! | `26f990`, `26fc80`, `26fe90` | [`find_vault_marker`], [`find_mount_marker`], [`find_hoist_marker`] | the marker an actor moves to, and where on it |
//! | `270130` | [`HintMarker::closest_point`] | the point of a marker's edge nearest a point, kept a step from the ends |
//!
//! ```text
//!   hint flags (u16)   bit  0 1 . . . 5 6 7 . . . 10 11 12
//!                           vault     mount        hoist
//!                           S C       S C T        S  C  T     (S step, C crouch, T stand)
//!   gathered heights        vault S C, mount S C T, hoist C T
//!   bands (globals row)     hoist +0xb0, vault +0xe0, eight bytes a height: [least, most]
//! ```
//!
//! A marker is the 0x70-byte record `b8d30` writes ([`Marker`]). The globals row is `[[0x4e034c] + 0xcc]`,
//! there when the globals are loaded and their row count (`+0xc8`) is above zero. The up vector `[[0x4687b0]]`
//! is [`fp::UP`].

// A comparison written `!ja(a, b)` is retail's `comiss; jbe`: a NaN takes the branch.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use std::cmp::Ordering;

use sim_core::det;

use super::gm::{actor_at, r16, r32, rf, rv3};
use crate::actor_helpers::character_definition_movement_properties_get;
use crate::cx::AiCx;
use crate::fp::{self, St, X87};
use crate::x::obj::{self as xo, Marker};

/// `[0x4e034c]`: the AI globals.
const GLOBALS: u32 = 0x004e_034c;
/// How many markers one gathering holds (`mov eax, 0x20`).
pub const MARKER_ROOM: u32 = 0x20;
/// `[0x45ddac]`: `0.95`, how far a marker's surface must face up.
const UP_DOT: f32 = f32::from_bits(0x3f73_3333);
/// `[0x45dbdc]`: `1e-4`.
const SMALL: f32 = f32::from_bits(0x38d1_b717);
/// `[0x45dbd4]`: `3.0`, the vault score's numerator.
const THREE: f32 = 3.0;
/// The actor record's position (`+0x238`).
const ACTOR_POSITION: u32 = 0x238;
/// The actor record's character tag (`+0x54`).
const ACTOR_CHARACTER: u32 = 0x54;
/// The movement block's hint flags (`+0x1c`).
const MOVEMENT_HINTS: u32 = 0x1c;

/// `comiss a, b; ja`.
fn ja(a: f32, b: f32) -> bool {
    det::comiss(a.to_bits(), b.to_bits()) == Some(Ordering::Greater)
}

/// A kind of ground movement hint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HintFamily {
    /// The vault markers (`26f930`).
    Vault,
    /// The mount markers (`26fbf0`).
    Mount,
    /// The hoist markers (`26fe20`).
    Hoist,
}

/// The height a hint is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HintHeight {
    Step,
    Crouch,
    Stand,
}

impl HintHeight {
    /// The height's place in a family's bits and bands.
    pub const fn index(self) -> u32 {
        match self {
            Self::Step => 0,
            Self::Crouch => 1,
            Self::Stand => 2,
        }
    }
}

/// One marker group of a family: the height it is for and the string id of the model's marker group `b8d30` is
/// asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HintGroup {
    pub height: HintHeight,
    pub name: u32,
}

const fn group(height: HintHeight, name: u32) -> HintGroup {
    HintGroup { height, name }
}

/// The vault groups: step, crouch.
const VAULT_GROUPS: &[HintGroup] = &[group(HintHeight::Step, 0x0f00_0526), group(HintHeight::Crouch, 0x1100_0527)];
/// The mount groups: step, crouch, stand.
const MOUNT_GROUPS: &[HintGroup] = &[
    group(HintHeight::Step, 0x0f00_052a),
    group(HintHeight::Crouch, 0x1100_052b),
    group(HintHeight::Stand, 0x1000_052c),
];
/// The hoist groups: crouch, stand.
const HOIST_GROUPS: &[HintGroup] = &[group(HintHeight::Crouch, 0x1100_052f), group(HintHeight::Stand, 0x1000_0530)];

impl HintFamily {
    /// The groups retail gathers for the family, in the order it asks for them.
    pub const fn groups(self) -> &'static [HintGroup] {
        match self {
            Self::Vault => VAULT_GROUPS,
            Self::Mount => MOUNT_GROUPS,
            Self::Hoist => HOIST_GROUPS,
        }
    }

    /// The family's first bit in [`HintFlags`]; a height's bit follows it by the height's index.
    const fn first_bit(self) -> u32 {
        match self {
            Self::Vault => 0,
            Self::Mount => 5,
            Self::Hoist => 10,
        }
    }
}

/// The hint flags of a character's movement block (`+0x1c`) or of an object's definition (`+4`): which family and
/// height of marker the actor may use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HintFlags(pub u32);

impl HintFlags {
    /// The flag of one family's height.
    pub const fn bit(family: HintFamily, height: HintHeight) -> u32 {
        1 << (family.first_bit() + height.index())
    }

    /// Whether the flags allow the family's height.
    pub const fn allows(self, family: HintFamily, height: HintHeight) -> bool {
        self.0 & Self::bit(family, height) != 0
    }
}

/// The AI globals' row of numbers, when the globals are loaded and hold one.
pub(crate) fn globals_row(cx: &mut AiCx<'_>) -> Option<u32> {
    let globals = r32(cx, GLOBALS);
    if globals == 0 || (r32(cx, globals + 0xc8) as i32) <= 0 {
        return None;
    }
    Some(r32(cx, globals + 0xcc))
}

/// A height is sampled only when its hint is enabled. Some sources compute
/// the rise from two points and can fail on either point or band endpoint.
pub trait HeightBands {
    type Error;

    fn row_count(&mut self, height: HintHeight, enabled: u32) -> Result<i32, Self::Error>;
    fn sample(&mut self, height: HintHeight) -> Result<RiseSample, Self::Error>;

    fn compare_minimum(&mut self, sample: RiseSample) -> Result<Option<Ordering>, Self::Error> {
        Ok(det::comiss(sample.rise.to_bits(), sample.minimum.to_bits()))
    }

    fn compare_maximum(&mut self, sample: RiseSample) -> Result<Option<Ordering>, Self::Error> {
        Ok(det::comiss(sample.maximum.to_bits(), sample.rise.to_bits()))
    }
}

#[derive(Clone, Copy)]
pub struct RiseSample {
    pub minimum: f32,
    pub maximum: f32,
    pub rise: f32,
}

/// First enabled height whose closed band contains the rise. Hoist starts
/// at crouch, whereas the first vault height is a step.
pub fn matching_height<T: HeightBands>(
    family: HintFamily,
    flags: HintFlags,
    table: Option<&mut T>,
) -> Result<Option<HintHeight>, T::Error> {
    let Some(table) = table else { return Ok(None) };
    let enabled = family.groups().iter().filter(|g| flags.allows(family, g.height))
        .fold(0, |mask, g| mask | (1 << g.height.index()));
    for group in family.groups() {
        let height = group.height;
        if enabled & (1 << height.index()) == 0 || table.row_count(height, enabled)? <= 0 {
            continue;
        }
        let sample = table.sample(height)?;
        let in_order = |order| matches!(order, Some(Ordering::Greater | Ordering::Equal));
        if in_order(table.compare_minimum(sample)?) && in_order(table.compare_maximum(sample)?) {
            return Ok(Some(height));
        }
    }
    Ok(None)
}

struct MovementBands<'a, 'b> {
    cx: &'a mut AiCx<'b>,
    globals: u32,
    base: u32,
    rise: f32,
}

impl HeightBands for MovementBands<'_, '_> {
    type Error = std::convert::Infallible;

    fn row_count(&mut self, _: HintHeight, _: u32) -> Result<i32, Self::Error> {
        Ok(r32(self.cx, self.globals.wrapping_add(0xc8)) as i32)
    }

    fn sample(&mut self, height: HintHeight) -> Result<RiseSample, Self::Error> {
        let row = r32(self.cx, self.globals.wrapping_add(0xcc));
        let at = row.wrapping_add(self.base + height.index() * 8);
        Ok(RiseSample { minimum: rf(self.cx, at), maximum: rf(self.cx, at.wrapping_add(4)), rise: self.rise })
    }
}

fn range_valid(cx: &mut AiCx<'_>, family: HintFamily, base: u32, flags: HintFlags, rise: f32) -> bool {
    let globals = r32(cx, GLOBALS);
    let mut table = MovementBands { cx, globals, base, rise };
    let Ok(height) = matching_height(family, flags, (globals != 0).then_some(&mut table));
    height.is_some()
}

/// `26f2d0` (`ai_hint_hoist_range_valid`): whether `rise` is in the band of a hoist height the flags allow.
pub fn hoist_range_valid(cx: &mut AiCx<'_>, flags: HintFlags, rise: f32) -> bool {
    range_valid(cx, HintFamily::Hoist, 0xb0, flags, rise)
}

/// `26f360` (`ai_hint_vault_range_valid`): whether `rise` is in the band of a vault height the flags allow.
pub fn vault_range_valid(cx: &mut AiCx<'_>, flags: HintFlags, rise: f32) -> bool {
    range_valid(cx, HintFamily::Vault, 0xe0, flags, rise)
}

/// Components of the projection of the surface normal onto the up vector.
/// Keep the summation order explicit, since a rounded partial sum can
/// change the decision at the threshold.
pub trait SurfaceProjection {
    type Error;

    fn product(&mut self, axis: usize) -> Result<f32, Self::Error>;
    fn sum(&mut self, axis: usize, total: f32, term: f32) -> Result<f32, Self::Error>;
    fn compare_threshold(&mut self, dot: f32) -> Result<Option<Ordering>, Self::Error>;
}

pub fn marker_faces_up<T: SurfaceProjection>(surface: &mut T) -> Result<bool, T::Error> {
    let mut dot = surface.product(2)?;
    for axis in [1, 0] {
        let term = surface.product(axis)?;
        dot = surface.sum(axis, dot, term)?;
    }
    Ok(surface.compare_threshold(dot)? == Some(Ordering::Greater))
}

impl SurfaceProjection for &HintMarker {
    type Error = std::convert::Infallible;

    fn product(&mut self, axis: usize) -> Result<f32, Self::Error> {
        Ok(fp::UP[axis] * self.normal()[axis])
    }

    fn sum(&mut self, _: usize, total: f32, term: f32) -> Result<f32, Self::Error> {
        Ok(total + term)
    }

    fn compare_threshold(&mut self, dot: f32) -> Result<Option<Ordering>, Self::Error> {
        Ok(det::comiss(dot.to_bits(), UP_DOT.to_bits()))
    }
}

/// One marker of a hint group: a surface normal, a facing, and an edge from its origin along its axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HintMarker(pub Marker);

impl HintMarker {
    fn float(&self, offset: usize) -> f32 {
        f32::from_bits(self.0[offset / 4])
    }

    fn vector(&self, offset: usize) -> [f32; 3] {
        [self.float(offset), self.float(offset + 4), self.float(offset + 8)]
    }

    /// The surface's normal (`+0x3c`).
    pub fn normal(&self) -> [f32; 3] {
        self.vector(0x3c)
    }

    /// The way the marker faces (`+0x48`).
    pub fn facing(&self) -> [f32; 3] {
        self.vector(0x48)
    }

    /// The edge's unit direction (`+0x54`).
    pub fn axis(&self) -> [f32; 3] {
        self.vector(0x54)
    }

    /// The edge's start (`+0x60`).
    pub fn origin(&self) -> [f32; 3] {
        self.vector(0x60)
    }

    /// The edge's length (`+0x6c`).
    pub fn length(&self) -> f32 {
        self.float(0x6c)
    }

    /// `26f8f0` (`ai_hint_marker_valid`): whether the surface faces up past `0.95`, summed `(z + y) + x`.
    pub fn faces_up(&self) -> bool {
        let mut marker = self;
        let Ok(valid) = marker_faces_up(&mut marker);
        valid
    }

    /// [`Self::faces_up`] as the pickers inline it, summed `(x + z) + y`.
    fn faces_up_inline(&self) -> bool {
        let up = fp::UP;
        let n = self.normal();
        ja((n[0] * up[0] + n[2] * up[2]) + n[1] * up[1], UP_DOT)
    }

    /// How far `point` lies along the edge from its start: `((a_z * d_z + a_y * d_y) + a_x * d_x)` with `d` the point
    /// less the origin.
    pub fn along(&self, point: [f32; 3]) -> f32 {
        let (o, a) = (self.origin(), self.axis());
        let dz = point[2] - o[2];
        let dy = point[1] - o[1];
        let dx = point[0] - o[0];
        (a[2] * dz + a[1] * dy) + a[0] * dx
    }

    /// `270130` (`ai_hint_find_closest_point`): the point of the edge nearest `point`, the distance along it kept
    /// `step` from either end when the edge is longer than two steps.
    pub fn closest_point(&self, point: [f32; 3], step: f32) -> [f32; 3] {
        let len = self.length();
        let origin = self.origin();
        if !ja(len, 0.0) {
            return origin;
        }
        let dir = self.axis();
        let dz = point[2] - origin[2];
        let dy = point[1] - origin[1];
        let dx = point[0] - origin[0];
        let along_x = dx * dir[0];
        let along_z = dir[2] * dz;
        let along_y = dir[1] * dy;
        let mut t = (along_z + along_y) + along_x;
        if ja(0.0, t) {
            t = 0.0;
        } else if ja(t, len) {
            t = len;
        }
        if ja(len, step * 2.0) {
            if ja(step, t) {
                t = step;
            } else {
                let far = len - step;
                if ja(t, far) {
                    t = far;
                }
            }
        } else if ja(0.0, t) {
            t = 0.0;
        } else if ja(t, len) {
            t = len;
        }
        [dir[0] * t + origin[0], dir[1] * t + origin[1], dir[2] * t + origin[2]]
    }

    /// The squared distance from `pos` to the whole edge, the hoist picker's measure: an edge no longer than `1e-4`
    /// squared is its start.
    fn edge_distance_squared(&self, pos: [f32; 3]) -> f32 {
        let len = self.length();
        let axis = self.axis();
        let origin = self.origin();
        let ex = axis[0] * len;
        let ey = axis[1] * len;
        let ez = axis[2] * len;
        let squared = (ez * ez + ey * ey) + ex * ex;
        if !ja(squared, SMALL) {
            let y = origin[1] - pos[1];
            let x = origin[0] - pos[0];
            let z = origin[2] - pos[2];
            return (z * z + y * y) + x * x;
        }
        let py = pos[1] - origin[1];
        let pz = pos[2] - origin[2];
        let px = pos[0] - origin[0];
        let t = ((pz * ez + py * ey) + px * ex) / squared;
        let t = if ja(0.0, t) {
            0.0
        } else if ja(t, 1.0) {
            1.0
        } else {
            t
        };
        let back = 0.0f32 - t;
        let qy = ey * back + py;
        let qz = ez * back + pz;
        let qx = back * ex + px;
        (qz * qz + qy * qy) + qx * qx
    }

    /// The squared distance from `pos` to the edge's start, the mount picker's measure.
    fn origin_distance_squared(&self, pos: [f32; 3]) -> f32 {
        let origin = self.origin();
        let y = pos[1] - origin[1];
        let x = pos[0] - origin[0];
        let z = pos[2] - origin[2];
        (z * z + y * y) + x * x
    }

    /// The vault picker's score on the x87: the distance from `pos` to `near` times `3 / (1 + 2 |f . d|)`, `d` the
    /// unit offset and `f` the facing, so a marker faced head on scores low.
    fn vault_score(&self, x: &X87, pos: [f32; 3], near: [f32; 3]) -> St {
        let ld = |v: f32| fp::ld(x, v);
        let ex = x.sub(ld(pos[0]), ld(near[0]));
        let ey = x.sub(ld(pos[1]), ld(near[1]));
        let ez = x.sub(ld(pos[2]), ld(near[2]));
        let mut dx = f32::from_bits(x.store32(ex));
        let mut dy = f32::from_bits(x.store32(ey));
        let mut dz = f32::from_bits(x.store32(ez));
        // `fst` stored `dz` and kept the wide value, which `fmul` squares against the stored one.
        let zz = x.mul(ez, ld(dz));
        let sum = x.add(zz, x.mul(ld(dy), ld(dy)));
        let sum = x.add(sum, x.mul(ld(dx), ld(dx)));
        let root = x.sqrt(sum);
        let mut len = f32::from_bits(x.store32(root));
        if fp::above(x, ld(SMALL), x.abs(root)) {
            len = 0.0;
        } else {
            let inverse = 1.0 / len;
            dx *= inverse;
            dy *= inverse;
            dz *= inverse;
        }
        let f = self.facing();
        let along = x.add(x.add(x.mul(ld(dz), ld(f[2])), x.mul(ld(dy), ld(f[1]))), x.mul(ld(dx), ld(f[0])));
        let doubled = x.add(x.abs(along), x.abs(along));
        let weight = x.div(ld(THREE), x.add(doubled, ld(1.0)));
        x.mul(weight, ld(len))
    }
}

/// Where hint markers come from: `b8d30`, an object's markers of a group, at most `capacity`.
#[allow(async_fn_in_trait)]
pub trait MarkerSource {
    async fn markers(&mut self, object: u32, name: u32, capacity: u32) -> Vec<Marker>;
}

impl MarkerSource for AiCx<'_> {
    async fn markers(&mut self, object: u32, name: u32, capacity: u32) -> Vec<Marker> {
        xo::fb8d30_list(self, object, name, capacity).await
    }
}

/// `26f930` (`ai_hint_get_vault_markers`), `26fbf0` (`ai_hint_get_mount_markers`), `26fe20`
/// (`ai_hint_get_hoist_markers`): the object's markers of the family, group by group for each height the flags
/// allow, each asked for the room left. A group after the first is not asked for once the room is used.
pub async fn gather<S: MarkerSource>(s: &mut S, object: u32, family: HintFamily, flags: HintFlags, room: u32) -> Vec<HintMarker> {
    let mut out: Vec<HintMarker> = Vec::new();
    for (k, group) in family.groups().iter().enumerate() {
        if k > 0 && out.len() as u32 >= room {
            break;
        }
        if !flags.allows(family, group.height) {
            continue;
        }
        let left = room - out.len() as u32;
        out.extend(s.markers(object, group.name, left).await.into_iter().map(HintMarker));
    }
    out
}

/// The marker a picker chose and the point of its edge the actor moves to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HintPick {
    pub marker: HintMarker,
    pub point: [f32; 3],
}

/// A picker's candidates: the actor's record and the unit's markers of the family its character's hint flags allow,
/// or none when the character has no movement block (no markers are asked for then).
async fn candidates(cx: &mut AiCx<'_>, handle: u32, unit: u32, family: HintFamily) -> Option<(u32, Vec<HintMarker>)> {
    let actor = actor_at(cx, handle);
    let character = r32(cx, actor + ACTOR_CHARACTER);
    let block = character_definition_movement_properties_get(cx, character);
    if block == 0 {
        return None;
    }
    let flags = HintFlags(u32::from(r16(cx, block + MOVEMENT_HINTS)));
    let markers = gather(cx, unit, family, flags, MARKER_ROOM).await;
    Some((actor, markers))
}

/// The upward-facing marker of least `measure`, held against the largest finite float as retail starts its best; the
/// first of equals.
fn nearest(markers: &[HintMarker], mut measure: impl FnMut(&HintMarker) -> f32) -> Option<HintMarker> {
    let mut best = f32::MAX;
    let mut chosen = None;
    for m in markers.iter().filter(|m| m.faces_up_inline()) {
        let d = measure(m);
        if ja(best, d) {
            best = d;
            chosen = Some(*m);
        }
    }
    chosen
}

/// `26f990` (`ai_hint_find_vault_marker`): of the unit's vault markers the actor's flags allow, the one facing up
/// whose nearest edge point is least far from the actor, weighed by how squarely the marker faces it (its x87
/// score).
pub async fn find_vault_marker(cx: &mut AiCx<'_>, actor: u32, unit: u32, step: f32) -> Option<HintPick> {
    let (actor, markers) = candidates(cx, actor, unit, HintFamily::Vault).await?;
    let pos = rv3(cx, actor + ACTOR_POSITION);
    let mut best = f32::MAX;
    let mut chosen = None;
    for m in markers.iter().filter(|m| m.faces_up_inline()) {
        let x = fp::x87();
        let near = m.closest_point(pos, step);
        let score = m.vault_score(&x, pos, near);
        if fp::above(&x, fp::ld(&x, best), score) {
            best = f32::from_bits(x.store32(score));
            chosen = Some(HintPick { marker: *m, point: near });
        }
    }
    chosen
}

/// `26fc80` (`ai_hint_find_mount_marker`): of the unit's mount markers the actor's flags allow, the one facing up whose
/// edge start is nearest the actor, and the point of its edge nearest the actor.
pub async fn find_mount_marker(cx: &mut AiCx<'_>, actor: u32, unit: u32, step: f32) -> Option<HintPick> {
    let (actor, markers) = candidates(cx, actor, unit, HintFamily::Mount).await?;
    let pos = rv3(cx, actor + ACTOR_POSITION);
    let marker = nearest(&markers, |m| m.origin_distance_squared(pos))?;
    Some(HintPick { marker, point: marker.closest_point(pos, step) })
}

/// `26fe90` (`ai_hint_find_hoist_marker`): of the unit's hoist markers the actor's flags allow, the one facing up whose
/// whole edge is nearest the actor, and the point of its edge nearest the actor.
pub async fn find_hoist_marker(cx: &mut AiCx<'_>, actor: u32, unit: u32, step: f32) -> Option<HintPick> {
    let (actor, markers) = candidates(cx, actor, unit, HintFamily::Hoist).await?;
    let pos = rv3(cx, actor + ACTOR_POSITION);
    let marker = nearest(&markers, |m| m.edge_distance_squared(pos))?;
    Some(HintPick { marker, point: marker.closest_point(pos, step) })
}

#[cfg(test)]
#[path = "hints_tests.rs"]
mod tests;
