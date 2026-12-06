//! `cba50 (unit, direction, look) -> al`: the direction clamp, as the
//! values retail computes. The aim (or the look) is turned into the unit's
//! frame, its yaw and pitch there are clamped to the unit's limits record,
//! and when either clamped the direction is rebuilt from the clamped angles.
//! The unit's frame `b9fc0`, the matrix `1420f0` and the perpendicular
//! `11d000` are typed ([`super::world`]), as are the normalise `30bf0` and
//! the x87 trigonometry ([`super::fx`]).

use guest_layout::Datum;

use super::fx::{Fx, jbe, normalise};
use super::world::{frame_matrix, perpendicular, unit_frame};
use super::{UnitHost, rec};

/// The unit body's offset of the signed offset of its limits record.
pub(super) const LIMITS_OFFSET: usize = 0x33e;
/// The record's flag bit that arms the clamp: 5 for the aim, 6 for the look.
const AIM_BIT: u8 = 5;
const LOOK_BIT: u8 = 6;

/// The float at body offset `at` of `r`; outside the body is a named panic.
pub(super) fn body_f32(r: &crate::ObjectRecord, who: &str, at: i64) -> f32 {
    let w = usize::try_from(at).ok().and_then(|a| r.body.get(a..a + 4)).unwrap_or_else(|| {
        panic!("unit_update::{who}: the word at body{at:+#x} is outside the {:#x}-byte body", r.body.len())
    });
    f32::from_le_bytes(w.try_into().expect("four bytes"))
}

/// The unit's limits record: its offset in the body, from the signed word
/// at [`LIMITS_OFFSET`].
pub(super) fn limits_at(r: &crate::ObjectRecord, who: &str) -> i64 {
    let w = r.body.get(LIMITS_OFFSET..LIMITS_OFFSET + 2).unwrap_or_else(|| {
        panic!("unit_update::{who}: a body of {:#x} bytes has no limits offset", r.body.len())
    });
    i64::from(i16::from_le_bytes(w.try_into().expect("two bytes")))
}

/// `a - b` over the cross-product shape retail uses: two products, each
/// rounded, then the difference.
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    // `a x b` with the terms in the order the SSE sequences take them.
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// The look's frame re-based on the aim: its left is the frame's up turned
/// by the aim, its up the aim turned by that (`cbaad` to `cbb7d`).
pub(super) fn rebase(up: [f32; 3], aim: [f32; 3]) -> [f32; 3] {
    let [ux, uy, uz] = up;
    let [ax, ay, az] = aim;
    // left = up x aim, written as retail's registers take it.
    let left_x = az * uy - uz * ay;
    let left_y = uz * ax - az * ux;
    let left_z = ux * ay - uy * ax;
    [left_z * ay - left_y * az, az * left_x - left_z * ax, left_y * ax - left_x * ay]
}

/// The direction `direction` clamped for the unit (the aim, or with `look`
/// the look), and whether it clamped. The direction comes back as given
/// when it did not.
pub async fn clamp<H: UnitHost>(h: &mut H, unit: Datum, direction: [f32; 3], look: bool) -> (bool, [f32; 3]) {
    let u = unit.raw();
    let (bit, first) = if look { (LOOK_BIT, 0x14) } else { (AIM_BIT, 4) };
    {
        let r = rec(h.table(), "clamp", u);
        let at = limits_at(r, "clamp");
        let flags = r.body.get(usize::try_from(at).unwrap_or(usize::MAX)).copied().unwrap_or_else(|| {
            panic!("unit_update::clamp: the limits record at body{at:+#x} is outside the body")
        });
        if flags >> bit & 1 == 0 {
            return (false, direction);
        }
    }
    let (mut forward, mut up) = unit_frame(h, unit);
    if look {
        let aim = rec(h.table(), "clamp", u).unit_field(crate::UnitPart::AIM);
        up = rebase(up, aim);
        forward = aim;
        let small = h.small();
        // `len` is `30bf0`'s answer: 0 for a vector too short to normalise,
        // so that vector takes the perpendicular like a zero one.
        let (n, len) = normalise(up, small);
        up = n;
        if len == h.clamp_threshold() {
            up = perpendicular(forward);
            up = normalise(up, small).0;
        }
    }
    let m = frame_matrix(up, forward, h.vector_88());
    let (f, l, a) = (vec3(&m[1..4]), vec3(&m[4..7]), vec3(&m[7..10]));
    let [dx, dy, dz] = direction;
    // Each projection sums z, y, x in single precision.
    let dot = |v: [f32; 3]| (v[2] * dz + v[1] * dy) + v[0] * dx;
    let (px, py, pz) = (dot(f), dot(l), dot(a));

    let mut x = Fx::new();
    x.fld(py);
    x.fld(px);
    x.fpatan();
    let mut yaw = x.fstp_f32();
    x.fld(pz);
    x.fld(py);
    x.fmul(py);
    x.fld(px);
    x.fmul(px);
    x.faddp();
    x.fsqrt();
    x.fxch(1);
    x.fxch(1);
    x.fpatan();
    let mut pitch = x.fstp_f32();

    let r = rec(h.table(), "clamp", u);
    let at = limits_at(r, "clamp");
    let lim = |k: i64| body_f32(r, "clamp", at + first + k);
    let mut clamped = false;
    // The yaw against its minimum on the x87, then its maximum.
    let mut y = Fx::new();
    y.fld(yaw);
    y.fld(lim(0));
    if !jbe(y.fcomip(1)) {
        yaw = lim(0);
        clamped = true;
    } else if yaw > lim(4) {
        yaw = lim(4);
        clamped = true;
    }
    if lim(8) > pitch {
        pitch = lim(8);
        clamped = true;
    } else if pitch > lim(12) {
        pitch = lim(12);
        clamped = true;
    }
    if !clamped {
        return (false, direction);
    }
    // The direction from the clamped angles, in the frame's world axes.
    x.fld(pitch);
    x.fcos();
    x.fld(yaw);
    x.fcos();
    x.mul_st(1);
    x.fld(yaw);
    x.fsin();
    x.mul_st(2);
    x.fld(pitch);
    x.fsin();
    let mut out = [0.0f32; 3];
    for i in 0..2 {
        x.fld(a[i]);
        x.mul_st(1);
        x.fld_st(2);
        x.fmul(l[i]);
        x.faddp();
        x.fld(f[i]);
        x.mul_st(4);
        x.faddp();
        out[i] = x.fstp_f32();
    }
    x.fmul(a[2]);
    x.fxch(1);
    x.fmul(l[2]);
    x.faddp();
    x.fld(f[2]);
    x.mul_st(2);
    x.faddp();
    out[2] = x.fstp_f32();
    x.fstp_st(0);
    x.fstp_st(0);
    (true, out)
}

fn vec3(w: &[f32]) -> [f32; 3] {
    [w[0], w[1], w[2]]
}

/// The cross product the frames of the movement use, in the order its
/// registers take the terms: `up x forward`.
pub(super) fn left_of(up: [f32; 3], forward: [f32; 3]) -> [f32; 3] {
    cross(up, forward)
}
