//! Small vector helpers on `[f64; 3]`.

/// A point or direction.
pub type Vec3 = [f64; 3];

const EPS: f64 = 1e-12;

pub(crate) fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(crate) fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn mul(a: Vec3, k: f64) -> Vec3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

pub(crate) fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn length(a: Vec3) -> f64 {
    dot(a, a).sqrt()
}

pub(crate) fn lerp(a: Vec3, b: Vec3, t: f64) -> Vec3 {
    add(mul(a, 1.0 - t), mul(b, t))
}

pub(crate) fn is_finite(a: Vec3) -> bool {
    a[0].is_finite() && a[1].is_finite() && a[2].is_finite()
}

/// `a` scaled to length one, or `None` when it is (nearly) zero.
pub(crate) fn unit(a: Vec3) -> Option<Vec3> {
    let l = length(a);
    if l > EPS && l.is_finite() {
        Some(mul(a, 1.0 / l))
    } else {
        None
    }
}

/// The part of `v` perpendicular to the unit `axis`, as a unit vector.
pub(crate) fn perp(v: Vec3, axis: Vec3) -> Option<Vec3> {
    unit(sub(v, mul(axis, dot(v, axis))))
}

/// Some unit vector perpendicular to the unit `axis`.
pub(crate) fn any_perp(axis: Vec3) -> Vec3 {
    let pick = if axis[0].abs() <= axis[1].abs() && axis[0].abs() <= axis[2].abs() {
        [1.0, 0.0, 0.0]
    } else if axis[1].abs() <= axis[2].abs() {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    perp(pick, axis).unwrap_or([0.0, 0.0, 1.0])
}

/// `v` turned by `angle` radians about the unit `axis` (right-handed).
pub(crate) fn rotate_about(v: Vec3, axis: Vec3, angle: f64) -> Vec3 {
    let (s, c) = angle.sin_cos();
    add(
        add(mul(v, c), mul(cross(axis, v), s)),
        mul(axis, dot(axis, v) * (1.0 - c)),
    )
}

/// `v` turned by the shortest rotation taking the unit `a` onto the unit
/// `b`. Opposite directions leave `v` as it is.
pub(crate) fn rotate_to(v: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let c = dot(a, b);
    if c < -1.0 + 1e-9 {
        return v;
    }
    let k = cross(a, b);
    add(add(mul(v, c), cross(k, v)), mul(k, dot(k, v) / (1.0 + c)))
}
